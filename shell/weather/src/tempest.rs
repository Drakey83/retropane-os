//! Tempest's forecast (WeatherFlow's REST `better_forecast`, metric: °C,
//! km/h) read into the shell's [`Forecast`] (R132, the dock's dev relay:
//! docs/research/sheets/r132-dock-internet.md). The JSON comes over a USB
//! cable from a relay on the PC, so it is read as untrusted: a small
//! reader with no allocation, every number range-checked, anything missing
//! or malformed leaving that field as the base forecast had it.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile weather programs (SPB,
//! HTC) parsed whole documents into a DOM; ours walks the bytes once and
//! keeps only the fields the screens show.

use super::json::{Json, local, tenths, whole};
use super::{DAYS, Day, Forecast, HOURS, Hour, Name, Sky};

/// Tempest's icon name as the WMO code the shell's icons are chosen by,
/// and whether it is the night's.
fn sky_of(icon: &[u8]) -> Option<(u8, bool)> {
    let night = icon.ends_with(b"-night");
    let base = icon
        .strip_suffix(b"-night")
        .or_else(|| icon.strip_suffix(b"-day"))
        .unwrap_or(icon);
    let wmo = match base {
        b"clear" => 0,
        b"partly-cloudy" => 2,
        b"cloudy" | b"windy" => 3,
        b"foggy" => 45,
        b"possibly-rainy" => 61,
        b"rainy" => 63,
        b"possibly-sleet" | b"sleet" => 66,
        b"possibly-snow" => 71,
        b"snow" => 73,
        b"possibly-thunderstorm" | b"thunderstorm" => 95,
        _ => return None,
    };
    Some((wmo, night))
}

/// Tempest's `better_forecast` JSON over `base`: the fields it carries
/// replace the base's, the place named `place` (the caller keeps the
/// station's name, [`place_name`]), the source "Tempest".
/// `None` if it isn't a forecast at all (no current conditions).
#[must_use]
pub fn from_tempest(json: &[u8], base: &Forecast, place: Name) -> Option<Forecast> {
    let mut f = *base;
    f.place = place;
    f.source = "Tempest";
    let mut offset = 0i64;
    let mut have_now = false;
    let mut root = Json::new(json);
    // The offset first: the local days and times depend on it.
    root.object(|k, v| {
        if k == b"timezone_offset_minutes" {
            offset = whole(v.number(), -900, 900).unwrap_or(0);
        }
    })?;
    let mut root = Json::new(json);
    root.object(|k, v| match k {
        b"current_conditions" => {
            let _ = v.object(|k, v| match k {
                b"air_temperature" => {
                    if let Some(t) = tenths(v.number(), -900, 700) {
                        f.now.temp = t;
                        have_now = true;
                    }
                }
                b"feels_like" => f.now.feels = tenths(v.number(), -900, 700).unwrap_or(f.now.feels),
                b"relative_humidity" => {
                    f.now.humidity = whole(v.number(), 0, 100).map_or(f.now.humidity, |h| h as u8);
                }
                b"wind_avg" => {
                    f.now.sky.wind =
                        tenths(v.number(), 0, 5000).map_or(f.now.sky.wind, |w| w as u16)
                }
                b"wind_direction" => {
                    f.now.wind_from =
                        whole(v.number(), 0, 360).map_or(f.now.wind_from, |d| d as u16);
                }
                b"uv" => f.now.uv = whole(v.number(), 0, 20).map_or(f.now.uv, |u| u as u8),
                b"icon" => {
                    if let Some((wmo, night)) = v.string().and_then(sky_of) {
                        f.now.sky.wmo = wmo;
                        f.now.sky.night = night;
                    }
                }
                _ => {}
            });
        }
        b"forecast" => {
            let _ = v.object(|k, v| match k {
                b"daily" => {
                    let _ = v.array(|n, v| {
                        if n >= DAYS {
                            return;
                        }
                        let mut d: Day = f.days[n];
                        let _ = v.object(|k, v| match k {
                            b"air_temp_high" => {
                                d.high = tenths(v.number(), -900, 700).unwrap_or(d.high)
                            }
                            b"air_temp_low" => {
                                d.low = tenths(v.number(), -900, 700).unwrap_or(d.low)
                            }
                            b"precip_probability" => {
                                d.precip = whole(v.number(), 0, 100).map_or(d.precip, |p| p as u8);
                            }
                            b"day_start_local" => {
                                if let Some(e) = whole(v.number(), 0, 1 << 40) {
                                    let (day, _) = local(e, offset);
                                    d.weekday = (day + 3).rem_euclid(7) as u8;
                                }
                            }
                            b"sunrise" if n == 0 => {
                                if let Some(e) = whole(v.number(), 0, 1 << 40) {
                                    f.sun.0 = local(e, offset).1;
                                }
                            }
                            b"sunset" if n == 0 => {
                                if let Some(e) = whole(v.number(), 0, 1 << 40) {
                                    f.sun.1 = local(e, offset).1;
                                }
                            }
                            b"icon" => {
                                if let Some((wmo, _)) = v.string().and_then(sky_of) {
                                    d.sky = Sky {
                                        wmo,
                                        night: false,
                                        ..d.sky
                                    };
                                }
                            }
                            _ => {}
                        });
                        f.days[n] = d;
                    });
                }
                b"hourly" => {
                    let _ = v.array(|n, v| {
                        if n >= HOURS {
                            return;
                        }
                        let mut h: Hour = f.hours[n];
                        let _ = v.object(|k, v| match k {
                            b"air_temperature" => {
                                h.temp = tenths(v.number(), -900, 700).unwrap_or(h.temp)
                            }
                            b"precip_probability" => {
                                h.precip = whole(v.number(), 0, 100).map_or(h.precip, |p| p as u8);
                            }
                            b"local_hour" => {
                                h.hour = whole(v.number(), 0, 23).map_or(h.hour, |x| x as u8)
                            }
                            b"wind_avg" => {
                                h.sky.wind =
                                    tenths(v.number(), 0, 5000).map_or(h.sky.wind, |w| w as u16)
                            }
                            b"icon" => {
                                if let Some((wmo, night)) = v.string().and_then(sky_of) {
                                    h.sky.wmo = wmo;
                                    h.sky.night = night;
                                }
                            }
                            _ => {}
                        });
                        f.hours[n] = h;
                    });
                }
                _ => {}
            });
        }
        _ => {}
    })?;
    have_now.then_some(f)
}

/// The station's name in Tempest's `better_forecast` (`location_name`).
#[must_use]
pub fn place_name(json: &[u8]) -> Name {
    let mut n = Name::EMPTY;
    let mut root = Json::new(json);
    let _ = root.object(|k, v| {
        if k == b"location_name"
            && let Some(s) = v.string()
        {
            n = Name::from_text(s);
        }
    });
    n
}

/// A personal station's instruments now (Tempest's `current_conditions`),
/// in the model's units: tenths of a degree C, tenths of km/h, tenths of a
/// millibar, tenths of a mm. A field the answer lacks is `None`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct StationNow {
    /// Air temperature.
    pub temp: Option<i16>,
    /// Feels like.
    pub feels: Option<i16>,
    /// Dew point.
    pub dew: Option<i16>,
    /// Relative humidity, %.
    pub humidity: Option<u8>,
    /// Wind average and gust.
    pub wind: Option<u16>,
    /// Wind gust.
    pub gust: Option<u16>,
    /// Wind from, degrees.
    pub wind_from: Option<u16>,
    /// Sea-level pressure.
    pub pressure: Option<u16>,
    /// The pressure's trend: -1 falling, 0 steady, 1 rising.
    pub trend: Option<i8>,
    /// Rain since local midnight.
    pub rain_today: Option<u16>,
    /// UV index.
    pub uv: Option<u8>,
    /// Solar radiation, W/m2.
    pub solar: Option<u16>,
    /// Lightning strikes in the last 3 hours.
    pub strikes_3h: Option<u16>,
    /// The last strike's distance, km.
    pub strike_km: Option<u16>,
}

/// The station's instruments from `better_forecast`; `None` if the answer
/// has no current conditions.
#[must_use]
// Parsed once a fetch, network-bound (cold): built for size (ADR-0005
// rule 8).
#[cfg_attr(target_os = "none", optimize(size))]
pub fn station_now(json: &[u8]) -> Option<StationNow> {
    let mut n = StationNow::default();
    let mut seen = false;
    let _ = Json::new(json).object(|k, v| {
        if k != b"current_conditions" {
            return;
        }
        seen = true;
        let _ = v.object(|k, v| match k {
            b"air_temperature" => n.temp = tenths(v.number(), -900, 700),
            b"feels_like" => n.feels = tenths(v.number(), -900, 700),
            b"dew_point" => n.dew = tenths(v.number(), -900, 700),
            b"relative_humidity" => n.humidity = whole(v.number(), 0, 100).map(|h| h as u8),
            b"wind_avg" => n.wind = tenths(v.number(), 0, 5000).map(|w| w as u16),
            b"wind_gust" => n.gust = tenths(v.number(), 0, 5000).map(|w| w as u16),
            b"wind_direction" => n.wind_from = whole(v.number(), 0, 360).map(|d| d as u16),
            b"sea_level_pressure" => n.pressure = tenths(v.number(), 8000, 11000).map(|p| p as u16),
            b"pressure_trend" => {
                n.trend = v.string().and_then(|t| match t {
                    b"falling" => Some(-1),
                    b"steady" => Some(0),
                    b"rising" => Some(1),
                    _ => None,
                });
            }
            b"precip_accum_local_day" => {
                n.rain_today = tenths(v.number(), 0, 30000).map(|r| r as u16)
            }
            b"uv" => n.uv = whole(v.number(), 0, 20).map(|u| u as u8),
            b"solar_radiation" => n.solar = whole(v.number(), 0, 2000).map(|w| w as u16),
            b"lightning_strike_count_last_3hr" => {
                n.strikes_3h = whole(v.number(), 0, 60000).map(|c| c as u16);
            }
            b"lightning_strike_last_distance" => {
                n.strike_km = whole(v.number(), 0, 100).map(|d| d as u16)
            }
            _ => {}
        });
    });
    seen.then_some(n)
}

/// The station as a place: its name and position (`latitude`,
/// `longitude` in `better_forecast`), thousandths of a degree. `None` if
/// either is missing or out of range.
#[must_use]
pub fn station_place(json: &[u8]) -> Option<(Name, i32, i32)> {
    let (mut lat, mut lon) = (None, None);
    let _ = Json::new(json).object(|k, v| match k {
        b"latitude" => lat = v.number().filter(|l| (-90_000..=90_000).contains(l)),
        b"longitude" => lon = v.number().filter(|l| (-180_000..=180_000).contains(l)),
        _ => {}
    });
    let name = place_name(json);
    (!name.is_empty()).then_some((name, lat? as i32, lon? as i32))
}

/// Half-hours the station's history keeps: the last day.
pub const HIST: usize = 48;

/// A half-hour of the station's readings: averaged over it, or summed
/// (rain, strikes), or its strongest (the gust).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Sample {
    /// Air temperature, tenths of °C.
    pub temp: Option<i16>,
    /// Relative humidity, %.
    pub humidity: Option<u8>,
    /// Station pressure, tenths of a millibar.
    pub pressure: Option<u16>,
    /// Wind average, tenths of km/h.
    pub wind: Option<u16>,
    /// The half-hour's strongest gust, tenths of km/h.
    pub gust: Option<u16>,
    /// UV index, tenths.
    pub uv: Option<u16>,
    /// Sunlight (solar radiation), W/m².
    pub solar: Option<u16>,
    /// Rain over the half-hour, tenths of a mm.
    pub rain: Option<u16>,
    /// Lightning strikes over the half-hour.
    pub strikes: Option<u16>,
}

/// The station's last day, oldest half-hour first; the last one ends at
/// the newest reading (`end`, Unix time).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct History {
    /// The newest reading's time.
    pub end: i64,
    /// The half-hours.
    pub s: [Sample; HIST],
}

impl History {
    /// None yet.
    pub const EMPTY: Self = Self {
        end: 0,
        s: [Sample {
            temp: None,
            humidity: None,
            pressure: None,
            wind: None,
            gust: None,
            uv: None,
            solar: None,
            rain: None,
            strikes: None,
        }; HIST],
    };
}

/// [`history_into`] as a value (the PC's tests and previews).
#[must_use]
pub fn history(json: &[u8]) -> Option<History> {
    let mut h = History::EMPTY;
    history_into(json, &mut h).then_some(h)
}

/// The station's readings from Tempest's `observations/device` answer (an
/// `obs` array of rows: time, wind lull, average and gust in m/s, wind
/// direction, interval, station pressure in mb, air temperature in °C,
/// humidity, illuminance, UV, solar radiation in W/m², rain over the
/// interval in mm, precipitation type, strike distance, strike count, ...),
/// folded into [`HIST`] half-hours ending at the newest row, into `out`.
/// Rows out of range or older than a day are left out; false (and `out` as
/// it was) if there are none. Written in place: returned as a value with
/// its sums, the parse's frame neared the P6 rule's 4 KB. For the station
/// charts (the owner, 2026-10-31: each tile opens a chart, as Tempest's own
/// app does).
pub fn history_into(json: &[u8], out: &mut History) -> bool {
    // The rows' times first, to find the end.
    let mut end = i64::MIN;
    let _ = Json::new(json).object(|k, v| {
        if k == b"obs" {
            let _ = v.array(|_, row| {
                let _ = row.array(|i, x| {
                    if i == 0 {
                        if let Some(t) = whole(x.number(), 0, i64::from(u32::MAX)) {
                            end = end.max(t);
                        }
                    } else {
                        let _ = x.skip();
                    }
                });
            });
        } else {
            let _ = v.skip();
        }
    });
    if end == i64::MIN {
        return false;
    }
    // Per half-hour: sums and counts of the averaged readings (temp,
    // humidity, pressure, wind, UV, sunlight), the summed ones (rain in
    // thousandths of a mm, strikes), the gust's strongest. i32 sums and u8
    // counts (a minute's rows, 30 a half-hour).
    let mut sum = [[0i32; 6]; HIST];
    let mut n = [[0u8; 6]; HIST];
    let mut rain = [None::<i32>; HIST];
    let mut strikes = [None::<u16>; HIST];
    let mut gust = [None::<u16>; HIST];
    let _ = Json::new(json).object(|k, v| {
        if k != b"obs" {
            let _ = v.skip();
            return;
        }
        let _ = v.array(|_, row| {
            let mut vals = [None::<i64>; 16];
            let _ = row.array(|i, x| {
                if i < vals.len() {
                    vals[i] = x.number();
                } else {
                    let _ = x.skip();
                }
            });
            let Some(t) = whole(vals[0], 0, i64::from(u32::MAX)) else {
                return;
            };
            let age = end - t;
            if !(0..HIST as i64 * 1800).contains(&age) {
                return;
            }
            let b = HIST - 1 - (age / 1800) as usize;
            // m/s in thousandths to tenths of km/h: x 36 / 1000.
            let kmh = |v: Option<i64>| {
                v.filter(|v| (0..=100_000).contains(v))
                    .map(|v| v * 36 / 1000)
            };
            let fields = [
                tenths(vals[7], -900, 700).map(i64::from),
                whole(vals[8], 0, 100),
                tenths(vals[6], 5000, 11_000).map(i64::from),
                kmh(vals[2]),
                tenths(vals[10], 0, 250).map(i64::from),
                whole(vals[11], 0, 2000),
            ];
            for (j, f) in fields.into_iter().enumerate() {
                if let Some(f) = f {
                    sum[b][j] = sum[b][j].saturating_add(f as i32);
                    n[b][j] = n[b][j].saturating_add(1);
                }
            }
            if let Some(g) = kmh(vals[3]) {
                let g = g as u16;
                gust[b] = Some(gust[b].map_or(g, |m| m.max(g)));
            }
            // Rain over the row's interval: thousandths of a mm, at most
            // 100 mm a row.
            if let Some(r) = vals[12].filter(|r| (0..=100_000).contains(r)) {
                rain[b] = Some(rain[b].unwrap_or(0).saturating_add(r as i32));
            }
            if let Some(c) = whole(vals[15], 0, 1000) {
                strikes[b] = Some(strikes[b].unwrap_or(0).saturating_add(c as u16));
            }
        });
    });
    out.end = end;
    for (b, s) in out.s.iter_mut().enumerate() {
        let avg = |j: usize| (n[b][j] > 0).then(|| sum[b][j] / i32::from(n[b][j]));
        *s = Sample {
            temp: avg(0).map(|v| v as i16),
            humidity: avg(1).map(|v| v as u8),
            pressure: avg(2).map(|v| v as u16),
            wind: avg(3).map(|v| v as u16),
            gust: gust[b],
            uv: avg(4).map(|v| v as u16),
            solar: avg(5).map(|v| v as u16),
            rain: rain[b].map(|r| (r / 100).min(i32::from(u16::MAX)) as u16),
            strikes: strikes[b],
        };
    }
    true
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_days_readings_fold_into_half_hours_ending_at_the_newest() {
        // Two rows in the newest half-hour, one an hour earlier, one too
        // old, one with nonsense values: averaged, placed, left out.
        let json = br#"{"status":{"status_code":0},"device_id":1,
          "obs":[[1761900000,0.5,2.0,4.0,315,3,1000.0,20.0,60,0,1,0,0,0,0,0,2.5,1],
                 [1761899900,0.5,4.0,6.0,315,3,1002.0,22.0,62,0,1,0,0,0,0,0,2.5,1],
                 [1761896400,0.5,1.0,2.0,315,3,1001.0,18.0,70,0,1,0,0,0,0,0,2.5,1],
                 [1761700000,0.5,1.0,2.0,315,3,1001.0,18.0,70,0,1,0,0,0,0,0,2.5,1],
                 [1761899950,0.5,999.0,999.0,315,3,1.0,99.0,700,0,1,0,0,0,0,0,2.5,1]]}"#;
        let h = super::history(json).expect("a history");
        assert_eq!(h.end, 1_761_900_000);
        let last = h.s[super::HIST - 1];
        assert_eq!(last.temp, Some(210), "20.0 and 22.0 averaged; 99 left out");
        assert_eq!(last.humidity, Some(61));
        assert_eq!(last.pressure, Some(10_010));
        assert_eq!(last.wind, Some(108), "2 and 4 m/s: 10.8 km/h");
        assert_eq!(last.gust, Some(216), "the strongest gust, 6 m/s");
        let hour_ago = h.s[super::HIST - 3];
        assert_eq!(hour_ago.temp, Some(180));
        assert_eq!(h.s[0], super::Sample::default(), "a day ago: nothing");
        assert!(super::history(br#"{"obs":[]}"#).is_none());
    }
    use super::*;

    /// A trimmed `better_forecast` in Tempest's shape (metric).
    const JSON: &[u8] = br#"{
      "latitude": 37.7, "timezone": "America/Chicago", "timezone_offset_minutes": -300,
      "location_name": "Perryville Loop Station",
      "current_conditions": {"time": 1761900000, "conditions": "Clear", "icon": "clear-night",
        "air_temperature": 17.4, "feels_like": 17.1, "relative_humidity": 93,
        "wind_avg": 5.0, "wind_direction": 360, "uv": 0, "station_pressure": 813.2},
      "forecast": {
        "daily": [
          {"day_start_local": 1761886800, "day_num": 31, "month_num": 10, "conditions": "Rain Likely",
           "icon": "rainy", "sunrise": 1761911400, "sunset": 1761950400,
           "air_temp_high": 21.0, "air_temp_low": 10.5, "precip_probability": 70},
          {"day_start_local": 1761973200, "icon": "partly-cloudy-day",
           "air_temp_high": 18.2, "air_temp_low": 7.9, "precip_probability": 10}
        ],
        "hourly": [
          {"time": 1761901200, "icon": "possibly-rainy-night", "air_temperature": 17.0,
           "precip_probability": 30, "local_hour": 4, "wind_avg": 6.0},
          {"time": 1761904800, "icon": "cloudy", "air_temperature": -2.5,
           "precip_probability": 0, "local_hour": 5, "wind_avg": 2.0}
        ]
      }
    }"#;

    #[test]
    fn tempest_fills_the_forecast_it_carries() {
        let base = crate::sample();
        let f =
            from_tempest(JSON, &base, Name::new("Perryville Loop Station")).expect("a forecast");
        assert_eq!(
            (f.place.as_str(), f.source),
            ("Perryville Loop Station", "Tempest")
        );
        assert_eq!(
            (f.now.temp, f.now.feels, f.now.humidity, f.now.uv),
            (174, 171, 93, 0)
        );
        assert_eq!(
            (
                f.now.sky.wmo,
                f.now.sky.night,
                f.now.sky.wind,
                f.now.wind_from
            ),
            (0, true, 50, 360)
        );
        // 2026-10-31 local (UTC-5): a Friday; sunrise 06:50, sunset 17:40.
        assert_eq!(
            (f.days[0].high, f.days[0].low, f.days[0].precip),
            (210, 105, 70)
        );
        assert_eq!((f.days[0].weekday, f.days[0].sky.wmo), (4, 63));
        assert_eq!(f.days[1].weekday, 5);
        assert_eq!(f.sun, (6 * 60 + 50, 17 * 60 + 40));
        assert_eq!(
            (f.hours[0].hour, f.hours[0].temp, f.hours[0].precip),
            (4, 170, 30)
        );
        assert_eq!((f.hours[1].temp, f.hours[1].sky.wmo), (-25, 3));
        // What it doesn't carry stays the base's.
        assert_eq!(f.days[2], base.days[2]);
        assert_eq!(f.hours[2], base.hours[2]);
        assert_eq!(place_name(JSON).as_str(), "Perryville Loop Station");
        let n = station_now(JSON).expect("instruments");
        assert_eq!(
            (n.temp, n.humidity, n.wind, n.wind_from),
            (Some(174), Some(93), Some(50), Some(360))
        );
        assert_eq!((n.gust, n.trend), (None, None));
        let n = station_now(br#"{"current_conditions":{"sea_level_pressure":1016.4,"pressure_trend":"falling","wind_gust":21.6,"precip_accum_local_day":3.2,"lightning_strike_count_last_3hr":4,"lightning_strike_last_distance":12,"solar_radiation":512}}"#).unwrap();
        assert_eq!(
            (n.pressure, n.trend, n.gust, n.rain_today),
            (Some(10164), Some(-1), Some(216), Some(32))
        );
        assert_eq!(
            (n.strikes_3h, n.strike_km, n.solar),
            (Some(4), Some(12), Some(512))
        );
        assert_eq!(station_now(b"{}"), None);
        assert_eq!(
            station_place(b"{\"location_name\":\"X\",\"latitude\":37.7,\"longitude\":-89.86}"),
            Some((Name::new("X"), 37_700, -89_860))
        );
        assert_eq!(
            station_place(b"{\"location_name\":\"X\",\"latitude\":97.7,\"longitude\":1}"),
            None
        );
    }

    #[test]
    fn hostile_or_broken_input_is_refused_or_ignored_never_trusted() {
        let base = crate::sample();
        // Not a forecast, truncated, garbage, deep nesting, wild numbers.
        for bad in [
            &b"{}"[..],
            b"{\"current_conditions\": {\"air_temperature\": 17.4",
            b"\xff\x00garbage",
            b"[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[",
            b"{\"current_conditions\": {\"air_temperature\": 1e9}}",
            b"",
        ] {
            assert!(
                from_tempest(bad, &base, Name::EMPTY).is_none(),
                "{:?}",
                core::str::from_utf8(bad)
            );
        }
        // Out of range: ignored, the base's kept.
        let f = from_tempest(
            b"{\"current_conditions\": {\"air_temperature\": 10.0, \"relative_humidity\": 400, \"uv\": -3}}",
            &base,
            Name::EMPTY,
        )
        .unwrap();
        assert_eq!(
            (f.now.temp, f.now.humidity, f.now.uv),
            (100, base.now.humidity, base.now.uv)
        );
    }
}
