//! The weather model the shell shares (docs/design/weather-flows.md): the
//! home screen's hero, the desktop widget and the Weather app all read one
//! [`Forecast`], so they can never disagree.
//!
//! - **Stored in one unit, shown in the user's.** Temperatures in tenths of
//!   a degree Celsius, wind in tenths of km/h; [`Region`] turns them into
//!   what the user reads (US customary by default, metric a setting away:
//!   the international rule). Rounding is half away from zero, both ways,
//!   so a reading converted and shown never jumps by a degree.
//! - **Conditions are WMO codes** (WMO 4677, as the open feeds send them),
//!   turned into an icon-pack id ([`Icon`], the 22 names of weather.md) by
//!   one table, so any pack fits and any source fits.
//! - **No allocation, no floats** (`no_std`, the X51v has no FPU); text goes
//!   into a small fixed [`Line`].
//!
//! Iterate, don't imitate (CLAUDE.md rule 0): Windows Mobile had no weather
//! app; SPB's and HTC's drew one fixed set from one source in one unit.
//! Ours keeps the source's codes and the user's units apart, so a new
//! source, a new pack or a new region is one table, not a new app.

#![cfg_attr(not(any(test, feature = "pc")), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

pub mod alerts;
pub mod dayhours;
pub mod fcard;
mod json;
pub mod mapcard;
pub mod maplayers;
pub mod open_meteo;
pub mod png;
pub mod radar;
pub mod rprn;
mod sample;
pub mod settings;
pub mod store;
pub mod streetkeep;
pub mod streetmap;
pub mod streetnames;
pub mod streets;
pub mod tempest;
pub mod tiles;
pub use sample::sample;

/// The pack icons the sample forecast uses, sorted: the test image bakes
/// only these (tools/shell-assets/icons.py reads this list), so it carries
/// seven small pictures, not 22 (the lean rule).
pub const SAMPLE_ICONS: [u8; 7] = [1, 2, 3, 4, 5, 9, 12];
/// Of those, the ones drawn at the forecast cards' size (the next five days
/// and the reading now): the night icons only ever show in rows.
pub const SAMPLE_CARD_ICONS: [u8; 5] = [1, 3, 5, 9, 12];

/// The degree sign in the shell's small fonts (DEL's slot,
/// tools/shell-assets/fonts.py).
pub const DEG: u8 = 0x7F;
/// The degree sign in the big digits' font, right after its colon (that
/// font is digits only, and holds no more slots than it draws).
pub const DEG_BIG: u8 = b';';

// ---- Text ---------------------------------------------------------------

/// A short line of text built without allocating (40 bytes, more than the
/// longest line the screens show).
#[derive(Clone, Copy)]
pub struct Line {
    buf: [u8; 40],
    n: usize,
}

impl Line {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self { buf: [0; 40], n: 0 }
    }

    /// Adds bytes (what doesn't fit is dropped). Kept out of line: the
    /// screens call it dozens of times, and one copy keeps the image lean.
    #[must_use]
    #[inline(never)]
    pub fn push(mut self, s: &[u8]) -> Self {
        for &b in s {
            if self.n < self.buf.len() {
                self.buf[self.n] = b;
                self.n += 1;
            }
        }
        self
    }

    /// Adds an unsigned whole number past `i32` (a Unix time past 2038,
    /// to 2106) with 32-bit division only: the high digits through
    /// [`Self::num`], the low five padded.
    #[must_use]
    pub fn wide(self, v: u32) -> Self {
        let (hi, lo) = (v / 100_000, v % 100_000);
        if hi == 0 {
            return self.num(lo as i32);
        }
        let mut s = self.num(hi as i32);
        let mut d = 10_000;
        while d > 0 {
            s = s.push(&[b'0' + (lo / d % 10) as u8]);
            d /= 10;
        }
        s
    }

    /// Adds a whole number.
    #[must_use]
    #[inline(never)]
    pub fn num(self, v: i32) -> Self {
        let mut digits = [0u8; 11];
        let mut i = digits.len();
        let mut u = v.unsigned_abs();
        loop {
            i -= 1;
            digits[i] = b'0' + (u % 10) as u8;
            u /= 10;
            if u == 0 {
                break;
            }
        }
        let s = if v < 0 { self.push(b"-") } else { self };
        s.push(&digits[i..])
    }

    /// The text.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.n]
    }
}

/// A name kept by value (a place, a region, a station): up to 32 bytes
/// of UTF-8. A source's text goes in by [`Name::from_text`]: escapes undone,
/// `Zürich` as it is written (R1128; folded to `Zurich` while the screens'
/// fonts were ASCII), and what no screen draws is dropped, so a hostile
/// name can't carry control bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Name {
    buf: [u8; 32],
    n: u8,
}

impl core::fmt::Debug for Name {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

impl Name {
    /// Empty.
    pub const EMPTY: Self = Self { buf: [0; 32], n: 0 };

    /// `s` as it is (a name in the code: ASCII), cut at 32 bytes.
    #[must_use]
    pub const fn new(s: &str) -> Self {
        let b = s.as_bytes();
        let mut out = Self::EMPTY;
        while (out.n as usize) < b.len() && (out.n as usize) < out.buf.len() {
            out.buf[out.n as usize] = b[out.n as usize];
            out.n += 1;
        }
        out
    }

    /// A source's text (a JSON string's raw bytes).
    #[must_use]
    pub fn from_text(raw: &[u8]) -> Self {
        let mut out = Self::EMPTY;
        out.n = text_into(raw, &mut out.buf) as u8;
        // No leading or trailing spaces.
        let t = out.as_str().trim();
        Self::new_bytes(t.as_bytes())
    }

    fn new_bytes(b: &[u8]) -> Self {
        let mut out = Self::EMPTY;
        let n = b.len().min(out.buf.len());
        out.buf[..n].copy_from_slice(&b[..n]);
        out.n = n as u8;
        out
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // Only whole letters are ever stored.
        core::str::from_utf8(&self.buf[..usize::from(self.n)]).unwrap_or("")
    }

    /// The bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..usize::from(self.n)]
    }

    /// Whether it is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }
}

/// `raw` (a JSON string's raw bytes) into `out`: escapes undone (a line
/// break a space), runs of spaces kept to one, and only what the screens
/// draw ([`drawn`]), each letter whole or not at all; the bytes written.
pub(crate) fn text_into(raw: &[u8], out: &mut [u8]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < raw.len() {
        let hex = |at: usize| {
            raw.get(at..at + 4)
                .and_then(|h| core::str::from_utf8(h).ok())
                .and_then(|h| u32::from_str_radix(h, 16).ok())
        };
        let (cp, step) = match (raw[i], raw.get(i + 1)) {
            (b'\\', Some(b'u')) => (hex(i + 2), 6),
            (b'\\', Some(&e @ (b'"' | b'/' | b'\\'))) => (Some(u32::from(e)), 2),
            (b'\\', Some(b'n' | b't')) => (Some(0x20), 2),
            (b'\\', _) => (None, 2),
            (c, _) => {
                let long = match c {
                    0xC2..=0xDF => 2,
                    0xE0..=0xEF => 3,
                    0xF0..=0xF4 => 4,
                    _ => 1,
                };
                let ch = raw
                    .get(i..i + long)
                    .and_then(|b| core::str::from_utf8(b).ok())
                    .and_then(|s| s.chars().next());
                // (a letter cut short: its first byte alone is passed)
                (ch.map(u32::from), if ch.is_some() { long } else { 1 })
            }
        };
        i += step;
        let Some(c) = cp.map(plain).filter(|&c| drawn(c)).and_then(char::from_u32) else {
            continue;
        };
        if c == ' ' && n > 0 && out[n - 1] == b' ' {
            continue;
        }
        let Some(to) = out.get_mut(n..n + c.len_utf8()) else {
            break;
        };
        c.encode_utf8(to);
        n += c.len_utf8();
    }
    n
}

/// Vietnamese's letters, which the fonts don't have, as their plain letter
/// (Hà Nội is `Hà Noi`, not `Hà Ni`); any other character as it is.
const fn plain(c: u32) -> u32 {
    let big = match c {
        0x1A0 | 0x1A1 | 0x1ECC..=0x1EE3 => b'O',
        0x1AF | 0x1B0 | 0x1EE4..=0x1EF1 => b'U',
        0x1EA0..=0x1EB7 => b'A',
        0x1EB8..=0x1EC7 => b'E',
        0x1EC8..=0x1ECB => b'I',
        0x1EF4..=0x1EF9 => b'Y',
        _ => return c,
    };
    // the capital is the even one, but for ư's pair
    let small = if c == 0x1AF || c == 0x1B0 {
        c == 0x1B0
    } else {
        c & 1 == 1
    };
    big as u32 + if small { 0x20 } else { 0 }
}

/// Whether the screens' fonts draw `c` (docs/design/accents.md: ASCII,
/// Europe's Latin alphabets with their signs, Greek and Cyrillic; the shell's
/// `weather_keeps_what_the_fonts_draw` holds it to them): never a control byte, never
/// a mark that turns the text round.
const fn drawn(c: u32) -> bool {
    matches!(c,
        0x20..=0x7E
        | 0xA1..=0xAC
        | 0xAE..=0x131
        | 0x134..=0x148
        | 0x14A..=0x17E
        | 0x192
        | 0x386
        | 0x388..=0x38A
        | 0x38C
        | 0x38E..=0x3A1
        | 0x3A3..=0x3CE
        | 0x400..=0x45F
        | 0x490..=0x491
        | 0x218..=0x21B
        | 0x1E80..=0x1E85
        | 0x1E9E
        | 0x1EF2..=0x1EF3
        | 0x2013..=0x2014
        | 0x2018..=0x201A
        | 0x201C..=0x201E
        | 0x2020..=0x2022
        | 0x2026
        | 0x2030
        | 0x2039..=0x203A
        | 0x20AC
        | 0x2122
    )
}

impl Default for Line {
    fn default() -> Self {
        Self::new()
    }
}

/// `a / b` rounded half away from zero (`b` > 0).
const fn div_round(a: i32, b: i32) -> i32 {
    if a >= 0 {
        (a + b / 2) / b
    } else {
        -((-a + b / 2) / b)
    }
}

// ---- Units and regions --------------------------------------------------

/// Temperature unit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Temp {
    /// Degrees Fahrenheit.
    F,
    /// Degrees Celsius.
    C,
}

/// Wind speed unit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wind {
    /// Miles per hour.
    Mph,
    /// Kilometres per hour.
    Kmh,
    /// Metres per second (the Nordic countries' habit).
    Ms,
}

/// How the user reads numbers and times: units and the clock. US customary
/// is the default (the user is in America); everything else is a setting.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Region {
    /// Temperature.
    pub temp: Temp,
    /// Wind.
    pub wind: Wind,
    /// 12-hour clock with AM and PM.
    pub clock12: bool,
    /// Dates month first ("Jan 1") and weeks from Sunday, as the US and
    /// Canada write them; else "1 Jan" and weeks from Monday.
    pub month_first: bool,
}

impl Region {
    /// US customary: °F, mph, 12-hour clock, month first.
    pub const US: Self = Self {
        temp: Temp::F,
        wind: Wind::Mph,
        clock12: true,
        month_first: true,
    };
    /// Metric: °C, km/h, 24-hour clock, day first.
    pub const METRIC: Self = Self {
        temp: Temp::C,
        wind: Wind::Kmh,
        clock12: false,
        month_first: false,
    };

    /// A temperature (tenths of °C) as a whole number in this region's unit.
    #[must_use]
    pub const fn degrees(&self, c10: i16) -> i32 {
        let c10 = c10 as i32;
        match self.temp {
            Temp::C => div_round(c10, 10),
            Temp::F => div_round(c10 * 9 + 1600, 50),
        }
    }

    /// "72°".
    #[must_use]
    #[inline(never)]
    pub fn temp(&self, c10: i16) -> Line {
        Line::new().num(self.degrees(c10)).push(&[DEG])
    }

    /// A wind speed (tenths of km/h) as a whole number in this region's unit.
    #[must_use]
    pub const fn wind_speed(&self, kmh10: u16) -> i32 {
        let k = kmh10 as i32;
        match self.wind {
            Wind::Kmh => div_round(k, 10),
            // 1 mile = 1.609344 km.
            Wind::Mph => div_round(k * 1000, 16093),
            Wind::Ms => div_round(k * 10, 360),
        }
    }

    /// "8 mph NW".
    #[must_use]
    #[inline(never)]
    pub fn wind(&self, kmh10: u16, from_deg: u16) -> Line {
        let unit: &[u8] = match self.wind {
            Wind::Mph => b" mph ",
            Wind::Kmh => b" km/h ",
            Wind::Ms => b" m/s ",
        };
        Line::new()
            .num(self.wind_speed(kmh10))
            .push(unit)
            .push(compass(from_deg))
    }

    /// A time of day: "6 PM" or "18:00" (`with_minutes` adds ":05" on the
    /// 12-hour clock).
    #[must_use]
    #[inline(never)]
    pub fn time(&self, hour: u8, minute: u8, with_minutes: bool) -> Line {
        let (h, m) = (hour % 24, minute % 60);
        if self.clock12 {
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            let mut l = Line::new().num(i32::from(h12));
            if with_minutes {
                l = l.push(b":").push(&two(m));
            }
            l.push(if h < 12 { b" AM" } else { b" PM" })
        } else {
            Line::new().push(&two(h)).push(b":").push(&two(m))
        }
    }
}

/// Two digits.
fn two(n: u8) -> [u8; 2] {
    let n = n % 100;
    [b'0' + n / 10, b'0' + n % 10]
}

/// The compass point a wind blows from (16 points).
#[must_use]
pub fn compass(deg: u16) -> &'static [u8] {
    const P: [&[u8]; 16] = [
        b"N", b"NNE", b"NE", b"ENE", b"E", b"ESE", b"SE", b"SSE", b"S", b"SSW", b"SW", b"WSW",
        b"W", b"WNW", b"NW", b"NNW",
    ];
    P[usize::from(((deg % 360) * 2 + 22) / 45 % 16)]
}

// ---- Conditions ---------------------------------------------------------

/// The sky at one moment, as a source sends it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sky {
    /// The WMO weather code (4677 family, as the open feeds use it).
    pub wmo: u8,
    /// Between sunset and sunrise.
    pub night: bool,
    /// Cloud cover, percent (splits WMO 3 into cloudy and overcast).
    pub cover: u8,
    /// Wind, tenths of km/h (strong wind under a dry sky shows as windy).
    pub wind: u16,
}

/// An icon in a weather pack: the 22 names of docs/design/weather.md, the
/// pack's file `01` to `22`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Icon {
    /// Clear sky, day.
    ClearDay = 1,
    /// Clear sky, night.
    ClearNight,
    /// Partly cloudy, day.
    PartlyDay,
    /// Partly cloudy, night.
    PartlyNight,
    /// Cloudy.
    Cloudy,
    /// Overcast.
    Overcast,
    /// Fog.
    Fog,
    /// Drizzle.
    Drizzle,
    /// Light rain.
    LightRain,
    /// Heavy rain.
    HeavyRain,
    /// Freezing rain.
    FreezingRain,
    /// Rain showers, day.
    ShowersDay,
    /// Rain showers, night.
    ShowersNight,
    /// Light snow.
    LightSnow,
    /// Heavy snow.
    HeavySnow,
    /// Sleet.
    Sleet,
    /// Snow showers, day.
    SnowShowersDay,
    /// Snow showers, night.
    SnowShowersNight,
    /// Thunderstorm.
    Thunder,
    /// Thunderstorm with hail.
    ThunderHail,
    /// Windy.
    Windy,
    /// Unknown or no data.
    Unknown,
}

/// Wind at or above this (tenths of km/h, 40 km/h: a fresh gale's start on
/// the Beaufort scale is 62, a "windy" day in forecasts is about 40) under a
/// dry, at most partly cloudy sky shows as windy.
const WINDY_KMH10: u16 = 400;
/// Cloud cover from which WMO 3 is overcast rather than cloudy.
const OVERCAST_COVER: u8 = 90;

impl Icon {
    /// The pack file's number, 1 to 22.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// From a pack file number (anything else is unknown).
    #[must_use]
    pub const fn from_id(id: u8) -> Self {
        match id {
            1 => Self::ClearDay,
            2 => Self::ClearNight,
            3 => Self::PartlyDay,
            4 => Self::PartlyNight,
            5 => Self::Cloudy,
            6 => Self::Overcast,
            7 => Self::Fog,
            8 => Self::Drizzle,
            9 => Self::LightRain,
            10 => Self::HeavyRain,
            11 => Self::FreezingRain,
            12 => Self::ShowersDay,
            13 => Self::ShowersNight,
            14 => Self::LightSnow,
            15 => Self::HeavySnow,
            16 => Self::Sleet,
            17 => Self::SnowShowersDay,
            18 => Self::SnowShowersNight,
            19 => Self::Thunder,
            20 => Self::ThunderHail,
            21 => Self::Windy,
            _ => Self::Unknown,
        }
    }

    /// The icon for a sky (weather.md's table).
    #[must_use]
    pub const fn of(s: Sky) -> Self {
        let dry_and_light = s.wmo <= 2;
        if dry_and_light && s.wind >= WINDY_KMH10 {
            return Self::Windy;
        }
        let (day, night) = match s.wmo {
            0 | 1 => (Self::ClearDay, Self::ClearNight),
            2 => (Self::PartlyDay, Self::PartlyNight),
            3 if s.cover >= OVERCAST_COVER => (Self::Overcast, Self::Overcast),
            3 => (Self::Cloudy, Self::Cloudy),
            45 | 48 => (Self::Fog, Self::Fog),
            51 | 53 | 55 => (Self::Drizzle, Self::Drizzle),
            61 => (Self::LightRain, Self::LightRain),
            63 | 65 => (Self::HeavyRain, Self::HeavyRain),
            56 | 57 | 66 | 67 => (Self::FreezingRain, Self::FreezingRain),
            80..=82 => (Self::ShowersDay, Self::ShowersNight),
            71 | 77 => (Self::LightSnow, Self::LightSnow),
            73 | 75 => (Self::HeavySnow, Self::HeavySnow),
            85 | 86 => (Self::SnowShowersDay, Self::SnowShowersNight),
            95 => (Self::Thunder, Self::Thunder),
            96 | 99 => (Self::ThunderHail, Self::ThunderHail),
            _ => (Self::Unknown, Self::Unknown),
        };
        if s.night { night } else { day }
    }

    /// What it is, in words.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Self::ClearDay => "Sunny",
            Self::ClearNight => "Clear",
            Self::PartlyDay | Self::PartlyNight => "Partly cloudy",
            Self::Cloudy => "Cloudy",
            Self::Overcast => "Overcast",
            Self::Fog => "Fog",
            Self::Drizzle => "Drizzle",
            Self::LightRain => "Light rain",
            Self::HeavyRain => "Heavy rain",
            Self::FreezingRain => "Freezing rain",
            Self::ShowersDay | Self::ShowersNight => "Showers",
            Self::LightSnow => "Light snow",
            Self::HeavySnow => "Heavy snow",
            Self::Sleet => "Sleet",
            Self::SnowShowersDay | Self::SnowShowersNight => "Snow showers",
            Self::Thunder => "Thunderstorms",
            Self::ThunderHail => "Storms and hail",
            Self::Windy => "Windy",
            Self::Unknown => "No data",
        }
    }
}

// ---- The forecast -------------------------------------------------------

/// The reading now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Now {
    /// Temperature, tenths of °C.
    pub temp: i16,
    /// Feels like, tenths of °C.
    pub feels: i16,
    /// The sky.
    pub sky: Sky,
    /// Where the wind blows from, degrees.
    pub wind_from: u16,
    /// Relative humidity, percent.
    pub humidity: u8,
    /// UV index.
    pub uv: u8,
}

/// One hour ahead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hour {
    /// Hour of day, 0 to 23.
    pub hour: u8,
    /// Temperature, tenths of °C.
    pub temp: i16,
    /// The sky.
    pub sky: Sky,
    /// Chance of rain or snow, percent.
    pub precip: u8,
    /// Feels like, tenths of °C.
    pub feels: i16,
    /// Relative humidity, percent.
    pub humidity: u8,
    /// Dew point, tenths of °C.
    pub dew: i16,
    /// Wind gusts, tenths of km/h.
    pub gust: u16,
    /// Wind from, degrees.
    pub wind_from: u16,
    /// Rain or snow that hour, tenths of a mm.
    pub rain: u16,
    /// UV index.
    pub uv: u8,
    /// Visibility, tenths of a km ([`VIS_UNKNOWN`] when the provider
    /// gives none).
    pub vis: u16,
}

/// One day ahead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Day {
    /// 0 Monday to 6 Sunday.
    pub weekday: u8,
    /// High, tenths of °C.
    pub high: i16,
    /// Low, tenths of °C.
    pub low: i16,
    /// The day's sky.
    pub sky: Sky,
    /// Chance of rain or snow, percent.
    pub precip: u8,
}

/// Hours held: a day ahead.
pub const HOURS: usize = 24;
/// An hour's visibility its provider does not give (MET Norway: R143).
pub const VIS_UNKNOWN: u16 = u16::MAX;
/// Days held: today and nine more.
pub const DAYS: usize = 10;

/// Everything the screens show for one place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Forecast {
    /// The place's name.
    pub place: Name,
    /// The source, for the screens' credit line.
    pub source: &'static str,
    /// Sunrise and sunset today, minutes after midnight.
    pub sun: (u16, u16),
    /// The reading now.
    pub now: Now,
    /// The next hours, the current one first.
    pub hours: [Hour; HOURS],
    /// Today, then the next days.
    pub days: [Day; DAYS],
}

impl Forecast {
    /// The lowest low and highest high over the days (the 10-day bars' scale).
    #[must_use]
    pub fn range(&self) -> (i16, i16) {
        self.days.iter().fold((i16::MAX, i16::MIN), |(lo, hi), d| {
            (lo.min(d.low), hi.max(d.high))
        })
    }

    /// The one-line summary under the temperature: the sky now, and the
    /// first change in the hours ahead ("Partly cloudy, rain at 3 PM").
    #[must_use]
    pub fn summary(&self, region: &Region) -> Line {
        let now = Icon::of(self.now.sky);
        let mut l = Line::new().push(now.words().as_bytes());
        let wet = |s: Sky| matches!(s.wmo, 51..=67 | 80..=82 | 95..=99);
        if !wet(self.now.sky)
            && let Some(h) = self
                .hours
                .iter()
                .skip(1)
                .find(|h| wet(h.sky) && h.precip >= 40)
        {
            l = l
                .push(b", rain at ")
                .push(region.time(h.hour, 0, false).as_bytes());
        }
        l
    }
}

#[cfg(test)]
mod tests;
