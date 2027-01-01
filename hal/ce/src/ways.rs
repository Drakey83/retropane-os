//! The one door into the libraries written in safe code
//! (`personality/ce/host`): windows, drawing, sound, 3D and the arithmetic
//! an old compiler calls by name.
//!
//! Rule 0. The usual way is a function with C's calling convention for each
//! of hundreds, its pointers read where they are used: unsafe code all
//! through. Here a program's call becomes its number and the address of its
//! arguments, laid out one after another as Windows CE passes them, so all
//! that is behind the door is safe code the PC tests with a pretended
//! program. The stack, aligned to 4 by an old program, is aligned to 8 once,
//! here. It costs about ten instructions a call; Windows CE's own windows
//! cost it a call into its kernel and a change of process.

use alloc::boxed::Box;
use core::sync::atomic::{AtomicPtr, AtomicU16, AtomicUsize, Ordering::Relaxed};

use rp_hal_user::{LARGE_BASE, LARGE_SECTIONS};

use crate::edge::call;

/// The most of our functions one program may ask for. How many there are to
/// ask for has no limit: one gets its way in when it is asked for. (Each had
/// its own from the start until 2026-12-30: the 769th was "not here", and
/// the thread that plays a program's sounds, after them all, ended the
/// program. And 512 take 2 KB less than 768.)
pub const WAYS: usize = 512;

/// Which function each way given goes to, on the heap: made with the first.
static GOES_TO: AtomicPtr<[AtomicU16; WAYS]> = AtomicPtr::new(core::ptr::null_mut());
/// How many ways are given.
static GIVEN: AtomicUsize = AtomicUsize::new(0);

/// [`GOES_TO`], if it is made.
fn goes_to() -> Option<&'static [AtomicU16; WAYS]> {
    // SAFETY: null, or a box leaked by `way`: never freed, never moved, and
    // changed only through its atomics.
    unsafe { GOES_TO.load(Relaxed).as_ref() }
}

core::arch::global_asm!(
    r#"
    .section .text.rp_ce_ways, "ax"
    .arm
    .balign 4
    .global rp_ce_ways
    .type   rp_ce_ways, %function
rp_ce_ways:
    .rept   {n}
    mov     r12, pc             @ (8 on: which one this is)
    b       rp_ce_way
    .endr
    .type   rp_ce_way, %function
rp_ce_way:
    stmdb   sp!, {{r0-r3}}      @ all its arguments, one after another
    mov     r0, sp
    stmdb   sp!, {{r4, lr}}
    mov     r4, sp
    ldr     r1, 2f
    sub     r1, r12, r1
    mov     r1, r1, lsr #3
    bic     sp, sp, #7          @ (the program's is aligned to 4)
    bl      rp_ce_called
    mov     sp, r4
    ldmia   sp!, {{r4, lr}}
    add     sp, sp, #16
    bx      lr
2:  .word   rp_ce_ways + 8

    @ `setjmp` and `longjmp`: Windows CE's buffer is eleven words, ours ten.
    .global rp_ce_setjmp
    .type   rp_ce_setjmp, %function
rp_ce_setjmp:
    stmia   r0, {{r4-r11, sp, lr}}
    mov     r0, #0
    bx      lr
    .global rp_ce_longjmp
    .type   rp_ce_longjmp, %function
rp_ce_longjmp:
    movs    r12, r1
    moveq   r12, #1             @ (never 0: that is setjmp's own answer)
    ldr     sp, [r0, #32]
    ldr     lr, [r0, #36]
    ldmia   r0, {{r4-r11}}
    mov     r0, r12
    bx      lr
    "#,
    n = const WAYS,
);

unsafe extern "C" {
    fn rp_ce_ways();
    pub(crate) fn rp_ce_setjmp();
    pub(crate) fn rp_ce_longjmp();
}

unsafe extern "Rust" {
    /// [`crate::calls!`]'s, defined by the program.
    safe fn rp_ce_answer(which: usize, args: u32) -> u64;
}

/// The address a program calls function `which` at: the one it had, or a new
/// one (`None`: all [`WAYS`] are given).
#[must_use]
#[optimize(size)]
pub fn way(which: usize) -> Option<u32> {
    // (`MAX`: a way taken and not yet told where it goes)
    let which = u16::try_from(which).ok().filter(|&w| w != u16::MAX)?;
    let table = goes_to().unwrap_or_else(|| {
        let new = Box::into_raw(Box::new([const { AtomicU16::new(u16::MAX) }; WAYS]));
        match GOES_TO.compare_exchange(core::ptr::null_mut(), new, Relaxed, Relaxed) {
            // SAFETY: made just above and never freed.
            Ok(_) => unsafe { &*new },
            Err(first) => {
                // SAFETY: `new` was given to nobody; `first` as `goes_to`.
                unsafe {
                    drop(Box::from_raw(new));
                    &*first
                }
            }
        }
    });
    let given = GIVEN.load(Relaxed).min(WAYS);
    let had = table[..given].iter().position(|t| t.load(Relaxed) == which);
    let k = match had {
        Some(k) => k,
        None => GIVEN
            .fetch_update(Relaxed, Relaxed, |n| (n < WAYS).then_some(n + 1))
            .ok()?,
    };
    // (written before the address is known to anyone; two threads asking for
    // one function at once may get two ways to it)
    table[k].store(which, Relaxed);
    Some(rp_ce_ways as *const () as usize as u32 + 8 * k as u32)
}

#[unsafe(no_mangle)]
extern "C" fn rp_ce_called(args: u32, k: usize) -> u64 {
    match goes_to().and_then(|t| t.get(k)) {
        Some(which) => rp_ce_answer(which.load(Relaxed).into(), args),
        None => 0,
    }
}

/// The program's memory, as it sees it. An address is used as it is, as the
/// functions beside this do (the crate's docs): the program's own, or it
/// faults and the kernel ends the program. Not one of ours: this image's own
/// bytes are refused, so no Rust static can be changed through it.
#[derive(Clone, Copy, Debug)]
pub struct Program;

impl Program {
    /// Whether `at..at + len` is none of this image.
    fn theirs(at: u32, len: usize) -> bool {
        let Some(end) = u32::try_from(len).ok().and_then(|n| at.checked_add(n)) else {
            return false;
        };
        // (the image is at the start of Game Mode's region, its heap after)
        end <= LARGE_BASE || at >= LARGE_SECTIONS
    }

    /// `to.len()` bytes from `at`.
    pub fn read(self, at: u32, to: &mut [u8]) {
        if Self::theirs(at, to.len()) {
            // SAFETY: the program's own memory, as the crate's docs say;
            // `to` is ours, and the two can't meet.
            unsafe {
                core::ptr::copy_nonoverlapping(at as usize as *const u8, to.as_mut_ptr(), to.len());
            }
        }
    }

    /// `from` put at `at`.
    pub fn write(self, at: u32, from: &[u8]) {
        if Self::theirs(at, from.len()) {
            // SAFETY: as `read`.
            unsafe {
                core::ptr::copy_nonoverlapping(from.as_ptr(), at as usize as *mut u8, from.len());
            }
        }
    }

    /// A word, wherever it is.
    #[must_use]
    pub fn word(self, at: u32) -> u32 {
        if !Self::theirs(at, 4) {
            return 0;
        }
        // SAFETY: as `read`.
        unsafe { (at as usize as *const u32).read_unaligned() }
    }

    /// `f` with the `len` bytes at `at`: a picture's, a sound's. One such
    /// loan at a time, and `f` calls nothing of the program's.
    pub fn bytes(self, at: u32, len: usize, f: &mut dyn FnMut(&mut [u8])) {
        if at != 0 && Self::theirs(at, len) {
            // SAFETY: as `read`; the loan is this call's alone (above).
            f(unsafe { core::slice::from_raw_parts_mut(at as usize as *mut u8, len) });
        }
    }

    /// `f` with the `len` bytes at `at` to read, a 3D shape's; several such
    /// loans may be out at once, over the same bytes too. `f` writes nothing
    /// of the program's and calls nothing of it.
    pub fn lend(self, at: u32, len: usize, f: &mut dyn FnMut(&[u8])) {
        if at != 0 && Self::theirs(at, len) {
            // SAFETY: as `read`; only read, for this call alone.
            f(unsafe { core::slice::from_raw_parts(at as usize as *const u8, len) });
        }
    }

    /// The program's function at `f`.
    #[must_use]
    pub fn call(self, f: u32, [a, b, c, d]: [u32; 4]) -> u32 {
        // SAFETY: the program's own function, given what its kind takes; it
        // is bounded by its process, not by Rust (ADR-0043 rule 6).
        unsafe { call(f as usize, a, b, c, d) }
    }

    /// The running thread's place.
    #[must_use]
    pub fn thread(self) -> usize {
        crate::threads::place()
    }
}
