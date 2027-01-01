//! Where a program's error starts and where it goes on: the registers kept
//! for the walk (`personality/ce/host`'s `catch`), its blocks run, and the
//! thread set down where the walk says.
//!
//! Rule 0. `RaiseException` on Windows CE is a trap into the kernel, which
//! copies the registers out, looks the handler up and copies them back. Here
//! it is a call: the registers go on the thread's own stack and the walk
//! runs right below them. Only a real fault comes by the kernel, once.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use rp_hal_user::{fault_register, fault_resume, fault_set};

use crate::files::exit;
use crate::ways::Program;

/// What is kept: the walk's room and a word below the old stack for the last
/// jump.
const KEPT: u32 = 256 + 8;
/// A fault's code and address, in it.
const FAULT: u32 = 240;

core::arch::global_asm!(
    r#"
    .section .text.rp_ce_raise, "ax"
    .arm
    .balign 4
    @ RaiseException(code, flags, n, args), __CxxThrowException(object, info)
    .global rp_ce_raise
    .type   rp_ce_raise, %function
rp_ce_raise:
    sub     sp, sp, #{kept}
    stmia   sp, {{r0-r12}}
    mov     r1, #0
    b       1f
    .global rp_ce_throw
    .type   rp_ce_throw, %function
rp_ce_throw:
    sub     sp, sp, #{kept}
    stmia   sp, {{r0-r12}}
    mov     r1, #1
1:  add     r0, sp, #{kept}
    str     r0, [sp, #52]
    str     lr, [sp, #56]
    str     lr, [sp, #60]
    mov     r4, sp
    .global rp_ce_raising
    .type   rp_ce_raising, %function
rp_ce_raising:                  @ r4: where the registers are; r1: from where
    mov     r0, r4
    bic     sp, sp, #7
    bl      rp_ce_raised
    ldr     sp, [r4, #52]
    ldr     lr, [r4, #56]
    ldr     r0, [r4, #60]
    str     r0, [sp, #-4]
    ldmia   r4, {{r0-r12}}
    ldr     pc, [sp, #-4]

    @ rp_ce_block(f, a, frame): a block of the program's, r11 its frame.
    .global rp_ce_block
    .type   rp_ce_block, %function
rp_ce_block:
    stmdb   sp!, {{r4-r11, lr}}
    mov     r11, r2
    mov     r12, r0
    mov     r0, r1
    mov     lr, pc              @ (the instruction after the next)
    bx      r12
    .global rp_ce_block_over
    .type   rp_ce_block_over, %function
rp_ce_block_over:
    ldmia   sp!, {{r4-r11, pc}}

    @ rp_ce_try(kept, f, a): f(a), the stack before it at `kept`.
    .global rp_ce_try
    .type   rp_ce_try, %function
rp_ce_try:
    stmdb   sp!, {{r4-r11, lr}}
    str     sp, [r0]
    mov     r0, r2
    mov     lr, pc              @ (the instruction after the next)
    bx      r1
    ldmia   sp!, {{r4-r11, pc}}

    @ rp_ce_left(sp): out of it, from anywhere below it.
    .global rp_ce_left
    .type   rp_ce_left, %function
rp_ce_left:
    mov     sp, r0
    ldmia   sp!, {{r4-r11, pc}}

    @ The same after a fault, the stack put back already. What faulted may
    @ have been Thumb code, and goes on as such: the first word is `mov lr,
    @ r2` to the one and a jump over the next word to the other.
    .global rp_ce_left_either
    .type   rp_ce_left_either, %function
rp_ce_left_either:
    .word   0xE1A0E002
    b       2f
    .word   0x46C04778          @ Thumb: bx pc; nop
2:  ldmia   sp!, {{r4-r11, pc}}
    "#,
    kept = const KEPT,
);

unsafe extern "C" {
    pub(crate) fn rp_ce_raise();
    pub(crate) fn rp_ce_throw();
    fn rp_ce_raising();
    fn rp_ce_block(f: u32, a: u32, frame: u32) -> u32;
    fn rp_ce_block_over();
    fn rp_ce_try(kept: *const AtomicU32, f: extern "C" fn(*const u32), a: *const u32);
    fn rp_ce_left(sp: u32) -> !;
    fn rp_ce_left_either();
}

/// The stack where [`tried`] began, while its function runs.
static TRIED: AtomicU32 = AtomicU32::new(0);

/// `f(a)`, left where it breaks: whether it came to its end.
///
/// Iterate: Windows Mobile ran a program's setup library in its installer's
/// process, so one that broke spoilt an installation; here it runs in the
/// program's own before its first start, and one that broke ended the
/// program, each time it was opened (Opera Mobile 10, X51v, 2026-12-30).
#[optimize(size)]
pub(crate) fn tried(f: extern "C" fn(*const u32), a: &[u32]) -> bool {
    // SAFETY: `f` is ours and `a` lives over the call; what it leaves behind
    // is the program's.
    unsafe { rp_ce_try(&raw const TRIED, f, a.as_ptr()) };
    TRIED.swap(0, Relaxed) != 0
}

/// The fault this thread is serving, if [`tried`]'s function made it: that is
/// left, and what comes after it goes on. Comes back if it wasn't.
#[optimize(size)]
pub fn fault_left() {
    const DEEP: u32 = 1 << 20;
    let sp = TRIED.load(Relaxed);
    if sp.wrapping_sub(fault_register(13)) < DEEP
        && sp != 0
        && fault_set(13, sp)
        && fault_set(15, rp_ce_left_either as *const () as usize as u32)
    {
        TRIED.store(0, Relaxed);
        fault_resume()
    }
}

unsafe extern "Rust" {
    /// [`crate::raised!`]'s, defined by the program.
    safe fn rp_ce_walk(at: u32, code: u32, flags: u32, args: &[u32]) -> bool;
}

/// The program's block at `f`, given `a`, with `frame` in `r11`.
#[must_use]
pub fn block(f: u32, a: u32, frame: u32) -> u32 {
    // SAFETY: code of the program's own, by its own tables; bounded by its
    // process, not by Rust (ADR-0043 rule 6).
    unsafe { rp_ce_block(f, a, frame) }
}

/// Where a block comes back to.
#[must_use]
pub fn block_over() -> u32 {
    rp_ce_block_over as *const () as usize as u32
}

/// The fault this thread is serving, made an error of the program's: it goes
/// on in [`rp_ce_raised`], below its own stack.
#[optimize(size)]
pub fn fault_raised(code: u32, addr: u32) {
    let sp = fault_register(13);
    let Some(at) = sp.checked_sub(KEPT).map(|a| a & !7) else {
        return;
    };
    let p = Program;
    for k in 0..16 {
        p.write(at + 4 * k, &fault_register(k).to_le_bytes());
    }
    p.write(at + FAULT, &code.to_le_bytes());
    p.write(at + FAULT + 4, &addr.to_le_bytes());
    let to = rp_ce_raising as *const () as usize as u32;
    if fault_set(1, 2) && fault_set(4, at) && fault_set(13, at) && fault_set(15, to) {
        fault_resume()
    }
}

/// An error from `RaiseException` (`from` 0), a C++ throw (1) or a fault (2),
/// its registers at `at`. Comes back to go on with those there.
#[optimize(size)]
#[unsafe(no_mangle)]
extern "C" fn rp_ce_raised(at: u32, from: u32) {
    const THROWN: u32 = 0xE06D_7363;
    const LAST: u32 = 1;
    /// A thread's name, told to a debugger (Microsoft's way of it): with none
    /// there it is nothing.
    const NAMED: u32 = 0x406D_1388;
    let p = Program;
    let word = |k: u32| p.word(at + 4 * k);
    let mut args = [0; 15];
    let (code, flags, n) = match from {
        0 => {
            let n = if word(3) == 0 { 0 } else { word(2).min(15) };
            for (k, a) in (0..n).zip(&mut args) {
                *a = p.word(word(3) + 4 * k);
            }
            (word(0), word(1) & LAST, n)
        }
        1 => {
            args[..3].copy_from_slice(&[0x1993_0520, word(0), word(1)]);
            (THROWN, LAST, 3)
        }
        _ => {
            args[1] = word(FAULT / 4 + 1);
            (word(FAULT / 4), 0, 2)
        }
    };
    // (a fault nobody caught is made again, and ends the program as one)
    if !rp_ce_walk(at, code, flags, &args[..n as usize]) && from != 2 && code != NAMED {
        let sp = TRIED.swap(0, Relaxed);
        if sp != 0 {
            // SAFETY: `tried`'s own, further up this very stack: nothing else
            // runs while it does.
            unsafe { rp_ce_left(sp) }
        }
        exit(code)
    }
}
