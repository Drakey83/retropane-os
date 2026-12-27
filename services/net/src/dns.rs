//! DNS, the stub resolver's two halves (RFC 1035): a query for a name's
//! IPv4 (A) or IPv6 (AAAA, RFC 3596) addresses, and the answer read (the
//! caller sends both at once and races the two families, RFC 8305). No
//! I/O, no allocation: the caller sends the query by UDP from a random
//! port and hands back what comes.
//!
//! Rule 0. Windows Mobile 5's resolver predates 2008's Kaminsky fix: a
//! 16-bit ID and a guessable source port, so a forged answer that guesses
//! the ID poisons the name. Ours takes a random ID and port from the
//! caller (ADR-0029), mixes the case of the name's letters by random bits
//! (DNS-0x20: the server echoes the question exactly, a forger must guess
//! those bits too), accepts an answer only when its ID, flags and question
//! match ours byte for byte, and follows a compression pointer only
//! backwards and at most [`HOPS`] times: a hostile answer can't loop the
//! reader or send it past the packet.

use crate::Ip;

/// The most compression pointers followed in one name.
pub const HOPS: usize = 16;
/// The longest name (RFC 1035: 255 bytes in wire form).
pub const MAX_NAME: usize = 255;

/// Why a query or answer was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// A label empty, over 63 bytes, or the name over 255.
    BadName,
    /// No room for the query.
    NoRoom,
    /// Not our answer (ID, flags or question differ), or malformed.
    NotOurs,
    /// The server's error (its RCODE: 3 the name doesn't exist).
    Server(u8),
}

/// Record types asked for.
pub mod kind {
    /// An IPv4 address.
    pub const A: u16 = 1;
    /// An IPv6 address.
    pub const AAAA: u16 = 28;
}

/// The query for `name`'s A records with `id`, the letters' case set by
/// `case` (bit `i` for the `i`th letter, cycling): its length in `out`.
pub fn query(name: &str, id: u16, case: u64, out: &mut [u8]) -> Result<usize, Error> {
    query_kind(name, kind::A, id, case, out)
}

/// The query for `name`'s records of type `kind` ([`kind`]), as
/// [`query`].
pub fn query_kind(
    name: &str,
    kind: u16,
    id: u16,
    case: u64,
    out: &mut [u8],
) -> Result<usize, Error> {
    let name = name.strip_suffix('.').unwrap_or(name);
    if name.is_empty() || name.len() > MAX_NAME - 2 {
        return Err(Error::BadName);
    }
    let n = 12 + name.len() + 2 + 4;
    let o = out.get_mut(..n).ok_or(Error::NoRoom)?;
    o[..12].copy_from_slice(&[
        (id >> 8) as u8,
        id as u8,
        0x01, // recursion desired
        0,
        0,
        1, // one question
        0,
        0,
        0,
        0,
        0,
        0,
    ]);
    let mut at = 12;
    let mut letter = 0u32;
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(Error::BadName);
        }
        o[at] = label.len() as u8;
        at += 1;
        for &b in label.as_bytes() {
            let b = if b.is_ascii_alphabetic() {
                let up = case >> (letter % 64) & 1 != 0;
                letter += 1;
                if up {
                    b.to_ascii_uppercase()
                } else {
                    b.to_ascii_lowercase()
                }
            } else {
                b
            };
            o[at] = b;
            at += 1;
        }
    }
    o[at] = 0;
    o[at + 1..at + 3].copy_from_slice(&kind.to_be_bytes());
    o[at + 3..at + 5].copy_from_slice(&[0, 1]); // IN
    Ok(n)
}

/// Skips a name at `at` in `msg` (labels and pointers, pointers only
/// backwards, at most [`HOPS`]): where the bytes after it start.
pub(crate) fn skip_name(msg: &[u8], mut at: usize) -> Option<usize> {
    let mut end = None;
    let mut hops = 0;
    let mut total = 0;
    loop {
        let l = *msg.get(at)?;
        match l >> 6 {
            0 if l == 0 => return Some(end.unwrap_or(at + 1)),
            0 => {
                total += usize::from(l) + 1;
                if total > MAX_NAME {
                    return None;
                }
                at += usize::from(l) + 1;
            }
            3 => {
                let to = usize::from(u16::from_be_bytes([l, *msg.get(at + 1)?]) & 0x3FFF);
                hops += 1;
                if hops > HOPS || to >= at {
                    return None;
                }
                end.get_or_insert(at + 2);
                at = to;
            }
            _ => return None,
        }
    }
}

/// Reads the answer to `q` (the query as sent): the IPv4 addresses, up to
/// `out`'s length, and how many; the shortest time to live among them (s).
pub fn answer(q: &[u8], msg: &[u8], out: &mut [Ip]) -> Result<(usize, u32), Error> {
    records(q, msg, kind::A, out)
}

/// Reads the answer to an AAAA query `q`: the IPv6 addresses, as
/// [`answer`].
pub fn answer6(q: &[u8], msg: &[u8], out: &mut [crate::ip6::Ip6]) -> Result<(usize, u32), Error> {
    records(q, msg, kind::AAAA, out)
}

/// The records of `kind`, each `N` bytes, answering `q`.
fn records<const N: usize>(
    q: &[u8],
    msg: &[u8],
    kind: u16,
    out: &mut [[u8; N]],
) -> Result<(usize, u32), Error> {
    if q.len() < 12 || msg.len() < q.len() {
        return Err(Error::NotOurs);
    }
    let flags = u16::from_be_bytes([msg[2], msg[3]]);
    // Same ID; a response; a standard query; our question echoed exactly
    // (DNS-0x20's case included).
    if msg[..2] != q[..2] || flags & 0x8000 == 0 || flags & 0x7800 != 0 || msg[4..6] != [0, 1] {
        return Err(Error::NotOurs);
    }
    if msg[12..q.len()] != q[12..] {
        return Err(Error::NotOurs);
    }
    let rcode = (flags & 0xF) as u8;
    if rcode != 0 {
        return Err(Error::Server(rcode));
    }
    let answers = u16::from_be_bytes([msg[6], msg[7]]);
    let mut at = q.len();
    let (mut n, mut ttl) = (0, u32::MAX);
    for _ in 0..answers {
        at = skip_name(msg, at).ok_or(Error::NotOurs)?;
        let h = msg.get(at..at + 10).ok_or(Error::NotOurs)?;
        let (rtype, class) = (
            u16::from_be_bytes([h[0], h[1]]),
            u16::from_be_bytes([h[2], h[3]]),
        );
        let t = u32::from_be_bytes([h[4], h[5], h[6], h[7]]);
        let len = usize::from(u16::from_be_bytes([h[8], h[9]]));
        let data = msg.get(at + 10..at + 10 + len).ok_or(Error::NotOurs)?;
        at += 10 + len;
        // the records asked for (a CNAME's own record passed over: the
        // server has followed it and the addresses follow)
        if rtype == kind && class == 1 && len == N && n < out.len() {
            out[n].copy_from_slice(data);
            n += 1;
            ttl = ttl.min(t);
        }
    }
    Ok((n, if n == 0 { 0 } else { ttl }))
}
