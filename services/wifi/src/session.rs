//! One association, from the join to an address (ADR-0041 step S3): the
//! join (`rp_drv_acx100::join`, SAE for WPA3), the 4-way handshake
//! (`rp_wlan`), the address (`rp_net::dhcp`), then the [`Link`] carrying
//! the stack's packets; each a machine already, sequenced here with no
//! I/O. The service's thread gives it what the chip receives, what its
//! sends finished as, and the time; it sends what [`Act::Send`] names.
//!
//! The chip's own steps come first and stay the caller's: the channel and
//! the chip's JOIN (`rp_drv_acx100::join_params`), the association ID
//! given to the firmware on [`Act::Joined`].
//!
//! Rule 0 (Windows Mobile; ours; why it wins): Windows Mobile's join is
//! three programs passing state through the registry and NDIS (the
//! driver, WZC, the DHCP client), and a failure in one shows as "limited
//! connectivity" with nothing said; ours is one machine whose every step
//! ends in a named result ([`Down`]), host-tested end to end against
//! `rp_wlan`'s own access point side.

use core::ops::Range;

use rp_drv_acx100::frame::{self, Bss};
use rp_drv_acx100::join::{self, Join};
use rp_net::arp::{self, Arp};
use rp_net::dhcp::{self, Client, Lease};
use rp_net::{Ip, Mac, ip};
use rp_wlan::ccmp::{self, snap};
use rp_wlan::{Handshake, Igtk, Wpa2, Wpa3, pmf, sae};

use crate::{Keys, Link};

/// How long the 4-way handshake may take once joined (an access point
/// that never starts it, or a wrong password: its message 3 never
/// verifies).
pub const KEYS_MS: u64 = 3000;

/// How the network is entered.
pub enum Secret {
    /// An open network.
    Open,
    /// WPA2-Personal: the network key (`rp_crypto::wpa::psk` of the
    /// password and the name, made once and kept).
    Psk([u8; 32]),
    /// WPA3-Personal: our SAE commit, made with ADR-0029's generator.
    Sae(sae::Commit),
}

/// Why the association ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Down {
    /// The join failed (no answer, refused, SAE's check, sent away).
    Join(join::Why),
    /// The 4-way handshake didn't finish in [`KEYS_MS`] (most often the
    /// wrong password).
    Keys,
    /// No address.
    Address(dhcp::Why),
    /// The address set by hand is another host's (RFC 5227's probe
    /// answered): not taken.
    Clash,
    /// The access point fell silent, or stopped acknowledging us (out of
    /// range, switched off, or it moved channel).
    Lost,
}

/// Joined and nothing at all heard from the access point for this long
/// (not even a beacon, ten a second): it is asked (ms).
pub const QUIET_MS: u64 = 2_000;
/// Joined and nothing heard from it for this long: its next beacon is let
/// through ([`Session::beacon_due`]), before [`QUIET_MS`] would ask (ms).
/// At every fifth beacon, half a second, one still comes in time.
pub const LOOK_MS: u64 = 1_400;
/// Between asks (a null-data frame, which its radio acknowledges by
/// itself), ms.
pub const ASK_MS: u64 = 250;
/// Asks with no acknowledgment before it counts as gone.
pub const ASKS: u8 = 6;
/// Sends to it, each tried eight times by the chip, all unacknowledged for
/// this long though its beacons still come: gone too (it hears us no
/// more), ms.
pub const UNHEARD_MS: u64 = 10_000;
/// At least this many of them in that time.
pub const UNHEARD: u8 = 8;

/// A network's address set by hand (Windows Mobile's Network Adapters
/// page, Android's static IP), kept per network: `addr` instead of DHCP,
/// `dns` instead of the server's (by hand on a DHCP network too). An
/// address of zeros is none: `addr` by DHCP, no gateway, the server's name
/// server (flat, as the app's `WifiAddress` and the card's record: copies,
/// no options to match, R690's room).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Manual {
    /// The address (zeros: by DHCP).
    pub addr: Ip,
    /// The subnet mask.
    pub mask: Ip,
    /// The gateway (zeros: none).
    pub router: Ip,
    /// Name servers by hand (zeros: the server's).
    pub dns: [Ip; 2],
}

impl Manual {
    /// Whether the address is set by hand.
    #[must_use]
    pub fn by_hand(&self) -> bool {
        self.addr != [0; 4]
    }
}

/// Probes for an address set by hand before it is taken (RFC 5227 says
/// three, one to two seconds apart, then two seconds: tuned for wired
/// hubs where hosts start together; on a Wi-Fi link an access point
/// relays a holder's answer in milliseconds, so two, 300 ms apart, then
/// a second's wait, find a clash in 1.3 s instead of ~6).
pub const PROBES: u8 = 2;
/// The gap between probes, ms.
pub const PROBE_GAP_MS: u64 = 300;
/// The wait after the last probe, ms.
pub const PROBE_WAIT_MS: u64 = 1_000;

/// What the caller does.
#[derive(Debug, PartialEq, Eq)]
pub enum Act {
    /// Send `out[..n]` (ready: sealed when the link is).
    Send(usize),
    /// Joined: give the firmware this association ID.
    Joined(u16),
    /// The address is ours (announced by ARP next).
    Up(Lease),
    /// A payload for the stack, in the frame just given; an ARP answer
    /// for it in `out[..n]` to send first, if any.
    Deliver {
        /// Its ethertype.
        ethertype: u16,
        /// Where it lies in the frame.
        at: Range<usize>,
        /// An answer written into `out`.
        reply: Option<usize>,
    },
    /// Nothing now.
    Wait,
    /// The association is over.
    Down(Down),
}

enum Hs<'a> {
    Wpa2(Handshake<'a, Wpa2>),
    Wpa3(Handshake<'a, Wpa3>),
}

impl Hs<'_> {
    fn message1(&mut self, f: &[u8], out: &mut [u8]) -> Result<usize, rp_wlan::Drop> {
        match self {
            Self::Wpa2(h) => h.message1(f, out),
            Self::Wpa3(h) => h.message1(f, out),
        }
    }

    fn message3(
        &mut self,
        f: &[u8],
        out: &mut [u8],
    ) -> Result<(usize, Option<rp_wlan::Keys>), rp_wlan::Drop> {
        match self {
            Self::Wpa2(h) => h.message3(f, out),
            Self::Wpa3(h) => h.message3(f, out),
        }
    }

    fn group1(
        &mut self,
        f: &[u8],
        out: &mut [u8],
    ) -> Result<(usize, rp_wlan::Renewed), rp_wlan::Drop> {
        match self {
            Self::Wpa2(h) => h.group1(f, out),
            Self::Wpa3(h) => h.group1(f, out),
        }
    }
}

enum Sae {
    None,
    Commit(sae::Commit),
    Exchange(sae::Exchange),
}

#[allow(
    clippy::large_enum_variant,
    reason = "one session lives for the association, in the service's static memory (no heap to box into)"
)]
enum Phase<'a> {
    Joining {
        join: Join,
        sae: Sae,
        psk: Option<[u8; 32]>,
    },
    Keys {
        hs: Hs<'a>,
        since: u64,
    },
    Address {
        link: Link,
        dhcp: Option<Client>,
        /// The handshake, kept to answer a repeated message 3 (our
        /// message 4 lost) until the address is ours, and every renewal of
        /// the group key.
        hs: Option<Hs<'a>>,
    },
    Up {
        link: Link,
        dhcp: Client,
        announce: bool,
        hs: Option<Hs<'a>>,
    },
    Down(Down),
}

/// One association of this station with one network.
pub struct Session<'a> {
    sta: Mac,
    /// The network, kept whole (a service that joins again holds no
    /// borrow of it).
    bss: Bss,
    our_rsn: &'a [u8],
    snonce: [u8; 32],
    xid: u32,
    remembered: Option<Ip>,
    seq: u16,
    phase: Phase<'a>,
    /// WPA3's broadcast management frames' check (the IGTK's BIP).
    bip: Option<pmf::Bip>,
    /// An SA Query asked after an unprotected deauthentication: its
    /// transaction ID, the reason the frame gave, when it was first and
    /// last sent (ms).
    query: Option<(u16, u16, u64, u64)>,
    /// The next SA Query's transaction ID.
    query_id: u16,
    /// The network's address and name servers set by hand.
    manual: Manual,
    /// Probes sent for the address set by hand and when the last went
    /// (ms, low 32 bits: only gaps of a second are timed).
    probing: (u8, u32),
    /// When the access point was last heard (any frame of its own, or an
    /// acknowledgment), ms.
    heard_at: u64,
    /// Asks since then unanswered, and when the last went (ms).
    asked: (u8, u64),
    /// Sends unacknowledged in a row while its frames still came: how
    /// many, and since when (ms).
    unheard: (u8, u64),
    /// Whether the access point was last told this station dozes.
    dozing: bool,
    /// Group keys renewed on this association.
    renewals: u16,
}

/// A key no frame is checked by (a unicast deauthentication needs none:
/// BIP covers only broadcast ones).
const NO_IGTK: Igtk = Igtk {
    id: 0,
    ipn: 0,
    key: [0; 16],
};

/// An SA Query asked again after this (ms; 802.11's
/// dot11AssociationSAQueryRetryTimeout, 201 TU).
pub const SA_QUERY_RETRY_MS: u64 = 201;
/// No protected answer in this long and the deauthentication stands
/// (dot11AssociationSAQueryMaximumTimeout, 1000 TU).
pub const SA_QUERY_MAX_MS: u64 = 1_000;

/// The DHCP ports.
const CLIENT: u16 = 68;
const SERVER: u16 = 67;
/// Room for a DHCP message in its UDP and IPv4 headers.
const DHCP_PACKET: usize = dhcp::MAX_LEN + ip::HEADER + ip::UDP;

impl<'a> Session<'a> {
    /// Starts joining `bss` as `sta` at `now` ms (the chip's channel and
    /// JOIN set): the first request into `out`. `our_rsn` is the RSN
    /// element our association request carries (`frame::STA_RSN` or
    /// `frame::STA_RSN_SAE`); `snonce` and `xid` come from ADR-0029's
    /// generator; `remembered` is the last lease's address on this network.
    pub fn start(
        (sta, bss, our_rsn): (Mac, &Bss, &'a [u8]),
        secret: Secret,
        (snonce, xid, remembered): ([u8; 32], u32, Option<Ip>),
        now: u64,
        out: &mut [u8],
    ) -> (Self, Act) {
        let mut slot = None;
        let a = Self::start_in(
            &mut slot,
            (sta, bss, our_rsn),
            secret,
            (snonce, xid, remembered),
            now,
            out,
        );
        let Some(s) = slot else {
            unreachable!("start_in fills its slot")
        };
        (s, a)
    }

    /// [`start`](Self:start) into `slot`, built where it is kept: the
    /// session is ~2 KB, and a copy of it on the way (the tuple, then the
    /// `Option`) put the OS's join past the stack rule (CI 2026-12-11).
    #[inline(never)]
    pub fn start_in(
        slot: &mut Option<Self>,
        (sta, bss, our_rsn): (Mac, &Bss, &'a [u8]),
        secret: Secret,
        (snonce, xid, remembered): ([u8; 32], u32, Option<Ip>),
        now: u64,
        out: &mut [u8],
    ) -> Act {
        let now32 = now as u32;
        let (join, d, sae, psk) = match secret {
            Secret::Open => {
                let (j, d) = Join::start(sta, *bss, now32, out);
                (j, d, Sae::None, None)
            }
            Secret::Psk(pmk) => {
                let (j, d) = Join::start(sta, *bss, now32, out);
                (j, d, Sae::None, Some(pmk))
            }
            Secret::Sae(c) => {
                let (j, d) = Join::start_sae(sta, *bss, now32, &c.body(), out);
                (j, d, Sae::Commit(c), None)
            }
        };
        let s = slot.insert(Self {
            sta,
            bss: *bss,
            our_rsn,
            snonce,
            xid,
            remembered,
            seq: 0,
            phase: Phase::Joining { join, sae, psk },
            bip: None,
            query: None,
            // from the random transaction ID: not guessable from outside
            query_id: (xid >> 16) as u16,
            manual: Manual::default(),
            probing: (0, 0),
            heard_at: now,
            asked: (0, 0),
            unheard: (0, 0),
            dozing: false,
            renewals: 0,
        });
        s.joining(d, now)
    }

    /// A frame while joining (SAE's commit and confirm, the
    /// association): its own frame, so the elliptic-curve work under it
    /// doesn't sit under every other phase's locals (the stack rule).
    #[inline(never)]
    fn joining_frame(&mut self, f: &mut [u8], now: u64, out: &mut [u8]) -> Act {
        let Phase::Joining { join, .. } = &mut self.phase else {
            return Act::Wait;
        };
        let d = join.on_frame(f, now as u32, out);
        self.after_join(d, f, now, out)
    }

    /// Whether management frames are protected (WPA3: SAE's RSN element
    /// requires them).
    fn pmf(&self) -> bool {
        self.bss.sae_ccmp && self.our_rsn.get(20).is_some_and(|c| c & 0x40 != 0)
    }

    /// The network's address and name servers set by hand, taken when the
    /// address is (set before the keys finish: at the join's start).
    pub fn set_manual(&mut self, m: Manual) {
        self.manual = m;
    }

    /// Whether the address is ours.
    #[must_use]
    pub fn up(&self) -> bool {
        matches!(self.phase, Phase::Up { .. })
    }

    /// Whether the access point has been silent long enough that one of its
    /// beacons is wanted, to know it is there and how strong
    /// ([`crate::radio::Beacons`]).
    #[must_use]
    pub fn beacon_due(&self, now: u64) -> bool {
        now.saturating_sub(self.heard_at) >= LOOK_MS
    }

    /// Why it ended, if it has.
    #[must_use]
    pub fn down(&self) -> Option<Down> {
        match self.phase {
            Phase::Down(d) => Some(d),
            _ => None,
        }
    }

    /// The link, once the keys are in place (its counts, the ring's
    /// deadline).
    #[must_use]
    pub fn link(&self) -> Option<&Link> {
        match &self.phase {
            Phase::Address { link, .. } | Phase::Up { link, .. } => Some(link),
            _ => None,
        }
    }

    /// The link, to read the ring's deadline or mark it read.
    pub fn link_mut(&mut self) -> Option<&mut Link> {
        match &mut self.phase {
            Phase::Address { link, .. } | Phase::Up { link, .. } => Some(link),
            _ => None,
        }
    }

    /// A frame the chip received, at `now` ms (opened in place once
    /// keyed): what to do.
    #[inline(never)]
    pub fn on_frame(&mut self, f: &mut [u8], now: u64, out: &mut [u8]) -> Act {
        self.heard(f, now);
        // once joined, the access point sending us away ends it (open and
        // WPA2; under WPA3's protected management frames an unprotected
        // one is checked by SA Query first, ADR-0041 S3b)
        if matches!(
            self.phase,
            Phase::Keys { .. } | Phase::Address { .. } | Phase::Up { .. }
        ) && f.first().is_some_and(|&b| b & 0x0C == 0)
        {
            if self.pmf() && self.link().is_some() {
                return self.protected_mgmt(f, now, out);
            }
            return match frame::parse_answer(f, &self.sta, &self.bss.bssid) {
                Some(frame::Answer::Deauth(r) | frame::Answer::Disassoc(r)) => {
                    let d = Down::Join(join::Why::SentAway(r));
                    self.phase = Phase::Down(d);
                    Act::Down(d)
                }
                _ => Act::Wait,
            };
        }
        match &mut self.phase {
            Phase::Joining { .. } => self.joining_frame(f, now, out),
            Phase::Keys { .. } => self.keys(f, now, out),
            Phase::Address { link, dhcp, hs } => {
                let r = match link.receive(f, out) {
                    Ok(r) => r,
                    // our message 4 lost: the access point repeats message
                    // 3 in the clear, answered from the kept handshake
                    Err(crate::Dropped::Unprotected) => {
                        let Some(h) = hs.as_mut() else {
                            return Act::Wait;
                        };
                        let seq = link.seq();
                        return match eapol(h, (self.sta, self.bss.bssid, seq), f, out) {
                            Some((n, _)) => {
                                link.set_seq((seq + 1) & 0x0FFF);
                                Act::Send(n)
                            }
                            None => Act::Wait,
                        };
                    }
                    Err(_) => return Act::Wait,
                };
                if let Some(n) = r.reply {
                    return Act::Send(n);
                }
                if let Some((snap::EAPOL, at)) = r.deliver {
                    return self.renew_group(r.group, &f[at], out);
                }
                // probing for the address set by hand: another's answer
                // or claim is a clash, and it isn't taken
                if let (true, None, Some((snap::ARP, at))) =
                    (self.manual.by_hand(), dhcp.as_ref(), r.deliver.clone())
                {
                    if Arp::parse(&f[at]).is_some_and(|a| a.clashes(self.sta, self.manual.addr)) {
                        self.phase = Phase::Down(Down::Clash);
                        return Act::Down(Down::Clash);
                    }
                    return Act::Wait;
                }
                let (Some(c), Some((snap::IPV4, at))) = (dhcp.as_mut(), r.deliver) else {
                    return Act::Wait;
                };
                let Some(m) = dhcp_payload(&f[at]) else {
                    return Act::Wait;
                };
                let mut msg = [0u8; dhcp::MAX_LEN];
                let d = c.on_packet(m, now, &mut msg);
                self.dhcp_do(d, &msg, now, out)
            }
            Phase::Up { link, dhcp, .. } => {
                let Ok(r) = link.receive(f, out) else {
                    return Act::Wait;
                };
                let Some((ethertype, at)) = r.deliver else {
                    return Act::Wait;
                };
                if ethertype == snap::EAPOL {
                    return self.renew_group(r.group, &f[at], out);
                }
                if ethertype == snap::IPV4
                    && let Some(m) = dhcp_payload(&f[at.clone()])
                {
                    let mut msg = [0u8; dhcp::MAX_LEN];
                    let d = dhcp.on_packet(m, now, &mut msg);
                    return self.dhcp_do(d, &msg, now, out);
                }
                Act::Deliver {
                    ethertype,
                    at,
                    reply: r.reply,
                }
            }
            Phase::Down(_) => Act::Wait,
        }
    }

    /// Frame `f` counted as a sign of life if it is the access point's own
    /// (its beacons too: the receive ring holds them).
    fn heard(&mut self, f: &[u8], now: u64) {
        if f.get(10..16) == Some(&self.bss.bssid[..]) {
            self.heard_at = now;
            self.asked.0 = 0;
        }
    }

    /// The access point's group key handshake, opened from the link (a
    /// frame to a group is nobody's handshake): the new key in place
    /// beside the old, its answer sealed into `out`.
    #[inline(never)]
    fn renew_group(&mut self, group: bool, body: &[u8], out: &mut [u8]) -> Act {
        let (Phase::Address {
            link, hs: Some(hs), ..
        }
        | Phase::Up {
            link, hs: Some(hs), ..
        }) = &mut self.phase
        else {
            return Act::Wait;
        };
        if group {
            return Act::Wait;
        }
        let mut answer = [0u8; 128];
        let Ok((n, new)) = hs.group1(body, &mut answer) else {
            return Act::Wait;
        };
        // answered under the pairwise key, which a renewal never changes
        let sent = link.send(self.bss.bssid, snap::EAPOL, &answer[..n], out);
        if let Some((id, key)) = new.gtk {
            link.set_group_key(ccmp::Key::new(&key, id));
            self.renewals = self.renewals.saturating_add(1);
        }
        if let Some(i) = new.igtk {
            self.bip = Some(pmf::Bip::new(&i));
        }
        sent.map_or(Act::Wait, Act::Send)
    }

    /// Group keys renewed on this association.
    #[must_use]
    pub fn renewals(&self) -> u16 {
        self.renewals
    }

    /// The access point watched once joined with an address: asked when it
    /// has been silent for [`QUIET_MS`], gone after [`ASKS`] asks, or when
    /// nothing we send is acknowledged for [`UNHEARD_MS`]. `None`: all is
    /// well.
    ///
    /// Rule 0 (Windows Mobile, Linux; ours; why it wins): Windows Mobile's
    /// driver leaves "beacon lost" to the firmware's message, and Linux
    /// counts missed beacons in the kernel's timer; both can call a stalled
    /// host a lost network. Ours counts nothing but time since the access
    /// point's last frame, and only after the frames that waited were
    /// taken ([`crate::radio::serve`]'s order), so the OS's own pauses are
    /// never blamed on the network; an ask costs one frame, and silence is
    /// known in under four seconds instead of at the lease's end.
    fn watch(&mut self, now: u64, out: &mut [u8]) -> Option<Act> {
        if !self.up() {
            return None;
        }
        let (n, since) = self.unheard;
        let deaf = n >= UNHEARD && now.saturating_sub(since) >= UNHEARD_MS;
        if !deaf && now.saturating_sub(self.heard_at) < QUIET_MS {
            return None;
        }
        let (asks, at) = self.asked;
        if deaf || asks >= ASKS {
            if !deaf && now.saturating_sub(at) < ASK_MS {
                return None;
            }
            self.query = None;
            self.phase = Phase::Down(Down::Lost);
            return Some(Act::Down(Down::Lost));
        }
        if asks > 0 && now.saturating_sub(at) < ASK_MS {
            return None;
        }
        self.asked = (asks + 1, now);
        self.doze_frame(self.dozing, out).map(Act::Send)
    }

    /// The chip was started again under this association (its firmware
    /// restarted itself): nothing of ours was lost with it, and the time
    /// it was away isn't the access point's silence.
    pub fn chip_restarted(&mut self, now: u64) {
        self.heard_at = now;
        self.asked = (0, 0);
        self.unheard = (0, 0);
    }

    /// A request of the join's finished (`acked` by the access point or
    /// not), at `now` ms; once joined, a sign of life or of none.
    #[inline(never)]
    pub fn on_sent(&mut self, acked: bool, now: u64, out: &mut [u8]) -> Act {
        if let Phase::Joining { join, .. } = &mut self.phase {
            let d = join.on_sent(acked, now as u32, out);
            return self.joining(d, now);
        }
        if acked {
            self.heard_at = now;
            self.asked.0 = 0;
            self.unheard = (0, 0);
        } else {
            let (n, since) = self.unheard;
            self.unheard = (n.saturating_add(1), if n == 0 { now } else { since });
        }
        Act::Wait
    }

    /// Time passing (`now` ms): the join's and DHCP's retries, the
    /// handshake's limit, the address's start and announcement. Called
    /// until it says [`Act::Wait`].
    #[inline(never)]
    pub fn on_tick(&mut self, now: u64, out: &mut [u8]) -> Act {
        if let Some((id, reason, first, last)) = self.query {
            if now.saturating_sub(first) >= SA_QUERY_MAX_MS {
                // no protected answer: the network really let us go
                let d = Down::Join(join::Why::SentAway(reason));
                self.query = None;
                self.phase = Phase::Down(d);
                return Act::Down(d);
            }
            if now.saturating_sub(last) >= SA_QUERY_RETRY_MS {
                self.query = Some((id, reason, first, now));
                if let Some(n) = self.sa_query(false, id, out) {
                    return Act::Send(n);
                }
            }
        }
        if let Some(a) = self.watch(now, out) {
            return a;
        }
        match &mut self.phase {
            Phase::Joining { join, .. } => {
                let d = join.on_tick(now as u32, out);
                self.joining(d, now)
            }
            Phase::Keys { since, .. } => {
                if now.saturating_sub(*since) >= KEYS_MS {
                    self.phase = Phase::Down(Down::Keys);
                    return Act::Down(Down::Keys);
                }
                Act::Wait
            }
            Phase::Address { dhcp: None, .. } if self.manual.by_hand() => self.probe(now, out),
            Phase::Address { dhcp: None, .. } => {
                let mut msg = [0u8; dhcp::MAX_LEN];
                let (c, d) = Client::start(self.sta, self.xid, self.remembered, now, &mut msg);
                if let Phase::Address { dhcp, .. } = &mut self.phase {
                    *dhcp = Some(c);
                }
                self.dhcp_do(d, &msg, now, out)
            }
            Phase::Address { dhcp: Some(c), .. } => {
                let mut msg = [0u8; dhcp::MAX_LEN];
                let d = c.on_tick(now, &mut msg);
                self.dhcp_do(d, &msg, now, out)
            }
            Phase::Up {
                link,
                dhcp,
                announce,
                ..
            } => {
                if *announce {
                    *announce = false;
                    let lease = match dhcp.state() {
                        dhcp::State::Bound { lease, .. } => lease,
                        _ => return Act::Wait,
                    };
                    let mut b = [0u8; arp::LEN];
                    Arp::announce(self.sta, lease.addr).write(&mut b);
                    return match link.send([0xFF; 6], snap::ARP, &b, out) {
                        Ok(n) => Act::Send(n),
                        Err(_) => Act::Wait,
                    };
                }
                let mut msg = [0u8; dhcp::MAX_LEN];
                let d = dhcp.on_tick(now, &mut msg);
                self.dhcp_do(d, &msg, now, out)
            }
            Phase::Down(_) => Act::Wait,
        }
    }

    /// Renew the address now (Dell's Renew IP): the REQUEST sealed into
    /// `out`; its ACK comes as [`Act::Up`] again. Nothing before the
    /// address is ours.
    pub fn renew(&mut self, now: u64, out: &mut [u8]) -> Act {
        let Phase::Up { dhcp, .. } = &mut self.phase else {
            return Act::Wait;
        };
        let mut msg = [0u8; dhcp::MAX_LEN];
        let d = dhcp.renew(now, &mut msg);
        self.dhcp_do(d, &msg, now, out)
    }

    /// A packet of the stack's to `da` (`ethertype`), sealed into `out`:
    /// its length; `None` before the address is ours.
    pub fn send(
        &mut self,
        da: Mac,
        ethertype: u16,
        payload: &[u8],
        out: &mut [u8],
    ) -> Option<usize> {
        match &mut self.phase {
            Phase::Up { link, .. } => link.send(da, ethertype, payload, out).ok(),
            _ => None,
        }
    }

    /// The join's answer `d` (the frame `f` that brought it).
    fn after_join(&mut self, d: join::Do, f: &[u8], now: u64, out: &mut [u8]) -> Act {
        let Phase::Joining { join, sae, psk } = &mut self.phase else {
            return Act::Wait;
        };
        let d = match d {
            join::Do::SaeCommit => {
                let peer = f
                    .get(frame::AUTH_BODY..)
                    .and_then(|b| b.get(..sae::COMMIT_LEN));
                match (&*sae, peer) {
                    (Sae::Commit(c), Some(p)) => match c.process(p) {
                        Ok(x) => {
                            let mut confirms = [[0u8; join::SAE_CONFIRM]; join::TRIES as usize];
                            for (n, cf) in (1u16..).zip(confirms.iter_mut()) {
                                *cf = x.confirm(n);
                            }
                            *sae = Sae::Exchange(x);
                            join.confirm(&confirms, now as u32, out)
                        }
                        Err(_) => join.sae_failed(),
                    },
                    _ => join.sae_failed(),
                }
            }
            join::Do::SaeConfirm => {
                let peer = f
                    .get(frame::AUTH_BODY..)
                    .and_then(|b| b.get(..sae::CONFIRM_LEN));
                match (&*sae, peer) {
                    (Sae::Exchange(x), Some(p)) => match x.accept(p) {
                        Ok(k) => {
                            // the network key from SAE, for the handshake
                            *psk = Some(k.pmk);
                            join.accepted(now as u32, out)
                        }
                        Err(_) => join.sae_failed(),
                    },
                    _ => join.sae_failed(),
                }
            }
            other => other,
        };
        self.joining(d, now)
    }

    /// The join's next step `d`.
    fn joining(&mut self, d: join::Do, now: u64) -> Act {
        match d {
            join::Do::Send(n) => Act::Send(n),
            join::Do::Wait | join::Do::SaeCommit | join::Do::SaeConfirm => Act::Wait,
            join::Do::Failed(why) => {
                self.phase = Phase::Down(Down::Join(why));
                Act::Down(Down::Join(why))
            }
            join::Do::Joined(aid) => {
                let Phase::Joining { sae, psk, .. } = &self.phase else {
                    return Act::Wait;
                };
                let sae_used = !matches!(sae, Sae::None);
                self.phase = match *psk {
                    None => Phase::Address {
                        link: Link::new(self.sta, self.bss.bssid, Keys::Open, now * 1000),
                        dhcp: None,
                        hs: None,
                    },
                    Some(pmk) => {
                        let args = (
                            pmk,
                            self.bss.bssid,
                            self.sta,
                            self.snonce,
                            self.our_rsn,
                            self.bss.rsn(),
                        );
                        let hs = if sae_used {
                            Hs::Wpa3(Handshake::with(
                                args.0, args.1, args.2, args.3, args.4, args.5,
                            ))
                        } else {
                            Hs::Wpa2(Handshake::with(
                                args.0, args.1, args.2, args.3, args.4, args.5,
                            ))
                        };
                        Phase::Keys { hs, since: now }
                    }
                };
                Act::Joined(aid)
            }
        }
    }

    /// A management frame from our network under WPA3's protected
    /// management frames, keys in place (802.11-2020 11.13): a
    /// deauthentication or disassociation obeyed only when it proves
    /// itself, an unprotected one to us answered with an SA Query (we
    /// leave only if no protected answer comes in [`SA_QUERY_MAX_MS`]),
    /// the network's own SA Query answered, ours ended by its answer.
    #[inline(never)]
    fn protected_mgmt(&mut self, f: &mut [u8], now: u64, out: &mut [u8]) -> Act {
        if f.len() < 24 || f[10..16] != self.bss.bssid || f[16..22] != self.bss.bssid {
            return Act::Wait;
        }
        let group = f[4] & 1 != 0;
        if !group && f[4..10] != self.sta {
            return Act::Wait;
        }
        // the phase's link and the BIP: disjoint fields
        let link = match &mut self.phase {
            Phase::Address { link, .. } | Phase::Up { link, .. } => link,
            _ => return Act::Wait,
        };
        let Some(pairwise) = link.pairwise_mut() else {
            return Act::Wait;
        };
        match f[0] {
            0xA0 | 0xC0 => {
                let verdict = match &mut self.bip {
                    Some(bip) => pmf::judge(f, pairwise, bip),
                    // a broadcast one with no IGTK to check it by
                    None if group => pmf::Verdict::Ignore,
                    None => pmf::judge(f, pairwise, &mut pmf::Bip::new(&NO_IGTK)),
                };
                match verdict {
                    pmf::Verdict::Leave(r) => {
                        let d = Down::Join(join::Why::SentAway(r));
                        self.query = None;
                        self.phase = Phase::Down(d);
                        Act::Down(d)
                    }
                    pmf::Verdict::Query if self.query.is_none() => {
                        let reason = u16::from_le_bytes([f[24], f[25]]);
                        let id = self.query_id;
                        self.query_id = self.query_id.wrapping_add(1);
                        self.query = Some((id, reason, now, now));
                        self.sa_query(false, id, out).map_or(Act::Wait, Act::Send)
                    }
                    _ => Act::Wait,
                }
            }
            // an action frame, sealed: SA Query either way
            0xD0 if !group && f[1] & 0x40 != 0 => {
                let Ok(body) = pairwise.open(f) else {
                    return Act::Wait;
                };
                match pmf::sa_query_of(&f[body]) {
                    Some((false, id)) => self.sa_query(true, id, out).map_or(Act::Wait, Act::Send),
                    Some((true, id)) if self.query.is_some_and(|q| q.0 == id) => {
                        // the network still holds our keys: the frame was forged
                        self.query = None;
                        Act::Wait
                    }
                    _ => Act::Wait,
                }
            }
            _ => Act::Wait,
        }
    }

    /// The access point told this station dozes (`doze`) or is awake: a
    /// null-data frame to it with the power-management bit as the mode
    /// (802.11-2020 11.2.3: a station's mode changes only by a frame it
    /// sends; the firmware sends none, wifistart-96) into `out`. Its
    /// length, or `None` before the address is ours (the join's own frames
    /// go awake).
    pub fn doze_frame(&mut self, doze: bool, out: &mut [u8]) -> Option<usize> {
        let (sta, bssid) = (self.sta, self.bss.bssid);
        if !self.up() || out.len() < 24 {
            return None;
        }
        self.dozing = doze;
        let l = self.link_mut()?;
        let seq = (l.seq() + 1) & 0x0FFF;
        l.set_seq(seq);
        let f = &mut out[..24];
        f.fill(0);
        f[0] = 0x48;
        f[1] = 0x01 | if doze { 0x10 } else { 0 };
        f[4..10].copy_from_slice(&bssid);
        f[10..16].copy_from_slice(&sta);
        f[16..22].copy_from_slice(&bssid);
        f[22..24].copy_from_slice(&(seq << 4).to_le_bytes());
        Some(24)
    }

    /// Leaves the network: a deauthentication (reason 3, leaving) to the
    /// access point into `out`, sealed by the pairwise key under WPA3's
    /// protected management frames (an unsealed one is ignored there, and
    /// the router then refuses this station's next join with status 30
    /// until its SA Query times out, as the X51v met on 2026-12-09). Its
    /// length, or `None` when not joined; the session is down either way.
    pub fn leave(&mut self, out: &mut [u8]) -> Option<usize> {
        let pmf = self.pmf();
        let (sta, bssid) = (self.sta, self.bss.bssid);
        let joined = matches!(
            self.phase,
            Phase::Keys { .. } | Phase::Address { .. } | Phase::Up { .. }
        );
        let seq = self.link().map_or(self.seq, Link::seq);
        let n = if joined && out.len() >= 26 {
            let f = &mut out[..26];
            f.fill(0);
            f[0] = 0xC0;
            f[4..10].copy_from_slice(&bssid);
            f[10..16].copy_from_slice(&sta);
            f[16..22].copy_from_slice(&bssid);
            f[22..24].copy_from_slice(&(seq << 4).to_le_bytes());
            f[24] = 3;
            match self.link_mut() {
                Some(l) if pmf => {
                    let m = l.pairwise_mut().and_then(|k| k.seal(out, 26).ok());
                    l.set_seq((seq + 1) & 0x0FFF);
                    m
                }
                _ => Some(26),
            }
        } else {
            None
        };
        self.query = None;
        self.phase = Phase::Down(Down::Join(join::Why::SentAway(3)));
        n
    }

    /// An SA Query request or response with transaction `id`, sealed by
    /// the pairwise key into `out`: its length.
    fn sa_query(&mut self, response: bool, id: u16, out: &mut [u8]) -> Option<usize> {
        let (sta, bssid) = (self.sta, self.bss.bssid);
        let link = self.link_mut()?;
        let seq = link.seq();
        let n = pmf::sa_query(&sta, &bssid, seq, response, id, out)?;
        let n = link.pairwise_mut()?.seal(out, n).ok()?;
        link.set_seq((seq + 1) & 0x0FFF);
        Some(n)
    }

    /// A frame during the 4-way handshake.
    #[inline(never)]
    fn keys(&mut self, f: &mut [u8], now: u64, out: &mut [u8]) -> Act {
        let Phase::Keys { hs, .. } = &mut self.phase else {
            return Act::Wait;
        };
        let Some((n, keys)) = eapol(hs, (self.sta, self.bss.bssid, self.seq), f, out) else {
            return Act::Wait;
        };
        self.seq = (self.seq + 1) & 0x0FFF;
        // message 4 goes in the clear; everything after is sealed
        if let Some(k) = keys {
            self.bip = k.igtk.as_ref().map(pmf::Bip::new);
            // the link's ring clock counts microseconds
            let link = keyed(self.sta, self.bss.bssid, &k, now * 1000, self.seq);
            self.enter_address(link);
        }
        Act::Send(n)
    }

    /// The handshake done: on to an address over `link`, the handshake kept.
    /// (Apart from [`keyed`]: together their frames passed 4 KiB.)
    #[inline(never)]
    fn enter_address(&mut self, link: Link) {
        if let Phase::Keys { hs, .. } = core::mem::replace(&mut self.phase, Phase::Down(Down::Keys))
        {
            self.phase = Phase::Address {
                link,
                dhcp: None,
                hs: Some(hs),
            };
        }
    }

    /// DHCP's step `d` (its message in `msg`).
    #[inline(never)]
    fn dhcp_do(&mut self, d: dhcp::Do, msg: &[u8], _now: u64, out: &mut [u8]) -> Act {
        match d {
            dhcp::Do::Wait => Act::Wait,
            dhcp::Do::Bound(lease) => self.bound(lease),
            dhcp::Do::Failed(w) => {
                self.phase = Phase::Down(Down::Address(w));
                Act::Down(Down::Address(w))
            }
            dhcp::Do::Send(n, to) => {
                let (src, dst) = match (&self.phase, to) {
                    (Phase::Up { dhcp, .. }, Some(server)) => match dhcp.state() {
                        dhcp::State::Bound { lease, .. } => (lease.addr, server),
                        _ => ([0; 4], server),
                    },
                    _ => ([0; 4], [0xFF; 4]),
                };
                let mut pkt = [0u8; DHCP_PACKET];
                let Some(p) = ip::udp(&mut pkt, (src, CLIENT), (dst, SERVER), 1, &msg[..n]) else {
                    return Act::Wait;
                };
                let link = match &mut self.phase {
                    Phase::Address { link, .. } | Phase::Up { link, .. } => link,
                    _ => return Act::Wait,
                };
                match link.send([0xFF; 6], snap::IPV4, &pkt[..p], out) {
                    Ok(l) => Act::Send(l),
                    Err(_) => Act::Wait,
                }
            }
        }
    }

    /// The address set by hand: probed for ([`PROBES`]), then taken as a
    /// lease that never ends.
    fn probe(&mut self, now: u64, out: &mut [u8]) -> Act {
        let m = self.manual;
        let (n, at) = self.probing;
        let since = u64::from((now as u32).wrapping_sub(at));
        if n >= PROBES {
            if since < PROBE_WAIT_MS {
                return Act::Wait;
            }
            let lease = Lease {
                addr: m.addr,
                mask: m.mask,
                router: (m.router != [0; 4]).then_some(m.router),
                dns: [None; 2],
                server: [0; 4],
                secs: 0,
                t1: 0,
                t2: 0,
            };
            let c = Client::fixed(self.sta, lease, now);
            let dhcp::State::Bound { lease, .. } = c.state() else {
                return Act::Wait;
            };
            if let Phase::Address { dhcp, .. } = &mut self.phase {
                *dhcp = Some(c);
            }
            return self.bound(lease);
        }
        if n > 0 && since < PROBE_GAP_MS {
            return Act::Wait;
        }
        self.probing = (n + 1, now as u32);
        let mut b = [0u8; arp::LEN];
        Arp::probe(self.sta, m.addr).write(&mut b);
        let Phase::Address { link, .. } = &mut self.phase else {
            return Act::Wait;
        };
        match link.send([0xFF; 6], snap::ARP, &b, out) {
            Ok(l) => Act::Send(l),
            Err(_) => Act::Wait,
        }
    }

    /// The address is ours: the link answers for it, the announcement
    /// goes next tick. Name servers set by hand take the place of the
    /// server's (at each renewal too).
    fn bound(&mut self, mut lease: Lease) -> Act {
        for (d, m) in lease.dns.iter_mut().zip(self.manual.dns) {
            if m != [0; 4] {
                *d = Some(m);
            }
        }
        let phase = core::mem::replace(&mut self.phase, Phase::Down(Down::Keys));
        self.phase = match phase {
            Phase::Address {
                mut link,
                dhcp: Some(dhcp),
                hs,
            } => {
                link.set_address(Some(lease.addr));
                Phase::Up {
                    link,
                    dhcp,
                    announce: true,
                    hs,
                }
            }
            other => other,
        };
        Act::Up(lease)
    }
}

/// A DHCP message to our client port in IPv4 packet `p`, its checksum
/// checked.
fn dhcp_payload(p: &[u8]) -> Option<&[u8]> {
    let p = ip::parse(p).ok()?;
    match ip::parse_udp(&p) {
        Ok((SERVER, CLIENT, m)) => Some(m),
        _ => None,
    }
}

/// The link under the handshake's keys.
#[inline(never)]
fn keyed(sta: Mac, bssid: Mac, k: &rp_wlan::Keys, now_us: u64, seq: u16) -> Link {
    let mut link = Link::new(
        sta,
        bssid,
        Keys::Ccmp {
            pairwise: ccmp::Key::new(&k.tk, 0),
            group: ccmp::Key::new(&k.gtk, k.gtk_id),
        },
        now_us,
    );
    link.set_seq(seq);
    link
}

/// An EAPOL-Key frame from the access point (unprotected, to us) taken by
/// the handshake `hs`: its answer as a data frame from `sta` with sequence
/// number `seq + 1` in `out`, and the keys when message 3 gave them.
fn eapol(
    hs: &mut Hs<'_>,
    (sta, bssid, seq): (Mac, Mac, u16),
    f: &[u8],
    out: &mut [u8],
) -> Option<(usize, Option<rp_wlan::Keys>)> {
    let (da, ap) = ccmp::from_ds(f)?;
    if ap != bssid || da != sta || f[1] & 0x40 != 0 {
        return None;
    }
    let hl = ccmp::header_len(f)?;
    let Some((snap::EAPOL, body)) = f.get(hl..).and_then(snap::parse) else {
        return None;
    };
    let mut answer = [0u8; 160];
    let (m, keys) = match hs.message1(body, &mut answer) {
        Ok(m) => (m, None),
        Err(_) => hs.message3(body, &mut answer).ok()?,
    };
    let n = ccmp::to_ds(
        &sta,
        &bssid,
        &bssid,
        (seq + 1) & 0x0FFF,
        snap::EAPOL,
        &answer[..m],
        out,
    )?;
    Some((n, keys))
}

#[cfg(test)]
#[path = "session_tests.rs"]
pub(crate) mod tests;
