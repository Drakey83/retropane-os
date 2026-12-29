//! Windows Media Video 7 and 8 (`WMV1`, `WMV2`) and Microsoft's own MPEG-4,
//! versions 2 and 3 (`MP42`, `MP43`; DivX 3 is the latter by another name),
//! parsed to the same macroblocks as `rp-mpeg4`'s: what the 2700G draws
//! (ADR-0042 amendment B5).
//!
//! Microsoft never published them. How they work is read from FFmpeg's
//! decoders (`msmpeg4dec.c`, `msmpeg4.c`, `wmv2dec.c`, `wmv2.c` of release
//! 7.1) and the tables are FFmpeg's (`tables.rs`):
//!
//! > MSMPEG4 backend for encoder and decoder
//! > Copyright (c) 2001 Fabrice Bellard
//! > Copyright (c) 2002-2013 Michael Niedermayer <michaelni@gmx.at>
//! > Copyright (c) 2002 The FFmpeg Project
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
//! This crate is under the same license. Written anew in Rust (2026).
//!
//! **What others do.** FFmpeg expands the code books into 80 KB of lookups,
//! divides three times for every first coefficient's prediction, and has
//! WMV2's half blocks by transforms of their own on the CPU. **Here:**
//! - a book is one sorted list of words, entered by the next 7 bits: 22 KB
//!   for all of them, and most codes one look;
//! - first coefficients are kept undivided: a picture has one step size, so
//!   there is nothing to divide;
//! - **half blocks go to the chip**, which has no such transform for them:
//!   each coefficient is spread over the 8 whose waves make the same pixels
//!   ([`HALF`]), eight multiplications and no transform on the CPU.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

mod other;
mod other_tables;
mod paint;
mod tables;
#[cfg(test)]
mod tests;

use rp_mpeg4::{
    Error, Kind, MOST_COLS, MOST_MBS, Macroblock, Mv, Prediction, Refused, Report,
    SCANS as ZIGZAGS, Sink, Vectors,
    bits::{Bits, Header},
    old,
    rows::{BAND, Now, Out, Stopped},
    word,
};
use tables::{BLOCKS, DC, HALF, HALVES, INTRA_BLOCKS, RUNS, SCANS, VECTORS};

/// A code book ([`tables`]): each word a code at its top and what it means in
/// its low `BITS`; a code is as long as the way to the next one says.
pub(crate) struct Book<const BITS: u32> {
    codes: &'static [u32],
    /// Where the codes under each 7 first bits start.
    start: &'static [u16; 128],
}

impl<const BITS: u32> Book<BITS> {
    /// The next code's number in the list, taken.
    #[inline]
    fn next(&self, b: &mut Bits<'_>) -> usize {
        let w = b.peek(32);
        let top = (w >> 25) as usize;
        let mut low = usize::from(self.start[top]);
        let mut high = match self.start.get(top + 1) {
            Some(&n) => usize::from(n),
            None => self.codes.len() - 1,
        };
        while low < high {
            let middle = (low + high).div_ceil(2);
            if self.codes[middle] >> BITS <= w >> BITS {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        let place = |k: usize| self.codes.get(k).map_or(0, |c| c >> BITS << BITS);
        // (a power of two: the codes of one length are that far apart)
        b.skip(place(low + 1).wrapping_sub(place(low)).leading_zeros() + 1);
        low
    }

    /// What the next code means, taken.
    #[inline]
    fn read(&self, b: &mut Bits<'_>) -> u32 {
        self.codes[self.next(b)] & ((1 << BITS) - 1)
    }
}

/// Which of the family.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Version {
    /// Microsoft's MPEG-4 version 2 (`MP42`).
    #[default]
    Two,
    /// Version 3 (`MP43`, `DIV3`).
    Three,
    /// Windows Media Video 7 (`WMV1`).
    Seven,
    /// Windows Media Video 8 (`WMV2`).
    Eight,
}

/// What WMV2 says of itself beside its pictures.
#[derive(Clone, Copy, Debug, Default)]
struct Tools {
    fine: bool,
    halves: bool,
    other_intra: bool,
    choice: bool,
    by_block: bool,
    /// Blocks' edges are smoothed.
    smooth: bool,
    /// The CPU draws the whole film: its edges are smoothed, or its intra
    /// blocks may be predicted from pixels.
    drawn: bool,
}

/// Macroblocks at most (352 x 288) where the CPU makes every picture: what
/// the X51v's is worked out to keep up with (ADR-0042 amendment B7).
const MOST_DRAWN: usize = 396;

/// The sum of the pixels of the block left of block `n`, or above it.
type Beside<'a> = &'a dyn Fn(usize, bool) -> i32;

/// A picture found.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    /// Its kind: I or P.
    pub kind: Kind,
    /// False: the one before it again.
    pub coded: bool,
    /// The prediction's means round down.
    pub round_down: bool,
    /// A key picture coded the other way ("J").
    other: bool,
    q: i32,
    at: usize,
}

/// A block's neighbors' part: its first coefficient (not scaled), its first
/// row and column.
#[derive(Clone, Copy)]
struct Edge {
    dc: i16,
    row: [i16; 7],
    col: [i16; 7],
}

impl Edge {
    const fn none(dc: i16) -> Self {
        Self {
            dc,
            row: [0; 7],
            col: [0; 7],
        }
    }
}

/// What a macroblock's lower blocks leave the row below it: the two luma
/// ones', then the chroma ones'.
#[derive(Clone, Copy)]
struct Floor {
    dc: [i16; 4],
    row: [[i16; 7]; 4],
}

impl Floor {
    const fn none(dc: i16) -> Self {
        Self {
            dc: [dc; 4],
            row: [[0; 7]; 4],
        }
    }
}

/// How a picture's coefficients are coded.
#[derive(Clone, Copy, Default)]
struct How {
    q: i32,
    /// Macroblocks may be left out by a bit of their own.
    skips: bool,
    /// WMV2's: which book says the coded blocks, vectors finer than halves,
    /// blocks' shapes said a macroblock at a time, or the shape of all (0
    /// whole, 1 two of 8 x 4, 2 two of 4 x 8).
    blocks: usize,
    fine: bool,
    own_shape: bool,
    shape: usize,
    /// The books: an intra block's luma, chroma, a predicted block's.
    luma: usize,
    chroma: usize,
    /// They are said a macroblock at a time.
    by_block: bool,
    dc: usize,
    vectors: usize,
    /// The third escape's sizes, once met.
    level: u32,
    run: u32,
    /// Intra blocks are predicted from the pixels beside them.
    beside: bool,
}

/// The parser.
pub struct Decoder {
    version: Version,
    size: (u16, u16),
    tools: Tools,
    slices: u32,
    /// Pictures' rounding takes turns.
    turns: bool,
    down: bool,
    /// WMV1's bits a second, which say what its pictures use.
    speed: u32,
    /// Rows to a slice.
    slice: usize,
    /// The first coefficient outside the picture and by predicted blocks:
    /// luma, chroma.
    outside: [i16; 2],
    scales: [i32; 2],
    left: [Edge; 6],
    floor: [Floor; MOST_COLS],
    corner: [i16; 4],
    /// Vectors of the row above, one more to its right, and the last one's.
    above: [Mv; MOST_COLS + 1],
    before: Mv,
    /// The macroblock under way's, as it is coded.
    coded_vector: Mv,
    /// Luma blocks coded, above and before (I pictures).
    coded: [u8; MOST_COLS],
    was: u8,
    corner_coded: u8,
    /// WMV2's macroblocks not coded, a bit each.
    skipped: [u8; MOST_MBS.div_ceil(8)],
    /// A block's places in its scan and levels.
    list: [(u8, i16); 64],
    words: [u32; 6 * 64],
    count: usize,
    /// Which of the two pictures the CPU keeps was drawn last.
    newest: usize,
}

/// The data makes no sense from here on.
struct Bad;

/// 0, 1 or 2 by one or two bits.
fn three(b: &mut Bits<'_>) -> usize {
    if b.flag() { 1 + b.get(1) as usize } else { 0 }
}

fn middle(a: i16, b: i16, c: i16) -> i16 {
    a.max(b).min(a.min(b).max(c))
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Nothing seen yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            version: Version::Two,
            size: (0, 0),
            tools: Tools {
                fine: false,
                halves: false,
                other_intra: false,
                choice: false,
                by_block: false,
                smooth: false,
                drawn: false,
            },
            slices: 1,
            turns: false,
            down: false,
            speed: 0,
            slice: 1,
            outside: [0; 2],
            scales: [0; 2],
            left: [Edge::none(0); 6],
            floor: [Floor::none(0); MOST_COLS],
            corner: [0; 4],
            above: [Mv { x: 0, y: 0 }; MOST_COLS + 1],
            before: Mv { x: 0, y: 0 },
            coded_vector: Mv { x: 0, y: 0 },
            coded: [0; MOST_COLS],
            was: 0,
            corner_coded: 0,
            skipped: [0; MOST_MBS.div_ceil(8)],
            list: [(0, 0); 64],
            words: [0; 6 * 64],
            count: 0,
            newest: 0,
        }
    }

    /// [`Self::new`] made straight into `slot`: made whole and moved, it
    /// was part of an 8 KB frame.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Decoder {
            version: Version::Two,
            size: (0, 0),
            tools: Tools {
                fine: false,
                halves: false,
                other_intra: false,
                choice: false,
                by_block: false,
                smooth: false,
                drawn: false,
            },
            slices: 1,
            turns: false,
            down: false,
            speed: 0,
            slice: 1,
            outside: [0; 2],
            scales: [0; 2],
            left: [Edge::none(0); 6],
            floor: @each Floor::none(0),
            corner: [0; 4],
            above: @each Mv { x: 0, y: 0 },
            before: Mv { x: 0, y: 0 },
            coded_vector: Mv { x: 0, y: 0 },
            coded: @each 0,
            was: 0,
            corner_coded: 0,
            skipped: @each 0,
            list: @each (0, 0),
            words: @each 0,
            count: 0,
            newest: 0,
        })
    }

    /// Ready for a film of `version`, `size` pixels large, its file's own
    /// description in `setup`.
    ///
    /// # Errors
    /// It is too large, or makes no sense.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn begin(&mut self, version: Version, size: (u16, u16), setup: &[u8]) -> Result<(), Error> {
        let (cols, rows) = (size.0.div_ceil(16), size.1.div_ceil(16));
        if cols == 0
            || rows == 0
            || usize::from(cols) > MOST_COLS
            || usize::from(cols) * usize::from(rows) > MOST_MBS
        {
            return Err(Error::Refused(Refused::Size));
        }
        (self.version, self.size) = (version, size);
        (self.turns, self.down, self.speed) = (version == Version::Eight, false, 0);
        self.slice = rows.into();
        self.slices = 1;
        self.tools = Tools::default();
        if version == Version::Eight {
            if setup.len() < 4 {
                return Err(Error::Header);
            }
            let mut h = Header::new(setup);
            h.skip(16);
            let [fine, smooth, halves, other_intra, choice, by_block] = [(); 6].map(|()| h.flag());
            self.tools = Tools {
                fine,
                halves,
                other_intra,
                choice,
                by_block,
                smooth,
                drawn: smooth,
            };
            self.slices = h.get(3);
            if self.slices == 0 {
                return Err(Error::Header);
            }
            if smooth && usize::from(cols) * usize::from(rows) > MOST_DRAWN {
                return Err(Error::Refused(Refused::Size));
            }
            self.slice = (usize::from(rows) / self.slices as usize).max(1);
        }
        // Whether they are is known only at a key picture, by its rate.
        self.tools.drawn |= version == Version::Seven && self.small();
        Ok(())
    }

    /// The film's size in pixels, once [`Self::begin`] took it.
    #[must_use]
    pub fn size(&self) -> Option<(u16, u16)> {
        (self.size.0 != 0).then_some(self.size)
    }

    fn small(&self) -> bool {
        u32::from(self.size.0) * u32::from(self.size.1) < 320 * 240
    }

    /// Bytes [`Self::draw`] needs of its caller for this film, their contents
    /// kept from picture to picture: none if it is never called.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn room(&self) -> usize {
        let (cols, rows) = self.blocks();
        if self.tools.drawn {
            2 * 384 * cols * rows
        } else if self.tools.other_intra {
            cols * BAND
        } else {
            0
        }
    }

    /// Whether `picture` is one for [`Self::draw`]: the chip can't make it.
    #[must_use]
    pub const fn draws(&self, picture: &Picture) -> bool {
        self.tools.drawn || picture.other
    }

    /// Whether [`Self::draw`] keeps the picture before, to finish a damaged
    /// one from.
    #[must_use]
    pub const fn keeps(&self) -> bool {
        self.tools.drawn
    }

    /// A picture's pixels, made here in `work` and handed to `out`: all
    /// its rows, or fewer where it is damaged and nothing is kept.
    ///
    /// # Errors
    /// `out`'s.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn draw(
        &mut self,
        data: &[u8],
        picture: &Picture,
        work: &mut [u8],
        out: &mut dyn Out,
    ) -> Result<Report, Stopped> {
        let (cols, rows) = self.blocks();
        let one = 384 * cols * rows;
        let band = !self.tools.drawn;
        let (mut older, mut newest): (&mut [u8], &mut [u8]) = (&mut [], &mut []);
        let mut strip: &mut [u8] = &mut [];
        if band {
            strip = work;
        } else {
            let (a, b) = work.split_at_mut(one);
            (older, newest) = if self.newest == 0 { (b, a) } else { (a, b) };
        }
        let made = if picture.other {
            self.down = picture.round_down;
            let mut b = Bits::new(&data[(picture.at / 8).min(data.len())..]);
            b.skip((picture.at % 8) as u32 + 1);
            let mut other = other::Other::new(&mut b, picture.q, self.tools.smooth);
            let mut report = Report::default();
            for row in 0..rows {
                let mut now = if band {
                    Now::band(strip, cols, row)
                } else {
                    Now::whole(older, cols, rows)
                };
                if other.row(&mut b, &mut now, row).is_err() {
                    // Damaged: what is there of it, the rest as it was.
                    report.concealed = ((rows - row) * cols) as u32;
                    if !band {
                        for (at, one) in
                            [(0, 256), (256 * cols * rows, 64), (320 * cols * rows, 64)]
                        {
                            let part = at + one * cols * row..at + one * cols * rows;
                            older[part.clone()].copy_from_slice(&newest[part]);
                        }
                        for row in row..rows {
                            Now::whole(older, cols, rows).finished(out, row, row + 1 == rows)?;
                        }
                    }
                    break;
                }
                now.finished(out, row, row + 1 == rows)?;
            }
            report
        } else {
            let how = (picture.q, picture.round_down, self.tools.smooth);
            let now = Now::whole(older, cols, rows);
            let mut to = paint::Painter::new(now, newest, out, rows, how);
            self.picture(data, picture, &mut to)?
        };
        self.newest ^= 1;
        Ok(made)
    }

    fn blocks(&self) -> (usize, usize) {
        (
            usize::from(self.size.0).div_ceil(16),
            usize::from(self.size.1).div_ceil(16),
        )
    }

    /// The picture that `data` is, a file's frame.
    ///
    /// # Errors
    /// Its header makes no sense.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn find(&self, data: &[u8]) -> Result<Picture, Error> {
        let mut h = Header::new(data);
        let eight = self.version == Version::Eight;
        let (cols, rows) = self.blocks();
        if !eight && data.len() * 64 < cols * rows {
            return Err(Error::Header);
        }
        let kind = match h.get(if eight { 1 } else { 2 }) {
            0 => Kind::I,
            1 => Kind::P,
            _ => return Err(Error::Header),
        };
        if eight && kind == Kind::I {
            h.skip(7);
        }
        let q = h.get(5) as i32;
        if q == 0 || h.over() {
            return Err(Error::Header);
        }
        let at = h.at();
        let other = eight && kind == Kind::I && self.tools.other_intra && h.flag();
        // A picture whose every row or column says.
        let mut same = false;
        if eight && kind == Kind::P && h.peek(1) != 0 {
            let mut left = if h.get(2) == 3 { cols } else { rows };
            while left > 0 && h.flag() {
                left -= 1;
            }
            same = left == 0;
        }
        Ok(Picture {
            kind,
            coded: !same,
            // (one that repeats the last has no turn of its own to take)
            round_down: match kind {
                Kind::I => true,
                _ => self.turns && !self.down,
            },
            other,
            q,
            at,
        })
    }

    /// A picture's macroblocks out of the `data` it was found in, each to
    /// `sink` exactly once, whatever the data.
    ///
    /// # Errors
    /// The sink's.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn picture<S: Sink>(
        &mut self,
        data: &[u8],
        picture: &Picture,
        sink: &mut S,
    ) -> Result<Report, S::Error> {
        let mut report = Report::default();
        if !picture.coded {
            return Ok(report);
        }
        self.down = picture.round_down;
        let mut b = Bits::new(&data[(picture.at / 8).min(data.len())..]);
        b.skip((picture.at % 8) as u32);
        let (cols, rows) = self.blocks();
        self.scale(picture.q);
        let head = self.head(&mut b, picture);
        let mut good = head.is_ok();
        let mut how = head.unwrap_or_default();
        how.beside = self.version == Version::Seven
            && picture.kind == Kind::P
            && self.small()
            && self.speed <= 128 * 1024;
        for row in 0..rows {
            let first = row % self.slice == 0;
            self.row(row == 0 || first && self.version < Version::Seven);
            for col in 0..cols {
                let mut vectors = Vectors::default();
                let made = if good && !b.over() {
                    self.count = 0;
                    self.coded_vector = Mv::default();
                    let mb = row * cols + col;
                    self.one(
                        &mut b,
                        picture.kind,
                        &mut how,
                        (col, mb, first),
                        &mut vectors,
                        &|n, top| {
                            // The block above or left of block `n`.
                            let (plane, one) = if n < 4 { (0, 16) } else { (n - 3, 8) };
                            let (x, y) = (col * one, row * one);
                            if if top { y } else { x } == 0 {
                                return 1024 * 8;
                            }
                            let (x, y) = if top { (x, y - 8) } else { (x - 8, y) };
                            sink.sum(plane, x, y) as i32
                        },
                    )
                } else {
                    Err(Bad)
                };
                let (intra, coded) = match made {
                    Ok(m) if !b.over() => m,
                    _ => {
                        // Damaged: the rest as it was.
                        good = false;
                        report.concealed += 1;
                        (vectors, self.count) = (Vectors::default(), 0);
                        self.coded_vector = Mv::default();
                        self.predicted();
                        (false, 0)
                    }
                };
                self.leave(col);
                sink.macroblock(&Macroblock {
                    col: col as u32,
                    row: row as u32,
                    prediction: if intra {
                        Prediction::Intra
                    } else {
                        Prediction::Past(&vectors)
                    },
                    coded,
                    words: &self.words[..self.count],
                })?;
                report.words += self.count as u32;
            }
        }
        // Versions 2 and 3 say after an I picture whether roundings take
        // turns.
        if self.version < Version::Seven && picture.kind == Kind::I && good {
            let length = if self.version == Version::Three {
                17
            } else {
                16
            };
            let left = b.left();
            if left < length + 8 {
                self.turns = false;
                if left >= length {
                    b.skip(16);
                    self.turns = self.version == Version::Three && b.flag();
                }
            }
        }
        Ok(report)
    }

    /// A step size's scales of the first coefficients.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn scale(&mut self, q: i32) {
        self.scales = match (self.version, q) {
            (Version::Two, _) => [8; 2],
            (Version::Three, ..5) => [8; 2],
            (Version::Three, ..9) => [2 * q, (q + 13) / 2],
            (Version::Three, ..25) => [q + 8, (q + 13) / 2],
            (Version::Three, _) => [2 * q - 16, q - 6],
            _ => [8 + (q - 4).max(0) / 2; 2],
        };
        self.outside = self.scales.map(|s| ((1024 + s / 2) / s) as i16);
    }

    /// A row begun; `clear`: nothing above it is looked at.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn row(&mut self, clear: bool) {
        let [luma, chroma] = self.outside;
        if clear {
            let mut none = Floor::none(luma);
            (none.dc[2], none.dc[3]) = (chroma, chroma);
            self.floor.fill(none);
            self.above.fill(Mv::default());
            self.coded.fill(0);
        }
        self.corner = [luma, luma, chroma, chroma];
        (self.before, self.was, self.corner_coded) = (Mv::default(), 0, 0);
        self.predicted();
    }

    /// The macroblock just done is none that intra ones are predicted from.
    fn predicted(&mut self) {
        let [luma, chroma] = self.outside;
        for (n, e) in self.left.iter_mut().enumerate() {
            *e = Edge::none(if n < 4 { luma } else { chroma });
        }
    }

    /// The macroblock at `col` done: what it leaves the next and the row
    /// below.
    fn leave(&mut self, col: usize) {
        let v = self.coded_vector;
        let f = &mut self.floor[col];
        self.corner = f.dc;
        for (k, e) in self.left[2..].iter().enumerate() {
            (f.dc[k], f.row[k]) = (e.dc, e.row);
        }
        // (the one above is still wanted by the next macroblock only as
        // its right neighbor, which this isn't)
        self.above[col] = v;
        self.before = v;
    }

    /// The picture's own choices after its step size.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn head(&mut self, b: &mut Bits<'_>, p: &Picture) -> Result<How, Bad> {
        let mut how = How {
            q: p.q,
            ..How::default()
        };
        let intra = p.kind == Kind::I;
        if self.version == Version::Eight {
            return self.head_eight(b, intra, how);
        }
        if intra {
            let code = b.get(5) as usize;
            if code < 0x17 {
                return Err(Bad);
            }
            self.slice = (self.blocks().1 / (code - 0x16)).max(1);
        }
        if self.version == Version::Seven && intra {
            b.skip(5);
            self.speed = b.get(11) * 1024;
            self.turns = b.flag();
        }
        how.skips = !intra && b.flag();
        how.blocks = 3;
        match self.version {
            Version::Two => (how.luma, how.chroma) = (2, 2),
            _ => {
                how.by_block = self.version == Version::Seven && self.speed > 50 * 1024 && b.flag();
                if !how.by_block {
                    how.chroma = three(b);
                    how.luma = if intra { three(b) } else { how.chroma };
                }
                how.dc = b.get(1) as usize;
                if !intra {
                    how.vectors = b.get(1) as usize;
                }
            }
        }
        Ok(how)
    }

    /// One macroblock parsed: whether it is an intra one, and its blocks
    /// with words.
    fn one(
        &mut self,
        b: &mut Bits<'_>,
        kind: Kind,
        how: &mut How,
        (col, mb, first): (usize, usize, bool),
        vectors: &mut Vectors,
        beside: Beside<'_>,
    ) -> Result<(bool, u8), Bad> {
        let eight = self.version == Version::Eight;
        let two = self.version == Version::Two;
        let mut intra = true;
        let pattern;
        if kind == Kind::I {
            if two {
                // (codes 1, 01, 001, 000 for the patterns 0, 3, 2, 1)
                let chroma = match b.peek(3) {
                    4.. => (0, 1),
                    2 | 3 => (3, 2),
                    1 => (2, 3),
                    _ => (1, 3),
                };
                b.skip(chroma.1);
                pattern = chroma.0;
            } else {
                let code = INTRA_BLOCKS.read(b);
                if code > 63 {
                    return Err(Bad);
                }
                pattern = self.blocks_coded(col, code as u8);
            }
        } else {
            let skip = if eight {
                self.skipped[mb / 8] >> (mb % 8) & 1 != 0
            } else {
                how.skips && b.flag()
            };
            if skip {
                self.predicted();
                return Ok((false, 0));
            }
            if two {
                const TYPES: [(u32, u32); 8] = [
                    (1, 1),
                    (0, 2),
                    (3, 3),
                    (9, 5),
                    (5, 4),
                    (0x21, 7),
                    (0x20, 7),
                    (0x11, 6),
                ];
                let next = b.peek(7);
                let found = TYPES.iter().position(|t| next >> (7 - t.1) == t.0);
                let code = found.ok_or(Bad)?;
                b.skip(TYPES[code].1);
                (intra, pattern) = (code > 3, code as u8 & 3);
            } else {
                let code = BLOCKS[how.blocks].read(b);
                (intra, pattern) = (code & 0x40 == 0, code as u8 & 0x3F);
            }
        }
        if two {
            return self.one_two(b, how, (intra, pattern), (col, first), vectors);
        }
        if intra {
            let predicted = b.flag();
            let pixels = if how.beside {
                // Luma's direction and color's, two of 0, 10, 110 and 111.
                let ways = match b.peek(3) {
                    ..4 => 0,
                    4 | 5 => 1,
                    n => n - 4,
                };
                b.skip([1, 2, 3, 3][ways as usize]);
                Some((ways, beside))
            } else {
                None
            };
            self.books(b, how, pattern);
            self.intra(b, how, col, pattern, predicted, pixels)?;
            return Ok((true, 0x3F));
        }
        if eight {
            return self.one_eight(b, how, pattern, (col, first), vectors);
        }
        self.books(b, how, pattern);
        let v = self.vector(b, how, self.near(col, first));
        *vectors = Vectors::new([v; 4], false);
        self.coded_vector = v;
        for n in 0..6 {
            if pattern >> (5 - n) & 1 != 0 {
                self.inter(b, how)?;
            }
        }
        self.predicted();
        Ok((false, pattern))
    }

    /// The books of a macroblock that says its own.
    fn books(&self, b: &mut Bits<'_>, how: &mut How, pattern: u8) {
        if how.by_block && pattern != 0 {
            how.luma = three(b);
            how.chroma = how.luma;
        }
    }

    /// Which of an I picture's luma blocks are coded, from which of those
    /// about it are.
    fn blocks_coded(&mut self, col: usize, code: u8) -> u8 {
        let bit = |set: u8, n: u8| set >> n & 1;
        let (above, left, corner) = (self.coded[col], self.was, self.corner_coded);
        let guess = |a: u8, b: u8, c: u8| if b == c { a } else { c };
        // (bit n: block n)
        let mut made = 0;
        let near = |n: u8, made: u8| match n {
            0 => (bit(left, 1), bit(corner, 3), bit(above, 2)),
            1 => (bit(made, 0), bit(above, 2), bit(above, 3)),
            2 => (bit(left, 3), bit(left, 1), bit(made, 0)),
            _ => (bit(made, 2), bit(made, 0), bit(made, 1)),
        };
        let mut pattern = code & 3;
        for n in 0..4 {
            let (a, b, c) = near(n, made);
            let on = code >> (5 - n) & 1 ^ guess(a, b, c);
            made |= on << n;
            pattern |= on << (5 - n);
        }
        (self.corner_coded, self.coded[col], self.was) = (above, made, made);
        pattern
    }

    /// The vectors about a macroblock: before it, above, above to the right.
    fn near(&self, col: usize, first: bool) -> Mv {
        let (a, b, c) = (self.before, self.above[col], self.above[col + 1]);
        if first {
            return a;
        }
        Mv {
            x: middle(a.x, b.x, c.x),
            y: middle(a.y, b.y, c.y),
        }
    }

    /// A vector: `near` and what is coded on it.
    fn vector(&self, b: &mut Bits<'_>, how: &How, near: Mv) -> Mv {
        let code = VECTORS[how.vectors].read(b);
        let code = if code == 0 { b.get(12) } else { code };
        let of = |near: i16, by: u32| turned(near + (by & 63) as i16 - 32);
        Mv {
            x: of(near.x, code >> 6),
            y: of(near.y, code),
        }
    }

    /// Version 2's macroblock after its type.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn one_two(
        &mut self,
        b: &mut Bits<'_>,
        how: &mut How,
        (intra, chroma): (bool, u8),
        (col, first): (usize, bool),
        vectors: &mut Vectors,
    ) -> Result<(bool, u8), Bad> {
        let predicted = intra && b.flag();
        let (luma, len) = old::pattern(b.peek(6));
        if len == 0 {
            return Err(Bad);
        }
        b.skip(len);
        let mut pattern = luma << 2 | chroma;
        if intra {
            self.intra(b, how, col, pattern, predicted, None)?;
            return Ok((true, 0x3F));
        }
        if pattern & 3 != 3 {
            pattern ^= 0x3C;
        }
        let near = self.near(col, first);
        let mut one = |near: i16| {
            let (size, len) = old::vector(b.peek(12)).ok_or(Bad)?;
            b.skip(len);
            if size == 0 {
                return Ok(near);
            }
            let by = size as i16;
            Ok(turned(near + if b.flag() { -by } else { by }))
        };
        let v = Mv {
            x: one(near.x)?,
            y: one(near.y)?,
        };
        *vectors = Vectors::new([v; 4], false);
        self.coded_vector = v;
        for n in 0..6 {
            if pattern >> (5 - n) & 1 != 0 {
                self.inter(b, how)?;
            }
        }
        self.predicted();
        Ok((false, pattern))
    }

    /// An intra macroblock's six blocks.
    fn intra(
        &mut self,
        b: &mut Bits<'_>,
        how: &mut How,
        col: usize,
        pattern: u8,
        predicted: bool,
        pixels: Option<(u32, Beside<'_>)>,
    ) -> Result<(), Bad> {
        // (this one's blocks take the last one's places as they come)
        let (was, corner) = (self.left, self.corner);
        for n in 0..6 {
            let (floor, now) = (&self.floor[col], &self.left);
            // The blocks before it, above it, and before that.
            let (a, c, over) = match n {
                0 => (&was[1], (floor.dc[0], &floor.row[0]), corner[1]),
                1 => (&now[0], (floor.dc[1], &floor.row[1]), floor.dc[0]),
                2 => (&was[3], (now[0].dc, &now[0].row), was[1].dc),
                3 => (&now[2], (now[1].dc, &now[1].row), now[0].dc),
                _ => (&was[n], (floor.dc[n - 2], &floor.row[n - 2]), corner[n - 2]),
            };
            let (across, down) = (over.abs_diff(a.dc), over.abs_diff(c.0));
            let top = across < down || self.version < Version::Seven && across == down;
            let scale = self.scales[usize::from(n > 3)];
            let (mut top, mut dc) = (top, if top { c.0 } else { a.dc });
            if let Some((ways, beside)) = pixels {
                // The first luma block and the colors by the mean of the
                // pixels there; two of the others always one way.
                match n {
                    1 => (top, dc) = (false, a.dc),
                    2 => (top, dc) = (true, c.0),
                    3 => {}
                    _ => {
                        top = ways >> u32::from(n > 3) & 1 != 0;
                        // (a whole pixel first: Windows' own way)
                        dc = (((beside(n, top) >> 6) * 8 + scale / 2) / scale) as i16;
                    }
                }
            }
            let mut edge = Edge::none(dc);
            if predicted && top {
                edge.row = *c.1;
            } else if predicted {
                edge.col = a.col;
            }
            let first = i32::from(edge.dc) + self.first(b, how, n > 3)?;
            if pixels.is_none() && !(0..=2047 + 2 * scale).contains(&(first * scale)) {
                return Err(Bad);
            }
            edge.dc = first as i16;
            self.put(0, (first * scale).clamp(0, 2047));
            if pattern >> (5 - n) & 1 != 0 {
                let scan = match (predicted, top) {
                    _ if self.version >= Version::Seven => {
                        &SCANS[if predicted { 3 - usize::from(top) } else { 1 }]
                    }
                    (false, _) => &ZIGZAGS[0],
                    (true, true) => &ZIGZAGS[1],
                    (true, false) => &ZIGZAGS[2],
                };
                let book = if n < 4 { how.luma } else { 3 + how.chroma };
                let steep = usize::from(self.version >= Version::Seven);
                for k in 0..self.runs(b, how, (book, 1, steep))? {
                    let (i, level) = self.list[k];
                    let place = usize::from(scan[usize::from(i)]);
                    // The first row and column are the next blocks' too; the
                    // predicted one of them is summed before it goes.
                    if place < 8 {
                        let sum = &mut edge.row[place - 1];
                        *sum = sum.wrapping_add(level);
                        if predicted && top {
                            continue;
                        }
                    } else if place % 8 == 0 {
                        let sum = &mut edge.col[place / 8 - 1];
                        *sum = sum.wrapping_add(level);
                        if predicted && !top {
                            continue;
                        }
                    }
                    self.put(place as u32, full(level.into(), how.q));
                }
            }
            if predicted {
                let (line, step) = if top { (&edge.row, 1) } else { (&edge.col, 8) };
                for (k, &level) in (1..).zip(line) {
                    if level != 0 {
                        self.put(k * step, full(level.into(), how.q));
                    }
                }
            }
            self.left[n] = edge;
            self.words[self.count - 1] |= 1;
        }
        Ok(())
    }

    /// A first coefficient's difference from its prediction.
    fn first(&self, b: &mut Bits<'_>, how: &How, chroma: bool) -> Result<i32, Bad> {
        if self.version == Version::Two {
            // MPEG-4's codes with every bit the other way.
            let (size, len) = old::first(chroma, !b.peek(12) & 0xFFF).ok_or(Bad)?;
            b.skip(len);
            if size == 0 {
                return Ok(0);
            }
            let v = b.get(size) as i32;
            if size > 8 {
                b.skip(1);
            }
            return Ok(if v >> (size - 1) != 0 {
                v
            } else {
                v + 1 - (1 << size)
            });
        }
        let (book, mean) = DC[2 * how.dc + usize::from(chroma)];
        let level = match mean[book.next(b)] {
            0 => return Ok(0),
            119 => b.get(8) as i32,
            127 => return Err(Bad),
            n => n.into(),
        };
        Ok(if b.flag() { -level } else { level })
    }

    /// A coefficient's word.
    #[inline]
    fn put(&mut self, place: u32, value: i32) {
        // (a block has at most 64: no room is ever short)
        if let Some(w) = self.words.get_mut(self.count) {
            *w = word(place, value.clamp(-2048, 2047), false);
            self.count += 1;
        }
    }

    /// A block's places in the scan, from `at` on, and levels, into the list:
    /// how many. `steep`: what the second escape adds.
    #[inline(never)]
    fn runs(
        &mut self,
        b: &mut Bits<'_>,
        how: &mut How,
        (book, mut at, steep): (usize, usize, usize),
    ) -> Result<usize, Bad> {
        let (codes, most_run, most_level) = RUNS[book];
        let parts = |w: u32| ((w >> 11) as usize, (w >> 5 & 63) as usize, (w & 31) as i32);
        let mut n = 0;
        loop {
            let (mut last, mut run, mut level) = parts(codes.read(b));
            let mut signed = false;
            if level == 0 {
                if last != 0 {
                    return Err(Bad);
                }
                if b.flag() {
                    // The level is above those that have codes...
                    (last, run, level) = parts(codes.read(b));
                    level += i32::from(most_level[last * 64 + run]);
                } else if b.flag() {
                    // ... or the run is...
                    (last, run, level) = parts(codes.read(b));
                    run += usize::from(most_run[last * 32 + level as usize]) + steep;
                } else {
                    // ... or both are said outright.
                    signed = true;
                    last = b.get(1) as usize;
                    if self.version < Version::Seven {
                        run = b.get(6) as usize;
                        level = i32::from(b.get(8) as u8 as i8);
                    } else {
                        if how.level == 0 {
                            sizes(b, how);
                        }
                        run = b.get(how.run) as usize;
                        let below = b.flag();
                        level = b.get(how.level) as i32;
                        level = if below { -level } else { level };
                    }
                }
                if level == 0 && !signed {
                    return Err(Bad);
                }
            }
            if !signed && b.flag() {
                level = -level;
            }
            at += run;
            if at < 63 || last != 0 && at == 63 {
                self.list[n] = (at as u8, level as i16);
                n += 1;
            }
            at += 1;
            if last != 0 || at > 63 {
                return if b.over() { Err(Bad) } else { Ok(n) };
            }
        }
    }

    /// A predicted block's words, whole.
    fn inter(&mut self, b: &mut Bits<'_>, how: &mut How) -> Result<(), Bad> {
        let scan = if self.version >= Version::Seven {
            &SCANS[0]
        } else {
            &ZIGZAGS[0]
        };
        let from = self.count;
        let steep = usize::from(self.version != Version::Two);
        for k in 0..self.runs(b, how, (3 + how.luma, 0, steep))? {
            let (i, level) = self.list[k];
            self.put(scan[usize::from(i)].into(), full(level.into(), how.q));
        }
        self.ended(from);
        Ok(())
    }

    /// The words since `from` are a block's: at least one, the last marked.
    fn ended(&mut self, from: usize) {
        if self.count == from {
            self.put(0, 0);
        }
        self.words[self.count - 1] |= 1;
    }

    // ------------------------------------------------ Windows Media Video 8

    /// The rest of a WMV2 picture's head.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn head_eight(&mut self, b: &mut Bits<'_>, intra: bool, mut how: How) -> Result<How, Bad> {
        if intra {
            if self.tools.other_intra && b.flag() {
                // A picture coded another way altogether ("J").
                return Err(Bad);
            }
        } else {
            self.left_out(b)?;
            let (step, by) = (usize::from(how.q > 10) + usize::from(how.q > 20), three(b));
            how.blocks = (step + [0, 2, 1][by]) % 3;
            how.fine = self.tools.fine && b.flag();
            if self.tools.halves {
                how.own_shape = !b.flag();
                if !how.own_shape {
                    how.shape = three(b);
                }
            }
        }
        how.by_block = self.tools.by_block && b.flag();
        if !how.by_block {
            how.chroma = three(b);
            how.luma = if intra { three(b) } else { how.chroma };
        }
        how.dc = b.get(1) as usize;
        if !intra {
            how.vectors = b.get(1) as usize;
        }
        Ok(how)
    }

    /// The table of macroblocks not coded.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn left_out(&mut self, b: &mut Bits<'_>) -> Result<(), Bad> {
        self.skipped.fill(0);
        let (cols, rows) = self.blocks();
        let kind = b.get(2);
        let (lines, long) = match kind {
            0 => return Ok(()),
            3 => (cols, rows),
            _ => (rows, cols),
        };
        for line in 0..lines {
            let all = kind != 1 && b.flag();
            for k in 0..long {
                if all || b.flag() {
                    let mb = if kind == 3 {
                        k * cols + line
                    } else {
                        line * cols + k
                    };
                    self.skipped[mb / 8] |= 1 << (mb % 8);
                }
            }
            if b.over() {
                return Err(Bad);
            }
        }
        Ok(())
    }

    /// A WMV2 macroblock predicted from the picture before.
    fn one_eight(
        &mut self,
        b: &mut Bits<'_>,
        how: &mut How,
        pattern: u8,
        (col, first): (usize, bool),
        vectors: &mut Vectors,
    ) -> Result<(bool, u8), Bad> {
        let (a, c) = (self.before, self.above[col]);
        let apart = a.x.abs_diff(c.x).max(a.y.abs_diff(c.y)) >= 8;
        let near = if col > 0 && !first && !how.fine && self.tools.choice && apart {
            if b.flag() { c } else { a }
        } else {
            self.near(col, first)
        };
        let mut own = false;
        if pattern != 0 {
            self.books(b, how, pattern);
            if how.own_shape {
                own = b.flag();
                if !own {
                    how.shape = three(b);
                }
            }
        }
        let v = self.vector(b, how, near);
        *vectors = Vectors::new([v; 4], false);
        if how.fine {
            let quarter = (v.x | v.y) & 1 != 0 && b.flag();
            vectors.luma = [Mv {
                x: 2 * v.x + i16::from(quarter),
                y: 2 * v.y,
            }; 4];
            vectors.fine = true;
            // (any part of a pixel is a half here)
            let of = |v: i16| v >> 2 << 1 | i16::from(v & 3 != 0);
            vectors.chroma = Mv {
                x: of(v.x),
                y: of(v.y),
            };
        }
        for n in 0..6 {
            if pattern >> (5 - n) & 1 == 0 {
                continue;
            }
            if own {
                how.shape = three(b);
            }
            if how.shape == 0 {
                self.inter(b, how)?;
            } else {
                self.halves(b, how)?;
            }
        }
        self.predicted();
        // (the vector the next ones are predicted from is the coded one)
        self.coded_vector = v;
        Ok((false, pattern))
    }

    /// A block in two halves, 8 x 4 or 4 x 8, as one whole one's waves.
    fn halves(&mut self, b: &mut Bits<'_>, how: &mut How) -> Result<(), Bad> {
        let upright = how.shape == 1;
        let scan = &HALVES[how.shape - 1];
        let which = [2, 3, 1][three(b)];
        let from = self.count;
        if self.tools.smooth {
            // The CPU's own: as they are, the second's beside the first's.
            for half in 0..2 {
                if which >> half & 1 == 0 {
                    continue;
                }
                for k in 0..self.runs(b, how, (3 + how.luma, 0, 1))? {
                    let (i, level) = self.list[k];
                    let Some(&place) = scan.get(usize::from(i)) else {
                        break;
                    };
                    let place = u32::from(place) + half * if upright { 32 } else { 4 };
                    self.put(place, full(level.into(), how.q));
                }
            }
            self.ended(from);
            self.words[self.count - 1] |= (how.shape as u32) << 8;
            return Ok(());
        }
        let mut sums = [0i32; 64];
        for (half, waves) in HALF.iter().enumerate() {
            if which >> half & 1 == 0 {
                continue;
            }
            let n = self.runs(b, how, (3 + how.luma, 0, 1))?;
            for &(i, level) in &self.list[..n] {
                let Some(&place) = scan.get(usize::from(i)) else {
                    break;
                };
                let (row, col) = (usize::from(place / 8), usize::from(place % 8));
                let value = full(level.into(), how.q);
                let (wave, at, step) = if upright {
                    (row, col, 8)
                } else {
                    (col, 8 * row, 1)
                };
                for (k, &w) in waves[wave].iter().enumerate() {
                    sums[at + k * step] += value * i32::from(w);
                }
            }
        }
        for (place, &s) in (0..).zip(&sums) {
            let value = (s + (1 << 13)) >> 14;
            if value != 0 {
                self.put(place, value);
            }
        }
        self.ended(from);
        Ok(())
    }
}

/// A level times its step, half a step further out.
#[inline]
fn full(level: i32, q: i32) -> i32 {
    let half = (q - 1) | 1;
    2 * q * level + if level > 0 { half } else { -half }
}

/// A vector's part, kept in range the family's own way.
fn turned(v: i16) -> i16 {
    match v {
        ..=-64 => v + 64,
        64.. => v - 64,
        _ => v,
    }
}

/// The sizes of the third escape's numbers, said once a picture.
fn sizes(b: &mut Bits<'_>, how: &mut How) {
    how.level = if how.q < 8 {
        match b.get(3) {
            0 => 8 + b.get(1),
            n => n,
        }
    } else {
        let mut n = 2;
        while n < 8 && !b.flag() {
            n += 1;
        }
        n
    };
    how.run = 3 + b.get(2);
}
