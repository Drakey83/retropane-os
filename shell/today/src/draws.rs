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

/// The core's clock and voltage a state wants: Dell's pairs only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Core {
    /// As the OS has it.
    Usual,
    /// 208 MHz at Dell's voltage for it (code `100`).
    At208,
    /// 104 MHz at Dell's voltage for it (code `000`), where Windows Mobile
    /// rests.
    At104,
}

/// What the owner said yes to by name, for one run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    /// [`Core::At208`].
    pub at208: bool,
    /// [`Core::At104`].
    pub at104: bool,
    /// The panel's supplies off ([`Screen`]).
    pub panel: bool,
}

impl Allowed {
    /// Whether `core` is.
    #[must_use]
    pub const fn has(self, core: Core) -> bool {
        match core {
            Core::Usual => true,
            Core::At208 => self.at208,
            Core::At104 => self.at104,
        }
    }

    /// Whether all that `s` changes is.
    #[must_use]
    pub fn all(self, s: &State) -> bool {
        self.has(s.core)
            && (self.panel || s.screen == Screen::Up)
            && (self.at208 || s.sky != Sky::LowBetween)
    }
}

/// How far down the screen is, past its light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Screen {
    /// The panel's supplies on.
    Up,
    /// Off, in Dell's order (`rp_hal_x51v::panel`).
    PanelOff,
    /// And the 2700G's memory on the chip asleep, its picture no longer
    /// fetched (`rp_drv_mbx_display::dark`).
    ChipOff,
}

/// One state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    /// Its name in the log.
    pub name: &'static str,
    /// The light.
    pub light: Light,
    /// The core's clock and voltage.
    pub core: Core,
    /// The 2700G's memory asleep while the loop sleeps.
    pub memory: bool,
    /// The board's USB power off.
    pub usb_off: bool,
    /// The sound's five I2S lines plain outputs held low, as Dell's driver
    /// has them with the codec off (`wavedev.dll` `0x02464458`).
    pub sound_low: bool,
    /// The Wi-Fi chip's reset low with the chip off, as Dell leaves it.
    pub wifi_low: bool,
    /// The picture all white in place of the clock face's black: what the
    /// panel's own drive of a dark picture draws.
    pub white: bool,
    /// [`CLOCKS`], [`CORES`], [`PLL`].
    pub extra: u8,
    /// The panel and what feeds it.
    pub screen: Screen,
    /// The light follows the picture ([`crate::lift`], R1489).
    pub follows: bool,
    /// The radio on, nobody using it.
    pub radio: Radio,
    /// What the sky of the home screen does.
    pub sky: Sky,
}

/// The living sky in a state (R1435).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sky {
    /// It stands, as it does a minute after the last touch.
    #[default]
    Stands,
    /// It moves, 30 steps a second.
    Moves,
    /// It moves, the core at 208 MHz and Dell's voltage for it from one step
    /// to the next.
    LowBetween,
}

/// The one radio a state has on, at rest (R1209, R679).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Radio {
    /// None.
    #[default]
    None,
    /// Wi-Fi, joined to its saved network, dozing between the router's beacons.
    Wifi,
    /// Bluetooth, nothing connected, never told it may sleep.
    Bluetooth,
    /// Bluetooth told it may sleep, by TI's own words.
    BluetoothSleeps,
}

/// [`State::extra`]: the processor's clocks nothing uses off (`CKEN` 6, 10
/// and 24, off in Windows Mobile too).
pub const CLOCKS: u8 = 1;
/// The 2700G's 2D and 3D cores stopped while its memory sleeps.
pub const CORES: u8 = 2;
/// Its core PLL off while its memory sleeps: nothing runs from it then.
pub const PLL: u8 = 4;

/// State 6 of 2026-12-27: 83 mA.
const REST: State = State {
    name: "light off, 104 MHz, the 2700G's memory asleep, the USB power off",
    light: Light::Off,
    core: Core::At104,
    memory: true,
    usb_off: true,
    sound_low: false,
    wifi_low: false,
    white: false,
    extra: 0,
    screen: Screen::Up,
    follows: false,
    radio: Radio::None,
    sky: Sky::Stands,
};

/// And the lines into the two chips without a supply held as Dell holds them.
const LINES: State = State {
    sound_low: true,
    wifi_low: true,
    ..REST
};

/// The run: each state with the light off keeps the savings of the one
/// before and adds one, so every step's difference is one part's, and the
/// last figures are measured together, never summed (the runs of 2026-12-25
/// left 92 to 94 mA as a sum of two that never stood side by side).
///
/// The run of 2026-12-27 gave the savings before these their figures; this one
/// begins at the lowest it reached with the panel on.
///
/// The screen's two come last of all, after the first state again, and by then
/// every other figure is on the card.
/// The memory on the 2700G's chip sleeps in the last state alone: it was worth 2
/// mA at most (draws3), and its waking is the least proven thing here.
// A white picture is followed only by the panel off or the end: the panel
// itself may take a while to forget it (draws3 read two states wrong).
pub const STATES: &[State] = match (DRY, BRIEF, RADIOS, SKY) {
    (true, ..) => &TAMED,
    (_, true, ..) => &BESIDE,
    (_, _, true, _) => &AIR,
    (.., true) => &SKIES,
    _ => &RUN,
};

/// The radios' own run (`RP_DRAW_RADIOS`): each on and unused, between two
/// states without, everything else alike.
pub const RADIOS: bool = option_env!("RP_DRAW_RADIOS").is_some();

/// 208 MHz in all five, where the OS rests with a radio on (104 MHz needs
/// both off).
const QUIET: State = State {
    name: "light off, 208 MHz, no radio",
    core: Core::At208,
    // (as found it is low at the start and high once Wi-Fi was on: the first
    // and the last state were not alike, the emulator 2026-12-30)
    wifi_low: true,
    ..REST
};
const AIR: [State; 5] = [
    QUIET,
    State {
        name: "Wi-Fi joined and unused",
        radio: Radio::Wifi,
        wifi_low: false,
        ..QUIET
    },
    State {
        name: "Bluetooth on and unused, never told it may sleep",
        radio: Radio::Bluetooth,
        ..QUIET
    },
    State {
        name: "Bluetooth on and unused, told it may sleep",
        radio: Radio::BluetoothSleeps,
        ..QUIET
    },
    State {
        name: "light off, 208 MHz, no radio again",
        ..QUIET
    },
];
const TAMED: [State; 12] = tamed(RUN);

/// The moving sky's own run (`RP_DRAW_SKY`, R1435): what it costs for the 50 s
/// after each touch, and what the lower voltage between its steps takes off
/// that. Rule 0: a phone's launcher drops its frame rate to save; ours keeps
/// every step on its time and rests harder between two of them.
pub const SKY: bool = option_env!("RP_DRAW_SKY").is_some();
const LIVING: State = State {
    name: "light at 137 of 216, the home screen, the sky standing",
    light: Light::Of216(137),
    extra: CLOCKS | CORES | PLL,
    ..LINES
};
const SKIES: [State; 4] = [
    LIVING,
    State {
        name: "the sky moving",
        core: Core::Usual,
        sky: Sky::Moves,
        ..LIVING
    },
    State {
        name: "the sky moving, the low voltage between its steps",
        core: Core::Usual,
        sky: Sky::LowBetween,
        ..LIVING
    },
    State {
        name: "the sky standing again",
        ..LIVING
    },
];

/// The run beside Windows Mobile's own in one visit (`RP_DRAW_SHORT`), in the
/// same air: every part together in each state `rp-wmstates` has too, black
/// and white. draws7 read level with figures of other days, its base 6 mA
/// under the run before's.
pub const BRIEF: bool = option_env!("RP_DRAW_SHORT").is_some();
const BESIDE: [State; 6] = [RUN[3], RUN[5], RUN[6], RUN[8], RUN[9], RUN[11]];

/// The dry run's build (`RP_DRAW_DRY`): docked and alone, to show the order,
/// the picture and the way home. No battery current is to be had there.
pub const DRY: bool = option_env!("RP_DRAW_DRY").is_some();

/// `states` with nothing in them that needs the owner: no lower voltage or
/// clock, no line, supply or clock switched, the panel up. The light, the
/// picture and the 2700G's memory asleep stay.
const fn tamed(mut states: [State; 12]) -> [State; 12] {
    let mut k = 0;
    while k < states.len() {
        states[k] = State {
            core: Core::Usual,
            usb_off: false,
            sound_low: false,
            wifi_low: false,
            extra: 0,
            screen: Screen::Up,
            ..states[k]
        };
        k += 1;
    }
    states
}

const RUN: [State; 12] = [
    State {
        name: "light off, 104 MHz, both chips' lines low",
        ..LINES
    },
    State {
        name: "and three unused clocks off",
        extra: CLOCKS,
        ..LINES
    },
    State {
        name: "the lines low and the 2700G's cores stopped",
        extra: CORES,
        ..LINES
    },
    State {
        name: "the lines low and every part",
        extra: CLOCKS | CORES | PLL,
        ..LINES
    },
    State {
        name: "every part, and the panel's supplies off, before the light",
        screen: Screen::PanelOff,
        extra: CLOCKS | CORES | PLL,
        ..LINES
    },
    State {
        name: "light at 137 of 216, the home screen, every part",
        light: Light::Of216(137),
        extra: CLOCKS | CORES | PLL,
        ..LINES
    },
    State {
        name: "light at 137 of 216, the home screen, every part, the light following the picture",
        light: Light::Of216(137),
        extra: CLOCKS | CORES | PLL,
        follows: true,
        ..LINES
    },
    State {
        name: "light off, the lines low again",
        ..LINES
    },
    State {
        name: "every part, and the picture all white",
        extra: CLOCKS | CORES | PLL,
        white: true,
        ..LINES
    },
    State {
        name: "light at 137 of 216, every part, the picture all white",
        light: Light::Of216(137),
        extra: CLOCKS | CORES | PLL,
        white: true,
        ..LINES
    },
    State {
        name: "every part, and the panel's supplies off",
        screen: Screen::PanelOff,
        extra: CLOCKS | CORES | PLL,
        ..LINES
    },
    State {
        name: "and the 2700G's memory on the chip asleep",
        screen: Screen::ChipOff,
        extra: CLOCKS | CORES | PLL,
        ..LINES
    },
];

/// A state's readings start this long after it: the voltage goes down 2 s
/// after the last card write, and the meter holds its figure for a while
/// (at 15 s one reading of every state was still the state before's,
/// 2026-12-27).
pub const SETTLE_MS: u64 = 20_000;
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
/// The longest a state waits for its clock and voltage to come on before it is
/// read whatever they are.
pub const HOLD_MS: u64 = 90_000;
/// The longest the whole run can take, whatever is or isn't done by hand.
pub const LONGEST_MS: u64 =
    2 * WAIT_MS + STATES.len() as u64 * (HOLD_MS + SETTLE_MS + READ_MS + 1_000);

/// What the hardware did as a reading was taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Doing {
    /// The voltage pins' code.
    pub pins: u8,
    /// The core's clock.
    pub mhz: u32,
    /// The 2700G's time asleep so far, ms.
    pub chip_ms: u32,
    /// The board's USB power off as the state asks, or by the run.
    pub usb_off: bool,
    /// The sound's five lines read low.
    pub sound_low: bool,
    /// The Wi-Fi chip's reset reads low.
    pub wifi_low: bool,
    /// The picture is all white.
    pub white: bool,
    /// The state's [`State::extra`] as it is now.
    pub extra: u8,
    /// The panel's supplies all off.
    pub panel_off: bool,
    /// The time so far the memory on the 2700G's chip slept, ms.
    pub on_die_ms: u32,
    /// The time so far at the low voltage between two of the sky's steps, ms.
    pub between_ms: u32,
    /// The part of the light the picture gave up, in 256ths.
    pub given: u32,
    /// The page was looked at and has the light it needs, all of it if it is
    /// bright.
    pub followed: bool,
    /// The radios as they are ([`radio_is`]).
    pub radio: Option<Radio>,
}

/// Which radio is on and ready, from what each says: Wi-Fi off or `joined`,
/// Bluetooth off or on, and `slept`: it took every one of its sleep words.
/// `None`: something between, or both.
#[must_use]
pub const fn radio_is(wifi: Option<bool>, bluetooth: bool, slept: bool) -> Option<Radio> {
    match (wifi, bluetooth, slept) {
        (None, false, _) => Some(Radio::None),
        (Some(true), false, _) => Some(Radio::Wifi),
        (None, true, false) => Some(Radio::Bluetooth),
        (None, true, true) => Some(Radio::BluetoothSleeps),
        _ => None,
    }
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
    /// Readings with the voltage pins at `100`, and with them at `000` and
    /// the core at 104 MHz.
    pub volts: u32,
    /// The second of the two.
    pub deep: u32,
    /// Readings at 208 MHz or slower.
    pub slow: u32,
    /// Readings with the board's USB power off.
    pub usb: u32,
    /// Readings with the sound's five lines low.
    pub sound: u32,
    /// Readings with the Wi-Fi chip's reset low.
    pub wifi: u32,
    /// Readings with the picture white.
    pub white: u32,
    /// What was off of [`State::extra`] at the first reading, and the readings
    /// where it was something else.
    pub extra: (u8, u32),
    /// Readings with the panel's supplies off.
    pub panel: u32,
    /// The 2700G asleep when it began and at the last reading, ms.
    pub chip: (u32, u32),
    /// The same of the memory on its chip.
    pub on_die: (u32, u32),
    /// The same of the low voltage between the sky's steps.
    pub between: (u32, u32),
    /// Readings with less light for the picture's sake, and how much less at
    /// the last of them, in 256ths.
    pub given: (u32, u32),
    /// Readings with the light where the page needs it.
    pub followed: u32,
    /// Readings with the radios as the state asks.
    pub radio: u32,
}

impl Figures {
    /// The mean, mA.
    #[must_use]
    pub fn mean(&self) -> u32 {
        (self.sum + self.n / 2).checked_div(self.n).unwrap_or(0)
    }
}

/// Whether a state's savings were on while it was read, and only its own:
/// `f` its figures. The standby clock is up in every state with the light
/// off: 208 MHz there.
#[must_use]
pub fn as_asked(s: &State, f: &Figures) -> bool {
    let most = f.n - f.n / 5;
    let chip = f.chip.1.wrapping_sub(f.chip.0);
    let on_die = f.on_die.1.wrapping_sub(f.on_die.0);
    let between = f.between.1.wrapping_sub(f.between.0);
    let read = f.n.saturating_sub(1) * EVERY_MS as u32;
    f.n >= FEWEST
        && (s.light != Light::Off || f.slow >= most)
        && if s.usb_off { f.usb == f.n } else { f.usb == 0 }
        // (the sound's may be low by themselves: then the step tells nothing,
        // and its count says so)
        && (!s.sound_low || f.sound == f.n)
        && if s.wifi_low { f.wifi == f.n } else { f.wifi == 0 }
        && if s.white { f.white >= most } else { f.white == 0 }
        && f.extra.0 == s.extra
        && f.extra.1 <= f.n / 5
        && match s.core {
            Core::Usual => f.volts + f.deep == 0,
            Core::At208 => f.volts >= most && f.deep == 0,
            Core::At104 => f.deep >= most && f.volts == 0,
        }
        // (between two steps of a moving sky the chip may have no time to)
        && match (s.memory, s.sky) {
            (true, Sky::Stands) => chip >= read / 2,
            (true, _) => true,
            (false, _) => chip == 0,
        }
        && if s.sky == Sky::LowBetween {
            between >= read / 3
        } else {
            between == 0
        }
        && f.radio >= most
        // (a bright page gives none up, and its line says so: the emulator's
        // sunset does, 2026-12-31)
        && if s.follows {
            f.followed >= most
        } else {
            f.given.0 == 0
        }
        && f.panel == if s.screen == Screen::Up { 0 } else { f.n }
        && if s.screen == Screen::ChipOff {
            on_die >= read / 2
        } else {
            on_die == 0
        }
}

/// What a step has to say or do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// A state begins (its number).
    Begin(usize),
    /// A state is over.
    Done(usize, Figures),
    /// A state passed by: its clock and voltage were not allowed.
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
    allowed: Allowed,
    /// When the state began.
    began: u64,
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
                deep: 0,
                slow: 0,
                usb: 0,
                sound: 0,
                wifi: 0,
                white: 0,
                extra: (0, 0),
                panel: 0,
                chip: (0, 0),
                on_die: (0, 0),
                between: (0, 0),
                given: (0, 0),
                followed: 0,
                radio: 0,
            },
            low_mv: false,
            allowed: Allowed {
                at208: false,
                at104: false,
                panel: false,
            },
            began: 0,
        }
    }

    /// Whether the state's clock and voltage are on at `now` (`on`): until
    /// they are its settling begins again, [`HOLD_MS`] at most, so that no
    /// state is read before it is what it says (the run of 2026-12-28 read
    /// three with the voltage still up). True: it began again.
    pub fn hold(&mut self, now: u64, on: bool) -> bool {
        let Phase::In(_, since) = &mut self.phase else {
            return false;
        };
        let again = !on && self.got.n == 0 && now < self.began + HOLD_MS;
        if again {
            *since = now;
        }
        again
    }

    /// Begins at `now` with the clocks and voltages `allowed`; a state that
    /// needs another is passed by. A run already begun goes on as it is.
    pub fn start(&mut self, now: u64, allowed: Allowed) {
        if self.phase == Phase::Idle {
            (self.phase, self.allowed) = (Phase::Dock(now), allowed);
        }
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

    /// The core's clock and voltage to have now.
    #[must_use]
    pub fn core(&self) -> Core {
        self.state()
            .map(|s| s.core)
            .filter(|&c| self.allowed.has(c))
            .unwrap_or(Core::Usual)
    }

    /// Whether 208 MHz at Dell's voltage may be used in this run.
    #[must_use]
    pub const fn at208(&self) -> bool {
        self.allowed.at208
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
        let radio = self.state().is_some_and(|s| d.radio == Some(s.radio));
        let f = &mut self.got;
        f.radio += u32::from(radio);
        if f.n == 0 {
            (f.low, f.high, f.chip.0, f.on_die.0) = (ma, ma, d.chip_ms, d.on_die_ms);
            f.between.0 = d.between_ms;
            f.extra.0 = d.extra;
        }
        f.n += 1;
        f.sum += ma;
        f.low = f.low.min(ma);
        f.high = f.high.max(ma);
        f.volts += u32::from(d.pins == 0b100);
        f.deep += u32::from(d.pins == 0 && d.mhz <= 104);
        f.slow += u32::from(d.mhz <= 208);
        f.usb += u32::from(d.usb_off);
        f.sound += u32::from(d.sound_low);
        f.wifi += u32::from(d.wifi_low);
        f.white += u32::from(d.white);
        f.extra.1 += u32::from(d.extra != f.extra.0);
        f.panel += u32::from(d.panel_off);
        f.chip.1 = d.chip_ms;
        f.on_die.1 = d.on_die_ms;
        f.between.1 = d.between_ms;
        f.followed += u32::from(d.followed);
        if d.given > 0 {
            f.given = (f.given.0 + 1, d.given);
        }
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
                if !self.allowed.all(s) {
                    self.next += 1;
                    return Some(Said::Passed(self.next - 1));
                }
                if !cable {
                    self.got = Figures::default();
                    self.phase = Phase::In(self.next, now);
                    self.began = now;
                    return Some(Said::Begin(self.next));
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

    const ALL: Allowed = Allowed {
        at208: true,
        at104: true,
        panel: true,
    };

    /// The run played: power out at `gone`, the cable at `lift`, 100 ms a
    /// pass; what it said.
    fn play(allowed: Allowed, gone: u64, lift: u64, back: u64, mv: u32) -> Vec<(u64, Said)> {
        let (mut r, mut said, mut next) = (Run::new(), Vec::new(), 0);
        assert_eq!(r.step(0, false, true), None, "not before it is asked");
        r.start(0, allowed);
        let (mut chip, mut on_die, mut between) = (0, 0, 0);
        for now in (0..1_000_000).step_by(100) {
            let power = now < gone || now >= back;
            if let Some(s) = r.step(now, power, now < lift) {
                said.push((now, s));
            }
            let st = r.state();
            if st.is_some_and(|s| s.memory) {
                chip += 90;
            }
            assert!(st.is_none_or(|s| allowed.all(s)));
            if st.is_some_and(|s| s.screen == Screen::ChipOff) {
                on_die += 90;
            }
            if st.is_some_and(|s| s.sky == Sky::LowBetween) {
                between += 60;
            }
            if now >= next {
                next = now + EVERY_MS;
                assert!(allowed.has(r.core()));
                let dark = st.is_some_and(|s| s.light == Light::Off);
                let (pins, mhz) = match r.core() {
                    Core::Usual => (0b111, if dark { 208 } else { 624 }),
                    Core::At208 => (0b100, 208),
                    Core::At104 => (0, 104),
                };
                let d = Doing {
                    pins,
                    mhz,
                    chip_ms: chip,
                    usb_off: st.is_some_and(|s| s.usb_off),
                    sound_low: st.is_some_and(|s| s.sound_low),
                    wifi_low: st.is_some_and(|s| s.wifi_low),
                    white: st.is_some_and(|s| s.white),
                    extra: st.map_or(0, |s| s.extra),
                    panel_off: st.is_some_and(|s| s.screen != Screen::Up),
                    on_die_ms: on_die,
                    between_ms: between,
                    given: if st.is_some_and(|s| s.follows) { 60 } else { 0 },
                    followed: st.is_some_and(|s| s.follows),
                    radio: Some(st.map_or(Radio::None, |s| s.radio)),
                };
                r.reading(now, mv, 140, d);
            }
        }
        said
    }

    fn done(said: &[(u64, Said)]) -> Vec<(usize, Figures)> {
        said.iter()
            .filter_map(|(_, s)| match s {
                Said::Done(k, f) => Some((*k, *f)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_state_is_read_with_its_own_savings_on() {
        let said = play(ALL, 10_000, 30_000, u64::MAX, 4_000);
        assert_eq!(said[0], (10_000, Said::Lift));
        let done = done(&said);
        assert_eq!(done.len(), STATES.len());
        for (k, f) in &done {
            assert_eq!((f.mean(), f.low, f.high), (140, 140, 140));
            // its own savings, and no other state's
            for (j, s) in STATES.iter().enumerate() {
                let of = |s: &State| {
                    let part = (s.core, s.memory, s.wifi_low, s.white);
                    (part, s.extra, s.screen, s.follows, s.sky)
                };
                let same = of(s) == of(&STATES[*k]);
                let lit = s.light != Light::Off || STATES[*k].light == Light::Off;
                let sound = !s.sound_low || STATES[*k].sound_low;
                if same && lit && sound || j == *k {
                    assert!(as_asked(s, f), "{k} as {j}: {f:?}");
                } else if !same || s.sound_low && !STATES[*k].sound_low {
                    assert!(!as_asked(s, f), "{k} as {j}: {f:?}");
                }
            }
        }
        let (end, last) = said[said.len() - 1];
        assert_eq!(last, Said::Over(true));
        // his time: nine minutes from the lift
        assert!(end - 30_000 <= 540_000, "{end}");
    }

    /// Everything but the radio alike, no radio at both ends, and never
    /// 104 MHz, which the OS has with both off alone.
    #[test]
    fn the_radios_run_differs_by_its_radio_alone() {
        assert_eq!(AIR.first().map(|s| s.radio), Some(Radio::None));
        assert_eq!(AIR.last().map(|s| s.radio), Some(Radio::None));
        for s in &AIR {
            let but = State {
                name: QUIET.name,
                radio: Radio::None,
                wifi_low: true,
                ..*s
            };
            assert_eq!(but, QUIET, "{}", s.name);
            // (the reset line is the radio's own: low without it)
            assert_eq!(s.wifi_low, s.radio != Radio::Wifi, "{}", s.name);
        }
        assert!(RUN.iter().all(|s| s.radio == Radio::None));
        assert_eq!(QUIET.core, Core::At208);
    }

    /// The sky and the voltage it needs alone apart, the same at both ends.
    #[test]
    fn the_sky_s_run_differs_by_its_sky_alone() {
        for s in &SKIES {
            let core = if s.sky == Sky::Stands {
                Core::At104
            } else {
                Core::Usual
            };
            assert_eq!(s.core, core, "{}", s.name);
            let but = State {
                name: LIVING.name,
                core: LIVING.core,
                sky: Sky::Stands,
                ..*s
            };
            assert_eq!(but, LIVING, "{}", s.name);
        }
        assert_eq!(
            SKIES.map(|s| s.sky),
            [Sky::Stands, Sky::Moves, Sky::LowBetween, Sky::Stands]
        );
        // never low between them, or low where it should not be: no figure
        let f = Figures {
            n: 10,
            sum: 2_000,
            usb: 10,
            sound: 10,
            wifi: 10,
            radio: 10,
            extra: (LIVING.extra, 0),
            ..Figures::default()
        };
        assert!(as_asked(&SKIES[1], &f));
        assert!(!as_asked(&SKIES[2], &f));
        let low = Figures {
            between: (5, 9_005),
            ..f
        };
        assert!(as_asked(&SKIES[2], &low));
        assert!(!as_asked(&SKIES[1], &low));
    }

    #[test]
    fn a_bright_page_may_keep_its_light_but_has_to_be_looked_at() {
        let s = State {
            memory: false,
            follows: true,
            core: Core::Usual,
            ..LIVING
        };
        let f = Figures {
            n: 10,
            sum: 2_000,
            usb: 10,
            sound: 10,
            wifi: 10,
            radio: 10,
            extra: (LIVING.extra, 0),
            followed: 10,
            ..Figures::default()
        };
        assert!(as_asked(&s, &f));
        assert!(!as_asked(&s, &Figures { followed: 0, ..f }), "never looked");
        let still = State {
            follows: false,
            ..s
        };
        let less = Figures { given: (1, 9), ..f };
        assert!(as_asked(&still, &f) && !as_asked(&still, &less));
    }

    #[test]
    fn a_radio_still_coming_up_is_no_state_s() {
        assert_eq!(radio_is(None, false, true), Some(Radio::None));
        assert_eq!(radio_is(Some(false), false, false), None, "not joined");
        assert_eq!(radio_is(Some(true), true, false), None, "both");
        assert_eq!(radio_is(Some(true), false, false), Some(Radio::Wifi));
        assert_eq!(radio_is(None, true, false), Some(Radio::Bluetooth));
        assert_eq!(radio_is(None, true, true), Some(Radio::BluetoothSleeps));
        // read with the wrong radio, a state gives no figure
        let f = done(&play(ALL, 10_000, 30_000, u64::MAX, 4_000))[0].1;
        assert!(as_asked(&STATES[0], &f));
        assert!(!as_asked(&STATES[0], &Figures { radio: 0, ..f }));
    }

    #[test]
    fn the_dry_run_switches_nothing_that_needs_him() {
        for (s, full) in tamed(RUN).iter().zip(&RUN) {
            assert!(Allowed::default().all(s), "{}", s.name);
            assert!(!s.usb_off && !s.sound_low && !s.wifi_low && s.extra == 0);
            assert_eq!(
                (s.light, s.white, s.memory),
                (full.light, full.white, full.memory)
            );
        }
    }

    /// What draws3 got wrong: a dark panel read straight after a white one.
    #[test]
    fn nothing_is_read_on_the_panel_after_a_white_picture() {
        for w in STATES
            .windows(2)
            .chain(BESIDE.windows(2))
            .filter(|w| w[0].white)
        {
            assert!(w[1].white || w[1].screen != Screen::Up, "{}", w[1].name);
        }
    }

    /// Its waking is the least proven: nothing is left to lose after it.
    #[test]
    fn the_memory_on_the_chip_sleeps_in_the_last_state_alone() {
        for run in [&RUN[..], &BESIDE[..]] {
            let k = run.iter().position(|s| s.screen == Screen::ChipOff);
            assert_eq!(k, Some(run.len() - 1));
        }
        for run in [&AIR[..], &SKIES[..], &TAMED[..]] {
            assert!(run.iter().all(|s| s.screen != Screen::ChipOff));
        }
    }

    /// Beside Windows Mobile: every part in every state, his five pictures
    /// and the light following the lit one, the least proven last.
    #[test]
    fn the_short_run_has_every_part_on_throughout() {
        for s in &BESIDE {
            assert!(s.memory && s.usb_off && s.sound_low && s.wifi_low);
            assert_eq!(
                (s.core, s.extra),
                (Core::At104, CLOCKS | CORES | PLL),
                "{}",
                s.name
            );
        }
        let lit = Light::Of216(137);
        assert_eq!(
            BESIDE.map(|s| (s.light, s.white, s.screen, s.follows)),
            [
                (Light::Off, false, Screen::Up, false),
                (lit, false, Screen::Up, false),
                (lit, false, Screen::Up, true),
                (Light::Off, true, Screen::Up, false),
                (lit, true, Screen::Up, false),
                (Light::Off, false, Screen::ChipOff, false),
            ]
        );
    }

    /// Each state is one part from the one it is held against.
    #[test]
    fn each_step_is_one_parts_own() {
        for (a, b, apart) in [
            (0, 1, 1),
            (0, 2, 1),
            (0, 3, 3),
            (0, 7, 0),
            (3, 8, 1),
            (8, 9, 1),
            (5, 6, 1),
            (5, 9, 1),
            (3, 10, 1),
            (4, 10, 0),
            (10, 11, 1),
        ] {
            let (x, y) = (RUN[a], RUN[b]);
            let parts = usize::from(x.memory != y.memory)
                + usize::from(x.usb_off != y.usb_off)
                + usize::from(x.sound_low != y.sound_low)
                + usize::from(x.wifi_low != y.wifi_low)
                + usize::from(x.white != y.white)
                + (x.extra ^ y.extra).count_ones() as usize
                + usize::from(x.core != y.core)
                + usize::from(x.light != y.light)
                + usize::from(x.follows != y.follows)
                + usize::from(x.screen != y.screen);
            assert_eq!(parts, apart, "{}", y.name);
        }
    }

    #[test]
    fn out_of_the_dock_at_once_it_never_asks_for_the_light() {
        let said = play(ALL, 5_000, 5_000, u64::MAX, 4_000);
        assert_eq!(said[0].1, Said::Begin(0));
        assert!(!said.iter().any(|s| s.1 == Said::Lift));
    }

    #[test]
    fn the_dock_or_a_low_battery_ends_it() {
        for said in [
            play(ALL, 10_000, 60_000, 150_000, 4_000),
            play(ALL, 10_000, 60_000, u64::MAX, 3_500),
        ] {
            assert_eq!(said[said.len() - 1].1, Said::Over(false));
        }
    }

    #[test]
    fn a_state_waits_for_its_voltage_but_not_for_ever() {
        for (low_at, begins) in [(0, 0), (30_000, 30_000), (u64::MAX, HOLD_MS)] {
            let mut r = Run::new();
            r.start(0, ALL);
            assert_eq!(r.step(0, false, false), Some(Said::Begin(0)));
            let mut first = 0;
            for now in (0..=HOLD_MS + SETTLE_MS).step_by(100) {
                r.hold(now, now >= low_at);
                if first == 0 && r.reads(now) {
                    first = now;
                }
            }
            assert!(
                first.abs_diff(begins + SETTLE_MS) <= 200,
                "{low_at}: {first}"
            );
            // once read, a moment's raise starts nothing again
            r.reading(HOLD_MS + SETTLE_MS, 4_000, 80, Doing::default());
            assert!(!r.hold(HOLD_MS + SETTLE_MS, false));
        }
    }

    #[test]
    fn a_state_hardly_read_gives_no_figure() {
        let f = Figures {
            n: 4,
            sum: 560,
            slow: 4,
            ..Figures::default()
        };
        assert!(!as_asked(&REST, &f));
    }

    #[test]
    fn what_he_did_not_allow_is_never_asked_for() {
        // passed by with nothing allowed, without the panel, without 104 MHz
        // (the sky moving as every day needs no yes)
        let all = || (0..STATES.len()).collect::<Vec<_>>();
        let [none, no_panel, no_104] = if SKY {
            [vec![0, 2, 3], vec![], vec![0, 3]]
        } else if RADIOS {
            [all(), vec![], vec![]]
        } else if BRIEF {
            [all(), vec![5], all()]
        } else {
            [all(), vec![4, 10, 11], all()]
        };
        for (allowed, passed) in [
            (Allowed::default(), none),
            (
                Allowed {
                    panel: false,
                    ..ALL
                },
                no_panel,
            ),
            (
                Allowed {
                    at208: true,
                    at104: false,
                    panel: true,
                },
                no_104,
            ),
        ] {
            // (`play` holds that it is never asked for)
            let said = play(allowed, 10_000, 30_000, u64::MAX, 4_000);
            let by: Vec<_> = said
                .iter()
                .filter_map(|s| match s.1 {
                    Said::Passed(k) => Some(k),
                    _ => None,
                })
                .collect();
            assert_eq!(by, passed);
            assert_eq!(done(&said).len(), STATES.len() - passed.len());
            assert_eq!(said[said.len() - 1].1, Said::Over(true));
        }
    }

    #[test]
    fn nothing_done_by_hand_ends_it_in_time() {
        for (gone, lift) in [
            (u64::MAX, u64::MAX),
            (179_000, u64::MAX),
            (179_000, 350_000),
        ] {
            let said = play(ALL, gone, lift, u64::MAX, 4_000);
            let (end, last) = said[said.len() - 1];
            assert_eq!(last, Said::Over(lift == 350_000), "{gone} {lift}");
            assert!(end <= LONGEST_MS, "{end}");
        }
    }
}
