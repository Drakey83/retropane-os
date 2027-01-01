//! The program's faults, which the kernel hands back to it once (ADR-0043
//! rule 6), and the careful reads that need them.
//!
//! Rule 0. Windows CE asks the kernel whether an address is good, then the
//! program uses it. Ours just touches it: a good one costs a load and no
//! system call, and only a bad one faults, back to here.

use core::ffi::{c_int, c_void};

use rp_hal_user::{
    FAULT_REFUSED, FAULT_UNDEFINED, fault_register, fault_resume, fault_set, faults_to, sleep,
};

use crate::files::{paged, touched};
use crate::returns::pops;
use crate::threads::number;
use crate::views::Touch;

core::arch::global_asm!(
    r#"
    .section .text.rp_ce_probe, "ax"
    .arm
    .balign 4
    @ rp_ce_probe_read(p), rp_ce_probe_write(p) -> 0, or 1 where p can't be:
    @ the touch faults and the program goes on at rp_ce_probe_bad, lr as it was.
    .global rp_ce_probe_read
    .type   rp_ce_probe_read, %function
rp_ce_probe_read:
    ldrb    r1, [r0]
    mov     r0, #0
    bx      lr
    .global rp_ce_probe_write
    .type   rp_ce_probe_write, %function
rp_ce_probe_write:
    ldrb    r1, [r0]
    strb    r1, [r0]
    mov     r0, #0
    bx      lr
    .global rp_ce_probe_bad
    .type   rp_ce_probe_bad, %function
rp_ce_probe_bad:
    mov     r0, #1
    bx      lr
    "#
);

unsafe extern "C" {
    fn rp_ce_probe_read(p: u32) -> u32;
    fn rp_ce_probe_write(p: u32) -> u32;
    fn rp_ce_probe_bad() -> u32;
    /// [`crate::faulted!`]'s function, defined by the program.
    safe fn rp_ce_faulted(pc: u32, r0: u32, r1: u32, addr: u32) -> !;
}

/// Asks the kernel for this process's faults; whether it agreed.
#[must_use]
pub fn serve() -> bool {
    faults_to(on_fault)
}

/// Where the kernel sends one: ARM, as it goes to one.
#[instruction_set(arm::a32)]
extern "C" fn on_fault(pc: u32, r0: u32, r1: u32, addr: u32) -> ! {
    fault(pc, r0, r1, addr)
}

/// One of the program's faults: a careful read's goes on, as does one for the
/// thread's number; any other is the personality's to know.
#[optimize(size)]
fn fault(pc: u32, r0: u32, r1: u32, addr: u32) -> ! {
    // (before the careful reads: a long file's part not in memory is good)
    if paged(addr) && fault_register(FAULT_UNDEFINED) == 0 && brought(addr) {
        fault_resume()
    }
    let first = rp_ce_probe_read as *const () as usize as u32;
    let bad = rp_ce_probe_bad as *const () as usize as u32;
    if (first..bad).contains(&pc) && fault_set(15, bad) {
        fault_resume()
    }
    if fault_register(FAULT_UNDEFINED) == 1 && old_return(pc) {
        fault_resume()
    }
    if let Some(id) = asked_id(addr)
        && read_as(pc, addr, id)
    {
        fault_resume()
    }
    if pc == addr && by_slot(pc).is_some_and(|at| fault_set(15, at)) {
        fault_resume()
    }
    rp_ce_faulted(pc, r0, r1, addr)
}

/// The program's code that `pc` is by its process slot's address, 32 MB a
/// slot: Microsoft's class library calls a window's function so, having
/// worked the address out itself (`GetProcessIndexFromID`).
///
/// Iterate: Windows CE maps a process twice for it, page tables and all;
/// here only a jump there faults, once a call, and goes on in the one copy.
fn by_slot(pc: u32) -> Option<u32> {
    const SLOT: u32 = 1 << 25;
    let own = pc % SLOT;
    let theirs = rp_hal_user::PROGRAM_VA as u32;
    ((SLOT..33 * SLOT).contains(&pc) && own.wrapping_sub(theirs) < crate::calls::pages())
        .then_some(own)
}

/// Whether the part of a long file at `addr` is there now, or will be.
#[inline(never)]
fn brought(addr: u32) -> bool {
    match touched(addr, fault_register(FAULT_REFUSED) == 1) {
        Touch::Again => true,
        Touch::Later => {
            let _ = sleep(crate::calls::HZ / 5_000);
            true
        }
        Touch::No => false,
    }
}

/// `movs pc, rm` or `ldm rn, {.., pc}^` in a program, at `pc`: how assembly from the 26-bit ARMs
/// returns, which the architecture leaves open in user mode. The X51v's
/// processor is expected to go there (Windows Mobile runs these games on
/// it); one that refuses it, as the emulator's does, is helped here.
#[optimize(size)]
fn old_return(pc: u32) -> bool {
    if !pc.is_multiple_of(4) {
        return false;
    }
    // SAFETY: the instruction that just ran, in the program's own code.
    let code = unsafe { (pc as usize as *const u32).read() };
    if let Some((rn, from, by)) = pops(code) {
        let base = fault_register(rn);
        let mut at = base.wrapping_add(from);
        // (the base first, so that one loaded over it stays)
        let mut all = by == 0 || fault_set(rn, base.wrapping_add(by));
        for r in (0..16).filter(|r| code >> r & 1 != 0) {
            // SAFETY: the words the program loads itself here; one that
            // can't be read faults as it would have there.
            let v = unsafe { (at as usize as *const u32).read() };
            all &= fault_set(r, if r == 15 { v & !3 } else { v });
            at = at.wrapping_add(4);
        }
        return all;
    }
    returns_by(code).is_some_and(|r| fault_set(15, fault_register(r) & !3))
}

/// The register `code` returns by, if it is `movs pc, rm`.
fn returns_by(code: u32) -> Option<u32> {
    let rm = code & 15;
    (code & 0x0FFF_FFF0 == 0x01B0_F000 && code >> 28 != 15 && rm != 15).then_some(rm)
}

/// `GetCurrentThreadId` and `GetCurrentProcessId`: the SDK's headers build
/// them into the program as a load from a reserved address.
#[optimize(size)]
fn asked_id(addr: u32) -> Option<u32> {
    const THREAD: u32 = 0xFFFF_C808;
    const PROCESS: u32 = 0xFFFF_C80C;
    match addr {
        THREAD => Some(number()),
        PROCESS => Some(0x4000_FE02),
        _ => None,
    }
}

/// Makes the load at `pc` from `addr` answer `value`, if it is the plain one
/// the headers make (`ldr rd, [rn, #n]`, ARM).
#[optimize(size)]
fn read_as(pc: u32, addr: u32, value: u32) -> bool {
    if !pc.is_multiple_of(4) {
        return false;
    }
    // SAFETY: the instruction that just ran, in the program's own code.
    let code = unsafe { (pc as usize as *const u32).read() };
    let (base, to) = (code >> 16 & 15, code >> 12 & 15);
    let from = fault_register(base);
    let n = code & 0xFFF;
    let at = if code & 1 << 23 != 0 {
        from.wrapping_add(n)
    } else {
        from.wrapping_sub(n)
    };
    code & 0x0F70_0000 == 0x0510_0000
        && to != 15
        && at == addr
        && fault_set(to, value)
        && fault_set(15, pc + 4)
}

/// Whether a touch by `probe` faults anywhere in `p..p + n`: one a page.
#[optimize(size)]
fn any_bad(p: u32, n: u32, probe: unsafe extern "C" fn(u32) -> u32) -> c_int {
    if n == 0 {
        return 0;
    }
    let Some(last) = p.checked_add(n - 1) else {
        return 1;
    };
    let mut at = p;
    loop {
        // SAFETY: one byte read, or written back as it was, in the
        // program's own memory; anywhere else it faults and comes back 1.
        if unsafe { probe(at) } != 0 {
            return 1;
        }
        if at | 0xFFF >= last {
            return 0;
        }
        at = (at | 0xFFF) + 1;
    }
}

pub extern "C" fn is_bad_read(p: *const c_void, n: u32) -> c_int {
    any_bad(p as usize as u32, n, rp_ce_probe_read)
}

pub extern "C" fn is_bad_write(p: *const c_void, n: u32) -> c_int {
    any_bad(p as usize as u32, n, rp_ce_probe_write)
}

pub extern "C" fn is_bad_code(p: *const c_void) -> c_int {
    any_bad(p as usize as u32, 1, rp_ce_probe_read)
}
