//! RetroPane HAL for the Intel PXA27x.
//!
//! HAL crates are the only place real MMIO (and therefore `unsafe`) is allowed
//! (DESIGN.md §3.1). Every `unsafe` block carries a `SAFETY:` comment, and
//! clippy enforces it.

#![no_std]
// Cold code built for size on the device (ADR-0005 rule 8).
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

use core::ptr::NonNull;

use rp_hal_api::{RegisterBus, RegisterBus8, RegisterBus16};

pub mod atomics;
pub mod backtrace;
pub mod buscheck;
pub mod clocks;
pub mod codewalk;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod cpu;
#[cfg(all(target_arch = "arm", target_os = "none", feature = "user"))]
#[path = "ucpu.rs"]
pub mod cpu;
pub mod devmap;
pub mod diag;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod dma;
#[cfg(all(target_arch = "arm", target_os = "none", feature = "user"))]
#[path = "udma.rs"]
pub mod dma;
pub mod dma_map;
pub mod dmachain;
pub mod dmaqueue;
pub mod dmaring;
pub mod elapsed;
#[cfg(all(target_arch = "arm", target_os = "none"))]
pub mod global;
pub mod handback;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod handoff;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod heap;
pub(crate) mod held;
pub mod hosts;
#[cfg(all(target_arch = "arm", target_os = "none"))]
pub mod iwmmxt;
pub mod jitter;
pub mod mmu;
pub mod pmu;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod rt;
#[cfg(all(target_arch = "arm", target_os = "none", feature = "user"))]
#[path = "urt.rs"]
pub mod rt;
pub mod rtc;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod shared;
pub mod soc;
pub mod spirun;
pub mod sram_map;
pub mod standby;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod testprog;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod thread;
#[cfg(all(target_arch = "arm", target_os = "none"))]
mod unaligned;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod user;

// Every bare-metal image gets RetroPane's memcpy family (ldm/stm bulk loops)
// instead of compiler-builtins' (docs/perf.md).
#[cfg(all(target_arch = "arm", target_os = "none"))]
use rp_hal_mem as _;

/// Physical base of the full-function UART (FFUART).
pub const FFUART_BASE: usize = 0x4010_0000;
/// The Bluetooth UART's registers (PXA27x memory map).
pub const BTUART_BASE: usize = 0x4020_0000;
/// Size of each UART's register window.
pub const UART_WINDOW: usize = 0x30;

/// A memory-mapped register bank accessed with volatile 32-bit loads and stores.
#[derive(Debug)]
pub struct Mmio {
    base: NonNull<u32>,
    len: usize,
}

impl Mmio {
    /// Wraps the register bank at `base`, spanning `len` bytes.
    ///
    /// # Safety
    /// `base..base + len` must be a mapped, 4-byte-aligned register window that
    /// is valid for volatile reads and writes for as long as this `Mmio` lives,
    /// and nothing else may access it concurrently.
    #[must_use]
    pub const unsafe fn new(base: NonNull<u32>, len: usize) -> Self {
        Self { base, len }
    }

    fn reg(&self, offset: usize) -> *mut u32 {
        if !(offset.is_multiple_of(4) && offset + 4 <= self.len) {
            bad_offset();
        }
        // `offset / 4` is in bounds per the assertion above.
        self.base.as_ptr().wrapping_add(offset / 4)
    }
}

/// A register access outside its window or misaligned: a panic at the
/// access site (`track_caller` names the file and line). Cold, never
/// inlined and with a plain message: every access site keeps only a compare
/// and a branch, and no formatting code reaches an image through it (an
/// inlined formatted assert grew rp-pxa-mmc's FIFO read loop and cost
/// rp-bench's `sd_read_block` 15%, 2026-10-21, quality audit C38;
/// ADR-0005 rule 8).
#[cold]
#[inline(never)]
#[track_caller]
fn bad_offset() -> ! {
    panic!("register offset out of range or unaligned")
}

impl RegisterBus for Mmio {
    fn read32(&mut self, offset: usize) -> u32 {
        let reg = self.reg(offset);
        // SAFETY: `reg` is aligned and inside the window, which the caller of
        // `Mmio::new` guaranteed is valid for volatile access.
        unsafe { reg.read_volatile() }
    }

    fn write32(&mut self, offset: usize, value: u32) {
        let reg = self.reg(offset);
        // SAFETY: as in `read32`.
        unsafe { reg.write_volatile(value) }
    }

    /// The window looked at once for them all, and a load and a store a
    /// word (ARM code whatever its crate is: a Thumb caller's loop made a
    /// call a word, 7% of an old game's time on the X51v, 2026-12-29).
    #[inline(never)]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
    fn write_run(&mut self, offset: usize, values: &[u32]) {
        let Some(last) = values.len().checked_sub(1) else {
            return;
        };
        let _ = self.reg(offset + 4 * last);
        let first = self.reg(offset);
        for (k, &v) in values.iter().enumerate() {
            // SAFETY: as in `read32`: the last of them, and so each before
            // it, is inside the window.
            unsafe { first.wrapping_add(k).write_volatile(v) }
        }
    }
}

impl Mmio {
    fn reg16(&self, offset: usize) -> *mut u16 {
        if !(offset.is_multiple_of(2) && offset + 2 <= self.len) {
            bad_offset();
        }
        self.base.as_ptr().cast::<u16>().wrapping_add(offset / 2)
    }
}

impl RegisterBus16 for Mmio {
    fn read16(&mut self, offset: usize) -> u16 {
        let reg = self.reg16(offset);
        // SAFETY: aligned and inside the window, which the caller of
        // `Mmio::new` guaranteed is valid for volatile access.
        unsafe { reg.read_volatile() }
    }

    fn write16(&mut self, offset: usize, value: u16) {
        let reg = self.reg16(offset);
        // SAFETY: as in `read16`.
        unsafe { reg.write_volatile(value) }
    }
}

impl RegisterBus8 for Mmio {
    fn read8(&mut self, offset: usize) -> u8 {
        if offset >= self.len {
            bad_offset();
        }
        let reg = self.base.as_ptr().cast::<u8>().wrapping_add(offset);
        // SAFETY: inside the window, which the caller of `Mmio::new`
        // guaranteed is valid for volatile access.
        unsafe { reg.read_volatile() }
    }

    fn write8(&mut self, offset: usize, value: u8) {
        if offset >= self.len {
            bad_offset();
        }
        let reg = self.base.as_ptr().cast::<u8>().wrapping_add(offset);
        // SAFETY: as in `read8`.
        unsafe { reg.write_volatile(value) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_api::Field;

    // Volatile access works on ordinary memory too, so a local array stands in
    // for a register window on the host.
    fn with_window(f: impl FnOnce(&mut Mmio)) {
        let mut regs = [0u32; 4];
        let base = NonNull::new(regs.as_mut_ptr()).unwrap();
        // SAFETY: `regs` outlives `mmio`, is aligned and is 16 bytes long.
        let mut mmio = unsafe { Mmio::new(base, 16) };
        f(&mut mmio);
    }

    #[test]
    fn reads_back_writes() {
        with_window(|mmio| {
            mmio.write32(0x8, 0xDEAD_BEEF);
            assert_eq!(mmio.read32(0x8), 0xDEAD_BEEF);
            mmio.modify(0x8, Field::new(0, 16), 0);
            assert_eq!(mmio.read32(0x8), 0xDEAD_0000);
        });
    }

    #[test]
    fn eight_bit_access_hits_the_right_byte() {
        with_window(|mmio| {
            mmio.write32(0xC, 0);
            mmio.write8(0xE, 0x5A);
            assert_eq!(mmio.read32(0xC), 0x005A_0000);
            assert_eq!(mmio.read8(0xE), 0x5A);
        });
    }

    #[test]
    fn sixteen_bit_access_hits_the_right_halfword() {
        with_window(|mmio| {
            mmio.write32(0x4, 0);
            mmio.write16(0x6, 0xBEEF);
            assert_eq!(mmio.read32(0x4), 0xBEEF_0000);
            assert_eq!(mmio.read16(0x6), 0xBEEF);
        });
    }

    #[test]
    #[should_panic(expected = "out of range")]
    fn rejects_out_of_range() {
        with_window(|mmio| {
            mmio.read32(0x10);
        });
    }
}
