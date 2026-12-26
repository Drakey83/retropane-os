//! The serve loop (ADR-0041 S3b) over a made-up air: a whole open join
//! to an address and a ping's answer delivered; the ring drained, a
//! flood bounded; an unacknowledged frame sent again; a refused send
//! counted; the ARP answer sent before its request is handed on.

extern crate std;

use std::collections::VecDeque;
use std::vec::Vec;

use rp_drv_acx100::frame::{ASSOC_RESPONSE, AUTH, Protection};
use rp_net::arp::{self, Arp};
use rp_wlan::ccmp::snap;

use super::*;
use crate::session::Secret;
use crate::session::tests::{GW, GW_MAC, LEASED, STA, bss, data, dhcp_ack, mgmt, ours};

/// The air as the tests make it.
#[derive(Default)]
struct Fake {
    /// Frames waiting in the receive ring.
    rx: VecDeque<Vec<u8>>,
    /// Finished sends waiting (acknowledged or not).
    done: VecDeque<bool>,
    /// Every frame sent.
    sent: Vec<Vec<u8>>,
    /// Refuse every send.
    refuse: bool,
}

impl Air for Fake {
    fn send(&mut self, f: &[u8]) -> bool {
        if self.refuse {
            return false;
        }
        self.sent.push(f.to_vec());
        true
    }

    fn sent(&mut self) -> Option<bool> {
        self.done.pop_front()
    }

    fn take(&mut self, buf: &mut [u8]) -> Option<usize> {
        let f = self.rx.pop_front()?;
        buf[..f.len()].copy_from_slice(&f);
        Some(f.len())
    }
}

/// What `serve` handed on, owned.
#[derive(Debug, PartialEq, Eq)]
enum Got {
    Payload(u16, Vec<u8>),
    Event(Event),
}

fn run(air: &mut Fake, s: &mut Session<'_>, now: u64, counts: &mut Counts) -> Vec<Got> {
    let (mut rx, mut out) = ([0u8; 1600], [0u8; 1600]);
    let mut got = Vec::new();
    serve(
        air,
        s,
        now,
        (&mut rx, &mut out),
        &mut |o| {
            got.push(match o {
                Out::Payload(t, p) => Got::Payload(t, p.to_vec()),
                Out::Event(e) => Got::Event(e),
            });
        },
        counts,
    );
    got
}

/// An open session started on `air`, its authentication sent.
fn started<'a>(b: &'a frame::Bss, air: &mut Fake, counts: &mut Counts) -> Session<'a> {
    let mut out = [0u8; 1600];
    let (s, a) = Session::start(
        (STA, b, &frame::STA_RSN[..]),
        Secret::Open,
        ([0x77; 32], 0x1234_5678, None),
        1000,
        &mut out,
    );
    first(
        air,
        a,
        &out,
        &mut |_| panic!("nothing to hand on yet"),
        counts,
    );
    assert_eq!(air.sent.len(), 1);
    assert_eq!(air.sent[0][0], AUTH);
    s
}

#[test]
fn an_open_join_is_served_to_an_address_and_a_ping_delivered() {
    let b = bss(Protection::Open);
    let (mut air, mut c) = (Fake::default(), Counts::default());
    let mut s = started(&b, &mut air, &mut c);
    // the answers arrive together; one call takes both, then the clock
    // starts DHCP: joined, and the DISCOVER out
    air.done.push_back(true);
    air.rx.push_back(mgmt(AUTH, &[0, 0, 2, 0, 0, 0]));
    air.rx
        .push_back(mgmt(ASSOC_RESPONSE, &[0x11, 0, 0, 0, 5, 0xC0]));
    let got = run(&mut air, &mut s, 1010, &mut c);
    assert_eq!(got, std::vec![Got::Event(Event::Joined(5))]);
    let discover = air.sent.last().unwrap().clone();
    let (t, d) = ours(&discover, discover.len(), None);
    assert_eq!(t, snap::IPV4);
    // the ACK: the address ours, then the clock announces it
    air.rx
        .push_back(data([0xFF; 6], GW_MAC, snap::IPV4, &dhcp_ack(&d), None));
    let got = run(&mut air, &mut s, 1100, &mut c);
    let [Got::Event(Event::Up(l))] = got.as_slice() else {
        panic!("{got:?}")
    };
    assert_eq!(l.addr, LEASED);
    let got = run(&mut air, &mut s, 1110, &mut c);
    assert!(got.is_empty(), "{got:?}");
    let ann = air.sent.last().unwrap().clone();
    assert_eq!(ours(&ann, ann.len(), None).0, snap::ARP, "announced");
    // a packet for us: handed to the stack as it came
    air.rx
        .push_back(data(STA, GW_MAC, snap::IPV4, &[0x45; 40], None));
    let got = run(&mut air, &mut s, 2000, &mut c);
    assert_eq!(
        got,
        std::vec![Got::Payload(snap::IPV4, std::vec![0x45; 40])]
    );
    assert_eq!((c.taken, c.delivered, c.refused, c.full), (4, 1, 0, 0));
}

#[test]
fn the_arp_answer_goes_out_before_the_request_is_handed_on() {
    let b = bss(Protection::Open);
    let (mut air, mut c) = (Fake::default(), Counts::default());
    let mut s = started(&b, &mut air, &mut c);
    air.rx.push_back(mgmt(AUTH, &[0, 0, 2, 0, 0, 0]));
    air.rx
        .push_back(mgmt(ASSOC_RESPONSE, &[0x11, 0, 0, 0, 5, 0xC0]));
    run(&mut air, &mut s, 1010, &mut c);
    let discover = air.sent.last().unwrap().clone();
    let d = ours(&discover, discover.len(), None).1;
    air.rx
        .push_back(data([0xFF; 6], GW_MAC, snap::IPV4, &dhcp_ack(&d), None));
    run(&mut air, &mut s, 1100, &mut c);
    run(&mut air, &mut s, 1110, &mut c);
    let before = air.sent.len();
    let mut req = [0u8; arp::LEN];
    Arp::request(GW_MAC, GW, LEASED).write(&mut req);
    air.rx
        .push_back(data([0xFF; 6], GW_MAC, snap::ARP, &req, None));
    let got = run(&mut air, &mut s, 5000, &mut c);
    assert_eq!(got, std::vec![Got::Payload(snap::ARP, req.to_vec())]);
    assert_eq!(air.sent.len(), before + 1, "the answer sent");
    let r = air.sent.last().unwrap().clone();
    let (t, p) = ours(&r, r.len(), None);
    assert_eq!(t, snap::ARP);
    assert_eq!(Arp::parse(&p).unwrap().op, 2);
}

#[test]
fn the_ring_is_drained_and_a_flood_bounded() {
    let b = bss(Protection::Open);
    let (mut air, mut c) = (Fake::default(), Counts::default());
    let mut s = started(&b, &mut air, &mut c);
    // beacons from others: nothing to do, all taken
    for _ in 0..MAX_TAKEN + 8 {
        air.rx.push_back(mgmt(0x80, &[0; 12]));
    }
    run(&mut air, &mut s, 1010, &mut c);
    assert_eq!((c.taken, c.full), (MAX_TAKEN, 1), "one call's bound");
    assert_eq!(air.rx.len(), 8);
    run(&mut air, &mut s, 1011, &mut c);
    assert_eq!((c.taken, c.full), (MAX_TAKEN + 8, 1), "the rest next call");
    assert!(air.rx.is_empty());
}

#[test]
fn an_unacknowledged_frame_goes_again_and_a_refused_one_is_counted() {
    let b = bss(Protection::Open);
    let (mut air, mut c) = (Fake::default(), Counts::default());
    let mut s = started(&b, &mut air, &mut c);
    air.done.push_back(false);
    run(&mut air, &mut s, 1005, &mut c);
    assert_eq!(air.sent.len(), 2, "sent again at once");
    assert_eq!(air.sent[1][0], AUTH);
    // the ring full: the next try is refused, counted, and the session's
    // own wait tries again later
    air.refuse = true;
    air.done.push_back(false);
    run(&mut air, &mut s, 1006, &mut c);
    assert_eq!(c.refused, 1);
    assert_eq!(air.sent.len(), 2);
}

/// R866: Dell's block for "every beacon" as it was, and ours waking every
/// fifth beacon under a headset's music: the wake mode in the flag byte's
/// low bits, the interval next; off is off whatever the interval.
#[test]
fn the_power_block_wakes_every_beacon_or_every_nth() {
    assert_eq!(power_block(true), [0x80, 0, 1, 0x1E, 0, 0], "Dell's");
    assert_eq!(power_block(false), [0, 0, 1, 0x1E, 0, 0]);
    assert_eq!(power_block_every(true, 5), [0x82, 5, 1, 0x1E, 0, 0]);
    assert_eq!(power_block_every(false, 5), power_block(false));
    assert_eq!(power_block_every(true, 0), power_block(true));
}

/// The live level: the first frame's at once, then an eighth of the way a
/// frame, steady where it is steady at every level.
#[test]
fn the_level_follows_the_access_points_frames() {
    for l in 1..=255u8 {
        let mut a = averaged(0, l);
        assert_eq!(a / 16, u16::from(l), "the first frame's");
        for _ in 0..200 {
            a = averaged(a, l);
        }
        assert_eq!(a / 16, u16::from(l), "steady at {l}");
    }
    // 100 to 60: most of the way in a second and a half of beacons
    let mut a = averaged(0, 100);
    for _ in 0..15 {
        a = averaged(a, 60);
    }
    assert!((60..=66).contains(&(a / 16)), "{}", a / 16);
}
