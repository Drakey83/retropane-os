//! The interface layer: what goes in the 2700G's graphics plane, over the
//! wallpaper in the video plane (overnight item 60, docs/hw/2700g.md).
//!
//! The display mixes the two planes as it scans out, so the CPU never
//! blends the interface with the wallpaper: glass is just pixels with an
//! alpha. What the CPU still does:
//!
//! - **Compose in RAM at full colour.** A [`Layer`] holds ARGB8888 with
//!   straight (not premultiplied) alpha, the form the chip mixes (its
//!   `scanout::mix`). 1.2 MB for the screen; the owner chose this over
//!   16-bit colour so the dither always starts from 8 bits a channel and
//!   gradients behind glass stay as smooth as the stage E they approved.
//! - **Draw over glass.** Text and icons on a translucent panel use the
//!   "over" rule for straight alpha ([`over`]). Solid or clear source
//!   pixels and opaque destinations take short paths (two channels per
//!   multiply, an exact divide-by-255 without a divide); only soft edges
//!   on glass pay for real divisions.
//! - **Convert as it flushes.** [`flush`] copies changed rectangles to the
//!   plane as ARGB4444 with a 4x4 ordered dither (the owner's choice) or as
//!   ARGB8888 (one setting, [`PlaneFormat`]). The dither pattern is fixed
//!   to screen positions, so a small flush writes exactly the pixels a full
//!   one would.

use crate::{Rect, fits};

/// An ARGB8888 pixel, `0xAARRGGBB`, straight alpha (0 clear, 255 solid).
pub type Argb = u32;

/// Fully transparent: the wallpaper shows through.
pub const CLEAR: Argb = 0;

/// The two 8-bit lanes the fast paths work on (`0x00FF00FF`).
const LANES: u32 = 0x00FF_00FF;

/// `(x + 127) / 255` in both 16-bit lanes of `v` at once, without a divide.
/// Exact for every lane value up to 255 * 255 (tested against `/`).
#[inline(always)]
const fn div255_lanes(v: u32) -> u32 {
    let t = v + 0x007F_007F;
    ((t + 0x0001_0001 + ((t >> 8) & LANES)) >> 8) & LANES
}

/// `(x + 127) / 255` for one value up to 255 * 255.
#[inline(always)]
const fn div255(x: u32) -> u32 {
    div255_lanes(x) & 0xFF
}

/// `src` over an opaque `dst` at alpha `a` (0..=255): red and blue in one
/// multiply, green in another. Result opaque.
#[inline(always)]
const fn mix_opaque(src: Argb, dst: Argb, a: u32) -> Argb {
    let k = 255 - a;
    let rb = div255_lanes((src & LANES) * a + (dst & LANES) * k);
    let g = div255_lanes((src >> 8 & 0xFF) * a + (dst >> 8 & 0xFF) * k);
    0xFF00_0000 | rb | g << 8
}

/// 2^40 / (255 * alpha), rounded up, by alpha (0 and 1 never asked for):
/// [`over_soft`]'s divide as a multiply, exact for every sum its channels
/// can reach (tested at every quotient's edges).
static BY_ALPHA: [u32; 256] = {
    let mut t = [0; 256];
    let mut a = 2;
    while a < 256 {
        t[a] = (1u64 << 40).div_ceil(255 * a as u64) as u32;
        a += 1;
    }
    t
};

/// [`over_reference`] for a soft `src` over a soft `dst` (neither alpha 0
/// or 255), to the bit, without its four divides.
///
/// Nearly every pixel of a list on glass is one (the panel's tint over its
/// glass, a word's edge over both), and the X51v's processor has no divide
/// instruction: each was a library call, and a list's row cost ~190 cycles
/// a pixel there where a PC spends 8 (R813, 2026-12-15). Textbook ways are
/// to divide, or to keep the layer premultiplied and round twice; this
/// keeps the layer as the 2700G takes it and the same pixels.
#[inline(never)]
fn over_soft(src: Argb, dst: Argb) -> Argb {
    let (sa, da) = (src >> 24, dst >> 24);
    let wd = da * (255 - sa);
    let oa = sa + div255(wd);
    let ws = sa * 255;
    let half = oa * 255 / 2;
    let by = BY_ALPHA[(oa & 0xFF) as usize] as u64;
    let ch = |s: u32| {
        let n = (src >> s & 0xFF) * ws + (dst >> s & 0xFF) * wd + half;
        (((n as u64 * by) >> 40) as u32).min(255)
    };
    oa << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

/// `src` over `dst`, both straight alpha: the reference the short paths
/// in [`over`] are tested against.
/// Alpha is `sa + da * (1 - sa)`; each colour channel is the alpha-weighted
/// mean of the two, rounded.
#[must_use]
pub fn over_reference(src: Argb, dst: Argb) -> Argb {
    let (sa, da) = (src >> 24, dst >> 24);
    let oa = sa + (da * (255 - sa) + 127) / 255;
    if oa == 0 {
        return CLEAR;
    }
    // Weights scaled by 255: sa * 255 for the source, da * (255 - sa) for
    // what shows of the destination.
    let (ws, wd) = (sa * 255, da * (255 - sa));
    let den = oa * 255;
    let ch = |s: u32| {
        let (s, d) = (src >> s & 0xFF, dst >> s & 0xFF);
        ((s * ws + d * wd + den / 2) / den).min(255)
    };
    oa << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

/// `src` over `dst` (straight alpha), the same result as
/// [`over_reference`] for every input, with short paths for the common
/// cases: solid or clear source, clear or opaque destination.
#[inline]
#[must_use]
pub fn over(src: Argb, dst: Argb) -> Argb {
    match (src >> 24, dst >> 24) {
        (255, _) => src,
        // Nothing over nothing is the one clear value, whatever colour
        // either carried.
        (0, 0) => CLEAR,
        (0, _) => dst,
        (_, 0) => src,
        (a, 255) => mix_opaque(src, dst, a),
        _ => over_soft(src, dst),
    }
}

/// The 4x4 ordered (Bayer) dither pattern: each pixel's place in it sets
/// where its channels round.
const BAYER: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// The rounding threshold for `(x, y)`, out of 255 * 16.
const fn threshold(x: usize, y: usize) -> u32 {
    (2 * BAYER[y % 4][x % 4] + 1) * 255 / 2
}

/// ARGB8888 to ARGB4444 with a 4 × 4 ordered dither: each channel rounds up
/// or down by the pixel's place in the pattern, so 16 levels average out to
/// smooth gradients at 2 bytes a pixel. 0 and 255 stay exact. The look the
/// owner approved on the device (stage E); [`flush`]'s fast path is tested
/// against it for every channel value and pattern place.
#[must_use]
pub const fn to_4444_dithered(c: Argb, x: usize, y: usize) -> u16 {
    const fn q(c: u32, s: u32, t: u32) -> u32 {
        ((c >> s & 0xFF) * 15 * 16 + t) / (255 * 16)
    }
    let t = threshold(x, y);
    (q(c, 24, t) << 12 | q(c, 16, t) << 8 | q(c, 8, t) << 4 | q(c, 0, t)) as u16
}

/// [`to_4444_dithered`] two channels at a time, no divides: each lane holds
/// `v * 240 + t` (at most 65152), and `/ 4080` is `/ 16` then an exact
/// `/ 255`. `tt` is the threshold in both lanes.
#[inline(always)]
const fn dither_fast(c: Argb, tt: u32) -> u16 {
    #[inline(always)]
    const fn lanes(v: u32, tt: u32) -> u32 {
        let z = ((v * 240 + tt) >> 4) & 0x0FFF_0FFF;
        ((z + 0x0001_0001 + ((z >> 8) & 0x000F_000F)) >> 8) & 0x000F_000F
    }
    let rb = lanes(c & LANES, tt);
    let ag = lanes(c >> 8 & LANES, tt);
    (ag >> 4 & 0xF000 | rb >> 8 & 0x0F00 | ag << 4 & 0x00F0 | rb & 0x000F) as u16
}

/// How the layer is written to the graphics plane: the compositor's one
/// format setting (ARGB4444 dithered by default, the owner's choice; 8888
/// kept so it can be switched to if the dither ever shows).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaneFormat {
    /// 2 bytes a pixel, ordered dither.
    Argb4444Dithered,
    /// 4 bytes a pixel, a plain copy.
    Argb8888,
}

impl PlaneFormat {
    /// Bytes a pixel in the plane.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Argb4444Dithered => 2,
            Self::Argb8888 => 4,
        }
    }
}

/// A read-only view of a layer (the source of a flush).
#[derive(Clone, Copy)]
pub struct LayerView<'a> {
    px: &'a [Argb],
    w: u32,
    h: u32,
    stride: usize,
    /// The screen row its first row is ([`Layer::at_row`]).
    oy: u32,
}

impl<'a> LayerView<'a> {
    /// The whole view.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        Rect::new(0, self.oy, self.w, self.h)
    }

    /// Row `y` (its `w` pixels).
    ///
    /// # Panics
    /// If `y` is above the top or past the bottom.
    #[must_use]
    pub fn row(&self, y: u32) -> &'a [Argb] {
        let at = (y - self.oy) as usize * self.stride;
        &self.px[at..at + self.w as usize]
    }

    /// The pixel at `(x, y)`.
    #[must_use]
    pub fn get(&self, x: u32, y: u32) -> Option<Argb> {
        let y = y.checked_sub(self.oy)?;
        (x < self.w && y < self.h).then(|| self.px[y as usize * self.stride + x as usize])
    }
}

/// An image with its own alpha (icons), ARGB8888 straight, row after row.
#[derive(Clone, Copy)]
pub struct ArgbImage<'a> {
    /// Pixels, `w * h`.
    pub px: &'a [Argb],
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

/// A coverage mask (a glyph): how much of each pixel the shape covers,
/// 0..=255, row after row.
#[derive(Clone, Copy)]
pub struct Mask<'a> {
    /// Coverage, `w * h`.
    pub cover: &'a [u8],
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

/// The interface layer in RAM: ARGB8888, straight alpha.
pub struct Layer<'a> {
    px: &'a mut [Argb],
    w: u32,
    h: u32,
    stride: usize,
    /// The screen row its first row is ([`Self::at_row`]).
    oy: u32,
}

impl<'a> Layer<'a> {
    /// `w` x `h` pixels, rows `stride` pixels apart; `None` if `px` is too
    /// short or `stride < w`.
    #[must_use]
    pub fn new(px: &'a mut [Argb], w: u32, h: u32, stride: usize) -> Option<Self> {
        fits(px.len(), w, h, stride).then_some(Self {
            px,
            w,
            h,
            stride,
            oy: 0,
        })
    }

    /// The same layer holding screen rows `oy..oy + h` (a strip: a moving
    /// list's newly shown rows drawn at their own screen places into a
    /// buffer that tall, R414): every draw lands on the strip's own rows,
    /// [`Self::bounds`] starts at row `oy`.
    #[must_use]
    pub fn at_row(self, oy: u32) -> Self {
        Self { oy, ..self }
    }

    /// The pixels and the row stride, to paint what commands can't (Hourly's
    /// curve, drawn per pixel on the CPU: ADR-0021's CPU path).
    pub fn pixels_mut(&mut self) -> (&mut [Argb], usize) {
        (self.px, self.stride)
    }

    /// A `w` x `h` layer in a byte region (scratch RAM), rows packed; `None`
    /// if it's too small or not word aligned.
    #[must_use]
    pub fn in_bytes(bytes: &'a mut [u8], w: u32, h: u32) -> Option<Self> {
        Self::new(rp_hal_mem::bytes_as_words_mut(bytes)?, w, h, w as usize)
    }

    /// The whole layer.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        Rect::new(0, self.oy, self.w, self.h)
    }

    /// A read-only view of it.
    #[must_use]
    pub fn view(&self) -> LayerView<'_> {
        LayerView {
            px: self.px,
            w: self.w,
            h: self.h,
            stride: self.stride,
            oy: self.oy,
        }
    }

    /// The pixel at `(x, y)`.
    #[must_use]
    pub fn get(&self, x: u32, y: u32) -> Option<Argb> {
        self.view().get(x, y)
    }

    /// Every pixel of `r` (clipped) where `under(x, y, pixel)` holds made to show
    /// what is under the layer lit by the glass's streaks
    /// ([`rp_draw::frost::streak_argb`]), the streaks read at screen pixel
    /// (`x`, `y + dy`): an app window's glass on the CPU (R509).
    #[inline(never)]
    pub fn streak(
        &mut self,
        r: Rect,
        dy: i32,
        look: rp_draw::frost::Streaks,
        under: impl Fn(u32, u32, Argb) -> bool,
    ) {
        let r = r.intersect(&self.bounds());
        for y in r.y..r.bottom() {
            let sy = (y as i32 + dy).max(0) as usize;
            let row = self.span(r.x, y, r.w);
            for (x, p) in (r.x..).zip(row.iter_mut()) {
                if under(x, y, *p) {
                    *p = rp_draw::frost::streak_argb(*p, x as usize, sy, look);
                }
            }
        }
    }

    /// Every pixel of `r` (clipped) where `under(x, y)` holds lit toward
    /// white by the streaks at screen pixel (`x`, `y`)
    /// ([`rp_draw::frost::lit`]): a floor's own pixels under a corner of
    /// an app window's glass on the CPU, before the corner is drawn over
    /// them (R509).
    #[inline(never)]
    pub fn light(
        &mut self,
        r: Rect,
        look: rp_draw::frost::Streaks,
        under: impl Fn(u32, u32) -> bool,
    ) {
        let r = r.intersect(&self.bounds());
        for y in r.y..r.bottom() {
            let row = self.span(r.x, y, r.w);
            for (x, p) in (r.x..).zip(row.iter_mut()) {
                if under(x, y) {
                    *p = rp_draw::frost::lit(*p, x as usize, y as usize, look);
                }
            }
        }
    }

    /// Every pixel of `r` (clipped) taken `share(y)` of 255 of the way to
    /// `page(x, y)` ([`rp_draw::Cmd::Fade`]). A page that isn't opaque (no
    /// floor: the wallpaper is another plane) leaves the pixel as much
    /// clearer.
    #[inline(never)]
    pub fn fade(
        &mut self,
        r: Rect,
        share: impl Fn(u32) -> u32,
        mut page: impl FnMut(u32, u32) -> Argb,
    ) {
        let r = r.intersect(&self.bounds());
        for y in r.y..r.bottom() {
            let a = share(y);
            let row = self.span(r.x, y, r.w);
            for (x, p) in (r.x..).zip(row.iter_mut()) {
                let to = page(x, y);
                if to >> 24 == 255 {
                    *p = over((to & 0x00FF_FFFF) | a << 24, *p);
                    continue;
                }
                // Each channel by its alpha, mixed, then straight again.
                let (pa, ta) = ((*p >> 24) * (255 - a), (to >> 24) * a);
                let sum = pa + ta;
                let mut out = ((sum + 127) / 255) << 24;
                for s in [0, 8, 16] {
                    let c = ((*p >> s) & 0xFF) * pa + ((to >> s) & 0xFF) * ta;
                    out |= ((c + sum / 2) / sum.max(1)) << s;
                }
                *p = out;
            }
        }
    }

    /// Row `y`, columns `x..x + w` (already clipped by the caller).
    fn span(&mut self, x: u32, y: u32, w: u32) -> &mut [Argb] {
        let at = (y - self.oy) as usize * self.stride + x as usize;
        &mut self.px[at..at + w as usize]
    }

    /// Sets every pixel of `r` (clipped) to `c`, alpha included: a solid
    /// bar, a flat sheet of glass, or [`CLEAR`] to erase.
    // Out of line: the work is per row, so a call costs nothing, and
    // callers filling many rectangles don't each carry the loop.
    #[inline(never)]
    pub fn fill(&mut self, r: Rect, c: Argb) {
        let r = r.intersect(&self.bounds());
        for y in r.y..r.bottom() {
            rp_hal_mem::fill32(rp_hal_mem::words_as_bytes_mut(self.span(r.x, y, r.w)), c);
        }
    }

    /// Sets `r` (clipped) to a horizontal gradient: column `k` of `r`
    /// takes `cols[k]` on every row (columns past `cols` are left alone).
    /// Glass whose tint and opacity vary across its width.
    // Out of line: the work is per row, so a call costs nothing, and
    // callers filling many rectangles don't each carry the loop.
    #[inline(never)]
    pub fn fill_columns(&mut self, r: Rect, cols: &[Argb]) {
        // As `Surface::tint`: clipping only trims the right and bottom, so
        // column k of the clipped rectangle is still `cols[k]`.
        let r = Rect {
            w: r.w.min(u32::try_from(cols.len()).unwrap_or(u32::MAX)),
            ..r
        }
        .intersect(&self.bounds());
        let cols = &cols[..r.w as usize];
        for y in r.y..r.bottom() {
            self.span(r.x, y, r.w).copy_from_slice(cols);
        }
    }

    /// Sets every pixel of `r` (clipped) to `c` over what's there: an
    /// outline or tint on glass, where [`Self::fill`] would replace it.
    #[inline(never)]
    pub fn fill_over(&mut self, r: Rect, c: Argb) {
        let r = r.intersect(&self.bounds());
        // (a panel's row is long runs of one color: each run worked out once)
        let (mut was, mut is) = (CLEAR, over(c, CLEAR));
        for y in r.y..r.bottom() {
            for p in self.span(r.x, y, r.w) {
                if *p != was {
                    was = *p;
                    is = over(c, was);
                }
                *p = is;
            }
        }
    }

    /// Draws `img` over what's there at `(dx, dy)` (clipped).
    pub fn draw_over(&mut self, img: &ArgbImage<'_>, dx: u32, dy: u32) {
        let (Ok(x), Ok(y)) = (i32::try_from(dx), i32::try_from(dy)) else {
            return;
        };
        self.draw_over_in(img, x, y, self.bounds());
    }

    /// Draws `img` over what's there at `(dx, dy)`, which may be off the
    /// layer's top or left, only inside `clip` (and the layer).
    pub fn draw_over_in(&mut self, img: &ArgbImage<'_>, dx: i32, dy: i32, clip: Rect) {
        let n = (img.w as usize).saturating_mul(img.h as usize);
        if img.px.len() < n {
            return;
        }
        let Some((to, sx, sy)) = self.place(img.w, img.h, dx, dy, clip) else {
            return;
        };
        for row in 0..to.h {
            let at = (sy + row) as usize * img.w as usize + sx as usize;
            let src = &img.px[at..at + to.w as usize];
            for (p, &s) in self.span(to.x, to.y + row, to.w).iter_mut().zip(src) {
                *p = over(s, *p);
            }
        }
    }

    /// Draws `color` through `mask` at `(dx, dy)` (clipped): each pixel's
    /// coverage scales the colour's alpha, then it goes over what's there.
    pub fn draw_mask(&mut self, mask: &Mask<'_>, color: Argb, dx: u32, dy: u32) {
        let (Ok(x), Ok(y)) = (i32::try_from(dx), i32::try_from(dy)) else {
            return;
        };
        self.draw_mask_in(mask, color, x, y, self.bounds());
    }

    /// As [`Self::draw_mask`], at a position that may be off the layer's
    /// top or left (a glyph overhanging the edge), only inside `clip`.
    pub fn draw_mask_in(&mut self, mask: &Mask<'_>, color: Argb, dx: i32, dy: i32, clip: Rect) {
        let n = (mask.w as usize).saturating_mul(mask.h as usize);
        if mask.cover.len() < n {
            return;
        }
        let Some((to, sx, sy)) = self.place(mask.w, mask.h, dx, dy, clip) else {
            return;
        };
        let (rgb, a) = (color & 0x00FF_FFFF, color >> 24);
        for row in 0..to.h {
            let at = (sy + row) as usize * mask.w as usize + sx as usize;
            let cover = &mask.cover[at..at + to.w as usize];
            for (p, &c) in self.span(to.x, to.y + row, to.w).iter_mut().zip(cover) {
                if c != 0 {
                    *p = over(div255(a * u32::from(c)) << 24 | rgb, *p);
                }
            }
        }
    }

    /// A 4 bpp coverage picture (`Cmd::Cover`: `w` x `h` pixels, eight a
    /// word, the first in the high half of the first byte) drawn in
    /// `color` at `(dx, dy)`, only inside `clip`: a pixel's four bits
    /// widened to eight by repeating them, as the 2D engine widens them.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_cover4_in(
        &mut self,
        words: &[u32],
        (w, h): (u32, u32),
        color: Argb,
        dx: i32,
        dy: i32,
        clip: Rect,
    ) {
        let row_words = w as usize / 8;
        if words.len() < row_words * h as usize {
            return;
        }
        let Some((to, sx, sy)) = self.place(w, h, dx, dy, clip) else {
            return;
        };
        let rgb = color & 0x00FF_FFFF;
        for row in 0..to.h {
            let base = (sy + row) as usize * row_words;
            for (k, p) in self.span(to.x, to.y + row, to.w).iter_mut().enumerate() {
                let i = sx as usize + k;
                let byte = (words[base + i / 8] >> (8 * ((i / 2) % 4))) & 0xFF;
                let n = if i.is_multiple_of(2) {
                    byte >> 4
                } else {
                    byte & 15
                };
                if n != 0 {
                    *p = over((n * 17) << 24 | rgb, *p);
                }
            }
        }
    }

    /// Where a `w` x `h` source placed at `(dx, dy)` lands inside `clip`
    /// and the layer, and the source pixel its top left corner shows;
    /// `None` if nothing of it does.
    fn place(&self, w: u32, h: u32, dx: i32, dy: i32, clip: Rect) -> Option<(Rect, u32, u32)> {
        let x0 = i64::from(dx).max(0);
        let y0 = i64::from(dy).max(0);
        let x1 = (i64::from(dx) + i64::from(w)).max(0);
        let y1 = (i64::from(dy) + i64::from(h)).max(0);
        let on = Rect::new(
            u32::try_from(x0).ok()?,
            u32::try_from(y0).ok()?,
            u32::try_from(x1 - x0).ok()?,
            u32::try_from(y1 - y0).ok()?,
        );
        let to = on.intersect(&clip).intersect(&self.bounds());
        if to.is_empty() {
            return None;
        }
        let sx = u32::try_from(i64::from(to.x) - i64::from(dx)).ok()?;
        let sy = u32::try_from(i64::from(to.y) - i64::from(dy)).ok()?;
        Some((to, sx, sy))
    }
}

/// The widest row a flush converts at once (the screen in either
/// orientation).
const MAX_ROW: usize = 640;

/// Copies `rects` of `src` into the graphics plane's bytes `fb` (rows
/// `fb_stride` bytes apart, the layer's size) in format `fmt`: writes only,
/// never reads `fb`. Rectangles are clipped to both; returns the pixels
/// written. For ARGB4444 the rectangles should be [`crate::dirty::widen`]ed
/// (whole words); `Dirty` already does that.
pub fn flush(
    src: &LayerView<'_>,
    fmt: PlaneFormat,
    fb: &mut [u8],
    fb_stride: usize,
    rects: &[Rect],
) -> u64 {
    let bytes = fmt.bytes();
    let mut row = [0u32; MAX_ROW / 2];
    let mut written = 0;
    for r in rects {
        let r = r.intersect(&src.bounds());
        for y in r.y..r.bottom() {
            let at = y as usize * fb_stride + r.x as usize * bytes;
            let Some(dst) = fb.get_mut(at..at + r.w as usize * bytes) else {
                break;
            };
            let px = &src.row(y)[r.x as usize..r.right() as usize];
            match fmt {
                PlaneFormat::Argb8888 => dst.copy_from_slice(rp_hal_mem::words_as_bytes(px)),
                PlaneFormat::Argb4444Dithered => {
                    // Converted into a row in RAM (in pieces if wider than
                    // the screen), then one burst copy out.
                    // Four pixels a step: one turn of the pattern, so the
                    // thresholds stay put, written as two whole words.
                    let y = y as usize;
                    for (k, (part, out)) in px
                        .chunks(MAX_ROW)
                        .zip(dst.chunks_mut(MAX_ROW * 2))
                        .enumerate()
                    {
                        let x0 = r.x as usize + k * MAX_ROW;
                        let t: [u32; 4] =
                            core::array::from_fn(|j| threshold(x0 + j, y) * 0x0001_0001);
                        let (quads, rest) = part.as_chunks::<4>();
                        let words = &mut row[..quads.len() * 2];
                        for (q, w) in quads.iter().zip(words.as_chunks_mut::<2>().0) {
                            let d = |j: usize| u32::from(dither_fast(q[j], t[j]));
                            *w = [d(0) | d(1) << 16, d(2) | d(3) << 16];
                        }
                        let n = quads.len() * 8;
                        out[..n].copy_from_slice(rp_hal_mem::words_as_bytes(words));
                        for (j, (&c, o)) in
                            rest.iter().zip(out[n..].as_chunks_mut::<2>().0).enumerate()
                        {
                            *o = dither_fast(c, t[j]).to_le_bytes();
                        }
                    }
                }
            }
            written += u64::from(r.w);
        }
    }
    written
}

#[cfg(test)]
mod tests;
