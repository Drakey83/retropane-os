//! The PC's library as Music holds it (K12, docs/design/spotify.md): one
//! page of LegacySync's lines kept as they came, each row found by where it
//! starts. A row's words are read where they lie, so a page of fifty songs
//! takes its own bytes and 100 more, not fifty records of the longest name
//! each.

/// Rows a page has at most (Spotify's own limit a question).
pub const ROWS: usize = 50;
/// A page's most bytes: fifty rows of an address, two names, an album and a
/// cover (about 220 each), and room for long ones; a longer page keeps the
/// rows that are whole.
pub const BYTES: usize = 14 * 1024;

/// What a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A song: played from its place in the list.
    Song,
    /// An album.
    Album,
    /// A playlist that opens (the).
    Playlist,
    /// A playlist Spotify lists no songs of: it plays whole.
    Whole,
    /// An artist.
    Artist,
    /// An internet radio station (R1014): its address is its stream's,
    /// played by the X51v itself; its cover is `radio:<id>`, its sleeve
    /// made by LegacySync.
    Station,
    /// A genre or a place a search found: its address is the dial's page
    /// that starts there (`r=genres&at=Jazz`).
    Jump,
}

/// One row, its words where they lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// What it is.
    pub kind: Kind,
    /// Its Spotify address (`spotify:track:…`).
    pub uri: &'a str,
    /// Its name.
    pub name: &'a str,
    /// Its artists, or a playlist's owner.
    pub by: &'a str,
    /// A song's album.
    pub album: &'a str,
    /// A song's length in ms; how many songs the others have.
    pub size: u32,
    /// Its cover's address ("": none).
    pub cover: &'a str,
}

impl<'a> Row<'a> {
    /// The row in a line (without its end).
    #[must_use]
    #[optimize(size)]
    pub fn read(line: &'a str) -> Option<Self> {
        let mut rest = Some(line);
        let mut f = core::iter::from_fn(|| part(&mut rest, b'\t'));
        let kind = match f.next()? {
            "S" => Kind::Song,
            "A" => Kind::Album,
            "P" => Kind::Playlist,
            "p" => Kind::Whole,
            "R" => Kind::Artist,
            "Z" => Kind::Station,
            "Q" => Kind::Jump,
            _ => return None,
        };
        let r = Self {
            kind,
            uri: f.next()?,
            name: f.next()?,
            by: f.next()?,
            album: f.next()?,
            size: f.next()?.parse().ok()?,
            cover: f.next()?,
        };
        let ours = |u: &str| match r.kind {
            // (a stream's address: printable, no spaces, http or https)
            Kind::Station => {
                (u.starts_with("http://") || u.starts_with("https://"))
                    && u.bytes().all(|b| b.is_ascii_graphic())
            }
            Kind::Jump => u.starts_with("r=") && u.bytes().all(|b| b.is_ascii_graphic()),
            _ => {
                let safe = |b: u8| b.is_ascii_alphanumeric() || b == b':';
                u.starts_with("spotify:") && u.bytes().all(safe)
            }
        };
        (f.next().is_none() && ours(r.uri)).then_some(r)
    }
}

/// The next part of `rest`, up to a `cut` or its end, and `rest` what
/// comes after (none: that was the last).
///
/// Iterate: the library's splitter searches for any character of Unicode
/// through three layers (1.8 KB in Music's file); a tab and a line's end are
/// one byte each, never part of another letter in UTF-8.
#[optimize(size)]
#[inline(never)]
fn part<'a>(rest: &mut Option<&'a str>, cut: u8) -> Option<&'a str> {
    let s = rest.take()?;
    match s.bytes().position(|b| b == cut) {
        Some(i) => {
            *rest = s.get(i + 1..);
            s.get(..i)
        }
        None => Some(s),
    }
}

/// A page of a list.
pub struct Page {
    text: [u8; BYTES],
    /// Where each row's line starts and ends.
    at: [(u16, u16); ROWS],
    n: usize,
    /// How long the whole list is, and where this page begins in it.
    pub total: u32,
    /// This page's first row's place in the list.
    pub from: u32,
    /// Where the page after this one begins (none: the list ends here).
    next: Option<u32>,
    /// The radio dial's needle, where the PC put it (R1014: a genre's first
    /// station, with half a page before it).
    pub needle: Option<u32>,
    /// R1033: where a genre or a place begins near the page (its place in
    /// the list, its name's bytes in `text`), the dial's names along it.
    marks: [(u32, u16, u16); MARKS],
    nm: usize,
}

/// A page's marks at most (LegacySync's `radio::MARKS`).
pub const MARKS: usize = 12;

impl Default for Page {
    fn default() -> Self {
        Self::new()
    }
}

impl Page {
    /// No page yet, made in place.
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Page {
            text: @each 0,
            at: @each (0, 0),
            n: 0,
            total: 0,
            from: 0,
            next: None,
            needle: None,
            marks: @each (0, 0, 0),
            nm: 0,
        })
    }

    /// No page yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            text: [0; BYTES],
            at: [(0, 0); ROWS],
            n: 0,
            total: 0,
            from: 0,
            next: None,
            needle: None,
            marks: [(0, 0, 0); MARKS],
            nm: 0,
        }
    }

    /// LegacySync's answer taken in place of the page before; `false` (and
    /// no rows) if it isn't a page. A row that doesn't read is left out.
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn take(&mut self, body: &[u8]) -> bool {
        (self.n, self.total, self.from, self.next, self.needle) = (0, 0, 0, None, None);
        self.nm = 0;
        // (cut to the last whole line that fits)
        let room = &body[..body.len().min(BYTES)];
        let Some(end) = room.iter().rposition(|&c| c == b'\n') else {
            return false;
        };
        let Ok(text) = core::str::from_utf8(&room[..=end]) else {
            return false;
        };
        let mut lines = Some(text);
        let first = part(&mut lines, b'\n').unwrap_or("");
        let mut at = first.len() + 1;
        let mut first = Some(first.strip_suffix('\r').unwrap_or(first));
        let mut head = core::iter::from_fn(|| part(&mut first, b'\t'));
        let (Some("T"), Some(total), Some(from)) = (head.next(), head.next(), head.next()) else {
            return false;
        };
        let (Ok(total), Ok(from)) = (total.parse(), from.parse()) else {
            return false;
        };
        (self.total, self.from) = (total, from);
        // (only ever on: never a page that leads back to itself)
        let next = head.next().and_then(|n| n.parse().ok());
        self.next = next.filter(|&n: &u32| n > from);
        self.needle = head.next().and_then(|n| n.parse().ok());
        while let Some(line) = part(&mut lines, b'\n').filter(|_| at < text.len()) {
            let to = at + line.len() + 1;
            if self.n < ROWS && Row::read(line).is_some() {
                // (both fit: BYTES is under 64 KB)
                self.at[self.n] = (at as u16, (to - 1) as u16);
                self.n += 1;
            } else if let Some(m) = line.strip_prefix("G\t")
                && let mut m = Some(m)
                && let (Some(k), Some(name)) = (part(&mut m, b'\t'), m)
                && let Ok(k) = k.parse()
                && self.nm < MARKS
                && !name.is_empty()
            {
                let start = to - name.len() - 1;
                self.marks[self.nm] = (k, start as u16, (start + name.len()) as u16);
                self.nm += 1;
            }
            at = to;
        }
        self.text[..text.len()].copy_from_slice(text.as_bytes());
        if body.len() > BYTES {
            // (cut: on from the first row that isn't here)
            self.next = Some(from + self.n as u32);
        }
        true
    }

    /// The rows it has.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.n
    }

    /// R1093: its stations, from its first row to its first jump.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn stations(&self) -> u32 {
        (0..self.n)
            .take_while(|&i| self.row(i).is_some_and(|r| r.kind == Kind::Station))
            .count() as u32
    }

    /// Whether it has none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Row `i`.
    #[must_use]
    pub fn row(&self, i: usize) -> Option<Row<'_>> {
        let &(a, b) = self.at[..self.n].get(i)?;
        let line = self.text.get(usize::from(a)..usize::from(b))?;
        Row::read(core::str::from_utf8(line).ok()?)
    }

    /// Mark `k` (R1033): where its genre or place begins, and its name.
    #[must_use]
    pub fn mark(&self, k: usize) -> Option<(u32, &[u8])> {
        let &(i, a, b) = self.marks[..self.nm].get(k)?;
        Some((i, self.text.get(usize::from(a)..usize::from(b))?))
    }

    /// Where the page after this one begins, if the list goes on.
    #[must_use]
    pub const fn next(&self) -> Option<u32> {
        self.next
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::string::String;

    fn page(rows: usize, name: &str) -> String {
        let mut s = std::format!("T\t{}\t50\t{}\n", 50 + rows + 1, 50 + rows);
        for i in 0..rows {
            s += &std::format!(
                "S\tspotify:track:{i}\t{name} {i}\tBand\tAlbum\t{}\thttps://i.scdn.co/image/{i}\n",
                1000 * i
            );
        }
        s
    }

    #[test]
    fn a_page_s_rows_are_read_where_they_lie() {
        let mut p = Page::new();
        assert!(p.take(page(50, "Señorita").as_bytes()));
        assert_eq!(
            (p.len(), p.total, p.from, p.next()),
            (50, 101, 50, Some(100))
        );
        let r = p.row(49).unwrap();
        assert_eq!(
            (r.kind, r.name, r.size),
            (Kind::Song, "Señorita 49", 49_000)
        );
        assert_eq!(
            (r.uri, r.by, r.album),
            ("spotify:track:49", "Band", "Album")
        );
        assert_eq!(r.cover, "https://i.scdn.co/image/49");
        assert_eq!(p.row(50), None);
        // an empty list, its end
        assert!(p.take(b"T\t0\t0\n"));
        assert!(p.is_empty() && p.next().is_none() && p.row(0).is_none());
    }

    /// R1033: a radio page's marks (where a genre begins near it) kept
    /// beside its rows, never as one.
    #[test]
    fn a_dial_page_keeps_where_its_genres_begin() {
        let mut p = Page::new();
        let body = "T\t120\t35\t85\t60\n\
            Z\thttp://s.example/35\tA\tPop, Japan\t128K MP3\t1\tradio:a\n\
            G\t0\tPop\nG\t60\tLo-fi\nG\tx\tBad\nG\t70\t\n";
        assert!(p.take(body.as_bytes()));
        assert_eq!(p.len(), 1);
        assert_eq!(p.mark(0), Some((0, &b"Pop"[..])));
        assert_eq!(p.mark(1), Some((60, &b"Lo-fi"[..])));
        assert_eq!(p.mark(2), None, "a mark that doesn't read is left out");
        assert!(p.take(b"T\t0\t0\n") && p.mark(0).is_none());
    }

    #[test]
    fn what_is_not_a_page_leaves_none_and_a_long_one_keeps_its_whole_rows() {
        let mut p = Page::new();
        p.take(page(3, "a").as_bytes());
        for bad in [
            &b""[..],
            b"T\t1",
            b"X\t1\t0\n",
            b"T\tmany\t0\n",
            b"T\t1\t0\n\xFF\n",
        ] {
            assert!(!p.take(bad), "{bad:?}");
            assert!(p.is_empty());
        }
        // rows that don't read are left out: a kind not ours, an address
        // that is none, a field too many
        let odd = "T\t4\t0\nZ\tspotify:x:1\ta\tb\tc\t1\t\nS\thttp://x\ta\tb\tc\t1\t\n\
                   S\tspotify:track:1\ta\tb\tc\t1\t\textra\nA\tspotify:album:2\tOne\tBand\t\t12\t\n";
        assert!(p.take(odd.as_bytes()));
        assert_eq!((p.len(), p.row(0).unwrap().kind), (1, Kind::Album));
        // longer than the room, and cut inside a letter there
        let long = page(50, &"é".repeat(200));
        assert!(long.len() > BYTES && p.take(long.as_bytes()));
        assert!(p.len() > 20 && p.len() < 50);
        assert_eq!(p.next(), Some(50 + p.len() as u32), "the rest asked for");
        // more rows than a page has
        assert!(p.take(page(70, "a").as_bytes()));
        assert_eq!(p.len(), ROWS);
    }
}
