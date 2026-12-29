//! The program's faults, which the kernel hands back to it once (ADR-0043
//! rule 6), and the careful reads that need them.
//!
//! Rule 0. Windows CE asks the kernel whether an address is good, then the
//! program uses it. Ours just touches it: a good one costs a load and no
//! system call, and only a bad one faults, back to here.

use core::ffi::{c_int, c_void};

use rp_hal_user::{fault_register, fault_resume, fault_set, faults_to};

use crate::threads::number;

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
    let first = rp_ce_probe_read as *const () as usize as u32;
    let bad = rp_ce_probe_bad as *const () as usize as u32;
    if (first..bad).contains(&pc) && fault_set(15, bad) {
        fault_resume()
    }
    if let Some(id) = asked_id(addr)
        && read_as(pc, addr, id)
    {
        fault_resume()
    }
    rp_ce_faulted(pc, r0, r1, addr)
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
