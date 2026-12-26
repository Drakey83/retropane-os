//! Internet radio's stations for the X51v's tuner (R1014, the owner's pick
//! F3; docs/design/radio.md): the open directory (radio-browser.info, CC0,
//! no key) read here, only the stations the X51v plays kept, and handed to
//! Music as pages of the library's own lines; and a station's sleeve
//! (R1013, the owner's pick H3): its logo on black glass, made here at the
//! size the deck shows.
//!
//! Rule 0. The phone apps (RadioDroid, TuneIn) read the directory's JSON and
//! fetch each logo on the phone: about 1.3 KB a station and a picture of any
//! size and format. Here the PC reads it once and keeps it for
//! [`FRESH`]; the X51v gets ~100 bytes a station and one ready JPEG for
//! the station it tunes, so its one connection and 64 MB never hold JSON,
//! PNG or ICO.

use crate::spotify::http;
use crate::spotify::json::Json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a list is kept before it is read again.
const FRESH: Duration = Duration::from_secs(12 * 3600);

/// Rows a page holds (the X51v's page, `rp_app_music::pclib::ROWS`).
pub const PAGE: usize = 50;

/// The genres on the dial, in its order: their names and the directory's
/// tag. Most-listened first, the owner's own (vaporwave, lo-fi) kept.
pub const GENRES: [(&str, &str); 16] = [
    ("Pop", "pop"),
    ("Rock", "rock"),
    ("News", "news"),
    ("Talk", "talk"),
    ("Dance", "dance"),
    ("Hip-hop", "hip hop"),
    ("Electronic", "electronic"),
    ("Jazz", "jazz"),
    ("Classical", "classical"),
    ("Country", "country"),
    ("Latin", "latin"),
    ("Oldies", "oldies"),
    ("Ambient", "ambient"),
    ("Lo-fi", "lofi"),
    ("Metal", "metal"),
    ("Vaporwave", "vaporwave"),
];

/// Stations a genre keeps on the dial, and the countries' places.
const PER_GENRE: usize = 120;
const PLACES: usize = 20;
const PER_PLACE: usize = 40;
const POPULAR: usize = 500;

/// The directory's servers, tried in turn (its own list of mirrors).
const MIRRORS: [&str; 4] = [
    "de1.api.radio-browser.info",
    "de2.api.radio-browser.info",
    "fi1.api.radio-browser.info",
    "nl1.api.radio-browser.info",
];

/// A station as the X51v gets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    /// The directory's id (the sleeve is asked for by it).
    pub id: String,
    /// Its name.
    pub name: String,
    /// The stream's address, played by the X51v itself.
    pub url: String,
    /// Its logo's address ("": none).
    pub logo: String,
    /// The dial's group it is in (a genre, a country), and the rest of its
    /// line (the country, a genre).
    pub group: String,
    /// See `group`.
    pub more: String,
    /// "128K MP3".
    pub how: String,
    /// Its listeners' votes (the directory's order).
    pub votes: u32,
    /// Its genre's place in [`GENRES`] (the made sleeve's colors).
    pub hue: u8,
}

/// The codecs the X51v's own decoders play (MP3, ADTS AAC, Ogg; FLAC as
/// the card plays it), as the directory names them.
fn playable(codec: &str, hls: bool, url: &str) -> bool {
    let ok = matches!(
        codec.to_ascii_uppercase().as_str(),
        "MP3" | "AAC" | "AAC+" | "OGG" | "FLAC"
    );
    ok && !hls
        && (url.starts_with("http://") || url.starts_with("https://"))
        && safe_url(url)
        && !rp_player::radiodir::refuses(url.as_bytes())
}

/// A URL the X51v can take as a row's first field (printable, no spaces).
fn safe_url(u: &str) -> bool {
    u.len() <= 160 && u.bytes().all(|b| b.is_ascii_graphic())
}

/// A field as a line carries it: no tabs or line ends, at most 64 bytes on a
/// character's boundary.
fn clean(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        let c = if c.is_control() { ' ' } else { c };
        if out.len() + c.len_utf8() > 64 {
            break;
        }
        out.push(c);
    }
    out
}

/// A tag shown as a word ("lo-fi hip hop" -> "Lo-fi hip hop").
fn word(tag: &str) -> String {
    let mut c = tag.trim().chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// A country as a line has room for: the directory's formal names
/// ("The United Kingdom Of Great Britain And Northern Ireland") said as
/// people say them.
fn country(name: &str) -> String {
    let n = name.trim();
    let short = match n {
        "The United States Of America" => "United States",
        "The United Kingdom Of Great Britain And Northern Ireland" => "United Kingdom",
        "The Russian Federation" => "Russia",
        "Korea, Republic of" | "The Republic Of Korea" => "South Korea",
        "Iran (Islamic Republic Of)" | "Islamic Republic Of Iran" => "Iran",
        "Viet Nam" => "Vietnam",
        "Taiwan, Republic Of China" | "Taiwan, Province Of China" => "Taiwan",
        "Bolivarian Republic Of Venezuela" => "Venezuela",
        "Plurinational State Of Bolivia" => "Bolivia",
        "The Netherlands" => "Netherlands",
        "The Czech Republic" | "Czechia" => "Czech Republic",
        "Republic Of Moldova" => "Moldova",
        "The Philippines" => "Philippines",
        _ => n.strip_prefix("The ").unwrap_or(n),
    };
    clean(short)
}

/// The genre a station's tags put it in (its first in [`GENRES`]'s order).
fn hue_of(tags: &str) -> u8 {
    let tags = tags.to_ascii_lowercase();
    GENRES
        .iter()
        .position(|(_, t)| tags.split(',').any(|x| x.trim() == *t))
        .unwrap_or(0) as u8
}

/// The directory's station `j` as the X51v's, its group and line chosen by
/// `group` (`None`: its first tag).
fn station(j: &Json, group: Option<&str>) -> Option<Station> {
    let url = j.text("url_resolved");
    let url = if url.is_empty() { j.text("url") } else { url };
    let hls = j.count("hls") != 0;
    if !playable(j.text("codec"), hls, url) {
        return None;
    }
    let tags = j.text("tags");
    let first = word(tags.split(',').next().unwrap_or(""));
    let country = country(j.text("country"));
    let (group, more) = match group {
        Some(g) => (g.to_string(), country),
        None => (first, country),
    };
    let kbps = j.count("bitrate");
    let codec = j.text("codec").to_ascii_uppercase();
    let how = if kbps > 0 {
        format!("{kbps}K {codec}")
    } else {
        codec
    };
    let logo = j.text("favicon");
    Some(Station {
        id: clean(j.text("stationuuid")),
        name: clean(j.text("name")),
        url: url.to_string(),
        logo: if safe_url(logo) && logo.starts_with("http") {
            logo.to_string()
        } else {
            String::new()
        },
        group: clean(&group),
        more: clean(&more),
        how,
        votes: j.count("votes"),
        hue: hue_of(tags),
    })
    .filter(|s| !s.id.is_empty() && !s.name.is_empty())
}

/// `s` as the address's query carries it.
fn escaped(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A list kept: its stations and, for a dial of groups, where each starts.
#[derive(Default)]
struct List {
    at: Option<Instant>,
    rows: Arc<Vec<Station>>,
}

/// See the module.
#[derive(Default)]
pub struct Directory {
    lists: Mutex<HashMap<String, List>>,
    /// Every station handed over, by id (its sleeve asked for by it).
    known: Mutex<HashMap<String, Station>>,
    /// Sleeves made, by id (the last [`SLEEVES`]).
    sleeves: Mutex<Vec<(String, Vec<u8>)>>,
    /// The mirror that last answered.
    mirror: Mutex<usize>,
}

const SLEEVES: usize = 32;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Directory {
    /// The directory's answer to `path`, from the mirror that last answered
    /// and then the others.
    fn get(&self, path: &str) -> Result<Json, String> {
        let first = *lock(&self.mirror);
        let mut why = String::new();
        for k in 0..MIRRORS.len() {
            let m = (first + k) % MIRRORS.len();
            match http::text("GET", MIRRORS[m], path, "Accept: application/json\r\n", "") {
                Ok((200, body)) => {
                    *lock(&self.mirror) = m;
                    return Json::parse(&body)
                        .ok_or_else(|| "the directory's answer didn't read".into());
                }
                Ok((s, _)) => why = format!("the directory answered {s}"),
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    /// Stations of `path`, each grouped by `group`, `most` at most.
    fn stations(
        &self,
        path: &str,
        group: Option<&str>,
        most: usize,
    ) -> Result<Vec<Station>, String> {
        let j = self.get(path)?;
        let Json::List(all) = j else {
            return Err("the directory's answer wasn't a list".into());
        };
        Ok(all
            .iter()
            .filter_map(|s| station(s, group))
            .take(most)
            .collect())
    }

    /// List `name`, read again once it is [`FRESH`] old.
    fn list(&self, name: &str) -> Result<Arc<Vec<Station>>, String> {
        if let Some(l) = lock(&self.lists).get(name)
            && l.at.is_some_and(|t| t.elapsed() < FRESH)
        {
            return Ok(l.rows.clone());
        }
        let q = "hidebroken=true&order=votes&reverse=true";
        let rows = match name {
            "popular" => self.stations(
                &format!("/json/stations/search?{q}&limit=1000"),
                None,
                POPULAR,
            )?,
            "genres" => {
                // (each genre asked at once: the dial whole in about a
                // second, not sixteen)
                let got: Vec<Result<Vec<Station>, String>> = std::thread::scope(|s| {
                    let all: Vec<_> = GENRES
                        .iter()
                        .map(|(g, tag)| {
                            s.spawn(move || {
                                let path = format!(
                                    "/json/stations/bytagexact/{}?{q}&limit={}",
                                    escaped(tag),
                                    PER_GENRE * 2
                                );
                                self.stations(&path, Some(g), PER_GENRE)
                            })
                        })
                        .collect();
                    all.into_iter()
                        .map(|h| {
                            h.join()
                                .unwrap_or_else(|_| Err("a genre's read failed".into()))
                        })
                        .collect()
                });
                let mut rows = Vec::new();
                for (k, g) in got.into_iter().enumerate() {
                    // (a genre the directory couldn't give is left out)
                    for mut s in g.unwrap_or_default() {
                        s.hue = k as u8;
                        rows.push(s);
                    }
                }
                if rows.is_empty() {
                    return Err("the directory gave no genres".into());
                }
                rows
            }
            "places" => {
                let j =
                    self.get("/json/countries?order=stationcount&reverse=true&hidebroken=true")?;
                let Json::List(all) = j else {
                    return Err("the directory's countries didn't read".into());
                };
                let places: Vec<(String, String)> = all
                    .iter()
                    .map(|c| (c.text("iso_3166_1").to_string(), c.text("name").to_string()))
                    .filter(|(cc, n)| {
                        cc.len() == 2
                            && cc.bytes().all(|b| b.is_ascii_alphabetic())
                            && !n.is_empty()
                    })
                    .take(PLACES)
                    .collect();
                let got: Vec<Vec<Station>> = std::thread::scope(|s| {
                    let all: Vec<_> = places
                        .iter()
                        .map(|(cc, n)| {
                            s.spawn(move || {
                                let path = format!(
                                    "/json/stations/bycountrycodeexact/{cc}?{q}&limit={}",
                                    PER_PLACE * 2
                                );
                                let mut got =
                                    self.stations(&path, None, PER_PLACE).unwrap_or_default();
                                for st in &mut got {
                                    st.more = std::mem::replace(&mut st.group, country(n));
                                }
                                got
                            })
                        })
                        .collect();
                    all.into_iter()
                        .map(|h| h.join().unwrap_or_default())
                        .collect()
                });
                let rows: Vec<Station> = got.into_iter().flatten().collect();
                if rows.is_empty() {
                    return Err("the directory gave no places".into());
                }
                rows
            }
            _ => return Err("no such list".into()),
        };
        let rows = Arc::new(rows);
        {
            let mut k = lock(&self.known);
            for s in rows.iter() {
                k.insert(s.id.clone(), s.clone());
            }
        }
        lock(&self.lists).insert(
            name.to_string(),
            List {
                at: Some(Instant::now()),
                rows: rows.clone(),
            },
        );
        Ok(rows)
    }

    /// The page `query` names (`r=genres&from=50`, `r=genres&at=7`,
    /// `r=find&q=jazz`), as the X51v's lines.
    ///
    /// # Errors
    /// No such list, or the directory couldn't be read.
    pub fn page(&self, query: &str) -> Result<String, String> {
        let arg = |k: &str| {
            query
                .split('&')
                .find_map(|p| p.strip_prefix(k).and_then(|v| v.strip_prefix('=')))
        };
        let list = arg("r").ok_or("no such list")?;
        if list == "find" {
            return self.find(&unescaped(arg("q").unwrap_or("")));
        }
        let rows = self.list(list)?;
        // `at`: a group's first station (the needle goes there)
        let at = match arg("at") {
            Some(g) => rows
                .iter()
                .position(|s| s.group.eq_ignore_ascii_case(g))
                .ok_or("no such genre or place")?,
            None => arg("from").and_then(|f| f.parse().ok()).unwrap_or(0),
        }
        .min(rows.len().saturating_sub(1));
        // (the page starts half a page before it: the dial shows both sides)
        let from = if arg("at").is_some() {
            at.saturating_sub(PAGE / 2)
        } else {
            at
        };
        let mut out = lines(&rows, from, Some(at));
        if matches!(list, "genres" | "places") {
            marks(&rows, from, &mut out);
        }
        Ok(out)
    }

    /// A search: the stations named so, and the genres and places that
    /// are (a jump on the dial each).
    fn find(&self, words: &str) -> Result<String, String> {
        let w = words.trim();
        if w.is_empty() {
            return Ok("T\t0\t0\t\n".into());
        }
        let q = "hidebroken=true&order=votes&reverse=true";
        let found = self.stations(
            &format!("/json/stations/search?name={}&{q}&limit=120", escaped(w)),
            None,
            PAGE,
        )?;
        {
            let mut k = lock(&self.known);
            for s in &found {
                k.insert(s.id.clone(), s.clone());
            }
        }
        let low = w.to_lowercase();
        let mut jumps = Vec::new();
        // a genre anywhere in its name, as places (R1025: "hop" finds
        // Hip-hop, "fi" Lo-fi)
        for (g, _) in GENRES {
            if g.to_lowercase().contains(&low) {
                jumps.push(format!(
                    "Q\tr=genres&at={}\t{g}\tGenre\t\t0\t\n",
                    escaped(g)
                ));
            }
        }
        if let Some(places) = lock(&self.lists).get("places") {
            let mut seen = Vec::new();
            for s in places.rows.iter() {
                if s.group.to_lowercase().contains(&low) && !seen.contains(&s.group) {
                    seen.push(s.group.clone());
                    jumps.push(format!(
                        "Q\tr=places&at={}\t{}\tPlace\t\t0\t\n",
                        escaped(&s.group),
                        s.group
                    ));
                }
            }
        }
        let mut out = format!("T\t{}\t0\t\n", found.len() + jumps.len());
        for s in &found {
            out.push_str(&row(s));
        }
        for j in jumps.iter().take(4) {
            out.push_str(j);
        }
        Ok(out)
    }

    /// Station `id`'s sleeve, as a JPEG at the deck's size.
    ///
    /// # Errors
    /// The directory has no playable station of that id.
    pub fn sleeve(&self, id: &str) -> Result<Vec<u8>, String> {
        self.sleeve_of(id)
    }

    /// Station `id` (R1022: played here for the X51v): as it was handed
    /// over, else asked of the directory (a station saved on the X51v
    /// before this LegacySync started).
    ///
    /// # Errors
    /// The directory has no playable station of that id.
    pub fn station(&self, id: &str) -> Result<Station, String> {
        if let Some(s) = lock(&self.known).get(id) {
            return Ok(s.clone());
        }
        let safe = !id.is_empty()
            && id.len() <= 64
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !safe {
            return Err("not a station's id".into());
        }
        let s = self
            .stations(&format!("/json/stations/byuuid/{id}"), None, 1)?
            .pop()
            .ok_or("no such station")?;
        lock(&self.known).insert(s.id.clone(), s.clone());
        Ok(s)
    }

    fn sleeve_of(&self, id: &str) -> Result<Vec<u8>, String> {
        if let Some((_, b)) = lock(&self.sleeves).iter().find(|(k, _)| k == id) {
            return Ok(b.clone());
        }
        // R1050 (today-0266: 14 sleeves refused "not a station handed
        // over"): the X51v reads its own station lists now (R1055), so a
        // station it plays may never have passed through here: asked of
        // the directory by its id, as `station` does for a saved one
        let s = self.station(id)?;
        let logo = if s.logo.is_empty() {
            None
        } else {
            logo(&s.logo).ok()
        };
        let rgb = sleeve::paint(usize::from(rp_app::kit::MUSIC_SLEEVE), s.hue, logo.as_ref());
        let b = crate::spotify::service::jpeg_of(&rgb, usize::from(rp_app::kit::MUSIC_SLEEVE));
        let mut kept = lock(&self.sleeves);
        if kept.len() == SLEEVES {
            kept.remove(0);
        }
        kept.push((id.to_string(), b.clone()));
        Ok(b)
    }
}

/// `rows` from `from` as a page's lines: `T total from next at`, then a
/// station a line (`Z url name group, more how votes radio:id`).
fn lines(rows: &[Station], from: usize, at: Option<usize>) -> String {
    let to = (from + PAGE).min(rows.len());
    let next = if to < rows.len() {
        to.to_string()
    } else {
        String::new()
    };
    let at = at.map_or(String::new(), |a| a.to_string());
    let mut out = format!("T\t{}\t{from}\t{next}\t{at}\n", rows.len());
    for s in rows.get(from..to).unwrap_or(&[]) {
        out.push_str(&row(s));
    }
    out
}

/// R1033 (the owner's F3 dial: its genres named along the top, across the
/// whole scale): where each group begins near the page, a `G` line each
/// after the stations (`G<tab>index<tab>name`), so the X51v names the dial
/// past the page's own rows. At most [`MARKS`]; a row reader that doesn't
/// know them skips them.
fn marks(rows: &[Station], from: usize, out: &mut String) {
    let lo = from.saturating_sub(MARK_REACH);
    let hi = (from + PAGE + MARK_REACH).min(rows.len());
    let mut n = 0;
    // (the group the reach opens in, from where it began: the dial's left
    // edge is named too)
    let first = rows.get(lo).map_or(lo, |s| {
        rows[..lo]
            .iter()
            .rposition(|r| r.group != s.group)
            .map_or(0, |k| k + 1)
    });
    for i in core::iter::once(first).chain(lo + 1..hi) {
        let g = &rows[i].group;
        let begins = i == 0 || rows[i - 1].group != *g;
        if begins && !g.is_empty() && n < MARKS {
            out.push_str(&format!("G\t{i}\t{}\n", clean(g)));
            n += 1;
        }
    }
}

/// A page's marks at most, and how far past it they reach: the dial shows
/// 38 stations either side of its needle, the needle anywhere in the page.
pub const MARKS: usize = 12;
const MARK_REACH: usize = 40;

fn row(s: &Station) -> String {
    let by = match (s.group.is_empty(), s.more.is_empty()) {
        (false, false) => format!("{}, {}", s.group, s.more),
        (false, true) => s.group.clone(),
        _ => s.more.clone(),
    };
    // (every field cleaned again: a tab or a line's end in one would end it;
    // the URL whole, as `safe_url` let it in: `clean` cut it at 64 bytes,
    // and a longer stream's address played nothing, R1020)
    format!(
        "Z\t{}\t{}\t{}\t{}\t{}\tradio:{}\n",
        s.url,
        clean(&s.name),
        clean(&by),
        clean(&s.how),
        s.votes,
        clean(&s.id)
    )
}

/// A query's `%XX` and `+` undone.
fn unescaped(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let h = std::str::from_utf8(&b[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                if let Some(h) = h {
                    out.push(h);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A logo's pixels: its width, height and RGBA.
pub struct Logo {
    /// Its width.
    pub w: usize,
    /// Its height.
    pub h: usize,
    /// Its pixels, row after row.
    pub rgba: Vec<[u8; 4]>,
}

/// The largest logo file read, and side decoded.
const LOGO_BYTES: usize = 4 << 20;
const LOGO_SIDE: u32 = 2048;

/// A host the PC must not be sent to by a directory's address: its own
/// and the home network's (the logo's address is the directory's, not the
/// owner's).
fn private(host: &str) -> bool {
    let h = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if h == "localhost"
        || h.ends_with(".local")
        || h.ends_with(".lan")
        || !h.contains('.') && !h.contains(':')
    {
        return true;
    }
    match h.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => {
            a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified()
        }
        Ok(std::net::IpAddr::V6(a)) => {
            a.is_loopback() || a.is_unspecified() || (a.segments()[0] & 0xFE00) == 0xFC00
        }
        Err(_) => false,
    }
}

/// `url` split for [`http::ask_on`]: its host, port, TLS and path.
fn parts(url: &str) -> Option<(&str, u16, bool, &str)> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else {
        (false, url.strip_prefix("http://")?)
    };
    let (hostport, path) = rest
        .find('/')
        .map_or((rest, "/"), |k| (&rest[..k], &rest[k..]));
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => (h, p.parse().ok()?),
        _ => (hostport, if secure { 443 } else { 80 }),
    };
    (!host.is_empty()).then_some((host, port, secure, path))
}

/// The logo at `url`, decoded (PNG or JPEG; an icon or a drawing is none).
///
/// # Errors
/// Not to be fetched, or not a picture this reads.
pub fn logo(url: &str) -> Result<Logo, String> {
    let (host, port, secure, path) = parts(url).ok_or("not a logo's address")?;
    if private(host) {
        return Err("a logo on a private network".into());
    }
    let (status, b) = http::ask_on("GET", (host, port, secure), path, "", "")?;
    if status != 200 {
        return Err(format!("its logo's server answered {status}"));
    }
    if b.len() > LOGO_BYTES {
        return Err("its logo is too big".into());
    }
    decode(&b)
}

/// A PNG's or a JPEG's pixels.
///
/// # Errors
/// Neither, or damaged.
pub fn decode(b: &[u8]) -> Result<Logo, String> {
    if b.starts_with(b"\x89PNG") {
        let (w, h) = rp_weather::png::size(b).ok_or("a damaged PNG")?;
        if w == 0 || h == 0 || w > LOGO_SIDE || h > LOGO_SIDE {
            return Err("a PNG past the size read".into());
        }
        let (w, h) = (w as usize, h as usize);
        let mut out = vec![0u32; w * h];
        let mut data = vec![0u8; b.len()];
        let mut raw = vec![0u8; h * (1 + w * 4)];
        rp_weather::png::decode(b, &mut out, &mut data, &mut raw)
            .map_err(|e| format!("its PNG: {e:?}"))?;
        let rgba = out
            .iter()
            .map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
            .collect();
        return Ok(Logo { w, h, rgba });
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        const SIDE: u16 = 256;
        let mut d = rp_pim::jpeg::Decoder::sized(SIDE, SIDE);
        let mut acc = vec![0u32; d.words()];
        let mut at = 0;
        loop {
            match d.feed(&b[at..], true, &mut acc) {
                Ok(rp_pim::jpeg::Progress::Done) => break,
                Ok(rp_pim::jpeg::Progress::More(n)) if n > 0 || at == 0 => at += n,
                Ok(rp_pim::jpeg::Progress::More(_)) => return Err("its JPEG ended early".into()),
                Err(e) => return Err(format!("its JPEG: {e:?}")),
            }
        }
        let n = usize::from(SIDE);
        let mut rgba = Vec::with_capacity(n * n);
        for y in 0..n {
            for x in 0..n {
                let (r, g, b) = d.rgb(&acc, x, y);
                rgba.push([r, g, b, 255]);
            }
        }
        return Ok(Logo { w: n, h: n, rgba });
    }
    Err("its logo is neither PNG nor JPEG".into())
}

pub mod play;
pub mod sleeve;

#[cfg(test)]
mod tests;
