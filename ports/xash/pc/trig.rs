//! The X51v's own `sin` and `cos` (`hal/mem/src/trig.rs`, R294) as a static
//! library for the PC's Half-Life build (K13, 2026-12-22; xtask's
//! `xashpc::trig_lib` builds it, every game DLL links it before picolibc).
//!
//! Iterate, don't imitate (rule 0). The PC build was the X51v's C with
//! picolibc's `sin` and `cos`, while the X51v's modules take ours; the two
//! round differently in the last place, so a tape recorded on the PC
//! drifted in the X51v's emulator at c0a0's frame 608 (the tram's velocity
//! 1 to 4 ulps apart). Speedrun tools accept a platform's drift and
//! resync by hand; ours gives both platforms the very same source, so the
//! numbers are the same bits on both and a PC tape replays on the X51v.

#![no_std]

#[path = "../../../hal/mem/src/trig.rs"]
#[allow(dead_code)]
mod trig;

/// The marker Rust's MSVC target asks for in any object with floats
/// (MSVC's C runtime defines it; the DLLs here carry picolibc, not that
/// runtime): its value is never read.
#[allow(non_upper_case_globals)]
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;

/// No unwinding and nothing to report to: a panic (none is reachable;
/// the functions index fixed tables with masked values) stops here.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
