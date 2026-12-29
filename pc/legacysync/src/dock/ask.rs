//! Each of the X51v's questions answered (the dock link's list is in
//! docs/design/weather-settings-build.md). The X51v names what it wants,
//! never an address: every address asked here is one of these, and every
//! word it sends is checked first (docs/security.md).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::talk::{Answer, Asked};
use super::web::Web;
use super::{cut, forecast};
use crate::spotify::json::Json;

/// The most an answer holds (the X51v's room is 256 KB).
const MOST: usize = 240_000;
/// Pictures listed at most.
const PICTURES: usize = 250;

/// What only this PC knows.
pub trait Pc: Send + Sync + 'static {
    /// The clipboard's text.
    fn clipboard(&self) -> Option<String>;
    /// Where the PC is (latitude, longitude), if Windows says.
    fn place(&self) -> Option<(f64, f64)>;
    /// Somebody is at the PC: it isn't locked. What is the on it (the
    /// clipboard, pictures, files) goes over the cable only then.
    fn attended(&self) -> bool;
    /// A picture's middle square, `side` pixels at most, its colors
    /// (`0xAARRGGBB`), turned as the camera held it: its side and pixels.
    fn square(&self, picture: &[u8], side: usize) -> Option<(usize, Vec<u32>)>;
    /// The folders of the user's: pictures, documents, downloads, desktop.
    fn folders(&self) -> Folders;
    /// UTC seconds, and the minutes this PC is east.
    fn time(&self) -> (i64, i32);
}

/// See [`Pc::folders`].
#[derive(Clone, Debug, Default)]
pub struct Folders {
    /// Pictures.
    pub pictures: PathBuf,
    /// Documents.
    pub documents: PathBuf,
    /// Downloads.
    pub downloads: PathBuf,
    /// The desktop.
    pub desktop: PathBuf,
}

struct Rain {
    /// RainViewer's server, and each frame's path there.
    host: String,
    paths: Vec<String>,
    /// Frames made, or being made: path and view, as asked.
    made: HashMap<(String, View), Option<Answer>>,
}

/// Zoom, the first tile, and where in it the view begins.
type View = (u32, i32, i32, usize, usize);

/// The dock's answers.
pub struct Desk {
    /// LegacySync's own folder.
    own: PathBuf,
    /// A developer's checkout on this PC: its `local/` is used where
    /// LegacySync has none of its own, so both answer from the same files.
    checkout: Option<PathBuf>,
    web: Arc<dyn Web>,
    pc: Arc<dyn Pc>,
    pictures: Mutex<Vec<PathBuf>>,
    rain: Arc<(Mutex<Rain>, Condvar)>,
    /// MusicBrainz's rule: a request a second.
    asked: Mutex<Option<Instant>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn gone(_: String) -> u16 {
    502
}

/// `v` as a position's number: in range, three decimals at most.
#[must_use]
pub fn degrees(v: &str, max: f64) -> Option<f64> {
    let d = v.strip_prefix('-').unwrap_or(v);
    let (whole, part) = d.split_once('.').unwrap_or((d, "0"));
    let digits = |s: &str| (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    (digits(whole) && digits(part))
        .then(|| v.parse::<f64>().ok())
        .flatten()
        .filter(|n| n.abs() <= max)
}

/// `s` as part of an address.
#[must_use]
pub fn escaped(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o += &format!("%{b:02X}");
        }
    }
    o
}

/// An address as the X51v sends it (R382): letters, digits and ` ,.'#/-`
/// as they are, any other script's letters in `%XX`; 2 to 60 of them.
#[must_use]
pub fn address(raw: &str) -> Option<String> {
    let b = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = raw.get(i + 1..i + 3)?;
            if !hex
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'A'..=b'F').contains(&c))
            {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let t = String::from_utf8(out).ok()?;
    // (a script's marks are not letters to Rust: anything past ASCII that
    // isn't a sign, a space or a control passes; it only becomes a search)
    let ok = |c: char| {
        c.is_alphanumeric()
            || " ,.'#/-".contains(c)
            || c > '\u{2ff}' && !c.is_control() && !c.is_whitespace()
    };
    ((2..=60).contains(&t.chars().count()) && t.chars().all(ok)).then_some(t)
}

/// A file's name as the X51v lists it.
fn plain(name: &str, most: usize) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || " _.()-".contains(*c))
        .take(most)
        .collect()
}

/// The files of `dir` (and `deep` folders down) ending in one of `ends`,
/// each with when it changed.
fn files(dir: &Path, ends: &[&str], deep: u32, out: &mut Vec<(std::time::SystemTime, PathBuf)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (p, Ok(kind)) = (e.path(), e.file_type()) else {
            continue;
        };
        if kind.is_dir() && deep > 0 {
            files(&p, ends, deep - 1, out);
        } else if kind.is_file()
            && p.extension()
                .is_some_and(|x| ends.iter().any(|e| x.eq_ignore_ascii_case(e)))
            && let Ok(at) = e.metadata().and_then(|m| m.modified())
        {
            out.push((at, p));
        }
    }
}

fn newest(mut f: Vec<(std::time::SystemTime, PathBuf)>, most: usize) -> Vec<PathBuf> {
    f.sort_by_key(|f| std::cmp::Reverse(f.0));
    f.dedup_by(|a, b| a.1 == b.1);
    f.into_iter().take(most).map(|f| f.1).collect()
}

/// A calendar cut to what the X51v can take: its zones, then every
/// repeating event and those from the year `from` on.
#[must_use]
pub fn calendar(text: &str, from: i32) -> String {
    let parts = |name: &str| -> Vec<&str> {
        let (a, z) = (format!("BEGIN:{name}"), format!("END:{name}"));
        let mut rest = text;
        let mut found = Vec::new();
        while let Some(i) = rest.find(&a) {
            let Some(n) = rest[i..].find(&z) else { break };
            found.push(&rest[i..i + n + z.len()]);
            rest = &rest[i + n + z.len()..];
        }
        found
    };
    let mut o = String::from("BEGIN:VCALENDAR\r\n");
    for z in parts("VTIMEZONE") {
        if o.len() + z.len() > 20_000 {
            break;
        }
        o += z;
        o += "\r\n";
    }
    for e in parts("VEVENT") {
        let year = e.find("DTSTART").and_then(|i| {
            let v = &e[i + e[i..].find(':')? + 1..];
            v.get(..4)?.parse::<i32>().ok()
        });
        if e.contains("RRULE:") || year.is_some_and(|y| y >= from) {
            if o.len() + e.len() > MOST - 20 {
                break;
            }
            o += e;
            o += "\r\n";
        }
    }
    o + "END:VCALENDAR\r\n"
}

/// The year of Unix time `t`.
fn year(t: i64) -> i32 {
    // (good to a day at a year's ends, which last year's events allow)
    (1970.0 + t as f64 / 31_556_952.0) as i32
}

const OPEN_METEO: &str = "&current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,cloud_cover,wind_speed_10m,wind_direction_10m,uv_index&hourly=temperature_2m,weather_code,precipitation_probability,is_day,cloud_cover,wind_speed_10m,apparent_temperature,relative_humidity_2m,dew_point_2m,wind_gusts_10m,wind_direction_10m,precipitation,uv_index,visibility&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,sunrise,sunset&forecast_days=10&forecast_hours=24&timezone=auto&timeformat=unixtime";
const TEMPEST: &str = "https://swd.weatherflow.com/swd/rest";

impl Asked for Desk {
    fn answer(&self, line: &str, body: &[u8]) -> Answer {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        let w: Vec<&str> = rest.split(' ').filter(|s| !s.is_empty()).collect();
        match verb {
            "LOAD" => std::fs::read(self.kept("weather-settings.bin")).map_err(|_| 404),
            "SAVE" => self.save(body),
            "FIND" => self.find(rest),
            "ADDR" => {
                let q = address(rest).ok_or(400u16)?;
                let q = escaped(&q);
                self.get(&format!(
                    "https://photon.komoot.io/api/?q={q}&limit=5&lang=en"
                ))
            }
            "HERE" => self.here(),
            "HUB" => self.hub(),
            "RATES" => self.get("https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml"),
            "OPENMETEO" => {
                let (a, o) = at(&w)?;
                self.get(&format!(
                    "https://api.open-meteo.com/v1/forecast?latitude={a}&longitude={o}{OPEN_METEO}"
                ))
            }
            "METNO" => self.met_no(&w),
            "NWS" => self.nws(&w),
            "ALERTS" => {
                let (a, o) = at(&w)?;
                self.get(&format!(
                    "https://api.weather.gov/alerts/active?point={a},{o}"
                ))
            }
            "TEMPEST" => self.tempest(&w),
            "HISTORY" => self.history(&w),
            "FRAMES" => self.frames(),
            "RAIN" => self.rain(&w),
            "LAYERS" => self.layers(&w),
            "PACK" => self.pack(&w),
            "COVER" => self.cover(body),
            "PUT" => self.put(rest, body),
            // what is the on this PC: only while the user is at it
            "CLIP" | "PHOTOS" | "PHOTO" | "FILES" | "FILE" | "ICALS" | "ICAL" => {
                if !self.pc.attended() {
                    return Err(403);
                }
                match verb {
                    "CLIP" => self.clip(),
                    "PHOTOS" => self.photos(&w),
                    "PHOTO" => self.photo(&w),
                    "FILES" => self.listed(&w),
                    "FILE" => self.file(&w),
                    "ICALS" => self.calendars(),
                    _ => self.calendar(&w),
                }
            }
            _ => Err(501),
        }
    }

    fn time(&self) -> (i64, i32) {
        self.pc.time()
    }
}

/// The two numbers of a position, as sent.
fn at<'w>(w: &[&'w str]) -> Result<(&'w str, &'w str), u16> {
    let (Some(a), Some(o)) = (w.first(), w.get(1)) else {
        return Err(400);
    };
    degrees(a, 90.0).and(degrees(o, 180.0)).ok_or(400u16)?;
    Ok((a, o))
}

fn number(w: &[&str], i: usize, digits: usize) -> Result<usize, u16> {
    w.get(i)
        .filter(|s| s.len() <= digits && s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse().ok())
        .ok_or(400)
}

/// The time the X51v kept an answer from.
fn since(w: &[&str]) -> Option<i64> {
    w.get(2)
        .filter(|s| (9..=11).contains(&s.len()))
        .and_then(|s| s.parse().ok())
}

/// Not changed since: good until then.
fn same(until: Option<i64>) -> Answer {
    let u = until.map_or("-".into(), |u| u.to_string());
    Ok(format!("SAME {u}").into_bytes())
}

impl Desk {
    /// Answers from `web` and `pc`, LegacySync's own files in `own`.
    #[must_use]
    pub fn new(
        own: PathBuf,
        checkout: Option<PathBuf>,
        web: Arc<dyn Web>,
        pc: Arc<dyn Pc>,
    ) -> Self {
        Self {
            own,
            checkout,
            web,
            pc,
            pictures: Mutex::default(),
            rain: Arc::new((
                Mutex::new(Rain {
                    host: String::new(),
                    paths: Vec::new(),
                    made: HashMap::new(),
                }),
                Condvar::new(),
            )),
            asked: Mutex::default(),
        }
    }

    /// File `name`: LegacySync's own, else the checkout's.
    fn kept(&self, name: &str) -> PathBuf {
        let own = self.own.join(name);
        match &self.checkout {
            Some(c) if !own.exists() && c.join("local").join(name).exists() => {
                c.join("local").join(name)
            }
            _ => own,
        }
    }

    fn get(&self, url: &str) -> Answer {
        self.web.body(url).map_err(gone)
    }

    fn json(&self, url: &str) -> Result<Json, u16> {
        let b = self.get(url)?;
        std::str::from_utf8(&b)
            .ok()
            .and_then(Json::parse)
            .ok_or(502)
    }

    fn save(&self, body: &[u8]) -> Answer {
        use rp_weather::store::{LEN, LEN_V2};
        if body.len() != LEN && body.len() != LEN_V2 {
            return Err(400);
        }
        let f = self.kept("weather-settings.bin");
        let new = f.with_extension("new");
        std::fs::write(&new, body)
            .and_then(|()| std::fs::rename(&new, &f))
            .map_err(|_| 500u16)?;
        Ok(Vec::new())
    }

    fn find(&self, q: &str) -> Answer {
        let ok = |b: u8| b.is_ascii_alphanumeric() || b" ,.'-".contains(&b);
        if !(2..=40).contains(&q.len()) || !q.bytes().all(ok) {
            return Err(400);
        }
        let q = escaped(q);
        self.get(&format!("https://geocoding-api.open-meteo.com/v1/search?name={q}&count=8&language=en&format=json"))
    }

    /// Where this PC is, named by OpenStreetMap.
    fn here(&self) -> Answer {
        let (lat, lon) = self.pc.place().ok_or(503u16)?;
        let j = self.json(&format!("https://nominatim.openstreetmap.org/reverse?format=jsonv2&zoom=10&lat={lat:.3}&lon={lon:.3}"))?;
        let a = j.get("address").ok_or(502u16)?;
        let name = ["city", "town", "village", "county"]
            .iter()
            .map(|k| a.text(k))
            .find(|t| !t.is_empty())
            .unwrap_or("");
        let t = crate::desk::json_text;
        Ok(format!(
            "{{\"results\":[{{\"name\":{},\"admin1\":{},\"country_code\":{},\"latitude\":{lat:.3},\"longitude\":{lon:.3}}}]}}",
            t(name),
            t(a.text("state")),
            t(&a.text("country_code").to_uppercase()),
        )
        .into_bytes())
    }

    /// LegacySync's address for the X51v, with the key this PC made for
    /// it: over the dock's cable alone, never said in a log.
    fn hub(&self) -> Answer {
        let u = std::fs::read_to_string(self.own.join("x51v-link.txt")).map_err(|_| 404u16)?;
        let u = u.trim();
        let ok = u.split_once("/link?k=").is_some_and(|(at, k)| {
            let host = at.strip_prefix("https://").or(at.strip_prefix("http://"));
            host.is_some_and(|h| {
                (1..=100).contains(&h.len())
                    && h.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".:-".contains(&b))
            }) && k.len() == 32
                && k.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        });
        ok.then(|| u.as_bytes().to_vec()).ok_or(404)
    }

    fn clip(&self) -> Answer {
        let t = self.pc.clipboard().unwrap_or_default();
        let t: String = t
            .chars()
            .filter(|c| (' '..='~').contains(c) || *c == '\n')
            .collect();
        let t = t.trim();
        let t = &t[..t.len().min(1024)];
        if t.is_empty() {
            return Err(404);
        }
        Ok(t.as_bytes().to_vec())
    }

    fn met_no(&self, w: &[&str]) -> Answer {
        let (a, o) = at(w)?;
        let (lat, lon) = (
            degrees(a, 90.0).ok_or(400u16)?,
            degrees(o, 180.0).ok_or(400u16)?,
        );
        let from = since(w);
        // the forecast and the place's clock asked at once
        let (web, zone) = (
            self.web.clone(),
            format!(
                "https://api.open-meteo.com/v1/forecast?latitude={a}&longitude={o}&timezone=auto&forecast_days=1"
            ),
        );
        let east = std::thread::spawn(move || {
            let b = web.body(&zone).ok()?;
            let j = Json::parse(std::str::from_utf8(&b).ok()?)?;
            match j.get("utc_offset_seconds") {
                Some(Json::Num(n)) => Some(*n as i64),
                _ => None,
            }
        });
        let url =
            format!("https://api.met.no/weatherapi/locationforecast/2.0/complete?lat={a}&lon={o}");
        let g = self.web.get(&url, from).map_err(gone)?;
        let until = g.until(self.pc.time().0);
        match g.status {
            304 => return same(until),
            200 | 203 => {}
            _ => return Err(502),
        }
        // (no word of its zone: the nearest hour by its longitude)
        let east = east
            .join()
            .ok()
            .flatten()
            .unwrap_or((lon / 15.0).round() as i64 * 3600);
        let f = forecast::met_no(&g.body, lat, lon, east).ok_or(502u16)?;
        Ok(forecast::stamp(f, g.changed(), until))
    }

    fn nws(&self, w: &[&str]) -> Answer {
        let (a, o) = at(w)?;
        let (lat, lon) = (
            degrees(a, 90.0).ok_or(400u16)?,
            degrees(o, 180.0).ok_or(400u16)?,
        );
        let p = self
            .json(&format!("https://api.weather.gov/points/{a},{o}"))
            .map_err(|_| 404u16)?;
        let p = p.get("properties").ok_or(404u16)?;
        // (its own addresses, and no other's)
        let own = |k: &str| {
            let u = p.text(k).to_string();
            u.starts_with("https://api.weather.gov/").then_some(u)
        };
        let hourly = own("forecastHourly").ok_or(502u16)?;
        // the other two are extras: the hours stand without them
        let extras = ["forecast", "forecastGridData"].map(|k| {
            let (web, u) = (self.web.clone(), own(k));
            std::thread::spawn(move || u.and_then(|u| web.body(&u).ok()).unwrap_or_default())
        });
        let g = self.web.get(&hourly, since(w)).map_err(gone)?;
        let until = g.until(self.pc.time().0);
        match g.status {
            304 => return same(until),
            200 => {}
            _ => return Err(502),
        }
        let [days, grid] = extras.map(|e| e.join().unwrap_or_default());
        let f = forecast::nws(&g.body, &days, &grid, lat, lon).ok_or(502u16)?;
        Ok(forecast::stamp(f, g.changed(), until))
    }

    /// The station's key: the X51v's, else this PC's file. Never said.
    fn station_key(&self, w: &[&str]) -> Result<String, u16> {
        let ok = |k: &str| {
            (8..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if let Some(k) = w.first().filter(|k| ok(k)) {
            return Ok((*k).to_string());
        }
        std::fs::read_to_string(self.kept("tempest-key.txt"))
            .ok()
            .map(|k| k.trim().to_string())
            .filter(|k| ok(k))
            .ok_or(404)
    }

    fn station(&self, key: &str) -> Result<Json, u16> {
        let j = self.json(&format!("{TEMPEST}/stations?token={key}"))?;
        j.list("stations").first().cloned().ok_or(404)
    }

    fn tempest(&self, w: &[&str]) -> Answer {
        let key = self.station_key(w)?;
        let id = self.station(&key)?.count("station_id");
        let b = self.get(&format!("{TEMPEST}/better_forecast?station_id={id}&token={key}&units_temp=c&units_wind=kph&units_pressure=mb&units_precip=mm&units_distance=km"))?;
        Ok(cut::arrays(
            &b,
            &[("hourly", rp_weather::HOURS), ("daily", rp_weather::DAYS)],
        ))
    }

    /// The outdoor unit's last day, each row's first sixteen fields.
    fn history(&self, w: &[&str]) -> Answer {
        let key = self.station_key(w)?;
        let st = self.station(&key)?;
        let unit = st
            .list("devices")
            .iter()
            .find(|d| d.text("device_type") == "ST")
            .map(|d| d.count("device_id"))
            .ok_or(404u16)?;
        let end = self.pc.time().0;
        let j = self.json(&format!(
            "{TEMPEST}/observations/device/{unit}?time_start={}&time_end={end}&token={key}",
            end - 86_400
        ))?;
        let rows: Vec<String> = j
            .list("obs")
            .iter()
            .filter_map(|r| match r {
                Json::List(f) => Some(f),
                _ => None,
            })
            .map(|f| {
                let f: Vec<String> = f
                    .iter()
                    .take(16)
                    .map(|v| match v {
                        Json::Num(n) => n.to_string(),
                        _ => "null".into(),
                    })
                    .collect();
                format!("[{}]", f.join(","))
            })
            .collect();
        Ok(format!("{{\"obs\":[{}]}}", rows.join(",")).into_bytes())
    }

    /// The radar's frames: their times to the X51v, the rest kept.
    fn frames(&self) -> Answer {
        let j = self.json("https://api.rainviewer.com/public/weather-maps.json")?;
        let past = j.get("radar").ok_or(502u16)?.list("past");
        let past = &past[past.len().saturating_sub(rp_weather::radar::PAST)..];
        let host = j.text("host");
        if !host.starts_with("https://") {
            return Err(502);
        }
        let mut r = lock(&self.rain.0);
        r.host = host.into();
        r.paths = past.iter().map(|f| f.text("path").to_string()).collect();
        let keep = r.paths.clone();
        r.made.retain(|(p, _), _| keep.contains(p));
        let times: Vec<_> = past.iter().map(|f| f.count("time").to_string()).collect();
        Ok(times.join(" ").into_bytes())
    }

    /// A frame's rain for the view; asking for one starts them all.
    fn rain(&self, w: &[&str]) -> Answer {
        let n = |i: usize| w.get(i).and_then(|s| s.parse::<i32>().ok()).ok_or(400u16);
        let (f, z, tx, ty, ox, oy) = (n(0)?, n(1)?, n(2)?, n(3)?, n(4)?, n(5)?);
        let inside = |v: i32| (0..256).contains(&v);
        if w.len() != 6
            || !(1..=7).contains(&z)
            || !inside(ox)
            || !inside(oy)
            || tx.abs() > 9999
            || ty.abs() > 9999
        {
            return Err(400);
        }
        let view: View = (z as u32, tx, ty, ox as usize, oy as usize);
        let (m, done) = &*self.rain;
        let mut r = lock(m);
        let mine = usize::try_from(f)
            .ok()
            .and_then(|f| r.paths.get(f).cloned())
            .ok_or(404u16)?;
        // the one asked for first, then the rest of the list
        let mut all = r.paths.clone();
        all.sort_by_key(|p| *p != mine);
        for path in all {
            let key = (path.clone(), view);
            if r.made.contains_key(&key) {
                continue;
            }
            r.made.insert(key.clone(), None);
            let (web, rain, url) = (self.web.clone(), self.rain.clone(), r.host.clone() + &path);
            std::thread::spawn(move || {
                let a = frame(&web, &url, view);
                lock(&rain.0).made.insert(key, Some(a));
                rain.1.notify_all();
            });
        }
        let key = (mine, view);
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            match r.made.get(&key) {
                Some(Some(Ok(b))) => return Ok(b.clone()),
                // (forgotten, so the next ask fetches it again)
                Some(Some(Err(code))) => {
                    let code = *code;
                    r.made.remove(&key);
                    return Err(code);
                }
                Some(None) if Instant::now() < until => {
                    r = done
                        .wait_timeout(r, Duration::from_secs(1))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
                _ => return Err(502),
            }
        }
    }

    /// The radar's base map for a place: one drawn before, or drawn now
    /// where this PC has the drawer (a developer's; the maps' own data is
    /// not LegacySync's to carry).
    fn layers(&self, w: &[&str]) -> Answer {
        if w.len() != 3 && w.len() != 4 {
            return Err(400);
        }
        let three = |s: &str| s.split_once('.').is_some_and(|(_, d)| d.len() == 3);
        let (a, o) = at(w)?;
        let z = number(w, 2, 2)?;
        let lat = degrees(a, 85.0).ok_or(400u16)?;
        if !three(a) || !three(o) || lat.abs() > 85.0 || !(3..=10).contains(&z) {
            return Err(400);
        }
        let name = |z: usize| format!("{a}_{o}_{z}_v2.rpml");
        let own = self.own.join("maps").join(name(z));
        let root = self.checkout.as_deref();
        let maps = root.map(|r| r.join("local").join("maps"));
        let file = match &maps {
            Some(m) if !own.exists() => {
                let cache = m.join("cache");
                let f = cache.join(name(z));
                let (Some(root), false) = (root, f.exists()) else {
                    return map(&f, w.get(3).copied());
                };
                let _ = std::fs::create_dir_all(&cache);
                if let Some(mut c) = draw(root, m, &f, (a, o, z)) {
                    let _ = c.wait();
                }
                // the - key's next steps drawn ahead (R472)
                for z in (6..z).rev() {
                    let next = cache.join(name(z));
                    if !next.exists() {
                        drop(draw(root, m, &next, (a, o, z)));
                    }
                }
                f
            }
            _ => own,
        };
        map(&file, w.get(3).copied())
    }

    /// The default icon pack, for an image with no card.
    fn pack(&self, w: &[&str]) -> Answer {
        let from = number(w, 0, 8)?;
        let mut f = self.own.join("rp-icons0.pak");
        if let (Some(c), false) = (&self.checkout, f.exists()) {
            f = c.join("target").join("load").join("relay-rp-icons0.pak");
        }
        let all = std::fs::read(f).map_err(|_| 404u16)?;
        let from = from.min(all.len());
        let to = (from + rp_weather::settings::PACK_CHUNK).min(all.len());
        Ok(all[from..to].to_vec())
    }

    /// An album's cover found online (R749): the community's chosen front
    /// of the best match that has one, its middle square, as a JPEG the
    /// X51v reads whole.
    fn cover(&self, body: &[u8]) -> Answer {
        let all = String::from_utf8_lossy(body);
        let clean = |s: Option<&str>| -> String {
            let s: String = s
                .unwrap_or("")
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            s.trim().chars().take(120).collect()
        };
        let mut l = all.split('\n');
        let (artist, album) = (clean(l.next()), clean(l.next()));
        if album.is_empty() {
            return Err(400);
        }
        let phrase = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        let mut q = format!("releasegroup:{}", phrase(&album));
        if !artist.is_empty() {
            q = format!("artist:{} AND {q}", phrase(&artist));
        }
        let url = format!(
            "https://musicbrainz.org/ws/2/release-group?query={}&fmt=json&limit=5",
            escaped(&q)
        );
        let mut found = None;
        for turn in 0..3 {
            let mut last = lock(&self.asked);
            if let Some(t) = *last {
                let gap = Duration::from_millis(1100 + 1500 * turn);
                std::thread::sleep(gap.saturating_sub(t.elapsed()));
            }
            let g = self.web.get(&url, None);
            *last = Some(Instant::now());
            drop(last);
            match g.map_err(gone)? {
                // its "slow down"
                g if g.status == 503 => {}
                g if g.status == 200 => {
                    found = Json::parse(&String::from_utf8_lossy(&g.body));
                    break;
                }
                _ => return Err(502),
            }
        }
        let found = found.ok_or(404u16)?;
        for g in found.list("release-groups") {
            let id = g.text("id");
            let ok = id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
            if g.count("score") < 80 || !ok {
                continue;
            }
            // (no front for this one: the next match may have it)
            let Ok(b) = self.get(&format!(
                "https://coverartarchive.org/release-group/{id}/front-250"
            )) else {
                continue;
            };
            if let Some((n, px)) = self.pc.square(&b, 250).filter(|(n, _)| *n >= 32) {
                let rgb: Vec<u8> = px
                    .iter()
                    .flat_map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8])
                    .collect();
                return Ok(crate::capture::jpeg::encode_full(&rgb, n, n, 88));
            }
        }
        Err(404)
    }

    /// An export of the X51v's, kept in Documents\RetroPane.
    fn put(&self, rest: &str, body: &[u8]) -> Answer {
        let name = rest.split_once(' ').ok_or(400u16)?.1.trim();
        let (stem, end) = name.rsplit_once('.').ok_or(400u16)?;
        let ok = (1..=36).contains(&stem.len())
            && !stem.starts_with('.')
            && stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" _.-".contains(&b));
        if !ok || !matches!(end, "vcf" | "ics") {
            return Err(400);
        }
        let dir = self.pc.folders().documents.join("RetroPane");
        std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join(name), body))
            .map_err(|_| 500u16)?;
        Ok(Vec::new())
    }

    fn found_pictures(&self) -> Vec<PathBuf> {
        let mut f = Vec::new();
        let ends = ["jpg", "jpeg", "png", "bmp", "gif"];
        if let Some(c) = &self.checkout {
            files(&c.join("local").join("photos"), &ends, 2, &mut f);
        }
        files(&self.pc.folders().pictures, &ends, 2, &mut f);
        newest(f, PICTURES)
    }

    /// Thirteen pictures' names from the one asked.
    fn photos(&self, w: &[&str]) -> Answer {
        let from = number(w, 0, 3).unwrap_or(0);
        let all = self.found_pictures();
        let mut o = String::new();
        for (i, p) in all.iter().enumerate().skip(from).take(13) {
            let n = p.file_stem().unwrap_or_default().to_string_lossy();
            o += &format!("{i}|{}\n", plain(&n, 28));
        }
        *lock(&self.pictures) = all;
        Ok(o.into_bytes())
    }

    /// Picture n as Contacts keeps it: 96 x 96, 16-bit color.
    fn photo(&self, w: &[&str]) -> Answer {
        const SIDE: usize = 96;
        let i = number(w, 0, 3)?;
        let mut all = lock(&self.pictures);
        if all.is_empty() {
            *all = self.found_pictures();
        }
        let p = all.get(i).cloned().ok_or(404u16)?;
        drop(all);
        let b = std::fs::read(p).map_err(|_| 404u16)?;
        let (n, px) = self.pc.square(&b, SIDE).ok_or(422u16)?;
        // (one smaller than that is spread over it)
        let at = |x: usize, y: usize| px[y * n / SIDE * n + x * n / SIDE];
        let mut o = Vec::with_capacity(SIDE * SIDE * 2);
        for y in 0..SIDE {
            for x in 0..SIDE {
                let c = at(x, y);
                let c = (c >> 8 & 0xF800 | c >> 5 & 0x07E0 | c >> 3 & 0x001F) as u16;
                o.extend(c.to_le_bytes());
            }
        }
        Ok(o)
    }

    fn of_kind(&self, kind: &str) -> Result<Vec<PathBuf>, u16> {
        if !matches!(kind, "vcf" | "ics") {
            return Err(400);
        }
        let at = self.pc.folders();
        let mut f = Vec::new();
        for d in [at.documents.join("RetroPane"), at.downloads, at.desktop] {
            files(&d, &[kind], 0, &mut f);
        }
        Ok(newest(f, 40))
    }

    fn listed(&self, w: &[&str]) -> Answer {
        let mut o = String::new();
        for (i, p) in self.of_kind(w.first().ok_or(400u16)?)?.iter().enumerate() {
            let n = p.file_name().unwrap_or_default().to_string_lossy();
            o += &format!("{i}|{}\n", plain(&n, 40));
        }
        Ok(o.into_bytes())
    }

    fn file(&self, w: &[&str]) -> Answer {
        let i = number(w, 0, 2)?;
        let all = self.of_kind(w.get(1).ok_or(400u16)?)?;
        let b = std::fs::read(all.get(i).ok_or(404u16)?).map_err(|_| 404u16)?;
        if b.len() > MOST { Err(413) } else { Ok(b) }
    }

    /// The calendars listed on this PC (`Name|https://...ics` a line):
    /// their names, and their links never over the cable.
    fn links(&self) -> Vec<(String, String)> {
        let t = std::fs::read_to_string(self.kept("calendars.txt")).unwrap_or_default();
        t.lines()
            .filter_map(|l| l.split_once('|'))
            .map(|(n, u)| (n.trim().to_string(), u.trim().to_string()))
            .filter(|(_, u)| u.starts_with("https://"))
            .collect()
    }

    fn calendars(&self) -> Answer {
        self.calendar_copied();
        let mut o = String::new();
        for (i, (n, _)) in self.links().iter().enumerate() {
            o += &format!("{i}|{n}\n");
        }
        Ok(o.into_bytes())
    }

    /// A calendar's address copied on this PC (the X51v's screen asks for
    /// that) added to the list, named as it names itself.
    fn calendar_copied(&self) {
        let c: String = self
            .pc
            .clipboard()
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        let c = c
            .strip_prefix("webcal://")
            .map_or(c.clone(), |r| format!("https://{r}"));
        let path = c.split('?').next().unwrap_or("");
        let all = self.links();
        if !(20..=420).contains(&c.len())
            || !c.starts_with("https://")
            || c.contains('|')
            || !path.ends_with(".ics")
            || all.iter().any(|(_, u)| *u == c)
        {
            return;
        }
        let Ok(b) = self.web.body(&c) else { return };
        let text = String::from_utf8_lossy(&b);
        let name = text
            .split_once("X-WR-CALNAME:")
            .map(|(_, n)| {
                let n: String = n.lines().next().unwrap_or("").chars().take(40).collect();
                let ok = |c: &char| c.is_ascii_alphanumeric() || " _.@-".contains(*c);
                n.chars().filter(ok).collect::<String>().trim().to_string()
            })
            .filter(|n| !n.is_empty())
            .unwrap_or(format!("Calendar {}", all.len() + 1));
        let f = self.kept("calendars.txt");
        let mut t = std::fs::read_to_string(&f).unwrap_or_default();
        if !t.is_empty() && !t.ends_with('\n') {
            t.push('\n');
        }
        let _ = std::fs::write(&f, format!("{t}{name}|{c}\n"));
    }

    fn calendar(&self, w: &[&str]) -> Answer {
        let i = number(w, 0, 2)?;
        let all = self.links();
        let b = self.get(&all.get(i).ok_or(404u16)?.1)?;
        let from = year(self.pc.time().0) - 1;
        Ok(calendar(&String::from_utf8_lossy(&b), from).into_bytes())
    }
}

/// Map `f`, or nothing where the X51v's own (its CRC-32) is the same.
fn map(f: &Path, theirs: Option<&str>) -> Answer {
    let b = std::fs::read(f).map_err(|_| 404u16)?;
    let ours = format!("{:08x}", rp_weather::store::crc32(&b));
    Ok(if theirs == Some(&ours) { Vec::new() } else { b })
}

/// The checkout's map drawer started, with no window.
fn draw(
    root: &Path,
    maps: &Path,
    to: &Path,
    (lat, lon, z): (&str, &str, usize),
) -> Option<std::process::Child> {
    let mut c = std::process::Command::new("python");
    c.arg("-I")
        .arg(root.join("tools").join("maps").join("radar_layers.py"))
        .arg(maps)
        .arg(
            root.join("local")
                .join("fonts")
                .join("didactgothic")
                .join("DidactGothic-Regular.ttf"),
        )
        .arg(to)
        .args([lat, lon, &z.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW
        c.creation_flags(0x0800_0000);
    }
    c.spawn().ok()
}

/// Rain frame `url` for a view: its nine tiles at once, made one.
fn frame(web: &Arc<dyn Web>, url: &str, (z, tx, ty, ox, oy): View) -> Answer {
    let n = 1i32 << z;
    let got: Vec<_> = (0..9)
        .map(|k| {
            let (x, y) = ((tx + k % 3).rem_euclid(n), ty + k / 3);
            (0..n).contains(&y).then(|| {
                let (web, u) = (web.clone(), format!("{url}/256/{z}/{x}/{y}/2/1_1.png"));
                std::thread::spawn(move || web.body(&u).ok().and_then(|b| tile(&b)))
            })
        })
        .collect();
    let mut tiles: [Option<Vec<u32>>; 9] = Default::default();
    for (t, g) in tiles.iter_mut().zip(got) {
        if let Some(g) = g {
            *t = Some(g.join().ok().flatten().ok_or(502u16)?);
        }
    }
    let f = cut::rain(&tiles, ox, oy).ok_or(422u16)?;
    if f.len() > MOST { Err(422) } else { Ok(f) }
}

/// A tile's pixels, by the X51v's own PNG reader.
fn tile(png: &[u8]) -> Option<Vec<u32>> {
    super::png(png)
        .filter(|(w, h, _)| *w == cut::TILE && *h == cut::TILE)
        .map(|t| t.2)
}
