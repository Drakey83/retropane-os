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
    // silence while rebooting: two tries half a second apart (R888), then
    // selecting, a second lost at most
    let (mut c, _) = Client::start(MAC, 3, Some(ME), 0, &mut out);
    assert_eq!(c.on_tick(499, &mut out), Do::Wait);
    sent(c.on_tick(500, &mut out));
    assert!(matches!(c.state(), State::Rebooting { n: 2, .. }));
    assert_eq!(c.on_tick(999, &mut out), Do::Wait);
    sent(c.on_tick(1000, &mut out));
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

/// Renew IP on demand: one REQUEST to the server before T1, the ACK
/// starts the lease again; no answer leaves the lease good and T1 still
/// renews; nothing before it is bound.
#[test]
fn renew_now_asks_the_server_once_and_its_ack_starts_the_lease_again() {
    let srv = Server {
        rapid: true,
        lease: 600,
    };
    let mut out = [0u8; 400];
    let (mut c, d) = Client::start(MAC, 7, None, 0, &mut out);
    assert_eq!(c.renew(10, &mut out), Do::Wait, "not bound yet");
    let ack = srv.answer(&out[..sent(d).0]).unwrap();
    c.on_packet(&ack, 0, &mut out);
    let (n, to) = sent(c.renew(100_000, &mut out));
    assert_eq!(to, Some(GW));
    assert_eq!(&out[12..16], &ME, "ciaddr ours");
    // no answer: the lease holds, nothing resent before T1
    assert_eq!(c.on_tick(299_999, &mut out), Do::Wait);
    let ack = srv.answer(&out[..n]).unwrap();
    assert!(matches!(c.on_packet(&ack, 120_000, &mut out), Do::Bound(_)));
    // the lease now runs from 120 s: T1 at 420 s, not 300
    assert_eq!(c.on_tick(419_999, &mut out), Do::Wait);
    let (_, to) = sent(c.on_tick(420_000, &mut out));
    assert_eq!(to, Some(GW));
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

mod tcp {
    use crate::ip::{self, HEADER};
    use crate::tcp::{
        ACK_DELAY, End, INITIAL_WINDOW, MSS, RTO_INITIAL, State, TCP_HEADER, TIME_WAIT, Tcp, flag,
        parse,
    };
    use crate::{Ip, fold, sum};

    const ME: (Ip, u16) = ([10, 0, 0, 2], 49_152);
    const PEER: (Ip, u16) = ([10, 0, 0, 1], 443);
    const ISS: u32 = 0xFFFF_FF00; // wraps inside the tests
    const IRS: u32 = 7_000;

    /// A segment from the peer as a whole IPv4 packet.
    fn from_peer(
        seq: u32,
        ack: u32,
        flags: u8,
        window: u16,
        data: &[u8],
        mss: Option<u16>,
    ) -> Vec<u8> {
        let opt = if mss.is_some() { 4 } else { 0 };
        let tl = TCP_HEADER + opt + data.len();
        let mut b = vec![0u8; HEADER + tl];
        ip::header(&mut b, (PEER.0, ME.0), 6, 1, tl);
        let t = &mut b[HEADER..];
        t[0..2].copy_from_slice(&PEER.1.to_be_bytes());
        t[2..4].copy_from_slice(&ME.1.to_be_bytes());
        t[4..8].copy_from_slice(&seq.to_be_bytes());
        t[8..12].copy_from_slice(&ack.to_be_bytes());
        t[12] = (((TCP_HEADER + opt) / 4) as u8) << 4;
        t[13] = flags;
        t[14..16].copy_from_slice(&window.to_be_bytes());
        if let Some(m) = mss {
            t[20..24].copy_from_slice(&[2, 4, (m >> 8) as u8, m as u8]);
        }
        t[TCP_HEADER + opt..].copy_from_slice(data);
        let c = fold(sum(ip::pseudo(PEER.0, ME.0, 6, tl), t));
        t[16..18].copy_from_slice(&c.to_be_bytes());
        b
    }

    type Conn = Tcp<65_536, 8_192>;

    /// Every packet `poll` has now, read back as segments (owned).
    /// A segment we sent: sequence, ACK, flags, data, MSS option.
    type Sent = (u32, u32, u8, Vec<u8>, Option<u16>);

    fn sent(c: &mut Conn, now: u64) -> Vec<Sent> {
        let mut v = Vec::new();
        let mut out = [0u8; 1600];
        while let Some(n) = c.poll(now, &mut out) {
            let p = ip::parse(&out[..n]).unwrap();
            assert_eq!((p.src, p.dst), (ME.0, PEER.0));
            let s = parse(&p).expect("our checksum holds");
            v.push((s.seq, s.ack, s.flags, s.data.to_vec(), s.mss));
        }
        v
    }

    fn give(c: &mut Conn, now: u64, b: &[u8]) {
        c.input(now, &ip::parse(b).unwrap());
    }

    /// Connected, the peer's MSS 1000 and window 60,000.
    fn open() -> Conn {
        let mut c = Conn::connect(ME, PEER, ISS);
        let s = sent(&mut c, 0);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].0, s[0].2, s[0].4), (ISS, flag::SYN, Some(MSS)));
        give(
            &mut c,
            30,
            &from_peer(
                IRS,
                ISS.wrapping_add(1),
                flag::SYN | flag::ACK,
                60_000,
                &[],
                Some(1000),
            ),
        );
        assert_eq!(c.state(), State::Established);
        let s = sent(&mut c, 30);
        assert_eq!((s[0].1, s[0].2), (IRS + 1, flag::ACK));
        c
    }

    #[test]
    fn the_handshake_takes_the_peers_mss_and_opens_ten_segments() {
        let mut c = open();
        assert_eq!(c.cwnd(), INITIAL_WINDOW * 1000);
        // The first RTT sample (30 ms) sets the timer to its floor.
        assert_eq!(c.rto(), 200);
        assert_eq!(c.write(&[7u8; 30_000]), 30_000);
        let s = sent(&mut c, 31);
        assert_eq!(s.len(), 10, "ten segments before the first ACK");
        assert!(s.iter().all(|x| x.3.len() == 1000));
        assert_eq!(s[1].0, ISS.wrapping_add(1 + 1000), "sequence wraps cleanly");
    }

    #[test]
    fn a_lost_segment_is_resent_on_three_duplicate_acks_without_a_timer() {
        let mut c = open();
        c.write(&[1u8; 20_000]);
        let s = sent(&mut c, 31);
        let base = ISS.wrapping_add(1);
        // Segment 0 arrives, segment 1 is lost, 2-4 arrive: one ACK and
        // three duplicates of it.
        let ack1 = base.wrapping_add(1000);
        for _ in 0..4 {
            give(
                &mut c,
                40,
                &from_peer(IRS + 1, ack1, flag::ACK, 60_000, &[], None),
            );
        }
        let r = sent(&mut c, 40);
        assert_eq!(r[0].0, s[1].0, "the hole, first");
        assert_eq!(r[0].3.len(), 1000);
        // The hole filled: everything up to the flight's end acknowledged.
        let end = s.last().map(|x| x.0.wrapping_add(1000)).unwrap();
        give(
            &mut c,
            60,
            &from_peer(IRS + 1, end, flag::ACK, 60_000, &[], None),
        );
        assert_eq!(c.state(), State::Established);
    }

    #[test]
    fn silence_resends_from_the_oldest_byte_and_backs_off() {
        let mut c = open();
        c.write(&[2u8; 3000]);
        let s = sent(&mut c, 31);
        assert_eq!(s.len(), 3);
        let rto = c.rto();
        assert!(sent(&mut c, 31 + rto - 1).is_empty());
        let r = sent(&mut c, 31 + rto);
        assert_eq!(r.len(), 1, "one segment: the window collapsed to one");
        assert_eq!(r[0].0, s[0].0);
        assert_eq!(c.cwnd(), 1000);
        assert_eq!(c.rto(), 2 * rto);
    }

    #[test]
    fn a_blind_reset_is_challenged_and_only_the_exact_one_ends_it() {
        let mut c = open();
        give(
            &mut c,
            50,
            &from_peer(IRS + 1 + 500, 0, flag::RST, 0, &[], None),
        );
        assert_eq!(c.state(), State::Established);
        let s = sent(&mut c, 50);
        assert_eq!((s[0].1, s[0].2), (IRS + 1, flag::ACK), "challenge ACK");
        // A SYN on the open connection: a challenge ACK, not a reset.
        give(&mut c, 51, &from_peer(IRS + 1, 0, flag::SYN, 0, &[], None));
        assert_eq!(sent(&mut c, 51).len(), 1);
        assert_eq!(c.state(), State::Established);
        // Far outside the window: nothing at all.
        give(
            &mut c,
            52,
            &from_peer(IRS + 900_000, 0, flag::RST, 0, &[], None),
        );
        assert!(sent(&mut c, 52).is_empty());
        give(&mut c, 53, &from_peer(IRS + 1, 0, flag::RST, 0, &[], None));
        assert_eq!(c.state(), State::Closed(End::Reset));
    }

    #[test]
    fn data_is_read_in_order_acked_every_second_segment_and_a_gap_asks_again() {
        let mut c = open();
        give(
            &mut c,
            40,
            &from_peer(
                IRS + 1,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                b"hello ",
                None,
            ),
        );
        assert!(sent(&mut c, 40).is_empty(), "a lone segment waits");
        assert_eq!(c.timer(), Some(40 + ACK_DELAY));
        give(
            &mut c,
            41,
            &from_peer(
                IRS + 7,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                b"world",
                None,
            ),
        );
        let s = sent(&mut c, 41);
        assert_eq!(s[0].1, IRS + 12, "the second at once");
        // A segment past a hole: dropped, the ACK repeated.
        give(
            &mut c,
            42,
            &from_peer(
                IRS + 20,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                b"later",
                None,
            ),
        );
        let s = sent(&mut c, 42);
        assert_eq!(s[0].1, IRS + 12);
        // A repeat of what's in: trimmed, the new part taken.
        give(
            &mut c,
            43,
            &from_peer(
                IRS + 7,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                b"world!",
                None,
            ),
        );
        let mut b = [0u8; 32];
        let n = c.read(&mut b);
        assert_eq!(&b[..n], b"hello world!");
    }

    #[test]
    fn our_close_runs_through_time_wait_and_theirs_through_last_ack() {
        let mut c = open();
        c.write(b"bye");
        c.close();
        let s = sent(&mut c, 40);
        assert_eq!(s.len(), 2);
        assert_eq!(s[1].2, flag::FIN | flag::ACK);
        assert_eq!(c.state(), State::FinWait1);
        let fin = s[1].0;
        give(
            &mut c,
            50,
            &from_peer(IRS + 1, fin.wrapping_add(1), flag::ACK, 60_000, &[], None),
        );
        assert_eq!(c.state(), State::FinWait2);
        give(
            &mut c,
            60,
            &from_peer(
                IRS + 1,
                fin.wrapping_add(1),
                flag::FIN | flag::ACK,
                60_000,
                &[],
                None,
            ),
        );
        assert_eq!(c.state(), State::TimeWait);
        assert_eq!(sent(&mut c, 60)[0].1, IRS + 2);
        assert!(sent(&mut c, 60 + TIME_WAIT - 1).is_empty());
        assert_eq!(c.state(), State::TimeWait);
        sent(&mut c, 60 + TIME_WAIT);
        assert_eq!(c.state(), State::Closed(End::Done));

        let mut c = open();
        give(
            &mut c,
            40,
            &from_peer(
                IRS + 1,
                ISS.wrapping_add(1),
                flag::FIN | flag::ACK,
                60_000,
                b"x",
                None,
            ),
        );
        assert_eq!(c.state(), State::CloseWait);
        assert!(!c.finished(), "the last byte not yet read");
        c.read(&mut [0u8; 4]);
        assert!(c.finished());
        c.close();
        let s = sent(&mut c, 41);
        assert_eq!(c.state(), State::LastAck);
        let fin = s.last().unwrap().0;
        give(
            &mut c,
            45,
            &from_peer(IRS + 3, fin.wrapping_add(1), flag::ACK, 60_000, &[], None),
        );
        assert_eq!(c.state(), State::Closed(End::Done));
    }

    #[test]
    fn a_refused_connection_ends_and_a_silent_one_times_out() {
        let mut c = Conn::connect(ME, PEER, ISS);
        sent(&mut c, 0);
        // An RST without the right ACK is passed over; with it, refused.
        give(
            &mut c,
            5,
            &from_peer(0, 1234, flag::RST | flag::ACK, 0, &[], None),
        );
        assert_eq!(c.state(), State::SynSent);
        give(
            &mut c,
            6,
            &from_peer(0, ISS.wrapping_add(1), flag::RST | flag::ACK, 0, &[], None),
        );
        assert_eq!(c.state(), State::Closed(End::Reset));

        let mut c = Conn::connect(ME, PEER, ISS);
        let mut now = 0;
        let mut syns = 0;
        loop {
            syns += sent(&mut c, now).len();
            match c.timer() {
                Some(t) => now = t,
                None => break,
            }
        }
        assert_eq!(c.state(), State::Closed(End::TimedOut));
        assert_eq!(syns, 1 + 8);
        assert!(now > RTO_INITIAL * 100, "backed off");
    }

    /// A segment from the peer with raw `opts` (a multiple of four bytes).
    fn with_opts(seq: u32, flags: u8, data: &[u8], opts: &[u8]) -> Vec<u8> {
        let tl = TCP_HEADER + opts.len() + data.len();
        let mut b = vec![0u8; HEADER + tl];
        ip::header(&mut b, (PEER.0, ME.0), 6, 1, tl);
        let t = &mut b[HEADER..];
        t[0..2].copy_from_slice(&PEER.1.to_be_bytes());
        t[2..4].copy_from_slice(&ME.1.to_be_bytes());
        t[4..8].copy_from_slice(&seq.to_be_bytes());
        t[8..12].copy_from_slice(&ISS.wrapping_add(1).to_be_bytes());
        t[12] = (((TCP_HEADER + opts.len()) / 4) as u8) << 4;
        t[13] = flags;
        t[14..16].copy_from_slice(&60_000u16.to_be_bytes());
        t[20..20 + opts.len()].copy_from_slice(opts);
        t[TCP_HEADER + opts.len()..].copy_from_slice(data);
        let c = fold(sum(ip::pseudo(PEER.0, ME.0, 6, tl), t));
        t[16..18].copy_from_slice(&c.to_be_bytes());
        b
    }

    /// Connected with SACK on both sides (the peer's MSS 1000).
    fn open_sack() -> Conn {
        let mut c = Conn::connect(ME, PEER, ISS);
        let mut out = [0u8; 1600];
        let n = c.poll(0, &mut out).unwrap();
        let p = ip::parse(&out[..n]).unwrap();
        let syn = parse(&p).unwrap();
        assert!(syn.sack_ok, "SACK offered in our SYN");
        assert_eq!(syn.mss, Some(MSS));
        give(
            &mut c,
            30,
            &with_opts(
                IRS,
                flag::SYN | flag::ACK,
                &[],
                &[2, 4, 3, 0xE8, 1, 1, 4, 2],
            ),
        );
        assert_eq!(c.state(), State::Established);
        sent(&mut c, 30);
        c
    }

    /// The SACK blocks of every packet `poll` has now.
    fn acks(c: &mut Conn, now: u64) -> Vec<(u32, Vec<(u32, u32)>)> {
        let mut v = Vec::new();
        let mut out = [0u8; 1600];
        while let Some(n) = c.poll(now, &mut out) {
            let p = ip::parse(&out[..n]).unwrap();
            let s = parse(&p).unwrap();
            v.push((s.ack, s.sack[..usize::from(s.sacks)].to_vec()));
        }
        v
    }

    fn seg(k: u32) -> Vec<u8> {
        (0..1000).map(|i| (k * 7 + i) as u8).collect()
    }

    /// R873/R875: the stream's health counted as it comes: a segment
    /// past a hole (lost on the air), one wholly had before (the peer
    /// resent it), the longest quiet between new data and the quiets
    /// past 250 ms; counted afresh on asking.
    #[test]
    fn what_the_data_went_through_is_counted() {
        let mut c = open_sack();
        let base = IRS + 1;
        let to = |c: &mut Conn, now: u64, k: u32| {
            give(
                c,
                now,
                &from_peer(
                    base + k * 1000,
                    ISS.wrapping_add(1),
                    flag::ACK,
                    60_000,
                    &seg(k),
                    None,
                ),
            );
            let _ = acks(c, now);
        };
        // 0 at 40 ms, 2 at 60 (1 lost), 1 at 700 (the hole filled after
        // a 640 ms quiet), 1 again at 710 (resent twice)
        to(&mut c, 40, 0);
        to(&mut c, 60, 2);
        to(&mut c, 700, 1);
        to(&mut c, 710, 1);
        let h = c.heard();
        assert_eq!((h.past_hole, h.again, h.cut), (1, 1, 0));
        assert_eq!((h.quiet_ms, h.quiets), (640, 1));
        c.heard_afresh();
        let h = c.heard();
        assert_eq!((h.past_hole, h.again, h.quiet_ms, h.quiets), (0, 0, 0, 0));
    }

    /// R873 (kit e6f4914a: Spotify quiet up to 5 s, nothing lost): a
    /// buffer filled to within a segment leaves the sender a window too
    /// small to use; a read that opens it by enough says so at once, not
    /// only one that opens it from entirely shut. A small read says
    /// nothing (no ACK for every few bytes).
    #[test]
    fn a_window_opened_enough_to_use_is_said_at_once() {
        let mut c = open_sack();
        let base = IRS + 1;
        let (mut k, mut wnd) = (0u32, u16::MAX);
        // filled until less than a segment of window is left
        while wnd as usize >= MSS as usize {
            give(
                &mut c,
                40,
                &from_peer(
                    base + k * 1000,
                    ISS.wrapping_add(1),
                    flag::ACK,
                    60_000,
                    &seg(k),
                    None,
                ),
            );
            k += 1;
            let mut out = [0u8; 1600];
            while let Some(n) = c.poll(40 + u64::from(k), &mut out) {
                let p = ip::parse(&out[..n]).unwrap();
                wnd = parse(&p).unwrap().window;
            }
        }
        let windows = |c: &mut Conn, now: u64| {
            let mut v = Vec::new();
            let mut out = [0u8; 1600];
            while let Some(n) = c.poll(now, &mut out) {
                let p = ip::parse(&out[..n]).unwrap();
                v.push(parse(&p).unwrap().window);
            }
            v
        };
        let mut buf = [0u8; 4000];
        assert_eq!(c.read(&mut buf[..100]), 100);
        assert!(windows(&mut c, 200).is_empty(), "a small read says nothing");
        assert_eq!(c.read(&mut buf), 4000);
        let w = windows(&mut c, 201);
        assert_eq!(w.len(), 1, "the opened window said at once: {w:?}");
        assert!(usize::from(w[0]) >= 4000, "{w:?}");
    }

    #[test]
    fn segments_past_a_hole_are_held_reported_and_joined_when_it_fills() {
        let mut c = open_sack();
        let base = IRS + 1;
        // segments 0..6 sent; 1 and 4 lost
        for k in [0u32, 2, 3, 5] {
            give(
                &mut c,
                40,
                &from_peer(
                    base + k * 1000,
                    ISS.wrapping_add(1),
                    flag::ACK,
                    60_000,
                    &seg(k),
                    None,
                ),
            );
        }
        let a = acks(&mut c, 40);
        let last = a.last().unwrap();
        assert_eq!(last.0, base + 1000, "still asking for segment 1");
        // the newest run first, then the older
        assert_eq!(
            last.1,
            [(base + 5000, base + 6000), (base + 2000, base + 4000)]
        );
        // the hole at 1 filled: up to 4 joined at once, acknowledged now
        give(
            &mut c,
            50,
            &from_peer(
                base + 1000,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                &seg(1),
                None,
            ),
        );
        let a = acks(&mut c, 50);
        assert_eq!(a[0].0, base + 4000);
        assert_eq!(a[0].1, [(base + 5000, base + 6000)]);
        // read part of it: the held run moves with the buffer
        let mut b = vec![0u8; 2500];
        assert_eq!(c.read(&mut b), 2500);
        give(
            &mut c,
            60,
            &from_peer(
                base + 4000,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                &seg(4),
                None,
            ),
        );
        let a = acks(&mut c, 60);
        assert_eq!((a[0].0, a[0].1.len()), (base + 6000, 0));
        let mut all = b.clone();
        let mut rest = vec![0u8; 10_000];
        let n = c.read(&mut rest);
        all.extend_from_slice(&rest[..n]);
        let want: Vec<u8> = (0..6).flat_map(seg).collect();
        assert_eq!(all, want, "every byte in order");
    }

    #[test]
    fn runs_merge_and_overlaps_are_taken_once() {
        let mut c = open_sack();
        let base = IRS + 1;
        let data: Vec<u8> = (0..5000u32).map(|i| (i * 13) as u8).collect();
        let part = |a: u32, b: u32| {
            from_peer(
                base + a,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                &data[a as usize..b as usize],
                None,
            )
        };
        give(&mut c, 40, &part(3000, 4000));
        give(&mut c, 40, &part(1000, 2000));
        give(&mut c, 40, &part(1500, 3200)); // bridges both
        let a = acks(&mut c, 40);
        assert_eq!(a.last().unwrap().1, [(base + 1000, base + 4000)]);
        give(&mut c, 41, &part(0, 1000));
        give(&mut c, 41, &part(4000, 5000));
        let mut b = vec![0u8; 6000];
        let n = c.read(&mut b);
        assert_eq!(&b[..n], &data[..]);
    }

    #[test]
    fn more_runs_than_kept_still_read_right_once_resent() {
        let mut c = open_sack();
        let base = IRS + 1;
        // ten runs with holes between: only the newest eight remembered
        for k in 0..10u32 {
            give(
                &mut c,
                40,
                &from_peer(
                    base + (2 * k + 1) * 100,
                    ISS.wrapping_add(1),
                    flag::ACK,
                    60_000,
                    &[k as u8 + 1; 100],
                    None,
                ),
            );
        }
        let a = acks(&mut c, 40);
        assert_eq!(a.last().unwrap().1.len(), 4, "four blocks reported");
        assert_eq!(
            a.last().unwrap().1[0],
            (base + 1900, base + 2000),
            "the newest first"
        );
        // the whole range resent: every byte right
        let all: Vec<u8> = (0..20u32)
            .flat_map(|i| vec![if i % 2 == 1 { (i / 2) as u8 + 1 } else { 0xEE }; 100])
            .collect();
        give(
            &mut c,
            50,
            &from_peer(base, ISS.wrapping_add(1), flag::ACK, 60_000, &all, None),
        );
        let mut b = vec![0u8; 3000];
        let n = c.read(&mut b);
        assert_eq!(&b[..n], &all[..]);
    }

    #[test]
    fn data_past_the_window_isnt_held_and_without_sack_no_blocks_are_sent() {
        // Conn's receive buffer is 8,192 bytes
        let mut c = open_sack();
        let base = IRS + 1;
        give(
            &mut c,
            40,
            &from_peer(
                base + 8_000,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                &[1; 1000],
                None,
            ),
        );
        let a = acks(&mut c, 40);
        // only the 192 bytes inside the window are held
        assert_eq!(a.last().unwrap().1, [(base + 8_000, base + 8_192)]);
        let mut plain = open();
        give(
            &mut plain,
            40,
            &from_peer(
                base + 3000,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                &[1; 100],
                None,
            ),
        );
        let mut out = [0u8; 1600];
        let n = plain.poll(40, &mut out).unwrap();
        let p = ip::parse(&out[..n]).unwrap();
        assert_eq!(parse(&p).unwrap().sacks, 0, "the peer didn't offer SACK");
        // still held: the hole filled, it is all read
        give(
            &mut plain,
            41,
            &from_peer(
                base,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                &[2; 3000],
                None,
            ),
        );
        let mut b = vec![0u8; 4000];
        assert_eq!(plain.read(&mut b), 3100);
    }

    /// The peer's pure ACK of `ack` with SACK `blocks`.
    fn peer_ack(ack: u32, blocks: &[(u32, u32)]) -> Vec<u8> {
        let mut opts = vec![1, 1, 5, (2 + 8 * blocks.len()) as u8];
        for (l, r) in blocks {
            opts.extend_from_slice(&l.to_be_bytes());
            opts.extend_from_slice(&r.to_be_bytes());
        }
        let mut b = with_opts(IRS + 1, flag::ACK, &[], &opts);
        let t = &mut b[HEADER..];
        t[8..12].copy_from_slice(&ack.to_be_bytes());
        t[16..18].copy_from_slice(&[0, 0]);
        let tl = t.len();
        let c = fold(sum(ip::pseudo(PEER.0, ME.0, 6, tl), t));
        t[16..18].copy_from_slice(&c.to_be_bytes());
        b
    }

    #[test]
    fn sacked_holes_are_resent_one_a_duplicate_ack_and_nothing_held_is_sent_twice() {
        let mut c = open_sack();
        let b = ISS.wrapping_add(1);
        assert_eq!(c.write(&[9u8; 10_000]), 10_000);
        let s = sent(&mut c, 40);
        assert_eq!(s.len(), 10);
        // 1 and 4 lost
        give(&mut c, 50, &peer_ack(b.wrapping_add(1000), &[]));
        assert!(sent(&mut c, 50).is_empty());
        let k = |n: u32| b.wrapping_add(n * 1000);
        let mut resent: Vec<(u32, usize)> = Vec::new();
        let steps: [&[(u32, u32)]; 5] = [
            &[(k(2), k(3))],
            &[(k(2), k(4))],
            &[(k(5), k(6)), (k(2), k(4))],
            &[(k(5), k(7)), (k(2), k(4))],
            &[(k(5), k(8)), (k(2), k(4))],
        ];
        for (i, blocks) in steps.iter().enumerate() {
            give(&mut c, 60 + i as u64, &peer_ack(k(1), blocks));
            for x in sent(&mut c, 60 + i as u64) {
                resent.push((x.0, x.3.len()));
            }
        }
        // the third duplicate resends 1; the fourth, 4 at once (NewReno
        // would wait a round trip for a partial ACK)
        assert_eq!(resent, [(k(1), 1000), (k(4), 1000)]);
        for (seq, len) in &resent {
            for (l, r) in [(k(2), k(4)), (k(5), k(8))] {
                let end = seq.wrapping_add(*len as u32);
                assert!(!(lt_(*seq, r) && lt_(l, end)), "resent SACKed data");
            }
        }
        // both holes in: everything acknowledged, recovery over
        give(&mut c, 80, &peer_ack(k(10), &[]));
        assert!(sent(&mut c, 80).is_empty());
    }

    fn lt_(a: u32, b: u32) -> bool {
        (a.wrapping_sub(b) as i32) < 0
    }

    #[test]
    fn a_resend_is_cut_at_the_next_sacked_edge_and_a_timeout_forgets_the_scoreboard() {
        let mut c = open_sack();
        let b = ISS.wrapping_add(1);
        c.write(&[3u8; 6_000]);
        sent(&mut c, 40);
        // the peer has 1500 onward of what it was sent
        for _ in 0..3 {
            give(
                &mut c,
                50,
                &peer_ack(b, &[(b.wrapping_add(1500), b.wrapping_add(6000))]),
            );
        }
        let s = sent(&mut c, 50);
        assert_eq!((s[0].0, s[0].3.len()), (b, 1000));
        // the fourth: the rest of the hole, 500 bytes, cut at the edge
        give(
            &mut c,
            51,
            &peer_ack(b, &[(b.wrapping_add(1500), b.wrapping_add(6000))]),
        );
        let s = sent(&mut c, 51);
        assert_eq!((s[0].0, s[0].3.len()), (b.wrapping_add(1000), 500));
        // silence: a timeout resends a whole segment from the oldest byte
        let t = c.timer().unwrap();
        let s = sent(&mut c, t);
        assert_eq!((s[0].0, s[0].3.len()), (b, 1000));
    }

    /// A shut window whose opening was lost: asked for by an empty ACK one
    /// sequence back, on a timer that backs off; a peer that answers keeps
    /// the connection for ever, and the data goes once it opens.
    #[test]
    fn a_shut_window_is_asked_about_until_it_opens() {
        let mut c = open();
        let base = ISS.wrapping_add(1);
        give(
            &mut c,
            31,
            &from_peer(IRS + 1, base, flag::ACK, 0, &[], None),
        );
        c.write(&[5u8; 1500]);
        assert!(sent(&mut c, 40).is_empty(), "nothing into a shut window");
        let mut now = 40;
        let mut waits = Vec::new();
        for _ in 0..20 {
            let t = c.timer().expect("a shut window waits on time");
            waits.push(t - now);
            now = t;
            let s = sent(&mut c, now);
            assert_eq!(s.len(), 1);
            assert_eq!((s[0].0, s[0].2), (base.wrapping_sub(1), flag::ACK));
            assert!(s[0].3.is_empty(), "no data goes twice");
            give(
                &mut c,
                now,
                &from_peer(IRS + 1, base, flag::ACK, 0, &[], None),
            );
        }
        assert_eq!(c.state(), State::Established, "it answers: it is kept");
        assert_eq!(waits[1], 2 * waits[0]);
        assert_eq!(*waits.last().unwrap(), crate::tcp::RTO_MAX);
        give(
            &mut c,
            now,
            &from_peer(IRS + 1, base, flag::ACK, 60_000, &[], None),
        );
        let s = sent(&mut c, now);
        assert_eq!(s.iter().map(|x| x.3.len()).sum::<usize>(), 1500);
        assert_eq!(s[0].0, base);
    }

    #[test]
    fn a_peer_silent_behind_a_shut_window_is_given_up() {
        let mut c = open();
        let base = ISS.wrapping_add(1);
        give(
            &mut c,
            31,
            &from_peer(IRS + 1, base, flag::ACK, 0, &[], None),
        );
        c.write(&[5u8; 100]);
        sent(&mut c, 40);
        let mut asks = 0;
        while let Some(t) = c.timer() {
            asks += sent(&mut c, t).len();
        }
        assert_eq!(asks, usize::from(crate::tcp::RETRIES));
        assert_eq!(c.state(), State::Closed(End::TimedOut));
    }

    /// The window taken back while data was on its way: the timeout turns
    /// into asking, and the data is resent once it opens.
    #[test]
    fn a_window_shut_over_data_on_its_way_loses_nothing() {
        let mut c = open();
        let base = ISS.wrapping_add(1);
        c.write(&[6u8; 2000]);
        assert_eq!(sent(&mut c, 40).len(), 2);
        give(
            &mut c,
            50,
            &from_peer(IRS + 1, base, flag::ACK, 0, &[], None),
        );
        let mut now = 50;
        for _ in 0..12 {
            now = c.timer().unwrap();
            sent(&mut c, now);
            give(
                &mut c,
                now,
                &from_peer(IRS + 1, base, flag::ACK, 0, &[], None),
            );
        }
        assert_eq!(c.state(), State::Established);
        give(
            &mut c,
            now,
            &from_peer(IRS + 1, base, flag::ACK, 60_000, &[], None),
        );
        assert_eq!(sent(&mut c, now)[0].0, base);
    }

    #[test]
    fn nothing_is_taken_past_the_peers_close() {
        let mut c = open();
        let ack = ISS.wrapping_add(1);
        // held past a hole, then the FIN ends the stream before it
        give(
            &mut c,
            39,
            &from_peer(IRS + 10, ack, flag::ACK, 60_000, b"held", None),
        );
        give(
            &mut c,
            40,
            &from_peer(IRS + 1, ack, flag::FIN | flag::ACK, 60_000, b"end", None),
        );
        assert_eq!(c.state(), State::CloseWait);
        sent(&mut c, 40);
        give(
            &mut c,
            41,
            &from_peer(IRS + 5, ack, flag::ACK, 60_000, b"moreXheld", None),
        );
        assert_eq!(sent(&mut c, 41)[0].1, IRS + 5, "said again, not taken");
        let mut b = [0u8; 32];
        let n = c.read(&mut b);
        assert_eq!(&b[..n], b"end");
        assert!(c.finished());
    }

    /// RFC 5961 5.2: data with an ACK older than any window offered is a
    /// guess, not the peer's.
    #[test]
    fn data_with_an_ack_out_of_all_reach_is_refused() {
        let mut c = open();
        let old = ISS.wrapping_add(1).wrapping_sub(70_000);
        give(
            &mut c,
            40,
            &from_peer(IRS + 1, old, flag::ACK, 60_000, b"evil", None),
        );
        assert_eq!(c.read(&mut [0u8; 8]), 0);
        assert_eq!(sent(&mut c, 40).len(), 1, "challenged");
        let near = ISS.wrapping_add(1).wrapping_sub(50_000);
        give(
            &mut c,
            41,
            &from_peer(IRS + 1, near, flag::ACK, 60_000, b"late", None),
        );
        assert_eq!(
            c.read(&mut [0u8; 8]),
            4,
            "an old one of the peer's own is fine"
        );
    }

    /// Two ends that disagree must not answer each other without end.
    #[test]
    fn empty_segments_out_of_place_are_answered_twice_a_second_at_most() {
        let mut c = open();
        let mut said = 0;
        for k in 0..1000u64 {
            let stray = from_peer(
                IRS + 900_000,
                ISS.wrapping_add(1),
                flag::ACK,
                60_000,
                &[],
                None,
            );
            give(&mut c, 100 + k, &stray);
            said += sent(&mut c, 100 + k).len();
        }
        assert_eq!(said, 2);
    }

    #[test]
    fn duplicate_acks_without_end_dont_overflow_the_window() {
        let mut c = open();
        c.write(&[1u8; 20_000]);
        sent(&mut c, 31);
        let dup = from_peer(IRS + 1, ISS.wrapping_add(1), flag::ACK, 60_000, &[], None);
        for _ in 0..5_000 {
            give(&mut c, 40, &dup);
        }
        assert!(c.cwnd() <= 1 << 20);
    }

    #[test]
    fn random_segments_never_panic() {
        let mut seed = 0xC0FF_EE11_u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for _ in 0..3_000 {
            let mut c = open();
            c.write(&[3u8; 5000]);
            let mut now = 40;
            for _ in 0..20 {
                now += u64::from(rnd() % 300);
                let near = |x: u32, r: u32| x.wrapping_add(r % 4000).wrapping_sub(2000);
                let seq = near(IRS + 1, rnd());
                let ack = near(ISS.wrapping_add(1), rnd());
                let flags = (rnd() & 0x1F) as u8;
                let data = vec![9u8; (rnd() % 1500) as usize];
                give(
                    &mut c,
                    now,
                    &from_peer(seq, ack, flags, rnd() as u16, &data, None),
                );
                sent(&mut c, now);
                c.read(&mut [0u8; 4096]);
            }
        }
    }
}

mod dns {
    use crate::dns::{self, Error, HOPS};

    /// The server's answer to `q`: the question echoed, then `records`
    /// (each already in wire form).
    fn reply(q: &[u8], rcode: u8, records: &[Vec<u8>]) -> Vec<u8> {
        let mut m = q.to_vec();
        m[2] = 0x81;
        m[3] = 0x80 | rcode;
        m[6..8].copy_from_slice(&(records.len() as u16).to_be_bytes());
        for r in records {
            m.extend_from_slice(r);
        }
        m
    }

    /// An A record named by a pointer to the question's name (offset 12).
    fn a(ip: [u8; 4], ttl: u32) -> Vec<u8> {
        [
            &[0xC0, 12, 0, 1, 0, 1][..],
            &ttl.to_be_bytes(),
            &[0, 4],
            &ip,
        ]
        .concat()
    }

    #[test]
    fn the_query_mixes_case_and_the_answer_must_echo_it() {
        let mut q = [0u8; 64];
        let n = dns::query("Api.Example.com.", 0xBEEF, 0b1010_0101, &mut q).unwrap();
        let q = &q[..n];
        assert_eq!(q[..6], [0xBE, 0xEF, 1, 0, 0, 1]);
        assert_eq!(&q[12..16], b"\x03ApI");
        let m = reply(
            q,
            0,
            &[a([93, 184, 216, 34], 300), a([93, 184, 216, 35], 60)],
        );
        let mut out = [[0u8; 4]; 4];
        assert_eq!(dns::answer(q, &m, &mut out), Ok((2, 60)));
        assert_eq!(out[1], [93, 184, 216, 35]);
        // The case changed (a forger who didn't know it): refused.
        let mut forged = m.clone();
        forged[13] ^= 0x20;
        assert_eq!(dns::answer(q, &forged, &mut out), Err(Error::NotOurs));
        // Another ID; not a response.
        let mut other = m.clone();
        other[1] ^= 1;
        assert_eq!(dns::answer(q, &other, &mut out), Err(Error::NotOurs));
        let mut asked = m.clone();
        asked[2] &= 0x7F;
        assert_eq!(dns::answer(q, &asked, &mut out), Err(Error::NotOurs));
        // No such name.
        assert_eq!(
            dns::answer(q, &reply(q, 3, &[]), &mut out),
            Err(Error::Server(3))
        );
    }

    #[test]
    fn an_aaaa_query_takes_only_ipv6_records_of_sixteen_bytes() {
        let mut q = [0u8; 64];
        let n = dns::query_kind("example.com", dns::kind::AAAA, 7, 0, &mut q).unwrap();
        let q = &q[..n];
        assert_eq!(q[n - 4..], [0, 28, 0, 1]);
        let v6 = |ip: [u8; 16], ttl: u32| {
            [
                &[0xC0, 12, 0, 28, 0, 1][..],
                &ttl.to_be_bytes(),
                &[0, 16],
                &ip,
            ]
            .concat()
        };
        let mut ip = [0u8; 16];
        ip[..4].copy_from_slice(&[0x20, 0x01, 0x0D, 0xB8]);
        ip[15] = 1;
        // an A record in the answer, and an AAAA of the wrong length:
        // both passed over
        let mut short = v6(ip, 5);
        short[11] = 4;
        short.truncate(16);
        let m = reply(q, 0, &[a([1, 2, 3, 4], 9), short, v6(ip, 120)]);
        let mut out = [[0u8; 16]; 2];
        assert_eq!(dns::answer6(q, &m, &mut out), Ok((1, 120)));
        assert_eq!(out[0], ip);
        // and the A reader ignores the AAAA
        let mut out4 = [[0u8; 4]; 2];
        assert_eq!(dns::answer(q, &m, &mut out4), Ok((1, 9)));
    }

    #[test]
    fn bad_names_are_refused() {
        let mut q = [0u8; 300];
        assert_eq!(dns::query("", 1, 0, &mut q), Err(Error::BadName));
        assert_eq!(dns::query("a..b", 1, 0, &mut q), Err(Error::BadName));
        assert_eq!(
            dns::query(&"x".repeat(64), 1, 0, &mut q),
            Err(Error::BadName)
        );
        assert_eq!(
            dns::query(&"a.".repeat(130), 1, 0, &mut q),
            Err(Error::BadName)
        );
        assert_eq!(
            dns::query("ok.example", 1, 0, &mut [0u8; 10]),
            Err(Error::NoRoom)
        );
    }

    #[test]
    fn a_cname_is_passed_over_and_pointers_may_not_loop_or_point_ahead() {
        let mut q = [0u8; 64];
        let n = dns::query("www.example.com", 7, 0, &mut q).unwrap();
        let q = &q[..n];
        // A CNAME record (type 5) and then the A record.
        let cname = [&[0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 9, 0, 2][..], &[0xC0, 16]].concat();
        let m = reply(q, 0, &[cname, a([1, 2, 3, 4], 30)]);
        let mut out = [[0u8; 4]; 2];
        assert_eq!(dns::answer(q, &m, &mut out), Ok((1, 30)));
        // A pointer to itself (a loop), and one pointing ahead.
        let at = q.len() as u8;
        let looped = reply(
            q,
            0,
            &[[&[0xC0, at][..], &[0, 1, 0, 1, 0, 0, 0, 1, 0, 4, 1, 1, 1, 1]].concat()],
        );
        assert_eq!(dns::answer(q, &looped, &mut out), Err(Error::NotOurs));
        let ahead = reply(
            q,
            0,
            &[[
                &[0xC0, at + 10][..],
                &[0, 1, 0, 1, 0, 0, 0, 1, 0, 4, 1, 1, 1, 1],
            ]
            .concat()],
        );
        assert_eq!(dns::answer(q, &ahead, &mut out), Err(Error::NotOurs));
        // A record whose length runs past the message.
        let short = reply(q, 0, &[vec![0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 1, 0, 40, 1]]);
        assert_eq!(dns::answer(q, &short, &mut out), Err(Error::NotOurs));
        // A chain of more than HOPS backward pointers.
        let mut chain = reply(q, 0, &[]);
        chain[7] = 1;
        let start = chain.len();
        for i in 0..=HOPS {
            let to = if i == 0 { 12 } else { start + 2 * (i - 1) };
            chain.extend_from_slice(&[0xC0 | (to >> 8) as u8, to as u8]);
        }
        let last = chain.len() - 2;
        let mut m = chain[..start].to_vec();
        m.extend_from_slice(&chain[start..]);
        m.extend_from_slice(&[
            0xC0 | (last >> 8) as u8,
            last as u8,
            0,
            1,
            0,
            1,
            0,
            0,
            0,
            1,
            0,
            4,
            1,
            1,
            1,
            1,
        ]);
        let _ = dns::answer(q, &m, &mut out);
    }

    #[test]
    fn random_answers_never_panic() {
        let mut seed = 0x5EED_1234_u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut q = [0u8; 64];
        let n = dns::query("a.example.org", 42, 0, &mut q).unwrap();
        let q = &q[..n];
        for _ in 0..50_000 {
            let k = (rnd() % 80) as usize;
            let mut m = reply(q, 0, &[]);
            m[7] = (rnd() % 6) as u8;
            m.extend((0..k).map(|_| rnd() as u8));
            let _ = dns::answer(q, &m, &mut [[0u8; 4]; 4]);
        }
    }
}

#[test]
fn an_address_set_by_hand_is_bound_at_once_and_never_renewed_or_ended() {
    let lease = dhcp::Lease {
        addr: ME,
        mask: [255, 255, 255, 0],
        router: Some(GW),
        dns: [Some([9, 9, 9, 9]), None],
        server: GW,
        secs: 60,
        t1: 30,
        t2: 50,
    };
    let mut c = Client::fixed(MAC, lease, 1_000);
    assert!(c.is_fixed());
    let State::Bound { lease: l, .. } = c.state() else {
        panic!("bound at once")
    };
    assert_eq!(
        (l.addr, l.mask, l.router, l.dns),
        (ME, lease.mask, Some(GW), lease.dns)
    );
    assert_eq!((l.server, l.secs), ([0; 4], u32::MAX), "no server, no end");
    let mut out = [0u8; 400];
    // years pass: nothing sent, never expired
    assert_eq!(c.on_tick(1_000 + 400 * 24 * 3_600_000, &mut out), Do::Wait);
    assert_eq!(c.renew(5_000, &mut out), Do::Wait, "RENEW keeps it as set");
    assert!(matches!(c.state(), State::Bound { step: 0, .. }));
    // a leased client is not fixed
    let (c, _) = Client::start(MAC, 5, None, 0, &mut out);
    assert!(!c.is_fixed());
}

#[test]
fn a_probe_asks_from_no_address_and_a_clash_is_told_from_our_own_echo() {
    let other: Mac = [0x02, 0, 0, 0, 0, 9];
    let p = arp::Arp::probe(MAC, ME);
    assert_eq!((p.op, p.spa, p.tpa, p.sha), (1, [0; 4], ME, MAC));
    // our own probe heard back (an access point echoes broadcasts): no clash
    assert!(!p.clashes(MAC, ME));
    // another host answering for it, or announcing it: a clash
    // the host holding it answers our probe (as our stack does for ours),
    // and that answer is the clash
    let held = p.answer(other, ME).expect("a holder answers a probe");
    assert!(held.clashes(MAC, ME));
    let reply = arp::Arp {
        op: 2,
        sha: other,
        spa: ME,
        tha: MAC,
        tpa: [0; 4],
    };
    assert!(reply.clashes(MAC, ME));
    assert!(arp::Arp::announce(other, ME).clashes(MAC, ME));
    // another host probing for the same address at the same time: a clash
    assert!(arp::Arp::probe(other, ME).clashes(MAC, ME));
    // anything about another address: none
    assert!(!arp::Arp::request(other, GW, [192, 168, 80, 99]).clashes(MAC, ME));
    assert!(!arp::Arp::probe(other, GW).clashes(MAC, ME));
}
