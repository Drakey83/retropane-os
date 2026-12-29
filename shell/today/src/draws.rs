//! The whole OS's battery current, state by state (R659): the order of the
//! run and what it keeps, for a build made for it (`RP_DRAW_RUN`).
//!
//! Rule 0. `rp-wmstates` (and the textbook) reads a meter for a fixed time
//! and writes down what it was told to measure. Ours says beside every
//! figure what the hardware was doing while it was read (the clock, the
//! voltage pins, how long the chip slept), so a saving that never came on
//! can't pass for one that saves nothing; and the first state comes again at
//! the end, so a drift shows.

/// The light a state wants, of 1000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// The standby clock up, its light and the light's driver off.
    Off,
    /// Today up, as many counts of 216 as Windows Mobile's own figure was read at.
    Of216(u32),
}

/// One state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    /// Its name in the log.
    pub name: &'static str,
    /// The light.
    pub light: Light,
    /// The USB cable in (every other state: out).
    pub cable: bool,
    /// Dell's voltage for 208 MHz.
    pub volts: bool,
    /// The 2700G's memory asleep while the loop sleeps.
    pub memory: bool,
    /// The board's USB power off.
    pub usb_off: bool,
}

const PLAIN: State = State {
    name: "light off, the USB cable out",
    light: Light::Off,
    cable: false,
    volts: false,
    memory: false,
    usb_off: false,
};

/// The run.
pub const STATES: [State; 9] = [
    State {
        name: "light off, the USB cable in",
        cable: true,
        ..PLAIN
    },
    PLAIN,
    State {
        name: "light at 137 of 216",
        light: Light::Of216(137),
        ..PLAIN
    },
    State {
        name: "light at 103 of 216",
        light: Light::Of216(103),
        ..PLAIN
    },
    State {
        name: "light off, Dell's voltage for 208 MHz",
        volts: true,
        ..PLAIN
    },
    State {
        name: "light off, the 2700G's memory asleep",
        memory: true,
        ..PLAIN
    },
    State {
        name: "light off, the board's USB power off",
        usb_off: true,
        ..PLAIN
    },
    State {
        name: "light off, all three together",
        volts: true,
        memory: true,
        usb_off: true,
        ..PLAIN
    },
    State {
        name: "light off again, nothing else",
        ..PLAIN
    },
];

/// A state's readings start this long after it: the voltage goes down 2 s
/// after the last card write, and the meter holds its figure for a while.
pub const SETTLE_MS: u64 = 15_000;
/// Then read this long, a reading every [`EVERY_MS`].
pub const READ_MS: u64 = 24_000;
/// Between two readings.
pub const EVERY_MS: u64 = 2_000;
/// Under this the run ends: a figure isn't worth a flat battery.
pub const FLOOR_MV: u32 = 3_550;
/// A state with fewer readings than this gives no figure.
const FEWEST: u32 = 5;
/// The longest wait for the dock's power to go, and for the cable to come
/// out; then the run ends.
pub const WAIT_MS: u64 = 180_000;
/// The longest the whole run can take, whatever is or isn't done by hand.
pub const LONGEST_MS: u64 = 2 * WAIT_MS + STATES.len() as u64 * (SETTLE_MS + READ_MS + 1_000);

/// What the hardware did as a reading was taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Doing {
    /// The voltage pins' code.
    pub pins: u8,
    /// The core's clock.
    pub mhz: u32,
    /// The 2700G's time asleep so far, ms.
    pub chip_ms: u32,
    /// The board's USB power switched off by the run.
    pub usb_off: bool,
}

/// A state's figures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Figures {
    /// Readings.
    pub n: u32,
    /// Their sum, lowest and highest, mA.
    pub sum: u32,
    /// Lowest.
    pub low: u32,
    /// Highest.
    pub high: u32,
    /// Readings with the voltage pins at `100`.
    pub volts: u32,
    /// Readings at 208 MHz or slower.
    pub slow: u32,
    /// Readings with the board's USB power off.
    pub usb: u32,
    /// The 2700G asleep when it began and at the last reading, ms.
    pub chip: (u32, u32),
}

impl Figures {
    /// The mean, mA.
    #[must_use]
    pub fn mean(&self) -> u32 {
        (self.sum + self.n / 2).checked_div(self.n).unwrap_or(0)
    }
}

/// Whether a state's savings were on while it was read, and only its own:
/// `f` its figures, `low_volts` whether the run may lower the voltage. The
/// standby clock is up in every state with the light off: 208 MHz there.
#[must_use]
pub fn as_asked(s: &State, low_volts: bool, f: &Figures) -> bool {
    let most = f.n - f.n / 5;
    let chip = f.chip.1.wrapping_sub(f.chip.0);
    let read = f.n.saturating_sub(1) * EVERY_MS as u32;
    f.n >= FEWEST
        && (s.light != Light::Off || f.slow >= most)
        && if s.usb_off { f.usb == f.n } else { f.usb == 0 }
        && if s.volts && low_volts {
            f.volts >= most
        } else {
            f.volts == 0
        }
        && if s.memory {
            chip >= read / 2
        } else {
            chip == 0
        }
}

/// What a step has to say or do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// A state begins (its number).
    Begin(usize),
    /// A state is over.
    Done(usize, Figures),
    /// A state passed by: its cable was not as it needs it, or it is the
    /// voltage's alone and the run may not lower it.
    Passed(usize),
    /// The cable is to come out: the light is on to say so.
    Lift,
    /// The run is over; whether it came to its last state.
    Over(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Not asked for yet.
    Idle,
    /// For the dock's power to go, since then.
    Dock(u64),
    /// For the cable to come out, since then.
    Cable(u64),
    /// In state `at`, since then.
    In(usize, u64),
    Over,
}

/// The run's place.
#[derive(Clone, Copy, Debug)]
pub struct Run {
    phase: Phase,
    next: usize,
    got: Figures,
    low_mv: bool,
    low_volts: bool,
}

impl Default for Run {
    fn default() -> Self {
        Self::new()
    }
}

impl Run {
    /// Not started: it does nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: Phase::Idle,
            next: 0,
            got: Figures {
                n: 0,
                sum: 0,
                low: 0,
                high: 0,
                volts: 0,
                slow: 0,
                usb: 0,
                chip: (0, 0),
            },
            low_mv: false,
            low_volts: false,
        }
    }

    /// Begins at `now`; `low_volts`: whether it may lower the core's voltage.
    /// Without it the voltage's own state is passed by, and the last saving
    /// state has the two others only. A run already begun goes on as it is.
    pub fn start(&mut self, now: u64, low_volts: bool) {
        if self.phase == Phase::Idle {
            (self.phase, self.low_volts) = (Phase::Dock(now), low_volts);
        }
    }

    /// Whether it may lower the voltage.
    #[must_use]
    pub const fn low_volts(&self) -> bool {
        self.low_volts
    }

    /// Whether it has come to its end, whole or cut short.
    #[must_use]
    pub const fn over(&self) -> bool {
        matches!(self.phase, Phase::Over)
    }

    /// Whether it is under way.
    #[must_use]
    pub const fn on(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Over)
    }

    /// Whether the voltage is to be low now.
    #[must_use]
    pub fn volts(&self) -> bool {
        self.low_volts && self.state().is_some_and(|s| s.volts)
    }

    /// The state it is in.
    #[must_use]
    pub const fn state(&self) -> Option<&'static State> {
        match self.phase {
            Phase::In(k, _) => Some(&STATES[k]),
            _ => None,
        }
    }

    /// Whether it waits for the cable to come out (the light on to say so).
    #[must_use]
    pub const fn lifting(&self) -> bool {
        matches!(self.phase, Phase::Cable(_))
    }

    /// Whether a reading at `now` counts.
    #[must_use]
    pub const fn reads(&self, now: u64) -> bool {
        match self.phase {
            Phase::In(_, since) => now >= since + SETTLE_MS,
            _ => false,
        }
    }

    /// One reading at `now` (`mv`, `ma`), with what the hardware did.
    pub fn reading(&mut self, now: u64, mv: u32, ma: u32, d: Doing) {
        self.low_mv |= mv < FLOOR_MV;
        if !self.reads(now) || ma == 0 {
            return;
        }
        let f = &mut self.got;
        if f.n == 0 {
            (f.low, f.high, f.chip.0) = (ma, ma, d.chip_ms);
        }
        f.n += 1;
        f.sum += ma;
        f.low = f.low.min(ma);
        f.high = f.high.max(ma);
        f.volts += u32::from(d.pins == 0b100);
        f.slow += u32::from(d.mhz <= 208);
        f.usb += u32::from(d.usb_off);
        f.chip.1 = d.chip_ms;
    }

    /// One pass at `now`: `power` whether the dock's power is in, `cable`
    /// whether the PC is on the cable.
    pub fn step(&mut self, now: u64, power: bool, cable: bool) -> Option<Said> {
        match self.phase {
            Phase::Idle | Phase::Over => None,
            Phase::Dock(since) if power && now < since + WAIT_MS => None,
            Phase::Cable(since) if now >= since + WAIT_MS => {
                self.phase = Phase::Over;
                Some(Said::Over(false))
            }
            _ if power || self.low_mv => {
                self.phase = Phase::Over;
                Some(Said::Over(false))
            }
            Phase::Dock(_) | Phase::Cable(_) => {
                let Some(s) = STATES.get(self.next) else {
                    self.phase = Phase::Over;
                    return Some(Said::Over(true));
                };
                if s.volts && !s.memory && !self.low_volts {
                    self.next += 1;
                    return Some(Said::Passed(self.next - 1));
                }
                if s.cable == cable {
                    self.got = Figures::default();
                    self.phase = Phase::In(self.next, now);
                    return Some(Said::Begin(self.next));
                }
                if s.cable {
                    self.next += 1;
                    return Some(Said::Passed(self.next - 1));
                }
                if self.lifting() {
                    return None;
                }
                self.phase = Phase::Cable(now);
                Some(Said::Lift)
            }
            Phase::In(k, since) => {
                if now < since + SETTLE_MS + READ_MS {
                    return None;
                }
                self.next = k + 1;
                self.phase = Phase::Dock(now);
                Some(Said::Done(k, self.got))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The run played: power out at 10 s, the cable at `lift`, 100 ms a
    /// pass; what it said.
    fn play(lift: u64, power_back: u64, mv: u32) -> Vec<(u64, Said)> {
        play_as(true, 10_000, lift, power_back, mv)
    }

    fn play_as(volts: bool, gone: u64, lift: u64, power_back: u64, mv: u32) -> Vec<(u64, Said)> {
        let (mut r, mut said, mut next) = (Run::new(), Vec::new(), 0);
        assert_eq!(r.step(0, false, true), None, "not before it is asked");
        r.start(0, volts);
        let mut chip = 0;
        for now in (0..900_000).step_by(100) {
            let power = now < gone || now >= power_back;
            if let Some(s) = r.step(now, power, now < lift) {
                said.push((now, s));
            }
            let st = r.state();
            if st.is_some_and(|s| s.memory) {
                chip += 90;
            }
            if now >= next {
                next = now + EVERY_MS;
                let low = r.volts();
                assert!(volts || !low);
                let d = Doing {
                    pins: if low { 0b100 } else { 0b111 },
                    mhz: if st.is_some_and(|s| s.light == Light::Off) {
                        208
                    } else {
                        624
                    },
                    chip_ms: chip,
                    usb_off: st.is_some_and(|s| s.usb_off),
                };
                r.reading(now, mv, 140, d);
            }
        }
        said
    }

    #[test]
    fn every_state_is_read_with_its_own_savings_on() {
        let said = play(100_000, u64::MAX, 4_000);
        assert!(said.contains(&(49_100, Said::Lift)), "{said:?}");
        let done: Vec<_> = said
            .iter()
            .filter_map(|(_, s)| match s {
                Said::Done(k, f) => Some((*k, *f)),
                _ => None,
            })
            .collect();
        assert_eq!(done.len(), STATES.len());
        for (k, f) in &done {
            assert!(as_asked(&STATES[*k], true, f), "{k}: {f:?}");
            assert_eq!((f.mean(), f.low, f.high), (140, 140, 140));
            // held to another state's savings, it fails
            assert!(!as_asked(
                &STATES[if STATES[*k].volts { 1 } else { 4 }],
                true,
                f
            ));
            assert!(!as_asked(
                &STATES[if STATES[*k].usb_off { 1 } else { 6 }],
                true,
                f
            ));
        }
        let (end, last) = said[said.len() - 1];
        assert_eq!(last, Said::Over(true));
        // the time: under eight minutes from the lift
        assert!(end - 100_000 < 480_000, "{end}");
    }

    #[test]
    fn a_cable_lifted_early_passes_the_first_state_by() {
        let said = play(5_000, u64::MAX, 4_000);
        assert_eq!(said[0].1, Said::Passed(0));
        assert_eq!(said[1].1, Said::Begin(1));
        assert!(!said.iter().any(|s| s.1 == Said::Lift));
        assert_eq!(said[said.len() - 1].1, Said::Over(true));
    }

    #[test]
    fn the_dock_or_a_low_battery_ends_it() {
        for said in [play(60_000, 150_000, 4_000), play(60_000, u64::MAX, 3_500)] {
            assert_eq!(said[said.len() - 1].1, Said::Over(false));
        }
    }

    #[test]
    fn a_state_hardly_read_gives_no_figure() {
        let f = Figures {
            n: 4,
            sum: 560,
            ..Figures::default()
        };
        assert!(!as_asked(&PLAIN, true, &f));
    }

    #[test]
    fn without_his_yes_the_voltage_is_never_asked_for() {
        // (`play_as` holds that it is never asked for)
        let said = play_as(false, 10_000, 100_000, u64::MAX, 4_000);
        assert!(said.iter().any(|s| s.1 == Said::Passed(4)));
        assert!(!said.iter().any(|s| s.1 == Said::Begin(4)));
        let all = said.iter().find_map(|s| match s.1 {
            Said::Done(7, f) => Some(f),
            _ => None,
        });
        let f = all.expect("the state with all of them");
        assert!(as_asked(&STATES[7], false, &f) && !as_asked(&STATES[7], true, &f));
        assert_eq!(said[said.len() - 1].1, Said::Over(true));
    }

    #[test]
    fn nothing_done_by_hand_ends_it_in_time() {
        for (gone, lift) in [
            (u64::MAX, u64::MAX),
            (179_000, u64::MAX),
            (179_000, 390_000),
        ] {
            let said = play_as(true, gone, lift, u64::MAX, 4_000);
            let (end, last) = said[said.len() - 1];
            assert_eq!(last, Said::Over(lift == 390_000), "{gone} {lift}");
            assert!(end <= LONGEST_MS, "{end}");
        }
    }
}
