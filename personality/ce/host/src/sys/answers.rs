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

use super::{Cx, Sys, library};

/// `MMSYSERR_BADDEVICEID`, `MMSYSERR_INVALHANDLE`.
const NO_DEVICE: u64 = 2;
const NO_HANDLE: u64 = 5;
/// `ERROR_NOT_SUPPORTED`.
const NOT_SUPPORTED: u32 = 50;
/// `PAGE_EXECUTE_READWRITE`: what every page of a program's is.
const ALL: u32 = 0x40;
const PAGE: u32 = 4096;

/// 0, and why.
fn not_here(cx: &Cx<'_>) -> u64 {
    cx.m.error(NOT_SUPPORTED);
    0
}

/// `VirtualProtect`: each page is written and run already.
fn protect(cx: &Cx<'_>) -> u64 {
    cx.put(cx.n(3), &[ALL]);
    1
}

/// `VirtualQuery`: the one page asked for, the program's and in use; or
/// free, where no program has any (the first 64 KB).
fn query(cx: &Cx<'_>) -> u64 {
    const LEN: u32 = 28;
    let (at, to) = (cx.n(0) & !(PAGE - 1), cx.n(1));
    if to == 0 || cx.n(2) < LEN {
        return 0;
    }
    let used = at >= 0x1_0000;
    // (where, whose, its rights at first; how long, in use, its rights now,
    // its own)
    let v = if used {
        [at, at, ALL, PAGE, 0x1000, ALL, 0x2_0000]
    } else {
        [at, 0, 0, 0x1_0000 - at, 0x1_0000, 1, 0]
    };
    cx.put(to, &v);
    LEN.into()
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
fn seed(cx: &Cx<'_>) -> u64 {
    let now = u64::from(cx.m.system(Sys::Clock, [0; 4]));
    let mut z = (now << 32 | u64::from(cx.at(0))).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ z >> 31
}

library!(Dll::Coredll, LIST, FUNS, 0, {
    "DisableThreadLibraryCalls" => |_| 1,
    "VirtualProtect" => protect,
    "VirtualQuery" => query,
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
    "FormatMessageW" => not_here,
    "GetFileTime" => not_here,
    "TerminateThread" => not_here,
    // An end nothing of the program's catches: its own code, or C++'s.
    "RaiseException" => |c| c.m.exit(c.n(0)),
    "ThreadExceptionExit" => |c| c.m.exit(c.n(0)),
    "__CxxThrowException" => |c| c.m.exit(0xE06D_7363),
});

/// The clock a game asks for by its finer name: a millisecond's steps, as
/// the other one has.
pub mod timer {
    use super::super::{Cx, Sys, library};

    /// `TIMERR_NOCANDO`.
    const CANNOT: u64 = 97;

    /// `timeGetDevCaps`: from one millisecond to a million.
    fn caps(cx: &Cx<'_>) -> u64 {
        if cx.n(0) == 0 || cx.n(1) < 8 {
            return CANNOT;
        }
        cx.put(cx.n(0), &[1, 1_000_000]);
        0
    }

    library!(rp_ce_api::Dll::Mmtimer, LIST, FUNS, 0, {
        "timeGetTime" => |c| u64::from(c.m.system(Sys::Clock, [0; 4])),
        "timeBeginPeriod" => |c| if c.n(0) == 0 { CANNOT } else { 0 },
        "timeEndPeriod" => |c| if c.n(0) == 0 { CANNOT } else { 0 },
        "timeGetDevCaps" => caps,
        // (a call back at a time: refused, as documented it may be, until
        // there is a thread for it)
        "timeSetEvent" => |c| { c.m.note("a timer's call back isn't here: refused", c.n(0)); 0 },
        "timeKillEvent" => |_| CANNOT,
    });
}

#[cfg(test)]
mod tests {
    use super::super::pretend::Pretend;
    use super::*;

    #[test]
    fn a_page_is_the_program_s_or_free() {
        let p = Pretend::new();
        let to = p.room(28);
        assert_eq!(p.core("VirtualQuery", &[0x10_1234, to, 27]), 0);
        assert_eq!(p.core("VirtualQuery", &[0x10_1234, to, 28]), 28);
        let got = Cx::new(&p, 0).words::<7>(to);
        assert_eq!(
            got,
            [0x10_1000, 0x10_1000, 0x40, 4096, 0x1000, 0x40, 0x2_0000]
        );
        assert_eq!(p.core("VirtualQuery", &[0x2010, to, 28]), 28);
        assert_eq!([p.word(to + 12), p.word(to + 16)], [0xE000, 0x1_0000]);
        assert_eq!(p.core("VirtualProtect", &[0x10_1000, 1, 2, to]), 1);
        assert_eq!(p.word(to), 0x40);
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
