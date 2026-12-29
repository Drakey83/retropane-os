//! The interface's sockets end to end against hand-made peers: the hop
//! found by ARP before a SYN goes (off the subnet by the router, on it
//! direct), ARP asked once a second, a connection carrying data both
//! ways, a lookup answered, retried, moved to the second server and
//! timed out, echo answered, and what isn't ours dropped.

extern crate std;

use std::vec::Vec;

use super::*;
use crate::dhcp::Lease;
use crate::tcp::{State, TCP_HEADER, flag};
use crate::{fold, sum};

const MAC: Mac = [2, 0x52, 0, 0, 0, 9];
const ME: Ip = [192, 168, 80, 23];
const GW: Ip = [192, 168, 80, 1];
const GW_MAC: Mac = [2, 0x47, 0x57, 0, 0, 1];
const NEAR: Ip = [192, 168, 80, 40];
const NEAR_MAC: Mac = [2, 0x4E, 0x45, 0, 0, 1];
const FAR: Ip = [93, 184, 216, 34];
const DNS2: Ip = [192, 168, 80, 2];
const DNS2_MAC: Mac = [2, 0x44, 0x32, 0, 0, 1];

type S = Stack<2, 4096, 4096>;

fn lease() -> Lease {
    Lease {
        addr: ME,
        mask: [255, 255, 255, 0],
        router: Some(GW),
        dns: [Some(GW), Some(DNS2)],
        server: GW,
        secs: 3600,
        t1: 1800,
        t2: 3150,
    }
}

fn up() -> S {
    let mut s = S::new(MAC);
    s.set_lease(Some(lease()));
    s
}

/// Everything `poll` has now.
fn polled(s: &mut S, now: u64) -> Vec<(Mac, u16, Vec<u8>)> {
    let mut v = Vec::new();
    let mut out = [0u8; 1600];
    while let Some((mac, t, n)) = s.poll(now, &mut out) {
        v.push((mac, t, out[..n].to_vec()));
        assert!(v.len() < 50, "poll never ends");
    }
    v
}

/// `who`'s ARP answer to us.
fn arp_reply(who: Ip, mac: Mac) -> Vec<u8> {
    let mut b = std::vec![0u8; arp::LEN];
    Arp {
        op: 2,
        sha: mac,
        spa: who,
        tha: MAC,
        tpa: ME,
    }
    .write(&mut b);
    b
}

/// Checks `f` is our ARP request for `hop`.
fn is_ask(f: &(Mac, u16, Vec<u8>), hop: Ip) {
    assert_eq!((f.0, f.1), ([0xFF; 6], ethertype::ARP));
    let a = Arp::parse(&f.2).unwrap();
    assert_eq!((a.op, a.sha, a.spa, a.tpa), (1, MAC, ME, hop));
}

/// A TCP segment from `src:sport` to our `dport`.
fn seg(src: (Ip, u16), dport: u16, (seq, ack, flags): (u32, u32, u8), data: &[u8]) -> Vec<u8> {
    let tl = TCP_HEADER + data.len();
    let mut b = std::vec![0u8; ip::HEADER + tl];
    ip::header(&mut b, (src.0, ME), tcp::PROTO, 9, tl);
    let t = &mut b[ip::HEADER..];
    t[0..2].copy_from_slice(&src.1.to_be_bytes());
    t[2..4].copy_from_slice(&dport.to_be_bytes());
    t[4..8].copy_from_slice(&seq.to_be_bytes());
    t[8..12].copy_from_slice(&ack.to_be_bytes());
    t[12] = 5 << 4;
    t[13] = flags;
    t[14..16].copy_from_slice(&60_000u16.to_be_bytes());
    t[TCP_HEADER..].copy_from_slice(data);
    let c = fold(sum(ip::pseudo(src.0, ME, tcp::PROTO, tl), t));
    t[16..18].copy_from_slice(&c.to_be_bytes());
    b
}

#[test]
fn a_connection_off_the_subnet_asks_for_the_router_first_and_carries_data() {
    let mut s = up();
    let c = s.connect((FAR, 443), 50_000, 1000).unwrap();
    let f = polled(&mut s, 0);
    assert_eq!(f.len(), 1, "only the ARP request: the SYN waits");
    is_ask(&f[0], GW);
    assert_eq!(s.tcp(c).unwrap().state(), State::SynSent);
    // not asked again within the second
    assert!(polled(&mut s, 500).is_empty());
    s.input(ethertype::ARP, &arp_reply(GW, GW_MAC), 600);
    let f = polled(&mut s, 600);
    assert_eq!(f.len(), 1);
    assert_eq!((f[0].0, f[0].1), (GW_MAC, ethertype::IPV4), "to the router");
    let p = ip::parse(&f[0].2).unwrap();
    assert_eq!((p.src, p.dst), (ME, FAR));
    let syn = tcp::parse(&p).unwrap();
    assert_eq!(syn.flags, flag::SYN);
    // the handshake, then data each way
    s.input(
        ethertype::IPV4,
        &seg((FAR, 443), 50_000, (7000, 1001, flag::SYN | flag::ACK), &[]),
        650,
    );
    assert_eq!(s.tcp(c).unwrap().state(), State::Established);
    assert_eq!(s.tcp(c).unwrap().write(b"GET / HTTP/1.1\r\n\r\n"), 18);
    let f = polled(&mut s, 660);
    let sent: Vec<u8> = f
        .iter()
        .filter_map(|(_, _, b)| {
            let p = ip::parse(b).ok()?;
            Some(tcp::parse(&p).ok()?.data.to_vec())
        })
        .collect::<Vec<_>>()
        .concat();
    assert_eq!(sent, b"GET / HTTP/1.1\r\n\r\n");
    s.input(
        ethertype::IPV4,
        &seg(
            (FAR, 443),
            50_000,
            (7001, 1019, flag::ACK | flag::PSH),
            b"HTTP/1.1 200 OK\r\n",
        ),
        700,
    );
    let mut got = [0u8; 64];
    let n = s.tcp(c).unwrap().read(&mut got);
    assert_eq!(&got[..n], b"HTTP/1.1 200 OK\r\n");
    s.release(c);
    assert!(s.tcp(c).is_none());
}

#[test]
fn a_host_on_the_subnet_is_asked_for_directly() {
    let mut s = up();
    s.connect((NEAR, 80), 50_001, 5).unwrap();
    let f = polled(&mut s, 0);
    is_ask(&f[0], NEAR);
    // an answer from someone we didn't ask about, to someone else: not
    // learned (no poisoning by gratuitous answers to others)
    let mut other = arp_reply(NEAR, [2, 0xBA, 0xD0, 0, 0, 1]);
    other[24..28].copy_from_slice(&[192, 168, 80, 99]);
    s.input(ethertype::ARP, &other, 10);
    assert!(polled(&mut s, 10).is_empty());
    s.input(ethertype::ARP, &arp_reply(NEAR, NEAR_MAC), 20);
    let f = polled(&mut s, 20);
    assert_eq!(f[0].0, NEAR_MAC, "direct, not by the router");
}

#[test]
fn an_unanswered_ask_is_repeated_once_a_second() {
    let mut s = up();
    s.connect((FAR, 443), 50_000, 1).unwrap();
    assert_eq!(polled(&mut s, 0).len(), 1);
    assert_eq!(s.timer(), Some(ARP_RETRY_MS));
    assert!(polled(&mut s, ARP_RETRY_MS - 1).is_empty());
    let f = polled(&mut s, ARP_RETRY_MS);
    is_ask(&f[0], GW);
    assert_eq!(s.stats.asked, 2);
}

/// The answer to query `q` naming `addr` (or none: `NXDOMAIN`).
fn dns_answer(q: &[u8], addr: Option<Ip>) -> Vec<u8> {
    let mut m = q.to_vec();
    m[2] = 0x81;
    m[3] = if addr.is_some() { 0x80 } else { 0x83 };
    if let Some(a) = addr {
        m[7] = 1;
        m.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0x0E, 0x10, 0, 4]);
        m.extend_from_slice(&a);
    }
    m
}

/// A UDP datagram from `src:53` to our `port`.
fn from_dns(src: Ip, port: u16, msg: &[u8]) -> Vec<u8> {
    let mut b = std::vec![0u8; 1600];
    let n = ip::udp(&mut b, (src, 53), (ME, port), 3, msg).unwrap();
    b.truncate(n);
    b
}

/// The query in a sent frame, and its destination.
fn query_of(f: &(Mac, u16, Vec<u8>)) -> (Ip, Vec<u8>) {
    let p = ip::parse(&f.2).unwrap();
    let (sport, dport, q) = ip::parse_udp(&p).unwrap();
    assert_eq!((sport, dport), (53_000, 53));
    (p.dst, q.to_vec())
}

#[test]
fn a_lookup_is_answered() {
    let mut s = up();
    s.input(ethertype::ARP, &arp_reply(GW, GW_MAC), 0);
    s.resolve("example.com", (0x1234, 0b1010_0101, 53_000))
        .unwrap();
    let f = polled(&mut s, 0);
    assert_eq!(f.len(), 1);
    let (to, q) = query_of(&f[0]);
    assert_eq!(to, GW, "the first server");
    assert!(s.resolved().is_none());
    // another port's, or another ID's answer: still waiting
    s.input(
        ethertype::IPV4,
        &from_dns(GW, 53_001, &dns_answer(&q, Some(FAR))),
        5,
    );
    let mut wrong = dns_answer(&q, Some(FAR));
    wrong[0] ^= 1;
    s.input(ethertype::IPV4, &from_dns(GW, 53_000, &wrong), 6);
    assert!(s.resolved().is_none());
    s.input(
        ethertype::IPV4,
        &from_dns(GW, 53_000, &dns_answer(&q, Some(FAR))),
        10,
    );
    assert_eq!(s.resolved(), Some(Ok(FAR)));
    assert_eq!(s.resolved(), None, "once");
    assert!(polled(&mut s, 5000).is_empty(), "no more queries");
}

#[test]
fn a_missing_name_is_said() {
    let mut s = up();
    s.input(ethertype::ARP, &arp_reply(GW, GW_MAC), 0);
    s.resolve("nowhere.invalid", (7, 0, 53_000)).unwrap();
    let (_, q) = query_of(&polled(&mut s, 0)[0]);
    s.input(
        ethertype::IPV4,
        &from_dns(GW, 53_000, &dns_answer(&q, None)),
        10,
    );
    assert_eq!(s.resolved(), Some(Err(Error::Dns(dns::Error::Server(3)))));
}

#[test]
fn an_unanswered_lookup_moves_to_the_second_server_then_times_out() {
    let mut s = up();
    s.input(ethertype::ARP, &arp_reply(GW, GW_MAC), 0);
    s.input(ethertype::ARP, &arp_reply(DNS2, DNS2_MAC), 0);
    s.resolve("example.com", (9, 0, 53_000)).unwrap();
    let mut to = Vec::new();
    let mut t = 0;
    while s.resolved().is_none() {
        for f in polled(&mut s, t) {
            to.push(query_of(&f).0);
        }
        t += DNS_RETRY_MS;
        assert!(t < 20_000);
    }
    assert_eq!(to, [GW, GW, GW, DNS2, DNS2, DNS2]);
    s.resolve("example.com", (9, 0, 53_000)).unwrap();
    // after the first answer comes late from the second: taken
    let mut s2 = up();
    s2.input(ethertype::ARP, &arp_reply(GW, GW_MAC), 0);
    s2.input(ethertype::ARP, &arp_reply(DNS2, DNS2_MAC), 0);
    s2.resolve("example.com", (9, 0, 53_000)).unwrap();
    let mut q = Vec::new();
    for t in [0, 1000, 2000, 3000] {
        if let Some(f) = polled(&mut s2, t).first() {
            q = query_of(f).1;
        }
    }
    s2.input(
        ethertype::IPV4,
        &from_dns(DNS2, 53_000, &dns_answer(&q, Some(FAR))),
        3100,
    );
    assert_eq!(s2.resolved(), Some(Ok(FAR)));
}

/// A server that fails (2) or refuses (5) says nothing of the name: the
/// next is asked at once; the last one's word is the answer.
#[test]
fn a_server_that_cant_say_is_passed_over_for_the_next() {
    for code in [2u8, 5] {
        let mut s = up();
        s.input(ethertype::ARP, &arp_reply(GW, GW_MAC), 0);
        s.input(ethertype::ARP, &arp_reply(DNS2, DNS2_MAC), 0);
        s.resolve("example.com", (7, 0, 53_000)).unwrap();
        let (_, q) = query_of(&polled(&mut s, 1)[0]);
        let mut no = dns_answer(&q, None);
        no[3] = (no[3] & 0xF0) | code;
        s.input(ethertype::IPV4, &from_dns(GW, 53_000, &no), 5);
        assert_eq!(s.resolved(), None);
        let (to, q) = query_of(&polled(&mut s, 5)[0]);
        assert_eq!(to, DNS2, "asked at once, no second's wait");
        // a late word from the first is no longer asked for
        s.input(ethertype::IPV4, &from_dns(GW, 53_000, &no), 6);
        assert_eq!(s.resolved(), None);
        s.input(ethertype::IPV4, &from_dns(DNS2, 53_000, &no), 7);
        assert_eq!(
            s.resolved(),
            Some(Err(Error::Dns(dns::Error::Server(code))))
        );
        let _ = q;
    }
}

#[test]
fn without_a_server_or_an_address_nothing_is_asked() {
    let mut s = S::new(MAC);
    assert_eq!(s.resolve("a.b", (1, 0, 2)), Err(Error::NoServer));
    assert!(s.connect((FAR, 1), 2, 3).is_none());
    assert!(polled(&mut s, 0).is_empty());
    let mut l = lease();
    l.dns = [None, None];
    s.set_lease(Some(l));
    assert_eq!(s.resolve("a.b", (1, 0, 2)), Err(Error::NoServer));
    assert_eq!(
        s.resolve("bad..name", (1, 0, 2)).err(),
        Some(Error::NoServer)
    );
    s.set_lease(Some(lease()));
    assert_eq!(
        s.resolve("bad..name", (1, 0, 2)),
        Err(Error::Dns(dns::Error::BadName))
    );
}

#[test]
fn echo_is_answered_to_the_asker_and_broadcasts_are_not() {
    let mut s = up();
    s.input(ethertype::ARP, &arp_reply(NEAR, NEAR_MAC), 0);
    let mut b = [0u8; 200];
    let n = ip::echo(&mut b, (NEAR, ME), false, (77, 3), 1, b"hello").unwrap();
    s.input(ethertype::IPV4, &b[..n], 1);
    let f = polled(&mut s, 1);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].0, NEAR_MAC);
    let p = ip::parse(&f[0].2).unwrap();
    assert_eq!((p.src, p.dst), (ME, NEAR));
    assert_eq!(ip::parse_echo(&p), Ok((true, 77, 3, &b"hello"[..])));
    // a broadcast ping (a smurf's amplifier): not answered
    let n = ip::echo(&mut b, (NEAR, [255; 4]), false, (77, 4), 2, b"x").unwrap();
    s.input(ethertype::IPV4, &b[..n], 2);
    assert!(polled(&mut s, 2).is_empty());
    assert_eq!(s.stats.echoed, 1);
}

#[test]
fn what_isnt_ours_is_dropped_and_a_new_address_closes_the_sockets() {
    let mut s = up();
    let mut b = [0u8; 200];
    let n = ip::echo(&mut b, (NEAR, [192, 168, 80, 99]), false, (1, 1), 1, b"x").unwrap();
    s.input(ethertype::IPV4, &b[..n], 0);
    s.input(ethertype::IPV4, &[0x45, 0, 0], 0);
    assert_eq!(s.stats.dropped, 2);
    assert!(polled(&mut s, 0).is_empty());
    let c = s.connect((FAR, 443), 50_000, 1).unwrap();
    let mut l = lease();
    l.addr = [192, 168, 80, 24];
    s.set_lease(Some(l));
    assert!(
        s.tcp(c).is_none(),
        "its packets would carry the old address"
    );
}

/// A UDP datagram to us from a device answering for its own name.
fn from_near(src: Ip, sport: u16, msg: &[u8]) -> Vec<u8> {
    let mut b = std::vec![0u8; 1600];
    let n = ip::udp(&mut b, (src, sport), (ME, 53_000), 3, msg).unwrap();
    b.truncate(n);
    b
}

/// The one frame sent, a question to the network's group: what it asks.
fn near_query(f: &[(Mac, u16, Vec<u8>)]) -> Vec<u8> {
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].0, [1, 0, 0x5E, 0, 0, 0xFB]);
    let p = ip::parse(&f[0].2).unwrap();
    assert_eq!(p.dst, crate::mdns::GROUP4);
    let (sport, dport, q) = ip::parse_udp(&p).unwrap();
    // (from a port of our own: the answer comes to us alone, and nobody is
    // told a name of ours)
    assert_eq!((sport, dport), (53_000, 5353));
    assert_eq!(q[4..12], [0, 1, 0, 0, 0, 0, 0, 0], "a question, no records");
    q.to_vec()
}

#[test]
fn a_local_name_is_asked_of_the_network_and_answered_by_its_owner() {
    let mut s = up();
    s.resolve("NAS.local", (0x1234, 0b101, 53_000)).unwrap();
    let q = near_query(&polled(&mut s, 0));
    // answered by our own responder, as any printer, PC or phone answers
    let mut peer = crate::mdns::Responder::new("nas", 0, 0).unwrap();
    peer.set_addresses(Some(NEAR), &[], 0);
    let mut o = [0u8; 600];
    for t in 0..60 {
        let _ = peer.poll(t * 100, &mut o);
    }
    let r = peer.on_message(&q, 53_000, 6_000, &mut o).unwrap();
    assert!(r.unicast);
    let good = o[..r.len].to_vec();
    // not from the network, not mDNS's port, another ID, an address
    // elsewhere, or cut anywhere: still waiting
    let mut id = good.clone();
    id[1] ^= 1;
    let mut far = good.clone();
    let at = far.windows(4).position(|w| w == NEAR).unwrap();
    far[at..at + 4].copy_from_slice(&FAR);
    for bad in [
        from_near(FAR, 5353, &good),
        from_near(NEAR, 5354, &good),
        from_near(NEAR, 5353, &id),
        from_near(NEAR, 5353, &far),
        from_near(NEAR, 5353, &q),
    ] {
        s.input(ethertype::IPV4, &bad, 10);
        assert_eq!(s.resolved(), None);
    }
    for n in 0..at + 4 {
        s.input(ethertype::IPV4, &from_near(NEAR, 5353, &good[..n]), 11);
        assert_eq!(s.resolved(), None, "cut to {n}");
    }
    s.input(ethertype::IPV4, &from_near(NEAR, 5353, &good), 12);
    assert_eq!(s.resolved(), Some(Ok(NEAR)));
    assert!(polled(&mut s, 5_000).is_empty());
}

#[test]
fn a_local_name_nobody_has_goes_to_the_servers_or_ends() {
    let mut s = up();
    s.input(ethertype::ARP, &arp_reply(GW, GW_MAC), 0);
    s.resolve("files.office.local.", (7, 0, 53_000)).unwrap();
    for t in [0, 400, 800] {
        near_query(&polled(&mut s, t));
        assert_eq!(s.timer(), Some(t + 400));
        assert!(polled(&mut s, t + 399).is_empty());
    }
    let (to, q) = query_of(&polled(&mut s, 1_200)[0]);
    assert_eq!(to, GW);
    s.input(
        ethertype::IPV4,
        &from_dns(GW, 53_000, &dns_answer(&q, Some(NEAR))),
        1_210,
    );
    assert_eq!(s.resolved(), Some(Ok(NEAR)));
    // a network with no name server: still asked, then said
    let mut l = lease();
    l.dns = [None, None];
    s.set_lease(Some(l));
    s.resolve("nas.local", (7, 0, 53_000)).unwrap();
    for t in [2_000, 2_400, 2_800] {
        let q = near_query(&polled(&mut s, t));
        // (a server's answer is nobody's here)
        s.input(
            ethertype::IPV4,
            &from_dns(GW, 53_000, &dns_answer(&q, Some(FAR))),
            t,
        );
        assert_eq!(s.resolved(), None);
    }
    assert!(polled(&mut s, 3_200).is_empty());
    assert_eq!(s.resolved(), Some(Err(Error::Dns(dns::Error::Server(3)))));
    for name in ["local", ".local", "example.com", "mylocal", "nas.locale"] {
        assert!(!crate::mdns::is_near(name), "{name}");
    }
}
