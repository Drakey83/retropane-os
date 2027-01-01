//! User mode and system calls (ADR-0010 rules 5-6).
//!
//! A system call is `SWI` with the call number in `r7` and arguments in
//! `r0`-`r3`, so the kernel never reads the instruction from user memory.
//! Entry saves the whole user context as a [`Frame`] on the running thread's
//! kernel stack (the SVC stack, which is per thread: ADR-0010 rule 4) and
//! calls the kernel's handler with it; the handler may block and switch
//! threads, since every thread's frame stays on its own stack. Exit restores
//! the frame and returns to user mode.

/// The user context saved on a system call.
#[repr(C)]
pub struct Frame {
    /// `r0`-`r12`: `r0`-`r3` are arguments (and `r0` the result), `r7` the
    /// call number.
    pub r: [u32; 13],
    /// User stack pointer.
    pub sp: u32,
    /// User link register.
    pub lr: u32,
    /// Where the user resumes (the instruction after the `SWI`).
    pub pc: u32,
    /// The user's CPSR (mode bits `0x10` for user mode).
    pub cpsr: u32,
}

impl Frame {
    /// The call number.
    #[must_use]
    pub fn number(&self) -> u32 {
        self.r[7]
    }

    /// Argument `i` (0-3).
    #[must_use]
    pub fn arg(&self, i: usize) -> u32 {
        self.r[i]
    }

    /// Sets the value returned to the caller.
    pub fn set_result(&mut self, v: u32) {
        self.r[0] = v;
    }

    /// Whether the call came from user mode.
    #[must_use]
    pub fn from_user(&self) -> bool {
        self.cpsr & 0x1F == 0x10
    }
}

core::arch::global_asm!(
    r#"
    .section .text.rp_user, "ax"
    .arm
    .global rp_swi_entry
    .type   rp_swi_entry, %function
    @ SWI: SVC mode, lr = the user's next instruction, spsr = its CPSR.
rp_swi_entry:
    sub     sp, sp, #68                 @ a Frame: 17 words
    stmia   sp, {{r0-r12}}
    add     r8, sp, #52
    stmia   r8, {{sp, lr}}^             @ user sp and lr
    nop                                 @ no banked access right after ^
    mrs     r9, spsr
    str     lr, [sp, #60]               @ pc
    str     r9, [sp, #64]               @ cpsr
    mov     r0, sp
    msr     cpsr_c, #0x13               @ IRQs on while the kernel works
    bl      rp_syscall
    @ Back to user mode from the Frame at sp (system calls, user faults).
    @ A switch an interrupt asked for meanwhile is paid here, asked with
    @ IRQs off and still off at the return: until 2026-12-29 it was asked
    @ first and IRQs let in again before this, and an alarm in that gap woke
    @ nobody until the program's next call. One that makes none (it asked
    @ only the time) left every other thread asleep for good.
rp_user_return:
    msr     cpsr_c, #0x93               @ IRQs off while restoring
    ldr     r0, =rp_resched_pending
    ldrb    r0, [r0]
    cmp     r0, #0
    beq     1f
    bl      rp_pay_preempt
1:
    ldr     r9, [sp, #64]
    msr     spsr_cxsf, r9
    ldr     lr, [sp, #60]
    add     r8, sp, #52
    ldmia   r8, {{sp, lr}}^
    nop
    ldmia   sp, {{r0-r12}}
    add     sp, sp, #68
    movs    pc, lr
    .ltorg

    @ The undefined-instruction vector once programs run (lazy iWMMXt's
    @ entry comes here after its own question): from user mode, outside a
    @ guarded call, it is that program's fault and not the system's, so it
    @ goes the way of its aborts, r0 = kind and the six words on the stack,
    @ the last the instruction itself. Anything else: rt's entry.
    .global rp_undef_user
    .type   rp_undef_user, %function
rp_undef_user:
    stmfd   sp!, {{r0-r3, r12, lr}}
    mrs     r1, spsr
    and     r3, r1, #0x1F
    cmp     r3, #0x10
    ldreq   r2, =rp_guard
    ldreq   r2, [r2]
    cmpeq   r2, #0
    ldmfdne sp!, {{r0-r3, r12, lr}}
    bne     rp_undef_entry
    tst     r1, #0x20
    subeq   lr, lr, #4
    subne   lr, lr, #2                  @ (Thumb)
    str     lr, [sp, #20]
    mov     r0, #1
    b       rp_uabt_entry
    .ltorg

    @ A prefetch or data abort taken in user mode, or an undefined
    @ instruction (from rt's entries): abort or undefined mode, r0 = kind
    @ (1 undefined, 3 prefetch, 4 data), and on that mode's stack the
    @ user's r0-r3, r12 and the faulting pc. Build the same Frame a system
    @ call does, on the thread's kernel stack, and handle the fault there in
    @ the thread's own context, where it may block (ADR-0010 rule 5).
    .global rp_uabt_entry
    .type   rp_uabt_entry, %function
rp_uabt_entry:
    mrs     r1, spsr                    @ the user's CPSR
    mov     r2, sp                      @ the six saved words
    add     sp, sp, #24                 @ copied below, before anything can
                                        @ reuse the abort stack (IRQs stay off)
    msr     cpsr_c, #0x93               @ SVC: the thread's kernel stack
    sub     sp, sp, #68
    add     r3, sp, #16
    stmia   r3, {{r4-r11}}              @ r4-r11 are still the user's
    ldmia   r2, {{r4-r9}}               @ user r0-r3, r12, pc
    stmia   sp, {{r4-r7}}
    str     r8, [sp, #48]
    str     r9, [sp, #60]
    str     r1, [sp, #64]
    add     r8, sp, #52
    stmia   r8, {{sp, lr}}^             @ user sp and lr
    nop
    mov     r1, r0
    mov     r0, sp
    mrc     p15, 0, r2, c5, c0, 0       @ what it was and where, read before
    mrc     p15, 0, r3, c6, c0, 0       @ IRQs: another thread's own abort
                                        @ would write over both
    msr     cpsr_c, #0x13               @ IRQs on while the kernel works
    bl      rp_user_fault
    b       rp_user_return              @ resume at the (fixed) instruction

    @ rp_call_user(pc, user_sp, args: *const [u32; 4], link: *mut u32) -> u32:
    @ runs user code as a nested activation on this thread's kernel stack
    @ (a migrating call, ADR-0016). The continuation (r4-r11, lr, the link
    @ word's address, CPSR, the previous continuation: 12 words, so the
    @ stack stays 8-byte aligned) is pushed here and *link points at it;
    @ rp_resume_call returns from this function with a result.
    .global rp_call_user
    .type   rp_call_user, %function
rp_call_user:
    push    {{r4-r11, lr}}
    mrs     r4, cpsr
    ldr     r5, [r3]                    @ the enclosing call's continuation
    push    {{r3, r4, r5}}
    str     sp, [r3]                    @ this one is now the innermost
    msr     cpsr_c, #0x9F               @ SYS mode (user registers), IRQs off
    mov     sp, r1
    mov     lr, #0
    msr     cpsr_c, #0x93               @ back to SVC
    bic     lr, r0, #1
    tst     r0, #1                      @ a Thumb entry: bit 0 set
    mov     r0, #0x10                   @ user mode, IRQs and FIQ on
    orrne   r0, r0, #0x20
    msr     spsr_cxsf, r0
    ldmia   r2, {{r0-r3}}               @ the call's arguments, nothing else
    mov     r4, #0
    mov     r5, #0
    mov     r6, #0
    mov     r7, #0
    mov     r8, #0
    mov     r9, #0
    mov     r10, #0
    mov     r11, #0
    mov     r12, #0
    movs    pc, lr

    @ rp_resume_call(continuation, result) -> !: drops everything on the
    @ kernel stack below the continuation (the callee's frames) and returns
    @ `result` from the rp_call_user that pushed it.
    .global rp_resume_call
    .type   rp_resume_call, %function
rp_resume_call:
    msr     cpsr_c, #0x93               @ IRQs off while the stack moves
    mov     sp, r0
    pop     {{r3, r4, r5}}
    str     r5, [r3]                    @ the enclosing call is innermost again
    msr     cpsr_c, r4                  @ the caller's mode and IRQ state
    mov     r0, r1
    pop     {{r4-r11, pc}}

    @ rp_enter_user(pc, user_sp, r0, r1): first entry to user mode, never
    @ returns.
    .global rp_enter_user
    .type   rp_enter_user, %function
rp_enter_user:
    msr     cpsr_c, #0x9F               @ SYS mode (user registers), IRQs off
    mov     sp, r1
    mov     lr, #0
    msr     cpsr_c, #0x93               @ back to SVC
    mov     lr, r0
    mov     r0, #0x10                   @ user mode, IRQs and FIQ on
    msr     spsr_cxsf, r0
    mov     r0, r2
    mov     r1, r3
    mov     r2, #0
    mov     r3, #0
    mov     r4, #0
    mov     r5, #0
    mov     r6, #0
    mov     r7, #0
    mov     r8, #0
    mov     r9, #0
    mov     r10, #0
    mov     r11, #0
    mov     r12, #0
    movs    pc, lr
    "#
);

static mut HANDLER: Option<fn(&mut Frame)> = None;

unsafe extern "C" {
    fn rp_swi_entry();
}

/// Copies user memory at `addr` into `to`, every byte read with the user's
/// own rights (`LDRT`, `LDRBT`: the MMU does the check, nothing here can
/// miss it).
/// A byte user code can't read aborts: check the range first.
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn copy_in(addr: u32, to: &mut [u8]) {
    // a word at a time where the address is a word's (`LDRT`, the same
    // check: a call area's samples and frames, os-slim F5), the rest by byte
    let words = if addr.is_multiple_of(4) {
        to.len() / 4
    } else {
        0
    };
    let (whole, rest) = to.split_at_mut(4 * words);
    // both a word's: 32 bytes in 19 instructions, where a word took 11 (the
    // compiler, not knowing `to` for a word's, stored it a byte at a time),
    // each line asked for 128 bytes ahead as `rp_hal_mem`'s copy does (R1253:
    // without, a film's looks fell on the loads' waits)
    let lines = if whole.as_ptr().addr().is_multiple_of(4) {
        words / 8
    } else {
        0
    };
    if lines > 0 {
        // SAFETY: loads with user rights read nothing user code can't (`pld`
        // is a hint: it never faults and gives nothing back); the stores are
        // the first `lines` times 32 bytes of `whole`, on a word's address.
        unsafe {
            core::arch::asm!(
                "pld [{from}, #32]",
                "pld [{from}, #64]",
                "pld [{from}, #96]",
                "2:",
                "pld [{from}, #128]",
                "ldrt {v}, [{from}], #4",
                "ldrt {w}, [{from}], #4",
                "ldrt {x}, [{from}], #4",
                "ldrt {y}, [{from}], #4",
                "str {v}, [{to}], #4",
                "str {w}, [{to}], #4",
                "str {x}, [{to}], #4",
                "str {y}, [{to}], #4",
                "ldrt {v}, [{from}], #4",
                "ldrt {w}, [{from}], #4",
                "ldrt {x}, [{from}], #4",
                "ldrt {y}, [{from}], #4",
                "subs {n}, {n}, #1",
                "str {v}, [{to}], #4",
                "str {w}, [{to}], #4",
                "str {x}, [{to}], #4",
                "str {y}, [{to}], #4",
                "bne 2b",
                from = inout(reg) addr => _,
                to = inout(reg) whole.as_mut_ptr() => _,
                n = inout(reg) lines => _,
                v = out(reg) _,
                w = out(reg) _,
                x = out(reg) _,
                y = out(reg) _,
                options(nostack),
            );
        }
    }
    for (i, w) in whole.chunks_exact_mut(4).enumerate().skip(8 * lines) {
        let at = addr.wrapping_add(4 * i as u32);
        let v: u32;
        // SAFETY: as below, a word.
        unsafe {
            core::arch::asm!("ldrt {v}, [{a}], #0", v = out(reg) v, a = inout(reg) at => _, options(nostack, readonly));
        }
        w.copy_from_slice(&v.to_ne_bytes());
    }
    let addr = addr.wrapping_add(4 * words as u32);
    for (i, b) in rest.iter_mut().enumerate() {
        let at = addr.wrapping_add(i as u32);
        let v: u32;
        // SAFETY: a load with user rights reads nothing user code can't,
        // and writes a register.
        unsafe {
            core::arch::asm!("ldrbt {v}, [{a}], #0", v = out(reg) v, a = inout(reg) at => _, options(nostack, readonly));
        }
        *b = v as u8;
    }
}

/// [`copy_in`] the other way (`STRT`, `STRBT`).
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn copy_out(from: &[u8], addr: u32) {
    let words = if addr.is_multiple_of(4) {
        from.len() / 4
    } else {
        0
    };
    let (whole, rest) = from.split_at(4 * words);
    let lines = if whole.as_ptr().addr().is_multiple_of(4) {
        words / 8
    } else {
        0
    };
    if lines > 0 {
        // SAFETY: stores with user rights write only what user code itself
        // may; the loads are the first `lines` times 32 bytes of `whole`,
        // on a word's address (`pld` is a hint and never faults).
        unsafe {
            core::arch::asm!(
                "pld [{from}, #32]",
                "pld [{from}, #64]",
                "pld [{from}, #96]",
                "2:",
                "pld [{from}, #128]",
                "ldr {v}, [{from}], #4",
                "ldr {w}, [{from}], #4",
                "ldr {x}, [{from}], #4",
                "ldr {y}, [{from}], #4",
                "strt {v}, [{to}], #4",
                "strt {w}, [{to}], #4",
                "strt {x}, [{to}], #4",
                "strt {y}, [{to}], #4",
                "ldr {v}, [{from}], #4",
                "ldr {w}, [{from}], #4",
                "ldr {x}, [{from}], #4",
                "ldr {y}, [{from}], #4",
                "subs {n}, {n}, #1",
                "strt {v}, [{to}], #4",
                "strt {w}, [{to}], #4",
                "strt {x}, [{to}], #4",
                "strt {y}, [{to}], #4",
                "bne 2b",
                from = inout(reg) whole.as_ptr() => _,
                to = inout(reg) addr => _,
                n = inout(reg) lines => _,
                v = out(reg) _,
                w = out(reg) _,
                x = out(reg) _,
                y = out(reg) _,
                options(nostack),
            );
        }
    }
    for (i, w) in whole.chunks_exact(4).enumerate().skip(8 * lines) {
        let at = addr.wrapping_add(4 * i as u32);
        let v = u32::from_ne_bytes([w[0], w[1], w[2], w[3]]);
        // SAFETY: as below, a word.
        unsafe {
            core::arch::asm!("strt {v}, [{a}], #0", v = in(reg) v, a = inout(reg) at => _, options(nostack));
        }
    }
    let addr = addr.wrapping_add(4 * words as u32);
    for (i, b) in rest.iter().enumerate() {
        let at = addr.wrapping_add(i as u32);
        // SAFETY: a store with user rights writes only what user code
        // itself may write: never the kernel's memory.
        unsafe {
            core::arch::asm!("strbt {v}, [{a}], #0", v = in(reg) u32::from(*b), a = inout(reg) at => _, options(nostack));
        }
    }
}

/// What answers user code's requests while a call into it waits
/// ([`Answerer::during`]): the request's number and words.
pub type Answer<'a> = dyn FnMut(u32, [u32; 3]) -> u32 + 'a;

/// The one call under way's [`Answer`], reachable from the system-call
/// handler that runs on the same stack, under it.
pub struct Answerer {
    /// The answer, and the stack pointer it was lent at.
    held: core::cell::Cell<Option<(*mut Answer<'static>, usize)>>,
}

// SAFETY: the cell is used by one thread at a time: `ask` follows the
// pointer only on the stack of the thread inside `during` (the check on the
// stack pointer), and the other uses are that thread's own.
unsafe impl Sync for Answerer {}

impl Default for Answerer {
    fn default() -> Self {
        Self::new()
    }
}

impl Answerer {
    /// Nothing under way.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            held: core::cell::Cell::new(None),
        }
    }

    /// `f` with `answer` answering [`Self::ask`]. `f` always comes back
    /// here (a call that faults ends inside it: [`super::rt::guarded`]).
    #[inline(never)]
    pub fn during<R>(&self, answer: &mut Answer<'_>, f: impl FnOnce() -> R) -> R {
        let here = 0u32;
        // SAFETY: only the lifetime changes: the pointer is dropped below,
        // before `answer`'s own borrow ends.
        let p = unsafe {
            core::mem::transmute::<*mut Answer<'_>, *mut Answer<'static>>(core::ptr::from_mut(
                answer,
            ))
        };
        let before = self
            .held
            .replace(Some((p, core::ptr::from_ref(&here).addr())));
        let r = f();
        self.held.set(before);
        r
    }

    /// The answer to a request; `None` when nothing answers (no call, or
    /// asked from another stack). It doesn't nest.
    #[inline(never)]
    pub fn ask(&self, op: u32, words: [u32; 3]) -> Option<u32> {
        let here = 0u32;
        let (p, from) = self.held.take()?;
        let deep = from.wrapping_sub(core::ptr::from_ref(&here).addr());
        let r = (deep < 64 * 1024).then(|| {
            // SAFETY: `during` waits on this very stack, above us, so its
            // `&mut` is alive and, the cell emptied, followed by us alone.
            unsafe { (*p)(op, words) }
        });
        self.held.set(Some((p, from)));
        r
    }
}

/// Sets the kernel's system-call handler and routes the SWI vector to the
/// system-call entry (until then it reports a fault, and images that never
/// call this don't link the entry at all). Call after `rt::init_mmu`.
pub fn set_syscall_handler(f: fn(&mut Frame)) {
    // SAFETY: set during setup, before any thread can make a system call.
    unsafe { core::ptr::addr_of_mut!(HANDLER).write(Some(f)) }
    set_vector(2, rp_swi_entry as *const () as usize as u32);
}

/// Points exception vector `slot` (0 reset.. 7 FIQ) at `entry`. The vector
/// page holds 8 `ldr pc, [pc, #24]` slots, then their 8 target words, so
/// optional entries (system calls, lazy iWMMXt) are linked only into images
/// that install them.
pub(crate) fn set_vector(slot: u32, entry: u32) {
    let phys = crate::mmu::VECTORS_PHYS + 4 * (8 + slot);
    let high = 0xFFFF_0000 + 4 * (8 + slot);
    // SAFETY: VECTORS_PHYS is the reserved vector page (identity-mapped
    // RAM, see boot/link.x), written only by init_mmu and during setup; the
    // word is read only by that exception's vector, which doesn't run
    // concurrently on one core during setup.
    unsafe { (phys as *mut u32).write_volatile(entry) };
    // VIVT: the same word is also cached under the high-vector address.
    // Write it back through this alias and drop both aliases' lines.
    crate::cpu::clean_invalidate_range(phys, 4);
    crate::cpu::clean_invalidate_range(high, 4);
}

#[unsafe(no_mangle)]
extern "C" fn rp_syscall(frame: *mut Frame) {
    // SAFETY: `frame` points at the Frame the SWI entry just built on this
    // thread's kernel stack; nothing else refers to it until we return.
    let frame = unsafe { &mut *frame };
    // SAFETY: written once during setup.
    match unsafe { core::ptr::addr_of!(HANDLER).read() } {
        Some(f) => f(frame),
        None => crate::rt::report_fault(crate::rt::Fault::Swi, frame.pc.wrapping_sub(4)),
    }
}

/// Handles a fault from user mode: the user context, which fault, and the
/// faulting address, and the Fault Status Register as it was at the abort
/// (never read again: by then it may be another thread's). It may fix the
/// cause and return (the instruction runs again), or end the thread and
/// never return.
pub type FaultHandler = fn(&mut Frame, crate::rt::Fault, u32, u32);

static mut FAULT_HANDLER: Option<FaultHandler> = None;

unsafe extern "C" {
    fn rp_uabt_entry();
    fn rp_undef_user();
}

/// Sets the kernel's handler for faults taken in user mode and routes such
/// aborts to it (in the faulting thread's context, on its kernel stack).
/// Until then, and for faults in kernel mode, aborts are reported as usual.
pub fn set_user_fault_handler(f: FaultHandler) {
    // SAFETY: set during setup, before any user thread runs.
    unsafe { core::ptr::addr_of_mut!(FAULT_HANDLER).write(Some(f)) }
    crate::rt::set_user_abort_entry(rp_uabt_entry as *const () as usize as u32);
    // (before `iwmmxt::enable_lazy`, whose own entry leads here)
    set_vector(1, rp_undef_user as *const () as usize as u32);
}

#[unsafe(no_mangle)]
extern "C" fn rp_user_fault(frame: *mut Frame, kind: u32, fsr: u32, far: u32) {
    // SAFETY: `frame` points at the Frame the user-abort entry just built on
    // this thread's kernel stack; nothing else refers to it until we return.
    let frame = unsafe { &mut *frame };
    let (fault, addr) = match kind {
        1 => (crate::rt::Fault::Undefined, frame.pc),
        3 => (crate::rt::Fault::PrefetchAbort, frame.pc),
        _ => (crate::rt::Fault::DataAbort, far),
    };
    // SAFETY: written once during setup.
    match unsafe { core::ptr::addr_of!(FAULT_HANDLER).read() } {
        Some(f) => f(frame, fault, addr, fsr),
        None => crate::rt::report_fault(fault, addr),
    }
}

/// Reads a word as user code (user side): for tests of the user-fault path
/// (an address the user may not access faults like any user access).
#[must_use]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn user_read(addr: u32) -> u32 {
    let v: u32;
    // SAFETY: a plain load. In user mode the MMU checks it; a bad address
    // raises an abort the kernel's user-fault handler deals with.
    unsafe {
        core::arch::asm!(
            "ldr {v}, [{a}]",
            v = out(reg) v,
            a = in(reg) addr,
            options(nostack, readonly)
        );
    }
    v
}

/// Writes `value` to `addr` (user side: in user mode the MMU checks it, and
/// a refused write raises an abort the kernel's user-fault handler gets).
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn user_write(addr: u32, value: u32) {
    // SAFETY: a plain store, checked by the MMU in user mode as above.
    unsafe {
        core::arch::asm!(
            "str {v}, [{a}]",
            v = in(reg) value,
            a = in(reg) addr,
            options(nostack)
        );
    }
}

/// Writes media register `wR0` (user side; with lazy switching, a thread's
/// first media instruction traps once and then runs).
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn wmmx_write(v: u64) {
    // SAFETY: TMCRR wR0 (MCRR to coprocessor 0) only changes wR0.
    unsafe {
        core::arch::asm!(
            "mcrr p0, #0, {lo}, {hi}, c0",
            lo = in(reg) v as u32,
            hi = in(reg) (v >> 32) as u32,
            options(nomem, nostack),
        )
    };
}

/// Reads media register `wR0` (user side).
#[must_use]
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn wmmx_read() -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: TMRRC from wR0 (MRRC from coprocessor 0) only reads it.
    unsafe {
        core::arch::asm!(
            "mrrc p0, #0, {lo}, {hi}, c0",
            lo = out(reg) lo,
            hi = out(reg) hi,
            options(nomem, nostack),
        )
    };
    u64::from(hi) << 32 | u64::from(lo)
}

unsafe extern "C" {
    fn rp_enter_user(pc: u32, sp: u32, r0: u32, r1: u32) -> !;
}

/// A switch owed is made before a thread first goes to user mode, and IRQs
/// stay off from here to there, as at `rp_user_return`.
fn nothing_owed() {
    crate::rt::irq_disable();
    crate::rt::preempt_if_pending();
}

/// Leaves the kernel for good: continues in user mode at address `pc` with
/// stack pointer `sp` and `r0 = arg`, as the running process sees them (its
/// own slot). The MMU confines what runs there to that process's pages.
pub fn enter_user_at(pc: u32, sp: u32, arg: u32) -> ! {
    nothing_owed();
    // SAFETY: user mode can only reach what the page tables let it; the SVC
    // stack pointer stays at this thread's kernel stack for later SWIs.
    unsafe { rp_enter_user(pc, sp & !7, arg, 0) }
}

/// [`enter_user_at`] with a second argument in `r1`.
pub fn enter_user_with(pc: u32, sp: u32, r0: u32, r1: u32) -> ! {
    nothing_owed();
    // SAFETY: as `enter_user_at`.
    unsafe { rp_enter_user(pc, sp & !7, r0, r1) }
}

/// Leaves the kernel for good: continues in user mode at `entry(arg)` on
/// the user stack `stack` (memory the user may access). The calling kernel
/// thread's stack becomes its kernel stack for system calls.
pub fn enter_user(entry: extern "C" fn(usize) -> !, stack: &'static mut [u32], arg: usize) -> ! {
    let top = (stack.as_mut_ptr() as usize + stack.len() * 4) & !7;
    nothing_owed();
    // SAFETY: the user stack is handed over for good; entry is code the user
    // may execute (the caller maps it so); the SVC stack pointer stays at
    // this thread's kernel stack for later SWIs.
    unsafe { rp_enter_user(entry as usize as u32, top as u32, arg as u32, 0) }
}

unsafe extern "C" {
    fn rp_call_user(pc: u32, sp: u32, args: *const [u32; 4], link: *mut u32) -> u32;
    fn rp_resume_call(continuation: u32, result: u32) -> !;
}

/// Per thread: its innermost migrating call's continuation on its kernel
/// stack (0: not in a call). One word per thread: a caller's registers wait
/// on its own kernel stack, not in a kernel table (which at 128 threads and
/// 4 nested calls would be 34 KiB).
static mut CALLS: [u32; crate::thread::MAX_THREADS] = [0; crate::thread::MAX_THREADS];

/// Runs user code at `pc` on the user stack `sp` with `r0`-`r3 = args`
/// and every other register zero, as a nested activation of thread
/// `thread` (a migrating call: the caller's state stays on this kernel
/// stack). Returns the value the kernel passes to [`resume_call`] for this
/// thread, from a system call or fault the callee makes.
///
/// The caller switches address space (PID, domains) before and after; the
/// kernel bounds nesting (each level holds ~250 bytes of kernel stack).
///
/// # Panics
/// If `thread` is out of range.
pub fn call_user(thread: usize, pc: u32, sp: u32, args: [u32; 4]) -> u32 {
    assert!(thread < crate::thread::MAX_THREADS, "no such thread slot");
    // SAFETY: the word belongs to the running thread (`thread`), which is
    // the only code touching it; rp_call_user keeps the continuation it
    // points at on this stack, below this frame, until rp_resume_call pops
    // it. User mode reaches only what the page tables allow.
    unsafe {
        rp_call_user(
            pc,
            sp & !7,
            &raw const args,
            (&raw mut CALLS).cast::<u32>().add(thread),
        )
    }
}

/// Ends thread `thread`'s innermost migrating call: its [`call_user`]
/// returns `result`, and everything the callee left on the kernel stack is
/// dropped. Returns (doing nothing) only when the thread is in no call.
/// Call it from the thread's own system-call or fault handler.
///
/// # Panics
/// If `thread` is out of range.
pub fn resume_call(thread: usize, result: u32) {
    assert!(thread < crate::thread::MAX_THREADS, "no such thread slot");
    // SAFETY: as in `call_user`: the running thread's own word.
    let c = unsafe { (&raw const CALLS).cast::<u32>().add(thread).read() };
    if c != 0 {
        // SAFETY: `c` is a continuation rp_call_user pushed on this thread's
        // kernel stack, above the handler running now (which is part of the
        // callee's activation and is discarded).
        unsafe { rp_resume_call(c, result) }
    }
}

/// Forgets thread `thread`'s migrating call: its [`call_user`] was left
/// another way (an undefined instruction caught by `rt::guarded` round it),
/// so its continuation is gone with the stack it was on. For calls that
/// don't nest (an app's, O5 P2).
///
/// # Panics
/// If `thread` is out of range.
pub fn forget_call(thread: usize) {
    assert!(thread < crate::thread::MAX_THREADS, "no such thread slot");
    // SAFETY: as in `call_user`: the running thread's own word.
    unsafe { (&raw mut CALLS).cast::<u32>().add(thread).write(0) }
}

/// Makes system call `number` with arguments `a0`-`a2` (user side).
#[cfg_attr(target_arch = "arm", instruction_set(arm::a32))]
pub fn syscall(number: u32, a0: u32, a1: u32, a2: u32) -> u32 {
    let r: u32;
    // SAFETY: SWI enters the kernel, which may only change r0 (the result)
    // and returns to the next instruction with every other register intact.
    unsafe {
        core::arch::asm!(
            "swi #0",
            inlateout("r0") a0 => r,
            in("r1") a1,
            in("r2") a2,
            in("r7") number,
            options(nostack),
        );
    }
    r
}

#[cfg(target_arch = "arm")]
core::arch::global_asm!(
    r#"
    .section .text.rp_probe, "ax", %progbits
    .arm
    .balign 4
    @ r0 the address, r1 the word: stored, through this stack, and back.
    .global rp_probe_store
rp_probe_store:
    push    {{r0, r1}}
    pop     {{r2, r3}}
    str     r3, [r2]
    mov     r7, #2
    swi     #0
    @ The word at r1 read, stored at r0, and back.
    .global rp_probe_load
rp_probe_load:
    ldr     r1, [r1]
    str     r1, [r0]
    mov     r7, #2
    swi     #0
    .global rp_probe_undefined
rp_probe_undefined:
    .inst   0xe7f000f0
    @ System call r1 tried, its answer stored at r0, and back.
    .global rp_probe_syscall
rp_probe_syscall:
    mov     r4, r0
    mov     r7, r1
    mov     r0, #0
    swi     #0
    str     r0, [r4]
    mov     r7, #2
    swi     #0
    "#
);

unsafe extern "C" {
    fn rp_probe_store();
    fn rp_probe_undefined();
    fn rp_probe_syscall();
    fn rp_probe_load();
}

/// User-mode code for the app wall's self-test (O5 P2), as entries for
/// [`call_user`]: a store of `r1` at `r0`, an undefined instruction, system
/// call `r1` with its answer stored at `r0`, and the word at `r1` read and
/// stored at `r0`; all but the second come back by `SYS_RETURN`.
#[must_use]
pub fn probes() -> [u32; 4] {
    [
        rp_probe_store as *const () as usize as u32,
        rp_probe_undefined as *const () as usize as u32,
        rp_probe_syscall as *const () as usize as u32,
        rp_probe_load as *const () as usize as u32,
    ]
}
