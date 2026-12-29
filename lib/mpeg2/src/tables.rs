//! The code tables of ITU-T H.262 annex B (MPEG-1's are the same codes),
//! written as the standard prints them and turned into lookups when the
//! crate is built.

/// Two coefficient tables' lookup: 256 entries by the next 8 bits, and 96
/// for the longer codes, by their leading zeros and the 4 bits after the
/// first one. 704 bytes a table of the 32 KB data cache; the flat one the
/// 16-bit codes ask for is 128 KB.
///
/// An entry is `run << 11 | level << 5 | length`, the length without the
/// sign; 0 is no code. Level 0 is the block's end (run 0) or an escape.
pub(crate) struct Lookup {
    short: [u16; 256],
    long: [u16; 96],
}

pub(crate) const END: u16 = 0;
pub(crate) const ESCAPE: u16 = 1;

const fn entry(run: u16, level: u16, len: u32) -> u16 {
    run << 11 | level << 5 | len as u16
}

/// A code as printed: its bits, and its length.
const fn bits(code: &str) -> (u32, u32) {
    let b = code.as_bytes();
    let (mut v, mut i) = (0, 0);
    while i < b.len() {
        v = v << 1 | (b[i] - b'0') as u32;
        i += 1;
    }
    (v, i as u32)
}

/// A code, its run and its level.
type Row = (&'static str, u16, u16);

impl Lookup {
    /// Every code of `a`, then `b`; two that overlap stop the build.
    const fn new(a: &[Row], b: &[Row]) -> Self {
        let mut t = Self {
            short: [0; 256],
            long: [0; 96],
        };
        let mut k = 0;
        while k < a.len() + b.len() {
            let row = if k < a.len() { a[k] } else { b[k - a.len()] };
            let (v, len) = bits(row.0);
            let e = entry(row.1, row.2, len);
            if len <= 8 {
                let first = (v << (8 - len)) as usize;
                let mut i = 0;
                while i < 1 << (8 - len) {
                    assert!(t.short[first + i] == 0, "two codes overlap");
                    t.short[first + i] = e;
                    i += 1;
                }
            } else {
                // The code's first one, counted from bit 15 of 16.
                let top = v << (16 - len);
                let zeros = top.leading_zeros() - 16;
                assert!(zeros >= 6 && zeros < 12, "a long code starts with 6 zeros");
                let after = len - zeros - 1;
                assert!(after <= 4);
                let low = v & ((1 << after) - 1);
                let first = ((zeros - 6) * 16 + (low << (4 - after))) as usize;
                let mut i = 0;
                while i < 1 << (4 - after) {
                    assert!(t.long[first + i] == 0, "two codes overlap");
                    t.long[first + i] = e;
                    i += 1;
                }
            }
            k += 1;
        }
        t
    }

    /// The entry of the code the next 16 bits start with.
    #[inline(always)]
    pub fn at(&self, next: u32) -> u16 {
        if next >= 0x400 {
            return self.short[(next >> 8) as usize & 0xFF];
        }
        let zeros = next.leading_zeros() - 16;
        if zeros > 11 {
            return 0;
        }
        // The 4 bits after the first one.
        let after = next >> (11 - zeros) & 15;
        self.long[((zeros - 6) * 16 + after) as usize % 96]
    }
}

/// The codes both tables have for the same pairs, the escape first.
const SHARED: &[Row] = &[
    ("000001", 1, 0),
    ("0000000010101", 1, 7),
    ("0000000010100", 2, 5),
    ("0000000010011", 3, 4),
    ("0000000010010", 5, 3),
    ("0000000010001", 9, 2),
    ("0000000010000", 10, 2),
    ("0000000011111", 22, 1),
    ("0000000011110", 23, 1),
    ("0000000011101", 24, 1),
    ("0000000011100", 25, 1),
    ("0000000011011", 26, 1),
    ("00000000011111", 0, 16),
    ("00000000011110", 0, 17),
    ("00000000011101", 0, 18),
    ("00000000011100", 0, 19),
    ("00000000011011", 0, 20),
    ("00000000011010", 0, 21),
    ("00000000011001", 0, 22),
    ("00000000011000", 0, 23),
    ("00000000010111", 0, 24),
    ("00000000010110", 0, 25),
    ("00000000010101", 0, 26),
    ("00000000010100", 0, 27),
    ("00000000010011", 0, 28),
    ("00000000010010", 0, 29),
    ("00000000010001", 0, 30),
    ("00000000010000", 0, 31),
    ("000000000011000", 0, 32),
    ("000000000010111", 0, 33),
    ("000000000010110", 0, 34),
    ("000000000010101", 0, 35),
    ("000000000010100", 0, 36),
    ("000000000010011", 0, 37),
    ("000000000010010", 0, 38),
    ("000000000010001", 0, 39),
    ("000000000010000", 0, 40),
    ("000000000011111", 1, 8),
    ("000000000011110", 1, 9),
    ("000000000011101", 1, 10),
    ("000000000011100", 1, 11),
    ("000000000011011", 1, 12),
    ("000000000011010", 1, 13),
    ("000000000011001", 1, 14),
    ("0000000000010011", 1, 15),
    ("0000000000010010", 1, 16),
    ("0000000000010001", 1, 17),
    ("0000000000010000", 1, 18),
    ("0000000000010100", 6, 3),
    ("0000000000011010", 11, 2),
    ("0000000000011001", 12, 2),
    ("0000000000011000", 13, 2),
    ("0000000000010111", 14, 2),
    ("0000000000010110", 15, 2),
    ("0000000000010101", 16, 2),
    ("0000000000011111", 27, 1),
    ("0000000000011110", 28, 1),
    ("0000000000011101", 29, 1),
    ("0000000000011100", 30, 1),
    ("0000000000011011", 31, 1),
    ("000000011100", 3, 3),
    ("000000010010", 4, 3),
    ("000000011110", 6, 2),
    ("000000010101", 7, 2),
    ("000000010001", 8, 2),
    ("000000011111", 17, 1),
    ("000000011010", 18, 1),
    ("000000011001", 19, 1),
    ("000000010111", 20, 1),
    ("000000010110", 21, 1),
];

/// Table B.14's others. Its `1` for the first coefficient of a block that
/// isn't intra is the parser's to see.
const ZERO: &[Row] = &[
    ("10", 0, 0),
    ("11", 0, 1),
    ("011", 1, 1),
    ("0100", 0, 2),
    ("0101", 2, 1),
    ("00101", 0, 3),
    ("00111", 3, 1),
    ("00110", 4, 1),
    ("000110", 1, 2),
    ("000111", 5, 1),
    ("000101", 6, 1),
    ("000100", 7, 1),
    ("0000110", 0, 4),
    ("0000100", 2, 2),
    ("0000111", 8, 1),
    ("0000101", 9, 1),
    ("00100110", 0, 5),
    ("00100001", 0, 6),
    ("00100101", 1, 3),
    ("00100100", 3, 2),
    ("00100111", 10, 1),
    ("00100011", 11, 1),
    ("00100010", 12, 1),
    ("00100000", 13, 1),
    ("0000001010", 0, 7),
    ("0000001100", 1, 4),
    ("0000001011", 2, 3),
    ("0000001111", 4, 2),
    ("0000001001", 5, 2),
    ("0000001110", 14, 1),
    ("0000001101", 15, 1),
    ("0000001000", 16, 1),
    ("000000011101", 0, 8),
    ("000000011000", 0, 9),
    ("000000010011", 0, 10),
    ("000000010000", 0, 11),
    ("000000011011", 1, 5),
    ("000000010100", 2, 4),
    ("0000000011010", 0, 12),
    ("0000000011001", 0, 13),
    ("0000000011000", 0, 14),
    ("0000000010111", 0, 15),
    ("0000000010110", 1, 6),
];

/// Table B.15's others (`intra_vlc_format` 1).
const ONE: &[Row] = &[
    ("0110", 0, 0),
    ("10", 0, 1),
    ("010", 1, 1),
    ("110", 0, 2),
    ("00101", 2, 1),
    ("0111", 0, 3),
    ("00111", 3, 1),
    ("000110", 4, 1),
    ("00110", 1, 2),
    ("000111", 5, 1),
    ("0000110", 6, 1),
    ("0000100", 7, 1),
    ("11100", 0, 4),
    ("0000111", 2, 2),
    ("0000101", 8, 1),
    ("1111000", 9, 1),
    ("11101", 0, 5),
    ("000101", 0, 6),
    ("1111001", 1, 3),
    ("00100110", 3, 2),
    ("1111010", 10, 1),
    ("00100001", 11, 1),
    ("00100101", 12, 1),
    ("00100100", 13, 1),
    ("000100", 0, 7),
    ("00100111", 1, 4),
    ("11111100", 2, 3),
    ("11111101", 4, 2),
    ("000000100", 5, 2),
    ("000000101", 14, 1),
    ("000000111", 15, 1),
    ("0000001101", 16, 1),
    ("1111011", 0, 8),
    ("1111100", 0, 9),
    ("00100011", 0, 10),
    ("00100010", 0, 11),
    ("00100000", 1, 5),
    ("0000001100", 2, 4),
    ("11111010", 0, 12),
    ("11111011", 0, 13),
    ("11111110", 0, 14),
    ("11111111", 0, 15),
    ("0000000010110", 1, 6),
];

pub(crate) static TABLE_ZERO: Lookup = Lookup::new(ZERO, SHARED);
pub(crate) static TABLE_ONE: Lookup = Lookup::new(ONE, SHARED);

/// Small tables: `value << 4 | length` by the next `BITS` bits, 0 no code.
const fn small<const BITS: u32, const N: usize>(codes: &[(&str, u16)]) -> [u16; N] {
    let mut t = [0; N];
    let mut k = 0;
    while k < codes.len() {
        let (v, len) = bits(codes[k].0);
        let first = (v << (BITS - len)) as usize;
        let mut i = 0;
        while i < 1 << (BITS - len) {
            assert!(t[first + i] == 0, "two codes overlap");
            t[first + i] = codes[k].1 << 4 | len as u16;
            i += 1;
        }
        k += 1;
    }
    t
}

/// A macroblock's kind (tables B.2 to B.4), as bits.
pub(crate) mod kind {
    /// Built on nothing.
    pub const INTRA: u16 = 1;
    /// Some blocks have coefficients.
    pub const PATTERN: u16 = 2;
    /// A vector on the future reference.
    pub const FUTURE: u16 = 4;
    /// A vector on the past one.
    pub const PAST: u16 = 8;
    /// Its own quantiser.
    pub const QUANT: u16 = 16;
}
use kind::{FUTURE, INTRA, PAST, PATTERN, QUANT};

/// Table B.2 (I), by 6 bits.
pub(crate) static TYPE_I: [u16; 64] = small::<6, 64>(&[("1", INTRA), ("01", INTRA | QUANT)]);
/// Table B.3 (P).
pub(crate) static TYPE_P: [u16; 64] = small::<6, 64>(&[
    ("1", PAST | PATTERN),
    ("01", PATTERN),
    ("001", PAST),
    ("00011", INTRA),
    ("00010", PAST | PATTERN | QUANT),
    ("00001", PATTERN | QUANT),
    ("000001", INTRA | QUANT),
]);
/// Table B.4 (B).
pub(crate) static TYPE_B: [u16; 64] = small::<6, 64>(&[
    ("10", PAST | FUTURE),
    ("11", PAST | FUTURE | PATTERN),
    ("010", FUTURE),
    ("011", FUTURE | PATTERN),
    ("0010", PAST),
    ("0011", PAST | PATTERN),
    ("00011", INTRA),
    ("00010", PAST | FUTURE | PATTERN | QUANT),
    ("000011", PAST | PATTERN | QUANT),
    ("000010", FUTURE | PATTERN | QUANT),
    ("000001", INTRA | QUANT),
]);

/// Which blocks are coded (table B.9), by 9 bits.
pub(crate) static CBP: [u16; 512] = small::<9, 512>(&[
    ("111", 60),
    ("1101", 4),
    ("1100", 8),
    ("1011", 16),
    ("1010", 32),
    ("10011", 12),
    ("10010", 48),
    ("10001", 20),
    ("10000", 40),
    ("01111", 28),
    ("01110", 44),
    ("01101", 52),
    ("01100", 56),
    ("01011", 1),
    ("01010", 61),
    ("01001", 2),
    ("01000", 62),
    ("001111", 24),
    ("001110", 36),
    ("001101", 3),
    ("001100", 63),
    ("0010111", 5),
    ("0010110", 9),
    ("0010101", 17),
    ("0010100", 33),
    ("0010011", 6),
    ("0010010", 10),
    ("0010001", 18),
    ("0010000", 34),
    ("00011111", 7),
    ("00011110", 11),
    ("00011101", 19),
    ("00011100", 35),
    ("00011011", 13),
    ("00011010", 49),
    ("00011001", 21),
    ("00011000", 41),
    ("00010111", 14),
    ("00010110", 50),
    ("00010101", 22),
    ("00010100", 42),
    ("00010011", 15),
    ("00010010", 51),
    ("00010001", 23),
    ("00010000", 43),
    ("00001111", 25),
    ("00001110", 37),
    ("00001101", 26),
    ("00001100", 38),
    ("00001011", 29),
    ("00001010", 45),
    ("00001001", 53),
    ("00001000", 57),
    ("00000111", 30),
    ("00000110", 46),
    ("00000101", 54),
    ("00000100", 58),
    ("000000111", 31),
    ("000000110", 47),
    ("000000101", 55),
    ("000000100", 59),
    ("000000011", 27),
    ("000000010", 39),
]);

/// A small table in two parts, for codes that are short unless they start
/// with four like bits: by the next `T` bits, in `N` entries where a plain
/// one takes two to the `T`. What starts with four 0s (or four 1s, turned
/// over by `FLIP`) is looked up by its last `L` bits, all else by its first
/// `T - S`. Made and checked as the crate is built.
pub(crate) struct Split<const N: usize, const T: u32, const L: u32, const S: u32, const FLIP: u32>(
    [u16; N],
);

impl<const N: usize, const T: u32, const L: u32, const S: u32, const FLIP: u32>
    Split<N, T, L, S, FLIP>
{
    const fn place(next: u32) -> usize {
        let v = next ^ FLIP;
        if v >> L == 0 {
            v as usize
        } else {
            (1 << L) + (v >> S) as usize
        }
    }

    const fn new(codes: &[(&str, u16)]) -> Self {
        assert!(N == (1 << L) + (1 << (T - S)));
        let mut t = [0; N];
        let mut k = 0;
        while k < codes.len() {
            let (v, len) = bits(codes[k].0);
            let e = codes[k].1 << 4 | len as u16;
            let mut i = 0;
            while i < 1 << (T - len) {
                let at = Self::place(v << (T - len) | i);
                assert!(t[at] == 0 || t[at] == e, "two codes in one place");
                t[at] = e;
                i += 1;
            }
            k += 1;
        }
        Self(t)
    }

    /// The next `T` bits' code: its value and its length, 0 for none.
    #[inline(always)]
    pub fn at(&self, next: u32) -> u16 {
        self.0[Self::place(next & ((1 << T) - 1)) % N]
    }
}

/// [`STEP`]'s escape: 33 more, and another code.
pub(crate) const MORE: u16 = 34;
/// [`STEP`]'s stuffing (MPEG-1): nothing, and another code.
pub(crate) const STUFFING: u16 = 35;
/// How far on the next macroblock is (table B.1), by 11 bits.
pub(crate) static STEP: Split<160, 11, 7, 6, 0> = Split::new(&[
    ("1", 1),
    ("011", 2),
    ("010", 3),
    ("0011", 4),
    ("0010", 5),
    ("00011", 6),
    ("00010", 7),
    ("0000111", 8),
    ("0000110", 9),
    ("00001011", 10),
    ("00001010", 11),
    ("00001001", 12),
    ("00001000", 13),
    ("00000111", 14),
    ("00000110", 15),
    ("0000010111", 16),
    ("0000010110", 17),
    ("0000010101", 18),
    ("0000010100", 19),
    ("0000010011", 20),
    ("0000010010", 21),
    ("00000100011", 22),
    ("00000100010", 23),
    ("00000100001", 24),
    ("00000100000", 25),
    ("00000011111", 26),
    ("00000011110", 27),
    ("00000011101", 28),
    ("00000011100", 29),
    ("00000011011", 30),
    ("00000011010", 31),
    ("00000011001", 32),
    ("00000011000", 33),
    ("00000001000", MORE),
    ("00000001111", STUFFING),
]);

/// A vector's code without its sign (table B.10), by 10 bits.
pub(crate) static MOTION: Split<80, 10, 6, 6, 0> = Split::new(&[
    ("1", 0),
    ("01", 1),
    ("001", 2),
    ("0001", 3),
    ("000011", 4),
    ("0000101", 5),
    ("0000100", 6),
    ("0000011", 7),
    ("000001011", 8),
    ("000001010", 9),
    ("000001001", 10),
    ("0000010001", 11),
    ("0000010000", 12),
    ("0000001111", 13),
    ("0000001110", 14),
    ("0000001101", 15),
    ("0000001100", 16),
]);

/// The bits of a first coefficient's difference, luma (table B.12), by 9 bits.
pub(crate) static DC_LUMA: Split<48, 9, 5, 5, 0x1FF> = Split::new(&[
    ("100", 0),
    ("00", 1),
    ("01", 2),
    ("101", 3),
    ("110", 4),
    ("1110", 5),
    ("11110", 6),
    ("111110", 7),
    ("1111110", 8),
    ("11111110", 9),
    ("111111110", 10),
    ("111111111", 11),
]);

/// The same for chroma (table B.13), by 10.
pub(crate) static DC_CHROMA: Split<80, 10, 6, 6, 0x3FF> = Split::new(&[
    ("00", 0),
    ("01", 1),
    ("10", 2),
    ("110", 3),
    ("1110", 4),
    ("11110", 5),
    ("111110", 6),
    ("1111110", 7),
    ("11111110", 8),
    ("111111110", 9),
    ("1111111110", 10),
    ("1111111111", 11),
]);

/// The quantiser's steps with `q_scale_type` 1 (table 7-6).
pub(crate) const STEPS: [u8; 32] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 40, 44, 48, 52, 56, 64,
    72, 80, 88, 96, 104, 112,
];

/// The intra matrix a stream starts with, raster order (6.3.11).
pub(crate) const INTRA_MATRIX: [u8; 64] = [
    8, 16, 19, 22, 26, 27, 29, 34, 16, 16, 22, 24, 27, 29, 34, 37, 19, 22, 26, 27, 29, 34, 34, 38,
    22, 22, 26, 27, 29, 34, 37, 40, 22, 26, 27, 29, 32, 35, 40, 48, 26, 27, 29, 32, 35, 40, 48, 58,
    26, 27, 29, 34, 38, 46, 56, 69, 27, 29, 35, 38, 46, 56, 69, 83,
];
