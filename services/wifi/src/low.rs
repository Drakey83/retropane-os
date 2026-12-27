//! Wi-Fi off on a low battery (Dell's driver: wireless.md "Wi-Fi off on a
//! low battery"). No I/O: the OS hands each battery reading in and does
//! what [`Guard::battery`] answers.
//!
//! Rule 0. Dell's driver refuses to power the radio on a low battery,
//! and that is all: a radio already on stays on until the battery dies,
//! and the user is told nothing. Ours turns a running radio off at
//! [`CUT_AT`] off the dock (the battery warning comes at 10%, so the user
//! has had the chance to dock first), says why, refuses a switch-on with
//! that reason, and gives the radio back by itself once the X51v is docked
//! or charged to [`BACK_AT`], but only if it was on when it was cut. The
//! gap between the two levels keeps a battery that reads 5% then 6% from
//! switching the radio on and off.

/// The level (percent, off the dock) at which the radio goes off.
pub const CUT_AT: u8 = 5;
/// The level from which the radio may come back without the dock.
pub const BACK_AT: u8 = 10;

/// What the OS does with the radio after a reading.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Do {
    /// Nothing changes.
    Nothing,
    /// Turn it off (the battery is low), and say why.
    Off,
    /// Turn it back on (it was on when it was cut).
    On,
}

/// The low battery's hold on the radio.
#[derive(Clone, Copy, Default, Debug)]
pub struct Guard {
    cut: bool,
    was_on: bool,
}

impl Guard {
    /// No hold (for a `static`).
    pub const NEW: Self = Self {
        cut: false,
        was_on: false,
    };

    /// A reading: the battery's `level` (percent), on the dock's power or
    /// not, and whether the radio is on now.
    pub fn battery(&mut self, level: u8, docked: bool, on: bool) -> Do {
        if !self.cut {
            if !docked && level <= CUT_AT {
                self.cut = true;
                self.was_on = on;
                if on {
                    return Do::Off;
                }
            }
            return Do::Nothing;
        }
        if docked || level >= BACK_AT {
            self.cut = false;
            if core::mem::take(&mut self.was_on) {
                return Do::On;
            }
        }
        Do::Nothing
    }

    /// Whether a switch-on may go ahead (`false` while the battery holds
    /// the radio off).
    #[must_use]
    pub const fn allows_on(&self) -> bool {
        !self.cut
    }

    /// The user turned the radio off while it was held: it doesn't come
    /// back by itself.
    pub fn forget(&mut self) {
        self.was_on = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_radio_goes_off_at_five_and_comes_back_on_the_dock() {
        let mut g = Guard::default();
        assert_eq!(g.battery(6, false, true), Do::Nothing);
        assert_eq!(g.battery(5, false, true), Do::Off);
        assert!(!g.allows_on());
        // the reading wobbles: no switching
        assert_eq!(g.battery(6, false, false), Do::Nothing);
        assert_eq!(g.battery(9, false, false), Do::Nothing);
        assert!(!g.allows_on());
        assert_eq!(g.battery(7, true, false), Do::On, "docked: back");
        assert!(g.allows_on());
        assert_eq!(g.battery(7, true, true), Do::Nothing);
    }

    #[test]
    fn charged_to_ten_off_the_dock_also_gives_it_back() {
        let mut g = Guard::default();
        assert_eq!(g.battery(4, false, true), Do::Off);
        assert_eq!(g.battery(10, false, false), Do::On);
    }

    #[test]
    fn a_radio_that_was_off_or_turned_off_stays_off() {
        let mut g = Guard::default();
        assert_eq!(g.battery(5, false, false), Do::Nothing);
        assert!(!g.allows_on(), "held all the same: no switch-on");
        assert_eq!(g.battery(50, true, false), Do::Nothing, "not turned on");
        assert!(g.allows_on());
        assert_eq!(g.battery(3, false, true), Do::Off);
        g.forget();
        assert_eq!(g.battery(20, true, false), Do::Nothing);
    }

    #[test]
    fn on_the_dock_a_low_battery_never_cuts() {
        let mut g = Guard::default();
        assert_eq!(g.battery(1, true, true), Do::Nothing);
        assert!(g.allows_on());
    }
}
