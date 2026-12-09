//! IPv4 (RFC 791), ICMP echo (RFC 792) and UDP (RFC 768): building and
//! reading, checksums checked on everything read.

use crate::{Ip, fold, sum};

/// The header's length without options.
pub const HEADER: usize = 20;
/// UDP's header.
pub const UDP: usize = 8;
/// ICMP echo's header.
pub const ECHO: usize = 8;

/// Protocol numbers.
pub mod proto {
    /// ICMP.
    pub const ICMP: u8 = 1;
    /// UDP.
    pub const UDP: u8 = 17;
}

/// Why a packet was not read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bad {
    /// Too short, not version 4, a length that disagrees with the frame.
    Malformed,
    /// A checksum that doesn't hold.
    Checksum,
    /// A fragment (never reassembled: nothing this layer asks for comes in
    /// pieces, and reassembly is an old attack surface).
    Fragment,
}

/// A packet read: its addresses, protocol, time to live, payload.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Packet<'a> {
    /// The sender.
    pub src: Ip,
    /// The destination.
    pub dst: Ip,
    /// The protocol.
    pub proto: u8,
    /// Its time to live.
    pub ttl: u8,
    /// What it carries.
    pub payload: &'a [u8],
}

/// Reads an IPv4 packet: header checksum, lengths, no fragments.
pub fn parse(b: &[u8]) -> Result<Packet<'_>, Bad> {
    if b.len() < HEADER || b[0] >> 4 != 4 {
        return Err(Bad::Malformed);
    }
    let ihl = usize::from(b[0] & 0x0F) * 4;
    let total = usize::from(u16::from_be_bytes([b[2], b[3]]));
    if ihl < HEADER || total < ihl || total > b.len() {
        return Err(Bad::Malformed);
    }
    if fold(sum(0, &b[..ihl])) != 0 {
        return Err(Bad::Checksum);
    }
    let frag = u16::from_be_bytes([b[6], b[7]]);
    // more fragments, or an offset
    if frag & 0x3FFF != 0 {
        return Err(Bad::Fragment);
    }
    Ok(Packet {
        src: [b[12], b[13], b[14], b[15]],
        dst: [b[16], b[17], b[18], b[19]],
        proto: b[9],
        ttl: b[8],
        payload: &b[ihl..total],
    })
}

/// Writes a header for `len` bytes of `proto` from `src` to `dst` into
/// `out[..HEADER]` (don't fragment, time to live 64, identification `id`).
pub fn header(out: &mut [u8], (src, dst): (Ip, Ip), proto: u8, id: u16, len: usize) {
    let total = (HEADER + len) as u16;
    out[..HEADER].copy_from_slice(&[0; HEADER]);
    out[0] = 0x45;
    out[2..4].copy_from_slice(&total.to_be_bytes());
    out[4..6].copy_from_slice(&id.to_be_bytes());
    out[6] = 0x40;
    out[8] = 64;
    out[9] = proto;
    out[12..16].copy_from_slice(&src);
    out[16..20].copy_from_slice(&dst);
    let c = fold(sum(0, &out[..HEADER]));
    out[10..12].copy_from_slice(&c.to_be_bytes());
}

/// The UDP/TCP pseudo-header's sum.
pub(crate) fn pseudo(src: Ip, dst: Ip, proto: u8, len: usize) -> u32 {
    let s = sum(0, &src);
    let s = sum(s, &dst);
    s + u32::from(proto) + len as u32
}

/// A UDP datagram from `src:sport` to `dst:dport` carrying `data`, as a
/// whole IPv4 packet in `out`: its length, `None` if it doesn't fit.
#[must_use]
pub fn udp(
    out: &mut [u8],
    (src, sport): (Ip, u16),
    (dst, dport): (Ip, u16),
    id: u16,
    data: &[u8],
) -> Option<usize> {
    let ulen = UDP + data.len();
    let n = HEADER + ulen;
    if n > out.len() || ulen > 0xFFFF - HEADER {
        return None;
    }
    header(out, (src, dst), proto::UDP, id, ulen);
    let u = &mut out[HEADER..n];
    u[0..2].copy_from_slice(&sport.to_be_bytes());
    u[2..4].copy_from_slice(&dport.to_be_bytes());
    u[4..6].copy_from_slice(&(ulen as u16).to_be_bytes());
    u[6..8].copy_from_slice(&[0, 0]);
    u[UDP..].copy_from_slice(data);
    let mut c = fold(sum(pseudo(src, dst, proto::UDP, ulen), u));
    // RFC 768: a computed zero is sent as all ones
    if c == 0 {
        c = 0xFFFF;
    }
    u[6..8].copy_from_slice(&c.to_be_bytes());
    Some(n)
}

/// A UDP datagram read from a packet: source port, destination port,
/// data; its checksum checked (a zero checksum, "none sent", accepted as
/// RFC 768 allows over IPv4).
pub fn parse_udp<'a>(p: &Packet<'a>) -> Result<(u16, u16, &'a [u8]), Bad> {
    let u = p.payload;
    if p.proto != proto::UDP || u.len() < UDP {
        return Err(Bad::Malformed);
    }
    let ulen = usize::from(u16::from_be_bytes([u[4], u[5]]));
    if ulen < UDP || ulen > u.len() {
        return Err(Bad::Malformed);
    }
    let u = &u[..ulen];
    if u[6..8] != [0, 0] && fold(sum(pseudo(p.src, p.dst, proto::UDP, ulen), u)) != 0 {
        return Err(Bad::Checksum);
    }
    Ok((
        u16::from_be_bytes([u[0], u[1]]),
        u16::from_be_bytes([u[2], u[3]]),
        &u[UDP..],
    ))
}

/// An ICMP echo request (`reply` false) or reply from `src` to `dst`,
/// identifier `ident`, sequence `seq`, carrying `data`, as a whole IPv4
/// packet in `out`.
#[must_use]
pub fn echo(
    out: &mut [u8],
    (src, dst): (Ip, Ip),
    reply: bool,
    (ident, seq): (u16, u16),
    id: u16,
    data: &[u8],
) -> Option<usize> {
    let ilen = ECHO + data.len();
    let n = HEADER + ilen;
    if n > out.len() || ilen > 0xFFFF - HEADER {
        return None;
    }
    header(out, (src, dst), proto::ICMP, id, ilen);
    let m = &mut out[HEADER..n];
    m[0] = if reply { 0 } else { 8 };
    m[1] = 0;
    m[2..4].copy_from_slice(&[0, 0]);
    m[4..6].copy_from_slice(&ident.to_be_bytes());
    m[6..8].copy_from_slice(&seq.to_be_bytes());
    m[ECHO..].copy_from_slice(data);
    let c = fold(sum(0, m));
    m[2..4].copy_from_slice(&c.to_be_bytes());
    Some(n)
}

/// An ICMP echo read from a packet: whether it is a reply, its
/// identifier, sequence and data; checksum checked. Other ICMP messages
/// are `Malformed` here.
pub fn parse_echo<'a>(p: &Packet<'a>) -> Result<(bool, u16, u16, &'a [u8]), Bad> {
    let m = p.payload;
    if p.proto != proto::ICMP || m.len() < ECHO || !matches!(m[0], 0 | 8) || m[1] != 0 {
        return Err(Bad::Malformed);
    }
    if fold(sum(0, m)) != 0 {
        return Err(Bad::Checksum);
    }
    Ok((
        m[0] == 0,
        u16::from_be_bytes([m[4], m[5]]),
        u16::from_be_bytes([m[6], m[7]]),
        &m[ECHO..],
    ))
}
