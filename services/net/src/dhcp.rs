//! The DHCP client (RFC 2131, with RFC 4039's Rapid Commit): a machine
//! with no I/O. It writes BOOTP messages; the caller sends each in UDP
//! from port 68 to port 67, to the address [`Do::Send`] names (`None`:
//! broadcast, from 0.0.0.0 until bound), and hands back every UDP payload
//! that arrives on port 68.
//!
//! - **Selecting:** DISCOVER asking Rapid Commit; an ACK with it binds at
//!   once (two messages), an OFFER is answered by REQUEST.
//! - **Rebooting:** with an address remembered from the last lease on this
//!   network, REQUEST it straight away (INIT-REBOOT, §3.2: one round
//!   trip); a NAK or silence falls back to selecting.
//! - **Bound:** renewed at T1 (REQUEST to the server), rebound at T2
//!   (broadcast), given up when the lease ends.
//!
//! Every answer is checked: our transaction ID and address, a whole
//! options field, a usable address and mask; anything else is dropped.

use crate::{Ip, Mac};

/// BOOTP's fixed part, then the magic cookie.
const FIXED: usize = 236;
const MAGIC: [u8; 4] = [99, 130, 83, 99];
/// The shortest message sent (BOOTP's minimum: some servers drop less).
pub const MIN_LEN: usize = 300;
/// The longest message written.
pub const MAX_LEN: usize = 320;
/// The first retry's wait in ms, doubled each try (RFC 2131 §4.1 starts
/// at 4 s for wired networks; a fresh Wi-Fi association is a link known
/// up, so ours starts at 1 s).
pub const RETRY_MS: u64 = 1000;
/// Wait for the answer about a remembered address, asked twice (R888). A
/// server that knows it answers in milliseconds; one that doesn't may keep
/// silent (RFC 2131 4.3.2), so the wait is what asking costs at worst: 1 s,
/// where the usual doubling cost 3.
pub const REBOOT_MS: u64 = 500;
/// Tries before giving up (selecting) or falling back (rebooting).
pub const TRIES: u8 = 4;

/// Message types (option 53).
mod kind {
    pub const DISCOVER: u8 = 1;
    pub const OFFER: u8 = 2;
    pub const REQUEST: u8 = 3;
    pub const ACK: u8 = 5;
    pub const NAK: u8 = 6;
}

/// Options read and written.
mod opt {
    pub const PAD: u8 = 0;
    pub const MASK: u8 = 1;
    pub const ROUTER: u8 = 3;
    pub const DNS: u8 = 6;
    pub const REQUESTED: u8 = 50;
    pub const LEASE: u8 = 51;
    pub const TYPE: u8 = 53;
    pub const SERVER: u8 = 54;
    pub const PARAMS: u8 = 55;
    pub const T1: u8 = 58;
    pub const T2: u8 = 59;
    pub const CLIENT_ID: u8 = 61;
    pub const RAPID: u8 = 80;
    pub const END: u8 = 255;
}

/// A lease: the address and what the network told us with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lease {
    /// Our address.
    pub addr: Ip,
    /// The subnet mask.
    pub mask: Ip,
    /// The default router, if the network named one.
    pub router: Option<Ip>,
    /// Up to two name servers.
    pub dns: [Option<Ip>; 2],
    /// The server that granted it.
    pub server: Ip,
    /// Its length, renewal and rebinding times, in seconds.
    pub secs: u32,
    /// T1.
    pub t1: u32,
    /// T2.
    pub t2: u32,
}

/// Why the client stopped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// No server answered.
    NoAnswer,
    /// The lease ran out without a renewal.
    Expired,
}

/// What the caller does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Do {
    /// Send `out[..n]` to the server (`Some`) or broadcast (`None`).
    Send(usize, Option<Ip>),
    /// Nothing now.
    Wait,
    /// The address is ours: configure it (and announce it by ARP).
    Bound(Lease),
    /// Stopped.
    Failed(Why),
}

/// Where it stands. In each, `n` is the tries so far and `at` (ms) when
/// the last was sent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// DISCOVER sent.
    Selecting {
        /// Tries.
        n: u8,
        /// The last, in ms.
        at: u64,
    },
    /// REQUEST sent for an offer.
    Requesting {
        /// Tries.
        n: u8,
        /// The last, in ms.
        at: u64,
        /// The address offered.
        addr: Ip,
        /// The server that offered it.
        server: Ip,
    },
    /// REQUEST sent for a remembered address.
    Rebooting {
        /// Tries.
        n: u8,
        /// The last, in ms.
        at: u64,
        /// The address asked for.
        addr: Ip,
    },
    /// Bound.
    Bound {
        /// The lease.
        lease: Lease,
        /// When it was granted, in ms.
        at: u64,
        /// 0 bound, 1 renewing (past T1), 2 rebinding (past T2).
        step: u8,
        /// The last REQUEST while renewing or rebinding, in ms.
        sent: u64,
    },
    /// Stopped.
    Failed(Why),
}

/// The client.
pub struct Client {
    mac: Mac,
    xid: u32,
    state: State,
}

impl Client {
    /// Starts on a newly joined network: rebooting with `remembered` (the
    /// last lease's address on this network), else selecting. `xid` is the
    /// transaction ID (any value the caller doesn't repeat soon: it only
    /// matches answers to questions, it protects nothing).
    pub fn start(
        mac: Mac,
        xid: u32,
        remembered: Option<Ip>,
        now: u64,
        out: &mut [u8],
    ) -> (Self, Do) {
        let mut c = Self {
            mac,
            xid,
            state: State::Selecting { n: 0, at: now },
        };
        let d = match remembered {
            Some(addr) => {
                c.state = State::Rebooting {
                    n: 1,
                    at: now,
                    addr,
                };
                c.request(addr, None, None, out)
            }
            None => c.discover(now, out),
        };
        (c, d)
    }

    /// An address set by hand (Windows Mobile's Network Adapters page;
    /// Android's static IP): bound at once to `lease`, which never runs
    /// out and is never renewed, so everything that reads a lease (CHECK,
    /// PING, DETAILS) works the same. `lease`'s times and server are set
    /// here.
    #[must_use]
    pub fn fixed(mac: Mac, mut lease: Lease, now: u64) -> Self {
        lease.server = [0; 4];
        (lease.secs, lease.t1, lease.t2) = (u32::MAX, u32::MAX, u32::MAX);
        Self {
            mac,
            xid: 0,
            state: State::Bound {
                lease,
                at: now,
                step: 0,
                sent: now,
            },
        }
    }

    /// Whether the address was set by hand ([`Self::fixed`]).
    #[must_use]
    pub fn is_fixed(&self) -> bool {
        matches!(self.state, State::Bound { lease, .. } if lease.secs == u32::MAX && lease.server == [0; 4])
    }

    /// Where it stands.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    fn discover(&mut self, now: u64, out: &mut [u8]) -> Do {
        let n = match self.state {
            State::Selecting { n, .. } => n + 1,
            _ => 1,
        };
        self.state = State::Selecting { n, at: now };
        let mut w = Writer::new(out, self.mac, self.xid, [0; 4]);
        w.opt(opt::TYPE, &[kind::DISCOVER]);
        w.opt(opt::RAPID, &[]);
        self.common(&mut w);
        Do::Send(w.end(), None)
    }

    /// A REQUEST for `addr`: from selecting (`server` named), rebooting
    /// (neither), renewing (`ciaddr` ours, sent to `to`).
    fn request(
        &self,
        addr: Ip,
        server: Option<Ip>,
        renew: Option<Option<Ip>>,
        out: &mut [u8],
    ) -> Do {
        let ciaddr = if renew.is_some() { addr } else { [0; 4] };
        let mut w = Writer::new(out, self.mac, self.xid, ciaddr);
        w.opt(opt::TYPE, &[kind::REQUEST]);
        if renew.is_none() {
            w.opt(opt::REQUESTED, &addr);
        }
        if let Some(s) = server {
            w.opt(opt::SERVER, &s);
        }
        self.common(&mut w);
        Do::Send(w.end(), renew.flatten())
    }

    fn common(&self, w: &mut Writer<'_>) {
        w.opt(
            opt::PARAMS,
            &[
                opt::MASK,
                opt::ROUTER,
                opt::DNS,
                opt::LEASE,
                opt::T1,
                opt::T2,
            ],
        );
        let mut id = [1u8; 7];
        id[1..].copy_from_slice(&self.mac);
        w.opt(opt::CLIENT_ID, &id);
    }

    /// A UDP payload that came to port 68.
    pub fn on_packet(&mut self, b: &[u8], now: u64, out: &mut [u8]) -> Do {
        let Some(m) = Message::parse(b, self.xid, &self.mac) else {
            return Do::Wait;
        };
        match (self.state, m.kind) {
            (State::Selecting { .. }, kind::OFFER) => {
                let (Some(server), true) = (m.server, usable(m.yiaddr)) else {
                    return Do::Wait;
                };
                self.state = State::Requesting {
                    n: 1,
                    at: now,
                    addr: m.yiaddr,
                    server,
                };
                self.request(m.yiaddr, Some(server), None, out)
            }
            // Rapid Commit: the ACK answers the DISCOVER
            (State::Selecting { .. }, kind::ACK) if m.rapid => self.bind(&m, now),
            (State::Requesting { addr, server, .. }, kind::ACK)
                if m.yiaddr == addr && m.server.is_none_or(|s| s == server) =>
            {
                self.bind(&m, now)
            }
            (State::Rebooting { addr, .. }, kind::ACK) if m.yiaddr == addr => self.bind(&m, now),
            (State::Bound { lease, step, .. }, kind::ACK) if step > 0 && m.yiaddr == lease.addr => {
                self.bind(&m, now)
            }
            (State::Requesting { .. } | State::Rebooting { .. }, kind::NAK) => {
                self.state = State::Selecting { n: 0, at: now };
                self.discover(now, out)
            }
            (State::Bound { step, .. }, kind::NAK) if step > 0 => {
                self.state = State::Selecting { n: 0, at: now };
                self.discover(now, out)
            }
            _ => Do::Wait,
        }
    }

    fn bind(&mut self, m: &Message, now: u64) -> Do {
        let Some(lease) = m.lease() else {
            return Do::Wait;
        };
        self.state = State::Bound {
            lease,
            at: now,
            step: 0,
            sent: now,
        };
        Do::Bound(lease)
    }

    /// Renew now (Dell's WLAN Utility's Renew IP): a REQUEST to the
    /// server as at T1; its ACK starts the lease's clock again, a NAK
    /// starts over. Nothing unless bound. The lease stays good meanwhile:
    /// with no answer, the usual T1 and T2 follow.
    pub fn renew(&mut self, now: u64, out: &mut [u8]) -> Do {
        if self.is_fixed() {
            // no server to ask: an address set by hand is kept as it is
            return Do::Wait;
        }
        let State::Bound { lease, at, .. } = self.state else {
            return Do::Wait;
        };
        self.state = State::Bound {
            lease,
            at,
            step: 1,
            sent: now,
        };
        let to = (lease.server != [0; 4]).then_some(lease.server);
        self.request(lease.addr, None, Some(to), out)
    }

    /// Time passing: retries, renewal and rebinding, the lease's end.
    pub fn on_tick(&mut self, now: u64, out: &mut [u8]) -> Do {
        let wait = |n: u8| RETRY_MS << (n.saturating_sub(1).min(4));
        match self.state {
            State::Selecting { n, at } if now.saturating_sub(at) >= wait(n) => {
                if n >= TRIES {
                    self.state = State::Failed(Why::NoAnswer);
                    return Do::Failed(Why::NoAnswer);
                }
                self.discover(now, out)
            }
            State::Requesting {
                n,
                at,
                addr,
                server,
            } if now.saturating_sub(at) >= wait(n) => {
                if n >= TRIES {
                    self.state = State::Selecting { n: 0, at: now };
                    return self.discover(now, out);
                }
                self.state = State::Requesting {
                    n: n + 1,
                    at: now,
                    addr,
                    server,
                };
                self.request(addr, Some(server), None, out)
            }
            State::Rebooting { n, at, addr } if now.saturating_sub(at) >= REBOOT_MS => {
                if n >= 2 {
                    self.state = State::Selecting { n: 0, at: now };
                    return self.discover(now, out);
                }
                self.state = State::Rebooting {
                    n: n + 1,
                    at: now,
                    addr,
                };
                self.request(addr, None, None, out)
            }
            State::Bound {
                lease,
                at,
                step,
                sent,
            } => {
                let since = now.saturating_sub(at) / 1000;
                if since >= u64::from(lease.secs) {
                    self.state = State::Failed(Why::Expired);
                    return Do::Failed(Why::Expired);
                }
                // renewing from T1, rebinding from T2; each REQUEST again
                // after a minute, as RFC 2131 §4.4.5 allows
                let want = if since >= u64::from(lease.t2) {
                    2
                } else if since >= u64::from(lease.t1) {
                    1
                } else {
                    0
                };
                if want == 0 || (want == step && now.saturating_sub(sent) < 60_000) {
                    return Do::Wait;
                }
                self.state = State::Bound {
                    lease,
                    at,
                    step: want,
                    sent: now,
                };
                // to the server while renewing; broadcast while rebinding, or when
                // the ACK named no server (never unicast to 0.0.0.0)
                let to = (want == 1 && lease.server != [0; 4]).then_some(lease.server);
                self.request(lease.addr, None, Some(to), out)
            }
            _ => Do::Wait,
        }
    }
}

/// An address a host may take: not zero, broadcast, multicast or
/// loopback.
fn usable(a: Ip) -> bool {
    a != [0; 4] && a != [255; 4] && !(224..=239).contains(&a[0]) && a[0] != 127 && a[0] != 0
}

/// Writes a BOOTP request.
struct Writer<'a> {
    out: &'a mut [u8],
    at: usize,
}

impl<'a> Writer<'a> {
    fn new(out: &'a mut [u8], mac: Mac, xid: u32, ciaddr: Ip) -> Self {
        let n = out.len().min(MAX_LEN);
        out[..n].fill(0);
        out[0] = 1; // request
        out[1] = 1; // Ethernet-style addresses
        out[2] = 6;
        out[4..8].copy_from_slice(&xid.to_be_bytes());
        out[12..16].copy_from_slice(&ciaddr);
        out[28..34].copy_from_slice(&mac);
        out[FIXED..FIXED + 4].copy_from_slice(&MAGIC);
        Self { out, at: FIXED + 4 }
    }

    fn opt(&mut self, code: u8, data: &[u8]) {
        let n = data.len();
        self.out[self.at] = code;
        self.out[self.at + 1] = n as u8;
        self.out[self.at + 2..self.at + 2 + n].copy_from_slice(data);
        self.at += 2 + n;
    }

    fn end(self) -> usize {
        self.out[self.at] = opt::END;
        (self.at + 1).max(MIN_LEN)
    }
}

/// An answer read.
struct Message {
    kind: u8,
    yiaddr: Ip,
    server: Option<Ip>,
    mask: Option<Ip>,
    router: Option<Ip>,
    dns: [Option<Ip>; 2],
    secs: Option<u32>,
    t1: Option<u32>,
    t2: Option<u32>,
    rapid: bool,
}

impl Message {
    fn parse(b: &[u8], xid: u32, mac: &Mac) -> Option<Self> {
        if b.len() < FIXED + 4
            || b[0] != 2
            || b[1] != 1
            || b[2] != 6
            || b[4..8] != xid.to_be_bytes()
            || b[28..34] != *mac
            || b[FIXED..FIXED + 4] != MAGIC
        {
            return None;
        }
        let mut m = Self {
            kind: 0,
            yiaddr: [b[16], b[17], b[18], b[19]],
            server: None,
            mask: None,
            router: None,
            dns: [None; 2],
            secs: None,
            t1: None,
            t2: None,
            rapid: false,
        };
        let ip = |d: &[u8]| -> Option<Ip> { d.get(..4).map(|x| [x[0], x[1], x[2], x[3]]) };
        let u32_of = |d: &[u8]| -> Option<u32> {
            d.get(..4)
                .map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
        };
        let mut at = FIXED + 4;
        loop {
            let code = *b.get(at)?;
            if code == opt::END {
                break;
            }
            if code == opt::PAD {
                at += 1;
                continue;
            }
            let n = usize::from(*b.get(at + 1)?);
            let d = b.get(at + 2..at + 2 + n)?;
            match code {
                opt::TYPE if n == 1 => m.kind = d[0],
                opt::SERVER if n == 4 => m.server = ip(d),
                opt::MASK if n == 4 => m.mask = ip(d),
                opt::ROUTER if n >= 4 => m.router = ip(d),
                opt::DNS if n >= 4 => {
                    m.dns[0] = ip(d);
                    m.dns[1] = d.get(4..).and_then(ip);
                }
                opt::LEASE if n == 4 => m.secs = u32_of(d),
                opt::T1 if n == 4 => m.t1 = u32_of(d),
                opt::T2 if n == 4 => m.t2 = u32_of(d),
                opt::RAPID if n == 0 => m.rapid = true,
                _ => {}
            }
            at += 2 + n;
        }
        (m.kind != 0).then_some(m)
    }

    /// The lease an ACK grants: a usable address, a contiguous mask, a
    /// lease of a minute or more (0xFFFFFFFF: never ends), T1 < T2 < lease
    /// (RFC 2131's defaults where the server sent none or nonsense).
    fn lease(&self) -> Option<Lease> {
        if !usable(self.yiaddr) {
            return None;
        }
        let mask = self.mask.unwrap_or([255, 255, 255, 0]);
        let mbits = u32::from_be_bytes(mask);
        if mbits.leading_ones() + mbits.trailing_zeros() != 32 || mbits == 0 {
            return None;
        }
        let secs = self.secs.unwrap_or(3600).max(60);
        let (mut t1, mut t2) = (self.t1.unwrap_or(secs / 2), self.t2.unwrap_or(secs / 8 * 7));
        if !(t1 < t2 && t2 < secs) {
            (t1, t2) = (secs / 2, secs / 8 * 7);
        }
        Some(Lease {
            addr: self.yiaddr,
            mask,
            router: self.router.filter(|&r| usable(r)),
            dns: self.dns,
            server: self.server.unwrap_or([0; 4]),
            secs,
            t1,
            t2,
        })
    }
}
