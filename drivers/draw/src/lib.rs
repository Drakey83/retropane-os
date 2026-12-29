//! The drawing contract (ADR-0021): what the shell hands to whatever draws.
//!
//! The shell describes a frame; a [`Renderer`] puts it on the screen. The
//! shell depends on this crate only, never on pixel code, so it can't
//! assume the CPU draws: the CPU renderer (`rp-gfx`) and the MBX renderer
//! (item 69) are interchangeable behind [`Renderer`].
//!
//! - **A frame at a time, not a call at a time.** A [`Frame`] is the dirty
//!   rectangles plus the scene's commands. A GPU renderer submits it once
//!   and waits once (under Windows Mobile, waiting per operation cost
//!   ~1.7 ms each, docs/perf.md); the CPU renderer redraws only inside the
//!   dirty rectangles.
//! - **GPU-shaped primitives.** Fills, horizontal gradients, outlines,
//!   images and glyph runs: rectangles, textured quads and alpha masks, all
//!   things the 2700G's MBX core draws. Nothing here needs the CPU.
//! - **Assets are static data.** Fonts and images are `&'static`, made on
//!   the PC at build time; a GPU renderer can upload each once.
//! - **Bounded, no allocation.** A frame has fixed capacity; one that fills
//!   up stops taking commands and says so ([`Frame::overflowed`]), and too
//!   many dirty rectangles merge into their bounding box.
//!
//! Coordinates are screen pixels in `u16` (the screen is 480 x 640).

#![cfg_attr(not(any(test, feature = "audit")), no_std)]
#![forbid(unsafe_code)]

/// An ARGB8888 colour, `0xAARRGGBB`, straight alpha (0 clear, 255 solid).
pub type Argb = u32;

pub mod letters;
pub mod look;

pub use letters::{Extra, Letter, More, char_at};

/// A rectangle: `x..x + w` by `y..y + h`. Empty when `w` or `h` is 0.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Rect {
    /// Left edge.
    pub x: u16,
    /// Top edge.
    pub y: u16,
    /// Width.
    pub w: u16,
    /// Height.
    pub h: u16,
}

impl Rect {
    /// A rectangle.
    #[must_use]
    pub const fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }

    /// No pixels.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    /// One past the right edge (saturating).
    #[must_use]
    pub const fn right(&self) -> u16 {
        self.x.saturating_add(self.w)
    }

    /// One past the bottom edge (saturating).
    #[must_use]
    pub const fn bottom(&self) -> u16 {
        self.y.saturating_add(self.h)
    }

    /// The pixels in both (empty if none).
    #[must_use]
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        if r <= x || b <= y {
            Rect::default()
        } else {
            Rect::new(x, y, r - x, b - y)
        }
    }

    /// The smallest rectangle holding both (an empty one adds nothing).
    #[must_use]
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(
            x,
            y,
            self.right().max(o.right()) - x,
            self.bottom().max(o.bottom()) - y,
        )
    }

    /// Whether the point is inside.
    #[must_use]
    pub const fn contains_point(&self, px: u16, py: u16) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
}

/// An image with its own alpha (icons), ARGB8888 straight, row after row.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    /// Width.
    pub w: u16,
    /// Height.
    pub h: u16,
    /// Pixels, `w * h` (a shorter slice draws nothing).
    pub px: &'static [Argb],
}

/// One glyph: a coverage mask (0..=255 per pixel) and its placement.
#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    /// Mask width.
    pub w: u8,
    /// Mask height.
    pub h: u8,
    /// Mask's left edge from the pen position.
    pub left: i8,
    /// Mask's top edge from the baseline (positive: above it).
    pub top: i8,
    /// How far the pen moves after this glyph.
    pub advance: u8,
    /// Coverage, `w * h`; with [`Glyph::sub`], `(w - 1) * h`; with
    /// [`HALF`], two pixels a byte, `(w * h).div_ceil(2)`. Read through
    /// [`Glyph::row_into`].
    pub cover: &'static [u8],
    /// Quarter pixels (0-3) the cover is moved right by inside its box
    /// (R565: a cloud that moves every frame by less than a pixel). With
    /// one, the box is one column wider than the cover, and each column is
    /// the cover's two neighbours mixed by the quarter
    /// ([`Glyph::row_into`]). 0 for a plain glyph; [`HALF`] for a letter;
    /// with [`MIRROR`], the cover's rows read from their right end.
    pub sub: u8,
}

/// Added to a [`Glyph::sub`] of 0 to 3: the cover turned left to right, so
/// one mask in RAM is two shapes (R1274: a cloud and its mirror).
pub const MIRROR: u8 = 0x40;

/// [`Glyph::sub`] of a glyph kept in 16 steps, two pixels a byte (the first
/// in the high half), its rows run on with no padding: the fonts' letters.
///
/// Rule 0: FreeType, Windows and our own first tables keep a byte a pixel
/// and the 2700G's driver throws half of each away at the upload
/// ([`step16`]). The build does it instead: half the bytes, and an opaque
/// word is the same picture to the dot (approval, 2026-12-25).
pub const HALF: u8 = 0x80;

impl Glyph {
    /// Whether [`Self::cover`] holds the whole mask.
    #[must_use]
    pub const fn whole(&self) -> bool {
        let (w, h) = (self.w as usize, self.h as usize);
        let need = match self.sub {
            0 | MIRROR => w * h,
            HALF => (w * h).div_ceil(2),
            _ => w.saturating_sub(1) * h,
        };
        self.cover.len() >= need
    }

    /// Row `y` of the glyph's mask, `w` bytes, into `out` (a [`Self::sub`]
    /// glyph's columns mixed from its cover's; any other's copied). The
    /// renderers and the recorder all read a moved glyph through this, so
    /// it draws alike everywhere. `false` if `out` is short or the cover
    /// doesn't hold the row.
    pub fn row_into(&self, y: usize, out: &mut [u8]) -> bool {
        let w = usize::from(self.w);
        if out.len() < w || y >= usize::from(self.h) {
            return false;
        }
        if self.sub == 0 {
            let Some(r) = self.cover.get(y * w..(y + 1) * w) else {
                return false;
            };
            out[..w].copy_from_slice(r);
            return true;
        }
        if self.sub == HALF {
            if !self.whole() {
                return false;
            }
            for (i, o) in (y * w..).zip(&mut out[..w]) {
                *o = self.half_at(i);
            }
            return true;
        }
        let s = u16::from(self.sub & 3);
        let cw = w - usize::from(s > 0);
        let Some(r) = self.cover.get(y * cw..(y + 1) * cw) else {
            return false;
        };
        let turned = self.sub & MIRROR != 0;
        let at = |x: usize| {
            let x = if turned { (cw - 1).wrapping_sub(x) } else { x };
            r.get(x).map_or(0, |&c| u16::from(c))
        };
        for (x, o) in out[..w].iter_mut().enumerate() {
            let here = at(x);
            let left = x.checked_sub(1).map_or(0, at);
            *o = ((here * (4 - s) + left * s + 2) / 4) as u8;
        }
        true
    }

    /// Pixel (`x`, `y`) of the mask, as [`Self::row_into`] has it; 0 past it.
    #[must_use]
    pub fn cover_at(&self, x: usize, y: usize) -> u8 {
        let w = usize::from(self.w);
        if x >= w || y >= usize::from(self.h) {
            return 0;
        }
        if self.sub == HALF {
            return if self.whole() {
                self.half_at(y * w + x)
            } else {
                0
            };
        }
        let s = u16::from(self.sub & 3);
        let cw = w - usize::from(s > 0);
        let turned = self.sub & MIRROR != 0;
        let at = |x: usize| {
            if x >= cw {
                return 0;
            }
            let x = if turned { cw - 1 - x } else { x };
            self.cover.get(y * cw + x).map_or(0, |&c| u16::from(c))
        };
        let left = if s > 0 {
            x.checked_sub(1).map_or(0, at)
        } else {
            0
        };
        ((at(x) * (4 - s) + left * s + 2) / 4) as u8
    }

    /// Row `y` of this glyph's glow mask ([`Letter::glow_row`]).
    pub fn glow_row(&self, y: usize, out: &mut [u8]) -> bool {
        Letter::of(*self).glow_row(y, out)
    }

    /// Pixel `i` of a [`HALF`] cover, widened to a byte.
    fn half_at(&self, i: usize) -> u8 {
        let b = self.cover[i / 2];
        (if i.is_multiple_of(2) { b >> 4 } else { b & 0xF }) * 17
    }
}

/// A font at one size: printable ASCII from `first`, and the letters past it
/// ([`More`]), made on the PC.
#[derive(Debug)]
pub struct Font {
    /// Line height.
    pub line: u8,
    /// Baseline from the top of a line.
    pub ascent: u8,
    /// The first character covered (usually `' '`).
    pub first: u8,
    /// Glyphs from `first`, in order.
    pub glyphs: &'static [Glyph],
    /// The same font drawn with Aero's glow behind its words
    /// ([`Frame::glow_words`] swaps a word's font for it), if it has one.
    pub glow: Option<&'static Font>,
    /// This is a glowing twin: each word drawn over its glow ([`glow_ring`]).
    pub glows: bool,
    /// The letters past ASCII, if it has them.
    pub more: Option<&'static More>,
}

impl Font {
    /// [`Font::first`] of a font of shapes (the title bar's marks), not
    /// letters: a look's pass colors them as it does the shapes beside them,
    /// where a word of the same color turns to ink
    /// ([`Frame::map_colors_from`]).
    pub const SHAPES: u8 = 1;

    /// The glyph for `c`, if the font has it.
    #[must_use]
    pub fn glyph(&self, c: u8) -> Option<&Glyph> {
        self.glyphs.get(usize::from(c.checked_sub(self.first)?))
    }

    /// Where `text`'s glyphs' masks fall, from the pen and the baseline:
    /// (left, right, top, bottom), x right and y down, `None` with no
    /// mask. A glyph may lie wholly left of its pen (the living sky's
    /// clouds: `left` = -their width).
    #[must_use]
    pub fn ink(&self, text: &[u8]) -> Option<(i32, i32, i32, i32)> {
        let mut pen = 0i32;
        let mut ink: Option<(i32, i32, i32, i32)> = None;
        for (_, g) in self.letters(text) {
            if g.w > 0 && g.h > 0 {
                let x0 = pen + i32::from(g.left);
                let y0 = -i32::from(g.top);
                let b = (x0, x0 + i32::from(g.w), y0, y0 + i32::from(g.h));
                ink = Some(ink.map_or(b, |a| {
                    (a.0.min(b.0), a.1.max(b.1), a.2.min(b.2), a.3.max(b.3))
                }));
            }
            pen += i32::from(g.advance);
        }
        ink
    }
}

/// Where a text run's bytes are in its frame's text store.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextRef {
    start: u16,
    len: u16,
}

/// One drawing command.
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    /// A rectangle set to one colour, alpha included (glass is a
    /// translucent fill): a translucent one is the wallpaper under its
    /// colour, whatever was drawn there before. To darken what is there
    /// (a label's pill over a glass key), [`Frame::tint`].
    Fill {
        /// Where.
        r: Rect,
        /// The colour.
        color: Argb,
    },
    /// A rectangle whose colour goes from `left` (first column) to `right`
    /// (last), alpha included: the glass panels' tint.
    HGradient {
        /// Where.
        r: Rect,
        /// First column's colour.
        left: Argb,
        /// Last column's colour.
        right: Argb,
    },
    /// A rectangle tinted by one colour over what's there (alpha
    /// included): a label's pill over a glass key, the shade under a
    /// sheet. Where [`Cmd::Fill`] sets its pixels (the wallpaper under a
    /// translucent one), this blends with whatever was drawn before it
    /// (R487: Classic's pressed icon showed the wallpaper through its key).
    Tint {
        /// Where.
        r: Rect,
        /// The colour.
        color: Argb,
    },
    /// What lies under everything (the window's floor, or the wallpaper),
    /// `dim` over it, laid over what's there: not at all at the rectangle's
    /// inner edge, [`fade_alpha`] more each row out from it. A list's cut
    /// edge fades into the page with it instead of ending on a hard line
    /// (2026-12-16). One slope whatever the height, so a fade grows out of
    /// nothing as the list starts to move.
    Fade {
        /// Where ([`FADE_H`] rows at most).
        r: Rect,
        /// The see-through fill the page has under the list (0: none).
        dim: Argb,
        /// The list's top edge: the strongest row is the first, else the
        /// last.
        up: bool,
    },
    /// A one-pixel frame just inside a rectangle, drawn over what's there:
    /// panel edges, the focus ring.
    Outline {
        /// The rectangle.
        r: Rect,
        /// The colour.
        color: Argb,
    },
    /// An image drawn over what's there.
    Image {
        /// Left edge.
        x: u16,
        /// Top edge.
        y: u16,
        /// The image.
        img: &'static Image,
    },
    /// A picture from the RAM store ([`pics::Pics`]) drawn over what's
    /// there: one decoded at run time (an icon at its size), named by its
    /// handle. A renderer without the store, or a stale handle, draws
    /// nothing.
    Pic {
        /// Left edge.
        x: u16,
        /// Top edge: above the top (negative), the picture's rows there
        /// are cut (a picture scrolled partly off).
        y: i16,
        /// The picture.
        pic: pics::Pic,
    },
    /// A coverage picture from the RAM store drawn in one colour (ink on
    /// a sheet): each of its words holds eight pixels' coverage, four bits
    /// a pixel, the first pixel in the high half of the first byte (the 2D
    /// engine's 4 bpp coverage source, measured on the X51v, 2700g.md B1).
    /// `pic.w` words a row: `8 * pic.w` pixels wide, `pic.h` tall. An
    /// eighth of a 32-bit picture's bytes for the same pixels: a sheet of
    /// ink is 79 KB a colour, where the 32-bit one was 351 KB for half a
    /// sheet and filled the engine's image cache.
    Cover {
        /// Left edge.
        x: u16,
        /// Top edge (negative: its rows above the top are cut).
        y: i16,
        /// The picture: its words the coverage.
        pic: pics::Pic,
        /// The colour drawn through it (its alpha unused: the coverage
        /// is the alpha).
        color: Argb,
    },
    /// An opaque picture at 16 bits from the RAM store, over what's there:
    /// RGB565, two pixels a word, the first in the word's low half (its
    /// first two bytes in memory). `pic.w` words a row: `2 * pic.w` pixels
    /// wide, `pic.h` tall. Half a 32-bit picture's bytes in the store, the
    /// upload and the 2D engine's picture cache, at the screen's own depth
    /// (ADR-0034 C2: opaque pictures at 16 bits). A program's map is one: at
    /// 32 bits it was 602 KB, past the engine's 384 KiB cache, and never
    /// drawn (2026-11-23).
    Pic16 {
        /// Left edge.
        x: u16,
        /// Top edge (negative: its rows above the top are cut).
        y: i16,
        /// The picture: its words the pixel pairs.
        pic: pics::Pic,
    },
    /// What this frame does with the renderer's two layers (a zoom between
    /// views: calendar-rule0.md, the pick D of 2026-11-23). A renderer
    /// without layers ignores it and draws the frame's other commands,
    /// which hold the arriving view whole: the change is then made at
    /// once, never wrong.
    Layers {
        /// What to do.
        op: LayerOp,
    },
    /// A run of text.
    Text {
        /// The pen's starting position.
        x: u16,
        /// The baseline.
        baseline: u16,
        /// The font.
        font: &'static Font,
        /// The colour (its alpha scales the glyphs' coverage).
        color: Argb,
        /// The bytes, in the frame's text store.
        text: TextRef,
    },
    /// Every later command is drawn only inside `r` (until the next
    /// `Clip`; [`NO_CLIP`] ends it): a list moved by the pixel inside its
    /// viewport. Draws nothing itself; renderers read it through
    /// [`Frame::cmds_clipped`].
    Clip {
        /// Where later commands may draw.
        r: Rect,
    },
    /// A [`Cmd::Clip`] round a list that moves (R414,
    /// `docs/design/list-3d-compose.md`): every later command until the
    /// next `Clip` is drawn only inside `r`, as a clip's, and is the list's
    /// content, drawn `offset` px up from its own place (content row `y`
    /// is screen row `y - offset` of the window's top `r.y`: content row
    /// `screen_y - r.y + offset`). A renderer that composes the window
    /// another way (the 3D core over a ring of the content drawn once)
    /// takes it from here; any other draws it as the clip it is, the same
    /// pixels.
    Moving {
        /// The list's window.
        r: Rect,
        /// How far up the content is drawn (px; negative: pulled down).
        offset: i32,
    },
    /// A panel drawn from pre-rendered art ([`PanelArt`]): one command, the
    /// renderer draws it as the fills and images [`panel_cmds`] gives (a
    /// glass box of any size with rounded corners and a shaded body, no
    /// pixel computed per frame).
    Panel {
        /// Where: the part on the screen.
        r: Rect,
        /// Its art.
        art: &'static PanelArt,
        /// Rows of the panel above `r`, off the screen's top (a tall card
        /// of a scrolled list, R540): the panel is `r.h + cut` rows tall,
        /// its shading, rims and glass where they would be, only `r` drawn.
        /// 0 for a whole panel.
        cut: u16,
        /// Columns of the panel left of `r`, off the screen's side (a page
        /// slid partly away, R811), as `cut` is for its top.
        left: u16,
    },
}

/// A frame's use of the renderer's two layers ([`Cmd::Layers`]): layer A
/// holds the screen as it was when the arriving view was drawn, layer B
/// that view, both screen pictures (whole, at the screen's depth).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LayerOp {
    /// The frame is drawn into layer B, in `of` parts on as many frames
    /// (part k the screen's k-th band of rows, top first: each inside the
    /// frame budget where a whole view's draw is not; Calendar's zoom in
    /// two, an app's window opening in four, R395), starting from the
    /// picture on screen and drawing only where part 0's frame differs from
    /// it; the picture on screen is kept in layer A; nothing is shown (the
    /// screen stays as it was).
    Capture {
        /// 0, then 1, up to `of - 1`.
        part: u8,
        /// How many parts (2 or more).
        of: u8,
    },
    /// The frame shows one layer whole and the other's content area
    /// (`from`) scaled into `card` (copied as it is when the two are the
    /// same size: an app's window opening, R395); nothing else of the
    /// frame is drawn.
    /// `arriving_in_card`: B in the card over A (zooming in), else A in the
    /// card over B (zooming out).
    Show {
        /// Where the card is on screen.
        card: Rect,
        /// The part of the card's layer scaled into it.
        from: Rect,
        /// B in the card (else A).
        arriving_in_card: bool,
        /// The screen's top rows of the card's layer shown in place as
        /// well, unscaled (an opening app's title bar: R395); 0 for none.
        /// Rows, not a rectangle: the band is always the top's, and a
        /// rectangle here grew every command slot of every frame by 8
        /// bytes (2 KiB of zeroed RAM a frame).
        band: u8,
    },
    /// Layer B shown whole: the frame captured becomes the screen's (the
    /// zoom's end), and drawing goes on from it with nothing drawn again.
    Land,
    /// An app opening or closing in depth ([`depth`], the pick of
    /// 2026-12-05): the arriving layer B comes forward from 106% as it
    /// fades in over layer A sinking back to 94% and dimming; `p` of 255
    /// of the way ([`depth::progress`]). `back`: the same backwards (A
    /// goes forward to 106% and fades out over B rising from 94%). Nothing
    /// else of the frame is drawn; [`Self::Land`] ends it.
    Depth {
        /// How far, 0 ..= 255.
        p: u8,
        /// Closing: B rises under A leaving.
        back: bool,
    },
}

impl LayerOp {
    /// A show's band (`Show::band`, rows from the top) as a rectangle
    /// `w` wide (empty for 0).
    #[must_use]
    pub const fn band_rect(rows: u8, w: u16) -> Rect {
        Rect::new(0, 0, if rows == 0 { 0 } else { w }, rows as u16)
    }
}

/// A panel's pre-rendered art (made offline, e.g.
/// `tools/shell-assets/panel_art.py`): the body's colour from its top row
/// to its bottom, the straight rim's rows and columns, the four corners as
/// images (the rim and the body's rounded ends in them).
#[derive(Debug)]
pub struct PanelArt {
    /// The corners' size (px), each `radius` square.
    pub radius: u16,
    /// The body's colour from top to bottom (stretched to the panel's
    /// height, a row each).
    pub rows: &'static [Argb; 64],
    /// The top and bottom rim rows (over the body, between the corners).
    pub top: [Argb; 2],
    /// See [`Self::top`].
    pub bottom: [Argb; 2],
    /// The side rim's colour (one column each side, between the corners).
    pub side: Argb,
    /// The corners: top left, top right, bottom left, bottom right.
    pub corners: [&'static Image; 4],
    /// Aero glass (the sign-off of 2026-12-04, SPB-7b): the body's clears
    /// read the wallpaper blurred ([`frost`]) where a renderer holds it,
    /// the sharp wallpaper where it doesn't.
    pub frost: bool,
    /// The user's glass settings applied as the panel is drawn (R560: its
    /// transparency and tint; [`Xf::NONE`] for the art as made).
    pub xf: Xf,
}

/// A glass panel's colours as the user set them (R560), applied as each
/// colour is drawn: the alpha scaled by the transparency (`level` 0-100,
/// 50 the art's own: half to one and a half times it, clamped opaque),
/// then the colour moved `share` (0-255) of the way toward `toward` (the
/// tint, the look's band end).
///
/// Iterate, don't imitate (rule 0): Windows 7 recoloured its glass with a
/// pixel shader every frame; our first darkness setting (O3b) made every
/// level's pixels once, 205 KB for ten levels and one tint. Ours keeps
/// the approved pixels alone and a transform of a few bytes on each
/// panel's art: the fills' few colours are transformed as they are drawn,
/// the corners' 144 pixels once when a renderer first draws them at a
/// setting (kept by the art's place, so a setting never shows another's
/// pixels), and any tint and transparency cost no memory more.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Xf {
    /// The transparency level, 0-100 (50: the art's alpha).
    pub level: u8,
    /// The share of the way toward [`Self::toward`], 0-255.
    pub share: u8,
    /// The tint's colour (RGB).
    pub toward: u32,
}

impl Xf {
    /// The art as made.
    pub const NONE: Self = Self {
        level: 50,
        share: 0,
        toward: 0,
    };

    /// Whether this changes nothing.
    #[must_use]
    pub const fn is_none(self) -> bool {
        self.level == 50 && self.share == 0
    }

    /// `c` as the setting draws it; a clear pixel stays clear.
    #[must_use]
    #[inline]
    pub fn apply(self, c: Argb) -> Argb {
        let a = c >> 24;
        if a == 0 || self.is_none() {
            return c;
        }
        let lv = if self.level > 100 { 100 } else { self.level };
        let k = lv as u32 + 50;
        let a = if a * k / 100 > 255 { 255 } else { a * k / 100 };
        let s = self.share as u32;
        let ch = |shift: u32| {
            let v = (c >> shift) & 0xFF;
            let t = (self.toward >> shift) & 0xFF;
            ((v * (255 - s) + t * s + 127) / 255) << shift
        };
        a << 24 | ch(16) | ch(8) | ch(0)
    }
}

/// `c` through the contrast dial's map `m` (each colour channel; the
/// alpha kept, so a clear pixel stays clear): [`Frame::set_dial`].
#[must_use]
#[inline]
pub fn dialed(c: Argb, m: Option<&[u8; 256]>) -> Argb {
    match m {
        Some(m) if c >> 24 != 0 => {
            (c & 0xFF00_0000)
                | u32::from(m[(c >> 16 & 0xFF) as usize]) << 16
                | u32::from(m[(c >> 8 & 0xFF) as usize]) << 8
                | u32::from(m[(c & 0xFF) as usize])
        }
        _ => c,
    }
}

/// The contrast dial's setting: its step and whether the original curve
/// ([`look::from_default`]).
pub type DialKey = (u8, bool);

/// A renderer's copy of the dial's map, made again only when a frame
/// brings another setting ([`Frame::dial`]).
#[derive(Clone, Copy)]
pub struct DialMap {
    key: Option<DialKey>,
    map: [u8; 256],
}

impl Default for DialMap {
    fn default() -> Self {
        Self::NONE
    }
}

impl DialMap {
    /// No dial: the art as made.
    pub const NONE: Self = Self {
        key: None,
        map: [0; 256],
    };

    /// Follows `key`; `true` when it changed (what was made through the
    /// old map is stale).
    pub fn follow(&mut self, key: Option<DialKey>) -> bool {
        if key == self.key {
            return false;
        }
        self.key = key;
        if let Some((step, original)) = key {
            self.map = look::from_default(step, original);
        }
        true
    }

    /// The map, `None` for no dial.
    #[must_use]
    pub fn map(&self) -> Option<&[u8; 256]> {
        self.key.map(|_| &self.map)
    }
}

/// A panel's clear (fully see-through): see [`panel_cmds`].
pub const CLEAR: Argb = 0;

/// The ground of a sheet of glass `r` in `art`: a [`Cmd::Tint`] of it
/// pushed before the panel says the sheet covers what is up, a card's glass
/// too, and never shows it through ([`on_drawn`]: a key laid on a card
/// does). It stops the corners' width from the sheet's sides, all of it
/// under the panel's own clears, so none of it ever shows: laid under the
/// whole rectangle it stood out past the round corners as a square.
#[must_use]
pub const fn ground(r: Rect, art: &PanelArt) -> Rect {
    let k = art.radius;
    Rect::new(r.x + k, r.y, r.w.saturating_sub(2 * k), r.h)
}

/// Whether `r`, drawn by command `c` of `frame`, lies wholly on the glass
/// of an Aero panel (`PanelArt::frost`) drawn before it, off the panel's
/// corner squares. A see-through fill or gradient writes the backdrop first
/// (ADR-0023 rule 3); on such glass that is the backdrop the glass reads,
/// lit by the streaks, so the streaks run on under a divider or a tile on a
/// glass card as under the card (2026-12-05; R538: `emu-apps` found the
/// plain backdrop under them, a gap in each streak, and the 3D core's
/// moving list, whose lit piece spans the whole panel, 2 to 9 steps of
/// RGB565 from the 2D path's there). One rule for the 2D path and the
/// list's 3D compose (`rp_graphics::compose::lit_pieces`). Whether `r` (of
/// the frame's command `c`) lies wholly on a panel or a fill the frame drew
/// before it: what is under it is then this frame's own drawing, not the
/// backdrop (R705: a chip on the shade, a translucent fill over Today,
/// started from the raw wallpaper and showed it at its edges). With `fills`
/// false, panels only (glass on glass, R705). `false` for a command that
/// isn't the frame's own.
#[must_use]
pub fn on_drawn(frame: &Frame, c: &Cmd, r: Rect, fills: bool) -> bool {
    let mut on = false;
    for (k, clip) in frame.cmds_clipped() {
        if core::ptr::eq(k, c) {
            return on;
        }
        // A sheet's own ground ([`ground`]): it lies on no glass.
        if matches!((k, c), (Cmd::Tint { r: g, .. }, Cmd::Panel { art, .. }) if *g == ground(r, art))
        {
            on = false;
            continue;
        }
        let p = match *k {
            Cmd::Panel {
                r: p, art, left, ..
            } => {
                let in_left = art.radius.saturating_sub(left);
                Rect::new(
                    p.x + in_left,
                    p.y,
                    p.w.saturating_sub(in_left + art.radius),
                    p.h,
                )
            }
            Cmd::Fill { r: p, color } if fills && color != CLEAR => p,
            _ => continue,
        }
        .intersect(&clip);
        if r.x >= p.x && r.right() <= p.right() && r.y >= p.y && r.bottom() <= p.bottom() {
            on = true;
        }
    }
    false
}

/// Whether a fill of `color` shows what is under it: not a clear one (it
/// cuts on purpose), nor one from 0xFD up, solid to the eye (the apps mark
/// the colors both looks share with 0xFD; as tints a page of swatches would
/// cost a blend each for a look nobody can tell).
#[must_use]
pub const fn shows_through(color: Argb) -> bool {
    color >> 24 < 0xFD && color != CLEAR
}

/// `false` for a command that isn't the frame's own (a panel's parts).
#[must_use]
pub fn on_glass(frame: &Frame, c: &Cmd, r: Rect) -> bool {
    let mut on = false;
    for k in frame.cmds() {
        if core::ptr::eq(k, c) {
            return on;
        }
        if let Cmd::Panel {
            r: p,
            art,
            cut,
            left,
        } = *k
            && art.frost
            && p.w + left >= 2 * art.radius + 2
            && p.h + cut >= 2 * art.radius + 2
        {
            let a = i32::from(art.radius);
            // A panel cut by the window's top (R540) has its top corners
            // above it: they count from its true top, `cut` rows up.
            let top = i32::from(p.y) - i32::from(cut);
            let inside =
                r.x >= p.x && r.right() <= p.right() && r.y >= p.y && r.bottom() <= p.bottom();
            // Its corners inside the glass's corner cuts (45 degrees, as the
            // 3D compose's lit pieces have them): across plus down from
            // each of the panel's corners at least the radius (R702: a row's
            // highlight inset 6 px in a card's first or last row is on the
            // glass; the rule had wanted the whole radius on one side).
            let (l, rt) = (
                i32::from(r.x) - i32::from(p.x) + i32::from(left),
                i32::from(p.right()) - i32::from(r.right()),
            );
            let (t, b) = (
                i32::from(r.y) - top,
                i32::from(p.bottom()) - i32::from(r.bottom()),
            );
            let off_corners = l + t >= a && rt + t >= a && l + b >= a && rt + b >= a;
            on |= inside && off_corners && !r.is_empty();
        }
    }
    false
}

/// Where the blurred backdrop under a glass panel ends at a corner of
/// radius `k`: a 45-degree line taking this many pixels off the corner's
/// outermost row, one fewer each row in ([`corner_from`]). One line for
/// both engines, so a corner is the same moving (the 3D core's three quads
/// a panel can only cut it straight) and at rest (the 2D engine's copies).
/// Each had its own until kit 21, and the 2D one's change alone left a
/// corner's edge 8 to 10 pixels different as a page stopped (R1172).
/// Fitted to the shell's own corners (`shell/core/src/panel_art.rs`, all of
/// radius 12): 7 takes in no clear pixel, where the backdrop would show
/// outside the curve, and leaves out none past 7 of alpha's 255. (A pixel
/// less, the 3D core's own until then, took in two clear ones a corner.)
#[must_use]
pub const fn corner_line(k: u16) -> u16 {
    (7 * k + 6) / 12
}

/// The first pixel in from the side that has the blurred backdrop, on row
/// `row` in from the top or bottom of a corner of radius `k`
/// ([`corner_line`]).
#[must_use]
pub const fn corner_from(k: u16, row: u16) -> u16 {
    corner_line(k).saturating_sub(row + 1)
}

/// Panel `r` in `art` as fills and images, each passed to `emit`: first
/// the body's area (all but the corners) cleared, as fills of
/// [`CLEAR`]; then the body row by row (rows of one colour joined), the
/// rim's rows and columns, the corners. Nothing for a panel smaller than
/// its corners.
///
/// A renderer may take the clears as "the wallpaper here" and the fills
/// after them as blends over it: the 2D engine copies the wallpaper once
/// for the panel, not under every row (R176: a row's fill was a copy and a
/// blend, ~120 engine operations a panel). The pixels are the same.
pub fn panel_cmds(r: Rect, art: &PanelArt, cut: u16, left: u16, mut emit: impl FnMut(Cmd)) {
    let k = art.radius;
    // The whole panel's columns, as if the screen went on `left` of it
    // (`side` brings each piece back onto it).
    let r = Rect::new(r.x, r.y, r.w.saturating_add(left), r.h);
    // The whole panel's height; its rows `cut..` are `r`'s.
    let vh = r.h.saturating_add(cut);
    if r.w < 2 * k + 2 || vh < 2 * k + 2 {
        return;
    }
    // A piece at the panel's row `vy`, `h` rows, cut where it lies above
    // `r` (nothing if all of it does).
    let mut put = |x: u16, vy: u16, w: u16, h: u16, color: Argb| {
        let (from, to) = (vy.max(cut), vy + h);
        let x0 = x.max(r.x + left);
        let w = (x + w).saturating_sub(x0);
        if to > from && w > 0 {
            emit(Cmd::Fill {
                r: Rect::new(x0 - left, r.y + (from - cut), w, to - from),
                color: art.xf.apply(color),
            });
        }
    };
    put(r.x + k, 0, r.w - 2 * k, k, CLEAR);
    put(r.x, k, r.w, vh - 2 * k, CLEAR);
    put(r.x + k, vh - k, r.w - 2 * k, k, CLEAR);
    // The corners' bands take the art's first and last `radius` rows as
    // they are (the corner pictures are painted with those very rows, so
    // a corner never differs from the body beside it: 2026-11-14, a
    // corner in one flat colour stood out as a square on glass with a
    // real gradient); the rows between stretch over the middle.
    let row = |y: u16| {
        let i = if y < k {
            u32::from(y)
        } else if y >= vh - k {
            63 - u32::from(vh - 1 - y)
        } else {
            let span = u32::from(vh - 2 * k).saturating_sub(1).max(1);
            let rows = 63 - 2 * u32::from(k);
            u32::from(k) + (u32::from(y - k) * rows * 2 / span).div_ceil(2)
        };
        art.rows[(i as usize).min(63)]
    };
    // The body: between the corners across the top and bottom bands, the
    // whole width (less the side rims) between them; a fill for each run
    // of rows of one colour (from the first row on the screen).
    let mut y = cut;
    while y < vh {
        let band = y < k || y >= vh - k;
        let rim = match y {
            0 | 1 => Some(art.top[usize::from(y)]),
            _ if y >= vh - 2 => Some(art.bottom[usize::from(y - (vh - 2))]),
            _ => None,
        };
        let color = rim.unwrap_or_else(|| row(y));
        let mut n = 1;
        while rim.is_none()
            && y + n < vh
            && (y + n < k || y + n >= vh - k) == band
            && y + n < vh - 2
            && row(y + n) == color
        {
            n += 1;
        }
        let (x, w) = if band {
            (r.x + k, r.w - 2 * k)
        } else {
            (r.x + 1, r.w - 2)
        };
        put(x, y, w, n, color);
        y += n;
    }
    // The side rims, between the corners.
    for x in [r.x, r.x + r.w - 1] {
        put(x, k, 1, vh - 2 * k, art.side);
    }
    // The corners; a cut panel's top two are off the screen's top (in a
    // list, under the window's top edge) and not drawn.
    let bottom = r.y + r.h - k;
    for (i, &(x, y)) in [
        (r.x, r.y),
        (r.x + r.w - k, r.y),
        (r.x, bottom),
        (r.x + r.w - k, bottom),
    ]
    .iter()
    .enumerate()
    {
        if i < 2 && cut > 0 || x + k <= r.x + left {
            continue;
        }
        emit(Cmd::Image {
            // (partly left of the screen: signed, as a slid picture's)
            x: x.wrapping_sub(left),
            y,
            img: art.corners[i],
        });
    }
}

/// A clip that clips nothing (`Cmd::Clip`'s end).
pub const NO_CLIP: Rect = Rect::new(0, 0, u16::MAX, u16::MAX);

/// A picture `w` by `h` at `x`, which may be left of the screen (a page
/// slid partly away, R811: its columns there are cut; signed, as a
/// picture's top is): the part on it.
#[must_use]
pub fn across(x: u16, y: u16, w: u16, h: u16) -> Rect {
    let cut = x.cast_signed().min(0).unsigned_abs();
    Rect::new(
        x.cast_signed().max(0).cast_unsigned(),
        y,
        w.saturating_sub(cut),
        h,
    )
}

/// The most rows a [`Cmd::Fade`] has: the page whole at its outer row.
pub const FADE_H: u16 = 32;

/// How much of the page a [`Cmd::Fade`] shows `k` rows out from its inner
/// edge (0-255, at the row's middle: what the 3D core gives a quad whose
/// far corners carry `h / FADE_H` of 255).
#[must_use]
pub const fn fade_alpha(k: u16) -> u32 {
    let a = (2 * k as u32 + 1) * 255 / (2 * FADE_H as u32);
    if a > 255 { 255 } else { a }
}

impl Cmd {
    /// The same `dx` columns along, the part of it left of the screen cut.
    fn along(self, dx: i32) -> Self {
        // A rectangle's part on the screen, and how much of it isn't.
        let rect = |r: Rect| {
            let x = i32::from(r.x) + dx;
            let cut = (-x).clamp(0, i32::from(r.w)) as u16;
            (Rect::new(x.max(0) as u16, r.y, r.w - cut, r.h), cut)
        };
        let at = |x: u16| x.wrapping_add(dx as u16);
        let mut c = self;
        match &mut c {
            Self::Fill { r, .. }
            | Self::HGradient { r, .. }
            | Self::Fade { r, .. }
            | Self::Tint { r, .. }
            | Self::Outline { r, .. } => *r = rect(*r).0,
            Self::Panel { r, left, .. } => {
                let (to, cut) = rect(*r);
                (*r, *left) = (to, *left + cut);
                if to.w == 0 {
                    // all of it off the screen
                    return Self::Tint {
                        r: Rect::new(0, 0, 0, 0),
                        color: 0,
                    };
                }
            }
            Self::Image { x, .. }
            | Self::Pic { x, .. }
            | Self::Cover { x, .. }
            | Self::Pic16 { x, .. }
            | Self::Text { x, .. } => *x = at(*x),
            Self::Clip { .. } | Self::Moving { .. } | Self::Layers { .. } => {}
        }
        c
    }

    /// The pixels the command may touch: a renderer skips it for a dirty
    /// rectangle it doesn't meet. Text is bounded by its font's line.
    #[must_use]
    pub fn bounds(&self, frame: &Frame) -> Rect {
        match *self {
            Cmd::Fill { r, .. }
            | Cmd::HGradient { r, .. }
            | Cmd::Fade { r, .. }
            | Cmd::Tint { r, .. }
            | Cmd::Outline { r, .. }
            | Cmd::Panel { r, .. } => r,
            Cmd::Clip { .. } | Cmd::Moving { .. } => Rect::new(0, 0, 0, 0),
            // What it changes on screen: nothing while captured (the
            // damage is the frame's other commands'), the card when shown;
            // landed, the screen is the frame's own list's picture, so
            // nothing a later list differs from (the shell's difference drew
            // the whole screen again when it left the list).
            Cmd::Layers { op } => match op {
                LayerOp::Capture { .. } | LayerOp::Land => Rect::new(0, 0, 0, 0),
                LayerOp::Depth { .. } => depth::SCREEN,
                LayerOp::Show { card, band, .. } => {
                    if band == 0 {
                        card
                    } else {
                        card.union(&LayerOp::band_rect(band, card.right()))
                    }
                }
            },
            Cmd::Image { x, y, img } => across(x, y, img.w, img.h),
            Cmd::Pic { x, y, pic } => {
                let cut = y.min(0).unsigned_abs();
                across(
                    x,
                    y.max(0).cast_unsigned(),
                    pic.w,
                    pic.h.saturating_sub(cut),
                )
            }
            Cmd::Cover { x, y, pic, .. } => {
                let cut = y.min(0).unsigned_abs();
                across(
                    x,
                    y.max(0).cast_unsigned(),
                    pic.w.saturating_mul(8),
                    pic.h.saturating_sub(cut),
                )
            }
            Cmd::Pic16 { x, y, pic } => {
                let cut = y.min(0).unsigned_abs();
                across(
                    x,
                    y.max(0).cast_unsigned(),
                    pic.w.saturating_mul(2),
                    pic.h.saturating_sub(cut),
                )
            }
            // The line box and where the glyphs' masks fall (a cloud of the
            // living sky lies wholly left of its pen: bounded by its line
            // box alone, it was skipped once its pen passed the sky's right
            // edge and vanished there, the run of 2026-11-01), with a
            // margin.
            Cmd::Text {
                x,
                baseline,
                font,
                text,
                ..
            } => {
                let t = frame.text_of(text);
                let (x, b) = (i32::from(x.cast_signed()), i32::from(baseline));
                let (mut x0, mut x1) = (x, x + i32::from(font.width(t)));
                let (mut y0, mut y1) = (
                    b - i32::from(font.ascent),
                    b - i32::from(font.ascent) + i32::from(font.line),
                );
                if let Some((l, r, top, bottom)) = font.ink(t) {
                    (x0, x1) = (x0.min(x + l), x1.max(x + r));
                    (y0, y1) = (y0.min(b + top), y1.max(b + bottom));
                }
                let m = i32::from(TEXT_MARGIN);
                let (x0, y0) = ((x0 - m).max(0), (y0 - m).max(0));
                let (x1, y1) = ((x1 + m).clamp(x0, 0xFFFF), (y1 + m).clamp(y0, 0xFFFF));
                Rect::new(x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16)
            }
        }
    }
}

/// How far a text run's bounds reach past its line box.
const TEXT_MARGIN: u16 = 4;

/// The tallest ink a word's glow is drawn under (px). A display numeral's
/// strokes (Weather's 72°: 6 px and more) read on the glass by themselves,
/// and its glow, its ink box, read as a dark box behind it (R733, the
/// photo on kit os-0020); Windows 7 glowed captions, never its gadgets'
/// big numerals. The contrast test holds every word over every wallpaper
/// either way.
pub const GLOW_MAX_INK: i32 = 32;

/// The widest glyph that glows (px): a glowing font's letters are no
/// taller than [`GLOW_MAX_INK`], and none of them is twice as wide; a
/// wider one draws without its glow ([`Glyph::glow_row`] refuses it).
pub const GLOW_MAX_W: usize = 64;

/// The widest glow mask row ([`Glyph::glow_row`]): a caller's buffer.
pub const GLOW_ROW_MAX: usize = GLOW_MAX_W + 2 * GLOW_PAD as usize;

/// The glow's shape (R722; kit os-0021: the shadow): where each of a
/// glyph's faint copies goes, from the glyph's own place, and its weight
/// (255 beside the stroke): a Gaussian of sigma 1.2 px out to 3 px (`d^2
/// <= 10`), made offline, so the shadow is darkest against the strokes
/// and fades smoothly to nothing, the letters' shape kept.
pub const GLOW_RING: [(i8, i8, u8); 36] = [
    (-1, 0, 255),
    (0, -1, 255),
    (0, 1, 255),
    (1, 0, 255),
    (-1, -1, 180),
    (-1, 1, 180),
    (1, -1, 180),
    (1, 1, 180),
    (-2, 0, 90),
    (0, -2, 90),
    (0, 2, 90),
    (2, 0, 90),
    (-2, -1, 64),
    (-2, 1, 64),
    (-1, -2, 64),
    (-1, 2, 64),
    (1, -2, 64),
    (1, 2, 64),
    (2, -1, 64),
    (2, 1, 64),
    (-2, -2, 22),
    (-2, 2, 22),
    (2, -2, 22),
    (2, 2, 22),
    (-3, 0, 16),
    (0, -3, 16),
    (0, 3, 16),
    (3, 0, 16),
    (-3, -1, 11),
    (-3, 1, 11),
    (-1, -3, 11),
    (-1, 3, 11),
    (1, -3, 11),
    (1, 3, 11),
    (3, -1, 11),
    (3, 1, 11),
];

/// Aero's glow under a word drawn in a glowing font ([`Font::glows`]): the
/// colour of each glyph's glow mask ([`Glyph::glow_row`], drawn at the
/// glyph's place less [`GLOW_PAD`], before the word): black under a light
/// word, white under a dark one; `None` when the word has no glow. The glow
/// is the word's own glyphs, so it hugs every letter: the first build drew
/// rectangles round the ink box (three feathered bands), and on the X51v
/// every label read as a dark box on its glass (kit os-0021, the photo,
/// R722). Windows 7's caption glow (DrawThemeTextEx) is likewise shaped by
/// its letters. Both renderers draw the strokes before the word, so the
/// shell's contrast test draws exactly what the screen shows.
#[must_use]
pub fn glow_ring(font: &Font, color: Argb, text: &[u8]) -> Option<Argb> {
    if !font.glows || color >> 24 == 0 {
        return None;
    }
    let (_, _, top, bot) = font.ink(text)?;
    if bot - top > GLOW_MAX_INK {
        return None;
    }
    Some(if glows_dark(color) {
        0xFF00_0000
    } else {
        0xFFFF_FFFF
    })
}

/// Whether a word in `color` glows black (a light word) rather than white
/// ([`glow_ring`]): its lightness, Rec. 601's weights in eighths, half or
/// over.
#[must_use]
pub const fn glows_dark(color: Argb) -> bool {
    (2 * (color >> 16 & 0xFF) + 5 * (color >> 8 & 0xFF) + (color & 0xFF)) / 8 >= 0x80
}

/// A coverage to the nearest of 16 steps (`n * 17`): how the 2700G keeps
/// an opaque word's glyphs and its glow (4 bpp coverage through a solid
/// colour, R914), and so how every renderer draws them, alike.
#[must_use]
pub const fn step16(c: u8) -> u8 {
    let n = (c as u16 + 8) / 17;
    (if n > 15 { 15 } else { n }) as u8 * 17
}

/// Whether a word in `color` is drawn from colorless masks: those whose
/// alpha is one of the engine's sixteen steps, and which. Every such word
/// of a font shares one set of letters a step, whatever its color, so a
/// line that fades by these steps makes no letter again (R1062).
#[must_use]
pub const fn mask_step(color: Argb) -> Option<u8> {
    let a = (color >> 24) as u8;
    if a > 0 && a.is_multiple_of(17) {
        Some(a / 17)
    } else {
        None
    }
}

/// Coverage `c` of a word at step `n` of fifteen ([`mask_step`]), itself in
/// the engine's sixteen steps ([`step16`] at 15).
#[must_use]
pub const fn step_at(c: u8, n: u8) -> u8 {
    ((c as u16 * n as u16 + 127) / 255) as u8 * 17
}

/// How far a glyph's glow reaches past its box, every side.
pub const GLOW_PAD: u8 = 3;

/// One full-weight copy's alpha in a glow mask ([`Glyph::glow_row`], the
/// [`GLOW_RING`]'s weights scale it): the lowest that keeps every word at
/// WCAG AA over any wallpaper against the pixels touching its strokes
/// (the shell's test of all 798).
pub const GLOW_STROKE: u32 = 0x48;

/// Commands a frame holds: the busiest frame the shell's tests draw (with a
/// picture in every slot, as on the X51v) is 168 commands (Hourly scrolled
/// with the menu open, every hour's chance of rain shown), a quarter spare
/// (rp-shell's test holds it). It was 256 while Hourly's line was 49 pieces
/// on the 2D path (209 commands); at 160, Hourly drawn on screen 0 (185)
/// lost its scroll bar, tabs and softkeys without a word (emu-today,
/// 2026-10-31). The line is one picture since option C's step 6. Back to
/// 256 on 2026-11-01: the light look's glass fades at its edges (five
/// pieces a panel, the ask), its busiest frame ~181, a quarter spare.
pub const MAX_CMDS: usize = 256;
/// Bytes of text a frame holds.
pub const MAX_TEXT: usize = 1024;
/// Dirty rectangles a frame keeps apart; more merge into their union.
pub const MAX_DIRTY: usize = 8;

// The `audit` feature: who pushed each command, by frame.
#[cfg(feature = "audit")]
std::thread_local! {
    static AUDIT_OFF: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    /// Who pushed each command of a frame carried over the apps' wall, for
    /// the frame they are put on next ([`Frame::audit_lend`]).
    static AUDIT_LENT: core::cell::RefCell<
        std::collections::VecDeque<&'static core::panic::Location<'static>>,
    > = const { core::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// Lets this thread's frames hold translucent fills over drawn things: for
/// a renderer test of the fill's own contract (the wallpaper under its
/// colour), never an app's. Nothing without the `audit` feature, which the
/// workspace's test run turns on for every crate that shares rp-draw.
pub fn audit_allow_fills() {
    #[cfg(feature = "audit")]
    AUDIT_OFF.with(|c| c.set(true));
}

/// The `audit` feature (PC only, never the device's: on in the apps' and
/// the shell's tests): each frame dropped fails where it holds a translucent fill over something drawn
/// ([`Frame::fill_over_drawn`]), so one workspace test run lists the class.
#[cfg(feature = "audit")]
impl Drop for Frame {
    fn drop(&mut self) {
        if AUDIT_OFF.with(core::cell::Cell::get) {
            return;
        }
        if let Some((i, k, r, under)) = self.fill_over_drawn_at() {
            let at = |i: usize| {
                self.by
                    .get(i)
                    .map(|l| std::format!("{l}"))
                    .unwrap_or_default()
            };
            let (by, drew) = (at(i), at(k));
            // the class is the apps' and the shell's drawing: a driver's
            // test of the renderer's own rules (synthetic scenes) is not it,
            // nor a frame whose pushes went unrecorded
            let ours = by.starts_with("apps") || by.starts_with("shell");
            if !ours {
                return;
            }
            // A test drawing one fails (the apps' and the shell's tests turn
            // the feature on); a frame dropped while a test already fails
            // only says so.
            // RP_FILL_AUDIT_LIST lists every one a run meets (a sweep
            // fixing the class at once) where a test stops at the first
            if std::thread::panicking() || std::env::var_os("RP_FILL_AUDIT_LIST").is_some() {
                let c = self.cmds[i];
                std::eprintln!("FILL-AUDIT {by} {r:?} over {under:?} ({drew}): {c:?}");
            } else {
                panic!(
                    "FILL-AUDIT {by}: a translucent fill {r:?} over {under:?} ({drew}) shows the wallpaper through it: lay it over with Cmd::Tint (R755)"
                );
            }
        }
    }
}

/// [`Frame`]'s callers of each push: the `audit` feature's, nothing without it.
#[cfg(feature = "audit")]
type Callers = std::vec::Vec<&'static core::panic::Location<'static>>;
#[cfg(not(feature = "audit"))]
type Callers = ();
#[cfg(feature = "audit")]
const NO_CALLERS: Callers = std::vec::Vec::new();
#[cfg(not(feature = "audit"))]
const NO_CALLERS: Callers = ();

/// One frame: what changed on screen, and the whole scene to draw there.
pub struct Frame {
    cmds: [Option<Cmd>; MAX_CMDS],
    /// Who pushed each command (the `audit` feature's test runs): kept in
    /// the frame, so it moves with the commands. A table by the frame's
    /// address lost it when a drawn frame moved, and a later frame at that
    /// address read another frame's callers (a fill blamed on the wrong
    /// line, only when two tests' boxes met at one address).
    by: Callers,
    n: usize,
    text: [u8; MAX_TEXT],
    tn: usize,
    dirty: [Rect; MAX_DIRTY],
    dn: usize,
    overflowed: bool,
    /// What is under everything instead of the wallpaper ([`Self::set_floor`]).
    floor: Option<(Rect, Argb, Argb)>,
    /// The floor is the renderer's backdrop picture ([`Self::set_floor_picture`]).
    floor_picture: bool,
    /// The glass streaks' strength, the look's ([`Self::set_streak_look`]).
    streak_look: frost::Streaks,
    /// Counts up as its commands change other than by a push
    /// ([`Self::stamp`]); 0 until it is first cleared.
    epoch: u32,
    /// The contrast dial's setting for the glass panels' art
    /// ([`Self::set_dial`]).
    dial: Option<DialKey>,
    /// Where what hides the page begins ([`Self::hide_below`]).
    foot: u16,
}

impl Default for Frame {
    fn default() -> Self {
        Self::new()
    }
}

impl Frame {
    /// An empty frame.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cmds: [None; MAX_CMDS],
            by: NO_CALLERS,
            n: 0,
            text: [0; MAX_TEXT],
            tn: 0,
            dirty: [Rect::new(0, 0, 0, 0); MAX_DIRTY],
            dn: 0,
            overflowed: false,
            floor: None,
            floor_picture: false,
            streak_look: frost::Streaks::DARK,
            epoch: 0,
            dial: None,
            foot: u16::MAX,
        }
    }

    /// [`Frame::new`] made straight into `slot` (the image's, in `.bss`),
    /// a field at a time: at 256 commands a frame is 5 KB, and made on the
    /// stack and moved it took a 5,136-byte frame (`cargo xtask stacks`,
    /// P6).
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Frame {
            cmds: @each None,
            by: NO_CALLERS,
            n: 0,
            text: @each 0,
            tn: 0,
            dirty: @each Rect::new(0, 0, 0, 0),
            dn: 0,
            overflowed: false,
            floor: None,
            floor_picture: false,
            streak_look: frost::Streaks::DARK,
            epoch: 0,
            dial: None,
            foot: u16::MAX,
        })
    }

    /// What the commands are, for work kept from one reading of them to the
    /// next: while two stamps of a frame are equal, so are its commands.
    /// `None` for a frame never cleared (a test's, made and read once).
    #[must_use]
    pub fn stamp(&self) -> Option<(usize, u32, usize)> {
        (self.epoch != 0).then_some((core::ptr::from_ref(self).addr(), self.epoch, self.n))
    }

    const fn changed(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Every colour the frame's commands draw with passed through `f`
    /// (pictures and the text they hold keep theirs): the look's switch
    /// (light and dark) done once for every screen, after it is drawn.
    /// `f` is told whether the colour is text's (text may need more
    /// contrast than a fill).
    pub fn map_colors(&mut self, f: impl Fn(Argb, bool) -> Argb) {
        self.map_colors_from(0, f);
    }

    /// The commands pushed so far (a mark for [`Self::map_colors_from`]).
    #[must_use]
    pub fn len(&self) -> usize {
        self.n
    }

    /// Whether nothing is pushed yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// The words and marks from command `start` that lie on a panel `lit`
    /// picks, their colors passed through `keep` (R1147): such a panel is
    /// one color in every look, so a word made for it stays as made while
    /// the look's pass ([`Self::map_colors_from`]) turns the others. A word
    /// on something laid over the panel since (a sheet, a menu) isn't on
    /// it; one on a mark kept with it (a badge) is. Only the lit panels are
    /// followed, a few a screen.
    pub fn keep_on(
        &mut self,
        start: usize,
        lit: impl Fn(&PanelArt) -> bool,
        keep: impl Fn(Argb) -> Argb,
    ) {
        for p in start..self.n {
            let Some(Cmd::Panel { r: on, art, .. }) = self.cmds[p] else {
                continue;
            };
            if !lit(art) {
                continue;
            }
            for i in p + 1..self.n {
                let Some(c) = self.cmds[i] else { continue };
                if !matches!(
                    c,
                    Cmd::Text { .. } | Cmd::Cover { .. } | Cmd::Fill { .. } | Cmd::Tint { .. }
                ) {
                    continue;
                }
                let b = c.bounds(self);
                let (x, y) = (b.x + b.w / 2, b.y + b.h / 2);
                let has = |r: Rect| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
                // (a fill as large as the key is a cover, not a mark on it;
                // a word's font may well be as tall as its key)
                let cover = !matches!(c, Cmd::Text { .. }) && (b.w > on.w || b.h >= on.h);
                if !has(on) || cover {
                    continue;
                }
                let covered = self.cmds[p + 1..i].iter().flatten().any(|k| match *k {
                    Cmd::Panel { r, .. } => has(r),
                    // (a mark kept itself is part of the key: a word on it is
                    // kept with it. Contacts' CARD on the chosen picture's
                    // dark badge turned black alone, 1.2:1)
                    Cmd::Fill { r, color } | Cmd::Tint { r, color } => {
                        color >> 24 >= 0x80 && color != keep(color) && has(r)
                    }
                    // (the keyboard's bed)
                    Cmd::HGradient { r, left, right } => {
                        (left >> 24).min(right >> 24) >= 0x80 && has(r)
                    }
                    _ => false,
                });
                if covered {
                    continue;
                }
                if let Some(
                    Cmd::Text { color, .. }
                    | Cmd::Cover { color, .. }
                    | Cmd::Fill { color, .. }
                    | Cmd::Tint { color, .. },
                ) = &mut self.cmds[i]
                {
                    *color = keep(*color);
                }
            }
        }
        self.changed();
    }

    /// Every word from command `start` drawn with Aero's glow
    /// ([`glow_ring`]): its font swapped for the font's glowing twin
    /// ([`Font::glow`]), where it has one, unless `skip` says (a sky's
    /// glyphs, a word's own shadow). No command added: the list's room and
    /// every word's bounds stay as they were.
    pub fn glow_words(&mut self, start: usize, skip: impl Fn(&Font, Argb) -> bool) {
        self.changed();
        for c in self.cmds.iter_mut().take(self.n).skip(start).flatten() {
            if let Cmd::Text { font, color, .. } = c
                && let Some(twin) = font.glow
                && *color >> 24 >= 0x80
                && !skip(font, *color)
            {
                *font = twin;
            }
        }
    }

    /// The commands that draw only inside one of `under` taken out: what
    /// will be laid over them there covers them whole, and a frame holds
    /// 256.
    pub fn drop_under(&mut self, under: &[Rect]) {
        self.changed();
        let mut n = 0;
        for i in 0..self.n {
            let Some(c) = self.cmds[i] else { continue };
            let b = c.bounds(self);
            let covered = b.w > 0 && under.iter().any(|r| b.intersect(r) == b);
            if !covered {
                self.cmds[n] = Some(c);
                #[cfg(feature = "audit")]
                self.by.swap(n, i);
                n += 1;
            }
        }
        self.cmds[n..self.n].fill(None);
        self.n = n;
    }

    /// Every glowing word from command `start` drawn once more over itself:
    /// its glow twice as strong, for the few words with no glass of their
    /// own under them (a section's name on the wallpaper, R1191). The same
    /// glyphs and glow again, so nothing new is made or kept.
    pub fn glow_twice(&mut self, start: usize) {
        for i in start..self.n {
            if let Some(Some(c @ Cmd::Text { font, .. })) = self.cmds.get(i).copied()
                && font.glows
            {
                self.push(c);
            }
        }
    }

    /// [`Self::map_colors`] for the commands from `start` on (one part of
    /// a frame: a hosted program's, drawn after the rest's pass).
    pub fn map_colors_from(&mut self, start: usize, f: impl Fn(Argb, bool) -> Argb) {
        self.map_colors_in(start..self.n, f);
    }

    /// [`Self::map_colors`] for the commands `run` alone (words that come or
    /// go beside ones that stay).
    pub fn map_colors_in(&mut self, run: core::ops::Range<usize>, f: impl Fn(Argb, bool) -> Argb) {
        self.changed();
        let end = run.end.min(self.n);
        for c in self.cmds.iter_mut().take(end).skip(run.start).flatten() {
            match c {
                Cmd::Fill { color, .. }
                | Cmd::Tint { color, .. }
                | Cmd::Outline { color, .. }
                | Cmd::Fade { dim: color, .. } => {
                    *color = f(*color, false);
                }
                // (A coverage picture is lettering or a mark: it turns as a
                // word does. Left alone, Calendar's marks and Songs' letters
                // stayed white on the light glass; ink on paper, the deck
                // and the radio dial keep theirs by their colour's own mark,
                // `rp_app::kit::keep`.)
                Cmd::Text { color, font, .. } => *color = f(*color, font.first != Font::SHAPES),
                Cmd::Cover { color, .. } => *color = f(*color, true),
                Cmd::HGradient { left, right, .. } => {
                    *left = f(*left, false);
                    *right = f(*right, false);
                }
                Cmd::Image { .. }
                | Cmd::Pic { .. }
                | Cmd::Pic16 { .. }
                | Cmd::Layers { .. }
                | Cmd::Clip { .. }
                | Cmd::Moving { .. }
                | Cmd::Panel { .. } => {}
            }
        }
    }

    /// Empties it for the next frame.
    pub fn clear(&mut self) {
        self.changed();
        self.n = 0;
        self.tn = 0;
        self.dn = 0;
        self.overflowed = false;
        self.floor = None;
        self.floor_picture = false;
        self.streak_look = frost::Streaks::DARK;
        self.foot = u16::MAX;
    }

    /// Nothing wholly below `y` is taken until this is called again
    /// (`None`: all of it is); what held before, to put back. A page drawn
    /// with the keyboard over its foot spent the frame's commands on what
    /// nobody sees, and lost what it drew last (R1140: Radio, Songs,
    /// Contacts, Notes and Calendar).
    pub fn hide_below(&mut self, y: Option<u16>) -> Option<u16> {
        let was = core::mem::replace(&mut self.foot, y.unwrap_or(u16::MAX));
        (was != u16::MAX).then_some(was)
    }

    /// The glass streaks drawn at the light look's strength or the dark
    /// look's (R542): the shell says which with the floor.
    pub fn set_streak_look(&mut self, s: frost::Streaks) {
        self.streak_look = s;
    }

    /// The contrast dial's setting (R629, R630): the glass panels' fills
    /// and corner pictures drawn through its map ([`DialMap`], [`dialed`])
    /// by every renderer, as the shell's pass maps every other colour in
    /// the list (that pass can't reach a panel's art, which is the
    /// renderer's to expand). Two bytes on the frame, the map made once by
    /// each renderer when the setting changes. `None`: the art as made.
    /// Kept until set again.
    pub fn set_dial(&mut self, key: Option<DialKey>) {
        self.dial = key;
    }

    /// The contrast dial's setting ([`Self::set_dial`]).
    #[must_use]
    pub fn dial(&self) -> Option<DialKey> {
        self.dial
    }

    /// The glass streaks' strength ([`Self::set_streak_look`]).
    #[must_use]
    pub const fn streak_look(&self) -> frost::Streaks {
        self.streak_look
    }

    /// The floor is the window's backdrop picture (the one the renderer
    /// was last given: light behind the glass, `rp_app::aurora`), where the
    /// renderer has one; the floor's row otherwise.
    pub fn set_floor_picture(&mut self, yes: bool) {
        self.floor_picture = yes;
    }

    /// Whether the floor is the backdrop picture.
    #[must_use]
    pub const fn floor_picture(&self) -> bool {
        self.floor_picture
    }

    /// An app's own window (R201): inside `r` what is under everything is
    /// the row `left` to `right` (opaque), not the wallpaper. Part of the
    /// frame, so every picture drawn from it (on screen, composed ahead,
    /// kept) has the floor its own screen wants; [`Self::clear`] drops it.
    pub fn set_floor(&mut self, floor: Option<(Rect, Argb, Argb)>) {
        self.floor = floor;
    }

    /// The frame's floor ([`Self::set_floor`]).
    #[must_use]
    pub const fn floor(&self) -> Option<(Rect, Argb, Argb)> {
        self.floor
    }

    /// The first translucent fill laid over something this frame drew
    /// before it, and what (R755, the class of the Music page's clear-topped
    /// bar): a translucent [`Cmd::Fill`] shows the wallpaper under its
    /// color, whatever was drawn there, so over a panel, a bar or a picture
    /// it cuts a hole; laying color over what is there is [`Cmd::Tint`].
    /// Glass panels and clips under it are not counted (a fill inside its
    /// own panel is the panel's glass), nor fills under it the same color.
    #[must_use]
    pub fn fill_over_drawn(&self) -> Option<(Rect, Rect)> {
        self.fill_over_drawn_at().map(|(_, _, r, u)| (r, u))
    }

    fn fill_over_drawn_at(&self) -> Option<(usize, usize, Rect, Rect)> {
        let cmds: &[Option<Cmd>] = self.cmds.get(..self.n).unwrap_or(&[]);
        // What each command can touch: its rect cut by the clip it is drawn
        // under (a `Clip`'s or a moving list's window), as the renderers
        // draw it; a command a clip hides is under nothing and over nothing
        // (R756: the Music app's reveal draws the page and the app in
        // separate windows of one frame).
        let mut clip = Rect::new(0, 0, u16::MAX, u16::MAX);
        let mut clips = [clip; MAX_CMDS];
        for (k, c) in cmds.iter().enumerate() {
            if let Some(Cmd::Clip { r } | Cmd::Moving { r, .. }) = *c {
                clip = r;
            }
            clips[k] = clip;
        }
        for (i, c) in cmds.iter().enumerate() {
            let Some(Cmd::Fill { r, color }) = *c else {
                continue;
            };
            // (0xF0 up: opaque to the eye; `kit::keep` marks with 0xFD)
            if color >> 24 >= 0xF0 || color >> 24 == 0 {
                continue;
            }
            let shown = r.intersect(&clips[i]);
            for (k, d) in cmds[..i].iter().enumerate() {
                let Some(d) = d else { continue };
                let under = match *d {
                    Cmd::Panel { .. }
                    | Cmd::Clip { .. }
                    | Cmd::Moving { .. }
                    | Cmd::Layers { .. } => {
                        continue;
                    }
                    Cmd::Fill { color: c2, .. } if c2 == color => continue,
                    // A word by its ink: its line box and its margin reach
                    // past it, and a key's letter 3 rows inside the keyboard
                    // counted as under the page that ends at the keyboard.
                    Cmd::Text {
                        x,
                        baseline,
                        font,
                        text,
                        ..
                    } => {
                        let Some((l, r, top, bottom)) = font.ink(self.text_of(text)) else {
                            continue;
                        };
                        let (x, b) = (i32::from(x.cast_signed()), i32::from(baseline));
                        let at = |v: i32| v.clamp(0, 0xFFFF) as u16;
                        let (x0, y0) = (at(x + l), at(b + top));
                        Rect::new(x0, y0, at(x + r) - x0, at(b + bottom) - y0)
                    }
                    _ => d.bounds(self),
                };
                let o = under.intersect(&clips[k]).intersect(&shown);
                if o.w > 0 && o.h > 0 {
                    return Some((i, k, r, under));
                }
            }
        }
        None
    }

    /// This frame's commands from the `from`th on are put on another one
    /// next, in order (an app's, carried over its wall): who pushed each
    /// goes with them, so the audit names the line that drew it and not the
    /// wall's. Nothing without the `audit` feature.
    pub fn audit_lend(&self, from: usize) {
        #[cfg(not(feature = "audit"))]
        let _ = from;
        #[cfg(feature = "audit")]
        AUDIT_LENT.with(|l| {
            let mut l = l.borrow_mut();
            l.clear();
            l.extend(self.by.iter().take(self.n).skip(from));
        });
    }

    /// Adds a command (ignored once the frame is full: [`Self::overflowed`]).
    #[cfg_attr(feature = "audit", track_caller)]
    pub fn push(&mut self, c: Cmd) {
        let top = match c {
            Cmd::Fill { r, .. }
            | Cmd::HGradient { r, .. }
            | Cmd::Tint { r, .. }
            | Cmd::Outline { r, .. }
            | Cmd::Panel { r, .. } => r.y,
            Cmd::Image { y, .. } => y,
            Cmd::Pic { y, .. } | Cmd::Cover { y, .. } | Cmd::Pic16 { y, .. } => {
                u16::try_from(y).unwrap_or(0)
            }
            _ => 0,
        };
        if top >= self.foot {
            return;
        }
        #[cfg(feature = "audit")]
        if self.n < MAX_CMDS {
            let by = AUDIT_LENT.with(|l| l.borrow_mut().pop_front());
            self.by.truncate(self.n);
            self.by.push(by.unwrap_or(core::panic::Location::caller()));
        }
        match self.cmds.get_mut(self.n) {
            Some(slot) => {
                *slot = Some(c);
                self.n += 1;
            }
            None => self.overflowed = true,
        }
    }

    /// Stores `text` and adds a run of it (bytes outside printable ASCII
    /// are kept; the font draws only what it has).
    #[cfg_attr(feature = "audit", track_caller)]
    pub fn text(&mut self, x: u16, baseline: u16, font: &'static Font, color: Argb, text: &[u8]) {
        if text.is_empty() || baseline.saturating_sub(u16::from(font.ascent) + 4) >= self.foot {
            return;
        }
        let end = self.tn + text.len();
        let (Some(store), Ok(start), Ok(len)) = (
            self.text.get_mut(self.tn..end),
            u16::try_from(self.tn),
            u16::try_from(text.len()),
        ) else {
            self.overflowed = true;
            return;
        };
        store.copy_from_slice(text);
        self.tn = end;
        self.push(Cmd::Text {
            x,
            baseline,
            font,
            color,
            text: TextRef { start, len },
        });
    }

    /// The bytes of a text run.
    #[must_use]
    pub fn text_of(&self, t: TextRef) -> &[u8] {
        let start = usize::from(t.start);
        self.text
            .get(start..start + usize::from(t.len))
            .unwrap_or(&[])
    }

    /// Marks `r` as changed ([`add_damage`]: never drawn twice where it
    /// covers or overlaps one already marked).
    pub fn damage(&mut self, r: Rect) {
        add_damage(&mut self.dirty, &mut self.dn, r);
    }

    /// Nothing drawn in the full-width rows `y0..y1` this frame: another
    /// engine's picture stands there (an open 3D scene, opaque). What was
    /// marked across them keeps its rows above and below.
    pub fn undamage_rows(&mut self, y0: u16, y1: u16) {
        let (was, n) = (self.dirty, self.dn);
        self.dn = 0;
        for d in &was[..n] {
            let end = d.y + d.h;
            let above = end.min(y0).saturating_sub(d.y);
            let from = d.y.max(y1);
            self.damage(Rect { h: above, ..*d });
            self.damage(Rect {
                y: from,
                h: end.saturating_sub(from),
                ..*d
            });
        }
    }

    /// `r` tinted by `color` over what is there ([`Cmd::Tint`]): a
    /// translucent [`Cmd::Fill`] is the wallpaper and its colour instead,
    /// so over a glass key it cuts a hole (Classic's label pill, R487).
    pub fn tint(&mut self, r: Rect, color: Argb) {
        self.push(Cmd::Tint { r, color });
    }

    /// Whether a [`Cmd::Panel`] before command `at` shows anywhere in `r`
    /// (each cut by the clip it is drawn in).
    fn over_panel(&self, at: usize, r: Rect) -> bool {
        let mut clip = NO_CLIP;
        for c in self.cmds[..at].iter().flatten() {
            match *c {
                Cmd::Clip { r } | Cmd::Moving { r, .. } => clip = r,
                Cmd::Panel { r: p, .. } if !p.intersect(&clip).intersect(&r).is_empty() => {
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    /// The first translucent [`Cmd::Fill`] or [`Cmd::HGradient`] drawn
    /// over a [`Cmd::Panel`] that came before it (its index), which shows
    /// the wallpaper through the panel instead of the panel under the
    /// colour: a guard for tests (R487; [`Frame::tint`] is the way to
    /// darken a panel).
    #[must_use]
    pub fn fill_through_panel(&self) -> Option<usize> {
        self.cmds_clipped().enumerate().find_map(|(i, (c, clip))| {
            let (r, see_through) = match *c {
                Cmd::Fill { r, color } => (r, shows_through(color)),
                Cmd::HGradient { r, left, right } => (r, left >> 24 != 255 || right >> 24 != 255),
                _ => return None,
            };
            (see_through && self.over_panel(i, r.intersect(&clip))).then_some(i)
        })
    }

    /// Every translucent [`Cmd::Fill`] over a [`Cmd::Panel`] made a
    /// [`Cmd::Tint`] of the same place and color; how many (the pick B,
    /// 2026-12-25, R487). The shell runs it on each frame it has drawn, so
    /// no app has to know which of the two to ask for. Off glass a fill
    /// stays one: there the two are the same pixels. A gradient stays as it
    /// is, as the user saw it.
    pub fn tint_the_glass(&mut self) -> usize {
        let mut clip = NO_CLIP;
        let mut n = 0;
        for i in 0..self.n {
            match self.cmds[i] {
                Some(Cmd::Clip { r } | Cmd::Moving { r, .. }) => clip = r,
                Some(Cmd::Fill { r, color })
                    if shows_through(color) && self.over_panel(i, r.intersect(&clip)) =>
                {
                    self.cmds[i] = Some(Cmd::Tint { r, color });
                    n += 1;
                }
                _ => {}
            }
        }
        n
    }

    /// The commands, in drawing order (`Clip`s included).
    pub fn cmds(&self) -> impl Iterator<Item = &Cmd> {
        self.cmds[..self.n].iter().flatten()
    }

    /// Limits every later command to `r` (`None`: the whole screen again).
    pub fn clip(&mut self, r: Option<Rect>) {
        self.push(Cmd::Clip {
            r: r.unwrap_or(NO_CLIP),
        });
    }

    /// The clip later commands are drawn in: the last `Clip` pushed
    /// ([`NO_CLIP`] when none). A program clipping part of its area
    /// intersects with it and puts it back after, so the clip the shell
    /// set round the program's window holds (a nested clip).
    #[must_use]
    pub fn clip_now(&self) -> Rect {
        self.cmds()
            .filter_map(|c| match *c {
                Cmd::Clip { r } | Cmd::Moving { r, .. } => Some(r),
                _ => None,
            })
            .last()
            .unwrap_or(NO_CLIP)
    }

    /// The drawing commands in order, each with the clip it is drawn in
    /// ([`NO_CLIP`] outside any): what a renderer draws. `Clip`s
    /// themselves are left out.
    pub fn cmds_clipped(&self) -> impl Iterator<Item = (&Cmd, Rect)> {
        self.cmds()
            .scan(NO_CLIP, |clip, c| {
                Some(match *c {
                    Cmd::Clip { r } | Cmd::Moving { r, .. } => {
                        *clip = r;
                        None
                    }
                    _ => Some((c, *clip)),
                })
            })
            .flatten()
    }

    /// The moving list's overlay in `area` (R420): every drawing command
    /// after the list's own (its first [`Cmd::Moving`] up to the next
    /// `Clip`) that draws inside `area`, given to `each` with its clip cut
    /// to `area`, in drawing order: what lies over the list (Contacts'
    /// letter strip), drawn after it and so over it. Commands before the
    /// list aren't here (they lie under it). Nothing without a list. One
    /// walk, not generic: its two users (the key, the CPU's drawing) share
    /// it (rp-today's image area). A [`Cmd::Fade`] isn't here: what lays the
    /// overlay over the list lays the fades ([`Self::fades`]).
    #[inline(never)]
    pub fn over_cmds(&self, area: Rect, each: &mut dyn FnMut(&Cmd, Rect)) {
        // 0 before the list, 1 in it, 2 after it.
        let (mut at, mut clip) = (0u8, NO_CLIP);
        for c in self.cmds() {
            match *c {
                Cmd::Moving { .. } if at == 0 => at = 1,
                Cmd::Clip { r } | Cmd::Moving { r, .. } => {
                    if at > 0 {
                        at = 2;
                    }
                    clip = r;
                }
                _ if at < 2 => {}
                Cmd::Fade { .. } => {}
                _ => {
                    let cut = clip.intersect(&area);
                    if !c.bounds(self).intersect(&cut).is_empty() {
                        each(c, cut);
                    }
                }
            }
        }
    }

    /// The fades of the moving list that reach into `area`: its top edge's,
    /// then its bottom edge's, each whole, with its dim.
    #[must_use]
    pub fn fades(&self, area: Rect) -> [Option<(Rect, Argb)>; 2] {
        let mut out = [None; 2];
        for c in self.cmds() {
            if let Cmd::Fade { r, dim, up } = *c
                && !r.intersect(&area).is_empty()
            {
                out[usize::from(!up)] = Some((r, dim));
            }
        }
        out
    }

    /// The fill drawn under the open list over its whole window `win`
    /// (Music's black glass over the wallpaper; a menu's own color), 0
    /// without one: what the list's edges fade to has it too.
    #[must_use]
    pub fn dim_behind(&self, win: Rect) -> Argb {
        let (mut clip, mut dim) = (NO_CLIP, 0);
        for c in self.cmds() {
            match *c {
                Cmd::Moving { .. } => break,
                Cmd::Clip { r } => clip = r,
                Cmd::Fill { r, color } if r.intersect(&clip).intersect(&win) == win => {
                    dim = color;
                }
                _ => {}
            }
        }
        dim
    }

    /// The glass the open list draws through row `end` (a card cut there),
    /// up to four panels, into `out`: how many.
    pub fn glass_at(&self, end: u16, out: &mut [Option<Cmd>; 4]) -> usize {
        let cmds = &self.cmds[..self.n];
        let from = cmds
            .iter()
            .rposition(|c| matches!(c, Some(Cmd::Moving { .. })))
            .map_or(self.n, |k| k + 1);
        let mut n = 0;
        for c in cmds[from..].iter().flatten() {
            if let Cmd::Panel { r, .. } = *c
                && r.y < end
                && r.bottom() > end
                && let Some(to) = out.get_mut(n)
            {
                (*to, n) = (Some(*c), n + 1);
            }
        }
        n
    }

    /// The changed rectangles.
    #[must_use]
    pub fn dirty(&self) -> &[Rect] {
        &self.dirty[..self.dn]
    }

    /// Takes the frame's moving list out (its first [`Cmd::Moving`], R414)
    /// for a renderer that composes the list's window another way (the 3D
    /// core over the rows ring, drawn from this frame first): the list's
    /// own commands are dropped (up to the next `Clip`, the `Moving` kept
    /// as the clip it is) and the window cut out of the damage, so the 2D
    /// frame draws nothing inside it (ADR-0030's later B). Should the
    /// damage's pieces outgrow [`MAX_DIRTY`] and merge back over the
    /// window, the 2D frame draws some of it and the compose, landing after
    /// it (G2), writes over it: the same pixels. Returns the window and
    /// offset; `None` (nothing changed) without one.
    pub fn take_moving(&mut self) -> Option<(Rect, i32)> {
        let mut found = None;
        let mut inside = false;
        for slot in self.cmds[..self.n].iter_mut() {
            match *slot {
                Some(Cmd::Moving { r, offset }) if found.is_none() => {
                    found = Some((r, offset));
                    inside = true;
                }
                Some(Cmd::Moving { .. } | Cmd::Clip { .. }) => inside = false,
                Some(_) if inside => *slot = None,
                _ => {}
            }
        }
        let (win, _) = found?;
        self.cut_damage(win);
        found
    }

    /// The list still open (its [`Cmd::Moving`] the last clip pushed):
    /// the row its window should end on so nothing is cut through, at
    /// `limit` or above it (R809), and the words that come next. A row is
    /// whatever was drawn: its glass covers its words, so the answer needs
    /// nothing from the page. A heading (`label`'s words with a hairline
    /// after them) never ends a window alone. A card taller than a row is
    /// cut between its own rows, so a tall one wastes no page.
    pub fn list_rest(&self, limit: u16, label: &Font) -> (u16, Option<TextRef>) {
        /// The tallest thing kept whole: a program's row, a tile.
        const ROW_MAX: u16 = 132;
        let Some(open) = self.cmds[..self.n]
            .iter()
            .rposition(|c| matches!(c, Some(Cmd::Moving { .. })))
        else {
            return (limit, None);
        };
        let Some(Cmd::Moving { r: win, .. }) = self.cmds[open] else {
            return (limit, None);
        };
        let rows = &self.cmds[open + 1..self.n];
        let mut end = limit;
        loop {
            let was = end;
            let mut head: Option<u16> = None;
            // the words just before: their left edge, their baseline, their
            // ink's top
            let mut over: Option<(u16, u16, u16)> = None;
            for c in rows.iter().flatten() {
                let whole = c.bounds(self);
                let mut b = whole;
                // words by their ink: the line box and its margin reach
                // into the rows beside them, and a cut would climb row by
                // row to the top
                if matches!(c, Cmd::Text { .. }) && b.h > 20 {
                    b = Rect::new(b.x, b.y + 7, b.w, b.h - 14);
                }
                if b.y > win.y && b.y + 2 < end && b.bottom() > end + 2 && b.h <= ROW_MAX {
                    end = b.y;
                }
                // a small line right under another's start is the same row
                // (a song and its artist, with no glass of their own to
                // say so): never one without the other
                if let Cmd::Text {
                    x, baseline, font, ..
                } = *c
                {
                    let small = core::ptr::eq(font, label);
                    if let Some((ox, ob, oy)) = over
                        && small
                        && ox == x
                        && baseline > ob
                        && baseline - ob <= 24
                        && oy > win.y
                        && oy < end
                        && b.bottom() > end
                    {
                        end = oy;
                    }
                    if !small {
                        over = Some((x, baseline, b.y));
                    }
                }
                // a tall card goes on past the cut, between its rows, but
                // never as a bare strip of its top
                if matches!(c, Cmd::Panel { .. })
                    && b.y > win.y
                    && b.y < end
                    && b.y + 56 > end
                    && b.bottom() > end + 2
                {
                    end = b.y;
                }
                match *c {
                    Cmd::Text { font, .. } if core::ptr::eq(font, label) => head = Some(whole.y),
                    Cmd::Tint { r, .. } if r.h == 1 && r.w > 60 => {
                        if let Some(y) = head.take()
                            && y > win.y
                            && y < end
                            && r.y >= y
                            && r.y < y + 24
                            && y + 48 > end
                        {
                            end = y;
                        }
                    }
                    _ => head = None,
                }
            }
            if end == was {
                break;
            }
        }
        if end < win.y + win.h / 3 {
            end = limit;
        }
        let next = rows.iter().flatten().find_map(|c| match *c {
            Cmd::Text { text, .. }
                if c.bounds(self).y + 4 >= end
                    && self
                        .text_of(text)
                        .first()
                        .is_some_and(u8::is_ascii_alphanumeric)
                    && self.text_of(text).len() > 2 =>
            {
                Some(text)
            }
            _ => None,
        });
        (end, next)
    }

    /// The open list's window ended at row `end` ([`Self::list_rest`]).
    pub fn trim_list(&mut self, end: u16) {
        if let Some(Some(Cmd::Moving { r, .. })) = self.cmds[..self.n]
            .iter_mut()
            .rfind(|c| matches!(c, Some(Cmd::Moving { .. })))
        {
            r.h = r.h.min(end.saturating_sub(r.y));
        }
    }

    /// Where the next command goes: [`Self::shift_from`]'s start.
    #[must_use]
    pub fn mark(&self) -> usize {
        self.n
    }

    /// Every command since [`Self::mark`] moved `dx` columns along (R811: a
    /// page drawn as at rest, then slid): what lies left of the screen is
    /// cut there, a panel's corners, rims and glass where the whole one's
    /// would be.
    pub fn shift_from(&mut self, from: usize, dx: i32) {
        if dx != 0 {
            for c in self.cmds[from..self.n].iter_mut().flatten() {
                *c = c.along(dx);
            }
        }
    }

    /// The frame's moving list (its first [`Cmd::Moving`], R414): its
    /// window and offset, or `None`.
    #[must_use]
    pub fn moving(&self) -> Option<(Rect, i32)> {
        self.cmds().find_map(|c| match *c {
            Cmd::Moving { r, offset } => Some((r, offset)),
            _ => None,
        })
    }

    /// Cuts `area` out of the frame's damage (the pieces around it kept):
    /// a renderer that draws `area` another way (the 3D core composing
    /// a moving list's window, R414) leaves the 2D frame nothing there.
    /// Should the pieces outgrow [`MAX_DIRTY`] and merge back over it, the
    /// 2D frame draws some of it, and the other renderer, landing after
    /// it (G2), writes over it: the same pixels.
    pub fn cut_damage(&mut self, area: Rect) {
        let old = self.dirty;
        let dn = self.dn;
        self.dn = 0;
        for d in &old[..dn] {
            let i = d.intersect(&area);
            if i.is_empty() {
                add_damage(&mut self.dirty, &mut self.dn, *d);
                continue;
            }
            for piece in [
                Rect::new(d.x, d.y, d.w, i.y - d.y),
                Rect::new(d.x, i.bottom(), d.w, d.bottom() - i.bottom()),
                Rect::new(d.x, i.y, i.x - d.x, i.h),
                Rect::new(i.right(), i.y, d.right() - i.right(), i.h),
            ] {
                add_damage(&mut self.dirty, &mut self.dn, piece);
            }
        }
    }

    /// Whether commands or text were dropped because the frame was full.
    #[must_use]
    pub const fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// Marks the frame as having dropped commands (a hosted program's own
    /// frame had).
    pub const fn overflow(&mut self) {
        self.overflowed = true;
    }
}

/// What a renderer reports for a frame (for the run log and benchmarks).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// Commands drawn (counted once per dirty rectangle they met).
    pub cmds: u32,
    /// Pixels written to the screen.
    pub pixels: u64,
}

/// Puts frames on the screen: the CPU renderer in `rp-gfx`, the MBX one
/// later. Returns when the frame's pixels are in the plane (a GPU renderer
/// waits for its one fence).
pub trait Renderer {
    /// Draws `frame`: inside each dirty rectangle, clear, then every
    /// command that meets it in order, then out to the screen. A renderer
    /// may return before the frame is on the screen ([`Self::poll`]).
    fn draw(&mut self, frame: &Frame) -> Drawn;

    /// Puts a frame `draw` left drawing in the background on the screen
    /// once it is done. True when nothing is left pending (the last frame
    /// drawn is on the screen); call it until then, without blocking on it.
    /// The CPU renderer is done when `draw` returns.
    fn poll(&mut self) -> bool {
        true
    }
}

pub mod changes;
pub mod depth;
pub mod frost;
pub mod frozen;
pub mod pics;
pub mod shrink;
pub mod sleeve;
pub mod turn;
pub mod wall;

/// Adds `r` to the changed rectangles `list[..*n]` so no pixel is listed
/// twice where it can be helped, and as few pixels as can be drawn that
/// aren't changed: `r` inside one already adds nothing; any already listed
/// inside `r` goes; `r` and one it overlaps or touches merge when their
/// union wastes no more than an eighth of the two (R172's rule, no bigger
/// than the two together, widened to touching pieces, K9); past `list`'s
/// length the two listed (or `r` and one) that waste least together merge.
/// (R172, 2026-11-09: a look switch listed a row, a panel, then the whole
/// screen, kept all three, and the 2D engine drew 1.84 screens of glass
/// and dither, ~93 ms on the X51v. K9, 2026-12-15: Weather's Reveal, three
/// refreshes' thin edges piled into one frame while the engine was busy,
/// filled the list, and the merge into the one grown least, then the fold
/// round them all, drew the whole window, 283,000 pixels a frame for a
/// change of about 60,000: the glide at 20 fps.)
pub fn add_damage(list: &mut [Rect], n: &mut usize, r: Rect) {
    if r.is_empty() || list[..*n].iter().any(|d| d.intersect(&r) == r) {
        return;
    }
    let mut r = r;
    fold_damage(list, n, &mut r);
    if *n < list.len() {
        list[*n] = r;
        *n += 1;
        return;
    }
    // Full: the pair wasting least merges, `r` (index `n`) among them.
    let at = |list: &[Rect], i: usize| if i == *n { r } else { list[i] };
    let mut best = (u32::MAX, 0, 0);
    for i in 0..*n {
        for j in i + 1..=*n {
            let w = waste(&at(list, i), &at(list, j));
            if w < best.0 {
                best = (w, i, j);
            }
        }
    }
    let (_, i, j) = best;
    let m = at(list, i).union(&at(list, j));
    let rest = (j < *n).then_some(r);
    let drop = |list: &mut [Rect], n: &mut usize, k: usize| {
        *n -= 1;
        list[k] = list[*n];
    };
    if j < *n {
        drop(list, n, j);
    }
    drop(list, n, i);
    for mut x in [Some(m), rest].into_iter().flatten() {
        if list[..*n].iter().any(|d| d.intersect(&x) == x) {
            continue;
        }
        fold_damage(list, n, &mut x);
        list[*n] = x;
        *n += 1;
    }
    // A full list merged this way can overlap itself: once the rectangles
    // listed add up to more than the one rectangle round them all, that
    // one is fewer pixels and drawn once (R532, 2026-12-05: Calendar's
    // unfolding listed eight overlapping pieces of its window, and the
    // engine copied 486,000 pixels for a 229,000-pixel change).
    let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
    let round = list[1..*n].iter().fold(list[0], |a, d| a.union(d));
    if area(&round) <= list[..*n].iter().map(area).sum() {
        list[0] = round;
        *n = 1;
    }
}

/// Pixels the union of `a` and `b` draws that neither changed.
fn waste(a: &Rect, b: &Rect) -> u32 {
    let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
    (area(&a.union(b)) + area(&a.intersect(b))).saturating_sub(area(a) + area(b))
}

/// Whether `a` and `b` overlap or share an edge's run (not a corner alone).
fn touching(a: &Rect, b: &Rect) -> bool {
    let xs = a.x.max(b.x) <= a.right().min(b.right());
    let ys = a.y.max(b.y) <= a.bottom().min(b.bottom());
    let xo = a.x.max(b.x) < a.right().min(b.right());
    let yo = a.y.max(b.y) < a.bottom().min(b.bottom());
    (xs && yo) || (xo && ys)
}

/// Every listed one inside `r`, or touching it with a union no bigger than
/// the two, folded into it (the grown `r` checked again against the rest).
fn fold_damage(list: &mut [Rect], n: &mut usize, r: &mut Rect) {
    let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
    let mut k = 0;
    while k < *n {
        let d = list[k];
        // (the union no bigger than the two: R172's rule, now for strips
        // sharing an edge too; a looser eighth's waste changed the menu's
        // stable rectangles frame to frame, and the renderer's area cache,
        // keyed by them, missed every reopening: rp-today's GPU test)
        if d.intersect(r) == d || (touching(&d, r) && waste(&d, r) <= area(&d.intersect(r))) {
            *r = d.union(r);
            *n -= 1;
            list[k] = list[*n];
            k = 0;
        } else {
            k += 1;
        }
    }
}

#[cfg(test)]
mod tests;

/// Sorts a short list by `key`, in place: an insertion sort, a few dozen
/// bytes of code each use. `sort_unstable` brings the library's pattern-
/// defeating quicksort and its sorting networks, built for millions of
/// elements: 5 KB in the image for lists of 4, 8 and 256 (the shell's
/// lanes, the damage rectangles, the latency samples at a run's end).
/// Stable; quadratic, so for lists of a few hundred at most.
pub fn sort_small<T: Copy, K: PartialOrd>(list: &mut [T], key: impl Fn(&T) -> K) {
    for i in 1..list.len() {
        let x = list[i];
        let mut j = i;
        while j > 0 && key(&list[j - 1]) > key(&x) {
            list[j] = list[j - 1];
            j -= 1;
        }
        list[j] = x;
    }
}

#[cfg(test)]
mod sort_tests {
    use super::sort_small;

    #[test]
    fn a_short_list_sorts_by_its_key_and_keeps_equal_ones_in_order() {
        let mut v = [(3u8, 'a'), (1, 'b'), (3, 'c'), (2, 'd'), (1, 'e')];
        sort_small(&mut v, |x| x.0);
        assert_eq!(v, [(1, 'b'), (1, 'e'), (2, 'd'), (3, 'a'), (3, 'c')]);
        let mut none: [u32; 0] = [];
        sort_small(&mut none, |&x| x);
        let mut big = [0u32; 256];
        for (k, x) in big.iter_mut().enumerate() {
            *x = (k as u32).wrapping_mul(2_654_435_761) >> 20;
        }
        sort_small(&mut big, |&x| x);
        assert!(big.windows(2).all(|w| w[0] <= w[1]));
    }
}
