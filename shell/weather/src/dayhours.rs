//! Ten days of hours for Weather's day page (R476, the pick A: a strip
//! of days with a graph), read by the X51v itself from Open-Meteo.
//!
//! Iterate, don't imitate (rule 0):
//! - **Their way.** A phone's weather app keeps the whole answer (240 hours
//!   of a dozen measures, tens of KB of JSON), builds it into objects, and
//!   asks again each time a day is opened.
//! - **Ours.** Only what the page draws is asked for, and it is read as it
//!   comes, a byte at a time ([`Reader`]: no buffer for the answer, no
//!   tree), into 108 bytes a day. The ten days are 1.1 KB, in memory and on
//!   the card alike.
//! - **Why it wins.** A day opens at once, with or without a network, and
//!   turning through the days asks nothing.
//!
//! The answer and the kept file are both hostile input: every number is
//! range-checked, a list too long is cut, and a day with an hour missing is
//! no day.

use crate::json::{local, tenths, whole};
use crate::store::crc32;
use crate::{Icon, Line, Sky};

/// Days held.
pub const DAYS: usize = crate::DAYS;
/// The kept file, at the card's root beside the forecast's (8.3).
pub const PATH: &str = "RPDH.BIN";
const MAGIC: &[u8; 4] = b"RPDH";
const VERSION: u8 = 1;
/// A day's bytes in the file.
const DAY: usize = 24 * 4 + 12;
/// The file's length: the header, the days, the checksum.
pub const FILE: usize = 32 + DAYS * DAY + 4;
/// The longest address [`url`] writes.
pub const URL: usize = 400;

/// One day, midnight to midnight.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Day {
    /// Each hour's temperature, tenths of °C.
    pub temp: [i16; 24],
    /// Each hour's chance of rain, percent.
    pub chance: [u8; 24],
    /// Each hour's icon ([`Icon::id`]).
    pub icon: [u8; 24],
    /// Sunrise and sunset, minutes after midnight (`None`: neither comes
    /// that day, or not given).
    pub sun: Option<(u16, u16)>,
    /// The day's rain, tenths of a mm.
    pub rain: u16,
    /// The day's strongest wind, tenths of km/h.
    pub wind: u16,
    /// Its strongest gust, tenths of km/h.
    pub gust: u16,
    /// Where its wind comes from, degrees.
    pub from: u16,
}

/// No sunrise or sunset.
const NO_SUN: u16 = u16::MAX;
/// An hour not given.
const NO_TEMP: i16 = i16::MIN;

impl Day {
    const EMPTY: Self = Self {
        temp: [NO_TEMP; 24],
        chance: [0; 24],
        icon: [Icon::Unknown.id(); 24],
        sun: None,
        rain: 0,
        wind: 0,
        gust: 0,
        from: 0,
    };

    /// Every hour came.
    fn whole(&self) -> bool {
        self.temp.iter().all(|&t| t != NO_TEMP)
    }

    /// The lowest and highest hour.
    #[must_use]
    pub fn range(&self) -> (i16, i16) {
        self.temp
            .iter()
            .fold((i16::MAX, i16::MIN), |(lo, hi), &t| (lo.min(t), hi.max(t)))
    }

    /// The day's longest run of wet hours: its first hour, the hour it is
    /// over (24: midnight), and the heaviest sky in it.
    #[must_use]
    pub fn wet(&self) -> Option<(u8, u8, Icon)> {
        let mut best: Option<(u8, u8, Icon)> = None;
        let mut run: Option<(u8, Icon)> = None;
        for h in 0..=24u8 {
            let i = self
                .icon
                .get(usize::from(h))
                .map(|&i| Icon::from_id(i))
                .filter(|&i| weight(i) > 0);
            match (i, run) {
                (Some(i), None) => run = Some((h, i)),
                (Some(i), Some((a, w))) if weight(i) > weight(w) => run = Some((a, i)),
                (None, Some((a, w))) => {
                    if best.is_none_or(|(x, y, _)| h - a > y - x) {
                        best = Some((a, h, w));
                    }
                    run = None;
                }
                _ => {}
            }
        }
        best
    }

    fn bytes(&self, b: &mut [u8]) {
        for (h, o) in b[..96].as_chunks_mut::<4>().0.iter_mut().enumerate() {
            o[..2].copy_from_slice(&self.temp[h].to_le_bytes());
            (o[2], o[3]) = (self.chance[h], self.icon[h]);
        }
        let (up, down) = self.sun.unwrap_or((NO_SUN, NO_SUN));
        for (o, v) in b[96..DAY]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip([up, down, self.rain, self.wind, self.gust, self.from])
        {
            o.copy_from_slice(&v.to_le_bytes());
        }
    }

    fn of(b: &[u8]) -> Self {
        let mut d = Self::EMPTY;
        for (h, o) in b[..96].as_chunks::<4>().0.iter().enumerate() {
            d.temp[h] = i16::from_le_bytes([o[0], o[1]]);
            d.chance[h] = o[2].min(100);
            d.icon[h] = Icon::from_id(o[3]).id();
        }
        let v = |i: usize| u16::from_le_bytes([b[96 + 2 * i], b[97 + 2 * i]]);
        d.sun = Some((v(0), v(1))).filter(|s| s.0 < 1440 && s.1 < 1440);
        (d.rain, d.wind, d.gust, d.from) = (v(2), v(3), v(4), v(5) % 360);
        d
    }
}

/// How much an icon's rain or snow says about its day (0: dry).
const fn weight(i: Icon) -> u8 {
    match i {
        Icon::Drizzle => 1,
        Icon::ShowersDay | Icon::ShowersNight | Icon::SnowShowersDay | Icon::SnowShowersNight => 2,
        Icon::LightRain | Icon::LightSnow => 3,
        Icon::HeavyRain | Icon::HeavySnow | Icon::Sleet => 4,
        Icon::FreezingRain => 5,
        Icon::Thunder | Icon::ThunderHail => 6,
        _ => 0,
    }
}

/// Whether what falls from `i` is snow.
#[must_use]
pub const fn snows(i: Icon) -> bool {
    matches!(
        i,
        Icon::LightSnow | Icon::HeavySnow | Icon::SnowShowersDay | Icon::SnowShowersNight
    )
}

/// What falls from `i`, in a word.
#[must_use]
pub const fn falls(i: Icon) -> &'static [u8] {
    match i {
        Icon::Drizzle => b"Drizzle",
        Icon::ShowersDay | Icon::ShowersNight => b"Showers",
        Icon::FreezingRain => b"Freezing rain",
        Icon::Sleet => b"Sleet",
        Icon::Thunder | Icon::ThunderHail => b"Thunderstorms",
        _ if snows(i) => b"Snow",
        _ => b"Rain",
    }
}

/// The ten days for one place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DayHours {
    /// The place, thousandths of a degree.
    pub lat: i32,
    /// Its longitude, thousandths of a degree.
    pub lon: i32,
    /// The first day (local days since 1970).
    pub first: i32,
    /// The days in a row that came whole.
    n: u8,
    days: [Day; DAYS],
}

impl DayHours {
    /// None held.
    pub const EMPTY: Self = Self {
        lat: 0,
        lon: 0,
        first: 0,
        n: 0,
        days: [Day::EMPTY; DAYS],
    };

    /// Whether these are the hours of the place at `lat`, `lon`.
    #[must_use]
    pub fn holds(&self, lat: i32, lon: i32) -> bool {
        self.n > 0 && (self.lat, self.lon) == (lat, lon)
    }

    /// The forecast's day `k` (of weekday `weekday`) here, and its date
    /// (local days since 1970). A forecast and its hours can come on the two
    /// sides of a midnight: matched by the weekday, a few days either way.
    #[must_use]
    pub fn day(&self, k: usize, weekday: u8) -> Option<(&Day, i32)> {
        let at = self.first.checked_add(i32::try_from(k).ok()?)?;
        // 1 January 1970 was a Thursday (0 is Monday).
        let mut off = (i32::from(weekday) - (at + 3).rem_euclid(7)).rem_euclid(7);
        if off > 3 {
            off -= 7;
        }
        let i = usize::try_from(i32::try_from(k).ok()? + off).ok()?;
        let d = self.days[..usize::from(self.n)].get(i)?;
        Some((d, at + off))
    }

    /// The file kept on the card, written into `b` (never on the stack:
    /// it is 1.1 KB under a card write).
    pub fn write(&self, b: &mut [u8; FILE]) {
        b.fill(0);
        b[..4].copy_from_slice(MAGIC);
        (b[4], b[5]) = (VERSION, self.n);
        for (o, v) in b[8..20]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip([self.lat, self.lon, self.first])
        {
            o.copy_from_slice(&v.to_le_bytes());
        }
        for (o, d) in b[32..].as_chunks_mut::<DAY>().0.iter_mut().zip(&self.days) {
            d.bytes(o);
        }
        let c = crc32(&b[..FILE - 4]);
        b[FILE - 4..].copy_from_slice(&c.to_le_bytes());
    }

    /// A kept file read into `self`: `false`, and nothing held, unless it
    /// is whole.
    pub fn read(&mut self, b: &[u8]) -> bool {
        self.n = 0;
        let word = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        if b.len() != FILE
            || &b[..4] != MAGIC
            || b[4] != VERSION
            || word(FILE - 4) != crc32(&b[..FILE - 4])
        {
            return false;
        }
        (self.lat, self.lon, self.first) = (word(8) as i32, word(12) as i32, word(16) as i32);
        for (d, o) in self
            .days
            .iter_mut()
            .zip(b[32..].as_chunks::<DAY>().0.iter())
        {
            *d = Day::of(o);
        }
        self.count();
        self.n = self.n.min(b[5]);
        self.n > 0
    }

    /// Counts the whole days from the first, and those only are shown.
    fn count(&mut self) {
        self.n = self.days.iter().take_while(|d| d.whole()).count() as u8;
        // (a date no clock has: no hours either)
        if !(0..100_000).contains(&self.first) {
            self.n = 0;
        }
    }
}

/// A local day number as year, month (1 to 12) and day (Howard Hinnant's
/// `civil_from_days`).
#[must_use]
pub const fn date(days: i32) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    (yoe + era * 400 + (m <= 2) as i32, m, d)
}

/// The address the hours of `lat`, `lon` (thousandths of a degree) are read
/// from, into `out`: its length. The place goes over TLS, end to end.
pub fn url(lat: i32, lon: i32, out: &mut [u8; URL]) -> usize {
    let mut n = 0;
    let mut put = |b: &[u8]| {
        let k = b.len().min(out.len() - n);
        out[n..n + k].copy_from_slice(&b[..k]);
        n += k;
    };
    let degrees = |v: i32| {
        let a = v.unsigned_abs();
        let f = a % 1000;
        Line::new()
            .push(if v < 0 { b"-" } else { b"" })
            .num((a / 1000) as i32)
            .push(if f < 10 {
                b".00"
            } else if f < 100 {
                b".0"
            } else {
                b"."
            })
            .num(f as i32)
    };
    put(b"https://api.open-meteo.com/v1/forecast?latitude=");
    put(degrees(lat).as_bytes());
    put(b"&longitude=");
    put(degrees(lon).as_bytes());
    put(b"&hourly=temperature_2m,precipitation_probability,weather_code,cloud_cover");
    put(b"&daily=sunrise,sunset,precipitation_sum,wind_speed_10m_max,wind_gusts_10m_max");
    put(b",wind_direction_10m_dominant&forecast_days=10&timezone=auto&timeformat=unixtime");
    n
}

/// Which object a number is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum In {
    Top,
    Hourly,
    Daily,
    Other,
}

/// The list a number is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    None,
    Time,
    Temp,
    Chance,
    Code,
    Cover,
    Up,
    Down,
    Rain,
    Wind,
    Gust,
    From,
}

/// The longest key looked at (`wind_direction_10m_dominant` is 27).
const KEY: usize = 28;

/// Open-Meteo's answer read as it comes: a byte in, a number out to its
/// place. It keeps the last key and the number under way, nothing else.
pub struct Reader {
    key: [u8; KEY],
    key_n: u8,
    string: bool,
    escaped: bool,
    depth: u8,
    section: In,
    list: List,
    at: u16,
    /// The number under way, thousandths; its sign; its decimals so far.
    num: Option<i64>,
    minus: bool,
    decimals: Option<u8>,
    /// Something in it isn't a plain number's.
    odd: bool,
    /// The place's minutes from UTC, once given.
    offset: Option<i64>,
    ended: bool,
    failed: bool,
    dated: bool,
}

impl Reader {
    /// At the answer's start.
    pub const START: Self = Self {
        key: [0; KEY],
        key_n: 0,
        string: false,
        escaped: false,
        depth: 0,
        section: In::Other,
        list: List::None,
        at: 0,
        num: None,
        minus: false,
        decimals: None,
        odd: false,
        offset: None,
        ended: false,
        failed: false,
        dated: false,
    };

    /// The next bytes, into `out` (which [`Self::begin`] emptied).
    // Read once every few hours, network-bound (cold): built for size
    // (ADR-0005 rule 8).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn feed(&mut self, bytes: &[u8], out: &mut DayHours) {
        for &c in bytes {
            if self.failed {
                return;
            }
            self.byte(c, out);
        }
    }

    /// Starts an answer for the place at `lat`, `lon`.
    pub fn begin(&mut self, lat: i32, lon: i32, out: &mut DayHours) {
        *self = Self::START;
        (out.lat, out.lon, out.first, out.n) = (lat, lon, 0, 0);
        out.days.fill(Day::EMPTY);
    }

    /// Nothing more is to be read of it.
    #[must_use]
    pub const fn over(&self) -> bool {
        self.ended || self.failed
    }

    /// The answer is over: whether it held at least one whole day.
    pub fn end(&self, out: &mut DayHours) -> bool {
        if self.ended && !self.failed && self.dated {
            out.count();
        } else {
            out.n = 0;
        }
        out.n > 0
    }

    fn byte(&mut self, c: u8, out: &mut DayHours) {
        if self.string {
            if self.escaped {
                self.escaped = false;
            } else if c == b'\\' {
                self.escaped = true;
            } else if c == b'"' {
                self.string = false;
                return;
            }
            // (a key too long is none of ours: its count says so)
            if let Some(k) = self.key.get_mut(usize::from(self.key_n)) {
                *k = c;
            }
            self.key_n = self.key_n.saturating_add(1);
            return;
        }
        match c {
            b'"' => (self.string, self.key_n) = (true, 0),
            b'{' | b'[' => {
                if self.ended || self.depth >= 8 {
                    self.failed = true;
                    return;
                }
                self.depth += 1;
                self.clear();
                match (self.depth, c) {
                    (1, b'{') => self.section = In::Top,
                    (2, b'{') => {
                        self.section = match self.word() {
                            b"hourly" => In::Hourly,
                            b"daily" => In::Daily,
                            _ => In::Other,
                        }
                    }
                    (3, b'[') => (self.list, self.at) = (self.list_named(), 0),
                    _ => self.list = List::None,
                }
            }
            b'}' | b']' => {
                self.number(out);
                self.list = List::None;
                match self.depth.checked_sub(1) {
                    Some(d) => self.depth = d,
                    None => self.failed = true,
                }
                if self.depth == 1 {
                    self.section = In::Top;
                }
                self.ended = self.depth == 0;
            }
            b',' => {
                self.number(out);
                self.at = self.at.saturating_add(1);
            }
            b':' => self.clear(),
            b'-' if self.num.is_none() => self.minus = true,
            b'0'..=b'9' => {
                let d = i64::from(c - b'0');
                match &mut self.decimals {
                    None => {
                        let n = self.num.unwrap_or(0);
                        // (past any number here: refused, never wrapped)
                        self.odd |= n > 1 << 50;
                        if !self.odd {
                            self.num = Some(n * 10 + d * 1000);
                        }
                    }
                    Some(k) => {
                        const PLACE: [i64; 3] = [100, 10, 1];
                        if let (Some(p), Some(n)) = (PLACE.get(usize::from(*k)), &mut self.num) {
                            *n += d * p;
                        }
                        *k = k.saturating_add(1);
                    }
                }
            }
            b'.' if self.num.is_some() && self.decimals.is_none() => self.decimals = Some(0),
            b' ' | b'\n' | b'\r' | b'\t' => {}
            // `null`, an exponent, anything else: no number.
            _ => self.odd = true,
        }
    }

    fn word(&self) -> &[u8] {
        self.key.get(..usize::from(self.key_n)).unwrap_or(b"")
    }

    fn clear(&mut self) {
        (self.num, self.minus, self.decimals, self.odd) = (None, false, None, false);
    }

    fn list_named(&self) -> List {
        match (self.section, self.word()) {
            (In::Hourly, b"temperature_2m") => List::Temp,
            (In::Hourly, b"precipitation_probability") => List::Chance,
            (In::Hourly, b"weather_code") => List::Code,
            (In::Hourly, b"cloud_cover") => List::Cover,
            (In::Daily, b"time") => List::Time,
            (In::Daily, b"sunrise") => List::Up,
            (In::Daily, b"sunset") => List::Down,
            (In::Daily, b"precipitation_sum") => List::Rain,
            (In::Daily, b"wind_speed_10m_max") => List::Wind,
            (In::Daily, b"wind_gusts_10m_max") => List::Gust,
            (In::Daily, b"wind_direction_10m_dominant") => List::From,
            _ => List::None,
        }
    }

    /// The number under way is over: to its place.
    fn number(&mut self, out: &mut DayHours) {
        let v = self
            .num
            .filter(|_| !self.odd)
            .map(|n| if self.minus { -n } else { n });
        self.clear();
        if v.is_none() {
            return;
        }
        if self.depth == 1 && self.word() == b"utc_offset_seconds" {
            self.offset = whole(v, -16 * 3600, 16 * 3600).map(|s| s / 60);
        }
        if self.depth != 3 || self.list == List::None {
            return;
        }
        let at = usize::from(self.at);
        // The hours start at the place's midnight, 24 a day (the answer's
        // offset is one for all its days).
        if self.section == In::Hourly {
            let (d, h) = (at / 24, at % 24);
            let Some(d) = out.days.get_mut(d) else { return };
            match self.list {
                List::Temp => d.temp[h] = tenths(v, -900, 700).unwrap_or(NO_TEMP),
                List::Chance => d.chance[h] = whole(v, 0, 100).unwrap_or(0) as u8,
                // The code and the cover become the hour's icon: the code
                // comes first, as they were asked for.
                List::Code => {
                    if let Some(c) = whole(v, 0, 99) {
                        d.icon[h] = icon(c as u8, 0).id();
                    }
                }
                List::Cover
                    if d.icon[h] == Icon::Cloudy.id()
                        && whole(v, 0, 100).is_some_and(|c| c as u8 >= crate::OVERCAST_COVER) =>
                {
                    d.icon[h] = Icon::Overcast.id();
                }
                _ => {}
            }
            return;
        }
        let Some(d) = out.days.get_mut(at) else {
            return;
        };
        let speed = || tenths(v, 0, 5000).unwrap_or(0) as u16;
        // A sunrise or a sunset, as minutes of its own day.
        let sun = || Some(local(whole(v, 1, 1 << 40)?, self.offset?).1);
        match self.list {
            List::Time if at == 0 => {
                if let (Some(e), Some(o)) = (whole(v, 0, 1 << 40), self.offset)
                    && let Ok(day) = i32::try_from(local(e, o).0)
                {
                    (out.first, self.dated) = (day, true);
                }
            }
            List::Up => d.sun = sun().map(|m| (m, NO_SUN)),
            List::Down => {
                d.sun = match (d.sun, sun()) {
                    (Some((up, _)), Some(down)) => Some((up, down)),
                    _ => None,
                };
                // The hours outside the two are the night's.
                if let Some((up, down)) = d.sun {
                    for (h, i) in d.icon.iter_mut().enumerate() {
                        let m = h as u16 * 60 + 30;
                        if m < up || m >= down {
                            *i = by_night(Icon::from_id(*i)).id();
                        }
                    }
                }
            }
            List::Rain => d.rain = tenths(v, 0, 20_000).unwrap_or(0) as u16,
            List::Wind => d.wind = speed(),
            List::Gust => d.gust = speed(),
            List::From => d.from = whole(v, 0, 360).unwrap_or(0) as u16 % 360,
            _ => {}
        }
    }
}

fn icon(wmo: u8, cover: u8) -> Icon {
    Icon::of(Sky {
        wmo,
        night: false,
        cover,
        wind: 0,
    })
}

/// The night's picture of a day's icon.
const fn by_night(i: Icon) -> Icon {
    match i {
        Icon::ClearDay => Icon::ClearNight,
        Icon::PartlyDay => Icon::PartlyNight,
        Icon::ShowersDay => Icon::ShowersNight,
        Icon::SnowShowersDay => Icon::SnowShowersNight,
        i => i,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;
    use std::string::String;
    use std::vec::Vec;

    /// An answer in Open-Meteo's shape: Wednesday 9 December 2026 on, in
    /// Seattle; Thursday rains from noon to 5 PM.
    fn answer() -> String {
        // midnight of 9 December in Seattle (UTC-8)
        let day0 = 20_796i64 * 86_400 + 8 * 3600;
        let list =
            |n: usize, f: &dyn Fn(usize) -> String| (0..n).map(f).collect::<Vec<_>>().join(",");
        let mut s = String::from(
            r#"{"latitude":47.6,"longitude":-122.33,"generationtime_ms":0.2,"utc_offset_seconds":-28800,"timezone":"America/Los_Angeles","elevation":59.0,"hourly_units":{"time":"unixtime","temperature_2m":"°C"},"hourly":{"#,
        );
        let wet = |i: usize| (36..41).contains(&i);
        write!(
            s,
            r#""time":[{}],"temperature_2m":[{}],"precipitation_probability":[{}],"weather_code":[{}],"cloud_cover":[{}]}},"#,
            list(240, &|i| std::format!("{}", day0 + i as i64 * 3600)),
            list(240, &|i| std::format!("{:.1}", 5.0 + (i % 24) as f32 / 4.0)),
            list(240, &|i| if wet(i) { "80".into() } else { "5".into() }),
            list(240, &|i| if wet(i) { "63".into() } else { "3".into() }),
            list(240, &|i| if i % 2 == 0 { "100".into() } else { "60".into() }),
        )
        .unwrap();
        write!(
            s,
            r#""daily_units":{{"time":"unixtime"}},"daily":{{"time":[{}],"sunrise":[{}],"sunset":[{}],"precipitation_sum":[{}],"wind_speed_10m_max":[{}],"wind_gusts_10m_max":[{}],"wind_direction_10m_dominant":[{}]}}}}"#,
            list(10, &|i| std::format!("{}", day0 + i as i64 * 86_400)),
            list(10, &|i| std::format!("{}", day0 + i as i64 * 86_400 + 471 * 60)),
            list(10, &|i| std::format!("{}", day0 + i as i64 * 86_400 + 979 * 60)),
            list(10, &|i| if i == 1 { "10.20".into() } else { "0.00".into() }),
            list(10, &|_| "19.3".into()),
            list(10, &|_| "38.6".into()),
            list(10, &|_| "225".into()),
        )
        .unwrap();
        s
    }

    fn read(b: &[u8], by: usize) -> Option<DayHours> {
        let (mut r, mut out) = (Reader::START, DayHours::EMPTY);
        r.begin(47_606, -122_332, &mut out);
        for c in b.chunks(by) {
            r.feed(c, &mut out);
        }
        r.end(&mut out).then_some(out)
    }

    #[test]
    fn ten_days_are_read_whole_however_the_answer_is_cut() {
        let a = answer();
        let got = read(a.as_bytes(), usize::MAX).unwrap();
        assert_eq!(got.n, 10);
        assert_eq!(date(got.first), (2026, 12, 9));
        assert!(got.holds(47_606, -122_332) && !got.holds(47_607, -122_332));
        // Thursday, the forecast's second day.
        let (d, at) = got.day(1, 3).unwrap();
        assert_eq!(date(at), (2026, 12, 10));
        assert_eq!((d.temp[0], d.temp[23]), (50, 108));
        assert_eq!(d.wet(), Some((12, 17, Icon::HeavyRain)));
        assert_eq!((d.chance[11], d.chance[12]), (5, 80));
        assert_eq!(d.sun, Some((471, 979)));
        assert_eq!((d.rain, d.wind, d.gust, d.from), (102, 193, 386, 225));
        assert_eq!(Icon::from_id(d.icon[0]), Icon::Overcast);
        assert_eq!(Icon::from_id(d.icon[1]), Icon::Cloudy);
        // Cut anywhere, the same.
        for by in [1, 2, 7, 64, 1000] {
            assert_eq!(read(a.as_bytes(), by), Some(got), "{by} at a time");
        }
    }

    #[test]
    fn the_mock_ups_day_reads_as_it_is_drawn() {
        // Made, not recorded: the picked picture's own numbers in the
        // server's shape (the shell's tests and the previews draw it).
        let got = read(
            include_bytes!("../tests/data/open-meteo-days-made.json"),
            2048,
        )
        .unwrap();
        let (d, at) = got.day(1, 3).unwrap();
        assert_eq!(date(at), (2026, 12, 10));
        assert_eq!(d.wet(), Some((12, 17, Icon::LightRain)));
        assert_eq!(d.sun, Some((7 * 60 + 51, 16 * 60 + 19)));
        assert_eq!(
            got.day(7, 2).unwrap().0.wet().map(|w| w.0..w.1),
            Some(0..24)
        );
    }

    #[test]
    fn a_day_is_found_by_its_weekday_across_midnight() {
        let got = read(answer().as_bytes(), 512).unwrap();
        // The forecast came after midnight: its first day is Thursday.
        assert_eq!(date(got.day(0, 3).unwrap().1), (2026, 12, 10));
        // Before it: Tuesday isn't held, and its Wednesday is the first.
        assert!(got.day(0, 1).is_none());
        assert_eq!(date(got.day(1, 2).unwrap().1), (2026, 12, 9));
        assert!(got.day(9, 4).is_some_and(|d| date(d.1) == (2026, 12, 18)));
        assert!(got.day(9, 5).is_none(), "past the last");
    }

    #[test]
    fn the_file_reads_back_and_no_damaged_one_is_used() {
        let got = read(answer().as_bytes(), 512).unwrap();
        let mut f = [0xA5; FILE];
        got.write(&mut f);
        let mut back = DayHours::EMPTY;
        assert!(back.read(&f));
        assert_eq!(back, got);
        for i in 0..f.len() {
            let mut d = f;
            d[i] ^= 0x10;
            assert!(!back.read(&d) && back.day(0, 2).is_none(), "byte {i}");
        }
        for n in 0..f.len() {
            assert!(!back.read(&f[..n]), "cut at {n}");
        }
    }

    #[test]
    fn a_hostile_answer_is_refused_never_trusted() {
        let a = answer();
        // Cut anywhere: no days.
        for n in (0..a.len()).step_by(37) {
            assert_eq!(read(&a.as_bytes()[..n], 64), None, "cut at {n}");
        }
        // Any byte changed: read or refused, every value still in range.
        for i in (0..a.len()).step_by(3) {
            for x in [b'9', b'[', b'"', 0xFF] {
                let mut b = a.clone().into_bytes();
                b[i] = x;
                if let Some(g) = read(&b, 256) {
                    for d in &g.days[..usize::from(g.n)] {
                        assert!(d.temp.iter().all(|t| (-900..=700).contains(t)));
                        assert!(d.chance.iter().all(|c| *c <= 100) && d.from < 360);
                    }
                }
            }
        }
        // An hour missing: that day and those after it are none.
        let holed = a.replacen("\"temperature_2m\":[5.0,", "\"temperature_2m\":[null,", 1);
        assert_eq!(read(holed.as_bytes(), 64), None);
        // Nested past anything it sends, and a number past any.
        assert_eq!(read("[".repeat(300).as_bytes(), 7), None);
        let long = a.replacen("-28800", &"9".repeat(400), 1);
        assert_eq!(read(long.as_bytes(), 64), None);
    }

    #[test]
    fn the_address_fits_and_names_the_place() {
        let mut b = [0u8; URL];
        let n = url(-33_009, 151_070, &mut b);
        let s = core::str::from_utf8(&b[..n]).unwrap();
        assert!(s.contains("latitude=-33.009&longitude=151.070&"), "{s}");
        assert!(s.ends_with("timeformat=unixtime"), "{s}");
    }

    #[test]
    fn dates_are_the_calendars() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(19_782), (2024, 2, 29));
        assert_eq!(date(20_818), (2026, 12, 31));
    }
}
