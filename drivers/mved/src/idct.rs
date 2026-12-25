//! The 8 x 8 inverse transform MPEG-1, -2 and -4 define, computed as near
//! the ideal as 64-bit integers allow: the reference the chip's own is
//! measured against (`rp-mved` S9). Not a fast one: a decoder never calls
//! it.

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
