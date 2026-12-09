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
    assert_eq!(q.on_event(&name_ev(0x04, 1, b""), 9000, &mut out), Do::Done);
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

#[test]
fn a_remembered_name_is_shown_at_once_and_never_asked() {
    let mut out = [0u8; 64];
    let mut q = Inquiry::new();
    q.remember(addr(5), b"Headset");
    q.start(&mut out);
    q.on_event(&ev(0x0E, &[1, 0x45, 0x0C, 0]), 0, &mut out);
    q.on_event(&results(&[(5, 0x24_0404, 0x10, -50)]), 10, &mut out);
    assert_eq!(q.devices().next().unwrap().name(), Some("Headset"));
    assert_eq!(q.on_event(&ev(0x01, &[0]), 5200, &mut out), Do::Done);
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
    // the inquiry refused
    assert_eq!(
        q.on_event(&ev(0x0F, &[0x0C, 1, 0x01, 0x04]), 1, &mut out),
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
    assert_eq!(q.on_tick(7122 + 8000, &mut out), Do::Done);
    assert_eq!(q.devices().next().unwrap().named, Named::NoAnswer);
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
