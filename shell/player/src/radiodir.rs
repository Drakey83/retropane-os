//! The radio's directory read by the X51v itself (R1020, 2026-12-24).
//!
//! Rule 0. The phone apps (RadioDroid, TuneIn) hold the directory's JSON
//! in memory and ask for it again for every list. LegacySync (R1014) read
//! it on the PC and handed the X51v pages over its link, so a user without
//! the PC app had no radio at all. Here the X51v reads the same open
//! directory (radio-browser.info, CC0, no key) itself, a piece at a time
//! as it comes, never holding the JSON: [`Reader`] keeps only the dozen
//! fields a station's line needs (about 0.8 KB, whatever the answer's
//! size). Each list goes to the card once a day as LegacySync's own lines
//! behind a 1 KB index ([`Head`]: every 50th line's place, each group's
//! first), so a page of the dial is one read of ~10 KB off the card, there
//! at once and offline too, and RAM holds nothing but the index. Music
//! reads the pages exactly as it reads LegacySync's; LegacySync, when it
//! is there, still makes the station sleeves and plays through its link
//! (R1022).

/// Rows a page holds (Music's page, as LegacySync's `PAGE`).
pub const PAGE: usize = 50;

/// The genres on the dial, in its order: their names and the directory's
/// tag (as LegacySync's `GENRES`: the dial is the same either way).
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

/// Stations a genre keeps on the dial, the countries' places and theirs,
/// the popular list's (as LegacySync's).
pub const PER_GENRE: usize = 120;
/// The countries read, the most stations first.
pub const PLACES: usize = 20;
/// Each country's stations kept.
pub const PER_PLACE: usize = 40;
/// The popular list's stations kept.
pub const POPULAR: usize = 500;
/// A search's stations (a page).
pub const FOUND: usize = PAGE;

/// The directory's servers, tried in turn (its own list of mirrors).
pub const MIRRORS: [&str; 4] = [
    "de1.api.radio-browser.info",
    "de2.api.radio-browser.info",
    "fi1.api.radio-browser.info",
    "nl1.api.radio-browser.info",
];

/// The fields kept: their key, where they lie in [`Reader`]'s room and
/// how much of each is kept (a longer value is cut, and a URL cut is
/// refused by [`line`]).
const KEYS: [(&[u8], u16, u16); 15] = [
    (b"url_resolved", 0, 200),
    (b"url", 200, 200),
    (b"name", 400, 96),
    (b"tags", 496, 128),
    (b"country", 624, 96),
    (b"codec", 720, 16),
    (b"bitrate", 736, 8),
    (b"hls", 744, 8),
    (b"votes", 752, 12),
    (b"stationuuid", 764, 40),
    (b"iso_3166_1", 804, 4),
    (b"stationcount", 808, 12),
    (b"id", 820, 40),
    (b"score", 860, 4),
    (b"lastchangetime", 864, 19),
];
const ROOM: usize = 884;
/// The fields, by their place in [`KEYS`]: the stream's address after
/// its playlist is followed.
pub const URL_RESOLVED: usize = 0;
/// The stream's address as listed.
pub const URL: usize = 1;
/// The station's name (and a country's, in the countries' list).
pub const NAME: usize = 2;
/// Its genres, comma-separated.
pub const TAGS: usize = 3;
/// Its country's name.
pub const COUNTRY: usize = 4;
/// Its stream's codec.
pub const CODEC: usize = 5;
/// Its stream's bit rate (kb/s).
pub const BITRATE: usize = 6;
/// Whether its stream is HLS (not played).
pub const HLS: usize = 7;
/// Its listeners' votes.
pub const VOTES: usize = 8;
/// Its directory id.
pub const UUID: usize = 9;
/// Its country's two-letter code.
pub const ISO: usize = 10;
/// A MusicBrainz answer's (R1040: covers found by the X51v).
pub const ID: usize = 12;
/// How sure MusicBrainz is of a match (0-100).
pub const SCORE: usize = 13;
/// When its entry last changed (R1055: `2026-12-25 15:23:45`).
pub const CHANGED: usize = 14;
/// A key longer than any kept is no key of ours.
const KEY_MAX: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cap {
    Skip,
    Key,
    Val(u8),
}

/// The directory's JSON answer (an array of objects) read as it comes: the
/// kept fields of each object of the array, handed over as it closes.
/// Anything else (nested objects and arrays, other keys) passes through
/// without being kept.
pub struct Reader {
    /// The objects read lie this much deeper than an array's (0: the
    /// answer's array's; 1: an array's in the answer's object). Zero for
    /// the array's, so a zeroed reader is one (zeroed RAM, ADR-0005).
    deeper: u8,
    depth: u8,
    in_str: bool,
    /// 0, after a backslash 1, in `\u`'s digits 2 to 5.
    esc: u8,
    u: u32,
    want_key: bool,
    cap: Cap,
    field: Option<u8>,
    scalar: bool,
    key: [u8; KEY_MAX],
    key_n: u8,
    key_long: bool,
    buf: [u8; ROOM],
    len: [u16; KEYS.len()],
    done: bool,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

impl Reader {
    /// Nothing read: the objects of the answer's array.
    #[must_use]
    pub const fn new() -> Self {
        Self::at(2)
    }

    /// Nothing read: the objects at `depth` (3: those of an array inside
    /// the answer's object, as MusicBrainz's `release-groups`).
    #[must_use]
    pub const fn at(depth: u8) -> Self {
        Self {
            deeper: depth.saturating_sub(2),
            depth: 0,
            in_str: false,
            esc: 0,
            u: 0,
            want_key: false,
            cap: Cap::Skip,
            field: None,
            scalar: false,
            key: [0; KEY_MAX],
            key_n: 0,
            key_long: false,
            buf: [0; ROOM],
            len: [0; KEYS.len()],
            done: false,
        }
    }

    /// The answer closed: all of it read.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.done
    }

    /// Field `k` of the object just closed (its bytes, cut to its room).
    #[must_use]
    pub fn get(&self, k: usize) -> &[u8] {
        let (_, at, _) = KEYS[k];
        &self.buf[usize::from(at)..usize::from(at) + usize::from(self.len[k])]
    }

    /// Field `k` as a count (`true` is 1; anything else not a number 0).
    #[must_use]
    pub fn count(&self, k: usize) -> u32 {
        let v = self.get(k);
        if v == b"true" {
            return 1;
        }
        let mut n = 0u32;
        for &c in v {
            if !c.is_ascii_digit() {
                break;
            }
            n = n.saturating_mul(10).saturating_add(u32::from(c - b'0'));
        }
        n
    }

    fn push(&mut self, b: u8) {
        match self.cap {
            Cap::Skip => {}
            Cap::Key => {
                if let Some(k) = self.key.get_mut(usize::from(self.key_n)) {
                    *k = b;
                    self.key_n += 1;
                } else {
                    self.key_long = true;
                }
            }
            Cap::Val(i) => {
                let i = usize::from(i);
                let (_, at, room) = KEYS[i];
                if self.len[i] < room {
                    self.buf[usize::from(at + self.len[i])] = b;
                    self.len[i] += 1;
                }
            }
        }
    }

    fn push_char(&mut self, u: u32) {
        let c = char::from_u32(u).unwrap_or('?');
        let mut b = [0u8; 4];
        for &x in c.encode_utf8(&mut b).as_bytes() {
            self.push(x);
        }
    }

    fn start_val(&mut self) {
        self.cap = match self.field {
            Some(i) => {
                self.len[usize::from(i)] = 0;
                Cap::Val(i)
            }
            None => Cap::Skip,
        };
    }

    fn end_scalar(&mut self) {
        if core::mem::take(&mut self.scalar) {
            (self.cap, self.field) = (Cap::Skip, None);
        }
    }

    /// `bytes` read on; `each` is given every object as it closes.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn feed(&mut self, bytes: &[u8], each: &mut dyn FnMut(&Self)) {
        let at = 2 + self.deeper;
        for &b in bytes {
            if self.done {
                return;
            }
            if self.in_str {
                match self.esc {
                    1 => {
                        if b == b'u' {
                            (self.esc, self.u) = (2, 0);
                        } else {
                            self.esc = 0;
                            self.push(match b {
                                b'n' | b't' | b'r' | b'b' | b'f' => b' ',
                                c => c,
                            });
                        }
                    }
                    2..=5 => {
                        let d = char::from(b).to_digit(16).unwrap_or(0);
                        self.u = self.u * 16 + d;
                        self.esc += 1;
                        if self.esc == 6 {
                            self.esc = 0;
                            self.push_char(self.u);
                        }
                    }
                    _ if b == b'\\' => self.esc = 1,
                    _ if b == b'"' => {
                        self.in_str = false;
                        if self.cap == Cap::Key {
                            let key = &self.key[..usize::from(self.key_n)];
                            self.field = if self.key_long {
                                None
                            } else {
                                KEYS.iter().position(|k| k.0 == key).map(|i| i as u8)
                            };
                            self.cap = Cap::Skip;
                        } else if self.depth == at {
                            (self.cap, self.field) = (Cap::Skip, None);
                        }
                    }
                    _ => self.push(b),
                }
                continue;
            }
            match b {
                b'"' => {
                    self.end_scalar();
                    self.in_str = true;
                    if self.depth != at {
                        self.cap = Cap::Skip;
                    } else if self.want_key {
                        (self.cap, self.key_n, self.key_long) = (Cap::Key, 0, false);
                    } else {
                        self.start_val();
                    }
                }
                b'{' | b'[' => {
                    self.end_scalar();
                    self.depth = self.depth.saturating_add(1);
                    if self.depth == at && b == b'{' {
                        self.len = [0; KEYS.len()];
                        (self.want_key, self.field) = (true, None);
                    } else if self.depth == at + 1 {
                        self.field = None;
                    }
                }
                b'}' | b']' => {
                    self.end_scalar();
                    if self.depth == at && b == b'}' {
                        each(self);
                    }
                    if self.depth == 1 {
                        self.done = true;
                    }
                    self.depth = self.depth.saturating_sub(1);
                }
                b':' if self.depth == at => self.want_key = false,
                b',' => {
                    self.end_scalar();
                    if self.depth == at {
                        (self.want_key, self.field) = (true, None);
                    }
                }
                b' ' | b'\n' | b'\r' | b'\t' => self.end_scalar(),
                _ if self.depth == at && !self.want_key => {
                    if !self.scalar {
                        self.scalar = true;
                        self.start_val();
                    }
                    self.push(b);
                }
                _ => {}
            }
        }
    }
}

/// Which list a station is read for: its line's group and the rest of the
/// line chosen by it.
#[derive(Clone, Copy, Debug)]
pub enum Kind<'a> {
    /// The popular list: its first tag, then its country.
    Popular,
    /// A genre's: the genre, then its country.
    Genre(&'a str),
    /// A country's: the country, then its first tag.
    Place(&'a [u8]),
}

/// A field as a line carries it: no control bytes, trimmed, at most 64
/// bytes on a character's boundary.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn clean(s: &[u8], out: &mut Out<'_>) {
    let s = s.trim_ascii();
    let mut n = s.len().min(64);
    while n < s.len() && n > 0 && (s[n] & 0xC0) == 0x80 {
        n -= 1;
    }
    for &c in &s[..n] {
        out.put(&[if c < 0x20 || c == 0x7F { b' ' } else { c }]);
    }
}

/// A line's bytes into a buffer, refused whole when it overflows.
struct Out<'a> {
    b: &'a mut [u8],
    n: usize,
    over: bool,
}

impl Out<'_> {
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn put(&mut self, x: &[u8]) {
        match self.b.get_mut(self.n..self.n + x.len()) {
            Some(o) => {
                o.copy_from_slice(x);
                self.n += x.len();
            }
            None => self.over = true,
        }
    }
}

/// A count's digits.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn digits(mut v: u32, d: &mut [u8; 10]) -> &[u8] {
    let mut i = d.len();
    loop {
        i -= 1;
        d[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            return &d[i..];
        }
    }
}

/// A country as a line has room for: the directory's formal names said as
/// people say them (LegacySync's `country`).
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn country(name: &[u8]) -> &[u8] {
    let n = name.trim_ascii();
    const SHORT: [(&[u8], &[u8]); 15] = [
        (b"The United States Of America", b"United States"),
        (
            b"The United Kingdom Of Great Britain And Northern Ireland",
            b"United Kingdom",
        ),
        (b"The Russian Federation", b"Russia"),
        (b"Korea, Republic of", b"South Korea"),
        (b"The Republic Of Korea", b"South Korea"),
        (b"Iran (Islamic Republic Of)", b"Iran"),
        (b"Islamic Republic Of Iran", b"Iran"),
        (b"Viet Nam", b"Vietnam"),
        (b"Taiwan, Republic Of China", b"Taiwan"),
        (b"Taiwan, Province Of China", b"Taiwan"),
        (b"Bolivarian Republic Of Venezuela", b"Venezuela"),
        (b"Plurinational State Of Bolivia", b"Bolivia"),
        (b"The Netherlands", b"Netherlands"),
        (b"The Czech Republic", b"Czech Republic"),
        (b"Republic Of Moldova", b"Moldova"),
    ];
    if let Some((_, s)) = SHORT.iter().find(|(l, _)| *l == n) {
        return s;
    }
    if n == b"Czechia" {
        return b"Czech Republic";
    }
    n.strip_prefix(b"The ").unwrap_or(n)
}

/// A URL the X51v can take as a line's first field (printable, no spaces,
/// whole: a cut one is refused).
fn safe_url(u: &[u8]) -> bool {
    u.len() <= 160
        && (u.starts_with(b"http://") || u.starts_with(b"https://"))
        && u.iter().all(u8::is_ascii_graphic)
}

/// Whether an address is a playlist, not a stream (R1060: 7% of the most
/// played answer with HLS the directory doesn't mark, `hls` 0): an
/// `.m3u8`, `.m3u` or `.pls`, or an `/hls/` path.
fn playlist_url(u: &[u8]) -> bool {
    let path = u.split(|&c| c == b'?').next().unwrap_or(u);
    let has = |w: &[u8]| path.windows(w.len()).any(|x| x.eq_ignore_ascii_case(w));
    let ends =
        |w: &[u8]| path.len() >= w.len() && path[path.len() - w.len()..].eq_ignore_ascii_case(w);
    has(b".m3u8") || has(b"/hls/") || ends(b".m3u") || ends(b".pls")
}

/// Servers that turned down every secure hello we have (R1084: the 1,431
/// secure ones of the 1,500 most voted stations, asked from the PC on
/// 2026-12-24).
const REFUSING: [&str; 5] = [
    "classicalradio.world",
    "icecast.teveo.cu",
    "jumpradio.de",
    "net1-cope-rrcast.flumotion.com",
    "uschineseradio.com",
];

/// Whether station `u`'s server is known to refuse a modern secure
/// connection (or is one's subdomain): left out of every list (2026-12-24).
/// A plain `http://` station plays, and stays.
#[must_use]
pub fn refuses(u: &[u8]) -> bool {
    let Some(rest) = u.strip_prefix(b"https://") else {
        return false;
    };
    let host = rest
        .split(|&c| matches!(c, b'/' | b':' | b'?'))
        .next()
        .unwrap_or(rest);
    REFUSING.iter().any(|h| {
        host.len().checked_sub(h.len()).is_some_and(|k| {
            host[k..].eq_ignore_ascii_case(h.as_bytes()) && (k == 0 || host[k - 1] == b'.')
        })
    })
}

/// StreamTheWorld's mount, for an address on one of its numbered nodes
/// (`http://15113.live.streamtheworld.com/977_COUNTRY_SC`): a node the
/// directory saw once, since moved (R1060: 4 of the 150 most played
/// answered 503 from a stale node).
fn stw_mount(u: &[u8]) -> Option<&[u8]> {
    let rest = u
        .strip_prefix(b"http://")
        .or_else(|| u.strip_prefix(b"https://"))?;
    let slash = rest.iter().position(|&c| c == b'/')?;
    let (host, path) = (&rest[..slash], &rest[slash + 1..]);
    let host = host.split(|&c| c == b':').next()?;
    let node = host.strip_suffix(b".live.streamtheworld.com")?;
    let ok = !node.is_empty()
        && node.iter().all(u8::is_ascii_digit)
        && !path.is_empty()
        && path.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_');
    ok.then_some(path)
}

/// The station `r` holds as LegacySync's line (`Z url name by how votes
/// radio:id`) into `out`, for the list `kind`: its length and its group's
/// bytes' place in `out` (the dial's marks), `None` for a station the X51v
/// doesn't play (its codec, HLS, its address) or one without a name or id.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn line(r: &Reader, kind: Kind<'_>, out: &mut [u8]) -> Option<(usize, (usize, usize))> {
    let url = match r.get(URL_RESOLVED) {
        b"" => r.get(URL),
        u => u,
    };
    let codec = r.get(CODEC);
    let plays = [&b"MP3"[..], b"AAC", b"AAC+", b"OGG", b"FLAC"]
        .iter()
        .any(|c| c.eq_ignore_ascii_case(codec));
    if !plays || r.count(HLS) != 0 || !safe_url(url) || playlist_url(url) || refuses(url) {
        return None;
    }
    let (name, id) = (r.get(NAME).trim_ascii(), r.get(UUID).trim_ascii());
    if name.is_empty() || id.is_empty() {
        return None;
    }
    let tags = r.get(TAGS);
    let first = tags
        .split(|&c| c == b',')
        .next()
        .unwrap_or(&[])
        .trim_ascii();
    let place = country(r.get(COUNTRY));
    let mut o = Out {
        b: out,
        n: 0,
        over: false,
    };
    o.put(b"Z\t");
    // StreamTheWorld's own redirect to a live node, never a stale one
    if let Some(mount) = stw_mount(url) {
        o.put(b"http://playerservices.streamtheworld.com/api/livestream-redirect/");
        o.put(mount);
    } else {
        o.put(url);
    }
    o.put(b"\t");
    clean(name, &mut o);
    o.put(b"\t");
    let g0 = o.n;
    // the group, then the rest of the line
    let word = |o: &mut Out<'_>| {
        if let Some((&c, rest)) = first.split_first() {
            let mut w = [0u8; 64];
            let n = (rest.len() + 1).min(w.len());
            w[0] = c.to_ascii_uppercase();
            w[1..n].copy_from_slice(&rest[..n - 1]);
            clean(&w[..n], o);
        }
    };
    let (gap, more_empty) = match kind {
        Kind::Popular => {
            word(&mut o);
            (o.n > g0, place.is_empty())
        }
        Kind::Genre(g) => {
            clean(g.as_bytes(), &mut o);
            (o.n > g0, place.is_empty())
        }
        Kind::Place(p) => {
            clean(p, &mut o);
            (o.n > g0, first.is_empty())
        }
    };
    let g1 = o.n;
    if gap && !more_empty {
        o.put(b", ");
    }
    match kind {
        Kind::Place(_) => word(&mut o),
        _ => clean(place, &mut o),
    }
    o.put(b"\t");
    let kbps = r.count(BITRATE);
    let mut d = [0u8; 10];
    if kbps > 0 {
        o.put(digits(kbps, &mut d));
        o.put(b"K ");
    }
    for &c in codec.iter().take(8) {
        o.put(&[c.to_ascii_uppercase()]);
    }
    o.put(b"\t");
    o.put(digits(r.count(VOTES), &mut d));
    o.put(b"\tradio:");
    clean(id, &mut o);
    o.put(b"\n");
    (!o.over).then_some((o.n, (g0, g1)))
}

/// The lists kept on the card.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum List {
    /// The most voted stations.
    Popular,
    /// The stations by genre.
    Genres,
    /// The stations by country.
    Places,
}

impl List {
    /// The list a page's `r=` names.
    #[must_use]
    pub fn named(w: &[u8]) -> Option<Self> {
        match w {
            b"popular" => Some(Self::Popular),
            b"genres" => Some(Self::Genres),
            b"places" => Some(Self::Places),
            _ => None,
        }
    }

    /// Its file on the card.
    #[must_use]
    pub const fn path(self) -> &'static str {
        match self {
            Self::Popular => "RetroPane/Radio/popular.rpd",
            Self::Genres => "RetroPane/Radio/genres.rpd",
            Self::Places => "RetroPane/Radio/places.rpd",
        }
    }

    /// The most its file may take (its stations at their longest line, its
    /// index; staged that long, linked as long as it came).
    #[must_use]
    pub const fn most(self) -> usize {
        HEAD + LINE_MAX
            * match self {
                Self::Popular => POPULAR,
                Self::Genres => PER_GENRE * GENRES.len(),
                Self::Places => PER_PLACE * PLACES,
            }
    }

    /// Its parts read one after the other (a genre each; the countries,
    /// then a country each).
    #[must_use]
    pub const fn parts(self) -> u8 {
        match self {
            Self::Popular => 1,
            Self::Genres => GENRES.len() as u8,
            Self::Places => 1 + PLACES as u8,
        }
    }

    /// Stations a part keeps.
    #[must_use]
    pub const fn per_part(self) -> usize {
        match self {
            Self::Popular => POPULAR,
            Self::Genres => PER_GENRE,
            Self::Places => PER_PLACE,
        }
    }

    /// R1052: a part's stations in its first, short read (none kept yet):
    /// the dial's first page at once, the whole list read after it.
    #[must_use]
    pub const fn short_part(self) -> usize {
        match self {
            Self::Popular => SHORT_POPULAR,
            Self::Genres => SHORT_GENRE,
            Self::Places => SHORT_PLACE,
        }
    }
}

/// R1052 (2026-12-24; today-0265: Popular 6.6 s, Genres 67 s, all of each
/// list read before its first row showed): a list never kept is read short
/// first (a page's worth), shown, then read whole behind it.
pub const SHORT_POPULAR: usize = 60;
/// A genre's stations in a short read.
pub const SHORT_GENRE: usize = 12;
/// A place's stations in a short read.
pub const SHORT_PLACE: usize = 8;
/// The places read in a short read (the most stations first).
pub const SHORT_PLACES: u8 = 6;
/// A short list's day in its index: never fresh, read whole once it can.
pub const SHORT_DAY: u32 = 1;

/// A line at its longest: four fields of 64 bytes, a URL of 160 and the
/// rest.
pub const LINE_MAX: usize = 160 + 4 * 64 + 48;

/// The query's common words (the directory's own order: the most voted
/// first, stations that work).
const ORDER: &str = "hidebroken=true&order=votes&reverse=true";

/// `s` as a URL's query carries it.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn escape(s: &[u8], out: &mut Out<'_>) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in s {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.put(&[b]);
        } else {
            out.put(&[b'%', HEX[usize::from(b >> 4)], HEX[usize::from(b & 15)]]);
        }
    }
}

/// The address of `list`'s part `part` on mirror `mirror` into `out`
/// (`place`: the country's code, for a place's part): its length.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn address(
    list: List,
    part: u8,
    mirror: usize,
    place: &[u8],
    short: bool,
    out: &mut [u8],
) -> usize {
    let mut o = Out {
        b: out,
        n: 0,
        over: false,
    };
    o.put(b"http://");
    o.put(MIRRORS[mirror % MIRRORS.len()].as_bytes());
    let mut d = [0u8; 10];
    match (list, part) {
        (List::Popular, _) => {
            o.put(b"/json/stations/search?");
            o.put(ORDER.as_bytes());
            // (some are left out as unplayable: more asked than kept)
            o.put(if short { b"&limit=80" } else { b"&limit=600" });
        }
        (List::Genres, k) => {
            o.put(b"/json/stations/bytagexact/");
            escape(GENRES[usize::from(k) % GENRES.len()].1.as_bytes(), &mut o);
            o.put(b"?");
            o.put(ORDER.as_bytes());
            o.put(b"&limit=");
            let n = if short { SHORT_GENRE } else { PER_GENRE };
            o.put(digits(n as u32 * 5 / 4, &mut d));
        }
        (List::Places, 0) => {
            o.put(b"/json/countries?order=stationcount&reverse=true&hidebroken=true");
        }
        (List::Places, _) => {
            o.put(b"/json/stations/bycountrycodeexact/");
            escape(place, &mut o);
            o.put(b"?");
            o.put(ORDER.as_bytes());
            o.put(b"&limit=");
            let n = if short { SHORT_PLACE } else { PER_PLACE };
            o.put(digits(n as u32 * 3 / 2, &mut d));
        }
    }
    if o.over { 0 } else { o.n }
}

/// A search's address (`words` as typed) on mirror `mirror`.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn find_address(words: &[u8], mirror: usize, out: &mut [u8]) -> usize {
    let mut o = Out {
        b: out,
        n: 0,
        over: false,
    };
    o.put(b"http://");
    o.put(MIRRORS[mirror % MIRRORS.len()].as_bytes());
    o.put(b"/json/stations/search?name=");
    escape(words.trim_ascii(), &mut o);
    o.put(b"&");
    o.put(ORDER.as_bytes());
    o.put(b"&limit=120");
    if o.over { 0 } else { o.n }
}

/// A list's file: its index, then its lines.
pub const HEAD: usize = 1024;
/// Lines indexed: every [`PAGE`]th's place, so many.
pub const OFFS: usize = 48;
/// Groups named (the dial's marks).
pub const GROUPS: usize = 24;
const GROUP_NAME: usize = 29;
// (2: R1060, playlists left out and StreamTheWorld by its redirect; a
// list made before is made again; 3: R1084, servers that refuse us)
const MAGIC: &[u8; 5] = b"RPRD3";

/// A list's index, as the first [`HEAD`] bytes of its file.
#[derive(Clone, Copy)]
pub struct Head {
    /// The day it was read (days since 1970), and its lines.
    pub day: u32,
    /// Its lines (stations).
    pub total: u32,
    offs: [u32; OFFS],
    groups: [(u16, u8, [u8; GROUP_NAME]); GROUPS],
    n_groups: u8,
}

impl Head {
    /// None read.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            day: 0,
            total: 0,
            offs: [0; OFFS],
            groups: [(0, 0, [0; GROUP_NAME]); GROUPS],
            n_groups: 0,
        }
    }

    /// As its file's first bytes.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn write(&self, out: &mut [u8; HEAD]) {
        out.fill(0);
        out[..5].copy_from_slice(MAGIC);
        out[5] = self.n_groups;
        out[8..12].copy_from_slice(&self.day.to_le_bytes());
        out[12..16].copy_from_slice(&self.total.to_le_bytes());
        for (k, o) in self.offs.iter().enumerate() {
            out[16 + 4 * k..20 + 4 * k].copy_from_slice(&o.to_le_bytes());
        }
        for (k, (at, n, name)) in self.groups.iter().enumerate() {
            let b = 16 + 4 * OFFS + 32 * k;
            out[b..b + 2].copy_from_slice(&at.to_le_bytes());
            out[b + 2] = *n;
            out[b + 3..b + 32].copy_from_slice(name);
        }
    }

    /// Read from a file's first bytes, checked as untrusted (the card may
    /// hold anything under its name).
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn read(b: &[u8]) -> Option<Self> {
        let mut h = Self::new();
        h.read_into(b).then_some(h)
    }

    /// [`Self::read`] into this head, in place (no 1 KB copies on the
    /// X51v's stack): whether `b` is one; if not, this head is left empty.
    pub fn read_into(&mut self, b: &[u8]) -> bool {
        *self = Self::new();
        let Some(b) = b.get(..HEAD).filter(|b| &b[..5] == MAGIC) else {
            return false;
        };
        let w = |k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
        let h = self;
        h.n_groups = b[5].min(GROUPS as u8);
        (h.day, h.total) = (w(8), w(12));
        if h.total as usize > OFFS * PAGE {
            *h = Self::new();
            return false;
        }
        for (k, o) in h.offs.iter_mut().enumerate() {
            *o = w(16 + 4 * k);
        }
        for k in 0..usize::from(h.n_groups) {
            let o = 16 + 4 * OFFS + 32 * k;
            let at = u16::from_le_bytes([b[o], b[o + 1]]);
            let n = b[o + 2].min(GROUP_NAME as u8);
            let mut name = [0u8; GROUP_NAME];
            name.copy_from_slice(&b[o + 3..o + 32]);
            h.groups[k] = (at, n, name);
        }
        true
    }

    fn group(&self, k: usize) -> (u32, &[u8]) {
        let (at, n, name) = &self.groups[k];
        (u32::from(*at), &name[..usize::from(*n)])
    }

    /// The groups' names and first lines.
    pub fn groups(&self) -> impl Iterator<Item = (u32, &[u8])> {
        (0..usize::from(self.n_groups)).map(|k| self.group(k))
    }
}

impl Default for Head {
    fn default() -> Self {
        Self::new()
    }
}

/// The lines' first sector in a list's file (the index's come first).
const LINES_AT: u32 = (HEAD / 512) as u32;

/// A list's file written as its lines come: whole sectors handed to `put`
/// (its sector in the file, 512 bytes) as they fill, the index last.
pub struct Writer {
    /// The index as it is built.
    pub head: Head,
    /// Bytes of lines so far.
    at: u32,
    buf: [u8; 1024],
    n: usize,
    /// Sectors of lines written (after the index's).
    sector: u32,
    /// Its groups are named (not the popular list's: a group a line).
    marks: bool,
    last: ([u8; GROUP_NAME], u8),
}

impl Writer {
    /// Nothing written; `marks`: its groups named.
    #[must_use]
    pub const fn new(marks: bool) -> Self {
        Self {
            head: Head::new(),
            at: 0,
            buf: [0; 1024],
            n: 0,
            sector: 0,
            marks,
            last: ([0; GROUP_NAME], 0),
        }
    }

    /// Lines written so far.
    #[must_use]
    pub const fn lines(&self) -> u32 {
        self.head.total
    }

    /// Bytes of lines so far.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.at as usize
    }

    /// Line `line` (its group `group`) written on: `false` once the index
    /// is full, or `put` failed.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn add(
        &mut self,
        line: &[u8],
        group: &[u8],
        put: &mut dyn FnMut(u32, &[u8]) -> bool,
    ) -> bool {
        let t = self.head.total as usize;
        if t >= OFFS * PAGE || line.len() > LINE_MAX {
            return false;
        }
        if t.is_multiple_of(PAGE) {
            self.head.offs[t / PAGE] = self.at;
        }
        let g = &group[..group.len().min(GROUP_NAME)];
        if self.marks && (t == 0 || &self.last.0[..usize::from(self.last.1)] != g) {
            let k = usize::from(self.head.n_groups);
            if k < GROUPS {
                let mut name = [0u8; GROUP_NAME];
                name[..g.len()].copy_from_slice(g);
                self.head.groups[k] = (t as u16, g.len() as u8, name);
                self.head.n_groups += 1;
            }
            self.last.0 = [0; GROUP_NAME];
            self.last.0[..g.len()].copy_from_slice(g);
            self.last.1 = g.len() as u8;
        }
        self.buf[self.n..self.n + line.len()].copy_from_slice(line);
        self.n += line.len();
        self.at += line.len() as u32;
        self.head.total += 1;
        while self.n >= 512 {
            if !put(LINES_AT + self.sector, &self.buf[..512]) {
                return false;
            }
            self.sector += 1;
            self.buf.copy_within(512..self.n, 0);
            self.n -= 512;
        }
        true
    }

    /// The last sector and the index written (`day`: today): the file's
    /// length, `None` if `put` failed or it holds no line.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn finish(&mut self, day: u32, put: &mut dyn FnMut(u32, &[u8]) -> bool) -> Option<usize> {
        if self.head.total == 0 {
            return None;
        }
        if self.n > 0 {
            self.buf[self.n..512].fill(0);
            if !put(LINES_AT + self.sector, &self.buf[..512]) {
                return None;
            }
        }
        self.head.day = day;
        let mut h = [0u8; HEAD];
        self.head.write(&mut h);
        (put(0, &h[..512]) && put(1, &h[512..])).then_some(HEAD + self.at as usize)
    }
}

/// `query`'s value of `key` (`r=genres&from=50`).
fn arg<'a>(query: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    query
        .split(|&c| c == b'&')
        .find_map(|p| p.strip_prefix(key).and_then(|v| v.strip_prefix(b"=")))
}

/// A query's `%XX` and `+` undone into `out`: its length.
#[cfg_attr(target_os = "none", optimize(size))]
fn unescape(s: &[u8], out: &mut [u8]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i < s.len() && n < out.len() {
        let hex = |c: u8| char::from(c).to_digit(16);
        out[n] = match s[i] {
            b'%' if i + 2 < s.len() => match (hex(s[i + 1]), hex(s[i + 2])) {
                (Some(a), Some(b)) => {
                    i += 2;
                    (a * 16 + b) as u8
                }
                _ => b'%',
            },
            b'+' => b' ',
            c => c,
        };
        (i, n) = (i + 1, n + 1);
    }
    n
}

/// The list a page asks for and its words (`r=genres&from=50`): `None`
/// for a search (`r=find&q=`) or no list of ours.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn list_of(query: &[u8]) -> Option<List> {
    arg(query, b"r").and_then(List::named)
}

/// A search's words (`r=find&q=jazz`) into `out`: their length, `None`
/// for a page of a list.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn find_of(query: &[u8], out: &mut [u8]) -> Option<usize> {
    (arg(query, b"r")? == b"find").then(|| unescape(arg(query, b"q").unwrap_or(&[]), out))
}

/// The page `query` asks of a list whose index is `h` (as LegacySync's
/// `page`), its lines read by `read` (from a byte of the file, as much as
/// fits: how much came), into `out`: its length.
///
/// # Errors
/// No such group, the file short or `out` too small.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn page(
    h: &Head,
    query: &[u8],
    read: &mut dyn FnMut(u32, &mut [u8]) -> usize,
    out: &mut [u8],
) -> Result<usize, &'static [u8]> {
    let mut lines = |from: usize, mut left: usize, put: &mut dyn FnMut(&[u8])| {
        // from the indexed one at or before `from`
        let mut skip = from % PAGE;
        let mut off = HEAD as u32 + h.offs[from / PAGE];
        let mut chunk = [0u8; 2048];
        while left > 0 {
            let got = read(off, &mut chunk);
            let Some(end) = chunk[..got].iter().rposition(|&c| c == b'\n') else {
                return false;
            };
            for l in chunk[..=end].split_inclusive(|&c| c == b'\n') {
                if left == 0 {
                    break;
                }
                if skip > 0 {
                    skip -= 1;
                } else {
                    if l.first() != Some(&b'Z') {
                        return false;
                    }
                    put(l);
                    left -= 1;
                }
            }
            off += end as u32 + 1;
        }
        true
    };
    let mut groups = |each: &mut dyn FnMut(u32, &[u8])| h.groups().for_each(|(a, g)| each(a, g));
    page_with(h.total as usize, &mut groups, query, &mut lines, out)
}

/// The lines from one on, so many, each handed on: whether all came.
pub(crate) type Lines<'a> = dyn FnMut(usize, usize, &mut dyn FnMut(&[u8])) -> bool + 'a;
/// Each group's first line and name, in order.
pub(crate) type Groups<'a> = dyn FnMut(&mut dyn FnMut(u32, &[u8])) + 'a;

/// [`page`] of a list of `total` lines, wherever it is kept.
#[cfg_attr(target_os = "none", optimize(size))]
pub(crate) fn page_with(
    total: usize,
    groups: &mut Groups<'_>,
    query: &[u8],
    lines: &mut Lines<'_>,
    out: &mut [u8],
) -> Result<usize, &'static [u8]> {
    if total == 0 {
        return Err(b"No stations found");
    }
    let mut want = [0u8; 64];
    let at = match arg(query, b"at") {
        Some(g) => {
            let n = unescape(g, &mut want);
            let mut first = None;
            groups(&mut |a, name| {
                if name.eq_ignore_ascii_case(&want[..n]) {
                    first.get_or_insert(a as usize);
                }
            });
            Some(first.ok_or(&b"no such genre or place"[..])?)
        }
        None => None,
    };
    let from_arg = arg(query, b"from").map_or(0, |f| {
        f.iter()
            .take_while(|c| c.is_ascii_digit())
            .fold(0usize, |n, &c| {
                n.saturating_mul(10).saturating_add(usize::from(c - b'0'))
            })
    });
    let anchor = at.unwrap_or(from_arg).min(total - 1);
    let from = if at.is_some() {
        anchor.saturating_sub(PAGE / 2)
    } else {
        anchor
    };
    let to = (from + PAGE).min(total);
    let mut o = Out {
        b: out,
        n: 0,
        over: false,
    };
    let mut d = [0u8; 10];
    o.put(b"T\t");
    o.put(digits(total as u32, &mut d));
    o.put(b"\t");
    o.put(digits(from as u32, &mut d));
    o.put(b"\t");
    if to < total {
        o.put(digits(to as u32, &mut d));
    }
    o.put(b"\t");
    o.put(digits(anchor as u32, &mut d));
    o.put(b"\n");
    if !lines(from, to - from, &mut |l| o.put(l)) {
        return Err(b"the station list is damaged");
    }
    // R1033's marks: where each group begins near the page, the one it
    // begins in first
    let lo = from.saturating_sub(MARK_REACH) as u32;
    let hi = (from + PAGE + MARK_REACH).min(total) as u32;
    let mut first = None;
    groups(&mut |a, _| {
        if a <= lo {
            first = Some(a);
        }
    });
    let mut n = 0;
    groups(&mut |a, name| {
        if !(Some(a) == first || a > lo && a < hi) || n == MARKS || name.is_empty() {
            return;
        }
        o.put(b"G\t");
        o.put(digits(a, &mut d));
        o.put(b"\t");
        o.put(name);
        o.put(b"\n");
        n += 1;
    });
    if o.over {
        Err(b"too long a page")
    } else {
        Ok(o.n)
    }
}

/// A page's marks at most, and how far past it they reach (LegacySync's).
pub const MARKS: usize = 12;
const MARK_REACH: usize = 40;

/// The page `query` asks of a search's file (index `h`), as [`page`], its
/// jumps after it ([`found`]): its length, 0 if it couldn't be read.
///
/// R1093 (2026-12-24): this was always the first fifty whatever was asked
/// for, so the dial past them asked again and again for a page that never
/// came (28 times in 20 s, today-0274), the station it had been turned to
/// waiting on it.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn found_page(
    h: &Head,
    words: &[u8],
    query: &[u8],
    read: &mut dyn FnMut(u32, &mut [u8]) -> usize,
    places: Option<&Head>,
    out: &mut [u8],
) -> usize {
    let places = &mut |each: &mut dyn FnMut(u32, &[u8])| {
        if let Some(p) = places {
            p.groups().for_each(|(a, g)| each(a, g));
        }
    };
    let Ok(n) = page(h, query, read, out) else {
        return 0;
    };
    found_after(words, h.total as usize, n, places, out)
}

/// A search's page of `n` bytes in `out`, of `total` stations, its jumps
/// after it ([`found`]).
pub(crate) fn found_after(
    words: &[u8],
    total: usize,
    n: usize,
    places: &mut Groups<'_>,
    out: &mut [u8],
) -> usize {
    let Some(t) = out[..n].iter().position(|&c| c == b'\n').map(|t| t + 1) else {
        return 0;
    };
    // (the marks' lines are a list's: a search's file has no groups)
    let from = out[..t]
        .split(|&c| c == b'\t')
        .nth(2)
        .and_then(|f| core::str::from_utf8(f).ok()?.parse().ok())
        .unwrap_or(0);
    found(words, total, from, t, n - t, places, out)
}

/// A search's answer laid out in `out`: of its `n` stations those from
/// `from` on lie as lines in `out[at..at + len]`; the genres and places (`places`, the places list's
/// index when the card has it) whose names hold the words are added as
/// jumps on the dial, and the count line put first: the answer's length.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub(crate) fn found(
    words: &[u8],
    n: usize,
    from: usize,
    at: usize,
    len: usize,
    places: &mut Groups<'_>,
    out: &mut [u8],
) -> usize {
    let w = words.trim_ascii();
    let has = |name: &[u8]| {
        !w.is_empty()
            && name.len() >= w.len()
            && name.windows(w.len()).any(|x| x.eq_ignore_ascii_case(w))
    };
    let mut jumps = [0u8; 4 * 96];
    let mut j = Out {
        b: &mut jumps,
        n: 0,
        over: false,
    };
    let mut k = 0;
    let mut jump = |j: &mut Out<'_>, list: &[u8], name: &[u8], what: &[u8]| {
        if k < 4 {
            k += 1;
            j.put(b"Q\tr=");
            j.put(list);
            j.put(b"&at=");
            escape(name, j);
            j.put(b"\t");
            j.put(name);
            j.put(b"\t");
            j.put(what);
            j.put(b"\t\t0\t\n");
        }
    };
    for (g, _) in GENRES {
        if has(g.as_bytes()) {
            jump(&mut j, b"genres", g.as_bytes(), b"Genre");
        }
    }
    places(&mut |_, name| {
        if has(name) {
            jump(&mut j, b"places", name, b"Place");
        }
    });
    let jn = j.n;
    let mut head = [0u8; 32];
    let mut t = Out {
        b: &mut head,
        n: 0,
        over: false,
    };
    let mut d = [0u8; 10];
    t.put(b"T\t");
    t.put(digits((n + k) as u32, &mut d));
    t.put(b"\t");
    t.put(digits(from as u32, &mut d));
    t.put(b"\t\n");
    let tn = t.n;
    let all = tn + len + jn;
    if all > out.len() || at + len > out.len() {
        return 0;
    }
    out.copy_within(at..at + len, tn);
    out[..tn].copy_from_slice(&head[..tn]);
    out[tn + len..all].copy_from_slice(&jumps[..jn]);
    all
}

/// A name as a Lucene phrase's words: its quotes and backslashes left out.
fn phrase(s: &[u8], out: &mut [u8], n: &mut usize) -> bool {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in s.trim_ascii() {
        if b == b'"' || b == b'\\' || b < 0x20 {
            continue;
        }
        let e: &[u8] = if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            &[b]
        } else {
            &[b'%', HEX[usize::from(b >> 4)], HEX[usize::from(b & 15)]]
        };
        let Some(o) = out.get_mut(*n..*n + e.len()) else {
            return false;
        };
        o.copy_from_slice(e);
        *n += e.len();
    }
    true
}

/// R1040: MusicBrainz's search for `album` by `artist` (`artist` left out when
/// the address would be too long): its address's length, 0 if none fits.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn cover_search(artist: &[u8], album: &[u8], out: &mut [u8; 200]) -> usize {
    for with_artist in [true, false] {
        let mut n = 0;
        let put = |x: &[u8], n: &mut usize, out: &mut [u8; 200]| {
            out.get_mut(*n..*n + x.len()).is_some_and(|o| {
                o.copy_from_slice(x);
                *n += x.len();
                true
            })
        };
        let mut ok = put(
            b"https://musicbrainz.org/ws/2/release-group?query=",
            &mut n,
            out,
        );
        if with_artist && !artist.trim_ascii().is_empty() {
            ok = ok
                && put(b"artist%3A%22", &mut n, out)
                && phrase(artist, out, &mut n)
                && put(b"%22%20AND%20", &mut n, out);
        }
        ok = ok
            && put(b"releasegroup%3A%22", &mut n, out)
            && phrase(album, out, &mut n)
            && put(b"%22&fmt=json&limit=5", &mut n, out);
        if ok {
            return n;
        }
    }
    0
}

/// R1040: a MusicBrainz match's picture's address (the archive's 250-pixel front).
#[must_use]
pub fn cover_picture(id: &[u8; 36], out: &mut [u8; 200]) -> usize {
    let parts: [&[u8]; 3] = [
        b"https://coverartarchive.org/release-group/",
        id,
        b"/front-250",
    ];
    let mut n = 0;
    for p in parts {
        out[n..n + p.len()].copy_from_slice(p);
        n += p.len();
    }
    n
}

/// R1051: a radio song's cover search's address (Deezer, plain http:
/// `crate::ossong` in the shell says why) for `words` (`<artist>\t<song>`) into `out`: its
/// length, 0 if it doesn't fit.
pub fn song_search(words: &[u8], out: &mut [u8; 240]) -> usize {
    const HEAD: &[u8] = b"http://api.deezer.com/search?q=";
    const TAIL: &[u8] = b"&limit=1";
    let mut n = HEAD.len();
    out[..n].copy_from_slice(HEAD);
    for &c in words.trim_ascii() {
        let c = if c == b'\t' { b' ' } else { c };
        let room = out.len() - TAIL.len();
        if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~') {
            if n + 1 > room {
                return 0;
            }
            out[n] = c;
            n += 1;
        } else {
            if n + 3 > room {
                return 0;
            }
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out[n..n + 3].copy_from_slice(&[
                b'%',
                HEX[usize::from(c >> 4)],
                HEX[usize::from(c & 15)],
            ]);
            n += 3;
        }
    }
    out[n..n + TAIL.len()].copy_from_slice(TAIL);
    n + TAIL.len()
}

/// R1051: the first match's cover address in the search's answer, as plain http,
/// into `out`: its length, 0 if there is none.
pub fn song_cover_url(answer: &[u8], out: &mut [u8; 240]) -> usize {
    const KEY: &[u8] = b"\"cover_medium\":\"";
    let Some(at) = answer.windows(KEY.len()).position(|w| w == KEY) else {
        return 0;
    };
    let rest = &answer[at + KEY.len()..];
    let Some(end) = rest.iter().position(|&c| c == b'"') else {
        return 0;
    };
    let mut n = 0;
    let mut v = &rest[..end];
    if let Some(r) = v.strip_prefix(b"https:") {
        out[..5].copy_from_slice(b"http:");
        n = 5;
        v = r;
    }
    let mut i = 0;
    while i < v.len() {
        // JSON's "\/" is "/"
        let c = if v[i] == b'\\' && v.get(i + 1) == Some(&b'/') {
            i += 1;
            b'/'
        } else {
            v[i]
        };
        if n >= out.len() {
            return 0;
        }
        out[n] = c;
        n += 1;
        i += 1;
    }
    // R1142: the last number is how the file is stored. As answered, 20 of
    // 24 songs' covers came in passes (progressive), whose first, 31 pixels
    // a side, is all our reader takes; with a 1 all 24 came whole and sharp.
    if out[..n].ends_with(b"-0-0.jpg") {
        out[n - 5] = b'1';
    }
    if out[..n].starts_with(b"http://") {
        n
    } else {
        0
    }
}

/// R1055: the whole station catalog, kept where the OS lives (2026-12-24):
/// every station the X51v plays as its list line, the most voted first,
/// then a word index (a word's first [`KEY`] bytes and its station's
/// line), sorted, so a search is a binary search of a few card reads,
/// never the network.
pub const CATALOG: &str = "RetroPane/Radio/catalog.rpc";
/// An index word's bytes kept (a longer word checked on its line).
pub const KEY: usize = 8;
/// An index entry: its key, then its line's place (little-endian).
pub const ENTRY: usize = KEY + 4;
/// A search's stations at most (as the directory's search answer).
pub const FOUND_MAX: usize = 120;
/// Candidates read for a search of more than one word.
const TRIED_MAX: usize = 400;
// (2: R1060, 3: R1084, as the lists')
const CAT_MAGIC: &[u8; 8] = b"RPCAT3\0\0";

/// The catalog's header (its first 512 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Catalog {
    /// The day it was read (days since 1970).
    pub day: u32,
    /// Its stations.
    pub total: u32,
    /// Where its lines begin and how long they run.
    pub lines_at: u32,
    /// Its lines' bytes.
    pub lines_len: u32,
    /// Where its index begins, and its entries.
    pub index_at: u32,
    /// Its index's entries.
    pub index_n: u32,
    /// The moment of the newest change it holds: what is asked for next
    /// stops there ([`crate::radionew`]).
    pub seen: [u8; 19],
    /// Where its stations' marks begin ([`crate::radionew::mark`], sorted,
    /// four bytes each).
    pub marks_at: u32,
    /// Its marks (0: a catalog made before it had them).
    pub marks_n: u32,
}

impl Catalog {
    /// Its header's bytes.
    #[must_use]
    pub fn write(&self) -> [u8; 512] {
        let mut b = [0u8; 512];
        b[..8].copy_from_slice(CAT_MAGIC);
        for (k, v) in [
            self.day,
            self.total,
            self.lines_at,
            self.lines_len,
            self.index_at,
            self.index_n,
        ]
        .into_iter()
        .enumerate()
        {
            b[8 + k * 4..12 + k * 4].copy_from_slice(&v.to_le_bytes());
        }
        b[32..51].copy_from_slice(&self.seen);
        // (68: past where the first catalogs kept another word)
        b[68..72].copy_from_slice(&self.marks_at.to_le_bytes());
        b[72..76].copy_from_slice(&self.marks_n.to_le_bytes());
        b
    }

    /// A header read back, if it is one.
    #[must_use]
    pub fn read(b: &[u8]) -> Option<Self> {
        if b.len() < 76 || &b[..8] != CAT_MAGIC {
            return None;
        }
        let w = |k: usize| {
            u32::from_le_bytes([b[8 + k * 4], b[9 + k * 4], b[10 + k * 4], b[11 + k * 4]])
        };
        let mut seen = [0u8; 19];
        seen.copy_from_slice(&b[32..51]);
        Some(Self {
            day: w(0),
            total: w(1),
            lines_at: w(2),
            lines_len: w(3),
            index_at: w(4),
            index_n: w(5),
            seen,
            marks_at: w(15),
            marks_n: w(16),
        })
    }
}

/// A byte folded for matching: ASCII letters small; other bytes as
/// they are (a UTF-8 name's own bytes).
const fn fold(c: u8) -> u8 {
    c.to_ascii_lowercase()
}

/// Whether `c` is part of a word (letters, digits, any non-ASCII byte).
const fn wordy(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c >= 0x80
}

/// `text`'s words, two bytes or more, each handed to `each` folded.
pub fn words_of(text: &[u8], each: &mut dyn FnMut(&[u8])) {
    for w in text.split(|&c| !wordy(c)) {
        if w.len() >= 2 {
            let mut f = [0u8; 64];
            let n = w.len().min(f.len());
            for (o, &c) in f.iter_mut().zip(&w[..n]) {
                *o = fold(c);
            }
            each(&f[..n]);
        }
    }
}

/// A word's index key (its first [`KEY`] bytes folded, zeros after).
#[must_use]
pub fn key_of(word: &[u8]) -> [u8; KEY] {
    let mut k = [0u8; KEY];
    for (o, &c) in k.iter_mut().zip(word) {
        *o = fold(c);
    }
    k
}

/// Whether `line`'s name or what it is by holds `word` (folded) at a
/// word's start.
fn line_has(line: &[u8], word: &[u8]) -> bool {
    let mut f = line.split(|&c| c == b'\t');
    let _ = (f.next(), f.next());
    let (name, by) = (f.next().unwrap_or(&[]), f.next().unwrap_or(&[]));
    [name, by].iter().any(|t| {
        t.split(|&c| !wordy(c))
            .any(|w| w.len() >= word.len() && w.iter().zip(word).all(|(&a, &b)| fold(a) == b))
    })
}

/// Whether `line` is one `query` finds: every word of it on the line.
#[must_use]
pub fn matches(line: &[u8], query: &[u8]) -> bool {
    let (mut any, mut all) = (false, true);
    words_of(query, &mut |w| {
        any = true;
        all &= line_has(line, w);
    });
    any && all
}

/// R1055: `query`'s stations in the catalog `c`, the most voted first,
/// each line handed to `each` (`false`: enough). `read(at, out)` reads the
/// catalog's bytes at `at`: how many came. The first word is looked up in
/// the index; the others checked on each line. Its count.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn search(
    c: &Catalog,
    query: &[u8],
    read: &mut dyn FnMut(u32, &mut [u8]) -> usize,
    each: &mut dyn FnMut(&[u8]) -> bool,
) -> usize {
    let mut ws = [([0u8; 64], 0usize); 6];
    let mut n_ws = 0;
    words_of(query, &mut |w| {
        if n_ws < ws.len() {
            ws[n_ws].0[..w.len()].copy_from_slice(w);
            ws[n_ws].1 = w.len();
            n_ws += 1;
        }
    });
    if n_ws == 0 || c.index_n == 0 {
        return 0;
    }
    let entry = |i: u32, read: &mut dyn FnMut(u32, &mut [u8]) -> usize| {
        let mut e = [0u8; ENTRY];
        (read(c.index_at + i * ENTRY as u32, &mut e) == ENTRY).then_some(e)
    };
    // the first entry whose key's first `p` bytes are past `k`'s
    // (`over`), or not below them
    let bound =
        |k: &[u8; KEY], p: usize, over: bool, read: &mut dyn FnMut(u32, &mut [u8]) -> usize| {
            let (mut lo, mut hi) = (0u32, c.index_n);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                match entry(mid, read) {
                    Some(e) if e[..p] < k[..p] || (over && e[..p] == k[..p]) => lo = mid + 1,
                    Some(_) => hi = mid,
                    None => return None,
                }
            }
            Some(lo)
        };
    // the rarest word looked up (\"bbc radio\": BBC's few, not radio's
    // thousands), the others checked on each line
    let mut best: Option<(u32, u32, usize)> = None;
    for (w, n) in &ws[..n_ws] {
        let (k, p) = (key_of(&w[..*n]), (*n).min(KEY));
        let (Some(lo), Some(hi)) = (bound(&k, p, false, read), bound(&k, p, true, read)) else {
            return 0;
        };
        if best.is_none_or(|(l, h, _)| hi - lo < h - l) {
            best = Some((lo, hi, p));
        }
    }
    let Some((lo, hi, _)) = best else { return 0 };
    let mut at = [0u32; TRIED_MAX];
    let mut n_at = 0;
    // (the candidates' entries read 64 at a time: a few card reads)
    let end = hi.min(lo + TRIED_MAX as u32);
    let mut i = lo;
    while i < end {
        let mut chunk = [0u8; ENTRY * 64];
        let k = ((end - i) as usize).min(64);
        let got = read(c.index_at + i * ENTRY as u32, &mut chunk[..k * ENTRY]) / ENTRY;
        if got == 0 {
            break;
        }
        for e in chunk[..got * ENTRY].as_chunks::<ENTRY>().0 {
            at[n_at] = u32::from_le_bytes([e[KEY], e[KEY + 1], e[KEY + 2], e[KEY + 3]]);
            n_at += 1;
        }
        i += got as u32;
    }
    // (lines lie most voted first: their places so ordered)
    at[..n_at].sort_unstable();
    let mut kept = 0;
    let mut last = u32::MAX;
    for &off in &at[..n_at] {
        if off == last {
            continue;
        }
        last = off;
        let mut b = [0u8; LINE_MAX];
        let got = read(c.lines_at + off, &mut b);
        let Some(end) = b[..got].iter().position(|&x| x == b'\n') else {
            continue;
        };
        let line = &b[..=end];
        if ws[..n_ws].iter().all(|(w, n)| line_has(line, &w[..*n])) {
            kept += 1;
            if !each(line) || kept >= FOUND_MAX {
                break;
            }
        }
    }
    kept
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_search_asks_by_the_songs_words() {
        let mut u = [0u8; 240];
        let n = song_search(b"Daft Punk\tGet Lucky (Radio Edit)", &mut u);
        assert_eq!(
            &u[..n],
            b"http://api.deezer.com/search?q=Daft%20Punk%20Get%20Lucky%20%28Radio%20Edit%29&limit=1"
        );
    }

    #[test]
    fn the_cover_is_read_from_the_answer_as_plain_http() {
        let a = br#"{"data":[{"id":1,"album":{"cover":"x","cover_medium":"https:\/\/cdn-images.dzcdn.net\/images\/cover\/97\/250x250-000000-80-0-0.jpg","cover_big":"y"}}]}"#;
        let mut u = [0u8; 240];
        let n = song_cover_url(a, &mut u);
        assert_eq!(
            &u[..n],
            b"http://cdn-images.dzcdn.net/images/cover/97/250x250-000000-80-0-1.jpg"
        );
        // (another form of address is asked for as it was given)
        let b = br#"{"cover_medium":"http:\/\/covers.test\/7.jpg"}"#;
        let n = song_cover_url(b, &mut u);
        assert_eq!(&u[..n], b"http://covers.test/7.jpg");
        assert_eq!(song_cover_url(br#"{"data":[],"total":0}"#, &mut u), 0);
    }

    use super::*;
    use std::string::String;
    use std::vec::Vec;

    const SAMPLE: &str = r#"[{"changeuuid":"x","stationuuid":"9617a958-0601-11e8-ae97-52543be04c81","name":"Nightwave Plaza","url":"http://radio.plaza.one/mp3","url_resolved":"https://radio.plaza.one/mp3","homepage":"https://plaza.one/","favicon":"","tags":"vaporwave,future funk","country":"The United States Of America","codec":"MP3","bitrate":128,"hls":0,"votes":3021,"geo":{"lat":1.5,"x":[1,{"name":"nested"}]}},
 {"stationuuid":"s2","name":"An HLS one","url_resolved":"http://x/hls.m3u8","codec":"AAC","hls":1,"votes":5},
 {"stationuuid":"s3","name":"Caf\u00e9 \"Jazz\"\nFM","url":"http://jazz.example/s","url_resolved":"","codec":"aac+","bitrate":0,"tags":"","country":"","votes":7}]"#;

    fn read(json: &str, chunk: usize, kind: Kind<'_>) -> (Vec<String>, bool) {
        let mut r = Reader::new();
        let mut lines = Vec::new();
        for c in json.as_bytes().chunks(chunk) {
            r.feed(c, &mut |r| {
                let mut b = [0u8; LINE_MAX];
                if let Some((n, _)) = line(r, kind, &mut b) {
                    lines.push(String::from_utf8(b[..n].to_vec()).unwrap());
                }
            });
        }
        (lines, r.done())
    }

    /// R1084: a station whose server refuses us is on no list; the same
    /// station's plain address is, and a name only ending alike.
    #[test]
    fn a_station_that_refuses_us_is_never_listed() {
        for (u, out) in [
            ("https://jumpradio.de/live", true),
            ("https://WWW.uschineseradio.com:443/a?b", true),
            ("https://net1-cope-rrcast.flumotion.com/cope/x.mp3", true),
            ("http://net1-cope-rrcast.flumotion.com/cope/x.mp3", false),
            ("https://notjumpradio.de/live", false),
            ("https://radio.plaza.one/jumpradio.de", false),
        ] {
            assert_eq!(refuses(u.as_bytes()), out, "{u}");
            let json = SAMPLE.replace("https://radio.plaza.one/mp3", u);
            let (lines, _) = read(&json, 64, Kind::Popular);
            assert_eq!(lines.iter().any(|l| l.contains("Plaza")), !out, "{u}");
        }
    }

    /// R1052: a list never kept is asked short first (its first page).
    /// R1055: a catalog built as the PC builds it, searched as the X51v
    /// searches it: the most voted first, every word on the line.
    #[test]
    fn the_catalog_finds_by_any_word_most_voted_first() {
        let lines: [&[u8]; 3] = [
            b"Z\thttp://a/1\tSmooth Jazz Global\tJazz, USA\t128K MP3\t900\tradio:a\n",
            b"Z\thttp://a/2\tJazz Radio\tJazz, France\t128K MP3\t500\tradio:b\n",
            b"Z\thttp://a/3\tRock Antenne\tRock, Germany\t128K MP3\t300\tradio:c\n",
        ];
        let mut file = vec![0u8; 512];
        let mut entries = Vec::new();
        let lines_at = 512u32;
        let mut off = 0u32;
        for l in lines {
            let mut f = l.split(|&c| c == b'\t');
            let _ = (f.next(), f.next());
            for t in [f.next().unwrap(), f.next().unwrap()] {
                words_of(t, &mut |w| entries.push((key_of(w), off)));
            }
            file.extend_from_slice(l);
            off += l.len() as u32;
        }
        entries.sort();
        let index_at = file.len() as u32;
        for (k, o) in &entries {
            file.extend_from_slice(k);
            file.extend_from_slice(&o.to_le_bytes());
        }
        let c = Catalog {
            day: 1,
            total: 3,
            lines_at,
            lines_len: off,
            index_at,
            index_n: entries.len() as u32,
            seen: *b"2026-12-24 05:00:58",
            marks_at: 0,
            marks_n: 0,
        };
        file[..512].copy_from_slice(&c.write());
        assert_eq!(Catalog::read(&file), Some(c));
        let mut read = |at: u32, out: &mut [u8]| {
            let at = at as usize;
            let n = out.len().min(file.len().saturating_sub(at));
            out[..n].copy_from_slice(&file[at..at + n]);
            n
        };
        let mut got = Vec::new();
        let n = search(&c, b"JAZZ", &mut read, &mut |l| {
            got.push(l.to_vec());
            true
        });
        assert_eq!(n, 2);
        assert!(
            got[0].windows(6).any(|w| w == b"Smooth"),
            "most voted first"
        );
        got.clear();
        assert_eq!(
            search(&c, b"jazz france", &mut read, &mut |l| {
                got.push(l.to_vec());
                true
            }),
            1
        );
        assert!(got[0].windows(10).any(|w| w == b"Jazz Radio"));
        assert_eq!(
            search(&c, b"germ", &mut read, &mut |_| true),
            1,
            "a word's start"
        );
        assert_eq!(search(&c, b"polka", &mut read, &mut |_| true), 0);
    }

    #[test]
    fn a_short_read_asks_a_pages_worth() {
        let mut b = [0u8; 200];
        let n = address(List::Popular, 0, 0, b"", true, &mut b);
        assert!(
            core::str::from_utf8(&b[..n])
                .unwrap()
                .ends_with("&limit=80")
        );
        let n = address(List::Genres, 0, 0, b"", true, &mut b);
        assert!(
            core::str::from_utf8(&b[..n])
                .unwrap()
                .ends_with("&limit=15")
        );
        let n = address(List::Popular, 0, 0, b"", false, &mut b);
        assert!(
            core::str::from_utf8(&b[..n])
                .unwrap()
                .ends_with("&limit=600")
        );
    }

    #[test]
    fn the_directorys_answer_reads_as_legacysyncs_lines_in_any_pieces() {
        for chunk in [1, 2, 7, 64, 4096] {
            let (lines, done) = read(SAMPLE, chunk, Kind::Popular);
            assert!(done, "chunk {chunk}");
            assert_eq!(
                lines,
                [
                    "Z\thttps://radio.plaza.one/mp3\tNightwave Plaza\tVaporwave, United States\t128K MP3\t3021\tradio:9617a958-0601-11e8-ae97-52543be04c81\n",
                    "Z\thttp://jazz.example/s\tCaf\u{e9} \"Jazz\" FM\t\tAAC+\t7\tradio:s3\n",
                ],
                "chunk {chunk}"
            );
        }
    }

    #[test]
    fn musicbrainzs_answer_gives_each_groups_id_and_score() {
        let j = r#"{"created":"x","count":2,"offset":0,"release-groups":[{"id":"aaaaaaaa-0000-0000-0000-000000000001","score":100,"title":"T","artist-credit":[{"name":"A","artist":{"id":"not-this"}}]},{"id":"b2","score":71}]}"#;
        for chunk in [1, 5, 4096] {
            let mut r = Reader::at(3);
            let mut got = Vec::new();
            for c in j.as_bytes().chunks(chunk) {
                r.feed(c, &mut |r| {
                    got.push((
                        String::from_utf8(r.get(ID).to_vec()).unwrap(),
                        r.count(SCORE),
                    ));
                });
            }
            assert!(r.done());
            assert_eq!(
                got,
                [
                    ("aaaaaaaa-0000-0000-0000-000000000001".into(), 100),
                    ("b2".into(), 71)
                ],
                "chunk {chunk}"
            );
        }
    }

    #[test]
    fn a_genre_and_a_place_put_their_own_group_first() {
        let (g, _) = read(SAMPLE, 4096, Kind::Genre("Vaporwave"));
        assert!(g[0].contains("\tVaporwave, United States\t"), "{g:?}");
        let (p, _) = read(SAMPLE, 4096, Kind::Place(b"Japan"));
        assert!(p[0].contains("\tJapan, Vaporwave\t"), "{p:?}");
        assert!(p[1].contains("\tJapan\t"), "{p:?}");
    }

    #[test]
    fn a_long_url_is_refused_not_cut() {
        let long = std::format!(
            r#"[{{"stationuuid":"a","name":"n","url_resolved":"http://x/{}","codec":"MP3"}}]"#,
            "a".repeat(300)
        );
        assert!(read(&long, 9, Kind::Popular).0.is_empty());
    }

    /// A list written as its file, then pages read from it as Music asks.
    fn file(rows: usize, groups: &[&str]) -> (Vec<u8>, Head) {
        let mut file = std::vec![0u8; HEAD + rows * 80 + 1024];
        let mut w = Writer::new(!groups.is_empty());
        for i in 0..rows {
            let g = if groups.is_empty() {
                "x"
            } else {
                groups[i * groups.len() / rows]
            };
            let l =
                std::format!("Z\thttp://s/{i}\tStation {i}\t{g}, Here\t128K MP3\t{i}\tradio:{i}\n");
            assert!(w.add(l.as_bytes(), g.as_bytes(), &mut |s, b| {
                file[s as usize * 512..s as usize * 512 + 512].copy_from_slice(b);
                true
            }));
        }
        let n = w
            .finish(20_000, &mut |s, b| {
                file[s as usize * 512..s as usize * 512 + 512].copy_from_slice(b);
                true
            })
            .unwrap();
        file.truncate(n);
        let h = Head::read(&file).unwrap();
        (file, h)
    }

    fn page_of(file: &[u8], h: &Head, q: &str) -> String {
        let mut out = std::vec![0u8; 32 * 1024];
        let n = page(
            h,
            q.as_bytes(),
            &mut |off, b| {
                let s = &file[(off as usize).min(file.len())..];
                let k = s.len().min(b.len());
                b[..k].copy_from_slice(&s[..k]);
                k
            },
            &mut out,
        )
        .unwrap();
        String::from_utf8(out[..n].to_vec()).unwrap()
    }

    #[test]
    fn a_page_of_the_card_is_legacysyncs_page() {
        let (f, h) = file(500, &[]);
        assert_eq!((h.total, h.day), (500, 20_000));
        let p = page_of(&f, &h, "r=popular&from=0");
        assert!(p.starts_with("T\t500\t0\t50\t0\nZ\thttp://s/0\t"), "{p}");
        assert_eq!(p.lines().filter(|l| l.starts_with('Z')).count(), PAGE);
        let p = page_of(&f, &h, "r=popular&from=480");
        assert!(
            p.starts_with("T\t500\t480\t\t480\nZ\thttp://s/480\t"),
            "{p}"
        );
        assert_eq!(p.lines().filter(|l| l.starts_with('Z')).count(), 20);
        // a page not on the index's step
        let p = page_of(&f, &h, "r=popular&from=73");
        assert!(p.contains("\nZ\thttp://s/73\t"), "{p}");
        assert!(!p.contains("http://s/72\t"), "{p}");
        assert!(!p.contains("\nG\t"), "the popular list names no groups");
    }

    #[test]
    fn a_jump_to_a_genre_centres_it_and_names_the_dial() {
        let names: Vec<&str> = GENRES.iter().map(|g| g.0).collect();
        let (f, h) = file(1920, &names);
        let p = page_of(&f, &h, "r=genres&at=Jazz");
        // Jazz is the eighth genre: line 840, the page from 815
        assert!(p.starts_with("T\t1920\t815\t865\t840\n"), "{p}");
        assert!(
            p.contains("\nG\t720\tElectronic\n"),
            "the group the reach opens in: {p}"
        );
        assert!(p.contains("\nG\t840\tJazz\n"), "{p}");
        assert!(!p.contains("\nG\t960\tClassical\n"), "past the reach: {p}");
        let p = page_of(&f, &h, "r=genres&at=lo-fi");
        assert!(p.starts_with("T\t1920\t1535\t1585\t1560\n"), "{p}");
    }

    #[test]
    fn a_file_not_ours_is_no_index() {
        assert!(Head::read(&[0u8; HEAD]).is_none());
        let mut b = [0u8; HEAD];
        let mut h = Head::new();
        h.total = (OFFS * PAGE + 1) as u32;
        h.write(&mut b);
        assert!(
            Head::read(&b).is_none(),
            "more lines than its index has room for"
        );
    }

    #[test]
    fn a_search_lists_its_stations_then_the_genres_named_so() {
        let mut out = [0u8; 512];
        let rows = b"Z\thttp://a/\tA\t\t\t0\tradio:a\n";
        out[100..100 + rows.len()].copy_from_slice(rows);
        let n = found(b"hop", 1, 0, 100, rows.len(), &mut |_| {}, &mut out);
        let s = core::str::from_utf8(&out[..n]).unwrap();
        assert_eq!(
            s,
            "T\t2\t0\t\nZ\thttp://a/\tA\t\t\t0\tradio:a\nQ\tr=genres&at=Hip-hop\tHip-hop\tGenre\t\t0\t\n"
        );
        // R1093: a long search gives the page asked for, each station at
        // its own place whatever page it came on
        let (f, h) = file(120, &[]);
        let mut read = |off: u32, b: &mut [u8]| {
            let s = &f[(off as usize).min(f.len())..];
            let k = s.len().min(b.len());
            b[..k].copy_from_slice(&s[..k]);
            k
        };
        for (from, rows) in [(0, 50), (57, 50), (95, 25)] {
            let mut out = std::vec![0u8; 32 * 1024];
            let q = std::format!("r=find&q=hop&from={from}");
            let n = found_page(&h, b"hop", q.as_bytes(), &mut read, None, &mut out);
            let s = core::str::from_utf8(&out[..n]).unwrap();
            let first = std::format!("T\t121\t{from}\t\nZ\thttp://s/{from}\t");
            assert!(s.starts_with(&first), "{from}: {s}");
            assert_eq!(s.lines().filter(|l| l.starts_with('Z')).count(), rows);
            assert!(s.contains("\nQ\tr=genres&at=Hip-hop\t"), "{s}");
        }
        let mut q = [0u8; 64];
        let n = find_of(b"r=find&q=lo%20fi+x", &mut q).unwrap();
        assert_eq!(&q[..n], b"lo fi x");
        assert_eq!(list_of(b"r=genres&from=50"), Some(List::Genres));
    }

    /// R1060 (2026-12-24): playlists the directory leaves unmarked are
    /// left out, and a StreamTheWorld station goes by its redirect,
    /// never a stale node.
    #[test]
    fn playlists_are_left_out_and_streamtheworld_goes_by_its_redirect() {
        assert!(playlist_url(b"https://x.example/live/master.m3u8?aid=1"));
        assert!(playlist_url(
            b"http://a.example/ms6/live/x/audio/simulcast/hls/nonuk/pc"
        ));
        assert!(playlist_url(b"http://a.example/listen.PLS"));
        assert!(playlist_url(b"http://a.example/x.m3u"));
        assert!(!playlist_url(b"http://ice.example/stream.mp3"));
        assert!(!playlist_url(b"http://ice.example/m3u8fans?q=.m3u8"));
        assert_eq!(
            stw_mount(b"http://15113.live.streamtheworld.com/977_COUNTRY_SC"),
            Some(&b"977_COUNTRY_SC"[..])
        );
        assert_eq!(
            stw_mount(b"https://23613.live.streamtheworld.com:443/POP90AAC_SC"),
            Some(&b"POP90AAC_SC"[..])
        );
        assert_eq!(
            stw_mount(b"http://playerservices.streamtheworld.com/pls/X.pls"),
            None
        );
        assert_eq!(stw_mount(b"http://1.live.streamtheworld.com/a/b"), None);
    }

    #[test]
    fn every_address_is_one_the_station_client_takes() {
        let mut b = [0u8; 256];
        for list in [List::Popular, List::Genres, List::Places] {
            for part in 0..list.parts() {
                let n = address(list, part, usize::from(part), b"JP", false, &mut b);
                let u = core::str::from_utf8(&b[..n]).unwrap();
                assert!(crate::stream::Url::parse(u).is_ok(), "{u}");
            }
        }
        let n = find_address("café & jazz/fm".as_bytes(), 3, &mut b);
        let u = core::str::from_utf8(&b[..n]).unwrap();
        assert!(crate::stream::Url::parse(u).is_ok(), "{u}");
        // too long a search for an address: none (the read says so)
        assert_eq!(
            find_address(&[b'%'; 180], 0, &mut [0u8; crate::stream::URL_MAX]),
            0
        );
    }

    #[test]
    fn the_addresses_ask_the_directory_for_what_is_kept() {
        let mut b = [0u8; 256];
        let n = address(List::Genres, 5, 1, b"", false, &mut b);
        assert_eq!(
            &b[..n],
            &b"http://de2.api.radio-browser.info/json/stations/bytagexact/hip%20hop?hidebroken=true&order=votes&reverse=true&limit=150"[..]
        );
        let n = address(List::Places, 3, 0, b"JP", false, &mut b);
        assert!(b[..n].ends_with(
            b"/bycountrycodeexact/JP?hidebroken=true&order=votes&reverse=true&limit=60"
        ));
    }

    #[test]
    fn the_search_asks_for_the_album_by_its_artist_or_alone() {
        let mut b = [0u8; 200];
        let n = cover_search(b"Daft Punk", b"Discovery", &mut b);
        assert_eq!(
            &b[..n],
            &b"https://musicbrainz.org/ws/2/release-group?query=artist%3A%22Daft%20Punk%22%20AND%20releasegroup%3A%22Discovery%22&fmt=json&limit=5"[..]
        );
        let long = [b'x'; 120];
        let n = cover_search(&long, b"Discovery", &mut b);
        assert!(n > 0 && !b[..n].windows(6).any(|w| w == b"artist"));
        let n = cover_picture(b"aaaaaaaa-0000-0000-0000-000000000001", &mut b);
        assert!(b[..n].ends_with(b"/aaaaaaaa-0000-0000-0000-000000000001/front-250"));
    }
}
