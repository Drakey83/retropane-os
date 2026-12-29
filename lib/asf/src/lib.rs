//! ASF, the file of Windows Media sound and films (`.wma`, `.wmv`, `.asf`).
//!
//! What the bytes mean is read from FFmpeg's reader (`asfdec_f.c`, `asf.c`,
//! `asf.h` and `asf_tags.c` of release 7.1), not from Microsoft's
//! description, whose license bars published source:
//!
//! > Copyright (c) 2000, 2001 Fabrice Bellard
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
//! This crate is under the same license.
//!
//! **What others do.** FFmpeg walks the file from where it stands, gathers
//! each frame into memory of its own, and seeks by an index at the file's
//! end or by reading frames until one fits. **Here** a file's packets are
//! all one size, so packet `n` is found by a multiplication: a [`Walk`]
//! starts at any of them, a place in time is found by halving with a dozen
//! small reads and no index, a damaged packet costs itself alone, and a
//! frame's bytes are told by where they lie, for the caller to read straight
//! to where it wants them.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

/// The file.
pub trait Source {
    /// Fills `out` from byte `at`; false if it could not, all of it.
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool;
    /// Its length in bytes.
    fn size(&self) -> u64;
}

impl Source for &[u8] {
    fn read(&mut self, at: u64, out: &mut [u8]) -> bool {
        let part = usize::try_from(at)
            .ok()
            .and_then(|at| self.get(at..)?.get(..out.len()));
        part.map(|p| out.copy_from_slice(p)).is_some()
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

/// Why a file can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It is no ASF.
    Kind,
    /// Its bytes could not be read.
    Read,
    /// Its structure makes no sense.
    Broken,
    /// It is copy-protected.
    Locked,
}

type Name = [u8; 16];
const HEADER: Name = *b"\x30\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\x00\xAA\x00\x62\xCE\x6C";
const DATA: Name = *b"\x36\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\x00\xAA\x00\x62\xCE\x6C";
const FILE: Name = *b"\xA1\xDC\xAB\x8C\x47\xA9\xCF\x11\x8E\xE4\x00\xC0\x0C\x20\x53\x65";
const STREAM: Name = *b"\x91\x07\xDC\xB7\xB7\xA9\xCF\x11\x8E\xE6\x00\xC0\x0C\x20\x53\x65";
/// A stream's longer description, which may hold a [`STREAM`].
const LONGER: Name = *b"\xCB\xA5\xE6\x14\x72\xC6\x32\x43\x83\x99\xA9\x69\x52\x06\x5B\x5A";
/// More of the header, one level down.
const MORE: Name = *b"\xB5\x03\xBF\x5F\x2E\xA9\xCF\x11\x8E\xE3\x00\xC0\x0C\x20\x53\x65";
/// Places by time, after the packets.
const INDEX: Name = *b"\x90\x08\x00\x33\xB1\xE5\xCF\x11\x89\xF4\x00\xA0\xC9\x03\x49\xCB";
const WORDS: Name = *b"\x33\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\x00\xAA\x00\x62\xCE\x6C";
const NAMED: Name = *b"\x40\xA4\xD0\xD2\x07\xE3\xD2\x11\x97\xF0\x00\xA0\xC9\x5E\xA8\x50";
const LOCKED: [Name; 2] = [
    *b"\xFB\xB3\x11\x22\x23\xBD\xD2\x11\xB4\xB7\x00\xA0\xC9\x55\xFC\x6E",
    *b"\x14\xE6\x8A\x29\x22\x26\x17\x4C\xB9\x35\xDA\xE0\x7E\xE9\x28\x9C",
];
const SOUND: Name = *b"\x40\x9E\x69\xF8\x4D\x5B\xCF\x11\xA8\xFD\x00\x80\x5F\x5C\x44\x2B";
const PICTURES: Name = *b"\xC0\xEF\x19\xBC\x4D\x5B\xCF\x11\xA8\xFD\x00\x80\x5F\x5C\x44\x2B";

/// The most of a stream's own description kept.
const SETUP: usize = 64;
/// Where a header's first part is.
pub const FIRST: u64 = 30;
/// Parts of a header looked at: a real one has a dozen or two.
pub const PARTS: usize = 512;

/// A stream's own description, as its decoder wants it.
#[derive(Clone, Copy, Debug)]
pub struct Setup([u8; SETUP], usize);

impl Setup {
    const NONE: Self = Self([0; SETUP], 0);
    /// Its bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0[..self.1]
    }
}

/// How a sound's frames were spread over a block of them, against losses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spread {
    span: u32,
    packet: u32,
    chunk: u32,
}

/// The file's sound.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    /// Its stream.
    pub number: u8,
    /// Its coding, as WAV files number them: 0x160 and 0x161 are WMA 1 and
    /// 2, 0x162 Pro, 0x163 Lossless, 0x0A Voice.
    pub coding: u16,
    /// Channels.
    pub channels: u16,
    /// Samples a second.
    pub rate: u32,
    /// Bytes a second.
    pub speed: u32,
    /// Bytes the decoder takes at a time.
    pub block: u32,
    /// The decoder's own description.
    pub setup: Setup,
    spread: Option<Spread>,
}

impl Sound {
    /// Whether an object's bytes were spread, so that it must be whole
    /// before [`Self::settle`] puts them back.
    #[must_use]
    pub const fn spread(&self) -> bool {
        self.spread.is_some()
    }

    /// Puts a whole object's spread bytes back in their order, in place.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn settle(&self, object: &mut [u8]) {
        let Some(s) = self.spread else { return };
        let (span, chunk) = (s.span as usize, s.chunk as usize);
        let across = s.packet as usize / chunk;
        if object.len() != span * across * chunk {
            return;
        }
        // Which part belongs at place `n`. Each round of parts that change
        // places is walked once, from its first.
        let from = |n: usize| n / span + n % span * across;
        for first in 1..span * across {
            let mut n = from(first);
            while n > first {
                n = from(n);
            }
            if n < first {
                continue;
            }
            let (mut to, mut n) = (first, from(first));
            while n != first {
                let (a, b) = object.split_at_mut(to.max(n) * chunk);
                a[to.min(n) * chunk..][..chunk].swap_with_slice(&mut b[..chunk]);
                (to, n) = (n, from(n));
            }
        }
    }
}

/// Windows Media Audio Professional's number.
const PRO: u16 = 0x162;
/// Lossless's.
const LOSSLESS: u16 = 0x163;

/// Bytes of [`Sound::head`].
pub const HEAD: usize = 32;
/// What it starts with: no sound file's first letters.
const NOTE: [u8; 8] = *b"\0RPWMA\0\x01";

impl Sound {
    /// All a decoder of WMA 1 or 2 needs to know before the first block, for
    /// a film's sound handed on without its file.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn head(&self) -> [u8; HEAD] {
        let mut h = [0; HEAD];
        h[..8].copy_from_slice(&NOTE);
        h[8..10].copy_from_slice(&self.coding.to_le_bytes());
        h[10..12].copy_from_slice(&self.channels.to_le_bytes());
        h[12..16].copy_from_slice(&self.rate.to_le_bytes());
        h[16..20].copy_from_slice(&self.speed.to_le_bytes());
        h[20..24].copy_from_slice(&self.block.to_le_bytes());
        h[24..].copy_from_slice(&self.setup.0[..8]);
        h
    }

    /// Whether it is Windows Media Audio Professional or Lossless of a shape
    /// that is played: two channels, 48 kHz.
    #[must_use]
    pub const fn fine(&self) -> bool {
        matches!(self.coding, PRO | LOSSLESS) && self.channels <= 2 && self.rate <= 48_000
    }

    /// Frames at a song's start, and after a jump, that are not part of it:
    /// two of WMA 1 and 2, one of Professional, none of Lossless.
    #[must_use]
    pub const fn early(&self) -> usize {
        match self.coding {
            PRO => 1,
            LOSSLESS => 0,
            _ => 2,
        }
    }

    /// How much later than its block's time the sound is whole where a
    /// decoder starts in the middle and drops [`Self::early`] frames, in
    /// microseconds.
    #[must_use]
    pub const fn lead(&self) -> i64 {
        let frame = match self.rate {
            0..=16_000 => 512,
            16_001..=22_050 => 1024,
            22_051..=32_000 if self.coding == 0x160 => 1024,
            _ => 2048,
        };
        let rate = if self.rate == 0 { 1 } else { self.rate };
        // (Professional's blocks are timed by the sound that comes out)
        let frames = if matches!(self.coding, PRO | LOSSLESS) {
            0
        } else {
            2
        };
        frames * frame * 1_000_000 / rate as i64
    }

    /// The sound a stream starting with such a note has; `None`: no note.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn noted(b: &[u8]) -> Option<Self> {
        let h: &[u8; HEAD] = b.get(..HEAD)?.try_into().ok()?;
        if h[..8] != NOTE {
            return None;
        }
        let mut setup = Setup([0; SETUP], 8);
        setup.0[..8].copy_from_slice(&h[24..]);
        Some(Self {
            number: 0,
            coding: le(&h[8..10]) as u16,
            channels: le(&h[10..12]) as u16,
            rate: le(&h[12..16]) as u32,
            speed: le(&h[16..20]) as u32,
            block: le(&h[20..24]) as u32,
            setup,
            spread: None,
        })
    }
}

/// The file's pictures.
#[derive(Clone, Copy, Debug)]
pub struct Pictures {
    /// Its stream.
    pub number: u8,
    /// Their coding's four letters.
    pub coding: [u8; 4],
    /// Their width.
    pub width: u32,
    /// Their height.
    pub height: u32,
    /// The decoder's own description.
    pub setup: Setup,
}

/// A file, opened.
#[derive(Clone, Copy, Debug)]
pub struct Asf {
    /// A packet's bytes, where the first is, how many there are.
    size: u32,
    first: u64,
    count: u32,
    /// What every time in the file is late by, in milliseconds.
    early: u32,
    /// Its length in milliseconds.
    pub length: u32,
    /// Its first sound.
    pub sound: Option<Sound>,
    /// Its pictures, the largest where there are several.
    pub pictures: Option<Pictures>,
    words: Option<(u64, u64)>,
    named: Option<(u64, u64)>,
}

#[cfg_attr(target_os = "none", optimize(size))]
fn le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |n, &b| n << 8 | u64::from(b))
}

/// The `N` bytes at `at`.
#[cfg_attr(target_os = "none", optimize(size))]
fn get<const N: usize>(file: &mut impl Source, at: u64) -> Option<[u8; N]> {
    let mut b = [0; N];
    file.read(at, &mut b).then_some(b)
}

impl Asf {
    /// Whether a file that starts with `head` is one.
    #[must_use]
    pub fn is(head: &[u8]) -> bool {
        head.starts_with(&HEADER)
    }

    /// A file not read yet.
    pub const NONE: Self = Self {
        size: 0,
        first: 0,
        count: 0,
        early: 0,
        length: 0,
        sound: None,
        pictures: None,
        words: None,
        named: None,
    };

    /// Reads what `file` says of itself.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn open(file: &mut impl Source) -> Result<Self, Error> {
        if get(file, 0) != Some(HEADER) {
            return Err(Error::Kind);
        }
        let (mut asf, mut at) = (Self::NONE, FIRST);
        for _ in 0..PARTS {
            match asf.part(file, at)? {
                Some(next) => at = next,
                None => return Ok(asf),
            }
        }
        Err(Error::Broken)
    }

    /// Reads the header's part at `at` ([`FIRST`] the first) into this; where
    /// the next is, None once the file is open. For a file that comes a
    /// piece at a time: [`Self::open`] a part at a time.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn part(&mut self, file: &mut impl Source, at: u64) -> Result<Option<u64>, Error> {
        let h: [u8; 24] = get(file, at).ok_or(Error::Read)?;
        let (name, long) = h.split_at(16);
        let long = le(long);
        let body = at + 24;
        if name == DATA {
            self.packets(file, body, long)?;
            return Ok(None);
        }
        // (nothing here is as long as the file, so no sum overflows)
        if long < 24 || long > file.size() {
            return Err(Error::Broken);
        }
        let end = at + long;
        if LOCKED.iter().any(|l| name == l) {
            return Err(Error::Locked);
        } else if name == FILE {
            let b: [u8; 80] = get(file, body).ok_or(Error::Read)?;
            self.early = le(&b[56..60]) as u32;
            let length = (le(&b[40..48]) / 10_000).saturating_sub(self.early.into());
            self.length = u32::try_from(length).unwrap_or(0);
            self.size = le(&b[72..76]) as u32;
        } else if name == STREAM {
            self.stream(file, body, end);
        } else if name == WORDS {
            self.words = Some((body, end));
        } else if name == NAMED {
            self.named = Some((body, end));
        }
        Ok(Some(match name {
            n if n == MORE => body + 22,
            n if n == LONGER => inside(file, body, end).unwrap_or(end),
            _ => end,
        }))
    }

    /// The packets lie from `body` on.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn packets(&mut self, file: &impl Source, body: u64, long: u64) -> Result<(), Error> {
        // One a byte long to 64 KB is any that is written.
        if !(64..=1 << 16).contains(&self.size) {
            return Err(Error::Broken);
        }
        self.first = body + 26;
        let here = file.size().saturating_sub(self.first);
        // (a file cut in its writing says nothing, or too much)
        let said = if long >= 100 { long - 50 } else { here };
        let count = here.min(said) / u64::from(self.size);
        self.count = u32::try_from(count).map_err(|_| Error::Broken)?;
        Ok(())
    }

    /// One stream's description. One that makes no sense is passed over.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn stream(&mut self, file: &mut impl Source, body: u64, end: u64) -> Option<()> {
        let b: [u8; 54] = get(file, body)?;
        let (kind, own) = (&b[..16], le(&b[40..44]));
        let number = b[48] & 0x7F;
        let at = body + 54;
        let setup = |file: &mut _, at: u64, long: u64| {
            let mut s = Setup::NONE;
            let n = long.min(SETUP as u64).min(end.saturating_sub(at)) as usize;
            if Source::read(file, at, &mut s.0[..n]) {
                s.1 = n;
            }
            s
        };
        if kind == SOUND && self.sound.is_none() {
            let w: [u8; 18] = get(file, at)?;
            let word = |k: usize| le(&w[k..k + 2]) as u16;
            let spread = get::<5>(file, at + own).filter(|_| at + own + 8 <= end);
            self.sound = Some(Sound {
                number,
                coding: word(0),
                channels: word(2),
                rate: le(&w[4..8]) as u32,
                speed: le(&w[8..12]) as u32,
                block: word(12).into(),
                setup: {
                    let mut s = setup(file, at + 18, word(16).into());
                    if matches!(word(0), PRO | LOSSLESS) {
                        // All its decoder needs, in the eight bytes a note
                        // has: a sample's bits (0), its flags (from 14 to 4).
                        s.0.copy_within(14..16, 4);
                        s.1 = s.1.min(8);
                    }
                    s
                },
                spread: spread.and_then(|s| {
                    let (span, packet, chunk) = (s[0].into(), le(&s[1..3]), le(&s[3..5]));
                    let (packet, chunk) = (packet as u32, chunk as u32);
                    let whole = chunk != 0 && packet / chunk > 1 && packet.is_multiple_of(chunk);
                    (span > 1 && whole).then_some(Spread {
                        span,
                        packet,
                        chunk,
                    })
                }),
            });
        } else if kind == PICTURES {
            let v: [u8; 51] = get(file, at)?;
            let long = |k: usize| le(&v[k..k + 4]) as u32;
            let (width, height) = (long(15), long(19));
            let area = |w: u32, h: u32| u64::from(w) * u64::from(h);
            if self
                .pictures
                .is_none_or(|p| area(p.width, p.height) < area(width, height))
            {
                self.pictures = Some(Pictures {
                    number,
                    coding: [v[27], v[28], v[29], v[30]],
                    width,
                    height,
                    setup: setup(file, at + 51, u64::from(long(11)).saturating_sub(40)),
                });
            }
        }
        Some(())
    }

    /// Packets in the file.
    #[must_use]
    pub const fn count(&self) -> u32 {
        self.count
    }

    /// The file's packets, `from` one of them on.
    #[must_use]
    pub const fn walk(&self, from: u32) -> Walk {
        Walk {
            packet: from,
            open: false,
            at: 0,
            end: 0,
            slack: 0,
            left: 0,
            fields: 0,
            size_bits: 0,
            sent: 0,
            group: None,
        }
    }

    /// The last picture of `stream` that needs none before it and is up at
    /// `time` (milliseconds) or before, else the first there is: its packet,
    /// and its time. By the
    /// file's index where it has one, else back from the place in time, twice
    /// as far with every try.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn key(&self, file: &mut impl Source, stream: u8, time: u32) -> Option<(u32, u32)> {
        if let Some(from) = self.indexed(file, time)
            && let Some(key) = self.key_in(file, stream, time, from, from.saturating_add(1))
        {
            return Some(key);
        }
        let mut end = self.find(file, stream, time) + 1;
        let mut span = 32;
        while end > 0 {
            let from = end.saturating_sub(span);
            if let Some(key) = self.key_in(file, stream, time, from, end) {
                return Some(key);
            }
            (end, span) = (from, span * 2);
        }
        // Before the first there is (a film's pictures may start a moment
        // after its sound): that one.
        let mut walk = self.walk(0);
        while let Some(p) = walk.next(self, file) {
            if p.stream == stream && p.from == 0 && p.key {
                return Some((p.packet, p.time));
            }
        }
        None
    }

    /// [`Self::key`] among the packets `from` to `end`.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn key_in(
        &self,
        file: &mut impl Source,
        stream: u8,
        time: u32,
        from: u32,
        end: u32,
    ) -> Option<(u32, u32)> {
        let (mut walk, mut found) = (self.walk(from), None);
        while let Some(p) = walk.next(self, file) {
            if p.packet >= end || p.stream == stream && p.from == 0 && p.time > time {
                break;
            }
            if p.stream == stream && p.from == 0 && p.key {
                found = Some((p.packet, p.time));
            }
        }
        found
    }

    /// The packet the index after the packets names for `time`.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn indexed(&self, file: &mut impl Source, time: u32) -> Option<u32> {
        let at = self.first + u64::from(self.count) * u64::from(self.size);
        let h: [u8; 56] = get(file, at)?;
        if h[..16] != INDEX {
            return None;
        }
        // (100 ns; its times are the file's own, the lead not taken off)
        let step = le(&h[40..48]).max(1);
        let n = (u64::from(time) + u64::from(self.early)) * 10_000 / step;
        let count = le(&h[52..56]);
        let e: [u8; 6] = get(file, at + 56 + n.min(count.checked_sub(1)?) * 6)?;
        let packet = le(&e[..4]) as u32;
        (packet < self.count).then_some(packet)
    }

    /// The last packet in which an object of `stream` starts that is up at
    /// `time` (milliseconds) or before; the first there is, failing that.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn find(&self, file: &mut impl Source, stream: u8, time: u32) -> u32 {
        let (mut low, mut high) = (0, self.count);
        while low + 1 < high {
            let middle = low + (high - low) / 2;
            // The first that starts in the middle or after it.
            let mut walk = self.walk(middle);
            let found = loop {
                match walk.next(self, file) {
                    Some(p) if p.packet >= high => break None,
                    Some(p) if p.stream == stream && p.from == 0 => break Some(p),
                    Some(_) => {}
                    None => break None,
                }
            };
            match found {
                Some(p) if p.time <= time => low = p.packet,
                _ => high = middle,
            }
        }
        low
    }
}

/// Where the parts inside a stream's longer description start.
#[cfg_attr(target_os = "none", optimize(size))]
fn inside(file: &mut impl Source, body: u64, end: u64) -> Option<u64> {
    let b: [u8; 4] = get(file, body + 60)?;
    let (names, extras) = (le(&b[..2]), le(&b[2..]));
    let mut at = body + 64;
    for k in 0..names + extras {
        at += if k < names {
            4 + le(&get::<2>(file, at + 2)?)
        } else {
            22 + le(&get::<4>(file, at + 18)?)
        };
        if at > end {
            return None;
        }
    }
    // Nothing inside: the next part is after it.
    (at + 24 <= end).then_some(at)
}

/// A part of a frame ("object"), where it lies in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Its packet.
    pub packet: u32,
    /// Its stream.
    pub stream: u8,
    /// A frame that needs none before it (a picture's).
    pub key: bool,
    /// The frame's time in milliseconds.
    pub time: u32,
    /// The frame's bytes in all, and this part's place in it.
    pub size: u32,
    /// See [`Self::size`].
    pub from: u32,
    /// Its first byte in the file.
    pub at: u64,
    /// Its bytes.
    pub len: u32,
}

/// Small frames packed together, each a byte of length before it.
#[derive(Clone, Copy, Debug)]
struct Group {
    stream: u8,
    key: bool,
    time: u32,
    step: u8,
    end: u64,
}

/// A walk through the packets, piece by piece.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    packet: u32,
    open: bool,
    /// The packet's next byte, its last piece's end, and the bytes that
    /// fill it after that.
    at: u64,
    end: u64,
    slack: u64,
    left: u32,
    /// How long a piece's own numbers are.
    fields: u8,
    size_bits: u8,
    sent: u32,
    group: Option<Group>,
}

impl Walk {
    /// A number of 0, 1, 2 or 4 bytes at [`Self::at`]; `bits` says which.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn number(&mut self, file: &mut impl Source, bits: u8) -> Option<u32> {
        let long = [0, 1, 2, 4][usize::from(bits & 3)];
        let mut b = [0; 4];
        if self.at + long as u64 > self.end || !file.read(self.at, &mut b[..long]) {
            return None;
        }
        self.at += long as u64;
        Some(u32::from_le_bytes(b))
    }

    /// The packet's own header. None: it makes no sense.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn begin(&mut self, asf: &Asf, file: &mut impl Source) -> Option<()> {
        let start = asf.first + u64::from(self.packet) * u64::from(asf.size);
        (self.at, self.end) = (start, start + u64::from(asf.size));
        (self.left, self.group, self.open) = (0, None, true);
        let mut flags = self.number(file, 1)? as u8;
        if flags & 0x80 != 0 {
            // Its error correction, which nobody uses.
            if flags & 0x60 == 0 {
                self.at += u64::from(flags & 0xF);
            }
            flags = self.number(file, 1)? as u8;
        }
        self.fields = self.number(file, 1)? as u8;
        let long = match self.number(file, flags >> 5)? {
            0 if flags >> 5 & 3 == 0 => asf.size,
            n => n,
        };
        self.number(file, flags >> 1)?;
        let fill = self.number(file, flags >> 3)?;
        self.sent = self.number(file, 3)?;
        self.number(file, 2)?;
        (self.left, self.size_bits) = (1, 0);
        if flags & 1 != 0 {
            let n = self.number(file, 1)? as u8;
            (self.left, self.size_bits) = (u32::from(n & 0x3F), n >> 6);
        }
        if long > asf.size || fill >= long || self.at > start + u64::from(long - fill) {
            self.left = 0;
            return None;
        }
        self.end = start + u64::from(long - fill);
        self.slack = u64::from(asf.size - (long - fill));
        Some(())
    }

    /// The next piece's header. None: the packet's rest is of no use.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn piece(&mut self, asf: &Asf, file: &mut impl Source) -> Option<Option<Piece>> {
        self.left -= 1;
        let n = self.number(file, 1)? as u8;
        let (stream, key) = (n & 0x7F, n & 0x80 != 0);
        self.number(file, self.fields >> 4)?;
        let from = self.number(file, self.fields >> 2)?;
        let extra = self.number(file, self.fields)?;
        let (mut size, mut time, mut step) = (0, 0, 0);
        match extra {
            0 => {}
            1 => step = self.number(file, 1)? as u8,
            2..8 => return None,
            _ => {
                let end = self.at + u64::from(extra);
                size = self.number(file, 3)?;
                time = self.number(file, 3)?;
                if end > self.end || size >= 1 << 24 {
                    return None;
                }
                self.at = end;
            }
        }
        let len = if self.size_bits & 3 != 0 {
            u64::from(self.number(file, self.size_bits)?)
        } else {
            self.end - self.at
        };
        let at = self.at;
        if at + len > self.end {
            // Some writers count the last piece as filling.
            if at + len > self.end + self.slack {
                return None;
            }
            self.slack -= at + len - self.end;
            self.end = at + len;
        }
        self.at = at + len;
        if extra == 1 {
            // (what is a place in the frame elsewhere is its time here)
            self.group = Some(Group {
                stream,
                key,
                time: from,
                step,
                end: self.at,
            });
            self.at = at;
            return Some(None);
        }
        let len = len as u32;
        let whole = extra >= 8 && from < size && len <= size - from && len > 0;
        Some(whole.then_some(Piece {
            packet: self.packet,
            stream,
            key,
            time: time.saturating_sub(asf.early),
            size,
            from,
            at,
            len,
        }))
    }

    /// The next small frame of a group.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn grouped(&mut self, asf: &Asf, file: &mut impl Source, g: Group) -> Option<Piece> {
        let len = if self.at < g.end {
            self.number(file, 1).unwrap_or(0)
        } else {
            0
        };
        let at = self.at;
        if len == 0 || at + u64::from(len) > g.end {
            (self.at, self.group) = (g.end, None);
            return None;
        }
        self.at += u64::from(len);
        self.group = Some(Group {
            time: g.time.wrapping_add(g.step.into()),
            ..g
        });
        Some(Piece {
            packet: self.packet,
            stream: g.stream,
            key: g.key,
            time: g.time.saturating_sub(asf.early),
            size: len,
            from: 0,
            at,
            len,
        })
    }

    /// The next piece of any stream; None at the end, and where the file
    /// can't be read any more.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn next(&mut self, asf: &Asf, file: &mut impl Source) -> Option<Piece> {
        loop {
            if let Some(p) = self.step(asf, file)? {
                return Some(p);
            }
        }
    }

    /// Where the next step starts to read.
    #[must_use]
    pub fn place(&self, asf: &Asf) -> u64 {
        if self.group.is_some() || self.open && self.left > 0 {
            self.at
        } else {
            let packet = self.packet + u32::from(self.open);
            asf.first + u64::from(packet) * u64::from(asf.size)
        }
    }

    /// One step of [`Self::next`], which may meet no piece. A file that comes
    /// a piece at a time: where a read failed, the walk as it was before the
    /// step goes on once the bytes are there.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn step(&mut self, asf: &Asf, file: &mut impl Source) -> Option<Option<Piece>> {
        if let Some(g) = self.group {
            return Some(self.grouped(asf, file, g));
        }
        if self.open && self.left > 0 {
            let met = self.piece(asf, file);
            if met.is_none() {
                self.left = 0;
            }
            return Some(met.flatten());
        }
        if self.open {
            (self.open, self.packet) = (false, self.packet + 1);
        }
        if self.packet >= asf.count {
            return None;
        }
        let start = asf.first + u64::from(self.packet) * u64::from(asf.size);
        get::<1>(file, start)?;
        if self.begin(asf, file).is_none() {
            self.left = 0;
        }
        Some(None)
    }

    /// The packet the next piece is looked for in.
    #[must_use]
    pub const fn packet(&self) -> u32 {
        self.packet
    }
}

/// What a file says of the song or film in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// Its title.
    Title,
    /// Who made it.
    Artist,
    /// The album.
    Album,
    /// The album's artist.
    AlbumArtist,
    /// The kind of music.
    Genre,
    /// Its place on the album, from 1.
    Track,
    /// Its picture, a kind, a length and two names before it.
    Picture,
}

/// How a note's value is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    /// Letters, two bytes each.
    Words,
    /// Bytes.
    Bytes,
    /// A number.
    Number,
}

const NAMES: [(&[u8], Note); 7] = [
    (b"WM/AlbumTitle", Note::Album),
    (b"WM/AlbumArtist", Note::AlbumArtist),
    (b"WM/Genre", Note::Genre),
    (b"WM/TrackNumber", Note::Track),
    (b"WM/Picture", Note::Picture),
    (b"Title", Note::Title),
    (b"Author", Note::Artist),
];

impl Asf {
    /// Gives `each` every note known here: what it is, how it is written,
    /// where it lies and its bytes.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn notes(&self, file: &mut impl Source, mut each: impl FnMut(Note, Value, u64, u32)) {
        if let Some((body, end)) = self.words
            && let Some(lens) = get::<10>(file, body)
        {
            let mut at = body + 10;
            for (k, note) in [Note::Title, Note::Artist].into_iter().enumerate() {
                let len = le(&lens[2 * k..2 * k + 2]);
                if len > 0 && at + len <= end {
                    each(note, Value::Words, at, len as u32);
                }
                at += len;
            }
        }
        if let Some((body, end)) = self.named {
            let _ = named(file, body, end, &mut each);
        }
    }
}

#[cfg_attr(target_os = "none", optimize(size))]
fn named(
    file: &mut impl Source,
    body: u64,
    end: u64,
    each: &mut impl FnMut(Note, Value, u64, u32),
) -> Option<()> {
    let count = le(&get::<2>(file, body)?);
    let mut at = body + 2;
    for _ in 0..count {
        // Its name (some writers count one byte short), then kind and length.
        let long = le(&get::<2>(file, at)?).next_multiple_of(2);
        let mut name = [0; 32];
        let n = (long as usize).min(name.len());
        let after = at + 2 + long;
        if after + 4 > end || !file.read(at + 2, &mut name[..n]) {
            return None;
        }
        let b: [u8; 4] = get(file, after)?;
        let len = le(&b[2..]);
        at = after + 4 + len;
        if at > end {
            return None;
        }
        let is = |want: &[u8]| {
            let (two, _) = name[..n].as_chunks::<2>();
            two.len() == long as usize / 2
                && two.iter().take_while(|c| **c != [0; 2]).count() == want.len()
                && two.iter().zip(want).all(|(c, w)| *c == [*w, 0])
        };
        let value = match le(&b[..2]) {
            0 => Value::Words,
            1 => Value::Bytes,
            3..=5 => Value::Number,
            _ => continue,
        };
        if let Some((_, note)) = NAMES.iter().find(|(want, _)| is(want)) {
            each(*note, value, after + 4, len as u32);
        }
    }
    Some(())
}

#[cfg(test)]
mod tests;
