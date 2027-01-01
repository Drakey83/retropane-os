//! Standby and waking by the clock (`RP_POWER_STANDBY`; R136, R372,
//! ADR-0031 D3). **The owner must be there:** the one standby
//! of 2026-12-28 was ended by the reset button, not yet by its alarm.
//!
//! First, each by itself: the way down and up, the alarm with the chip
//! awake, the screen off and on. Then three standbys with the screen off,
//! ended by the clock's alarm (3, 5 and 20 s), then one the
//! power button may end within 20 s. Each is named and on the card before
//! it starts, and the first BAD ends the run. It is refused at a clock or a
//! voltage Intel doesn't give for standby (`standby::fit`). After each: did it wake on its second, did the 3.25 MHz timer
//! stand still (standby) or run (only idle), is SDRAM as it was, is the
//! core at its clock, and is every power register as found.
//!
//! Each trip goes down to 208 MHz at Dell's 1,163 mV first and comes back up
//! after ([`rp_hal_x51v::lowstandby`], ADR-0031's proposed amendment of
//! 2026-12-27); one trip without the standby comes before the first with it.

use core::fmt::Write;

use rp_drv_pxa_gpio::Gpio;
use rp_drv_pxa_pwm::Backlight;
use rp_hal_pxa27x::{Mmio, clocks, diag, rt, rtc, standby};
use rp_hal_x51v::lowstandby::{self, Step};
use rp_hal_x51v::{cardsink, devices, lowvolt, panel, vcore};

/// Printed when every step ran.
pub const MARKER: &str = "RETROPANE-POWER-STANDBY";

/// SDRAM written before the first standby and read after each.
const KEEP: usize = 1024 * 1024;

pub type Cpld = rp_drv_cpld::Cpld<Mmio, rp_drv_cpld::handover::Table<'static>>;

/// The panel and its light, off around each standby (ADR-0031): the 2700G's
/// picture stops with the processor, and a panel left up then stands still
/// with its supplies on (seen on the X51v 2026-12-28, the text fading away).
pub struct Screen<B: panel::Board = Wires> {
    pub wires: B,
    light: Backlight<Mmio>,
}

/// How far the panel's order is, and the light's counts as found: here and
/// not in [`Screen`], so a crash halfway goes on from there.
static PANEL: rt::Global<Option<(panel::Panel, u32)>> = rt::Global::new(None);

pub struct Wires {
    pub cpld: Cpld,
    pub gpio: Gpio<Mmio>,
}

/// The panel's supplies, pins and type as they are.
pub fn look(cpld: &mut Cpld, gpio: &mut Gpio<Mmio>) -> panel::Found {
    struct Wait;
    impl rp_drv_cpld::Delay for Wait {
        fn delay_us(&mut self, us: u32) {
            rt::delay_us(us);
        }
    }
    panel::Found {
        supplies: cpld.shadow(panel::SUPPLIES),
        more: cpld.shadow(panel::MORE),
        pins_plain: panel::PINS
            .iter()
            .all(|&p| gpio.is_output(p) && gpio.function(p) == 0),
        sharp: cpld.panel(&mut Wait) == rp_drv_cpld::Panel::Sharp37Vga,
    }
}

impl panel::Board for Wires {
    fn cpld(&mut self, reg: usize, bit: u16, on: bool) {
        if on {
            self.cpld.set(reg, bit);
        } else {
            self.cpld.clear(reg, bit);
        }
    }
    fn pin(&mut self, pin: u8, high: bool) {
        self.gpio.write(pin, high);
    }
    fn edge(&mut self) {
        rt::delay_us(1);
    }
}

impl<B: panel::Board> Screen<B> {
    /// `found`: [`look`]'s, taken before the board went into `wires`.
    pub fn found(wires: B, found: panel::Found, pwm: Mmio) -> Result<Self, panel::Found> {
        let mut light = Backlight::new(pwm);
        let is = panel::Panel::found(found).ok_or(found)?;
        let on = light.duty().0;
        PANEL.with(|p| *p = Some((is, on)));
        Ok(Self { wires, light })
    }

    /// The light alone off; [`Self::turn`] finishes it and puts it back.
    pub fn light_off(&mut self) {
        self.light.set_on(0);
    }

    /// The light, then the panel, by Dell's order; or the panel, then the
    /// light. Whether it got there.
    pub fn turn(&mut self, off: bool) -> bool {
        let Some(on) = PANEL.with(|p| p.as_ref().map(|p| p.1)) else {
            return false;
        };
        if off {
            self.light.set_on(0);
            // (a cycle of the light and more: it is dark)
            rt::delay_us(20_000);
        }
        let mut now = PANEL.with(|p| p.as_ref().map_or(0, |p| p.0.now()));
        while let Some(ms) = PANEL.with(|p| p.as_mut()?.0.step(off, now, &mut self.wires)) {
            rt::delay_us(ms * 1_000);
            now = now.wrapping_add(ms);
        }
        let there = PANEL.with(|p| {
            p.as_ref()
                .is_some_and(|p| if off { p.0.dark() } else { p.0.lit() })
        });
        if !off {
            self.light.set_on(on);
        }
        there
    }
}

/// The screen on again from a way that never goes back ([`stay`], a crash).
fn screen_back() {
    // (no other run of this image turns it off: their crash path stays small)
    if option_env!("RP_POWER_STANDBY").is_none()
        || PANEL.with(|p| p.as_ref().is_none_or(|p| p.0.lit()))
    {
        return;
    }
    if let Some(gpio) = rt::emergency_gpio()
        && let Some((bus, table)) = devices::emergency_cpld()
        && let Some(pwm) = rt::emergency_pwm0()
    {
        let (cpld, _) = rp_drv_cpld::Cpld::adopt(bus, table);
        Screen {
            wires: Wires {
                cpld,
                gpio: Gpio::new(gpio),
            },
            light: Backlight::new(pwm),
        }
        .turn(false);
        let lit = PANEL.with(|p| p.as_ref().is_some_and(|p| p.0.lit()));
        let _ = writeln!(
            devices::RunLog,
            "  the panel on again by the way out: {lit}"
        );
    }
}

fn word(i: usize) -> [u8; 4] {
    (i as u32).wrapping_mul(0x9E37_79B1).to_le_bytes()
}

/// The voltage's code on its three pins now.
fn code() -> u32 {
    [38, 4, 3]
        .iter()
        .fold(0, |c, p| c << 1 | u32::from(diag::pin_level(*p)))
}

/// The emulator's crash with the panel off, not with the voltage low.
const CRASH_DARK: bool = option_env!("RP_POWER_STANDBY_DARK").is_some();

/// The X51v for [`lowstandby::trip`]. A line is a card write, and none may
/// happen while the voltage is low: the log is held off the cards
/// (`cardsink::hold`) from before it goes down until it is up, on a crash too.
///
/// The second field runs first thing after the wake (`draw`'s reading).
pub struct Real<'a, W: Write>(pub &'a mut W, pub Option<&'a mut dyn FnMut()>);

impl<W: Write> lowstandby::Board for Real<'_, W> {
    fn pins_plain(&self) -> bool {
        vcore::PINS.into_iter().all(diag::pin_is_plain_output)
    }
    fn asleep(&self, word: usize) -> u32 {
        standby::pins_asleep(word)
    }
    fn put_asleep(&mut self, word: usize, value: u32) {
        standby::put_pins_asleep(word, value);
    }
    fn say(&mut self, step: Step) {
        let _ = writeln!(self.0, "  next: {step:?}");
        if lowvolt::is_low() {
            // (in memory, and no look at a card either)
            return;
        }
        cardsink::flush();
        // no command left on either card as its clock stops
        cardsink::settle_sd();
        cardsink::settle_cf();
    }
    fn down(&mut self) -> bool {
        cardsink::hold(true);
        let r = lowvolt::down_alone(lowvolt::Level::Low);
        if r == Err(lowvolt::Refused::StaysLow) {
            stay(self.0);
        }
        if let Err(why) = r {
            cardsink::hold(false);
            let _ = writeln!(self.0, "  the voltage stayed up: {why:?}");
            return false;
        }
        // (the emulator's faults: pins that never come up again, and a crash)
        if option_env!("RP_POWER_STANDBY_STUCK").is_some() {
            lowvolt::test_dead_pins();
        }
        if option_env!("RP_POWER_STANDBY_CRASH").is_some() && !CRASH_DARK {
            rp_image::crash(format_args!("FORCED while the voltage is low"));
        }
        true
    }
    fn up(&mut self) -> bool {
        if !lowvolt::up_alone() {
            stay(self.0);
        }
        cardsink::hold(false);
        true
    }
    fn enter(
        &mut self,
        seconds: u32,
        button: bool,
        asleep: [u32; 2],
    ) -> Result<standby::Woke, standby::Refused> {
        // the run limit from its start: a chip that only idles counts it
        rt::check_in();
        let w = standby::enter(seconds, button, asleep);
        if let Some(first) = self.1.as_mut() {
            first();
        }
        rt::check_in();
        w
    }
}

/// What [`stay`] shows.
const STUCK: &str = "\n\n\nThe voltage did not come back up.\n\nPRESS RESET NOW.\n\n\n";

/// The voltage would not come back up: here for good, at the slow clock it is
/// enough for, until the reset button. Not home: the loader doesn't know of
/// it, keeps a log on the card and may raise the clock. No reset by itself
/// either, which ends at Dell's restore screen. Neither card is written: the
/// log up to this trip is on it.
pub fn stay(out: &mut impl Write) -> ! {
    // (held already, and once more costs nothing)
    cardsink::hold(true);
    // there to be read
    screen_back();
    let _ = writeln!(out, "{STUCK}");
    rt::irq_disable();
    rt::disarm_run_limit();
    let mut said = 0;
    loop {
        rt::watchdog().feed(rp_hal_pxa27x::soc::PRESENT_TICKS);
        // (in memory alone, and few)
        if said < 30 {
            said += 1;
            let _ = writeln!(
                devices::RunLog,
                "held: the pins {:03b}, {} MHz",
                code(),
                clocks::read().point().core_khz() / 1000
            );
        }
        for _ in 0..10 {
            rt::delay_us(1_000_000);
        }
    }
}

/// On a crash, before its report and before the clock goes back up: the
/// voltage up, or [`stay`]. The report's card write comes after.
pub fn rescue() {
    if !lowvolt::is_low() {
        screen_back();
        return;
    }
    let up = lowvolt::up_alone();
    screen_back();
    if !up {
        let mut out = devices::RunLog;
        if let Some((regs, vram)) = devices::emergency_mbx() {
            let mut c = rp_drv_mbx_display::crash::emergency_console(
                regs,
                vram,
                (0, 0),
                (480, 640),
                2,
                (0xFFFF, 0x0000),
            );
            // (the screen first; the log's copy is stay's own)
            let _ = write!(c, "{STUCK}");
        }
        stay(&mut out);
    }
    cardsink::hold(false);
    let _ = writeln!(
        devices::RunLog,
        "  the voltage raised by the way out, code {:03b}, before the report",
        code()
    );
}

/// Whether the clocks are back as found. A change sets the SDRAM's refresh
/// interval by the rule (`clocks::dri`), and the one found, Dell's, is a step
/// shorter: any up to the rule's refreshes every row in time.
pub fn as_found(before: clocks::Raw, now: clocks::Raw) -> bool {
    let rule = clocks::dri(now.point().mem_khz(), clocks::sdram_rows(now.mdcnfg));
    let of = |r: clocks::Raw| clocks::Raw {
        mdrefr: r.mdrefr & !clocks::MDREFR_DRI,
        ..r
    };
    of(now) == of(before) && (1..=rule).contains(&(now.mdrefr & clocks::MDREFR_DRI))
}

/// The alarm alone, the chip awake: set 3 s ahead as a standby sets it, and
/// waited for twice as long. Without a match here no standby is tried.
pub fn alarm_comes(out: &mut impl Write) -> bool {
    let mut alarm = rtc::Alarm::take();
    let from = alarm.set_ahead(3);
    let set = alarm.seen();
    let t0 = rt::ticks();
    while !alarm.matched() && rt::ticks().wrapping_sub(t0) < 6 * rt::TICK_HZ {
        rt::check_in();
    }
    let now = alarm.seen();
    let ms = rt::ticks().wrapping_sub(t0) / (rt::TICK_HZ / 1000);
    alarm.give_back();
    let ok = from.is_some_and(|f| now[2] & rtc::AL != 0 && now[0].wrapping_sub(f) == 3);
    let _ = writeln!(
        out,
        "  {} the alarm comes with the chip awake: {ms} ms after {from:?}; RCNR, RTAR, RTSR {set:08x?}, then {now:08x?}",
        if ok { "ok " } else { "BAD" }
    );
    ok
}

/// So long to read a step's line before the screen goes off.
const READ_US: u32 = 4_000_000;

/// `RP_POWER_STANDBY_BUTTON` (its screen has what to do and nothing else,
/// every other line is the log's): one standby alone, a minute long, that the
/// power button ends: one thing to do, told long before (the run of
/// 2026-12-28 asked for it last of four and too fast to follow).
pub const BUTTON: bool = option_env!("RP_POWER_STANDBY_BUTTON").is_some();
const ASK: &[(u32, bool)] = if BUTTON {
    &[(if crate::image::QUICK { 3 } else { 60 }, true)]
} else {
    &[(3, false), (5, false), (20, false), (20, true)]
};

pub fn run(
    out: &mut impl Write,
    ram: &mut [u8],
    mut cpld: Cpld,
    mut gpio: Gpio<Mmio>,
    pwm: Mmio,
    mut page: impl FnMut(&str),
) {
    let n = ASK.len();
    let mut bad = 0;
    let mut stood = 0;
    let mut by_button = false;
    page("Getting ready.\n\n\nNothing to do yet.\nWait for the next page.");
    let _ = writeln!(
        out,
        "{}",
        if BUTTON {
            "RetroPane standby: the POWER BUTTON test."
        } else {
            "RetroPane standby. Asleep 3 s, 5 s, 20 s, then up to 20 s more."
        }
    );
    for (i, w) in ram[..KEEP].chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&word(i));
    }
    let _ = writeln!(out, "  the clocks on: CKEN {:08x}", rt::clock_enables());
    let mut asleep = [0; 4];
    for (w, v) in asleep.iter_mut().enumerate() {
        let _ = writeln!(out, "  reading PGSR{w}, the pins' levels in standby");
        cardsink::flush();
        *v = standby::pins_asleep(w);
        let [plain, other] = standby::pins_moving(w, *v);
        let _ = writeln!(
            out,
            "  PGSR{w} {v:08x}: not the level now of the plain outputs {plain:08x}, of the others {other:08x}"
        );
    }
    let _ = writeln!(
        out,
        "  the voltage pins' code in standby: {:03b}",
        standby::voltage_code([asleep[0], asleep[1], 0, 0])
    );
    let regs = standby::Wake::read();
    let before = clocks::read();
    let volts = code();
    let khz = before.point().core_khz();
    let _ = writeln!(out, "  as found: {regs:08x?}, {} MHz", khz / 1000);
    let mut ran = 0;
    // the pins' levels and the voltage down and up, no standby in between
    let (first, up) = lowstandby::trip(&mut Real(out, None), None, false);
    let ok = first == Ok(None) && up && code() == volts && as_found(before, clocks::read());
    bad += u32::from(!ok);
    let _ = writeln!(
        out,
        "  {} the way down and up without a standby{}",
        if ok { "ok " } else { "BAD" },
        if ok { ": PASS" } else { ", so none is tried" }
    );
    if let Err(why) = first {
        let _ = writeln!(out, "  why: {why:?}");
    }
    if !ok {
        let _ = writeln!(
            out,
            "  the pins {volts:?}, now {:?}; the clock {before:08x?}, now {:08x?}",
            code(),
            clocks::read()
        );
    }
    if bad == 0 {
        bad += u32::from(!alarm_comes(out));
        cardsink::flush();
    }
    let seen = look(&mut cpld, &mut gpio);
    let mut screen = match Screen::found(Wires { cpld, gpio }, seen, pwm) {
        Ok(s) => s,
        Err(f) => {
            let _ = writeln!(
                out,
                "  BAD the panel isn't as Dell's order expects: {f:?}\n{MARKER}: 0 steps, 1 BAD, 0 in standby"
            );
            cardsink::flush();
            return;
        }
    };
    if bad == 0 && !BUTTON {
        let _ = writeln!(out, "The screen goes DARK about 4 s now, on purpose.");
        cardsink::flush();
        rt::check_in();
        rt::delay_us(READ_US);
        let off = screen.turn(true);
        if CRASH_DARK {
            rp_image::crash(format_args!("FORCED while the panel is dark"));
        }
        rt::delay_us(3_000_000);
        let on = screen.turn(false);
        rt::check_in();
        bad += u32::from(!(off && on));
        let _ = writeln!(
            out,
            "  {} the screen off {off}, and on again {on}",
            if off && on { "ok " } else { "BAD" }
        );
    }
    // (what each standby must bring back, its refresh interval too)
    let before = clocks::read();
    cardsink::flush();
    for (k, (secs, button)) in ASK.iter().copied().enumerate() {
        if bad != 0 {
            break;
        }
        if BUTTON {
            page(
                "In 15 seconds the screen\nturns grey.\n\n\nTHEN press the\nPOWER button once.\n\n\nYou have a minute.\nNothing else to do.",
            );
        } else {
            let _ = writeln!(
                out,
                "step {} of {n}: DARK about {} s{}",
                k + 1,
                secs + 3,
                if button {
                    " at most: once dark for 5 s, PRESS THE POWER BUTTON once"
                } else {
                    ", then awake by itself"
                }
            );
        }
        cardsink::flush();
        for _ in 0..if BUTTON { 15_000_000 / READ_US + 1 } else { 1 } {
            rt::check_in();
            rt::delay_us(READ_US);
        }
        rt::check_in();
        if !screen.turn(true) {
            let back = screen.turn(false);
            let _ = writeln!(out, "  BAD the screen did not go off; back: {back}");
            bad += 1;
            continue;
        }
        let trip = lowstandby::trip(&mut Real(out, None), Some(secs), button);
        // the timer may have begun again: the hardware reset's match is set
        // from where it is now, before anything waits
        rt::check_in();
        let lit = screen.turn(false);
        let w = match trip {
            (Ok(Some(w)), true) => w,
            (r, up) => {
                let _ = writeln!(out, "  BAD {r:?}, the voltage back up: {up}");
                bad += 1;
                continue;
            }
        };
        ran += 1;
        by_button = w.edges & 1 != 0 && !w.by_alarm;
        // the pins are the GPIO's again (PH cleared): the clock as found, or
        // the loader gets a slow core; never on another voltage than it had
        let held = code() == volts;
        let after = clocks::read();
        let same = after == before;
        if !same {
            let back = held && clocks::restore(before);
            let _ = writeln!(
                out,
                "  the clocks came back {after:08x?}, not {before:08x?}; put back: {back}"
            );
        }
        // `PSSR` STS: the chip's own word that it stood by
        let still = w.pssr & 1 << 3 != 0;
        stood += u32::from(still);
        let _ = writeln!(
            out,
            "  awake after {} s, by the alarm {}, edges {:08x}, PSSR {:02x}; the timer {} ticks on: {}",
            w.seconds,
            w.by_alarm,
            w.edges,
            w.pssr,
            w.ticks,
            if still { "standby" } else { "only idle" }
        );
        let _ = writeln!(
            out,
            "  RCNR, RTAR, RTSR, OSCR, RCSR, PWER {:08x?}\n  after, ICIP for PWER {:08x?}",
            w.before, w.after
        );
        let counted = clocks::measure_core_khz(20);
        let checks = [
            (
                "woke when it should",
                (!BUTTON || crate::image::QUICK) && w.by_alarm && w.seconds == secs
                    || button && w.edges & 1 != 0,
            ),
            (
                "the memory kept",
                ram[..KEEP]
                    .chunks_exact(4)
                    .enumerate()
                    .all(|(i, w)| w == word(i)),
            ),
            ("the screen on again", lit),
            ("the voltage pins as they were", held),
            ("the clocks as they were", same),
            ("the core at its clock", counted.abs_diff(khz) <= khz / 100),
            (
                "the power registers as found",
                standby::Wake::read() == regs,
            ),
        ];
        for (what, ok) in checks {
            bad += u32::from(!ok);
            let _ = writeln!(out, "  {} {what}", if ok { "ok " } else { "BAD" });
        }
        cardsink::flush();
    }
    let _ = writeln!(out, "{MARKER}: {ran} steps, {bad} BAD, {stood} in standby");
    if BUTTON {
        page(match (bad, by_button) {
            (0, true) => "The button woke it.\n\n\nDONE.\nNothing more to do.",
            (0, false) => "It woke by itself.\n\n\nDONE.\nNothing more to do.",
            _ => "Something went wrong.\nNot your doing.\n\n\nDONE.\nNothing more to do.",
        });
    }
    cardsink::flush();
}
