//! MPEG-4 Part 2 video, the CPU's half: a stream parsed into macroblocks
//! whose transform and prediction somebody else does (ADR-0025: the
//! 2700G's decoder, which takes exactly these two).
//!
//! **What other decoders do.** FFmpeg and Xvid parse a macroblock, run its
//! transform and prediction, and come back for the next; Windows Mobile
//! had no MPEG-4 on this chip at all. **Here** the parser's output *is*
//! the chip's input: a coefficient leaves the bit reader already scaled
//! and packed as the word the chip takes ([`word`]), so nothing is stored,
//! zeroed, scanned or copied between the two; an inter block never touches
//! a 64-entry array. The code tables take 2.2 KB of cache, not 16.
//!
//! **Taken:** Simple and Advanced Simple profile, progressive: I, P and B
//! pictures, one and four vectors, both quantisers and their matrices,
//! resync markers. **Refused, by name** ([`Refused`]): what the chip's
//! prediction can't give exactly (quarter-pixel vectors, global motion),
//! interlaced, data partitioning, shapes.
//!
//! **Security.** A stream is untrusted: every length, place, vector and
//! macroblock number is checked, a damaged picture is finished with the
//! last one's macroblocks ([`Report::concealed`]), and nothing here can
//! panic or loop on any input (fuzzed in the tests).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

pub mod bits;
pub mod rows;
pub mod short;
mod tables;
#[cfg(test)]
mod tests;

/// Code books the family's other formats took over as they are: a coded
/// luma pattern's by the next 6 bits, vectors' and first coefficients'.
pub mod old {
    use crate::tables;

    /// The luma pattern by the next 6 bits: it, then its code's length (0:
    /// no code).
    #[must_use]
    pub fn pattern(next: u32) -> (u8, u32) {
        let e = tables::CBPY[next as usize & 63];
        ((e >> 8) as u8, u32::from(e & 0xFF))
    }
    /// A vector difference's size and its code's length, from 12 bits.
    #[must_use]
    pub fn vector(next: u32) -> Option<(u32, u32)> {
        tables::mvd(next)
    }
    /// A first coefficient's size and its code's length, from 12 bits.
    #[must_use]
    pub fn first(chroma: bool, next: u32) -> Option<(u32, u32)> {
        tables::dc_size(chroma, next)
    }
}

use bits::{Bits, Header};
use short::Short;
pub use tables::SCANS;
use tables::{CBPY, INTER_LOOKUP, INTRA_LOOKUP, Lookup, MCBPC_INTRA, dc_size, mcbpc_inter, mvd};

/// The widest picture, in macroblocks (720 pixels).
pub const MOST_COLS: usize = 45;
/// The most macroblocks a picture may have (720 x 576).
pub const MOST_MBS: usize = MOST_COLS * 36;

/// A vector or offset in half pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mv {
    /// Across.
    pub x: i16,
    /// Down.
    pub y: i16,
}

/// A macroblock's vectors on one reference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vectors {
    /// The four 8 x 8 blocks' (all the same with one vector).
    pub luma: [Mv; 4],
    /// Whether they differ in kind: four predictions, not one.
    pub four: bool,
    /// Both chroma blocks', in half pixels of their plane.
    pub chroma: Mv,
    /// The luma ones are in quarter pixels and by the bicubic filter
    /// (Windows Media's), not in half ones.
    pub fine: bool,
}

impl Vectors {
    /// From the luma blocks' (all the same unless `four`).
    #[must_use]
    pub fn new(luma: [Mv; 4], four: bool) -> Self {
        let chroma = if four {
            // The sum's sixteenths, to the nearest half by the standard's
            // table.
            const NEAR: [i16; 16] = [0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2];
            let of = |get: fn(&Mv) -> i16| {
                let s: i32 = luma.iter().map(|m| i32::from(get(m))).sum();
                (s >> 3) as i16 + NEAR[(s & 15) as usize] - ((s >> 3 & 1) as i16)
            };
            Mv {
                x: of(|m| m.x),
                y: of(|m| m.y),
            }
        } else {
            let of = |v: i16| v >> 1 | v & 1;
            Mv {
                x: of(luma[0].x),
                y: of(luma[0].y),
            }
        };
        Self {
            luma,
            four,
            chroma,
            fine: false,
        }
    }
}

/// What a macroblock is built on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prediction<'a> {
    /// Nothing: its six blocks are all in the words.
    Intra,
    /// The past reference.
    Past(&'a Vectors),
    /// The future one (B pictures).
    Future(&'a Vectors),
    /// The mean of both, rounded up.
    Both(&'a Vectors, &'a Vectors),
}

/// One macroblock, ready for the chip.
#[derive(Clone, Copy, Debug)]
pub struct Macroblock<'a> {
    /// Its column, in macroblocks.
    pub col: u32,
    /// Its row.
    pub row: u32,
    /// What it is built on.
    pub prediction: Prediction<'a>,
    /// The blocks that have words: bit 5 the first luma block, down to
    /// bit 0 the second chroma one. All six for an intra macroblock.
    pub coded: u8,
    /// Those blocks' coefficients in turn ([`word`]).
    pub words: &'a [u32],
}

/// One scaled coefficient: its raster place in the block and its value;
/// `last` ends the block. This is the 2700G's own coefficient word (with
/// its scan set to rows), so words go to it as they are.
#[must_use]
pub const fn word(place: u32, value: i32, last: bool) -> u32 {
    (value as u32) << 16 | place << 1 | last as u32
}

/// Who takes the macroblocks.
pub trait Sink {
    /// Why it couldn't.
    type Error;
    /// Takes one; they come in raster order, each once.
    fn macroblock(&mut self, mb: &Macroblock<'_>) -> Result<(), Self::Error>;

    /// The sum of the 8 x 8 finished pixels of `plane` from `x`, `y` on: for
    /// the one format that predicts from them, asked only of a sink that has
    /// them.
    fn sum(&self, _plane: usize, _x: usize, _y: usize) -> u32 {
        0
    }
}

/// A picture's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// From nothing before it.
    I,
    /// From the anchor before it.
    P,
    /// Between two anchors; nothing depends on it.
    B,
}

/// A picture found in the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vop {
    /// Its kind.
    pub kind: Kind,
    /// False: a placeholder, the picture before it shown again.
    pub coded: bool,
    /// Nothing is built on it: the picture after it takes the one before.
    pub spare: bool,
    /// Its time in the stream's ticks ([`Vol::ticks`]).
    pub time: i64,
    /// The prediction's half-pixel means round down (P pictures).
    pub round_down: bool,
    quant: u8,
    dc_threshold: u8,
    codes: [u8; 2],
    /// B: ticks from the past anchor to it, and between the anchors.
    between: (i32, i32),
    /// Bits into the data where its macroblocks start.
    at: usize,
    /// Large levels are written Flash's way.
    long: bool,
}

/// The stream's own description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vol {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
    /// Ticks in a second.
    pub ticks: u16,
    /// A pixel's width and height as a ratio.
    pub pixel: (u8, u8),
    mpeg_quant: bool,
    intra: [u8; 64],
    inter: [u8; 64],
    resync: bool,
    short: Short,
}

impl Vol {
    /// Macroblocks across and down.
    #[must_use]
    pub const fn size(&self) -> (usize, usize) {
        (
            (self.width as usize).div_ceil(16),
            (self.height as usize).div_ceil(16),
        )
    }
}

/// A tool this decoder refuses, for the player's own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Larger than [`MOST_MBS`] or [`MOST_COLS`], or of no size.
    Size,
    /// Interlaced.
    Interlaced,
    /// Quarter-pixel vectors: MPEG-4's filter for them isn't the chip's.
    QuarterPixel,
    /// Global motion or sprites.
    GlobalMotion,
    /// Data partitioning.
    Partitioned,
    /// Anything else (shapes, scalability, more than 8 bits).
    Other,
}

/// Why a picture could not be found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A header makes no sense or ends early.
    Header,
    /// A picture before any description of the stream.
    NoVol,
    /// See [`Refused`].
    Refused(Refused),
}

/// How a picture's macroblocks went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Macroblocks copied from the past reference for want of good data.
    pub concealed: u32,
    /// Coefficient words handed on.
    pub words: u32,
}

/// The stream is damaged here.
struct Bad;

/// What intra prediction needs of a macroblock: its blocks' first
/// coefficients (scaled), the two lower luma and the chroma blocks' first
/// rows, the two right luma and the chroma blocks' first columns (levels,
/// not scaled).
#[derive(Clone, Copy)]
struct Edge {
    /// [`Decoder::stamp`] when an intra macroblock wrote it.
    stamp: u32,
    quant: i32,
    dc: [i16; 6],
    rows: [[i16; 7]; 6],
    cols: [[i16; 7]; 6],
}

const NO_EDGE: Edge = Edge {
    stamp: 0,
    quant: 0,
    dc: [0; 6],
    rows: [[0; 7]; 6],
    cols: [[0; 7]; 6],
};

/// How the last anchor's macroblock was made (a B picture asks).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Made {
    Skipped,
    Intra,
    One,
    Four,
}

const MOST_WORDS: usize = 6 * 65;

/// The decoder. About 60 KB; it holds no picture.
pub struct Decoder {
    vol: Option<Vol>,
    version: u8,
    // The clock, in ticks and whole seconds, as the standard counts it.
    seconds: i64,
    seconds_before: i64,
    anchor: i64,
    apart: i64,
    pictures: u32,
    // The picture under way.
    first: usize,
    edges: [[Edge; MOST_COLS]; 2],
    vectors: [[Mv; 4]; MOST_MBS],
    made: [Made; MOST_MBS],
    words: [u32; MOST_WORDS],
    count: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

/// `a / b` to the nearest, halves away from 0 (the standard's `//`).
fn divide(a: i32, b: i32) -> i32 {
    let half = b >> 1;
    if a >= 0 {
        (a + half) / b
    } else {
        -((-a + half) / b)
    }
}

const fn dc_scale(luma: bool, q: i32) -> i32 {
    match (luma, q) {
        (_, ..=4) => 8,
        (true, 5..=8) => 2 * q,
        (true, 9..=24) => q + 8,
        (true, _) => 2 * q - 16,
        (false, 5..=24) => (q + 13) / 2,
        (false, _) => q - 6,
    }
}

fn median(a: i16, b: i16, c: i16) -> i16 {
    a.max(b).min(a.min(b).max(c))
}

/// One coded coefficient: (run, level with its sign, last).
#[inline(always)]
fn coefficient(b: &mut Bits, t: &Lookup, short: Option<bool>) -> Result<(u32, i32, bool), Bad> {
    #[inline(always)]
    fn plain(b: &mut Bits, t: &Lookup) -> Result<u32, Bad> {
        let next = b.peek(12);
        let mut e = t.short[(next >> 4) as usize & 0xFF];
        if e == 0 {
            e = *t.long.get(next as usize).ok_or(Bad)?;
            if e == 0 {
                return Err(Bad);
            }
        }
        b.skip(u32::from(e & 15));
        Ok(e.into())
    }
    let parts = |e: u32| (e >> 5 & 63, (e >> 11) as i32, e >> 4 & 1 != 0);
    let signed = |b: &mut Bits, v: i32| if b.flag() { -v } else { v };
    let e = plain(b, t)?;
    if e >> 11 != 0 {
        let (run, level, last) = parts(e);
        return Ok((run, signed(b, level), last));
    }
    if let Some(long) = short {
        // In full at once: last, run, 8 bits of level (Flash: 7 or 11).
        let size = match long {
            false => 8,
            true if b.flag() => 11,
            true => 7,
        };
        let v = b.get(7 + size);
        let level = (v << (32 - size)) as i32 >> (32 - size);
        if level == 0 {
            return Err(Bad);
        }
        return Ok((v >> size & 63, level, v >> (size + 6) != 0));
    }
    if !b.flag() {
        let (run, level, last) = parts(plain(b, t)?);
        if level == 0 {
            return Err(Bad);
        }
        let more = t.most_level[usize::from(last)][run as usize];
        return Ok((run, signed(b, level + i32::from(more)), last));
    }
    if !b.flag() {
        let (run, level, last) = parts(plain(b, t)?);
        if level == 0 {
            return Err(Bad);
        }
        let more = t.most_run[usize::from(last)][level as usize];
        return Ok((run + u32::from(more) + 1, signed(b, level), last));
    }
    // In full: last, run, a marker, 12 bits of level, a marker.
    let v = b.get(21);
    let level = (v << 19) as i32 >> 20;
    if v & 1 == 0 || v >> 13 & 1 == 0 || level == 0 {
        return Err(Bad);
    }
    Ok((v >> 14 & 63, level, v >> 20 != 0))
}

/// The scaled value of a level (not an intra first one).
#[inline(always)]
fn scaled(level: i32, q: i32, matrix: Option<(&[u8; 64], bool)>, place: usize) -> i32 {
    let v = match matrix {
        None => {
            let m = q * (2 * level.abs() + 1) - (q & 1 ^ 1);
            if level < 0 { -m } else { m }
        }
        Some((m, intra)) => {
            let w = i32::from(m[place]) * q;
            if intra {
                level * w / 8
            } else {
                (2 * level + level.signum()) * w / 16
            }
        }
    };
    v.clamp(-2048, 2047)
}

/// A picture's own numbers while it is parsed.
struct Pass<'a> {
    b: Bits<'a>,
    vop: Vop,
    vol: Vol,
    cols: usize,
    mbs: usize,
    q: i32,
    /// The two vector predictors of a B picture.
    last: [Mv; 2],
}

impl Decoder {
    /// Nothing seen yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            vol: None,
            version: 1,
            seconds: 0,
            seconds_before: 0,
            anchor: 0,
            apart: 0,
            pictures: 0,
            first: 0,
            edges: [[NO_EDGE; MOST_COLS]; 2],
            vectors: [[Mv { x: 0, y: 0 }; 4]; MOST_MBS],
            made: [Made::Intra; MOST_MBS],
            words: [0; MOST_WORDS],
            count: 0,
        }
    }

    /// [`Self::new`] made straight into `slot`: made whole and moved, it
    /// took 45 KB of a 16 KB stack.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Decoder {
            vol: None,
            version: 1,
            seconds: 0,
            seconds_before: 0,
            anchor: 0,
            apart: 0,
            pictures: 0,
            first: 0,
            edges: @with |rows| {
                for row in rp_hal_mem::uninit_elems(rows) {
                    for e in rp_hal_mem::uninit_elems(row) {
                        e.write(NO_EDGE);
                    }
                }
            },
            vectors: @each [Mv { x: 0, y: 0 }; 4],
            made: @each Made::Intra,
            words: @each 0,
            count: 0,
        })
    }

    /// As [`Self::new`], in place: a film's end, with no copy of 60 KB of
    /// starting state kept in the image (or on the stack) for it.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn clear(&mut self) {
        self.vol = None;
        self.version = 1;
        (self.seconds, self.seconds_before) = (0, 0);
        (self.anchor, self.apart, self.pictures) = (0, 0, 0);
        (self.first, self.count) = (0, 0);
        for row in &mut self.edges {
            row.fill(NO_EDGE);
        }
        self.vectors.fill([Mv { x: 0, y: 0 }; 4]);
        self.made.fill(Made::Intra);
        self.words.fill(0);
    }

    /// The stream's description, once one was read.
    #[must_use]
    pub const fn vol(&self) -> Option<&Vol> {
        self.vol.as_ref()
    }

    /// Whether `data` is a key picture of a film of a plain format; None:
    /// the film is of none.
    #[must_use]
    pub fn plain_key(&self, data: &[u8]) -> Option<bool> {
        let vol = self.vol.filter(|v| v.short != Short::No)?;
        let known = ((vol.width, vol.height), vol.ticks > 1);
        let head = vol.short.head(data, Some(known));
        Some(head.is_ok_and(|h| h.kind == Kind::I))
    }

    /// Ready for a film of one of the plain formats, `size` pixels large.
    ///
    /// # Errors
    /// It is too large.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn short(&mut self, short: Short, (width, height): (u16, u16)) -> Result<(), Error> {
        let vol = Vol {
            width,
            height,
            ticks: 1,
            pixel: (1, 1),
            mpeg_quant: false,
            intra: [0; 64],
            inter: [0; 64],
            resync: short == Short::Plain,
            short,
        };
        let (cols, rows) = vol.size();
        if cols == 0 || rows == 0 || cols > MOST_COLS || cols * rows > MOST_MBS {
            return Err(Error::Refused(Refused::Size));
        }
        self.vol = Some(vol);
        Ok(())
    }

    /// The next picture in `data` from byte `*from` on, descriptions read
    /// on the way; `*from` moves past its start, so a second call finds a
    /// second picture (DivX packs two in one frame). `None`: no more.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn find(&mut self, data: &[u8], from: &mut usize) -> Result<Option<Vop>, Error> {
        if let Some(vol) = self.vol.filter(|v| v.short != Short::No) {
            if *from > 0 || data.is_empty() {
                return Ok(None);
            }
            *from = data.len();
            let size = (vol.width, vol.height);
            let head = vol.short.head(data, Some((size, vol.ticks > 1)))?;
            if head.size != size {
                self.short(vol.short, head.size)?;
            }
            // (a plain film's ticks say only whose clock it goes by)
            if let Some(vol) = &mut self.vol {
                vol.ticks = 1 + u16::from(head.clock);
            }
            return Ok(Some(Vop {
                kind: head.kind,
                coded: true,
                spare: head.spare,
                time: 0,
                round_down: head.round_down,
                quant: head.quant,
                dc_threshold: 0,
                codes: [1; 2],
                between: (0, 0),
                at: head.at,
                long: head.long,
            }));
        }
        while let Some(at) = data
            .get(*from..)
            .and_then(|d| d.windows(3).position(|w| w == [0, 0, 1]))
        {
            let code_at = *from + at + 3;
            let Some(&code) = data.get(code_at) else {
                break;
            };
            *from = code_at + 1;
            match code {
                0x20..=0x2F => {
                    let vol = self.read_vol(&mut Header::new(&data[*from..]))?;
                    self.vol = Some(vol);
                }
                0xB5 => {
                    let mut b = Header::new(&data[*from..]);
                    if b.flag() {
                        self.version = b.get(4) as u8;
                    }
                }
                // A group's own clock: the seconds later pictures count from.
                0xB3 => {
                    let mut b = Header::new(&data[*from..]);
                    let (h, m) = (b.get(5), b.get(6));
                    b.skip(1);
                    self.seconds = i64::from(h * 3600 + m * 60 + b.get(6));
                }
                0xB6 => {
                    let mut b = Header::new(&data[*from..]);
                    let mut vop = self.read_vop(&mut b)?;
                    if b.over() {
                        return Err(Error::Header);
                    }
                    vop.at = *from * 8 + b.at();
                    return Ok(Some(vop));
                }
                _ => {}
            }
        }
        *from = data.len();
        Ok(None)
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn read_vol(&mut self, b: &mut Header) -> Result<Vol, Error> {
        let refuse = |what| Err(Error::Refused(what));
        b.skip(9);
        let version = if b.flag() {
            let v = b.get(4) as u8;
            b.skip(3);
            v
        } else {
            self.version
        };
        let pixel = match b.get(4) {
            2 => (12, 11),
            3 => (10, 11),
            4 => (16, 11),
            5 => (40, 33),
            15 => {
                let (w, h) = (b.get(8) as u8, b.get(8) as u8);
                if w == 0 || h == 0 { (1, 1) } else { (w, h) }
            }
            _ => (1, 1),
        };
        if b.flag() {
            if b.get(2) != 1 {
                return refuse(Refused::Other);
            }
            b.skip(1);
            if b.flag() {
                b.skip(32);
                b.skip(32);
                b.skip(15);
            }
        }
        if b.get(2) != 0 {
            return refuse(Refused::Other);
        }
        b.skip(1);
        let ticks = b.get(16) as u16;
        if ticks == 0 {
            return Err(Error::Header);
        }
        b.skip(1);
        if b.flag() {
            b.skip(tick_bits(ticks));
        }
        b.skip(1);
        let width = b.get(13) as u16;
        b.skip(1);
        let height = b.get(13) as u16;
        b.skip(1);
        if b.flag() {
            return refuse(Refused::Interlaced);
        }
        b.skip(1);
        if b.get(if version == 1 { 1 } else { 2 }) != 0 {
            return refuse(Refused::GlobalMotion);
        }
        if b.flag() {
            return refuse(Refused::Other);
        }
        let mpeg_quant = b.flag();
        let (mut intra, mut inter) = (tables::INTRA_MATRIX, tables::INTER_MATRIX);
        if mpeg_quant {
            for m in [&mut intra, &mut inter] {
                if b.flag() {
                    let mut last = 0;
                    let mut k = 0;
                    while k < 64 {
                        let v = b.get(8) as u8;
                        if v == 0 {
                            break;
                        }
                        last = v;
                        m[usize::from(SCANS[0][k])] = v;
                        k += 1;
                    }
                    if last == 0 {
                        return Err(Error::Header);
                    }
                    for &at in &SCANS[0][k..] {
                        m[usize::from(at)] = last;
                    }
                }
            }
        }
        if version != 1 && b.flag() {
            return refuse(Refused::QuarterPixel);
        }
        // A complexity estimation header changes every picture's.
        if !b.flag() {
            return refuse(Refused::Other);
        }
        let resync = !b.flag();
        if b.flag() {
            return refuse(Refused::Partitioned);
        }
        if version != 1 && b.get(2) != 0 {
            return refuse(Refused::Other);
        }
        if b.flag() {
            return refuse(Refused::Other);
        }
        if b.over() {
            return Err(Error::Header);
        }
        let vol = Vol {
            width,
            height,
            ticks,
            pixel,
            mpeg_quant,
            intra,
            inter,
            resync,
            short: Short::No,
        };
        let (cols, rows) = vol.size();
        if cols == 0 || rows == 0 || cols > MOST_COLS || cols * rows > MOST_MBS {
            return refuse(Refused::Size);
        }
        Ok(vol)
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn read_vop(&mut self, b: &mut Header) -> Result<Vop, Error> {
        let vol = self.vol.ok_or(Error::NoVol)?;
        let kind = match b.get(2) {
            0 => Kind::I,
            1 => Kind::P,
            2 => Kind::B,
            _ => return Err(Error::Refused(Refused::GlobalMotion)),
        };
        let mut seconds = 0;
        while b.flag() {
            seconds += 1;
            if seconds > 3_600 {
                return Err(Error::Header);
            }
        }
        b.skip(1);
        let ticks = i64::from(vol.ticks);
        let part = i64::from(b.get(tick_bits(vol.ticks)));
        b.skip(1);
        let coded = b.flag();
        let time;
        let mut between = (0, 0);
        if kind == Kind::B {
            time = (self.seconds_before + seconds) * ticks + part;
            let past = self.apart - (self.anchor - time);
            if past > 0 && past < self.apart && self.apart < 0x1_0000 {
                between = (past as i32, self.apart as i32);
            }
        } else {
            self.seconds_before = self.seconds;
            self.seconds += seconds;
            time = self.seconds * ticks + part;
            if coded {
                self.apart = time - self.anchor;
                self.anchor = time;
            }
        }
        let mut vop = Vop {
            kind,
            coded,
            spare: false,
            time,
            round_down: false,
            quant: 1,
            dc_threshold: 0,
            codes: [1; 2],
            between,
            at: 0,
            long: false,
        };
        if !coded {
            return Ok(vop);
        }
        vop.round_down = kind == Kind::P && b.flag();
        vop.dc_threshold = b.get(3) as u8;
        vop.quant = b.get(5) as u8;
        if kind != Kind::I {
            vop.codes[0] = b.get(3) as u8;
        }
        if kind == Kind::B {
            vop.codes[1] = b.get(3) as u8;
        }
        if vop.quant == 0 || vop.codes.contains(&0) || (kind == Kind::B && between.0 == 0) {
            return Err(Error::Header);
        }
        Ok(vop)
    }

    /// Parses a coded picture's macroblocks out of the `data` it was found
    /// in, each to `sink`. Every macroblock of the picture is handed over
    /// exactly once, whatever the data.
    pub fn picture<S: Sink>(
        &mut self,
        data: &[u8],
        vop: &Vop,
        sink: &mut S,
    ) -> Result<Report, S::Error> {
        let mut report = Report::default();
        let Some(vol) = self.vol else {
            return Ok(report);
        };
        if !vop.coded {
            return Ok(report);
        }
        let (cols, rows) = vol.size();
        let start = (vop.at / 8).min(data.len());
        let mut p = Pass {
            b: Bits::new(&data[start..]),
            vop: *vop,
            vol,
            cols,
            mbs: cols * rows,
            q: vop.quant.into(),
            last: [Mv::default(); 2],
        };
        p.b.skip((vop.at % 8) as u32);
        self.pictures = self.pictures.wrapping_add(1) & 0xFFFF;
        self.first = 0;
        let mut mb = 0;
        while mb < p.mbs {
            if p.vop.kind == Kind::B && mb.is_multiple_of(cols) {
                p.last = [Mv::default(); 2];
            }
            // A packet starts here: its own number is believed only when
            // it is this macroblock's.
            let mut ok = true;
            if vol.resync && mb != 0 && p.at_resync() {
                let (here, q) = (p.b, p.q);
                let named = p.packet();
                ok = named == Some(mb);
                if p.vop.kind == Kind::B
                    && self.made[mb] == Made::Skipped
                    && named.is_some_and(|n| n > mb)
                {
                    // The packet before ended in macroblocks that have no
                    // bits, as the picture they lie in passed them over:
                    // this one's mark is met again after them.
                    (p.b, p.q, ok) = (here, q, true);
                } else {
                    self.first = mb;
                    p.last = [Mv::default(); 2];
                }
            }
            if ok && self.one(&mut p, mb, &mut report, sink)? {
                mb += 1;
                continue;
            }
            // Damaged: on to the next packet that names a later place, the
            // macroblocks between copied.
            let resume = if vol.resync { p.find_packet(mb) } else { None };
            let to = resume.unwrap_or(p.mbs);
            while mb < to {
                self.vectors[mb] = [Mv::default(); 4];
                if p.vop.kind != Kind::B {
                    self.made[mb] = Made::One;
                }
                sink.macroblock(&Macroblock {
                    col: (mb % cols) as u32,
                    row: (mb / cols) as u32,
                    prediction: Prediction::Past(&Vectors::default()),
                    coded: 0,
                    words: &[],
                })?;
                report.concealed += 1;
                mb += 1;
            }
            self.first = to;
            p.last = [Mv::default(); 2];
            // The packet's first macroblock is parsed here, past the
            // check above (its header is already taken).
            if mb < p.mbs && self.one(&mut p, mb, &mut report, sink)? {
                mb += 1;
            }
        }
        Ok(report)
    }

    /// One macroblock parsed and handed over; false if its data is bad.
    fn one<S: Sink>(
        &mut self,
        p: &mut Pass,
        mb: usize,
        report: &mut Report,
        sink: &mut S,
    ) -> Result<bool, S::Error> {
        self.count = 0;
        let (mut past, mut future) = (Vectors::default(), Vectors::default());
        let parsed = match p.vop.kind {
            Kind::I => self.intra_picture(p, mb),
            Kind::P => self.p_macroblock(p, mb, &mut past),
            Kind::B => self.b_macroblock(p, mb, &mut past, &mut future),
        };
        let Ok((on, coded)) = parsed else {
            return Ok(false);
        };
        if p.b.over() {
            return Ok(false);
        }
        report.words += self.count as u32;
        sink.macroblock(&Macroblock {
            col: (mb % p.cols) as u32,
            row: (mb / p.cols) as u32,
            prediction: match on {
                On::Nothing => Prediction::Intra,
                On::Past => Prediction::Past(&past),
                On::Future => Prediction::Future(&future),
                On::Both => Prediction::Both(&past, &future),
            },
            coded,
            words: &self.words[..self.count],
        })?;
        Ok(true)
    }

    fn stamp(&self, mb: usize) -> u32 {
        (self.pictures + 1) << 12 | mb as u32
    }

    fn intra_picture(&mut self, p: &mut Pass, mb: usize) -> Result<(On, u8), Bad> {
        let symbol = loop {
            let e = MCBPC_INTRA[p.b.peek(9) as usize & 0x1FF];
            if e == 0 || p.b.over() {
                return Err(Bad);
            }
            p.b.skip(u32::from(e & 0xFF));
            if e >> 8 != 8 {
                break e >> 8;
            }
        };
        self.intra(p, mb, symbol as u32 & 3, symbol >> 2 == 1)
    }

    /// An intra macroblock from its AC flag on.
    fn intra(&mut self, p: &mut Pass, mb: usize, chroma: u32, step: bool) -> Result<(On, u8), Bad> {
        self.vectors[mb] = [Mv::default(); 4];
        self.made[mb] = Made::Intra;
        if p.vol.short != Short::No {
            return self.plain_intra(p, chroma, step);
        }
        let predicted = p.b.flag();
        let coded = p.pattern()? << 2 | chroma;
        // The threshold is asked of the quantiser before this step.
        let dc_alone = p.q < [32, 13, 15, 17, 19, 21, 23, 0][usize::from(p.vop.dc_threshold & 7)];
        if step {
            p.step();
        }
        let (row, col) = (mb / p.cols, mb % p.cols);
        let stamp = self.stamp(mb);
        // Neighbours of the same packet, intra in this picture.
        let has = |e: &Edge, at: usize| e.stamp == stamp - (mb - at) as u32 && at >= self.first;
        let (above_row, this_row) = {
            let (a, b) = self.edges.split_at_mut(1);
            if row & 1 == 0 {
                (&b[0], &mut a[0])
            } else {
                (&a[0], &mut b[0])
            }
        };
        let left = (col > 0 && has(&this_row[col - 1], mb - 1)).then(|| this_row[col - 1]);
        let above = (row > 0 && has(&above_row[col], mb - p.cols)).then(|| &above_row[col]);
        let corner = (row > 0 && col > 0 && has(&above_row[col - 1], mb - p.cols - 1))
            .then(|| &above_row[col - 1]);
        let me = &mut this_row[col];
        me.stamp = 0;
        for n in 0..6 {
            // Where each neighbour's block is: (edge, block).
            let inside = |e: &Edge, k: usize| (e.dc[k], e.quant);
            let dc = |e: Option<&Edge>, k: usize| e.map_or(1024, |e| e.dc[k]);
            let (a, b, c) = match n {
                0 => (dc(left.as_ref(), 1), dc(corner, 3), dc(above, 2)),
                1 => (inside(me, 0).0, dc(above, 2), dc(above, 3)),
                2 => (dc(left.as_ref(), 3), dc(left.as_ref(), 1), inside(me, 0).0),
                3 => (me.dc[2], me.dc[0], me.dc[1]),
                _ => (dc(left.as_ref(), n), dc(corner, n), dc(above, n)),
            };
            let from_above =
                (i32::from(a) - i32::from(b)).abs() < (i32::from(b) - i32::from(c)).abs();
            let guess = i32::from(if from_above { c } else { a });
            let scale = dc_scale(n < 4, p.q);
            let mut levels = [0i16; 64];
            let mut set = 0u64;
            let mut place = 0;
            if dc_alone {
                let (size, len) = dc_size(n >= 4, p.b.peek(12)).ok_or(Bad)?;
                p.b.skip(len);
                if size != 0 {
                    let v = p.b.get(size) as i32;
                    let v = if v >> (size - 1) == 0 {
                        v - (1 << size) + 1
                    } else {
                        v
                    };
                    if size > 8 && !p.b.flag() {
                        return Err(Bad);
                    }
                    levels[0] = v as i16;
                }
                place = 1;
            }
            let scan = &SCANS[match (predicted, from_above) {
                (false, _) => 0,
                (true, true) => 1,
                (true, false) => 2,
            }];
            if coded >> (5 - n) & 1 != 0 {
                loop {
                    let (run, level, last) = coefficient(&mut p.b, &INTRA_LOOKUP, None)?;
                    place += run as usize;
                    let at = usize::from(*scan.get(place).ok_or(Bad)?);
                    levels[at] = level as i16;
                    set |= 1 << at;
                    place += 1;
                    if last {
                        break;
                    }
                }
            }
            let dc = (i32::from(levels[0]) + divide(guess, scale)) * scale;
            let dc = dc.clamp(-2048, 2047);
            if predicted {
                // The first row from above, or the first column from the
                // left, in this macroblock's quantiser.
                let (e, step): (Option<([i16; 7], i32)>, usize) = if from_above {
                    let e = match n {
                        0 | 1 => above.map(|e| (e.rows[n + 2], e.quant)),
                        2 | 3 => Some((me.rows[n - 2], p.q)),
                        _ => above.map(|e| (e.rows[n], e.quant)),
                    };
                    (e, 1)
                } else {
                    let e = match n {
                        0 | 2 => left.as_ref().map(|e| (e.cols[n + 1], e.quant)),
                        1 | 3 => Some((me.cols[n - 1], p.q)),
                        _ => left.as_ref().map(|e| (e.cols[n], e.quant)),
                    };
                    (e, 8)
                };
                if let Some((line, q)) = e {
                    for (k, &v) in line.iter().enumerate() {
                        if v == 0 {
                            continue;
                        }
                        let v = i32::from(v);
                        let v = if q == p.q { v } else { divide(v * q, p.q) };
                        let at = (k + 1) * step;
                        let level = (i32::from(levels[at]) + v).clamp(-2048, 2047);
                        levels[at] = level as i16;
                        if level == 0 {
                            set &= !(1 << at);
                        } else {
                            set |= 1 << at;
                        }
                    }
                }
            }
            me.dc[n] = dc as i16;
            for k in 0..7 {
                me.rows[n][k] = levels[k + 1];
                me.cols[n][k] = levels[(k + 1) * 8];
            }
            // The words: the first coefficient, then the rest by place.
            let matrix = p.vol.mpeg_quant.then_some((&p.vol.intra, true));
            self.words[self.count] = word(0, dc, false);
            self.count += 1;
            let mut sum = dc;
            set &= !1;
            while set != 0 {
                let at = set.trailing_zeros() as usize;
                set &= set - 1;
                let v = scaled(levels[at].into(), p.q, matrix, at);
                sum += v;
                self.words[self.count] = word(at as u32, v, false);
                self.count += 1;
            }
            end_block(&mut self.words, &mut self.count, matrix.is_some(), sum);
        }
        me.quant = p.q;
        me.stamp = stamp;
        Ok((On::Nothing, 0x3F))
    }

    /// An intra macroblock of the plain formats: nothing from its neighbors.
    fn plain_intra(&mut self, p: &mut Pass, chroma: u32, step: bool) -> Result<(On, u8), Bad> {
        let coded = p.pattern()? << 2 | chroma;
        if step {
            p.step();
        }
        for n in 0..6 {
            let first = match p.b.get(8) as i32 {
                0 => return Err(Bad),
                255 => 1024,
                v => 8 * v,
            };
            self.words[self.count] = word(0, first, false);
            self.count += 1;
            if coded >> (5 - n) & 1 != 0 {
                self.levels(p, 1)?;
            } else {
                self.words[self.count - 1] |= 1;
            }
        }
        Ok((On::Nothing, 0x3F))
    }

    /// The coded blocks of a predicted macroblock.
    fn residual(&mut self, p: &mut Pass, coded: u32) -> Result<(), Bad> {
        if p.vol.short != Short::No {
            for n in 0..6 {
                if coded >> (5 - n) & 1 != 0 {
                    self.levels(p, 0)?;
                }
            }
            return Ok(());
        }
        let matrix = p.vol.mpeg_quant.then_some((&p.vol.inter, false));
        for n in 0..6 {
            if coded >> (5 - n) & 1 == 0 {
                continue;
            }
            let (mut place, mut sum) = (0, 0);
            loop {
                let (run, level, last) = coefficient(&mut p.b, &INTER_LOOKUP, None)?;
                place += run as usize;
                let at = usize::from(*SCANS[0].get(place).ok_or(Bad)?);
                let v = scaled(level, p.q, matrix, at);
                sum += v;
                self.words[self.count] = word(at as u32, v, false);
                self.count += 1;
                place += 1;
                if last {
                    break;
                }
            }
            end_block(&mut self.words, &mut self.count, matrix.is_some(), sum);
        }
        Ok(())
    }

    /// A block's levels in the plain formats, from place `place` on.
    #[inline(never)]
    fn levels(&mut self, p: &mut Pass, mut place: usize) -> Result<(), Bad> {
        loop {
            let (run, level, last) = coefficient(&mut p.b, &INTER_LOOKUP, Some(p.vop.long))?;
            place += run as usize;
            let at = usize::from(*SCANS[0].get(place).ok_or(Bad)?);
            let v = scaled(level, p.q, None, at);
            self.words[self.count] = word(at as u32, v, last);
            self.count += 1;
            place += 1;
            if last {
                return Ok(());
            }
        }
    }

    fn p_macroblock(
        &mut self,
        p: &mut Pass,
        mb: usize,
        past: &mut Vectors,
    ) -> Result<(On, u8), Bad> {
        let symbol = loop {
            if p.b.flag() {
                self.vectors[mb] = [Mv::default(); 4];
                self.made[mb] = Made::Skipped;
                return Ok((On::Past, 0));
            }
            let e = mcbpc_inter(p.b.peek(13));
            if e == 0 || p.b.over() {
                return Err(Bad);
            }
            p.b.skip(u32::from(e & 0xFF));
            if e >> 8 != 20 {
                break e >> 8;
            }
        };
        let (kind, chroma) = (symbol >> 2, u32::from(symbol) & 3);
        if kind & 1 != 0 {
            return self.intra(p, mb, chroma, kind == 3);
        }
        let coded = (p.pattern()? ^ 15) << 2 | chroma;
        if kind == 2 || kind == 6 {
            p.step();
        }
        let four = kind >= 4;
        for n in 0..if four { 4 } else { 1 } {
            let guess = self.guess(p, mb, n);
            let v = p.vector(guess, 0)?;
            if four {
                self.vectors[mb][n] = v;
            } else {
                self.vectors[mb] = [v; 4];
            }
        }
        self.made[mb] = if four { Made::Four } else { Made::One };
        *past = Vectors::new(self.vectors[mb], four);
        self.residual(p, coded)?;
        Ok((On::Past, coded as u8))
    }

    /// The predicted vector of block `n`: the median of the ones left,
    /// above, and above to the right.
    fn guess(&self, p: &Pass, mb: usize, n: usize) -> Mv {
        let (row, col) = (mb / p.cols, mb % p.cols);
        let get = |there: bool, back: usize, block: usize| {
            (there && mb - back >= self.first).then(|| self.vectors[mb - back][block])
        };
        let own = |block: usize| Some(self.vectors[mb][block]);
        let (up, right) = (row > 0, row > 0 && col + 1 < p.cols);
        let near = match n {
            0 => [
                get(col > 0, 1, 1),
                get(up, p.cols, 2),
                get(right, p.cols - 1, 2),
            ],
            1 => [own(0), get(up, p.cols, 3), get(right, p.cols - 1, 2)],
            2 => [get(col > 0, 1, 3), own(0), own(1)],
            _ => [own(2), own(0), own(1)],
        };
        let mut found = near.iter().flatten();
        if let (Some(&only), None) = (found.next(), found.next()) {
            return only;
        }
        let [a, b, c] = near.map(Option::unwrap_or_default);
        Mv {
            x: median(a.x, b.x, c.x),
            y: median(a.y, b.y, c.y),
        }
    }

    fn b_macroblock(
        &mut self,
        p: &mut Pass,
        mb: usize,
        past: &mut Vectors,
        future: &mut Vectors,
    ) -> Result<(On, u8), Bad> {
        if self.made[mb] == Made::Skipped {
            return Ok((On::Past, 0));
        }
        let mut coded = 0;
        let mut kind = 0;
        let mut delta = Mv::default();
        if !p.b.flag() {
            let none = p.b.flag();
            kind = match p.b.peek(4) {
                8.. => 0,
                4.. => 1,
                2.. => 2,
                1 => 3,
                _ => return Err(Bad),
            };
            p.b.skip(kind + 1);
            if !none {
                coded = p.b.get(6);
            }
            if kind != 0 && coded != 0 && p.b.flag() {
                let up = p.b.flag();
                p.q = (p.q + if up { 2 } else { -2 }).clamp(1, 31);
            }
            if kind == 0 {
                let codes = core::mem::replace(&mut p.vop.codes, [1; 2]);
                let v = p.vector(Mv::default(), 0);
                p.vop.codes = codes;
                delta = v?;
            }
        }
        let on = match kind {
            0 => {
                let four = self.made[mb] == Made::Four;
                let (near, whole) = p.vop.between;
                let (mut f, mut b) = ([Mv::default(); 4], [Mv::default(); 4]);
                for n in 0..4 {
                    if n > 0 && !four {
                        (f[n], b[n]) = (f[0], b[0]);
                        continue;
                    }
                    let one = |there: i16, d: i16| {
                        let v = i32::from(there);
                        let f = near * v / whole + i32::from(d);
                        let b = if d == 0 {
                            (near - whole) * v / whole
                        } else {
                            f - v
                        };
                        (f as i16, b as i16)
                    };
                    let v = self.vectors[mb][n];
                    let (x, y) = (one(v.x, delta.x), one(v.y, delta.y));
                    f[n] = Mv { x: x.0, y: y.0 };
                    b[n] = Mv { x: x.1, y: y.1 };
                }
                *past = Vectors::new(f, four);
                *future = Vectors::new(b, four);
                On::Both
            }
            _ => {
                if kind != 2 {
                    p.last[0] = p.vector(p.last[0], 0)?;
                    *past = Vectors::new([p.last[0]; 4], false);
                }
                if kind != 3 {
                    p.last[1] = p.vector(p.last[1], 1)?;
                    *future = Vectors::new([p.last[1]; 4], false);
                }
                [On::Both, On::Future, On::Past][kind as usize - 1]
            }
        };
        self.residual(p, coded)?;
        Ok((on, coded as u8))
    }
}

/// What a parsed macroblock stands on.
#[derive(Clone, Copy)]
enum On {
    Nothing,
    Past,
    Future,
    Both,
}

const fn tick_bits(ticks: u16) -> u32 {
    let n = 16 - (ticks - 1).leading_zeros();
    if n == 0 { 1 } else { n }
}

/// Marks a block's last word; with the MPEG quantiser, first makes the
/// sum of its coefficients odd by the last place's lowest bit (the
/// standard's mismatch control).
#[inline(always)]
fn end_block(words: &mut [u32; MOST_WORDS], count: &mut usize, mpeg: bool, sum: i32) {
    if mpeg && sum & 1 == 0 {
        let last = &mut words[*count - 1];
        if *last >> 1 & 63 == 63 {
            let v = (*last as i32) >> 16;
            *last = word(63, if v & 1 == 0 { v + 1 } else { v - 1 }, false);
        } else {
            words[*count] = word(63, 1, false);
            *count += 1;
        }
    }
    words[*count - 1] |= 1;
}

impl Pass<'_> {
    /// The luma pattern, as an intra macroblock means it.
    fn pattern(&mut self) -> Result<u32, Bad> {
        let e = CBPY[self.b.peek(6) as usize & 63];
        if e == 0 {
            return Err(Bad);
        }
        self.b.skip(u32::from(e & 0xFF));
        Ok(u32::from(e >> 8))
    }

    /// The quantiser's step.
    fn step(&mut self) {
        let by = [-1, -2, 1, 2][self.b.get(2) as usize & 3];
        self.q = (self.q + by).clamp(1, 31);
    }

    /// A vector: its difference from `guess`, wrapped into the range of
    /// the picture's forward (0) or backward (1) code.
    fn vector(&mut self, guess: Mv, way: usize) -> Result<Mv, Bad> {
        let shift = u32::from(self.vop.codes[way]) - 1;
        let mut one = |guess: i16| {
            let (size, len) = mvd(self.b.peek(12)).ok_or(Bad)?;
            self.b.skip(len);
            let mut v = i32::from(guess);
            if size != 0 {
                let back = self.b.flag();
                let mut d = size as i32;
                if shift != 0 {
                    d = ((d - 1) << shift) + self.b.get(shift) as i32 + 1;
                }
                v += if back { -d } else { d };
                let half = 32 << shift;
                if v < -half {
                    v += 2 * half;
                } else if v >= half {
                    v -= 2 * half;
                }
            }
            Ok(v as i16)
        };
        Ok(Mv {
            x: one(guess.x)?,
            y: one(guess.y)?,
        })
    }

    /// Whether a packet's marker comes next: the stuffing to a whole
    /// byte (a 0 and then 1s), then 16 zeros.
    fn at_resync(&self) -> bool {
        if self.vol.short != Short::No {
            // (stuffed to a whole byte with zeros, or not at all)
            let pad = (8 - self.b.at() as u32 % 8) % 8;
            return self.b.peek(16) == 0 && self.b.peek_after(pad, 17) == 1 || self.b.peek(17) == 1;
        }
        let pad = 8 - self.b.at() as u32 % 8;
        self.b.peek(pad) == (1 << (pad - 1)) - 1
            && self.b.peek_after(pad, 16) == 0
            && self.b.left() > 32
    }

    /// Takes a packet's stuffing, marker and header; its first
    /// macroblock.
    fn packet(&mut self) -> Option<usize> {
        if self.vol.short == Short::No {
            self.b.skip(8 - self.b.at() as u32 % 8);
        } else if self.b.peek(17) != 1 {
            self.b.skip((8 - self.b.at() as u32 % 8) % 8);
        }
        self.packet_here()
    }

    /// [`Self::packet`] from its marker's first bit.
    fn packet_here(&mut self) -> Option<usize> {
        let zeros = match self.vop.kind {
            Kind::I => 16,
            Kind::P => 15 + u32::from(self.vop.codes[0]),
            Kind::B => (15 + u32::from(self.vop.codes[0].max(self.vop.codes[1]))).max(17),
        };
        if self.b.get(zeros) != 0 || !self.b.flag() {
            return None;
        }
        if self.vol.short != Short::No {
            // A group of rows: its number, its picture's kind, its step.
            let rows = self.mbs / self.cols;
            let each = match rows {
                ..=25 => 1,
                26..=50 => 2,
                _ => 4,
            };
            let mb = self.b.get(5) as usize * each * self.cols;
            self.b.skip(2);
            let q = self.b.get(5) as i32;
            if q == 0 || mb == 0 || mb >= self.mbs || self.b.over() {
                return None;
            }
            self.q = q;
            return Some(mb);
        }
        let mb = self.b.get((self.mbs - 1).checked_ilog2().unwrap_or(0) + 1) as usize;
        let q = self.b.get(5) as i32;
        if self.b.flag() {
            // The picture's header again: only stepped over.
            while self.b.flag() {
                if self.b.over() {
                    return None;
                }
            }
            self.b.skip(1 + tick_bits(self.vol.ticks) + 1 + 2 + 3);
            self.b.skip(match self.vop.kind {
                Kind::I => 0,
                Kind::P => 3,
                Kind::B => 6,
            });
        }
        if q == 0 || mb >= self.mbs || self.b.over() {
            return None;
        }
        self.q = q;
        Some(mb)
    }

    /// The next packet from here that starts at macroblock `from` or
    /// later, its header taken.
    fn find_packet(&mut self, from: usize) -> Option<usize> {
        self.b.skip((8 - self.b.at() as u32 % 8) % 8);
        while self.b.left() > 32 {
            if self.b.peek(16) == 0 {
                let at = self.b.at();
                let q = self.q;
                if let Some(mb) = self.packet_here()
                    && mb >= from
                {
                    return Some(mb);
                }
                self.q = q;
                self.b.seek(at + 8);
            } else {
                self.b.skip(8);
            }
        }
        None
    }
}
