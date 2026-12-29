//! The battery run nobody watches (R659): what each part of the X51v
//! draws, found by turning them off one after another, in about three
//! minutes. The one thing it needs from a person is the dock's power cable
//! out: on the dock's power the battery gives nothing and the meter reads
//! 0. It waits for that by itself, so it can be loaded at any time.
//!
//! Rule 0: Windows Mobile's gauge gives one figure every ten seconds for
//! the whole device. Here each state is held still and sampled four times
//! a second with the processor asleep between, each state's figure is on
//! the card **before the next part is touched** (a run that hangs still
//! names the part that hung it and keeps every figure before it), and the
//! first state is measured again at the end, so the battery's own drift is
//! known and not taken for a part.
//!
//! First, on any power: the 2700G's memory put to sleep and woken
//! ([`memsleep`]) twenty times, timed, a pattern in it checked. Windows
//! Mobile sleeps it when still; ours never has.

use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

use rp_drv_mbx_display::memsleep::{self, ON_DIE_END, Refused, Stuck, Took};
use rp_drv_mbx_display::{Display, Plane, clock, layers, reg};
use rp_drv_pxa_gpio::Gpio;
use rp_drv_pxa_pwm::Backlight;
use rp_hal_api::RegisterBus;
use rp_hal_pxa27x::{Mmio, clocks, diag, rt};
use rp_hal_x51v::vcore::{self, Code};
use rp_hal_x51v::{MBX_VRAM_SIZE, cardsink, devices};

use crate::image::{Meter, QUICK, Wait, sleep, sleep_counted, spin, us_since};

/// Printed when the run ended, with how many states and failed checks.
pub const MARKER: &str = "RETROPANE-POWER-PARTS";

/// How long each state is held, the first second not counted.
const HOLD_US: u64 = if QUICK { 1_300_000 } else { 6_000_000 };
/// Readings between looks at the cable, and looks (20 minutes in all).
const CABLE_LOOKS: u32 = if QUICK { 1 } else { 20 };
const CABLE_READINGS: u32 = if QUICK { 2 } else { 600 };
/// The run stops below this: the pack is the user's, and worn.
const FLOOR_MV: u32 = 3_550;
/// `CKEN` as Windows Mobile has it, idle (`rp-wmprobe`).
const WM_CLOCKS: u32 = 0x00D9_1AA3;
/// The infrared part's shutdown: high is off (Dell's `serial32`, read by
/// R740's session: docs/hw/serial.md on its branch). Windows Mobile hands
/// over with it on, an output at 0 in every saved log.
const INFRARED_OFF: u8 = 81;
/// The pattern's place in the 2700G's own memory and its size.
const KEEP_AT: usize = 0x40_0000;
const KEEP: usize = 64 * 1024;

/// `RP_POWER_HANG`: the run stops for good with the 2700G's memory asleep
/// (with [`VOLTS`]: at the lowered voltage), for the emulator: every figure
/// before it must be on record and the loader must have the X51v again.
const HANG: bool = option_env!("RP_POWER_HANG").is_some();

/// `RP_POWER_VOLTS`: two more states at the end, the processor's PLL at 208
/// MHz and then its voltage at Dell's code for 208 MHz (ADR-0031 D6: never
/// below it). A run of its own, and only once the user has said yes to
/// exactly this: the ready for a battery run doesn't cover a voltage.
const VOLTS: bool = option_env!("RP_POWER_VOLTS").is_some();

/// `RP_POWER_VOLTS_FAULTS`, for the emulator: the voltage state alone, with
/// the fault the run limit's seconds name (`limit 21` is [`DOWN`]...).
const FAULTS: bool = VOLTS && option_env!("RP_POWER_VOLTS_FAULTS").is_some();
/// The pins read wrong going down.
const DOWN: u8 = 1;
/// They never read back going up.
const UP: u8 = 2;
/// The state stops for good, and they never read back on the way out.
const OUT: u8 = 3;
/// It stops for good, and the way out crashes before the voltage is up.
const CRASH: u8 = 4;
/// The state goes on past its limit.
const LATE: u8 = 5;
static FAULT: AtomicU8 = AtomicU8::new(0);

fn fault(kind: u8) -> bool {
    FAULTS && FAULT.load(Relaxed) == kind
}

/// The voltage code to raise to before the clock goes back up, with bit 3
/// set, for [`rescue`]; 0 while the voltage is as found. A plain byte: read
/// on any crash, whatever that crash cut.
static LOWERED: AtomicU8 = AtomicU8::new(0);

fn lowered() -> Option<Code> {
    match LOWERED.load(Relaxed) {
        0 => None,
        c => Some(Code(c & 7)),
    }
}

/// The voltage is low for this long at most: measuring stops ...
const LOW_US: u64 = 9_000_000;
/// ... and the run limit ends whatever is still at it here, nothing
/// checking in while it is low.
const LOW_LIMIT_MS: u32 = 10_000;

/// The code on the voltage pins now, read from their levels.
fn pins_code<B: RegisterBus>(g: &mut Gpio<B>) -> Code {
    let [g3, g4, g38] = vcore::PINS.map(|p| g.read(p));
    Code::from_levels(g3, g4, g38)
}

/// The voltage up to `to`, settled and read back. It comes back only when
/// the pins read `to`, so the clock can't go up on less.
fn raise_volts<B: RegisterBus>(g: &mut Gpio<B>, to: Code) {
    for _ in 0..3 {
        put_volts(g, to);
        rt::delay_us(vcore::RAISE_SETTLE_US);
        if pins_code(g) == to && !fault(UP) && !fault(OUT) {
            return;
        }
    }
    stay_slow()
}

/// The voltage would not come up: the loader must never have the X51v like
/// this (what it starts next may set 624 MHz), so only the hardware
/// watchdog's reset ends it, two seconds on. Nothing can feed it here:
/// interrupts are masked, the run limit (the one fast interrupt) is off,
/// and it is set once, so a crash in here can't put it off either.
fn stay_slow() -> ! {
    static SET: AtomicBool = AtomicBool::new(false);
    rt::irq_disable();
    if !SET.swap(true, Relaxed) {
        rt::disarm_run_limit();
        rt::watchdog().feed(2 * rt::TICK_HZ);
    }
    loop {
        if let (Some(to), Some(g)) = (lowered(), rt::emergency_gpio()) {
            put_volts(&mut Gpio::new(g), to);
        }
    }
}

/// A crash inside the crash path: with the voltage still low, no report and
/// no way back.
fn crash_again() {
    if lowered().is_some() {
        stay_slow();
    }
}

/// [`crash_again`] in place, in the build that lowers the voltage.
pub fn crash_again_set() {
    if VOLTS {
        rp_image::on_crash_again(crash_again);
    }
}

/// The voltage pins at `to`'s levels. Of Dell's codes for 624 and 208 MHz
/// (111 and 100) every level passed on the way is one of the between them.
fn put_volts<B: RegisterBus>(g: &mut Gpio<B>, to: Code) {
    for (pin, high) in vcore::PINS.into_iter().zip(to.levels()) {
        g.write(pin, high);
    }
}

/// While the memory is asleep: `MSC1`, `SYSCLKSRC` and `MBXCLK` as they
/// were, for [`rescue`] (`MSC1` is never 0 awake; 0 here: nothing to do).
static NAP: rt::Global<(u32, u32, u32)> = rt::Global::new((0, 0, 0));

/// On a crash or a stopped run: the core's voltage up, before the caller
/// puts the clock back up, and the 2700G's memory awake, before the crash
/// screen reads the display's registers.
pub fn rescue() {
    if VOLTS && let Some(found) = lowered() {
        assert!(!fault(CRASH), "a crash inside the way out");
        // (the pins were taken before they were lowered: never `None`)
        match rt::emergency_gpio() {
            Some(g) => raise_volts(&mut Gpio::new(g), found),
            None => stay_slow(),
        }
        LOWERED.store(0, Relaxed);
        cardsink::hold(false);
        let _ = writeln!(
            devices::RunLog,
            "  the voltage raised by the way out, code {:03b}, before the clock",
            found.0
        );
    }
    if VOLTS {
        // stopped between the hold and the lowering
        cardsink::hold(false);
    }
    let (msc1, source, mbxclk) = NAP.with(|n| core::mem::replace(n, (0, 0, 0)));
    if msc1 == 0 {
        return;
    }
    if let Some((mut regs, _)) = devices::emergency_mbx() {
        memsleep::rescue(
            &mut regs,
            source,
            mbxclk,
            || diag::put_msc1(msc1),
            rt::delay_us,
        );
        let _ = writeln!(devices::RunLog, "  the 2700G's memory woken by the way out");
    }
}

/// Tries at putting the 2700G's memory to sleep, for one state.
const SLEEP_TRIES: u32 = 5;

/// What is quiet only while a state is measured, and awake again before
/// its figure is written down.
#[derive(Clone, Copy, Default)]
struct Quiet {
    memory: bool,
    cores: bool,
    clocks: bool,
    turbo: bool,
    slow: bool,
    volts: bool,
}

/// What goes off for good when its state begins.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Off {
    Nothing,
    Busy,
    Light,
    LightDriver,
    Wifi,
    Bluetooth,
    Memory,
    Cores,
    Sound,
    Infrared,
    Slot,
    Usb,
    Clocks,
    Turbo,
    Slow,
    Volts,
}

/// The states in order, each keeping all that went off before it. The
/// screen's light first (the largest known draw, and the noise with it),
/// then what is likeliest to be the ~290 mA nobody has named yet.
const STATES: [(Off, &str); 16] = [
    (Off::Nothing, "as found, asleep"),
    (Off::Busy, "as found, the processor busy"),
    (Off::Light, "the light at 0"),
    (Off::LightDriver, "the light's driver off"),
    (Off::Wifi, "Wi-Fi off"),
    (Off::Bluetooth, "Bluetooth off"),
    (Off::Memory, "the 2700G's memory asleep, its clock slow"),
    (Off::Cores, "the 2700G's cores stopped"),
    (Off::Sound, "the sound chip and amplifier off"),
    (Off::Infrared, "the infrared part off"),
    (Off::Slot, "the CompactFlash slot off, its card too"),
    (Off::Usb, "the board's USB power off"),
    (Off::Clocks, "the clocks Windows Mobile has off"),
    (Off::Turbo, "208 MHz while asleep"),
    (Off::Slow, "208 MHz by the processor's PLL too"),
    (Off::Volts, "Dell's voltage for 208 MHz, 1163 mV"),
];

/// A state's current: mean, low, high (mA).
type Drawn = (u32, u32, u32);

macro_rules! say {
    ($r:expr, $($t:tt)*) => {{ let _ = writeln!($r.out, $($t)*); }};
}

struct Run<'a, W: Write, B: RegisterBus> {
    out: &'a mut W,
    m: Meter,
    disp: &'a mut Display<B>,
    /// The 2700G's memory from [`ON_DIE_END`] up.
    vram: &'a mut [u8],
    light: Backlight<Mmio>,
    /// `CKEN` as found.
    cken: u32,
    bad: u32,
    /// Since when the voltage is low, and the run limit as it was.
    low: Option<(u32, Option<u32>)>,
}

/// The bus to the 2700G slowed for its slow clock; `MSC1` as it was.
fn slow_bus() -> u32 {
    let was = diag::msc1();
    let (rdf, rdn, rrr) = memsleep::SLOW_CS3;
    let _ = diag::set_cs3_vlio(rdf, rdn, rrr);
    let _ = diag::set_cs2_half(memsleep::SLOW_CS2);
    was
}

/// CPLD `0x1C` bit 3, the board's USB power.
const USB_POWER: u16 = 1 << 3;

/// Never comes back and never says it is alive ([`HANG`]).
fn stuck(_: u32) {
    loop {
        core::hint::spin_loop();
    }
}

fn word(i: usize) -> [u8; 4] {
    (i as u32).wrapping_mul(0x9E37_79B1).to_le_bytes()
}

impl<W: Write, B: RegisterBus> Run<'_, W, B> {
    fn check(&mut self, what: &str, ok: bool) {
        self.bad += u32::from(!ok);
        say!(self, "  {} {what}", if ok { "ok " } else { "BAD" });
    }

    /// What is on as found, beside Windows Mobile's (docs/hw/battery.md).
    fn as_found(&mut self) {
        let _ = self.out.write_str("  CPLD written:");
        for o in (2..=0x1E).step_by(2) {
            let v = self.m.cpld().shadow(o);
            let _ = write!(self.out, " {o:02x}={v:04x}");
        }
        say!(self, "");
        let g = self.disp.regs();
        let r = [
            memsleep::LMPWR,
            memsleep::LMPWRSTAT,
            memsleep::SDCLK,
            clock::SYSCLKSRC,
            clock::MBXCLK,
        ]
        .map(|o| g.read32(o));
        say!(
            self,
            "  2700G LMPWR, status, SDCLK, SYSCLKSRC, MBXCLK {r:x?} (Windows Mobile idle: 1, 1, 0, 1, 5); MSC1 {:08x} (7df47ff1)",
            diag::msc1()
        );
        let (cken, mhz) = (self.cken, clocks::read().point().core_khz() / 1000);
        say!(
            self,
            "  CKEN {cken:08x} (00d91aa3); {mhz} MHz (208); Wi-Fi's reset (GPIO89) {}",
            u8::from(self.m.gpio().read(rp_wifi_x51v::WIFI_RESET))
        );
    }

    /// The 2700G's clocks and bus timing kept for [`rescue`] until [`NAP`]
    /// is cleared; `MSC1`.
    fn keep_for_rescue(&mut self) -> u32 {
        let msc1 = diag::msc1();
        let g = self.disp.regs();
        let was = (msc1, g.read32(clock::SYSCLKSRC), g.read32(clock::MBXCLK));
        NAP.with(|n| *n = was);
        msc1
    }

    /// The memory asleep for `hold`, then awake: how long each way took
    /// (the way back: or what its status read instead), or why it was left
    /// awake, `hold` not run. `touch`: the memory read first (`memsleep`).
    fn nap(
        &mut self,
        cores: bool,
        touch: bool,
        hold: &mut dyn FnMut(&mut Meter),
    ) -> Result<(Took, Result<Took, Stuck>), Refused> {
        let mut msc1 = self.keep_for_rescue();
        let mut a = memsleep::sleep(
            self.disp.regs(),
            MBX_VRAM_SIZE as usize,
            || {
                if touch {
                    core::hint::black_box(self.vram[0]);
                }
            },
            || msc1 = slow_bus(),
            rt::delay_us,
        )
        .inspect_err(|_| NAP.with(|n| *n = (0, 0, 0)))?;
        let down = a.took;
        if cores {
            let stopped = a.stop_cores();
            hold(&mut self.m);
            stopped.resume();
        } else {
            hold(&mut self.m);
        }
        let up = a.wake(|| diag::put_msc1(msc1), rt::delay_us);
        NAP.with(|n| *n = (0, 0, 0));
        Ok((down, up))
    }

    /// Twenty sleeps of the 2700G's memory, a pattern in it kept.
    fn memory_naps(&mut self) {
        let kept = &mut self.vram[KEEP_AT - ON_DIE_END..][..KEEP];
        for (i, w) in kept.chunks_exact_mut(4).enumerate() {
            w.copy_from_slice(&word(i));
        }
        let g = self.disp.regs();
        let shown = g.read32(reg::DINTRS);
        let (mut down, mut up, mut whole, mut ok, mut lost) = (0, 0, 0, 0u32, 0);
        for i in 0..20u32 {
            say!(self, "  nap {}", i + 1);
            if i == 0 {
                cardsink::flush();
            }
            let mut slept = 0;
            let t = rt::ticks();
            let r = self.nap(i % 2 == 1, true, &mut |_| {
                let s = rt::ticks();
                sleep(100_000);
                slept = us_since(s) as u32;
            });
            let took = us_since(t) as u32 - slept;
            rt::check_in();
            // each refusal with its status, and on to the next: which ones
            // refuse is the evidence (power-0001 stopped at the first)
            match r {
                Ok((d, Ok(u))) => {
                    (down, up, whole) = (down.max(d.us), up.max(u.us), whole.max(took));
                    lost += d.rewrites + u.rewrites;
                    ok += 1;
                }
                Ok((_, Err(seen))) => say!(self, "  slept, not awake 1 ms on: {seen:x?}"),
                Err(why) => say!(self, "  left awake: {why:x?}"),
            }
        }
        say!(
            self,
            "  the longest wait to sleep {down} us, to wake {up} us; both with the clocks and the bus {whole} us; writes the chip lost, made again: {lost}"
        );
        self.check("the 2700G's memory slept and woke 20 times", ok == 20);
        // the control: refused without the read, as all but one like it were
        // in the first two runs? A figure, not a check
        let bare = (0..3)
            .filter(|_| self.nap(false, false, &mut |_| sleep(1_000)).is_ok())
            .count();
        say!(self, "  without reading it first: slept {bare} of 3");
        let same = self.vram[KEEP_AT - ON_DIE_END..][..KEEP]
            .chunks_exact(4)
            .enumerate()
            .all(|(i, w)| w == word(i));
        self.check("what was in it is still there", same);
        let g = self.disp.regs();
        let after = [reg::DINTRS, clock::SYSCLKSRC, memsleep::SDCLK].map(|o| g.read32(o));
        say!(
            self,
            "  the display's flags {shown:x} before, {:x} after (bit 4: it ran short); SYSCLKSRC {:x}, SDCLK {:x}",
            after[0],
            after[1],
            after[2]
        );
        cardsink::flush();
    }

    /// The battery's current while `wait` passes the time; `None` when the
    /// voltage has been low (since `low`) as long as it may be.
    fn hold(m: &mut Meter, wait: fn(u32), low: Option<u32>) -> Option<Drawn> {
        let was = m.begin();
        let t = rt::ticks();
        wait(1_000_000);
        let (mut sum, mut lo, mut hi, mut n) = (0, u32::MAX, 0, 0);
        let hold = if fault(LATE) { 2 * LOW_US } else { HOLD_US };
        while us_since(t) < hold {
            if low.is_some_and(|t| us_since(t) >= LOW_US) {
                m.end(was);
                return None;
            }
            wait(250_000);
            let (ma, _) = m.sample();
            (sum, lo, hi, n) = (sum + ma, lo.min(ma), hi.max(ma), n + 1);
        }
        m.end(was);
        Some((sum / n.max(1), lo, hi))
    }

    /// The processor's PLL at 208 MHz and, with `volts`, Dell's voltage code
    /// for it: the clock down first, then the voltage. What [`Self::fast`]
    /// puts back; `None`, everything as it was, when any of it was not as it
    /// must be: then nothing is measured.
    fn slow(&mut self, volts: bool) -> Option<clocks::Raw> {
        let found = clocks::save();
        let was = found.point();
        let to = clocks::Point {
            n2: 2,
            turbo: false,
            ..was
        };
        if !clocks::change(to) || clocks::read().point() != to {
            say!(self, "  BAD the 208 MHz point was not taken");
            self.bad += 1;
            self.fast(found);
            return None;
        }
        if !volts {
            return Some(found);
        }
        let low = Code::for_turbo_khz(to.turbo_khz());
        let g = self.m.gpio();
        let ours = vcore::PINS
            .into_iter()
            .all(|p| g.is_output(p) && g.function(p) == 0);
        let code = pins_code(g);
        if !ours || code != Code::for_turbo_khz(was.turbo_khz()) || low != Code(0b100) {
            say!(
                self,
                "  BAD the voltage pins are not as expected ({code:?}): left alone"
            );
            self.bad += 1;
            self.fast(found);
            return None;
        }
        self.low = Some((rt::ticks(), rt::run_limit_ms()));
        rt::arm_run_limit(LOW_LIMIT_MS);
        LOWERED.store(code.0 | 8, Relaxed);
        put_volts(self.m.gpio(), low);
        let at = if fault(DOWN) {
            Code(0)
        } else {
            pins_code(self.m.gpio())
        };
        if at != low {
            // an unknown code, maybe a lower one: up again at once
            self.fast(found);
            say!(self, "  BAD the voltage pins read {:03b}, not 100", at.0);
            self.bad += 1;
            return None;
        }
        // (kept in memory: the cards are held off, `measure`)
        say!(self, "  the voltage pins read {:03b} at 208 MHz", at.0);
        Some(found)
    }

    /// Back up: the voltage first, settled and read back, then the clock.
    fn fast(&mut self, found: clocks::Raw) {
        if let Some(code) = lowered() {
            raise_volts(self.m.gpio(), code);
            LOWERED.store(0, Relaxed);
            if let Some((since, limit)) = self.low.take() {
                match limit {
                    Some(ms) => rt::arm_run_limit(ms),
                    None => rt::disarm_run_limit(),
                }
                say!(
                    self,
                    "  the voltage pins read {:03b} again after {} ms, then the clock",
                    code.0,
                    us_since(since) / 1000
                );
            }
        }
        if !clocks::restore(found) || clocks::read().point() != found.point() {
            say!(self, "  BAD the clock was not put back");
            self.bad += 1;
        }
    }

    /// One state measured with `q` quiet, everything awake again after;
    /// `None` when it could not be.
    fn measure(&mut self, q: Quiet, wait: fn(u32)) -> Option<Drawn> {
        // (the 208 MHz point has no turbo to switch)
        let turbo = rt::idle_turbo_off(q.turbo && !q.slow);
        // the log on the cards and the cards idle before the voltage goes
        // down, and no line written to them until it is up again
        if VOLTS && q.volts {
            cardsink::flush();
            cardsink::hold(true);
        }
        // (left out of every other build: no voltage pin written there)
        let got = if VOLTS && q.slow {
            self.slow(q.volts).and_then(|found| {
                let got = self.quiet(q, if q.volts { sleep_counted } else { wait });
                self.fast(found);
                got
            })
        } else {
            self.quiet(q, wait)
        };
        if VOLTS && q.volts {
            cardsink::hold(false);
        }
        rt::idle_turbo_off(turbo);
        got
    }

    /// [`Self::measure`] at the clock and the voltage as they stand.
    fn quiet(&mut self, q: Quiet, wait: fn(u32)) -> Option<Drawn> {
        if q.clocks {
            rt::set_clock_enables(self.cken & WM_CLOCKS);
        }
        let low = self.low.map(|(since, _)| since);
        let stop = HANG && (if VOLTS { q.volts } else { q.memory }) || fault(OUT) || fault(CRASH);
        let wait = if stop { stuck } else { wait };
        let mut got = None;
        // a refused sleep is tried again; refused every time, the state is
        // measured with the memory awake and says so, never left out
        // (power-0001 lost six states to one refusal)
        let mut slept = !q.memory;
        for n in 1..=SLEEP_TRIES {
            if slept {
                break;
            }
            match self.nap(q.cores, true, &mut |m| got = Self::hold(m, wait, low)) {
                Ok((down, up)) => {
                    slept = true;
                    match up {
                        Ok(up) => {
                            let lost = down.rewrites + up.rewrites;
                            if lost > 0 {
                                say!(self, "  writes the 2700G lost, made again: {lost}");
                            }
                        }
                        Err(seen) => {
                            say!(self, "  BAD the 2700G's memory not awake: {seen:x?}");
                            self.bad += 1;
                        }
                    }
                }
                Err(why) => {
                    say!(self, "  the 2700G's memory, try {n}: {why:x?}");
                    wait(100_000);
                }
            }
        }
        if !slept {
            say!(self, "  BAD measured with the 2700G's memory AWAKE");
            self.bad += 1;
        }
        if !q.memory || !slept {
            // the cores stopped all the same, so their figure never hangs on
            // the memory's sleep (power-normal-0001 lost it that way)
            if q.cores {
                self.keep_for_rescue();
                let stopped = clock::stop_whole(self.disp.regs());
                got = Self::hold(&mut self.m, wait, low);
                stopped.resume();
                NAP.with(|n| *n = (0, 0, 0));
            } else {
                got = Self::hold(&mut self.m, wait, low);
            }
        }
        rt::set_clock_enables(self.cken);
        if got.is_none() {
            say!(self, "  BAD the voltage was low as long as it may be");
            self.bad += 1;
        }
        got
    }

    /// What state `off` turns off for good.
    fn turn_off(&mut self, off: Off, q: &mut Quiet) {
        match off {
            Off::Nothing | Off::Busy => {}
            Off::Light => self.light.fade_to(0, &mut |us| sleep(us)),
            Off::LightDriver => self.m.cpld().set_backlight_enable(false),
            Off::Wifi => {
                let (g, c) = self.m.board();
                rp_wifi_x51v::power_down(g, c);
            }
            Off::Bluetooth => {
                let (g, c) = self.m.board();
                rp_bt_x51v::power_down(g, c);
            }
            Off::Memory => q.memory = true,
            Off::Cores => q.cores = true,
            Off::Sound => {
                // the voltage run: the 2700G's memory left awake from here,
                // so every state after compares with "Bluetooth off", and no
                // refused sleep is tried again at the low voltage
                if VOLTS {
                    (q.memory, q.cores) = (false, false);
                    say!(self, "  the 2700G's memory awake from here on");
                }
                self.m.cpld().clear(0x14, 1 << 1);
                self.m.cpld().clear(0x1C, 1 << 1);
            }
            // only as the plain output every log found it to be
            Off::Infrared => {
                let g = self.m.gpio();
                if g.is_output(INFRARED_OFF) && g.function(INFRARED_OFF) == 0 {
                    g.write(INFRARED_OFF, true);
                } else {
                    say!(self, "  the infrared pin is not as expected: left alone");
                }
            }
            Off::Slot => {
                // the card's last log sector first; from the take on, the
                // run's log is the SD card's alone (cardlog.rs)
                cardsink::settle_cf();
                if !self.m.cpld().cf_present() || devices::take_cf().is_some() {
                    self.m.cpld().set_cf_power(false, &mut Wait);
                }
            }
            // as Dell's driver does with no cable in (docs/hw/udc.md); the
            // client itself is off since the loader started this
            Off::Usb => self.m.cpld().clear(0x1C, USB_POWER),
            Off::Clocks => q.clocks = true,
            Off::Turbo => q.turbo = true,
            Off::Slow => q.slow = true,
            Off::Volts => q.volts = true,
        }
    }

    /// Every state, and the first again; how many were measured.
    fn states(&mut self) -> usize {
        let light = self.light.level();
        let sound = [(0x14, 1 << 1), (0x1C, 1 << 1)].map(|(o, b)| (o, self.m.cpld().shadow(o) & b));
        let slot = self.m.cpld().cf_powered();
        let usb = self.m.cpld().shadow(0x1C) & USB_POWER;
        let g = self.m.gpio();
        let infrared = (g.is_output(INFRARED_OFF) && g.function(INFRARED_OFF) == 0)
            .then(|| g.read(INFRARED_OFF));
        let mut q = Quiet::default();
        let mut got = [None::<Drawn>; STATES.len()];
        for (k, (off, name)) in STATES.into_iter().enumerate() {
            if matches!(off, Off::Slow | Off::Volts) && !VOLTS {
                say!(self, "not asked for: {name}");
                continue;
            }
            // one new thing a run: the voltage run is the voltage's alone
            if off == Off::Usb && VOLTS {
                say!(self, "not in the voltage run: {name}");
                continue;
            }
            if FAULTS && off != Off::Volts {
                q.slow |= off == Off::Slow;
                continue;
            }
            let mv = self.m.battery_mv(&mut |us| sleep(us));
            if !QUICK && mv < FLOOR_MV {
                say!(self, "  stopped: the battery is at {mv} mV");
                break;
            }
            say!(self, "state {}: {name} ({mv} mV)", k + 1);
            cardsink::flush();
            self.turn_off(off, &mut q);
            let Some(d) = self.measure(q, if off == Off::Busy { spin } else { sleep }) else {
                say!(self, "  nothing measured");
                cardsink::flush();
                continue;
            };
            if !QUICK && d.1 == 0 {
                say!(self, "  stopped: the dock's power is back");
                break;
            }
            say!(self, "  {} mA ({} to {})", d.0, d.1, d.2);
            cardsink::flush();
            got[k] = Some(d);
        }
        // everything back, the radios left off (their drivers start them)
        self.m.cpld().set_backlight_enable(true);
        self.light.fade_to(light, &mut |us| sleep(us));
        for (o, was) in sound {
            self.m.cpld().set(o, was);
        }
        // (after a crash the loader puts it back: `board::CPLD1C_BITS`)
        if !VOLTS {
            self.m.cpld().set(0x1C, usb);
        }
        if let Some(was) = infrared {
            self.m.gpio().write(INFRARED_OFF, was);
        }
        if slot {
            self.m.cpld().set_cf_power(true, &mut Wait);
        }
        let again = self.measure(Quiet::default(), sleep).unwrap_or_default();
        say!(
            self,
            "as found again, the radios off: {} mA ({} to {})",
            again.0,
            again.1,
            again.2
        );
        say!(self, "R659 by part, the light found at {light}%, mA:");
        let mut before = None;
        for ((off, name), d) in STATES.iter().zip(got) {
            let Some(d) = d else { continue };
            let less = before.map_or(0, |b: u32| i64::from(b) - i64::from(d.0));
            if *off == Off::Busy {
                say!(self, "  {:4} {name}", d.0);
            } else {
                say!(self, "  {:4} {name}: {less} less", d.0);
                before = Some(d.0);
            }
        }
        say!(
            self,
            "  Windows Mobile: 157-168 idle with the light on, 503 busy, 50 with the light off"
        );
        got.iter().flatten().count()
    }
}

/// The picture moved into the memory on the chip, where it is not already:
/// the loader draws at `0x60000`, which runs past its end.
pub fn picture_on_die<B: RegisterBus>(
    disp: &mut Display<B>,
    vram: &mut [u8],
    plane: Plane,
) -> Plane {
    let size = plane.stride * usize::from(plane.height);
    if plane.offset + size <= ON_DIE_END {
        return plane;
    }
    vram.copy_within(plane.offset..plane.offset + size, 0);
    let moved = Plane { offset: 0, ..plane };
    disp.set_graphics(&moved, layers::Layer::SOLO);
    moved
}

/// The whole run. `vram` is the 2700G's memory from [`ON_DIE_END`] up.
pub fn run<B: RegisterBus>(
    out: &mut impl Write,
    m: Meter,
    disp: &mut Display<B>,
    pwm: Mmio,
    vram: &mut [u8],
) {
    let mut r = Run {
        out,
        m,
        disp,
        vram,
        light: Backlight::new(pwm),
        cken: rt::clock_enables(),
        bad: 0,
        low: None,
    };
    say!(
        r,
        "What each part draws (R659). Nobody needed, except: the dock's POWER cable out, the USB cable in. About 3 minutes from then."
    );
    r.as_found();
    // every wait below sleeps until the timer: not without its interrupt
    let ticks = rt::tick_arrives();
    r.check("the timer's interrupt comes", ticks);
    cardsink::flush();
    if !ticks {
        say!(r, "{MARKER}: 0 states, {} BAD", r.bad);
        cardsink::flush();
        return;
    }
    if FAULTS {
        let kind = rt::run_limit_ms().unwrap_or(0) / 1000;
        FAULT.store(kind.saturating_sub(20) as u8, Relaxed);
    } else {
        say!(r, "the 2700G's memory asleep and awake, 20 times:");
        r.memory_naps();
    }
    let mut out = QUICK;
    for look in 0..CABLE_LOOKS {
        say!(
            r,
            ">>> waiting for the dock's POWER cable to come out, {} minutes left <<<",
            CABLE_LOOKS - look
        );
        cardsink::flush();
        if r.m.wait_cable(false, CABLE_READINGS, &mut |us| sleep(us)) {
            out = true;
            break;
        }
    }
    let n = if out {
        r.states()
    } else {
        say!(r, "  the cable stayed in: no draw measured");
        0
    };
    let kept = rt::clock_enables() == r.cken;
    r.check("the clocks as found", kept);
    say!(r, "{MARKER}: {n} states, {} BAD", r.bad);
    say!(r, ">>> PLUG THE DOCK'S POWER CABLE BACK IN <<<");
    cardsink::flush();
}
