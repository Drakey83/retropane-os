//! MPEG-4 Part 2's code tables (ISO/IEC 14496-2 annex B), and the lookup
//! forms the parser uses, built when the crate is.
//!
//! The coefficient codes are kept as two small tables each (256 + 304
//! half-words) instead of the usual 4,096-entry one: both kinds together
//! are 2.2 KB of the PXA270's 32 KB data cache, not 16.

/// A code: its value and its length in bits.
pub(crate) type Code = (u16, u8);

const fn runs(spans: &[(u8, u8)]) -> [(u8, u8); 102] {
    // (run, how many levels it has), in table order.
    let mut out = [(0, 0); 102];
    let (mut n, mut i) = (0, 0);
    while i < spans.len() {
        let mut level = 1;
        while level <= spans[i].1 {
            out[n] = (spans[i].0, level);
            n += 1;
            level += 1;
        }
        i += 1;
    }
    assert!(n == 102);
    out
}

/// One table's codes, with their (run, level) pairs; from [`Set::last`]
/// on they end the block.
pub(crate) struct Set {
    pub codes: [Code; 103],
    pub pairs: [(u8, u8); 102],
    pub last: usize,
}

/// The escape is the last code of both.
pub(crate) const ESCAPE: usize = 102;

const fn span<const N: usize>(
    head: &[(u8, u8)],
    a: (u8, u8),
    tail: &[(u8, u8)],
    b: (u8, u8),
) -> [(u8, u8); N] {
    // `head`, then runs a.0..=a.1 of one level, `tail`, then b's.
    let mut out = [(0, 0); N];
    let (mut n, mut i) = (0, 0);
    while i < head.len() {
        out[n] = head[i];
        n += 1;
        i += 1;
    }
    let mut r = a.0;
    while r <= a.1 {
        out[n] = (r, 1);
        n += 1;
        r += 1;
    }
    i = 0;
    while i < tail.len() {
        out[n] = tail[i];
        n += 1;
        i += 1;
    }
    r = b.0;
    while r <= b.1 {
        out[n] = (r, 1);
        n += 1;
        r += 1;
    }
    assert!(n == N);
    out
}

pub(crate) const INTER: Set = Set {
    codes: [
        (0x2, 2),
        (0xf, 4),
        (0x15, 6),
        (0x17, 7),
        (0x1f, 8),
        (0x25, 9),
        (0x24, 9),
        (0x21, 10),
        (0x20, 10),
        (0x7, 11),
        (0x6, 11),
        (0x20, 11),
        (0x6, 3),
        (0x14, 6),
        (0x1e, 8),
        (0xf, 10),
        (0x21, 11),
        (0x50, 12),
        (0xe, 4),
        (0x1d, 8),
        (0xe, 10),
        (0x51, 12),
        (0xd, 5),
        (0x23, 9),
        (0xd, 10),
        (0xc, 5),
        (0x22, 9),
        (0x52, 12),
        (0xb, 5),
        (0xc, 10),
        (0x53, 12),
        (0x13, 6),
        (0xb, 10),
        (0x54, 12),
        (0x12, 6),
        (0xa, 10),
        (0x11, 6),
        (0x9, 10),
        (0x10, 6),
        (0x8, 10),
        (0x16, 7),
        (0x55, 12),
        (0x15, 7),
        (0x14, 7),
        (0x1c, 8),
        (0x1b, 8),
        (0x21, 9),
        (0x20, 9),
        (0x1f, 9),
        (0x1e, 9),
        (0x1d, 9),
        (0x1c, 9),
        (0x1b, 9),
        (0x1a, 9),
        (0x22, 11),
        (0x23, 11),
        (0x56, 12),
        (0x57, 12),
        (0x7, 4),
        (0x19, 9),
        (0x5, 11),
        (0xf, 6),
        (0x4, 11),
        (0xe, 6),
        (0xd, 6),
        (0xc, 6),
        (0x13, 7),
        (0x12, 7),
        (0x11, 7),
        (0x10, 7),
        (0x1a, 8),
        (0x19, 8),
        (0x18, 8),
        (0x17, 8),
        (0x16, 8),
        (0x15, 8),
        (0x14, 8),
        (0x13, 8),
        (0x18, 9),
        (0x17, 9),
        (0x16, 9),
        (0x15, 9),
        (0x14, 9),
        (0x13, 9),
        (0x12, 9),
        (0x11, 9),
        (0x7, 10),
        (0x6, 10),
        (0x5, 10),
        (0x4, 10),
        (0x24, 11),
        (0x25, 11),
        (0x26, 11),
        (0x27, 11),
        (0x58, 12),
        (0x59, 12),
        (0x5a, 12),
        (0x5b, 12),
        (0x5c, 12),
        (0x5d, 12),
        (0x5e, 12),
        (0x5f, 12),
        (0x3, 7),
    ],
    pairs: runs(&span::<{ 11 + 16 + 2 + 39 }>(
        &[
            (0, 12),
            (1, 6),
            (2, 4),
            (3, 3),
            (4, 3),
            (5, 3),
            (6, 3),
            (7, 2),
            (8, 2),
            (9, 2),
            (10, 2),
        ],
        (11, 26),
        &[(0, 3), (1, 2)],
        (2, 40),
    )),
    last: 58,
};

pub(crate) const INTRA: Set = Set {
    codes: [
        (0x2, 2),
        (0x6, 3),
        (0xf, 4),
        (0xd, 5),
        (0xc, 5),
        (0x15, 6),
        (0x13, 6),
        (0x12, 6),
        (0x17, 7),
        (0x1f, 8),
        (0x1e, 8),
        (0x1d, 8),
        (0x25, 9),
        (0x24, 9),
        (0x23, 9),
        (0x21, 9),
        (0x21, 10),
        (0x20, 10),
        (0xf, 10),
        (0xe, 10),
        (0x7, 11),
        (0x6, 11),
        (0x20, 11),
        (0x21, 11),
        (0x50, 12),
        (0x51, 12),
        (0x52, 12),
        (0xe, 4),
        (0x14, 6),
        (0x16, 7),
        (0x1c, 8),
        (0x20, 9),
        (0x1f, 9),
        (0xd, 10),
        (0x22, 11),
        (0x53, 12),
        (0x55, 12),
        (0xb, 5),
        (0x15, 7),
        (0x1e, 9),
        (0xc, 10),
        (0x56, 12),
        (0x11, 6),
        (0x1b, 8),
        (0x1d, 9),
        (0xb, 10),
        (0x10, 6),
        (0x22, 9),
        (0xa, 10),
        (0xd, 6),
        (0x1c, 9),
        (0x8, 10),
        (0x12, 7),
        (0x1b, 9),
        (0x54, 12),
        (0x14, 7),
        (0x1a, 9),
        (0x57, 12),
        (0x19, 8),
        (0x9, 10),
        (0x18, 8),
        (0x23, 11),
        (0x17, 8),
        (0x19, 9),
        (0x18, 9),
        (0x7, 10),
        (0x58, 12),
        (0x7, 4),
        (0xc, 6),
        (0x16, 8),
        (0x17, 9),
        (0x6, 10),
        (0x5, 11),
        (0x4, 11),
        (0x59, 12),
        (0xf, 6),
        (0x16, 9),
        (0x5, 10),
        (0xe, 6),
        (0x4, 10),
        (0x11, 7),
        (0x24, 11),
        (0x10, 7),
        (0x25, 11),
        (0x13, 7),
        (0x5a, 12),
        (0x15, 8),
        (0x5b, 12),
        (0x14, 8),
        (0x13, 8),
        (0x1a, 8),
        (0x15, 9),
        (0x14, 9),
        (0x13, 9),
        (0x12, 9),
        (0x11, 9),
        (0x26, 11),
        (0x27, 11),
        (0x5c, 12),
        (0x5d, 12),
        (0x5e, 12),
        (0x5f, 12),
        (0x3, 7),
    ],
    pairs: runs(&span::<{ 10 + 5 + 7 + 14 }>(
        &[
            (0, 27),
            (1, 10),
            (2, 5),
            (3, 4),
            (4, 3),
            (5, 3),
            (6, 3),
            (7, 3),
            (8, 2),
            (9, 2),
        ],
        (10, 14),
        &[(0, 8), (1, 3), (2, 2), (3, 2), (4, 2), (5, 2), (6, 2)],
        (7, 20),
    )),
    last: 67,
};

/// A code's entry: bits 0-3 its length (0: no such code), 4 last, 5-10
/// the run, 11-15 the level (0: the escape).
pub(crate) const fn entry(run: u8, level: u8, last: bool, len: u8) -> u16 {
    (level as u16) << 11 | (run as u16) << 5 | (last as u16) << 4 | len as u16
}

/// A table's lookup: by the next 8 bits, and for longer codes (all of
/// them under `0x130` in 12 bits) by the next 12; then each (last, run)'s
/// largest level and (last, level)'s largest run, for the escapes.
pub(crate) struct Lookup {
    pub short: [u16; 256],
    pub long: [u16; 0x130],
    pub most_level: [[u8; 64]; 2],
    pub most_run: [[u8; 28]; 2],
}

const fn lookup(set: &Set) -> Lookup {
    let mut l = Lookup {
        short: [0; 256],
        long: [0; 0x130],
        most_level: [[0; 64]; 2],
        most_run: [[0; 28]; 2],
    };
    let mut i = 0;
    while i <= ESCAPE {
        let (code, len) = set.codes[i];
        let last = i >= set.last;
        let e = if i == ESCAPE {
            entry(0, 0, false, len)
        } else {
            let (run, level) = set.pairs[i];
            let k = last as usize;
            if level > l.most_level[k][run as usize] {
                l.most_level[k][run as usize] = level;
            }
            if run > l.most_run[k][level as usize] {
                l.most_run[k][level as usize] = run;
            }
            entry(run, level, last, len)
        };
        if len <= 8 {
            let n = 1 << (8 - len);
            let mut k = 0;
            while k < n {
                let at = ((code as usize) << (8 - len)) + k;
                assert!(l.short[at] == 0);
                l.short[at] = e;
                k += 1;
            }
        } else {
            let n = 1 << (12 - len);
            let mut k = 0;
            while k < n {
                let at = ((code as usize) << (12 - len)) + k;
                assert!(l.long[at] == 0);
                l.long[at] = e;
                k += 1;
            }
        }
        i += 1;
    }
    l
}

pub(crate) static INTER_LOOKUP: Lookup = lookup(&INTER);
pub(crate) static INTRA_LOOKUP: Lookup = lookup(&INTRA);

/// A small table's lookup by its next `BITS` bits: the symbol in the high
/// byte, the length in the low (0: no such code).
const fn small<const BITS: usize, const N: usize>(codes: &[Code]) -> [u16; N] {
    let mut out = [0; N];
    assert!(N == 1 << BITS);
    let mut i = 0;
    while i < codes.len() {
        let (code, len) = codes[i];
        if len != 0 {
            let n = 1 << (BITS - len as usize);
            let mut k = 0;
            while k < n {
                let at = ((code as usize) << (BITS - len as usize)) + k;
                assert!(out[at] == 0);
                out[at] = (i as u16) << 8 | len as u16;
                k += 1;
            }
        }
        i += 1;
    }
    out
}

/// An intra picture's macroblock type and chroma pattern: `type * 4 +
/// pattern` (type 0 intra, 1 intra with a quantiser step), 8 stuffing.
pub(crate) static MCBPC_INTRA: [u16; 512] = small::<9, 512>(&[
    (1, 1),
    (1, 3),
    (2, 3),
    (3, 3),
    (1, 4),
    (1, 6),
    (2, 6),
    (3, 6),
    (1, 9),
]);

/// A predicted picture's: types 0 inter, 1 intra, 2 inter with a step, 3
/// intra with a step, 4 four vectors, 5 (20) stuffing, 6 (four vectors
/// with a step) in [`mcbpc_inter`].
static MCBPC_INTER: [u16; 512] = small::<9, 512>(&[
    (1, 1),
    (3, 4),
    (2, 4),
    (5, 6),
    (3, 5),
    (4, 8),
    (3, 8),
    (3, 7),
    (3, 3),
    (7, 7),
    (6, 7),
    (5, 9),
    (4, 6),
    (4, 9),
    (3, 9),
    (2, 9),
    (2, 3),
    (5, 7),
    (4, 7),
    (5, 8),
    (1, 9),
]);

/// [`MCBPC_INTER`]'s symbol and length for the next 13 bits; its four
/// codes past 9 bits (four vectors with a step) by themselves.
pub(crate) fn mcbpc_inter(next: u32) -> u16 {
    match next {
        8..=11 => 24 << 8 | 11,
        12 => 25 << 8 | 13,
        14 => 26 << 8 | 13,
        15 => 27 << 8 | 13,
        _ => MCBPC_INTER[(next >> 4) as usize & 0x1FF],
    }
}

/// The luma pattern, as an intra macroblock means it.
pub(crate) static CBPY: [u16; 64] = small::<6, 64>(&[
    (3, 4),
    (5, 5),
    (4, 5),
    (9, 4),
    (3, 5),
    (7, 4),
    (2, 6),
    (11, 4),
    (2, 5),
    (3, 6),
    (5, 4),
    (10, 4),
    (4, 4),
    (8, 4),
    (6, 4),
    (3, 2),
]);

const MVD: [Code; 33] = [
    (1, 1),
    (1, 2),
    (1, 3),
    (1, 4),
    (3, 6),
    (5, 7),
    (4, 7),
    (3, 7),
    (11, 9),
    (10, 9),
    (9, 9),
    (17, 10),
    (16, 10),
    (15, 10),
    (14, 10),
    (13, 10),
    (12, 10),
    (11, 10),
    (10, 10),
    (9, 10),
    (8, 10),
    (7, 10),
    (6, 10),
    (5, 10),
    (4, 10),
    (7, 11),
    (6, 11),
    (5, 11),
    (4, 11),
    (3, 11),
    (2, 11),
    (3, 12),
    (2, 12),
];

const fn mvd_tables() -> ([u8; 128], [u8; 96]) {
    // Symbol << 4 | length would pass 8 bits: the length follows from the
    // code's leading zeros, so the short table holds symbol << 3 | length
    // and the long one the symbol alone.
    let (mut short, mut long) = ([0; 128], [0; 96]);
    let mut i = 0;
    while i < MVD.len() {
        let (code, len) = MVD[i];
        let bits = if len <= 7 { 7 } else { 12 };
        let mut k = 0;
        while k < 1 << (bits - len) {
            let at = ((code as usize) << (bits - len)) + k;
            if len <= 7 {
                assert!(short[at] == 0);
                short[at] = (i as u8) << 3 | len;
            } else {
                assert!(long[at] == 0);
                long[at] = i as u8;
            }
            k += 1;
        }
        i += 1;
    }
    (short, long)
}
static MVD_SHORT: [u8; 128] = mvd_tables().0;
static MVD_LONG: [u8; 96] = mvd_tables().1;

/// A vector difference's size (0 to 32) and its code's length, from the
/// next 12 bits; none for no code.
pub(crate) fn mvd(next: u32) -> Option<(u32, u32)> {
    let e = u32::from(MVD_SHORT[(next >> 5) as usize & 127]);
    if e != 0 {
        return Some((e >> 3, e & 7));
    }
    let v = *MVD_LONG.get(next as usize)?;
    (v != 0).then(|| (v.into(), MVD[v as usize].1.into()))
}

/// A first coefficient's size in bits and its code's length, from the
/// next 12 bits: past the first few, the size is the code's leading
/// zeros and a constant.
pub(crate) fn dc_size(chroma: bool, next: u32) -> Option<(u32, u32)> {
    let zeros = (next << 20).leading_zeros();
    if chroma {
        return match next >> 10 {
            3 => Some((0, 2)),
            2 => Some((1, 2)),
            1 => Some((2, 2)),
            _ => (zeros < 12).then_some((zeros + 1, zeros + 1)),
        };
    }
    match next >> 9 {
        6 | 7 => Some((1, 2)),
        4 | 5 => Some((2, 2)),
        3 => Some((0, 3)),
        2 => Some((3, 3)),
        1 => Some((4, 3)),
        _ => (zeros < 11).then_some((zeros + 2, zeros + 1)),
    }
}

/// The scans: zigzag, then the two an intra block with its AC predicted
/// uses (from above: the horizontal one; from the left: the vertical).
pub(crate) static SCANS: [[u8; 64]; 3] = [
    [
        0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27,
        20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
        58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
    ],
    [
        0, 1, 2, 3, 8, 9, 16, 17, 10, 11, 4, 5, 6, 7, 15, 14, 13, 12, 19, 18, 24, 25, 32, 33, 26,
        27, 20, 21, 22, 23, 28, 29, 30, 31, 34, 35, 40, 41, 48, 49, 42, 43, 36, 37, 38, 39, 44, 45,
        46, 47, 50, 51, 56, 57, 58, 59, 52, 53, 54, 55, 60, 61, 62, 63,
    ],
    [
        0, 8, 16, 24, 1, 9, 2, 10, 17, 25, 32, 40, 48, 56, 57, 49, 41, 33, 26, 18, 3, 11, 4, 12,
        19, 27, 34, 42, 50, 58, 35, 43, 51, 59, 20, 28, 5, 13, 6, 14, 21, 29, 36, 44, 52, 60, 37,
        45, 53, 61, 22, 30, 7, 15, 23, 31, 38, 46, 54, 62, 39, 47, 55, 63,
    ],
];

/// The default matrices of the MPEG quantiser, raster order.
pub(crate) const INTRA_MATRIX: [u8; 64] = [
    8, 17, 18, 19, 21, 23, 25, 27, 17, 18, 19, 21, 23, 25, 27, 28, 20, 21, 22, 23, 24, 26, 28, 30,
    21, 22, 23, 24, 26, 28, 30, 32, 22, 23, 24, 26, 28, 30, 32, 35, 23, 24, 26, 28, 30, 32, 35, 38,
    25, 26, 28, 30, 32, 35, 38, 41, 27, 28, 30, 32, 35, 38, 41, 45,
];
/// See [`INTRA_MATRIX`].
pub(crate) const INTER_MATRIX: [u8; 64] = [
    16, 17, 18, 19, 20, 21, 22, 23, 17, 18, 19, 20, 21, 22, 23, 24, 18, 19, 20, 21, 22, 23, 24, 25,
    19, 20, 21, 22, 23, 24, 26, 27, 20, 21, 22, 23, 25, 26, 27, 28, 21, 22, 23, 24, 26, 27, 28, 30,
    22, 23, 24, 26, 27, 28, 30, 31, 23, 24, 25, 27, 28, 30, 31, 33,
];
