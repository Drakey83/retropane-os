//! Windows Media Video 9 (`WMV3`, Simple and Main profile), the CPU's half:
//! a picture parsed into predictions and residuals (ADR-0042 amendment B4).
//!
//! It follows FFmpeg 7.1's `vc1.c`, `vc1_block.c` and `vc1_pred.c`:
//!
//! > VC-1 and WMV3 decoder
//! > Copyright (c) 2011 Mashiat Sarker Shakkhar
//! > Copyright (c) 2006-2007 Konstantin Shishkov
//! > Partly based on vc9.c (c) 2005 Anonymous, Alex Beregszaszi, Michael
//! > Niedermayer
//! >
//! > FFmpeg is free software; you can redistribute it and/or modify it under
//! > the terms of the GNU Lesser General Public License as published by the
//! > Free Software Foundation; either version 2.1 of the License, or (at your
//! > option) any later version.
//! >
//! > FFmpeg is distributed in the hope that it will be useful, but WITHOUT
//! > ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
//! > FITNESS FOR A PARTICULAR PURPOSE. See the GNU Lesser General Public
//! > License for more details.
//!
//! Changed (2026): written anew in Rust for a chip that does the prediction.
//!
//! **What FFmpeg does.** It keeps every block's vectors, first coefficients
//! and edges for the whole picture, 32,372 entries of code lookups, and a
//! row of blocks, and draws as it reads. **Here** one row and two
//! macroblocks of edges are kept, in a ring that is never copied; the
//! lookups are made for the books a picture names (4 KB in all); and
//! nothing is drawn: a macroblock is handed on as vectors and residuals.
//!
//! **Where Windows' decoder does otherwise than FFmpeg, so do we:** the edges
//! smoothed ([`filter`]) and a B picture's borrowed vectors.
//!
//! **Taken:** I, P, B and BI pictures of `WMV3`. **Refused, by name:** the
//! Complex profile's tools, pictures at half size, range reduction, and
//! streams from before the format's release that use another transform.
//!
//! **Security.** A stream is untrusted: every code, run, place and vector is
//! checked or cut to its range, each macroblock is handed over exactly once
//! whatever the data ([`Report::concealed`] counts the ones copied).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

pub mod color;
pub mod filter;
mod motion;
pub mod paint;
mod tables;
#[cfg(test)]
mod tests;
mod transform;

use rp_hal_simd::Differences;
use rp_mpeg4::bits::Bits;
pub use rp_mpeg4::{Error, Kind, Mv, Refused, Report};

/// Macroblocks across at most.
pub const COLS: usize = 40;
/// Macroblocks at most (352 x 288): what the X51v's CPU is worked out to
/// keep up with, all of it being the CPU's (ADR-0042 amendment B6).
pub const MOST: usize = 396;
use tables::{
    CODED, CODED_AT, CODED_I, FIRST, FIRST_AT, FRACTIONS, PARTS, PARTS_AT, PLANE, QUANT, SCAN_4X4,
    SCAN_4X8, SCAN_8X4, SCANS, SIX, SIZES, SIZES_AT, SIZES_MB, SIZES_MB_AT, STEP_FIRST, TWO,
    VECTORS, VECTORS_AT, WORDS, WORDS_AT, WORDS_BITS,
};
use transform::inverse;

/// The stream's own description: the four bytes after the picture's format
/// in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
    /// Blocks' edges are smoothed in what later pictures are built on.
    pub filter: bool,
    /// B pictures may come.
    pub between: bool,
    fast_chroma: bool,
    long_vectors: bool,
    uneven_steps: u8,
    sizes: bool,
    overlap: bool,
    range: bool,
    half_size: bool,
    quantiser: u8,
    smooth_rate: bool,
    released: bool,
    x8: bool,
}

impl Stream {
    /// None yet.
    pub const NONE: Self = Self {
        width: 0,
        height: 0,
        filter: false,
        between: false,
        fast_chroma: false,
        long_vectors: false,
        uneven_steps: 0,
        sizes: false,
        overlap: false,
        range: false,
        half_size: false,
        quantiser: 0,
        smooth_rate: false,
        released: false,
        x8: false,
    };

    /// Reads `data`, the bytes after the 40 of the picture's format.
    ///
    /// # Errors
    /// Cut short, or a tool refused by name.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn open(width: u16, height: u16, data: &[u8]) -> Result<Self, Error> {
        if data.len() < 4 {
            return Err(Error::Header);
        }
        let mut b = Bits::new(data);
        // 0 Simple, 1 Main, 2 Complex, 3 Advanced (another stream).
        if b.get(2) > 1 {
            return Err(Error::Refused(Refused::Other));
        }
        // The old interlaced coding.
        if b.flag() {
            return Err(Error::Refused(Refused::Interlaced));
        }
        let sprites = b.flag();
        b.skip(3 + 5);
        let filter = b.flag();
        let x8 = b.flag();
        let half_size = b.flag();
        let final_transform = b.flag();
        let s = Self {
            width,
            height,
            filter,
            x8,
            half_size,
            fast_chroma: b.flag(),
            long_vectors: b.flag(),
            uneven_steps: b.get(2) as u8,
            sizes: b.flag(),
            overlap: {
                b.skip(1);
                b.flag()
            },
            range: {
                b.skip(1);
                b.flag()
            },
            between: b.get(3) != 0,
            quantiser: b.get(2) as u8,
            smooth_rate: b.flag(),
            released: b.flag(),
        };
        if sprites || !final_transform {
            return Err(Error::Refused(Refused::Other));
        }
        let (cols, rows) = s.size();
        if cols == 0 || rows == 0 || cols > COLS || cols * rows > MOST {
            return Err(Error::Refused(Refused::Size));
        }
        Ok(s)
    }

    /// Macroblocks across and down.
    #[must_use]
    pub const fn size(&self) -> (usize, usize) {
        (
            (self.width as usize).div_ceil(16),
            (self.height as usize).div_ceil(16),
        )
    }

    /// The picture's kind, from its first bits.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn kind(&self, data: &[u8]) -> Kind {
        self.begin(&mut Bits::new(data)).0
    }

    /// Up to the kind; whether the range is reduced.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn begin(&self, b: &mut Bits) -> (Kind, bool) {
        b.skip(u32::from(self.smooth_rate) + 2);
        let reduced = self.range && b.flag();
        let kind = if b.flag() {
            Kind::P
        } else if self.between && !b.flag() {
            Kind::B
        } else {
            Kind::I
        };
        (kind, reduced)
    }
}

/// A picture, as its painter needs to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its kind.
    pub kind: Kind,
    /// The predictions' samples round down.
    pub round_down: bool,
    /// Luma between pixels is bicubic; else the mean of its neighbours.
    pub bicubic: bool,
    /// The blocks' edges are to be smoothed ([`filter::edge`]) at `quant`.
    pub filter: bool,
    /// The edges between intra blocks are to be smoothed before that, in
    /// the residuals ([`filter::overlap`]).
    pub overlap: bool,
    /// The quantiser.
    pub quant: u8,
    /// The past reference is seen through another brightness: its scale and
    /// its shift ([`fade`]). A B picture's is that of the anchor after it.
    pub fade: Option<(u8, u8)>,
}

/// The tables a faded reference is seen through: luma and chroma.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn fade(scale: u8, shift: u8) -> [[u8; 256]; 2] {
    let (scale, shift) = (i32::from(scale), i32::from(shift));
    let (by, plus) = if scale == 0 {
        (
            -64,
            (255 - shift * 2) * 64 + if shift > 31 { 128 << 6 } else { 0 },
        )
    } else {
        (
            scale + 32,
            (if shift > 31 { shift - 64 } else { shift }) * 64,
        )
    };
    let cut = |v: i32| (v >> 6).clamp(0, 255) as u8;
    [
        core::array::from_fn(|i| cut(by * i as i32 + plus + 32)),
        core::array::from_fn(|i| cut(by * (i as i32 - 128) + 128 * 64 + 32)),
    ]
}

/// A macroblock's vectors on one reference, all in quarters of a pixel of
/// their own plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vectors {
    /// The four 8 x 8 blocks'.
    pub luma: [Mv; 4],
    /// Whether they are four, not one.
    pub four: bool,
    /// Both chroma blocks'.
    pub chroma: Mv,
}

/// What a macroblock is built on. Its intra blocks are built on nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prediction {
    /// Nothing at all.
    Intra,
    /// The past reference.
    Past(Vectors),
    /// The future one (B pictures).
    Future(Vectors),
    /// The mean of both, rounded up.
    Both(Vectors, Vectors),
}

/// How a block's residual was transformed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    /// Whole.
    #[default]
    Whole,
    /// Two, 8 wide and 4 tall.
    Wide,
    /// Two, 4 wide and 8 tall.
    Tall,
    /// Four, 4 x 4.
    Quarters,
}

/// One macroblock.
#[derive(Clone, Copy, Debug)]
pub struct Macroblock<'a> {
    /// Its column, in macroblocks.
    pub col: u32,
    /// Its row.
    pub row: u32,
    /// What it is built on.
    pub prediction: Prediction,
    /// The blocks built on nothing: bit 0 the first luma block, up to bit 5
    /// the second chroma one. Their pixels are the residual + 128.
    pub intra: u8,
    /// Which 4 x 4 parts of each block have a residual: bit 3 the first,
    /// then across, then down. An intra block always has one; here it says
    /// whether more than its mean was sent, which the smoothing asks.
    pub parts: [u8; 6],
    /// How each block's was transformed.
    pub sizes: [Size; 6],
    /// The residuals, in rows of 8; one neither intra nor with parts has none
    /// (stale).
    pub residuals: &'a [Differences; 6],
}

/// Who takes the macroblocks.
pub trait Sink {
    /// Why it couldn't.
    type Error;
    /// A picture begins.
    fn start(&mut self, picture: &Picture) -> Result<(), Self::Error>;
    /// Takes one; they come in raster order, each once.
    fn macroblock(&mut self, mb: &Macroblock<'_>) -> Result<(), Self::Error>;
    /// Told a few times while the next one's words are read: the moment to
    /// ask for memory it will want.
    #[inline(always)]
    fn soon(&mut self) {}
}

/// The stream is damaged here.
struct Bad;

/// What later macroblocks need of one: which blocks are intra, their first
/// coefficients (levels), first rows and first columns.
#[derive(Clone, Copy)]
struct Cell {
    /// Bit per block, as [`Macroblock::intra`].
    intra: u8,
    /// I pictures: which luma blocks have words.
    coded: u8,
    /// Its quantiser, negative where it isn't the picture's; 0 if none.
    quant: i8,
    first: [i16; 6],
    rows: [[i16; 7]; 6],
    cols: [[i16; 7]; 6],
}

const NO_CELL: Cell = Cell {
    intra: 0,
    coded: 0,
    quant: 0,
    first: [0; 6],
    rows: [[0; 7]; 6],
    cols: [[0; 7]; 6],
};

/// A row of macroblocks, the one before and the one after.
const CELLS: usize = COLS + 2;

/// A picture's numbers while it is parsed.
#[derive(Clone, Copy)]
struct Header {
    /// How it is parsed: a B picture of nothing but itself as an I one.
    kind: Kind,
    /// Later pictures are built on it.
    kept: bool,
    quant: i32,
    half: i32,
    uniform: bool,
    /// Bits of a whole vector, across and down.
    reach: [u32; 2],
    quarter: bool,
    /// Another quantiser in places: which.
    uneven: Uneven,
    other: i32,
    /// Transforms are told once for the picture: this one.
    size: Option<u8>,
    /// The books by the quantiser.
    step: usize,
    vectors: usize,
    coded: usize,
    first: usize,
    /// B: where it lies between its two, in 256ths.
    between: i32,
    /// Planes told a macroblock at a time: [`FOUR`], [`SKIP`], [`DIRECT`].
    raw: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Uneven {
    No,
    /// The picture's edges: left 1, top 2, right 4, bottom 8.
    Edges(u8),
    /// Each macroblock one of two.
    Two,
    /// Each macroblock any.
    Any,
}

const SKIP: u8 = 1;
/// P: four vectors.
const FOUR: u8 = 2;
/// B: vectors taken from the picture after it.
const DIRECT: u8 = 4;

/// A symbol no code has.
const NONE: usize = 2047;

/// A code's length, from its entry in a book.
const fn length(entry: u16) -> u32 {
    entry as u32 & 31
}

/// Where in a book the codes of each `N`-entry prefix start: the lookup.
#[cfg_attr(target_os = "none", optimize(size))]
fn index(look: &mut [u16], lengths: impl Iterator<Item = u32>) {
    let bits = look.len().trailing_zeros();
    let mut at = 0u64;
    for (k, n) in lengths.enumerate() {
        let first = (at >> (32 - bits)) as usize;
        if n <= bits {
            look[first..first + (1 << (bits - n))].fill(k as u16);
        } else if at & ((1 << (32 - bits)) - 1) == 0 {
            look[first] = k as u16;
        }
        at += 1 << (32 - n);
    }
}

/// The place in its book of the code the next bits start with; `length`
/// says a place's length.
#[inline(always)]
#[cfg_attr(target_os = "none", optimize(size))]
fn place(next: u32, look: &[u16], length: impl Fn(usize) -> Option<u32>) -> Option<(usize, u32)> {
    let bits = look.len().trailing_zeros();
    let k = usize::from(*look.get((next >> (32 - bits)) as usize)?);
    walked(next, bits, k, length)
}

/// The code `next` begins with, from its first `bits`' place `k` on.
#[inline(always)]
fn walked(
    next: u32,
    bits: u32,
    mut k: usize,
    length: impl Fn(usize) -> Option<u32>,
) -> Option<(usize, u32)> {
    let mut n = length(k)?;
    if n > bits {
        // A long code: its book is walked from its prefix's first.
        let mut left = next & (u32::MAX >> bits);
        while left >> (32 - n) != 0 {
            left -= 1 << (32 - n);
            k += 1;
            n = length(k)?;
        }
    }
    Some((k, n))
}

/// The lookup of coefficients' book `k`: for a code of nine bits or less its
/// word and, from bit 16 on, its length, so one load tells all; [`SLOW`] and
/// the code's place in the book for a longer one (the prefix's first) and
/// for the escape.
#[cfg_attr(target_os = "none", optimize(size))]
fn quick(look: &mut [u32; 512], k: usize) {
    let book = usize::from(WORDS_AT[k])..usize::from(WORDS_AT[k + 1]);
    let mut at = 0u32;
    for (k, (&e, &n)) in WORDS[book.clone()]
        .iter()
        .zip(&WORDS_BITS[book])
        .enumerate()
    {
        let (first, n) = ((at >> 23) as usize, u32::from(n));
        let slow = SLOW | k as u32;
        if n <= 9 {
            let v = if e & 63 == 0 {
                slow
            } else {
                u32::from(e) | n << 16
            };
            look[first..first + (1 << (9 - n))].fill(v);
        } else if at & ((1 << 23) - 1) == 0 {
            look[first] = slow;
        }
        at = at.wrapping_add(1 << (32 - n));
    }
}

/// See [`quick`].
const SLOW: u32 = 1 << 31;

/// A symbol of `book`, by its lookup.
#[inline(always)]
#[cfg_attr(target_os = "none", optimize(size))]
fn symbol(b: &mut Bits, book: &[u16], look: &[u16]) -> Result<usize, Bad> {
    let (k, n) = place(b.peek(32), look, |k| book.get(k).map(|&e| length(e))).ok_or(Bad)?;
    b.skip(n);
    match usize::from(book[k] >> 5) {
        NONE => Err(Bad),
        s => Ok(s),
    }
}

/// A symbol of a small book, walked from its start.
#[cfg_attr(target_os = "none", optimize(size))]
fn walk(b: &mut Bits, book: &[u16]) -> Result<usize, Bad> {
    let mut left = b.peek(32);
    for &e in book {
        let n = length(e);
        if left >> (32 - n) == 0 {
            b.skip(n);
            return Ok(usize::from(e >> 5));
        }
        left -= 1 << (32 - n);
    }
    Err(Bad)
}

/// Book `k` of several in one table.
#[cfg_attr(target_os = "none", optimize(size))]
fn book(all: &'static [u16], at: &[u16], k: usize) -> &'static [u16] {
    &all[usize::from(at[k])..usize::from(at[k + 1])]
}

/// 0, 10 or 11.
#[cfg_attr(target_os = "none", optimize(size))]
fn three(b: &mut Bits) -> u32 {
    if b.flag() { 1 + b.get(1) } else { 0 }
}

/// How many bits come before one that is `stop`, up to `most`.
#[cfg_attr(target_os = "none", optimize(size))]
fn count(b: &mut Bits, stop: bool, most: usize) -> usize {
    let mut n = 0;
    while n < most && b.flag() != stop {
        n += 1;
    }
    n
}

#[cfg_attr(target_os = "none", optimize(size))]
fn middle(a: i16, b: i16, c: i16) -> i16 {
    a.max(b).min(a.min(b).max(c))
}

/// A picture's numbers before there is one.
const HEADER: Header = Header {
    kind: Kind::I,
    kept: true,
    quant: 1,
    half: 0,
    uniform: false,
    reach: [9, 8],
    quarter: true,
    uneven: Uneven::No,
    other: 1,
    size: None,
    step: 0,
    vectors: 0,
    coded: 0,
    first: 0,
    between: 0,
    raw: 0,
};

/// The decoder: about 24 KB, no picture.
pub struct Decoder {
    stream: Stream,
    /// The last picture's rounding, turned over at each P.
    down: bool,
    /// How the last anchor saw its reference, which the B pictures between
    /// the two see the same way.
    fade: Option<(u8, u8)>,
    header: Header,
    /// Which macroblocks are skipped, and so on.
    planes: [u8; MOST],
    cells: [Cell; CELLS],
    /// The macroblock under way, counted from the picture's first.
    at: usize,
    cols: usize,
    /// Vectors of the last row of blocks but one and the last, then this
    /// macroblock row's two. In a B picture: the last row's past and
    /// future, then this row's, one a macroblock.
    vectors: [[Mv; 2 * COLS]; 4],
    /// The last anchor's, one a macroblock.
    anchor: [Mv; MOST],
    /// Lookups of luma's coefficients and of the rest's.
    words: [[u32; 512]; 2],
    /// Which books those are, and which the lookups were made of.
    sets: [usize; 2],
    made: [usize; 2],
    coded: [u16; 256],
    difference: [u16; 256],
    first: [[u16; 128]; 2],
    /// Bits of the longest escape's level and run, once told.
    escape: Option<(u32, u32)>,
    residuals: [Differences; 6],
    parts: [u8; 6],
    sizes: [Size; 6],
    intra: u8,
}

impl Decoder {
    /// For `stream`; nothing seen yet.
    #[must_use]
    pub const fn new(stream: Stream) -> Self {
        Self {
            stream,
            down: true,
            fade: None,
            header: HEADER,
            planes: [0; MOST],
            cells: [NO_CELL; CELLS],
            at: 0,
            cols: 0,
            vectors: [[Mv { x: 0, y: 0 }; 2 * COLS]; 4],
            anchor: [Mv { x: 0, y: 0 }; MOST],
            words: [[0; 512]; 2],
            sets: [0; 2],
            made: [usize::MAX; 2],
            coded: [0; 256],
            difference: [0; 256],
            first: [[0; 128]; 2],
            escape: None,
            residuals: [Differences([0; 64]); 6],
            parts: [0; 6],
            sizes: [Size::Whole; 6],
            intra: 0,
        }
    }

    /// [`Self::new`] of no stream, made straight into `slot`.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        const STILL: Mv = Mv { x: 0, y: 0 };
        rp_hal_mem::in_place!(slot, Decoder {
            stream: Stream::NONE,
            down: true,
            fade: None,
            header: HEADER,
            planes: @each 0,
            cells: @each NO_CELL,
            at: 0,
            cols: 0,
            vectors: @each [STILL; 2 * COLS],
            anchor: @each STILL,
            words: @each [0; 512],
            sets: [0; 2],
            made: [usize::MAX; 2],
            coded: @each 0,
            difference: @each 0,
            first: @each [0; 128],
            escape: None,
            residuals: @each Differences([0; 64]),
            parts: [0; 6],
            sizes: [Size::Whole; 6],
            intra: 0,
        })
    }

    /// Ready for a film of `stream`, whatever was drawn before.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn begin(&mut self, stream: Stream) {
        (self.stream, self.down, self.fade) = (stream, true, None);
        (self.header, self.at) = (HEADER, 0);
        for row in &mut self.vectors {
            row.fill(Mv::default());
        }
        self.anchor.fill(Mv::default());
    }

    /// The stream it is for.
    #[must_use]
    pub const fn stream(&self) -> &Stream {
        &self.stream
    }

    /// A plane of bits, one a macroblock, as bit `mark` of
    /// [`Self::planes`]. Whether it comes a macroblock at a time instead.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn plane(&mut self, b: &mut Bits, mark: u8) -> Result<bool, Bad> {
        let (w, h) = self.stream.size();
        let invert = b.flag();
        let how = walk(b, &PLANE)?;
        let planes = &mut self.planes[..w * h];
        for p in &mut *planes {
            *p &= !mark;
        }
        let mut set = |at: usize, on: bool| {
            if on {
                planes[at] |= mark;
            }
        };
        // Whole columns, then whole rows, a bit saying whether any is set.
        let columns = |b: &mut Bits, set: &mut dyn FnMut(usize, bool), n: usize| {
            for x in 0..n {
                if b.flag() {
                    for y in 0..h {
                        set(y * w + x, b.flag());
                    }
                }
            }
        };
        let rows = |b: &mut Bits, set: &mut dyn FnMut(usize, bool), n: usize, from: usize| {
            for y in 0..n {
                if b.flag() {
                    for x in from..w {
                        set(y * w + x, b.flag());
                    }
                }
            }
        };
        let differs = how == 2 || how == 4;
        match how {
            0 => return Ok(true),
            1 | 2 => {
                let odd = (w * h) % 2;
                if odd != 0 {
                    set(0, b.flag());
                }
                for at in (odd..w * h).step_by(2) {
                    let v = walk(b, &TWO)?;
                    set(at, v & 1 != 0);
                    set(at + 1, v & 2 != 0);
                }
            }
            3 | 4 => {
                // The picture's own lookups are made after its planes.
                index(&mut self.coded, SIX.iter().map(|&e| length(e)));
                let look = &self.coded;
                let (across, down) = if h % 3 == 0 && w % 3 != 0 {
                    (2, 3)
                } else {
                    (3, 2)
                };
                let (left, top) = (w % across, h % down);
                for y in (top..h).step_by(down) {
                    for x in (left..w).step_by(across) {
                        let v = symbol(b, &SIX, look)?;
                        for k in 0..6 {
                            set((y + k / across) * w + x + k % across, v >> k & 1 != 0);
                        }
                    }
                }
                columns(b, &mut set, left);
                rows(b, &mut set, top, left);
            }
            5 => rows(b, &mut set, h, 0),
            _ => columns(b, &mut set, w),
        }
        if differs {
            for at in 0..w * h {
                let (x, y) = (at % w, at / w);
                let is = |at: usize| planes[at] & mark != 0;
                let told = match (x, y) {
                    (0, 0) => invert,
                    (0, _) => is(at - w),
                    (_, 0) => is(at - 1),
                    _ if is(at - 1) != is(at - w) => invert,
                    _ => is(at - 1),
                };
                if told {
                    planes[at] ^= mark;
                }
            }
        } else if invert {
            for p in planes {
                *p ^= mark;
            }
        }
        if b.over() { Err(Bad) } else { Ok(false) }
    }

    /// Where another quantiser is used.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn uneven(&self, b: &mut Bits, quant: i32, half: &mut i32) -> (Uneven, i32) {
        let how = if self.stream.uneven_steps == 2 {
            // By the standard's text; FFmpeg reads the step and then never
            // uses it.
            Uneven::Edges(15)
        } else {
            if !b.flag() {
                return (Uneven::No, 0);
            }
            match b.get(2) {
                0 => Uneven::Edges(15),
                1 => Uneven::Edges(((3 << b.get(2)) % 15) as u8),
                2 => Uneven::Edges(1 << b.get(2)),
                _ if b.flag() => Uneven::Two,
                _ => {
                    *half = 0;
                    return (Uneven::Any, 0);
                }
            }
        };
        let other = match b.get(3) as i32 {
            7 => b.get(5) as i32,
            more => quant + more + 1,
        };
        (how, other)
    }

    /// The picture's header, its planes and its books' lookups.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn read_header(&mut self, b: &mut Bits) -> Result<Picture, Error> {
        let bad = |_: Bad| Error::Header;
        let s = self.stream;
        let (kind, reduced) = s.begin(b);
        if reduced {
            return Err(Error::Refused(Refused::Other));
        }
        let mut between = 0;
        if kind == Kind::B {
            let mut k = b.get(3) as usize;
            if k == 7 {
                k += b.get(4) as usize;
            }
            between = i32::from(FRACTIONS[k]);
            if between < 0 {
                return Err(Error::Header);
            }
        }
        // A B picture of nothing but itself reads as an I one.
        let alone = kind == Kind::I || kind == Kind::B && between == 0;
        if alone {
            b.skip(7);
        }
        self.down = match kind {
            _ if alone => true,
            Kind::P => !self.down,
            _ => self.down,
        };
        let told = b.get(5) as usize;
        if told == 0 {
            return Err(Error::Header);
        }
        let quant = if s.quantiser == 0 {
            i32::from(QUANT[told])
        } else {
            told as i32
        };
        let mut half = i32::from(told < 9 && b.flag());
        let uniform = match s.quantiser {
            0 => told < 9,
            1 => b.flag(),
            2 => false,
            _ => true,
        };
        let more = if s.long_vectors {
            count(b, false, 3) as u32
        } else {
            0
        };
        // Half the width, the height or both, for this picture.
        if s.half_size && kind != Kind::B && b.get(2) != 0 {
            return Err(Error::Refused(Refused::Other));
        }
        if s.x8 && alone && b.flag() {
            return Err(Error::Refused(Refused::Other));
        }
        let mut h = Header {
            kind: if alone { Kind::I } else { kind },
            kept: kind != Kind::B,
            quant,
            half,
            uniform,
            reach: [more + 9 + (more >> 1), more + 8],
            quarter: true,
            uneven: Uneven::No,
            other: quant,
            size: None,
            step: usize::from(quant > 4) + usize::from(quant > 12),
            vectors: 0,
            coded: 0,
            first: 0,
            between,
            raw: 0,
        };
        let (mut bicubic, mut fade) = (true, None);
        if !alone {
            let mut mark = |d: &mut Self, b: &mut Bits, mark: u8| {
                if d.plane(b, mark)? {
                    h.raw |= mark;
                }
                Ok(())
            };
            if kind == Kind::P {
                // 0 halves of neighbours' means, 1 one vector, 2 halves, 3
                // four vectors; 4 the reference faded, and the mode again.
                let low = quant <= 12;
                let modes = if low {
                    [1, 3, 2, 4, 0]
                } else {
                    [0, 1, 2, 4, 3]
                };
                let mut mode = modes[count(b, true, 4)];
                if mode == 4 {
                    let modes = if low { [1, 3, 2, 0] } else { [0, 1, 2, 3] };
                    mode = modes[count(b, true, 3)];
                    fade = Some((b.get(6) as u8, b.get(6) as u8));
                }
                self.planes.fill(0);
                if mode == 3 {
                    mark(self, b, FOUR).map_err(bad)?;
                }
                mark(self, b, SKIP).map_err(bad)?;
                (h.quarter, bicubic) = (mode & 1 != 0, mode != 0);
            } else {
                h.quarter = b.flag();
                bicubic = h.quarter;
                mark(self, b, DIRECT).map_err(bad)?;
                mark(self, b, SKIP).map_err(bad)?;
            }
            h.vectors = b.get(2) as usize;
            h.coded = b.get(2) as usize;
            if s.uneven_steps != 0 {
                (h.uneven, h.other) = self.uneven(b, quant, &mut half);
                h.half = half;
            }
            h.size = if !s.sizes {
                Some(0)
            } else if b.flag() {
                Some([0, 3, 6, 7][b.get(2) as usize])
            } else {
                None
            };
        }
        // Books 0 and 1 for much motion, 2 and 3 for little, 4 and 5 for
        // the middle rates, 6 and 7 for high ones; the odd ones for inter.
        let set = |k: u32| match k {
            0 if told <= 8 => 6,
            0 => 2,
            1 => 0,
            _ => 4,
        };
        let rest = three(b);
        let luma = if alone { three(b) } else { rest };
        h.first = usize::from(b.flag());
        if b.over() {
            return Err(Error::Header);
        }
        self.sets = [set(luma), set(rest) + 1];
        for ((look, &k), made) in self.words.iter_mut().zip(&self.sets).zip(&mut self.made) {
            // (most pictures name the books the one before did)
            if *made != k {
                quick(look, k);
                *made = k;
            }
        }
        for (k, look) in self.first.iter_mut().enumerate() {
            let from = book(&FIRST, &FIRST_AT, h.first * 2 + k);
            index(look, from.iter().map(|&e| length(e)));
        }
        let coded = if alone {
            &CODED_I
        } else {
            book(&CODED, &CODED_AT, h.coded)
        };
        index(&mut self.coded, coded.iter().map(|&e| length(e)));
        if !alone {
            let from = book(&VECTORS, &VECTORS_AT, h.vectors);
            index(&mut self.difference, from.iter().map(|&e| length(e)));
        }
        if kind != Kind::B {
            self.fade = fade;
        }
        self.header = h;
        self.escape = None;
        Ok(Picture {
            kind,
            round_down: self.down,
            bicubic,
            filter: s.filter,
            overlap: s.overlap && quant >= 9 && (alone || kind == Kind::P),
            quant: quant as u8,
            fade: if alone { None } else { self.fade },
        })
    }

    /// [`Self::picture`] drawn by `painter`: one copy of both, made here.
    ///
    /// # Errors
    /// Its rows couldn't be taken.
    #[inline(never)]
    pub fn draw(
        &mut self,
        data: &[u8],
        painter: &mut paint::Painter<'_>,
    ) -> Result<Result<(Picture, Report), Error>, paint::Stopped> {
        self.picture(data, painter)
    }

    /// Parses the picture in `data`, each macroblock to `sink` exactly
    /// once, in order, whatever the data past its header.
    ///
    /// # Errors
    /// `Ok(Err(..))` a header that makes no sense or a tool refused by
    /// name, nothing handed on; `Err` the sink's own.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn picture<S: Sink>(
        &mut self,
        data: &[u8],
        sink: &mut S,
    ) -> Result<Result<(Picture, Report), Error>, S::Error> {
        let mut b = Bits::new(data);
        let picture = match self.read_header(&mut b) {
            Ok(p) => p,
            Err(e) => return Ok(Err(e)),
        };
        sink.start(&picture)?;
        let mut report = Report::default();
        let (cols, rows) = self.stream.size();
        self.cols = cols;
        for c in &mut self.cells {
            (c.intra, c.coded, c.quant, c.first) = (0, 0, 0, [0; 6]);
        }
        let mut lost = false;
        for row in 0..rows {
            for col in 0..cols {
                self.at = row * cols + col;
                self.parts = [0; 6];
                self.sizes = [Size::Whole; 6];
                self.intra = 0;
                let slot = self.at % CELLS;
                let c = &mut self.cells[slot];
                (c.intra, c.coded, c.quant, c.first) = (0, 0, 0, [0; 6]);
                let mut prediction = Prediction::Past(Vectors::default());
                if !lost {
                    let made = match self.header.kind {
                        Kind::I => self.i_macroblock(&mut b, col, row),
                        Kind::P => self.p_macroblock(&mut b, col, row, sink),
                        Kind::B => self.b_macroblock(&mut b, col, row, sink),
                    };
                    match made {
                        Ok(p) if !b.over() => prediction = p,
                        _ => lost = true,
                    }
                }
                if lost {
                    // The rest of the picture is the one before it.
                    report.concealed += 1;
                    self.parts = [0; 6];
                    self.intra = 0;
                    if self.header.kept {
                        self.anchor[self.at] = Mv::default();
                    }
                }
                sink.macroblock(&Macroblock {
                    col: col as u32,
                    row: row as u32,
                    prediction,
                    intra: self.intra,
                    parts: self.parts,
                    sizes: self.sizes,
                    residuals: &self.residuals,
                })?;
            }
            let (before, now) = self.vectors.split_at_mut(2);
            before.copy_from_slice(now);
        }
        Ok(Ok((picture, report)))
    }

    /// The cell of the macroblock `back` before this one.
    #[inline(always)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn cell(&self, back: usize) -> usize {
        // Those outside the picture are never asked for by the callers
        // that need them right; the ring's own ends keep this in range.
        (self.at + CELLS - back) % CELLS
    }

    /// Where blocks above, left and above-left of block `n` are: how many
    /// macroblocks back, and which block of it.
    #[inline(always)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn around(&self, n: usize) -> [(usize, usize); 3] {
        let up = self.cols;
        match n {
            0 => [(up, 2), (1, 1), (up + 1, 3)],
            1 => [(up, 3), (0, 0), (up, 2)],
            2 => [(0, 0), (1, 3), (1, 1)],
            3 => [(0, 1), (0, 2), (0, 0)],
            _ => [(up, n), (1, n), (up + 1, n)],
        }
    }

    /// A coefficient of set `w`: whether it is the last, the zeros before
    /// it, and its level.
    #[inline(always)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn coefficient(&mut self, b: &mut Bits, w: usize) -> Result<(bool, usize, i32), Bad> {
        let from = usize::from(WORDS_AT[self.sets[w]]);
        let e = Self::word(b, from, &self.words[w])?;
        if e & 63 == 0 {
            return self.escaped(b, w, from, e);
        }
        let level = i32::from(e & 63);
        let level = if b.flag() { -level } else { level };
        Ok((e >> 12 != 0, usize::from(e >> 6 & 63), level))
    }

    #[inline(always)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn word(b: &mut Bits, from: usize, look: &[u32; 512]) -> Result<u16, Bad> {
        let next = b.peek(32);
        let e = look[(next >> 23) as usize];
        if e & SLOW == 0 {
            b.skip(e >> 16);
            return Ok(e as u16);
        }
        let lengths = |k: usize| WORDS_BITS.get(from + k).map(|&n| u32::from(n));
        let (k, n) = walked(next, 9, (e & 0xFFFF) as usize, lengths).ok_or(Bad)?;
        b.skip(n);
        Ok(WORDS[from + k])
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn escaped(
        &mut self,
        b: &mut Bits,
        w: usize,
        from: usize,
        e: u16,
    ) -> Result<(bool, usize, i32), Bad> {
        if e != 0 {
            return Err(Bad);
        }
        let by_level = b.flag();
        if by_level || b.flag() {
            let e = Self::word(b, from, &self.words[w])?;
            if e & 63 == 0 {
                return Err(Bad);
            }
            let to = usize::from(WORDS_AT[self.sets[w] + 1]);
            // The book's own largest of the same kind is what is added.
            let same = if by_level { 0x1FC0 } else { 0x103F };
            let most = WORDS[from..to]
                .iter()
                .filter(|&&o| (o ^ e) & same == 0 && o & 63 != 0)
                .map(|&o| o & !same & 0xFFF)
                .max()
                .unwrap_or(0);
            let (mut run, mut level) = (usize::from(e >> 6 & 63), i32::from(e & 63));
            if by_level {
                level += i32::from(most);
            } else {
                run += usize::from(most >> 6) + 1;
            }
            let level = if b.flag() { -level } else { level };
            return Ok((e >> 12 != 0, run, level));
        }
        let last = b.flag();
        let (levels, runs) = if let Some(e) = self.escape {
            e
        } else {
            let levels = if self.header.quant < 8 || self.header.uneven != Uneven::No {
                match b.get(3) {
                    0 => b.get(2) + 8,
                    n => n,
                }
            } else {
                count(b, true, 6) as u32 + 2
            };
            *self.escape.insert((levels, 3 + b.get(2)))
        };
        let run = b.get(runs) as usize;
        let minus = b.flag();
        let level = b.get(levels) as i32;
        Ok((last, run, if minus { -level } else { level }))
    }

    /// A level by its step.
    #[inline(always)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn scaled(&self, level: i32, step: i32, quant: i32) -> i16 {
        let v = level * step;
        (if self.header.uniform {
            v
        } else {
            v + v.signum() * quant
        }) as i16
    }

    /// An intra block. `quant` is negative where it isn't the picture's.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn intra_block(
        &mut self,
        b: &mut Bits,
        n: usize,
        coded: bool,
        told: bool,
        quant: i32,
        (above, left): (bool, bool),
    ) -> Result<(), Bad> {
        let whole = self.header.kind == Kind::I;
        let q = quant.unsigned_abs() as usize & 31;
        let half = if quant < 0 { 0 } else { self.header.half };
        let scale = i32::from(STEP_FIRST[q]);
        // The first coefficient's difference.
        let kind = usize::from(n > 3);
        let from = book(&FIRST, &FIRST_AT, self.header.first * 2 + kind);
        let mut first = symbol(b, from, &self.first[kind])? as i32;
        if first != 0 {
            let more = if q <= 2 { 3 - q as u32 } else { 0 };
            if first == 119 {
                first = b.get(8 + more) as i32;
            } else if more != 0 {
                first = (first << more) + b.get(more) as i32 - ((1 << more) - 1);
            }
            if b.flag() {
                first = -first;
            }
        }
        // What it differs from: the block to the left or the one above,
        // whichever way the one between them points.
        let around = self.around(n);
        let mut near = [0; 3];
        let have = [above, left, above && left];
        for ((v, &(back, k)), have) in near.iter_mut().zip(&around).zip(have) {
            if whole && !have {
                continue;
            }
            // P: outside the picture, or not intra, the ring has 0.
            if !have && !(above || left) {
                continue;
            }
            let c = &self.cells[self.cell(back)];
            *v = i32::from(c.first[k]);
            let other = c.quant.unsigned_abs() as usize & 31;
            if have && other != 0 && other != q && scale != 0 {
                *v = rescale(*v * i32::from(STEP_FIRST[other]), scale);
            }
        }
        let centred = !whole || self.stream.overlap && self.header.quant >= 9;
        let [a, c, mut d] = near;
        let (mut a, mut c) = (a, c);
        if whole {
            let outer = if centred {
                0
            } else {
                (1024 + scale / 2) / scale.max(1)
            };
            if !above {
                (a, d) = (outer, outer);
            }
            if !left {
                (c, d) = (outer, outer);
            }
        }
        let from_left = if whole {
            (a - d).abs() <= (d - c).abs()
        } else {
            left && (!above || (a - d).abs() <= (d - c).abs())
        };
        let guess = match (from_left, whole || above) {
            (true, _) => c,
            (false, true) => a,
            _ => 0,
        };
        first += guess;
        let here = self.cell(0);
        self.cells[here].first[n] = first as i16;

        // Its neighbour's row or column is added to its own.
        let predict = told && (whole || above || left);
        let mut edge = [0i32; 7];
        if predict {
            let (back, k) = around[usize::from(from_left)];
            let there = if from_left { left } else { above };
            if there {
                let cell = &self.cells[self.cell(back)];
                let line = if from_left {
                    &cell.cols[k]
                } else {
                    &cell.rows[k]
                };
                let step = |q: i32| {
                    q.abs() * 2 + if q < 0 { 0 } else { self.header.half } - i32::from(q != 0)
                };
                let (own, other) = (step(quant), step(i32::from(cell.quant)));
                for (e, &v) in edge.iter_mut().zip(line) {
                    *e = i32::from(v);
                    if other != 0 && other != own {
                        *e = rescale(*e * other, own);
                    }
                }
            }
        }
        let set = usize::from(n > 3);
        let mut own = Differences([0; 64]);
        let block = &mut own.0;
        let mut any = predict;
        if coded {
            any = true;
            let scan = match (whole, told, from_left) {
                (false, ..) => 0,
                (true, false, _) => 64,
                (true, true, false) => 128,
                (true, true, true) => 192,
            };
            let mut at = 1;
            loop {
                let (last, run, level) = self.coefficient(b, set)?;
                at += run;
                if at > 63 {
                    break;
                }
                block[usize::from(SCANS[scan + at])] = level as i16;
                at += 1;
                if last {
                    break;
                }
            }
        }
        for (k, &e) in edge.iter().enumerate() {
            let place = if from_left { (k + 1) * 8 } else { k + 1 };
            block[place] = block[place].wrapping_add(e as i16);
        }
        let cell = &mut self.cells[here];
        cell.rows[n].copy_from_slice(&block[1..8]);
        for (k, v) in cell.cols[n].iter_mut().enumerate() {
            *v = block[(k + 1) * 8];
        }
        if any {
            let step = q as i32 * 2 + half;
            for v in &mut block[1..] {
                if *v != 0 {
                    *v = self.scaled(i32::from(*v), step, q as i32);
                }
            }
        }
        block[0] = (first * scale) as i16;
        inverse(block, 0, 8, 8, !any);
        if !centred {
            for v in block {
                *v = v.wrapping_sub(128);
            }
        }
        self.residuals[n] = own;
        self.parts[n] = if coded { 15 } else { 0 };
        self.intra |= 1 << n;
        Ok(())
    }

    /// A predicted block's residual. `size` is the macroblock's word for
    /// its transform; `None`, each block has its own.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn inter_block(
        &mut self,
        b: &mut Bits,
        n: usize,
        quant: i32,
        size: Option<u8>,
        first: bool,
    ) -> Result<(), Bad> {
        // The transforms' numbers: 0 whole, 1 the lower half of two wide
        // ones, 2 the upper, 3 both, 4 the right half of two tall ones, 5
        // the left, 6 both, 7 four quarters.
        const OF: [[u8; 8]; 3] = [
            [3, 6, 0, 7, 2, 1, 4, 5],
            [0, 4, 5, 7, 3, 6, 1, 2],
            [0, 6, 7, 1, 4, 5, 3, 2],
        ];
        let step = self.header.step;
        let kind = match size {
            Some(s) => s & 7,
            None => OF[step][walk(b, book(&SIZES, &SIZES_AT, step))?],
        };
        let mut without = 0;
        if kind == 7 {
            without = !(walk(b, book(&PARTS, &PARTS_AT, step))? + 1) & 15;
        } else if kind != 0 {
            let told = self.header.size.is_some() || size.is_some_and(|s| s & 8 != 0) && !first;
            without = if told || !self.stream.released && !first {
                match three(b) {
                    0 => 0,
                    v => v as usize ^ 3,
                }
            } else {
                [0, 2, 1, 0, 2, 1, 0][usize::from(kind)]
            };
        }
        let q = quant.abs();
        let step = q * 2 + if quant < 0 { 0 } else { self.header.half };
        let more = if self.header.uniform { 0 } else { q };
        let (size, wide, tall, scan): (_, usize, usize, &[u8]) = match kind {
            0 => (Size::Whole, 8, 8, &SCANS[..64]),
            1..=3 => (Size::Wide, 8, 4, &SCAN_8X4),
            4..=6 => (Size::Tall, 4, 8, &SCAN_4X8),
            _ => (Size::Quarters, 4, 4, &SCAN_4X4),
        };
        // (made where they stay: a copy and a clearing on the stack were 256
        // bytes a block more to write)
        self.residuals[n].0 = [0; 64];
        let many = 64 / (wide * tall);
        let mut parts = 0;
        for part in 0..many {
            if without >> (many - 1 - part) & 1 != 0 {
                continue;
            }
            let (x, y) = match size {
                Size::Whole => (0, 0),
                Size::Wide => (0, part * 4),
                Size::Tall => (part * 4, 0),
                Size::Quarters => (part % 2 * 4, part / 2 * 4),
            };
            parts |= match size {
                Size::Whole => 15,
                Size::Wide => 12 >> (part * 2),
                Size::Tall => 10 >> part,
                Size::Quarters => 8 >> part,
            };
            let corner = y * 8 + x;
            let mut at = 0;
            loop {
                let next = b.peek(32);
                let e = self.words[1][(next >> 23) as usize];
                let (last, run, v) = if e & SLOW == 0 {
                    // The code, its level's sign and the level's step at once.
                    let n = e >> 16;
                    b.skip(n + 1);
                    let minus = (next << n) as i32 >> 31;
                    let v = (e & 63) as i32 * step + more;
                    (
                        e >> 12 & 1 != 0,
                        (e >> 6 & 63) as usize,
                        ((v ^ minus) - minus) as i16,
                    )
                } else {
                    let (last, run, level) = self.coefficient(b, 1)?;
                    (last, run, self.scaled(level, step, q))
                };
                at += run;
                let Some(&place) = scan.get(at) else {
                    break;
                };
                self.residuals[n].0[(corner + usize::from(place)) & 63] = v;
                at += 1;
                if last {
                    break;
                }
            }
            inverse(&mut self.residuals[n].0, corner, wide, tall, at == 1);
        }
        self.parts[n] = parts;
        self.sizes[n] = size;
        Ok(())
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn i_macroblock(&mut self, b: &mut Bits, col: usize, row: usize) -> Result<Prediction, Bad> {
        let coded = symbol(b, &CODED_I, &self.coded)?;
        let told = b.flag();
        let here = self.cell(0);
        let quant = self.header.quant;
        self.cells[here].quant = quant as i8;
        self.cells[here].intra = 63;
        if self.header.kept {
            self.anchor[self.at] = Mv::default();
        }
        for n in 0..6 {
            let mut has = coded >> (5 - n) & 1 != 0;
            let (above, left) = (row > 0 || n == 2 || n == 3, col > 0 || n == 1 || n == 3);
            if n < 4 {
                // Told apart from what its neighbours have.
                let [a, c, d] = self
                    .around(n)
                    .map(|(back, k)| self.cells[self.cell(back)].coded >> k & 1 != 0);
                let (a, c, d) = (a && above, c && left, d && above && left);
                has ^= if d == a { c } else { a };
                self.cells[here].coded |= u8::from(has) << n;
            }
            self.intra_block(b, n, has, told, quant, (above, left))?;
        }
        Ok(Prediction::Intra)
    }

    /// The macroblock's quantiser; negative where it isn't the picture's.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn quantiser(&self, b: &mut Bits, col: usize, row: usize) -> i32 {
        let h = &self.header;
        let q = match h.uneven {
            Uneven::No => return h.quant,
            Uneven::Two if b.flag() => -h.other,
            Uneven::Two => h.quant,
            Uneven::Any => match b.get(3) as i32 {
                7 => -(b.get(5) as i32),
                more => -h.quant - more,
            },
            Uneven::Edges(which) => {
                let (cols, rows) = self.stream.size();
                let on = u8::from(col == 0)
                    | u8::from(row == 0) << 1
                    | u8::from(col + 1 == cols) << 2
                    | u8::from(row + 1 == rows) << 3;
                if which & on != 0 { -h.other } else { h.quant }
            }
        };
        if q == 0 || q.abs() > 31 { 1 } else { q }
    }

    /// A vector's difference (in quarters), whether words follow, and
    /// whether the block is intra.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn difference(&self, b: &mut Bits) -> Result<(Mv, bool, bool), Bad> {
        let h = &self.header;
        let from = book(&VECTORS, &VECTORS_AT, h.vectors);
        let mut k = symbol(b, from, &self.difference)? + 1;
        let words = k > 36;
        if words {
            k -= 37;
        }
        let less = u32::from(!h.quarter);
        let v = match k {
            0 | 36 => Mv::default(),
            35 => Mv {
                x: b.get(h.reach[0] - less) as i16,
                y: b.get(h.reach[1] - less) as i16,
            },
            _ => {
                let mut one = |k: usize| {
                    let bits = [0, 2, 3, 4, 5, 8][k] - if k == 5 { less } else { 0 };
                    if bits == 0 {
                        return 0;
                    }
                    let v = b.get(bits) as i16;
                    let size = (v >> 1) + [0, 1, 3, 7, 15, 31][k];
                    if v & 1 != 0 { -size } else { size }
                };
                Mv {
                    x: one(k % 6),
                    y: one(k / 6),
                }
            }
        };
        let by = if h.quarter { 1 } else { 2 };
        Ok((
            Mv {
                x: v.x * by,
                y: v.y * by,
            },
            words,
            k == 36,
        ))
    }

    /// `v` brought into the range vectors have, around the end.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn wrapped(&self, x: i32, y: i32) -> Mv {
        let one = |v: i32, bits: u32| {
            let r = 1 << (bits - 1);
            (((v + r) & (2 * r - 1)) - r) as i16
        };
        Mv {
            x: one(x, self.header.reach[0]),
            y: one(y, self.header.reach[1]),
        }
    }

    /// `v` kept from pointing too far out of the picture: at most `out`
    /// before it, for a macroblock `unit` wide at `col`, `row`.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn held(&self, v: (i32, i32), (x, y): (i32, i32), out: i32, unit: i32) -> (i32, i32) {
        let (cols, rows) = self.stream.size();
        let far = |n: usize| n as i32 * unit - 4;
        (
            v.0.max(out - x).min(far(cols) - x),
            v.1.max(out - y).min(far(rows) - y),
        )
    }

    /// Keeps block `n`'s vector, or all four's.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn keep(&mut self, n: usize, one: bool, col: usize, v: Mv) {
        for k in if one { 0..4 } else { n..n + 1 } {
            self.vectors[2 + k / 2][2 * col + k % 2] = v;
        }
    }

    /// P: block `n`'s vector, or the macroblock's one, from its neighbours'
    /// and the difference told.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn vector(
        &mut self,
        b: &mut Bits,
        n: usize,
        one: bool,
        (col, row): (usize, usize),
        more: Mv,
    ) -> Mv {
        let last = col + 1 == self.cols;
        let up = 1 + n / 2;
        let x = 2 * col + n % 2;
        let above = row > 0 || n > 1;
        let left = col > 0 || n == 1 || n == 3;
        let get = |have: bool, line: usize, at: usize| {
            if have {
                self.vectors[line][at]
            } else {
                Mv::default()
            }
        };
        let a = get(above, up, x);
        let c = get(left, 2 + n / 2, x.wrapping_sub(1));
        let side = above && !(one && self.cols == 1);
        let d = match n {
            _ if one && last => get(side, 1, x.wrapping_sub(1)),
            _ if one => get(side, 1, x + 2),
            0 if col > 0 => get(side, 1, x - 1),
            0 if self.stream.released => get(side, 1, x + 1),
            // Streams from before the release take the picture's far end.
            0 => get(side, 0, 2 * self.cols - 1),
            1 if last => get(side, 1, x - 1),
            1 => get(side, 1, x + 1),
            2 => get(side, 2, x + 1),
            _ => get(side, 2, x - 1),
        };
        let p = if usize::from(above) + usize::from(left) + usize::from(side) > 1 {
            Mv {
                x: middle(a.x, d.x, c.x),
                y: middle(a.y, d.y, c.y),
            }
        } else if above {
            a
        } else {
            c
        };
        let place = (
            (col as i32 * 2 + n as i32 % 2) * 32,
            (row as i32 * 2 + n as i32 / 2) * 32,
        );
        let out = if one { -60 } else { -28 };
        let mut p = self.held((i32::from(p.x), i32::from(p.y)), place, out, 64);
        if above && left {
            let far = |v: Mv| (p.0 - i32::from(v.x)).abs() + (p.1 - i32::from(v.y)).abs() > 32;
            // Too far from either: the stream says which of the two.
            if far(a) || far(c) {
                let v = if b.flag() { a } else { c };
                p = (i32::from(v.x), i32::from(v.y));
            }
        }
        let v = self.wrapped(p.0 + i32::from(more.x), p.1 + i32::from(more.y));
        self.keep(n, one, col, v);
        v
    }

    /// Chroma's vector, from luma's.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn chroma(&self, v: Mv) -> Mv {
        let half = |v: i16| (v + i16::from(v & 3 == 3)) >> 1;
        let told = Mv {
            x: half(v.x),
            y: half(v.y),
        };
        if !self.stream.fast_chroma {
            return told;
        }
        let whole = |v: i16| v - v.signum() * (v & 1);
        Mv {
            x: whole(told.x),
            y: whole(told.y),
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn one(&self, v: Mv) -> Vectors {
        Vectors {
            luma: [v; 4],
            four: false,
            chroma: self.chroma(v),
        }
    }

    /// Whether blocks above and left of `n` are there and intra.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn beside(&self, n: usize, col: usize, row: usize) -> (bool, bool) {
        let [a, c, _] = self.around(n);
        let is = |(back, k): (usize, usize)| self.cells[self.cell(back)].intra >> k & 1 != 0;
        (
            (row > 0 || n == 2 || n == 3) && is(a),
            (col > 0 || n == 1 || n == 3) && is(c),
        )
    }

    /// The transform word a macroblock starts with.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn size(&self, b: &mut Bits) -> Result<Option<u8>, Bad> {
        if self.header.size.is_some() {
            return Ok(self.header.size);
        }
        let step = self.header.step;
        Ok(Some(walk(b, book(&SIZES_MB, &SIZES_MB_AT, step))? as u8))
    }

    /// The six blocks: those in `coded` (bit 0 the first) have words.
    #[expect(
        clippy::too_many_arguments,
        reason = "the macroblock's words, each read by another step"
    )]
    fn blocks<S: Sink>(
        &mut self,
        sink: &mut S,
        b: &mut Bits,
        (col, row): (usize, usize),
        coded: u8,
        told: bool,
        quant: i32,
        mut size: Option<u8>,
    ) -> Result<(), Bad> {
        let intra = self.cells[self.cell(0)].intra;
        let mut first = true;
        for n in 0..6 {
            sink.soon();
            let has = coded >> n & 1 != 0;
            if intra >> n & 1 != 0 {
                let beside = self.beside(n, col, row);
                self.intra_block(b, n, has, told, quant, beside)?;
            } else if has {
                self.inter_block(b, n, quant, size, first)?;
                first = false;
                if self.header.size.is_none() && size.is_some_and(|s| s < 8) {
                    size = None;
                }
            }
        }
        Ok(())
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn marked(&self, b: &mut Bits, mark: u8) -> bool {
        if self.header.raw & mark != 0 {
            b.flag()
        } else {
            self.planes[self.at] & mark != 0
        }
    }

    /// Which blocks have words, bit 0 the first.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn pattern(&self, b: &mut Bits) -> Result<u8, Bad> {
        let from = book(&CODED, &CODED_AT, self.header.coded);
        Ok((symbol(b, from, &self.coded)? as u8).reverse_bits() >> 2)
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn p_macroblock<S: Sink>(
        &mut self,
        b: &mut Bits,
        col: usize,
        row: usize,
        sink: &mut S,
    ) -> Result<Prediction, Bad> {
        let place = (col, row);
        let here = self.cell(0);
        let four = self.marked(b, FOUR);
        let skipped = self.marked(b, SKIP);
        if !four {
            let (more, words, intra) = if skipped {
                (Mv::default(), false, false)
            } else {
                self.difference(b)?
            };
            let v = if intra {
                self.keep(0, true, col, Mv::default());
                Mv::default()
            } else {
                self.vector(b, 0, true, place, more)
            };
            self.anchor[self.at] = v;
            let made = if intra {
                Prediction::Intra
            } else {
                Prediction::Past(self.one(v))
            };
            if !intra && !words {
                return Ok(made);
            }
            // The order the quantiser and the rest come in depends on both.
            let (quant, told, coded);
            if words {
                told = intra && b.flag();
                coded = self.pattern(b)?;
                quant = self.quantiser(b, col, row);
            } else {
                quant = self.quantiser(b, col, row);
                told = b.flag();
                coded = 0;
            }
            self.cells[here].quant = quant as i8;
            let size = if intra {
                self.header.size
            } else {
                self.size(b)?
            };
            if intra {
                self.cells[here].intra = 63;
            }
            self.blocks(sink, b, place, coded, told, quant, size)?;
            return Ok(made);
        }

        let mut vectors = [Mv::default(); 4];
        let pattern = if skipped { 0 } else { self.pattern(b)? };
        let (mut intra, mut coded) = (0u8, pattern & 0x30);
        for (n, v) in vectors.iter_mut().enumerate() {
            let (mut more, mut is) = (Mv::default(), false);
            if pattern >> n & 1 != 0 {
                let words;
                (more, words, is) = self.difference(b)?;
                coded |= u8::from(words) << n;
            }
            if is {
                intra |= 1 << n;
                self.keep(n, false, col, Mv::default());
            } else {
                *v = self.vector(b, n, false, place, more);
            }
        }
        let some = intra.count_ones();
        if some >= 3 {
            intra |= 0x30;
        }
        // Chroma's vector is the middle of those there are.
        let v = if some >= 3 {
            Mv::default()
        } else {
            let of = |get: fn(&Mv) -> i16| {
                let (mut sum, mut low, mut high) = (0, i32::MAX, i32::MIN);
                for (k, v) in vectors.iter().enumerate() {
                    if intra >> k & 1 == 0 {
                        let v = i32::from(get(v));
                        (sum, low, high) = (sum + v, low.min(v), high.max(v));
                    }
                }
                (match some {
                    0 => (sum - low - high) / 2,
                    1 => sum - low - high,
                    _ => sum / 2,
                }) as i16
            };
            Mv {
                x: of(|m| m.x),
                y: of(|m| m.y),
            }
        };
        self.anchor[self.at] = v;
        self.cells[here].intra = intra;
        let chroma = self.chroma(v);
        let made = if intra == 63 {
            Prediction::Intra
        } else {
            Prediction::Past(Vectors {
                luma: vectors,
                four: true,
                chroma,
            })
        };
        let residual = coded & !intra != 0;
        if intra == 0 && !residual {
            return Ok(made);
        }
        let quant = self.quantiser(b, col, row);
        self.cells[here].quant = quant as i8;
        let near = (0..6).any(|n| {
            intra >> n & 1 != 0 && {
                let (a, c) = self.beside(n, col, row);
                a || c
            }
        });
        let told = near && b.flag();
        let size = if residual {
            self.size(b)?
        } else {
            self.header.size
        };
        self.blocks(sink, b, place, coded, told, quant, size)?;
        Ok(made)
    }

    /// B: the two vectors, those not told taken from the picture after.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn both(&mut self, place: (usize, usize), direct: bool, how: Way, more: [Mv; 2]) -> Prediction {
        let (col, row) = place;
        // Borrowed from the picture after it. Windows first keeps its whole
        // pixels near the picture, by the macroblock's place in chroma.
        let near = |v: i16, at: usize, of: usize| {
            let (at, of) = (at as i16, of as i16);
            (v >> 2).max(-8 * (at + 1)).min(8 * (of - at)) * 4 + (v & 3)
        };
        let (cols, rows) = self.stream.size();
        let next = self.anchor[self.at];
        let next = Mv {
            x: near(next.x, col, cols),
            y: near(next.y, row, rows),
        };
        let quarter = self.header.quarter;
        let mut v = [Mv::default(); 2];
        for (k, v) in v.iter_mut().enumerate() {
            let by = self.header.between - if k == 1 { 256 } else { 0 };
            let part = |v: i16| {
                let v = i32::from(v) * by;
                if quarter {
                    (v + 128) >> 8
                } else {
                    2 * ((v + 255) >> 9)
                }
            };
            let far = (col as i32 * 64, row as i32 * 64);
            let (x, y) = self.held((part(next.x), part(next.y)), far, -60, 64);
            *v = Mv {
                x: x as i16,
                y: y as i16,
            };
            let used = match how {
                Way::Past => k == 0,
                Way::Future => k == 1,
                Way::Both => true,
            };
            if direct || !used {
                continue;
            }
            let (up, now) = (&self.vectors[k], &self.vectors[2 + k]);
            let c = if col > 0 { now[col - 1] } else { Mv::default() };
            let p = if row == 0 {
                c
            } else if self.cols == 1 {
                up[0]
            } else {
                let a = up[col];
                let d = if col + 1 == self.cols {
                    up[col - 1]
                } else {
                    up[col + 1]
                };
                Mv {
                    x: middle(a.x, d.x, c.x),
                    y: middle(a.y, d.y, c.y),
                }
            };
            let far = (col as i32 * 32, row as i32 * 32);
            let (x, y) = self.held((i32::from(p.x), i32::from(p.y)), far, -28, 32);
            *v = self.wrapped(x + i32::from(more[k].x), y + i32::from(more[k].y));
        }
        for (line, &v) in self.vectors[2..].iter_mut().zip(&v) {
            line[col] = v;
        }
        let [past, future] = v.map(|v| self.one(v));
        match how {
            Way::Past => Prediction::Past(past),
            Way::Future => Prediction::Future(future),
            Way::Both => Prediction::Both(past, future),
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn b_macroblock<S: Sink>(
        &mut self,
        b: &mut Bits,
        col: usize,
        row: usize,
        sink: &mut S,
    ) -> Result<Prediction, Bad> {
        let place = (col, row);
        let here = self.cell(0);
        let direct = self.marked(b, DIRECT);
        let skipped = self.marked(b, SKIP);
        let mut more = [Mv::default(); 2];
        let (mut words, mut intra) = (false, false);
        let mut how = Way::Both;
        if !direct {
            if !skipped {
                (more[1], words, intra) = self.difference(b)?;
                more[0] = more[1];
            }
            if !intra {
                let late = self.header.between >= 128;
                how = match three(b) {
                    2 => Way::Both,
                    v if (v == 0) == late => Way::Future,
                    _ => Way::Past,
                };
                if how == Way::Both {
                    more[0] = Mv::default();
                }
            }
        }
        if skipped || !direct && !words && !intra {
            return Ok(self.both(place, direct, how, more));
        }
        if !direct && !intra && how == Way::Both {
            let is;
            (more[0], words, is) = self.difference(b)?;
            if is {
                return Err(Bad);
            }
            if !words {
                return Ok(self.both(place, direct, how, more));
            }
        }
        let made = if intra {
            for line in &mut self.vectors[2..] {
                line[col] = Mv::default();
            }
            self.cells[here].intra = 63;
            Prediction::Intra
        } else {
            self.both(place, direct, how, more)
        };
        let (quant, told, coded);
        if intra && !words {
            quant = self.quantiser(b, col, row);
            told = b.flag();
            coded = 0;
        } else {
            told = intra && b.flag();
            coded = self.pattern(b)?;
            quant = self.quantiser(b, col, row);
        }
        self.cells[here].quant = quant as i8;
        let size = if intra {
            self.header.size
        } else {
            self.size(b)?
        };
        self.blocks(sink, b, place, coded, told, quant, size)?;
        Ok(made)
    }
}

/// Which references a B picture's macroblock is built on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Past,
    Future,
    Both,
}

/// `v / step` as the standard rounds it: by a whole number of 2^18ths.
#[cfg_attr(target_os = "none", optimize(size))]
fn rescale(v: i32, step: i32) -> i32 {
    let by = (0x4_0000 + step / 2) / step.max(1);
    v.wrapping_mul(by).wrapping_add(0x2_0000) >> 18
}
