//! ARP for IPv4 over a six-byte link (RFC 826), gratuitous announcements
//! (RFC 5227 §2.3), and a small cache.

use crate::{Ip, Mac};

/// An ARP packet's length (IPv4 over a six-byte link).
pub const LEN: usize = 28;
/// The cache's entries (a station talks to its gateway and a few
/// neighbours).
pub const ENTRIES: usize = 8;
/// How long an entry is believed, in ms (RFC 1122's suggestion is
/// minutes; any frame from the neighbour refreshes it).
pub const FRESH_MS: u32 = 60_000;

/// What an ARP packet says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Arp {
    /// 1: a request, 2: a reply.
    pub op: u16,
    /// The sender's link address.
    pub sha: Mac,
    /// The sender's IP address.
    pub spa: Ip,
    /// The target's link address (zero in a request).
    pub tha: Mac,
    /// The target's IP address.
    pub tpa: Ip,
}

impl Arp {
    /// A request for `tpa` from `(sha, spa)`.
    #[must_use]
    pub fn request(sha: Mac, spa: Ip, tpa: Ip) -> Self {
        Self {
            op: 1,
            sha,
            spa,
            tha: [0; 6],
            tpa,
        }
    }

    /// A gratuitous announcement of `(sha, spa)`: a request for its own
    /// address (RFC 5227 §2.3).
    #[must_use]
    pub fn announce(sha: Mac, spa: Ip) -> Self {
        Self::request(sha, spa, spa)
    }

    /// A probe for `tpa` (RFC 5227 §2.1.1): a request from no address,
    /// asking whether anyone holds `tpa` before we take it.
    #[must_use]
    pub fn probe(sha: Mac, tpa: Ip) -> Self {
        Self::request(sha, [0; 4], tpa)
    }

    /// Whether this packet, heard while probing for `addr` from `me`,
    /// says another host holds or wants `addr` (RFC 5227 §2.1.1: it is
    /// the sender, or another's probe asks for it).
    #[must_use]
    pub fn clashes(&self, me: Mac, addr: Ip) -> bool {
        self.sha != me
            && (self.spa == addr || (self.op == 1 && self.spa == [0; 4] && self.tpa == addr))
    }

    /// The reply to this request from `(sha, spa)`, if it asks for `spa`.
    #[must_use]
    pub fn answer(&self, sha: Mac, spa: Ip) -> Option<Self> {
        (self.op == 1 && self.tpa == spa && self.spa != spa).then_some(Self {
            op: 2,
            sha,
            spa,
            tha: self.sha,
            tpa: self.spa,
        })
    }

    /// Written into `out[..LEN]`.
    pub fn write(&self, out: &mut [u8]) {
        out[..8].copy_from_slice(&[0, 1, 0x08, 0, 6, 4, 0, 0]);
        out[6..8].copy_from_slice(&self.op.to_be_bytes());
        out[8..14].copy_from_slice(&self.sha);
        out[14..18].copy_from_slice(&self.spa);
        out[18..24].copy_from_slice(&self.tha);
        out[24..28].copy_from_slice(&self.tpa);
    }

    /// Read: Ethernet-style hardware, IPv4, a request or a reply.
    #[must_use]
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < LEN || b[..6] != [0, 1, 0x08, 0, 6, 4] {
            return None;
        }
        let op = u16::from_be_bytes([b[6], b[7]]);
        if !matches!(op, 1 | 2) {
            return None;
        }
        let mut a = Self::request([0; 6], [0; 4], [0; 4]);
        a.op = op;
        a.sha.copy_from_slice(&b[8..14]);
        a.spa.copy_from_slice(&b[14..18]);
        a.tha.copy_from_slice(&b[18..24]);
        a.tpa.copy_from_slice(&b[24..28]);
        Some(a)
    }
}

/// Neighbours' link addresses, each with when it was last heard.
#[derive(Clone, Copy, Default)]
pub struct Cache {
    e: [Option<(Ip, Mac, u32)>; ENTRIES],
}

impl Cache {
    /// An empty cache (a constant, so a stack holding one can be a
    /// `static`).
    #[must_use]
    pub const fn new() -> Self {
        Self { e: [None; ENTRIES] }
    }

    /// The link address of `ip`, heard within [`FRESH_MS`] of `now`.
    #[must_use]
    pub fn get(&self, ip: Ip, now: u32) -> Option<Mac> {
        self.e
            .iter()
            .flatten()
            .find(|(i, _, at)| *i == ip && now.wrapping_sub(*at) < FRESH_MS)
            .map(|(_, m, _)| *m)
    }

    /// `ip` is at `mac` as of `now` (its entry refreshed, or the oldest
    /// replaced). A broadcast or zero address, or the unspecified IP, is
    /// never cached.
    pub fn heard(&mut self, ip: Ip, mac: Mac, now: u32) {
        if ip == [0; 4] || mac == [0xFF; 6] || mac == [0; 6] || mac[0] & 1 != 0 {
            return;
        }
        let slot = self
            .e
            .iter()
            .position(|e| e.is_some_and(|(i, _, _)| i == ip))
            .or_else(|| self.e.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                let mut oldest = 0;
                for (k, e) in self.e.iter().enumerate() {
                    if let (Some((_, _, a)), Some((_, _, b))) = (e, self.e[oldest])
                        && now.wrapping_sub(*a) > now.wrapping_sub(b)
                    {
                        oldest = k;
                    }
                }
                oldest
            });
        self.e[slot] = Some((ip, mac, now));
    }
}
