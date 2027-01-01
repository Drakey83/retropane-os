//! What many Windows Mobile programs ask for beside the games' own calls,
//! added by how many of them do.
//!
//! Rule 0. The usual order is a library at a time, from its first function.
//! Here every program and installer on the PC (145 different ones) was read
//! for what it imports, and what the most of them lack comes first: the 48
//! that lacked eight functions or fewer lacked about 60 between them
//! (2026-12-30). What this device has not (a phone, a way to the web for an
//! old program yet, other programs) is said as Windows says it.

use alloc::vec::Vec;

use rp_ce_api::Dll;

use super::{Cx, Sys, library};

const BAD_PARAMETER: u32 = 87;
const TOO_SMALL: u32 = 122;
/// `ERROR_NOT_SUPPORTED`.
const NOT_SUPPORTED: u32 = 50;
/// `E_FAIL`, and `ERROR_FILE_NOT_FOUND` as one like it.
const FAILED: u64 = 0x8000_4005;
const NOT_FOUND: u64 = 0x8007_0002;

/// 0, and why.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn no(cx: &Cx<'_>) -> u64 {
    cx.m.error(NOT_SUPPORTED);
    0
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// A number, `least` digits at least.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn number(out: &mut Vec<u16>, n: u16, least: usize) {
    let mut d = [0u16; 5];
    let (mut n, mut k) = (n, 5);
    while n != 0 || 5 - k < least.min(5) {
        k -= 1;
        d[k] = 0x30 + n % 10;
        n /= 10;
    }
    out.extend(&d[k..]);
}

/// `t` (a `SYSTEMTIME`'s words) as the picture `form` has it: letters in a
/// row stand for a part, what is between two `'` for itself. `date`: a
/// date's letters, else a time's.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn said(t: [u16; 8], form: &[u16], date: bool) -> Vec<u16> {
    let [year, month, week, day, hour, minute, second, _] = t;
    let mut out = Vec::new();
    let word = |out: &mut Vec<u16>, s: &str, most: usize| {
        out.extend(s.encode_utf16().take(most));
    };
    let mut k = 0;
    while k < form.len() {
        let c = form[k];
        if c == 0x27 {
            k += 1;
            while k < form.len() && form[k] != 0x27 {
                out.push(form[k]);
                k += 1;
            }
            k += 1;
            continue;
        }
        let n = form[k..].iter().take_while(|&&d| d == c).count();
        k += n;
        match (c as u8, date) {
            _ if c > 0x7F => out.extend(core::iter::repeat_n(c, n)),
            (b'd', true) if n >= 3 => {
                let s = DAYS[usize::from(week) % 7];
                word(&mut out, s, if n == 3 { 3 } else { 9 });
            }
            (b'd', true) => number(&mut out, day, n),
            (b'M', true) if n >= 3 => {
                let s = MONTHS[usize::from(month.wrapping_sub(1)) % 12];
                word(&mut out, s, if n == 3 { 3 } else { 9 });
            }
            (b'M', true) => number(&mut out, month, n),
            (b'y', true) if n <= 2 => number(&mut out, year % 100, n),
            (b'y', true) => number(&mut out, year, 4),
            // (an era: none is written in this country)
            (b'g', true) => {}
            (b'h', false) => number(&mut out, (hour + 11) % 12 + 1, n.min(2)),
            (b'H', false) => number(&mut out, hour, n.min(2)),
            (b'm', false) => number(&mut out, minute, n.min(2)),
            (b's', false) => number(&mut out, second, n.min(2)),
            (b't', false) => {
                let s = if hour < 12 { "AM" } else { "PM" };
                word(&mut out, s, n.min(2));
            }
            _ => out.extend(core::iter::repeat_n(c, n)),
        }
    }
    out
}

/// `GetDateFormatW` and `GetTimeFormatW`: a language, how, when (0: now), a
/// picture of it (0: the usual one), where to, its room (0: how much).
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn when(cx: &Cx<'_>, date: bool) -> u64 {
    const LONG: u32 = 2;
    const NO_SECONDS: u32 = 2;
    const NO_MINUTES: u32 = 1;
    const NO_MARK: u32 = 4;
    const ALL_DAY: u32 = 8;
    let how = cx.n(1);
    let mut at = cx.n(2);
    let own = if at == 0 { cx.alloc(16) } else { 0 };
    if at == 0 {
        if own == 0 {
            return 0;
        }
        cx.m.system(Sys::LocalTime, [own, 0, 0, 0]);
        at = own;
    }
    let mut t: [u16; 8] = core::array::from_fn(|k| cx.half(at + 2 * k as u32));
    if own != 0 {
        cx.free(own);
    }
    let there = if date {
        // (its day of the week is worked out, whatever it says)
        let day = super::clock::week_day(t);
        day.is_some_and(|d| {
            t[2] = d;
            true
        })
    } else {
        t[4] < 24 && t[5] < 60 && t[6] < 60
    };
    if !there {
        cx.m.error(BAD_PARAMETER);
        return 0;
    }
    let form: Vec<u16> = if cx.n(3) != 0 {
        cx.wide(cx.n(3))
    } else {
        let s = match (date, how) {
            (true, h) if h & LONG != 0 => "dddd, MMMM dd, yyyy",
            (true, _) => "M/d/yy",
            (_, h) => match (h & ALL_DAY != 0, h & NO_MINUTES != 0, h & NO_SECONDS != 0) {
                (false, true, _) => "h",
                (false, _, true) => "h:mm",
                (false, ..) => "h:mm:ss",
                (_, true, _) => "H",
                (_, _, true) => "H:mm",
                _ => "H:mm:ss",
            },
        };
        let mark = if !date && how & (NO_MARK | ALL_DAY) == 0 {
            " tt"
        } else {
            ""
        };
        s.bytes().chain(mark.bytes()).map(u16::from).collect()
    };
    let s = said(t, &form, date);
    let (to, room) = (cx.n(4), cx.n(5) as usize);
    if room != 0 {
        if room <= s.len() {
            cx.m.error(TOO_SMALL);
            return 0;
        }
        cx.put_wide(to, room, &s);
    }
    s.len() as u64 + 1
}

/// `GetFileAttributesExW`: a name, 0, where its size and times go: the first
/// nine words of what a search for it finds.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn about_file(cx: &Cx<'_>) -> u64 {
    const ROOM: u32 = 600;
    const NONE: u32 = u32::MAX;
    let name = cx.wide(cx.n(0));
    // (one file's own name: `*` and `?` would find another)
    if cx.n(1) != 0 || cx.n(2) == 0 || name.iter().any(|&c| c == 0x2A || c == 0x3F) {
        cx.m.error(BAD_PARAMETER);
        return 0;
    }
    let found = cx.alloc(ROOM);
    if found == 0 {
        return 0;
    }
    let h = cx.m.system(Sys::FindFirst, [cx.n(0), found, 0, 0]);
    let there = h != NONE && h != 0;
    if there {
        cx.m.system(Sys::FindClose, [h, 0, 0, 0]);
        cx.put(cx.n(2), &cx.words::<9>(found));
    }
    cx.free(found);
    u64::from(there)
}

/// `CharLowerBuffW` and `CharUpperBuffW`: letters and how many.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn case(cx: &Cx<'_>, to: Sys) -> u64 {
    let (at, n) = (cx.n(0), cx.n(1));
    for k in 0..n {
        let c = cx.half(at + 2 * k);
        let c = cx.m.system(to, [c.into(), 0, 0, 0]) as u16;
        cx.m.write(at + 2 * k, &c.to_le_bytes());
    }
    n.into()
}

/// `StringCchCopyW` and `StringCchCatW` (`after`): where to, its room in
/// letters, what.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn string(cx: &Cx<'_>, after: bool) -> u64 {
    const MOST: u32 = 0x7FFF_FFFF;
    const INVALID: u64 = 0x8007_0057;
    const NO_ROOM: u64 = 0x8007_007A;
    let (to, room, s) = (cx.n(0), cx.n(1), cx.wide(cx.n(2)));
    if room == 0 || room > MOST || to == 0 {
        return INVALID;
    }
    let had = if after {
        match (0..room).find(|&k| cx.half(to + 2 * k) == 0) {
            Some(k) => k,
            None => return INVALID,
        }
    } else {
        0
    };
    let left = (room - had) as usize;
    let went = cx.put_wide(to + 2 * had, left, &s);
    if went < s.len() { NO_ROOM } else { 0 }
}

/// `GetDeviceUniqueID`: the program's own secret, its length, 1, where to,
/// its room's place. Twenty bytes that are the same for one program each
/// time and nothing of the device's: Windows Mobile's follow a person from
/// program to program of one maker's.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn unique(cx: &Cx<'_>) -> u64 {
    const LEN: u32 = 20;
    const MORE: u64 = 0x8007_007A;
    const INVALID: u64 = 0x8007_0057;
    let (data, n, version, to, room) = (cx.n(0), cx.n(1), cx.n(2), cx.n(3), cx.n(4));
    if data == 0 || !(8..=4096).contains(&n) || version != 1 || room == 0 {
        return INVALID;
    }
    let has = cx.word(room);
    cx.put(room, &[LEN]);
    if to == 0 || has < LEN {
        return MORE;
    }
    let mut h = 0xCBF2_9CE4_8422_2325_u64;
    for k in 0..n {
        h = (h ^ u64::from(cx.byte(data + k))).wrapping_mul(0x0100_0000_01B3);
    }
    for k in 0..LEN / 4 {
        h = (h ^ h >> 29).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        cx.put(to + 4 * k, &[(h >> 32) as u32]);
    }
    0
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "GetTimeFormatW" => |c| when(c, false),
    "GetDateFormatW" => |c| when(c, true),
    "GetFileAttributesExW" => about_file,
    "CharLowerBuffW" => |c| case(c, Sys::Lower),
    "CharUpperBuffW" => |c| case(c, Sys::Upper),
    "StringCchCopyW" => |c| string(c, false),
    "StringCchCatW" => |c| string(c, true),
    "GetDeviceUniqueID" => unique,
    "_rotl" => |c| u64::from(c.n(0).rotate_left(c.n(1) & 31)),
    // (binary, as every file here is)
    "_setmode" => |_| 0x8000,
    "GetACP" => |_| 1252,
    "GetSystemDefaultLCID" => |_| 0x409,
    "IsDBCSLeadByte" => |_| 0,
    "wprintf" => |_| 0,
    "NKDbgPrintfW" => |_| 0,
    // No queue to another program, and no word of the battery through one.
    "ReadMsgQueue" => no,
    "WriteMsgQueue" => no,
    "CloseMsgQueue" => no,
    "RequestPowerNotifications" => no,
    "StopPowerNotifications" => |_| 0,
    // (it has the processor and the screen to itself already)
    "SetPowerRequirement" => |_| 1,
    "ReleasePowerRequirement" => |_| 0,
    "PowerPolicyNotify" => |_| 1,
    "CeSetThreadQuantum" => |_| 1,
    // The keyboard on the glass is not a program's.
    "SipSetInfo" => |_| 1,
    "SipShowIM" => |_| 1,
    "HideCaret" => |_| 1,
    "ShowCaret" => |_| 1,
    // One program, and it is this one.
    "GetProcessIndexFromID" => |_| 1,
    "GetProcessIDFromIndex" => |_| super::clock::PROGRAM.into(),
    "SetProcPermissions" => |_| u32::MAX.into(),
    // No driver, wire, lamp or service of a program's.
    "RegisterDevice" => no,
    "DeregisterDevice" => no,
    "ActivateDeviceEx" => no,
    "DeactivateDevice" => no,
    "DeviceIoControl" => no,
    "SetCommState" => no,
    "GetCommState" => no,
    "SetCommTimeouts" => no,
    "NLedGetDeviceInfo" => no,
    "NLedSetDevice" => no,
    "GetServiceHandle" => |c| { no(c); u32::MAX.into() },
    "EnumDisplayDevices" => |_| 0,
    // (what a file says of its version isn't read: "it says nothing")
    "GetFileVersionInfoSizeW" => |c| { c.put(c.n(1), &[0]); no(c) },
    "GetFileVersionInfoW" => no,
    "VerQueryValueW" => |_| 0,
    "SHCreateShortcut" => no,
    "SHGetShortcutTarget" => no,
    "DestroyAcceleratorTable" => |_| 1,
    "ImmAssociateContext" => |_| 0,
    "ImmNotifyIME" => |_| 0,
    "CryptAcquireContextW" => no,
    "CryptReleaseContext" => |_| 1,
    // (`LINEERR_OPERATIONFAILED`: no telephone)
    "lineInitializeEx" => |_| 0x8000_0048,
    "lineShutdown" => |_| 0,
});

/// The shell's.
pub mod shell {
    use super::super::library;
    use super::{FAILED, NOT_FOUND};

    /// `HRESULT` for "not supported".
    const NOT_HERE: u64 = 0x8007_0032;

    library!(small rp_ce_api::Dll::Aygshell, LIST, FUNS, 0, {
        // The device's own list of what goes on (its battery, its calls, its
        // appointments) isn't a program's.
        "RegistryGetDWORD" => |_| NOT_FOUND,
        "RegistryGetString" => |_| NOT_FOUND,
        "RegistrySetDWORD" => |_| NOT_HERE,
        "RegistrySetString" => |_| NOT_HERE,
        "RegistryDeleteValue" => |_| NOT_FOUND,
        "RegistryNotifyCallback" => |_| NOT_HERE,
        "RegistryNotifyWindow" => |_| NOT_HERE,
        "RegistryBatchNotification" => |_| NOT_HERE,
        "RegistryCloseNotification" => |_| 0,
        "SHSendBackToFocusWindow" => |_| 0,
        "SHSetNavBarText" => |_| 1,
        "SHSetInputContext" => |_| 0,
        "SHHandleSipChange" => |_| 1,
        "SHChangeNotifyRegister" => |_| 0,
        "SHChangeNotifyDeregister" => |_| 1,
        "SHChangeNotifyFree" => |_| 0,
        "SHNotificationAdd" => |_| u64::from(super::NOT_SUPPORTED),
        "SHNotificationRemove" => |_| u64::from(super::NOT_SUPPORTED),
        "SHCameraCapture" => |_| FAILED,
        "DMProcessConfigXML" => |_| FAILED,
        "GetOpenFileNameEx" => |_| 0,
        "ExitWindowsEx" => |_| 0,
    });
}

/// The common controls: a program may say which it will use.
pub mod bars {
    use super::super::library;

    library!(small rp_ce_api::Dll::Commctrl, LIST, FUNS, 0, {
        "InitCommonControlsEx" => |_| 1,
    });
}

/// The web, which an old program has no way to yet: it is told what it is
/// told with no connection.
pub mod web {
    use super::super::{Cx, library};

    /// `ERROR_INTERNET_CANNOT_CONNECT`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn away(cx: &Cx<'_>) -> u64 {
        cx.m.error(12_029);
        0
    }

    library!(small rp_ce_api::Dll::Wininet, LIST, FUNS, 0, {
        "InternetOpenW" => away,
        "InternetOpenA" => away,
        "InternetConnectW" => away,
        "InternetOpenUrlW" => away,
        "HttpOpenRequestW" => away,
        "HttpSendRequestW" => away,
        "HttpSendRequestExW" => away,
        "HttpSendRequestExA" => away,
        "HttpEndRequestW" => away,
        "HttpAddRequestHeadersW" => away,
        "HttpQueryInfoW" => away,
        "HttpQueryInfoA" => away,
        "InternetReadFile" => away,
        "InternetWriteFile" => away,
        "InternetSetFilePointer" => |c| { away(c); u32::MAX.into() },
        "InternetQueryDataAvailable" => away,
        "InternetCloseHandle" => away,
        "InternetQueryOptionW" => away,
        "InternetSetOptionW" => away,
        "InternetSetStatusCallback" => |_| 0,
        "InternetSetStatusCallbackW" => |_| 0,
        "InternetSetCookieW" => away,
        "InternetSetCookieA" => away,
        "InternetGetCookieW" => away,
    });
}

/// `cellcore`, which programs ask by number: the connection manager's calls
/// answer with an `HRESULT`, the telephone's with a negative number, and
/// this one is a "no" in both. Which number is which isn't published.
pub mod phone {
    use super::super::library;
    use super::FAILED;

    library!(small rp_ce_api::Dll::Cellcore, LIST, FUNS, 0, {
        "#45" => |_| FAILED,
        "#47" => |_| FAILED,
        "#120" => |_| FAILED,
        "#121" => |_| FAILED,
        "#122" => |_| FAILED,
        "#123" => |_| FAILED,
        "#124" => |_| FAILED,
        "#125" => |_| FAILED,
        "#128" => |_| FAILED,
        "#129" => |_| FAILED,
        "#130" => |_| FAILED,
        "#131" => |_| FAILED,
        "#132" => |_| FAILED,
    });
}

/// Files off the web: the same.
pub mod urls {
    use super::super::library;
    use super::FAILED;

    library!(small rp_ce_api::Dll::Urlmon, LIST, FUNS, 0, {
        "URLDownloadToCacheFileW" => |_| FAILED,
        "URLDownloadToFileW" => |_| FAILED,
        "ObtainUserAgentString" => |_| FAILED,
        "CreateURLMoniker" => |c| { c.put(c.n(2), &[0]); FAILED },
    });
}

/// The network's addresses: there are none.
pub mod net {
    use super::super::library;

    /// `ERROR_NO_DATA`.
    const NONE: u64 = 232;

    library!(small rp_ce_api::Dll::Iphlpapi, LIST, FUNS, 0, {
        "GetAdaptersInfo" => |_| NONE,
        "GetInterfaceInfo" => |_| NONE,
        "GetIpAddrTable" => |_| NONE,
        "GetNetworkParams" => |_| NONE,
        "IpRenewAddress" => |_| u64::from(super::NOT_SUPPORTED),
        "IcmpCreateFile" => |c| { super::no(c); u32::MAX.into() },
        "IcmpSendEcho" => super::no,
        "IcmpCloseHandle" => |_| 1,
    });
}

/// The other programs that run: a program isn't told of any.
pub mod others {
    use super::super::library;
    use super::no;

    library!(small rp_ce_api::Dll::Toolhelp, LIST, FUNS, 0, {
        "CreateToolhelp32Snapshot" => |c| { no(c); u32::MAX.into() },
        "CloseToolhelp32Snapshot" => |_| 1,
        "Process32First" => no,
        "Process32Next" => no,
        "Heap32First" => no,
        "Heap32Next" => no,
        "Heap32ListFirst" => no,
        "Heap32ListNext" => no,
    });
}

/// Components' strings: letters with their length before them, which
/// programs use for themselves too.
pub mod strings {
    use super::super::{Cx, Sys, library};

    /// The most bytes one has here.
    const MOST: u32 = 16 << 20;

    /// `n` bytes from `at` (0: none yet), with their length and an end.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn make(cx: &Cx<'_>, at: u32, n: u32) -> u64 {
        if n > MOST {
            return 0;
        }
        let to = cx.alloc(n + 6);
        if to == 0 {
            return 0;
        }
        cx.put(to, &[n]);
        if at != 0 {
            cx.m.copy(to + 4, at, n);
        }
        cx.m.write(to + 4 + n, &[0, 0]);
        u64::from(to + 4)
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn end(cx: &Cx<'_>, s: u32) {
        if s != 0 {
            cx.free(s - 4);
        }
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn len(cx: &Cx<'_>, s: u32) -> u32 {
        if s == 0 { 0 } else { cx.word(s - 4) }
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn of_letters(cx: &Cx<'_>, at: u32) -> u64 {
        if at == 0 {
            return 0;
        }
        let n = cx.wide(at).len() as u32;
        make(cx, at, 2 * n)
    }

    /// `VariantClear`: a value's kind, then at its eighth byte what it is.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn clear(cx: &Cx<'_>) -> u64 {
        const STRING: u16 = 8;
        const DISPATCH: u16 = 9;
        const UNKNOWN: u16 = 13;
        const BY_PLACE: u16 = 0x4000;
        const INVALID: u64 = 0x8007_0057;
        let at = cx.n(0);
        if at == 0 {
            return INVALID;
        }
        let (kind, v) = (cx.half(at), cx.word(at + 8));
        match kind {
            STRING => end(cx, v),
            DISPATCH | UNKNOWN if v != 0 => {
                // (`Release`, the third of every component's functions)
                let f = cx.word(cx.word(v) + 8);
                cx.m.call(f, [v, 0, 0, 0]);
            }
            // (a row of values, which nothing here makes)
            k if k & BY_PLACE == 0 && k >= 0x2000 => return super::FAILED,
            _ => {}
        }
        cx.m.write(at, &[0, 0]);
        0
    }

    library!(small rp_ce_api::Dll::Oleaut32, LIST, FUNS, 0, {
        "SysAllocString" => |c| of_letters(c, c.n(0)),
        "SysAllocStringLen" => |c| make(c, c.n(0), c.n(1).saturating_mul(2)),
        "SysAllocStringByteLen" => |c| make(c, c.n(0), c.n(1)),
        "SysReAllocStringLen" => |c| {
            let new = make(c, c.n(1), c.n(2).saturating_mul(2));
            if new != 0 {
                end(c, c.word(c.n(0)));
                c.put(c.n(0), &[new as u32]);
            }
            u64::from(new != 0)
        },
        "SysFreeString" => |c| { end(c, c.n(0)); 0 },
        "SysStringLen" => |c| u64::from(len(c, c.n(0)) / 2),
        "SysStringByteLen" => |c| u64::from(len(c, c.n(0))),
        "VariantInit" => |c| { c.m.system(Sys::Set, [c.n(0), 0, 16, 0]); 0 },
        "VariantClear" => clear,
    });
}

#[cfg(test)]
mod tests {
    use std::string::String;

    use super::super::Machine;
    use super::super::pretend::Pretend;
    use super::*;

    fn asked(p: &Pretend, what: &str, how: u32, t: [u16; 8], form: &str) -> String {
        let at = p.room(16);
        let b: Vec<u8> = t.iter().flat_map(|w| w.to_le_bytes()).collect();
        p.write(at, &b);
        let form = if form.is_empty() { 0 } else { p.wide(form) };
        let to = p.room(160);
        let need = p.core(what, &[0x409, how, at, form, 0, 0]);
        assert_eq!(p.core(what, &[0x409, how, at, form, to, 80]), need);
        let s = Cx::new(p, 0).wide(to);
        assert_eq!(s.len() as u32 + 1, need);
        assert_eq!(p.core(what, &[0x409, how, at, form, to, need - 1]), 0);
        String::from_utf16(&s).unwrap()
    }

    #[test]
    fn a_day_and_an_hour_are_written_as_asked() {
        let p = Pretend::new();
        // (its day of the week said wrong: worked out)
        let t = [2026, 12, 0, 30, 14, 5, 9, 0];
        let date = |how, form| asked(&p, "GetDateFormatW", how, t, form);
        assert_eq!(date(0, ""), "12/30/26");
        assert_eq!(date(2, ""), "Wednesday, December 30, 2026");
        assert_eq!(
            date(0, "ddd',' MMM dd yyyy 'at sea'"),
            "Wed, Dec 30 2026 at sea"
        );
        let time = |how, form| asked(&p, "GetTimeFormatW", how, t, form);
        assert_eq!(time(0, ""), "2:05:09 PM");
        assert_eq!(
            (time(2, ""), time(2 | 8, "")),
            ("2:05 PM".into(), "14:05".into())
        );
        assert_eq!(time(0, "HH.mm.ss t"), "14.05.09 P");
        let night = [2026, 1, 0, 1, 0, 0, 0, 0];
        assert_eq!(
            asked(&p, "GetTimeFormatW", 0, night, "hh:mm tt"),
            "12:00 AM"
        );
        // a day there isn't
        let at = p.room(16);
        assert_eq!(p.core("GetDateFormatW", &[0x409, 0, at, 0, 0, 0]), 0);
        // now
        assert_ne!(p.core("GetTimeFormatW", &[0x409, 0, 0, 0, 0, 0]), 0);
    }

    #[test]
    fn a_component_s_string_has_its_length_and_its_end() {
        let p = Pretend::new();
        let ask = |f, a: &[u32]| p.ask(Dll::Oleaut32, f, a) as u32;
        let s = ask("SysAllocString", &[p.wide("RetroPane")]);
        assert_eq!(
            (ask("SysStringLen", &[s]), ask("SysStringByteLen", &[s])),
            (9, 18)
        );
        assert_eq!(Cx::new(&p, 0).wide(s).len(), 9);
        assert_eq!(ask("SysAllocString", &[0]), 0);
        assert_eq!(ask("SysStringLen", &[0]), 0);
        let v = p.room(16);
        ask("VariantInit", &[v]);
        p.write(v, &[8, 0]);
        p.write(v + 8, &s.to_le_bytes());
        assert_eq!((ask("VariantClear", &[v]), p.word(v)), (0, 0));
        assert_eq!(ask("SysAllocStringLen", &[0, u32::MAX]), 0, "too long");
    }

    #[test]
    fn a_string_stays_in_its_room() {
        let p = Pretend::new();
        let to = p.room(16);
        let (a, b) = (p.wide("Pocket"), p.wide("PC"));
        assert_eq!(p.core("StringCchCopyW", &[to, 7, a]), 0);
        assert_eq!(p.core("StringCchCatW", &[to, 8, b]), 0x8007_007A);
        assert_eq!(Cx::new(&p, 0).wide(to).len(), 7, "cut, and ended");
        assert_eq!(p.core("StringCchCopyW", &[to, 0, a]), 0x8007_0057);
    }

    #[test]
    fn a_program_s_number_is_its_own_and_not_the_device_s() {
        let p = Pretend::new();
        let (a, b) = (p.put(b"one maker"), p.put(b"another's"));
        let (to, room) = (p.room(20), p.room(4));
        let get = |data: u32| {
            p.write(room, &20u32.to_le_bytes());
            assert_eq!(p.core("GetDeviceUniqueID", &[data, 9, 1, to, room]), 0);
            Cx::new(&p, 0).words::<5>(to)
        };
        let one = get(a);
        assert_eq!(get(a), one);
        assert_ne!(get(b), one);
        p.write(room, &4u32.to_le_bytes());
        assert_eq!(
            p.core("GetDeviceUniqueID", &[a, 9, 1, to, room]),
            0x8007_007A
        );
        assert_eq!(p.word(room), 20);
    }

    #[test]
    fn what_is_not_here_is_said() {
        let p = Pretend::new();
        assert_eq!(p.ask(Dll::Wininet, "InternetOpenW", &[0; 5]), 0);
        assert_eq!(p.error.get(), 12_029);
        assert_eq!(p.ask(Dll::Cellcore, "#122", &[0; 4]), FAILED);
        assert_eq!(
            p.ask(Dll::Toolhelp, "CreateToolhelp32Snapshot", &[2, 0]) as u32,
            u32::MAX
        );
    }
}
