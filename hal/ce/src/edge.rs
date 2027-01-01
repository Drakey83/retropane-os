//! Both ways across the edge between the program's code and ours.
//!
//! Ours is Thumb (half the bytes); a program is ARM, and one built for the
//! processors before 2002 can't call Thumb: its compiler's `mov pc, r3` and
//! `mov pc, lr` don't switch. So a program is only ever given an ARM address
//! ([`arm!`]), and only ever called from ARM code ([`call`]), which it comes
//! back to.
//!
//! Rule 0. The linker's own veneers are for branches it can see, and would
//! take 16 bytes and a register each; these take 8 and none.

/// The ARM address of a function: a load of where it is into `pc`, which does
/// switch.
macro_rules! arm {
    ($f:path) => {{
        #[unsafe(naked)]
        #[instruction_set(arm::a32)]
        extern "C" fn way() {
            core::arch::naked_asm!("ldr pc, [pc, #-4]", ".word {f}", f = sym $f)
        }
        way as *const ()
    }};
}
pub(crate) use arm;

/// The program's function at `f`, given `a` to `d` (as many as it takes).
#[unsafe(naked)]
#[instruction_set(arm::a32)]
pub(crate) unsafe extern "C" fn call(f: usize, a: u32, b: u32, c: u32, d: u32) -> u32 {
    core::arch::naked_asm!(
        "stmdb sp!, {{r4, lr}}",
        "mov r4, r0",
        "mov r0, r1",
        "mov r1, r2",
        "mov r2, r3",
        "ldr r3, [sp, #8]",
        "mov lr, pc", // (the instruction after the next)
        "bx r4",
        "ldmia sp!, {{r4, pc}}",
    )
}

/// The same for one that takes seven: `a`, `b`, then five noughts, three of
/// them on the stack, where `Install_Exit`'s last are.
#[unsafe(naked)]
#[instruction_set(arm::a32)]
pub(crate) unsafe extern "C" fn call_with_noughts(f: usize, a: u32, b: u32) -> u32 {
    core::arch::naked_asm!(
        "stmdb sp!, {{r4, lr}}",
        "mov r4, r0",
        "mov r0, r1",
        "mov r1, r2",
        "mov r2, #0",
        "mov r3, #0",
        "mov r12, #0",
        "stmdb sp!, {{r2, r3, r12}}",
        "mov lr, pc", // (the instruction after the next)
        "bx r4",
        "add sp, sp, #12",
        "ldmia sp!, {{r4, pc}}",
    )
}

/// The compiler's own 64-bit divides, in front of which the linker puts
/// these (`--wrap`, the host's `build.rs`): an old program's stack is aligned
/// to 4 bytes, so ours below it too, and the library's divide stores its
/// remainder two registers at once, which needs 8. It isn't ours to build
/// without them, as this crate is, and any `/` on a `u64` calls it:
/// `GetTickCount` faulted in `rp-wmthreads` (2026-12-26). Everything travels
/// in registers, so the stack can move under the call.
macro_rules! level {
    ($name:ident, $real:ident) => {
        unsafe extern "C" {
            fn $real();
        }
        #[unsafe(naked)]
        #[unsafe(no_mangle)]
        #[instruction_set(arm::a32)]
        extern "C" fn $name() {
            core::arch::naked_asm!(
                "mov r12, sp",
                "bic sp, sp, #7",
                "stmdb sp!, {{r12, lr}}",
                "bl {real}",
                "ldmia sp!, {{r12, lr}}",
                "mov sp, r12",
                "bx lr",
                real = sym $real,
            )
        }
    };
}
level!(__wrap___aeabi_uldivmod, __real___aeabi_uldivmod);
level!(__wrap___aeabi_ldivmod, __real___aeabi_ldivmod);
