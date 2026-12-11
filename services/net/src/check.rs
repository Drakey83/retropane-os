//! The connection check (the owner, 2026-12-11: "the wifi said it was
//! working but i have no way to check it"): from a joined network's
//! lease, three answers in about a second, each its own line, so a
//! failure says where the path broke.
//!
//! 1. **The router**: found by ARP, then one ping; its round trip.
//! 2. **A name looked up**: one query through the network's name server
//!    (the router forwards it, so an answer means the router reaches the
//!    internet's name system); its round trip.
//! 3. **The internet**: one ping to the address that name gave; its
//!    round trip.
//!
//! Iterate, don't imitate (rule 0). Windows Mobile 5 had no check at all;
//! Dell's WLAN Utility on the X51v had a Ping page (an address typed in, 32
//! bytes, "Request timed out" or a time). Android (and iOS) fetch a web
//! page from the vendor's own server in the background, which answers
//! only "online or not" and tells the vendor each time. Ours asks the
//! three questions in order and says which hop failed ("router answers,
//! no name server" is a different fix from "no router"), costs three
//! small exchanges, no web page and no account, and only when asked; the
//! lookup carries a random ID, port and letter case (DNS-0x20) from the
//! caller's generator, as the stack's own lookups do.
//!
//! No I/O and no clock of its own (`now` is the caller's, ms): the caller
//! hands every received payload to [`Check::input`] and sends what
//! [`Check::poll`] gives; every path is host-tested.

use crate::arp::{self, Arp};
use crate::dhcp::Lease;
use crate::{Ip, Mac, dns, ethertype, ip};

/// The name looked up, then pinged: a public resolver's own name, whose
/// address answers ping (Claude's call, the owner's delegation
/// 2026-11-30: a check needs a host that answers; this one is run for
/// exactly that, and the name lookup itself is the second question).
pub const NAME: &str = "one.one.one.one";
/// Each question's wait for an answer (ms).
pub const WAIT_MS: u64 = 1_000;
/// Tries for each question.
pub const TRIES: u8 = 2;
/// The pings' identifier.
const IDENT: u16 = 0x5243;
/// The pings' data: 32 bytes, as Windows' ping.
const DATA: [u8; 32] = *b"RetroPane connection check......";

/// One question's answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// Not asked yet, or asked and waiting.
    Waiting,
    /// Answered in this many ms.
    Ms(u32),
    /// No answer in [`TRIES`] tries.
    None,
    /// Not asked: an earlier question failed (or the network named no
    /// router or no name server).
    Skipped,
}

/// The three answers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Answers {
    /// The router's ping.
    pub router: Answer,
    /// The name's lookup.
    pub lookup: Answer,
    /// The internet's ping.
    pub internet: Answer,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    /// The router's link address asked for.
    Arp,
    /// The router pinged.
    RouterPing,
    /// The name server's link address asked for (on the network, not the
    /// router: a name server of its own).
    ServerArp,
    /// The name asked.
    Lookup,
    /// The name's address pinged.
    NetPing(Ip),
    /// Over.
    Done,
}

/// A check under way.
pub struct Check {
    me: Mac,
    lease: Lease,
    stage: Stage,
    router_mac: Mac,
    server: Ip,
    server_mac: Mac,
    /// The last send (`None`: the stage's first not sent yet).
    sent: Option<u64>,
    tries: u8,
    q: [u8; 64],
    qlen: usize,
    port: u16,
    id: u16,
    answers: Answers,
}

impl Check {
    /// A check from our link address `me` over `lease`, with random `(id,
    /// case, port)` for the lookup.
    #[must_use]
    pub fn new(me: Mac, lease: Lease, (id, case, port): (u16, u64, u16)) -> Self {
        let mut q = [0u8; 64];
        let qlen = dns::query(NAME, id, case, &mut q).unwrap_or(0);
        let server = lease.dns.iter().flatten().next().copied().unwrap_or([0; 4]);
        let mut c = Self {
            me,
            lease,
            stage: Stage::Arp,
            router_mac: [0; 6],
            server,
            server_mac: [0; 6],
            sent: None,
            tries: 0,
            q,
            qlen,
            port: port | 0xC000,
            id,
            answers: Answers {
                router: Answer::Waiting,
                lookup: Answer::Waiting,
                internet: Answer::Waiting,
            },
        };
        if lease.router.is_none() {
            c.answers = Answers {
                router: Answer::Skipped,
                lookup: Answer::Skipped,
                internet: Answer::Skipped,
            };
            c.stage = Stage::Done;
        }
        c
    }

    /// The answers so far.
    #[must_use]
    pub fn answers(&self) -> Answers {
        self.answers
    }

    /// Whether every question is answered.
    #[must_use]
    pub fn done(&self) -> bool {
        self.stage == Stage::Done
    }

    fn router(&self) -> Ip {
        self.lease.router.unwrap_or([0; 4])
    }

    fn on_net(&self, a: Ip) -> bool {
        (0..4).all(|i| a[i] & self.lease.mask[i] == self.lease.addr[i] & self.lease.mask[i])
    }

    /// Into `next`, its clock started.
    fn to(&mut self, next: Stage) {
        self.stage = next;
        self.sent = None;
        self.tries = 0;
    }

    /// After the router answered: the name server's hop next.
    fn after_router(&mut self) {
        if self.qlen == 0 || self.server == [0; 4] {
            self.answers.lookup = Answer::Skipped;
            self.answers.internet = Answer::Skipped;
            self.to(Stage::Done);
        } else if self.server != self.router() && self.on_net(self.server) {
            self.to(Stage::ServerArp);
        } else {
            self.server_mac = self.router_mac;
            self.to(Stage::Lookup);
        }
    }

    /// A payload the link received (`ethertype`), at `now` ms.
    pub fn input(&mut self, ethertype: u16, payload: &[u8], now: u64) {
        let rtt = now.saturating_sub(self.sent.unwrap_or(now)) as u32;
        match (self.stage, ethertype) {
            (Stage::Arp | Stage::ServerArp, ethertype::ARP) => {
                let Some(a) = Arp::parse(payload) else { return };
                let want = if self.stage == Stage::Arp {
                    self.router()
                } else {
                    self.server
                };
                if a.op != 2 || a.spa != want || a.tpa != self.lease.addr {
                    return;
                }
                if self.stage == Stage::Arp {
                    self.router_mac = a.sha;
                    self.to(Stage::RouterPing);
                } else {
                    self.server_mac = a.sha;
                    self.to(Stage::Lookup);
                }
            }
            (Stage::RouterPing | Stage::NetPing(_), ethertype::IPV4) => {
                let Ok(p) = ip::parse(payload) else { return };
                let from = match self.stage {
                    Stage::NetPing(a) => a,
                    _ => self.router(),
                };
                let seq = u16::from(self.tries);
                if p.src != from || p.dst != self.lease.addr {
                    return;
                }
                if !matches!(ip::parse_echo(&p), Ok((true, IDENT, s, d)) if s == seq && d == DATA) {
                    return;
                }
                if self.stage == Stage::RouterPing {
                    self.answers.router = Answer::Ms(rtt);
                    self.after_router();
                } else {
                    self.answers.internet = Answer::Ms(rtt);
                    self.to(Stage::Done);
                }
            }
            (Stage::Lookup, ethertype::IPV4) => {
                let Ok(p) = ip::parse(payload) else { return };
                if p.src != self.server || p.dst != self.lease.addr {
                    return;
                }
                let Ok((53, port, msg)) = ip::parse_udp(&p) else {
                    return;
                };
                if port != self.port {
                    return;
                }
                let mut got = [[0u8; 4]; 1];
                match dns::answer(&self.q[..self.qlen], msg, &mut got) {
                    Ok((n, _)) if n > 0 => {
                        self.answers.lookup = Answer::Ms(rtt);
                        self.to(Stage::NetPing(got[0]));
                    }
                    // the server's own "no": answered, but nothing to ping
                    Ok(_) | Err(dns::Error::Server(_)) => {
                        self.answers.lookup = Answer::None;
                        self.answers.internet = Answer::Skipped;
                        self.to(Stage::Done);
                    }
                    Err(_) => {}
                }
            }
            _ => {}
        }
    }

    /// The next payload to send at `now` ms, built in `out`: the link
    /// address it goes to, its ethertype and length. `None`: nothing now.
    pub fn poll(&mut self, now: u64, out: &mut [u8]) -> Option<(Mac, u16, usize)> {
        if self.stage == Stage::Done {
            return None;
        }
        if let Some(at) = self.sent {
            if now < at + WAIT_MS {
                return None;
            }
            if self.tries + 1 >= TRIES {
                self.give_up();
                return self.poll(now, out);
            }
            self.tries += 1;
        }
        self.sent = Some(now);
        let seq = u16::from(self.tries);
        let me = self.lease.addr;
        match self.stage {
            Stage::Arp | Stage::ServerArp => {
                let want = if self.stage == Stage::Arp {
                    self.router()
                } else {
                    self.server
                };
                if out.len() < arp::LEN {
                    return None;
                }
                Arp::request(self.me, me, want).write(&mut out[..arp::LEN]);
                Some(([0xFF; 6], ethertype::ARP, arp::LEN))
            }
            Stage::RouterPing => {
                let n = ip::echo(
                    out,
                    (me, self.router()),
                    false,
                    (IDENT, seq),
                    self.id,
                    &DATA,
                )?;
                Some((self.router_mac, ethertype::IPV4, n))
            }
            Stage::NetPing(a) => {
                let n = ip::echo(out, (me, a), false, (IDENT, seq), self.id ^ 1, &DATA)?;
                Some((self.router_mac, ethertype::IPV4, n))
            }
            Stage::Lookup => {
                let n = ip::udp(
                    out,
                    (me, self.port),
                    (self.server, 53),
                    self.id ^ 2,
                    &self.q[..self.qlen],
                )?;
                Some((self.server_mac, ethertype::IPV4, n))
            }
            Stage::Done => None,
        }
    }

    /// The stage's tries spent: its answer none, and those after it
    /// skipped.
    fn give_up(&mut self) {
        let a = &mut self.answers;
        match self.stage {
            Stage::Arp | Stage::RouterPing => {
                a.router = Answer::None;
                a.lookup = Answer::Skipped;
                a.internet = Answer::Skipped;
            }
            Stage::ServerArp | Stage::Lookup => {
                a.lookup = Answer::None;
                a.internet = Answer::Skipped;
            }
            Stage::NetPing(_) => a.internet = Answer::None,
            Stage::Done => {}
        }
        self.to(Stage::Done);
    }
}

#[cfg(test)]
mod tests;
