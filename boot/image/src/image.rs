//! The device side: the crash path, the panic handler and the end.

use core::fmt::Write;

use rp_drv_mbx_display::crash::emergency_console;
#[cfg(not(feature = "user"))]
use rp_drv_pxa_uart::PxaUart;
// Linked in the bare build only; named so the user build's manifest stays
// one (the serial driver is small and never called there).
#[cfg(feature = "user")]
use rp_drv_pxa_uart as _;
use rp_hal_pxa27x::backtrace;
#[cfg(rp_frame_pointers)]
use rp_hal_pxa27x::mmu;
use rp_hal_pxa27x::rt::{self, Global};
use rp_hal_x51v::devices;

/// Where a crash's backtrace starts: the caller's frame record (a
/// frame-pointer build, `--cfg rp_frame_pointers`; 0 in every other build,
/// which has no chain to walk).
#[cfg(rp_frame_pointers)]
macro_rules! here {
    () => {
        rt::frame_pointer()
    };
}
#[cfg(not(rp_frame_pointers))]
macro_rules! here {
    () => {
        0
    };
}

/// How many crashes this run has started ([`super::steps`]).
static DEPTH: Global<u32> = Global::new(0);
/// The image's put-back step ([`on_crash`]).
static PUT_BACK: Global<Option<fn()>> = Global::new(None);
/// The image's step on a crash inside the crash path ([`on_crash_again`]).
static AGAIN: Global<Option<fn()>> = Global::new(None);
/// Only the voltage run's build has that step (`rp-power`, ADR-0031): the
/// other images' crash path is byte for byte as it was.
const AGAIN_ON: bool = option_env!("RP_POWER_VOLTS").is_some();
/// The image's extra crash line ([`crash_note`]).
static NOTE: Global<Option<fn(&mut dyn Write) -> core::fmt::Result>> = Global::new(None);
/// The crash box's writer, set by [`take_mbx`]: only an image that takes
/// the display links the box's console and font (the kernel and others
/// with no screen of their own don't carry them).
static SCREEN: Global<Option<fn(&dyn Fn(&mut dyn Write)) -> bool>> = Global::new(None);

/// From here on a panic inside a guarded call ends that call alone, as a
/// fault there does. For an image that runs guarded calls.
#[cfg(not(feature = "user"))]
pub fn catch_panics() {
    rt::set_unit_panicked(unit_panicked);
}

/// Installs the crash path as the fault handler. [`entry!`](crate:entry)
/// calls it before the image's `main`.
pub fn install() {
    rt::set_fault_handler(fault);
    // A card the program takes is marked so (the loader then has the PC
    // re-read it; reminder R22). A game's card log is the kernel's.
    #[cfg(not(feature = "user"))]
    rp_hal_x51v::cardsink::arm();
}

/// Sets a step to run first on a crash: what the image changed that must
/// not outlive it (say, the clocks it set). It runs on the first crash only:
/// if it faults, the report goes out without it.
pub fn on_crash(put_back: fn()) {
    PUT_BACK.with(|p| *p = Some(put_back));
}

/// Sets a step run before anything else on every crash after the first (the
/// put-back step faulted, or the report did): for a state no loader may ever
/// be given back in, say a lowered core voltage. It need not return.
pub fn on_crash_again(f: fn()) {
    AGAIN.with(|a| *a = Some(f));
}

/// Sets a line written after every crash's own line, to every place the
/// crash goes (say, the kernel's reason for a page fault). Skipped if the
/// first try at the report faulted (it may read what faulted).
pub fn crash_note(note: fn(&mut dyn Write) -> core::fmt::Result) {
    NOTE.with(|n| *n = Some(note));
}

/// Takes the 2700G (registers and local memory) for the image, as
/// `devices::take_mbx`, and turns the crash box on: from here a crash also
/// shows on screen. Images take the display only this way (`cargo xtask
/// lint`), so none that has a screen can go without the box.
pub fn take_mbx() -> Option<(rp_hal_pxa27x::Mmio, &'static mut [u8])> {
    SCREEN.with(|s| *s = Some(screen_box));
    devices::take_mbx()
}

/// Writes the crash box on the plane on screen; false if the display isn't
/// up (nothing taken yet).
fn screen_box(lines: &dyn Fn(&mut dyn Write)) -> bool {
    let Some((regs, vram)) = devices::emergency_mbx() else {
        return false;
    };
    let mut c = emergency_console(
        regs,
        vram,
        crate::BOX_AT,
        crate::BOX_SIZE,
        crate::BOX_SCALE,
        crate::BOX_COLORS,
    );
    lines(&mut c);
    true
}

/// A fault's report (`FAULT <kind> at <address> word .. spsr ..`) as a
/// crash: the runtime's fault handler, and a kernel's for a fault nothing
/// else handles. The word is read only on the first crash: `try_read`
/// can't fault out (its abort resumes at a fixup), but if it ever did, a
/// second report goes without it instead of reading again.
pub fn fault(kind: rt::Fault, addr: u32) -> ! {
    let first = DEPTH.with(|d| *d == 0);
    let detail = crate::FaultDetail {
        word: if first {
            rt::try_read(addr as usize)
        } else {
            None
        },
        spsr: rt::fault_spsr(),
    };
    #[cfg(rp_frame_pointers)]
    let fp = rt::fault_fp();
    // the faulted code's own stack: this one is the exception's
    #[cfg(not(rp_frame_pointers))]
    let fp = rt::fault_stack();
    report(Line::Fault(kind, addr, detail), fp)
}

/// A crash with a message: `rp_image::crash(format_args!(...))`.
#[inline(never)]
pub fn crash(msg: core::fmt::Arguments) -> ! {
    report(Line::Message(msg), here!())
}

/// `v`'s value, or a crash naming `what` and the caller's line: for a call
/// that refuses what it was given (a 2D command whose rectangle the engine
/// can't draw, `rp_drv_blit2d::drawable`, quality audit C47) in a test
/// image, where carrying on would test something else.
#[track_caller]
pub fn need<T>(v: Option<T>, what: &str) -> T {
    match v {
        Some(v) => v,
        None => {
            // (no place in a build without panic places, os-slim F4: the
            // crash's `CALLS` line names it on the PC)
            let at = core::panic::Location::caller();
            if at.line() == 0 {
                crash(format_args!("{what} refused"))
            }
            crash(format_args!(
                "{what} refused at {}:{}",
                at.file(),
                at.line()
            ))
        }
    }
}

/// A setup step that failed: `SETUP-FAIL <what>` reported as a crash, never a
/// silent stop (which the loader would see as a hang).
#[inline(never)]
pub fn fail(what: &str) -> ! {
    report(Line::Failed(what), here!())
}

/// A panic inside a guarded call ends that call, not the image, as a fault
/// there does (R847: a driver's failed check is likelier than its wild
/// pointer): its line and calls go in the run log first, and the caller
/// says what ended. A panic while saying it (the log itself held) leaves
/// the line out. Returns only when the call can't be ended (an interrupt
/// handler's panic), which is then the image's.
#[cfg(not(feature = "user"))]
#[cold]
#[inline(never)]
fn unit_panicked(info: &core::panic::PanicInfo) {
    if !rt::in_guarded() {
        return;
    }
    static SAYING: Global<bool> = Global::new(false);
    if !SAYING.with(|s| core::mem::replace(s, true)) {
        // Ignored on purpose, as in `report`: nowhere left to say it.
        let _ = Line::Panic(info).write(&mut devices::RunLog);
        let _ = devices::RunLog.write_char('\n');
        let _ = trace_line(&mut devices::RunLog, &trace(here!(), true));
    }
    SAYING.with(|s| *s = false);
    rt::abandon_guarded(rt::Fault::Panic, 0);
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    #[cfg(not(feature = "user"))]
    rt::unit_panicked(info);
    report(Line::Panic(info), here!())
}

/// A crash's own line. One type (not a closure per kind): the line's code
/// is in the image once, not once a kind plus a call shim each.
#[derive(Clone, Copy)]
enum Line<'a> {
    Fault(rt::Fault, u32, crate::FaultDetail),
    Message(core::fmt::Arguments<'a>),
    Failed(&'a str),
    Panic(&'a core::panic::PanicInfo<'a>),
}

impl Line<'_> {
    fn write(self, w: &mut dyn Write) -> core::fmt::Result {
        match self {
            Self::Fault(kind, addr, detail) => {
                crate::fault_line(w, kind.name(), addr, detail)?;
                if kind == rt::Fault::RunLimit {
                    if let Some(note) = rt::limit_note() {
                        note(w)?;
                    }
                }
                #[cfg(not(feature = "user"))]
                if kind == rt::Fault::StrayFiq {
                    if let Some(l) = rt::fiq_left() {
                        write!(
                            w,
                            "\nFIQ waiting {:x} {:x}, timer matched {:x} allowed {:x}",
                            l.waiting, l.waiting2, l.matched, l.allowed
                        )?;
                    }
                }
                Ok(())
            }
            Self::Message(msg) => w.write_fmt(msg),
            Self::Failed(what) => {
                w.write_str("SETUP-FAIL ")?;
                w.write_str(what)
            }
            Self::Panic(info) => {
                w.write_str("PANIC ")?;
                write!(w, "{}", info.message())?;
                // (none in a build without panic places, os-slim F4: the
                // `CALLS` line names them on the PC)
                if let Some(l) = info.location().filter(|l| l.line() != 0) {
                    w.write_str(" at ")?;
                    w.write_str(l.file())?;
                    write!(w, ":{}", l.line())?;
                }
                Ok(())
            }
        }
    }
}

/// A crash's backtrace (hal/pxa27x/src/backtrace.rs), walked once for
/// every place it goes: in a frame-pointer build the chain, or `None` when
/// it isn't walked (a crash inside the crash path: the walk reads memory,
/// which may be what faulted); in every other build nothing to walk.
#[cfg(rp_frame_pointers)]
type Trace = Option<backtrace::Chain>;
#[cfg(not(rp_frame_pointers))]
type Trace = Option<u32>;

/// The backtrace from frame pointer `fp`, walked if `walk` (the first crash
/// of a run). The walk reads only word-aligned SDRAM, by `try_read`, which
/// can't fault out.
#[cfg(rp_frame_pointers)]
fn trace(fp: u32, walk: bool) -> Trace {
    walk.then(|| backtrace::walk(fp, mmu::SDRAM, &mut |a| rt::try_read(a as usize)))
}
/// In a may-omit build, where the stack is at the crash: its `CALLS` line
/// is scanned from there (os-slim F4, named on the PC by `cargo xtask
/// symbols`), if `walk`.
#[cfg(not(rp_frame_pointers))]
fn trace(fp: u32, walk: bool) -> Trace {
    walk.then(|| if fp == 0 { rt::stack_pointer() } else { fp })
}

/// The backtrace's line: `CHAIN ...`, or what a build without frame
/// pointers says instead.
#[cfg(rp_frame_pointers)]
fn trace_line(w: &mut dyn Write, t: &Trace) -> core::fmt::Result {
    match t {
        Some(chain) => backtrace::chain_line(w, chain)?,
        None => w.write_str("CHAIN not walked (a crash in the crash path)")?,
    }
    w.write_char('\n')
}
#[cfg(not(rp_frame_pointers))]
fn trace_line(w: &mut dyn Write, t: &Trace) -> core::fmt::Result {
    match t {
        Some(sp) => {
            let code = rt::code_and_constants();
            let code = code.start as u32..code.end as u32;
            backtrace::calls_line(w, *sp, 2048, code, &mut |a| rt::try_read(a as usize))?;
        }
        None => w.write_str(rp_hal_pxa27x::backtrace::NO_CHAIN)?,
    }
    w.write_char('\n')
}

/// The crash path, in its fixed order (the crate's docs). `fp`: where its
/// backtrace starts ([`trace`]). The backtrace goes to the serial line and
/// the run log (so the loader's crash screen and `crashlog.txt`), not the
/// crash box: its two lines hold the crash's own line.
fn report(what: Line, fp: u32) -> ! {
    // Whatever thread the crash cut, the report may reach every device: a
    // helper's grants (O5 P6b, strict) refused it the serial port, and a
    // freeze the run limit caught was reported as an undefined instruction
    // in the abort handler (R847, `emu-today-wall`).
    #[cfg(not(feature = "user"))]
    rp_hal_pxa27x::hosts::lift();
    let depth = DEPTH.with(|d| {
        let was = *d;
        *d = d.saturating_add(1);
        was
    });
    if AGAIN_ON
        && depth > 0
        && let Some(again) = AGAIN.with(|a| *a)
    {
        again();
    }
    let steps = crate::steps(depth);
    let note = if steps.note { NOTE.with(|n| *n) } else { None };
    let trace = trace(fp, steps.note);
    let both = |w: &mut dyn Write| {
        let mut lines = || -> core::fmt::Result {
            what.write(w)?;
            w.write_char('\n')?;
            if let Some(note) = note {
                note(w)?;
                w.write_char('\n')?;
            }
            Ok(())
        };
        // Ignored on purpose: on the crash path there is nowhere left to
        // report a failed write, and each place (serial, screen, run log) is
        // written on its own, so one failing never silences the others.
        let _ = lines();
    };
    if steps.put_back
        && let Some(put_back) = PUT_BACK.with(|p| *p)
    {
        put_back();
    }
    // A game has no serial port (its lines are the run log's).
    #[cfg(not(feature = "user"))]
    if steps.report {
        let mut uart = PxaUart::new(rt::emergency_uart());
        // The report starts on a line of its own (ignored as in `both`).
        let _ = uart.write_char('\n');
        both(&mut uart);
        // Ignored as in `both`.
        let _ = trace_line(&mut uart, &trace);
    }
    // R761 (os-0027: two watchdog resets, the card logs ending at the last
    // line before the hang, no report): the report and its trace into the
    // run log and onto the cards first, programmed, before the screen (the
    // step a hang is likeliest to have broken: the 2700G mid-draw), so a
    // crash that goes on to hang the device keeps its report on the card.
    if steps.report {
        both(&mut devices::RunLog);
        let _ = trace_line(&mut devices::RunLog, &trace);
        #[cfg(not(feature = "user"))]
        rp_hal_x51v::cardsink::flush();
    }
    let shown = steps.screen && SCREEN.with(|s| *s).is_some_and(|screen| screen(&both));
    if steps.report {
        if shown && devices::loader_present() {
            rt::delay_us(crate::BOX_HOLD_US);
        }
        devices::crash_return();
    }
    stop()
}

/// The clean end in Game Mode's game: its exit (the kernel logs it and
/// takes everything back).
#[cfg(feature = "user")]
pub fn finish() -> ! {
    devices::return_to_loader();
    stop()
}

/// The clean end: the deepest stack into the run log, then back to the
/// loader (which sends the log to the PC). Without a loader (the emulator
/// boots some images directly), the deepest stack goes on the serial port
/// instead, so the emulator's 80% rule sees those images too (quality audit
/// C50: `rp-probe` ran at 99% of its stack on the device unseen), then stops.
#[cfg(not(feature = "user"))]
pub fn finish() -> ! {
    devices::return_to_loader();
    let (used, size) = rt::stack_used();
    let mut uart = PxaUart::new(rt::emergency_uart());
    let _ = writeln!(uart, "stack: deepest {used} of {size} bytes");
    if !rt::stack_guard_intact() {
        let _ = writeln!(
            uart,
            "stack: OVERFLOWED: the guard words at its bottom were written"
        );
    }
    stop()
}

/// Stops for good (no loader to go back to). Spins rather than idles: after
/// a fault the core is in abort mode with IRQs masked (the exception entry,
/// hal/pxa27x/src/rt.rs), so no interrupt would wake it.
pub fn stop() -> ! {
    loop {
        core::hint::spin_loop();
    }
}
