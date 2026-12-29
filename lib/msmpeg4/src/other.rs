//! Windows Media Video 8's other kind of key picture ("J"): each block is
//! predicted from the finished, smoothed pixels beside it, one of twelve
//! ways, so the chip can't draw it and the CPU does, in cached memory
//! (ADR-0042 amendment B7). Read from FFmpeg 7.1's `intrax8.c` and
//! `intrax8dsp.c`, under the crate's license; its pictures are Windows' own
//! decoder's to the bit.
//!
//! **What others do.** FFmpeg expands every book into lookups, 110 KB, and
//! draws in a whole picture. **Here** a picture's seven books are laid out
//! as it names them (1 KB), the rest stay packed (6 KB), and a band of two
//! rows of macroblocks is all the picture needs.

use rp_mpeg4::{bits::Bits, rows::Now};

use crate::{
    other_tables::{AC, DC, ESCAPES, MIX, ORIENT_HIGH, ORIENT_LOW, STEPS, WEIGHTS},
    paint::{cut, inverse, line},
    tables::SCANS,
};

/// A book as a picture uses it: where each code ends, 16 bits, and what it
/// means.
struct Laid<const N: usize> {
    ends: [u16; N],
    means: &'static [u16; N],
    set: bool,
}

impl<const N: usize> Laid<N> {
    const fn none(any: &'static [u16; N]) -> Self {
        Self {
            ends: [0; N],
            means: any,
            set: false,
        }
    }

    fn lay(&mut self, book: &'static [u16; N]) {
        let mut at = 0u32;
        for (end, &m) in self.ends.iter_mut().zip(book) {
            at += 1 << (16 - (m >> 8));
            // (the last one's is past them all)
            *end = (at - 1).min(0xFFFF) as u16;
        }
        (self.means, self.set) = (book, true);
    }

    #[inline]
    fn read(&self, b: &mut Bits<'_>) -> i32 {
        let next = b.peek(16) as u16;
        let k = self.ends.partition_point(|&e| e < next).min(N - 1);
        b.skip(u32::from(self.means[k] >> 8));
        i32::from(self.means[k] & 0xFF)
    }
}

/// The picture under way.
pub(crate) struct Other {
    q: i32,
    /// The colors' first coefficients' step.
    q_color: i32,
    smooth: bool,
    steps: bool,
    ac: [Laid<77>; 4],
    dc: [Laid<34>; 3],
    orient: Laid<12>,
    /// Of the last two rows of blocks: how many coefficients, and whether it
    /// was predicted straight across or down.
    said: [[u8; 2]; 2 * rp_mpeg4::MOST_COLS],
}

/// The pixels about a block: the two columns left of it (from the bottom),
/// the corner, the row above it and 8 further, the row above that.
struct About([u8; 41]);
const NEAR: usize = 8;
const CORNER: usize = 16;
const TOP: usize = 17;
const FAR: usize = 33;

/// The data makes no sense from here on.
pub(crate) struct Lost;

/// What a block is predicted with.
struct Guess {
    /// Which edges of the picture it is at: left 1, top 2, right 4.
    edges: u32,
    orient: usize,
    raw: usize,
    /// All about it the same: its one level.
    flat: Option<i32>,
    /// Coefficients its neighbors had.
    run: i32,
}

impl Other {
    /// Begun: `q` the picture's step, the bits after its head in `b`.
    pub(crate) fn new(b: &mut Bits<'_>, q: i32, smooth: bool) -> Self {
        Self {
            q,
            q_color: if q < 5 { q } else { q + ((q + 3) >> 3) },
            smooth,
            steps: b.flag(),
            ac: [const { Laid::none(&AC[0][0][0]) }; 4],
            dc: [const { Laid::none(&DC[0][0]) }; 3],
            orient: Laid::none(&ORIENT_LOW[0]),
            said: [[0; 2]; 2 * rp_mpeg4::MOST_COLS],
        }
    }

    /// A row of macroblocks into `now`.
    pub(crate) fn row(
        &mut self,
        b: &mut Bits<'_>,
        now: &mut Now<'_>,
        row: usize,
    ) -> Result<(), Lost> {
        for y in 2 * row..2 * row + 2 {
            for x in 0..2 * now.cols {
                if b.over() {
                    return Err(Lost);
                }
                let guess = self.about(x, y, 2 * now.cols);
                self.block(b, now, 0, (x, y), guess)?;
                if x & y & 1 != 0 {
                    let (x, y) = (x / 2, y / 2);
                    for plane in 1..3 {
                        let mut guess = Guess {
                            edges: u32::from(x == 0)
                                | u32::from(y == 0) << 1
                                | u32::from(x + 1 == now.cols) << 2,
                            orient: 0,
                            raw: 0,
                            flat: None,
                            run: 0,
                        };
                        guess.orient = match guess.edges & 3 {
                            0 => usize::from(self.said[2 * x][0] & 3) << 2,
                            1 => 4,
                            _ => 8,
                        };
                        self.block(b, now, plane, (x, y), guess)?;
                    }
                }
            }
        }
        if b.over() { Err(Lost) } else { Ok(()) }
    }

    /// What the blocks about a luma one say of it.
    fn about(&self, x: usize, y: usize, wide: usize) -> Guess {
        let edges = u32::from(x == 0) | u32::from(y == 0) << 1 | u32::from(x + 1 == wide) << 2;
        let (odd, even) = (y & 1, 1 - (y & 1));
        let (run, orient) = match edges & 3 {
            3 => (16, 0),
            1 => (self.said[0][even] >> 2, 1),
            2 => (self.said[x - 1][0] >> 2, 2),
            _ => {
                let above = self.said[x][even];
                let left = self.said[x - 1][odd];
                let corner = self.said[x - 1][even];
                let mut run = above.min(left);
                if x & y != 0 {
                    run = run.min(corner);
                }
                let i = 0xFFEA_F4C4u32 >> (2 * (above & 3) + 8 * (left & 3)) & 3;
                let orient = if i == 3 {
                    0x00FF_EAD8u32 >> (2 * u32::from(corner & 3) + 8 * u32::from(self.q > 12)) & 3
                } else {
                    i
                };
                (run >> 2, orient as usize)
            }
        };
        Guess {
            edges,
            orient,
            raw: 0,
            flat: None,
            run: run.into(),
        }
    }

    /// The pixels about a block into one line; their range and sum.
    fn gather(
        now: &Now<'_>,
        plane: usize,
        (x, y): (usize, usize),
        edges: u32,
    ) -> (About, i32, i32) {
        let mut a = About([0x80; 41]);
        if edges & 3 == 3 {
            return (a, 0, 0x80 * 19);
        }
        let wide = now.wide(plane);
        let at = now.place(plane, 8 * x, 8 * y);
        let p = &now.pixels[..];
        let (mut low, mut high, mut sum) = (255, 0, 0);
        let mut count = |v: u8| {
            (low, high) = (v.min(low), v.max(high));
            sum += i32::from(v);
        };
        if edges & 1 == 0 {
            for i in 0..8 {
                let at = at + i * wide;
                a.0[7 - i] = p[at - 2];
                a.0[NEAR + 7 - i] = p[at - 1];
                count(p[at - 1]);
            }
        }
        if edges & 2 == 0 {
            let top = &p[at - wide..];
            top[..8].iter().for_each(|&v| count(v));
            a.0[TOP..TOP + 8].copy_from_slice(&top[..8]);
            if edges & 4 == 0 {
                a.0[TOP + 8..TOP + 16].copy_from_slice(&top[8..16]);
            } else {
                a.0[TOP + 8..TOP + 16].fill(top[7]);
            }
            a.0[FAR..].copy_from_slice(&p[at - 2 * wide..][..8]);
        }
        if edges & 3 == 0 {
            a.0[CORNER] = p[at - wide - 1];
            sum += i32::from(a.0[CORNER]);
        } else {
            let mean = (sum + 4) >> 3;
            if edges & 1 != 0 {
                a.0[..=CORNER].fill(mean as u8);
            } else {
                a.0[CORNER..].fill(mean as u8);
            }
            sum += mean * 9;
        }
        sum += i32::from(a.0[TOP + 8]) + i32::from(a.0[TOP + 9]);
        (a, i32::from(high) - i32::from(low), sum)
    }

    /// One block, whole and smoothed to the two finished beside it.
    fn block(
        &mut self,
        b: &mut Bits<'_>,
        now: &mut Now<'_>,
        plane: usize,
        (x, y): (usize, usize),
        mut g: Guess,
    ) -> Result<(), Lost> {
        let (about, range, sum) = Self::gather(now, plane, (x, y), g.edges);
        let color = plane > 0;
        let step = if color { self.q_color } else { self.q };
        if range < step || range < 3 {
            g.orient = 0;
            if range < 3 {
                g.flat = Some(((sum + 9) * 6899) >> 17);
            }
        }
        if !color {
            if range < 2 * self.q {
                g.orient = match g.orient {
                    _ if g.edges & 3 != 0 => 0,
                    1 => 11,
                    2 => 10,
                    n => n,
                };
            } else {
                const WAYS: [[u8; 12]; 3] = [
                    [0, 8, 4, 10, 11, 2, 6, 9, 1, 3, 5, 7],
                    [4, 0, 8, 11, 10, 3, 5, 2, 6, 9, 1, 7],
                    [8, 0, 4, 10, 11, 1, 7, 2, 6, 9, 3, 5],
                ];
                if !self.orient.set {
                    let low = self.q < 13;
                    let which = b.get(1 + u32::from(low)) as usize;
                    self.orient.lay(if low {
                        &ORIENT_LOW[which]
                    } else {
                        &ORIENT_HIGH[which]
                    });
                }
                g.raw = self.orient.read(b) as usize;
                g.orient = WAYS[g.orient.min(2)][g.raw.min(11)].into();
            }
        }
        let mut block = [0i32; 64];
        let (level, count, mut zero) = self.levels(b, color, &g, &mut block)?;
        let at = now.place(plane, 8 * x, 8 * y);
        let wide = now.wide(plane);
        if let (Some(flat), 0, -1..=1) = (g.flat, count, level) {
            let by = ((1 << 16) + (step >> 1)) / step;
            // (smoothed even with nothing of its own)
            zero = false;
            let level = level + ((flat * by + (1 << 12)) >> 13);
            let v = cut((level * step + 4) >> 3);
            for row in now.pixels[at..].chunks_mut(wide).take(8) {
                row[..8].fill(v);
            }
        } else {
            block[0] = level * step;
            if !(-1..=1).contains(&level) && g.edges & 3 != 3 {
                beside(&mut block, 0x006A_017Cu32 >> (2 * g.orient) & 3);
            }
            let mut made = [[0u8; 8]; 8];
            match g.flat {
                Some(v) => made = [[v as u8; 8]; 8],
                None => predict(&about.0, g.orient, &mut made),
            }
            if !zero {
                inverse(&mut block);
            }
            let rows = now.pixels[at..].chunks_mut(wide);
            for ((to, made), r) in rows.zip(&made).zip(block.as_chunks::<8>().0) {
                for ((to, &m), &r) in to.iter_mut().zip(made).zip(r) {
                    *to = if zero { m } else { cut(i32::from(m) + r) };
                }
            }
        }
        if !color {
            let straight = u8::from(g.orient == 4) + 2 * u8::from(g.orient == 8);
            self.said[x][y & 1] = (count << 2) as u8 | straight;
        }
        if self.smooth {
            if g.edges & 2 == 0 && !(zero && g.orient | 4 == 4) {
                smooth(now.pixels, at, wide, 1, self.q);
            }
            if g.edges & 1 == 0 && !(zero && g.orient | 8 == 8) {
                smooth(now.pixels, at, 1, wide, self.q);
            }
        }
        Ok(())
    }

    /// A block's levels: its first one, how many others, and whether there is
    /// nothing at all.
    fn levels(
        &mut self,
        b: &mut Bits<'_>,
        color: bool,
        g: &Guess,
        block: &mut [i32; 64],
    ) -> Result<(i32, i32, bool), Lost> {
        let low = usize::from(self.q < 13);
        let mode = if color { 2 } else { usize::from(g.run != 0) };
        if !self.dc[mode].set {
            let which = b.get(3) as usize;
            self.dc[mode].lay(&DC[low][which]);
        }
        let i = self.dc[mode].read(b);
        let (mut last, i) = (i > 16, if i > 16 { i - 17 } else { i });
        let mut level = 0;
        if i > 0 {
            const FROM: [i32; 17] = [0, 1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193];
            let c = (i + 1) >> 1;
            let e = b.get((c - i32::from(c > 1)) as u32) as i32;
            level = FROM[i as usize] + (e >> 1);
            if e & 1 != 0 {
                level = -level;
            }
        }
        if last {
            return Ok((level, 0, level == 0));
        }
        let steps = self.steps && (color || g.raw >= 3);
        let (mut mode, most) = match g.raw {
            _ if color => (1, 64),
            5.. => (0, 64),
            _ if g.run > 1 => (2, g.run),
            _ => (3, 64),
        };
        let scan = &SCANS[[0, 2, 3, 3][0x0092_8548usize >> (2 * g.orient) & 3]];
        let (mut place, mut count) = (0, 0);
        self.book(b, mode, low);
        while !last {
            count += 1;
            if count >= most {
                mode = 3;
                self.book(b, 3, low);
            }
            let (run, size);
            (run, size, last) = pair(self.ac[mode].read(b), b);
            place += run as usize + 1;
            if place > 63 {
                return Err(Lost);
            }
            let mut v = (size + 1) * 2 * self.q + ((self.q - 1) | 1);
            if b.flag() {
                v = -v;
            }
            if steps {
                v = (v * i32::from(STEPS[place])) >> 8;
            }
            block[usize::from(scan[place])] = i32::from(v as i16);
        }
        Ok((level, count, false))
    }

    fn book(&mut self, b: &mut Bits<'_>, mode: usize, low: usize) {
        if !self.ac[mode].set {
            let which = b.get(3) as usize;
            self.ac[mode].lay(&AC[low][mode >> 1][which]);
        }
    }
}

/// A coefficient's run, its size less one, and whether it is the last.
fn pair(i: i32, b: &mut Bits<'_>) -> (i32, i32, bool) {
    match i {
        0..46 => {
            let (last, i) = (i > 22, if i > 22 { i - 23 } else { i });
            let size = 0x00E5_0000 >> (i & 0x1E) & 3;
            (i & (0x0001_030F >> (size << 3)), size, last)
        }
        46..73 => {
            let [bits, run, size] = ESCAPES[i as usize - 46];
            let e = b.get((bits & 7).into()) as i32;
            let more = |on: bool| if on { e } else { 0 };
            let runs = bits & 8 != 0;
            (
                i32::from(run) + more(runs),
                i32::from(size) + more(!runs),
                i > 58,
            )
        }
        73 | 74 => {
            let both = i32::from(MIX[b.get(5) as usize]);
            (both >> 4, both & 15, i & 1 == 0)
        }
        _ => {
            let size = b.get(if i & 1 != 0 { 4 } else { 7 }) as i32;
            let run = b.get(6) as i32;
            (run, size, b.flag())
        }
    }
}

/// What a step in the block's level does beside its neighbor, taken off.
fn beside(block: &mut [i32; 64], way: u32) {
    let dc = block[0];
    let part = |x: i32| (x * dc + 0x8000) >> 16;
    match way {
        0 => {
            const OFF: [i32; 7] = [3811, 487, 506, 135, 173, 61, 42];
            for (k, x) in (1..).zip(OFF) {
                block[k] -= part(x);
                block[8 * k] -= part(x);
            }
            // (x, y): c, c, b, a, g
            for (x, places) in [
                (135, &[10, 17, 11, 25][..]),
                (61, &[13, 41]),
                (42, &[12, 33, 36]),
                (1084, &[9]),
            ] {
                places.iter().for_each(|&p| block[p] += part(x));
            }
        }
        1 | 2 => {
            let step = if way == 1 { 8 } else { 1 };
            for (k, x) in [(1, 6269), (3, 708), (5, 172), (7, 73)] {
                block[k * step] -= part(x);
            }
        }
        _ => {}
    }
}

/// The twelve ways a block is predicted from the pixels about it.
fn predict(a: &[u8; 41], way: usize, out: &mut [[u8; 8]; 8]) {
    if way == 0 {
        return blend(a, out);
    }
    for (y, row) in out.iter_mut().enumerate() {
        for (x, to) in row.iter_mut().enumerate() {
            let mean = |p: u8, q: u8| ((u32::from(p) + u32::from(q) + 1) >> 1) as u8;
            let (near, top) = (u32::from(a[NEAR + 7 - y]), u32::from(a[TOP + x]));
            let (x32, y32) = (x as u32, y as u32);
            *to = match way {
                1 => a[TOP + (2 * y + x + 2).min(15)],
                2 => a[TOP + 1 + y + x],
                3 => a[TOP + y.div_ceil(2) + x],
                4 => mean(a[TOP + x], a[FAR + x]),
                5 if 2 * x < y => a[NEAR + 9 + 2 * x - y],
                5 => a[TOP + x - y.div_ceil(2)],
                6 => a[CORNER + x - y],
                7 if x > 2 * y => mean(a[CORNER - 1 + x - 2 * y], a[CORNER + x - 2 * y]),
                7 => a[NEAR + 8 - y + x / 2],
                8 => mean(a[7 - y], a[NEAR + 7 - y]),
                9 => a[NEAR + 6 - (x + y).min(6)],
                10 => ((near * (8 - x32) + top * x32 + 4) >> 3) as u8,
                _ => ((near * y32 + top * (8 - y32) + 4) >> 3) as u8,
            };
        }
    }
}

/// The way without a direction: every pixel about it, weighed by how far.
fn blend(a: &[u8; 41], out: &mut [[u8; 8]; 8]) {
    let mut sums = [[[0u32; 8]; 2]; 2];
    for (which, sums) in sums.iter_mut().enumerate() {
        for i in 0..if which == 0 { 12 } else { 8 } {
            let v = u32::from(if which == 0 {
                a[TOP + i]
            } else {
                a[NEAR + 7 - i]
            }) << 4;
            let from = match i {
                0..8 => 0,
                8 | 9 => 5,
                _ => 7,
            };
            let [even, odd] = &mut *sums;
            for (j, (even, odd)) in even.iter_mut().zip(odd).enumerate().skip(from) {
                let p = i.abs_diff(j);
                *(if p & 1 == 0 { even } else { odd }) += v >> (p >> 1);
            }
        }
        let [even, odd] = sums;
        // (181 / 256: a half's root)
        even.iter_mut()
            .zip(odd)
            .for_each(|(e, o)| *e += (*o * 181 + 128) >> 8);
    }
    for (y, row) in out.iter_mut().enumerate() {
        for (x, to) in row.iter_mut().enumerate() {
            let [down, across] = WEIGHTS[8 * y + x].map(u32::from);
            *to = ((sums[0][0][x] * down + sums[1][0][y] * across + 0x8000) >> 16) as u8;
        }
    }
}

/// Eight lines across the edge before `at` smoothed: flat ones over four
/// pixels, the rest as [`line`] does.
fn smooth(p: &mut [u8], at: usize, across: usize, along: usize, q: i32) {
    let near = (q + 10) >> 3;
    for k in 0..8 {
        let at = at + k * along;
        let v: [i32; 10] = core::array::from_fn(|n| i32::from(p[at + n * across - 5 * across]));
        let like = |a: usize| i32::from((v[a] - v[a + 1]).abs() <= near);
        let first: i32 = (1..5).map(like).sum();
        if first > 0 && first + (5..9).map(like).sum::<i32>() + like(0) >= 6 {
            let (low, high) = v[1..9]
                .iter()
                .fold((255, 0), |(l, h), &x| (x.min(l), x.max(h)));
            if high - low < 2 * q {
                let made = [
                    4 * v[2] + 3 * v[3] + v[7],
                    3 * v[2] + 3 * v[4] + 2 * v[7],
                    2 * v[2] + 3 * v[5] + 3 * v[7],
                    v[2] + 3 * v[6] + 4 * v[7],
                ];
                for (n, m) in made.into_iter().enumerate() {
                    p[at + n * across - 2 * across] = ((m + 4) >> 3) as u8;
                }
                continue;
            }
        }
        line(p, at, across, q);
    }
}
