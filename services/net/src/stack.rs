//! One IPv4 interface's sockets (ADR-0041 S3c): TCP connections, a DNS
//! lookup and ICMP echo answered, over any link that carries Ethernet-type
//! payloads to a link address (the Wi-Fi session, the dock later). The
//! link hands every payload to [`Stack::input`]; [`Stack::poll`] gives the
//! next payload to send and the link address it goes to, resolving the
//! next hop by ARP first (a packet whose hop isn't known yet stays where
//! it is, so TCP's own clock never counts an unsent SYN as lost).
//!
//! Rule 0: Windows CE's stack (and Linux's) queues a packet per unresolved
//! neighbor and drops the queue on a miss; ours asks first and lets the
//! socket's own machine hold the data, so nothing is copied twice and a
//! lost ARP answer costs one retry, not a TCP timeout. The machine has no
//! I/O and no clock of its own (`now` is the caller's, ms): every path is
//! host-tested.

use crate::arp::{self, Arp};
use crate::dhcp::Lease;
use crate::tcp::{self, Tcp};
use crate::{Ip, Mac, dns, ethertype, ip, mdns};

/// ARP asked again for the same hop after this (ms).
pub const ARP_RETRY_MS: u64 = 1_000;
/// A DNS query sent again after this (ms).
pub const DNS_RETRY_MS: u64 = 1_000;
/// Tries per name server before the next (or giving up).
pub const DNS_TRIES: u8 = 3;
/// A call to the whole network sent again after this (ms), and how often.
pub const CALL_RETRY_MS: u64 = 150;
/// Times a call goes out (broadcasts aren't acknowledged past the access
/// point).
pub const CALL_TRIES: u8 = 3;
/// The longest call, and the longest answer kept.
pub const CALL_MAX: usize = 48;
/// The longest echo answered (the data of a 1500-byte packet).
const ECHO_MAX: usize = 1500;

/// A socket's handle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sock(usize);

impl Sock {
    /// A handle for a connection outside the stack (H1: the dock's): `n`
    /// one no stack gives.
    #[must_use]
    pub const fn from_raw(n: usize) -> Self {
        Self(n)
    }
}

/// Why a lookup failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// No address yet, or the network named no name server.
    NoServer,
    /// The name or the server's answer ([`dns::Error`]).
    Dns(dns::Error),
    /// No server answered.
    TimedOut,
}

/// What the stack has done, counted.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Stats {
    /// IPv4 packets taken.
    pub taken: u32,
    /// Packets not for us, broken, or for no socket.
    pub dropped: u32,
    /// Echo requests answered.
    pub echoed: u32,
    /// ARP requests sent.
    pub asked: u32,
}

/// A `.local` name asked for again on the network after this long.
pub const NEAR_RETRY_MS: u64 = 400;
/// The group's link address (RFC 1112 6.4).
const MDNS_MAC: Mac = [0x01, 0x00, 0x5E, 0, 0, 0xFB];

/// A DNS lookup under way.
struct Query {
    q: [u8; 300],
    len: usize,
    port: u16,
    /// Asked of the network itself (a `.local` name), before any server.
    near: bool,
    server: usize,
    tries: u8,
    /// When it was last sent (`None`: not yet).
    at: Option<u64>,
}

/// A call to the whole network under way, and an answer to it.
struct Call {
    msg: [u8; CALL_MAX],
    len: usize,
    /// Our port, and the port called.
    port: u16,
    to: u16,
    tries: u8,
    at: Option<u64>,
    heard: Option<(Ip, [u8; CALL_MAX], usize)>,
}

/// One interface's sockets: `N` TCP connections, each with `TX` bytes to
/// send and `RX` received.
pub struct Stack<const N: usize, const TX: usize, const RX: usize> {
    mac: Mac,
    lease: Option<Lease>,
    arp: arp::Cache,
    /// The hop asked for and when.
    asked: Option<(Ip, u64)>,
    socks: [Option<Tcp<TX, RX>>; N],
    query: Option<Query>,
    resolved: Option<Result<Ip, Error>>,
    call: Option<Call>,
    /// An echo answer waiting: to whom and its length; the packet in
    /// `echo_buf` (built there, never on the stack: the X51v's run
    /// measured it, 2026-12-09).
    echo: Option<(Ip, usize)>,
    echo_buf: [u8; ECHO_MAX],
    id: u16,
    /// What it has done.
    pub stats: Stats,
}

impl<const N: usize, const TX: usize, const RX: usize> Stack<N, TX, RX> {
    /// An interface at link address `mac`, with no address yet. A
    /// constant, so an image keeps its stack in a `static` (its sockets'
    /// buffers made in place, never a temporary the size of all of them
    /// on the stack).
    #[must_use]
    pub const fn new(mac: Mac) -> Self {
        Self {
            mac,
            lease: None,
            arp: arp::Cache::new(),
            asked: None,
            socks: [const { None }; N],
            query: None,
            resolved: None,
            call: None,
            echo: None,
            echo_buf: [0; ECHO_MAX],
            // 0, a valid first ID (RFC 6864), keeps the whole stack zero
            // at start: a `static` of it sits in `.bss`, not stored in the
            // image (R763: 22 KB of the shell's)
            id: 0,
            stats: Stats {
                taken: 0,
                dropped: 0,
                echoed: 0,
                asked: 0,
            },
        }
    }

    /// [`Self::new`]'s made straight in `m`: a stack in lent memory, its
    /// sockets' buffers never on ours.
    pub fn make(m: &mut core::mem::MaybeUninit<Self>, mac: Mac) -> &mut Self {
        rp_hal_mem::in_place!(m, Stack {
            mac: mac,
            lease: None,
            arp: arp::Cache::new(),
            asked: None,
            socks: @each None,
            query: None,
            resolved: None,
            call: None,
            echo: None,
            echo_buf: @each 0,
            id: 0,
            stats: Stats {
                taken: 0,
                dropped: 0,
                echoed: 0,
                asked: 0,
            },
        })
    }

    /// Our link address set (the chip's, known once it is up); every
    /// socket closed, as with a new address.
    pub fn set_mac(&mut self, mac: Mac) {
        self.mac = mac;
        self.set_lease(None);
    }

    /// The address (from DHCP), or none: every socket is closed when it
    /// changes, as their packets would carry the old one.
    pub fn set_lease(&mut self, lease: Option<Lease>) {
        if self.lease.map(|l| l.addr) != lease.map(|l| l.addr) {
            // one at a time: no temporary the size of them all
            for s in &mut self.socks {
                *s = None;
            }
            self.query = None;
            self.call = None;
            self.echo = None;
        }
        self.lease = lease;
    }

    /// A TCP connection to `remote` from our `port` with first sequence
    /// `iss` (both random, ADR-0029); `None` with no address or no free
    /// socket.
    pub fn connect(&mut self, remote: (Ip, u16), port: u16, iss: u32) -> Option<Sock> {
        let me = self.lease?.addr;
        let k = self.socks.iter().position(Option::is_none)?;
        self.socks[k] = Some(Tcp::connect((me, port), remote, iss));
        Some(Sock(k))
    }

    /// The connection behind `s` (write, read, close, its state).
    pub fn tcp(&mut self, s: Sock) -> Option<&mut Tcp<TX, RX>> {
        self.socks.get_mut(s.0)?.as_mut()
    }

    /// The socket given back (its connection forgotten, closed or not).
    pub fn release(&mut self, s: Sock) {
        if let Some(k) = self.socks.get_mut(s.0) {
            *k = None;
        }
    }

    /// Looks up `name`'s IPv4 address from our `port` with query `id` and
    /// DNS-0x20 `case` (all three random); one lookup at a time, a new one
    /// replacing the old. Its answer comes from [`Stack::resolved`].
    ///
    /// A `.local` name is asked of the home network itself first (mDNS,
    /// RFC 6762), then of the servers, as some offices name theirs so. We
    /// ask and never tell: our own name isn't announced (the pick,
    /// 2026-12-25).
    ///
    /// # Errors
    ///
    /// No server to ask, or the name is malformed.
    pub fn resolve(&mut self, name: &str, (id, case, port): (u16, u64, u16)) -> Result<(), Error> {
        let l = self.lease.ok_or(Error::NoServer)?;
        let near = mdns::is_near(name);
        let server = match l.dns.iter().position(Option::is_some) {
            Some(k) => k,
            None if near => l.dns.len(),
            None => return Err(Error::NoServer),
        };
        let mut q = [0u8; 300];
        let len = dns::query(name, id, case, &mut q).map_err(Error::Dns)?;
        self.query = Some(Query {
            q,
            len,
            port,
            near,
            server,
            tries: 0,
            at: None,
        });
        self.resolved = None;
        Ok(())
    }

    /// Calls `msg` (at most [`CALL_MAX`]) to `to` on every machine of the
    /// network, from our `port` (random); one call at a time, until
    /// [`Stack::hush`]. Whoever answers is heard by [`Stack::heard`], and it
    /// is the caller's to check who that is.
    pub fn call(&mut self, msg: &[u8], port: u16, to: u16) {
        let len = msg.len().min(CALL_MAX);
        let mut m = [0; CALL_MAX];
        m[..len].copy_from_slice(&msg[..len]);
        self.call = Some(Call {
            msg: m,
            len,
            port,
            to,
            tries: 0,
            at: None,
            heard: None,
        });
    }

    /// An answer to the call, once: from whom, its bytes and how many.
    pub fn heard(&mut self) -> Option<(Ip, [u8; CALL_MAX], usize)> {
        self.call.as_mut()?.heard.take()
    }

    /// The call over: later answers are nobody's.
    pub fn hush(&mut self) {
        self.call = None;
    }

    /// The lookup's answer, once (`None`: none yet).
    pub fn resolved(&mut self) -> Option<Result<Ip, Error>> {
        self.resolved.take()
    }

    /// A payload the link received (`ethertype`), at `now` ms.
    pub fn input(&mut self, ethertype: u16, payload: &[u8], now: u64) {
        let Some(l) = self.lease else { return };
        match ethertype {
            ethertype::ARP => {
                if let Some(a) = Arp::parse(payload)
                    && a.tpa == l.addr
                {
                    self.arp.heard(a.spa, a.sha, now as u32);
                    if self.asked.is_some_and(|(ip, _)| ip == a.spa) {
                        self.asked = None;
                    }
                }
            }
            ethertype::IPV4 => self.ipv4(&l, payload, now),
            _ => {}
        }
    }

    fn ipv4(&mut self, l: &Lease, payload: &[u8], now: u64) {
        let Ok(p) = ip::parse(payload) else {
            self.stats.dropped += 1;
            return;
        };
        let broadcast = p.dst == [255; 4] || p.dst == subnet_broadcast(l);
        if p.dst != l.addr && !broadcast {
            self.stats.dropped += 1;
            return;
        }
        self.stats.taken += 1;
        match p.proto {
            ip::proto::ICMP => {
                if let Ok((false, ident, seq, data)) = ip::parse_echo(&p)
                    && !broadcast
                    && self.echo.is_none()
                {
                    self.id = self.id.wrapping_add(1);
                    let b = &mut self.echo_buf;
                    if let Some(n) = ip::echo(b, (l.addr, p.src), true, (ident, seq), self.id, data)
                    {
                        self.echo = Some((p.src, n));
                        self.stats.echoed += 1;
                    }
                }
            }
            ip::proto::UDP => {
                let Ok((sport, dport, msg)) = ip::parse_udp(&p) else {
                    self.stats.dropped += 1;
                    return;
                };
                if let Some(c) = self.call.as_mut()
                    && (sport, dport) == (c.to, c.port)
                    && !broadcast
                    && msg.len() <= CALL_MAX
                {
                    let mut m = [0; CALL_MAX];
                    m[..msg.len()].copy_from_slice(msg);
                    c.heard = Some((p.src, m, msg.len()));
                    return;
                }
                let Some(q) = self.query.as_ref() else {
                    self.stats.dropped += 1;
                    return;
                };
                if q.near && (sport, dport) == (mdns::PORT, q.port) && on_link(l, p.src) {
                    let us = |ip| on_link(l, ip) && ip != l.addr;
                    match mdns::answered(&q.q[..q.len], msg, &us) {
                        Some(ip) => {
                            self.resolved = Some(Ok(ip));
                            self.query = None;
                        }
                        None => self.stats.dropped += 1,
                    }
                    return;
                }
                if q.server >= l.dns.len() {
                    self.stats.dropped += 1;
                    return;
                }
                if q.near || sport != 53 || dport != q.port || Some(p.src) != l.dns[q.server] {
                    self.stats.dropped += 1;
                    return;
                }
                let mut addrs = [[0u8; 4]; 4];
                match dns::answer(&q.q[..q.len], msg, &mut addrs) {
                    Ok((0, _)) => self.resolved = Some(Err(Error::Dns(dns::Error::Server(3)))),
                    Ok(_) => self.resolved = Some(Ok(addrs[0])),
                    // not ours (another ID or question): still waiting
                    Err(dns::Error::NotOurs) => return,
                    // this server can't say (it failed, or refused): the
                    // next one is asked at once; only (3) is the name's
                    // own answer
                    Err(dns::Error::Server(c))
                        if c != 3 && l.dns.iter().skip(q.server + 1).any(Option::is_some) =>
                    {
                        if let Some(q) = self.query.as_mut() {
                            q.tries = DNS_TRIES;
                            q.at = None;
                        }
                        return;
                    }
                    Err(e) => self.resolved = Some(Err(Error::Dns(e))),
                }
                self.query = None;
            }
            tcp::PROTO => {
                for s in self.socks.iter_mut().flatten() {
                    s.input(now, &p);
                }
            }
            _ => self.stats.dropped += 1,
        }
    }

    /// The link address `dst`'s packets go to, `None` until ARP has it
    /// (the request goes out from [`Stack::poll`]).
    fn hop(&self, dst: Ip, now: u64) -> Result<Mac, Ip> {
        let Some(l) = self.lease else { return Err(dst) };
        if dst == [255; 4] || dst == subnet_broadcast(&l) {
            return Ok([0xFF; 6]);
        }
        let hop = if on_link(&l, dst) {
            dst
        } else {
            l.router.unwrap_or(dst)
        };
        self.arp.get(hop, now as u32).ok_or(hop)
    }

    /// ARP for `hop` into `out`, unless asked within [`ARP_RETRY_MS`].
    fn ask(&mut self, hop: Ip, now: u64, out: &mut [u8]) -> Option<(Mac, u16, usize)> {
        if self
            .asked
            .is_some_and(|(ip, at)| ip == hop && now.saturating_sub(at) < ARP_RETRY_MS)
        {
            return None;
        }
        let me = self.lease?.addr;
        let b = out.get_mut(..arp::LEN)?;
        Arp::request(self.mac, me, hop).write(b);
        self.asked = Some((hop, now));
        self.stats.asked += 1;
        Some(([0xFF; 6], ethertype::ARP, arp::LEN))
    }

    /// The next payload to send at `now` ms into `out` (call until
    /// `None`): the link address it goes to, its ethertype, its length.
    pub fn poll(&mut self, now: u64, out: &mut [u8]) -> Option<(Mac, u16, usize)> {
        let l = self.lease?;
        // an echo answer first
        if let Some((to, n)) = self.echo {
            match self.hop(to, now) {
                Ok(mac) if n <= out.len() => {
                    out[..n].copy_from_slice(&self.echo_buf[..n]);
                    self.echo = None;
                    return Some((mac, ethertype::IPV4, n));
                }
                Ok(_) => self.echo = None,
                Err(hop) => {
                    if let Some(a) = self.ask(hop, now, out) {
                        return Some(a);
                    }
                }
            }
        }
        // the lookup, sent or sent again
        if let Some(r) = self.dns_poll(&l, now, out) {
            return Some(r);
        }
        if let Some(c) = self.call.as_mut()
            && c.tries < CALL_TRIES
            && c.at
                .is_none_or(|at| now.saturating_sub(at) >= CALL_RETRY_MS)
        {
            (c.tries, c.at) = (c.tries + 1, Some(now));
            self.id = self.id.wrapping_add(1);
            let ends = ((l.addr, c.port), ([255; 4], c.to));
            if let Some(n) = ip::udp(out, ends.0, ends.1, self.id, &c.msg[..c.len]) {
                return Some(([0xFF; 6], ethertype::IPV4, n));
            }
        }
        // the connections whose hop is known
        for k in 0..N {
            let Some(s) = self.socks[k].as_ref() else {
                continue;
            };
            match self.hop(s.remote().0, now) {
                Ok(mac) => {
                    if let Some(n) = self.socks[k].as_mut().and_then(|s| s.poll(now, out)) {
                        return Some((mac, ethertype::IPV4, n));
                    }
                }
                Err(hop) => {
                    if let Some(a) = self.ask(hop, now, out) {
                        return Some(a);
                    }
                }
            }
        }
        None
    }

    fn dns_poll(&mut self, l: &Lease, now: u64, out: &mut [u8]) -> Option<(Mac, u16, usize)> {
        let q = self.query.as_mut()?;
        if q.near {
            if q.at
                .is_some_and(|at| now.saturating_sub(at) < NEAR_RETRY_MS)
            {
                return None;
            }
            if q.tries < DNS_TRIES {
                (q.tries, q.at) = (q.tries + 1, Some(now));
                self.id = self.id.wrapping_add(1);
                let ends = ((l.addr, q.port), (mdns::GROUP4, mdns::PORT));
                let n = ip::udp(out, ends.0, ends.1, self.id, &q.q[..q.len])?;
                return Some((MDNS_MAC, ethertype::IPV4, n));
            }
            // nobody here has the name: the servers next, if any
            (q.near, q.tries, q.at) = (false, 0, None);
            if q.server >= l.dns.len() {
                self.query = None;
                self.resolved = Some(Err(Error::Dns(dns::Error::Server(3))));
                return None;
            }
        }
        if q.at.is_some_and(|at| now.saturating_sub(at) < DNS_RETRY_MS) {
            return None;
        }
        if q.tries >= DNS_TRIES {
            // the next server, or the end
            match l.dns.iter().skip(q.server + 1).position(Option::is_some) {
                Some(k) => {
                    q.server += 1 + k;
                    q.tries = 0;
                }
                None => {
                    self.query = None;
                    self.resolved = Some(Err(Error::TimedOut));
                    return None;
                }
            }
        }
        let server = l.dns[q.server]?;
        let (port, len) = (q.port, q.len);
        match self.hop(server, now) {
            Ok(mac) => {
                self.id = self.id.wrapping_add(1);
                let q = self.query.as_mut()?;
                let n = ip::udp(out, (l.addr, port), (server, 53), self.id, &q.q[..len])?;
                q.tries += 1;
                q.at = Some(now);
                Some((mac, ethertype::IPV4, n))
            }
            Err(hop) => self.ask(hop, now, out),
        }
    }

    /// When [`Stack::poll`] next has something to do on time alone (ms).
    #[must_use]
    pub fn timer(&self) -> Option<u64> {
        let mut t = self.socks.iter().flatten().filter_map(Tcp::timer).min();
        let mut at = |v: u64| t = Some(t.map_or(v, |x| x.min(v)));
        if let Some(q) = &self.query {
            let again = if q.near { NEAR_RETRY_MS } else { DNS_RETRY_MS };
            at(q.at.map_or(0, |a| a + again));
        }
        if let Some(c) = &self.call
            && c.tries < CALL_TRIES
        {
            at(c.at.map_or(0, |a| a + CALL_RETRY_MS));
        }
        if let Some((_, a)) = self.asked {
            at(a + ARP_RETRY_MS);
        }
        if self.echo.is_some() {
            at(0);
        }
        t
    }
}

/// Whether `ip` is on our own network, not through the router.
fn on_link(l: &Lease, ip: Ip) -> bool {
    (0..4).all(|i| ip[i] & l.mask[i] == l.addr[i] & l.mask[i])
}

/// The subnet's broadcast address.
fn subnet_broadcast(l: &Lease) -> Ip {
    let mut b = l.addr;
    for i in 0..4 {
        b[i] |= !l.mask[i];
    }
    b
}

#[cfg(test)]
#[path = "stack_tests.rs"]
mod tests;
