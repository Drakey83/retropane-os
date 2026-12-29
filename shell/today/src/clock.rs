//! Wall-clock time from a count of minutes, and where the count starts:
//! the PC's time at the load (`RPTIM`, written by `cargo xtask load` beside
//! the settings), else the build machine's (R182: the build's time alone
//! went stale, a build of changed code keeping the minute `build.rs` last
//! ran, and Today read SUN 1 NOVEMBER on Monday the 2nd).

use rp_shell::Time;

/// The time file's magic.
pub const MAGIC: &[u8; 4] = b"RPTM";
/// Its length: magic, UTC minutes (i64), the local offset in minutes
/// (i32), a CRC-32 of the first 16 bytes.
pub const LEN: usize = 20;
/// The minutes accepted: 2020-01-01 to 2100-01-01 (hostile or damaged
/// values never set the clock).
const SANE: core::ops::Range<i64> = 26_297_280..68_383_680;
/// The local offsets accepted, minutes (UTC-14 to UTC+14).
const OFFSET: core::ops::RangeInclusive<i32> = -14 * 60..=14 * 60;

/// The time file for `utc` minutes since 1970 and `offset` minutes from UTC.
#[must_use]
pub fn card_time(utc: i64, offset: i32) -> [u8; LEN] {
    let mut f = [0u8; LEN];
    f[..4].copy_from_slice(MAGIC);
    f[4..12].copy_from_slice(&utc.to_le_bytes());
    f[12..16].copy_from_slice(&offset.to_le_bytes());
    let crc = rp_weather::store::crc32(&f[..16]);
    f[16..].copy_from_slice(&crc.to_le_bytes());
    f
}

/// The local minutes (UTC plus its offset) a time file holds, checked as
/// hostile input: `None` if it is short, damaged, or out of range.
#[must_use]
pub fn from_card(f: &[u8]) -> Option<i64> {
    let f = f.get(..LEN)?;
    if &f[..4] != MAGIC {
        return None;
    }
    let crc = u32::from_le_bytes(f[16..20].try_into().ok()?);
    if rp_weather::store::crc32(&f[..16]) != crc {
        return None;
    }
    let utc = i64::from_le_bytes(f[4..12].try_into().ok()?);
    let off = i32::from_le_bytes(f[12..16].try_into().ok()?);
    (SANE.contains(&utc) && OFFSET.contains(&off)).then_some(utc + i64::from(off))
}

/// The offset from UTC (minutes) a time file holds, checked as
/// [`from_card`] checks the file.
#[must_use]
pub fn offset_of(f: &[u8]) -> Option<i32> {
    from_card(f)?;
    let off = i32::from_le_bytes(f.get(12..16)?.try_into().ok()?);
    Some(off)
}

/// The PC's time in the relay's answer to the link's ping (R564, the
/// run os-0009: the clock a day behind after a start from the card, the
/// dock link up and the PC's time unused): `RPNET 200 0 <UTC seconds>
/// <minutes from UTC>`. Checked as hostile input as the card's file is:
/// the UTC seconds and the local offset, or `None` (an older relay's
/// bare `RPNET 200 0`, damage, out of range).
#[must_use]
pub fn from_ping(line: &[u8]) -> Option<(i64, i32)> {
    let rest = line.strip_prefix(b"RPNET 200 0 ")?;
    let mut f = rest.split(|&b| b == b' ');
    let (utc, off) = (number(f.next()?)?, number(f.next()?)?);
    let off = i32::try_from(off).ok()?;
    if f.next().is_some() || !SANE.contains(&utc.div_euclid(60)) || !OFFSET.contains(&off) {
        return None;
    }
    Some((utc, off))
}

/// A decimal with an optional `-`, at most 12 digits (the image carries
/// no general number parser for one line).
fn number(b: &[u8]) -> Option<i64> {
    let (neg, d) = match b.split_first()? {
        (b'-', d) => (true, d),
        _ => (false, b),
    };
    if d.is_empty() || d.len() > 12 {
        return None;
    }
    let mut v = 0i64;
    for &c in d {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + i64::from(c - b'0');
    }
    Some(if neg { -v } else { v })
}

/// The anchor's magic (docs/hw/rtc.md, os-build.md O2): the PC's last time
/// file kept with the real-time clock's count when it came.
pub const ANCHOR_MAGIC: &[u8; 4] = b"RPCK";
/// The anchor's length: magic, the time file, the RTC count (u32), a
/// CRC-32 of what comes before.
pub const ANCHOR_LEN: usize = 4 + LEN + 4 + 4;
/// The longest the real-time clock carries the PC's time (a count further
/// on is a reset clock or another card's anchor, never trusted).
pub const CARRY_MAX_S: u32 = 400 * 24 * 3600;

/// The anchor for `time_file` arriving with the RTC at `rtc`.
#[must_use]
pub fn anchor(time_file: &[u8; LEN], rtc: u32) -> [u8; ANCHOR_LEN] {
    let mut a = [0u8; ANCHOR_LEN];
    a[..4].copy_from_slice(ANCHOR_MAGIC);
    a[4..4 + LEN].copy_from_slice(time_file);
    a[4 + LEN..8 + LEN].copy_from_slice(&rtc.to_le_bytes());
    let crc = rp_weather::store::crc32(&a[..8 + LEN]);
    a[8 + LEN..].copy_from_slice(&crc.to_le_bytes());
    a
}

/// This unit's own crystal, learned from the PC's times (R1310,
/// docs/hw/rtc.md). Rule 0: Dell divides every unit's crystal by the same
/// number and locks it, so its clock is off by whatever its crystal is (a
/// common one, 20 parts in a million: 50 s a month). Ours keeps the count
/// beside the PC's time at each docking and takes the crystal's error off as
/// the seconds are added: no register written, nothing for the user to set.
///
/// Three times are kept, not two: Windows Mobile may set the counter in
/// between, which over one stretch looks like a crystal that is off. Only two
/// stretches of [`STRETCH_S`] or more that agree are believed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rate {
    /// The count and the PC's UTC seconds the learning began at, and the
    /// last stretch's end.
    base: (u32, i64),
    mid: (u32, i64),
    /// Parts in a million the counter runs fast; `None`: not known yet.
    ppm: Option<i16>,
}

/// A stretch between two of the PC's times: a second's rounding at each end
/// is then under 12 parts in a million.
const STRETCH_S: i64 = 2 * 24 * 3600;
/// How far two stretches may differ (their rounding), parts in a million.
const AGREE: i64 = 24;
/// The worst crystal believed: past it the counter was set, or reset.
const WORST: i64 = 200;
/// [`Rate`] as kept: magic, the two times, the rate, a CRC-32.
pub const RATE_LEN: usize = 4 + 12 + 12 + 4 + 4;
const RATE_MAGIC: &[u8; 4] = b"RPRT";
/// No rate known, as kept.
const NO_RATE: i32 = i32::MIN;
/// The clock's file: the anchor, then the rate (a file from before the rate
/// holds the anchor alone, and reads as it did).
pub const KEPT_LEN: usize = ANCHOR_LEN + RATE_LEN;

impl Rate {
    /// The PC's time `utc` (seconds) met with the counter at `count`.
    pub fn meet(&mut self, count: u32, utc: i64) {
        if self.base.1 == 0 {
            (self.base, self.mid) = ((count, utc), (count, utc));
            return;
        }
        if !self.due(utc) {
            return;
        }
        let of = |(c, u): (u32, i64), (c1, u1): (u32, i64)| {
            let gone = u1 - u;
            (i64::from(c1.wrapping_sub(c)) - gone) * 1_000_000 / gone
        };
        let now = (count, utc);
        let new = of(self.mid, now);
        if new.abs() > WORST {
            // the counter was set or reset in between: from here again, the
            // crystal still the same one
            (self.base, self.mid) = (now, now);
            return;
        }
        if self.mid != self.base {
            if (of(self.base, self.mid) - new).abs() <= AGREE {
                self.ppm = Some(of(self.base, now) as i16);
            } else {
                self.base = self.mid;
            }
        }
        self.mid = now;
    }

    /// Whether the PC's time `utc` ends a stretch: worth keeping.
    #[must_use]
    pub const fn due(&self, utc: i64) -> bool {
        self.base.1 == 0 || utc - self.mid.1 >= STRETCH_S
    }

    /// The crystal's error, once believed.
    #[must_use]
    pub const fn ppm(&self) -> Option<i16> {
        self.ppm
    }

    /// The true seconds in `counted` of the counter's.
    #[must_use]
    pub fn seconds(&self, counted: u32) -> u32 {
        let off = i64::from(counted) * i64::from(self.ppm.unwrap_or(0)) / 1_000_000;
        (i64::from(counted) - off).clamp(0, i64::from(u32::MAX)) as u32
    }

    /// How far (ms) the running clock, `shown`, is from the counter's own
    /// time since `mark` (its count and the clock then): the running clock
    /// counts another crystal, which nothing corrects. `None` under 2 s, or
    /// before the counter's error is known.
    #[must_use]
    pub fn off_by(&self, mark: (u32, i64), count: u32, shown: i64) -> Option<i64> {
        self.ppm?;
        let gone = count.wrapping_sub(mark.0);
        if gone > CARRY_MAX_S {
            return None;
        }
        let off = mark.1 + i64::from(self.seconds(gone)) * 1_000 - shown;
        (off.abs() >= 2_000).then_some(off)
    }

    /// `anchor` and the rate as the clock's file.
    #[must_use]
    pub fn keep(&self, anchor: &[u8; ANCHOR_LEN]) -> [u8; KEPT_LEN] {
        let mut f = [0u8; KEPT_LEN];
        let (a, r) = f.split_at_mut(ANCHOR_LEN);
        a.copy_from_slice(anchor);
        r[..4].copy_from_slice(RATE_MAGIC);
        for (at, (c, u)) in [(4, self.base), (16, self.mid)] {
            r[at..at + 4].copy_from_slice(&c.to_le_bytes());
            r[at + 4..at + 12].copy_from_slice(&u.to_le_bytes());
        }
        let ppm = self.ppm.map_or(NO_RATE, i32::from);
        r[28..32].copy_from_slice(&ppm.to_le_bytes());
        let crc = rp_weather::store::crc32(&r[..32]);
        r[32..].copy_from_slice(&crc.to_le_bytes());
        f
    }

    /// The rate in the clock's file, checked as hostile input: none kept,
    /// damaged or out of range is one not begun.
    #[must_use]
    pub fn of(file: &[u8]) -> Self {
        Self::read(file).unwrap_or_default()
    }

    fn read(file: &[u8]) -> Option<Self> {
        let r = file.get(ANCHOR_LEN..KEPT_LEN)?;
        let crc = u32::from_le_bytes(r[32..].try_into().ok()?);
        if &r[..4] != RATE_MAGIC || rp_weather::store::crc32(&r[..32]) != crc {
            return None;
        }
        let time = |at: usize| {
            let c = u32::from_le_bytes(r[at..at + 4].try_into().ok()?);
            let u = i64::from_le_bytes(r[at + 4..at + 12].try_into().ok()?);
            SANE.contains(&u.div_euclid(60)).then_some((c, u))
        };
        let (base, mid) = (time(4)?, time(16)?);
        let ppm = match i32::from_le_bytes(r[28..32].try_into().ok()?) {
            NO_RATE => None,
            p if i64::from(p).abs() <= WORST => Some(p as i16),
            _ => return None,
        };
        (mid.1 >= base.1).then_some(Self { base, mid, ppm })
    }
}

/// Where the start's time came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// A PC load's time, new since the anchor (a new anchor to keep).
    Pc,
    /// The anchor's time carried forward this many seconds by the RTC
    /// (started from the card, no PC).
    Carried(u32),
    /// The time file alone: the RTC's count since its anchor can't be
    /// trusted (went backwards, or past [`CARRY_MAX_S`]): the last PC time,
    /// said to be stale.
    Stale,
    /// No time file at all.
    None,
}

/// The start's time: the time file to use, seconds to add to it, how it
/// was found, and the anchor to keep (a fresh PC time). Every input is
/// hostile: a damaged time file or anchor is as good as none.
#[must_use]
pub fn resolve(
    time_file: Option<&[u8]>,
    anchor_file: Option<&[u8]>,
    rtc_now: u32,
) -> (Option<[u8; LEN]>, How, Option<[u8; ANCHOR_LEN]>) {
    let Some(tf) = time_file
        .and_then(|f| f.get(..LEN))
        .filter(|f| from_card(f).is_some())
        .and_then(|f| <[u8; LEN]>::try_from(f).ok())
    else {
        return (None, How::None, None);
    };
    let kept = anchor_file.and_then(|a| a.get(..ANCHOR_LEN)).filter(|a| {
        &a[..4] == ANCHOR_MAGIC
            && a[8 + LEN..]
                .try_into()
                .map(u32::from_le_bytes)
                .is_ok_and(|c| c == rp_weather::store::crc32(&a[..8 + LEN]))
    });
    let carried = |a: &[u8]| {
        let then = u32::from_le_bytes(a[4 + LEN..8 + LEN].try_into().unwrap_or([0; 4]));
        rtc_now.wrapping_sub(then)
    };
    match kept {
        Some(a) if a[4..4 + LEN] == tf => {
            let gone = carried(a);
            if gone <= CARRY_MAX_S {
                (Some(tf), How::Carried(gone), None)
            } else {
                (Some(tf), How::Stale, None)
            }
        }
        // A new time file, and an anchor carried by the clock to later than
        // it (R587, run os-0011: the card staged at 05:50 and run hours
        // later read 05:50; the dock's time, kept as the anchor, was the
        // truer one). A time file is written before the start, never after
        // it, so of two good times the later is the truer: the anchor's,
        // kept as it is.
        Some(a)
            if carried(a) <= CARRY_MAX_S
                && <[u8; LEN]>::try_from(&a[4..4 + LEN]).is_ok_and(|old| {
                    from_card(&old).is_some_and(|m| {
                        m + i64::from(carried(a) / 60) > from_card(&tf).unwrap_or(i64::MAX)
                    })
                }) =>
        {
            let old = <[u8; LEN]>::try_from(&a[4..4 + LEN]).unwrap_or(tf);
            (Some(old), How::Carried(carried(a)), None)
        }
        _ => (Some(tf), How::Pc, Some(anchor(&tf, rtc_now))),
    }
}

/// The anchor for the PC's time `utc` seconds (`offset` minutes from UTC)
/// arriving over the dock link with the RTC at `rtc` (R587): the next
/// start from the card carries the dock's time, not the card's older one.
#[must_use]
pub fn dock_anchor(utc: i64, offset: i32, rtc: u32) -> [u8; ANCHOR_LEN] {
    // The time file holds whole minutes: the anchor's count is put back to
    // that minute's start, so the carry adds the seconds already gone.
    let secs = utc.rem_euclid(60) as u32;
    anchor(
        &card_time(utc.div_euclid(60), offset),
        rtc.wrapping_sub(secs),
    )
}

/// The local time `minutes` after 1970-01-01 00:00.
#[must_use]
pub fn time_at(minutes: i64) -> Time {
    let days = minutes.div_euclid(24 * 60);
    let in_day = minutes.rem_euclid(24 * 60);
    // 1970-01-01 was a Thursday (weekday 3 with Monday as 0).
    let weekday = (days + 3).rem_euclid(7) as u8;
    let (_, month, day) = civil(days);
    Time {
        hour: (in_day / 60) as u8,
        minute: (in_day % 60) as u8,
        weekday,
        day,
        month,
    }
}

/// Year, month (1-12) and day (1-31) of the day `days` after 1970-01-01
/// (Howard Hinnant's days-to-civil algorithm).
#[must_use]
pub fn civil(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R182: the PC's time at the load reads back as local minutes; a
    /// damaged, foreign, short or out-of-range file never sets the clock.
    #[test]
    fn the_load_time_reads_back_and_bad_files_are_refused() {
        // Monday 2026-11-02 23:11 in UTC-6: Tuesday 05:11 UTC.
        let utc = 20_760 * 24 * 60 + 5 * 60 + 11;
        let f = card_time(utc, -6 * 60);
        let local = from_card(&f).expect("a good file");
        let t = time_at(local);
        assert_eq!(
            (t.weekday, t.day, t.month, t.hour, t.minute),
            (0, 2, 11, 23, 11)
        );
        let mut bad = f;
        bad[5] ^= 1;
        assert_eq!(from_card(&bad), None, "a changed byte");
        assert_eq!(from_card(&f[..LEN - 1]), None, "short");
        let mut foreign = f;
        foreign[0] = b'X';
        assert_eq!(from_card(&foreign), None);
        assert_eq!(from_card(&card_time(0, 0)), None, "1970");
        assert_eq!(
            from_card(&card_time(utc, 15 * 60)),
            None,
            "an offset past 14 h"
        );
    }

    #[test]
    fn known_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(-1), (1969, 12, 31));
        assert_eq!(civil(11_016), (2000, 2, 29));
        // 2026-10-13, a Tuesday.
        let days = 20_739;
        assert_eq!(civil(days), (2026, 10, 13));
        let t = time_at(days * 24 * 60 + 9 * 60 + 41);
        assert_eq!(
            t,
            Time {
                hour: 9,
                minute: 41,
                weekday: 1,
                day: 13,
                month: 10
            }
        );
    }

    /// O2 (docs/hw/rtc.md): a PC load's time is anchored to the RTC; started
    /// again with the same time file, the RTC carries it forward; a count
    /// that went back or too far, or a damaged anchor, is never trusted.
    #[test]
    fn the_rtc_carries_the_pc_s_last_time_and_distrusts_a_reset_clock() {
        let utc = 29_000_000; // 2025
        let tf = card_time(utc, -6 * 60);
        // A fresh PC time: kept with the count.
        let (f, how, a) = resolve(Some(&tf), None, 1_000);
        assert_eq!((f, how), (Some(tf), How::Pc));
        let a = a.unwrap();
        // Started from the card 90 minutes later: carried.
        let (f, how, w) = resolve(Some(&tf), Some(&a), 1_000 + 90 * 60);
        assert_eq!((f, how, w), (Some(tf), How::Carried(5_400), None));
        // Through the count's wrap.
        let b = anchor(&tf, u32::MAX - 9);
        assert_eq!(resolve(Some(&tf), Some(&b), 20).1, How::Carried(30));
        // Backwards (a reset clock) or past the limit: stale, never moved.
        assert_eq!(resolve(Some(&tf), Some(&a), 999).1, How::Stale);
        assert_eq!(
            resolve(Some(&tf), Some(&a), 1_000 + CARRY_MAX_S + 1).1,
            How::Stale
        );
        // A new PC time: a new anchor, whatever the old one said.
        let tf2 = card_time(utc + 5, -6 * 60);
        let (_, how, w) = resolve(Some(&tf2), Some(&a), 7);
        assert_eq!(how, How::Pc);
        assert_eq!(w, Some(anchor(&tf2, 7)));
        // A damaged anchor is no anchor.
        let mut bad = a;
        bad[10] ^= 1;
        assert_eq!(resolve(Some(&tf), Some(&bad), 5_000).1, How::Pc);
        assert_eq!(resolve(Some(&tf), Some(&a[..10]), 5_000).1, How::Pc);
        // No (or a damaged) time file: no time.
        assert_eq!(resolve(None, Some(&a), 5_000).1, How::None);
        let mut btf = tf;
        btf[5] ^= 1;
        assert_eq!(resolve(Some(&btf), Some(&a), 5_000).1, How::None);
    }

    #[test]
    fn a_card_staged_before_the_dock_s_time_never_turns_the_clock_back() {
        // R587, run os-0011: the card's time file written at 05:50 when the
        // kit was staged, the run hours later.
        let off = -6 * 60;
        let staged = 29_000_000; // UTC minutes
        let tf = card_time(staged, off);
        // The last run's dock gave 06:30 (40 minutes past the staging), at
        // RTC 10_000 and 25 s into its minute.
        let dock = dock_anchor((staged + 40) * 60 + 25, off, 10_000);
        // Started from the card 3 hours on: the dock's time carried wins.
        let (f, how, w) = resolve(Some(&tf), Some(&dock), 10_000 + 3 * 3600);
        assert_eq!(f, Some(card_time(staged + 40, off)));
        assert_eq!(how, How::Carried(3 * 3600 + 25));
        assert_eq!(w, None);
        // A PC load newer than the carried time is the PC's.
        let fresh = card_time(staged + 40 + 4 * 60, off);
        let (f, how, w) = resolve(Some(&fresh), Some(&dock), 10_000 + 3 * 3600);
        assert_eq!((f, how), (Some(fresh), How::Pc));
        assert_eq!(w, Some(anchor(&fresh, 10_000 + 3 * 3600)));
        // A dock anchor the clock can't carry (a reset clock) never wins.
        let (f, how, _) = resolve(Some(&tf), Some(&dock), 9_000);
        assert_eq!((f, how), (Some(tf), How::Pc));
    }

    /// R1310: a crystal 40 parts fast is learned from three of the PC's
    /// times and taken off; two times alone, or a counter set in between,
    /// never are; the running clock is held to it.
    #[test]
    fn the_crystals_own_error_is_learned_and_taken_off() {
        const DAY: i64 = 24 * 3600;
        let utc = 1_796_578_200i64;
        let count = |days: i64, ppm: i64| {
            {
                u32::MAX - 100_000 // (the counter's wrap on the way)
            }
            .wrapping_add((days * DAY + days * DAY * ppm / 1_000_000) as u32)
        };
        for ppm in [40, -35, 0] {
            let mut r = Rate::default();
            for d in [0, 1, 2, 3] {
                r.meet(count(d, ppm), utc + d * DAY);
                assert_eq!(r.ppm(), None, "day {d}: one stretch is not enough");
            }
            r.meet(count(5, ppm), utc + 5 * DAY);
            let got = i64::from(r.ppm().expect("two that agree"));
            assert!((got - ppm).abs() <= 6, "{got} for {ppm}");
            r.meet(count(40, ppm), utc + 40 * DAY);
            let got = i64::from(r.ppm().unwrap());
            assert!((got - ppm).abs() <= 1, "{got} for {ppm} after 40 days");
            // A month on its own: within 3 s, where the plain count is ~100.
            let month = (30 * DAY + 30 * DAY * ppm / 1_000_000) as u32;
            assert!((i64::from(r.seconds(month)) - 30 * DAY).abs() <= 3);
            // Kept and read back; damaged, short or from before: not begun.
            let a = dock_anchor(utc, 0, 5);
            let f = r.keep(&a);
            assert_eq!(Rate::of(&f), r);
            assert_eq!(f[..ANCHOR_LEN], a);
            assert_eq!(Rate::of(&a), Rate::default());
            for i in ANCHOR_LEN..KEPT_LEN {
                let mut bad = f;
                bad[i] ^= 0x10;
                assert_eq!(Rate::of(&bad), Rate::default(), "byte {i}");
            }
            // The counter reset to 0: begun again, the crystal still known.
            let known = r.ppm();
            r.meet(77, utc + 50 * DAY);
            assert_eq!(r.ppm(), known);
            r.meet(77 + (3 * DAY) as u32, utc + 53 * DAY);
            assert_eq!(r.ppm(), known);
        }
        // Windows Mobile set the counter 20 s on in the second stretch: the
        // two don't agree, and nothing is learned from them.
        let mut r = Rate::default();
        for (d, set) in [(0, 0), (2, 0), (4, 20)] {
            r.meet(count(d, 10).wrapping_add(set), utc + d * DAY);
        }
        assert_eq!(r.ppm(), None);
        r.meet(count(6, 10).wrapping_add(20), utc + 6 * DAY);
        assert_eq!(r.ppm(), None);
        r.meet(count(8, 10).wrapping_add(20), utc + 8 * DAY);
        assert!((i64::from(r.ppm().unwrap()) - 10).abs() <= 6);
        // The running clock against it.
        let mark = (1_000, 5_000_000);
        let day = 1_000 + DAY as u32;
        assert_eq!(r.off_by(mark, day, 5_000_000 + DAY * 1_000), None);
        let off = r.off_by(mark, day, 5_000_000 + DAY * 1_000 + 9_000);
        assert!(off.is_some_and(|o| (o + 9_000).abs() <= 2_000), "{off:?}");
        assert_eq!(r.off_by(mark, 900, 0), None, "a counter gone back");
        assert_eq!(Rate::default().off_by(mark, day, 0), None, "none known");
    }

    #[test]
    fn the_pcs_time_in_the_pings_answer_is_taken_only_whole_and_in_range() {
        // 2026-12-06 17:30 UTC, Central (UTC-6).
        let t = 1_796_578_200i64;
        let line = format!("RPNET 200 0 {t} -360");
        assert_eq!(from_ping(line.as_bytes()), Some((t, -360)));
        // An older relay's answer: no time, the link up all the same.
        assert_eq!(from_ping(b"RPNET 200 0"), None);
        for bad in [
            format!("RPNET 404 0 {t} -360"),
            format!("RPNET 200 5 {t} -360"),
            format!("RPNET 200 0 {t}"),
            format!("RPNET 200 0 {t} -360 9"),
            format!("RPNET 200 0 {t} -900"),
            "RPNET 200 0 100 0".to_string(),
            format!("RPNET 200 0 {t}x -360"),
        ] {
            assert_eq!(from_ping(bad.as_bytes()), None, "{bad}");
        }
        assert_eq!(from_ping(&[0xFF, b' ']), None);
    }
}
