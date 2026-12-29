//! Motion JPEG, the CPU's half: cameras' films from before H.264, a JPEG
//! picture each time, turned into the macroblocks `rp-mpeg4` hands on for
//! the 2700G's decoder (ADR-0042 B9). Written from ITU-T T.81.
//!
//! **What other decoders do.** FFmpeg and libjpeg run the transform on the
//! CPU, then a second pass over every pixel for what a screen needs: JPEG's
//! brightness from 0 to 255 brought to video's 16 to 235, and the color most
//! cameras keep for every row brought to every second one. **Here** both are
//! done to the coefficients. The range is part of the step sizes and costs
//! nothing; two color blocks become one by a small table for the few
//! coefficients they have. The chip then makes every pixel.
//!
//! **Taken:** baseline JPEG, 8 bits, color at 4:2:0, 4:2:2, 4:4:0 and 4:4:4
//! or none, restart marks, pictures without tables of their own. **Refused, by
//! name:** two fields in a picture, progressive and arithmetic coding.
//!
//! **Security.** Pictures are untrusted: every length and place is checked,
//! each macroblock is handed over exactly once whatever the data, and
//! nothing here can panic or loop on any input (fuzzed in the tests).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

mod tables;
#[cfg(test)]
mod tests;

use rp_mpeg4::{
    Error, MOST_COLS, MOST_MBS, Macroblock, Mv, Prediction, Refused, Report, SCANS, Sink, Vectors,
    word,
};
use tables::{HALVES, USUAL};

/// The most blocks a JPEG unit holds, and their coefficients.
const MOST_BLOCKS: usize = 10;
/// A stored unit that couldn't be read: no coefficient's word.
const LOST: u32 = u32::MAX;
/// Bytes a macroblock's column takes in the row kept ([`Decoder::room`]).
const COLUMN: usize = 2 * 3 * 64 * 4;
/// Codes this long or shorter are read by one look.
const LOOK: u32 = 9;

/// The picture is damaged here.
struct Bad;

/// One Huffman table.
#[derive(Clone, Copy)]
struct Codes {
    /// By the next [`LOOK`] bits: the code's length and its value; 0: longer.
    look: [u16; 1 << LOOK],
    /// By length past [`LOOK`]: the first code above the length's, in 16 bits.
    above: [u32; 16 - LOOK as usize],
    /// Added to a code of that length: its value's place.
    base: [i32; 16 - LOOK as usize],
    values: [u8; 256],
}

impl Codes {
    const NONE: Self = Self {
        look: [0; 1 << LOOK],
        above: [0; 16 - LOOK as usize],
        base: [0; 16 - LOOK as usize],
        values: [0; 256],
    };

    /// From a `DHT` table's 16 counts and its values.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn set(&mut self, counts: &[u8], values: &[u8]) -> Result<(), Error> {
        self.look = [0; 1 << LOOK];
        self.values[..values.len()].copy_from_slice(values);
        let (mut code, mut at) = (0u32, 0usize);
        for (&n, len) in counts.iter().zip(1u32..) {
            let n = usize::from(n);
            if code as usize + n > 1 << len {
                return Err(Error::Header);
            }
            if len <= LOOK {
                for &v in &values[at..at + n] {
                    let each = 1 << (LOOK - len);
                    let from = (code as usize) << (LOOK - len);
                    self.look[from..from + each].fill((len as u16) << 8 | u16::from(v));
                    code += 1;
                }
            } else {
                let k = (len - LOOK - 1) as usize;
                self.base[k] = at as i32 - code as i32;
                code += n as u32;
                self.above[k] = code << (16 - len);
            }
            at += n;
            code <<= 1;
        }
        Ok(())
    }
}

/// Where a component's blocks go.
#[derive(Clone, Copy, Default)]
struct Part {
    /// Its blocks in a unit, across and down.
    size: (u8, u8),
    /// Its step table and its two code tables.
    steps: u8,
    codes: (u8, u8),
}

/// A picture's own description.
#[derive(Clone, Copy, Default)]
struct Plan {
    size: (u16, u16),
    /// Components: 1 or 3.
    parts: usize,
    part: [Part; 3],
    /// Units between restart marks; 0: none.
    restart: u32,
}

/// A picture found in the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Bytes into the data where its coefficients start.
    at: usize,
}

/// The decoder: 10 KB, no picture and no row of one.
pub struct Decoder {
    /// The film's size.
    size: (u16, u16),
    plan: Plan,
    /// Step sizes as the file has them, in its zigzag.
    steps: [[u8; 64]; 4],
    /// First coefficients' tables, then the others'.
    codes: [[Codes; 2]; 2],
    /// A component's steps in 1024ths, to video's range.
    scaled: [[i32; 64]; 3],
    /// A unit's coefficients.
    unit: [u32; MOST_BLOCKS * 64],
    /// The macroblock's.
    words: [u32; 6 * 64],
    count: usize,
    /// Its two lower blocks, where a unit is one above the other.
    lower: [u32; 2 * 64],
    low: usize,
    /// Its color, where blocks are made one.
    color: [[i32; 64]; 2],
    /// A picture of it was found.
    begun: bool,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

/// The coefficients' bits, JPEG's stuffing taken out as they come. Stops at
/// a mark and gives zeros from there on.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    /// The next bits, from the top.
    hold: u32,
    /// How many of them count.
    n: u32,
    /// How many of those at the end are no data.
    none: u32,
}

impl Bits<'_> {
    /// At least 25 bits held.
    #[inline(always)]
    fn fill(&mut self) {
        while self.n <= 24 {
            let b = match self.data.get(self.at) {
                Some(&0xFF) if self.data.get(self.at + 1) == Some(&0) => {
                    self.at += 2;
                    0xFF
                }
                Some(&b) if b != 0xFF => {
                    self.at += 1;
                    b
                }
                _ => {
                    self.none += 8;
                    0
                }
            };
            self.hold |= u32::from(b) << (24 - self.n);
            self.n += 8;
        }
    }

    #[inline(always)]
    fn skip(&mut self, n: u32) {
        self.hold <<= n;
        self.n -= n;
    }

    /// More was taken than there is.
    const fn over(&self) -> bool {
        self.none > self.n
    }

    /// The next code's value.
    #[inline(always)]
    fn code(&mut self, t: &Codes) -> Result<u8, Bad> {
        self.fill();
        let e = t.look[(self.hold >> (32 - LOOK)) as usize];
        if e != 0 {
            self.skip(u32::from(e >> 8));
            return Ok(e as u8);
        }
        let next = self.hold >> 16;
        for (k, (&above, &base)) in t.above.iter().zip(&t.base).enumerate() {
            if next < above {
                let len = LOOK + 1 + k as u32;
                let place = (next >> (16 - len)) as i32 + base;
                self.skip(len);
                return t.values.get(place as usize).copied().ok_or(Bad);
            }
        }
        Err(Bad)
    }

    /// A value of `n` bits (0 to 11), JPEG's way: a first bit of 0 is below
    /// nothing.
    #[inline(always)]
    fn value(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        self.fill();
        let v = (self.hold >> (32 - n)) as i32;
        self.skip(n);
        if v < 1 << (n - 1) {
            v - (1 << n) + 1
        } else {
            v
        }
    }

    /// Goes past the next restart mark: its number.
    fn mark(&mut self) -> Option<u32> {
        (self.hold, self.n, self.none) = (0, 0, 0);
        loop {
            let rest = self.data.get(self.at..)?;
            self.at += rest.iter().position(|&b| b == 0xFF)? + 1;
            match *self.data.get(self.at)? {
                m @ 0xD0..=0xD7 => {
                    self.at += 1;
                    return Some(u32::from(m & 7));
                }
                0xD9 => return None,
                _ => {}
            }
        }
    }
}

/// A picture's units as they come.
struct Scan<'a> {
    bits: Bits<'a>,
    /// The first coefficients the next ones are told from.
    dc: [i32; 3],
    /// The unit that comes next, and the first one there is data for.
    next: u32,
    good: u32,
}

/// Reads a unit into `out`: how many words, or none for a damaged one.
fn unit(
    s: &mut Scan<'_>,
    plan: &Plan,
    codes: &[[Codes; 2]; 2],
    scaled: &[[i32; 64]; 3],
    out: &mut [u32; MOST_BLOCKS * 64],
) -> Option<usize> {
    let number = s.next;
    s.next += 1;
    let each = plan.restart;
    if each > 0 && number > 0 && number.is_multiple_of(each) && number >= s.good {
        s.dc = [0; 3];
        let due = (number / each - 1) & 7;
        // The mark that is due, or a later one: what lay between is lost.
        s.good = loop {
            match s.bits.mark() {
                None => break u32::MAX,
                Some(m) if (m.wrapping_sub(due) & 7) < 4 => {
                    break number + (m.wrapping_sub(due) & 7) * each;
                }
                _ => {}
            }
        };
    }
    if number < s.good {
        return None;
    }
    match blocks(s, plan, codes, scaled, out) {
        Ok(n) if !s.bits.over() => Some(n),
        _ => {
            s.good = match each {
                0 => u32::MAX,
                _ => (number / each + 1) * each,
            };
            None
        }
    }
}

/// A unit's blocks, each to its last word.
fn blocks(
    s: &mut Scan<'_>,
    plan: &Plan,
    codes: &[[Codes; 2]; 2],
    scaled: &[[i32; 64]; 3],
    out: &mut [u32; MOST_BLOCKS * 64],
) -> Result<usize, Bad> {
    let mut n = 0;
    for (k, part) in plan.part[..plan.parts].iter().enumerate() {
        let (first, rest) = (
            &codes[0][usize::from(part.codes.0 & 1)],
            &codes[1][usize::from(part.codes.1 & 1)],
        );
        let steps = &scaled[k];
        // The middle of JPEG's range, in the chip's.
        let middle = if k == 0 { 1_031_614 } else { 1024 * 1024 };
        for _ in 0..part.size.0 * part.size.1 {
            let len = s.bits.code(first)?;
            if len > 11 {
                return Err(Bad);
            }
            s.dc[k] = (s.dc[k] + s.bits.value(len.into())).clamp(-2048, 2047);
            let v = (s.dc[k] * steps[0] + middle + 512) >> 10;
            let out = out.get_mut(n..n + 64).ok_or(Bad)?;
            out[0] = word(0, v.clamp(0, 2047), false);
            let mut m = 1;
            let mut at = 1;
            while at < 64 {
                let v = s.bits.code(rest)?;
                let len = u32::from(v & 15);
                at += usize::from(v >> 4);
                if len == 0 {
                    if v != 0xF0 {
                        break;
                    }
                    at += 1;
                    continue;
                }
                if at > 63 || len > 10 {
                    return Err(Bad);
                }
                let v = (s.bits.value(len) * steps[at] + 512) >> 10;
                if v != 0 {
                    out[m] = word(SCANS[0][at].into(), v.clamp(-2048, 2047), false);
                    m += 1;
                }
                at += 1;
            }
            out[m - 1] |= 1;
            n += m;
        }
    }
    Ok(n)
}

impl Decoder {
    /// Nothing seen yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            size: (0, 0),
            plan: Plan {
                size: (0, 0),
                parts: 0,
                part: [Part {
                    size: (0, 0),
                    steps: 0,
                    codes: (0, 0),
                }; 3],
                restart: 0,
            },
            steps: [[1; 64]; 4],
            codes: [[Codes::NONE; 2]; 2],
            scaled: [[0; 64]; 3],
            unit: [0; MOST_BLOCKS * 64],
            words: [0; 6 * 64],
            count: 0,
            lower: [0; 2 * 64],
            low: 0,
            color: [[0; 64]; 2],
            begun: false,
        }
    }

    /// Ready for a film of `size`.
    ///
    /// # Errors
    /// Larger than the chip's road takes, or of no size.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn begin(&mut self, size: (u16, u16)) -> Result<(), Error> {
        (self.size, self.begun) = (size, false);
        let (cols, rows) = self.blocks();
        if cols == 0 || rows == 0 || cols > MOST_COLS || cols * rows > MOST_MBS {
            return Err(Error::Refused(Refused::Size));
        }
        self.tables(&USUAL)
    }

    /// The film's size in pixels.
    #[must_use]
    pub const fn size(&self) -> (u16, u16) {
        self.size
    }

    /// The film's macroblocks, across and down.
    #[must_use]
    pub fn blocks(&self) -> (usize, usize) {
        (
            usize::from(self.size.0).div_ceil(16),
            usize::from(self.size.1).div_ceil(16),
        )
    }

    /// Bytes [`Self::picture`] needs of its caller: where color is kept for
    /// every row, a row of units waits there for the one below it.
    #[must_use]
    pub fn room(&self) -> usize {
        self.blocks().0 * COLUMN
    }

    /// A `DHT` segment's tables.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn tables(&mut self, mut b: &[u8]) -> Result<(), Error> {
        while let Some((&id, rest)) = b.split_first() {
            let (counts, rest) = rest.split_at_checked(16).ok_or(Error::Header)?;
            let n = counts.iter().map(|&n| usize::from(n)).sum::<usize>();
            let (values, rest) = rest.split_at_checked(n).ok_or(Error::Header)?;
            if n > 256 || id & 0xEE != 0 {
                return Err(Error::Header);
            }
            self.codes[usize::from(id >> 4)][usize::from(id & 1)].set(counts, values)?;
            b = rest;
        }
        Ok(())
    }

    /// The picture in `data`: its description read, up to its coefficients.
    ///
    /// # Errors
    /// A header that makes no sense, or a tool refused by name.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn find(&mut self, data: &[u8]) -> Result<Picture, Error> {
        let mut at = 0;
        let mut plan = Plan::default();
        loop {
            at += data
                .get(at..)
                .and_then(|d| d.iter().position(|&b| b == 0xFF))
                .ok_or(Error::Header)?;
            let mark = *data.get(at + 1).ok_or(Error::Header)?;
            if mark == 0xFF {
                at += 1;
                continue;
            }
            at += 2;
            if matches!(mark, 0 | 1 | 0xD0..=0xD9) {
                continue;
            }
            let len = match data.get(at..at + 2) {
                Some(&[a, b]) => usize::from(u16::from_be_bytes([a, b])),
                _ => return Err(Error::Header),
            };
            let b = data.get(at + 2..at + len).ok_or(Error::Header)?;
            at += len;
            match mark {
                0xDB => self.step_tables(b)?,
                0xC4 => self.tables(b)?,
                0xDD if b.len() >= 2 => {
                    plan.restart = u16::from_be_bytes([b[0], b[1]]).into();
                }
                0xC0 | 0xC1 => self.frame(b, &mut plan)?,
                0xC2..=0xCF if mark != 0xCC => return Err(Error::Refused(Refused::Other)),
                0xDA => {
                    self.scan(b, &mut plan)?;
                    (self.plan, self.begun) = (plan, true);
                    return Ok(Picture { at });
                }
                _ => {}
            }
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn step_tables(&mut self, mut b: &[u8]) -> Result<(), Error> {
        while let Some((&id, rest)) = b.split_first() {
            let (table, rest) = rest.split_at_checked(64).ok_or(Error::Header)?;
            // (16-bit steps are no baseline picture's)
            let to = self.steps.get_mut(usize::from(id)).ok_or(Error::Header)?;
            to.copy_from_slice(table);
            b = rest;
        }
        Ok(())
    }

    /// `SOF0`: the size and how the color lies.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn frame(&self, b: &[u8], plan: &mut Plan) -> Result<(), Error> {
        let other = Err(Error::Refused(Refused::Other));
        if b.len() < 6 {
            return Err(Error::Header);
        }
        let half = |k: usize| u16::from_be_bytes([b[k], b[k + 1]]);
        plan.size = (half(3), half(1));
        plan.parts = b[5].into();
        if b[0] != 8 || !matches!(plan.parts, 1 | 3) {
            return other;
        }
        if b.len() < 6 + 3 * plan.parts {
            return Err(Error::Header);
        }
        let blocks = |(w, h): (u16, u16)| (w.div_ceil(16), h.div_ceil(16));
        if blocks(plan.size) != blocks(self.size) {
            // Before any picture was right it is the film's own way: a
            // field at a time. Later it is damage.
            let field = plan.size.0.div_ceil(16) == self.size.0.div_ceil(16)
                && plan.size.1.abs_diff(self.size.1 / 2) <= 8;
            return Err(match (self.begun, field) {
                (true, _) => Error::Header,
                (_, true) => Error::Refused(Refused::Interlaced),
                _ => Error::Refused(Refused::Size),
            });
        }
        for (part, b) in plan.part.iter_mut().zip(b[6..].as_chunks::<3>().0) {
            part.size = (b[1] >> 4, b[1] & 15);
            part.steps = b[2] & 3;
        }
        if plan.parts == 1 {
            // (one component's unit is one block, whatever it says)
            plan.part[0].size = (1, 1);
            return Ok(());
        }
        let (w, h) = plan.part[0].size;
        let fits = |p: &Part| {
            matches!(p.size.0, 1 | 2) && matches!(p.size.1, 1 | 2) && p.size.0 <= w && p.size.1 <= h
        };
        let count: u8 = plan.part.iter().map(|p| p.size.0 * p.size.1).sum();
        if !plan.part.iter().all(fits) || usize::from(count) > MOST_BLOCKS {
            return other;
        }
        Ok(())
    }

    /// `SOS`: which codes each component has; then its steps in our range.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn scan(&mut self, b: &[u8], plan: &mut Plan) -> Result<(), Error> {
        if plan.parts == 0 || b.len() < 1 + 2 * plan.parts {
            return Err(Error::Header);
        }
        if usize::from(b[0]) != plan.parts {
            // (a component at a time: nothing films do)
            return Err(Error::Refused(Refused::Other));
        }
        for (k, part) in plan.part[..plan.parts].iter_mut().enumerate() {
            let c = b[2 + 2 * k];
            part.codes = (c >> 4, c & 15);
            // 219 and 224 levels of video's for JPEG's 255.
            let range = if k == 0 { 219 * 1024 } else { 224 * 1024 };
            let steps = &self.steps[usize::from(part.steps)];
            for (to, &s) in self.scaled[k].iter_mut().zip(steps) {
                *to = (i32::from(s) * range + 127) / 255;
            }
        }
        Ok(())
    }

    /// `picture`'s macroblocks, parsed out of the `data` it was found in;
    /// `kept`: [`Self::room`]'s bytes.
    ///
    /// # Errors
    /// The sink's own.
    pub fn picture<S: Sink>(
        &mut self,
        data: &[u8],
        picture: &Picture,
        kept: &mut [u8],
        sink: &mut S,
    ) -> Result<Report, S::Error> {
        let mut report = Report::default();
        let plan = self.plan;
        let (cols, rows) = self.blocks();
        let mut s = Scan {
            bits: Bits {
                data: data.get(picture.at..).unwrap_or(&[]),
                at: 0,
                hold: 0,
                n: 0,
                none: 0,
            },
            dc: [0; 3],
            next: 0,
            good: 0,
        };
        let (w, h) = plan.part[0].size;
        // Units in a macroblock and in the picture, across and down.
        let (across, down) = (2 / usize::from(w.max(1)), 2 / usize::from(h.max(1)));
        let units = usize::from(plan.size.0).div_ceil(8 * usize::from(w.max(1)));
        let lines = usize::from(plan.size.1).div_ceil(8 * usize::from(h.max(1)));
        let straight = across * down == 1 && plan.part[1].size == (1, 1);
        for row in 0..rows {
            if down == 2 {
                self.keep(&mut s, units, kept);
            }
            let below = down == 1 || row * 2 + 1 < lines;
            // Where in the kept row the next unit is.
            let mut at = 0;
            for col in 0..cols {
                (self.count, self.low) = (0, 0);
                let mut good = true;
                if straight {
                    match unit(&mut s, &plan, &self.codes, &self.scaled, &mut self.unit) {
                        Some(n) => self.count = n,
                        None => good = false,
                    }
                } else {
                    self.color = [[0; 64]; 2];
                    let from = at;
                    for y in 0..down {
                        if y == 1 && !below {
                            at = from;
                        }
                        let mut had = None;
                        for x in 0..across {
                            // (past the edge the last unit stands again)
                            if col * across + x < units {
                                had = if y + 1 < down || !below {
                                    self.kept(kept, &mut at)
                                } else {
                                    unit(&mut s, &plan, &self.codes, &self.scaled, &mut self.unit)
                                };
                            }
                            match had {
                                Some(n) if good => self.place(&plan, n, (x, y), (across, down)),
                                _ => good = false,
                            }
                        }
                    }
                    if good {
                        self.close(&plan);
                    }
                }
                let still = Vectors::new([Mv { x: 0, y: 0 }; 4], false);
                let (prediction, coded) = if good {
                    (Prediction::Intra, 0x3F)
                } else {
                    report.concealed += 1;
                    self.count = 0;
                    (Prediction::Past(&still), 0)
                };
                report.words += self.count as u32;
                let words = if straight {
                    &self.unit[..]
                } else {
                    &self.words[..]
                };
                sink.macroblock(&Macroblock {
                    col: col as u32,
                    row: row as u32,
                    prediction,
                    coded,
                    words: &words[..self.count],
                })?;
            }
        }
        Ok(report)
    }

    /// Reads a row of `units` and keeps it.
    fn keep(&mut self, s: &mut Scan<'_>, units: usize, kept: &mut [u8]) {
        let mut to = kept.as_chunks_mut::<4>().0.iter_mut();
        for _ in 0..units {
            let n = unit(s, &self.plan, &self.codes, &self.scaled, &mut self.unit);
            let words = match n {
                Some(n) => &self.unit[..n],
                None => &[LOST],
            };
            for (&w, to) in words.iter().zip(&mut to) {
                *to = w.to_ne_bytes();
            }
        }
    }

    /// The kept unit at `*at`, which moves on past it.
    fn kept(&mut self, kept: &[u8], at: &mut usize) -> Option<usize> {
        let blocks: usize = self.plan.part[..self.plan.parts]
            .iter()
            .map(|p| usize::from(p.size.0 * p.size.1))
            .sum();
        let (mut n, mut ended) = (0, 0);
        for w in kept.get(*at..)?.as_chunks().0 {
            let w = u32::from_ne_bytes(*w);
            *at += 4;
            if w == LOST {
                return None;
            }
            *self.unit.get_mut(n)? = w;
            n += 1;
            ended += usize::from(w & 1 != 0);
            if ended == blocks {
                return Some(n);
            }
        }
        None
    }

    /// The unit's `n` words into the macroblock: it is unit `at` of
    /// `of` there.
    fn place(&mut self, plan: &Plan, n: usize, at: (usize, usize), of: (usize, usize)) {
        let mut words = self.unit[..n].iter();
        for (k, part) in plan.part[..plan.parts].iter().enumerate() {
            let (w, h) = (usize::from(part.size.0), usize::from(part.size.1));
            for b in 0..w * h {
                if k == 0 {
                    let (out, n) = if w == 1 && b == 1 {
                        (&mut self.lower[..], &mut self.low)
                    } else {
                        (&mut self.words[..], &mut self.count)
                    };
                    for &v in words.by_ref() {
                        if let Some(to) = out.get_mut(*n) {
                            *to = v;
                            *n += 1;
                        }
                        if v & 1 != 0 {
                            break;
                        }
                    }
                    continue;
                }
                // Which half of the macroblock's block this one is, if any.
                let which = |unit: usize, units: usize, b: usize, blocks: usize| {
                    if units * blocks == 1 {
                        0
                    } else {
                        1 + (unit * blocks + b).min(1)
                    }
                };
                let x = &HALVES[which(at.0, of.0, b % w, w)];
                let y = &HALVES[which(at.1, of.1, b / w, h)];
                let to = &mut self.color[k - 1];
                for &v in words.by_ref() {
                    let (col, row) = ((v >> 1 & 7) as usize, (v >> 4 & 7) as usize);
                    let value = v as i32 >> 16;
                    for (y, to) in y.iter().zip(to.as_chunks_mut::<8>().0) {
                        let part = (value * i32::from(y[row])) >> 4;
                        if part == 0 {
                            continue;
                        }
                        if of.0 * w == 1 {
                            to[col] += part;
                            continue;
                        }
                        for (x, to) in x.iter().zip(to) {
                            *to += ((part >> 4) * i32::from(x[col])) >> 8;
                        }
                    }
                    if v & 1 != 0 {
                        break;
                    }
                }
            }
        }
    }

    /// The macroblock's color blocks, from what was put together.
    fn close(&mut self, plan: &Plan) {
        for &v in &self.lower[..self.low] {
            if let Some(to) = self.words.get_mut(self.count) {
                *to = v;
                self.count += 1;
            }
        }
        for color in &self.color {
            let from = self.count;
            for (k, &v) in color.iter().enumerate() {
                let v = (v + 128) >> 8;
                if k == 0 || v != 0 {
                    // No color at all: the middle.
                    let v = if plan.parts == 1 { 1024 } else { v };
                    if let Some(to) = self.words.get_mut(self.count) {
                        *to = word(k as u32, v.clamp(-2048, 2047), false);
                        self.count += 1;
                    }
                }
            }
            if self.count > from {
                self.words[self.count - 1] |= 1;
            }
        }
    }
}

impl Decoder {
    /// [`Self::new`] made straight into `slot`.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Decoder {
            size: (0, 0),
            plan: Plan::default(),
            steps: @each [1; 64],
            codes: @each [Codes::NONE; 2],
            scaled: @each [0; 64],
            unit: @each 0,
            words: @each 0,
            count: 0,
            lower: @each 0,
            low: 0,
            color: @each [0; 64],
            begun: false,
        })
    }
}
