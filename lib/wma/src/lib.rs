//! Windows Media Audio 1 and 2, the sound of `.wma` songs and `.wmv` films
//! (ADR-0042 amendment B1; `docs/research/wma-decoder.md`).
//!
//! Microsoft never published the format. How it works is read from FFmpeg's
//! decoder (`wmadec.c`, `wma.c` and `wma_common.c` of release 7.1) and its
//! tables are FFmpeg's (`tables.rs`):
//!
//! > WMA compatible decoder
//! > Copyright (c) 2002 The FFmpeg Project
//! > Copyright (c) 2002-2007 The FFmpeg Project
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
//! This crate is under the same license. Written anew in Rust and whole
//! numbers (2026); nothing of it is Microsoft's.
//!
//! **What others do.** FFmpeg works in floating point, expands each code
//! book into lookups of many KB, holds 8,192 values of noise, and puts a
//! frame split between two packets together in a buffer of its own.
//! **Here:**
//! - a song is one run of bits: each packet's are joined to what is left of
//!   the last, so a split frame is no special case;
//! - a code is found by its first nine bits, a longer one by walking the
//!   few that share them in their sorted order: the books take 9 KB and one
//!   small lookup each, made at the start;
//! - every gain is one power of ten, worked out once a band with the block's
//!   own scale, so the quiet keeps its bits and the loud can't overflow;
//! - the noise is its generator, stepped, and a frame's overlap is a ring of
//!   one frame, not two;
//! - it all works in the block the other sounds' decoders are lent.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

use rp_hal_mem::soon;
use rp_mdct as mdct;

mod lossless;
mod pro;
mod tables;
use tables::{
    BANDS_22050, BANDS_32000, BANDS_44100, BOOK_AT, BOOKS, CRITICAL, CURVES, GAINS, POW2,
    POW2_QUARTER, ROOT4, RUNS, RUNS_AT, STEP, STEPS,
};

/// A frame's samples a channel at most.
pub const FRAME: usize = 2048;
/// The words the decoder is lent, the same ones each time while a song
/// plays.
pub const ROOM: usize = 32_768;
/// The longest packet taken (bytes). At 320 kbit/s Windows writes 14,861.
pub const LONGEST: usize = 16_384;

/// The lent words that hold the song's bits.
const HELD: usize = ROOM - 13 * FRAME;
const SIZES: usize = 5;
const BANDS: usize = 25;
const HIGH: usize = 16;
/// The curve's and the powers' fraction bits; a line's; the ring's.
const CURVE: i32 = 29;
const LINE: i32 = 17;
const OUT: i32 = 8;
/// The noise repeats after this many values.
const NOISE: u16 = 8192;

/// What the file says of the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    second: bool,
    channels: usize,
    rate: u32,
    /// Bits a second.
    speed: u32,
    block: usize,
    flags: u16,
    pro: Option<pro::Pro>,
    lossless: Option<lossless::Lossless>,
}

impl Config {
    /// From a stream's coding number (`0x160`, `0x161`; `0x162` is
    /// Professional, `0x163` Lossless), channels, rate, bytes a second, packet size and setup
    /// bytes; `None` for one that can't be played here. Professional's
    /// setup is what `rp-asf` makes of its 18 bytes: the bits a sample had,
    /// two of nothing, and its flags.
    #[must_use]
    pub fn new(
        coding: u16,
        channels: usize,
        rate: u32,
        speed: u32,
        block: usize,
        setup: &[u8],
    ) -> Option<Self> {
        let word = |k: usize| Some(u16::from_le_bytes(*setup.get(k..)?.first_chunk()?));
        let second = match coding {
            0x160 => false,
            0x161 => true,
            0x162 => {
                let pro = pro::Pro::new(channels, rate, block, word(0)?, word(4)?)?;
                return Some(Self {
                    second: true,
                    channels,
                    rate,
                    speed: 0,
                    block,
                    flags: 0,
                    pro: Some(pro),
                    lossless: None,
                });
            }
            0x163 => {
                let (deep, flags) = (word(0)?, word(4)?);
                let lossless = lossless::Lossless::new(channels, rate, block, deep, flags)?;
                return Some(Self {
                    second: true,
                    channels,
                    rate,
                    speed: 0,
                    block,
                    flags: 0,
                    pro: None,
                    lossless: Some(lossless),
                });
            }
            _ => return None,
        };
        let mut flags = word(if second { 4 } else { 2 }).unwrap_or(0);
        // (one program's files say blocks change size and never do)
        if second && flags == 0xD && setup.len() >= 8 {
            flags &= !4;
        }
        let fits = (1..=2).contains(&channels)
            && (4_000..=48_000).contains(&rate)
            && (1..=100_000).contains(&speed)
            && (8..=LONGEST).contains(&block);
        fits.then(|| Self {
            second,
            channels,
            rate,
            speed: speed * 8,
            block,
            flags,
            pro: None,
            lossless: None,
        })
    }

    /// Channels: 1 or 2.
    #[must_use]
    pub const fn channels(&self) -> usize {
        self.channels
    }

    /// Samples a second.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// A packet's bytes.
    #[must_use]
    pub const fn block(&self) -> usize {
        self.block
    }

    const fn frame_bits(&self) -> u32 {
        if self.rate <= 16_000 {
            9
        } else if self.rate <= 22_050 || (self.rate <= 32_000 && !self.second) {
            10
        } else {
            11
        }
    }

    /// A frame's samples a channel. The first two frames of a song, and of
    /// the sound after a jump, are not part of it (Professional: the first).
    #[must_use]
    pub const fn frame(&self) -> usize {
        match &self.pro {
            Some(pro) => pro.frame(),
            None => match &self.lossless {
                Some(c) => c.frame(),
                None => 1 << self.frame_bits(),
            },
        }
    }

    const fn own_scales(&self) -> bool {
        self.flags & 1 != 0
    }

    const fn joined(&self) -> bool {
        self.flags & 2 != 0
    }
}

/// The frame's data says what can't be.
struct Bad;

/// The song's bits, 32 a word.
struct Bits<'a> {
    words: &'a [i32],
    at: usize,
    end: usize,
}

impl Bits<'_> {
    /// The next 32 bits, zeros past the end.
    #[inline(always)]
    fn peek(&self) -> u32 {
        let (w, s) = (self.at / 32, self.at % 32);
        match self.words.get(w..w + 2) {
            Some(&[a, b]) => (a as u32) << s | (b as u32) >> 1 >> (31 - s),
            _ => 0,
        }
    }

    /// The next `n` bits, 1 to 16.
    #[inline(always)]
    fn quick(&mut self, n: u32) -> u32 {
        let v = self.peek() >> (32 - n);
        self.at += n as usize;
        v
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn get(&mut self, n: u32) -> u32 {
        self.quick(n)
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn flag(&mut self) -> bool {
        self.get(1) != 0
    }

    /// The symbol of the next code of `book`, looked for from its entry `k`,
    /// whose code is `code` (from the top bit).
    #[inline(never)]
    fn walk(&mut self, book: &[u16], mut k: usize, mut code: u32) -> usize {
        let v = self.peek();
        while let Some(&leaf) = book.get(k) {
            let n = u32::from(leaf % 32);
            let last = code + ((1u32 << (32 - n)) - 1);
            if v <= last {
                self.at += n as usize;
                return usize::from(leaf / 32);
            }
            code = last.wrapping_add(1);
            k += 1;
        }
        0
    }
}

/// The lent words' parts.
struct Room<'a> {
    roots: &'a mut [i32],
    /// Every size's, the longest first ([`part`]).
    twiddles: &'a mut [i32],
    windows: &'a mut [i32],
    /// What the first nine bits say, a book.
    first: &'a mut [[i32; 512]],
    ring: &'a mut [[i32; FRAME]],
    lines: &'a mut [[i32; FRAME]],
    work: &'a mut [i32],
    made: &'a mut [i32],
    pcm: &'a mut [i32],
}

impl<'a> Room<'a> {
    fn of(words: &'a mut [i32]) -> Option<(&'a mut [i32], Self)> {
        let (held, rest) = words.get_mut(..ROOM)?.split_at_mut_checked(HELD)?;
        let (rows, _) = rest.as_chunks_mut::<FRAME>();
        let (ring, rows) = rows.split_at_mut_checked(2)?;
        let (lines, rows) = rows.split_at_mut_checked(2)?;
        let (twiddles, rows) = rows.split_at_mut_checked(2)?;
        let (windows, rows) = rows.split_at_mut_checked(2)?;
        let (made, rows) = rows.split_at_mut_checked(2)?;
        let [work, pcm, small] = rows else {
            return None;
        };
        let (roots, first) = small.split_at_mut_checked(FRAME / 2)?;
        let room = Self {
            roots,
            twiddles: twiddles.as_flattened_mut(),
            windows: windows.as_flattened_mut(),
            first: first.as_chunks_mut().0,
            ring,
            lines,
            work,
            made: made.as_flattened_mut(),
            pcm,
        };
        Some((held, room))
    }
}

/// Where a size's part starts in a table of all of them.
const fn part(frame: usize, size: usize) -> usize {
    2 * frame - ((2 * frame) >> size)
}

/// A block size's bands.
#[derive(Clone, Copy)]
struct Shape {
    bands: [u16; BANDS],
    count: usize,
    /// The last line sent, and from where on a band may be noise.
    end: usize,
    noisy: usize,
    /// The bands that may be: their lines sent.
    high: [u16; HIGH],
    highs: usize,
}

const NO_SHAPE: Shape = Shape {
    bands: [0; BANDS],
    count: 0,
    end: 0,
    noisy: 0,
    high: [0; HIGH],
    highs: 0,
};

/// A channel's curve, kept from one block to the next.
#[derive(Clone, Copy)]
struct Scales {
    /// Each band's step (plus 60), or the ten places' choices.
    at: [u8; BANDS],
    /// The highest: a step, or an old curve's top.
    top: u32,
    size: usize,
    known: bool,
}

const NO_SCALES: Scales = Scales {
    at: [0; BANDS],
    top: 1,
    size: 0,
    known: false,
};

/// A band of noise: is it one, and how loud (dB).
#[derive(Clone, Copy, Default)]
struct Loud {
    noise: bool,
    gain: i32,
}

/// A decoder: its state from one packet to the next.
pub struct Decoder {
    c: Config,
    shapes: [Shape; SIZES],
    sizes: usize,
    noisy: bool,
    book: usize,
    /// The bits of a packet's "the first frame starts at".
    place: u32,
    scales: [Scales; 2],
    /// This block's size, the last's and the next's (0 the whole frame).
    size: [usize; 3],
    /// Whether the next block says all three.
    anew: bool,
    seed: u32,
    turn: u16,
    /// The held bits: from, to.
    from: usize,
    to: usize,
    /// Where this packet's second frame starts, for the frame that began in
    /// the last one.
    second: Option<usize>,
    /// What the bits' places are off by from the packet's bytes.
    skew: usize,
    /// Frames still to come from this packet, and whether they are lost.
    left: usize,
    lost: bool,
    /// Professional's own.
    pro: pro::State,
    lossless: lossless::State,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// A decoder with no song: [`Self::start`] it.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            c: Config {
                second: true,
                channels: 1,
                rate: 44_100,
                speed: 64_000,
                block: 0,
                flags: 0,
                pro: None,
                lossless: None,
            },
            shapes: [NO_SHAPE; SIZES],
            sizes: 0,
            noisy: false,
            book: 0,
            place: 0,
            scales: [NO_SCALES; 2],
            size: [0; 3],
            anew: true,
            seed: 1,
            turn: 0,
            from: 0,
            to: 0,
            second: None,
            skew: 0,
            left: 0,
            lost: false,
            pro: pro::State::new(),
            lossless: lossless::State::new(),
        }
    }

    /// The song it plays.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.c
    }

    /// Starts a song: its bands, and its tables into `room` ([`ROOM`]
    /// words).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn start(&mut self, room: &mut [i32], c: Config) {
        *self = Self::new();
        self.c = c;
        if let Some(pro) = c.pro {
            return self.pro.start(room, pro);
        }
        if let Some(c) = c.lossless {
            return self.lossless.start(c);
        }
        let Some((_, r)) = Room::of(room) else {
            return;
        };
        let (bits, frame) = (c.frame_bits(), c.frame());
        self.sizes = 1;
        if c.flags & 4 != 0 {
            let more = if c.speed as usize / c.channels >= 32_000 {
                2
            } else {
                0
            };
            let n = usize::from(c.flags >> 3 & 3) + 1 + more;
            self.sizes = n.min(bits as usize - 7) + 1;
        }
        // Bits a sample, in billionths: a channel's, and more for a pair.
        // (FFmpeg's fractions fall just short of two limits met exactly)
        let one = u64::from(c.speed) * 1_000_000_000 / (c.channels as u64 * u64::from(c.rate));
        let pair = match (c.channels, one) {
            (1, 1_160_000_000) => one - 1,
            (2, 450_000_000) => 720_000_000 - 1,
            (1, _) => one,
            _ => one * 8 / 5,
        };
        let bytes = (2 * u64::from(c.speed) * frame as u64 / (8 * c.channels as u64)
            + u64::from(c.rate))
            / (2 * u64::from(c.rate));
        self.place = bytes.max(1).ilog2() + 5;
        // From which part of the sound (in hundredths) a band may be noise.
        let known = [44_100, 22_050, 16_000, 11_025, 8_000];
        let near = known.into_iter().find(|&r| c.rate >= r);
        let above = match near.filter(|_| c.second).unwrap_or(c.rate) {
            44_100 if pair >= 610_000_000 => None,
            44_100 => Some(40),
            22_050 if pair >= 1_160_000_000 => None,
            22_050 if pair >= 720_000_000 => Some(70),
            22_050 => Some(60),
            16_000 if one > 500_000_000 => Some(50),
            16_000 => Some(30),
            11_025 => Some(70),
            8_000 if one <= 625_000_000 => Some(50),
            8_000 if one > 750_000_000 => None,
            8_000 => Some(65),
            _ if one >= 800_000_000 => Some(75),
            _ if one >= 600_000_000 => Some(60),
            _ => Some(50),
        };
        self.noisy = above.is_some();
        self.book = match pair {
            0..720_000_000 if c.rate >= 32_000 => 0,
            720_000_000..1_160_000_000 if c.rate >= 32_000 => 2,
            _ => 4,
        };
        for (k, shape) in self.shapes.iter_mut().enumerate().take(self.sizes) {
            let len = frame >> k;
            shape.end = (frame - frame * 9 / 100) >> k;
            shape.noisy = (len * above.unwrap_or(100) + 50) / 100;
            Self::bands(&c, len, shape);
        }
        for (k, first) in r.first.iter_mut().enumerate() {
            look(self.book + k, first);
        }
        mdct::roots(frame / 2, &mut r.roots[..frame / 2]);
        for k in 0..self.sizes {
            let (at, len) = (part(frame, k), frame >> k);
            mdct::twiddles(2 * len, &mut r.twiddles[at..at + len]);
            for (i, w) in r.windows[at..at + len].iter_mut().enumerate() {
                let turn = (2 * i as u64 + 1) << 32 >> (bits as usize - k + 3);
                *w = mdct::sin_cos(turn as u32).0;
            }
        }
        r.ring.as_flattened_mut().fill(0);
    }

    /// The bands of blocks of `len` lines.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn bands(c: &Config, len: usize, s: &mut Shape) {
        let table = match c.rate {
            44_100.. => &BANDS_44100,
            32_000.. => &BANDS_32000,
            _ => &BANDS_22050,
        };
        let fixed = [128, 256, 512].iter().position(|&n| n == len);
        if let Some(k) = fixed.filter(|_| c.second && c.rate >= 22_050) {
            for (to, &n) in s.bands.iter_mut().zip(&table[BANDS * k..]) {
                *to = n.into();
                s.count += usize::from(n > 0);
            }
        } else {
            let (mut last, rate) = (0, c.rate as usize);
            for f in CRITICAL {
                let twice = len * 2 * usize::from(f);
                let to = if c.second {
                    (twice + 2 * rate) / (4 * rate) * 4
                } else {
                    (twice + rate / 2) / rate
                };
                let to = to.min(len);
                if to > last || !c.second {
                    s.bands[s.count] = (to - last) as u16;
                    s.count += 1;
                }
                last = to;
                if to == len {
                    break;
                }
            }
        }
        let mut at = 0;
        for &n in &s.bands[..s.count] {
            let from = at.max(s.noisy);
            at += usize::from(n);
            let to = at.min(s.end);
            if to > from && s.highs < HIGH {
                s.high[s.highs] = (to - from) as u16;
                s.highs += 1;
            }
        }
    }

    /// Forgets the sound so far: after a jump in the song.
    pub fn reset(&mut self, room: &mut [i32]) {
        if self.c.pro.is_some() {
            return self.pro.reset(room);
        }
        if self.c.lossless.is_some() {
            return self.lossless.reset();
        }
        (self.from, self.to, self.left, self.second) = (0, 0, 0, None);
        self.anew = self.c.joined();
        if let Some((_, r)) = Room::of(room) {
            r.ring.as_flattened_mut().fill(0);
        }
    }

    /// Takes the song's next packet; how many frames it ends, each to be
    /// asked for with [`Self::frame`] before the next packet.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn packet(&mut self, room: &mut [i32], b: &[u8]) -> usize {
        if self.c.pro.is_some() {
            return self.pro.packet(room, b);
        }
        if self.c.lossless.is_some() {
            return self.lossless.packet(room, b);
        }
        self.left = 0;
        let Some((held, _)) = Room::of(room) else {
            return 0;
        };
        let Some(b) = b.get(..self.c.block).filter(|b| !b.is_empty()) else {
            return 0;
        };
        // What is left of the last one, moved to the front by whole words.
        let keep = self.from / 32;
        held.copy_within(keep..self.to.div_ceil(32), 0);
        self.from -= 32 * keep;
        self.to -= 32 * keep;
        self.lost = false;
        if self.to.div_ceil(32) + b.len() / 4 + 3 > HELD {
            // (a frame longer than any there is)
            (self.from, self.to) = (0, 0);
        }
        let (mut frames, mut skip, mut start) = (1, 0, None);
        if self.c.joined() {
            let head = u32::from_be_bytes(core::array::from_fn(|k| b.get(k).copied().unwrap_or(0)));
            frames = head as usize >> 24 & 15;
            let place = (head << 8 >> (32 - self.place)) as usize;
            skip = 8 + self.place as usize;
            if skip + place > 8 * b.len() {
                // (nothing in it can be trusted)
                (self.from, self.to) = (0, 0);
                self.left = frames;
                self.lost = true;
                return frames;
            }
            if self.from == self.to {
                // the frame before this packet's first whole one is lost
                (self.from, self.to) = (0, 0);
                frames = frames.saturating_sub(1);
            }
            start = Some(place);
        } else {
            (self.from, self.to) = (0, 0);
        }
        let empty = self.from == self.to;
        let base = self.to;
        for (k, &v) in b.iter().enumerate().skip(skip / 8) {
            let (mut v, mut n) = (u32::from(v), 8);
            if k == skip / 8 {
                n -= skip % 8;
                v &= 0xFF >> (skip % 8);
            }
            let (w, s) = (self.to / 32, self.to % 32);
            let v = u64::from(v) << (64 - s - n);
            if s == 0 {
                held[w] = 0;
            }
            held[w] |= (v >> 32) as i32;
            held[w + 1] = v as i32;
            self.to += n;
        }
        if let Some(place) = start {
            self.second = Some(base + place);
            if empty {
                self.skew = skip % 8;
                self.from = base + place;
                self.second = None;
                self.anew = true;
            }
        } else {
            self.skew = 0;
        }
        self.left = frames;
        frames
    }

    /// Whether the last frame asked for was none: the packet had no more.
    /// ([`Self::packet`] can't always tell how many it ends, and says
    /// [`usize::MAX`] then; after the song's last one, an empty packet ends
    /// what is left.)
    #[must_use]
    pub const fn over(&self) -> bool {
        self.c.lossless.is_some() && self.lossless.over
    }

    /// The packet's next frame into `room`, to be fetched with
    /// [`Self::out16`]; `false` for a damaged one, which is silent.
    #[inline(never)]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub fn frame(&mut self, room: &mut [i32]) -> bool {
        if self.c.pro.is_some() {
            return self.pro.frame(room);
        }
        if self.c.lossless.is_some() {
            return self.lossless.frame(room);
        }
        let Some((held, mut r)) = Room::of(room) else {
            return false;
        };
        if self.left == 0 {
            self.lost = true;
        }
        self.left = self.left.saturating_sub(1);
        if !self.lost && self.blocks(held, &mut r).is_err() {
            self.lost = true;
            (self.from, self.to, self.second) = (0, 0, None);
        }
        if self.lost {
            r.ring.as_flattened_mut().fill(0);
            r.pcm.fill(0);
        }
        !self.lost
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn blocks(&mut self, held: &[i32], r: &mut Room<'_>) -> Result<(), Bad> {
        let (mut at, frame) = (0, self.c.frame());
        while at < frame {
            at += self.block(held, r, at)?;
        }
        // The frame that began in the last packet: the next one's place is
        // told, and may be a few bits on.
        if let Some(place) = self.second.take() {
            self.skew = (self.skew + (8 + self.place as usize)) % 8;
            self.from = place;
            self.anew = true;
        }
        if self.from > self.to {
            return Err(Bad);
        }
        Ok(())
    }

    /// The block at sample `at` of the frame; its length.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn block(&mut self, held: &[i32], r: &mut Room<'_>, at: usize) -> Result<usize, Bad> {
        let mut b = Bits {
            words: held,
            at: self.from,
            end: self.to,
        };
        let frame = self.c.frame();
        if self.sizes > 1 {
            let n = (self.sizes - 1).ilog2() + 1;
            let mut next = || {
                let v = b.get(n) as usize;
                if v < self.sizes { Ok(v) } else { Err(Bad) }
            };
            let [now, _, after] = self.size;
            let (last, now) = if core::mem::take(&mut self.anew) {
                (next()?, next()?)
            } else {
                (now, after)
            };
            self.size = [now, last, next()?];
        }
        let size = self.size[0];
        let len = frame >> size;
        if at + len > frame {
            return Err(Bad);
        }
        let channels = self.c.channels;
        let sums = channels == 2 && b.flag();
        let mut coded = [false; 2];
        for c in &mut coded[..channels] {
            *c = b.flag();
        }
        if coded != [false; 2] {
            let shift = self.spectrum(&mut b, r, size, &coded[..channels], sums)?;
            // (a sum left out is silence, a difference is no difference)
            if sums && coded[1] {
                if !coded[0] {
                    r.lines[0][..len].fill(0);
                    coded[0] = true;
                }
                let (left, right) = r.lines.split_at_mut(1);
                for (l, r) in left[0][..len].iter_mut().zip(&mut right[0]) {
                    (*l, *r) = (*l + *r, *l - *r);
                }
            }
            for ch in 0..channels {
                if coded[ch] {
                    let up = lift(&mut r.lines[ch][..len]);
                    let part = part(frame, size);
                    let tw = &r.twiddles[part..part + len];
                    let made = &mut r.made[..2 * len];
                    mdct::imdct(
                        &r.lines[ch][..len],
                        r.work,
                        made,
                        tw,
                        &r.roots[..frame / 2],
                        frame / 2,
                        shift - up,
                    );
                } else if ch == 0 || !sums {
                    r.made[..2 * len].fill(0);
                }
                self.overlap(r, ch, at, len);
            }
        } else {
            self.from = b.at;
            r.made[..2 * len].fill(0);
            for ch in 0..channels {
                self.overlap(r, ch, at, len);
            }
        }
        Ok(len)
    }

    /// One channel's block under its window into the ring, and the samples
    /// it finishes out.
    #[inline(never)]
    fn overlap(&self, r: &mut Room<'_>, ch: usize, at: usize, len: usize) {
        let frame = self.c.frame();
        let ring = &mut r.ring[ch][..frame];
        // Four walks at once, more than the cache holds: each line is asked
        // for two before its use, in time with the sums (31 % of a film's
        // sound went here on the X51v, nearly all of it waiting, 2026-12-31).
        const AHEAD: usize = 16;
        // (a word is a pair; one channel is both ears')
        let mut out = |at: usize, v: i32| {
            if at.is_multiple_of(8) {
                soon(r.pcm, at + AHEAD);
            }
            if let Some(p) = r.pcm.get_mut(at).filter(|_| at < frame) {
                // (this transform's sound is upside down)
                let v = (((1 << (OUT - 1)) - v.max(-i32::MAX / 2)) >> OUT).clamp(-32_768, 32_767);
                *p = if ch == 0 {
                    v & 0xFFFF
                } else {
                    *p & 0xFFFF | v << 16
                };
            }
        };
        if at == 0 {
            // what the last frame finished of this one
            let done = frame / 2 - (len.min(frame >> self.size[1])) / 2;
            for (k, &v) in ring[..done].iter().enumerate() {
                out(k, v);
            }
        }
        let start = frame / 2 + at - len / 2;
        let mask = frame - 1;
        let (left, right) = r.made[..2 * len].split_at(len);
        let edge = |other: usize| {
            let n = len.min(frame >> other);
            let part = part(frame, other.max(self.size[0]));
            (n, (len - n) / 2, &r.windows[part..part + n])
        };
        let (n, flat, window) = edge(self.size[1]);
        for (k, (&v, &w)) in left[flat..].iter().zip(window).enumerate() {
            if k % 8 == 0 {
                soon(left, flat + k + AHEAD);
                soon(window, k + AHEAD);
            }
            let k = start + flat + k;
            if k.is_multiple_of(8) {
                soon(ring, (k + AHEAD) & mask);
            }
            out(k, ring[k & mask].saturating_add(mdct::mulq31(v, w)));
            if k >= frame {
                ring[k & mask] = ring[k & mask].saturating_add(mdct::mulq31(v, w));
            }
        }
        for (k, &v) in left.iter().enumerate().skip(flat + n) {
            out(start + k, v);
            if start + k >= frame {
                ring[(start + k) & mask] = v;
            }
        }
        let (n, flat, window) = edge(self.size[2]);
        let start = start + len;
        for (k, &v) in right[..flat].iter().enumerate() {
            out(start + k, v);
            ring[(start + k) & mask] = v;
        }
        let falling = right[flat..].iter().zip(window.iter().rev());
        for (k, (&v, &w)) in falling.enumerate() {
            if k % 8 == 0 {
                soon(right, flat + k + AHEAD);
                soon(window, n.saturating_sub(k + AHEAD));
                soon(ring, (start + flat + k + AHEAD) & mask);
            }
            ring[(start + flat + k) & mask] = mdct::mulq31(v, w);
        }
        for k in flat + n..len {
            ring[(start + k) & mask] = 0;
        }
    }

    /// A block's lines, every coded channel's in one scale; the shift that
    /// makes them sound.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn spectrum(
        &mut self,
        b: &mut Bits<'_>,
        r: &mut Room<'_>,
        size: usize,
        coded: &[bool],
        sums: bool,
    ) -> Result<i32, Bad> {
        let len = self.c.frame() >> size;
        let mut gain = 1;
        loop {
            let v = b.get(7);
            gain += v as i32;
            if b.at > b.end || gain > 2_000 {
                return Err(Bad);
            }
            if v != 127 {
                break;
            }
        }
        let wide = match gain {
            ..15 => 13,
            15..32 => 12,
            32..40 => 11,
            40..45 => 10,
            _ => 9,
        };
        let far = self.c.frame_bits();
        let shape = self.shapes[size];
        let low = if self.c.second { 0 } else { 3 };
        let mut count = [shape.end - low; 2];
        let mut loud = [[Loud::default(); HIGH]; 2];
        if self.noisy {
            for (ch, _) in coded.iter().enumerate().filter(|c| *c.1) {
                for (l, &n) in loud[ch].iter_mut().zip(&shape.high[..shape.highs]) {
                    l.noise = b.flag();
                    if l.noise {
                        count[ch] -= usize::from(n);
                    }
                }
            }
            for (ch, _) in coded.iter().enumerate().filter(|c| *c.1) {
                let mut last = None;
                for l in loud[ch].iter_mut().filter(|l| l.noise) {
                    l.gain = match last {
                        None => b.get(7) as i32 - 19,
                        Some(v) => v + b.walk(&GAINS, 0, 0) as i32 - 18,
                    };
                    last = Some(l.gain);
                }
            }
        }
        if size == 0 || b.flag() {
            for (ch, _) in coded.iter().enumerate().filter(|c| *c.1) {
                self.curve(b, r, ch, size)?;
            }
        }
        // The loudest line of all, for the scale.
        let mut most = 0;
        for (ch, &sent) in coded.iter().enumerate() {
            if sent {
                if !self.scales[ch].known {
                    return Err(Bad);
                }
                let second = usize::from(ch == 1 && sums);
                let lines = &mut r.lines[ch][..len];
                let book = self.book + second;
                most |= read(b, book, &r.first[second], lines, count[ch], [wide, far])?;
            }
            if !self.c.second && self.c.channels == 2 {
                b.at = (b.at + self.skew).next_multiple_of(8) - self.skew;
            }
        }
        self.from = b.at;
        // The gain, and the old transform's own scale, as one power of two.
        let half = if self.c.second {
            0
        } else {
            i64::from(len.ilog2() - 1) << 31
        };
        let (gain_part, gain_whole) = power(4 * gain, half);
        let mut most_bits = 32 - ((most << LINE) as u32 | 0xFFFF).leading_zeros() as i32;
        let mut noise = [[(0, 0); HIGH]; 2];
        for (ch, _) in coded.iter().enumerate().filter(|c| *c.1) {
            self.shape_curve(r, ch, size, gain_part);
            if loud[ch].iter().any(|l| l.noise) {
                let powers = &mut noise[ch];
                self.powers(&r.made[ch * FRAME..], ch, size, &loud[ch], powers, gain);
                for &(_, whole) in powers.iter().filter(|p| p.0 != 0) {
                    most_bits = most_bits.max(whole + 19);
                }
            }
        }
        // Every line then is 2^30 at most (half that before a sum): the
        // transform's stages halve, so it fits as it is, turned or not.
        let scale = most_bits + i32::from(sums);
        for (ch, _) in coded.iter().enumerate().filter(|c| *c.1) {
            self.fill(r, ch, size, &loud[ch], &noise[ch], scale);
        }
        Ok(scale + gain_whole + OUT - LINE - CURVE - (len.ilog2() as i32 - 1))
    }

    /// Reads a channel's curve.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn curve(
        &mut self,
        b: &mut Bits<'_>,
        r: &mut Room<'_>,
        ch: usize,
        size: usize,
    ) -> Result<(), Bad> {
        let s = &mut self.scales[ch];
        s.size = size;
        s.known = false;
        if self.c.own_scales() {
            let shape = &self.shapes[size];
            let mut step = 36 + 60;
            s.top = 0;
            for (k, at) in s.at[..shape.count].iter_mut().enumerate() {
                if k == 0 && !self.c.second {
                    step = b.get(5) as i32 + 10 + 60;
                } else {
                    step += b.walk(&STEPS, 0, 0) as i32 - 60;
                }
                if !(0..156).contains(&step) {
                    return Err(Bad);
                }
                *at = step as u8;
                s.top = s.top.max(step as u32);
            }
        } else {
            for (k, at) in s.at[..10].iter_mut().enumerate() {
                *at = b.get(if k == 0 || k >= 8 { 3 } else { 4 }) as u8;
            }
            let len = self.c.frame() >> size;
            let made = &mut r.made[..len];
            old_curve(&s.at, len, 1, made);
            s.top = made.iter().fold(1, |m, &v| m.max(v as u32));
        }
        s.known = true;
        Ok(())
    }

    /// A channel's curve into `r.made`, its top at `gain` (Q29): a value a
    /// line of the block, or a value a line of the shorter block it was sent
    /// for.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn shape_curve(&self, r: &mut Room<'_>, ch: usize, size: usize, gain: i32) {
        let (s, frame) = (&self.scales[ch], self.c.frame());
        let shift = size.saturating_sub(s.size);
        let made = &mut r.made[ch * FRAME..][..frame >> size.max(s.size)];
        if self.c.own_scales() {
            let shape = &self.shapes[s.size];
            let mut at = 0;
            for (&n, &step) in shape.bands[..shape.count].iter().zip(&s.at) {
                let (part, whole) = power(5 * (i32::from(step) - s.top as i32), 0);
                let v = (i64::from(part) * i64::from(gain)) >> (CURVE - whole).min(63);
                let from = usize::div_ceil(at, 1 << shift).min(made.len());
                at += usize::from(n);
                let to = usize::div_ceil(at, 1 << shift).min(made.len());
                made[from..to].fill(v as i32);
            }
        } else {
            old_curve(&s.at, frame >> s.size, 1 << shift, made);
            let by = (u64::from(gain as u32) << 31) / u64::from(s.top.max(1));
            for v in made {
                *v = ((*v as u64 * by) >> 31) as i32;
            }
        }
    }

    /// Where a line's value is in the curve: a curve sent for shorter blocks
    /// is stretched, each band's start rounded down.
    fn at(&self, ch: usize, size: usize) -> u32 {
        self.scales[ch].size.saturating_sub(size) as u32
    }

    /// How loud each band of noise is over the curve, a power of two apart
    /// (Q29).
    #[cfg_attr(target_os = "none", optimize(size))]
    fn powers(
        &self,
        curve: &[i32],
        ch: usize,
        size: usize,
        loud: &[Loud; HIGH],
        out: &mut [(i32, i32); HIGH],
        gain: i32,
    ) {
        let shape = &self.shapes[size];
        let shift = self.at(ch, size);
        let top = (self.c.frame() >> size >> shift) - 1;
        let mut from = shape.noisy >> shift;
        let mut last = (0, 0);
        for ((&n, l), out) in shape.high[..shape.highs].iter().zip(loud).zip(&mut *out) {
            let n = usize::from(n);
            if l.noise {
                let sum: u64 = (0..n)
                    .map(|i| {
                        let v = curve[(from + (i >> shift)).min(top)] as u64;
                        (v * v) >> 11
                    })
                    .sum();
                // its root, 31 bits and a power of two
                let v = (sum / n as u64).max(1);
                let up = v.leading_zeros() & !1;
                last = ((v << up).isqrt() as i64, up as i32 / 2);
                *out = (last.0 as i32, last.1);
            }
            from += n >> shift;
        }
        for (l, out) in loud.iter().zip(out).filter(|p| p.0.noise) {
            let (part, whole) = power(4 * (l.gain - gain), 0);
            // (a root is 2^31 to 2^32, so their ratio 1/2 to 2)
            let ratio = (i64::from(out.0 as u32) << 28) / (last.0).max(1);
            let v = (ratio * i64::from(part)) >> 29;
            *out = (v as i32, whole + last.1 - out.1 + 1);
        }
    }

    /// The lines read, spread to their places, under the curve and with the
    /// noise.
    #[inline(never)]
    fn fill(
        &mut self,
        r: &mut Room<'_>,
        ch: usize,
        size: usize,
        loud: &[Loud; HIGH],
        powers: &[(i32, i32); HIGH],
        scale: i32,
    ) {
        let shape = self.shapes[size];
        let len = self.c.frame() >> size;
        let low = if self.c.second { 0 } else { 3 };
        let shift = self.at(ch, size);
        let (lines, curve) = (
            &mut r.lines[ch][..len],
            &r.made[ch * FRAME..][..len >> shift],
        );
        let top = curve.len() - 1;
        if !self.noisy {
            // (FFmpeg starts WMA 1's curve at the first line sent; Windows'
            // decoder agrees with this)
            lines.copy_within(..shape.end - low, low);
            lines[..low].fill(0);
            lines[shape.end..].fill(0);
            if shift == 0 {
                for (v, &c) in lines.iter_mut().zip(curve) {
                    *v = ((i64::from(*v << LINE) * i64::from(c)) >> scale) as i32;
                }
            } else {
                for (i, v) in lines.iter_mut().enumerate() {
                    *v = ((i64::from(*v << LINE) * i64::from(curve[i >> shift])) >> scale) as i32;
                }
            }
            return;
        }
        // From the last band back, each to its place.
        let highs = &shape.high[..shape.highs];
        let mut to = shape.end;
        let mut sent = highs.iter().zip(loud).filter(|h| !h.1.noise);
        let mut from = shape.noisy - low + sent.by_ref().map(|h| usize::from(*h.0)).sum::<usize>();
        lines[to..].fill(0);
        for (&n, l) in highs.iter().zip(loud).rev() {
            let n = usize::from(n);
            to -= n;
            if !l.noise {
                from -= n;
                lines.copy_within(from..from + n, to);
            }
        }
        lines.copy_within(..shape.noisy - low, low);
        lines[..low].fill(0);
        // (with its own scales the noise is half as loud)
        let level = if self.c.own_scales() { 9_081 } else { 18_162 };
        let mut noise = Noise {
            seed: self.seed,
            turn: self.turn,
        };
        let line = |v: i32, n: i32, c: i32| {
            let n = ((i64::from(n) * i64::from(level) + (1 << 31)) >> 32) as i32;
            ((i64::from((v << LINE) + n) * i64::from(c)) >> scale) as i32
        };
        for (i, v) in lines[..low].iter_mut().enumerate() {
            *v = line(0, noise.next(), curve[i >> shift]);
        }
        let mut at = low;
        let mut from = low >> shift;
        let mut last = curve[0];
        let bands = core::iter::once((shape.noisy - low, false, (0, 0))).chain(
            highs
                .iter()
                .zip(loud)
                .zip(powers)
                .map(|((&n, l), &p)| (n.into(), l.noise, p)),
        );
        for (n, is_noise, (part, whole)) in bands {
            let to = (at + n).min(len);
            let row = lines[at..to].iter_mut().enumerate();
            let value = |i: usize| curve[(from + (i >> shift)).min(top)];
            if is_noise {
                // (the root of 3 in Q30: noise from -1 to 1 of power 1)
                let part = (i64::from(part) * 1_859_775_393) >> 30;
                let down = scale + CURVE - LINE - whole;
                for (i, v) in row {
                    let n = (i64::from(noise.next()) * i64::from(value(i))) >> 31;
                    *v = ((n * part) >> down.clamp(0, 63)) as i32;
                }
            } else {
                for (i, v) in row {
                    *v = line(*v, noise.next(), value(i));
                }
            }
            from += n >> shift;
            last = curve[from.saturating_sub(1).min(top)];
            at = to;
        }
        for v in &mut lines[at..] {
            *v = line(0, noise.next(), last);
        }
        (self.seed, self.turn) = (noise.seed, noise.turn);
    }

    /// The frame's samples from `from` on into `pcm`, `n` of them.
    pub fn out16(&self, room: &[i32], from: usize, pcm: [&mut [i16]; 2], n: usize) {
        if self.c.pro.is_some() {
            return self.pro.out16(room, from, pcm, n);
        }
        if self.c.lossless.is_some() {
            return self.lossless.out16(room, from, pcm, n);
        }
        let at = HELD + 11 * FRAME;
        let Some(made) = room.get(at..at + FRAME).and_then(|p| p.get(from..)) else {
            return;
        };
        let [left, right] = pcm;
        // (a line of each at a time, asked for before it is written)
        let high = if self.c.channels == 2 { 16 } else { 0 };
        let (left, right) = (left.chunks_mut(16), right.chunks_mut(16));
        for ((v, l), r) in made[..n.min(made.len())].chunks(16).zip(left).zip(right) {
            soon(v, 32);
            soon(v, 40);
            soon(l, 32);
            soon(r, 32);
            for ((&v, l), r) in v.iter().zip(l).zip(r) {
                *l = v as i16;
                *r = (v >> high) as i16;
            }
        }
    }
}

/// Lifts a block's lines to 2^29 and more, so a quiet one keeps its bits
/// through the transform's halvings; by how many powers of two.
fn lift(lines: &mut [i32]) -> i32 {
    let all = lines.iter().fold(0, |all, &v| all | (v ^ (v >> 31)));
    let up = (all | 1).leading_zeros() as i32 - 2;
    if up > 0 {
        for v in lines {
            *v <<= up;
        }
    }
    up.max(0)
}

struct Noise {
    seed: u32,
    turn: u16,
}

impl Noise {
    #[inline]
    fn next(&mut self) -> i32 {
        self.seed = self.seed.wrapping_mul(314_159).wrapping_add(1);
        let v = self.seed as i32;
        self.turn += 1;
        if self.turn == NOISE {
            (self.seed, self.turn) = (1, 0);
        }
        v
    }
}

/// `x` by a polynomial, its highest power first (`q` fraction bits both).
fn poly(coef: &[i32; 8], x: i32, q: u32) -> i32 {
    coef.iter().fold(0, |sum, &c| {
        ((i64::from(sum) * i64::from(x)) >> q) as i32 + c
    })
}

/// 10^(`eightieths` / 80) x 2^`more` (Q32): the part from 1 to 2 (Q29), and
/// the power of two.
#[cfg_attr(target_os = "none", optimize(size))]
fn power(eightieths: i32, more: i64) -> (i32, i32) {
    let v = i64::from(eightieths) * STEP + more;
    let x = ((v as u32) >> 3) as i32 - (1 << 28);
    (poly(&POW2, x, 29), (v >> 32) as i32)
}

/// The old curve's values (Q16) for a block of `len` lines, every
/// `stride`-th from 0: x^(-1/4) of what ten places on a circle say, as
/// Vorbis' first floors are. (FFmpeg gives a short block only the first part
/// of a whole frame's; held to Windows' decoder, it spans the block.)
#[cfg_attr(target_os = "none", optimize(size))]
fn old_curve(choices: &[u8; BANDS], len: usize, stride: usize, out: &mut [i32]) {
    let places: [i32; 10] = core::array::from_fn(|k| {
        let row = if k == 0 {
            0
        } else {
            (16 * k - 8).min(120 + 8 * k.saturating_sub(8))
        };
        CURVES[(row + usize::from(choices[k])).min(CURVES.len() - 1)]
    });
    // cos and sin of each line's angle, turned on from the last
    let turn = ((stride as u64) << 31) / len as u64;
    let (s, c) = mdct::sin_cos(turn as u32);
    let (mut sin, mut cos) = (0, i32::MAX);
    for v in out {
        let w = ((i64::from(cos) + 2) >> 2) as i32;
        let product = |odd: usize| {
            // 1/2 x (w - place) x ... : 31 bits and a power of two
            let (mut p, mut e) = (1i64 << 30, -31);
            for &at in places.iter().skip(odd).step_by(2) {
                p *= i64::from(w - at);
                let down = 33 - (p.unsigned_abs() | 1).leading_zeros() as i32;
                p = if down > 0 { p >> down } else { p << -down };
                e += down - 28;
            }
            let ends = if odd == 1 {
                (2 << 28) - w
            } else {
                (2 << 28) + w
            };
            let square = ((p * p) >> 31) as u64 * ends.max(0) as u64;
            (square, 2 * e + 31 - 28)
        };
        let (a, b) = (product(0), product(1));
        let (big, small) = if a.1 > b.1 { (a, b) } else { (b, a) };
        let sum = (big.0 >> 1) + (small.0 >> 1 >> (big.1 - small.1).min(63));
        let up = (sum | 1).leading_zeros() as i32;
        // sum is x (1 to 2) times 2^whole
        let whole = big.1 + 1 + 63 - up;
        let x = ((sum | 1) << up >> 33) as i32 - (3 << 29);
        let root = i64::from(poly(&ROOT4, x, 30));
        let root = (root * i64::from(POW2_QUARTER[(whole & 3) as usize])) >> 30;
        let down = 14 + (whole >> 2);
        *v = mdct::shl(root, -down).max(1);
        (sin, cos) = (
            mdct::mulq31(sin, c).saturating_add(mdct::mulq31(cos, s)),
            mdct::mulq31(cos, c).saturating_sub(mdct::mulq31(sin, s)),
        );
    }
}

/// A looked-up code is its length, the lines passed over x 32 and how loud
/// x 2^14 (0: the end); or this and the first entry of a longer one.
const LONGER: i32 = i32::MIN;
/// A line sent as it is.
const PLAIN: i32 = 1 << 30;

fn book(k: usize) -> &'static [u16] {
    &BOOKS[usize::from(BOOK_AT[k])..usize::from(BOOK_AT[k + 1])]
}

/// What a symbol says: lines passed over x 32 and how loud x 2^14.
fn meaning(k: usize, symbol: usize) -> i32 {
    let Some(mut run) = symbol.checked_sub(2) else {
        return if symbol == 0 { PLAIN } else { 0 };
    };
    let runs = &RUNS[usize::from(RUNS_AT[k])..usize::from(RUNS_AT[k + 1])];
    let mut level = 1;
    for &n in runs {
        let n = usize::from(n);
        if run < n {
            return (run << 5 | level << 14) as i32;
        }
        run -= n;
        level += 1;
    }
    ((level + run) << 14) as i32
}

/// Makes book `k`'s lookup by a code's first nine bits.
#[cfg_attr(target_os = "none", optimize(size))]
fn look(k: usize, first: &mut [i32; 512]) {
    let (mut code, mut done) = (0u64, 0);
    for (at, &leaf) in book(k).iter().enumerate() {
        let n = usize::from(leaf % 32);
        let next = code + (1 << (32 - n));
        let v = if n > 9 {
            LONGER | at as i32
        } else {
            meaning(k, usize::from(leaf / 32)) | n as i32
        };
        // (of the longer ones with the same nine bits, the first)
        while done < 512 && (done as u64) << 23 < next {
            first[done] = v;
            done += 1;
        }
        code = next;
    }
}

/// Reads up to `count` lines; all the levels' bits, or-ed.
#[inline(never)]
fn read(
    b: &mut Bits<'_>,
    k: usize,
    first: &[i32; 512],
    lines: &mut [i32],
    count: usize,
    [wide, far]: [u32; 2],
) -> Result<i32, Bad> {
    lines.fill(0);
    // (a run a damaged file sends past the end wraps; the frame is dropped)
    let mask = lines.len() - 1;
    let (mut at, mut most) = (0, 0);
    while at < count {
        let v = b.peek();
        let mut e = first[(v >> 23) as usize];
        if e < 0 {
            let symbol = b.walk(book(k), (e & 0xFFFF) as usize, v >> 23 << 23);
            e = meaning(k, symbol);
        } else {
            b.at += (e & 31) as usize;
        }
        let level = if e & PLAIN != 0 {
            let level = b.quick(wide) as i32;
            at += b.quick(far) as usize;
            level
        } else {
            at += (e >> 5 & 511) as usize;
            e >> 14
        };
        if level == 0 && e & PLAIN == 0 {
            break;
        }
        let less = b.quick(1) as i32 - 1;
        most |= level;
        lines[at & mask] = (level ^ less) - less;
        at += 1;
    }
    if at > count { Err(Bad) } else { Ok(most) }
}

#[cfg(test)]
mod tests;
