//! The two smoothings of blocks' edges: between intra blocks, in their
//! residuals, and the one inside the prediction loop, in the pixels.
//!
//! Which edges the second one smooths ([`outer`], [`inner`]) is what Windows'
//! own decoder does, not what the standard or FFmpeg say: found from its
//! pictures (2026-12-25, `tools/video/compare_wmv9.py`). Its encoder
//! predicts from pictures smoothed the same way, so any other rule drifts a
//! little more with every P picture. Three of them look like slips:
//!
//! - between blocks 2 and 3 it takes the marks of block 1 for block 2's;
//! - a block in quarters counts as whole at its outer edges;
//! - in a picture whose first block is intra, all edges before the blocks of
//!   one-vector macroblocks are smoothed.

use crate::{Macroblock, Prediction, Size};

/// Smooths the edge between two intra blocks: `at` is the first place past
/// it, `across` the step over it, `along` the step to the next of its 8.
/// All edges between columns first, then those between rows.
pub fn overlap(v: &mut [i16], at: usize, across: usize, along: usize) {
    for k in 0..8 {
        let p = at + k * along;
        let places = [p - 2 * across, p - across, p, p + across];
        let mut four = places.map(|p| v[p]);
        over(&mut four, k);
        places.iter().zip(four).for_each(|(&p, f)| v[p] = f);
    }
}

/// Line `k` of an edge's 8: the two places before it and the two past it.
pub fn over(v: &mut [i16; 4], k: usize) {
    let [a, b, c, d] = v.map(i32::from);
    let (r1, r2) = if k.is_multiple_of(2) { (4, 3) } else { (3, 4) };
    let (d1, d2) = (a - d, a - d + b - c);
    *v = [
        ((a * 8 - d1 + r1) >> 3) as i16,
        ((b * 8 - d2 + r2) >> 3) as i16,
        ((c * 8 + d2 + r1) >> 3) as i16,
        ((d * 8 + d1 + r2) >> 3) as i16,
    ];
}

/// One line over an edge; whether the edge is one to smooth.
#[inline(never)]
fn line(v: &mut [u8], p: usize, across: usize, quant: i32) -> bool {
    // Most edges are none: two pixels say so.
    let from = p - 4 * across;
    let Some(v) = v.get_mut(from..=from + 7 * across) else {
        return false;
    };
    let get = |k: usize| i32::from(v[k * across]);
    let (before, after) = (get(3), get(4));
    let gap = before - after;
    let most = gap.abs() >> 1;
    if most == 0 {
        return false;
    }
    let bend = |k: usize| (2 * (get(k) - get(k + 3)) - 5 * (get(k + 1) - get(k + 2)) + 4) >> 3;
    let step = bend(2);
    if step.abs() >= quant {
        return false;
    }
    let least = bend(0).abs().min(bend(4).abs());
    if least >= step.abs() {
        return false;
    }
    // Toward each other, never past the middle.
    if (step < 0) == (gap > 0) {
        let by = ((5 * (step.abs() - least)) >> 3).min(most) * gap.signum();
        v[3 * across] = (before - by) as u8;
        v[4 * across] = (after + by) as u8;
    }
    true
}

/// Smooths `length` pixels (4, 8 or 16) of an edge in the picture: `at` the
/// first pixel past it, `across` the step over it, `along` the step to the
/// next. Reads 4 pixels each side, changes 1 each side at most. Order: the
/// edges between rows of 8 x 8 blocks, those of 8 x 4s inside them, then
/// the same between columns.
pub fn edge(v: &mut [u8], at: usize, across: usize, along: usize, length: usize, quant: u8) {
    let (most, step) = (quant, across.max(along));
    let quant = i32::from(quant);
    for four in (0..length).step_by(4) {
        if rp_hal_simd::edge::edge(v, at + four * along, step, along == 1, most) {
            continue;
        }
        // The third line speaks for its four.
        if line(v, at + (four + 2) * along, across, quant) {
            for k in [0, 1, 3] {
                line(v, at + (four + k) * along, across, quant);
            }
        }
    }
}

/// What choosing the edges to smooth needs of a macroblock, two words a
/// block: every edge asks for two blocks', 3,600 a picture of 320 x 240.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    /// As the macroblock's.
    pub intra: u8,
    /// Its blocks' vectors, both halves in one.
    vectors: [u32; 6],
    /// What else is told of each: bits 0-3 the parts coded (bit 3 the first,
    /// then across, then down), [`INTRA`], [`FOUR`], and the edges inside,
    /// from [`ROWS`] and from [`COLUMNS`] on, as [`inner`] says them.
    told: [u16; 6],
    /// One vector for all, nothing coded: no edge inside it is smoothed, and
    /// none to another such with the same vector ([`still`]).
    quiet: bool,
}

/// An intra block.
const INTRA: u16 = 1 << 4;
/// Its macroblock has four vectors.
const FOUR: u16 = 1 << 5;
/// The first of the two bits of the edge between rows 3 and 4.
const ROWS: u16 = 6;
/// Of that between columns 3 and 4.
const COLUMNS: u16 = 8;

impl Edges {
    /// None at all.
    pub const NONE: Self = Self {
        intra: 0,
        vectors: [0; 6],
        told: [0; 6],
        quiet: false,
    };

    /// Those of `mb`. Only a P picture's are ever asked for.
    #[must_use]
    pub fn of(mb: &Macroblock<'_>) -> Self {
        let v = match mb.prediction {
            Prediction::Past(v) => v,
            _ => crate::Vectors::default(),
        };
        Self::new(mb.intra, mb.parts, mb.sizes, &v)
    }

    /// Those of a macroblock whose blocks are so.
    #[must_use]
    pub fn new(intra: u8, parts: [u8; 6], sizes: [Size; 6], v: &crate::Vectors) -> Self {
        let [a, b, c, d] = v.luma;
        let vectors = [a, b, c, d, v.chroma, v.chroma]
            .map(|v| u32::from(v.x as u16) | u32::from(v.y as u16) << 16);
        let quiet = intra == 0 && parts == [0; 6] && a == b && b == c && c == d;
        if quiet {
            return Self {
                intra,
                vectors,
                told: [if v.four { FOUR } else { 0 }; 6],
                quiet,
            };
        }
        let told = core::array::from_fn(|n| {
            let is = if intra >> n & 1 != 0 { INTRA } else { 0 } | if v.four { FOUR } else { 0 };
            let p = u16::from(parts[n]);
            let two = |first: u16, second: u16| {
                u16::from(p & first != 0) | u16::from(p & second != 0) << 1
            };
            is | match sizes[n] {
                _ if p == 0 => 0,
                Size::Whole => p,
                Size::Wide => p | two(10, 5) << ROWS,
                Size::Tall => p | two(12, 3) << COLUMNS,
                // (its outer edges are smoothed whole)
                Size::Quarters => 15 | two(10, 5) << ROWS | two(12, 3) << COLUMNS,
            }
        });
        Self {
            intra,
            vectors,
            told,
            quiet,
        }
    }
}

/// Whether no edge between `a` and `b` (or inside it, the two the same) is
/// smoothed, in a picture whose first block isn't intra: told at once for
/// most of a film, where each edge was asked for (7,000 a picture).
#[must_use]
#[inline(always)]
pub fn still(a: &Edges, b: &Edges) -> bool {
    a.quiet && b.quiet && a.vectors[0] == b.vectors[0] && a.vectors[4] == b.vectors[4]
}

/// The parts smoothed (bit 0 the first four pixels, bit 1 the others) of the
/// edge between block `n` of `a` and block `m` of `b`: `b`'s is the one
/// below (`below`) or to the right. `all`: every one is, unless `b` has four
/// vectors (the picture's first block is intra); a picture not a P has all
/// smoothed, without asking.
#[must_use]
#[inline]
pub fn outer(all: bool, (a, n): (&Edges, usize), (b, m): (&Edges, usize), below: bool) -> u8 {
    let (p, q) = (a.told[n], b.told[m]);
    if (p | q) & INTRA != 0 || a.vectors[n] != b.vectors[m] || all && q & FOUR == 0 {
        return 3;
    }
    let v = if below {
        (p | (q & 15) >> 2) << 1
    } else {
        let p = if n == 2 { a.told[1] } else { p };
        p | (q & 15) >> 1
    };
    // The first part is the higher bit of the two.
    (v >> 2 & 1 | if below { v & 2 } else { v << 1 & 2 }) as u8
}

/// The same of the edge inside block `n` of `e`: between its rows 3 and 4
/// (`below`), or columns.
#[must_use]
#[inline]
pub fn inner(e: &Edges, n: usize, below: bool) -> u8 {
    let told = e.told[n];
    if told & INTRA != 0 {
        return 0;
    }
    (told >> if below { ROWS } else { COLUMNS } & 3) as u8
}
