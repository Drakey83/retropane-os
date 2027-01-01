//! Luma's prediction, by the CPU (ADR-0042 amendment B6): the format's
//! filter of four taps, down the lines first, then across them.
//!
//! The textbook way is a multiply for every tap of every pixel and a clamp
//! for each. Here two pixels go through every step in one register, a half
//! of a word each. All sums fit: with the right number added they lie
//! between 0 and 65,535 in both steps, whatever the pixels ([`tests`] tries
//! the worst). That number also leaves one bit that says whether a pixel of
//! the two is past black or white, so the clamp is one look for both.
//! Memory is read four pixels a load, from whole words.

use rp_hal_simd::film::{self, Between, From, To};

use crate::{Mv, Picture};

/// Every other pixel of four, a half word each.
const LANES: u32 = 0x00FF_00FF;

/// The taps, in quarters of a pixel: they add up to 64, a half's to 16.
const TAPS: [[i32; 4]; 4] = [
    [0, 64, 0, 0],
    [-4, 53, 18, -3],
    [-1, 9, 9, -1],
    [-3, 18, 53, -4],
];

/// What an upright step's sums are raised by, so none is below 0.
const RAISED: i32 = 256;

/// The luma of the picture built on.
pub struct Luma<'a> {
    /// Its pixels, whole words from the first.
    pub pixels: &'a [u8],
    /// How wide (a multiple of 16) and tall.
    pub size: (i32, i32),
    /// The brightness it is seen through.
    pub fade: Option<&'a [u8; 256]>,
}

/// The same number in both halves of a word (it may be below 0: only the
/// two halves' sums must not be).
const fn both(v: i32) -> u32 {
    (v as u32).wrapping_mul(0x1_0001)
}

/// The taps over four pairs.
#[inline(always)]
fn along(w: [u32; 4], [a, b, c, d]: [u32; 4]) -> u32 {
    (a.wrapping_mul(w[0]))
        .wrapping_add(b.wrapping_mul(w[1]))
        .wrapping_add(c.wrapping_mul(w[2]))
        .wrapping_add(d.wrapping_mul(w[3]))
}

/// Two pixels raised by 512, within black and white.
#[inline(always)]
fn tight(v: u32) -> u32 {
    if v & 0x0100_0100 == 0 {
        v & LANES
    } else {
        clamped(v)
    }
}

#[cold]
#[inline(never)]
fn clamped(v: u32) -> u32 {
    let one = |v: u32| (v & 0x3FF).saturating_sub(512).min(255);
    one(v) | one(v >> 16) << 16
}

/// The pairs of a line's `K` words: pixels 0 and 2, 1 and 3 of each four.
type Line<const K: usize> = [[u32; 2]; K];

/// The pairs one and two pixels on from word `k`'s: 2 and 4, 3 and 5.
#[inline(always)]
fn on<const K: usize>(line: &Line<K>, k: usize) -> [u32; 2] {
    let ([a, b], [c, d]) = (line[k], line[k + 1]);
    [a >> 16 | c << 16, b >> 16 | d << 16]
}

/// The taps `w` across a line, `end` making pixels of each pair of sums.
#[inline(always)]
fn over<const W: usize, const K: usize>(
    w: [u32; 4],
    line: &Line<K>,
    to: &mut [u32; W],
    end: impl Fn(u32) -> u32,
) {
    for (k, to) in to.iter_mut().enumerate() {
        let ([a, b], [c, d]) = (line[k], on(line, k));
        let even = end(along(w, [a, b, c, d]));
        *to = even | end(along(w, [b, c, d, line[k + 1][0]])) << 8;
    }
}

/// Luma's block `n` wide at `x`, `y` moved by `v` straight into `to`, by the
/// media unit; `false`, with nothing done, where it can't ([`moved`] then).
pub fn laid(
    from: &Luma<'_>,
    (x, y): (usize, usize),
    v: Mv,
    picture: &Picture,
    n: usize,
    to: &mut To<'_>,
) -> bool {
    if !rp_hal_simd::unit() {
        return false;
    }
    let (side, (wide, tall)) = (n as i32, from.size);
    let left = (x as i32 + i32::from(v.x >> 2)).clamp(-16, wide);
    let top = (y as i32 + i32::from(v.y >> 2)).clamp(-16, tall);
    let inside = left >= 1 && top >= 1 && left + side + 2 <= wide && top + side + 2 <= tall;
    let at = ((v.x & 3) as usize, (v.y & 3) as usize);
    let down = picture.round_down;
    let how = match at {
        (0, 0) => Between::On,
        _ if picture.bicubic => Between::Taps { at, down },
        // Halves only, each of the four a quarter; one way, two of a half.
        (fx, fy) => Between::Mean {
            at: (usize::from(fx != 0) * 2, usize::from(fy != 0) * 2),
            round: 8 - u32::from(down) * if fx != 0 && fy != 0 { 4 } else { 8 },
        },
    };
    if inside && from.fade.is_none() {
        let from = From {
            pixels: from.pixels,
            at: (top * wide + left) as usize,
            step: wide as usize,
        };
        return film::lay(from, how, n, to);
    }
    // (the unit reads eight bytes past the last line's)
    #[repr(align(8))]
    struct Near([u32; 19 * 6 + 2]);
    let mut near = Near([0; 19 * 6 + 2]);
    if let Some(lines) = near.0.first_chunk_mut() {
        fill(from, (left - 1, top - 1), n + 3, lines);
    }
    let from = From {
        pixels: rp_hal_mem::words_as_bytes(&near.0),
        at: 24 + 1,
        step: 24,
    };
    film::lay(from, how, n, to)
}

/// Luma's block of `N` lines of `W` words (`K`: one more) at `x`, `y` moved
/// by `v`, in quarters of a pixel, into `out`. Past the picture's edges the
/// pixels are the edge's.
#[inline(never)]
pub fn moved<const W: usize, const K: usize, const N: usize>(
    from: &Luma<'_>,
    (x, y): (usize, usize),
    v: Mv,
    picture: &Picture,
    out: &mut [[u32; W]; N],
) {
    let (n, (wide, tall)) = (N as i32, from.size);
    let left = (x as i32 + i32::from(v.x >> 2)).clamp(-16, wide);
    let top = (y as i32 + i32::from(v.y >> 2)).clamp(-16, tall);
    let (fx, fy) = ((v.x & 3) as usize, (v.y & 3) as usize);
    let inside = left >= 1 && top >= 1 && left + n + 2 <= wide && top + n + 2 <= tall;
    let mut near = [0; 19 * 6];
    // `at`: the pixel up and left of the block's first; `step`: words a line.
    let words = match rp_hal_mem::bytes_as_words(from.pixels) {
        Some(words) if inside && from.fade.is_none() => Some(words),
        _ => None,
    };
    let (words, at, step) = if let Some(words) = words {
        let at = (top - 1) * wide + left - 1;
        (words, at as usize, wide as usize / 4)
    } else {
        fill(from, (left - 1, top - 1), N + 3, &mut near);
        (&near[..], 0, 6)
    };
    let down = i32::from(picture.round_down);
    let bicubic = picture.bicubic;
    // The first pixel read of a line is the one left of the block only for
    // the taps across; the first line the one above it only for those down.
    let at = at + usize::from(!bicubic || fx == 0);
    let first = usize::from(!bicubic || fy == 0);
    let words = &words[at / 4 + first * step..];
    let shift = at as u32 % 4 * 8;
    let line = |row: usize| -> [u32; K] {
        let w = &words[row * step..][..K + 1];
        if shift == 0 {
            core::array::from_fn(|k| w[k])
        } else {
            core::array::from_fn(|k| w[k] >> shift | w[k + 1] << (32 - shift))
        }
    };
    let pairs = |row: usize| -> Line<K> { line(row).map(|w| [w & LANES, w >> 8 & LANES]) };
    if fx | fy == 0 {
        for (row, to) in out.iter_mut().enumerate() {
            let w = line(row);
            to.copy_from_slice(&w[..W]);
        }
        return;
    }
    if !bicubic {
        // (one way alone: each pixel twice, the mean the same)
        let half = both(if fx != 0 && fy != 0 {
            2 - down
        } else {
            2 - 2 * down
        });
        let summed = |row: usize| -> [[u32; 2]; W] {
            let l = pairs(row);
            core::array::from_fn(|k| {
                let next = if fx == 0 {
                    l[k]
                } else {
                    [l[k][1], on(&l, k)[0]]
                };
                [l[k][0] + next[0], l[k][1] + next[1]]
            })
        };
        let mut above = summed(0);
        for (row, to) in out.iter_mut().enumerate() {
            let below = if fy == 0 { above } else { summed(row + 1) };
            for k in 0..W {
                let one = |n: usize| (above[k][n] + below[k][n] + half) >> 2 & LANES;
                to[k] = one(0) | one(1) << 8;
            }
            above = if fy == 0 && row + 1 < N {
                summed(row + 1)
            } else {
                below
            };
        }
        return;
    }
    let bits = |f: usize| if f == 2 { 4 } else { 6 };
    let across = TAPS[fx].map(|t| t as u32);
    if fy == 0 {
        let by = bits(fx);
        let add = both((512 << by) + (1 << (by - 1)) - down);
        for (row, to) in out.iter_mut().enumerate() {
            over(across, &pairs(row), to, |v| {
                tight(v.wrapping_add(add) >> by)
            });
        }
        return;
    }
    // All lines first, then down each column of pairs with three of its four
    // lines still in registers, then across.
    let mut l: [Line<K>; N] = core::array::from_fn(pairs);
    let below = [pairs(N), pairs(N + 1), pairs(N + 2)];
    let one = fx == 0;
    let (by, add) = if one {
        let by = bits(fy);
        (by, both((512 << by) + (1 << (by - 1)) - (1 - down)))
    } else {
        let shift = |f: usize| if f == 2 { 1 } else { 5 };
        let by = (shift(fx) + shift(fy)) >> 1;
        (by, both((RAISED << by) + (1 << (by - 1)) + down - 1))
    };
    for k in 0..if one { W } else { K } {
        for n in 0..2 {
            upright(&mut l, &below, (k, n), &TAPS[fy], add, by);
        }
    }
    if one {
        for (l, to) in l.iter().zip(out) {
            for (l, to) in l.iter().zip(to) {
                *to = tight(l[0]) | tight(l[1]) << 8;
            }
        }
        return;
    }
    // Raised by 128 at the end of both steps, the first's raise taken off.
    let last = both((128 << 7) + 64 - down - (RAISED << bits(fx)));
    for (l, to) in l.iter().zip(out) {
        over(across, l, to, |v| {
            tight((v.wrapping_add(last) >> 7 & 0x01FF_01FF) + both(384))
        });
    }
}

/// The taps `w` down one column of pairs, in place: `by` bits dropped after
/// `add`, each half left alone in its own.
#[inline(never)]
fn upright<const K: usize, const N: usize>(
    l: &mut [Line<K>; N],
    below: &[Line<K>; 3],
    (k, n): (usize, usize),
    w: &[i32; 4],
    add: u32,
    by: u32,
) {
    let (k, n) = (k % K, n % 2);
    let w = w.map(|t| t as u32);
    let kept = (0xFFFF >> by) * 0x1_0001;
    let end = |four: [u32; 4]| along(w, four).wrapping_add(add) >> by & kept;
    let (mut a, mut b, mut c) = (l[0][k][n], l[1][k][n], l[2][k][n]);
    for row in 0..N - 3 {
        let d = l[row + 3][k][n];
        l[row][k][n] = end([a, b, c, d]);
        (a, b, c) = (b, c, d);
    }
    for (row, below) in below.iter().enumerate() {
        let d = below[k][n];
        l[N - 3 + row][k][n] = end([a, b, c, d]);
        (a, b, c) = (b, c, d);
    }
}

/// `lines` lines of the picture from `left`, `top` on, 19 pixels each and
/// six words apart: the edge's past the edges, and seen through the fade.
#[inline(never)]
fn fill(from: &Luma<'_>, (left, top): (i32, i32), lines: usize, near: &mut [u32; 19 * 6]) {
    let (wide, tall) = from.size;
    let near = rp_hal_mem::words_as_bytes_mut(near);
    for (row, to) in near
        .as_chunks_mut::<24>()
        .0
        .iter_mut()
        .take(lines)
        .enumerate()
    {
        let y = (top + row as i32).clamp(0, tall - 1) as usize;
        let line = &from.pixels[y * wide as usize..][..wide as usize];
        for (k, to) in to[..19].iter_mut().enumerate() {
            let v = line[(left + k as i32).clamp(0, wide - 1) as usize];
            *to = from.fade.map_or(v, |by| by[usize::from(v)]);
        }
    }
}

#[cfg(test)]
mod tests;
