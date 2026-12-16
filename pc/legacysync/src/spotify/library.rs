//! The library's lists: what is asked of the Web API, what of its answer
//! the X51v's screens show, and the lines it is handed as.

use super::auth::percent;
use super::json::Json;

/// A list the Music app can ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum List {
    /// The playlists owned or followed.
    Playlists,
    /// The owner's own alone: the ones a song can be added to.
    Mine,
    /// What plays after the song playing.
    Queue,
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
    /// What is found by words, of one kind.
    Search(Find, String),
    /// An artist's albums, by the artist's name.
    Artist(String),
}

/// What a search looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Find {
    Songs,
    Albums,
    Playlists,
    Artists,
}

impl Find {
    /// The Web API's word for it, and its answer's field.
    const fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Songs => ("track", "tracks"),
            Self::Albums => ("album", "albums"),
            Self::Playlists => ("playlist", "playlists"),
            Self::Artists => ("artist", "artists"),
        }
    }
}

/// Rows a page: the Web API's most, 10 for a search since 2026-02.
const PAGE: u32 = 50;
const FOUND: u32 = 10;

/// One row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// `S` a song, `A` an album, `P` a playlist that opens, `p` one that
    /// only plays whole (someone else's), `R` an artist.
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
    /// Its cover, the smallest (a row's picture is 44 px).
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
            "mine" => Self::Mine,
            "queue" => Self::Queue,
            "songs" => Self::Songs,
            "albums" => Self::Albums,
            "recent" => Self::Recent,
            "album" => Self::Album(id(field("id"))?),
            "playlist" => Self::Playlist(id(field("id"))?),
            l @ ("search" | "artist") => {
                let q = unpercent(field("q"))?;
                let q = q.trim();
                if q.is_empty() || q.len() > 200 {
                    return None;
                }
                let find = match field("t") {
                    _ if l == "artist" => return Some((Self::Artist(q.to_string()), from)),
                    "track" => Find::Songs,
                    "album" => Find::Albums,
                    "playlist" => Find::Playlists,
                    "artist" => Find::Artists,
                    _ => return None,
                };
                Self::Search(find, q.to_string())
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
            Self::Playlists | Self::Mine => format!("/v1/me/playlists?{page}"),
            // (no pages: the 20 or so ahead are all that is given)
            Self::Queue => "/v1/me/player/queue".into(),
            Self::Songs => format!("/v1/me/tracks?{page}"),
            Self::Albums => format!("/v1/me/albums?{page}"),
            // (no offset: the last 50 are all there are)
            Self::Recent => format!("/v1/me/player/recently-played?limit={PAGE}"),
            Self::Album(i) => format!("/v1/albums/{i}/tracks?{page}"),
            Self::Playlist(i) => format!("/v1/playlists/{i}/items?{page}"),
            Self::Search(t, q) => format!(
                "/v1/search?type={}&limit={FOUND}&offset={from}&q={}",
                t.words().0,
                percent(q)
            ),
            // (through the search: an artist's own list isn't given to a
            // personal app; a quote in the name would end the field)
            Self::Artist(n) => format!(
                "/v1/search?type=album&limit={FOUND}&offset={from}&q={}",
                percent(&format!("artist:\"{}\"", n.replace('"', " ")))
            ),
        }
    }

    /// The part of an answer that holds the list.
    fn part<'a>(&self, j: &'a Json) -> Option<&'a Json> {
        match self {
            Self::Search(t, _) => j.get(t.words().1),
            Self::Artist(_) => j.get("albums"),
            _ => Some(j),
        }
    }

    /// Where the page after the one from row `from` begins, if the list goes
    /// on: by what Spotify sent, not by the rows kept of it (an entry that
    /// plays nothing is left out, and counting the rest would show some
    /// twice).
    #[must_use]
    pub fn next(&self, j: &Json, from: u32) -> Option<u32> {
        let p = self
            .part(j)
            .filter(|_| !matches!(self, Self::Recent | Self::Queue))?;
        let sent = u32::try_from(p.list("items").len()).ok()?;
        // (a search goes no deeper than 1,000)
        let most = if matches!(self, Self::Search(..) | Self::Artist(_)) {
            1000
        } else {
            u32::MAX
        };
        let at = from + sent;
        (sent > 0 && at < p.count("total").min(most)).then_some(at)
    }

    /// The rows of an answer, and how many the whole list has.
    #[must_use]
    pub fn rows(&self, j: &Json) -> (Vec<Row>, u32) {
        let Some(j) = self.part(j) else {
            return (Vec::new(), 0);
        };
        let items = j.list("items");
        let rows = match self {
            Self::Playlists => items.iter().filter_map(playlist).collect(),
            Self::Mine => {
                let own = items.iter().filter_map(playlist);
                own.filter(|r| r.kind == 'P').collect()
            }
            Self::Queue => j.list("queue").iter().filter_map(song).collect::<Vec<_>>(),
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
            Self::Search(t, _) => {
                let one = match t {
                    Find::Songs => song,
                    Find::Albums => album,
                    Find::Playlists => playlist,
                    Find::Artists => |j: &Json| row(j, 'R'),
                };
                items.iter().filter_map(one).collect()
            }
            Self::Artist(_) => items.iter().filter_map(album).collect(),
        };
        let total = match self {
            Self::Recent | Self::Queue => rows.len() as u32,
            _ => j.count("total"),
        };
        (rows, total)
    }
}

/// Where a song kept goes: the Web API's method, path and body for `uri`
/// added to `to` (`liked`, or a playlist's URI), and the list it is then in.
#[must_use]
pub fn added(uri: &str, to: &str) -> Option<(&'static str, String, String, List)> {
    id(uri.strip_prefix("spotify:track:")?)?;
    if to == "liked" {
        let path = format!("/v1/me/library?uris={}", percent(uri));
        return Some(("PUT", path, String::new(), List::Songs));
    }
    let p = id(to.strip_prefix("spotify:playlist:")?)?;
    let (path, body) = (
        format!("/v1/playlists/{p}/items"),
        format!(r#"{{"uris":["{uri}"]}}"#),
    );
    Some(("POST", path, body, List::Playlist(p)))
}

/// Where the page with a list's last row begins.
#[must_use]
pub const fn last_page(total: u32) -> u32 {
    total.saturating_sub(1) / PAGE * PAGE
}

/// The names of `j`'s artists.
fn artists(j: &Json) -> String {
    let n: Vec<&str> = j.list("artists").iter().map(|a| a.text("name")).collect();
    n.join(", ")
}

/// The cover nearest 64 px (Spotify lists 640, 300 and 64: 2 KB against
/// 20 for a row's 44 px), over TLS only.
fn cover(j: &Json) -> String {
    j.list("images")
        .iter()
        .filter(|i| i.text("url").starts_with("https://"))
        .min_by_key(|i| i.count("width").abs_diff(64))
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

/// The playlists of `own` whose names hold every one of `words`, in any
/// case: Spotify's search knows only public ones.
#[must_use]
pub fn mine(own: &[Row], words: &str) -> Vec<Row> {
    let words = words.to_lowercase();
    own.iter()
        .filter(|r| {
            let n = r.name.to_lowercase();
            words.split_whitespace().all(|w| n.contains(w))
        })
        .take(MINE)
        .cloned()
        .collect()
}

/// The most of the owner's own playlists before a search's.
const MINE: usize = 30;

/// The answer's lines: `T` with the whole list's count, where this page
/// began and where the next does (nothing: no more), then a row a line, its
/// fields by tabs.
#[must_use]
pub fn lines(rows: &[Row], total: u32, from: u32, next: Option<u32>) -> String {
    let next = next.map_or(String::new(), |n| n.to_string());
    let mut out = format!("T\t{total}\t{from}\t{next}\n");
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
