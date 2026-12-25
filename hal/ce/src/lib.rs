//! The edge between a Windows Mobile program and RetroPane's own system
//! libraries (ADR-0043): the program's pages ([`Pages`]), its start, and
//! the functions it calls ([`COREDLL`]). All the `unsafe` an old program
//! brings is in this crate (only `hal/*` may hold any).
//!
//! Rule 0. Windows Mobile's `coredll.dll` is a file mapped into every
//! process, a stub that traps into the kernel for most calls. Ours is a
//! table of plain functions linked into the image that loads the program,
//! in the program's own process: a call is one indirect branch, and only
//! what needs the kernel (time asleep, the log, the end) goes there.
//!
//! **What protects what.** A pointer the program passes is used as it is:
//! it is the program's own memory or it faults, and the kernel ends the
//! program. Nothing here is protected from the program either (one address
//! space), so nothing here is trusted by the kernel (ADR-0043 rule 6).
//!
//! The behaviours are Microsoft's public documentation of each function.

#![cfg_attr(not(test), no_std)]

pub mod strings;
pub mod text;

// The device's own copies, fills and unaligned reads: an old program's
// `memcpy` is the fast one too.
#[cfg(target_os = "none")]
use rp_hal_mem as _;

#[cfg(target_os = "none")]
mod calls;
#[cfg(target_os = "none")]
mod pages;

#[cfg(target_os = "none")]
pub use calls::{At, COREDLL, HZ, ticks};
#[cfg(target_os = "none")]
pub use pages::{Pages, start};

/// Names what an import with no function of ours calls: `fn(u32) -> !`,
/// given the import's place in the program's import table (0 the first).
#[macro_export]
macro_rules! missing {
    ($f:path) => {
        #[unsafe(no_mangle)]
        extern "C" fn rp_ce_missing(which: u32) -> ! {
            $f(which)
        }
    };
}

#[cfg(target_os = "none")]
unsafe extern "C" {
    /// [`missing!`]'s function, defined by the program.
    safe fn rp_ce_missing(which: u32) -> !;
}

/// Where [`missing!`]'s function is, for [`guard`].
#[cfg(target_os = "none")]
#[must_use]
pub fn missing_at() -> u32 {
    rp_ce_missing as *const () as usize as u32
}

/// A guard's length in the program's pages ([`guard`]).
pub const GUARD: u32 = 16;

/// The code an import with no function of ours points at: its number into
/// `r0`, and on to the handler at `to`. Four words: two ARM instructions,
/// each reading the word eight bytes on, then those two words. Written into
/// pages that are code from then on.
#[must_use]
pub const fn guard(which: u32, to: u32) -> [u32; 4] {
    [
        0xE59F_0000, // ldr r0, [pc, #0]: the word 8 on
        0xE59F_F000, // ldr pc, [pc, #0]: the word 8 on
        which,
        to,
    ]
}
