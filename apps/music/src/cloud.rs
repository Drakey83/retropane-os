//! Spotify's library from the PC (K12, docs/design/spotify.md): what the
//! Music app asks LegacySync for, in what order, and what it shows of it.
//!
//! Rule 0. A streaming app keeps a copy of every list it has shown and a
//! picture for each row. Ours holds one page of fifty rows as they came
//! ([`crate::pclib`]), asks the next when it is wanted, and is a machine of
//! plain questions: one at a time over the one connection, each looked for
//! every [`POLL_MS`], none left waiting for ever.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::pclib::{Kind, Page, ROWS, Row};

/// How often an answer on its way is looked for (ms), and how long it may
/// take before the page says it didn't come (a first connection by
/// cellular: the lookup, TLS and Spotify's own answer are about 6 s).
pub const POLL_MS: u32 = 100;
pub const WAIT_MS: u32 = 30_000;

/// A question of LegacySync's connection (`CARDHUB`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hub {
    /// The connection opened.
    Open,
    /// The page asked for; its answer looked for.
    Page,
    Taken,
    /// The sound from it, in place of what plays (`CARDRADIO`).
    Sound,
    /// What was tapped, played.
    Play,
    /// The playing song's cover asked for; its next piece.
    Cover,
    CoverTaken,
}

/// The lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum List {
    Songs,
    Albums,
    Playlists,
    Recent,
    /// An album's or a playlist's songs ([`Cloud::of`]).
    Album,
    Playlist,
    /// What a search found ([`Cloud::find`]).
    Found,
}

/// Lists' rows for them, in order: the list, its name.
pub const LISTS: [(List, &[u8]); 4] = [
    (List::Songs, b"Liked Songs"),
    (List::Albums, b"Albums"),
    (List::Playlists, b"Playlists"),
    (List::Recent, b"Recently Played"),
];

/// How a page stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Load {
    /// None asked for.
    Idle,
    /// To ask, once the connection is open.
    Due,
    /// Asked: its answer on the way.
    Asked,
    /// Here.
    Ready,
    /// It didn't come ([`Cloud::why`]).
    Failed,
}

/// The longest question: a song and its album or playlist.
pub const WORDS: usize = 240;

/// See the module.
pub struct Cloud {
    /// LegacySync's address with its key (none: never set up, and nothing of
    /// Spotify shows), read from the store once; kept there when the dock
    /// gave another; the dock asked this opening.
    pub link: Text<200>,
    read: bool,
    keep: bool,
    asked: bool,
    /// The list shown, the one behind an album or a playlist and where it
    /// stood, what was opened, what is searched for.
    pub list: List,
    back: Option<(List, u32)>,
    pub of: Text<80>,
    pub name: Text<64>,
    pub find: Text<24>,
    from: u32,
    pub page: Page,
    pub load: Load,
    pub why: Text<64>,
    open: bool,
    again: bool,
    /// When the page was asked for, and last looked for.
    since: u32,
    looked: u32,
    look: bool,
    /// What was tapped, to play: its address and what it is one of; the
    /// sound already asked for.
    play: Option<(Text<80>, Text<80>)>,
    sound: bool,
}

impl Cloud {
    /// Nothing known, made in place (a page is 14 KB: never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Cloud {
            link: Text::EMPTY,
            read: false,
            keep: false,
            asked: false,
            list: List::Songs,
            back: None,
            of: Text::EMPTY,
            name: Text::EMPTY,
            find: Text::EMPTY,
            from: 0,
            page: @with Page::make,
            load: Load::Idle,
            why: Text::EMPTY,
            open: false,
            again: false,
            since: 0,
            looked: 0,
            look: false,
            play: None,
            sound: false,
        })
    }

    /// Nothing known.
    #[cfg(test)]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            link: Text::EMPTY,
            read: false,
            keep: false,
            asked: false,
            list: List::Songs,
            back: None,
            of: Text::EMPTY,
            name: Text::EMPTY,
            find: Text::EMPTY,
            from: 0,
            page: Page::new(),
            load: Load::Idle,
            why: Text::EMPTY,
            open: false,
            again: false,
            since: 0,
            looked: 0,
            look: false,
            play: None,
            sound: false,
        }
    }

    /// Whether the PC was ever set up for it.
    #[must_use]
    pub fn there(&self) -> bool {
        !self.link.is_empty()
    }

    /// The address read from the store once, and kept there when it changed.
    pub fn store(&mut self, cx: &Ctx) {
        if !self.read {
            self.read = true;
            let mut b = [0u8; 200];
            if rp_app::menu::load(cx, b"Music link", &mut b) {
                let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
                self.link = Text::of(&b[..n]);
            }
        }
        if core::mem::take(&mut self.keep) {
            let _ = rp_app::menu::save(cx, b"Music link", self.link.get());
        }
    }

    /// Whether the dock is still to be asked for the address, once an
    /// opening (it is the PC's to change).
    pub fn ask_dock(&mut self) -> bool {
        !core::mem::replace(&mut self.asked, true)
    }

    /// The app opened again: the dock may know another address.
    pub fn opened(&mut self) {
        self.asked = false;
    }

    /// The dock's answer: an address of LegacySync's, kept if it is new.
    pub fn dock(&mut self, ok: bool, body: &[u8]) {
        let ours = body.starts_with(b"http")
            && body.len() <= 200
            && body.iter().all(u8::is_ascii_graphic)
            && body.windows(8).any(|w| w == b"/link?k=");
        if ok && ours && self.link.get() != body {
            self.link = Text::of(body);
            (self.keep, self.open) = (true, false);
        }
    }

    /// `list` shown from its start.
    pub fn show(&mut self, list: List) {
        self.back = None;
        (self.list, self.from) = (list, 0);
        self.load();
    }

    /// `words` searched for.
    pub fn search(&mut self, words: &[u8]) {
        self.find = Text::of(words);
        self.show(List::Found);
    }

    fn load(&mut self) {
        (self.load, self.again, self.why) = (Load::Due, false, Text::EMPTY);
    }

    /// The same page asked for once more (a failed one tapped).
    pub fn retry(&mut self) {
        if self.load == Load::Failed {
            self.load();
        }
    }

    /// The page after this one, or before it; whether there is one.
    pub fn turn(&mut self, on: bool) -> bool {
        let to = if on { self.page.next() } else { self.before() };
        if let Some(to) = to {
            self.from = to;
            self.load();
        }
        to.is_some()
    }

    /// Where the page before this one begins.
    #[must_use]
    pub const fn before(&self) -> Option<u32> {
        if self.from == 0 {
            None
        } else {
            Some(self.from.saturating_sub(ROWS as u32))
        }
    }

    /// Back from an album or a playlist to its list; `false`: none is
    /// behind this one.
    pub fn back(&mut self) -> bool {
        let Some((list, from)) = self.back.take() else {
            self.load = Load::Idle;
            return false;
        };
        (self.list, self.from) = (list, from);
        self.load();
        true
    }

    /// Row `i` tapped: a song or a whole playlist played (`true`), an album
    /// or a playlist opened.
    pub fn tap(&mut self, i: usize) -> bool {
        let Some(r) = self.page.row(i).filter(|_| self.load == Load::Ready) else {
            return false;
        };
        let list = match r.kind {
            Kind::Song => {
                let of = match self.list {
                    List::Album | List::Playlist => self.of,
                    _ => Text::EMPTY,
                };
                self.play = Some((Text::of(r.uri.as_bytes()), of));
                return true;
            }
            Kind::Whole => {
                self.play = Some((Text::of(r.uri.as_bytes()), Text::EMPTY));
                return true;
            }
            Kind::Album => List::Album,
            Kind::Playlist => List::Playlist,
        };
        let (of, name) = (Text::of(r.uri.as_bytes()), Text::of(r.name.as_bytes()));
        self.back = Some((self.list, self.from));
        (self.list, self.of, self.name, self.from) = (list, of, name, 0);
        self.load();
        false
    }

    /// All of the list played: an album or a playlist whole, the others from
    /// the page's first song.
    pub fn play_all(&mut self) -> bool {
        if matches!(self.list, List::Album | List::Playlist) {
            self.play = Some((self.of, Text::EMPTY));
            return true;
        }
        let first = (0..self.page.len()).find(|&i| {
            let r = self.page.row(i);
            r.is_some_and(|r| r.kind == Kind::Song)
        });
        first.is_some_and(|i| self.tap(i))
    }

    /// Whether the song or playlist at `uri` was tapped and isn't told to
    /// the PC yet.
    #[must_use]
    pub fn starting(&self, uri: &[u8]) -> bool {
        self.play.as_ref().is_some_and(|(u, _)| u.get() == uri)
    }

    /// Whether something is on its way (the app steps on, to look for it).
    #[must_use]
    pub const fn waiting(&self) -> bool {
        matches!(self.load, Load::Due | Load::Asked) || self.play.is_some()
    }

    /// Whether the connection's one answer is this page's just now.
    #[must_use]
    pub fn asking(&self) -> bool {
        self.load == Load::Asked
    }

    /// A step at `ms`: an answer on its way looked for again, or given up.
    pub fn step(&mut self, ms: u32) {
        if self.load == Load::Asked {
            if ms.wrapping_sub(self.since) >= WAIT_MS {
                self.fail(b"Your PC didn't answer");
            } else if ms.wrapping_sub(self.looked) >= POLL_MS {
                (self.looked, self.look) = (ms, true);
            }
        }
    }

    fn fail(&mut self, why: &[u8]) {
        (self.load, self.why) = (Load::Failed, Text::of(why));
    }

    /// The next question; `playing`: the player has LegacySync's sound.
    #[must_use]
    pub fn next(&self, playing: bool) -> Option<Hub> {
        if self.play.is_some() {
            return Some(if playing || self.sound {
                Hub::Play
            } else {
                Hub::Sound
            });
        }
        match self.load {
            Load::Due if !self.there() => None,
            Load::Due if self.open => Some(Hub::Page),
            Load::Due => Some(Hub::Open),
            Load::Asked if self.look => Some(Hub::Taken),
            _ => None,
        }
    }

    /// `q`'s words into `out`: how many (0: they can't be said).
    pub fn words(&self, q: Hub, out: &mut [u8; WORDS]) -> usize {
        match q {
            Hub::Open => join(out, &[b"open ", self.link.get()]),
            Hub::Sound => join(out, &[self.link.get()]),
            Hub::Taken => join(out, &[b"take 0"]),
            Hub::Play => {
                let Some((uri, of)) = &self.play else {
                    return 0;
                };
                let gap: &[u8] = if of.is_empty() { b"" } else { b" " };
                join(out, &[b"ask play ", uri.get(), gap, of.get()])
            }
            Hub::Page => {
                let mut q = [0u8; 80];
                let word: &[u8] = match self.list {
                    List::Songs => b"songs",
                    List::Albums => b"albums",
                    List::Playlists => b"playlists",
                    List::Recent => b"recent",
                    List::Album => b"album&id=",
                    List::Playlist => b"playlist&id=",
                    List::Found => b"search&q=",
                };
                let n = match self.list {
                    // (its address's last part is its id)
                    List::Album | List::Playlist => {
                        let id = self.of.get().rsplit(|&c| c == b':').next().unwrap_or(b"");
                        join(&mut q, &[id])
                    }
                    List::Found => percent(self.find.get(), &mut q),
                    _ => 0,
                };
                let mut d = [0u8; 20];
                join(
                    out,
                    &[
                        b"ask page l=",
                        word,
                        &q[..n],
                        b"&from=",
                        digits(u64::from(self.from), &mut d),
                    ],
                )
            }
            Hub::Cover | Hub::CoverTaken => 0,
        }
    }

    /// `q`'s answer at `ms`.
    pub fn answer(&mut self, q: Hub, ok: bool, body: &[u8], ms: u32) {
        let yes = ok && body.first() == Some(&b'1');
        match q {
            Hub::Open if yes => self.open = true,
            Hub::Open => self.fail(b"Wi-Fi isn't connected, or a station is playing"),
            Hub::Page if yes => {
                (self.since, self.looked, self.look) = (ms, ms, false);
                self.load = Load::Asked;
            }
            // the connection was let go since: opened once more
            Hub::Page if !self.again => (self.open, self.again) = (false, true),
            Hub::Page => self.fail(b"Your PC can't be reached"),
            Hub::Taken => {
                self.look = false;
                match body.split_first() {
                    Some((b'-', _)) if ok => {}
                    Some((b'+', b)) if ok && self.page.take(b.get(4..).unwrap_or(&[])) => {
                        self.load = Load::Ready;
                    }
                    Some((b'!', why)) if ok && !why.is_empty() => self.fail(why),
                    _ => self.fail(b"That list couldn't be read"),
                }
            }
            // (refused, the station's card says why)
            Hub::Sound if ok => self.sound = true,
            Hub::Sound | Hub::Play => (self.play, self.sound) = (None, false),
            Hub::Cover | Hub::CoverTaken => {}
        }
    }

    /// What the page is called.
    #[must_use]
    pub fn title(&self) -> &[u8] {
        match self.list {
            List::Album | List::Playlist => self.name.get(),
            List::Found => b"Spotify search",
            l => LISTS.iter().find(|x| x.0 == l).map_or(b"", |x| x.1),
        }
    }

    /// The page's live line into `out`: "1 to 50 of 320", or how it stands.
    pub fn line(&self, out: &mut [u8; 48]) -> usize {
        let (mut a, mut b, mut c) = ([0u8; 20], [0u8; 20], [0u8; 20]);
        let (n, all) = (self.page.len() as u32, self.page.total);
        match self.load {
            Load::Ready if n == 0 => join(out, &[b"Nothing here"]),
            Load::Ready if n < all => join(
                out,
                &[
                    digits(u64::from(self.page.from + 1), &mut a),
                    b" to ",
                    digits(u64::from(self.page.from + n), &mut b),
                    b" of ",
                    digits(u64::from(all), &mut c),
                ],
            ),
            Load::Ready => join(out, &[digits(u64::from(n), &mut a), b" on Spotify"]),
            Load::Failed => join(out, &[b"Not read"]),
            _ => join(out, &[b"Reading Spotify"]),
        }
    }
}

/// `words` as a query's value: anything but a letter or a digit as `%XX`.
fn percent(words: &[u8], out: &mut [u8; 80]) -> usize {
    let mut n = 0;
    for &c in words {
        if c.is_ascii_alphanumeric() {
            out[n] = c;
            n += 1;
        } else {
            let hex = b"0123456789ABCDEF";
            out[n..n + 3].copy_from_slice(&[
                b'%',
                hex[usize::from(c >> 4)],
                hex[usize::from(c & 15)],
            ]);
            n += 3;
        }
    }
    n
}

/// A row's note (who it is by) and its value (a song's time, the others'
/// count of songs), the value in `out`.
#[must_use]
pub fn row_value(r: &Row<'_>, out: &mut [u8; 12]) -> usize {
    match r.kind {
        Kind::Song => clock_of((r.size / 1000).min(59_999), out),
        _ if r.size == 0 => 0,
        _ => {
            let mut d = [0u8; 20];
            join(out, &[digits(u64::from(r.size.min(99_999)), &mut d)])
        }
    }
}

// (the longest search, all of it escaped, fits its room)
const _: () = assert!(3 * 24 <= 80);

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::string::String;

    const LINK: &[u8] = b"https://pc.example.ts.net/link?k=0123";

    fn words(c: &Cloud, q: Hub) -> String {
        let mut b = [0u8; WORDS];
        let n = c.words(q, &mut b);
        String::from_utf8(b[..n].to_vec()).unwrap()
    }

    fn set_up() -> Cloud {
        let mut c = Cloud::new();
        c.dock(true, LINK);
        c
    }

    fn page(text: &str) -> std::vec::Vec<u8> {
        let mut v = std::vec![b'+'];
        v.extend((text.len() as u32).to_le_bytes());
        v.extend(text.as_bytes());
        v
    }

    const ALBUMS: &str = "T\t60\t0\nA\tspotify:album:aB1\tNight Drive\tThe Band\t\t12\t\n\
                          A\tspotify:album:c2\tTwo\tX\t\t1\t\n";

    #[test]
    fn a_list_is_read_an_album_opened_and_a_song_of_it_played() {
        let mut c = Cloud::new();
        c.show(List::Albums);
        assert_eq!(c.next(false), None, "no PC was ever set up");
        for bad in [
            &b"nonsense"[..],
            b"http://radio/live",
            b"http://a/link?k= b",
        ] {
            c.dock(true, bad);
            assert!(!c.there());
        }
        c.dock(false, LINK);
        assert!(!c.there());
        c.dock(true, LINK);
        assert_eq!(c.next(false), Some(Hub::Open));
        assert!(words(&c, Hub::Open).starts_with("open https://pc."));
        c.answer(Hub::Open, true, b"1", 0);
        assert_eq!(c.next(false), Some(Hub::Page));
        assert_eq!(words(&c, Hub::Page), "ask page l=albums&from=0");
        c.answer(Hub::Page, true, b"1", 1000);
        // looked for every POLL_MS, no oftener
        assert_eq!(c.next(false), None);
        c.step(1000 + POLL_MS - 1);
        assert_eq!(c.next(false), None);
        c.step(1000 + POLL_MS);
        assert_eq!(c.next(false), Some(Hub::Taken));
        c.answer(Hub::Taken, true, b"-", 1100);
        assert_eq!(c.next(false), None);
        c.answer(Hub::Taken, true, &page(ALBUMS), 1200);
        assert_eq!((c.load, c.page.len()), (Load::Ready, 2));
        let mut b = [0u8; 48];
        let n = c.line(&mut b);
        assert_eq!(&b[..n], b"1 to 2 of 60");
        // the next page and back, then an album
        assert!(c.turn(true) && words(&c, Hub::Page).ends_with("from=2"));
        c.load = Load::Ready;
        assert!(c.turn(false) && words(&c, Hub::Page).ends_with("from=0"));
        c.load = Load::Ready;
        assert!(!c.turn(false), "the first page has none before it");
        assert!(!c.tap(0) && !c.tap(9));
        assert_eq!((c.list, c.title()), (List::Album, &b"Night Drive"[..]));
        assert_eq!(words(&c, Hub::Page), "ask page l=album&id=aB1&from=0");
        assert!(!c.tap(0), "not read yet: nothing to tap");
        c.answer(Hub::Page, true, b"1", 0);
        let songs = "T\t1\t0\nS\tspotify:track:s9\tOne\tBand\tNight Drive\t61000\t\n";
        c.answer(Hub::Taken, true, &page(songs), 0);
        assert!(c.tap(0));
        // the sound first, unless it already comes from the PC
        assert_eq!(c.next(true), Some(Hub::Play));
        assert_eq!(c.next(false), Some(Hub::Sound));
        assert_eq!(words(&c, Hub::Sound).as_bytes(), LINK);
        c.answer(Hub::Sound, true, b"P 255", 0);
        assert_eq!(c.next(false), Some(Hub::Play));
        assert_eq!(
            words(&c, Hub::Play),
            "ask play spotify:track:s9 spotify:album:aB1"
        );
        c.answer(Hub::Play, true, b"1", 0);
        assert!(!c.waiting() && c.next(false).is_none());
        // the album whole, then back to where the list stood, then out
        assert!(c.play_all());
        assert_eq!(words(&c, Hub::Play), "ask play spotify:album:aB1");
        assert!(c.back() && c.list == List::Albums && c.load == Load::Due);
        assert!(!c.back() && c.load == Load::Idle);
        let mut v = [0u8; 12];
        let r = Row::read("S\tspotify:track:a\tn\tb\tal\t61000\t").unwrap();
        let k = row_value(&r, &mut v);
        assert_eq!(&v[..k], b"1:01");
    }

    #[test]
    fn what_goes_wrong_is_said_and_tried_once_more() {
        let mut c = set_up();
        c.search("A&B é".as_bytes());
        c.answer(Hub::Open, true, b"1", 0);
        assert_eq!(
            words(&c, Hub::Page),
            "ask page l=search&q=A%26B%20%C3%A9&from=0"
        );
        // the connection was let go while Music sat idle: opened once more
        c.answer(Hub::Page, true, b"0", 0);
        assert_eq!(c.next(false), Some(Hub::Open));
        c.answer(Hub::Open, true, b"1", 0);
        c.answer(Hub::Page, true, b"0", 0);
        assert_eq!(c.load, Load::Failed);
        c.retry();
        assert_eq!(c.load, Load::Due);
        c.answer(Hub::Page, true, b"1", 5);
        c.answer(Hub::Taken, true, b"!not signed in", 5);
        assert_eq!((c.load, c.why.get()), (Load::Failed, &b"not signed in"[..]));
        // an answer that never comes, and one that isn't a page
        c.retry();
        c.answer(Hub::Page, true, b"1", u32::MAX - 10);
        c.step(WAIT_MS - 20);
        assert_eq!(c.load, Load::Asked, "the clock's wrap is no wait");
        c.step(WAIT_MS);
        assert_eq!(c.why.get(), b"Your PC didn't answer");
        c.retry();
        c.answer(Hub::Page, true, b"1", 0);
        c.answer(Hub::Taken, true, b"+\x01\x00\x00\x00x", 0);
        assert_eq!(c.load, Load::Failed);
        // no Wi-Fi, and no connection to play from
        c.retry();
        c.open = false;
        c.answer(Hub::Open, true, b"0", 0);
        assert_eq!(c.load, Load::Failed);
        c.play = Some((Text::of(b"spotify:track:1"), Text::EMPTY));
        c.answer(Hub::Sound, false, b"", 0);
        assert!(!c.waiting());
    }

    #[test]
    fn the_docks_address_is_asked_for_once_an_opening() {
        let mut c = set_up();
        assert!(c.ask_dock() && !c.ask_dock());
        c.opened();
        assert!(c.ask_dock());
        // the same address is no news
        c.keep = false;
        c.dock(true, LINK);
        assert!(!c.keep);
    }
}
