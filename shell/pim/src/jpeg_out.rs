//! A person's picture written as a JPEG (contacts-rule0.md "vCard 3 and
//! 4 import and export": a picture survives an export and an import back,
//! in any phone or in Outlook).
//!
//! Iterate, don't imitate (rule 0): a desktop links libjpeg (an encoder of
//! every option, its tables built in memory at start); WM kept the JPEG it
//! was given. Ours writes the one picture it ever needs, a 96-pixel square,
//! as a baseline 4:2:0 JPEG (what every reader takes) with the standard
//! tables of ITU T.81 Annex K (read byte for byte from a libjpeg-written
//! file, not typed), each code found in the standard's own 360 bytes as it is
//! written ([`code`]) where built tables were 4 KB of the program: no table
//! in RAM, no frame buffer (the pixels come from the caller one at a time, Contacts
//! reads them straight from its kept 6.9 KB disc), about 4 KB a person.
//! The forward DCT is the reader's own cosine table run the other way.

use crate::jpeg::SIDE;

/// The standard quality-50 tables, in zigzag order (Annex K.1).
const Q_LUMA: [u8; 64] = [
    16, 11, 12, 14, 12, 10, 16, 14, 13, 14, 18, 17, 16, 19, 24, 40, 26, 24, 22, 22, 24, 49, 35, 37,
    29, 40, 58, 51, 61, 60, 57, 51, 56, 55, 64, 72, 92, 78, 64, 68, 87, 69, 55, 56, 80, 109, 81,
    87, 95, 98, 103, 104, 103, 62, 77, 113, 121, 112, 100, 120, 92, 101, 103, 99,
];
const Q_CHROMA: [u8; 64] = {
    let mut q = [99u8; 64];
    let head = [17, 18, 18, 24, 21, 24, 47, 26, 26, 47, 99, 66, 56, 66];
    let mut k = 0;
    while k < head.len() {
        q[k] = head[k];
        k += 1;
    }
    q
};

/// The standard Huffman tables (Annex K.3): counts by length, symbols.
const DC_COUNTS: [[u8; 16]; 2] = [
    [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
    [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0],
];
const DC_SYMS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_COUNTS: [[u8; 16]; 2] = [
    [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125],
    [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119],
];
const AC_SYMS: [[u8; 162]; 2] = [
    [
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61,
        0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52,
        0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25,
        0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45,
        0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64,
        0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83,
        0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99,
        0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6,
        0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3,
        0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8,
        0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
    ],
    [
        0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61,
        0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33,
        0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18,
        0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44,
        0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63,
        0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a,
        0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97,
        0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4,
        0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca,
        0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7,
        0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
    ],
];

/// The code and length of `sym`: its place in the standard's list, which
/// has the symbols shortest code first, so those a picture is mostly made of
/// are found in the first few looks.
fn code(counts: &[u8; 16], syms: &[u8], sym: u32) -> (u32, u32) {
    let mut left = syms.iter().position(|&s| u32::from(s) == sym).unwrap_or(0) as u32;
    let mut first = 0;
    for (len, &n) in (1..).zip(counts) {
        let n = u32::from(n);
        if left < n {
            return (first + left, len);
        }
        left -= n;
        first = (first + n) << 1;
    }
    (0, 0)
}

/// A table's codes by symbol: (code, length), what [`code`] is held to.
#[cfg(test)]
type Codes = [(u16, u8); 256];

#[cfg(test)]
const fn codes(counts: &[u8; 16], syms: &[u8]) -> Codes {
    let mut out = [(0u16, 0u8); 256];
    let mut code = 0u16;
    let mut k = 0;
    let mut len = 0;
    while len < 16 {
        let mut n = counts[len];
        while n > 0 {
            out[syms[k] as usize] = (code, len as u8 + 1);
            code += 1;
            k += 1;
            n -= 1;
        }
        code <<= 1;
        len += 1;
    }
    out
}

#[cfg(test)]
static DC_CODES: [Codes; 2] = [
    codes(&DC_COUNTS[0], &DC_SYMS),
    codes(&DC_COUNTS[1], &DC_SYMS),
];
#[cfg(test)]
static AC_CODES: [Codes; 2] = [
    codes(&AC_COUNTS[0], &AC_SYMS[0]),
    codes(&AC_COUNTS[1], &AC_SYMS[1]),
];

/// The zigzag order's natural places (as the reader's).
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// `C(u) cos((2x + 1) u pi / 16)` times 4096 (the reader's K8).
const K8: [[i32; 8]; 8] = [
    [2896, 4017, 3784, 3406, 2896, 2276, 1567, 799],
    [2896, 3406, 1567, -799, -2896, -4017, -3784, -2276],
    [2896, 2276, -1567, -4017, -2896, 799, 3784, 3406],
    [2896, 799, -3784, -2276, 2896, 3406, -1567, -4017],
    [2896, -799, -3784, 2276, 2896, -3406, -1567, 4017],
    [2896, -2276, -1567, 4017, -2896, -799, 3784, -3406],
    [2896, -3406, 1567, 799, -2896, 4017, -3784, 2276],
    [2896, -4017, 3784, -3406, 2896, -2276, 1567, -799],
];

/// A quality-50 table scaled to `quality` (libjpeg's curve), zigzag order.
fn scaled(base: &[u8; 64], quality: u8) -> [u8; 64] {
    let q = u32::from(quality.clamp(1, 100));
    let s = if q < 50 { 5000 / q } else { 200 - 2 * q };
    let mut out = [1u8; 64];
    for (o, &b) in out.iter_mut().zip(base) {
        *o = ((u32::from(b) * s + 50) / 100).clamp(1, 255) as u8;
    }
    out
}

/// Where the bytes go: a byte buffer, or a picture slot's words (four
/// bytes a word, the first lowest: the Music app keeps a cover there).
pub trait Sink {
    /// Byte `n` set to `c`; false when past the end.
    fn set(&mut self, n: usize, c: u8) -> bool;
}

impl Sink for [u8] {
    fn set(&mut self, n: usize, c: u8) -> bool {
        self.get_mut(n).map(|o| *o = c).is_some()
    }
}

impl Sink for [u32] {
    fn set(&mut self, n: usize, c: u8) -> bool {
        self.get_mut(n / 4)
            .map(|w| {
                let sh = 8 * (n % 4);
                *w = *w & !(0xFF << sh) | u32::from(c) << sh;
            })
            .is_some()
    }
}

/// Bytes into the caller's buffer: `None` once past its end.
struct Out<'a, S: Sink + ?Sized> {
    b: &'a mut S,
    n: usize,
    full: bool,
    acc: u32,
    bits: u32,
}

impl<S: Sink + ?Sized> Out<'_, S> {
    fn put(&mut self, s: &[u8]) {
        for &c in s {
            if self.b.set(self.n, c) {
                self.n += 1;
            } else {
                self.full = true;
            }
        }
    }
    /// `len` bits of `v`, a 0xFF in the data followed by a stuffed 0.
    fn bits(&mut self, v: u32, len: u32) {
        if len == 0 {
            return;
        }
        self.acc = self.acc << len | (v & ((1 << len) - 1));
        self.bits += len;
        while self.bits >= 8 {
            self.bits -= 8;
            let byte = (self.acc >> self.bits) as u8;
            self.put(&[byte]);
            if byte == 0xFF {
                self.put(&[0]);
            }
        }
    }
    /// The last bits padded with ones.
    fn flush(&mut self) {
        if self.bits > 0 {
            let pad = 8 - self.bits;
            self.bits(0x7F, pad);
        }
    }
}

/// A line's two ends added, and taken away.
#[inline(always)]
const fn ends(l: &[i32; 8]) -> [[i32; 4]; 2] {
    [
        [l[0] + l[7], l[1] + l[6], l[2] + l[5], l[3] + l[4]],
        [l[0] - l[7], l[1] - l[6], l[2] - l[5], l[3] - l[4]],
    ]
}

/// A block's coefficients in steps of `q`, in zigzag order.
#[inline(always)]
fn quantized(f: &[i32; 64], q: &[u8; 64]) -> [i32; 64] {
    // The forward DCT: F(u,v) = 1/4 sum K[x][u] K[y][v] f(x,y). Its cosines
    // mirror (K[7 - x][u] is K[x][u], or less than nothing by as much for an
    // odd u), so the two ends of a line are added or taken away first and
    // half the products do: the same sums to the last bit.
    let mut tmp = [[0i32; 8]; 8];
    for (y, row) in f.as_chunks::<8>().0.iter().enumerate() {
        let e = ends(row);
        for (u, col) in tmp.iter_mut().enumerate() {
            let e = &e[u % 2];
            col[y] = K8[0][u] * e[0] + K8[1][u] * e[1] + K8[2][u] * e[2] + K8[3][u] * e[3];
        }
    }
    let cols = tmp.map(|c| ends(&c));
    let mut z = [0i32; 64];
    for ((z, &nat), &q) in z.iter_mut().zip(&ZIGZAG).zip(q) {
        let (v, u) = (usize::from(nat / 8), usize::from(nat % 8));
        let e = &cols[u][v % 2];
        let by = |y: usize| i64::from(K8[y][v]) * i64::from(e[y]);
        let a = by(0) + by(1) + by(2) + by(3);
        // 1/4, the two 4096s (2^26 of it) and the step, rounded to nearest:
        // most come to nothing and need no division, the rest a short one
        // (64 long ones a block, and the X51v has no divider).
        let (mag, half) = (a.unsigned_abs(), u64::from(q) << 25);
        if mag >= half {
            let n = (((mag + half) >> 26) as u32 / u32::from(q)) as i32;
            *z = if a < 0 { -n } else { n };
        }
    }
    z
}

/// One 8x8 block (level-shifted samples) coded: its DC from `pred`.
fn block<S: Sink + ?Sized>(
    o: &mut Out<'_, S>,
    f: &[i32; 64],
    q: &[u8; 64],
    chroma: usize,
    pred: &mut i32,
) {
    let z = quantized(f, q);
    let size = |v: i32| 32 - v.unsigned_abs().leading_zeros();
    let amp = |v: i32, n: u32| if v < 0 { (v - 1) as u32 } else { v as u32 } & ((1u32 << n) - 1);
    // DC.
    let diff = z[0] - *pred;
    *pred = z[0];
    let n = size(diff);
    let (c, len) = code(&DC_COUNTS[chroma], &DC_SYMS, n);
    o.bits(c, len);
    o.bits(amp(diff, n), n);
    // AC, runs of zeros.
    let ac = |sym: u32| code(&AC_COUNTS[chroma], &AC_SYMS[chroma], sym);
    let mut run = 0;
    for &v in &z[1..] {
        if v == 0 {
            run += 1;
            continue;
        }
        while run > 15 {
            let (c, len) = ac(0xF0);
            o.bits(c, len);
            run -= 16;
        }
        let n = size(v).min(10);
        let (c, len) = ac(run << 4 | n);
        o.bits(c, len);
        o.bits(amp(v, n), n);
        run = 0;
    }
    if run > 0 {
        let (c, len) = ac(0);
        o.bits(c, len);
    }
}

/// The square ([`SIDE`] pixels, red, green, blue from `px`) written as a
/// baseline JPEG into `out` at `quality` (1-100): its length, or `None`
/// when it doesn't fit (a lower quality then).
#[inline(never)]
pub fn encode(
    px: &dyn Fn(usize, usize) -> (u8, u8, u8),
    quality: u8,
    out: &mut [u8],
) -> Option<usize> {
    encode_side(SIDE, px, quality, out)
}

/// A square of `side` pixels (a multiple of 16, at most 4,080) written as
/// [`encode`] does, into any [`Sink`].
#[inline(never)]
pub fn encode_side<S: Sink + ?Sized>(
    side: usize,
    px: &dyn Fn(usize, usize) -> (u8, u8, u8),
    quality: u8,
    out: &mut S,
) -> Option<usize> {
    let mut w = Writer::start(side, quality, out)?;
    w.go(px, out, usize::MAX);
    w.written()
}

/// A square being written, some of it at a time: a cover is work for several
/// frames, and a page that moves meanwhile keeps its own (R880). The caller
/// keeps its pixels and its bytes as they are from one part to the next.
#[derive(Clone, Copy, Debug)]
pub struct Writer {
    side: usize,
    /// The next 16-pixel square, row by row.
    at: usize,
    ql: [u8; 64],
    qc: [u8; 64],
    preds: [i32; 3],
    n: usize,
    full: bool,
    acc: u32,
    bits: u32,
}

impl Writer {
    /// The file's head written; `None` for a side it can't write.
    #[inline(never)]
    pub fn start<S: Sink + ?Sized>(side: usize, quality: u8, out: &mut S) -> Option<Self> {
        if side == 0 || !side.is_multiple_of(16) || side > 4_080 {
            return None;
        }
        let ql = scaled(&Q_LUMA, quality);
        let qc = scaled(&Q_CHROMA, quality);
        let mut o = Out {
            b: out,
            n: 0,
            full: false,
            acc: 0,
            bits: 0,
        };
        o.put(&[0xFF, 0xD8]);
        o.put(&[
            0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
        ]);
        for (t, q) in [(0u8, &ql), (1, &qc)] {
            o.put(&[0xFF, 0xDB, 0, 67, t]);
            o.put(q);
        }
        let (hi, lo) = ((side >> 8) as u8, side as u8);
        o.put(&[
            0xFF, 0xC0, 0, 17, 8, hi, lo, hi, lo, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1,
        ]);
        for (class, t, counts, syms) in [
            (0u8, 0u8, &DC_COUNTS[0], &DC_SYMS[..]),
            (1, 0, &AC_COUNTS[0], &AC_SYMS[0][..]),
            (0, 1, &DC_COUNTS[1], &DC_SYMS[..]),
            (1, 1, &AC_COUNTS[1], &AC_SYMS[1][..]),
        ] {
            let len = 2 + 1 + 16 + syms.len();
            o.put(&[0xFF, 0xC4, (len >> 8) as u8, len as u8, class << 4 | t]);
            o.put(counts);
            o.put(syms);
        }
        o.put(&[0xFF, 0xDA, 0, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);
        Some(Self {
            side,
            at: 0,
            ql,
            qc,
            preds: [0; 3],
            n: o.n,
            full: o.full,
            acc: 0,
            bits: 0,
        })
    }

    /// Up to `squares` more of its 16-pixel squares written; whether it is
    /// whole now (or `out` full: no more will fit).
    #[inline(never)]
    pub fn go<S: Sink + ?Sized>(
        &mut self,
        px: &dyn Fn(usize, usize) -> (u8, u8, u8),
        out: &mut S,
        squares: usize,
    ) -> bool {
        let across = self.side / 16;
        let end = (across * across).min(self.at.saturating_add(squares));
        let mut o = Out {
            b: out,
            n: self.n,
            full: self.full,
            acc: self.acc,
            bits: self.bits,
        };
        while self.at < end && !o.full {
            let (mx, my) = (self.at % across, self.at / across);
            // Each pixel read once: its light in its block of four, its two
            // colours in the sums of their quarter.
            let mut luma = [[0i32; 64]; 4];
            let mut hues = [[2i32; 64]; 2];
            for y in 0..16 {
                for x in 0..16 {
                    let (r, g, b) = px(mx * 16 + x, my * 16 + y);
                    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
                    let l = (19_595 * r + 38_470 * g + 7_471 * b + 32_768) >> 16;
                    luma[y / 8 * 2 + x / 8][y % 8 * 8 + x % 8] = l - 128;
                    let k = y / 2 * 8 + x / 2;
                    hues[0][k] += ((-11_059 * r - 21_709 * g + 32_768 * b + 32_768) >> 16) + 128;
                    hues[1][k] += ((32_768 * r - 27_439 * g - 5_329 * b + 32_768) >> 16) + 128;
                }
            }
            let [light, preds @ ..] = &mut self.preds;
            for f in &luma {
                block(&mut o, f, &self.ql, 0, light);
            }
            for (f, pred) in hues.iter_mut().zip(preds) {
                for v in &mut *f {
                    *v = *v / 4 - 128;
                }
                block(&mut o, f, &self.qc, 1, pred);
            }
            self.at += 1;
        }
        let done = self.at == across * across;
        if done {
            o.flush();
            o.put(&[0xFF, 0xD9]);
        }
        (self.n, self.full, self.acc, self.bits) = (o.n, o.full, o.acc, o.bits);
        done || self.full
    }

    /// Its length, whole (`None`: it didn't fit).
    #[must_use]
    pub fn written(&self) -> Option<usize> {
        (!self.full).then_some(self.n)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::jpeg::{Decoder, Progress, WORDS};

    fn scene(x: usize, y: usize) -> (u8, u8, u8) {
        let r = (x * 255 / 95) as u8;
        let g = (y * 255 / 95) as u8;
        let b = if (x / 12 + y / 12).is_multiple_of(2) {
            220
        } else {
            40
        };
        (r, g, b)
    }

    #[test]
    fn a_square_written_and_read_back_by_the_reader_is_the_square() {
        let mut buf = std::vec![0u8; 16 * 1024];
        for quality in [95u8, 85, 50] {
            let n = encode(&scene, quality, &mut buf).expect("fits");
            let mut d = Decoder::new();
            let mut acc = std::vec![0u32; WORDS];
            assert_eq!(d.feed(&buf[..n], true, &mut acc), Ok(Progress::Done));
            assert_eq!(d.size(), (96, 96));
            let mut total = 0u64;
            for y in 0..96 {
                for x in 0..96 {
                    let (a, b) = (d.rgb(&acc, x, y), scene(x, y));
                    total += u64::from(a.0.abs_diff(b.0))
                        + u64::from(a.1.abs_diff(b.1))
                        + u64::from(a.2.abs_diff(b.2));
                }
            }
            let mean = total as f64 / (96.0 * 96.0 * 3.0);
            // (Quality 50 on hard-edged blue squares at a quarter of the
            // colour: the loss any JPEG has there.)
            let limit = if quality >= 85 { 6.0 } else { 14.0 };
            if let Ok(p) = std::env::var("RP_JPEG_OUT") {
                std::fs::write(std::format!("{p}-{quality}.jpg"), &buf[..n]).unwrap();
            }
            assert!(
                mean < limit,
                "quality {quality}: {mean:.2} levels off, {n} bytes"
            );
            if quality == 85 {
                assert!(n < 8 * 1024, "{n} bytes");
            }
        }
        // Too small a buffer: refused, never cut.
        assert_eq!(encode(&scene, 85, &mut [0u8; 600]), None);
    }

    /// R880: an album's cover kept at the sleeve's 176 pixels, written
    /// into a picture slot's words, reads back as the picture, in the
    /// bytes a card keeps (a 176-pixel cover in 10-20 KB).
    #[test]
    fn a_sleeve_written_into_words_reads_back_as_the_sleeve() {
        const S: usize = 176;
        let scene = |x: usize, y: usize| {
            let r = (x * 255 / (S - 1)) as u8;
            let g = (y * 255 / (S - 1)) as u8;
            let b = ((x * 7 + y * 3) % 256) as u8;
            (r, g, b)
        };
        let mut words = std::vec![0u32; 24 * 1024 / 4];
        let t = std::time::Instant::now();
        let n = encode_side(S, &scene, 90, &mut words[..]).expect("fits");
        let took = t.elapsed();
        let bytes: std::vec::Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut d = Decoder::sized(S as u16, S as u16);
        let mut acc = std::vec![0u32; d.words()];
        assert_eq!(d.feed(&bytes[..n], true, &mut acc), Ok(Progress::Done));
        let mut total = 0u64;
        for y in 0..S {
            for x in 0..S {
                let (a, b) = (d.rgb(&acc, x, y), scene(x, y));
                total += u64::from(a.0.abs_diff(b.0))
                    + u64::from(a.1.abs_diff(b.1))
                    + u64::from(a.2.abs_diff(b.2));
            }
        }
        let mean = total as f64 / (S * S * 3) as f64;
        std::println!("176 px at quality 90: {n} bytes, {mean:.2} levels off, {took:?}");
        assert!(mean < 6.0, "{mean:.2} levels off");
        assert!((2_000..20 * 1024).contains(&n), "{n} bytes");
        // not a multiple of 16: refused
        assert_eq!(encode_side(100, &scene, 90, &mut words[..]), None);
    }

    #[test]
    fn its_huffman_tables_are_the_standard_prefix_codes() {
        // Every code fits its length and no two symbols share a code.
        for t in DC_CODES.iter().chain(&AC_CODES) {
            let used: std::vec::Vec<_> = t.iter().filter(|c| c.1 > 0).collect();
            for (k, a) in used.iter().enumerate() {
                assert!(u32::from(a.0) < 1 << a.1);
                for b in &used[k + 1..] {
                    let n = a.1.min(b.1);
                    assert_ne!(a.0 >> (a.1 - n), b.0 >> (b.1 - n), "a prefix of another");
                }
            }
        }
        // and what a picture is written with is them, every symbol
        for k in 0..2 {
            for (syms, counts, all) in [
                (&DC_SYMS[..], &DC_COUNTS[k], &DC_CODES[k]),
                (&AC_SYMS[k][..], &AC_COUNTS[k], &AC_CODES[k]),
            ] {
                for &s in syms {
                    let (c, len) = all[usize::from(s)];
                    let want = (u32::from(c), u32::from(len));
                    assert_eq!(code(counts, syms, u32::from(s)), want);
                }
            }
        }
        assert_eq!(AC_CODES[0][0].1, 4, "EOB is 1010");
        assert_eq!(AC_CODES[0][0].0, 0b1010);
    }

    /// Written a square, a row or all at a time: the same file, and the one
    /// the plain sums make (each coefficient's 64 products and one long
    /// division, as it was written until R880's slices).
    #[test]
    fn a_square_written_in_slices_is_the_same_file() {
        const S: usize = 48;
        let noisy = |x: usize, y: usize| {
            let h = ((x * 73_856_093) ^ (y * 19_349_663)) as u32;
            let (r, _, b) = scene(x, y);
            (r, (h >> 8) as u8 / 3, if x > y { b } else { 255 })
        };
        for q in [90u8, 50, 100, 1] {
            let mut whole = std::vec![0u8; 32 * 1024];
            let n = encode_side(S, &noisy, q, &mut whole[..]).unwrap();
            for k in [1, 3, 5] {
                let mut out = std::vec![0u8; 32 * 1024];
                let mut w = Writer::start(S, q, &mut out[..]).unwrap();
                let mut goes = 1;
                while !w.go(&noisy, &mut out[..], k) {
                    goes += 1;
                }
                assert_eq!((w.written(), goes), (Some(n), 9usize.div_ceil(k)));
                assert!(out[..n] == whole[..n], "{q} by {k}");
            }
        }
        // no room: said at once, never a cut file
        let mut w = Writer::start(S, 90, &mut [0u8; 700][..]).unwrap();
        assert!(w.go(&noisy, &mut [0u8; 700][..], 9));
        assert_eq!(w.written(), None);
    }

    /// The coefficients' short way held to the plain one, block by block.
    #[test]
    fn a_blocks_short_sums_are_the_plain_ones() {
        let mut seed = 7u32;
        for round in 0..400 {
            let mut f = [0i32; 64];
            for v in &mut f {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v = match round % 4 {
                    0 => (seed >> 24) as i32 - 128,
                    1 => ((seed >> 31) as i32) * 255 - 128,
                    2 => (seed >> 29) as i32,
                    _ => round / 2 - 128,
                };
            }
            let q: [u8; 64] = scaled(&Q_LUMA, (round % 100 + 1) as u8);
            let mut plain = [0i32; 64];
            for (k, z) in plain.iter_mut().enumerate() {
                let (v, u) = (usize::from(ZIGZAG[k] / 8), usize::from(ZIGZAG[k] % 8));
                let a: i64 = (0..64)
                    .map(|i| i64::from(K8[i % 8][u] * K8[i / 8][v]) * i64::from(f[i]))
                    .sum();
                let d = 4 * 4096 * 4096 * i64::from(q[k]);
                *z = ((a + if a < 0 { -d / 2 } else { d / 2 }) / d) as i32;
            }
            assert_eq!(quantized(&f, &q), plain, "{round}");
        }
    }
}
