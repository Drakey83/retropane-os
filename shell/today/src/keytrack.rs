//! The buttons read off the loop (docs/hw/keypad.md, R1151): every
//! change the keypad controller saw, held for the loop with its own time.
//!
//! Found in the X51v's own logs: 14 of 120 runs lost one to four button
//! taps ("button taps missed between scans"). The controller remembers
//! only what is held now, so a tap pressed and let go inside one long pass
//! of the loop (an app opening takes ~450 ms) left no name behind.
//!
//! Rule 0: Windows Mobile gives the keypad an interrupt thread of its own,
//! Linux an interrupt handler and a work queue. Ours adds neither thread,
//! stack nor interrupt: the pen's thread, already looking at its line
//! every 5 ms while the loop is busy, reads one more register, and the
//! bitmaps only when the controller says a key moved. No key can be down
//! and up again within 5 ms, so none is lost however long the loop takes,
//! and a held button's times are its own, not the loop's.

use rp_drv_pxa_keypad::{Keypad, Pressed, Scan};
use rp_hal_api::RegisterBus;

/// Changes held for the loop: eight quick taps, over a second of them.
pub const ROOM: usize = 16;

/// One look at the controller. With `moved`, one register read (the latch),
/// and nothing more unless it says a key moved; without, what is held is read
/// whatever the latch says.
pub fn look<B: RegisterBus>(k: &mut Keypad<B>, moved: bool) -> Option<Scan> {
    if !moved {
        return Some(k.scan());
    }
    k.acknowledge().then(|| Scan {
        activity: true,
        ..k.scan()
    })
}

/// [`look`], what it read given to `keep` before this returns: whoever
/// guards `k` guards the order too. Whether anything was read.
pub fn look_into<B: RegisterBus>(k: &mut Keypad<B>, moved: bool, keep: impl FnOnce(Scan)) -> bool {
    look(k, moved).map(keep).is_some()
}

/// The held set after a change, and when it was seen (ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    /// What the controller said, its latch with it.
    pub scan: Scan,
    /// When (OS-timer ticks).
    pub at: u32,
}

/// The changes the loop hasn't had yet, oldest first.
#[derive(Clone, Copy)]
pub struct Track {
    last: Pressed,
    items: [Change; ROOM],
    head: usize,
    len: usize,
    over: u32,
}

impl Default for Track {
    fn default() -> Self {
        Self::new()
    }
}

impl Track {
    /// Nothing held, nothing waiting.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last: Pressed::NONE,
            items: [Change {
                scan: Scan {
                    held: Pressed::NONE,
                    activity: false,
                },
                at: 0,
            }; ROOM],
            head: 0,
            len: 0,
            over: 0,
        }
    }

    /// One look at the controller. A look that changed nothing is not
    /// kept. With no room left the newest change gives way to this one, so
    /// what is held at the end is always right; it is counted.
    pub fn look(&mut self, scan: Scan, at: u32) {
        if scan.held == self.last && !scan.activity {
            return;
        }
        self.last = scan.held;
        if self.len == ROOM {
            self.over = self.over.saturating_add(1);
            self.len -= 1;
        }
        self.items[(self.head + self.len) % ROOM] = Change { scan, at };
        self.len += 1;
    }

    /// The oldest change waiting.
    pub fn oldest(&mut self) -> Option<Change> {
        if self.len == 0 {
            return None;
        }
        let c = self.items[self.head];
        self.head = (self.head + 1) % ROOM;
        self.len -= 1;
        Some(c)
    }

    /// Changes waiting.
    #[must_use]
    pub const fn waiting(&self) -> usize {
        self.len
    }

    /// What is held as of the last look, once every change is taken.
    #[must_use]
    pub const fn held(&self) -> Pressed {
        self.last
    }

    /// Changes that gave way for want of room.
    #[must_use]
    pub const fn over(&self) -> u32 {
        self.over
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_drv_pxa_keypad::Button;
    use rp_drv_pxa_keypad::keys::{Keys, Kind, Timing};
    use std::vec::Vec;

    fn scan(held: &[Button], activity: bool) -> Scan {
        Scan {
            held: held.iter().fold(Pressed::NONE, |p, &b| p.with(b)),
            activity,
        }
    }

    fn events(k: &mut Keys, t: &mut Track) -> Vec<(Button, Kind)> {
        let mut out = Vec::new();
        while let Some(c) = t.oldest() {
            k.update(c.at, c.scan, &mut |e| out.push((e.button, e.kind)));
        }
        out
    }

    /// The bug: two taps inside one long pass of the loop.
    #[test]
    fn taps_inside_a_long_pass_all_arrive() {
        // as it was: the loop's one look after the pass finds nothing held
        let mut k = Keys::new(Timing::DEFAULT);
        let mut n = 0;
        k.update(450, scan(&[], true), &mut |_| n += 1);
        assert_eq!((n, k.missed()), (0, 1), "lost, its button unknown");

        // as it is: a look every 5 ms, the changes kept
        let mut k = Keys::new(Timing::DEFAULT);
        let mut t = Track::new();
        for at in (0..450).step_by(5) {
            let held: &[Button] = match at {
                100..160 => &[Button::Down],
                300..340 => &[Button::Enter],
                _ => &[],
            };
            let moved = matches!(at, 100 | 160 | 300 | 340);
            t.look(scan(held, moved), at);
        }
        let up = Kind::Up { after_hold: false };
        assert_eq!(
            events(&mut k, &mut t),
            [
                (Button::Down, Kind::Down),
                (Button::Down, up),
                (Button::Enter, Kind::Down),
                (Button::Enter, up)
            ]
        );
        assert_eq!((k.missed(), t.over()), (0, 0));
    }

    /// A quick tap during a long pass is a tap, not a press and hold: its
    /// times are the button's, not the loop's.
    #[test]
    fn a_late_loop_never_turns_a_tap_into_a_hold() {
        let mut k = Keys::new(Timing::DEFAULT);
        let mut t = Track::new();
        t.look(scan(&[Button::Calendar], true), 10);
        t.look(scan(&[], true), 90);
        assert_eq!(
            events(&mut k, &mut t),
            [
                (Button::Calendar, Kind::Down),
                (Button::Calendar, Kind::Up { after_hold: false })
            ]
        );
    }

    #[test]
    fn quiet_looks_are_not_kept() {
        let mut t = Track::new();
        for at in 0..1000 {
            t.look(scan(&[], false), at);
        }
        assert_eq!(t.waiting(), 0);
        t.look(scan(&[Button::Up], true), 1000);
        t.look(scan(&[Button::Up], false), 1005);
        assert_eq!(
            (t.waiting(), t.held()),
            (1, scan(&[Button::Up], false).held)
        );
    }

    /// The latch alone (a key moved and moved back between two looks) is
    /// passed on, so the count of misses still says so.
    #[test]
    fn a_move_no_look_caught_is_still_counted() {
        let mut k = Keys::new(Timing::DEFAULT);
        let mut t = Track::new();
        t.look(scan(&[], true), 5);
        assert!(events(&mut k, &mut t).is_empty());
        assert_eq!(k.missed(), 1);
    }

    /// Past its room, what is held at the end is still right.
    #[test]
    fn full_the_last_state_still_holds() {
        let mut k = Keys::new(Timing::DEFAULT);
        let mut t = Track::new();
        for at in 0..41u32 {
            let held: &[Button] = if at % 2 == 0 { &[Button::Up] } else { &[] };
            t.look(scan(held, true), at);
        }
        assert_eq!((t.waiting(), t.over()), (ROOM, 41 - ROOM as u32));
        let ev = events(&mut k, &mut t);
        assert_eq!(
            ev.last(),
            Some(&(Button::Up, Kind::Down)),
            "held at the end"
        );
    }

    /// The controller as the manual and the emulator have it: the held set
    /// in the bitmaps, a latch set by every move and cleared by reading KPC.
    #[derive(Clone, Default)]
    struct Pad(std::rc::Rc<core::cell::Cell<(Pressed, bool)>>);

    impl Pad {
        fn hold(&self, held: &[Button]) {
            self.0.set((scan(held, false).held, true));
        }
    }

    impl RegisterBus for Pad {
        fn read32(&mut self, offset: usize) -> u32 {
            use rp_drv_pxa_keypad::reg;
            let (held, latch) = self.0.get();
            if offset == reg::KPC {
                self.0.set((held, false));
                return u32::from(latch) << 22;
            }
            let pair = reg::KPASMKP.iter().position(|&r| r == offset);
            Button::ALL
                .iter()
                .filter(|&&b| held.contains(b))
                .map(|b| b.position())
                .filter(|&(_, col)| pair == Some(usize::from(col / 2)))
                .fold(0, |v, (row, col)| {
                    v | 1 << (u32::from(row) + if col % 2 == 1 { 16 } else { 0 })
                })
        }

        fn write32(&mut self, _: usize, _: u32) {}
    }

    type Heard = Vec<(u32, Button, Kind)>;

    /// The loop's passes over `moves` (ms, what is held from then), `long`
    /// one pass's start and end, the rest 20 ms apart and at once on a move
    /// (its interrupt wakes a sleeping loop). `thread`: the pen's thread
    /// looks every 5 ms of a pass; without it, the OS as it was: one scan a
    /// pass. What was heard, the taps missed, the thread's looks.
    fn play(
        moves: &[(u32, &[Button])],
        long: (u32, u32),
        end: u32,
        thread: bool,
    ) -> (Heard, u32, u32) {
        let pad = Pad::default();
        let mut kp = Keypad::new(pad.clone());
        let mut keys = Keys::new(Timing::DEFAULT);
        let mut track = Track::new();
        let (mut heard, mut looks) = (Vec::new(), 0);
        for now in 0..end {
            let moved = moves.iter().find(|m| m.0 == now);
            if let Some(&(_, held)) = moved {
                pad.hold(held);
            }
            if now > long.0 && now < long.1 {
                if thread && (now - long.0).is_multiple_of(5) {
                    looks += 1;
                    if let Some(s) = look(&mut kp, true) {
                        track.look(s, now);
                    }
                }
                continue;
            }
            if moved.is_none() && now % 20 != 0 && now != long.1 {
                continue;
            }
            if thread {
                track.look(look(&mut kp, false).expect("always read"), now);
                while let Some(c) = track.oldest() {
                    keys.update(c.at, c.scan, &mut |e| heard.push((c.at, e.button, e.kind)));
                }
                let held = Scan {
                    held: track.held(),
                    activity: false,
                };
                keys.update(now, held, &mut |e| heard.push((now, e.button, e.kind)));
            } else {
                keys.update(now, kp.scan(), &mut |e| {
                    heard.push((now, e.button, e.kind));
                });
            }
        }
        (heard, keys.missed(), looks)
    }

    /// The owner's case: a button tapped while an app opens (450 ms).
    #[test]
    fn a_tap_while_an_app_opens_was_lost_and_now_arrives() {
        let tap: &[(u32, &[Button])] = &[(200, &[Button::Down]), (270, &[])];
        let (heard, missed, _) = play(tap, (100, 550), 1000, false);
        assert_eq!((heard, missed), (Vec::new(), 1), "as it was: lost");
        let (heard, missed, looks) = play(tap, (100, 550), 1000, true);
        assert_eq!(
            heard,
            [
                (200, Button::Down, Kind::Down),
                (270, Button::Down, Kind::Up { after_hold: false })
            ]
        );
        assert_eq!((missed, looks), (0, 89));
    }

    /// A held button, its repeats and a press and hold: the same events at
    /// the same times as before, across a long pass too.
    #[test]
    fn a_held_button_is_as_it_was() {
        for b in [Button::Down, Button::Enter, Button::Calendar, Button::Home] {
            let held: &[Button] = &[b];
            let moves: &[(u32, &[Button])] = &[(107, held), (2313, &[]), (2401, held), (2466, &[])];
            for long in [(0, 0), (900, 1350), (400, 850)] {
                let was = play(moves, long, 3000, false);
                let is = play(moves, long, 3000, true);
                assert_eq!((&was.0, was.1), (&is.0, is.1), "{b:?} {long:?}");
                assert!(was.0.len() >= 4);
            }
        }
    }

    /// Down as a game starts, let go inside it, the game's own reads taking
    /// the latch: up on the loop's first look after, not stuck repeating.
    #[test]
    fn a_button_let_go_inside_a_game_is_seen_up() {
        let pad = Pad::default();
        let mut kp = Keypad::new(pad.clone());
        let mut t = Track::new();
        pad.hold(&[Button::Down]);
        t.look(look(&mut kp, false).expect("read"), 0);
        pad.hold(&[]);
        let _ = Keypad::new(pad).scan(); // the game's
        assert_eq!(look(&mut kp, true), None, "the latch says nothing");
        t.look(look(&mut kp, false).expect("read"), 9000);
        assert_eq!((t.held(), t.waiting()), (Pressed::NONE, 2));
    }

    /// The thread's look with no key moved is one register read.
    #[test]
    fn a_quiet_look_reads_one_register() {
        let mut kp = Keypad::new(rp_hal_mock::MockBus::new());
        assert_eq!(look(&mut kp, true), None);
        assert_eq!(kp.into_inner().log().len(), 1);
    }

    /// The coordinator's case: the thread's look between the loop's read and
    /// its queueing made two presses of one. Read and queued as one step,
    /// whichever goes first, it is one.
    #[test]
    fn a_look_between_the_loops_two_halves_is_one_press() {
        let downs = |t: &mut Track, kp: &mut Keypad<Pad>, keys: &mut Keys| {
            t.look(look(kp, false).expect("read"), 20);
            events(keys, t)
                .into_iter()
                .filter(|e| e.1 == Kind::Down)
                .count()
        };
        let pad = Pad::default();
        let mut kp = Keypad::new(pad.clone());
        // in halves: read, the thread's look, queued
        let (mut t, mut keys) = (Track::new(), Keys::new(Timing::DEFAULT));
        pad.0.set((Pressed::NONE, true));
        let old = look(&mut kp, false).expect("read");
        pad.hold(&[Button::Enter]);
        t.look(look(&mut kp, true).expect("moved"), 10);
        t.look(old, 10);
        assert_eq!(downs(&mut t, &mut kp, &mut keys), 2, "the fault");
        // as one step, the press before it or after it
        for first in [true, false] {
            let (mut t, mut keys) = (Track::new(), Keys::new(Timing::DEFAULT));
            pad.0.set((Pressed::NONE, true));
            for k in 0..2 {
                if (k == 0) == first {
                    pad.hold(&[Button::Enter]);
                    look_into(&mut kp, true, |s| t.look(s, 10));
                } else {
                    look_into(&mut kp, false, |s| t.look(s, 10));
                }
            }
            assert_eq!(downs(&mut t, &mut kp, &mut keys), 1, "{first}");
        }
    }

    /// Two keys at once, overlapping, and all of them in one long pass: each
    /// pressed and let go once, in order; outside one, as it was.
    #[test]
    fn two_keys_at_once() {
        use Button::{Down, Right};
        let moves: &[(u32, &[Button])] = &[
            (120, &[Right]),
            (180, &[Right, Down]),
            (240, &[Down]),
            (300, &[]),
        ];
        let (was, is) = (
            play(moves, (0, 0), 900, false),
            play(moves, (0, 0), 900, true),
        );
        assert_eq!((was.0, was.1), (is.0, is.1));
        let up = Kind::Up { after_hold: false };
        let (heard, missed, _) = play(moves, (100, 550), 900, true);
        assert_eq!(
            heard,
            [
                (120, Right, Kind::Down),
                (180, Down, Kind::Down),
                (240, Right, up),
                (300, Down, up)
            ]
        );
        assert_eq!(missed, 0);
    }

    /// The queue run over by any run of changes: what is held at the end is
    /// what the loop has, every button that went down and isn't held came
    /// up, and what gave way is counted.
    #[test]
    fn run_over_no_release_is_lost() {
        let mut seed = 7u32;
        for n in 1..200u32 {
            let (mut k, mut t) = (Keys::new(Timing::DEFAULT), Track::new());
            let mut held = Pressed::NONE;
            for at in 0..n {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                held = Button::ALL
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| seed >> (i + 12) & 1 != 0)
                    .fold(Pressed::NONE, |p, (_, &b)| p.with(b));
                t.look(
                    Scan {
                        held,
                        activity: true,
                    },
                    at,
                );
            }
            assert_eq!(t.over(), n.saturating_sub(ROOM as u32));
            let ev = events(&mut k, &mut t);
            for b in Button::ALL {
                let last = ev.iter().rfind(|e| e.0 == b).map(|e| e.1);
                let down = matches!(last, Some(Kind::Down | Kind::Repeat | Kind::Hold));
                assert_eq!(down, held.contains(b), "{b:?} after {n}");
            }
        }
    }
}
