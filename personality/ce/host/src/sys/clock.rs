//! The clock's times, and what a program asks of the device that needs no
//! more than a true answer.
//!
//! Rule 0. Windows Mobile walks its calendar a year and a month at a time;
//! here a date is a day's number and back by a few divisions, the same for
//! every year. The device keeps local time alone, so the zone is given as
//! UTC's own: a program that adds the zone gets the time on the glass.

use rp_ce_api::Dll;

use super::{Cx, Sys, library};

/// `ERROR_FILE_NOT_FOUND`.
const NOT_FOUND: u32 = 2;
/// A day in the 100 ns a `FILETIME` counts.
const DAY: u64 = 864_000_000_000;
/// From the day this file counts from (0000-03-01) to 1601-01-01.
const TO_1601: u32 = 584_694;

/// The number of a day since 0000-03-01: a year starting in March ends with
/// its leap day.
const fn day_number(y: u32, m: u32, d: u32) -> u32 {
    let y = y - (m <= 2) as u32;
    let m = (m + 9) % 12;
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1
}

/// That day's year, month and day.
const fn date(n: u32) -> (u32, u32, u32) {
    let (era, of_era) = (n / 146_097, n % 146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let y = year + 400 * era + (month <= 2) as u32;
    (y, month, of_year - (153 * m + 2) / 5 + 1)
}

/// A `SYSTEMTIME`'s `FILETIME`; none for a day or an hour there isn't.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn file_time(t: [u16; 8]) -> Option<u64> {
    let [y, m, _, d, h, min, s, ms] = t.map(u32::from);
    let there = (1601..=30_827).contains(&y) && (1..=12).contains(&m) && d >= 1;
    if !there || h > 23 || min > 59 || s > 59 || ms > 999 {
        return None;
    }
    let n = day_number(y, m, d);
    (date(n) == (y, m, d)).then(|| {
        let of_day = ((h * 60 + min) * 60 + s) * 1_000 + ms;
        u64::from(n - TO_1601) * DAY + u64::from(of_day) * 10_000
    })
}

/// A `FILETIME`'s `SYSTEMTIME`; none past what one can say.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn system_time(t: u64) -> Option<[u16; 8]> {
    let days = u32::try_from(t / DAY).ok()?;
    let (y, m, d) = date(days.checked_add(TO_1601)?);
    let ms = u32::try_from(t % DAY / 10_000).ok()?;
    let s = ms / 1_000;
    Some([
        u16::try_from(y).ok().filter(|&y| y <= 30_827)?,
        m as u16,
        // (1601-01-01 was a Monday)
        ((days + 1) % 7) as u16,
        d as u16,
        (s / 3_600) as u16,
        (s / 60 % 60) as u16,
        (s % 60) as u16,
        (ms % 1_000) as u16,
    ])
}

/// The day of the week (0: Sunday) of a `SYSTEMTIME`'s date; none for a day
/// there isn't.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub(super) fn week_day([y, m, _, d, ..]: [u16; 8]) -> Option<u16> {
    let t = system_time(file_time([y, m, 0, d, 0, 0, 0, 0])?)?;
    Some(t[2])
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn to_file_time(cx: &Cx<'_>) -> u64 {
    let t = core::array::from_fn(|k| cx.half(cx.n(0) + 2 * k as u32));
    file_time(t).map_or(0, |t| {
        cx.put(cx.n(1), &[t as u32, (t >> 32) as u32]);
        1
    })
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn to_system_time(cx: &Cx<'_>) -> u64 {
    let [low, high] = cx.words(cx.n(0));
    system_time(u64::from(low) | u64::from(high) << 32).map_or(0, |t| {
        for (k, v) in t.iter().enumerate() {
            cx.m.write(cx.n(1) + 2 * k as u32, &v.to_le_bytes());
        }
        1
    })
}

/// `GetCurrentFT`: the time now as a `FILETIME`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn now(cx: &Cx<'_>) -> u64 {
    // (where it goes has room for half of what the clock gives)
    let at = cx.alloc(16);
    if at != 0 {
        cx.m.system(Sys::LocalTime, [at, 0, 0, 0]);
        let t = core::array::from_fn(|k| cx.half(at + 2 * k as u32));
        cx.free(at);
        let t = file_time(t).unwrap_or(0);
        cx.put(cx.n(0), &[t as u32, (t >> 32) as u32]);
    }
    0
}

/// A `FILETIME` in the other of UTC and local time: the same one here.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn same_time(cx: &Cx<'_>) -> u64 {
    let t: [u32; 2] = cx.words(cx.n(0));
    cx.put(cx.n(1), &t);
    1
}

/// The one program's number (`GetCurrentProcessId`: `rp_hal_ce::faults`).
pub(super) const PROGRAM: u32 = 0x4000_FE02;

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "GetSystemTime" => |c| u64::from(c.m.system(Sys::LocalTime, [c.n(0), 0, 0, 0])),
    "GetCurrentFT" => now,
    "GetOwnerProcess" => |_| PROGRAM.into(),
    // (how long a thread itself ran isn't counted: said, not made up)
    "GetThreadTimes" => |c| {
        const NOT_SUPPORTED: u32 = 50;
        c.m.error(NOT_SUPPORTED);
        0
    },
    "SystemTimeToFileTime" => to_file_time,
    "FileTimeToSystemTime" => to_system_time,
    "FileTimeToLocalFileTime" => same_time,
    "LocalFileTimeToFileTime" => same_time,
    "CompareFileTime" => |c| {
        let [a, b] = [0, 1].map(|k| { let [l, h] = c.words(c.n(k)); (h, l) });
        u64::from(a.cmp(&b) as i32 as u32)
    },
    // (no offset, no names, no summer time)
    "GetTimeZoneInformation" => |c| { c.put(c.n(0), &[0; 43]); 0 },
    // (a program here has the screen until it ends: it never goes dark)
    "SystemIdleTimerReset" => |_| 0,
    "ExtEscape" => super::gx::escape,
    // Never the kernel's rights (ADR-0043 rule 8): it was, and stays, a
    // program.
    "SetKMode" => |_| 0,
    // Code it wrote: made to be run as written.
    "CacheSync" => |c| u64::from(c.m.system(Sys::FlushCode, [0; 4])),
    "CacheRangeFlush" => |c| u64::from(c.m.system(Sys::FlushCode, [0; 4])),
    // Another program, a page of the web: not from here.
    "ShellExecuteEx" => |c| { c.m.error(NOT_FOUND); 0 },
    // C++'s end of a program nothing catches.
    "?terminate@std@@YAXXZ" => |c| c.m.exit(3),
});

#[cfg(test)]
mod tests {
    use super::super::Machine;
    use super::super::pretend::Pretend;
    use super::*;

    #[test]
    fn every_day_goes_to_its_number_and_back() {
        assert_eq!(day_number(1601, 1, 1), TO_1601);
        let mut last = date(TO_1601 - 1);
        for n in TO_1601..TO_1601 + 200_000 {
            let (y, m, d) = date(n);
            assert_eq!(day_number(y, m, d), n);
            let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
            let next = if d > 1 {
                (y, m, d - 1)
            } else {
                let (y, m) = if m > 1 { (y, m - 1) } else { (y - 1, 12) };
                (
                    y,
                    m,
                    match m {
                        2 => 28 + u32::from(leap),
                        4 | 6 | 9 | 11 => 30,
                        _ => 31,
                    },
                )
            };
            assert_eq!(last, next, "the day before {y}-{m}-{d}");
            last = (y, m, d);
        }
    }

    #[test]
    fn a_time_is_the_number_windows_gives_it() {
        // 1970-01-01, a Thursday: the well known 116,444,736,000,000,000
        let t = [1970, 1, 4, 1, 0, 0, 0, 0];
        assert_eq!(file_time(t), Some(116_444_736_000_000_000));
        assert_eq!(system_time(116_444_736_000_000_000), Some(t));
        let p = Pretend::new();
        // now, and nothing past its two words
        let now = p.put(&[0xEE; 12]);
        p.core("GetCurrentFT", &[now]);
        let got = u64::from(p.word(now)) | u64::from(p.word(now + 4)) << 32;
        assert_eq!(got, 116_444_736_000_000_000);
        assert_eq!(p.word(now + 8), 0xEEEE_EEEE);
        let (at, ft) = (p.room(16), p.room(8));
        let leap = [2004u16, 2, 0, 29, 23, 59, 58, 999];
        let b: Vec<u8> = leap.iter().flat_map(|w| w.to_le_bytes()).collect();
        p.write(at, &b);
        assert_eq!(p.core("SystemTimeToFileTime", &[at, ft]), 1);
        p.write(at, &[0; 16]);
        assert_eq!(p.core("FileTimeToSystemTime", &[ft, at]), 1);
        let mut got = [0; 16];
        p.read(at, &mut got);
        assert_eq!(got[..], b[..], "a Sunday");
        assert_eq!(p.core("CompareFileTime", &[ft, ft]), 0);
        let later = p.put(&(p.word(ft + 4) + 1).to_le_bytes());
        assert_eq!(p.core("CompareFileTime", &[ft, later - 4]), u32::MAX);
    }

    #[test]
    fn a_day_there_is_not_is_refused() {
        for t in [
            [2005, 2, 0, 29, 0, 0, 0, 0],
            [2005, 13, 0, 1, 0, 0, 0, 0],
            [2005, 1, 0, 1, 24, 0, 0, 0],
            [0; 8],
        ] {
            assert_eq!(file_time(t), None, "{t:?}");
        }
        assert_eq!(system_time(u64::MAX), None);
    }
}
