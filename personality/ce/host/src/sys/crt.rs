//! The rest of the C library, and the small system calls beside it.

use alloc::vec::Vec;

use rp_ce_api::Dll;
use rp_hal_ce::format::Printer;
use rp_hal_ce::{math, numbers};

use super::desk::desk;
use super::scan::{Text, scan};
use super::{Cx, Sys, library};

const INVALID: u32 = 87;
const SMALL: u32 = 122;

/// A `double` as the answer.
const fn real(v: f64) -> u64 {
    v.to_bits()
}

/// A signed word as the answer.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn int(v: i32) -> u64 {
    u64::from(v.cast_unsigned())
}

/// The text at `at`, a character at a time.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn chars(cx: &Cx<'_>, mut at: u32, wide: bool) -> impl FnMut() -> Option<u16> {
    move || {
        let c = if wide {
            cx.half(at)
        } else {
            u16::from(cx.byte(at))
        };
        at += if wide { 2 } else { 1 };
        // (its end is stayed at)
        if c == 0 {
            at -= if wide { 2 } else { 1 };
            None
        } else {
            Some(c)
        }
    }
}

/// `sscanf` and `swscanf`: text, format, places.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn scan_text(cx: &Cx<'_>, wide: bool) -> u64 {
    let mut next = chars(cx, cx.n(0), wide);
    int(scan(cx, &mut Text::new(&mut next), cx.n(1), wide, cx.at(2)))
}

/// `fgetws`: where to, its room, a file: a line of it, its letters made wide
/// (a file here is bytes; a wide one starts with its mark).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn wide_line(cx: &Cx<'_>) -> u64 {
    let (to, room, file) = (cx.n(0), cx.i(1), cx.n(2));
    let mut n = 0;
    while n + 1 < room {
        let c = cx.m.system(Sys::Fgetc, [file, 0, 0, 0]);
        let Ok(c) = u8::try_from(c) else { break };
        if c == b'\r' {
            continue;
        }
        cx.m.write(to + 2 * n.cast_unsigned(), &[c, 0]);
        n += 1;
        if c == b'\n' {
            break;
        }
    }
    if n == 0 {
        return 0;
    }
    cx.m.write(to + 2 * n.cast_unsigned(), &[0, 0]);
    to.into()
}

/// `fscanf` and `fwscanf` (`wide`: its format is): a file, format, places.
/// What was looked at and not taken goes back to the file.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn scan_file(cx: &Cx<'_>, wide: bool) -> u64 {
    let file = cx.n(0);
    let mut next = || {
        let c = cx.m.system(Sys::Fgetc, [file, 0, 0, 0]);
        u8::try_from(c).ok().map(u16::from)
    };
    let mut text = Text::new(&mut next);
    let filled = scan(cx, &mut text, cx.n(1), wide, cx.at(2));
    if text.put_back() {
        cx.m.system(Sys::Fseek, [file, u32::MAX, 1, 0]);
    }
    int(filled)
}

/// `strtol` and its like: text, where to say it stopped, base.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn whole(cx: &Cx<'_>, wide: bool, signed: bool) -> u64 {
    let from = cx.n(0);
    let mut next = chars(cx, from, wide);
    let mut t = Text::new(&mut next);
    let got = t.whole(cx.n(2), u32::MAX);
    let taken = if got.is_some() { t.taken } else { 0 };
    if cx.n(1) != 0 {
        cx.put(cx.n(1), &[from + taken * if wide { 2 } else { 1 }]);
    }
    let (minus, v, over) = got.unwrap_or_default();
    let most = 1 << 31;
    u64::from(match (signed, minus) {
        (true, false) if over || v >= most => most - 1,
        (true, true) if over || v > most => most,
        (false, _) if over => u32::MAX,
        (_, true) => v.wrapping_neg(),
        _ => v,
    })
}

/// `strtod`, `wcstod` and `atof` (`stop`: it says where it stopped).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn point(cx: &Cx<'_>, wide: bool, stop: bool) -> u64 {
    let from = cx.n(0);
    let mut next = chars(cx, from, wide);
    let mut t = Text::new(&mut next);
    let got = t.real(u32::MAX);
    if stop && cx.n(1) != 0 {
        let taken = if got.is_some() { t.taken } else { 0 };
        cx.put(cx.n(1), &[from + taken * if wide { 2 } else { 1 }]);
    }
    real(got.unwrap_or(0.0))
}

/// `_itoa` and its like: a number, where to, base.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn digits(cx: &Cx<'_>, wide: bool, signed: bool) -> u64 {
    let (to, base) = (cx.n(1), cx.n(2).clamp(2, 36));
    let minus = signed && base == 10 && cx.i(0) < 0;
    let mut v = if minus {
        cx.i(0).unsigned_abs()
    } else {
        cx.n(0)
    };
    let mut s = Vec::new();
    loop {
        s.push(char::from_digit(v % base, base).unwrap_or('0') as u16);
        v /= base;
        if v == 0 {
            break;
        }
    }
    if minus {
        s.push(0x2D);
    }
    s.reverse();
    put_text(cx, to, &s, wide);
    u64::from(to)
}

/// `_ecvt` and `_fcvt` (`all`: the digits asked for are those past the
/// point): a number's digits alone, where its point goes and its sign put
/// where the program says; the text is the one place's each time.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn places(cx: &Cx<'_>, all: bool) -> u64 {
    const ROOM: u32 = 400;
    let v = cx.d(0);
    let n = cx.i(2).clamp(0, 60) as usize;
    let mut s = Vec::new();
    let mut put = |c: u32| s.push(c as u8);
    let kind = if all { b'f' } else { b'e' };
    let after = if all { n } else { n.max(1) - 1 };
    Printer::new(&mut || 0, &mut put, false).point(v.abs(), kind, after);
    let (number, power) = match s.iter().position(|&c| c == b'e') {
        Some(k) => (&s[..k], &s[k + 1..]),
        None => (&s[..], &[][..]),
    };
    let point = number.iter().position(|&c| c == b'.');
    let mut digits: Vec<u8> = number.iter().copied().filter(|&c| c != b'.').collect();
    let mut at = point.unwrap_or(number.len()) as i32;
    if all {
        // (nought point something: the digits begin past its noughts)
        let zeros = digits.iter().take_while(|&&c| c == b'0').count();
        if zeros == digits.len() {
            digits.truncate(n);
            at = 0;
        } else {
            digits.drain(..zeros);
            at -= zeros as i32;
        }
    } else if v == 0.0 {
        at = 0;
    } else {
        let e = power
            .iter()
            .filter(|c| c.is_ascii_digit())
            .fold(0, |e, c| 10 * e + i32::from(c - b'0'));
        at += if power.first() == Some(&b'-') { -e } else { e };
    }
    if !all && n == 0 {
        digits.clear();
    }
    cx.put(cx.n(3), &[at.cast_unsigned()]);
    cx.put(cx.n(4), &[u32::from(v.is_sign_negative())]);
    let mut to = desk(cx, |d| d.digits);
    if to == 0 {
        to = cx.m.system(Sys::Malloc, [ROOM, 0, 0, 0]);
        desk(cx, |d| d.digits = to);
    }
    if to != 0 {
        digits.push(0);
        cx.m.write(to, &digits);
    }
    u64::from(to)
}

/// `GetCPInfo`: every one here has a byte a letter.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn code_page(cx: &Cx<'_>) -> u64 {
    cx.put(cx.n(1), &[1, u32::from(b'?'), 0, 0, 0]);
    1
}

/// `s` and its end at `to`, wide or a byte a character.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn put_text(cx: &Cx<'_>, to: u32, s: &[u16], wide: bool) {
    let step = if wide { 2 } else { 1 };
    for (k, c) in s.iter().chain(&[0]).enumerate() {
        cx.m.write(to + (step * k) as u32, &c.to_le_bytes()[..step]);
    }
}

/// `_strrev`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn reverse(cx: &Cx<'_>, wide: bool) -> u64 {
    let at = cx.n(0);
    if wide {
        let mut s = cx.wide(at);
        s.reverse();
        put_text(cx, at, &s, true);
    } else {
        let mut s = cx.text(at);
        s.reverse();
        cx.m.write(at, &s);
    }
    u64::from(at)
}

/// `_strdup`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn double(cx: &Cx<'_>, wide: bool) -> u64 {
    let from = cx.n(0);
    let len = if wide {
        2 * cx.wide(from).len() + 2
    } else {
        cx.text(from).len() + 1
    };
    let to = cx.alloc(len as u32);
    if to != 0 {
        copy(cx, from, to, len as u32);
    }
    u64::from(to)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn copy(cx: &Cx<'_>, from: u32, to: u32, len: u32) {
    cx.m.system(Sys::Move, [to, from, len, 0]);
}

/// What the bytes 0x80 to 0x9F are in Windows' Western letters (1252); the
/// five it leaves out stand for themselves.
const WESTERN: [u16; 32] = [
    0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
];

/// A Western byte's letter.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn letter(b: u8) -> u16 {
    match b {
        0x80..0xA0 => WESTERN[usize::from(b - 0x80)],
        _ => u16::from(b),
    }
}

/// A letter's Western byte.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn byte_of(c: u16) -> Option<u8> {
    match c {
        0..0x80 | 0xA0..0x100 => Some(c as u8),
        _ => WESTERN.iter().position(|&w| w == c).map(|k| 0x80 + k as u8),
    }
}

const UTF8: u32 = 65_001;

/// `MultiByteToWideChar`: letters' kind, flags, from, its length (-1: to
/// its end, which goes too), to, its room (0: how many it takes).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn to_wide(cx: &Cx<'_>) -> u64 {
    let (from, len, to, room) = (cx.n(2), cx.i(3), cx.n(4), cx.n(5) as usize);
    let mut s = if len < 0 {
        let mut s = cx.text(from);
        s.push(0);
        s
    } else {
        let mut s = alloc::vec![0; len as usize];
        cx.m.read(from, &mut s);
        s
    };
    let wide: Vec<u16> = if cx.n(0) == UTF8 {
        alloc::string::String::from_utf8_lossy(&core::mem::take(&mut s))
            .encode_utf16()
            .collect()
    } else {
        s.iter().map(|&b| letter(b)).collect()
    };
    lay(cx, to, room, &wide, |c| c.to_le_bytes().to_vec())
}

/// `WideCharToMultiByte`: letters' kind, flags, from, its length, to, its
/// room, what stands for a letter there is none of, whether one was met.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn from_wide(cx: &Cx<'_>) -> u64 {
    let (from, len, to, room) = (cx.n(2), cx.i(3), cx.n(4), cx.n(5) as usize);
    let s = if len < 0 {
        let mut s = cx.wide(from);
        s.push(0);
        s
    } else {
        (0..len as u32).map(|k| cx.half(from + 2 * k)).collect()
    };
    let bytes = if cx.n(0) == UTF8 {
        alloc::string::String::from_utf16_lossy(&s).into_bytes()
    } else {
        let other = if cx.n(6) == 0 { b'?' } else { cx.byte(cx.n(6)) };
        let mut any = 0;
        let b = s
            .iter()
            .map(|&c| {
                byte_of(c).unwrap_or_else(|| {
                    any = 1;
                    other
                })
            })
            .collect();
        cx.put(cx.n(7), &[any]);
        b
    };
    lay(cx, to, room, &bytes, |c| alloc::vec![c])
}

/// `s` into a place with room for that many, or how many it takes.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn lay<T: Copy>(cx: &Cx<'_>, to: u32, room: usize, s: &[T], b: impl Fn(T) -> Vec<u8>) -> u64 {
    if room > 0 {
        let n = s.len().min(room);
        let all: Vec<u8> = s[..n].iter().flat_map(|&c| b(c)).collect();
        cx.m.write(to, &all);
        if n < s.len() {
            cx.m.error(SMALL);
            return 0;
        }
    }
    s.len() as u64
}

/// `mbstowcs` and `wcstombs`: to (null: only how many), from, most.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn many(cx: &Cx<'_>, wide: bool) -> u64 {
    let (to, from, most) = (cx.n(0), cx.n(1), cx.n(2) as usize);
    let s: Vec<u16> = if wide {
        cx.text(from).into_iter().map(letter).collect()
    } else {
        let b = |c| u16::from(byte_of(c).unwrap_or(b'?'));
        cx.wide(from).into_iter().map(b).collect()
    };
    if to == 0 {
        return s.len() as u64;
    }
    let step = if wide { 2 } else { 1 };
    let n = s.len().min(most);
    // (the end goes too, if there is room for it)
    for (k, c) in s.iter().chain(&[0]).take(most).enumerate() {
        cx.m.write(to + (step * k) as u32, &c.to_le_bytes()[..step]);
    }
    n as u64
}

/// `_isctype` and `iswctype`: which of the kinds asked for it is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn kind(cx: &Cx<'_>) -> u64 {
    // (a whole word: what is no character has no kind)
    u16::try_from(cx.n(0)).map_or(0, |c| u64::from(kinds(c) & cx.n(1)))
}

/// Every kind of a character, a bit each, as `iswctype` and `GetStringTypeExW`
/// both number them.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn kinds(c: u16) -> u32 {
    let Ok(c) = u8::try_from(c) else {
        return 0;
    };
    // (0xD7 and 0xF7 are the signs for times and divided by)
    let upper = c.is_ascii_uppercase() || (0xC0..0xDF).contains(&c) && c != 0xD7;
    let lower = c.is_ascii_lowercase() || c >= 0xDF && c != 0xF7;
    let is = [
        (0x1, upper),
        (0x2, lower),
        (0x4, c.is_ascii_digit()),
        (0x8, c == b' ' || (9..14).contains(&c)),
        (0x10, c.is_ascii_punctuation()),
        (0x20, c.is_ascii_control()),
        (0x40, c == b' ' || c == b'\t'),
        (0x80, c.is_ascii_hexdigit()),
        (0x100, upper || lower),
    ];
    is.iter().filter(|k| k.1).map(|k| k.0).sum()
}

/// Where in the first text the first character is that is (`within`) or
/// isn't one of the second's.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn span(cx: &Cx<'_>, wide: bool, within: bool) -> u32 {
    let of = |i| -> Vec<u16> {
        if wide {
            cx.wide(cx.n(i))
        } else {
            cx.text(cx.n(i)).into_iter().map(u16::from).collect()
        }
    };
    let (s, set) = (of(0), of(1));
    s.iter()
        .position(|c| set.contains(c) == within)
        .unwrap_or(s.len()) as u32
}

/// `strpbrk`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn first_of(cx: &Cx<'_>, wide: bool) -> u64 {
    let at = cx.n(0) + span(cx, wide, true) * if wide { 2 } else { 1 };
    let there = if wide {
        cx.half(at) != 0
    } else {
        cx.byte(at) != 0
    };
    if there { u64::from(at) } else { 0 }
}

/// `HeapAlloc`: a heap (all are the one), flags, how much.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn heap_alloc(cx: &Cx<'_>) -> u64 {
    const ZERO: u32 = 8;
    let (flags, len) = (cx.n(1), cx.n(2));
    // (nothing asked for is still a place, as Windows gives)
    let at = cx.alloc(len.max(1));
    if at != 0 && flags & ZERO != 0 {
        cx.m.system(Sys::Set, [at, 0, len, 0]);
    }
    u64::from(at)
}

/// A heap's handle: there is one, the process's.
const HEAP: u64 = 0xCE00_0020;

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn heap_free(cx: &Cx<'_>) -> u64 {
    cx.free(cx.n(2));
    1
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn heap_again(cx: &Cx<'_>) -> u64 {
    u64::from(cx.m.system(Sys::Realloc, [cx.n(2), cx.n(3).max(1), 0, 0]))
}

/// `LocalReAlloc`: a block, how much, flags.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn local_again(cx: &Cx<'_>) -> u64 {
    u64::from(cx.m.system(Sys::Realloc, [cx.n(0), cx.n(1).max(1), 0, 0]))
}

/// `GetVersionExW`: Windows CE 5.1, as Windows Mobile 5 says.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn version(cx: &Cx<'_>) -> u64 {
    let at = cx.n(0);
    cx.put(at + 4, &[5, 1, 1700, 3, 0]);
    1
}

/// `GetSystemInfo`: an ARM (5), its pages, where a program's memory is, one
/// processor of the PXA270's kind.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn system_info(cx: &Cx<'_>) -> u64 {
    let about = [5, 4096, 0x1_0000, 0x4200_0000, 1, 1, 2577, 0x1_0000, 5];
    cx.put(cx.n(0), &about);
    1
}

/// `InterlockedCompareExchange`: a word, what to put, if it is this; and
/// `InterlockedExchange`: a word, what to put. What it was.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn exchange(cx: &Cx<'_>, always: bool) -> u64 {
    let at = cx.n(0);
    let was = cx.word(at);
    if always || was == cx.n(2) {
        cx.put(at, &[cx.n(1)]);
    }
    u64::from(was)
}

/// The end `abort` and a stack found broken come to.
const ABORTED: u32 = 3;

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn end(cx: &Cx<'_>) -> u64 {
    cx.m.exit(ABORTED)
}

/// `clearerr`, `_controlfp` and others of which nothing is kept.
const fn nothing(_: &Cx<'_>) -> u64 {
    0
}

const fn yes(_: &Cx<'_>) -> u64 {
    1
}

/// `fgetpos`: a file, where to say.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn position(cx: &Cx<'_>) -> u64 {
    let at = cx.m.system(Sys::Ftell, [cx.n(0), 0, 0, 0]);
    cx.put(cx.n(1), &[at, 0]);
    0
}

/// `fsetpos`: a file, where the place is.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn go_to(cx: &Cx<'_>) -> u64 {
    let at = cx.word(cx.n(1));
    u64::from(cx.m.system(Sys::Fseek, [cx.n(0), at, 0, 0]))
}

/// `MulDiv`: to the nearest.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn mul_div(cx: &Cx<'_>) -> u64 {
    let (a, b, c) = (i64::from(cx.i(0)), i64::from(cx.i(1)), i64::from(cx.i(2)));
    if c == 0 {
        return int(-1);
    }
    let (p, d) = ((a * b).unsigned_abs(), c.unsigned_abs());
    let v = (p + d / 2) / d;
    let v = if (a * b < 0) == (c < 0) {
        v.cast_signed()
    } else {
        -v.cast_signed()
    };
    int(i32::try_from(v).unwrap_or(-1))
}

/// `LoadLibrary`'s kind of text table: `CharLowerW` and `CharUpperW` take a
/// string, or one letter in the low half.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn case(cx: &Cx<'_>, all: Sys) -> u64 {
    let at = cx.n(0);
    if at >> 16 == 0 {
        let one = if all == Sys::LowerAll {
            Sys::Lower
        } else {
            Sys::Upper
        };
        return u64::from(cx.m.system(one, [at, 0, 0, 0]));
    }
    u64::from(cx.m.system(all, [at, 0, 0, 0]))
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn invalid(cx: &Cx<'_>) -> u64 {
    cx.m.error(INVALID);
    0
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    // (what a stack frame is marked with; never 0, and its top half always
    // is: the check in a program takes a mark with any bit there for one
    // written over, and the program ends itself. Heretic, 2026-12-28.)
    "__security_gen_cookie" => |c| u64::from(c.m.system(Sys::Clock, [0; 4]).wrapping_mul(2_654_435_761) >> 16 | 1),
    "acos" => |c| real(math::acos(c.d(0))),
    "asin" => |c| real(math::asin(c.d(0))),
    "atan" => |c| real(math::atan(c.d(0))),
    "atan2" => |c| real(math::atan2(c.d(0), c.d(2))),
    "ceil" => |c| real(math::ceil(c.d(0))),
    "cos" => |c| real(math::cos(c.d(0))),
    "cosh" => |c| real(math::cosh(c.d(0))),
    // (the seconds from the second time to the first)
    "difftime" => |c| real(f64::from(c.i(0).wrapping_sub(c.i(1)))),
    "exp" => |c| real(math::exp(c.d(0))),
    "floor" => |c| real(math::floor(c.d(0))),
    "fmod" => |c| real(numbers::left(c.d(0), c.d(2))),
    "ldexp" => |c| real(math::ldexp(c.d(0), c.i(2))),
    "log" => |c| real(math::log(c.d(0))),
    "log10" => |c| real(math::log10(c.d(0))),
    "pow" => |c| real(math::pow(c.d(0), c.d(2))),
    "sin" => |c| real(math::sin(c.d(0))),
    "sinh" => |c| real(math::sinh(c.d(0))),
    "sqrt" => |c| real(math::sqrt(c.d(0))),
    "tan" => |c| real(math::tan(c.d(0))),
    "tanh" => |c| real(math::tanh(c.d(0))),
    "fabs" => |c| c.long(0) & !(1 << 63),
    "fabsf" => |c| u64::from(c.n(0) & !(1 << 31)),
    "sqrtf" => |c| u64::from((math::sqrt(f64::from(c.f(0))) as f32).to_bits()),
    "ceilf" => |c| u64::from((math::ceil(f64::from(c.f(0))) as f32).to_bits()),
    "floorf" => |c| u64::from((math::floor(f64::from(c.f(0))) as f32).to_bits()),
    "fmodf" => |c| u64::from((numbers::left(f64::from(c.f(0)), f64::from(c.f(1))) as f32).to_bits()),
    "_hypot" => |c| real(math::sqrt(c.d(0) * c.d(0) + c.d(2) * c.d(2))),
    "_copysign" => |c| real(c.d(0).copysign(c.d(2))),
    "_isnan" => |c| u64::from(c.d(0).is_nan()),
    "_finite" => |c| u64::from(c.d(0).is_finite()),
    "frexp" => |c| {
        let (part, power) = numbers::split(c.d(0));
        c.put(c.n(2), &[power.cast_unsigned()]);
        real(part)
    },
    "modf" => |c| {
        let (part, whole) = numbers::parts(c.d(0));
        c.m.write(c.n(2), &whole.to_le_bytes());
        real(part)
    },
    // (round to the nearest, every fault masked: as Windows starts it)
    "_controlfp" => |_| 0x0009_001F,
    "_clearfp" => nothing,
    "_statusfp" => nothing,
    "strtol" => |c| whole(c, false, true),
    "strtoul" => |c| whole(c, false, false),
    "wcstol" => |c| whole(c, true, true),
    "wcstoul" => |c| whole(c, true, false),
    "strtod" => |c| point(c, false, true),
    "wcstod" => |c| point(c, true, true),
    "atof" => |c| point(c, false, false),
    "_ecvt" => |c| places(c, false),
    "_fcvt" => |c| places(c, true),
    "GetCPInfo" => code_page,
    "sscanf" => |c| scan_text(c, false),
    "swscanf" => |c| scan_text(c, true),
    "fscanf" => |c| scan_file(c, false),
    "fwscanf" => |c| scan_file(c, true),
    "fgetws" => wide_line,
    "_itoa" => |c| digits(c, false, true),
    "_itow" => |c| digits(c, true, true),
    "_ltoa" => |c| digits(c, false, true),
    "_ltow" => |c| digits(c, true, true),
    "_ultoa" => |c| digits(c, false, false),
    "_ultow" => |c| digits(c, true, false),
    "mbstowcs" => |c| many(c, true),
    "wcstombs" => |c| many(c, false),
    "MultiByteToWideChar" => to_wide,
    "WideCharToMultiByte" => from_wide,
    "_isctype" => kind,
    "iswctype" => kind,
    "_strrev" => |c| reverse(c, false),
    "_wcsrev" => |c| reverse(c, true),
    "_strdup" => |c| double(c, false),
    "_wcsdup" => |c| double(c, true),
    "strspn" => |c| u64::from(span(c, false, false)),
    "strcspn" => |c| u64::from(span(c, false, true)),
    "wcsspn" => |c| u64::from(span(c, true, false)),
    "wcscspn" => |c| u64::from(span(c, true, true)),
    "strpbrk" => |c| first_of(c, false),
    "wcspbrk" => |c| first_of(c, true),
    "lstrcmpW" => |c| u64::from(c.m.system(Sys::Compare, c.words(c.at(0)))),
    "lstrcmpiW" => |c| u64::from(c.m.system(Sys::CompareAnyCase, c.words(c.at(0)))),
    "CharLowerW" => |c| case(c, Sys::LowerAll),
    "CharUpperW" => |c| case(c, Sys::UpperAll),
    "labs" => |c| u64::from(c.i(0).unsigned_abs()),
    "ferror" => nothing,
    "clearerr" => nothing,
    "setvbuf" => nothing,
    "fgetpos" => position,
    "fsetpos" => go_to,
    "HeapCreate" => |_| HEAP,
    "GetProcessHeap" => |_| HEAP,
    "HeapDestroy" => yes,
    "HeapAlloc" => heap_alloc,
    "HeapReAlloc" => heap_again,
    "HeapFree" => heap_free,
    "LocalReAlloc" => local_again,
    "GetVersionExW" => version,
    "GetSystemInfo" => system_info,
    "InterlockedCompareExchange" => |c| exchange(c, false),
    "InterlockedExchange" => |c| exchange(c, true),
    "MulDiv" => mul_div,
    "GetUserDefaultLangID" => |_| 0x409,
    "GetSystemDefaultLangID" => |_| 0x409,
    "GetUserDefaultLCID" => |_| 0x409,
    "KernelIoControl" => invalid,
    "_purecall" => end,
    "__report_gsfailure" => end,
    // (no fault of a program's is handed to it yet: neither is called)
    "_XcptFilter" => nothing,
    "__C_specific_handler" => yes,
    "__CxxFrameHandler" => yes,
});

#[cfg(test)]
mod tests {
    use super::super::pretend::Pretend;
    use super::*;

    fn halves(v: f64) -> [u32; 2] {
        [v.to_bits() as u32, (v.to_bits() >> 32) as u32]
    }

    /// An allocator many programs hold ends the program unless the step is
    /// a power of two: each answer in its own field.
    #[test]
    fn the_system_s_answers_are_each_in_their_place() {
        let p = Pretend::new();
        let to = p.room(36);
        p.ask(Dll::Coredll, "GetSystemInfo", &[to]);
        let [page, processors, step] = [4, 20, 28].map(|at| p.word(to + at));
        assert_eq!([page, processors, step], [4096, 1, 0x1_0000]);
    }

    #[test]
    fn a_long_argument_follows_the_one_before_with_no_gap() {
        let p = Pretend::new();
        let [a, b] = halves(2.0);
        let [c, d] = halves(10.0);
        let pow = p.ask(Dll::Coredll, "pow", &[a, b, c, d]);
        assert_eq!(f64::from_bits(pow), 1024.0);
        let [a, b] = halves(0.75);
        assert_eq!(
            f64::from_bits(p.ask(Dll::Coredll, "ldexp", &[a, b, 3])),
            6.0
        );
        let to = p.room(8);
        let part = p.ask(Dll::Coredll, "frexp", &[a, b, to]);
        assert_eq!((f64::from_bits(part), p.word(to)), (0.75, 0));
    }

    #[test]
    fn text_is_read_into_numbers_as_c_says() {
        let p = Pretend::new();
        let end = p.room(4);
        for (s, base, want, stop) in [
            ("  42abc", 10, 42, 4),
            ("-7", 10, -7, 2),
            ("0x1F!", 0, 31, 4),
            ("0x1F", 16, 31, 4),
            ("017", 0, 15, 3),
            ("0", 0, 0, 1),
            ("none", 10, 0, 0),
            ("99999999999", 10, i32::MAX, 11),
            ("-99999999999", 10, i32::MIN, 12),
        ] {
            let at = p.text(s);
            let got = p.core("strtol", &[at, end, base]);
            assert_eq!((got.cast_signed(), p.word(end) - at), (want, stop), "{s}");
        }
        let at = p.wide("4294967295");
        assert_eq!(p.core("wcstoul", &[at, 0, 10]), u32::MAX);
        for (s, want) in [("1.5e3x", 1500.0), ("-.25", -0.25), ("2e", 2.0), ("x", 0.0)] {
            let got = p.ask(Dll::Coredll, "atof", &[p.text(s)]);
            assert_eq!(f64::from_bits(got), want, "{s}");
        }
    }

    #[test]
    fn a_number_s_digits_alone_and_where_its_point_goes() {
        let p = Pretend::new();
        let to = p.room(8);
        for (all, v, n, want, at) in [
            (false, 1234.5, 6, "123450", 4),
            (false, -0.00125, 3, "125", -2),
            (false, 0.0, 3, "000", 0),
            (false, 9.99, 2, "10", 2),
            (true, 1234.5, 2, "123450", 4),
            (true, 0.00125, 5, "125", -2),
            (true, 0.0, 2, "00", 0),
            (true, -7.0, 0, "7", 1),
        ] {
            let [a, b] = halves(v);
            let name = if all { "_fcvt" } else { "_ecvt" };
            let s = p.core(name, &[a, b, n, to, to + 4]);
            assert_eq!(Cx::new(&p, 0).text(s), want.as_bytes(), "{name} {v}");
            assert_eq!(p.word(to).cast_signed(), at, "{name} {v}");
            assert_eq!(p.word(to + 4), u32::from(v < 0.0), "{name} {v}");
        }
    }

    #[test]
    fn a_stack_frames_mark_is_never_0_and_its_top_half_always_is() {
        let p = Pretend::new();
        for _ in 0..100 {
            let mark = p.core("__security_gen_cookie", &[]);
            assert!(mark != 0 && mark >> 16 == 0, "{mark:#x}");
        }
    }

    #[test]
    fn scanf_fills_what_it_finds_and_stops_at_what_it_doesnt() {
        let p = Pretend::new();
        let (a, b, c, s) = (p.room(8), p.room(8), p.room(8), p.room(40));
        let scan = |text: &str, format: &str, to: &[u32]| {
            let mut args = vec![p.text(text), p.text(format)];
            args.extend(to);
            p.core("sscanf", &args).cast_signed()
        };
        assert_eq!(scan("key 12 0x1f", "%s %d %x", &[s, a, b]), 3);
        assert_eq!((p.word(a), p.word(b)), (12, 31));
        assert_eq!(p.word(s), u32::from_le_bytes(*b"key\0"));
        // (Doom's own settings file: `%79s %[^\n]\n`)
        assert_eq!(scan("fov\t\"a b\"\n", "%79s %[^\n]\n", &[s, c]), 2);
        assert_eq!(p.word(c), u32::from_le_bytes(*b"\"a b"));
        assert_eq!(scan("1.5,2", "%f,%lf", &[a, c]), 2);
        assert_eq!(p.word(a), 1.5f32.to_bits());
        assert_eq!(p.word(c + 4), 0x4000_0000);
        assert_eq!(scan("12ab", "%2d%c%n", &[a, s, b]), 2);
        assert_eq!((p.word(a), p.word(b)), (12, 3));
        assert_eq!(scan("5 6", "%*d %d", &[a]), 1);
        assert_eq!(p.word(a), 6);
        assert_eq!(scan("x", "%d", &[a]), 0);
        assert_eq!(scan("", "%d", &[a]), -1);
    }

    #[test]
    fn a_file_is_read_no_further_than_was_asked() {
        let p = Pretend::new();
        *p.file.borrow_mut() = b"640,480 rest".to_vec();
        let (a, b) = (p.room(4), p.room(4));
        let args = [1, p.text("%d,%d"), a, b];
        assert_eq!(p.core("fscanf", &args), 2);
        assert_eq!((p.word(a), p.word(b)), (640, 480));
        assert_eq!(*p.file.borrow(), b"rest"); // (and one put back)
    }

    #[test]
    fn letters_change_between_their_two_kinds() {
        let p = Pretend::new();
        let to = p.room(64);
        let from = p.put(&[b'a', 0x80, 0xE9, 0]);
        assert_eq!(
            p.core("MultiByteToWideChar", &[0, 0, from, u32::MAX, 0, 0]),
            4
        );
        assert_eq!(
            p.core("MultiByteToWideChar", &[0, 0, from, u32::MAX, to, 32]),
            4
        );
        assert_eq!((p.word(to), p.word(to + 4)), (0x20AC_0061, 0xE9));
        let back = p.room(8);
        let args = [0, 0, to, u32::MAX, back, 8, 0, 0];
        assert_eq!(p.core("WideCharToMultiByte", &args), 4);
        assert_eq!(p.word(back), u32::from_le_bytes([b'a', 0x80, 0xE9, 0]));
        // (no room for all: as much as goes, and it says so)
        assert_eq!(
            p.core("MultiByteToWideChar", &[0, 0, from, u32::MAX, to, 2]),
            0
        );
        assert_eq!(p.error.get(), SMALL);
        let utf = p.text("\u{e9}");
        assert_eq!(
            p.core("MultiByteToWideChar", &[UTF8, 0, utf, u32::MAX, to, 9]),
            2
        );
    }

    #[test]
    fn numbers_become_text_in_any_base() {
        let p = Pretend::new();
        let to = p.room(40);
        let text = |name, v: i32, base| {
            p.core(name, &[v.cast_unsigned(), to, base]);
            Cx::new(&p, to).text(to)
        };
        assert_eq!(text("_itoa", -120, 10), b"-120");
        assert_eq!(text("_itoa", -1, 16), b"ffffffff");
        assert_eq!(text("_ultoa", 0, 2), b"0");
        assert_eq!(p.core("MulDiv", &[7, 5, 2]), 18);
        assert_eq!(
            p.core("MulDiv", &[(-7i32).cast_unsigned(), 5, 2])
                .cast_signed(),
            -18
        );
    }
}
