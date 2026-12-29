//! The dock's forecast translation (R143; LegacySync's own since R1141):
//! MET Norway's answer turned into the one forecast shape the device reads (Open-Meteo's fields, unixtime),
//! so the X51v keeps a single reader for every provider and gains no code.
//!
//! Iterate, don't imitate (rule 0): an app usually carries one parser per
//! provider; ours does the translating on the dock PC, which has the cycles
//! and the room, with what MET Norway leaves out worked out here rather than
//! asked for again: the sun's times by the sunrise equation (to about a
//! minute), the feeling temperature by Steadman's formula (Open-Meteo's
//! own), local days by the place's UTC offset. What no one can work out
//! (visibility) is left out, and the device shows it as unknown.

use serde_json::{Value, json};

/// The hours and days the device keeps (rp-weather's `HOURS`, `DAYS`).
const HOURS: usize = 24;
const DAYS: usize = 10;

/// MET Norway's `symbol_code` (its suffix `_day`, `_night` or
/// `_polartwilight` dropped) as the WMO code Open-Meteo would give.
#[must_use]
pub fn wmo_of(symbol: &str) -> u8 {
    let s = symbol.split('_').next().unwrap_or(symbol);
    if s.contains("thunder") {
        return 95;
    }
    let heavy = s.starts_with("heavy");
    let light = s.starts_with("light");
    let showers = s.contains("showers");
    let pick = |l: u8, n: u8, h: u8| {
        if heavy {
            h
        } else if light {
            l
        } else {
            n
        }
    };
    match s {
        "clearsky" => 0,
        "fair" => 1,
        "partlycloudy" => 2,
        "cloudy" => 3,
        "fog" => 45,
        _ if s.contains("snow") && showers => pick(85, 85, 86),
        _ if s.contains("snow") => pick(71, 73, 75),
        _ if s.contains("sleet") => pick(66, 67, 67),
        _ if s.contains("rain") && showers => pick(80, 81, 82),
        _ if s.contains("rain") => pick(61, 63, 65),
        _ => 3,
    }
}

/// Today's sunrise and sunset (Unix seconds) at a place, for the local day
/// `day` (days since 1970 in local time, `offset` seconds east of UTC): the
/// sunrise equation with the Sun's equation of centre (good to about a
/// minute). `None` on a day with no sunrise or no sunset (polar).
#[must_use]
pub fn sun_times(lat: f64, lon: f64, day: i64, offset: i64) -> Option<(i64, i64)> {
    let noon = (day * 86_400 + 43_200 - offset) as f64;
    let jd = noon / 86_400.0 + 2_440_587.5;
    let n = (jd - 2_451_545.0 + 0.0008).round();
    let j_star = n - lon / 360.0;
    let m = (357.5291 + 0.985_600_28 * j_star).rem_euclid(360.0);
    let mr = m.to_radians();
    let c = 1.9148 * mr.sin() + 0.02 * (2.0 * mr).sin() + 0.0003 * (3.0 * mr).sin();
    let lambda = (m + c + 180.0 + 102.9372).rem_euclid(360.0).to_radians();
    let transit = 2_451_545.0 + j_star + 0.0053 * mr.sin() - 0.0069 * (2.0 * lambda).sin();
    let decl = (lambda.sin() * 23.4397f64.to_radians().sin()).asin();
    let phi = lat.to_radians();
    let cos_w =
        ((-0.833f64).to_radians().sin() - phi.sin() * decl.sin()) / (phi.cos() * decl.cos());
    if !(-1.0..=1.0).contains(&cos_w) {
        return None;
    }
    let w = cos_w.acos().to_degrees() / 360.0;
    let unix = |j: f64| ((j - 2_440_587.5) * 86_400.0).round() as i64;
    Some((unix(transit - w), unix(transit + w)))
}

/// Steadman's apparent temperature (degrees C), as Open-Meteo computes
/// `apparent_temperature`: air temperature, relative humidity (%), wind at
/// 10 m (m/s).
#[must_use]
pub fn apparent(t: f64, rh: f64, wind: f64) -> f64 {
    let e = rh / 100.0 * 6.105 * (17.27 * t / (237.7 + t)).exp();
    t + 0.33 * e - 0.70 * wind - 4.00
}

/// Seconds since 1970 of an RFC 3339 time as MET Norway and NWS write it
/// (`2026-10-31T14:00:00Z`, `2026-12-01T19:00:00-08:00`, `+00:00`).
fn unix_of(t: &str) -> Option<i64> {
    let b = t.as_bytes();
    let off = offset_of(t)?;
    if b.len() < 20 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, s) = (num(11..13)?, num(14..16)?, num(17..19)?);
    // Days from civil (Howard Hinnant's algorithm).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + s - off)
}

/// An RFC 3339 time's offset east of UTC (seconds): `Z` or `+hh:mm`.
fn offset_of(t: &str) -> Option<i64> {
    let tail = t.get(19..)?;
    if tail == "Z" {
        return Some(0);
    }
    let sign = match tail.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let h = tail.get(1..3)?.parse::<i64>().ok()?;
    let m = tail.get(4..6)?.parse::<i64>().ok()?;
    (tail.len() == 6).then_some(sign * (h * 3600 + m * 60))
}

/// The UV index the Sun gives at `t` (Unix seconds) at a place under
/// `cloud` % cover: Madronich's clear-sky index from the Sun's height
/// (12.5 x cos(zenith)^2.42), times the cloud modification factor
/// 1 - 0.75 (cloud/100)^3.4 (Kasten and Czeplak's form). For providers
/// that give none (NWS) or give it for a clear sky (MET Norway): a model,
/// as Open-Meteo's own index is.
#[must_use]
pub fn uv_at(lat: f64, lon: f64, t: i64, cloud: f64) -> f64 {
    let jd = t as f64 / 86_400.0 + 2_440_587.5;
    let n = jd - 2_451_545.0;
    let m = (357.5291 + 0.985_600_28 * n).rem_euclid(360.0).to_radians();
    let c = 1.9148 * m.sin() + 0.02 * (2.0 * m).sin();
    let lambda = (m.to_degrees() + c + 180.0 + 102.9372)
        .rem_euclid(360.0)
        .to_radians();
    let decl = (lambda.sin() * 23.4397f64.to_radians().sin()).asin();
    // The hour angle from the mean solar time at the place.
    let solar_noon_frac = 0.5 - lon / 360.0 - (0.0053 * m.sin() - 0.0069 * (2.0 * lambda).sin());
    let ha = ((jd - 2_440_587.5).fract() - solar_noon_frac) * 2.0 * std::f64::consts::PI;
    let phi = lat.to_radians();
    let mu = phi.sin() * decl.sin() + phi.cos() * decl.cos() * ha.cos();
    if mu <= 0.0 {
        return 0.0;
    }
    let clear = 12.5 * mu.powf(2.42);
    clear * (1.0 - 0.75 * (cloud.clamp(0.0, 100.0) / 100.0).powf(3.4))
}

/// One step of MET Norway's series, as the translation needs it.
struct Step {
    at: i64,
    temp: f64,
    rh: f64,
    wind: f64,
    gust: Option<f64>,
    from: f64,
    cloud: f64,
    dew: Option<f64>,
    uv: Option<f64>,
    /// The step's symbol and precipitation: the next hour's where given,
    /// else the next six hours'.
    symbol: Option<String>,
    rain: Option<f64>,
    chance: Option<f64>,
    /// The next 12 hours' symbol and chance (for days).
    symbol12: Option<String>,
    chance12: Option<f64>,
}

fn steps(met: &Value) -> Option<Vec<Step>> {
    let series = met.pointer("/properties/timeseries")?.as_array()?;
    let mut out = Vec::new();
    for s in series {
        let Some(at) = s.get("time").and_then(Value::as_str).and_then(unix_of) else {
            continue;
        };
        let d = s.pointer("/data/instant/details");
        let f = |k: &str| d.and_then(|d| d.get(k)).and_then(Value::as_f64);
        let (Some(temp), Some(rh), Some(wind), Some(from), Some(cloud)) = (
            f("air_temperature"),
            f("relative_humidity"),
            f("wind_speed"),
            f("wind_from_direction"),
            f("cloud_area_fraction"),
        ) else {
            continue;
        };
        let next = |p: &str| s.pointer(&format!("/data/{p}"));
        let sym = |p: &str| {
            next(p)
                .and_then(|n| n.pointer("/summary/symbol_code"))
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let det = |p: &str, k: &str| {
            next(p)
                .and_then(|n| n.pointer(&format!("/details/{k}")))
                .and_then(Value::as_f64)
        };
        let one = next("next_1_hours").is_some();
        let p = if one { "next_1_hours" } else { "next_6_hours" };
        out.push(Step {
            at,
            temp,
            rh,
            wind,
            gust: f("wind_speed_of_gust"),
            from,
            cloud,
            dew: f("dew_point_temperature"),
            // MET Norway's UV is for a clear sky: its clouds applied.
            uv: f("ultraviolet_index_clear_sky")
                .map(|u| u * (1.0 - 0.75 * (cloud.clamp(0.0, 100.0) / 100.0).powf(3.4))),
            symbol: sym(p),
            rain: det(p, "precipitation_amount"),
            chance: det(p, "probability_of_precipitation"),
            symbol12: sym("next_12_hours"),
            chance12: det("next_12_hours", "probability_of_precipitation"),
        });
    }
    (!out.is_empty()).then_some(out)
}

/// One local day of the translation.
struct Day {
    /// Local midnight, Unix seconds.
    midnight: i64,
    wmo: u8,
    high: f64,
    low: f64,
    chance: Option<f64>,
    /// Sunrise and sunset, Unix seconds (0 on a polar day or night).
    rise: i64,
    set: i64,
}

/// One decimal, as Open-Meteo writes its numbers.
fn d1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// MET Norway's answer (`locationforecast/2.0/complete` or `compact`) for
/// a place at `lat`, `lon` whose clock is `offset` seconds east of UTC, as
/// the Open-Meteo shape the device reads. `None` if it holds no usable
/// step.
#[must_use]
pub fn met_no(body: &[u8], lat: f64, lon: f64, offset: i64) -> Option<Vec<u8>> {
    let met: Value = serde_json::from_slice(body).ok()?;
    let all = steps(&met)?;
    let local_day = |t: i64| (t + offset).div_euclid(86_400);
    let is_day = |t: i64| match sun_times(lat, lon, local_day(t), offset) {
        Some((rise, set)) => rise <= t && t < set,
        // A polar day or night: day in the hemisphere's summer half.
        None => (lat > 0.0) == northern_summer(t),
    };
    let kmh = |ms: f64| d1(ms * 3.6);
    let code = |s: &Step| {
        s.symbol
            .as_deref()
            .map_or_else(|| cover_code(s.cloud), wmo_of)
    };
    let now = &all[0];
    // The hours: the series' hourly steps from the first.
    let hours: Vec<&Step> = all
        .windows(2)
        .take_while(|w| w[1].at - w[0].at == 3600)
        .map(|w| &w[0])
        .take(HOURS)
        .collect();
    let col = |f: &dyn Fn(&Step) -> Value| hours.iter().map(|s| f(s)).collect::<Vec<_>>();
    // The days: local days from today, each from its steps.
    let first = local_day(now.at);
    let mut days = Vec::new();
    for k in 0..DAYS as i64 {
        let day = first + k;
        let of: Vec<&Step> = all.iter().filter(|s| local_day(s.at) == day).collect();
        if of.is_empty() {
            break;
        }
        let high = of.iter().map(|s| s.temp).fold(f64::MIN, f64::max);
        let low = of.iter().map(|s| s.temp).fold(f64::MAX, f64::min);
        // The day's look: the 12 hours from its morning (the step nearest
        // 06:00 local), else the step's own.
        let morning = day * 86_400 + 6 * 3600 - offset;
        let pick = of
            .iter()
            .min_by_key(|s| (s.at - morning).abs())
            .expect("not empty");
        let wmo = pick
            .symbol12
            .as_deref()
            .or(pick.symbol.as_deref())
            .map_or_else(|| cover_code(pick.cloud), wmo_of);
        let chance = of
            .iter()
            .filter_map(|s| s.chance12.or(s.chance))
            .fold(None, |m: Option<f64>, c| Some(m.map_or(c, |m| m.max(c))));
        let (rise, set) = sun_times(lat, lon, day, offset).unwrap_or((0, 0));
        days.push(Day {
            midnight: day * 86_400 - offset,
            wmo,
            high,
            low,
            chance,
            rise,
            set,
        });
    }
    let dcol = |f: &dyn Fn(&Day) -> Value| days.iter().map(f).collect::<Vec<_>>();
    let out = json!({
        "latitude": lat,
        "longitude": lon,
        "utc_offset_seconds": offset,
        "source": "MET Norway",
        "current": {
            "time": now.at,
            "interval": 3600,
            "temperature_2m": d1(now.temp),
            "apparent_temperature": d1(apparent(now.temp, now.rh, now.wind)),
            "relative_humidity_2m": now.rh.round(),
            "weather_code": code(now),
            "is_day": u8::from(is_day(now.at)),
            "cloud_cover": now.cloud.round(),
            "wind_speed_10m": kmh(now.wind),
            "wind_direction_10m": now.from.round(),
            "uv_index": now.uv.map_or(Value::Null, |u| json!(d1(u))),
        },
        "hourly": {
            "time": col(&|s| json!(s.at)),
            "temperature_2m": col(&|s| json!(d1(s.temp))),
            "weather_code": col(&|s| json!(code(s))),
            "precipitation_probability": col(&|s| s.chance.map_or(Value::Null, |c| json!(c.round()))),
            "is_day": col(&|s| json!(u8::from(is_day(s.at)))),
            "cloud_cover": col(&|s| json!(s.cloud.round())),
            "wind_speed_10m": col(&|s| json!(kmh(s.wind))),
            "apparent_temperature": col(&|s| json!(d1(apparent(s.temp, s.rh, s.wind)))),
            "relative_humidity_2m": col(&|s| json!(s.rh.round())),
            "dew_point_2m": col(&|s| s.dew.map_or(Value::Null, |d| json!(d1(d)))),
            "wind_gusts_10m": col(&|s| s.gust.map_or(Value::Null, |g| json!(kmh(g)))),
            "wind_direction_10m": col(&|s| json!(s.from.round())),
            "precipitation": col(&|s| s.rain.map_or(Value::Null, |r| json!(d1(r)))),
            "uv_index": col(&|s| s.uv.map_or(Value::Null, |u| json!(d1(u)))),
        },
        "daily": {
            "time": dcol(&|d| json!(d.midnight)),
            "weather_code": dcol(&|d| json!(d.wmo)),
            "temperature_2m_max": dcol(&|d| json!(d1(d.high))),
            "temperature_2m_min": dcol(&|d| json!(d1(d.low))),
            "precipitation_probability_max": dcol(&|d| d.chance.map_or(Value::Null, |c| json!(c.round()))),
            "sunrise": dcol(&|d| json!(d.rise)),
            "sunset": dcol(&|d| json!(d.set)),
        },
    });
    serde_json::to_vec(&out).ok()
}

/// Whether `t` (Unix seconds) falls between the March and September
/// equinoxes (about 20 March to 22 September), the northern summer half.
fn northern_summer(t: i64) -> bool {
    // Days into the year from 1 January (a quarter day a year folded in).
    let into = (t as f64 / 86_400.0).rem_euclid(365.2425);
    (78.0..265.0).contains(&into)
}

/// NWS's icon (`.../icons/land/day/rain,40/bkn?size=small`): its first
/// condition as the WMO code Open-Meteo would give.
#[must_use]
pub fn wmo_of_nws(icon: &str) -> u8 {
    let path = icon.split('?').next().unwrap_or(icon);
    let after = path
        .split_once("/day/")
        .or_else(|| path.split_once("/night/"))
        .map_or(path, |(_, a)| a);
    let first = after.split('/').next().unwrap_or("");
    let c = first.split(',').next().unwrap_or("");
    let c = c.strip_prefix("wind_").unwrap_or(c);
    match c {
        "skc" | "hot" | "cold" => 0,
        "few" => 1,
        "sct" => 2,
        "bkn" | "ovc" => 3,
        "fog" | "haze" | "smoke" | "dust" => 45,
        "rain" => 61,
        "rain_showers" | "rain_showers_hi" => 80,
        "snow" => 71,
        "blizzard" => 75,
        "rain_snow" | "rain_sleet" | "snow_sleet" | "sleet" | "fzra" | "rain_fzra"
        | "snow_fzra" => 67,
        c if c.starts_with("tsra") || matches!(c, "tornado" | "hurricane" | "tropical_storm") => 95,
        _ => 3,
    }
}

/// NWS's 16-point wind direction (`ESE`) in degrees.
fn degrees_of(d: &str) -> Option<f64> {
    const POINTS: [&str; 16] = [
        "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW",
        "NW", "NNW",
    ];
    POINTS.iter().position(|p| *p == d).map(|i| i as f64 * 22.5)
}

/// An ISO 8601 duration as NWS writes a grid value's (`PT3H`, `P1DT6H`),
/// in seconds.
fn duration_of(d: &str) -> Option<i64> {
    let d = d.strip_prefix('P')?;
    let (days, time) = d.split_once('T').unwrap_or((d, ""));
    let mut secs = 0;
    if !days.is_empty() {
        secs += days.strip_suffix('D')?.parse::<i64>().ok()? * 86_400;
    }
    let mut num = String::new();
    for ch in time.chars() {
        match ch {
            '0'..='9' => num.push(ch),
            'H' | 'M' | 'S' => {
                let n = num.parse::<i64>().ok()?;
                secs += n * match ch {
                    'H' => 3600,
                    'M' => 60,
                    _ => 1,
                };
                num.clear();
            }
            _ => return None,
        }
    }
    Some(secs)
}

/// One of NWS's grid series: (start, end, value) in Unix seconds.
fn grid_series(grid: &Value, name: &str) -> Vec<(i64, i64, f64)> {
    let Some(values) = grid
        .pointer(&format!("/properties/{name}/values"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    values
        .iter()
        .filter_map(|v| {
            let (start, len) = v.get("validTime")?.as_str()?.split_once('/')?;
            let start = unix_of(start)?;
            Some((start, start + duration_of(len)?, v.get("value")?.as_f64()?))
        })
        .collect()
}

/// A grid series' value at `t`.
fn grid_at(series: &[(i64, i64, f64)], t: i64) -> Option<f64> {
    series
        .iter()
        .find(|(a, b, _)| *a <= t && t < *b)
        .map(|v| v.2)
}

/// NWS's answers for a place at `lat`, `lon` (its hourly forecast, its
/// day-and-night forecast and its grid data, all three from the point's
/// own URLs) as the Open-Meteo shape the device reads: the grid gives
/// every number (temperature, feeling, humidity, dew point, cloud, wind,
/// gusts, chance and amount of precipitation, visibility), the hourly
/// forecast the hours and their sky, the daily one each day's sky, the
/// grid each day's high and low. `None` if the hourly forecast holds no
/// period.
#[must_use]
pub fn nws(hourly: &[u8], daily: &[u8], grid: &[u8], lat: f64, lon: f64) -> Option<Vec<u8>> {
    let hourly: Value = serde_json::from_slice(hourly).ok()?;
    let daily: Value = serde_json::from_slice(daily).unwrap_or(Value::Null);
    let grid: Value = serde_json::from_slice(grid).unwrap_or(Value::Null);
    let periods = hourly.pointer("/properties/periods")?.as_array()?;
    let first = periods.first()?;
    let offset = offset_of(first.get("startTime")?.as_str()?)?;
    let g = |k: &str| grid_series(&grid, k);
    let (temp, feels, rh, dew, sky) = (
        g("temperature"),
        g("apparentTemperature"),
        g("relativeHumidity"),
        g("dewpoint"),
        g("skyCover"),
    );
    let (dir, speed, gust, chance, qpf, vis) = (
        g("windDirection"),
        g("windSpeed"),
        g("windGust"),
        g("probabilityOfPrecipitation"),
        g("quantitativePrecipitation"),
        g("visibility"),
    );
    struct H {
        at: i64,
        temp: f64,
        feels: f64,
        rh: f64,
        dew: Option<f64>,
        cloud: f64,
        wind: f64,
        gust: Option<f64>,
        from: f64,
        chance: Option<f64>,
        rain: Option<f64>,
        vis: Option<f64>,
        wmo: u8,
        day: bool,
    }
    let mut hours = Vec::new();
    for p in periods.iter().take(HOURS) {
        let Some(at) = p.get("startTime").and_then(Value::as_str).and_then(unix_of) else {
            continue;
        };
        let f_to_c = |f: f64| (f - 32.0) * 5.0 / 9.0;
        let own_temp = p.get("temperature").and_then(Value::as_f64).map(f_to_c);
        let Some(t) = grid_at(&temp, at).or(own_temp) else {
            continue;
        };
        let rh_at = grid_at(&rh, at)
            .or_else(|| p.pointer("/relativeHumidity/value").and_then(Value::as_f64))
            .unwrap_or(50.0);
        // The hourly forecast's wind ("3 mph", "5 to 10 mph") when the
        // grid has none.
        let own_wind = p.get("windSpeed").and_then(Value::as_str).and_then(|w| {
            w.split_whitespace()
                .filter_map(|x| x.parse::<f64>().ok())
                .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
                .map(|mph| mph * 1.609_344)
        });
        let wind = grid_at(&speed, at).or(own_wind).unwrap_or(0.0);
        // A 6-hour amount shared over its hours.
        let rain = qpf
            .iter()
            .find(|(a, b, _)| *a <= at && at < *b)
            .map(|(a, b, v)| v * 3600.0 / (b - a).max(3600) as f64);
        hours.push(H {
            at,
            temp: t,
            feels: grid_at(&feels, at).unwrap_or_else(|| apparent(t, rh_at, wind / 3.6)),
            rh: rh_at,
            dew: grid_at(&dew, at).or_else(|| p.pointer("/dewpoint/value").and_then(Value::as_f64)),
            cloud: grid_at(&sky, at).unwrap_or(50.0),
            wind,
            gust: grid_at(&gust, at),
            from: grid_at(&dir, at)
                .or_else(|| {
                    p.get("windDirection")
                        .and_then(Value::as_str)
                        .and_then(degrees_of)
                })
                .unwrap_or(0.0),
            chance: grid_at(&chance, at).or_else(|| {
                p.pointer("/probabilityOfPrecipitation/value")
                    .and_then(Value::as_f64)
            }),
            rain,
            vis: grid_at(&vis, at),
            wmo: p.get("icon").and_then(Value::as_str).map_or(3, wmo_of_nws),
            day: p.get("isDaytime").and_then(Value::as_bool).unwrap_or(true),
        });
    }
    let now = hours.first()?;
    let local_day = |t: i64| (t + offset).div_euclid(86_400);
    // Each day's sky from its daytime period (else its night's).
    let day_periods: Vec<(i64, bool, u8)> = daily
        .pointer("/properties/periods")
        .and_then(Value::as_array)
        .map(|ps| {
            ps.iter()
                .filter_map(|p| {
                    let at = unix_of(p.get("startTime")?.as_str()?)?;
                    let icon = p.get("icon")?.as_str()?;
                    Some((
                        local_day(at),
                        p.get("isDaytime")?.as_bool()?,
                        wmo_of_nws(icon),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut days = Vec::new();
    for k in 0..DAYS as i64 {
        let day = local_day(now.at) + k;
        let (from, to) = (day * 86_400 - offset, (day + 1) * 86_400 - offset);
        let temps: Vec<f64> = temp
            .iter()
            .filter(|(a, b, _)| *a < to && *b > from)
            .map(|v| v.2)
            .collect();
        if temps.is_empty() {
            break;
        }
        let wmo = day_periods
            .iter()
            .find(|(d, light, _)| *d == day && *light)
            .or_else(|| day_periods.iter().find(|(d, _, _)| *d == day))
            .map_or(3, |p| p.2);
        let chance = chance
            .iter()
            .filter(|(a, b, _)| *a < to && *b > from)
            .map(|v| v.2)
            .fold(None, |m: Option<f64>, c| Some(m.map_or(c, |m| m.max(c))));
        let (rise, set) = sun_times(lat, lon, day, offset).unwrap_or((0, 0));
        days.push(Day {
            midnight: from,
            wmo,
            high: temps.iter().copied().fold(f64::MIN, f64::max),
            low: temps.iter().copied().fold(f64::MAX, f64::min),
            chance,
            rise,
            set,
        });
    }
    let opt = |o: Option<f64>, f: fn(f64) -> f64| o.map_or(Value::Null, |x| json!(f(x)));
    let col = |f: &dyn Fn(&H) -> Value| hours.iter().map(f).collect::<Vec<_>>();
    let dcol = |f: &dyn Fn(&Day) -> Value| days.iter().map(f).collect::<Vec<_>>();
    let uv = |h: &H| d1(uv_at(lat, lon, h.at, h.cloud));
    let out = json!({
        "latitude": lat,
        "longitude": lon,
        "utc_offset_seconds": offset,
        "source": "NWS",
        "current": {
            "time": now.at,
            "interval": 3600,
            "temperature_2m": d1(now.temp),
            "apparent_temperature": d1(now.feels),
            "relative_humidity_2m": now.rh.round(),
            "weather_code": now.wmo,
            "is_day": u8::from(now.day),
            "cloud_cover": now.cloud.round(),
            "wind_speed_10m": d1(now.wind),
            "wind_direction_10m": now.from.round(),
            "uv_index": uv(now),
        },
        "hourly": {
            "time": col(&|h| json!(h.at)),
            "temperature_2m": col(&|h| json!(d1(h.temp))),
            "weather_code": col(&|h| json!(h.wmo)),
            "precipitation_probability": col(&|h| opt(h.chance, f64::round)),
            "is_day": col(&|h| json!(u8::from(h.day))),
            "cloud_cover": col(&|h| json!(h.cloud.round())),
            "wind_speed_10m": col(&|h| json!(d1(h.wind))),
            "apparent_temperature": col(&|h| json!(d1(h.feels))),
            "relative_humidity_2m": col(&|h| json!(h.rh.round())),
            "dew_point_2m": col(&|h| opt(h.dew, d1)),
            "wind_gusts_10m": col(&|h| opt(h.gust, d1)),
            "wind_direction_10m": col(&|h| json!(h.from.round())),
            "precipitation": col(&|h| opt(h.rain, d1)),
            "uv_index": col(&|h| json!(uv(h))),
            "visibility": col(&|h| opt(h.vis, f64::round)),
        },
        "daily": {
            "time": dcol(&|d| json!(d.midnight)),
            "weather_code": dcol(&|d| json!(d.wmo)),
            "temperature_2m_max": dcol(&|d| json!(d1(d.high))),
            "temperature_2m_min": dcol(&|d| json!(d1(d.low))),
            "precipitation_probability_max": dcol(&|d| d.chance.map_or(Value::Null, |c| json!(c.round()))),
            "sunrise": dcol(&|d| json!(d.rise)),
            "sunset": dcol(&|d| json!(d.set)),
        },
    });
    serde_json::to_vec(&out).ok()
}

/// A step with no symbol: its cloud cover as Open-Meteo's sky codes.
fn cover_code(cloud: f64) -> u8 {
    match cloud {
        c if c < 12.5 => 0,
        c if c < 37.5 => 1,
        c if c < 75.0 => 2,
        _ => 3,
    }
}

/// The provider's own times on a translated answer (R155, P7 point 3):
/// `modified`, its `Last-Modified` (the device sends it back, and the dock
/// asks changed since?), and the slot made to end at its `Expires`, so the
/// device's "good until" is the provider's word (MET Norway's terms ask
/// clients to respect it) rather than a fixed hour.
#[must_use]
pub fn stamp(out: Vec<u8>, modified: Option<i64>, expires: Option<i64>) -> Vec<u8> {
    let Ok(mut v) = serde_json::from_slice::<Value>(&out) else {
        return out;
    };
    if let Some(m) = modified {
        v["current"]["modified"] = json!(m);
    }
    if let (Some(e), Some(t)) = (expires, v["current"]["time"].as_i64()) {
        v["current"]["interval"] = json!((e - t).clamp(60, 86_400));
    }
    serde_json::to_vec(&v).unwrap_or(out)
}

/// `cargo xtask forecast-convert metno <in> <out> <lat> <lon> <offset>`
/// or `forecast-convert nws <hourly> <daily> <grid> <out> <lat> <lon>`:
/// the developer's relay's call (one process a forecast).
///
/// # Errors
/// A file missing, or an answer that holds no forecast.
pub fn run(args: &[String]) -> Result<(), String> {
    let usage = "forecast-convert metno <in> <out> <lat> <lon> <utc offset seconds> | nws <hourly> <daily> <grid> <out> <lat> <lon>, either followed by --http <last-modified> <expires> (Unix seconds, - for none)";
    let (args, modified, expires) = match args.iter().position(|a| a == "--http") {
        Some(i) => {
            let t = |k: usize| args.get(k).and_then(|s| s.parse::<i64>().ok());
            (&args[..i], t(i + 1), t(i + 2))
        }
        None => (args, None, None),
    };
    let num = |s: &str| {
        s.parse::<f64>()
            .map_err(|_| format!("{s}: not a number ({usage})"))
    };
    let read = |f: &str| std::fs::read(f).map_err(|e| format!("{f}: {e}"));
    if let [kind, hourly, daily, grid, output, lat, lon] = args
        && kind == "nws"
    {
        // The daily forecast and the grid may be missing (the relay writes
        // an empty file when NWS refused one): the hours stand alone.
        let opt = |f: &str| std::fs::read(f).unwrap_or_default();
        let out = nws(
            &read(hourly)?,
            &opt(daily),
            &opt(grid),
            num(lat)?,
            num(lon)?,
        )
        .ok_or("NWS's answer holds no forecast")?;
        let out = stamp(out, modified, expires);
        return std::fs::write(output, out).map_err(|e| format!("{output}: {e}"));
    }
    let [kind, input, output, lat, lon, offset] = args else {
        return Err(usage.into());
    };
    if kind != "metno" {
        return Err(usage.into());
    }
    let (lat, lon) = (num(lat)?, num(lon)?);
    let offset = offset
        .parse::<i64>()
        .map_err(|_| format!("{offset}: not seconds ({usage})"))?;
    let body = read(input)?;
    let out = met_no(&body, lat, lon, offset).ok_or("MET Norway's answer holds no forecast")?;
    let out = stamp(out, modified, expires);
    std::fs::write(output, out).map_err(|e| format!("{output}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_providers_times_reach_the_devices_reader() {
        let out = met_no(&seattle(), 47.606, -122.332, -25_200).expect("translated");
        let t = serde_json::from_slice::<Value>(&out).unwrap()["current"]["time"]
            .as_i64()
            .unwrap();
        let out = stamp(out, Some(t - 600), Some(t + 1500));
        assert_eq!(rp_weather::open_meteo::modified(&out), Some(t - 600));
        assert_eq!(rp_weather::open_meteo::good_until(&out), Some(t + 1500));
        // Unstamped (canned, or headers missing): no validator, an hour.
        let out = met_no(&seattle(), 47.606, -122.332, -25_200).unwrap();
        assert_eq!(rp_weather::open_meteo::modified(&out), None);
        assert_eq!(rp_weather::open_meteo::good_until(&out), Some(t + 3600));
    }

    fn seattle() -> Vec<u8> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../shell/weather/tests/data/met-norway-seattle.json"
        ))
        .expect("recorded answer")
    }

    #[test]
    fn met_symbols_map_to_the_wmo_codes_open_meteo_gives() {
        assert_eq!(wmo_of("clearsky_day"), 0);
        assert_eq!(wmo_of("fair_night"), 1);
        assert_eq!(wmo_of("partlycloudy_polartwilight"), 2);
        assert_eq!(wmo_of("cloudy"), 3);
        assert_eq!(wmo_of("fog"), 45);
        assert_eq!(wmo_of("lightrain"), 61);
        assert_eq!(wmo_of("heavyrain"), 65);
        assert_eq!(wmo_of("rainshowers_day"), 81);
        assert_eq!(wmo_of("lightsnow"), 71);
        assert_eq!(wmo_of("heavysnowshowers_night"), 86);
        assert_eq!(wmo_of("sleet"), 67);
        assert_eq!(wmo_of("lightssleetshowersandthunder_day"), 95);
        assert_eq!(wmo_of("anything new"), 3);
    }

    #[test]
    fn the_sun_and_the_clock_are_worked_out_right() {
        // Seattle, 2024-06-20 (PDT, -7 h): NOAA's sunrise 5:11 AM, sunset
        // 9:11 PM; within two minutes.
        let day = unix_of("2024-06-20T12:00:00Z").unwrap().div_euclid(86_400);
        let (rise, set) = sun_times(47.606, -122.332, day, -7 * 3600).unwrap();
        let local = |t: i64| (t - 7 * 3600).rem_euclid(86_400) / 60;
        assert!((local(rise) - (5 * 60 + 11)).abs() <= 2, "{}", local(rise));
        assert!((local(set) - (21 * 60 + 11)).abs() <= 2, "{}", local(set));
        // Tromso in December: no sunrise.
        let dec = unix_of("2024-12-20T12:00:00Z").unwrap().div_euclid(86_400);
        assert_eq!(sun_times(69.65, 18.96, dec, 3600), None);
        assert_eq!(unix_of("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_of("2026-10-31T14:00:00Z"), Some(1_793_455_200));
        assert_eq!(unix_of("2026-10-31T14:00:00"), None);
        // Steadman's formula against Open-Meteo's own apparent temperature
        // in its recorded Seattle answer, every hour (its inputs rounded
        // to a tenth there, so within half a degree).
        let om: Value = serde_json::from_slice(
            &std::fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../shell/weather/tests/data/open-meteo-seattle.json"
            ))
            .unwrap(),
        )
        .unwrap();
        let h = &om["hourly"];
        let col = |k: &str| -> Vec<f64> {
            h[k].as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect()
        };
        let (t, rh, w, a) = (
            col("temperature_2m"),
            col("relative_humidity_2m"),
            col("wind_speed_10m"),
            col("apparent_temperature"),
        );
        for i in 0..t.len() {
            let ours = apparent(t[i], rh[i], w[i] / 3.6);
            assert!(
                (ours - a[i]).abs() < 0.5,
                "hour {i}: {ours} against {}",
                a[i]
            );
        }
    }

    fn data(name: &str) -> Vec<u8> {
        std::fs::read(format!(
            "{}/../../shell/weather/tests/data/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("recorded answer")
    }

    #[test]
    fn nws_icons_winds_and_durations_read_right() {
        let i = |p: &str| {
            wmo_of_nws(&format!(
                "https://api.weather.gov/icons/land/{p}?size=small"
            ))
        };
        assert_eq!(i("night/bkn"), 3);
        assert_eq!(i("day/skc"), 0);
        assert_eq!(i("day/rain,40/bkn,20"), 61);
        assert_eq!(i("day/tsra_hi,30"), 95);
        assert_eq!(i("night/wind_few"), 1);
        assert_eq!(i("day/snow,60"), 71);
        assert_eq!(degrees_of("ESE"), Some(112.5));
        assert_eq!(degrees_of("x"), None);
        assert_eq!(duration_of("PT3H"), Some(3 * 3600));
        assert_eq!(duration_of("P1DT6H"), Some(30 * 3600));
        assert_eq!(duration_of("P7D"), Some(7 * 86_400));
        assert_eq!(
            unix_of("2026-12-01T19:00:00-08:00"),
            unix_of("2026-12-02T03:00:00Z")
        );
        assert_eq!(offset_of("2026-12-01T19:00:00-08:00"), Some(-28_800));
        // UV: none at night, a summer noon's in Seattle 8-10 under a clear
        // sky (the model's top is a little over measured, ozone unknown),
        // overcast less than half of it.
        let noon = unix_of("2024-06-20T20:10:00Z").unwrap();
        let clear = uv_at(47.6, -122.3, noon, 0.0);
        assert!((7.0..10.5).contains(&clear), "{clear}");
        assert!(uv_at(47.6, -122.3, noon, 100.0) < clear / 2.0);
        assert_eq!(uv_at(47.6, -122.3, noon + 12 * 3600, 0.0), 0.0);
    }

    #[test]
    fn nws_seattle_answers_read_on_the_device_as_its_own() {
        let out = nws(
            &data("nws-hourly-seattle.json"),
            &data("nws-forecast-seattle.json"),
            &data("nws-grid-seattle.json"),
            47.606,
            -122.332,
        )
        .expect("translated");
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["utc_offset_seconds"], -28_800);
        let hourly: Value = serde_json::from_slice(&data("nws-hourly-seattle.json")).unwrap();
        let first = &hourly["properties"]["periods"][0];
        assert_eq!(
            v["current"]["time"].as_i64(),
            unix_of(first["startTime"].as_str().unwrap())
        );
        // The grid's temperature agrees with the hourly's own, in F.
        let f = first["temperature"].as_f64().unwrap();
        let c = v["current"]["temperature_2m"].as_f64().unwrap();
        assert!(
            (c * 9.0 / 5.0 + 32.0 - f).abs() <= 1.5,
            "{c} C against {f} F"
        );
        assert_eq!(v["hourly"]["time"].as_array().unwrap().len(), HOURS);
        let days = v["daily"]["time"].as_array().unwrap();
        assert!(days.len() >= 6, "{} days", days.len());
        for d in days {
            assert_eq!((d.as_i64().unwrap() - 28_800).rem_euclid(86_400), 0);
        }
        // Every number the device shows comes from NWS (or the sun).
        for k in ["wind_gusts_10m", "precipitation", "dew_point_2m"] {
            assert!(
                v["hourly"][k]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|x| !x.is_null()),
                "{k} missing an hour"
            );
        }
        let f = rp_weather::open_meteo::forecast(
            &out,
            &rp_weather::sample(),
            rp_weather::Name::new("Seattle"),
        )
        .expect("read on the device");
        assert_eq!(f.source, "NWS");
        assert_eq!(f.now.sky.wmo, wmo_of_nws(first["icon"].as_str().unwrap()));
        // Visibility where NWS's grid has it (11 spans here), else unknown,
        // never the last provider's.
        assert!(!v["hourly"]["visibility"][0].is_null());
        assert_ne!(f.hours[0].vis, rp_weather::VIS_UNKNOWN);
        assert!(f.days.iter().take(days.len()).all(|d| d.high >= d.low));
        // The hours alone still make a forecast.
        assert!(nws(&data("nws-hourly-seattle.json"), b"", b"", 47.6, -122.3).is_some());
        assert_eq!(nws(b"{}", b"", b"", 0.0, 0.0), None);
    }

    #[test]
    fn met_norways_seattle_answer_reads_on_the_device_as_its_own() {
        let out = met_no(&seattle(), 47.61, -122.33, -7 * 3600).expect("translated");
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["utc_offset_seconds"], -25_200);
        assert_eq!(v["current"]["time"], 1_793_455_200);
        assert_eq!(v["current"]["temperature_2m"], 3.8);
        assert_eq!(v["current"]["weather_code"], 45, "fog in the next hour");
        assert_eq!(v["current"]["wind_speed_10m"], 7.2, "2.0 m/s");
        assert_eq!(v["hourly"]["time"].as_array().unwrap().len(), HOURS);
        let days = v["daily"]["time"].as_array().unwrap();
        assert!(days.len() >= 9, "{} days", days.len());
        // Each day starts at local midnight.
        for d in days {
            assert_eq!((d.as_i64().unwrap() - 25_200).rem_euclid(86_400), 0);
        }
        // The device's own reader takes it: the place's numbers, every hour.
        let f = rp_weather::open_meteo::forecast(
            &out,
            &rp_weather::sample(),
            rp_weather::Name::new("Seattle"),
        )
        .expect("read on the device");
        assert_eq!(f.now.temp, 38);
        assert_eq!(f.source, "MET Norway", "the credit line names it");
        assert!(f.hours.iter().all(|h| h.vis == rp_weather::VIS_UNKNOWN));
        assert_eq!(f.now.sky.wmo, 45);
        assert_eq!(f.hours[0].hour, 7, "14:00 UTC is 7 AM in Seattle");
        assert!(f.days.iter().take(days.len()).all(|d| d.high >= d.low));
        assert!(f.sun.0 > 6 * 60 && f.sun.1 < 19 * 60, "{:?}", f.sun);
        // Nothing new in it is refused: the bad answers.
        assert_eq!(met_no(b"{}", 0.0, 0.0, 0), None);
        assert_eq!(met_no(b"not json", 0.0, 0.0, 0), None);
        // A polar night's hours are night, a polar day's day.
        assert!(!northern_summer(unix_of("2024-12-20T12:00:00Z").unwrap()));
        assert!(northern_summer(unix_of("2024-06-20T12:00:00Z").unwrap()));
    }
}
