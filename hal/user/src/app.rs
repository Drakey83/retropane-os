//! The app-program runtime (the owner, 2026-11-14: every app its own
//! program; docs/design/app-scope.md).
//!
//! An app is a PE user image like any process (`hal/user/user.x`,
//! `xtask/src/userimg.rs`). Until the shell runs on the kernel, the shell
//! itself loads it (relocated by `rp-kernel-pe` into memory it owns) and
//! calls its entry once with an opening record; the entry puts the app's
//! state in its own `.bss` ([`AppSlot`]) and hands back the program. Under
//! the kernel the same image becomes a process and the same program is
//! driven over IPC (ADR-0016); only this runtime changes.
//!
//! - [`app_entry!`]: the entry the shell calls, `rp_app_entry(&mut T)`.
//! - With the `app` feature, `_start` (the PE's entry point) branches to
//!   it, and the panic handler stops on an undefined instruction, which the
//!   shell's fault handler reports with the app's address (in the test
//!   stage an app shares the shell's address space: quality audit C99).

use core::cell::{Cell, UnsafeCell};
use core::mem::MaybeUninit;

/// One value of `T` in a program's `.bss`, made once: the app's state.
/// The image is loaded afresh (its `.bss` zeroed) each time it opens, so
/// "once" is once per opening.
pub struct AppSlot<T> {
    taken: Cell<bool>,
    value: UnsafeCell<MaybeUninit<T>>,
}

// SAFETY: the value is reached only through the one `&'static mut` that
// `put_with` hands out, at most once (the flag), so it is never shared; an
// app program runs on the shell's one thread (ARMv5 has no atomics, and
// nothing here needs them).
unsafe impl<T> Sync for AppSlot<T> {}

impl<T> AppSlot<T> {
    /// An empty slot.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            taken: Cell::new(false),
            value: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// The value made by `make`, the first time; `None` after.
    // The one `&'static mut` ever made of the value (the flag): the lint
    // sees only a shared `self` lending a unique borrow (as
    // rp_hal_x51v::cardsink's).
    #[allow(clippy::mut_from_ref)]
    pub fn put_with(&'static self, make: impl FnOnce() -> T) -> Option<&'static mut T> {
        if self.taken.replace(true) {
            return None;
        }
        // SAFETY: the flag was clear, so no reference to the value exists,
        // and none will be made again; the cell lives as long as the image.
        let cell = unsafe { &mut *self.value.get() };
        Some(cell.write(make()))
    }

    /// Makes the value with `init` in the slot itself (`init` writes it
    /// through the `MaybeUninit`, `rp_hal_mem::in_place!`, a field at a
    /// time, and returns it), for an app's state too big to be made on the
    /// stack and moved (the stack rule, P6: Contacts' 31 KB, Notes' 11 KB);
    /// `None` after the first time. As `rp_hal_pxa27x::rt::Slot::put_in`.
    #[allow(clippy::mut_from_ref)]
    pub fn put_in(
        &'static self,
        init: impl FnOnce(&'static mut MaybeUninit<T>) -> &'static mut T,
    ) -> Option<&'static mut T> {
        if self.taken.replace(true) {
            return None;
        }
        // SAFETY: as `put_with`: the flag was clear, so this is the only
        // reference ever made of the value.
        Some(init(unsafe { &mut *self.value.get() }))
    }
}

impl<T> Default for AppSlot<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// The entry the shell calls: `app_entry!(Opening, open)` makes
/// `rp_app_entry(&mut Opening)` call `open`; its last two arguments are the
/// calls' record and what answers one (`rp_app_serve`, O5 P3).
#[macro_export]
macro_rules! app_entry {
    ($t:ty, $f:path, $call:ty, $answer:path) => {
        #[unsafe(no_mangle)]
        extern "Rust" fn rp_app_entry(o: &mut $t) {
            $f(o)
        }
        #[unsafe(no_mangle)]
        extern "Rust" fn rp_app_serve(c: &mut $call) {
            $answer(c)
        }
    };
}

/// Where an app's answering entry lies after its opening one, in bytes
/// (the second word of `_start`).
pub const SERVE: u32 = 4;

#[cfg(all(target_os = "none", feature = "app"))]
core::arch::global_asm!(
    r#"
    .section .text._start, "ax"
    .arm
    .global _start
    @ Two entries, a word each: the opening (r0 = the opening record),
    @ and 4 bytes on (`SERVE`) a call to answer (r0 = the call). Run in
    @ user mode (O5), the way back is SYS_RETURN; run in the shell's mode
    @ (the desktop, until P4 ends), it is lr.
_start:
    b       1f
    b       2f
1:  push    {{r4, lr}}
    bl      rp_app_entry
    b       3f
2:  push    {{r4, lr}}
    bl      rp_app_serve
3:  mrs     r4, cpsr
    tst     r4, #0xF
    popne   {{r4, pc}}
    mov     r7, #2
    swi     #0
"#
);

/// An app's fault: stops on `UDF`, which the shell's fault handler reports
/// with the address (the test stage has no process to end). Never unwinds.
#[cfg(all(target_os = "none", feature = "app"))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: a permanently undefined instruction; the fault handler never
    // returns here.
    unsafe { core::arch::asm!("udf #0", options(noreturn)) }
}
