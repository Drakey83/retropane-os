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

use crate::{Kind, Macroblock, Mv, Prediction, Size};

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
#[inline(always)]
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
    let quant = i32::from(quant);
    for four in (0..length).step_by(4) {
        // The third line speaks for its four.
        if line(v, at + (four + 2) * along, across, quant) {
            for k in [0, 1, 3] {
                line(v, at + (four + k) * along, across, quant);
            }
        }
    }
}

/// What choosing the edges to smooth needs of a macroblock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    /// As the macroblock's.
    pub intra: u8,
    /// As its.
    pub parts: [u8; 6],
    /// As its.
    pub sizes: [Size; 6],
    /// Its blocks that may have an edge inside, all others none.
    pub inside: u8,
    /// Whether it has four vectors.
    pub four: bool,
    /// Its blocks' vectors, the chroma ones' last.
    pub vectors: [Mv; 5],
}

impl Edges {
    /// None at all.
    pub const NONE: Self = Self {
        intra: 0,
        parts: [0; 6],
        sizes: [Size::Whole; 6],
        inside: 0,
        four: false,
        vectors: [Mv { x: 0, y: 0 }; 5],
    };

    /// Those of `mb`. Only a P picture's are ever asked for.
    #[must_use]
    pub fn of(mb: &Macroblock<'_>) -> Self {
        let v = match mb.prediction {
            Prediction::Past(v) => v,
            _ => crate::Vectors::default(),
        };
        let [a, b, c, d] = v.luma;
        Self {
            intra: mb.intra,
            parts: mb.parts,
            sizes: mb.sizes,
            inside: (0..6).fold(0, |all, n| {
                all | u8::from(mb.parts[n] != 0 && mb.sizes[n] != Size::Whole) << n
            }),
            four: v.four,
            vectors: [a, b, c, d, v.chroma],
        }
    }
}

/// The parts smoothed (bit 0 the first four pixels, bit 1 the others) of the
/// edge between block `n` of `a` and block `m` of `b`: `b`'s is the one
/// below (`below`) or to the right. `first` is the picture's first
/// macroblock.
#[must_use]
pub fn outer(
    kind: Kind,
    first: &Edges,
    (a, n): (&Edges, usize),
    (b, m): (&Edges, usize),
    below: bool,
) -> u8 {
    if kind != Kind::P
        || a.intra >> n & 1 != 0
        || b.intra >> m & 1 != 0
        || a.vectors[n.min(4)] != b.vectors[m.min(4)]
        || first.intra & 1 != 0 && !b.four
    {
        return 3;
    }
    let marks = |e: &Edges, n: usize| match (e.parts[n], e.sizes[n]) {
        (1.., Size::Quarters) => 15,
        (parts, _) => parts,
    };
    let n = if !below && n == 2 { 1 } else { n };
    // Bit 3 the first part, then across, then down.
    let (p, q) = (marks(a, n), marks(b, m));
    if below {
        let v = p | q >> 2;
        v >> 1 & 1 | (v & 1) << 1
    } else {
        let v = p | q >> 1;
        v >> 2 & 1 | (v & 1) << 1
    }
}

/// The same of the edge inside block `n` of `e`: between its rows 3 and 4
/// (`below`), or columns.
#[must_use]
pub fn inner(kind: Kind, e: &Edges, n: usize, below: bool) -> u8 {
    if kind != Kind::P || e.intra >> n & 1 != 0 {
        return 0;
    }
    let p = e.parts[n];
    match (e.sizes[n], below) {
        (Size::Quarters | Size::Wide, true) => u8::from(p & 10 != 0) | u8::from(p & 5 != 0) << 1,
        (Size::Quarters | Size::Tall, false) => u8::from(p & 12 != 0) | u8::from(p & 3 != 0) << 1,
        _ => 0,
    }
}
