//! IPv6 (RFC 8200), its UDP (RFC 768 with RFC 8200 8.1's mandatory
//! checksum) and ICMPv6 echo (RFC 4443): building and reading, every
//! checksum checked, extension headers walked with a bound.
//!
//! Rule 0 (Windows Mobile; ours; why it wins): CE 5's IPv6 stack
//! reassembled fragments and followed type 0 routing headers (RFC 5095
//! deprecated them as an amplification attack in 2007). Ours walks at
//! most [`EXT_MAX`] extension headers (hop-by-hop and destination options
//! skipped, a routing header with segments left refused), never
//! reassembles (nothing this station asks for comes in pieces: IPv6's
//! 1280-byte minimum MTU and the path MTU it reads keep packets whole),
//! and checks every checksum IPv6 makes mandatory.

use crate::{Mac, fold, sum};

/// An IPv6 address.
pub type Ip6 = [u8; 16];

/// The fixed header's length.
pub const HEADER: usize = 40;
/// UDP's header.
pub const UDP: usize = 8;
/// ICMPv6 echo's header.
pub const ECHO: usize = 8;
/// The most extension headers walked before a packet is refused.
pub const EXT_MAX: usize = 4;
/// The unspecified address (`::`).
pub const UNSPECIFIED: Ip6 = [0; 16];
/// All nodes on the link (`ff02::1`).
pub const ALL_NODES: Ip6 = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
/// All routers on the link (`ff02::2`).
pub const ALL_ROUTERS: Ip6 = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2];

/// Next-header numbers.
pub mod next {
    /// Hop-by-hop options.
    pub const HOP: u8 = 0;
    /// UDP.
    pub const UDP: u8 = 17;
    /// A routing header.
    pub const ROUTING: u8 = 43;
    /// A fragment header.
    pub const FRAGMENT: u8 = 44;
    /// ICMPv6.
    pub const ICMP: u8 = 58;
    /// No next header.
    pub const NONE: u8 = 59;
    /// Destination options.
    pub const DEST: u8 = 60;
}

/// Why a packet was not read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bad {
    /// Too short, not version 6, lengths that disagree, too many or torn
    /// extension headers, a routing header still routing.
    Malformed,
    /// A checksum that doesn't hold (or UDP's zero, which IPv6 forbids).
    Checksum,
    /// A fragment (never reassembled).
    Fragment,
}

/// A packet read: addresses, the upper protocol after any extension
/// headers, the hop limit, the upper layer's bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Packet<'a> {
    /// The sender.
    pub src: Ip6,
    /// The destination.
    pub dst: Ip6,
    /// The upper protocol.
    pub next: u8,
    /// The hop limit as received (Neighbor Discovery wants 255).
    pub hops: u8,
    /// What it carries.
    pub payload: &'a [u8],
}

fn addr(b: &[u8]) -> Ip6 {
    let mut a = [0u8; 16];
    a.copy_from_slice(&b[..16]);
    a
}

/// Reads an IPv6 packet: the payload length against the frame,
/// extension headers walked (at most [`EXT_MAX`]).
pub fn parse(b: &[u8]) -> Result<Packet<'_>, Bad> {
    if b.len() < HEADER || b[0] >> 4 != 6 {
        return Err(Bad::Malformed);
    }
    let len = usize::from(u16::from_be_bytes([b[4], b[5]]));
    let body = b.get(HEADER..HEADER + len).ok_or(Bad::Malformed)?;
    let mut next = b[6];
    let mut at = 0;
    for _ in 0..=EXT_MAX {
        match next {
            next::HOP | next::DEST | next::ROUTING => {
                let h = body.get(at..at + 2).ok_or(Bad::Malformed)?;
                let n = (usize::from(h[1]) + 1) * 8;
                let e = body.get(at..at + n).ok_or(Bad::Malformed)?;
                // a routing header with segments left would send us on
                if next == next::ROUTING && e[3] != 0 {
                    return Err(Bad::Malformed);
                }
                next = h[0];
                at += n;
            }
            next::FRAGMENT => return Err(Bad::Fragment),
            _ => {
                return Ok(Packet {
                    src: addr(&b[8..]),
                    dst: addr(&b[24..]),
                    next,
                    hops: b[7],
                    payload: &body[at..],
                });
            }
        }
    }
    Err(Bad::Malformed)
}

/// Writes a header for `len` bytes of `next` from `src` to `dst` into
/// `out[..HEADER]` (traffic class and flow label 0, hop limit `hops`).
pub fn header(out: &mut [u8], (src, dst): (&Ip6, &Ip6), next: u8, hops: u8, len: usize) {
    out[..HEADER].fill(0);
    out[0] = 0x60;
    out[4..6].copy_from_slice(&(len as u16).to_be_bytes());
    out[6] = next;
    out[7] = hops;
    out[8..24].copy_from_slice(src);
    out[24..40].copy_from_slice(dst);
}

/// The upper layer's pseudo-header sum (RFC 8200 8.1).
#[must_use]
pub fn pseudo(src: &Ip6, dst: &Ip6, next: u8, len: usize) -> u32 {
    let s = sum(0, src);
    let s = sum(s, dst);
    s + (len as u32 >> 16) + (len as u32 & 0xFFFF) + u32::from(next)
}

/// A UDP datagram from `src:sport` to `dst:dport` carrying `data`, as a
/// whole IPv6 packet in `out` (hop limit 64): its length, `None` if it
/// doesn't fit.
#[must_use]
pub fn udp(
    out: &mut [u8],
    (src, sport): (&Ip6, u16),
    (dst, dport): (&Ip6, u16),
    data: &[u8],
) -> Option<usize> {
    let ulen = UDP + data.len();
    let n = HEADER + ulen;
    if n > out.len() || ulen > 0xFFFF {
        return None;
    }
    header(out, (src, dst), next::UDP, 64, ulen);
    let u = &mut out[HEADER..n];
    u[0..2].copy_from_slice(&sport.to_be_bytes());
    u[2..4].copy_from_slice(&dport.to_be_bytes());
    u[4..6].copy_from_slice(&(ulen as u16).to_be_bytes());
    u[6..8].copy_from_slice(&[0, 0]);
    u[UDP..].copy_from_slice(data);
    let mut c = fold(sum(pseudo(src, dst, next::UDP, ulen), u));
    if c == 0 {
        c = 0xFFFF;
    }
    u[6..8].copy_from_slice(&c.to_be_bytes());
    Some(n)
}

/// A UDP datagram read: source port, destination port, data; the
/// checksum required and checked.
pub fn parse_udp<'a>(p: &Packet<'a>) -> Result<(u16, u16, &'a [u8]), Bad> {
    let u = p.payload;
    if p.next != next::UDP || u.len() < UDP {
        return Err(Bad::Malformed);
    }
    let ulen = usize::from(u16::from_be_bytes([u[4], u[5]]));
    if ulen < UDP || ulen > u.len() {
        return Err(Bad::Malformed);
    }
    let u = &u[..ulen];
    if u[6..8] == [0, 0] || fold(sum(pseudo(&p.src, &p.dst, next::UDP, ulen), u)) != 0 {
        return Err(Bad::Checksum);
    }
    Ok((
        u16::from_be_bytes([u[0], u[1]]),
        u16::from_be_bytes([u[2], u[3]]),
        &u[UDP..],
    ))
}

/// The ICMPv6 message already at `out[HEADER..HEADER + len]` finished:
/// the header written and the checksum filled in. The packet's length.
fn finish_icmp(out: &mut [u8], (src, dst): (&Ip6, &Ip6), hops: u8, len: usize) -> usize {
    header(out, (src, dst), next::ICMP, hops, len);
    let m = &mut out[HEADER..HEADER + len];
    m[2..4].copy_from_slice(&[0, 0]);
    let c = fold(sum(pseudo(src, dst, next::ICMP, len), m));
    m[2..4].copy_from_slice(&c.to_be_bytes());
    HEADER + len
}

/// An ICMPv6 message `body` (its type, code, any checksum, the rest)
/// from `src` to `dst` as a whole packet in `out` with hop limit `hops`,
/// the checksum filled in: its length.
#[must_use]
pub fn icmp(out: &mut [u8], (src, dst): (&Ip6, &Ip6), hops: u8, body: &[u8]) -> Option<usize> {
    if body.len() < 4 || body.len() > 0xFFFF {
        return None;
    }
    out.get_mut(HEADER..HEADER + body.len())?
        .copy_from_slice(body);
    Some(finish_icmp(out, (src, dst), hops, body.len()))
}

/// An ICMPv6 message read: its type, code and the rest; the checksum
/// checked.
pub fn parse_icmp<'a>(p: &Packet<'a>) -> Result<(u8, u8, &'a [u8]), Bad> {
    let m = p.payload;
    if p.next != next::ICMP || m.len() < 4 {
        return Err(Bad::Malformed);
    }
    if fold(sum(pseudo(&p.src, &p.dst, next::ICMP, m.len()), m)) != 0 {
        return Err(Bad::Checksum);
    }
    Ok((m[0], m[1], &m[4..]))
}

/// An echo request (`reply` false) or reply from `src` to `dst` as a
/// whole packet in `out`.
#[must_use]
pub fn echo(
    out: &mut [u8],
    (src, dst): (&Ip6, &Ip6),
    reply: bool,
    (ident, seq): (u16, u16),
    data: &[u8],
) -> Option<usize> {
    let n = ECHO + data.len();
    if n > 0xFFFF {
        return None;
    }
    let b = out.get_mut(HEADER..HEADER + n)?;
    b[..4].copy_from_slice(&[if reply { 129 } else { 128 }, 0, 0, 0]);
    b[4..6].copy_from_slice(&ident.to_be_bytes());
    b[6..8].copy_from_slice(&seq.to_be_bytes());
    b[ECHO..].copy_from_slice(data);
    Some(finish_icmp(out, (src, dst), 64, n))
}

/// An echo read: whether it is a reply, its identifier, sequence, data.
pub fn parse_echo<'a>(p: &Packet<'a>) -> Result<(bool, u16, u16, &'a [u8]), Bad> {
    let (t, code, rest) = parse_icmp(p)?;
    if !matches!(t, 128 | 129) || code != 0 || rest.len() < 4 {
        return Err(Bad::Malformed);
    }
    Ok((
        t == 129,
        u16::from_be_bytes([rest[0], rest[1]]),
        u16::from_be_bytes([rest[2], rest[3]]),
        &rest[4..],
    ))
}

/// The solicited-node multicast address for `a` (`ff02::1:ffXX:XXXX`,
/// RFC 4291 2.7.1): where Neighbor Discovery asks for it.
#[must_use]
pub fn solicited_node(a: &Ip6) -> Ip6 {
    let mut s = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0xFF, 0, 0, 0];
    s[13..].copy_from_slice(&a[13..]);
    s
}

/// The link address a multicast `a` goes to (`33:33` and its last four
/// bytes, RFC 2464 7).
#[must_use]
pub fn multicast_mac(a: &Ip6) -> Mac {
    [0x33, 0x33, a[12], a[13], a[14], a[15]]
}

/// Whether `a` is link-local unicast (`fe80::/10`).
#[must_use]
pub fn link_local(a: &Ip6) -> bool {
    a[0] == 0xFE && a[1] & 0xC0 == 0x80
}

/// Whether `a` is multicast (`ff00::/8`).
#[must_use]
pub fn multicast(a: &Ip6) -> bool {
    a[0] == 0xFF
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    mod vectors;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn a16(s: &str) -> Ip6 {
        unhex(s).try_into().unwrap()
    }

    #[test]
    fn udp_and_echo_are_built_byte_for_byte_and_read_back() {
        let (s, d) = (a16(vectors::SRC), a16(vectors::DST));
        let mut out = [0u8; 128];
        let n = udp(&mut out, (&s, 5353), (&d, 53), b"retropane").unwrap();
        assert_eq!(out[..n].to_vec(), unhex(vectors::UDP));
        let p = parse(&out[..n]).unwrap();
        assert_eq!((p.src, p.dst, p.next, p.hops), (s, d, next::UDP, 64));
        assert_eq!(parse_udp(&p), Ok((5353, 53, &b"retropane"[..])));
        let n = echo(&mut out, (&s, &d), false, (0x1234, 7), b"ping6").unwrap();
        assert_eq!(out[..n].to_vec(), unhex(vectors::ECHO));
        let p = parse(&out[..n]).unwrap();
        assert_eq!(parse_echo(&p), Ok((false, 0x1234, 7, &b"ping6"[..])));
        assert_eq!(udp(&mut out[..40 + 8 + 8], (&s, 1), (&d, 2), &[0; 9]), None);
    }

    #[test]
    fn checksums_are_checked_and_udps_zero_refused() {
        let mut b = unhex(vectors::UDP);
        *b.last_mut().unwrap() ^= 1;
        assert_eq!(parse_udp(&parse(&b).unwrap()), Err(Bad::Checksum));
        let mut z = unhex(vectors::UDP);
        z[46..48].copy_from_slice(&[0, 0]);
        assert_eq!(
            parse_udp(&parse(&z).unwrap()),
            Err(Bad::Checksum),
            "IPv6 needs it"
        );
        let mut e = unhex(vectors::ECHO);
        e[45] ^= 0x80;
        assert_eq!(parse_echo(&parse(&e).unwrap()), Err(Bad::Checksum));
        // the addresses are in the sum: the same bytes to another host fail
        let mut m = unhex(vectors::ECHO);
        m[39] ^= 1;
        assert_eq!(parse_icmp(&parse(&m).unwrap()), Err(Bad::Checksum));
    }

    #[test]
    fn extension_headers_are_walked_and_routing_and_fragments_refused() {
        let b = unhex(vectors::EXT);
        let p = parse(&b).unwrap();
        assert_eq!((p.next, p.hops), (next::UDP, 1));
        assert_eq!(parse_udp(&p), Ok((1000, 2000, &b"x"[..])));
        assert_eq!(parse(&unhex(vectors::ROUTED)), Err(Bad::Malformed));
        assert_eq!(parse(&unhex(vectors::FRAG)), Err(Bad::Fragment));
        // an options header claiming more than the packet holds
        let mut t = b.clone();
        t[41] = 9;
        assert_eq!(parse(&t), Err(Bad::Malformed));
        // a chain longer than the bound
        let mut long = std::vec![0u8; 40];
        long[0] = 0x60;
        long[6] = next::DEST;
        for k in 0..=EXT_MAX {
            long.extend_from_slice(&[
                if k == EXT_MAX { next::NONE } else { next::DEST },
                0,
                1,
                4,
                0,
                0,
                0,
                0,
            ]);
        }
        let plen = (long.len() - 40) as u16;
        long[4..6].copy_from_slice(&plen.to_be_bytes());
        assert_eq!(parse(&long), Err(Bad::Malformed));
        // a payload length past the frame, and version 4
        let mut cut = unhex(vectors::UDP);
        cut.pop();
        assert_eq!(parse(&cut), Err(Bad::Malformed));
        let mut v4 = unhex(vectors::UDP);
        v4[0] = 0x45;
        assert_eq!(parse(&v4), Err(Bad::Malformed));
    }

    #[test]
    fn multicast_addresses_map_as_rfc_4291_and_2464_say() {
        let a = a16("20010db8000000000000000000abcdef");
        let s = solicited_node(&a);
        assert_eq!(s.to_vec(), unhex("ff0200000000000000000001ffabcdef"));
        assert_eq!(multicast_mac(&s), [0x33, 0x33, 0xFF, 0xAB, 0xCD, 0xEF]);
        assert!(multicast(&s) && !multicast(&a));
        assert!(link_local(&a16(vectors::SRC)) && !link_local(&a));
        assert!(link_local(&a16("febf0000000000000000000000000001")));
        assert!(!link_local(&a16("fec00000000000000000000000000001")));
    }
}
