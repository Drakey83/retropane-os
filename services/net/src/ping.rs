//! Ping an address typed in (Dell's WLAN Utility's Ping page on the
//! X51v): four echoes, a second apart, each its round trip or none.
//!
//! Iterate, don't imitate (rule 0). Dell's sent 32 bytes to the address
//! and printed Windows' lines ("Reply from ... time=3ms", "Request timed
//! out."), one at a time with no summary. Ours sends the same four,
//! finds the hop first (the address itself by ARP when it is on this
//! network, else the router, so a printer or a NAS on the same network is
//! reached directly), and gives each answer as it comes plus how many
//! answered; no I/O and no clock of its own, host-tested as
//! [`crate::check`] is.

use crate::arp::{self, Arp};
use crate::dhcp::Lease;
use crate::{Ip, Mac, ethertype, ip};

/// Echoes sent.
pub const COUNT: usize = 4;
/// Each echo's wait (ms), and the gap between them.
pub const WAIT_MS: u64 = 1_000;
/// The hop's ARP tries.
const ARP_TRIES: u8 = 3;
const IDENT: u16 = 0x5250;
const DATA: [u8; 32] = *b"RetroPane ping..................";

/// One echo's answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reply {
    /// Not sent yet, or waiting.
    Waiting,
    /// Answered in this many ms.
    Ms(u32),
    /// No answer in [`WAIT_MS`].
    None,
    /// Not sent: the hop never answered ARP.
    NoRoute,
}

/// A ping under way.
pub struct Ping {
    me: Mac,
    lease: Lease,
    target: Ip,
    hop: Ip,
    hop_mac: Option<Mac>,
    arp_tries: u8,
    arp_at: Option<u64>,
    /// The echo out now: its number and when it went.
    out: Option<(usize, u64)>,
    next: usize,
    /// When the last echo went (the next waits a second after it).
    last_sent: Option<u64>,
    replies: [Reply; COUNT],
    id: u16,
}

impl Ping {
    /// Four echoes to `target` from `me` over `lease`; `id` the packets'
    /// first IPv4 ID (any).
    #[must_use]
    pub fn new(me: Mac, lease: Lease, target: Ip, id: u16) -> Self {
        let on_net = (0..4).all(|i| target[i] & lease.mask[i] == lease.addr[i] & lease.mask[i]);
        let hop = if on_net {
            target
        } else {
            lease.router.unwrap_or(target)
        };
        let mut p = Self {
            me,
            lease,
            target,
            hop,
            hop_mac: None,
            arp_tries: 0,
            arp_at: None,
            out: None,
            next: 0,
            last_sent: None,
            replies: [Reply::Waiting; COUNT],
            id,
        };
        if target == lease.addr {
            // ourselves: answered at once, as a stack answers its own
            p.replies = [Reply::Ms(0); COUNT];
            p.next = COUNT;
        }
        p
    }

    /// The replies so far.
    #[must_use]
    pub fn replies(&self) -> [Reply; COUNT] {
        self.replies
    }

    /// Whether every echo is answered or given up.
    #[must_use]
    pub fn done(&self) -> bool {
        self.next >= COUNT && self.out.is_none()
    }

    /// A payload the link received (`ethertype`), at `now` ms.
    pub fn input(&mut self, ethertype: u16, payload: &[u8], now: u64) {
        match ethertype {
            ethertype::ARP if self.hop_mac.is_none() => {
                if let Some(a) = Arp::parse(payload)
                    && a.op == 2
                    && a.spa == self.hop
                    && a.tpa == self.lease.addr
                {
                    self.hop_mac = Some(a.sha);
                }
            }
            ethertype::IPV4 => {
                let Some((k, at)) = self.out else { return };
                let Ok(p) = ip::parse(payload) else { return };
                if p.src != self.target || p.dst != self.lease.addr {
                    return;
                }
                if matches!(ip::parse_echo(&p), Ok((true, IDENT, s, d)) if usize::from(s) == k && d == DATA)
                {
                    self.replies[k] = Reply::Ms(now.saturating_sub(at) as u32);
                    self.out = None;
                }
            }
            _ => {}
        }
    }

    /// The next payload to send at `now` ms, built in `out`: the link
    /// address it goes to, its ethertype and length.
    pub fn poll(&mut self, now: u64, out: &mut [u8]) -> Option<(Mac, u16, usize)> {
        // the echo out: answered above, or given up after the wait
        if let Some((k, at)) = self.out {
            if now < at + WAIT_MS {
                return None;
            }
            self.replies[k] = Reply::None;
            self.out = None;
        }
        if self.next >= COUNT {
            return None;
        }
        let Some(mac) = self.hop_mac else {
            if self.arp_at.is_some_and(|t| now < t + WAIT_MS) {
                return None;
            }
            if self.arp_tries >= ARP_TRIES {
                for r in &mut self.replies[self.next..] {
                    *r = Reply::NoRoute;
                }
                self.next = COUNT;
                return None;
            }
            self.arp_tries += 1;
            self.arp_at = Some(now);
            if out.len() < arp::LEN {
                return None;
            }
            Arp::request(self.me, self.lease.addr, self.hop).write(&mut out[..arp::LEN]);
            return Some(([0xFF; 6], ethertype::ARP, arp::LEN));
        };
        // a second between echoes, as ping does
        if self.last_sent.is_some_and(|t| now < t + WAIT_MS) {
            return None;
        }
        let k = self.next;
        let n = ip::echo(
            out,
            (self.lease.addr, self.target),
            false,
            (IDENT, k as u16),
            self.id.wrapping_add(k as u16),
            &DATA,
        )?;
        self.out = Some((k, now));
        self.last_sent = Some(now);
        self.next += 1;
        Some((mac, ethertype::IPV4, n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: Mac = [2, 0, 0, 0, 0, 1];
    const HOP: Mac = [2, 0, 0, 0, 0, 0xEE];

    fn lease() -> Lease {
        Lease {
            addr: [192, 168, 1, 138],
            mask: [255, 255, 255, 0],
            router: Some([192, 168, 1, 1]),
            dns: [None, None],
            server: [192, 168, 1, 1],
            secs: 3600,
            t1: 1800,
            t2: 3150,
        }
    }

    /// Runs `p` against a network where the hop answers ARP (if
    /// `arp_ok`) and the target answers the echoes listed, after `delay`
    /// ms; what was sent, as (to, ethertype).
    fn run(p: &mut Ping, arp_ok: bool, answers: [bool; COUNT], delay: u64) -> Vec<(Mac, u16)> {
        let mut sent = Vec::new();
        let mut inbox: Vec<(u64, u16, Vec<u8>)> = Vec::new();
        let mut now = 0u64;
        while !p.done() && now < 20_000 {
            let mut out = [0u8; 1600];
            while let Some((to, et, n)) = p.poll(now, &mut out) {
                sent.push((to, et));
                let b = &out[..n];
                if et == ethertype::ARP {
                    let a = Arp::parse(b).unwrap();
                    if arp_ok {
                        let mut r = vec![0u8; arp::LEN];
                        a.answer(HOP, a.tpa).unwrap().write(&mut r);
                        inbox.push((now + delay, et, r));
                    }
                } else {
                    let pk = ip::parse(b).unwrap();
                    let (_, ident, seq, data) = ip::parse_echo(&pk).unwrap();
                    if answers[usize::from(seq)] {
                        let mut r = vec![0u8; 1600];
                        let m = ip::echo(&mut r, (pk.dst, pk.src), true, (ident, seq), 1, data)
                            .unwrap();
                        r.truncate(m);
                        inbox.push((now + delay, et, r));
                    }
                }
            }
            inbox.retain(|(at, et, b)| {
                if *at <= now {
                    p.input(*et, b, now);
                    false
                } else {
                    true
                }
            });
            now += 1;
        }
        sent
    }

    #[test]
    fn four_echoes_a_second_apart_each_timed() {
        let mut p = Ping::new(ME, lease(), [8, 8, 8, 8], 1);
        let sent = run(&mut p, true, [true; COUNT], 12);
        assert_eq!(p.replies(), [Reply::Ms(12); COUNT]);
        // ARP for the router (off the network), then four echoes to it
        assert_eq!(sent[0], ([0xFF; 6], ethertype::ARP));
        assert_eq!(&sent[1..], &[(HOP, ethertype::IPV4); COUNT]);
    }

    #[test]
    fn a_lost_echo_is_none_and_the_rest_still_go() {
        let mut p = Ping::new(ME, lease(), [8, 8, 8, 8], 1);
        run(&mut p, true, [true, false, true, false], 5);
        assert_eq!(
            p.replies(),
            [Reply::Ms(5), Reply::None, Reply::Ms(5), Reply::None]
        );
    }

    #[test]
    fn no_arp_answer_is_no_route_after_three_tries() {
        let mut p = Ping::new(ME, lease(), [192, 168, 1, 77], 1);
        let sent = run(&mut p, false, [true; COUNT], 5);
        assert_eq!(p.replies(), [Reply::NoRoute; COUNT]);
        assert_eq!(sent.len(), 3);
    }

    #[test]
    fn an_address_on_this_network_is_reached_directly() {
        let mut p = Ping::new(ME, lease(), [192, 168, 1, 77], 1);
        assert_eq!(p.hop, [192, 168, 1, 77]);
        let p2 = Ping::new(ME, lease(), [10, 0, 0, 1], 1);
        assert_eq!(p2.hop, [192, 168, 1, 1]);
        run(&mut p, true, [true; COUNT], 3);
        assert_eq!(p.replies(), [Reply::Ms(3); COUNT]);
    }

    #[test]
    fn a_late_answer_isnt_taken_for_the_next_echo() {
        let mut p = Ping::new(ME, lease(), [8, 8, 8, 8], 1);
        run(&mut p, true, [true; COUNT], WAIT_MS + 10);
        assert_eq!(p.replies(), [Reply::None; COUNT]);
    }

    #[test]
    fn our_own_address_answers_at_once() {
        let p = Ping::new(ME, lease(), [192, 168, 1, 138], 1);
        assert!(p.done());
        assert_eq!(p.replies(), [Reply::Ms(0); COUNT]);
    }
}
