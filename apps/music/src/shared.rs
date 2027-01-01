//! What the ring's pages and the Music app share (R787c step 6): the
//! ring's page numbers and tints, the card's file kinds, the player's and
//! the card's answers read, the icons and the drawing helpers. Shared with
//! `rp-app-home` only (hidden from the docs: not an API of its own).

#![allow(clippy::wildcard_imports)]
use rp_app::kit::{self, FOCUS, TEXT};
use rp_app::radio;
use rp_app::{Argb, Cmd, Ctx, Frame, Pic, Rect, Text, W, turn};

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

/// Each page's hint of colour.
pub const TINTS: [Argb; 7] = [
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

pub const MARGIN: u16 = 16;

pub const WIDE: u16 = W - 2 * MARGIN;

/// The icon files' order (Classic's `ICONS`, `cargo xtask`'s `DKI48`).
pub const ICON_FILE: [u8; 5] = *b"DKI48";

pub const ICON: u16 = 48;

/// How many icons the file holds.
pub const ICONS: usize = 28;

pub const I_CALENDAR: u8 = 0;

pub const I_TASKS: u8 = 1;

pub const I_NOTES: u8 = 2;

pub const I_INBOX: u8 = 3;

pub const I_CONTACTS: u8 = 4;

pub const I_WEATHER: u8 = 5;

pub const I_BROWSER: u8 = 6;

pub const I_MEDIA: u8 = 7;

/// The generic games icon.
pub const I_GAMES: u8 = 8;

/// Half-Life's slot: the shell puts the game's own icon in it.
pub const I_HALF_LIFE: u8 = rp_app::system::GAME_ICONS[0];

pub const I_SETTINGS: u8 = 9;

pub const I_CALCULATOR: u8 = 14;

pub const I_FILES: u8 = 15;

pub const I_CLOCK: u8 = 19;

pub const I_PICTURES: u8 = 20;

pub const I_RECORD: u8 = 25;
/// LegacySync (R940).
pub const I_LEGACYSYNC: u8 = 21;

pub const I_READER: u8 = 26;

/// The card's files a page lists: its kind's word (`rp_today::cardfiles`).
pub const KINDS: [&[u8]; 2] = [b"mus", b"pic"];

/// The files a list keeps (the card's answer names 250 at most, R758).
pub const FILES: usize = 250;

/// A file's name kept.
pub type FileName = Text<40>;

/// The pictures given thumbnails (the first of the list).
pub const THUMBS: usize = 16;

pub const THUMB: u16 = kit::PHOTO.0;

const _: () = assert!(kit::PHOTO.0 as usize == rp_pim::jpeg::SIDE);

/// The song number the OS plays a station as (R763).
pub const RADIO_SONG: u8 = 255;

/// Stations saved (R1014: the tuner's Saved; an address typed in Open
/// URL is kept among them, as Windows Media Player kept its last URLs).
pub const STATIONS: usize = crate::tuner::SAVED;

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

/// [`Station::why`] of a station the player has let go while the dial goes
/// to the next: the screen keeps a station up, the tuner sees none.
pub const TUNED_NEXT: u8 = 255;

/// The `R` line of the player's answer, if a station plays or stopped.
pub fn station_of(body: &[u8]) -> Option<Station> {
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
            s.why = n().unwrap_or(4).min(7) as u8;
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
        // (R1141: on the dock with nothing sharing the PC's internet it
        // blamed Wi-Fi alone, the kit 19)
        0 => b"No internet from Wi-Fi or the dock",
        1 => b"That station can't be played securely",
        2 => b"That isn't a station's address",
        // R1055 (2026-12-24: a station out of date gives): its server
        // gone, or saying it is gone, never mistaken for no network
        // (that is 0 or 4)
        3 | 5 if s.why == 3 || matches!(s.status, 404 | 410) => {
            b"This station has closed or moved: its list is being updated"
        }
        5 => b"The station refused",
        6 => b"The station stopped and didn't come back",
        7 => b"The station couldn't prove its name",
        _ => b"The station didn't answer",
    }
}

/// A card list's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Got {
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
pub enum Thumb {
    No,
    Made(Pic),
    Failed,
}

/// The card question in flight.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Icons,
    List(u8),
    /// Picture `n`'s bytes from an offset.
    Thumb(u8),
    /// A word to the OS's music player (`CARDPLAY`, R708).
    Player(Want),
    /// Song `n`'s own words and whether it has a cover (`CARDSONG`, R749).
    Song(u8),
    /// Song `n`'s synced lyrics, its `.lrc` (`CARDLYRICS`, R1062).
    Lyrics(u8),
    /// The Music app's library from song `n` (`CARDLIB`, R756).
    Lib(u8),
    /// The song's cover from an offset (`CARDCOVER`).
    Cover(u8),
    /// An album's cover into the Music app's slot `k` (R756: `CARDCOVER`
    /// of the album's first song).
    Sleeve(u8, u8),
    /// R1067: slot `n`'s cover (song's or album's `id`, as [`Ask::Cover`]
    /// and [`Ask::Sleeve`]; [`RADIO_SONG`]: the deck's, by its name) as the
    /// card keeps it finished (`CARDART`), asked before its JPEG is read;
    /// and one just decoded, kept there (`CARDARTPUT`).
    Kept(u8, u8),
    /// The same for a row's cover of a Spotify page, by its address.
    RowKept,
    KeepArt,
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
    /// R880: song `n`'s big cover, decoded once at the sleeve's size and
    /// written small, kept as its album's (`CARDKEEP`): every later
    /// showing reads the small one.
    Shrink(u8),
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
    /// LegacySync's connection asked (`CARDHUB`, K12), and the dock for its
    /// address (`HUB`).
    Hub(crate::cloud::Hub),
    Dock,
}

/// "Find all missing covers" (R749): the card's songs gone through in
/// order, each one with no cover in it or kept for its album asked of
/// the network by its artist and album and the find kept, one question
/// at a time; started only by the user's key, as the single search is
/// (no name leaves the X51v unasked). A song whose album was just kept
/// reads as covered when it is reached, so an album is looked up once.
#[derive(Clone, Copy)]
pub struct Sweep {
    /// The song being looked at, and the list's length.
    pub at: u8,
    pub of: u8,
    /// Covers found and kept so far.
    pub found: u8,
    /// Where the song being looked at stands.
    pub find: Find,
    /// The one song it is for (Song details), or every song's.
    pub one: Option<u8>,
    /// How the last song looked at ended (`Idle`: it has its cover).
    pub last: Find,
    /// Its words, once read.
    pub words: Song,
}

impl Sweep {
    /// Song `n`'s cover alone.
    pub fn of_one(n: u8) -> Self {
        Self {
            one: Some(n),
            at: n,
            ..Self::over(n.saturating_add(1))
        }
    }

    /// How every song's search stands, in words.
    pub fn says<'a>(&self, w: &'a mut [u8; 40]) -> &'a [u8] {
        let (mut a, mut b, mut c) = ([0u8; 4], [0u8; 4], [0u8; 4]);
        let found = num(usize::from(self.found), &mut c);
        let n = if self.find == Find::NoLink {
            join(w, &[b"no connection: dock the X51v"])
        } else if self.still() {
            join(w, &[b"all looked up: ", found, b" found"])
        } else {
            let at = num(usize::from(self.at) + 1, &mut a);
            let of = num(usize::from(self.of), &mut b);
            join(w, &[b"song ", at, b" of ", of, b": ", found, b" found"])
        };
        &w[..n]
    }

    /// Every song of the `of` gone through.
    pub fn over(of: u8) -> Self {
        Self {
            one: None,
            at: 0,
            of,
            found: 0,
            find: Find::Idle,
            last: Find::Idle,
            words: Song::none(None),
        }
    }

    /// Whether it is over, or waits for a connection.
    pub fn still(&self) -> bool {
        self.at >= self.of || self.find == Find::NoLink
    }
}

/// The black-glass Music page's baked pieces (R708; xtask's
/// `music_mockups::card_files`, from the mock-up's own painters): the card
/// stem, the picture's width (in words for a coverage layer, pixels for a
/// colored one) and height, and the color a layer is drawn in ([`ORB`]:
/// a colored picture, `Cmd::Pic`). The record's, the sleeve's and the
/// tonearm's black then light 4-bit coverage layers (`Cmd::Cover`), then
/// the orb keys.
pub const ART: [(&[u8; 5], u16, u16, u32); 16] = [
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
    // the dock's Play, Pause and record (R813)
    (b"MUSQP", 52, 52, ORB),
    (b"MUSQH", 52, 52, ORB),
    (b"MUSQV", 52, 52, ORB),
];

/// [`ART`]'s transport bar, and its size.
pub const BAR: usize = 12;

/// [`ART`]'s dock Play (Pause after it), the dock's record, the Next orb.
pub const DOCK_GO: usize = 13;
pub const DOCK_DISC: usize = 15;
pub const NEXT_ORB: usize = 9;

pub const BAR_W: u16 = kit::MUSIC_BAR.0;

pub const BAR_H: u16 = kit::MUSIC_BAR.1;

/// The tonearm's places across a song, as their card stems name them
/// (the stem's fourth letter; xtask's `music_mockups::ARM_PLACES`): its
/// outer groove first.
pub const ARM_PLACES: &[u8; 16] = b"0123456789ACDEFG";

/// [`ART`]'s tonearm layers.
pub const ARM: [usize; 2] = [4, 5];

/// [`Pages::arm_in_at`] with nothing read ahead.
pub const ARM_NONE: u8 = u8::MAX;

/// [`ART`]'s mark of a colored picture.
pub const ORB: u32 = 0;

/// The black-glass deck's card, tall (R805, the pick N1 of 2026-12-15:
/// the stage, the song's words, the seek bar and the whole transport,
/// shuffle and repeat with it).
pub const DECK: u16 = 376;

/// The sleeve's corner on the deck's card.
pub const STAGE: (u16, u16) = (20, 14);

/// The transport's bar, this far down the deck's card.
pub const DOCK_Y: u16 = DECK - 10 - kit::MUSIC_BAR.1;

/// Now Playing's window: no band over it (the title bar says Music, the
/// deck the song), so the deck, what plays next and the foot tabs are all
/// whole on one page. Now Playing's window, under the band every
/// full-screen page has (2026-12-18, kit 9906f091).
pub const NOW_VIEW: Rect = Rect::new(
    0,
    kit::BAND_TOP + kit::TITLE_BAND,
    W,
    kit::FOOT.y - kit::BAND_TOP - kit::TITLE_BAND,
);

/// The made sleeve's color while the song shows no cover (the mock-up's
/// album color).
pub const SLEEVE: u32 = 0xFF3A_2E5C;

/// Half the label's side.
pub const fn side_half() -> u16 {
    (turn::SIDE / 2) as u16
}

/// The deck's seek bar's groove, in the page's content (the deck at its
/// top): the pen's x on it is the song's part.
pub fn seek_groove() -> Rect {
    let card = Rect::new(MARGIN, 0, WIDE, DECK);
    Rect::new(card.x + 68, card.y + 286, card.w - 136, 4)
}

/// `secs` as m:ss into `out`: its length.
pub fn clock_of(secs: u32, out: &mut [u8; 12]) -> usize {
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
pub struct Song {
    /// The song of the list these are of.
    pub n: Option<u8>,
    pub title: Text<96>,
    pub artist: Text<96>,
    pub album: Text<96>,
    pub kind: u8,
}

impl Song {
    pub fn none(n: Option<u8>) -> Self {
        Self {
            n,
            title: Text::of(b""),
            artist: Text::of(b""),
            album: Text::of(b""),
            kind: b'-',
        }
    }

    /// `CARDSONG`'s answer read: three lines, then.
    pub fn of(n: u8, body: &[u8]) -> Self {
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
pub enum Find {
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
pub const COVER: u8 = u8::MAX;

/// The picture slot a found cover waits in for the card, its bytes in
/// the slot's words: one of the store's wallpaper-tile slots (free on
/// this page), 92 KB, three times the largest 250-pixel JPEG the relay
/// makes.
pub const FETCH: (u16, u16) = kit::THUMB;

/// The words the Music page sends the player: a song of the card's list
/// from its start, pause (or go on), or only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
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
pub struct Playing {
    pub n: u8,
    pub held: bool,
    /// Seconds played, and thousandths of the song.
    pub secs: u32,
    pub part: u16,
    /// The place heard, in ms (R1086; an older player says only seconds).
    pub ms: u32,
    /// The decoder's eight meters, 0..=15 (R708).
    pub meters: [u8; 8],
}

/// Shuffle and repeat from the player's answer (R756): `S shuffle repeat`,
/// or a playing line's sixth and seventh words.
/// The sleep timer's minutes left in the player's answer (its `Z n`
/// line, R763), if it is set.
pub fn sleep_of(body: &[u8]) -> Option<u16> {
    let line = body.split(|&c| c == b'\n').find(|l| l.starts_with(b"Z "))?;
    core::str::from_utf8(&line[2..])
        .ok()?
        .trim_ascii()
        .parse()
        .ok()
}

pub fn modes_of(body: &[u8]) -> Option<(bool, u8)> {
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
pub fn volume_of(body: &[u8]) -> Option<u8> {
    let line = body.split(|&c| c == b'\n').find(|l| l.starts_with(b"V "))?;
    let v = core::str::from_utf8(&line[2..])
        .ok()?
        .trim_ascii()
        .parse::<u8>()
        .ok()?;
    Some(v.min(100))
}

pub fn queue_of(body: &[u8], out: &mut [u8; FILES]) -> (u8, u8) {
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

/// How many ms until the first note of the player's answer is heard: the
/// word after its place, there only before it.
#[must_use]
pub fn wait_of(body: &[u8]) -> u32 {
    body.split(|&c| c == b'\n')
        .next()
        .and_then(|l| l.split(|&c| c == b' ').nth(9))
        .and_then(|w| core::str::from_utf8(w).ok()?.parse().ok())
        .unwrap_or(0)
        .min(1000)
}

/// The player's answer read (`P n secs part meters shuffle repeat length
/// ms`, the words after `part` not in every answer): `P n secs part`, `H n secs part` or `S`.
// per event, not per frame: built small (R1014 made room, ADR-0005)
#[optimize(size)]
pub fn playing_of(body: &[u8]) -> Option<Playing> {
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
    let ms = w
        .nth(3)
        .and_then(|m| core::str::from_utf8(m).ok()?.parse().ok());
    Some(Playing {
        n,
        held,
        secs,
        part,
        ms: ms.unwrap_or(secs.saturating_mul(1000)),
        meters,
    })
}

/// One kind's files on the card.
#[derive(Clone, Copy)]
pub struct Files {
    pub got: Got,
    pub n: u8,
    pub names: [FileName; FILES],
}

impl Default for Files {
    fn default() -> Self {
        Self::new()
    }
}

impl Files {
    pub const fn new() -> Self {
        Self {
            got: Got::No,
            n: 0,
            names: [FileName::EMPTY; FILES],
        }
    }

    pub fn name(&self, k: usize) -> &[u8] {
        self.names.get(k).map_or(&[], |t| t.get())
    }
}

/// The radios as the OS tells an open program: on or off, the network
/// joined, and the paired devices connected now.
#[derive(Clone, Copy)]
pub struct Air {
    pub wifi: bool,
    pub bt: bool,
    /// The joined network's name.
    pub net: Option<([u8; 32], u8)>,
    /// Paired devices told: id, kind, connected, name.
    pub devs: [Option<Told>; 6],
}

/// A paired device as told: id, kind, connected, name and its length.
pub type Told = (u8, radio::Kind, bool, [u8; 32], u8);

impl Air {
    pub const NONE: Self = Self {
        wifi: false,
        bt: false,
        net: None,
        devs: [None; 6],
    };

    /// The first connected device of `kind`'s name.
    pub fn connected(&self, kind: radio::Kind) -> Option<&[u8]> {
        self.devs
            .iter()
            .flatten()
            .find(|d| d.1 == kind && d.2)
            .map(|d| &d.3[..usize::from(d.4)])
    }

    /// How many are connected.
    pub fn count(&self) -> u8 {
        self.devs.iter().flatten().filter(|d| d.2).count() as u8
    }

    pub fn note(&mut self, n: radio::Note) -> bool {
        match n {
            radio::Note::Radios { wifi, bt } => {
                self.wifi = wifi;
                self.bt = bt;
                if !wifi {
                    self.net = None;
                }
                // (the radio off holds no device, and nobody says so of
                // each: Music went on naming a headset that was gone, and
                // Games a controller)
                if !bt {
                    for d in self.devs.iter_mut().flatten() {
                        d.2 = false;
                    }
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

/// Icon `i` of `icons` with its top left at x, y (content), or its initial
/// on a plain key while the card's icons aren't in.
pub fn icon_in(
    icons: &[Option<Pic>; ICONS],
    f: &mut Frame,
    cx: &Ctx,
    i: u8,
    name: &[u8],
    x: u16,
    y: i32,
) {
    {
        let Ok(sy) = i16::try_from(y) else { return };
        match icons.get(usize::from(i)).copied().flatten() {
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
}

/// `n` in decimal, in `out`.
pub fn num(n: usize, out: &mut [u8; 4]) -> &[u8] {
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
pub fn join(out: &mut [u8], parts: &[&[u8]]) -> usize {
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

/// `v` in decimal, in `out`.
pub fn digits(v: u64, out: &mut [u8; 20]) -> &[u8] {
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

/// Text at content (x, y), if its line is on the screen.
pub fn text(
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
pub fn fitted(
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

/// The sleeve's cover `c` (16 bits, `size` a side) flipped under its
/// foot into `pic` (32 bits, [`kit::MUSIC_MIRROR`] tall), fading from
/// 62% at the foot to nothing, as the mock-up's glass floor: made once
/// a cover on the CPU, then one picture a frame.
pub fn mirrored(pics: &rp_app::Pics<'static>, c: Pic, pic: Pic, size: u16) -> Pic {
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

/// A pixel at 16 bits, the 2 x 2 ordered dither at (x, y) (Contacts'
/// chooser's).
pub fn to565(r: u8, g: u8, b: u8, x: usize, y: usize) -> u16 {
    let d = [[0u16, 2], [3, 1]][y & 1][x & 1];
    let c5 = |v: u8| ((u16::from(v) + d * 2).min(255) >> 3) & 31;
    let c6 = |v: u8| ((u16::from(v) + d).min(255) >> 2) & 63;
    c5(r) << 11 | c6(g) << 5 | c5(b)
}

/// The Music app's own icons (the only ones it cuts from the card's
/// pack): the cards for a song and a video without a picture.
pub fn music_icons(i: u8) -> bool {
    i == I_MEDIA || i == I_PICTURES
}
