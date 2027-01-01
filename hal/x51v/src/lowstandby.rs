//! The way into standby (`PWRMODE` 2) from the running clock and back, on a
//! voltage Intel gives for it (ADR-0031, the amendment of 2026-12-27).
//! **Proposed: not run on the X51v, in no kit, called by `rp-power` alone.**
//!
//! In standby the pins hold their `PGSR` levels until `PSSR`'s PH is cleared
//! at the wake. Dell's system never goes there and leaves the voltage pins'
//! levels at zero, his 1,050 mV, which his sleep has before it anyway. Ours
//! goes from his 208 MHz and 1,163 mV, inside Intel's 1,045 to 1,210 mV with
//! room on both sides, so the levels are made that code first.

use rp_hal_pxa27x::standby::{Refused, Woke, voltage_code};

/// The voltage pins' bits in `PGSR0` (GPIO3, GPIO4) and `PGSR1` (GPIO38).
pub const BITS: [u32; 2] = [1 << 3 | 1 << 4, 1 << 6];
/// Their levels at [`crate::lowvolt::LOW`]: GPIO38 alone high.
pub const LEVELS: [u32; 2] = [0, 1 << 6];

/// What is about to be done, for the card's log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The pins' levels asleep are written.
    Levels,
    /// The voltage goes down.
    Volts,
    /// Standby, this long at most (s).
    Asleep(u32),
    /// Awake.
    Awake,
    /// The voltage goes back up.
    Up,
}

/// Why there was no standby. Everything is as it was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// The three pins aren't plain outputs.
    Pins,
    /// The levels asleep didn't read back (what they read).
    Levels([u32; 2]),
    /// The voltage didn't go down.
    Volts,
    /// The standby itself was refused.
    Standby(Refused),
}

/// The X51v, or a test's.
pub trait Board {
    /// Whether the voltage's pins are plain outputs.
    fn pins_plain(&self) -> bool;
    /// `PGSR0` or `PGSR1`.
    fn asleep(&self, word: usize) -> u32;
    /// The same, written.
    fn put_asleep(&mut self, word: usize, value: u32);
    /// The step's line, on the card before this returns.
    fn say(&mut self, step: Step);
    /// 208 MHz with the turbo off, then its voltage, read back.
    fn down(&mut self) -> bool;
    /// The voltage, its settle, then the clock; whether both are as found.
    /// The clock stays slow when the pins won't come up.
    fn up(&mut self) -> bool;
    /// Standby; `PSSR` PH is cleared before this returns.
    fn enter(&mut self, seconds: u32, button: bool, asleep: [u32; 2]) -> Result<Woke, Refused>;
}

/// One trip. `seconds` none: everything but the standby (the run's first
/// part). The wake, if there was one, and whether the voltage and the clock
/// came back.
///
/// # Errors
/// [`No`]; with it, too, whether they came back.
pub fn trip(
    b: &mut impl Board,
    seconds: Option<u32>,
    button: bool,
) -> (Result<Option<Woke>, No>, bool) {
    if !b.pins_plain() {
        return (Err(No::Pins), true);
    }
    let found = [b.asleep(0), b.asleep(1)];
    let want = [0, 1].map(|w| found[w] & !BITS[w] | LEVELS[w]);
    b.say(Step::Levels);
    for (w, v) in want.into_iter().enumerate() {
        b.put_asleep(w, v);
    }
    let got = [b.asleep(0), b.asleep(1)];
    if got != want {
        levels_back(b, found);
        return (Err(No::Levels(got)), true);
    }
    b.say(Step::Volts);
    if !b.down() {
        // (it puts back what it did itself; once more costs nothing)
        let up = b.up();
        levels_back(b, found);
        return (Err(No::Volts), up);
    }
    let woke = match seconds {
        None => Ok(None),
        Some(s) => {
            b.say(Step::Asleep(s));
            let w = b.enter(s, button, got).map(Some).map_err(No::Standby);
            b.say(Step::Awake);
            w
        }
    };
    // PH is off again: the levels asleep hold nothing now
    levels_back(b, found);
    b.say(Step::Up);
    let up = b.up();
    (woke, up)
}

fn levels_back(b: &mut impl Board, found: [u32; 2]) {
    for (w, v) in found.into_iter().enumerate() {
        b.put_asleep(w, v);
    }
}

const _: () = assert!(
    voltage_code([LEVELS[0], LEVELS[1], 0, 0]) == crate::lowvolt::LOW.0 as u32,
    "the levels asleep are the voltage's the standby is entered at"
);

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use rp_hal_pxa27x::standby::fit;
    use std::vec::Vec;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Did {
        Say(Step),
        Put(usize, u32),
        Down,
        Enter,
        Up,
    }

    /// The board, which fails the test at the first moment that would hurt.
    struct Fake {
        plain: bool,
        pgsr: [u32; 2],
        stuck_word: Option<usize>,
        low: bool,
        goes_down: bool,
        comes_up: bool,
        did: Vec<Did>,
    }

    fn fake() -> Fake {
        Fake {
            plain: true,
            pgsr: [0x0000_0002, 0x0000_0800],
            stuck_word: None,
            low: false,
            goes_down: true,
            comes_up: true,
            did: Vec::new(),
        }
    }

    impl Board for Fake {
        fn pins_plain(&self) -> bool {
            self.plain
        }
        fn asleep(&self, word: usize) -> u32 {
            self.pgsr[word]
        }
        fn put_asleep(&mut self, word: usize, value: u32) {
            self.did.push(Did::Put(word, value));
            if self.stuck_word != Some(word) {
                self.pgsr[word] = value;
            }
        }
        fn say(&mut self, step: Step) {
            self.did.push(Did::Say(step));
        }
        fn down(&mut self) -> bool {
            assert_eq!(
                self.did.last(),
                Some(&Did::Say(Step::Volts)),
                "a line on the card first"
            );
            assert_eq!(
                self.pgsr[1] & BITS[1],
                LEVELS[1],
                "the levels asleep before the voltage"
            );
            self.did.push(Did::Down);
            self.low = self.goes_down;
            self.goes_down
        }
        fn up(&mut self) -> bool {
            self.did.push(Did::Up);
            self.low &= !self.comes_up;
            self.comes_up
        }
        fn enter(&mut self, s: u32, _: bool, asleep: [u32; 2]) -> Result<Woke, Refused> {
            assert!(self.low, "standby at the full voltage");
            assert!(matches!(self.did.last(), Some(Did::Say(Step::Asleep(_)))));
            fit(208_000, 0b100, voltage_code([asleep[0], asleep[1], 0, 0]))?;
            self.did.push(Did::Enter);
            Ok(Woke {
                seconds: s,
                ticks: 0,
                edges: 0,
                pssr: 0x18,
                by_alarm: true,
                before: [0; 6],
                after: [0; 6],
            })
        }
    }

    #[test]
    fn the_whole_trip_in_its_order_and_back_as_found() {
        let mut b = fake();
        let found = b.pgsr;
        let (woke, up) = trip(&mut b, Some(3), false);
        assert_eq!(woke.unwrap().unwrap().seconds, 3);
        assert!(up && !b.low);
        assert_eq!(b.pgsr, found);
        assert_eq!(
            b.did,
            [
                Did::Say(Step::Levels),
                Did::Put(0, 0x2),
                Did::Put(1, 0x840),
                Did::Say(Step::Volts),
                Did::Down,
                Did::Say(Step::Asleep(3)),
                Did::Enter,
                Did::Say(Step::Awake),
                Did::Put(0, 0x2),
                Did::Put(1, 0x800),
                Did::Say(Step::Up),
                Did::Up,
            ]
        );
    }

    #[test]
    fn only_the_three_pins_bits_are_changed() {
        let mut b = fake();
        b.pgsr = [u32::MAX, u32::MAX];
        let _ = trip(&mut b, None, false);
        assert_eq!(b.did[1], Did::Put(0, !BITS[0]));
        assert_eq!(b.did[2], Did::Put(1, u32::MAX));
        assert_eq!(b.pgsr, [u32::MAX; 2]);
    }

    #[test]
    fn the_first_part_never_sleeps() {
        let mut b = fake();
        assert_eq!(trip(&mut b, None, false), (Ok(None), true));
        assert!(!b.did.contains(&Did::Enter) && b.did.contains(&Did::Down));
    }

    #[test]
    fn a_level_that_does_not_take_ends_it_at_the_full_voltage() {
        let mut b = fake();
        b.stuck_word = Some(1);
        let (r, up) = trip(&mut b, Some(3), false);
        assert_eq!((r, up), (Err(No::Levels([2, 0x800])), true));
        assert!(!b.did.contains(&Did::Down) && !b.did.contains(&Did::Enter));
    }

    #[test]
    fn pins_that_are_not_plain_outputs_are_left_alone() {
        let mut b = fake();
        b.plain = false;
        assert_eq!(trip(&mut b, Some(3), false), (Err(No::Pins), true));
        assert!(b.did.is_empty());
    }

    #[test]
    fn a_voltage_that_stays_up_means_no_standby() {
        let mut b = fake();
        b.goes_down = false;
        let found = b.pgsr;
        let (r, up) = trip(&mut b, Some(3), false);
        assert_eq!((r, up), (Err(No::Volts), true));
        assert!(!b.did.contains(&Did::Enter));
        assert_eq!(b.pgsr, found);
    }

    #[test]
    fn a_voltage_that_will_not_come_up_is_told() {
        let mut b = fake();
        b.comes_up = false;
        let (r, up) = trip(&mut b, Some(3), false);
        assert!(r.is_ok() && !up);
    }

    /// The check above bites: the levels after the voltage is caught.
    #[test]
    #[should_panic(expected = "the levels asleep before the voltage")]
    fn the_voltage_before_the_levels_is_caught() {
        let mut b = fake();
        b.say(Step::Volts);
        let _ = b.down();
    }
}
