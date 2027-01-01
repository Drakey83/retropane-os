//! The `printf` family, over [`crate::format`].
//!
//! Rule 0. Each is usually a function of its own over two or four copies of
//! one engine. Here all sixteen are one function and a number that says how
//! they differ: where to, which letters, a count or none, the arguments on
//! the stack or by their list.

use core::ffi::c_void;

use crate::files;
use crate::format::Printer;

/// How one differs ([`rp_ce_print`]).
const WIDE: u32 = 1;
const COUNTED: u32 = 2;
/// Its arguments by a list's address (`va_list`: Windows CE's is one).
const LISTED: u32 = 4;
const TO_FILE: u32 = 8;
const TO_LOG: u32 = 16;
/// `wsprintfW`: never more than 1,024 characters, its end included.
const SHORT: u32 = 32;

core::arch::global_asm!(
    r#"
    @ An argument list of any length, as words one after another: the first
    @ four from their registers to below the rest, their address in r0.
    .macro rp_ce_variadic name, how
    .section .text.rp_ce_\name, "ax"
    .arm
    .balign 4
    .global rp_ce_\name
    .type   rp_ce_\name, %function
rp_ce_\name:
    mov     r12, #\how
    b       rp_ce_print_all
    .endm

    .section .text.rp_ce_print_all, "ax"
    .arm
    .balign 4
    .type   rp_ce_print_all, %function
rp_ce_print_all:
    stmdb   sp!, {{r0-r3}}
    mov     r0, sp
    mov     r1, r12
    stmdb   sp!, {{r4, lr}}
    mov     r4, sp
    bic     sp, sp, #7          @ (the program's is aligned to 4)
    bl      rp_ce_print
    mov     sp, r4
    ldmia   sp!, {{r4, lr}}
    add     sp, sp, #16
    bx      lr

    rp_ce_variadic sprintf,     0
    rp_ce_variadic vsprintf,    4
    rp_ce_variadic snprintf,    2
    rp_ce_variadic vsnprintf,   6
    rp_ce_variadic swprintf,    1
    rp_ce_variadic vswprintf,   5
    rp_ce_variadic snwprintf,   3
    rp_ce_variadic vsnwprintf,  7
    rp_ce_variadic wsprintf,    33
    rp_ce_variadic wvsprintf,   37
    rp_ce_variadic fprintf,     8
    rp_ce_variadic vfprintf,    12
    rp_ce_variadic fwprintf,    9
    rp_ce_variadic vfwprintf,   13
    rp_ce_variadic printf,      16
    rp_ce_variadic vprintf,     20
    "#
);

unsafe extern "C" {
    pub fn rp_ce_sprintf();
    pub fn rp_ce_vsprintf();
    pub fn rp_ce_snprintf();
    pub fn rp_ce_vsnprintf();
    pub fn rp_ce_swprintf();
    pub fn rp_ce_vswprintf();
    pub fn rp_ce_snwprintf();
    pub fn rp_ce_vsnwprintf();
    pub fn rp_ce_wsprintf();
    pub fn rp_ce_wvsprintf();
    pub fn rp_ce_fprintf();
    pub fn rp_ce_vfprintf();
    pub fn rp_ce_fwprintf();
    pub fn rp_ce_vfwprintf();
    pub fn rp_ce_printf();
    pub fn rp_ce_vprintf();
}

/// `_gcvt`: a number to so many digits, as `%g` has it.
///
/// # Safety
/// `to` has room for it, as the program says.
#[optimize(size)]
pub unsafe extern "C" fn gcvt(v: f64, digits: i32, to: *mut u8) -> *mut u8 {
    let mut at = to;
    let mut put = |c: u32| {
        // SAFETY: the program's own memory (the crate's docs).
        unsafe { at.write(c as u8) };
        at = at.wrapping_add(1);
    };
    Printer::new(&mut || 0, &mut put, false).point(v, b'g', digits.clamp(1, 17) as usize);
    // SAFETY: as above.
    unsafe { at.write(0) };
    to
}

/// Every one of them: its arguments' words at `args`, and `how`.
#[unsafe(no_mangle)]
#[optimize(size)]
unsafe extern "C" fn rp_ce_print(args: *const u32, how: u32) -> i32 {
    let mut args = args;
    let mut next = || {
        // SAFETY: the program's arguments, as many as its format asks for
        // (the crate's docs).
        let v = unsafe { args.read_unaligned() };
        args = args.wrapping_add(1);
        v
    };
    let to = if how & TO_LOG == 0 { next() } else { 0 };
    let room = match how & (COUNTED | SHORT) {
        COUNTED => next(),
        SHORT => 1023,
        _ => u32::MAX,
    };
    let format = next();
    if how & LISTED != 0 {
        args = next() as usize as *const u32;
    }
    let mut next = || {
        // SAFETY: as above.
        let v = unsafe { args.read_unaligned() };
        args = args.wrapping_add(1);
        v
    };
    let wide = how & WIDE != 0;
    let mut run = |put: &mut dyn FnMut(u32)| {
        // SAFETY: the program's format, and its arguments as that says.
        unsafe { Printer::new(&mut next, put, wide).run(format as usize as *const c_void) }
    };
    if how & TO_FILE != 0 {
        files::print(to, &mut |put| run(&mut |c| put(c as u8)))
    } else if how & TO_LOG != 0 {
        let (mut line, mut n) = ([0u8; 128], 0);
        let all = run(&mut |c| {
            line[n] = c as u8;
            n += 1;
            if n == line.len() {
                rp_hal_user::log(&line);
                n = 0;
            }
        });
        rp_hal_user::log(&line[..n]);
        all
    } else {
        // SAFETY: the program's own memory, as much as it says.
        unsafe {
            into(
                &mut run,
                to as usize as *mut c_void,
                wide,
                room,
                how & SHORT != 0,
            )
        }
    }
}

/// What `run` puts, into memory at `to`, at most `room` characters. As
/// Microsoft documents: an end mark if there is room for one; less than 0 if
/// it didn't all fit (`cut`: then cut short, with its end mark, for which
/// there is room past `room`).
///
/// # Safety
/// `to` has that room.
#[optimize(size)]
unsafe fn into(
    run: &mut dyn FnMut(&mut dyn FnMut(u32)) -> i32,
    to: *mut c_void,
    wide: bool,
    room: u32,
    cut: bool,
) -> i32 {
    let set = |i: u32, c: u32| {
        // SAFETY: the caller's: inside the room.
        unsafe {
            if wide {
                to.cast::<u16>().add(i as usize).write_unaligned(c as u16);
            } else {
                to.cast::<u8>().add(i as usize).write(c as u8);
            }
        }
    };
    let mut n = 0u32;
    let all = run(&mut |c| {
        if n < room {
            set(n, c);
        }
        n = n.saturating_add(1);
    });
    if n < room || cut {
        set(n.min(room), 0);
    }
    match (n > room, cut) {
        (true, true) => room as i32,
        (true, false) => -1,
        _ => all,
    }
}
