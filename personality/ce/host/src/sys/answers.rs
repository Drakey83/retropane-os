//! What a program asks of a part of Windows Mobile that isn't on this
//! device, or that only one program at a time would use: a true answer, so
//! it goes on.
//!
//! Rule 0. A call that isn't here ends the program, so the usual way to run
//! more of them is to write the whole of Windows first. Most of what the old
//! games ask outside their play is a question with "no" among its documented
//! answers (a microphone, another window, something on the clipboard), and
//! every one of them has a path for that answer.

use rp_ce_api::Dll;

use super::gdi::PALETTE;
use super::{Cx, Sys, library};

/// `MMSYSERR_BADDEVICEID`, `MMSYSERR_INVALHANDLE`.
const NO_DEVICE: u64 = 2;
const NO_HANDLE: u64 = 5;
/// `ERROR_NOT_SUPPORTED`.
const NOT_SUPPORTED: u32 = 50;
/// `PAGE_EXECUTE_READWRITE`: what every page of a program's is.
const ALL: u32 = 0x40;

/// 0, and why.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn not_here(cx: &Cx<'_>) -> u64 {
    cx.m.error(NOT_SUPPORTED);
    0
}

/// `VirtualProtect`: each page is written and run already.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn protect(cx: &Cx<'_>) -> u64 {
    cx.put(cx.n(3), &[ALL]);
    1
}

/// `GetLocaleInfoW`'s answers: American English, as the other calls here
/// have it.
#[rustfmt::skip]
const LOCALE: &[(u16, &str)] = &[
    (0x1, "0409"), (0x2, "English (United States)"), (0x3, "ENU"), (0x4, "English"),
    (0x5, "1"), (0x6, "United States"), (0x7, "USA"), (0x8, "United States"),
    (0x9, "0409"), (0xA, "1"), (0xB, "437"), (0xC, ","), (0xD, "1"), (0xE, "."),
    (0xF, ","), (0x10, "3;0"), (0x11, "2"), (0x12, "1"), (0x13, "0123456789"),
    (0x14, "$"), (0x15, "USD"), (0x16, "."), (0x17, ","), (0x18, "3;0"), (0x19, "2"),
    (0x1B, "0"), (0x1C, "0"), (0x1D, "/"), (0x1E, ":"), (0x1F, "M/d/yy"),
    (0x20, "dddd, MMMM dd, yyyy"), (0x21, "0"), (0x22, "0"), (0x23, "0"), (0x24, "0"),
    (0x25, "0"), (0x26, "0"), (0x27, "0"), (0x28, "AM"), (0x29, "PM"),
    (0x50, ""), (0x51, "-"), (0x59, "en"), (0x5A, "US"), (0x1001, "English"),
    (0x1002, "United States"), (0x1003, "h:mm:ss tt"), (0x1004, "1252"),
    (0x1009, "1"), (0x100C, "6"), (0x100D, "0"), (0x1010, "1"),
];

/// `GetLocaleInfoW`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn locale(cx: &Cx<'_>) -> u64 {
    /// `LOCALE_RETURN_NUMBER`: the answer as a number.
    const NUMBER: u32 = 0x2000_0000;
    let (what, to, room) = (cx.n(1), cx.n(2), cx.n(3));
    let Some(s) = LOCALE.iter().find(|l| u32::from(l.0) == what & 0xFFFF) else {
        cx.m.error(87);
        return 0;
    };
    if what & NUMBER != 0 {
        let Ok(n) = s.1.parse::<u32>() else { return 0 };
        if room >= 2 {
            cx.put(to, &[n]);
        }
        return 2;
    }
    let need = s.1.len() + 1;
    if room != 0 {
        if (room as usize) < need {
            cx.m.error(122);
            return 0;
        }
        let wide: alloc::vec::Vec<u16> = s.1.encode_utf16().collect();
        cx.put_wide(to, room as usize, &wide);
    }
    need as u64
}

/// `CeGetRandomSeed`: from the clock and where the program's stack is,
/// every bit of them spread over all (`splitmix64`).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn seed(cx: &Cx<'_>) -> u64 {
    let now = u64::from(cx.m.system(Sys::Clock, [0; 4]));
    let mut z = (now << 32 | u64::from(cx.at(0))).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ z >> 31
}

/// `GetSystemPowerStatusEx` and its longer one: each part "not known", as
/// documented, until the battery's own reading reaches a program.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn power(cx: &Cx<'_>, to: u32, len: u32) -> u64 {
    // (plugged in, how full: 255 each; how long, for each battery; then,
    // in the longer one, what flows, 0, and the battery's kind)
    const STATUS: [u32; 14] = [
        0x00FF_FFFF,
        !0,
        !0,
        0x00FF_FF00,
        !0,
        !0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0xFF,
    ];
    let words = (len as usize / 4).min(STATUS.len());
    if to == 0 || words < 6 {
        cx.m.error(87);
        return 0;
    }
    cx.put(to, &STATUS[..words]);
    4 * words as u64
}

/// `GetSystemPowerState`: a name's place and room, its flags' place.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn power_state(cx: &Cx<'_>) -> u64 {
    if cx.n(0) != 0 {
        if cx.n(1) < 3 {
            return 122;
        }
        cx.put_wide(cx.n(0), 3, &[0x6F, 0x6E]);
    }
    cx.put(cx.n(2), &[0x1_0000]);
    0
}

/// `SipGetInfo`'s answer at `to`: no keyboard up, the whole screen seen.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn no_keyboard(cx: &Cx<'_>, to: u32) -> u64 {
    const LEN: u32 = 48;
    if to == 0 || cx.word(to) < LEN {
        cx.m.error(87);
        return 0;
    }
    let (w, h) = cx.m.screen();
    let (w, h) = (w.cast_unsigned(), h.cast_unsigned());
    // (docked, not up; the screen; the keyboard's place: none, at its foot)
    cx.put(to + 4, &[2, 0, 0, w, h, 0, h, w, h]);
    1
}

/// A row of `n` things of `size` bytes made by `make` or, from the last to
/// the first, ended (`new[]` and `delete[]`, as the compiler calls them).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn each(cx: &Cx<'_>, f: u32, back: bool) -> u64 {
    let [at, size, n] = cx.words::<3>(cx.at(0));
    for k in 0..n {
        let k = if back { n - 1 - k } else { k };
        cx.m.call(f, [at + k * size, 0, 0, 0]);
    }
    0
}

/// `EnumDisplaySettings`: a device, which way of showing (the one there is:
/// 0, or "now"), `DEVMODE`: bits a pixel, wide, high, how, how often.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn display(cx: &Cx<'_>) -> u64 {
    const FIELDS: u32 = 0x5C_0000;
    if !matches!(cx.n(1), 0 | 0xFFFF_FFFE | 0xFFFF_FFFF) || cx.n(2) == 0 {
        return 0;
    }
    let (w, h) = cx.m.screen();
    cx.put(cx.n(2) + 72, &[FIELDS]);
    let now = [16, w.cast_unsigned(), h.cast_unsigned(), 0, 60];
    cx.put(cx.n(2) + 168, &now);
    1
}

/// `CompareStringW`: a language, how, then two strings and their lengths
/// (less than 0: to their ends): 1 before, 2 the same, 3 after.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn compare(cx: &Cx<'_>) -> u64 {
    const ANY_CASE: u32 = 1;
    let get = |k: u32| {
        let (at, n) = (cx.n(k), cx.i(k + 1));
        let mut s = match u32::try_from(n) {
            Ok(n) => (0..n).map(|i| cx.half(at + 2 * i)).collect(),
            Err(_) => cx.wide(at),
        };
        if cx.n(1) & ANY_CASE != 0 {
            for c in &mut s {
                *c = cx.m.system(Sys::Lower, [u32::from(*c), 0, 0, 0]) as u16;
            }
        }
        s
    };
    if cx.n(2) == 0 || cx.n(4) == 0 {
        cx.m.error(87);
        return 0;
    }
    2_u64.wrapping_add_signed(get(2).cmp(&get(4)) as i64)
}

/// `GetDiskFreeSpaceExW`: for the program, in all, free in all.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn space(cx: &Cx<'_>) -> u64 {
    for (i, mb) in [(1, 16), (2, 32), (3, 16)] {
        cx.put(cx.n(i), &[mb << 20, 0]);
    }
    1
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "GetSystemPowerStatusEx" => |c| u64::from(power(c, c.n(0), 24) != 0),
    "GetSystemPowerStatusEx2" => |c| power(c, c.n(0), c.n(1)),
    "GetSystemPowerState" => power_state,
    // (buttons, no board of letters; its kind, no maker's, twelve F keys)
    "GetKeyboardStatus" => |_| 0,
    "GetKeyboardType" => |c| match c.n(0) { 0 => 4, 2 => 12, _ => 0 },
    "SipGetInfo" => |c| no_keyboard(c, c.n(0)),
    "GetUserDefaultUILanguage" => |_| 0x409,
    "GetDiskFreeSpaceExW" => space,
    "MessageBeep" => |_| 1,
    // (MMSYSERR_NOTSUPPORTED)
    "waveOutSetPlaybackRate" => |_| 8,
    "__rt_srem64by64" => |c| {
        let (a, b) = (c.long(0).cast_signed(), c.long(2).cast_signed());
        a.checked_rem(b).unwrap_or(0).cast_unsigned()
    },
    "__rt_srsh" => |c| (c.long(0).cast_signed() >> (c.n(2) & 0xFF).min(63)).cast_unsigned(),
    "??_L@YAXPAXIHP6AX0@Z1@Z" => |c| each(c, c.n(3), false),
    "??_M@YAXPAXIHP6AX0@Z@Z" => |c| each(c, c.n(3), true),
    // (C++'s "too long" and "out of range", which nothing here catches)
    "?_Xlen@std@@YAXXZ" => |c| c.m.exit(0xE06D_7363),
    "?_Xran@std@@YAXXZ" => |c| c.m.exit(0xE06D_7363),
    // No console: what is said there is lost, and nothing is typed.
    "puts" => |_| 0,
    "putchar" => |c| u64::from(c.n(0) & 0xFF),
    "getchar" => |_| 0xFFFF_FFFF,
    // No editor of other alphabets' letters: a window has none.
    "ImmGetContext" => |_| 0,
    "ImmReleaseContext" => |_| 0,
    "ImmSetCompositionWindow" => |_| 0,
    "ImmGetCompositionStringW" => |_| 0,
    "ImmSetOpenStatus" => |_| 0,
    "ImmEscapeW" => |_| 0,
    "DisableThreadLibraryCalls" => |_| 1,
    "VirtualProtect" => protect,
    "GetLocaleInfoW" => locale,
    "CeGetRandomSeed" => seed,
    "__rt_urem64by64" => |c| c.long(0).checked_rem(c.long(2)).unwrap_or(0),
    // (32 MB for files, half of them free: what a program's own were)
    "GetStoreInformation" => |c| { c.put(c.n(0), &[32 << 20, 16 << 20]); 1 },
    // No microphone for a program: a game plays on without its chat.
    "waveInGetNumDevs" => |_| 0,
    "waveInGetDevCaps" => |_| NO_DEVICE,
    "waveInOpen" => |_| NO_DEVICE,
    "waveInClose" => |_| NO_HANDLE,
    "waveInPrepareHeader" => |_| NO_HANDLE,
    "waveInUnprepareHeader" => |_| NO_HANDLE,
    "waveInAddBuffer" => |_| NO_HANDLE,
    "waveInStart" => |_| NO_HANDLE,
    "waveInStop" => |_| NO_HANDLE,
    "waveInReset" => |_| NO_HANDLE,
    // A clipboard with nothing on it.
    "OpenClipboard" => |_| 1,
    "CloseClipboard" => |_| 1,
    "EmptyClipboard" => |_| 1,
    "GetClipboardData" => not_here,
    "SetClipboardData" => not_here,
    "IsClipboardFormatAvailable" => |_| 0,
    // No other program's windows: the list is told to its end.
    "EnumWindows" => |_| 1,
    // The picture of files to choose from, put away: as if by the user.
    "GetOpenFileNameW" => |_| 0,
    "GetSaveFileNameW" => |_| 0,
    // (a screen of 65,536 colours has no palette)
    "GetSystemPaletteEntries" => |_| 0,
    // (so one is made, chosen and thrown away, and changes nothing)
    "CreatePalette" => |c| if c.n(0) == 0 { 0 } else { u64::from(PALETTE) },
    "SelectPalette" => |_| u64::from(PALETTE),
    "RealizePalette" => |_| 0,
    "SetPaletteEntries" => |c| u64::from(c.n(2)),
    // One program at a time: it starts no other, and there is none to ask.
    "CreateProcessW" => not_here,
    // (no wire to another device, no queue to another program, no icon
    // beside the clock: said as documented)
    "SetCommMask" => not_here,
    "WaitCommEvent" => not_here,
    "CreateMsgQueue" => not_here,
    "Shell_NotifyIcon" => |_| 1,
    "GetCursor" => |_| 0,
    "GetKeyboardLayout" => |_| 0x0409_0409,
    "LoadKeyboardLayoutW" => |_| 0x0409_0409,
    "GetKeyboardLayoutNameW" => |c| {
        let name: alloc::vec::Vec<u16> = "00000409".encode_utf16().collect();
        c.put_wide(c.n(0), 9, &name);
        1
    },
    // (a key's letter; its place on a board it hasn't: itself)
    "MapVirtualKeyW" => |c| match (c.n(0), c.n(1)) {
        (k, 0 | 1) => k.into(),
        (k @ (0x30..=0x39 | 0x41..=0x5A | 0x20 | 0x0D | 0x1B | 0x08 | 0x09), 2) => k.into(),
        _ => 0,
    },
    "EnumDisplaySettings" => display,
    "CharNextW" => |c| u64::from(c.n(0) + if c.half(c.n(0)) == 0 { 0 } else { 2 }),
    "CompareStringW" => compare,
    "OpenProcess" => not_here,
    "GetExitCodeProcess" => not_here,
    "RemoveDirectoryW" => not_here,
    // (its own memory is all there is to read)
    "ReadProcessMemory" => |c| {
        c.m.copy(c.n(2), c.n(1), c.n(3));
        c.put(c.n(4), &[c.n(3)]);
        1
    },
    "InterlockedTestExchange" => |c| {
        let was = c.word(c.n(0));
        if was == c.n(1) {
            c.put(c.n(0), &[c.n(2)]);
        }
        u64::from(was)
    },
    "waveOutGetErrorText" => |c| { c.put_wide(c.n(1), c.n(2) as usize, &[]); 0 },
    // (a window here has no edge and no title of its own: its inside is it)
    "AdjustWindowRectEx" => |_| 1,
    "FormatMessageW" => not_here,
    "GetFileTime" => not_here,
    "TerminateThread" => not_here,
    // An end nothing of the program's catches: its own code, or C++'s.
    "ThreadExceptionExit" => |c| c.m.exit(c.n(0)),
    "?uncaught_exception@std@@YA_NXZ" => |_| 0,
    "?_set_new_handler@@YAP6AHI@ZP6AHI@Z@Z" => |_| 0,
    "?set_new_handler@@YAP6AXXZP6AXXZ@Z" => |_| 0,
    "?_set_new_mode@@YAHH@Z" => |_| 0,
    "?set_terminate@std@@YAP6AXXZP6AXXZ@Z" => |_| 0,
    "?set_unexpected@std@@YAP6AXXZP6AXXZ@Z" => |_| 0,
});

/// `ole32`: begun and ended as asked; no component is here, which a program
/// that looks for one is told as Windows tells it.
pub mod ole {
    use super::super::{Sys, library};

    const NOT_REGISTERED: u64 = 0x8004_0154;

    library!(small rp_ce_api::Dll::Ole32, LIST, FUNS, 0, {
        "CoInitializeEx" => |_| 0,
        "CoUninitialize" => |_| 0,
        "CoFreeUnusedLibraries" => |_| 0,
        "CoCreateGuid" => |c| {
            // (version 4's marks; from the clock, one number after another)
            let mut x = c.m.system(Sys::Clock, [0; 4]) ^ c.n(0).rotate_left(16) | 1;
            let mut w = [0u32; 4].map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x
            });
            w[1] = w[1] & 0x0FFF_FFFF | 0x4000_0000;
            w[2] = w[2] & !0xC0 | 0x80;
            c.put(c.n(0), &w);
            0
        },
        "CoCreateInstance" => |c| {
            c.put(c.n(4), &[0]);
            NOT_REGISTERED
        },
        "CoTaskMemAlloc" => |c| u64::from(c.m.system(Sys::Malloc, [c.n(0), 0, 0, 0])),
        "CoTaskMemFree" => |c| u64::from(c.m.system(Sys::Free, [c.n(0), 0, 0, 0])),
    });
}

/// `note_prj`: a file to open or save under. Nothing to choose with is here
/// yet: answered as if the person had tapped Cancel.
pub mod note {
    use super::super::library;

    library!(small rp_ce_api::Dll::NotePrj, LIST, FUNS, 0, {
        "#7" => |_| 0,
        "#8" => |_| 0,
        // (no card: what a program saves goes to its own folder)
        "FindFirstFlashCard" => |_| u32::MAX.into(),
        "FindNextFlashCard" => |_| 0,
    });
}

/// The clock a game asks for by its finer name: a millisecond's steps, as
/// the other one has.
pub mod timer {
    use super::super::{Cx, Sys, library};

    /// `TIMERR_NOCANDO`.
    const CANNOT: u64 = 97;

    /// `timeGetDevCaps`: from one millisecond to a million.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn caps(cx: &Cx<'_>) -> u64 {
        if cx.n(0) == 0 || cx.n(1) < 8 {
            return CANNOT;
        }
        cx.put(cx.n(0), &[1, 1_000_000]);
        0
    }

    library!(small rp_ce_api::Dll::Mmtimer, LIST, FUNS, 0, {
        "timeGetTime" => |c| u64::from(c.m.system(Sys::Clock, [0; 4])),
        "timeBeginPeriod" => |c| if c.n(0) == 0 { CANNOT } else { 0 },
        "timeEndPeriod" => |c| if c.n(0) == 0 { CANNOT } else { 0 },
        "timeGetDevCaps" => caps,
        // (`timeSetEvent` and `timeKillEvent`: rp_hal_ce::MMTIMER)
    });
}

#[cfg(test)]
mod tests {
    use std::boxed::Box;
    use std::vec::Vec;

    use super::super::Machine;
    use super::super::pretend::Pretend;
    use super::*;

    #[test]
    fn a_palette_is_made_chosen_and_thrown_away() {
        let p = Pretend::new();
        let made = p.core("CreatePalette", &[p.room(8)]);
        assert_ne!(made, 0);
        assert_eq!(p.core("SelectPalette", &[1, made, 0]), made);
        assert_eq!(p.core("SetPaletteEntries", &[made, 0, 256, 0]), 256);
        assert_eq!(p.core("DeleteObject", &[made]), 1);
        assert_eq!(p.core("CreatePalette", &[0]), 0);
    }

    #[test]
    fn two_strings_are_put_in_order_and_the_screen_is_told() {
        let p = Pretend::new();
        let (a, b) = (p.wide("Doom"), p.wide("doom II"));
        let ask = |how, n, m| p.core("CompareStringW", &[0x400, how, a, n, b, m]);
        assert_eq!((ask(0, u32::MAX, u32::MAX), ask(1, 4, 4)), (1, 2));
        assert_eq!((ask(1, 4, 3), ask(1, 4, u32::MAX)), (3, 1));
        let to = p.room(192);
        assert_eq!(p.core("EnumDisplaySettings", &[0, 0, to]), 1);
        assert_eq!(Cx::new(&p, 0).words::<3>(to + 168), [16, 240, 320]);
        assert_eq!(p.core("EnumDisplaySettings", &[0, 1, to]), 0);
    }

    #[test]
    fn a_word_is_changed_only_from_what_was_expected() {
        let p = Pretend::new();
        let at = p.room(4);
        p.write_words(at, &[5]);
        assert_eq!(p.core("InterlockedTestExchange", &[at, 4, 9]), 5);
        assert_eq!(p.word(at), 5);
        assert_eq!(p.core("InterlockedTestExchange", &[at, 5, 9]), 5);
        assert_eq!(p.word(at), 9);
    }

    #[test]
    fn a_page_s_rights_are_said_to_be_changed() {
        let p = Pretend::new();
        let to = p.room(28);
        assert_eq!(p.core("VirtualProtect", &[0x10_1000, 1, 2, to]), 1);
        assert_eq!(p.word(to), 0x40);
    }

    #[test]
    fn the_battery_and_the_keyboard_are_told_as_documented() {
        let p = Pretend::new();
        let to = p.room(64);
        assert_eq!(p.core("GetSystemPowerStatusEx", &[to, 0]), 1);
        let mut b = [0; 24];
        p.read(to, &mut b);
        // plugged in, how full; the spare's: not known
        assert_eq!([b[0], b[1], b[2], b[13], b[14]], [255; 5]);
        assert_eq!(p.word(to + 24), 0, "no more than its room");
        assert_eq!(p.core("GetSystemPowerStatusEx2", &[to, 56, 0]), 56);
        assert_eq!(p.core("GetSystemPowerStatusEx2", &[to, 8, 0]), 0);
        p.write_words(to, &[48]);
        assert_eq!(p.ask(Dll::Aygshell, "SHSipInfo", &[225, 0, to, 0]), 1);
        let got = Cx::new(&p, 0).words::<10>(to);
        assert_eq!(got, [48, 2, 0, 0, 240, 320, 0, 320, 240, 320]);
        let (name, flags) = (p.room(16), p.room(4));
        assert_eq!(p.core("GetSystemPowerState", &[name, 8, flags]), 0);
        assert_eq!(Cx::new(&p, 0).wide(name), [0x6F, 0x6E]);
    }

    #[test]
    fn long_numbers_keep_their_sign() {
        let p = Pretend::new();
        let two = |n: i64| [n as u32, (n >> 32) as u32];
        for (a, b) in [(-7, 3), (7, -3), (i64::MIN, -1), (1 << 40, 1000), (5, 0)] {
            let ([a0, a1], [b0, b1]) = (two(a), two(b));
            let got = p.ask(Dll::Coredll, "__rt_srem64by64", &[a0, a1, b0, b1]);
            assert_eq!(got as i64, a.checked_rem(b).unwrap_or(0), "{a} {b}");
        }
        for by in [0, 1, 31, 32, 63, 64, 200] {
            let [a0, a1] = two(-5 << 40);
            let got = p.ask(Dll::Coredll, "__rt_srsh", &[a0, a1, by]);
            assert_eq!(got as i64, (-5_i64 << 40) >> by.min(63), "{by}");
        }
    }

    #[test]
    fn a_row_is_made_from_its_first_and_ended_from_its_last() {
        let mut p = Pretend::new();
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let s = seen.clone();
        p.script = Box::new(move |_, f, a| {
            s.borrow_mut().push((f, a[0]));
            0
        });
        p.core("??_L@YAXPAXIHP6AX0@Z1@Z", &[100, 12, 3, 1, 2]);
        p.core("??_M@YAXPAXIHP6AX0@Z@Z", &[100, 12, 3, 2]);
        let want = [(1, 100), (1, 112), (1, 124), (2, 124), (2, 112), (2, 100)];
        assert_eq!(*seen.borrow(), want);
    }

    #[test]
    fn a_locale_is_told_as_words_numbers_or_its_length() {
        let p = Pretend::new();
        let to = p.room(64);
        let ask = |what, room| p.core("GetLocaleInfoW", &[0x400, what, to, room]);
        assert_eq!(ask(0xE, 0), 2, "its room");
        assert_eq!(ask(0x1F, 32), 7);
        let s = Cx::new(&p, 0).wide(to);
        assert_eq!(std::string::String::from_utf16(&s).unwrap(), "M/d/yy");
        // (LOCALE_NOUSEROVERRIDE too)
        assert_eq!(ask(0x8000_001F, 6), 0, "no room for its end");
        assert_eq!(p.error.get(), 122);
        assert_eq!((ask(0x2000_1004, 2), p.word(to)), (2, 1252));
        assert_eq!(ask(0x7777, 32), 0);
        assert!(LOCALE.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn the_finer_clock_is_the_clock() {
        let p = Pretend::new();
        p.clock.set(1234);
        let ask = |name, a: &[u32]| p.ask(Dll::Mmtimer, name, a) as u32;
        assert_eq!(ask("timeGetTime", &[]), 1234);
        assert_eq!(ask("timeBeginPeriod", &[1]), 0);
        let to = p.room(8);
        assert_eq!((ask("timeGetDevCaps", &[to, 8]), p.word(to)), (0, 1));
        let left = p.core("__rt_urem64by64", &[5, 1, 7, 0]);
        assert_eq!(left, ((1_u64 << 32 | 5) % 7) as u32);
        let one = p.core("CeGetRandomSeed", &[]);
        p.clock.set(1235);
        assert_ne!(p.core("CeGetRandomSeed", &[]), one);
    }
}
