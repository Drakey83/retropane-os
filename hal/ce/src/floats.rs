//! The arithmetic an old compiler asks the system for, at the addresses the
//! program's imports point straight at.
//!
//! Rule 0. On Windows Mobile a game's every `a * b` is a call into
//! `coredll`. Here the import's address is the routine itself: `rp-hal-mem`'s
//! hand-written add, subtract, multiply, divide and comparisons, made for
//! Half-Life and measured on the X51v, and [`crate::numbers`]' conversions.
//! All are ARM code, so an old program's `mov pc` reaches them and comes
//! back with nothing of ours in between, and none touches the stack. A
//! `double`'s sums go to the compiler's library, the stack put right first.

use crate::calls::At;
use crate::numbers as nu;

unsafe extern "C" {
    fn rp_fadd_asm();
    fn rp_fsub_asm();
    fn rp_fmul_asm();
    fn rp_fdiv_asm();
    fn rp_fcmpeq_asm();
    fn rp_fcmplt_asm();
    fn rp_fcmple_asm();
    fn rp_fcmpgt_asm();
    fn rp_fcmpge_asm();
    fn __aeabi_dadd();
    fn __aeabi_dsub();
    fn __aeabi_dmul();
    fn __aeabi_ddiv();
    fn __aeabi_dcmpeq();
    fn __aeabi_dcmplt();
    fn __aeabi_dcmple();
    fn __aeabi_dcmpgt();
    fn __aeabi_dcmpge();
    fn __aeabi_d2f();
    fn __aeabi_f2lz();
    fn __aeabi_f2ulz();
    fn __aeabi_d2lz();
    fn __aeabi_d2ulz();
    fn __aeabi_l2f();
    fn __aeabi_ul2f();
    fn __aeabi_l2d();
    fn __aeabi_ul2d();
    fn __aeabi_ldivmod();
    fn __aeabi_uldivmod();
}

/// The stack put right around a function that takes and gives all in
/// registers. (`r12` may be anything's: the calling convention's scratch.)
macro_rules! level {
    ($f:ident) => {{
        #[unsafe(naked)]
        #[instruction_set(arm::a32)]
        extern "C" fn way() {
            core::arch::naked_asm!(
                "mov r12, sp",
                "bic sp, sp, #7",
                "stmdb sp!, {{r12, lr}}",
                "bl {f}",
                "ldmia sp!, {{r12, lr}}",
                "mov sp, r12",
                "bx lr",
                f = sym $f
            )
        }
        At::new(way as *const ())
    }};
}

/// A conversion written in Rust, ARM code with no stack.
macro_rules! arms {
    ($($name:ident($($a:ident: $t:ty),+) -> $r:ty $body:block)+) => {
        $(
            #[instruction_set(arm::a32)]
            extern "C" fn $name($($a: $t),+) -> $r $body
        )+
    };
}

arms! {
    negs(a: u32) -> u32 { a ^ 1 << 31 }
    negd(a: u64) -> u64 { a ^ 1 << 63 }
    nes(a: u32, b: u32) -> u32 { nu::order(a, b, |a, b| a == b) ^ 1 }
    itos(n: i32) -> u32 { nu::to_single(n.unsigned_abs(), n.cast_unsigned()) }
    utos(n: u32) -> u32 { nu::to_single(n, 0) }
    itod(n: i32) -> u64 { nu::to_double(n.unsigned_abs(), n.cast_unsigned()) }
    utod(n: u32) -> u64 { nu::to_double(n, 0) }
    stoi(a: u32) -> i32 { nu::single_to_int(a) }
    stou(a: u32) -> u32 { nu::single_to_unsigned(a) }
    dtoi(a: u64) -> i32 { nu::double_to_int(a) }
    dtou(a: u64) -> u32 { nu::double_to_unsigned(a) }
    stod(a: u32) -> u64 { nu::widen(a) }
}

/// `__rt_sdiv` and `__rt_udiv`: what it is divided by comes first; the
/// answer in `r0`, what is left in `r1`, as the routines leave them.
macro_rules! swapped {
    ($f:ident) => {{
        unsafe extern "C" {
            fn $f();
        }
        #[unsafe(naked)]
        #[instruction_set(arm::a32)]
        extern "C" fn way() {
            core::arch::naked_asm!(
                "mov r2, r0",
                "mov r0, r1",
                "mov r1, r2",
                "b {f}",
                f = sym $f
            )
        }
        At::new(way as *const ())
    }};
}

/// The upside of a `double`'s equality.
#[unsafe(naked)]
#[instruction_set(arm::a32)]
extern "C" fn ned() {
    core::arch::naked_asm!(
        "mov r12, sp",
        "bic sp, sp, #7",
        "stmdb sp!, {{r12, lr}}",
        "bl {f}",
        "eor r0, r0, #1",
        "ldmia sp!, {{r12, lr}}",
        "mov sp, r12",
        "bx lr",
        f = sym __aeabi_dcmpeq
    )
}

const fn arm(f: *const ()) -> At {
    At::new(f)
}

/// They, by `coredll`'s names.
pub const FLOATS: [(&str, At); 44] = [
    ("__adds", arm(rp_fadd_asm as *const ())),
    ("__subs", arm(rp_fsub_asm as *const ())),
    ("__muls", arm(rp_fmul_asm as *const ())),
    ("__divs", arm(rp_fdiv_asm as *const ())),
    ("__eqs", arm(rp_fcmpeq_asm as *const ())),
    ("__lts", arm(rp_fcmplt_asm as *const ())),
    ("__les", arm(rp_fcmple_asm as *const ())),
    ("__gts", arm(rp_fcmpgt_asm as *const ())),
    ("__ges", arm(rp_fcmpge_asm as *const ())),
    ("__nes", arm(nes as *const ())),
    ("__negs", arm(negs as *const ())),
    ("__negd", arm(negd as *const ())),
    ("__itos", arm(itos as *const ())),
    ("__utos", arm(utos as *const ())),
    ("__itod", arm(itod as *const ())),
    ("__utod", arm(utod as *const ())),
    ("__stoi", arm(stoi as *const ())),
    ("__stou", arm(stou as *const ())),
    ("__dtoi", arm(dtoi as *const ())),
    ("__dtou", arm(dtou as *const ())),
    ("__stod", arm(stod as *const ())),
    ("__dtos", level!(__aeabi_d2f)),
    ("__addd", level!(__aeabi_dadd)),
    ("__subd", level!(__aeabi_dsub)),
    ("__muld", level!(__aeabi_dmul)),
    ("__divd", level!(__aeabi_ddiv)),
    ("__eqd", level!(__aeabi_dcmpeq)),
    ("__ned", arm(ned as *const ())),
    ("__ltd", level!(__aeabi_dcmplt)),
    ("__led", level!(__aeabi_dcmple)),
    ("__gtd", level!(__aeabi_dcmpgt)),
    ("__ged", level!(__aeabi_dcmpge)),
    ("__stoi64", level!(__aeabi_f2lz)),
    ("__stou64", level!(__aeabi_f2ulz)),
    ("__dtoi64", level!(__aeabi_d2lz)),
    ("__dtou64", level!(__aeabi_d2ulz)),
    ("__i64tos", level!(__aeabi_l2f)),
    ("__u64tos", level!(__aeabi_ul2f)),
    ("__i64tod", level!(__aeabi_l2d)),
    ("__u64tod", level!(__aeabi_ul2d)),
    ("__rt_sdiv", swapped!(__aeabi_idivmod)),
    ("__rt_udiv", swapped!(__aeabi_uidivmod)),
    // (the answer in `r0` and `r1`, what is left in `r2` and `r3`)
    ("__rt_sdiv64by64", level!(__aeabi_ldivmod)),
    ("__rt_udiv64by64", level!(__aeabi_uldivmod)),
];
