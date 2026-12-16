//! The library's lists: what is asked of the Web API, what of its answer
//! the X51v's screens show, and the lines it is handed as.

use super::auth::percent;
use super::json::Json;

/// A list the Music app can ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum List {
    /// The playlists owned or followed.
    Playlists,
    /// The liked songs.
    Songs,
    /// The saved albums.
    Albums,
    /// The songs played lately.
    Recent,
    /// An album's songs.
    Album(String),
    /// A playlist's songs (the owner's own playlists only, since 2026-02).
    Playlist(String),
    /// Songs, albums and playlists found by words.
    Search(String),
}

/// Rows a page: the Web API's most, 10 for a search since 2026-02.
const PAGE: u32 = 50;
const FOUND: u32 = 10;

/// One row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// `S` a song, `A` an album, `P` a playlist that opens, `p` one that
    /// only plays whole (someone else's).
    pub kind: char,
    /// What Soloist plays.
    pub uri: String,
    /// Its name.
    pub name: String,
    /// Its artists, or a playlist's owner.
    pub by: String,
    /// A song's album.
    pub album: String,
    /// A song's length, or how many songs.
    pub size: u32,
    /// Its cover, about 300 px.
    pub cover: String,
}

/// An id as Spotify writes them (so a path can't be made of one).
fn id(s: &str) -> Option<String> {
    (!s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| s.to_string())
}

/// `%XX` and `+` undone.
fn unpercent(s: &str) -> Option<String> {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(h, 16).ok()?);
                i += 2;
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

impl List {
    /// The list a request's query names (`l=songs`, `l=album&id=...`,
    /// `l=search&q=...`) and the row it starts at (`from=`).
    #[must_use]
    pub fn asked(query: &str) -> Option<(Self, u32)> {
        let field = |k: &str| {
            query
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .find(|(n, _)| *n == k)
                .map_or("", |(_, v)| v)
        };
        let from = match field("from") {
            "" => 0,
            n => n.parse().ok().filter(|&n| n <= 100_000)?,
        };
        let l = match field("l") {
            "playlists" => Self::Playlists,
            "songs" => Self::Songs,
            "albums" => Self::Albums,
            "recent" => Self::Recent,
            "album" => Self::Album(id(field("id"))?),
            "playlist" => Self::Playlist(id(field("id"))?),
            "search" => {
                let q = unpercent(field("q"))?;
                let q = q.trim();
                if q.is_empty() || q.len() > 200 {
                    return None;
                }
                Self::Search(q.to_string())
            }
            _ => return None,
        };
        Some((l, from))
    }

    /// The Web API's path for the page from row `from`.
    #[must_use]
    pub fn path(&self, from: u32) -> String {
        let page = format!("limit={PAGE}&offset={from}");
        match self {
            Self::Playlists => format!("/v1/me/playlists?{page}"),
            Self::Songs => format!("/v1/me/tracks?{page}"),
            Self::Albums => format!("/v1/me/albums?{page}"),
            // (no offset: the last 50 are all there are)
            Self::Recent => format!("/v1/me/player/recently-played?limit={PAGE}"),
            Self::Album(i) => format!("/v1/albums/{i}/tracks?{page}"),
            Self::Playlist(i) => format!("/v1/playlists/{i}/items?{page}"),
            Self::Search(q) => format!(
                "/v1/search?type=track,album,playlist&limit={FOUND}&offset={from}&q={}",
                percent(q)
            ),
        }
    }

    /// The rows of an answer, and how many the whole list has.
    #[must_use]
    pub fn rows(&self, j: &Json) -> (Vec<Row>, u32) {
        let items = j.list("items");
        let rows = match self {
            Self::Playlists => items.iter().filter_map(playlist).collect(),
            Self::Songs | Self::Recent => {
                let mut r: Vec<Row> = items.iter().filter_map(|i| song(i.get("track")?)).collect();
                if *self == Self::Recent {
                    // (a song heard again comes again: once is enough)
                    let mut seen = std::collections::HashSet::new();
                    r.retain(|s| seen.insert(s.uri.clone()));
                }
                r
            }
            Self::Albums => items
                .iter()
                .filter_map(|i| album(i.get("album")?))
                .collect(),
            Self::Album(_) => items.iter().filter_map(song).collect(),
            Self::Playlist(_) => items
                .iter()
                .filter_map(|i| song(i.get("item").or_else(|| i.get("track"))?))
                .collect(),
            Self::Search(_) => {
                let of = |k: &str| j.get(k).map_or(&[][..], |p| p.list("items"));
                let mut r: Vec<Row> = of("tracks").iter().filter_map(song).collect();
                r.extend(of("albums").iter().filter_map(album));
                r.extend(of("playlists").iter().filter_map(playlist));
                r
            }
        };
        let total = match self {
            Self::Search(_) => ["tracks", "albums", "playlists"]
                .iter()
                .filter_map(|k| j.get(k))
                .map(|p| p.count("total"))
                .max()
                .unwrap_or(0),
            Self::Recent => rows.len() as u32,
            _ => j.count("total"),
        };
        (rows, total)
    }
}

/// The names of `j`'s artists.
fn artists(j: &Json) -> String {
    let n: Vec<&str> = j.list("artists").iter().map(|a| a.text("name")).collect();
    n.join(", ")
}

/// The cover nearest 300 px (Spotify lists 640, 300 and 64), over TLS
/// only.
fn cover(j: &Json) -> String {
    j.list("images")
        .iter()
        .filter(|i| i.text("url").starts_with("https://"))
        .min_by_key(|i| i.count("width").abs_diff(300))
        .map_or(String::new(), |i| i.text("url").to_string())
}

fn row(j: &Json, kind: char) -> Option<Row> {
    let uri = j.text("uri");
    // (a local file, or a song taken down: nothing Soloist plays)
    let safe = |b: u8| b.is_ascii_alphanumeric() || b == b':';
    if !uri.starts_with("spotify:") || uri.starts_with("spotify:local") || !uri.bytes().all(safe) {
        return None;
    }
    Some(Row {
        kind,
        uri: uri.to_string(),
        name: j.text("name").to_string(),
        by: artists(j),
        album: String::new(),
        size: 0,
        cover: cover(j),
    })
}

fn song(j: &Json) -> Option<Row> {
    let mut r = row(j, 'S')?;
    r.size = j.count("duration_ms");
    if let Some(a) = j.get("album") {
        r.album = a.text("name").to_string();
        r.cover = cover(a);
    }
    Some(r)
}

fn album(j: &Json) -> Option<Row> {
    let mut r = row(j, 'A')?;
    r.size = j.count("total_tracks");
    Some(r)
}

fn playlist(j: &Json) -> Option<Row> {
    // its songs are given only for the owner's own (2026-02): the field
    // is missing for the rest
    let songs = j.get("items").or_else(|| j.get("tracks"));
    let mut r = row(j, if songs.is_some() { 'P' } else { 'p' })?;
    r.size = songs.map_or(0, |s| s.count("total"));
    r.by = j
        .get("owner")
        .map_or("", |o| o.text("display_name"))
        .to_string();
    Some(r)
}

/// A field's longest, bytes: a screen's row shows far less.
const FIELD: usize = 120;

/// `s` as a field: no tab or control byte, cut at a letter's edge.
fn field(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = if c.is_control() { ' ' } else { c };
        if out.len() + c.len_utf8() > FIELD {
            break;
        }
        out.push(c);
    }
    out
}

/// The answer's lines: `T` with the whole list's count and where this page
/// began, then a row a line, its fields by tabs.
#[must_use]
pub fn lines(rows: &[Row], total: u32, from: u32) -> String {
    let mut out = format!("T\t{total}\t{from}\n");
    for r in rows {
        out.push(r.kind);
        for f in [&r.uri, &r.name, &r.by, &r.album] {
            out.push('\t');
            out.push_str(&field(f));
        }
        out.push_str(&format!("\t{}\t{}\n", r.size, field(&r.cover)));
    }
    out
}
