//! `LoadLibrary`, `GetProcAddress` and thread storage.
//!
//! Rule 0. Old games ask for a library or a function to learn what the
//! device has, and take another path when it isn't there. So a miss here is
//! an honest null, where a function the program was linked with gets a
//! guard. Which libraries there are is the personality's to know
//! ([`crate::libraries!`]); nothing is loaded, since ours are linked in.

use core::ffi::c_int;

use rp_hal_user::PROGRAM_VA;

use crate::calls::set_last_error;
use crate::strings::{Char, len};
use crate::threads::{PLACES, Shared, place};

unsafe extern "Rust" {
    /// [`crate::libraries!`]'s functions, defined by the program.
    safe fn rp_ce_library(name: &[u8]) -> u32;
    safe fn rp_ce_function(library: u32, number: u16, name: &[u8]) -> u32;
}

const NOT_A_PARAMETER: u32 = 87;
const NO_LIBRARY: u32 = 126;
const NO_FUNCTION: u32 = 127;

/// The longest name asked about: Windows CE's longest path.
const LONGEST: usize = 260;

/// `f` with the string at `s` as plain bytes; `None` for a null one, one too
/// long, or one with a letter no name of ours has.
///
/// # Safety
/// `s` is null or a string of the program's.
unsafe fn plain<T: Char, R>(s: *const T, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    if s.is_null() {
        return None;
    }
    // SAFETY: the caller's string.
    let n = unsafe { len(s) };
    let mut name = [0; LONGEST];
    for (i, to) in name.get_mut(..n)?.iter_mut().enumerate() {
        // SAFETY: inside the string.
        let c = unsafe { s.add(i).read() }.code();
        *to = u8::try_from(c).ok().filter(u8::is_ascii)?;
    }
    Some(f(&name[..n]))
}

/// The library named, by its file name alone: Windows CE knows one by that.
#[optimize(size)]
unsafe fn library(name: *const u16) -> u32 {
    // SAFETY: the program's string, or null.
    let found = unsafe {
        plain(name, |path| {
            let file = path.rsplit(|c| matches!(c, b'\\' | b'/')).next();
            rp_ce_library(file.unwrap_or(path))
        })
    }
    .unwrap_or(0);
    if found == 0 {
        set_last_error(NO_LIBRARY);
    }
    found
}

#[optimize(size)]
pub unsafe extern "C" fn load_library(name: *const u16) -> u32 {
    // SAFETY: as `library`.
    unsafe { library(name) }
}

#[optimize(size)]
pub unsafe extern "C" fn load_library_ex(name: *const u16, _file: u32, _flags: u32) -> u32 {
    // SAFETY: as `library`.
    unsafe { library(name) }
}

/// Ours stay: nothing to give back.
#[optimize(size)]
pub extern "C" fn free_library(library: u32) -> c_int {
    c_int::from(library != 0)
}

#[optimize(size)]
pub unsafe extern "C" fn module_handle(name: *const u16) -> u32 {
    if name.is_null() {
        return PROGRAM_VA;
    }
    // SAFETY: as `library`.
    unsafe { library(name) }
}

/// `GetProcAddress`: `name` a string, or a number below 65536.
#[optimize(size)]
unsafe fn function<T: Char>(library: u32, name: *const T) -> u32 {
    let at = match u16::try_from(name as usize) {
        Ok(number) => rp_ce_function(library, number, &[]),
        // SAFETY: the program's string.
        Err(_) => unsafe { plain(name, |n| rp_ce_function(library, 0, n)) }.unwrap_or(0),
    };
    if at == 0 {
        set_last_error(NO_FUNCTION);
    }
    at
}

#[optimize(size)]
pub unsafe extern "C" fn function_a(library: u32, name: *const u8) -> u32 {
    // SAFETY: as `function`.
    unsafe { function(library, name) }
}

#[optimize(size)]
pub unsafe extern "C" fn function_w(library: u32, name: *const u16) -> u32 {
    // SAFETY: as `function`.
    unsafe { function(library, name) }
}

/// The threads' own words (`TlsAlloc`): 64 each, as documented, and which are
/// given out.
struct Storage {
    words: [[u32; 64]; PLACES],
    used: u64,
}

static STORAGE: Shared<Storage> = Shared::new(Storage {
    words: [[0; 64]; PLACES],
    used: 0,
});

/// A new thread's words, all 0.
pub fn new_words(place: usize) {
    STORAGE.with(|s| s.words[place] = [0; 64]);
}

/// `TlsAlloc` (0) and `TlsFree` (1), one function in `coredll`.
#[optimize(size)]
pub extern "C" fn storage_call(op: u32, slot: u32) -> u32 {
    let done = STORAGE.with(|s| match op {
        0 => {
            let free = s.used.trailing_ones();
            if free == 64 {
                return None;
            }
            for own in &mut s.words {
                own[free as usize] = 0;
            }
            s.used |= 1 << free;
            Some(free)
        }
        1 if slot < 64 && s.used & 1 << slot != 0 => {
            s.used &= !(1 << slot);
            Some(1)
        }
        _ => None,
    });
    done.unwrap_or_else(|| {
        set_last_error(NOT_A_PARAMETER);
        if op == 0 { u32::MAX } else { 0 }
    })
}

/// `TlsGetValue`: a good one clears the last error, since 0 is a value too.
pub extern "C" fn storage_get(slot: u32) -> u32 {
    let me = place();
    let word = STORAGE.with(|s| s.words[me].get(slot as usize).copied());
    set_last_error(if word.is_some() { 0 } else { NOT_A_PARAMETER });
    word.unwrap_or(0)
}

pub extern "C" fn storage_set(slot: u32, value: u32) -> c_int {
    let me = place();
    let kept = STORAGE.with(|s| s.words[me].get_mut(slot as usize).map(|w| *w = value));
    if kept.is_none() {
        set_last_error(NOT_A_PARAMETER);
    }
    c_int::from(kept.is_some())
}
