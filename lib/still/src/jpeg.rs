//! Baseline JPEG (ITU-T T.81), 8 bits, gray or YCbCr at any sampling, with
//! restart marks. Progressive and arithmetic ones are refused.

use super::{Still, be16, rgb};
use alloc::vec::Vec;

const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
/// `cos((2x + 1) u pi / 16) / 2` in 4,096ths, `/ sqrt 2` more for `u` 0: a
/// row for each `u`.
const WAVES: [[i32; 8]; 8] = [
    [1448, 1448, 1448, 1448, 1448, 1448, 1448, 1448],
    [2009, 1703, 1138, 400, -400, -1138, -1703, -2009],
    [1892, 784, -784, -1892, -1892, -784, 784, 1892],
    [1703, -400, -2009, -1138, 1138, 2009, 400, -1703],
    [1448, -1448, -1448, 1448, 1448, -1448, -1448, 1448],
    [1138, -2009, 400, 1703, -1703, -400, 2009, -1138],
    [784, -1892, 1892, -784, -784, 1892, -1892, 784],
    [400, -1138, 1703, -2009, 2009, -1703, 1138, -400],
];

/// A code: how many of each length, then their values.
#[derive(Clone, Copy, Default)]
struct Code<'a> {
    counts: &'a [u8],
    values: &'a [u8],
}

/// One of the picture's colors.
#[derive(Default)]
struct Lane {
    name: u8,
    /// Blocks across and down in a unit.
    each: (usize, usize),
    steps: usize,
    codes: (usize, usize),
    dc: i32,
    /// Its own pixels, `across` a row.
    px: Vec<u8>,
    across: usize,
}

struct Bits<'a> {
    b: &'a [u8],
    at: usize,
    bits: u32,
    have: u32,
}

impl Bits<'_> {
    /// The next `n` bits; zeros past the end.
    fn take(&mut self, n: u32) -> i32 {
        while self.have < n {
            let mut b = 0;
            if let Some(&c) = self.b.get(self.at) {
                // (a mark isn't of the picture: it stays, and zeros come)
                if c != 0xFF {
                    b = c;
                    self.at += 1;
                } else if self.b.get(self.at + 1) == Some(&0) {
                    b = c;
                    self.at += 2;
                }
            }
            self.bits = self.bits << 8 | u32::from(b);
            self.have += 8;
        }
        self.have -= n;
        (self.bits >> self.have & ((1 << n) - 1)) as i32
    }

    /// The next value by code `c`.
    fn value(&mut self, c: Code<'_>) -> Option<u8> {
        let (mut code, mut first, mut from) = (0, 0, 0);
        for &n in c.counts {
            code = code << 1 | self.take(1);
            let n = i32::from(n);
            if code - first < n {
                return c.values.get((from + code - first) as usize).copied();
            }
            from += n;
            first = (first + n) << 1;
        }
        None
    }

    /// A number of `n` bits, those under half of them negative.
    fn number(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        let v = self.take(n);
        if v < 1 << (n - 1) {
            v - (1 << n) + 1
        } else {
            v
        }
    }

    /// Past the next restart mark; whether there was one.
    fn restart(&mut self) -> bool {
        self.have = 0;
        while let Some(m) = self.b.get(self.at..self.at + 2) {
            match m {
                [0xFF, 0xD0..=0xD7] => {
                    self.at += 2;
                    return true;
                }
                [0xFF, 0] => self.at += 2,
                [0xFF, 1..=0xFE] => return false,
                _ => self.at += 1,
            }
        }
        false
    }
}

pub fn read(file: &[u8]) -> Option<Still> {
    let mut steps = [[1u16; 64]; 4];
    let mut codes = [Code::default(); 8];
    let mut lanes: Vec<Lane> = Vec::new();
    let (mut w, mut h, mut again) = (0, 0, 0);
    let mut at = 2;
    loop {
        while *file.get(at)? != 0xFF || *file.get(at + 1)? == 0xFF {
            at += 1;
        }
        let mark = file[at + 1];
        let n = be16(file, at + 2)?;
        let mut b = file.get(at + 4..(at + 2 + n).max(at + 4))?;
        at += 2 + n;
        match mark {
            0xDB => {
                while let Some((&t, rest)) = b.split_first() {
                    let wide = 1 + usize::from(t >> 4 != 0);
                    let to = steps.get_mut(usize::from(t & 15))?;
                    for (k, to) in to.iter_mut().enumerate() {
                        *to = if wide == 2 {
                            be16(rest, 2 * k)? as u16
                        } else {
                            u16::from(*rest.get(k)?)
                        };
                    }
                    b = rest.get(64 * wide..)?;
                }
            }
            0xC4 => {
                while let Some((&t, rest)) = b.split_first() {
                    let counts = rest.get(..16)?;
                    let n = counts.iter().map(|&c| usize::from(c)).sum::<usize>();
                    let values = rest.get(16..16 + n)?;
                    let place = usize::from(t >> 4) * 4 + usize::from(t & 15);
                    *codes.get_mut(place)? = Code { counts, values };
                    b = &rest[16 + n..];
                }
            }
            0xDD => again = be16(b, 0)?,
            0xC0 | 0xC1 => {
                if b.first() != Some(&8) || !lanes.is_empty() {
                    return None;
                }
                (h, w) = (be16(b, 1)?, be16(b, 3)?);
                let n = usize::from(*b.get(5)?);
                if n != 1 && n != 3 {
                    return None;
                }
                for l in b.get(6..6 + 3 * n)?.as_chunks::<3>().0 {
                    let each = (usize::from(l[1] >> 4), usize::from(l[1] & 15));
                    if !(1..=4).contains(&each.0) || !(1..=4).contains(&each.1) || l[2] > 3 {
                        return None;
                    }
                    lanes.push(Lane {
                        name: l[0],
                        // (one color alone: a block is a unit)
                        each: if n == 1 { (1, 1) } else { each },
                        steps: usize::from(l[2]),
                        ..Lane::default()
                    });
                }
            }
            0xC2..=0xCF | 0xD9 => return None,
            0xDA => {
                // (the colors of one scan, all of them: what baseline files
                // of programs are)
                if usize::from(*b.first()?) != lanes.len() || lanes.is_empty() {
                    return None;
                }
                for s in b.get(1..1 + 2 * lanes.len())?.as_chunks::<2>().0 {
                    let l = lanes.iter_mut().find(|l| l.name == s[0])?;
                    l.codes = (usize::from(s[1] >> 4 & 3), 4 + usize::from(s[1] & 3));
                }
                break;
            }
            _ => {}
        }
    }
    let mut out = Still::blank(w, h)?;
    let most = lanes
        .iter()
        .fold((1, 1), |m, l| (l.each.0.max(m.0), l.each.1.max(m.1)));
    let units = (w.div_ceil(8 * most.0), h.div_ceil(8 * most.1));
    for l in &mut lanes {
        l.across = units.0 * l.each.0 * 8;
        let n = l.across * units.1 * l.each.1 * 8;
        l.px.try_reserve_exact(n).ok()?;
        l.px.resize(n, 128);
    }
    let mut bits = Bits {
        b: file,
        at,
        bits: 0,
        have: 0,
    };
    'all: for unit in 0..units.0 * units.1 {
        if again != 0 && unit != 0 && unit.is_multiple_of(again) {
            if !bits.restart() {
                break;
            }
            lanes.iter_mut().for_each(|l| l.dc = 0);
        }
        for l in &mut lanes {
            let (dc, ac) = (codes[l.codes.0], codes[l.codes.1]);
            for k in 0..l.each.0 * l.each.1 {
                // (what is broken or cut off stays as it is: gray)
                let Some(block) = block(&mut bits, dc, ac, &steps[l.steps], &mut l.dc) else {
                    break 'all;
                };
                let x = (unit % units.0 * l.each.0 + k % l.each.0) * 8;
                let y = (unit / units.0 * l.each.1 + k / l.each.0) * 8;
                for (r, row) in block.as_chunks::<8>().0.iter().enumerate() {
                    let from = (y + r) * l.across + x;
                    l.px[from..from + 8].copy_from_slice(row);
                }
            }
        }
        if bits.at >= file.len() && bits.have == 0 {
            break;
        }
    }
    // (whole steps of a color kept for several pixels, never a divide each)
    let step = |l: &Lane| ((l.each.0 << 16) / most.0, (l.each.1 << 16) / most.1);
    for (y, to) in out.px.chunks_exact_mut(w).enumerate() {
        let row = |l: &Lane| {
            let (dx, dy) = step(l);
            (((y * dy) >> 16) * l.across, dx)
        };
        if let [l] = &lanes[..] {
            let from = row(l).0;
            for (o, &v) in to.iter_mut().zip(&l.px[from..]) {
                *o = rgb(v, v, v);
            }
        } else if let [a, b, c] = &lanes[..] {
            let (ra, rb, rc) = (row(a), row(b), row(c));
            for (x, o) in to.iter_mut().enumerate() {
                let get = |l: &Lane, r: (usize, usize)| i32::from(l.px[r.0 + ((x * r.1) >> 16)]);
                let (v, u, r) = (get(a, ra) << 16, get(b, rb) - 128, get(c, rc) - 128);
                let lane = |v: i32| ((v + (1 << 15)) >> 16).clamp(0, 255) as u8;
                *o = rgb(
                    lane(v + 91_881 * r),
                    lane(v - 22_554 * u - 46_802 * r),
                    lane(v + 116_130 * u),
                );
            }
        }
    }
    Some(out)
}

/// The next block's pixels.
fn block(
    bits: &mut Bits<'_>,
    dc: Code<'_>,
    ac: Code<'_>,
    steps: &[u16; 64],
    before: &mut i32,
) -> Option<[u8; 64]> {
    let mut c = [0i32; 64];
    let n = bits.value(dc)?;
    if n > 11 {
        return None;
    }
    *before = before.wrapping_add(bits.number(u32::from(n)));
    // (held to what 8 bits a pixel can need, so no sum below passes 32 bits)
    let held = |v: i32, step: u16| v.wrapping_mul(i32::from(step)).clamp(-32_768, 32_767);
    c[0] = held(*before, steps[0]);
    let mut k = 1;
    while k < 64 {
        let v = bits.value(ac)?;
        let (skip, n) = (usize::from(v >> 4), u32::from(v & 15));
        if n == 0 {
            if skip != 15 {
                break;
            }
            k += 16;
            continue;
        }
        k += skip;
        let at = usize::from(*ZIGZAG.get(k)?);
        c[at] = held(bits.number(n), steps[k]);
        k += 1;
    }
    // Rows, then columns; a row of nothing costs nothing.
    let mut half = [0i32; 64];
    for (row, to) in c.as_chunks::<8>().0.iter().zip(half.as_chunks_mut::<8>().0) {
        for (&v, wave) in row.iter().zip(&WAVES) {
            if v != 0 {
                for (t, &w) in to.iter_mut().zip(wave) {
                    *t = t.wrapping_add(v.wrapping_mul(w));
                }
            }
        }
    }
    let mut out = [0u8; 64];
    for x in 0..8 {
        for y in 0..8 {
            let sum = (0..8).fold(0i32, |s, v| {
                s.wrapping_add((half[8 * v + x] >> 8).wrapping_mul(WAVES[v][y]))
            });
            out[8 * y + x] = ((sum.wrapping_add(1 << 15) >> 16) + 128).clamp(0, 255) as u8;
        }
    }
    Some(out)
}
