//! A baseline JPEG encoder for the recorder's video frames (Motion-JPEG:
//! every Windows player since Windows 10 plays it, nothing to install).
//!
//! **Rule 0.** Most small encoders write the JPEG standard's example
//! Huffman tables (Annex K.3), made for photographs in 1992; this one
//! counts each frame's symbols first and writes the tables that fit it
//! (Annex K.2's length limit), as `cjpeg -optimize` does: a screen of
//! flat glass and text has far fewer, far more repeated symbols than a
//! photograph, and its own tables make it ~10-30% smaller at the same
//! quality, for one more pass over coefficients already in memory.
//! Chroma at half resolution both ways (4:2:0), the usual choice.

/// The zigzag order: the `k`-th coefficient written is `ZIGZAG[k]` in the
/// block (row-major).
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The standard's luminance quantisation (Annex K.1, row-major).
const LUMA_Q: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
/// The standard's chrominance quantisation.
const CHROMA_Q: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// A table scaled to `quality` (1-100), as libjpeg scales it.
fn scaled(t: &[u16; 64], quality: u8) -> [u16; 64] {
    let q = u32::from(quality.clamp(1, 100));
    let s = if q < 50 { 5000 / q } else { 200 - 2 * q };
    t.map(|v| ((u32::from(v) * s + 50) / 100).clamp(1, 255) as u16)
}

/// The DCT's cosines: `C[u][x] = c(u) cos((2x + 1) u pi / 16) / 2`.
fn cosines() -> [[f32; 8]; 8] {
    let mut c = [[0f32; 8]; 8];
    for (u, row) in c.iter_mut().enumerate() {
        let cu = if u == 0 {
            core::f32::consts::FRAC_1_SQRT_2
        } else {
            1.0
        };
        for (x, v) in row.iter_mut().enumerate() {
            *v = cu * 0.5 * ((2 * x + 1) as f32 * u as f32 * core::f32::consts::PI / 16.0).cos();
        }
    }
    c
}

/// A block's coefficients, quantised, in zigzag order.
fn block(px: &[f32; 64], q: &[u16; 64], c: &[[f32; 8]; 8]) -> [i16; 64] {
    let mut rows = [0f32; 64];
    for y in 0..8 {
        for u in 0..8 {
            rows[y * 8 + u] = (0..8).map(|x| c[u][x] * px[y * 8 + x]).sum();
        }
    }
    let mut out = [0i16; 64];
    for (k, &at) in ZIGZAG.iter().enumerate() {
        let (v, u) = (at / 8, at % 8);
        let f: f32 = (0..8).map(|y| c[v][y] * rows[y * 8 + u]).sum();
        out[k] = (f / f32::from(q[at])).round() as i16;
    }
    out
}

/// The number of bits `v` needs (its JPEG category).
fn bits(v: i32) -> u8 {
    (32 - v.unsigned_abs().leading_zeros()) as u8
}

/// A Huffman table: codes and lengths by symbol, and its DHT form.
struct Huff {
    code: [u16; 256],
    len: [u8; 256],
    counts: [u8; 16],
    symbols: Vec<u8>,
}

impl Huff {
    /// The table for symbol frequencies `freq` (Annex K.2: code lengths
    /// from the frequencies, a reserved symbol so no code is all ones,
    /// lengths over 16 folded down).
    fn new(freq: &[u32; 256]) -> Self {
        // Lengths by Huffman's merge (freq 257 the reserved symbol).
        let mut f: Vec<u64> = freq.iter().map(|&v| u64::from(v)).collect();
        f.push(1);
        let mut size = vec![0usize; 257];
        let mut next: Vec<Option<usize>> = vec![None; 257];
        loop {
            // The two least frequent (ties to the larger index, as K.2).
            let mut a: Option<usize> = None;
            for (i, &v) in f.iter().enumerate() {
                if v > 0 && a.is_none_or(|j| v <= f[j]) {
                    a = Some(i);
                }
            }
            let Some(a) = a else { break };
            let mut b: Option<usize> = None;
            for (i, &v) in f.iter().enumerate() {
                if v > 0 && i != a && b.is_none_or(|j| v <= f[j]) {
                    b = Some(i);
                }
            }
            let Some(b) = b else { break };
            f[a] += f[b];
            f[b] = 0;
            let mut i = a;
            size[i] += 1;
            while let Some(n) = next[i] {
                i = n;
                size[i] += 1;
            }
            next[i] = Some(b);
            let mut i = b;
            size[i] += 1;
            while let Some(n) = next[i] {
                i = n;
                size[i] += 1;
            }
        }
        // How many codes of each length; past 16 folded (K.2 adjust).
        let mut count = [0u32; 33];
        for &s in &size {
            if s > 0 {
                count[s.min(32)] += 1;
            }
        }
        let mut i = 32;
        while i > 16 {
            while count[i] > 0 {
                let mut j = i - 2;
                while count[j] == 0 {
                    j -= 1;
                }
                count[i] -= 2;
                count[i - 1] += 1;
                count[j + 1] += 2;
                count[j] -= 1;
            }
            i -= 1;
        }
        // The reserved symbol's code (the longest) taken out.
        let mut i = 16;
        while i > 0 && count[i] == 0 {
            i -= 1;
        }
        count[i] = count[i].saturating_sub(1);
        // Symbols by length, then by frequency order (shortest first).
        let mut order: Vec<usize> = (0..256).filter(|&s| size[s] > 0).collect();
        order.sort_by_key(|&s| (size[s], s));
        let mut counts = [0u8; 16];
        let mut symbols = Vec::new();
        let mut len = [0u8; 256];
        let mut code = [0u16; 256];
        let mut c = 0u16;
        let mut k = 0;
        for l in 1..=16 {
            counts[l - 1] = count[l] as u8;
            for _ in 0..count[l] {
                let s = order[k];
                k += 1;
                symbols.push(s as u8);
                len[s] = l as u8;
                code[s] = c;
                c += 1;
            }
            c <<= 1;
        }
        Self {
            code,
            len,
            counts,
            symbols,
        }
    }
}

/// Bits out, with the 0xFF byte stuffing JPEG's entropy data needs.
struct Bits<'a> {
    out: &'a mut Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits<'_> {
    fn put(&mut self, v: u32, n: u8) {
        for i in (0..n).rev() {
            self.acc = (self.acc << 1) | ((v >> i) & 1);
            self.n += 1;
            if self.n == 8 {
                let b = self.acc as u8;
                self.out.push(b);
                if b == 0xFF {
                    self.out.push(0);
                }
                self.acc = 0;
                self.n = 0;
            }
        }
    }

    fn flush(&mut self) {
        while self.n != 0 {
            self.put(1, 1);
        }
    }
}

/// The blocks of one picture, in the order they are written.
struct Coded {
    /// Each block and whether it is chroma.
    blocks: Vec<([i16; 64], usize)>,
}

/// `rgb` (`w` x `h`, 3 bytes a pixel) as a JPEG at `quality` (1-100).
#[must_use]
pub fn encode(rgb: &[u8], w: usize, h: usize, quality: u8) -> Vec<u8> {
    encode_as(rgb, w, h, quality, false)
}

/// [`encode`] with colour at every pixel (4:4:4), for a small picture
/// whose colour edges matter (a cover's lettering): 4:2:0 alone left a
/// 176 px cover 5 levels off on average at quality 100 (R871).
#[must_use]
pub fn encode_full(rgb: &[u8], w: usize, h: usize, quality: u8) -> Vec<u8> {
    encode_as(rgb, w, h, quality, true)
}

fn encode_as(rgb: &[u8], w: usize, h: usize, quality: u8, full: bool) -> Vec<u8> {
    let (lq, cq) = (scaled(&LUMA_Q, quality), scaled(&CHROMA_Q, quality));
    let c = cosines();
    let px = |x: usize, y: usize| {
        let i = (y.min(h - 1) * w + x.min(w - 1)) * 3;
        let (r, g, b) = (
            f32::from(rgb[i]),
            f32::from(rgb[i + 1]),
            f32::from(rgb[i + 2]),
        );
        (
            0.299 * r + 0.587 * g + 0.114 * b - 128.0,
            -0.168_736 * r - 0.331_264 * g + 0.5 * b,
            0.5 * r - 0.418_688 * g - 0.081_312 * b,
        )
    };
    // The blocks: per 16 x 16, four of luma, one each of Cb and Cr (per
    // 8 x 8 one of each, in full colour).
    let mut coded = Coded { blocks: Vec::new() };
    if full {
        for my in (0..h).step_by(8) {
            for mx in (0..w).step_by(8) {
                let (mut yb, mut cb, mut cr) = ([0f32; 64], [0f32; 64], [0f32; 64]);
                for y in 0..8 {
                    for x in 0..8 {
                        let (l, u, v) = px(mx + x, my + y);
                        (yb[y * 8 + x], cb[y * 8 + x], cr[y * 8 + x]) = (l, u, v);
                    }
                }
                coded.blocks.push((block(&yb, &lq, &c), 0));
                coded.blocks.push((block(&cb, &cq, &c), 1));
                coded.blocks.push((block(&cr, &cq, &c), 2));
            }
        }
    }
    for my in (0..if full { 0 } else { h }).step_by(16) {
        for mx in (0..w).step_by(16) {
            let mut cb = [0f32; 64];
            let mut cr = [0f32; 64];
            for by in 0..2 {
                for bx in 0..2 {
                    let mut yb = [0f32; 64];
                    for y in 0..8 {
                        for x in 0..8 {
                            let (sx, sy) = (mx + bx * 8 + x, my + by * 8 + y);
                            let (l, u, v) = px(sx, sy);
                            yb[y * 8 + x] = l;
                            let k = (by * 4 + y / 2) * 8 + bx * 4 + x / 2;
                            cb[k] += u / 4.0;
                            cr[k] += v / 4.0;
                        }
                    }
                    coded.blocks.push((block(&yb, &lq, &c), 0));
                }
            }
            coded.blocks.push((block(&cb, &cq, &c), 1));
            coded.blocks.push((block(&cr, &cq, &c), 2));
        }
    }
    // Pass 1: the symbols' counts, DC and AC, luma and chroma.
    let mut freq = [[0u32; 256]; 4];
    walk(&coded, &mut |table, sym, _, _| {
        freq[table][usize::from(sym)] += 1
    });
    let tables = freq.each_ref().map(Huff::new);
    // The headers.
    let mut out = vec![0xFF, 0xD8];
    // DQT: both tables, in zigzag order.
    out.extend([0xFF, 0xDB, 0, 132]);
    for (i, t) in [lq, cq].iter().enumerate() {
        out.push(i as u8);
        out.extend(ZIGZAG.iter().map(|&z| t[z] as u8));
    }
    // SOF0: 8 bits, h x w, three components (Y 2x2, Cb and Cr 1x1).
    out.extend([0xFF, 0xC0, 0, 17, 8]);
    out.extend((h as u16).to_be_bytes());
    out.extend((w as u16).to_be_bytes());
    out.extend([
        3,
        1,
        if full { 0x11 } else { 0x22 },
        0,
        2,
        0x11,
        1,
        3,
        0x11,
        1,
    ]);
    // DHT: DC luma (class 0 id 0), AC luma (1, 0), DC chroma (0, 1), AC
    // chroma (1, 1).
    for (k, class_id) in [(0, 0x00), (1, 0x10), (2, 0x01), (3, 0x11)] {
        let t = &tables[k];
        let len = 2 + 1 + 16 + t.symbols.len();
        out.extend([0xFF, 0xC4]);
        out.extend((len as u16).to_be_bytes());
        out.push(class_id);
        out.extend(t.counts);
        out.extend(&t.symbols);
    }
    // SOS: Y tables 0/0, Cb and Cr 1/1.
    out.extend([0xFF, 0xDA, 0, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);
    // Pass 2: the data.
    let mut b = Bits {
        out: &mut out,
        acc: 0,
        n: 0,
    };
    walk(&coded, &mut |table, sym, extra, n| {
        let t = &tables[table];
        b.put(u32::from(t.code[usize::from(sym)]), t.len[usize::from(sym)]);
        if n > 0 {
            b.put(extra, n);
        }
    });
    b.flush();
    out.extend([0xFF, 0xD9]);
    out
}

/// Every symbol of `c` in order: its table (0 DC luma, 1 AC luma, 2 DC
/// chroma, 3 AC chroma), the symbol, its extra bits and their count.
fn walk(c: &Coded, each: &mut dyn FnMut(usize, u8, u32, u8)) {
    let mut pred = [0i32; 3];
    let extra = |v: i32, n: u8| -> u32 {
        if v < 0 {
            (v - 1) as u32 & ((1 << n) - 1)
        } else {
            v as u32
        }
    };
    for (blk, comp) in &c.blocks {
        let chroma = usize::from(*comp > 0) * 2;
        let dc = i32::from(blk[0]);
        let d = dc - pred[*comp];
        pred[*comp] = dc;
        let n = bits(d);
        each(chroma, n, extra(d, n), n);
        let mut run = 0u8;
        for &v in &blk[1..] {
            if v == 0 {
                run += 1;
                continue;
            }
            while run > 15 {
                each(chroma + 1, 0xF0, 0, 0);
                run -= 16;
            }
            let v = i32::from(v);
            let n = bits(v);
            each(chroma + 1, (run << 4) | n, extra(v, n), n);
            run = 0;
        }
        if run > 0 {
            each(chroma + 1, 0x00, 0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_huffman_codes_are_a_prefix_code_of_16_bits_at_most_none_all_ones() {
        let mut f = [0u32; 256];
        // Skewed frequencies that would want codes past 16 bits.
        for (i, v) in f.iter_mut().enumerate().take(40) {
            *v = 1 << (i % 30);
        }
        let h = Huff::new(&f);
        let used: Vec<usize> = (0..256).filter(|&s| f[s] > 0).collect();
        assert_eq!(h.symbols.len(), used.len());
        for &s in &used {
            assert!((1..=16).contains(&h.len[s]), "{s}: {}", h.len[s]);
            assert_ne!(u32::from(h.code[s]), (1 << h.len[s]) - 1, "all ones");
        }
        for &a in &used {
            for &b in &used {
                if a != b && h.len[a] <= h.len[b] {
                    let top = h.code[b] >> (h.len[b] - h.len[a]);
                    assert_ne!(top, h.code[a], "{a} is a prefix of {b}");
                }
            }
        }
    }

    #[test]
    fn a_frame_is_a_well_formed_jpeg() {
        let (w, h) = (40, 24);
        let rgb: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % w * 6) as u8, (i / w * 10) as u8, 128])
            .collect();
        let j = encode(&rgb, w, h, 90);
        assert_eq!(&j[..2], &[0xFF, 0xD8]);
        assert_eq!(&j[j.len() - 2..], &[0xFF, 0xD9]);
        // Every marker segment's length leads to the next marker, up to
        // the scan.
        let mut i = 2;
        loop {
            assert_eq!(j[i], 0xFF, "marker at {i}");
            let m = j[i + 1];
            let len = usize::from(u16::from_be_bytes([j[i + 2], j[i + 3]]));
            i += 2 + len;
            if m == 0xDA {
                break;
            }
        }
        // In the scan, every 0xFF is stuffed but the end's.
        let scan = &j[i..j.len() - 2];
        for (k, &b) in scan.iter().enumerate() {
            if b == 0xFF {
                assert_eq!(scan.get(k + 1), Some(&0));
            }
        }
    }
}
