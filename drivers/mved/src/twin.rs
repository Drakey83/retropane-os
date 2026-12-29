//! The unit in software: a [`Port`] that takes the driver's register
//! writes and window words and draws the frames the chip would, in a
//! memory of its own. Everything it does was measured on the X51v
//! (docs/hw/2700g.md, S3 to S9), so a decoder is tested on the PC down to
//! the pixel; and because it reads the same words, it is also the
//! fallback a machine without the chip (the emulator) plays with.
//!
//! It is strict where the chip is not: a word the chip was never seen to
//! take, a vector field out of range, a block with no data or data with
//! no block is an [`Oddity`], kept for the test to fail on.
//!
//! Left out, as no progressive format sends them: the select word's field
//! bits (0 to 3) and the constant blocks (vector bit 29).

use crate::{
    CONVERT_DONE, FRAME_DONE, Frame420, MAX_SIZE, WINDOWS, dreg, idct,
    mc::{self, SECOND_REFERENCE},
    model, reg,
    unit::Port,
};

/// The first word the twin could not take as the chip would.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Oddity {
    /// A command word of no known kind (the word).
    Word(u32),
    /// A second-window word with no header waiting for it.
    StrayData(u32),
    /// Headers left waiting when the frame ended.
    MissingData,
    /// Headers past the queue the twin keeps.
    TooManyBlocks,
    /// A frame that does not fit its memory.
    Frame,
    /// Words before the first session word, or a frame's end twice.
    Order,
}

#[derive(Clone, Copy)]
struct Block {
    plane: u8,
    x: u8,
    y: u8,
    size: u8,
    intra: bool,
}

const BLOCKS: usize = 24;

/// The unit's state over the 2700G memory `M`.
pub struct Twin<M> {
    /// The 2700G's memory.
    pub memory: M,
    regs: [u32; 0x100 / 4],
    status: u32,
    ticks: u32,
    session: bool,
    /// The ideal transform, halves to the even level, in place of the
    /// chip's: FFmpeg's floating-point one, for `tools/video/compare.py`.
    pub textbook: bool,
    /// The first thing wrong, if anything was.
    pub oddity: Option<Oddity>,
    // The macroblock plane being put together (predictions, then the
    // residual), written out at its position word.
    pixels: [i16; 256],
    plane: usize,
    setup: u32,
    select: u32,
    first: Option<u32>,
    // Headers waiting for data, and the place the finished plane goes to
    // once the last of them has it.
    blocks: [Block; BLOCKS],
    waiting: usize,
    data: [i16; 64],
    filled: usize,
    scan: u32,
    /// Command words held until the data they wait for has come: the
    /// chip's queue.
    held: [u32; 64],
    holding: usize,
    ended: bool,
}

/// The zigzag scan (mode 0): the raster place of each scan place.
pub const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

impl<M: AsRef<[u8]> + AsMut<[u8]>> Twin<M> {
    /// The unit over `memory`, as the reset leaves it.
    pub const fn new(memory: M) -> Self {
        Self {
            memory,
            regs: [0; 0x100 / 4],
            status: 0,
            ticks: 0,
            session: false,
            textbook: false,
            oddity: None,
            pixels: [0; 256],
            plane: 0,
            setup: 0,
            select: 0,
            first: None,
            blocks: [Block {
                plane: 0,
                x: 0,
                y: 0,
                size: 0,
                intra: false,
            }; BLOCKS],
            waiting: 0,
            data: [0; 64],
            filled: 0,
            scan: 3,
            held: [0; 64],
            holding: 0,
            ended: true,
        }
    }

    fn odd(&mut self, what: Oddity) {
        self.oddity.get_or_insert(what);
    }

    fn frame(&self) -> Option<Frame420> {
        let size = self.regs[dreg::SIZE / 4];
        let f = Frame420 {
            width: size & MAX_SIZE,
            height: size >> 11 & MAX_SIZE,
            stride: self.regs[dreg::STRIDE / 4] * 8,
        };
        (f.width != 0 && f.height != 0 && f.stride >= f.width).then_some(f)
    }

    /// Where `plane` of the frame at register `base` starts, and its size.
    fn at(&self, base: usize, plane: usize) -> Option<(usize, i32, i32, usize)> {
        let f = self.frame()?;
        let start = self.regs[base / 4] as usize * 8;
        if start + f.bytes() > self.memory.as_ref().len() {
            return None;
        }
        let (w, h, stride) = (f.width as i32, f.height as i32, f.stride as usize);
        Some(match plane {
            0 => (start, w, h, stride),
            1 => (start + f.chroma(), w / 2, h / 2, stride),
            _ => (start + f.chroma() + stride / 2, w / 2, h / 2, stride),
        })
    }

    /// One prediction word pair's block into [`Self::pixels`]; `mean`
    /// averages it with what is there.
    fn predict(&mut self, vector: u32, mean: bool) {
        let signed = |v: u32| ((v & 0x3FFF) as i32) << 18 >> 18;
        let v = (signed(vector), signed(vector >> 14));
        let base = if vector & SECOND_REFERENCE != 0 {
            dreg::REFERENCE2
        } else {
            dreg::REFERENCE
        };
        let Some((start, w, h, stride)) = self.at(base, self.plane) else {
            self.odd(Oddity::Frame);
            return;
        };
        let wide = if self.setup & 0x8 != 0 { 16 } else { 8 };
        let tall = if self.setup & 0x20 != 0 { 16 } else { 8 };
        let (x0, y0) = (
            if self.select & 0x40 != 0 { 8 } else { 0 },
            if self.select & 0x10 != 0 { 8 } else { 0 },
        );
        let two = self.setup & mc::TWO != 0;
        // The bicubic sample of a mean is rounded down (runs mved-0004,
        // -0006); MPEG's own follows bit 6 either way.
        let flags = if two && self.setup & mc::QUARTER != 0 {
            self.setup | mc::FLAG6
        } else {
            self.setup
        };
        let memory = self.memory.as_ref();
        let sample = |x: i32, y: i32| {
            memory[start + y.clamp(0, h - 1) as usize * stride + x.clamp(0, w - 1) as usize]
        };
        for y in 0..tall {
            for x in 0..wide {
                let s = i16::from(model::predict(sample, x as i32, y as i32, v, flags));
                let p = &mut self.pixels[((y0 + y) & 15) * 16 + ((x0 + x) & 15)];
                *p = if mean { (*p + s + 1) >> 1 } else { s };
            }
        }
    }

    fn command(&mut self, w: u32) {
        if !self.session && w != mc::SESSION {
            self.odd(Oddity::Order);
        }
        if w == mc::SESSION && !self.session {
            self.session = true;
            return;
        }
        match w >> 27 {
            _ if w >> 29 == 0b111 => self.odd(Oddity::Word(w)),
            _ if w >> 30 == 3 => {
                let two = self.setup & mc::TWO != 0;
                if two {
                    self.first = Some(w);
                }
                self.predict(w, false);
            }
            0b10000..=0b10011 => {
                if self.first.take().is_none() {
                    self.odd(Oddity::Word(w));
                }
                self.predict(w, true);
            }
            0b00000 if w & !0x7FF == 0 => {
                self.setup = w;
                self.plane = (w & 3) as usize;
                self.select = 0;
                // The chip keeps its buffer between macroblocks; an intra
                // one covers all of it.
            }
            0b00001 if w & !0x50 == mc::SELECT => self.select = w,
            0b00010 => {
                let block = Block {
                    plane: self.plane as u8,
                    x: (w & 0xC) as u8,
                    y: (w >> 2 & 0xC) as u8,
                    size: (w >> 8 & 3) as u8,
                    intra: w & 2 != 0,
                };
                if self.waiting == BLOCKS {
                    self.odd(Oddity::TooManyBlocks);
                    return;
                }
                self.blocks[self.waiting] = block;
                self.waiting += 1;
            }
            0b00011 => self.write_out(w),
            0b01111 if w == mc::END_FRAME => {
                self.status |= FRAME_DONE;
                self.ended = true;
            }
            _ => self.odd(Oddity::Word(w)),
        }
    }

    /// The finished plane to its place.
    fn write_out(&mut self, w: u32) {
        let chroma = w >> 22 & 0x1F == 0b01010;
        let (x, y) = (w as usize & 0x7FF, w as usize >> 11 & 0x7FF);
        let Some((start, width, height, stride)) = self.at(dreg::OUT, self.plane) else {
            self.odd(Oddity::Frame);
            return;
        };
        let n = if chroma { 8 } else { 16 };
        if chroma != (self.plane != 0)
            || x + n > width as usize
            || y + n > height as usize
            || !x.is_multiple_of(n)
            || !y.is_multiple_of(n)
        {
            self.odd(Oddity::Word(w));
            return;
        }
        for row in 0..n {
            let to = start + (y + row) * stride + x;
            let line = &mut self.memory.as_mut()[to..to + n];
            for (d, s) in line.iter_mut().zip(&self.pixels[row * 16..]) {
                *d = *s as u8;
            }
        }
    }

    /// The front block's data is whole: added to (or in place of) its
    /// pixels.
    fn block_done(&mut self) {
        let b = self.blocks[0];
        self.blocks.copy_within(1.., 0);
        self.waiting -= 1;
        self.filled = 0;
        debug_assert_eq!(usize::from(b.plane), self.plane);
        let transform = self.regs[dreg::TRANSFORM / 4] != 0;
        let (w, h) = [(8, 8), (4, 8), (8, 4), (4, 4)][b.size as usize];
        let samples = match (transform, self.textbook) {
            (false, _) => [0; 64],
            (true, false) => idct::chip(&self.data),
            (true, true) => idct::ideal(&self.data).map(|v| {
                let (v, half) = idct::nearest(v);
                v - i32::from(half && v & 1 != 0)
            }),
        };
        for y in 0..h {
            for x in 0..w {
                let add = if transform {
                    samples[y * 8 + x]
                } else {
                    i32::from(self.data[y * w + x]) + if b.intra { 128 } else { 0 }
                };
                let p = &mut self.pixels[(usize::from(b.y) + y) * 16 + usize::from(b.x) + x];
                let under = if b.intra { 0 } else { i32::from(*p) };
                *p = (under + add).clamp(0, 255) as i16;
            }
        }
        self.data = [0; 64];
    }

    fn datum(&mut self, w: u32) {
        if self.regs[dreg::TRANSFORM / 4] != 0 {
            // A scan word has its level half 0 and bit 15 set.
            if w & 0xFFFF_9FFF == 0x8000 {
                self.scan = w >> 13 & 3;
                return;
            }
            if self.waiting == 0 {
                self.odd(Oddity::StrayData(w));
                return;
            }
            let place = (w >> 1 & 63) as usize;
            let raster = match self.scan {
                0 => usize::from(ZIGZAG[place]),
                1 => (place % 8) * 8 + place / 8,
                _ => place,
            };
            self.data[raster] = (w >> 16) as i16;
            if w & 1 != 0 {
                self.block_done();
            }
            return;
        }
        if self.waiting == 0 {
            self.odd(Oddity::StrayData(w));
            return;
        }
        self.data[self.filled] = w as i16;
        self.data[self.filled + 1] = (w >> 16) as i16;
        self.filled += 2;
        if self.filled == [64, 32, 32, 16][self.blocks[0].size as usize] {
            self.block_done();
        }
    }

    /// The held commands taken on while no header waits for data (a
    /// header blocks only what comes after its macroblock plane's other
    /// headers: the position word).
    fn run_held(&mut self) {
        let mut n = 0;
        while n < self.holding {
            let w = self.held[n];
            let header = w >> 27 == 0b00010;
            if self.waiting != 0 && !header {
                break;
            }
            self.command(w);
            n += 1;
        }
        self.held.copy_within(n..self.holding, 0);
        self.holding -= n;
    }
}

impl<M: AsRef<[u8]> + AsMut<[u8]>> Port for Twin<M> {
    const TICKS_PER_MS: u32 = 1_000;

    fn store(&mut self, at: usize, bytes: &[u8]) -> bool {
        let to = self.memory.as_mut().get_mut(at..at + bytes.len());
        to.map(|m| m.copy_from_slice(bytes)).is_some()
    }

    fn read(&mut self, off: usize) -> u32 {
        assert!(crate::may_read(off), "a read the bus may never answer");
        match off {
            reg::STATUS => self.status,
            reg::FIFO => (self.holding as u32).div_ceil(2) << 6,
            _ => 0x0401_0003,
        }
    }

    fn write(&mut self, off: usize, v: u32) {
        match off {
            reg::RESET if v == 1 => {
                self.session = false;
                self.status = 0;
                self.waiting = 0;
                self.holding = 0;
                self.filled = 0;
                self.data = [0; 64];
                self.first = None;
                self.ended = true;
            }
            reg::ACK => self.status &= !v,
            reg::CONV_START => self.status |= CONVERT_DONE,
            dreg::OUT => {
                self.regs[off / 4] = v;
                self.ended = false;
            }
            _ => self.regs[off / 4] = v,
        }
    }

    fn window(&mut self, at: usize, v: u32) {
        assert!(WINDOWS.contains(&at) && at.is_multiple_of(4));
        if at >= WINDOWS.start + 0x1000 {
            self.datum(v);
        } else {
            if self.holding == self.held.len() {
                self.odd(Oddity::TooManyBlocks);
                return;
            }
            self.held[self.holding] = v;
            self.holding += 1;
        }
        self.run_held();
        if self.ended && self.waiting != 0 {
            self.odd(Oddity::MissingData);
        }
    }

    fn ticks(&mut self) -> u32 {
        self.ticks = self.ticks.wrapping_add(1);
        self.ticks
    }
}
