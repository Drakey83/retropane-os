//! MPEG-1 and MPEG-2 video, the CPU's half: a stream parsed into the
//! macroblocks `rp-mpeg4` hands on, for the 2700G's decoder (ADR-0042
//! amendment A). Written from ITU-T H.262.
//!
//! **What other decoders do.** libmpeg2 and FFmpeg fill a table of 64 a
//! block, correct its sum, and run the transform and prediction on the
//! CPU. **Here** a coefficient leaves the bit reader as the word the chip
//! takes. The standard's correction (a block's sum made odd by its last
//! place) needs only the sum's lowest bit, kept as the words go by, and at
//! most one more word: no table is filled or cleared.
//!
//! **Taken:** MPEG-1 and MPEG-2 at 4:2:0, pictures coded whole: I, P and
//! B, both coefficient tables, both scans, both quantiser scales, 8 to 11
//! bits of first coefficient, matrices of the stream's own. **Refused, by
//! name** ([`Refused`]): pictures that may use fields, which the chip
//! can't draw turned; 4:2:2 and 4:4:4; scalable streams.
//!
//! **Security.** A stream is untrusted: every length, place and vector is
//! checked, each macroblock is handed over exactly once whatever the data
//! ([`Report::concealed`] counts the ones copied), and nothing here can
//! panic or loop on any input (fuzzed in the tests).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

mod tables;
#[cfg(test)]
mod tests;

pub use rp_mpeg4::{Error, Kind, Refused, Report};
use rp_mpeg4::{
    MOST_COLS, MOST_MBS, Macroblock, Mv, Prediction, SCANS, Sink, Vectors,
    bits::{Bits, Header},
    word,
};
use tables::{
    CBP, DC_CHROMA, DC_LUMA, END, ESCAPE, INTRA_MATRIX, Lookup, MORE, MOTION, STEP, STEPS,
    STUFFING, TABLE_ONE, TABLE_ZERO, TYPE_B, TYPE_I, TYPE_P, kind,
};

/// The stream's own description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sequence {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
    /// Pictures a second, as a ratio.
    pub rate: (u32, u32),
    /// The shape code as the stream has it: a pixel's in MPEG-1, the
    /// picture's in MPEG-2.
    pub aspect: u8,
    /// MPEG-2 (its header had the extension).
    pub mpeg2: bool,
    /// Every picture of it is progressive.
    pub progressive: bool,
    /// 4:2:0.
    plain: bool,
}

impl Sequence {
    /// Macroblocks across and down. A stream that may be interlaced is
    /// coded in whole pairs of rows.
    #[must_use]
    pub const fn size(&self) -> (usize, usize) {
        let h = self.height as usize;
        (
            (self.width as usize).div_ceil(16),
            if self.progressive {
                h.div_ceil(16)
            } else {
                h.div_ceil(32) * 2
            },
        )
    }
}

/// A picture found in the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its kind.
    pub kind: Kind,
    /// Its place in its group, in the order of showing (0 to 1023).
    pub order: u16,
    /// How long it is shown, in half pictures: 2, or more where film was
    /// stretched to television's rate.
    pub halves: u8,
    /// Vector ranges: past across and down, future across and down.
    codes: [u8; 4],
    /// MPEG-1: vectors in whole pixels, past and future.
    whole: [bool; 2],
    /// Bits of first coefficient past 8.
    precision: u8,
    /// Intra macroblocks carry a vector too, for a damaged stream.
    spare_vectors: bool,
    uneven_steps: bool,
    second_table: bool,
    second_scan: bool,
    /// Bytes into the data where its first slice's start code is.
    at: usize,
}

/// The stream is damaged here.
struct Bad;

const MOST_WORDS: usize = 6 * 65;

/// The decoder: under 2 KB, no picture and no row of one.
pub struct Decoder {
    sequence: Option<Sequence>,
    /// A picture's header waiting for its first slice, and whether what
    /// followed it said a tool this refuses.
    open: Option<(Picture, bool)>,
    intra: [u8; 64],
    inter: [u8; 64],
    words: [u32; MOST_WORDS],
    count: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Where a start code's last byte is, from byte `from` on.
fn start_code(data: &[u8], from: usize) -> Option<usize> {
    let mut at = from + 2;
    // The third byte says how far on the next chance is.
    loop {
        match *data.get(at)? {
            0 => at += 1,
            1 if data[at - 1] == 0 && data[at - 2] == 0 => {
                return (at + 1 < data.len()).then_some(at + 1);
            }
            _ => at += 3,
        }
    }
}

#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn matrix(b: &mut Header, to: &mut [u8; 64]) -> Result<(), Error> {
    for &at in &SCANS[0] {
        // 0 is forbidden; as a step it would only make nothing.
        to[usize::from(at)] = b.get(8) as u8;
    }
    if b.over() {
        return Err(Error::Header);
    }
    Ok(())
}

/// A code of a small table: its value.
#[inline(always)]
fn small(b: &mut Bits, bits: u32, t: &[u16]) -> Result<u16, Bad> {
    coded(b, t[b.peek(bits) as usize % t.len()])
}

/// The value of a table's entry, its code passed over.
#[inline(always)]
fn coded(b: &mut Bits, e: u16) -> Result<u16, Bad> {
    if e == 0 {
        return Err(Bad);
    }
    b.skip(u32::from(e & 15));
    Ok(e >> 4)
}

/// How a slice's macroblocks are built on others.
#[derive(Clone, Copy, PartialEq, Eq)]
struct On {
    past: bool,
    future: bool,
}

/// A slice's own numbers while it is parsed.
struct Slice<'a> {
    b: Bits<'a>,
    /// Twice the step, as the standard's MPEG-2 formula has it.
    step: i32,
    /// The three first coefficients the next ones are told from.
    dc: [i32; 3],
    /// The vector predictors: past, future.
    last: [Mv; 2],
    /// The last macroblock's references, for a skipped one in B.
    on: On,
}

impl Decoder {
    /// Nothing seen yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sequence: None,
            open: None,
            intra: INTRA_MATRIX,
            inter: [16; 64],
            words: [0; MOST_WORDS],
            count: 0,
        }
    }

    /// [`Self::new`] made straight into `slot`: made whole and moved, it
    /// was part of an 8 KB frame.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Decoder {
            sequence: None,
            open: None,
            intra: INTRA_MATRIX,
            inter: [16; 64],
            words: @each 0,
            count: 0,
        })
    }

    /// As [`Self::new`], in place.
    pub fn clear(&mut self) {
        self.sequence = None;
        self.open = None;
        self.count = 0;
    }

    /// The stream's description, once one was read.
    #[must_use]
    pub const fn sequence(&self) -> Option<&Sequence> {
        self.sequence.as_ref()
    }

    /// The next picture in `data` from byte `*from` on, descriptions read
    /// on the way; `*from` moves to its first slice, so a second call finds
    /// the picture after it. `None`: no more.
    ///
    /// # Errors
    /// A header that makes no sense, or a tool refused by name.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn find(&mut self, data: &[u8], from: &mut usize) -> Result<Option<Picture>, Error> {
        while let Some(at) = start_code(data, *from) {
            let code = data[at];
            *from = at + 1;
            let mut b = Header::new(&data[*from..]);
            match code {
                0x01..=0xAF => {
                    // The first slice after a picture's header; the others
                    // are that picture's own.
                    let Some((mut picture, fields)) = self.open.take() else {
                        continue;
                    };
                    let s = self.sequence.as_ref().ok_or(Error::NoVol)?;
                    let (cols, rows) = s.size();
                    if cols == 0 || rows == 0 || cols > MOST_COLS || cols * rows > MOST_MBS {
                        return Err(Error::Refused(Refused::Size));
                    }
                    if !s.plain {
                        return Err(Error::Refused(Refused::Other));
                    }
                    if fields {
                        return Err(Error::Refused(Refused::Interlaced));
                    }
                    if picture.codes[..2].contains(&0) && picture.kind != Kind::I
                        || picture.codes[2..].contains(&0) && picture.kind == Kind::B
                    {
                        return Err(Error::Header);
                    }
                    picture.at = at - 3;
                    return Ok(Some(picture));
                }
                0x00 => {
                    self.open = None;
                    self.open = Some((picture_header(&mut b)?, false));
                }
                0xB3 => self.read_sequence(&mut b)?,
                0xB5 => self.read_extension(&mut b)?,
                _ => {}
            }
        }
        *from = data.len();
        Ok(None)
    }

    fn read_sequence(&mut self, b: &mut Header) -> Result<(), Error> {
        const RATES: [(u32, u32); 9] = [
            (25, 1),
            (24_000, 1001),
            (24, 1),
            (25, 1),
            (30_000, 1001),
            (30, 1),
            (50, 1),
            (60_000, 1001),
            (60, 1),
        ];
        let (width, height) = (b.get(12) as u16, b.get(12) as u16);
        let aspect = b.get(4) as u8;
        let rate = RATES[(b.get(4) as usize).min(RATES.len() - 1)];
        b.skip(30);
        // Kept back until all of it is read: a cut header changes nothing.
        let (mut intra, mut inter) = (INTRA_MATRIX, [16; 64]);
        if b.flag() {
            matrix(b, &mut intra)?;
        }
        if b.flag() {
            matrix(b, &mut inter)?;
        }
        if b.over() {
            return Err(Error::Header);
        }
        (self.intra, self.inter) = (intra, inter);
        self.sequence = Some(Sequence {
            width,
            height,
            rate,
            aspect,
            mpeg2: false,
            progressive: true,
            plain: true,
        });
        Ok(())
    }

    fn read_extension(&mut self, b: &mut Header) -> Result<(), Error> {
        match b.get(4) {
            1 => {
                let Some(s) = &mut self.sequence else {
                    return Ok(());
                };
                b.skip(8);
                s.progressive = b.flag();
                s.plain = b.get(2) == 1;
                // Two more bits of each size on top. A size past 14 bits
                // can't be; one past the frame is refused at its picture.
                s.width = s.width & 0xFFF | (b.get(2) as u16) << 12;
                s.height = s.height & 0xFFF | (b.get(2) as u16) << 12;
                b.skip(12 + 1 + 8 + 1);
                let (n, d) = (b.get(2) + 1, b.get(5) + 1);
                if !s.mpeg2 {
                    s.rate = (s.rate.0 * n, s.rate.1 * d);
                }
                s.mpeg2 = true;
            }
            3 => {
                if b.flag() {
                    matrix(b, &mut self.intra)?;
                }
                if b.flag() {
                    matrix(b, &mut self.inter)?;
                }
                // The two after are chroma's of other formats.
            }
            8 => {
                let progressive = self.sequence.as_ref().is_some_and(|s| s.progressive);
                let Some((p, fields)) = &mut self.open else {
                    return Ok(());
                };
                for c in &mut p.codes {
                    // 15 is "none"; 10 to 14 are forbidden.
                    *c = match b.get(4) as u8 {
                        c @ 1..=9 => c,
                        _ => 0,
                    };
                }
                p.whole = [false; 2];
                p.precision = b.get(2) as u8;
                let whole = b.get(2) == 3;
                let top_first = b.flag();
                let frames_only = b.flag();
                p.spare_vectors = b.flag();
                p.uneven_steps = b.flag();
                p.second_table = b.flag();
                p.second_scan = b.flag();
                p.halves = match (b.flag(), progressive, top_first) {
                    (false, ..) => 2,
                    (true, false, _) => 3,
                    (true, true, false) => 4,
                    (true, true, true) => 6,
                };
                *fields = !(whole && frames_only);
            }
            // Scalable streams: the layers past the first make no sense
            // here.
            5 | 9 | 10 => return Err(Error::Refused(Refused::Other)),
            _ => {}
        }
        if b.over() {
            return Err(Error::Header);
        }
        Ok(())
    }

    /// Parses `picture`'s macroblocks out of the `data` it was found in,
    /// each to `sink`: every one of the picture exactly once, in order,
    /// whatever the data.
    ///
    /// # Errors
    /// The sink's own.
    pub fn picture<S: Sink>(
        &mut self,
        data: &[u8],
        picture: &Picture,
        sink: &mut S,
    ) -> Result<Report, S::Error> {
        let mut report = Report::default();
        let Some(s) = self.sequence else {
            return Ok(report);
        };
        let (cols, rows) = s.size();
        let all = cols * rows;
        let (mut mb, mut from) = (0, picture.at);
        while mb < all {
            let Some(at) = start_code(data, from) else {
                break;
            };
            from = at + 1;
            let row = match data[at] {
                code @ 0x01..=0xAF => usize::from(code) - 1,
                // The next picture, or the stream's end.
                0x00 | 0xB3 | 0xB7 | 0xB8 => break,
                _ => continue,
            };
            // A slice of a place already drawn is damage.
            if row >= rows || row * cols + cols <= mb {
                continue;
            }
            let mut slice = Slice {
                b: Bits::new(&data[from..]),
                step: 0,
                dc: [128 << picture.precision; 3],
                last: [Mv::default(); 2],
                on: On {
                    past: true,
                    future: false,
                },
            };
            let ok = self.slice(
                &mut slice,
                picture,
                (s.mpeg2, cols),
                (row * cols, all),
                &mut mb,
                &mut report,
                sink,
            )?;
            if ok {
                // Read to its end: the next code is no nearer than this.
                from = (from + slice.b.at() / 8).min(data.len());
            }
        }
        conceal(&mut mb, all, cols, &mut report, sink)?;
        Ok(report)
    }

    /// One slice, from the macroblock `first` of its row on; false where it
    /// is damaged.
    #[expect(clippy::too_many_arguments, reason = "one caller, split for size")]
    fn slice<S: Sink>(
        &mut self,
        s: &mut Slice,
        p: &Picture,
        (mpeg2, cols): (bool, usize),
        (first, all): (usize, usize),
        mb: &mut usize,
        report: &mut Report,
        sink: &mut S,
    ) -> Result<bool, S::Error> {
        if s.quantiser(p).is_err() {
            return Ok(false);
        }
        while s.b.flag() {
            s.b.skip(8);
            if s.b.over() {
                return Ok(false);
            }
        }
        let mut begun = false;
        loop {
            let Ok(step) = s.steps() else {
                return Ok(false);
            };
            let to = if begun { *mb } else { first } + step - 1;
            if to >= all || to < *mb {
                return Ok(false);
            }
            if !begun {
                // What no slice brought.
                conceal(mb, to, cols, report, sink)?;
                begun = true;
            } else if to > *mb {
                if p.kind == Kind::I {
                    return Ok(false);
                }
                s.dc = [128 << p.precision; 3];
                if p.kind == Kind::P {
                    s.last = [Mv::default(); 2];
                    s.on = On {
                        past: true,
                        future: false,
                    };
                } else if !(s.on.past || s.on.future) {
                    // Nothing to repeat after an intra one.
                    return Ok(false);
                }
                let (past, future) = (s.vectors(p, 0), s.vectors(p, 1));
                while *mb < to {
                    sink.macroblock(&Macroblock {
                        col: (*mb % cols) as u32,
                        row: (*mb / cols) as u32,
                        prediction: on(s.on, &past, &future),
                        coded: 0,
                        words: &[],
                    })?;
                    *mb += 1;
                }
            }
            self.count = 0;
            let Ok(coded) = self.macroblock(s, p, mpeg2) else {
                return Ok(false);
            };
            if s.b.over() {
                return Ok(false);
            }
            let (past, future) = (s.vectors(p, 0), s.vectors(p, 1));
            report.words += self.count as u32;
            sink.macroblock(&Macroblock {
                col: (*mb % cols) as u32,
                row: (*mb / cols) as u32,
                prediction: on(s.on, &past, &future),
                coded,
                words: &self.words[..self.count],
            })?;
            *mb += 1;
            // 23 zeros are a start code's, or the data's end.
            if *mb == all || s.b.peek(23) == 0 {
                return Ok(true);
            }
        }
    }

    /// One macroblock after its place: its words, and which blocks have
    /// them.
    fn macroblock(&mut self, s: &mut Slice, p: &Picture, mpeg2: bool) -> Result<u8, Bad> {
        let table = match p.kind {
            Kind::I => &TYPE_I,
            Kind::P => &TYPE_P,
            Kind::B => &TYPE_B,
        };
        let kind = small(&mut s.b, 6, table)?;
        let has = |bit: u16| kind & bit != 0;
        if has(kind::QUANT) {
            s.quantiser(p)?;
        }
        let intra = has(kind::INTRA);
        if intra {
            s.on = On {
                past: false,
                future: false,
            };
            if p.spare_vectors {
                s.vector(p, 0)?;
                if !s.b.flag() {
                    return Err(Bad);
                }
            } else {
                s.last = [Mv::default(); 2];
            }
        } else {
            s.dc = [128 << p.precision; 3];
            s.on = On {
                past: has(kind::PAST) || !has(kind::FUTURE),
                future: has(kind::FUTURE),
            };
            if has(kind::PAST) {
                s.vector(p, 0)?;
            } else if p.kind == Kind::P {
                s.last = [Mv::default(); 2];
            }
            if has(kind::FUTURE) {
                s.vector(p, 1)?;
            }
        }
        let coded = if intra {
            63
        } else if has(kind::PATTERN) {
            small(&mut s.b, 9, &CBP)? as u8
        } else {
            0
        };
        let table = if intra && p.second_table {
            &TABLE_ONE
        } else {
            &TABLE_ZERO
        };
        for n in 0..6 {
            if coded >> (5 - n) & 1 != 0 {
                self.block(s, p, (mpeg2, intra), n, table)?;
            }
        }
        Ok(coded)
    }

    /// One block's coefficients, scaled, as words.
    fn block(
        &mut self,
        s: &mut Slice,
        p: &Picture,
        (mpeg2, intra): (bool, bool),
        n: usize,
        table: &Lookup,
    ) -> Result<(), Bad> {
        let scan = &SCANS[if p.second_scan { 2 } else { 0 }];
        let matrix = if intra { &self.intra } else { &self.inter };
        let first = self.count;
        let b = &mut s.b;
        let (mut at, mut sum) = (0, 0);
        if intra {
            let (part, e) = if n < 4 {
                (0, DC_LUMA.at(b.peek(9)))
            } else {
                (n - 3, DC_CHROMA.at(b.peek(10)))
            };
            let size = u32::from(coded(b, e)?);
            if size > 0 {
                let v = b.get(size) as i32;
                // The upper half as it is, the lower one below nothing.
                let v = if v >> (size - 1) == 0 {
                    v - (1 << size) + 1
                } else {
                    v
                };
                s.dc[part] += v;
            }
            // Eight bits of it whatever the stream claims.
            let v = s.dc[part];
            if v < 0 || v >> (8 + p.precision) != 0 {
                return Err(Bad);
            }
            let v = v << (3 - p.precision);
            sum ^= v;
            self.words[self.count] = word(0, v, false);
            self.count += 1;
            at = 1;
        }
        loop {
            let (run, level) = if at == 0 && b.peek(1) != 0 {
                // A block's first coefficient can't be its end.
                b.skip(1);
                (0, if b.flag() { -1 } else { 1 })
            } else {
                let e = table.at(b.peek(16));
                if e == 0 {
                    return Err(Bad);
                }
                b.skip(u32::from(e & 31));
                let level = i32::from(e >> 5 & 63);
                match (level, e >> 11) {
                    (0, END) => break,
                    (0, ESCAPE) => escape(b, mpeg2)?,
                    (_, run) => (run as usize, if b.flag() { -level } else { level }),
                }
            };
            at += run;
            let Some(&place) = scan.get(at) else {
                return Err(Bad);
            };
            at += 1;
            let w = i32::from(matrix[usize::from(place)]) * s.step;
            let v = if intra {
                level * 2 * w / 32
            } else {
                (level * 2 + level.signum()) * w / 32
            };
            let v = if mpeg2 {
                v.clamp(-2048, 2047)
            } else {
                // MPEG-1 makes every coefficient odd, towards nothing.
                (v - if v & 1 == 0 { v.signum() } else { 0 }).clamp(-2048, 2047)
            };
            sum ^= v;
            self.words[self.count] = word(place.into(), v, false);
            self.count += 1;
        }
        if self.count == first {
            return Err(Bad);
        }
        if mpeg2 && sum & 1 == 0 {
            // The sum made odd by the last place (7.4.4).
            let last = &mut self.words[self.count - 1];
            if *last >> 1 & 63 == 63 {
                *last ^= 1 << 16;
            } else {
                self.words[self.count] = word(63, 1, false);
                self.count += 1;
            }
        }
        self.words[self.count - 1] |= 1;
        Ok(())
    }
}

/// A coefficient written out: its run and its level.
fn escape(b: &mut Bits, mpeg2: bool) -> Result<(usize, i32), Bad> {
    let run = b.get(6) as usize;
    let level = if mpeg2 {
        (b.get(12) << 20) as i32 >> 20
    } else {
        match (b.get(8) << 24) as i32 >> 24 {
            0 => b.get(8) as i32,
            -128 => b.get(8) as i32 - 256,
            v => v,
        }
    };
    if level == 0 {
        return Err(Bad);
    }
    Ok((run, level))
}

#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn picture_header(b: &mut Header) -> Result<Picture, Error> {
    let order = b.get(10) as u16;
    let kind = match b.get(3) {
        1 => Kind::I,
        2 => Kind::P,
        3 => Kind::B,
        _ => return Err(Error::Header),
    };
    b.skip(16);
    let (mut whole, mut codes) = ([false; 2], [0; 4]);
    let ways = match kind {
        Kind::I => 0,
        Kind::P => 1,
        Kind::B => 2,
    };
    for way in 0..ways {
        whole[way] = b.flag();
        let c = b.get(3) as u8;
        (codes[way * 2], codes[way * 2 + 1]) = (c, c);
    }
    if b.over() {
        return Err(Error::Header);
    }
    Ok(Picture {
        kind,
        order,
        halves: 2,
        codes,
        whole,
        precision: 0,
        spare_vectors: false,
        uneven_steps: false,
        second_table: false,
        second_scan: false,
        at: 0,
    })
}

fn on<'a>(on: On, past: &'a Vectors, future: &'a Vectors) -> Prediction<'a> {
    match (on.past, on.future) {
        (false, false) => Prediction::Intra,
        (true, false) => Prediction::Past(past),
        (false, true) => Prediction::Future(future),
        (true, true) => Prediction::Both(past, future),
    }
}

/// Copies the past picture's macroblocks from `*mb` up to `to`.
fn conceal<S: Sink>(
    mb: &mut usize,
    to: usize,
    cols: usize,
    report: &mut Report,
    sink: &mut S,
) -> Result<(), S::Error> {
    while *mb < to {
        sink.macroblock(&Macroblock {
            col: (*mb % cols) as u32,
            row: (*mb / cols) as u32,
            prediction: Prediction::Past(&Vectors::default()),
            coded: 0,
            words: &[],
        })?;
        report.concealed += 1;
        *mb += 1;
    }
    Ok(())
}

impl Slice<'_> {
    fn quantiser(&mut self, p: &Picture) -> Result<(), Bad> {
        let code = self.b.get(5);
        if code == 0 {
            return Err(Bad);
        }
        self.step = if p.uneven_steps {
            STEPS[code as usize].into()
        } else {
            code as i32 * 2
        };
        Ok(())
    }

    /// How far on the next macroblock is, 1 the one after.
    fn steps(&mut self) -> Result<usize, Bad> {
        let mut more = 0;
        loop {
            let e = STEP.at(self.b.peek(11));
            match coded(&mut self.b, e)? {
                MORE if more < MOST_MBS => more += 33,
                MORE => return Err(Bad),
                STUFFING if self.b.over() => return Err(Bad),
                STUFFING => {}
                n => return Ok(more + usize::from(n)),
            }
        }
    }

    /// Reads one vector: `way` 0 the past reference's, 1 the future's.
    fn vector(&mut self, p: &Picture, way: usize) -> Result<(), Bad> {
        for down in 0..2 {
            let bits = u32::from(p.codes[way * 2 + down].max(1)) - 1;
            let code = {
                let e = MOTION.at(self.b.peek(10));
                i32::from(coded(&mut self.b, e)?)
            };
            let mut by = code;
            if code != 0 {
                let back = self.b.flag();
                if bits > 0 {
                    by = ((code - 1) << bits) + self.b.get(bits) as i32 + 1;
                }
                if back {
                    by = -by;
                }
            }
            let last = &mut self.last[way];
            let v = if down == 0 { &mut last.x } else { &mut last.y };
            // Kept in its range by going round, as the standard has it.
            let up = 27 - bits;
            *v = ((i32::from(*v) + by) << up >> up) as i16;
        }
        Ok(())
    }

    /// One way's vectors for the macroblock.
    fn vectors(&self, p: &Picture, way: usize) -> Vectors {
        let mut v = self.last[way];
        if p.whole[way] {
            v = Mv {
                x: v.x * 2,
                y: v.y * 2,
            };
        }
        Vectors {
            luma: [v; 4],
            four: false,
            // Halved towards nothing, unlike MPEG-4's.
            chroma: Mv {
                x: v.x / 2,
                y: v.y / 2,
            },
            fine: false,
        }
    }
}
