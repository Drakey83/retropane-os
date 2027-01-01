//! Color's prediction, by the CPU (ADR-0042 amendment B4): the 2700G has
//! only half pixels there, and its means drift over a film.
//!
//! The textbook way is four multiplies a pixel. Here a row's pixels lie two
//! to a word, so four words make the row, each row's first step serves the
//! two it lies between, and a fade is looked up on the few pixels read, not
//! on a copy of the whole reference.

use rp_hal_simd::film::{self, Between, From, To};

use crate::Mv;

/// Every other pixel of four, two to a word.
const LANES: u32 = 0x00FF_00FF;

/// One reference's plane of color, in rows `wide` apart without a border.
#[derive(Clone, Copy, Debug)]
pub struct Plane<'a> {
    /// Its pixels, `wide` x `tall`.
    pub pixels: &'a [u8],
    /// Its width, a multiple of 8.
    pub wide: usize,
    /// Its height, a multiple of 8.
    pub tall: usize,
    /// The brightness it is seen through ([`crate::fade`]'s second).
    pub fade: Option<&'a [u8; 256]>,
}

/// [`predict`]'s block straight into `to`, by the media unit; `false`, with
/// nothing done, where it can't.
pub fn laid(from: &Plane<'_>, (x, y): (usize, usize), v: Mv, down: bool, to: &mut To<'_>) -> bool {
    let left = x as i32 + i32::from(v.x >> 2);
    let top = y as i32 + i32::from(v.y >> 2);
    if from.fade.is_some()
        || left < 0
        || top < 0
        || left + 9 > from.wide as i32
        || top + 9 > from.tall as i32
    {
        return false;
    }
    let how = match ((v.x & 3) as usize, (v.y & 3) as usize) {
        (0, 0) => Between::On,
        at => Between::Mean {
            at,
            round: 8 - u32::from(down),
        },
    };
    let from = From {
        pixels: from.pixels,
        at: top as usize * from.wide + left as usize,
        step: from.wide,
    };
    film::lay(from, how, 8, to)
}

/// The 8 x 8 block at `x`, `y` moved by `v`, in quarters of a pixel. Past
/// the plane's edges the pixels are the edge's.
///
/// # Panics
///
/// If the plane has no pixels, or fewer than it says.
#[must_use]
pub fn predict(from: &Plane<'_>, (x, y): (usize, usize), v: Mv, down: bool) -> [[u32; 2]; 8] {
    let (wide, tall) = (from.wide as i32, from.tall as i32);
    let left = (x as i32 + i32::from(v.x >> 2)).clamp(-8, wide);
    let top = (y as i32 + i32::from(v.y >> 2)).clamp(-8, tall);
    let (fx, fy) = ((v.x & 3) as u32, (v.y & 3) as u32);
    let inside = left >= 0 && top >= 0 && left + 9 <= wide && top + 9 <= tall;
    let mut near = [0; 9 * 3];
    let words = match rp_hal_mem::bytes_as_words(from.pixels) {
        Some(words) if inside && from.fade.is_none() => Some(words),
        _ => None,
    };
    let (words, at, step) = if let Some(words) = words {
        (
            words,
            top as usize * from.wide + left as usize,
            from.wide / 4,
        )
    } else {
        fill(from, (left, top), &mut near);
        (&near[..], 0, 3)
    };
    let (words, shift) = (&words[at / 4..], at as u32 % 4 * 8);
    // A row's nine pixels, the last alone in its word.
    let line = |row: usize| -> [u32; 3] {
        let w = &words[row * step..][..3];
        // (two shifts: one by 32 is none)
        let on = |k: usize| w[k] >> shift | w[k + 1] << 1 << (31 - shift);
        [on(0), on(1), w[2] >> shift]
    };
    let mut out = [[0; 2]; 8];
    if fx | fy == 0 {
        for (row, to) in out.iter_mut().enumerate() {
            let [a, b, _] = line(row);
            *to = [a, b];
        }
        return out;
    }
    // A row between its columns: pixels 0 and 2, 1 and 3, 4 and 6, 5 and 7,
    // each four times itself at most 1020.
    let across = |row: usize| -> [u32; 4] {
        let [a, b, c] = line(row);
        let four = [a & LANES, a >> 8 & LANES, b & LANES, b >> 8 & LANES];
        if fx == 0 {
            return four.map(|v| v * 4);
        }
        let next = [
            four[1],
            four[0] >> 16 | four[2] << 16,
            four[3],
            four[2] >> 16 | (c & 0xFF) << 16,
        ];
        core::array::from_fn(|k| four[k] * (4 - fx) + next[k] * fx)
    };
    let half = if down { 0x0007_0007 } else { 0x0008_0008 };
    // (both steps by themselves: together they run out of registers)
    let rows: [[u32; 4]; 9] =
        core::array::from_fn(|k| if fy == 0 && k == 8 { [0; 4] } else { across(k) });
    for (row, to) in out.iter_mut().enumerate() {
        let (above, below) = (&rows[row], &rows[row + 1]);
        let one = |k: usize| (above[k] * (4 - fy) + below[k] * fy + half) >> 4 & LANES;
        *to = [one(0) | one(1) << 8, one(2) | one(3) << 8];
    }
    out
}

/// Nine lines of nine pixels from `left`, `top` on, three words apart: the
/// edge's past the edges, and seen through the fade.
#[inline(never)]
fn fill(from: &Plane<'_>, (left, top): (i32, i32), near: &mut [u32; 9 * 3]) {
    let (wide, tall) = (from.wide as i32, from.tall as i32);
    let near = rp_hal_mem::words_as_bytes_mut(near);
    for (row, to) in near.as_chunks_mut::<12>().0.iter_mut().enumerate() {
        let y = (top + row as i32).clamp(0, tall - 1) as usize;
        let line = &from.pixels[y * from.wide..][..from.wide];
        for (k, to) in to[..9].iter_mut().enumerate() {
            let v = line[(left + k as i32).clamp(0, wide - 1) as usize];
            *to = from.fade.map_or(v, |by| by[usize::from(v)]);
        }
    }
}

/// Four pixels' means, rounded up.
#[must_use]
#[inline]
pub const fn mean4(p: u32, q: u32) -> u32 {
    // (p + q + 1) / 2 in every byte, no carry between them.
    (p | q) - ((p ^ q) >> 1 & 0x7F7F_7F7F)
}
