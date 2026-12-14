//! The full-screen Music app (R756, the owner, kit os-0025: "the music
//! play should open up like an expanded music app with more funtionality,
//! like how the today card open to the weather app ... but it should also
//! be able to be contrlled by the music card too like a widget"): opened
//! from the Music page's record, the page staying the widget that controls
//! the same player.
//!
//! Iterate, don't imitate (rule 0; docs/design/music-rule0.md):
//! - **Windows Media Player Mobile** had Now Playing and a Library five
//!   menus deep (Library > My Music > Artists > artist > album), its queue
//!   a separate "Now Playing" playlist screen, no seek bar you could drag
//!   with a finger, no shuffle that spread artists, and it read the card's
//!   tags a file at a time on first run (minutes for a big card). The iPod
//!   added the letter rail; Android and iOS put Now Playing one tap from
//!   every list. **Ours**: the library is one answer the OS reads in a
//!   single walk of the card (title, artist, album, track, length of every
//!   song), so Songs, Albums and Artists sort and group at once, sorted as
//!   a person reads them ("The Cure" under C); four foot tabs as every
//!   RetroPane app has, Now Playing first with what plays next under the
//!   deck, a mini player over every list; the letters down the edge jump
//!   (a tap, a drag, or the D-pad's left and right a letter at a time); the
//!   needle's bar seeks by a tap, a drag or the D-pad.
//! - **The queue is the OS's**, so the next song plays with the app closed
//!   (WMP Mobile's stopped when its program was closed by the memory
//!   manager); shuffle spreads each artist across it
//!   (`rp_today::queue`).
//! - **Opening**: from the record, as Weather opens from Today's card: a
//!   window grows from the deck to the screen with the app in place
//!   behind it (revealed, not scaled), smoothstep from rest, 320 ms; the
//!   deck is the same picture in both, so the eye follows it across.

use super::{
    Argb, Cmd, Ctx, Frame, Got, Hit, KeyState, MARGIN, Pages, Rect, Station, TEXT, Text, VIEW, W,
    WIDE, Want, clock_of, join, kit, num,
};
use crate::{Ask, Event, FILES, Key, Pic, Thumb};
use rp_app::kit::DIM;

/// The app's tabs, along the foot.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    /// The deck whole and what plays next.
    Now,
    /// Every song by title.
    Songs,
    /// Every album as a sleeve.
    Albums,
    /// Every artist.
    Artists,
    /// Every genre (R763: Windows Media Player's Genre view).
    Genres,
}

/// The tabs in order, and their words.
pub const TABS: [Tab; 5] = [Tab::Now, Tab::Songs, Tab::Albums, Tab::Artists, Tab::Genres];
const TAB_WORDS: [&[u8]; 5] = [b"Now Playing", b"Songs", b"Albums", b"Artists", b"Genres"];

/// A list opened from Albums or Artists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Detail {
    Album(u8),
    Artist(u8),
    Genre(u8),
    /// A playlist of the card's (R763).
    Playlist(u8),
    /// Open URL: a station's address typed, and the history (R763).
    Radio,
}

/// The card's playlists the app lists at most.
pub const PLS: usize = 32;

/// How long the app takes to open or close from the record (Weather's
/// Reveal: smoothstep, from rest).
pub const OPEN_MS: u32 = 320;

/// An album with songs by more than one artist.
const VARIOUS: u8 = u8::MAX;

/// A song as the library knows it.
#[derive(Clone, Copy)]
pub struct LibSong {
    pub title: Text<40>,
    pub album: u8,
    pub artist: u8,
    pub track: u8,
    pub secs: u16,
    pub genre: u8,
}

impl LibSong {
    const EMPTY: Self = Self {
        title: Text::EMPTY,
        album: 0,
        artist: 0,
        track: 0,
        secs: 0,
        genre: 0,
    };
}

/// An album or an artist: its name, its songs, and (an album) its artist
/// or (an artist) how many albums.
#[derive(Clone, Copy)]
pub struct Group {
    pub name: Text<40>,
    pub songs: u8,
    pub other: u8,
}

impl Group {
    const EMPTY: Self = Self {
        name: Text::EMPTY,
        songs: 0,
        other: 0,
    };
}

/// The card's songs, grouped and sorted (`CARDLIB`'s answer).
pub struct Library {
    pub got: Got,
    /// The song the next page starts at (0: the list is whole).
    pub next: u8,
    pub n: u8,
    pub songs: [LibSong; FILES],
    pub albums: [Group; FILES],
    pub na: u8,
    pub artists: [Group; FILES],
    pub nr: u8,
    /// R763: every genre (its songs; `other`: its artists).
    pub genres: [Group; FILES],
    pub ng: u8,
    /// Song numbers by title; albums, artists and genres by name.
    pub by_title: [u8; FILES],
    pub album_order: [u8; FILES],
    pub artist_order: [u8; FILES],
    pub genre_order: [u8; FILES],
}

impl Library {
    /// Nothing read, made in place (about 30 KB: never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Library {
            got: Got::No,
            next: 0,
            n: 0,
            songs: @each LibSong::EMPTY,
            albums: @each Group::EMPTY,
            na: 0,
            artists: @each Group::EMPTY,
            nr: 0,
            genres: @each Group::EMPTY,
            ng: 0,
            by_title: [0; FILES],
            album_order: [0; FILES],
            artist_order: [0; FILES],
            genre_order: [0; FILES],
        })
    }

    /// A whole library in one answer (tests).
    #[cfg(test)]
    pub fn take(&mut self, body: &[u8]) {
        self.add(0, body);
    }

    /// A page of `CARDLIB`'s lines from song `from`,
    /// `n|title|artist|album|track|secs|genre`, and `+k` when song `k` is
    /// next (the genre since R763; an older line without it reads as one):
    /// added, then the whole grouped and sorted again (a page at a time,
    /// so the lists fill as the card is read).
    pub fn add(&mut self, from: u8, body: &[u8]) {
        if from == 0 {
            (self.n, self.na, self.nr, self.ng) = (0, 0, 0, 0);
        }
        self.next = 0;
        for line in body.split(|&c| c == b'\n') {
            if let Some(rest) = line.strip_prefix(b"+") {
                self.next = core::str::from_utf8(rest)
                    .ok()
                    .and_then(|w| w.parse().ok())
                    .unwrap_or(0);
                continue;
            }
            let mut f = line.split(|&c| c == b'|');
            let (Some(n), Some(title), Some(artist), Some(album)) =
                (f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            let number = |w: Option<&[u8]>| {
                w.and_then(|w| core::str::from_utf8(w).ok()?.parse::<u32>().ok())
                    .unwrap_or(0)
            };
            let n = number(Some(n)) as usize;
            let (track, secs) = (number(f.next()), number(f.next()));
            let mut gname = [0u8; 40];
            let genre = genre_name(f.next().unwrap_or(b""), &mut gname);
            if n >= FILES || n != usize::from(self.n) {
                continue;
            }
            let artist = if artist.is_empty() {
                &b"Unknown artist"[..]
            } else {
                artist
            };
            let album = if album.is_empty() {
                &b"Unknown album"[..]
            } else {
                album
            };
            let Some(a) = Self::find_or_add(&mut self.artists, &mut self.nr, artist) else {
                continue;
            };
            let fresh = !self.albums[..usize::from(self.na)]
                .iter()
                .any(|g| g.name.get() == album);
            let Some(al) = Self::find_or_add(&mut self.albums, &mut self.na, album) else {
                continue;
            };
            let g = &mut self.albums[usize::from(al)];
            if fresh {
                g.other = a;
            } else if g.other != a {
                g.other = VARIOUS;
            }
            g.songs = g.songs.saturating_add(1);
            let ar = &mut self.artists[usize::from(a)];
            ar.songs = ar.songs.saturating_add(1);
            let Some(ge) = Self::find_or_add(&mut self.genres, &mut self.ng, genre) else {
                continue;
            };
            let gg = &mut self.genres[usize::from(ge)];
            gg.songs = gg.songs.saturating_add(1);
            self.songs[n] = LibSong {
                title: Text::of(title),
                album: al,
                artist: a,
                track: track.min(255) as u8,
                secs: secs.min(u32::from(u16::MAX)) as u16,
                genre: ge,
            };
            self.n += 1;
        }
        // each artist's albums
        for g in &mut self.artists[..usize::from(self.nr)] {
            g.other = 0;
        }
        for k in 0..usize::from(self.na) {
            let a = self.albums[k].other;
            if a != VARIOUS {
                let g = &mut self.artists[usize::from(a)];
                g.other = g.other.saturating_add(1);
            }
        }
        // each genre's artists
        for ge in 0..self.ng {
            let mut seen = [false; FILES];
            let mut c = 0u8;
            for s in &self.songs[..usize::from(self.n)] {
                if s.genre == ge && !seen[usize::from(s.artist)] {
                    seen[usize::from(s.artist)] = true;
                    c = c.saturating_add(1);
                }
            }
            self.genres[usize::from(ge)].other = c;
        }
        let n = usize::from(self.n);
        for (k, s) in self.by_title[..n].iter_mut().enumerate() {
            *s = k as u8;
        }
        let songs = &self.songs;
        sort(&mut self.by_title[..n], |a, b| {
            before(
                songs[usize::from(a)].title.get(),
                songs[usize::from(b)].title.get(),
            )
        });
        for (order, groups, len) in [
            (&mut self.album_order, &self.albums, self.na),
            (&mut self.artist_order, &self.artists, self.nr),
            (&mut self.genre_order, &self.genres, self.ng),
        ] {
            let len = usize::from(len);
            for (k, s) in order[..len].iter_mut().enumerate() {
                *s = k as u8;
            }
            sort(&mut order[..len], |a, b| {
                before(
                    groups[usize::from(a)].name.get(),
                    groups[usize::from(b)].name.get(),
                )
            });
        }
        self.got = Got::Yes;
    }

    fn find_or_add(groups: &mut [Group; FILES], len: &mut u8, name: &[u8]) -> Option<u8> {
        if let Some(k) = groups[..usize::from(*len)]
            .iter()
            .position(|g| g.name.get() == name)
        {
            return Some(k as u8);
        }
        let k = usize::from(*len);
        let g = groups.get_mut(k)?;
        *g = Group {
            name: Text::of(name),
            songs: 0,
            other: 0,
        };
        *len += 1;
        Some(k as u8)
    }

    /// Album `al`'s songs in their track order (then title), into `out`:
    /// how many.
    /// Album `al`'s first song by track (its cover is the album's).
    #[must_use]
    pub fn album_first(&self, al: u8) -> u8 {
        let mut best: Option<(u8, u8)> = None;
        for (k, x) in self.songs[..usize::from(self.n)].iter().enumerate() {
            // unnumbered songs after the numbered (track 0 as 255)
            let t = x.track.wrapping_sub(1);
            if x.album == al && best.is_none_or(|(bt, _)| t < bt) {
                best = Some((t, k as u8));
            }
        }
        best.map_or(0, |(_, k)| k)
    }

    pub fn album_songs(&self, al: u8, out: &mut [u8; FILES]) -> usize {
        let mut n = 0;
        for &s in &self.by_title[..usize::from(self.n)] {
            if self.songs[usize::from(s)].album == al {
                out[n] = s;
                n += 1;
            }
        }
        let songs = &self.songs;
        // by track (a song with no number after the numbered ones); the
        // sort is stable, so ties keep their title order
        sort(&mut out[..n], |a, b| {
            match (songs[usize::from(a)].track, songs[usize::from(b)].track) {
                (0, _) => false,
                (_, 0) => true,
                (x, y) => x < y,
            }
        });
        n
    }

    /// Genre `g`'s songs, album by album as an artist's, into `out`.
    pub fn genre_songs(&self, g: u8, out: &mut [u8; FILES]) -> usize {
        let mut n = 0;
        let mut one = [0u8; FILES];
        for &al in &self.album_order[..usize::from(self.na)] {
            let k = self.album_songs(al, &mut one);
            for &s in &one[..k] {
                if self.songs[usize::from(s)].genre == g && n < FILES {
                    out[n] = s;
                    n += 1;
                }
            }
        }
        n
    }

    /// Artist `a`'s songs, album by album (albums by name, each by
    /// track), into `out`: how many.
    pub fn artist_songs(&self, a: u8, out: &mut [u8; FILES]) -> usize {
        let mut n = 0;
        let mut one = [0u8; FILES];
        for &al in &self.album_order[..usize::from(self.na)] {
            let k = self.album_songs(al, &mut one);
            for &s in &one[..k] {
                if self.songs[usize::from(s)].artist == a && n < FILES {
                    out[n] = s;
                    n += 1;
                }
            }
        }
        n
    }

    /// The letter a name is filed under: its first letter past "The " or
    /// "A ", or '#' (a number, a sign, a letter outside A-Z).
    #[must_use]
    pub fn letter(name: &[u8]) -> u8 {
        match unarticled(name).first() {
            Some(c) if c.is_ascii_alphabetic() => c.to_ascii_uppercase(),
            _ => b'#',
        }
    }
}

/// `name` past a leading "The " or "A " (as a person files it).
fn unarticled(name: &[u8]) -> &[u8] {
    for art in [&b"the "[..], b"a "] {
        if name.len() > art.len() && name[..art.len()].eq_ignore_ascii_case(art) {
            return &name[art.len()..];
        }
    }
    name
}

/// Whether `a` is filed before `b`: past their articles, letters before
/// anything else (the '#' group last, as the iPod files them), then case
/// ignored.
fn before(a: &[u8], b: &[u8]) -> bool {
    let (a, b) = (unarticled(a), unarticled(b));
    let rank = |s: &[u8]| u8::from(!s.first().is_some_and(u8::is_ascii_alphabetic));
    match rank(a).cmp(&rank(b)) {
        core::cmp::Ordering::Equal => {}
        o => return o == core::cmp::Ordering::Less,
    }
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x.to_ascii_lowercase(), y.to_ascii_lowercase());
        if x != y {
            return x < y;
        }
    }
    a.len() < b.len()
}

/// An insertion sort by `less` (a list of at most [`FILES`], sorted once
/// a library read: no allocation, stable).
fn sort(v: &mut [u8], less: impl Fn(u8, u8) -> bool) {
    for i in 1..v.len() {
        let x = v[i];
        let mut j = i;
        while j > 0 && less(x, v[j - 1]) {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
}

/// The rows' height in the app's lists.
const ROW: u16 = kit::ROW;
/// The letter rail's width, at the screen's right edge.
const RAIL_W: u16 = 26;
/// The album covers' slots (a screenful of Albums and a spare), and the
/// first's picture number in `thumb_piece`'s numbering.
pub const SLEEVES: usize = 10;
pub const SLEEVE0: u8 = 200;

/// The mini player's height over the lists.
const MINI_H: u16 = 76;
/// A letter's header in Songs.
const HEAD: u16 = 28;

impl Pages {
    /// Whether the full-screen app is open (or opening, or closing).
    #[must_use]
    pub fn music_app(&self) -> Option<Tab> {
        self.app()
    }

    /// The next album cover to read: an album the last frame drew without
    /// its own (not one found to have none), into a free slot or one whose
    /// album is off the screen; a read under way goes on first.
    pub(crate) fn sleeve_ask(&self) -> Option<Ask> {
        if let Some(k) = self.sleeving {
            return Some(Ask::Sleeve(k, self.sleeve_of[usize::from(k)]));
        }
        let al = self.shown.iter().copied().find(|&al| al != u8::MAX)?;
        let k = self.sleeves.iter().position(|t| *t == Thumb::No)?;
        Some(Ask::Sleeve(k as u8, al))
    }

    /// After a piece of slot `k`'s cover (album `al`): the read done (or
    /// failed: the album has none, and its made sleeve stays).
    pub(crate) fn sleeve_read(&mut self, k: u8, al: u8) {
        if self.started {
            return;
        }
        self.sleeving = None;
        let k = usize::from(k);
        if self.sleeves[k] == Thumb::Failed {
            self.bare[usize::from(al / 32)] |= 1 << (al % 32);
            (self.sleeves[k], self.sleeve_of[k]) = (Thumb::No, u8::MAX);
        }
    }

    /// Album `al`'s cover, if read.
    fn sleeve_pic(&self, al: u8) -> Option<Pic> {
        let k = self.sleeve_of.iter().position(|&a| a == al)?;
        match self.sleeves[k] {
            Thumb::Made(p) if p.h == kit::MUSIC_ALBUM => Some(p),
            _ => None,
        }
    }

    /// Album `al`'s cover, if read (tests).
    #[cfg(test)]
    pub(crate) fn sleeve_pic_for(&self, al: u8) -> Option<Pic> {
        self.sleeve_pic(al)
    }

    /// Before a frame of covers: none wanted yet.
    fn sleeves_begin(&mut self) {
        self.shown = [u8::MAX; SLEEVES];
    }

    /// Album `al` drawn without its cover: wanted, unless it has none.
    fn sleeve_wanted(&mut self, al: u8) {
        if self.bare[usize::from(al / 32)] & (1 << (al % 32)) != 0
            || self
                .sleeving
                .is_some_and(|k| self.sleeve_of[usize::from(k)] == al)
        {
            return;
        }
        if let Some(w) = self.shown.iter_mut().find(|w| **w == u8::MAX) {
            *w = al;
        }
    }

    /// After a frame: while covers are wanted and no slot is free, the
    /// slots of albums off the screen given back (their pictures freed).
    fn sleeves_end(&mut self, cx: &Ctx, drawn: &[u8]) {
        let wanted = self.shown.iter().filter(|&&w| w != u8::MAX).count();
        let mut free = self.sleeves.iter().filter(|t| **t == Thumb::No).count();
        for k in 0..SLEEVES {
            if free >= wanted {
                break;
            }
            let al = self.sleeve_of[k];
            if self.sleeving == Some(k as u8) || al == u8::MAX || drawn.contains(&al) {
                continue;
            }
            if let (Thumb::Made(p), Some(pics)) = (self.sleeves[k], cx.pics) {
                pics.free(p);
            }
            (self.sleeves[k], self.sleeve_of[k]) = (Thumb::No, u8::MAX);
            free += 1;
        }
    }

    /// The app shown whole on tab `t` with `library` read (`CARDLIB`'s
    /// lines) and the player's answer `player` (previews, the PC's
    /// compose tests).
    pub fn show_music_app(&mut self, t: Tab, library: &[u8], player: &[u8]) {
        self.lib.add(0, library);
        self.playing = super::playing_of(player);
        let (n, at) = super::queue_of(player, &mut self.queue);
        (self.qlen, self.qat) = (n, at);
        if let Some(m) = super::modes_of(player) {
            self.modes = m;
        }
        self.app = Some(t);
        (self.detail, self.opening) = (None, None);
        self.list.top();
    }

    /// The app shown on the page of the album named `album` (previews).
    pub fn show_music_album(&mut self, library: &[u8], player: &[u8], album: &[u8]) {
        self.show_music_app(Tab::Albums, library, player);
        let na = usize::from(self.lib.na);
        if let Some(k) = self.lib.albums[..na]
            .iter()
            .position(|g| g.name.get() == album)
        {
            self.detail = Some(Detail::Album(k as u8));
        }
    }

    /// The app opened from the record (the D-pad's Enter on it, a tap).
    pub(crate) fn open_app(&mut self, ms: u32) {
        if self.app().is_none() {
            self.app = Some(Tab::Now);
            self.detail = None;
            self.opening = Some((ms, false));
            self.list.top();
            self.fsel = None;
        }
    }

    /// Back: a list opened from Albums or Artists to its tab; a library
    /// tab to Now Playing; Now Playing closes the app into the page.
    pub(crate) fn app_back(&mut self, ms: u32) {
        if self.detail.take().is_some() {
            self.list.top();
        } else if self.app().is_some_and(|t| t != Tab::Now) {
            self.app_tab(Tab::Now);
        } else if self.app().is_some() && self.opening.is_none() {
            self.opening = Some((ms, true));
        }
        self.fsel = None;
    }

    pub(crate) fn app_tab(&mut self, t: Tab) {
        if self.app() != Some(t) || self.detail.is_some() {
            self.app = Some(t);
            self.detail = None;
            self.list.top();
            self.fsel = None;
        }
    }

    /// The tab beside this one (`by` -1 or 1), past either end nothing.
    pub(crate) fn app_turn(&mut self, by: i8) -> bool {
        let Some(t) = self.app() else { return false };
        let k = TABS.iter().position(|&x| x == t).unwrap_or(0) as i8 + by;
        match TABS.get(k as usize).filter(|_| k >= 0) {
            Some(&t) => {
                self.app_tab(t);
                true
            }
            None => false,
        }
    }

    /// How far the opening (or closing) is, 0-1024 (1024: the app whole),
    /// smoothstep from rest; `None` when it isn't moving.
    pub(crate) fn opened_part(&self, ms: u32) -> Option<u32> {
        let (t0, closing) = self.opening?;
        let t = ms.wrapping_sub(t0).min(OPEN_MS) * 1024 / OPEN_MS;
        let s = t * t * (3 * 1024 - 2 * t) / (1024 * 1024);
        Some(if closing { 1024 - s } else { s })
    }

    /// The opening's or closing's end: the app whole, or the page again.
    pub(crate) fn settle_opening(&mut self, ms: u32) -> bool {
        let Some((t0, closing)) = self.opening else {
            return false;
        };
        if ms.wrapping_sub(t0) < OPEN_MS {
            return true;
        }
        self.opening = None;
        if closing {
            self.app = None;
            self.detail = None;
            self.list.top();
        }
        true
    }

    /// The window the app shows through while it opens: from the deck on
    /// the page to the whole screen under the title bar.
    pub(crate) fn reveal_window(&self, part: u32) -> Rect {
        let deck = Rect::new(MARGIN, VIEW.y, WIDE, super::DECK.min(VIEW.h));
        let whole = Rect::new(0, kit::BAND_TOP, W, 640 - kit::BAND_TOP);
        let part = part.min(1024) as i32;
        let lerp =
            |a: u16, b: u16| (i32::from(a) + (i32::from(b) - i32::from(a)) * part / 1024) as u16;
        Rect::new(
            lerp(deck.x, whole.x),
            lerp(deck.y, whole.y),
            lerp(deck.w, whole.w),
            lerp(deck.h, whole.h),
        )
    }

    /// The softkeys while the app is open: Back (named for where it goes)
    /// and the other half of the app.
    pub(crate) fn app_softkeys(&self) -> (&'static str, &'static str) {
        let left = match (self.detail, self.app()) {
            (Some(Detail::Album(_)), _) => "Albums",
            (Some(Detail::Artist(_)), _) => "Artists",
            (Some(Detail::Genre(_)), _) => "Genres",
            (Some(Detail::Playlist(_)), _) => "Songs",
            (Some(Detail::Radio), _) => "Now Playing",
            (None, Some(Tab::Now)) => "Back",
            _ => "Now Playing",
        };
        let right = match (self.detail, self.app_next_tab()) {
            (Some(_), _) | (None, Tab::Now) => "Now Playing",
            (None, Tab::Songs) => "Songs",
            (None, Tab::Albums) => "Albums",
            (None, Tab::Artists) => "Artists",
            (None, Tab::Genres) => "Genres",
        };
        (left, right)
    }

    /// The right softkey's tab: Now Playing to Songs, the library's tabs
    /// round each other (Songs, Albums, Artists); from an album's or an
    /// artist's list, Now Playing.
    pub(crate) fn app_next_tab(&self) -> Tab {
        match (self.detail, self.app()) {
            (Some(_), _) => Tab::Now,
            (None, Some(Tab::Now)) => Tab::Songs,
            (None, Some(Tab::Songs)) => Tab::Albums,
            (None, Some(Tab::Albums)) => Tab::Artists,
            (None, Some(Tab::Artists)) => Tab::Genres,
            (None, _) => Tab::Songs,
        }
    }

    /// The app's line under its name.
    pub(crate) fn app_summary(&self, out: &mut Text<48>) {
        let mut b = [0u8; 48];
        let mut d = [0u8; 4];
        let mut e = [0u8; 4];
        let lib = &self.lib;
        let k = match (self.detail, self.app()) {
            (Some(Detail::Album(a)), _) => {
                let g = &lib.albums[usize::from(a)];
                join(
                    &mut b,
                    &[
                        num(usize::from(g.songs), &mut d),
                        plural(g.songs, b" song", b" songs"),
                    ],
                )
            }
            (Some(Detail::Artist(a)), _) => {
                let g = &lib.artists[usize::from(a)];
                join(
                    &mut b,
                    &[
                        num(usize::from(g.other), &mut d),
                        plural(g.other, b" album, ", b" albums, "),
                        num(usize::from(g.songs), &mut e),
                        plural(g.songs, b" song", b" songs"),
                    ],
                )
            }
            (Some(Detail::Radio), _) => join(&mut b, &[b"Internet radio over Wi-Fi"]),
            (Some(Detail::Playlist(_)), _) if self.pls_read != Got::Yes => {
                join(&mut b, &[b"Reading the playlist"])
            }
            (Some(Detail::Playlist(_)), _) => join(
                &mut b,
                &[
                    num(usize::from(self.pls_n), &mut d),
                    plural(self.pls_n, b" song", b" songs"),
                ],
            ),
            (Some(Detail::Genre(g)), _) => {
                let g = &lib.genres[usize::from(g)];
                join(
                    &mut b,
                    &[
                        num(usize::from(g.other), &mut d),
                        plural(g.other, b" artist, ", b" artists, "),
                        num(usize::from(g.songs), &mut e),
                        plural(g.songs, b" song", b" songs"),
                    ],
                )
            }
            (None, Some(Tab::Now)) if self.playing.is_none() && self.station.is_some() => {
                join(&mut b, &[b"Internet radio"])
            }
            (None, Some(Tab::Now)) => match self.playing {
                Some(p) => join(
                    &mut b,
                    &[
                        if p.held {
                            &b"Paused, "[..]
                        } else {
                            b"Playing "
                        },
                        num(usize::from(self.qat) + 1, &mut d),
                        b" of ",
                        num(usize::from(self.qlen.max(1)), &mut e),
                    ],
                ),
                None => join(&mut b, &[b"Nothing playing"]),
            },
            (None, Some(Tab::Songs)) if lib.got != Got::Yes => join(&mut b, &[b"Reading the card"]),
            (None, Some(Tab::Songs)) => join(
                &mut b,
                &[
                    num(usize::from(lib.n), &mut d),
                    plural(lib.n, b" song", b" songs"),
                ],
            ),
            (None, Some(Tab::Albums)) => join(
                &mut b,
                &[
                    num(usize::from(lib.na), &mut d),
                    plural(lib.na, b" album", b" albums"),
                ],
            ),
            (None, Some(Tab::Artists)) => join(
                &mut b,
                &[
                    num(usize::from(lib.nr), &mut d),
                    plural(lib.nr, b" artist", b" artists"),
                ],
            ),
            (None, Some(Tab::Genres)) => join(
                &mut b,
                &[
                    num(usize::from(lib.ng), &mut d),
                    plural(lib.ng, b" genre", b" genres"),
                ],
            ),
            (None, None) => 0,
        };
        *out = Text::of(&b[..k]);
    }

    /// The app drawn: its dark glass over the wallpaper (a fill: what the
    /// page drew under it is covered), its band, the tab's page in the
    /// scrolling window, the foot tabs. Returns the page's height.
    pub(crate) fn app_draw(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        let tab = self.app().unwrap_or(Tab::Now);
        // black glass (A2, the owner's pick): the wallpaper dimmed
        f.push(Cmd::Fill {
            r: Rect::new(0, kit::BAND_TOP, W, 640 - kit::BAND_TOP),
            color: 0x5800_0000,
        });
        self.app_band(f, cx);
        self.sleeves_begin();
        self.spots.clear();
        self.rail.clear();
        let outer = self.list.window(f, VIEW);
        let top = i32::from(VIEW.y) - self.list.offset();
        let tall = match (self.detail, tab) {
            (Some(d), _) => self.detail_page(f, cx, d),
            (None, Tab::Now) => self.now_page(f, cx, top),
            (None, Tab::Songs) => self.songs_page(f, cx, top),
            (None, Tab::Albums) => self.albums_page(f, cx, top),
            (None, Tab::Artists) => self.artists_page(f, cx, top),
            (None, Tab::Genres) => self.genres_page(f, cx, top),
        };
        f.push(Cmd::Clip { r: outer });
        // the letters only over the whole list (a search's matches are few)
        if tab == Tab::Songs && self.detail.is_none() && self.query_n == 0 {
            self.letter_rail(f, cx);
        }
        // the foot tabs on their own black glass (fixed on the screen, in
        // the dots' place), so the words read over any wallpaper
        f.push(Cmd::Tint {
            r: kit::FOOT,
            color: 0x9000_0000,
        });
        self.dots.clear();
        let on = TABS.iter().position(|&x| x == tab).unwrap_or(0);
        kit::foot_tabs(f, cx, &TAB_WORDS, on, kit::tint::NOTES);
        for k in 0..TABS.len() {
            self.dots
                .add(kit::foot_tab(TABS.len(), k), Hit::Tab(k as u8));
        }
        tall
    }

    /// The app's band: "Music" (or the album's, the artist's name) and
    /// its live line.
    pub(crate) fn app_band(&self, f: &mut Frame, cx: &Ctx) {
        let mut sum = Text::<48>::EMPTY;
        self.app_summary(&mut sum);
        let title: &[u8] = match self.detail {
            Some(Detail::Album(a)) => self.lib.albums[usize::from(a)].name.get(),
            Some(Detail::Artist(a)) => self.lib.artists[usize::from(a)].name.get(),
            Some(Detail::Genre(g)) => self.lib.genres[usize::from(g)].name.get(),
            Some(Detail::Playlist(k)) => playlist_title(self.pls[usize::from(k)].get()),
            Some(Detail::Radio) => b"Open URL",
            None => b"Music",
        };
        let mut t = [0u8; 40];
        let tn = title.len().min(40);
        t[..tn].copy_from_slice(&title[..tn]);
        kit::large_title(f, cx, kit::BAND_TOP, &t[..tn], sum.get(), kit::tint::NOTES);
    }

    /// Now Playing: the deck whole (the record, the needle, the meters,
    /// the seek bar, the orbs), shuffle and repeat, and what plays next.
    fn now_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        // R763: a station in the deck's place while one is up
        if let (None, Some(s)) = (self.playing, self.station) {
            return self.station_card(f, cx, top, s);
        }
        let playing = self.playing;
        let said = playing.and_then(|p| Some(self.song).filter(|s| s.n == Some(p.n)));
        // the black-glass deck, or the plain card on an old card
        let y = if self.deck_failed() {
            self.plain_card(f, cx, top, playing, said, false);
            138
        } else {
            self.deck(f, cx, top, playing, said);
            super::DECK + 10
        };
        let kw = (WIDE - 8) / 2;
        let (shuffle, repeat) = self.modes;
        let sw: &[u8] = if shuffle {
            b"SHUFFLE ON"
        } else {
            b"SHUFFLE OFF"
        };
        let rw: &[u8] = match repeat {
            1 => b"REPEAT ALL",
            2 => b"REPEAT ONE",
            _ => b"REPEAT OFF",
        };
        self.mode_key(
            f,
            cx,
            Rect::new(MARGIN, y, kw, 44),
            sw,
            Hit::Shuffle,
            shuffle,
        );
        self.mode_key(
            f,
            cx,
            Rect::new(MARGIN + kw + 8, y, kw, 44),
            rw,
            Hit::Repeat,
            repeat != 0,
        );
        let mut y = self.volume_row(f, cx, top, y + 52);
        // why the last song would not play (Windows Media Player's Error
        // details: there a dialog box, here a line where it is seen)
        if let Some(why) = &self.failed {
            let mut line = [0u8; 72];
            let k = super::join(&mut line, &[b"Couldn't play: ", why.get()]);
            Self::fitted(
                f,
                top,
                MARGIN + 4,
                y + 16,
                cx.fonts.label,
                kit::painted(cx, super::FOCUS),
                &line[..k],
                WIDE - 8,
            );
            y += 28;
        }
        Self::text(f, top, MARGIN + 4, y + 16, cx.fonts.label, DIM, b"UP NEXT");
        let after = usize::from(self.qat) + 1;
        let left = usize::from(self.qlen).saturating_sub(after);
        if left == 0 {
            Self::text(
                f,
                top,
                MARGIN + 4,
                y + 48,
                cx.fonts.ui,
                DIM,
                if playing.is_some() && repeat != 1 {
                    b"Nothing after this song"
                } else if playing.is_some() {
                    b"The queue plays again from its start"
                } else {
                    b"Choose a song in Songs, Albums or Artists"
                },
            );
            return y + 72;
        }
        let g = Rect::new(MARGIN, y + 24, WIDE, left as u16 * ROW + 8);
        self.panel(f, cx, g);
        for k in 0..left {
            let s = self.queue[after + k];
            let row = Rect::new(g.x, g.y + 4 + k as u16 * ROW, g.w, ROW);
            self.song_row(f, cx, row, s, Hit::Queue(s), false);
        }
        g.bottom() + 8
    }

    fn mode_key(&mut self, f: &mut Frame, cx: &Ctx, r: Rect, word: &[u8], h: Hit, on: bool) {
        self.spot_at(r, h);
        if let Some(s) = self.screen(r) {
            let st = match self.state(h) {
                KeyState::Rest if on => KeyState::On,
                st => st,
            };
            kit::key(f, cx, s, st);
            if s.h == r.h {
                kit::centred(f, s, s.y + s.h / 2 + 6, cx.fonts.label, TEXT, word);
            }
        }
    }

    /// A song's row: its title, its artist under it, its length at the
    /// right; the one playing lit. Only drawn (and only a target) when it
    /// is near the window, so a list of 250 costs what the screen shows.
    fn song_row(&mut self, f: &mut Frame, cx: &Ctx, row: Rect, s: u8, h: Hit, track: bool) {
        if !self.near(row) {
            return;
        }
        self.spot_at(row, h);
        let Some(r) = self.screen(row) else { return };
        let playing = self.playing.is_some_and(|p| p.n == s);
        let st = self.state(h);
        if st != KeyState::Rest || playing {
            kit::key(
                f,
                cx,
                r,
                if st == KeyState::Rest {
                    KeyState::On
                } else {
                    st
                },
            );
        }
        if r.h != row.h {
            return;
        }
        let song = (s < self.lib.n).then(|| &self.lib.songs[usize::from(s)]);
        let lead = if track { 30 } else { 0 };
        let mut time = [0u8; 12];
        let tn = song.map_or(0, |x| {
            if x.secs > 0 {
                clock_of(u32::from(x.secs), &mut time)
            } else {
                0
            }
        });
        let title = match song {
            Some(x) if !x.title.get().is_empty() => x.title.get(),
            _ => self.files[0].name(usize::from(s)),
        };
        let artist = song.map_or(&b""[..], |x| {
            self.lib.artists[usize::from(x.artist)].name.get()
        });
        if track && let Some(x) = song.filter(|x| x.track > 0) {
            let mut d = [0u8; 4];
            kit::text(
                f,
                r.x + 14,
                r.y + 32,
                cx.fonts.label,
                DIM,
                num(usize::from(x.track), &mut d),
            );
        }
        kit::row_words(
            f,
            cx,
            r,
            lead,
            title,
            if track { b"" } else { artist },
            &time[..tn],
            DIM,
        );
    }

    /// Whether content rect `r` is within two rows of the window (drawn
    /// and kept as a target; the rest of a long list isn't).
    fn near(&self, r: Rect) -> bool {
        let off = self.list.offset();
        let y = i32::from(r.y);
        y + i32::from(r.h) > off - 2 * i32::from(ROW)
            && y < off + i32::from(VIEW.h) + 2 * i32::from(ROW)
    }

    /// The mini player over the library's lists: the turning label (the
    /// song's cover cut round), the song, Play or Pause, Next. A tap on it
    /// goes to Now Playing.
    fn mini_player(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        // clear of the letters down the side in Songs
        let w = if self.app() == Some(Tab::Songs) && self.detail.is_none() {
            WIDE - RAIL_W - 4
        } else {
            WIDE
        };
        let r = Rect::new(MARGIN, 0, w, MINI_H);
        self.panel(f, cx, r);
        self.spot_at(Rect::new(r.x, r.y, r.w - 152, r.h), Hit::Tab(0));
        if let (Some((pic, _)), Ok(y)) = (self.label, i16::try_from(top + 6)) {
            f.push(Cmd::Pic { x: r.x + 8, y, pic });
        } else if let Some(s) = self.screen(Rect::new(r.x + 12, r.y + 10, 56, 56)) {
            kit::round_rect(f, cx, s, kit::alpha(0xFF10_1418, 0xE0));
        }
        let (title, artist) = match self.playing {
            Some(p) => {
                let s = self
                    .lib
                    .songs
                    .get(usize::from(p.n))
                    .filter(|_| p.n < self.lib.n);
                (
                    s.map_or(self.files[0].name(usize::from(p.n)), |s| s.title.get()),
                    s.map_or(&b""[..], |s| {
                        self.lib.artists[usize::from(s.artist)].name.get()
                    }),
                )
            }
            None => (&b"Nothing playing"[..], &b""[..]),
        };
        Self::fitted(
            f,
            top,
            r.x + 84,
            32,
            cx.fonts.ui,
            TEXT,
            title,
            r.w - 84 - 156,
        );
        Self::fitted(
            f,
            top,
            r.x + 84,
            56,
            cx.fonts.label,
            DIM,
            artist,
            r.w - 84 - 156,
        );
        let go: &[u8] = if self.playing.is_some_and(|p| !p.held) {
            b"PAUSE"
        } else {
            b"PLAY"
        };
        self.word_key(
            f,
            cx,
            Rect::new(r.right() - 148, r.y + 16, 72, 44),
            go,
            Hit::Player(1),
        );
        self.word_key(
            f,
            cx,
            Rect::new(r.right() - 72, r.y + 16, 64, 44),
            b"NEXT",
            Hit::Player(2),
        );
        MINI_H + 8
    }

    /// Songs: every song by title in one glass list, each letter's group
    /// under its letter (one panel: the list keeps its glass in the 3D
    /// compose however many groups the screen shows).
    fn songs_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let y0 = self.mini_player(f, cx, top);
        if self.lib.got != Got::Yes {
            return self.reading(f, cx, top, y0);
        }
        // the search (R763: today's players find a song by typing; Windows
        // Mobile had only its lists): its field, then the songs whose title,
        // artist, album or genre holds what is typed
        let field = Rect::new(MARGIN, y0, WIDE, 44);
        let qcopy = self.query;
        let q = &qcopy[..self.query_n];
        let mut shown = [0u8; 64];
        let words: &[u8] = if q.is_empty() {
            b"Search songs, artists, albums"
        } else {
            let k = super::join(&mut shown, &[q, if self.searching { b"_" } else { b"" }]);
            &shown[..k]
        };
        self.spot_at(field, Hit::Search);
        if let Some(s) = self.screen(field) {
            kit::key(
                f,
                cx,
                s,
                if self.searching {
                    KeyState::On
                } else {
                    self.state(Hit::Search)
                },
            );
        }
        Self::fitted(
            f,
            top,
            field.x + 14,
            field.y + 28,
            cx.fonts.ui,
            if q.is_empty() {
                DIM
            } else {
                kit::painted(cx, super::FOCUS)
            },
            words,
            field.w - 28,
        );
        let y0 = field.bottom() + 8;
        if !q.is_empty() {
            let mut found = [0u8; FILES];
            let n = self.searched(&mut found);
            let g = Rect::new(MARGIN, y0, WIDE, n as u16 * ROW + 8);
            self.panel(f, cx, g);
            if n == 0 {
                Self::text(
                    f,
                    top,
                    g.x + 14,
                    g.y + 30,
                    cx.fonts.ui,
                    DIM,
                    b"No songs match",
                );
                return g.bottom() + 40;
            }
            for (i, &s) in found[..n].iter().enumerate() {
                let row = Rect::new(g.x, g.y + 4 + i as u16 * ROW, g.w, ROW);
                self.song_row(f, cx, row, s, Hit::Song(s), false);
            }
            return g.bottom() + 8;
        }
        // the card's playlists first (Windows Media Player's My Playlists)
        let mut y0 = y0;
        if self.npls > 0 {
            let n = usize::from(self.npls);
            let g = Rect::new(MARGIN, y0, WIDE - RAIL_W - 4, HEAD + n as u16 * ROW + 8);
            self.panel(f, cx, g);
            Self::text(
                f,
                top,
                g.x + 14,
                g.y + 24,
                cx.fonts.label,
                DIM,
                b"PLAYLISTS",
            );
            for k in 0..n {
                let row = Rect::new(g.x, g.y + 4 + HEAD + k as u16 * ROW, g.w, ROW);
                if !self.near(row) {
                    continue;
                }
                let h = Hit::Playlist(k as u8);
                self.spot_at(row, h);
                let Some(r) = self.screen(row) else { continue };
                let st = self.state(h);
                if st != KeyState::Rest {
                    kit::key(f, cx, r, st);
                }
                if r.h == row.h {
                    let name = playlist_title(self.pls[k].get());
                    kit::row_words(f, cx, r, 0, name, b"Playlist", b"", DIM);
                }
            }
            y0 = g.bottom() + 8;
        }
        let wide = WIDE - RAIL_W - 4;
        let tall = self.songs_tall();
        let g = Rect::new(MARGIN, y0, wide, tall);
        self.panel(f, cx, g);
        let mut y = g.y + 4;
        let mut k = 0;
        let n = usize::from(self.lib.n);
        while k < n {
            let (letter, end) = self.group_at(k);
            Self::text(f, top, g.x + 14, y + 20, cx.fonts.label, DIM, &[letter]);
            y += HEAD;
            for j in k..end {
                let s = self.lib.by_title[j];
                self.song_row(f, cx, Rect::new(g.x, y, g.w, ROW), s, Hit::Song(s), false);
                y += ROW;
            }
            k = end;
        }
        g.bottom() + 8
    }

    /// The opened playlist's songs (none until the card's answer).
    fn playlist_songs(&self, out: &mut [u8; FILES]) -> usize {
        if self.pls_read != Got::Yes {
            return 0;
        }
        let n = usize::from(self.pls_n);
        out[..n].copy_from_slice(&self.pls_songs[..n]);
        n
    }

    /// The songs (by title) matching the search: its words in the title,
    /// the artist, the album or the genre, case ignored; how many.
    pub(crate) fn searched(&self, out: &mut [u8; FILES]) -> usize {
        let q = &self.query[..self.query_n];
        let holds = |hay: &[u8]| {
            !q.is_empty()
                && hay.len() >= q.len()
                && hay.windows(q.len()).any(|w| w.eq_ignore_ascii_case(q))
        };
        let mut n = 0;
        for &s in &self.lib.by_title[..usize::from(self.lib.n)] {
            let x = &self.lib.songs[usize::from(s)];
            fn name(g: &[Group], k: u8) -> &[u8] {
                g.get(usize::from(k)).map_or(&b""[..], |g| g.name.get())
            }
            if holds(x.title.get())
                || holds(name(&self.lib.artists, x.artist))
                || holds(name(&self.lib.albums, x.album))
                || holds(name(&self.lib.genres, x.genre))
            {
                out[n] = s;
                n += 1;
            }
        }
        n
    }

    /// The letter of song `k` of the title order, and where its group ends.
    fn group_at(&self, k: usize) -> (u8, usize) {
        let n = usize::from(self.lib.n);
        let letter_of = |j: usize| {
            Library::letter(
                self.lib.songs[usize::from(self.lib.by_title[j])]
                    .title
                    .get(),
            )
        };
        let l = letter_of(k);
        let mut end = k;
        while end < n && letter_of(end) == l {
            end += 1;
        }
        (l, end)
    }

    /// The Songs list's height: its groups' letters and rows.
    fn songs_tall(&self) -> u16 {
        let (mut h, mut k) = (8u16, 0);
        while k < usize::from(self.lib.n) {
            let (_, end) = self.group_at(k);
            h += HEAD + (end - k) as u16 * ROW;
            k = end;
        }
        h
    }

    /// The content row where `letter`'s group starts in Songs, else the
    /// next letter's that has songs (None: none at or after it). '#'
    /// files last, as the list does.
    pub(crate) fn letter_y(&self, letter: u8) -> Option<u16> {
        let rank = |c: u8| if c == b'#' { 26 } else { c.wrapping_sub(b'A') };
        let mut y = MINI_H + 8 + 4;
        let mut k = 0;
        while k < usize::from(self.lib.n) {
            let (l, end) = self.group_at(k);
            if rank(l) >= rank(letter) {
                return Some(y);
            }
            y += HEAD + (end - k) as u16 * ROW;
            k = end;
        }
        None
    }

    /// The letters down the right edge (fixed on the screen): a tap or a
    /// drag on one jumps to its group; the ones no song is filed under
    /// dimmed.
    fn letter_rail(&mut self, f: &mut Frame, cx: &Ctx) {
        let letters = b"#ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let r = Rect::new(W - MARGIN - RAIL_W, VIEW.y, RAIL_W, VIEW.h);
        kit::panel(f, cx, r);
        let step = (r.h - 8) / letters.len() as u16;
        for (k, &c) in letters.iter().enumerate() {
            let cell = Rect::new(r.x, r.y + 4 + k as u16 * step, r.w, step);
            self.rail.add(cell, Hit::Letter(c));
            let has = self.letter_has(c);
            kit::centred(
                f,
                cell,
                cell.y + step - 4,
                cx.fonts.label,
                if has { TEXT } else { DIM },
                &[c],
            );
        }
    }

    fn letter_has(&self, c: u8) -> bool {
        self.lib.by_title[..usize::from(self.lib.n)]
            .iter()
            .any(|&s| Library::letter(self.lib.songs[usize::from(s)].title.get()) == c)
    }

    /// Albums: every album a sleeve on the wall, three across: its
    /// colors made from its name until its cover is read (R749's
    /// covers), its name and artist under it.
    fn albums_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let y0 = self.mini_player(f, cx, top);
        if self.lib.got != Got::Yes {
            return self.reading(f, cx, top, y0);
        }
        // the sleeves on one glass card, three across, their words under
        // them on the glass (readable over any wallpaper)
        let side = kit::MUSIC_ALBUM;
        let inset = 12;
        let gap = (WIDE - 2 * inset - 3 * side) / 2;
        let cell_h = side + 52;
        let n = usize::from(self.lib.na);
        let rows = n.div_ceil(3) as u16;
        let g = Rect::new(MARGIN, y0, WIDE, rows * cell_h + 2 * inset - 6);
        self.panel(f, cx, g);
        let (mut drawn, mut nd) = ([u8::MAX; 15], 0);
        for i in 0..n {
            let al = self.lib.album_order[i];
            let (col, row) = (i as u16 % 3, i as u16 / 3);
            let x = MARGIN + inset + col * (side + gap);
            let y = y0 + inset + row * cell_h;
            let cell = Rect::new(x, y, side, cell_h - 6);
            if !self.near(cell) {
                continue;
            }
            let h = Hit::Album(al);
            self.spot_at(cell, h);
            let album = self.lib.albums[usize::from(al)];
            if nd < drawn.len() {
                drawn[nd] = al;
                nd += 1;
            }
            self.sleeve(f, cx, Rect::new(x, y, side, side), al, self.state(h));
            Self::fitted(
                f,
                top,
                x + 2,
                y + side + 22,
                cx.fonts.label,
                TEXT,
                album.name.get(),
                side - 4,
            );
            let by: &[u8] = if album.other == VARIOUS {
                b"Various artists"
            } else {
                self.lib.artists[usize::from(album.other)].name.get()
            };
            Self::fitted(
                f,
                top,
                x + 2,
                y + side + 42,
                cx.fonts.label,
                DIM,
                by,
                side - 4,
            );
        }
        self.sleeves_end(cx, &drawn[..nd]);
        g.bottom() + 8
    }

    /// A made sleeve for an album with no cover read: two colors from its
    /// name (the same album, the same sleeve), its initial large, glass's
    /// sheen over its top half, the chosen one ringed.
    fn sleeve(&mut self, f: &mut Frame, cx: &Ctx, r: Rect, al: u8, st: KeyState) {
        let Some(s) = self.screen(r) else { return };
        let ring = |f: &mut Frame| {
            if st != KeyState::Rest {
                kit::key(
                    f,
                    cx,
                    Rect::new(
                        s.x.saturating_sub(3),
                        s.y.saturating_sub(3),
                        s.w + 6,
                        s.h + 6,
                    ),
                    st,
                );
            }
        };
        // the album's own cover, read from its first song (R756)
        let y = i32::from(super::VIEW.y) + i32::from(r.y) - self.list.offset();
        if let (Some(pic), Ok(y)) = (self.sleeve_pic(al), i16::try_from(y)) {
            ring(f);
            f.push(Cmd::Pic16 { x: r.x, y, pic });
            // glass's rim over its top edge
            f.push(Cmd::Tint {
                r: Rect::new(s.x, s.y, s.w, 1),
                color: 0x66FF_FFFF,
            });
            return;
        }
        self.sleeve_wanted(al);
        let name = self.lib.albums[usize::from(al)].name;
        let name = name.get();
        let h = name.iter().fold(2_166_136_261u32, |h, &c| {
            (h ^ u32::from(c)).wrapping_mul(16_777_619)
        });
        let hue = |k: u32| -> Argb {
            // one of eight deep, glassy colors
            const C: [Argb; 8] = [
                0xFF1B_3A6B,
                0xFF5A_1E3C,
                0xFF1E_5A4A,
                0xFF5C_4416,
                0xFF3D_2A6E,
                0xFF6B_2A1F,
                0xFF1F_4F6B,
                0xFF4A_5218,
            ];
            C[(k % 8) as usize]
        };
        let (a, b) = (hue(h), hue(h >> 3));
        f.push(Cmd::HGradient {
            r: s,
            left: a,
            right: b,
        });
        // the sheen and the rim
        let half = Rect::new(s.x, s.y, s.w, s.h.min(r.h / 2));
        f.push(Cmd::Tint {
            r: half,
            color: 0x1CFF_FFFF,
        });
        f.push(Cmd::Tint {
            r: Rect::new(s.x, s.y, s.w, 1),
            color: 0x66FF_FFFF,
        });
        if s.h == r.h {
            let c = Library::letter(name);
            kit::centred(f, s, s.y + s.h / 2 + 14, cx.fonts.title, 0xE6FF_FFFF, &[c]);
        }
        if st != KeyState::Rest {
            kit::key(
                f,
                cx,
                Rect::new(
                    s.x.saturating_sub(3),
                    s.y.saturating_sub(3),
                    s.w + 6,
                    s.h + 6,
                ),
                st,
            );
        }
    }

    /// Artists: every artist with their albums' and songs' count.
    fn artists_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let y = self.mini_player(f, cx, top);
        if self.lib.got != Got::Yes {
            return self.reading(f, cx, top, y);
        }
        let n = usize::from(self.lib.nr);
        let g = Rect::new(MARGIN, y, WIDE, n as u16 * ROW + 8);
        self.panel(f, cx, g);
        for i in 0..n {
            let a = self.lib.artist_order[i];
            let row = Rect::new(g.x, g.y + 4 + i as u16 * ROW, g.w, ROW);
            if !self.near(row) {
                continue;
            }
            let h = Hit::Artist(a);
            self.spot_at(row, h);
            let Some(r) = self.screen(row) else { continue };
            let st = self.state(h);
            if st != KeyState::Rest {
                kit::key(f, cx, r, st);
            }
            if r.h != row.h {
                continue;
            }
            let ar = self.lib.artists[usize::from(a)];
            let mut note = [0u8; 40];
            let (mut d, mut e) = ([0u8; 4], [0u8; 4]);
            let k = join(
                &mut note,
                &[
                    num(usize::from(ar.other), &mut d),
                    plural(ar.other, b" album, ", b" albums, "),
                    num(usize::from(ar.songs), &mut e),
                    plural(ar.songs, b" song", b" songs"),
                ],
            );
            kit::row_words(f, cx, r, 0, ar.name.get(), &note[..k], b"", DIM);
        }
        g.bottom() + 8
    }

    /// Genres: every genre with its artists' and songs' count (R763).
    fn genres_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let y = self.mini_player(f, cx, top);
        if self.lib.got != Got::Yes {
            return self.reading(f, cx, top, y);
        }
        let n = usize::from(self.lib.ng);
        let g = Rect::new(MARGIN, y, WIDE, n as u16 * ROW + 8);
        self.panel(f, cx, g);
        for i in 0..n {
            let ge = self.lib.genre_order[i];
            let row = Rect::new(g.x, g.y + 4 + i as u16 * ROW, g.w, ROW);
            if !self.near(row) {
                continue;
            }
            let h = Hit::Genre(ge);
            self.spot_at(row, h);
            let Some(r) = self.screen(row) else { continue };
            let st = self.state(h);
            if st != KeyState::Rest {
                kit::key(f, cx, r, st);
            }
            if r.h != row.h {
                continue;
            }
            let gr = self.lib.genres[usize::from(ge)];
            let mut note = [0u8; 40];
            let (mut d, mut e) = ([0u8; 4], [0u8; 4]);
            let k = join(
                &mut note,
                &[
                    num(usize::from(gr.other), &mut d),
                    plural(gr.other, b" artist, ", b" artists, "),
                    num(usize::from(gr.songs), &mut e),
                    plural(gr.songs, b" song", b" songs"),
                ],
            );
            kit::row_words(f, cx, r, 0, gr.name.get(), &note[..k], b"", DIM);
        }
        g.bottom() + 8
    }

    /// An album's or an artist's songs: Play and Shuffle, then the songs
    /// (an album's by track, numbered).
    fn detail_page(&mut self, f: &mut Frame, cx: &Ctx, d: Detail) -> u16 {
        let mut songs = [0u8; FILES];
        let n = match d {
            Detail::Album(a) => self.lib.album_songs(a, &mut songs),
            Detail::Artist(a) => self.lib.artist_songs(a, &mut songs),
            Detail::Genre(g) => self.lib.genre_songs(g, &mut songs),
            Detail::Playlist(_) => self.playlist_songs(&mut songs),
            Detail::Radio => return self.radio_page(f, cx),
        };
        let y = if let Detail::Album(a) = d {
            let side = kit::MUSIC_ALBUM;
            self.sleeve(f, cx, Rect::new(MARGIN, 0, side, side), a, KeyState::Rest);
            self.sleeves_end(cx, &[a]);
            let kw = WIDE - side - 16;
            self.word_key(
                f,
                cx,
                Rect::new(MARGIN + 148, 20, kw, 44),
                b"PLAY",
                Hit::PlayAll,
            );
            self.word_key(
                f,
                cx,
                Rect::new(MARGIN + 148, 76, kw, 44),
                b"SHUFFLE",
                Hit::ShuffleAll,
            );
            148
        } else {
            let kw = (WIDE - 8) / 2;
            self.word_key(f, cx, Rect::new(MARGIN, 0, kw, 44), b"PLAY", Hit::PlayAll);
            self.word_key(
                f,
                cx,
                Rect::new(MARGIN + kw + 8, 0, kw, 44),
                b"SHUFFLE",
                Hit::ShuffleAll,
            );
            60
        };
        let g = Rect::new(MARGIN, y, WIDE, n as u16 * ROW + 8);
        self.panel(f, cx, g);
        let album = matches!(d, Detail::Album(_));
        for (i, &s) in songs[..n].iter().enumerate() {
            let row = Rect::new(g.x, g.y + 4 + i as u16 * ROW, g.w, ROW);
            self.song_row(f, cx, row, s, Hit::Song(s), album);
        }
        g.bottom() + 8
    }

    fn reading(&self, f: &mut Frame, cx: &Ctx, top: i32, y: u16) -> u16 {
        let words: &[u8] = match self.lib.got {
            Got::Failed => b"The card's songs can't be read",
            _ => b"Reading the songs on the card",
        };
        Self::text(f, top, MARGIN + 4, y + 30, cx.fonts.ui, DIM, words);
        y + 48
    }

    /// The order a list plays in, from song `s` of it: Songs by title, an
    /// album by track, an artist album by album; each with its artist for
    /// the shuffle's spread. Sent to the OS's queue (`CARDQUEUE`).
    pub(crate) fn queue_from(&mut self, s: u8) {
        let mut songs = [0u8; FILES];
        let n = match self.detail {
            Some(Detail::Album(a)) => self.lib.album_songs(a, &mut songs),
            Some(Detail::Artist(a)) => self.lib.artist_songs(a, &mut songs),
            Some(Detail::Genre(g)) => self.lib.genre_songs(g, &mut songs),
            Some(Detail::Playlist(_)) => self.playlist_songs(&mut songs),
            Some(Detail::Radio) => 0,
            None if self.query_n > 0 => self.searched(&mut songs),
            None => {
                let n = usize::from(self.lib.n);
                songs[..n].copy_from_slice(&self.lib.by_title[..n]);
                n
            }
        };
        for (k, &x) in songs[..n].iter().enumerate() {
            let artist = self.lib.songs.get(usize::from(x)).map_or(0, |s| s.artist);
            self.qsend[k] = [x, artist];
        }
        self.qn = n as u8;
        self.want = Some(Want::Queue(s));
    }

    /// One step of a held Back or Next: the needle moved by the step's
    /// seconds, told to the player, shown at once.
    pub(crate) fn scrub_step(&mut self, ahead: bool, steps: u16) {
        let Some(p) = self.playing.as_mut() else {
            return;
        };
        let total = self
            .lib
            .songs
            .get(usize::from(p.n))
            .filter(|_| p.n < self.lib.n)
            .map_or(0, |s| u32::from(s.secs))
            .max(if p.part > 0 {
                p.secs * 1000 / u32::from(p.part)
            } else {
                0
            });
        if total == 0 {
            return;
        }
        let secs = if steps < SCRUB_SLOW_STEPS {
            SCRUB_SLOW_SECS
        } else {
            SCRUB_FAST_SECS
        };
        let delta = (secs * 1000 / total).max(1) as u16;
        let part = if ahead {
            p.part.saturating_add(delta).min(999)
        } else {
            p.part.saturating_sub(delta)
        };
        p.part = part;
        p.secs = total * u32::from(part) / 1000;
        self.want = Some(Want::Seek(part));
    }

    /// The app's own targets acted on (the rest are the page's).
    pub(crate) fn app_act(&mut self, h: Hit, ms: u32) -> Option<super::Reply> {
        use super::Reply;
        Some(match h {
            Hit::Tab(k) => {
                if let Some(&t) = TABS.get(usize::from(k)) {
                    self.app_tab(t);
                }
                Reply::Redraw
            }
            Hit::Song(s) => {
                self.queue_from(s);
                Reply::Redraw
            }
            Hit::Queue(s) => {
                self.want = Some(Want::Song(s));
                Reply::Redraw
            }
            Hit::Album(a) => {
                self.detail = Some(Detail::Album(a));
                self.list.top();
                self.fsel = None;
                Reply::Redraw
            }
            Hit::Artist(a) => {
                self.detail = Some(Detail::Artist(a));
                self.list.top();
                self.fsel = None;
                Reply::Redraw
            }
            Hit::Search => {
                self.searching = true;
                Reply::Redraw
            }
            // R763's Open URL: the line typed again, a kept station
            // played, the station card's pause and stop
            Hit::Url => {
                self.typing_url = true;
                Reply::Redraw
            }
            Hit::Station(k) => {
                self.url = self.stations[usize::from(k) % super::STATIONS];
                self.play_url();
                Reply::Redraw
            }
            Hit::Radio(0) => {
                self.want = Some(Want::Pause);
                Reply::Redraw
            }
            Hit::Radio(_) => {
                self.want = Some(Want::Stop);
                Reply::Redraw
            }
            Hit::Genre(g) => {
                self.detail = Some(Detail::Genre(g));
                self.list.top();
                self.fsel = None;
                Reply::Redraw
            }
            Hit::Playlist(k) => {
                self.detail = Some(Detail::Playlist(k));
                self.pls_for = Some(k);
                self.pls_read = Got::No;
                self.pls_n = 0;
                self.list.top();
                self.fsel = None;
                Reply::Redraw
            }
            Hit::PlayAll | Hit::ShuffleAll => {
                let mut songs = [0u8; FILES];
                let n = match self.detail {
                    Some(Detail::Album(a)) => self.lib.album_songs(a, &mut songs),
                    Some(Detail::Artist(a)) => self.lib.artist_songs(a, &mut songs),
                    Some(Detail::Genre(g)) => self.lib.genre_songs(g, &mut songs),
                    Some(Detail::Playlist(_)) => self.playlist_songs(&mut songs),
                    Some(Detail::Radio) | None => 0,
                };
                if n == 0 {
                    return Some(Reply::Nothing);
                }
                if h == Hit::ShuffleAll && !self.modes.0 {
                    self.modes.0 = true;
                    self.after_queue = Some(Want::Shuffle(true));
                } else if h == Hit::PlayAll && self.modes.0 {
                    self.modes.0 = false;
                    self.after_queue = Some(Want::Shuffle(false));
                }
                // shuffled, any song may lead: the OS's queue is shuffled
                // from the first, which the shuffle keeps first
                self.queue_from(songs[0]);
                Reply::Redraw
            }
            Hit::Shuffle => {
                self.modes.0 = !self.modes.0;
                self.want = Some(Want::Shuffle(self.modes.0));
                Reply::Redraw
            }
            Hit::Repeat => {
                self.modes.1 = (self.modes.1 + 1) % 3;
                self.want = Some(Want::Repeat(self.modes.1));
                Reply::Redraw
            }
            Hit::Letter(c) => {
                if let Some(y) = self.letter_y(c) {
                    self.list
                        .show(i32::from(y), i32::from(VIEW.h), i32::from(VIEW.h));
                }
                Reply::Redraw
            }
            Hit::Seek => Reply::Nothing,
            // From the page: the Music app's own program, opened by the
            // shell in depth (R763: an app opens the same from anywhere)
            Hit::Full if !self.alone() => Reply::Open(super::Place::App(rp_app::system::MUSIC)),
            Hit::Full => {
                self.open_app(ms);
                Reply::Animate
            }
            Hit::Menu => {
                // a song row in the D-pad's focus: the menu is its (R763)
                self.mtarget = self
                    .fsel
                    .filter(|h| matches!(h, Hit::Song(_) | Hit::Queue(_)));
                self.menu.open();
                Reply::Redraw
            }
            _ => return None,
        })
    }

    /// The seek bar's part at screen x (thousandths).
    pub(crate) fn seek_part(&self, x: u16) -> u16 {
        let g = super::seek_groove();
        (u32::from(x.saturating_sub(g.x).min(g.w)) * 1000 / u32::from(g.w.max(1))) as u16
    }

    /// Whether the D-pad's left and right step the needle (the seek bar
    /// focused) or a letter (Songs).
    pub(crate) fn app_side_key(&mut self, right: bool) -> bool {
        // the volume a step at a time (R764): 4 of the codec's 1 dB steps
        if self.fsel == Some(Hit::Volume) {
            let v = self.volume.unwrap_or(0);
            self.set_volume(if right {
                v.saturating_add(4).min(100)
            } else {
                v.saturating_sub(4)
            });
            return true;
        }
        if self.fsel == Some(Hit::Seek) {
            if let Some(p) = self.playing {
                let part = if right {
                    p.part.saturating_add(50).min(999)
                } else {
                    p.part.saturating_sub(50)
                };
                self.want = Some(Want::Seek(part));
            }
            return true;
        }
        // a letter at a time from a song (or nothing focused); from the
        // mini player's keys the D-pad moves between them
        if self.app() == Some(Tab::Songs)
            && self.detail.is_none()
            && self.lib.got == Got::Yes
            && matches!(self.fsel, None | Some(Hit::Song(_)))
        {
            // the letter of the row in view's top, then the one beside it
            let off = self.list.offset().max(0) as u16;
            let letters = b"#ABCDEFGHIJKLMNOPQRSTUVWXYZ";
            let have: [bool; 27] = core::array::from_fn(|k| self.letter_has(letters[k]));
            let here = letters
                .iter()
                .enumerate()
                .filter(|&(k, &c)| have[k] && self.letter_y(c).is_some_and(|y| y <= off + 4))
                .map(|(k, _)| k)
                .max_by_key(|&k| self.letter_y(letters[k]).unwrap_or(0));
            let next = match (here, right) {
                (Some(k), true) => (k + 1..27).find(|&j| have[j]),
                (Some(k), false) => (0..k).rev().find(|&j| have[j]),
                (None, true) => (0..27).find(|&j| have[j]),
                (None, false) => None,
            };
            if let Some(y) = next.and_then(|j| self.letter_y(letters[j])) {
                self.list
                    .show(i32::from(y), i32::from(VIEW.h), i32::from(VIEW.h));
                self.fsel = None;
                return true;
            }
        }
        false
    }
}

fn plural(n: u8, one: &'static [u8], many: &'static [u8]) -> &'static [u8] {
    if n == 1 { one } else { many }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::boxed::Box;

    const BODY: &[u8] = b"0|The Village|Fixture Band|Low Life|4|277\n\
1|Age of Consent|Fixture Band|Low Life|1|316\n\
2|99 Red|Other Act|Mixed|0|200\n\
3|Elegia|Fixture Band|Low Life|2|295\n\
4|Bizarre|The Cure||0|0\n\
5|Angel|Other Act|Low Life|3|10\n";

    #[test]
    fn the_library_groups_and_files_songs_as_a_person_reads_them() {
        let mut m = Box::new(core::mem::MaybeUninit::<Library>::uninit());
        let l = Library::make(&mut m);
        l.take(BODY);
        assert_eq!((l.got, l.n, l.na, l.nr), (Got::Yes, 6, 3, 3));
        // by title: "The Village" under V, numbers last
        let titles: std::vec::Vec<_> = l.by_title[..6]
            .iter()
            .map(|&s| {
                std::string::String::from_utf8_lossy(l.songs[usize::from(s)].title.get())
                    .into_owned()
            })
            .collect();
        assert_eq!(
            titles,
            [
                "Age of Consent",
                "Angel",
                "Bizarre",
                "Elegia",
                "The Village",
                "99 Red"
            ]
        );
        // an album by track, the unnumbered last; two artists: various
        let mut out = [0u8; FILES];
        let low = l.songs[0].album;
        let n = l.album_songs(low, &mut out);
        assert_eq!(&out[..n], &[1, 3, 5, 0]);
        assert_eq!(l.albums[usize::from(low)].other, VARIOUS);
        // an empty album named as unknown; "The Cure" filed under C
        assert_eq!(
            l.albums[usize::from(l.songs[4].album)].name.get(),
            b"Unknown album"
        );
        let names: std::vec::Vec<_> = l.artist_order[..3]
            .iter()
            .map(|&a| l.artists[usize::from(a)].name.get().to_vec())
            .collect();
        assert_eq!(
            names,
            [
                b"The Cure".to_vec(),
                b"Fixture Band".to_vec(),
                b"Other Act".to_vec()
            ]
        );
        // an artist's songs album by album (Low Life, then Mixed)
        let other = l.songs[2].artist;
        let n = l.artist_songs(other, &mut out);
        assert_eq!(&out[..n], &[5, 2]);
        assert_eq!(Library::letter(b"the Cure"), b'C');
        assert_eq!(Library::letter(b"99 Red"), b'#');
    }

    #[test]
    fn the_library_fills_a_page_at_a_time() {
        let mut m = Box::new(core::mem::MaybeUninit::<Library>::uninit());
        let l = Library::make(&mut m);
        l.add(0, b"0|B|X|Al|1|1\n1|A|Y|Al|2|1\n+2\n");
        assert_eq!((l.n, l.next, l.got), (2, 2, Got::Yes));
        l.add(2, b"2|C|X|Other|1|1\n");
        assert_eq!((l.n, l.next, l.na, l.nr), (3, 0, 2, 2));
        assert_eq!(&l.by_title[..3], &[1, 0, 2]);
        // X has two albums, counted once each
        assert_eq!(l.artists[usize::from(l.songs[0].artist)].other, 1);
        // read again from the start: begun afresh
        l.add(0, b"0|Z|X|Al|1|1\n");
        assert_eq!((l.n, l.na), (1, 1));
    }

    #[test]
    fn a_damaged_answer_keeps_what_it_can() {
        let mut m = Box::new(core::mem::MaybeUninit::<Library>::uninit());
        let l = Library::make(&mut m);
        l.take(b"0|One|A|B|1|60\nnot a line\n1|Two|A|B\n9|Skipped|A|B|1|1\n");
        // a line short of its numbers is still a song; one out of order isn't
        assert_eq!(l.n, 2);
        assert_eq!(l.songs[1].secs, 0);
    }
}

/// The menu's actions on every screen of the Music app as its own program
/// (R763; docs/design/music-wm-parity.md: Windows Media Player's Stop,
/// Update Library and Properties, as the apps' menu's rows).
const ACTIONS: [rp_app::menu::Action<'static>; 6] = [
    rp_app::menu::Action::new(b"Stop", b"the song ended, back to its start"),
    rp_app::menu::Action::new(b"Read the card again", b"songs added since"),
    rp_app::menu::Action::new(b"Song details", b"its tags and length"),
    rp_app::menu::Action::new(b"Clear the queue", b"every song after this one"),
    rp_app::menu::Action::new(
        b"Save queue as playlist",
        b"kept on the card, for any player",
    ),
    rp_app::menu::Action::new(b"Open URL", b"an internet radio station"),
];

/// The menu over a playlist's own list: its last action deletes it.
const PLAYLIST_ACTIONS: [rp_app::menu::Action<'static>; 5] = [
    ACTIONS[0],
    ACTIONS[1],
    ACTIONS[2],
    ACTIONS[3],
    rp_app::menu::Action::new(b"Delete this playlist", b"the songs stay on the card"),
];

/// A held song row's menu (R763: Windows Media Player's Queue Up, and
/// today's players' Play next beside it).
const SONG_ACTIONS: [rp_app::menu::Action<'static>; 5] = [
    rp_app::menu::Action::new(b"Play", b"this song now"),
    rp_app::menu::Action::new(b"Play next", b"after the song playing"),
    rp_app::menu::Action::new(b"Add to queue", b"at the queue's end"),
    rp_app::menu::Action::new(b"Song details", b"its tags and length"),
    rp_app::menu::Action::new(b"Delete from card", b"asked first"),
];

/// The delete's confirm panel and its keys (Delete right, Cancel left).
const CONFIRM: Rect = Rect::new(MARGIN, 200, WIDE, 190);

/// The confirm's key: Delete (`yes`) or Cancel.
pub(crate) fn confirm_key(yes: bool) -> Rect {
    let w = (CONFIRM.w - 36) / 2;
    Rect::new(
        if yes {
            CONFIRM.x + 24 + w
        } else {
            CONFIRM.x + 12
        },
        CONFIRM.bottom() - 64,
        w,
        48,
    )
}

/// A held row of Up Next's menu.
const QUEUE_ACTIONS: [rp_app::menu::Action<'static>; 6] = [
    rp_app::menu::Action::new(b"Play", b"this song now"),
    rp_app::menu::Action::new(b"Play next", b"after the song playing"),
    rp_app::menu::Action::new(b"Remove from queue", b"the song stays on the card"),
    rp_app::menu::Action::new(b"Song details", b"its tags and length"),
    rp_app::menu::Action::new(b"Move up", b"one place earlier"),
    rp_app::menu::Action::new(b"Move down", b"one place later"),
];

/// A playlist's name as shown: its file's, without the extension.
fn playlist_title(name: &[u8]) -> &[u8] {
    name.iter()
        .rposition(|&c| c == b'.')
        .map_or(name, |at| &name[..at])
}

/// The songs a library keeps ratings for (5 bytes each in the store).
pub(crate) const RATED: usize = 128;

fn x_in(r: Rect, x: u16, y: u16) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// A held Back or Next's step (ms), and the song it moves: 5 s a step for
/// the first 2 s held, 20 s after (R763: Windows Media Player's fast
/// forward ran at one speed; today's players speed up the longer it is
/// held, so a long song is crossed in seconds and a near spot found).
pub(crate) const SCRUB_MS: u32 = 250;
const SCRUB_SLOW_SECS: u32 = 5;
const SCRUB_FAST_SECS: u32 = 20;
const SCRUB_SLOW_STEPS: u16 = 8;

/// How long a row is held for its menu (ms): Windows Mobile's tap-and-hold
/// drew a ring of dots for about a second; today's phones open at about
/// half that, which a stylus's steady tip allows too.
pub(crate) const HOLD_MS: u32 = 500;

/// The Music app's Settings (R763, one layout as every app's): the first
/// two kept in its settings file, Shuffle and Repeat the OS queue's own.
pub const SETTINGS: [rp_app::menu::Setting; 11] = [
    rp_app::menu::Setting {
        section: b"PLAYING",
        word: b"Time shown",
        options: &[b"Played", b"Left"],
        tone: false,
    },
    rp_app::menu::Setting {
        section: b"PLAYING",
        word: b"Opens on",
        options: &[b"Now Playing", b"Songs", b"Albums", b"Artists", b"Genres"],
        tone: false,
    },
    rp_app::menu::Setting {
        section: b"ORDER",
        word: b"Shuffle",
        options: &[b"Off", b"On"],
        tone: false,
    },
    rp_app::menu::Setting {
        section: b"ORDER",
        word: b"Repeat",
        options: &[b"Off", b"All songs", b"One song"],
        tone: false,
    },
    // R763: past Windows Mobile, which had none; the OS's player keeps
    // it, so it stops the music with the app closed, the last 20 s faded
    rp_app::menu::Setting {
        section: b"SLEEP",
        word: b"Sleep timer",
        options: &[
            b"Off", b"15 min", b"30 min", b"45 min", b"1 hour", b"2 hours",
        ],
        tone: false,
    },
    // R763: Windows Media Player's Buttons; the OS reads them as a button
    // is pressed, so they work from any screen while a song is loaded
    rp_app::menu::Setting {
        section: b"BUTTONS WHILE MUSIC PLAYS",
        word: b"Calendar button",
        options: &BUTTON_JOBS,
        tone: false,
    },
    rp_app::menu::Setting {
        section: b"BUTTONS WHILE MUSIC PLAYS",
        word: b"Contacts button",
        options: &BUTTON_JOBS,
        tone: false,
    },
    rp_app::menu::Setting {
        section: b"BUTTONS WHILE MUSIC PLAYS",
        word: b"Record button",
        options: &BUTTON_JOBS,
        tone: false,
    },
    // R763: ReplayGain (Windows Mobile had none): the songs' own tags
    // bring every song to one loudness, the peak never clipped
    rp_app::menu::Setting {
        section: b"SOUND",
        word: b"Volume leveling",
        options: &[b"By song", b"By album", b"Off"],
        tone: false,
    },
    // Windows Mobile's player had no equalizer; curves computed offline,
    // none able to clip
    rp_app::menu::Setting {
        section: b"SOUND",
        word: b"Equalizer",
        options: &[b"Off", b"Bass", b"Treble", b"Vocal"],
        tone: false,
    },
    // the X51v's own speaker only (never the headphones or a headset):
    // its small cone spared the deep bass it cannot make, its range lifted
    rp_app::menu::Setting {
        section: b"SOUND",
        word: b"Speaker tuning",
        options: &[b"Off", b"On"],
        tone: false,
    },
];
/// A program button's jobs while music plays (the OS's loop reads the
/// same numbers: 0 its app, then pause, next, back, stop).
const BUTTON_JOBS: [&[u8]; 5] = [
    b"Its app",
    b"Play/Pause",
    b"Next song",
    b"Last song",
    b"Stop",
];
/// The sleep timer's choices in minutes.
const SLEEP_MINS: [u16; 6] = [0, 15, 30, 45, 60, 120];
/// [`SETTINGS`]' places.
const SET_TIME: usize = 0;
const SET_OPENS: usize = 1;
const SET_SHUFFLE: usize = 2;
const SET_REPEAT: usize = 3;
const SET_SLEEP: usize = 4;
const SET_LEVEL: usize = 8;
const SET_EQ: usize = 9;
const SET_TUNE: usize = 10;

impl Pages {
    /// The player's sound settings as [`Want::Sound`]'s one number.
    fn sound(&self) -> u8 {
        let p = &self.mprefs;
        p[SET_LEVEL].min(2) + 3 * (p[SET_EQ].min(3) + 4 * p[SET_TUNE].min(1))
    }
}

impl Pages {
    /// Whether the time shown is the time left (the Music app's Settings).
    pub(crate) fn time_left(&self) -> bool {
        self.alone() && self.mprefs[SET_TIME] == 1
    }

    /// The Music app as its own program drawn (R763): a menu page, or the
    /// app with the menu's key and sheet over it. Always drawn here.
    pub(crate) fn music_alone_draw(&mut self, f: &mut Frame, cx: &Ctx) -> bool {
        use rp_app::menu::{self, Pick};
        if !self.mprefs_read {
            self.mprefs_read = true;
            if menu::load(cx, b"Music", &mut self.mprefs) {
                let t = usize::from(self.mprefs[SET_OPENS]).min(TABS.len() - 1);
                self.app = Some(TABS[t]);
                // the player starts by song after a restart: told once
                if self.sound() != 0 {
                    self.after_queue = Some(Want::Sound(self.sound()));
                }
            }
        }
        (self.mprefs[SET_SHUFFLE], self.mprefs[SET_REPEAT]) =
            (u8::from(self.modes.0), self.modes.1.min(2));
        // the sleep timer as the player has it: Off once it has run out
        if self.sleep.is_none() || self.mprefs[SET_SLEEP] == 0 {
            self.mprefs[SET_SLEEP] = match self.sleep {
                None => 0,
                Some(m) => SLEEP_MINS.iter().position(|&c| c >= m).unwrap_or(5) as u8,
            };
        }
        let tint = kit::tint::NOTES;
        match self.mpage {
            Some(Pick::About) => {
                menu::about(
                    f,
                    cx,
                    b"Music",
                    tint,
                    &[
                        b"Music, version 3 (music-wm-parity.md)",
                        b"Plays MP3, M4A (AAC), FLAC, OGG, OPUS and WAV",
                        b"The queue is the system's: songs play on with the app closed",
                    ],
                );
                return true;
            }
            Some(Pick::Settings) => {
                menu::settings_page_in(
                    f,
                    cx,
                    b"Music",
                    tint,
                    &SETTINGS,
                    &self.mprefs,
                    self.mfocus,
                    &mut self.mrows,
                    &mut self.mscroll,
                );
                return true;
            }
            Some(Pick::Action(_)) => {
                self.details_page(f, cx);
                return true;
            }
            None => {}
        }
        self.app = self.app().or(Some(Tab::Now));
        self.tall = self.app_draw(f, cx);
        self.list.fit(self.tall, VIEW.h);
        self.dots.add(menu::MORE, Hit::Menu);
        self.focus_ring(f);
        if let Some(s) = self.confirm_del {
            // the delete asked: the song's title, Cancel and Delete
            f.push(Cmd::Tint {
                r: Rect::new(0, kit::BAND_TOP, W, 640 - kit::BAND_TOP),
                color: 0x6000_0000,
            });
            kit::panel(f, cx, CONFIRM);
            kit::text(
                f,
                CONFIRM.x + 16,
                CONFIRM.y + 30,
                cx.fonts.label,
                DIM,
                b"DELETE FROM THE SD CARD",
            );
            let title = self
                .lib
                .songs
                .get(usize::from(s))
                .map_or(&b""[..], |x| x.title.get());
            kit::fitted(
                f,
                CONFIRM.x + 16,
                CONFIRM.y + 66,
                cx.fonts.ui,
                kit::TEXT,
                title,
                CONFIRM.w - 32,
            );
            kit::text(
                f,
                CONFIRM.x + 16,
                CONFIRM.y + 96,
                cx.fonts.ui,
                DIM,
                b"The file is removed for good.",
            );
            for yes in [false, true] {
                let r = confirm_key(yes);
                kit::key(f, cx, r, KeyState::Rest);
                kit::centred(
                    f,
                    r,
                    r.y + 31,
                    cx.fonts.ui,
                    kit::TEXT,
                    if yes { b"DELETE" } else { b"CANCEL" },
                );
            }
        }
        if self.naming {
            // the playlist's name, over the list's top, above the keyboard
            let r = Rect::new(MARGIN, VIEW.y + 8, WIDE, 76);
            kit::panel(f, cx, r);
            kit::text(
                f,
                r.x + 14,
                r.y + 24,
                cx.fonts.label,
                DIM,
                b"SAVE QUEUE AS PLAYLIST",
            );
            let mut shown = [0u8; 32];
            let k = super::join(&mut shown, &[&self.pl_name[..self.pl_name_n], b"_"]);
            kit::text(
                f,
                r.x + 14,
                r.y + 58,
                cx.fonts.ui,
                kit::painted(cx, super::FOCUS),
                &shown[..k],
            );
        }
        self.menu.key(f, cx);
        let actions: &[rp_app::menu::Action] = match self.mtarget {
            Some(Hit::Song(_)) => &SONG_ACTIONS,
            Some(Hit::Queue(_)) => &QUEUE_ACTIONS,
            _ if matches!(self.detail, Some(Detail::Playlist(_))) => &PLAYLIST_ACTIONS,
            _ => &ACTIONS,
        };
        self.menu.draw(f, cx, actions, b"Music");
        true
    }

    /// A song's rating key: its title and length hashed (FNV-1a), never 0.
    fn rating_key(&self, s: u8) -> Option<u32> {
        let x = self
            .lib
            .songs
            .get(usize::from(s))
            .filter(|_| s < self.lib.n)?;
        let mut h: u32 = 0x811C_9DC5;
        for &b in x.title.get().iter().chain(&x.secs.to_le_bytes()) {
            h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
        Some(h.max(1))
    }

    /// Song `s`'s stars (0: not rated).
    pub(crate) fn rating(&self, s: u8) -> u8 {
        let Some(k) = self.rating_key(s) else {
            return 0;
        };
        self.ratings.iter().find(|r| r.0 == k).map_or(0, |r| r.1)
    }

    /// Song `s` rated `stars` (0 clears it), kept in the store at once.
    pub(crate) fn rate(&mut self, s: u8, stars: u8, cx: &Ctx) {
        let Some(k) = self.rating_key(s) else { return };
        let stars = stars.min(5);
        let slot = self
            .ratings
            .iter()
            .position(|r| r.0 == k)
            .or_else(|| self.ratings.iter().position(|r| r.0 == 0));
        let Some(i) = slot else { return };
        self.ratings[i] = if stars == 0 { (0, 0) } else { (k, stars) };
        let mut b = [0u8; RATED * 5];
        for (i, r) in self.ratings.iter().enumerate() {
            b[i * 5..i * 5 + 4].copy_from_slice(&r.0.to_le_bytes());
            b[i * 5 + 4] = r.1;
        }
        let _ = rp_app::menu::save(cx, b"Music ratings", &b);
    }

    /// The ratings read from the store once.
    pub(crate) fn read_ratings(&mut self, cx: &Ctx) {
        if self.ratings_read {
            return;
        }
        self.ratings_read = true;
        let mut b = [0u8; RATED * 5];
        if rp_app::menu::load(cx, b"Music ratings", &mut b) {
            for (i, r) in self.ratings.iter_mut().enumerate() {
                let k = u32::from_le_bytes([b[i * 5], b[i * 5 + 1], b[i * 5 + 2], b[i * 5 + 3]]);
                *r = (k, b[i * 5 + 4].min(5));
            }
        }
    }

    /// The playing song's details (the menu's Song details: Windows Media
    /// Player's Properties), on the Settings page's layout.
    fn details_page(&mut self, f: &mut Frame, cx: &Ctx) {
        self.read_ratings(cx);
        self.rating_row = None;
        let tint = kit::tint::NOTES;
        let mut y = rp_app::menu::settings_title(f, cx, b"Song details", tint);
        y = rp_app::menu::setting_section(f, cx, y, b"THE SONG", tint);
        let held = match self.mtarget {
            Some(Hit::Song(s) | Hit::Queue(s)) => Some(s),
            _ => None,
        };
        let Some(n) = held.or(self.playing.map(|p| p.n)) else {
            let _ = rp_app::menu::setting_row(f, cx, y, b"Nothing is playing", b"", false);
            return;
        };
        let said = (self.song.n == Some(n)).then_some(&self.song);
        let lib = self
            .lib
            .songs
            .get(usize::from(n))
            .filter(|_| n < self.lib.n);
        let mut time = [0u8; 12];
        let tn = lib.map_or(0, |s| clock_of(u32::from(s.secs), &mut time));
        let mut tb = [0u8; 4];
        let track: &[u8] = match lib.map(|s| s.track).filter(|&t| t > 0) {
            Some(t) => num(usize::from(t), &mut tb),
            None => b"",
        };
        let cover: &[u8] = match said.map(|s| s.kind) {
            Some(b'J' | b'P') => b"In the file",
            _ => b"None",
        };
        // the player's words for the song playing, else the library's
        fn group(g: &[Group], k: Option<u8>) -> &[u8] {
            k.and_then(|k| g.get(usize::from(k)))
                .map_or(&b""[..], |x| x.name.get())
        }
        let rows: [(&[u8], &[u8]); 6] = [
            (
                b"Title",
                said.map_or(lib.map_or(&b""[..], |s| s.title.get()), |s| s.title.get()),
            ),
            (
                b"Artist",
                said.map_or(group(&self.lib.artists, lib.map(|s| s.artist)), |s| {
                    s.artist.get()
                }),
            ),
            (
                b"Album",
                said.map_or(group(&self.lib.albums, lib.map(|s| s.album)), |s| {
                    s.album.get()
                }),
            ),
            (b"Track", track),
            (b"Length", &time[..tn]),
            (b"Cover", cover),
        ];
        for (word, value) in rows {
            let value = if value.is_empty() { &b"-"[..] } else { value };
            let _ = rp_app::menu::setting_row(f, cx, y, word, value, false);
            y += rp_app::menu::ROW_STEP;
        }
        // its rating: a tap (or Enter) steps it, 5 back to none
        let stars: &[u8] = match self.rating(n) {
            0 => b"Not rated",
            1 => b"1 star",
            2 => b"2 stars",
            3 => b"3 stars",
            4 => b"4 stars",
            _ => b"5 stars",
        };
        let r = rp_app::menu::setting_row(f, cx, y, b"Rating", stars, true);
        self.rating_row = Some((r, n));
    }

    /// The Music app as its own program's events before the app's own
    /// (R763): a menu page's, the menu's; `None` leaves the event to the
    /// app.
    pub(crate) fn music_alone_event(&mut self, e: Event, cx: &Ctx) -> Option<super::Reply> {
        use super::Reply;
        use rp_app::menu::{Answer, Pick};
        if let Some(page) = self.mpage {
            return Some(self.menu_page_event(page, e, cx));
        }
        // the hold that opened the menu lifts: the menu stays
        if self.held_open {
            match e {
                Event::PenUp { .. } => {
                    self.held_open = false;
                    return Some(Reply::Nothing);
                }
                Event::PenMove { .. } => return Some(Reply::Nothing),
                _ => self.held_open = false,
            }
        }
        let target = match self.mtarget {
            Some(Hit::Song(s)) => Some((s, false)),
            Some(Hit::Queue(s)) => Some((s, true)),
            _ => None,
        };
        let answer = self.menu.event(e);
        if !self.menu.is_open() && !matches!(answer, Answer::Picked(_)) && answer != Answer::Not {
            self.mtarget = None;
        }
        if let (Some((s, queued)), Answer::Picked(Pick::Action(k))) = (target, answer) {
            let artist = self.lib.songs.get(usize::from(s)).map_or(0, |x| x.artist);
            match k {
                0 if queued => self.want = Some(Want::Song(s)),
                0 => self.queue_from(s),
                1 => self.want = Some(Want::After(s, artist)),
                2 if queued => self.want = Some(Want::Drop(s)),
                2 => self.want = Some(Want::Add(s, artist)),
                4 | 5 if queued => self.want = Some(Want::Shift(s, k == 4)),
                4 => {
                    // asked first: the file goes from the card for good
                    self.confirm_del = Some(s);
                    self.mtarget = None;
                    return Some(Reply::Redraw);
                }
                _ => {
                    // its details (the target kept for the page)
                    self.mpage = Some(Pick::Action(2));
                    self.mfocus = None;
                    return Some(Reply::Redraw);
                }
            }
            self.mtarget = None;
            // the queue as the player now has it
            self.asked_player = false;
            return Some(Reply::Redraw);
        }
        match answer {
            Answer::Not => None,
            Answer::Nothing => Some(Reply::Nothing),
            Answer::Redraw => Some(Reply::Redraw),
            Answer::Picked(Pick::Action(3)) => {
                self.want = Some(Want::Clear);
                self.asked_player = false;
                Some(Reply::Redraw)
            }
            Answer::Picked(Pick::Action(0)) => {
                // stopped is back at the start: nothing to resume
                self.resume = None;
                self.want = Some(Want::Stop);
                Some(Reply::Redraw)
            }
            Answer::Picked(Pick::Action(1)) => {
                // the card walked again from its first song
                self.lib.got = Got::No;
                self.pls_got = Got::No;
                Some(Reply::Redraw)
            }
            Answer::Picked(Pick::Action(5)) => {
                self.read_stations(cx);
                self.detail = Some(Detail::Radio);
                self.typing_url = true;
                self.list.top();
                self.fsel = None;
                Some(Reply::Redraw)
            }
            Answer::Picked(Pick::Action(4)) => {
                if let Some(Detail::Playlist(k)) = self.detail {
                    // taken away, back to Songs
                    self.pls_drop = Some(k);
                    self.detail = None;
                    self.pls_for = None;
                } else {
                    // a name typed for the queue, "Playlist n" to start
                    self.naming = true;
                    let mut d = [0u8; 4];
                    let k = super::join(
                        &mut self.pl_name,
                        &[b"Playlist ", num(usize::from(self.npls) + 1, &mut d)],
                    );
                    self.pl_name_n = k;
                }
                Some(Reply::Redraw)
            }
            Answer::Picked(p) => {
                self.mpage = Some(p);
                self.mscroll.top();
                self.mfocus = None;
                Some(Reply::Redraw)
            }
        }
    }

    /// A menu page's events: Back to the app; on Settings a row's tap (or
    /// the D-pad's) steps it, kept at once; Shuffle and Repeat told to the
    /// OS's queue.
    /// Straight to the Music app's Settings page (Settings > YOUR APPS,
    /// `rp_app::INTENT_SETTINGS`: One Settings, R586; full-screen-apps.md
    /// F6), Back leaving it for the app as from its own menu.
    pub fn show_settings(&mut self) {
        self.mpage = Some(rp_app::menu::Pick::Settings);
    }

    fn menu_page_event(&mut self, page: rp_app::menu::Pick, e: Event, cx: &Ctx) -> super::Reply {
        use super::Reply;
        let on_settings = page == rp_app::menu::Pick::Settings;
        let n = SETTINGS.len();
        let tap = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.mpage = None;
                return Reply::Redraw;
            }
            // Song details: its Rating row steps the stars (R763)
            Event::PenUp { .. } | Event::Key(Key::Enter)
                if !on_settings && self.rating_row.is_some() =>
            {
                let (r, s) = self.rating_row.unwrap_or((Rect::new(0, 0, 0, 0), 0));
                let inside = match e {
                    Event::PenUp { x, y } => x_in(r, x, y),
                    _ => true,
                };
                if inside {
                    let next = (self.rating(s) + 1) % 6;
                    self.rate(s, next, cx);
                    return Reply::Redraw;
                }
                return Reply::Nothing;
            }
            // the list's own: a drag scrolls it, a tap is a row's
            Event::PenDown { .. } | Event::PenMove { .. } | Event::PenUp { .. } | Event::Tick
                if on_settings =>
            {
                match rp_app::menu::settings_scroll(&mut self.mscroll, e, cx.ms) {
                    Some(Some(p)) => Some(p),
                    Some(None) if self.mscroll.moving() => return Reply::Animate,
                    Some(None) => return Reply::Redraw,
                    None => return Reply::Nothing,
                }
            }
            Event::Key(Key::Enter) if on_settings => self
                .mfocus
                .map(|k| (self.mrows[k].x + 4, self.mrows[k].y + 4)),
            Event::Key(Key::Down) if on_settings => {
                self.mfocus = Some(self.mfocus.map_or(0, |k| (k + 1).min(n - 1)));
                return Reply::Redraw;
            }
            Event::Key(Key::Up) if on_settings => {
                self.mfocus = Some(self.mfocus.map_or(0, |k| k.saturating_sub(1)));
                return Reply::Redraw;
            }
            _ => None,
        };
        let Some((x, y)) = tap else {
            return Reply::Nothing;
        };
        let Some(k) = rp_app::menu::settings_tap(&SETTINGS, &mut self.mprefs, &self.mrows, x, y)
        else {
            return Reply::Nothing;
        };
        match k {
            SET_SHUFFLE => {
                self.modes.0 = self.mprefs[SET_SHUFFLE] == 1;
                self.want = Some(Want::Shuffle(self.modes.0));
            }
            SET_REPEAT => {
                self.modes.1 = self.mprefs[SET_REPEAT];
                self.want = Some(Want::Repeat(self.modes.1));
            }
            SET_SLEEP => {
                let m = SLEEP_MINS[usize::from(self.mprefs[SET_SLEEP]).min(5)];
                self.sleep = (m > 0).then_some(m);
                self.want = Some(Want::Sleep(m));
            }
            SET_LEVEL | SET_EQ | SET_TUNE => self.want = Some(Want::Sound(self.sound())),
            _ => {}
        }
        let _ = rp_app::menu::save(cx, b"Music", &self.mprefs);
        Reply::Redraw
    }
}

/// A genre as the file said it, made a name (R763): ID3's numbers, "17"
/// or "(17)" or "(17)Rock", named from ID3's list (Winamp's extension
/// included); "RX" and "CR" as ID3 2.3 says; nothing is "Unknown genre".
/// The resident shell passes the words through, so the 148 names live here,
/// in the app loaded only when opened.
fn genre_name<'a>(said: &'a [u8], out: &'a mut [u8; 40]) -> &'a [u8] {
    let said = said.split(|&c| c == 0).next().unwrap_or(b"");
    let trim = |b: &'a [u8]| {
        let s = b.iter().position(|c| *c != b' ').unwrap_or(b.len());
        let e = b.iter().rposition(|c| *c != b' ').map_or(s, |e| e + 1);
        &b[s..e.max(s)]
    };
    let said = trim(said);
    let (num, rest): (&[u8], &[u8]) = match said.strip_prefix(b"(") {
        Some(r) => match r.iter().position(|&c| c == b')') {
            Some(k) => (&r[..k], trim(&r[k + 1..])),
            None => (r, b""),
        },
        None if !said.is_empty() && said.iter().all(u8::is_ascii_digit) => (said, b""),
        None => (b"", said),
    };
    if !rest.is_empty() {
        let k = rest.len().min(40);
        out[..k].copy_from_slice(&rest[..k]);
        return &out[..k];
    }
    let name: &[u8] = match num {
        b"RX" => b"Remix",
        b"CR" => b"Cover",
        _ => match core::str::from_utf8(num)
            .ok()
            .and_then(|n| n.parse::<usize>().ok())
        {
            Some(n) if n < GENRES.len() => GENRES[n],
            Some(_) => b"Other",
            None => b"Unknown genre",
        },
    };
    let k = name.len().min(40);
    out[..k].copy_from_slice(&name[..k]);
    &out[..k]
}

/// ID3's genre numbers (ID3v1's 80 and Winamp's extension to 147), in
/// today's spelling.
const GENRES: [&[u8]; 148] = [
    b"Blues",
    b"Classic Rock",
    b"Country",
    b"Dance",
    b"Disco",
    b"Funk",
    b"Grunge",
    b"Hip-Hop",
    b"Jazz",
    b"Metal",
    b"New Age",
    b"Oldies",
    b"Other",
    b"Pop",
    b"R&B",
    b"Rap",
    b"Reggae",
    b"Rock",
    b"Techno",
    b"Industrial",
    b"Alternative",
    b"Ska",
    b"Death Metal",
    b"Pranks",
    b"Soundtrack",
    b"Euro-Techno",
    b"Ambient",
    b"Trip-Hop",
    b"Vocal",
    b"Jazz & Funk",
    b"Fusion",
    b"Trance",
    b"Classical",
    b"Instrumental",
    b"Acid",
    b"House",
    b"Game",
    b"Sound Clip",
    b"Gospel",
    b"Noise",
    b"Alternative Rock",
    b"Bass",
    b"Soul",
    b"Punk",
    b"Space",
    b"Meditative",
    b"Instrumental Pop",
    b"Instrumental Rock",
    b"Ethnic",
    b"Gothic",
    b"Darkwave",
    b"Techno-Industrial",
    b"Electronic",
    b"Pop-Folk",
    b"Eurodance",
    b"Dream",
    b"Southern Rock",
    b"Comedy",
    b"Cult",
    b"Gangsta",
    b"Top 40",
    b"Christian Rap",
    b"Pop/Funk",
    b"Jungle",
    b"Native American",
    b"Cabaret",
    b"New Wave",
    b"Psychedelic",
    b"Rave",
    b"Showtunes",
    b"Trailer",
    b"Lo-Fi",
    b"Tribal",
    b"Acid Punk",
    b"Acid Jazz",
    b"Polka",
    b"Retro",
    b"Musical",
    b"Rock & Roll",
    b"Hard Rock",
    b"Folk",
    b"Folk-Rock",
    b"National Folk",
    b"Swing",
    b"Fast Fusion",
    b"Bebop",
    b"Latin",
    b"Revival",
    b"Celtic",
    b"Bluegrass",
    b"Avant-garde",
    b"Gothic Rock",
    b"Progressive Rock",
    b"Psychedelic Rock",
    b"Symphonic Rock",
    b"Slow Rock",
    b"Big Band",
    b"Chorus",
    b"Easy Listening",
    b"Acoustic",
    b"Humor",
    b"Speech",
    b"Chanson",
    b"Opera",
    b"Chamber Music",
    b"Sonata",
    b"Symphony",
    b"Booty Bass",
    b"Primus",
    b"Groove",
    b"Satire",
    b"Slow Jam",
    b"Club",
    b"Tango",
    b"Samba",
    b"Folklore",
    b"Ballad",
    b"Power Ballad",
    b"Rhythmic Soul",
    b"Freestyle",
    b"Duet",
    b"Punk Rock",
    b"Drum Solo",
    b"A Cappella",
    b"Euro-House",
    b"Dancehall",
    b"Goa",
    b"Drum & Bass",
    b"Club-House",
    b"Hardcore",
    b"Terror",
    b"Indie",
    b"Britpop",
    b"Afro-Punk",
    b"Polsk Punk",
    b"Beat",
    b"Christian Gangsta Rap",
    b"Heavy Metal",
    b"Black Metal",
    b"Crossover",
    b"Contemporary Christian",
    b"Christian Rock",
    b"Merengue",
    b"Salsa",
    b"Thrash Metal",
    b"Anime",
    b"J-Pop",
    b"Synthpop",
];

/// Now Playing's volume slider's groove (R764), its row at the page's top.
fn volume_groove(row: Rect) -> Rect {
    Rect::new(row.x + 112, row.y + row.h / 2 - 2, row.w - 112 - 64, 4)
}

/// The volume (0-100) at screen x on the slider: the row's place is the
/// same at any scroll, only its x matters.
pub(crate) fn volume_at(x: u16) -> u8 {
    let g = volume_groove(Rect::new(MARGIN, 0, WIDE, 44));
    (u32::from(x.saturating_sub(g.x).min(g.w)) * 100 / u32::from(g.w.max(1))) as u8
}

impl Pages {
    /// The music's volume set (R764): shown at once, told to the player,
    /// kept in the store at the next frame.
    pub(crate) fn set_volume(&mut self, v: u8) {
        let v = v.min(100);
        if self.volume != Some(v) {
            self.volume = Some(v);
            self.want = Some(Want::Volume(v));
            self.vol_dirty = true;
            self.vol_kept = None;
        }
    }

    /// R763's resume kept: the song playing and its second, written to the
    /// store at a new song, a pause, and every 30 s played (a card's store
    /// is written whole, so not at every answer); read once.
    pub(crate) fn keep_resume(&mut self, cx: &Ctx) {
        if !self.resume_read {
            self.resume_read = true;
            let mut b = [0u8; 7];
            if rp_app::menu::load(cx, b"Music resume", &mut b) && b[0] == 1 {
                let secs = u32::from_le_bytes([b[2], b[3], b[4], 0]);
                self.resume = Some((b[1], secs, u16::from_le_bytes([b[5], b[6]])));
                self.resume_kept = Some((b[1], secs));
            }
        }
        let Some(p) = self.playing else { return };
        let len = self
            .lib
            .songs
            .get(usize::from(p.n))
            .filter(|_| p.n < self.lib.n)
            .map_or(0, |s| s.secs);
        let due = match self.resume_kept {
            Some((n, s)) => n != p.n || p.held || p.secs.abs_diff(s) >= 30,
            None => true,
        };
        if !due || len == 0 || self.resume_kept == Some((p.n, p.secs)) {
            return;
        }
        let s = p.secs.to_le_bytes();
        let l = len.to_le_bytes();
        let b = [1, p.n, s[0], s[1], s[2], l[0], l[1]];
        if rp_app::menu::save(cx, b"Music resume", &b) {
            self.resume_kept = Some((p.n, p.secs));
            self.resume = Some((p.n, p.secs, len));
        }
    }

    /// The kept song and its needle's part if it can resume: the card's
    /// song of that number the same length (so the same song), its place
    /// short of its last 5 s.
    pub(crate) fn resume_ok(&self) -> Option<(u8, u16)> {
        let (n, secs, len) = self.resume?;
        let s = self
            .lib
            .songs
            .get(usize::from(n))
            .filter(|_| n < self.lib.n)?;
        (s.secs == len && len > 0 && secs + 5 < u32::from(len))
            .then(|| (n, (secs * 1000 / u32::from(len)) as u16))
    }

    /// The volume read from the store once, and kept when it changed (the
    /// apps' settings file, `rp_app::menu`: "Music volume").
    pub(crate) fn keep_volume(&mut self, cx: &Ctx) {
        if !self.vol_read {
            self.vol_read = true;
            let mut v = [u8::MAX];
            if rp_app::menu::load(cx, b"Music volume", &mut v) && v[0] <= 100 {
                self.vol_kept = Some(v[0]);
            }
        }
        if self.vol_dirty
            && !self.voluming
            && let Some(v) = self.volume
        {
            self.vol_dirty = !rp_app::menu::save(cx, b"Music volume", &[v]);
        }
    }

    /// Now Playing's volume (R764: the owner, kit os-0028, "there is no
    /// volume slider for bt sound or sound at all"): its word, the deck's
    /// groove lit to the level with the needle's bead, the level in
    /// percent; a tap or a drag sets it, the D-pad steps it. One volume
    /// for the speaker (its codec) and a headset (the same loudness by the
    /// codec's taper). Rule 0: Windows Mobile put volume behind the title
    /// bar's speaker icon, two taps from the song, and scaled a headset
    /// twice (the X51v and the headset's own wheel); ours is on the song's
    /// own screen, one drag, one taper for every output. Returns the y
    /// below it.
    pub(crate) fn volume_row(&mut self, f: &mut Frame, cx: &Ctx, top: i32, y: u16) -> u16 {
        let row = Rect::new(MARGIN, y, WIDE, 44);
        let g = volume_groove(row);
        self.spot_at(Rect::new(g.x - 12, row.y, g.w + 24, row.h), Hit::Volume);
        Self::text(
            f,
            top,
            row.x + 4,
            row.y + 28,
            cx.fonts.label,
            DIM,
            b"VOLUME",
        );
        let Some(v) = self.volume else {
            return row.bottom() + 8;
        };
        let lit = (u32::from(g.w) * u32::from(v) / 100) as u16;
        let focused = self.fsel == Some(Hit::Volume) || self.voluming;
        for (r, color) in [
            (g, 0x8C00_0000),
            (Rect::new(g.x, g.y + 3, g.w, 1), 0x4CFF_FFFF),
            (Rect::new(g.x, g.y - 3, lit, 10), 0x264D_BFFF),
            (Rect::new(g.x, g.y, lit, 3), 0xFF5A_C8FF),
            (
                Rect::new(g.x + lit.saturating_sub(5), g.y - 6, 10, 15),
                if focused { 0xFFFF_FFFF } else { 0xFFB4_DCFF },
            ),
        ] {
            if let Some(r) = self.screen(r) {
                f.push(Cmd::Tint { r, color });
            }
        }
        let mut d = [0u8; 4];
        let mut t = [0u8; 8];
        let k = join(&mut t, &[num(usize::from(v), &mut d), b"%"]);
        Self::text(
            f,
            top,
            g.right() + 16,
            row.y + 28,
            cx.fonts.label,
            TEXT,
            &t[..k],
        );
        row.bottom() + 8
    }
}

/// R763's internet radio: Open URL's page, its history, the station card.
impl Pages {
    /// The history read from the store once ("Music radio": a URL a line,
    /// newest first).
    pub(crate) fn read_stations(&mut self, cx: &Ctx) {
        if self.stations_read {
            return;
        }
        self.stations_read = true;
        let mut b = [0u8; super::STATIONS * 201];
        if rp_app::menu::load(cx, b"Music radio", &mut b) {
            let lines = b.split(|&c| c == b'\n' || c == 0).filter(|l| !l.is_empty());
            for (slot, l) in self.stations.iter_mut().zip(lines) {
                *slot = Text::of(l);
            }
        }
    }

    /// The typed station played and kept first in the history (one copy;
    /// the oldest let go past [`super::STATIONS`]); the store told at the
    /// next event ([`Self::keep_stations`]).
    pub(crate) fn play_url(&mut self) {
        let url = self.url;
        if url.get().is_empty() {
            return;
        }
        let mut kept = [Text::<200>::EMPTY; super::STATIONS];
        kept[0] = url;
        let mut k = 1;
        for s in self.stations {
            if k < kept.len() && !s.get().is_empty() && s.get() != url.get() {
                kept[k] = s;
                k += 1;
            }
        }
        self.stations = kept;
        self.stations_dirty = true;
        self.radio_go = true;
        // Now Playing shows the station as it connects
        self.detail = None;
        self.app = Some(Tab::Now);
    }

    /// The history kept in the store ("Music radio"), if it changed.
    pub(crate) fn keep_stations(&mut self, cx: &Ctx) {
        if !core::mem::take(&mut self.stations_dirty) {
            return;
        }
        let mut b = [0u8; super::STATIONS * 201];
        let mut n = 0;
        for s in self.stations.iter().filter(|s| !s.get().is_empty()) {
            let l = s.get();
            b[n..n + l.len()].copy_from_slice(l);
            b[n + l.len()] = b'\n';
            n += l.len() + 1;
        }
        let _ = rp_app::menu::save(cx, b"Music radio", &b[..n]);
    }

    /// Open URL: the address being typed (tap to type again), then the
    /// stations played before.
    fn radio_page(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        let top = i32::from(VIEW.y) - self.list.offset();
        let r = Rect::new(MARGIN, 0, WIDE, 84);
        self.panel(f, cx, r);
        self.spot_at(r, Hit::Url);
        Self::text(
            f,
            top,
            r.x + 14,
            24,
            cx.fonts.label,
            DIM,
            b"STATION ADDRESS",
        );
        let mut shown = [0u8; 201];
        let u = self.url.get();
        shown[..u.len()].copy_from_slice(u);
        let mut k = u.len();
        if self.typing_url {
            shown[k] = b'_';
            k += 1;
        }
        let line: &[u8] = if k == 0 { b"http://" } else { &shown[..k] };
        // the address's end shown when it runs past the panel
        let fits = line.len().saturating_sub(34);
        Self::fitted(
            f,
            top,
            r.x + 14,
            60,
            cx.fonts.ui,
            TEXT,
            &line[fits..],
            r.w - 28,
        );
        let kept = self.stations.iter().filter(|s| !s.get().is_empty()).count();
        if kept == 0 {
            Self::text(
                f,
                top,
                MARGIN + 4,
                r.bottom() + 34,
                cx.fonts.ui,
                DIM,
                b"Stations you play are kept here",
            );
            return r.bottom() + 52;
        }
        let y = r.bottom() + 12;
        Self::text(f, top, MARGIN + 4, y + 18, cx.fonts.label, DIM, b"STATIONS");
        let g = Rect::new(MARGIN, y + 28, WIDE, kept as u16 * ROW + 8);
        self.panel(f, cx, g);
        for i in 0..kept {
            let row = Rect::new(g.x, g.y + 4 + i as u16 * ROW, g.w, ROW);
            let h = Hit::Station(i as u8);
            self.spot_at(row, h);
            if let Some(s) = self.screen(row)
                && self.state(h) != KeyState::Rest
            {
                kit::key(f, cx, s, self.state(h));
            }
            let st = self.stations[i];
            let a = st.get();
            // the address shown without its scheme
            let a = a.strip_prefix(b"http://").unwrap_or(a);
            Self::fitted(
                f,
                top,
                row.x + 14,
                row.y + 30,
                cx.fonts.ui,
                TEXT,
                a,
                row.w - 28,
            );
        }
        g.bottom() + 8
    }

    /// Now Playing while a station plays: its card in the deck's place
    /// (the station's name, the song it names, where it is) and its two
    /// keys. Returns the card's foot.
    pub(crate) fn station_card(&mut self, f: &mut Frame, cx: &Ctx, top: i32, s: Station) -> u16 {
        let r = Rect::new(MARGIN, 0, WIDE, 200);
        self.panel(f, cx, r);
        Self::text(f, top, r.x + 16, 26, cx.fonts.label, DIM, b"INTERNET RADIO");
        let name: &[u8] = if s.name.get().is_empty() {
            let u = self.url.get();
            u.strip_prefix(b"http://").unwrap_or(u)
        } else {
            s.name.get()
        };
        Self::fitted(f, top, r.x + 16, 66, cx.fonts.ui, TEXT, name, r.w - 32);
        let (line, c): (&[u8], _) = match s.phase {
            b'p' if !s.title.get().is_empty() => (s.title.get(), TEXT),
            b'p' if s.held => (b"Paused", DIM),
            b'p' => (b"Playing", DIM),
            b'f' => (super::station_why(&s), DIM),
            _ => (b"Connecting", DIM),
        };
        Self::fitted(f, top, r.x + 16, 100, cx.fonts.ui, c, line, r.w - 32);
        if s.phase == b'f' && s.why == 5 && s.status > 0 {
            let mut d = [0u8; 4];
            let mut b = [0u8; 24];
            let k = join(&mut b, &[b"HTTP ", num(usize::from(s.status), &mut d)]);
            Self::text(f, top, r.x + 16, 128, cx.fonts.label, DIM, &b[..k]);
        }
        let kw = (WIDE - 40) / 2;
        let pause: &[u8] = if s.held { b"PLAY" } else { b"PAUSE" };
        if s.phase != b'f' {
            self.word_key(
                f,
                cx,
                Rect::new(r.x + 12, 140, kw, 44),
                pause,
                Hit::Radio(0),
            );
            self.word_key(
                f,
                cx,
                Rect::new(r.x + 28 + kw, 140, kw, 44),
                b"STOP",
                Hit::Radio(1),
            );
        }
        r.bottom() + 10
    }
}
