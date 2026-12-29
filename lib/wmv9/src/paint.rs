//! A picture's pixels, made by the CPU in cached memory and handed on once,
//! finished, in rows (ADR-0042 amendment B6).
//!
//! Two pictures are kept, those others are built on; a new one of those is
//! drawn over the older. One nothing is built on is drawn in a band of two
//! rows of macroblocks. The smoothings follow the drawing a row of blocks
//! behind, while its pixels are still in the cache, in an order that gives
//! what smoothing the whole picture afterwards does: an edge changes one
//! pixel each side, so all it needs is that the edges before it in the
//! format's order that touch its eight are done.

use rp_mpeg4::rows::{BAND, Now};
pub use rp_mpeg4::rows::{Out, Stopped};

use crate::{
    COLS, Kind, MOST, Macroblock, Picture, Prediction, Sink, Vectors, color, fade,
    filter::{self, Edges},
    motion::{Luma, moved},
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

/// Bytes a macroblock's width of each: six blocks of 16 bits; two lines of all three.
const RESIDUALS: usize = 6 * 128;
const TAIL: usize = 2 * 2 * 32;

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
}

/// The work memory's parts.
struct Parts<'a> {
    now: Now<'a>,
    /// The two references: a P picture's in both.
    from: [&'a [u8]; 2],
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
    let (now, from): (_, [&[u8]; 2]) = if kind == Kind::B {
        (Now::band(band, cols, row), [older, newest])
    } else {
        (Now::whole(older, cols, rows), [newest, newest])
    };
    Parts {
        now,
        from,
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
        let fade = self.canvas.fade;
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
                    let mut block = [[0; 2]; 8];
                    moved::<2, 3, 8>(&luma, (x, y), one, picture, &mut block);
                    into(&mut now, 0, (x, y), &block, mean);
                }
            } else {
                let (x, y) = (at.0 * 16, at.1 * 16);
                let mut block = [[0; 4]; 16];
                moved::<4, 5, 16>(&luma, (x, y), v.luma[0], picture, &mut block);
                into(&mut now, 0, (x, y), &block, mean);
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
                let block = color::predict(&plane_of, to, v.chroma, picture.round_down);
                into(&mut now, plane + 1, to, &block, mean);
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
        let mut now = parts(self.work, self.size, self.canvas.newest, picture.kind, row).now;
        now.finished(self.out, row, last)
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
        let across = self.size.0 * per;
        let edges = self.canvas.edges;
        let first = self.canvas.first;
        let kind = picture.kind;
        let now = parts(self.work, self.size, self.canvas.newest, kind, row).now;
        let wide = now.wide(plane);
        let of = |c: usize, r: usize| {
            let n = if plane == 0 {
                r % 2 * 2 + c % 2
            } else {
                plane + 3
            };
            (&edges[r / per % 2 * COLS + c / per], n)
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
            for c in 0..across {
                let parts = filter::outer(kind, &first, of(c, r), of(c, r + 1), true);
                line(
                    now.pixels,
                    parts,
                    now.place(plane, c * 8, r * 8 + 8),
                    wide,
                    1,
                );
            }
        }
        for r in begin..end {
            if kind == Kind::P {
                for c in 0..across {
                    let (e, n) = of(c, r);
                    if e.inside >> n & 1 == 0 {
                        continue;
                    }
                    let parts = filter::inner(kind, e, n, true);
                    line(
                        now.pixels,
                        parts,
                        now.place(plane, c * 8, r * 8 + 4),
                        wide,
                        1,
                    );
                }
            }
            for c in 0..across - 1 {
                let parts = filter::outer(kind, &first, of(c, r), of(c + 1, r), false);
                line(
                    now.pixels,
                    parts,
                    now.place(plane, c * 8 + 8, r * 8),
                    1,
                    wide,
                );
            }
            if kind == Kind::P {
                for c in 0..across {
                    let (e, n) = of(c, r);
                    if e.inside >> n & 1 == 0 {
                        continue;
                    }
                    let parts = filter::inner(kind, e, n, false);
                    line(
                        now.pixels,
                        parts,
                        now.place(plane, c * 8 + 4, r * 8),
                        1,
                        wide,
                    );
                }
            }
        }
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
        let Parts { now, residuals, .. } =
            parts(self.work, self.size, self.canvas.newest, picture.kind, at.1);
        for (n, r) in mb.residuals.iter().enumerate() {
            let intra = mb.intra >> n & 1 != 0;
            if intra && picture.overlap {
                // Drawn once the row's are smoothed.
                let to = &mut residuals[(at.0 * 6 + n) * 128..][..128];
                for (to, v) in to.as_chunks_mut::<2>().0.iter_mut().zip(r) {
                    *to = v.to_le_bytes();
                }
                continue;
            }
            if !intra && mb.parts[n] == 0 {
                continue;
            }
            let (plane, x, y) = place(at, n);
            for (line, r) in r.as_chunks::<8>().0.iter().enumerate() {
                let p = now.place(plane, x, y + line);
                for (to, &r) in now.pixels[p..p + 8].iter_mut().zip(r) {
                    *to = cut(i32::from(r) + if intra { 128 } else { i32::from(*to) });
                }
            }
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
