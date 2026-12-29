//! Windows Media Audio Lossless (coding `0x163`), one or two channels up to
//! 48 kHz, 16 or 24 bits: every sample as it was (ADR-0042 amendment B12).
//!
//! How it works is read from FFmpeg's decoder:
//!
//! > Windows Media Audio Lossless decoder
//! > Copyright (c) 2007 Baptiste Coudurier, Benjamin Larsson, Ulion
//! > Copyright (c) 2008 - 2011 Sascha Sommer, Benjamin Larsson
//! > Copyright (c) 2011 Andreas Oeman
//! > Copyright (c) 2011 - 2012 Mashiat Sarker Shakkhar
//!
//! of release 7.1 (`wmalosslessdec.c`, LGPL 2.1 or later: the notice is in
//! `lib.rs`), written anew. Nothing of it is Microsoft's.
//!
//! A sample is what filters that learn as they go expect, and the little it
//! was off by. **What FFmpeg does:** three arrays a filter (weights, samples
//! before, how each weight moves), 14 KB each at the longest, 18 of them.
//! **Here** a sample and its move share one word, so a step of a filter is
//! two loads and a store, and only the filters a song has take room.

use crate::pro::Run;
use crate::{Bad, Bits, FRAME, ROOM};

/// Words for the filters: eight of 256 steps, three words each, a channel.
const FILTERS: usize = 2 * 8 * 3 * 256;
/// The filter over both channels: samples before and their moves, twice
/// over; its weights.
const BOTH: usize = 128 + 128;
const HELD: usize = ROOM - 2 * FRAME - FILTERS - BOTH;
/// The longest packet taken (bytes): it must fit the player's window.
const LONGEST: usize = 40_000;
const TILES: usize = 32;

/// What the file says of the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lossless {
    channels: usize,
    pub(crate) block: usize,
    deep: u32,
    flags: u16,
    bits: u32,
}

impl Lossless {
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn new(
        channels: usize,
        rate: u32,
        block: usize,
        deep: u16,
        flags: u16,
    ) -> Option<Self> {
        let bits = crate::pro::frame_bits(rate, flags)?;
        let fits = (1..=2).contains(&channels)
            && rate >= 4_000
            && (32..=LONGEST).contains(&block)
            && matches!(deep, 16 | 24)
            && 1 << bits <= FRAME
            && 1 << (flags >> 3 & 7) <= TILES;
        fits.then_some(Self {
            channels,
            block,
            deep: deep.into(),
            flags,
            bits,
        })
    }

    pub(crate) const fn frame(&self) -> usize {
        1 << self.bits
    }
}

/// A filter: where its words start, how long it is, and where in them the
/// last sample is.
#[derive(Clone, Copy, Default)]
struct Filter {
    at: usize,
    order: usize,
    scale: u32,
    recent: usize,
}

/// The decoder's state from one packet to the next.
pub(crate) struct State {
    c: Lossless,
    pub(crate) run: Run,
    /// The last packet had no more frames.
    pub(crate) over: bool,
    /// A block that starts anew was met: before it nothing can be read.
    ready: bool,
    mixed: bool,
    filters: [[Filter; 8]; 2],
    count: [usize; 2],
    /// The moves are the quick ones (16), not the slow (8).
    quick: [bool; 2],
    /// Each channel's mean of what was sent, and how fast it follows.
    sum: [u32; 2],
    follow: u32,
    quant: i32,
    /// The plain filter: its weights, none when it isn't used, and the
    /// samples before.
    plain: [i32; 16],
    plains: usize,
    plain_scale: u32,
    before: [[i32; 16]; 2],
    /// The filter over both: its order (0: not used), scale and place, and
    /// the second's weight for the first's own sample.
    both: usize,
    both_scale: u32,
    both_recent: usize,
    cross: i32,
}

/// The lent words' parts.
struct Room<'a> {
    lines: &'a mut [[i32; FRAME]],
    filters: &'a mut [i32],
    both: &'a mut [i32],
}

impl<'a> Room<'a> {
    fn of(words: &'a mut [i32]) -> Option<(&'a mut [i32], Self)> {
        let (held, rest) = words.get_mut(..ROOM)?.split_at_mut_checked(HELD)?;
        let (both, rest) = rest.split_at_mut_checked(BOTH)?;
        let (filters, lines) = rest.split_at_mut_checked(FILTERS)?;
        let lines = lines.as_chunks_mut().0;
        Some((
            held,
            Self {
                lines,
                filters,
                both,
            },
        ))
    }
}

/// `n` bits, 0 to 32.
fn long(b: &mut Bits<'_>, n: u32) -> u32 {
    let high = if n > 16 { b.get(n - 16) } else { 0 };
    let low = if n > 0 { b.get(n.min(16)) } else { 0 };
    high << 16 | low
}

/// `n` bits with a sign.
fn signed(b: &mut Bits<'_>, n: u32) -> i32 {
    (long(b, n) << (32 - n)) as i32 >> (32 - n)
}

/// The bits that number up to `n`.
const fn wide(n: u32) -> u32 {
    let k = n.ilog2();
    if 1 << k < n { k + 1 } else { k }
}

impl State {
    pub(crate) const fn new() -> Self {
        const NO: Filter = Filter {
            at: 0,
            order: 0,
            scale: 0,
            recent: 0,
        };
        Self {
            c: Lossless {
                channels: 1,
                block: 0,
                deep: 16,
                flags: 0,
                bits: 11,
            },
            run: Run::new(),
            over: false,
            ready: false,
            mixed: false,
            filters: [[NO; 8]; 2],
            count: [0; 2],
            quick: [false; 2],
            sum: [0; 2],
            follow: 0,
            quant: 1,
            plain: [0; 16],
            plains: 0,
            plain_scale: 0,
            before: [[0; 16]; 2],
            both: 0,
            both_scale: 0,
            both_recent: 0,
            cross: 0,
        }
    }

    pub(crate) fn start(&mut self, c: Lossless) {
        *self = Self::new();
        self.c = c;
        self.run.block = c.block;
        self.run.told = c.flags & 0x40 != 0;
    }

    pub(crate) fn reset(&mut self) {
        self.run.reset();
        self.ready = false;
    }

    pub(crate) fn packet(&mut self, room: &mut [i32], b: &[u8]) -> usize {
        Room::of(room).map_or(0, |(held, _)| self.run.packet(held, b))
    }

    /// The packet's next frame; `false` for one that can't be read (silent).
    pub(crate) fn frame(&mut self, room: &mut [i32]) -> bool {
        let Some((held, mut r)) = Room::of(room) else {
            return false;
        };
        self.over = false;
        let good = if self.run.told {
            let b = self.run.next(held);
            b.is_some_and(|mut b| self.blocks(&mut b, &mut r).is_ok())
        } else if let Some(mut b) = self.run.untold(held) {
            let good = self.blocks(&mut b, &mut r).is_ok() && b.at < b.end;
            let more = good && b.flag();
            self.run.went(more.then_some(b.at));
            good
        } else {
            self.over = true;
            return false;
        };
        if !good {
            self.ready = false;
            r.lines.as_flattened_mut().fill(0);
        }
        good
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn blocks(&mut self, b: &mut Bits<'_>, r: &mut Room<'_>) -> Result<(), Bad> {
        let (c, frame) = (self.c, self.c.frame());
        let most = 1 << (c.flags >> 3 & 7);
        let least = frame / most;
        // Windows' encoder says the channels may be cut each its own way,
        // and cuts them alike: a block of one channel alone is refused.
        let same = b.flag() || most == 1 || c.channels == 1;
        let (mut tiles, mut count, mut at) = ([0u16; TILES], 0, 0);
        while at < frame {
            if !same && at != frame - least && b.get(2) != 3 {
                return Err(Bad);
            }
            let len = if at == frame - least {
                least
            } else {
                least * (b.get((most as u32 - 1).ilog2() + 1) as usize + 1)
            };
            at += len;
            if at > frame || count == TILES {
                return Err(Bad);
            }
            tiles[count] = len as u16;
            count += 1;
        }
        if c.flags & 0x80 != 0 {
            b.at += 8;
        }
        if b.flag() {
            for _ in 0..2 {
                if b.flag() {
                    b.at += c.bits as usize + 1;
                }
            }
        }
        let mut at = 0;
        for &len in &tiles[..count] {
            let to = at + usize::from(len);
            self.block(b, r, at..to)?;
            at = to;
        }
        Ok(())
    }

    /// What a block that starts anew says: every filter from nothing.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn anew(&mut self, b: &mut Bits<'_>, r: &mut Room<'_>) -> Result<(), Bad> {
        let channels = self.c.channels;
        self.ready = false;
        r.filters.fill(0);
        r.both.fill(0);
        (self.sum, self.before, self.plain) = ([0; 2], [[0; 16]; 2], [0; 16]);
        // (its other way of coding, met by nobody)
        if b.flag() {
            return Err(Bad);
        }
        let plain = b.flag();
        self.mixed = b.flag();
        let both = b.flag();
        self.plains = 0;
        if plain {
            self.plains = b.get(4) as usize + 1;
            self.plain_scale = b.get(4);
            for w in &mut self.plain[..self.plains] {
                *w = long(b, self.plain_scale) as i32 + 1;
            }
        }
        (self.both, self.cross) = (0, 0);
        if both {
            self.both = 2 * (b.get(4) as usize + 1);
            self.both_scale = b.get(4);
            if b.flag() {
                let n = long(b, wide(self.both_scale + 1)) + 2;
                for w in &mut r.both[128..][..self.both * channels * channels] {
                    *w = long(b, n) as i16 as i32;
                }
                if channels == 2 {
                    self.cross = long(b, n) as i16 as i32;
                }
            }
            self.both_recent = self.both * channels;
        }
        let sent = b.flag();
        let mut free = 0;
        for (filters, count) in self.filters[..channels].iter_mut().zip(&mut self.count) {
            *count = b.get(3) as usize + 1;
            for f in &mut filters[..*count] {
                f.order = 8 * (b.get(7) as usize + 1);
                if f.order > 256 {
                    return Err(Bad);
                }
                (f.at, f.recent) = (free, f.order);
                free += 3 * f.order;
            }
            for f in &mut filters[..*count] {
                f.scale = b.get(4);
            }
            for f in filters[..*count].iter().filter(|_| sent) {
                let n = b.get(wide(f.order as u32)) as usize + 1;
                let bits = long(b, wide(f.scale + 1)) + 2;
                if n > f.order {
                    return Err(Bad);
                }
                for w in &mut r.filters[f.at..f.at + n] {
                    *w = ((long(b, bits) << (32 - bits)) as i32 >> (30 - f.scale)) as i16 as i32;
                }
            }
        }
        self.follow = b.get(3);
        self.quant = b.get(8) as i32 + 1;
        self.quick = [false; 2];
        self.ready = true;
        Ok(())
    }

    /// The samples `at` of the frame.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[cfg_attr(target_arch = "arm", instruction_set(arm::t32))]
    fn block(
        &mut self,
        b: &mut Bits<'_>,
        r: &mut Room<'_>,
        at: core::ops::Range<usize>,
    ) -> Result<(), Bad> {
        let c = self.c;
        let anew = b.flag();
        if anew {
            self.anew(b, r)?;
        }
        let raw = b.flag();
        if !raw && !self.ready {
            return Err(Bad);
        }
        let mut coded = [true; 2];
        if !raw {
            for coded in &mut coded[..c.channels] {
                *coded = b.flag();
            }
            // (one more filter, that FFmpeg can't undo either)
            if c.flags & 0x100 != 0 && b.flag() {
                return Err(Bad);
            }
        }
        let zeros = if b.flag() { b.get(5) } else { 0 };
        if zeros >= c.deep || b.at > b.end {
            return Err(Bad);
        }
        if raw {
            for row in &mut r.lines[..c.channels] {
                for v in &mut row[at.clone()] {
                    *v = signed(b, c.deep - zeros);
                }
                if b.at > b.end {
                    return Err(Bad);
                }
            }
        } else {
            for ch in 0..c.channels {
                let row = &mut r.lines[ch][at.clone()];
                if !coded[ch] {
                    row.fill(0);
                    continue;
                }
                self.sent(b, row, ch, anew)?;
                let filters = &self.filters[ch][..self.count[ch]];
                if self.quick[ch] != anew {
                    self.quick[ch] = anew;
                    for f in filters.iter().rev() {
                        let from = if c.flags & 0x100 != 0 { f.recent } else { 0 };
                        for w in &mut r.filters[f.at + f.order + from..][..f.order] {
                            let by = *w << 24 >> 24;
                            let by = if anew { by * 2 } else { by / 2 };
                            *w = *w & !0xFF | by & 0xFF;
                        }
                    }
                }
                let speed = if anew { 16 } else { 8 };
                for f in self.filters[ch][..self.count[ch]].iter_mut().rev() {
                    learn(f, &mut r.filters[f.at..][..3 * f.order], row, speed, c.deep);
                }
            }
            if self.both > 0 {
                self.over_both(r, at.clone(), coded);
            }
            if self.mixed && c.channels == 2 && coded != [false; 2] {
                let (left, right) = r.lines.split_at_mut(1);
                let pairs = left[0][at.clone()]
                    .iter_mut()
                    .zip(&mut right[0][at.clone()]);
                for (x, y) in pairs {
                    *x = x.wrapping_sub(*y >> 1);
                    *y = y.wrapping_add(*x);
                }
            }
            for ch in (0..c.channels).filter(|_| self.plains > 0) {
                let (weights, row) = (&self.plain[..self.plains], &mut r.lines[ch]);
                for i in at.clone() {
                    let mut sum = 0i32;
                    for (j, &w) in weights.iter().enumerate() {
                        let v = match (i - at.start).checked_sub(j + 1) {
                            Some(k) => row[at.start + k],
                            None => self.before[ch][j - (i - at.start)],
                        };
                        sum = sum.wrapping_add(w.wrapping_mul(v));
                    }
                    row[i] = row[i].wrapping_add(sum >> self.plain_scale);
                }
                let old = self.before[ch];
                for (j, v) in self.before[ch].iter_mut().enumerate() {
                    *v = match at.len().checked_sub(j + 1) {
                        Some(k) => row[at.start + k],
                        None => old[j - at.len()],
                    };
                }
            }
            if self.quant != 1 {
                for row in &mut r.lines[..c.channels] {
                    for v in &mut row[at.clone()] {
                        *v = v.wrapping_mul(self.quant);
                    }
                }
            }
        }
        // As 16 bits: what 24 have below is dropped.
        for row in &mut r.lines[..c.channels] {
            for v in &mut row[at.clone()] {
                *v = i32::from((*v << zeros >> (c.deep - 16)) as i16);
            }
        }
        Ok(())
    }

    /// What was sent for a channel: how far off the filters were.
    #[inline(never)]
    fn sent(
        &mut self,
        b: &mut Bits<'_>,
        row: &mut [i32],
        ch: usize,
        anew: bool,
    ) -> Result<(), Bad> {
        b.at += 1;
        let (follow, mut sum, mut from) = (self.follow, self.sum[ch], 0);
        if anew {
            sum = long(b, self.c.deep) << (follow + 1);
            row[0] = signed(b, self.c.deep + u32::from(self.mixed));
            from = 1;
        }
        for v in &mut row[from..] {
            let mut n = (!b.peek()).leading_zeros();
            if n < 32 {
                b.at += n as usize + 1;
            } else {
                loop {
                    b.at += 32;
                    let more = (!b.peek()).leading_zeros();
                    n += more;
                    if more < 32 || b.at > b.end {
                        b.at += more as usize + 1;
                        break;
                    }
                }
                let k = b.get(5) + 1;
                n = n.wrapping_add(long(b, k));
            }
            let mean = sum.wrapping_add(1 << follow) >> (follow + 1);
            if mean > 1 {
                let k = 32 - (mean - 1).leading_zeros();
                n = (n << (k % 32)).wrapping_add(long(b, k));
            }
            sum = n.wrapping_add(sum).wrapping_sub(sum >> follow);
            *v = (n >> 1) as i32 ^ -((n & 1) as i32);
            if b.at > b.end {
                return Err(Bad);
            }
        }
        self.sum[ch] = sum;
        Ok(())
    }

    /// The filter over both channels, undone.
    #[inline(never)]
    fn over_both(&mut self, r: &mut Room<'_>, at: core::ops::Range<usize>, coded: [bool; 2]) {
        let channels = self.c.channels;
        let n = self.both * channels;
        let range = 1 << (self.c.deep - 1);
        let (words, weights) = r.both.split_at_mut(128);
        for i in at {
            let mut off = [0i32; 2];
            for ch in 0..channels {
                if coded[ch] {
                    let mut sum = (1i32 << self.both_scale) >> 1;
                    let seen = &words[self.both_recent..][..n];
                    for (&w, &by) in seen.iter().zip(&weights[ch * n..]) {
                        sum = sum.wrapping_add((w >> 8).wrapping_mul(by));
                    }
                    if ch == 1 {
                        sum = sum.wrapping_add(r.lines[0][i].wrapping_mul(self.cross));
                    }
                    off[ch] = r.lines[ch][i];
                    r.lines[ch][i] = off[ch].wrapping_add(sum >> self.both_scale);
                }
            }
            for ch in 0..channels {
                let way = off[ch].signum();
                if way != 0 {
                    let seen = &words[self.both_recent..][..n];
                    for (&w, by) in seen.iter().zip(&mut weights[ch * n..]) {
                        *by = (*by + way * (w << 24 >> 24)) as i16 as i32;
                    }
                    if ch == 1 {
                        self.cross = (self.cross + way * r.lines[0][i].signum()) as i16 as i32;
                    }
                }
            }
            for ch in (0..channels).rev() {
                let v = r.lines[ch][i];
                self.both_recent -= 1;
                words[self.both_recent] = v.clamp(-range, range - 1) << 8 | v.signum() & 0xFF;
            }
            if self.both_recent == 0 {
                words.copy_within(..n, n);
                self.both_recent = n;
            }
        }
    }

    pub(crate) fn out16(&self, room: &[i32], from: usize, pcm: [&mut [i16]; 2], n: usize) {
        let rows = room.get(ROOM - 2 * FRAME..ROOM).unwrap_or(&[]);
        let rows = rows.as_chunks::<FRAME>().0;
        for (k, pcm) in pcm.into_iter().enumerate() {
            let Some(row) = rows.get(k.min(self.c.channels - 1)) else {
                return;
            };
            for (to, &v) in pcm.iter_mut().take(n).zip(row.iter().skip(from)) {
                *to = v as i16;
            }
        }
    }
}

/// A filter undone over `row`: each sample is what its weights make of the
/// ones before, and what was sent; then each weight moves a little.
#[inline(never)]
fn learn(f: &mut Filter, words: &mut [i32], row: &mut [i32], speed: i32, deep: u32) {
    let (order, range) = (f.order, 1 << (deep - 1));
    let (weights, seen) = words.split_at_mut(order);
    let mut recent = f.recent;
    for v in row {
        let way = v.signum();
        let mut sum = (1i32 << f.scale) >> 1;
        let here = &seen[recent..recent + order];
        if way == 0 {
            for (&by, &w) in weights.iter().zip(here) {
                sum = sum.wrapping_add(by.wrapping_mul(w >> 8));
            }
        } else {
            for (by, &w) in weights.iter_mut().zip(here) {
                sum = sum.wrapping_add(by.wrapping_mul(w >> 8));
                *by = (*by + way * (w << 24 >> 24)) as i16 as i32;
            }
        }
        *v = v.wrapping_add(sum >> f.scale);
        if recent == 0 {
            seen.copy_within(..order, order);
            recent = order;
        }
        recent -= 1;
        let moved = v.signum() * speed;
        seen[recent] = (*v).clamp(-range, range - 1) << 8 | moved & 0xFF;
        for (at, down) in [(order >> 4, 2), (order >> 3, 1)] {
            let w = &mut seen[recent + at];
            *w = *w & !0xFF | (*w << 24 >> 24 >> down) & 0xFF;
        }
    }
    f.recent = recent;
}
