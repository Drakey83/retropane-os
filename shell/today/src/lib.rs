//! Test image (ADR-0021): the shell's Today screen on the X51v.
//!
//! Drawn by the 2700G's 2D engine (ADR-0023, option B: `rp-mbx-render`):
//! the wallpaper, converted once to XRGB8888 in 2700G memory, is copied
//! under each changed rectangle and `rp-shell`'s frame drawn over it into
//! one of two opaque 32 bpp pictures, then the screen flips to it. The CPU
//! only describes frames. ([`show`], the earlier set-up: wallpaper in the
//! video plane under the CPU renderer's ARGB4444 layer, stays as the
//! reference the GPU path is tested against.) Touch and the D-pad drive
//! the shell; Home goes to Today; the Start menu's "Back to loader"
//! returns.
//!
//! Tickless: between events the CPU sleeps until the pen or a button
//! interrupts, or an alarm (the pen sampled every 5 ms while it is down, a
//! held key's repeat, the next minute for the clock, a notice's end).
//!
//! **The 50 ms promise, measured** (design brief): every pen-down and
//! pen-up that changes the screen is timed from the moment it is read to
//! the end of the flush that shows it; the run log gets the count, median
//! and worst. On the glass it shows at the next refresh after the flush
//! (at most one more frame; the vsync wait isn't known yet, docs/hw/2700g.md).
//!
//! The clock starts from the build machine's local time (no RTC driver
//! yet). Uses 2700G memory from 6 MiB up and the scratch region; every
//! display register it changes is put back before it returns.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
// The card files' code (`kept`, `cardfiles`) built for size where its
// generics land, as rp-fat's (R208, ADR-0005 rule 8).
#![feature(optimize_attribute)]

/// The picture store's slots (side, count): the shell's sizes
/// (`rp_shell::Size`), as many of each as the screens show at once
/// plus a spare, so a pick replaces a picture with no gap (the sheet's
/// 250 x2, 66 x8, 40 x16; Hourly's 160 x6, not x2: every hour's card
/// picture is kept, so a pick never waits on a decode, P1).
/// The big pictures are fitted inside 250 x 176 (the hero's box), so
/// their slots are that, not square (-148 KB). Hourly's graph is one
/// picture of its own (its line and band, painted once a forecast).
/// One list for the image and for the PC's model of it (2026-11-14: the
/// model's store had 22 big slots where the X51v has 2, so an app that ran
/// the device out of slots passed every check).
/// How many of [`PIC_CLASSES`] are the shell's own (the rest are the app
/// programs', behind the store's wall: `rp_draw::pics::Pics::wall`).
pub const SHELL_PIC_CLASSES: usize = 8;

/// The weather conditions a pack holds a picture of (`Shell::wanted`
/// asks at most one picture a size of each).
const CONDITIONS: u8 = 22;

/// The picture store's classes (see above).
pub const PIC_CLASSES: [(u16, u16, u8); SHELL_PIC_CLASSES + rp_app::kit::PIC_CLASSES.len()] = {
    // (The app programs' marks, avatars and covers are the kit's whole list,
    // whatever it holds: a size added there is here.)
    let mut all = [(0, 0, 0); SHELL_PIC_CLASSES + rp_app::kit::PIC_CLASSES.len()];
    let mut i = 0;
    while i < all.len() {
        all[i] = if i < SHELL_PIC_CLASSES {
            OWN_PIC_CLASSES[i]
        } else {
            rp_app::kit::PIC_CLASSES[i - SHELL_PIC_CLASSES]
        };
        i += 1;
    }
    all
};

/// The shell's own sizes.
const OWN_PIC_CLASSES: [(u16, u16, u8); SHELL_PIC_CLASSES] = [
    // Each class holds the most its screens can ask for at once (R467:
    // the hours' seventh condition took the hero's spare slot, the
    // smallest free one that fit, and the sky test's big picture had none:
    // gone on the X51v, run today-0012): the hero's two (the forecast's
    // and the sky test's), every condition once for the hours and rows,
    // the five forecast cards.
    (rp_shell::Size::Hero.side(), rp_shell::HERO_PIC_H, 2),
    (
        rp_shell::Size::Mid.side(),
        rp_shell::Size::Mid.side(),
        CONDITIONS,
    ),
    (rp_shell::Size::Card.side(), rp_shell::Size::Card.side(), 8),
    (
        rp_shell::Size::Row.side(),
        rp_shell::Size::Row.side(),
        CONDITIONS,
    ),
    (
        rp_shell::weather_app::GRAPH_PIC.0,
        rp_shell::weather_app::GRAPH_PIC.1,
        1,
    ),
    // The open chart's line, its own picture (Hourly's left be).
    (
        rp_shell::chart::CHART_PIC.0,
        rp_shell::chart::CHART_PIC.1,
        1,
    ),
    // The standby face's sky glyph, its own (64 KB): the pack fills every
    // hour's slot, one per condition, so a glyph taking a spare there found
    // none and the face showed no sky (2026-12-11).
    (rp_shell::STANDBY_GLYPH, rp_shell::STANDBY_GLYPH, 1),
    // A drifting cloud's last pixels at each side of the weather card, its
    // shade and its light (3.9 KB the six).
    (
        rp_shell::sky::EDGE_PIC.0,
        rp_shell::sky::EDGE_PIC.1,
        rp_shell::sky::EDGES as u8,
    ),
];
// Every slot asked for is made (past `SLOTS` the store leaves the rest out
// in silence).
const _: () = assert!({
    let mut n = 0;
    let mut i = 0;
    while i < PIC_CLASSES.len() {
        n += PIC_CLASSES[i].2 as usize;
        i += 1;
    }
    n <= rp_draw::pics::SLOTS
});

pub mod again;
pub mod ahead;
pub mod askcache;
// The music player, its own crate (R787a): its modules by their old names.
pub use rp_player::{
    cardfiles, cardread, coverart, gamesigns, live, music, programs, queue, sent, songcache, stream,
};
pub mod btswitch;
pub mod bustiming;
pub mod cardback;
pub mod cardproof;
pub mod claimed;
pub mod clock;
pub mod fonts;
pub mod ontime;
pub mod savings;

// Every shipped font within the engine's glyph tables: a font longer than
// `rp_mbx_render::GLYPHS` is refused by the GPU renderer and its text drawn
// by nothing (BIG grew to 133 for the calculator's point, comma and minus,
// R399; the GPU check caught Today's big text gone).
const _: () = {
    let fonts = [
        &fonts::UI,
        &fonts::LABEL,
        &fonts::BIG,
        &fonts::NUM,
        &fonts::TITLE,
    ];
    let mut k = 0;
    while k < fonts.len() {
        assert!(fonts[k].glyphs.len() <= rp_mbx_render::GLYPHS);
        k += 1;
    }
};
pub mod colors8;
pub mod dayload;
pub mod draws;
pub mod facecard;
pub mod fcard;
pub mod filedoor;
pub mod fileedit;
pub mod gameicon;
pub mod globe;
pub mod installs;
pub mod kept;
pub mod keytrack;
pub mod lift;
pub mod link;
pub mod listram;
pub mod logpace;
pub mod look;
pub mod lyricload;
pub mod naps;
pub mod oldfiles;
pub mod oldsaves;
pub mod organiser;
/// Pages' own movements.
pub mod own;
pub mod ownwall;
pub mod penstat;
pub mod pentrack;
pub mod program;
pub mod rain;
pub mod rec;
pub mod replay;
pub mod roll;
pub mod sectors;
pub mod snap;
pub mod streetload;
pub mod swapfile;
pub mod syscard;
pub mod trail;
pub mod units;

use rp_draw::Image;
use rp_draw::pics::{Pic, Pics};
pub use rp_shell::{Size, Wanted};

/// Printed in the run log once the Today screen is up.
pub const MARKER: &str = "RETROPANE-TODAY-UP";

/// The local time the image starts its clock from: the build machine's
/// (there is no RTC driver yet; the image and the PC's checks read the same
/// build's).
#[must_use]
pub fn build_time() -> rp_shell::Time {
    let (utc, off) = build_minutes();
    clock::time_at(utc + i64::from(off))
}

/// The build machine's UTC minutes and offset (the emulator's card carries
/// them as its time file, R182, so its screens match the PC's references).
#[must_use]
pub fn build_minutes() -> (i64, i32) {
    let utc: i64 = env!("RP_TODAY_UTC_MIN").parse().unwrap_or(0);
    let off: i32 = env!("RP_TODAY_OFFSET_MIN").parse().unwrap_or(0);
    (utc, off)
}

/// The shell's fonts, as generated.
#[must_use]
pub fn shell_fonts() -> rp_shell::Fonts {
    rp_shell::Fonts {
        ui: &fonts::UI,
        label: &fonts::LABEL,
        big: &fonts::BIG,
        num: &fonts::NUM,
        title: &fonts::TITLE,
    }
}

/// Undoes the build's 4-byte Paeth filter (each channel against its own
/// left, up and up-left) in place: `px` is `w` x `h` pixels of 4 bytes.
fn unpaeth4(px: &mut [u8], w: usize, h: usize) {
    unpaeth4_rows(px, w, h, 0..h);
}

/// [`unpaeth4`]'s rows `rows`, those above them done already.
fn unpaeth4_rows(px: &mut [u8], w: usize, h: usize, rows: core::ops::Range<usize>) {
    // The first row and each row's first pixel have no up-left: Paeth is
    // plainly the left, or the up (so the loop over the rest has no edge
    // tests: R178, the Paeth undo was ~1/4 of an icon's making).
    let stride = w * 4;
    if w == 0 || px.len() < stride * h {
        return;
    }
    if rows.start == 0 {
        for x in 4..stride {
            px[x] = px[x].wrapping_add(px[x - 4]);
        }
    }
    for y in rows.start.max(1)..rows.end.min(h) {
        let (done, rest) = px.split_at_mut(y * stride);
        let up = &done[(y - 1) * stride..];
        let row = &mut rest[..stride];
        for x in 0..4 {
            row[x] = row[x].wrapping_add(up[x]);
        }
        for x in 4..stride {
            row[x] = row[x].wrapping_add(rp_inflate::paeth(row[x - 4], up[x], up[x - 4]));
        }
    }
}

/// `img` copied into a new picture in `pics` (`None` when no slot takes it).
pub fn store_copy(img: &Image, pics: &Pics) -> Option<Pic> {
    let pic = pics.alloc(img.w, img.h)?;
    if pics.write(pic, |px| px.copy_from_slice(img.px)) {
        Some(pic)
    } else {
        pics.free(pic);
        None
    }
}

/// What a [`Keeper::step`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kept {
    /// Every wanted picture is in, from the pack shown.
    Idle,
    /// A picture no screen shows was given back.
    Freed(Size, usize),
    /// A wanted picture was made (pack id less one).
    Made(Size, usize),
    /// A wanted picture couldn't be made (the pack lacks it, or no slot):
    /// not tried again until the pack changes.
    Missing(Size, usize),
    /// A wanted picture is part way made ([`Made::Later`]).
    Later,
}

/// What came of making a picture ([`Maker::make_part`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Made {
    /// Made.
    Pic(Pic),
    /// Not to be had.
    None,
    /// Part way: asked again, it goes on from there.
    Later,
}

impl From<Option<Pic>> for Made {
    fn from(p: Option<Pic>) -> Self {
        p.map_or(Self::None, Self::Pic)
    }
}

/// Keeps the store holding exactly the pictures the shell's screens show
/// (`Shell::wanted`), from the pack chosen: one picture a step, so the
/// image works it in idle moments (P1, P2: docs/design/principles.md). A
/// picture from the pack shown before stays until its replacement is in
/// (a pick never leaves a gap while a slot is spare).
pub struct Keeper {
    /// Per size and condition: the pack its picture was made from (or
    /// tried, and missing), plus one; 0 nothing.
    from: [[u8; 22]; 4],
}

impl Default for Keeper {
    fn default() -> Self {
        Self::new()
    }
}

impl Keeper {
    /// Nothing kept yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { from: [[0; 22]; 4] }
    }

    /// Every kept picture made again (the contrast dial moved, R629): each
    /// stays on the screen until its new one replaces it, so nothing pops
    /// out while they are remade.
    pub fn remake(&mut self) {
        for f in self.from.iter_mut().flatten() {
            if *f != 0 {
                *f = u8::MAX;
            }
        }
    }

    /// One step: gives back a picture no screen shows, else makes one
    /// that is wanted from `pack` with `make` (which puts it in `pics`, or
    /// says it is part way: the same one asked for at the next step).
    pub fn step<M: Into<Made>>(
        &mut self,
        shell: &mut rp_shell::Shell,
        pics: &Pics,
        pack: u8,
        mut make: impl FnMut(Size, usize, &Pics) -> M,
    ) -> Kept {
        let want = shell.wanted();
        let tag = pack.saturating_add(1);
        for (z, size) in Size::ALL.into_iter().enumerate() {
            for (i, from) in self.from[z].iter_mut().enumerate() {
                if !want.has(size, i) && *from != 0 {
                    if let Some(p) = shell.pic(size, i) {
                        pics.free(p);
                        shell.set_pic(size, i, None);
                    }
                    *from = 0;
                    return Kept::Freed(size, i);
                }
            }
        }
        // The Today screen's pictures first (its big one and the forecast
        // cards: 2026-10-31, a decode at size is ~70 ms on the X51v), then
        // the Weather app's; within each, a condition at a time (the maker
        // decodes its big picture once for all its sizes), the hero's
        // first.
        let first = (0..22).find(|&i| want.has(Size::Hero, i)).unwrap_or(0);
        for sizes in [[Size::Hero, Size::Card], [Size::Mid, Size::Row]] {
            for i in core::iter::once(first).chain((0..22).filter(|&i| i != first)) {
                for size in sizes {
                    let z = Size::ALL.iter().position(|&s| s == size).unwrap_or(0);
                    if !want.has(size, i) || self.from[z][i] == tag {
                        continue;
                    }
                    let old = shell.pic(size, i);
                    let mut got = make(size, i, pics).into();
                    if got == Made::None
                        && let Some(o) = old
                    {
                        // No spare slot: the old one goes first.
                        pics.free(o);
                        shell.set_pic(size, i, None);
                        got = make(size, i, pics).into();
                    }
                    let new = match got {
                        Made::Pic(p) => Some(p),
                        Made::None => None,
                        Made::Later => return Kept::Later,
                    };
                    if let Some(o) = old
                        && Some(o) != new
                    {
                        pics.free(o);
                    }
                    shell.set_pic(size, i, new);
                    self.from[z][i] = tag;
                    return if new.is_some() {
                        Kept::Made(size, i)
                    } else {
                        Kept::Missing(size, i)
                    };
                }
            }
        }
        Kept::Idle
    }
}

/// An icon pack (put on the card by `cargo xtask load`, `RPIC<n>`):
/// `RPIK`, version 2, the count, two bytes 0, the words its pictures take
/// (little-endian), then per picture its kind (0 big; the earlier packs'
/// 1 card, 2 row, 3 mid are skipped), pack id, width and height, and its
/// stream's length (all little-endian), then each picture's own zlib
/// stream (its Paeth-filtered bytes). Option C (docs/design/weather-
/// rule0.md): a pack holds only its big (250 px) pictures and the image
/// reads one picture's stream by its offset ([`PackIndex`]) and makes the
/// sizes the screens show from it ([`Maker`]). Version 1 was one stream
/// for the whole pack (1.3 s to unpack on the X51v).
pub const PACK_MAGIC: &[u8; 4] = b"RPIK";
/// A card file's part (`<stem>A.PAK`, `B`,...: the files are put on the
/// card in parts of this size, the last shorter; the image finds a byte's
/// part by its offset). The loader receives a file into its image area
/// less 64 KiB it keeps as scratch (886,784 bytes for the payload, name
/// included; a 900,000-byte part was refused "too big", 2026-10-31).
pub const PACK_PART: usize = 800_000;
/// The pack format's version.
pub const PACK_VERSION: u8 = 2;
/// The most pictures a pack's table holds (22 conditions at four sizes).
pub const PACK_MAX: usize = 88;
/// The header's bytes, and each picture's in the table.
const PACK_HEAD: usize = 12;
const PACK_ENTRY: usize = 10;

/// A pack's big pictures, from its table (option C: a pack keeps only
/// its 250 px pictures; a pack with every size still reads, its other
/// pictures skipped): each condition's size and where its stream is.
/// Nothing in the table is trusted: sizes over the hero's 250 x 176, streams
/// past the file's end or overlapping are refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PackIndex {
    /// Per condition (pack id less one): width, height, the stream's
    /// offset in the file and its length (0: none).
    big: [Big; 22],
    /// The file's length the table names.
    len: u32,
}

/// A big picture in a pack: its size and its stream's place.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Big {
    /// Width.
    pub w: u16,
    /// Height.
    pub h: u16,
    /// The stream's offset in the file.
    pub off: u32,
    /// The stream's length (0: the pack lacks it).
    pub len: u32,
}

impl PackIndex {
    /// Bytes from the file's start the table needs: the header's 12, then
    /// what its count says (`None` if `head` isn't a pack's header).
    #[must_use]
    pub fn head_len(head: &[u8]) -> Option<usize> {
        let h = head.get(..PACK_HEAD)?;
        let count = usize::from(h[5]);
        (&h[..4] == PACK_MAGIC && h[4] == PACK_VERSION && (1..=PACK_MAX).contains(&count))
            .then_some(PACK_HEAD + count * PACK_ENTRY)
    }

    /// The index from the file's first [`Self::head_len`] bytes.
    #[must_use]
    pub fn read(head: &[u8]) -> Option<Self> {
        let n = Self::head_len(head)?;
        let table = head.get(PACK_HEAD..n)?;
        let mut big = [Big::default(); 22];
        let mut at = n as u64;
        let side = Size::Hero.side();
        for e in table.as_chunks::<PACK_ENTRY>().0 {
            let (w, h) = (
                u16::from_le_bytes([e[2], e[3]]),
                u16::from_le_bytes([e[4], e[5]]),
            );
            let len = u32::from_le_bytes([e[6], e[7], e[8], e[9]]);
            if e[0] == 0 {
                let i = usize::from(e[1].checked_sub(1)?);
                if i >= 22 || w == 0 || h == 0 || w > side || h > rp_shell::HERO_PIC_H || len == 0 {
                    return None;
                }
                big[i] = Big {
                    w,
                    h,
                    off: u32::try_from(at).ok()?,
                    len,
                };
            }
            at += u64::from(len);
        }
        Some(Self {
            big,
            len: u32::try_from(at).ok()?,
        })
    }

    /// The big picture for `icon` (pack id less one), if the pack has it.
    #[must_use]
    pub fn big(&self, icon: usize) -> Option<Big> {
        self.big.get(icon).copied().filter(|b| b.len > 0)
    }

    /// The file's length its table names.
    #[must_use]
    pub const fn file_len(&self) -> u32 {
        self.len
    }
}

/// Words a big picture takes at most (the maker's scratch): 250 x 176,
/// the hero's box.
pub const BIG_WORDS: usize = 250 * rp_shell::HERO_PIC_H as usize;

/// A picture part way made smaller: whose and of what size (`None` once
/// forgotten: its slot is given back at the next make), its slot, and the
/// rows done.
type Part = (Option<(u8, usize, Size)>, Pic, usize);

/// Makes a pack's pictures at the sizes the shell shows: a condition's big
/// picture inflated once into the scratch (held for its other sizes), then
/// copied (the big size) or made smaller with the fitted filter
/// (`rp_draw::shrink`) into a store picture.
pub struct Maker<'s> {
    big: &'s mut [u32],
    shrink: &'s mut [i32],
    /// The big picture in `big`: the pack's tag, the condition, its size.
    held: Option<(u8, usize, u16, u16)>,
    /// The big picture on its way into `big`, and how far it is.
    coming: Option<((u8, usize, u16, u16), Stage)>,
    unpack: rp_inflate::Unpacker,
    /// The picture being made smaller.
    part: Option<Part>,
    /// The time spent so far on the one being made.
    spent: (u32, u32),
    /// The last make's time in its parts (inflating, shrinking), in the
    /// clock's units.
    pub last: (u32, u32),
    /// Big pictures inflated so far.
    pub inflates: u32,
    /// What times the parts (microseconds on the device; none on the PC).
    clock: fn() -> u32,
    /// The contrast dial's step and Original, and the map from the
    /// default picture's colors to them (`rp_draw::look::from_default`),
    /// applied to each big picture as it inflates; `None` at the default.
    look: (u8, bool, Option<[u8; 256]>),
}

/// A card's pack's packed picture on its way from the card, a piece a pass,
/// and kept while the maker works it through: at the far end of the default
/// pack's memory, past that pack's own bytes (~160 KB spare; the shared card
/// buffer is anyone's between two passes). So one of a card's pack is made
/// in parts as the built-in pack's are, on no memory of its own.
#[derive(Default)]
pub struct Tail {
    /// Whose bytes (the pack's tag and the picture), and how many are in.
    of: Option<(u8, Big)>,
    got: usize,
    /// In, or coming in, and not yet asked for: the loop's next pass goes on.
    pub coming: bool,
    /// The last picture had no room here: made whole, in one pass.
    pub whole: bool,
}

/// What [`Tail::bring`] came to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Brought {
    /// All in: [`Tail::bytes`] has it.
    In,
    /// A piece more in: asked again next pass.
    More,
    /// The card didn't give it.
    Failed,
    /// No room past the default pack.
    NoRoom,
}

/// What one pass reads of a packed picture (~8 ms at the card's rate).
pub const TAIL_PIECE: usize = 32 << 10;

impl Tail {
    /// Nothing held (its memory written over, or another pack chosen).
    pub const fn forget(&mut self) {
        (self.of, self.got, self.coming) = (None, 0, false);
    }

    /// Picture `b` of the pack tagged `tag` a piece further into the end of
    /// `room`, whose first `used` bytes are the default pack's (checked each
    /// time: that pack may be coming in meanwhile). `read` gives the pack's
    /// bytes from an offset.
    pub fn bring(
        &mut self,
        tag: u8,
        b: Big,
        room: &mut [u8],
        used: usize,
        read: impl FnOnce(u64, &mut [u8]) -> bool,
    ) -> Brought {
        let len = b.len as usize;
        let at = room.len().checked_sub(len).filter(|&at| at >= used);
        self.whole = at.is_none();
        let Some(at) = at else {
            self.forget();
            return Brought::NoRoom;
        };
        if self.of != Some((tag, b)) {
            (self.of, self.got) = (Some((tag, b)), 0);
        }
        if self.got == len {
            self.coming = false;
            return Brought::In;
        }
        let n = (len - self.got).min(TAIL_PIECE);
        let from = at + self.got;
        if !read(
            u64::from(b.off) + self.got as u64,
            &mut room[from..from + n],
        ) {
            self.forget();
            return Brought::Failed;
        }
        self.got += n;
        self.coming = true;
        Brought::More
    }

    /// Picture `b`'s bytes in `room`, once [`Self::bring`] said they are in.
    #[must_use]
    pub fn bytes<'r>(&self, b: Big, room: &'r [u8]) -> Option<&'r [u8]> {
        let len = b.len as usize;
        (self.of.is_some_and(|(_, o)| o == b) && self.got == len)
            .then(|| room.get(room.len().checked_sub(len)?..))
            .flatten()
    }
}

/// How far a big picture is on its way ([`Maker::make_part`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    /// Unpacking its stream.
    Unpack,
    /// Undoing its filter, this many rows done.
    Filter(usize),
    /// Its colors through the contrast dial's map.
    Look,
}

/// What [`Maker::make_part`] does between two looks at the time, 1 to 3 ms
/// each on the X51v: bytes unpacked, rows unfiltered, rows made smaller.
const PART_BYTES: usize = 8 << 10;
const PART_FILTER: usize = 16;
const PART_ROWS: usize = 6;

impl<'s> Maker<'s> {
    /// The scratch words `shrink` needs at most (from 250 px to the
    /// widest size the shell shows).
    #[must_use]
    pub fn shrink_words() -> usize {
        rp_draw::shrink::ALL
            .iter()
            .map(|k| rp_draw::shrink::scratch_words(250, usize::from(k.side), k))
            .max()
            .unwrap_or(0)
    }

    /// A maker with `big` ([`BIG_WORDS`]) and `shrink`
    /// ([`Self::shrink_words`]) as scratch.
    #[must_use]
    pub const fn new(big: &'s mut [u32], shrink: &'s mut [i32]) -> Self {
        Self {
            big,
            shrink,
            held: None,
            coming: None,
            unpack: rp_inflate::Unpacker::new(),
            part: None,
            spent: (0, 0),
            last: (0, 0),
            inflates: 0,
            clock: || 0,
            look: (rp_draw::look::DEFAULT_STEP, false, None),
        }
    }

    /// The pictures made for the contrast dial's `step` (or the
    /// original): true if that changed what they look like (the caller
    /// remakes the kept ones, [`Keeper::remake`]).
    pub fn set_look(&mut self, step: u8, original: bool) -> bool {
        if (self.look.0, self.look.1) == (step, original) {
            return false;
        }
        let map = (step != rp_draw::look::DEFAULT_STEP || original)
            .then(|| rp_draw::look::from_default(step, original));
        self.look = (step, original, map);
        self.forget();
        true
    }

    /// Times its parts ([`Self::last`]) with `clock`.
    #[must_use]
    pub const fn timed(mut self, clock: fn() -> u32) -> Self {
        self.clock = clock;
        self
    }

    /// Forgets the big picture held (its pack's file changed).
    pub fn forget(&mut self) {
        self.held = None;
        self.coming = None;
        if let Some((of, ..)) = &mut self.part {
            *of = None;
        }
    }

    /// What is part way made dropped, its slot given back: nothing shows it
    /// any more (left, it kept the loop awake for its next part).
    pub fn give_up(&mut self, pics: &Pics) {
        self.coming = None;
        if let Some((_, p, _)) = self.part.take() {
            pics.free(p);
        }
    }

    /// A picture is part way made.
    #[must_use]
    pub const fn is_part_way(&self) -> bool {
        self.coming.is_some() || self.part.is_some()
    }

    /// The packed picture the next [`Self::make_part`] for this one reads:
    /// `None` if it needs none (unpacked already, or the pack lacks it).
    #[must_use]
    pub fn needs(&self, tag: u8, index: &PackIndex, icon: usize) -> Option<Big> {
        let b = index.big(icon)?;
        let key = (tag, icon, b.w, b.h);
        let past = matches!(self.coming, Some((k, s)) if k == key && s != Stage::Unpack);
        (self.held != Some(key) && !past).then_some(b)
    }

    /// `icon` (pack id less one) at `size` from the pack tagged `tag`,
    /// whose table is `index`, into `pics`; `stream` gives a big
    /// picture's stream bytes (the file in RAM, or a read from the card).
    /// `None`: the pack lacks it,
    /// its stream is damaged, or no slot takes it.
    pub fn make<'b>(
        &mut self,
        tag: u8,
        index: &PackIndex,
        size: Size,
        icon: usize,
        pics: &Pics,
        stream: impl FnOnce(Big) -> Option<&'b [u8]>,
    ) -> Option<Pic> {
        match self.make_part(tag, index, size, icon, pics, stream, &mut || true) {
            Made::Pic(p) => Some(p),
            Made::None | Made::Later => None,
        }
    }

    /// [`Self::make`] a part at a time: `go_on` is asked every few
    /// milliseconds' work, and at its first `false` this returns
    /// [`Made::Later`]; asked again for the same picture (`stream` giving
    /// the same bytes) it goes on from there. One in a piece held the loop
    /// up to 84 ms on the X51v (48 unpacking, 36 made smaller, today-0273),
    /// a moving sky with it.
    #[allow(clippy::too_many_arguments)]
    pub fn make_part<'b>(
        &mut self,
        tag: u8,
        index: &PackIndex,
        size: Size,
        icon: usize,
        pics: &Pics,
        stream: impl FnOnce(Big) -> Option<&'b [u8]>,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Made {
        let t0 = (self.clock)();
        let src = self.needs(tag, index, icon).and_then(stream);
        self.part_of((tag, index, size, icon), pics, src, t0, go_on)
    }

    /// [`Self::make_part`] with the bytes it needs (`src`; `None`: none
    /// needed, or none came), asked for at `t0`: one copy in the image, not
    /// one a caller.
    #[inline(never)]
    fn part_of(
        &mut self,
        (tag, index, size, icon): (u8, &PackIndex, Size, usize),
        pics: &Pics,
        src: Option<&[u8]>,
        t0: u32,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Made {
        let clock = self.clock;
        let of = Some((tag, icon, size));
        if let Some((o, p, _)) = self.part
            && o != of
        {
            pics.free(p);
            self.part = None;
        }
        let Some(b) = index.big(icon) else {
            return Made::None;
        };
        let n = usize::from(b.w) * usize::from(b.h);
        let key = (tag, icon, b.w, b.h);
        if self.held != Some(key) {
            let whole = self.bring(key, n, src, go_on);
            self.spent.0 = self.spent.0.wrapping_add(clock().wrapping_sub(t0));
            match whole {
                Some(true) => {}
                Some(false) => return Made::Later,
                None => {
                    self.coming = None;
                    self.spent = (0, 0);
                    return Made::None;
                }
            }
        }
        let t1 = clock();
        let got = self.smaller(of, (b.w, b.h), size, pics, go_on);
        self.spent.1 = self.spent.1.wrapping_add(clock().wrapping_sub(t1));
        if got != Made::Later {
            self.last = core::mem::take(&mut self.spent);
        }
        got
    }

    /// The big picture `key` (`n` pixels) further into the scratch: whether
    /// it is all there; `None` if it can't be.
    fn bring(
        &mut self,
        key: (u8, usize, u16, u16),
        n: usize,
        src: Option<&[u8]>,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Option<bool> {
        let (w, h) = (usize::from(key.2), usize::from(key.3));
        self.held = None;
        let mut stage = match self.coming {
            Some((k, s)) if k == key => s,
            _ => {
                self.unpack.restart();
                self.spent = (0, 0);
                Stage::Unpack
            }
        };
        let out = self.big.get_mut(..n)?;
        let src = if stage == Stage::Unpack { src? } else { &[] };
        loop {
            match stage {
                Stage::Unpack => {
                    let bytes = rp_hal_mem::words_as_bytes_mut(out);
                    match self.unpack.zlib(src, bytes, PART_BYTES).ok()? {
                        Some(got) if got == n * 4 => stage = Stage::Filter(0),
                        Some(_) => return None,
                        None => {}
                    }
                }
                Stage::Filter(y) if y < h => {
                    let bytes = rp_hal_mem::words_as_bytes_mut(out);
                    unpaeth4_rows(bytes, w, h, y..y + PART_FILTER);
                    stage = Stage::Filter(y + PART_FILTER);
                }
                Stage::Filter(_) if self.look.2.is_some() => stage = Stage::Look,
                Stage::Filter(_) | Stage::Look => {
                    if let Some(m) = &self.look.2 {
                        // Straight alpha: each color channel through the map.
                        for p in out.iter_mut() {
                            let c = *p;
                            *p = (c & 0xFF00_0000)
                                | u32::from(m[(c >> 16 & 0xFF) as usize]) << 16
                                | u32::from(m[(c >> 8 & 0xFF) as usize]) << 8
                                | u32::from(m[(c & 0xFF) as usize]);
                        }
                    }
                    self.inflates += 1;
                    self.coming = None;
                    self.held = Some(key);
                    return Some(true);
                }
            }
            if !go_on() {
                self.coming = Some((key, stage));
                return Some(false);
            }
        }
    }

    /// The picture `of` further made from the big one (`from` its size) at
    /// `size` into its slot.
    fn smaller(
        &mut self,
        of: Option<(u8, usize, Size)>,
        from: (u16, u16),
        size: Size,
        pics: &Pics,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Made {
        let (bw, bh) = (usize::from(from.0), usize::from(from.1));
        let (dw, dh) = if size == Size::Hero {
            from
        } else {
            rp_draw::shrink::size(from.0, from.1, size.side())
        };
        let Some(src) = self.big.get(..bw * bh) else {
            return Made::None;
        };
        let (pic, mut y) = match self.part.take() {
            Some((_, p, y)) => (p, y),
            None => match pics.alloc(dw, dh) {
                Some(p) => (p, 0),
                None => return Made::None,
            },
        };
        let k = rp_draw::shrink::Kernel::for_side(size.side());
        let shrink = &mut *self.shrink;
        while y < usize::from(dh) {
            // (after the first part: a part done each time asked)
            let mut ok = false;
            pics.write(pic, |px| {
                ok = if size == Size::Hero {
                    y = usize::from(dh);
                    px.copy_from_slice(src);
                    true
                } else {
                    let rows = y..y + PART_ROWS;
                    y = rows.end;
                    rp_draw::shrink::shrink_rows(
                        src,
                        (bw, bh),
                        px,
                        (usize::from(dw), usize::from(dh)),
                        k,
                        shrink,
                        rows,
                    )
                };
            });
            if !ok {
                pics.free(pic);
                return Made::None;
            }
            if y < usize::from(dh) && !go_on() {
                self.part = Some((of, pic, y));
                return Made::Later;
            }
        }
        Made::Pic(pic)
    }
}

/// A big picture's stream (zlib of its Paeth-filtered bytes) into `out`
/// (`w` x `h` words): false, never a fault, if it doesn't inflate to
/// exactly that.
#[must_use]
pub fn decode_big(stream: &[u8], w: u16, h: u16, out: &mut [u32]) -> bool {
    let n = usize::from(w) * usize::from(h);
    let Some(out) = out.get_mut(..n) else {
        return false;
    };
    let bytes = rp_hal_mem::words_as_bytes_mut(out);
    if rp_inflate::zlib(stream, bytes) != Ok(n * 4) {
        return false;
    }
    unpaeth4(bytes, usize::from(w), usize::from(h));
    true
}

/// Every condition of a pack `file` at every size the shell shows, made
/// into `pics` (the previews' and the tests' whole set; the image keeps
/// only what the screens show, [`Keeper`]): the shell's set. None if the
/// file isn't a pack.
pub fn make_all(file: &[u8], pics: &Pics, maker: &mut Maker) -> rp_shell::Icons {
    let mut icons = rp_shell::Icons::NONE;
    let Some(index) = PackIndex::read(file) else {
        return icons;
    };
    maker.forget();
    for i in 0..22 {
        for size in Size::ALL {
            icons.of_mut(size)[i] = maker.make(0, &index, size, i, pics, |b| {
                file.get(b.off as usize..(b.off as usize).checked_add(b.len as usize)?)
            });
        }
    }
    icons
}

/// The radar map's place on the screen (the Weather app's page) and its
/// height (the view's, [`rp_weather::maplayers::H`]).
pub const MAP_TOP: u16 = 70;
/// See [`MAP_TOP`].
pub const MAP_H: usize = rp_weather::maplayers::H;

/// The wallpaper under the Weather app's page: the radar's map, already
/// coloured in its look (`Some`, [`rp_weather::maplayers::colour`]), or
/// the wallpaper itself again (`None`, the whole of it converted afresh);
/// then the renderer makes its background again.
pub fn show_backdrop<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    wallpaper: &[u8],
    map: Option<&[u32]>,
    window: Option<rp_app::aurora::Backdrop>,
    s: &mut WallScratch,
    id: u32,
) -> Option<WallSplit> {
    let mut split = None;
    match map {
        Some(m) => {
            for (y, row) in m.as_chunks::<W>().0.iter().enumerate().take(MAP_H) {
                r.wallpaper_row(MAP_TOP + y as u16, row);
            }
            // Radar in its window (the user on the X51v, 2026-11-15): the
            // map is the wallpaper under the page, so the rows above and
            // below it take the window's backdrop (its tint and look)
            // while it is up; leaving puts the wallpaper back whole, as it
            // already did for the map's rows.
            show_window(r, window);
        }
        None => split = Some(load_wallpaper(r, wallpaper, Depth::Rgb565, s)),
    }
    r.wallpaper_changed();
    if map.is_none() {
        r.wallpaper_is(id);
    }
    split
}

/// The radar's window round its map: the rows above and below the map
/// take the window's backdrop (`window`: its tint and look). Called
/// wherever the map goes into the wallpaper: the device's own path
/// ([`show_radar`]) never did, so on the X51v the photo stayed above and
/// below the map through two fixes that only the PC's previews ran
/// (2026-11-15, three times; the emulator's radar screen showed the
/// sunset in those rows).
// Once a radar opening: built for size (ADR-0005 rule 8).
#[optimize(size)]
pub fn show_window<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    window: Option<rp_app::aurora::Backdrop>,
) {
    if let Some(b) = window {
        let map = usize::from(MAP_TOP);
        rp_app::aurora::rows_round(b, map..map + MAP_H, |y, row| {
            r.wallpaper_row565(y as u16, row);
        });
        r.wallpaper_changed();
    }
}

/// The radar's window with no map in it yet: `water` where the map goes,
/// its window's backdrop round it.
#[optimize(size)]
pub fn show_water<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    water: u32,
    window: Option<rp_app::aurora::Backdrop>,
) {
    let row = [water | 0xFF00_0000; W];
    for y in 0..MAP_H {
        r.wallpaper_row(MAP_TOP + y as u16, &row);
    }
    show_window(r, window);
    r.wallpaper_changed();
}

/// `rows` of the map's view, coloured, into the wallpaper: a part of
/// [`show_radar`], with [`rp_mbx_render::Mbx2dRenderer::wallpaper_changed`]
/// the caller's after the last (until then nothing kept from before is
/// drawn from it).
pub fn map_rows<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    map: &[u32],
    rows: core::ops::Range<usize>,
) {
    let all = map.as_chunks::<W>().0.iter().enumerate().take(MAP_H);
    for (y, row) in all.take(rows.end).skip(rows.start) {
        r.wallpaper_row(MAP_TOP + y as u16, row);
    }
}

/// The real radar as the page's background (the radar built for real,
/// 2026-10-31): the map's view, coloured in its look
/// ([`rp_weather::maplayers::colour`]), with a rain frame (RainViewer's)
/// blended over it by its alpha, row by row into the renderer's wallpaper
/// under the page.
pub fn show_radar<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    map: &[u32],
    rain: Option<&[u32]>,
) {
    let mut row = [0u32; W];
    for y in 0..MAP_H {
        let at = y * W;
        for (x, p) in row.iter_mut().enumerate() {
            let m = map.get(at + x).copied().unwrap_or(0);
            *p = match rain.and_then(|f| f.get(at + x)) {
                Some(&c) if c >> 24 != 0 => blend(m, c),
                _ => m,
            } | 0xFF00_0000;
        }
        r.wallpaper_row(MAP_TOP + y as u16, &row);
    }
    r.wallpaper_changed();
}

/// `c` (ARGB, straight alpha) over `m`.
fn blend(m: u32, c: u32) -> u32 {
    let a = c >> 24;
    let ch = |s: u32| {
        let (mv, cv) = ((m >> s) & 0xFF, (c >> s) & 0xFF);
        ((mv * (255 - a) + cv * a + 127) / 255) << s
    };
    ch(16) | ch(8) | ch(0)
}

/// Hourly's graph picture kept for the forecast shown (`painted`: the
/// key it was painted for): when the forecast's hours change, the old
/// picture is given back and a new one painted into the store
/// (`Shell::paint_graph`, one slot of `GRAPH_PIC`). True if it changed.
pub fn keep_graph(shell: &mut rp_shell::Shell, pics: &Pics, painted: &mut Option<u32>) -> bool {
    let key = shell.graph_key();
    if *painted == Some(key) && shell.graph().is_some_and(|p| pics.is_live(p)) {
        return false;
    }
    if let Some(old) = shell.graph() {
        pics.free(old);
        shell.set_graph(None);
    }
    let (w, h) = shell.graph_size();
    let pic = pics.alloc(w, h);
    if let Some(p) = pic {
        let s: &rp_shell::Shell = shell;
        pics.write(p, |px| s.paint_graph(px));
    }
    shell.set_graph(pic);
    *painted = Some(key);
    true
}

/// The open chart's line kept for the chart shown (`painted`: the key it
/// was painted for), in a picture of its own (`Shell::paint_chart_pic`,
/// `CHART_PIC`): Hourly's left as it is. True if it changed.
pub fn keep_chart(shell: &mut rp_shell::Shell, pics: &Pics, painted: &mut Option<u32>) -> bool {
    let Some(key) = shell.chart_pic_key() else {
        return false;
    };
    if *painted == Some(key) && shell.chart_pic().is_some_and(|p| pics.is_live(p)) {
        return false;
    }
    if let Some(old) = shell.chart_pic() {
        pics.free(old);
        shell.set_chart_pic(None);
    }
    let (w, h) = rp_shell::chart::CHART_PIC;
    let pic = pics.alloc(w, h);
    if let Some(p) = pic {
        let s: &rp_shell::Shell = shell;
        pics.write(p, |px| s.paint_chart_pic(px));
    }
    shell.set_chart_pic(pic);
    *painted = Some(key);
    true
}

/// The Station screen's dials being painted, a piece at a time
/// ([`DialJob::step`]): nothing on Today needs them, so its first picture
/// doesn't wait for them.
pub struct DialJob {
    /// The dials not begun yet's pixels, and their descriptions.
    rest: &'static mut [u32],
    imgs: &'static mut [Image],
    /// The one being painted, and its pixels done.
    now: Option<(&'static mut [u32], usize)>,
    set: rp_shell::station::Dials,
}

impl DialJob {
    /// Over `px` (at least [`rp_shell::station::DIAL_WORDS`]), described in
    /// `imgs`; `None`: too little room (the screen without its dials).
    #[must_use]
    pub fn new(
        px: &'static mut [u32],
        imgs: &'static mut [Image; rp_shell::station::DIALS.len()],
    ) -> Option<Self> {
        (px.len() >= rp_shell::station::DIAL_WORDS).then_some(Self {
            rest: px,
            imgs,
            now: None,
            set: rp_shell::station::Dials::NONE,
        })
    }

    /// The next `n` pixels; the shell's set once all are painted.
    pub fn step(&mut self, mut n: usize) -> Option<rp_shell::station::Dials> {
        use rp_shell::station::{DIALS, dial_pixel};
        loop {
            let k = DIALS.len() - self.imgs.len();
            let Some(&(d, w, h)) = DIALS.get(k) else {
                return Some(self.set);
            };
            let (px, at) = self.now.take().unwrap_or_else(|| {
                let (mine, more) =
                    core::mem::take(&mut self.rest).split_at_mut(usize::from(w) * usize::from(h));
                self.rest = more;
                (mine, 0)
            });
            let to = at.saturating_add(n).min(px.len());
            for (i, p) in px[at..to].iter_mut().enumerate() {
                let i = at + i;
                *p = dial_pixel(d, (i % usize::from(w)) as u16, (i / usize::from(w)) as u16);
            }
            n -= to - at;
            if to < px.len() {
                self.now = Some((px, to));
                return None;
            }
            if let Some((img, more)) = core::mem::take(&mut self.imgs).split_first_mut() {
                *img = Image { w, h, px };
                self.set.imgs[k] = Some(img);
                self.imgs = more;
            }
        }
    }
}

/// The Station screen's dials painted into `px` at once ([`DialJob`]); too
/// little room gives none.
pub fn dials_into(
    px: &'static mut [u32],
    imgs: &'static mut [Image; rp_shell::station::DIALS.len()],
) -> rp_shell::station::Dials {
    DialJob::new(px, imgs)
        .and_then(|mut j| j.step(usize::MAX))
        .unwrap_or(rp_shell::station::Dials::NONE)
}

/// Pixels [`radar_into`] needs.
pub const RADAR_WORDS: usize = rp_weather::radar::CELL_PX;

/// The radar's rain cells drawn into `px` (at least [`RADAR_WORDS`]), their
/// descriptions in `imgs`: the shell's set. Too little room: none (the
/// radar shows the map alone).
#[must_use]
pub fn radar_into(
    px: &'static mut [u32],
    imgs: &'static mut [Image; 3],
) -> [Option<&'static Image>; 3] {
    if px.len() < RADAR_WORDS {
        return [None; 3];
    }
    let mut rest = px;
    for (k, (slot, &(w, h))) in imgs.iter_mut().zip(&rp_weather::radar::CELLS).enumerate() {
        let (mine, more) = rest.split_at_mut(usize::from(w) * usize::from(h));
        rest = more;
        rp_weather::radar::cell(mine, k);
        *slot = Image { w, h, px: mine };
    }
    let imgs: &'static [Image; 3] = imgs;
    [Some(&imgs[0]), Some(&imgs[1]), Some(&imgs[2])]
}

/// Bytes of the wallpaper's planes (4:2:0, `W` x `H`).
pub const WALLPAPER_BYTES: usize = W * H * 3 / 2;

/// Unpacks the image's packed wallpaper (its Y, U and V planes as one
/// `RPPL` stream, `rp_inflate::plane`, made by the build: R208) into `dst`
/// ([`WALLPAPER_BYTES`]; the image's is in the RAM pool). The checksum is
/// checked; damage is an error, never a fault.
///
/// # Errors
/// `packed` damaged, or `dst` the wrong size.
pub fn unpack_wallpaper(packed: &[u8], dst: &mut [u8]) -> Result<(), rp_inflate::Error> {
    if dst.len() != WALLPAPER_BYTES {
        return Err(rp_inflate::Error::Bad);
    }
    rp_inflate::unpack_planes(packed, &[(W, H), (W / 2, H / 2), (W / 2, H / 2)], dst)?;
    Ok(())
}

/// The sky's cloud covers, packed by the build (`rp_inflate::plane`,
/// docs/research/os-slim-2026-12-21.md F7).
pub static CLOUDS_PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/clouds.rppl"));

/// Unpacks [`CLOUDS_PACKED`] into `dst` ([`rp_shell::sky::CLOUD_BYTES`]),
/// laid out as `sky-cloud.alpha` (`rp_shell::sky::cloud_glyphs`).
///
/// # Errors
/// A `dst` of another size, or damaged bytes.
pub fn unpack_clouds(packed: &[u8], dst: &mut [u8]) -> Result<(), rp_inflate::Error> {
    if dst.len() != rp_shell::sky::CLOUD_BYTES {
        return Err(rp_inflate::Error::Bad);
    }
    rp_inflate::unpack_planes(packed, &rp_shell::sky::CLOUD_PLANES, dst)?;
    Ok(())
}

/// The large clouds' masks (R1274), packed by the build.
pub static LARGE_PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/large.rppl"));

/// Unpacks [`LARGE_PACKED`] into `dst` ([`rp_shell::sky::LARGE_BYTES`]).
///
/// # Errors
/// A `dst` of another size, or damaged bytes.
pub fn unpack_large(packed: &[u8], dst: &mut [u8]) -> Result<(), rp_inflate::Error> {
    if dst.len() != rp_shell::sky::LARGE_BYTES {
        return Err(rp_inflate::Error::Bad);
    }
    rp_inflate::unpack_planes(packed, &rp_shell::sky::LARGE_PLANES, dst)?;
    Ok(())
}

/// The Bluetooth and Wi-Fi map's pictures (R843), packed by the build.
pub static RADIO_MAP_PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/radio-map.rppl"));

/// Unpacks [`RADIO_MAP_PACKED`] into `dst` ([`rp_shell::radio_map::BYTES`]).
///
/// # Errors
/// A `dst` of another size, or damaged bytes.
pub fn unpack_radio_map(packed: &[u8], dst: &mut [u8]) -> Result<(), rp_inflate::Error> {
    if dst.len() != rp_shell::radio_map::BYTES {
        return Err(rp_inflate::Error::Bad);
    }
    rp_inflate::unpack_planes(packed, &rp_shell::radio_map::PLANES, dst)?;
    Ok(())
}

/// An empty picture description (room for one made at start).
pub const NO_IMAGE: Image = Image {
    w: 0,
    h: 0,
    px: &[],
};

/// Screen width and height.
pub const W: usize = 480;
/// Screen height.
pub const H: usize = 640;
/// ADR-0023's set-up: `wallpaper` (planar 4:2:0) converted to XRGB8888
/// into the renderer's wallpaper, the engine reset and the first picture
/// shown as an opaque 32 bpp plane. Shared by the image and the emulator
/// check's reference. `scratch` is the caller's (the image's is in `.bss`).
pub fn show_gpu<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    wallpaper: &[u8],
    delay_us: fn(u32),
    scratch: &mut WallScratch,
) -> WallSplit {
    let split = load_wallpaper(r, wallpaper, Depth::Rgb565, scratch);
    r.wallpaper_is(WALL_BASE);
    r.show(delay_us);
    split
}

/// Whether `stem` names one of the system's own picture files a program
/// may read by `CARDPACK` (O3b): Settings' wallpaper tiles (`WPTBI`,
/// `WPT00`-`WPT09`) and a desktop's icon atlases (`DKI` and two
/// letters or digits). Never a wallpaper, a program, the settings or the
/// user's files.
#[must_use]
pub fn system_pack(stem: &[u8; 5]) -> bool {
    let tail = |a: u8, b: u8| a.is_ascii_alphanumeric() && b.is_ascii_alphanumeric();
    match stem {
        b"WPTBI" => true,
        [b'W', b'P', b'T', b'0', d] => d.is_ascii_digit(),
        [b'D', b'K', b'I', a, b] => tail(*a, *b),
        // The black-glass Music page's baked record and sleeve (R708).
        [b'M', b'U', b'S', a, b] => tail(*a, *b),
        _ => false,
    }
}

/// The user's own wallpaper's card stem ([`ownwall`]).
pub const OWN_WALL: [u8; 5] = ownwall::STEM;

/// The wallpaper dimmed for the night (O3b's "Dim wallpaper at night",
/// by the system's one day/night clock, `Shell::night`): every colour
/// taken 40% toward black, luma and chroma alike, so it darkens without
/// turning greyer or more vivid. Iterate, don't imitate (rule 0): Windows
/// Mobile had no such switch, and Android's dims the whole screen by an
/// overlay drawn every frame; ours rewrites the planes once at sunset (and
/// reads them back at sunrise), so a night frame costs nothing more.
pub fn dim_wallpaper(wall: &mut [u8]) {
    let (luma, chroma) = wall.split_at_mut((W * H).min(wall.len()));
    for y in luma {
        *y = (16 + (i32::from(*y) - 16) * 3 / 5).clamp(0, 255) as u8;
    }
    for c in chroma {
        *c = (128 + (i32::from(*c) - 128) * 3 / 5).clamp(0, 255) as u8;
    }
}

/// The renderer's name for the image's own wallpaper as shown at start
/// (`Mbx2dRenderer::wallpaper_is`): every load of the same wallpaper
/// writes the same pixels, so Today's kept screen stays usable after the
/// radar's map has been written over it and the wallpaper put back. A
/// wallpaper the user picks (O3b) takes the next number up (the image
/// counts them), so a screen kept over the last one is never taken for
/// this one's.
pub const WALL_BASE: u32 = 1;

/// How the wallpaper's rows are made. The renderer keeps the wallpaper as
/// RGB565 (ADR-0023 Q2 L1, 2026-10-21), taking each channel's top bits, so
/// [`Depth::Rgb565`] is the wallpaper; [`Depth::Full`] hands it 8 bits a
/// channel, which it truncates: plain 16 bits, no dither (kept for the
/// side-by-side compare, whose other side was 32-bit before L1; kept by
/// hand as dithered against plain, quality audit C48).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// 8 bits a channel, as converted from the picture.
    Full,
    /// RGB565, dithered once on the CPU (Floyd-Steinberg), each channel
    /// widened back by repeating its top bits (as the engine reads a
    /// 16-bit wallpaper, measured 2026-10-17): the look the decision was
    /// side by side on 2026-10-17.
    Rgb565,
}

/// Room for [`load_wallpaper`]'s work: a row, and the error the 16-bit
/// dither carries to the next row (~8 KiB: the image keeps it in `.bss`).
pub struct WallScratch {
    row: [u32; W],
    /// Error for this row and the next, the three channels' in a word
    /// (`rp_draw::wall`), one column of margin each side.
    err: [[i32; W + 2]; 2],
    /// The colours made so far and the dither's rounding
    /// (`rp_draw::wall`).
    colours: rp_draw::wall::Colours,
    /// The frost's small copy (`rp_draw::frost`), its blocks summed as the
    /// rows go by (SPB-7b: no second pass over the wallpaper).
    small: [u32; rp_draw::frost::WORDS],
    /// One row of blocks' sums, per channel.
    acc: [[u32; 3]; rp_draw::frost::FW],
    /// The wallpaper's leading hue (`rp_app::system::leading_hue`), from
    /// the small copy before its blur.
    hue: u8,
    /// Its darkest and lightest spots behind the glass
    /// ([`rp_draw::frost::shades`], R901).
    shades: (u8, u8),
    /// The look's streaks lit into the frost (R542: the light look's at a
    /// quarter of the dark look's).
    look: rp_draw::frost::Streaks,
    /// The clock [`load_wallpaper`] splits its time by (the image's
    /// timer, any unit; none on the host): see [`WallSplit`]. The split
    /// itself is returned, not kept: rp-today's zeroed RAM is at its
    /// budget.
    clock: fn() -> u32,
    /// The picture's contrast step and Original (Settings > Display,
    /// `System::contrast` and `original`): the curve a wallpaper loads
    /// through, made once a load (256 bytes of stack, not kept).
    picture: (u8, bool),
}

/// Where a wallpaper's load spends its time, in [`WallScratch`]'s clock's
/// ticks (backlog rank 1, CPU C6: the X51v took 290 ms a load, os-0012,
/// against ~40 ms for the bus to carry its 1.2 MB; which part to make
/// faster is measured first, never guessed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WallSplit {
    /// The conversion: YUV to RGB, the default picture, the dither, the
    /// frost's sums (the whole row loop less the upload).
    pub convert: u32,
    /// The rows handed to the renderer (the bus to the 2700G).
    pub upload: u32,
    /// The frost's blur.
    pub blur: u32,
    /// The frost lit and written.
    pub frost: u32,
}

/// No clock: every part 0.
fn no_clock() -> u32 {
    0
}

impl Default for WallScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl WallScratch {
    /// Zeroed.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            row: [0; W],
            err: [[0; W + 2]; 2],
            colours: rp_draw::wall::Colours::new(),
            small: [0; rp_draw::frost::WORDS],
            acc: [[0; 3]; rp_draw::frost::FW],
            hue: rp_app::system::NO_HUE,
            shades: rp_shell::NO_SHADES,
            look: rp_draw::frost::Streaks::DARK,
            clock: no_clock,
            picture: (rp_draw::look::DEFAULT_STEP, false),
        }
    }

    /// The words [`Self::place`] takes: in the image's RAM pool, not its
    /// zeroed RAM (27 KB; the image must end a megabyte before the loader,
    /// where a game is read).
    pub const PLACE_WORDS: usize = core::mem::size_of::<Self>() / 4 + 2;

    /// [`Self::new`] made in `words`, a part at a time (never whole on the
    /// stack); `None` when they are too few.
    pub fn place(words: &mut [u32]) -> Option<&mut Self> {
        let (at, _) = rp_hal_mem::uninit_in::<Self>(rp_hal_mem::words_as_bytes_mut(words))?;
        Some(rp_hal_mem::in_place!(at, WallScratch {
            row: @each 0,
            err: @each [0; W + 2],
            colours: @with rp_draw::wall::Colours::place,
            small: @each 0,
            acc: @each [0; 3],
            hue: rp_app::system::NO_HUE,
            shades: rp_shell::NO_SHADES,
            look: rp_draw::frost::Streaks::DARK,
            clock: no_clock,
            picture: (rp_draw::look::DEFAULT_STEP, false),
        }))
    }

    /// The picture the next load uses; whether it differs from the last.
    pub fn set_picture(&mut self, step: u8, original: bool) -> bool {
        let changed = self.picture != (step, original);
        self.picture = (step, original);
        changed
    }

    /// The clock [`load_wallpaper`] splits its time by (the image's
    /// timer).
    pub fn set_clock(&mut self, clock: fn() -> u32) {
        self.clock = clock;
    }

    /// Whether the frost is lit by `look` (the look's streaks at the
    /// user's strength, R560).
    #[must_use]
    pub fn lit_for(&self, look: rp_draw::frost::Streaks) -> bool {
        self.look == look
    }

    /// The frost's streaks made `look`; whether they changed, and so the
    /// frost is to be written again ([`write_frost`]).
    pub fn set_light(&mut self, look: rp_draw::frost::Streaks) -> bool {
        let changed = look != self.look;
        self.look = look;
        changed
    }

    /// The leading hue of the wallpaper loaded last
    /// ([`load_wallpaper`]): what an app's background takes where it
    /// matches the wallpaper, and its darkest and lightest spots: what the
    /// glass is thickened for (`rp_shell::Shell::set_wall`).
    #[must_use]
    pub const fn found(&self) -> (u8, (u8, u8)) {
        (self.hue, self.shades)
    }
}

/// `wallpaper` (planar 4:2:0) into the renderer's wallpaper at `depth`.
/// The caller then calls `wallpaper_changed` if a frame was drawn before.
// One copy for every caller (ADR-0005 rule 8: size; rp-today calls it
// from four places).
#[inline(never)]
pub fn load_wallpaper<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    wallpaper: &[u8],
    depth: Depth,
    s: &mut WallScratch,
) -> WallSplit {
    let clock = s.clock;
    let mut upload = 0u32;
    let t0 = clock();
    wallpaper_rows(wallpaper, depth, s, |y, row| {
        let a = clock();
        r.wallpaper_row(y, row);
        upload = upload.wrapping_add(clock().wrapping_sub(a));
    });
    let t1 = clock();
    s.hue = rp_app::system::leading_hue(&s.small);
    // R901: what lies behind the words, found once a load from the cells
    // summed anyway: the picture as it is under the two bars (their glass
    // isn't frosted), blurred under every pane.
    let bars = 4 * rp_draw::frost::FW;
    let (a, b) = rp_draw::frost::shades(&s.small[..bars]);
    let (c, d) = rp_draw::frost::shades(&s.small[rp_draw::frost::WORDS - bars..]);
    rp_draw::frost::blur(&mut s.small);
    let (e, f) = rp_draw::frost::shades(&s.small);
    s.shades = (a.min(c).min(e), b.max(d).max(f));
    let t2 = clock();
    write_frost(r, s);
    let t3 = clock();
    WallSplit {
        convert: t1.wrapping_sub(t0).wrapping_sub(upload),
        upload,
        blur: t2.wrapping_sub(t1),
        frost: t3.wrapping_sub(t2),
    }
}

/// `wallpaper` (planar 4:2:0) as XRGB8888 rows at `depth`, each handed to
/// `f` with its line number.
pub fn wallpaper_rows(
    wallpaper: &[u8],
    depth: Depth,
    s: &mut WallScratch,
    mut f: impl FnMut(u16, &[u32]),
) {
    let (luma, chroma) = wallpaper.split_at((W * H).min(wallpaper.len()));
    let (u, v) = chroma.split_at((W * H / 4).min(chroma.len()));
    // The picture (Settings > Display; a build with RP_PICTURE_ORIGINAL is
    // the original whatever the setting), before the dither.
    s.colours
        .set(s.picture.0, s.picture.1 || !rp_draw::look::ON);
    s.err = [[0; W + 2]; 2];
    let [even, odd] = &mut s.err;
    for y in 0..H {
        // The row's planes copied once (R616: three bounds-checked reads a
        // pixel before), black and grey where a short file ends, as
        // `yuv_to_rgb` was given them.
        let fill = |dst: &mut [u8], src: &[u8], at: usize, none: u8| {
            let have = src.get(at..).unwrap_or(&[]);
            let n = have.len().min(dst.len());
            dst[..n].copy_from_slice(&have[..n]);
            dst[n..].fill(none);
        };
        let (mut yr, mut ur, mut vr) = ([0u8; W], [0u8; W / 2], [0u8; W / 2]);
        fill(&mut yr, luma, y * W, 16);
        fill(&mut ur, u, (y / 2) * (W / 2), 128);
        fill(&mut vr, v, (y / 2) * (W / 2), 128);
        // The pixels are `rp-draw`'s, built as ARM (this crate is Thumb,
        // os-slim F12: the loop here went 139 to 218 ms a load with it).
        s.colours.row(
            (&yr, &ur, &vr),
            if y % 2 == 0 {
                (&*even, &mut *odd)
            } else {
                (&*odd, &mut *even)
            },
            depth == Depth::Rgb565,
            &mut s.row,
            &mut s.acc,
        );
        f(y as u16, &s.row);
        // A row of blocks done: their means into the frost's small copy.
        let cell = rp_draw::frost::CELL;
        if y % cell == cell - 1 {
            let n = (cell * cell) as u32;
            for (cx, a) in s.acc.iter_mut().enumerate() {
                let m = |v: u32| (v + n / 2) / n;
                s.small[(y / cell) * rp_draw::frost::FW + cx] =
                    m(a[0]) << 16 | m(a[1]) << 8 | m(a[2]);
                *a = [0; 3];
            }
        }
    }
}

/// The frost (SPB-7b, `rp_draw::frost`) from the small copy the last
/// [`load_wallpaper`] summed and blurred, lit by Vista's streaks (SPB-7c)
/// at the look's strength ([`WallScratch::set_light`]; written again when
/// the look changes), then written into the renderer row
/// by row after the wallpaper (a wallpaper row written forgets the last
/// frost); Aero glass reads it from the last row on.
pub fn write_frost<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    s: &mut WallScratch,
) {
    let mut row = [0u16; W];
    for y in 0..H {
        rp_draw::frost::row(&s.small, y, Some(s.look), &mut row);
        r.frost_row(y as u16, &row);
    }
}

/// The frost lit at the look's strength (R542: `light` the light look's,
/// a quarter of the dark look's), written again when it was the other
/// look's and the whole screen drawn afresh; whether it was. The image
/// asks every pass, the engine idle; the emulator check's reference as it
/// draws each step.
pub fn frost_look<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    s: &mut WallScratch,
    look: rp_draw::frost::Streaks,
) -> bool {
    if !s.set_light(look) {
        return false;
    }
    write_frost(r, s);
    r.wallpaper_changed();
    true
}

/// The probe's test pixels: every red and blue level, and every green one.
pub const PROBE_PIXELS: usize = 64;

/// Test pixel `i` of the probe, RGB565.
#[must_use]
pub const fn probe_pixel(i: usize) -> u16 {
    let (r, g, b) = ((i & 31) as u16, (i & 63) as u16, (31 - (i & 31)) as u16);
    r << 11 | g << 5 | b
}

/// `p` (RGB565) widened to XRGB8888 two ways: (repeating the top bits,
/// filling with zeros).
#[must_use]
pub fn widened(p: u16) -> (u32, u32) {
    let (r, g, b) = (
        u32::from(p >> 11),
        u32::from((p >> 5) & 63),
        u32::from(p & 31),
    );
    let rep = (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2);
    let zero = (r << 3) << 16 | (g << 2) << 8 | (b << 3);
    (rep, zero)
}

/// What the engine made of the probe's pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Widen {
    /// Widened by repeating the top bits (and not by zeros).
    pub replicated: u32,
    /// Widened by zeros (and not by repeating).
    pub zero_filled: u32,
    /// The same both ways (the low levels).
    pub either: u32,
    /// Neither: (the source pixel, what came out), the first one.
    pub other: u32,
    /// The first pixel that was neither.
    pub first_other: Option<(u16, u32)>,
}

/// Sorts what came out for each probe pixel (`got(i)`, colour bits only).
pub fn classify(mut got: impl FnMut(usize) -> u32) -> Widen {
    let mut w = Widen::default();
    for i in 0..PROBE_PIXELS {
        let p = probe_pixel(i);
        let g = got(i) & 0xFF_FFFF;
        let (rep, zero) = widened(p);
        match (g == rep, g == zero) {
            (true, true) => w.either += 1,
            (true, false) => w.replicated += 1,
            (false, true) => w.zero_filled += 1,
            (false, false) => {
                w.other += 1;
                w.first_other.get_or_insert((p, g));
            }
        }
    }
    w
}

/// Asks the 2D engine how it widens a 16-bit source copied into 32 bits
/// (read-only for the screen: it uses `at`, 2700G memory nothing else
/// holds, and 64 words after it). `None` if the engine didn't finish.
pub fn probe_widen<R: rp_hal_api::RegisterBus, M: rp_mbx_render::LocalMem>(
    r: &mut rp_mbx_render::Mbx2dRenderer<R, M>,
    at: usize,
) -> Option<Widen> {
    use rp_drv_blit2d::{Format, ROP_SRCCOPY, blit};
    let (e, mem) = r.parts();
    let mut words = [0u32; PROBE_PIXELS / 2];
    for (k, w) in words.iter_mut().enumerate() {
        *w = u32::from(probe_pixel(2 * k)) | u32::from(probe_pixel(2 * k + 1)) << 16;
    }
    mem.store(at, &words);
    let out = at + 256;
    mem.store(out, &[0x5A5A_5A5A; PROBE_PIXELS]);
    mem.sync();
    let (w, n) = blit(
        (Format::BPP32, out, (PROBE_PIXELS * 4) as i32),
        (Format::RGB565, at, (PROBE_PIXELS * 2) as i32),
        (0, 0),
        (0, 0, PROBE_PIXELS as u16, 1),
        ROP_SRCCOPY,
        0,
        0,
    )?;
    e.submit(&w[..n]).ok()?;
    e.finish_with(20_000, |a| mem.load(a)).ok()?;
    Some(classify(|i| mem.load(out + 4 * i).unwrap_or(0)))
}

/// Latencies kept for the median (the rest only count towards the worst).
pub const KEPT: usize = 248;

/// Touch-to-flush times in microseconds.
pub struct Latency {
    kept: [u32; KEPT],
    n: usize,
    count: u32,
    worst: u32,
}

impl Default for Latency {
    fn default() -> Self {
        Self::new()
    }
}

impl Latency {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            kept: [0; KEPT],
            n: 0,
            count: 0,
            worst: 0,
        }
    }

    /// One more.
    pub fn add(&mut self, us: u32) {
        if let Some(slot) = self.kept.get_mut(self.n) {
            *slot = us;
            self.n += 1;
        }
        self.count += 1;
        self.worst = self.worst.max(us);
    }

    /// (count, median of the kept ones, worst); median 0 with none.
    #[must_use]
    pub fn summary(&mut self) -> (u32, u32, u32) {
        let kept = &mut self.kept[..self.n];
        rp_draw::sort_small(kept, |&v| v);
        let median = kept.get(kept.len() / 2).copied().unwrap_or(0);
        (self.count, median, self.worst)
    }
}

/// The plane path's page pictures (sheet weather-gpu-movement.md, "The plane
/// path build, as built"): rows drawn into the CPU's layer at a time (a
/// band's draw list stays well inside a frame's 160 commands).
pub const PAGE_BAND: u16 = 96;

/// R779 M3 (O12c): what background drawing may hold the loop for at once,
/// in ticks (3.25 MHz): 4 ms, a quarter of a refresh, so a touch that lands
/// while a page is made ahead waits at most that for its frame. Kit
/// os-0042's card log: a 96-row band took 14 ms to draw and 8 ms to write,
/// 22 ms a pass in one piece (page 0: 98 ms drawn and 58 ms written).
pub const SLICE_TICKS: u32 = 4 * 3250;

/// The fewest rows a page piece draws, so a slow estimate still moves the
/// page on (a piece's fixed costs, its draw list and its key, stay a small
/// part of it).
pub const PIECE_MIN_ROWS: u16 = 8;

/// R779 M3 (O12c): a page piece's rows: as many of the `left` rows of its
/// band as `per_row` ticks each (drawn and written, measured) fit in
/// `budget` ticks, at least [`PIECE_MIN_ROWS`] (or what is left), at most
/// the band's rest. `per_row` 0 (nothing measured yet) takes the band whole.
///
/// Rule 0: Windows Mobile and the first version of ours drew a fixed band
/// whatever it cost (22 ms on the X51v); Android's idle handlers and iOS's
/// run-loop sources run a whole item whatever it costs. Ours sizes each
/// piece to the time measured for a row, so the loop is back for a touch
/// within a quarter of a refresh, on any page and any clock.
#[must_use]
pub const fn page_piece_rows(left: u16, per_row: u32, budget: u32) -> u16 {
    if per_row == 0 {
        return left;
    }
    let fit = budget / per_row;
    let fit = if fit > left as u32 { left as u32 } else { fit };
    let min = if PIECE_MIN_ROWS < left {
        PIECE_MIN_ROWS
    } else {
        left
    };
    if (fit as u16) < min { min } else { fit as u16 }
}

/// R779 M3: a row's cost kept from one measured over `rows` rows in
/// `ticks`: up at once (a slow page is never underestimated twice), down an
/// eighth of the way a piece (one fast piece doesn't make the next too big).
#[must_use]
pub const fn row_cost(kept: u32, ticks: u32, rows: u16) -> u32 {
    if rows == 0 {
        return kept;
    }
    let per = ticks / rows as u32;
    if per >= kept {
        per
    } else {
        kept - (kept - per) / 8
    }
}

/// A draw list's key, folded into `h` (FNV-1a over every command and its
/// text): a page's picture is current while its draw list's key is the
/// one it was drawn from, whatever changed it (data, units, theme, time).
#[must_use]
pub fn frame_key(f: &rp_draw::Frame, mut h: u32) -> u32 {
    use rp_draw::Cmd;
    let mut mix = |v: u32| {
        for b in v.to_le_bytes() {
            h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    };
    let rect = |r: rp_draw::Rect| u32::from(r.x) | u32::from(r.y) << 16;
    let size = |r: rp_draw::Rect| u32::from(r.w) | u32::from(r.h) << 16;
    // Where it is drawn (a band's rows), then what.
    for d in f.dirty() {
        mix(rect(*d));
        mix(size(*d));
    }
    for c in f.cmds() {
        match *c {
            Cmd::Fill { r, color } | Cmd::Outline { r, color } | Cmd::Tint { r, color } => {
                mix(match c {
                    Cmd::Fill { .. } => 1,
                    Cmd::Outline { .. } => 2,
                    _ => 11,
                });
                mix(rect(r));
                mix(size(r));
                mix(color);
            }
            Cmd::Fade { r, dim, up } => {
                mix(15 | u32::from(up) << 8);
                mix(rect(r));
                mix(size(r));
                mix(dim);
            }
            Cmd::HGradient { r, left, right } => {
                mix(3);
                mix(rect(r));
                mix(size(r));
                mix(left);
                mix(right);
            }
            Cmd::Image { x, y, img } => {
                mix(4);
                mix(u32::from(x) | u32::from(y) << 16);
                // Pictures are placed once: the same place, the same pixels.
                mix(core::ptr::from_ref(img) as usize as u32);
            }
            Cmd::Pic { x, y, pic } => {
                mix(7);
                mix(u32::from(x) | u32::from(y.cast_unsigned()) << 16);
                // A store picture's pixels are final once drawn: its handle
                // (slot and era) names them.
                mix(pic.key());
                mix(u32::from(pic.w) | u32::from(pic.h) << 16);
            }
            Cmd::Cover { x, y, pic, color } => {
                mix(9);
                mix(u32::from(x) | u32::from(y.cast_unsigned()) << 16);
                mix(pic.key());
                mix(u32::from(pic.w) | u32::from(pic.h) << 16);
                mix(color);
            }
            Cmd::Layers { op } => {
                mix(11 + u32::from(op == rp_draw::LayerOp::Land));
                if let rp_draw::LayerOp::Capture { part, of } = op {
                    mix(u32::from(part) | u32::from(of) << 8);
                }
                if let rp_draw::LayerOp::Depth { p, back } = op {
                    mix(0x4400 | u32::from(p) | u32::from(back) << 16);
                }
                if let rp_draw::LayerOp::Show {
                    card,
                    from,
                    arriving_in_card,
                    band,
                } = op
                {
                    mix(rect(card));
                    mix(size(card));
                    mix(rect(from));
                    mix(size(from));
                    mix(u32::from(arriving_in_card));
                    mix(u32::from(band));
                }
            }
            Cmd::Pic16 { x, y, pic } => {
                mix(10);
                mix(u32::from(x) | u32::from(y.cast_unsigned()) << 16);
                mix(pic.key());
                mix(u32::from(pic.w) | u32::from(pic.h) << 16);
            }
            Cmd::Text {
                x,
                baseline,
                font,
                color,
                text,
            } => {
                mix(5);
                mix(u32::from(x) | u32::from(baseline) << 16);
                mix(core::ptr::from_ref(font) as usize as u32);
                mix(color);
                for &b in f.text_of(text) {
                    mix(u32::from(b));
                }
            }
            Cmd::Panel { r, art, cut, left } => {
                mix(8 | u32::from(cut) << 8);
                mix(u32::from(left));
                mix(rect(r));
                mix(size(r));
                // Its art is fixed: the same art, the same pixels.
                mix(core::ptr::from_ref(art) as usize as u32);
            }
            Cmd::Clip { r } => {
                mix(6);
                mix(rect(r));
                mix(size(r));
            }
            Cmd::Moving { r, offset } => {
                mix(14);
                mix(offset.cast_unsigned());
                mix(rect(r));
                mix(size(r));
            }
        }
    }
    h
}

/// The FNV-1a start for [`frame_key`].
pub const KEY_START: u32 = 0x811C_9DC5;

#[cfg(test)]
mod tests {
    use super::*;

    /// A channel `v` (with error) to `bits`, then widened back to 8 bits by
    /// repeating its top bits: (the shown value, the error left).
    fn quantise(v: i16, bits: u32) -> (u8, i16) {
        let v = v.clamp(0, 255);
        let max = (1i16 << bits) - 1;
        let q = (v * max + 127) / 255;
        let shown = (q << (8 - bits)) | (q >> (2 * bits - 8));
        (shown as u8, v - shown)
    }

    /// The dither as it was before its errors were carried (R616): every
    /// error added into the two rows, the row below cleared each line.
    fn dithered_in_rows(wall: &[u8]) -> Vec<u32> {
        use rp_drv_mbx_display::scanout::yuv_to_rgb;
        let (luma, chroma) = wall.split_at(W * H);
        let (u, v) = chroma.split_at(W * H / 4);
        let mut err = vec![[[0i16; 3]; W + 2]; 2];
        let mut px = Vec::with_capacity(W * H);
        for y in 0..H {
            let (cur, next) = (y % 2, (y + 1) % 2);
            err[next] = [[0; 3]; W + 2];
            for x in 0..W {
                let c = (y / 2) * (W / 2) + x / 2;
                let (r8, g8, b8) = yuv_to_rgb(luma[y * W + x], u[c], v[c]);
                let (r8, g8, b8) = if rp_draw::look::ON {
                    rp_draw::look::apply(r8, g8, b8)
                } else {
                    (r8, g8, b8)
                };
                let mut out = [0u8; 3];
                for (k, (v8, bits)) in [(r8, 5), (g8, 6), (b8, 5)].into_iter().enumerate() {
                    let (shown, e) = quantise(i16::from(v8) + err[cur][x + 1][k] / 16, bits);
                    out[k] = shown;
                    err[cur][x + 2][k] += e * 7;
                    err[next][x][k] += e * 3;
                    err[next][x + 1][k] += e * 5;
                    err[next][x + 2][k] += e;
                }
                px.push(
                    0xFF00_0000
                        | u32::from(out[0]) << 16
                        | u32::from(out[1]) << 8
                        | u32::from(out[2]),
                );
            }
        }
        px
    }

    /// The dials painted a piece at a time are the ones painted at once.
    #[test]
    fn dials_in_pieces_are_the_same_dials() {
        use rp_shell::station::{DIAL_WORDS, DIALS};
        let room = || {
            let px = std::vec![0u32; DIAL_WORDS].leak();
            let imgs = std::boxed::Box::leak(std::boxed::Box::new([NO_IMAGE; DIALS.len()]));
            (px, imgs)
        };
        let (px, imgs) = room();
        let whole = dials_into(px, imgs);
        let (px, imgs) = room();
        let mut job = DialJob::new(px, imgs).unwrap();
        let mut steps = 0;
        let pieces = loop {
            steps += 1;
            if let Some(d) = job.step(1_000) {
                break d;
            }
        };
        assert!(steps >= DIAL_WORDS / 1_000);
        for (a, b) in whole.imgs.iter().zip(&pieces.imgs) {
            let (a, b) = (a.unwrap(), b.unwrap());
            assert!((a.w, a.h) == (b.w, b.h) && a.px == b.px);
        }
    }

    #[test]
    fn the_carried_dither_is_the_dither_in_rows_exactly() {
        // A smooth ramp (long error runs), flat extremes (errors at the
        // clamps), and noise (every sign of error, every margin).
        let mut seed = 0x2545_F491_u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        };
        let n = W * H * 3 / 2;
        let walls: [Vec<u8>; 5] = [
            (0..n)
                .map(|i| (16 + (i * 7 + i / W * 3) % 220) as u8)
                .collect(),
            vec![0; n],
            vec![255; n],
            (0..n).map(|_| noise()).collect(),
            (0..n)
                .map(|i| {
                    if i < W * H {
                        (i % W * 255 / W) as u8
                    } else {
                        128
                    }
                })
                .collect(),
        ];
        for (w, wall) in walls.iter().enumerate() {
            let mut ours = Vec::with_capacity(W * H);
            wallpaper_rows(wall, Depth::Rgb565, &mut WallScratch::new(), |_, row| {
                ours.extend_from_slice(row);
            });
            let theirs = dithered_in_rows(wall);
            if let Some(i) = (0..W * H).find(|&i| ours[i] != theirs[i]) {
                panic!(
                    "wallpaper {w}: pixel ({}, {}) {:08x}, in rows {:08x}",
                    i % W,
                    i / W,
                    ours[i],
                    theirs[i]
                );
            }
        }
    }

    /// The Weather app `ms` into Reveal (R470), as the X51v shows it (its
    /// chrome drawn on screen 0 inside the window, its Now page's picture on
    /// the layer at the gliding window, row and column `page_layer` gives)
    /// and as the 2D path draws it, each by the CPU renderer at 32 bits over
    /// one wallpaper; and the window. Inside the window they must be the
    /// same pixels, or the page sits wrong on the glide (2026-11-01, was
    /// such a mismatch).
    fn glide_planes_and_2d(
        light: bool,
        ms: u32,
    ) -> (std::vec::Vec<u32>, std::vec::Vec<u32>, rp_draw::Rect) {
        use rp_draw::Renderer as _;
        use rp_gfx::layer::{Layer, PlaneFormat};
        use rp_gfx::render::CpuRenderer;
        let draw =
            |w: usize,
             h: usize,
             fill: &mut dyn FnMut(&mut rp_draw::Frame, &mut CpuRenderer<'_>)| {
                let mut px = std::vec![0u32; w * h];
                let mut plane = std::vec![0u8; w * 4 * h];
                {
                    let mut cpu = CpuRenderer::new(
                        Layer::new(&mut px, w as u32, h as u32, w).expect("the layer"),
                        &mut plane,
                        w * 4,
                        PlaneFormat::Argb8888,
                    );
                    let mut f = rp_draw::Frame::new();
                    fill(&mut f, &mut cpu);
                }
                plane
                    .chunks(4)
                    .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect::<std::vec::Vec<u32>>()
            };
        let opened = |planes: bool| {
            let mut shell = rp_shell::Shell::new(shell_fonts(), rp_shell::Icons::NONE, true);
            shell.set_time(rp_shell::Time {
                hour: if light { 12 } else { 22 },
                minute: 0,
                weekday: 0,
                day: 1,
                month: 11,
            });
            shell.use_planes(planes);
            shell.set_motion(rp_shell::Motion::Reveal);
            shell.tick(1_000);
            let mut f = rp_draw::Frame::new();
            shell.frame(&mut f);
            shell.input(rp_shell::Input::PenDown { x: 240, y: 150 });
            shell.input(rp_shell::Input::PenUp { x: 240, y: 150 });
            assert_eq!(shell.screen(), rp_shell::Screen::Weather);
            shell.tick(1_000 + ms);
            shell
        };
        let mut shell = opened(true);
        let r = shell.reveal_window().expect("opening");
        let chrome = draw(W, H, &mut |f, cpu| {
            shell.redraw_all();
            shell.frame(f);
            let _ = cpu.draw(f);
        });
        let rows = usize::from(rp_shell::picture_rows(0));
        // The page's glass lit by the streaks where its row 0 is on screen
        // at this moment (R509; the image bakes the resting phase, see
        // `the_page_layer_s_streaks_rest_where_the_image_bakes_them`).
        let v = shell.page_layer().expect("the Now page on the layer");
        let page = draw(W, rows, &mut |f, cpu| {
            cpu.set_streaks(Some(i32::from(v.win.y) - i32::from(v.row)));
            let mut top = 0;
            while top < rows {
                let n = usize::from(PAGE_BAND).min(rows - top);
                shell.page_band(0, f, top as u16, n as u16);
                let _ = cpu.draw(f);
                top += n;
            }
        });
        let mut flat = opened(false);
        // The 2D path at the same point (its height not rounded to even).
        let rf = flat.reveal_window().expect("opening in 2D");
        assert_eq!((rf.x, rf.y, rf.w, rf.h & !1), (r.x, r.y, r.w, r.h));
        let two_d = draw(W, H, &mut |f, cpu| {
            flat.redraw_all();
            flat.frame(f);
            let _ = cpu.draw(f);
        });
        // Over a wallpaper (a grey ramp) as the display mixes planes
        // (straight alpha): the screen's pixels, then the layer's over them.
        let over = |p: u32, d: u32| {
            let a = (p >> 24) as u8;
            let ch = |s: u32| {
                u32::from(rp_drv_mbx_display::scanout::mix(
                    (p >> s) as u8,
                    (d >> s) as u8,
                    a,
                )) << s
            };
            0xFF00_0000 | ch(16) | ch(8) | ch(0)
        };
        let wall = |i: usize| {
            let g = (i % W * 255 / W) as u32;
            0xFF00_0000 | g << 16 | (255 - g) << 8 | (i / W * 255 / H) as u32
        };
        let two_d: std::vec::Vec<u32> = two_d
            .iter()
            .enumerate()
            .map(|(i, &p)| over(p, wall(i)))
            .collect();
        let mut planes: std::vec::Vec<u32> = chrome
            .iter()
            .enumerate()
            .map(|(i, &p)| over(p, wall(i)))
            .collect();
        for y in 0..usize::from(v.win.h) {
            for x in 0..usize::from(v.win.w) {
                let (sx, sy) = (usize::from(v.win.x) + x, usize::from(v.win.y) + y);
                let p = page[(usize::from(v.row) + y) * W + usize::from(v.win.x) + x];
                planes[sy * W + sx] = over(p, planes[sy * W + sx]);
            }
        }
        (planes, two_d, r)
    }

    /// R779 M3 (O12c): a page piece fits its slice, never stalls below a few
    /// rows, never runs past its band, and a page with nothing measured
    /// yet takes its band whole.
    #[test]
    fn a_page_piece_fits_its_slice() {
        // os-0042's page 0: (98 + 58) ms over 686 rows, ~0.23 ms a row
        let per = (98_328 + 57_952) * 13 / 4 / 686;
        let n = page_piece_rows(PAGE_BAND, per, SLICE_TICKS);
        assert!((PIECE_MIN_ROWS..PAGE_BAND).contains(&n), "{n}");
        assert!(u32::from(n) * per <= SLICE_TICKS);
        assert_eq!(page_piece_rows(PAGE_BAND, 0, SLICE_TICKS), PAGE_BAND);
        assert_eq!(page_piece_rows(5, per, SLICE_TICKS), 5);
        assert_eq!(
            page_piece_rows(PAGE_BAND, SLICE_TICKS * 2, SLICE_TICKS),
            PIECE_MIN_ROWS
        );
        assert_eq!(page_piece_rows(PAGE_BAND, 1, SLICE_TICKS), PAGE_BAND);
        // the cost: up at once, down an eighth of the way
        assert_eq!(row_cost(100, 3_000, 10), 300);
        assert_eq!(row_cost(300, 1_000, 10), 300 - 200 / 8);
        assert_eq!(row_cost(300, 1_000, 0), 300);
    }

    /// R779 M3 (O12c): every page made in pieces of a few rows (each its
    /// own patch, as the job makes them) is pixel for pixel the page made
    /// a whole band at a time.
    #[test]
    fn a_page_made_in_pieces_is_the_page_made_in_bands() {
        use rp_draw::Renderer as _;
        use rp_gfx::layer::{Layer, PlaneFormat};
        use rp_gfx::render::CpuRenderer;
        let mut shell = rp_shell::Shell::new(shell_fonts(), rp_shell::Icons::NONE, true);
        shell.tick(1_000);
        for tab in 0..3u8 {
            let rows = rp_shell::picture_rows(tab);
            let (w, h) = (W, usize::from(rows));
            let mut draw = |pieces: bool| {
                let mut px = std::vec![0u32; w * h];
                let mut plane = std::vec![0u8; w * 4 * h];
                {
                    let mut cpu = CpuRenderer::new(
                        Layer::new(&mut px, w as u32, h as u32, w).expect("the layer"),
                        &mut plane,
                        w * 4,
                        PlaneFormat::Argb8888,
                    );
                    let mut f = rp_draw::Frame::new();
                    let mut top = 0;
                    while top < rows {
                        let band = PAGE_BAND.min(rows - top);
                        if pieces {
                            // uneven pieces, as measured costs give them
                            let mut at = top;
                            let mut k = 0u16;
                            while at < top + band {
                                let n = (PIECE_MIN_ROWS + 5 * (k % 4)).min(top + band - at);
                                shell.page_patch(
                                    tab,
                                    &mut f,
                                    rp_draw::Rect::new(0, at, W as u16, n),
                                );
                                let _ = cpu.draw(&f);
                                at += n;
                                k += 1;
                            }
                        } else {
                            shell.page_band(tab, &mut f, top, band);
                            let _ = cpu.draw(&f);
                        }
                        top += band;
                    }
                }
                plane
            };
            let (whole, pieces) = (draw(false), draw(true));
            let wrong = whole
                .chunks(4)
                .zip(pieces.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(wrong, 0, "page {tab}: {wrong} pixels differ");
        }
    }

    /// The Weather pages' pictures stay put while nothing on them changes:
    /// on the Station screen, Hourly's picture was built again every ~1.5 s
    /// (run of 2026-11-01, 11 times in 22 s, ~190 ms of CPU each): its key
    /// must not move with the clock alone.
    #[test]
    fn a_page_s_key_holds_while_nothing_on_it_changes() {
        let key = |shell: &mut rp_shell::Shell, tab: u8| {
            let mut f = rp_draw::Frame::new();
            let rows = rp_shell::picture_rows(tab);
            let (mut k, mut top) = (KEY_START, 0);
            while top < rows {
                let n = PAGE_BAND.min(rows - top);
                shell.page_band(tab, &mut f, top, n);
                k = frame_key(&f, k);
                top += n;
            }
            k
        };
        let storm: &[u8] = br#"{"current_conditions": {"time": 1761900000,
          "air_temperature": 20.0, "relative_humidity": 61, "wind_avg": 12.9, "wind_gust": 33.8,
          "sea_level_pressure": 1016.4, "pressure_trend": "rising", "uv": 6}}"#;
        let mut shell = rp_shell::Shell::new(shell_fonts(), rp_shell::Icons::NONE, true);
        shell.use_planes(true);
        shell.set_station_from_tempest(storm);
        let mut f = rp_draw::Frame::new();
        shell.frame(&mut f);
        shell.input(rp_shell::Input::PenDown { x: 240, y: 150 });
        shell.input(rp_shell::Input::PenUp { x: 240, y: 150 });
        shell.settle();
        shell.input(rp_shell::Input::PenDown { x: 325, y: 53 });
        shell.input(rp_shell::Input::PenUp { x: 325, y: 53 });
        shell.settle();
        std::println!("screen {:?}", shell.screen());
        let mut now = 10_000u32;
        let first: std::vec::Vec<u32> = (0..3).map(|t| key(&mut shell, t)).collect();
        for _ in 0..20 {
            now += 1_500;
            shell.tick(now);
            shell.frame(&mut f);
            let k: std::vec::Vec<u32> = (0..3).map(|t| key(&mut shell, t)).collect();
            assert_eq!(k, first, "at {now} ms on {:?}", shell.screen());
        }
    }

    /// Where a big picture's making goes, on the PC (R178): the inflate
    /// and the Paeth undo apart, over a real pack (`target/load/
    /// relay-rp-icons0.pak`, the default, made by a load).
    #[test]
    #[ignore = "exploration: times a pack's pictures on the PC"]
    fn where_a_big_picture_s_time_goes() {
        let Ok(file) = std::fs::read("../../target/load/relay-rp-icons0.pak") else {
            std::println!("no pack: run a load first");
            return;
        };
        let idx = PackIndex::read(&file).expect("a pack");
        let (mut tz, mut tp, mut n) = (0u128, 0u128, 0);
        let mut out = std::vec![0u32; 250 * 250];
        for i in 0..22 {
            let Some(b) = idx.big(i).filter(|b| b.len > 0) else {
                continue;
            };
            let stream = &file[b.off as usize..(b.off + b.len) as usize];
            let px = usize::from(b.w) * usize::from(b.h);
            for _ in 0..20 {
                let bytes = rp_hal_mem::words_as_bytes_mut(&mut out[..px]);
                let t0 = std::time::Instant::now();
                let _ = rp_inflate::zlib(stream, bytes);
                let t1 = std::time::Instant::now();
                unpaeth4(bytes, usize::from(b.w), usize::from(b.h));
                let t2 = std::time::Instant::now();
                tz += (t1 - t0).as_nanos();
                tp += (t2 - t1).as_nanos();
                n += 1;
            }
        }
        std::println!(
            "per picture on the PC: inflate {} us, unpaeth {} us",
            tz / n / 1000,
            tp / n / 1000
        );
    }

    #[test]
    fn reveal_s_glide_on_the_planes_is_the_2d_path_s_picture_inside_the_window() {
        for light in [false, true] {
            for ms in [17, 150, 300, 480] {
                let (planes, two_d, r) = glide_planes_and_2d(light, ms);
                let mut n = 0;
                let mut b = (W, H, 0, 0);
                for y in usize::from(r.y)..usize::from(r.bottom()) {
                    for x in usize::from(r.x)..usize::from(r.right()) {
                        let (p, q) = (planes[y * W + x], two_d[y * W + x]);
                        let off = (0..4)
                            .any(|k| ((p >> (8 * k)) & 0xFF).abs_diff((q >> (8 * k)) & 0xFF) > 3);
                        if off {
                            n += 1;
                            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
                        }
                    }
                }
                assert_eq!(
                    n, 0,
                    "light {light}, {ms} ms: {n} pixels differ, within {b:?}"
                );
            }
        }
    }

    /// The image lights Weather's page glass once, at the page's resting
    /// phase (`PAGE.y - LAYER_MARGIN`, shell/today's `set_streaks`): at
    /// rest, scrolled to the top, the page's row 0 is there on screen, so
    /// its streaks meet the GPU's under every other window's glass.
    #[test]
    fn the_page_layer_s_streaks_rest_where_the_image_bakes_them() {
        let mut shell = rp_shell::Shell::new(shell_fonts(), rp_shell::Icons::NONE, true);
        shell.use_planes(true);
        shell.set_motion(rp_shell::Motion::Reveal);
        shell.tick(1_000);
        let mut f = rp_draw::Frame::new();
        shell.frame(&mut f);
        shell.input(rp_shell::Input::PenDown { x: 240, y: 150 });
        shell.input(rp_shell::Input::PenUp { x: 240, y: 150 });
        assert_eq!(shell.screen(), rp_shell::Screen::Weather);
        shell.tick(6_000);
        assert!(shell.reveal_window().is_none(), "at rest");
        let v = shell.page_layer().expect("the Now page on the layer");
        assert_eq!(
            i32::from(v.win.y) - i32::from(v.row),
            i32::from(rp_shell::weather_app::PAGE.y) - i32::from(rp_shell::LAYER_MARGIN)
        );
    }

    /// Every letter past ASCII (R1128) draws in all three text sizes: its
    /// pictures whole, its plain letter there, no wider than its row buffers.
    #[test]
    fn every_european_letter_is_in_the_text_fonts() {
        for f in [&fonts::UI, &fonts::LABEL, &fonts::TITLE] {
            for font in [Some(f), f.glow].into_iter().flatten() {
                assert!(fonts::MORE.is_sorted());
                for &c in &fonts::MORE {
                    let mut b = [0u8; 4];
                    let t = char::from_u32(u32::from(c)).unwrap().encode_utf8(&mut b);
                    let l: std::vec::Vec<_> = font.letters(t.as_bytes()).collect();
                    assert_eq!(l.len(), 1, "{t}");
                    let l = l[0].1;
                    assert!(l.whole() && l.w > 0 && usize::from(l.w) <= rp_draw::GLOW_MAX_W);
                    assert_eq!(font.width(t.as_bytes()), u16::from(l.advance), "{t}");
                    let mut row = [0u8; 256];
                    assert!(
                        (0..usize::from(l.h)).all(|y| l.row_into(y, &mut row)),
                        "{t}"
                    );
                }
            }
        }
    }

    /// The typing field (R1140) with accents in it (R1128): the words large,
    /// their end kept in the room there is, and no letter cut in two where
    /// the first of them fade, at every width.
    #[test]
    fn the_typing_field_never_cuts_a_letter_in_two() {
        use rp_app::{Cmd, Frame, Rect, typed};
        let fonts = rp_app::Fonts {
            ui: &fonts::UI,
            label: &fonts::LABEL,
            big: &fonts::BIG,
            num: &fonts::NUM,
            title: &fonts::TITLE,
        };
        let words = "\u{17d}lu\u{165}ou\u{10d}k\u{fd} k\u{16f}\u{148} \u{e9}\u{e8}\u{ea} Stra\u{df}e \u{141}\u{f3}d\u{17a}";
        for light in [false, true] {
            for w in 40..460 {
                let mut f = std::boxed::Box::new(Frame::new());
                let field = typed::Typed {
                    r: Rect::new(10, 60, w, 44),
                    words: words.as_bytes(),
                    hint: b"",
                    on: true,
                    black: false,
                    word: None,
                };
                field.draw(&mut f, &fonts, light);
                let mut shown = std::vec::Vec::new();
                for c in f.cmds() {
                    if let Cmd::Text { text, font, .. } = *c {
                        let t = f.text_of(text);
                        assert!(core::str::from_utf8(t).is_ok(), "{w}: {t:?}");
                        assert!(core::ptr::eq(font, &raw const fonts::TITLE), "{w}: small");
                        shown.extend_from_slice(t);
                    }
                }
                assert!(words.as_bytes().ends_with(&shown), "{w}: its end");
                let room = w - 12 - typed::CURSOR_W - 2;
                assert!(fonts::TITLE.width(&shown) <= room, "{w}: too wide");
                if w == 459 {
                    assert_eq!(shown, words.as_bytes(), "all of it where it fits");
                }
            }
        }
    }

    /// The text a storm's Today frame draws, by day and by night, fits the
    /// glyph memory (384 KiB since the ruling of 2026-11-10): each (font,
    /// colour) pair holds the glyphs it draws (R172: uploaded as first
    /// drawn into 2 KiB chunks), at most one part-filled chunk a pair
    /// beside them. Over it, the frame would evict its own pairs.
    #[test]
    fn the_sky_and_the_screens_fonts_fit_the_glyph_memory() {
        let room = rp_mbx_render::Layout::X51V.glyphs.1;
        for hour in [12, 22] {
            let mut shell = rp_shell::Shell::new(shell_fonts(), rp_shell::Icons::NONE, true);
            shell.set_time(rp_shell::Time {
                hour,
                minute: 0,
                weekday: 0,
                day: 1,
                month: 11,
            });
            let mut wx = *shell.forecast();
            wx.now.sky.wmo = 95;
            wx.now.sky.cover = 100;
            shell.set_forecast(wx);
            shell.preview_sky(true);
            let mut f = rp_draw::Frame::new();
            shell.frame(&mut f);
            let mut pairs: std::vec::Vec<(usize, u32)> = std::vec::Vec::new();
            let mut glyphs: std::vec::Vec<(usize, u32, u8)> = std::vec::Vec::new();
            let mut total = 0;
            for c in f.cmds() {
                if let rp_draw::Cmd::Text {
                    font, color, text, ..
                } = *c
                {
                    let key = (core::ptr::from_ref(font) as usize, color);
                    if !pairs.contains(&key) {
                        pairs.push(key);
                    }
                    for &b in f.text_of(text) {
                        let Some(g) = font.glyphs.get(usize::from(b.wrapping_sub(font.first)))
                        else {
                            continue;
                        };
                        if !glyphs.contains(&(key.0, key.1, b)) {
                            glyphs.push((key.0, key.1, b));
                            total += (usize::from(g.w) * usize::from(g.h) * 4).next_multiple_of(16);
                        }
                    }
                }
            }
            let total = total + 2048 * pairs.len();
            // The renderer's slots (ADR-0023, 32 since R172).
            assert!(pairs.len() <= 16, "{} pairs", pairs.len());
            assert!(total <= room, "at {hour}:00 {total} of {room} bytes");
        }
    }

    /// Every store picture the 2D engine draws fits its picture cache
    /// whole (a bigger one draws nothing: Hourly's 446 x 160 graph, 285 KB,
    /// was never drawn on the 2D path; ui-preview, 2026-11-01).
    #[test]
    fn every_picture_fits_the_2d_engines_cache() {
        let cache = rp_mbx_render::Layout::X51V.images.1;
        let sizes = [
            (rp_shell::Size::Hero.side(), rp_shell::HERO_PIC_H),
            (rp_shell::Size::Mid.side(), rp_shell::Size::Mid.side()),
            (rp_shell::Size::Card.side(), rp_shell::Size::Card.side()),
            (rp_shell::Size::Row.side(), rp_shell::Size::Row.side()),
            rp_shell::weather_app::GRAPH_PIC,
            rp_shell::chart::CHART_PIC,
        ];
        for (w, h) in sizes {
            assert!(
                usize::from(w) * usize::from(h) * 4 <= cache,
                "{w} x {h} is over the cache's {cache} bytes"
            );
        }
        // The chart is painted into the graph's slot.
        let (g, c) = (rp_shell::weather_app::GRAPH_PIC, rp_shell::chart::CHART_PIC);
        assert!(c.0 <= g.0 && c.1 <= g.1);
    }

    /// R629: the contrast dial reaches the icons. At the default step a
    /// picture is byte for byte what it was; at another step each color
    /// channel goes through `from_default`, alpha never; Original undoes
    /// the default curve; setting the same look twice remakes nothing.
    #[test]
    fn icons_follow_the_contrast_dial_and_the_default_is_untouched() {
        let (w, h) = (20u16, 10u16);
        let a: Vec<u32> = (0..u32::from(w) * u32::from(h))
            .map(|i| {
                (0x40 + i % 4 * 0x3F) << 24 | (i * 7 % 256) << 16 | (i * 3 % 256) << 8 | (i % 256)
            })
            .collect();
        let pack = v2_pack(&[(0, 5, w, h, a.clone())]);
        let index = PackIndex::read(&pack).expect("an index");
        let pics = host_store();
        let mut big = vec![0; BIG_WORDS];
        let mut sh = vec![0; Maker::shrink_words()];
        let mut m = Maker::new(&mut big, &mut sh);
        let stream = |b: Big| pack.get(b.off as usize..(b.off + b.len) as usize);
        let hero = |m: &mut Maker| {
            let p = m
                .make(1, &index, Size::Hero, 4, pics, stream)
                .expect("made");
            let px = pics.read(p, <[u32]>::to_vec).unwrap();
            pics.free(p);
            px
        };
        assert!(
            !m.set_look(rp_draw::look::DEFAULT_STEP, false),
            "the default already"
        );
        assert_eq!(hero(&mut m), a, "the default step: today's bytes");
        for (step, original) in [(0, false), (12, false), (3, true)] {
            assert!(m.set_look(step, original));
            assert!(!m.set_look(step, original), "the same look: nothing new");
            let map = rp_draw::look::from_default(step, original);
            let got = hero(&mut m);
            for (g, o) in got.iter().zip(&a) {
                assert_eq!(g >> 24, o >> 24, "alpha kept");
                for sh in [0, 8, 16] {
                    assert_eq!(g >> sh & 0xFF, u32::from(map[(o >> sh & 0xFF) as usize]));
                }
            }
            assert_ne!(
                got, a,
                "step {step} original {original} changes the picture"
            );
        }
        assert!(m.set_look(rp_draw::look::DEFAULT_STEP, false));
        assert_eq!(hero(&mut m), a, "back to the default: today's bytes again");
    }

    /// R973: a card's pack's picture, its packed bytes brought a piece a
    /// pass to the end of the default pack's memory and made a part a pass,
    /// is the one made whole to the pixel, though that memory is emptied (a
    /// game), the default pack comes in under it, or its pack is chosen
    /// again half way; each byte is read once unless it was lost. No room,
    /// or a card gone, is said, never guessed at.
    #[test]
    fn a_card_s_pack_is_made_in_parts_from_the_end_of_the_default_s_memory() {
        let (w, h) = (250u16, 176u16);
        let mut seed = 7u32;
        let mut noise = |_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8 | 0xFF00_0000
        };
        let n = u32::from(w) * u32::from(h);
        let one: Vec<u32> = (0..n).map(&mut noise).collect();
        let two: Vec<u32> = (0..n).map(&mut noise).collect();
        let pack = v2_pack(&[(0, 5, w, h, one), (0, 6, w, h, two)]);
        let index = PackIndex::read(&pack).expect("an index");
        let len = index.big(4).unwrap().len as usize;
        assert!(len > 2 * TAIL_PIECE, "more than two pieces: {len}");
        let pics = host_store();
        let (mut big, mut big2) = (vec![0; BIG_WORDS], vec![0; BIG_WORDS]);
        let mut sh = vec![0; Maker::shrink_words()];
        let mut sh2 = sh.clone();
        let mut whole = Maker::new(&mut big, &mut sh);
        let file = |b: Big| pack.get(b.off as usize..(b.off + b.len) as usize);
        // what happens at a pass: nothing, a game, the default pack coming
        // in beneath, the pack chosen again
        for trouble in 0..4 {
            let mut part = Maker::new(&mut big2, &mut sh2);
            let mut tail = Tail::default();
            let mut room = vec![0xEEu8; len + 1000 + index.big(5).unwrap().len as usize % 997];
            let (mut used, mut read) = (0, 0usize);
            for (icon, size) in [
                (4, Size::Hero),
                (4, Size::Card),
                (5, Size::Card),
                (5, Size::Row),
            ] {
                let mut passes = 0;
                let got = loop {
                    passes += 1;
                    assert!(passes < 400, "{trouble}: never made");
                    if passes % 5 == 3 && passes < 20 {
                        match trouble {
                            1 => {
                                room.fill(0);
                                tail.forget();
                            }
                            2 => {
                                used = (used + 300).min(900);
                                room[..used].fill(0xDD);
                            }
                            3 => {
                                tail.forget();
                                part.forget();
                            }
                            _ => {}
                        }
                    }
                    if let Some(b) = part.needs(1, &index, icon) {
                        let came = tail.bring(1, b, &mut room, used, |off, out| {
                            assert!(out.len() <= TAIL_PIECE);
                            read += out.len();
                            let at = off as usize;
                            out.copy_from_slice(&pack[at..at + out.len()]);
                            true
                        });
                        match came {
                            Brought::In => {}
                            Brought::More => {
                                assert!(tail.coming);
                                continue;
                            }
                            other => panic!("{other:?}"),
                        }
                    }
                    let r: &[u8] = &room;
                    let bytes = |b| tail.bytes(b, r);
                    match part.make_part(1, &index, size, icon, pics, bytes, &mut || false) {
                        Made::Pic(p) => break p,
                        Made::Later => assert!(part.is_part_way() && !tail.coming),
                        Made::None => panic!("{trouble}: {size:?}"),
                    }
                };
                let want = whole.make(1, &index, size, icon, pics, file).unwrap();
                assert!(
                    pics.read(got, <[u32]>::to_vec) == pics.read(want, <[u32]>::to_vec),
                    "{trouble}: {icon} {size:?}"
                );
                pics.free(got);
                pics.free(want);
            }
            if trouble % 2 == 0 {
                let both = len + index.big(5).unwrap().len as usize;
                assert_eq!(read, both, "each byte read once");
            }
            assert!(room[..used].iter().all(|&x| x == 0xDD), "the default's own");
        }
        // No room past the default pack; a card gone.
        let b = index.big(4).unwrap();
        let mut tail = Tail::default();
        let mut room = vec![0u8; len + 10];
        assert_eq!(
            tail.bring(1, b, &mut room, 11, |_, _| true),
            Brought::NoRoom
        );
        assert!(tail.whole && !tail.coming && tail.bytes(b, &room).is_none());
        assert_eq!(tail.bring(1, b, &mut room, 10, |_, _| true), Brought::More);
        assert_eq!(
            tail.bring(1, b, &mut room, 10, |_, _| false),
            Brought::Failed
        );
        assert!(!tail.whole && !tail.coming && tail.bytes(b, &room).is_none());
        assert_eq!(
            tail.bring(1, b, &mut room[..100], 0, |_, _| true),
            Brought::NoRoom
        );
    }

    /// A pack of big pictures only (option C) reads into an index; the
    /// maker inflates a condition once for all its sizes, copies the big
    /// one exactly and makes the others at the shell's sizes; a damaged
    /// stream, a missing condition or a table that lies is refused.
    #[test]
    fn the_maker_decodes_a_big_picture_once_for_every_size() {
        let (w, h) = (200u16, 140u16);
        let a: Vec<u32> = (0..u32::from(w) * u32::from(h))
            .map(|i| 0xFF00_0000 | (i % 200) << 16 | (i / 200) << 8 | 0x40)
            .collect();
        let pack = v2_pack(&[(0, 5, w, h, a.clone()), (1, 5, 2, 2, vec![0; 4])]);
        let index = PackIndex::read(&pack).expect("an index");
        assert_eq!(index.file_len() as usize, pack.len());
        assert!(
            index.big(5).is_none() && index.big(4).is_some(),
            "only the big one"
        );
        let pics = host_store();
        let mut big = vec![0; BIG_WORDS];
        let mut sh = vec![0; Maker::shrink_words()];
        let mut big2 = vec![0; BIG_WORDS];
        let mut sh2 = vec![0; Maker::shrink_words()];
        let mut m = Maker::new(&mut big, &mut sh);
        let stream = |b: Big| pack.get(b.off as usize..(b.off + b.len) as usize);
        for size in Size::ALL {
            let pic = m.make(1, &index, size, 4, pics, stream).expect("made");
            let want = if size == Size::Hero {
                (w, h)
            } else {
                rp_draw::shrink::size(w, h, size.side())
            };
            assert_eq!((pic.w, pic.h), want, "{size:?}");
            if size == Size::Hero {
                assert_eq!(pics.read(pic, <[u32]>::to_vec), Some(a.clone()));
            } else {
                // Opaque in, opaque out; the gradient kept in order.
                let px = pics.read(pic, <[u32]>::to_vec).unwrap();
                assert!(px.iter().all(|p| p >> 24 == 0xFF));
                assert!(px[0] >> 16 & 0xFF < px[usize::from(pic.w) - 1] >> 16 & 0xFF);
            }
        }
        assert_eq!(m.inflates, 1, "one inflate for four sizes");
        // A part at a time, another one asked for amid it: the same
        // pictures to the pixel, no slot left behind.
        let used = pics.used();
        let mut part = Maker::new(&mut big2, &mut sh2);
        for size in [Size::Row, Size::Hero, Size::Card, Size::Mid] {
            let whole = m.make(1, &index, size, 4, pics, stream).unwrap();
            let mut asks = 0;
            let pic = loop {
                asks += 1;
                if asks == 2 {
                    let other =
                        part.make_part(1, &index, Size::Mid, 6, pics, stream, &mut || false);
                    assert_eq!(other, Made::None);
                }
                match part.make_part(1, &index, size, 4, pics, stream, &mut || false) {
                    Made::Pic(p) => break p,
                    Made::Later => assert!(part.is_part_way() && asks < 200),
                    Made::None => panic!("{size:?}"),
                }
            };
            assert_eq!(asks > 1, size != Size::Hero, "{size:?}: {asks}");
            assert_eq!(
                pics.read(pic, <[u32]>::to_vec),
                pics.read(whole, <[u32]>::to_vec),
                "{size:?}"
            );
            pics.free(pic);
            pics.free(whole);
        }
        assert_eq!((part.inflates, pics.used()), (1, used));
        // forgotten part way: its slot back at the next make
        while part.make_part(1, &index, Size::Card, 4, pics, stream, &mut || false) != Made::Later {
        }
        part.give_up(pics);
        assert!(!part.is_part_way() && pics.used() == used);
        while part.make_part(1, &index, Size::Card, 4, pics, stream, &mut || false) != Made::Later {
        }
        part.forget();
        let p = part.make(1, &index, Size::Hero, 4, pics, stream).unwrap();
        pics.free(p);
        assert_eq!(pics.used(), used);
        // Another pack's tag inflates again; a condition it lacks is none.
        assert!(m.make(2, &index, Size::Row, 4, pics, stream).is_some());
        assert_eq!(m.inflates, 2);
        assert!(m.make(2, &index, Size::Row, 6, pics, stream).is_none());
        // A damaged stream: none, never a fault, and nothing held.
        let mut bad = pack.clone();
        let b4 = index.big(4).unwrap();
        bad[(b4.off + b4.len / 2) as usize] ^= 0x5A;
        m.forget();
        let s2 = |b: Big| bad.get(b.off as usize..(b.off + b.len) as usize);
        assert!(m.make(3, &index, Size::Card, 4, pics, s2).is_none());
        // Tables that lie: a picture over the hero's box, an id past 22.
        let mut over = pack.clone();
        over[PACK_HEAD + 2..PACK_HEAD + 4].copy_from_slice(&251u16.to_le_bytes());
        assert!(PackIndex::read(&over).is_none());
        let mut tall = pack.clone();
        tall[PACK_HEAD + 4..PACK_HEAD + 6].copy_from_slice(&177u16.to_le_bytes());
        assert!(
            PackIndex::read(&tall).is_none(),
            "taller than the hero's box"
        );
        let mut id = pack.clone();
        id[PACK_HEAD + 1] = 23;
        assert!(PackIndex::read(&id).is_none());
        assert!(PackIndex::read(&pack[..PACK_HEAD + 5]).is_none());
    }

    /// A pack of these pictures, `(kind, id, w, h, pixels)`, as the build
    /// makes it (each picture Paeth-filtered and its own stream).
    fn v2_pack(pics: &[(u8, u8, u16, u16, Vec<u32>)]) -> Vec<u8> {
        let mut f = PACK_MAGIC.to_vec();
        let words: usize = pics.iter().map(|p| p.4.len()).sum();
        f.extend([PACK_VERSION, pics.len() as u8, 0, 0]);
        f.extend((words as u32).to_le_bytes());
        let streams: Vec<Vec<u8>> = pics
            .iter()
            .map(|(_, _, w, _, px)| {
                let raw: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
                let stride = usize::from(*w) * 4;
                let at = |i: isize| if i < 0 { 0 } else { raw[i as usize] };
                let filtered: Vec<u8> = (0..raw.len())
                    .map(|i| {
                        let (y, x) = (i / stride, i % stride);
                        let a = if x >= 4 { at(i as isize - 4) } else { 0 };
                        let b = if y > 0 { at((i - stride) as isize) } else { 0 };
                        let c = if x >= 4 && y > 0 {
                            at((i - stride - 4) as isize)
                        } else {
                            0
                        };
                        raw[i].wrapping_sub(rp_inflate::paeth(a, b, c))
                    })
                    .collect();
                rp_inflate::pack::zlib(&filtered)
            })
            .collect();
        for ((k, id, w, h, _), st) in pics.iter().zip(&streams) {
            f.extend([*k, *id]);
            f.extend(w.to_le_bytes());
            f.extend(h.to_le_bytes());
            f.extend((st.len() as u32).to_le_bytes());
        }
        for st in streams {
            f.extend(st);
        }
        f
    }

    /// A store with a slot for every condition at every size (leaked: it
    /// lives for the test, as the image's lives for the run).
    fn host_store() -> &'static Pics<'static> {
        let classes: Vec<(u16, u16, u8)> =
            Size::ALL.iter().map(|z| (z.side(), z.side(), 22)).collect();
        Box::leak(Box::new(Pics::new(
            Box::leak(vec![0; Pics::words(&classes)].into_boxed_slice()),
            &classes,
        )))
    }

    /// A pack of three conditions' big pictures (gradients of their own),
    /// every size made by the maker into a store of its own (handed to the
    /// renderers that draw them), as the image makes them.
    fn host_icons_in() -> (rp_shell::Icons, &'static Pics<'static>) {
        let big = |id: u32, w: u16, h: u16| -> Vec<u32> {
            (0..u32::from(w) * u32::from(h))
                .map(|i| {
                    0xFF00_0000 | (i % u32::from(w)) << 16 | (i / u32::from(w)) << 8 | (id * 40)
                })
                .collect()
        };
        let pack = v2_pack(&[
            (0, 3, 250, 174, big(3, 250, 174)),
            (0, 4, 200, 176, big(4, 200, 176)),
            (0, 17, 176, 176, big(17, 176, 176)),
        ]);
        let pics = host_store();
        let mut b = vec![0; BIG_WORDS];
        let mut sh = vec![0; Maker::shrink_words()];
        let icons = make_all(&pack, pics, &mut Maker::new(&mut b, &mut sh));
        (icons, pics)
    }

    fn host_icons() -> rp_shell::Icons {
        host_icons_in().0
    }

    /// Every sky test's big picture is made in the image's own store
    /// (`PIC_CLASSES`) at the pictures' real sizes, the sample forecast
    /// shown (the user on the X51v, 2026-12-02, run today-0012: the sky
    /// test's hero icon gone). Pictures at real sizes: a smaller one takes
    /// a larger free slot when its own class is full (`Pics::alloc`).
    #[test]
    fn every_sky_test_gets_its_big_picture_in_the_real_store() {
        let pics: &'static Pics<'static> = Box::leak(Box::new(Pics::new(
            Box::leak(vec![0; Pics::words(&PIC_CLASSES)].into_boxed_slice()),
            &PIC_CLASSES,
        )));
        let mut shell = rp_shell::Shell::new(shell_fonts(), rp_shell::Icons::NONE, true);
        let mut k = Keeper::new();
        let at_size = |size: Size, _: usize, p: &Pics| {
            let h = if size == Size::Hero {
                rp_shell::HERO_PIC_H
            } else {
                size.side()
            };
            p.alloc(size.side(), h)
        };
        let settle = |shell: &mut rp_shell::Shell, k: &mut Keeper| {
            let mut missing = Vec::new();
            for _ in 0..200 {
                match k.step(shell, pics, 0, at_size) {
                    Kept::Idle => return missing,
                    Kept::Missing(z, i) => missing.push((z, i)),
                    _ => {}
                }
            }
            panic!("the keeper never settled");
        };
        assert_eq!(
            settle(&mut shell, &mut k),
            vec![],
            "the forecast's pictures"
        );
        for test in 1..6 {
            shell.next_sky_test();
            let missing = settle(&mut shell, &mut k);
            let want = shell.wanted();
            for hero in (0..22).filter(|&i| want.has(Size::Hero, i)) {
                assert!(
                    shell.pic(Size::Hero, hero).is_some(),
                    "sky test {test}: no big picture for condition {hero}; missing {missing:?}; {} of {} slots used",
                    pics.used(),
                    pics.slots()
                );
            }
        }
    }

    /// The Keeper makes what the screens show and nothing else, a picture
    /// a step; a new pack replaces each in turn, the old one shown until
    /// then; what no screen shows any more is given back; a picture the
    /// pack lacks is tried once.
    #[test]
    fn the_keeper_keeps_exactly_what_the_screens_show() {
        let pics = host_store();
        let mut shell = rp_shell::Shell::new(shell_fonts(), rp_shell::Icons::NONE, true);
        let want = shell.wanted();
        let img: &'static Image = Box::leak(Box::new(Image {
            w: 2,
            h: 2,
            px: Box::leak(vec![0xFF00_0000; 4].into_boxed_slice()),
        }));
        let mut k = Keeper::new();
        let mut made = 0;
        let mut order = Vec::new();
        let pack_of = |pack: u32| {
            move |_: Size, _: usize, p: &Pics| {
                let pic = store_copy(img, p)?;
                p.write(pic, |px| px[0] = pack);
                Some(pic)
            }
        };
        loop {
            match k.step(&mut shell, pics, 0, pack_of(0)) {
                Kept::Made(z, _) => {
                    made += 1;
                    order.push(z);
                }
                Kept::Idle => break,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(made, want.count());
        assert_eq!(pics.used() as u32, want.count());
        // The Today screen's pictures (big, cards) before the app's.
        let today = order
            .iter()
            .take_while(|z| matches!(z, Size::Hero | Size::Card))
            .count();
        assert_eq!(
            today as u32,
            want.0[0].count_ones() + want.0[2].count_ones()
        );
        for size in Size::ALL {
            for i in 0..22 {
                assert_eq!(shell.pic(size, i).is_some(), want.has(size, i));
            }
        }
        // Pack 1: each replaced in turn, the rest still pack 0's.
        let hero = (0..22).find(|&i| want.has(Size::Hero, i)).unwrap();
        let old = shell.pic(Size::Hero, hero).unwrap();
        assert_eq!(
            k.step(&mut shell, pics, 1, pack_of(1)),
            Kept::Made(Size::Hero, hero)
        );
        let new = shell.pic(Size::Hero, hero).unwrap();
        assert!(!pics.is_live(old) && pics.is_live(new));
        assert_eq!(pics.read(new, |px| px[0]), Some(1));
        let mut n = 1;
        while k.step(&mut shell, pics, 1, pack_of(1)) != Kept::Idle {
            n += 1;
        }
        assert_eq!(n, want.count());
        assert_eq!(pics.used() as u32, want.count(), "every old one given back");
        // A forecast with other skies: what no screen shows goes.
        let mut wx = rp_weather::sample();
        wx.now.sky = wx.days[3].sky;
        for h in &mut wx.hours {
            h.sky = wx.now.sky;
        }
        shell.set_forecast(wx);
        let mut freed = 0;
        loop {
            match k.step(&mut shell, pics, 1, pack_of(1)) {
                Kept::Freed(..) => freed += 1,
                Kept::Idle => break,
                _ => {}
            }
        }
        assert!(freed > 0);
        assert_eq!(pics.used() as u32, shell.wanted().count());
        // A pack without pictures: tried once each, none, never a loop.
        let mut misses = 0;
        loop {
            match k.step(&mut shell, pics, 2, |_, _, _| Made::None) {
                Kept::Missing(..) => misses += 1,
                Kept::Idle => break,
                _ => {}
            }
        }
        assert_eq!(misses, shell.wanted().count());
        assert_eq!(pics.used(), 0);
    }

    /// The build's radar map (the canned relay's) is a layered map that
    /// unpacks, has both water and land, and colours in every look; damage
    /// is refused.
    #[test]
    fn the_radar_map_unpacks_and_colours_in_every_look() {
        use rp_weather::maplayers::{self, Look};
        let packed = include_bytes!(concat!(env!("OUT_DIR"), "/radar.zz"));
        let mut layers = vec![0u8; maplayers::BYTES];
        assert_eq!(maplayers::unpack(packed, &mut layers), Ok(()));
        let land = &layers[..W * MAP_H];
        let (water, ground) = (
            land.iter().filter(|&&l| l == 0).count(),
            land.iter().filter(|&&l| l == 255).count(),
        );
        assert!(water > 1000 && ground > 1000, "both: {water} {ground}");
        let mut map = vec![0u32; W * MAP_H];
        for look in [Look::Night, Look::Paper, Look::Ink] {
            maplayers::colour(&layers, look, &mut map);
            assert!(map.iter().all(|c| c >> 24 == 0xFF), "{look:?} opaque");
        }
        let mut bad = packed.to_vec();
        let mid = bad.len() / 3;
        bad[mid] ^= 0x40;
        assert!(maplayers::unpack(&bad, &mut layers).is_err());
    }

    /// Every notice fits its area in the real font (a wider one is drawn
    /// past what it marks changed and left behind).
    #[test]
    fn every_notice_fits_between_the_softkeys() {
        let ui = shell_fonts().ui;
        let wide: Vec<_> = rp_shell::NOTICES
            .iter()
            .map(|n| (n, ui.width(n.as_bytes())))
            .filter(|(_, w)| *w > rp_shell::NOTICE_W)
            .collect();
        assert!(wide.is_empty(), "over {}: {wide:?}", rp_shell::NOTICE_W);
    }

    /// The map's packed pictures unpack to `radio-map.planes` byte for
    /// byte; damage is an error or other bytes, never a fault.
    #[test]
    fn the_radio_maps_pictures_unpack_as_made() {
        let raw = include_bytes!("../../core/src/radio-map.planes");
        let mut out = vec![0u8; rp_shell::radio_map::BYTES];
        assert_eq!(unpack_radio_map(RADIO_MAP_PACKED, &mut out), Ok(()));
        assert!(out == raw[..]);
        let mut bad = RADIO_MAP_PACKED.to_vec();
        let n = bad.len() / 2;
        bad[n] ^= 0x55;
        assert!(unpack_radio_map(&bad, &mut out).is_err() || out != raw[..]);
        assert!(unpack_radio_map(RADIO_MAP_PACKED, &mut out[..1000]).is_err());
    }

    /// The packed clouds unpack to `sky-cloud.alpha` byte for byte, and the
    /// glyphs made of them are the built-in font's: the X51v draws the
    /// clouds the PC's tests draw. Damage is refused.
    #[test]
    fn the_packed_clouds_unpack_to_the_built_in_clouds() {
        let raw = include_bytes!("../../core/src/sky-cloud.alpha");
        let mut out = vec![0u8; rp_shell::sky::CLOUD_BYTES];
        assert_eq!(unpack_clouds(CLOUDS_PACKED, &mut out), Ok(()));
        assert!(out == raw[..], "unpacked clouds differ");
        let leaked: &'static [u8] = Box::leak(out.into_boxed_slice());
        let all: &'static [u8; rp_shell::sky::CLOUD_BYTES] = leaked.try_into().unwrap();
        let made = rp_shell::sky::cloud_glyphs(all);
        let built = rp_shell::sky::CLOUDS.glyphs;
        assert_eq!(made.len(), built.len());
        for (m, b) in made.iter().zip(built) {
            assert_eq!(
                (m.w, m.h, m.left, m.top, m.advance, m.sub, m.cover),
                (b.w, b.h, b.left, b.top, b.advance, b.sub, b.cover)
            );
        }
        let mut bad = CLOUDS_PACKED.to_vec();
        let mid = bad.len() / 2;
        bad[mid] ^= 0x10;
        let mut out = vec![0u8; rp_shell::sky::CLOUD_BYTES];
        assert!(unpack_clouds(&bad, &mut out).is_err() || out != raw[..]);
        assert!(unpack_clouds(CLOUDS_PACKED, &mut out[..1000]).is_err());
    }

    /// The large clouds unpack byte for byte; damage and a wrong size are
    /// refused (R1274).
    #[test]
    fn the_packed_large_clouds_unpack_to_the_built_in_ones() {
        let raw = include_bytes!("../../core/src/sky-large.alpha");
        let mut out = vec![0u8; rp_shell::sky::LARGE_BYTES];
        assert_eq!(unpack_large(LARGE_PACKED, &mut out), Ok(()));
        assert!(out == raw[..], "unpacked clouds differ");
        let mut bad = LARGE_PACKED.to_vec();
        let mid = bad.len() / 2;
        bad[mid] ^= 0x10;
        assert!(unpack_large(&bad, &mut out).is_err() || out != raw[..]);
        assert!(unpack_large(LARGE_PACKED, &mut out[..1000]).is_err());
    }

    /// The image's own packed wallpaper unpacks to the planes it was made
    /// from, byte for byte; damage is refused.
    #[test]
    fn the_packed_wallpaper_unpacks_to_its_planes() {
        let packed = include_bytes!(concat!(env!("OUT_DIR"), "/wallpaper.rppl"));
        let raw = include_bytes!(concat!(env!("OUT_DIR"), "/wallpaper.yuv"));
        let mut out = vec![0u8; WALLPAPER_BYTES];
        assert_eq!(unpack_wallpaper(packed, &mut out), Ok(()));
        assert!(out == raw[..], "unpacked planes differ");
        let mut bad = packed.to_vec();
        let mid = bad.len() / 2;
        bad[mid] ^= 0x10;
        assert!(unpack_wallpaper(&bad, &mut out).is_err());
        assert!(unpack_wallpaper(packed, &mut out[..1000]).is_err());
    }

    #[test]
    fn the_pictures_filter_undoes_exactly() {
        // A 5 x 3 picture of 4-byte pixels, filtered as the build does.
        let (w, h) = (5, 3);
        let px: Vec<u8> = (0..w * h * 4).map(|i| (i * 37 % 251) as u8).collect();
        let stride = w * 4;
        let mut f = px.clone();
        for i in 0..px.len() {
            let (x, y) = (i % stride, i / stride);
            let a = if x >= 4 { px[i - 4] } else { 0 };
            let b = if y > 0 { px[i - stride] } else { 0 };
            let c = if x >= 4 && y > 0 {
                px[i - stride - 4]
            } else {
                0
            };
            f[i] = px[i].wrapping_sub(rp_inflate::paeth(a, b, c));
        }
        unpaeth4(&mut f, w, h);
        assert_eq!(f, px);
    }

    #[test]
    fn the_probe_tells_repeating_from_zeros() {
        // Repeating the top bits: white stays white; zeros: it doesn't.
        assert_eq!(widened(0xFFFF), (0xFF_FFFF, 0xF8_FCF8));
        assert_eq!(widened(0), (0, 0));
        let rep = classify(|i| widened(probe_pixel(i)).0);
        let zero = classify(|i| widened(probe_pixel(i)).1);
        assert_eq!(rep.replicated + rep.either, PROBE_PIXELS as u32);
        assert_eq!(zero.zero_filled + zero.either, PROBE_PIXELS as u32);
        assert!(
            rep.replicated > 50 && zero.zero_filled > 50,
            "{rep:?} {zero:?}"
        );
        let odd = classify(|_| 0x12_3456);
        assert_eq!(odd.other, PROBE_PIXELS as u32);
        assert_eq!(odd.first_other, Some((probe_pixel(0), 0x12_3456)));
    }

    /// The 16-bit wallpaper holds only colours RGB565 can hold (as the
    /// engine would show them, top bits repeated) and, dithered, keeps
    /// the picture's average: a smooth gradient's 16 x 16 blocks within a
    /// level of the full-depth picture's (a block's error partly leaves it
    /// across its edges, so smaller blocks drift more).
    #[test]
    fn the_16_bit_wallpaper_is_rgb565_and_keeps_the_average() {
        use rp_mbx_render::model::{self, Bus, Mem};
        use rp_mbx_render::{Layout, Mbx2dRenderer, STRIDE16, to565};

        // A slow diagonal gradient in every channel (luma, then U and V).
        let mut wall = vec![0u8; W * H * 3 / 2];
        for y in 0..H {
            for x in 0..W {
                wall[y * W + x] = (40 + (x + y) * 160 / (W + H)) as u8;
            }
        }
        for (i, b) in wall[W * H..].iter_mut().enumerate() {
            *b = (110 + (i % (W / 2)) * 40 / (W / 2)) as u8;
        }
        let read = |depth| {
            let mut px = Vec::with_capacity(W * H);
            wallpaper_rows(&wall, depth, &mut WallScratch::new(), |_, row| {
                px.extend_from_slice(row);
            });
            px
        };
        let full = read(Depth::Full);
        let low = read(Depth::Rgb565);
        // The renderer keeps the 16-bit rows exactly (RGB565, the top bits).
        let mem = model::memory();
        let mut r = Mbx2dRenderer::new(
            Bus::new(mem.clone()),
            Mem(mem.clone()),
            Layout::X51V,
            || 0,
            1,
        );
        load_wallpaper(&mut r, &wall, Depth::Rgb565, &mut WallScratch::new());
        let at = Layout::X51V.wallpaper;
        let m = mem.borrow();
        for (i, &p) in low.iter().enumerate() {
            let a = at + (i / W) * STRIDE16 + (i % W) * 2;
            let kept = u16::from_le_bytes([m[a], m[a + 1]]);
            assert_eq!(kept, to565(p), "pixel {i}");
            assert_eq!(
                model::widen(kept),
                p | 0xFF00_0000,
                "pixel {i} widened back"
            );
        }
        for &p in &low {
            let r5 = (p >> 19) & 31;
            let g6 = (p >> 10) & 63;
            let b5 = (p >> 3) & 31;
            let as565 = (r5 << 11 | g6 << 5 | b5) as u16;
            assert_eq!(
                p & 0xFF_FFFF,
                widened(as565).0,
                "{p:08x} isn't a 16-bit colour"
            );
        }
        for by in (0..H).step_by(16) {
            for bx in (0..W).step_by(16) {
                for sh in [16, 8, 0] {
                    let sum = |v: &[u32]| -> i64 {
                        (0..16)
                            .flat_map(|dy| (0..16).map(move |dx| (by + dy) * W + bx + dx))
                            .map(|i| i64::from((v[i] >> sh) & 0xFF))
                            .sum()
                    };
                    let d = (sum(&low) - sum(&full)).abs();
                    assert!(
                        d <= 256,
                        "block ({bx}, {by}) channel {sh}: off by {d} / 256"
                    );
                }
            }
        }
    }

    #[test]
    fn latency_summary() {
        let mut l = Latency::new();
        assert_eq!(l.summary(), (0, 0, 0));
        for us in [30_000, 10_000, 20_000] {
            l.add(us);
        }
        assert_eq!(l.summary(), (3, 20_000, 30_000));
        for _ in 0..KEPT * 2 {
            l.add(1);
        }
        let (n, _, worst) = l.summary();
        assert_eq!((n, worst), (3 + 2 * KEPT as u32, 30_000));
    }

    /// How much darker than the reference the 2700G may draw before a
    /// difference counts: it cuts both of a blend's products before the sum
    /// (R135, measured on the X51v), the reference after it, so it is never
    /// brighter for it. The brighter side has no allowance.
    const CUT_LOW: u8 = 2;

    /// The Today screen through the GPU renderer (on the engine model)
    /// against the CPU renderer's layer over the same wallpaper, frame
    /// after frame through a tap on Start, the menu and back: within 3
    /// per channel (the engine weighs alpha out of 256 and truncates each
    /// blend; the CPU rounds out of 255 and mixes once).
    #[test]
    fn gpu_today_matches_the_cpu_renderer() {
        use rp_draw::{Frame, Renderer};
        use rp_drv_mbx_display::scanout::mix;
        use rp_gfx::layer::{Layer, PlaneFormat};
        use rp_gfx::render::CpuRenderer;
        use rp_mbx_render::model::{self, Bus, Mem};
        use rp_mbx_render::{Layout, Mbx2dRenderer, PICTURE_BYTES, STRIDE, STRIDE16};
        use rp_shell::{Input, Shell};

        // A wallpaper with every channel moving: luma, then U and V.
        let mut wall = vec![0u8; W * H * 3 / 2];
        for (i, b) in wall.iter_mut().enumerate() {
            *b = (16 + (i * 7 + i / W * 3) % 220) as u8;
        }
        // The wallpaper as the renderer keeps it (16 bits, dithered once).
        let mut wall16 = Vec::with_capacity(W * H);
        wallpaper_rows(&wall, Depth::Rgb565, &mut WallScratch::new(), |_, row| {
            wall16.extend_from_slice(row);
        });
        let rgb = |x: usize, y: usize| {
            let p = wall16[y * W + x];
            ((p >> 16) as u8, (p >> 8) as u8, p as u8)
        };
        let mem = model::memory();
        let mut gpu = Mbx2dRenderer::new(
            Bus::new(mem.clone()),
            Mem(mem.clone()),
            Layout::X51V,
            || 0,
            1,
        );
        show_gpu(&mut gpu, &wall, |_| {}, &mut WallScratch::new());
        // The CPU's reference has no frost (it draws the Weather pages,
        // whose glass is the window's): the frost restarted, so the engine
        // clears its panels to the sharp wallpaper as the reference does.
        // The frost's own path: mbx-render's
        // `aero_glass_reads_the_frost_once_it_is_whole`.
        gpu.frost_row(0, &[0; W]);
        gpu.dither = false;
        let mut work = vec![0u8; PICTURE_BYTES];
        let mut plane = vec![0u8; PICTURE_BYTES];
        let (icons, pics) = host_icons_in();
        gpu.set_pics(pics);
        let mut shell = Shell::new(shell_fonts(), icons, true);
        // The emulator's run showed this; frames differ by their text.
        shell.set_time(rp_shell::Time {
            hour: 12,
            minute: 43,
            weekday: 2,
            day: 13,
            month: 10,
        });
        let mut f = Frame::new();
        let s = rp_shell::START;
        let (sx, sy) = (s.x + s.w / 2, s.y + s.h / 2);
        let mut steps = vec![
            None,
            Some(Input::PenDown { x: sx, y: sy }),
            Some(Input::PenUp { x: sx, y: sy }),
            Some(Input::Key(rp_shell::Key::Down)),
            Some(Input::Key(rp_shell::Key::Home)),
        ];
        // The menu opened and closed again and again: from the third time
        // its areas come from the renderer's cache, and must still match.
        for _ in 0..3 {
            for _ in 0..2 {
                steps.push(Some(Input::PenDown { x: sx, y: sy }));
                steps.push(Some(Input::PenUp { x: sx, y: sy }));
            }
        }
        let mut hits = 0;
        for (k, step) in steps.into_iter().enumerate() {
            if let Some(e) = step {
                shell.input(e);
            }
            shell.frame(&mut f);
            gpu.draw(&f);
            assert!(gpu.poll());
            hits += gpu.last.cache_hits;
            let layer = Layer::in_bytes(&mut work, W as u32, H as u32).unwrap();
            let mut cpu = CpuRenderer::new(layer, &mut plane, STRIDE, PlaneFormat::Argb8888);
            cpu.set_pics(pics);
            cpu.draw(&f);
            let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
            let base = ((scadr & 0x7F_FFFF) * 16) as usize;
            let m = mem.borrow();
            let (mut worst, mut over2) = (0u8, 0usize);
            for y in 0..H {
                for x in 0..W {
                    let at = (y * W + x) * 4;
                    let l = u32::from_le_bytes(plane[at..at + 4].try_into().unwrap());
                    let s = base + y * STRIDE16 + x * 2;
                    let g = model::widen(u16::from_le_bytes([m[s], m[s + 1]]));
                    let (wr, wg, wb) = rgb(x, y);
                    let a = (l >> 24) as u8;
                    for (sh, w, bits) in [(16, wr, 5), (8, wg, 6), (0, wb, 5)] {
                        // The screen is the composition truncated: how far
                        // the reference lies outside the truncated step.
                        let want = mix((l >> sh) as u8, w, a);
                        let lost = 8 - bits;
                        let lo = ((g >> sh) as u8 >> lost) << lost;
                        let hi = lo | ((1u8 << lost) - 1);
                        let d = if want < lo {
                            lo - want
                        } else {
                            want.saturating_sub(hi).saturating_sub(CUT_LOW)
                        };
                        worst = worst.max(d);
                        over2 += usize::from(d > 2);
                    }
                }
            }
            // Measured at 32 bits: 3 at worst, in about a dozen of 921,600
            // channel values a frame, where glass is stacked on glass (each
            // engine blend truncates; the CPU composes the layer once).
            // With the weather icons baked in (local builds; CI builds
            // without them), 114 or 152 a frame, still 3 at worst: their
            // see-through edges over the glass are one more truncating blend
            // (2026-10-17). Now the screen is RGB565: the reference must lie
            // in (or within 3 of) the step the screen shows.
            assert!(
                worst <= 3 && over2 < 256,
                "step {k}: worst {worst}, {over2} channels off by more than 2"
            );
        }
        assert_eq!(gpu.stalls, 0);
        assert!(hits >= 4, "cache hits {hits}");
    }

    /// The glass settings changed while Today is up (kit os-0023): on the
    /// 2700G's path every pane of the very next frame is the new
    /// setting's, the weather hero's included: the screen matches the
    /// CPU's reference drawn fresh at each setting, in both looks, with no
    /// stale pane from the renderer's caches.
    #[test]
    fn gpu_today_follows_the_glass_settings_in_the_next_frame() {
        use rp_draw::{Frame, Renderer};
        use rp_drv_mbx_display::scanout::mix;
        use rp_gfx::layer::{Layer, PlaneFormat};
        use rp_gfx::render::CpuRenderer;
        use rp_mbx_render::model::{self, Bus, Mem};
        use rp_mbx_render::{Layout, Mbx2dRenderer, PICTURE_BYTES, STRIDE, STRIDE16};
        use rp_shell::Shell;
        use rp_shell::glass::{GRID, Grid, NO_SET, make};

        let mut wall = vec![0u8; W * H * 3 / 2];
        for (i, b) in wall.iter_mut().enumerate() {
            *b = (16 + (i * 7 + i / W * 3) % 220) as u8;
        }
        let mut wall16 = Vec::with_capacity(W * H);
        wallpaper_rows(&wall, Depth::Rgb565, &mut WallScratch::new(), |_, row| {
            wall16.extend_from_slice(row);
        });
        let mem = model::memory();
        let mut gpu = Mbx2dRenderer::new(
            Bus::new(mem.clone()),
            Mem(mem.clone()),
            Layout::X51V,
            || 0,
            1,
        );
        show_gpu(&mut gpu, &wall, |_| {}, &mut WallScratch::new());
        gpu.frost_row(0, &[0; W]);
        gpu.dither = false;
        let mut work = vec![0u8; PICTURE_BYTES];
        let mut plane = vec![0u8; PICTURE_BYTES];
        let (icons, pics) = host_icons_in();
        gpu.set_pics(pics);
        let mut shell = Shell::new(shell_fonts(), icons, true);
        let sets = make(Box::leak(Box::new(Grid {
            sets: [NO_SET; GRID],
            glows: rp_shell::glass::NO_GLOWS,
        })));
        shell.give_glass(Some(sets));
        let mut f = Frame::new();
        let mut settings = vec![None];
        for light in [false, true] {
            for (tints, glass) in [
                ([20u8, 80u8], 30u8),
                ([80, 20], 90),
                ([50, 50], 50),
                ([0, 100], 0),
            ] {
                settings.push(Some((light, tints, glass)));
            }
        }
        for (k, set) in settings.into_iter().enumerate() {
            if let Some((light, tints, glass)) = set {
                let mut sys = shell.system();
                sys.tints = tints;
                sys.glass = glass;
                sys.light = if light {
                    rp_app::system::Light::Light
                } else {
                    rp_app::system::Light::Dark
                };
                shell.set_system(sys);
            }
            shell.frame(&mut f);
            gpu.draw(&f);
            assert!(gpu.poll());
            let layer = Layer::in_bytes(&mut work, W as u32, H as u32).unwrap();
            let mut cpu = CpuRenderer::new(layer, &mut plane, STRIDE, PlaneFormat::Argb8888);
            cpu.set_pics(pics);
            // the reference: the same frame (a settings change draws the
            // whole screen again) by the CPU
            cpu.draw(&f);
            let scadr = gpu.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
            let base = ((scadr & 0x7F_FFFF) * 16) as usize;
            let m = mem.borrow();
            let (mut worst, mut over2, mut first) = (0u8, 0usize, None);
            for y in 0..H {
                for x in 0..W {
                    let at = (y * W + x) * 4;
                    let l = u32::from_le_bytes(plane[at..at + 4].try_into().unwrap());
                    let s = base + y * STRIDE16 + x * 2;
                    let g = model::widen(u16::from_le_bytes([m[s], m[s + 1]]));
                    let p = wall16[y * W + x];
                    let a = (l >> 24) as u8;
                    for (sh, bits) in [(16, 5), (8, 6), (0, 5)] {
                        let want = mix((l >> sh) as u8, (p >> sh) as u8, a);
                        let lost = 8 - bits;
                        let lo = ((g >> sh) as u8 >> lost) << lost;
                        let hi = lo | ((1u8 << lost) - 1);
                        let d = if want < lo {
                            lo - want
                        } else {
                            want.saturating_sub(hi).saturating_sub(CUT_LOW)
                        };
                        worst = worst.max(d);
                        if d > 2 {
                            over2 += 1;
                            first.get_or_insert((x, y, want, lo));
                        }
                    }
                }
            }
            // A stale pane is off by tens of levels over thousands of
            // pixels; the engine's truncating blends by a few (measured:
            // 4 at worst, under a hundred channels a frame).
            println!("setting {k} ({set:?}): worst {worst}, {over2} over 2, first {first:?}");
            assert!(
                worst <= 6 && over2 < 512,
                "setting {k} ({set:?}): worst {worst}, {over2} channels off by more than 2, the first at {first:?}"
            );
        }
        assert_eq!(gpu.stalls, 0);
    }

    /// What each frame of opening and closing the Start menu costs the
    /// CPU: atlases built, pictures uploaded, mid-frame waits, words queued.
    #[test]
    fn menu_frames_cost() {
        use rp_draw::{Frame, Renderer};
        use rp_mbx_render::model::{self, Bus, Mem};
        use rp_mbx_render::{Layout, Mbx2dRenderer};
        use rp_shell::{Input, Shell};

        let wall = vec![128u8; W * H * 3 / 2];
        let mem = model::memory();
        let mut gpu = Mbx2dRenderer::new(
            Bus::new(mem.clone()),
            Mem(mem.clone()),
            Layout::X51V,
            || 0,
            1,
        );
        show_gpu(&mut gpu, &wall, |_| {}, &mut WallScratch::new());
        let (icons, pics) = host_icons_in();
        gpu.set_pics(pics);
        let mut shell = Shell::new(shell_fonts(), icons, true);
        let mut f = Frame::new();
        let s = rp_shell::START;
        let (sx, sy) = (s.x + s.w / 2, s.y + s.h / 2);
        let mut steps = vec![("first", None)];
        for _ in 0..3 {
            steps.push(("start down", Some(Input::PenDown { x: sx, y: sy })));
            steps.push(("start up (menu)", Some(Input::PenUp { x: sx, y: sy })));
            steps.push(("start down", Some(Input::PenDown { x: sx, y: sy })));
            steps.push(("start up (close)", Some(Input::PenUp { x: sx, y: sy })));
        }
        for (name, step) in steps {
            if let Some(e) = step {
                shell.input(e);
            }
            if !shell.needs_frame() {
                eprintln!("{name}: no frame");
                continue;
            }
            shell.frame(&mut f);
            gpu.draw(&f);
            assert!(gpu.poll());
            let t = gpu.last;
            eprintln!(
                "{name}: rects {}, forward {}, hits {}, stores {}, bg {}, atlases {}, images {}, waits {}, words {}, blits {}, px copy {} blend {} text {} dither {}",
                t.rects,
                t.forward,
                t.cache_hits,
                t.cache_stores,
                t.background,
                t.atlases,
                t.images,
                t.waits,
                t.words,
                t.blits,
                t.px_copy,
                t.px_blend,
                t.px_text,
                t.px_dither
            );
        }
    }

    #[test]
    fn a_page_key_changes_with_anything_drawn() {
        let mut s = rp_shell::Shell::new(shell_fonts(), host_icons(), true);
        let mut f = rp_draw::Frame::new();
        s.page_band(1, &mut f, 0, PAGE_BAND);
        let a = frame_key(&f, KEY_START);
        s.page_band(1, &mut f, 0, PAGE_BAND);
        assert_eq!(frame_key(&f, KEY_START), a, "the same list, the same key");
        s.page_band(1, &mut f, PAGE_BAND, PAGE_BAND);
        assert_ne!(frame_key(&f, KEY_START), a, "another band");
        let b = frame_key(&f, KEY_START);
        s.page_band(2, &mut f, PAGE_BAND, PAGE_BAND);
        assert_ne!(frame_key(&f, KEY_START), b, "another page");
    }

    /// R1151: a tap kept from a busy pass goes through the clock face as any
    /// press does: it wakes, and only wakes; nothing of it is left for the
    /// screen under it. What waited when the face came up is one such press.
    #[test]
    fn a_kept_press_wakes_the_clock_face_and_no_more() {
        use crate::keytrack::Track;
        use rp_drv_pxa_keypad::keys::{Keys, Kind, Timing};
        use rp_drv_pxa_keypad::{Button, Pressed, Scan};
        let mut s = rp_shell::Shell::new(shell_fonts(), host_icons(), true);
        s.set_battery(rp_shell::Battery {
            mv: 3_800,
            docked: false,
            level: 64,
        });
        let (mut t, mut keys) = (Track::new(), Keys::new(Timing::DEFAULT));
        let mut now = 1000;
        s.tick(now);
        for _ in 0..2 {
            // the middle button tapped inside the pass that brings the face
            for held in [Pressed::NONE.with(Button::Enter), Pressed::NONE] {
                let scan = Scan {
                    held,
                    activity: true,
                };
                t.look(scan, now);
            }
            now += 3_600_000;
            s.tick(now);
            assert!(s.on_standby());
            while let Some(c) = t.oldest() {
                keys.update(c.at, c.scan, &mut |e| {
                    if e.kind == Kind::Down {
                        let a = s.input(rp_shell::Input::Key(rp_shell::Key::Enter));
                        assert_eq!(a, rp_shell::Action::Redraw);
                    }
                });
            }
            assert!(!s.on_standby() && !s.menu_open());
            assert_eq!(t.waiting(), 0);
        }
    }

    #[test]
    fn the_real_fonts_fit_the_shell() {
        // Every frame of the real Today screen fits, menu open included.
        let mut s = rp_shell::Shell::new(shell_fonts(), host_icons(), true);
        let mut f = rp_draw::Frame::new();
        s.frame(&mut f);
        assert!(!f.overflowed());
        s.input(rp_shell::Input::Key(rp_shell::Key::Enter));
        s.input(rp_shell::Input::Key(rp_shell::Key::Enter));
        assert!(s.menu_open());
        s.frame(&mut f);
        assert!(!f.overflowed());
        // The big font has the clock's digits and the degree sign, and
        // every sign the calculator's large answer and a below-zero
        // temperature draw (the point, comma and minus were missing: the
        // answer drew "12.5" as "125", R399).
        for c in b"0123456789:;.,-" {
            assert!(
                fonts::BIG.glyph(*c).is_some_and(|g| g.w > 0),
                "{}",
                *c as char
            );
        }
    }

    /// Hourly's card with the real fonts: every line ends inside the card
    /// for every sky and the widest readings (three-digit temperatures,
    /// gusts, km/h), the text moved right for the 160 px picture (the
    /// pick, 2026-10-31).
    #[test]
    fn every_hour_card_line_fits_with_the_wide_picture() {
        use rp_draw::{Cmd, Frame};
        use rp_shell::{Input, Key, Shell};
        for metric in [false, true] {
            for wmo in [0u8, 2, 3, 45, 51, 61, 65, 66, 71, 75, 77, 80, 85, 95, 99] {
                let mut wx = rp_weather::sample();
                let h = &mut wx.hours[0];
                h.sky.wmo = wmo;
                h.sky.wind = 1_999;
                (h.temp, h.feels, h.dew) = (-499, -499, -499);
                (h.humidity, h.precip, h.uv) = (100, 100, 11);
                (h.gust, h.rain, h.vis) = (1_999, 9_999, 65_000);
                h.wind_from = 337;
                let mut s = Shell::new(shell_fonts(), rp_shell::Icons::NONE, true);
                s.set_forecast(wx);
                if metric {
                    s.set_region(rp_weather::Region::METRIC);
                }
                for e in [
                    Input::PenDown { x: 240, y: 150 },
                    Input::PenUp { x: 240, y: 150 },
                    Input::Key(Key::Right),
                ] {
                    s.input(e);
                    s.settle();
                }
                let mut f = Frame::new();
                s.frame(&mut f);
                let mut lines = 0;
                for c in f.cmds() {
                    // The card's lines (326 to 522 on the page, which
                    // starts at the screen's row 0 at rest), not the chrome.
                    if let Cmd::Text {
                        x,
                        baseline,
                        font,
                        text,
                        ..
                    } = *c
                        && (326..522).contains(&baseline)
                    {
                        lines += 1;
                        let end = x + font.width(f.text_of(text));
                        assert!(
                            end <= 464 - 8,
                            "wmo {wmo}, metric {metric}: {:?} ends at {end}",
                            core::str::from_utf8(f.text_of(text))
                        );
                    }
                }
                assert!(
                    lines >= 6,
                    "wmo {wmo}: the card's time and five lines seen ({lines})"
                );
            }
        }
    }

    /// R172's return leg and look switch on the X51v (run today-0071): the
    /// look check's route (Today with the living sky, Weather, three look
    /// switches with every page between, back to Today) through the 2D
    /// renderer on the engine model. Whole fonts per colour (443 KiB for
    /// Today's ten pairs, 854 KiB for Weather's 23, of 512) evicted Today's
    /// on the way and the return uploaded 11 atlases (the device 12 + 3);
    /// with each pair holding only the glyphs it draws, once both looks
    /// have been seen nothing is uploaded again. And the look switch's
    /// damage (a row, a panel, the whole screen) is drawn as one screen,
    /// not 1.84 (12,217 command words, the device 12,637-12,672: ~93 ms).
    #[test]
    fn the_look_route_uploads_nothing_once_seen_and_draws_a_screen_once() {
        use rp_draw::Renderer;
        use rp_mbx_render::model::{self, Bus, Mem};
        use rp_mbx_render::{FrameStats, Layout, Mbx2dRenderer};
        use rp_shell::{Input, Screen, Shell, Target};
        let mem = model::memory();
        let mut r = Mbx2dRenderer::new(
            Bus::new(mem.clone()),
            Mem(mem.clone()),
            Layout::X51V,
            || 0,
            1,
        );
        // Every picture at the device's sizes (the image's store classes),
        // each slot filled, so the route draws Today's 315 KB and Weather's
        // pictures as the X51v does (item 1 of 2026-11-10).
        let (icons, pics) = route_pictures();
        r.set_pics(pics);
        let mut shell = Shell::new(shell_fonts(), icons, true);
        let (gw, gh) = rp_shell::weather_app::GRAPH_PIC;
        let graph = pics.alloc(gw, gh);
        if let Some(g) = graph {
            pics.write(g, |px| shell.paint_graph(px));
        }
        shell.set_graph(graph);
        shell.set_time(rp_shell::Time {
            hour: 16,
            minute: 0,
            weekday: 0,
            day: 8,
            month: 11,
        });
        let mut wx = *shell.forecast();
        wx.now.sky.wmo = 61;
        wx.now.sky.cover = 80;
        shell.set_forecast(wx);
        shell.preview_sky(true);
        let mut f = rp_draw::Frame::new();
        // Every frame of a step, its stats.
        let mut step = |shell: &mut Shell, r: &mut Mbx2dRenderer<_, _>| -> Vec<FrameStats> {
            (0..20)
                .map(|_| {
                    f.clear();
                    shell.frame(&mut f);
                    let _ = r.draw(&f);
                    r.settle();
                    r.last
                })
                .collect()
        };
        let tap = |shell: &mut Shell, t: Target| {
            let q = shell.rect_of(t);
            let (x, y) = (q.x + q.w / 2, q.y + q.h / 2);
            shell.input(Input::PenDown { x, y });
            shell.input(Input::PenUp { x, y });
        };
        let uploads = |v: &[FrameStats]| v.iter().map(|s| s.atlases + s.glyphs).sum::<u32>();
        let today = step(&mut shell, &mut r);
        assert!(uploads(&today) > 0, "Today's first frame uploads its text");
        tap(&mut shell, Target::Hero);
        step(&mut shell, &mut r);
        let mut last_round = 0;
        // Four rounds (R469): Menu opens the band's menu before each
        // round's switch, so the menu shows a round's look before the rest
        // of it does; the fourth round is the first whose every screen,
        // the menu too, was drawn in its look before.
        for round in 0..4 {
            let mut seen = 0;
            // The band's dots, then its menu's Settings (R469; R867: the
            // right softkey is Refresh).
            tap(&mut shell, Target::More);
            seen += uploads(&step(&mut shell, &mut r));
            let n = shell.weather_actions().1;
            tap(&mut shell, Target::MoreItem(n));
            seen += uploads(&step(&mut shell, &mut r));
            let row = shell.appearance_row().expect("an Appearance row");
            tap(&mut shell, row);
            let switch = step(&mut shell, &mut r);
            seen += uploads(&switch);
            // The switch's frame draws the screen once: a screen's pixels
            // dithered, no more.
            let worst = switch.iter().map(|s| s.px_dither).max().unwrap_or(0);
            assert!(
                worst <= u32::from(rp_shell::W) * u32::from(rp_shell::H),
                "round {round}: the look switch dithered {worst} px"
            );
            tap(&mut shell, Target::SoftLeft);
            seen += uploads(&step(&mut shell, &mut r));
            for tab in [1u8, 2, 3, 0] {
                tap(&mut shell, Target::Tab(tab));
                seen += uploads(&step(&mut shell, &mut r));
            }
            last_round = seen;
        }
        // Every screen seen in its look before: the last round uploads
        // nothing.
        assert_eq!(last_round, 0, "the last round uploaded text again");
        tap(&mut shell, Target::Back);
        assert_eq!(shell.screen(), Screen::Today);
        let back = step(&mut shell, &mut r);
        assert_eq!(
            back.iter()
                .map(|s| (s.atlases, s.glyphs, s.atlases_evicted))
                .fold((0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2)),
            (0, 0, 0),
            "the return to Today uploaded or evicted text"
        );
        // And its pictures: the 256 KiB cache emptied whole and the return
        // uploaded Today's nine again, 315 KB (run today-0082; nine here
        // too). With 384 KiB and the oldest picture evicted one at a time
        // (the ruling, 2026-11-10) the hero stays; Hourly's own 316 KB
        // (its graph 214,080 bytes, the hour's picture 102,400) and
        // Today's set don't fit 384 KiB together, so the five cards Hourly
        // pushed out (17,424 bytes each) are the most uploaded again.
        let (n, bytes) = back
            .iter()
            .fold((0, 0), |a, s| (a.0 + s.images, a.1 + s.image_bytes));
        assert!(
            n <= 5 && bytes <= 5 * 17_424,
            "the return to Today uploaded {n} pictures, {bytes} bytes"
        );
        // A visit that doesn't open Hourly keeps all of Today's pictures:
        // Weather's Now and 10 Day, back to Today, nothing uploaded.
        tap(&mut shell, Target::Hero);
        step(&mut shell, &mut r);
        tap(&mut shell, Target::Tab(2));
        step(&mut shell, &mut r);
        tap(&mut shell, Target::Back);
        assert_eq!(shell.screen(), Screen::Today);
        let again: u32 = step(&mut shell, &mut r).iter().map(|s| s.images).sum();
        assert_eq!(
            again, 0,
            "Today's pictures uploaded again after Now and 10 Day"
        );
    }

    /// The device's picture store classes, every condition at every size
    /// allocated and filled.
    fn route_pictures() -> (rp_shell::Icons, &'static Pics<'static>) {
        use rp_shell::Size;
        let classes: &'static [(u16, u16, u8)] = Box::leak(Box::new([
            (Size::Hero.side(), rp_shell::HERO_PIC_H, 22),
            (Size::Mid.side(), Size::Mid.side(), 22),
            (Size::Card.side(), Size::Card.side(), 22),
            (Size::Row.side(), Size::Row.side(), 22),
            (
                rp_shell::weather_app::GRAPH_PIC.0,
                rp_shell::weather_app::GRAPH_PIC.1,
                1,
            ),
            (
                rp_shell::chart::CHART_PIC.0,
                rp_shell::chart::CHART_PIC.1,
                1,
            ),
        ]));
        let pics: &'static Pics<'static> = Box::leak(Box::new(Pics::new(
            Box::leak(vec![0; Pics::words(classes)].into_boxed_slice()),
            classes,
        )));
        let mut icons = rp_shell::Icons::NONE;
        for size in Size::ALL {
            let h = if size == Size::Hero {
                rp_shell::HERO_PIC_H
            } else {
                size.side()
            };
            for (i, p) in icons.of_mut(size).iter_mut().enumerate() {
                *p = pics.alloc(size.side(), h);
                if let Some(pic) = *p {
                    pics.write(pic, |px| px.fill(0x8040_2000 | i as u32));
                }
            }
        }
        (icons, pics)
    }
}
#[cfg(test)]
mod look_hourly {
    use super::*;
    use rp_draw::Renderer as _;
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;
    const W: usize = 480;

    /// The forecasts swept: hourly temperature shapes and rain.
    fn forecasts() -> std::vec::Vec<rp_weather::Forecast> {
        let base = *rp_shell::Shell::new(shell_fonts(), rp_shell::Icons::NONE, true).forecast();
        let mut out = std::vec::Vec::new();
        for shape in 0..12 {
            let mut f = base;
            for (k, h) in f.hours.iter_mut().enumerate() {
                let k = k as i32;
                let t = match shape {
                    0 => 150 - 8 * k,                              // falling into the evening
                    1 => 20 + 8 * k,                               // rising
                    2 => 300,                                      // flat hot
                    3 => -50,                                      // flat cold
                    4 => 100 + if k % 6 < 3 { 120 } else { -120 }, // zigzag
                    5 => 200 - (k - 12) * (k - 12) * 2,            // peak midday
                    6 => -20 + (k - 12) * (k - 12) * 2,            // dip
                    7 => 120 - 4 * k,
                    8 => 60 + 3 * k,
                    9 => {
                        if k < 12 {
                            250
                        } else {
                            0
                        }
                    }
                    10 => {
                        if k < 12 {
                            0
                        } else {
                            250
                        }
                    }
                    _ => 90,
                };
                h.temp = t as i16;
                h.feels = t as i16 - 10;
                h.precip = match shape {
                    4 | 7 | 9 => ((k * 13) % 100) as u8,
                    11 => 90,
                    _ => h.precip,
                };
                // The card's other lines at their widest and narrowest.
                h.humidity = [5, 100, 47, 88][shape % 4];
                h.sky.wind = [0, 1500, 333, 999][(shape / 4) % 4];
                h.sky.wmo = [0, 3, 61, 95, 71, 45][shape % 6];
                h.sky.cover = [0, 100, 60][shape % 3];
                h.sky.night = shape % 2 == 1;
            }
            out.push(f);
        }
        out
    }

    /// Hourly's composite pixels (page over the sunset wallpaper) in look
    /// `want`, under forecast `fc`, at every pixel of the page window.
    fn hourly(
        fc: rp_weather::Forecast,
        want: bool,
        wall: &[u32],
    ) -> (rp_shell::PageView, std::vec::Vec<u32>) {
        let mut shell = rp_shell::Shell::new(shell_fonts(), rp_shell::Icons::NONE, true);
        shell.set_time(rp_shell::Time {
            hour: 16,
            minute: 0,
            weekday: 0,
            day: 8,
            month: 11,
        });
        shell.set_forecast(fc);
        shell.use_planes(true);
        let mut f = rp_draw::Frame::new();
        shell.frame(&mut f);
        let tap = |shell: &mut rp_shell::Shell, t: rp_shell::Target| {
            let q = shell.rect_of(t);
            let (x, y) = (q.x + q.w / 2, q.y + q.h / 2);
            shell.input(rp_shell::Input::PenDown { x, y });
            shell.input(rp_shell::Input::PenUp { x, y });
            shell.settle();
        };
        tap(&mut shell, rp_shell::Target::Hero);
        let mut n = 0;
        while shell.light() != want && n < 4 {
            tap(&mut shell, rp_shell::Target::More);
            let acts = shell.weather_actions().1;
            tap(&mut shell, rp_shell::Target::MoreItem(acts));
            let row = shell.appearance_row().unwrap();
            tap(&mut shell, row);
            tap(&mut shell, rp_shell::Target::SoftLeft);
            n += 1;
        }
        tap(&mut shell, rp_shell::Target::Tab(1));
        for _ in 0..60 {
            shell.frame(&mut f);
            shell.settle();
        }
        let rows = usize::from(rp_shell::picture_rows(1));
        let mut px = std::vec![0u32; W * rows];
        let mut plane = std::vec![0u8; W * 4 * rows];
        {
            let mut cpu = CpuRenderer::new(
                Layer::new(&mut px, W as u32, rows as u32, W).unwrap(),
                &mut plane,
                W * 4,
                PlaneFormat::Argb8888,
            );
            let mut top = 0;
            while top < rows {
                let nn = usize::from(PAGE_BAND).min(rows - top);
                shell.page_band(1, &mut f, top as u16, nn as u16);
                let _ = cpu.draw(&f);
                top += nn;
            }
        }
        let page: std::vec::Vec<u32> = plane
            .chunks(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let v = shell.page_layer().unwrap();
        let mut out = std::vec![0u32; W * 640];
        for y in usize::from(v.win.y)..usize::from(v.win.y + v.win.h) {
            for x in usize::from(v.win.x)..usize::from(v.win.x + v.win.w) {
                let pp = page[(usize::from(v.row) + y - usize::from(v.win.y)) * W + x];
                let d = wall[y * W + x];
                let a = (pp >> 24) as u8;
                let ch = |s: u32| {
                    u32::from(rp_drv_mbx_display::scanout::mix(
                        (pp >> s) as u8,
                        (d >> s) as u8,
                        a,
                    )) << s
                };
                out[y * W + x] = ch(16) | ch(8) | ch(0);
            }
        }
        (v, out)
    }

    /// R187 (the X51v at 4 PM, today-0113: dark Hourly never judged, 48
    /// passes unknown): Hourly's look-check points lie off its graph and off
    /// the hour card's picture column, both store pictures the device paints
    /// from the forecast (the host draws neither, so points fitted on its
    /// screens could sit under the device's curve), and vote each look right
    /// under every forecast swept (temperatures, rain, humidity, wind, sky).
    #[test]
    fn hourly_look_points_hold_off_the_graph_under_every_forecast() {
        let graph = rp_draw::Rect::new(16, 120, 448, 240); // weather_app::HOURLY_GRAPH
        let raw = include_bytes!(concat!(env!("OUT_DIR"), "/wallpaper.yuv"));
        let mut wall = std::vec::Vec::with_capacity(W * 640);
        wallpaper_rows(raw, Depth::Full, &mut WallScratch::new(), |_, row| {
            wall.extend_from_slice(row);
        });
        let pts = look::page_points(1);
        for (i, fc) in forecasts().into_iter().enumerate() {
            for want in [false, true] {
                let (v, img) = hourly(fc, want, &wall);
                for p in pts {
                    let py = i32::from(p.y) - i32::from(v.win.y) + i32::from(v.row);
                    let inside = |r: rp_draw::Rect| {
                        py >= i32::from(r.y) - 4
                            && py < i32::from(r.y + r.h) + 4
                            && i32::from(p.x) >= i32::from(r.x) - 4
                            && i32::from(p.x) < i32::from(r.x + r.w) + 4
                    };
                    assert!(!inside(graph), "({}, {}) on the graph", p.x, p.y);
                    assert!(
                        !(py >= 368 && p.x < 196),
                        "({}, {}) on the card's picture",
                        p.x,
                        p.y
                    );
                }
                let read: std::vec::Vec<Option<u32>> = pts
                    .iter()
                    .map(|p| Some(img[usize::from(p.y) * W + usize::from(p.x)]))
                    .collect();
                assert_eq!(
                    look::verdict(pts, &read),
                    Some(want),
                    "forecast {i}, light {want}"
                );
                // Every point on its side, not only the vote.
                for (p, r) in pts.iter().zip(&read) {
                    let l = look::luma(r.unwrap());
                    assert_eq!(
                        (l > p.split) == p.light_above,
                        want,
                        "({}, {}) read {l}",
                        p.x,
                        p.y
                    );
                }
            }
        }
    }
}
