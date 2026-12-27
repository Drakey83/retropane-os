//! The atomic operations LLVM calls on the PXA270 (R642, K12b): ARMv5 has
//! no LDREX/STREX, so with atomics on in the target spec every atomic
//! read-modify-write becomes a call to the generic `__atomic_*` functions
//! (GCC's libatomic ABI), which an image must provide. rustls needs them
//! (`alloc::sync::Arc`, once_cell).
//!
//! What others do: Linux on ARMv5 gives user space its kernel helpers
//! (`__kuser_cmpxchg`, a sequence the kernel restarts if it was
//! interrupted); libatomic falls back to a lock table. Ours: the PXA270 has
//! one core, so an operation done with interrupts masked (the same
//! `irq_save` every `Global` uses: the CPU's mask in the bare runtime, the
//! game threads' shared mask in the user build) is exact, costs a few
//! instructions, and needs no lock table or kernel entry. A plain aligned
//! load or store of a word or less is one instruction, atomic on one core
//! by itself, so those mask nothing.
//!
//! On the host the same functions are ordinary Rust functions (not under
//! the libatomic names) so the tests can call them.

#[cfg(all(target_arch = "arm", target_os = "none"))]
use crate::rt::{irq_restore, irq_save};

#[cfg(not(all(target_arch = "arm", target_os = "none")))]
fn irq_save() -> u32 {
    0
}
#[cfg(not(all(target_arch = "arm", target_os = "none")))]
fn irq_restore(_: u32) {}

/// `f` with interrupts masked (one core: nothing else runs meanwhile).
#[inline(always)]
fn masked<R>(f: impl FnOnce() -> R) -> R {
    let was = irq_save();
    let r = f();
    irq_restore(was);
    r
}

macro_rules! sized {
    ($t:ty, $load:ident, $store:ident, $xchg:ident, $cas:ident,
     $add:ident, $sub:ident, $and:ident, $or:ident, $xor:ident, $nand:ident) => {
        /// An atomic load (one instruction on one core).
        ///
        /// # Safety
        /// `p` valid and aligned for its type.
        #[cfg_attr(all(target_arch = "arm", target_os = "none"), unsafe(no_mangle))]
        pub unsafe extern "C" fn $load(p: *const $t, _order: i32) -> $t {
            // SAFETY: the caller's.
            unsafe { p.read_volatile() }
        }

        /// An atomic store (one instruction on one core).
        ///
        /// # Safety
        /// `p` valid and aligned for its type.
        #[cfg_attr(all(target_arch = "arm", target_os = "none"), unsafe(no_mangle))]
        pub unsafe extern "C" fn $store(p: *mut $t, v: $t, _order: i32) {
            // SAFETY: the caller's.
            unsafe { p.write_volatile(v) }
        }

        /// An atomic swap: the old value.
        ///
        /// # Safety
        /// `p` valid and aligned for its type.
        #[cfg_attr(all(target_arch = "arm", target_os = "none"), unsafe(no_mangle))]
        pub unsafe extern "C" fn $xchg(p: *mut $t, v: $t, _order: i32) -> $t {
            // SAFETY: the caller's; masked, so no one else touches it.
            masked(|| unsafe {
                let old = p.read_volatile();
                p.write_volatile(v);
                old
            })
        }

        /// An atomic compare and swap: whether `*p` held `*expected` (and now
        /// holds `desired`); if not, `*expected` gets what it held.
        ///
        /// # Safety
        /// `p` and `expected` valid and aligned for their type.
        #[cfg_attr(all(target_arch = "arm", target_os = "none"), unsafe(no_mangle))]
        pub unsafe extern "C" fn $cas(
            p: *mut $t,
            expected: *mut $t,
            desired: $t,
            _success: i32,
            _failure: i32,
        ) -> bool {
            // SAFETY: the caller's; masked, so no one else touches `*p`.
            masked(|| unsafe {
                let cur = p.read_volatile();
                if cur == *expected {
                    p.write_volatile(desired);
                    true
                } else {
                    *expected = cur;
                    false
                }
            })
        }

        sized!(@op $t, $add, |a: $t, b: $t| a.wrapping_add(b));
        sized!(@op $t, $sub, |a: $t, b: $t| a.wrapping_sub(b));
        sized!(@op $t, $and, |a: $t, b: $t| a & b);
        sized!(@op $t, $or, |a: $t, b: $t| a | b);
        sized!(@op $t, $xor, |a: $t, b: $t| a ^ b);
        sized!(@op $t, $nand, |a: $t, b: $t| !(a & b));
    };
    (@op $t:ty, $name:ident, $f:expr) => {
        /// An atomic read-modify-write: the old value.
        ///
        /// # Safety
        /// `p` valid and aligned for its type.
        #[cfg_attr(all(target_arch = "arm", target_os = "none"), unsafe(no_mangle))]
        pub unsafe extern "C" fn $name(p: *mut $t, v: $t, _order: i32) -> $t {
            // SAFETY: the caller's; masked, so no one else touches it.
            masked(|| unsafe {
                let old = p.read_volatile();
                p.write_volatile(($f)(old, v));
                old
            })
        }
    };
}

sized!(
    u8,
    __atomic_load_1,
    __atomic_store_1,
    __atomic_exchange_1,
    __atomic_compare_exchange_1,
    __atomic_fetch_add_1,
    __atomic_fetch_sub_1,
    __atomic_fetch_and_1,
    __atomic_fetch_or_1,
    __atomic_fetch_xor_1,
    __atomic_fetch_nand_1
);
sized!(
    u16,
    __atomic_load_2,
    __atomic_store_2,
    __atomic_exchange_2,
    __atomic_compare_exchange_2,
    __atomic_fetch_add_2,
    __atomic_fetch_sub_2,
    __atomic_fetch_and_2,
    __atomic_fetch_or_2,
    __atomic_fetch_xor_2,
    __atomic_fetch_nand_2
);
sized!(
    u32,
    __atomic_load_4,
    __atomic_store_4,
    __atomic_exchange_4,
    __atomic_compare_exchange_4,
    __atomic_fetch_add_4,
    __atomic_fetch_sub_4,
    __atomic_fetch_and_4,
    __atomic_fetch_or_4,
    __atomic_fetch_xor_4,
    __atomic_fetch_nand_4
);

/// A full fence: one core with no reordering store buffer visible to
/// itself, so only the compiler's ordering matters.
///
/// Never `compiler_fence` here: on this target LLVM makes it a call to
/// `__sync_synchronize`, this function, which then called itself until the
/// stack ran out (the X51v's first secure station, 2026-12-16; `xtask
/// stacks` now refuses a runtime function that calls itself).
#[cfg_attr(all(target_arch = "arm", target_os = "none"), unsafe(no_mangle))]
pub extern "C" fn __sync_synchronize() {
    // SAFETY: no instruction; memory is taken as changed (no `nomem`), which
    // is the fence the compiler keeps.
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    unsafe {
        core::arch::asm!("", options(nostack, preserves_flags));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_operation_returns_the_old_value_and_leaves_the_new() {
        let mut w = 10u32;
        let p = &raw mut w;
        // SAFETY: `w` is this test's own, aligned, and nothing else has it.
        unsafe {
            assert_eq!(__atomic_fetch_add_4(p, 5, 5), 10);
            assert_eq!(__atomic_fetch_sub_4(p, 3, 5), 15);
            assert_eq!(__atomic_fetch_and_4(p, 0b1010, 5), 12);
            assert_eq!(__atomic_fetch_or_4(p, 1, 5), 8);
            assert_eq!(__atomic_fetch_xor_4(p, 0xF, 5), 9);
            assert_eq!(__atomic_fetch_nand_4(p, 0xFF, 5), 6);
            assert_eq!(__atomic_load_4(p, 5), !6u32);
            assert_eq!(__atomic_exchange_4(p, 7, 5), !6u32);
            __atomic_store_4(p, 0, 5);
            assert_eq!(__atomic_fetch_sub_4(p, 1, 5), 0, "wraps");
            assert_eq!(w, u32::MAX);
        }
        let mut b = 0xFFu8;
        // SAFETY: as `w`.
        unsafe {
            assert_eq!(__atomic_fetch_add_1(&raw mut b, 1, 5), 0xFF);
        }
        assert_eq!(b, 0, "a byte wraps in its own width");
        let mut h = 0x8000u16;
        // SAFETY: as `w`.
        unsafe {
            assert_eq!(__atomic_fetch_or_2(&raw mut h, 1, 5), 0x8000);
        }
        assert_eq!(h, 0x8001);
    }

    #[test]
    fn a_compare_and_swap_swaps_only_on_a_match_and_says_what_was_there() {
        let mut w = 4u32;
        let mut want = 4u32;
        // SAFETY: both are this test's own, aligned, and nothing else has them.
        let swapped = unsafe { __atomic_compare_exchange_4(&raw mut w, &raw mut want, 9, 5, 5) };
        assert!(swapped);
        assert_eq!((w, want), (9, 4));
        let mut want = 4u32;
        // SAFETY: as above.
        let swapped = unsafe { __atomic_compare_exchange_4(&raw mut w, &raw mut want, 1, 5, 5) };
        assert!(!swapped);
        assert_eq!(
            (w, want),
            (9, 9),
            "unchanged, and the expected value updated"
        );
    }
}
