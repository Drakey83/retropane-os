//! Multicast DNS (RFC 6762): the station's own name on the local link
//! (`<name>.local`) claimed, defended and answered for ([`Responder`]),
//! and other devices' names asked for ([`query`], [`addresses`]). No I/O
//! and no allocation: the caller sends and receives UDP on port 5353 to
//! and from 224.0.0.251 and ff02:fb, and hands in only packets whose
//! source is on the link (RFC 6762 11).
//!
//! Rule 0 (Windows Mobile; ours; why it wins):
//! - CE had no mDNS: a printer, a PC or another phone on a home network
//!   was reachable only by its address or through a WINS or DNS server few
//!   homes have. Ours finds `printer.local` with one packet, and the X51v
//!   can be reached as `<its name>.local` from any Mac, Linux box, phone or
//!   Windows 10+ PC.
//! - The name is claimed properly (three probes 250 ms apart, the
//!   simultaneous-probe tie-break of RFC 6762 8.2, two announcements), so
//!   two X51vs with one name don't both answer: the loser takes `name-2`.
//!   A burst of conflicts (15 in 10 s) slows the claim to one try in 5 s,
//!   so a hostile station can't make ours flood the link.
//! - Answers are as small as the question allows: known answers are
//!   suppressed, a missing address family is answered by NSEC (no
//!   resolver waits out a timeout for an AAAA we don't have), names after
//!   the first are compressed.
//! - Every read is bounded as the DNS stub's is: pointers only backward and
//!   at most [`HOPS`], names at most 255 bytes, a record taken only when
//!   its length is exact.

use crate::Ip;
use crate::dns::{HOPS, MAX_NAME};
use crate::ip6::Ip6;

/// mDNS's UDP port.
pub const PORT: u16 = 5353;
/// The IPv4 group.
pub const GROUP4: Ip = [224, 0, 0, 251];
/// The IPv6 group.
pub const GROUP6: Ip6 = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFB];
/// The time to live of host address records, s (RFC 6762 10).
pub const TTL_HOST: u32 = 120;
/// Between probes, ms.
pub const PROBE_MS: u64 = 250;
/// Between announcements, ms.
pub const ANNOUNCE_MS: u64 = 1000;
/// How long a lost tie-break waits before probing again, ms.
pub const DEFER_MS: u64 = 1000;
/// IPv6 addresses answered for.
pub const ADDRS6: usize = 4;
/// Records kept from a peer's simultaneous probe.
const PEER_RECORDS: usize = 8;

mod t {
    pub const A: u16 = 1;
    pub const AAAA: u16 = 28;
    pub const NSEC: u16 = 47;
    pub const ANY: u16 = 255;
}

/// The cache-flush bit in a record's class; the unicast-response bit in a
/// question's.
const TOP: u16 = 0x8000;

/// A name read from a message, its labels in wire form, lowercased.
struct Name {
    b: [u8; MAX_NAME],
    n: usize,
}

/// Reads the name at `at` (pointers only backward, at most [`HOPS`]): the
/// name and where the bytes after it start.
fn read_name(msg: &[u8], mut at: usize) -> Option<(Name, usize)> {
    let mut name = Name {
        b: [0; MAX_NAME],
        n: 0,
    };
    let mut end = None;
    let mut hops = 0;
    loop {
        let l = *msg.get(at)?;
        match l >> 6 {
            0 if l == 0 => {
                *name.b.get_mut(name.n)? = 0;
                name.n += 1;
                return Some((name, end.unwrap_or(at + 1)));
            }
            0 => {
                let len = usize::from(l);
                let label = msg.get(at + 1..at + 1 + len)?;
                // room for the label and the final zero
                if name.n + 1 + len + 1 > MAX_NAME {
                    return None;
                }
                name.b[name.n] = l;
                for (k, &c) in label.iter().enumerate() {
                    name.b[name.n + 1 + k] = c.to_ascii_lowercase();
                }
                name.n += 1 + len;
                at += 1 + len;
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

/// `name` (dotted, `.local` included or not; a final dot allowed) in wire
/// form, lowercased, into `out`: its length.
fn wire_of(name: &str, out: &mut [u8; MAX_NAME]) -> Option<usize> {
    let name = name.strip_suffix('.').unwrap_or(name);
    let mut n = 0;
    for label in name.split('.') {
        let l = label.len();
        if l == 0 || l > 63 || n + 1 + l + 1 > MAX_NAME {
            return None;
        }
        out[n] = l as u8;
        for (k, c) in label.bytes().enumerate() {
            out[n + 1 + k] = c.to_ascii_lowercase();
        }
        n += 1 + l;
    }
    out[n] = 0;
    Some(n + 1)
}

/// A record read: name, type, class, time to live, data, where the next
/// one starts.
struct Rr<'m> {
    name: Name,
    kind: u16,
    class: u16,
    ttl: u32,
    data: &'m [u8],
    next: usize,
}

fn rr_at(msg: &[u8], at: usize) -> Option<Rr<'_>> {
    let (name, at) = read_name(msg, at)?;
    let h = msg.get(at..at + 10)?;
    let len = usize::from(u16::from_be_bytes([h[8], h[9]]));
    let data = msg.get(at + 10..at + 10 + len)?;
    Some(Rr {
        name,
        kind: u16::from_be_bytes([h[0], h[1]]),
        class: u16::from_be_bytes([h[2], h[3]]),
        ttl: u32::from_be_bytes([h[4], h[5], h[6], h[7]]),
        data,
        next: at + 10 + len,
    })
}

/// A message's header: whether it is a response, and its four counts.
fn header(msg: &[u8]) -> Option<(bool, [u16; 4])> {
    let h = msg.get(..12)?;
    // opcode 0 only; a response with a nonzero rcode is ignored (RFC 6762 18)
    if h[2] & 0x78 != 0 || (h[2] & 0x80 != 0 && h[3] & 0x0F != 0) {
        return None;
    }
    let c = |k: usize| u16::from_be_bytes([h[4 + 2 * k], h[5 + 2 * k]]);
    Some((h[2] & 0x80 != 0, [c(0), c(1), c(2), c(3)]))
}

/// Skips `count` questions from `at`.
fn skip_questions(msg: &[u8], mut at: usize, count: u16) -> Option<usize> {
    for _ in 0..count {
        let (_, next) = read_name(msg, at)?;
        msg.get(next..next + 4)?;
        at = next + 4;
    }
    Some(at)
}

/// A message writer: names after the first written as a pointer to it.
struct W<'a> {
    o: &'a mut [u8],
    n: usize,
    name_at: Option<u16>,
}

impl W<'_> {
    fn put(&mut self, b: &[u8]) -> Option<()> {
        let e = self.n.checked_add(b.len())?;
        self.o.get_mut(self.n..e)?.copy_from_slice(b);
        self.n = e;
        Some(())
    }

    fn name(&mut self, wire: &[u8]) -> Option<()> {
        match self.name_at {
            Some(at) => self.put(&(0xC000 | at).to_be_bytes()),
            None => {
                self.name_at = Some(u16::try_from(self.n).ok().filter(|n| *n < 0x3FFF)?);
                self.put(wire)
            }
        }
    }

    fn rr(&mut self, wire: &[u8], kind: u16, class: u16, ttl: u32, data: &[u8]) -> Option<()> {
        self.name(wire)?;
        self.put(&kind.to_be_bytes())?;
        self.put(&class.to_be_bytes())?;
        self.put(&ttl.to_be_bytes())?;
        self.put(&(data.len() as u16).to_be_bytes())?;
        self.put(data)
    }
}

/// A one-shot query for `name` (`printer.local`) asking for each of
/// `kinds` (1 A, 28 AAAA), the unicast-response bit set when `unicast`
/// (RFC 6762 5.4: the first query after joining), into `out`: its length.
#[must_use]
pub fn query(name: &str, kinds: &[u16], unicast: bool, out: &mut [u8]) -> Option<usize> {
    let mut wire = [0u8; MAX_NAME];
    let wn = wire_of(name, &mut wire)?;
    let mut w = W {
        o: out,
        n: 0,
        name_at: None,
    };
    w.put(&[
        0,
        0,
        0,
        0,
        0,
        u8::try_from(kinds.len()).ok()?,
        0,
        0,
        0,
        0,
        0,
        0,
    ])?;
    let class = if unicast { TOP | 1 } else { 1 };
    for &k in kinds {
        w.name(&wire[..wn])?;
        w.put(&k.to_be_bytes())?;
        w.put(&class.to_be_bytes())?;
    }
    Some(w.n)
}

/// The addresses a response `msg` gives for `name`, from any of its
/// sections: IPv4 into `v4`, IPv6 into `v6`, how many of each and the
/// shortest time to live among them (s). `None` for a message that isn't
/// a response or is malformed.
#[must_use]
pub fn addresses(
    msg: &[u8],
    name: &str,
    v4: &mut [Ip],
    v6: &mut [Ip6],
) -> Option<(usize, usize, u32)> {
    let mut wire = [0u8; MAX_NAME];
    let wn = wire_of(name, &mut wire)?;
    let (response, [qd, an, ns, ar]) = header(msg)?;
    if !response {
        return None;
    }
    let mut at = skip_questions(msg, 12, qd)?;
    let (mut n4, mut n6, mut ttl) = (0, 0, u32::MAX);
    for _ in 0..u32::from(an) + u32::from(ns) + u32::from(ar) {
        let r = rr_at(msg, at)?;
        at = r.next;
        if r.name.b[..r.name.n] != wire[..wn] || r.class & !TOP != 1 {
            continue;
        }
        if r.kind == t::A && r.data.len() == 4 && n4 < v4.len() {
            v4[n4].copy_from_slice(r.data);
            n4 += 1;
        } else if r.kind == t::AAAA && r.data.len() == 16 && n6 < v6.len() {
            v6[n6].copy_from_slice(r.data);
            n6 += 1;
        } else {
            continue;
        }
        ttl = ttl.min(r.ttl);
    }
    Some((n4, n6, if n4 + n6 == 0 { 0 } else { ttl }))
}

/// Whether `name` is the home network's own (`nas.local`): one label
/// before `.local`, or more.
#[must_use]
pub fn is_near(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    name.len() > 6
        && name
            .get(name.len() - 6..)
            .is_some_and(|e| e.eq_ignore_ascii_case(".local"))
}

/// The IPv4 address answering `q`, a DNS query sent once to the group from
/// a port that isn't 5353 (RFC 6762 5.1 and 6.7: whoever has the name
/// answers that port alone, the ID repeated; nothing is joined and our own
/// name is never told). `near` says which addresses are on the link: one
/// that isn't is passed over (RFC 6762 11). `None`: not an answer to it.
#[must_use]
pub fn answered(q: &[u8], msg: &[u8], near: &dyn Fn(Ip) -> bool) -> Option<Ip> {
    let (asked, _) = read_name(q, 12)?;
    let (true, [qd, an, ns, ar]) = header(msg)? else {
        return None;
    };
    if msg[..2] != q[..2] {
        return None;
    }
    let mut at = skip_questions(msg, 12, qd)?;
    for _ in 0..u32::from(an) + u32::from(ns) + u32::from(ar) {
        let r = rr_at(msg, at)?;
        at = r.next;
        if r.name.b[..r.name.n] == asked.b[..asked.n]
            && r.class & !TOP == 1
            && r.kind == t::A
            && let Ok(ip) = Ip::try_from(r.data)
            && near(ip)
        {
            return Some(ip);
        }
    }
    None
}

/// Where the claim stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Asking whether anyone holds the name.
    Probe,
    /// Telling the link the name is ours.
    Announce,
    /// Answering for it.
    Ready,
}

/// An answer to send: its length, and whether to the asker alone (a
/// legacy resolver's query, or a question with the unicast-response bit)
/// instead of the group.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Reply {
    /// Its length in the caller's buffer.
    pub len: usize,
    /// To the asker's address and port, not the group.
    pub unicast: bool,
}

/// One of our records, or a peer's, for the tie-break.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Rec {
    class: u16,
    kind: u16,
    data: [u8; 16],
    len: u8,
}

impl Rec {
    fn key(&self) -> (u16, u16, &[u8]) {
        (self.class, self.kind, &self.data[..usize::from(self.len)])
    }
}

/// The station's own `.local` name: claimed, defended, answered for.
pub struct Responder {
    base: [u8; 63],
    base_len: u8,
    label: [u8; 63],
    label_len: u8,
    suffix: u32,
    v4: Option<Ip>,
    v6: [Option<Ip6>; ADDRS6],
    phase: Phase,
    step: u8,
    next: u64,
    jitter: u64,
    burst: u8,
    burst_at: u64,
}

/// What a query asked of us.
#[derive(Default)]
struct Asked {
    a: bool,
    aaaa: bool,
    unicast: bool,
}

impl Responder {
    /// A responder for `label` (`axim`: letters, digits and hyphens, 1 to
    /// 63 bytes), its first probe `jitter` ms after `now` (0 to 250, from
    /// ADR-0029's generator, RFC 6762 8.1).
    #[must_use]
    pub fn new(label: &str, jitter: u64, now: u64) -> Option<Self> {
        let b = label.as_bytes();
        if b.is_empty()
            || b.len() > 63
            || !b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
        {
            return None;
        }
        let mut base = [0u8; 63];
        base[..b.len()].copy_from_slice(b);
        Some(Self {
            base,
            base_len: b.len() as u8,
            label: base,
            label_len: b.len() as u8,
            suffix: 1,
            v4: None,
            v6: [None; ADDRS6],
            phase: Phase::Probe,
            step: 0,
            next: now + jitter.min(PROBE_MS),
            jitter: jitter.min(PROBE_MS),
            burst: 0,
            burst_at: now,
        })
    }

    /// The name being claimed or held, without `.local`.
    #[must_use]
    pub fn label(&self) -> &str {
        core::str::from_utf8(&self.label[..usize::from(self.label_len)]).unwrap_or("")
    }

    /// Where the claim stands.
    #[must_use]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The addresses answered for (at `now`): a change once the name is
    /// claimed is announced again (RFC 6762 8.4).
    pub fn set_addresses(&mut self, v4: Option<Ip>, v6: &[Ip6], now: u64) {
        let mut a6 = [None; ADDRS6];
        for (s, a) in a6.iter_mut().zip(v6) {
            *s = Some(*a);
        }
        if (v4, a6) == (self.v4, self.v6) {
            return;
        }
        self.v4 = v4;
        self.v6 = a6;
        if self.phase != Phase::Probe {
            self.phase = Phase::Announce;
            self.step = 0;
            self.next = now;
        }
    }

    fn has_addresses(&self) -> bool {
        self.v4.is_some() || self.v6.iter().any(Option::is_some)
    }

    /// The name in wire form (as given, not lowercased) and its length.
    fn wire(&self) -> ([u8; 72], usize) {
        let mut w = [0u8; 72];
        let l = usize::from(self.label_len);
        w[0] = self.label_len;
        w[1..=l].copy_from_slice(&self.label[..l]);
        w[l + 1..l + 8].copy_from_slice(b"\x05local\x00");
        (w, l + 8)
    }

    fn is_ours(&self, n: &Name) -> bool {
        let (w, len) = self.wire();
        n.n == len
            && n.b[..len]
                .iter()
                .zip(&w[..len])
                .all(|(a, b)| *a == b.to_ascii_lowercase())
    }

    /// Our records, sorted as the tie-break compares them.
    fn recs(&self) -> ([Rec; 1 + ADDRS6], usize) {
        let mut r = [Rec {
            class: 1,
            kind: 0,
            data: [0; 16],
            len: 0,
        }; 1 + ADDRS6];
        let mut n = 0;
        if let Some(a) = self.v4 {
            r[0].kind = t::A;
            r[0].data[..4].copy_from_slice(&a);
            r[0].len = 4;
            n = 1;
        }
        for a in self.v6.iter().flatten() {
            r[n].kind = t::AAAA;
            r[n].data = *a;
            r[n].len = 16;
            n += 1;
        }
        r[..n].sort_unstable_by(|x, y| x.key().cmp(&y.key()));
        (r, n)
    }

    /// Writes our address records (those `want` asks for) with `ttl` and
    /// the cache-flush bit when `flush`; how many.
    fn put_records(&self, w: &mut W<'_>, want: (bool, bool), ttl: u32, flush: bool) -> Option<u16> {
        let (wire, wn) = self.wire();
        let class = if flush { TOP | 1 } else { 1 };
        let mut n = 0;
        if want.0
            && let Some(a) = self.v4
        {
            w.rr(&wire[..wn], t::A, class, ttl, &a)?;
            n += 1;
        }
        if want.1 {
            for a in self.v6.iter().flatten() {
                w.rr(&wire[..wn], t::AAAA, class, ttl, a)?;
                n += 1;
            }
        }
        Some(n)
    }

    /// The next message to send to the group at `now` into `out` (its
    /// length): a probe, or an announcement. `None` when nothing is due.
    pub fn poll(&mut self, now: u64, out: &mut [u8]) -> Option<usize> {
        if now < self.next || !self.has_addresses() {
            return None;
        }
        if self.phase == Phase::Probe {
            if self.step < 3 {
                self.step += 1;
                self.next = now + PROBE_MS;
                return self.probe(self.step == 1, out);
            }
            self.phase = Phase::Announce;
            self.step = 0;
        }
        if self.phase == Phase::Announce {
            self.step += 1;
            self.next = now + ANNOUNCE_MS;
            if self.step == 2 {
                self.phase = Phase::Ready;
            }
            return self.response(out, (true, true), TTL_HOST);
        }
        None
    }

    /// A goodbye (every record with a time to live of 0, RFC 6762 10.1)
    /// into `out`, for leaving the network: its length.
    #[must_use]
    pub fn goodbye(&self, out: &mut [u8]) -> Option<usize> {
        self.response(out, (true, true), 0)
    }

    fn probe(&self, unicast: bool, out: &mut [u8]) -> Option<usize> {
        let (wire, wn) = self.wire();
        let mut w = W {
            o: out,
            n: 0,
            name_at: None,
        };
        w.put(&[0; 12])?;
        w.name(&wire[..wn])?;
        w.put(&t::ANY.to_be_bytes())?;
        w.put(&(if unicast { TOP | 1 } else { 1u16 }).to_be_bytes())?;
        // the proposed records, for a simultaneous prober's tie-break
        let n = self.put_records(&mut w, (true, true), TTL_HOST, false)?;
        w.o[5] = 1;
        w.o[8..10].copy_from_slice(&n.to_be_bytes());
        Some(w.n)
    }

    fn response(&self, out: &mut [u8], want: (bool, bool), ttl: u32) -> Option<usize> {
        let mut w = W {
            o: out,
            n: 0,
            name_at: None,
        };
        w.put(&[0, 0, 0x84, 0, 0, 0, 0, 0, 0, 0, 0, 0])?;
        let n = self.put_records(&mut w, want, ttl, true)?;
        w.o[6..8].copy_from_slice(&n.to_be_bytes());
        Some(w.n)
    }

    /// A message from the link (UDP payload `msg` from source port
    /// `src_port`) at `now`: a query for our name answered (into `out`),
    /// a conflict acted on.
    pub fn on_message(
        &mut self,
        msg: &[u8],
        src_port: u16,
        now: u64,
        out: &mut [u8],
    ) -> Option<Reply> {
        let (response, [qd, an, ns, ar]) = header(msg)?;
        if response {
            self.on_response(msg, qd, u32::from(an) + u32::from(ns) + u32::from(ar), now);
            return None;
        }
        // the questions
        let mut asked = Asked::default();
        let mut at = 12;
        for _ in 0..qd {
            let (name, next) = read_name(msg, at)?;
            let q = msg.get(next..next + 4)?;
            at = next + 4;
            if !self.is_ours(&name) {
                continue;
            }
            let (kind, class) = (
                u16::from_be_bytes([q[0], q[1]]),
                u16::from_be_bytes([q[2], q[3]]),
            );
            if class & !TOP != 1 && class & !TOP != t::ANY {
                continue;
            }
            asked.a |= kind == t::A || kind == t::ANY;
            asked.aaaa |= kind == t::AAAA || kind == t::ANY;
            asked.unicast |= class & TOP != 0;
        }
        let q_end = at;
        // the known answers: ours already held by the asker, at least half
        // fresh, aren't sent again (RFC 6762 7.1)
        let mut known = [false; 1 + ADDRS6];
        for _ in 0..an {
            let r = rr_at(msg, at)?;
            at = r.next;
            if self.is_ours(&r.name) && r.ttl >= TTL_HOST / 2 {
                if r.kind == t::A && self.v4.is_some_and(|a| a[..] == *r.data) {
                    known[0] = true;
                }
                for (k, a) in self.v6.iter().enumerate() {
                    if r.kind == t::AAAA && a.is_some_and(|a| a[..] == *r.data) {
                        known[1 + k] = true;
                    }
                }
            }
        }
        if self.phase == Phase::Probe {
            // a simultaneous probe for our name: the tie-break
            if ns > 0 && (asked.a || asked.aaaa) && self.loses(msg, at, ns)? {
                self.step = 0;
                self.next = now + DEFER_MS;
            }
            return None;
        }
        if !(asked.a || asked.aaaa) {
            return None;
        }
        let legacy = src_port != PORT;
        self.answer(msg, q_end, &asked, &known, legacy, out)
    }

    /// Whether a peer's probe (its authority records from `at`) beats
    /// ours: the record lists sorted and compared, the later one wins.
    fn loses(&self, msg: &[u8], mut at: usize, ns: u16) -> Option<bool> {
        let mut theirs = [Rec {
            class: 0,
            kind: 0,
            data: [0; 16],
            len: 0,
        }; PEER_RECORDS];
        let mut n = 0;
        for _ in 0..ns {
            let r = rr_at(msg, at)?;
            at = r.next;
            if !self.is_ours(&r.name) || r.data.len() > 16 || n == PEER_RECORDS {
                continue;
            }
            theirs[n] = Rec {
                class: r.class & !TOP,
                kind: r.kind,
                data: [0; 16],
                len: r.data.len() as u8,
            };
            theirs[n].data[..r.data.len()].copy_from_slice(r.data);
            n += 1;
        }
        theirs[..n].sort_unstable_by(|x, y| x.key().cmp(&y.key()));
        let (ours, m) = self.recs();
        let a = ours[..m].iter().map(Rec::key);
        let b = theirs[..n].iter().map(Rec::key);
        Some(a.cmp(b) == core::cmp::Ordering::Less)
    }

    fn answer(
        &self,
        msg: &[u8],
        q_end: usize,
        asked: &Asked,
        known: &[bool; 1 + ADDRS6],
        legacy: bool,
        out: &mut [u8],
    ) -> Option<Reply> {
        let (wire, wn) = self.wire();
        let mut w = W {
            o: out,
            n: 0,
            name_at: None,
        };
        // a legacy resolver's answer echoes its ID and question, its
        // records short-lived and without the cache-flush bit (RFC 6762 6.7)
        let (ttl, class) = if legacy { (10, 1) } else { (TTL_HOST, TOP | 1) };
        if legacy {
            w.put(&msg[..2])?;
            w.put(&[0x84, 0])?;
            w.put(&msg[4..6])?;
            w.put(&[0, 0, 0, 0, 0, 0])?;
            w.put(&msg[12..q_end])?;
            w.name_at = Some(12);
        } else {
            w.put(&[0, 0, 0x84, 0, 0, 0, 0, 0, 0, 0, 0, 0])?;
        }
        let mut n = 0u16;
        if asked.a
            && let Some(a) = self.v4.filter(|_| !known[0])
        {
            w.rr(&wire[..wn], t::A, class, ttl, &a)?;
            n += 1;
        }
        if asked.aaaa {
            for (k, a) in self.v6.iter().enumerate() {
                if let Some(a) = a.filter(|_| !known[1 + k]) {
                    w.rr(&wire[..wn], t::AAAA, class, ttl, &a)?;
                    n += 1;
                }
            }
        }
        // a family asked for that we don't have: NSEC says so (RFC 6762
        // 6.1), listing the types we do have
        let has6 = self.v6.iter().any(Option::is_some);
        let missing = (asked.a && self.v4.is_none()) || (asked.aaaa && !has6);
        let mut extra = 0u16;
        if missing && !legacy {
            let mut bitmap = [0u8; 4];
            if self.v4.is_some() {
                bitmap[0] |= 0x40;
            }
            if has6 {
                bitmap[3] |= 0x08;
            }
            let bl = if has6 { 4 } else { 1 };
            // the next name: our own, as a pointer once it is written
            let at = w.name_at.unwrap_or(12);
            let mut data = [0u8; 2 + 2 + 4];
            data[..2].copy_from_slice(&(0xC000 | at).to_be_bytes());
            data[2] = 0;
            data[3] = bl as u8;
            data[4..4 + bl].copy_from_slice(&bitmap[..bl]);
            if w.name_at.is_none() {
                // nothing written yet: the record's own name comes first,
                // and its next name points back at it
                w.name_at = Some(u16::try_from(w.n).ok()?);
                let at = w.n as u16;
                data[..2].copy_from_slice(&(0xC000 | at).to_be_bytes());
                w.put(&wire[..wn])?;
            } else {
                w.name(&wire[..wn])?;
            }
            w.put(&t::NSEC.to_be_bytes())?;
            w.put(&(TOP | 1).to_be_bytes())?;
            w.put(&ttl.to_be_bytes())?;
            w.put(&((4 + bl) as u16).to_be_bytes())?;
            w.put(&data[..4 + bl])?;
            extra = 1;
        }
        if n + extra == 0 {
            return None;
        }
        // the NSEC is additional beside answers, the answer when alone
        let (an, ar) = if n == 0 { (extra, 0) } else { (n, extra) };
        w.o[6..8].copy_from_slice(&an.to_be_bytes());
        w.o[10..12].copy_from_slice(&ar.to_be_bytes());
        Some(Reply {
            len: w.n,
            unicast: legacy || asked.unicast,
        })
    }

    fn on_response(&mut self, msg: &[u8], qd: u16, records: u32, now: u64) {
        let Some(mut at) = skip_questions(msg, 12, qd) else {
            return;
        };
        let mut conflict = false;
        for _ in 0..records {
            let Some(r) = rr_at(msg, at) else { return };
            at = r.next;
            if !self.is_ours(&r.name) || r.ttl == 0 {
                continue;
            }
            // our name with an address that isn't ours: someone else holds it
            let mine = match r.kind {
                t::A => self.v4.is_some_and(|a| a[..] == *r.data),
                t::AAAA => self.v6.iter().flatten().any(|a| a[..] == *r.data),
                _ => true,
            };
            conflict |= !mine;
        }
        if !conflict {
            return;
        }
        if self.phase == Phase::Probe {
            self.rename(now);
        } else {
            // claimed already: probe again, and the probe settles who keeps it
            self.phase = Phase::Probe;
            self.step = 0;
            self.next = now;
        }
    }

    /// The name lost: the next `name-N`, probed again (after 5 s once 15
    /// conflicts came within 10 s, RFC 6762 8.1).
    fn rename(&mut self, now: u64) {
        if now.saturating_sub(self.burst_at) > 10_000 {
            self.burst = 0;
            self.burst_at = now;
        }
        self.burst = self.burst.saturating_add(1);
        self.suffix += 1;
        let mut digits = [0u8; 10];
        let mut d = 0;
        let mut s = self.suffix;
        while s > 0 {
            digits[d] = b'0' + (s % 10) as u8;
            s /= 10;
            d += 1;
        }
        let keep = usize::from(self.base_len).min(63 - 1 - d);
        self.label[..keep].copy_from_slice(&self.base[..keep]);
        self.label[keep] = b'-';
        for k in 0..d {
            self.label[keep + 1 + k] = digits[d - 1 - k];
        }
        self.label_len = (keep + 1 + d) as u8;
        self.phase = Phase::Probe;
        self.step = 0;
        self.next = now + if self.burst > 15 { 5000 } else { self.jitter };
    }
}

#[cfg(test)]
mod tests;
