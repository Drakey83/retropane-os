//! The filter two pixels at a time against the format's own sums, a pixel
//! at a time.

use super::*;
use crate::Kind;

fn cut(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

const TAPS: [[i32; 4]; 4] = [
    [0, 64, 0, 0],
    [-4, 53, 18, -3],
    [-1, 9, 9, -1],
    [-3, 18, 53, -4],
];

/// The same a pixel at a time, as the format says it.
fn told<const N: usize>(
    from: &[u8],
    (wide, tall): (i32, i32),
    (x, y): (usize, usize),
    v: Mv,
    picture: &Picture,
    fade: Option<&[u8; 256]>,
    out: &mut [[u8; N]; N],
) {
    let n = N as i32;
    let left = (x as i32 + i32::from(v.x >> 2)).clamp(-16, wide);
    let top = (y as i32 + i32::from(v.y >> 2)).clamp(-16, tall);
    let (fx, fy) = ((v.x & 3) as usize, (v.y & 3) as usize);
    let mut near = [0; 19 * 19];
    let inside = left >= 1 && top >= 1 && left + n + 2 <= wide && top + n + 2 <= tall;
    // `p`: the pixel up and left of the block's first.
    let (p, step) = if inside && fade.is_none() {
        let at = (top - 1) as usize * wide as usize + left as usize - 1;
        (&from[at..], wide as usize)
    } else {
        for (row, to) in near.chunks_exact_mut(N + 3).take(N + 3).enumerate() {
            let y = (top - 1 + row as i32).clamp(0, tall - 1) as usize;
            let line = &from[y * wide as usize..][..wide as usize];
            for (k, to) in to.iter_mut().enumerate() {
                *to = line[(left - 1 + k as i32).clamp(0, wide - 1) as usize];
            }
            if let Some(by) = fade {
                to.iter_mut().for_each(|v| *v = by[usize::from(*v)]);
            }
        }
        (&near[..], N + 3)
    };
    let down = i32::from(picture.round_down);
    let whole = |row: usize| &p[(row + 1) * step + 1..];
    if fx | fy == 0 {
        for (row, to) in out.iter_mut().enumerate() {
            to.copy_from_slice(&whole(row)[..N]);
        }
        return;
    }
    if !picture.bicubic {
        let (right, below) = (usize::from(fx != 0), usize::from(fy != 0));
        for (row, to) in out.iter_mut().enumerate() {
            let (a, b) = (&whole(row)[..=N], &whole(row + below)[..=N]);
            for (k, to) in to.iter_mut().enumerate() {
                let sum = [a[k], a[k + right], b[k], b[k + right]].map(i32::from);
                // (one way alone: each pixel twice, the mean the same)
                let half = if right + below == 2 {
                    2 - down
                } else {
                    2 - 2 * down
                };
                *to = ((sum.iter().sum::<i32>() + half) >> 2) as u8;
            }
        }
        return;
    }
    let bits = |f: usize| if f == 2 { 4 } else { 6 };
    let along = |w: &[i32; 4], v: [i32; 4]| w[0] * v[0] + w[1] * v[1] + w[2] * v[2] + w[3] * v[3];
    if fy == 0 {
        let (w, by) = (&TAPS[fx], bits(fx));
        let half = (1 << (by - 1)) - down;
        for (row, to) in out.iter_mut().enumerate() {
            let line = &p[(row + 1) * step..][..N + 3];
            for (to, s) in to.iter_mut().zip(line.array_windows::<4>()) {
                *to = cut((along(w, s.map(i32::from)) + half) >> by);
            }
        }
        return;
    }
    // Down first, a line at a time, then across it.
    let w = &TAPS[fy];
    let (first, last) = if fx == 0 { (1, N + 1) } else { (0, N + 3) };
    let (by, half) = if fx == 0 {
        (bits(fy), (1 << (bits(fy) - 1)) - (1 - down))
    } else {
        let shift = |f: usize| if f == 2 { 1 } else { 5 };
        let by = (shift(fx) + shift(fy)) >> 1;
        (by, (1 << (by - 1)) + down - 1)
    };
    let mut line = [0i32; 19];
    for (row, to) in out.iter_mut().enumerate() {
        let rows: [&[u8]; 4] = core::array::from_fn(|k| &p[(row + k) * step..][..N + 3]);
        for k in first..last {
            let v = [rows[0][k], rows[1][k], rows[2][k], rows[3][k]].map(i32::from);
            line[k] = (along(w, v) + half) >> by;
        }
        if fx == 0 {
            for (to, &v) in to.iter_mut().zip(&line[1..]) {
                *to = cut(v);
            }
        } else {
            for (to, s) in to.iter_mut().zip(line[..N + 3].array_windows::<4>()) {
                *to = cut((along(&TAPS[fx], *s) + 64 - down) >> 7);
            }
        }
    }
}

#[test]
fn every_place_between_pixels_is_the_formats_own_sum() {
    let mut seed = 0x1357_9BDFu32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let (wide, tall) = (48usize, 48usize);
    // (a plane more, as the color's lie after the luma)
    let mut words = vec![0u32; wide * tall * 3 / 8];
    let [dim, _] = crate::fade(20, 9);
    for round in 0..120_000u32 {
        if round % 500 == 0 {
            // Noise, then black and white only, then the taps' own signs:
            // the largest and smallest sums there are.
            let (kind, turn) = (round / 500 % 4, next() as usize);
            let pixels = rp_hal_mem::words_as_bytes_mut(&mut words);
            for (k, p) in pixels.iter_mut().enumerate() {
                let (x, y) = (k % wide + turn % 4, k / wide + turn / 4 % 4);
                let inner = |v: usize| matches!(v % 4, 1 | 2);
                *p = match kind {
                    0 => next() as u8,
                    1 => (next() >> 9 & 1) as u8 * 255,
                    2 => u8::from(inner(x) == inner(y)) * 255,
                    _ => u8::from(inner(x) != inner(y)) * 255,
                };
            }
        }
        let far = |n: u32| {
            if n & 0x700 == 0 {
                i16::MIN
            } else {
                (n % 320) as i16 - 160
            }
        };
        let v = Mv {
            x: far(next()),
            y: far(next()),
        };
        let bits = next();
        let picture = Picture {
            kind: Kind::P,
            quant: 1,
            round_down: bits & 1 != 0,
            bicubic: bits & 6 != 0,
            overlap: false,
            filter: false,
            fade: None,
        };
        let fade = (bits & 0x70 == 0).then_some(&dim);
        let size = (wide as i32, tall as i32);
        let at = (next() as usize % 5 * 8, next() as usize % 5 * 8);
        let pixels = rp_hal_mem::words_as_bytes(&words);
        let from = Luma { pixels, size, fade };
        let (mut a, mut b) = ([[0u32; 4]; 16], [[0u8; 16]; 16]);
        moved::<4, 5, 16>(&from, at, v, &picture, &mut a);
        told::<16>(pixels, size, at, v, &picture, fade, &mut b);
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(rp_hal_mem::words_as_bytes(a), b, "{v:?} {picture:?}");
        }
        let (mut a, mut b) = ([[0u32; 2]; 8], [[0u8; 8]; 8]);
        moved::<2, 3, 8>(&from, at, v, &picture, &mut a);
        told::<8>(pixels, size, at, v, &picture, fade, &mut b);
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(rp_hal_mem::words_as_bytes(a), b, "{v:?} {picture:?}");
        }
    }
}
