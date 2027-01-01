//! What a C++ program has of its library in `coredll`: `std::exception`, and
//! what an object is, by the tables its compiler wrote (`dynamic_cast`).
//!
//! The shapes are the compiler's own, as the programs' files have them.
//!
//! Rule 0. Nothing here is worked out before it is asked for, and an answer
//! is a walk of one class's own short list.

use core::ffi::{c_char, c_int, c_void};

use crate::calls::At;
use crate::edge::arm;
use crate::ways::Program;

/// `std::exception`: its table, what it says, whether that is its own.
#[repr(C)]
pub struct Exception {
    table: *const At,
    what: *const c_char,
    own: u32,
}

/// Its functions: its end (and its memory's, if asked), what it says.
pub static EXCEPTION: [At; 2] = [At(arm!(exception_ended)), At(arm!(exception_what))];
/// `type_info`'s: only ever compared and pointed at.
pub static TYPE: [At; 1] = [At(arm!(exception_ended))];

/// # Safety
/// `e` is the program's room for one.
#[optimize(size)]
unsafe fn made(e: *mut Exception, what: *const c_char) -> *mut Exception {
    let table = (&raw const EXCEPTION).cast();
    // SAFETY: the caller's. (What is said outlives it: a program gives a
    // text of its own.)
    unsafe {
        e.write(Exception {
            table,
            what,
            own: 0,
        });
    }
    e
}

pub unsafe extern "C" fn exception_new(e: *mut Exception) -> *mut Exception {
    // SAFETY: the program's room.
    unsafe { made(e, core::ptr::null()) }
}

pub unsafe extern "C" fn exception_says(e: *mut Exception, s: *const c_char) -> *mut Exception {
    // SAFETY: the program's room.
    unsafe { made(e, s) }
}

pub unsafe extern "C" fn exception_copy(
    e: *mut Exception,
    from: *const Exception,
) -> *mut Exception {
    // SAFETY: the program's own, both.
    unsafe { made(e, (*from).what) }
}

pub unsafe extern "C" fn exception_ended(e: *mut Exception, how: u32) -> *mut Exception {
    const ITS_MEMORY: u32 = 1;
    if how & ITS_MEMORY != 0 {
        crate::calls::free(e.cast::<c_void>());
    }
    e
}

/// The end alone, called with the object only.
pub extern "C" fn exception_over(_: *mut Exception) {}

pub unsafe extern "C" fn exception_what(e: *const Exception) -> *const c_char {
    // SAFETY: the program's own.
    let s = unsafe { (*e).what };
    if s.is_null() {
        c"Unknown exception".as_ptr()
    } else {
        s
    }
}

/// Whether two types are one: the same, or of the same name.
#[optimize(size)]
fn same(a: u32, b: u32) -> bool {
    const NAME: u32 = 8;
    let byte = |at: u32| {
        let mut b = [0];
        Program.read(at, &mut b);
        b[0]
    };
    a == b
        || (0..4096)
            .map(|k| (byte(a + NAME + k), byte(b + NAME + k)))
            .find(|&(x, y)| x != y || x == 0)
            .is_some_and(|(x, y)| x == y)
}

pub extern "C" fn type_same(a: u32, b: u32) -> c_int {
    same(a, b).into()
}

pub extern "C" fn type_other(a: u32, b: u32) -> c_int {
    (!same(a, b)).into()
}

pub extern "C" fn type_name(t: u32) -> u32 {
    t + 8
}

/// What an object is, before its table: its type, and the list of the
/// classes it is made of, with where the whole object starts.
#[optimize(size)]
fn whole(object: u32) -> (u32, u32, u32) {
    let w = |at: u32| Program.word(at);
    let about = w(w(object).wrapping_sub(4));
    let (off, moved) = (w(about + 4), w(about + 8));
    let mut at = object.wrapping_sub(off);
    if moved != 0 {
        at = at.wrapping_sub(w(object.wrapping_sub(moved)));
    }
    (w(about + 12), w(about + 16), at)
}

/// `__RTtypeid`: an object's type.
pub extern "C" fn type_of(object: u32) -> u32 {
    if object == 0 { 0 } else { whole(object).0 }
}

/// `__RTDynamicCast`: an object, where its table is in it, from, to: the
/// part of it that is a `to`; 0: none.
#[optimize(size)]
pub extern "C" fn cast(object: u32, delta: u32, _from: u32, to: u32) -> u32 {
    const NOT_PUBLIC: u32 = 1;
    if object == 0 {
        return 0;
    }
    let w = |at: u32| Program.word(at);
    let (_, about, at) = whole(object.wrapping_add(delta));
    let (n, all) = (w(about + 8).min(256), w(about + 12));
    for k in 0..n {
        let b = w(all + 4 * k);
        if w(b + 20) & NOT_PUBLIC != 0 || !same(w(b), to) {
            continue;
        }
        let (by, back, inside) = (w(b + 8), w(b + 12), w(b + 16));
        let mut part = at.wrapping_add(by);
        if back.cast_signed() >= 0 {
            let table = w(at.wrapping_add(back));
            part = part
                .wrapping_add(back)
                .wrapping_add(w(table.wrapping_add(inside)));
        }
        return part;
    }
    0
}
