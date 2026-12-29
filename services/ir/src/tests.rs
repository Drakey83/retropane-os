use super::*;
use crate::frame::{Receiver, Sender};
use crate::mux::Closed;
use crate::qos::{OURS, Qos};

fn wrap(raw: &[u8]) -> Vec<u8> {
    let mut s = Sender::new(2);
    std::iter::from_fn(|| s.next(raw)).collect()
}

#[test]
fn a_frame_carries_the_standard_s_check_sum_and_escapes() {
    // the X.25 check sum's published check: "123456789" gives 0x906E
    let w = wrap(b"123456789");
    assert_eq!(w[..3], [0xFF, 0xFF, 0xC0]);
    assert_eq!(w[w.len() - 3..], [0x6E, 0x90, 0xC1]);
    let raw = [0xFE, 0xC0, 0xC1, 0x7D, 0x7E];
    let w = wrap(&raw);
    assert_eq!(w[3..11], [0xFE, 0x7D, 0xE0, 0x7D, 0xE1, 0x7D, 0x5D, 0x7E]);
    let mut r = Receiver::default();
    let got: Vec<usize> = w.iter().filter_map(|&b| r.byte(b)).collect();
    assert_eq!(got, [5]);
    assert_eq!(r.get(5), raw);
}

#[test]
fn a_frame_hurt_anywhere_is_dropped_and_the_next_is_heard() {
    let good = wrap(b"\x02\x10hello");
    for at in 2..good.len() {
        for bit in 0..8 {
            let mut r = Receiver::default();
            let mut hurt = good.clone();
            hurt[at] ^= 1 << bit;
            // a frame cut in two may be two frames; neither may pass
            assert!(hurt.iter().all(|&b| r.byte(b).is_none()), "{at} {bit}");
            assert_eq!(good.iter().filter_map(|&b| r.byte(b)).count(), 1);
        }
    }
    // longer than any frame: dropped, not kept
    let mut r = Receiver::default();
    r.byte(0xC0);
    assert!((0..9000).all(|_| r.byte(0x11).is_none()));
    assert!(!r.busy());
}

#[test]
fn two_ends_agree_on_the_best_both_can() {
    let a = OURS.agree(&OURS);
    assert_eq!((a.speed, a.size, a.fills, a.rest), (115_200, 2048, 5, 10));
    assert_eq!(a.lost, 12_000);
    // nothing said: the standard's least
    let a = OURS.agree(&Qos::read(&[]));
    assert_eq!((a.speed, a.size, a.lost), (9_600, 64, 3_000));
    // a slow one that takes big frames: no turn past half a second
    let a = OURS.agree(&Qos::read(&[0x01, 1, 0x06, 0x83, 1, 0x3F, 0x85, 1, 0x01]));
    assert_eq!((a.speed, a.size, a.fills), (19_200, 512, 8));
    // a two-byte value (a fast port's) and a length past the end
    let a = OURS.agree(&Qos::read(&[0x01, 2, 0x3E, 0x01, 0x83, 9, 1]));
    assert_eq!((a.speed, a.size), (115_200, 64));
}

/// Sends `out`, keeps what comes.
#[derive(Default, Debug)]
struct Pipe {
    out: Vec<u8>,
    at: usize,
    got: Vec<u8>,
    /// Bytes to have heard before it is finished.
    wants: usize,
    /// Sends only on a channel it asked for.
    only_gives: bool,
    open: bool,
    asked: bool,
    closed: Vec<Closed>,
}

impl App for Pipe {
    fn opened(&mut self, asked: bool) {
        self.open = true;
        self.asked = asked;
    }
    fn send(&mut self, out: &mut [u8]) -> usize {
        if self.only_gives && !self.asked {
            return 0;
        }
        let n = out.len().min(self.out.len() - self.at);
        out[..n].copy_from_slice(&self.out[self.at..self.at + n]);
        self.at += n;
        n
    }
    fn receive(&mut self, b: &[u8]) {
        self.got.extend_from_slice(b);
    }
    fn finished(&self) -> bool {
        self.at == self.out.len() && self.got.len() >= self.wants
    }
    fn closed(&mut self, why: Closed) {
        self.closed.push(why);
    }
}

struct End {
    st: Station,
    mux: Mux<Pipe>,
    /// The byte on its way: what, and when it lands.
    byte: Option<(u8, u64)>,
}

impl End {
    fn new(address: u32, out: Vec<u8>, beams: bool, wants: usize) -> Self {
        let mut mux = Mux::new(Pipe {
            out,
            wants,
            ..Pipe::default()
        });
        mux.beams(beams);
        let mut st = Station::new(address, b"Axim");
        if beams {
            st.beam(0);
        }
        Self {
            st,
            mux,
            byte: None,
        }
    }
}

/// A line between two ends, a step a tick of 10 us, near the clock's wrap.
/// A byte lands only at an end that isn't sending and runs at its speed.
struct Line {
    ends: [End; 2],
    us: u64,
    /// One byte in this many is hurt (0: none).
    hurt: u32,
    seed: u32,
    blocked: bool,
}

impl Line {
    fn new(a: End, b: End) -> Self {
        Self {
            ends: [a, b],
            us: 0,
            hurt: 0,
            seed: 7,
            blocked: false,
        }
    }

    fn step(&mut self) {
        self.us += 10;
        let us = self.us;
        let now = (us / 1000) as u32;
        for k in 0..2 {
            let e = &mut self.ends[k];
            if e.byte.is_some_and(|(_, at)| us < at) {
                continue;
            }
            let landed = e.byte.take();
            let speed = e.st.speed();
            if let Some(b) = e.st.wire() {
                e.byte = Some((b, us + 10_000_000 / u64::from(speed)));
            } else if landed.is_some() {
                e.st.sent(now, &mut e.mux);
            }
            if let Some((mut b, _)) = landed {
                self.seed = self
                    .seed
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                if self.hurt > 0 && (self.seed >> 8).is_multiple_of(self.hurt) {
                    b ^= 1 << (self.seed & 7);
                }
                let o = &mut self.ends[1 - k];
                if !self.blocked && o.byte.is_none() {
                    // another speed's byte is noise
                    let b = if o.st.speed() == speed { b } else { b ^ 0x55 };
                    o.st.byte(now, b, &mut o.mux);
                }
            }
        }
        if us.is_multiple_of(1000) {
            for e in &mut self.ends {
                e.st.run(now, &mut e.mux);
            }
        }
    }

    /// Runs until `done` or `ms` more: whether it was done.
    fn until(&mut self, ms: u64, done: impl Fn(&Self) -> bool) -> bool {
        let end = self.us + ms * 1000;
        while self.us < end {
            self.step();
            if done(self) {
                return true;
            }
        }
        false
    }

    fn both_closed(&self) -> bool {
        self.ends.iter().all(|e| !e.mux.app.closed.is_empty())
    }
}

fn picture(n: usize) -> Vec<u8> {
    (0..n as u32)
        .map(|k| (k.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect()
}

#[test]
fn a_file_crosses_whole_and_both_ends_know_it_ended() {
    let file = picture(60_000);
    let mut l = Line::new(
        End::new(0x1234_5678, file.clone(), true, 3),
        End::new(0x0BAD_CAFE, b"yes".to_vec(), false, 0),
    );
    assert!(
        l.until(3_000, |l| l.ends[1].mux.app.open),
        "found and linked"
    );
    let began = l.us;
    assert!(l.until(20_000, |l| l.ends[1].mux.app.got.len() == file.len()));
    let rate = file.len() as u64 * 1_000_000 / (l.us - began);
    println!("found in {} ms, {rate} bytes a second", began / 1000);
    // of the line's 11,520; random bytes, so 1.2% of them are escaped
    assert!(rate > 9_700, "{rate}");
    assert!(l.until(3_000, Line::both_closed));
    assert_eq!(l.ends[1].mux.app.got, file);
    assert_eq!(l.ends[0].mux.app.got, b"yes");
    for e in &l.ends {
        assert_eq!(e.mux.app.closed, [Closed::Done]);
        assert!(l.until_idle(e));
    }
}

impl Line {
    fn until_idle(&self, e: &End) -> bool {
        e.st.speed() == 9_600 && !e.st.looking()
    }
}

#[test]
fn a_noisy_line_loses_nothing_and_doubles_nothing() {
    for seed in 1..7 {
        let (there, back) = (picture(20_000), picture(9_000));
        let mut l = Line::new(
            End::new(0x1234_5678, there.clone(), true, back.len()),
            End::new(0x0BAD_CAFE, back.clone(), false, 0),
        );
        (l.hurt, l.seed) = (3_000, seed);
        assert!(
            l.until(90_000, |l| l.ends[1].mux.app.got.len() >= there.len()
                && l.ends[0].mux.app.got.len() >= back.len()),
            "{seed}"
        );
        assert_eq!(l.ends[1].mux.app.got, there, "{seed}");
        assert_eq!(l.ends[0].mux.app.got, back, "{seed}");
    }
}

#[test]
fn a_hand_between_them_for_two_seconds_is_ridden_out_and_for_good_is_told() {
    let file = picture(30_000);
    let mut l = Line::new(
        End::new(1, file.clone(), true, 0),
        End::new(2, vec![], false, 0),
    );
    assert!(l.until(9_000, |l| l.ends[1].mux.app.got.len() > 9_000));
    l.blocked = true;
    assert!(!l.until(2_000, Line::both_closed));
    l.blocked = false;
    assert!(l.until(9_000, |l| l.ends[1].mux.app.got.len() == file.len()));
    let mut l = Line::new(End::new(1, file, true, 0), End::new(2, vec![], false, 0));
    assert!(l.until(9_000, |l| l.ends[1].mux.app.got.len() > 9_000));
    l.blocked = true;
    assert!(l.until(13_000, Line::both_closed));
    for e in &l.ends {
        assert_eq!(e.mux.app.closed, [Closed::Lost]);
        assert_eq!(e.st.speed(), 9_600, "back where a link begins");
    }
}

#[test]
fn a_link_s_first_answer_lost_is_called_again() {
    let mut l = Line::new(
        End::new(1, picture(100), true, 0),
        End::new(2, vec![], false, 0),
    );
    assert!(l.until(3_000, |l| l.ends[1].st.speed() == 115_200));
    // the caller, back at the start, never heard it
    l.ends[0].st.stop();
    l.ends[0].st.beam((l.us / 1000) as u32);
    assert!(l.until(9_000, |l| l.ends[1].mux.app.got.len() == 100));
}

#[test]
fn two_that_beam_at_each_other_both_get_through() {
    let (a, b) = (picture(5_000), picture(4_000));
    let mut l = Line::new(
        End::new(0x51, a.clone(), true, 0),
        End::new(0xE2, b.clone(), true, 0),
    );
    for e in &mut l.ends {
        e.mux.app.only_gives = true;
    }
    assert!(l.until(15_000, |l| !l.ends[0].mux.app.got.is_empty()
        || !l.ends[1].mux.app.got.is_empty()));
    assert!(l.until(9_000, |l| l.ends.iter().all(|e| e.st.idle())));
    let k = usize::from(l.ends[0].mux.app.got.is_empty());
    let now = (l.us / 1000) as u32;
    l.ends[k].st.beam(now);
    assert!(l.until(15_000, |l| l.ends[1].mux.app.got.len() >= a.len()
        && l.ends[0].mux.app.got.len() >= b.len()));
    assert_eq!(l.ends[1].mux.app.got, a);
    assert_eq!(l.ends[0].mux.app.got, b);
}

#[test]
fn nobody_there_is_looked_for_until_stopped() {
    let mut l = Line::new(
        End::new(1, picture(10), true, 0),
        End::new(2, vec![], false, 0),
    );
    l.blocked = true;
    assert!(!l.until(10_000, |l| l.ends[1].mux.app.open));
    assert!(l.ends[0].st.looking());
    l.blocked = false;
    assert!(l.until(5_000, |l| l.ends[1].mux.app.got.len() == 10));
}

#[test]
fn noise_and_nonsense_never_stop_a_listener() {
    let mut e = End::new(9, vec![], false, 0);
    let mut seed = 99u32;
    let mut now = 0;
    for round in 0..3_000u32 {
        // whole frames of anything, to everyone and to its channel
        let n = (round % 40) as usize + 2;
        let mut raw: Vec<u8> = (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        if round % 2 == 0 {
            raw[0] = 0xFF;
            raw[1] = if round % 4 == 0 { 0x3F } else { 0x93 };
        }
        for b in wrap(&raw) {
            e.st.byte(now, b, &mut e.mux);
        }
        for _ in 0..12 {
            now += 1;
            e.st.run(now, &mut e.mux);
            while e.st.wire().is_some() {}
            e.st.sent(now, &mut e.mux);
        }
    }
    let mut l = Line::new(End::new(1, picture(10), true, 0), e);
    l.us = u64::from(now) * 1000;
    l.ends[0].st.stop();
    l.ends[0].st.beam(now);
    assert!(l.until(20_000, |l| l.ends[1].mux.app.got.ends_with(&picture(10))));
}

/// The whole chain: a file, the sender, the link, two ports, the server.
mod chain {
    use super::picture;
    use crate::port::pump;
    use crate::push::{Beam, Push, Told};
    use crate::{Mux, Station};
    use rp_bt::obex::{Dir, Entry, Event, Fail, Files, Name, NoFiles, Profile, Server};
    use rp_drv_pxa_uart::sir::Sir;
    use rp_hal_api::RegisterBus;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    /// A port as the PXA27x's behaves: its divisor, its 64-byte FIFOs, its
    /// light one way at a time.
    #[derive(Default)]
    struct Uart {
        lcr: u32,
        div: [u32; 2],
        isr: u32,
        ier: u32,
        tx: VecDeque<u8>,
        rx: VecDeque<u8>,
        /// The byte leaving, and when it has left (us).
        leaving: Option<(u8, u64)>,
        lost: u32,
    }

    #[derive(Clone, Default)]
    struct Port(Rc<RefCell<Uart>>);

    impl RegisterBus for Port {
        fn read32(&mut self, at: usize) -> u32 {
            let mut u = self.0.borrow_mut();
            match at {
                0x00 => u.rx.pop_front().map_or(0, u32::from),
                0x14 => {
                    u32::from(!u.rx.is_empty())
                        | u32::from(u.tx.len() <= 32) << 5
                        | u32::from(u.tx.is_empty() && u.leaving.is_none()) << 6
                }
                _ => 0,
            }
        }
        fn write32(&mut self, at: usize, v: u32) {
            let mut u = self.0.borrow_mut();
            match (at, u.lcr & 0x80 != 0) {
                (0x00, true) => u.div[0] = v,
                (0x04, true) => u.div[1] = v,
                (0x00, false) => {
                    assert!(u.tx.len() < 64, "the FIFO overrun");
                    u.tx.push_back(v as u8);
                }
                (0x04, false) => u.ier = v,
                (0x08, _) => {
                    u.tx.clear();
                    u.rx.clear();
                }
                (0x0C, _) => u.lcr = v,
                (0x20, _) => {
                    assert!(v & 3 != 3, "it would hear itself");
                    u.isr = v;
                }
                _ => {}
            }
        }
    }

    impl Uart {
        fn div(&self) -> u32 {
            self.div[0] | self.div[1] << 8
        }
        fn step(&mut self, us: u64) -> Option<u8> {
            let mut landed = None;
            if self.leaving.is_some_and(|(_, at)| us >= at) {
                landed = self.leaving.take().map(|(b, _)| b);
            }
            if self.leaving.is_none()
                && self.ier & 0x40 != 0
                && self.isr & 1 != 0
                && let Some(b) = self.tx.pop_front()
            {
                // ten bits at 14.7456 MHz / 16 / the divisor
                self.leaving = Some((b, us + u64::from(self.div()) * 10_000_000 / 921_600));
            }
            landed
        }
        fn hear(&mut self, b: u8, div: u32) {
            if self.ier & 0x40 == 0 || self.isr & 2 == 0 {
                return;
            }
            if self.rx.len() == 64 {
                self.lost += 1;
                return;
            }
            self.rx
                .push_back(if div == self.div() { b } else { b ^ 0x55 });
        }
    }

    /// One file kept in memory.
    #[derive(Default)]
    struct Kept {
        name: String,
        got: Vec<u8>,
        whole: bool,
    }

    impl Files for Kept {
        fn entry(&mut self, _: &Dir, _: u32) -> Option<Entry> {
            None
        }
        fn kind(&mut self, _: &Dir, _: &Name) -> Option<bool> {
            None
        }
        fn make_dir(&mut self, _: &Dir, _: &Name) -> Result<(), Fail> {
            Err(Fail::Io)
        }
        fn free(&mut self) -> u64 {
            1 << 20
        }
        fn create(&mut self, _: &Dir, n: &Name, _: Option<u32>) -> Result<(), Fail> {
            self.name = String::from_utf8(n.get().to_vec()).unwrap();
            self.got.clear();
            Ok(())
        }
        fn write(&mut self, b: &[u8]) -> Result<(), Fail> {
            self.got.extend_from_slice(b);
            Ok(())
        }
        fn finish(&mut self) -> Result<(), Fail> {
            self.whole = true;
            Ok(())
        }
        fn discard(&mut self) {
            self.got.clear();
        }
        fn open(&mut self, _: &Dir, _: &Name) -> Result<u32, Fail> {
            Err(Fail::Io)
        }
        fn read(&mut self, _: u32, _: &mut [u8]) -> Result<usize, Fail> {
            Err(Fail::Io)
        }
        fn remove(&mut self, _: &Dir, _: &Name) -> Result<(), Fail> {
            Err(Fail::Io)
        }
        fn rename(&mut self, _: &Dir, _: &Name, _: &Dir, _: &Name) -> Result<(), Fail> {
            Err(Fail::Io)
        }
        fn copy(&mut self, _: &Dir, _: &Name, _: &Dir, _: &Name) -> Result<(), Fail> {
            Err(Fail::Io)
        }
    }

    /// Beams `file`; the owner there answers `yes` after two seconds.
    /// What the sender was told, what was kept, how long it took (ms).
    fn beam(name: &str, file: &[u8], yes: bool) -> (Option<Told>, Kept, u64) {
        let (mut sa, mut sb) = (
            Server::new(Profile::Push, false, 1),
            Server::new(Profile::Push, false, 1),
        );
        let mut a = Mux::new(Beam::new(&mut sa, NoFiles));
        let mut b: Mux<Beam<'_, &[u8], _>> = Mux::new(Beam::new(&mut sb, Kept::default()));
        a.app.push = Some(Push::new(Name::new(name.as_bytes()).unwrap(), file));
        a.beams(true);
        let (mut la, mut lb) = (Station::new(77, b"Axim"), Station::new(88, b"Other"));
        la.beam(0);
        let (ua, ub) = (Port::default(), Port::default());
        let (mut pa, mut pb) = (Sir::new(ua.clone(), 9_600), Sir::new(ub.clone(), 9_600));
        let mut asked = None;
        for us in (0..60_000_000u64).step_by(20) {
            for (x, y) in [(&ua, &ub), (&ub, &ua)] {
                let (landed, div) = {
                    let mut x = x.0.borrow_mut();
                    (x.step(us), x.div())
                };
                if let Some(v) = landed {
                    y.0.borrow_mut().hear(v, div);
                }
            }
            if !us.is_multiple_of(2_000) {
                continue;
            }
            let now = (us / 1000) as u32;
            pump(&mut pa, &mut la, now, &mut a);
            pump(&mut pb, &mut lb, now, &mut b);
            if let Some(Event::Offer { name: n, len }) = b.app.event {
                b.app.event = None;
                assert_eq!((n.get(), len), (name.as_bytes(), Some(file.len() as u32)));
                asked = Some(us + 2_000_000);
            }
            if asked.is_some_and(|t| us >= t) {
                asked = None;
                b.app.decide(yes);
            }
            if a.app.closed.is_some() && la.idle() && lb.idle() {
                assert_eq!(ua.0.borrow().lost + ub.0.borrow().lost, 0);
                let told = a.app.push.as_ref().and_then(Push::told);
                return (told, b.app.files, us / 1000);
            }
        }
        panic!("never ended");
    }

    #[test]
    fn a_file_is_offered_taken_and_kept_under_its_name() {
        let file = picture(40_000);
        let (told, kept, ms) = beam("Caf\u{e9} photo.jpg", &file, true);
        println!("40,000 bytes in {ms} ms, two seconds of them the owner's");
        assert_eq!(told, Some(Told::Given));
        assert_eq!(kept.name, "Caf\u{e9} photo.jpg");
        assert!(kept.whole && kept.got == file);
        assert!(ms < 9_000, "{ms}");
    }

    #[test]
    fn a_no_is_told_and_nothing_is_kept() {
        let (told, kept, ms) = beam("note.txt", &picture(20_000), false);
        assert!(ms > 3_000, "not before the owner said so: {ms}");
        assert_eq!(told, Some(Told::Refused));
        assert!(!kept.whole && kept.got.is_empty());
    }

    #[test]
    fn the_smallest_and_the_longest_named_go_too() {
        for (name, n) in [
            ("a.vcf".to_string(), 0),
            ("b.vcf".into(), 1),
            ("n".repeat(250), 600),
        ] {
            let file = picture(n);
            let (told, kept, _) = beam(&name, &file, true);
            assert_eq!((told, kept.whole), (Some(Told::Given), true), "{name}");
            assert_eq!((kept.name, kept.got), (name, file));
        }
    }
}
