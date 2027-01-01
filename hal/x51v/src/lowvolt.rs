//! Dell's voltage for 208 MHz while the standby clock is up (ADR-0031's
//! amendment of 2026-12-25, docs/design/slow-at-rest.md): the one place in
//! the OS that writes the core voltage's pins.
//!
//! Rule 0: Windows Mobile guesses from the load, four samples a second, and
//! each of its drivers holds the speed up in its own way. The shell knows
//! the screen is at rest, so ours goes straight down; and what must never
//! run low (a faster clock, the card, the sound) raises the voltage itself:
//! `clocks::change` by its ceiling, the devices by the fault that opens
//! them. There is no list of callers to keep right.

use crate::vcore::Code;
use rp_hal_pxa27x::clocks::Point;

/// Dell's code for 208 MHz, the only one gone down to.
pub const LOW: Code = Code::for_turbo_khz(LOW_KHZ);
/// The PLL's turbo clock at the low voltage: turbo on or off, 208 MHz.
pub const LOW_KHZ: u32 = 208_000;

/// Dell's own 104 MHz, whole: the table's entry 1 (`nk.exe` 0x8c506a78 +
/// 0x38: `CCCR` 0x108, `CLKCFG` 0, 1,050 mV). The voltage goes with this
/// point, its bus at half the core's clock; our own 104 MHz
/// (`clocks::POINTS`) keeps the bus at 104 and the user never ran it so
/// low.
pub const DEEP: Point = Point {
    l: 8,
    n2: 2,
    a: false,
    b: false,
    turbo: false,
    half: false,
};
/// His code for it: all three pins low (`nk.exe` 0x8c253238, 0x41a).
pub const DEEP_CODE: Code = Code::for_turbo_khz(104_000);

/// Whether [`Level::Deep`] is in this build at all: a kit's
/// ([`crate::savings`], decided 2026-12-28), or asked for by its own switch.
/// The check of 208 MHz alone (`RP_LOW_VOLTS_TEST`) goes without.
pub const DEEP_BUILT: bool = option_env!("RP_LOW_VOLTS_104").is_some()
    || crate::savings::KIT & crate::savings::DEEP != 0
        && option_env!("RP_LOW_VOLTS_TEST").is_none();
const _: () = assert!(
    option_env!("RP_LOW_VOLTS_104").is_none()
        || option_env!("RP_LOW_VOLTS_TEST").is_some()
        || option_env!("RP_OWNER_PRESENT").is_some(),
    "RP_LOW_VOLTS_104 is for the emulator's check, or a run with the owner present"
);

/// How far down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// 208 MHz and [`LOW`].
    #[default]
    Low,
    /// [`DEEP`] and [`DEEP_CODE`].
    Deep,
}

impl Level {
    /// The fastest PLL its voltage carries.
    #[must_use]
    pub const fn khz(self) -> u32 {
        match self {
            Self::Low => LOW_KHZ,
            Self::Deep => 104_000,
        }
    }
}

/// How long no thread must have had the card or the sound open: a transfer
/// begun goes on after its thread closes the host, and a card's write is
/// often followed by the next.
pub const QUIET_MS: u32 = 2_000;

/// The core's clock and voltage, as the X51v has them or a test plays them.
pub trait Core {
    /// Whether the three pins are plain outputs.
    fn pins_ours(&self) -> bool;
    /// The code the pins read.
    fn code(&self) -> Code;
    /// GPIO3 and GPIO4 to `to`'s levels.
    fn put(&mut self, to: Code);
    /// GPIO38, high in every code but [`DEEP_CODE`].
    fn put38(&mut self, high: bool);
    /// The wait after a raise.
    fn settle(&mut self);
    /// The point running.
    fn point(&self) -> Point;
    /// To `to`; whether it was taken.
    fn change(&mut self, to: Point) -> bool;
}

/// Why the voltage stayed as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The pins aren't plain outputs, or don't read the found speed's code.
    Pins(Code),
    /// The slower point was not taken.
    Clock,
    /// The pins didn't go to the code asked for (what they read).
    Down(Code),
    /// [`Level::Deep`] in a build without it ([`DEEP_BUILT`]).
    NotShown,
    /// The card or the sound is open for a thread, or was within
    /// [`QUIET_MS`]: asked again later.
    Busy {
        /// The card is.
        card: bool,
        /// The sound is.
        sound: bool,
    },
    /// Low, and the pins would not come back up ([`Stuck`]): only
    /// `down_alone` says it, `down` resets.
    StaysLow,
}

/// The pins would not go back up: the caller must not go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stuck;

/// What was found, while anything of it is changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The code found, while the pins are (or may be) lower.
    pub volts: Option<Code>,
    /// The point found, while the PLL is slower.
    pub clock: Option<Point>,
    /// How far down the pins are, while they are.
    pub level: Level,
}

/// Tries at a raise before it counts as stuck.
const TRIES: u32 = 3;

impl State {
    /// Nothing changed.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            volts: None,
            clock: None,
            level: Level::Low,
        }
    }

    /// Down: the PLL to `level`'s point, read back, then the pins, read
    /// back. Again after a raise alone ([`Self::raise`]), only the pins.
    ///
    /// Rule 0: Dell writes the three pins one after another, so on the way
    /// they pass through codes nobody ever chose. Ours go to [`DEEP_CODE`]
    /// by [`LOW`], each step one register and one of the codes, read back.
    ///
    /// # Errors
    /// [`Refused`], everything as it was found; `Err(Err(Stuck))` when the
    /// pins would not come back from a failed way down.
    pub fn down(&mut self, c: &mut impl Core, level: Level) -> Result<(), Result<Refused, Stuck>> {
        if self.volts.is_some() {
            if self.level == level {
                return Ok(());
            }
            self.raise(c).map_err(Err)?;
        }
        let was = self.clock.unwrap_or(c.point());
        let found = c.code();
        // Found at 208 MHz already, there is no higher code to come back to:
        // left.
        if !c.pins_ours()
            || found != Code::for_turbo_khz(was.turbo_khz())
            || found.0 & 4 == 0
            || found == LOW
        {
            return Err(self.back(c).map(|()| Refused::Pins(found)));
        }
        let to = match level {
            Level::Low => Point {
                n2: 2,
                turbo: false,
                half: false,
                ..was
            },
            Level::Deep => DEEP,
        };
        if to.turbo_khz() != level.khz() {
            return Err(self.back(c).map(|()| Refused::Clock));
        }
        if c.point() != to {
            self.clock = Some(was);
            if !c.change(to) || c.point() != to {
                return Err(self.back(c).map(|()| Refused::Clock));
            }
        }
        self.volts = Some(found);
        self.level = level;
        c.put(LOW);
        let at = c.code();
        if at != LOW {
            return Err(self.back(c).map(|()| Refused::Down(at)));
        }
        if level == Level::Deep {
            c.put38(false);
            let at = c.code();
            if at != DEEP_CODE {
                return Err(self.back(c).map(|()| Refused::Down(at)));
            }
        }
        Ok(())
    }

    /// The voltage alone, settled and read back; the clock stays.
    ///
    /// # Errors
    /// [`Stuck`]: the pins don't read the code found.
    pub fn raise(&mut self, c: &mut impl Core) -> Result<(), Stuck> {
        let Some(to) = self.volts else {
            return Ok(());
        };
        for _ in 0..TRIES {
            // first: every code from here to `to` has it high
            if c.code().0 & 4 == 0 {
                c.put38(true);
                // not taken: the other two would make a code of nobody's
                if c.code().0 & 4 == 0 {
                    continue;
                }
            }
            c.put(to);
            c.settle();
            if c.code() == to {
                self.volts = None;
                return Ok(());
            }
        }
        Err(Stuck)
    }

    /// Up: the voltage, then the clock as found.
    ///
    /// # Errors
    /// [`Stuck`]; the clock then stays as slow as it is.
    pub fn back(&mut self, c: &mut impl Core) -> Result<(), Stuck> {
        self.raise(c)?;
        if let Some(p) = self.clock
            && c.change(p)
            && c.point() == p
        {
            self.clock = None;
        }
        Ok(())
    }
}

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
mod target {
    use super::{Code, Core, DEEP_BUILT, LOW_KHZ, Level, Point, QUIET_MS, Refused, State, Stuck};
    use crate::vcore;
    use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    use rp_hal_pxa27x::{clocks, diag, hosts, rt};

    struct X51v;

    impl Core for X51v {
        fn pins_ours(&self) -> bool {
            vcore::PINS.into_iter().all(diag::pin_is_plain_output)
        }
        fn code(&self) -> Code {
            let [a, b, c] = vcore::PINS.map(diag::pin_level);
            Code::from_levels(a, b, c)
        }
        fn put(&mut self, to: Code) {
            if TEST && DEAD.load(Relaxed) {
                return;
            }
            let [a, b, _] = to.levels();
            diag::put_core_volt_pins(a, b);
            clocks::order_note(0);
        }
        fn put38(&mut self, high: bool) {
            if TEST && DEAD.load(Relaxed) {
                return;
            }
            diag::put_core_volt_pin38(high);
            clocks::order_note(0);
        }
        fn settle(&mut self) {
            rt::delay_us(vcore::RAISE_SETTLE_US);
        }
        fn point(&self) -> Point {
            clocks::read().point()
        }
        fn change(&mut self, to: Point) -> bool {
            // up only after a raise ([`State::back`]): the ceiling's own
            // raise would come back in here
            if to.turbo_khz() > LOW_KHZ {
                clocks::ceiling_off();
            }
            clocks::change(to)
        }
    }

    static STATE: rt::Global<State> = rt::Global::new(State::new());
    /// Raises a touch or a faster clock asked for, all told.
    static RAISES: AtomicU32 = AtomicU32::new(0);

    /// The emulator's check (`cargo xtask emu-volts`): the pins can be made
    /// to stay as they are, so the way up fails.
    const TEST: bool = option_env!("RP_LOW_VOLTS_TEST").is_some();
    static DEAD: AtomicBool = AtomicBool::new(false);

    /// [`TEST`]'s fault, from now on.
    pub fn test_dead_pins() {
        if TEST {
            DEAD.store(true, Relaxed);
        }
    }

    /// The code the pins read now, for the log.
    #[must_use]
    pub fn code() -> Code {
        X51v.code()
    }

    /// Runs with interrupts masked and never logs: also called from the
    /// abort handler.
    fn with<R>(f: impl FnOnce(&mut State, &mut X51v) -> R) -> R {
        STATE.with(|s| {
            let now = rt::ticks();
            LOW_FOR.with(|(all, seen)| {
                if s.volts.is_some() {
                    *all += u64::from(now.wrapping_sub(*seen));
                }
                *seen = now;
            });
            f(s, &mut X51v)
        })
    }

    /// Ticks spent low since last taken, and when last counted: at each call
    /// here, so at least once a pass while down is asked for (the timer goes
    /// round in 22 minutes).
    static LOW_FOR: rt::Global<(u64, u32)> = rt::Global::new((0, 0));

    /// How long the voltage was low since last asked, ms.
    pub fn low_ms() -> u32 {
        let was = rt::irqs_enabled_now();
        rt::irq_disable();
        let _ = with(|s, _| s.volts.is_some());
        let t = LOW_FOR.with(|(all, _)| core::mem::take(all));
        if was {
            rt::irq_enable();
        }
        (t / u64::from(rt::TICK_HZ / 1000)) as u32
    }

    /// The checks' builds that play the cable out keep what raised it, too:
    /// a count alone named nobody (emu-volts, 2026-12-28: three times in 75 s
    /// of the standby clock, with two lines logged).
    const NAMES: bool = option_env!("RP_TODAY_WAKE_LOG").is_some();
    /// The devices' openings as it last went down, the raises kept since
    /// asked and how many: when (ticks), and the opening's code and address,
    /// or none, a faster clock's.
    static RAISERS: rt::Global<(u32, [(u32, Option<(u32, u32)>); 8], usize)> =
        rt::Global::new((0, [(0, None); 8], 0));

    /// What raised it since the last call, the first eight, to `f`: ms ago,
    /// and the opening's place in the code and address, or none.
    pub fn raisers(mut f: impl FnMut(u32, Option<(u32, u32)>)) {
        if NAMES {
            let (_, list, n) = RAISERS.with(|r| (r.0, r.1, core::mem::take(&mut r.2)));
            let now = rt::ticks();
            for (at, who) in list.into_iter().take(n) {
                f(now.wrapping_sub(at) / (rt::TICK_HZ / 1000), who);
            }
        }
    }

    /// `clocks`' ceiling reached, or a device opened that must not run low.
    fn raise_now() {
        RAISES.fetch_add(1, Relaxed);
        if NAMES {
            let (n, last) = hosts::faults();
            let at = rt::ticks();
            RAISERS.with(|r| {
                if let Some(slot) = r.1.get_mut(r.2) {
                    let who = last.filter(|_| n != r.0).map(|(pc, addr, _)| (pc, addr));
                    *slot = (at, who);
                    r.2 += 1;
                }
            });
        }
        if with(|s, c| s.raise(c)).is_err() {
            stuck();
        }
        clocks::ceiling_off();
    }

    /// The voltage would not come up: only the hardware watchdog's reset
    /// ends it, two seconds on. Interrupts are masked and the run limit off,
    /// so nothing can feed it here.
    fn stuck() -> ! {
        rt::irq_disable();
        rt::disarm_run_limit();
        rt::watchdog().feed(2 * rt::TICK_HZ);
        loop {
            let _ = with(|s, c| s.raise(c));
        }
    }

    /// Down to `level`'s clock and Dell's voltage for it.
    ///
    /// # Errors
    /// [`Refused`], everything as it was found.
    pub fn down(level: Level) -> Result<(), Refused> {
        go_down(level, || hosts::busy(QUIET_MS * (rt::TICK_HZ / 1000)))
            .unwrap_or_else(|Stuck| stuck())
    }

    /// [`down`] in a program with no threads (`hosts::busy_alone`). Nothing
    /// raises the voltage there for a card or the sound: the caller has
    /// settled both cards, and touches neither until [`up`].
    ///
    /// # Errors
    /// As [`down`].
    pub fn down_alone(level: Level) -> Result<(), Refused> {
        go_down(level, hosts::busy_alone).unwrap_or_else(|Stuck| {
            stay_slow(level);
            Err(Refused::StaysLow)
        })
    }

    /// [`up`] for [`down_alone`]'s program. `false`: the pins would not come
    /// up. No reset then, which ends at Dell's restore screen: the clock
    /// stays where this voltage is Dell's own for it, for good
    /// (`clocks::hold`). The program must stop where it is: the loader
    /// doesn't know the voltage is low.
    pub fn up_alone() -> bool {
        let was = rt::irqs_enabled_now();
        rt::irq_disable();
        let up = with(|s, c| s.raise(c)).is_ok();
        if up {
            clocks::ceiling_off();
            let _ = with(|s, c| s.back(c));
        } else {
            stay_slow(with(|s, _| s.level));
        }
        if was {
            rt::irq_enable();
        }
        up
    }

    fn stay_slow(level: Level) {
        clocks::hold(level.khz());
    }

    /// `Err(Stuck)`: low, and the pins would not come back up.
    fn go_down(level: Level, busy: fn() -> u32) -> Result<Result<(), Refused>, Stuck> {
        if level == Level::Deep && !DEEP_BUILT {
            return Ok(Err(Refused::NotShown));
        }
        let was = rt::irqs_enabled_now();
        rt::irq_disable();
        // a kept opening comes back at a thread's switch without a fault, so
        // none may be there when it goes down
        let busy = busy();
        if busy != 0 {
            if was {
                rt::irq_enable();
            }
            return Ok(Err(Refused::Busy {
                card: busy & hosts::Host::Storage.bits() != 0,
                sound: busy & hosts::Host::Audio.bits() != 0,
            }));
        }
        if NAMES {
            RAISERS.with(|r| r.0 = hosts::faults().0);
        }
        // before the pins: from the first low instant a touch raises
        clocks::ceiling(level.khz(), raise_now);
        let r = with(|s, c| s.down(c, level));
        if r.is_err() {
            clocks::ceiling_off();
        }
        if was {
            rt::irq_enable();
        }
        match r {
            Ok(()) => Ok(Ok(())),
            Err(Ok(why)) => Ok(Err(why)),
            Err(Err(Stuck)) => Err(Stuck),
        }
    }

    /// The voltage and the clock as found before [`down`]; nothing if they
    /// are.
    pub fn up() {
        let was = rt::irqs_enabled_now();
        rt::irq_disable();
        if with(|s, c| s.raise(c)).is_err() {
            stuck();
        }
        clocks::ceiling_off();
        let _ = with(|s, c| s.back(c));
        if was {
            rt::irq_enable();
        }
    }

    /// How far down the voltage is now, if it is.
    #[must_use]
    pub fn at() -> Option<Level> {
        with(|s, _| s.volts.map(|_| s.level))
    }

    /// Whether the voltage is low now.
    #[must_use]
    pub fn is_low() -> bool {
        with(|s, _| s.volts.is_some())
    }

    /// How often something raised it by itself ([`raise_now`]).
    #[must_use]
    pub fn raises() -> u32 {
        RAISES.load(Relaxed)
    }
}

#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub use target::{
    at, code, down, down_alone, is_low, low_ms, raisers, raises, test_dead_pins, up, up_alone,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// A core that stops the test at the first moment its PLL is too fast
    /// for its pins, whatever the step.
    struct Fake {
        code: Code,
        point: Point,
        ours: bool,
        /// Pin writes, and the one from which they have no effect.
        puts: u32,
        dead_from: u32,
        /// The way down lands here instead.
        lands: Option<Code>,
        settled: bool,
        /// Changes refused from this one on.
        changes: u32,
        refuse_from: u32,
        /// Every write so far, and the one that is lost.
        writes: u32,
        lost: u32,
    }

    fn standby() -> Point {
        Point {
            turbo: false,
            ..rp_hal_pxa27x::clocks::POINTS[6].1
        }
    }

    fn fake() -> Fake {
        Fake {
            code: Code(0b111),
            point: standby(),
            ours: true,
            puts: 0,
            dead_from: u32::MAX,
            lands: None,
            settled: true,
            changes: 0,
            refuse_from: u32::MAX,
            writes: 0,
            lost: u32::MAX,
        }
    }

    impl Fake {
        fn sound(&self) {
            assert!(
                self.code
                    .covers(Code::for_turbo_khz(self.point.turbo_khz())),
                "{:?} at {} kHz",
                self.code,
                self.point.turbo_khz()
            );
        }
    }

    impl Core for Fake {
        fn pins_ours(&self) -> bool {
            self.ours
        }
        fn code(&self) -> Code {
            self.code
        }
        fn put(&mut self, to: Code) {
            self.puts += 1;
            self.writes += 1;
            if self.puts >= self.dead_from || self.writes == self.lost {
                return;
            }
            // these two pins alone
            let to = Code(to.0 & 3 | self.code.0 & 4);
            self.settled &= !to.covers(self.code) || to == self.code;
            self.code = if to == LOW {
                self.lands.unwrap_or(to)
            } else {
                to
            };
            if self.lands.is_none() {
                self.sound();
            }
        }
        fn put38(&mut self, high: bool) {
            self.puts += 1;
            self.writes += 1;
            if self.puts >= self.dead_from || self.writes == self.lost {
                return;
            }
            let to = Code(self.code.0 & 3 | u8::from(high) << 2);
            self.settled &= !to.covers(self.code) || to == self.code;
            self.code = to;
            if self.lands.is_none() {
                assert!(to.dell_label_mv().is_some(), "{to:?} is none of Dell's");
                self.sound();
            }
        }
        fn settle(&mut self) {
            self.settled = true;
        }
        fn point(&self) -> Point {
            self.point
        }
        fn change(&mut self, to: Point) -> bool {
            self.changes += 1;
            self.writes += 1;
            if self.changes >= self.refuse_from || self.writes == self.lost {
                return false;
            }
            assert!(self.settled, "a clock change before the raise settled");
            self.point = to;
            self.sound();
            true
        }
    }

    #[test]
    fn down_and_back_leave_everything_as_found() {
        let (mut c, mut s) = (fake(), State::new());
        for _ in 0..3 {
            assert_eq!(s.down(&mut c, Level::Low), Ok(()));
            assert_eq!((c.code, c.point.turbo_khz()), (LOW, LOW_KHZ));
            // a stray turbo bit is still 208 MHz
            assert_eq!(c.point.with_turbo(true).core_khz(), LOW_KHZ);
            assert_eq!(s.back(&mut c), Ok(()));
            assert_eq!((c.code, c.point), (Code(0b111), standby()));
            assert_eq!(s, State::new());
        }
        // up with nothing down: nothing written
        let puts = c.puts;
        assert_eq!(s.back(&mut c), Ok(()));
        assert_eq!(c.puts, puts);
    }

    #[test]
    fn a_raise_alone_keeps_the_clock_and_goes_down_again() {
        let (mut c, mut s) = (fake(), State::new());
        s.down(&mut c, Level::Low).expect("down");
        s.raise(&mut c).expect("up");
        assert_eq!((c.code, c.point.turbo_khz()), (Code(0b111), LOW_KHZ));
        let changes = c.changes;
        s.down(&mut c, Level::Low).expect("down again");
        assert_eq!((c.code, c.changes), (LOW, changes));
        s.back(&mut c).expect("back");
        assert_eq!((c.code, c.point), (Code(0b111), standby()));
    }

    #[test]
    fn pins_not_as_expected_are_never_written() {
        for (code, ours) in [
            (0b111, false),
            (0b110, true),
            (0b011, true),
            (0b000, true),
            (0b100, true),
        ] {
            let (mut c, mut s) = (fake(), State::new());
            c.code = Code(code);
            c.ours = ours;
            assert_eq!(
                s.down(&mut c, Level::Low),
                Err(Ok(Refused::Pins(Code(code))))
            );
            assert_eq!((c.puts, c.changes), (0, 0));
        }
    }

    #[test]
    fn a_refused_clock_leaves_the_voltage() {
        let (mut c, mut s) = (fake(), State::new());
        c.refuse_from = 1;
        assert_eq!(s.down(&mut c, Level::Low), Err(Ok(Refused::Clock)));
        assert_eq!((c.code, c.puts), (Code(0b111), 0));
    }

    #[test]
    fn a_wrong_landing_goes_straight_back_up() {
        for wrong in [0b000, 0b101, 0b010] {
            let (mut c, mut s) = (fake(), State::new());
            c.lands = Some(Code(wrong));
            assert_eq!(
                s.down(&mut c, Level::Low),
                Err(Ok(Refused::Down(Code(wrong))))
            );
            assert_eq!((c.code, c.point), (Code(0b111), standby()));
        }
    }

    #[test]
    fn pins_that_stay_low_never_meet_a_faster_clock() {
        let (mut c, mut s) = (fake(), State::new());
        s.down(&mut c, Level::Low).expect("down");
        c.dead_from = c.puts + 1;
        let changes = c.changes;
        assert_eq!(s.back(&mut c), Err(Stuck));
        assert_eq!(c.changes, changes, "the clock was asked for");
        // a raise that works later still finds what to go back to
        c.dead_from = u32::MAX;
        assert_eq!(s.back(&mut c), Ok(()));
        assert_eq!((c.code, c.point), (Code(0b111), standby()));
    }

    #[test]
    fn deep_is_dells_own_104_at_his_own_voltage() {
        // the table's entry 1, read in the ROM (docs/hw/clocks.md)
        assert_eq!((DEEP.cccr(0x0200_0310), DEEP.clkcfg()), (0x108, 0));
        assert_eq!(DEEP_CODE.dell_label_mv(), Some(0x41A));
        assert_eq!((DEEP.core_khz(), DEEP.mem_khz()), (104_000, 104_000));
        assert!(DEEP.legal());
        // in a kit's build, which has to be allowed it by the last start
        assert!(DEEP_BUILT == crate::savings::built(crate::savings::DEEP, false));
    }

    #[test]
    fn deep_and_back_by_dells_codes_only() {
        let (mut c, mut s) = (fake(), State::new());
        for _ in 0..3 {
            assert_eq!(s.down(&mut c, Level::Deep), Ok(()));
            assert_eq!((c.code, c.point), (DEEP_CODE, DEEP));
            // a device touched: the voltage alone, all the way
            s.raise(&mut c).expect("up");
            assert_eq!((c.code, c.point), (Code(0b111), DEEP));
            s.down(&mut c, Level::Deep).expect("down again");
            // a radio on: up to the first level, never straight across
            s.down(&mut c, Level::Low).expect("less deep");
            assert_eq!((c.code, c.point.turbo_khz()), (LOW, LOW_KHZ));
            s.down(&mut c, Level::Deep).expect("deeper");
            assert_eq!(s.back(&mut c), Ok(()));
            assert_eq!((c.code, c.point), (Code(0b111), standby()));
        }
    }

    /// Each write of the way down and up lost once, by turns: the clock is
    /// never faster than the pins carry (the fake stops the test there), and
    /// it ends as it was found.
    #[test]
    fn any_one_step_lost_ends_as_it_was_found() {
        for level in [Level::Low, Level::Deep] {
            let (mut c, mut s) = (fake(), State::new());
            s.down(&mut c, level).expect("down");
            let down = c.writes;
            s.back(&mut c).expect("up");
            let all = c.writes;
            for lost in 1..=all {
                let (mut c, mut s) = (fake(), State::new());
                c.lost = lost;
                let r = s.down(&mut c, level);
                assert_eq!(r.is_err(), lost <= down, "{level:?}, write {lost}");
                if r.is_err() {
                    assert_eq!((c.code, c.point), (Code(0b111), standby()), "{lost}");
                }
                // (a clock not put back is asked for again)
                s.back(&mut c).expect("up");
                s.back(&mut c).expect("up");
                assert_eq!((c.code, c.point), (Code(0b111), standby()), "{lost}");
            }
        }
    }

    #[test]
    fn dead_pins_at_104_never_meet_a_faster_clock() {
        for dead in 1..=2 {
            let (mut c, mut s) = (fake(), State::new());
            s.down(&mut c, Level::Deep).expect("down");
            c.dead_from = c.puts + dead;
            assert_eq!(s.back(&mut c), Err(Stuck));
            assert_eq!(c.point, DEEP);
        }
    }

    // The fake itself: each order broken on purpose is caught.
    #[test]
    #[should_panic(expected = "at 624000 kHz")]
    fn the_voltage_before_the_clock_down_is_caught() {
        fake().put(LOW);
    }

    #[test]
    #[should_panic(expected = "at 208000 kHz")]
    fn the_last_pin_before_104_is_caught() {
        let (mut c, mut s) = (fake(), State::new());
        s.down(&mut c, Level::Low).expect("down");
        c.put38(false);
    }

    #[test]
    #[should_panic(expected = "a clock change before the raise settled")]
    fn the_clock_up_before_the_settle_is_caught() {
        let (mut c, mut s) = (fake(), State::new());
        s.down(&mut c, Level::Deep).expect("down");
        c.put38(true);
        c.put(Code(0b111));
        c.change(standby());
    }

    #[test]
    #[should_panic(expected = "at 624000 kHz")]
    fn the_clock_up_before_the_voltage_is_caught() {
        let (mut c, mut s) = (fake(), State::new());
        s.down(&mut c, Level::Deep).expect("down");
        c.change(standby());
    }
}
