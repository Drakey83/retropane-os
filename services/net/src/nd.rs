//! IPv6's Neighbor Discovery (RFC 4861) and address autoconfiguration
//! (RFC 4862) for a station: router solicitations and advertisements (the
//! prefix, the MTU, DNS servers by RDNSS, RFC 8106), neighbor
//! solicitations and advertisements, MLDv2 reports for the groups it
//! listens on (RFC 3810), and a machine with no I/O that keeps the
//! station's addresses ([`Slaac`]).
//!
//! Rule 0 (Windows Mobile; ours; why it wins):
//! - Addresses: CE built its interface identifier from the MAC (EUI-64),
//!   so the X51v could be followed from network to network by its
//!   address. Ours are RFC 7217's (a keyed hash of the prefix, the network
//!   and a secret: stable on one network, unlinkable across them), and
//!   outgoing connections take a temporary address (RFC 8981) made from a
//!   per-boot seed, replaced daily.
//! - Speed: CE waited out duplicate address detection (a second or more)
//!   before using an address; ours is optimistic (RFC 4429): usable at
//!   once, withdrawn only if a conflict answers.
//! - DNS: CE needed DHCPv6 for its resolvers; ours reads them from the
//!   router's advertisement (RDNSS), one packet, no second protocol.
//! - Safety: every message checked as RFC 4861 7.1 and 6.1 ask (hop limit
//!   255, so it came from this link; the code; the checksum; the options'
//!   lengths), and RFC 4862's two-hour rule, so a forged advertisement
//!   can't cut an address's life to seconds.
//! - Wi-Fi: access points that filter multicast pass a neighbor
//!   solicitation only to stations that reported its group, so ours
//!   reports every solicited-node group it listens on (MLDv2) as each
//!   address appears.

use rp_crypto::HmacSha256;

use crate::Mac;
use crate::ip6::{self, ALL_NODES, ALL_ROUTERS, HEADER, Ip6, Packet, UNSPECIFIED};

/// ICMPv6 message types.
pub mod kind {
    /// Router solicitation.
    pub const RS: u8 = 133;
    /// Router advertisement.
    pub const RA: u8 = 134;
    /// Neighbor solicitation.
    pub const NS: u8 = 135;
    /// Neighbor advertisement.
    pub const NA: u8 = 136;
    /// MLDv2 listener report.
    pub const MLD2: u8 = 143;
}

/// Option types.
mod opt {
    pub const SLLA: u8 = 1;
    pub const TLLA: u8 = 2;
    pub const PREFIX: u8 = 3;
    pub const MTU: u8 = 5;
    pub const RDNSS: u8 = 25;
}

/// How long duplicate address detection waits for an answer (RFC 4861's
/// RetransTimer), ms.
pub const RETRANS_MS: u64 = 1000;
/// Between router solicitations, ms (RFC 4861's RTR_SOLICITATION_INTERVAL).
pub const RS_INTERVAL_MS: u64 = 4000;
/// Router solicitations sent before waiting on the router's own schedule.
pub const RS_MAX: u8 = 3;
/// Prefixes kept (a home network has one, sometimes a second).
pub const PREFIXES: usize = 2;
/// DNS servers kept.
pub const DNS: usize = 3;
/// Neighbors cached.
pub const NEIGHBORS: usize = 8;
/// How long a neighbor's link address is believed, ms.
pub const FRESH_MS: u64 = 60_000;
/// Tries at a new identifier after a conflict (RFC 7217's IDGEN_RETRIES).
pub const IDGEN_RETRIES: u8 = 3;
/// A temporary address's preferred life, ms (RFC 8981: a day).
pub const TEMP_PREFERRED_MS: u64 = 86_400_000;
/// Its valid life, ms (two days).
pub const TEMP_VALID_MS: u64 = 2 * 86_400_000;
/// How long before a temporary address is deprecated its successor is
/// made, ms (RFC 8981's REGEN_ADVANCE, at least 5 s; DAD's wait and some).
pub const REGEN_ADVANCE_MS: u64 = 5_000;
/// RFC 4862 5.5.3 (e)'s two hours, ms.
const TWO_HOURS_MS: u64 = 7_200_000;

/// RFC 7217's interface identifier: the first 8 bytes of HMAC-SHA256
/// keyed by the device's `secret` over the prefix, the link address, the
/// network's name and the conflict counter; a reserved identifier (RFC
/// 5453: all zeros, or the subnet anycast range) moves to the next
/// counter.
#[must_use]
pub fn stable_iid(
    secret: &[u8; 32],
    prefix: &[u8; 8],
    mac: &Mac,
    network: &[u8],
    dad: u8,
) -> [u8; 8] {
    let mut c = dad;
    loop {
        let mut h = HmacSha256::new(secret);
        h.update(prefix);
        h.update(mac);
        h.update(network);
        h.update(&[c]);
        let d = h.finish();
        let mut iid = [0u8; 8];
        iid.copy_from_slice(&d[..8]);
        if !reserved_iid(&iid) {
            return iid;
        }
        c = c.wrapping_add(1);
    }
}

/// RFC 5453's reserved identifiers.
fn reserved_iid(iid: &[u8; 8]) -> bool {
    *iid == [0; 8] || (iid[..7] == [0xFD, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF] && iid[7] >= 0x80)
}

fn join(prefix: &[u8; 8], iid: &[u8; 8]) -> Ip6 {
    let mut a = [0u8; 16];
    a[..8].copy_from_slice(prefix);
    a[8..].copy_from_slice(iid);
    a
}

/// The link-local prefix.
const LINK_LOCAL: [u8; 8] = [0xFE, 0x80, 0, 0, 0, 0, 0, 0];

/// A link-layer address option (`kind` source 1 or target 2).
fn lla(kind: u8, mac: &Mac) -> [u8; 8] {
    [kind, 1, mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]]
}

/// A router solicitation from `src` (`::` while no address is ready: then
/// no link-layer option, RFC 4861 4.1; nor from an optimistic address,
/// RFC 4429 3.2) as a whole packet in `out`.
#[must_use]
pub fn rs(out: &mut [u8], src: &Ip6, mac: Option<&Mac>) -> Option<usize> {
    let mut b = [0u8; 16];
    b[0] = kind::RS;
    let n = match mac {
        Some(m) if *src != UNSPECIFIED => {
            b[8..16].copy_from_slice(&lla(opt::SLLA, m));
            16
        }
        _ => 8,
    };
    ip6::icmp(out, (src, &ALL_ROUTERS), 255, &b[..n])
}

/// A neighbor solicitation for `target` from `src` to its solicited-node
/// group: duplicate address detection when `src` is `::` (no link-layer
/// option), else with ours.
#[must_use]
pub fn ns(out: &mut [u8], src: &Ip6, target: &Ip6, mac: &Mac) -> Option<usize> {
    let mut b = [0u8; 32];
    b[0] = kind::NS;
    b[8..24].copy_from_slice(target);
    let n = if *src == UNSPECIFIED {
        24
    } else {
        b[24..32].copy_from_slice(&lla(opt::SLLA, mac));
        32
    };
    ip6::icmp(out, (src, &ip6::solicited_node(target)), 255, &b[..n])
}

/// A neighbor advertisement for `target` from `src` to `dst` with our
/// link address: `solicited` (an answer to a unicast solicitation) and
/// `over` (override: never from an optimistic address, RFC 4429 3.3).
#[must_use]
pub fn na(
    out: &mut [u8],
    (src, dst): (&Ip6, &Ip6),
    target: &Ip6,
    mac: &Mac,
    solicited: bool,
    over: bool,
) -> Option<usize> {
    let mut b = [0u8; 32];
    b[0] = kind::NA;
    b[4] = (u8::from(solicited) << 6) | (u8::from(over) << 5);
    b[8..24].copy_from_slice(target);
    b[24..32].copy_from_slice(&lla(opt::TLLA, mac));
    ip6::icmp(out, (src, dst), 255, &b)
}

/// The groups an MLDv2 report can name at once here (one per address).
pub const MLD_GROUPS: usize = ADDRS;

/// An MLDv2 report (RFC 3810 5.2) from `src` joining `groups` (each a
/// "change to exclude" record with no sources: listen to all), as a whole
/// packet in `out`: hop limit 1, to `ff02::16`, with the hop-by-hop
/// router alert.
#[must_use]
pub fn mld_report(out: &mut [u8], src: &Ip6, groups: &[Ip6]) -> Option<usize> {
    const ALL_MLD2: Ip6 = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x16];
    let mlen = 8 + 20 * groups.len();
    let n = HEADER + 8 + mlen;
    if n > out.len() || groups.len() > 0xFFFF {
        return None;
    }
    ip6::header(out, (src, &ALL_MLD2), ip6::next::HOP, 1, 8 + mlen);
    // hop-by-hop: next ICMPv6, router alert (MLD), PadN of 0
    out[HEADER..HEADER + 8].copy_from_slice(&[ip6::next::ICMP, 0, 5, 2, 0, 0, 1, 0]);
    let m = &mut out[HEADER + 8..n];
    m.fill(0);
    m[0] = kind::MLD2;
    m[6..8].copy_from_slice(&(groups.len() as u16).to_be_bytes());
    for (k, g) in groups.iter().enumerate() {
        let r = &mut m[8 + 20 * k..28 + 20 * k];
        r[0] = 4;
        r[4..20].copy_from_slice(g);
    }
    let c = crate::fold(crate::sum(
        ip6::pseudo(src, &ALL_MLD2, ip6::next::ICMP, mlen),
        m,
    ));
    m[2..4].copy_from_slice(&c.to_be_bytes());
    Some(n)
}

/// Walks the options after a message's fixed part: each (type, whole
/// option) handed to `f`. `false` for a zero length or an option running
/// past the end (RFC 4861 says the whole message is then dropped).
fn options(mut b: &[u8], mut f: impl FnMut(u8, &[u8])) -> bool {
    while !b.is_empty() {
        if b.len() < 2 {
            return false;
        }
        let n = usize::from(b[1]) * 8;
        if n == 0 || n > b.len() {
            return false;
        }
        f(b[0], &b[..n]);
        b = &b[n..];
    }
    true
}

fn mac_of(o: &[u8]) -> Option<Mac> {
    (o.len() == 8).then(|| [o[2], o[3], o[4], o[5], o[6], o[7]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// A prefix a router advertises.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Prefix {
    /// Its first 64 bits (only /64s make addresses).
    pub prefix: [u8; 8],
    /// Its length in bits.
    pub len: u8,
    /// On-link (L).
    pub on_link: bool,
    /// For autoconfiguration (A).
    pub auto: bool,
    /// Valid life, s (`u32::MAX`: forever).
    pub valid_s: u32,
    /// Preferred life, s.
    pub preferred_s: u32,
}

/// A router advertisement read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ra {
    /// The router's link-local address.
    pub router: Ip6,
    /// How long it is a default router, s (0: it isn't).
    pub lifetime_s: u16,
    /// Addresses by DHCPv6 (M).
    pub managed: bool,
    /// Other settings by DHCPv6 (O).
    pub other: bool,
    /// Its link address, if it said.
    pub mac: Option<Mac>,
    /// The link's MTU, if it said.
    pub mtu: Option<u32>,
    /// Its prefixes (the first [`PREFIXES`]).
    pub prefixes: [Option<Prefix>; PREFIXES],
    /// DNS servers and their life, s (the first [`DNS`]).
    pub dns: [Option<(Ip6, u32)>; DNS],
}

/// A router advertisement checked (from a link-local address, hop limit
/// 255, code 0, the checksum, every option's length) and read.
#[must_use]
pub fn parse_ra(p: &Packet) -> Option<Ra> {
    let (t, code, rest) = ip6::parse_icmp(p).ok()?;
    if t != kind::RA || code != 0 || p.hops != 255 || !ip6::link_local(&p.src) || rest.len() < 12 {
        return None;
    }
    let mut ra = Ra {
        router: p.src,
        lifetime_s: u16::from_be_bytes([rest[2], rest[3]]),
        managed: rest[1] & 0x80 != 0,
        other: rest[1] & 0x40 != 0,
        mac: None,
        mtu: None,
        prefixes: [None; PREFIXES],
        dns: [None; DNS],
    };
    let ok = options(&rest[12..], |t, o| match t {
        opt::SLLA => ra.mac = mac_of(o),
        opt::MTU if o.len() == 8 => ra.mtu = Some(u32_at(o, 4)),
        opt::PREFIX if o.len() == 32 => {
            let mut prefix = [0u8; 8];
            prefix.copy_from_slice(&o[16..24]);
            let pre = Prefix {
                prefix,
                len: o[2],
                on_link: o[3] & 0x80 != 0,
                auto: o[3] & 0x40 != 0,
                valid_s: u32_at(o, 4),
                preferred_s: u32_at(o, 8),
            };
            if let Some(slot) = ra.prefixes.iter_mut().find(|s| s.is_none()) {
                *slot = Some(pre);
            }
        }
        opt::RDNSS if o.len() >= 24 && (o.len() - 8).is_multiple_of(16) => {
            let life = u32_at(o, 4);
            for a in o[8..].chunks(16) {
                if let Some(slot) = ra.dns.iter_mut().find(|s| s.is_none()) {
                    let mut ip = [0u8; 16];
                    ip.copy_from_slice(a);
                    *slot = Some((ip, life));
                }
            }
        }
        _ => {}
    });
    ok.then_some(ra)
}

/// A neighbor solicitation or advertisement read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Nd {
    /// A solicitation for `target`, with the asker's link address if it
    /// gave one (never when it is doing duplicate address detection).
    Ns {
        /// The address asked about.
        target: Ip6,
        /// The asker's link address.
        mac: Option<Mac>,
    },
    /// An advertisement for `target`.
    Na {
        /// The address advertised.
        target: Ip6,
        /// From a router (R).
        router: bool,
        /// An answer to a solicitation (S).
        solicited: bool,
        /// Override (O).
        over: bool,
        /// The target's link address.
        mac: Option<Mac>,
    },
}

/// A neighbor solicitation or advertisement checked as RFC 4861 7.1.1
/// and 7.1.2 ask (hop limit 255, code 0, the checksum, a unicast target,
/// every option's length; a solicitation from `::` only to a
/// solicited-node group and with no link-layer option; a solicited
/// advertisement never to a group) and read.
#[must_use]
pub fn parse_nd(p: &Packet) -> Option<Nd> {
    let (t, code, rest) = ip6::parse_icmp(p).ok()?;
    if code != 0 || p.hops != 255 || rest.len() < 20 || !matches!(t, kind::NS | kind::NA) {
        return None;
    }
    let mut target = [0u8; 16];
    target.copy_from_slice(&rest[4..20]);
    if ip6::multicast(&target) {
        return None;
    }
    let mut mac = None;
    let want = if t == kind::NS { opt::SLLA } else { opt::TLLA };
    if !options(&rest[20..], |o, b| {
        if o == want {
            mac = mac_of(b);
        }
    }) {
        return None;
    }
    if t == kind::NS {
        if p.src == UNSPECIFIED && (mac.is_some() || p.dst != ip6::solicited_node(&target)) {
            return None;
        }
        return Some(Nd::Ns { target, mac });
    }
    let solicited = rest[0] & 0x40 != 0;
    if solicited && ip6::multicast(&p.dst) {
        return None;
    }
    Some(Nd::Na {
        target,
        router: rest[0] & 0x80 != 0,
        solicited,
        over: rest[0] & 0x20 != 0,
        mac,
    })
}

/// Where an address stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// In use while its duplicate address detection waits (RFC 4429).
    Optimistic,
    /// Proven unique and preferred.
    Preferred,
    /// Still valid, but not chosen for new connections.
    Deprecated,
}

/// One of the station's addresses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Addr {
    /// The address.
    pub ip: Ip6,
    /// Where it stands.
    pub state: State,
    /// A temporary address (RFC 8981).
    pub temporary: bool,
    /// When its detection began, ms.
    since: u64,
    /// Valid until (ms; `None`: forever).
    valid_until: Option<u64>,
    /// Preferred until.
    preferred_until: Option<u64>,
    /// Its detection's solicitation still to send.
    ns_due: bool,
    /// Its conflicts so far (the identifier's counter).
    tries: u8,
}

/// Slots: the link-local address, then for each prefix its stable
/// address, its temporary one and the temporary one before it (kept,
/// deprecated, while connections that began on it last: RFC 8981).
const ADDRS: usize = 1 + 3 * PREFIXES;

/// Prefix `p`'s first slot (its stable address; +1 the temporary, +2 the
/// one before).
const fn base(p: usize) -> usize {
    1 + 3 * p
}

/// A station's IPv6 addresses, router, DNS servers and neighbors, kept as
/// a machine with no I/O: [`Slaac::poll`] says what to send, packets go
/// to [`Slaac::on_packet`].
pub struct Slaac {
    mac: Mac,
    secret: [u8; 32],
    seed: [u8; 32],
    network: [u8; 32],
    network_len: u8,
    addrs: [Option<Addr>; ADDRS],
    /// Each prefix slot's prefix.
    prefixes: [Option<[u8; 8]>; PREFIXES],
    router: Option<(Ip6, u64)>,
    dns: [Option<(Ip6, u64)>; DNS],
    mtu: u32,
    rs_sent: u8,
    rs_at: u64,
    rs_done: bool,
    mld_due: bool,
    temp_n: u32,
    neighbors: [Option<(Ip6, Mac, u64)>; NEIGHBORS],
}

impl Slaac {
    /// A station with link address `mac` on the network named `network`
    /// (its SSID, at most 32 bytes), `secret` its device's lasting key
    /// for stable addresses and `seed` this boot's random bytes for
    /// temporary ones (both from ADR-0029's generator), at `now` ms: its
    /// link-local address made and in use (optimistic).
    #[must_use]
    pub fn new(mac: Mac, network: &[u8], secret: [u8; 32], seed: [u8; 32], now: u64) -> Self {
        let mut n = [0u8; 32];
        let len = network.len().min(32);
        n[..len].copy_from_slice(&network[..len]);
        let mut s = Self {
            mac,
            secret,
            seed,
            network: n,
            network_len: len as u8,
            addrs: [None; ADDRS],
            prefixes: [None; PREFIXES],
            router: None,
            dns: [None; DNS],
            mtu: 1280,
            rs_sent: 0,
            rs_at: now,
            rs_done: false,
            mld_due: true,
            temp_n: 0,
            neighbors: [None; NEIGHBORS],
        };
        s.addrs[0] = Some(s.stable(&LINK_LOCAL, 0, now, None, None));
        s
    }

    fn network(&self) -> &[u8] {
        &self.network[..usize::from(self.network_len)]
    }

    fn stable(
        &self,
        prefix: &[u8; 8],
        tries: u8,
        now: u64,
        valid_until: Option<u64>,
        preferred_until: Option<u64>,
    ) -> Addr {
        let iid = stable_iid(&self.secret, prefix, &self.mac, self.network(), tries);
        Addr {
            ip: join(prefix, &iid),
            state: State::Optimistic,
            temporary: false,
            since: now,
            valid_until,
            preferred_until,
            ns_due: true,
            tries,
        }
    }

    fn temporary(
        &mut self,
        prefix: &[u8; 8],
        now: u64,
        valid: Option<u64>,
        preferred: Option<u64>,
        tries: u8,
    ) -> Addr {
        self.temp_n = self.temp_n.wrapping_add(1);
        let mut h = HmacSha256::new(&self.seed);
        h.update(b"RFC 8981 temporary");
        h.update(prefix);
        h.update(&self.temp_n.to_le_bytes());
        let d = h.finish();
        let mut iid = [0u8; 8];
        iid.copy_from_slice(&d[..8]);
        if reserved_iid(&iid) {
            iid[0] ^= 0x01;
        }
        // RFC 8981's DESYNC_FACTOR: up to 10 minutes earlier, so every
        // device on the link doesn't regenerate together
        let desync = u64::from(u16::from_le_bytes([d[8], d[9]]) % 600) * 1000;
        let pref = now + TEMP_PREFERRED_MS - desync;
        Addr {
            ip: join(prefix, &iid),
            state: State::Optimistic,
            temporary: true,
            since: now,
            valid_until: Some(valid.map_or(now + TEMP_VALID_MS, |v| v.min(now + TEMP_VALID_MS))),
            preferred_until: Some(preferred.map_or(pref, |p| p.min(pref))),
            ns_due: true,
            tries,
        }
    }

    /// The station's addresses.
    pub fn addresses(&self) -> impl Iterator<Item = &Addr> {
        self.addrs.iter().flatten()
    }

    /// The default router, while its advertised life lasts.
    #[must_use]
    pub fn router(&self) -> Option<Ip6> {
        self.router.map(|(r, _)| r)
    }

    /// The DNS servers the router named.
    pub fn dns(&self) -> impl Iterator<Item = &Ip6> {
        self.dns.iter().flatten().map(|(a, _)| a)
    }

    /// The link's MTU (1280 until the router says).
    #[must_use]
    pub fn mtu(&self) -> u32 {
        self.mtu
    }

    /// A neighbor's link address, heard within [`FRESH_MS`].
    #[must_use]
    pub fn neighbor(&self, ip: &Ip6, now: u64) -> Option<Mac> {
        self.neighbors
            .iter()
            .flatten()
            .find(|(i, _, at)| i == ip && now.saturating_sub(*at) < FRESH_MS)
            .map(|(_, m, _)| *m)
    }

    fn heard(&mut self, ip: Ip6, mac: Mac, now: u64) {
        if mac[0] & 1 != 0 || ip == UNSPECIFIED || ip6::multicast(&ip) {
            return;
        }
        let slot = self
            .neighbors
            .iter()
            .position(|e| e.is_some_and(|(i, _, _)| i == ip))
            .or_else(|| self.neighbors.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                let mut oldest = 0;
                for (k, e) in self.neighbors.iter().enumerate() {
                    if let (Some((_, _, a)), Some((_, _, b))) = (e, self.neighbors[oldest])
                        && *a < b
                    {
                        oldest = k;
                    }
                }
                oldest
            });
        self.neighbors[slot] = Some((ip, mac, now));
    }

    /// The source address for a packet to `dst` (RFC 6724 in short): the
    /// link-local one for a link-local or link-scope destination; else a
    /// preferred temporary address, then a preferred stable one, then an
    /// optimistic one (RFC 4429 lets it be used). `None` while there is
    /// none of the right scope.
    #[must_use]
    pub fn source(&self, dst: &Ip6) -> Option<Ip6> {
        let link_scope = ip6::link_local(dst) || (ip6::multicast(dst) && dst[1] & 0x0F <= 2);
        if link_scope {
            return self.addrs[0].map(|a| a.ip);
        }
        let global = || self.addrs[1..].iter().flatten();
        global()
            .find(|a| a.temporary && a.state == State::Preferred)
            .or_else(|| global().find(|a| !a.temporary && a.state == State::Preferred))
            .or_else(|| global().find(|a| a.state == State::Optimistic))
            .map(|a| a.ip)
    }

    /// The next packet to send at `now` into `out` (its length), or `None`
    /// when nothing is due: the MLD report when an address appeared, each
    /// new address's detection, router solicitations until one answers.
    /// Call it until `None`. Timers move here too: detection done,
    /// lifetimes spent, temporary addresses renewed.
    pub fn poll(&mut self, now: u64, out: &mut [u8]) -> Option<usize> {
        self.tick(now);
        let ll = self.addrs[0].map_or(UNSPECIFIED, |a| a.ip);
        if self.mld_due {
            self.mld_due = false;
            let mut groups = [[0u8; 16]; MLD_GROUPS];
            let mut n = 0;
            for a in self.addrs.iter().flatten() {
                let g = ip6::solicited_node(&a.ip);
                if !groups[..n].contains(&g) {
                    groups[n] = g;
                    n += 1;
                }
            }
            return mld_report(out, &ll, &groups[..n]);
        }
        let mac = self.mac;
        if let Some(a) = self.addrs.iter_mut().flatten().find(|a| a.ns_due) {
            a.ns_due = false;
            a.since = now;
            let t = a.ip;
            return ns(out, &UNSPECIFIED, &t, &mac);
        }
        if !self.rs_done
            && self.rs_sent < RS_MAX
            && (self.rs_sent == 0 || now >= self.rs_at + RS_INTERVAL_MS)
        {
            self.rs_sent += 1;
            self.rs_at = now;
            // no link-layer option from an optimistic address
            let ready = self.addrs[0].is_some_and(|a| a.state == State::Preferred);
            return rs(out, &ll, ready.then_some(&mac));
        }
        None
    }

    fn tick(&mut self, now: u64) {
        let mut renew = [false; PREFIXES];
        let mut ended = [false; PREFIXES];
        for (k, slot) in self.addrs.iter_mut().enumerate() {
            let Some(a) = slot else { continue };
            if a.valid_until.is_some_and(|v| now >= v) {
                *slot = None;
                if k >= 1 && (k - 1) % 3 == 0 {
                    ended[(k - 1) / 3] = true;
                }
                continue;
            }
            if a.state == State::Optimistic && !a.ns_due && now >= a.since + RETRANS_MS {
                a.state = State::Preferred;
            }
            // the current temporary address near (or past: the station
            // may have slept) its preferred end: renewed, before the
            // deprecation below could hide it
            if k >= 1
                && (k - 1) % 3 == 1
                && a.preferred_until
                    .is_some_and(|p| now + REGEN_ADVANCE_MS >= p)
            {
                a.state = State::Deprecated;
                renew[(k - 1) / 3] = true;
            }
            if a.state != State::Deprecated && a.preferred_until.is_some_and(|p| now >= p) {
                a.state = State::Deprecated;
            }
        }
        // a prefix whose stable address ran out is over, and so is one with
        // no address left: its place is free for it, or another, to come
        for p in 0..PREFIXES {
            let its = base(p)..base(p) + 3;
            if ended[p] || self.addrs[its.clone()].iter().all(Option::is_none) {
                self.addrs[its].fill(None);
                self.prefixes[p] = None;
            }
        }
        for (p, r) in renew.iter().enumerate() {
            let Some(prefix) = self.prefixes[p].filter(|_| *r) else {
                continue;
            };
            // the stable address's lives bound the successor's; a prefix
            // no longer preferred gets no new one (the old is only moved
            // aside, deprecated)
            let (v, pr) =
                self.addrs[base(p)].map_or((None, None), |s| (s.valid_until, s.preferred_until));
            self.addrs[base(p) + 2] = self.addrs[base(p) + 1].take();
            if pr.is_some_and(|pr| pr <= now + REGEN_ADVANCE_MS) {
                continue;
            }
            let t = self.temporary(&prefix, now, v, pr, 0);
            self.addrs[base(p) + 1] = Some(t);
            self.mld_due = true;
        }
        if self.router.is_some_and(|(_, until)| now >= until) {
            self.router = None;
        }
        for d in &mut self.dns {
            if d.is_some_and(|(_, until)| now >= until) {
                *d = None;
            }
        }
    }

    /// An IPv6 packet `p` from link address `from` at `now`: Neighbor
    /// Discovery taken in, and an answer written into `out` when one is
    /// owed (an advertisement for one of our addresses): its length.
    pub fn on_packet(&mut self, p: &Packet, from: Mac, now: u64, out: &mut [u8]) -> Option<usize> {
        // our own multicast, sent back by the access point: our detection
        // heard again would pass for another station's
        if from == self.mac {
            return None;
        }
        if let Some(ra) = parse_ra(p) {
            self.on_ra(&ra, from, now);
            return None;
        }
        match parse_nd(p)? {
            Nd::Ns { target, mac } => {
                let k = self
                    .addrs
                    .iter()
                    .position(|a| a.is_some_and(|a| a.ip == target))?;
                let a = self.addrs[k]?;
                if p.src == UNSPECIFIED {
                    // another station's detection for our address
                    if a.state == State::Optimistic {
                        self.conflict(k, now);
                        return None;
                    }
                    // ours already: defended to all nodes
                    let mac = self.mac;
                    return na(out, (&a.ip, &ALL_NODES), &target, &mac, false, true);
                }
                if let Some(m) = mac {
                    self.heard(p.src, m, now);
                }
                let mac = self.mac;
                na(
                    out,
                    (&a.ip, &p.src),
                    &target,
                    &mac,
                    true,
                    a.state != State::Optimistic,
                )
            }
            Nd::Na { target, mac, .. } => {
                if let Some(k) = self
                    .addrs
                    .iter()
                    .position(|a| a.is_some_and(|a| a.ip == target))
                {
                    // someone else holds it: an optimistic one moves on;
                    // a proven one is kept (RFC 4862 5.4.5 leaves it ours)
                    if self.addrs[k].is_some_and(|a| a.state == State::Optimistic) {
                        self.conflict(k, now);
                    }
                    return None;
                }
                self.heard(target, mac.unwrap_or(from), now);
                None
            }
        }
    }

    fn conflict(&mut self, k: usize, now: u64) {
        let Some(a) = self.addrs[k] else { return };
        let tries = a.tries + 1;
        if tries > IDGEN_RETRIES {
            self.addrs[k] = None;
            return;
        }
        let prefix: [u8; 8] = a.ip[..8].try_into().unwrap_or(LINK_LOCAL);
        self.addrs[k] = Some(if a.temporary {
            self.temporary(&prefix, now, a.valid_until, a.preferred_until, tries)
        } else {
            self.stable(&prefix, tries, now, a.valid_until, a.preferred_until)
        });
        self.mld_due = true;
    }

    fn on_ra(&mut self, ra: &Ra, from: Mac, now: u64) {
        self.rs_done = true;
        let mac = ra.mac.unwrap_or(from);
        self.heard(ra.router, mac, now);
        if ra.lifetime_s != 0 {
            self.router = Some((ra.router, now + u64::from(ra.lifetime_s) * 1000));
        } else if self.router() == Some(ra.router) {
            // (another router's goodbye says nothing of ours)
            self.router = None;
        }
        if let Some(m) = ra.mtu
            && (1280..=1500).contains(&m)
        {
            self.mtu = m;
        }
        for (ip, life) in ra.dns.iter().flatten() {
            let slot = self
                .dns
                .iter()
                .position(|d| d.is_some_and(|(a, _)| a == *ip))
                .or_else(|| self.dns.iter().position(Option::is_none));
            if let Some(s) = slot {
                self.dns[s] = (*life != 0).then(|| (*ip, until(now, *life)));
            }
        }
        for pre in ra.prefixes.iter().flatten() {
            if !pre.auto
                || pre.len != 64
                || pre.preferred_s > pre.valid_s
                || pre.prefix[..2] == [0xFE, 0x80]
            {
                continue;
            }
            self.on_prefix(pre, now);
        }
    }

    fn on_prefix(&mut self, pre: &Prefix, now: u64) {
        let valid = (pre.valid_s != u32::MAX).then(|| now + u64::from(pre.valid_s) * 1000);
        let preferred =
            (pre.preferred_s != u32::MAX).then(|| now + u64::from(pre.preferred_s) * 1000);
        if let Some(p) = self.prefixes.iter().position(|x| *x == Some(pre.prefix)) {
            // RFC 4862 5.5.3 (e): a shorter valid life is taken only past
            // two hours, so a forged advertisement can't end the address
            if let Some(a) = self.addrs[base(p)].as_mut() {
                let remaining = a.valid_until.map_or(u64::MAX, |v| v.saturating_sub(now));
                let received = valid.map_or(u64::MAX, |v| v - now);
                if received > TWO_HOURS_MS || received > remaining {
                    a.valid_until = valid;
                } else if remaining > TWO_HOURS_MS {
                    a.valid_until = Some(now + TWO_HOURS_MS);
                }
                a.preferred_until = preferred;
                if preferred.is_some_and(|p| p <= now) {
                    a.state = State::Deprecated;
                } else if a.state == State::Deprecated {
                    // preferred again; proven only if its detection ran out
                    let proven = !a.ns_due && now >= a.since + RETRANS_MS;
                    a.state = if proven {
                        State::Preferred
                    } else {
                        State::Optimistic
                    };
                }
            }
            return;
        }
        if valid.is_some_and(|v| v <= now) {
            return;
        }
        let Some(p) = self.prefixes.iter().position(Option::is_none) else {
            return;
        };
        self.prefixes[p] = Some(pre.prefix);
        let s = self.stable(&pre.prefix, 0, now, valid, preferred);
        self.addrs[base(p)] = Some(s);
        let t = self.temporary(&pre.prefix, now, valid, preferred, 0);
        self.addrs[base(p) + 1] = Some(t);
        self.mld_due = true;
    }
}

fn until(now: u64, s: u32) -> u64 {
    if s == u32::MAX {
        u64::MAX
    } else {
        now + u64::from(s) * 1000
    }
}

#[cfg(test)]
mod tests;
