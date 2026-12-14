//! The ring's seven pages beside Today (docs/design/spb-pages.md, the
//! owner's rulings for the carousel, 2026-12-04, and SPB-7f): Games,
//! Applications, Music, Videos, Pictures, Agenda and System, one program
//! the shell opens on a page ([`rp_app::INTENT_PAGE`]), drawn in the apps'
//! frosted Aero glass over the wallpaper (SPB-7e).
//!
//! Iterate, don't imitate (rule 0), per part:
//! - **SPB Mobile Shell 3's panels** were each a plug-in of the shell, in
//!   memory all the time; Android's launcher pages are one app holding
//!   every widget. Ours is one program loaded only while a page beside
//!   Today is up (Today itself stays the shell's), so the seven pages cost
//!   no RAM at home, and each page reads only what it shows: the card's
//!   files listed when its page first opens, thumbnails cut once by the
//!   one JPEG reader (`rp_pim::jpeg`), the agenda from the one store.
//! - **Turning pages**: SPB swiped panels and had no keys for it; WM5 had
//!   no pages. Ours turns by a swipe, by the softkeys (named for the pages
//!   beside, so a key says where it goes), and by the D-pad past the last
//!   thing on a side, so every page is reachable by stylus, finger and
//!   D-pad alike (the owner's rule, 2026-12-03); the page past either end
//!   is Today, the ring closed.
//! - **Applications**: WM5's Start > Programs was a folder window; SPB's
//!   launcher a grid of big icons. Ours is the grid with the icons the
//!   Classic desktop already cut for the card (`DKI48`: no second set),
//!   favourites first.
//! - **Pictures**: WM5's Pictures & Videos read every file whole for its
//!   thumbnails; ours reads a picture a piece at a time into a 96 px
//!   square (the reader shrinks as it decodes: no full-size picture is
//!   ever held), and a picture chosen becomes the wallpaper in one tap.
//! - **System**: WM5 kept brightness five screens deep in Settings; ours
//!   puts what a PDA changes daily on one page, each switch the system's
//!   own checked change ([`Program::change`]), and what has no driver yet
//!   says so plainly rather than pretending.

#![no_std]
#![forbid(unsafe_code)]

use rp_app::kit::{self, DIM, FOCUS, Focus, Hits, KeyState, TEXT};
use rp_app::radio;
use rp_app::scroll::{Answer, List};
use rp_app::system::{Change, Name, Place, System};
use rp_app::{
    Argb, Cmd, Ctx, Event, Frame, Key, NetAsk, Pic, Program, Rect, Reply, Text, W, clock,
};

mod music_app;
pub use music_app::Tab;

/// The Music app's tabs in order (previews, the PC's compose tests).
#[must_use]
pub fn music_app_tabs() -> [Tab; 5] {
    music_app::TABS
}

/// The pages, in the ring's order after Today.
pub const PAGES: [&str; 7] = rp_app::system::RING_PAGES;
/// Page numbers.
pub const GAMES: u8 = 0;
/// Applications.
pub const APPLICATIONS: u8 = 1;
/// Music.
pub const MUSIC: u8 = 2;
/// Videos.
pub const VIDEOS: u8 = 3;
/// Pictures.
pub const PICTURES: u8 = 4;
/// Agenda.
pub const AGENDA: u8 = 5;
/// System.
pub const SYSTEM: u8 = 6;

/// Each page's hint of colour (the owner: "hints of color is ok").
const TINTS: [Argb; 7] = [
    kit::tint::CALCULATOR,
    FOCUS,
    kit::tint::CONTACTS,
    kit::tint::CALENDAR,
    kit::tint::NOTES,
    kit::tint::TASKS,
    FOCUS,
];

/// The pages' window: under the title band, above the page dots.
pub const VIEW: Rect = Rect::new(0, kit::CONTENT.y, W, kit::CONTENT.h);
const MARGIN: u16 = 16;
const WIDE: u16 = W - 2 * MARGIN;
/// The page dots' strip (the kit's foot).
const DOTS: Rect = kit::FOOT;
/// A swipe this far across turns the page (the shell's Weather pages').
const SWIPE: u16 = 80;

/// The icon files' order (Classic's `ICONS`, `cargo xtask`'s `DKI48`).
const ICON_FILE: [u8; 5] = *b"DKI48";
const ICON: u16 = 48;
/// How many icons the file holds.
const ICONS: usize = 28;
const I_CALENDAR: u8 = 0;
const I_TASKS: u8 = 1;
const I_NOTES: u8 = 2;
const I_INBOX: u8 = 3;
const I_CONTACTS: u8 = 4;
const I_WEATHER: u8 = 5;
const I_BROWSER: u8 = 6;
const I_MEDIA: u8 = 7;
/// The generic games icon.
const I_GAMES: u8 = 8;
/// Half-Life's slot: the shell puts the game's own icon in it.
const I_HALF_LIFE: u8 = rp_app::system::GAME_ICONS[0];
const I_SETTINGS: u8 = 9;
const I_CALCULATOR: u8 = 14;
const I_FILES: u8 = 15;
const I_CLOCK: u8 = 19;
const I_PICTURES: u8 = 20;
const I_RECORD: u8 = 25;
const I_READER: u8 = 26;

/// Where a program's tile goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Go {
    /// Out of the pages.
    Place(Place),
    /// Another of the pages.
    Page(u8),
}

const fn not_yet(n: &[u8]) -> Go {
    Go::Place(Place::NotYet(Name::of(n)))
}

/// Applications' programs: icon, name, where it goes.
pub const PROGRAMS: [(u8, &[u8], Go); 16] = [
    (I_CALENDAR, b"Calendar", Go::Place(Place::App(0))),
    (I_CONTACTS, b"Contacts", Go::Place(Place::App(1))),
    (I_TASKS, b"Tasks", Go::Place(Place::App(2))),
    (I_WEATHER, b"Weather", Go::Place(Place::Weather)),
    (I_NOTES, b"Notes", Go::Place(Place::App(3))),
    (I_CALCULATOR, b"Calculator", Go::Place(Place::App(4))),
    (I_SETTINGS, b"Settings", Go::Place(Place::App(5))),
    (I_GAMES, b"Games", Go::Page(GAMES)),
    (I_MEDIA, b"Music", Go::Page(MUSIC)),
    (I_PICTURES, b"Pictures", Go::Page(PICTURES)),
    (I_CLOCK, b"Agenda", Go::Page(AGENDA)),
    (I_INBOX, b"Inbox", not_yet(b"Inbox")),
    (I_BROWSER, b"Browser", not_yet(b"Browser")),
    (I_FILES, b"Files", not_yet(b"Files")),
    (I_RECORD, b"Record", not_yet(b"Record")),
    (I_READER, b"Reader", not_yet(b"Reader")),
];
/// The favourites (Applications' first row): [`PROGRAMS`]' first four.
const FAVOURITES: usize = 4;

/// The card's files a page lists: its kind's word (`rp_today::cardfiles`).
const KINDS: [&[u8]; 3] = [b"mus", b"vid", b"pic"];
/// The files a list keeps (the card's answer names 250 at most, R758).
pub const FILES: usize = 250;
/// A file's name kept.
type FileName = Text<40>;
/// The pictures given thumbnails (the first of the list).
pub const THUMBS: usize = 16;
const THUMB: u16 = kit::PHOTO.0;
const _: () = assert!(kit::PHOTO.0 as usize == rp_pim::jpeg::SIDE);
/// A thumbnail's cell: four across.
const CELL: u16 = (WIDE - 3 * 8) / 4;

/// What a touch or the D-pad can act on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    /// Games: Play (Half-Life in Game Mode).
    Play,
    /// Games: game `n`'s tile.
    Game(u8),
    /// Games: "Add a game".
    AddGame,
    /// Applications: program `n` of [`PROGRAMS`].
    Program(u8),
    /// Music, Videos: the player's keys (0 back, 1 play or pause, 2 next).
    Player(u8),
    /// Music: the album cover's row (find it online).
    FindCover,
    /// Music: every song's missing cover looked up (R749).
    FindAll,
    /// Pictures: the chosen picture made the playing song's album cover.
    MakeCover,
    /// Music, Videos: file `n` of the page's list.
    File(u8),
    /// Pictures: picture `n`.
    Picture(u8),
    /// Pictures: the chosen picture made the wallpaper.
    MakeWallpaper,
    /// Agenda: the clock.
    Clock,
    /// Agenda: an occurrence (Calendar opens).
    Event(u8),
    /// Agenda: a task due (Tasks opens).
    Task(u8),
    /// System: a status key (Wi-Fi and Bluetooth open Wireless; the
    /// others have no driver yet).
    Status(u8),
    /// Games' ready card's row `n` (the controller, the sound): Bluetooth.
    Ready(u8),
    /// System: a SCREEN row (brightness, contrast, look): Settings opens.
    Screen(u8),
    /// System: all of Settings.
    Settings,
    /// Page dot `n` (0: Today).
    Dot(u8),
    /// Music: the record, which opens the full-screen app (R756).
    Full,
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
    /// The delete's confirm: Delete, Cancel (R763).
    Delete(bool),
    /// The letter rail's letter.
    Letter(u8),
    /// An album's or an artist's Play.
    PlayAll,
    /// An album's or an artist's Shuffle.
    ShuffleAll,
    /// The apps' menu key (the Music app as its own program, R763).
    Menu,
    /// Now Playing's volume slider (R764).
    Volume,
    /// Open URL's line, typed again (R763).
    Url,
    /// Open URL's station `k` of the history.
    Station(u8),
    /// The station card's keys: 0 pause or play, 1 stop.
    Radio(u8),
}

/// The song number the OS plays a station as (R763).
pub const RADIO_SONG: u8 = 255;
/// Stations kept in Open URL's history (Windows Media Player kept its
/// last URLs the same way).
pub const STATIONS: usize = 8;

/// A station as the player's answer tells it (its `R` line, R763).
#[derive(Clone, Copy, Debug)]
pub struct Station {
    /// `c` connecting, `p` playing, `f` stopped.
    pub phase: u8,
    /// Paused.
    pub held: bool,
    /// The station's name.
    pub name: Text<48>,
    /// The song title it gave last.
    pub title: Text<64>,
    /// Why it stopped (the OS's number).
    pub why: u8,
    /// The station's HTTP status, where it refused.
    pub status: u16,
}

/// The `R` line of the player's answer, if a station plays or stopped.
fn station_of(body: &[u8]) -> Option<Station> {
    let line = body.split(|&c| c == b'\n').find(|l| l.starts_with(b"R "))?;
    let held = body.starts_with(b"H ");
    let phase = *line.get(2)?;
    let rest = line.get(4..).unwrap_or(&[]);
    let mut s = Station {
        phase,
        held,
        name: Text::EMPTY,
        title: Text::EMPTY,
        why: 0,
        status: 0,
    };
    match phase {
        b'p' => {
            let tab = rest.iter().position(|&c| c == b'\t').unwrap_or(rest.len());
            s.name = Text::of(&rest[..tab]);
            s.title = Text::of(rest.get(tab + 1..).unwrap_or(&[]));
        }
        b'f' => {
            let mut w = rest.split(|&c| c == b' ');
            let mut n = || core::str::from_utf8(w.next()?).ok()?.parse::<u16>().ok();
            s.why = n().unwrap_or(4).min(6) as u8;
            s.status = n().unwrap_or(0);
        }
        b'c' => {}
        _ => return None,
    }
    Some(s)
}

/// A stopped station's reason, as the station card says it.
#[must_use]
pub fn station_why(s: &Station) -> &'static [u8] {
    match s.why {
        0 => b"Wi-Fi isn't connected",
        1 => b"Secure (https) stations can't play yet",
        2 => b"That isn't a station's address",
        3 => b"The station's name wasn't found",
        5 => b"The station refused",
        6 => b"The station stopped and didn't come back",
        _ => b"The station didn't answer",
    }
}

/// System's status keys, and each one's state word: Wi-Fi and Bluetooth
/// open Wireless (its own program, docs/design/wireless.md); Sound says
/// the music's volume, its slider under the keys (R764); the battery has
/// no driver yet and says so.
const STATUS: [(&[u8], &[u8]); 4] = [
    (b"Battery", b"NOT YET"),
    (b"Wi-Fi", b"WIRELESS"),
    (b"Bluetooth", b"WIRELESS"),
    (b"Sound", b"VOLUME"),
];

/// System's DEVICE rows: what the X51v is (facts, never settings).
const DEVICE: [(&[u8], &[u8]); 3] = [
    (b"Device", b"Dell Axim X51v"),
    (b"Screen", b"480 x 640, 16-bit"),
    (b"Memory", b"64 MB"),
];
/// A card list's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Got {
    /// Not asked yet (asked when its page is up).
    No,
    /// Asked.
    Asking,
    /// Its answer read.
    Yes,
    /// No card, or it couldn't be read.
    Failed,
}

/// A thumbnail's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Thumb {
    No,
    Made(Pic),
    Failed,
}

/// The card question in flight.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ask {
    Icons,
    List(u8),
    /// Picture `n`'s bytes from an offset.
    Thumb(u8),
    /// A word to the OS's music player (`CARDPLAY`, R708).
    Player(Want),
    /// Song `n`'s own words and whether it has a cover (`CARDSONG`, R749).
    Song(u8),
    /// The Music app's library from song `n` (`CARDLIB`, R756).
    Lib(u8),
    /// The song's cover from an offset (`CARDCOVER`).
    Cover(u8),
    /// An album's cover into the Music app's slot `k` (R756: `CARDCOVER`
    /// of the album's first song).
    Sleeve(u8, u8),
    /// The album's cover asked of the network (`COVER`: the user's key).
    Find,
    /// The cover found kept on the card for song `n`'s album (`CARDKEEP`).
    Keep(u8),
    /// One of the black-glass page's baked layers ([`ART`], `CARDPACK`).
    Art(u8),
    /// The tonearm's layer `k` (0 black, 1 light) at place `p`, into the
    /// incoming pair ([`Pages::arm_in`]), read ahead of the arm drawn.
    ArmIn(u8, u8),
    /// "Find all missing covers" (R749): song `n`'s words (`CARDSONG`),
    /// its album asked of the network, and the find kept (`CARDKEEP`).
    SweepSong(u8),
    FindAll,
    KeepAll(u8),
    /// Picture `p` of the card kept as song `n`'s album cover, copied on
    /// the card (`CARDPICK p n`, R749: a cover chosen by hand).
    Pick(u8, u8),
    /// R763's playlists: the card's list (`CARDFILES pls`), playlist `k`'s
    /// songs (`CARDPLS k`), the queue kept as one (`CARDPLSSAVE`), one
    /// this OS made taken away (`CARDPLSDROP k`).
    Pls,
    PlsOpen(u8),
    PlsSave,
    PlsDrop(u8),
    /// Song `n` deleted from the card (`CARDDEL n`), confirmed.
    Del(u8),
    /// R763's internet radio: the typed station played (`CARDRADIO
    /// length`, its URL the body).
    Radio,
}

/// "Find all missing covers" (R749, the owner: "put some effort into the
/// album cover fetch"): the card's songs gone through in order, each one
/// with no cover in it or kept for its album asked of the network by its
/// artist and album and the find kept, one question at a time; started
/// only by the user's key, as the single search is (no name leaves the
/// X51v unasked). A song whose album was just kept reads as covered when
/// it is reached, so an album is looked up once.
#[derive(Clone, Copy)]
struct Sweep {
    /// The song being looked at, and the list's length.
    at: u8,
    of: u8,
    /// Covers found and kept so far.
    found: u8,
    /// Where the song being looked at stands.
    find: Find,
    /// Its words, once read.
    words: Song,
}

/// The black-glass Music page's baked pieces (R708; xtask's
/// `music_mockups::card_files`, from the mock-up's own painters): the card
/// stem, the picture's width (in words for a coverage layer, pixels for a
/// colored one) and height, and the color a layer is drawn in ([`ORB`]:
/// a colored picture, `Cmd::Pic`). The record's, the sleeve's and the
/// tonearm's black then light 4-bit coverage layers (`Cmd::Cover`), then
/// the orb keys.
const ART: [(&[u8; 5], u16, u16, u32); 13] = [
    (b"MUSRB", kit::MUSIC_DISC / 8, kit::MUSIC_DISC, 0xFF00_0000),
    (b"MUSRW", kit::MUSIC_DISC / 8, kit::MUSIC_DISC, 0xFFF2_FFFF),
    (
        b"MUSSB",
        (kit::MUSIC_SLEEVE + 16) / 8,
        kit::MUSIC_SLEEVE + 16,
        0xFF00_0000,
    ),
    (
        b"MUSSW",
        (kit::MUSIC_SLEEVE + 16) / 8,
        kit::MUSIC_SLEEVE + 16,
        0xFFFF_FFFF,
    ),
    (
        b"MUS0B",
        kit::MUSIC_ARM.0 / 8,
        kit::MUSIC_ARM.1,
        0xFF00_0000,
    ),
    (
        b"MUS0W",
        kit::MUSIC_ARM.0 / 8,
        kit::MUSIC_ARM.1,
        0xFFF8_FFFF,
    ),
    (b"MUSOP", 64, 64, ORB),
    (b"MUSOH", 64, 64, ORB),
    (b"MUSOB", 40, 40, ORB),
    (b"MUSON", 40, 40, ORB),
    // the record's reflection in the glass floor
    (
        b"MUSMB",
        kit::MUSIC_DISC / 8,
        kit::MUSIC_MIRROR,
        0xFF00_0000,
    ),
    (
        b"MUSMW",
        kit::MUSIC_DISC / 8,
        kit::MUSIC_MIRROR,
        0xFFF2_FFFF,
    ),
    // the transport's pill of black glass, as the mock-up paints it
    // (R755: four flat fills stood in for it, and the page didn't look
    // like the mock-up)
    (b"MUSBR", BAR_W, BAR_H, ORB),
];
/// [`ART`]'s transport bar, and its size.
const BAR: usize = 12;
const BAR_W: u16 = kit::MUSIC_BAR.0;
const BAR_H: u16 = kit::MUSIC_BAR.1;
/// The tonearm's places across a song, as their card stems name them
/// (the stem's fourth letter; xtask's `music_mockups::ARM_PLACES`): its
/// outer groove first.
const ARM_PLACES: &[u8; 16] = b"0123456789ACDEFG";
/// [`ART`]'s tonearm layers.
const ARM: [usize; 2] = [4, 5];
/// [`Pages::arm_in_at`] with nothing read ahead.
const ARM_NONE: u8 = u8::MAX;

/// [`ART`]'s mark of a colored picture.
const ORB: u32 = 0;
/// The black-glass deck's card, tall (`a2_stage`'s).
const DECK: u16 = 380;
/// The made sleeve's color while the song shows no cover (the mock-up's
/// album color).
const SLEEVE: u32 = 0xFF3A_2E5C;

/// Half the label's side.
const fn side_half() -> u16 {
    (turn::SIDE / 2) as u16
}

/// The deck's seek bar's groove, in the page's content (the deck at its
/// top): the pen's x on it is the song's part.
fn seek_groove() -> Rect {
    let card = Rect::new(MARGIN, 0, WIDE, DECK);
    Rect::new(card.x + 68, card.y + 305, card.w - 136, 4)
}

/// `secs` as m:ss into `out`: its length.
fn clock_of(secs: u32, out: &mut [u8; 12]) -> usize {
    let mut d = [0u8; 4];
    let m = num((secs / 60) as usize, &mut d);
    let n = m.len();
    out[..n].copy_from_slice(m);
    out[n] = b':';
    out[n + 1] = b'0' + ((secs % 60) / 10) as u8;
    out[n + 2] = b'0' + (secs % 10) as u8;
    n + 3
}

/// The playing song as it says itself (R749): its title, artist and
/// album, and its cover's kind on the card (`J` a JPEG, `P` a PNG, `-`
/// none).
#[derive(Clone, Copy)]
struct Song {
    /// The song of the list these are of.
    n: Option<u8>,
    title: Text<96>,
    artist: Text<96>,
    album: Text<96>,
    kind: u8,
}

impl Song {
    fn none(n: Option<u8>) -> Self {
        Self {
            n,
            title: Text::of(b""),
            artist: Text::of(b""),
            album: Text::of(b""),
            kind: b'-',
        }
    }

    /// `CARDSONG`'s answer read: three lines, then "length kind place".
    fn of(n: u8, body: &[u8]) -> Self {
        let mut l = body.split(|c| *c == b'\n');
        let mut line = || Text::of(l.next().unwrap_or(&[]));
        let (title, artist, album) = (line(), line(), line());
        let kind = l
            .next()
            .and_then(|w| w.split(|c| *c == b' ').nth(1)?.first().copied())
            .unwrap_or(b'-');
        Self {
            n: Some(n),
            title,
            artist,
            album,
            kind,
        }
    }
}

/// The online search for the playing album's cover.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Find {
    /// Not asked.
    Idle,
    /// The user asked: the question goes out, or is out.
    Asking,
    /// A picture came: being kept on the card.
    Keeping,
    /// The network knows no cover for the album.
    NotFound,
    /// No connection to ask over.
    NoLink,
    /// Found, but the card did not keep it.
    NotKept,
}

/// The decoder's slot number for the playing song's cover (the
/// Pictures page's thumbnails are 0 to 15).
const COVER: u8 = u8::MAX;
/// The picture slot a found cover waits in for the card, its bytes in
/// the slot's words: one of the store's wallpaper-tile slots (free on
/// this page), 92 KB, three times the largest 250-pixel JPEG the relay
/// makes.
const FETCH: (u16, u16) = kit::THUMB;

/// The words the Music page sends the player: a song of the card's list
/// from its start, pause (or go on), or only "how is it?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Song(u8),
    Pause,
    State,
    /// The queue's next and the one before (R756: the OS's queue).
    Next,
    Back,
    /// The needle to a part, in thousandths.
    Seek(u16),
    Shuffle(bool),
    /// Off, all, one.
    Repeat(u8),
    /// The app's list as the queue (its songs in `qsend`), from song `n`.
    Queue(u8),
    /// The song ended, back to its start (the menu's Stop, R763).
    Stop,
    /// The music's volume, 0-100 (R764).
    Volume(u8),
    /// R763's queue editing: song n (by artist a) to play next, at the
    /// queue's end, out of it; every song but the one playing out.
    After(u8, u8),
    Add(u8, u8),
    Drop(u8),
    Clear,
    /// Song n one place up or down the queue (Move Up, Move Down).
    Shift(u8, bool),
    /// The player's sound (R763), one number: volume leveling (0 by
    /// song, 1 by album, 2 off) + 3 x (the equalizer's curve, 0 off to 3,
    /// + 4 x the speaker's tuning, 0 or 1).
    Sound(u8),
    /// R763's sleep timer, minutes (0 off).
    Sleep(u16),
}

/// The player as it last answered: the song of the list, held (paused)
/// or playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Playing {
    n: u8,
    held: bool,
    /// Seconds played, and thousandths of the song.
    secs: u32,
    part: u16,
    /// The decoder's eight meters, 0..=15 (R708).
    meters: [u8; 8],
}

/// Shuffle and repeat from the player's answer (R756): `S shuffle repeat`,
/// or a playing line's sixth and seventh words.
/// The sleep timer's minutes left in the player's answer (its `Z n`
/// line, R763), if it is set.
fn sleep_of(body: &[u8]) -> Option<u16> {
    let line = body.split(|&c| c == b'\n').find(|l| l.starts_with(b"Z "))?;
    core::str::from_utf8(&line[2..]).ok()?.trim().parse().ok()
}

fn modes_of(body: &[u8]) -> Option<(bool, u8)> {
    let line = body.split(|&c| c == b'\n').next()?;
    let mut w = line.split(|&c| c == b' ');
    let skip = match w.next()? {
        b"S" => 0,
        b"P" | b"H" => 4,
        _ => return None,
    };
    let mut w = w.skip(skip);
    let mut n = || core::str::from_utf8(w.next()?).ok()?.parse::<u8>().ok();
    let (s, r) = (n()?, n()?);
    Some((s == 1, r.min(2)))
}

/// The queue's line in the player's answer, `Q at` and two hex digits a
/// song, into `out`: how many, and the place of the one playing.
/// The volume from the player's answer (R764): its `V n` line.
fn volume_of(body: &[u8]) -> Option<u8> {
    let line = body.split(|&c| c == b'\n').find(|l| l.starts_with(b"V "))?;
    let v = core::str::from_utf8(&line[2..])
        .ok()?
        .trim()
        .parse::<u8>()
        .ok()?;
    Some(v.min(100))
}

fn queue_of(body: &[u8], out: &mut [u8; FILES]) -> (u8, u8) {
    let Some(line) = body.split(|&c| c == b'\n').find(|l| l.starts_with(b"Q ")) else {
        return (0, 0);
    };
    let mut w = line[2..].split(|&c| c == b' ');
    let at = w
        .next()
        .and_then(|a| core::str::from_utf8(a).ok()?.parse::<u8>().ok())
        .unwrap_or(0);
    let hex = w.next().unwrap_or(&[]);
    let mut n = 0;
    for &[hi, lo] in hex.as_chunks::<2>().0 {
        let d = |c: u8| (c as char).to_digit(16);
        if let (Some(a), Some(b), Some(o)) = (d(hi), d(lo), out.get_mut(n)) {
            *o = (a * 16 + b) as u8;
            n += 1;
        }
    }
    (n as u8, at)
}

/// The player's answer read: `P n secs part`, `H n secs part` or `S`.
fn playing_of(body: &[u8]) -> Option<Playing> {
    let mut w = body.split(|c| c.is_ascii_whitespace());
    let held = match w.next()? {
        b"P" => false,
        b"H" => true,
        _ => return None,
    };
    let n = core::str::from_utf8(w.next()?).ok()?.parse().ok()?;
    let mut num = || core::str::from_utf8(w.next()?).ok()?.parse::<u32>().ok();
    let (secs, part) = (num().unwrap_or(0), num().unwrap_or(0).min(1000) as u16);
    // the meters as eight hex digits; an older player sends none
    let mut meters = [0u8; 8];
    if let Some(m) = w.next().filter(|m| m.len() == 8) {
        for (o, c) in meters.iter_mut().zip(m) {
            *o = (*c as char).to_digit(16).unwrap_or(0) as u8;
        }
    }
    Some(Playing {
        n,
        held,
        secs,
        part,
        meters,
    })
}

/// One kind's files on the card.
#[derive(Clone, Copy)]
struct Files {
    got: Got,
    n: u8,
    names: [FileName; FILES],
}

impl Files {
    const fn new() -> Self {
        Self {
            got: Got::No,
            n: 0,
            names: [FileName::EMPTY; FILES],
        }
    }

    fn name(&self, k: usize) -> &[u8] {
        self.names.get(k).map_or(&[], |t| t.get())
    }
}

/// A pen stroke in progress.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    x: u16,
    y: u16,
    across: bool,
}

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`): one list for [`Pages::opened`] and
/// [`Pages::opened_in`].
macro_rules! pages_start {
    ($page:expr, $sys:expr; $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Pages {
            page: $page,
            sys: $sys,
            list: List::new(),
            spots: Hits::new(),
            dots: Hits::new(),
            fsel: None,
            tall: 0,
            stroke: None,
            down: None,
            icons: @each None,
            icons_got: Got::No,
            files: @each Files::new(),
            thumbs: @each Thumb::No,
            dec: rp_pim::jpeg::Decoder::new(),
            acc: None,
            reading: 0,
            started: false,
            asking: None,
            want: None,
            playing: None,
            asked_player: false,
            song: Song::none(None),
            cover: Thumb::No,
            art: [Thumb::No; ART.len()],
            label: None,
            bars: [0; 8],
            peaks: [0; 8],
            land: 0,
            mirror: None,
            out: 0,
            arm_at: 0,
            arm_in: [Thumb::No; 2],
            arm_in_at: ARM_NONE,
            find: Find::Idle,
            fetched: None,
            sweep: None,
            picked: None,
            chosen: None,
            change: None,
            said: $page,
            air: Air::NONE,
            app: None,
            alone: false,
            menu: rp_app::menu::Menu::new(),
            mpage: None,
            mprefs: [0; music_app::SETTINGS.len()],
            mprefs_read: false,
            mscroll: rp_app::scroll::List::new(),
            mrows: [Rect::new(0, 0, 0, 0); music_app::SETTINGS.len()],
            mfocus: None,
            detail: None,
            opening: None,
            lib: @with music_app::Library::make,
            queue: [0; FILES],
            qlen: 0,
            qat: 0,
            modes: (false, 0),
            qsend: [[0; 2]; FILES],
            qn: 0,
            after_queue: None,
            rail: Hits::new(),
            seeking: false,
            volume: None,
            voluming: false,
            vol_kept: None,
            vol_read: false,
            vol_dirty: false,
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
            ratings: [(0, 0); music_app::RATED],
            ratings_read: false,
            rating_row: None,
            query: [0; 24],
            query_n: 0,
            searching: false,
            pls: [FileName::EMPTY; music_app::PLS],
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
            typing_url: false,
            stations: [Text::EMPTY; STATIONS],
            stations_read: false,
            stations_dirty: false,
            radio_go: false,
            pls_drop: None,
            confirm_del: None,
            deleting: None,
            ms: 0,
            sleeves: [Thumb::No; music_app::SLEEVES],
            sleeve_of: [u8::MAX; music_app::SLEEVES],
            sleeving: None,
            bare: [0; 8],
            shown: [u8::MAX; music_app::SLEEVES],
        })
    };
}

/// R780: the two programs built from this crate each say which they are,
/// so the compiler drops the other's half. Windows Mobile's Media Player
/// and its Today plug-in were two copies of the player; ours stays one
/// crate (the page's widget and the app never drift), and the features
/// (`only-ring` for the ring's program, `only-music` for the Music
/// program, both passed by `xtask` per program) fold the page, the app's
/// tab and `alone` to constants: every path the program can't reach is
/// gone at compile time, none of it decided at run time. The PC's tests and
/// previews build neither, and see both.
const RING_ONLY: bool = cfg!(feature = "only-ring");
const MUSIC_ONLY: bool = cfg!(feature = "only-music");

/// The pages.
pub struct Pages {
    page: u8,
    sys: System,
    list: List,
    /// Every target, in the page's content (row 0 is the window's top
    /// with the list at rest), so the D-pad reaches what is scrolled away.
    spots: Hits<Hit, 72>,
    /// The page dots (fixed on screen).
    dots: Hits<Hit, 8>,
    /// The D-pad's focus.
    fsel: Option<Hit>,
    /// The page's height (content px).
    tall: u16,
    stroke: Option<Stroke>,
    /// The softkey or tile under the pen.
    down: Option<Hit>,
    icons: [Option<Pic>; ICONS],
    icons_got: Got,
    files: [Files; 3],
    thumbs: [Thumb; THUMBS],
    /// The picture being read: its decoder and its sums' slot.
    dec: rp_pim::jpeg::Decoder,
    acc: Option<Pic>,
    /// The offset of the picture's next piece, and whether its reading
    /// has started.
    reading: u64,
    started: bool,
    asking: Option<Ask>,
    /// The word waiting to go to the music player, what it last answered,
    /// and whether it has been asked since the Music page came up.
    want: Option<Want>,
    playing: Option<Playing>,
    asked_player: bool,
    /// The playing song's words, its cover decoded, the online search
    /// for one, and a found cover's bytes waiting for the card (R749).
    song: Song,
    cover: Thumb,
    /// The black-glass page's layers ([`ART`]), once read.
    art: [Thumb; ART.len()],
    /// The record's label as last turned, and the turn it shows.
    label: Option<(Pic, u8)>,
    /// The meters as drawn (sixteenths of a step: they fall smoothly) and
    /// their peak caps, which hold and then fall slower.
    bars: [u8; 8],
    peaks: [u8; 8],
    /// How far the needle is down on the record (0 lifted, 100 on).
    land: u8,
    /// The sleeve's cover flipped and faded for the glass floor, made once
    /// a cover (the cover's picture it was made from).
    mirror: Option<(Pic, Pic)>,
    /// How far the record is out of its sleeve (0 in, 100 out).
    out: u8,
    /// The tonearm's place ([`ARM_PLACES`]) its drawn layers are at.
    arm_at: u8,
    /// The tonearm's next place read ahead into its own pair (black,
    /// light), swapped in whole when the song reaches it: the arm drawn
    /// never leaves the screen while its next place comes (the owner, kit
    /// os-0030: "is the animation for the song playing supposed to have the
    /// needle and needle arm dissapear?").
    arm_in: [Thumb; 2],
    /// The place [`Self::arm_in`] holds or is reading ([`ARM_NONE`]: none).
    arm_in_at: u8,
    find: Find,
    fetched: Option<(Pic, u32)>,
    /// "Find all missing covers", while it runs or once it is done.
    sweep: Option<Sweep>,
    /// A picture chosen as the album's cover: the picture, the song, and
    /// how it stands (asking, kept: `Idle`, or `NotKept`).
    picked: Option<(u8, u8, Find)>,
    /// Pictures' chosen picture.
    chosen: Option<u8>,
    change: Option<Change>,
    /// The page last said in the run log ([`Program::log`]).
    said: u8,
    /// The radios as the OS told them (R682: System's tiles and Games'
    /// ready card read them live).
    air: Air,
    /// The full-screen Music app (R756): its tab while open, a list opened
    /// from Albums or Artists, and its opening or closing (when it began,
    /// and whether it closes).
    app: Option<music_app::Tab>,
    detail: Option<music_app::Detail>,
    opening: Option<(u32, bool)>,
    /// The Music app as its own program (R763, `rp-app-music`): the shell's
    /// window, opening and menu; its Back to the Music page.
    alone: bool,
    /// The apps' menu (`rp_app::menu`), the page it opened (Settings,
    /// About, a song's details), the Settings' values and rows.
    menu: rp_app::menu::Menu,
    mpage: Option<rp_app::menu::Pick>,
    mprefs: [u8; music_app::SETTINGS.len()],
    mprefs_read: bool,
    /// The Settings page's list (R763: eight rows, more than one screen).
    mscroll: rp_app::scroll::List,
    mrows: [Rect; music_app::SETTINGS.len()],
    mfocus: Option<usize>,
    /// The card's songs grouped and sorted, read a page at a time.
    lib: music_app::Library,
    /// The OS's queue as it last answered: the songs, how many, which is
    /// playing; and shuffle, repeat (0 off, 1 all, 2 one).
    queue: [u8; FILES],
    qlen: u8,
    qat: u8,
    modes: (bool, u8),
    /// A list sent as the queue (song, artist), how many; a word that
    /// follows it (shuffle on or off).
    qsend: [[u8; 2]; FILES],
    qn: u8,
    after_queue: Option<Want>,
    /// The letter rail's targets (fixed on the screen).
    rail: Hits<Hit, 28>,
    /// The pen is dragging the needle.
    seeking: bool,
    /// The music's volume as the player last said (R764), and the pen
    /// dragging its slider.
    volume: Option<u8>,
    voluming: bool,
    /// The volume kept in the store (R764: across restarts): read at the
    /// first frame, told to the player once if it differs from the
    /// player's (a restart's default); a change waits for the next frame to
    /// be kept.
    vol_kept: Option<u8>,
    vol_read: bool,
    vol_dirty: bool,
    /// R763: a song row held (tap-and-hold, Windows Mobile's way to a
    /// row's menu): when the pen went down; and the row the menu acts on.
    held_at: Option<u32>,
    mtarget: Option<Hit>,
    /// The hold's own lift still to come (not a tap outside the menu).
    held_open: bool,
    /// Back or Next held (R763, Windows Media Player's rewind and fast
    /// forward): the scrub's direction, its last step (ms) and steps so far.
    scrub: Option<(bool, u32, u16)>,
    /// The last song that would not play and the player's reason (R763:
    /// Windows Media Player's Error details), until a song plays.
    failed: Option<Text<48>>,
    /// The player's sleep timer, minutes left (R763), if set.
    sleep: Option<u16>,
    /// R763's resume: the last song played, where, and its length (kept
    /// in the store: "Music resume"); when it was last kept (its secs);
    /// a resume under way (the needle's part to send once it plays).
    resume: Option<(u8, u32, u16)>,
    resume_read: bool,
    resume_kept: Option<(u8, u32)>,
    resume_seek: Option<(u8, u16)>,
    /// R763's ratings (Windows Media Player's stars): each rated song's
    /// key (its title and length, so a card's songs renumbered keep
    /// theirs) and its stars, kept in the store ("Music ratings"); read
    /// once; Song details' Rating row as last drawn.
    ratings: [(u32, u8); music_app::RATED],
    ratings_read: bool,
    rating_row: Option<(Rect, u8)>,
    /// R763's search: what is typed, and whether the keyboard is up.
    query: [u8; 24],
    query_n: usize,
    searching: bool,
    /// R763's playlists: the card's (names as it gives them), read once
    /// the library is; the one opened and its songs; a name being typed
    /// for the queue kept as one; a save or a delete waiting to go.
    pls: [FileName; music_app::PLS],
    npls: u8,
    pls_got: Got,
    pls_for: Option<u8>,
    pls_songs: [u8; FILES],
    pls_n: u8,
    pls_read: Got,
    naming: bool,
    pl_name: [u8; 24],
    pl_name_n: usize,
    pls_save: bool,
    /// R763's internet radio: the station playing (or why it stopped),
    /// Open URL's typed line and whether it is being typed, the
    /// history (newest first, read from the store once) and a play asked.
    pub(crate) station: Option<Station>,
    pub(crate) url: Text<200>,
    pub(crate) typing_url: bool,
    pub(crate) stations: [Text<200>; STATIONS],
    pub(crate) stations_read: bool,
    pub(crate) stations_dirty: bool,
    pub(crate) radio_go: bool,
    pls_drop: Option<u8>,
    /// R763's delete from the card: the song being confirmed, and the
    /// one confirmed waiting to go.
    confirm_del: Option<u8>,
    deleting: Option<u8>,
    /// The clock as the last event or frame told it (ms).
    ms: u32,
    /// The Music app's album covers (R756): the pictures, whose album each
    /// is, the one being read, the albums found to have none (a bit
    /// each), and the albums the last frame drew without theirs.
    sleeves: [Thumb; music_app::SLEEVES],
    sleeve_of: [u8; music_app::SLEEVES],
    sleeving: Option<u8>,
    bare: [u32; 8],
    shown: [u8; music_app::SLEEVES],
}

/// The radios as the OS tells an open program: on or off, the network
/// joined, and the paired devices connected now.
#[derive(Clone, Copy)]
struct Air {
    wifi: bool,
    bt: bool,
    /// The joined network's name.
    net: Option<([u8; 32], u8)>,
    /// Paired devices told: id, kind, connected, name.
    devs: [Option<Told>; 6],
}

/// A paired device as told: id, kind, connected, name and its length.
type Told = (u8, radio::Kind, bool, [u8; 32], u8);
/// A ready card's row: title, note, value, target.
type ReadyRow<'a> = (&'a [u8], &'a [u8], &'a [u8], Option<Hit>);

impl Air {
    const NONE: Self = Self {
        wifi: false,
        bt: false,
        net: None,
        devs: [None; 6],
    };

    /// The first connected device of `kind`'s name.
    fn connected(&self, kind: radio::Kind) -> Option<&[u8]> {
        self.devs
            .iter()
            .flatten()
            .find(|d| d.1 == kind && d.2)
            .map(|d| &d.3[..usize::from(d.4)])
    }

    /// How many are connected.
    fn count(&self) -> u8 {
        self.devs.iter().flatten().filter(|d| d.2).count() as u8
    }

    fn note(&mut self, n: radio::Note) -> bool {
        match n {
            radio::Note::Radios { wifi, bt } => {
                self.wifi = wifi;
                self.bt = bt;
                if !wifi {
                    self.net = None;
                }
            }
            radio::Note::WifiJoined { name, len, .. } => self.net = Some((name, len.min(32))),
            radio::Note::WifiLeft => self.net = None,
            radio::Note::FileOffered { .. } | radio::Note::FileDone { .. } => {}
            radio::Note::Found {
                id,
                name,
                len,
                kind,
                paired: true,
                connected,
            } => {
                let at = self
                    .devs
                    .iter()
                    .position(|d| d.is_some_and(|d| d.0 == id))
                    .or_else(|| self.devs.iter().position(Option::is_none));
                if let Some(k) = at {
                    self.devs[k] = Some((id, kind, connected, name, len.min(32)));
                }
            }
            _ => return false,
        }
        true
    }
}

impl Pages {
    /// The pages as an opening asks: on page `intent - INTENT_PAGE`
    /// (Games when it names none).
    #[must_use]
    pub fn opened(sys: System, intent: u8) -> Self {
        let page = Self::first_page(intent);
        pages_start!(page, sys; value)
    }

    /// [`Self::opened`] made straight into the program's slot, a field at a
    /// time (`rp_hal_mem::in_place!`): made whole and moved it took a
    /// 7,240 B frame in the program's entry (`cargo xtask ci`'s stack
    /// rule, 2026-12-05).
    pub fn opened_in(
        slot: &mut core::mem::MaybeUninit<Self>,
        sys: System,
        intent: u8,
    ) -> &mut Self {
        let page = Self::first_page(intent);
        pages_start!(page, sys; slot,)
    }

    /// The full-screen Music app as its own program (R763): the pages'
    /// Music app, whole from the start, in the shell's window (its opening
    /// the shell's, in depth), made straight into the program's slot.
    pub fn music_in(slot: &mut core::mem::MaybeUninit<Self>, sys: System) -> &mut Self {
        let p = pages_start!(MUSIC, sys; slot,);
        p.alone = true;
        p.app = Some(music_app::Tab::Now);
        p
    }

    /// [`Self::music_in`] by value (the PC's tests and previews).
    #[must_use]
    pub fn music(sys: System) -> Self {
        let mut p = pages_start!(MUSIC, sys; value);
        p.alone = true;
        p.app = Some(music_app::Tab::Now);
        p
    }

    /// The page an opening names (Games when it names none).
    fn first_page(intent: u8) -> u8 {
        intent
            .checked_sub(rp_app::INTENT_PAGE)
            .filter(|&p| usize::from(p) < PAGES.len())
            .unwrap_or(GAMES)
    }

    /// The page up.
    #[must_use]
    pub const fn page(&self) -> u8 {
        if MUSIC_ONLY { MUSIC } else { self.page }
    }

    /// The Music app's tab up, if it is open (never, in the ring's own
    /// program: the record opens the Music program, R763).
    pub(crate) const fn app(&self) -> Option<music_app::Tab> {
        if RING_ONLY { None } else { self.app }
    }

    /// Whether this is the Music app's own program (R763).
    pub(crate) const fn alone(&self) -> bool {
        if RING_ONLY {
            false
        } else {
            MUSIC_ONLY || self.alone
        }
    }

    /// The D-pad's focus.
    #[must_use]
    pub const fn focus(&self) -> Option<Hit> {
        self.fsel
    }

    /// Where `h` was drawn last, on the screen as the shell hosts the
    /// program (the emulator's happy path taps it), if it is in the
    /// window now.
    #[must_use]
    pub fn spot(&self, h: Hit) -> Option<Rect> {
        if let Some(r) = self.dots.find(h) {
            return Some(r);
        }
        let r = self.screen(self.spots.find(h)?)?;
        let v = r.intersect(&VIEW);
        (!v.is_empty()).then_some(v)
    }

    /// The card's answer to a list, as the shell hands it (tests, the
    /// previews: "n|name" lines).
    pub fn take_list(&mut self, kind: u8, body: &[u8]) {
        let Some(f) = self.files.get_mut(usize::from(kind)) else {
            return;
        };
        f.n = 0;
        for line in body.split(|&c| c == b'\n') {
            let Some(bar) = line.iter().position(|&c| c == b'|') else {
                continue;
            };
            if usize::from(f.n) < FILES {
                f.names[usize::from(f.n)] = FileName::of(&line[bar + 1..]);
                f.n += 1;
            }
        }
        f.got = Got::Yes;
    }

    /// The icons as the card's `DKI48` holds them (tests, the previews).
    pub fn take_icons(&mut self, body: &[u8], cx: &Ctx) {
        self.icons_got = Got::Failed;
        let Some(pics) = cx.pics else { return };
        let each = usize::from(ICON) * usize::from(ICON) * 4;
        for (i, slot) in self.icons.iter_mut().enumerate() {
            if !wanted(i as u8) || slot.is_some() {
                continue;
            }
            let Some(from) = body.get(i * each..(i + 1) * each) else {
                continue;
            };
            let Some(p) = pics.alloc(ICON, ICON) else {
                continue;
            };
            pics.write(p, |px| {
                for (o, b) in px.iter_mut().zip(from.as_chunks::<4>().0) {
                    *o = u32::from_le_bytes(*b);
                }
            });
            *slot = Some(p);
        }
        self.icons_got = Got::Yes;
    }

    /// Picture `n`'s thumbnail given whole (tests, the previews).
    pub fn take_thumb(&mut self, n: u8, pic: Pic) {
        if let Some(t) = self.thumbs.get_mut(usize::from(n)) {
            *t = Thumb::Made(pic);
        }
    }

    // ---- turning ----

    fn turn(&mut self, by: i8) -> Reply {
        let next = i16::from(self.page()) + i16::from(by);
        if !(0..PAGES.len() as i16).contains(&next) {
            // Past either end: Today, the ring closed.
            return Reply::Close;
        }
        self.go(next as u8);
        Reply::Redraw
    }

    /// A sideways swipe (R701; the D-pad turns straight, R730): the carousel
    /// lifted with the page beside in the glow (Today past either end),
    /// Today's way on every page; the softkeys, named for the pages
    /// beside, still turn straight to them.
    fn ring(&self, by: i8) -> Reply {
        let next = i16::from(self.page()) + i16::from(by);
        let card = if (0..PAGES.len() as i16).contains(&next) {
            next as u8 + 1
        } else {
            0
        };
        Reply::Open(Place::Ring(card))
    }

    fn go(&mut self, p: u8) {
        if p != self.page() {
            self.page = p;
            self.list.top();
            self.fsel = None;
            self.chosen = None;
            self.spots.clear();
            // the player may have moved on while another page showed
            self.asked_player = false;
        }
    }

    /// A key of the Music page's player, or a song tapped: the word for
    /// the OS's player. Back and next stay inside the card's list.
    fn play(&mut self, h: Hit) -> Reply {
        let songs = self.files[0].n;
        let now = self.playing;
        self.want = match (h, now) {
            (Hit::File(n), _) => Some(Want::Song(n)),
            (Hit::Player(1), Some(_)) => Some(Want::Pause),
            // stopped: the last song from where it was left (R763)
            (Hit::Player(1), None) if self.resume_ok().is_some() => {
                let (n, part) = self.resume_ok().unwrap_or((0, 0));
                self.resume_seek = Some((n, part));
                Some(Want::Song(n))
            }
            (Hit::Player(1), None) if songs > 0 => Some(Want::Song(0)),
            // Back, as every modern player has it (R755, the owner: the
            // buttons "very broken"): past 3 s the song again from its
            // start, else the one before; the first song starts over.
            // (R756: the OS's queue decides which: the app's list, shuffled
            // or not, repeat as set)
            (Hit::Player(0), Some(_)) => Some(Want::Back),
            (Hit::Player(2), Some(_)) => Some(Want::Next),
            // Stopped: Back plays the first song (the one shown cued),
            // Next the one after it.
            (Hit::Player(0), None) if songs > 0 => Some(Want::Song(0)),
            (Hit::Player(2), None) if songs > 0 => Some(Want::Song(1.min(songs - 1))),
            _ => None,
        };
        Reply::Redraw
    }

    fn act(&mut self, h: Hit) -> Reply {
        let open = |p: Place| Reply::Open(p);
        match h {
            Hit::Play | Hit::Game(_) => open(Place::Game(0)),
            Hit::AddGame => open(Place::NotYet(Name::of(b"Add a game"))),
            Hit::Program(n) => match PROGRAMS.get(usize::from(n)).map(|p| p.2) {
                Some(Go::Place(p)) => open(p),
                Some(Go::Page(p)) => {
                    self.go(p);
                    Reply::Redraw
                }
                None => Reply::Nothing,
            },
            Hit::Player(_) | Hit::File(_) if self.page() == MUSIC => self.play(h),
            // Asked only here, on the user's own key: the artist's and
            // album's names leave the device (security.md).
            Hit::FindCover => {
                if !matches!(self.find, Find::Asking | Find::Keeping)
                    && !self.song.album.get().is_empty()
                {
                    self.find = Find::Asking;
                }
                Reply::Redraw
            }
            Hit::FindAll => {
                let of = self.files[0].n;
                if of > 0
                    && self
                        .sweep
                        .is_none_or(|s| s.at >= s.of || s.find == Find::NoLink)
                {
                    self.sweep = Some(Sweep {
                        at: 0,
                        of,
                        found: 0,
                        find: Find::Idle,
                        words: Song::none(None),
                    });
                }
                Reply::Redraw
            }
            Hit::Player(_) | Hit::File(_) => open(Place::NotYet(Name::of(b"Video player"))),
            Hit::Picture(n) => {
                self.chosen = Some(n);
                self.fsel = Some(h);
                self.picked = None;
                Reply::Redraw
            }
            Hit::MakeCover => match (self.chosen, self.playing) {
                (Some(pic), Some(p)) if self.picked.is_none_or(|k| k.2 != Find::Asking) => {
                    self.picked = Some((pic, p.n, Find::Asking));
                    Reply::Redraw
                }
                _ => Reply::Nothing,
            },
            Hit::MakeWallpaper => match self.chosen {
                Some(n) => {
                    self.change = Some(Change::OwnWallpaper(u16::from(n)));
                    Reply::Redraw
                }
                None => Reply::Nothing,
            },
            Hit::Clock => open(Place::NotYet(Name::of(b"Clock & Alarms"))),
            Hit::Event(_) => open(Place::App(0)),
            Hit::Task(_) => open(Place::App(2)),
            Hit::Status(1) => open(Place::App(rp_app::system::WIRELESS)),
            Hit::Status(2) | Hit::Ready(_) => open(Place::Bluetooth),
            // Sound: its slider is the row under the keys (R764)
            Hit::Status(3) => {
                self.fsel = Some(Hit::Volume);
                Reply::Redraw
            }
            Hit::Status(n) => open(Place::NotYet(Name::of(
                STATUS.get(usize::from(n)).map_or(b"That", |s| s.0),
            ))),
            Hit::Screen(_) => open(Place::App(5)),
            Hit::Settings => open(Place::App(5)),
            Hit::Dot(0) => Reply::Close,
            Hit::Dot(n) => {
                self.go(n - 1);
                Reply::Redraw
            }
            // the full-screen Music app's (R756)
            _ => self.app_act(h, self.ms).unwrap_or(Reply::Nothing),
        }
    }

    /// The ring's page: its band (unless the Music app's opening draws
    /// its own), its scrolling content, the D-pad's ring, the dots.
    fn ring_page(&mut self, f: &mut Frame, cx: &Ctx, band: bool) {
        if band {
            let mut sum = Text::<48>::EMPTY;
            self.summary(cx, &mut sum);
            kit::large_title(
                f,
                cx,
                kit::BAND_TOP,
                PAGES[usize::from(self.page())].as_bytes(),
                sum.get(),
                TINTS[usize::from(self.page())],
            );
        }
        self.spots.clear();
        let outer = self.list.window(f, VIEW);
        let top = i32::from(VIEW.y) - self.list.offset();
        self.tall = self.draw_page(f, cx, top);
        f.push(Cmd::Clip { r: outer });
        self.list.fit(self.tall, VIEW.h);
        self.focus_ring(f);
        self.draw_dots(f, cx);
    }

    // ---- input ----

    /// A content rect on the screen now (the list's offset applied), if
    /// any part of it is on the screen's rows.
    fn screen(&self, r: Rect) -> Option<Rect> {
        let y = i32::from(VIEW.y) + i32::from(r.y) - self.list.offset();
        let (top, bottom) = (y.max(0), y + i32::from(r.h));
        (bottom > top && top < 640).then(|| Rect::new(r.x, top as u16, r.w, (bottom - top) as u16))
    }

    /// The screen point `(x, y)` in the page's content.
    fn content(&self, x: u16, y: u16) -> Option<(u16, u16)> {
        if !VIEW.contains_point(x, y) {
            return None;
        }
        let cy = i32::from(y) - i32::from(VIEW.y) + self.list.offset();
        u16::try_from(cy).ok().map(|cy| (x, cy))
    }

    fn hit_at(&self, x: u16, y: u16) -> Option<Hit> {
        if let Some(h) = self.dots.at(x, y).or_else(|| self.rail.at(x, y)) {
            return Some(h);
        }
        let (x, cy) = self.content(x, y)?;
        self.spots.at(x, cy)
    }

    /// The D-pad's ring, where its target is on the screen.
    fn focus_ring(&self, f: &mut Frame) {
        if let Some(r) = self.fsel.and_then(|h| self.spot(h)) {
            let mut fc = Focus::default();
            fc.set(r);
            fc.ring(f, core::iter::once(r));
        }
    }

    /// The D-pad's focus moved by arrow `k` to the nearest target that
    /// way (the list scrolled to it): `false` when there is none.
    fn step_focus(&mut self, k: Key) -> bool {
        let mut f = Focus::default();
        if let Some(r) = self.fsel.and_then(|h| self.spots.find(h)) {
            f.set(r);
        }
        if f.step(k, self.spots.rects()) {
            let r = f.rect().unwrap_or(VIEW);
            self.fsel = self.spots.at(r.x + r.w / 2, r.y + r.h / 2);
            self.list
                .show(i32::from(r.y), i32::from(r.h), i32::from(VIEW.h));
            return true;
        }
        false
    }

    /// The full-screen Music app's keys (R756): the softkeys Back and the
    /// app's other half, the D-pad through its targets, its left and right
    /// the needle (the seek bar focused) or a letter (Songs), else past the
    /// last target the tab beside.
    fn app_key(&mut self, k: Key) -> Reply {
        let ms = self.ms;
        match k {
            // its own program's Now Playing: back to the Music page, as
            // an app closes (R763)
            Key::SoftLeft
                if self.alone()
                    && self.detail.is_none()
                    && self.app() == Some(music_app::Tab::Now) =>
            {
                Reply::Open(Place::PageBack(MUSIC))
            }
            Key::SoftLeft => {
                self.app_back(ms);
                Reply::Animate
            }
            Key::SoftRight => {
                self.app_tab(self.app_next_tab());
                Reply::Redraw
            }
            Key::Enter => self.fsel.map_or(Reply::Nothing, |h| self.act(h)),
            Key::Left | Key::Right if self.app_side_key(k == Key::Right) => Reply::Redraw,
            // On the three-dot key (in the band, not the page's content):
            // nothing above it; any other arrow back to the page's top
            Key::Up if matches!(self.fsel, Some(Hit::Menu)) => Reply::Nothing,
            Key::Down | Key::Left | Key::Right if matches!(self.fsel, Some(Hit::Menu)) => {
                self.fsel = None;
                if self.step_focus(Key::Down) {
                    Reply::Redraw
                } else {
                    Reply::Nothing
                }
            }
            Key::Up | Key::Down | Key::Left | Key::Right => {
                if self.step_focus(k) {
                    return Reply::Redraw;
                }
                match k {
                    // Past the top: the three-dot key (full-screen-apps.md
                    // F8; R775's conformance check found it out of the
                    // D-pad's reach: it is a band target, not the page's)
                    Key::Up if self.alone() && self.dots.find(Hit::Menu).is_some() => {
                        self.fsel = Some(Hit::Menu);
                        Reply::Redraw
                    }
                    Key::Left if self.app_turn(-1) => Reply::Redraw,
                    Key::Right if self.app_turn(1) => Reply::Redraw,
                    _ => Reply::Nothing,
                }
            }
            Key::App => Reply::Nothing,
        }
    }

    fn key(&mut self, k: Key) -> Reply {
        match k {
            Key::SoftLeft => self.turn(-1),
            Key::SoftRight => self.turn(1),
            Key::Enter => self.fsel.map_or(Reply::Nothing, |h| self.act(h)),
            // the needle stepped on the page's deck too
            Key::Left | Key::Right
                if matches!(self.fsel, Some(Hit::Seek | Hit::Volume))
                    && self.app_side_key(k == Key::Right) =>
            {
                Reply::Redraw
            }
            Key::Up | Key::Down | Key::Left | Key::Right => {
                if self.step_focus(k) {
                    return Reply::Redraw;
                }
                match k {
                    // Past the last thing on a side: straight to the card
                    // beside, Today past either end (R730, the owner,
                    // 2026-12-11: "pushing left and right out of the
                    // screen should just switch to a different card"; the
                    // stylus's swipe still lifts the carousel).
                    Key::Left => self.turn(-1),
                    Key::Right => self.turn(1),
                    _ => Reply::Nothing,
                }
            }
            Key::App => Reply::Nothing,
        }
    }

    fn pen(&mut self, e: Event, cx: &Ctx) -> Reply {
        let ms = cx.ms;
        match e {
            Event::PenDown { x, y } => {
                self.stroke = Some(Stroke {
                    x,
                    y,
                    across: false,
                });
                self.down = self.hit_at(x, y);
                // the needle and the letters follow the pen (R756)
                match self.down {
                    Some(Hit::Seek) if self.playing.is_some() => {
                        self.seeking = true;
                        self.want = Some(Want::Seek(self.seek_part(x)));
                        return Reply::Redraw;
                    }
                    // the volume follows the pen (R764); on a page that
                    // scrolls (System) only once the pen goes sideways, so
                    // a drag up the page started on the slider still
                    // scrolls it (a tap sets it as the pen lifts)
                    Some(Hit::Volume) if self.app().is_some() => {
                        self.voluming = true;
                        self.set_volume(music_app::volume_at(x));
                        return Reply::Redraw;
                    }
                    Some(h @ Hit::Letter(_)) => {
                        self.down = None;
                        return self.act(h);
                    }
                    _ => {}
                }
                let _ = self.list.event(e, VIEW, ms);
                let row = self.alone() && matches!(self.down, Some(Hit::Song(_) | Hit::Queue(_)));
                let scrub = self.playing.is_some() && matches!(self.down, Some(Hit::Player(0 | 2)));
                if row || scrub {
                    // the hold timed by the ticks (R763)
                    self.held_at = Some(ms);
                    return Reply::Animate;
                }
                Reply::Redraw
            }
            Event::PenMove { x, y } => {
                if self.seeking {
                    self.want = Some(Want::Seek(self.seek_part(x)));
                    return Reply::Redraw;
                }
                if self.voluming {
                    self.set_volume(music_app::volume_at(x));
                    return Reply::Redraw;
                }
                if self.down == Some(Hit::Volume)
                    && let Some(s) = self.stroke
                {
                    let (dx, dy) = (x.abs_diff(s.x), y.abs_diff(s.y));
                    if dx > rp_app::scroll::DRAG_PX && dx > dy {
                        self.voluming = true;
                        self.set_volume(music_app::volume_at(x));
                        return Reply::Redraw;
                    }
                }
                if let Some(h @ Hit::Letter(_)) = self.rail.at(x, y) {
                    return self.act(h);
                }
                if let Some(s) = self.stroke.as_mut()
                    && !s.across
                    && x.abs_diff(s.x) > rp_app::scroll::DRAG_PX
                    && x.abs_diff(s.x) > y.abs_diff(s.y)
                {
                    s.across = true;
                    self.down = None;
                }
                if self.stroke.is_some_and(|s| s.across) {
                    return Reply::Nothing;
                }
                match self.list.event(e, VIEW, ms) {
                    Answer::Moved => {
                        self.down = None;
                        Reply::Animate
                    }
                    _ => Reply::Nothing,
                }
            }
            Event::PenUp { x, y } => {
                if core::mem::take(&mut self.voluming) {
                    self.stroke = None;
                    self.down = None;
                    self.set_volume(music_app::volume_at(x));
                    return Reply::Redraw;
                }
                if core::mem::take(&mut self.seeking) {
                    self.stroke = None;
                    self.down = None;
                    self.want = Some(Want::Seek(self.seek_part(x)));
                    return Reply::Redraw;
                }
                self.held_at = None;
                if self.scrub.take().is_some() {
                    // the scrub ends where it is: no Back or Next
                    self.stroke = None;
                    self.down = None;
                    self.asked_player = false;
                    return Reply::Redraw;
                }
                let s = self.stroke.take();
                let a = self.list.event(e, VIEW, ms);
                let down = self.down.take();
                // a tap on the slider (a page's: it waited for the pen)
                if down == Some(Hit::Volume) && a != Answer::Moved {
                    self.fsel = Some(Hit::Volume);
                    self.set_volume(music_app::volume_at(x));
                    return Reply::Redraw;
                }
                if let Some(s) = s
                    && s.across
                {
                    if x.abs_diff(s.x) >= SWIPE && self.app().is_some() {
                        // in the Music app: the tab beside
                        self.app_turn(if x < s.x { 1 } else { -1 });
                        return Reply::Redraw;
                    }
                    if x.abs_diff(s.x) >= SWIPE {
                        // A swipe left: the carousel, the page on the
                        // right in the glow (R701).
                        return self.ring(if x < s.x { 1 } else { -1 });
                    }
                    return Reply::Redraw;
                }
                match a {
                    Answer::Moved => Reply::Animate,
                    _ => match (down, self.hit_at(x, y)) {
                        // Acts where the touch went down and came up.
                        (Some(d), Some(u)) if d == u => self.act(d),
                        _ => Reply::Redraw,
                    },
                }
            }
            Event::Tick => {
                // Back or Next held: the needle scrubs (R763)
                if let Some((ahead, last, steps)) = self.scrub {
                    if ms.wrapping_sub(last) >= music_app::SCRUB_MS {
                        self.scrub = Some((ahead, ms, steps.saturating_add(1)));
                        self.scrub_step(ahead, steps);
                    }
                    return Reply::Animate;
                }
                if let Some(t) = self.held_at
                    && matches!(self.down, Some(Hit::Player(0 | 2)))
                {
                    if ms.wrapping_sub(t) >= music_app::HOLD_MS {
                        self.held_at = None;
                        let ahead = self.down == Some(Hit::Player(2));
                        self.down = None;
                        self.scrub = Some((ahead, ms, 1));
                        self.scrub_step(ahead, 0);
                    }
                    return Reply::Animate;
                }
                // a row held long enough: its menu (R763)
                if let Some(t) = self.held_at {
                    if !matches!(self.down, Some(Hit::Song(_) | Hit::Queue(_))) {
                        self.held_at = None;
                    } else if ms.wrapping_sub(t) >= music_app::HOLD_MS {
                        self.held_at = None;
                        self.mtarget = self.down.take();
                        self.stroke = None;
                        self.held_open = true;
                        self.menu.open();
                        return Reply::Redraw;
                    } else {
                        return Reply::Animate;
                    }
                }
                match self.list.event(e, VIEW, ms) {
                    Answer::Moved => Reply::Animate,
                    _ => Reply::Nothing,
                }
            }
            _ => Reply::Nothing,
        }
    }

    // ---- drawing ----

    /// A target at content rect `r`: kept for the pen and the D-pad.
    fn spot_at(&mut self, r: Rect, h: Hit) {
        self.spots.add(r, h);
    }

    /// The key state of target `h`: glowing when chosen or focused,
    /// pressed under the pen.
    fn state(&self, h: Hit) -> KeyState {
        if self.down == Some(h) {
            KeyState::Down
        } else if self.fsel == Some(h) {
            KeyState::On
        } else {
            KeyState::Rest
        }
    }

    /// Icon `i` with its top left at x, y (content), or its initial on a
    /// plain key while the card's icons aren't in (a missing part draws
    /// plainly, never vanishes).
    fn icon(&self, f: &mut Frame, cx: &Ctx, i: u8, name: &[u8], x: u16, y: i32) {
        let Ok(sy) = i16::try_from(y) else { return };
        match self.icons.get(usize::from(i)).copied().flatten() {
            Some(pic) => f.push(Cmd::Pic { x, y: sy, pic }),
            None => {
                if let Ok(uy) = u16::try_from(y) {
                    let r = Rect::new(x + 4, uy + 4, ICON - 8, ICON - 8);
                    kit::round_rect(f, cx, r, kit::alpha(0xFF50_5866, 0xC0));
                    kit::centred(
                        f,
                        r,
                        r.y + 28,
                        cx.fonts.title,
                        TEXT,
                        &name[..1.min(name.len())],
                    );
                }
            }
        }
    }

    fn draw_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        match self.page() {
            GAMES => self.games(f, cx, top),
            APPLICATIONS => self.applications(f, cx, top),
            MUSIC | VIDEOS => self.media(f, cx, top),
            PICTURES => self.pictures(f, cx, top),
            AGENDA => self.agenda(f, cx, top),
            _ => self.system_page(f, cx, top),
        }
    }

    /// The page's summary under its name.
    fn summary(&self, cx: &Ctx, out: &mut Text<48>) {
        let mut b = [0u8; 48];
        let mut n = 0;
        let mut put = |s: &[u8]| {
            for &c in s {
                if n < b.len() {
                    b[n] = c;
                    n += 1;
                }
            }
        };
        let mut d = [0u8; 4];
        match self.page() {
            // R663: a line that only restates the page goes in the plain look.
            GAMES if kit::plain() => {}
            GAMES => put(b"Half-Life, in Game Mode"),
            APPLICATIONS => {
                put(num(PROGRAMS.len(), &mut d));
                put(b" programs");
            }
            MUSIC | VIDEOS | PICTURES => {
                let k = usize::from(self.page() - MUSIC);
                let f = &self.files[k];
                match f.got {
                    Got::Yes => {
                        put(num(usize::from(f.n), &mut d));
                        put(b" on the card");
                    }
                    Got::Failed => put(b"The card can't be read"),
                    _ => put(b"Reading the card"),
                }
            }
            AGENDA => {
                let dt = rp_pim::date::date_of(cx.now.day);
                put(WEEKDAYS[usize::from(rp_pim::date::weekday(cx.now.day))]);
                put(b", ");
                put(MONTHS[usize::from(dt.month.clamp(1, 12)) - 1]);
                put(b" ");
                put(num(usize::from(dt.day), &mut d));
            }
            _ if kit::plain() => {}
            _ => put(b"Status, and all of Settings"),
        }
        *out = Text::of(&b[..n]);
    }

    /// A section's name in content row `y` (on screen at `top + y`).
    fn section(f: &mut Frame, cx: &Ctx, top: i32, y: u16, s: &[u8]) {
        if let Ok(sy) = u16::try_from(top + i32::from(y)) {
            kit::section_on_wall(f, cx, sy, s, DIM);
        }
    }

    /// A panel at content rect `r`, cut at the screen's top.
    fn panel(&self, f: &mut Frame, cx: &Ctx, r: Rect) {
        if let Some(s) = self.screen(r) {
            kit::panel(f, cx, s);
        }
    }

    /// A key with a word at content rect `r`, its target `h`.
    fn word_key(&mut self, f: &mut Frame, cx: &Ctx, r: Rect, word: &[u8], h: Hit) {
        self.spot_at(r, h);
        if let Some(s) = self.screen(r) {
            kit::key(f, cx, s, self.state(h));
            if s.h == r.h {
                kit::centred(f, s, s.y + s.h / 2 + 6, cx.fonts.label, TEXT, word);
            }
        }
    }

    /// Text at content (x, y), if its line is on the screen.
    fn text(
        f: &mut Frame,
        top: i32,
        x: u16,
        y: u16,
        font: &'static rp_app::Font,
        c: Argb,
        s: &[u8],
    ) {
        if let Ok(sy) = u16::try_from(top + i32::from(y))
            && sy > 20
        {
            kit::text(f, x, sy, font, c, s);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fitted(
        f: &mut Frame,
        top: i32,
        x: u16,
        y: u16,
        font: &'static rp_app::Font,
        c: Argb,
        s: &[u8],
        max: u16,
    ) {
        if let Ok(sy) = u16::try_from(top + i32::from(y))
            && sy > 20
        {
            kit::fitted(f, x, sy, font, c, s, max);
        }
    }

    /// G: the game to continue, then every game.
    fn games(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        Self::section(f, cx, top, 0, b"CONTINUE");
        let card = Rect::new(MARGIN, 24, WIDE, 168);
        self.panel(f, cx, card);
        self.icon(f, cx, I_HALF_LIFE, b"Half-Life", card.x + 20, top + 24 + 28);
        Self::text(
            f,
            top,
            card.x + 88,
            24 + 44,
            cx.fonts.title,
            TEXT,
            b"Half-Life",
        );
        Self::text(
            f,
            top,
            card.x + 88,
            24 + 72,
            cx.fonts.ui,
            DIM,
            b"From Ports on the card, in Game Mode",
        );
        self.word_key(
            f,
            cx,
            Rect::new(card.x + 88, 24 + 100, 168, 48),
            b"Play",
            Hit::Play,
        );
        // READY TO PLAY (R682, the owner's "fuller" cards): what a game
        // will play with, read live from the radios: the controller, where
        // the sound goes, and Game Mode's memory. A row opens Bluetooth.
        Self::section(f, cx, top, 204, b"READY TO PLAY");
        let ready = Rect::new(MARGIN, 228, WIDE, 3 * kit::ROW + 8);
        self.panel(f, cx, ready);
        let air = self.air;
        let pad = air.connected(radio::Kind::Controller);
        let sound = air.connected(radio::Kind::Headset);
        let rows: [ReadyRow; 3] = [
            (
                b"Controller",
                pad.unwrap_or(b"None: the X51v's own keys and the screen"),
                if pad.is_some() { b"CONNECTED" } else { b"PAIR" },
                Some(Hit::Ready(0)),
            ),
            (
                b"Sound",
                sound.unwrap_or(b"The X51v's speaker"),
                if sound.is_some() {
                    b"HEADSET"
                } else {
                    b"SPEAKER"
                },
                Some(Hit::Ready(1)),
            ),
            (b"Memory", b"Game Mode: all 64 MB to the game", b"", None),
        ];
        for (k, (title, note, value, h)) in rows.into_iter().enumerate() {
            let r = Rect::new(MARGIN, ready.y + 4 + k as u16 * kit::ROW, WIDE, kit::ROW);
            if let Some(h) = h {
                self.spot_at(r, h);
            }
            if let Some(sr) = self.screen(r).filter(|sr| sr.h == r.h) {
                if h.is_some() && self.fsel == h {
                    kit::key(f, cx, sr, KeyState::On);
                }
                kit::row_words(f, cx, sr, 12, title, note, value, DIM);
            }
        }
        let gy = ready.bottom() + 12;
        Self::section(f, cx, top, gy, b"GAMES");
        let grid = Rect::new(MARGIN, gy + 24, WIDE, 184);
        self.panel(f, cx, grid);
        for (k, (name, h)) in [
            (&b"Half-Life"[..], Hit::Game(0)),
            (b"Add a game", Hit::AddGame),
        ]
        .into_iter()
        .enumerate()
        {
            let t = Rect::new(grid.x + 12 + k as u16 * 148, grid.y + 12, 136, 136);
            self.spot_at(t, h);
            if let Some(s) = self.screen(t) {
                kit::key(f, cx, s, self.state(h));
            }
            let i = if k == 0 { I_HALF_LIFE } else { I_FILES };
            self.icon(f, cx, i, name, t.x + 44, top + i32::from(t.y) + 24);
            Self::text(
                f,
                top,
                t.x + (t.w - cx.fonts.ui.width(name)) / 2,
                t.y + 110,
                cx.fonts.ui,
                TEXT,
                name,
            );
        }
        Self::text(
            f,
            top,
            grid.x + 16,
            grid.y + 174,
            cx.fonts.label,
            DIM,
            b"A GAME'S PORT ON THE CARD SHOWS UP HERE",
        );
        grid.bottom() + 8
    }

    /// A: the favourites, then every program, four across.
    fn applications(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let cw = WIDE / 4;
        let tile = |k: usize, y0: u16| {
            let (col, row) = ((k % 4) as u16, (k / 4) as u16);
            Rect::new(MARGIN + col * cw + 4, y0 + row * 100 + 8, cw - 8, 92)
        };
        let draw = |this: &mut Self, f: &mut Frame, k: usize, r: Rect| {
            let (icon, name, _) = PROGRAMS[k];
            let h = Hit::Program(k as u8);
            this.spot_at(r, h);
            if let Some(s) = this.screen(r)
                && (this.fsel == Some(h) || this.down == Some(h))
            {
                kit::key(f, cx, s, this.state(h));
            }
            this.icon(
                f,
                cx,
                icon,
                name,
                r.x + (r.w - ICON) / 2,
                top + i32::from(r.y) + 6,
            );
            let w = cx.fonts.label.width(name).min(r.w);
            Self::text(
                f,
                top,
                r.x + (r.w - w) / 2,
                r.y + 80,
                cx.fonts.label,
                TEXT,
                name,
            );
        };
        Self::section(f, cx, top, 0, b"FAVORITES");
        self.panel(f, cx, Rect::new(MARGIN, 24, WIDE, 108));
        for k in 0..FAVOURITES {
            draw(self, f, k, tile(k, 24));
        }
        Self::section(f, cx, top, 144, b"ALL PROGRAMS");
        let rest = PROGRAMS.len() - FAVOURITES;
        let rows = rest.div_ceil(4) as u16;
        self.panel(f, cx, Rect::new(MARGIN, 168, WIDE, rows * 100 + 16));
        for k in 0..rest {
            draw(self, f, FAVOURITES + k, tile(k, 168));
        }
        168 + rows * 100 + 24
    }

    /// M, V: the player (none yet, said so), then the card's files.
    /// The black-glass deck (R708, the owner's pick of 2026-12-12, A2 in
    /// black glass; xtask's `a2_stage` is the mock-up it matches): the
    /// song's sleeve with its cover, the record out of it and turning, the
    /// tonearm on it, the song's words and time, the orb keys on a bar of
    /// black glass.
    fn deck(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        top: i32,
        playing: Option<Playing>,
        said: Option<Song>,
    ) {
        let card = Rect::new(MARGIN, 0, WIDE, DECK);
        self.panel(f, cx, card);
        // the sleeve and the record open the full-screen app (R756), as
        // Today's card opens Weather
        if self.app().is_none() {
            let (size, disc) = (kit::MUSIC_SLEEVE, kit::MUSIC_DISC);
            self.spot_at(
                Rect::new(card.x + 24, card.y + 16, size + disc / 2 + 8, size),
                Hit::Full,
            );
        }
        let Some(pics) = cx.pics.filter(|_| self.deck_ready()) else {
            return;
        };
        let art = |k: usize| match self.art[k] {
            Thumb::Made(p) => Some((p, ART[k].3)),
            _ => None,
        };
        let sy = |y: u16| i16::try_from(top + i32::from(y)).ok();
        let layer = |f: &mut Frame, k: usize, x: u16, y: u16| {
            if let (Some((pic, color)), Some(y)) = (art(k), sy(y)) {
                f.push(Cmd::Cover { x, y, pic, color });
            }
        };
        let (size, disc) = (kit::MUSIC_SLEEVE, kit::MUSIC_DISC);
        let (x, y) = (card.x + 24, card.y + 16);
        // The record, then the sleeve over what of it is still inside.
        let inside = x + size - disc - 6;
        let shown = x + size - disc / 2 + 4;
        let rx = inside + (shown - inside) * u16::from(self.out) / 100;
        let ry = y + (size - disc) / 2;
        layer(f, 0, rx, ry);
        layer(f, 1, rx, ry);
        let cover = match self.cover {
            Thumb::Made(p) if said.is_some() && p.h == size => Some(p),
            _ => None,
        };
        // The label: the cover cut round and turned, else the made
        // sleeve's color.
        if let Some(turn) = playing.map(|p| self.turn_at(p, cx.ms)) {
            if self.label.is_none_or(|(_, t)| t != turn) {
                if let Some((old, _)) = self.label.take() {
                    pics.free(old);
                }
                let side = turn::SIDE as u16;
                self.label = pics.alloc_exact(side, side).map(|pic| {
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
                        Some(c) if pics.read(c, read).is_some() => {}
                        _ => {
                            pics.write(pic, |out| turn::label(turn, 1, |_, _| SLEEVE, out));
                        }
                    }
                    (pic, turn)
                });
            }
            if let (Some((pic, _)), Some(ly)) = (self.label, sy(ry + disc / 2 - side_half())) {
                f.push(Cmd::Pic {
                    x: rx + disc / 2 - side_half(),
                    y: ly,
                    pic,
                });
            }
        }
        match (cover, sy(y)) {
            (Some(pic), Some(cy)) => f.push(Cmd::Pic16 { x, y: cy, pic }),
            (None, _) => {
                if let Some(r) = self.screen(Rect::new(x, y, size, size)) {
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
            if self.mirror.is_none_or(|(_, from)| from != c) {
                if let Some((old, _)) = self.mirror.take() {
                    pics.free(old);
                }
                self.mirror = pics
                    .alloc_exact(size, kit::MUSIC_MIRROR)
                    .map(|pic| (Self::mirrored(pics, c, pic, size), c));
            }
            if let (Some((pic, _)), Some(my)) = (self.mirror, sy(foot)) {
                f.push(Cmd::Pic { x, y: my, pic });
            }
        }
        if playing.is_some() {
            // the needle lowering: lifted, the arm's shadow falls further
            // from it on the glass (6 px), and settles under it as it lands
            let ax = card.x + card.w - kit::MUSIC_ARM.0;
            let lift = u16::from(100 - self.land.min(100)) * 6 / 100;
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
        Self::fitted(
            f,
            top,
            card.x + 16,
            card.y + 266,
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
        if let Ok(ty) = u16::try_from(top + 262) {
            kit::right(f, card.right() - 16, ty, cx.fonts.label, DIM, route);
        }
        self.spot_at(
            Rect::new(card.right() - 128, card.y + 240, 128, 36),
            Hit::Ready(1),
        );
        let mut d = [0u8; 4];
        let mut of = [0u8; 16];
        if let (Some(p), Ok(ty)) = (playing, u16::try_from(top + 288)) {
            let mut e = [0u8; 4];
            // the song's place in the OS's queue (R756: the app's order,
            // shuffled or not), else in the card's list
            let (at, of_n) = if self.qlen > 0 {
                (usize::from(self.qat), usize::from(self.qlen))
            } else {
                (usize::from(p.n), usize::from(files_n))
            };
            let n = join(&mut of, &[num(at + 1, &mut d), b" OF ", num(of_n, &mut e)]);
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
        Self::fitted(
            f,
            top,
            card.x + 16,
            card.y + 288,
            cx.fonts.ui,
            DIM,
            &line[..n],
            wide - 72,
        );
        // The time: played, the groove with its glowing part, the bead.
        let seek = card.y + 298;
        if let Some(p) = playing {
            let mut t = [0u8; 12];
            // played, or what is left (the Music app's Settings, R763)
            let total = self
                .lib
                .songs
                .get(usize::from(p.n))
                .filter(|_| p.n < self.lib.n)
                .map_or(0, |s| u32::from(s.secs));
            let k = if self.time_left() && total > 0 {
                let mut left = [0u8; 12];
                let n = clock_of(total.saturating_sub(p.secs), &mut left).min(11);
                t[0] = b'-';
                t[1..=n].copy_from_slice(&left[..n]);
                n + 1
            } else {
                clock_of(p.secs, &mut t)
            };
            Self::text(f, top, card.x + 16, seek + 14, cx.fonts.label, DIM, &t[..k]);
            let groove = seek_groove();
            // a tap, a drag or the D-pad moves the needle (R756)
            self.spot_at(
                Rect::new(groove.x - 12, groove.y - 14, groove.w + 24, 32),
                Hit::Seek,
            );
            let lit = (u32::from(groove.w) * u32::from(p.part) / 1000) as u16;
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
                if let Some(r) = self.screen(r) {
                    f.push(Cmd::Tint { r, color });
                }
            }
        }
        // The bar of black glass and its orbs: Back, Play or Pause, Next.
        let bar = Rect::new(card.x + 56, card.y + 326, BAR_W, BAR_H);
        match (self.art[BAR], sy(bar.y)) {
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
                    if let Some(r) = self.screen(r) {
                        f.push(Cmd::Tint { r, color });
                    }
                }
            }
        }
        let mid = card.x + card.w / 2;
        let cy = bar.y + bar.h / 2;
        let go = if playing.is_some_and(|p| !p.held) {
            7
        } else {
            6
        };
        for (k, orb, side, ox) in [
            (0u8, 8usize, 40u16, mid - 31 - 18 - 40),
            (1, go, 64, mid - 32),
            (2, 9, 40, mid + 31 + 18),
        ] {
            let r = Rect::new(ox, cy - side / 2, side, side);
            let h = Hit::Player(k);
            self.spot_at(r, h);
            if self.state(h) != KeyState::Rest
                && let Some(s) = self.screen(Rect::new(r.x - 4, r.y - 4, r.w + 8, r.h + 8))
            {
                kit::key(f, cx, s, self.state(h));
            }
            if let (Thumb::Made(pic), Some(oy)) = (self.art[orb], sy(r.y)) {
                f.push(Cmd::Pic { x: r.x, y: oy, pic });
            }
        }
    }

    /// The tonearm follows the song's sixteenth (R708). Rule 0: a place's
    /// layers freed and then read leave the deck armless while the card
    /// answers (os-0030: the arm vanished at each step, the card busy with
    /// the song); a sixteen-place strip would hold 560 KB. Ours: the drawn
    /// pair stays, the next place is read ahead into a second pair (35 KB)
    /// and swapped in the frame the song reaches it; a seek reads its place
    /// first, the old arm drawn until it lands.
    fn follow_arm(&mut self, cx: &Ctx) {
        let place = self.playing.map_or(0, |p| {
            (u32::from(p.part) * ARM_PLACES.len() as u32 / 1001) as u8
        });
        let free = |t: &mut Thumb| {
            if let (Thumb::Made(old), Some(pics)) = (*t, cx.pics) {
                pics.free(old);
            }
            *t = Thumb::No;
        };
        if place != self.arm_at
            && self.arm_in_at == place
            && self.arm_in.iter().all(|t| matches!(t, Thumb::Made(_)))
        {
            for (i, k) in ARM.into_iter().enumerate() {
                free(&mut self.art[k]);
                self.art[k] = self.arm_in[i];
                self.arm_in[i] = Thumb::No;
            }
            (self.arm_at, self.arm_in_at) = (place, ARM_NONE);
        }
        // the place the song is at first (a seek), else the next ahead
        let want = if place != self.arm_at {
            place
        } else if usize::from(place) + 1 < ARM_PLACES.len() {
            place + 1
        } else {
            ARM_NONE
        };
        if want != self.arm_in_at {
            self.arm_in.iter_mut().for_each(free);
            self.arm_in_at = want;
        }
    }

    /// Whether the deck's fixed pieces are read (the tonearm's place may
    /// be on its way: the deck draws without it meanwhile).
    fn deck_ready(&self) -> bool {
        self.art
            .iter()
            .enumerate()
            .all(|(k, a)| ARM.contains(&k) || k == BAR || matches!(a, Thumb::Made(_)))
    }

    /// Whether a fixed piece of the deck can't be read (an old card): the
    /// plain card then, for good. While the pieces are on their way the
    /// deck's own glass shows empty, so the page never shows the plain card
    /// first and swaps (R755: "the old version of the music player just
    /// poped up for a second before switching back to the new one").
    fn deck_failed(&self) -> bool {
        self.art
            .iter()
            .enumerate()
            .any(|(k, a)| !ARM.contains(&k) && k != BAR && *a == Thumb::Failed)
    }

    /// Whether the deck has motion to make: drawn, and its record not
    /// where the song wants it, or turning.
    fn deck_wants(&self) -> bool {
        self.page() == MUSIC && self.deck_ready() && self.deck_unsettled()
    }

    /// Whether any of the deck's motion is still under way: the record not
    /// where the song wants it, the needle not, the record turning, or a
    /// meter or its cap still falling.
    fn deck_unsettled(&self) -> bool {
        let turning = self.playing.is_some_and(|p| !p.held);
        let out = if self.playing.is_some() { 100 } else { 0 };
        let land = if self.out == 100 && turning { 100 } else { 0 };
        self.out != out
            || self.land != land
            || turning
            || self.bars.iter().chain(&self.peaks).any(|&b| b > 0)
    }

    /// The deck's motion stepped (a tick's worth): the record eased out of
    /// its sleeve as a song plays and back in when none does; whether it
    /// still moves (sliding, or turning while a song plays).
    fn deck_moves(&mut self) -> bool {
        if !self.deck_wants() {
            return false;
        }
        let want = if self.playing.is_some() { 100 } else { 0 };
        // a sixth of the way left each step, at least two: eased in and out
        let ease = |at: &mut u8, want: u8| {
            let gap = i16::from(want) - i16::from(*at);
            if gap != 0 {
                let step = (gap / 6).abs().max(2).min(gap.abs());
                *at = (i16::from(*at) + step * gap.signum()) as u8;
            }
        };
        ease(&mut self.out, want);
        // the needle lowers once the record is out and turning, and lifts
        // when the song is held or ends
        let down = self.out == 100 && self.playing.is_some_and(|p| !p.held);
        ease(&mut self.land, if down { 100 } else { 0 });
        self.step_meters();
        self.deck_unsettled()
    }

    /// The sleeve's cover `c` (16 bits, `size` a side) flipped under its
    /// foot into `pic` (32 bits, [`kit::MUSIC_MIRROR`] tall), fading from
    /// 62% at the foot to nothing, as the mock-up's glass floor: made once
    /// a cover on the CPU, then one picture a frame.
    fn mirrored(pics: &rp_app::Pics<'static>, c: Pic, pic: Pic, size: u16) -> Pic {
        let (n, h) = (usize::from(size), usize::from(kit::MUSIC_MIRROR));
        let made = pics.read(c, |px: &[u32]| {
            pics.write(pic, |out| {
                for y in 0..h {
                    // 0.62 * (1 - y/h)^1.3, near enough as (1 - y/h)^1.25
                    // in integers: 158/255 at the foot
                    let t = (h - y) as u32;
                    let a = 158 * t * t / (h * h) as u32;
                    let a = (a + 158 * t / h as u32) / 2;
                    let row = n - 1 - y;
                    for x in 0..n {
                        let w = px[row * (n / 2) + x / 2];
                        let rgb = turn::rgb_of_565((w >> (16 * (x & 1))) as u16);
                        out[y * n + x] = a << 24 | (rgb & 0x00FF_FFFF);
                    }
                }
            });
        });
        if made.is_none() {
            pics.write(pic, |out| out.fill(0));
        }
        pic
    }

    /// The meters on the deck (R708): eight bars of lit glass at the card's
    /// right, under the tonearm's pivot, each deep blue at its foot to cyan
    /// at its head with the lamp's line down its left, a peak cap over it
    /// and its reflection in the glass under it. Four fills a bar.
    fn meters(&self, f: &mut Frame, card: Rect) {
        if self.playing.is_none() {
            return;
        }
        const PITCH: u16 = 14;
        const TALL: u16 = 90;
        let (mx, floor) = (card.right() - 16 - 112, card.y + 106 + TALL);
        for k in 0..8 {
            let (b, p) = (u32::from(self.bars[k]), u32::from(self.peaks[k]));
            let h = (b * u32::from(TALL) / 240).max(3) as u16;
            let x = mx + k as u16 * PITCH;
            // its color by its height: blue to cyan
            let t = u32::from(h) * 255 / u32::from(TALL);
            let color = 0xFF00_0000 | (13 + 140 * t / 255) << 16 | (60 + 160 * t / 255) << 8 | 0xF0;
            // opaque parts set, the lamp's line and the reflection laid
            // over the bar and the glass (a translucent fill would show the
            // wallpaper under it, `Cmd::Fill`)
            let at = |r: Rect, color: u32, f: &mut Frame| {
                if let Some(r) = self.screen(r) {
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
            if let Some(r) = self.screen(Rect::new(x, floor - cap.max(3) - 3, PITCH - 4, 2)) {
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

    /// The meters a tick on: a bar rises at once to the decoder's level
    /// and falls a step in three ticks (a VU meter's release); a peak cap
    /// rides the bar's top, holds, then falls slower. Sixteenths of a step.
    fn step_meters(&mut self) {
        let want = self
            .playing
            .filter(|p| !p.held)
            .map_or([0; 8], |p| p.meters.map(|m| m * 16));
        for k in 0..8 {
            let b = &mut self.bars[k];
            *b = if want[k] >= *b {
                want[k]
            } else {
                b.saturating_sub(6).max(want[k])
            };
            let p = &mut self.peaks[k];
            *p = if *b >= *p { *b } else { p.saturating_sub(3) };
        }
    }

    /// The record's turn now, in 256ths: 33 1/3 turns a minute (a turn in
    /// 1.8 s) while it plays, still while held.
    fn turn_at(&self, p: Playing, ms: u32) -> u8 {
        if p.held {
            return self.label.map_or(0, |(_, t)| t);
        }
        ((u64::from(ms) * 256 / 1800) & 255) as u8
    }

    /// The player's plain card (an old card without the black-glass deck's
    /// pieces, and Videos): the song's cover or icon, its words, Back, Play
    /// or Pause, Next. Its cover opens the full-screen Music app (R756).
    fn plain_card(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        top: i32,
        playing: Option<Playing>,
        said: Option<Song>,
        video: bool,
    ) {
        if !video && self.app().is_none() {
            self.spot_at(Rect::new(MARGIN + 16, 16, THUMB, THUMB), Hit::Full);
        }
        let card = Rect::new(MARGIN, 0, WIDE, 128);
        self.panel(f, cx, card);
        // The song the OS's player has (R708), or nothing; where it plays
        // is the PLAYS TO row under this card. Its cover (R749) when the
        // song or the card has one, else the page's own picture.
        match (said.map(|_| self.cover), i16::try_from(top + 16)) {
            (Some(Thumb::Made(pic)), Ok(y)) if pic.h == THUMB => f.push(Cmd::Pic16 {
                x: card.x + 16,
                y,
                pic,
            }),
            _ => self.icon(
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
        let name = match (playing, title.as_ref()) {
            (Some(_), Some(s)) => s.title.get(),
            (Some(p), None) => song.name(usize::from(p.n)),
            // the first song cued for Play (R755), Music only
            (None, _) if !video && song.n > 0 => song.name(0),
            (None, _) => b"Nothing playing",
        };
        Self::fitted(f, top, left, 40, cx.fonts.title, TEXT, name, wide);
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
            (true, _) => join(&mut line, &[b"The video player is coming"]),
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
            (_, None) if song.n > 0 => join(&mut line, &[b"Ready: tap Play"]),
            (_, None) => join(&mut line, &[b"No songs on the card"]),
        };
        Self::fitted(f, top, left, 66, cx.fonts.ui, DIM, &line[..n], wide);
        let kw = (wide - 16) / 3;
        let go = if playing.is_some_and(|p| !p.held) {
            &b"Pause"[..]
        } else {
            b"Play"
        };
        for (k, w) in [&b"Back"[..], go, b"Next"].into_iter().enumerate() {
            self.word_key(
                f,
                cx,
                Rect::new(left + k as u16 * (kw + 8), 78, kw, 40),
                w,
                Hit::Player(k as u8),
            );
        }
    }

    fn media(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let video = self.page() == VIDEOS;
        let playing = self.playing.filter(|_| !video);
        let said = playing.and_then(|p| Some(self.song).filter(|s| s.n == Some(p.n)));
        // The black-glass deck you picked (R708) once its baked pieces are
        // read; until then (or with an old card) the plain card.
        let glass = !video && !self.deck_failed();
        let shift = if glass {
            self.deck(f, cx, top, playing, said);
            DECK - 128
        } else {
            self.plain_card(f, cx, top, playing, said, video);
            0
        };
        // PLAYS TO (R682, the owner's "fuller" cards): where the sound
        // goes, read live from the radios (a connected headset, its name,
        // else the speaker); the row opens Bluetooth. On the deck it is the
        // deck's own corner (R755), so the row is the plain card's only.
        let mut below = if glass { DECK } else { 0 };
        if !glass {
            Self::section(f, cx, top, 140 + shift, b"PLAYS TO");
            let to = Rect::new(MARGIN, 164 + shift, WIDE, kit::ROW + 8);
            self.panel(f, cx, to);
            let air = self.air;
            let headset = air.connected(radio::Kind::Headset);
            let row = Rect::new(MARGIN, to.y + 4, WIDE, kit::ROW);
            let h = Hit::Ready(1);
            self.spot_at(row, h);
            if let Some(sr) = self.screen(row).filter(|sr| sr.h == row.h) {
                if self.fsel == Some(h) {
                    kit::key(f, cx, sr, KeyState::On);
                }
                kit::row_words(
                    f,
                    cx,
                    sr,
                    12,
                    b"Sound",
                    headset.unwrap_or(b"The X51v's speaker"),
                    if headset.is_some() {
                        b"HEADSET"
                    } else {
                        b"SPEAKER"
                    },
                    DIM,
                );
            }
            below = to.bottom();
        }
        // The album's cover, when the song and the card have none (R749):
        // found online on this row's key, and kept on the card.
        if let Some(s) = said.filter(|s| s.kind != b'J') {
            let g = Rect::new(MARGIN, below + 8, WIDE, kit::ROW + 8);
            self.panel(f, cx, g);
            let row = Rect::new(MARGIN, g.y + 4, WIDE, kit::ROW);
            let h = Hit::FindCover;
            let (why, key): (&[u8], &[u8]) = match self.find {
                _ if s.album.get().is_empty() => (b"The song names no album to look up", b""),
                Find::Idle if s.kind == b'P' => {
                    (b"The song's is a PNG: not shown yet", b"FIND ONLINE")
                }
                Find::Idle => (b"None in the song or on the card", b"FIND ONLINE"),
                Find::Asking => (b"Looking it up", b""),
                Find::Keeping => (b"Found: keeping it on the card", b""),
                Find::NotFound => (b"None found online for this album", b"TRY AGAIN"),
                Find::NoLink => (b"No connection: dock the X51v", b"TRY AGAIN"),
                Find::NotKept => (b"Found, but the card did not keep it", b"TRY AGAIN"),
            };
            if !key.is_empty() {
                self.spot_at(row, h);
            }
            if let Some(sr) = self.screen(row).filter(|sr| sr.h == row.h) {
                if self.fsel == Some(h) && !key.is_empty() {
                    kit::key(f, cx, sr, KeyState::On);
                }
                kit::row_words(f, cx, sr, 12, b"Album cover", why, key, DIM);
            }
            below = g.bottom();
        }
        let k = usize::from(self.page() - MUSIC);
        // Its count and state, not the list (R761: as `deck`'s).
        let (got, files_n) = (self.files[k].got, self.files[k].n);
        if k == 0 && got == Got::Yes && files_n > 0 {
            below = self.sweep_row(f, cx, below);
        }
        let mut d = [0u8; 4];
        let mut head = [0u8; 24];
        let n = join(
            &mut head,
            &[b"ON THE CARD  ", num(usize::from(files_n), &mut d)],
        );
        let hy = below + 12;
        Self::section(f, cx, top, hy, &head[..n]);
        let y0 = hy + 24;
        match got {
            Got::Yes if files_n > 0 => {
                let rows = u16::from(files_n);
                let g = Rect::new(MARGIN, y0, WIDE, rows * kit::ROW + 8);
                self.panel(f, cx, g);
                for i in 0..files_n {
                    let r = Rect::new(g.x, g.y + 4 + u16::from(i) * kit::ROW, g.w, kit::ROW);
                    let h = Hit::File(i);
                    self.spot_at(r, h);
                    if self.fsel == Some(h)
                        && let Some(s) = self.screen(r)
                    {
                        kit::key(f, cx, s, KeyState::On);
                    }
                    if i > 0
                        && let Some(s) = self.screen(Rect::new(g.x + 16, r.y, g.w - 32, 1))
                    {
                        f.push(Cmd::Tint {
                            r: s,
                            color: kit::alpha(TEXT, 0x28),
                        });
                    }
                    Self::fitted(
                        f,
                        top,
                        g.x + 16,
                        r.y + 33,
                        cx.fonts.ui,
                        TEXT,
                        self.files[k]
                            .names
                            .get(usize::from(i))
                            .copied()
                            .unwrap_or(FileName::EMPTY)
                            .get(),
                        g.w - 32,
                    );
                }
                g.bottom() + 8
            }
            got => {
                let r = Rect::new(MARGIN, y0, WIDE, 76);
                self.panel(f, cx, r);
                let (a, b): (&[u8], &[u8]) = match got {
                    Got::Yes if video => (
                        b"No videos on the card",
                        b"Put them in its root or RetroPane folder",
                    ),
                    Got::Yes => (
                        b"No music on the card",
                        b"Put songs in its root or RetroPane folder",
                    ),
                    Got::Failed => (b"The card can't be read", b"Is a card in?"),
                    _ => (b"Reading the card...", b""),
                };
                Self::text(f, top, r.x + 16, r.y + 32, cx.fonts.ui, TEXT, a);
                Self::text(f, top, r.x + 16, r.y + 58, cx.fonts.label, DIM, b);
                r.bottom() + 8
            }
        }
    }

    /// P: the card's pictures four across; one chosen becomes the
    /// wallpaper.
    fn pictures(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        // Its count and state, not the list (R761: as `deck`'s).
        let (got, files_n) = (self.files[2].got, self.files[2].n);
        let can = self.chosen.is_some();
        let key = Rect::new(MARGIN, 0, WIDE, 44);
        self.spot_at(key, Hit::MakeWallpaper);
        if let Some(s) = self.screen(key) {
            kit::key(
                f,
                cx,
                s,
                if can {
                    self.state(Hit::MakeWallpaper)
                } else {
                    KeyState::Rest
                },
            );
            if s.h == key.h {
                kit::centred(
                    f,
                    s,
                    s.y + 28,
                    cx.fonts.label,
                    if can { TEXT } else { DIM },
                    if can {
                        b"MAKE IT THE WALLPAPER"
                    } else {
                        b"CHOOSE A PICTURE FOR THE WALLPAPER"
                    },
                );
            }
        }
        let mut d = [0u8; 4];
        let mut head = [0u8; 24];
        let n = join(
            &mut head,
            &[b"ON THE CARD  ", num(usize::from(files_n), &mut d)],
        );
        // R749: with a song playing, the chosen picture can be its album's
        // cover (copied on the card, kept as an online find is)
        let mut y = 56;
        if can && let Some(p) = self.playing {
            let key = Rect::new(MARGIN, 52, WIDE, 44);
            let said: &[u8] = match self.picked {
                Some((_, n, Find::Asking)) if n == p.n => b"KEEPING IT AS THE COVER",
                Some((_, n, Find::Idle)) if n == p.n => b"KEPT AS THE ALBUM COVER",
                Some((_, n, Find::NotKept)) if n == p.n => b"THE CARD DID NOT KEEP IT",
                _ => b"MAKE IT THE SONG'S ALBUM COVER",
            };
            self.spot_at(key, Hit::MakeCover);
            if let Some(s) = self.screen(key) {
                kit::key(f, cx, s, self.state(Hit::MakeCover));
                if s.h == key.h {
                    kit::centred(f, s, s.y + 28, cx.fonts.label, TEXT, said);
                }
            }
            y = 108;
        }
        Self::section(f, cx, top, y, &head[..n]);
        let y0 = y + 24;
        if got != Got::Yes || files_n == 0 {
            let r = Rect::new(MARGIN, y0, WIDE, 76);
            self.panel(f, cx, r);
            let (a, b): (&[u8], &[u8]) = match got {
                Got::Yes => (
                    b"No pictures on the card",
                    b"JPEG files in its root or RetroPane folder",
                ),
                Got::Failed => (b"The card can't be read", b"Is a card in?"),
                _ => (b"Reading the card...", b""),
            };
            Self::text(f, top, r.x + 16, r.y + 32, cx.fonts.ui, TEXT, a);
            Self::text(f, top, r.x + 16, r.y + 58, cx.fonts.label, DIM, b);
            return r.bottom() + 8;
        }
        for i in 0..files_n {
            let (col, row) = (u16::from(i) % 4, u16::from(i) / 4);
            let r = Rect::new(MARGIN + col * (CELL + 8), y0 + row * (CELL + 8), CELL, CELL);
            let h = Hit::Picture(i);
            self.spot_at(r, h);
            let Some(s) = self.screen(r) else { continue };
            let st = if self.chosen == Some(i) || self.fsel == Some(h) {
                KeyState::On
            } else {
                self.state(h)
            };
            kit::key(f, cx, s, st);
            let (px, py) = (
                r.x + (CELL - THUMB) / 2,
                top + i32::from(r.y + (CELL - THUMB) / 2),
            );
            match self.thumbs.get(usize::from(i)) {
                Some(Thumb::Made(pic)) => {
                    if let Ok(py) = i16::try_from(py) {
                        f.push(Cmd::Pic16 {
                            x: px,
                            y: py,
                            pic: *pic,
                        });
                    }
                }
                _ => {
                    // Not cut yet (or past the first 16): its name.
                    Self::fitted(
                        f,
                        top,
                        r.x + 8,
                        r.y + CELL / 2 + 6,
                        cx.fonts.label,
                        DIM,
                        self.files[2]
                            .names
                            .get(usize::from(i))
                            .copied()
                            .unwrap_or(FileName::EMPTY)
                            .get(),
                        CELL - 16,
                    );
                }
            }
        }
        y0 + u16::from(files_n).div_ceil(4) * (CELL + 8) + 8
    }

    /// Y: the clock, today's events, the tasks due, from the one store.
    fn agenda(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        let clock_r = Rect::new(MARGIN, 0, WIDE, 104);
        self.spot_at(clock_r, Hit::Clock);
        // The clock's card is the page's glass, as the cards under it are
        // (R509): pressed glass under the pen, not a key's gloss.
        // Drawn cut where the page has scrolled it under the top (R540).
        let y = i32::from(VIEW.y) + i32::from(clock_r.y) - self.list.offset();
        let (x, w, h) = (clock_r.x, clock_r.w, clock_r.h);
        let _ = if self.state(Hit::Clock) == kit::KeyState::Rest {
            kit::panel_at(f, cx, x, y, w, h)
        } else {
            kit::pressed_at(f, cx, x, y, w, h)
        };
        let t = clock::time(cx.now.minute, cx.clock12);
        let (digits, ampm) = split_time(t.get());
        let (x0, base) = (clock_r.x + 20, 62u16);
        let mut x = x0;
        for part in digits.split(|&c| c == b':') {
            if x > x0 {
                // The number font has digits only: the colon two dots.
                for dy in [26u16, 10] {
                    if let Some(s) = self.screen(Rect::new(x + 2, base - dy, 5, 5)) {
                        f.push(Cmd::Tint { r: s, color: TEXT });
                    }
                }
                x += 12;
            }
            Self::text(f, top, x, base, cx.fonts.num, TEXT, part);
            x += cx.fonts.num.width(part) + 2;
        }
        Self::text(f, top, x + 8, base, cx.fonts.title, TEXT, ampm);
        // Today's occurrences and the tasks due, sorted by time.
        let mut ev: [(u16, Text<40>); 8] = [(0, Text::EMPTY); 8];
        let mut tasks: [(bool, Text<40>); 6] = [(false, Text::EMPTY); 6];
        let (mut ne, mut nt, mut more_e, mut more_t) = (0usize, 0usize, 0usize, 0usize);
        let ready = cx.pim.and_then(|c| c.try_borrow().ok()).is_some_and(|g| {
            let Some(s) = g.as_ref().filter(|s| s.loaded()) else {
                return false;
            };
            rp_pim::agenda::each(s, cx.now.day, cx.now.minute, cx.utc_offset, |o| {
                if o.off != 0 {
                    return;
                }
                let key = o.at.map_or(0, |a| a + 1);
                if ne < ev.len() {
                    ev[ne] = (key, Text::of(o.title));
                    ne += 1;
                } else {
                    more_e += 1;
                }
            });
            rp_pim::agenda::due(s, cx.now.day, |_, title, late| {
                if nt < tasks.len() {
                    tasks[nt] = (late, Text::of(title));
                    nt += 1;
                } else {
                    more_t += 1;
                }
            });
            true
        });
        ev[..ne].sort_unstable_by_key(|e| e.0);
        // The next one still to come, under the clock.
        let next = ev[..ne].iter().find(|e| e.0 > cx.now.minute).copied();
        let mut line = [0u8; 64];
        let n = match (ready, next) {
            (false, _) => join(&mut line, &[b"Calendar loading"]),
            (true, Some(e)) => {
                let at = clock::time(e.0.saturating_sub(1), cx.clock12);
                join(&mut line, &[b"Next: ", e.1.get(), b" at ", at.get()])
            }
            (true, None) => join(&mut line, &[b"Nothing more today"]),
        };
        Self::fitted(
            f,
            top,
            clock_r.x + 20,
            90,
            cx.fonts.ui,
            DIM,
            &line[..n],
            WIDE - 40,
        );
        let mut d = [0u8; 4];
        let mut head = [0u8; 24];
        let k = join(&mut head, &[b"TODAY  ", num(ne + more_e, &mut d)]);
        Self::section(f, cx, top, 116, &head[..k]);
        let mut y = 140u16;
        y = self.rows(f, cx, top, y, ne, b"Nothing on today", |i| {
            let (key, title) = ev[i];
            let when = if key == 0 {
                Text::of(b"All day")
            } else {
                let t = clock::time(key - 1, cx.clock12);
                Text::<40>::of(t.get())
            };
            (Hit::Event(i as u8), when, title, false)
        });
        let k = join(&mut head, &[b"TASKS DUE  ", num(nt + more_t, &mut d)]);
        Self::section(f, cx, top, y + 4, &head[..k]);
        y += 28;
        self.rows(f, cx, top, y, nt, b"Nothing due", |i| {
            let (late, title) = tasks[i];
            (
                Hit::Task(i as u8),
                Text::of(if late { b"Late" } else { b"Today" }),
                title,
                late,
            )
        })
    }

    /// A grouped card of `n` rows from content row `y` (or one row saying
    /// `none`): each row's target, its lead word, its title, whether it is
    /// late. Returns the row under it.
    #[allow(clippy::too_many_arguments)]
    fn rows(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        top: i32,
        y: u16,
        n: usize,
        none: &[u8],
        row: impl Fn(usize) -> (Hit, Text<40>, Text<40>, bool),
    ) -> u16 {
        let shown = n.max(1) as u16;
        let g = Rect::new(MARGIN, y, WIDE, shown * kit::ROW + 8);
        self.panel(f, cx, g);
        if n == 0 {
            Self::text(f, top, g.x + 16, g.y + 34, cx.fonts.ui, DIM, none);
            return g.bottom() + 8;
        }
        for i in 0..n {
            let (h, lead, title, late) = row(i);
            let r = Rect::new(g.x, g.y + 4 + i as u16 * kit::ROW, g.w, kit::ROW);
            self.spot_at(r, h);
            // The row's highlight inset in its card, its corners clear of
            // the card's (R705; on the glass, so a press or the D-pad on
            // the first or last row keeps the 3D scroll, R702).
            if let Some(s) = self.screen(Rect::new(r.x + 6, r.y + 2, r.w - 12, r.h - 4))
                && (self.fsel == Some(h) || self.down == Some(h))
            {
                kit::key(f, cx, s, self.state(h));
            }
            if let Some(s) = self.screen(Rect::new(g.x + 10, r.y + 12, 4, kit::ROW - 24)) {
                kit::colour_bar(
                    f,
                    s,
                    if late {
                        kit::LATE
                    } else {
                        TINTS[usize::from(AGENDA)]
                    },
                );
            }
            Self::text(
                f,
                top,
                g.x + 24,
                r.y + 33,
                cx.fonts.ui,
                if late { kit::LATE } else { DIM },
                lead.get(),
            );
            Self::fitted(
                f,
                top,
                g.x + 120,
                r.y + 33,
                cx.fonts.ui,
                TEXT,
                title.get(),
                g.w - 136,
            );
        }
        g.bottom() + 8
    }

    /// S: the status keys and the key into Settings (One Settings, R586).
    fn system_page(&mut self, f: &mut Frame, cx: &Ctx, top: i32) -> u16 {
        Self::section(f, cx, top, 0, b"STATUS");
        let w = (WIDE - 3 * 8) / 4;
        let mut b = [0u8; 16];
        let air = self.air;
        for (k, (name, state)) in STATUS.iter().enumerate() {
            // Wi-Fi and Bluetooth as they are now (R682); the others say
            // plainly they have no driver yet.
            let state: &[u8] = match k {
                1 if !air.wifi => b"OFF",
                1 => match &air.net {
                    Some((n, l)) => &n[..usize::from(*l)],
                    None => b"ON",
                },
                // the music's volume (R764), its slider below
                3 => match self.volume {
                    Some(0) => b"MUTED",
                    Some(v) => {
                        let mut d = [0u8; 4];
                        let k = join(&mut b, &[num(usize::from(v), &mut d), b"%"]);
                        &b[..k]
                    }
                    None => b"...",
                },
                2 if !air.bt => b"OFF",
                2 => match air.count() {
                    0 => b"ON",
                    1 => b"1 DEVICE",
                    c => {
                        b[0] = b'0' + c.min(9);
                        b[1..9].copy_from_slice(b" DEVICES");
                        &b[..9]
                    }
                },
                _ => state,
            };
            let r = Rect::new(MARGIN + k as u16 * (w + 8), 24, w, 88);
            let h = Hit::Status(k as u8);
            self.spot_at(r, h);
            if let Some(s) = self.screen(r) {
                kit::key(f, cx, s, self.state(h));
            }
            let nw = cx.fonts.ui.width(name).min(w);
            Self::text(
                f,
                top,
                r.x + (w - nw) / 2,
                r.y + 38,
                cx.fonts.ui,
                TEXT,
                name,
            );
            let dw = cx.fonts.label.width(state).min(w - 8);
            Self::fitted(
                f,
                top,
                r.x + (w - dw) / 2,
                r.y + 66,
                cx.fonts.label,
                if matches!(state, b"OFF" | b"NOT YET" | b"MUTED" | b"...") {
                    DIM
                } else {
                    kit::painted(cx, FOCUS)
                },
                state,
                w - 8,
            );
        }
        // SCREEN: the picture as it is now, read out (the owner's "fuller"
        // cards, 2026-12-08); a row opens Settings, where it changes (One
        // Settings, the owner's pick A for R586: nothing is set here).
        // SOUND (R764: "there is no volume slider for bt sound or sound at
        // all"): the one volume, the speaker's and a headset's, set here as
        // on Now Playing; the system's place for it, as Windows Mobile's
        // title-bar speaker was (one drag here, not a tap and a popup).
        let mut y = 24 + 88 + 16;
        Self::section(f, cx, top, y, b"SOUND");
        y = self.volume_row(f, cx, top, y + 16);
        Self::section(f, cx, top, y, b"SCREEN");
        y += 24;
        let mut level = [0u8; 4];
        let lv = self.sys.light_level.min(100);
        let n = if lv == 100 {
            level[..3].copy_from_slice(b"100");
            3
        } else if lv >= 10 {
            level[0] = b'0' + lv / 10;
            level[1] = b'0' + lv % 10;
            2
        } else {
            level[0] = b'0' + lv;
            1
        };
        level[n] = b'%';
        let mut contrast = *b"1.75";
        let st = 100 + 25 * u16::from(self.sys.contrast.min(rp_app::system::CONTRAST_MAX));
        contrast[0] = b'0' + (st / 100) as u8;
        contrast[2] = b'0' + (st / 10 % 10) as u8;
        contrast[3] = b'0' + (st % 10) as u8;
        let look: &[u8] = match self.sys.light {
            rp_app::system::Light::Auto => b"Auto",
            rp_app::system::Light::Light => b"Light",
            rp_app::system::Light::Dark => b"Dark",
        };
        let cv: &[u8] = if self.sys.original {
            b"Original"
        } else {
            &contrast
        };
        let rows: [(&[u8], &[u8]); 3] = [
            (b"Brightness", &level[..=n]),
            (b"Contrast", cv),
            (b"Look", look),
        ];
        let card = Rect::new(MARGIN, y, WIDE, 3 * kit::ROW + 8);
        self.panel(f, cx, card);
        for (k, (title, value)) in rows.iter().enumerate() {
            let r = Rect::new(MARGIN, y + 4 + k as u16 * kit::ROW, WIDE, kit::ROW);
            let h = Hit::Screen(k as u8);
            self.spot_at(r, h);
            if let Some(sr) = self.screen(r).filter(|sr| sr.h == r.h) {
                if self.fsel == Some(h) {
                    kit::key(f, cx, sr, KeyState::On);
                }
                kit::row_words(f, cx, sr, 12, title, b"", value, DIM);
            }
        }
        y += card.h + 16;
        // DEVICE: what this is, plainly (facts, no targets).
        Self::section(f, cx, top, y, b"DEVICE");
        y += 24;
        let card = Rect::new(MARGIN, y, WIDE, 3 * kit::ROW + 8);
        self.panel(f, cx, card);
        for (k, (title, value)) in DEVICE.iter().enumerate() {
            let r = Rect::new(MARGIN, y + 4 + k as u16 * kit::ROW, WIDE, kit::ROW);
            if let Some(sr) = self.screen(r).filter(|sr| sr.h == r.h) {
                kit::row_words(f, cx, sr, 12, title, b"", value, DIM);
            }
        }
        y += card.h + 16;
        Self::section(f, cx, top, y, b"SETTINGS");
        self.word_key(
            f,
            cx,
            Rect::new(MARGIN, y + 24, WIDE, 48),
            b"All settings",
            Hit::Settings,
        );
        y + 24 + 56
    }

    /// The page dots: Today first, this page lit.
    fn draw_dots(&mut self, f: &mut Frame, cx: &Ctx) {
        self.dots.clear();
        let n = PAGES.len() as u16 + 1;
        let each = 40;
        let x0 = (W - n * each) / 2;
        for k in 0..n {
            let r = Rect::new(x0 + k * each, DOTS.y, each, DOTS.h);
            self.dots.add(r, Hit::Dot(k as u8));
            let on = k == u16::from(self.page()) + 1;
            let side = if on { 12 } else { 8 };
            let d = Rect::new(r.x + (each - side) / 2, r.y + (r.h - side) / 2, side, side);
            f.push(Cmd::Tint {
                r: d,
                color: if on {
                    TINTS[usize::from(self.page())]
                } else {
                    kit::alpha(TEXT, if cx.look.light { 0x90 } else { 0x60 })
                },
            });
        }
    }

    // ---- the card ----

    fn next_ask(&self) -> Option<Ask> {
        // a word for the player first: a key pressed is answered at once
        if let Some(w) = self.want {
            return Some(Ask::Player(w));
        }
        if self.icons_got == Got::No {
            return Some(Ask::Icons);
        }
        if (MUSIC..=PICTURES).contains(&self.page()) {
            let k = self.page() - MUSIC;
            if self.files[usize::from(k)].got == Got::No {
                return Some(Ask::List(k));
            }
        }
        // the player's state first only while nothing is known of it; once
        // a song is known its refresh waits behind the song's own asks
        // below (R767: every tick asks the state again, and on a busy
        // screen the ticks came faster than the answers, so the song's
        // words and cover waited 13 refreshes, until a view changed)
        if self.page() == MUSIC && !self.asked_player && self.playing.is_none() {
            return Some(Ask::Player(Want::State));
        }
        // System's Sound row (R764): the volume as the player keeps it
        if self.page() == SYSTEM && !self.asked_player && self.volume.is_none() {
            return Some(Ask::Player(Want::State));
        }
        // a word that follows a queue sent (shuffle as Play or Shuffle chose)
        if let (Some(w), None) = (self.after_queue, self.want) {
            return Some(Ask::Player(w));
        }
        // the Music deck's baked art read ahead on any page (R755), so the
        // deck is whole the first time Music shows; on Music itself after
        // the song's own asks below
        if self.page() != MUSIC
            && let Some(k) = self.art.iter().position(|a| *a == Thumb::No)
        {
            return Some(Ask::Art(k as u8));
        }
        if let (MUSIC, Some(p)) = (self.page(), self.playing) {
            // the song's own words, a found cover to the card, its cover
            if self.song.n != Some(p.n) {
                return Some(Ask::Song(p.n));
            }
            if self.find == Find::Keeping && self.fetched.is_some() {
                return Some(Ask::Keep(p.n));
            }
            if self.song.kind == b'J' && self.cover == Thumb::No {
                return Some(Ask::Cover(p.n));
            }
        }
        if self.page() == MUSIC && !self.asked_player {
            return Some(Ask::Player(Want::State));
        }
        // the page's own baked art, once: after the player's and the song's
        // asks, so a key pressed is answered first
        if self.page() == MUSIC
            && let Some(k) = self.art.iter().position(|a| *a == Thumb::No)
        {
            return Some(Ask::Art(k as u8));
        }
        // the tonearm's next place, read ahead of the arm drawn (once one
        // is: nothing to keep on the deck before, and an old card has none)
        if self.page() == MUSIC
            && self.arm_in_at != ARM_NONE
            && ARM.iter().all(|&k| matches!(self.art[k], Thumb::Made(_)))
            && let Some(k) = self.arm_in.iter().position(|a| *a == Thumb::No)
        {
            return Some(Ask::ArmIn(k as u8, self.arm_in_at));
        }
        // the Music app's library, a page at a time, while Music is up
        // (so the app opens on it whole); after the song's own asks and the deck's art
        if self.page() == MUSIC && self.files[0].got == Got::Yes {
            match self.lib.got {
                Got::No => return Some(Ask::Lib(0)),
                Got::Yes if self.lib.next > 0 => return Some(Ask::Lib(self.lib.next)),
                _ => {}
            }
        }
        // R763's playlists: a save or a delete first, then the card's
        // list (once the library is whole), then the one opened
        if self.page() == MUSIC && self.app().is_some() {
            if let Some(s) = self.deleting {
                return Some(Ask::Del(s));
            }
            if self.pls_save {
                return Some(Ask::PlsSave);
            }
            if self.radio_go {
                return Some(Ask::Radio);
            }
            if let Some(k) = self.pls_drop {
                return Some(Ask::PlsDrop(k));
            }
            if self.lib.got == Got::Yes && self.lib.next == 0 && self.pls_got == Got::No {
                return Some(Ask::Pls);
            }
            if let (Some(k), Got::No) = (self.pls_for, self.pls_read) {
                return Some(Ask::PlsOpen(k));
            }
        }
        // the Music app's album covers, the ones on the screen
        if self.page() == MUSIC
            && self.app().is_some()
            && let Some(a) = self.sleeve_ask()
        {
            return Some(a);
        }
        // "Find all missing covers": after the playing song's own asks
        if self.page() == MUSIC
            && let Some(s) = self.sweep
            && s.at < s.of
        {
            if s.find == Find::Keeping && self.fetched.is_some() {
                return Some(Ask::KeepAll(s.at));
            }
            if s.find == Find::Idle {
                return Some(Ask::SweepSong(s.at));
            }
        }
        if let Some((pic, n, Find::Asking)) = self.picked {
            return Some(Ask::Pick(pic, n));
        }
        if self.page() == PICTURES && self.files[2].got == Got::Yes {
            let n = usize::from(self.files[2].n).min(THUMBS);
            if let Some(k) = self.thumbs[..n].iter().position(|t| *t == Thumb::No) {
                return Some(Ask::Thumb(k as u8));
            }
        }
        None
    }

    fn thumb_piece(&mut self, n: u8, ok: bool, body: &[u8], cx: &Ctx) {
        let Some(pics) = cx.pics else {
            *self.slot(n) = Thumb::Failed;
            return;
        };
        let fail = |this: &mut Self| {
            if let Some(a) = this.acc.take() {
                pics.free(a);
            }
            *this.slot(n) = Thumb::Failed;
            this.reading = 0;
            this.started = false;
        };
        let (true, Some(size)) = (ok, body.get(..4)) else {
            return fail(self);
        };
        if !self.started {
            self.started = true;
            // A new picture: the reader's sums in a slot of their own.
            // The playing song's cover at the sleeve's size (R708), a
            // picture at the Pictures page's.
            let side = match n {
                COVER => kit::MUSIC_SLEEVE,
                music_app::SLEEVE0.. => kit::MUSIC_ALBUM,
                _ => THUMB,
            };
            self.dec = rp_pim::jpeg::Decoder::sized(side, side);
            if let Some(a) = self.acc.filter(|a| a.w != side) {
                pics.free(a);
                self.acc = None;
            }
            if self.acc.is_none() {
                self.acc = pics.alloc(side, side);
            }
            let Some(a) = self.acc else { return fail(self) };
            pics.write(a, |px| px.fill(0));
        }
        let Some(acc) = self.acc else {
            return fail(self);
        };
        let size = u64::from(u32::from_le_bytes([size[0], size[1], size[2], size[3]]));
        let data = &body[4..];
        let last = self.reading + data.len() as u64 >= size;
        let mut got = Ok(rp_pim::jpeg::Progress::Done);
        let dec = &mut self.dec;
        pics.write(acc, |px| got = dec.feed(data, last, px));
        match got {
            Ok(rp_pim::jpeg::Progress::More(k)) if k > 0 || !data.is_empty() => {
                self.reading += k as u64;
            }
            Ok(rp_pim::jpeg::Progress::Done) => {
                self.reading = 0;
                self.started = false;
                // Kept at 16 bits, two pixels a word (`Cmd::Pic16`), the
                // 2 x 2 ordered dither hiding the steps.
                let Some(out) = pics.alloc_exact(acc.w / 2, acc.w) else {
                    return fail(self);
                };
                let dec = &self.dec;
                pics.write(acc, |sums| {
                    pics.write(out, |words| {
                        let side = usize::from(acc.w);
                        for (i, w) in words.iter_mut().enumerate().take(side * side / 2) {
                            let (x, y) = (i * 2 % side, i * 2 / side);
                            let px = |x: usize| {
                                let (r, g, b) = dec.rgb(sums, x, y);
                                u32::from(to565(r, g, b, x, y))
                            };
                            *w = px(x) | px(x + 1) << 16;
                        }
                    });
                });
                *self.slot(n) = Thumb::Made(out);
            }
            _ => fail(self),
        }
    }
}

/// A pixel at 16 bits, the 2 x 2 ordered dither at (x, y) (Contacts'
/// chooser's).
fn to565(r: u8, g: u8, b: u8, x: usize, y: usize) -> u16 {
    let d = [[0u16, 2], [3, 1]][y & 1][x & 1];
    let c5 = |v: u8| ((u16::from(v) + d * 2).min(255) >> 3) & 31;
    let c6 = |v: u8| ((u16::from(v) + d).min(255) >> 2) & 63;
    c5(r) << 11 | c6(g) << 5 | c5(b)
}

/// Whether icon `i` is drawn by any page (only those are cut).
fn wanted(i: u8) -> bool {
    PROGRAMS.iter().any(|p| p.0 == i)
        || i == I_GAMES
        || i == I_HALF_LIFE
        || i == I_FILES
        || i == I_MEDIA
}

const WEEKDAYS: [&[u8]; 7] = [
    b"Monday",
    b"Tuesday",
    b"Wednesday",
    b"Thursday",
    b"Friday",
    b"Saturday",
    b"Sunday",
];
const MONTHS: [&[u8]; 12] = [
    b"January",
    b"February",
    b"March",
    b"April",
    b"May",
    b"June",
    b"July",
    b"August",
    b"September",
    b"October",
    b"November",
    b"December",
];

/// `n` in decimal, in `out`.
fn num(n: usize, out: &mut [u8; 4]) -> &[u8] {
    let n = n.min(9999);
    let mut k = 4;
    let mut v = n;
    loop {
        k -= 1;
        out[k] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 || k == 0 {
            break;
        }
    }
    &out[k..]
}

/// `parts` one after another in `out`: the bytes written.
fn join(out: &mut [u8], parts: &[&[u8]]) -> usize {
    let mut n = 0;
    for p in parts {
        for &c in *p {
            if n < out.len() {
                out[n] = c;
                n += 1;
            }
        }
    }
    n
}

/// "9:41 AM" as its digits and its "AM" ("15:05": all digits).
fn split_time(t: &[u8]) -> (&[u8], &[u8]) {
    match t.iter().position(|&c| c == b' ') {
        Some(k) => (&t[..k], &t[k + 1..]),
        None => (t, &[]),
    }
}

impl Program for Pages {
    fn title(&self) -> &'static str {
        if self.alone() {
            return "Music";
        }
        PAGES[usize::from(self.page())]
    }

    fn keyboard(&self) -> Option<rp_app::Field> {
        if self.naming {
            return Some(rp_app::Field::Name);
        }
        if self.typing_url {
            return Some(rp_app::Field::Line);
        }
        (self.searching && self.app() == Some(music_app::Tab::Songs) && self.detail.is_none())
            .then_some(rp_app::Field::Line)
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        if self.naming || self.typing_url {
            return ("Cancel", "");
        }
        if self.confirm_del.is_some() {
            return ("Cancel", "Delete");
        }
        if self.alone() && self.mpage.is_some() {
            return ("Back", "");
        }
        if self.app().is_some() {
            return self.app_softkeys();
        }
        let p = usize::from(self.page());
        (
            if p == 0 { "Today" } else { PAGES[p - 1] },
            PAGES.get(p + 1).copied().unwrap_or("Today"),
        )
    }

    fn accent(&self) -> Option<Argb> {
        Some(TINTS[usize::from(self.page())])
    }

    /// The ring's pages are the home's cards, not full-screen apps: the
    /// wallpaper behind their glass, as Today's (the owner, 2026-12-08:
    /// "the different category cards in the modern theme ... should show
    /// the wallpaper right, not the different full screen app
    /// background"; spb-pages.md R2/R3 drew them over the wallpaper).
    ///
    /// The Music app as its own program is a full-screen app: the opaque
    /// calm gradient, never the wallpaper (R763, ADR-0023 R201).
    fn over_wallpaper(&self) -> bool {
        !self.alone()
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.ms = cx.ms;
        self.keep_volume(cx);
        self.keep_resume(cx);
        if self.alone() && self.music_alone_draw(f, cx) {
            return;
        }
        let part = self.opened_part(cx.ms);
        match (self.app(), part) {
            // The full-screen Music app (R756), whole once it has opened.
            (Some(_), None) => {
                self.tall = self.app_draw(f, cx);
                self.list.fit(self.tall, VIEW.h);
                self.focus_ring(f);
            }
            // Opening or closing: the app through a window growing from
            // the deck to the screen (Weather's Reveal), each part drawn
            // once over the wallpaper: the page below the window, the app
            // inside it, the app's band above it.
            (Some(_), Some(p)) => {
                let whole = f.clip_now();
                let win = self.reveal_window(p);
                let foot = win.bottom();
                f.push(Cmd::Clip {
                    r: Rect::new(0, foot, W, 640u16.saturating_sub(foot)).intersect(&whole),
                });
                self.ring_page(f, cx, false);
                f.push(Cmd::Clip {
                    r: win.intersect(&whole),
                });
                let _ = self.app_draw(f, cx);
                f.push(Cmd::Clip {
                    r: Rect::new(0, kit::BAND_TOP, W, win.y.saturating_sub(kit::BAND_TOP))
                        .intersect(&whole),
                });
                self.app_band(f, cx);
                f.push(Cmd::Clip { r: whole });
            }
            (None, _) => self.ring_page(f, cx, true),
        }
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        self.keep_stations(cx);
        self.ms = cx.ms;
        // a delete being confirmed (R763): Delete or Cancel, by softkey or
        // by its key; nothing else while it is up
        if let Some(s) = self.confirm_del {
            let yes = match e {
                Event::Key(Key::SoftRight) => Some(true),
                Event::Key(Key::SoftLeft | Key::App) => Some(false),
                Event::PenUp { x, y } => [true, false]
                    .into_iter()
                    .find(|&y2| music_app::confirm_key(y2).contains_point(x, y)),
                _ => None,
            };
            return match yes {
                Some(y) => {
                    self.confirm_del = None;
                    if y {
                        self.deleting = Some(s);
                    }
                    Reply::Redraw
                }
                None => Reply::Nothing,
            };
        }
        // a station's address being typed (R763's Open URL)
        if self.typing_url {
            match e {
                Event::Char(c) if c.is_ascii_graphic() => {
                    let mut t = [0u8; 200];
                    let n = self.url.get().len();
                    if n < t.len() {
                        t[..n].copy_from_slice(self.url.get());
                        t[n] = c;
                        self.url = Text::of(&t[..=n]);
                    }
                    return Reply::Redraw;
                }
                Event::Delete => {
                    let n = self.url.get().len().saturating_sub(1);
                    let mut t = [0u8; 200];
                    t[..n].copy_from_slice(&self.url.get()[..n]);
                    self.url = Text::of(&t[..n]);
                    return Reply::Redraw;
                }
                Event::Done => {
                    self.typing_url = false;
                    self.play_url();
                    return Reply::Redraw;
                }
                Event::Key(Key::SoftLeft) => {
                    self.typing_url = false;
                    return Reply::Redraw;
                }
                _ => return Reply::Nothing,
            }
        }
        // a playlist's name being typed (R763)
        if self.naming {
            match e {
                Event::Char(c) if self.pl_name_n < self.pl_name.len() => {
                    // only what a card's name may hold
                    if c.is_ascii_alphanumeric() || matches!(c, b' ' | b'-' | b'_') {
                        self.pl_name[self.pl_name_n] = c;
                        self.pl_name_n += 1;
                    }
                    return Reply::Redraw;
                }
                Event::Delete => {
                    self.pl_name_n = self.pl_name_n.saturating_sub(1);
                    return Reply::Redraw;
                }
                Event::Done => {
                    self.naming = false;
                    if self.pl_name_n > 0 && self.qlen > 0 {
                        self.pls_save = true;
                    }
                    return Reply::Redraw;
                }
                Event::Key(Key::SoftLeft) => {
                    self.naming = false;
                    return Reply::Redraw;
                }
                _ => return Reply::Nothing,
            }
        }
        if self.alone()
            && let Some(r) = self.music_alone_event(e, cx)
        {
            return r;
        }
        // the search being typed (R763)
        if self.searching {
            match e {
                Event::Char(c) if self.query_n < self.query.len() => {
                    self.query[self.query_n] = c;
                    self.query_n += 1;
                    self.list.top();
                    return Reply::Redraw;
                }
                Event::Delete => {
                    self.query_n = self.query_n.saturating_sub(1);
                    self.list.top();
                    return Reply::Redraw;
                }
                Event::Done => {
                    self.searching = false;
                    return Reply::Redraw;
                }
                _ => {}
            }
        }
        if self.opening.is_some() && self.settle_opening(cx.ms) {
            // the app opening or closing: every frame until it has, and on
            // past its end while the deck moves (R767: a playing record sat
            // still until the next touch, the opening's last reply a single
            // redraw)
            return if self.opening.is_some() || self.deck_moves() {
                Reply::Animate
            } else {
                Reply::Redraw
            };
        }
        match e {
            Event::Key(k) if self.app().is_some() => self.app_key(k),
            Event::Key(k) => self.key(k),
            Event::PenDown { .. } | Event::PenMove { .. } | Event::PenUp { .. } | Event::Tick => {
                if matches!(e, Event::Tick) && self.playing.is_some() {
                    // a song may have ended since: asked again
                    self.asked_player = false;
                }
                let r = self.pen(e, cx);
                match (e, self.deck_moves()) {
                    (Event::Tick, true) => Reply::Animate,
                    (_, true) if matches!(r, Reply::Redraw | Reply::Nothing) => Reply::Animate,
                    _ => r,
                }
            }
            _ => Reply::Nothing,
        }
    }

    fn change(&mut self) -> Option<Change> {
        self.change.take()
    }

    fn log(&mut self, out: &mut [u8]) -> usize {
        // A page turned since the last event: which (the happy path and
        // the kit read it).
        let page = self.page();
        if core::mem::replace(&mut self.said, page) == page {
            return 0;
        }
        join(out, &[b"on ", PAGES[usize::from(self.page())].as_bytes()])
    }

    fn radio(&mut self, n: radio::Note, _cx: &Ctx) -> Reply {
        if self.air.note(n) && matches!(self.page(), GAMES | SYSTEM) {
            Reply::Redraw
        } else {
            Reply::Nothing
        }
    }

    fn system(&mut self, s: &System) -> Reply {
        self.sys = *s;
        Reply::Redraw
    }

    fn card_ask(&mut self) -> Option<NetAsk> {
        if self.asking.is_some() {
            return None;
        }
        let a = self.next_ask()?;
        self.asking = Some(a);
        match a {
            Ask::Icons => self.icons_got = Got::Asking,
            Ask::List(k) => self.files[usize::from(k)].got = Got::Asking,
            Ask::Lib(_) => self.lib.got = Got::Asking,
            Ask::Sleeve(k, al) => {
                self.sleeve_of[usize::from(k)] = al;
                self.sleeving = Some(k);
            }
            Ask::Pls => self.pls_got = Got::Asking,
            Ask::PlsOpen(_) => self.pls_read = Got::Asking,
            Ask::PlsSave => self.pls_save = false,
            Ask::Radio => self.radio_go = false,
            Ask::PlsDrop(_) => self.pls_drop = None,
            Ask::Del(_) => self.deleting = None,
            Ask::Thumb(_)
            | Ask::Song(_)
            | Ask::Cover(_)
            | Ask::Keep(_)
            | Ask::Find
            | Ask::Art(_)
            | Ask::ArmIn(..)
            | Ask::SweepSong(_)
            | Ask::FindAll
            | Ask::KeepAll(_)
            | Ask::Pick(..) => {}
            Ask::Player(_) => {
                self.want = None;
                self.asked_player = true;
            }
        }
        let mut a4 = [0u8; 4];
        let mut o20 = [0u8; 20];
        let mut words = [0u8; 32];
        Some(match a {
            Ask::Song(n) | Ask::SweepSong(n) => NetAsk {
                what: b"CARDSONG",
                arg: Text::of(num(usize::from(n), &mut a4)),
            },
            Ask::Lib(n) => NetAsk {
                what: b"CARDLIB",
                arg: Text::of(num(usize::from(n), &mut a4)),
            },
            Ask::Player(Want::Queue(n)) => {
                let mut b4 = [0u8; 4];
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(n), &mut a4),
                        b" ",
                        num(2 * usize::from(self.qn), &mut b4),
                    ],
                );
                NetAsk {
                    what: b"CARDQUEUE",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Sleeve(_, al) => {
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(self.lib.album_first(al)), &mut a4),
                        b" ",
                        digits(self.reading, &mut o20),
                    ],
                );
                NetAsk {
                    what: b"CARDCOVER",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Cover(n) => {
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(n), &mut a4),
                        b" ",
                        digits(self.reading, &mut o20),
                    ],
                );
                NetAsk {
                    what: b"CARDCOVER",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Keep(n) | Ask::KeepAll(n) => {
                let len = self.fetched.map_or(0, |(_, len)| u64::from(len));
                let k = join(
                    &mut words,
                    &[digits(len, &mut o20), b" ", num(usize::from(n), &mut a4)],
                );
                NetAsk {
                    what: b"CARDKEEP",
                    arg: Text::of(&words[..k]),
                }
            }
            // The network's, never the card's ([`Program::net_ask`]).
            Ask::Find | Ask::FindAll => return None,
            Ask::Pick(pic, n) => {
                let mut b4 = [0u8; 4];
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(pic), &mut a4),
                        b" ",
                        num(usize::from(n), &mut b4),
                    ],
                );
                NetAsk {
                    what: b"CARDPICK",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Icons => NetAsk {
                what: b"CARDPACK",
                arg: Text::of(&ICON_FILE),
            },
            Ask::Art(k) => {
                let mut stem = *ART[usize::from(k)].0;
                if ARM.contains(&usize::from(k)) {
                    stem[3] = ARM_PLACES[usize::from(self.arm_at)];
                }
                NetAsk {
                    what: b"CARDPACK",
                    arg: Text::of(&stem),
                }
            }
            Ask::ArmIn(k, at) => {
                let mut stem = *ART[ARM[usize::from(k) & 1]].0;
                stem[3] = ARM_PLACES[usize::from(at) % ARM_PLACES.len()];
                NetAsk {
                    what: b"CARDPACK",
                    arg: Text::of(&stem),
                }
            }
            Ask::List(k) => NetAsk {
                what: b"CARDFILES",
                arg: Text::of(KINDS[usize::from(k)]),
            },
            Ask::Pls => NetAsk {
                what: b"CARDFILES",
                arg: Text::of(b"pls"),
            },
            Ask::PlsOpen(k) => NetAsk {
                what: b"CARDPLS",
                arg: Text::of(num(usize::from(k), &mut a4)),
            },
            Ask::PlsDrop(k) => NetAsk {
                what: b"CARDPLSDROP",
                arg: Text::of(num(usize::from(k), &mut a4)),
            },
            Ask::Del(k) => NetAsk {
                what: b"CARDDEL",
                arg: Text::of(num(usize::from(k), &mut a4)),
            },
            Ask::Radio => NetAsk {
                what: b"CARDRADIO",
                arg: Text::of(num(self.url.get().len(), &mut a4)),
            },
            Ask::PlsSave => {
                let k = join(
                    &mut words,
                    &[
                        num(usize::from(self.qlen), &mut a4),
                        b" ",
                        &self.pl_name[..self.pl_name_n],
                        b".m3u8",
                    ],
                );
                NetAsk {
                    what: b"CARDPLSSAVE",
                    arg: Text::of(&words[..k]),
                }
            }
            Ask::Player(w) => {
                let mut d = [0u8; 4];
                NetAsk {
                    what: b"CARDPLAY",
                    arg: Text::of(match w {
                        Want::Song(n) => num(usize::from(n), &mut d),
                        Want::Pause => b"pause",
                        Want::State => b"state",
                        Want::Next => b"next",
                        Want::Back => b"back",
                        Want::Seek(p) => {
                            let k = join(&mut words, &[b"seek ", num(usize::from(p), &mut d)]);
                            &words[..k]
                        }
                        Want::Shuffle(true) => b"shuffle on",
                        Want::Shuffle(false) => b"shuffle off",
                        Want::Repeat(1) => b"repeat all",
                        Want::Repeat(2) => b"repeat one",
                        Want::Repeat(_) => b"repeat off",
                        Want::Queue(_) => b"state",
                        Want::Stop => b"stop",
                        Want::Volume(v) => {
                            let k = join(&mut words, &[b"volume ", num(usize::from(v), &mut d)]);
                            &words[..k]
                        }
                        Want::After(n, a) | Want::Add(n, a) => {
                            let mut e = [0u8; 4];
                            let verb: &[u8] = if matches!(w, Want::After(..)) {
                                b"after "
                            } else {
                                b"add "
                            };
                            let k = join(
                                &mut words,
                                &[
                                    verb,
                                    num(usize::from(n), &mut d),
                                    b" ",
                                    num(usize::from(a), &mut e),
                                ],
                            );
                            &words[..k]
                        }
                        Want::Drop(n) => {
                            let k = join(&mut words, &[b"drop ", num(usize::from(n), &mut d)]);
                            &words[..k]
                        }
                        Want::Clear => b"clear",
                        Want::Sound(l) => {
                            let k = join(&mut words, &[b"sound ", num(usize::from(l), &mut d)]);
                            &words[..k]
                        }
                        Want::Shift(n, up) => {
                            let k = join(
                                &mut words,
                                &[
                                    if up { &b"up "[..] } else { b"down " },
                                    num(usize::from(n), &mut d),
                                ],
                            );
                            &words[..k]
                        }
                        Want::Sleep(m) => {
                            let k = join(&mut words, &[b"sleep ", num(usize::from(m), &mut d)]);
                            &words[..k]
                        }
                    }),
                }
            }
            Ask::Thumb(n) => {
                let mut a = [0u8; 4];
                let mut o = [0u8; 20];
                let mut line = [0u8; 32];
                let k = join(
                    &mut line,
                    &[
                        num(usize::from(n), &mut a),
                        b" pic ",
                        digits(self.reading, &mut o),
                    ],
                );
                NetAsk {
                    what: b"CARDFILE",
                    arg: Text::of(&line[..k]),
                }
            }
        })
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        let Some(a) = self.asking.take() else {
            return Reply::Nothing;
        };
        match a {
            Ask::Icons if ok => self.take_icons(body, cx),
            Ask::Icons => self.icons_got = Got::Failed,
            Ask::List(k) if ok => self.take_list(k, body),
            Ask::List(k) => self.files[usize::from(k)].got = Got::Failed,
            Ask::Thumb(n) => self.thumb_piece(n, ok, body, cx),
            // no card or no player: nothing plays
            Ask::Player(_) | Ask::Radio => {
                let w = match a {
                    Ask::Player(w) => w,
                    _ => Want::State,
                };
                self.playing = if ok { playing_of(body) } else { None };
                // R763: a station is no card song: kept apart, every song
                // path left alone
                self.station = if ok { station_of(body) } else { self.station };
                if self.playing.is_some_and(|p| p.n == RADIO_SONG) {
                    self.playing = None;
                } else if self.playing.is_some() {
                    self.station = None;
                }
                // a song asked for and refused: the reason kept to show
                // (the player's own words); a song playing clears it
                if !ok && matches!(w, Want::Song(_) | Want::Queue(_) | Want::Next | Want::Back) {
                    self.failed = Some(Text::of(if body.is_empty() {
                        b"the card did not answer"
                    } else {
                        body
                    }));
                } else if self.playing.is_some() {
                    self.failed = None;
                }
                if ok {
                    if let Some(m) = modes_of(body) {
                        self.modes = m;
                    }
                    self.sleep = sleep_of(body);
                    // a resumed song playing: the needle to where it was
                    if let (Some((n, part)), Some(p)) = (self.resume_seek, playing_of(body))
                        && p.n == n
                    {
                        self.resume_seek = None;
                        if part > 0 {
                            self.want = Some(Want::Seek(part));
                        }
                    }
                    let (n, at) = queue_of(body, &mut self.queue);
                    (self.qlen, self.qat) = (n, at);
                    // the volume's own line (R764), unless the pen holds
                    // the slider
                    if let Some(v) = volume_of(body).filter(|_| !self.voluming) {
                        self.volume = Some(v);
                        // the kept volume told once (the player starts at
                        // its default after a restart)
                        if let Some(k) = self.vol_kept.take()
                            && k != v
                        {
                            self.set_volume(k);
                            self.vol_dirty = false;
                        }
                    }
                }
                if self.after_queue == Some(w) {
                    self.after_queue = None;
                }
                self.follow_arm(cx);
            }
            Ask::Lib(from) => {
                if ok {
                    self.lib.add(from, body);
                } else {
                    self.lib.got = Got::Failed;
                }
            }
            Ask::Pls => {
                self.npls = 0;
                for line in body.split(|&c| c == b'\n').filter(|_| ok) {
                    if let Some(bar) = line.iter().position(|&c| c == b'|')
                        && usize::from(self.npls) < music_app::PLS
                    {
                        self.pls[usize::from(self.npls)] = FileName::of(&line[bar + 1..]);
                        self.npls += 1;
                    }
                }
                self.pls_got = if ok { Got::Yes } else { Got::Failed };
            }
            Ask::PlsOpen(k) => {
                self.pls_n = 0;
                if ok && self.pls_for == Some(k) {
                    for w in body.split(|&c| c == b'\n') {
                        let v = w.iter().try_fold(0usize, |v, &c| {
                            c.is_ascii_digit().then(|| v * 10 + usize::from(c - b'0'))
                        });
                        if let Some(v) = v.filter(|&v| !w.is_empty() && v < usize::from(self.lib.n))
                            && usize::from(self.pls_n) < FILES
                        {
                            self.pls_songs[usize::from(self.pls_n)] = v as u8;
                            self.pls_n += 1;
                        }
                    }
                }
                self.pls_read = if ok { Got::Yes } else { Got::Failed };
            }
            // a song deleted: the library and the player's queue read
            // again (the card's list renumbered); refused, the reason shown
            Ask::Del(_) if ok => {
                self.lib.got = Got::No;
                self.files[0].got = Got::No;
                self.pls_got = Got::No;
                self.detail = None;
                self.asked_player = false;
            }
            // kept or taken away: the card's list read again
            Ask::Del(_) | Ask::PlsSave | Ask::PlsDrop(_) => {
                self.pls_got = Got::No;
                if !ok {
                    self.failed = Some(Text::of(if body.is_empty() {
                        b"the card did not answer"
                    } else {
                        body
                    }));
                }
            }
            Ask::Song(n) => {
                // A new song: its words, and the last one's cover let go.
                self.song = if ok {
                    Song::of(n, body)
                } else {
                    Song::none(Some(n))
                };
                if let (Thumb::Made(old), Some(pics)) = (self.cover, cx.pics) {
                    pics.free(old);
                }
                self.cover = Thumb::No;
                self.find = Find::Idle;
                (self.reading, self.started) = (0, false);
            }
            Ask::Cover(_) => self.thumb_piece(COVER, ok, body, cx),
            Ask::Sleeve(k, al) => {
                self.thumb_piece(music_app::SLEEVE0 + k, ok, body, cx);
                self.sleeve_read(k, al);
            }
            Ask::Art(k) => {
                let (_, w, h, _) = ART[usize::from(k)];
                let words = usize::from(w) * usize::from(h);
                // Exactly its size, or not taken (an old card's file).
                let made = cx
                    .pics
                    .filter(|_| ok && body.len() == words * 4)
                    .and_then(|pics| {
                        let pic = pics.alloc_exact(w, h)?;
                        pics.write(pic, |px| {
                            for (p, b) in px.iter_mut().zip(body.as_chunks::<4>().0) {
                                *p = u32::from_le_bytes(*b);
                            }
                        });
                        Some(pic)
                    });
                self.art[usize::from(k)] = made.map_or(Thumb::Failed, Thumb::Made);
            }
            Ask::ArmIn(k, at) => {
                let (_, w, h, _) = ART[ARM[usize::from(k) & 1]];
                let words = usize::from(w) * usize::from(h);
                // A place no longer wanted (the song moved on, a seek): not
                // taken; exactly its size, or not taken (an old card's file).
                let made = cx
                    .pics
                    .filter(|_| ok && at == self.arm_in_at && body.len() == words * 4)
                    .and_then(|pics| {
                        let pic = pics.alloc_exact(w, h)?;
                        pics.write(pic, |px| {
                            for (p, b) in px.iter_mut().zip(body.as_chunks::<4>().0) {
                                *p = u32::from_le_bytes(*b);
                            }
                        });
                        Some(pic)
                    });
                if at == self.arm_in_at {
                    self.arm_in[usize::from(k) & 1] = made.map_or(Thumb::Failed, Thumb::Made);
                    // landed whole while the song is already there: in now
                    self.follow_arm(cx);
                }
            }
            Ask::Find => self.find = self.found(ok, body, cx),
            Ask::SweepSong(n) => self.swept(n, ok, body),
            Ask::Pick(pic, n) => {
                self.picked = Some((pic, n, if ok { Find::Idle } else { Find::NotKept }));
                // the song read again: its album has this cover now
                if ok && self.song.n == Some(n) {
                    self.song.n = None;
                }
            }
            Ask::FindAll => {
                let got = self.found(ok, body, cx);
                if let Some(s) = self.sweep.as_mut() {
                    match got {
                        Find::Keeping | Find::NoLink => s.find = got,
                        // none for this album: on to the next song
                        _ => {
                            s.at += 1;
                            s.find = Find::Idle;
                        }
                    }
                }
            }
            Ask::KeepAll(_) => {
                if let (Some((pic, _)), Some(pics)) = (self.fetched.take(), cx.pics) {
                    pics.free(pic);
                }
                if let Some(s) = self.sweep.as_mut() {
                    s.found += u8::from(ok);
                    s.at += 1;
                    s.find = Find::Idle;
                }
                // the playing song's album may be the one just kept
                if ok && self.song.kind == b'-' {
                    self.song.n = None;
                }
            }
            Ask::Keep(_) => {
                if let (Some((pic, _)), Some(pics)) = (self.fetched.take(), cx.pics) {
                    pics.free(pic);
                }
                if ok {
                    // Asked of the card again: the kept cover is its own now.
                    self.find = Find::Idle;
                    self.song.n = None;
                } else {
                    self.find = Find::NotKept;
                }
            }
        }
        // a song begun, or the deck's art come: the record moves
        if self.deck_wants() {
            Reply::Animate
        } else {
            Reply::Redraw
        }
    }

    fn net_ask(&mut self) -> Option<NetAsk> {
        if self.asking.is_some() || self.page() != MUSIC {
            return None;
        }
        // the playing song's own search first; a sweep's only while the
        // one waiting slot is free
        let words = if self.find == Find::Asking {
            self.asking = Some(Ask::Find);
            self.song
        } else {
            let s = self.sweep.filter(|s| {
                s.find == Find::Asking && self.fetched.is_none() && self.find != Find::Keeping
            })?;
            self.asking = Some(Ask::FindAll);
            s.words
        };
        // "COVER <length>": the artist and album follow as the body, a
        // line each, so names of any script and length go whole.
        let mut d = [0u8; 4];
        let len = words.artist.get().len() + words.album.get().len() + 2;
        Some(NetAsk {
            what: b"COVER",
            arg: Text::of(num(len, &mut d)),
        })
    }

    fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        match self.asking {
            // the list sent as the OS's queue (R756): song and artist pairs
            Some(Ask::Player(Want::Queue(_))) => {
                let all = self.qsend[..usize::from(self.qn)].as_flattened();
                let from = all.get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            // the station's URL (R763)
            Some(Ask::Radio) => {
                let from = self.url.get().get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            // the queue kept as a playlist: its songs' numbers in order
            Some(Ask::PlsSave) => {
                let all = &self.queue[..usize::from(self.qlen)];
                let from = all.get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            Some(a @ (Ask::Find | Ask::FindAll)) => {
                let w = match (a, self.sweep) {
                    (Ask::FindAll, Some(s)) => s.words,
                    _ => self.song,
                };
                let mut names = [0u8; 200];
                let n = join(&mut names, &[w.artist.get(), b"\n", w.album.get(), b"\n"]);
                let from = names[..n].get(at..).unwrap_or(&[]);
                let k = from.len().min(out.len());
                out[..k].copy_from_slice(&from[..k]);
                k
            }
            Some(Ask::Keep(_) | Ask::KeepAll(_)) => {
                let (Some((pic, len)), Some(pics)) = (self.fetched, cx.pics) else {
                    return 0;
                };
                let k = (len as usize).saturating_sub(at).min(out.len());
                pics.write(pic, |px| {
                    for (i, o) in out[..k].iter_mut().enumerate() {
                        *o = (px[(at + i) / 4] >> (8 * ((at + i) % 4))) as u8;
                    }
                });
                k
            }
            _ => 0,
        }
    }
}

impl Pages {
    /// The network's answer to a cover's search: a JPEG to keep (it
    /// waits in a picture slot for the card), or why there is none.
    fn found(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Find {
        let room = usize::from(FETCH.0) * usize::from(FETCH.1) * 4;
        match (ok, cx.pics) {
            (false, _) if body == rp_app::NO_LINK => Find::NoLink,
            (true, Some(pics)) if body.starts_with(&[0xFF, 0xD8, 0xFF]) && body.len() <= room => {
                match pics.alloc(FETCH.0, FETCH.1) {
                    Some(pic) => {
                        pics.write(pic, |px| {
                            for (w, c) in px.iter_mut().zip(body.chunks(4)) {
                                let mut four = [0u8; 4];
                                four[..c.len()].copy_from_slice(c);
                                *w = u32::from_le_bytes(four);
                            }
                        });
                        self.fetched = Some((pic, body.len() as u32));
                        Find::Keeping
                    }
                    None => Find::NotKept,
                }
            }
            _ => Find::NotFound,
        }
    }

    /// A sweep's song read: looked up if it has no cover and names an
    /// album, else passed.
    fn swept(&mut self, n: u8, ok: bool, body: &[u8]) {
        let Some(s) = self.sweep.as_mut() else {
            return;
        };
        let w = if ok {
            Song::of(n, body)
        } else {
            Song::none(Some(n))
        };
        if ok && w.kind == b'-' && !w.album.get().is_empty() {
            s.words = w;
            s.find = Find::Asking;
        } else {
            s.at += 1;
        }
    }

    /// The "Find all missing covers" row below `below`: its key, or how
    /// the sweep stands. Where the next row starts.
    fn sweep_row(&mut self, f: &mut Frame, cx: &Ctx, below: u16) -> u16 {
        let g = Rect::new(MARGIN, below + 8, WIDE, kit::ROW + 8);
        self.panel(f, cx, g);
        let row = Rect::new(MARGIN, g.y + 4, WIDE, kit::ROW);
        let mut w = [0u8; 48];
        let (mut d1, mut d2, mut d3) = ([0u8; 4], [0u8; 4], [0u8; 4]);
        let (why, key): (&[u8], &[u8]) = match self.sweep {
            None => (b"Look up every song's missing one", b"FIND ALL"),
            Some(s) if s.find == Find::NoLink => (b"No connection: dock the X51v", b"TRY AGAIN"),
            Some(s) if s.at >= s.of => {
                let n = join(
                    &mut w,
                    &[
                        b"All looked up: ",
                        num(usize::from(s.found), &mut d1),
                        b" found",
                    ],
                );
                (&w[..n], b"AGAIN")
            }
            Some(s) => {
                let n = join(
                    &mut w,
                    &[
                        b"Song ",
                        num(usize::from(s.at) + 1, &mut d1),
                        b" of ",
                        num(usize::from(s.of), &mut d2),
                        b": ",
                        num(usize::from(s.found), &mut d3),
                        b" found",
                    ],
                );
                (&w[..n], b"")
            }
        };
        let h = Hit::FindAll;
        if !key.is_empty() {
            self.spot_at(row, h);
        }
        if let Some(sr) = self.screen(row).filter(|sr| sr.h == row.h) {
            if self.fsel == Some(h) && !key.is_empty() {
                kit::key(f, cx, sr, KeyState::On);
            }
            kit::row_words(f, cx, sr, 12, b"Album covers", why, key, DIM);
        }
        g.bottom()
    }

    /// The decoder's slot `n`: a Pictures thumbnail, or the song's cover.
    fn slot(&mut self, n: u8) -> &mut Thumb {
        if n == COVER {
            &mut self.cover
        } else if n >= music_app::SLEEVE0 {
            &mut self.sleeves[usize::from(n - music_app::SLEEVE0)]
        } else {
            &mut self.thumbs[usize::from(n)]
        }
    }
}

/// `v` in decimal, in `out`.
fn digits(v: u64, out: &mut [u8; 20]) -> &[u8] {
    let mut k = 20;
    let mut v = v;
    loop {
        k -= 1;
        out[k] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 || k == 0 {
            break;
        }
    }
    &out[k..]
}

#[cfg(test)]
mod tests;
use rp_app::turn;
