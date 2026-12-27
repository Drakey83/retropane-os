//! The 8 x 8 inverse transform MPEG-1, -2 and -4 define, twice: the X51v's
//! own ([`chip`], every sample of run night-mved-s10-0001), and as near the
//! ideal as 64-bit integers allow ([`ideal`], what the chip's was measured
//! against).

/// One of the chip's two passes over 8 values `step` apart from `at`:
/// 11 fraction bits gained, `last` dropped at the end, to the nearest.
fn pass(b: &mut [i64; 64], at: usize, step: usize, last: u32) {
    // 2048 * sqrt(2) * cos(k pi / 16)
    const W: [i64; 8] = [2048, 2841, 2676, 2408, 2048, 1609, 1108, 565];
    let v = |k: usize| b[at + k * step];
    let half = 1 << (last - 1);
    // A pair turned by its two constants.
    let turn = |a: i64, c: i64, k: usize| (W[k] * a + W[8 - k] * c, W[8 - k] * a - W[k] * c);
    let (even, odd) = ((v(0) << 11) + half, v(4) << 11);
    let (p, q) = turn(v(2), v(6), 2);
    let (a, c) = turn(v(1), v(7), 1);
    let (d, e) = turn(v(5), v(3), 5);
    let outer = [
        even + odd + p,
        even - odd + q,
        even - odd - q,
        even + odd - p,
    ];
    let (m, n) = (a - d, c - e);
    // 181 / 256 for 1 / sqrt(2).
    let inner = [a + d, (181 * (m + n)) >> 8, (181 * (m - n)) >> 8, c + e];
    for k in 0..4 {
        b[at + k * step] = (outer[k] + inner[k]) >> last;
        b[at + (7 - k) * step] = (outer[k] - inner[k]) >> last;
    }
}

/// The X51v's inverse transform of `block` (raster order), before the
/// prediction is added and the sum clamped: the MPEG-2 reference decoder's
/// integer one (Wang's), rows then columns with 3 fraction bits between;
/// but both passes alike, the second dropping no bits before its end.
#[must_use]
pub fn chip(block: &[i16; 64]) -> [i32; 64] {
    let mut b = block.map(i64::from);
    for k in 0..8 {
        pass(&mut b, k * 8, 1, 8);
    }
    for k in 0..8 {
        pass(&mut b, k, 8, 17);
    }
    b.map(|v| v as i32)
}

/// `C(u) / 2 * cos((2x + 1) u pi / 16)` in 2^-20 steps, by `u` then `x`.
const BASIS: [[i64; 8]; 8] = [
    [
        370_728, 370_728, 370_728, 370_728, 370_728, 370_728, 370_728, 370_728,
    ],
    [
        514_214, 435_930, 291_279, 102_284, -102_284, -291_279, -435_930, -514_214,
    ],
    [
        484_379, 200_636, -200_636, -484_379, -484_379, -200_636, 200_636, 484_379,
    ],
    [
        435_930, -102_284, -514_214, -291_279, 291_279, 514_214, 102_284, -435_930,
    ],
    [
        370_728, -370_728, -370_728, 370_728, 370_728, -370_728, -370_728, 370_728,
    ],
    [
        291_279, -514_214, 102_284, 435_930, -435_930, -102_284, 514_214, -291_279,
    ],
    [
        200_636, -484_379, 484_379, -200_636, -200_636, 484_379, -484_379, 200_636,
    ],
    [
        102_284, -291_279, 435_930, -514_214, 514_214, -435_930, 291_279, -102_284,
    ],
];

/// Fraction bits of [`ideal`]'s results.
pub const FRACTION: u32 = 10;

/// The ideal inverse transform of `block` (raster order), each sample in
/// 1 / 1024 steps, right to about 1 / 1000 of a level for coefficients in
/// -2048..=2047.
#[must_use]
pub fn ideal(block: &[i16; 64]) -> [i32; 64] {
    // Rows first: 2^-20 steps, 12 + 3 + 20 bits. Then columns: 2^-40,
    // 58 bits at most.
    let mut rows = [0i64; 64];
    for v in 0..8 {
        for x in 0..8 {
            rows[v * 8 + x] = (0..8)
                .map(|u| BASIS[u][x] * i64::from(block[v * 8 + u]))
                .sum();
        }
    }
    let mut out = [0i32; 64];
    const DOWN: u32 = 40 - FRACTION;
    for y in 0..8 {
        for x in 0..8 {
            let s: i64 = (0..8).map(|v| BASIS[v][y] * rows[v * 8 + x]).sum();
            out[y * 8 + x] = ((s + (1 << (DOWN - 1))) >> DOWN) as i32;
        }
    }
    out
}

/// [`ideal`]'s sample rounded to the nearest whole level, a half up, and
/// whether it lay within 1 / 256 of a half (where a rounding of the
/// chip's own is no error).
#[must_use]
pub const fn nearest(v: i32) -> (i32, bool) {
    const HALF: i32 = 1 << (FRACTION - 1);
    let part = v & ((1 << FRACTION) - 1);
    let tie = part >= HALF - 4 && part <= HALF + 4;
    // A tie computed a hair low is still a half.
    ((v + HALF + if tie { 4 } else { 0 }) >> FRACTION, tie)
}
