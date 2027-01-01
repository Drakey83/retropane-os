//! Kernel threads: saved contexts and the context switch (ADR-0010).
//!
//! The kernel is non-preemptive (ADR-0010 rule 4): a thread gives up the CPU
//! only at a scheduling point (a wait, a sleep, a yield, or the return from
//! an exception), always by calling [`switch`]. So a context is just what the
//! ARM calling convention says a callee must preserve: `r4`-`r11` and the
//! return address, pushed on the thread's own kernel stack with one `push`.
//! Only the stack pointer stays here, indexed by thread number (the
//! scheduler's `Tid`): one word per thread instead of ten (~1 KiB for
//! 255 threads, not 10 KiB), and the kernel never handles raw stack
//! pointers.

use core::ptr::addr_of_mut;

/// Threads the HAL keeps contexts for (matches the scheduler's table; the
/// kernel image checks at build time).
pub const MAX_THREADS: usize = 255;

/// Per thread: its kernel stack pointer while it isn't running (its
/// `r4`-`r11` and return address are pushed just above).
static mut SPS: [u32; MAX_THREADS] = [0; MAX_THREADS];

/// Words `rp_switch` pushes: `r4`-`r11`, `lr`.
const SAVED_WORDS: usize = 9;

/// The word at the bottom of every prepared thread's stack: a thread that
/// went past its stack wrote over it (2026-11-23, Game Mode G7a: a 744-byte
/// `on_syscall` frame held at every nesting level of a migrating call ran
/// a 4 KiB kernel stack into its neighbour, and the emulator showed only
/// garbage contexts, `not a process slot` and re-entered globals, a
/// different one each run).
pub const STACK_GUARD: u32 = 0x57AC_6A4D;

/// Per thread: its stack's lowest word's address (0: not prepared here,
/// such as the boot thread, which has its own guard).
static mut BOTTOMS: [u32; MAX_THREADS] = [0; MAX_THREADS];

/// Per thread: its stack's length in words (0: not prepared here).
static mut LENS: [u32; MAX_THREADS] = [0; MAX_THREADS];

/// Words at the bottom of thread `i`'s stack never written since it was
/// prepared (its stack's depth never reached them), counted up to `limit`
/// words; `None` for a thread not prepared here.
#[must_use]
pub fn stack_free_words(i: usize, limit: usize) -> Option<usize> {
    // SAFETY: as in `stack_intact`.
    let at = unsafe { addr_of_mut!(BOTTOMS[i]).read() };
    if at == 0 {
        return None;
    }
    // SAFETY: words of a live stack's memory, from its bottom up, at most
    // `limit` (the caller's stack length).
    Some(
        (0..limit)
            .take_while(|k| unsafe { (at as *const u32).add(*k).read_volatile() } == STACK_GUARD)
            .count(),
    )
}

/// Whether thread `i`'s stack still has its guard word (a thread never
/// prepared here has none to lose).
#[must_use]
pub fn stack_intact(i: usize) -> bool {
    // SAFETY: a plain read of the slot's word, written by `prepare`; the
    // address it holds is the bottom of a stack handed over for good.
    let at = unsafe { addr_of_mut!(BOTTOMS[i]).read() };
    // SAFETY: as above: a word of a live stack's memory.
    at == 0 || unsafe { (at as *const u32).read_volatile() } == STACK_GUARD
}

core::arch::global_asm!(
    r#"
    .section .text.rp_switch, "ax"
    .global rp_switch
    .type   rp_switch, %function
    .arm
    @ rp_switch(from_sp: *mut u32, to_sp: *const u32)
rp_switch:
    push    {{r4-r11, lr}}
    str     sp, [r0]
    ldr     sp, [r1]
    pop     {{r4-r11, pc}}              @ interworks: returns to ARM or Thumb

    @ A new thread's first "return": r4 = entry, r5 = argument. Interrupts on
    @ (FIQ stays masked), then the entry function, which never returns.
    .global rp_thread_start
    .type   rp_thread_start, %function
rp_thread_start:
    msr     cpsr_c, #0x13              @ IRQs on; FIQ open (run limit)
    mov     r0, r5
    blx     r4
1:  b       1b
    "#
);

unsafe extern "C" {
    fn rp_switch(from_sp: *mut u32, to_sp: *const u32);
    fn rp_thread_start();
}

/// Prepares thread `i` to start running `entry(arg)` on `stack` the first
/// time something switches to it. The stack is handed over for good.
///
/// # Panics
/// If `i` is out of range or the stack is smaller than 256 bytes.
pub fn prepare(i: usize, stack: &'static mut [u32], entry: extern "C" fn(usize) -> !, arg: usize) {
    assert!(i < MAX_THREADS, "no such thread slot");
    assert!(stack.len() >= 64, "stack too small");
    // Full descending stack, 8-byte aligned top (AAPCS): the first switch
    // pops the saved words and leaves sp at the top, aligned.
    let base = stack.as_ptr() as usize;
    // SAFETY: as for `SPS` below: this slot's thread isn't running.
    unsafe {
        addr_of_mut!(BOTTOMS[i]).write(base as u32);
        addr_of_mut!(LENS[i]).write(stack.len() as u32);
    }
    let top = (((base + stack.len() * 4) & !7) - base) / 4 - SAVED_WORDS;
    // The whole stack below the first frame: the guard word, so how deep
    // the thread ever went can be read back (`stack_free_words`).
    stack[..top].fill(STACK_GUARD);
    let frame = &mut stack[top..top + SAVED_WORDS];
    frame.fill(0);
    frame[0] = entry as usize as u32; // r4
    frame[1] = arg as u32; // r5
    frame[8] = rp_thread_start as *const () as usize as u32; // lr -> pc
    let sp = frame.as_ptr() as usize as u32;
    // SAFETY: slot `i` belongs to a thread that isn't running (it's being
    // created), and the kernel prepares and switches with IRQs masked or from
    // the one running thread, so nothing else touches this slot now.
    unsafe { addr_of_mut!(SPS[i]).write(sp) };
}

/// The stack an earlier [`prepare`] handed over for thread `i`, handed
/// back (os-build.md O4b: the kernel's stacks for a game's threads serve
/// every game; the scheduler's next thread may have another number, so the
/// stack goes back to its owner rather than staying with the slot).
///
/// The thread's context is gone with it: call this only for a thread that
/// ended (it is never switched to again), never for the running thread.
/// `None` for a slot with no stack of its own (the boot thread's, or one
/// already reclaimed).
///
/// # Panics
/// If `i` is out of range.
#[must_use]
pub fn reclaim(i: usize) -> Option<&'static mut [u32]> {
    assert!(i < MAX_THREADS, "no such thread slot");
    // SAFETY: the slot's words, written by `prepare`; the caller's contract
    // (the thread ended and isn't running) means nothing reads them now.
    let (base, len) = unsafe {
        (
            addr_of_mut!(BOTTOMS[i]).replace(0),
            addr_of_mut!(LENS[i]).replace(0),
        )
    };
    if base == 0 || len == 0 {
        return None;
    }
    // SAFETY: `prepare` took this stack as `&'static mut` for good and only
    // this slot kept its address, now cleared: the slice is unique again.
    Some(unsafe { core::slice::from_raw_parts_mut(base as usize as *mut u32, len as usize) })
}

/// Saves the running thread's context in slot `from` and resumes thread `to`
/// (which was saved by an earlier `switch`, or set up by [`prepare`]).
/// Returns when something switches back to `from`.
///
/// # Panics
/// If either index is out of range or they're equal, or either thread's
/// stack has lost its guard word (it overflowed: stop here, before a
/// neighbour's saved context is used).
pub fn switch(from: usize, to: usize) {
    assert_switch(from, to);
    let masked = crate::rt::Masked::now();
    switch_checked(from, to);
    // Back in `from`'s context: restore its interrupt state.
    masked.done();
}

/// The two are threads, not the same, and neither stack ran over.
#[inline(always)]
fn assert_switch(from: usize, to: usize) {
    assert!(
        from < MAX_THREADS && to < MAX_THREADS && from != to,
        "bad switch"
    );
    for (slot, way) in [(from, "from"), (to, "to")] {
        if !stack_intact(slot) {
            // which thread: its slot and its stack's size (R779 M2, R642:
            // two overflows whose message alone didn't say)
            // SAFETY: a plain read of the slot's length, written by
            // `prepare`.
            let words = unsafe { addr_of_mut!(LENS[slot]).read() };
            panic!("kernel stack overflowed (switching {way} slot {slot}, {words} words)");
        }
    }
}

/// [`switch`] for a caller that has masked IRQs already, and keeps them so
/// after it: the CPU's state neither asked nor written again.
///
/// # Panics
/// As [`switch`].
pub fn switch_masked(_: &crate::rt::Masked, from: usize, to: usize) {
    assert_switch(from, to);
    switch_checked(from, to);
}

/// The switch itself: the two checked, IRQs masked.
#[inline(always)]
fn switch_checked(from: usize, to: usize) {
    // Media-unit access follows its owner (lazy iWMMXt switching).
    crate::iwmmxt::on_switch(to);
    // A guarded call is its thread's (R847): `from`'s kept, `to`'s back.
    crate::rt::guard_switch(from, to);
    // SAFETY: the two slots are distinct and IRQs are masked, so these are
    // the only references; `rp_switch` pushes this call's callee-saved
    // registers and return address on this thread's stack, keeps sp in
    // `from`'s slot and resumes `to`'s stack, which holds either a previous
    // `switch` call's words (so it returns there) or a `prepare`d start.
    // Every thread runs in SVC mode with its own stack.
    unsafe {
        rp_switch(addr_of_mut!(SPS[from]), addr_of_mut!(SPS[to]));
    }
}
