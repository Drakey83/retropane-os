use super::*;
use rp_drv_pxa_uhc::model::{self, Face as Shape, Gadget, KEYBOARD_REPORT, Mood, Sim};
use std::vec::Vec;

type H = Host<Sim, Sim>;

struct Bench {
    sim: Sim,
    host: H,
    ms: u32,
    said: Vec<Event>,
}

impl Bench {
    fn new() -> Self {
        Self::on(Sim::new())
    }

    fn on(sim: Sim) -> Self {
        let mut host = Host::new(Uhc::new(sim.clone(), sim.clone(), 2));
        // near the clock's wrap: every wait here crosses it
        let ms = u32::MAX - 300;
        assert!(host.start(ms, &mut |_| {}));
        Self {
            sim,
            host,
            ms,
            said: Vec::new(),
        }
    }

    fn run(&mut self, ms: u32) -> Vec<Event> {
        self.run_with(ms, &mut ())
    }

    fn run_with(&mut self, ms: u32, book: &mut dyn Book) -> Vec<Event> {
        for _ in 0..ms {
            self.sim.frame();
            self.ms = self.ms.wrapping_add(1);
            self.host.poll(self.ms, book, &mut |e| self.said.push(e));
        }
        core::mem::take(&mut self.said)
    }

    fn says(&self, id: usize, ep: u8, b: &[u8]) {
        self.sim.with(id, |g| g.says.push_back((ep, b.to_vec())));
    }
}

fn joined(product: u16, kind: Kind) -> Event {
    Event::Joined {
        ids: (0x1234, product),
        kind,
    }
}

fn left(product: u16) -> Event {
    Event::Left {
        ids: (0x1234, product),
    }
}

const NOKEY: [u8; 8] = [0; 8];

fn key(u: u8) -> [u8; 8] {
    [0, 0, u, 0, 0, 0, 0, 0]
}

fn typed(events: &[Event]) -> Vec<u8> {
    let c = |e: &Event| match e {
        Event::Action(Action::Char(c)) => Some(*c),
        _ => None,
    };
    events.iter().filter_map(c).collect()
}

/// A device that says it's a storage stick.
fn stick() -> Gadget {
    Gadget::made(
        model::device(0, 64, 0x1234, 0x0009),
        model::config(&[Shape(8, 6, 80, 1, 64, 0, 0)]),
        Vec::new(),
    )
}

#[test]
fn a_keyboard_types_and_its_caps_light_follows() {
    let mut b = Bench::new();
    let id = b.sim.plug(Gadget::keyboard(), None);
    assert_eq!(b.run(400), [joined(1, Kind::Input)]);
    assert_eq!(b.host.devices(), 1);
    for u in [0x0B, 0x08, 0x39, 0x0F] {
        b.says(id, 1, &key(u));
        b.says(id, 1, &NOKEY);
    }
    assert_eq!(typed(&b.run(200)), b"heL");
    // out when it joined, lit by Caps Lock
    assert_eq!(b.sim.with(id, |g| g.sent.clone()), [[0], [2]]);
    // a request it has no use for was never sent: no string, no report
    let asked = b.sim.with(id, |g| g.setups.clone());
    assert!(!asked.iter().any(|s| s[..2] == [0x80, 6] && s[3] == 3));
    assert!(!asked.iter().any(|s| s[..2] == [0xA1, 1]));
    assert_eq!(asked.len(), 11, "{asked:x?}");
}

#[test]
fn a_mouse_moves_clicks_and_turns_its_wheel() {
    let mut b = Bench::new();
    let mut m = Gadget::mouse();
    m.mood.no_idle = true;
    m.mood.no_protocol = true;
    let id = b.sim.plug(m, None);
    assert_eq!(b.run(400), [joined(2, Kind::Input)]);
    b.says(id, 1, &[1, 5, 0xFD, 0]);
    b.says(id, 1, &[0, 0, 0, 0xFF]);
    let p = |dx, dy, wheel, buttons| {
        Event::Action(Action::Pointer {
            dx,
            dy,
            wheel,
            buttons,
        })
    };
    assert_eq!(b.run(60), [p(5, -3, 0, 1), p(0, 0, -1, 0)]);
}

#[test]
fn unplugged_with_a_key_down_the_key_stops() {
    for pull_up in [false, true] {
        let sim = Sim::new();
        if pull_up {
            sim.set_pull_up();
        }
        let mut b = Bench::on(sim);
        let mut k = Gadget::keyboard();
        k.low_speed = false;
        let id = b.sim.plug(k.clone(), None);
        assert_eq!(b.run(1500), [joined(1, Kind::Input)]);
        b.says(id, 1, &key(0x04));
        assert!(typed(&b.run(700)).len() > 3, "it repeats");
        b.sim.unplug(None);
        let said = b.run(300);
        assert_eq!(said.last(), Some(&left(1)));
        assert_eq!(b.run(2000), [], "pull-up {pull_up}");
        assert_eq!(b.host.devices(), 0);
        // and back
        b.sim.plug(k, None);
        assert_eq!(b.run(1500), [joined(1, Kind::Input)]);
    }
}

#[test]
fn a_mouse_unplugged_with_its_button_down_lets_go() {
    let mut b = Bench::new();
    let id = b.sim.plug(Gadget::mouse(), None);
    b.run(400);
    b.says(id, 1, &[1, 0, 0, 0]);
    b.run(30);
    b.sim.unplug(None);
    let up = Event::Action(Action::Pointer {
        dx: 0,
        dy: 0,
        wheel: 0,
        buttons: 0,
    });
    assert_eq!(b.run(100), [up, left(2)]);
}

#[test]
fn nothing_there_though_the_port_says_so_stays_quiet_and_cheap() {
    let sim = Sim::new();
    sim.set_pull_up();
    let mut b = Bench::on(sim);
    assert_eq!(b.run(10_000), []);
    // three goes at one SETUP about once a second
    assert!(b.sim.transactions() < 40, "{}", b.sim.transactions());
}

#[test]
fn unplugged_after_any_number_of_transactions_then_plugged_in_again() {
    let mut joins = 0;
    for n in 0..140 {
        let mut b = Bench::new();
        let mut k = Gadget::keyboard();
        k.mood.leaves_after = Some(n);
        b.sim.plug(k, None);
        let said = b.run(600);
        joins += u32::from(said.contains(&joined(1, Kind::Input)));
        b.sim.unplug(None);
        let said = b.run(100);
        assert!(said.iter().all(|e| *e == left(1)), "after {n}: {said:?}");
        assert_eq!(b.host.devices(), 0);
        b.sim.plug(Gadget::keyboard(), None);
        assert_eq!(b.run(1200), [joined(1, Kind::Input)], "after {n}");
    }
    assert!(joins > 20);
}

#[test]
fn a_hub_with_everything_on_it() {
    let mut b = Bench::new();
    let hub = b.sim.plug(Gadget::hub(4), None);
    let k = b.sim.plug(Gadget::keyboard(), Some((hub, 1)));
    let m = b.sim.plug(Gadget::mouse(), Some((hub, 4)));
    assert_eq!(
        b.run(1500),
        [
            joined(3, Kind::Hub),
            joined(1, Kind::Input),
            joined(2, Kind::Input)
        ]
    );
    b.says(k, 1, &key(0x04));
    b.says(k, 1, &NOKEY);
    b.says(m, 1, &[0, 1, 1, 0]);
    assert_eq!(b.run(60).len(), 2);
    // one leaves, another comes, the third never notices
    b.sim.unplug(Some((hub, 1)));
    assert_eq!(b.run(300), [left(1)]);
    let k = b.sim.plug(Gadget::keyboard(), Some((hub, 2)));
    assert_eq!(b.run(500), [joined(1, Kind::Input)]);
    b.says(k, 1, &key(0x05));
    b.says(k, 1, &NOKEY);
    b.says(m, 1, &[0, 1, 1, 0]);
    assert_eq!(b.run(60).len(), 2);
    // the hub goes with all it carried
    b.sim.unplug(None);
    let mut said = b.run(200);
    said.sort_by_key(|e| std::format!("{e:?}"));
    assert_eq!(said, [left(1), left(2), left(3)]);
    assert_eq!(b.host.devices(), 0);
}

#[test]
fn a_hub_on_a_hub() {
    let mut b = Bench::new();
    let one = b.sim.plug(Gadget::hub(2), None);
    let two = b.sim.plug(Gadget::hub(7), Some((one, 2)));
    let k = b.sim.plug(Gadget::keyboard(), Some((two, 7)));
    assert_eq!(b.run(2000).last(), Some(&joined(1, Kind::Input)));
    b.says(k, 1, &key(0x04));
    b.says(k, 1, &NOKEY);
    assert_eq!(typed(&b.run(60)), b"a");
    b.sim.unplug(Some((one, 2)));
    assert_eq!(b.run(300).len(), 2);
    assert_eq!(b.host.devices(), 1);
}

#[test]
fn more_devices_than_there_is_room_for() {
    let mut b = Bench::new();
    let hub = b.sim.plug(Gadget::hub(7), None);
    for port in 1..=7 {
        b.sim.plug(Gadget::keyboard(), Some((hub, port)));
    }
    let said = b.run(6000);
    let ready = said
        .iter()
        .filter(|e| **e == joined(1, Kind::Input))
        .count();
    assert_eq!(ready, FACES);
    // the one too many is told once, not tried for ever
    let bad = said.iter().filter(|e| matches!(e, Event::Unusable { .. }));
    assert_eq!(bad.count(), 1);
    assert_eq!(b.run(3000), []);
}

#[test]
fn a_device_nothing_here_can_use_is_told_once_and_seen_leaving() {
    for pull_up in [false, true] {
        let sim = Sim::new();
        if pull_up {
            sim.set_pull_up();
        }
        let mut b = Bench::on(sim);
        b.sim.plug(stick(), None);
        let odd = Event::Unusable {
            ids: Some((0x1234, 9)),
        };
        assert_eq!(b.run(1500), [odd]);
        assert_eq!(b.run(5000), []);
        // (never set up: a stick draws no more than USB lets it before)
        b.sim.unplug(None);
        b.run(1500);
        let mut k = Gadget::keyboard();
        k.low_speed = false;
        b.sim.plug(k, None);
        assert_eq!(b.run(2500), [joined(1, Kind::Input)]);
    }
}

#[test]
fn devices_that_misbehave_still_work_or_are_given_up() {
    let mood = |m: Mood, report: &[u8]| {
        let mut b = Bench::new();
        let mut k = Gadget::keyboard();
        k.mood = m;
        k.reports = std::vec![report.to_vec()];
        let id = b.sim.plug(k, None);
        let said = b.run(4000);
        b.says(id, 1, &key(0x04));
        b.says(id, 1, &NOKEY);
        (said, typed(&b.run(100)))
    };
    let ok = std::vec![joined(1, Kind::Input)];
    let good = &KEYBOARD_REPORT[..];
    let d = Mood::default();
    // only ever tested on Windows
    let m = Mood {
        windows_only: true,
        ..d
    };
    assert_eq!(mood(m, good), (ok.clone(), b"a".to_vec()));
    // no layout, or a broken one: the boot keyboard's
    let m = Mood {
        no_report: true,
        ..d
    };
    assert_eq!(mood(m, good), (ok.clone(), b"a".to_vec()));
    for bad in [&[0xFE, 3, 0][..], &good[..62], &[0xC0], &[0x05]] {
        assert_eq!(mood(d, bad), (ok.clone(), b"a".to_vec()), "{bad:x?}");
    }
    let m = Mood {
        stall_once: true,
        ..d
    };
    assert_eq!(mood(m, good), (ok, b"a".to_vec()));
    // dead: nothing to tell; stuck: it answered, so it's told
    assert_eq!(mood(Mood { dead: true, ..d }, good).0, []);
    let stuck = Mood { stuck: true, ..d };
    assert_eq!(mood(stuck, good).0, [Event::Unusable { ids: None }]);
}

#[test]
fn an_endpoint_that_only_refuses_is_not_joined_over_and_over() {
    let mut b = Bench::new();
    let id = b.sim.plug(Gadget::keyboard(), None);
    b.run(400);
    let mut said = Vec::new();
    for _ in 0..5000 {
        b.sim.with(id, |g| g.mood.stall_once = true);
        said.extend(b.run(1));
    }
    assert_eq!(said, [left(1)]);
}

struct Shelf;

impl Book for Shelf {
    fn device(&mut self, _: u16, product: u16) -> Option<Usb> {
        let flags = match product {
            1 => flag::BOOT,
            9 => flag::IGNORE,
            _ => return None,
        };
        Some(Usb {
            flags,
            country: 9,
            ..Usb::default()
        })
    }
    fn keys(&mut self, country: u8) -> Option<KeyMap> {
        assert_eq!(country, 9);
        let t = rp_devdb::pack::keys(include_str!("../../devdb/lists/keys.txt")).unwrap();
        rp_devdb::usb::find_keys_streamed(
            &mut |to| {
                to(&t);
                true
            },
            country,
        )
        .unwrap()
        .map(|l| l.map)
    }
}

#[test]
fn the_database_changes_how_a_device_is_met() {
    let mut b = Bench::new();
    let id = b.sim.plug(Gadget::keyboard(), None);
    assert_eq!(b.run_with(400, &mut Shelf), [joined(1, Kind::Input)]);
    // boot: its own layout never asked for, the boot protocol chosen
    let asked = b.sim.with(id, |g| g.setups.clone());
    assert!(!asked.iter().any(|s| s[0] == 0x81));
    assert!(asked.contains(&[0x21, 0x0B, 0, 0, 0, 0, 0, 0]));
    // and its keys are German
    b.says(id, 1, &key(0x1C));
    b.says(id, 1, &NOKEY);
    assert_eq!(typed(&b.run_with(60, &mut Shelf)), b"z");
    b.sim.unplug(None);
    b.run(50);
    let id = b.sim.plug(stick(), None);
    b.run_with(400, &mut Shelf);
    let asked = b.sim.with(id, |g| g.setups.clone());
    assert!(!asked.iter().any(|s| s[..2] == [0x80, 6] && s[3] == 2));
}

#[test]
fn a_controller_moves_through_the_shell() {
    // X, Y, Z, Rz a byte each, a hat, twelve buttons
    const PAD: [u8; 49] = [
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x04,
        0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x81, 0x02, 0x25, 0x07, 0x75, 0x04, 0x95,
        0x01, 0x09, 0x39, 0x81, 0x42, 0x05, 0x09, 0x19, 0x01, 0x29, 0x0C, 0x25, 0x01, 0x75, 0x01,
        0x95, 0x0C, 0x81, 0x02,
    ];
    let mut r = PAD.to_vec();
    r.push(0xC0);
    let mut b = Bench::new();
    let id = b.sim.plug(
        Gadget::made(
            model::device(0, 64, 0x1234, 0x0004),
            model::config(&[Shape(3, 0, 0, 4, 64, 5, r.len() as u16)]),
            std::vec![r],
        ),
        None,
    );
    assert_eq!(b.run(400), [joined(4, Kind::Controller)]);
    b.says(id, 4, &[128, 128, 128, 128, 0x08, 0]);
    b.says(id, 4, &[128, 128, 128, 128, 0x14, 0]);
    b.says(id, 4, &[128, 128, 128, 128, 0x08, 0]);
    let act = Event::Action;
    assert_eq!(b.run(60), [act(Action::Down), act(Action::Enter)]);
}

#[test]
fn media_keys_in_another_report_keep_a_held_key() {
    // report 1: the modifiers; report 2: one consumer usage
    const TWO: [u8; 46] = [
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, 0x05, 0x07, 0x19, 0x04, 0x29, 0x0B, 0x15,
        0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x85, 0x02, 0x05, 0x0C, 0x19, 0x00,
        0x2A, 0xFF, 0x03, 0x26, 0xFF, 0x03, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00, 0xC0, 0x05, 0x01,
        0x05,
    ];
    let mut k = Gadget::keyboard();
    k.reports = std::vec![TWO[..45].to_vec()];
    let mut b = Bench::new();
    let id = b.sim.plug(k, None);
    b.run(400);
    b.says(id, 1, &[1, 1]);
    b.says(id, 1, &[2, 0xE9, 0]);
    let said = b.run(700);
    assert_eq!(said[0], Event::Action(Action::Char(b'a')));
    let up = Event::Action(Action::Media(rp_hid::keymap::Media::VolumeUp));
    assert_eq!(said[1], up);
    assert!(typed(&said).len() > 4, "the key held goes on repeating");
}

#[test]
fn a_failed_controller_says_so_and_starts_again() {
    let mut b = Bench::new();
    b.sim.plug(Gadget::keyboard(), None);
    b.run(400);
    b.sim.fail();
    assert_eq!(b.run(50), [left(1), Event::Failed]);
    let ms = b.ms;
    assert!(b.host.start(ms, &mut |_| {}));
    assert_eq!(b.run(400), [joined(1, Kind::Input)]);
    let mut said = Vec::new();
    b.host.stop(&mut |_| {}, &mut |e| said.push(e));
    assert_eq!(said, [left(1)]);
    assert_eq!(b.run(400), []);
}

/// Everything at once: a hub whose ports are plugged and unplugged at
/// random with good, rude and hostile devices. The model panics on a
/// broken rule; at the end a good keyboard must still join.
#[test]
fn a_day_of_random_plugging() {
    let mut joins = 0;
    for seed in 0..12u32 {
        let mut x = seed.wrapping_mul(2_654_435_761) | 1;
        let mut roll = move |n: u32| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x % n
        };
        let mut b = Bench::new();
        let hub = b.sim.plug(Gadget::hub(4), None);
        for _ in 0..150 {
            let port = 1 + roll(4) as usize;
            b.sim.unplug(Some((hub, port)));
            b.run(roll(60));
            let mut g = match roll(4) {
                0 => Gadget::mouse(),
                1 => stick(),
                2 => Gadget::hub(2),
                _ => Gadget::keyboard(),
            };
            g.mood = Mood {
                dead: roll(12) == 0,
                stuck: roll(12) == 0,
                no_idle: roll(2) == 0,
                no_report: roll(4) == 0,
                no_protocol: roll(2) == 0,
                windows_only: roll(4) == 0,
                leaves_after: (roll(4) == 0).then(|| roll(80)),
                garbled: roll(5),
                stall_once: roll(4) == 0,
            };
            // bytes gone wrong in what it says it is
            for _ in 0..roll(3) {
                let d = [&mut g.device, &mut g.config][roll(2) as usize].as_mut_slice();
                let i = roll(d.len() as u32) as usize;
                d[i] = roll(256) as u8;
            }
            for r in &mut g.reports {
                if roll(3) == 0 {
                    let i = roll(r.len() as u32) as usize;
                    r[i] = roll(256) as u8;
                }
            }
            let id = b.sim.plug(g, Some((hub, port)));
            let said = b.run(roll(500));
            joins += said
                .iter()
                .filter(|e| matches!(e, Event::Joined { .. }))
                .count();
            for _ in 0..roll(10) {
                let n = roll(9);
                let bytes: Vec<u8> = (0..n).map(|_| roll(256) as u8).collect();
                b.says(id, 1, &bytes);
            }
            b.run(roll(100));
        }
        for port in 1..=4 {
            b.sim.unplug(Some((hub, port)));
        }
        b.run(4000);
        assert_eq!(b.host.devices(), 1, "seed {seed}: the hub alone");
        b.sim.plug(Gadget::keyboard(), Some((hub, 3)));
        assert_eq!(b.run(1000), [joined(1, Kind::Input)], "seed {seed}");
    }
    assert!(joins > 300, "{joins} joined");
}
