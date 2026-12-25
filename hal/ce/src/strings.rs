//! `coredll`'s string and memory functions, both widths from one body
//! each: a plain character is a byte, a wide one 16 bits (Windows'
//! `WCHAR`). Letters are matched by case in ASCII only, which is what the
//! C locale, the one a program starts in, says.
//!
//! Rule 0. The usual library writes each of these twice, by hand, once a
//! width. One generic body is checked once and the compiler makes the two.
//! They run on the PC as they are, so they are checked there.

use core::cell::Cell;
use core::ffi::{c_int, c_void};

/// A character of either width.
pub trait Char: Copy + Eq + Ord {
    /// The end mark.
    const END: Self;
    /// Its number.
    fn code(self) -> u32;
    /// The character of a number (what doesn't fit is cut, as C cuts it).
    fn of(code: u32) -> Self;
}

impl Char for u8 {
    const END: Self = 0;
    fn code(self) -> u32 {
        u32::from(self)
    }
    fn of(code: u32) -> Self {
        code as u8
    }
}

impl Char for u16 {
    const END: Self = 0;
    fn code(self) -> u32 {
        u32::from(self)
    }
    fn of(code: u32) -> Self {
        code as u16
    }
}

/// `tolower` and `towlower`.
#[must_use]
pub extern "C" fn lower(c: c_int) -> c_int {
    if (0x41..=0x5A).contains(&c) {
        c + 32
    } else {
        c
    }
}

/// `toupper` and `towupper`.
#[must_use]
pub extern "C" fn upper(c: c_int) -> c_int {
    if (0x61..=0x7A).contains(&c) {
        c - 32
    } else {
        c
    }
}

fn low<T: Char>(c: T) -> T {
    T::of(lower(c.code() as c_int) as u32)
}

/// `strlen`, `wcslen`.
///
/// # Safety
/// `s` is a string: readable to its end mark (so for every function here).
pub unsafe extern "C" fn len<T: Char>(s: *const T) -> usize {
    let mut n = 0;
    // SAFETY: the caller's string, read no further than its end mark.
    while unsafe { *s.add(n) } != T::END {
        n += 1;
    }
    n
}

/// `strcpy`, `wcscpy`.
///
/// # Safety
/// As [`len`], with room at `to` for it.
pub unsafe extern "C" fn cpy<T: Char>(to: *mut T, from: *const T) -> *mut T {
    // SAFETY: the caller's; a move, so an overlap copies what was there.
    unsafe { core::ptr::copy(from, to, len(from) + 1) };
    to
}

/// `strcat`, `wcscat`.
///
/// # Safety
/// As [`cpy`], past the string at `to`.
pub unsafe extern "C" fn cat<T: Char>(to: *mut T, from: *const T) -> *mut T {
    // SAFETY: the caller's.
    unsafe { cpy(to.add(len(to)), from) };
    to
}

/// `strncpy`, `wcsncpy`: exactly `n` characters written, end marks past
/// the string, and none if it is `n` long or longer.
///
/// # Safety
/// As [`len`], with room for `n` at `to`.
pub unsafe extern "C" fn ncpy<T: Char>(to: *mut T, from: *const T, n: usize) -> *mut T {
    let mut over = false;
    for i in 0..n {
        // SAFETY: the caller's; `from` no further than its end mark.
        unsafe {
            let c = if over { T::END } else { *from.add(i) };
            over |= c == T::END;
            *to.add(i) = c;
        }
    }
    to
}

/// `strncat`, `wcsncat`: at most `n` characters, then an end mark.
///
/// # Safety
/// As [`cat`].
pub unsafe extern "C" fn ncat<T: Char>(to: *mut T, from: *const T, n: usize) -> *mut T {
    // SAFETY: the caller's; `from` no further than its end mark.
    unsafe {
        let at = to.add(len(to));
        let mut i = 0;
        while i < n && *from.add(i) != T::END {
            *at.add(i) = *from.add(i);
            i += 1;
        }
        *at.add(i) = T::END;
    }
    to
}

unsafe fn compare<T: Char>(a: *const T, b: *const T, n: usize, f: impl Fn(T) -> T) -> c_int {
    for i in 0..n {
        // SAFETY: the caller's strings, no further than either's end mark.
        let (x, y) = unsafe { (f(*a.add(i)), f(*b.add(i))) };
        if x != y {
            return x.code() as c_int - y.code() as c_int;
        }
        if x == T::END {
            break;
        }
    }
    0
}

/// `strcmp`, `wcscmp`.
///
/// # Safety
/// As [`len`], both.
pub unsafe extern "C" fn cmp<T: Char>(a: *const T, b: *const T) -> c_int {
    // SAFETY: the caller's.
    unsafe { compare(a, b, usize::MAX, |c| c) }
}

/// `strncmp`, `wcsncmp`.
///
/// # Safety
/// As [`cmp`].
pub unsafe extern "C" fn ncmp<T: Char>(a: *const T, b: *const T, n: usize) -> c_int {
    // SAFETY: the caller's.
    unsafe { compare(a, b, n, |c| c) }
}

/// `_stricmp`, `_wcsicmp`: the case left out, as lower case.
///
/// # Safety
/// As [`cmp`].
pub unsafe extern "C" fn icmp<T: Char>(a: *const T, b: *const T) -> c_int {
    // SAFETY: the caller's.
    unsafe { compare(a, b, usize::MAX, low) }
}

/// `_strnicmp`, `_wcsnicmp`.
///
/// # Safety
/// As [`cmp`].
pub unsafe extern "C" fn nicmp<T: Char>(a: *const T, b: *const T, n: usize) -> c_int {
    // SAFETY: the caller's.
    unsafe { compare(a, b, n, low) }
}

/// `strchr`, `wcschr`: the first `c`, its end mark included; null if none.
///
/// # Safety
/// As [`len`].
pub unsafe extern "C" fn chr<T: Char>(s: *const T, c: c_int) -> *const T {
    let c = T::of(c as u32);
    let mut p = s;
    loop {
        // SAFETY: the caller's string, no further than its end mark.
        let x = unsafe { *p };
        if x == c {
            return p;
        }
        if x == T::END {
            return core::ptr::null();
        }
        p = p.wrapping_add(1);
    }
}

/// `strrchr`, `wcsrchr`: the last.
///
/// # Safety
/// As [`len`].
pub unsafe extern "C" fn rchr<T: Char>(s: *const T, c: c_int) -> *const T {
    let c = T::of(c as u32);
    // SAFETY: the caller's string and its end mark.
    unsafe {
        (0..=len(s))
            .rev()
            .map(|i| s.add(i))
            .find(|&p| *p == c)
            .unwrap_or(core::ptr::null())
    }
}

/// `strstr`, `wcsstr`: where `what` is first in `s`; null if nowhere.
///
/// # Safety
/// As [`cmp`].
pub unsafe extern "C" fn find<T: Char>(s: *const T, what: *const T) -> *const T {
    // SAFETY: the caller's strings: at most what is left of `s` compared.
    unsafe {
        let (n, m) = (len(s), len(what));
        (0..=n.saturating_sub(m))
            .filter(|_| m <= n)
            .map(|i| s.add(i))
            .find(|&p| ncmp(p, what, m) == 0)
            .unwrap_or(core::ptr::null())
    }
}

unsafe fn each<T: Char>(s: *mut T, f: extern "C" fn(c_int) -> c_int) -> *mut T {
    // SAFETY: the caller's string, written up to its end mark.
    unsafe {
        for i in 0..len(s) {
            *s.add(i) = T::of(f((*s.add(i)).code() as c_int) as u32);
        }
    }
    s
}

/// `_strupr`, `_wcsupr`.
///
/// # Safety
/// As [`len`], writable.
pub unsafe extern "C" fn upr<T: Char>(s: *mut T) -> *mut T {
    // SAFETY: the caller's.
    unsafe { each(s, upper) }
}

/// `_strlwr`, `_wcslwr`.
///
/// # Safety
/// As [`upr`].
pub unsafe extern "C" fn lwr<T: Char>(s: *mut T) -> *mut T {
    // SAFETY: the caller's.
    unsafe { each(s, lower) }
}

/// `atoi`, `atol`, `_wtol`: blanks, a sign, digits up to what isn't one.
/// Past the range C leaves it undefined: it wraps here.
///
/// # Safety
/// As [`len`].
pub unsafe extern "C" fn number<T: Char>(s: *const T) -> c_int {
    // SAFETY: the caller's string, no further than its end mark, which is
    // neither blank, sign nor digit.
    let at = |i: usize| unsafe { *s.add(i) }.code();
    let mut i = 0;
    while matches!(at(i), 0x20 | 0x09..=0x0D) {
        i += 1;
    }
    let minus = at(i) == 0x2D;
    if minus || at(i) == 0x2B {
        i += 1;
    }
    let mut n: c_int = 0;
    while let d @ 0x30..=0x39 = at(i) {
        n = n.wrapping_mul(10).wrapping_add((d - 0x30) as c_int);
        i += 1;
    }
    if minus { n.wrapping_neg() } else { n }
}

/// Where `strtok` is in its string.
pub struct Token<T>(Cell<*mut T>);

impl<T: Char> Token<T> {
    /// In none.
    #[must_use]
    pub const fn new() -> Self {
        Self(Cell::new(core::ptr::null_mut()))
    }

    /// `strtok`: the next piece of the string between any of `marks`,
    /// starting `s` over unless it is null; null when there is none left.
    ///
    /// # Safety
    /// As [`cmp`], `s` writable, and still there while its pieces are
    /// asked for.
    pub unsafe fn next(&self, s: *mut T, marks: *const T) -> *mut T {
        let mut p = if s.is_null() { self.0.get() } else { s };
        if p.is_null() {
            return p;
        }
        // SAFETY: the caller's strings, no further than their end marks.
        unsafe {
            let mark = |c: T| c != T::END && !chr(marks, c.code() as c_int).is_null();
            while mark(*p) {
                p = p.add(1);
            }
            if *p == T::END {
                self.0.set(core::ptr::null_mut());
                return core::ptr::null_mut();
            }
            let piece = p;
            while *p != T::END && !mark(*p) {
                p = p.add(1);
            }
            if *p == T::END {
                self.0.set(core::ptr::null_mut());
            } else {
                *p = T::END;
                self.0.set(p.add(1));
            }
            piece
        }
    }
}

impl<T: Char> Default for Token<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// `memcpy` and `memmove`: a move, so a program that overlaps them by
/// mistake still copies what was there.
///
/// # Safety
/// `n` bytes at each.
pub unsafe extern "C" fn mem_move(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    // SAFETY: the caller's.
    unsafe { core::ptr::copy(from, to, n) };
    to
}

/// `memset`.
///
/// # Safety
/// `n` bytes at `to`.
pub unsafe extern "C" fn mem_set(to: *mut u8, v: c_int, n: usize) -> *mut u8 {
    // SAFETY: the caller's.
    unsafe { core::ptr::write_bytes(to, v as u8, n) };
    to
}

/// `memcmp`.
///
/// # Safety
/// `n` bytes at each, or up to the first that differ.
pub unsafe extern "C" fn mem_cmp(a: *const u8, b: *const u8, n: usize) -> c_int {
    for i in 0..n {
        // SAFETY: the caller's.
        let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
        if x != y {
            return c_int::from(x) - c_int::from(y);
        }
    }
    0
}

/// `memchr`.
///
/// # Safety
/// `n` bytes at `s`, or up to the one looked for.
pub unsafe extern "C" fn mem_chr(s: *const u8, c: c_int, n: usize) -> *const c_void {
    // SAFETY: the caller's.
    (0..n)
        .map(|i| s.wrapping_add(i))
        .find(|&p| unsafe { *p } == c as u8)
        .map_or(core::ptr::null(), <*const u8>::cast)
}

// (byte strings with their end marks in sight: `c""` is another type)
#[cfg(test)]
#[allow(clippy::manual_c_str_literals)]
mod tests {
    use super::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    #[test]
    fn both_widths_compare_alike() {
        for (a, b, same, same_any_case) in [
            ("doom.wad\0", "doom.wad\0", true, true),
            ("Doom.WAD\0", "doom.wad\0", false, true),
            ("doom\0", "doom2\0", false, false),
            ("\0", "\0", true, true),
        ] {
            let (wa, wb) = (wide(a), wide(b));
            // SAFETY: strings with their end marks.
            unsafe {
                assert_eq!(cmp(a.as_ptr(), b.as_ptr()) == 0, same);
                assert_eq!(cmp(wa.as_ptr(), wb.as_ptr()) == 0, same);
                assert_eq!(icmp(a.as_ptr(), b.as_ptr()) == 0, same_any_case);
                assert_eq!(icmp(wa.as_ptr(), wb.as_ptr()) == 0, same_any_case);
                assert_eq!(cmp(b.as_ptr(), a.as_ptr()), -cmp(a.as_ptr(), b.as_ptr()));
            }
        }
        // SAFETY: as above.
        unsafe {
            assert_eq!(
                ncmp(c"doom".as_ptr().cast::<u8>(), b"doom2\0".as_ptr(), 4),
                0
            );
            assert!(nicmp(b"DOOM\0".as_ptr(), b"doom2\0".as_ptr(), 5) < 0);
            // past the sign bit a byte is still a large one
            assert!(cmp(b"\xFF\0".as_ptr(), b"a\0".as_ptr()) > 0);
        }
    }

    #[test]
    fn copies_end_where_they_should() {
        let mut to = [9u8; 8];
        // SAFETY: strings with their end marks, room for each copy.
        unsafe {
            ncpy(to.as_mut_ptr(), b"abc\0".as_ptr(), 6);
            assert_eq!(to, *b"abc\0\0\0\x09\x09");
            ncpy(to.as_mut_ptr(), b"wxyz\0".as_ptr(), 2);
            assert_eq!(to, *b"wxc\0\0\0\x09\x09", "no end mark when it is cut");
            ncat(to.as_mut_ptr(), b"12345\0".as_ptr(), 2);
            assert_eq!(to, *b"wxc12\0\x09\x09");
            cat(to.as_mut_ptr(), b"!\0".as_ptr());
            assert_eq!(to, *b"wxc12!\0\x09");
            assert_eq!(len(to.as_ptr()), 6);
            upr(to.as_mut_ptr());
            assert_eq!(&to[..7], b"WXC12!\0");
            lwr(to.as_mut_ptr());
            assert_eq!(&to[..7], b"wxc12!\0");
        }
    }

    #[test]
    fn finds_what_is_there() {
        let s = b"id1/pak0.pak\0";
        let p = s.as_ptr();
        // SAFETY: strings with their end marks.
        unsafe {
            assert_eq!(chr(p, c_int::from(b'p')), p.add(4));
            assert_eq!(rchr(p, c_int::from(b'p')), p.add(9));
            assert_eq!(chr(p, 0), p.add(12), "the end mark is found");
            assert_eq!(rchr(p, 0), p.add(12));
            assert!(chr(p, c_int::from(b'z')).is_null());
            assert_eq!(find(p, b"pak\0".as_ptr()), p.add(4));
            assert_eq!(find(p, b".pak\0".as_ptr()), p.add(8));
            assert_eq!(find(p, b"\0".as_ptr()), p);
            assert!(find(p, b"pak0.pak0\0".as_ptr()).is_null());
            assert!(find(b"a\0".as_ptr(), b"abc\0".as_ptr()).is_null());
            assert_eq!(mem_chr(p, c_int::from(b'/'), 13), p.add(3).cast());
            assert!(mem_chr(p, c_int::from(b'/'), 3).is_null());
        }
    }

    #[test]
    fn numbers_as_c_reads_them() {
        for (s, n) in [
            ("42\0", 42),
            (" \t-17x\0", -17),
            ("+5\0", 5),
            ("\0", 0),
            ("- 3\0", 0),
            ("-2147483648\0", c_int::MIN),
        ] {
            // SAFETY: strings with their end marks.
            unsafe {
                assert_eq!(number(s.as_ptr()), n, "{s:?}");
                assert_eq!(number(wide(s).as_ptr()), n, "{s:?}");
            }
        }
    }

    #[test]
    fn pieces_between_marks() {
        let mut s = *b",,map  e1m1,\0";
        let t = Token::new();
        // SAFETY: strings with their end marks, `s` there throughout.
        unsafe {
            let p = s.as_mut_ptr();
            let marks = b", \0".as_ptr();
            let a = t.next(p, marks);
            assert_eq!(cmp(a, b"map\0".as_ptr()), 0);
            let b = t.next(core::ptr::null_mut(), marks);
            assert_eq!(cmp(b, b"e1m1\0".as_ptr()), 0);
            assert!(t.next(core::ptr::null_mut(), marks).is_null());
            assert!(t.next(core::ptr::null_mut(), marks).is_null());
        }
    }
}
