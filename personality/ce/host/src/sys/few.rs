//! What a program or two each lack, and nothing else keeps them from
//! starting: read from the 187 on this PC that aren't Windows Mobile's own.
//!
//! Rule 0. These are the calls a layer grown a library at a time gets to
//! last, or never. Counted by the programs each one frees, they come first:
//! 83 of the 187 lacked something, and half of those five or fewer calls.
//! What can be true here is done (a picture through another, a fade between
//! colors, a class's name); what this device hasn't is said as Windows says
//! it, so the program goes on without it.

use alloc::vec::Vec;

use rp_ce_api::Dll;

use super::{Cx, Sys, gdi, library, user};

const NOT_SUPPORTED: u32 = 50;

/// 0, and why.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn no(cx: &Cx<'_>) -> u64 {
    cx.m.error(NOT_SUPPORTED);
    0
}

/// `SendMessageTimeout`: a window here answers or its program has ended.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn send(cx: &Cx<'_>) -> u64 {
    let r = user::send(cx, cx.n(0), cx.n(1), cx.n(2), cx.n(3));
    cx.put(cx.n(6), &[r]);
    1
}

/// The folder the program lies in, its last `\` included: all a program may
/// write in, so its passing files go there too.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn folder(cx: &Cx<'_>) -> Vec<u16> {
    const ROOM: u32 = 260;
    let at = cx.alloc(2 * ROOM);
    if at == 0 {
        return Vec::new();
    }
    cx.m.system(Sys::OwnPath, [0, at, ROOM, 0]);
    let mut s = cx.wide(at);
    cx.free(at);
    s.truncate(s.iter().rposition(|&c| c == 0x5C).map_or(0, |k| k + 1));
    s
}

/// `GetTempPathW`: how much room, where to.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn temp(cx: &Cx<'_>) -> u64 {
    let s = folder(cx);
    if (cx.n(0) as usize) <= s.len() {
        return s.len() as u64 + 1;
    }
    cx.put_wide(cx.n(1), cx.n(0) as usize, &s);
    s.len() as u64
}

/// `GetTempFileNameW`: a folder, a word its name begins with, a number (0:
/// one is found), where to.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn temp_file(cx: &Cx<'_>) -> u64 {
    let mut s = cx.wide(cx.n(0));
    if s.last() != Some(&0x5C) {
        s.push(0x5C);
    }
    s.extend(cx.wide(cx.n(1)).iter().take(3));
    let n = match cx.n(2) & 0xFFFF {
        0 => cx.m.system(Sys::Clock, [0; 4]) & 0xFFFF | 1,
        n => n,
    };
    hex(&mut s, n, 4);
    s.extend(".TMP".encode_utf16());
    cx.put_wide(cx.n(3), 260, &s);
    n.into()
}

/// `n`'s last `digits` digits of sixteen.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn hex(to: &mut Vec<u16>, n: u32, digits: u32) {
    for k in (0..digits).rev() {
        let d = b"0123456789ABCDEF"[(n >> (4 * k) & 15) as usize];
        to.push(d.into());
    }
}

/// `GetStringTypeExW`: a language, which question, letters and how many
/// (less than 0: to their end), a half word for each.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn kinds(cx: &Cx<'_>) -> u64 {
    const LETTERS: u32 = 1;
    let (at, to) = (cx.n(2), cx.n(4));
    let n = u32::try_from(cx.i(3)).unwrap_or_else(|_| cx.wide(at).len() as u32 + 1);
    for k in 0..n {
        let kinds = if cx.n(1) == LETTERS {
            super::crt::kinds(cx.half(at + 2 * k))
        } else {
            0
        };
        cx.m.write(to + 2 * k, &(kinds as u16).to_le_bytes());
    }
    1
}

/// `_fpclass`: which kind of number.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn number_kind(cx: &Cx<'_>) -> u64 {
    use core::num::FpCategory::{Infinite, Nan, Normal, Subnormal, Zero};
    let v = f64::from_bits(cx.long(0));
    let (below, above) = match v.classify() {
        Nan => return 2,
        Infinite => (0x4, 0x200),
        Normal => (0x8, 0x100),
        Subnormal => (0x10, 0x80),
        Zero => (0x20, 0x40),
    };
    if v.is_sign_negative() { below } else { above }
}

/// `GetNumberFormatW`: a language, how, a number in letters, its form (0:
/// the usual one), where to, its room (0: how much). `1234.5`: `1,234.50`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn number(cx: &Cx<'_>) -> u64 {
    let s = cx.wide(cx.n(2));
    let places = match cx.n(3) {
        0 => 2,
        form => cx.word(form).min(9) as usize,
    };
    let dot = s.iter().position(|&c| c == 0x2E).unwrap_or(s.len());
    let mut out = Vec::new();
    for (k, &c) in s[..dot].iter().enumerate() {
        if k > 0 && (dot - k) % 3 == 0 && out != [0x2D] {
            out.push(0x2C);
        }
        out.push(c);
    }
    if places > 0 {
        out.push(0x2E);
        let after = s.get(dot + 1..).unwrap_or(&[]).iter().copied();
        out.extend(after.chain(core::iter::repeat(0x30)).take(places));
    }
    let room = cx.n(5) as usize;
    if room != 0 {
        if room <= out.len() {
            cx.m.error(122);
            return 0;
        }
        cx.put_wide(cx.n(4), room, &out);
    }
    out.len() as u64 + 1
}

/// `GradientFill`: a context, corners (x, y, then red, green, blue and one
/// more in halves of a word), how many, pairs of them, how many, which way
/// (0: across, 1: down).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn fade(cx: &Cx<'_>) -> u64 {
    let down = match cx.n(5) {
        0 => false,
        1 => true,
        _ => return no(cx),
    };
    for k in 0..cx.n(4) {
        let pair = cx.words::<2>(cx.n(3) + 8 * k);
        if pair.iter().any(|&p| p >= cx.n(2)) {
            return no(cx);
        }
        let [a, b] = pair.map(|p| cx.words::<4>(cx.n(1) + 16 * p));
        gdi::fade(cx, cx.n(0), down, a, b);
    }
    1
}

/// `DrawFocusRect`: what is there turned over along the edge, so that a
/// second time takes it away.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn focus(cx: &Cx<'_>) -> u64 {
    let [l, t, r, b] = cx.words::<4>(cx.n(1)).map(u32::cast_signed);
    gdi::turn_over(cx, cx.n(0), crate::windows::Rect::new(l, t, r, b));
    1
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "SendMessageTimeout" => send,
    "AlphaBlend" => gdi::through,
    "GradientFill" => fade,
    "DrawFocusRect" => focus,
    // (a program's icons aren't kept yet: `LoadIconW` too says one is there)
    "DrawIconEx" => |_| 1,
    "GetTempPathW" => temp,
    "GetTempFileNameW" => temp_file,
    "GetStringTypeExW" => kinds,
    "_fpclass" => number_kind,
    "GetNumberFormatW" => number,
    "Random" => |c| super::answers::seed(c) & 0xFFFF_FFFF,
    "ConvertDefaultLocale" => |_| 0x409,
    "GlobalDeleteAtom" => |_| 0,
    "DestroyCaret" => |_| 1,
    // (nearest pixel, before and after)
    "SetStretchBltMode" => |_| 3,
    "MapPtrToProcess" => |c| c.n(0).into(),
    "CeSetThreadPriority" => |_| 1,
    "CeGetThreadPriority" => |_| 251,
    "IsAPIReady" => |_| 1,
    "SignalStarted" => |_| 0,
    "SetFileTime" => no,
    "SHGetFileInfo" => |_| 0,
    "GetThreadContext" => no,
    "waveOutGetPlaybackRate" => |c| { c.put(c.n(1), &[0x1_0000]); 0 },
    // No editor of other alphabets' letters, no other keyboard.
    "ImmGetVirtualKey" => |_| 0xE5,
    "ImmLockIMC" => |_| 0,
    "ImmUnlockIMC" => |_| 0,
    "ImmDisableIME" => |_| 1,
    "SipEnumIM" => |_| 0,
    // No telephone (as `lineInitializeEx` says it).
    "lineNegotiateAPIVersion" => |_| 0x8000_0048,
    "lineGetDevCaps" => |_| 0x8000_0048,
    "lineGetAddressCaps" => |_| 0x8000_0048,
    // No other kinds of sound than a wave's (`ACMERR_NOTPOSSIBLE`,
    // `MMSYSERR_INVALHANDLE`).
    "acmStreamOpen" => |_| 512,
    "acmStreamClose" => |_| 5,
    "acmStreamSize" => |_| 5,
    "acmStreamConvert" => |_| 5,
    "acmStreamPrepareHeader" => |_| 5,
    "acmStreamUnprepareHeader" => |_| 5,
});

/// The common controls: a bar's own pictures and its own hiding.
pub mod bars {
    use super::super::library;

    library!(small rp_ce_api::Dll::Commctrl, LIST, FUNS, 0, {
        "CommandBar_Show" => |_| 1,
        "CommandBar_AddBitmap" => |_| 0,
        "CommandBar_InsertMenubarEx" => |_| 0,
        // (pages of settings: as if they couldn't be made)
        "CreatePropertySheetPageW" => |_| 0,
        "PropertySheetW" => |_| 0xFFFF_FFFF,
    });
}

/// The web's words for no web.
pub mod web {
    use super::super::library;

    library!(small rp_ce_api::Dll::Wininet, LIST, FUNS, 0, {
        "InternetCrackUrlW" => super::no,
        "InternetCanonicalizeUrlW" => super::no,
        // (`ERROR_CANCELLED`)
        "InternetErrorDlg" => |_| 1223,
        "InternetGetLastResponseInfoW" => |c| {
            c.put(c.n(0), &[0]);
            c.put(c.n(2), &[0]);
            1
        },
    });
}

/// A component's name: 16 bytes, in letters `{8-4-4-4-12}`.
pub mod names {
    use alloc::vec::Vec;

    use super::super::{Cx, library};

    /// `CO_E_CLASSSTRING`.
    const NO_CLASS: u64 = 0x8004_01F3;
    /// Its bytes in the order its letters have them, and where a `-` goes.
    const ORDER: [u8; 16] = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];
    const DASHES: u16 = 1 << 4 | 1 << 6 | 1 << 8 | 1 << 10;

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn letters(cx: &Cx<'_>, at: u32) -> Vec<u16> {
        let mut s = alloc::vec![0x7B];
        for (k, &b) in ORDER.iter().enumerate() {
            if DASHES >> k & 1 != 0 {
                s.push(0x2D);
            }
            super::hex(&mut s, cx.byte(at + u32::from(b)).into(), 2);
        }
        s.push(0x7D);
        s
    }

    /// `CLSIDFromString`: letters, where its bytes go.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn bytes(cx: &Cx<'_>) -> u64 {
        let s = cx.wide(cx.n(0));
        let mut b = [0u8; 16];
        let digit = |k: usize| char::from_u32((*s.get(k)?).into())?.to_digit(16);
        let mut at = 1;
        for (k, &to) in ORDER.iter().enumerate() {
            at += usize::from(DASHES >> k & 1);
            let (Some(h), Some(l)) = (digit(at), digit(at + 1)) else {
                return NO_CLASS;
            };
            b[usize::from(to)] = (h << 4 | l) as u8;
            at += 2;
        }
        if s.len() != 38 || s[0] != 0x7B {
            return NO_CLASS;
        }
        cx.m.write(cx.n(1), &b);
        0
    }

    library!(small rp_ce_api::Dll::Ole32, LIST, FUNS, 0, {
        "StringFromGUID2" => |c| {
            if c.n(2) < 39 {
                return 0;
            }
            c.put_wide(c.n(1), 39, &letters(c, c.n(0)));
            39
        },
        "StringFromCLSID" => |c| {
            let to = c.alloc(78);
            c.put(c.n(1), &[to]);
            if to == 0 {
                return 0x8007_000E;
            }
            c.put_wide(to, 39, &letters(c, c.n(0)));
            0
        },
        "CLSIDFromString" => bytes,
        "CLSIDFromProgID" => |_| NO_CLASS,
        "OleRun" => |_| 0,
    });
}

#[cfg(test)]
mod tests {
    use std::string::String;

    use super::super::pretend::Pretend;
    use super::*;

    fn said(p: &Pretend, at: u32) -> String {
        String::from_utf16(&Cx::new(p, 0).wide(at)).unwrap()
    }

    #[test]
    fn a_class_s_name_goes_both_ways() {
        let p = Pretend::new();
        let ask = |f, a: &[u32]| p.ask(Dll::Ole32, f, a);
        let name = "{00020400-0000-1234-C000-0123456789AB}";
        let (id, to) = (p.room(16), p.room(80));
        assert_eq!(ask("CLSIDFromString", &[p.wide(name), id]), 0);
        assert_eq!((p.word(id), p.word(id + 4)), (0x0002_0400, 0x1234_0000));
        assert_eq!(ask("StringFromGUID2", &[id, to, 39]), 39);
        assert_eq!(said(&p, to), name);
        assert_eq!(ask("StringFromGUID2", &[id, to, 38]), 0);
        for bad in ["", "{00020400}", "Excel.Application", &name[1..]] {
            assert_eq!(ask("CLSIDFromString", &[p.wide(bad), id]), 0x8004_01F3);
        }
    }

    #[test]
    fn numbers_are_written_and_told_apart() {
        let p = Pretend::new();
        let to = p.room(80);
        let form = p.room(24);
        for (n, f, want) in [
            ("1234567.5", 0, "1,234,567.50"),
            ("-123", 0, "-123.00"),
            ("-1234", form, "-1,234"),
            ("12", form, "12"),
        ] {
            let n = p.wide(n);
            let need = p.core("GetNumberFormatW", &[0x409, 0, n, f, 0, 0]);
            assert_eq!(p.core("GetNumberFormatW", &[0x409, 0, n, f, to, 40]), need);
            assert_eq!(
                (said(&p, to).as_str(), need as usize),
                (want, want.len() + 1)
            );
        }
        let kind = |v: f64| {
            let b = v.to_bits();
            p.core("_fpclass", &[b as u32, (b >> 32) as u32])
        };
        assert_eq!(
            [1.0, -1.0, 0.0, -0.0, f64::NEG_INFINITY, f64::NAN].map(kind),
            [0x100, 8, 0x40, 0x20, 4, 2]
        );
    }

    #[test]
    fn the_pointer_can_be_waited_for() {
        let p = Pretend::new();
        let ask = |on| p.core("ShowCursor", &[on]).cast_signed();
        assert_eq!([ask(1), ask(1), ask(0), ask(0), ask(0)], [0, 1, 0, -1, -2]);
    }

    #[test]
    fn letters_say_their_kinds() {
        let p = Pretend::new();
        let to = p.room(16);
        p.core(
            "GetStringTypeExW",
            &[0x409, 1, p.wide("aZ 7"), u32::MAX, to],
        );
        assert_eq!([p.word(to), p.word(to + 4)], [0x0101_0182, 0x0084_0048]);
    }
}
