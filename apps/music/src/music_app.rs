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
//!   added the letter rail and Cover Flow; Android and iOS put Now Playing
//!   one tap from every list. **Ours**: the library is one answer the OS
//!   reads in a single walk of the card (title, artist, album, track,
//!   length of every song), so every list sorts and groups at once, sorted
//!   as a person reads them ("The Cure" under C); its tabs stand where the
//!   band did and its player is docked under every list (R813, the owner's
//!   pick B, [`super::library`]); Albums is a row of sleeves
//!   ([`super::flow`]), Songs stand beside their albums' sleeves, left and
//!   right on the D-pad a letter at a time; the needle's bar seeks by a
//!   tap, a drag or the D-pad.
//! - **The queue is the OS's**, so the next song plays with the app closed
//!   (WMP Mobile's stopped when its program was closed by the memory
//!   manager); shuffle spreads each artist across it
//!   (`rp_today::queue`).
//! - **Opening**: from the record, as Weather opens from Today's card: a
//!   window grows from the deck to the screen with the app in place
//!   behind it (revealed, not scaled), smoothstep from rest, 320 ms; the
//!   deck is the same picture in both, so the eye follows it across.

use super::library::{LIST_VIEW, LW, LX, OPEN_VIEW};
use super::{
    ARM, BAR, BAR_H, BAR_W, DECK, I_MEDIA, I_PICTURES, ICON, SLEEVE, THUMB, seek_groove, side_half,
};
use super::{
    ARM_NONE, ART, Argb, Cmd, Ctx, FileName, Frame, Got, KeyState, MARGIN, Playing, Rect, STATIONS,
    Song, Station, TEXT, Text, VIEW, W, WIDE, Want, clock_of, join, kit, num,
};
use crate::{Ask, Event, FILES, Key, Pic, Thumb};
use rp_app::kit::DIM;
use rp_app::{radio, turn};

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
    /// The card's playlists (R813).
    Lists,
}

/// The tabs in order.
pub const TABS: [Tab; 6] = [
    Tab::Now,
    Tab::Albums,
    Tab::Songs,
    Tab::Artists,
    Tab::Genres,
    Tab::Lists,
];
/// Now Playing's foot: all six, Lists (and Spotify's rows in it) one tap
/// from the song (the owner, kit os-0041, 2026-12-17: "list should be
/// available in now playing so its easy to find").
pub(crate) const TAB_WORDS: [&[u8]; 6] = [
    b"Playing", b"Albums", b"Songs", b"Artists", b"Genres", b"Lists",
];
/// Now Playing's foot: the six, then Radio (R1024, the owner's pick 1).
const FOOT_WORDS: [&[u8]; 7] = [
    b"Playing", b"Albums", b"Songs", b"Artists", b"Genres", b"Lists", b"Radio",
];
/// Settings' "Opens on": its choices' order as first kept.
const OPENS: [Tab; 6] = [
    Tab::Now,
    Tab::Songs,
    Tab::Albums,
    Tab::Artists,
    Tab::Genres,
    Tab::Lists,
];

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
    /// Everything that plays next (R805: Now Playing shows the first two).
    Queue,
    /// One of Spotify's lists (K12, [`crate::cloud`]).
    Cloud,
    /// R1062: the song's synced lyrics, from its `.lrc`.
    Lyrics,
}

/// The card's playlists the app lists at most.
pub const PLS: usize = 32;

/// An album with songs by more than one artist.
pub const VARIOUS: u8 = u8::MAX;

/// A song as the library knows it.
#[derive(Clone, Copy)]
pub struct LibSong {
    pub title: Text<40>,
    pub album: u8,
    pub artist: u8,
    pub track: u8,
    pub secs: u16,
    pub genre: u8,
    /// The day it came onto the card (FAT's date word, 0 unknown) and what
    /// its plays are kept by (R1103; 0: an older answer without them).
    pub day: u16,
    pub key: u32,
}

/// What a touch or the D-pad can act on in the Music app (R787c: its own
/// type, the ring's pages' `Hit::Music`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    /// Music, Videos: the player's keys (0 back, 1 play or pause, 2 next).
    Player(u8),
    /// Music: the record, which opens the full-screen app (R756).
    Full,
    /// Music: the song's synced lyrics, on their own page (R1062).
    Lyrics,
    /// The card's LIBRARY: the app on its albums (R813).
    Library,
    /// Songs' sort key, and a filter's (its bit) (R1103).
    SongSort,
    SongOnly(u8),
    /// The deck's star `n`, 1 to 5 (R1104).
    Star(u8),
    /// The app's foot tab `n`.
    Tab(u8),
    /// The deck's seek bar.
    Seek,
    /// Shuffle on or off.
    Shuffle,
    /// Repeat off, all, one.
    Repeat,
    /// Up Next's song `n` (a song number).
    Queue(u8),
    /// Up Next's heading: the whole queue (R805).
    UpNext,
    /// A list's song `n` (a song number): the list plays from it.
    Song(u8),
    /// Album `n` (the library's number).
    Album(u8),
    /// Artist `n` (the library's number).
    Artist(u8),
    /// A genre in Genres (R763).
    Genre(u8),
    /// Songs' search field (R763).
    Search,
    /// A playlist in Songs' Playlists (R763).
    Playlist(u8),
    /// The search let go (R813).
    FindEnd,
    /// An album's or an artist's Play.
    PlayAll,
    /// An album's or an artist's Shuffle.
    ShuffleAll,
    /// Now Playing's volume slider (R764).
    Volume,
    /// The tuner's looking glass: a search by name (R763's Open URL line
    /// until R1025).
    Url,
    /// The tuner's URL key: a station's address typed and played (R1025).
    Address,
    /// Open URL's station `k` of the history.
    Station(u8),
    /// The station card's keys: 0 pause or play, 1 stop.
    Radio(u8),
    /// R1014's tuner: what the dial holds (`tuner::BANDS`), the dial, the
    /// station under the needle saved, a station either side of it, a
    /// search's genre or place.
    Band(u8),
    Dial,
    TuneSave,
    Near(u8),
    Jump(u8),
    /// The deck's STATIONS key: the tuner (R1013).
    Tuner,
    /// Spotify's (K12): one of its lists, a row of the page shown, the page
    /// after or before it, the card's search on Spotify, a failed page again.
    CloudList(u8),
    Cloud(u8),
    CloudTurn(bool),
    CloudFind,
    CloudAgain,
    /// Its search's field, and the kind looked for.
    CloudType,
    CloudKind(u8),
}

/// The saved stations' two records (R1014: eight a record, see
/// [`View::read_stations`]); the first is the history's own from R763.
const RADIO_RECORDS: [&[u8]; 2] = [b"Music radio", b"Music radio 2"];
const HALF: usize = super::STATIONS / 2;

impl LibSong {
    const EMPTY: Self = Self {
        title: Text::EMPTY,
        album: 0,
        artist: 0,
        track: 0,
        secs: 0,
        genre: 0,
        day: 0,
        key: 0,
    };
}

/// An album or an artist: its name, its songs, and (an album) its artist
/// or (an artist) how many albums.
#[derive(Clone, Copy)]
pub struct Group {
    pub name: Text<40>,
    /// The whole name's [`whole`], for one longer than `name` keeps.
    whole: [u8; 2],
    pub songs: u8,
    pub other: u8,
}

/// A whole name in two bytes. R1102 (the owner, 2026-12-24: "shouldent
/// "albums" only scrub through albums and not the individual songs?"): a
/// name past the 40 bytes a [`Group`] keeps was compared whole with its cut
/// copy, so every song of a long-named album began an album of its own (14
/// of them for one). Cut names alone would join two albums that differ only
/// past the cut ("... Disc 1", "... Disc 2"); with this they stay two.
fn whole(name: &[u8]) -> [u8; 2] {
    let h = name.iter().fold(0x811C_9DC5u32, |h, &c| {
        (h ^ u32::from(c)).wrapping_mul(0x0100_0193)
    });
    (((h >> 16) ^ h) as u16).to_le_bytes()
}

impl Group {
    /// Whether this is the group named `name`, however long.
    fn is(&self, name: &[u8]) -> bool {
        self.whole == whole(name) && name.starts_with(self.name.get())
    }

    const EMPTY: Self = Self {
        name: Text::EMPTY,
        whole: [0; 2],
        songs: 0,
        other: 0,
    };
}

/// The card's songs, grouped and sorted (`CARDLIB`'s answer).
pub struct Library {
    pub got: Got,
    /// The song the next page starts at (0: the list is whole).
    pub next: u8,
    /// Another at every page read (R1103: Songs' order is made again).
    pub turn: u8,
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
            turn: 0,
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
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn take(&mut self, body: &[u8]) {
        self.add(0, body);
    }

    /// Album `al`'s name hashed (FNV-1a), never 0: the same album's on a
    /// card whose songs were numbered again.
    pub fn album_key(&self, al: u8) -> u32 {
        let name = self.albums[usize::from(al)].name;
        let h = name.get().iter().fold(0x811C_9DC5u32, |h, &c| {
            (h ^ u32::from(c)).wrapping_mul(0x0100_0193)
        });
        h.max(1)
    }

    /// A page of `CARDLIB`'s lines from song `from`,
    /// `n|title|artist|album|track|secs|genre|day|key`, and `+k` when song `k` is
    /// next (the genre since R763; an older line without it reads as one):
    /// added, then the whole grouped and sorted again (a page at a time,
    /// so the lists fill as the card is read).
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn add(&mut self, from: u8, body: &[u8]) {
        if from == 0 {
            (self.n, self.na, self.nr, self.ng) = (0, 0, 0, 0);
        }
        self.next = 0;
        self.turn = self.turn.wrapping_add(1);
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
            let (day, key) = (number(f.next()) as u16, number(f.next()));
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
            let had = self.na;
            let Some(al) = Self::find_or_add(&mut self.albums, &mut self.na, album) else {
                continue;
            };
            let g = &mut self.albums[usize::from(al)];
            if self.na > had {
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
                day,
                key,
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
        if let Some(k) = groups[..usize::from(*len)].iter().position(|g| g.is(name)) {
            return Some(k as u8);
        }
        let k = usize::from(*len);
        let g = groups.get_mut(k)?;
        *g = Group {
            name: Text::of(name),
            whole: whole(name),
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
pub(crate) fn before(a: &[u8], b: &[u8]) -> bool {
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
pub(crate) fn sort(v: &mut [u8], less: impl Fn(u8, u8) -> bool) {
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
/// The albums played lately kept, the one playing with them, and those the
/// card shows.
pub const LATELY: usize = 8;
const CARD_ALBUMS: usize = 4;
/// The card's albums' panel, tall.
pub const LATELY_H: u16 = LATELY_HEAD + kit::MUSIC_CARD + 6;
const LATELY_HEAD: u16 = 26;
/// The album covers' slots (a screenful of Albums and a spare), and the
/// first's picture number in `thumb_piece`'s numbering.
pub const SLEEVES: usize = 10;
pub const SLEEVE0: u8 = 200;

impl<H: Host> View<'_, H> {
    /// Album `al`'s cover, if read.
    pub fn sleeve_pic(&self, al: u8) -> Option<Pic> {
        let side = self.m.sleeve_side();
        (0..SLEEVES).find_map(|k| match self.m.sleeves[k] {
            Thumb::Made(p) if self.m.sleeve_of[k] == al && p.h == side => Some(p),
            _ => None,
        })
    }

    /// Album `al`'s cover, if read (tests).
    #[cfg(test)]
    pub fn sleeve_pic_for(&self, al: u8) -> Option<Pic> {
        self.sleeve_pic(al)
    }

    /// Before a frame of covers: none wanted yet.
    fn sleeves_begin(&mut self) {
        self.m.shown = [u8::MAX; SLEEVES];
    }

    /// Album `al` drawn without its cover: wanted, unless it has none.
    fn sleeve_wanted(&mut self, al: u8) {
        if self.m.bare[usize::from(al / 32)] & (1 << (al % 32)) != 0
            || self
                .m
                .sleeving
                .is_some_and(|k| self.m.sleeve_of[usize::from(k)] == al)
        {
            return;
        }
        if self.m.shown.contains(&al) {
            return;
        }
        if let Some(w) = self.m.shown.iter_mut().find(|w| **w == u8::MAX) {
            *w = al;
        }
    }

    /// Row `i` of a page of Spotify's drawn without its cover: wanted.
    pub fn row_wanted(&mut self, i: u8) {
        if self.m.shown.contains(&i) {
            return;
        }
        if let Some(w) = self.m.shown.iter_mut().find(|w| **w == u8::MAX) {
            *w = i;
        }
    }

    /// Another page's rows: the covers of the last one given back.
    pub fn rows_drop(&mut self, cx: &Ctx) {
        self.m.row_bare = 0;
        for k in (0..SLEEVES).filter(|&k| self.m.sleeving != Some(k as u8)) {
            if let (Thumb::Made(p), Some(pics)) = (self.m.sleeves[k], cx.pics) {
                pics.free(p);
            }
            (self.m.sleeves[k], self.m.sleeve_of[k]) = (Thumb::No, u8::MAX);
        }
    }

    /// Album `al` drawn from pictures of its own (the flow's): its cover
    /// wanted if it isn't read.
    pub fn sleeve_seen(&mut self, al: u8) {
        if self.sleeve_pic(al).is_none() {
            self.sleeve_wanted(al);
        }
    }

    /// After a frame: while covers are wanted and no slot is free, the
    /// slots of albums off the screen given back (their pictures freed).
    pub fn sleeves_end(&mut self, cx: &Ctx, drawn: &[u8]) {
        let wanted = self.m.shown.iter().filter(|&&w| w != u8::MAX).count();
        let mut free = self.m.sleeves.iter().filter(|t| **t == Thumb::No).count();
        for k in 0..SLEEVES {
            if free >= wanted {
                break;
            }
            let al = self.m.sleeve_of[k];
            // (one made at another page's size is free to go)
            let side = self.m.sleeve_side();
            let old = matches!(self.m.sleeves[k], Thumb::Made(p) if p.h != side);
            if self.m.sleeving == Some(k as u8) || al == u8::MAX || (!old && drawn.contains(&al)) {
                continue;
            }
            if let (Thumb::Made(p), Some(pics)) = (self.m.sleeves[k], cx.pics) {
                pics.free(p);
            }
            (self.m.sleeves[k], self.m.sleeve_of[k]) = (Thumb::No, u8::MAX);
            free += 1;
        }
    }

    /// The app shown whole on tab `t` with `library` read (`CARDLIB`'s
    /// lines) and the player's answer `player` (previews, the PC's
    /// compose tests).
    pub fn show_music_app(&mut self, t: Tab, library: &[u8], player: &[u8]) {
        self.m.lib.add(0, library);
        self.m.playing = super::playing_of(player);
        let (n, at) = super::queue_of(player, &mut self.m.queue);
        (self.m.qlen, self.m.qat) = (n, at);
        if let Some(m) = super::modes_of(player) {
            self.m.modes = m;
        }
        self.m.app = Some(t);
        self.m.detail = None;
        self.s.list.top();
    }

    /// The app shown on the page of the album named `album` (previews).
    pub fn show_music_album(&mut self, library: &[u8], player: &[u8], album: &[u8]) {
        self.show_music_app(Tab::Albums, library, player);
        let na = usize::from(self.m.lib.na);
        if let Some(k) = self.m.lib.albums[..na].iter().position(|g| g.is(album)) {
            self.m.detail = Some(Detail::Album(k as u8));
        }
    }

    /// Songs with the card's playlists in their group at its top, named
    /// by `names` (`CARDFILES pls`'s lines: `k|name`) (previews, R770).
    pub fn show_music_playlists(&mut self, library: &[u8], player: &[u8], names: &[u8]) {
        self.show_music_app(Tab::Lists, library, player);
        self.m.npls = 0;
        for line in names.split(|&c| c == b'\n') {
            if let Some(bar) = line.iter().position(|&c| c == b'|')
                && usize::from(self.m.npls) < PLS
            {
                self.m.pls[usize::from(self.m.npls)] = super::FileName::of(&line[bar + 1..]);
                self.m.npls += 1;
            }
        }
        self.m.pls_got = super::Got::Yes;
    }

    /// Now Playing with Up Next's row `k` held: its menu open (previews,
    /// R770: Move up and Move down).
    pub fn show_music_queue_menu(&mut self, library: &[u8], player: &[u8], k: u8) {
        self.show_music_app(Tab::Now, library, player);
        // the menu's sheet is the program's (Music alone), as the device
        // opens it
        self.m.alone = true;
        self.m.mtarget = Some(Target::Queue(k));
        self.m.menu.open();
    }

    /// Now Playing while a station plays: the player's answer `player`
    /// with its `R` line (previews, R772).
    pub fn show_music_station(&mut self, player: &[u8]) {
        self.show_music_app(Tab::Now, b"", player);
        // a station is no card song (the player's 255)
        self.m.playing = None;
        self.m.station = super::station_of(player);
    }

    /// Open URL's page with `history` kept (previews, R772).
    pub fn show_music_open_url(&mut self, history: &[&[u8]]) {
        self.show_music_app(Tab::Now, b"", b"");
        for (k, h) in history.iter().take(super::STATIONS).enumerate() {
            self.m.stations[k] = super::Text::of(h);
        }
        self.m.detail = Some(Detail::Radio);
    }

    /// Back: a list opened from Albums or Artists to its tab; a library
    /// tab to Now Playing (Now Playing's own Back is the program's: back
    /// to the Music page, [`View::app_key`]).
    pub fn app_back(&mut self) {
        if self.m.detail.is_none() && self.finding() {
            self.find_end();
            return;
        }
        if self.cloud_back() {
            self.s.list.top();
            self.s.fsel = None;
            return;
        }
        if self.m.detail.take().is_some() {
            self.s.list.top();
        } else if self.m.app().is_some_and(|t| t != Tab::Now) {
            self.app_tab(Tab::Now);
        }
        self.s.fsel = None;
    }

    /// Song `n`'s length in seconds (0: not known): the card's from its
    /// library, Spotify's from the hub's state.
    #[must_use]
    pub fn song_total(&self, n: u8) -> u32 {
        if n == crate::shared::RADIO_SONG && !self.m.hub_song.is_empty() {
            return self.m.hub_secs;
        }
        self.m
            .lib
            .songs
            .get(usize::from(n))
            .filter(|_| n < self.m.lib.n)
            .map_or(0, |s| u32::from(s.secs))
    }

    pub fn app_tab(&mut self, t: Tab) {
        if self.m.app() != Some(t) || self.m.detail.is_some() {
            self.find_end();
            self.m.app = Some(t);
            self.m.detail = None;
        }
    }

    /// The tab beside this one (`by` -1 or 1), past either end nothing.
    pub fn app_turn(&mut self, by: i8) -> bool {
        let Some(t) = self.m.app() else { return false };
        let k = TABS.iter().position(|&x| x == t).unwrap_or(0) as i8 + by;
        match TABS.get(k as usize).filter(|_| k >= 0) {
            Some(&t) => {
                self.app_tab(t);
                true
            }
            None => false,
        }
    }

    /// The app's line under its name.
    pub fn app_summary(&self, out: &mut Text<48>) {
        let mut b = [0u8; 48];
        let mut d = [0u8; 4];
        let mut e = [0u8; 4];
        let lib = &self.m.lib;
        let k = match (self.m.detail, self.m.app()) {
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
            // the dial's stations, counted as a playlist's songs are (R663:
            // a live line, not a tagline); R1060 (the owner's photo: "0
            // stations" over a dial of 1760): the band's own, the saved
            // ones only on Saved
            (Some(Detail::Radio), _) => {
                let n = crate::tuner_view::total(self.m, self.cloud.as_deref(), self.m.tune.band);
                // (any count: num's four digits stop at 9999)
                let mut w = [0u8; 10];
                let mut at = w.len();
                let mut v = n;
                loop {
                    at -= 1;
                    w[at] = b'0' + (v % 10) as u8;
                    v /= 10;
                    if v == 0 {
                        break;
                    }
                }
                join(
                    &mut b,
                    &[&w[at..], if n == 1 { b" station" } else { b" stations" }],
                )
            }
            (Some(Detail::Queue), _) => self.ahead(&mut b, false),
            // R1062: the song the words are of
            (Some(Detail::Lyrics), _) => {
                let s = &self.m.song;
                let (t, a) = (s.title.get(), s.artist.get());
                if a.is_empty() {
                    join(&mut b, &[t])
                } else {
                    join(&mut b, &[t, b" - ", a])
                }
            }
            (Some(Detail::Cloud), _) => self.cloud.as_ref().map_or(0, |c| c.line(&mut b)),
            (Some(Detail::Playlist(_)), _) if self.m.pls_read != Got::Yes => {
                join(&mut b, &[b"Reading the playlist"])
            }
            (Some(Detail::Playlist(_)), _) => join(
                &mut b,
                &[
                    num(usize::from(self.m.pls_n), &mut d),
                    plural(self.m.pls_n, b" song", b" songs"),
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
            // a station's state, as a song's "Playing 3 of 12" (R663)
            (None, Some(Tab::Now)) if self.m.playing.is_none() && self.m.station.is_some() => {
                let s = self
                    .m
                    .station
                    .as_ref()
                    .map_or(b'f', |s| if s.held { b'h' } else { s.phase });
                join(
                    &mut b,
                    &[match s {
                        b'c' => b"Connecting",
                        b'p' => b"Playing live",
                        b'h' => b"Paused",
                        _ => b"Stopped",
                    }],
                )
            }
            (None, Some(Tab::Now)) => match self.m.playing {
                Some(p) => join(
                    &mut b,
                    &[
                        if p.held {
                            &b"Paused, "[..]
                        } else {
                            b"Playing "
                        },
                        num(usize::from(self.m.qat) + 1, &mut d),
                        b" of ",
                        num(usize::from(self.m.qlen.max(1)), &mut e),
                    ],
                ),
                // R1030: the last song or station cued, ready to play again
                None if self.m.cued().is_some() || self.m.cued_station => {
                    join(&mut b, &[b"Ready where you left off"])
                }
                None => join(&mut b, &[b"Nothing playing"]),
            },
            (None, Some(t)) => self.count_of(t, &mut b),
            (None, None) => 0,
        };
        *out = Text::of(&b[..k]);
    }

    /// The app drawn: its dark glass over the wallpaper (a fill: what the
    /// page drew under it is covered), its head (the
    /// tabs, or an opened list's band), the tab's page in the scrolling
    /// window, the dock or Now Playing's foot tabs. Returns the page's height.
    // (built small: it only lays the page's commands, every page's
    // inlined here; the pixels are rp-draw's, built for ARM, and the
    // deck's motion and the album flow are their own functions at full
    // speed: R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn app_draw(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        let tab = self.m.app().unwrap_or(Tab::Now);
        self.songs_keep(cx);
        let by_letter = self.by_letter();
        if by_letter {
            self.songs_ready(cx);
        } else {
            self.m.sl.put_away();
        }
        // black glass (A2, the owner's pick): the wallpaper dimmed
        f.push(Cmd::Fill {
            r: Rect::new(0, kit::BAND_TOP, W, 640 - kit::BAND_TOP),
            color: 0x5800_0000,
        });
        // Now Playing's own window under the band
        let now = tab == Tab::Now && self.m.detail.is_none();
        self.s.view = match self.m.detail {
            Some(_) => OPEN_VIEW,
            None if now => super::NOW_VIEW,
            None if self.flowing() => super::flow::SONGS_VIEW,
            None if self.by_letter() => super::songs::SONGS_VIEW,
            None => LIST_VIEW,
        };
        // it ends where the keyboard begins (or the search's bar on it):
        // nothing is drawn behind the keys, where it filled the frame's
        // 256 commands and the page lost what came last (R1140)
        let foot = f.clip_now().bottom();
        let keys = foot < crate::library::BAR.y;
        if keys {
            let on_keys = self.m.detail.is_none() && self.finding();
            let end = if on_keys {
                crate::library::bar_at(f).y - 4
            } else {
                foot
            };
            self.s.view.h = end.min(self.s.view.bottom()).saturating_sub(self.s.view.y);
        }
        let view = self.s.view;
        self.s.dots.clear();
        // every page's band (the tab's name and the ⋯), Now Playing's too
        // (the owner 2026-12-18: "all full screen apps"); the tabs at the
        // foot over the dock
        self.app_band(f, cx);
        if !now && self.m.detail.is_none() && (!keys || self.finding()) {
            self.tab_bar(f, cx);
        }
        self.sleeves_begin();
        self.s.spots.clear();
        if self.flowing() {
            self.stage(f, cx);
        }
        if by_letter {
            self.songs_head(f, cx);
        }
        let outer = self.s.list.window(f, view);
        let top = i32::from(view.y) - self.s.list.offset();
        let tall = match (self.m.detail, tab) {
            (Some(d), _) => self.detail_page(f, cx, d),
            (None, Tab::Now) => self.now_page(f, cx, top),
            (None, Tab::Songs) => self.songs_page(f, cx, top),
            (None, Tab::Albums) if self.flowing() => self.flow_songs(f, cx),
            (None, Tab::Albums) => self.reading(f, cx, top, 0),
            (None, Tab::Artists) => self.artists_page(f, cx, top),
            (None, Tab::Genres) => self.genres_page(f, cx, top),
            (None, Tab::Lists) => self.lists_page(f, cx, top),
        };
        self.s.list.fit(tall, view.h);
        self.s.list.fades = by_letter;
        self.s.list.close(f, cx, view, outer);
        if by_letter {
            self.songs_over(f, cx);
        }
        if keys {
            return tall;
        }
        if !now {
            self.dock(f, cx);
            return tall;
        }
        // the foot tabs on their own black glass (fixed on the screen, in
        // the dots' place), so the words read over any wallpaper
        f.push(Cmd::Tint {
            r: kit::FOOT,
            color: 0x9000_0000,
        });
        let on = TABS.iter().position(|&x| x == tab).unwrap_or(0);
        // R1024 (the owner's pick 1, 2026-12-23): Radio the seventh tab,
        // after Lists. Seven even tabs left "Playing" 2 px from its lit
        // key's edge; each tab here is its word's width plus an even share
        // of what's left, so the long words get the room they need.
        let spare = WIDE - FOOT_WORDS.iter().map(|w| cx.fonts.ui.width(w)).sum::<u16>();
        let mut x = MARGIN;
        for (k, word) in FOOT_WORDS.iter().enumerate() {
            let w = cx.fonts.ui.width(word) + spare / FOOT_WORDS.len() as u16;
            let r = Rect::new(x, kit::FOOT.y + 2, w, kit::FOOT.h - 2);
            x += w;
            let h = if k == FOOT_WORDS.len() - 1 {
                H::of(Target::Tuner)
            } else {
                H::of(Target::Tab(k as u8))
            };
            self.s.dots.add(r, h);
            let st = match self.s.state(h) {
                KeyState::Rest if k == on => KeyState::On,
                st => st,
            };
            if st != KeyState::Rest {
                kit::key(f, cx, Rect::new(r.x + 1, r.y, r.w - 2, r.h - 2), st);
            }
            kit::centred(f, r, r.y + 24, cx.fonts.ui, TEXT, word);
        }
        tall
    }

    /// The app's band: "Music" (or the album's, the artist's name) and
    /// its live line.
    fn app_band(&self, f: &mut Frame, cx: &Ctx) {
        let mut sum = Text::<48>::EMPTY;
        self.app_summary(&mut sum);
        let title: &[u8] = match self.m.detail {
            Some(Detail::Album(a)) => self.m.lib.albums[usize::from(a)].name.get(),
            Some(Detail::Artist(a)) => self.m.lib.artists[usize::from(a)].name.get(),
            Some(Detail::Genre(g)) => self.m.lib.genres[usize::from(g)].name.get(),
            Some(Detail::Playlist(k)) => playlist_title(self.m.pls[usize::from(k)].get()),
            Some(Detail::Radio) => b"Radio",
            Some(Detail::Queue) => b"Up Next",
            Some(Detail::Lyrics) => b"Lyrics",
            Some(Detail::Cloud) => self.cloud.as_ref().map_or(b"Spotify", |c| c.title()),
            None => {
                let tab = self.m.app().unwrap_or(Tab::Now);
                TAB_WORDS[TABS.iter().position(|&t| t == tab).unwrap_or(0)]
            }
        };
        let mut t = [0u8; 40];
        let tn = title.len().min(40);
        t[..tn].copy_from_slice(&title[..tn]);
        kit::large_title(f, cx, kit::BAND_TOP, &t[..tn], sum.get(), kit::tint::NOTES);
    }

    /// Now Playing (R805, the owner's pick N1): the deck whole (the record,
    /// the needle, the meters, the seek bar, the transport with shuffle and
    /// repeat on it), and the next two songs; nothing runs off the page.
    fn now_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        // R763: a station in the deck's place while one is up
        if let (None, Some(s)) = (self.m.playing, self.m.station) {
            // R1013 (the owner's pick H3): on the deck, as a song is
            if self.deck_failed() {
                return self.station_card(f, cx, top, s);
            }
            return self.station_deck(f, cx, top, s);
        }
        // R1030: a station the last played: on the deck, ready
        if self.m.playing.is_none() && self.m.cued_station {
            let name = crate::tuner::Station::read(self.m.tune.tuned.get()).name;
            let s = super::Station {
                phase: b'r',
                held: true,
                name: Text::of(name),
                title: Text::EMPTY,
                why: 0,
                status: 0,
            };
            return self.station_deck(f, cx, top, s);
        }
        // R1030: at rest, the last song played, held where it was
        let playing = self.m.playing.or_else(|| self.m.cued());
        let said = playing.and_then(|p| Some(self.m.song).filter(|s| s.n == Some(p.n)));
        // the black-glass deck, or the plain card on an old card
        let y = if self.deck_failed() {
            self.plain_card(f, cx, top, playing, said, false);
            self.mode_keys(f, cx, 138, (MARGIN, (WIDE - 8) / 2, 44));
            190
        } else {
            self.deck(f, cx, top, playing, said);
            super::DECK + 2
        };
        self.next_card(f, cx, top, y)
    }

    /// Shuffle and repeat at `y`, each `w` by `h`, the first at `x` and the
    /// second the same from the card's other side; lit while on.
    fn mode_keys(&mut self, f: &mut Frame, cx: &Ctx, y: u16, (x, w, h): (u16, u16, u16)) {
        let (shuffle, repeat) = self.m.modes;
        let word: &[u8] = if repeat == 2 { b"REPEAT 1" } else { b"REPEAT" };
        self.mode_key(
            f,
            cx,
            Rect::new(x, y, w, h),
            b"SHUFFLE",
            H::of(Target::Shuffle),
            shuffle,
        );
        self.mode_key(
            f,
            cx,
            Rect::new(W - x - w, y, w, h),
            word,
            H::of(Target::Repeat),
            repeat != 0,
        );
    }

    /// The place in the queue of the next song, and how many are left.
    fn left(&self) -> (usize, usize) {
        let after = usize::from(self.m.qat) + 1;
        (after, usize::from(self.m.qlen).saturating_sub(after))
    }

    /// What is ahead in the queue, "9 songs, 42 min", in capitals for a
    /// label: its length in `out`. The time only when every song's is known.
    fn ahead(&self, out: &mut [u8; 48], label: bool) -> usize {
        let (after, left) = self.left();
        let mut secs = 0;
        let mut known = left > 0;
        for &q in &self.m.queue[after.min(FILES)..(after + left).min(FILES)] {
            let s = self.m.lib.songs.get(usize::from(q));
            let s = s.filter(|_| q < self.m.lib.n).map_or(0, |s| s.secs);
            known &= s > 0;
            secs += u32::from(s);
        }
        let (mut a, mut b, mut c) = ([0u8; 4], [0u8; 4], [0u8; 4]);
        let mins = secs.div_ceil(60) as usize;
        let hours: &[&[u8]] = &[b", ", num(mins / 60, &mut a), b" hr"];
        let rest: &[&[u8]] = &[
            if mins < 60 { b", " } else { b" " },
            num(mins % 60, &mut b),
            b" min",
        ];
        let mut n = join(
            out,
            &[
                num(left, &mut c),
                plural(left.min(255) as u8, b" song", b" songs"),
            ],
        );
        if known && mins >= 60 {
            n += join(&mut out[n..], hours);
        }
        if known && (mins < 60 || !mins.is_multiple_of(60)) {
            n += join(&mut out[n..], rest);
        }
        if label {
            out[..n].make_ascii_uppercase();
        }
        n
    }

    /// What plays next on its own card from `y`: the next song whole, and
    /// the heading the way to all of them. One song since the band came to
    /// Now Playing (the owner 2026-12-18, "all full screen apps"): the deck
    /// is whole as he picked it (N1) and the page still fits, the rest a
    /// tap on UP NEXT away.
    #[optimize(size)]
    #[inline(never)]
    fn next_card(&mut self, f: &mut Frame, cx: &Ctx, top: i32, y: u16) -> u16 {
        const ROW2: u16 = 44;
        const ROWS: usize = 1;
        let g = Rect::new(MARGIN, y, WIDE, 24 + ROWS as u16 * ROW2);
        self.s.panel(f, cx, g);
        let (after, left) = self.left();
        let head = Rect::new(g.x, g.y, g.w, 24);
        // R1039 (the owner, 2026-12-24: "in now playing radio stations say
        // that they are spotify"): a station LegacySync plays is live, no
        // Spotify queue after it
        let radio = self.m.hub_song.get().starts_with(b"radio:");
        let far = !self.m.hub_song.is_empty() && self.m.playing.is_some() && !radio;
        if left > 0 || far {
            let h = H::of(Target::UpNext);
            self.s.spot_at(head, h);
            if self.s.state(h) != KeyState::Rest
                && let Some(r) = self.s.screen(head)
            {
                kit::row_key(f, cx, r, self.s.state(h));
            }
        }
        crate::shared::text(f, top, g.x + 14, y + 18, cx.fonts.label, DIM, b"UP NEXT");
        if far && self.cloud_next(f, cx, Rect::new(g.x, g.y + 24, g.w, ROW2)) {
            if let Ok(ty) = u16::try_from(top + i32::from(y + 18)) {
                let all = b"ON SPOTIFY  >";
                kit::right(f, g.right() - 14, ty, cx.fonts.label, DIM, all);
            }
            return g.bottom();
        }
        if left == 0 {
            let playing = self.m.playing.is_some();
            crate::shared::text(
                f,
                top,
                g.x + 14,
                y + 52,
                cx.fonts.ui,
                DIM,
                if playing && radio {
                    b"Live radio: the station picks what plays"
                } else if playing && !self.m.hub_song.is_empty() {
                    b"Spotify on your PC picks the next song"
                } else if playing && self.m.modes.1 != 1 {
                    b"Nothing after this song"
                } else if playing {
                    b"The queue plays again from its start"
                } else {
                    b"Choose a song in Songs, Albums or Artists"
                },
            );
            return g.bottom();
        }
        let mut b = [0u8; 48];
        let mut n = self.ahead(&mut b, true);
        n += join(&mut b[n..], &[b"  >"]);
        if let Ok(ty) = u16::try_from(top + i32::from(y + 18)) {
            kit::right(f, g.right() - 14, ty, cx.fonts.label, DIM, &b[..n]);
        }
        for k in 0..left.min(ROWS) {
            let s = self.m.queue[after + k];
            let row = Rect::new(g.x, g.y + 24 + k as u16 * ROW2, g.w, ROW2);
            let h = H::of(Target::Queue(s));
            self.s.spot_at(row, h);
            let Some(r) = self.s.screen(row) else {
                continue;
            };
            if self.s.state(h) != KeyState::Rest {
                kit::row_key(f, cx, r, self.s.state(h));
            }
            if r.h != row.h {
                continue;
            }
            let song = (s < self.m.lib.n).then(|| &self.m.lib.songs[usize::from(s)]);
            let mut time = [0u8; 12];
            let tn = song
                .filter(|x| x.secs > 0)
                .map_or(0, |x| clock_of(u32::from(x.secs), &mut time));
            let title = match song {
                Some(x) if !x.title.get().is_empty() => x.title.get(),
                _ => self.files[0].name(usize::from(s)),
            };
            let artist = song.map_or(&b""[..], |x| {
                self.m.lib.artists[usize::from(x.artist)].name.get()
            });
            next_row(f, cx, r, title, artist, &time[..tn]);
        }
        g.bottom()
    }

    /// R1062 (a community ask the owner brought, 2026-12-24: synced
    /// lyrics from the `.lrc` files beside the songs, as LCG Jukebox shows
    /// them): the song's lines on one glass panel, the line sung bright near
    /// the middle, those before and after dim and fading toward the panel's
    /// ends. The words roll the whole time at the song's own speed, as a
    /// film's credits do ([`crate::lyrics::Roll`]; the owner's pick,
    /// 2026-12-25), and a line lights as the last one dims.
    /// A whole page, as today's players show lyrics: the agreed deck kept
    /// as it is (it fills Now Playing).
    fn lyrics_page(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        use crate::lyrics::{LIGHT_MS, ROW};
        let view = self.s.view;
        let g = Rect::new(MARGIN, 0, WIDE, view.h - 8);
        self.s.panel(f, cx, g);
        let top = i32::from(view.y);
        let playing = self.m.playing.or_else(|| self.m.cued());
        let has =
            playing.is_some_and(|p| self.m.lyrics.of == Some(p.n) && self.m.lyrics.count() > 0);
        let (Some(p), true) = (playing, has) else {
            crate::shared::text(
                f,
                top,
                g.x + 16,
                40,
                cx.fonts.ui,
                TEXT,
                b"No lyrics for this song",
            );
            for (k, line) in [
                &b"Synced lyrics come from an .lrc file"[..],
                b"with the song's own name, beside it",
                b"on the card (Song.mp3 and Song.lrc)",
            ]
            .into_iter()
            .enumerate()
            {
                let y = 72 + k as u16 * 24;
                crate::shared::text(f, top, g.x + 16, y, cx.fonts.label, DIM, line);
            }
            return g.bottom() + 8;
        };
        let ms = self.m.sung_ms(p, cx.ms);
        let l = &mut self.m.lyrics;
        let now = l.lit(ms);
        // (the page just opened: its line lit already)
        let opened = !l.roll.on;
        l.roll = l.roll.step(l, cx.ms, ms, p.held);
        let y = l.roll.px(l, cx.ms);
        l.roll.drawn = y;
        if now != l.shown {
            let lit_at = if opened {
                cx.ms.wrapping_sub(LIGHT_MS)
            } else {
                cx.ms
            };
            (l.was, l.shown, l.moved) = (l.shown, now, lit_at);
            // (each line's time and the song's as it came up, in the log:
            // the owner asked what it said of The Dance, and it said
            // nothing of when)
            if let Some(i) = now {
                let (mut a, mut b, mut c) = ([0u8; 20], [0u8; 20], [0u8; 20]);
                let mut t = Text::of(b"lyrics: line ");
                t.push(super::digits(i as u64 + 1, &mut a));
                t.push(b", its time ");
                t.push(super::digits(u64::from(l.time(i)), &mut b));
                t.push(b" ms, the song at ");
                t.push(super::digits(u64::from(ms), &mut c));
                self.m.said = t;
            }
        }
        let light = cx.ms.wrapping_sub(l.moved).min(LIGHT_MS) * 255 / LIGHT_MS;
        let l = &self.m.lyrics;
        let (row, mid) = (i32::from(ROW), i32::from(g.h / 2));
        let (inner_top, inner_bottom) = (i32::from(g.y) + 14, i32::from(g.bottom()) - 10);
        let first = ((y - mid) / row).max(0) as usize;
        for i in first..l.count() {
            let from = i as i32 * row - y;
            let base = mid + from + 8;
            // (in and out through the last of the panel's ends, never popping)
            let edge = (base - 22 - inner_top).min(inner_bottom - base - 6);
            if edge <= 0 {
                if from > 0 {
                    break;
                }
                continue;
            }
            let edge = edge.min(40) as u32;
            let words = l.line(i);
            let words: &[u8] = if words.is_empty() {
                b"\xE2\x99\xAA"
            } else {
                words
            };
            let lit = if l.shown == Some(i) {
                light
            } else if l.was == Some(i) {
                255 - light
            } else {
                0
            };
            // dimmer the further from the middle
            let dim = 0xCC - (0x24 * from.unsigned_abs() / u32::from(ROW)).min(0x90);
            // (a long line whole in the small letters before one cut)
            let room = g.w - 32;
            let large = if cx.fonts.title.width(words) <= room {
                cx.fonts.title
            } else {
                cx.fonts.ui
            };
            let Ok(at) = u16::try_from(base) else {
                continue;
            };
            for (font, ink, a) in [
                (cx.fonts.ui, DIM, dim * (255 - lit) / 255),
                (large, TEXT, lit),
            ] {
                // (sixteen shades: letters are kept made by their color,
                // and one of its own at each step made 47 a frame again)
                let a = (a * edge / 40 + 8) / 17 * 17;
                if a > 7 {
                    let ink = ink & 0x00FF_FFFF | a << 24;
                    crate::shared::fitted(f, top, g.x + 16, at, font, ink, words, room);
                }
            }
        }
        g.bottom() + 8
    }

    /// Everything that plays next (R805), each held for its menu: play it
    /// next, take it out, move it.
    fn queue_page(&mut self, f: &mut Frame, cx: &Ctx) -> u16 {
        let top = i32::from(self.s.view.y) - self.s.list.offset();
        let (after, left) = self.left();
        if left == 0 {
            crate::shared::text(
                f,
                top,
                MARGIN + 4,
                30,
                cx.fonts.ui,
                DIM,
                b"Nothing after this song",
            );
            return 48;
        }
        let g = Rect::new(LX, 0, LW, left as u16 * ROW + 8);
        self.s.panel(f, cx, g);
        for k in 0..left {
            let s = self.m.queue[after + k];
            let row = Rect::new(g.x, g.y + 4 + k as u16 * ROW, g.w, ROW);
            self.song_row(f, cx, row, s, H::of(Target::Queue(s)), false);
        }
        g.bottom() + 8
    }

    fn mode_key(&mut self, f: &mut Frame, cx: &Ctx, r: Rect, word: &[u8], h: H, on: bool) {
        self.s.spot_at(r, h);
        if let Some(s) = self.s.screen(r) {
            let st = match self.s.state(h) {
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
    pub fn song_row(&mut self, f: &mut Frame, cx: &Ctx, row: Rect, s: u8, h: H, track: bool) {
        if !self.near(row) {
            return;
        }
        self.s.spot_at(row, h);
        let Some(r) = self.s.screen(row) else { return };
        let playing = self.m.playing.is_some_and(|p| p.n == s);
        let st = self.s.state(h);
        if st != KeyState::Rest || playing {
            kit::row_key(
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
        let song = (s < self.m.lib.n).then(|| &self.m.lib.songs[usize::from(s)]);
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
            self.m.lib.artists[usize::from(x.artist)].name.get()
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
    pub fn near(&self, r: Rect) -> bool {
        let off = self.s.list.offset();
        let y = i32::from(r.y);
        y + i32::from(r.h) > off - 2 * i32::from(ROW)
            && y < off + i32::from(self.s.view.h) + 2 * i32::from(ROW)
    }

    /// The opened playlist's songs (none until the card's answer).
    fn playlist_songs(&self, out: &mut [u8; FILES]) -> usize {
        if self.m.pls_read != Got::Yes {
            return 0;
        }
        let n = usize::from(self.m.pls_n);
        out[..n].copy_from_slice(&self.m.pls_songs[..n]);
        n
    }

    /// The songs (by title) matching the search: its words in the title,
    /// the artist, the album or the genre, case ignored; how many.
    pub fn searched(&self, out: &mut [u8; FILES]) -> usize {
        let q = &self.m.query[..self.m.query_n];
        let holds = |hay: &[u8]| {
            !q.is_empty()
                && hay.len() >= q.len()
                && hay.windows(q.len()).any(|w| w.eq_ignore_ascii_case(q))
        };
        let mut n = 0;
        for &s in &self.m.lib.by_title[..usize::from(self.m.lib.n)] {
            let x = &self.m.lib.songs[usize::from(s)];
            fn name(g: &[Group], k: u8) -> &[u8] {
                g.get(usize::from(k)).map_or(&b""[..], |g| g.name.get())
            }
            if holds(x.title.get())
                || holds(name(&self.m.lib.artists, x.artist))
                || holds(name(&self.m.lib.albums, x.album))
                || holds(name(&self.m.lib.genres, x.genre))
            {
                out[n] = s;
                n += 1;
            }
        }
        n
    }

    /// A made sleeve's two colors, from its name.
    pub fn made(&self, al: u8) -> (Argb, Argb) {
        let name = self.m.lib.albums[usize::from(al)].name;
        let h = name.get().iter().fold(2_166_136_261u32, |h, &c| {
            (h ^ u32::from(c)).wrapping_mul(16_777_619)
        });
        // eight deep, glassy colors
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
        (C[(h % 8) as usize], C[(h >> 3) as usize % 8])
    }

    /// A made sleeve for an album with no cover read: two colors from its
    /// name (the same album, the same sleeve), its initial large, glass's
    /// sheen over its top half, the chosen one ringed.
    pub fn sleeve(&mut self, f: &mut Frame, cx: &Ctx, r: Rect, al: u8, st: KeyState) {
        let Some(s) = self.s.screen(r) else { return };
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
        let y = i32::from(self.s.view.y) + i32::from(r.y) - self.s.list.offset();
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
        let name = self.m.lib.albums[usize::from(al)].name;
        let name = name.get();
        let (a, b) = self.made(al);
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
            kit::centred(
                f,
                s,
                s.y + s.h / 2 + 14,
                cx.fonts.title,
                kit::keep(0xE6FF_FFFF),
                &[c],
            );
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
        let y = 0;
        if self.m.lib.got != Got::Yes {
            return self.reading(f, cx, top, y);
        }
        let n = usize::from(self.m.lib.nr);
        let g = Rect::new(LX, y, LW, n as u16 * ROW + 8);
        self.s.panel(f, cx, g);
        for i in 0..n {
            let a = self.m.lib.artist_order[i];
            let row = Rect::new(g.x, g.y + 4 + i as u16 * ROW, g.w, ROW);
            if !self.near(row) {
                continue;
            }
            let h = H::of(Target::Artist(a));
            self.s.spot_at(row, h);
            let Some(r) = self.s.screen(row) else {
                continue;
            };
            let st = self.s.state(h);
            if st != KeyState::Rest {
                kit::row_key(f, cx, r, st);
            }
            if r.h != row.h {
                continue;
            }
            let ar = self.m.lib.artists[usize::from(a)];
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
        let y = 0;
        if self.m.lib.got != Got::Yes {
            return self.reading(f, cx, top, y);
        }
        let n = usize::from(self.m.lib.ng);
        let g = Rect::new(LX, y, LW, n as u16 * ROW + 8);
        self.s.panel(f, cx, g);
        for i in 0..n {
            let ge = self.m.lib.genre_order[i];
            let row = Rect::new(g.x, g.y + 4 + i as u16 * ROW, g.w, ROW);
            if !self.near(row) {
                continue;
            }
            let h = H::of(Target::Genre(ge));
            self.s.spot_at(row, h);
            let Some(r) = self.s.screen(row) else {
                continue;
            };
            let st = self.s.state(h);
            if st != KeyState::Rest {
                kit::row_key(f, cx, r, st);
            }
            if r.h != row.h {
                continue;
            }
            let gr = self.m.lib.genres[usize::from(ge)];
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
        // the dial's 121 KB let go off the tuner (R1023)
        if d != Detail::Radio
            && let (Some(dial), Some(pics)) = (self.m.dial.take(), cx.pics)
        {
            dial.0.iter().chain(&dial.1).for_each(|&p| pics.free(p));
        }
        let mut songs = [0u8; FILES];
        let n = match d {
            Detail::Album(a) => self.m.lib.album_songs(a, &mut songs),
            Detail::Artist(a) => self.m.lib.artist_songs(a, &mut songs),
            Detail::Genre(g) => self.m.lib.genre_songs(g, &mut songs),
            Detail::Playlist(_) => self.playlist_songs(&mut songs),
            Detail::Radio => return self.tuner_page(f, cx),
            Detail::Queue => return self.queue_page(f, cx),
            Detail::Lyrics => return self.lyrics_page(f, cx),
            Detail::Cloud => return self.cloud_page(f, cx, LX, LW),
        };
        let y = if let Detail::Album(a) = d {
            let side = kit::MUSIC_ALBUM;
            self.sleeve(f, cx, Rect::new(MARGIN, 0, side, side), a, KeyState::Rest);
            self.sleeves_end(cx, &[a]);
            let kw = WIDE - side - 16;
            self.s.word_key(
                f,
                cx,
                Rect::new(MARGIN + 148, 20, kw, 44),
                b"PLAY",
                H::of(Target::PlayAll),
            );
            self.s.word_key(
                f,
                cx,
                Rect::new(MARGIN + 148, 76, kw, 44),
                b"SHUFFLE",
                H::of(Target::ShuffleAll),
            );
            148
        } else {
            let kw = (WIDE - 8) / 2;
            self.s.word_key(
                f,
                cx,
                Rect::new(MARGIN, 0, kw, 44),
                b"PLAY",
                H::of(Target::PlayAll),
            );
            self.s.word_key(
                f,
                cx,
                Rect::new(MARGIN + kw + 8, 0, kw, 44),
                b"SHUFFLE",
                H::of(Target::ShuffleAll),
            );
            60
        };
        let g = Rect::new(LX, y, LW, n as u16 * ROW + 8);
        self.s.panel(f, cx, g);
        let album = matches!(d, Detail::Album(_));
        for (i, &s) in songs[..n].iter().enumerate() {
            let row = Rect::new(g.x, g.y + 4 + i as u16 * ROW, g.w, ROW);
            self.song_row(f, cx, row, s, H::of(Target::Song(s)), album);
        }
        g.bottom() + 8
    }

    pub fn reading(&self, f: &mut Frame, cx: &Ctx, top: i32, y: u16) -> u16 {
        let words: &[u8] = match self.m.lib.got {
            Got::Failed => b"The card's songs can't be read",
            _ => b"Reading the songs on the card",
        };
        crate::shared::text(f, top, MARGIN + 4, y + 30, cx.fonts.ui, DIM, words);
        y + 48
    }

    /// The order a list plays in, from song `s` of it: Songs by title, an
    /// album by track, an artist album by album; each with its artist for
    /// the shuffle's spread. Sent to the OS's queue (`CARDQUEUE`).
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn queue_from(&mut self, s: u8) {
        let mut songs = [0u8; FILES];
        let n = match self.m.detail {
            Some(Detail::Album(a)) => self.m.lib.album_songs(a, &mut songs),
            Some(Detail::Artist(a)) => self.m.lib.artist_songs(a, &mut songs),
            Some(Detail::Genre(g)) => self.m.lib.genre_songs(g, &mut songs),
            Some(Detail::Playlist(_)) => self.playlist_songs(&mut songs),
            Some(Detail::Radio | Detail::Queue | Detail::Cloud | Detail::Lyrics) => 0,
            None if self.m.query_n > 0 => self.searched(&mut songs),
            None if self.flowing() => {
                let al = self.facing().unwrap_or(0);
                self.m.lib.album_songs(al, &mut songs)
            }
            None => self.songs_order(&mut songs),
        };
        for (k, &x) in songs[..n].iter().enumerate() {
            let artist = self.m.lib.songs.get(usize::from(x)).map_or(0, |s| s.artist);
            self.m.qsend[k] = [x, artist];
        }
        self.m.qn = n as u8;
        self.m.want = Some(Want::Queue(s));
    }

    /// One step of a held Back or Next: the needle moved by the step's
    /// seconds, told to the player, shown at once.
    pub fn scrub_step(&mut self, ahead: bool, steps: u16) {
        let Some(n) = self.m.playing.map(|p| p.n) else {
            return;
        };
        let known = self.song_total(n);
        let Some(p) = self.m.playing.as_mut() else {
            return;
        };
        let total = known.max(if p.part > 0 {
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
        p.ms = total * u32::from(part);
        p.secs = p.ms / 1000;
        self.m.want = Some(Want::Seek(part));
    }

    /// The app's own targets acted on (the rest are the page's).
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn app_act(&mut self, h: H) -> Option<super::Reply> {
        use super::Reply;
        if h == H::MENU {
            // a song row in the D-pad's focus: the menu is its (R763)
            let at = self.s.fsel.and_then(H::music);
            self.m.mtarget = at.filter(|t| match *t {
                Target::Song(_) | Target::Queue(_) => true,
                Target::Cloud(i) => self.cloud_hold(i),
                _ => false,
            });
            self.m.menu.open();
            return Some(Reply::Redraw);
        }
        let t = h.music()?;
        if let Some(r) = self.cloud_act(t) {
            return Some(r);
        }
        if matches!(
            t,
            Target::Band(_)
                | Target::TuneSave
                | Target::Near(_)
                | Target::Jump(_)
                | Target::Tuner
                | Target::Dial
        ) {
            let now = self.m.tune.now;
            return Some(self.tuner_act(t, now));
        }
        Some(match t {
            Target::Tab(k) => {
                if let Some(&t) = TABS.get(usize::from(k)) {
                    self.app_tab(t);
                }
                Reply::Redraw
            }
            Target::Song(s) => {
                self.queue_from(s);
                Reply::Redraw
            }
            Target::SongSort => {
                self.songs_act(None);
                Reply::Redraw
            }
            Target::SongOnly(bit) => {
                self.songs_act(Some(bit));
                Reply::Redraw
            }
            Target::Star(k) => {
                // (kept as the page is drawn: an event has no store)
                self.m.rate_to = self.m.playing.map(|p| (p.n, k));
                Reply::Redraw
            }
            Target::Lyrics => {
                self.m.detail = Some(Detail::Lyrics);
                self.m.lyrics.shown = None;
                self.m.lyrics.was = None;
                self.m.lyrics.roll = crate::lyrics::Roll::EMPTY;
                self.s.list.top();
                self.s.fsel = None;
                Reply::Redraw
            }
            Target::UpNext => {
                self.m.detail = Some(Detail::Queue);
                self.s.list.top();
                self.s.fsel = None;
                Reply::Redraw
            }
            Target::Queue(s) => {
                self.m.want = Some(Want::Song(s));
                Reply::Redraw
            }
            Target::Album(a) => {
                self.m.detail = Some(Detail::Album(a));
                self.s.list.top();
                self.s.fsel = None;
                Reply::Redraw
            }
            Target::Artist(a) => {
                self.m.detail = Some(Detail::Artist(a));
                self.s.list.top();
                self.s.fsel = None;
                Reply::Redraw
            }
            Target::Search => {
                self.app_tab(Tab::Songs);
                self.m.searching = true;
                self.s.fsel = None;
                Reply::Redraw
            }
            Target::FindEnd => {
                self.find_end();
                Reply::Redraw
            }
            // R763's Open URL: the line typed again, a kept station
            // played, the station card's pause and stop
            // R1025: the search and the address each their own line
            Target::Url | Target::Address => {
                // (each its own line: the address the station's, the
                // search the last one typed)
                let address = t == Target::Address;
                (self.m.typing_url, self.m.address) = (true, address);
                Reply::Redraw
            }
            // (a saved station tuned: its sleeve first, its place kept)
            Target::Station(k) => {
                let now = self.m.tune.now;
                self.m.tune.set(crate::tuner::Band::Saved, u32::from(k));
                self.m.tune.turned = Some(now.wrapping_sub(crate::tuner::SETTLE_MS));
                Reply::Animate
            }
            Target::Radio(0) => {
                self.m.want = Some(Want::Pause);
                Reply::Redraw
            }
            Target::Radio(_) => {
                self.m.want = Some(Want::Stop);
                Reply::Redraw
            }
            Target::Genre(g) => {
                self.m.detail = Some(Detail::Genre(g));
                self.s.list.top();
                self.s.fsel = None;
                Reply::Redraw
            }
            Target::Playlist(k) => {
                self.m.detail = Some(Detail::Playlist(k));
                self.m.pls_for = Some(k);
                self.m.pls_read = Got::No;
                self.m.pls_n = 0;
                self.s.list.top();
                self.s.fsel = None;
                Reply::Redraw
            }
            Target::PlayAll | Target::ShuffleAll => {
                let mut songs = [0u8; FILES];
                let n = match self.m.detail {
                    Some(Detail::Album(a)) => self.m.lib.album_songs(a, &mut songs),
                    Some(Detail::Artist(a)) => self.m.lib.artist_songs(a, &mut songs),
                    Some(Detail::Genre(g)) => self.m.lib.genre_songs(g, &mut songs),
                    Some(Detail::Playlist(_)) => self.playlist_songs(&mut songs),
                    Some(Detail::Radio | Detail::Queue | Detail::Cloud | Detail::Lyrics) | None => {
                        0
                    }
                };
                if n == 0 {
                    return Some(Reply::Nothing);
                }
                if t == Target::ShuffleAll && !self.m.modes.0 {
                    self.m.modes.0 = true;
                    self.m.after_queue = Some(Want::Shuffle(true));
                } else if t == Target::PlayAll && self.m.modes.0 {
                    self.m.modes.0 = false;
                    self.m.after_queue = Some(Want::Shuffle(false));
                }
                // shuffled, any song may lead: the OS's queue is shuffled
                // from the first, which the shuffle keeps first
                self.queue_from(songs[0]);
                Reply::Redraw
            }
            Target::Shuffle => {
                self.m.modes.0 = !self.m.modes.0;
                self.m.want = Some(Want::Shuffle(self.m.modes.0));
                Reply::Redraw
            }
            Target::Repeat => {
                self.m.modes.1 = (self.m.modes.1 + 1) % 3;
                self.m.want = Some(Want::Repeat(self.m.modes.1));
                Reply::Redraw
            }
            Target::Seek => Reply::Nothing,
            // From the page: the Music app's own program, opened by the
            // shell in depth (R763: an app opens the same from anywhere)
            Target::Full if !self.m.alone() => {
                Reply::Open(super::Place::App(rp_app::system::MUSIC))
            }
            Target::Full => Reply::Nothing,
            Target::Library => Reply::Open(super::Place::MusicLibrary),
            _ => return None,
        })
    }

    /// The seek bar's part at screen x (thousandths).
    pub fn seek_part(&self, x: u16) -> u16 {
        let g = super::seek_groove();
        (u32::from(x.saturating_sub(g.x).min(g.w)) * 1000 / u32::from(g.w.max(1))) as u16
    }

    /// Whether the D-pad's left and right step the needle (the seek bar
    /// focused) or a letter (Songs).
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn app_side_key(&mut self, right: bool, ms: u32) -> bool {
        // the volume a step at a time (R764): 4 of the codec's 1 dB steps
        if self.s.fsel == Some(H::of(Target::Volume)) {
            let v = self.m.volume.unwrap_or(0);
            self.set_volume(if right {
                v.saturating_add(4).min(100)
            } else {
                v.saturating_sub(4)
            });
            return true;
        }
        if self.s.fsel == Some(H::of(Target::Seek)) {
            if let Some(p) = self.m.playing {
                let part = if right {
                    p.part.saturating_add(50).min(999)
                } else {
                    p.part.saturating_sub(50)
                };
                self.m.want = Some(Want::Seek(part));
            }
            return true;
        }
        // a letter at a time from a song (or nothing focused)
        if self.flowing() {
            let n = self.m.lib.na;
            if self.m.flow.turn(if right { 1 } else { -1 }, n, ms) {
                self.s.fsel = None;
                self.s.list.top();
            }
            return true;
        }
        self.by_letter()
            && matches!(
                self.s.fsel.map(H::music),
                None | Some(Some(Target::Song(_)))
            )
            && self.letter_turn(right, ms)
    }
}

pub fn plural(n: u8, one: &'static [u8], many: &'static [u8]) -> &'static [u8] {
    if n == 1 { one } else { many }
}

/// The menu's actions on every screen of the Music app as its own program
/// (R763; docs/design/music-wm-parity.md: Windows Media Player's Stop,
/// Update Library and Properties, as the apps' menu's rows).
const ACTIONS: [rp_app::menu::Action<'static>; 7] = [
    rp_app::menu::Action::new(b"Stop", b"the song ended, back to its start"),
    rp_app::menu::Action::new(b"Read the card again", b"songs added since"),
    rp_app::menu::Action::new(b"Song details", b"its tags, length and cover"),
    rp_app::menu::Action::new(b"Clear the queue", b"every song after this one"),
    rp_app::menu::Action::new(
        b"Save queue as playlist",
        b"kept on the card, for any player",
    ),
    rp_app::menu::Action::new(b"Radio", b"stations by genre and place, or an address"),
    rp_app::menu::Action::new(b"Find missing covers", b"looked up online"),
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
const SONG_ACTIONS: [rp_app::menu::Action<'static>; 6] = [
    rp_app::menu::Action::new(b"Play", b"this song now"),
    rp_app::menu::Action::new(b"Play next", b"after the song playing"),
    rp_app::menu::Action::new(b"Add to queue", b"at the queue's end"),
    rp_app::menu::Action::new(b"Song details", b"its tags, length and cover"),
    rp_app::menu::Action::new(b"Delete from card", b"asked first"),
    rp_app::menu::Action::new(b"Its album", b"every song on it"),
];

/// The delete's confirm panel and its keys (Delete right, Cancel left).
const CONFIRM: Rect = Rect::new(MARGIN, 200, WIDE, 190);

/// The confirm's key: Delete (`yes`) or Cancel.
pub fn confirm_key(yes: bool) -> Rect {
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

/// A row of Now Playing's Up Next card: a song, who it is by, its length.
pub fn next_row(f: &mut Frame, cx: &Ctx, r: Rect, title: &[u8], artist: &[u8], time: &[u8]) {
    // (one line in the row's middle when the artist isn't known)
    let ty = if artist.is_empty() { 28 } else { 20 };
    let wide = r.w - 92;
    kit::fitted(f, r.x + 14, r.y + ty, cx.fonts.ui, TEXT, title, wide);
    kit::fitted(f, r.x + 14, r.y + 37, cx.fonts.label, DIM, artist, wide);
    kit::right(f, r.right() - 14, r.y + 27, cx.fonts.label, DIM, time);
}

/// A held row of Up Next's menu.
const QUEUE_ACTIONS: [rp_app::menu::Action<'static>; 6] = [
    rp_app::menu::Action::new(b"Play", b"this song now"),
    rp_app::menu::Action::new(b"Play next", b"after the song playing"),
    rp_app::menu::Action::new(b"Remove from queue", b"the song stays on the card"),
    rp_app::menu::Action::new(b"Song details", b"its tags, length and cover"),
    rp_app::menu::Action::new(b"Move up", b"one place earlier"),
    rp_app::menu::Action::new(b"Move down", b"one place later"),
];

/// A playlist's name as shown: its file's, without the extension.
pub fn playlist_title(name: &[u8]) -> &[u8] {
    name.iter()
        .rposition(|&c| c == b'.')
        .map_or(name, |at| &name[..at])
}

/// The songs a library keeps ratings for (5 bytes each in the store).
pub const RATED: usize = FILES;

fn x_in(r: Rect, x: u16, y: u16) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// A held Back or Next's step (ms), and the song it moves: 5 s a step for
/// the first 2 s held, 20 s after (R763: Windows Media Player's fast
/// forward ran at one speed; today's players speed up the longer it is
/// held, so a long song is crossed in seconds and a near spot found).
pub const SCRUB_MS: u32 = 250;
const SCRUB_SLOW_SECS: u32 = 5;
const SCRUB_FAST_SECS: u32 = 20;
const SCRUB_SLOW_STEPS: u16 = 8;

/// How long a row is held for its menu (ms): Windows Mobile's tap-and-hold
/// drew a ring of dots for about a second; today's phones open at about
/// half that, which a stylus's steady tip allows too.
pub const HOLD_MS: u32 = 500;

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
        options: &[
            b"Now Playing",
            b"Songs",
            b"Albums",
            b"Artists",
            b"Genres",
            b"Lists",
        ],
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

impl<H: Host> View<'_, H> {
    /// The player's sound settings as [`Want::Sound`]'s one number.
    fn sound(&self) -> u8 {
        let p = &self.m.mprefs;
        p[SET_LEVEL].min(2) + 3 * (p[SET_EQ].min(3) + 4 * p[SET_TUNE].min(1))
    }
}

impl<H: Host> View<'_, H> {
    /// Whether the time shown is the time left (the Music app's Settings).
    pub fn time_left(&self) -> bool {
        self.m.alone() && self.m.mprefs[SET_TIME] == 1
    }

    /// The Music app as its own program drawn (R763): a menu page, or the
    /// app with the menu's key and sheet over it. Always drawn here.
    pub fn music_alone_draw(&mut self, f: &mut Frame, cx: &Ctx) -> bool {
        use rp_app::menu::{self, Pick};
        if !self.m.mprefs_read {
            self.m.mprefs_read = true;
            if menu::load(cx, b"Music", &mut self.m.mprefs) {
                let t = usize::from(self.m.mprefs[SET_OPENS]).min(OPENS.len() - 1);
                if !core::mem::take(&mut self.m.library_first) {
                    self.m.app = Some(OPENS[t]);
                }
                // the player starts by song after a restart: told once
                if self.sound() != 0 {
                    self.m.after_queue = Some(Want::Sound(self.sound()));
                }
            }
        }
        (self.m.mprefs[SET_SHUFFLE], self.m.mprefs[SET_REPEAT]) =
            (u8::from(self.m.modes.0), self.m.modes.1.min(2));
        // the sleep timer as the player has it: Off once it has run out
        if self.m.sleep.is_none() || self.m.mprefs[SET_SLEEP] == 0 {
            self.m.mprefs[SET_SLEEP] = match self.m.sleep {
                None => 0,
                Some(m) => SLEEP_MINS.iter().position(|&c| c >= m).unwrap_or(5) as u8,
            };
        }
        let tint = kit::tint::NOTES;
        match self.m.mpage {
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
                    &self.m.mprefs,
                    self.m.mfocus,
                    &mut self.m.mrows,
                    &mut self.m.mscroll,
                );
                return true;
            }
            Some(Pick::Action(_)) => {
                self.details_page(f, cx);
                return true;
            }
            None => {}
        }
        self.m.app = self.m.app().or(Some(Tab::Now));
        self.s.tall = self.app_draw(f, cx);
        self.s.list.fit(self.s.tall, self.s.view.h);
        // the ⋯ on every page where nothing of the page lies under it
        // (R864); where something does, the page's own place for it is the
        // owner's pick from R864's sheet
        let free = self.m.detail.is_some()
            || self
                .s
                .dots
                .each()
                .all(|(r, h)| h == H::MENU || r.intersect(&menu::MORE).w == 0);
        self.m.menu.keyed(free);
        if free && self.s.dots.find(H::MENU).is_none() {
            self.s.dots.add(menu::MORE, H::MENU);
        }
        self.s.focus_ring(f);
        if let Some(s) = self.m.confirm_del {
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
                .m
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
        if self.m.naming {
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
            rp_app::typed::Typed {
                r: Rect::new(r.x + 8, r.y + 30, r.w - 16, 42),
                words: &self.m.pl_name[..self.m.pl_name_n],
                hint: b"Its name",
                on: true,
                black: false,
                word: None,
            }
            .draw(f, cx.fonts, cx.look.light);
        }
        self.m.menu.key(f, cx);
        let (mut w, mut all) = ([0u8; 40], ACTIONS);
        all[6].note = match self.m.sweep.filter(|s| s.one.is_none()) {
            Some(s) => s.says(&mut w),
            None => ACTIONS[6].note,
        };
        let actions: &[rp_app::menu::Action] = match self.m.mtarget {
            Some(Target::Song(_)) => &SONG_ACTIONS,
            Some(Target::Queue(_)) => &QUEUE_ACTIONS,
            Some(Target::Cloud(_)) => &crate::cloud_view::CLOUD_ACTIONS,
            _ if matches!(self.m.detail, Some(Detail::Playlist(_))) => &PLAYLIST_ACTIONS,
            _ => &all,
        };
        self.m.menu.draw(f, cx, actions, b"Music");
        true
    }

    /// A song's rating key: its title and length hashed (FNV-1a), never 0.
    fn rating_key(&self, s: u8) -> Option<u32> {
        let x = self
            .m
            .lib
            .songs
            .get(usize::from(s))
            .filter(|_| s < self.m.lib.n)?;
        let mut h: u32 = 0x811C_9DC5;
        for &b in x.title.get().iter().chain(&x.secs.to_le_bytes()) {
            h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
        Some(h.max(1))
    }

    /// Song `s`'s stars (0: not rated).
    pub fn rating(&self, s: u8) -> u8 {
        let Some(k) = self.rating_key(s) else {
            return 0;
        };
        self.m.ratings.iter().find(|r| r.0 == k).map_or(0, |r| r.1)
    }

    /// Song `s` rated `stars` (0 clears it), kept in the store at once.
    pub fn rate(&mut self, s: u8, stars: u8, cx: &Ctx) {
        let Some(k) = self.rating_key(s) else { return };
        let stars = stars.min(5);
        let slot = self
            .m
            .ratings
            .iter()
            .position(|r| r.0 == k)
            .or_else(|| self.m.ratings.iter().position(|r| r.0 == 0));
        let Some(i) = slot else { return };
        self.m.ratings[i] = if stars == 0 { (0, 0) } else { (k, stars) };
        self.m.rated = self.m.rated.wrapping_add(1);
        let mut b = [0u8; RATED * 5];
        for (i, r) in self.m.ratings.iter().enumerate() {
            b[i * 5..i * 5 + 4].copy_from_slice(&r.0.to_le_bytes());
            b[i * 5 + 4] = r.1;
        }
        let _ = rp_app::menu::save(cx, b"Music ratings", &b);
    }

    /// The ratings read from the store once.
    pub fn read_ratings(&mut self, cx: &Ctx) {
        if self.m.ratings_read {
            return;
        }
        self.m.ratings_read = true;
        let mut b = [0u8; RATED * 5];
        if rp_app::menu::load(cx, b"Music ratings", &mut b) {
            for (i, r) in self.m.ratings.iter_mut().enumerate() {
                let k = u32::from_le_bytes([b[i * 5], b[i * 5 + 1], b[i * 5 + 2], b[i * 5 + 3]]);
                *r = (k, b[i * 5 + 4].min(5));
            }
        }
    }

    /// The playing song's details (the menu's Song details: Windows Media
    /// Player's Properties), on the Settings page's layout.
    fn details_page(&mut self, f: &mut Frame, cx: &Ctx) {
        self.read_ratings(cx);
        self.m.rating_row = None;
        self.m.cover_row = None;
        let tint = kit::tint::NOTES;
        let mut y = rp_app::menu::settings_title(f, cx, b"Song details", tint);
        y = rp_app::menu::setting_section(f, cx, y, b"THE SONG", tint);
        let held = match self.m.mtarget {
            Some(Target::Song(s) | Target::Queue(s)) => Some(s),
            _ => None,
        };
        let Some(n) = held.or(self.m.playing.map(|p| p.n)) else {
            let _ = rp_app::menu::setting_row(f, cx, y, b"Nothing is playing", b"", false);
            return;
        };
        let said = (self.m.song.n == Some(n)).then_some(&self.m.song);
        let lib = self
            .m
            .lib
            .songs
            .get(usize::from(n))
            .filter(|_| n < self.m.lib.n);
        let mut time = [0u8; 12];
        let tn = lib.map_or(0, |s| clock_of(u32::from(s.secs), &mut time));
        let mut tb = [0u8; 4];
        let track: &[u8] = match lib.map(|s| s.track).filter(|&t| t > 0) {
            Some(t) => num(usize::from(t), &mut tb),
            None => b"",
        };
        // the player's words for the song playing, else the library's
        fn group(g: &[Group], k: Option<u8>) -> &[u8] {
            k.and_then(|k| g.get(usize::from(k)))
                .map_or(&b""[..], |x| x.name.get())
        }
        let rows: [(&[u8], &[u8]); 5] = [
            (
                b"Title",
                said.map_or(lib.map_or(&b""[..], |s| s.title.get()), |s| s.title.get()),
            ),
            (
                b"Artist",
                said.map_or(group(&self.m.lib.artists, lib.map(|s| s.artist)), |s| {
                    s.artist.get()
                }),
            ),
            (
                b"Album",
                said.map_or(group(&self.m.lib.albums, lib.map(|s| s.album)), |s| {
                    s.album.get()
                }),
            ),
            (b"Track", track),
            (b"Length", &time[..tn]),
        ];
        for (word, value) in rows {
            let value = if value.is_empty() { &b"-"[..] } else { value };
            let _ = rp_app::menu::setting_row(f, cx, y, word, value, false);
            y += rp_app::menu::ROW_STEP;
        }
        // its cover: none in the song or on the card is looked up online
        // by a tap (R749; here since the card is K1's, R813)
        let album = match said {
            Some(s) => !s.album.get().is_empty(),
            None => lib.is_some_and(|s| {
                !self.m.lib.albums[usize::from(s.album)]
                    .name
                    .get()
                    .is_empty()
            }),
        };
        let mine = self.m.sweep.filter(|s| s.one == Some(n));
        let (cover, key): (&[u8], bool) = match (said.map(|s| s.kind), mine) {
            (Some(b'J'), _) => (b"In the song or on the card", false),
            (_, Some(s)) if s.find == super::Find::NoLink => {
                (b"No connection: dock the X51v", true)
            }
            (_, Some(s)) if s.at < s.of => (b"Looking it up", false),
            (_, Some(s)) => match s.last {
                super::Find::Idle => (b"On the card", false),
                super::Find::NotKept => (b"Found, the card did not keep it", true),
                _ => (b"None found online", true),
            },
            _ if !album => (b"The song names no album", false),
            _ => (b"Find online", true),
        };
        let on = self.m.detail_row == 0 && key;
        let r = rp_app::menu::setting_row(f, cx, y, b"Album cover", cover, on);
        self.m.cover_row = key.then_some((r, n));
        y += rp_app::menu::ROW_STEP;
        // its rating: a tap (or Enter) steps it, 5 back to none
        let stars: &[u8] = match self.rating(n) {
            0 => b"Not rated",
            1 => b"1 star",
            2 => b"2 stars",
            3 => b"3 stars",
            4 => b"4 stars",
            _ => b"5 stars",
        };
        let r = rp_app::menu::setting_row(f, cx, y, b"Rating", stars, !on);
        self.m.rating_row = Some((r, n));
    }

    /// The Music app as its own program's events before the app's own
    /// (R763): a menu page's, the menu's; `None` leaves the event to the
    /// app.
    pub fn music_alone_event(&mut self, e: Event, cx: &Ctx) -> Option<super::Reply> {
        use super::Reply;
        use rp_app::menu::{Answer, Pick};
        if let Some(page) = self.m.mpage {
            return Some(self.menu_page_event(page, e, cx));
        }
        // the hold that opened the menu lifts: the menu stays
        if self.m.held_open {
            match e {
                Event::PenUp { .. } => {
                    self.m.held_open = false;
                    return Some(Reply::Nothing);
                }
                Event::PenMove { .. } => return Some(Reply::Nothing),
                // (a tick while the stylus is still down ends nothing: the
                // lift after it closed the menu, or picked the row under it)
                Event::Tick => {}
                _ => self.m.held_open = false,
            }
        }
        let target = match self.m.mtarget {
            Some(Target::Song(s)) => Some((s, false)),
            Some(Target::Queue(s)) => Some((s, true)),
            _ => None,
        };
        let far = matches!(self.m.mtarget, Some(Target::Cloud(_)));
        let answer = self.m.menu.event(e);
        if !self.m.menu.is_open() && !matches!(answer, Answer::Picked(_)) && answer != Answer::Not {
            self.m.mtarget = None;
        }
        if let (true, Answer::Picked(Pick::Action(k))) = (far, answer) {
            self.m.mtarget = None;
            self.cloud_pick(usize::from(k));
            return Some(Reply::Animate);
        }
        if let (Some((s, queued)), Answer::Picked(Pick::Action(k))) = (target, answer) {
            let artist = self.m.lib.songs.get(usize::from(s)).map_or(0, |x| x.artist);
            match k {
                0 if queued => self.m.want = Some(Want::Song(s)),
                0 => self.queue_from(s),
                1 => self.m.want = Some(Want::After(s, artist)),
                2 if queued => self.m.want = Some(Want::Drop(s)),
                2 => self.m.want = Some(Want::Add(s, artist)),
                4 | 5 if queued => self.m.want = Some(Want::Shift(s, k == 4)),
                4 => {
                    // asked first: the file goes from the card for good
                    self.m.confirm_del = Some(s);
                    self.m.mtarget = None;
                    return Some(Reply::Redraw);
                }
                5 => {
                    let al = self.m.lib.songs.get(usize::from(s)).map(|x| x.album);
                    self.m.detail = al.map(Detail::Album);
                    self.s.list.top();
                    self.s.fsel = None;
                }
                _ => {
                    // its details (the target kept for the page)
                    self.m.mpage = Some(Pick::Action(2));
                    self.m.mfocus = None;
                    return Some(Reply::Redraw);
                }
            }
            self.m.mtarget = None;
            // the queue as the player now has it
            self.m.asked_player = false;
            return Some(Reply::Redraw);
        }
        match answer {
            Answer::Not => None,
            Answer::Nothing => Some(Reply::Nothing),
            Answer::Redraw => Some(Reply::Redraw),
            Answer::Picked(Pick::Action(3)) => {
                self.m.want = Some(Want::Clear);
                self.m.asked_player = false;
                Some(Reply::Redraw)
            }
            Answer::Picked(Pick::Action(0)) => {
                // stopped is back at the start: nothing to resume
                self.m.resume = None;
                self.m.want = Some(Want::Stop);
                Some(Reply::Redraw)
            }
            Answer::Picked(Pick::Action(1)) => {
                // the card walked again from its first song
                self.m.lib.got = Got::No;
                self.m.pls_got = Got::No;
                Some(Reply::Redraw)
            }
            // asked only here, on the user's own key: the artists' and
            // albums' names leave the device (security.md)
            Answer::Picked(Pick::Action(6)) => {
                if self.m.lib.n > 0 && self.m.sweep.is_none_or(|s| s.still()) {
                    self.m.sweep = Some(super::Sweep::over(self.m.lib.n));
                }
                Some(Reply::Redraw)
            }
            Answer::Picked(Pick::Action(5)) => {
                self.read_stations(cx);
                self.m.detail = Some(Detail::Radio);
                // R1014: the tuner, on what it held last (the saved first
                // time, if any are)
                let band = if self.m.tune.turned.is_none()
                    && self.m.tune.tuned.is_empty()
                    && self.m.stations.iter().any(|s| !s.is_empty())
                {
                    crate::tuner::Band::Saved
                } else {
                    self.m.tune.band
                };
                let at = self.m.tune.needle;
                self.show_band(band, at);
                self.s.list.top();
                self.s.fsel = None;
                Some(Reply::Redraw)
            }
            Answer::Picked(Pick::Action(4)) => {
                if let Some(Detail::Playlist(k)) = self.m.detail {
                    // taken away, back to Songs
                    self.m.pls_drop = Some(k);
                    self.m.detail = None;
                    self.m.pls_for = None;
                } else {
                    // a name typed for the queue, "Playlist n" to start
                    self.m.naming = true;
                    let mut d = [0u8; 4];
                    let k = super::join(
                        &mut self.m.pl_name,
                        &[b"Playlist ", num(usize::from(self.m.npls) + 1, &mut d)],
                    );
                    self.m.pl_name_n = k;
                }
                Some(Reply::Redraw)
            }
            Answer::Picked(p) => {
                self.m.mpage = Some(p);
                self.m.mscroll.top();
                self.m.mfocus = None;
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
        self.m.mpage = Some(rp_app::menu::Pick::Settings);
    }

    fn menu_page_event(&mut self, page: rp_app::menu::Pick, e: Event, cx: &Ctx) -> super::Reply {
        use super::Reply;
        let on_settings = page == rp_app::menu::Pick::Settings;
        let n = SETTINGS.len();
        let tap = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.m.mpage = None;
                return Reply::Redraw;
            }
            // Song details: its Rating row steps the stars (R763)
            Event::PenUp { .. } | Event::Key(Key::Enter)
                if !on_settings && self.m.rating_row.is_some() =>
            {
                let (r, s) = self.m.rating_row.unwrap_or((Rect::new(0, 0, 0, 0), 0));
                let on_cover = self.m.cover_row.filter(|c| match e {
                    Event::PenUp { x, y } => x_in(c.0, x, y),
                    _ => self.m.detail_row == 0,
                });
                if let Some((_, s)) = on_cover {
                    self.m.detail_row = 0;
                    if self.m.sweep.is_none_or(|s| s.still()) {
                        self.m.sweep = Some(super::Sweep::of_one(s));
                    }
                    return Reply::Redraw;
                }
                let inside = match e {
                    Event::PenUp { x, y } => x_in(r, x, y),
                    _ => true,
                };
                if inside {
                    self.m.detail_row = 1;
                    let next = (self.rating(s) + 1) % 6;
                    self.rate(s, next, cx);
                    return Reply::Redraw;
                }
                return Reply::Nothing;
            }
            Event::Key(k @ (Key::Up | Key::Down)) if !on_settings => {
                self.m.detail_row = u8::from(k == Key::Down);
                return Reply::Redraw;
            }
            // the list's own: a drag scrolls it, a tap is a row's
            Event::PenDown { .. } | Event::PenMove { .. } | Event::PenUp { .. } | Event::Tick
                if on_settings =>
            {
                // the stylus takes over from the D-pad: its row, kept in view
                // at each draw, had pulled the page back under a drag
                if matches!(e, Event::PenDown { .. }) {
                    self.m.mfocus = None;
                }
                match rp_app::menu::settings_scroll(&mut self.m.mscroll, e, cx.ms) {
                    Some(Some(p)) => Some(p),
                    Some(None) if self.m.mscroll.moving() => return Reply::Animate,
                    Some(None) => return Reply::Redraw,
                    None => return Reply::Nothing,
                }
            }
            Event::Key(Key::Enter) if on_settings => self
                .m
                .mfocus
                .map(|k| (self.m.mrows[k].x + 4, self.m.mrows[k].y + 4)),
            Event::Key(Key::Down) if on_settings => {
                self.m.mfocus = Some(self.m.mfocus.map_or(0, |k| (k + 1).min(n - 1)));
                return Reply::Redraw;
            }
            Event::Key(Key::Up) if on_settings => {
                self.m.mfocus = Some(self.m.mfocus.map_or(0, |k| k.saturating_sub(1)));
                return Reply::Redraw;
            }
            _ => None,
        };
        let Some((x, y)) = tap else {
            return Reply::Nothing;
        };
        let Some(k) =
            rp_app::menu::settings_tap(&SETTINGS, &mut self.m.mprefs, &self.m.mrows, x, y)
        else {
            return Reply::Nothing;
        };
        match k {
            SET_SHUFFLE => {
                self.m.modes.0 = self.m.mprefs[SET_SHUFFLE] == 1;
                self.m.want = Some(Want::Shuffle(self.m.modes.0));
            }
            SET_REPEAT => {
                self.m.modes.1 = self.m.mprefs[SET_REPEAT];
                self.m.want = Some(Want::Repeat(self.m.modes.1));
            }
            SET_SLEEP => {
                let m = SLEEP_MINS[usize::from(self.m.mprefs[SET_SLEEP]).min(5)];
                self.m.sleep = (m > 0).then_some(m);
                self.m.want = Some(Want::Sleep(m));
            }
            SET_LEVEL | SET_EQ | SET_TUNE => self.m.want = Some(Want::Sound(self.sound())),
            _ => {}
        }
        let _ = rp_app::menu::save(cx, b"Music", &self.m.mprefs);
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

/// The transport's orb `k` (0 back, 1 play or pause, 2 next) on the deck
/// at `card`.
fn orb_at(card: Rect, k: u8) -> Rect {
    let mid = card.x + card.w / 2;
    let cy = card.y + super::DOCK_Y + BAR_H / 2;
    let (x, side) = match k {
        0 => (mid - 31 - 18 - 40, 40),
        1 => (mid - 32, 64),
        _ => (mid + 31 + 18, 40),
    };
    Rect::new(x, cy - side / 2, side, side)
}

/// Where Now Playing's Play key is on the screen, the page at its top (the
/// PC's motion replay taps it).
#[must_use]
pub fn play_key() -> Rect {
    let r = orb_at(Rect::new(MARGIN, 0, WIDE, DECK), 1);
    Rect::new(r.x, r.y + super::NOW_VIEW.y, r.w, r.h)
}

/// Now Playing's volume slider's groove (R764), its row at the page's top.
fn volume_groove(row: Rect) -> Rect {
    Rect::new(row.x + 112, row.y + row.h / 2 - 2, row.w - 112 - 64, 4)
}

/// The volume (0-100) at screen x on the slider: the row's place is the
/// same at any scroll, only its x matters.
pub fn volume_at(x: u16) -> u8 {
    let g = volume_groove(Rect::new(MARGIN, 0, WIDE, 44));
    (u32::from(x.saturating_sub(g.x).min(g.w)) * 100 / u32::from(g.w.max(1))) as u8
}

impl<H: Host> View<'_, H> {
    /// The music's volume set (R764): shown at once and told to the player.
    /// The OS keeps it (R807).
    pub fn set_volume(&mut self, v: u8) {
        self.m.set_volume(v);
    }

    /// The albums played lately (R813): the playing song's put first,
    /// kept once a song. Each program reads them as it opens or comes
    /// back, so the card and the app never part.
    pub fn keep_lately(&mut self, cx: &Ctx) {
        let m = &mut *self.m;
        if !m.lately_read {
            m.lately_read = true;
            m.lately_of = None;
            let mut b = [0u8; LATELY * 4];
            if rp_app::menu::load(cx, b"Music lately", &mut b) {
                for (l, b) in m.lately.iter_mut().zip(b.as_chunks::<4>().0) {
                    *l = u32::from_le_bytes(*b);
                }
            }
        }
        let Some(p) = m.playing.filter(|p| m.lately_of != Some(p.n)) else {
            return;
        };
        if m.lib.got != Got::Yes || p.n >= m.lib.n {
            return;
        }
        m.lately_of = Some(p.n);
        let key = m.lib.album_key(m.lib.songs[usize::from(p.n)].album);
        if m.lately[0] == key {
            return;
        }
        let at = m.lately.iter().position(|&l| l == key);
        m.lately[..=at.unwrap_or(LATELY - 1)].rotate_right(1);
        m.lately[0] = key;
        let mut b = [0u8; LATELY * 4];
        for (b, l) in b.as_chunks_mut::<4>().0.iter_mut().zip(&m.lately) {
            *b = l.to_le_bytes();
        }
        let _ = rp_app::menu::save(cx, b"Music lately", &b);
    }

    /// The card's four albums: those played lately but the one playing,
    /// then the library's own; how many, and whether all were played.
    pub fn card_albums(&self) -> ([u8; CARD_ALBUMS], usize, bool) {
        let lib = &self.m.lib;
        let now = self.m.playing.filter(|p| p.n < lib.n);
        let now = now.map(|p| lib.songs[usize::from(p.n)].album);
        let mut out = [u8::MAX; CARD_ALBUMS];
        let mut n = 0;
        let mut add = |al: u8, n: &mut usize| {
            if *n < CARD_ALBUMS && Some(al) != now && !out[..*n].contains(&al) {
                out[*n] = al;
                *n += 1;
            }
        };
        for &k in self.m.lately.iter().filter(|&&k| k != 0) {
            if let Some(al) = (0..lib.na).find(|&al| lib.album_key(al) == k) {
                add(al, &mut n);
            }
        }
        let played = n == CARD_ALBUMS;
        for &al in &lib.album_order[..usize::from(lib.na)] {
            add(al, &mut n);
        }
        (out, n, played)
    }

    /// The card under its deck (R813, the owner's pick K1): four albums,
    /// a tap plays one; LIBRARY opens the app on its albums.
    pub fn lately_card(&mut self, f: &mut Frame, cx: &Ctx, y: u16) -> u16 {
        self.sleeves_begin();
        let g = Rect::new(MARGIN, y, WIDE, LATELY_H);
        self.s.panel(f, cx, g);
        let (albums, n, played) = self.card_albums();
        let key = Rect::new(g.right() - 118, g.y + 1, 112, LATELY_HEAD - 2);
        let h = H::of(Target::Library);
        self.s.spot_at(key, h);
        let Some(at) = self.s.screen(g).filter(|r| r.h == g.h) else {
            return g.bottom();
        };
        if self.s.state(h) != KeyState::Rest {
            let r = Rect::new(key.x, at.y + 1, key.w, key.h);
            kit::key(f, cx, r, self.s.state(h));
        }
        let word: &[u8] = match (self.m.lib.got, n) {
            (Got::Failed, _) => b"THE CARD CAN'T BE READ",
            (Got::Yes, 0) => b"NO OTHER ALBUMS ON THE CARD",
            (_, 0) => b"READING THE CARD",
            _ if played => b"PLAYED LATELY",
            _ => b"YOUR ALBUMS",
        };
        kit::text(f, g.x + 14, at.y + 19, cx.fonts.label, DIM, word);
        kit::right(
            f,
            g.right() - 14,
            at.y + 19,
            cx.fonts.label,
            DIM,
            b"LIBRARY  >",
        );
        let side = kit::MUSIC_CARD;
        for (k, &al) in albums[..n].iter().enumerate() {
            // four across, the gaps even
            let x = g.x + 12 + k as u16 * ((g.w - 24 - side) / 3);
            let r = Rect::new(x, g.y + LATELY_HEAD, side, side);
            let h = H::of(Target::Album(al));
            self.s.spot_at(r, h);
            self.sleeve(f, cx, r, al, self.s.state(h));
        }
        self.sleeves_end(cx, &albums[..n]);
        g.bottom()
    }

    /// Album `al` played from its first song (the card's tap).
    pub fn play_album(&mut self, al: u8) {
        let mut songs = [0u8; FILES];
        if self.m.lib.album_songs(al, &mut songs) > 0 {
            self.m.detail = Some(Detail::Album(al));
            self.queue_from(songs[0]);
            self.m.detail = None;
        }
    }

    /// R763's resume kept: the song playing and its second, written to the
    /// store at a new song, a pause, and every 30 s played (a card's store
    /// is written whole, so not at every answer); read once.
    pub fn keep_resume(&mut self, cx: &Ctx) {
        if !self.m.resume_read {
            self.m.resume_read = true;
            let mut b = [0u8; 7];
            if rp_app::menu::load(cx, b"Music resume", &mut b) && b[0] == 1 {
                let secs = u32::from_le_bytes([b[2], b[3], b[4], 0]);
                self.m.resume = Some((b[1], secs, u16::from_le_bytes([b[5], b[6]])));
                self.m.resume_kept = Some((b[1], secs));
            } else if b[0] == 2 {
                // R1030: a station was the last played: tuned again, ready
                let mut r = [0u8; 320];
                if rp_app::menu::load(cx, b"Music station", &mut r) {
                    let n = r.iter().position(|&c| c == 0).unwrap_or(r.len());
                    let rec = crate::tuner::Rec::of(&r[..n]);
                    let st = crate::tuner::Station::read(rec.get());
                    if !st.url.is_empty() && self.m.playing.is_none() && self.m.station.is_none() {
                        self.m.tune.tuned = rec;
                        self.m.url = Text::of(st.url);
                        self.m.cued_station = true;
                    }
                }
            }
        }
        let Some(p) = self.m.playing else { return };
        let len = self
            .m
            .lib
            .songs
            .get(usize::from(p.n))
            .filter(|_| p.n < self.m.lib.n)
            .map_or(0, |s| s.secs);
        let due = match self.m.resume_kept {
            Some((n, s)) => n != p.n || p.held || p.secs.abs_diff(s) >= 30,
            None => true,
        };
        if !due || len == 0 || self.m.resume_kept == Some((p.n, p.secs)) {
            return;
        }
        let s = p.secs.to_le_bytes();
        let l = len.to_le_bytes();
        let b = [1, p.n, s[0], s[1], s[2], l[0], l[1]];
        if rp_app::menu::save(cx, b"Music resume", &b) {
            self.m.resume_kept = Some((p.n, p.secs));
            self.m.resume = Some((p.n, p.secs, len));
            self.m.cued_station = false;
        }
    }

    /// The kept song and its needle's part if it can resume: the card's
    /// song of that number the same length (so the same song), its place
    /// short of its last 5 s.
    pub fn resume_ok(&self) -> Option<(u8, u16)> {
        self.m.cued().map(|p| (p.n, p.part))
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
    pub fn volume_row(&mut self, f: &mut Frame, cx: &Ctx, top: i32, y: u16) -> u16 {
        let row = Rect::new(MARGIN, y, WIDE, 44);
        let g = volume_groove(row);
        self.s.spot_at(
            Rect::new(g.x - 12, row.y, g.w + 24, row.h),
            H::of(Target::Volume),
        );
        crate::shared::text(
            f,
            top,
            row.x + 4,
            row.y + 28,
            cx.fonts.label,
            DIM,
            b"VOLUME",
        );
        let Some(v) = self.m.volume else {
            return row.bottom() + 8;
        };
        let lit = (u32::from(g.w) * u32::from(v) / 100) as u16;
        let focused = self.s.fsel == Some(H::of(Target::Volume)) || self.m.voluming;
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
            if let Some(r) = self.s.screen(r) {
                f.push(Cmd::Tint { r, color });
            }
        }
        let mut d = [0u8; 4];
        let mut t = [0u8; 8];
        let k = join(&mut t, &[num(usize::from(v), &mut d), b"%"]);
        crate::shared::text(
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
impl<H: Host> View<'_, H> {
    /// The history read from the store once ("Music radio": a URL a line,
    /// newest first).
    #[inline(never)]
    #[optimize(size)]
    pub fn read_stations(&mut self, cx: &Ctx) {
        if self.m.stations_read {
            return;
        }
        self.m.stations_read = true;
        // (two records of eight, one buffer: a station kept whole is up to
        // 321 bytes, and sixteen in one frame passed the stack rule's 4 KB)
        let mut b = [0u8; HALF * 321];
        for (k, name) in RADIO_RECORDS.iter().enumerate() {
            b.fill(0);
            if rp_app::menu::load(cx, name, &mut b) {
                let lines = b.split(|&c| c == b'\n' || c == 0).filter(|l| !l.is_empty());
                for (slot, l) in self.m.stations[k * HALF..].iter_mut().take(HALF).zip(lines) {
                    *slot = Text::of(l);
                }
            }
        }
    }

    /// The typed station played and kept first in the history (one copy;
    /// the oldest let go past [`super::STATIONS`]); the store told at the
    /// next event ([`Self::keep_stations`]).
    pub fn play_url(&mut self) {
        let url = self.m.url;
        if url.get().is_empty() {
            return;
        }
        // moved first in place (one already saved keeps its name and
        // sleeve; a copy of all sixteen passed the stack rule's 4 KB)
        let at = self
            .m
            .stations
            .iter()
            .position(|s| crate::tuner::Station::read(s.get()).url == url.get());
        match at {
            Some(i) => self.m.stations[..=i].rotate_right(1),
            None => {
                self.m.stations.copy_within(..super::STATIONS - 1, 1);
                self.m.stations[0] = Text::of(url.get());
            }
        }
        self.m.stations_dirty = true;
        self.m.radio_go = true;
        // Now Playing shows the station as it connects
        self.m.detail = None;
        self.m.app = Some(Tab::Now);
    }

    /// The history kept in the store ("Music radio"), if it changed.
    #[inline(never)]
    #[optimize(size)]
    pub fn keep_stations(&mut self, cx: &Ctx) {
        if !core::mem::take(&mut self.m.stations_dirty) {
            return;
        }
        let mut b = [0u8; HALF * 321];
        let mut kept = self.m.stations.iter().filter(|s| !s.get().is_empty());
        for name in RADIO_RECORDS {
            let mut n = 0;
            for s in kept.by_ref().take(HALF) {
                let l = s.get();
                b[n..n + l.len()].copy_from_slice(l);
                b[n + l.len()] = b'\n';
                n += l.len() + 1;
            }
            let _ = rp_app::menu::save(cx, name, &b[..n]);
        }
    }

    /// Now Playing while a station plays: its card in the deck's place
    /// (the station's name, the song it names, where it is) and its two
    /// keys. Returns the card's foot.
    pub fn station_card(&mut self, f: &mut Frame, cx: &Ctx, top: i32, s: Station) -> u16 {
        let r = Rect::new(MARGIN, 0, WIDE, 200);
        self.s.panel(f, cx, r);
        crate::shared::text(f, top, r.x + 16, 26, cx.fonts.label, DIM, b"INTERNET RADIO");
        let name: &[u8] = if s.name.get().is_empty() {
            let u = self.m.url.get();
            u.strip_prefix(b"http://").unwrap_or(u)
        } else {
            s.name.get()
        };
        crate::shared::fitted(f, top, r.x + 16, 66, cx.fonts.ui, TEXT, name, r.w - 32);
        let (line, c): (&[u8], _) = match s.phase {
            b'p' if !s.title.get().is_empty() => (s.title.get(), TEXT),
            b'p' if s.held => (b"Paused", DIM),
            b'p' => (b"Playing", DIM),
            b'f' => (super::station_why(&s), DIM),
            _ => (b"Connecting", DIM),
        };
        crate::shared::fitted(f, top, r.x + 16, 100, cx.fonts.ui, c, line, r.w - 32);
        if s.phase == b'f' && s.why == 5 && s.status > 0 {
            let mut d = [0u8; 4];
            let mut b = [0u8; 24];
            let k = join(&mut b, &[b"HTTP ", num(usize::from(s.status), &mut d)]);
            crate::shared::text(f, top, r.x + 16, 128, cx.fonts.label, DIM, &b[..k]);
        }
        let kw = (WIDE - 40) / 2;
        let pause: &[u8] = if s.held { b"PLAY" } else { b"PAUSE" };
        if s.phase != b'f' {
            self.s.word_key(
                f,
                cx,
                Rect::new(r.x + 12, 140, kw, 44),
                pause,
                H::of(Target::Radio(0)),
            );
            self.s.word_key(
                f,
                cx,
                Rect::new(r.x + 28 + kw, 140, kw, 44),
                b"STOP",
                H::of(Target::Radio(1)),
            );
        }
        r.bottom() + 10
    }
}

/// The full-screen Music app's own state (R787c), gathered out of the
/// pages' struct so it can stand as its own crate: its tab, lists, queue,
/// volume, ratings, playlists, radio and covers. Made in place (the
/// library alone is about 30 KB).
pub struct Music {
    // The player as the OS tells it and the deck's pictures (R787c step 3:
    // the Music page's widget and the app are both Music's).
    /// The word waiting to go to the music player, what it last answered,
    /// and whether it has been asked since the Music page came up.
    pub want: Option<Want>,
    pub playing: Option<Playing>,
    /// Spotify's address of what plays, while that is LegacySync's (K12).
    pub hub_song: Text<80>,
    /// That song's length in seconds, from the hub's state (kit os-0041:
    /// no length showed beside the seek bar for Spotify's songs).
    pub hub_secs: u32,
    /// A run-log line owed ([`rp_app::Program::log`]), taken once.
    pub said: Text<96>,
    pub asked_player: bool,
    /// When a tick last let the player's state be asked again (ms).
    pub state_at: u32,
    /// When the player's place now held came in (ms): it runs on from here
    /// ([`Self::sung_ms`]).
    pub placed_at: u32,
    /// R1048: the place last shown (its song, ms), so it never steps back
    /// for an answer a little behind ([`Self::place`]).
    pub place_at: (u8, u32),
    /// The deck's motion has been brought to this ms ([`crate::media`]);
    /// `None` at rest.
    pub moved_at: Option<u32>,
    /// The playing song's words, its cover decoded, the online search
    /// for one, and a found cover's bytes waiting for the card (R749).
    pub song: Song,
    pub cover: Thumb,
    /// The black-glass page's layers ([`ART`]), once read.
    pub art: [Thumb; ART.len()],
    /// The record's label as last turned, and the turn it shows.
    pub label: Option<(Pic, u8)>,
    /// Albums' row of sleeves (R813).
    pub flow: super::flow::Flow,
    /// The dock's small cover, and the cover it was made from (R813).
    pub dock_pic: Option<(Pic, Pic)>,
    /// R1060: the station song's cover on Radio's tuned card, and the
    /// cover it is made from.
    pub tuned_pic: Option<(Pic, Pic)>,
    /// The search key's looking glass.
    pub sign: Option<Pic>,
    /// The tuner's dial: its three layers (R1023, [`crate::dial_art`]) and
    /// its scale's ten ticks (R1068), with room for them.
    pub dial: Option<([Pic; 3], Option<Pic>)>,
    /// R1038: the layers found no room (tried again on the next band shown,
    /// never each frame).
    pub dial_none: bool,
    /// The meters as drawn (sixteenths of a step: they fall smoothly) and
    /// their peak caps, which hold and then fall slower.
    pub bars: [u8; 8],
    pub peaks: [u8; 8],
    /// How far the needle is down on the record (0 lifted, 100 on).
    pub land: u8,
    /// The sleeve's cover flipped and faded for the glass floor, made once
    /// a cover (the cover's picture it was made from).
    pub mirror: Option<(Pic, Pic)>,
    /// How far the record is out of its sleeve (0 in, 100 out).
    pub out: u8,
    /// The tonearm's place ([`ARM_PLACES`]) its drawn layers are at.
    pub arm_at: u8,
    /// The tonearm's next place read ahead into its own pair (black,
    /// light), swapped in whole when the song reaches it: the arm drawn
    /// never leaves the screen while its next place comes (the owner, kit
    /// os-0030: "is the animation for the song playing supposed to have the
    /// needle and needle arm dissapear?").
    pub arm_in: [Thumb; 2],
    /// The place [`Self::arm_in`] holds or is reading ([`ARM_NONE`]: none).
    pub arm_in_at: u8,
    /// The full-screen Music app (R756): its tab while open, and a list
    /// opened from Albums or Artists.
    pub app: Option<Tab>,
    pub detail: Option<Detail>,
    /// The Music app as its own program (R763, `rp-app-music`): the shell's
    /// window, opening and menu; its Back to the Music page.
    pub alone: bool,
    /// The apps' menu (`rp_app::menu`), the page it opened (Settings,
    /// About, a song's details), the Settings' values and rows.
    pub menu: rp_app::menu::Menu,
    pub mpage: Option<rp_app::menu::Pick>,
    pub mprefs: [u8; SETTINGS.len()],
    pub mprefs_read: bool,
    /// The Settings page's list (R763: eight rows, more than one screen).
    pub mscroll: rp_app::scroll::List,
    pub mrows: [Rect; SETTINGS.len()],
    pub mfocus: Option<usize>,
    /// The card's songs grouped and sorted, read a page at a time.
    pub lib: Library,
    /// The OS's queue as it last answered: the songs, how many, which is
    /// playing; and shuffle, repeat (0 off, 1 all, 2 one).
    pub queue: [u8; FILES],
    pub qlen: u8,
    pub qat: u8,
    pub modes: (bool, u8),
    /// A list sent as the queue (song, artist), how many; a word that
    /// follows it (shuffle on or off).
    pub qsend: [[u8; 2]; FILES],
    pub qn: u8,
    pub after_queue: Option<Want>,
    /// The pen is dragging the needle.
    pub seeking: bool,
    /// The music's volume as the player last said (R764), and the pen
    /// dragging its slider.
    pub volume: Option<u8>,
    pub voluming: bool,
    /// R763: a song row held (tap-and-hold, Windows Mobile's way to a
    /// row's menu): when the pen went down; and the row the menu acts on.
    pub held_at: Option<u32>,
    pub mtarget: Option<Target>,
    /// The hold's own lift still to come (not a tap outside the menu).
    pub held_open: bool,
    /// Back or Next held (R763, Windows Media Player's rewind and fast
    /// forward): the scrub's direction, its last step (ms) and steps so far.
    pub scrub: Option<(bool, u32, u16)>,
    /// The covers looked up online (R749), while it runs or once over.
    pub sweep: Option<super::Sweep>,
    /// The card's albums played lately, newest first, each its name's hash
    /// (0: none), kept in the store ("Music lately"); the song they were
    /// last kept for, and whether they are read since the program opened.
    pub lately: [u32; LATELY],
    pub lately_of: Option<u8>,
    pub lately_read: bool,
    /// Opened on the library, whatever Settings opens on.
    pub library_first: bool,
    /// Song details' Album cover row as last drawn, and its song.
    pub cover_row: Option<(Rect, u8)>,
    /// Song details' row the D-pad is on (0 its cover, 1 its rating).
    pub detail_row: u8,
    /// The last song that would not play and the player's reason (R763:
    /// Windows Media Player's Error details), until a song plays.
    pub failed: Option<Text<48>>,
    /// The player's sleep timer, minutes left (R763), if set.
    pub sleep: Option<u16>,
    /// R763's resume: the last song played, where, and its length (kept
    /// in the store: "Music resume"); when it was last kept (its secs);
    /// a resume under way (the needle's part to send once it plays).
    pub resume: Option<(u8, u32, u16)>,
    pub resume_read: bool,
    pub resume_kept: Option<(u8, u32)>,
    pub resume_seek: Option<(u8, u16)>,
    /// R1030: the last thing played was a station (`tune.tuned`, kept in
    /// the store as "Music station"): at rest the deck shows it, ready.
    pub cued_station: bool,
    /// R763's ratings (Windows Media Player's stars): each rated song's
    /// key (its title and length, so a card's songs renumbered keep
    /// theirs) and its stars, kept in the store ("Music ratings"); read
    /// once; Song details' Rating row as last drawn.
    pub ratings: [(u32, u8); RATED],
    pub ratings_read: bool,
    /// Another at every rating set.
    pub rated: u8,
    /// A star tapped on the deck, kept at the next drawing: song, stars.
    pub rate_to: Option<(u8, u8)>,
    /// Songs' order, letters and keys (R1103), and whether a tap changed
    /// the keys since they were kept.
    pub sl: super::songs::Songs,
    pub sl_save: bool,
    pub rating_row: Option<(Rect, u8)>,
    /// R763's search: what is typed, and whether the keyboard is up.
    pub query: [u8; 24],
    pub query_n: usize,
    pub searching: bool,
    /// R763's playlists: the card's (names as it gives them), read once
    /// the library is; the one opened and its songs; a name being typed
    /// for the queue kept as one; a save or a delete waiting to go.
    pub pls: [FileName; PLS],
    pub npls: u8,
    pub pls_got: Got,
    pub pls_for: Option<u8>,
    pub pls_songs: [u8; FILES],
    pub pls_n: u8,
    pub pls_read: Got,
    pub naming: bool,
    pub pl_name: [u8; 24],
    pub pl_name_n: usize,
    pub pls_save: bool,
    /// R763's internet radio: the station playing (or why it stopped),
    /// Open URL's typed line and whether it is being typed, the
    /// history (newest first, read from the store once) and a play asked.
    pub station: Option<Station>,
    pub url: Text<200>,
    /// R1025: the search's own line (the owner, 2026-12-24: "Search
    /// magnifying glass is filled in with a url by default"): never the
    /// station's address.
    pub find: Text<200>,
    pub typing_url: bool,
    /// What the line is typed for (R1025): a station's address (played),
    /// else a search by name (never played).
    pub address: bool,
    pub stations: [crate::tuner::Rec; STATIONS],
    /// R1014's tuner: the dial and where its tuning stands.
    pub tune: crate::tuner::Tuner,
    /// R1013: a station's meters as the decoder gives them, and the cover
    /// held not its (an address typed, after a song's).
    pub live_meters: [u8; 8],
    /// R1060: a station's seconds played, as the player says them (the
    /// same to Today's card and the app, whichever tuned it).
    pub live_secs: u32,
    pub sleeve_off: bool,
    /// R1013 H3: the deck shows a station (its made sleeve where no cover
    /// came), only while the station's deck is drawn.
    pub on_station: bool,
    /// R1051: the hero's cover is the playing station song's own (found
    /// by its title), shown whatever the station's sleeve would be.
    pub song_art: bool,
    /// R1062: the card song's synced lyrics, from its `.lrc`.
    pub lyrics: crate::lyrics::Lyrics,
    pub stations_read: bool,
    pub stations_dirty: bool,
    pub radio_go: bool,
    pub pls_drop: Option<u8>,
    /// R763's delete from the card: the song being confirmed, and the
    /// one confirmed waiting to go.
    pub confirm_del: Option<u8>,
    pub deleting: Option<u8>,
    /// The Music app's album covers (R756): the pictures, whose album each
    /// is, the one being read, the albums found to have none (a bit
    /// each), and the albums the last frame drew without theirs.
    pub sleeves: [Thumb; SLEEVES],
    pub sleeve_of: [u8; SLEEVES],
    pub sleeving: Option<u8>,
    pub bare: [u32; 8],
    /// The rows of Spotify's page found to have no cover, and which page
    /// the rows' covers are of ([`crate::cloud::Cloud::epoch`]).
    pub row_bare: u64,
    pub row_epoch: u8,
    pub shown: [u8; SLEEVES],
}

impl Music {
    /// The line being typed: the station's address, or the search's.
    pub fn line(&mut self) -> &mut Text<200> {
        if self.address {
            &mut self.url
        } else {
            &mut self.find
        }
    }

    /// R1030 (the owner, 2026-12-23 photo: Music opened on the card's first
    /// song, "Ready: tap Play"): with nothing playing, the last song played
    /// (R763's resume), held at its second, as the deck shows it ready to
    /// play again: the card's song of that number the same length (so the
    /// same song), short of its last 5 s.
    #[must_use]
    pub fn cued(&self) -> Option<Playing> {
        // R1060 (the owner's photo, 2026-12-24: Best Of Rock.FM playing,
        // the bar under it still "The Dance, Garth Brooks" with Play): a
        // station on or coming on is what plays; the last card song waits
        // behind it, never shown in its place
        // (nor between two stations, the dial turned: the owner,
        // 2026-12-24: the bar's cover "switched to the local garth brooks
        // album when i was scrubbing through radio stations")
        if self.station.is_some_and(|s| matches!(s.phase, b'c' | b'p'))
            || self.tuning() && !self.tune.pick.is_empty()
        {
            return None;
        }
        let (n, secs, len) = self.resume?;
        let s = self
            .lib
            .songs
            .get(usize::from(n))
            .filter(|_| n < self.lib.n)?;
        (s.secs == len && len > 0 && secs + 5 < u32::from(len)).then(|| Playing {
            n,
            held: true,
            secs,
            part: (secs * 1000 / u32::from(len)) as u16,
            ms: secs * 1000,
            meters: [0; 8],
        })
    }

    /// Whether the dial is on its way to a station (turned and not rested,
    /// a step of the tuning under way, or its play not asked yet).
    #[must_use]
    pub fn tuning(&self) -> bool {
        self.tune.turned.is_some() || self.tune.step != crate::tuner::Step::Idle || self.radio_go
    }

    /// The station the dial goes to, coming on, where the player has none
    /// ([`crate::shared::TUNED_NEXT`]); none before one is picked.
    #[must_use]
    #[optimize(size)]
    pub fn next_station(&self) -> Option<crate::shared::Station> {
        if !self.tuning() || self.tune.pick.is_empty() {
            return None;
        }
        Some(crate::shared::Station {
            phase: b'c',
            held: false,
            name: Text::of(crate::tuner::Station::read(self.tune.pick.get()).name),
            title: Text::EMPTY,
            why: crate::shared::TUNED_NEXT,
            status: 0,
        })
    }

    /// Nothing open or read, made in place.
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Music {
            want: None,
            playing: None,
            hub_song: Text::EMPTY,
            hub_secs: 0,
            said: Text::EMPTY,
            asked_player: false,
            state_at: 0,
            placed_at: 0,
            place_at: (0, 0),
            moved_at: None,
            song: Song::none(None),
            cover: Thumb::No,
            art: [Thumb::No; ART.len()],
            label: None,
            dock_pic: None,
            tuned_pic: None,
            sign: None,
            dial: None,
            dial_none: false,
            sweep: None,
            lately: [0; LATELY],
            lately_of: None,
            lately_read: false,
            library_first: false,
            cover_row: None,
            detail_row: 1,
            flow: super::flow::Flow::NEW,
            bars: [0; 8],
            peaks: [0; 8],
            land: 0,
            mirror: None,
            out: 0,
            arm_at: 0,
            arm_in: [Thumb::No; 2],
            arm_in_at: ARM_NONE,
            app: None,
            detail: None,
            alone: false,
            menu: rp_app::menu::Menu::new(),
            mpage: None,
            mprefs: [0; SETTINGS.len()],
            mprefs_read: false,
            mscroll: rp_app::scroll::List::new(),
            mrows: [Rect::new(0, 0, 0, 0); SETTINGS.len()],
            mfocus: None,
            lib: @with Library::make,
            queue: [0; FILES],
            qlen: 0,
            qat: 0,
            modes: (false, 0),
            qsend: [[0; 2]; FILES],
            qn: 0,
            after_queue: None,
            seeking: false,
            volume: None,
            voluming: false,
            held_at: None,
            mtarget: None,
            held_open: false,
            scrub: None,
            failed: None,
            sleep: None,
            resume: None,
            resume_read: false,
            resume_kept: None,
            resume_seek: None,
            cued_station: false,
            ratings: [(0, 0); RATED],
            ratings_read: false,
            rated: 0,
            rate_to: None,
            sl: super::songs::Songs::NEW,
            sl_save: false,
            rating_row: None,
            query: [0; 24],
            query_n: 0,
            searching: false,
            pls: [FileName::EMPTY; PLS],
            npls: 0,
            pls_got: Got::No,
            pls_for: None,
            pls_songs: [0; FILES],
            pls_n: 0,
            pls_read: Got::No,
            naming: false,
            pl_name: [0; 24],
            pl_name_n: 0,
            pls_save: false,
            station: None,
            url: Text::EMPTY,
            find: Text::EMPTY,
            typing_url: false,
            address: false,
            stations: [Text::EMPTY; STATIONS],
            tune: crate::tuner::Tuner::NEW,
            live_meters: [0; 8],
            live_secs: 0,
            sleeve_off: false,
            on_station: false,
            song_art: false,
            lyrics: crate::lyrics::Lyrics::EMPTY,
            stations_read: false,
            stations_dirty: false,
            radio_go: false,
            pls_drop: None,
            confirm_del: None,
            deleting: None,
            sleeves: [Thumb::No; SLEEVES],
            sleeve_of: [u8::MAX; SLEEVES],
            sleeving: None,
            bare: [0; 8],
            row_bare: 0,
            row_epoch: 0,
            shown: [u8::MAX; SLEEVES],
        })
    }
}

/// The Music page's widget (the deck, or the plain card before its
/// pieces are read) and the app's state getters, Music's (R787c step 3).
impl<H: Host> View<'_, H> {
    /// M, V: the player (none yet, said so), then the card's files.
    /// The black-glass deck (R708, the owner's pick of 2026-12-12, A2 in
    /// black glass; xtask's `a2_stage` is the mock-up it matches): the
    /// song's sleeve with its cover, the record out of it and turning, the
    /// tonearm on it, the song's words and time, the orb keys on a bar of
    /// black glass.
    pub fn deck(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        top: i32,
        playing: Option<Playing>,
        said: Option<Song>,
    ) {
        let card = Rect::new(MARGIN, 0, WIDE, DECK);
        self.s.panel(f, cx, card);
        // R1013: a station on it (live: no length, no seeking)
        let live = self.m.playing.is_none() && self.m.station.is_some();
        // the sleeve and the record open the full-screen app (R756), as
        // Today's card opens Weather
        if self.m.app().is_none() {
            let (size, disc) = (kit::MUSIC_SLEEVE, kit::MUSIC_DISC);
            self.s.spot_at(
                Rect::new(
                    card.x + super::STAGE.0,
                    card.y + super::STAGE.1,
                    size + disc / 2 + 8,
                    size,
                ),
                H::of(Target::Full),
            );
        }
        let Some(pics) = cx.pics.filter(|_| self.m.deck_ready()) else {
            return;
        };
        let art = |k: usize| match self.m.art[k] {
            Thumb::Made(p) => Some((p, ART[k].3)),
            _ => None,
        };
        let sy = |y: u16| i16::try_from(top + i32::from(y)).ok();
        let layer = |f: &mut Frame, k: usize, x: u16, y: u16| {
            if let (Some((pic, color)), Some(y)) = (art(k), sy(y)) {
                let color = kit::keep(color);
                f.push(Cmd::Cover { x, y, pic, color });
            }
        };
        let (size, disc) = (kit::MUSIC_SLEEVE, kit::MUSIC_DISC);
        let (x, y) = (card.x + super::STAGE.0, card.y + super::STAGE.1);
        // The record, then the sleeve over what of it is still inside.
        let inside = x + size - disc - 6;
        let shown = x + size - disc / 2 + 4;
        let rx = inside + (shown - inside) * u16::from(self.m.out) / 100;
        let ry = y + (size - disc) / 2;
        layer(f, 0, rx, ry);
        layer(f, 1, rx, ry);
        let cover = match self.m.cover {
            Thumb::Made(p) if said.is_some() && p.h == size && !(live && self.m.sleeve_off) => {
                Some(p)
            }
            _ => None,
        };
        // The label: the cover cut round and turned, else the made
        // sleeve's color.
        if let Some(turn) = playing.map(|p| self.turn_at(p, cx.ms)) {
            if self.m.label.is_none_or(|(_, t)| t != turn) {
                if let Some((old, _)) = self.m.label.take() {
                    pics.free(old);
                }
                let side = turn::SIDE as u16;
                self.m.label = pics.alloc_exact(side, side).map(|pic| {
                    let read = |px: &[u32]| {
                        pics.write(pic, |out| {
                            turn::label(
                                turn,
                                usize::from(size),
                                |cx, cy| {
                                    let w = px[cy * usize::from(size / 2) + cx / 2];
                                    turn::rgb_of_565((w >> (16 * (cx & 1))) as u16)
                                },
                                out,
                            );
                        });
                    };
                    match cover {
                        Some(c) if pics.read(c, read).is_some() => {
                            // R926: a recording sends the label as its
                            // turn and its cover, not 16 KB a frame
                            pics.recipe(pic, turn::recipe(turn, size), c.key(), 0);
                        }
                        // R1059 (the owner, 2026-12-24, kit 11: "the radio
                        // hero is NOT animating"): with no cover the label
                        // was one flat color, so the turning record looked
                        // still: now it has the bands of the station's tile
                        // (a song's sleeve color, banded), and they turn
                        _ => {
                            let k = if self.m.on_station {
                                crate::tuner_view::tile_of(crate::tuner_view::playing_group(self.m))
                            } else {
                                crate::tuner_view::PLAIN
                            };
                            let (a, b) = crate::tuner_view::tile_colors(k);
                            let r = turn::recipe(turn, 0);
                            pics.write(pic, |out| {
                                let _ = turn::from_recipe(r, (a, b), None, out);
                            });
                            pics.recipe(pic, r, a, b);
                        }
                    }
                    (pic, turn)
                });
            }
            if let (Some((pic, _)), Some(ly)) = (self.m.label, sy(ry + disc / 2 - side_half())) {
                f.push(Cmd::Pic {
                    x: rx + disc / 2 - side_half(),
                    y: ly,
                    pic,
                });
            }
        }
        match (cover, sy(y)) {
            (Some(pic), Some(cy)) => f.push(Cmd::Pic16 { x, y: cy, pic }),
            // R1013 H3 (the owner, 2026-12-24: "if it doesnt have one why
            // doesnt it display the default radio icon we made?"): a station
            // with no cover, its made sleeve as he picked it
            (None, _) if self.m.on_station => {
                self.station_sleeve(f, cx, Rect::new(x, y, size, size));
            }
            (None, _) => {
                if let Some(r) = self.s.screen(Rect::new(x, y, size, size)) {
                    f.push(Cmd::Fill { r, color: SLEEVE });
                }
            }
            _ => {}
        }
        layer(f, 2, x - 2, y - 2);
        layer(f, 3, x - 2, y - 2);
        // the glass floor: the record and the cover mirrored under them
        let foot = y + size + 1;
        layer(f, 10, rx, foot);
        layer(f, 11, rx, foot);
        if let Some(c) = cover {
            if self.m.mirror.is_none_or(|(_, from)| from != c) {
                if let Some((old, _)) = self.m.mirror.take() {
                    pics.free(old);
                }
                self.m.mirror = pics
                    .alloc_exact(size, kit::MUSIC_MIRROR)
                    .map(|pic| (crate::shared::mirrored(pics, c, pic, size), c));
            }
            if let (Some((pic, _)), Some(my)) = (self.m.mirror, sy(foot)) {
                f.push(Cmd::Pic { x, y: my, pic });
            }
        }
        if playing.is_some() {
            // the needle lowering: lifted, the arm's shadow falls further
            // from it on the glass (6 px), and settles under it as it lands
            let ax = card.x + card.w - kit::MUSIC_ARM.0;
            let lift = u16::from(100 - self.m.land.min(100)) * 6 / 100;
            layer(f, 4, ax + lift, card.y + 6 + lift);
            layer(f, 5, ax, card.y + 6);
        }
        self.meters(f, card);
        // The song's words: its title, who and what album.
        // The one name it needs and the count, copied (R761: copying the
        // whole list, 11 KB, made this an 11.7 KB frame on the shell's
        // stack, which the apps share).
        let files_n = self.files[0].n;
        let pick = match playing {
            Some(p) => usize::from(p.n),
            None => 0,
        };
        let picked = self.files[0]
            .names
            .get(pick)
            .copied()
            .unwrap_or(FileName::EMPTY);
        let title = said.filter(|s| !s.title.get().is_empty());
        let name = match (playing, title.as_ref()) {
            (Some(_), Some(s)) => s.title.get(),
            (Some(_), None) => picked.get(),
            // the first song cued, ready for Play, as iOS and Android show
            // the next one (R755: "Nothing playing" with a song on the card)
            (None, _) if files_n > 0 => picked.get(),
            (None, _) => b"Nothing playing",
        };
        let wide = card.w - 32;
        crate::shared::fitted(
            f,
            top,
            card.x + 16,
            card.y + 246,
            cx.fonts.title,
            TEXT,
            name,
            wide - 72,
        );
        // Where it plays, on the deck as iOS's and Android's players show
        // their output (R755: the PLAYS TO row under the deck fell past the
        // screen's foot, an empty strip of glass): the headset's name, else
        // the speaker; a tap opens Bluetooth.
        let headset = self.air.connected(radio::Kind::Headset);
        let route: &[u8] = match headset {
            Some(n) => &n[..n.len().min(12)],
            None => b"SPEAKER",
        };
        if let Ok(ty) = u16::try_from(top + 266) {
            kit::right(f, card.right() - 16, ty, cx.fonts.label, DIM, route);
        }
        self.s.spot_at(
            Rect::new(card.right() - 128, card.y + 250, 120, 22),
            H::ready(1),
        );
        // R1104: the song's stars under the meters, in the app
        let starred = self.m.alone() && !live;
        let starred = playing.filter(|p| starred && p.n < self.m.lib.n);
        if let Some(p) = starred {
            self.deck_stars(f, cx, top, card.right() - 16, p.n);
        }
        let starred = starred.is_some();
        // R1062 (a community ask the owner brought, 2026-12-24: synced
        // lyrics from the `.lrc` beside a song): a song with them shows a
        // LYRICS key on the deck's right, between the meters and its place
        // in the queue (glass there before), opening their page
        if let Some(p) = playing
            && !live
            && self.m.lyrics.of == Some(p.n)
            && self.m.lyrics.count() > 0
        {
            // (the app's stars stand there: beside them)
            let past = if starred { kit::STARS_BIG.0 + 12 } else { 0 };
            let k = Rect::new(card.right() - 16 - 96 - past, card.y + 198, 96, 26);
            self.s.word_key(f, cx, k, b"LYRICS", H::of(Target::Lyrics));
        }
        let mut d = [0u8; 4];
        let mut of = [0u8; 16];
        if let (Some(p), Ok(ty)) = (playing, u16::try_from(top + 242)) {
            let mut e = [0u8; 4];
            // the song's place in the OS's queue (R756: the app's order,
            // shuffled or not), else in the card's list
            let (at, of_n) = if self.m.qlen > 0 {
                (usize::from(self.m.qat), usize::from(self.m.qlen))
            } else {
                (usize::from(p.n), usize::from(files_n))
            };
            let n = if live {
                // (a station: the lamp lit before its word)
                if let Some(r) = self
                    .s
                    .screen(Rect::new(card.right() - 62, card.y + 234, 9, 9))
                {
                    f.push(Cmd::Tint {
                        r,
                        color: 0xFFF2_3A2E,
                    });
                }
                join(&mut of, &[b"LIVE"])
            } else if p.n == super::RADIO_SONG {
                // (no list here holds it: where it comes from instead)
                join(&mut of, &[b"SPOTIFY"])
            } else {
                join(&mut of, &[num(at + 1, &mut d), b" OF ", num(of_n, &mut e)])
            };
            kit::right(f, card.right() - 16, ty, cx.fonts.label, DIM, &of[..n]);
        }
        let mut line = [0u8; 208];
        let by = said
            .as_ref()
            .map_or((&[][..], &[][..]), |s| (s.artist.get(), s.album.get()));
        let between: &[u8] = if by.0.is_empty() || by.1.is_empty() {
            b""
        } else {
            b", "
        };
        let n = match playing {
            Some(p) if by.0.is_empty() && by.1.is_empty() => join(
                &mut line,
                &[if p.held { &b"Paused"[..] } else { b"Playing" }],
            ),
            Some(p) => join(
                &mut line,
                &[
                    if p.held { &b"Paused: "[..] } else { b"" },
                    by.0,
                    between,
                    by.1,
                ],
            ),
            None if files_n > 0 => join(&mut line, &[b"Ready: tap Play"]),
            None => join(&mut line, &[b"No songs on the card"]),
        };
        let (n, ink) = self.why(cx, &mut line, n);
        crate::shared::fitted(
            f,
            top,
            card.x + 16,
            card.y + 268,
            cx.fonts.ui,
            ink,
            &line[..n],
            wide - 112,
        );
        // The time: played, the groove with its glowing part, the bead.
        let seek = card.y + 280;
        if let Some(p) = playing.filter(|_| live) {
            // how long it has been on, and its stream
            let mut t = [0u8; 12];
            // R1060 (the owner's photos, 2026-12-24: Today's card said
            // 104:30 for a station the app said 1:23): the player's own
            // count, run on from its last answer, never the time since
            // this copy of the app tuned (Today's card never had: its count
            // ran from the X51v's start)
            let on = if p.held {
                self.m.live_secs
            } else {
                (self.m.live_secs * 1000 + cx.ms.wrapping_sub(self.m.placed_at).min(1500)) / 1000
            };
            let k = clock_of(on, &mut t);
            crate::shared::text(f, top, card.x + 16, seek + 14, cx.fonts.label, DIM, &t[..k]);
            let how = crate::tuner::Station::read(self.m.tune.tuned.get()).how;
            let mut up = [0u8; 16];
            let k = how.len().min(16);
            up[..k].copy_from_slice(&how[..k]);
            up[..k].make_ascii_uppercase();
            if let Ok(ty) = u16::try_from(top + i32::from(seek + 14)) {
                kit::right(f, card.right() - 16, ty, cx.fonts.label, DIM, &up[..k]);
            }
            // R1014 (the owner's photo: the bar ran through "96K MP3"): the
            // groove ends a gap before the stream's words, however long
            let groove = groove_before(card.right() - 16, cx.fonts.label.width(&up[..k]));
            for (r, color) in [
                (groove, 0x8C00_0000),
                (Rect::new(groove.x, groove.y + 3, groove.w, 1), 0x4CFF_FFFF),
                (Rect::new(groove.x, groove.y - 3, groove.w, 10), 0x264D_BFFF),
                (Rect::new(groove.x, groove.y, groove.w, 3), 0xFF5A_C8FF),
            ] {
                if let Some(r) = self.s.screen(r) {
                    f.push(Cmd::Tint { r, color });
                }
            }
        } else if let Some(p) = playing {
            let mut t = [0u8; 12];
            // played, or what is left (the Music app's Settings, R763)
            let total = self.song_total(p.n);
            let (secs, part) = self.m.place(p, total, cx.ms);
            let k = if self.time_left() && total > 0 {
                let mut left = [0u8; 12];
                let n = clock_of(total.saturating_sub(secs), &mut left).min(11);
                t[0] = b'-';
                t[1..=n].copy_from_slice(&left[..n]);
                n + 1
            } else {
                clock_of(secs, &mut t)
            };
            crate::shared::text(f, top, card.x + 16, seek + 14, cx.fonts.label, DIM, &t[..k]);
            let mut words = 0;
            if let (true, Ok(ty)) = (total > 0, u16::try_from(top + i32::from(seek + 14))) {
                let mut t = [0u8; 12];
                let k = clock_of(total, &mut t);
                kit::right(f, card.right() - 16, ty, cx.fonts.label, DIM, &t[..k]);
                words = cx.fonts.label.width(&t[..k]);
            }
            // (an hour-long song's length is wider than the groove's room)
            let groove = groove_before(card.right() - 16, words);
            // a tap, a drag or the D-pad moves the needle (R756)
            self.s.spot_at(
                Rect::new(groove.x - 12, groove.y - 12, groove.w + 24, 32),
                H::of(Target::Seek),
            );
            let lit = (u32::from(groove.w) * u32::from(part) / 1000) as u16;
            for (r, color) in [
                (groove, 0x8C00_0000),
                (Rect::new(groove.x, groove.y + 3, groove.w, 1), 0x4CFF_FFFF),
                (Rect::new(groove.x, groove.y - 3, lit, 10), 0x264D_BFFF),
                (Rect::new(groove.x, groove.y, lit, 3), 0xFF5A_C8FF),
                (
                    Rect::new(groove.x + lit.saturating_sub(4), groove.y - 4, 8, 11),
                    0xFFB4_DCFF,
                ),
            ] {
                // laid over the groove and the glass (a fill would show the
                // wallpaper under its color, `Cmd::Fill`)
                if let Some(r) = self.s.screen(r) {
                    f.push(Cmd::Tint { r, color });
                }
            }
        }
        // The bar of black glass and its orbs: Back, Play or Pause, Next.
        let bar = Rect::new(card.x + 12, card.y + super::DOCK_Y, BAR_W, BAR_H);
        match (self.m.art[BAR], sy(bar.y)) {
            (Thumb::Made(pic), Some(by)) => f.push(Cmd::Pic {
                x: bar.x,
                y: by,
                pic,
            }),
            // An old card without the bar's picture: its glass laid over
            // what is there (a tint), never fills, which show the wallpaper
            // under their color (`Cmd::Fill`) and left the top half clear.
            _ => {
                for (r, color) in [
                    (bar, 0xC008_0A0E),
                    (Rect::new(bar.x, bar.y, bar.w, bar.h / 2), 0x14FF_FFFF),
                    (Rect::new(bar.x, bar.y, bar.w, 1), 0x59FF_FFFF),
                    (Rect::new(bar.x, bar.bottom() - 1, bar.w, 1), 0x2EFF_FFFF),
                ] {
                    if let Some(r) = self.s.screen(r) {
                        f.push(Cmd::Tint { r, color });
                    }
                }
            }
        }
        if live {
            // the tuner, and the station kept (its keys in shuffle's and
            // repeat's places)
            let saved = self.saved_at(self.m.url.get()).is_some();
            let word: &[u8] = if saved { b"SAVED" } else { b"SAVE" };
            self.s.word_key(
                f,
                cx,
                Rect::new(bar.x + 14, bar.y + 10, 92, 36),
                b"STATIONS",
                H::of(Target::Tuner),
            );
            self.s.word_key(
                f,
                cx,
                Rect::new(W - bar.x - 14 - 92, bar.y + 10, 92, 36),
                word,
                H::of(Target::TuneSave),
            );
        } else {
            self.mode_keys(f, cx, bar.y + 10, (bar.x + 14, 92, 36));
        }
        let go = if playing.is_some_and(|p| !p.held) {
            7
        } else {
            6
        };
        for (k, orb) in [(0u8, 8usize), (1, go), (2, 9)] {
            let r = orb_at(card, k);
            let h = H::of(Target::Player(k));
            self.s.spot_at(r, h);
            if self.s.state(h) != KeyState::Rest
                && let Some(s) = self.s.screen(Rect::new(r.x - 4, r.y - 4, r.w + 8, r.h + 8))
            {
                kit::key(f, cx, s, self.s.state(h));
            }
            if let (Thumb::Made(pic), Some(oy)) = (self.m.art[orb], sy(r.y)) {
                f.push(Cmd::Pic { x: r.x, y: oy, pic });
            }
        }
    }
    /// Why the last song would not play, in the place of the `n` letters of
    /// `line` (Windows Media Player's Error details: there a dialog box,
    /// here a line where it is seen): its length and its ink.
    fn why(&self, cx: &Ctx, line: &mut [u8], n: usize) -> (usize, Argb) {
        match &self.m.failed {
            Some(why) => (
                join(line, &[b"Couldn't play: ", why.get()]),
                kit::painted(cx, super::FOCUS),
            ),
            None => (n, DIM),
        }
    }
    /// Whether a fixed piece of the deck can't be read (an old card): the
    /// plain card then, for good. While the pieces are on their way the
    /// deck's own glass shows empty, so the page never shows the plain card
    /// first and swaps (R755: "the old version of the music player just
    /// poped up for a second before switching back to the new one").
    pub fn deck_failed(&self) -> bool {
        self.m
            .art
            .iter()
            .enumerate()
            .any(|(k, a)| !ARM.contains(&k) && k < BAR && *a == Thumb::Failed)
    }
    /// The meters on the deck (R708): eight bars of lit glass at the card's
    /// right, under the tonearm's pivot, each deep blue at its foot to cyan
    /// at its head with the lamp's line down its left, a peak cap over it
    /// and its reflection in the glass under it. Four fills a bar.
    pub fn meters(&self, f: &mut Frame, card: Rect) {
        // R1059 (the owner, 2026-12-24, kit 11: "the radio hero is NOT
        // animating"): a station plays with no card song's state, so its
        // bars, fed by its sound all along, were never drawn
        if self.m.playing.is_none() && self.m.station.is_none() {
            return;
        }
        const PITCH: u16 = 14;
        const TALL: u16 = 90;
        let (mx, floor) = (card.right() - 16 - 112, card.y + 102 + TALL);
        for k in 0..8 {
            let (b, p) = (u32::from(self.m.bars[k]), u32::from(self.m.peaks[k]));
            let h = (b * u32::from(TALL) / 240).max(3) as u16;
            let x = mx + k as u16 * PITCH;
            // its color by its height: blue to cyan
            let t = u32::from(h) * 255 / u32::from(TALL);
            let color = 0xFF00_0000 | (13 + 140 * t / 255) << 16 | (60 + 160 * t / 255) << 8 | 0xF0;
            // opaque parts set, the lamp's line and the reflection laid
            // over the bar and the glass (a translucent fill would show the
            // wallpaper under it, `Cmd::Fill`)
            let at = |r: Rect, color: u32, f: &mut Frame| {
                if let Some(r) = self.s.screen(r) {
                    f.push(if color >> 24 == 0xFF {
                        Cmd::Fill { r, color }
                    } else {
                        Cmd::Tint { r, color }
                    });
                }
            };
            at(Rect::new(x, floor - h, PITCH - 4, h), color, f);
            at(Rect::new(x + 1, floor - h, 2, h), 0x90FF_FFFF, f);
            // the peak cap laid over the glass: the light look makes its
            // white a translucent ink, which as a fill showed the
            // wallpaper through the card (R756's previews)
            let cap = (p * u32::from(TALL) / 240) as u16;
            if let Some(r) = self
                .s
                .screen(Rect::new(x, floor - cap.max(3) - 3, PITCH - 4, 2))
            {
                f.push(Cmd::Tint {
                    r,
                    color: 0xFFE8_FCFF,
                });
            }
            at(
                Rect::new(x, floor + 2, PITCH - 4, (h / 3).max(1)),
                color & 0x00FF_FFFF | 0x3000_0000,
                f,
            );
        }
    }
    /// The record's turn now, in 256ths: 33 1/3 turns a minute (a turn in
    /// 1.8 s) while it plays, still while held.
    pub fn turn_at(&self, p: Playing, ms: u32) -> u8 {
        if p.held {
            return self.m.label.map_or(0, |(_, t)| t);
        }
        ((u64::from(ms) * 256 / 1800) & 255) as u8
    }
    /// The player's plain card (an old card without the black-glass deck's
    /// pieces, and Videos): the song's cover or icon, its words, Back, Play
    /// or Pause, Next. Its cover opens the full-screen Music app (R756).
    pub fn plain_card(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        top: i32,
        playing: Option<Playing>,
        said: Option<Song>,
        video: bool,
    ) {
        if !video && self.m.app().is_none() {
            self.s.spot_at(
                Rect::new(MARGIN + 16, 16, THUMB, THUMB),
                H::of(Target::Full),
            );
        }
        let card = Rect::new(MARGIN, 0, WIDE, 128);
        self.s.panel(f, cx, card);
        // The song the OS's player has (R708), or nothing; where it plays
        // is the PLAYS TO row under this card. Its cover (R749) when the
        // song or the card has one, else the page's own picture.
        match (said.map(|_| self.m.cover), i16::try_from(top + 16)) {
            (Some(Thumb::Made(pic)), Ok(y)) if pic.h == THUMB => f.push(Cmd::Pic16 {
                x: card.x + 16,
                y,
                pic,
            }),
            _ => crate::icon_in(
                self.icons,
                f,
                cx,
                if video { I_PICTURES } else { I_MEDIA },
                b"Media",
                card.x + 16 + (THUMB - ICON) / 2,
                top + 16 + i32::from((THUMB - ICON) / 2),
            ),
        }
        // Its title as the song says it, else the file's name.
        let song = &self.files[0];
        let left = card.x + 16 + THUMB + 16;
        let wide = card.w - (left - card.x) - 16;
        let title = said.filter(|s| !s.title.get().is_empty());
        // R1143: a station on has no card song: its own name and song,
        // never the card's first song, "Ready"
        let on = self.m.station.filter(|_| !video && playing.is_none());
        let name = match (playing, title.as_ref()) {
            (None, _) if on.is_some() => on.as_ref().map_or(&b""[..], |s| s.name.get()),
            (Some(_), Some(s)) => s.title.get(),
            (Some(p), None) => song.name(usize::from(p.n)),
            // the first song cued for Play (R755), Music only
            (None, _) if video => b"Videos",
            (None, _) if song.n > 0 => song.name(0),
            (None, _) => b"Nothing playing",
        };
        crate::shared::fitted(f, top, left, 40, cx.fonts.title, TEXT, name, wide);
        // Under it: who and what album, "Paused" first while it is held.
        let mut line = [0u8; 208];
        let by = said
            .as_ref()
            .map_or((&[][..], &[][..]), |s| (s.artist.get(), s.album.get()));
        let between: &[u8] = if by.0.is_empty() || by.1.is_empty() {
            b""
        } else {
            b", "
        };
        let n = match (video, playing) {
            (true, _) => join(&mut line, &[b"Tap a film, or Play for the last one"]),
            (_, Some(p)) if by.0.is_empty() && by.1.is_empty() => join(
                &mut line,
                &[if p.held { &b"Paused"[..] } else { b"Playing" }],
            ),
            (_, Some(p)) => join(
                &mut line,
                &[
                    if p.held { &b"Paused: "[..] } else { b"" },
                    by.0,
                    between,
                    by.1,
                ],
            ),
            (_, None) if on.is_some() => join(
                &mut line,
                &[on.as_ref().map_or(&b""[..], |s| s.title.get())],
            ),
            (_, None) if song.n > 0 => join(&mut line, &[b"Ready: tap Play"]),
            (_, None) => join(&mut line, &[b"No songs on the card"]),
        };
        let (n, ink) = match video {
            true => (n, DIM),
            false => self.why(cx, &mut line, n),
        };
        crate::shared::fitted(f, top, left, 66, cx.fonts.ui, ink, &line[..n], wide);
        let kw = (wide - 16) / 3;
        let go = if playing.is_some_and(|p| !p.held) {
            &b"Pause"[..]
        } else {
            b"Play"
        };
        for (k, w) in [&b"Back"[..], go, b"Next"].into_iter().enumerate() {
            self.s.word_key(
                f,
                cx,
                Rect::new(left + k as u16 * (kw + 8), 78, kw, 40),
                w,
                H::of(Target::Player(k as u8)),
            );
        }
    }
}

/// The Music app's code's view of the ring (R787c): its own state, the
/// page's surface, the card's lists, and the few ring parts it reads.
pub struct View<'a, H: Host> {
    pub m: &'a mut Music,
    pub s: &'a mut rp_app::page::Surface<H, 72>,
    pub files: &'a mut [crate::Files; 3],
    pub air: crate::Air,
    pub icons: &'a [Option<Pic>; crate::ICONS],
    /// Spotify's library (the Music app's own program; the ring has none).
    pub cloud: Option<&'a mut crate::cloud::Cloud>,
}

/// The Music app's state read alone (R787c).
impl Music {
    /// R1062: the Lyrics page wants a frame at `now`: its words a pixel
    /// on, or a line lighting (a slow song's words move a few pixels a
    /// second: only those frames are drawn).
    #[must_use]
    pub fn lyrics_due(&self, now: u32) -> bool {
        if self.detail != Some(Detail::Lyrics) {
            return false;
        }
        let Some(p) = self.playing.filter(|p| self.lyrics.of == Some(p.n)) else {
            return false;
        };
        self.lyrics.moves(now, self.sung_ms(p, now), p.held)
    }

    /// R1062, R1086: where song `p` is now in ms: the place heard as the
    /// player last answered, run on by the clock from when that came in
    /// (the state asked each second), so a line comes on its own time.
    /// (It took the further of the whole seconds and the file's bytes gone,
    /// and a big cover's bytes put it 15 s ahead.)
    #[must_use]
    pub fn sung_ms(&self, p: Playing, now: u32) -> u32 {
        if p.held {
            p.ms
        } else {
            p.ms + now.wrapping_sub(self.placed_at).min(1500)
        }
    }

    /// R1048 (the owner: Now Playing's bar and time moved every 3 s or
    /// so): song `p`'s place as the deck shows it, its time (s) and its
    /// bar's thousandths, at every frame drawn: the player's last answer run
    /// on by the clock ([`Self::sung_ms`]). An answer can lie a little
    /// behind the clock (its way through the OS): held there, never stepped back; a seek or another song is
    /// followed at once.
    pub fn place(&mut self, p: Playing, total: u32, now: u32) -> (u32, u16) {
        let mut at = self.sung_ms(p, now);
        let (n, was) = self.place_at;
        if n == p.n && at < was && was - at < 1000 {
            at = was;
        }
        self.place_at = (p.n, at);
        let part = if total > 0 {
            u64::from(at) / u64::from(total)
        } else {
            u64::from(p.part)
        };
        (at / 1000, part.min(1000) as u16)
    }

    /// R1013: a station playing, as the deck plays a song (no card song
    /// plays, the station's stream does): live, so all of its bar is lit.
    #[must_use]
    pub fn live(&self) -> Option<Playing> {
        let s = self
            .station
            .filter(|s| s.phase == b'p' && self.playing.is_none())?;
        Some(Playing {
            n: super::RADIO_SONG,
            held: s.held,
            secs: 0,
            part: 1000,
            ms: 0,
            meters: self.live_meters,
        })
    }

    /// What the deck plays: a song, else a station.
    #[must_use]
    pub fn deck_playing(&self) -> Option<Playing> {
        self.playing.or_else(|| self.live())
    }

    /// After a piece of slot `k`'s cover (album `al`): the read done (or
    /// failed: the album has none, and its made sleeve stays); `started`:
    /// the picture's reading is still under way.
    pub fn sleeve_read(&mut self, started: bool, k: u8, al: u8) {
        if started {
            return;
        }
        self.sleeving = None;
        // answered, whatever came: not asked again before the next frame
        for w in self.shown.iter_mut().filter(|w| **w == al) {
            *w = u8::MAX;
        }
        let k = usize::from(k);
        if self.sleeves[k] == Thumb::Failed {
            self.bare[usize::from(al / 32)] |= 1 << (al % 32);
            (self.sleeves[k], self.sleeve_of[k]) = (Thumb::No, u8::MAX);
        }
    }

    /// The music's volume set (R764): shown at once and told to the player.
    /// The OS keeps it (R807).
    pub fn set_volume(&mut self, v: u8) {
        let v = v.min(100);
        if self.volume != Some(v) {
            self.volume = Some(v);
            self.want = Some(Want::Volume(v));
        }
    }

    /// Whether the deck's fixed pieces are read (the tonearm's place may
    /// be on its way: the deck draws without it meanwhile).
    pub fn deck_ready(&self) -> bool {
        self.art
            .iter()
            .enumerate()
            .take(super::DOCK_GO)
            .all(|(k, a)| ARM.contains(&k) || k == BAR || matches!(a, Thumb::Made(_)))
    }

    /// The next baked piece to read: the deck's, and the dock's in the app
    /// only (the card has no dock, and its program's icons fill the slots
    /// those would take).
    pub fn art_wanted(&self) -> Option<usize> {
        let n = if self.alone {
            self.art.len()
        } else {
            super::DOCK_GO
        };
        self.art[..n].iter().position(|a| *a == Thumb::No)
    }
    /// The next album cover to read: an album the last frame drew without
    /// its own (not one found to have none), into a free slot or one whose
    /// album is off the screen; a read under way goes on first.
    /// The covers' side on the page up: smaller beside their songs.
    pub fn sleeve_side(&self) -> u16 {
        if self.detail == Some(Detail::Cloud) {
            kit::MUSIC_ROW
        } else if self.app().is_none() {
            kit::MUSIC_CARD
        } else if self.detail.is_none() && self.app() == Some(Tab::Songs) {
            kit::MUSIC_SONG
        } else {
            kit::MUSIC_ALBUM
        }
    }
    pub fn sleeve_ask(&self) -> Option<Ask> {
        if let Some(k) = self.sleeving {
            return Some(Ask::Sleeve(k, self.sleeve_of[usize::from(k)]));
        }
        // (a page of Spotify's wants rows', which the PC has)
        if self.detail == Some(Detail::Cloud) {
            return None;
        }
        let al = self.shown.iter().copied().find(|&al| al != u8::MAX)?;
        let k = self.sleeves.iter().position(|t| *t == Thumb::No)?;
        Some(Ask::Sleeve(k as u8, al))
    }
    /// The softkeys while the app is open: Back (named for where it goes)
    /// and the other half of the app.
    pub fn app_softkeys(&self) -> (&'static str, &'static str) {
        // R867 (the owner 2026-12-18): Back left on every screen, one step
        // up (from Now Playing the app goes, kept); the main action right,
        // Play or Pause; the menu is the ⋯ at the top right, as every
        // full-screen app's (R864: "there isnt even a 3 dot setting menu")
        // R1060 (the owner's photo: "Play" while a station played): a
        // station playing is what Pause pauses
        let station =
            self.playing.is_none() && self.station.is_some_and(|s| s.phase == b'p' && !s.held);
        let playing = self.playing.is_some_and(|p| !p.held) || station;
        ("Back", if playing { "Pause" } else { "Play" })
    }
    /// The Music app's tab up, if it is open (never, in the ring's own
    /// program: the record opens the Music program, R763).
    pub const fn app(&self) -> Option<Tab> {
        self.app
    }
    /// Whether this is the Music app's own program (R763).
    pub const fn alone(&self) -> bool {
        self.alone
    }
}

/// The Music app's calls the previews and Settings' YOUR APPS make
/// (R787c: the work is the view's).
impl super::MusicApp {
    /// The deck's baked pieces handed in as the card gives them
    /// (`CARDPACK`): `piece` the file of each stem, so a preview draws the
    /// deck whole as the X51v does (the previews' shell asks no card).
    pub fn show_deck_art(&mut self, cx: &Ctx, piece: &dyn Fn(&[u8]) -> &'static [u8]) {
        use crate::shared::Ask;
        for k in 0..crate::shared::ART.len() {
            let mut stem = *crate::shared::ART[k].0;
            if crate::shared::ARM.contains(&k) {
                stem[3] = crate::shared::ARM_PLACES[usize::from(self.lib.m.arm_at)];
            }
            let b = piece(&stem);
            self.lib.asking = Some(Ask::Art(k as u8));
            let _ = self.lib.net_answer(!b.is_empty(), b, cx);
        }
        // the tonearm's next place, read ahead (both layers)
        for k in 0..2u8 {
            let at = self.lib.m.arm_in_at;
            if at == crate::shared::ARM_NONE {
                break;
            }
            let mut stem = *crate::shared::ART[crate::shared::ARM[usize::from(k)]].0;
            stem[3] = crate::shared::ARM_PLACES[usize::from(at) % crate::shared::ARM_PLACES.len()];
            let b = piece(&stem);
            self.lib.asking = Some(Ask::ArmIn(k, at));
            let _ = self.lib.net_answer(!b.is_empty(), b, cx);
        }
    }
    /// The app shown whole on tab `t` with `library` read (`CARDLIB`'s
    /// lines) and the player's answer `player` (previews, the PC's
    /// compose tests).
    pub fn show_music_app(&mut self, t: Tab, library: &[u8], player: &[u8]) {
        self.view().show_music_app(t, library, player)
    }
    /// The app shown on the page of the album named `album` (previews).
    pub fn show_music_album(&mut self, library: &[u8], player: &[u8], album: &[u8]) {
        self.view().show_music_album(library, player, album)
    }
    /// Songs rated `stars` (song, stars), its letter `held` under a finger
    /// or its sorts' list up (previews, R1103).
    pub fn show_songs(&mut self, stars: &[(u8, u8)], held: Option<u8>, open: bool) {
        self.lib.m.ratings_read = true;
        let v = self.view();
        for (i, &(s, n)) in stars.iter().enumerate() {
            if let Some(k) = v.rating_key(s) {
                v.m.ratings[i] = (k, n);
            }
        }
        (v.m.sl.held, v.m.sl.open) = (held, open);
    }
    /// Songs searched for `words` (previews, R813).
    pub fn show_find(&mut self, words: &[u8]) {
        let n = words.len().min(self.lib.m.query.len());
        self.lib.m.query[..n].copy_from_slice(&words[..n]);
        self.lib.m.query_n = n;
    }
    /// Lists with the card's playlists named by `names` (`CARDFILES pls`'s
    /// lines: `k|name`) (previews, R770).
    pub fn show_music_playlists(&mut self, library: &[u8], player: &[u8], names: &[u8]) {
        self.view().show_music_playlists(library, player, names)
    }
    /// Spotify's `list` with LegacySync's `lines` read (previews, K12);
    /// `name`: the album or playlist opened.
    pub fn show_spotify(&mut self, list: crate::cloud::List, name: &[u8], lines: &[u8]) {
        self.cloud.dock(true, b"https://pc.example.ts.net/link?k=0");
        self.cloud.show(list);
        self.cloud.name = Text::of(name);
        if self.cloud.page.take(lines) {
            self.cloud.load = crate::cloud::Load::Ready;
            self.lib.m.detail = Some(Detail::Cloud);
        }
    }
    /// A song of Spotify's playing with `lines` after it: on Now Playing, or
    /// `full`, all of it, and its row `held` with its menu open (previews,
    /// K12).
    pub fn show_spotify_next(
        &mut self,
        library: &[u8],
        player: &[u8],
        lines: &[u8],
        full: bool,
        held: Option<u8>,
    ) {
        self.show_music_app(Tab::Now, library, player);
        self.lib.m.hub_song = Text::of(b"spotify:track:0");
        self.cloud.queue(self.lib.m.hub_song.get());
        self.show_spotify(crate::cloud::List::Queue, b"", lines);
        self.lib.m.detail = full.then_some(Detail::Cloud);
        if let Some(k) = held {
            self.lib.m.alone = true;
            self.cloud.hold(usize::from(k));
            self.lib.m.mtarget = Some(Target::Cloud(k));
            self.lib.m.menu.open();
        }
    }
    /// Spotify searched for `words`, `kind` chosen, `lines` found (previews,
    /// K12).
    pub fn show_spotify_search(&mut self, words: &[u8], kind: u8, typing: bool, lines: &[u8]) {
        self.cloud.find = Text::of(words);
        self.cloud.kind = kind;
        self.show_spotify(crate::cloud::List::Found, b"", lines);
        self.cloud.typing = typing;
    }
    /// Now Playing with Up Next's row `k` held: its menu open (previews,
    /// R770: Move up and Move down).
    pub fn show_music_queue_menu(&mut self, library: &[u8], player: &[u8], k: u8) {
        self.view().show_music_queue_menu(library, player, k)
    }
    /// R1014's tuner on LegacySync's `lines` (a dial's page), the needle
    /// at `needle`, `saved` kept (previews).
    pub fn show_music_tuner(&mut self, lines: &[u8], needle: u32, saved: &[&[u8]]) {
        self.show_music_app(Tab::Now, b"", b"");
        self.cloud.dock(true, b"https://pc.example.ts.net/link?k=0");
        self.cloud.dial(crate::cloud::List::Popular, 0, b"");
        if self.cloud.page.take(lines) {
            self.cloud.load = crate::cloud::Load::Ready;
        }
        for (k, s) in saved.iter().enumerate() {
            self.lib.m.stations[k] = Text::of(s);
        }
        self.lib.m.detail = Some(Detail::Radio);
        self.lib.m.tune.set(crate::tuner::Band::Popular, needle);
    }
    /// R1013: a station tuned (`tuned`, as it is saved) playing on the
    /// deck, the player's answer `player` (previews).
    pub fn show_music_live(&mut self, tuned: &[u8], player: &[u8], saved: &[&[u8]]) {
        self.show_music_station(player);
        self.lib.m.tune.tuned = Text::of(tuned);
        self.lib.m.url = Text::of(crate::tuner::Station::read(tuned).url);
        for (k, s) in saved.iter().enumerate() {
            self.lib.m.stations[k] = Text::of(s);
        }
        self.lib.m.song.n = Some(crate::shared::RADIO_SONG);
    }
    /// Now Playing while a station plays: the player's answer `player`
    /// with its `R` line (previews, R772).
    pub fn show_music_station(&mut self, player: &[u8]) {
        self.view().show_music_station(player)
    }
    /// R1060 (the owner's photo: a station playing, the bar still the last
    /// card song): `library` read and its song `n` kept to play again, as
    /// after it was paused, a station shown over it (previews).
    pub fn show_music_cued(&mut self, library: &[u8], n: u8) {
        self.lib.m.lib.add(0, library);
        let len = self.lib.m.lib.songs[usize::from(n)].secs;
        self.lib.m.resume = Some((n, 30, len));
    }
    /// R1062: the song playing with its `.lrc` read, on its Lyrics page
    /// when `page` (previews; the song's words `words`, as the card's).
    pub fn show_music_lyrics(&mut self, words: &[u8], lrc: &[u8], page: bool) {
        let Some(p) = self.lib.m.playing else { return };
        self.lib.m.song = crate::shared::Song::of(p.n, words);
        self.lib.m.lyrics.take(p.n, lrc);
        self.lib.m.lyrics.moved = 0;
        if page {
            self.lib.m.detail = Some(Detail::Lyrics);
        }
    }
    /// R1062: the player's once-a-second answer, the song at `ms` as the
    /// app's clock is at `now` (the checks that sing a song through).
    pub fn show_music_sung(&mut self, ms: u32, now: u32) {
        if let Some(p) = self.lib.m.playing.as_mut() {
            p.ms = ms;
            self.lib.m.placed_at = now;
        }
    }
    /// R1060: the page as it is (Radio's tuner, say), `tuned` (as saved)
    /// playing with the player's answer `player` (previews).
    pub fn show_music_tuned_playing(&mut self, tuned: &[u8], player: &[u8]) {
        self.lib.m.playing = None;
        self.lib.m.station = crate::shared::station_of(player);
        self.lib.m.tune.tuned = Text::of(tuned);
        self.lib.m.url = Text::of(crate::tuner::Station::read(tuned).url);
        self.lib.m.song.n = Some(crate::shared::RADIO_SONG);
    }
    /// Open URL's page with `history` kept (previews, R772).
    pub fn show_music_open_url(&mut self, history: &[&[u8]]) {
        self.view().show_music_open_url(history)
    }
    /// A menu page's events: Back to the app; on Settings a row's tap (or
    /// the D-pad's) steps it, kept at once; Shuffle and Repeat told to the
    /// OS's queue.
    /// Straight to the Music app's Settings page (Settings > YOUR APPS,
    /// `rp_app::INTENT_SETTINGS`: One Settings, R586; full-screen-apps.md
    /// F6), Back leaving it for the app as from its own menu.
    pub fn show_settings(&mut self) {
        self.view().show_settings()
    }
}

/// The page's target type the Music app draws into (R787c): its own
/// targets wrapped, and the two host keys it uses (the apps' menu key, a
/// Bluetooth row), so the app's code names no page's targets.
pub trait Host: Copy + PartialEq + core::fmt::Debug {
    /// The app's target `t` as the page's.
    fn of(t: Target) -> Self;
    /// The app's own target, if this is one.
    fn music(self) -> Option<Target>;
    /// The apps' menu key.
    const MENU: Self;
    /// A Bluetooth row (`n`: 0 the controller, 1 the sound).
    fn ready(n: u8) -> Self;
}

/// The seek groove, ended 12 px before words `w` wide right-aligned at
/// `right` (never longer than its own).
fn groove_before(right: u16, w: u16) -> Rect {
    let mut g = seek_groove();
    let end = right.saturating_sub(w + 12);
    g.w = g.w.min(end.saturating_sub(g.x));
    g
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
