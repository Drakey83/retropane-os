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
    /// A song put in what plays next.
    Tell,
    /// The playing song's cover asked for; its next piece.
    Cover,
    CoverTaken,
    /// A row's cover asked for; its next piece.
    Row,
    RowTaken,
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
    /// An artist's albums ([`Cloud::name`]).
    Artist,
    /// What a search found ([`Cloud::find`]).
    Found,
    /// What plays after the song playing.
    Queue,
    /// The owner's own playlists, one to be chosen for [`Cloud::put`].
    Mine,
    /// Internet radio's dial (R1014, the owner's pick F3): the stations
    /// most listened to, by genre, by country, and what a search found.
    Popular,
    Genres,
    Places,
    Stations,
}

impl List {
    /// Whether it is the radio's (its rows stations, its words `r=`).
    #[must_use]
    pub const fn radio(self) -> bool {
        matches!(
            self,
            Self::Popular | Self::Genres | Self::Places | Self::Stations
        )
    }
}

/// What a search looks for: its key's word, and LegacySync's.
pub const FINDS: [(&[u8], &[u8]); 4] = [
    (b"Songs", b"track"),
    (b"Albums", b"album"),
    (b"Playlists", b"playlist"),
    (b"Artists", b"artist"),
];

/// How long after the last letter a search is asked for (ms): nobody
/// presses a key to be shown what they typed, and no letter but the last is
/// paid for.
pub const TYPED_MS: u32 = 700;

/// Rows a page of a search steps by (Spotify's own most).
const FOUND: u32 = 10;

/// A list left for one of its rows: to come back to.
#[derive(Clone, Copy)]
struct Behind {
    list: List,
    from: u32,
    of: Text<80>,
    name: Text<64>,
}

impl Behind {
    const NONE: Self = Self {
        list: List::Songs,
        from: 0,
        of: Text::EMPTY,
        name: Text::EMPTY,
    };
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

/// R1051: how often a station is stopped for LegacySync's open in a row
/// before the open is given up.
const STATION_STOPS: u8 = 3;

/// Said when a song couldn't be put in what plays next.
const NOT_ADDED: &[u8] = b"Not added: your PC can't be reached";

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
    /// The list shown, those behind it and where they stood (a search, an
    /// artist of it, an album of theirs), what was opened, what is searched
    /// for and of which kind ([`FINDS`]).
    pub list: List,
    back: [Behind; 4],
    back_n: usize,
    pub of: Text<80>,
    pub name: Text<64>,
    pub find: Text<40>,
    pub kind: u8,
    /// The search's field has the keys; when its last letter came, until it
    /// is asked for.
    pub typing: bool,
    typed: Option<u32>,
    /// R874, R915 (the owner: Spotify's search "spotty", failing docked
    /// and on Wi-Fi alike, and no run's log said why): each list asked,
    /// read, or failed and why, for the card log (taken by the program's
    /// [`rp_app::Program::log`]).
    pub said: Text<96>,
    /// Counts the pages read: the rows' pictures are one page's.
    pub epoch: u8,
    /// The radio's dial asked to start at this genre or place (R1014).
    pub jump: Text<40>,
    /// The connection wanted open with nothing to ask of it yet (R1013: a
    /// station's sleeve is asked for over it).
    wake: bool,
    /// R1051: opens refused while a station held the one connection, the
    /// station stopped for each (at most [`STATION_STOPS`]).
    stops: u8,
    from: u32,
    pub page: Page,
    pub load: Load,
    pub why: Text<64>,
    open: bool,
    /// R1046 (the owner, 2026-12-24: "I told you to NOT make radio working
    /// dependent on Legacysync"): the open connection is the X51v's own
    /// station directory (every radio page is), not LegacySync's.
    own: bool,
    again: bool,
    /// When the page was asked for, and last looked for.
    since: u32,
    looked: u32,
    look: bool,
    /// What was tapped, to play: its address and what it is one of; the
    /// sound already asked for.
    play: Option<(Text<80>, Text<80>)>,
    sound: bool,
    /// The song whose menu is open (its address: the page under the menu
    /// may be read again), one to go in what plays next, and one to be kept
    /// in the playlist or the liked songs [`Cloud::of`] (`adding`: not asked
    /// for yet).
    held: Text<80>,
    tell: Option<Text<80>>,
    put: Option<Text<80>>,
    adding: bool,
    /// Said in the page's line until another is read.
    note: Text<48>,
    /// The song [`List::Queue`] was read for, and which list the page holds.
    after: Text<80>,
    holds: List,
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
            back: @each Behind::NONE,
            back_n: 0,
            of: Text::EMPTY,
            name: Text::EMPTY,
            find: Text::EMPTY,
            kind: 0,
            typing: false,
            typed: None,
            said: Text::EMPTY,
            epoch: 0,
            jump: Text::EMPTY,
            wake: false,
            stops: 0,
            from: 0,
            page: @with Page::make,
            load: Load::Idle,
            why: Text::EMPTY,
            open: false,
            own: false,
            again: false,
            since: 0,
            looked: 0,
            look: false,
            play: None,
            sound: false,
            held: Text::EMPTY,
            tell: None,
            put: None,
            adding: false,
            note: Text::EMPTY,
            after: Text::EMPTY,
            holds: List::Songs,
        })
    }

    /// Nothing known.
    #[cfg(test)]
    #[allow(clippy::new_without_default)]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            link: Text::EMPTY,
            read: false,
            keep: false,
            asked: false,
            list: List::Songs,
            back: [Behind::NONE; 4],
            back_n: 0,
            of: Text::EMPTY,
            name: Text::EMPTY,
            find: Text::EMPTY,
            kind: 0,
            typing: false,
            typed: None,
            said: Text::EMPTY,
            epoch: 0,
            jump: Text::EMPTY,
            wake: false,
            stops: 0,
            from: 0,
            page: Page::new(),
            load: Load::Idle,
            why: Text::EMPTY,
            open: false,
            own: false,
            again: false,
            since: 0,
            looked: 0,
            look: false,
            play: None,
            sound: false,
            held: Text::EMPTY,
            tell: None,
            put: None,
            adding: false,
            note: Text::EMPTY,
            after: Text::EMPTY,
            holds: List::Songs,
        }
    }

    /// Whether the PC was ever set up for it.
    #[must_use]
    pub fn there(&self) -> bool {
        !self.link.is_empty()
    }

    /// R1046: whether the next open is the X51v's own directory's: a radio
    /// page due, nothing of LegacySync's (a song to play or to queue, a
    /// station's sleeve) waiting on it.
    fn want_own(&self) -> bool {
        self.load == Load::Due
            && self.list.radio()
            && self.play.is_none()
            && self.tell.is_none()
            && !self.wake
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

    /// The radio's `list` from row `from` (R1014): the dial turned past its
    /// page, or its key pressed; `jump` a genre or place to start at
    /// instead (the PC puts the needle on its first station).
    pub fn dial(&mut self, list: List, from: u32, jump: &[u8]) {
        (self.typing, self.typed) = (false, None);
        (self.put, self.adding) = (None, false);
        (self.list, self.from, self.jump) = (list, from, Text::of(jump));
        self.load();
    }

    /// R1093: whether the page up is the answer to [`Self::dial`] from row
    /// `from`, no genre or place jumped to.
    #[must_use]
    pub fn is_from(&self, from: u32) -> bool {
        self.jump.is_empty() && self.from == from
    }

    /// The connection opened afresh (a station had it), [`Cloud::linked`]
    /// once it is.
    pub fn connect(&mut self) {
        (self.wake, self.open) = (true, false);
    }

    /// Whether the connection is open and nothing waits to open it.
    #[must_use]
    pub const fn linked(&self) -> bool {
        self.open && !self.wake && !self.own
    }

    /// `list` shown from its start.
    pub fn show(&mut self, list: List) {
        (self.back_n, self.typing, self.typed) = (0, false, None);
        (self.put, self.adding) = (None, false);
        (self.list, self.from) = (list, 0);
        self.load();
    }

    /// What plays after `song` wanted on the screen: read once a song, and
    /// again after one was put in it.
    pub fn queue(&mut self, song: &[u8]) {
        if self.list != List::Queue || self.after.get() != song {
            self.after = Text::of(song);
            self.show(List::Queue);
        }
    }

    /// Whether the page has the list's rows to show: what plays next stays
    /// in view while it is read again.
    #[must_use]
    pub fn shown(&self) -> bool {
        self.load == Load::Ready
            || (self.list == List::Queue
                && self.holds == List::Queue
                && matches!(self.load, Load::Due | Load::Asked))
    }

    /// Row `i`'s menu to open: whether it is a song's.
    pub fn hold(&mut self, i: usize) -> bool {
        let row = self.page.row(i).filter(|_| self.shown());
        let Some(r) = row.filter(|r| r.kind == Kind::Song) else {
            return false;
        };
        self.held = Text::of(r.uri.as_bytes());
        true
    }

    /// Whether a play asked here waits to be told to the PC (R896: the
    /// owner's own act goes before the card's reads).
    #[must_use]
    pub const fn play_waits(&self) -> bool {
        self.play.is_some()
    }

    /// A dial's station (`radio:<id>`) played by LegacySync down its link
    /// (R1022).
    pub fn play_station(&mut self, uri: &[u8]) {
        self.play = Some((Text::of(uri), Text::EMPTY));
    }

    /// The held song played, from its place in the list.
    pub fn play_held(&mut self) {
        self.play = Some((self.held, self.within()));
    }

    /// The held song put in what plays next.
    pub fn queue_held(&mut self) {
        (self.tell, self.again) = (Some(self.held), false);
    }

    /// The held song kept: in the liked songs, or in a playlist to choose.
    pub fn keep_held(&mut self, liked: bool) {
        let song = self.held;
        self.leave();
        (self.put, self.from) = (Some(song), 0);
        (self.list, self.adding) = if liked {
            self.of = Text::of(b"liked");
            (List::Songs, true)
        } else {
            (List::Mine, false)
        };
        self.load();
    }

    /// The album or playlist shown, which its songs play on through.
    fn within(&self) -> Text<80> {
        match self.list {
            List::Album | List::Playlist => self.of,
            _ => Text::EMPTY,
        }
    }

    /// The list shown left for another, to come back to.
    fn leave(&mut self) {
        (self.typing, self.typed) = (false, None);
        let n = self.back_n.min(self.back.len() - 1);
        self.back[n] = Behind {
            list: self.list,
            from: self.from,
            of: self.of,
            name: self.name,
        };
        self.back_n = n + 1;
    }

    /// The search opened on `words`; on none, its field ready for them.
    pub fn search(&mut self, words: &[u8]) {
        self.find = Text::of(words);
        self.show(List::Found);
        self.typing = words.is_empty();
    }

    /// The same words looked for as another kind ([`FINDS`]).
    pub fn look_for(&mut self, kind: u8) {
        if usize::from(kind) < FINDS.len() && kind != self.kind {
            (self.kind, self.from) = (kind, 0);
            self.load();
        }
    }

    /// A letter typed in the search (`None`: the last one taken back) at
    /// `ms`. Spotify's words are UTF-8; the keys' are Latin-1.
    pub fn letter(&mut self, c: Option<u8>, ms: u32) {
        let (mut b, old) = ([0u8; 42], self.find);
        let mut n = old.get().len();
        b[..n].copy_from_slice(old.get());
        match c {
            Some(c) if n + 2 <= 40 => n += char::from(c).encode_utf8(&mut b[n..]).len(),
            Some(_) => return,
            None => {
                while n > 0 {
                    n -= 1;
                    if b[n] & 0xC0 != 0x80 {
                        break;
                    }
                }
            }
        }
        self.find = Text::of(&b[..n]);
        (self.typed, self.from) = (Some(ms), 0);
    }

    /// The search asked for now: typing is done.
    pub fn typed(&mut self) {
        self.typing = false;
        if self.typed.take().is_some() {
            self.load();
        }
    }

    fn load(&mut self) {
        // (no words, nothing to ask)
        if self.list == List::Found && self.find.get().iter().all(|&c| c == b' ') {
            (self.load, self.why) = (Load::Idle, Text::EMPTY);
            return;
        }
        (self.load, self.again, self.why) = (Load::Due, false, Text::EMPTY);
        self.note = Text::EMPTY;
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
            let step = match self.list {
                List::Found | List::Artist => FOUND,
                _ => ROWS as u32,
            };
            Some(self.from.saturating_sub(step))
        }
    }

    /// Back from an album or a playlist to its list; `false`: none is
    /// behind this one.
    pub fn back(&mut self) -> bool {
        (self.typing, self.typed) = (false, None);
        (self.put, self.adding) = (None, false);
        let Some(n) = self.back_n.checked_sub(1) else {
            // (what plays next stays: Now Playing shows its first two)
            if self.list != List::Queue {
                self.load = Load::Idle;
            }
            return false;
        };
        let b = self.back[n];
        self.back_n = n;
        (self.list, self.from, self.of, self.name) = (b.list, b.from, b.of, b.name);
        self.load();
        true
    }

    /// Row `i` tapped: a song or a whole playlist played (`true`), an album
    /// or a playlist opened.
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn tap(&mut self, i: usize) -> bool {
        let Some(r) = self.page.row(i).filter(|_| self.shown()) else {
            return false;
        };
        let list = match r.kind {
            Kind::Song => {
                self.play = Some((Text::of(r.uri.as_bytes()), self.within()));
                return true;
            }
            Kind::Whole => {
                self.play = Some((Text::of(r.uri.as_bytes()), Text::EMPTY));
                return true;
            }
            Kind::Album => List::Album,
            Kind::Playlist => List::Playlist,
            Kind::Artist => List::Artist,
            // (the radio's: its own page plays and jumps, `crate::tuner`)
            Kind::Station | Kind::Jump => return false,
        };
        // (cut where a letter begins: an artist's is asked for by name)
        let cut = r.name.floor_char_boundary(64);
        let (of, name) = (
            Text::of(r.uri.as_bytes()),
            Text::of(&r.name.as_bytes()[..cut]),
        );
        if self.put.is_some() && self.list == List::Mine {
            // the playlist chosen: Back is to where the song was
            self.adding = true;
        } else {
            self.leave();
        }
        (self.list, self.of, self.name, self.from) = (list, of, name, 0);
        self.load();
        false
    }

    /// All of the list played: an album or a playlist whole, the others from
    /// the page's first song.
    pub fn play_all(&mut self) -> bool {
        if matches!(self.list, List::Album | List::Playlist | List::Artist) {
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
        matches!(self.load, Load::Due | Load::Asked)
            || self.play.is_some()
            || self.tell.is_some()
            || self.typed.is_some()
    }

    /// Whether the connection's one answer is this page's just now.
    #[must_use]
    pub fn asking(&self) -> bool {
        self.load == Load::Asked
    }

    /// A step at `ms`: an answer on its way looked for again, or given up.
    pub fn step(&mut self, ms: u32) {
        if self.typed.is_some_and(|t| ms.wrapping_sub(t) >= TYPED_MS) {
            self.typed = None;
            self.load();
        }
        if self.load == Load::Asked {
            if ms.wrapping_sub(self.since) >= WAIT_MS {
                let why: &[u8] = if self.own {
                    b"No answer: check Wi-Fi or the dock"
                } else {
                    b"Your PC didn't answer"
                };
                self.fail(why);
            } else if ms.wrapping_sub(self.looked) >= POLL_MS {
                (self.looked, self.look) = (ms, true);
            }
        }
    }

    fn fail(&mut self, why: &[u8]) {
        (self.load, self.why) = (Load::Failed, Text::of(why));
        self.say(b"not read: ", why);
    }

    /// A line for the card log: the list's title, then `what` and `more`.
    fn say(&mut self, what: &[u8], more: &[u8]) {
        let mut b = [0u8; 96];
        let whose: &[u8] = if self.list.radio() {
            b"Radio's "
        } else {
            b"Spotify's "
        };
        let n = join(&mut b, &[whose, self.title(), b": ", what, more]);
        self.said = Text::of(&b[..n]);
    }

    /// R1051 (the owner, 2026-12-24: "a radio station playing shouldnt
    /// stop spotify from playing, it should stop the radio station and
    /// switch to spotify"): LegacySync's open refused while a station holds
    /// the X51v's one connection to it: whether to stop the station and
    /// open again (the ask kept as it was), or give up (tried enough).
    pub fn open_after_station(&mut self) -> bool {
        if self.stops >= STATION_STOPS {
            return false;
        }
        self.stops += 1;
        self.say(b"the station stopped for LegacySync, opened again", b"");
        true
    }

    /// The next question; `playing`: the player has LegacySync's sound.
    #[must_use]
    pub fn next(&self, playing: bool) -> Option<Hub> {
        if self.play.is_some() {
            // R1046: LegacySync's song over LegacySync's connection, never
            // the X51v's directory's
            if self.open && self.own {
                return Some(Hub::Open);
            }
            return Some(if playing || self.sound {
                Hub::Play
            } else {
                Hub::Sound
            });
        }
        // (not over an answer on its way: the connection keeps one)
        if self.tell.is_some() && self.load != Load::Asked && self.there() {
            return Some(if self.open && !self.own {
                Hub::Tell
            } else {
                Hub::Open
            });
        }
        if self.wake && self.there() && self.load != Load::Asked {
            return Some(Hub::Open);
        }
        match self.load {
            // R1020: the radio's lists come from the X51v itself without
            // LegacySync (its open with no address: the OS's directory)
            Load::Due if !self.there() && !self.list.radio() => None,
            // R1046: a radio page over the X51v's own directory, any
            // other over LegacySync's: opened again when it is the other
            Load::Due if self.open && self.own == self.list.radio() => Some(Hub::Page),
            Load::Due => Some(Hub::Open),
            Load::Asked if self.look => Some(Hub::Taken),
            _ => None,
        }
    }

    /// `q`'s words into `out`: how many (0: they can't be said).
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn words(&self, q: Hub, out: &mut [u8; WORDS]) -> usize {
        match q {
            // R1046: the radio's pages never LegacySync's (its open with no
            // address: the X51v's own directory)
            Hub::Open if self.want_own() => join(out, &[b"open "]),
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
            Hub::Tell => {
                let song = self.tell.as_ref().map_or(&b""[..], |t| t.get());
                join(out, &[b"ask queue ", song])
            }
            Hub::Page if self.adding => {
                let song = self.put.as_ref().map_or(&b""[..], |t| t.get());
                join(out, &[b"ask add ", song, b" ", self.of.get()])
            }
            Hub::Page if self.list.radio() => {
                let mut q = [0u8; 3 * 64];
                let word: &[u8] = match self.list {
                    List::Popular => b"popular",
                    List::Genres => b"genres",
                    List::Places => b"places",
                    _ => b"find&q=",
                };
                let n = if self.list == List::Stations {
                    percent(self.find.get(), &mut q)
                } else {
                    0
                };
                let mut d = [0u8; 20];
                let mut j = [0u8; 3 * 64];
                let k = percent(self.jump.get(), &mut j);
                let (at, jump): (&[u8], &[u8]) = if k > 0 {
                    (b"&at=", &j[..k])
                } else {
                    (b"", b"")
                };
                join(
                    out,
                    &[
                        b"ask page r=",
                        word,
                        &q[..n],
                        b"&from=",
                        digits(u64::from(self.from), &mut d),
                        at,
                        jump,
                    ],
                )
            }
            Hub::Page => {
                let mut q = [0u8; 3 * 64];
                let word: &[u8] = match self.list {
                    List::Songs => b"songs",
                    List::Albums => b"albums",
                    List::Playlists => b"playlists",
                    List::Recent => b"recent",
                    List::Album => b"album&id=",
                    List::Playlist => b"playlist&id=",
                    List::Artist => b"artist&q=",
                    List::Found => b"search&t=",
                    List::Queue => b"queue",
                    List::Mine => b"mine",
                    // (said above)
                    List::Popular | List::Genres | List::Places | List::Stations => b"",
                };
                let n = match self.list {
                    // (its address's last part is its id)
                    List::Album | List::Playlist => {
                        let id = self.of.get().rsplit(|&c| c == b':').next().unwrap_or(b"");
                        join(&mut q, &[id])
                    }
                    List::Artist => percent(self.name.get(), &mut q),
                    List::Found => percent(self.find.get(), &mut q),
                    _ => 0,
                };
                let mut d = [0u8; 20];
                let mut b = [0u8; 16];
                let find: &[u8] = if self.list == List::Found {
                    let k = usize::from(self.kind) % FINDS.len();
                    let k = join(&mut b, &[FINDS[k].1, b"&q="]);
                    &b[..k]
                } else {
                    b""
                };
                join(
                    out,
                    &[
                        b"ask page l=",
                        word,
                        find,
                        &q[..n],
                        b"&from=",
                        digits(u64::from(self.from), &mut d),
                    ],
                )
            }
            Hub::Cover | Hub::CoverTaken | Hub::Row | Hub::RowTaken => 0,
        }
    }

    /// `q`'s answer at `ms`.
    pub fn answer(&mut self, q: Hub, ok: bool, body: &[u8], ms: u32) {
        let yes = ok && body.first() == Some(&b'1');
        match q {
            Hub::Open if yes => {
                (self.open, self.own, self.wake) = (true, self.want_own(), false);
                self.stops = 0;
            }
            Hub::Open if core::mem::take(&mut self.wake) => self.note = Text::EMPTY,
            Hub::Open if self.tell.take().is_some() => self.note = Text::of(NOT_ADDED),
            Hub::Tell if yes => {
                self.tell = None;
                self.note = Text::of(b"Added to the queue");
                // (read again where it is in view)
                self.after = Text::EMPTY;
            }
            Hub::Tell if !self.again => (self.open, self.again) = (false, true),
            Hub::Tell => (self.tell, self.note) = (None, Text::of(NOT_ADDED)),
            Hub::Open => self.fail(b"Your PC's LegacySync can't be reached (no Wi-Fi or dock)"),
            Hub::Page if yes => {
                let of: &[u8] = if self.own {
                    b"asked of the X51v's directory"
                } else {
                    b"asked of LegacySync"
                };
                self.say(of, b"");
                (self.since, self.looked, self.look) = (ms, ms, false);
                self.load = Load::Asked;
                // (asked for once: a page that fails is only read again)
                if core::mem::take(&mut self.adding) {
                    self.put = None;
                }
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
                        let mut d = [0u8; 20];
                        let rows = digits(self.page.len() as u64, &mut d);
                        let mut w = [0u8; 24];
                        let k = join(&mut w, &[rows, b" rows"]);
                        self.say(b"read, ", &w[..k]);
                        self.holds = self.list;
                        // (a song added is on its playlist's last page)
                        self.from = self.page.from;
                        // (the dial's jump done: its page holds it now)
                        self.jump = Text::EMPTY;
                        self.epoch = self.epoch.wrapping_add(1);
                    }
                    Some((b'!', why)) if ok && !why.is_empty() => self.fail(why),
                    _ => self.fail(b"That list couldn't be read"),
                }
            }
            // (refused, the station's card says why)
            Hub::Sound if ok => self.sound = true,
            Hub::Sound | Hub::Play => (self.play, self.sound) = (None, false),
            Hub::Cover | Hub::CoverTaken | Hub::Row | Hub::RowTaken => {}
        }
    }

    /// What the page is called.
    #[must_use]
    pub fn title(&self) -> &[u8] {
        match self.list {
            List::Album | List::Playlist | List::Artist => self.name.get(),
            List::Found => b"Search Spotify",
            List::Queue => b"Up Next",
            List::Mine => b"Add to a playlist",
            List::Popular => b"Popular stations",
            List::Genres => b"Stations by genre",
            List::Places => b"Stations by place",
            List::Stations => b"Search stations",
            l => LISTS.iter().find(|x| x.0 == l).map_or(b"", |x| x.1),
        }
    }

    /// The page's live line into `out`: "1 to 50 of 320", or how it stands.
    pub fn line(&self, out: &mut [u8; 48]) -> usize {
        let (mut a, mut b, mut c) = ([0u8; 20], [0u8; 20], [0u8; 20]);
        let (n, all) = (self.page.len() as u32, self.page.total);
        match self.load {
            _ if !self.note.is_empty() => join(out, &[self.note.get()]),
            Load::Idle => 0,
            Load::Ready if n == 0 => join(out, &[b"Nothing here"]),
            // (how many a search has is only Spotify's guess: never said)
            Load::Ready if matches!(self.list, List::Found | List::Artist) => {
                let at = self.page.from / FOUND + 1;
                join(out, &[b"Page ", digits(u64::from(at), &mut a)])
            }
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
fn percent(words: &[u8], out: &mut [u8; 3 * 64]) -> usize {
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

// (the longest name, all of it escaped, fits its question's room)
const _: () = assert!(21 + 3 * 64 + 6 + 10 <= WORDS);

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

    const ALBUMS: &str = "T\t60\t0\t2\nA\tspotify:album:aB1\tNight Drive\tThe Band\t\t12\t\n\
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

    /// A search by kind: asked once the typing rests, an artist of it opened
    /// and an album of theirs, and Back through both to the same page.
    #[test]
    fn a_search_is_typed_looked_for_by_kind_and_walked_into() {
        let mut c = set_up();
        c.answer(Hub::Open, true, b"1", 0);
        c.search(b"");
        assert!(c.typing && c.load == Load::Idle && c.next(false).is_none());
        for (i, l) in b"bj\xF6rx".iter().enumerate() {
            c.letter(Some(*l), 100 * i as u32);
        }
        c.letter(None, 500);
        assert_eq!(c.find.get(), "bj\u{f6}r".as_bytes());
        c.step(500 + TYPED_MS - 1);
        assert!(c.next(false).is_none() && c.waiting(), "still typing");
        c.step(500 + TYPED_MS);
        let asked = |t: &str, n: u32| std::format!("ask page l=search&t={t}&q=bj%C3%B6r&from={n}");
        assert_eq!(words(&c, Hub::Page), asked("track", 0));
        c.look_for(3);
        assert_eq!(words(&c, Hub::Page), asked("artist", 0));
        let found = "T\t900\t0\t10\nR\tspotify:artist:q\tBj\u{f6}rk\t\t\t0\t\n";
        let take = |c: &mut Cloud, t: &str| {
            c.answer(Hub::Page, true, b"1", 0);
            c.answer(Hub::Taken, true, &page(t), 0);
            assert_eq!(c.load, Load::Ready);
        };
        take(&mut c, found);
        assert!(c.turn(true));
        assert_eq!(words(&c, Hub::Page), asked("artist", 10));
        assert_eq!(c.before(), Some(0));
        take(&mut c, &found.replace("\t0\t10\n", "\t10\t\n"));
        assert!(!c.turn(true), "the last page");
        assert!(!c.tap(0));
        assert_eq!((c.list, c.typing), (List::Artist, false));
        assert_eq!(
            words(&c, Hub::Page),
            "ask page l=artist&q=Bj%C3%B6rk&from=0"
        );
        take(&mut c, ALBUMS);
        assert!(!c.tap(1) && c.title() == b"Two");
        assert!(c.back());
        assert_eq!((c.list, c.title()), (List::Artist, "Bj\u{f6}rk".as_bytes()));
        assert!(c.back());
        assert_eq!(words(&c, Hub::Page), asked("artist", 10));
        assert!(!c.back());
        // a page that says it leads to itself ends there
        c.show(List::Songs);
        take(&mut c, "T\t9\t0\t0\n");
        assert!(!c.turn(true));
        // the field never takes more than it has room for, nor half a letter
        for _ in 0..60 {
            c.letter(Some(0xE9), 0);
        }
        assert!(core::str::from_utf8(c.find.get()).is_ok());
        c.name = Text::of(&[0xC3; 64]);
        c.list = List::Artist;
        assert!(words(&c, Hub::Page).ends_with("&from=0"));
    }

    #[test]
    fn what_goes_wrong_is_said_and_tried_once_more() {
        let mut c = set_up();
        c.search("A&B é".as_bytes());
        c.answer(Hub::Open, true, b"1", 0);
        assert_eq!(
            words(&c, Hub::Page),
            "ask page l=search&t=track&q=A%26B%20%C3%A9&from=0"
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
