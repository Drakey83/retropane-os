//! The MBX 2D renderer (ADR-0023, option B): draws `rp-draw` frames on the
//! 2700G's 2D engine into one opaque picture, double-buffered. Since the
//! 2026-10-21 votes (Q1 A, Q2 L1) the screens are dithered RGB565: each
//! changed rectangle is composed at 32 bits in a **work picture**, the
//! dither pattern added, then **one copy converts it into the screen**
//! (the engine truncates each channel on the way: `rp-mbx-blend` B7).
//!
//! For each changed rectangle the engine copies the wallpaper in (kept in
//! 2700G memory as RGB565, widened by the engine on the copy), then draws
//! every command that meets it, over it. Every blend is then onto an
//! opaque 32-bit pixel, which the engine does
//! exactly (header bit 17, blend word `0x09100000`: source × A +
//! destination × (1 − A), measured 2026-10-14). The CPU only describes:
//!
//! - **Fill / HGradient** replace what's under them in the CPU renderer's
//!   layer (the wallpaper shows through their alpha), so here: wallpaper
//!   in, then the colour over it. Opaque fills are engine fills; others
//!   are one row of colours written by the CPU into a ring in 2700G memory
//!   and blended down the rectangle with **source stride 0** (every line
//!   reads the same row).
//! - **Outline** draws over: four edges, as fills over.
//! - **Image** is uploaded once to a cache (by its `&'static` address),
//!   then blended.
//! - **Text**: each (font, colour) is uploaded once as an ARGB8888 atlas,
//!   the colour baked in and the alpha the CPU renderer's own
//!   `cover × alpha / 255`, then each glyph is blended.
//!
//! The back picture is two frames old, so each frame redraws its own and
//! the previous frame's dirty rectangles ("buffer age 2"); the first two
//! frames redraw everything.
//!
//! **Speed (after the first device run, 2026-10-14: 33 ms median, no
//! better than the CPU):**
//!
//! - **The CPU doesn't wait.** `draw` queues the frame and a fence and
//!   returns; [`Renderer::poll`] flips once the fence has landed. Only the
//!   next `draw` waits, if the engine is still busy, and for scan-out to
//!   leave the picture it will draw into (the VEVENT0 status bit, set at
//!   the end of each frame's active lines, measured).
//! - **The glass is drawn once.** Fills, gradients and outlines that come
//!   before anything they'd cover ("hoistable": moving them first changes
//!   nothing) go into a **background picture**, wallpaper included, kept
//!   in 2700G memory and rebuilt only when they change (a hash of them).
//!   Each changed rectangle then starts with one plain copy of it.
//! - **Dithered.** The screen is RGB565, so each redrawn rectangle ends
//!   with a 4 x 4 ordered dither: the engine adds a threshold pattern to
//!   the work picture (blend word 0: source + destination, saturating,
//!   measured) and the conversion's truncation does the rest. The pattern
//!   is the 3D core's own matrix ([`DITHER_3D`]), so a 3D area meets the 2D
//!   screen without a seam. Four blits per rectangle, one per line phase
//!   (destination stride x 4, the pattern row read with stride 0).
//! - **16-bit where it's final.** The previous frame's rectangles come
//!   forward as 16-bit copies, and the area cache holds screen pixels.
//!
//! The renderer touches 2700G memory only through [`LocalMem`] and the
//! engine only through its register window, so the same code runs on the
//! device and, with the `model` feature, against a model of the engine.

#![cfg_attr(not(any(test, feature = "model")), no_std)]
#![forbid(unsafe_code)]
// Cold code built for size on the device (ADR-0005 rule 8).
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

#[cfg(any(test, feature = "model"))]
pub mod model;

use rp_draw::{Argb, Cmd, Drawn, Frame, LayerOp, MAX_CMDS, MAX_DIRTY, Rect, Renderer};
use rp_drv_blit2d::{
    self as cmd, BLEND_DELL_TEXT, Engine, Format, MBX, OP_BLEND, ROP_SRCCOPY, reg,
};
use rp_hal_api::RegisterBus;

/// `0x130` bit 15: the MBX core's master interrupt enable.
const IRQ_MASTER: u32 = 1 << 15;
/// The 2700G's `MINTENABLE`, and the value that lets only the MBX core onto
/// the line (bit 15 the master, bit 2 the core).
const MINTENABLE: usize = 0x018;
const MINT_MBX: u32 = 0x8004;

/// Screen width.
pub const W: u16 = 480;
/// Screen height.
pub const H: u16 = 640;
/// Bytes per line of a 32 bpp picture (the work picture, the background).
pub const STRIDE: usize = W as usize * 4;
/// Bytes in one 32 bpp picture.
pub const PICTURE_BYTES: usize = STRIDE * H as usize;
/// Bytes per line of a screen (RGB565; also the wallpaper and the cache).
pub const STRIDE16: usize = W as usize * 2;
/// Bytes in one screen.
pub const SCREEN_BYTES: usize = STRIDE16 * H as usize;
const _: () = assert!(SCREEN_BYTES == rp_vram_map::SCREEN_BYTES as usize);
const _: () = assert!(PICTURE_BYTES == rp_vram_map::PICTURE32_BYTES as usize);
const _: () = assert!(ROWS * 2560 <= rp_vram_map::ROWS.size as usize);

/// Rows in the ring for stride-0 blits (reset at each frame's fence).
const ROWS: usize = 64;
/// One row: the widest rectangle (the screen in either orientation).
const ROW_BYTES: usize = 640 * 4;
/// Images kept uploaded.
const IMAGES: usize = 32;
/// (font, colour) atlases kept uploaded.
// 16: Today with the living sky and its card's soft shadows draws text in
// 10 font-and-colour pairs (ADR-0023 rule 3); with 8 slots every frame
// reset the cache and uploaded the fonts again, a stutter (the run of
// 2026-11-01 logged 7 atlases uploaded in its slowest frames). 32 since
// R172's return leg (2026-11-09): Today with the sky and Weather in both
// looks draw 25 pairs between them, so 16 slots evicted Today's on the way
// back however small the glyphs. The memory they share (rule 4, 384 KiB
// since 2026-11-10) is apart; a slot is ~370 bytes of RAM. 40 since
// 2026-12-12 (R722): each glowing font's glow is a pair of its own (its 4
// bpp masks, black or white), so the look route's pairs grew past 32 and
// the return to Today evicted two; 36 is the fewest that keeps them all
// (the look-route test), 40 leaves room for an app's fonts.
const ATLASES: usize = 40;
/// The glyph memory is handed out in chunks of this many bytes: an atlas
/// takes chunks as its glyphs are first drawn (small glyphs packed into its
/// open chunk, a big one in a run of whole chunks), so a pair holds only the
/// glyphs it has drawn (R172: whole fonts per colour took 443 KiB for
/// Today's ten pairs and 854 KiB for Weather's 23, of 512; the glyphs they
/// draw, 279 KiB for all 25).
const GCHUNK: usize = 2048;
/// Chunks the glyph memory may hold (384 KiB, the ruling of 2026-11-10:
/// 279 KiB of glyphs for every pair on the look route, at most 64 KiB more
/// part-filled).
const GCHUNKS: usize = 192;
/// Glyphs a font may have (a font with more draws nothing on the engine:
/// rp-today checks every shipped font against this as it builds).
// 97: UI's and LABEL's, the most of a shipped font since BIG lost its empty
// ones (133), and every slot's table is this long (32 slots). The letters
// past ASCII are in one table every pair shares ([`MORE`]): a table of all
// 249 a pair would be 16 KB of RAM for the few on the screen.
pub const GLYPHS: usize = 97;
/// Letters past ASCII kept uploaded, of every (font, colour) together: past
/// it the pair drawn with longest ago gives its own up, as for memory.
const MORE: usize = 128;
/// Areas kept in the cache at once.
const CACHED: usize = 8;
/// Keys of areas drawn recently: an area is kept the second time it's
/// drawn, so a one-off doesn't cost a copy into the cache.
const SEEN: usize = 16;
/// Areas smaller than this (pixels) are drawn, not cached: the copy saves
/// little.
const CACHE_MIN_PX: u32 = 16 * 1024;
/// Unchanged pixels worth drawing to have two areas drawn as one (`join`):
/// each area of its own is a background copy, every command and every run
/// of a panel's rows it meets again, four dither lines and a conversion,
/// some 15 blits for a level meter's (~6 us of CPU a blit, measured), and
/// a pixel through all of it ~0.15 us of the engine's.
const JOIN_PX: u32 = 800;
/// Glass commands a frame remembers for the next ([`Mbx2dRenderer`]'s
/// `glass_seen`): Notes' home 40, Calendar's agenda 23.
const SEEN_GLASS: usize = 48;

/// A store picture of this many pixels or more is kept in the background as
/// still glass is (the radio dial's glass: 70,000 px blended again in each
/// frame its scale turned over it, 4 of the 2D engine's milliseconds).
/// Icons stay out: each change to what the background holds copies the
/// wallpaper there again.
const HOIST_PIC_PX: u32 = 4096;

/// Where everything lives in 2700G local memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The two screens (RGB565).
    pub screens: [usize; 2],
    /// The work picture (32 bpp): each changed rectangle is composed here,
    /// then converted into a screen.
    pub work: usize,
    /// The wallpaper, RGB565.
    pub wallpaper: usize,
    /// The row ring (`ROWS` × 2.5 KiB).
    pub rows: usize,
    /// The image cache and its size.
    pub images: (usize, usize),
    /// The glyph atlases and their size.
    pub glyphs: (usize, usize),
    /// The background: wallpaper and hoisted glass, 32 bpp.
    pub background: usize,
    /// The dither pattern's four rows (`W` pixels each, `STRIDE` apart).
    pub dither: usize,
    /// The fence word.
    pub fence: usize,
    /// Finished areas kept for reuse (an opened menu: one copy instead
    /// of drawing it again), RGB565, and its size.
    pub cache: (usize, usize),
    /// A screen kept for a return (RGB565, [`Mbx2dRenderer::keep_shown`]).
    pub kept: usize,
    /// The wallpaper blurred (RGB565, laid out as the screen): read under
    /// Aero glass (`PanelArt::frost`) once written ([`Mbx2dRenderer::frost_row`]).
    pub frost: usize,
}

impl Layout {
    /// The X51v's: from 2 MiB up (the loader's and Windows Mobile's planes
    /// sit below 1 MiB), about 5.6 MiB in all (ADR-0023 decision 4, Q2 L1).
    /// Taken from the 2700G memory map (`rp-vram-map`, ADR-0027), which
    /// checks the regions for overlaps.
    pub const X51V: Self = {
        use rp_vram_map as m;
        Self {
            screens: [m::SCREENS[0].at as usize, m::SCREENS[1].at as usize],
            work: m::WORK.at as usize,
            wallpaper: m::WALLPAPER.at as usize,
            rows: m::ROWS.at as usize,
            images: (m::IMAGES.at as usize, m::IMAGES.size as usize),
            glyphs: (m::GLYPHS.at as usize, m::GLYPHS.size as usize),
            background: m::BACKGROUND.at as usize,
            dither: m::DITHER.at as usize,
            fence: m::FENCE.at as usize,
            cache: (m::CACHE.at as usize, m::CACHE.size as usize),
            kept: m::KEPT.at as usize,
            frost: m::FROST.at as usize,
        }
    };
}

/// 2700G local memory as the CPU sees it (one definition, in the memory
/// map's crate: the 3D renderer uses it too).
pub use rp_vram_map::LocalMem;

/// `(x + 127) / 255`: the CPU renderer's glyph alpha.
const fn div255(x: u32) -> u32 {
    (x + 127) / 255
}

/// Where a `w` × `h` source placed at `(dx, dy)` lands inside `clip`, and
/// the source pixel its top left shows (the CPU renderer's `place`).
fn place(w: u16, h: u16, dx: i32, dy: i32, clip: Rect) -> Option<(Rect, u16, u16)> {
    let x0 = dx.max(0);
    let y0 = dy.max(0);
    let x1 = (dx + i32::from(w)).max(0);
    let y1 = (dy + i32::from(h)).max(0);
    let on = Rect::new(
        u16::try_from(x0).ok()?,
        u16::try_from(y0).ok()?,
        u16::try_from(x1 - x0).ok()?,
        u16::try_from(y1 - y0).ok()?,
    );
    let to = on.intersect(&clip);
    if to.is_empty() {
        return None;
    }
    let sx = u16::try_from(i32::from(to.x) - dx).ok()?;
    let sy = u16::try_from(i32::from(to.y) - dy).ok()?;
    Some((to, sx, sy))
}

/// Words the CPU stages at a time (rows and glyphs stream through it:
/// the stack is 16 KiB, and a 2.5 KiB row buffer per call overflowed it).
const CHUNK: usize = 32;

/// One (font, colour)'s glyphs uploaded (a mask's colour its alpha alone,
/// [`kept_color`]): each one's offset in the glyph
/// region in 16-byte units, plus 1 (0 = none).
#[derive(Clone, Copy)]
struct Atlas {
    font: usize,
    color: Argb,
    /// The chunk its next small glyph goes into, and the bytes already
    /// used there (`fill` [`GCHUNK`]: none open).
    open: u16,
    fill: u16,
    /// The frame that last drew with it (eviction takes the oldest).
    used: u32,
    at: [u16; GLYPHS],
}

impl Atlas {
    /// A pair with nothing uploaded yet.
    const fn new(font: usize, color: Argb, used: u32) -> Self {
        Self {
            font,
            color,
            open: 0,
            fill: GCHUNK as u16,
            used,
            at: [0; GLYPHS],
        }
    }
}

/// One letter past ASCII uploaded: its pair's slot plus 1 (0: free), its
/// place among its font's ([`rp_draw::letters::MORE`]), and where, as
/// [`Atlas::at`] has it.
#[derive(Clone, Copy)]
struct Past {
    slot: u8,
    idx: u8,
    at: u16,
}

impl Past {
    const NONE: Self = Self {
        slot: 0,
        idx: 0,
        at: 0,
    };
}

/// The first run of `k` free chunks (owner 0) below `n`.
fn free_run(owner: &[u8; GCHUNKS], n: usize, k: usize) -> Option<usize> {
    let mut run = 0;
    for (i, &o) in owner[..n].iter().enumerate() {
        if o == 0 {
            run += 1;
            if run == k {
                return Some(i + 1 - k);
            }
        } else {
            run = 0;
        }
    }
    None
}

/// What a row of the ring holds, exactly: `w` columns of `gradient_at(a,
/// b, first + k, span)` (a single colour is `a == b`, `first` 0, `span`
/// 1). Compared whole, never by a hash, so a row is reused only for the
/// same colours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct RowKey {
    a: Argb,
    b: Argb,
    first: u32,
    span: u32,
    w: u16,
}

/// The most pieces an area splits into around panels' bodies (a rect
/// over a panel: its four corners and up to four sides outside it; a
/// list of cards a few more each, [`background_pieces`]).
const UNDER: usize = 48;

/// Disjoint pieces of an area ([`under_panel`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pieces {
    r: [Rect; UNDER],
    n: usize,
}

impl Default for Pieces {
    fn default() -> Self {
        Self {
            r: [Rect::new(0, 0, 0, 0); UNDER],
            n: 0,
        }
    }
}

impl Pieces {
    /// These pieces less `hole`, each split into at most four around it;
    /// false, and left as they were, if they don't fit.
    #[inline(never)]
    fn cut(&mut self, hole: Rect) -> bool {
        let mut out = Self::default();
        for q in &self.r[..self.n] {
            let t = q.intersect(&hole);
            let parts = if t.is_empty() {
                [*q, Rect::default(), Rect::default(), Rect::default()]
            } else {
                [
                    Rect::new(q.x, q.y, q.w, t.y - q.y),
                    Rect::new(q.x, t.bottom(), q.w, q.bottom() - t.bottom()),
                    Rect::new(q.x, t.y, t.x - q.x, t.h),
                    Rect::new(t.right(), t.y, q.right() - t.right(), t.h),
                ]
            };
            for r in parts {
                if r.is_empty() {
                    continue;
                }
                if out.n == UNDER {
                    out.merge();
                }
                let Some(slot) = out.r.get_mut(out.n) else {
                    return false;
                };
                *slot = r;
                out.n += 1;
            }
        }
        *self = out;
        true
    }

    /// Joins pieces that share a whole edge into one (the slivers beside a
    /// column of cards, cut again at each card's top and bottom: R414,
    /// Notes' sheets split the background past [`UNDER`] pieces). The area
    /// is the same.
    #[inline(never)]
    fn merge(&mut self) {
        let mut k = 0;
        while k < self.n {
            let a = self.r[k];
            let joins = |b: &Rect| {
                (a.x == b.x && a.w == b.w && (a.bottom() == b.y || b.bottom() == a.y))
                    || (a.y == b.y && a.h == b.h && (a.right() == b.x || b.right() == a.x))
            };
            if let Some(j) = (k + 1..self.n).find(|&j| joins(&self.r[j])) {
                self.r[k] = a.union(&self.r[j]);
                self.n -= 1;
                self.r[j] = self.r[self.n];
                // (`k` again: the larger piece may join another.)
            } else {
                k += 1;
            }
        }
    }

    /// [`Self::cut`] as a new set (`None` if they don't fit).
    #[cfg(test)]
    fn minus(&self, hole: Rect) -> Option<Self> {
        let mut p = *self;
        p.cut(hole).then_some(p)
    }

    fn all(&self) -> &[Rect] {
        &self.r[..self.n]
    }

    /// `r` as one piece.
    #[inline(never)]
    fn one(r: Rect) -> Self {
        let mut p = Self::default();
        p.r[0] = r;
        p.n = 1;
        p
    }

    /// These pieces less every one of `holes` (`None` if they don't fit).
    #[inline(never)]
    fn less(mut self, holes: &[Rect]) -> Option<Self> {
        holes.iter().all(|&h| self.cut(h)).then_some(self)
    }
}

/// The areas to draw, those near each other made one where that draws at
/// most [`JOIN_PX`] pixels nothing changed: drawn again they are the same
/// pixels, and cheaper than an area of its own (R1183: Now Playing's
/// meters, eight strips 4 px apart, took 178 blits a frame). Never one the
/// area cache would keep ([`CACHE_MIN_PX`]): its areas are found by their
/// rectangle, which must stay the same from frame to frame.
#[inline(never)]
fn join(list: &mut [Rect], n: &mut usize) {
    let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
    let mut i = 0;
    'next: while i < *n {
        for j in i + 1..*n {
            let (a, b) = (list[i], list[j]);
            let u = a.union(&b);
            if area(&u) < CACHE_MIN_PX && area(&u) <= area(&a) + area(&b) + JOIN_PX {
                list[i] = u;
                *n -= 1;
                list[j] = list[*n];
                // (grown: the ones before may be near it now)
                i = 0;
                continue 'next;
            }
        }
        i += 1;
    }
}

/// `panel_cmds`' clears of panel `r` in `art`, inside `within` (`None`:
/// a panel smaller than its corners, drawn without them).
fn clears(
    r: Rect,
    art: &rp_draw::PanelArt,
    (cut, left): (u16, u16),
    within: Rect,
) -> Option<[Rect; 3]> {
    let mut out = [Rect::default(); 3];
    let mut n = 0;
    // As `rp_draw::panel_cmds` clears them (a cut panel's too, R540).
    rp_draw::panel_cmds(r, art, cut, left, |c| {
        if let Cmd::Fill {
            r: q,
            color: rp_draw::CLEAR,
        } = c
            && let Some(o) = out.get_mut(n)
        {
            *o = q.intersect(&within);
            n += 1;
        }
    });
    (n > 0).then_some(out)
}

/// The panel that hides the most of `clip`, and the pieces of `clip`
/// where what was drawn before it still shows: its four corners and
/// whatever of `clip` lies outside it (at most [`UNDER`]).
///
/// A panel's body starts from its clears, the wallpaper itself
/// (`rp_draw::panel_cmds`, ADR-0023 rule 3), so every command before it
/// is invisible there: the Start menu over Today drew Today's 85
/// commands under the menu's glass for nothing, 610 blits and 38.6 ms
/// (run today-0140, frame 191). Commands before the panel are drawn in
/// the pieces only, the background copied only there; the pixels are
/// the same. `None`: no panel clears any of `clip`, or the pieces
/// don't fit (drawn as before). Second: where the background shows at
/// all, outside every panel's clears and fill drawn there. Into `covers`:
/// those clears and fills, in order ([`Covers`]), and the 16-bit pictures
/// of `solid` (by command, in the cache already): every pixel opaque, so
/// what is under one shows nowhere. The Videos card's large picture coming
/// out of the dark drew the wallpaper and the card's glass under it every
/// frame (R1111: about 9 of 30 ms, priced).
#[inline(never)]
fn under_panel(
    frame: &Frame,
    cmds: usize,
    clip: Rect,
    hoisted: &[bool],
    solid: &[u16],
    covers: &mut Covers,
) -> (Option<(usize, Pieces)>, Pieces) {
    let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
    let mut best: Option<(usize, u32, [Rect; 3])> = None;
    // Where the background is needed at all: outside every panel's clears
    // and every fill drawn here (each writes its whole rectangle, the
    // wallpaper first where it is see-through, so the background under
    // one is never seen). R414: a list of letter cards copied the
    // background under all but the largest card's body and then the
    // wallpaper over it again (~70k pixels a frame), and Tasks' rows the
    // background under each opaque row (~135k). A hole that would split
    // it past [`UNDER`] pieces is left out (copied under, as before).
    let mut every = Pieces::one(clip);
    covers.n = 0;
    for (i, (c, own)) in frame.cmds_clipped().take(cmds).enumerate() {
        let within = own.intersect(&clip);
        let holes = match *c {
            Cmd::Panel { r, art, cut, left } => {
                let Some(clears) = clears(r, art, (cut, left), within) else {
                    continue;
                };
                // (The three don't overlap.)
                let a = clears.iter().map(area).sum::<u32>();
                if a > 0 && best.is_none_or(|(_, b, _)| a >= b) {
                    best = Some((i, a, clears));
                }
                clears
            }
            Cmd::Fill { r, .. } | Cmd::HGradient { r, .. } if !hoisted[i] => {
                [r.intersect(&within), Rect::default(), Rect::default()]
            }
            // (its corners round, a picture is a few: `solid`)
            Cmd::Pic16 { .. } if solid.contains(&(i as u16)) => [
                c.bounds(frame).intersect(&within),
                Rect::default(),
                Rect::default(),
            ],
            _ => continue,
        };
        for h in holes {
            if h.is_empty() {
                continue;
            }
            every.cut(h);
            covers.add(i, h);
        }
    }
    let Some((p, _, clears)) = best else {
        return (None, every);
    };
    (Pieces::one(clip).less(&clears).map(|q| (p, q)), every)
}

/// The most fills and clears a drawn area remembers as covering what came
/// before them ([`Covers`]); past it, the largest are kept.
const COVERS: usize = 32;
/// The most 16-bit pictures a frame counts as solid; past it, the later
/// ones hide nothing.
const SOLID: usize = 8;

/// The fills, gradients and panels' clears drawn in an area (not in the
/// background), each with its command's index and the part of the area
/// it writes, in order ([`under_panel`]). Each writes every pixel of its
/// part whatever was under it (an opaque fill its colour; a see-through
/// one or a clear the wallpaper first, `command`), so nothing drawn there
/// before it is ever seen.
struct Covers {
    r: [(usize, Rect); COVERS],
    n: usize,
}

impl Covers {
    /// Command `i` writes over `h`: remembered, in place of the smallest
    /// once full. (The carousel's stage, last over a Today of more than 32
    /// fills, was the one left out: all of Today was drawn under it as the
    /// ring opened, 1,200 blits and 45 ms on the X51v, today-0274.)
    fn add(&mut self, i: usize, h: Rect) {
        let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
        if self.n == COVERS {
            let Some((k, small)) = (0..COVERS)
                .map(|k| (k, area(&self.r[k].1)))
                .min_by_key(|&(_, a)| a)
            else {
                return;
            };
            if small >= area(&h) {
                return;
            }
            self.r.copy_within(k + 1.., k);
            self.n -= 1;
        }
        self.r[self.n] = (i, h);
        self.n += 1;
    }

    /// Those after command `i`.
    fn after(&self, i: usize) -> &[(usize, Rect)] {
        let all = &self.r[..self.n];
        &all[all.partition_point(|&(j, _)| j <= i)..]
    }
}

/// What of command `c` drawn in `t` (where it shows: `seen`) is left to
/// draw once the fills and clears after it (`later`) are written over it:
/// a fill or gradient split into the pieces they leave (R414: Notes'
/// paper, each rounded sheet two crossing fills and the binding under it,
/// copied 2.1 and blended 1.7 times its damage a frame); a panel into those
/// the pictures of `solid` leave; any other command none if they hide all it shows. `None`: draw all of `t` (not
/// hidden, or the pieces don't fit). The pixels are the same.
#[inline(never)]
fn left_of(c: &Cmd, t: Rect, seen: Rect, later: &[(usize, Rect)], solid: &[u16]) -> Option<Pieces> {
    // (one that hides it all first: the pieces the smaller ones leave may
    // not fit)
    if later.iter().any(|(_, h)| h.intersect(&seen) == seen) {
        let mut p = Pieces::one(seen);
        p.n = 0;
        return Some(p);
    }
    let less = |by: &dyn Fn(usize) -> bool| {
        let mut p = Pieces::one(seen);
        let mut cut = false;
        for &(_, h) in later.iter().filter(|&&(i, _)| by(i)) {
            if !h.intersect(&seen).is_empty() {
                if !p.cut(h) {
                    return None;
                }
                cut = true;
            }
        }
        (cut && !(p.n == 1 && p.r[0] == t)).then_some(p)
    };
    let fill = matches!(c, Cmd::Fill { .. } | Cmd::HGradient { .. });
    let all = less(&|_| true).filter(|p| fill || p.n == 0);
    // A panel into the pieces solid pictures leave (their round corners),
    // never into those a later panel does: glass on glass shows what is
    // under it (R705), though its clears are listed here.
    if all.is_none() && matches!(c, Cmd::Panel { .. }) && !solid.is_empty() {
        return less(&|i| solid.contains(&(i as u16)));
    }
    all
}

/// What one frame cost, for the run log (microseconds).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// The CPU's time describing the frame (commands, rows, uploads).
    pub queue_us: u32,
    /// Waited at the start of `draw` for the previous frame's engine work
    /// and for scan-out to leave the picture drawn into.
    pub wait_us: u32,
    /// From queueing the fence to the flip (as seen by `poll`: an upper
    /// bound, set by how often it's called).
    pub engine_us: u32,
    /// Rectangles redrawn.
    pub rects: u32,
    /// Whether the background was rebuilt (whole or in part).
    pub background: bool,
    /// Pixels of the background rebuilt (the whole screen: 307,200).
    pub background_px: u32,
    /// Gradient and translucent rows written by the CPU, and reused from
    /// the ring instead.
    pub rows_written: u32,
    /// See [`Self::rows_written`].
    pub rows_reused: u32,
    /// Text atlases built (a font in a colour not cached).
    pub atlases: u32,
    /// Atlases evicted to make room (the oldest drawn with first).
    pub atlases_evicted: u32,
    /// Glyphs uploaded (each pair's glyphs as they are first drawn).
    pub glyphs: u32,
    /// Pictures uploaded to the image cache.
    pub images: u32,
    /// Pictures dropped from the image cache to make room (the oldest
    /// drawn first).
    pub images_evicted: u32,
    /// Bytes of pictures uploaded.
    pub image_bytes: u32,
    /// Times the frame waited for the engine mid-way (row buffers or a
    /// cache full).
    pub waits: u32,
    /// Command words queued.
    pub words: u32,
    /// Pixels the engine copies or fills, and blends (read, mix, write:
    /// the slower kind), by what it was drawing.
    pub px_copy: u32,
    /// See [`Self::px_copy`]: blended pixels outside text.
    pub px_blend: u32,
    /// See [`Self::px_copy`]: text pixels (glyph blends).
    pub px_text: u32,
    /// See [`Self::px_copy`]: dither pixels.
    pub px_dither: u32,
    /// Pixels converted from the work picture into the screen.
    pub px_convert: u32,
    /// R899: pictures made from their earlier version's copy by their
    /// changed rows, not uploaded whole.
    pub rows_in: u32,
    /// Blits queued.
    pub blits: u32,
    /// Rectangles copied forward from the picture on screen.
    pub forward: u32,
    /// Rectangles copied from the cache instead of drawn.
    pub cache_hits: u32,
    /// Rectangles drawn and then kept in the cache.
    pub cache_stores: u32,
    /// Commands the 2D FIFO wouldn't take (full for 100 ms): the rest of
    /// the frame was dropped and it isn't shown ([`Mbx2dRenderer::fifo_full`]).
    pub fifo_full: u32,
    /// Pictures not drawn (`Cmd::Pic` whose pixels couldn't be had or
    /// placed), and the last of them (R181: never silent).
    pub pics_missed: rp_draw::pics::Misses,
    /// The screen shown copied into the kept picture with this frame
    /// ([`Mbx2dRenderer::keep_shown`]).
    pub kept: bool,
    /// The frame started from the kept picture, drawing only its changes
    /// ([`Mbx2dRenderer::seed`]).
    pub seeded: bool,
    /// Commands not drawn at all: wholly under a later panel's body in
    /// every area drawn (a command reaching its corners or past it is
    /// drawn there only; R191, ADR-0023 rule 3).
    pub hidden: u32,
}

/// The 3D core's dither matrix (`0x650` bit 3, `rp-gpubench` run P2 on
/// the X51v), its top left at the picture's first pixel: a channel goes
/// one step up where the fraction it loses reaches `t` sixteenths of a
/// step (16: never).
pub const DITHER_3D: [[u32; 4]; 4] = [
    [11, 3, 9, 1],
    [7, 15, 5, 13],
    [10, 2, 12, 4],
    [6, 14, 8, 16],
];

/// The dither added at `(x, y)` before the conversion to RGB565 truncates:
/// per channel `step - ceil(t * step / 16)` (step 8 for red and blue, 4
/// for green), so a channel goes one step up exactly where the 3D core's
/// dither raises it (the fraction lost `f` reaches `t * step / 16`); the
/// add saturates at 255, and the top stays the top, as on the core.
#[must_use]
pub const fn dither_at(x: usize, y: usize) -> u32 {
    let t = DITHER_3D[y % 4][x % 4];
    let rb = 8 - (t * 8).div_ceil(16);
    let g = 4 - (t * 4).div_ceil(16);
    rb << 16 | g << 8 | rb
}

/// A 32 bpp surface laid out as the screen (the work picture, the
/// background), for a blit.
const fn wide(at: usize) -> (Format, usize, i32) {
    (Format::BPP32, at, STRIDE as i32)
}

/// An RGB565 surface laid out as the screen (a screen, the wallpaper).
const fn narrow(at: usize) -> (Format, usize, i32) {
    (Format::RGB565, at, STRIDE16 as i32)
}

/// An XRGB8888 pixel as RGB565, each channel's top bits (what the engine
/// writes: `rp-mbx-blend` B7a).
#[must_use]
pub const fn to565(p: u32) -> u16 {
    ((p >> 8) & 0xF800 | (p >> 5) & 0x07E0 | (p >> 3) & 0x001F) as u16
}

/// FNV-1a over a word.
fn fnv(h: u32, w: u32) -> u32 {
    w.to_le_bytes()
        .iter()
        .fold(h, |h, &b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// Draws frames on the 2D engine. `R` is the 2700G register window, `M`
/// its local memory.
pub struct Mbx2dRenderer<R, M> {
    e: Engine<R>,
    mem: M,
    l: Layout,
    /// The picture on screen (0 or 1).
    front: usize,
    prev: [Rect; MAX_DIRTY],
    prev_n: usize,
    /// Frames still to draw whole (the pictures' contents unknown).
    fresh: u8,
    row: usize,
    /// Uploaded pictures: (key, offset in the cache, bytes, frame last
    /// drawn in).
    images: [Option<(usize, usize, usize, u32)>; IMAGES],
    /// The contrast dial the kept panel corners were made with
    /// ([`Frame::dial`]; R630): another drops them.
    dial_seen: rp_draw::DialMap,
    /// The RAM store `Cmd::Pic` names pictures in (none: they draw
    /// nothing).
    pics: Option<&'static rp_draw::pics::Pics<'static>>,
    atlases: [Option<Atlas>; ATLASES],
    /// The letters past ASCII uploaded.
    more: [Past; MORE],
    /// Each glyph-memory chunk's pair: its slot + 1, 0 free.
    chunk_owner: [u8; GCHUNKS],
    /// Frames drawn (stamps the atlases' last use).
    frame_no: u32,
    /// Flips written after waiting [`FLIP_WAIT_US`] for the blanking
    /// without seeing it (written anyway: a refresh may tear).
    pub late_flips: u32,
    /// The longest the CPU ever spun for a scan line to write the planes
    /// on, us (the graphics service sleeps to within 2.2 ms of it).
    pub line_wait_worst: u32,
    /// Refreshes an opening in depth stepped its fade and dimming between
    /// its frames ([`Self::depth_tick`]; wrapping): on screen, each one a
    /// change the eye sees, so a movement's grade counts them (R877).
    pub depth_ticks: u32,
    depth_tick_at: u32,
    /// Holds a finished frame's flip until [`Self::flip`]: the graphics
    /// service draws its 3D areas into the picture first (ADR-0030 G1).
    pub hold: bool,
    /// A finished frame held for [`Self::flip`]: its picture.
    landed: Option<usize>,
    /// The rectangles the last frame drew afresh (not copied forward).
    drawn: [Rect; MAX_DIRTY],
    drawn_n: usize,
    /// Frames the engine didn't finish (each reset it and redraws whole):
    /// a hang.
    pub stalls: u32,
    /// Frames dropped because the 2D FIFO stayed full for 100 ms while
    /// they were queued: counted apart from [`Self::stalls`], so a slow
    /// engine isn't read as a hung one. Such a frame isn't shown; the next
    /// two are drawn whole. Only if its fence never lands either is it
    /// also a stall.
    pub fifo_full: u32,
    /// 2D commands not sent because their rectangle isn't one the engine
    /// draws as asked (empty, inverted, past 13 bits: `cmd::drawable`,
    /// quality audit C47); each would otherwise have drawn nothing, or on
    /// the X51v far outside its picture.
    pub refused: u32,
    /// The frame being queued lost a command (the FIFO stayed full).
    dropping: bool,
    /// The frame queued lost a command: not shown when its fence lands.
    pending_dropped: bool,
    /// Dither each redrawn rectangle (on; tests against the CPU renderer
    /// turn it off).
    pub dither: bool,
    /// Whether a solid 16-bit picture hides what is under it (R1111): the
    /// same pixels either way; off to price what it saves.
    pub solids: bool,
    /// The last frame's costs.
    pub last: FrameStats,
    delay_us: fn(u32),
    now: fn() -> u32,
    ticks_per_ms: u32,
    /// A frame queued, not yet shown: (its picture, its fence, queued at).
    pending: Option<(usize, u32, u32)>,
    /// A flip happened: the old picture may still be scanning out.
    vsync_due: bool,
    /// Where a posted flip's register list is kept ([`Self::post_flips`]).
    flip_list: Option<usize>,
    /// The plane's word of the flip posted, until it is seen landed.
    posted: Option<u32>,
    /// Each frame ends with the engine's job-end mark, raised on the
    /// 2700G's interrupt line ([`Self::end_on_line`]).
    line_end: bool,
    /// The background's hash (None: not built).
    bg_hash: Option<u32>,
    /// The hoisted commands the background holds: each one's key (its
    /// kind, place, colours, clip, and the keys of the hoisted commands
    /// before it that it overlaps, so a change of order counts) and
    /// bounds. A frame whose glass differs rebuilds only where the
    /// differing ones were and are (2026-10-30: a sliding row rebuilt the
    /// whole screen's background, 53-58 ms of CPU a frame on the X51v).
    bg_keys: [(u32, Rect); MAX_CMDS],
    bg_n: usize,
    /// Per command: its key if hoisted (scratch for `draw`).
    keys: [u32; MAX_CMDS],
    /// The last frame's glass, each one's own key (its first [`SEEN_GLASS`];
    /// past them glass is hoisted at first sight, as before R414). Glass
    /// goes into the background the second frame it is seen in place:
    /// moving glass rebuilt the background under it every frame (R414:
    /// Notes' sheets dragged, 204k pixels rebuilt and drawn again, ~25 ms
    /// a frame; a 256-bit set of them still matched ~14% falsely, 23-57k
    /// pixels rebuilt a frame).
    glass_seen: [u32; SEEN_GLASS],
    glass_n: usize,
    /// What each row of the ring holds, kept across frames so a row of
    /// the same colours is written once ([`RowKey`]), and the use stamp
    /// that says whether the engine may still read it.
    row_keys: [Option<RowKey>; ROWS],
    row_used: [u32; ROWS],
    /// Bumped at each frame's start and each full wait: a row stamped
    /// with an older value is no longer read by the engine.
    epoch: u32,
    /// Bumped by [`Self::wallpaper_changed`]: part of the background's hash,
    /// so the background and every cached area made over the old wallpaper
    /// are made again.
    wall_gen: u32,
    /// Rows of the frost written since the wallpaper last changed: read
    /// under Aero glass only once all of them are ([`Self::frost_row`]).
    frost_rows: u16,
    /// Per command: in the background (scratch for `draw`).
    hoist: [bool; MAX_CMDS],
    /// Per command: its bounds (scratch for `draw`).
    bounds: [Rect; MAX_CMDS],
    /// The picture on screen is a whole, finished frame (it can be copied
    /// forward).
    front_whole: bool,
    /// The frame queued finished without a stall.
    pending_whole: bool,
    /// The frame queued was drawn into layer B (`LayerOp::Capture`): never
    /// shown.
    pending_hidden: bool,
    /// A capture's damage, its bounding box, from its part 0 for its part 1
    /// (whose own list is part 0's: it differs from the screen nowhere the
    /// shell can see). A box, not the list: the views a zoom joins differ
    /// almost everywhere, and rp-today's zeroed RAM had 48 bytes left.
    capture_damage: Rect,
    /// Per screen picture, what a layer show left in it (R395): the layer
    /// it holds whole (true: A) except inside its card and band, so the
    /// next show into it whose card and band hold those copies the card
    /// and band alone, not the whole layer again. Cleared by every frame
    /// that is not a show (an ordinary frame draws over the layers' rooms).
    layer_held: [Option<(bool, Rect, Rect)>; 2],
    /// An opening in depth (`LayerOp::Depth`, [`rp_draw::depth`]) under
    /// way on the display's planes ([`Depth`]); `None`: the graphics plane
    /// alone, as ever.
    depth: Option<Depth>,
    /// The frame queued is the opening's: what its flip shows.
    depth_next: bool,
    /// The video plane is free for an opening in depth (the caller's word:
    /// the page layer and the look's fade hold it otherwise). Without it a
    /// `LayerOp::Depth` frame lands at once.
    depth_ok: bool,
    /// Cached areas: (key, rectangle, address).
    cached: [(u32, Rect, usize); CACHED],
    cached_n: usize,
    cache_top: usize,
    /// Keys of areas drawn lately (a ring).
    seen: [u32; SEEN],
    seen_at: usize,
    /// The wallpaper's rows read band by band ([`Self::wallpaper_bands`]):
    /// the first band's row, the bands' height, and per band the base its
    /// rows are read from (laid out as the screen; `None`: the wallpaper).
    bands: (u16, u16, [Option<usize>; BANDS]),
    /// Where the wallpaper changed since the last frame (a band switch):
    /// its background made again and its screen area drawn there only.
    wall_box: ([Rect; WALL_BOXES], usize),
    /// An app's window body ([`Self::set_floor`]): where, and its row's
    /// left and right colours (opaque).
    floor: Option<(Rect, Argb, Argb)>,
    /// The window's backdrop picture (RGB565, laid out as the screen), and
    /// whether this frame's floor is it ([`Self::set_floor_picture`]).
    floor_pic: Option<usize>,
    /// The backdrop picture holds a second screen under its first, itself
    /// lit by the glass streaks ([`Self::set_floor_frost`]): what Aero
    /// glass inside the window reads.
    floor_frost: bool,
    floor_is_pic: bool,
    /// Counts [`Self::set_floor_picture`] calls: new pixels, maybe at the
    /// same place (R414: the 3D compose's backdrop copy follows it).
    floor_gen: u32,
    /// Where the floor came or went since the last frame: the background
    /// made again there, the screen only where the frame says (a screen
    /// kept from before, Today's, is still right).
    floor_box: Option<Rect>,
    /// The kept picture ([`Layout::kept`]): the wallpaper generation the
    /// screen copied into it was drawn over, and whether the frame that
    /// copied it landed whole (`None`: nothing kept, or not usable).
    kept: Option<(u32, Option<u32>, bool)>,
    /// Which screen the kept picture holds: one up each time another is put
    /// there ([`Self::kept_number`]).
    kept_no: u32,
    /// The wallpaper written since the last change, named by the caller
    /// ([`Self::wallpaper_is`]; `None`: unnamed).
    wall_id: Option<u32>,
    /// The screen shown is copied into the kept picture by the next frame.
    keep_next: bool,
    /// The frame in flight copies it (confirmed when it lands).
    keep_landing: bool,
    /// The next frame starts from the kept picture.
    seed_next: bool,
}

/// Areas a band switch redraws at most (more are merged).
pub const WALL_BOXES: usize = 4;

/// Bands of the wallpaper that can be read from elsewhere
/// ([`Mbx2dRenderer::wallpaper_bands`]).
pub const BANDS: usize = 16;

/// The longest wait for the blanking before a flip, us: a refresh (16.6 ms
/// at 60 Hz, 17.7 at Windows Mobile's 56 Hz) and a little.
pub const FLIP_WAIT_US: u32 = 18_000;

/// The scan lines an opening's video plane may begin to be set up on: past
/// the flip lines, and a line or two before its place is taken at 643.
pub const PLACE_FROM: core::ops::RangeInclusive<u32> = 3..=*rp_drv_mbx_display::PLACE_LINES.start();

/// The whole screen.
const SCREEN: Rect = Rect::new(0, 0, W, H);

impl<R: RegisterBus, M: LocalMem> Mbx2dRenderer<R, M> {
    /// A renderer on `regs` (the 2700G register window), `mem`, laid out
    /// as `l`; the clock for the engine's timeouts is `now` at
    /// `ticks_per_ms`. Call [`Self::wallpaper_row`] for every line, then
    /// [`Self::show`].
    pub fn new(regs: R, mem: M, l: Layout, now: fn() -> u32, ticks_per_ms: u32) -> Self {
        renderer_start!(regs, mem, l, now, ticks_per_ms; value)
    }

    /// The 2700G memory it stores through (its upload counters, if it
    /// keeps any).
    #[must_use]
    pub fn mem(&self) -> &M {
        &self.mem
    }

    /// [`Self::new`] made straight into `slot`, a field at a time: made on
    /// the stack and moved, the renderer took a 4.7 KB frame at the
    /// image's start (`cargo xtask stacks`, P6).
    pub fn new_in(
        slot: &mut core::mem::MaybeUninit<Self>,
        regs: R,
        mem: M,
        l: Layout,
        now: fn() -> u32,
        ticks_per_ms: u32,
    ) -> &mut Self {
        renderer_start!(regs, mem, l, now, ticks_per_ms; slot,)
    }
}

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`): one list for `new` and `new_in`.
macro_rules! renderer_start {
    ($regs:expr, $mem:expr, $l:expr, $now:expr, $tpm:expr; $($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Mbx2dRenderer {
            e: Engine::new($regs, $l.fence, $now, $tpm),
            mem: $mem,
            l: $l,
            front: 0,
            prev: [Rect::default(); MAX_DIRTY],
            prev_n: 0,
            fresh: 2,
            row: 0,
            images: [None; IMAGES],
            dial_seen: rp_draw::DialMap::NONE,
            pics: None,
            atlases: [None; ATLASES],
            more: [Past::NONE; MORE],
            chunk_owner: [0; GCHUNKS],
            frame_no: 0,
            late_flips: 0,
            line_wait_worst: 0,
            depth_ticks: 0,
            depth_tick_at: 0,
            hold: false,
            landed: None,
            drawn: [Rect::new(0, 0, 0, 0); MAX_DIRTY],
            drawn_n: 0,
            stalls: 0,
            fifo_full: 0,
            refused: 0,
            dropping: false,
            pending_dropped: false,
            dither: true,
            solids: true,
            last: FrameStats::default(),
            delay_us: |_| {},
            now: $now,
            ticks_per_ms: $tpm,
            pending: None,
            vsync_due: false,
            flip_list: None,
            posted: None,
            line_end: false,
            bg_hash: None,
            bg_keys: [(0, Rect::new(0, 0, 0, 0)); MAX_CMDS],
            bg_n: 0,
            keys: [0; MAX_CMDS],
            glass_seen: [0; SEEN_GLASS],
            glass_n: 0,
            row_keys: [None; ROWS],
            row_used: [0; ROWS],
            epoch: 1,
            wall_gen: 0,
            frost_rows: 0,
            front_whole: false,
            pending_whole: false,
            pending_hidden: false,
            capture_damage: Rect::new(0, 0, 0, 0),
            layer_held: [None; 2],
            depth: None,
            depth_next: false,
            depth_ok: true,
            cached: [(0, Rect::new(0, 0, 0, 0), 0); CACHED],
            cached_n: 0,
            cache_top: 0,
            seen: [0; SEEN],
            seen_at: 0,
            hoist: [false; MAX_CMDS],
            bounds: [Rect::new(0, 0, 0, 0); MAX_CMDS],
            bands: (0, 1, [None; BANDS]),
            wall_box: ([Rect::new(0, 0, 0, 0); WALL_BOXES], 0),
            floor: None,
            floor_pic: None,
            floor_frost: false,
            floor_is_pic: false,
            floor_gen: 0,
            floor_box: None,
            kept: None,
            kept_no: 0,
            wall_id: None,
            keep_next: false,
            keep_landing: false,
            seed_next: false,
        })
    };
}
use renderer_start;

impl<R: RegisterBus, M: LocalMem> Mbx2dRenderer<R, M> {
    /// Row `y` of the wallpaper set from RGB565 pixels (a window's
    /// backdrop round the radar's map: `rp_app::aurora::rows`).
    pub fn wallpaper_row565(&mut self, y: u16, px: &[u16]) {
        let n = px.len().min(usize::from(W)) & !1;
        let mut buf = [0u32; CHUNK];
        for (k, pair) in px[..n].chunks(2 * CHUNK).enumerate() {
            let words = pair.len() / 2;
            for (i, w) in buf[..words].iter_mut().enumerate() {
                *w = u32::from(pair[2 * i]) | u32::from(pair[2 * i + 1]) << 16;
            }
            self.mem.store(
                self.l.wallpaper + usize::from(y) * STRIDE16 + 4 * CHUNK * k,
                &buf[..words],
            );
        }
    }

    /// Row `y` of the frost (the wallpaper blurred, `rp_draw::frost::row`),
    /// RGB565. Once every row is in, Aero glass reads it in place of the
    /// wallpaper (the background made again then); rows written in order
    /// after the wallpaper's, row 0 starting a new frost. The living sky's
    /// rows and the radar's map leave it as it is: a blur of the picture
    /// under them, and Aero glass is over the wallpaper only.
    pub fn frost_row(&mut self, y: u16, px: &[u16]) {
        let n = px.len().min(usize::from(W)) & !1;
        let mut buf = [0u32; CHUNK];
        for (k, pair) in px[..n].chunks(2 * CHUNK).enumerate() {
            let words = pair.len() / 2;
            for (i, w) in buf[..words].iter_mut().enumerate() {
                *w = u32::from(pair[2 * i]) | u32::from(pair[2 * i + 1]) << 16;
            }
            self.mem.store(
                self.l.frost + usize::from(y) * STRIDE16 + 4 * CHUNK * k,
                &buf[..words],
            );
        }
        // Row 0 starts a new frost: the old one isn't read until it's whole.
        // What the glass shows changes when a frost starts or is whole:
        // every picture and area kept from before is made again
        // (`wallpaper_changed`).
        if y == 0 && self.frost_rows != 0 {
            self.frost_rows = 0;
            self.wallpaper_changed();
        }
        if y == self.frost_rows {
            self.frost_rows += 1;
            if self.frost_rows == H {
                self.wallpaper_changed();
            }
        }
    }

    /// Stores line `y` of the wallpaper (`W` XRGB8888 pixels) as RGB565,
    /// each channel's top bits: pass a row already quantised to 16 bits
    /// (`rp-today`'s Floyd-Steinberg, the look the decision was on
    /// 2026-10-17), or its gradients band.
    pub fn wallpaper_row(&mut self, y: u16, px: &[u32]) {
        let n = px.len().min(usize::from(W)) & !1;
        let mut buf = [0u32; CHUNK];
        for (k, pair) in px[..n].chunks(2 * CHUNK).enumerate() {
            let words = pair.len() / 2;
            for (i, w) in buf[..words].iter_mut().enumerate() {
                *w = u32::from(to565(pair[2 * i])) | u32::from(to565(pair[2 * i + 1])) << 16;
            }
            self.mem.store(
                self.l.wallpaper + usize::from(y) * STRIDE16 + 4 * CHUNK * k,
                &buf[..words],
            );
        }
    }

    /// A finished frame held for [`Self::flip`] ([`Self::hold`]): the
    /// address of its picture.
    #[must_use]
    pub fn landed(&self) -> Option<usize> {
        self.landed.map(|k| self.l.screens[k])
    }

    /// The wallpaper was rewritten ([`Self::wallpaper_row`], with no frame
    /// in flight): the background and the area cache are made again, and the
    /// whole screen is drawn afresh.
    pub fn wallpaper_changed(&mut self) {
        self.wall_gen = self.wall_gen.wrapping_add(1);
        self.wall_id = None;
        self.bg_hash = None;
        self.row_keys = [None; ROWS];
        self.fresh = 2;
    }

    /// Reads the wallpaper's rows from `top` on, `h` at a time, band `k`'s
    /// from `bands[k]` (an RGB565 picture `W` pixels wide, its rows
    /// `STRIDE16` apart, from the allocator: the graphics service checks
    /// it) or, where `None` or past the list, from the wallpaper itself;
    /// `changed` is all the screen this changes, in up to [`WALL_BOXES`]
    /// areas (more are merged; R184 step 2: a radar frame composed once into
    /// its bands, a loop step switching them, the areas where the rain
    /// differs). The background and the screen are made again there only,
    /// not whole, and cached areas over them are dropped. No bands (`&[]`)
    /// reads the wallpaper alone again.
    pub fn wallpaper_bands(&mut self, top: u16, h: u16, bands: &[Option<usize>], changed: &[Rect]) {
        let mut b = [None; BANDS];
        for (k, (out, at)) in b.iter_mut().zip(bands).enumerate() {
            let row = usize::from(top) + k * usize::from(h);
            *out = at.map(|a| a.wrapping_sub(row * STRIDE16));
        }
        self.bands = (top, h.max(1), b);
        for c in changed {
            self.wall_moved(*c);
        }
    }

    /// An app's own window (R201, 2026-11-14): inside `r` the floor under
    /// everything is one row, `left` to `right` (opaque), drawn down it
    /// with source stride 0, where the wallpaper would be read. Glass over
    /// it blends over the window, not the wallpaper; no picture is kept
    /// for it (a 960-word row from the row cache, not a 541 KB band).
    /// `None`: the wallpaper again. Taken from each frame drawn
    /// (`Frame::floor`), so a picture composed ahead for another screen
    /// never inherits it.
    fn set_floor(&mut self, floor: Option<(Rect, Argb, Argb)>, picture: bool) {
        let floor = floor.map(|(r, a, b)| (r, a | 0xFF00_0000, b | 0xFF00_0000));
        let picture = picture && self.floor_pic.is_some() && floor.is_some();
        if floor == self.floor && picture == self.floor_is_pic {
            return;
        }
        self.floor_is_pic = picture;
        for (r, _, _) in [self.floor, floor].into_iter().flatten() {
            let r = r.intersect(&SCREEN);
            self.floor_box = Some(self.floor_box.map_or(r, |b| b.union(&r)));
            self.drop_cached(r);
        }
        self.floor = floor;
    }

    /// The window's backdrop picture (design-language.md version 3: light
    /// behind the glass): `at` holds a screen of RGB565, laid out as the
    /// wallpaper is, from the allocator (the graphics service checks it,
    /// ADR-0023 rule 7); a frame whose floor is the picture
    /// (`Frame::floor_picture`) reads it where it would read the wallpaper,
    /// one copy, as the wallpaper costs. Call again when its pixels change
    /// (another app's backdrop painted into it); `None` gives it back.
    pub fn set_floor_picture(&mut self, at: Option<usize>) {
        self.floor_pic = at;
        self.floor_frost = false;
        self.floor_gen = self.floor_gen.wrapping_add(1);
        // What was drawn over the old picture is stale.
        if let Some((r, _, _)) = self.floor {
            let r = r.intersect(&SCREEN);
            self.floor_box = Some(self.floor_box.map_or(r, |b| b.union(&r)));
            self.drop_cached(r);
        }
        if at.is_none() {
            self.floor_is_pic = false;
        }
    }

    /// The backdrop picture just set holds a second screen right under its
    /// first (`STRIDE16 x H` bytes on): the same picture lit by the glass
    /// streaks (`rp_draw::frost::light`). Aero glass inside the window
    /// reads that one, as glass over the wallpaper reads the frost, so the
    /// streaks are in every glass panel, an app's too (2026-12-05). Call
    /// after each [`Self::set_floor_picture`]; without it glass in a
    /// window reads the backdrop as it is.
    pub fn set_floor_frost(&mut self, on: bool) {
        self.floor_frost = on && self.floor_pic.is_some();
    }

    /// The wallpaper changed under `c`: its background made again there,
    /// and cached areas over it (holding the old) dropped.
    fn wall_moved(&mut self, c: Rect) {
        let c = c.intersect(&SCREEN);
        if c.is_empty() {
            return;
        }
        let (boxes, n) = &mut self.wall_box;
        if *n < WALL_BOXES {
            boxes[*n] = c;
            *n += 1;
        } else {
            boxes[WALL_BOXES - 1] = boxes[WALL_BOXES - 1].union(&c);
        }
        self.drop_cached(c);
    }

    /// Cached areas over `c` dropped (they hold what was under them).
    fn drop_cached(&mut self, c: Rect) {
        let mut k = 0;
        while k < self.cached_n {
            if self.cached[k].1.intersect(&c).is_empty() {
                k += 1;
            } else {
                self.cached_n -= 1;
                self.cached[k] = self.cached[self.cached_n];
            }
        }
    }

    /// Pictures drawn from memory that was rewritten (the glass's art made
    /// again at another darkness, O3b; with no frame in flight): every
    /// uploaded picture is dropped, so each is uploaded afresh when next
    /// drawn (the cache is keyed by address, which a rewrite keeps), and
    /// the whole screen is drawn again.
    pub fn images_changed(&mut self) {
        self.images = [None; IMAGES];
        self.invalidate_all();
    }

    /// Draws the whole screen afresh on the next two frames (an area that
    /// was another engine's comes back).
    pub fn invalidate_all(&mut self) {
        self.fresh = 2;
        self.row_keys = [None; ROWS];
    }

    /// Keeps the screen as shown now: the next frame first copies the
    /// picture on screen into the kept picture ([`Layout::kept`]), one
    /// engine copy queued ahead of its drawing (no CPU wait), so a later
    /// frame can start from it ([`Self::seed`]). For a screen being left
    /// that will be come back to (the ruling of 2026-11-12 on R191: Today's
    /// last picture). Nothing is kept while the wallpaper reads bands from
    /// elsewhere (their pictures may change unseen).
    pub fn keep_shown(&mut self) {
        self.keep_next = true;
    }

    /// Names the wallpaper written since the last change ([`Self::wallpaper_row`],
    /// [`Self::wallpaper_changed`]): the caller's word that the same `id`
    /// always means the same pixels. A screen kept over it stays usable
    /// across changes that end with the same wallpaper written again (the
    /// radar's map written into the wallpaper's rows and the wallpaper put
    /// back: run today-0138 refused Today's kept screen after three such
    /// round trips, its pixels the same).
    pub fn wallpaper_is(&mut self, id: u32) {
        self.wall_id = Some(id);
    }

    /// Whether the kept picture holds a whole screen drawn over the
    /// wallpaper as it is now (unchanged since, or the same named one
    /// written again; the wallpaper alone, no bands).
    #[must_use]
    pub fn kept_ok(&self) -> bool {
        let same_wall = |g: u32, id: Option<u32>| {
            g == self.wall_gen || id.is_some_and(|id| self.wall_id == Some(id))
        };
        matches!(self.kept, Some((g, id, true)) if same_wall(g, id))
            && self.bands.2.iter().all(Option::is_none)
    }

    /// The kept picture's address ([`Layout::kept`]): a screen composed
    /// ahead into it by the graphics service, then [`Self::kept_composed`].
    #[must_use]
    pub const fn kept_at(&self) -> usize {
        self.l.kept
    }

    /// A screen is being composed into the kept picture (`None`: nothing
    /// usable until it lands), or has landed (`Some(whole)`): over the
    /// wallpaper as it is now.
    pub fn kept_composed(&mut self, landed: Option<bool>) {
        self.kept_no = self.kept_no.wrapping_add(1);
        self.kept = landed.map(|whole| (self.wall_gen, self.wall_id, whole));
    }

    /// The number of the screen the kept picture holds, while it is usable
    /// ([`Self::kept_ok`]): another once anything else was kept or composed
    /// there, so what is taken from it later is taken from the screen meant.
    #[must_use]
    pub fn kept_number(&self) -> Option<u32> {
        self.kept_ok().then_some(self.kept_no)
    }

    /// The next frame starts from the kept picture: copied whole into the
    /// picture drawn into, then only the frame's damage drawn over it, so
    /// the caller marks only where its list differs from the kept screen's
    /// (`rp_draw::changes`). `false` (nothing changes) when the kept
    /// picture can't be used: the caller then draws whole. If the kept
    /// picture turns unusable before the frame, the frame is drawn whole.
    pub fn seed(&mut self) -> bool {
        self.seed_next = self.kept_ok();
        self.seed_next
    }

    /// Shows the frame held by [`Self::hold`].
    pub fn flip(&mut self) {
        if let Some(k) = self.landed.take() {
            self.show_picture(k);
        }
    }

    /// [`Self::flip`] without a wait: the held frame shown if the scan is on
    /// the flip lines now, else `false`, nothing written and the frame still
    /// held: the caller sleeps to the next refresh's in place of spinning
    /// to them (a caller held up between its own look at the line and the
    /// flip). An opening in depth's first is placed before
    /// ([`Self::depth_place`]).
    pub fn try_flip(&mut self) -> bool {
        let Some(k) = self.landed else {
            return true;
        };
        if !rp_drv_mbx_display::flip_start(rp_drv_mbx_display::scan_line(&mut self.e.regs)) {
            return false;
        }
        self.landed = None;
        self.show_picture(k);
        true
    }

    /// With no frame queued or held, the picture not on screen: the two
    /// pictures then hold the same frame (the last two frames are drawn
    /// into both), so drawing into it (3D) and [`Self::flip_back`]ing is
    /// a whole frame. Waits for scan-out to leave it first.
    pub fn back(&mut self) -> Option<usize> {
        if self.pending.is_some() || self.landed.is_some() || self.prev_n != 0 {
            return None;
        }
        self.wait_scanout();
        Some(self.l.screens[1 - self.front])
    }

    /// Shows the picture [`Self::back`] gave.
    pub fn flip_back(&mut self) {
        if self.pending.is_none() && self.landed.is_none() {
            self.show_picture(1 - self.front);
        }
    }

    /// Whether screen 0, the one in the chip's own memory, is the picture
    /// shown and the only one read: the local memory can then sleep (R659).
    /// Where screen 1 is shown, the last frame's changes are copied into
    /// screen 0 as the next frame would, and it is shown: the same picture,
    /// so nothing is seen. Where screen 0 is owed a whole drawing (the last
    /// frame was the one after a new background, a closed window, a game),
    /// the whole picture shown is copied and the drawing stays owed: nothing
    /// else draws on a still screen, and waiting for it kept the chip awake
    /// for as long as the page stood. `false`: not yet (that flip, or a
    /// frame in flight); ask again when still.
    pub fn rest_on_screen_0(&mut self) -> bool {
        if self.pending.is_some() || self.landed.is_some() || self.flip_posted() || !self.settled()
        {
            return false;
        }
        if self.front == 0 {
            return true;
        }
        let [safe, other] = self.l.screens;
        let (mut prev, mut n) = (self.prev, self.prev_n);
        if self.fresh != 0 {
            (prev[0], n) = (SCREEN, 1);
        }
        if n > 0 && !self.copy_screens(safe, other, &prev[..n]) {
            return false;
        }
        self.prev_n = 0;
        self.show_picture(0);
        false
    }

    /// The two screens' addresses (screen 0 inside the safe region,
    /// `rp-vram-map`).
    #[must_use]
    pub const fn screens(&self) -> [usize; 2] {
        self.l.screens
    }

    /// The address of the picture on screen.
    #[must_use]
    pub fn front(&self) -> usize {
        self.l.screens[self.front]
    }

    /// Drops the frame held by [`Self::hold`] without showing it: the caller
    /// copied its changes into the picture on screen ([`Self::copy_screens`];
    /// C71 ruling R-B, the graphics service's 3D frames). Both pictures then
    /// hold the frame, so the next one is drawn into the same back picture.
    pub fn keep_front(&mut self) {
        self.landed = None;
    }

    /// Waits (40 ms at most) for scan-out to leave the picture it showed
    /// before the last flip: from then on only the picture on screen is
    /// read (C71: the 3D core starts only while the display reads inside
    /// the safe region).
    pub fn settle(&mut self) {
        self.wait_scanout();
    }

    /// [`Self::settle`] without waiting: whether scan-out has left the
    /// picture it showed before the last flip (R20's option 1 copies into
    /// that picture only then, the graphics service's frame loop never
    /// blocked).
    pub fn settled(&mut self) -> bool {
        if self.vsync_due
            && self.e.regs.read32(rp_drv_mbx_display::reg::DINTRS)
                & rp_drv_mbx_display::event::VEVENT0
                == 0
        {
            return false;
        }
        self.vsync_due = false;
        true
    }

    /// The backdrop behind a list slid on the page layer (R524): each of
    /// `parts` copied from the plain backdrop at `floor.0`, or its lit copy
    /// at `floor.1` (both laid out as the screen), into the picture not on
    /// screen, after anything the frame just handed in draws there and under
    /// its fence (it lands with it, [`Self::hold`]). With no frame handed in
    /// (nothing of it was the 2D engine's), a frame of these copies alone.
    /// In `area` the screens are then the caller's, until a frame draws
    /// there ([`Self::drawn`]). `false`, nothing done: a frame already
    /// landed, waiting to be shown.
    ///
    /// First, under the same fence, each of `twins` copied inside a 32-bit
    /// picture (its address, stride in bytes and width, then the run's
    /// first row, the row it goes to, and its rows): the slid rows' second
    /// copies, so the CPU writes each row once (slide-9b on the X51v: the
    /// rows went in at about 12 MB/s; the bus itself takes 32-41,
    /// docs/hw/2700g.md).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn behind(
        &mut self,
        area: Rect,
        floor: (usize, usize),
        twins: (usize, i32, u16, &[(u16, u16, u16)]),
        parts: &mut Parts<'_>,
    ) -> bool {
        if self.landed.is_some() {
            return false;
        }
        let t0 = (self.now)();
        let joined = self.pending.is_some();
        let stalls0 = self.stalls;
        if !joined {
            self.wait_scanout();
            self.last = FrameStats::default();
            self.dropping = false;
            self.drawn_n = 0;
            let mut state = [0u32; 6];
            state[0] = cmd::SCALE_1_TO_1;
            state[1..4].copy_from_slice(&cmd::key(0, 0));
            state[4..].copy_from_slice(&cmd::blend(BLEND_DELL_TEXT));
            self.submit(&state);
        }
        let (pic, stride, w, runs) = twins;
        for &(from, to, n) in runs {
            let at = |row: u16| pic + usize::from(row) * stride as usize;
            self.copy_as(
                (Format::BPP32, at(to), stride),
                (Format::BPP32, at(from), stride),
                Rect::new(0, 0, w, n),
            );
        }
        let back = self.pending.map_or(1 - self.front, |p| p.0);
        let dst = self.l.screens[back];
        parts(&mut |r, lit| {
            let r = r.intersect(&area);
            if !r.is_empty() {
                self.copy_as(narrow(dst), narrow(if lit { floor.1 } else { floor.0 }), r);
            }
        });
        let n = self.seal();
        if self.dropping {
            self.fresh = 2;
        }
        let queued = self.pending.map_or((self.now)(), |p| p.2);
        self.pending = Some((back, n, queued));
        self.pending_whole &= !joined || self.stalls == stalls0;
        if !joined {
            self.pending_whole = self.stalls == stalls0 && !self.dropping;
        }
        self.pending_dropped = self.dropping;
        self.last.queue_us = self.last.queue_us.saturating_add(self.us_since(t0));
        true
    }

    /// Copies `rects` of the screen at `src` into the one at `dst` on the 2D
    /// engine, and waits for them (C71 ruling R-B: 2D's changes into screen
    /// 0 before a 3D render, the 3D area back into screen 1 after it).
    /// `false`: the engine stalled (reset on the next frame, which is then
    /// drawn whole).
    pub fn copy_screens(&mut self, dst: usize, src: usize, rects: &[Rect]) -> bool {
        let mut ok = true;
        for &r in rects {
            self.last.px_copy += u32::from(r.w) * u32::from(r.h);
            self.last.blits += 1;
            match cmd::blit(
                narrow(dst),
                narrow(src),
                (r.x, r.y),
                Self::coords(r),
                ROP_SRCCOPY,
                0,
                0,
            ) {
                Some((w, n)) => ok &= self.e.submit(&w[..n]).is_ok(),
                None => self.refused += 1,
            }
        }
        let mem = &self.mem;
        ok &= self.e.finish_with(200_000, |at| mem.load(at)).is_ok();
        if !ok {
            self.stalls += 1;
            self.fresh = 2;
        }
        ok
    }

    /// A card moved up inside the screen picture at `at` and what it lay on
    /// put back (R1197, a flick to Today): `card` is where it goes and the
    /// row its first comes from; `strip` is filled from the RGB565 picture
    /// `under` (its address and stride), from its pixel `uv`. Handed to the
    /// engine, nothing waited for: it takes them in order, rows downward, so
    /// a card copied up over itself is whole.
    pub fn lift_card(
        &mut self,
        at: usize,
        card: Option<(Rect, u16)>,
        strip: Rect,
        under: (usize, i32),
        uv: (u16, u16),
    ) {
        let below = (Format::RGB565, under.0, under.1);
        let own = card.map(|(to, y)| (narrow(at), (to.x, y), to));
        let left = (strip.h > 0).then_some((below, uv, strip));
        for (src, from, to) in own.into_iter().chain(left) {
            match cmd::blit(narrow(at), src, from, Self::coords(to), ROP_SRCCOPY, 0, 0) {
                Some((w, n)) => {
                    let full = self.e.submit(&w[..n]).is_err();
                    self.fifo_full += u32::from(full);
                }
                None => self.refused += 1,
            }
        }
    }

    /// `frame`'s damaged areas drawn into the screen picture at `at`, which
    /// is not the renderer's to show (R1197: the bars going on in the
    /// picture that fades as a flick goes to Today): composed over the
    /// wallpaper in the work picture as any frame's are, so its pixels are
    /// the same ones, but the background's glass, the screens' damage and
    /// the kept picture stay as they are and nothing is flipped. Handed to
    /// the engine, not waited for. `false`, nothing drawn: the last frame
    /// is still on its way.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn draw_over(&mut self, frame: &Frame, at: usize) -> bool {
        if !self.poll() {
            return false;
        }
        let t0 = (self.now)();
        self.count_frame(frame);
        self.dropping = false;
        // (nothing queued reads the row ring now)
        self.epoch = self.epoch.wrapping_add(1);
        let mut state = [0u32; 6];
        state[0] = cmd::SCALE_1_TO_1;
        state[1..4].copy_from_slice(&cmd::key(0, 0));
        state[4..].copy_from_slice(&cmd::blend(BLEND_DELL_TEXT));
        self.submit(&state);
        let work = self.l.work;
        for r in frame.dirty() {
            let clip = r.intersect(&SCREEN);
            if clip.is_empty() {
                continue;
            }
            self.wallpaper(work, clip);
            for (c, own) in frame.cmds_clipped().take(MAX_CMDS) {
                let t = own.intersect(&clip);
                if !c.bounds(frame).intersect(&t).is_empty() {
                    self.command(frame, c, t, work);
                }
            }
            if self.dither {
                self.dither_rect(self.l.work, clip);
            }
            self.convert(at, clip);
            self.last.rects += 1;
        }
        let n = self.seal();
        if self.dropping {
            // (as `draw`: what it cached may be half made)
            self.bg_hash = None;
            self.cached_n = 0;
            self.fresh = 2;
        }
        self.pending = Some((1 - self.front, n, (self.now)()));
        self.pending_whole = false;
        self.pending_dropped = false;
        self.pending_hidden = true;
        self.last.queue_us = self.us_since(t0);
        true
    }

    /// A moving sprite laid over what lies under it, out of sight (R860, the
    /// globe of the startup and shutdown screens): `area` of the RGB565
    /// picture `clean` (its address and stride; laid out from the screen's
    /// corner) into the 32-bit room `scratch` (`stride` bytes a row, `area`'s
    /// corner first), then the straight ARGB `sprite` (its address and
    /// stride) over it at `at`. Handed to the engine, not waited for;
    /// [`Self::sprite_land`] puts it on the screen.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn sprite_over(
        &mut self,
        clean: (usize, i32),
        (scratch, stride): (usize, i32),
        area: Rect,
        sprite: (usize, i32),
        at: Rect,
    ) {
        let mut state = [0u32; 6];
        state[0] = cmd::SCALE_1_TO_1;
        state[1..4].copy_from_slice(&cmd::key(0, 0));
        state[4..].copy_from_slice(&cmd::blend(BLEND_DELL_TEXT));
        let room = (Format::BPP32, scratch, stride);
        let whole = Rect::new(0, 0, area.w, area.h);
        let on = Rect::new(at.x - area.x, at.y - area.y, at.w, at.h);
        let mut full = self.e.submit(&state).is_err();
        for blit in [
            cmd::blit(
                room,
                (Format::RGB565, clean.0, clean.1),
                (area.x, area.y),
                Self::coords(whole),
                ROP_SRCCOPY,
                0,
                0,
            ),
            cmd::blit(
                room,
                (Format::BPP32, sprite.0, sprite.1),
                (0, 0),
                Self::coords(on),
                ROP_SRCCOPY,
                OP_BLEND,
                0,
            ),
        ] {
            match blit {
                Some((w, n)) => full |= self.e.submit(&w[..n]).is_err(),
                None => self.refused += 1,
            }
        }
        self.fifo_full += u32::from(full);
    }

    /// `area` of the RGB565 screen picture at `screen` from the 32-bit room
    /// `scratch` ([`Self::sprite_over`]). Handed to the engine: begun in the
    /// blanking it stays ahead of the scan (~3 us a row against 26).
    pub fn sprite_land(&mut self, screen: usize, (scratch, stride): (usize, i32), area: Rect) {
        match cmd::blit(
            narrow(screen),
            (Format::BPP32, scratch, stride),
            (0, 0),
            Self::coords(area),
            ROP_SRCCOPY,
            0,
            0,
        ) {
            Some((w, n)) => self.fifo_full += u32::from(self.e.submit(&w[..n]).is_err()),
            None => self.refused += 1,
        }
    }

    /// `area` (from the screen's corner on) of the RGB565 screen picture at
    /// `screen` kept at `clean` ([`Self::sprite_over`]'s), and waited for.
    /// `false`: the engine stalled.
    pub fn sprite_keep(&mut self, clean: (usize, i32), screen: usize, area: Rect) -> bool {
        if let Some((w, n)) = cmd::blit(
            (Format::RGB565, clean.0, clean.1),
            narrow(screen),
            (area.x, area.y),
            Self::coords(area),
            ROP_SRCCOPY,
            0,
            0,
        ) {
            self.fifo_full += u32::from(self.e.submit(&w[..n]).is_err());
        }
        self.finish()
    }

    /// `px` (an even count) into the screen picture at `screen` from
    /// `(x, y)` on, `x` even, by the CPU: for a picture made outside any
    /// frame (R860's floor), the engine's work done.
    pub fn screen_part(&mut self, screen: usize, (x, y): (u16, u16), px: &[u16]) {
        let at = screen + usize::from(y) * STRIDE16 + 2 * usize::from(x & !1);
        let mut words = [0u32; W as usize / 2];
        let n = px.len().min(usize::from(W)) / 2;
        for (w, two) in words.iter_mut().zip(px.as_chunks::<2>().0) {
            *w = u32::from(two[0]) | u32::from(two[1]) << 16;
        }
        self.mem.store(at, &words[..n]);
    }

    /// The picture not on screen shown, whatever the renderer drew last
    /// (R860's floor, made by [`Self::screen_part`]). The caller is on the
    /// flip lines.
    pub fn show_other(&mut self) {
        self.show_picture(1 - self.front);
    }

    /// A picture made outside the renderer is on the screen: the next two
    /// frames are drawn whole.
    pub fn screen_taken(&mut self) {
        self.fresh = 2;
        self.prev_n = 0;
    }

    /// Copies the screen picture at `src`'s rows `y0 .. y0 + rows`, whole
    /// width, into the RGB565 picture at `dst` whose rows lie `stride`
    /// bytes apart, on the 2D engine, and waits: a carousel face taken as
    /// its page is left (SPB-3d: read in place by the 3D core at a power
    /// of two stride, which a 480-pixel screen row isn't). `false`: the
    /// engine stalled (reset on the next frame, drawn whole).
    pub fn copy_rows_out(
        &mut self,
        dst: usize,
        stride: u32,
        src: usize,
        y0: u16,
        rows: u16,
    ) -> bool {
        let ok = self.send_rows_out(dst, stride, src, y0, rows);
        let mem = &self.mem;
        let done = self.e.finish_with(200_000, |at| mem.load(at)).is_ok();
        if ok && !done {
            self.stalls += 1;
            self.fresh = 2;
        }
        ok && done
    }

    /// [`Self::copy_rows_out`] handed to the engine and not waited for: it
    /// runs before whatever is drawn next, so it reads the screen as it is
    /// now ([`Self::finish`] before the picture is read).
    pub fn send_rows_out(
        &mut self,
        dst: usize,
        stride: u32,
        src: usize,
        y0: u16,
        rows: u16,
    ) -> bool {
        self.last.px_copy += u32::from(W) * u32::from(rows);
        self.last.blits += 1;
        let ok = match cmd::blit(
            (Format::RGB565, dst, stride as i32),
            narrow(src),
            (0, y0),
            (0, 0, W, rows),
            ROP_SRCCOPY,
            0,
            0,
        ) {
            Some((w, n)) => self.e.submit(&w[..n]).is_ok(),
            None => {
                self.refused += 1;
                return false;
            }
        };
        if !ok {
            self.stalls += 1;
            self.fresh = 2;
        }
        ok
    }

    /// Everything handed to the engine done (`false`: it stalled).
    pub fn finish(&mut self) -> bool {
        let mem = &self.mem;
        let ok = self.e.finish_with(200_000, |at| mem.load(at)).is_ok();
        if !ok {
            self.stalls += 1;
            self.fresh = 2;
        }
        ok
    }

    /// The rectangles the last frame drew afresh (the whole screen for a
    /// whole frame), not those copied forward.
    #[must_use]
    pub fn drawn(&self) -> &[Rect] {
        &self.drawn[..self.drawn_n]
    }

    /// Waits (40 ms at most) for scan-out to leave the picture not on
    /// screen, after a flip.
    fn wait_scanout(&mut self) {
        if self.vsync_due {
            let t = (self.now)();
            while self.e.regs.read32(rp_drv_mbx_display::reg::DINTRS)
                & rp_drv_mbx_display::event::VEVENT0
                == 0
                && self.us_since(t) < 40_000
            {}
            self.vsync_due = false;
        }
    }

    fn show_picture(&mut self, k: usize) {
        self.present(k);
        // On the flip lines the old picture's last row is already sent and
        // the next refresh reads the new one: it is free now. (Its event,
        // line 643's, has just passed: cleared and waited for here, it cost
        // each of an opening's frames a refresh, radiorun19-fifth.)
        if rp_drv_mbx_display::flip_line(rp_drv_mbx_display::scan_line(&mut self.e.regs)) {
            self.vsync_due = false;
            return;
        }
        // A late one: the old picture may scan out until the frame's end.
        rp_drv_mbx_display::ack_events(&mut self.e.regs, rp_drv_mbx_display::event::VEVENT0);
        self.vsync_due = true;
    }

    /// The picture store `Cmd::Pic` reads from.
    pub fn set_pics(&mut self, pics: &'static rp_draw::pics::Pics<'static>) {
        self.pics = Some(pics);
    }

    /// The picture store, if set (R414: the 3D compose's rows are drawn
    /// by the CPU renderer from the same store).
    #[must_use]
    pub fn pics(&self) -> Option<&'static rp_draw::pics::Pics<'static>> {
        self.pics
    }

    /// The window backdrop picture ([`Self::set_floor_picture`]): where
    /// it is (RGB565, the screen's layout) and its generation (another
    /// each time it is set, new pixels or not).
    #[must_use]
    pub fn floor_picture(&self) -> Option<(usize, u32)> {
        self.floor_pic.map(|at| (at, self.floor_gen))
    }

    /// The backdrop picture's copy lit by the glass streaks
    /// ([`Self::set_floor_frost`]), where Aero glass inside the window
    /// reads it now (the frost whole, as [`Self::frost_under`] asks):
    /// its place. For a renderer composing part of the window another way
    /// (the 3D core's moving list, R536) to put the same pixels under its
    /// glass.
    #[must_use]
    pub fn floor_lit(&self) -> Option<usize> {
        self.floor_pic
            .filter(|_| self.floor_frost && self.frost_rows == H)
            .map(|at| at + SCREEN_BYTES)
    }

    /// The wallpaper as the floor of a frame with none of its own (Settings'
    /// Wallpaper page, the picture itself behind its glass: run os-0012, 72
    /// of its frames drawn by the CPU, `Floor`): where the 2D paths read it
    /// (RGB565, the screen's layout) with a generation that changes with
    /// its pixels, and its frost, where Aero glass over it reads (once
    /// whole). `None` while the Today ring's page bands stand in for some
    /// of its rows ([`Self::wallpaper_src`]): those rows read elsewhere.
    #[must_use]
    pub fn wallpaper_floor(&self) -> Option<((usize, u32), Option<usize>)> {
        if self.bands.2.iter().any(Option::is_some) {
            return None;
        }
        // Its generation apart from the backdrop pictures' (another place,
        // so the two keys never meet).
        let lit = (self.frost_rows == H).then_some(self.l.frost);
        Some(((self.l.wallpaper, self.wall_gen), lit))
    }

    /// The register window and memory (the image's own use).
    pub fn parts(&mut self) -> (&mut Engine<R>, &mut M) {
        (&mut self.e, &mut self.mem)
    }

    /// Resets the engine and shows screen 0 as an opaque RGB565 graphics
    /// plane (format, size, stride and start). The video plane and cursor
    /// are the caller's (`Display::adopt` switches them off).
    pub fn show(&mut self, delay_us: fn(u32)) {
        self.delay_us = delay_us;
        self.e.reset(delay_us);
        self.front = 0;
        self.fresh = 2;
        self.pending = None;
        self.vsync_due = false;
        self.bg_hash = None;
        self.layer_held = [None; 2];
        self.store_dither();
        let regs = rp_drv_mbx_display::Plane {
            format: rp_drv_mbx_display::PixelFormat::Rgb565,
            width: W,
            height: H,
            offset: self.l.screens[0],
            stride: STRIDE16,
        }
        .registers();
        let gamma = self.e.regs.read32(rp_drv_mbx_display::reg::GSCTRL) & (1 << 26);
        for (off, v) in regs {
            let v = match off {
                rp_drv_mbx_display::reg::GSCTRL => v | gamma,
                rp_drv_mbx_display::reg::GSCADR => Self::solo(v),
                rp_drv_mbx_display::reg::GBBASE => rp_drv_mbx_display::layers::Layer::SOLO.bbase(v),
                _ => v,
            };
            self.e.regs.write32(off, v);
        }
        // A hidden video plane out of the solo plane's slot (GC2DC run 2).
        rp_drv_mbx_display::layers::park_hidden_video(&mut self.e.regs);
    }

    /// The dither pattern's rows into the 2700G's memory.
    fn store_dither(&mut self) {
        let mut buf = [0u32; CHUNK];
        for y in 0..4 {
            for x0 in (0..usize::from(W)).step_by(CHUNK) {
                for (i, p) in buf.iter_mut().enumerate() {
                    *p = dither_at(x0 + i, y);
                }
                self.mem.store(self.l.dither + y * STRIDE + 4 * x0, &buf);
            }
        }
        self.mem.sync();
    }

    /// The 2700G was another's (a game held it: Game Mode, os-build.md
    /// O4c-7): its 2D engine in any state and everything this renderer
    /// kept in the chip's memory gone, but for the screen shown (the
    /// caller's to put back, with the planes). The engine reset, the dither
    /// rows stored again, and every copy and key of what that memory held
    /// forgotten (the images, the glyph atlases, the row ring, the
    /// background, the area cache, the kept screen, the floor, the
    /// wallpaper's bands), so each is made again when a frame next needs
    /// it, and the next two frames drawn whole. The wallpaper is the
    /// caller's to store again ([`Self::wallpaper_row`], then
    /// [`Self::wallpaper_changed`]); the counters are kept.
    ///
    /// **Rule 0:** Direct3D 9's lost device and EGL's lost context make
    /// the program recreate every resource before it may draw again (an
    /// app's whole texture set re-read). Ours keeps the pixels' sources in
    /// RAM (the picture store, the fonts, the wallpaper's planes) and the
    /// renderer already uploads lazily, so forgetting the keys is the whole
    /// recovery: the next frame uploads only what it draws.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn memory_lost(&mut self) {
        self.e.reset(self.delay_us);
        self.store_dither();
        self.prev_n = 0;
        self.fresh = 2;
        self.row = 0;
        self.images = [None; IMAGES];
        self.atlases = [None; ATLASES];
        self.more = [Past::NONE; MORE];
        self.chunk_owner = [0; GCHUNKS];
        self.landed = None;
        self.drawn_n = 0;
        self.dropping = false;
        self.pending_dropped = false;
        self.pending = None;
        self.vsync_due = false;
        self.bg_hash = None;
        self.bg_n = 0;
        self.glass_seen = [0; SEEN_GLASS];
        self.glass_n = 0;
        self.row_keys = [None; ROWS];
        self.row_used = [0; ROWS];
        self.epoch = self.epoch.wrapping_add(1);
        self.wall_gen = self.wall_gen.wrapping_add(1);
        self.frost_rows = 0;
        self.wall_id = None;
        self.front_whole = false;
        self.pending_whole = false;
        self.pending_hidden = false;
        self.capture_damage = Rect::new(0, 0, 0, 0);
        self.layer_held = [None; 2];
        self.cached_n = 0;
        self.cache_top = 0;
        self.seen = [0; SEEN];
        self.seen_at = 0;
        self.bands = (0, 1, [None; BANDS]);
        self.wall_box = ([Rect::new(0, 0, 0, 0); WALL_BOXES], 0);
        self.floor = None;
        self.floor_pic = None;
        self.floor_frost = false;
        self.floor_is_pic = false;
        self.floor_gen = self.floor_gen.wrapping_add(1);
        self.floor_box = None;
        self.kept = None;
        self.keep_next = false;
        self.keep_landing = false;
        self.seed_next = false;
    }

    /// The screen shown (RGB565, [`SCREEN_BYTES`]) into `out`, a word at a
    /// time, if it has room: kept while the chip is lent (Game Mode), so
    /// the way back shows it at once. False, `out` untouched, if not.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn shown_words(&self, out: &mut [u32]) -> bool {
        let Some(out) = out.get_mut(..SCREEN_BYTES / 4) else {
            return false;
        };
        let at = self.l.screens[self.front];
        for (k, w) in out.iter_mut().enumerate() {
            *w = self.mem.load(at + 4 * k).unwrap_or(0);
        }
        true
    }

    /// `words` (from [`Self::shown_words`]) stored back as the screen shown.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn store_shown(&mut self, words: &[u32]) {
        let n = words.len().min(SCREEN_BYTES / 4);
        self.mem.store(self.l.screens[self.front], &words[..n]);
        self.mem.sync();
    }

    fn solo(scadr: u32) -> u32 {
        rp_drv_mbx_display::layers::Layer::SOLO.scadr(scadr)
    }

    /// Where [`Self::post_flip`] keeps its register list (8 bytes of the
    /// chip's memory, a multiple of 16); `None`: no flip is posted.
    pub fn post_flips(&mut self, at: Option<usize>) {
        self.unpost();
        self.flip_list = at;
    }

    /// The held frame's flip handed to the chip as a register list: it
    /// points the plane at the new picture itself at the next line 643, and
    /// the CPU neither waits for the blanking nor misses it (R610: run
    /// night-2700g-flip on the X51v, 960 of 960 whole, posted on any line;
    /// the old picture stays on screen until then, [`Self::flip_posted`]).
    /// `false`, nothing done: no list's place ([`Self::post_flips`]), no
    /// frame held, or an opening in depth, whose planes the CPU writes.
    pub fn post_flip(&mut self) -> bool {
        use rp_drv_mbx_display::reglist;
        let (Some(at), Some(k)) = (self.flip_list, self.landed) else {
            return false;
        };
        if self.depth_next || self.depth.is_some() {
            return false;
        }
        self.unpost();
        self.landed = None;
        let scadr = Self::solo((1 << 31) | (self.l.screens[k] / 16) as u32);
        self.mem
            .store(at, &[rp_drv_mbx_display::reg::GSCADR as u32, scadr]);
        self.mem.sync();
        reglist::post(&mut self.e.regs, at, 1);
        self.posted = Some(scadr);
        self.front = k;
        // (cleared after the post: an event between the two costs a
        // refresh's wait, never a picture drawn into while it shows)
        rp_drv_mbx_display::ack_events(&mut self.e.regs, rp_drv_mbx_display::event::VEVENT0);
        self.vsync_due = true;
        true
    }

    /// Whether a flip [`Self::post_flip`] posted has not landed yet: landed
    /// is the plane's register reading it back (as it does on the X51v,
    /// night-2700g-flip P4), so a display that ignores the list is seen to.
    pub fn flip_posted(&mut self) -> bool {
        let Some(want) = self.posted else {
            return false;
        };
        if rp_drv_mbx_display::reglist::pending(&mut self.e.regs)
            || self.e.regs.read32(rp_drv_mbx_display::reg::GSCADR) != want
        {
            return true;
        }
        self.posted = None;
        false
    }

    /// A posted flip the display never took (a stopped scan, the emulator):
    /// taken back and written by the CPU, and no flip is posted again.
    pub fn write_posted(&mut self) {
        self.post_flips(None);
        self.show_picture(self.front);
    }

    /// Takes back a flip still posted: it would land over what is written
    /// next.
    fn unpost(&mut self) {
        if self.posted.take().is_some() {
            rp_drv_mbx_display::reglist::cancel(&mut self.e.regs);
        }
    }

    /// From now on each frame's end also raises the 2700G's interrupt line
    /// (GPIO85, a falling or rising edge the caller's to claim), so the
    /// caller sleeps until the engine is done in place of looking for its
    /// fence (V17: run night-2700g-line on the X51v, 400 of 400 jobs, never
    /// before the fence, the CPU awake 4-8 us a job). The fence stays what
    /// says a frame is done ([`Renderer::poll`]): the line only wakes, and
    /// one that never comes must cost no more than the caller's own next
    /// look. Off by default.
    pub fn end_on_line(&mut self, on: bool) {
        if self.line_end && !on {
            let en = self.e.regs.read32(MBX + reg::ENABLE);
            self.e
                .regs
                .write32(MBX + reg::ENABLE, en & !(IRQ_MASTER | cmd::STATUS_JOB_END));
        }
        self.line_end = on;
    }

    /// Whether frames end on the interrupt line ([`Self::end_on_line`]).
    #[must_use]
    pub const fn ends_on_line(&self) -> bool {
        self.line_end
    }

    /// The end of a frame's commands: its fence (returned), and with
    /// [`Self::end_on_line`] the job-end mark behind it, whose bit is
    /// cleared first: left set, it would hide this frame's edge (L2). The
    /// enables are written only when something took them away (a reset, the
    /// 3D core's set-up), and only the MBX core's, so the display's events
    /// can't hold the line.
    fn seal(&mut self) -> u32 {
        let n = self.e.next_fence();
        // (sent for a frame being dropped too: its fence is what ends it)
        let fence = cmd::fence(self.l.fence, n);
        self.last.words += fence.len() as u32;
        if self.e.submit(&fence).is_err() && !self.dropping {
            self.drop_frame();
        }
        if self.line_end && !self.dropping {
            const WANT: u32 = IRQ_MASTER | cmd::STATUS_JOB_END;
            let en = self.e.regs.read32(MBX + reg::ENABLE);
            if en & WANT != WANT {
                self.e.regs.write32(MBX + reg::ENABLE, en | WANT);
                self.e.regs.write32(MINTENABLE, MINT_MBX);
            }
            self.e.regs.write32(MBX + reg::CLEAR, cmd::STATUS_JOB_END);
            // (the batch's end behind it: the emulator's fork, rp-v0.55.0,
            // doesn't know the mark and skips to the next one)
            self.submit(&[cmd::JOB_END, cmd::FLUSH]);
        }
        n
    }

    /// Points the plane at picture `k` on a line where that shows whole
    /// ([`rp_drv_mbx_display::flip_line`]; R113 on the X51v: a `GSCADR`
    /// write shows at once). The wait is at most a refresh (then late,
    /// counted, written anyway).
    fn present(&mut self, k: usize) {
        self.unpost();
        let deep = core::mem::take(&mut self.depth_next);
        if deep && self.depth_starts_now() {
            // (not placed ahead by the caller)
            let _ = self.wait_lines(|l| PLACE_FROM.contains(&l));
            self.depth_setup();
        }
        if !self.wait_lines(rp_drv_mbx_display::flip_start) {
            self.late_flips += 1;
        }
        let scadr = (1 << 31) | (self.l.screens[k] / 16) as u32;
        let scadr = if deep {
            self.depth_planes(scadr)
        } else {
            self.depth_off();
            Self::solo(scadr)
        };
        self.e.regs.write32(rp_drv_mbx_display::reg::GSCADR, scadr);
        self.front = k;
    }

    /// Waits for a scan line `ok` says yes to, a refresh at most: `false`
    /// if none came.
    fn wait_lines(&mut self, ok: impl Fn(u32) -> bool) -> bool {
        let t = (self.now)();
        let mut met = true;
        while !ok(rp_drv_mbx_display::scan_line(&mut self.e.regs)) {
            if self.us_since(t) > FLIP_WAIT_US {
                met = false;
                break;
            }
        }
        self.line_wait_worst = self.line_wait_worst.max(self.us_since(t));
        met
    }

    /// Whether an opening in depth's first flip still wants the video plane
    /// set up.
    const fn depth_starts_now(&self) -> bool {
        matches!(self.depth, Some(d) if !d.shown && !d.placed)
    }

    /// An opening in depth's first held frame: its video plane set up ahead
    /// of the flip, unseen, so the flip itself is any other's and may be a
    /// refresh late without the set-up done again. `false`: not on this line
    /// (its place is taken at line 643: set up before it, or on the next
    /// refresh's lines), ask again from line [`PLACE_FROM`]'s first.
    pub fn depth_place(&mut self) -> bool {
        if !self.depth_next || !self.depth_starts_now() {
            return true;
        }
        let line = |r: &mut Self| rp_drv_mbx_display::scan_line(&mut r.e.regs);
        if !PLACE_FROM.contains(&line(self)) {
            return false;
        }
        self.depth_setup();
        // Held up past line 643 part-way: maybe half of it taken.
        if !(*PLACE_FROM.start()..=*rp_drv_mbx_display::PLACE_LINES.end()).contains(&line(self)) {
            return false;
        }
        if let Some(d) = self.depth.as_mut() {
            d.placed = true;
        }
        true
    }

    /// An opening in depth about to begin: the leaving screen's picture set
    /// up on the video plane, unseen (its stream off, its slot not the
    /// graphics plane's), for [`Self::depth_planes`] to switch on.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn depth_setup(&mut self) {
        use rp_drv_mbx_display::layers::{Layer, VideoFormat, VideoPlane, reg as lreg};
        let plane = VideoPlane::new(VideoFormat::Rgb565, W, H, self.l.work + SCREEN_BYTES);
        let regs = &mut self.e.regs;
        let gamma = regs.read32(rp_drv_mbx_display::reg::GSCTRL) & 1 << 26 != 0;
        let v = regs.read32(lreg::VSCADR);
        regs.write32(lreg::VSCADR, v & !(1 << 31));
        let c = regs.read32(lreg::VOVRCLK);
        regs.write32(lreg::VOVRCLK, c | 1);
        regs.write32(lreg::BGCOLOR, 0);
        for (offset, value) in plane.registers(Layer::SOLO, gamma) {
            if offset != lreg::VSCADR {
                regs.write32(offset, value);
            }
        }
    }

    /// The planes for an opening in depth's frame, written with its flip
    /// (all of it on the flip lines: the graphics plane's new picture, its
    /// place over the video plane and both alphas show from the same
    /// refresh): the leaving screen's picture on the video plane in the
    /// bottom slot, its alpha its brightness over the black background
    /// colour; the graphics plane in the middle slot, its alpha the
    /// arriving screen's opacity (P9c's arrangement, proven on the X51v
    /// 2026-10-24 with the graphics plane at alpha 0: `docs/hw/2700g.md`).
    /// Returns the graphics plane's `GSCADR` for `scadr`.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn depth_planes(&mut self, scadr: u32) -> u32 {
        use rp_drv_mbx_display::layers::{Blend, Layer, Slot, reg as lreg};
        let Some(d) = self.depth else {
            return Self::solo(scadr);
        };
        let q = d.at(self.us_since(d.since));
        let over = Layer {
            slot: Slot::Middle,
            blend: Blend::Global(rp_draw::depth::alpha(q)),
        };
        if !d.shown {
            let under = Layer {
                slot: Slot::Bottom,
                blend: Blend::Global(rp_draw::depth::dim(q)),
            };
            let from = (self.l.work + SCREEN_BYTES) / 16;
            let regs = &mut self.e.regs;
            let g = regs.read32(rp_drv_mbx_display::reg::GBBASE);
            regs.write32(rp_drv_mbx_display::reg::GBBASE, over.bbase(g));
            regs.write32(lreg::VSCADR, under.scadr(1 << 31 | from as u32));
            // The motion's clock starts as it first shows.
            self.depth = Some(Depth {
                shown: true,
                since: (self.now)(),
                ..d
            });
        }
        self.depth_alphas(q);
        over.scadr(scadr)
    }

    /// Both planes' alphas for `q` of the way (register writes only; the
    /// caller is on the flip lines).
    fn depth_alphas(&mut self, q: u8) {
        use rp_drv_mbx_display::layers::reg as lreg;
        let regs = &mut self.e.regs;
        let g = regs.read32(rp_drv_mbx_display::reg::GBBASE);
        regs.write32(
            rp_drv_mbx_display::reg::GBBASE,
            (g & 0x00FF_FFFF) | u32::from(rp_draw::depth::alpha(q)) << 24,
        );
        let v = regs.read32(lreg::VBBASE);
        regs.write32(
            lreg::VBBASE,
            (v & 0x00FF_FFFF) | u32::from(rp_draw::depth::dim(q)) << 24,
        );
    }

    /// The opening in depth's alphas for this refresh, between its frames
    /// (the fade and the dimming run at every refresh; the sizes change
    /// with its frames). The caller is on the flip lines. `false`: no opening
    /// is on the planes.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn depth_tick(&mut self) -> bool {
        match self.depth {
            Some(d) if d.shown => {
                self.depth_alphas(d.at(self.us_since(d.since)));
                // (one a refresh: the loop may wake twice in a blanking)
                let now = (self.now)();
                if now.wrapping_sub(self.depth_tick_at) > self.ticks_per_ms * 8 {
                    self.depth_tick_at = now;
                    self.depth_ticks = self.depth_ticks.wrapping_add(1);
                }
                true
            }
            _ => false,
        }
    }

    /// The screen's changes since `seen` was last brought up to date: one
    /// for the frame, and each refresh an opening in depth stepped its
    /// fade between (R877).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn depth_steps(&self, seen: &mut u32) -> u32 {
        self.depth_ticks
            .wrapping_sub(core::mem::replace(seen, self.depth_ticks))
            + 1
    }

    /// Whether an opening in depth is on the planes.
    #[must_use]
    pub const fn depth_shown(&self) -> bool {
        matches!(self.depth, Some(d) if d.shown)
    }

    /// Whether an opening in depth holds the planes or has a frame queued
    /// (its frames and its landing are flipped, never copied into the
    /// screen shown: the planes change with the flip).
    #[must_use]
    pub const fn depth_busy(&self) -> bool {
        self.depth.is_some()
    }

    /// Whether drawing `frame` ends an opening in depth on the planes
    /// ([`Self::depth_end`]): any but its own frames (the same way: one
    /// turned round starts again) and its landing.
    #[must_use]
    pub fn ends_depth(&self, frame: &Frame) -> bool {
        let Some(d) = self.depth.filter(|d| d.shown) else {
            return false;
        };
        !frame.cmds().any(|c| match *c {
            Cmd::Layers { op } => match op {
                LayerOp::Show { .. } | LayerOp::Land => true,
                LayerOp::Depth { back, .. } => back == d.back,
                LayerOp::Capture { .. } => false,
            },
            _ => false,
        })
    }

    /// Ends an opening in depth now (something else needs the video
    /// plane): the planes put back on the flip lines; the screen is then the
    /// near layer as last drawn until the caller's frame, drawn whole. A
    /// caller already on those lines doesn't wait.
    pub fn depth_end(&mut self) {
        if self.depth.is_some() {
            if self.depth_shown() {
                let _ = self.wait_lines(rp_drv_mbx_display::flip_start);
            }
            self.depth_off();
            self.depth_next = false;
        }
    }

    /// Whether the video plane is free for an opening in depth (the page
    /// layer and the look's fade hold it otherwise): without it a
    /// `LayerOp::Depth` frame lands at once.
    pub fn allow_depth(&mut self, on: bool) {
        self.depth_ok = on;
    }

    /// The planes back to the graphics plane alone (opaque, bottom slot;
    /// the video plane off and parked), if an opening in depth had them.
    /// The caller is on the flip lines, or about to draw the screen whole.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn depth_off(&mut self) {
        if self.depth.take().is_some_and(|d| d.shown || d.placed) {
            let regs = &mut self.e.regs;
            let g = regs.read32(rp_drv_mbx_display::reg::GBBASE);
            regs.write32(
                rp_drv_mbx_display::reg::GBBASE,
                rp_drv_mbx_display::layers::Layer::SOLO.bbase(g),
            );
            let s = regs.read32(rp_drv_mbx_display::reg::GSCADR);
            regs.write32(rp_drv_mbx_display::reg::GSCADR, Self::solo(s));
            rp_drv_mbx_display::video_hide(regs);
        }
    }

    fn submit(&mut self, w: &[u32]) {
        if self.dropping {
            return; // the frame is lost already: no more 100 ms waits
        }
        self.last.words += w.len() as u32;
        if self.e.submit(w).is_err() {
            self.drop_frame();
        }
    }

    /// The FIFO stayed full: the frame being queued lost a command. Nothing
    /// more of it is queued, and it won't be shown (`draw` then forgets
    /// what it may have left half-made).
    fn drop_frame(&mut self) {
        self.dropping = true;
        self.fifo_full += 1;
        self.last.fifo_full += 1;
    }

    /// Engine coordinates of `r` (end exclusive).
    fn coords(r: Rect) -> (u16, u16, u16, u16) {
        (r.x, r.y, r.right(), r.bottom())
    }

    /// Microseconds since tick `t0`.
    fn us_since(&self, t0: u32) -> u32 {
        let t = u64::from((self.now)().wrapping_sub(t0));
        (t * 1000 / u64::from(self.ticks_per_ms.max(1))) as u32
    }

    /// Copies the wallpaper (RGB565) under `r` into the 32 bpp picture
    /// `dst` (the engine widens it).
    fn wallpaper(&mut self, dst: usize, r: Rect) {
        self.under(dst, r, false);
    }

    /// The floor inside an app's window, and around it the wallpaper, or
    /// (`frost`) the frost: [`Self::wallpaper`] and [`Self::frost_under`]
    /// in one (the two copies cost rp-today its size budget, 2026-12-05).
    fn under(&mut self, dst: usize, r: Rect, frost: bool) {
        if let Some((fr, a, b)) = self.floor {
            let inside = r.intersect(&fr);
            if !inside.is_empty() {
                // The window's row inside it, the wallpaper around it
                // (above, below, left, right: disjoint).
                match self.floor_pic.filter(|_| self.floor_is_pic) {
                    // The backdrop picture: a copy, as the wallpaper's
                    // (under Aero glass its lit copy, as the frost).
                    Some(at) => {
                        let at = if frost && self.floor_frost {
                            at + SCREEN_BYTES
                        } else {
                            at
                        };
                        self.copy_as(wide(dst), narrow(at), inside);
                    }
                    None => {
                        let key = RowKey {
                            a,
                            b,
                            first: u32::from(inside.x - fr.x),
                            span: u32::from(fr.w),
                            w: inside.w,
                        };
                        self.row(dst, inside, key, false);
                    }
                }
                let (top, bottom) = (inside.y, inside.y + inside.h);
                for part in [
                    Rect::new(r.x, r.y, r.w, top - r.y),
                    Rect::new(r.x, bottom, r.w, r.y + r.h - bottom),
                    Rect::new(r.x, top, inside.x - r.x, inside.h),
                    Rect::new(
                        inside.x + inside.w,
                        top,
                        r.x + r.w - (inside.x + inside.w),
                        inside.h,
                    ),
                ] {
                    if !part.is_empty() {
                        self.around(dst, part, frost);
                    }
                }
                return;
            }
        }
        self.around(dst, r, frost);
    }

    /// The wallpaper, or (`frost`) the frost, copied into `r` of `dst`.
    #[inline(never)]
    fn around(&mut self, dst: usize, r: Rect, frost: bool) {
        if frost {
            let f = self.l.frost;
            self.copy_as(wide(dst), narrow(f), r);
        } else {
            self.wallpaper_only(dst, r);
        }
    }

    /// The wallpaper (its bands) copied into `r` of `dst`.
    fn wallpaper_only(&mut self, dst: usize, r: Rect) {
        let end = r.y + r.h;
        let mut y = r.y;
        while y < end {
            // The longest run of rows read from one place (bands from the
            // wallpaper itself merge with it: one copy, as before bands).
            let (src, mut next) = self.wallpaper_src(y);
            while next < end {
                let (s2, n2) = self.wallpaper_src(next);
                if s2 != src {
                    break;
                }
                next = n2;
            }
            let next = next.min(end);
            self.copy_as(wide(dst), narrow(src), Rect::new(r.x, y, r.w, next - y));
            y = next;
        }
    }

    /// Where wallpaper row `y` is read from (laid out as the screen), and
    /// the first row after `y` that may be read from elsewhere.
    fn wallpaper_src(&self, y: u16) -> (usize, u16) {
        let (top, h, bands) = self.bands;
        let last = top.saturating_add(h.saturating_mul(BANDS as u16));
        match y.checked_sub(top) {
            _ if bands.iter().all(Option::is_none) => (self.l.wallpaper, H),
            None => (self.l.wallpaper, top),
            Some(_) if y >= last => (self.l.wallpaper, H),
            Some(d) => {
                let k = usize::from(d / h);
                (
                    bands[k].unwrap_or(self.l.wallpaper),
                    top + (k as u16 + 1) * h,
                )
            }
        }
    }

    /// Copies `r` of the 32 bpp picture at `src` into the one at `dst`.
    fn copy(&mut self, dst: usize, src: usize, r: Rect) {
        self.copy_as(wide(dst), wide(src), r);
    }

    /// Copies `r` from one surface to another, both laid out as the screen
    /// (the engine converts between their formats).
    fn copy_as(&mut self, dst: (Format, usize, i32), src: (Format, usize, i32), r: Rect) {
        self.last.px_copy += u32::from(r.w) * u32::from(r.h);
        self.last.blits += 1;
        if let Some((w, n)) = cmd::blit(dst, src, (r.x, r.y), Self::coords(r), ROP_SRCCOPY, 0, 0) {
            self.submit(&w[..n]);
        } else {
            self.refused += 1;
        }
    }

    /// Converts `r` of the work picture into screen `dst` (each channel
    /// truncated to 5, 6, 5 bits: `rp-mbx-blend` B7a).
    fn convert(&mut self, dst: usize, r: Rect) {
        self.last.px_convert += u32::from(r.w) * u32::from(r.h);
        self.last.blits += 1;
        let work = self.l.work;
        if let Some((w, n)) = cmd::blit(
            narrow(dst),
            wide(work),
            (r.x, r.y),
            Self::coords(r),
            ROP_SRCCOPY,
            0,
            0,
        ) {
            self.submit(&w[..n]);
        } else {
            self.refused += 1;
        }
    }

    /// `r` set to the opaque colour `c`.
    fn fill(&mut self, dst: usize, r: Rect, c: Argb) {
        self.last.px_copy += u32::from(r.w) * u32::from(r.h);
        self.last.blits += 1;
        if let Some(w) = cmd::fill(Format::BPP32, dst, STRIDE, Self::coords(r), c | 0xFF00_0000) {
            self.submit(&w);
        } else {
            self.refused += 1;
        }
    }

    /// Where the ring holds the row `key`, writing it if it isn't there:
    /// a row already written (this frame or an earlier one: the ring is
    /// kept) is reused. A slot is overwritten only once the engine can no
    /// longer read it (stamped before the last frame start or full wait),
    /// else everything queued finishes first.
    fn row_at(&mut self, key: RowKey) -> usize {
        // A row of one colour serves every width up to its own: found
        // by its colour and a width at least the one asked (keyed by its
        // exact width, each panel width of each glass colour was a row of
        // its own: an app's screen wrote 336 rows a frame, run
        // today-0146). Written at the width asked, not the ring's whole
        // 640: written whole it was fewer rows and more CPU (179 rows,
        // 40 ms a frame against 33: run today-0147).
        let one = key.a == key.b;
        let key = if one {
            RowKey {
                first: 0,
                span: 1,
                ..key
            }
        } else {
            key
        };
        let found = self.row_keys.iter().position(|r| {
            r.is_some_and(|r| {
                if one {
                    r.a == key.a && r.b == key.b && r.span == 1 && r.w >= key.w
                } else {
                    r == key
                }
            })
        });
        if let Some(k) = found {
            self.row_used[k] = self.epoch;
            self.last.rows_reused += 1;
            return self.l.rows + k * ROW_BYTES;
        }
        let k = self.row % ROWS;
        self.row = (k + 1) % ROWS;
        if self.row_used[k] == self.epoch {
            self.wait();
        }
        self.row_used[k] = self.epoch;
        self.row_keys[k] = Some(key);
        self.last.rows_written += 1;
        let at = self.l.rows + k * ROW_BYTES;
        let w = usize::from(key.w).min(ROW_BYTES / 4);
        // One colour: no arithmetic. A gradient: stepped, no division a
        // column (R209: a row took 140 us, a dark glass screen 120 of
        // them a frame).
        let mut buf = [key.a; CHUNK];
        let mut g = rp_gfx::render::Gradient::new(key.a, key.b, key.first, key.span);
        for k0 in (0..w).step_by(CHUNK) {
            let n = CHUNK.min(w - k0);
            if key.a != key.b {
                g.fill(&mut buf[..n]);
            }
            self.mem.store(at + 4 * k0, &buf[..n]);
        }
        self.mem.sync();
        at
    }

    /// One row of colours (`key`, `r.w` wide) drawn down `r` (blended if
    /// `blend`).
    fn row(&mut self, dst: usize, r: Rect, key: RowKey, blend: bool) {
        let at = self.row_at(key);
        let a = u32::from(r.w) * u32::from(r.h);
        if blend {
            self.last.px_blend += a;
        } else {
            self.last.px_copy += a;
        }
        self.last.blits += 1;
        if let Some((w, n)) = cmd::blit(
            (Format::BPP32, dst, STRIDE as i32),
            (Format::BPP32, at, 0),
            (0, 0),
            Self::coords(r),
            ROP_SRCCOPY,
            if blend { OP_BLEND } else { 0 },
            0,
        ) {
            self.submit(&w[..n]);
        } else {
            self.refused += 1;
        }
    }

    /// `c` over `r` (nothing if clear, a fill if opaque).
    fn over(&mut self, dst: usize, r: Rect, c: Argb) {
        match c >> 24 {
            _ if r.is_empty() => {}
            0 => {}
            255 => self.fill(dst, r, c),
            _ => self.row(
                dst,
                r,
                RowKey {
                    a: c,
                    b: c,
                    first: 0,
                    span: 1,
                    w: r.w,
                },
                true,
            ),
        }
    }

    /// Blends the `to` part of a source at `src` (`stride` bytes a line)
    /// starting at its pixel `(sx, sy)` onto picture `dst`.
    fn blend_from(
        &mut self,
        dst: usize,
        to: Rect,
        (src, stride): (usize, usize),
        sx: u16,
        sy: u16,
    ) {
        self.last.px_blend += u32::from(to.w) * u32::from(to.h);
        self.last.blits += 1;
        if let Some((w, n)) = cmd::blit(
            (Format::BPP32, dst, STRIDE as i32),
            (Format::BPP32, src, stride as i32),
            (sx, sy),
            Self::coords(to),
            ROP_SRCCOPY,
            OP_BLEND,
            0,
        ) {
            self.submit(&w[..n]);
        } else {
            self.refused += 1;
        }
    }

    /// Adds the dither pattern to `r` of picture `dst`: one blit per line
    /// phase (`y % 4`), every fourth line (destination stride × 4), the
    /// phase's pattern row read with stride 0; blend word 0 adds
    /// (saturating). The blend word goes back to "over" after.
    fn dither_rect(&mut self, dst: usize, r: Rect) {
        self.submit(&cmd::blend(0));
        for k in 0..4u16 {
            let first = r.y + (k + 4 - r.y % 4) % 4;
            if first >= r.bottom() {
                continue;
            }
            let lines = (r.bottom() - first).div_ceil(4);
            self.last.px_dither += u32::from(r.w) * u32::from(lines);
            self.last.blits += 1;
            if let Some((w, n)) = cmd::blit(
                (
                    Format::BPP32,
                    dst + usize::from(first) * STRIDE,
                    (4 * STRIDE) as i32,
                ),
                (
                    Format::BPP32,
                    self.l.dither + usize::from(first % 4) * STRIDE,
                    0,
                ),
                (r.x, 0),
                (r.x, 0, r.right(), lines),
                ROP_SRCCOPY,
                OP_BLEND,
                0,
            ) {
                self.submit(&w[..n]);
            } else {
                self.refused += 1;
            }
        }
        self.submit(&cmd::blend(BLEND_DELL_TEXT));
    }

    /// A list's edge faded into the page ([`Cmd::Fade`]) in `t`: the page
    /// there copied aside and darkened to its share of each row, what is
    /// drawn darkened to the rest, the two added. Four blits with one small
    /// ramp picture and no pixel of the CPU's (it would read the page back
    /// from the 2700G's memory, 4 ms an edge).
    // Four blits built once an edge, no pixel loop once the ramps stand:
    // built small (unrolled, it cost rp-scene 896 bytes).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn fade(&mut self, dst: usize, (r, dim, up): (Rect, Argb, bool), t: Rect) {
        if t.is_empty() || r.h > rp_draw::FADE_H {
            return;
        }
        // Black, its alpha `fade_alpha` of the row: downward, then upward
        // (which is also what is left of the other: the two add to 255),
        // then the page aside. Keys ending in 3: no picture's.
        const KEYS: [usize; 3] = [3, 7, 11];
        let rows = usize::from(rp_draw::FADE_H);
        let bytes = rows * STRIDE;
        let mut at = [0; 3];
        // Room made for one can empty a cache this frame's own pictures fill
        // and lie over another just asked for: then all three again, which
        // the emptied cache has room for.
        let mut held = false;
        for _ in 0..2 {
            for (way, (a, key)) in at.iter_mut().zip(KEYS).enumerate() {
                if let Some(kept) = self.cached(key) {
                    *a = kept;
                    continue;
                }
                let Some(new) = self.reserve(key, bytes) else {
                    return;
                };
                *a = new;
                for k in 0..if way < 2 { rows } else { 0 } {
                    let row = if way == 0 { k } else { rows - 1 - k };
                    let line = [rp_draw::fade_alpha(row as u16) << 24; 48];
                    for x in (0..STRIDE).step_by(4 * line.len()) {
                        self.mem.store(new + k * STRIDE + x, &line);
                    }
                }
                self.mem.sync();
            }
            held = KEYS.iter().zip(at).all(|(&k, a)| self.cached(k) == Some(a));
            if held {
                break;
            }
        }
        if !held {
            return;
        }
        let [down, back, aside] = at;
        let ramp = [down, back];
        // (the page copied aside where a whole screen's row `r.y` would be)
        let page = aside.wrapping_sub(usize::from(r.y) * STRIDE);
        self.under(page, t, false);
        self.over(page, t, dim);
        // The rows of the ramp: from its clear end, at the inner edge.
        let first = if up { rp_draw::FADE_H - r.h } else { 0 };
        let sy = first + (t.y - r.y);
        let (drawn, kept) = if up { (1, 0) } else { (0, 1) };
        self.blend_from(page, t, (ramp[kept], STRIDE), t.x, sy);
        self.blend_from(dst, t, (ramp[drawn], STRIDE), t.x, sy);
        self.submit(&cmd::blend(0));
        self.blend_from(dst, t, (aside, STRIDE), t.x, t.y - r.y);
        self.submit(&cmd::blend(BLEND_DELL_TEXT));
    }

    /// Waits for everything queued (to reuse rows or cache space).
    fn wait(&mut self) -> bool {
        if self.dropping {
            return true; // nothing more of this frame is queued
        }
        self.last.waits += 1;
        let mem = &self.mem;
        let ok = self.e.finish_with(200_000, |at| mem.load(at)).is_ok();
        if !ok {
            self.stalls += 1;
            self.fresh = 2;
        }
        // Everything queued so far is read: every row is free again.
        self.epoch = self.epoch.wrapping_add(1);
        ok
    }

    /// Where `img` is uploaded (uploading it now if it isn't).
    fn image(&mut self, img: &'static rp_draw::Image) -> Option<usize> {
        let key = img.px.as_ptr() as usize;
        if let Some(at) = self.cached(key) {
            return Some(at);
        }
        let n = usize::from(img.w) * usize::from(img.h);
        self.upload(key, img.px.get(..n)?)
    }

    /// A panel's corner `img` at (`x`, `y`) in the user's glass setting
    /// (`art.xf`, R560): as made, or its pixels transformed once and kept
    /// by the art's place and the corner's number (each setting has its
    /// own art, so its corners are never another setting's). Keys ending
    /// in 2: a static picture's are 4-aligned, the store's end in 1.
    fn corner(
        &mut self,
        art: &'static rp_draw::PanelArt,
        x: u16,
        y: u16,
        img: &'static rp_draw::Image,
        clip: Rect,
        dst: usize,
    ) {
        let dial = self.dial_seen;
        if art.xf.is_none() && dial.map().is_none() {
            self.command_image(x, y, img, clip, dst);
            return;
        }
        let Some((to, sx, sy)) =
            place(img.w, img.h, i32::from(x.cast_signed()), i32::from(y), clip)
        else {
            return;
        };
        let i = art
            .corners
            .iter()
            .position(|c| core::ptr::eq(*c, img))
            .unwrap_or(0);
        let key = (core::ptr::from_ref(art) as usize + 4 * i) | 2;
        let at = match self.cached(key) {
            Some(at) => Some(at),
            None => {
                let n = usize::from(img.w) * usize::from(img.h);
                let mut px = [0; 256];
                let Some(src) = img.px.get(..n).filter(|_| n <= px.len()) else {
                    return;
                };
                for (d, &c) in px.iter_mut().zip(src) {
                    *d = rp_draw::dialed(art.xf.apply(c), dial.map());
                }
                self.upload(key, &px[..n])
            }
        };
        if let Some(at) = at {
            self.blend_from(dst, to, (at, usize::from(img.w) * 4), sx, sy);
        }
    }

    /// A static picture drawn ([`Cmd::Image`]).
    fn command_image(
        &mut self,
        x: u16,
        y: u16,
        img: &'static rp_draw::Image,
        clip: Rect,
        dst: usize,
    ) {
        let Some((to, sx, sy)) =
            place(img.w, img.h, i32::from(x.cast_signed()), i32::from(y), clip)
        else {
            return;
        };
        if let Some(at) = self.image(img) {
            self.blend_from(dst, to, (at, usize::from(img.w) * 4), sx, sy);
        }
    }

    /// Where the store's `pic` is uploaded (uploading it now if it isn't):
    /// kept by its handle's key (slot and era, ADR-0030 G3), so a slot
    /// reused for another picture is uploaded again, never shown stale.
    /// Odd keys: a static picture's key is its 4-aligned address.
    fn pic(&mut self, pic: rp_draw::pics::Pic) -> Result<usize, rp_draw::pics::Miss> {
        use rp_draw::pics::Miss;
        let key = (pic.key() as usize) << 2 | 1;
        if let Some(at) = self.cached(key) {
            return Ok(at);
        }
        let pics = self.pics.ok_or(Miss::NoStore)?;
        // R899: renewed from the version in the cache, only its changed
        // rows copied in (Notes' ink: a stroke's rows, not 79 KB a move)
        if let Some(at) = self.rows_in(pics, pic, key) {
            return Ok(at);
        }
        match pics.read(pic, |px| self.upload(key, px)) {
            Some(Some(at)) => Ok(at),
            Some(None) => Err(Miss::TooBig),
            None => match pics.why_not(pic) {
                // R906: renewed since the frame named it (Notes' ink): its
                // newest version, not nothing
                Miss::Stale if let Some(n) = pics.newest(pic) => self.pic(n),
                why => Err(why),
            },
        }
    }

    /// R899: `pic` made from its slot's earlier version in the cache by
    /// copying the rows changed since ([`rp_draw::pics::Pics::delta`]):
    /// its place, the cache's entry now under `key`; `None`: upload it
    /// whole. An entry this frame already draws is left as it is.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn rows_in(
        &mut self,
        pics: &rp_draw::pics::Pics<'_>,
        pic: rp_draw::pics::Pic,
        key: usize,
    ) -> Option<usize> {
        let (b, y0, y1) = pics.delta(pic)?;
        let old = ((pic.key() & !0xFFFF) | u32::from(b)) as usize;
        let old = old << 2 | 1;
        let now = self.frame_no;
        let e = self
            .images
            .iter()
            .position(|e| e.is_some_and(|e| e.0 == old && e.3 != now))?;
        let (_, off, bytes, _) = self.images[e]?;
        let w = usize::from(pic.w);
        if bytes < w * usize::from(pic.h) * 4 {
            return None;
        }
        let at = self.l.images.0 + off;
        // the engine may still be drawing from it
        self.wait();
        if y0 <= y1 {
            let (y0, y1) = (usize::from(y0), usize::from(y1).min(usize::from(pic.h) - 1));
            pics.read(pic, |px| {
                if let Some(rows) = px.get(y0 * w..(y1 + 1) * w) {
                    self.mem.store(at + y0 * w * 4, rows);
                    self.mem.sync();
                }
            })?;
            self.last.image_bytes += ((y1 + 1 - y0) * w * 4) as u32;
        } else {
            pics.read(pic, |_| ())?;
        }
        self.images[e] = Some((key, off, bytes, now));
        self.last.rows_in += 1;
        Some(at)
    }

    /// An uploaded picture's place, by key (marked drawn this frame).
    fn cached(&mut self, key: usize) -> Option<usize> {
        let now = self.frame_no;
        let e = self.images.iter_mut().flatten().find(|e| e.0 == key)?;
        e.3 = now;
        Some(self.l.images.0 + e.1)
    }

    /// The lowest free run of `bytes` in the image cache, with a free slot.
    fn image_gap(&self, bytes: usize) -> Option<usize> {
        self.images.iter().position(Option::is_none)?;
        let mut at = 0;
        loop {
            // The first picture at or past `at` that overlaps [at, at + bytes).
            let hit = self
                .images
                .iter()
                .flatten()
                .filter(|e| e.1 < at + bytes && e.1 + e.2 > at)
                .map(|e| e.1 + e.2)
                .max();
            match hit {
                None if at + bytes <= self.l.images.1 => return Some(at),
                None => return None,
                Some(end) => at = end,
            }
        }
    }

    /// Puts `px` in the image cache under `key`. With no room, the picture
    /// drawn longest ago that this frame doesn't draw goes, one at a time
    /// (the ruling of 2026-11-10; the cache used to empty whole, so Today's
    /// 315 KB never stayed); if this frame's own pictures fill it, the
    /// engine is let finish and the cache starts again.
    fn upload(&mut self, key: usize, px: &[Argb]) -> Option<usize> {
        let at = self.reserve(key, px.len() * 4)?;
        self.mem.store(at, px);
        self.mem.sync();
        Some(at)
    }

    /// The room of the store's pictures given back since: their handles
    /// name nothing any more, so no frame can draw them.
    ///
    /// Iterate, don't imitate (rule 0): least recently drawn goes first is
    /// the textbook's, and so was ours. It can't tell Music's two turning
    /// sleeves of the last frame, dead, from the seven standing ones, all
    /// drawn in that same frame: the holes it made fitted neither of the
    /// next two, so the whole cache was emptied and all nine sent again,
    /// frame after frame (the X51v's today-0275: 9 pictures a frame where 2
    /// were new). The store knows which are dead, so they go first.
    fn drop_freed(&mut self) {
        let Some(pics) = self.pics else { return };
        for slot in &mut self.images {
            if let Some((key, ..)) = *slot
                && key & 3 == 1
            {
                let pic = rp_draw::pics::Pic::of_key((key >> 2) as u32, 0, 0);
                // (one renewed is still the base its next version's changed
                // rows are copied over, `rows_in`)
                if !pics.is_live(pic) && pics.newest(pic).is_none() {
                    *slot = None;
                }
            }
        }
    }

    /// Room for a picture of `bytes` in the image cache, kept under `key`.
    fn reserve(&mut self, key: usize, bytes: usize) -> Option<usize> {
        let bytes = bytes.next_multiple_of(16);
        if bytes > self.l.images.1 {
            return None;
        }
        let now = self.frame_no;
        self.drop_freed();
        let off = loop {
            if let Some(off) = self.image_gap(bytes) {
                break off;
            }
            let oldest = self
                .images
                .iter()
                .enumerate()
                .filter_map(|(k, e)| e.filter(|e| e.3 != now).map(|e| (e.3, k)))
                .min();
            if let Some((_, k)) = oldest {
                self.images[k] = None;
                self.last.images_evicted += 1;
            } else {
                self.wait();
                self.images = [None; IMAGES];
            }
        };
        let at = self.l.images.0 + off;
        self.last.images += 1;
        self.last.image_bytes += bytes as u32;
        let slot = self.images.iter().position(Option::is_none)?;
        self.images[slot] = Some((key, off, bytes, now));
        Some(at)
    }

    /// The atlas for (`font`, `color`): its slot, made (empty) if needed.
    ///
    /// A pair's glyphs are uploaded as they are first drawn
    /// ([`Self::glyph_at`]). With every slot taken, the pair drawn with
    /// longest ago (never one this frame draws with) gives its slot and its
    /// chunks up; a look switch's new colours push out the old look's pairs
    /// only, never the ones both looks draw with (R172).
    ///
    /// With `glow`, the pair holds the glyphs' glow masks
    /// ([`rp_draw::Glyph::glow_row`]): keyed apart by the key's low bit
    /// (a glyph table is never at an odd address).
    fn atlas(&mut self, font: &'static rp_draw::Font, color: Argb, glow: bool) -> Option<usize> {
        let key = font.glyphs.as_ptr() as usize | usize::from(glow);
        let color = kept_color(glow, color);
        let now = self.frame_no;
        if let Some(k) = self
            .atlases
            .iter()
            .position(|a| a.is_some_and(|a| a.font == key && a.color == color))
        {
            if let Some(a) = self.atlases[k].as_mut() {
                a.used = now;
            }
            return Some(k);
        }
        if font.glyphs.len() > GLYPHS {
            return None;
        }
        let slot = match self.atlases.iter().position(Option::is_none) {
            Some(k) => k,
            None => {
                let k = self.oldest_atlas(None)?;
                self.drop_atlas(k);
                k
            }
        };
        self.last.atlases += 1;
        self.atlases[slot] = Some(Atlas::new(key, color, now));
        Some(slot)
    }

    /// Slot `k`'s pair dropped, its chunks freed.
    fn drop_atlas(&mut self, k: usize) {
        if self.atlases[k].take().is_some() {
            self.last.atlases_evicted += 1;
        }
        for o in &mut self.chunk_owner {
            if usize::from(*o) == k + 1 {
                *o = 0;
            }
        }
        for m in &mut self.more {
            if usize::from(m.slot) == k + 1 {
                *m = Past::NONE;
            }
        }
    }

    /// Room made for a glyph of slot `slot`: the pair drawn with longest
    /// ago dropped, or, with this frame's own filling the memory, the
    /// engine let finish and every pair's glyphs dropped.
    fn glyph_room(&mut self, slot: usize) {
        if let Some(o) = self.oldest_atlas(Some(slot)) {
            self.drop_atlas(o);
            return;
        }
        self.wait();
        for o in 0..ATLASES {
            if o != slot && self.atlases[o].is_some() {
                self.drop_atlas(o);
            }
        }
        if let Some(b) = self.atlases[slot] {
            self.drop_atlas(slot);
            self.last.atlases_evicted -= 1;
            self.atlases[slot] = Some(Atlas::new(b.font, b.color, b.used));
        }
    }

    /// Where the letter with `key` is, uploaded for slot `slot`; `None`
    /// when it isn't yet.
    fn uploaded(&self, slot: usize, key: u16) -> Option<usize> {
        let at = match key.checked_sub(rp_draw::letters::MORE) {
            None => self.atlases[slot]?.at[usize::from(key)],
            Some(i) => {
                let is = |m: &&Past| usize::from(m.slot) == slot + 1 && u16::from(m.idx) == i;
                self.more.iter().find(is)?.at
            }
        };
        (at != 0).then(|| self.l.glyphs.0 + (usize::from(at) - 1) * 16)
    }

    /// The slot of the pair drawn with longest ago that this frame doesn't
    /// draw with (the engine is done with the frames before: `draw` waits
    /// for them), never `keep`. Built for size (ADR-0005 rule 8): it runs
    /// only when an atlas pair must be taken back.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn oldest_atlas(&self, keep: Option<usize>) -> Option<usize> {
        let now = self.frame_no;
        self.atlases
            .iter()
            .enumerate()
            .filter(|&(k, _)| Some(k) != keep)
            .filter_map(|(k, a)| a.filter(|a| a.used != now).map(|a| (a.used, k)))
            .min()
            .map(|(_, k)| k)
    }

    /// `g`, the letter with `key` in its font, in slot `slot`'s colour: its address in 2700G
    /// memory, uploaded first if this pair hasn't drawn it before. A small
    /// glyph goes into the pair's open chunk if it fits, else into a free
    /// chunk that becomes the open one; a big one into a run of free
    /// chunks. With none free, the pairs drawn with longest ago give theirs
    /// up one at a time; if this frame's own glyphs fill the memory, the
    /// engine is let finish and every other pair is dropped.
    fn glyph_at(&mut self, slot: usize, g: &rp_draw::Letter, key: u16) -> Option<usize> {
        if let Some(at) = self.uploaded(slot, key) {
            return Some(at);
        }
        let past = key.checked_sub(rp_draw::letters::MORE);
        // (again until one is free: the oldest pair may hold none of them)
        while past.is_some() && self.more.iter().all(|m| m.slot != 0) {
            self.glyph_room(slot);
        }
        let a = self.atlases[slot]?;
        let glow = a.font & 1 == 1;
        let pad = if glow {
            2 * usize::from(rp_draw::GLOW_PAD)
        } else {
            0
        };
        let (w, h) = (usize::from(g.w) + pad, usize::from(g.h) + pad);
        if w == pad || h == pad || w > 256 || !g.whole() {
            return None;
        }
        // a glow mask as 4 bpp coverage, its rows whole words (8 px): an
        // eighth of a 32-bit glyph's bytes, blended through its colour;
        // an opaque word's glyphs too (R914, [`four_bpp`])
        let four = four_bpp(glow, a.color);
        let stride4 = w.div_ceil(8) * 4;
        let bytes = if four { stride4 * h } else { w * h * 4 }.next_multiple_of(16);
        let n = (self.l.glyphs.1 / GCHUNK).min(GCHUNKS);
        let k = bytes.div_ceil(GCHUNK);
        if k > n {
            return None;
        }
        let off = if bytes <= GCHUNK - usize::from(a.fill) {
            usize::from(a.open) * GCHUNK + usize::from(a.fill)
        } else {
            let first = loop {
                if let Some(i) = free_run(&self.chunk_owner, n, k) {
                    break i;
                }
                self.glyph_room(slot);
            };
            for o in &mut self.chunk_owner[first..first + k] {
                *o = slot as u8 + 1;
            }
            let b = self.atlases[slot].as_mut()?;
            if k == 1 {
                b.open = first as u16;
                b.fill = 0;
            }
            first * GCHUNK
        };
        let b = self.atlases[slot].as_mut()?;
        if k == 1 && off / GCHUNK == usize::from(b.open) {
            b.fill = (off % GCHUNK + bytes) as u16;
        }
        let at = (off / 16 + 1) as u16;
        match past {
            None => b.at[usize::from(key)] = at,
            Some(i) => {
                *self.more.iter_mut().find(|m| m.slot == 0)? = Past {
                    slot: slot as u8 + 1,
                    idx: i as u8,
                    at,
                };
            }
        }
        let color = b.color;
        let (rgb, alpha) = (color & 0x00FF_FFFF, color >> 24);
        let at = self.l.glyphs.0 + off;
        let mut buf = [0u32; CHUNK];
        if four {
            // pixel 0 in the high nibble (the engine's order, 2700g.md)
            // (a word's glyph up to 256 px wide, as uploaded)
            let mut row = [0u8; 256];
            for y in 0..h {
                if glow {
                    g.glow_row(y, &mut row);
                } else {
                    // the word's own coverage, at its alpha's step, to the
                    // nearest of 16 steps
                    // (the steps the CPU's renderer draws too)
                    row.fill(0);
                    g.row_into(y, &mut row);
                    for c in &mut row[..w] {
                        *c = rp_draw::step_at(*c, (alpha / 17) as u8);
                    }
                }
                let words = stride4 / 4;
                for (i, word) in buf[..words].iter_mut().enumerate() {
                    let mut b = [0u8; 4];
                    for (j, byte) in b.iter_mut().enumerate() {
                        let x = (i * 4 + j) * 2;
                        let hi = row.get(x).copied().filter(|_| x < w).unwrap_or(0) >> 4;
                        let lo = row.get(x + 1).copied().filter(|_| x + 1 < w).unwrap_or(0) >> 4;
                        *byte = hi << 4 | lo;
                    }
                    *word = u32::from_le_bytes(b);
                }
                self.mem.store(at + y * stride4, &buf[..words]);
            }
        } else {
            // each row made (a cloud moved by quarter pixels, R565; a
            // letter's two pixels a byte), then stored
            let mut row = [0u8; 256];
            for y in 0..h {
                g.row_into(y, &mut row);
                for (x0, part) in row[..w].chunks(CHUNK).enumerate() {
                    for (p, &c) in buf.iter_mut().zip(part) {
                        *p = div255(alpha * u32::from(c)) << 24 | rgb;
                    }
                    self.mem
                        .store(at + 4 * (y * w + x0 * CHUNK), &buf[..part.len()]);
                }
            }
        }
        self.mem.sync();
        self.last.glyphs += 1;
        Some(at)
    }

    /// A frame begun: its figures from nothing, its glyphs and pictures
    /// marked as in use.
    fn count_frame(&mut self, frame: &Frame) {
        self.last = FrameStats::default();
        self.frame_no = self.frame_no.wrapping_add(1);
        self.mark_atlases(frame);
    }

    /// Stamps every atlas `frame`'s text draws with as this frame's before
    /// anything is drawn, so making room for a new pair never evicts one
    /// the frame needs later (a look switch's first new colour came before
    /// the pairs it shares, all stamped alike).
    fn mark_atlases(&mut self, frame: &Frame) {
        let now = self.frame_no;
        for c in frame.cmds() {
            match *c {
                Cmd::Text {
                    font, color, text, ..
                } => {
                    let key = font.glyphs.as_ptr() as usize;
                    // and its glow's pair, black or white at full alpha
                    let glow = rp_draw::glow_ring(font, color, frame.text_of(text))
                        .map(|c| kept_color(true, c));
                    let color = kept_color(false, color);
                    for a in self.atlases.iter_mut().flatten() {
                        if (a.font == key && a.color == color)
                            || (Some(a.color) == glow && a.font == key | 1)
                        {
                            a.used = now;
                        }
                    }
                }
                // The frame's pictures too: an upload early in the frame
                // never evicts one it draws later.
                Cmd::Image { img, .. } => self.mark_image(img.px.as_ptr() as usize),
                Cmd::Pic { pic, .. } | Cmd::Cover { pic, .. } | Cmd::Pic16 { pic, .. } => {
                    self.mark_image((pic.key() as usize) << 2 | 1);
                }
                _ => {}
            }
        }
    }

    /// Picture `key`, if uploaded, marked as this frame's.
    fn mark_image(&mut self, key: usize) {
        let now = self.frame_no;
        for e in self.images.iter_mut().flatten() {
            if e.0 == key {
                e.3 = now;
            }
        }
    }

    /// What decides how `clip` looks: the background, the commands that
    /// meet it (their text included) and whether it's dithered.
    fn area_key(&self, frame: &Frame, cmds: usize, clip: Rect) -> u32 {
        let rect = |r: Rect| {
            [
                u32::from(r.x) << 16 | u32::from(r.y),
                u32::from(r.w) << 16 | u32::from(r.h),
            ]
        };
        let mut h = fnv(0x811C_9DC5, self.bg_hash.unwrap_or(0));
        for w in rect(clip).into_iter().chain([u32::from(self.dither)]) {
            h = fnv(h, w);
        }
        for (i, (c, own)) in frame.cmds_clipped().take(cmds).enumerate() {
            if self.hoist[i] || self.bounds[i].intersect(&clip).is_empty() {
                continue;
            }
            for w in rect(own) {
                h = fnv(h, w);
            }
            let words: [u32; 5] = match *c {
                Cmd::Clip { .. } | Cmd::Moving { .. } | Cmd::Layers { .. } => continue,
                Cmd::Fill { r, color } => {
                    let [a, b] = rect(r);
                    [1, a, b, color, 0]
                }
                Cmd::HGradient { r, left, right } => {
                    let [a, b] = rect(r);
                    [2, a, b, left, right]
                }
                Cmd::Outline { r, color } => {
                    let [a, b] = rect(r);
                    [3, a, b, color, 0]
                }
                Cmd::Tint { r, color } => {
                    let [a, b] = rect(r);
                    [11, a, b, color, 0]
                }
                Cmd::Fade { r, dim, up } => {
                    let [a, b] = rect(r);
                    [12, a, b, dim, u32::from(up)]
                }
                Cmd::Image { x, y, img } => [
                    4,
                    u32::from(x) << 16 | u32::from(y),
                    core::ptr::from_ref(img) as usize as u32,
                    0,
                    0,
                ],
                Cmd::Pic { x, y, pic } => [
                    7,
                    u32::from(x) << 16 | u32::from(y.cast_unsigned()),
                    pic.key(),
                    u32::from(pic.w) << 16 | u32::from(pic.h),
                    0,
                ],
                Cmd::Pic16 { x, y, pic } => [
                    10,
                    u32::from(x) << 16 | u32::from(y.cast_unsigned()),
                    pic.key(),
                    u32::from(pic.w) << 16 | u32::from(pic.h),
                    0,
                ],
                Cmd::Cover { x, y, pic, color } => [
                    9,
                    u32::from(x) << 16 | u32::from(y.cast_unsigned()),
                    pic.key(),
                    u32::from(pic.w) << 16 | u32::from(pic.h),
                    color,
                ],
                Cmd::Panel { r, art, cut, left } => {
                    let [a, b] = rect(r);
                    [
                        8,
                        a,
                        b,
                        core::ptr::from_ref(art) as usize as u32,
                        u32::from(left) << 16 | u32::from(cut),
                    ]
                }
                Cmd::Text {
                    x,
                    baseline,
                    font,
                    color,
                    text,
                } => {
                    for &b in frame.text_of(text) {
                        h = fnv(h, u32::from(b));
                    }
                    [
                        5,
                        u32::from(x) << 16 | u32::from(baseline),
                        core::ptr::from_ref(font) as usize as u32,
                        color,
                        0,
                    ]
                }
            };
            for w in words {
                h = fnv(h, w);
            }
        }
        h
    }

    /// A cached area's line (RGB565): its width, in whole 16-byte units
    /// (the engine's line pitch is kept aligned, as every surface's is so
    /// far).
    const fn cache_stride(clip: Rect) -> usize {
        (clip.w as usize * 2).next_multiple_of(16)
    }

    /// Copies the cached area at `at` (`clip`'s size, packed) into `clip`
    /// of screen `dst`.
    fn copy_in(&mut self, dst: usize, clip: Rect, at: usize) {
        self.last.px_copy += u32::from(clip.w) * u32::from(clip.h);
        self.last.blits += 1;
        if let Some((w, n)) = cmd::blit(
            narrow(dst),
            (Format::RGB565, at, Self::cache_stride(clip) as i32),
            (0, 0),
            Self::coords(clip),
            ROP_SRCCOPY,
            0,
            0,
        ) {
            self.submit(&w[..n]);
        } else {
            self.refused += 1;
        }
    }

    /// Keeps `clip` of screen `dst`, just drawn, under `key`: the second
    /// time the key is seen (a one-off isn't worth the copy). The engine
    /// works in order, so the copy reads the finished area, and a cached
    /// area overwritten later was read before.
    fn keep(&mut self, dst: usize, clip: Rect, key: u32) {
        if !self.seen.contains(&key) {
            self.seen[self.seen_at] = key;
            self.seen_at = (self.seen_at + 1) % SEEN;
            return;
        }
        let bytes = Self::cache_stride(clip) * usize::from(clip.h);
        if bytes > self.l.cache.1 {
            return;
        }
        if self.cached_n == CACHED || self.cache_top + bytes > self.l.cache.1 {
            self.cached_n = 0;
            self.cache_top = 0;
        }
        let at = self.l.cache.0 + self.cache_top;
        self.cache_top += bytes;
        self.cached[self.cached_n] = (key, clip, at);
        self.cached_n += 1;
        self.last.cache_stores += 1;
        self.last.px_copy += u32::from(clip.w) * u32::from(clip.h);
        self.last.blits += 1;
        if let Some((w, n)) = cmd::blit(
            (Format::RGB565, at, Self::cache_stride(clip) as i32),
            narrow(dst),
            (clip.x, clip.y),
            (0, 0, clip.w, clip.h),
            ROP_SRCCOPY,
            0,
            0,
        ) {
            self.submit(&w[..n]);
        } else {
            self.refused += 1;
        }
    }

    /// What an Aero panel's clear shows in `r`: the frost, but inside an
    /// app's window its floor, as [`Self::wallpaper`] gives (R201, the
    /// user: apps run; the frost read straight past the floor, and the kit
    /// of 2026-12-05 showed the wallpaper through every app).
    fn frost_under(&mut self, dst: usize, r: Rect) {
        self.under(dst, r, true);
    }

    /// Under an Aero panel's corner (2026-12-05): the frost inside its
    /// curve, as under the body beside it, and nothing outside: what the
    /// frame drew there stays, and the curve's own edge blends over it.
    /// (The whole square had the frost and then the bare backdrop back
    /// outside the curve: a dark wedge at every corner of a key on a card
    /// and of a card on a page's wash, the photo of kit 20, 2026-12-25.) It
    /// ends on the line the 3D core cuts a moving panel's corner by
    /// (`rp_draw::corner_line`), so nothing changes there as a page stops:
    /// a copy a row down the line, one for the rows past it. `right` and
    /// `bottom` say which corner of radius `k` it is.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn frost_corner(
        &mut self,
        dst: usize,
        (x, y, k): (u16, u16, u16),
        (right, bottom): (bool, bool),
        clip: Rect,
    ) {
        let cut = rp_draw::corner_line(k).max(1) - 1;
        for row in 0..=cut {
            let h = if row < cut { 1 } else { k - cut };
            let off = rp_draw::corner_from(k, row);
            let t = rp_draw::across(
                if right { x } else { x.wrapping_add(off) },
                if bottom { y + k - row - h } else { y + row },
                k - off,
                h,
            )
            .intersect(&clip);
            if !t.is_empty() {
                self.frost_under(dst, t);
            }
        }
    }

    /// The backdrop under `t` of a see-through fill or gradient `c` (its
    /// whole rectangle `r`): the wallpaper or the window's floor, as
    /// always; but on an Aero panel's glass inside a window whose backdrop
    /// has its lit copy, that copy, as the glass under it reads
    /// (`rp_draw::on_glass`, R538).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn see_through(&mut self, frame: &Frame, c: &Cmd, r: Rect, t: Rect, dst: usize) {
        let glass = rp_draw::on_glass(frame, c, r);
        if glass
            && self.floor_lit().is_some()
            && self.floor.is_some_and(|(fr, _, _)| fr.intersect(&t) == t)
        {
            self.under(dst, t, true);
        } else if !glass {
            self.under(dst, t, false);
        }
        // On glass that isn't the window's lit floor (the shade over Today,
        // a menu, a sheet): the glass is already drawn under it, in order,
        // and is what shows through (R705: the shade's DARK chip showed the
        // raw wallpaper at its edges, purple and orange specks).
    }

    // Out of line: called from two places in `draw` (under a panel and
    // not), one copy (inlined twice it grew rp-scene ~5 KB).
    #[inline(never)]
    fn command(&mut self, frame: &Frame, c: &Cmd, clip: Rect, dst: usize) {
        match *c {
            // (A frame's layers are the frame's, `draw`.)
            Cmd::Clip { .. } | Cmd::Moving { .. } | Cmd::Layers { .. } => {}
            // Its fills and images (ADR-0023 rule 3): the wallpaper copied
            // once under its body (the clears), then its rows and rim only
            // blended over it, not each a copy and a blend (R176); the
            // corners as images.
            Cmd::Panel { r, art, cut, left } => {
                rp_draw::panel_cmds(r, art, cut, left, |p| match p {
                    Cmd::Fill { r: f, color } => {
                        let t = f.intersect(&clip);
                        if t.is_empty() {
                        } else if color == rp_draw::CLEAR {
                            if art.frost && rp_draw::on_drawn(frame, c, r, false) {
                                // Glass on glass (a pressed key on the
                                // shade, R705): the glass under it shows,
                                // not the wallpaper's blur, which there
                                // showed the sunset through the shade.
                            } else if art.frost && self.frost_rows == H {
                                // Aero glass: the wallpaper blurred under it
                                // (SPB-7b), one copy as the wallpaper's.
                                self.frost_under(dst, t);
                            } else {
                                // A gel (a button, a chip) wholly on a
                                // glass card reads the lit glass under it,
                                // as a divider does (R702: the plain
                                // backdrop there cut each streak at the
                                // button's edge and sent Wireless's
                                // scroll by the 2D path, `lit_pieces`).
                                self.see_through(frame, c, r, t, dst);
                            }
                        } else {
                            let c = rp_draw::dialed(color, self.dial_seen.map());
                            self.over(dst, t, c);
                        }
                    }
                    Cmd::Image { x, y, img } => {
                        if art.frost
                            && self.frost_rows == H
                            && !rp_draw::on_drawn(frame, c, r, false)
                        {
                            let k = art.radius;
                            let far = (
                                x == r.right().wrapping_sub(k),
                                y == r.bottom().wrapping_sub(k),
                            );
                            self.frost_corner(dst, (x, y, k), far, clip);
                        }
                        self.corner(art, x, y, img, clip, dst);
                    }
                    p => self.command(frame, &p, clip, dst),
                });
            }
            Cmd::Fill { r, color } => {
                let t = r.intersect(&clip);
                if t.is_empty() {
                    return;
                }
                if color >> 24 != 255 {
                    self.see_through(frame, c, r, t, dst);
                }
                self.over(dst, t, color);
            }
            Cmd::HGradient { r, left, right } => {
                let t = r.intersect(&clip);
                if t.is_empty() {
                    return;
                }
                let first = u32::from(t.x - r.x);
                // Alpha runs linearly from one end's to the other's.
                let opaque = left >> 24 == 255 && right >> 24 == 255;
                if !opaque {
                    self.see_through(frame, c, r, t, dst);
                }
                let key = if left == right {
                    RowKey {
                        a: left,
                        b: left,
                        first: 0,
                        span: 1,
                        w: t.w,
                    }
                } else {
                    RowKey {
                        a: left,
                        b: right,
                        first,
                        span: u32::from(r.w),
                        w: t.w,
                    }
                };
                self.row(dst, t, key, !opaque);
            }
            Cmd::Tint { r, color } => self.over(dst, r.intersect(&clip), color),
            Cmd::Fade { r, dim, up } => self.fade(dst, (r, dim, up), r.intersect(&clip)),
            Cmd::Outline { r, color } => {
                if r.is_empty() {
                    return;
                }
                let inner = r.h.saturating_sub(2);
                for edge in [
                    Rect::new(r.x, r.y, r.w, 1),
                    Rect::new(r.x, r.bottom() - 1, r.w, u16::from(r.h > 1)),
                    Rect::new(r.x, r.y + 1, 1, inner),
                    Rect::new(r.right() - 1, r.y + 1, u16::from(r.w > 1), inner),
                ] {
                    self.over(dst, edge.intersect(&clip), color);
                }
            }
            Cmd::Image { x, y, img } => self.command_image(x, y, img, clip, dst),
            Cmd::Pic { x, y, pic } => {
                let Some((to, sx, sy)) =
                    place(pic.w, pic.h, i32::from(x.cast_signed()), i32::from(y), clip)
                else {
                    return;
                };
                match self.pic(pic) {
                    Ok(at) => self.blend_from(dst, to, (at, usize::from(pic.w) * 4), sx, sy),
                    Err(why) => self.last.pics_missed.note(pic, why),
                }
            }
            // An opaque 16-bit picture: its words uploaded as they are and
            // copied in as RGB565 (the engine widens each channel on the
            // way into the work picture, as it does the wallpaper's).
            Cmd::Pic16 { x, y, pic } => {
                let Some((to, sx, sy)) = place(
                    pic.w * 2,
                    pic.h,
                    i32::from(x.cast_signed()),
                    i32::from(y),
                    clip,
                ) else {
                    return;
                };
                match self.pic(pic) {
                    Ok(at) => {
                        self.last.px_copy += u32::from(to.w) * u32::from(to.h);
                        self.last.blits += 1;
                        if let Some((w, n)) = cmd::blit(
                            wide(dst),
                            (Format::RGB565, at, i32::from(pic.w) * 4),
                            (sx, sy),
                            Self::coords(to),
                            ROP_SRCCOPY,
                            0,
                            0,
                        ) {
                            self.submit(&w[..n]);
                        } else {
                            self.refused += 1;
                        }
                    }
                    Err(why) => self.last.pics_missed.note(pic, why),
                }
            }
            // Ink: the picture's words are 4 bpp coverage, uploaded as
            // they are and blended through the colour (the engine's own
            // coverage source: an eighth of a 32-bit picture's bytes).
            Cmd::Cover { x, y, pic, color } => {
                let Some((to, sx, sy)) = place(
                    pic.w * 8,
                    pic.h,
                    i32::from(x.cast_signed()),
                    i32::from(y),
                    clip,
                ) else {
                    return;
                };
                match self.pic(pic) {
                    Ok(at) => {
                        self.last.px_blend += u32::from(to.w) * u32::from(to.h);
                        self.last.blits += 1;
                        if let Some((w, n)) = cmd::blit(
                            (Format::BPP32, dst, STRIDE as i32),
                            (Format::COVERAGE4, at, i32::from(pic.w) * 4),
                            (sx, sy),
                            Self::coords(to),
                            ROP_SRCCOPY,
                            OP_BLEND,
                            color & 0x00FF_FFFF,
                        ) {
                            self.submit(&w[..n]);
                        } else {
                            self.refused += 1;
                        }
                    }
                    Err(why) => self.last.pics_missed.note(pic, why),
                }
            }
            Cmd::Text {
                x,
                baseline,
                font,
                color,
                text,
            } => {
                if color >> 24 == 0 {
                    return;
                }
                // a glowing font's glow under the word first: its own
                // glyphs, faint, round it (R722)
                let words = frame.text_of(text);
                if let Some(gc) = rp_draw::glow_ring(font, color, words) {
                    self.glyphs(
                        dst,
                        font,
                        gc,
                        true,
                        i32::from(x.cast_signed()),
                        i32::from(baseline),
                        words,
                        clip,
                    );
                }
                self.glyphs(
                    dst,
                    font,
                    color,
                    false,
                    i32::from(x.cast_signed()),
                    i32::from(baseline),
                    words,
                    clip,
                );
            }
        }
    }

    /// `text`'s glyphs in `color` from pen `x` on baseline `baseline`, from
    /// the font's atlas in that colour; with `glow`, their glow masks
    /// ([`rp_draw::Glyph::glow_row`]), each [`rp_draw::GLOW_PAD`] up and
    /// left of its glyph.
    #[allow(clippy::too_many_arguments)]
    fn glyphs(
        &mut self,
        dst: usize,
        font: &'static rp_draw::Font,
        color: Argb,
        glow: bool,
        x: i32,
        baseline: i32,
        text: &[u8],
        clip: Rect,
    ) {
        let Some(k) = self.atlas(font, color, glow) else {
            return;
        };
        let pad = if glow { rp_draw::GLOW_PAD } else { 0 };
        let four = four_bpp(glow, color);
        let mut pen = x;
        for (key, g) in font.letters(text) {
            let gx = pen + i32::from(g.left) - i32::from(pad);
            let gy = baseline - i32::from(g.top) - i32::from(pad);
            pen += i32::from(g.advance);
            let p2 = 2 * u16::from(pad);
            let (w, h) = (u16::from(g.w) + p2, u16::from(g.h) + p2);
            // Uploaded only if some of it shows.
            if let Some((to, sx, sy)) = place(w, h, gx, gy, clip) {
                let Some(at) = self.glyph_at(k, &g, key) else {
                    continue;
                };
                if four {
                    // its 4 bpp mask through the glow's (or word's) colour
                    self.last.px_blend += u32::from(to.w) * u32::from(to.h);
                    self.last.blits += 1;
                    if let Some((wd, n)) = cmd::blit(
                        (Format::BPP32, dst, STRIDE as i32),
                        (
                            Format::COVERAGE4,
                            at,
                            (usize::from(w).div_ceil(8) * 4) as i32,
                        ),
                        (sx, sy),
                        Self::coords(to),
                        ROP_SRCCOPY,
                        OP_BLEND,
                        color & 0x00FF_FFFF,
                    ) {
                        self.submit(&wd[..n]);
                    } else {
                        self.refused += 1;
                    }
                } else {
                    self.blend_from(dst, to, (at, usize::from(w) * 4), sx, sy);
                }
                let a = u32::from(to.w) * u32::from(to.h);
                self.last.px_text += a;
                self.last.px_blend -= a;
            }
        }
    }
}

/// Whether a pair's glyphs are kept as 4 bpp coverage and blended through
/// a solid colour: a glow mask always, and since R914 an opaque word too.
/// 2026-12-20: in the light look every word on the X51v was gray on its
/// white glass while the screen capture (this renderer on the 2D engine's
/// model) drew it dark. Dell's driver draws all its text by solid colour
/// through 4 bpp coverage, the one blend measured exact on the X51v at
/// all 16 levels (2700g.md); a 32 bpp per-pixel source was measured only
/// onto 16 bpp, and onto a 32 bpp page it lowers the page's alpha (B6). A
/// word with its own alpha (fading) keeps the 32 bpp path.
///
/// R1062: a word fading by the engine's sixteen steps too
/// ([`rp_draw::mask_step`]).
const fn four_bpp(glow: bool, color: Argb) -> bool {
    glow || rp_draw::mask_step(color).is_some()
}

/// The color a pair is kept by: a mask holds none, the engine gives each
/// word its own as it draws (Dell's text blend, exact on the X51v at all
/// 16 levels), so all the colors of a font share one set, its alpha alone
/// telling sets apart (R1062: the lyrics' fading lines).
const fn kept_color(glow: bool, color: Argb) -> Argb {
    if glow {
        0xFF00_0000
    } else if four_bpp(false, color) {
        color & 0xFF00_0000
    } else {
        color
    }
}

/// An opening in depth on the planes ([`Mbx2dRenderer::depth_layers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Depth {
    /// Closing: layer B rises under layer A leaving.
    back: bool,
    /// The video plane is set up for it, unseen ([`Mbx2dRenderer::depth_place`]).
    placed: bool,
    /// The planes show it (its first frame flipped); its clock runs.
    shown: bool,
    /// When it first showed (the renderer's ticks).
    since: u32,
    /// The size step the video plane's picture holds
    /// ([`rp_draw::depth::steps`]), and each screen picture's.
    far: Option<u8>,
    near: [Option<u8>; 2],
}

impl Depth {
    /// How far it is `us` after it first showed, as [`rp_draw::depth`]
    /// counts an opening (255 the arriving screen whole): a closing runs
    /// the same numbers backwards.
    fn at(&self, us: u32) -> u8 {
        let p = if self.shown {
            rp_draw::depth::progress(us)
        } else {
            0
        };
        if self.back { 255 - p } else { p }
    }
}

impl<R: RegisterBus, M: LocalMem> Mbx2dRenderer<R, M> {
    /// An opening in depth's frame (`LayerOp::Depth`, [`rp_draw::depth`]):
    /// the far screen (layer A; closing, B) at its size step into the
    /// video plane's picture (the work picture's second half, free while
    /// nothing is composed: layer A is its first), black round it; the
    /// near screen's middle (B; closing, A) scaled over the whole of the
    /// picture drawn into. Each only when its step changed: a frame
    /// between steps queues nothing, and its flip is the planes' alphas
    /// alone. Both copies 16-bit by the engine's scale word (nearest
    /// pixel, B9). The motion's place is the renderer's clock's, started
    /// when its first frame shows, a frame ahead for what is drawn now.
    #[inline(never)]
    fn depth_layers(&mut self, back_way: bool, t0: u32) -> Drawn {
        let (a, b) = (self.l.work, self.l.cache.0);
        let d = match self.depth {
            Some(d) if d.back == back_way => d,
            _ => {
                // (A change of direction mid-way starts from the ends: the
                // shell lands or redraws on any input; it never turns.)
                self.depth_off();
                Depth {
                    back: back_way,
                    placed: false,
                    shown: false,
                    since: 0,
                    far: None,
                    near: [None; 2],
                }
            }
        };
        let q = d.at(self.us_since(d.since).saturating_add(16_000));
        let (far, near) = if back_way { (b, a) } else { (a, b) };
        let held = self.l.work + SCREEN_BYTES;
        let mut d = d;
        let ((sunk, fs), (crop, ns)) = (rp_draw::depth::sunk(q), rp_draw::depth::near(q));
        // The near screen is drawn into the other picture and flipped to
        // only when its own step changes: a frame that moves the far
        // screen alone keeps the picture shown (one scaled copy a frame,
        // and each near size copied once, not once a picture).
        let back = if d.shown && d.near[self.front] == Some(ns as u8) {
            self.front
        } else {
            1 - self.front
        };
        let dst = self.l.screens[back];
        if d.far != Some(fs as u8) {
            d.far = Some(fs as u8);
            // Black round it (its old size, or nothing known, is under):
            // the border alone, a twentieth of the picture at its
            // smallest, by the fill proven on the X51v, a 32-bit one. The
            // picture's bytes are 320 rows of the work picture's layout,
            // each two of its own: a 32-bit column under 240 is two
            // pixels of the even row, one from 240 on of the odd one.
            // Edges go out to even rows and pixels: the copy after them
            // draws over what they take of its room. Zero is black in
            // either format.
            if sunk != SCREEN {
                let (top, foot) = (sunk.y.div_ceil(2), sunk.bottom() / 2);
                let (left, right) = (sunk.x.div_ceil(2), sunk.right() / 2);
                for (x0, y0, x1, y1) in [
                    (0, 0, W, top),
                    (0, foot, W, H / 2),
                    (0, top, left, foot),
                    (W / 2, top, W / 2 + left, foot),
                    (right, top, W / 2, foot),
                    (W / 2 + right, top, W, foot),
                ] {
                    self.last.px_copy += u32::from(x1 - x0) * u32::from(y1 - y0);
                    self.last.blits += 1;
                    match cmd::fill(Format::BPP32, held, STRIDE, (x0, y0, x1, y1), 0) {
                        Some(w) => self.submit(&w),
                        None => self.refused += 1,
                    }
                }
            }
            self.scaled(narrow(held), narrow(far), SCREEN, sunk, fs);
        }
        if d.near[back] != Some(ns as u8) {
            d.near[back] = Some(ns as u8);
            self.scaled(narrow(dst), narrow(near), crop, SCREEN, ns);
        }
        self.depth = Some(d);
        self.depth_next = true;
        self.layer_held = [None; 2];
        let n = self.seal();
        self.pending = Some((back, n, (self.now)()));
        self.pending_whole = false;
        self.pending_dropped = self.dropping;
        // Left before it lands: the screens drawn whole.
        self.fresh = 3;
        self.cached_n = 0;
        self.prev_n = 0;
        self.drawn[0] = SCREEN;
        self.drawn_n = 1;
        self.last.queue_us = self.us_since(t0);
        Drawn {
            cmds: 1,
            pixels: u64::from(W) * u64::from(H),
        }
    }

    /// `from` of `src` copied into `to` of `dst` by the scale word `s`
    /// (32: as it is, no scale word).
    fn scaled(
        &mut self,
        dst: (Format, usize, i32),
        src: (Format, usize, i32),
        from: Rect,
        to: Rect,
        s: u32,
    ) {
        let px = u32::from(to.w) * u32::from(to.h);
        if s != 32 {
            self.submit(&[cmd::scale(s, s)]);
            // (At half a copy's speed a pixel: B9.)
            self.last.px_copy += px;
        }
        self.last.px_copy += px;
        self.last.blits += 1;
        match cmd::blit(
            dst,
            src,
            (from.x, from.y),
            Self::coords(to),
            ROP_SRCCOPY,
            0,
            0,
        ) {
            Some((w, n)) => self.submit(&w[..n]),
            None => self.refused += 1,
        }
        if s != 32 {
            self.submit(&[cmd::SCALE_1_TO_1]);
        }
    }

    /// A zoom's frame (`LayerOp::Show`): one layer copied whole into the
    /// picture drawn into, the other's `from` scaled into `card` by the
    /// engine's scale word (nearest pixel, `s = 32 x source / destination`
    /// each way: rp-mbx-blend B9 on the X51v), both 16-bit to 16-bit (no
    /// work picture, dither or conversion: a full-screen copy 5.0 ms, the
    /// scaled one at half that speed a pixel, B9). A card the size of its
    /// `from` is a plain copy, no scale word (an app's window opening,
    /// R395: the scaler's half speed bought nothing at 1:1), and the
    /// `band` is copied in place beside it. The whole layer is copied only
    /// when the picture drawn into doesn't hold it already round a card
    /// and band this frame's cover (`layer_held`): a window that only
    /// grows costs its window, one copy, from its second frame on. With no
    /// card (`LayerOp::Land`): layer B whole, the captured frame now the
    /// screen's, so drawing goes on from it (the other picture brought
    /// forward whole next frame, one copy) with nothing drawn again; a zoom
    /// left before it lands has the screens drawn whole.
    #[inline(never)]
    fn show_layers(&mut self, card: Option<(Rect, Rect, bool, Rect)>, t0: u32) -> Drawn {
        let (a, b) = (self.l.work, self.l.cache.0);
        let a_whole = matches!(card, Some((_, _, true, _)));
        let (whole, inner) = if a_whole { (a, b) } else { (b, a) };
        let back = 1 - self.front;
        let dst = self.l.screens[back];
        let held = self.layer_held[back].take();
        // The card on screen, once (its `from` only for the scale).
        let (card_on, from, band_on) = card.map_or(
            (Rect::default(), Rect::default(), Rect::default()),
            |(c, f, _, band)| {
                (
                    c.intersect(&SCREEN),
                    f.intersect(&SCREEN),
                    band.intersect(&SCREEN),
                )
            },
        );
        // Out of line: inlined, these rectangle checks doubled the
        // function (R395).
        #[inline(never)]
        fn holds(outer: Rect, inner: Rect) -> bool {
            inner.is_empty()
                || inner.x >= outer.x
                    && inner.y >= outer.y
                    && inner.right() <= outer.right()
                    && inner.bottom() <= outer.bottom()
        }
        let covered = card.is_some()
            && held.is_some_and(|(held_a, c, band)| {
                held_a == a_whole && holds(card_on, c) && holds(band_on, band)
            });
        if !covered {
            self.copy_as(narrow(dst), narrow(whole), SCREEN);
        }
        if !card_on.is_empty() && !from.is_empty() {
            let plain = (from.w, from.h) == (card_on.w, card_on.h);
            if !plain {
                let s = |src: u16, to: u16| (u32::from(src) * 32 / u32::from(to)).clamp(1, 0x3FF);
                self.submit(&[cmd::scale(s(from.w, card_on.w), s(from.h, card_on.h))]);
                // (At half a copy's speed a pixel: B9.)
                self.last.px_copy += u32::from(card_on.w) * u32::from(card_on.h);
            }
            self.last.px_copy += u32::from(card_on.w) * u32::from(card_on.h);
            self.last.blits += 1;
            match cmd::blit(
                narrow(dst),
                narrow(inner),
                (from.x, from.y),
                Self::coords(card_on),
                ROP_SRCCOPY,
                0,
                0,
            ) {
                Some((w, n)) => self.submit(&w[..n]),
                None => self.refused += 1,
            }
            if !plain {
                self.submit(&[cmd::SCALE_1_TO_1]);
            }
        }
        if !band_on.is_empty() {
            self.copy_as(narrow(dst), narrow(inner), band_on);
        }
        let n = self.seal();
        self.pending = Some((back, n, (self.now)()));
        let landing = card.is_none();
        // What the picture holds once this lands (nothing after a frame
        // cut short; a landing's frame forgot both already, in `draw`).
        self.layer_held[back] = card
            .filter(|_| !self.dropping)
            .map(|_| (a_whole, card_on, band_on));
        self.pending_whole = landing;
        self.pending_dropped = self.dropping;
        // Landed: the front picture is the captured frame, whole; the other
        // comes forward next frame (the landing takes one off). Still
        // moving: drawn whole if the zoom is left now.
        self.fresh = if landing { 2 } else { 3 };
        self.cached_n = 0;
        self.prev_n = 0;
        self.drawn[0] = SCREEN;
        self.drawn_n = 1;
        self.last.queue_us = self.us_since(t0);
        Drawn {
            cmds: 1,
            pixels: u64::from(W) * u64::from(H),
        }
    }
}

impl<R: RegisterBus, M: LocalMem> Renderer for Mbx2dRenderer<R, M> {
    // Out of line: one copy, not one per call site (16 KB inlined into
    // rp-today's main loop, 2026-10-14).
    #[inline(never)]
    fn draw(&mut self, frame: &Frame) -> Drawn {
        let mut drawn = Drawn::default();
        // The previous frame shown, and scan-out off the picture we draw
        // into; usually long done by the time anything changes.
        let t0 = (self.now)();
        self.count_frame(frame);
        if self.dial_seen.follow(frame.dial()) {
            // The corners were made through the old map: kept by the
            // art's place (`corner`), they would show it. Their keys end
            // in 2; every other picture stays.
            for e in &mut self.images {
                if e.is_some_and(|e| e.0 & 3 == 2) {
                    *e = None;
                }
            }
            // Areas composed under the old map (a corner's piece among them).
            self.cached_n = 0;
            self.invalidate_all();
        }
        self.dropping = false;
        // A held frame nobody flipped: show it now.
        self.flip();
        while !self.poll() {
            if self.us_since(t0) > 200_000 {
                self.stalls += 1;
                self.pending = None;
                // A copy into the kept picture in that frame may not have
                // run whole.
                if core::mem::take(&mut self.keep_landing) {
                    self.kept = None;
                }
                self.fresh = 2;
                self.bg_hash = None;
                self.layer_held = [None; 2];
                self.e.reset(self.delay_us);
                break;
            }
        }
        self.wait_scanout();
        self.last.wait_us = self.us_since(t0);
        let t0 = (self.now)();
        let stalls0 = self.stalls;
        // The frame's floor (an app's own window, R201), before anything
        // reads the wallpaper.
        self.set_floor(frame.floor(), frame.floor_picture());
        // A zoom's layers (`Cmd::Layers`, the pick D of 2026-11-23): a shown
        // frame is two copies and nothing else; a captured one is drawn
        // whole into layer B, the screen untouched.
        let op = frame.cmds().find_map(|c| match *c {
            Cmd::Layers { op } => Some(op),
            _ => None,
        });
        if let Some(LayerOp::Show {
            card,
            from,
            arriving_in_card,
            band,
        }) = op
        {
            let band = LayerOp::band_rect(band, W);
            return self.show_layers(Some((card, from, arriving_in_card, band)), t0);
        }
        if let Some(LayerOp::Depth { back, .. }) = op
            && self.depth_ok
        {
            return self.depth_layers(back, t0);
        }
        // Any other frame ends an opening in depth: a landing at its flip
        // (the planes and the picture change in one blanking), anything
        // else now, before it draws (the screen is then drawn whole).
        if op != Some(LayerOp::Land) {
            self.depth_end();
        }
        // Any other frame draws over the layers' rooms, or into a screen:
        // what a show left in the screens is no longer known.
        self.layer_held = [None; 2];
        if matches!(op, Some(LayerOp::Land | LayerOp::Depth { .. })) {
            // (A depth frame with the video plane taken lands at once.)
            return self.show_layers(None, t0);
        }
        let part = match op {
            Some(LayerOp::Capture { part, of }) => Some((part, of.max(1))),
            _ => None,
        };
        let capture = part.is_some();
        // Nothing of this frame is the 2D engine's and nothing is owed from
        // the last: done before any command is looked at (R817: a dragged
        // list's frame, the 3D core's whole, still had its every command's
        // glass compared with every other's here, on the X51v's CPU with
        // the core waiting for it).
        if op.is_none()
            && frame.dirty().is_empty()
            && self.prev_n == 0
            && self.fresh == 0
            && self.bg_hash.is_some()
            && self.wall_box.1 == 0
            && self.floor_box.is_none()
            && !self.seed_next
        {
            self.drawn_n = 0;
            return drawn;
        }
        // Which commands go in the background, and has it changed?
        // The previous frame has landed: no row of the ring is read now.
        self.epoch = self.epoch.wrapping_add(1);
        let mut cmds = 0;
        let mut seen = [0u32; SEEN_GLASS];
        let mut ns = 0;
        for (i, (c, clip)) in frame.cmds_clipped().take(MAX_CMDS).enumerate() {
            cmds = i + 1;
            let b = c.bounds(frame).intersect(&clip);
            self.bounds[i] = b;
            let big = matches!(
                c,
                Cmd::Pic { pic, .. } if u32::from(pic.w) * u32::from(pic.h) >= HOIST_PIC_PX
            );
            let glass = big
                || matches!(
                    c,
                    Cmd::Fill { .. }
                        | Cmd::HGradient { .. }
                        | Cmd::Outline { .. }
                        | Cmd::Tint { .. }
                );
            self.hoist[i] = false;
            if glass && !b.is_empty() {
                let (kind, a, b2, r) = match *c {
                    Cmd::Fill { color, r } => (1, color, 0, r),
                    Cmd::HGradient { left, right, r } => (2, left, right, r),
                    Cmd::Outline { color, r } => (3, color, 0, r),
                    Cmd::Tint { color, r } => (4, color, 0, r),
                    Cmd::Pic { x, y, pic } => (
                        5,
                        pic.key(),
                        u32::from(x) << 16 | u32::from(y.cast_unsigned()),
                        b,
                    ),
                    _ => (0, 0, 0, b),
                };
                let mut key = fnv(0x811C_9DC5u32, self.wall_gen);
                for w in [
                    kind,
                    u32::from(r.x) << 16 | u32::from(r.y),
                    u32::from(r.w) << 16 | u32::from(r.h),
                    a,
                    b2,
                    u32::from(clip.x) << 16 | u32::from(clip.y),
                    u32::from(clip.w) << 16 | u32::from(clip.h),
                ] {
                    key = fnv(key, w);
                }
                // Seen in place last frame, by its own key (any glass,
                // under other glass or not: a stack settles in one frame).
                let stays = if ns < SEEN_GLASS {
                    seen[ns] = key;
                    ns += 1;
                    self.glass_seen[..self.glass_n].contains(&key)
                } else {
                    !big
                };
                // (looked for only for glass: every command against every
                // earlier one before)
                let covers_earlier =
                    (0..i).any(|j| !self.hoist[j] && !self.bounds[j].intersect(&b).is_empty());
                if !covers_earlier {
                    // Order matters only where hoisted glass overlaps.
                    for j in 0..i {
                        if self.hoist[j] && !self.bounds[j].intersect(&b).is_empty() {
                            key = fnv(key, self.keys[j]);
                        }
                    }
                    self.keys[i] = key;
                    // Hoisted once seen in place twice, or already held.
                    self.hoist[i] =
                        stays || self.bg_keys[..self.bg_n].iter().any(|&(k, _)| k == key);
                }
            }
        }
        self.glass_seen = seen;
        self.glass_n = ns;
        let mut state = [0u32; 6];
        state[0] = cmd::SCALE_1_TO_1;
        state[1..4].copy_from_slice(&cmd::key(0, 0));
        state[4..].copy_from_slice(&cmd::blend(BLEND_DELL_TEXT));
        self.submit(&state);
        // Where the background must be made again: everywhere if it was
        // never made (or the wallpaper changed), else only where hoisted
        // glass came, went or changed (its old and new places).
        let mut redo = [Rect::default(); MAX_DIRTY];
        let mut nr = 0;
        let whole = self.bg_hash.is_none();
        // A band switch: the background and the screen there (all of it
        // anyway when whole).
        let (boxes, nb) =
            core::mem::replace(&mut self.wall_box, ([Rect::new(0, 0, 0, 0); WALL_BOXES], 0));
        let wall_box = &boxes[..if whole { 0 } else { nb }];
        let floor_box = self.floor_box.take().filter(|_| !whole);
        // A frame that draws nothing leaves the background as it is
        // (R414: the frame a dragging pen paused on rebuilt 193k pixels
        // under glass that then moved on).
        let idle = !capture
            && self.fresh == 0
            && frame.dirty().is_empty()
            && wall_box.is_empty()
            && floor_box.is_none();
        if whole {
            redo[0] = SCREEN;
            nr = 1;
        } else if !idle {
            let mut add = |r: Rect| {
                let mut r = r.intersect(&SCREEN);
                let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
                // Overlapping places merge when their union costs no more
                // than the two (a panel's old and new place, nudged).
                while let Some(k) = (0..nr).find(|&k| {
                    area(&redo[k].union(&r)) <= area(&redo[k]) + area(&r)
                        && !redo[k].intersect(&r).is_empty()
                }) {
                    r = redo[k].union(&r);
                    nr -= 1;
                    redo[k] = redo[nr];
                }
                if r.is_empty() {
                    return;
                }
                if nr < MAX_DIRTY {
                    redo[nr] = r;
                    nr += 1;
                } else {
                    let best = (0..nr)
                        .min_by_key(|&k| area(&redo[k].union(&r)) - area(&redo[k]))
                        .unwrap_or(0);
                    redo[best] = redo[best].union(&r);
                }
            };
            for &b in wall_box.iter().chain(floor_box.iter()) {
                add(b);
            }
            for &(k, r) in &self.bg_keys[..self.bg_n] {
                if !(0..cmds).any(|i| self.hoist[i] && self.keys[i] == k) {
                    add(r);
                }
            }
            for i in 0..cmds {
                if self.hoist[i]
                    && !self.bg_keys[..self.bg_n]
                        .iter()
                        .any(|&(k, _)| k == self.keys[i])
                {
                    add(self.bounds[i]);
                }
            }
        }
        if nr > 0 {
            let bg = self.l.background;
            let missed = self.last.pics_missed.n;
            for &area in &redo[..nr] {
                self.wallpaper(bg, area);
                for (i, (c, own)) in frame.cmds_clipped().take(cmds).enumerate() {
                    if self.hoist[i] && !self.bounds[i].intersect(&area).is_empty() {
                        let clip = own.intersect(&area);
                        self.command(frame, c, clip, bg);
                    }
                }
                self.last.background_px += u32::from(area.w) * u32::from(area.h);
            }
            self.bg_n = 0;
            for i in 0..cmds {
                if self.hoist[i] {
                    // (a picture that couldn't be drawn isn't there: under
                    // no command's key, so its place is made again)
                    if self.last.pics_missed.n != missed
                        && let Some((Cmd::Pic { .. }, _)) = frame.cmds_clipped().nth(i)
                    {
                        self.keys[i] = !self.keys[i];
                    }
                    self.bg_keys[self.bg_n] = (self.keys[i], self.bounds[i]);
                    self.bg_n += 1;
                }
            }
            self.last.background = true;
        }
        // The area cache's keys start from the background's: any change
        // to it makes every cached area over it new.
        let hash = self.bg_keys[..self.bg_n]
            .iter()
            .fold(fnv(0x811C_9DC5, self.wall_gen), |h, &(k, _)| fnv(h, k));
        self.bg_hash = Some(hash);
        if whole {
            // Both pictures' contents are unknown: drawn whole.
            self.fresh = 2;
        }
        // What this frame changed is drawn; what the previous frame changed
        // (the picture drawn into is two frames old) is copied forward from
        // the picture on screen, one plain copy instead of drawing it again
        // (2026-10-14: the frame after the Start menu opened drew the whole
        // menu a second time, glass, text and dither: ~30 ms of engine).
        // Started from the kept picture (`seed`): its copy is the frame's
        // base, so nothing is brought forward and only the damage (where
        // the list differs from the kept screen's) is drawn. Asked for but
        // unusable now (a new wallpaper, a keep cut short, memory lost:
        // `kept_ok`): drawn whole, as the caller's damage assumed the base.
        // What the two screens hold doesn't matter: the copy is whole, so
        // a frame after another engine drew them (a scene closed, the 3D
        // list's compose ended) starts from it too (R589: the ring opened
        // from Agenda's orb drew Today whole, 307,200 pixels converted,
        // refused for `fresh` alone). The same for a captured frame (an
        // app closing in depth captures Today, its kept picture the base
        // in layer B).
        let asked = core::mem::take(&mut self.seed_next);
        let seeded = asked && self.kept_ok();
        if asked && !seeded {
            self.fresh = 2;
        }
        self.last.seeded = seeded;
        let mut rects = [Rect::default(); MAX_DIRTY];
        let mut n = 0;
        let mut forward = [Rect::default(); FORWARD];
        let mut nf = 0;
        // A captured frame starts from the screen shown (copied into layer
        // B below) and draws only where its list differs from it (the
        // shell's difference), as a seeded frame starts from the kept
        // picture; whole while the screens' contents are unknown.
        let unknown = self.fresh > 1 || (self.fresh == 1 && !self.front_whole);
        let capture_seeded = capture && (!unknown || seeded);
        if let Some(part) = part {
            // Part 0's damage (the whole screen while the screens' contents
            // are unknown) kept for the parts after; each part its own band
            // of rows of it.
            let (part, of) = part;
            if part == 0 {
                self.capture_damage = if capture_seeded {
                    frame
                        .dirty()
                        .iter()
                        .map(|r| r.intersect(&SCREEN))
                        .filter(|r| !r.is_empty())
                        .reduce(|a, b| a.union(&b))
                        .unwrap_or_default()
                } else {
                    SCREEN
                };
            }
            let row = |k: u8| (u32::from(H) * u32::from(k.min(of)) / u32::from(of)) as u16;
            let band = Rect::new(0, row(part), W, row(part + 1) - row(part));
            let r = self.capture_damage.intersect(&band);
            if !r.is_empty() {
                rects[0] = r;
                n = 1;
            }
        } else if !seeded && unknown {
            rects[0] = SCREEN;
            n = 1;
        } else {
            // The frame after a whole one (start-up, a new background): the
            // other picture is two frames old, so all of it comes forward
            // (2026-10-14: the first tap after start-up drew the whole
            // screen again, 14.7 ms of CPU and 23.7 of engine).
            if self.fresh == 1 && !seeded {
                forward[0] = SCREEN;
                nf = 1;
            }
            // The frame's own and the band switch's, never a pixel twice
            // where it can be helped (rp_draw::add_damage, R172).
            for r in frame.dirty().iter().chain(wall_box.iter()) {
                rp_draw::add_damage(&mut rects, &mut n, r.intersect(&SCREEN));
            }
            join(&mut rects, &mut n);
            // (Nothing more to bring forward when it's all coming, or the
            // kept picture is the base.)
            let prev = if nf == 0 && !seeded { self.prev_n } else { 0 };
            // (Not what this frame draws anyway: only the pieces its
            // damage leaves, one rectangle or several together. R414: a
            // list dragged redrew its window and first copied last frame's
            // pieces of it forward, 220k pixels copied for nothing every
            // frame; then, its damage a few rectangles that missed a
            // 20 x 130 corner of last frame's 444 x 448, all 199k of it.)
            for (k, r) in self.prev[..prev].iter().enumerate() {
                let r = r.intersect(&SCREEN);
                if r.is_empty() {
                    continue;
                }
                // Room kept for the rest whole (each at most one).
                let room = FORWARD - nf - (prev - 1 - k);
                match Pieces::one(r).less(&rects[..n]) {
                    Some(left) if left.n <= room => {
                        forward[nf..nf + left.n].copy_from_slice(left.all());
                        nf += left.n;
                    }
                    _ => {
                        forward[nf] = r;
                        nf += 1;
                    }
                }
            }
        }
        // (A captured frame changes no screen: what the last one changed
        // still comes forward.)
        let prev_n = self.prev_n;
        self.prev_n = frame.dirty().len().min(MAX_DIRTY);
        self.prev[..self.prev_n].copy_from_slice(&frame.dirty()[..self.prev_n]);
        // The band switch's area, brought forward into the other picture
        // next frame as the frame's own changes are.
        for &b in wall_box {
            if self.prev_n < MAX_DIRTY {
                self.prev[self.prev_n] = b;
                self.prev_n += 1;
            } else {
                self.prev[MAX_DIRTY - 1] = self.prev[MAX_DIRTY - 1].union(&b);
            }
        }
        if seeded {
            // Against the picture on screen, the whole screen changed.
            self.drawn[0] = SCREEN;
            self.drawn_n = 1;
        } else {
            self.drawn_n = n;
            self.drawn[..n].copy_from_slice(&rects[..n]);
        }
        if n == 0 && nf == 0 && !seeded && !capture {
            // (A keep waits for a frame that draws: the screen is as shown.)
            return drawn;
        }
        let back = 1 - self.front;
        // A captured frame goes into layer B (the area cache's room: its
        // areas are dropped after), never a screen.
        let dst = if capture {
            self.l.cache.0
        } else {
            self.l.screens[back]
        };
        let shown = self.l.screens[self.front];
        let work = self.l.work;
        // The screen shown into the kept picture, ahead of everything this
        // frame draws (it reads the picture on screen, which this frame
        // doesn't write). A captured frame too: an app opening out of Today
        // on the layers (R395) leaves Today on the screen until it lands, so
        // the first frame after leaving is a capture, and Today is what is
        // kept, by its middle part (the screen shown is the same in every
        // part; the first draws the most and the last copies layer A).
        if part.is_none_or(|(k, of)| k == of / 2) && core::mem::take(&mut self.keep_next) {
            if self.bands.2.iter().all(Option::is_none) {
                self.copy_as(narrow(self.l.kept), narrow(shown), SCREEN);
                self.kept_no = self.kept_no.wrapping_add(1);
                self.kept = Some((self.wall_gen, self.wall_id, false));
                self.keep_landing = true;
                self.last.kept = true;
            } else {
                self.kept = None;
            }
        }
        if seeded {
            self.copy_as(narrow(dst), narrow(self.l.kept), SCREEN);
            drawn.pixels += u64::from(W) * u64::from(H);
        }
        // The screen shown under the capture, where its damage won't draw
        // (none of it when the whole screen is damaged: an app opening out
        // of Today, R395, where the copy was 9.6 ms for nothing).
        if part.is_some_and(|(k, _)| k == 0) && self.capture_damage != SCREEN && !seeded {
            self.copy_as(narrow(dst), narrow(shown), SCREEN);
            drawn.pixels += u64::from(W) * u64::from(H);
        }
        // First: drawing over these afterwards is still right.
        for &r in &forward[..nf] {
            self.copy_as(narrow(dst), narrow(shown), r);
            drawn.pixels += u64::from(r.w) * u64::from(r.h);
        }
        // The 16-bit pictures in the cache already: only those hide what is
        // under them. One that isn't is never loaded to find out (two that
        // don't fit together would push each other out, loaded twice a
        // frame): the frame that loads it draws what is under it, once.
        let mut solid = [0u16; SOLID];
        let mut ns = 0;
        for (i, (c, _)) in frame.cmds_clipped().take(cmds).enumerate() {
            if let Cmd::Pic16 { pic, .. } = *c
                && ns < SOLID
                && self.solids
                && self.cached((pic.key() as usize) << 2 | 1).is_some()
            {
                solid[ns] = i as u16;
                ns += 1;
            }
        }
        for &clip in &rects[..n] {
            drawn.pixels += u64::from(clip.w) * u64::from(clip.h);
            // An area drawn before, unchanged (the same background and
            // commands): one copy from the cache.
            let key = (!capture && u32::from(clip.w) * u32::from(clip.h) >= CACHE_MIN_PX)
                .then(|| self.area_key(frame, cmds, clip));
            if let Some(key) = key
                && let Some(&(_, _, at)) = self.cached[..self.cached_n]
                    .iter()
                    .find(|(k, r, _)| *k == key && *r == clip)
            {
                self.copy_in(dst, clip, at);
                self.last.cache_hits += 1;
                continue;
            }
            // Composed at 32 bits in the work picture, dithered there, then
            // converted into the screen (ADR-0023 Q1 A).
            // Under a panel's body nothing before it shows: the background
            // and the commands before it go only where it leaves them.
            let mut hiding = ns;
            loop {
                let missed = self.last.pics_missed;
                let mut lost = false;
                let bg = self.l.background;
                let mut covers = Covers {
                    r: [(0, Rect::default()); COVERS],
                    n: 0,
                };
                let (under, every) = under_panel(
                    frame,
                    cmds,
                    clip,
                    &self.hoist[..cmds],
                    &solid[..hiding],
                    &mut covers,
                );
                for &q in every.all() {
                    self.copy(work, bg, q);
                }
                for (i, (c, own)) in frame.cmds_clipped().take(cmds).enumerate() {
                    if self.hoist[i] || self.bounds[i].intersect(&clip).is_empty() {
                        continue;
                    }
                    // Before the panel: only its pieces; else the whole area.
                    let whole = [clip];
                    let parts = match &under {
                        Some((p, pieces)) if i < *p => pieces.all(),
                        _ => &whole[..],
                    };
                    // What a later fill or clear writes over is never seen.
                    let later = covers.after(i);
                    let mut any = false;
                    for q in parts {
                        let t = own.intersect(q);
                        let seen = self.bounds[i].intersect(&t);
                        if seen.is_empty() {
                            continue;
                        }
                        let left = left_of(c, t, seen, later, &solid[..hiding]);
                        for &u in left.as_ref().map_or(&[t][..], Pieces::all) {
                            let had = self.last.pics_missed.n;
                            self.command(frame, c, u, work);
                            lost |= self.last.pics_missed.n != had
                                && solid[..hiding].contains(&(i as u16));
                            any = true;
                        }
                    }
                    if any {
                        drawn.cmds += 1;
                    } else {
                        self.last.hidden += 1;
                    }
                }
                // A picture that hid what is under it and then couldn't be
                // drawn (pushed out by this frame's own, gone from the store
                // since): the area again, hiding nothing under pictures.
                if !lost {
                    break;
                }
                self.last.pics_missed = missed;
                hiding = 0;
            }
            if self.dither {
                self.dither_rect(work, clip);
            }
            self.convert(dst, clip);
            if let Some(key) = key {
                self.keep(dst, clip, key);
            }
        }
        if part.is_some_and(|(k, of)| k + 1 >= of) {
            // The screen as shown into layer A (the work picture's room,
            // free between frames: nothing composes until the zoom ends),
            // behind the frame in the engine's queue. The screens are as
            // they were: their bookkeeping holds.
            self.copy_as(narrow(work), narrow(shown), SCREEN);
            self.cached_n = 0;
            // The screen shown is layer A, card and band none.
            self.layer_held[self.front] = Some((true, Rect::default(), Rect::default()));
        }
        self.last.rects = n as u32;
        self.last.forward = nf as u32;
        // The fence, and back to the caller: `poll` flips.
        // Queued even for a dropped frame: when it lands, the engine has
        // caught up (no reset needed); if it never does, `draw`'s wait
        // counts a stall and resets.
        let n = self.seal();
        if self.dropping {
            // Its partial work may be in the background or a cached area
            // (marked made as the frame went on), and in the picture: all
            // made again, the next two frames drawn whole.
            self.bg_hash = None;
            self.cached_n = 0;
            self.fresh = 2;
        }
        self.pending = Some((back, n, (self.now)()));
        self.pending_whole = self.stalls == stalls0 && !self.dropping;
        if capture {
            // Layer B took the area cache's room (its areas dropped above).
            self.pending_hidden = true;
            self.prev_n = prev_n;
        }
        if seeded && !capture {
            // The other picture differs from this one everywhere: the next
            // frame brings the whole screen forward (as after a whole one).
            self.fresh = self.fresh.max(2);
        }
        self.pending_dropped = self.dropping;
        self.last.queue_us = self.us_since(t0);
        drawn
    }

    #[inline(never)]
    fn poll(&mut self) -> bool {
        if self.landed.is_some() {
            return false;
        }
        let Some((back, n, queued)) = self.pending else {
            return true;
        };
        if self.mem.load(self.l.fence) != Some(n) {
            return false;
        }
        self.pending = None;
        self.last.engine_us = self.us_since(queued);
        // A copy into the kept picture rode this frame: usable only if the
        // frame ran whole (no stall, nothing dropped).
        if core::mem::take(&mut self.keep_landing) {
            let whole = self.pending_whole && !self.pending_dropped;
            self.kept = self.kept.filter(|_| whole).map(|(g, id, _)| (g, id, true));
        }
        if core::mem::take(&mut self.pending_hidden) {
            // Drawn into layer B: the screen stays as it is.
            return true;
        }
        if self.pending_dropped {
            // Missing commands: never shown. The picture on screen stays,
            // and the next two frames are drawn whole (`drop_frame`).
            self.pending_dropped = false;
            return true;
        }
        self.fresh = self.fresh.saturating_sub(1);
        self.front_whole = self.pending_whole;
        if self.hold {
            self.landed = Some(back);
            return false;
        }
        self.show_picture(back);
        true
    }
}

/// What lies behind a slid list, told part by part with whether each is
/// under glass ([`Mbx2dRenderer::behind`]).
pub type Parts<'a> = dyn FnMut(&mut dyn FnMut(Rect, bool)) + 'a;

/// Rectangles a frame copies forward at most: its own last damage's
/// leftovers, a few pieces each.
const FORWARD: usize = 3 * MAX_DIRTY;

/// Whether `r` lies wholly inside the union of `by`.
#[cfg(test)]
fn covered(r: Rect, by: &[Rect]) -> bool {
    Pieces::one(r).less(by).is_some_and(|p| p.n == 0)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod covered_tests {
    use super::{Rect, covered};

    #[test]
    fn a_rectangle_is_covered_by_pieces_that_tile_it_and_not_by_a_gap() {
        let r = Rect::new(10, 10, 100, 100);
        assert!(covered(
            r,
            &[Rect::new(0, 0, 200, 60), Rect::new(0, 60, 200, 60)]
        ));
        assert!(!covered(
            r,
            &[Rect::new(0, 0, 200, 60), Rect::new(0, 61, 200, 60)]
        ));
        assert!(covered(r, &[Rect::new(10, 10, 100, 100)]));
        assert!(!covered(r, &[]));
        assert!(covered(
            r,
            &[
                Rect::new(10, 10, 50, 100),
                Rect::new(60, 10, 50, 50),
                Rect::new(60, 60, 50, 50)
            ]
        ));
    }
}
