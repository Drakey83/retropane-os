//! The script checked and run against a model of the radio, and H4's
//! framing in every split.

use super::*;
use std::collections::VecDeque;

/// A script in TI's layout from its actions (type, data).
fn script(actions: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut f = Vec::new();
    f.extend_from_slice(b"BTSB");
    f.extend_from_slice(&1u32.to_le_bytes());
    f.resize(HEADER, 0);
    for (t, d) in actions {
        f.extend_from_slice(&t.to_le_bytes());
        f.extend_from_slice(&(d.len() as u16).to_le_bytes());
        f.extend_from_slice(d);
    }
    f
}

fn send(opcode: u16, params: &[u8]) -> (u16, Vec<u8>) {
    let mut b = [0u8; 260];
    let n = command(opcode, params, &mut b).unwrap();
    (action::SEND, b[..n].to_vec())
}

fn complete(opcode: u16, status: u8) -> Vec<u8> {
    let o = opcode.to_le_bytes();
    vec![
        h4::EVENT,
        hci::EV_COMMAND_COMPLETE,
        4,
        1,
        o[0],
        o[1],
        status,
    ]
}

fn wait(event: &[u8]) -> (u16, Vec<u8>) {
    let mut d = 5000u32.to_le_bytes().to_vec();
    d.extend_from_slice(&(event.len() as u32).to_le_bytes());
    d.extend_from_slice(event);
    (action::WAIT, d)
}

fn serial(baud: u32) -> (u16, Vec<u8>) {
    let mut d = baud.to_le_bytes().to_vec();
    d.extend_from_slice(&1u32.to_le_bytes());
    (action::SERIAL, d)
}

fn comment(text: &str) -> (u16, Vec<u8>) {
    (action::COMMENT, text.as_bytes().to_vec())
}

/// A radio that answers each command with Command Complete (status from
/// `fail`), optionally a notice first, and records what it was sent.
#[derive(Default)]
struct Radio {
    sent: Vec<Vec<u8>>,
    out: VecDeque<Vec<u8>>,
    baud: Vec<(u32, bool)>,
    fail: Option<(u16, u8)>,
    notice_first: bool,
    silent: bool,
}

impl Port for Radio {
    fn send(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.sent.push(bytes.to_vec());
        let op = u16::from_le_bytes([bytes[1], bytes[2]]);
        if self.silent {
            return Ok(());
        }
        if self.notice_first {
            self.out.push_back(vec![h4::EVENT, 0xFF, 2, 0x10, 0x01]);
        }
        let st = match self.fail {
            Some((o, s)) if o == op => s,
            _ => 0,
        };
        self.out.push_back(complete(op, st));
        Ok(())
    }

    fn packet(&mut self, out: &mut [u8], _ms: u32) -> Result<usize, Error> {
        let p = self.out.pop_front().ok_or(Error::Port)?;
        out[..p.len()].copy_from_slice(&p);
        Ok(p.len())
    }

    fn serial(&mut self, baud: u32, flow: bool) -> Result<(), Error> {
        self.baud.push((baud, flow));
        Ok(())
    }

    fn delay(&mut self, _ms: u32) {}
}

fn sample() -> Vec<u8> {
    script(&[
        comment("# a comment"),
        send(0xFF36, &[0x00, 0x10, 0x0E, 0x00]),
        wait(&complete(0xFF36, 0)),
        serial(921_600),
        send(0xFF05, &[1, 2, 3, 4, 5]),
        wait(&complete(0xFF05, 0)),
        (action::DELAY, 10u32.to_le_bytes().to_vec()),
        send(0x0C26, &[0x01]),
        wait(&complete(0x0C26, 0)),
    ])
}

#[test]
fn a_script_runs_command_by_answer_and_raises_the_port_where_it_says() {
    let f = sample();
    let s = Script::parse(&f).expect("a whole script");
    let mut r = Radio::default();
    assert_eq!(run(&s, &mut r), Ok(3));
    let ops: Vec<u16> = r
        .sent
        .iter()
        .map(|c| u16::from_le_bytes([c[1], c[2]]))
        .collect();
    assert_eq!(ops, [0xFF36, 0xFF05, 0x0C26]);
    assert_eq!(r.baud, [(921_600, true)]);
}

#[test]
fn an_answer_that_differs_stops_the_set_up_and_names_the_command() {
    let f = sample();
    let s = Script::parse(&f).unwrap();
    let mut r = Radio {
        fail: Some((0xFF05, 0x12)),
        ..Radio::default()
    };
    assert_eq!(
        run(&s, &mut r),
        Err(Error::Answer {
            opcode: 0xFF05,
            event: hci::EV_COMMAND_COMPLETE,
            status: 0x12
        })
    );
    assert_eq!(r.sent.len(), 2, "nothing sent past the refused command");
    let mut quiet = Radio {
        silent: true,
        ..Radio::default()
    };
    assert_eq!(
        run(&s, &mut quiet),
        Err(Error::Answer {
            opcode: 0xFF36,
            event: 0,
            status: 0
        })
    );
}

#[test]
fn the_command_credit_is_not_part_of_the_answer() {
    let want = vec![h4::EVENT, hci::EV_COMMAND_COMPLETE, 4, 0, 0x36, 0xFF, 0];
    let mut got = want.clone();
    got[3] = 1;
    assert!(same_answer(&got, &want));
    got[6] = 1;
    assert!(!same_answer(&got, &want), "the status is");
    let status = vec![h4::EVENT, hci::EV_COMMAND_STATUS, 4, 0, 0, 0x05, 0x04];
    let mut s2 = status.clone();
    s2[4] = 3;
    assert!(same_answer(&s2, &status));
    s2[3] = 1;
    assert!(!same_answer(&s2, &status));
}

#[test]
fn a_notice_before_the_answer_is_let_pass() {
    let f = sample();
    let s = Script::parse(&f).unwrap();
    let mut r = Radio {
        notice_first: true,
        ..Radio::default()
    };
    assert_eq!(run(&s, &mut r), Ok(3));
}

#[test]
fn a_damaged_script_is_refused_whole_before_anything_is_sent() {
    let good = sample();
    // the header
    let mut bad = good.clone();
    bad[0] = b'X';
    assert_eq!(Script::parse(&bad).err(), Some(Error::BadScript(0)));
    // every cut inside an action (a cut at an action's end is a shorter
    // script, whole)
    let mut ends = vec![HEADER];
    let mut o = HEADER;
    while o < good.len() {
        o += 4 + usize::from(u16_at(&good, o + 2));
        ends.push(o);
    }
    for cut in HEADER + 1..good.len() {
        assert_eq!(
            Script::parse(&good[..cut]).is_ok(),
            ends.contains(&cut),
            "cut at {cut}"
        );
    }
    // a command whose length byte lies, an answer that isn't an event, an
    // unknown action
    for (t, d) in [
        (action::SEND, vec![1, 0x36, 0xFF, 9, 0]),
        (action::SEND, vec![2, 0x36, 0xFF, 0]),
        (action::WAIT, {
            let mut d = 0u32.to_le_bytes().to_vec();
            d.extend_from_slice(&3u32.to_le_bytes());
            d.extend_from_slice(&[1, 2, 3]);
            d
        }),
        (action::SERIAL, vec![0; 7]),
        (99, vec![]),
    ] {
        let f = script(&[(t, d)]);
        assert!(Script::parse(&f).is_err(), "type {t}");
    }
    // a script made only of comments is whole, and empty to run
    let f = script(&[comment("# x"), (action::REMARKS, b"y".to_vec())]);
    let s = Script::parse(&f).unwrap();
    assert_eq!(s.actions().count(), 0);
}

#[test]
fn ti_s_own_script_parses_whole_when_this_pc_has_the_owner_s_rom() {
    // The owner's file (never in the repository): checked here when the
    // ROM dump is on this PC (bluetooth.md: 47 commands, 47 waits, one
    // raise to 921,600).
    let Ok(f) = std::fs::read("../../local/imgfs-a08/TIInit_3_3_48.bts") else {
        return;
    };
    let s = Script::parse(&f).expect("TI's script whole");
    let mut sends = 0;
    let mut waits = 0;
    let mut serials = Vec::new();
    for a in s.actions() {
        match a {
            Action::Send(_) => sends += 1,
            Action::Wait { .. } => waits += 1,
            Action::Serial { baud, flow } => serials.push((baud, flow)),
            Action::Delay(_) => {}
        }
    }
    assert_eq!((sends, waits, serials), (47, 47, vec![(921_600, true)]));
    let mut r = Radio::default();
    assert_eq!(run(&s, &mut r), Ok(47));
}

#[test]
fn h4_packets_come_whole_from_bytes_in_any_split() {
    let packets: Vec<Vec<u8>> = vec![
        complete(hci::RESET, 0),
        vec![h4::ACL, 0x01, 0x20, 3, 0, 9, 8, 7],
        vec![h4::SCO, 0x02, 0x00, 2, 5, 6],
        vec![h4::EVENT, 0x05, 0],
    ];
    let stream: Vec<u8> = packets.concat();
    let mut f = Framer::<64>::default();
    let mut got = Vec::new();
    for b in &stream {
        if let Some(n) = f.push(*b).unwrap() {
            assert_eq!(n, f.packet().len());
            got.push(f.packet().to_vec());
        }
    }
    assert_eq!(got, packets);
}

#[test]
fn a_bad_type_or_a_packet_past_the_room_is_an_error_never_an_overrun() {
    let mut f = Framer::<16>::default();
    assert_eq!(f.push(0x07), Err(Error::Framing(0x07)));
    assert_eq!(f.push(h4::COMMAND), Err(Error::Framing(h4::COMMAND)));
    // an ACL packet saying 200 bytes, into 16 bytes of room
    for b in [h4::ACL, 1, 0] {
        assert_eq!(f.push(b), Ok(None));
    }
    assert_eq!(f.push(200), Ok(None));
    assert_eq!(f.push(0), Err(Error::Framing(h4::ACL)));
    // and the framer takes the next packet whole
    let mut last = None;
    for b in complete(hci::RESET, 0) {
        last = f.push(b).unwrap();
    }
    assert_eq!(last, Some(7));
}

#[test]
fn ti_s_script_name_numbers_come_from_the_subversion_s_bits() {
    // chip 3, major 3, minor 48: bits 10-14, 7-9, 0-6
    let sub = (3 << 10) | (3 << 7) | 48;
    assert_eq!(script_numbers(sub), (3, 3, 48));
    assert_eq!(script_numbers(0x8000 | (1 << 7) | 2), (0, 9, 2));
}

/// TI's sleep protocol as Dell's transport keeps it (docs/hw/bluetooth.md,
/// `BTHCI.dll` 0x021D65CC-0x021D666C): the radio's "going to sleep" answered
/// at once, a packet while asleep sent only after the wake's answer, both
/// sides waking at once settled, a lost wake retried.
#[test]
fn the_sleep_bytes_are_framed_alone_and_answered_as_ti_lays_them() {
    use ll::{Link, State};
    // framed one byte each, between packets
    let mut f = Framer::<64>::default();
    assert_eq!(f.push(0x30), Ok(Some(1)));
    assert_eq!(f.packet(), [0x30]);
    for b in [4u8, 0x0E, 1] {
        assert_eq!(f.push(b), Ok(None));
    }
    assert_eq!(f.push(0), Ok(Some(4)));
    assert_eq!(f.push(0x33), Ok(Some(1)));
    assert_eq!(f.push(0x34), Err(Error::Framing(0x34)));

    let mut l = Link::new();
    assert_eq!(l.before_send(), Ok(()));
    assert_eq!(l.on_byte(ll::SLEEP_IND), Some(ll::SLEEP_ACK));
    assert_eq!(l.state(), State::Asleep);
    // a packet while asleep: the wake first, the packet after its answer;
    // a second packet meanwhile waits for the same wake
    assert_eq!(l.before_send(), Err(Some(ll::WAKE_IND)));
    assert_eq!(l.before_send(), Err(None));
    assert_eq!(l.on_byte(ll::WAKE_ACK), None);
    assert_eq!(l.before_send(), Ok(()));
    // the radio wakes the host: answered
    l.on_byte(ll::SLEEP_IND);
    assert_eq!(l.on_byte(ll::WAKE_IND), Some(ll::WAKE_ACK));
    assert_eq!(l.state(), State::Awake);
    // both at once: the radio's wake is the answer, nothing sent back
    l.on_byte(ll::SLEEP_IND);
    assert_eq!(l.before_send(), Err(Some(ll::WAKE_IND)));
    assert_eq!(l.on_byte(ll::WAKE_IND), None);
    assert_eq!(l.state(), State::Awake);
    // a wake lost: asleep again, the next send wakes afresh
    l.on_byte(ll::SLEEP_IND);
    l.before_send().unwrap_err();
    l.wake_lost();
    assert_eq!(l.before_send(), Err(Some(ll::WAKE_IND)));
    // a packet heard while waiting on a wake's answer (or asleep): the
    // radio sends only awake, so the link is awake (R949)
    l.on_byte(ll::SLEEP_IND);
    l.before_send().unwrap_err();
    l.packet_heard();
    assert_eq!(l.before_send(), Ok(()));
    l.on_byte(ll::SLEEP_IND);
    l.packet_heard();
    assert_eq!(l.state(), State::Awake);
    // stray bytes change nothing: an ack of nothing while awake, a wake
    // while awake
    let mut l = Link::new();
    assert_eq!(l.on_byte(ll::WAKE_ACK), None);
    assert_eq!(l.on_byte(ll::WAKE_IND), None);
    assert_eq!(l.state(), State::Awake);
}

#[test]
fn the_radio_is_told_wifis_state_in_dells_bytes() {
    let on = coexist::wifi_state(true);
    let off = coexist::wifi_state(false);
    assert_eq!(
        on,
        [
            1, 0xE9, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0,
            0xFF, 0
        ]
    );
    assert_eq!(off[0], 0);
    assert!(off[3..].iter().all(|&b| b == 0xFF));
    let mut out = [0u8; 22];
    assert_eq!(command(coexist::WIFI_STATE, &on, &mut out), Some(22));
    assert_eq!(out[..4], [1, 0x15, 0xFE, 18], "Dell's packet head");
}

fn bad(m: &[u8; 10]) -> Vec<u16> {
    (0..80u16)
        .filter(|&k| m[usize::from(k / 8)] & (1 << (k % 8)) == 0)
        .collect()
}

#[test]
fn hopping_is_kept_off_wifis_channel_and_nowhere_else() {
    // Off: every channel unknown, the reserved bit 79 clear.
    let none = coexist::afh_map(None);
    assert_eq!(bad(&none), [79]);
    // Channel 1 (2412): 2401-2423, Bluetooth's 0-21 (2401 is no channel).
    let one = bad(&coexist::afh_map(Some(1)));
    assert_eq!(one.first(), Some(&0));
    assert_eq!(one[one.len() - 2], 21);
    // Channel 6 (2437): 2426-2448, channels 24-46, 23 of them.
    let six = bad(&coexist::afh_map(Some(6)));
    assert_eq!(six[..six.len() - 1], (24..=46).collect::<Vec<_>>()[..]);
    // Channel 13 (2472): 2461-2480, channels 59-78; 14 (2484): 71-78.
    let th = bad(&coexist::afh_map(Some(13)));
    assert_eq!((th[0], th.len() - 1), (59, 20));
    let ft = bad(&coexist::afh_map(Some(14)));
    assert_eq!((ft[0], ft.len() - 1), (71, 8));
    // Not a 2.4 GHz channel: nothing marked.
    assert_eq!(coexist::afh_map(Some(0)), none);
    assert_eq!(coexist::afh_map(Some(15)), none);
    // Never fewer than 20 unknown (the specification's floor).
    for ch in 0..=15 {
        assert!(79 - (bad(&coexist::afh_map(Some(ch))).len() - 1) >= 20);
    }
}

#[test]
fn a_packet_half_read_is_partial_until_whole_and_a_sleep_byte_never_is() {
    let mut f = Framer::<64>::default();
    assert!(!f.partial());
    for b in [h4::EVENT, 0x13, 5, 1, 0x10, 0, 1] {
        assert_eq!(f.push(b), Ok(None));
        assert!(f.partial());
    }
    assert_eq!(f.push(0), Ok(Some(8)));
    assert!(!f.partial());
    assert_eq!(f.push(ll::SLEEP_IND), Ok(Some(1)));
    assert!(!f.partial());
    assert_eq!(f.push(h4::ACL), Ok(None));
    assert!(f.partial());
}

/// A radio that answers 4 ms after each command, on a clock of its own,
/// and fails the test if anyone makes it wait.
#[derive(Default)]
struct Slow {
    radio: Radio,
    now: u32,
    due: u32,
    /// The first command after the speed change lost to a Hardware Error.
    lose: bool,
}

impl Port for Slow {
    fn send(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.due = self.now + 4;
        if self.lose && !self.radio.baud.is_empty() {
            self.lose = false;
            self.radio.sent.push(bytes.to_vec());
            self.radio
                .out
                .push_back(vec![h4::EVENT, hci::EV_HARDWARE_ERROR, 1, 0]);
            return Ok(());
        }
        self.radio.send(bytes)
    }

    fn packet(&mut self, out: &mut [u8], ms: u32) -> Result<usize, Error> {
        assert_eq!(ms, 0, "a stepped run never waits in the port");
        if self.now < self.due {
            return Err(Error::Port);
        }
        self.radio.packet(out, ms)
    }

    fn serial(&mut self, baud: u32, flow: bool) -> Result<(), Error> {
        self.radio.serial(baud, flow)
    }

    fn delay(&mut self, ms: u32) {
        assert_eq!(ms, 0, "a stepped run never waits in the port");
    }
}

/// The script stepped a millisecond at a time: what it came to, and when.
fn stepped(file: &[u8], port: &mut Slow) -> (Result<u32, Error>, u32) {
    let s = Script::parse(file).unwrap();
    let mut r = Run::default();
    // (from a clock about to wrap)
    let base = u32::MAX - 20;
    loop {
        let now = base.wrapping_add(port.now);
        match r.step(&s, port, Some(now)) {
            Ok(Went::On) => {}
            Ok(Went::Waiting) => port.now += 1,
            Ok(Went::Done(n)) => return (Ok(n), port.now),
            Err(e) => return (Err(e), port.now),
        }
        assert!(port.now < 20_000, "never ends");
    }
}

#[test]
fn a_stepped_script_sends_the_same_and_holds_nobody() {
    let f = sample();
    let mut whole = Radio::default();
    run(&Script::parse(&f).unwrap(), &mut whole).unwrap();
    let mut port = Slow::default();
    let (n, took) = stepped(&f, &mut port);
    assert_eq!(n, Ok(3));
    assert_eq!(port.radio.sent, whole.sent);
    assert_eq!(port.radio.baud, whole.baud);
    // three answers of 4 ms, the settling's pause and quiet, the delay
    assert_eq!(took, 3 * 4 + 2 * SETTLE_MS + 10);
}

#[test]
fn a_stepped_script_sends_a_lost_command_again_and_gives_up_in_time() {
    let f = sample();
    let mut port = Slow {
        lose: true,
        ..Slow::default()
    };
    assert_eq!(stepped(&f, &mut port).0, Ok(3));
    assert_eq!(port.radio.sent.len(), 4);
    assert_eq!(port.radio.sent[1], port.radio.sent[2]);
    let mut quiet = Slow::default();
    quiet.radio.silent = true;
    let (r, took) = stepped(&f, &mut quiet);
    assert_eq!(
        r,
        Err(Error::Answer {
            opcode: 0xFF36,
            event: 0,
            status: 0
        })
    );
    assert_eq!(took, 5000, "the script's own wait, whole");
}
