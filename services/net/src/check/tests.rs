//! The check against a pretend network: a router at .1 that answers ARP
//! and pings, forwards the lookup to a name server and pings back from
//! the internet; each hop silenced or refusing in turn.

use super::*;
use crate::{dhcp::Lease, ip};

const ME: Mac = [2, 0, 0, 0, 0, 1];
const ROUTER: Mac = [2, 0, 0, 0, 0, 0xEE];
const PIHOLE: Mac = [2, 0, 0, 0, 0, 0x53];
const NET: Ip = [1, 1, 1, 1];

fn lease(router: Option<Ip>, dns: Ip) -> Lease {
    Lease {
        addr: [192, 168, 1, 138],
        mask: [255, 255, 255, 0],
        router,
        dns: [Some(dns), None],
        server: [192, 168, 1, 1],
        secs: 86_400,
        t1: 43_200,
        t2: 75_600,
    }
}

/// How the pretend network behaves.
#[derive(Clone, Copy)]
struct World {
    router_answers: bool,
    server_answers: bool,
    /// The server's answer code (0: the address).
    rcode: u8,
    internet_answers: bool,
    /// Each hop's delay (ms).
    delay: u64,
}

const GOOD: World = World {
    router_answers: true,
    server_answers: true,
    rcode: 0,
    internet_answers: true,
    delay: 7,
};

/// Runs `c` against `w` from `t0` until done (or 10 s): what it sent, in
/// order, as (link address, ethertype).
fn run(c: &mut Check, w: World, l: &Lease) -> Vec<(Mac, u16)> {
    let mut sent = Vec::new();
    let mut now = 1_000u64;
    let mut inbox: Vec<(u64, u16, Vec<u8>)> = Vec::new();
    while !c.done() && now < 11_000 {
        let mut out = [0u8; 1600];
        while let Some((to, et, n)) = c.poll(now, &mut out) {
            sent.push((to, et));
            if let Some(r) = answer(w, l, to, et, &out[..n]) {
                inbox.push((now + w.delay, r.0, r.1));
            }
        }
        inbox.retain(|(at, et, p)| {
            if *at <= now {
                c.input(*et, p, now);
                false
            } else {
                true
            }
        });
        now += 1;
    }
    sent
}

/// The pretend network's answer to one payload.
fn answer(w: World, l: &Lease, to: Mac, et: u16, p: &[u8]) -> Option<(u16, Vec<u8>)> {
    if et == ethertype::ARP {
        let a = Arp::parse(p)?;
        let (mac, ok) = if Some(a.tpa) == l.router {
            (ROUTER, w.router_answers)
        } else {
            (PIHOLE, w.server_answers)
        };
        if !ok {
            return None;
        }
        let mut b = vec![0u8; arp::LEN];
        a.answer(mac, a.tpa)?.write(&mut b);
        return Some((ethertype::ARP, b));
    }
    let pk = ip::parse(p).ok()?;
    let mut b = vec![0u8; 1600];
    if let Ok((false, ident, seq, data)) = ip::parse_echo(&pk) {
        let ok = if Some(pk.dst) == l.router {
            to == ROUTER && w.router_answers
        } else {
            to == ROUTER && w.internet_answers
        };
        if !ok {
            return None;
        }
        let n = ip::echo(&mut b, (pk.dst, pk.src), true, (ident, seq), 9, data)?;
        b.truncate(n);
        return Some((ethertype::IPV4, b));
    }
    let (sport, 53, q) = ip::parse_udp(&pk).ok()? else {
        return None;
    };
    if !w.server_answers {
        return None;
    }
    let mut m = q.to_vec();
    m[2] = 0x81;
    m[3] = 0x80 | w.rcode;
    if w.rcode == 0 {
        m[6..8].copy_from_slice(&1u16.to_be_bytes());
        m.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 1, 0, 0, 4]);
        m.extend_from_slice(&NET);
    }
    let n = ip::udp(&mut b, (pk.dst, 53), (pk.src, sport), 9, &m)?;
    b.truncate(n);
    Some((ethertype::IPV4, b))
}

fn check(l: &Lease) -> Check {
    Check::new(ME, *l, (0x1234, 0b1011_0110, 0x4321))
}

#[test]
fn a_good_network_answers_all_three_with_their_times() {
    let l = lease(Some([192, 168, 1, 1]), [192, 168, 1, 1]);
    let mut c = check(&l);
    let sent = run(&mut c, GOOD, &l);
    assert_eq!(
        c.answers(),
        Answers {
            router: Answer::Ms(7),
            lookup: Answer::Ms(7),
            internet: Answer::Ms(7),
        }
    );
    // ARP broadcast, then everything to the router, one each
    assert_eq!(
        sent,
        [
            ([0xFF; 6], ethertype::ARP),
            (ROUTER, ethertype::IPV4),
            (ROUTER, ethertype::IPV4),
            (ROUTER, ethertype::IPV4)
        ]
    );
}

#[test]
fn no_router_answer_skips_the_rest_after_its_tries() {
    let l = lease(Some([192, 168, 1, 1]), [192, 168, 1, 1]);
    let mut c = check(&l);
    let w = World {
        router_answers: false,
        ..GOOD
    };
    let sent = run(&mut c, w, &l);
    assert_eq!(
        c.answers(),
        Answers {
            router: Answer::None,
            lookup: Answer::Skipped,
            internet: Answer::Skipped,
        }
    );
    assert_eq!(sent.len(), usize::from(TRIES));
}

#[test]
fn a_silent_name_server_is_named_and_the_internet_skipped() {
    let l = lease(Some([192, 168, 1, 1]), [192, 168, 1, 1]);
    let mut c = check(&l);
    let w = World {
        server_answers: false,
        ..GOOD
    };
    run(&mut c, w, &l);
    let a = c.answers();
    assert_eq!(a.router, Answer::Ms(7));
    assert_eq!(a.lookup, Answer::None);
    assert_eq!(a.internet, Answer::Skipped);
}

#[test]
fn a_server_that_says_no_is_an_answer_not_a_wait() {
    let l = lease(Some([192, 168, 1, 1]), [192, 168, 1, 1]);
    let mut c = check(&l);
    let w = World { rcode: 2, ..GOOD };
    run(&mut c, w, &l);
    assert_eq!(c.answers().lookup, Answer::None);
    assert_eq!(c.answers().internet, Answer::Skipped);
}

#[test]
fn the_router_answers_but_the_internet_doesnt() {
    let l = lease(Some([192, 168, 1, 1]), [192, 168, 1, 1]);
    let mut c = check(&l);
    let w = World {
        internet_answers: false,
        ..GOOD
    };
    run(&mut c, w, &l);
    let a = c.answers();
    assert_eq!((a.router, a.lookup), (Answer::Ms(7), Answer::Ms(7)));
    assert_eq!(a.internet, Answer::None);
}

#[test]
fn a_name_server_of_its_own_on_the_network_is_found_by_arp() {
    let l = lease(Some([192, 168, 1, 1]), [192, 168, 1, 53]);
    let mut c = check(&l);
    let sent = run(&mut c, GOOD, &l);
    assert_eq!(c.answers().lookup, Answer::Ms(7));
    assert_eq!(c.answers().internet, Answer::Ms(7));
    assert!(sent.contains(&(PIHOLE, ethertype::IPV4)), "{sent:?}");
}

#[test]
fn no_router_named_is_answered_at_once() {
    let l = lease(None, [192, 168, 1, 1]);
    let c = check(&l);
    assert!(c.done());
    assert_eq!(c.answers().router, Answer::Skipped);
}

#[test]
fn a_late_answer_to_the_first_try_is_not_taken_for_the_second() {
    // the router answers only after the wait: the first ping's answer
    // (sequence 0) arrives during the second try and is ignored
    let l = lease(Some([192, 168, 1, 1]), [192, 168, 1, 1]);
    let mut c = check(&l);
    let w = World {
        delay: WAIT_MS + 5,
        ..GOOD
    };
    run(&mut c, w, &l);
    assert_eq!(c.answers().router, Answer::None);
}

#[test]
fn answers_from_elsewhere_are_ignored() {
    let l = lease(Some([192, 168, 1, 1]), [192, 168, 1, 1]);
    let mut c = check(&l);
    let mut out = [0u8; 1600];
    c.poll(0, &mut out).unwrap();
    // an ARP reply for another address
    let mut b = [0u8; arp::LEN];
    Arp {
        op: 2,
        sha: [9; 6],
        spa: [192, 168, 1, 7],
        tha: ME,
        tpa: l.addr,
    }
    .write(&mut b);
    c.input(ethertype::ARP, &b, 3);
    assert_eq!(c.answers().router, Answer::Waiting);
    // garbage of every length
    for n in 0..64 {
        c.input(ethertype::IPV4, &[0xA5; 64][..n], 4);
        c.input(ethertype::ARP, &[0x5A; 64][..n], 4);
    }
    assert_eq!(c.answers().router, Answer::Waiting);
}
