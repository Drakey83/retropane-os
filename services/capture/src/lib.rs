//! The screen recorder's recording (R554, docs/design/screen-capture.md):
//! what the X51v was asked to draw, kept small enough to record at the
//! screen's full rate, and made into video on the PC by LegacySync with
//! the same renderers.
//!
//! **The file.** [`MAGIC`], then records: a tag byte, the payload's length
//! (a varint), the payload. The first is [`tag::HEADER`] (the OS build
//! that made it: a player renders only with that build's renderers). A
//! font, an image or a panel's art is defined once, the first time a frame
//! uses it ([`tag::FONT`], [`tag::IMAGE`], [`tag::ART`]: their whole
//! content, so the file needs nothing of the build's but its renderers); a
//! picture of the RAM store likewise, by its handle's key, in parts
//! ([`tag::PIC`], [`tag::PIC_DATA`]). Each frame ([`tag::FRAME`]) is its
//! time since the last and its draw list ([`body`]) squeezed against the
//! last frame's ([`lz`]). A frame drawn the same as the last is not
//! recorded: the screen didn't change. [`tag::EVENT`] carries what is not
//! in a frame (the wallpaper, the look), [`tag::END`] the time it stopped.
//!
//! **Rule 0.** Every phone's recorder is a pixel pipeline into a hardware
//! encoder; the X51v has none and reads its own screen at ~12 MB/s. A
//! draw list is 1-6 KB and the next one mostly the same, so a recorded
//! frame is tens of bytes: the recorder costs the X51v a few kilobytes a
//! second and almost no CPU, and the video made from it on the PC is
//! exact, not a real-time encode's approximation.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

#[cfg(any(feature = "alloc", test))]
extern crate alloc;

pub mod body;
pub mod cursor;
pub mod film;
pub mod lz;
pub mod map;
#[cfg(any(feature = "alloc", test))]
pub mod player;
pub mod wire;

use rp_draw::{Cmd, Font, Frame, Image, PanelArt, pics::Pic};
use wire::{Count, Out, Writer};

/// The file's first 8 bytes: the name and the format's version.
pub const MAGIC: &[u8; 8] = b"RPCAP\x00\x00\x01";

/// The records' tags.
pub mod tag {
    /// The OS build, the screen's size, the start's wall time.
    pub const HEADER: u8 = 1;
    /// A font: its id, then [`crate::body::put_font`].
    pub const FONT: u8 = 2;
    /// An image: its id, then [`crate::body::put_image`].
    pub const IMAGE: u8 = 3;
    /// A panel's art: its id, then [`crate::body::put_art`].
    pub const ART: u8 = 4;
    /// A picture: its key, its width and height in words and rows, its
    /// words' count; its words follow in [`PIC_DATA`] records.
    pub const PIC: u8 = 5;
    /// A part of a picture's words: its key, the part's word count, the
    /// part squeezed ([`crate::lz`], no dictionary).
    pub const PIC_DATA: u8 = 6;
    /// A frame: ms since the last frame or event, the body's length, the
    /// body squeezed against the last frame's.
    pub const FRAME: u8 = 7;
    /// Something not in a frame: ms since the last, a kind, its bytes.
    pub const EVENT: u8 = 8;
    /// The end: ms since the last.
    pub const END: u8 = 9;
    /// R898, R899: rows of a picture renewed from one the recording has
    /// whole: its key, that one's key, the first row and the rows' count,
    /// whether it is the last such part (the picture whole then), the
    /// rows' words squeezed ([`crate::lz`], no dictionary). A pen's stroke
    /// sends its few rows, not Notes' 79 KB layer each move.
    pub const PIC_ROWS: u8 = 10;
    /// R898: a picture by its maker's recipe, not its words (a turning
    /// sleeve's 77 KB as 25 bytes, a map from the card's own map file):
    /// key, width, height (`var`s), the recipe's three words; a sleeve's
    /// cover sent before it.
    pub const PIC_RECIPE: u8 = 11;
}

/// The events' kinds ([`tag::EVENT`]).
pub mod event {
    /// The wallpaper's file as the X51v loaded it.
    pub const WALLPAPER: u8 = 1;
    /// The look: 1 light, 0 dark.
    pub const LOOK: u8 = 2;
    /// The app windows' backdrop as painted: its tint (4 bytes), light
    /// (1), style (its place in `rp_app::aurora::Style::ALL`), contrast;
    /// none (empty) when no backdrop is painted.
    pub const BACKDROP: u8 = 3;
    /// The screen as shown kept for a return to it (the compositor's
    /// `keep_screen`: the next screen frame copies it out).
    pub const KEEP: u8 = 4;
    /// The next screen frame starts from the kept screen (the
    /// compositor's `seed_next_frame`, taken).
    pub const SEED: u8 = 5;
    /// The next frame is composed into the kept screen, not shown (the
    /// compositor's `compose_kept`).
    pub const KEPT_NEXT: u8 = 6;
    /// The next frame is a band of a page picture drawn by the CPU: the
    /// page (1 byte), the band's first row and rows, the page's rows (2
    /// bytes each, little-endian), 32 bits a pixel (1) or 16 (0), the
    /// glass lit by the streaks (1) or not (0).
    pub const PAGE_BAND: u8 = 7;
    /// The page layer: the page shown (1 byte) and its window (x, y, w,
    /// h, the picture's row and column at its corner: 2 bytes each,
    /// little-endian); none (empty) when the layer is down.
    pub const LAYER: u8 = 8;
    /// The 3D area (the carousel's scene): its rectangle (x, y, w, h: 2
    /// bytes each); none (empty) when it closes. A client's scene only
    /// since 2026-12-06 (the lists' compose is the replay's own: audit
    /// C112); a file before named the compose's scenes too. What it draws is
    /// [`RING`]'s frames over the faces [`FACE`] and [`FACE_HELD`] name.
    pub const SCENE: u8 = 9;
    /// The look's cross-fade began (1 light, 0 dark): the replay holds the
    /// screen shown over the next frame and fades it out as the display does.
    pub const FADE: u8 = 10;
    /// The carousel's ring as set for the 3D core (R576): the look (1
    /// light), its pull, swoop (NaN: none) and spin (`f32`, little-endian),
    /// the card in focus, its focus glow drawn (1) or not. The replay
    /// makes the same quads from it (`rp_ring::scene_each`, `rp_ring::halo`)
    /// and renders them on the 3D core's model: 15 bytes a frame where its
    /// pixels would be 538 KB.
    pub const RING: u8 = 11;
    /// A card's face taken from the screen shown now (the card, 1 byte):
    /// the replay halves its own screen's rows as the 3D core did.
    pub const FACE: u8 = 12;
    /// Every face dropped (the ring made again: a look switch, the 2700G
    /// back from a game): the plain cards until faces come again.
    pub const FACES_DROPPED: u8 = 13;
    /// A card's face the replay can't make from its screens (brought back
    /// from the card, taken from a kept screen it doesn't have, or there
    /// before the recording began): the card (1 byte) and an id (2 bytes);
    /// its pixels come in [`FACE_PART`]s with that id, possibly later in
    /// the recording (the replay reads them ahead).
    pub const FACE_HELD: u8 = 14;
    /// A part of a held face's pixels: its id (2 bytes), the part's first
    /// byte (4), its length (2), the part squeezed ([`crate::lz`], no
    /// dictionary).
    pub const FACE_PART: u8 = 15;
    /// A card's face freed (the card, 1 byte): the plain card.
    pub const FACE_GONE: u8 = 16;
    /// A game took the machine (R570): the recording goes on through it,
    /// the game's span recorded by the game itself, its demo's path on
    /// the card (bytes) given; the next frame is the OS's again, after
    /// the game. The replay (LegacySync) puts the demo's span between.
    pub const GAME: u8 = 17;
    /// A piece of the wallpaper as the X51v keeps it packed (R573:
    /// `rp_today::unpack_wallpaper`'s format, 97,794 B for the built-in
    /// where [`WALLPAPER`]'s planes are 460,800): the pieces, in order and
    /// all before the first frame, joined are the packed file.
    pub const WALLPAPER_PACKED: u8 = 18;
    /// A sound the OS played (R620): a chime's tone (1 byte, its index in
    /// `rp_audio::chime::TONES`) and its amplitude as played (2 bytes,
    /// little-endian). The replay makes the same notes with the same code
    /// (`rp_audio::chime::Chime`): 3 bytes where the speaker's samples
    /// would be 60 KB a chime, and no tap on the device's sound.
    pub const SOUND: u8 = 19;
    /// The task switcher's cards as set for the 3D core (R479): the look (1
    /// light), then each quad in order ([`crate::cards`]), the pictures
    /// named by [`FACE`], [`FACE_HELD`] and [`FACE_GONE`] under
    /// [`crate::cards::FACE_AT`] and the app's number.
    pub const CARDS: u8 = 20;
    /// The music as it changed (R898): playing (1), paused (2) or stopped
    /// (0); from a file (0), a station (1, its sound in [`RADIO`]) or
    /// LegacySync's own link (2); its place in the song (ms, 4 bytes); then
    /// the file's path on the card. A few bytes at each change, where its
    /// sound would be 176 KB a second: LegacySync plays the same file
    /// through the X51v's own player into the video.
    pub const MUSIC: u8 = 21;
    /// R898: the radar's map into the wallpaper, as the X51v drew it there
    /// outside any frame: the look (0 Paper, 1 Ink, 2 Night), the place
    /// (latitude, longitude in thousandths, 4 bytes each), the zoom, then
    /// the window round it ([`BACKDROP`]'s bytes); the look 0xFF: the map
    /// not here yet (the look's water in the window). Empty: the wallpaper
    /// back. LegacySync colors the map from the card's own map file.
    pub const RADAR: u8 = 22;
    /// R898: the radar's rain frame shown: [frame (0xFF: none)], then, the
    /// first time that frame shows over this map (or its rain changed), the
    /// dock relay's file for it (`rp_weather::rprn`), which LegacySync
    /// blends over the map as the X51v does.
    pub const RAIN: u8 = 23;
    /// A station's sound as it came (2026-12-24): 1 where the station
    /// begins (0: more of it), the place in its playing its first recorded
    /// byte is heard (ms, 4 bytes), then its own bytes (MP3, AAC, Ogg).
    /// Compressed as the station sent it, about 1 MB a minute at 128K:
    /// nothing encoded, and no LegacySync near needed as it plays.
    pub const RADIO: u8 = 24;
    /// Where the carousel's cards stand from the next [`RING`] on (R1146):
    /// each card's place (`f32`, little-endian, eight of them), the card
    /// lifted (0xFF: none) and how far (`f32`): 37 bytes, only when they
    /// changed (a recording begins with them as they ship).
    pub const PLACES: u8 = 25;
    /// The film in the Videos app as it changed: its state (0 closed, 1
    /// playing, 2 paused); flags (1 the full screen, 2 its picture turned
    /// with its top at the panel's left, 4 the full screen's bar is in, 8
    /// its file is on the CF card, not the SD Card); its whole place on the
    /// panel, before a menu cuts it: left, top, width, height (2 bytes
    /// each; none wide: heard, not seen); its place in time as on the
    /// glass (ms, 4 bytes); its file's size (4 bytes); then its path on the
    /// card, whole, a letter that isn't ASCII as `?`. Little-endian. At each change of these but the time, which
    /// while it plays runs on by itself: again where it doesn't (a seek, a
    /// wait; [`crate::film::Told`]). A recording that begins with a film open begins with one.
    /// The film's plane is in no frame: LegacySync plays the same file
    /// into the video, under what the page draws there.
    pub const FILM: u8 = 26;
    /// [`FILM`]'s bytes before the path.
    pub const FILM_HEAD: usize = 18;
    /// The mouse's pointer moved, faded or went: left, top (2 bytes each,
    /// little-endian), its plane's alpha (0: off), its picture (0: the
    /// shell's arrow, `rp_shell::pointer::PICTURE`): once a refresh at most
    /// ([`crate::cursor::Told`]). It is off as a recording begins.
    pub const CURSOR: u8 = 27;
    /// [`CURSOR`]'s bytes.
    pub const CURSOR_BYTES: usize = 6;
    /// A piece of the packed map (`RPML`) the radar or a program shows,
    /// once a recording ([`crate::map`]): whose (latitude, longitude in
    /// thousandths, 4 bytes each, the zoom), the map's length and the
    /// piece's place in it (4 bytes each), its bytes. [`RADAR`] says which
    /// map is up; without this the video had it only while the X51v's card
    /// was on the PC (finding 31).
    pub const MAP: u8 = 28;
    /// [`MAP`]'s bytes before its piece.
    pub const MAP_HEAD: usize = 17;
    /// The contrast dial the frames from the next on are drawn through
    /// (`rp_draw::Frame::dial`, R1244): its step, then 1 for the original
    /// curve; none (empty) for the default. Only when it changed; a
    /// recording begins at the default. A frame's own list holds its
    /// colors as already dialed, but a panel's art takes the dial as the
    /// renderer draws it, so without this the glass was drawn undialed.
    pub const DIAL: u8 = 29;
    /// R827: a part of the wallpaper, for a stream (one event of all of it
    /// is more than the recorder's ring holds): how it goes ([`WALL_PACKED`]
    /// and the two after it), the part's first byte and its length (4 and 2
    /// bytes, little-endian), the part.
    pub const WALL_PART: u8 = 30;
    /// A [`WALL_PART`] of the packed file (else of the screen's planes).
    pub const WALL_PACKED: u8 = 1;
    /// The last part.
    pub const WALL_LAST: u8 = 2;
    /// The part is squeezed ([`crate::lz`], no dictionary).
    pub const WALL_SQUEEZED: u8 = 4;
}

/// The task switcher's frames in a recording ([`event::CARDS`], R479): the
/// quads the image set, to the sixteenth of a pixel, so the replay draws
/// those and knows no rule of the switcher's: 11 bytes a card a frame.
pub mod cards {
    /// App `n`'s picture is face `FACE_AT + n` (the ring's cards are the
    /// faces below).
    pub const FACE_AT: u8 = 32;
    /// Apps with a picture at most.
    pub const APPS: usize = 16;
    /// A quad's bytes.
    pub const QUAD: usize = 11;
    /// A frame's at most: the look, every app's card and the glow.
    pub const MAX: usize = 1 + (APPS + 1) * QUAD;

    /// One quad: an upright rectangle showing a picture.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Quad {
        /// The app whose picture it shows; `None`: the focus glow.
        pub app: Option<u8>,
        /// How solid it is and its light (a grey), 255 full.
        pub alpha: u8,
        /// See `alpha`.
        pub lit: u8,
        /// Left, top, right, bottom, in the 3D area's sixteenths of a pixel.
        pub at: [i16; 4],
    }

    impl Quad {
        /// Its bytes.
        #[must_use]
        pub fn bytes(&self) -> [u8; QUAD] {
            let mut b = [0; QUAD];
            b[0] = self.app.unwrap_or(u8::MAX);
            (b[1], b[2]) = (self.alpha, self.lit);
            for (to, v) in b[3..]
                .iter_mut()
                .zip(self.at.map(i16::to_le_bytes).as_flattened())
            {
                *to = *v;
            }
            b
        }

        /// It from its bytes.
        #[must_use]
        pub fn read(b: &[u8; QUAD]) -> Self {
            Self {
                app: (b[0] != u8::MAX).then_some(b[0]),
                alpha: b[1],
                lit: b[2],
                at: core::array::from_fn(|k| i16::from_le_bytes([b[3 + 2 * k], b[4 + 2 * k]])),
            }
        }
    }
}

/// A draw list's largest body ([`body`]): 256 commands of at most ~20
/// bytes and 1 KB of text.
pub const BODY: usize = 8192;
/// A picture's words squeezed a part at a time.
pub const PIC_PART: usize = 4096;
/// Fonts, images and panel arts a recording tells apart at once (each a
/// slot of [`Recorder`]'s tables; full, the one longest unused makes way:
/// R1075). Fonts were 8, fewer than Today and one app draw with: every app
/// opened sent them all again, 412 KB in one frame (today-0271 and 0272,
/// the screen still for 2.3 to 2.9 s).
pub const FONTS: usize = 48;
/// See [`FONTS`].
pub const IMAGES: usize = 64;
/// See [`FONTS`].
pub const ARTS: usize = 64;
/// The picture store's slots ([`rp_draw::pics::SLOTS`] at most).
pub const PIC_SLOTS: usize = 369;
const _: () = assert!(rp_draw::pics::SLOTS <= PIC_SLOTS);
/// [`Room::pics`]'s length: per slot the generation defined, then the
/// hash of its words.
pub const PIC_ROOM: usize = 2 * PIC_SLOTS;
/// A slot's generation marked unsure ([`Recorder::lent_back`]): the
/// picture under that key is checked by its hash when next used.
const UNSURE: u32 = 1 << 31;

/// The words' hash (MurmurHash3's 32-bit mix a word): a picture defined
/// again only if its words changed under the same key.
fn sum(words: &[u32]) -> u32 {
    let mut h = words.len() as u32;
    for &w in words {
        let k = w
            .wrapping_mul(0xcc9e_2d51)
            .rotate_left(15)
            .wrapping_mul(0x1b87_3593);
        h = (h ^ k)
            .rotate_left(13)
            .wrapping_mul(5)
            .wrapping_add(0xe654_6b64);
    }
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// The picture words a screen frame defines at most (R561: os-0009's
/// first recorded frame defined every picture the screen held, Today's
/// 2.3 MB page pictures among them, and took 6.7 s; the UI stood still).
/// Past it, the rest waits for the next frames, a picture resumed where it
/// stopped, and the screen's frames are recorded again once all they use
/// is defined: the recording starts a moment later, the screen never
/// stalls. 2 parts (8 KB squeezed, about 9 ms at 624 MHz) a frame; it was
/// 4 until 2026-12-24 (today-0271: 193 of 215 slow answers in one
/// recording over 50 ms), before [`Recorder::catch_up`] sent the rest.
pub const PIC_WORDS_A_FRAME: usize = 2 * PIC_PART / 4;

/// What a frame defines at most before the first is recorded: a quarter of
/// a recording frame's share, the rest between the frames
/// ([`Recorder::arm_on`]). At a whole share each, the first 21 frames of
/// every recording took ~22 ms of CPU more on the X51v (today-0274), beside
/// a moving sky's own work past two refreshes each.
pub const PIC_WORDS_ARMING: usize = PIC_WORDS_A_FRAME / 4;

/// The picture words [`Recorder::catch_up`] spends a pass (each counted as
/// a frame's are: 8 KB of pixels at least).
pub const PIC_WORDS_STILL: usize = 2 * PIC_PART / 4 / 8;
/// Pictures owed to frames already recorded, at most.
const OWED: usize = 32;

/// Why a recording stopped taking frames.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    /// More fonts, images or arts than its tables hold.
    TooManyStatics,
    /// A frame's body past [`BODY`].
    FrameTooBig,
}

/// Where a recording goes: told each record whole, in order.
pub trait Sink {
    /// Bytes of the recording.
    fn put(&mut self, b: &[u8]);
}

/// A [`Sink`] as an [`Out`] (records written straight into it).
struct To<'a, S: Sink + ?Sized>(&'a mut S);

impl<S: Sink + ?Sized> Out for To<'_, S> {
    fn put(&mut self, b: &[u8]) {
        self.0.put(b);
    }
}

/// The ids of what was defined, by address (statics) or key (pictures).
struct Seen<const N: usize> {
    at: [usize; N],
    /// The frame each was last used in.
    used: [u32; N],
    n: usize,
}

impl<const N: usize> Seen<N> {
    const fn new() -> Self {
        Self {
            at: [0; N],
            used: [0; N],
            n: 0,
        }
    }

    /// Its id for frame `now`, whether it is new, and whether another made
    /// way for it (the one longest unused, never one this frame uses:
    /// `None` when they all are).
    fn id(&mut self, addr: usize, now: u32) -> Option<(u16, bool, bool)> {
        let had = self.at[..self.n].iter().position(|&a| a == addr);
        let (i, gone) = match had {
            Some(i) => (i, false),
            None if self.n < N => {
                self.n += 1;
                (self.n - 1, false)
            }
            None => {
                // (by age, so the count may wrap)
                let i = (0..N).max_by_key(|&i| now.wrapping_sub(self.used[i]))?;
                if self.used[i] == now {
                    return None;
                }
                (i, true)
            }
        };
        (self.at[i], self.used[i]) = (addr, now);
        Some((i as u16, had.is_none(), gone))
    }

    fn find(&self, addr: usize) -> Option<u16> {
        self.at[..self.n]
            .iter()
            .position(|&a| a == addr)
            .map(|i| i as u16)
    }
}

/// The working memory a [`Recorder`] borrows (~33 KB in all): the image
/// lends it from its RAM pool only while recording, so a recorder costs
/// nothing of the image's own RAM when it isn't (the PC's [`Space`] owns
/// one).
pub struct Room<'a> {
    /// The last frame's body, then this one's: [`ROOM_BUF`] bytes.
    pub buf: &'a mut [u8],
    /// A squeezed frame or picture part: [`ROOM_OUT`] bytes.
    pub out: &'a mut [u8],
    /// The squeezer's hash table: [`lz::TABLE`] entries.
    pub table: &'a mut [u16],
    /// Per picture slot, the generation defined, plus one (0: none),
    /// then per slot its words' hash: [`PIC_ROOM`] entries.
    pub pics: &'a mut [u32],
}

/// [`Room::buf`]'s length.
pub const ROOM_BUF: usize = 2 * BODY;
/// [`Room::out`]'s length.
pub const ROOM_OUT: usize = BODY + BODY / 8 + 64;

/// A [`Room`] the PC owns.
#[cfg(any(feature = "alloc", test))]
pub struct Space {
    buf: alloc::vec::Vec<u8>,
    out: alloc::vec::Vec<u8>,
    table: alloc::vec::Vec<u16>,
    pics: alloc::vec::Vec<u32>,
}

#[cfg(any(feature = "alloc", test))]
impl Default for Space {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(feature = "alloc", test))]
impl Space {
    /// A room's memory.
    #[must_use]
    pub fn new() -> Self {
        Self {
            buf: alloc::vec![0; ROOM_BUF],
            out: alloc::vec![0; ROOM_OUT],
            table: alloc::vec![0; lz::TABLE],
            pics: alloc::vec![0; PIC_ROOM],
        }
    }

    /// It lent as a [`Room`].
    pub fn room(&mut self) -> Room<'_> {
        Room {
            buf: &mut self.buf,
            out: &mut self.out,
            table: &mut self.table,
            pics: &mut self.pics,
        }
    }
}

/// A recording being made: give it each frame as it is drawn
/// ([`Self::frame`]). Its big buffers are borrowed ([`Room`]); what it
/// holds itself is ~600 bytes (the tables of what it defined).
pub struct Recorder<'a> {
    fonts: Seen<FONTS>,
    images: Seen<IMAGES>,
    arts: Seen<ARTS>,
    pics: &'a mut [u32; PIC_ROOM],
    buf: &'a mut [u8; ROOM_BUF],
    last: usize,
    /// The last body recorded was a screen frame (a page band or a kept
    /// screen's compose is never one to skip a screen frame against).
    last_screen: bool,
    /// The dial as the recording has it ([`event::DIAL`]).
    dial: Option<rp_draw::DialKey>,
    table: &'a mut [u16; lz::TABLE],
    out: &'a mut [u8; ROOM_OUT],
    /// The time of the last record, ms.
    t: u64,
    stopped: Option<Stop>,
    /// Frames recorded and skipped as the same as the last.
    pub frames: u32,
    /// See [`Self::frames`].
    pub same: u32,
    /// R890, R1075: fonts, images and arts that made way for new ones, a
    /// table full (an app's fonts are its own process's, at its own
    /// addresses).
    pub cleared: u32,
    /// Frames defined for so far: when each font, image and art was last
    /// used ([`Seen::id`]).
    uses: u32,
    /// Bytes of frame records (the rest is definitions and events).
    pub frame_bytes: u64,
    /// Bytes of definitions (fonts, images, arts, pictures).
    pub def_bytes: u64,
    /// Screen frames not recorded while a font, image or art they use was
    /// still being defined ([`PIC_WORDS_A_FRAME`]).
    pub waited: u32,
    /// R890: frames recorded before a picture they use was whole (the
    /// recordings dropped up to 269 of 598 frames waiting for them: a
    /// choppy video); the player takes them from further on.
    pub early: u32,
    /// This frame uses a picture still being defined.
    ahead: bool,
    /// The picture partly defined (its key, the words sent so far).
    part: Option<(u32, usize)>,
    /// Pictures (key, sides) of frames recorded without them whole, still
    /// to send ([`Self::catch_up`]); key 0: none.
    owed: [(u32, u16, u16); OWED],
    /// Picture words this frame may still define (`usize::MAX`: no limit).
    budget: usize,
    /// R910: the picture (its place among the frame's pictures) the next
    /// frame's share begins at: where this one's ran out.
    turn: usize,
    /// The first frame recorded: until one is wholly defined within a
    /// frame's share, frames define and aren't recorded (os-0016: the
    /// first frame defined every font, image, art and picture at once,
    /// the screen frozen 4.6 s as the recording began).
    armed: bool,
    /// Frames that only defined, before the first recorded.
    pub arming: u32,
    /// R898, R899: the store, asked which rows a renewed picture changed
    /// (none: every picture sent whole).
    pub store: Option<&'static rp_draw::pics::Pics<'static>>,
    /// Pictures sent as their changed rows.
    pub rows_sent: u32,
    /// R898: pictures sent as their recipe.
    pub recipes_sent: u32,
}

/// A picture's words, for the recorder: `f` is given them (the store's
/// [`rp_draw::pics::Pics::read`]); false if the handle is stale.
pub type PicWords<'a> = &'a dyn Fn(Pic, &mut dyn FnMut(&[u32])) -> bool;

impl<'a> Recorder<'a> {
    /// A recording starting at `t` ms in `room`, made by `build` (the OS
    /// build's name), its header sent to `sink`; `None` if a part of
    /// `room` isn't its length.
    pub fn new(room: Room<'a>, build: &[u8], t: u64, sink: &mut dyn Sink) -> Option<Self> {
        let mut r = Self::idle(room)?;
        r.restart(build, t, sink);
        Some(r)
    }

    /// A recorder in `room` not recording yet ([`Self::restart`] starts
    /// one): the image makes it once and keeps it.
    pub fn idle(room: Room<'a>) -> Option<Self> {
        Some(Self {
            fonts: Seen::new(),
            images: Seen::new(),
            arts: Seen::new(),
            pics: room.pics.try_into().ok()?,
            buf: room.buf.try_into().ok()?,
            last: 0,
            last_screen: false,
            dial: None,
            table: room.table.try_into().ok()?,
            out: room.out.try_into().ok()?,
            t: 0,
            stopped: None,
            frames: 0,
            same: 0,
            cleared: 0,
            uses: 0,
            frame_bytes: 0,
            def_bytes: 0,
            waited: 0,
            early: 0,
            ahead: false,
            part: None,
            owed: [(0, 0, 0); OWED],
            budget: usize::MAX,
            turn: 0,
            armed: false,
            arming: 0,
            store: None,
            rows_sent: 0,
            recipes_sent: 0,
        })
    }

    /// A new recording starting at `t` ms: nothing defined yet, its header
    /// sent to `sink`.
    pub fn restart(&mut self, build: &[u8], t: u64, sink: &mut dyn Sink) {
        self.fonts = Seen::new();
        self.images = Seen::new();
        self.arts = Seen::new();
        // What was lent may hold anything: no picture defined yet.
        self.pics.fill(0);
        self.last = 0;
        self.last_screen = false;
        self.dial = None;
        self.armed = false;
        self.arming = 0;
        self.t = t;
        self.stopped = None;
        self.frames = 0;
        self.same = 0;
        self.frame_bytes = 0;
        self.def_bytes = 0;
        self.waited = 0;
        self.part = None;
        self.owed = [(0, 0, 0); OWED];
        sink.put(MAGIC);
        record(sink, tag::HEADER, &|o| {
            o.var(build.len() as u32);
            o.put(build);
            o.var(u32::from(body::W));
            o.var(u32::from(body::H));
        });
    }

    /// The 2700G is back from a game that had it (R570): what the
    /// recording defined of its picture memory may have been overwritten,
    /// so every picture is checked when next used: its words hashed, and
    /// defined again only if they differ from what the recording holds
    /// (R557, 2026-12-09: defining them all again was 15 pictures, 14% of
    /// the recording of 2026-12-08, the same words). Fonts, images and
    /// arts are the CPU's and stay; the file goes on.
    pub fn lent_back(&mut self) {
        for e in &mut self.pics[..PIC_SLOTS] {
            if *e != 0 {
                *e |= UNSURE;
            }
        }
        self.part = None;
        self.last_screen = false;
    }

    /// R827: a stream watched as it is made: frames go from the first on,
    /// their pictures after them ([`Self::catch_up`]), never the screen held
    /// back until all it shows is sent.
    pub const fn at_once(&mut self) {
        self.armed = true;
    }

    /// Whether pictures of frames already sent are still to send.
    #[must_use]
    pub fn owes(&self) -> bool {
        self.owed.iter().any(|o| o.0 != 0)
    }

    /// Why it stopped taking frames, if it did.
    #[must_use]
    pub const fn stopped(&self) -> Option<Stop> {
        self.stopped
    }

    /// The frame `f` drawn at `t` ms: what it uses defined first, then it
    /// (or nothing, if it is the last one again).
    pub fn frame(
        &mut self,
        t: u64,
        f: &Frame,
        hide: core::ops::Range<usize>,
        pics: PicWords<'_>,
        sink: &mut dyn Sink,
    ) {
        self.put_frame(t, f, hide, pics, sink, true);
    }

    /// A frame drawn somewhere other than the screen at `t` ms (a page's
    /// band, the kept screen: the event naming where went just before):
    /// recorded even when it is the last one again.
    pub fn frame_to(&mut self, t: u64, f: &Frame, pics: PicWords<'_>, sink: &mut dyn Sink) {
        self.put_frame(t, f, 0..0, pics, sink, false);
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn put_frame(
        &mut self,
        t: u64,
        f: &Frame,
        hide: core::ops::Range<usize>,
        pics: PicWords<'_>,
        sink: &mut dyn Sink,
        screen: bool,
    ) {
        if self.stopped.is_some() {
            return;
        }
        // A screen frame defines a share of what it uses; a frame drawn
        // elsewhere (named by the event just before it) every font, image
        // and art, and so does a frame using the renderer's layers: its op
        // is state (a capture's part fills layer B, a land makes it the
        // screen), so one dropped while waiting left every frame after it
        // wrong (an app's opening replayed as the last app's window,
        // 2026-12-06). Its pictures go by the share as any frame's
        // (today-0271, the fps slowdowns: the frames that close a window
        // over Today sent every picture of Today's at once, 2.5 MB
        // squeezed, and the screen stood still 2.9 and 2.4 s): the replay
        // reads ahead for them (R890), and the still moments after send
        // the rest ([`Self::catch_up`]).
        let layers = f.cmds().any(|c| matches!(c, Cmd::Layers { .. }));
        // Before the first frame recorded, every frame's share (a frame not
        // recorded yet carries no state to lose).
        self.budget = if !self.armed && !layers {
            PIC_WORDS_ARMING
        } else if !layers && screen {
            PIC_WORDS_A_FRAME
        } else {
            usize::MAX
        };
        self.ahead = false;
        // R890, R1075: a table full gives the place longest unused to the
        // newcomer; the player takes an id defined again as the new one.
        // Only a frame using more than a table holds at once stops the
        // recording.
        let got = self.define(f, &hide, pics, sink);
        match got {
            Err(s) => {
                self.stopped = Some(s);
                return;
            }
            Ok(false) if !self.armed => {
                self.arming += 1;
                return;
            }
            Ok(false) => {
                self.waited += 1;
                return;
            }
            Ok(true) => self.armed = true,
        }
        let ids = Ids {
            fonts: &self.fonts,
            images: &self.images,
            arts: &self.arts,
        };
        let (last, rest) = self.buf.split_at_mut(BODY);
        let mut w = Writer::new(&mut rest[..]);
        body::put(f, &hide, &ids, &mut w);
        if w.full() {
            self.stopped = Some(Stop::FrameTooBig);
            return;
        }
        let n = w.len();
        let again = screen && self.last_screen && f.dial() == self.dial;
        self.last_screen = screen;
        if again && n == self.last && last[..n] == rest[..n] && self.frames > 0 {
            self.same += 1;
            return;
        }
        if f.dial() != self.dial {
            self.dial = f.dial();
            let key = f.dial().map(|(step, original)| [step, u8::from(original)]);
            self.event(t, event::DIAL, key.as_ref().map_or(&[], |k| &k[..]), sink);
        }
        self.early += u32::from(self.ahead);
        // The body after the last's, squeezed against it.
        self.buf.copy_within(BODY..BODY + n, self.last);
        let all = &self.buf[..self.last + n];
        let mut o = Writer::new(&mut self.out[..]);
        lz::compress(all, self.last, self.table, &mut o);
        let squeezed = o.len();
        let dt = t.saturating_sub(self.t);
        self.t = t;
        let out = &self.out[..squeezed];
        let wrote = record(sink, tag::FRAME, &|o| {
            o.var(dt.min(u64::from(u32::MAX)) as u32);
            o.var(n as u32);
            o.put(out);
        });
        self.frame_bytes += wrote as u64;
        self.frames += 1;
        // This body is the next one's dictionary.
        self.buf.copy_within(self.last..self.last + n, 0);
        self.last = n;
    }

    /// Something not in a frame ([`event`]) at `t` ms.
    pub fn event(&mut self, t: u64, kind: u8, data: &[u8], sink: &mut dyn Sink) {
        let dt = t.saturating_sub(self.t);
        self.t = t;
        record(sink, tag::EVENT, &|o| {
            o.var(dt.min(u64::from(u32::MAX)) as u32);
            o.u8(kind);
            o.put(data);
        });
    }

    /// An event whose bytes are `head` then `data` (R898: the rain's
    /// frame, its number and its file, with no copy made).
    pub fn event_with(&mut self, t: u64, kind: u8, head: &[u8], data: &[u8], sink: &mut dyn Sink) {
        let dt = t.saturating_sub(self.t);
        self.t = t;
        record(sink, tag::EVENT, &|o| {
            o.var(dt.min(u64::from(u32::MAX)) as u32);
            o.u8(kind);
            o.put(head);
            o.put(data);
        });
    }

    /// An event whose bytes are `head` then `raw` squeezed ([`lz`], no
    /// dictionary; `raw` at most [`PIC_PART`] bytes, more is cut): a held
    /// face's part ([`event::FACE_PART`]).
    pub fn event_squeezed(
        &mut self,
        t: u64,
        kind: u8,
        head: &[u8],
        raw: &[u8],
        sink: &mut dyn Sink,
    ) {
        let raw = &raw[..raw.len().min(PIC_PART)];
        let mut o = Writer::new(&mut self.out[..]);
        lz::compress(raw, 0, self.table, &mut o);
        let n = o.len();
        let dt = t.saturating_sub(self.t);
        self.t = t;
        let squeezed = &self.out[..n];
        self.def_bytes += record(sink, tag::EVENT, &|o| {
            o.var(dt.min(u64::from(u32::MAX)) as u32);
            o.u8(kind);
            o.put(head);
            o.put(squeezed);
        }) as u64;
    }

    /// The end, at `t` ms.
    pub fn end(&mut self, t: u64, sink: &mut dyn Sink) {
        let dt = t.saturating_sub(self.t);
        record(sink, tag::END, &|o| {
            o.var(dt.min(u64::from(u32::MAX)) as u32)
        });
    }

    /// Every font, image, art and picture `f` uses that the recording
    /// hasn't defined yet, defined; `Ok(false)` when this frame's share of
    /// picture words ran out first (the rest next frame).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn define(
        &mut self,
        f: &Frame,
        hide: &core::ops::Range<usize>,
        pics: PicWords<'_>,
        sink: &mut dyn Sink,
    ) -> Result<bool, Stop> {
        let mut whole = true;
        self.uses = self.uses.wrapping_add(1);
        for (_, c) in f.cmds().enumerate().filter(|(i, _)| !hide.contains(i)) {
            // A font, image or art not defined yet waits for a frame with
            // share left, and is charged to the share as a picture is.
            let known = match *c {
                Cmd::Text { font, .. } => Some(
                    self.fonts
                        .find(core::ptr::from_ref(font) as usize)
                        .is_some(),
                ),
                Cmd::Image { img, .. } => Some(
                    self.images
                        .find(core::ptr::from_ref(img) as usize)
                        .is_some(),
                ),
                Cmd::Panel { art, .. } => {
                    Some(self.arts.find(core::ptr::from_ref(art) as usize).is_some())
                }
                _ => None,
            };
            if known == Some(false) && self.budget == 0 {
                whole = false;
                continue;
            }
            let before = self.def_bytes;
            match *c {
                Cmd::Text { font, .. } => self.font(font, sink)?,
                Cmd::Image { img, .. } => {
                    self.image(img, sink)?;
                }
                Cmd::Panel { art, .. } => self.art(art, sink)?,
                _ => {}
            }
            if known == Some(false) {
                let words = usize::try_from((self.def_bytes - before) / 4).unwrap_or(usize::MAX);
                self.budget = self.budget.saturating_sub(words);
            }
        }
        // R910 (2026-12-19, recording 204114: Now Playing's case and
        // needle never drawn, the Albums flow's middle cover missing): the
        // pictures took the share in drawing order, so one renewed every
        // frame (the spinning disc, the flow's slices) took all of it each
        // frame and those drawn after it never began. They take turns:
        // each frame's share begins where the last one's ran out
        let keys = || {
            f.cmds()
                .enumerate()
                .filter(|(i, _)| !hide.contains(i))
                .filter_map(|(_, c)| match *c {
                    Cmd::Pic { pic, .. } | Cmd::Cover { pic, .. } | Cmd::Pic16 { pic, .. } => {
                        Some(pic)
                    }
                    _ => None,
                })
        };
        if self.armed {
            self.budget = self.budget.min(PIC_WORDS_A_FRAME);
        }
        let n = keys().count();
        if n > 0 {
            // a picture half sent and still on screen goes on first; one
            // gone (the spinning disc renewed under a new key) gives its
            // turn to the picture after it
            let start = self
                .part
                .and_then(|(k, _)| keys().position(|p| p.key() == k))
                .unwrap_or(self.turn % n);
            let mut next = None;
            for (k, pic) in keys().skip(start).chain(keys().take(start)).enumerate() {
                let had = self.budget;
                // R890: once recording, a frame never waits for its
                // pictures: the player reads the file ahead for one still
                // on its way (a key is one picture's words)
                let got = self.pic(pic, pics, sink);
                if self.armed {
                    self.ahead |= !got;
                    if !got {
                        self.owe(pic);
                    }
                } else {
                    whole &= got;
                    if !got {
                        self.owe(pic);
                    }
                }
                if !got && had > 0 && self.budget == 0 && next.is_none() {
                    next = Some((start + k + 1) % n);
                }
            }
            if let Some(t) = next {
                self.turn = t;
            }
        }
        Ok(whole)
    }

    /// `pic` to be sent whole later ([`Self::catch_up`]).
    fn owe(&mut self, pic: Pic) {
        let key = pic.key();
        if self.owed.iter().any(|o| o.0 == key) {
            return;
        }
        if let Some(o) = self.owed.iter_mut().find(|o| o.0 == 0) {
            *o = (key, pic.w, pic.h);
        }
    }

    /// While the screen is still: a small part of the pictures the frames
    /// recorded so far still lack ([`PIC_WORDS_STILL`]). Whether more are
    /// owed. Without it a picture only partly sent when the screen came to
    /// rest was never finished, and the replay drew without it.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn catch_up(&mut self, pics: PicWords<'_>, sink: &mut dyn Sink) -> bool {
        self.armed && self.send_owed(pics, sink)
    }

    /// Frames are defining before the first is recorded.
    #[must_use]
    pub const fn is_arming(&self) -> bool {
        !self.armed && self.arming > 0
    }

    /// Between the frames before the first recorded: a small part of the
    /// pictures the last of them lacked, as [`Self::catch_up`]'s. Whether
    /// more are owed; once none is, the next frame drawn is the first
    /// recorded.
    pub fn arm_on(&mut self, pics: PicWords<'_>, sink: &mut dyn Sink) -> bool {
        self.is_arming() && self.send_owed(pics, sink)
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn send_owed(&mut self, pics: PicWords<'_>, sink: &mut dyn Sink) -> bool {
        if self.stopped.is_some() {
            return false;
        }
        self.budget = PIC_WORDS_STILL;
        // the one partly sent goes on first (another begun loses its place)
        if let Some((k, _)) = self.part
            && let Some(i) = self.owed.iter().position(|o| o.0 == k)
        {
            self.owed.swap(0, i);
        }
        for i in 0..OWED {
            let (key, w, h) = self.owed[i];
            if key == 0 {
                continue;
            }
            if self.budget == 0 {
                return true;
            }
            if self.pic(Pic::of_key(key, w, h), pics, sink) {
                self.owed[i].0 = 0;
            }
        }
        self.owed.iter().any(|o| o.0 != 0)
    }

    fn font(&mut self, font: &'static Font, sink: &mut dyn Sink) -> Result<(), Stop> {
        let (id, new, gone) = self
            .fonts
            .id(core::ptr::from_ref(font) as usize, self.uses)
            .ok_or(Stop::TooManyStatics)?;
        self.cleared += u32::from(gone);
        if new {
            self.def_bytes += record(sink, tag::FONT, &|o| {
                o.var(u32::from(id));
                body::put_font(font, o);
            }) as u64;
        }
        Ok(())
    }

    fn image(&mut self, img: &'static Image, sink: &mut dyn Sink) -> Result<u16, Stop> {
        let (id, new, gone) = self
            .images
            .id(core::ptr::from_ref(img) as usize, self.uses)
            .ok_or(Stop::TooManyStatics)?;
        self.cleared += u32::from(gone);
        if new {
            self.def_bytes += record(sink, tag::IMAGE, &|o| {
                o.var(u32::from(id));
                body::put_image(img, o);
            }) as u64;
        }
        Ok(id)
    }

    fn art(&mut self, art: &'static PanelArt, sink: &mut dyn Sink) -> Result<(), Stop> {
        let (id, new, gone) = self
            .arts
            .id(core::ptr::from_ref(art) as usize, self.uses)
            .ok_or(Stop::TooManyStatics)?;
        self.cleared += u32::from(gone);
        if !new {
            return Ok(());
        }
        // Its corners first.
        let mut corners = [0u16; 4];
        for (c, img) in corners.iter_mut().zip(art.corners) {
            *c = self.image(img, sink)?;
        }
        self.def_bytes += record(sink, tag::ART, &|o| {
            o.var(u32::from(id));
            body::put_art(art, &corners, o);
        }) as u64;
        Ok(())
    }

    /// A picture by its key, its words in parts squeezed, as far as the
    /// frame's share goes; true once it is wholly defined.
    fn pic(&mut self, pic: Pic, pics: PicWords<'_>, sink: &mut dyn Sink) -> bool {
        let key = pic.key();
        // R906 (Notes' sketches "kept dissapearing in screen recording"):
        // renewed since the frame named it (Notes' ink, its own process),
        // the newest version's words under the frame's key, as the X51v
        // draws it (`rp_draw::pics::Pics::newest`)
        let pic = self.store.and_then(|s| s.newest(pic)).unwrap_or(pic);
        let slot = (key >> 16) as usize % PIC_SLOTS;
        let era = (key & 0xFFFF) + 1;
        if self.pics[slot] == era {
            return true;
        }
        if self.pics[slot] == era | UNSURE {
            // Back from a game: the same words need nothing sent.
            let was = self.pics[PIC_SLOTS + slot];
            let mut same = false;
            let ok = pics(pic, &mut |words: &[u32]| same = sum(words) == was);
            if !ok {
                return true;
            }
            if same {
                self.pics[slot] = era;
                return true;
            }
            self.pics[slot] = 0;
        }
        // R898: made by a recipe the replay knows: its few words
        if let Some((a, b, c)) = self.store.and_then(|s| s.recipe_of(pic)) {
            return self.recipe(pic, key, (a, b, c), pics, sink);
        }
        if self.budget == 0 {
            return false;
        }
        // R898, R899: renewed from the version the recording has whole,
        // only its changed rows
        if self.part.is_none_or(|(k, _)| k != key)
            && let Some((b, y0, y1)) = self.store.and_then(|s| s.delta(pic))
            && self.pics[slot] == u32::from(b) + 1
        {
            return self.rows(pic, key, b, (y0, y1), pics, sink);
        }
        // Resumed where it stopped (a picture gone since is begun again
        // under its new key: the player keeps parts by key).
        let from = match self.part {
            Some((k, done)) if k == key => done,
            _ => 0,
        };
        // The frame body's half of the buffer is free while defining.
        let (table, out) = (&mut *self.table, &mut *self.out);
        let raw = &mut self.buf[BODY..BODY + PIC_PART];
        let budget = &mut self.budget;
        let mut bytes = 0usize;
        let mut sent_head = from > 0;
        let mut upto = from;
        let mut total = 0usize;
        let mut hash = 0u32;
        let ok = pics(pic, &mut |words: &[u32]| {
            total = words.len();
            if from == 0 {
                bytes += record(sink, tag::PIC, &|o| {
                    o.u32(key);
                    o.var(u32::from(pic.w));
                    o.var(u32::from(pic.h));
                    o.var(words.len() as u32);
                });
                sent_head = true;
            }
            let rest = words.get(from..).unwrap_or(&[]);
            for part in rest.chunks(PIC_PART / 4) {
                if *budget == 0 {
                    break;
                }
                upto += part.len();
                for (b, w) in raw.as_chunks_mut::<4>().0.iter_mut().zip(part) {
                    *b = w.to_le_bytes();
                }
                let raw = &raw[..part.len() * 4];
                let mut o = Writer::new(&mut out[..]);
                lz::compress(raw, 0, table, &mut o);
                let n = o.len();
                // R906 (2026-12-19: in Notes): the share charged by what
                // goes to the card, the squeezed words, not the raw ones;
                // a sixteenth of the raw at least, to hold the CPU's
                // squeezing to 16x the share a frame. A note's ink layer
                // (79 KB, mostly empty, renewed at every stroke) went at
                // 16 KB a frame and was renewed before it was whole, every
                // time; squeezed it goes whole in the frame it was drawn
                *budget = budget.saturating_sub((n / 4).max(part.len() / 16).max(1));
                let squeezed = &out[..n];
                bytes += record(sink, tag::PIC_DATA, &|o| {
                    o.u32(key);
                    o.var(part.len() as u32);
                    o.put(squeezed);
                });
            }
            if upto >= total {
                hash = sum(words);
            }
        });
        self.def_bytes += bytes as u64;
        if ok && sent_head && upto >= total {
            self.pics[slot] = era;
            self.pics[PIC_SLOTS + slot] = hash;
            self.part = None;
            return true;
        }
        if ok && sent_head {
            self.part = Some((key, upto));
            return false;
        }
        // A stale handle: nothing to wait for.
        self.part = None;
        true
    }

    /// `pic` (`key`) sent as its recipe ([`tag::PIC_RECIPE`]); a sleeve's
    /// cover first (false while it is still going).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn recipe(
        &mut self,
        pic: Pic,
        key: u32,
        (a, b, c): (u32, u32, u32),
        pics: PicWords<'_>,
        sink: &mut dyn Sink,
    ) -> bool {
        // (a sleeve's or a turning label's cover first, R926)
        let cover = rp_draw::sleeve::of_recipe(a)
            .map(|(.., n)| n)
            .or_else(|| rp_draw::turn::of_recipe(a).map(|(_, n)| n));
        if let Some(n) = cover
            && n != 0
            && !self.pic(Pic::of_key(b, n / 2, n), pics, sink)
        {
            return false;
        }
        let slot = (key >> 16) as usize % PIC_SLOTS;
        self.def_bytes += record(sink, tag::PIC_RECIPE, &|o| {
            o.u32(key);
            o.var(u32::from(pic.w));
            o.var(u32::from(pic.h));
            o.u32(a);
            o.u32(b);
            o.u32(c);
        }) as u64;
        self.pics[slot] = (key & 0xFFFF) + 1;
        // (no words summed: back from a game it is sent again)
        self.pics[PIC_SLOTS + slot] = 0;
        self.recipes_sent += 1;
        true
    }

    /// `pic` (`key`) sent as rows `y0` to `y1` against the version `base`
    /// of its slot the recording has whole ([`tag::PIC_ROWS`]).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn rows(
        &mut self,
        pic: Pic,
        key: u32,
        base: u16,
        (y0, y1): (u16, u16),
        pics: PicWords<'_>,
        sink: &mut dyn Sink,
    ) -> bool {
        let slot = (key >> 16) as usize % PIC_SLOTS;
        let base_key = (key & !0xFFFF) | u32::from(base);
        let w = usize::from(pic.w).max(1);
        let (first, rows) = if y0 > y1 {
            (0, 0)
        } else {
            let y0 = usize::from(y0).min(usize::from(pic.h));
            (y0, (usize::from(y1) + 1).min(usize::from(pic.h)) - y0)
        };
        let per = (PIC_PART / 4 / w).max(1);
        let (table, out) = (&mut *self.table, &mut *self.out);
        let raw = &mut self.buf[BODY..BODY + PIC_PART];
        let budget = &mut self.budget;
        let (mut bytes, mut hash) = (0usize, 0u32);
        let ok = pics(pic, &mut |words: &[u32]| {
            hash = sum(words);
            let mut r = 0;
            loop {
                let n = per.min(rows - r);
                let at = first + r;
                let part = words.get(at * w..(at + n) * w).unwrap_or(&[]);
                *budget = budget.saturating_sub(part.len());
                for (b, x) in raw.as_chunks_mut::<4>().0.iter_mut().zip(part) {
                    *b = x.to_le_bytes();
                }
                let mut o = Writer::new(&mut out[..]);
                lz::compress(&raw[..part.len() * 4], 0, table, &mut o);
                let len = o.len();
                let squeezed = &out[..len];
                r += n;
                let last = r >= rows;
                bytes += record(sink, tag::PIC_ROWS, &|o| {
                    o.u32(key);
                    o.u32(base_key);
                    o.var(at as u32);
                    o.var(n as u32);
                    o.u8(u8::from(last));
                    o.put(squeezed);
                });
                if last {
                    break;
                }
            }
        });
        self.def_bytes += bytes as u64;
        if ok {
            self.pics[slot] = (key & 0xFFFF) + 1;
            self.pics[PIC_SLOTS + slot] = hash;
            self.rows_sent += 1;
        }
        true
    }
}

/// The ids [`body::put`] names fonts, images and arts by.
pub struct Ids<'a> {
    fonts: &'a Seen<FONTS>,
    images: &'a Seen<IMAGES>,
    arts: &'a Seen<ARTS>,
}

impl Ids<'_> {
    fn font(&self, f: &'static Font) -> u16 {
        self.fonts
            .find(core::ptr::from_ref(f) as usize)
            .unwrap_or(u16::MAX)
    }
    fn image(&self, i: &'static Image) -> u16 {
        self.images
            .find(core::ptr::from_ref(i) as usize)
            .unwrap_or(u16::MAX)
    }
    fn art(&self, a: &'static PanelArt) -> u16 {
        self.arts
            .find(core::ptr::from_ref(a) as usize)
            .unwrap_or(u16::MAX)
    }
}

/// One record into `sink`: its tag, its payload's length, the payload
/// `put` writes (written twice: counted, then sent). Its whole size.
fn record(sink: &mut (impl Sink + ?Sized), tag: u8, put: &dyn Fn(&mut dyn Out)) -> usize {
    let mut c = Count::default();
    put(&mut c);
    let mut head = [0u8; 6];
    let mut w = Writer::new(&mut head);
    w.u8(tag);
    w.var(c.0 as u32);
    let h = w.len();
    sink.put(&head[..h]);
    put(&mut To(sink));
    h + c.0
}

#[cfg(test)]
mod tests;
