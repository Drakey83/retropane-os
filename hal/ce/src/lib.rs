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
#![feature(optimize_attribute)]

pub mod format;
pub mod lines;
pub mod maps;
pub mod math;
pub mod numbers;
pub mod regions;
pub mod strings;
pub mod text;

// The device's own copies, fills and unaligned reads: an old program's
// `memcpy` is the fast one too.
#[cfg(target_os = "none")]
use rp_hal_mem as _;

#[cfg(target_os = "none")]
mod calls;
#[cfg(target_os = "none")]
mod edge;
#[cfg(target_os = "none")]
mod faults;
#[cfg(target_os = "none")]
mod files;
#[cfg(target_os = "none")]
mod floats;
#[cfg(target_os = "none")]
mod libraries;
#[cfg(target_os = "none")]
mod pages;
#[cfg(target_os = "none")]
mod print;
#[cfg(target_os = "none")]
mod threads;
#[cfg(target_os = "none")]
mod ways;

#[cfg(target_os = "none")]
pub use calls::{At, COREDLL, HZ, set_last_error, ticks};
#[cfg(target_os = "none")]
pub use faults::serve as serve_faults;
#[cfg(target_os = "none")]
pub use files::{
    About, Block, Change, Disk, Heap, LONGEST, Opened, Reader, Where, exit, list_word, take_list,
};
#[cfg(target_os = "none")]
pub use floats::FLOATS;
#[cfg(target_os = "none")]
pub use pages::{Pages, start};
#[cfg(target_os = "none")]
pub use threads::{PLACES, Shared, go, nap, stir};
#[cfg(target_os = "none")]
pub use ways::{Program, WAYS, way};

/// The 2700G's registers and memory, lent to the program's process; once.
/// (A program of its own has no crash box: its faults go to
/// [`program!`]'s end and the kernel, and the shell has the screen again.)
#[cfg(target_os = "none")]
#[must_use]
pub fn screen() -> Option<(rp_hal_pxa27x::Mmio, &'static mut [u8])> {
    rp_hal_x51v::devices::take_mbx()
}

/// Names the image's start, `fn() -> !`, and what a fault of our own code
/// goes to: `fn(Option<&Location>) -> !`, which says where in the log and
/// ends the process. (An image of its own crashes through `rp-image`; this
/// one is a program in a process, and the kernel gives the screen back.)
#[macro_export]
macro_rules! program {
    ($main:path, $ended:path) => {
        rp_hal_pxa27x::entry!($main);
        #[panic_handler]
        fn panic(about: &core::panic::PanicInfo<'_>) -> ! {
            $ended(about.location())
        }
    };
}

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

/// Names what `LoadLibrary` and `GetProcAddress` ask: `fn(&[u8]) -> u32`, a
/// library's handle by its file name, and `fn(u32, u16, &[u8]) -> u32`, a
/// function's address by its library's handle and its number, or its name
/// when that is 0. 0: there is none.
#[macro_export]
macro_rules! libraries {
    ($library:path, $function:path) => {
        #[unsafe(no_mangle)]
        fn rp_ce_library(name: &[u8]) -> u32 {
            $library(name)
        }
        #[unsafe(no_mangle)]
        fn rp_ce_function(library: u32, number: u16, name: &[u8]) -> u32 {
            $function(library, number, name)
        }
    };
}

/// Names what answers for the files ([`take_list`], [`list_word`]): a static
/// that is a [`Disk`].
#[macro_export]
macro_rules! files {
    ($disk:path) => {
        #[unsafe(no_mangle)]
        fn rp_ce_disk() -> &'static dyn $crate::Disk {
            &$disk
        }
    };
}

/// Names what answers the functions behind the one door ([`way`]):
/// `fn(usize, u32) -> u64`, given which it is and where its arguments are.
#[macro_export]
macro_rules! calls {
    ($f:path) => {
        #[unsafe(no_mangle)]
        fn rp_ce_answer(which: usize, args: u32) -> u64 {
            $f(which, args)
        }
    };
}

/// Names what a fault that isn't a careful read's goes to:
/// `fn(pc, r0, r1, address) -> !`, on the thread that made it.
#[macro_export]
macro_rules! faulted {
    ($f:path) => {
        #[unsafe(no_mangle)]
        extern "C" fn rp_ce_faulted(pc: u32, r0: u32, r1: u32, addr: u32) -> ! {
            $f(pc, r0, r1, addr)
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
