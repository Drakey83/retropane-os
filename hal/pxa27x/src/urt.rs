//! The runtime for Game Mode's game: `rt` in the HAL's `user` build
//! (os-build.md O4c). The port runner's code is the bare image's; what a
//! user thread can't do is done here underneath it, with the same names:
//!
//! - **Registers** come from the grant table (`rp_hal_user::grants`): every
//!   `take_*` hands out the same window at the game's address
//!   ([`crate::devmap::va`] in this build), its clock already enabled by
//!   the kernel when it granted it.
//! - **Masking.** `Global::with` and `irq_disable` mask the CPSR's I bit in
//!   the bare image; user mode can't (the write is silently ignored). Here
//!   the mask is a lock word taken with `SWP` (the PXA270's atomic swap,
//!   a user instruction) and owned by the game thread that holds it,
//!   nested per thread. Linux's futex costs a system call each time; this
//!   costs two swaps.
//! - **The tick.** The screen pump, a timer interrupt in the bare image, is
//!   the game's second thread sleeping one period at a time. When the main
//!   thread holds the mask the beat is left pending and run when the mask
//!   comes off, exactly as a masked interrupt fires at `irq_enable`.
//! - **Time** is the OS timer (granted read only); the core's cycle counter
//!   (CP14, privileged) is the OS timer scaled to 624 MHz cycles: the
//!   runner uses it for diagnostics only.
//! - **The profiler** is the kernel's (`SYS_PROFILE`): it samples the
//!   game's PC into the game's buffer in the same format.
//! - **Nothing to do here:** the MMU, the clocks' enables, the run limit
//!   (the mode manager's watchdog), the fault handler (a fault ends the
//!   game in the kernel, which logs it).

use core::cell::UnsafeCell;
use core::ptr::NonNull;

use crate::Mmio;
use crate::devmap::va;

pub use crate::elapsed::Elapsed;
pub use crate::global::{Global, Slot};

use rp_hal_user as sys;
use rp_hal_user::grants;

/// The image's entry: the kernel starts the game's first thread at
/// `_start` with its stack set; the runner's `main` runs from there.
#[macro_export]
macro_rules! entry {
    ($path:path) => {
        #[unsafe(export_name = "rp_main")]
        extern "C" fn __rp_main() -> ! {
            $crate::rt::mark_start();
            let f: fn() -> ! = $path;
            f()
        }
    };
}

core::arch::global_asm!(
    r#"
    .section .text._start, "ax"
    .arm
    .global _start
_start:
    mov     fp, #0
    b       rp_main
"#
);

/// A word one thread writes and another reads, on one core.
struct Shared(UnsafeCell<u32>);

// SAFETY: single core; every access is one aligned word load, store or
// `SWP`, each atomic on the PXA270.
unsafe impl Sync for Shared {}

impl Shared {
    const fn new(v: u32) -> Self {
        Self(UnsafeCell::new(v))
    }
    fn get(&self) -> u32 {
        // SAFETY: an aligned word read (see the Sync impl).
        unsafe { self.0.get().read_volatile() }
    }
    fn set(&self, v: u32) {
        // SAFETY: an aligned word write (see the Sync impl).
        unsafe { self.0.get().write_volatile(v) }
    }
    /// Swaps in `v`, returning what was there, in one bus cycle. (`SWP` is
    /// ARM's alone: a program built in Thumb, `rp-ce`, calls it, one in ARM
    /// has it in place.)
    #[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
    fn swap(&self, v: u32) -> u32 {
        let old: u32;
        // SAFETY: `SWP` on an aligned word this static owns.
        unsafe {
            core::arch::asm!(
                "swp {old}, {new}, [{at}]",
                old = out(reg) old,
                new = in(reg) v,
                at = in(reg) self.0.get(),
                options(nostack),
            );
        }
        old
    }
}

/// The mask's lock word (1 while held).
static LOCK: Shared = Shared::new(0);
/// The thread holding it (its index + 1), 0 for none.
static OWNER: Shared = Shared::new(0);
/// A pump beat that found the mask held and waits for it to come off.
static PENDING: Shared = Shared::new(0);

/// This thread's number + 1 (the game's threads run on their own stacks).
fn me() -> u32 {
    let sp: u32;
    // SAFETY: reads the stack pointer.
    unsafe { core::arch::asm!("mov {}, sp", out(reg) sp, options(nomem, nostack)) };
    sys::thread_index(sp) + 1
}

/// Whether this thread holds the mask.
fn mine() -> bool {
    OWNER.get() == me()
}

/// Takes the mask for this thread (waiting while the other thread holds
/// it: the pump holds it for one beat).
fn take() {
    let me = me();
    while LOCK.swap(1) != 0 {
        // The other thread holds it: let it run to its end.
        let _ = sys::sleep(1);
    }
    OWNER.set(me);
}

/// Takes the mask if it is free; false if the other thread holds it.
fn try_take() -> bool {
    if LOCK.swap(1) != 0 {
        return false;
    }
    OWNER.set(me());
    true
}

fn give() {
    OWNER.set(0);
    LOCK.set(0);
}

pub(crate) use irq_save as irq_mask;

/// Masks: true if this thread hadn't (so [`irq_restore`] unmasks).
pub(crate) fn irq_save() -> bool {
    if mine() {
        return false;
    }
    take();
    true
}

/// The mark of a hold ([`crate::held`]): a game has no guarded calls (a
/// fault ends it whole), so every hold is live until given back.
pub(crate) fn hold_mark() -> u32 {
    crate::held::OUTSIDE
}

/// As [`hold_mark`]: always.
pub(crate) fn hold_live(_: u32) -> bool {
    true
}

/// Unmasks if `was_enabled`; a beat that came while masked runs now.
pub(crate) fn irq_restore(was_enabled: bool) {
    if was_enabled {
        give();
        if PENDING.swap(0) != 0 {
            beat_now();
        }
    }
}

/// Whether this thread runs unmasked.
#[must_use]
pub fn irqs_enabled_now() -> bool {
    !mine()
}

/// Masks this thread (the bare image's `cpsid i`).
pub fn irq_disable() {
    if !mine() {
        take();
    }
}

/// Unmasks this thread; a pending beat runs.
pub fn irq_enable() {
    irq_restore(mine());
}

// Time
// --------------------------------------------------------------------------

/// The OS timer's counter (`OSCR0`), granted read only.
const OSCR0: usize = 0x40A0_0010;
/// OSCR0 ticks per 4 microseconds (3.25 MHz = 13 ticks / 4 µs).
const OSCR_TICKS_PER_US_X4: u32 = 13;
/// OS timer frequency.
pub const TICK_HZ: u32 = crate::elapsed::TICK_HZ;

impl Elapsed {
    /// Starts counting now.
    #[must_use]
    pub fn start() -> Self {
        Self::starting_at(ticks())
    }

    /// Milliseconds since [`Elapsed::start`]; read at least once per 22
    /// minutes.
    pub fn ms(&mut self) -> u64 {
        self.ms_at(ticks())
    }
}

/// The free-running OS timer (3.25 MHz).
#[inline]
#[must_use]
pub fn ticks() -> u32 {
    // SAFETY: OSCR0 in the OS timer's granted page (read only); a read
    // has no side effects.
    unsafe { (OSCR0_VA as *const u32).read_volatile() }
}

/// Where the game has `OSCR0`, worked out as it is built.
///
/// Iterate: every look at the clock searched the grants for it, 9% of an old
/// game's processor time (Heretic, 11,968 samples on the X51v, 2026-12-29).
const OSCR0_VA: usize = {
    let mut k = 0;
    loop {
        // (past the end: not granted, and the build stops)
        if let Some(at) = grants::RUNNER[k].grant().va_of(OSCR0 as u32) {
            break at as usize;
        }
        k += 1;
    }
};

/// Busy-waits at least `us` microseconds.
pub fn delay_us(us: u32) {
    let wait = us.saturating_mul(OSCR_TICKS_PER_US_X4).div_ceil(4);
    let start = ticks();
    while ticks().wrapping_sub(start) < wait {
        core::hint::spin_loop();
    }
}

/// The OS timer when the image's code started.
static START: Shared = Shared::new(0);
/// Time since the start, past the timer's wrap.
static UPTIME: Global<Elapsed> = Global::new(Elapsed::starting_at(0));

/// Records the start (the entry's first step).
pub fn mark_start() {
    let now = ticks();
    START.set(now);
    UPTIME.with(|u| *u = Elapsed::starting_at(now));
}

/// Milliseconds since the start.
#[must_use]
pub fn uptime_ms() -> u32 {
    let now = ticks();
    UPTIME.with(|u| u.ms_at(now) as u32)
}

/// OS timer ticks since the start.
#[must_use]
pub fn since_start() -> u32 {
    ticks().wrapping_sub(START.get())
}

/// The core cycle counter in the bare image; here the OS timer in 624 MHz
/// cycles (192 a tick): CP14 is privileged, and the runner times
/// diagnostics with it, never the game.
#[must_use]
pub fn cycles() -> u32 {
    ticks().wrapping_mul(192)
}

/// Nothing to start (see [`cycles`]).
pub fn cycle_counter_start() {}

// Devices
// --------------------------------------------------------------------------

static TAKEN: Shared = Shared::new(0);

/// Takes `bit` of the one-owner flags; false if taken already.
fn take_once(bit: u32) -> bool {
    let was = irq_save();
    let t = TAKEN.get();
    TAKEN.set(t | 1 << bit);
    irq_restore(was);
    t & 1 << bit == 0
}

/// A granted window of `len` bytes at physical `phys`, once.
fn window(bit: u32, phys: usize, len: usize) -> Option<Mmio> {
    if !take_once(bit) {
        return None;
    }
    let base = NonNull::new(va(phys) as *mut u32)?;
    // SAFETY: `va` found a window the kernel granted this game (uncached,
    // the device's registers), covering `phys..phys + len`; the flag makes
    // this the only handle.
    Some(unsafe { Mmio::new(base, len) })
}

/// The serial port isn't granted (the X51v has none outside the cradle):
/// the runner's lines go to the run log ([`log`]).
#[must_use]
pub fn take_ffuart() -> Option<Mmio> {
    None
}

/// The BTUART (granted for a headset's stream the OS handed over, M7b):
/// the radio's line as the OS left it, its clock on.
#[must_use]
pub fn take_btuart() -> Option<Mmio> {
    window(7, 0x4020_0000, 0x40)
}

/// The record the OS handed the game (a headset's running stream, M7b):
/// its length in `out` (0 with none).
pub fn handed(out: &mut [u8; 64]) -> usize {
    sys::handed(out)
}

/// The record for the OS after the game written back. False if refused.
pub fn hand_back(bytes: &[u8]) -> bool {
    sys::hand_back(bytes)
}

/// The keypad controller.
#[must_use]
pub fn take_keypad() -> Option<Mmio> {
    window(0, 0x4150_0000, 0x100)
}

/// The GPIO controller.
#[must_use]
pub fn take_gpio() -> Option<Mmio> {
    window(1, 0x40E0_0000, 0x200)
}

/// The I2C controller (the codec's control bus).
#[must_use]
pub fn take_i2c() -> Option<Mmio> {
    window(2, 0x4030_1680, 0x24)
}

/// The I2S controller.
#[must_use]
pub fn take_i2s() -> Option<Mmio> {
    window(3, 0x4040_0000, 0x84)
}

/// SSP1 (the touch screen).
#[must_use]
pub fn take_ssp1() -> Option<Mmio> {
    window(4, 0x4100_0000, 0x40)
}

/// The card controller.
#[must_use]
pub fn take_mmc() -> Option<Mmio> {
    if let Some(f) = MMC_HOOK.with(Option::take) {
        f();
    }
    window(5, 0x4110_0000, 0x100)
}

/// The card controller if nobody took it.
#[must_use]
pub fn mmc_if_untaken() -> Option<Mmio> {
    if TAKEN.get() & 1 << 5 != 0 {
        return None;
    }
    let base = NonNull::new(va(0x4110_0000) as *mut u32)?;
    // SAFETY: as `window`; the caller's contract (the bare one's) is that
    // nobody holds it.
    Some(unsafe { Mmio::new(base, 0x100) })
}

static MMC_HOOK: Global<Option<fn()>> = Global::new(None);

/// Runs `f` once, at the card's first take.
pub fn on_mmc_take(f: fn()) {
    MMC_HOOK.with(|h| *h = Some(f));
}

/// PWM0 (the backlight).
#[must_use]
pub fn take_pwm0() -> Option<Mmio> {
    window(6, 0x40B0_0000, 0x10)
}

/// DMA channel `ch`, if the kernel lends it to the game.
#[must_use]
pub fn take_dma(ch: u32) -> Option<crate::dma::Dma> {
    if ch >= 16 || !take_once(16 + ch) {
        return None;
    }
    crate::dma::Dma::lent(ch)
}

/// The kernel enables a granted device's clock when it grants it.
pub fn enable_clock(_: u32) {}

/// The kernel's map is in place before the game's first instruction.
pub fn init_mmu() {}

/// What the previous owner left running: nothing (the kernel started this
/// game; every channel it lends is stopped).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handoff {
    /// DMA channels that were running (bit n = channel n).
    pub dma_running: u32,
    /// `r2` as the starter left it.
    pub r2: u32,
    /// `r0` as the starter left it.
    pub r0: u32,
}

/// Nothing was running (see [`Handoff`]).
#[must_use]
pub fn handoff() -> Handoff {
    Handoff {
        dma_running: 0,
        r2: 0,
        r0: 0,
    }
}

/// How waiting for the hand-off's DMA went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaStopped {
    /// OS timer ticks spent waiting.
    pub waited: u32,
    /// Channels still running.
    pub stuck: u32,
}

/// Nothing to wait for (see [`handoff`]).
#[must_use]
pub fn wait_handoff_dma(_: u32) -> DmaStopped {
    DmaStopped {
        waited: 0,
        stuck: 0,
    }
}

// The watchdog and faults
// --------------------------------------------------------------------------

static CHECK_IN_HOOK: Global<Option<fn()>> = Global::new(None);

/// Runs `f` at each check-in.
pub fn on_check_in(f: fn()) {
    CHECK_IN_HOOK.with(|h| *h = Some(f));
}

/// The bare image's watchdog feed: the game's progress is its system
/// calls (the mode manager's watchdog), so only the hook runs.
pub fn check_in() {
    if let Some(f) = CHECK_IN_HOOK.with(|h| *h) {
        f();
    }
}

/// No run limit: the mode manager's watchdog ends a game that stops.
#[must_use]
pub fn run_limit_ms() -> Option<u32> {
    None
}

/// What went wrong (the bare image's fault kinds; a game's fault is the
/// kernel's to report).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Undefined instruction.
    Undefined,
    /// SWI with no handler.
    Swi,
    /// Prefetch abort.
    PrefetchAbort,
    /// Data abort.
    DataAbort,
    /// The run limit.
    RunLimit,
    /// A panic (the kernel ends the game).
    Panic,
}

impl Fault {
    /// A short fixed name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Undefined => "Undefined",
            Self::Swi => "Swi",
            Self::PrefetchAbort => "PrefetchAbort",
            Self::DataAbort => "DataAbort",
            Self::RunLimit => "RunLimit",
            Self::Panic => "Panic",
        }
    }
}

/// A fault in a game ends it in the kernel, which logs where: nothing to
/// install.
pub fn set_fault_handler(_: fn(Fault, u32) -> !) {}

/// None in a game: the kernel reports its faults, so a crash here is the
/// game's own, on its own stack.
#[cfg(not(rp_frame_pointers))]
#[must_use]
pub fn fault_stack() -> u32 {
    0
}

/// Not kept in a game (the kernel's fault line has it).
#[must_use]
pub fn fault_spsr() -> u32 {
    0
}

/// Not kept in a game.
#[must_use]
pub fn fault_fp() -> u32 {
    0
}

/// The frame pointer (`r11`) here.
#[must_use]
pub fn frame_pointer() -> u32 {
    let fp: u32;
    // SAFETY: reads r11.
    unsafe { core::arch::asm!("mov {}, r11", out(reg) fp, options(nomem, nostack)) };
    fp
}

/// The stack pointer here: where a may-omit build's crash scans for its
/// calls (backtrace.rs, os-slim F4), as `rt::stack_pointer` in an image.
#[cfg(not(rp_frame_pointers))]
#[inline(always)]
#[must_use]
pub fn stack_pointer() -> u32 {
    let sp: u32;
    // SAFETY: reads sp.
    unsafe { core::arch::asm!("mov {}, sp", out(reg) sp, options(nomem, nostack)) };
    sp
}

/// The code the crash's scan of the stack matches return addresses
/// against: none in a game, whose crash path reads nothing (`try_read`
/// refuses every read), so its `CALLS` line is empty, as its frame-pointer
/// walk was.
#[must_use]
pub fn code_and_constants() -> core::ops::Range<usize> {
    0..0
}

/// A word read that can't fault: a game can't recover from a fault (the
/// kernel ends it), so the crash path's reads of unknown addresses are
/// refused.
#[must_use]
pub fn try_read(_: usize) -> Option<u32> {
    None
}

/// The stack's use isn't measured in a game (the kernel's stacks are, and
/// the game's are demand pages: what it touched costs a frame).
#[must_use]
pub fn stack_used() -> (usize, usize) {
    (0, 0)
}

/// No guard words in a game (an overflow faults on the unmapped page
/// below its span).
#[must_use]
pub fn stack_guard_intact() -> bool {
    true
}

// The tick: the game's second thread
// --------------------------------------------------------------------------

static TICK_HOOK: Global<Option<fn()>> = Global::new(None);
/// The pump's period in OS timer ticks; 0 while stopped.
static PERIOD: Shared = Shared::new(0);
/// The pump's thread started (once a run).
static PUMP_UP: Shared = Shared::new(0);

/// Sets the function each beat runs (the bare image's tick interrupt).
pub fn set_tick_hook(f: Option<fn()>) {
    TICK_HOOK.with(|h| *h = f);
}

/// Starts the beat `hz` times a second, on the game's second thread.
pub fn start_tick(hz: u32) {
    PERIOD.set(TICK_HZ / hz.clamp(1, TICK_HZ));
    if PUMP_UP.swap(1) == 0 && sys::is_err(sys::thread(pump, 0)) {
        // No second thread: the beat runs at each unmask instead (the
        // main thread's Global calls), late but never lost; said, since
        // every render then starts late (R959).
        PUMP_UP.set(0);
        log(b"rt: R959 no thread for the pump: its beats run only at the main thread's unmasks\n");
    }
}

/// Stops the beat (the thread sleeps on).
pub fn stop_tick() {
    PERIOD.set(0);
}

/// The beat now, on this thread, with the mask held.
fn beat_now() {
    let was = irq_save();
    if let Some(f) = TICK_HOOK.with(|h| *h) {
        f();
    }
    irq_restore(was);
    // (R959) a beat run at the unmask: counted, and how long it waited,
    // by the thread that ran it
    UNMASK_RUN.set(UNMASK_RUN.get().wrapping_add(1));
    let waited = ticks().wrapping_sub(PENDED_AT.get());
    if waited > UNMASK_LONGEST.get() {
        UNMASK_LONGEST.set(waited);
    }
}

/// The pump's thread: a beat a period; one that finds the main thread
/// masked is left for its unmask.
extern "C" fn pump(_: u32) -> ! {
    // (R959) that the thread runs, and its first wake, said once each:
    // a pump that never wakes leaves every look to the main thread
    log(b"rt: R959 the pump's thread runs\n");
    let mut first = true;
    let mut rec = BeatRecord::new(ticks());
    loop {
        let period = PERIOD.get();
        let asked = if period == 0 { TICK_HZ / 100 } else { period };
        let slept = ticks();
        // (R960) up to a beat, or until the 2700G's line: the TA's done is
        // then looked at within microseconds, not at the next beat
        let line = if period == 0 {
            sys::sleep(asked)
        } else {
            sys::sleep_or_gpu(asked)
        };
        let woke = ticks();
        if first {
            first = false;
            log(b"rt: R959 the pump's first sleep returned\n");
        }
        if period == 0 {
            continue;
        }
        rec.line += u32::from(line == 1);
        let ran = try_take();
        if ran {
            if let Some(f) = TICK_HOOK.with(|h| *h) {
                f();
            }
            give();
        } else {
            PENDED_AT.set(woke);
            PENDING.set(1);
        }
        rec.beat(woke.wrapping_sub(slept).saturating_sub(asked), woke, ran);
        if woke.wrapping_sub(rec.from) >= BEAT_REPORT_TICKS {
            rec.report(woke);
        }
    }
}

// The pump's record (R959: Game Mode's renders started late)
// --------------------------------------------------------------------------
//
// Game Mode's card logs (today-0180 to today-0201) say the TA's done was
// seen 7-10 ms late on average where the bare runner's 1 kHz interrupt
// saw it within 1 ms, and the main thread pumps at its 34 clock reads a
// frame too: for those milliseconds neither thread looked. This says
// which of the three it is, before any fix (the user's): the pump thread
// woken late (the CPU elsewhere: a system call, which the kernel never
// cuts, or a more urgent shell thread), the beat left for the main
// thread's unmask (the mask held), or the kernel's calls of the frame's
// feed themselves long. Log lines only: nothing the game does changes.

/// A report every 5 s of the OS timer.
const BEAT_REPORT_TICKS: u32 = 5 * TICK_HZ;
/// A wake this late counts as late (2 ms, twice the beat).
const LATE_TICKS: u32 = 2 * TICK_HZ / 1000;

/// Beats run at the main thread's unmask, a running count (the main
/// thread writes it, the pump reads it: one word each).
static UNMASK_RUN: Shared = Shared::new(0);
/// When the last beat was left for the unmask, and the longest a beat
/// waited there since the pump's last report (swapped to 0 by it).
static PENDED_AT: Shared = Shared::new(0);
static UNMASK_LONGEST: Shared = Shared::new(0);
/// The kernel's frame-feed calls, running counts: `SYS_DMA_CHAIN` and
/// `SYS_CACHE` calls and their ticks, and the longest of each since the
/// pump's last report (the pump swaps it to 0; a longest written between
/// its read and its swap is lost, a diagnostic's cost).
static CHAIN_CALLS: Shared = Shared::new(0);
static CHAIN_TICKS: Shared = Shared::new(0);
static CHAIN_LONGEST: Shared = Shared::new(0);
static CACHE_CALLS: Shared = Shared::new(0);
static CACHE_TICKS: Shared = Shared::new(0);
static CACHE_LONGEST: Shared = Shared::new(0);

/// Notes a frame-feed call that took `took` ticks: `chain` for
/// `SYS_DMA_CHAIN`, else `SYS_CACHE` (`udma`, `ucpu`).
pub(crate) fn note_call(chain: bool, took: u32) {
    let (n, t, most) = if chain {
        (&CHAIN_CALLS, &CHAIN_TICKS, &CHAIN_LONGEST)
    } else {
        (&CACHE_CALLS, &CACHE_TICKS, &CACHE_LONGEST)
    };
    n.set(n.get().wrapping_add(1));
    t.set(t.get().wrapping_add(took));
    if took > most.get() {
        most.set(took);
    }
}

/// The pump thread's own counts for a report's window.
struct BeatRecord {
    from: u32,
    due: u32,
    ran: u32,
    left: u32,
    late: u32,
    latest: u32,
    last_ran: u32,
    longest_gap: u32,
    /// Beats the 2700G's line woke (R960).
    line: u32,
    /// The running counts at the window's start.
    seen: [u32; 5],
}

impl BeatRecord {
    fn new(now: u32) -> Self {
        Self {
            from: now,
            due: 0,
            ran: 0,
            left: 0,
            late: 0,
            latest: 0,
            last_ran: now,
            longest_gap: 0,
            line: 0,
            seen: Self::running(),
        }
    }

    fn running() -> [u32; 5] {
        [
            UNMASK_RUN.get(),
            CHAIN_CALLS.get(),
            CHAIN_TICKS.get(),
            CACHE_CALLS.get(),
            CACHE_TICKS.get(),
        ]
    }

    fn beat(&mut self, over: u32, at: u32, ran: bool) {
        self.due += 1;
        if over >= LATE_TICKS {
            self.late += 1;
        }
        self.latest = self.latest.max(over);
        if ran {
            self.ran += 1;
            self.longest_gap = self.longest_gap.max(at.wrapping_sub(self.last_ran));
            self.last_ran = at;
        } else {
            self.left += 1;
        }
    }

    fn report(&mut self, now: u32) {
        let now_counts = Self::running();
        let d = |k: usize| now_counts[k].wrapping_sub(self.seen[k]);
        let us = |t: u32| (u64::from(t) * 4 / 13) as u32;
        let each = |ticks: u32, n: u32| us(ticks).checked_div(n).unwrap_or(0);
        let mut line = LineBuf::new();
        let _ = core::fmt::Write::write_fmt(
            &mut line,
            format_args!(
                "rt: R959 the pump's last {} ms: {} beats due ({} woken by the GPU's line, R960), {} run, {} left for the unmask ({} run there, the longest wait {} us); {} woke over 2 ms late, the latest {} us; the longest between beats run {} us; the kernel's frame calls: {} chains ({} us each, the longest {} us), {} cache ({} us each, the longest {} us)\n",
                us(now.wrapping_sub(self.from)) / 1000,
                self.due,
                self.line,
                self.ran,
                self.left,
                d(0),
                us(UNMASK_LONGEST.swap(0)),
                self.late,
                us(self.latest),
                us(self.longest_gap),
                d(1),
                each(d(2), d(1)),
                us(CHAIN_LONGEST.swap(0)),
                d(3),
                each(d(4), d(3)),
                us(CACHE_LONGEST.swap(0)),
            ),
        );
        log(line.bytes());
        let last_ran = self.last_ran;
        *self = Self::new(now);
        self.last_ran = last_ran;
    }
}

/// A log line built on the stack (cut at its room).
struct LineBuf {
    buf: [u8; 448],
    n: usize,
}

impl LineBuf {
    const fn new() -> Self {
        Self {
            buf: [0; 448],
            n: 0,
        }
    }
    fn bytes(&self) -> &[u8] {
        &self.buf[..self.n]
    }
}

impl core::fmt::Write for LineBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let room = self.buf.len() - self.n;
        let take = s.len().min(room);
        self.buf[self.n..self.n + take].copy_from_slice(&s.as_bytes()[..take]);
        self.n += take;
        Ok(())
    }
}

// The profiler: the kernel's
// --------------------------------------------------------------------------

/// The profile's buffer, lent to the kernel while it samples.
static SAMPLES: Global<Option<&'static mut [u8]>> = Global::new(None);
/// Samples the kernel wrote at the last stop or drain.
static TAKEN_SAMPLES: Shared = Shared::new(0);

/// Bytes a sample takes: the PC, then its caller (`SYS_PROFILE`'s form,
/// the bare sampler's).
pub const SAMPLE_BYTES: usize = 8;

fn profile(op: u32, buf: &'static mut [u8], arg: u32) {
    let (at, len) = (buf.as_ptr() as u32, buf.len() as u32);
    if !sys::is_err(sys::profile(op, at, len, arg)) {
        SAMPLES.with(|s| *s = Some(buf));
    }
}

/// Samples the game's PC `hz` times a second into `buf` (the kernel's
/// sampler, the bare image's format).
pub fn start_sampling(buf: &'static mut [u8], hz: u32) {
    profile(sys::PROFILE_TIMER, buf, hz);
}

/// Samples the game's PC every `every` of performance event `event`.
pub fn start_event_sampling(buf: &'static mut [u8], event: u8, every: u32) {
    profile(sys::PROFILE_EVENT | u32::from(event) << 8, buf, every);
}

/// Stops sampling: the buffer, the samples taken, and none dropped.
pub fn stop_sampling() -> Option<(&'static mut [u8], u32, u32)> {
    let n = sys::profile(sys::PROFILE_STOP, 0, 0, 0);
    let buf = SAMPLES.with(Option::take)?;
    let n = if sys::is_err(n) { 0 } else { n };
    TAKEN_SAMPLES.set(n);
    Some((buf, n, 0))
}

/// Samples taken so far (the kernel's drain).
#[must_use]
pub fn samples_taken() -> u32 {
    let n = sys::profile(sys::PROFILE_DRAIN, 0, 0, 0);
    if sys::is_err(n) {
        TAKEN_SAMPLES.get()
    } else {
        TAKEN_SAMPLES.set(n);
        n
    }
}

/// The bare sampler's keep-a-frame filter isn't the kernel's: every sample
/// is kept (a reminder: G7d's measurement decides whether it moves).
pub fn sample_keep(_: u32, _: u32) {}

/// When [`sample_frame`] last drained the kernel's page.
static DRAINED_AT: Shared = Shared::new(0);
/// A drain's spacing in OS timer ticks (3.25 MHz): 250 ms, half the time
/// the kernel's one page (512 samples) takes to fill at 1 kHz.
const DRAIN_TICKS: u32 = 3_250_000 / 4;

/// R970: the kernel samples into one page and drops what finds it full, so
/// the steps' drains alone kept each step's first 512 samples (run
/// today-0233: 2,048 in all, "the play" its first half-second of texture
/// loads). Called each frame: the page drained into the buffer every
/// 250 ms while sampling (one system call), so the whole play is sampled
/// up to the buffer's room, as the bare runner's sampler does.
pub fn sample_frame(_: u32, _: bool) {
    if SAMPLES.with(|s| s.is_none()) {
        return;
    }
    let now = ticks();
    if now.wrapping_sub(DRAINED_AT.get()) < DRAIN_TICKS {
        return;
    }
    DRAINED_AT.set(now);
    let _ = samples_taken();
}

/// See [`sample_keep`].
#[must_use]
pub fn sample_kept() -> (u32, u32) {
    (0, 0)
}

/// See [`sample_keep`].
pub fn set_sample_window(_: u32, _: u32) {}

/// The event counters' totals are the kernel's.
#[must_use]
pub fn event_totals() -> [u64; 5] {
    [0; 5]
}

// Memory
// --------------------------------------------------------------------------

/// The large region as write-allocate (`SYS_LARGE_CACHE`): the
/// megabytes asked for, or 0 if refused. The kernel applies it to the
/// whole region, which is what the runner asks for (its pool).
pub fn write_allocate_sections(from: u32, to: u32) -> u32 {
    if from >= to || sys::is_err(sys::large_cache(true)) {
        return 0;
    }
    (to - from) >> 20
}

/// A line for the run log (the kernel's).
pub fn log(line: &[u8]) {
    sys::log(line);
}

/// What a program adds to a run limit's crash report (`rt`'s, whose
/// watchdog is the kernel's: a game in user mode adds none).
pub type LimitNote = fn(&mut dyn core::fmt::Write) -> core::fmt::Result;

/// `rt`'s note: none here.
#[must_use]
pub const fn limit_note() -> Option<LimitNote> {
    None
}
