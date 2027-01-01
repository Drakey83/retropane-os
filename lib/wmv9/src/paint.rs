//! A picture's pixels, made by the CPU in cached memory and handed on once,
//! finished, in rows (ADR-0042 amendment B6).
//!
//! Every picture is drawn in a band of a row and a half of macroblocks that
//! stays in the cache. Two pictures are kept, those others are built on: a
//! new one's finished lines go over the older's, each once and in order (it
//! was drawn there until 2026-12-31: half the processor's reads from memory
//! were that picture's own pixels coming back to be smoothed). The smoothings follow the drawing a row of blocks
//! behind, while its pixels are still in the cache, in an order that gives
//! what smoothing the whole picture afterwards does: an edge changes one
//! pixel each side, so all it needs is that the edges before it in the
//! format's order that touch its eight are done.

use rp_hal_simd::film::To;
use rp_mpeg4::rows::{BAND, Now};
pub use rp_mpeg4::rows::{Out, Stopped};

use crate::{
    COLS, Kind, MOST, Macroblock, Picture, Prediction, Sink, Vectors, color, fade,
    filter::{self, Edges},
    motion::{Luma, laid, moved},
};

/// The bytes a film of `cols` x `rows` macroblocks is drawn in; none for
/// one too large.
#[must_use]
pub const fn room(cols: usize, rows: usize) -> Option<usize> {
    if cols == 0 || rows == 0 || cols > COLS || cols * rows > MOST {
        return None;
    }
    // Two pictures, the band, a row's residuals, the last two lines of the
    // row before's.
    Some(2 * 384 * cols * rows + cols * (BAND + RESIDUALS + TAIL))
}

/// Where in [`room`]'s bytes the band lies that every picture is drawn and
/// smoothed in: its few kilobytes are written over and over, so they gain
/// the most from memory nearer than the rest.
#[must_use]
pub const fn band(cols: usize, rows: usize) -> core::ops::Range<usize> {
    let at = 2 * 384 * cols * rows;
    at..at + cols * BAND
}

/// Bytes a macroblock's width of each: six blocks of 16 bits; two lines of all three.
const RESIDUALS: usize = 6 * 128;
const TAIL: usize = 2 * 2 * 32;

// (the pictures lie at the end of the memory lent, so they start on a cache
// line, as the media unit asks, only if what they take is whole lines)
const _: () = assert!((BAND + RESIDUALS + TAIL).is_multiple_of(32));

/// What stays from picture to picture, beside the pixels.
pub struct Canvas {
    /// Which of the two was drawn last.
    newest: usize,
    edges: [Edges; 2 * COLS],
    /// The picture's first macroblock's.
    first: Edges,
    fade: [[u8; 256]; 2],
}

impl Default for Canvas {
    fn default() -> Self {
        Self::new()
    }
}

impl Canvas {
    /// Nothing drawn.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            newest: 0,
            edges: [Edges::NONE; 2 * COLS],
            first: Edges::NONE,
            fade: [[0; 256]; 2],
        }
    }

    /// [`Self::new`] made straight into `slot`.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Canvas {
            newest: 0,
            edges: @each Edges::NONE,
            first: Edges::NONE,
            fade: @each [0; 256],
        })
    }
}

/// A picture on its way from the parser to `out`.
pub struct Painter<'a> {
    canvas: &'a mut Canvas,
    work: &'a mut [u8],
    out: &'a mut dyn Out,
    size: (usize, usize),
    picture: Option<Picture>,
    ahead: Ahead,
}

/// Lines of the picture built on that the next macroblock most likely
/// wants: the ones this one's vectors would take there. They are asked for a
/// few at a time while its words are read, as the processor has four under
/// way at most and waits for a fifth; a line comes in 238 ns on the X51v,
/// and a wrong guess costs only itself.
#[derive(Clone, Copy, Default)]
struct Ahead {
    /// Each plane's next line in the work memory, how many are left, and
    /// how far apart they are.
    planes: [(usize, usize, usize); 3],
}

impl Ahead {
    /// Those of the macroblock at `at` moved by `v`, in the picture of
    /// `size` that starts at `base`.
    fn of(base: usize, (cols, rows): (usize, usize), at: (usize, usize), v: &Vectors) -> Self {
        let mut planes = [(0, 0, 0); 3];
        for (n, to) in planes.iter_mut().enumerate() {
            let (v, side, start) = match n {
                0 => (v.luma[usize::from(v.four)], 16, 0),
                _ => (v.chroma, 8, (n + 3) * 64 * cols * rows),
            };
            let (wide, tall) = ((cols * side) as i32, (rows * side) as i32);
            let left = (at.0 * side) as i32 + i32::from(v.x >> 2);
            let (right, top) = (
                left + side as i32 + 2,
                (at.1 * side) as i32 + i32::from(v.y >> 2) - 1,
            );
            let from = top.clamp(0, tall);
            let end = (top + side as i32 + 3).clamp(from, tall);
            // (its left part came with the macroblock before)
            if right < wide && left >= 0 && (right >> 5) != (right - side as i32) >> 5 {
                let first = base + start + (from * wide + right) as usize;
                *to = (first, (end - from) as usize, wide as usize);
            }
        }
        Self { planes }
    }

    /// The next few.
    #[inline]
    fn ask(&mut self, work: &[u8]) {
        let mut some = 4;
        for (at, left, step) in &mut self.planes {
            while *left > 0 && some > 0 {
                rp_hal_simd::lines::soon(work, *at);
                (*at, *left, some) = (*at + *step, *left - 1, some - 1);
            }
        }
    }
}

/// The work memory's parts.
struct Parts<'a> {
    now: Now<'a>,
    /// The two references: a P picture's in both.
    from: [&'a [u8]; 2],
    /// Where the finished lines of a picture others are built on stay.
    keep: Option<&'a mut [u8]>,
    residuals: &'a mut [u8],
    tail: &'a mut [u8],
}

fn get(b: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([b[2 * at], b[2 * at + 1]])
}

fn set(b: &mut [u8], at: usize, v: i16) {
    b[2 * at..2 * at + 2].copy_from_slice(&v.to_le_bytes());
}

/// Four residuals smoothed across an edge between intra blocks.
fn over(v: [i16; 4], k: usize) -> [i16; 4] {
    let mut line = v;
    filter::over(&mut line, k);
    line
}

fn cut(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Block `n`'s plane and first pixel in the picture.
const fn place((col, row): (usize, usize), n: usize) -> (usize, usize, usize) {
    if n < 4 {
        (0, col * 16 + n % 2 * 8, row * 16 + n / 2 * 8)
    } else {
        (n - 3, col * 8, row * 8)
    }
}

/// The work memory of a film `size` by its uses while macroblock row `row` of
/// a picture of `kind` is drawn; `newest`: which of the two was drawn last.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn parts(
    work: &mut [u8],
    size: (usize, usize),
    newest: usize,
    kind: Kind,
    row: usize,
) -> Parts<'_> {
    let (cols, rows) = size;
    let one = 384 * cols * rows;
    let (a, rest) = work.split_at_mut(one);
    let (b, rest) = rest.split_at_mut(one);
    let (band, rest) = rest.split_at_mut(cols * BAND);
    let (residuals, rest) = rest.split_at_mut(cols * RESIDUALS);
    let tail = &mut rest[..cols * TAIL];
    let (newest, older) = if newest == 0 { (a, b) } else { (b, a) };
    let (keep, from): (_, [&[u8]; 2]) = if kind == Kind::B {
        (None, [older, newest])
    } else {
        (Some(older), [newest, newest])
    };
    Parts {
        now: Now::band(band, cols, row),
        from,
        keep,
        residuals,
        tail,
    }
}

impl<'a> Painter<'a> {
    /// A picture of a film `size` macroblocks large to `out`, drawn in
    /// `work` ([`room`] bytes, those of the pictures before it still there).
    ///
    /// # Panics
    ///
    /// If `size` has no [`room`], or `work` is smaller or not made of words.
    #[must_use]
    pub fn new(
        canvas: &'a mut Canvas,
        work: &'a mut [u8],
        size: (usize, usize),
        out: &'a mut dyn Out,
    ) -> Self {
        let need = room(size.0, size.1).expect("a film that can be drawn");
        assert!(work.len() >= need, "too little to draw it in");
        assert!(work.as_ptr() as usize & 3 == 0, "whole words");
        Self {
            canvas,
            work,
            out,
            size,
            picture: None,
            ahead: Ahead::default(),
        }
    }

    /// The last picture others are built on, once more.
    ///
    /// # Errors
    /// `out`'s.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn again(&mut self) -> Result<(), Stopped> {
        let one = 64 * self.size.0 * self.size.1;
        let start = self.canvas.newest * 6 * one;
        for (plane, (from, to)) in [(0, 4), (4, 5), (5, 6)].into_iter().enumerate() {
            let wide = self.size.0 * if plane == 0 { 16 } else { 8 };
            let pixels = &self.work[start + from * one..start + to * one];
            self.out.rows(plane, 0, wide, pixels)?;
        }
        Ok(())
    }

    /// One macroblock's prediction, into the picture.
    #[inline(never)]
    fn predict(&mut self, picture: &Picture, mb: &Macroblock<'_>) {
        let (cols, rows) = self.size;
        let at = (mb.col as usize, mb.row as usize);
        // (borrowed: a copy of its 512 bytes was made for every macroblock)
        let fade = &self.canvas.fade;
        let faded = picture.fade.is_some();
        let Parts { mut now, from, .. } =
            parts(self.work, self.size, self.canvas.newest, picture.kind, at.1);
        let (wide, tall) = (cols * 16, rows * 16);
        let size = (wide as i32, tall as i32);
        let (first, second): ((usize, &Vectors), Option<&Vectors>) = match &mb.prediction {
            Prediction::Intra => return,
            Prediction::Past(v) => ((0, v), None),
            Prediction::Future(v) => ((1, v), None),
            Prediction::Both(p, f) => ((0, p), Some(f)),
        };
        for (which, v, mean) in [(first.0, Some(first.1), false), (1, second, true)] {
            let Some(v) = v else { continue };
            let seen = faded && which == 0;
            let luma = Luma {
                pixels: from[which],
                size,
                fade: seen.then_some(&fade[0]),
            };
            if v.four {
                for (n, &one) in v.luma.iter().enumerate() {
                    let (_, x, y) = place(at, n);
                    if laid(
                        &luma,
                        (x, y),
                        one,
                        picture,
                        8,
                        &mut spot(&mut now, 0, (x, y), mean),
                    ) {
                        continue;
                    }
                    // (without the unit alone: a quarter of a whole one, so
                    // that this is there once)
                    let mut whole = [[0; 4]; 16];
                    moved::<4, 5, 16>(&luma, (x, y), one, picture, &mut whole);
                    let block: [[u32; 2]; 8] = core::array::from_fn(|k| [whole[k][0], whole[k][1]]);
                    into(&mut now, 0, (x, y), &block, mean);
                }
            } else {
                let (x, y) = (at.0 * 16, at.1 * 16);
                let to = &mut spot(&mut now, 0, (x, y), mean);
                if !laid(&luma, (x, y), v.luma[0], picture, 16, to) {
                    let mut block = [[0; 4]; 16];
                    moved::<4, 5, 16>(&luma, (x, y), v.luma[0], picture, &mut block);
                    into(&mut now, 0, (x, y), &block, mean);
                }
            }
            for plane in 0..2 {
                let one = wide * tall;
                let plane_of = color::Plane {
                    pixels: &from[which][one + plane * one / 4..][..one / 4],
                    wide: wide / 2,
                    tall: tall / 2,
                    fade: seen.then_some(&fade[1]),
                };
                let to = (at.0 * 8, at.1 * 8);
                let down = picture.round_down;
                let spot = &mut spot(&mut now, plane + 1, to, mean);
                if !color::laid(&plane_of, to, v.chroma, down, spot) {
                    let block = color::predict(&plane_of, to, v.chroma, down);
                    into(&mut now, plane + 1, to, &block, mean);
                }
            }
        }
    }

    /// A row of macroblocks drawn: its smoothings as far as they can be done,
    /// and the lines nothing will change any more handed on.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn row(&mut self, picture: &Picture, row: usize) -> Result<(), Stopped> {
        if picture.overlap {
            self.overlap(picture, row);
        }
        let last = row + 1 == self.size.1;
        if picture.filter {
            for plane in 0..3 {
                self.smooth(picture, plane, row, last);
            }
        }
        let Parts { mut now, keep, .. } =
            parts(self.work, self.size, self.canvas.newest, picture.kind, row);
        now.finished_kept(self.out, keep, row, last)
    }

    /// Smooths between intra blocks in their residuals: this row's edges,
    /// and those to the row before it, whose last two lines were kept.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn overlap(&mut self, picture: &Picture, row: usize) {
        let cols = self.size.0;
        let mut intra = [0u8; 2 * COLS];
        for (to, e) in intra.iter_mut().zip(&self.canvas.edges) {
            *to = e.intra;
        }
        let of = |row: usize, col: usize, n: usize| intra[row % 2 * COLS + col] >> n & 1 != 0;
        let Parts {
            now,
            residuals: r,
            tail,
            ..
        } = parts(self.work, self.size, self.canvas.newest, picture.kind, row);
        let block = |col: usize, n: usize| (col * 6 + n) * 64;
        // Between columns.
        for col in 0..cols {
            for n in 0..6 {
                let (next, m) = match n {
                    0 | 2 => (col, n + 1),
                    1 | 3 => (col + 1, n - 1),
                    _ => (col + 1, n),
                };
                if next == cols || !of(row, col, n) || !of(row, next, m) {
                    continue;
                }
                let (a, b) = (block(col, n), block(next, m));
                for k in 0..8 {
                    let at = [a + k * 8 + 6, a + k * 8 + 7, b + k * 8, b + k * 8 + 1];
                    let v = over(at.map(|p| get(r, p)), k);
                    at.iter().zip(v).for_each(|(&p, v)| set(r, p, v));
                }
            }
        }
        // Between rows: to the row before, then inside this one.
        for col in 0..cols {
            for n in [0, 1, 4, 5] {
                if row > 0 && of(row, col, n) {
                    let m = if n < 4 { n + 2 } else { n };
                    if of(row - 1, col, m) {
                        let kept = (col * 4 + n % 4 + n / 4 * 2) * 16;
                        let below = block(col, n);
                        let (plane, x, y) = place((col, row), n);
                        for k in 0..8 {
                            let v = [
                                get(tail, kept + k),
                                get(tail, kept + 8 + k),
                                get(r, below + k),
                                get(r, below + 8 + k),
                            ];
                            let v = over(v, k);
                            set(r, below + k, v[2]);
                            set(r, below + 8 + k, v[3]);
                            for (line, v) in v[..2].iter().enumerate() {
                                let p = now.place(plane, x + k, y - 2 + line);
                                now.pixels[p] = cut(i32::from(*v) + 128);
                            }
                        }
                    }
                }
            }
            for n in [0, 1] {
                if of(row, col, n) && of(row, col, n + 2) {
                    let (a, b) = (block(col, n), block(col, n + 2));
                    for k in 0..8 {
                        let at = [a + 48 + k, a + 56 + k, b + k, b + 8 + k];
                        let v = over(at.map(|p| get(r, p)), k);
                        at.iter().zip(v).for_each(|(&p, v)| set(r, p, v));
                    }
                }
            }
            for n in 0..6 {
                if !of(row, col, n) {
                    continue;
                }
                let (from, (plane, x, y)) = (block(col, n), place((col, row), n));
                for line in 0..8 {
                    let p = now.place(plane, x, y + line);
                    for (k, to) in now.pixels[p..p + 8].iter_mut().enumerate() {
                        *to = cut(i32::from(get(r, from + line * 8 + k)) + 128);
                    }
                }
                if n > 1 {
                    let kept = (col * 4 + n - 2) * 16;
                    for k in 0..16 {
                        set(tail, kept + k, get(r, from + 48 + k));
                    }
                }
            }
        }
    }

    /// Smooths the edges of `plane` that macroblock row `row` completes.
    #[inline(never)]
    fn smooth(&mut self, picture: &Picture, plane: usize, row: usize, last: bool) {
        // In rows and columns of blocks.
        let per = if plane == 0 { 2 } else { 1 };
        let cols = self.size.0;
        // (borrowed: 45 copies a picture, 2 KB each, went through the cache)
        let edges = &self.canvas.edges;
        let all = self.canvas.first.intra & 1 != 0;
        let some = picture.kind == Kind::P;
        let now = parts(self.work, self.size, self.canvas.newest, picture.kind, row).now;
        let wide = now.wide(plane);
        // The macroblocks of a row of blocks, and the first block's number.
        let of = |r: usize| {
            let n = if plane == 0 { r % 2 * 2 } else { plane + 3 };
            (&edges[r / per % 2 * COLS..][..cols], n)
        };
        // The rows of blocks whose lower edge was reached with this row.
        let begin = (row * per).saturating_sub(1);
        let whole = (row + 1) * per - 1;
        let end = if last { whole + 1 } else { whole };
        let line = |p: &mut [u8], parts: u8, at: usize, over: usize, along: usize| {
            for part in 0..2 {
                if parts >> part & 1 != 0 {
                    filter::edge(p, at + part * 4 * along, over, along, 4, picture.quant);
                }
            }
        };
        for r in begin..whole {
            let ((above, n), (below, m)) = (of(r), of(r + 1));
            let mut at = now.place(plane, 0, r * 8 + 8);
            for (a, b) in above.iter().zip(below) {
                if some && !all && filter::still(a, b) {
                    at += 8 * per;
                    continue;
                }
                for side in 0..per {
                    let parts = if some {
                        filter::outer(all, (a, n + side), (b, m + side), true)
                    } else {
                        3
                    };
                    line(now.pixels, parts, at, wide, 1);
                    at += 8;
                }
            }
        }
        for r in begin..end {
            let (row, n) = of(r);
            let first = now.place(plane, 0, r * 8);
            if some {
                let mut at = first + 4 * wide;
                for e in row {
                    if filter::still(e, e) {
                        at += 8 * per;
                        continue;
                    }
                    for side in 0..per {
                        line(now.pixels, filter::inner(e, n + side, true), at, wide, 1);
                        at += 8;
                    }
                }
            }
            let mut at = first;
            for (k, e) in row.iter().enumerate() {
                if some
                    && !all
                    && row.get(k + 1).is_none_or(|next| filter::still(e, next))
                    && filter::still(e, e)
                {
                    at += 8 * per;
                    continue;
                }
                for side in 0..per {
                    at += 8;
                    let next = if side + 1 < per {
                        (e, n + side + 1)
                    } else if let Some(next) = row.get(k + 1) {
                        (next, n)
                    } else {
                        break;
                    };
                    let parts = if some {
                        filter::outer(all, (e, n + side), next, false)
                    } else {
                        3
                    };
                    line(now.pixels, parts, at, 1, wide);
                }
            }
            if some {
                let mut at = first + 4;
                for e in row {
                    if filter::still(e, e) {
                        at += 8 * per;
                        continue;
                    }
                    for side in 0..per {
                        line(now.pixels, filter::inner(e, n + side, false), at, 1, wide);
                        at += 8;
                    }
                }
            }
        }
    }
}

/// Where a block at `x`, `y` of `plane` goes.
fn spot<'a>(now: &'a mut Now<'_>, plane: usize, (x, y): (usize, usize), mean: bool) -> To<'a> {
    To {
        at: now.place(plane, x, y),
        step: now.wide(plane),
        pixels: now.pixels,
        mean,
    }
}

/// A block put where it goes, or meant with what is there: `W` words a line.
#[inline(never)]
fn into<const W: usize, const N: usize>(
    now: &mut Now<'_>,
    plane: usize,
    (x, y): (usize, usize),
    block: &[[u32; W]; N],
    mean: bool,
) {
    let (at, step) = (now.place(plane, x, y), now.wide(plane));
    let Some(pixels) = rp_hal_mem::bytes_as_words_mut(now.pixels) else {
        return;
    };
    for (row, from) in block.iter().enumerate() {
        let to = &mut pixels[at / 4 + row * (step / 4)..][..W];
        for (a, &b) in to.iter_mut().zip(from) {
            *a = if mean { color::mean4(*a, b) } else { b };
        }
    }
}

impl Sink for Painter<'_> {
    type Error = Stopped;

    fn start(&mut self, picture: &Picture) -> Result<(), Stopped> {
        self.picture = Some(*picture);
        if let Some((scale, shift)) = picture.fade {
            self.canvas.fade = fade(scale, shift);
        }
        Ok(())
    }

    #[inline]
    fn soon(&mut self) {
        self.ahead.ask(self.work);
    }

    fn macroblock(&mut self, mb: &Macroblock<'_>) -> Result<(), Stopped> {
        let Some(picture) = self.picture else {
            return Ok(());
        };
        let at = (mb.col as usize, mb.row as usize);
        let e = Edges::of(mb);
        self.canvas.edges[at.1 % 2 * COLS + at.0] = e;
        if at == (0, 0) {
            self.canvas.first = e;
        }
        self.predict(&picture, mb);
        self.ahead = Ahead::default();
        if let Prediction::Past(v) = &mb.prediction
            && at.0 + 1 < self.size.0
        {
            let which = if picture.kind == Kind::B {
                self.canvas.newest ^ 1
            } else {
                self.canvas.newest
            };
            let base = which * 384 * self.size.0 * self.size.1;
            self.ahead = Ahead::of(base, self.size, (at.0 + 1, at.1), v);
            self.ahead.ask(self.work);
        }
        let Parts { now, residuals, .. } =
            parts(self.work, self.size, self.canvas.newest, picture.kind, at.1);
        for (n, r) in mb.residuals.iter().enumerate() {
            let intra = mb.intra >> n & 1 != 0;
            if intra && picture.overlap {
                // Drawn once the row's are smoothed.
                let to = &mut residuals[(at.0 * 6 + n) * 128..][..128];
                for (to, v) in to.as_chunks_mut::<2>().0.iter_mut().zip(&r.0) {
                    *to = v.to_le_bytes();
                }
                continue;
            }
            if !intra && mb.parts[n] == 0 {
                continue;
            }
            let (plane, x, y) = place(at, n);
            let p = now.place(plane, x, y);
            rp_hal_simd::add_block(now.pixels, p, now.wide(plane), r, intra);
        }
        if at.0 + 1 == self.size.0 {
            self.row(&picture, at.1)?;
            if at.1 + 1 == self.size.1 && picture.kind != Kind::B {
                self.canvas.newest ^= 1;
            }
        }
        Ok(())
    }
}
