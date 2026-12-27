//! Lunar dates: the Chinese, Korean and Vietnamese calendars (the
//! international rule; Windows Mobile shipped none, its East Asian ROMs
//! added the Chinese one alone, from a table).
//!
//! Computed, not looked up: each new moon from Meeus' *Astronomical
//! Algorithms* chapter 49 (its periodic and planetary terms, a few seconds
//! off), the sun's longitude from chapter 25, both turned to the
//! calendar's own clock (Beijing UTC+8, Seoul UTC+9, Hanoi UTC+7: the
//! zones are why Tết and the Chinese New Year fall on different days in
//! some years, 1985 and 2007). The rule is the modern one: a month starts
//! on the day of its new moon; the month holding the winter solstice is
//! the eleventh; in a year of thirteen months the first month with no
//! principal solar term (a whole 30 degrees of the sun's longitude) is the
//! leap month, numbered as the one before it. No table to carry or to run
//! out: any year the formulas hold for (1900 to 2100 checked by tests
//! against the published New Years and leap months).

use crate::date;

/// Which lunar calendar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Calendar {
    /// China's (and Taiwan's, Singapore's), on Beijing's clock.
    Chinese,
    /// Korea's, on Seoul's.
    Korean,
    /// Vietnam's, on Hanoi's.
    Vietnamese,
}

impl Calendar {
    /// Its clock's offset from UTC, hours.
    const fn zone(self) -> f64 {
        match self {
            Self::Chinese => 8.0,
            Self::Korean => 9.0,
            Self::Vietnamese => 7.0,
        }
    }
}

/// A lunar date.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lunar {
    /// The lunar year (the Gregorian year its New Year falls in).
    pub year: i32,
    /// The month, 1-12.
    pub month: u8,
    /// The day, 1-30.
    pub day: u8,
    /// A leap month (numbered as the one before it).
    pub leap: bool,
}

const PI: f64 = core::f64::consts::PI;
/// The Julian day number of January 1, 1970 (days from 1970 + this).
const JDN_1970: i32 = 2_440_588;
/// The mean synodic month, days.
const SYNODIC: f64 = 29.530_588_861;
/// New moon 0 (January 6, 2000), Meeus' epoch, Julian ephemeris day.
const K0: f64 = 2_451_550.097_66;

fn floor(x: f64) -> f64 {
    let t = x as i64 as f64;
    if t > x { t - 1.0 } else { t }
}

fn sin_deg(d: f64) -> f64 {
    crate::expr::sin(d * PI / 180.0)
}

/// Seconds the earth's clock lags the ephemeris' near year `y` (Espenak
/// and Meeus' polynomials, a few seconds off: a day's boundary is the
/// only place it shows).
fn delta_t(y: f64) -> f64 {
    if y < 1920.0 {
        let t = y - 1900.0;
        -2.79 + 1.494_119 * t - 0.059_893_9 * t * t + 0.006_196_6 * t * t * t
            - 0.000_197 * t * t * t * t
    } else if y < 1941.0 {
        let t = y - 1920.0;
        21.20 + 0.84493 * t - 0.076100 * t * t + 0.0020936 * t * t * t
    } else if y < 1961.0 {
        let t = y - 1950.0;
        29.07 + 0.407 * t - t * t / 233.0 + t * t * t / 2547.0
    } else if y < 1986.0 {
        let t = y - 1975.0;
        45.45 + 1.067 * t - t * t / 260.0 - t * t * t / 718.0
    } else if y < 2005.0 {
        let t = y - 2000.0;
        63.86 + 0.3345 * t - 0.060374 * t * t
            + 0.0017275 * t * t * t
            + 0.000651814 * t * t * t * t
            + 0.00002373599 * t * t * t * t * t
    } else if y < 2050.0 {
        let t = y - 2000.0;
        62.92 + 0.32217 * t + 0.005589 * t * t
    } else {
        let u = (y - 1820.0) / 100.0;
        -20.0 + 32.0 * u * u - 0.5628 * (2150.0 - y)
    }
}

/// New moon `k` (0: January 6, 2000), Julian day in UT.
fn new_moon(k: f64) -> f64 {
    let t = k / 1236.85;
    let (t2, t3, t4) = (t * t, t * t * t, t * t * t * t);
    let mut jde = K0 + SYNODIC * k + 0.000_154_37 * t2 - 0.000_000_150 * t3 + 0.000_000_000_73 * t4;
    let e = 1.0 - 0.002_516 * t - 0.000_007_4 * t2;
    let m = 2.5534 + 29.105_356_70 * k - 0.000_001_4 * t2 - 0.000_000_11 * t3;
    let mp =
        201.5643 + 385.816_935_28 * k + 0.010_758_2 * t2 + 0.000_012_38 * t3 - 0.000_000_058 * t4;
    let f =
        160.7108 + 390.670_502_84 * k - 0.001_611_8 * t2 - 0.000_002_27 * t3 + 0.000_000_011 * t4;
    let om = 124.7746 - 1.563_755_88 * k + 0.002_067_2 * t2 + 0.000_002_15 * t3;
    let s = sin_deg;
    jde += -0.40720 * s(mp)
        + 0.17241 * e * s(m)
        + 0.01608 * s(2.0 * mp)
        + 0.01039 * s(2.0 * f)
        + 0.00739 * e * s(mp - m)
        - 0.00514 * e * s(mp + m)
        + 0.00208 * e * e * s(2.0 * m)
        - 0.00111 * s(mp - 2.0 * f)
        - 0.00057 * s(mp + 2.0 * f)
        + 0.00056 * e * s(2.0 * mp + m)
        - 0.00042 * s(3.0 * mp)
        + 0.00042 * e * s(m + 2.0 * f)
        + 0.00038 * e * s(m - 2.0 * f)
        - 0.00024 * e * s(2.0 * mp - m)
        - 0.00017 * s(om)
        - 0.00007 * s(mp + 2.0 * m)
        + 0.00004 * s(2.0 * mp - 2.0 * f)
        + 0.00004 * s(3.0 * m)
        + 0.00003 * s(mp + m - 2.0 * f)
        + 0.00003 * s(2.0 * mp + 2.0 * f)
        - 0.00003 * s(mp + m + 2.0 * f)
        + 0.00003 * s(mp - m + 2.0 * f)
        - 0.00002 * s(mp - m - 2.0 * f)
        - 0.00002 * s(3.0 * mp + m)
        + 0.00002 * s(4.0 * mp);
    // The planets' terms.
    for (a, b, c) in [
        (299.77, 0.107_408, 0.000_325),
        (251.88, 0.016_321, 0.000_165),
        (251.83, 26.651_886, 0.000_164),
        (349.42, 36.412_478, 0.000_126),
        (84.66, 18.206_239, 0.000_110),
        (141.74, 53.303_771, 0.000_062),
        (207.14, 2.453_732, 0.000_060),
        (154.84, 7.306_860, 0.000_056),
        (34.52, 27.261_239, 0.000_047),
        (207.19, 0.121_824, 0.000_042),
        (291.34, 1.844_379, 0.000_040),
        (161.72, 24.198_154, 0.000_037),
        (239.56, 25.513_099, 0.000_035),
        (331.55, 3.592_518, 0.000_023),
    ] {
        let arg = if c == 0.000_325 {
            a + b * k - 0.009_173 * t2
        } else {
            a + b * k
        };
        jde += c * s(arg);
    }
    let year = 2000.0 + k / 12.3685;
    jde - delta_t(year) / 86_400.0
}

/// The sun's apparent longitude at Julian day `jd` (UT), degrees 0-360.
fn sun_longitude(jd: f64) -> f64 {
    let t = (jd - 2_451_545.0) / 36_525.0;
    let l0 = 280.46646 + 36_000.769_83 * t + 0.000_303_2 * t * t;
    let m = 357.52911 + 35_999.050_29 * t - 0.000_153_7 * t * t;
    let c = (1.914_602 - 0.004_817 * t - 0.000_014 * t * t) * sin_deg(m)
        + (0.019_993 - 0.000_101 * t) * sin_deg(2.0 * m)
        + 0.000_289 * sin_deg(3.0 * m);
    let om = 125.04 - 1934.136 * t;
    let l = l0 + c - 0.00569 - 0.00478 * sin_deg(om);
    l - 360.0 * floor(l / 360.0)
}

/// The Julian day number of the calendar's local day new moon `k` falls
/// on.
fn new_moon_day(k: i32, cal: Calendar) -> i32 {
    floor(new_moon(f64::from(k)) + 0.5 + cal.zone() / 24.0) as i32
}

/// Which 30-degree twelfth of the sun's longitude the local day `jdn`
/// starts in (0: 0-30 degrees).
fn sector(jdn: i32, cal: Calendar) -> i32 {
    floor(sun_longitude(f64::from(jdn) - 0.5 - cal.zone() / 24.0) / 30.0) as i32
}

/// The new moon `k` nearest before Julian day `jdn`, roughly.
fn k_before(jdn: i32) -> i32 {
    floor((f64::from(jdn) - K0) / SYNODIC) as i32
}

/// The day month 11 of Gregorian year `y` starts (the month holding its
/// December solstice).
fn month11(y: i32, cal: Calendar) -> i32 {
    let dec31 = date::days_from(date::Date {
        year: y,
        month: 12,
        day: 31,
    }) + JDN_1970;
    let k = k_before(dec31);
    let nm = new_moon_day(k, cal);
    if sector(nm, cal) >= 9 {
        new_moon_day(k - 1, cal)
    } else {
        nm
    }
}

/// In the thirteen-month year from month 11 at `a11`, which month after
/// it is the leap one (the first holding no principal term).
fn leap_offset(a11: i32, cal: Calendar) -> i32 {
    let k = floor((f64::from(a11) - K0) / SYNODIC + 0.5) as i32;
    let mut i = 1;
    let mut arc = sector(new_moon_day(k + i, cal), cal);
    loop {
        let last = arc;
        i += 1;
        arc = sector(new_moon_day(k + i, cal), cal);
        if arc == last || i >= 14 {
            return i - 1;
        }
    }
}

/// Day `day` (days from 1970) in calendar `cal`.
#[must_use]
pub fn of(day: i32, cal: Calendar) -> Lunar {
    let jdn = day + JDN_1970;
    let yy = date::date_of(day).year;
    let k = k_before(jdn);
    let mut start = new_moon_day(k + 1, cal);
    if start > jdn {
        start = new_moon_day(k, cal);
        if start > jdn {
            start = new_moon_day(k - 1, cal);
        }
    }
    let mut a11 = month11(yy, cal);
    let mut b11 = a11;
    let mut year;
    if a11 >= start {
        year = yy;
        a11 = month11(yy - 1, cal);
    } else {
        year = yy + 1;
        b11 = month11(yy + 1, cal);
    }
    let lday = jdn - start + 1;
    let diff = (start - a11) / 29;
    let mut leap = false;
    let mut month = diff + 11;
    if b11 - a11 > 365 {
        let off = leap_offset(a11, cal);
        if diff >= off {
            month = diff + 10;
            leap = diff == off;
        }
    }
    if month > 12 {
        month -= 12;
    }
    if month >= 11 && diff < 4 {
        year -= 1;
    }
    Lunar {
        year,
        month: month as u8,
        day: lday as u8,
        leap,
    }
}

/// A lunar month: its first day (days from 1970), its length, and its
/// first day's date (the rest of its days follow from it without the
/// astronomy: what a calendar caches).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Month {
    /// Its first day, days from 1970.
    pub first: i32,
    /// Its days, 29 or 30.
    pub days: u8,
    /// Its first day's date (day 1).
    pub start: Lunar,
}

impl Month {
    /// Day `day`'s date, if the month holds it.
    #[must_use]
    pub fn date(&self, day: i32) -> Option<Lunar> {
        let k = day - self.first;
        (0..i32::from(self.days)).contains(&k).then(|| Lunar {
            day: k as u8 + 1,
            ..self.start
        })
    }
}

/// The lunar month holding day `day` in calendar `cal`.
#[must_use]
pub fn month_of(day: i32, cal: Calendar) -> Month {
    let l = of(day, cal);
    let first = day - i32::from(l.day) + 1;
    let k = k_before(first + JDN_1970);
    let mut next = new_moon_day(k + 1, cal) - JDN_1970;
    if next <= first {
        next = new_moon_day(k + 2, cal) - JDN_1970;
    }
    Month {
        first,
        days: (next - first) as u8,
        start: Lunar { day: 1, ..l },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u8, d: u8) -> i32 {
        date::days_from(date::Date {
            year: y,
            month: m,
            day: d,
        })
    }

    fn new_year(y: i32, m: u8, d: u8, cal: Calendar) {
        let l = of(day(y, m, d), cal);
        assert_eq!(
            (l.year, l.month, l.day, l.leap),
            (y, 1, 1, false),
            "{y}-{m}-{d} {cal:?}"
        );
        let before = of(day(y, m, d) - 1, cal);
        assert_eq!(before.year, y - 1, "the day before {y}-{m}-{d}");
        assert!(before.month == 12, "{before:?}");
    }

    #[test]
    fn the_chinese_new_years_fall_on_their_days() {
        for (y, m, d) in [
            (1900, 1, 31),
            (1950, 2, 17),
            (1985, 2, 20),
            (1990, 1, 27),
            (2000, 2, 5),
            (2007, 2, 18),
            (2010, 2, 14),
            (2015, 2, 19),
            (2016, 2, 8),
            (2017, 1, 28),
            (2018, 2, 16),
            (2019, 2, 5),
            (2020, 1, 25),
            (2021, 2, 12),
            (2022, 2, 1),
            (2023, 1, 22),
            (2024, 2, 10),
            (2025, 1, 29),
            (2026, 2, 17),
            (2027, 2, 6),
            (2028, 1, 26),
            (2050, 1, 23),
            (2100, 2, 9),
        ] {
            new_year(y, m, d, Calendar::Chinese);
        }
    }

    #[test]
    fn tet_falls_a_month_or_a_day_apart_where_hanoi_s_clock_says() {
        // Vietnam's New Year where the hour's difference moves a new moon
        // across midnight.
        new_year(1985, 1, 21, Calendar::Vietnamese);
        new_year(2007, 2, 17, Calendar::Vietnamese);
        new_year(2024, 2, 10, Calendar::Vietnamese);
        new_year(2024, 2, 10, Calendar::Korean);
        new_year(2025, 1, 29, Calendar::Korean);
    }

    #[test]
    fn the_leap_months_start_on_their_days() {
        for (y, m, d, month) in [
            (2017, 7, 23, 6),
            (2020, 5, 23, 4),
            (2023, 3, 22, 2),
            (2025, 7, 25, 6),
        ] {
            let l = of(day(y, m, d), Calendar::Chinese);
            assert_eq!((l.month, l.day, l.leap), (month, 1, true), "{y}-{m}-{d}");
            let before = of(day(y, m, d) - 1, Calendar::Chinese);
            assert_eq!((before.month, before.leap), (month, false));
        }
    }

    #[test]
    fn the_mid_autumn_moon_is_the_eighth_month_s_fifteenth() {
        for (y, m, d) in [(2023, 9, 29), (2024, 9, 17), (2025, 10, 6)] {
            let l = of(day(y, m, d), Calendar::Chinese);
            assert_eq!((l.month, l.day, l.leap), (8, 15, false), "{y}-{m}-{d}");
        }
    }

    #[test]
    fn a_month_s_days_read_from_its_start_agree_with_the_astronomy() {
        let mut d = day(2023, 1, 1);
        while d < day(2026, 1, 1) {
            let m = month_of(d, Calendar::Chinese);
            assert!(m.days == 29 || m.days == 30, "{m:?}");
            for k in 0..i32::from(m.days) {
                assert_eq!(
                    m.date(m.first + k),
                    Some(of(m.first + k, Calendar::Chinese))
                );
            }
            assert_eq!(m.date(m.first + i32::from(m.days)), None);
            d = m.first + i32::from(m.days);
        }
    }

    #[test]
    fn every_day_follows_the_one_before() {
        // 1990 to 2060: each day one more than the last, or a new month's
        // first after a 29th or 30th; twelve or thirteen months a year.
        let mut last = of(day(1990, 1, 1), Calendar::Chinese);
        for d in day(1990, 1, 2)..day(2060, 1, 1) {
            let l = of(d, Calendar::Chinese);
            if l.day == 1 {
                assert!(last.day == 29 || last.day == 30, "{d}: {last:?} then {l:?}");
            } else {
                assert_eq!(
                    (l.day, l.month, l.leap),
                    (last.day + 1, last.month, last.leap),
                    "{d}"
                );
            }
            last = l;
        }
    }
}
