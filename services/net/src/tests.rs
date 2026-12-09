//! Each format against a published example or a round trip, and every
//! way a packet can be wrong; the DHCP client against a server written
//! from RFC 2131 here.

use super::*;
use dhcp::{Client, Do, State, Why};

const MAC: Mac = [0x02, 0x52, 1, 2, 3, 4];
const ME: Ip = [192, 168, 80, 23];
const GW: Ip = [192, 168, 80, 1];

#[test]
fn the_checksum_matches_rfc_1071s_example() {
    // RFC 1071 §3: the words 0001 f203 f4f5 f6f7 sum to ddf2 (folded)
    let s = sum(0, &[0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7]);
    assert_eq!(fold(s), !0xddf2);
    // an odd byte is the high half of a last word
    assert_eq!(sum(0, &[0x12]), 0x1200);
}

#[test]
fn a_known_ipv4_header_checks_out() {
    // a header from Wikipedia's IPv4 checksum example (checksum b861)
    let h = [
        0x45, 0x00, 0x00, 0x73, 0x00, 0x00, 0x40, 0x00, 0x40, 0x11, 0xb8, 0x61, 0xc0, 0xa8, 0x00,
        0x01, 0xc0, 0xa8, 0x00, 0xc7,
    ];
    assert_eq!(fold(sum(0, &h)), 0);
    let mut out = [0u8; 20];
    ip::header(
        &mut out,
        ([192, 168, 0, 1], [192, 168, 0, 199]),
        17,
        0,
        0x73 - 20,
    );
    assert_eq!(out, h, "ours byte for byte");
}

#[test]
fn udp_and_echo_round_trip_and_every_damage_is_caught() {
    let mut out = [0u8; 128];
    let n = ip::udp(&mut out, (ME, 68), (GW, 67), 7, b"hello").unwrap();
    let p = ip::parse(&out[..n]).unwrap();
    assert_eq!((p.src, p.dst, p.proto, p.ttl), (ME, GW, ip::proto::UDP, 64));
    assert_eq!(ip::parse_udp(&p), Ok((68, 67, &b"hello"[..])));
    // one bit of the data: the UDP checksum
    let mut bad = out;
    bad[n - 1] ^= 1;
    let p = ip::parse(&bad[..n]).unwrap();
    assert_eq!(ip::parse_udp(&p), Err(ip::Bad::Checksum));
    // one bit of the header: its checksum
    let mut bad = out;
    bad[8] ^= 1;
    assert_eq!(ip::parse(&bad[..n]), Err(ip::Bad::Checksum));
    // a length past the frame, version 6, a fragment
    assert_eq!(ip::parse(&out[..n - 1]), Err(ip::Bad::Malformed));
    let mut v6 = out;
    v6[0] = 0x65;
    assert_eq!(ip::parse(&v6[..n]), Err(ip::Bad::Malformed));
    let mut frag = [0u8; 64];
    let m = ip::udp(&mut frag, (ME, 1), (GW, 2), 1, b"x").unwrap();
    frag[6] = 0x20; // more fragments
    let c = fold(sum(0, &{
        let mut h = [0u8; 20];
        h.copy_from_slice(&frag[..20]);
        h[10] = 0;
        h[11] = 0;
        h
    }));
    frag[10..12].copy_from_slice(&c.to_be_bytes());
    assert_eq!(ip::parse(&frag[..m]), Err(ip::Bad::Fragment));
    // UDP's "no checksum" (zero) is taken over IPv4
    let mut none = out;
    none[26] = 0;
    none[27] = 0;
    let p = ip::parse(&none[..n]).unwrap();
    assert!(ip::parse_udp(&p).is_ok());
    // echo
    let n = ip::echo(&mut out, (ME, GW), false, (0x5250, 1), 9, b"RetroPane").unwrap();
    let p = ip::parse(&out[..n]).unwrap();
    assert_eq!(
        ip::parse_echo(&p),
        Ok((false, 0x5250, 1, &b"RetroPane"[..]))
    );
    out[n - 1] ^= 1;
    let p = ip::parse(&out[..n]).unwrap();
    assert_eq!(ip::parse_echo(&p), Err(ip::Bad::Checksum));
    assert_eq!(ip::udp(&mut [0u8; 20], (ME, 1), (GW, 2), 1, b""), None);
}

#[test]
fn arp_asks_answers_announces_and_caches() {
    let q = arp::Arp::request(MAC, ME, GW);
    let mut b = [0u8; arp::LEN];
    q.write(&mut b);
    assert_eq!(arp::Arp::parse(&b), Some(q));
    let gw_mac = [0x02, 0x52, 0x50, 0, 0, 2];
    let a = q.answer(gw_mac, GW).unwrap();
    assert_eq!((a.op, a.tha, a.tpa), (2, MAC, ME));
    assert_eq!(q.answer(gw_mac, [10, 0, 0, 1]), None, "not asked");
    // an announcement is never answered by its own sender
    let ann = arp::Arp::announce(MAC, ME);
    assert_eq!(ann.answer(MAC, ME), None);
    b[5] = 16; // an IPv6-sized protocol address
    assert_eq!(arp::Arp::parse(&b), None);
    let mut c = arp::Cache::default();
    c.heard(GW, gw_mac, 1000);
    assert_eq!(c.get(GW, 1000 + arp::FRESH_MS - 1), Some(gw_mac));
    assert_eq!(c.get(GW, 1000 + arp::FRESH_MS), None, "stale");
    c.heard(GW, gw_mac, 70_000);
    assert_eq!(c.get(GW, 70_000 + 30_000), Some(gw_mac), "refreshed");
    c.heard([10, 0, 0, 9], [0xFF; 6], 0);
    c.heard([10, 0, 0, 9], [0x01, 0, 0x5E, 0, 0, 1], 0);
    assert_eq!(
        c.get([10, 0, 0, 9], 0),
        None,
        "broadcast and group never cached"
    );
    // full: the oldest goes
    for k in 0..arp::ENTRIES as u8 {
        c.heard([10, 0, 0, k], [2, 0, 0, 0, 0, k], 80_000 + u32::from(k));
    }
    assert_eq!(c.get(GW, 80_010), None);
    assert_eq!(c.get([10, 0, 0, 7], 80_010), Some([2, 0, 0, 0, 0, 7]));
}

/// A server from RFC 2131: offers `ME`, ACKs a REQUEST for it (with the
/// server ID ours, or none), NAKs anything else; Rapid Commit when on.
struct Server {
    rapid: bool,
    lease: u32,
}

impl Server {
    fn answer(&self, req: &[u8]) -> Option<Vec<u8>> {
        let mut t = 0;
        let (mut wants, mut sid, mut rapid) = (None, None, false);
        let mut at = 240;
        while at < req.len() && req[at] != 255 {
            let (c, n) = (req[at], usize::from(req[at + 1]));
            let d = &req[at + 2..at + 2 + n];
            match c {
                53 => t = d[0],
                50 => wants = Some([d[0], d[1], d[2], d[3]]),
                54 => sid = Some([d[0], d[1], d[2], d[3]]),
                80 => rapid = true,
                _ => {}
            }
            at += 2 + n;
        }
        let ciaddr = [req[12], req[13], req[14], req[15]];
        let kind = match t {
            1 if rapid && self.rapid => 5,
            1 => 2,
            3 if wants == Some(ME) && sid.is_none_or(|s| s == GW) => 5,
            3 if wants.is_none() && ciaddr == ME => 5,
            3 => 6,
            _ => return None,
        };
        let mut a = vec![0u8; 240];
        a[0] = 2;
        a[1] = 1;
        a[2] = 6;
        a[4..8].copy_from_slice(&req[4..8]);
        a[28..34].copy_from_slice(&req[28..34]);
        if kind != 6 {
            a[16..20].copy_from_slice(&ME);
        }
        a[236..240].copy_from_slice(&[99, 130, 83, 99]);
        a.extend_from_slice(&[53, 1, kind, 54, 4]);
        a.extend_from_slice(&GW);
        if kind != 6 {
            a.extend_from_slice(&[1, 4, 255, 255, 255, 0, 3, 4]);
            a.extend_from_slice(&GW);
            a.extend_from_slice(&[6, 8, 8, 8, 8, 8, 1, 1, 1, 1, 51, 4]);
            a.extend_from_slice(&self.lease.to_be_bytes());
            if kind == 5 && t == 1 {
                a.extend_from_slice(&[80, 0]);
            }
        }
        a.push(255);
        Some(a)
    }
}

fn sent(d: Do) -> (usize, Option<Ip>) {
    match d {
        Do::Send(n, to) => (n, to),
        other => panic!("expected a send, got {other:?}"),
    }
}

#[test]
fn rapid_commit_binds_in_two_messages() {
    let srv = Server {
        rapid: true,
        lease: 3600,
    };
    let mut out = [0u8; 400];
    let (mut c, d) = Client::start(MAC, 0x1234_5678, None, 0, &mut out);
    let (n, to) = sent(d);
    assert_eq!((n, to), (dhcp::MIN_LEN, None));
    let ack = srv.answer(&out[..n]).unwrap();
    let Do::Bound(l) = c.on_packet(&ack, 50, &mut out) else {
        panic!("not bound");
    };
    assert_eq!(
        (l.addr, l.mask, l.router, l.server),
        (ME, [255, 255, 255, 0], Some(GW), GW)
    );
    assert_eq!(l.dns, [Some([8, 8, 8, 8]), Some([1, 1, 1, 1])]);
    assert_eq!((l.secs, l.t1, l.t2), (3600, 1800, 3150));
}

#[test]
fn without_rapid_commit_the_offer_is_requested() {
    let srv = Server {
        rapid: false,
        lease: 600,
    };
    let mut out = [0u8; 400];
    let (mut c, d) = Client::start(MAC, 9, None, 0, &mut out);
    let offer = srv.answer(&out[..sent(d).0]).unwrap();
    let (n, to) = sent(c.on_packet(&offer, 10, &mut out));
    assert_eq!(to, None);
    assert!(matches!(
        c.state(),
        State::Requesting {
            addr: ME,
            server: GW,
            ..
        }
    ));
    let ack = srv.answer(&out[..n]).unwrap();
    assert!(matches!(c.on_packet(&ack, 20, &mut out), Do::Bound(_)));
}

#[test]
fn a_remembered_address_is_asked_for_at_once_and_a_nak_starts_over() {
    let srv = Server {
        rapid: true,
        lease: 600,
    };
    let mut out = [0u8; 400];
    let (mut c, d) = Client::start(MAC, 1, Some(ME), 0, &mut out);
    let ack = srv.answer(&out[..sent(d).0]).unwrap();
    assert!(matches!(c.on_packet(&ack, 5, &mut out), Do::Bound(l) if l.addr == ME));
    // another network's address: NAK, then selecting
    let (mut c, d) = Client::start(MAC, 2, Some([10, 1, 1, 9]), 0, &mut out);
    let nak = srv.answer(&out[..sent(d).0]).unwrap();
    let (n, _) = sent(c.on_packet(&nak, 5, &mut out));
    assert!(matches!(c.state(), State::Selecting { n: 1, .. }));
    let ack = srv.answer(&out[..n]).unwrap();
    assert!(matches!(c.on_packet(&ack, 9, &mut out), Do::Bound(_)));
    // silence while rebooting: two tries, then selecting
    let (mut c, _) = Client::start(MAC, 3, Some(ME), 0, &mut out);
    assert_eq!(c.on_tick(999, &mut out), Do::Wait);
    sent(c.on_tick(1000, &mut out));
    assert!(matches!(c.state(), State::Rebooting { n: 2, .. }));
    sent(c.on_tick(3000, &mut out));
    assert!(matches!(c.state(), State::Selecting { .. }));
}

#[test]
fn retries_back_off_and_end_when_no_server_answers() {
    let mut out = [0u8; 400];
    let (mut c, _) = Client::start(MAC, 4, None, 0, &mut out);
    let mut at = 0;
    for wait in [1000, 2000, 4000] {
        assert_eq!(c.on_tick(at + wait - 1, &mut out), Do::Wait);
        at += wait;
        sent(c.on_tick(at, &mut out));
    }
    assert_eq!(c.on_tick(at + 8000, &mut out), Do::Failed(Why::NoAnswer));
}

#[test]
fn the_lease_is_renewed_at_t1_rebound_at_t2_and_ends() {
    let srv = Server {
        rapid: true,
        lease: 600,
    };
    let mut out = [0u8; 400];
    let (mut c, d) = Client::start(MAC, 5, None, 0, &mut out);
    let ack = srv.answer(&out[..sent(d).0]).unwrap();
    c.on_packet(&ack, 0, &mut out);
    assert_eq!(c.on_tick(299_999, &mut out), Do::Wait);
    let (n, to) = sent(c.on_tick(300_000, &mut out));
    assert_eq!(to, Some(GW), "renewing: to the server");
    assert_eq!(&out[12..16], &ME, "ciaddr ours");
    assert_eq!(
        c.on_tick(330_000, &mut out),
        Do::Wait,
        "a minute between tries"
    );
    // T2: broadcast
    let (_, to) = sent(c.on_tick(525_000, &mut out));
    assert_eq!(to, None);
    assert_eq!(c.on_tick(600_000, &mut out), Do::Failed(Why::Expired));
    // a renewal's ACK binds again
    let (mut c, d) = Client::start(MAC, 6, None, 0, &mut out);
    let ack = srv.answer(&out[..sent(d).0]).unwrap();
    c.on_packet(&ack, 0, &mut out);
    let (n2, _) = sent(c.on_tick(300_000, &mut out));
    let _ = n;
    let ack = srv.answer(&out[..n2]).unwrap();
    assert!(matches!(c.on_packet(&ack, 300_100, &mut out), Do::Bound(_)));
    assert_eq!(
        c.on_tick(600_000, &mut out),
        Do::Wait,
        "the new lease runs from its ACK"
    );
}

#[test]
fn answers_that_arent_ours_or_are_broken_are_dropped() {
    let srv = Server {
        rapid: true,
        lease: 600,
    };
    let mut out = [0u8; 400];
    let (mut c, d) = Client::start(MAC, 7, None, 0, &mut out);
    let ack = srv.answer(&out[..sent(d).0]).unwrap();
    let mut other_xid = ack.clone();
    other_xid[7] ^= 1;
    assert_eq!(c.on_packet(&other_xid, 1, &mut out), Do::Wait);
    let mut other_mac = ack.clone();
    other_mac[33] ^= 1;
    assert_eq!(c.on_packet(&other_mac, 1, &mut out), Do::Wait);
    // an option running past the end
    let mut cut = ack.clone();
    cut.truncate(cut.len() - 4);
    assert_eq!(c.on_packet(&cut, 1, &mut out), Do::Wait);
    // a broadcast address offered
    let mut bcast = ack.clone();
    bcast[16..20].copy_from_slice(&[255; 4]);
    assert_eq!(c.on_packet(&bcast, 1, &mut out), Do::Wait);
    // a mask with a hole
    let mut mask = ack.clone();
    let at = mask.windows(2).position(|w| w == [1, 4]).unwrap();
    mask[at + 2..at + 6].copy_from_slice(&[255, 0, 255, 0]);
    assert_eq!(c.on_packet(&mask, 1, &mut out), Do::Wait);
    // Rapid Commit's ACK without the option is not taken while selecting
    let mut plain = ack.clone();
    let at = plain.windows(2).position(|w| w == [80, 0]).unwrap();
    plain[at] = 0; // a pad
    plain[at + 1] = 0;
    assert_eq!(c.on_packet(&plain, 1, &mut out), Do::Wait);
    assert!(matches!(c.on_packet(&ack, 1, &mut out), Do::Bound(_)));
}

/// An ACK naming no server: renewal at T1 is broadcast, never sent to
/// 0.0.0.0.
#[test]
fn a_lease_without_a_server_renews_by_broadcast() {
    let srv = Server {
        rapid: true,
        lease: 600,
    };
    let mut out = [0u8; 400];
    let (mut c, d) = Client::start(MAC, 8, None, 0, &mut out);
    let mut ack = srv.answer(&out[..sent(d).0]).unwrap();
    // option 54 (server ID) turned into pads
    let at = ack.windows(2).position(|w| w == [54, 4]).unwrap();
    ack[at..at + 6].fill(0);
    assert!(matches!(c.on_packet(&ack, 0, &mut out), Do::Bound(l) if l.server == [0; 4]));
    let (_, to) = sent(c.on_tick(300_000, &mut out));
    assert_eq!(to, None);
}
