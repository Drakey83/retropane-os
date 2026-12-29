//! Windows Media Video 8's pictures made by the CPU in cached memory, where
//! the film smooths its blocks' edges: a step the 2700G hasn't, in pictures
//! the next ones are built on (ADR-0042 amendment B7).
//!
//! Held against Windows' own decoder, not FFmpeg's, which smooths these films
//! by another format's filter and drifts from the first picture on. The
//! transform and the finer motion are read from FFmpeg 7.1's `wmv2dsp.c`,
//! under the crate's license; the edges' rule and the half blocks' rounding
//! were found from Windows' pictures.

use rp_mpeg4::{
    Macroblock, Mv, Prediction, Sink, Vectors,
    rows::{Now, Out, Stopped},
};

pub(crate) fn cut(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// A picture on its way from the parser to `out`.
pub(crate) struct Painter<'a> {
    pub(crate) now: Now<'a>,
    pub(crate) from: &'a [u8],
    pub(crate) out: &'a mut dyn Out,
    pub(crate) rows: usize,
    pub(crate) q: i32,
    pub(crate) down: bool,
    smooth: bool,
}

impl<'a> Painter<'a> {
    pub(crate) fn new(
        now: Now<'a>,
        from: &'a [u8],
        out: &'a mut dyn Out,
        rows: usize,
        (q, down, smooth): (i32, bool, bool),
    ) -> Self {
        Self {
            now,
            from,
            out,
            rows,
            q,
            down,
            smooth,
        }
    }

    /// The three blocks' predictions.
    #[inline(never)]
    fn predict(&mut self, (col, row): (usize, usize), v: &Vectors) {
        let (wide, tall) = (self.now.cols * 16, self.rows * 16);
        let near = fetch::<19>(
            self.from,
            (wide, tall),
            (col * 16, row * 16),
            if v.fine {
                (v.luma[0], 2)
            } else {
                (v.luma[0], 1)
            },
        );
        let mut made = [[0; 16]; 16];
        if v.fine {
            fine(&near, v.luma[0], &mut made);
        } else {
            halves(&near, v.luma[0], self.down, &mut made);
        }
        put(&mut self.now, 0, (col * 16, row * 16), &made);
        let one = wide * tall;
        for plane in 1..3 {
            let from = &self.from[one + (plane - 1) * one / 4..][..one / 4];
            let to = (col * 8, row * 8);
            let near = fetch::<11>(from, (wide / 2, tall / 2), to, (v.chroma, 1));
            let mut made = [[0; 8]; 8];
            halves(&near, v.chroma, self.down, &mut made);
            put(&mut self.now, plane, to, &made);
        }
    }

    /// The edges row `row` of macroblocks completes, every one between two
    /// blocks: those between rows of blocks first, everywhere, then those
    /// between columns.
    #[inline(never)]
    fn smooth(&mut self, plane: usize, row: usize, last: bool) {
        let per = if plane == 0 { 2 } else { 1 };
        let wide = self.now.wide(plane);
        let begin = (row * per).saturating_sub(1);
        let whole = (row + 1) * per - 1;
        let end = if last { whole + 1 } else { whole };
        for r in begin..whole {
            let at = self.now.place(plane, 0, r * 8 + 8);
            for x in 0..wide {
                line(self.now.pixels, at + x, wide, self.q);
            }
        }
        for y in begin * 8..end * 8 {
            let at = self.now.place(plane, 0, y);
            for x in (8..wide).step_by(8) {
                line(self.now.pixels, at + x, 1, self.q);
            }
        }
    }
}

impl Sink for Painter<'_> {
    type Error = Stopped;

    fn sum(&self, plane: usize, x: usize, y: usize) -> u32 {
        let (at, wide) = (self.now.place(plane, x, y), self.now.wide(plane));
        let rows = self.now.pixels[at..].chunks(wide).take(8);
        rows.flat_map(|r| &r[..8]).map(|&v| u32::from(v)).sum()
    }

    #[inline(never)]
    fn macroblock(&mut self, mb: &Macroblock<'_>) -> Result<(), Stopped> {
        let (col, row) = (mb.col as usize, mb.row as usize);
        let intra = match &mb.prediction {
            Prediction::Past(v) => {
                self.predict((col, row), v);
                false
            }
            _ => true,
        };
        let mut words = mb.words.iter();
        for n in 0..6 {
            if mb.coded >> (5 - n) & 1 == 0 {
                continue;
            }
            let mut shape = 0;
            let mut block = [0i32; 64];
            for &w in words.by_ref() {
                block[(w >> 1 & 63) as usize] = w as i32 >> 16;
                if w & 1 != 0 {
                    shape = w >> 8 & 3;
                    break;
                }
            }
            match shape {
                0 => inverse(&mut block),
                1 => wide_halves(&mut block),
                _ => tall_halves(&mut block),
            }
            let (plane, x, y) = if n < 4 {
                (0, col * 16 + n % 2 * 8, row * 16 + n / 2 * 8)
            } else {
                (n - 3, col * 8, row * 8)
            };
            for (line, r) in block.as_chunks::<8>().0.iter().enumerate() {
                let p = self.now.place(plane, x, y + line);
                for (to, &r) in self.now.pixels[p..p + 8].iter_mut().zip(r) {
                    *to = cut(r + if intra { 0 } else { i32::from(*to) });
                }
            }
        }
        if col + 1 == self.now.cols {
            let last = row + 1 == self.rows;
            if self.smooth {
                (0..3).for_each(|plane| self.smooth(plane, row, last));
            }
            self.now.finished(self.out, row, last)?;
        }
        Ok(())
    }
}

/// A block put where it goes.
fn put<const N: usize>(
    now: &mut Now<'_>,
    plane: usize,
    (x, y): (usize, usize),
    made: &[[u8; N]; N],
) {
    for (line, from) in made.iter().enumerate() {
        let p = now.place(plane, x, y + line);
        now.pixels[p..p + N].copy_from_slice(from);
    }
}

/// The `N` x `N` pixels from one up and left of where `v` (its parts in
/// `1 << bits`ths) points on, the picture's border going on outside it.
fn fetch<const N: usize>(
    from: &[u8],
    (wide, tall): (usize, usize),
    (x, y): (usize, usize),
    (v, bits): (Mv, u32),
) -> [[u8; N]; N] {
    let left = (x as i32 + i32::from(v.x >> bits)).clamp(-16, wide as i32) - 1;
    let top = (y as i32 + i32::from(v.y >> bits)).clamp(-16, tall as i32) - 1;
    let mut out = [[0; N]; N];
    let inside = left >= 0 && left as usize + N <= wide;
    for (row, to) in out.iter_mut().enumerate() {
        let y = (top + row as i32).clamp(0, tall as i32 - 1) as usize;
        let line = &from[y * wide..][..wide];
        if inside {
            to.copy_from_slice(&line[left as usize..][..N]);
        } else {
            for (k, to) in to.iter_mut().enumerate() {
                *to = line[(left + k as i32).clamp(0, wide as i32 - 1) as usize];
            }
        }
    }
    out
}

/// Half pixels: means.
fn halves<const N: usize, const M: usize>(
    near: &[[u8; M]; M],
    v: Mv,
    down: bool,
    out: &mut [[u8; N]; N],
) {
    let (right, below) = ((v.x & 1) as usize, (v.y & 1) as usize);
    // (one way alone: each pixel twice, the mean the same)
    let half = match (right + below, down) {
        (2, true) => 1,
        (1, true) => 0,
        _ => 2,
    };
    for (row, to) in out.iter_mut().enumerate() {
        let (a, b) = (&near[row + 1][1..], &near[row + 1 + below][1..]);
        for (k, to) in to.iter_mut().enumerate() {
            let sum = u32::from(a[k])
                + u32::from(a[k + right])
                + u32::from(b[k])
                + u32::from(b[k + right]);
            *to = ((sum + half) >> 2) as u8;
        }
    }
}

/// The finer motion: halves by four pixels, across then down; a quarter more
/// to the right is the mean with the pixel or half beside it.
fn fine(near: &[[u8; 19]; 19], v: Mv, out: &mut [[u8; 16]; 16]) {
    let of = |a: u8, b: u8, c: u8, d: u8| {
        cut((9 * (i32::from(b) + i32::from(c)) - i32::from(a) - i32::from(d) + 8) >> 4)
    };
    let mean = |a: u8, b: u8| (u32::from(a) + u32::from(b)).div_ceil(2) as u8;
    let (part, below) = (v.x & 3, v.y & 2 != 0);
    let mut across = [[0u8; 16]; 19];
    if part != 0 {
        for (to, from) in across.iter_mut().zip(near) {
            for (to, w) in to.iter_mut().zip(from.array_windows::<4>()) {
                *to = of(w[0], w[1], w[2], w[3]);
            }
        }
    }
    // The pixel beside: at whole places, itself down by a half if that is so.
    let beside = usize::from(part == 3) + 1;
    for (y, to) in out.iter_mut().enumerate() {
        for (x, to) in to.iter_mut().enumerate() {
            let whole = || {
                let x = x + beside;
                if below {
                    of(near[y][x], near[y + 1][x], near[y + 2][x], near[y + 3][x])
                } else {
                    near[y + 1][x]
                }
            };
            let half = || {
                if below {
                    of(
                        across[y][x],
                        across[y + 1][x],
                        across[y + 2][x],
                        across[y + 3][x],
                    )
                } else {
                    across[y + 1][x]
                }
            };
            *to = match part {
                0 => whole(),
                2 => half(),
                _ => mean(whole(), half()),
            };
        }
    }
}

/// One line across the edge before `at` smoothed: a pixel each side, by what
/// is odd about the step there against those beside it.
#[inline]
pub(crate) fn line(p: &mut [u8], at: usize, across: usize, q: i32) {
    let v = |k: usize| i32::from(p[at + k * across - 4 * across]);
    let step = v(3) - v(4);
    let most = step.abs() >> 1;
    if most == 0 {
        return;
    }
    let odd = |k: usize| (2 * (v(k) - v(k + 3)) - 5 * (v(k + 1) - v(k + 2)) + 4) >> 3;
    let here = odd(2);
    if here.abs() >= q || (here ^ step) >= 0 {
        return;
    }
    let more = here.abs() - odd(0).abs().min(odd(4).abs());
    if more <= 0 {
        return;
    }
    let by = ((5 * more) >> 3).min(most) * step.signum();
    let (a, b) = (v(3) - by, v(4) + by);
    p[at - across] = a as u8;
    p[at] = b as u8;
}

/// The format's own transform of 8 numbers: a row's (`first`) or, after it, a
/// column's.
#[inline(never)]
fn eight(v: [i32; 8], first: bool) -> [i32; 8] {
    const W: [i32; 8] = [2048, 2841, 2676, 2408, 2048, 1609, 1108, 565];
    let (half, by) = if first { (0, 0) } else { (4, 3) };
    let r = |x: i32| (x + half) >> by;
    let (a1, a7) = (r(W[1] * v[1] + W[7] * v[7]), r(W[7] * v[1] - W[1] * v[7]));
    let (a5, a3) = (r(W[5] * v[5] + W[3] * v[3]), r(W[3] * v[5] - W[5] * v[3]));
    let (a2, a6) = (r(W[2] * v[2] + W[6] * v[6]), r(W[6] * v[2] - W[2] * v[6]));
    let (a0, a4) = (r(W[0] * (v[0] + v[4])), r(W[0] * (v[0] - v[4])));
    let root = |x: i32| 181i32.wrapping_mul(x).wrapping_add(128) >> 8;
    let (s1, s2) = (root(a1 - a5 + a7 - a3), root(a1 - a5 - a7 + a3));
    let (half, by) = if first { (128, 8) } else { (8192, 14) };
    [
        a0 + a2 + a1 + a5,
        a4 + a6 + s1,
        a4 - a6 + s2,
        a0 - a2 + a7 + a3,
        a0 - a2 - a7 - a3,
        a4 - a6 - s2,
        a4 + a6 - s1,
        a0 + a2 - a1 - a5,
    ]
    .map(|v| (v + half) >> by)
}

/// The half blocks' of 4.
fn four(v: [i32; 4], by: u32) -> [i32; 4] {
    let (even, odd) = (2896 * (v[0] + v[2]), 2896 * (v[0] - v[2]));
    let (c, d) = (v[1] * 3784 + v[3] * 1567, v[1] * 1567 - v[3] * 3784);
    [even + c, odd + d, odd - d, even - c].map(|v| (v + (1 << (by - 1))) >> by)
}

/// A row by [`eight`], most of them with one number or none.
fn across(row: &mut [i32; 8]) {
    *row = if row[1..].iter().all(|&v| v == 0) {
        [row[0] << 3; 8]
    } else {
        // (16 bits, as the format's own: damage alone goes past them)
        eight(*row, true).map(|v| i32::from(v as i16))
    };
}

/// A column by [`eight`].
fn down(b: &mut [i32; 64], k: usize) {
    let v = eight(core::array::from_fn(|n| b[k + 8 * n]), false);
    for (n, v) in v.into_iter().enumerate() {
        b[k + 8 * n] = v;
    }
}

/// A whole block's residuals from its coefficients.
pub(crate) fn inverse(b: &mut [i32; 64]) {
    b.as_chunks_mut::<8>().0.iter_mut().for_each(across);
    (0..8).for_each(|k| down(b, k));
}

/// Two of 8 x 4, one over the other. (Within a level of Windows' own, a pixel
/// in a thousand off: its rounding isn't known.)
fn wide_halves(b: &mut [i32; 64]) {
    b.as_chunks_mut::<8>().0.iter_mut().for_each(across);
    for k in (0..8).chain(32..40) {
        let v = four(core::array::from_fn(|n| b[k + 8 * n]), 17);
        for (n, v) in v.into_iter().enumerate() {
            b[k + 8 * n] = v;
        }
    }
}

/// Two of 4 x 8, side by side.
fn tall_halves(b: &mut [i32; 64]) {
    for part in b.as_chunks_mut::<4>().0 {
        *part = four(*part, 8).map(|v| i32::from(v as i16));
    }
    (0..8).for_each(|k| down(b, k));
}
