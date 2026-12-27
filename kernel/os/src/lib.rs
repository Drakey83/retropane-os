//! The kernel under the OS image (os-build.md O4a, O4b).
//!
//! Rule 0 (written before the code, os-build.md "O4-O6 revised"): Windows
//! CE 5 ran its window manager and drivers as user processes and paid a
//! process switch on every draw; CE 6.0 moved them into the kernel and kept
//! user mode for applications; consoles keep the system UI privileged and
//! sandbox the game. Ours: the shell is linked into this image and runs as
//! the kernel's first thread on the kernel's map, and a game is the one user
//! process, with Game Mode G7's checks on everything it touches. What this
//! crate gives the image:
//!
//! - [`boot`]: the kernel's page tables (RAM at its own address, every
//!   device window at its kernel address, `rp_hal_pxa27x::devmap`) built,
//!   switched to, the first-level table moved into on-chip SRAM (ADR-0006
//!   rule 1); called first thing, before any device is taken.
//! - [`lend_shell`] and [`give_back`]: the shell's RAM, a run of pages from
//!   the OS's RAM's start (`rp_hal_x51v::devices::OS_RAM_BASE`), lent for
//!   good; whatever it doesn't use comes back as the kernel's frames, which
//!   a game gets (with the shell's own pages, frozen, in Game Mode).
//! - [`freeze`]: the shell's RAM frozen for a game and thawed after (pure,
//!   host tested).
//!
//! Host builds hold only the pure parts; the target's code is in `target`.

#![cfg_attr(target_os = "none", no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

pub mod freeze;

#[cfg(all(target_arch = "arm", target_os = "none"))]
mod target;

#[cfg(all(target_arch = "arm", target_os = "none"))]
pub use target::*;
