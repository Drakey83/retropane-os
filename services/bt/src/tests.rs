//! The commands byte for byte as the specification lays them, events read
//! and refused, and the inquiry against a radio played here.

use super::*;
use event::{Event, parse};
use inquiry::{DEVICES, Do, Inquiry, Named};

/// An H4 event packet.
fn ev(code: u8, params: &[u8]) -> Vec<u8> {
    let mut p = vec![4, code, params.len() as u8];
    p.extend_from_slice(params);
    p
}

/// An Inquiry Result with RSSI for `devs` (address's last byte, class,
/// clock, RSSI), fields grouped as the specification lays them.
fn results(devs: &[(u8, u32, u16, i8)]) -> Vec<u8> {
    let mut d = vec![devs.len() as u8];
    for &(a, ..) in devs {
        d.extend_from_slice(&[a, 0x22, 0x33, 0x44, 0x55, 0x66]);
    }
    d.extend(devs.iter().map(|_| 1u8)); // page scan repetition mode R1
    d.extend(devs.iter().map(|_| 0u8)); // reserved
    for &(_, c, ..) in devs {
        d.extend_from_slice(&c.to_le_bytes()[..3]);
    }
    for &(.., k, _) in devs {
        d.extend_from_slice(&k.to_le_bytes());
    }
    d.extend(devs.iter().map(|&(.., r)| r as u8));
    ev(0x22, &d)
}

fn addr(a: u8) -> Addr {
    [a, 0x22, 0x33, 0x44, 0x55, 0x66]
}

fn name_ev(status: u8, a: u8, name: &[u8]) -> Vec<u8> {
    let mut d = vec![status];
    d.extend_from_slice(&addr(a));
    let mut n = [0u8; 248];
    n[..name.len()].copy_from_slice(name);
    d.extend_from_slice(&n);
    ev(0x07, &d)
}

fn sent(d: Do, out: &[u8]) -> Vec<u8> {
    match d {
        Do::Send(n) => out[..n].to_vec(),
        other => panic!("expected a send, got {other:?}"),
    }
}

#[test]
fn the_commands_are_the_specifications_bytes() {
    let mut out = [0u8; 64];
    let mut q = Inquiry::new();
    assert_eq!(sent(q.start(&mut out), &out), [1, 0x45, 0x0C, 1, 1]);
    let complete = ev(0x0E, &[1, 0x45, 0x0C, 0]);
    // HCI_Inquiry: the GIAC (0x9E8B33), 5.12 s, no limit on answers
    assert_eq!(
        sent(q.on_event(&complete, 0, &mut out), &out),
        [1, 0x01, 0x04, 5, 0x33, 0x8B, 0x9E, 4, 0]
    );
    assert!(q.with_rssi());
    assert_eq!(command(0x0C03, &[0; 256], &mut [0u8; 300]), None);
    assert_eq!(command(0x0C03, &[], &mut [0u8; 3]), None);
}

#[test]
fn events_are_read_whole_or_not_at_all() {
    // a length that isn't the packet's, either way
    assert_eq!(parse(&[4, 0x01, 2, 0]), None);
    assert_eq!(parse(&[4, 0x01, 1, 0, 0]), None);
    assert_eq!(parse(&[2, 0x01, 1, 0]), None, "not an event");
    assert_eq!(parse(&[4, 0x01]), None);
    // results whose count and bytes disagree
    let mut r = results(&[(1, 0x5A020C, 0x1234, -60)]);
    r[3] = 2;
    assert_eq!(parse(&r), None);
    // Command Status is four bytes exactly
    assert_eq!(parse(&ev(0x0F, &[0, 1, 1])), None);
    assert_eq!(
        parse(&ev(0x0F, &[0x0C, 1, 0x01, 0x04])),
        Some(Event::Status(0x0C, 1, 0x0401))
    );
    // a name with no zero: all of it; a short one: up to its zero
    let mut d = vec![0];
    d.extend_from_slice(&addr(7));
    d.extend_from_slice(b"Keys");
    assert_eq!(parse(&ev(0x07, &d)), Some(Event::Name(0, addr(7), b"Keys")));
    assert_eq!(parse(&ev(0x07, &[0, 1, 2])), None, "an address cut short");
    assert_eq!(parse(&ev(0x3E, &[1, 2])), Some(Event::Other(0x3E)));
}

#[test]
fn results_are_read_field_by_field_for_each_device() {
    let p = results(&[(1, 0x5A_020C, 0x1234, -71), (2, 0x24_0404, 0x0ABC, -38)]);
    let e = parse(&p).unwrap();
    let a = e.found(0).unwrap();
    let b = e.found(1).unwrap();
    assert_eq!(
        (a.addr, a.class, a.clock, a.rssi, a.scan_mode),
        (addr(1), 0x5A_020C, 0x1234, Some(-71), 1)
    );
    assert_eq!(
        (b.addr, b.class, b.clock, b.rssi),
        (addr(2), 0x24_0404, 0x0ABC, Some(-38))
    );
    assert_eq!(e.found(2), None);
    // without RSSI: two reserved bytes, no signal
    let mut d = vec![1u8];
    d.extend_from_slice(&addr(9));
    d.extend_from_slice(&[2, 0, 0, 0x0C, 0x02, 0x5A, 0x34, 0x12]);
    let p = ev(0x02, &d);
    let e = parse(&p).unwrap();
    let f = e.found(0).unwrap();
    assert_eq!(
        (f.addr, f.scan_mode, f.class, f.clock, f.rssi),
        (addr(9), 2, 0x5A_020C, 0x1234, None)
    );
}

/// A whole look: listed nearest first as they answer, a repeat only
/// updating its signal, then names nearest first with each one's clock
/// offset, a silent device shown by its address, done.
#[test]
fn devices_are_listed_as_they_answer_nearest_first_then_named() {
    let mut out = [0u8; 64];
    let mut q = Inquiry::new();
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    assert!(q.busy());
    assert_eq!(
        q.on_event(&results(&[(1, 0x5A_020C, 0x1234, -71)]), 100, &mut out),
        Do::Changed
    );
    assert_eq!(
        q.on_event(&results(&[(2, 0x24_0404, 0x0ABC, -38)]), 200, &mut out),
        Do::Changed
    );
    assert_eq!(
        q.on_event(&results(&[(2, 0x24_0404, 0x0ABC, -38)]), 300, &mut out),
        Do::Wait,
        "the same again"
    );
    let order: Vec<u8> = q.devices().map(|d| d.found.addr[0]).collect();
    assert_eq!(order, [2, 1]);
    // the inquiry ends: the nearest's name asked first, its clock marked valid
    let req = sent(q.on_event(&ev(0x01, &[0]), 5200, &mut out), &out);
    assert_eq!(
        req,
        [
            1, 0x19, 0x04, 10, 2, 0x22, 0x33, 0x44, 0x55, 0x66, 1, 0, 0xBC, 0x8A
        ]
    );
    let req = sent(
        q.on_event(&name_ev(0, 2, "Pat's keyboard".as_bytes()), 5400, &mut out),
        &out,
    );
    assert_eq!(req[4], 1, "then the other");
    // every name asked: another round while the search lasts (R757)
    let again = sent(q.on_event(&name_ev(0x04, 1, b""), 9000, &mut out), &out);
    assert_eq!(&again[..3], [1, 0x01, 0x04], "an inquiry again");
    assert!(q.busy());
    // 30 s on, the round ends with nothing new: done
    assert_eq!(q.on_event(&ev(0x01, &[0]), 30_000, &mut out), Do::Done);
    let d: Vec<_> = q.devices().map(|d| (d.name(), d.named)).collect();
    assert_eq!(
        d,
        [
            (Some("Pat's keyboard"), Named::Known),
            (None, Named::NoAnswer)
        ]
    );
    assert!(!q.busy());
}

const CANCELLED: &[u8] = &[1, 0x02, 0x04, 0];
const INQUIRE: [u8; 9] = [1, 0x01, 0x04, 5, 0x33, 0x8B, 0x9E, 1, 0];

/// R673: beside a joined Wi-Fi the search goes in slices, each asked for
/// only once Wi-Fi is quiet, cut at 640 ms, names asked after it and 640 ms
/// of air left before the next; over at 30 s as a whole one is.
#[test]
fn beside_wifi_a_search_goes_in_slices_with_its_air_between() {
    let mut out = [0u8; 64];
    let mut q = Inquiry::new();
    q.start(&mut out);
    q.beside_wifi(true, false);
    assert!(!q.wants_quiet());
    assert_eq!(
        q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out),
        Do::Wait
    );
    assert!(q.wants_quiet(), "asked before the slice");
    assert_eq!(q.on_tick(10, &mut out), Do::Wait, "not quiet yet");
    q.beside_wifi(true, true);
    assert_eq!(sent(q.on_tick(20, &mut out), &out), INQUIRE);
    q.on_event(&ev(0x0F, &[0, 1, 0x01, 0x04]), 25, &mut out);
    q.on_event(&results(&[(5, 0x24_0404, 0x10, -50)]), 300, &mut out);
    assert_eq!(q.on_tick(650, &mut out), Do::Wait);
    assert_eq!(sent(q.on_tick(660, &mut out), &out), [1, 0x02, 0x04, 0]);
    assert_eq!(q.on_tick(670, &mut out), Do::Wait, "cut once");
    assert!(q.wants_quiet(), "until the radio has stopped");
    let name = sent(q.on_event(&ev(0x0E, CANCELLED), 680, &mut out), &out);
    assert_eq!(&name[..3], [1, 0x19, 0x04], "its name at once");
    assert!(!q.wants_quiet());
    assert_eq!(
        q.on_event(&name_ev(0, 5, b"Headset"), 900, &mut out),
        Do::Changed,
        "shown, no command"
    );
    assert_eq!(q.on_tick(1500, &mut out), Do::Wait, "Wi-Fi's air");
    assert_eq!(q.on_tick(1540, &mut out), Do::Wait);
    assert!(q.wants_quiet());
    // Wi-Fi never quiet: the search goes on all the same
    q.beside_wifi(true, false);
    assert_eq!(sent(q.on_tick(1741, &mut out), &out), INQUIRE);
    // over by itself behind its cancel: the cancel's answer waited for
    sent(q.on_tick(2400, &mut out), &out);
    assert_eq!(q.on_event(&ev(0x01, &[0]), 2405, &mut out), Do::Wait);
    q.on_event(&ev(0x0E, CANCELLED), 2410, &mut out);
    assert_eq!((q.slices, q.looked), (2, 660 + 669));
    // Wi-Fi left: whole again
    q.on_tick(3100, &mut out);
    q.beside_wifi(false, false);
    assert_eq!(sent(q.on_tick(3110, &mut out), &out)[7], 4);
    assert!(!q.wants_quiet(), "a whole one asks nothing of Wi-Fi");
    assert_eq!(q.on_event(&ev(0x01, &[0]), 30_100, &mut out), Do::Done);
}

/// A slice whose cancel is never answered, and one refused, both go on;
/// stopped while its cancel is on the way, or in a gap, nothing more is
/// sent; 30 s on it is done from a gap.
#[test]
fn a_sliced_search_never_hangs_and_stops_cleanly() {
    let mut out = [0u8; 64];
    let begin = |out: &mut [u8]| {
        let mut q = Inquiry::new();
        q.start(out);
        q.beside_wifi(true, true);
        q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, out);
        sent(q.on_tick(0, out), out);
        q.on_event(&ev(0x0F, &[0, 1, 0x01, 0x04]), 5, out);
        q
    };
    let mut q = begin(&mut out);
    sent(q.on_tick(640, &mut out), &out);
    assert_eq!(q.on_tick(3200, &mut out), Do::Wait);
    assert_eq!(q.on_tick(3300, &mut out), Do::Changed, "taken as over");
    q.on_tick(3940, &mut out);
    assert_eq!(sent(q.on_tick(3950, &mut out), &out), INQUIRE);
    q.on_event(&ev(0x0F, &[0x0C, 1, 0x01, 0x04]), 3960, &mut out);
    assert!(!q.wants_quiet(), "refused: Wi-Fi let go");
    q.on_tick(5000, &mut out);
    assert_eq!(sent(q.on_tick(5010, &mut out), &out), INQUIRE);
    let mut q = begin(&mut out);
    assert!(q.cancel(&mut out).is_some());
    let mut q = begin(&mut out);
    sent(q.on_tick(640, &mut out), &out);
    assert_eq!(q.cancel(&mut out), None, "one cancel");
    assert!(!q.wants_quiet() && !q.busy());
    let mut q = begin(&mut out);
    sent(q.on_tick(640, &mut out), &out);
    q.on_event(&ev(0x0E, CANCELLED), 650, &mut out);
    assert_eq!(q.on_tick(30_000, &mut out), Do::Done);
}

#[test]
fn a_remembered_name_is_shown_at_once_and_never_asked() {
    let mut out = [0u8; 64];
    let mut q = Inquiry::new();
    q.remember(addr(5), b"Headset");
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    q.on_event(&results(&[(5, 0x24_0404, 0x10, -50)]), 10, &mut out);
    assert_eq!(q.devices().next().unwrap().name(), Some("Headset"));
    let again = sent(q.on_event(&ev(0x01, &[0]), 5200, &mut out), &out);
    assert_eq!(&again[..3], [1, 0x01, 0x04], "never asked: the next round");
    assert_eq!(q.on_event(&ev(0x01, &[0]), 30_100, &mut out), Do::Done);
    // a name learned is remembered for the next look
    let mut q = Inquiry::new();
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    q.on_event(&results(&[(6, 0, 0, -50)]), 10, &mut out);
    q.on_event(&ev(0x01, &[0]), 5200, &mut out);
    q.on_event(&name_ev(0, 6, b"Mouse"), 5300, &mut out);
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    q.on_event(&results(&[(6, 0, 0, -50)]), 10, &mut out);
    assert_eq!(q.devices().next().unwrap().name(), Some("Mouse"));
}

#[test]
fn a_radio_that_refuses_or_goes_quiet_never_hangs_the_list() {
    let mut out = [0u8; 64];
    // inquiry mode 1 refused: results without signal, still listed
    let mut q = Inquiry::new();
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0x01]), 0, &mut out);
    assert!(!q.with_rssi());
    // the inquiry refused (R924): asked again a second on while the
    // search lasts, its refusal said only once it is over
    assert_eq!(
        q.on_event(&ev(0x0F, &[0x0C, 1, 0x01, 0x04]), 1, &mut out),
        Do::Wait
    );
    assert_eq!(q.on_tick(1001, &mut out), Do::Wait);
    let again = sent(q.on_tick(1002, &mut out), &out);
    assert_eq!(&again[..3], [1, 0x01, 0x04], "the inquiry asked again");
    assert_eq!(
        q.on_event(&ev(0x0F, &[0x0C, 1, 0x01, 0x04]), 30_000, &mut out),
        Do::Failed(0x0C)
    );
    // no Inquiry Complete: named after 5.12 s and the slack
    let mut q = Inquiry::new();
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    q.on_event(&results(&[(1, 0, 0, -40)]), 10, &mut out);
    assert_eq!(q.on_tick(7120, &mut out), Do::Wait);
    sent(q.on_tick(7121, &mut out), &out);
    // a name never answered: the next after 8 s
    assert_eq!(q.on_tick(7121 + 8000, &mut out), Do::Wait);
    let again = sent(q.on_tick(7122 + 8000, &mut out), &out);
    assert_eq!(&again[..3], [1, 0x01, 0x04], "the next round");
    assert_eq!(q.devices().next().unwrap().named, Named::NoAnswer);
    // that round never ends by the radio either: done, past the search
    assert_eq!(q.on_tick(40_000, &mut out), Do::Done);
}

#[test]
fn a_crowded_room_keeps_the_nearest_and_names_are_cut_whole() {
    let mut out = [0u8; 64];
    let mut q = Inquiry::new();
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    for k in 0..DEVICES as u8 {
        q.on_event(&results(&[(k, 0, 0, -90 + k as i8)]), 1, &mut out);
    }
    assert_eq!(
        q.on_event(&results(&[(200, 0, 0, -95)]), 2, &mut out),
        Do::Wait,
        "farther than all"
    );
    assert_eq!(
        q.on_event(&results(&[(201, 0, 0, -30)]), 3, &mut out),
        Do::Changed
    );
    assert_eq!(q.devices().count(), DEVICES);
    assert_eq!(q.devices().next().unwrap().found.addr[0], 201);
    assert!(
        q.devices().all(|d| d.found.addr[0] != 0),
        "the farthest gone"
    );
    // a name past 32 bytes cut at a character's start; bytes that aren't
    // UTF-8 cut where they begin
    let mut q = Inquiry::new();
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    q.on_event(&results(&[(1, 0, 0, -40), (2, 0, 0, -50)]), 1, &mut out);
    q.on_event(&ev(0x01, &[0]), 5200, &mut out);
    let long = "Ä".repeat(20); // 40 bytes
    q.on_event(&name_ev(0, 1, long.as_bytes()), 5300, &mut out);
    q.on_event(&name_ev(0, 2, b"Car\xFFkit"), 5400, &mut out);
    let names: Vec<_> = q.devices().map(|d| d.name().map(str::to_owned)).collect();
    assert_eq!(names, [Some("Ä".repeat(16)), Some("Car".to_owned())]);
}

mod channels {
    use crate::acl::{self, Reassembly};
    use crate::allow::{Transport, psm, psm_allowed};
    use crate::l2cap::{Error, FIRST_CID, IN_MTU, Link, Note, code, result};

    fn cmd(c: u8, id: u8, d: &[u8]) -> Vec<u8> {
        let mut v = vec![c, id];
        v.extend_from_slice(&(d.len() as u16).to_le_bytes());
        v.extend_from_slice(d);
        v
    }

    fn le(parts: &[u16]) -> Vec<u8> {
        parts.iter().flat_map(|p| p.to_le_bytes()).collect()
    }

    fn signal<const C: usize>(l: &mut Link<C>, p: &[u8]) -> (Vec<u8>, Vec<Note>) {
        let mut out = [0u8; 256];
        let mut notes = Vec::new();
        let n = l.signal(p, &mut out, &mut |n| notes.push(n)).unwrap();
        (out[..n].to_vec(), notes)
    }

    #[test]
    fn the_built_in_radio_runs_only_the_owners_profiles() {
        for p in [
            psm::SDP,
            psm::RFCOMM,
            psm::HID_CONTROL,
            psm::HID_INTERRUPT,
            psm::AVCTP,
            psm::AVDTP,
        ] {
            assert!(psm_allowed(Transport::BuiltIn, p), "{p:#x}");
        }
        // Networking, OBEX's L2CAP PSMs, anything dynamic: refused.
        for p in [psm::BNEP, 0x0005, 0x0007, 0x1001, 0x1003, 0xFFFF, 0] {
            assert!(!psm_allowed(Transport::BuiltIn, p), "{p:#x}");
        }
    }

    #[test]
    fn a_remotes_channel_is_answered_configured_and_opened() {
        let mut l: Link<4> = Link::new(Transport::BuiltIn);
        let (out, notes) = signal(
            &mut l,
            &cmd(code::CONN_REQ, 7, &le(&[psm::HID_CONTROL, 0x0050])),
        );
        assert!(notes.is_empty());
        // Our answer (CID 0x40, success), then our configuration: MTU 672.
        assert_eq!(
            out[..12],
            cmd(code::CONN_RSP, 7, &le(&[FIRST_CID, 0x0050, 0, 0]))[..]
        );
        let our_id = out[13];
        let ours = [&le(&[0x50, 0])[..], &[1, 2], &le(&[IN_MTU])].concat();
        assert_eq!(out[12..], cmd(code::CONF_REQ, our_id, &ours)[..]);
        // The remote's configuration (MTU 185), then its yes to ours.
        let theirs = [&le(&[FIRST_CID, 0])[..], &[1, 2], &le(&[185])].concat();
        let (out, notes) = signal(&mut l, &cmd(code::CONF_REQ, 8, &theirs));
        assert_eq!(out, cmd(code::CONF_RSP, 8, &le(&[0x50, 0, 0])));
        assert!(notes.is_empty());
        let (_, notes) = signal(
            &mut l,
            &cmd(code::CONF_RSP, our_id, &le(&[FIRST_CID, 0, 0])),
        );
        assert_eq!(
            notes,
            [Note::Opened {
                cid: FIRST_CID,
                psm: psm::HID_CONTROL,
                mtu: 185
            }]
        );
        assert_eq!(l.remote(FIRST_CID), Some((0x50, 185)));
        // The remote closes it.
        let (out, notes) = signal(&mut l, &cmd(code::DISC_REQ, 9, &le(&[FIRST_CID, 0x50])));
        assert_eq!(out, cmd(code::DISC_RSP, 9, &le(&[FIRST_CID, 0x50])));
        assert_eq!(notes, [Note::Closed { cid: FIRST_CID }]);
        assert_eq!(l.open().count(), 0);
    }

    /// A headset and a controller at once: each link numbers its channels
    /// from its own first, so a number says its link, and neither takes the
    /// other's for its own.
    #[test]
    fn two_links_channels_are_told_apart_by_their_numbers() {
        let mut pad: Link<4> = Link::numbered(Transport::BuiltIn, FIRST_CID + 0x20);
        let ours = FIRST_CID + 0x20;
        let req = cmd(code::CONN_REQ, 7, &le(&[psm::HID_CONTROL, 0x0050]));
        let (out, _) = signal(&mut pad, &req);
        assert_eq!(
            out[..12],
            cmd(code::CONN_RSP, 7, &le(&[ours, 0x0050, 0, 0]))[..]
        );
        let theirs = [&le(&[ours, 0])[..], &[1, 2], &le(&[185])].concat();
        let _ = signal(&mut pad, &cmd(code::CONF_REQ, 8, &theirs));
        let yes = cmd(code::CONF_RSP, out[13], &le(&[ours, 0, 0]));
        let _ = signal(&mut pad, &yes);
        assert_eq!(pad.remote(ours), Some((0x50, 185)));
        assert_eq!(pad.open().collect::<Vec<_>>(), [(ours, psm::HID_CONTROL)]);
        // the headset's first number is none of its
        assert_eq!(pad.remote(FIRST_CID), None);
        let (out, notes) = signal(&mut pad, &cmd(code::DISC_REQ, 9, &le(&[FIRST_CID, 0x50])));
        assert_eq!(out[0], code::REJECT);
        assert!(notes.is_empty());
        let (_, notes) = signal(&mut pad, &cmd(code::DISC_REQ, 9, &le(&[ours, 0x50])));
        assert_eq!(notes, [Note::Closed { cid: ours }]);
    }

    #[test]
    fn a_protocol_off_the_list_is_refused_before_anything_opens() {
        let mut l: Link<4> = Link::new(Transport::BuiltIn);
        let (out, notes) = signal(&mut l, &cmd(code::CONN_REQ, 3, &le(&[psm::BNEP, 0x0041])));
        assert_eq!(
            out,
            cmd(code::CONN_RSP, 3, &le(&[0, 0x41, result::NO_PSM, 0]))
        );
        assert_eq!(
            notes,
            [Note::Refused {
                psm: psm::BNEP,
                result: result::NO_PSM
            }]
        );
        let mut buf = [0u8; 32];
        assert_eq!(l.connect(psm::BNEP, &mut buf), Err(Error::NotAllowed));
        assert_eq!(l.open().count(), 0);
    }

    #[test]
    fn our_channel_opens_when_the_remote_says_yes_and_goes_when_it_says_no() {
        let mut l: Link<2> = Link::new(Transport::BuiltIn);
        let mut buf = [0u8; 32];
        let (cid, n) = l.connect(psm::SDP, &mut buf).unwrap();
        assert_eq!(
            buf[..n],
            cmd(code::CONN_REQ, buf[1], &le(&[psm::SDP, cid]))[..]
        );
        let (out, _) = signal(
            &mut l,
            &cmd(code::CONN_RSP, buf[1], &le(&[0x77, cid, 0, 0])),
        );
        assert_eq!(out[0], code::CONF_REQ);
        let our = out[1];
        signal(&mut l, &cmd(code::CONF_REQ, 4, &le(&[cid, 0])));
        let (_, notes) = signal(&mut l, &cmd(code::CONF_RSP, our, &le(&[cid, 0, 0])));
        assert_eq!(
            notes,
            [Note::Opened {
                cid,
                psm: psm::SDP,
                mtu: 672
            }]
        );
        // A second refused by the remote: its slot is given back.
        let (c2, _) = l.connect(psm::AVDTP, &mut buf).unwrap();
        let (_, notes) = signal(&mut l, &cmd(code::CONN_RSP, buf[1], &le(&[0, c2, 4, 0])));
        assert_eq!(
            notes,
            [Note::Refused {
                psm: psm::AVDTP,
                result: 4
            }]
        );
        assert!(l.connect(psm::AVDTP, &mut buf).is_ok());
        assert_eq!(l.connect(psm::AVCTP, &mut buf), Err(Error::Full));
        // Ours closed: the remote's answer frees it.
        let n = l.disconnect(cid, &mut buf).unwrap();
        assert_eq!(buf[..n], cmd(code::DISC_REQ, buf[1], &le(&[0x77, cid]))[..]);
        let (_, notes) = signal(&mut l, &cmd(code::DISC_RSP, buf[1], &le(&[0x77, cid])));
        assert_eq!(notes, [Note::Closed { cid }]);
    }

    #[test]
    fn a_full_table_says_no_resources_and_a_tiny_mtu_is_raised() {
        let mut l: Link<1> = Link::new(Transport::BuiltIn);
        signal(&mut l, &cmd(code::CONN_REQ, 1, &le(&[psm::SDP, 0x50])));
        let (out, _) = signal(&mut l, &cmd(code::CONN_REQ, 2, &le(&[psm::SDP, 0x51])));
        assert_eq!(
            out,
            cmd(code::CONN_RSP, 2, &le(&[0, 0x51, result::NO_ROOM, 0]))
        );
        let tiny = [&le(&[FIRST_CID, 0])[..], &[1, 2], &le(&[20])].concat();
        let (out, _) = signal(&mut l, &cmd(code::CONF_REQ, 3, &tiny));
        let raised = [&le(&[0x50, 0, 1])[..], &[1, 2], &le(&[48])].concat();
        assert_eq!(out, cmd(code::CONF_RSP, 3, &raised));
        // An option it must know and doesn't: "unknown option"; a hint is
        // passed over.
        let must = [&le(&[FIRST_CID, 0])[..], &[0x09, 1, 0]].concat();
        let (out, _) = signal(&mut l, &cmd(code::CONF_REQ, 4, &must));
        let unknown = [&le(&[0x50, 0, 3])[..], &[9, 0]].concat();
        assert_eq!(out, cmd(code::CONF_RSP, 4, &unknown));
        let hint = [&le(&[FIRST_CID, 0])[..], &[0x89, 1, 0]].concat();
        let (out, _) = signal(&mut l, &cmd(code::CONF_REQ, 5, &hint));
        assert_eq!(out, cmd(code::CONF_RSP, 5, &le(&[0x50, 0, 0])));
    }

    #[test]
    fn echo_info_and_unknown_commands_are_answered() {
        let mut l: Link<1> = Link::new(Transport::BuiltIn);
        let (out, _) = signal(&mut l, &cmd(code::ECHO_REQ, 6, b"hi"));
        assert_eq!(out, cmd(code::ECHO_RSP, 6, b"hi"));
        let (out, _) = signal(&mut l, &cmd(code::INFO_REQ, 7, &le(&[2])));
        let none = [&le(&[2, 0])[..], &[0; 4]].concat();
        assert_eq!(out, cmd(code::INFO_RSP, 7, &none));
        let (out, _) = signal(&mut l, &cmd(code::INFO_REQ, 8, &le(&[1])));
        assert_eq!(out, cmd(code::INFO_RSP, 8, &le(&[1, 1])));
        let (out, _) = signal(&mut l, &cmd(0x55, 9, &[]));
        assert_eq!(out, cmd(code::REJECT, 9, &le(&[0])));
        // A close for a channel that isn't there: invalid CID.
        let (out, _) = signal(&mut l, &cmd(code::DISC_REQ, 10, &le(&[0x41, 0x50])));
        assert_eq!(out, cmd(code::REJECT, 10, &le(&[2, 0x41, 0x50])));
    }

    #[test]
    fn a_command_longer_than_its_packet_is_rejected_and_reading_stops() {
        let mut l: Link<2> = Link::new(Transport::BuiltIn);
        let mut p = cmd(code::ECHO_REQ, 1, b"ok");
        p.extend_from_slice(&[code::CONN_REQ, 2, 40, 0, 1, 0]);
        let (out, notes) = signal(&mut l, &p);
        assert_eq!(
            out,
            [
                cmd(code::ECHO_RSP, 1, b"ok"),
                cmd(code::REJECT, 2, &le(&[0]))
            ]
            .concat()
        );
        assert!(notes.is_empty());
    }

    #[test]
    fn random_signalling_never_panics_or_opens_a_refused_protocol() {
        let mut seed = 0x9E37_79B9_u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for _ in 0..20_000 {
            let mut l: Link<3> = Link::new(Transport::BuiltIn);
            for _ in 0..4 {
                let n = (rnd() % 24) as usize;
                let mut p: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
                if n > 0 {
                    p[0] = (rnd() % 12) as u8;
                }
                let mut out = [0u8; 64];
                let _ = l.signal(&p, &mut out, &mut |_| {});
                for (_, ps) in l.open() {
                    assert!(psm_allowed(Transport::BuiltIn, ps));
                }
            }
        }
    }

    #[test]
    fn frames_are_put_back_together_and_refused_when_too_long_or_stray() {
        let payload: Vec<u8> = (0..300u16).map(|i| i as u8).collect();
        let mut pk = Vec::new();
        let mut buf = [0u8; 64];
        let n = acl::pieces(payload.len(), 27);
        assert_eq!(n, 12);
        for k in 0..n {
            let m = acl::piece(0x0ABC, 0x0040, &payload, 27, k, &mut buf).unwrap();
            pk.push(buf[..m].to_vec());
        }
        assert!(acl::piece(0x0ABC, 0x40, &payload, 27, n, &mut buf).is_none());
        let mut r: Reassembly<{ 4 + 672 }> = Reassembly::new();
        for (k, p) in pk.iter().enumerate() {
            let a = acl::read(p).unwrap();
            assert_eq!((a.handle, a.first), (0x0ABC, k == 0));
            let got = r.push(&a).unwrap();
            if k + 1 < n {
                assert!(got.is_none());
            } else {
                assert_eq!(got, Some((0x40, &payload[..])));
            }
        }
        // A continuing piece with nothing begun.
        assert_eq!(r.push(&acl::read(&pk[1]).unwrap()), Err(acl::Error::Stray));
        // A frame claiming more than the buffer: refused at its first piece,
        // its continuations dropped quietly.
        let mut small: Reassembly<64> = Reassembly::new();
        assert_eq!(
            small.push(&acl::read(&pk[0]).unwrap()),
            Err(acl::Error::TooLong)
        );
        assert_eq!(small.push(&acl::read(&pk[1]).unwrap()), Ok(None));
        // More bytes than the frame said: refused.
        let mut r2: Reassembly<64> = Reassembly::new();
        let bad = [2, 0x01, 0x20, 6, 0, 1, 0, 0x40, 0, 0xAA, 0xBB];
        assert_eq!(r2.push(&acl::read(&bad).unwrap()), Err(acl::Error::Overrun));
        // A length that disagrees with the packet.
        assert_eq!(
            acl::read(&[2, 1, 0x20, 9, 0, 1]),
            Err(acl::Error::Malformed)
        );
    }
}

mod links {
    use crate::Addr;
    use crate::conn::{Bonds, Links, Note, Pairing, ev, op, reason};
    use std::collections::HashMap;

    #[derive(Default)]
    struct Store(HashMap<Addr, [u8; 16]>);

    impl Bonds for Store {
        fn key(&self, a: &Addr) -> Option<[u8; 16]> {
            self.0.get(a).copied()
        }
        fn keep(&mut self, a: &Addr, k: &[u8; 16]) {
            self.0.insert(*a, *k);
        }
    }

    const KB: Addr = [1, 2, 3, 4, 5, 6];
    const STRANGER: Addr = [9, 9, 9, 9, 9, 9];
    const KEY: [u8; 16] = [0x5A; 16];

    fn event(code: u8, d: &[u8]) -> Vec<u8> {
        let mut v = vec![0x04, code, d.len() as u8];
        v.extend_from_slice(d);
        v
    }

    fn cmd(opcode: u16, d: &[u8]) -> Vec<u8> {
        let mut v = vec![0x01];
        v.extend_from_slice(&opcode.to_le_bytes());
        v.push(d.len() as u8);
        v.extend_from_slice(d);
        v
    }

    fn run<const N: usize>(l: &mut Links<N>, s: &mut Store, p: &[u8]) -> (Vec<u8>, Vec<Note>) {
        let mut out = [0u8; 64];
        let mut notes = Vec::new();
        let n = l.event(p, s, &mut out, &mut |n| notes.push(n)).unwrap();
        (out[..n].to_vec(), notes)
    }

    fn conn_req(a: &Addr, kind: u8) -> Vec<u8> {
        event(
            ev::CONN_REQUEST,
            &[&a[..], &[0x40, 0x25, 0x00], &[kind]].concat(),
        )
    }

    fn complete(status: u8, h: u16, a: &Addr) -> Vec<u8> {
        event(
            ev::CONN_COMPLETE,
            &[&[status][..], &h.to_le_bytes(), a, &[1, 0]].concat(),
        )
    }

    /// A headset that misses pages (the A50, bta2dp-0023: found, then
    /// page timeout 0x04): each failure frees the link's place, so the host
    /// pages again, here three misses and then an answer, with one place.
    #[test]
    fn a_headset_that_misses_pages_is_paged_again_and_pairs() {
        let (mut l, mut s): (Links<1>, Store) = (Links::new(), Store::default());
        let mut pin = [0u8; 16];
        pin[..4].copy_from_slice(b"0000");
        l.pair(Some(Pairing {
            addr: Some(KB),
            pin,
            len: 4,
        }));
        let mut out = [0u8; 64];
        for status in [0x04, 0x08, 0x04] {
            let n = l
                .connect(&KB, 1, Some(0x1234), &mut out)
                .expect("its place free again");
            assert_eq!(out[1..3], op::CREATE_CONNECTION.to_le_bytes());
            assert_eq!(n, 4 + 13);
            let (_, notes) = run(&mut l, &mut s, &complete(status, 0, &KB));
            assert_eq!(notes, [Note::Refused(KB, status)]);
        }
        l.connect(&KB, 1, Some(0x1234), &mut out)
            .expect("a fourth page");
        let (sent, notes) = run(&mut l, &mut s, &complete(0, 0x0C, &KB));
        assert_eq!(notes, [Note::Connected(0x0C, KB)]);
        assert_eq!(sent, cmd(op::AUTHENTICATE, &[0x0C, 0]));
        // and with its place taken, a fifth page is refused, not queued
        assert!(l.connect(&KB, 1, None, &mut out).is_err());
    }

    /// R945, kit 89737dc4: a bonded controller called, its link was made,
    /// and the authentication this host asked went unanswered; the link
    /// sat half-made. It is asked again at the role switch and after
    /// crate::conn::AUTH_WAIT_MS, and let go after AUTH_TRIES asks; once the radio asks
    /// for the key, nothing more is sent.
    #[test]
    fn an_unanswered_authentication_is_asked_again_then_the_link_let_go() {
        let stall = |l: &mut Links<2>, ms| {
            let mut out = [0u8; 64];
            let mut notes = Vec::new();
            let n = l.stalled(ms, &mut out, &mut |n| notes.push(n)).unwrap();
            (out[..n].to_vec(), notes)
        };
        let auth = cmd(op::AUTHENTICATE, &[0x0C, 0]);
        let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
        s.keep(&KB, &KEY);
        let _ = stall(&mut l, 100);
        let _ = run(&mut l, &mut s, &conn_req(&KB, 1));
        let (sent, _) = run(&mut l, &mut s, &complete(0, 0x0C, &KB));
        assert_eq!(sent, auth);
        // nothing again before the wait is over
        assert_eq!(stall(&mut l, 100 + crate::conn::AUTH_WAIT_MS - 1).0, []);
        // the role switch's end: asked at once
        let role = event(ev::ROLE_CHANGE, &[&[0][..], &KB, &[0]].concat());
        assert_eq!(run(&mut l, &mut s, &role).0, auth);
        // then the wait: the third and last ask, then the link let go
        assert_eq!(stall(&mut l, 100 + 2 * crate::conn::AUTH_WAIT_MS).0, auth);
        let (sent, notes) = stall(&mut l, 100 + 3 * crate::conn::AUTH_WAIT_MS);
        assert_eq!(sent, cmd(op::DISCONNECT, &[0x0C, 0, reason::AUTH_FAILED]));
        assert_eq!(notes, [Note::Refused(KB, reason::AUTH_FAILED)]);
        assert_eq!(stall(&mut l, 100 + 9 * crate::conn::AUTH_WAIT_MS).0, []);
        // with the key asked for, the authentication is under way
        let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
        s.keep(&KB, &KEY);
        let _ = run(&mut l, &mut s, &conn_req(&KB, 1));
        let _ = run(&mut l, &mut s, &complete(0, 0x0C, &KB));
        let (sent, _) = run(&mut l, &mut s, &event(ev::KEY_REQUEST, &KB));
        assert_eq!(sent, cmd(op::KEY_REPLY, &[&KB[..], &KEY].concat()));
        assert_eq!(stall(&mut l, 9 * crate::conn::AUTH_WAIT_MS).0, []);
    }

    /// A headset switched on calls in while this host is calling it (the
    /// A50, os-0038): one link, whichever call wins, whatever the order the
    /// two answers come in, and the other place left for a controller.
    #[test]
    fn a_headset_that_calls_while_it_is_called_is_one_link() {
        const PAD: Addr = [7, 7, 7, 7, 7, 7];
        // its call answered first, this host's page failing after; then the
        // other way round
        for its_first in [true, false] {
            let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
            s.keep(&KB, &KEY);
            s.keep(&PAD, &KEY);
            let mut out = [0u8; 64];
            l.connect(&KB, 1, None, &mut out).unwrap();
            let (sent, notes) = run(&mut l, &mut s, &conn_req(&KB, 1));
            assert_eq!(sent[1..3], op::ACCEPT.to_le_bytes());
            assert_eq!(notes, []);
            if !its_first {
                let (_, notes) = run(&mut l, &mut s, &complete(0x04, 0, &KB));
                assert_eq!(notes, [], "its own call is still coming");
            }
            let (_, notes) = run(&mut l, &mut s, &complete(0, 0x0C, &KB));
            assert_eq!(notes, [Note::Connected(0x0C, KB)]);
            if its_first {
                // "connection already exists": no end of the live link
                let (_, notes) = run(&mut l, &mut s, &complete(0x0B, 0, &KB));
                assert_eq!(notes, []);
            }
            // a controller beside it
            let (sent, _) = run(&mut l, &mut s, &conn_req(&PAD, 1));
            assert_eq!(sent[1..3], op::ACCEPT.to_le_bytes(), "a place for it");
            let (_, notes) = run(&mut l, &mut s, &complete(0, 0x0D, &PAD));
            assert_eq!(notes, [Note::Connected(0x0D, PAD)]);
            // and the headset's end is still told
            let gone = event(ev::DISCONN_COMPLETE, &[0, 0x0C, 0, 0x08]);
            assert_eq!(run(&mut l, &mut s, &gone).1, [Note::Gone(0x0C, 0x08)]);
            // both calls failed: told once, its place free
            l.connect(&KB, 1, None, &mut out).unwrap();
            let _ = run(&mut l, &mut s, &conn_req(&KB, 1));
            assert_eq!(run(&mut l, &mut s, &complete(0x04, 0, &KB)).1, []);
            let (_, notes) = run(&mut l, &mut s, &complete(0x08, 0, &KB));
            assert_eq!(notes, [Note::Refused(KB, 0x08)]);
            l.connect(&KB, 1, None, &mut out).expect("its place free");
        }
    }

    /// A plain SCO voice link to a connected headset completes with
    /// Connection Complete too (link type 0): the headset's data link keeps
    /// Kit os-0041: a page the radio turned down by Command Status (no
    /// Connection Complete follows) left the device's place "being paged",
    /// and every later page of it was refused ("the radio refused the
    /// page", five times) until the radio was switched off. The place is
    /// let go, the refusal noted, and the next page goes out.
    #[test]
    fn a_page_turned_down_at_once_lets_the_device_be_paged_again() {
        let (mut l, mut s): (Links<1>, Store) = (Links::new(), Store::default());
        let mut out = [0u8; 64];
        l.connect(&KB, 1, None, &mut out).expect("a page");
        assert!(l.connect(&KB, 1, None, &mut out).is_err(), "paged twice");
        let status = event(
            ev::COMMAND_STATUS,
            &[&[0x0C, 1][..], &op::CREATE_CONNECTION.to_le_bytes()].concat(),
        );
        let (_, notes) = run(&mut l, &mut s, &status);
        assert_eq!(notes, [Note::Refused(KB, 0x0C)]);
        l.connect(&KB, 1, None, &mut out)
            .expect("paged again after the refusal");
        // a successful Command Status is the page under way: kept
        let ok = event(
            ev::COMMAND_STATUS,
            &[&[0, 1][..], &op::CREATE_CONNECTION.to_le_bytes()].concat(),
        );
        let (_, notes) = run(&mut l, &mut s, &ok);
        assert!(notes.is_empty());
        assert!(l.connect(&KB, 1, None, &mut out).is_err(), "still paged");
    }

    /// A cancel of a page that ended without a Connection Complete (the
    /// radio answers "unknown connection") frees the place too; a cancel
    /// that worked leaves it to the Connection Complete that follows.
    #[test]
    fn a_cancel_of_a_page_already_over_frees_its_place() {
        let (mut l, mut s): (Links<1>, Store) = (Links::new(), Store::default());
        let mut out = [0u8; 64];
        l.connect(&KB, 1, None, &mut out).expect("a page");
        let done = |status: u8| {
            event(
                ev::COMMAND_COMPLETE,
                &[
                    &[1][..],
                    &op::CREATE_CONNECTION_CANCEL.to_le_bytes(),
                    &[status],
                    &KB,
                ]
                .concat(),
            )
        };
        let (_, notes) = run(&mut l, &mut s, &done(0));
        assert!(
            notes.is_empty(),
            "a cancel that worked waits for its completion"
        );
        let (_, notes) = run(&mut l, &mut s, &done(0x02));
        assert_eq!(notes, [Note::Refused(KB, 0x02)]);
        l.connect(&KB, 1, None, &mut out).expect("paged again");
    }

    /// its handle and state, nothing is authenticated, and the voice link's
    /// end is no device gone.
    #[test]
    fn a_voice_links_completion_never_replaces_the_data_link() {
        let (mut l, mut s): (Links<1>, Store) = (Links::new(), Store::default());
        let mut pin = [0u8; 16];
        pin[..4].copy_from_slice(b"0000");
        l.pair(Some(Pairing {
            addr: Some(KB),
            pin,
            len: 4,
        }));
        let mut out = [0u8; 64];
        l.connect(&KB, 1, None, &mut out).expect("a page");
        let (_, notes) = run(&mut l, &mut s, &complete(0, 0x0C, &KB));
        assert_eq!(notes, [Note::Connected(0x0C, KB)]);
        for (status, kind) in [(0, 0u8), (0, 2), (0x0D, 0)] {
            let sco = event(
                ev::CONN_COMPLETE,
                &[&[status][..], &0x20u16.to_le_bytes(), &KB, &[kind, 0]].concat(),
            );
            let (sent, notes) = run(&mut l, &mut s, &sco);
            assert!(
                sent.is_empty() && notes.is_empty(),
                "type {kind} status {status:#x}"
            );
        }
        let (_, notes) = run(
            &mut l,
            &mut s,
            &event(ev::DISCONN_COMPLETE, &[0, 0x20, 0, 0x16]),
        );
        assert!(notes.is_empty(), "the voice link's end is no device gone");
        // the data link still authenticating at its own handle: its
        // authentication goes on to encryption
        let (sent, _) = run(&mut l, &mut s, &event(ev::AUTH_COMPLETE, &[0, 0x0C, 0]));
        assert_eq!(sent, cmd(op::ENCRYPT, &[0x0C, 0, 1]));
        // a voice link asked for before the link is secure: turned away
        let (sent, notes) = run(&mut l, &mut s, &conn_req(&KB, 0));
        assert_eq!(
            sent,
            cmd(op::REJECT, &[&KB[..], &[reason::UNKNOWN]].concat())
        );
        assert!(notes.is_empty());
        let (_, notes) = run(
            &mut l,
            &mut s,
            &event(ev::ENCRYPTION_CHANGE, &[0, 0x0C, 0, 1]),
        );
        assert_eq!(notes, [Note::Secure(0x0C, KB)]);
        // once secure, the headset's own voice link (its button), SCO or
        // eSCO, is accepted with ours settings; a stranger's turned away;
        // neither is a note
        for kind in [0, 2] {
            let (sent, notes) = run(&mut l, &mut s, &conn_req(&KB, kind));
            assert_eq!(sent, cmd(crate::sco::op::ACCEPT, &crate::sco::accept(&KB)));
            assert!(notes.is_empty());
            let (sent, notes) = run(&mut l, &mut s, &conn_req(&STRANGER, kind));
            assert_eq!(
                sent,
                cmd(op::REJECT, &[&STRANGER[..], &[reason::UNKNOWN]].concat())
            );
            assert!(notes.is_empty());
        }
    }

    #[test]
    fn a_stranger_is_turned_away_and_never_asked_for_a_pin() {
        let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
        let (out, notes) = run(&mut l, &mut s, &conn_req(&STRANGER, 1));
        assert_eq!(
            out,
            cmd(op::REJECT, &[&STRANGER[..], &[reason::UNKNOWN]].concat())
        );
        assert_eq!(notes, [Note::Refused(STRANGER, reason::UNKNOWN)]);
        let (out, _) = run(&mut l, &mut s, &event(ev::PIN_REQUEST, &STRANGER));
        assert_eq!(out, cmd(op::PIN_NONE, &STRANGER));
    }

    #[test]
    fn pairing_a_keyboard_runs_to_a_bond_and_an_encrypted_link() {
        let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
        let mut pin = [0u8; 16];
        pin.copy_from_slice(b"4815162342108867");
        l.pair(Some(Pairing {
            addr: None,
            pin,
            len: 16,
        }));
        let (out, _) = run(&mut l, &mut s, &conn_req(&KB, 1));
        assert_eq!(out, cmd(op::ACCEPT, &[&KB[..], &[0]].concat()));
        let (out, notes) = run(&mut l, &mut s, &complete(0, 0x0B, &KB));
        assert_eq!(notes, [Note::Connected(0x0B, KB)]);
        assert_eq!(out, cmd(op::AUTHENTICATE, &[0x0B, 0]));
        assert!(!l.secure(0x0B));
        let (out, _) = run(&mut l, &mut s, &event(ev::KEY_REQUEST, &KB));
        assert_eq!(out, cmd(op::KEY_NONE, &KB));
        let (out, _) = run(&mut l, &mut s, &event(ev::PIN_REQUEST, &KB));
        assert_eq!(out, cmd(op::PIN_REPLY, &[&KB[..], &[16], &pin].concat()));
        let (_, notes) = run(
            &mut l,
            &mut s,
            &event(ev::KEY_NOTIFY, &[&KB[..], &KEY, &[0]].concat()),
        );
        assert_eq!(notes, [Note::Bonded(KB)]);
        assert_eq!(s.key(&KB), Some(KEY));
        let (out, _) = run(&mut l, &mut s, &event(ev::AUTH_COMPLETE, &[0, 0x0B, 0]));
        assert_eq!(out, cmd(op::ENCRYPT, &[0x0B, 0, 1]));
        let (_, notes) = run(
            &mut l,
            &mut s,
            &event(ev::ENCRYPTION_CHANGE, &[0, 0x0B, 0, 1]),
        );
        assert_eq!(notes, [Note::Secure(0x0B, KB)]);
        assert!(l.secure(0x0B));
        // Pairing closed by the bond: a second device is a stranger again.
        let (out, _) = run(&mut l, &mut s, &conn_req(&STRANGER, 1));
        assert_eq!(out[..3], cmd(op::REJECT, &[])[..3]);
        // Gone.
        let (_, notes) = run(
            &mut l,
            &mut s,
            &event(ev::DISCONN_COMPLETE, &[0, 0x0B, 0, 0x13]),
        );
        assert_eq!(notes, [Note::Gone(0x0B, 0x13)]);
        assert!(!l.secure(0x0B));
    }

    #[test]
    fn a_bonded_device_comes_back_with_its_key_and_no_pin() {
        let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
        s.keep(&KB, &KEY);
        let (out, _) = run(&mut l, &mut s, &conn_req(&KB, 1));
        assert_eq!(out[1..3], op::ACCEPT.to_le_bytes());
        run(&mut l, &mut s, &complete(0, 0x0C, &KB));
        let (out, _) = run(&mut l, &mut s, &event(ev::KEY_REQUEST, &KB));
        assert_eq!(out, cmd(op::KEY_REPLY, &[&KB[..], &KEY].concat()));
        let (out, _) = run(&mut l, &mut s, &event(ev::PIN_REQUEST, &KB));
        assert_eq!(out, cmd(op::PIN_NONE, &KB), "no PIN outside pairing");
    }

    /// R1018 (today-0239): the A50, paired since under another program,
    /// refused the OS's kept key at every call; told apart from a wrong
    /// PIN, so the service can pair it again. A pairing's own failure
    /// stays a refusal.
    #[test]
    fn a_kept_key_refused_is_told_apart_from_a_failed_pairing() {
        for status in [0x05, 0x06] {
            let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
            s.keep(&KB, &KEY);
            run(&mut l, &mut s, &conn_req(&KB, 1));
            run(&mut l, &mut s, &complete(0, 0x0E, &KB));
            let (out, notes) = run(
                &mut l,
                &mut s,
                &event(ev::AUTH_COMPLETE, &[status, 0x0E, 0]),
            );
            assert_eq!(out, cmd(op::DISCONNECT, &[0x0E, 0, reason::AUTH_FAILED]));
            assert_eq!(notes, [Note::Refused(KB, reason::KEY_REFUSED)]);
            assert_eq!(s.key(&KB), Some(KEY), "the old key stays until a new one");
        }
        let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
        s.keep(&KB, &KEY);
        l.pair(Some(Pairing {
            addr: Some(KB),
            pin: [b'0'; 16],
            len: 4,
        }));
        run(&mut l, &mut s, &conn_req(&KB, 1));
        run(&mut l, &mut s, &complete(0, 0x0E, &KB));
        let (_, notes) = run(&mut l, &mut s, &event(ev::AUTH_COMPLETE, &[0x05, 0x0E, 0]));
        assert_eq!(notes, [Note::Refused(KB, reason::AUTH_FAILED)]);
    }

    #[test]
    fn a_unit_key_a_failed_check_and_encryption_turned_off_each_close_the_link() {
        let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
        l.pair(Some(Pairing {
            addr: Some(KB),
            pin: [b'1'; 16],
            len: 4,
        }));
        run(&mut l, &mut s, &conn_req(&KB, 1));
        run(&mut l, &mut s, &complete(0, 0x0D, &KB));
        let (out, notes) = run(
            &mut l,
            &mut s,
            &event(ev::KEY_NOTIFY, &[&KB[..], &KEY, &[1]].concat()),
        );
        assert_eq!(out, cmd(op::DISCONNECT, &[0x0D, 0, reason::AUTH_FAILED]));
        assert_eq!(notes, [Note::Refused(KB, reason::AUTH_FAILED)]);
        assert_eq!(s.key(&KB), None, "a unit key is never a bond");
        let (out, _) = run(&mut l, &mut s, &event(ev::AUTH_COMPLETE, &[0x05, 0x0D, 0]));
        assert_eq!(out, cmd(op::DISCONNECT, &[0x0D, 0, reason::AUTH_FAILED]));
        // A bonded device whose link later drops its encryption.
        let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
        s.keep(&KB, &KEY);
        run(&mut l, &mut s, &conn_req(&KB, 1));
        run(&mut l, &mut s, &complete(0, 0x0E, &KB));
        run(&mut l, &mut s, &event(ev::AUTH_COMPLETE, &[0, 0x0E, 0]));
        run(
            &mut l,
            &mut s,
            &event(ev::ENCRYPTION_CHANGE, &[0, 0x0E, 0, 1]),
        );
        assert!(l.secure(0x0E));
        let (out, _) = run(
            &mut l,
            &mut s,
            &event(ev::ENCRYPTION_CHANGE, &[0, 0x0E, 0, 0]),
        );
        assert_eq!(out, cmd(op::DISCONNECT, &[0x0E, 0, reason::AUTH_FAILED]));
        assert!(!l.secure(0x0E));
    }

    #[test]
    fn encryption_before_authentication_is_not_taken_as_secure() {
        let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
        s.keep(&KB, &KEY);
        run(&mut l, &mut s, &conn_req(&KB, 1));
        run(&mut l, &mut s, &complete(0, 0x0F, &KB));
        run(
            &mut l,
            &mut s,
            &event(ev::ENCRYPTION_CHANGE, &[0, 0x0F, 0, 1]),
        );
        assert!(!l.secure(0x0F));
    }

    #[test]
    fn a_voice_link_without_a_secure_link_or_a_full_table_is_refused() {
        let (mut l, mut s): (Links<1>, Store) = (Links::new(), Store::default());
        s.keep(&KB, &KEY);
        // a voice link needs a secure data link first: even a bonded
        // device's is turned away without one (and no note says it refused)
        let (out, notes) = run(&mut l, &mut s, &conn_req(&KB, 0));
        assert_eq!(
            out,
            cmd(op::REJECT, &[&KB[..], &[reason::UNKNOWN]].concat())
        );
        assert!(notes.is_empty());
        run(&mut l, &mut s, &conn_req(&KB, 1));
        let other: Addr = [7; 6];
        s.keep(&other, &KEY);
        let (out, _) = run(&mut l, &mut s, &conn_req(&other, 1));
        assert_eq!(
            out,
            cmd(op::REJECT, &[&other[..], &[reason::NO_ROOM]].concat())
        );
    }

    #[test]
    fn paging_a_device_asks_for_the_packet_types_and_its_clock() {
        let mut l: Links<1> = Links::new();
        let mut out = [0u8; 32];
        let n = l.connect(&KB, 1, Some(0x1234), &mut out).unwrap();
        assert_eq!(
            out[..n],
            cmd(
                op::CREATE_CONNECTION,
                &[&KB[..], &[0x18, 0xCC, 1, 0, 0x34, 0x92, 1]].concat()
            )[..]
        );
        assert!(l.connect(&KB, 1, None, &mut out).is_err());
    }

    #[test]
    fn random_events_never_panic_or_make_a_link_secure_without_both_steps() {
        let mut seed = 0x1234_5678_u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let codes = [3u8, 4, 5, 6, 8, 0x16, 0x17, 0x18, 0x0E];
        for _ in 0..20_000 {
            let (mut l, mut s): (Links<2>, Store) = (Links::new(), Store::default());
            for _ in 0..6 {
                let n = (rnd() % 26) as usize;
                let mut p = vec![0x04, codes[(rnd() % 9) as usize], n as u8];
                p.extend((0..n).map(|_| rnd() as u8));
                let mut out = [0u8; 64];
                let _ = l.event(&p, &mut s, &mut out, &mut |_| {});
            }
            // No pairing was ever opened and no key stored: nothing can
            // have become secure or bonded.
            assert!(s.0.is_empty());
            assert!((0..0x1000).all(|h| !l.secure(h)));
        }
    }
}

mod service_lookup {
    use crate::sdp::{self, Element, Error, attr, pdu, uuid};

    /// A data element: header byte and contents (a one-byte length).
    fn de(h: u8, v: &[u8]) -> Vec<u8> {
        let mut o = vec![h];
        if h & 7 == 5 {
            o.push(v.len() as u8);
        }
        o.extend_from_slice(v);
        o
    }

    fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
        de(0x35, &parts.concat())
    }

    fn u16e(v: u16) -> Vec<u8> {
        de(0x09, &v.to_be_bytes())
    }

    fn uuid16(v: u16) -> Vec<u8> {
        de(0x19, &v.to_be_bytes())
    }

    /// A keyboard's HID record as one is laid out: its class, its
    /// protocols (L2CAP PSM 0x11, HIDP), its report descriptor.
    fn keyboard() -> Vec<u8> {
        let report: &[u8] = &[0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0xC0];
        seq(&[
            u16e(0x0001),
            seq(&[uuid16(uuid::HID)]),
            u16e(attr::PROTOCOLS),
            seq(&[seq(&[uuid16(0x0100), u16e(0x0011)]), seq(&[uuid16(0x0011)])]),
            u16e(attr::HID_DESCRIPTORS),
            seq(&[seq(&[de(0x08, &[0x22]), de(0x25, report)])]),
        ])
    }

    #[test]
    fn the_request_is_one_search_for_every_attribute() {
        let mut out = [0u8; 40];
        let n = sdp::request(0x0102, uuid::HID, 0x0200, &[], &mut out).unwrap();
        assert_eq!(
            out[..n],
            [
                0x06, 0x01, 0x02, 0, 15, 0x35, 3, 0x19, 0x11, 0x24, 0x02, 0x00, 0x35, 5, 0x0A, 0,
                0, 0xFF, 0xFF, 0
            ]
        );
        let n = sdp::request(7, uuid::AUDIO_SINK, 64, &[1, 2, 3], &mut out).unwrap();
        assert_eq!(out[19..n], [3, 1, 2, 3]);
        assert_eq!(
            sdp::request(7, 1, 1, &[0; 17], &mut out),
            Err(Error::Malformed)
        );
    }

    #[test]
    fn a_keyboards_record_gives_its_psm_and_report_descriptor() {
        let lists = seq(&[keyboard()]);
        let mut rsp = vec![pdu::SEARCH_ATTR_RSP, 0, 9];
        let body = [&(lists.len() as u16).to_be_bytes()[..], &lists, &[0]].concat();
        rsp.extend_from_slice(&(body.len() as u16).to_be_bytes());
        rsp.extend_from_slice(&body);
        let (got, cont) = sdp::response(&rsp, 9).unwrap();
        assert!(cont.is_empty());
        let recs: Vec<_> = sdp::records(got).collect();
        assert_eq!(recs.len(), 1);
        assert_eq!(sdp::psm(recs[0]), Some(0x0011));
        assert_eq!(
            sdp::hid_report_descriptor(recs[0]),
            Some(&[0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0xC0][..])
        );
        assert_eq!(
            sdp::response(&rsp, 10),
            Err(Error::Malformed),
            "another transaction"
        );
    }

    #[test]
    fn an_error_a_long_continuation_and_short_bytes_are_refused() {
        assert_eq!(
            sdp::response(&[pdu::ERROR, 0, 1, 0, 2, 0, 3], 1),
            Err(Error::Refused(3))
        );
        let mut long = vec![pdu::SEARCH_ATTR_RSP, 0, 1, 0, 20, 0, 0, 17];
        long.extend_from_slice(&[0; 17]);
        assert_eq!(sdp::response(&long, 1), Err(Error::Malformed));
        // A count past the bytes.
        assert_eq!(
            sdp::response(&[7, 0, 1, 0, 3, 0, 9, 0], 1),
            Err(Error::Malformed)
        );
        // An element whose size runs past its bytes; a reserved type.
        assert_eq!(sdp::element(&[0x35, 9, 1]), Err(Error::Malformed));
        assert_eq!(sdp::element(&[0x0A, 0, 0]), Err(Error::Malformed));
        assert_eq!(sdp::element(&[0xF8, 0]), Err(Error::Malformed));
        assert_eq!(
            sdp::element(&[0x37, 0xFF, 0xFF, 0xFF, 0xFF]),
            Err(Error::Malformed)
        );
    }

    #[test]
    fn elements_read_by_their_kinds() {
        assert_eq!(sdp::element(&[0]), Ok((Element::Nil, &[][..])));
        assert_eq!(sdp::element(&[0x10, 0xFE]).unwrap().0, Element::Int(-2));
        assert_eq!(
            sdp::element(&[0x0A, 0, 1, 0, 2]).unwrap().0,
            Element::Uint(0x10002)
        );
        assert_eq!(sdp::element(&[0x28, 1]).unwrap().0, Element::Bool(true));
        assert_eq!(
            sdp::element(&[0x1A, 0, 0, 0x11, 0x24]).unwrap().0,
            Element::Uuid(0x1124)
        );
        assert_eq!(
            sdp::element(&[0x25, 2, b'h', b'i']).unwrap().0,
            Element::Text(b"hi")
        );
        let text16 = [&[0x26, 0, 3][..], b"abc"].concat();
        assert_eq!(sdp::element(&text16).unwrap().0, Element::Text(b"abc"));
    }

    #[test]
    fn random_answers_never_panic() {
        let mut seed = 0xDEAD_BEEF_u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for _ in 0..50_000 {
            let n = (rnd() % 48) as usize;
            let mut b: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
            if n > 1 && rnd() % 2 == 0 {
                b[0] = 0x35;
            }
            for r in sdp::records(&b) {
                let _ = sdp::psm(r);
                let _ = sdp::hid_report_descriptor(r);
            }
            let _ = sdp::response(&b, 1);
            let _ = sdp::items(&b).count();
        }
    }
}

mod hid_channels {
    use crate::hidp::{self, Msg};

    #[test]
    fn input_reports_and_the_few_control_messages_are_read_and_nothing_else() {
        let r = [0xA1, 0, 0, 4, 0, 0, 0, 0, 0];
        assert_eq!(hidp::interrupt(&r), Msg::Report(&r[1..]));
        // Output and feature reports, an empty report, an oversized one.
        assert_eq!(hidp::interrupt(&[0xA2, 1]), Msg::Other);
        assert_eq!(hidp::interrupt(&[0xA3, 1]), Msg::Other);
        assert_eq!(hidp::interrupt(&[0xA1]), Msg::Other);
        assert_eq!(hidp::interrupt(&[0xA1; hidp::MAX_REPORT + 2]), Msg::Other);
        // the PS4 controller's full report (78 bytes) is taken
        assert!(matches!(hidp::interrupt(&[0xA1; 79]), Msg::Report(_)));
        assert_eq!(hidp::control(&[0x00]), Msg::Handshake(0));
        assert_eq!(hidp::control(&[0x03]), Msg::Handshake(3));
        assert_eq!(hidp::control(&[0x15]), Msg::Unplug);
        assert_eq!(hidp::control(&[0x14]), Msg::Other);
        assert_eq!(hidp::control(&[0x00, 0]), Msg::Other);
        assert_eq!(hidp::control(&[]), Msg::Other);
        assert_eq!(
            (hidp::set_protocol(true), hidp::set_protocol(false)),
            (0x70, 0x71)
        );
    }
}

mod rfcomm_sessions {
    use crate::rfcomm::{CREDITS, Error, Got, MAX_INFO, Mux, ctl, fcs, mux, read};
    use std::collections::VecDeque;
    use std::format;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    type Wire = VecDeque<Vec<u8>>;

    fn deliver(m: &mut Mux, f: &[u8], back: &mut Wire, got: &mut Vec<String>) {
        let mut out = Vec::new();
        let g = m.input(f, &mut |x: &[u8]| out.push(x.to_vec()));
        if g != Got::Nothing {
            got.push(format!("{g:?}"));
        }
        back.extend(out);
    }

    /// Delivers every frame each way until both are quiet; what each side
    /// got, in order.
    fn settle(
        a: &mut Mux,
        b: &mut Mux,
        to_b: &mut Wire,
        to_a: &mut Wire,
    ) -> (Vec<String>, Vec<String>) {
        let (mut ga, mut gb) = (Vec::new(), Vec::new());
        for _ in 0..100 {
            if let Some(f) = to_b.pop_front() {
                deliver(b, &f, to_a, &mut gb);
            } else if let Some(f) = to_a.pop_front() {
                deliver(a, &f, to_b, &mut ga);
            } else {
                return (ga, gb);
            }
        }
        panic!("never settled");
    }

    fn sink(w: &mut Wire) -> impl FnMut(&[u8]) + use<'_> {
        move |x: &[u8]| w.push_back(x.to_vec())
    }

    /// The initiator `a` opens the session and `channel` on `b`.
    fn opened(a: &mut Mux, b: &mut Mux, channel: u8) -> (Wire, Wire) {
        let (mut to_b, mut to_a) = (Wire::new(), Wire::new());
        a.start(&mut sink(&mut to_b));
        settle(a, b, &mut to_b, &mut to_a);
        a.connect(channel, &mut sink(&mut to_b)).unwrap();
        let (ga, gb) = settle(a, b, &mut to_b, &mut to_a);
        assert_eq!((ga.len(), gb.len()), (1, 1), "{ga:?} {gb:?}");
        (to_b, to_a)
    }

    #[test]
    fn the_fcs_matches_ts_07_10s_frames() {
        // SABM on DLCI 0 from the initiator, and the responder's UA
        assert_eq!(fcs(&[0x03, 0x3F, 0x01]), 0x1C);
        assert_eq!(fcs(&[0x03, 0x73, 0x01]), 0xD7);
        let f = read(&[0x03, 0x3F, 0x01, 0x1C], true).unwrap();
        assert_eq!((f.dlci, f.kind, f.pf, f.cr), (0, ctl::SABM, true, true));
        assert_eq!(read(&[0x03, 0x3F, 0x01, 0x1D], true), Err(Error::Fcs));
    }

    #[test]
    fn this_side_opens_a_headsets_channel_and_data_flows_both_ways() {
        // The X51v (initiator) connects to the headset's HFP channel 3.
        let mut x = Mux::new(true, &[]);
        let mut h = Mux::new(false, &[3]);
        let (mut to_h, mut to_x) = (Wire::new(), Wire::new());
        x.start(&mut sink(&mut to_h));
        let (gx, gh) = settle(&mut x, &mut h, &mut to_h, &mut to_x);
        assert_eq!(
            (gx, gh),
            (vec![String::from("MuxOpen")], vec![String::from("MuxOpen")])
        );
        x.connect(3, &mut sink(&mut to_h)).unwrap();
        // PN asks for credit flow on the headset's DLCI 6 (D = 0: a server
        // on the responder)
        let pn = read(&to_h[0], true).unwrap();
        assert_eq!(&pn.info[..4], &[mux::PN | 3, 8 << 1 | 1, 6, 0xF0]);
        let (gx, gh) = settle(&mut x, &mut h, &mut to_h, &mut to_x);
        assert_eq!(gx, ["Open(3)"]);
        assert_eq!(gh, ["Open(3)"]);
        x.write(3, b"AT+BRSF=0\r", &mut sink(&mut to_h)).unwrap();
        let (_, gh) = settle(&mut x, &mut h, &mut to_h, &mut to_x);
        assert_eq!(gh, [format!("{:?}", Got::Data(3, b"AT+BRSF=0\r"))]);
        h.write(3, b"\r\nOK\r\n", &mut sink(&mut to_x)).unwrap();
        let (gx, _) = settle(&mut x, &mut h, &mut to_h, &mut to_x);
        assert_eq!(gx, [format!("{:?}", Got::Data(3, b"\r\nOK\r\n"))]);
        x.close(3, &mut sink(&mut to_h));
        let (gx, gh) = settle(&mut x, &mut h, &mut to_h, &mut to_x);
        assert_eq!(
            (gx, gh),
            (
                vec![String::from("Closed(3)")],
                vec![String::from("Closed(3)")]
            )
        );
        assert_eq!(x.write(3, b"x", &mut sink(&mut to_h)), Err(Error::NotOpen));
    }

    #[test]
    fn a_headset_opens_this_sides_registered_channel_and_no_other() {
        // The headset (initiator) connects to the X51v's audio gateway on
        // channel 2; it also tries 5, which nothing here registered.
        let mut hs = Mux::new(true, &[]);
        let mut x = Mux::new(false, &[2]);
        let (mut to_x, mut to_hs) = opened(&mut hs, &mut x, 2);
        hs.connect(5, &mut sink(&mut to_x)).unwrap();
        let (gh, gx) = settle(&mut hs, &mut x, &mut to_x, &mut to_hs);
        assert_eq!(
            (gh, gx),
            (
                vec![String::from("Refused(5)")],
                vec![String::from("Refused(5)")]
            )
        );
    }

    #[test]
    fn a_sabm_without_pn_or_on_the_wrong_side_is_refused() {
        let mut x = Mux::new(false, &[2]);
        let mut out = Wire::new();
        x.input(&[0x03, 0x3F, 0x01, 0x1C], &mut sink(&mut out));
        out.clear();
        // SABM on DLCI 4 (channel 2, D = 0: ours) with no PN first
        let mut f = vec![4 << 2 | 3, ctl::SABM | ctl::PF, 1];
        f.push(fcs(&f));
        assert_eq!(x.input(&f, &mut sink(&mut out)), Got::Refused(2));
        assert_eq!(read(&out[0], true).unwrap().kind, ctl::DM);
        // DLCI 5 (D = 1: a channel on the initiator, not ours)
        let mut f = vec![5 << 2 | 3, ctl::SABM | ctl::PF, 1];
        f.push(fcs(&f));
        assert_eq!(x.input(&f, &mut sink(&mut out)), Got::Refused(2));
    }

    #[test]
    fn credits_run_out_and_are_given_back_as_the_peer_reads() {
        let mut x = Mux::new(true, &[]);
        let mut h = Mux::new(false, &[3]);
        let (mut to_h, mut to_x) = opened(&mut x, &mut h, 3);
        // The headset gave CREDITS: that many go, then Busy until it reads.
        for _ in 0..CREDITS {
            x.write(3, b"AT", &mut sink(&mut to_h)).unwrap();
        }
        assert_eq!(x.write(3, b"AT", &mut sink(&mut to_h)), Err(Error::Busy));
        let (_, gh) = settle(&mut x, &mut h, &mut to_h, &mut to_x);
        assert_eq!(gh.len(), usize::from(CREDITS));
        // The headset tops credit up once half is used: after seven
        // frames this side holds what it gave back (four), and no more.
        let mut sent = 0;
        while x.write(3, b"AT", &mut sink(&mut to_h)).is_ok() {
            sent += 1;
        }
        assert_eq!(sent, CREDITS - CREDITS / 2);
        let (_, gh) = settle(&mut x, &mut h, &mut to_h, &mut to_x);
        assert_eq!(gh.len(), usize::from(sent));
    }

    #[test]
    fn a_session_with_no_credit_given_cuts_off_the_first_frame() {
        // The X51v as responder; the peer's PN asks for credit flow and
        // then sends data before the channel is open.
        let mut x = Mux::new(false, &[2]);
        let mut out = Wire::new();
        x.input(&[0x03, 0x3F, 0x01, 0x1C], &mut sink(&mut out));
        let info = [mux::PN | 3, 8 << 1 | 1, 4, 0xF0, 0, 0, 127, 0, 0, 7];
        let mut f = vec![0x03, ctl::UIH, (info.len() as u8) << 1 | 1];
        f.extend_from_slice(&info);
        f.push(fcs(&f[..2]));
        assert_eq!(x.input(&f, &mut sink(&mut out)), Got::Nothing);
        let mut d = vec![4 << 2 | 3, ctl::UIH, 1 << 1 | 1, b'x'];
        d.push(fcs(&d[..2]));
        assert_eq!(x.input(&d, &mut sink(&mut out)), Got::Broken);
    }

    #[test]
    fn a_pn_refusing_credit_flow_is_refused() {
        let mut x = Mux::new(false, &[2]);
        let mut out = Wire::new();
        x.input(&[0x03, 0x3F, 0x01, 0x1C], &mut sink(&mut out));
        out.clear();
        let info = [mux::PN | 3, 8 << 1 | 1, 4, 0x00, 0, 0, 127, 0, 0, 7];
        let mut f = vec![0x03, ctl::UIH, (info.len() as u8) << 1 | 1];
        f.extend_from_slice(&info);
        f.push(fcs(&f[..2]));
        assert_eq!(x.input(&f, &mut sink(&mut out)), Got::Refused(2));
    }

    #[test]
    fn an_unknown_command_is_answered_nsc_and_test_is_echoed() {
        let mut x = Mux::new(false, &[]);
        let mut out = Wire::new();
        x.input(&[0x03, 0x3F, 0x01, 0x1C], &mut sink(&mut out));
        out.clear();
        for (info, want) in [
            (vec![0xFC | 3, 1], vec![mux::NSC | 1, 1 << 1 | 1, 0xFF]),
            (
                vec![mux::TEST | 3, 3 << 1 | 1, 1, 2, 3],
                vec![mux::TEST | 1, 3 << 1 | 1, 1, 2, 3],
            ),
        ] {
            let mut f = vec![0x03, ctl::UIH, (info.len() as u8) << 1 | 1];
            f.extend_from_slice(&info);
            f.push(fcs(&f[..2]));
            assert_eq!(x.input(&f, &mut sink(&mut out)), Got::Nothing);
            let r = out.pop_front().unwrap();
            assert_eq!(read(&r, true).unwrap().info, &want[..]);
        }
    }

    #[test]
    fn frames_too_long_short_or_mislengthed_are_refused() {
        assert_eq!(read(&[0x03, 0x3F], true), Err(Error::Malformed));
        // a length saying 2 on a frame with 1
        assert_eq!(
            read(&[0x03, 0xEF, 0x05, 0x41, 0x00], true),
            Err(Error::Malformed)
        );
        // a two-byte length past what this side takes
        let n = MAX_INFO + 1;
        let mut f = vec![0x03, 0xEF, ((n as u8) << 1) & 0xFE, (n >> 7) as u8];
        f.resize(4 + n + 1, 0);
        assert_eq!(read(&f, true), Err(Error::TooLong));
    }

    #[test]
    fn random_frames_never_panic() {
        let mut s = 0x2545_F491_u32;
        let mut rnd = move || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s
        };
        let mut x = Mux::new(false, &[1, 2]);
        let mut out = Wire::new();
        x.input(&[0x03, 0x3F, 0x01, 0x1C], &mut sink(&mut out));
        for _ in 0..50_000 {
            let n = (rnd() % 24) as usize + 1;
            let mut f: Vec<u8> = (0..n).map(|_| rnd() as u8).collect();
            if rnd() % 2 == 0 && n > 4 {
                // a frame whose length and FCS pass, to reach the logic
                f[0] |= 1;
                let uih = f[1] & !ctl::PF == ctl::UIH;
                let credit = usize::from(uih && f[1] & ctl::PF != 0);
                f[2] = ((n - 4 - credit) as u8) << 1 | 1;
                let k = if uih { 2 } else { 3 };
                let last = n - 1;
                f[last] = fcs(&f[..k]);
            }
            x.input(&f, &mut sink(&mut out));
            out.clear();
        }
    }
}

mod headset_control {
    use crate::hfp::{AG_FEATURES, Ag, LINE, Note};
    use std::string::String;
    use std::vec::Vec;

    /// Feeds `input` (in pieces of `step` bytes); the answers as text and
    /// the notes.
    fn talk(ag: &mut Ag, input: &[u8], step: usize) -> (String, Vec<Note>) {
        let mut out = Vec::new();
        let mut notes = Vec::new();
        for part in input.chunks(step) {
            ag.input(part, &mut |b: &[u8]| out.extend_from_slice(b), &mut |n| {
                notes.push(n)
            });
        }
        (String::from_utf8(out).unwrap(), notes)
    }

    #[test]
    fn a_hfp_1_5_headset_gets_its_service_level_connection() {
        let mut ag = Ag::new();
        let (out, notes) = talk(
            &mut ag,
            b"AT+BRSF=127\rAT+CIND=?\rAT+CIND?\rAT+CMER=3,0,0,1\r",
            1,
        );
        assert!(out.starts_with("\r\n+BRSF: 1024\r\n\r\nOK\r\n"), "{out}");
        assert!(out.contains("(\"battchg\",(0-5))"));
        assert!(out.contains("+CIND: 0,0,0,0,0,0,5"));
        assert_eq!(notes, [Note::Connected]);
        assert!(ag.connected());
        assert_eq!(ag.hf_features(), Some(127));
        assert_eq!(AG_FEATURES, 1024);
    }

    #[test]
    fn a_hfp_1_7_headset_reports_its_battery_by_hf_indicator() {
        let mut ag = Ag::new();
        // bit 8: HF indicators; the line is up after +BIND, not +CMER
        let (out, notes) = talk(
            &mut ag,
            b"AT+BRSF=256\r\nAT+CIND=?\r\nAT+CIND?\r\nAT+CMER=3,0,0,1\r\nAT+BIND=2\r\nAT+BIND=?\r\nAT+BIND?\r\nAT+BIEV=2,73\r\n",
            7,
        );
        assert!(
            out.contains("+BIND: (2)") && out.contains("+BIND: 2,1"),
            "{out}"
        );
        assert_eq!(notes, [Note::Connected, Note::Battery(73)]);
    }

    /// A headset Android's list says fails with HF indicators: the
    /// gateway leaves the bit out of +BRSF, so an HFP 1.7 headset's line is
    /// up at +CMER; a +BIND it sends anyway is ERROR, never half-set.
    #[test]
    fn hf_indicators_left_out_for_a_listed_headset() {
        let mut ag = Ag::new();
        ag.without_indicators();
        let (out, notes) = talk(
            &mut ag,
            b"AT+BRSF=256\rAT+CIND=?\rAT+CIND?\rAT+CMER=3,0,0,1\rAT+BIND=2\rAT+BIEV=2,73\r",
            7,
        );
        assert!(out.starts_with("\r\n+BRSF: 0\r\n\r\nOK\r\n"), "{out}");
        assert_eq!(notes, [Note::Connected]);
        assert!(ag.connected());
        assert_eq!(out.matches("ERROR").count(), 2, "{out}");
    }

    #[test]
    fn the_battery_extension_most_headsets_speak_is_read() {
        let mut ag = Ag::new();
        let (out, notes) = talk(
            &mut ag,
            b"at+xapl=0A5C-0001-0100,10\rAT+IPHONEACCEV=2,1,5,2,0\rAT+IPHONEACCEV=1,1,9\r",
            64,
        );
        assert!(out.starts_with("\r\n+XAPL=iPhone,2\r\n\r\nOK\r\n"), "{out}");
        assert_eq!(notes, [Note::Battery(60), Note::Battery(100)]);
    }

    #[test]
    fn volume_and_the_button_are_reported_and_bad_values_refused() {
        let mut ag = Ag::new();
        let (out, notes) = talk(
            &mut ag,
            b"AT+VGS=9\rAT+VGM=15\rAT+CKPD=200\rAT+VGS=16\rAT+BIEV=2,101\rAT+BIEV=1,5\r",
            3,
        );
        assert_eq!(notes, [Note::Speaker(9), Note::Mic(15), Note::Button]);
        assert_eq!(out.matches("ERROR").count(), 3, "{out}");
    }

    #[test]
    fn phone_features_it_lacks_are_answered_error() {
        let mut ag = Ag::new();
        for c in [
            &b"ATD5551234;\r"[..],
            b"ATA\r",
            b"AT+CHLD=?\r",
            b"AT+BVRA=1\r",
            b"AT+BAC=1,2\r",
            b"hello\r",
        ] {
            let (out, notes) = talk(&mut ag, c, 64);
            assert_eq!(out, "\r\nERROR\r\n", "{c:?}");
            assert!(notes.is_empty());
        }
    }

    #[test]
    fn a_line_too_long_is_thrown_away_whole_and_the_next_one_read() {
        let mut ag = Ag::new();
        let mut long = std::vec![b'A'; LINE * 3];
        long.push(b'\r');
        long.extend_from_slice(b"AT+VGS=4\r");
        let (out, notes) = talk(&mut ag, &long, 5);
        assert_eq!(out, "\r\nERROR\r\n\r\nOK\r\n");
        assert_eq!(notes, [Note::Speaker(4)]);
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut s = 0x9E37_79B9_u32;
        let mut ag = Ag::new();
        for _ in 0..20_000 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let n = (s % 40) as usize;
            let mut b: Vec<u8> = b"AT+".to_vec();
            let mut t = s;
            for _ in 0..n {
                t = t.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                b.push(b"0123456789,=?+ABCDEFGIKLMNPQRSTVXY\r\n"[(t >> 16) as usize % 36]);
            }
            ag.input(&b, &mut |_| {}, &mut |_| {});
        }
    }
}

mod a2dp_signalling {
    use crate::avdtp::{HIGH_BITPOOL, Note, OUR_SBC, Sbc, Source, State, err, sig};
    use std::vec;
    use std::vec::Vec;

    /// A headset's sink as a test plays it: end points 1 (a source, in
    /// use) and `seid` (an audio sink) with `sbc`; accepting what's asked,
    /// or refusing `refuse`.
    struct Headset {
        seid: u8,
        sbc: [u8; 4],
        refuse: Option<u8>,
        configured: Option<Vec<u8>>,
    }

    impl Headset {
        fn answer(&mut self, p: &[u8]) -> Vec<u8> {
            let (label, signal) = (p[0] >> 4, p[1]);
            let accept = |body: &[u8]| {
                let mut v = vec![label << 4 | 2, signal];
                v.extend_from_slice(body);
                v
            };
            if self.refuse == Some(signal) {
                return vec![label << 4 | 3, signal, err::BAD_STATE];
            }
            match signal {
                sig::DISCOVER => accept(&[1 << 2 | 2, 0x00, self.seid << 2, 0x08]),
                sig::GET_CAPABILITIES => {
                    assert_eq!(p[2] >> 2, self.seid);
                    let s = self.sbc;
                    accept(&[1, 0, 7, 6, 0, 0, s[0], s[1], s[2], s[3]])
                }
                // AVDTP 1.3's: the same, delay reporting offered; a 1.2
                // sink (refuse) rejects it as unknown
                sig::GET_ALL_CAPABILITIES => {
                    assert_eq!(p[2] >> 2, self.seid);
                    let s = self.sbc;
                    accept(&[1, 0, 7, 6, 0, 0, s[0], s[1], s[2], s[3], 8, 0])
                }
                sig::SET_CONFIGURATION => {
                    self.configured = Some(p[2..].to_vec());
                    accept(&[])
                }
                _ => accept(&[]),
            }
        }
    }

    /// Runs this side's commands against `h` until it waits on nothing.
    fn run(src: &mut Source, h: &mut Headset, first: Vec<Vec<u8>>) -> Vec<Note> {
        let mut to_h = first;
        let mut notes = Vec::new();
        while let Some(p) = to_h.pop() {
            let r = h.answer(&p);
            let mut out = Vec::new();
            let n = src.input(&r, &mut |b: &[u8]| out.push(b.to_vec()));
            if n != Note::Nothing {
                notes.push(n);
            }
            to_h.extend(out);
        }
        notes
    }

    fn sent(f: impl FnOnce(&mut dyn FnMut(&[u8]))) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        f(&mut |b: &[u8]| out.push(b.to_vec()));
        out
    }

    /// The A50 X's own delay report, as bta2dp-0050 logged it: 200 ms,
    /// kept, and accepted.
    #[test]
    fn a_sinks_delay_report_is_kept() {
        let mut src = Source::new();
        assert_eq!(src.sink_delay_ms(), None);
        let mut got = Vec::new();
        src.input(&[0x10, 0x0D, 0x04, 0x07, 0xD0], &mut |b| {
            got.extend_from_slice(b)
        });
        assert_eq!(src.sink_delay_ms(), Some(200));
        assert_eq!(got, [0x12, 0x0D]);
        // too short: ignored, the last one kept
        src.input(&[0x20, 0x0D, 0x04], &mut |_| {});
        assert_eq!(src.sink_delay_ms(), Some(200));
    }

    #[test]
    fn the_best_settings_are_chosen_from_a_sinks_capabilities() {
        // Everything: 44.1 kHz, joint stereo, 16 blocks, 8 subbands, SNR
        // allocation (measured better than loudness), the bitpool 2 to 53.
        let all = Sbc {
            freq_mode: 0xFF,
            blocks_bands: 0xFF,
            min: 2,
            max: 250,
        };
        assert_eq!(
            all.choose(),
            Some(Sbc {
                freq_mode: 0x21,
                blocks_bands: 0x16,
                min: 2,
                max: HIGH_BITPOOL
            })
        );
        // A sink offering loudness only (against A2DP, but taken): loudness
        assert_eq!(
            Sbc {
                blocks_bands: 0xFD,
                ..all
            }
            .choose()
            .map(|c| c.blocks_bands),
            Some(0x15)
        );
        // A sink with 48 kHz only: no conversion, so none.
        assert_eq!(
            Sbc {
                freq_mode: 0x1F,
                ..all
            }
            .choose(),
            None
        );
        // Stereo and SNR only, 12 blocks, bitpool 10 to 35.
        let some = Sbc {
            freq_mode: 0x22,
            blocks_bands: 0x26,
            min: 10,
            max: 35,
        };
        assert_eq!(
            some.choose(),
            Some(Sbc {
                freq_mode: 0x22,
                blocks_bands: 0x26,
                min: 10,
                max: 35
            })
        );
        // 4 subbands only (no A2DP sink may be): none
        assert_eq!(
            Sbc {
                blocks_bands: 0xFB,
                ..all
            }
            .choose(),
            None
        );
        // Ranges that don't meet, or past SBC's limits.
        assert_eq!(
            Sbc {
                min: 60,
                max: 70,
                ..all
            }
            .choose(),
            None
        );
        assert_eq!(Sbc { min: 1, ..all }.choose(), None);
        assert!(!OUR_SBC.playable(), "a capability, not one configuration");
    }

    #[test]
    fn this_side_finds_the_sink_configures_opens_and_starts() {
        let mut src = Source::new();
        let mut h = Headset {
            seid: 3,
            sbc: [0x3F, 0xFF, 2, 53],
            refuse: None,
            configured: None,
        };
        let first = sent(|s| src.begin(s));
        let notes = run(&mut src, &mut h, first);
        let want = Sbc {
            freq_mode: 0x21,
            blocks_bands: 0x16,
            min: 2,
            max: 53,
        };
        assert_eq!(notes, [Note::Configured(want), Note::MediaChannel]);
        // SET_CONFIGURATION: its SEID, ours, transport, SBC as chosen, and
        // delay reporting (it offered it in GET_ALL_CAPABILITIES)
        assert_eq!(
            h.configured.as_deref(),
            Some(&[3 << 2, 1 << 2, 1, 0, 7, 6, 0, 0, 0x21, 0x16, 2, 53, 8, 0][..])
        );
        assert_eq!(src.state(), State::Open);
        let s = sent(|s| src.start(s));
        assert_eq!(run(&mut src, &mut h, s), [Note::Streaming]);
        let s = sent(|s| src.suspend(s));
        assert_eq!(run(&mut src, &mut h, s), [Note::Suspended]);
        let s = sent(|s| src.close(s));
        assert_eq!(run(&mut src, &mut h, s), [Note::Closed]);
        assert_eq!((src.state(), src.config()), (State::Idle, None));
    }

    #[test]
    fn a_sink_this_side_cant_play_to_fails_plainly() {
        let mut src = Source::new();
        let mut h = Headset {
            seid: 3,
            sbc: [0x1F, 0xFF, 2, 53],
            refuse: None,
            configured: None,
        };
        let first = sent(|s| src.begin(s));
        assert_eq!(run(&mut src, &mut h, first), [Note::Failed]);
        assert!(h.configured.is_none());
        let mut h = Headset {
            seid: 3,
            sbc: [0x3F, 0xFF, 2, 53],
            refuse: Some(sig::OPEN),
            configured: None,
        };
        let mut src = Source::new();
        let first = sent(|s| src.begin(s));
        let notes = run(&mut src, &mut h, first);
        assert_eq!(notes.last(), Some(&Note::Failed));
        assert_eq!(src.state(), State::Idle);
    }

    /// The headset's command to this side; the answer and the note.
    fn ask(src: &mut Source, p: &[u8]) -> (Vec<u8>, Note) {
        let mut out = Vec::new();
        let n = src.input(p, &mut |b: &[u8]| out.extend_from_slice(b));
        (out, n)
    }

    #[test]
    fn a_headset_that_starts_the_stream_is_answered() {
        let mut src = Source::new();
        assert_eq!(
            ask(&mut src, &[0x10, sig::DISCOVER]).0,
            [0x12, sig::DISCOVER, 1 << 2, 0x00]
        );
        let (caps, _) = ask(&mut src, &[0x20, sig::GET_CAPABILITIES, 1 << 2]);
        assert_eq!(&caps[..2], &[0x22, sig::GET_CAPABILITIES]);
        assert_eq!(&caps[2..], &[1, 0, 7, 6, 0, 0, 0x2F, 0xF7, 2, HIGH_BITPOOL]);
        let set = [
            0x30,
            sig::SET_CONFIGURATION,
            1 << 2,
            2 << 2,
            1,
            0,
            7,
            6,
            0,
            0,
            0x21,
            0x15,
            2,
            40,
        ];
        let (r, n) = ask(&mut src, &set);
        assert_eq!(r, [0x32, sig::SET_CONFIGURATION]);
        assert_eq!(
            n,
            Note::Configured(Sbc {
                freq_mode: 0x21,
                blocks_bands: 0x15,
                min: 2,
                max: 40
            })
        );
        // A second configuration while in use: refused.
        assert_eq!(
            ask(&mut src, &set).0,
            [0x33, sig::SET_CONFIGURATION, 0, err::SEP_IN_USE]
        );
        assert_eq!(
            ask(&mut src, &[0x40, sig::OPEN, 1 << 2]).1,
            Note::MediaChannel
        );
        assert_eq!(
            ask(&mut src, &[0x50, sig::START, 1 << 2]).1,
            Note::Streaming
        );
        // START twice: the wrong state, with the SEID
        assert_eq!(
            ask(&mut src, &[0x60, sig::START, 1 << 2]).0,
            [0x63, sig::START, 1 << 2, err::BAD_STATE]
        );
        assert_eq!(ask(&mut src, &[0x70, sig::ABORT, 1 << 2]).1, Note::Closed);
        assert_eq!(src.state(), State::Idle);
    }

    #[test]
    fn a_configuration_this_side_cant_play_is_refused() {
        for codec in [
            [0x11u8, 0x15, 2, 40], // 48 kHz
            [0x23, 0x15, 2, 40],   // two modes at once
            [0x21, 0x15, 2, 60],   // past bitpool 53
            [0x21, 0x15, 40, 2],   // a range upside down
        ] {
            let mut src = Source::new();
            let mut set = vec![
                0x30,
                sig::SET_CONFIGURATION,
                1 << 2,
                2 << 2,
                1,
                0,
                7,
                6,
                0,
                0,
            ];
            set.extend_from_slice(&codec);
            let (r, n) = ask(&mut src, &set);
            assert_eq!(
                r,
                [
                    0x33,
                    sig::SET_CONFIGURATION,
                    7,
                    err::UNSUPPORTED_CONFIGURATION
                ],
                "{codec:x?}"
            );
            assert_eq!(n, Note::Nothing);
        }
        // An unknown category, a length past the packet, another SEID
        let mut src = Source::new();
        assert_eq!(
            ask(
                &mut src,
                &[0x30, sig::SET_CONFIGURATION, 1 << 2, 8, 0x40, 0]
            )
            .0[3],
            err::BAD_LENGTH
        );
        assert_eq!(
            ask(&mut src, &[0x30, sig::SET_CONFIGURATION, 1 << 2, 8, 1, 9]).0[3],
            err::BAD_LENGTH
        );
        assert_eq!(
            ask(&mut src, &[0x30, sig::SET_CONFIGURATION, 5 << 2, 8, 1, 0]).0[3],
            err::BAD_ACP_SEID
        );
        // An unknown signal: general reject
        assert_eq!(ask(&mut src, &[0x30, 0x3F]).0, [0x31, 0x3F]);
    }

    #[test]
    fn random_packets_never_panic() {
        let mut s = 0x1234_5678_u32;
        let mut src = Source::new();
        for _ in 0..50_000 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let n = (s % 20) as usize;
            let mut t = s;
            let p: Vec<u8> = (0..n)
                .map(|i| {
                    t = t.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
                    if i == 1 {
                        (t >> 24) as u8 % 16
                    } else {
                        (t >> 24) as u8
                    }
                })
                .collect();
            src.input(&p, &mut |_| {});
        }
    }
}

mod a2dp_media {
    use crate::a2dp::{BACKLOG, CLIMB_MS, HEADER, PERSIST_MS, Packer, REPEAT_MS, STEP, Steer};

    #[test]
    fn packets_carry_rtp_and_the_frame_count_and_fill_the_channel() {
        let mut p = Packer::new(895, 0xDEAD_BEEF);
        // 119-byte frames (joint, 16 blocks, bitpool 53): 7 fit 895
        assert_eq!(p.frames_per_packet(119), 7);
        assert_eq!(Packer::new(672, 1).frames_per_packet(119), 5);
        assert_eq!(Packer::new(60, 1).frames_per_packet(119), 1);
        assert_eq!(Packer::new(4000, 1).frames_per_packet(20), 15);
        let frames = [0x9Cu8; 119 * 7];
        let mut out = [0u8; 1000];
        let n = p.pack(&frames, 7, 128, &mut out).unwrap();
        assert_eq!(n, HEADER + 833);
        assert_eq!(
            &out[..13],
            &[0x80, 96, 0, 0, 0, 0, 0, 0, 0xDE, 0xAD, 0xBE, 0xEF, 7]
        );
        p.pack(&frames, 7, 128, &mut out).unwrap();
        // sequence 1, timestamp 7 frames x 128 samples
        assert_eq!(&out[2..8], &[0, 1, 0, 0, 0x03, 0x80]);
        // past the MTU, no frames, too many: none
        assert_eq!(Packer::new(500, 1).pack(&frames, 7, 128, &mut out), None);
        assert_eq!(p.pack(&frames[..0], 0, 128, &mut out), None);
        assert_eq!(p.pack(&frames[..16], 16, 8, &mut out), None);
    }

    #[test]
    fn a_burst_the_radio_drains_keeps_the_top_bitpool() {
        let mut s = Steer::new(18, 53);
        // a late wake hands over twelve packets at once; the radio sends
        // three every 10 ms while one new packet comes every 20 ms
        for _ in 0..12 {
            s.sent();
        }
        let mut t = 0;
        for k in 0..12u32 {
            t += 10;
            if k % 2 == 0 {
                s.sent();
            }
            s.completed(3.min(s.queued()), t);
        }
        assert_eq!(s.bitpool(), 53, "a drained burst is not congestion");
    }

    #[test]
    fn a_radio_slower_than_the_music_steps_down_and_a_clear_one_climbs_back() {
        let mut s = Steer::new(18, 53);
        let mut t = 0u32;
        // The radio keeps up: two packets out, two back; the top stays.
        for _ in 0..100 {
            s.sent();
            s.sent();
            t += 20;
            s.completed(2, t);
        }
        assert_eq!(s.bitpool(), 53);
        // Wi-Fi takes half the air: two out, one back, the queue grows;
        // past the backlog for longer than PERSIST_MS, it steps down.
        for _ in 0..(PERSIST_MS / 20 + 5) {
            s.sent();
            s.sent();
            t += 20;
            s.completed(1, t);
        }
        assert!(s.bitpool() < 53, "a growing queue steps down");
        for _ in 0..40 {
            s.sent();
            s.sent();
            t += 20;
            s.completed(1, t);
        }
        assert_eq!(s.bitpool(), 18, "never under the agreed range");
        // The air clears: the queue drains, then a step a second.
        s.completed(s.queued(), t);
        assert_eq!(s.bitpool(), 18);
        s.completed(0, t + CLIMB_MS - 1);
        assert_eq!(s.bitpool(), 18);
        s.completed(0, t + CLIMB_MS);
        assert_eq!(s.bitpool(), 18 + STEP);
        for k in 2..20u32 {
            s.completed(0, t + k * CLIMB_MS);
        }
        assert_eq!(s.bitpool(), 53, "never over it");
    }

    #[test]
    fn a_stalled_radio_steps_down_after_the_wait_then_each_repeat() {
        let mut s = Steer::new(18, 53);
        for _ in 0..(BACKLOG + 1) {
            s.sent();
        }
        // nothing comes back: the loop's wakes report none
        s.completed(0, 1_000);
        s.completed(0, 1_000 + PERSIST_MS - 1);
        assert_eq!(s.bitpool(), 53);
        s.completed(0, 1_000 + PERSIST_MS);
        assert_eq!(s.bitpool(), 53 - STEP);
        s.completed(0, 1_000 + PERSIST_MS + REPEAT_MS - 1);
        assert_eq!(s.bitpool(), 53 - STEP);
        s.completed(0, 1_000 + PERSIST_MS + REPEAT_MS);
        assert_eq!(s.bitpool(), 53 - 2 * STEP);
        // the clock wrapping mid-stall changes nothing
        let mut w = Steer::new(18, 53);
        for _ in 0..(BACKLOG + 1) {
            w.sent();
        }
        w.completed(0, u32::MAX - 50);
        w.completed(0, (u32::MAX - 50).wrapping_add(PERSIST_MS));
        assert_eq!(w.bitpool(), 53 - STEP);
        // within the backlog a quiet radio is fine
        let mut q = Steer::new(18, 53);
        q.sent();
        q.sent();
        for k in 0..10 {
            q.completed(0, k * PERSIST_MS);
        }
        assert_eq!(q.bitpool(), 53);
    }

    #[test]
    fn a_report_of_more_than_was_queued_does_no_harm() {
        let mut s = Steer::new(2, 53);
        s.sent();
        s.completed(9, 0);
        assert_eq!(s.queued(), 0);
        assert_eq!(s.bitpool(), 53);
    }
}

mod remote_control {
    use crate::avrcp::{Key, Note, Remote};
    use std::vec;
    use std::vec::Vec;

    fn send_to(r: &mut Remote, p: &[u8]) -> (Note, Vec<Vec<u8>>) {
        let mut out = Vec::new();
        let n = r.input(p, &mut |b: &[u8]| out.push(b.to_vec()));
        (n, out)
    }

    /// A command from the headset: AVCTP (label 5, command), AV/C.
    fn cmd(ct: u8, op: u8, ops: &[u8]) -> Vec<u8> {
        let mut v = vec![0x50, 0x11, 0x0E, ct, 0x48, op];
        v.extend_from_slice(ops);
        v
    }

    /// A response from the headset with `label`.
    fn resp(label: u8, ct: u8, pdu: u8, params: &[u8]) -> Vec<u8> {
        let mut v = vec![
            label << 4 | 2,
            0x11,
            0x0E,
            ct,
            0x48,
            0x00,
            0x00,
            0x19,
            0x58,
            pdu,
            0,
        ];
        v.extend_from_slice(&(params.len() as u16).to_be_bytes());
        v.extend_from_slice(params);
        v
    }

    /// The A50's buttons as the player's acts: Play and Pause by the
    /// player's own state (a Play while it plays changes nothing), next
    /// and back always, the volume keys a step.
    #[test]
    fn a_headset_s_buttons_are_the_player_s_acts() {
        use crate::avrcp::{Act, act};
        // playing
        assert_eq!(act(Key::Play, true, false), Act::Nothing);
        assert_eq!(act(Key::Pause, true, false), Act::Toggle);
        assert_eq!(act(Key::Stop, true, false), Act::Toggle);
        // paused
        assert_eq!(act(Key::Play, true, true), Act::Toggle);
        assert_eq!(act(Key::Pause, true, true), Act::Nothing);
        // no song: nothing to play or pause
        assert_eq!(act(Key::Play, false, true), Act::Nothing);
        assert_eq!(act(Key::Pause, false, false), Act::Nothing);
        assert_eq!(act(Key::Next, true, false), Act::Next);
        assert_eq!(act(Key::Previous, true, true), Act::Back);
        assert_eq!(act(Key::VolumeUp, true, false), Act::Volume(6));
        assert_eq!(act(Key::VolumeDown, false, true), Act::Volume(-6));
    }

    #[test]
    fn buttons_are_media_keys_and_each_press_is_accepted() {
        let mut r = Remote::new();
        for (op, key) in [
            (0x44, Key::Play),
            (0x46, Key::Pause),
            (0x4B, Key::Next),
            (0x4C, Key::Previous),
            (0x41, Key::VolumeUp),
        ] {
            let (n, out) = send_to(&mut r, &cmd(0x0, 0x7C, &[op, 0]));
            assert_eq!(n, Note::Key(key));
            assert_eq!(out, [vec![0x52, 0x11, 0x0E, 0x09, 0x48, 0x7C, op, 0]]);
            // the release: accepted, no second key
            let (n, out) = send_to(&mut r, &cmd(0x0, 0x7C, &[op | 0x80, 0]));
            assert_eq!((n, out.len()), (Note::Nothing, 1));
        }
    }

    /// os-0038 (the owner's A50, 2026-12-15): the headset rounds a set to
    /// its own steps and reports it back; neither its answer to our set,
    /// nor a report of the level it holds, nor our own set echoed is a
    /// turn of its wheel (taken as one, the OS sent its level again, 499
    /// times in 20 s, and the radio flooded). A real turn still is.
    #[test]
    fn a_headset_s_echo_of_our_volume_is_no_turn_of_its_wheel() {
        let mut r = Remote::new();
        r.begin(&mut |_: &[u8]| {});
        assert_eq!(
            send_to(&mut r, &resp(1, 0xC, 0x10, &[3, 2, 0x01, 0x0D])).0,
            Note::AbsoluteVolume
        );
        // the interim at registration: the level it holds, a first report
        assert_eq!(
            send_to(&mut r, &resp(2, 0xF, 0x31, &[0x0D, 0x40])).0,
            Note::Volume(0x40)
        );
        // the OS sets 64 (its 50); the headset takes 56, its nearest step
        r.set_volume(64, &mut |_: &[u8]| {});
        assert_eq!(send_to(&mut r, &resp(3, 0x9, 0x50, &[56])).0, Note::Nothing);
        // its change notice of that same 56, and the interim after the
        // registration again: no turn either
        assert_eq!(
            send_to(&mut r, &resp(2, 0xD, 0x31, &[0x0D, 56])).0,
            Note::Nothing
        );
        assert_eq!(
            send_to(&mut r, &resp(4, 0xF, 0x31, &[0x0D, 56])).0,
            Note::Nothing
        );
        // a change notice of our own 64 (a headset that notifies our set)
        r.set_volume(64, &mut |_: &[u8]| {});
        assert_eq!(
            send_to(&mut r, &resp(4, 0xD, 0x31, &[0x0D, 64])).0,
            Note::Nothing
        );
        // the owner turns its wheel: a turn
        assert_eq!(
            send_to(&mut r, &resp(6, 0xD, 0x31, &[0x0D, 90])).0,
            Note::Volume(90)
        );
    }

    #[test]
    fn absolute_volume_is_used_where_the_headset_has_it() {
        let mut r = Remote::new();
        let mut out = Vec::new();
        r.begin(&mut |b: &[u8]| out.push(b.to_vec()));
        // GetCapabilities (events) as a status command, label 1
        assert_eq!(
            out[0],
            [
                0x10, 0x11, 0x0E, 0x01, 0x48, 0x00, 0x00, 0x19, 0x58, 0x10, 0, 0, 1, 3
            ]
        );
        let (n, out) = send_to(&mut r, &resp(1, 0xC, 0x10, &[3, 2, 0x01, 0x0D]));
        assert_eq!(n, Note::AbsoluteVolume);
        assert!(r.absolute());
        // it registers for the volume at once (label 2)
        assert_eq!(&out[0][..1], &[0x20]);
        assert_eq!(&out[0][9..14], &[0x31, 0, 0, 5, 0x0D]);
        assert_eq!(
            send_to(&mut r, &resp(2, 0xF, 0x31, &[0x0D, 0x40])).0,
            Note::Volume(0x40)
        );
        // changed on the headset: noted, registered again
        let (n, out) = send_to(&mut r, &resp(2, 0xD, 0x31, &[0x0D, 0x55]));
        assert_eq!((n, out.len()), (Note::Volume(0x55), 1));
        // a registration that isn't ours is passed over
        assert_eq!(
            send_to(&mut r, &resp(9, 0xD, 0x31, &[0x0D, 0x10])).0,
            Note::Nothing
        );
        let mut sent = Vec::new();
        r.set_volume(200, &mut |b: &[u8]| sent.push(b.to_vec()));
        assert_eq!(sent[0].last(), Some(&0x7F), "clamped to 127");
    }

    /// A headset Android's list says mishandles absolute volume: it
    /// offers volume events, and they're passed over; the PCM stays scaled
    /// here and nothing is registered.
    #[test]
    fn absolute_volume_refused_for_a_listed_headset_stays_ours() {
        let mut r = Remote::new();
        r.refuse_absolute();
        r.begin(&mut |_| {});
        let (n, out) = send_to(&mut r, &resp(1, 0xC, 0x10, &[3, 2, 0x01, 0x0D]));
        assert_eq!((n, out.len()), (Note::Nothing, 0));
        let mut sent = Vec::new();
        r.set_volume(50, &mut |b: &[u8]| sent.push(b.to_vec()));
        assert!(sent.is_empty() && !r.absolute());
    }

    #[test]
    fn a_headset_without_it_keeps_the_pcm_scaled_here() {
        let mut r = Remote::new();
        r.begin(&mut |_| {});
        let (n, out) = send_to(&mut r, &resp(1, 0xC, 0x10, &[3, 1, 0x01]));
        assert_eq!((n, out.len()), (Note::Nothing, 0));
        let mut sent = Vec::new();
        r.set_volume(50, &mut |b: &[u8]| sent.push(b.to_vec()));
        assert!(sent.is_empty() && !r.absolute());
    }

    #[test]
    fn the_headsets_questions_are_answered() {
        let mut r = Remote::new();
        r.playing(true);
        let q = |pdu: u8, ct: u8, params: &[u8]| {
            let mut ops = vec![0x00, 0x19, 0x58, pdu, 0];
            ops.extend_from_slice(&(params.len() as u16).to_be_bytes());
            ops.extend_from_slice(params);
            cmd(ct, 0x00, &ops)
        };
        let (_, out) = send_to(&mut r, &q(0x10, 0x1, &[3]));
        assert_eq!(out[0][3], 0x0C);
        assert_eq!(&out[0][13..], &[3, 1, 0x01]);
        let (_, out) = send_to(&mut r, &q(0x31, 0x3, &[0x01, 0, 0, 0, 0]));
        assert_eq!((out[0][3], &out[0][13..]), (0x0F, &[0x01, 1][..]));
        // anything else: NOT IMPLEMENTED, never silence
        for c in [
            q(0x20, 0x1, &[]),
            cmd(0x1, 0x55, &[1, 2]),
            q(0x10, 0x1, &[1, 2, 3, 4, 5, 6, 7, 8, 9]),
        ] {
            let (_, out) = send_to(&mut r, &c);
            assert_eq!(out.len(), 1);
        }
        // a short length field past the packet
        let mut bad = q(0x10, 0x1, &[3]);
        bad[12] = 40;
        let (_, out) = send_to(&mut r, &bad);
        assert_eq!(out[0][3], 0x08);
        // another profile: AVCTP's invalid-PID answer
        let (_, out) = send_to(&mut r, &[0x50, 0x11, 0x0F, 0, 0x48, 0]);
        assert_eq!(out, [vec![0x53, 0x11, 0x0F]]);
    }

    #[test]
    fn random_packets_never_panic() {
        let mut s = 0xC0FF_EE11_u32;
        let mut r = Remote::new();
        for _ in 0..50_000 {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let n = (s % 24) as usize;
            let mut t = s;
            let mut p: Vec<u8> = (0..n)
                .map(|_| {
                    t = t.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (t >> 24) as u8
                })
                .collect();
            if n > 6 && s.is_multiple_of(2) {
                p[0] &= 0xF3;
                p[1] = 0x11;
                p[2] = 0x0E;
            }
            r.input(&p, &mut |_| {});
        }
    }
}

mod a2dp_stream {
    use crate::a2dp::{HEADER, Stream};
    use crate::avdtp::Sbc;
    use std::vec::Vec;

    /// Joint stereo, 16 blocks, 8 subbands, loudness, bitpool 18-53.
    const JOINT: Sbc = Sbc {
        freq_mode: 0x21,
        blocks_bands: 0x15,
        min: 18,
        max: 53,
    };

    fn tone(n: usize) -> Vec<i16> {
        (0..n)
            .flat_map(|i| {
                let v = (8000.0 * (i as f64 * 0.0627).sin()) as i16;
                [v, -v]
            })
            .collect()
    }

    #[test]
    fn mixer_samples_become_full_packets_of_whole_frames() {
        let mut s = Stream::new(&JOINT, 895, 7).unwrap();
        let mut sent: Vec<Vec<u8>> = Vec::new();
        // 8 frames' worth in odd-sized pieces: the packet of 7 goes out
        // when the eighth won't fit
        let pcm = tone(128 * 8);
        for c in pcm.chunks(301) {
            s.push(c, &mut |p| sent.push(p.to_vec()));
        }
        assert_eq!(sent.len(), 1);
        let p = &sent[0];
        assert_eq!(p[12], 7);
        assert_eq!(p.len(), HEADER + 7 * 119);
        for f in 0..7 {
            assert_eq!(p[HEADER + f * 119], 0x9C, "SBC's sync word");
        }
        // the flush sends the eighth alone, timestamp 7 x 128 = 896
        s.flush(&mut |p| sent.push(p.to_vec()));
        assert_eq!((sent[1][12], &sent[1][4..8]), (1, &[0, 0, 3, 128][..]));
        s.flush(&mut |p| sent.push(p.to_vec()));
        assert_eq!(sent.len(), 2, "nothing waiting: nothing sent");
    }

    #[test]
    fn a_backed_up_radio_shrinks_the_frames_inside_the_range() {
        let mut s = Stream::new(&JOINT, 895, 7).unwrap();
        let mut lens = Vec::new();
        // a second of music in 10 ms wakes; the radio sends nothing
        let pcm = tone(441 * 100);
        for (k, c) in pcm.chunks(2 * 441).enumerate() {
            s.push(c, &mut |p| lens.push(p.len()));
            s.completed(0, k as u32 * 10);
        }
        assert_eq!(s.bitpool(), 18, "nothing came back: down to the floor");
        // more frames a packet at the floor
        assert!(lens.len() < 345 / 7, "{} packets", lens.len());
        for t in 0..10 {
            s.completed(100, t * 1000);
        }
        assert!(s.bitpool() > 18, "back up once the radio clears");
    }

    #[test]
    fn mono_and_refused_settings() {
        let mono = Sbc {
            freq_mode: 0x28,
            ..JOINT
        };
        let mut s = Stream::new(&mono, 672, 1).unwrap();
        let mut sent = Vec::new();
        s.push(&tone(128), &mut |p| sent.push(p.to_vec()));
        s.flush(&mut |p| sent.push(p.to_vec()));
        assert_eq!(sent[0][HEADER], 0x9C);
        // 48 kHz, 4 subbands, an empty range: none
        assert!(
            Stream::new(
                &Sbc {
                    freq_mode: 0x11,
                    ..JOINT
                },
                672,
                1
            )
            .is_none()
        );
        assert!(
            Stream::new(
                &Sbc {
                    blocks_bands: 0x19,
                    ..JOINT
                },
                672,
                1
            )
            .is_none()
        );
        assert!(Stream::new(&Sbc { min: 60, ..JOINT }, 672, 1).is_none());
    }
}

mod sco_link {
    use crate::sco::{self, Level, Link, Tone};
    use crate::sdp;

    #[test]
    fn setup_asks_8000_bytes_a_second_each_way_linear_pcm_and_every_packet_type() {
        let p = sco::setup(0x0042);
        assert_eq!(&p[0..2], &[0x42, 0x00]);
        assert_eq!(u32::from_le_bytes(p[2..6].try_into().unwrap()), 8_000);
        assert_eq!(u32::from_le_bytes(p[6..10].try_into().unwrap()), 8_000);
        assert_eq!(u16::from_le_bytes([p[12], p[13]]), 0x0060);
        assert_eq!(u16::from_le_bytes([p[15], p[16]]), 0x003F);
        assert_eq!(sco::add_sco(0x0042), [0x42, 0x00, 0xE0, 0x00]);
    }

    #[test]
    fn completion_gives_the_link_or_the_refusal_and_refuses_short_bytes() {
        let mut p = [0u8; 17];
        p[1..3].copy_from_slice(&0x1003u16.to_le_bytes());
        p[9] = 2;
        p[16] = 2;
        assert_eq!(
            sco::complete(&p),
            Some(Ok(Link {
                handle: 0x003,
                esco: true,
                air: 2
            }))
        );
        p[0] = 0x1E;
        assert_eq!(sco::complete(&p), Some(Err(0x1E)));
        assert_eq!(sco::complete(&p[..16]), None);
    }

    #[test]
    fn a_packet_round_trips_and_never_passes_255_bytes_or_its_buffer() {
        let samples: Vec<i16> = (0..300).map(|i| (i * 97 - 9000) as i16).collect();
        let mut out = [0u8; 300];
        let (n, took) = sco::packet(0x0F07, &samples, &mut out);
        assert_eq!((n, took), (3 + 254, 127));
        let (h, data) = sco::read(&out[..n]).unwrap();
        assert_eq!(h, 0x0F07);
        let back: Vec<i16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| i16::from_le_bytes(c))
            .collect();
        assert_eq!(back, samples[..127]);
        let mut small = [0u8; 9];
        assert_eq!(sco::packet(1, &samples, &mut small), (9, 3));
        assert_eq!(sco::packet(1, &samples, &mut [0u8; 2]), (0, 0));
        // a length past the bytes, or an odd one, is refused
        assert_eq!(sco::read(&[1, 0, 4, 0, 0]), None);
        assert_eq!(sco::read(&[1, 0, 1, 0]), None);
        assert_eq!(sco::read(&[1, 0]), None);
    }

    #[test]
    fn the_tone_matches_a_float_sine_and_the_level_reads_it() {
        let mut t = Tone::new(1_000, 16_000);
        let mut lv = Level::default();
        for i in 0..8_000u32 {
            let s = t.sample();
            let want =
                16_000.0 * (2.0 * std::f64::consts::PI * 1_000.0 * f64::from(i) / 8_000.0).sin();
            assert!(
                (f64::from(s) - want).abs() <= 2.0,
                "sample {i}: {s} against {want}"
            );
            lv.add(&s.to_le_bytes());
        }
        assert_eq!(lv.samples, 8_000);
        // a sine's RMS is its peak over the square root of 2
        assert!((i32::from(lv.rms()) - 11_314).abs() <= 3, "{}", lv.rms());
        assert!(lv.peak >= 15_998);
        assert_eq!(Level::default().rms(), 0);
        // the extremes never overflow
        let mut lv = Level::default();
        lv.add(&i16::MIN.to_le_bytes());
        assert_eq!((lv.peak, lv.rms()), (32_768, 32_768));
    }

    #[test]
    fn a_headsets_rfcomm_channel_is_read_from_its_record() {
        // a record's contents (as `records` gives it): ProtocolDescriptorList
        // ((L2CAP), (RFCOMM, 3))
        let record = [
            0x09, 0x00, 0x04, 0x35, 0x0C, 0x35, 0x03, 0x19, 0x01, 0x00, 0x35, 0x05, 0x19, 0x00,
            0x03, 0x08, 0x03,
        ];
        assert_eq!(sdp::rfcomm_channel(&record), Some(3));
        assert_eq!(sdp::psm(&record), None);
        assert_eq!(sdp::rfcomm_channel(&record[..10]), None);
        let mut lists = vec![0x35, 0x13, 0x35, 0x11];
        lists.extend_from_slice(&record);
        assert_eq!(sdp::records(&lists).find_map(sdp::rfcomm_channel), Some(3));
    }
}

mod sdp_server {
    use crate::sdp::{self, A2DP_SOURCE, Element, attr, pdu, serve_pdu};

    /// Asks this host's server as a headset does, through our own client
    /// (`sdp::request`, `sdp::response`), the answer's pieces joined.
    fn lookup(class: u16, mtu: u16) -> Vec<u8> {
        let mut lists = Vec::new();
        let mut cont: Vec<u8> = Vec::new();
        for _ in 0..20 {
            let mut req = [0u8; 40];
            let n = sdp::request(3, class, 600, &cont, &mut req).unwrap();
            let mut out = [0u8; 300];
            let m = sdp::serve(&req[..n], &[A2DP_SOURCE], mtu, &mut out).unwrap();
            assert!(m <= usize::from(mtu), "{m} past the MTU {mtu}");
            let (piece, c) = sdp::response(&out[..m], 3).unwrap();
            lists.extend_from_slice(piece);
            if c.is_empty() {
                return lists;
            }
            cont = c.to_vec();
        }
        panic!("never ended");
    }

    #[test]
    fn a_headset_finds_this_hosts_audio_source_in_pieces_at_the_a50s_mtu() {
        // the A50's SDP MTU on the X51v was 48 (bta2dp-0003)
        for mtu in [48, 64, 672] {
            let lists = lookup(0x110A, mtu);
            let recs: Vec<_> = sdp::records(&lists).collect();
            assert_eq!(recs.len(), 1, "mtu {mtu}");
            assert_eq!(sdp::psm(recs[0]), Some(0x0019));
            assert_eq!(
                sdp::attribute(recs[0], attr::PROFILES).map(|e| matches!(e, Element::Seq(_))),
                Some(true)
            );
        }
        // a class this host doesn't serve: an empty list, no record
        assert_eq!(sdp::records(&lookup(0x1124, 48)).count(), 0);
    }

    #[test]
    fn search_and_attribute_requests_answer_and_hostile_ones_are_refused() {
        let mut out = [0u8; 300];
        // ServiceSearch for A2DP: one handle
        let req = [
            serve_pdu::SEARCH_REQ,
            0,
            1,
            0,
            8,
            0x35,
            3,
            0x19,
            0x11,
            0x0D,
            0,
            5,
            0,
        ];
        let n = sdp::serve(&req, &[A2DP_SOURCE], 48, &mut out).unwrap();
        assert_eq!(&out[..n], &[3, 0, 1, 0, 9, 0, 1, 0, 1, 0, 1, 0, 1, 0]);
        // ServiceAttribute for the handle, its class list only
        let req = [
            serve_pdu::ATTR_REQ,
            0,
            2,
            0,
            12,
            0,
            1,
            0,
            1,
            0,
            100,
            0x35,
            3,
            0x09,
            0,
            1,
            0,
        ];
        let n = sdp::serve(&req, &[A2DP_SOURCE], 48, &mut out).unwrap();
        assert_eq!(out[0], serve_pdu::ATTR_RSP);
        assert_eq!(
            &out[5..n],
            &[0, 10, 0x35, 8, 0x09, 0, 1, 0x35, 3, 0x19, 0x11, 0x0A, 0]
        );
        // a wrong handle; a forged continuation; a length past the bytes;
        // a PDU this server doesn't take: SDP's error, never followed
        let bad = [
            &[
                serve_pdu::ATTR_REQ,
                0,
                2,
                0,
                12,
                0,
                9,
                0,
                9,
                0,
                100,
                0x35,
                3,
                0x09,
                0,
                1,
                0,
            ][..],
            &[
                pdu::SEARCH_ATTR_REQ,
                0,
                3,
                0,
                15,
                0x35,
                3,
                0x19,
                0x11,
                0x0A,
                0,
                99,
                0x35,
                3,
                0x09,
                0,
                1,
                2,
                0xFF,
                0,
            ][..],
            &[pdu::SEARCH_ATTR_REQ, 0, 3, 0, 200, 0x35][..],
            &[0x10, 0, 3, 0, 0][..],
        ];
        for (i, r) in bad.iter().enumerate() {
            let n = sdp::serve(r, &[A2DP_SOURCE], 48, &mut out).unwrap();
            assert_eq!((out[0], n), (pdu::ERROR, 7), "case {i}");
        }
        // shorter than a header: not answered at all
        assert!(sdp::serve(&[6, 0], &[A2DP_SOURCE], 48, &mut out).is_err());
    }

    #[test]
    fn random_requests_never_panic_or_pass_the_mtu() {
        let mut x = 0x2545_F491u32;
        let mut out = [0u8; 300];
        for _ in 0..20_000 {
            let mut req = [0u8; 40];
            let len = (x as usize) % 41;
            for b in &mut req {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                *b = x as u8;
            }
            req[0] = [2, 4, 6, 1, 7][(x as usize >> 8) % 5];
            let mtu = 48 + (x >> 20) as u16 % 600;
            if let Ok(n) = sdp::serve(&req[..len], &[A2DP_SOURCE], mtu, &mut out) {
                assert!(n <= usize::from(mtu).max(7));
            }
        }
    }
}

mod sdp_sound_records {
    use crate::sdp::{self, SOUND};

    /// A headset's lookups for AVRCP's target and controller (the A50's
    /// second lookup, bta2dp-0012) find each record, and the A2DP lookup
    /// still finds only the source.
    #[test]
    fn avrcp_lookups_find_their_records() {
        for (uuid, handle) in [
            (0x110C_u16, 0x0001_0002u32),
            (0x110F, 0x0001_0003),
            (0x110A, 0x0001_0001),
        ] {
            // ServiceSearchRequest: tid 1, a pattern of one UUID, max 4, no continuation
            let [hi, lo] = uuid.to_be_bytes();
            let req = [0x02, 0, 1, 0, 8, 0x35, 0x03, 0x19, hi, lo, 0, 4, 0];
            let mut out = [0u8; 64];
            let n = sdp::serve(&req, &SOUND, 672, &mut out).unwrap();
            // a search response: total 1, current 1, the handle
            assert_eq!(out[0], 0x03, "{uuid:#06x}");
            assert_eq!(&out[5..9], &[0, 1, 0, 1], "{uuid:#06x}");
            assert_eq!(&out[9..13], &handle.to_be_bytes(), "{uuid:#06x}");
            assert!(n >= 14);
        }
    }
}

mod a2dp_older_sinks {
    use crate::avdtp::{Note, Source, sig};

    /// An AVDTP 1.2 sink rejects GET_ALL_CAPABILITIES (a general reject):
    /// it is asked GET_CAPABILITIES and configured without delay reporting.
    #[test]
    fn a_sink_without_get_all_capabilities_is_asked_the_old_way() {
        let mut src = Source::new();
        let mut sent: Vec<Vec<u8>> = Vec::new();
        src.begin(&mut |b: &[u8]| sent.push(b.to_vec()));
        // DISCOVER answered: one free audio sink, SEID 2
        let d = sent.pop().unwrap();
        let mut out: Vec<Vec<u8>> = Vec::new();
        src.input(
            &[d[0] & 0xF0 | 2, sig::DISCOVER, 2 << 2, 0x08],
            &mut |b: &[u8]| out.push(b.to_vec()),
        );
        let all = out.pop().unwrap();
        assert_eq!(all[1], sig::GET_ALL_CAPABILITIES);
        // general reject (message type 1)
        src.input(
            &[all[0] & 0xF0 | 1, sig::GET_ALL_CAPABILITIES],
            &mut |b: &[u8]| out.push(b.to_vec()),
        );
        let old = out.pop().unwrap();
        assert_eq!((old[1], old[2] >> 2), (sig::GET_CAPABILITIES, 2));
        src.input(
            &[
                old[0] & 0xF0 | 2,
                sig::GET_CAPABILITIES,
                1,
                0,
                7,
                6,
                0,
                0,
                0x3F,
                0xFF,
                2,
                53,
            ],
            &mut |b: &[u8]| out.push(b.to_vec()),
        );
        let set = out.pop().unwrap();
        assert_eq!(set[1], sig::SET_CONFIGURATION);
        assert_eq!(set.len(), 2 + 12, "no delay reporting asked of a 1.2 sink");
        let n = src.input(
            &[set[0] & 0xF0 | 2, sig::SET_CONFIGURATION],
            &mut |b: &[u8]| out.push(b.to_vec()),
        );
        assert!(matches!(n, Note::Configured(_)));
    }
}

mod a2dp_scms_t {
    use crate::a2dp::{HEADER, Stream};
    use crate::avdtp::{Sbc, Source, sig};

    /// A sink offering SCMS-T (the A50: category 4, type 0x0002) is asked
    /// for it in SET_CONFIGURATION, and the stream's packets then carry
    /// its one-byte header (0, copying free) before SBC's.
    #[test]
    fn scms_t_is_asked_for_where_offered_and_each_packet_carries_its_byte() {
        let mut src = Source::new();
        let mut out: Vec<Vec<u8>> = Vec::new();
        src.begin(&mut |b: &[u8]| out.push(b.to_vec()));
        let d = out.pop().unwrap();
        src.input(
            &[d[0] & 0xF0 | 2, sig::DISCOVER, 2 << 2, 0x08],
            &mut |b: &[u8]| out.push(b.to_vec()),
        );
        let all = out.pop().unwrap();
        // the A50's answer, bta2dp-0015
        src.input(
            &[
                all[0] & 0xF0 | 2,
                sig::GET_ALL_CAPABILITIES,
                1,
                0,
                7,
                6,
                0,
                0,
                0xFF,
                0xFF,
                2,
                0x35,
                4,
                2,
                2,
                0,
                8,
                0,
            ],
            &mut |b: &[u8]| out.push(b.to_vec()),
        );
        let set = out.pop().unwrap();
        assert_eq!(&set[2 + 12..], &[4, 2, 2, 0, 8, 0]);
        assert!(src.scms_t());
        let sbc = Sbc {
            freq_mode: 0x21,
            blocks_bands: 0x15,
            min: 2,
            max: 53,
        };
        let mut st = Stream::new(&sbc, 895, 1).unwrap().with_scms_t();
        let mut sent: Vec<Vec<u8>> = Vec::new();
        st.push(&[0i16; 2 * 128 * 8], &mut |p: &[u8]| sent.push(p.to_vec()));
        st.flush(&mut |p: &[u8]| sent.push(p.to_vec()));
        let p = &sent[0];
        assert_eq!(p[12], 0, "SCMS-T's byte");
        assert_eq!(p[HEADER + 1], 0x9C, "SBC's sync after it");
    }
}

mod acl_long_frames {
    use crate::acl;

    /// A media packet (868 bytes, the A50's stream) cut for the BRF6150's
    /// 339-byte pieces: three pieces whose bodies add up to the frame and
    /// its L2CAP header, the first flagged first, the rest continuing. The
    /// room is the host's (5 + the radio's piece); a room under one piece
    /// refuses the frame rather than sending part of it.
    #[test]
    fn a_long_frame_is_cut_into_whole_pieces() {
        let payload: Vec<u8> = (0..868u32).map(|i| i as u8).collect();
        let mut room = [0u8; 5 + 339];
        let mut body = Vec::new();
        let mut k = 0;
        while let Some(n) = acl::piece(0x0B, 0x0041, &payload, 339, k, &mut room) {
            let pb = room[2] >> 4 & 3;
            assert_eq!(pb, if k == 0 { 0b10 } else { 0b01 });
            assert_eq!(usize::from(u16::from_le_bytes([room[3], room[4]])), n - 5);
            body.extend_from_slice(&room[5..n]);
            k += 1;
        }
        assert_eq!(k, 3);
        assert_eq!(&body[..4], &[0x64, 0x03, 0x41, 0x00]);
        assert_eq!(&body[4..], &payload[..]);
        // the room the host had until 2026-12-10: the first piece refused
        let mut small = [0u8; 300];
        assert!(acl::piece(0x0B, 0x0041, &payload, 339, 0, &mut small).is_none());
    }
}

mod a2dp_link_fit {
    use crate::a2dp::{LAG_MS, PERSIST_MS, Packer, REPEAT_MS, STEP, Steer};

    /// With the BRF6150's 339-byte pieces, 119-byte frames (bitpool 53,
    /// joint stereo) go 5 to a packet (613 bytes with L2CAP's and the
    /// headers, two pieces 90% full), not 7 (851 bytes, three pieces, the
    /// last 44% empty); with no piece known, the MTU's whole room.
    #[test]
    fn packets_fill_whole_radio_pieces() {
        let p = Packer::new(895, 1);
        assert_eq!(p.room(119), 895 - 13);
        let mut q = Packer::new(895, 1);
        q.set_piece(339);
        assert_eq!(q.room(119), 5 * 119);
        assert!(4 + 13 + q.room(119) <= 2 * 339);
    }

    /// A stream behind real time past LAG_MS for PERSIST_MS steps the
    /// bitpool down, then a step each REPEAT_MS while it stays behind;
    /// caught up for a second it climbs a step. A short lag costs nothing.
    #[test]
    fn a_lagging_stream_lowers_its_bitpool_and_climbs_back() {
        let mut s = Steer::new(2, 53);
        s.lag(LAG_MS + 1, 0);
        s.lag(LAG_MS + 1, PERSIST_MS - 1);
        assert_eq!(s.bitpool(), 53, "a short lag costs nothing");
        s.lag(LAG_MS + 1, PERSIST_MS);
        assert_eq!(s.bitpool(), 53 - STEP);
        s.lag(LAG_MS + 1, PERSIST_MS + REPEAT_MS);
        assert_eq!(s.bitpool(), 53 - 2 * STEP);
        // climbs stay a step under the last bitpool that lagged (49) for
        // CEILING_MS, then may try it again
        s.lag(0, 1000);
        s.lag(0, 2000);
        assert_eq!(s.bitpool(), 45);
        s.lag(0, 3000);
        assert_eq!(s.bitpool(), 45);
        s.lag(0, PERSIST_MS + REPEAT_MS + crate::a2dp::CEILING_MS + 1000);
        assert_eq!(s.bitpool(), 49);
    }
}

mod a2dp_climb_while_sending {
    use crate::a2dp::{CLIMB_MS, STEP, Steer};

    /// The real loop: a packet sent every 15 ms, the stream keeping up
    /// between them. The bitpool climbs a step each CLIMB_MS from its
    /// floor to the top (sending alone never holds it down).
    #[test]
    fn a_stream_keeping_up_climbs_while_it_sends() {
        let mut s = Steer::new(2, 53);
        // pushed down to 9 by a lagging start
        for t in 0..12u32 {
            s.lag(500, t * 100);
        }
        assert!(s.bitpool() <= 13);
        let low = s.bitpool();
        // after the lagged level's hold
        let mut ms = 2_000 + crate::a2dp::CEILING_MS;
        for _ in 0..(20 * CLIMB_MS / 15) {
            s.sent();
            s.lag(0, ms);
            ms += 15;
        }
        assert_eq!(s.bitpool(), 53, "from {low} by {STEP} each {CLIMB_MS} ms");
    }
}

mod a2dp_busy_steer {
    use crate::a2dp::{BUSY_HIGH, BUSY_LOW, CEILING_MS, STEP, Steer};

    /// A quiet radio climbs a step each window; a busy one steps down and
    /// keeps the busy level out of reach for CEILING_MS; between the two
    /// lines it holds.
    #[test]
    fn the_bitpool_follows_the_radios_busyness() {
        let mut s = Steer::new(2, 53);
        s.busy(BUSY_HIGH + 1, 0);
        assert_eq!(s.bitpool(), 53 - STEP);
        s.busy(BUSY_LOW - 1, 500);
        assert_eq!(s.bitpool(), 52, "under the level that was busy");
        s.busy(BUSY_LOW + 1, 1000);
        assert_eq!(s.bitpool(), 52, "between the lines it holds");
        s.busy(0, CEILING_MS + 1);
        assert_eq!(s.bitpool(), 53);
        let mut t = Steer::new(2, 53);
        for i in 0..20 {
            t.busy(BUSY_HIGH + 1, i * 500);
        }
        assert_eq!(t.bitpool(), 2);
        t.lagging(1000);
        assert_eq!(t.bitpool(), 2);
    }
}

/// The music path against a simulated radio and headset (R670): the X51v's
/// loop (100 ms head start, windows of 500 ms after 1.5 s, a skip past
/// 300 ms behind), the BRF6150's six 339-byte buffers draining at the
/// link's rate, and an A2DP sink that starts at 200 ms buffered and plays
/// in real time. Each link must give no gap after the start and a bitpool
/// whose stream fills most of what the link carries.
mod a2dp_rate_sim {
    use crate::a2dp::{BUSY_WINDOW_MS, Rate, START_BITPOOL, Stream};
    use crate::avdtp::Sbc;

    struct Out {
        underrun_ms: u32,
        /// When each gap began (ms).
        gaps_at: Vec<u32>,
        bitpools: Vec<u8>,
        skipped: u32,
    }

    /// `cap(ms)`: the link's rate then (bytes a millisecond).
    fn run(secs: u32, cap: &dyn Fn(u32) -> f64) -> Out {
        run_host(secs, cap, &|_| false)
    }

    /// [`run`] with `frozen(ms)`: the X51v itself busy then (a card log's
    /// write, a burst of control messages), sending nothing while the
    /// radio keeps draining (bta2dp-0024: the card log's writes took up to
    /// 137 ms, one at each piece's start).
    fn run_host(secs: u32, cap: &dyn Fn(u32) -> f64, frozen: &dyn Fn(u32) -> bool) -> Out {
        let sbc = Sbc {
            freq_mode: 0x21,
            blocks_bands: 0x15,
            min: 2,
            max: 53,
        };
        let mut st = Stream::new(&sbc, 895, 1)
            .unwrap()
            .with_piece(339)
            .with_scms_t();
        st.set_bitpool(START_BITPOOL);
        let mut rate = Rate::new();
        // the radio: pieces queued (bytes, and the packet's samples when
        // it is the packet's last piece)
        let mut radio: std::collections::VecDeque<(usize, u32)> = Default::default();
        let mut pending: std::collections::VecDeque<(usize, u32)> = Default::default();
        let mut budget = 0f64;
        let mut unread = 0u64;
        let mut stalled = false;
        let (mut buffered, mut playing, mut underrun) = (0f64, false, 0u32);
        let (mut gaps_at, mut underrun_run) = (Vec::new(), 0u32);
        let (mut made, mut skipped) = (0u32, 0u32);
        let (mut delivered, mut blocked) = (0u64, 0u32);
        let (mut win_t, mut win_d, mut win_b) = (0u32, 0u64, 0u32);
        // ms the radio had pieces to send (as the image's `Host::busy_us`)
        let (mut busy, mut win_busy) = (0u32, 0u32);
        let mut bitpools = Vec::new();
        let mut phase = 0u32;
        for ms in 0..secs * 1000 {
            // the radio drains; its reports of sent pieces are read only
            // when the host is free (bta2dp-0026: a stall of this side's
            // left them unread, the radio's busy time running on)
            if !radio.is_empty() || unread > 0 {
                busy += 1;
            }
            budget += cap(ms);
            while let Some(&(b, smp)) = radio.front() {
                if budget < b as f64 {
                    break;
                }
                budget -= b as f64;
                unread += b as u64;
                radio.pop_front();
                buffered += f64::from(smp) * 1000.0 / 44_100.0;
            }
            if !frozen(ms) {
                delivered += core::mem::take(&mut unread);
            }
            if radio.is_empty() {
                // an idle radio saves no air time: the next piece takes
                // its own (as the X51v's busy time measures it)
                budget = 0.0;
            }
            // pieces waiting for a buffer go in as buffers free, by the
            // host (none while it is stalled; a buffer frees as its report
            // is read)
            while !frozen(ms) && radio.len() < 6 {
                let Some(p) = pending.pop_front() else { break };
                radio.push_back(p);
            }
            // the rate control's window, as the X51v's send loop runs it: when
            // the host is free again and before it catches up (the image
            // checks the window as the first chunk falls due, still behind)
            if frozen(ms) {
                stalled = true;
            }
            if !frozen(ms) && ms >= 500 && ms - win_t >= BUSY_WINDOW_MS && stalled {
                // a window this side stalled in measures this side, not
                // the link: no decision (the image's HOST_STALL_MS)
                bitpools.push(st.bitpool());
                stalled = false;
                (win_t, win_d, win_b, win_busy) = (ms, delivered, blocked, busy);
            } else if !frozen(ms) && ms >= 500 && ms - win_t >= BUSY_WINDOW_MS {
                let w = ms - win_t;
                let d_bps =
                    ((delivered - win_d) * 8 * 1000 / u64::from((busy - win_busy).max(1))) as u32;
                let pct = (blocked - win_b) * 100 / w;
                let due = ms * 441 / 10;
                let behind = due.saturating_sub(made) * 1000 / 44_100;
                let now = st.bitpool();
                let (lo, hi) = st.range();
                let b = rate.window(now, (lo, hi), d_bps, pct, behind, ms, &|b| st.bps_of(b));
                st.set_bitpool(b);
                bitpools.push(b);
                if std::env::var_os("RP_RATE_TRACE").is_some() {
                    println!(
                        "{ms:6} d {d_bps:6} busy {pct:3}% behind {behind:3} -> {b:2} {}",
                        rate.why
                    );
                }
                (win_t, win_d, win_b, win_busy) = (ms, delivered, blocked, busy);
            } else if ms < 500 {
                (win_t, win_d, win_b, win_busy) = (ms, delivered, blocked, busy);
            }
            if frozen(ms) {
                // the host busy: nothing handed over this millisecond
            } else if !pending.is_empty() {
                blocked += 1;
            } else {
                let due = ms * 441 / 10 + 4410;
                while pending.is_empty() && made + 128 <= due {
                    let behind = (due - 4410).saturating_sub(made) * 1000 / 44_100;
                    if behind > 300 {
                        let skip = (due - 4410 - made) / 128 * 128;
                        made += skip;
                        skipped += skip;
                        continue;
                    }
                    let mut pcm = [0i16; 256];
                    for i in 0..128 {
                        phase = phase.wrapping_add(0x0400_0000);
                        let v = ((phase >> 16) as i16 as i32 / 3 + (i as i32 * 37 % 2000)) as i16;
                        pcm[2 * i] = v;
                        pcm[2 * i + 1] = v / 2;
                    }
                    made += 128;
                    st.push(&pcm, &mut |p: &[u8]| {
                        let frames = usize::from(p[13]);
                        let total = 4 + p.len();
                        let pieces = total.div_ceil(339);
                        for k in 0..pieces {
                            let b = (total - k * 339).min(339);
                            let smp = if k + 1 == pieces {
                                frames as u32 * 128
                            } else {
                                0
                            };
                            pending.push_back((b, smp));
                        }
                    });
                    while radio.len() < 6 {
                        let Some(p) = pending.pop_front() else { break };
                        radio.push_back(p);
                    }
                }
            }
            // the headset
            if !playing && buffered >= 200.0 {
                playing = true;
            }
            if playing {
                if buffered >= 1.0 {
                    buffered -= 1.0;
                } else {
                    if gaps_at.last().is_none_or(|&g| g + underrun_run != ms) {
                        gaps_at.push(ms);
                        underrun_run = 0;
                    }
                    underrun_run += 1;
                    underrun += 1;
                }
            }
        }
        Out {
            underrun_ms: underrun,
            gaps_at,
            bitpools,
            skipped,
        }
    }

    fn kbps(k: f64) -> f64 {
        k * 1000.0 / 8.0 / 1000.0
    }

    /// The highest bitpool whose stream (headers counted) fits `bps`.
    fn fits(bps: f64) -> u8 {
        let sbc = Sbc {
            freq_mode: 0x21,
            blocks_bands: 0x15,
            min: 2,
            max: 53,
        };
        let st = Stream::new(&sbc, 895, 1)
            .unwrap()
            .with_piece(339)
            .with_scms_t();
        (2..=53)
            .filter(|&b| f64::from(st.bps_of(b)) <= bps)
            .max()
            .unwrap_or(2)
    }

    /// From 6 s on, outside `except` (ms ranges), no window's bitpool
    /// more than 4 under the lowest of the 4 before (a probe's half second
    /// higher and back is no sag; falling under the recent level is).
    fn steady(o: &Out, except: &[(u32, u32)]) {
        let b = &o.bitpools;
        for i in 4..b.len() {
            let ms = 500 + i as u32 * BUSY_WINDOW_MS;
            if ms < 6_000 || except.iter().any(|&(a, c)| (a..c).contains(&ms)) {
                continue;
            }
            let level = *b[i - 4..i].iter().min().unwrap();
            assert!(b[i] + 4 >= level, "{level} to {} at {ms} ms: {b:?}", b[i]);
        }
    }

    fn settled(o: &Out) -> u8 {
        let tail = &o.bitpools[o.bitpools.len() - 10..];
        *tail.iter().min().unwrap()
    }

    /// The link the A50 gave (about 220 kbps), a 300 ms stall at the
    /// start for the set-up's messages.
    #[test]
    fn a_220_kbps_link_plays_without_a_gap_near_its_limit() {
        let o = run(30, &|ms| if ms < 300 { 0.0 } else { kbps(220.0) });
        assert_eq!(o.underrun_ms, 0, "gaps: {:?}", o.bitpools);
        let b = settled(&o);
        assert!((24..=36).contains(&b), "settled at {b}: {:?}", o.bitpools);
        assert_eq!(o.skipped, 0);
        steady(&o, &[]);
    }

    /// A free link (a radio alone with the headset): full quality.
    #[test]
    fn a_free_link_reaches_full_quality() {
        let o = run(30, &|ms| if ms < 300 { 0.0 } else { kbps(700.0) });
        assert_eq!(o.underrun_ms, 0);
        assert_eq!(settled(&o), 53, "{:?}", o.bitpools);
        steady(&o, &[]);
    }

    /// The link drops to 150 kbps for 5 s mid-song, then recovers.
    #[test]
    fn a_link_that_slows_mid_song_drops_quality_not_sound() {
        let o = run(40, &|ms| match ms {
            0..300 => 0.0,
            12_000..17_000 => kbps(150.0),
            _ => kbps(300.0),
        });
        assert_eq!(o.underrun_ms, 0, "gaps: {:?}", o.bitpools);
        // 38 is 252 kbps: 84% of the 300 the link carries again
        assert!(
            settled(&o) >= 37,
            "recovered to {}: {:?}",
            settled(&o),
            o.bitpools
        );
    }

    /// The A50 as it likely is: its radio away serving its base station
    /// 12 ms of every 30 (the link's average 220 kbps carried in bursts),
    /// after a 600 ms stall at the start.
    #[test]
    fn a_bursty_shared_link_plays_without_a_gap() {
        let o = run(30, &|ms| match ms {
            0..600 => 0.0,
            _ if ms % 30 < 12 => 0.0,
            _ => kbps(220.0) * 30.0 / 18.0,
        });
        assert_eq!(o.underrun_ms, 0, "gaps: {:?}", o.bitpools);
        let b = settled(&o);
        assert!((22..=36).contains(&b), "settled at {b}: {:?}", o.bitpools);
        println!("bursty: {:?}", o.bitpools);
    }

    /// The link's rate jumping between 160 and 280 kbps every 200 ms.
    #[test]
    fn a_wandering_link_plays_without_a_gap() {
        let o = run(40, &|ms| {
            if ms < 300 {
                return 0.0;
            }
            let x = (ms / 200).wrapping_mul(2_654_435_761) >> 16 & 0xFF;
            kbps(160.0 + 120.0 * f64::from(x) / 255.0)
        });
        assert_eq!(o.underrun_ms, 0, "gaps: {:?}", o.bitpools);
        println!("wandering: {:?}", o.bitpools);
    }

    /// bta2dp-0024: the A50's link free (the radio waited 0% for a buffer
    /// and delivered all it was given), the X51v itself pausing about
    /// 300 ms at the start of every 4 s piece (the radio's signal and link
    /// quality read, the card log's lines written: its trace shows each cut
    /// at a piece's start, 12 to 2 at 4.01 s). A lag the host made
    /// with the radio idle is no measure of the link: the stream catches up
    /// at full quality (the run sank to bitpool 2-3, the music muffled).
    #[test]
    fn the_hosts_own_pauses_never_cost_quality_on_a_free_link() {
        let o = run_host(30, &|ms| if ms < 300 { 0.0 } else { kbps(700.0) }, &|ms| {
            ms >= 300 && ms % 4000 < 300
        });
        assert_eq!(o.underrun_ms, 0, "gaps: {:?}", o.bitpools);
        assert_eq!(settled(&o), 53, "{:?}", o.bitpools);
        assert!(
            o.bitpools.iter().all(|&b| b >= START_BITPOOL),
            "quality cut for the host's own pauses: {:?}",
            o.bitpools
        );
        steady(&o, &[]);
    }

    /// The same pauses on a link the radio does fill (220 kbps): quality set
    /// by the link, as without them.
    #[test]
    fn the_hosts_own_pauses_on_a_busy_link_keep_its_level() {
        let o = run_host(30, &|ms| if ms < 300 { 0.0 } else { kbps(220.0) }, &|ms| {
            ms >= 300 && ms % 4000 < 300
        });
        assert_eq!(o.underrun_ms, 0, "gaps: {:?}", o.bitpools);
        let b = settled(&o);
        assert!((24..=36).contains(&b), "settled at {b}: {:?}", o.bitpools);
        steady(&o, &[]);
    }

    /// bta2dp-0025 as the run measured it. The chime's 4 s: the set-up's
    /// messages sharing the radio, 156 kbps delivered with sends waiting
    /// 33% (the link about 160). The song: about 180 kbps, but its third
    /// piece (12-16 s) lost the link 55 ms in every 200 (sends waited 25%
    /// of the piece, longest 55 ms, link quality once 0; the run fell 241 ms
    /// behind and the owner heard it cut out). No gap, and within 2 s of the
    /// set-up's end the quality is at the link's level (the run sat at 7-18
    /// for 8 s: "started out sounding tinny").
    #[test]
    fn a_busy_start_and_a_lossy_piece_neither_gap_nor_linger_low() {
        let o = run(30, &|ms| match ms {
            0..300 => 0.0,
            300..4_000 => kbps(160.0),
            12_000..16_000 if ms % 200 < 55 => 0.0,
            12_000..16_000 => kbps(180.0) * 200.0 / 145.0,
            _ => kbps(180.0),
        });
        println!("run 25: {:?}", o.bitpools);
        assert_eq!(
            o.underrun_ms, 0,
            "gaps at {:?}: {:?}",
            o.gaps_at, o.bitpools
        );
        // the link's level: the bitpool whose stream fits 85% of 180 kbps
        let level = fits(kbps(180.0) * 8000.0 * 0.85);
        // windows from 500 ms: index 11 is 6 s, 2 s after the set-up
        let at6 = o.bitpools[11];
        assert!(
            at6 + 1 >= level,
            "at 6 s {at6}, the link's {level}: {:?}",
            o.bitpools
        );
        assert!(
            settled(&o) + 1 >= level,
            "the link's {level}: {:?}",
            o.bitpools
        );
        // once at the link's level, no window falls more than 4 below the
        // one before outside the lossy piece (a quality that keeps sagging
        // and climbing is heard)
        steady(&o, &[(11_500, 17_000)]);
    }

    /// bta2dp-0026 as it ran: a 210 kbps link, the X51v itself stalled
    /// 150 ms at every piece's start (its lines printed; the run stalled up
    /// to 346 ms and cut to bitpool 5-9 each time, "muffled and cutting
    /// out"). A stall of this side's is not the link's: no gap, the quality
    /// never under the link's level less a step, no sag.
    #[test]
    fn the_hosts_stalls_with_reports_unread_cost_no_quality() {
        let o = run_host(30, &|ms| if ms < 300 { 0.0 } else { kbps(210.0) }, &|ms| {
            ms >= 4_000 && ms % 4000 < 150
        });
        println!("run 26: {:?}", o.bitpools);
        assert_eq!(
            o.underrun_ms, 0,
            "gaps at {:?}: {:?}",
            o.gaps_at, o.bitpools
        );
        let level = fits(kbps(210.0) * 8000.0 * 0.85);
        assert!(
            settled(&o) + 2 >= level,
            "the link's {level}: {:?}",
            o.bitpools
        );
        assert!(
            o.bitpools[8..].iter().all(|&b| b + 4 >= level),
            "under the link's {level}: {:?}",
            o.bitpools
        );
        steady(&o, &[]);
    }

    /// The stream rate of each bitpool (headers counted), for the notes.
    #[test]
    #[ignore = "a table, not a check: cargo test -- --ignored --nocapture"]
    fn bitpool_rates() {
        let sbc = Sbc {
            freq_mode: 0x21,
            blocks_bands: 0x15,
            min: 2,
            max: 53,
        };
        let st = Stream::new(&sbc, 895, 1)
            .unwrap()
            .with_piece(339)
            .with_scms_t();
        for b in [12, 19, 22, 26, 28, 30, 32, 35, 40, 45, 53] {
            println!("bitpool {b}: {} kbps", st.bps_of(b) / 1000);
        }
    }

    /// A slow link (150 kbps): lower quality, still no gap.
    #[test]
    fn a_slow_link_plays_without_a_gap() {
        let o = run(30, &|ms| if ms < 300 { 0.0 } else { kbps(150.0) });
        assert_eq!(
            o.underrun_ms, 0,
            "gaps at {:?}: {:?}",
            o.gaps_at, o.bitpools
        );
        assert!(settled(&o) >= 14, "{:?}", o.bitpools);
    }
}

/// A Device ID record's IDs read (a PS4 controller's 054C:09CC), and a
/// record without them, or with one too wide, gives none.
#[test]
fn device_ids_are_read_from_a_device_id_record() {
    use crate::sdp;
    // record: 0x0201 = uint16 0x054C, 0x0202 = uint16 0x09CC
    let rec = [
        0x09, 0x02, 0x01, 0x09, 0x05, 0x4C, 0x09, 0x02, 0x02, 0x09, 0x09, 0xCC,
    ];
    let lists = [&[0x35, 14, 0x35, 12][..], &rec[..]].concat();
    let got: Vec<_> = sdp::records(&lists).filter_map(sdp::device_ids).collect();
    assert_eq!(got, [(0x054C, 0x09CC)]);
    assert_eq!(sdp::device_ids(&rec[..6]), None);
    // a 32-bit value past u16 is not an ID
    let wide = [
        0x09, 0x02, 0x01, 0x0A, 0, 1, 0, 0, 0x09, 0x02, 0x02, 0x09, 0, 1,
    ];
    assert_eq!(sdp::device_ids(&wide), None);
}

/// R764: the OS's volume and AVRCP's go both ways, ends exact.
#[test]
fn the_os_s_volume_and_avrcp_s_go_both_ways() {
    use crate::avrcp::{level_of_volume, volume_of_level};
    assert_eq!(
        (
            volume_of_level(0),
            volume_of_level(100),
            volume_of_level(50)
        ),
        (0, 127, 64)
    );
    for v in 0..=100 {
        assert_eq!(level_of_volume(volume_of_level(v)), v, "{v}");
    }
}

/// The sink side (R786: the X51v as a phone's speaker), as a phone's
/// source drives it.
mod sink_side {
    use crate::avdtp::{HIGH_BITPOOL, Note, Role, Sbc, Source, State};
    use std::vec::Vec;

    fn ask(s: &mut Source, p: &[u8]) -> (Vec<Vec<u8>>, Note) {
        let mut out = Vec::new();
        let n = s.input(p, &mut |b| out.push(b.to_vec()));
        (out, n)
    }

    #[test]
    fn a_phone_finds_an_audio_sink_and_its_decoders_settings() {
        let mut s = Source::sink();
        assert_eq!(s.role(), Role::Sink);
        // DISCOVER: one end point, not in use, audio, TSEP sink
        let (out, _) = ask(&mut s, &[0x10, 0x01]);
        assert_eq!(out, [vec![0x12, 0x01, 0x04, 0x08]]);
        // GET_ALL_CAPABILITIES: 44.1 and 48 kHz, every mode, every block
        // length, 4 and 8 subbands, both allocations, 2-53, delay reporting
        let (out, _) = ask(&mut s, &[0x20, 0x0C, 0x04]);
        assert_eq!(
            out,
            [vec![
                0x22,
                0x0C,
                1,
                0,
                7,
                6,
                0,
                0,
                0x3F,
                0xFF,
                2,
                HIGH_BITPOOL,
                8,
                0
            ]]
        );
        // the 1.2 question gets the 1.2 answer: no delay reporting
        let (out, _) = ask(&mut s, &[0x30, 0x02, 0x04]);
        assert_eq!(out[0].len(), 12);
    }

    /// A phone's usual configuration: 44.1 kHz joint stereo, 16 blocks,
    /// 8 subbands, loudness, bitpool 2-53, delay reporting taken.
    const PHONE_CONFIG: [u8; 14] = [0x04, 0x04, 1, 0, 7, 6, 0, 0, 0x21, 0x15, 2, 53, 8, 0];

    #[test]
    fn the_phones_configuration_is_taken_and_the_delay_reported_through_start() {
        let mut s = Source::sink();
        let mut p = vec![0x40, 0x03];
        p.extend_from_slice(&PHONE_CONFIG);
        let (out, n) = ask(&mut s, &p);
        let want = Sbc {
            freq_mode: 0x21,
            blocks_bands: 0x15,
            min: 2,
            max: 53,
        };
        assert_eq!(n, Note::Configured(want));
        assert_eq!(out[0], [0x42, 0x03]);
        // then our first delay report to the phone's end point (1): 150 ms
        let label = out[1][0] >> 4;
        assert_eq!(out[1], [label << 4, 0x0D, 0x04, 0x05, 0xDC]);
        // its answer, OPEN, START
        assert_eq!(ask(&mut s, &[label << 4 | 2, 0x0D]).1, Note::Nothing);
        assert_eq!(ask(&mut s, &[0x50, 0x06, 0x04]).1, Note::MediaChannel);
        assert_eq!(ask(&mut s, &[0x60, 0x07, 0x04]).1, Note::Streaming);
        assert_eq!(s.state(), State::Streaming);
        // the jitter buffer grew: reported at once
        let mut sent = Vec::new();
        s.set_delay_ms(220, &mut |b| sent.push(b.to_vec()));
        assert_eq!(sent[0][1..], [0x0D, 0x04, 0x08, 0x98]);
        // the same delay again: nothing sent
        let mut again = 0;
        s.set_delay_ms(220, &mut |_| again += 1);
        assert_eq!(again, 0);
    }

    #[test]
    fn settings_the_decoder_doesnt_play_are_refused() {
        for (fm, bb, max) in [
            (0x81u8, 0x15u8, 53u8), // 16 kHz
            (0x21, 0x1D, 53),       // 4 and 8 subbands at once
            (0x21, 0x15, 60),       // past the sink's top bitpool
            (0x23, 0x15, 53),       // two modes at once
        ] {
            let mut s = Source::sink();
            let mut p = vec![0x40, 0x03, 0x04, 0x04, 1, 0, 7, 6, 0, 0, fm, bb, 2, max];
            let (out, n) = ask(&mut s, &p);
            assert_eq!(n, Note::Nothing, "{fm:02x} {bb:02x} {max}");
            assert_eq!(out[0][..2], [0x43, 0x03]);
            assert_eq!(s.state(), State::Idle);
            p.clear();
        }
        // 4 subbands: played
        let mut s = Source::sink();
        let p = [0x40, 0x03, 0x04, 0x04, 1, 0, 7, 6, 0, 0, 0x21, 0x19, 2, 53];
        assert!(matches!(ask(&mut s, &p).1, Note::Configured(_)));
        // a higher top, set from the air's measurement, takes 60
        let mut s = Source::sink();
        s.set_sink_max(60);
        let p = [0x40, 0x03, 0x04, 0x04, 1, 0, 7, 6, 0, 0, 0x21, 0x15, 2, 60];
        assert!(matches!(ask(&mut s, &p).1, Note::Configured(_)));
    }

    #[test]
    fn a_reconnecting_sink_finds_the_phones_source_and_configures_it() {
        let mut s = Source::sink();
        let mut out = Vec::new();
        s.begin(&mut |b| out.push(b.to_vec()));
        let l = out[0][0] >> 4;
        // the phone's answer: SEID 2 a sink (skipped), SEID 3 an audio source
        let (out, _) = ask(&mut s, &[l << 4 | 2, 0x01, 2 << 2, 0x08, 3 << 2, 0x00]);
        assert_eq!(out[0][1..], [0x0C, 3 << 2]);
        let l = out[0][0] >> 4;
        // the source's capabilities: 44.1 and 48, joint and stereo, all
        // blocks, 8 subbands, both allocations, 2-53, delay reporting
        let (out, _) = ask(
            &mut s,
            &[l << 4 | 2, 0x0C, 1, 0, 7, 6, 0, 0, 0x33, 0xF7, 2, 53, 8, 0],
        );
        // SET_CONFIGURATION: theirs 3, ours 1, 44.1 kHz joint, 16 blocks,
        // 8 subbands, SNR, 2-53, delay reporting
        assert_eq!(
            out[0][1..],
            [
                0x03,
                3 << 2,
                1 << 2,
                1,
                0,
                7,
                6,
                0,
                0,
                0x21,
                0x16,
                2,
                53,
                8,
                0
            ]
        );
    }

    #[test]
    fn the_source_side_is_unchanged_by_the_sink() {
        let mut s = Source::new();
        let (out, _) = ask(&mut s, &[0x10, 0x01]);
        assert_eq!(out, [vec![0x12, 0x01, 0x04, 0x00]]);
        let (out, _) = ask(&mut s, &[0x20, 0x0C, 0x04]);
        assert_eq!(out[0].len(), 12);
    }
}

/// Kit os-0032's music: the radio full most of every window, the link
/// carrying ~120 kbps, the music falling behind. Held at 24 it cut out
/// (the owner heard it); the game's steering steps down within seconds,
/// never under the floor while the lag is one the link can repay.
#[test]
fn a_congested_link_steps_the_music_down_as_the_game_does() {
    use crate::a2dp::{FLOOR_BITPOOL, Stream, Window};
    let joint = crate::avdtp::Sbc {
        freq_mode: 0x21,
        blocks_bands: 0x15,
        min: 2,
        max: 53,
    };
    let mut st = Stream::new(&joint, 895, 7).unwrap();
    st.hold_bitpool(24);
    let mut w = Window::new();
    let mut ms = 1_000;
    for k in 0..40u32 {
        for _ in 0..10 {
            ms += 50;
            w.sent(750);
            let (now, range) = (st.bitpool(), st.range());
            let s2 = st.clone();
            if let Some(b) = w.pass(ms, true, (k * 10).min(180), now, range, &|b| s2.bps_of(b)) {
                st.set_bitpool(b);
            }
        }
    }
    let b = st.bitpool();
    assert!(b < 24, "still at {b}: the music held its level");
    assert!(b >= FLOOR_BITPOOL, "under the floor: {b}");
}

/// os-0038 (the owner's A50): a stall a whole second deep took the music
/// under the floor to 2, as it may; once the lag was repaid it stayed at
/// 2, garbled, for the rest of the song, 0 ms behind, because the floor
/// had been worked out from the level in use. Back at the floor at once.
#[test]
fn a_dive_under_the_floor_comes_back_once_the_lag_is_repaid() {
    use crate::a2dp::{FLOOR_BITPOOL, Stream, Window};
    let joint = crate::avdtp::Sbc {
        freq_mode: 0x21,
        blocks_bands: 0x15,
        min: 2,
        max: 53,
    };
    let mut st = Stream::new(&joint, 895, 7).unwrap();
    st.hold_bitpool(2);
    let mut w = Window::new();
    let mut ms = 1_000;
    // the radio still busy, the stream caught up (0 ms behind)
    for _ in 0..40u32 {
        ms += 50;
        w.sent(100);
        let (now, range) = (st.bitpool(), st.range());
        let s2 = st.clone();
        if let Some(b) = w.pass(ms, true, 0, now, range, &|b| s2.bps_of(b)) {
            st.set_bitpool(b);
        }
    }
    let b = st.bitpool();
    assert!(
        b >= FLOOR_BITPOOL,
        "held at {b}, under the floor, 0 ms behind"
    );
}

/// os-0041 and os-0044 (the owner's A50, Wi-Fi on): the radio stalled,
/// the stream stayed 300-1000 ms behind whatever the bitpool, and dives
/// under the floor went to 2 and 4: "VERY broken ... the lowest setting",
/// "still sounds awful". The music never goes under the floor, not even
/// for a moment.
#[test]
fn a_stalled_radio_never_takes_the_music_under_the_floor() {
    use crate::a2dp::{FLOOR_BITPOOL, Stream, Window};
    let joint = crate::avdtp::Sbc {
        freq_mode: 0x21,
        blocks_bands: 0x15,
        min: 2,
        max: 53,
    };
    let mut st = Stream::new(&joint, 895, 7).unwrap();
    st.hold_bitpool(28);
    let mut w = Window::new();
    let mut ms = 1_000;
    let mut lowest = 53;
    // 20 s of a radio passing a trickle, 300-700 ms behind throughout
    for k in 0..400u32 {
        ms += 50;
        w.sent(60);
        let behind = 300 + (k * 37) % 400;
        let (now, range) = (st.bitpool(), st.range());
        let s2 = st.clone();
        if let Some(b) = w.pass(ms, true, behind, now, range, &|b| s2.bps_of(b)) {
            st.set_bitpool(b);
        }
        lowest = lowest.min(st.bitpool());
    }
    assert!(lowest >= FLOOR_BITPOOL, "dived to {lowest}");
}

/// A clear radio (never full, all taken) never steps the music down.
#[test]
fn a_clear_link_never_steps_the_music_down() {
    use crate::a2dp::{Stream, Window};
    let joint = crate::avdtp::Sbc {
        freq_mode: 0x21,
        blocks_bands: 0x15,
        min: 2,
        max: 53,
    };
    let mut st = Stream::new(&joint, 895, 7).unwrap();
    st.hold_bitpool(24);
    let mut w = Window::new();
    let mut ms = 1_000;
    for _ in 0..400 {
        ms += 50;
        w.sent(1_500);
        let (now, range) = (st.bitpool(), st.range());
        let s2 = st.clone();
        if let Some(b) = w.pass(ms, false, 0, now, range, &|b| s2.bps_of(b)) {
            st.set_bitpool(b);
        }
    }
    assert!(st.bitpool() >= 24, "stepped down to {}", st.bitpool());
}

/// os-0038: the owner's A50 called in by itself, opened its own signalling
/// channel and refused this side's, and the OS gave it up ("a channel
/// refused"; "A50 didnt auto recconnect"). The first channel open leads.
#[test]
fn a_headset_that_calls_in_leads_and_one_refusal_is_not_the_end() {
    use crate::avdtp::{Due, LEAD_MS, Lead, Opened, Source};
    // the A50's order: this side asks, its own opens, ours is refused
    let mut l = Lead::new();
    l.asked(0x41);
    assert_eq!(l.opened(0x42), Opened::Follow);
    assert!(!l.refused(), "its own channel is in use: not the end");
    // it leads: its commands answered, its stream open, its media channel
    let mut s = Source::new();
    let mut said = Vec::new();
    let mut say = |s: &mut Source, p: &[u8]| {
        l.heard();
        let mut got = Vec::new();
        let n = s.input(p, &mut |b| got.extend_from_slice(b));
        said.push(got[0] & 3);
        n
    };
    assert_eq!(say(&mut s, &[0x00, 1]), crate::avdtp::Note::Nothing);
    let config = [0x10, 3, 1 << 2, 5 << 2, 1, 0, 7, 6, 0, 0, 0x21, 0x15, 2, 53];
    assert!(matches!(
        say(&mut s, &config),
        crate::avdtp::Note::Configured(_)
    ));
    assert_eq!(
        say(&mut s, &[0x20, 6, 1 << 2]),
        crate::avdtp::Note::MediaChannel
    );
    assert!(s.is_open());
    assert_eq!(said, [2, 2, 2], "every command accepted");
    assert_eq!(l.tick(0), Due::Nothing);
    assert_eq!(
        l.tick(60_000),
        Due::Nothing,
        "it leads: never begun over it"
    );
    assert_eq!(l.opened(0x43), Opened::Media);

    // one that opens the channel and says nothing: this side begins
    let mut l = Lead::new();
    assert_eq!(l.opened(0x42), Opened::Follow);
    assert_eq!(l.tick(100), Due::Nothing);
    assert_eq!(l.tick(100 + LEAD_MS), Due::Begin);
    assert_eq!(l.tick(200 + LEAD_MS), Due::Nothing, "once");

    // refused first, its own a moment later: followed
    let mut l = Lead::new();
    l.asked(0x41);
    assert!(!l.refused());
    assert_eq!(l.tick(5), Due::Nothing);
    assert_eq!(l.opened(0x42), Opened::Follow);

    // refused and none of its own: asked once more, then it is the end
    let mut l = Lead::new();
    l.asked(0x41);
    assert!(!l.refused());
    l.tick(5);
    assert_eq!(l.tick(5 + LEAD_MS), Due::Ask);
    l.asked(0x44);
    assert!(l.refused());

    // the plain way, and this side's opening late
    let mut l = Lead::new();
    l.asked(0x41);
    assert_eq!(l.opened(0x41), Opened::Begin);
    let mut l = Lead::new();
    l.asked(0x41);
    l.opened(0x42);
    assert_eq!(l.opened(0x41), Opened::Close);
}

/// R924 (the owner, 2026-12-20: the Bluetooth app "unable to even see any
/// new devices"; run today-0187: a Search asked, then nothing for 25 s):
/// the search begun while the bonded headset was being called sent the
/// call's cancel and inquiry mode back to back, and the radio, taking one
/// command at a time, never answered the second. Every command of the
/// search has a deadline: mode unanswered, the inquiry goes ahead; an
/// inquiry unanswered is sent again; the list fills as ever.
#[test]
fn a_command_the_radio_never_answers_never_hangs_the_search() {
    let mut out = [0u8; 64];
    let mut q = Inquiry::new();
    sent(q.start(&mut out), &out);
    // inquiry mode never answered: the clock starts at the first tick
    assert_eq!(q.on_tick(5_000, &mut out), Do::Wait);
    assert_eq!(q.on_tick(5_750, &mut out), Do::Wait);
    let inq = sent(q.on_tick(5_751, &mut out), &out);
    assert_eq!(&inq[..3], [1, 0x01, 0x04], "the inquiry, without mode 1");
    // the inquiry dropped too: neither taken nor refused, sent again
    assert_eq!(q.on_tick(5_751 + 1500, &mut out), Do::Wait);
    let inq = sent(q.on_tick(5_751 + 1501, &mut out), &out);
    assert_eq!(&inq[..3], [1, 0x01, 0x04], "the inquiry again");
    // this time taken: no resend while it runs, and devices listed
    assert_eq!(
        q.on_event(&ev(0x0F, &[0, 1, 0x01, 0x04]), 7_300, &mut out),
        Do::Wait
    );
    assert_eq!(
        q.on_tick(7_300 + 1600, &mut out),
        Do::Wait,
        "taken: no resend"
    );
    assert_eq!(
        q.on_event(&results(&[(4, 0x24_0404, 0x0ABC, -50)]), 8_000, &mut out),
        Do::Changed
    );
    assert_eq!(q.devices().count(), 1);
    // its end: the name asked
    let req = sent(q.on_event(&ev(0x01, &[0]), 12_500, &mut out), &out);
    assert_eq!(&req[..3], [1, 0x19, 0x04], "Remote Name Request");
}

/// R946 (kit c8a72c78: the search found nothing while a page ran): the
/// devices being paged are known, so a search can stop them first.
#[test]
fn the_devices_being_paged_are_known_for_a_search_to_stop() {
    use crate::conn::Links;
    let mut l = Links::<2>::new();
    let a = [1, 2, 3, 4, 5, 6];
    assert_eq!(l.paging().count(), 0);
    let mut out = [0u8; 64];
    l.connect(&a, 1, None, &mut out).unwrap();
    assert_eq!(l.paging().collect::<std::vec::Vec<_>>(), [a]);
}

#[test]
fn a_search_ended_early_takes_back_what_the_radio_has_under_way() {
    let mut out = [0u8; 64];
    let mut q = Inquiry::new();
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    // inquiring: Inquiry Cancel
    let mut c = [0u8; 16];
    let mut q2 = Inquiry::new();
    q2.start(&mut out);
    q2.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    let n = q2.cancel(&mut c).expect("an inquiry under way");
    assert_eq!(c[..n], [1, 0x02, 0x04, 0]);
    assert_eq!(q2.cancel(&mut c), None, "nothing left after");
    // naming: Remote Name Request Cancel for the device asked
    q.on_event(&results(&[(2, 0x24_0404, 0x0ABC, -38)]), 200, &mut out);
    let _ = q.on_event(&ev(0x01, &[0]), 5200, &mut out);
    let n = q.cancel(&mut c).expect("a name under way");
    assert_eq!(c[..4], [1, 0x1A, 0x04, 6]);
    assert_eq!(c[4], 2);
    assert_eq!(n, 10);
    assert_eq!(q.cancel(&mut c), None);
}
