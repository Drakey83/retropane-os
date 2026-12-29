//! Windows Media Audio Professional (coding `0x162`), one or two channels up
//! to 48 kHz: the sound of many `.wmv` films, and songs of 128 kbit/s and
//! more (ADR-0042 amendment B11).
//!
//! How it works is read from FFmpeg's decoder (`wmaprodec.c` of release 7.1,
//! by Sascha Sommer and others, LGPL 2.1 or later; the notice is in
//! `tables.rs`), written anew in whole numbers. Nothing of it is
//! Microsoft's.
//!
//! **What FFmpeg does:** floating point; each book expanded into lookups of
//! 4 KB and more; each frame copied out of its packets before it is read.
//! **Here:** the songs' bits stay in one run, as WMA 2's do; a code is found
//! by its first eight bits (3.5 KB for all seven books); a band's loudness
//! is one power of ten in two parts, so the quiet keeps its bits; and it all
//! works in the block the other sounds' decoders are lent.
//!
//! Not here: three channels and more, frames of 4,096 samples (96 kHz), and
//! frames without their length. [`Pro::new`] says none for them.

use crate::{Bad, Bits, FRAME, OUT, ROOM, lift, part, power};
use rp_mdct as mdct;

mod tables;

/// More follows the code; nothing follows.
const ESCAPE: u16 = 0xFFFF;
const END: u16 = 0xFFFE;
/// Block sizes, tiles a frame, bands.
const SIZES: usize = 6;
const TILES: usize = 32;
const BANDS: usize = 29;
const BOOKS: usize = 7;
/// The lent words that hold the song's bits.
const HELD: usize = ROOM - 13 * FRAME;
/// The longest packet taken (bytes): Windows' own encoder makes 20,434.
const LONGEST: usize = 21_000;

/// A code book: every code's length in the codes' order, and what it says.
struct Book<const N: usize> {
    lens: [u8; N],
    says: [u16; N],
}

/// A book with the place of each first eight bits.
#[derive(Clone, Copy)]
struct Look<'a> {
    lens: &'static [u8],
    says: &'static [u16],
    first: &'a [i32],
}

impl Look<'_> {
    /// What the next code says.
    #[inline(always)]
    fn read(&self, b: &mut Bits<'_>) -> u16 {
        let v = b.peek();
        let row = (v >> 24) as usize;
        let mut k = (self.first[row / 2] as u32 >> (16 * (row % 2)) & 0xFFFF) as usize;
        let mut n = u32::from(self.lens[k]);
        if n > 8 {
            // (the first of the codes with these eight bits starts there)
            let mut code = v >> 24 << 24;
            while v - code >= 1 << (32 - n) && k + 1 < self.lens.len() {
                code += 1 << (32 - n);
                k += 1;
                n = self.lens[k].into();
            }
        }
        b.at += n as usize;
        self.says[k]
    }
}

/// Every book.
fn books() -> [(&'static [u8], &'static [u16]); BOOKS] {
    use tables::{COEF0, COEF1, FOUR, ONE, SCALE, SCALE_RUN, TWO};
    [
        (&COEF0.lens, &COEF0.says),
        (&COEF1.lens, &COEF1.says),
        (&FOUR.lens, &FOUR.says),
        (&TWO.lens, &TWO.says),
        (&ONE.lens, &ONE.says),
        (&SCALE.lens, &SCALE.says),
        (&SCALE_RUN.lens, &SCALE_RUN.says),
    ]
}

/// The lent words' parts.
struct Room<'a> {
    roots: &'a mut [i32],
    first: &'a mut [[i32; 128]],
    twiddles: &'a mut [i32],
    windows: &'a mut [i32],
    lines: &'a mut [[i32; FRAME]],
    /// A channel's frame, and the half of the next one it began.
    sound: &'a mut [[i32; FRAME + FRAME / 2]],
    work: &'a mut [i32],
    made: &'a mut [i32],
}

/// Where the frames made lie in the lent words.
const SOUND: usize = ROOM - 3 * FRAME;

impl<'a> Room<'a> {
    fn of(words: &'a mut [i32]) -> Option<(&'a mut [i32], Self)> {
        let (held, rest) = words.get_mut(..ROOM)?.split_at_mut_checked(HELD)?;
        let (small, rest) = rest.split_at_mut_checked(FRAME)?;
        let (roots, first) = small.split_at_mut_checked(FRAME / 2)?;
        let (twiddles, rest) = rest.split_at_mut_checked(2 * FRAME)?;
        let (windows, rest) = rest.split_at_mut_checked(2 * FRAME)?;
        let (lines, rest) = rest.split_at_mut_checked(2 * FRAME)?;
        let (work, rest) = rest.split_at_mut_checked(FRAME)?;
        let (made, sound) = rest.split_at_mut_checked(2 * FRAME)?;
        let room = Self {
            roots,
            first: first.as_chunks_mut().0,
            twiddles,
            windows,
            lines: lines.as_chunks_mut().0,
            sound: sound.as_chunks_mut().0,
            work,
            made,
        };
        Some((held, room))
    }
}

/// A frame's samples as a power of two, by the rate and the flags.
pub(crate) fn frame_bits(rate: u32, flags: u16) -> Option<u32> {
    let bits = match rate {
        0..=16_000 => 9,
        16_001..=22_050 => 10,
        22_051..=48_000 => 11,
        _ => return None,
    };
    Some(match flags & 6 {
        0 => bits,
        2 => bits + 1,
        4 => bits - 1,
        _ => bits - 2,
    })
}

/// What the file says of the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pro {
    channels: usize,
    rate: u32,
    block: usize,
    /// Bits a sample had.
    deep: u32,
    flags: u16,
    /// A frame's samples, as a power of two; its block sizes.
    bits: u32,
    sizes: usize,
}

impl Pro {
    pub(crate) const NONE: Self = Self {
        channels: 1,
        rate: 44_100,
        block: 0,
        deep: 16,
        flags: 0,
        bits: 11,
        sizes: 1,
    };

    /// From the stream's channels, rate, packet size, bits a sample and
    /// flags.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn new(
        channels: usize,
        rate: u32,
        block: usize,
        deep: u16,
        flags: u16,
    ) -> Option<Self> {
        let bits = frame_bits(rate, flags)?;
        let sizes = usize::from(flags >> 3 & 7) + 1;
        let fits = (1..=2).contains(&channels)
            && rate >= 4_000
            && (32..=LONGEST).contains(&block)
            && (1..=32).contains(&deep)
            && flags & 0x40 != 0
            && 1 << bits <= FRAME
            && sizes <= SIZES
            && bits + 1 - sizes as u32 >= 6;
        fits.then_some(Self {
            channels,
            rate,
            block,
            deep: deep.into(),
            flags,
            bits,
            sizes,
        })
    }

    pub(crate) const fn frame(&self) -> usize {
        1 << self.bits
    }

    /// The bands of blocks of size `size`: where each ends, and how many.
    fn bands(&self, size: usize) -> ([u16; BANDS], usize) {
        let len = self.frame() >> size;
        let (mut out, mut n, mut last) = ([0; BANDS], 0, 0);
        for f in tables::CRITICAL {
            let to = (len * 2 * usize::from(f) / self.rate as usize + 2) & !3;
            if to > last {
                last = to.min(len);
                out[n] = last as u16;
                n += 1;
            }
            if to >= len {
                break;
            }
        }
        // (the last band ends where the block does)
        n = n.max(1);
        out[n - 1] = len as u16;
        (out, n)
    }
}

/// A channel from one block to the next.
#[derive(Clone, Copy)]
struct Channel {
    /// This frame's tiles, how many, the next, and where it starts.
    tiles: [u8; TILES],
    count: usize,
    next: usize,
    done: usize,
    /// The last block's length.
    last: usize,
    /// The bands' steps last sent, and the block size they were sent for.
    sent: [i16; BANDS],
    size: usize,
    step: i32,
    known: bool,
    /// The steps for this block.
    steps: [i16; BANDS],
    vectors: usize,
    quant: i32,
    coded: bool,
}

const NO_CHANNEL: Channel = Channel {
    tiles: [0; TILES],
    count: 0,
    next: 0,
    done: 0,
    last: FRAME,
    sent: [0; BANDS],
    size: 0,
    step: 1,
    known: false,
    steps: [0; BANDS],
    vectors: 0,
    quant: 0,
    coded: false,
};

/// A song's bits, held from one packet to the next, and its frames in them:
/// Professional's and Lossless's packets are built alike.
pub(crate) struct Run {
    /// A packet's bytes.
    pub(crate) block: usize,
    /// The held bits: from, to.
    from: usize,
    to: usize,
    /// Where this packet's own first frame starts, when one begun before
    /// ends ahead of it.
    own: Option<usize>,
    turn: u32,
    left: usize,
    /// Frames say how long they are. Where they don't, a packet's are read
    /// once the next one brings the last one's end, each saying whether
    /// another follows, and how many there are is known at the end.
    pub(crate) told: bool,
}

/// "As many as there are": frames that don't say how long they are.
pub(crate) const MANY: usize = usize::MAX;

impl Run {
    pub(crate) const fn new() -> Self {
        Self {
            block: 32,
            from: 0,
            to: 0,
            own: None,
            turn: 0,
            left: 0,
            told: true,
        }
    }

    pub(crate) fn reset(&mut self) {
        (self.from, self.to, self.left, self.own) = (0, 0, 0, None);
    }

    /// The bits of a frame's length, and of a packet's "the frame begun
    /// before goes on for".
    const fn place(&self) -> u32 {
        self.block.ilog2() + 4
    }

    /// Takes the next packet; how many frames it ends.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn packet(&mut self, held: &mut [i32], b: &[u8]) -> usize {
        self.left = 0;
        if b.is_empty() && !self.told && self.from < self.to {
            // (the song's end: what is left is whole)
            self.own = Some(self.to);
            self.left = MANY;
            return MANY;
        }
        let Some(b) = b.get(..self.block).filter(|b| b.len() >= 8) else {
            return 0;
        };
        // What is left of the last one, moved to the front by whole words.
        let keep = self.from / 32;
        held.copy_within(keep..self.to.div_ceil(32), 0);
        self.from -= 32 * keep;
        self.to -= 32 * keep;
        let place = self.place();
        let head = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let (turn, skip) = (head >> 28, 6 + place as usize);
        let before = (head << 6 >> (32 - place)) as usize;
        let before = before.min(8 * b.len() - skip);
        let follows = turn == (self.turn + 1) % 16;
        self.turn = turn;
        if !follows
            || (before == 0 && self.told)
            || self.from == self.to
            || self.to.div_ceil(32) + b.len() / 4 + 3 > held.len()
        {
            // (nothing is left, or what is has no end here)
            (self.from, self.to) = (0, 0);
        }
        let (joined, base) = (self.from != self.to, self.to);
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
        let whole = base + before == self.to;
        let mut at = base + before;
        self.own = joined.then_some(at);
        if !self.told {
            if !joined {
                self.from = at;
            } else if whole {
                // (its end may be further on still)
                self.own = None;
            } else {
                self.left = MANY;
            }
            return self.left;
        }
        if joined {
            if whole && self.length(held, self.from, self.to).is_none() {
                // The frame goes on in the next packet too.
                self.own = None;
                return 0;
            }
            self.left = 1;
        } else {
            self.from = at;
        }
        // Each says its length, and with its last bit whether one follows.
        while let Some(n) = self.length(held, at, self.to) {
            self.left += 1;
            at += n;
            let mut last = Bits {
                words: held,
                at: at - 1,
                end: self.to,
            };
            if !last.flag() {
                break;
            }
        }
        self.left
    }

    /// The length of the frame at `at`, when it is all there.
    fn length(&self, held: &[i32], at: usize, to: usize) -> Option<usize> {
        let place = self.place();
        if at + place as usize >= to {
            return None;
        }
        let mut b = Bits {
            words: held,
            at,
            end: to,
        };
        let n = (b.peek() >> (32 - place)) as usize;
        b.at += n;
        (n > place as usize && b.at <= to).then_some(n)
    }

    /// Where the frames that don't say how long they are may be read, from
    /// the next one's first bit.
    pub(crate) fn untold<'a>(&self, held: &'a [i32]) -> Option<Bits<'a>> {
        let end = self.own.filter(|&own| self.left > 0 && self.from < own)?;
        Some(Bits {
            words: held,
            at: self.from,
            end,
        })
    }

    /// Such a frame ended at `at`; `None`: it was the last, or damaged.
    pub(crate) fn went(&mut self, at: Option<usize>) {
        match at {
            Some(at) => self.from = at,
            None => {
                self.from = self.own.take().unwrap_or(self.to);
                self.left = 0;
            }
        }
    }

    /// The next frame's bits after its length; `None`: there is none, or it
    /// is not whole.
    pub(crate) fn next<'a>(&mut self, held: &'a [i32]) -> Option<Bits<'a>> {
        self.left = self.left.checked_sub(1)?;
        let (from, own) = (self.from, self.own.take());
        let n = self.length(held, from, own.unwrap_or(self.to));
        self.from = own.or(n.map(|n| from + n)).unwrap_or(self.to);
        n.map(|n| Bits {
            words: held,
            at: from + self.place() as usize,
            end: from + n,
        })
    }
}

/// The decoder's state from one packet to the next.
pub(crate) struct State {
    c: Pro,
    channels: [Channel; 2],
    run: Run,
}

impl State {
    pub(crate) const fn new() -> Self {
        Self {
            c: Pro::NONE,
            channels: [NO_CHANNEL; 2],
            run: Run::new(),
        }
    }

    /// Starts a song: its tables into `room`.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub(crate) fn start(&mut self, room: &mut [i32], c: Pro) {
        *self = Self::new();
        self.c = c;
        self.run.block = c.block;
        if let Some((_, r)) = Room::of(room) {
            let frame = c.frame();
            mdct::roots(frame / 2, &mut r.roots[..frame / 2]);
            for k in 0..c.sizes {
                let (at, len) = (part(frame, k), frame >> k);
                mdct::twiddles(2 * len, &mut r.twiddles[at..at + len]);
                for (i, w) in r.windows[at..at + len].iter_mut().enumerate() {
                    let turn = (2 * i as u64 + 1) << 32 >> (c.bits as usize - k + 3);
                    *w = mdct::sin_cos(turn as u32).0;
                }
            }
            for ((lens, _), first) in books().into_iter().zip(r.first) {
                let (mut code, mut done) = (0u64, 0u64);
                for (k, &n) in lens.iter().enumerate() {
                    code += 1 << (32 - n);
                    while done < 256 && done << 24 < code {
                        let to = &mut first[done as usize / 2];
                        *to = if done % 2 == 0 {
                            k as i32
                        } else {
                            *to | (k as i32) << 16
                        };
                        done += 1;
                    }
                }
            }
        }
        self.reset(room);
    }

    /// Forgets the sound so far.
    pub(crate) fn reset(&mut self, room: &mut [i32]) {
        self.run.reset();
        for ch in &mut self.channels {
            ch.last = self.c.frame();
        }
        if let Some((_, r)) = Room::of(room) {
            r.sound.as_flattened_mut().fill(0);
        }
    }

    /// Takes the next packet; how many frames it ends.
    pub(crate) fn packet(&mut self, room: &mut [i32], b: &[u8]) -> usize {
        Room::of(room).map_or(0, |(held, _)| self.run.packet(held, b))
    }

    /// The packet's next frame; `false` for a damaged one, which is silent.
    #[inline(never)]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    pub(crate) fn frame(&mut self, room: &mut [i32]) -> bool {
        let Some((held, mut r)) = Room::of(room) else {
            return false;
        };
        let frame = self.c.frame();
        for row in r.sound.iter_mut() {
            row.copy_within(frame..frame + frame / 2, 0);
        }
        let good = self
            .run
            .next(held)
            .is_some_and(|mut b| self.blocks(&mut b, &mut r).is_ok());
        if !good {
            for row in r.sound.iter_mut() {
                row.fill(0);
            }
            for ch in &mut self.channels {
                ch.last = frame;
            }
        }
        good
    }

    /// How the frame is cut into blocks, a channel.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn tiles(&mut self, b: &mut Bits<'_>) -> Result<(), Bad> {
        let (c, frame) = (self.c, self.c.frame());
        let least = frame >> (c.sizes - 1);
        let most = c.sizes - 1;
        for ch in &mut self.channels {
            (ch.count, ch.next, ch.done, ch.known) = (0, 0, 0, false);
        }
        let same = most == 0 || b.flag();
        let channels = &mut self.channels[..c.channels];
        let mut at = [0; 2];
        loop {
            let low = at[..c.channels].iter().copied().min().unwrap_or(frame);
            if low >= frame {
                return Ok(());
            }
            let here = at[..c.channels].iter().filter(|&&a| a == low).count();
            let mut has = [false; 2];
            for (has, _) in has.iter_mut().zip(at).filter(|h| h.1 == low) {
                *has = same || here == 1 || low == frame - least || b.flag();
            }
            let size = if low == frame - least {
                most
            } else if matches!(most, 2 | 4) {
                // (a bit for "not whole", then how much shorter)
                let n = most.ilog2();
                if b.flag() {
                    1 + if n > 0 { b.get(n) as usize } else { 0 }
                } else {
                    0
                }
            } else {
                b.get(most.ilog2() + 1) as usize
            };
            if size > most || b.at > b.end || !has.contains(&true) {
                return Err(Bad);
            }
            for ((ch, at), _) in channels.iter_mut().zip(&mut at).zip(has).filter(|h| h.1) {
                *at += frame >> size;
                if *at > frame {
                    return Err(Bad);
                }
                *ch.tiles.get_mut(ch.count).ok_or(Bad)? = size as u8;
                ch.count += 1;
            }
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn blocks(&mut self, b: &mut Bits<'_>, r: &mut Room<'_>) -> Result<(), Bad> {
        self.tiles(b)?;
        let (channels, frame) = (self.c.channels, self.c.frame());
        if channels > 1 && b.flag() && b.flag() {
            b.at += 4 * channels * channels;
        }
        if self.c.flags & 0x80 != 0 {
            // (how much quieter a night's playing may be)
            b.at += 8;
        }
        if b.flag() {
            for _ in 0..2 {
                if b.flag() {
                    b.at += self.c.bits as usize + 1;
                }
            }
        }
        loop {
            let done = |c: &Channel| c.done;
            let all = &self.channels[..channels];
            let at = all.iter().map(done).min().unwrap_or(frame);
            if at >= frame {
                return Ok(());
            }
            let Some(first) = all.iter().find(|c| c.done == at) else {
                return Err(Bad);
            };
            let size = usize::from(first.tiles[first.next]);
            let mut here = [false; 2];
            for (here, c) in here.iter_mut().zip(all) {
                *here = c.done == at && usize::from(c.tiles[c.next]) == size;
            }
            self.block(b, r, at, size, here)?;
            for (c, _) in self.channels.iter_mut().zip(here).filter(|h| h.1) {
                c.done += frame >> size;
                c.next += 1;
            }
            if b.at > b.end {
                return Err(Bad);
            }
        }
    }

    /// The block at sample `at` of the channels `here`.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn block(
        &mut self,
        b: &mut Bits<'_>,
        r: &mut Room<'_>,
        at: usize,
        size: usize,
        here: [bool; 2],
    ) -> Result<(), Bad> {
        let (c, frame) = (self.c, self.c.frame());
        let len = frame >> size;
        let both = here == [true; 2];
        let (bands, count) = c.bands(size);
        let bands = &bands[..count];
        if b.flag() {
            let fill = match b.get(2) {
                0 => match b.get(4) {
                    0 => 1,
                    n => b.get(n) + 1,
                },
                n => n,
            };
            b.at += fill as usize;
        }
        // (kept for what no encoder writes)
        if b.flag() {
            return Err(Bad);
        }
        // Two channels as a sum and a difference, all of the bands or some.
        let mut mixed = 0u32;
        let mut mix = false;
        if c.channels == 2 {
            if b.flag() {
                return Err(Bad);
            }
            if both {
                if b.flag() {
                    if b.flag() {
                        return Err(Bad);
                    }
                } else {
                    mix = true;
                    mixed = u32::MAX;
                    if !b.flag() {
                        mixed = (0..count).fold(0, |m, k| m | u32::from(b.flag()) << k);
                    }
                }
            }
        }
        let mut coded = false;
        for (ch, _) in self.channels.iter_mut().zip(here).filter(|h| h.1) {
            ch.coded = b.flag();
            coded |= ch.coded;
        }
        let mut told = false;
        if coded {
            told = b.flag();
            for (ch, _) in self.channels.iter_mut().zip(here).filter(|h| h.1) {
                ch.vectors = len;
                if told {
                    ch.vectors = 4 * b.get((len / 4).ilog2() + 1) as usize;
                    if ch.vectors > len {
                        return Err(Bad);
                    }
                }
            }
            let mut quant = ((90 * c.deep) >> 4) as i32;
            let step = (b.get(6) as i32) << 26 >> 26;
            quant += step;
            if step == -32 || step == 31 {
                let mut more = 0;
                while b.at + 5 < b.end {
                    let v = b.get(5) as i32;
                    more += v;
                    if v != 31 {
                        break;
                    }
                }
                quant += if step == 31 { more } else { -more };
            }
            let wide = if both { b.get(3) } else { 0 };
            for (ch, _) in self.channels.iter_mut().zip(here).filter(|h| h.1) {
                ch.quant = quant;
                if both && b.flag() {
                    ch.quant += if wide > 0 { b.get(wide) as i32 + 1 } else { 1 };
                }
                // (louder than any sound: a damaged one)
                if !(-1_000..1_000).contains(&ch.quant) {
                    return Err(Bad);
                }
            }
            for (ch, _) in self.channels.iter_mut().zip(here).filter(|h| h.1) {
                scales(ch, b, r.first, &c, size, bands)?;
            }
        }
        let mut most = [0; 2];
        for (k, ch) in self.channels.iter().enumerate().filter(|c| here[c.0]) {
            let lines = &mut r.lines[k][..len];
            if ch.coded && coded && b.at < b.end {
                most[k] = read(b, r.first, lines, ch.vectors, told)?;
            } else {
                lines.fill(0);
            }
        }
        if coded && mix {
            unmix(r.lines, bands, mixed);
            most = [2 * (most[0] | most[1]); 2];
        }
        for (k, ch) in self.channels.iter_mut().enumerate().filter(|c| here[c.0]) {
            let made = &mut r.made[..2 * len];
            if coded && most[k] != 0 {
                // Every line is below 2^28 and its band's share: as many
                // bits as there are, the rest a power of two.
                let base = power(4 * ch.quant, 0).1;
                let up = 27 - (32 - most[k].leading_zeros() as i32);
                let lines = &mut r.lines[k][..len];
                let top = ch.steps[..count].iter().copied().max().unwrap_or(0);
                let mut from = 0;
                for (n, (&to, &step)) in bands.iter().zip(&ch.steps).enumerate() {
                    let down = i32::from(top - step) * ch.step;
                    let (mut part, whole) = power(4 * (ch.quant - down), 0);
                    let mut shift = 29 + base - whole - up;
                    if mix && mixed >> n & 1 == 0 {
                        // (times 181/128, as the sums are)
                        part = ((i64::from(part) * 181) >> 8) as i32;
                        shift -= 1;
                    }
                    let shift = shift.clamp(0, 63);
                    for v in &mut lines[from..to.into()] {
                        *v = ((i64::from(*v) * i64::from(part)) >> shift) as i32;
                    }
                    from = to.into();
                }
                let more = lift(lines);
                let shift = base - up - more + 17 + OUT - len.ilog2() as i32 - c.deep as i32;
                let at = part(frame, size);
                mdct::imdct(
                    lines,
                    r.work,
                    made,
                    &r.twiddles[at..at + len],
                    &r.roots[..frame / 2],
                    frame / 2,
                    shift,
                );
            } else {
                made.fill(0);
            }
            // The middle of it is the block; its first half meets the last
            // block's end under the shorter one's window.
            let start = frame / 2 + at;
            let sound = &mut r.sound[k][..frame + frame / 2];
            sound[start..start + len].copy_from_slice(&made[len / 2..len / 2 + len]);
            let short = len.min(ch.last);
            let w = part(frame, (frame / short).ilog2() as usize);
            meet(
                &mut sound[start - short / 2..start + short / 2],
                &r.windows[w..w + short],
            );
            ch.last = len;
        }
        Ok(())
    }

    /// The frame's samples from `from` on into `pcm`, `n` of them.
    pub(crate) fn out16(&self, room: &[i32], from: usize, pcm: [&mut [i16]; 2], n: usize) {
        let Some(rows) = room.get(SOUND..ROOM) else {
            return;
        };
        let rows = rows.as_chunks::<{ FRAME + FRAME / 2 }>().0;
        for (k, pcm) in pcm.into_iter().enumerate() {
            let row = &rows[k.min(self.c.channels - 1)][..self.c.frame()];
            for (to, &v) in pcm.iter_mut().take(n).zip(row.iter().skip(from)) {
                // (this transform's sound is upside down)
                let v = ((1 << (OUT - 1)) - v.max(-i32::MAX / 2)) >> OUT;
                *to = v.clamp(-32_768, 32_767) as i16;
            }
        }
    }
}

/// Two blocks' halves, the end of one folded and the start of the next,
/// opened where they meet.
#[inline(never)]
fn meet(sound: &mut [i32], window: &[i32]) {
    let half = sound.len() / 2;
    let (left, right) = sound.split_at_mut(half);
    let (rise, fall) = window.split_at(half);
    let ends = left.iter_mut().zip(right.iter_mut().rev());
    for ((a, b), (&up, &down)) in ends.zip(rise.iter().zip(fall.iter().rev())) {
        let (x, y) = (*a, *b);
        *a = mdct::mulq31(x, down).saturating_sub(mdct::mulq31(y, up));
        *b = mdct::mulq31(x, up).saturating_add(mdct::mulq31(y, down));
    }
}

/// A difference and a sum back to two channels, in the bands so mixed.
#[inline(never)]
fn unmix(lines: &mut [[i32; FRAME]], bands: &[u16], mixed: u32) {
    let [a, b] = lines else { return };
    let mut from = 0;
    for (n, &to) in bands.iter().enumerate() {
        let to = usize::from(to);
        if mixed >> n & 1 != 0 {
            for (a, b) in a[from..to].iter_mut().zip(&mut b[from..to]) {
                (*a, *b) = (*a - *b, *a + *b);
            }
        }
        from = to;
    }
}

fn look<'a>(first: &'a [[i32; 128]], k: usize) -> Look<'a> {
    let (lens, says) = books()[k];
    Look {
        lens,
        says,
        first: &first[k],
    }
}

/// A channel's steps for this block: sent anew, changed, or the last ones.
#[cfg_attr(target_os = "none", optimize(size))]
#[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
fn scales(
    ch: &mut Channel,
    b: &mut Bits<'_>,
    first: &[[i32; 128]],
    c: &Pro,
    size: usize,
    bands: &[u16],
) -> Result<(), Bad> {
    if ch.known {
        // Sent for blocks of another size: each band's from the one that
        // holds its middle.
        let (old, _) = c.bands(ch.size);
        let mut from = 0;
        for (&to, step) in bands.iter().zip(&mut ch.steps) {
            let middle = ((from + usize::from(to) - 1) << size) >> 1;
            let k = old
                .iter()
                .position(|&o| usize::from(o) << ch.size >= middle);
            *step = ch.sent[k.unwrap_or(0)];
            from = usize::from(to);
        }
    }
    if ch.next == 0 || b.flag() {
        if ch.known {
            let book = look(first, 6);
            let mut k = 0;
            while k < bands.len() {
                let (skip, by, up) = match book.read(b) {
                    END => break,
                    ESCAPE => {
                        let v = b.get(14) as u16;
                        (v >> 1 & 31, v >> 6, v & 1 != 0)
                    }
                    v => (v & 511, v >> 9, b.flag()),
                };
                k += usize::from(skip);
                let step = ch.steps[..bands.len()].get_mut(k).ok_or(Bad)?;
                let by = by as i16;
                *step = step.saturating_add(if up { by } else { -by });
                k += 1;
            }
        } else {
            ch.step = b.get(2) as i32 + 1;
            let book = look(first, 5);
            let mut v = 45 / ch.step;
            for step in &mut ch.steps[..bands.len()] {
                v += i32::from(book.read(b)) - 60;
                *step = v as i16;
            }
        }
        (ch.sent, ch.size, ch.known) = (ch.steps, size, true);
    }
    if b.at > b.end
        || ch.steps[..bands.len()]
            .iter()
            .any(|s| s.unsigned_abs() > 4_000)
    {
        return Err(Bad);
    }
    Ok(())
}

/// A value too large for its book.
fn large(b: &mut Bits<'_>) -> i32 {
    let mut n = 8;
    while n < 32 && b.flag() {
        n += 8;
    }
    let n = n.min(31);
    let high = if n > 16 { b.get(n - 16) } else { 0 };
    let low = b.get(n.min(16));
    // (nothing real is as large: held where the sums still fit)
    (high << 16 | low).min((1 << 26) - 1) as i32
}

/// A block's lines; all the levels' bits, or-ed.
#[inline(never)]
fn read(
    b: &mut Bits<'_>,
    first: &[[i32; 128]],
    lines: &mut [i32],
    vectors: usize,
    told: bool,
) -> Result<i32, Bad> {
    let len = lines.len();
    let runs = look(first, usize::from(b.flag()));
    let (four, two, one) = (look(first, 2), look(first, 3), look(first, 4));
    let single = |b: &mut Bits<'_>| match one.read(b) {
        100 => 100 + large(b),
        v => i32::from(v),
    };
    let (mut at, mut quiet, mut sparse, mut most) = (0, 0, false, 0);
    while (told || !sparse) && at + 3 < vectors {
        let mut four_of = [0i32; 4];
        match four.read(b) {
            ESCAPE => {
                for pair in four_of.as_chunks_mut::<2>().0 {
                    *pair = match two.read(b) {
                        ESCAPE => [single(b), single(b)],
                        v => [i32::from(v >> 4), i32::from(v & 15)],
                    };
                }
            }
            v => four_of = core::array::from_fn(|k| i32::from(v >> (12 - 4 * k) & 15)),
        }
        for (v, to) in four_of.into_iter().zip(&mut lines[at..at + 4]) {
            if v != 0 {
                let less = b.quick(1) as i32 - 1;
                *to = (v ^ less) - less;
                most |= v;
                quiet = 0;
            } else {
                *to = 0;
                quiet += 1;
                sparse |= quiet > len >> 8;
            }
        }
        at += 4;
        if b.at > b.end {
            return Err(Bad);
        }
    }
    lines[at..].fill(0);
    while at < len {
        let v = match runs.read(b) {
            END => break,
            ESCAPE => {
                let v = large(b);
                if b.flag() {
                    if !b.flag() {
                        at += b.get(2) as usize + 1;
                    } else if !b.flag() {
                        at += b.get(len.ilog2()) as usize + 4;
                    } else {
                        return Err(Bad);
                    }
                }
                v
            }
            v => {
                at += usize::from(v & 511);
                i32::from(v >> 9)
            }
        };
        let less = b.quick(1) as i32 - 1;
        *lines.get_mut(at).ok_or(Bad)? = (v ^ less) - less;
        most |= v;
        at += 1;
        if b.at > b.end {
            return Err(Bad);
        }
    }
    Ok(most)
}
