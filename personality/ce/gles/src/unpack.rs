//! A PVRTC picture of four bits a texel, unpacked: for the emulator, whose
//! 2700G draws such a picture as one colour every 4 x 4 texels (R1353), and
//! for looking at a game's pictures on the PC.
//!
//! A block of 4 x 4 texels is 8 bytes: two bits a texel that say how far
//! between two pictures it lies, and one texel of each of those pictures,
//! which are a quarter as wide and high and drawn large, smoothed.

use rp_drv_mbx3d::tex;

/// The bytes of a picture `side` across; the smallest are two blocks wide.
#[must_use]
pub const fn bytes(side: u32) -> u32 {
    let n = blocks(side);
    n * n * 8
}

const fn blocks(side: u32) -> u32 {
    if side < 8 { 2 } else { side / 4 }
}

/// By how much a picture's level, `side` across, is made smaller: by 2 if
/// the picture itself is 256 across or more, for then it takes no more
/// memory than packed, and a smaller one is kept whole. (512 at first:
/// Heretic's first level took 9.5 MB of the 7 there are, packed 5.0, and
/// its sprites were drawn as white boxes; from 256 on it takes 6.0.)
#[must_use]
pub const fn less(side: u32, level: u32) -> u32 {
    if side << level >= 256 && side > 1 {
        2
    } else {
        1
    }
}

/// A block's colour of the first small picture or the second: red, green
/// and blue of 31, alpha of 15.
fn colour(word: u32, second: bool) -> [u32; 4] {
    let c = if second { word >> 16 } else { word };
    // (the first one's blue has a bit less: the word's lowest is the mode)
    if c >> 15 & 1 != 0 {
        let b = c & 31;
        let b = if second { b } else { b >> 1 << 1 | b >> 4 };
        return [c >> 10 & 31, c >> 5 & 31, b, 15];
    }
    let wide = |v: u32| v << 1 | v >> 3;
    let b = c & 15;
    let b = if second {
        wide(b)
    } else {
        b >> 1 << 2 | b >> 2
    };
    [wide(c >> 8 & 15), wide(c >> 4 & 15), b, (c >> 12 & 7) << 1]
}

/// The texel at `(x, y)` of the picture `b`, `side` across, as `0xAARRGGBB`.
#[must_use]
pub fn texel(b: &[u8], side: u32, x: u32, y: u32) -> u32 {
    let n = blocks(side);
    let block = |x: u32, y: u32| {
        let at = 8 * tex::twiddle(x % n, y % n) as usize;
        let word = |k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
        (word(at), word(at + 4))
    };
    // (a small picture's texel lies in the middle of its block)
    let (gx, gy) = (x + 4 * n - 2, y + 4 * n - 2);
    let (fx, fy) = (gx % 4, gy % 4);
    let near = [
        (gx / 4, gy / 4, (4 - fx) * (4 - fy)),
        (gx / 4 + 1, gy / 4, fx * (4 - fy)),
        (gx / 4, gy / 4 + 1, (4 - fx) * fy),
        (gx / 4 + 1, gy / 4 + 1, fx * fy),
    ];
    let (mut first, mut second) = ([0; 4], [0; 4]);
    for (x, y, much) in near {
        let c = block(x, y).1;
        let (p, q) = (colour(c, false), colour(c, true));
        for k in 0..4 {
            first[k] += p[k] * much;
            second[k] += q[k] * much;
        }
    }
    let (says, colours) = block(x / 4, y / 4);
    let how = says >> (2 * (y % 4 * 4 + x % 4)) & 3;
    // (the block's mode: even steps, or half and half with one clear)
    let (far, clear) = match (colours & 1, how) {
        (_, 0) => (0, false),
        (_, 3) => (8, false),
        (0, 1) => (3, false),
        (0, _) => (5, false),
        (_, how) => (4, how == 2),
    };
    let part = |k: usize, most: u32| {
        let sum = first[k] * (8 - far) + second[k] * far;
        (sum * 255 + 64 * most) / (128 * most)
    };
    let a = if clear { 0 } else { part(3, 15) };
    a << 24 | part(0, 31) << 16 | part(1, 31) << 8 | part(2, 31)
}

/// How much of pure magenta is mixed into `c`, of 31; all of it from
/// [`PURE`] on.
fn pink([r, g, b, a]: [u32; 4]) -> u32 {
    if a < 15 {
        0
    } else {
        r.min(b).saturating_sub(g)
    }
}
const PURE: u32 = 26;

/// The holes of a picture without alpha, `side` across, made holes: true
/// where it has some.
///
/// Iterate: pure magenta is how a picture without alpha says nothing here
/// (Heretic's sabreclaw has it inside its blades), and a packer that knows
/// nothing of it paints it. The usual cure looks at every texel and makes
/// it another picture, twice the size. A block has a clear step of its own,
/// so here the packed picture stays packed: only blocks by a hole are
/// touched, and the pink that was mixed into the colours round it is taken
/// out again, or it would show as the hole's edge.
#[cfg_attr(target_os = "none", optimize(size))]
pub fn holes(b: &mut [u8], side: u32) -> bool {
    let n = blocks(side);
    let at = |x: u32, y: u32| 8 * tex::twiddle(x % n, y % n) as usize;
    let word = |b: &[u8], k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
    let pinks = |c: u32| [false, true].map(|second| pink(colour(c, second)));
    // (a hole is a whole block of it somewhere, or it is only a colour)
    let whole = |c: &[u8; 8]| pinks(word(c, 4)).iter().all(|&p| p >= PURE);
    // (one with alpha of its own means its colours)
    let solid = |c: &[u8; 8]| word(c, 4) & 0x8000_8000 == 0x8000_8000;
    let all = b.as_chunks().0;
    if !all.iter().any(whole) || !all.iter().all(solid) {
        return false;
    }
    let was = b.to_vec();
    for y in 0..n {
        for x in 0..n {
            let near = |(dx, dy): (u32, u32)| {
                let c = word(&was, at(x + n + dx - 1, y + n + dy - 1) + 4);
                pinks(c).iter().any(|&p| p >= PURE)
            };
            if !(0..9).any(|k| near((k % 3, k / 3))) {
                continue;
            }
            let k = at(x, y);
            let (says, mut c) = (word(&was, k), word(&was, k + 4));
            // (more pink than not: clear. The others at the step nearest
            // theirs, of the three this kind of block has)
            let (mut now, mut some) = (0, false);
            for t in 0..16 {
                let (tx, ty) = (4 * x + t % 4, 4 * y + t / 4);
                let v = texel(&was, side, tx, ty);
                let [r, g, b] = [16, 8, 0].map(|s| v >> s & 255);
                let clear = r.min(b).saturating_sub(g) >= 128;
                some |= clear;
                let how = match says >> (2 * t) & 3 {
                    _ if clear => 2,
                    2 => 1,
                    how => how,
                };
                now |= how << (2 * t);
            }
            for second in [false, true] {
                let was = colour(c, second);
                let p = pink(was);
                if p == 0 {
                    continue;
                }
                // (nothing but pink: a grey no one sees)
                let [r, g, b] = if p >= PURE {
                    [12; 3]
                } else {
                    [0, 1, 2].map(|k| {
                        let less = if k == 1 { was[k] } else { was[k] - p };
                        (less * 31 / (31 - p)).min(31)
                    })
                };
                let new = 1 << 15 | r << 10 | g << 5 | b;
                c = if second {
                    c & 0xFFFF | new << 16
                } else {
                    c & 0xFFFF_0001 | new & !1
                };
            }
            if some {
                b[k..k + 4].copy_from_slice(&now.to_le_bytes());
                c |= 1;
            }
            b[k + 4..k + 8].copy_from_slice(&c.to_le_bytes());
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// Two blocks by two, all the same.
    fn all(says: u32, colours: u32) -> Vec<u8> {
        let one = [says.to_le_bytes(), colours.to_le_bytes()].concat();
        one.repeat(4)
    }

    #[test]
    fn a_texel_lies_between_its_two_colours_as_its_bits_say() {
        // the first black, the second white; a row of 0, 1, 2, 3
        let b = all(0b11_10_01_00, 0xFFFF_8000);
        let row: Vec<u32> = (0..4).map(|x| texel(&b, 8, x, 0) & 255).collect();
        assert_eq!(row, [0, 96, 159, 255], "eighths: 0, 3, 5, 8");
        assert_eq!(texel(&b, 8, 0, 0) >> 24, 255);
        // the other mode: half of each, and the third one clear
        let b = all(0b11_10_01_00, 0xFFFF_8001);
        let row: Vec<u32> = (0..4).map(|x| texel(&b, 8, x, 0)).collect();
        assert_eq!(row, [0xFF00_0000, 0xFF80_8080, 0x0080_8080, 0xFFFF_FFFF]);
        // one with alpha: 3 of 7, its colours of 15
        let b = all(0, 0x0000_3F00);
        assert_eq!(texel(&b, 8, 5, 6), 0x66FF_0000);
    }

    /// A blade's picture: grey, with a hole painted magenta in it. The hole
    /// is clear, the grey stays, and nothing pink is left to see.
    #[test]
    fn a_magenta_hole_is_a_hole() {
        let (grey, magenta) = (0x8000 | 0x4210u32, 0xFC1Fu32);
        let side = 32;
        let make = |hole: bool| {
            let mut b = alloc::vec![0; bytes(side) as usize];
            for y in 0..8 {
                for x in 0..8 {
                    let on = hole && (2..5).contains(&x) && (3..6).contains(&y);
                    let c = if on { magenta } else { grey };
                    let k = 8 * tex::twiddle(x, y) as usize;
                    b[k + 4..k + 8].copy_from_slice(&(c << 16 | c & !1).to_le_bytes());
                }
            }
            b
        };
        let mut plain = make(false);
        assert!(!holes(&mut plain, side));
        assert_eq!(plain, make(false), "one with none is left as it is");
        let was = make(true);
        let mut b = was.clone();
        assert!(holes(&mut b, side));
        let mut clear = 0;
        for y in 0..side {
            for x in 0..side {
                let (old, new) = (texel(&was, side, x, y), texel(&b, side, x, y));
                let [r, g, b] = [16, 8, 0].map(|s| new >> s & 255);
                let [p, q, s] = [16, 8, 0].map(|s| old >> s & 255);
                let hole = p.min(s) - q.min(p).min(s) >= 128;
                assert_eq!(new >> 24 == 0, hole, "{x} {y}");
                clear += u32::from(hole);
                if !hole {
                    assert!(r.min(b) < g + 12, "{x} {y}: pink left, {new:x}");
                }
            }
        }
        assert!((100..200).contains(&clear), "{clear} of 144");
    }

    #[test]
    fn a_big_sheet_takes_no_more_memory_than_packed() {
        for (side, by) in [(1024, 2), (256, 2), (128, 1), (8, 1)] {
            assert_eq!(less(side, 0), by);
            // (its smaller levels by as much, so each fits the last)
            assert_eq!(less(side / 4, 2), by);
        }
        let half = 1024 / less(1024, 0);
        assert_eq!(half * half * 2, bytes(1024));
    }

    #[test]
    fn colours_run_smoothly_from_block_to_block() {
        // left blocks black, right ones white (a block's x is the odd bit)
        let one = |c: u32| [0u32.to_le_bytes(), c.to_le_bytes()].concat();
        let (k, w) = (one(0x8000_8000), one(0x8000_FFFE));
        let b = [k.clone(), k, w.clone(), w].concat();
        let row: Vec<u32> = (0..8).map(|x| texel(&b, 8, x, 3) & 255).collect();
        assert_eq!(row, [128, 64, 0, 64, 128, 191, 255, 191]);
        assert_eq!((bytes(8), bytes(4), bytes(256)), (32, 32, 32768));
    }
}
