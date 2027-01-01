//! A tape's bytes made smaller on their way to the card, and whole again on
//! the PC.
//!
//! Iterate: a phone's recorder has a video chip for this and a tracer
//! (apitrace) packs its file on a PC's spare core; the X51v has one core and
//! the game is on it. What a second of a game asks is mostly what the second
//! before asked, so repeats are looked for in the last 32 KiB alone, by one
//! look in a small table a place and longer steps where nothing repeats
//! (sound): the packing has to take less time than the card would for what
//! it leaves out. Each run of bytes stands behind its length, so a recording
//! cut short anywhere plays to its last whole one.

use alloc::boxed::Box;
use alloc::vec::Vec;

/// The bytes packed at once at most.
pub const RUN: usize = 8 << 10;
/// How far back a repeat may lie.
const BACK: usize = 32 << 10;
const ROOM: usize = BACK + 4 * RUN;
/// The places remembered.
const PLACES: usize = 1 << 12;
/// The shortest repeat.
const MIN: usize = 4;
/// A run kept as it is: this in its length.
const PLAIN: u16 = 1 << 15;

/// What was packed last, and where its words are.
pub struct Packer {
    had: Box<[u8]>,
    /// Bytes in `had`.
    n: usize,
    /// Where a word like this was last, plus 1.
    place: Box<[u16]>,
}

/// The four bytes at `i`; past the end: 0.
#[inline]
fn word(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4)
        .and_then(|w| w.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

/// How many bytes `b[from..]` and `b[at..end]` have the same.
fn alike(b: &[u8], from: usize, at: usize, end: usize) -> usize {
    let mut n = 0;
    while at + n + 4 <= end {
        let not = word(b, from + n) ^ word(b, at + n);
        if not != 0 {
            return n + (not.trailing_zeros() / 8) as usize;
        }
        n += 4;
    }
    while at + n < end && b[from + n] == b[at + n] {
        n += 1;
    }
    n
}

/// A length past what its half of the first byte holds.
fn more(mut n: usize, to: &mut Vec<u8>) {
    while n >= 255 {
        to.push(255);
        n -= 255;
    }
    to.push(n as u8);
}

/// Bytes as they are, then a repeat of `len` (0: none, the end) from `back`.
fn put(plain: &[u8], back: usize, len: usize, to: &mut Vec<u8>) {
    let l = len.saturating_sub(MIN);
    to.push((plain.len().min(15) << 4 | l.min(15)) as u8);
    if plain.len() >= 15 {
        more(plain.len() - 15, to);
    }
    to.extend_from_slice(plain);
    if len > 0 {
        to.extend_from_slice(&(back as u16).to_le_bytes());
        if l >= 15 {
            more(l - 15, to);
        }
    }
}

impl Default for Packer {
    fn default() -> Self {
        Self::new()
    }
}

impl Packer {
    /// One that has packed nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            had: alloc::vec![0; ROOM].into(),
            n: 0,
            place: alloc::vec![0; PLACES].into(),
        }
    }

    /// `run` (at most [`RUN`] bytes) onto `to`: its length packed and as it
    /// was, then it.
    pub fn run(&mut self, run: &[u8], to: &mut Vec<u8>) {
        if self.n + run.len() > ROOM {
            // (the oldest given up, what is left moved to the front)
            let gone = self.n - BACK;
            self.had.copy_within(gone..self.n, 0);
            self.n = BACK;
            for p in &mut self.place {
                *p = p.saturating_sub(gone as u16);
            }
        }
        let (from, end) = (self.n, self.n + run.len());
        self.had[from..end].copy_from_slice(run);
        self.n = end;
        let head = to.len();
        to.extend_from_slice(&[0; 4]);
        let b = &self.had[..end];
        let (mut i, mut plain, mut missed) = (from, from, 0usize);
        let mut w = word(b, i);
        while i + MIN <= end {
            let h = (w.wrapping_mul(0x9E37_79B1) >> 20) as usize;
            let was = usize::from(core::mem::replace(&mut self.place[h], (i + 1) as u16));
            if was == 0 || word(b, was - 1) != w || i + 1 - was > BACK {
                missed += 1;
                // (never so long a step that what repeats again is missed)
                let step = 1 + (missed >> 5).min(15);
                i += step;
                // (the next word is this one and a byte more)
                w = match b.get(i + 3) {
                    Some(&more) if step == 1 => w >> 8 | u32::from(more) << 24,
                    _ => word(b, i),
                };
                continue;
            }
            let len = MIN + alike(b, was - 1 + MIN, i + MIN, end);
            put(&b[plain..i], i + 1 - was, len, to);
            i += len;
            w = word(b, i);
            (plain, missed) = (i, 0);
        }
        put(&b[plain..end], 0, 0, to);
        let mut packed = (to.len() - head - 4) as u16;
        if usize::from(packed) >= run.len() {
            to.truncate(head + 4);
            to.extend_from_slice(run);
            packed = run.len() as u16 | PLAIN;
        }
        to[head..head + 2].copy_from_slice(&packed.to_le_bytes());
        to[head + 2..head + 4].copy_from_slice(&(run.len() as u16).to_le_bytes());
    }
}

/// One run's bytes onto `to`; `None`: it is damaged.
fn open(mut b: &[u8], len: usize, to: &mut Vec<u8>) -> Option<()> {
    fn byte(b: &mut &[u8]) -> Option<usize> {
        let (&f, rest) = b.split_first()?;
        *b = rest;
        Some(f.into())
    }
    fn long(b: &mut &[u8], mut n: usize) -> Option<usize> {
        if n == 15 {
            loop {
                let m = byte(b)?;
                n += m;
                if m < 255 {
                    break;
                }
            }
        }
        Some(n)
    }
    let end = to.len() + len;
    while !b.is_empty() {
        let t = byte(&mut b)?;
        let n = long(&mut b, t >> 4)?;
        let (plain, rest) = b.split_at_checked(n)?;
        to.extend_from_slice(plain);
        b = rest;
        if b.is_empty() {
            break;
        }
        let back = byte(&mut b)? | byte(&mut b)? << 8;
        let n = MIN + long(&mut b, t & 15)?;
        let from = to.len().checked_sub(back).filter(|_| back > 0)?;
        if to.len() + n > end {
            return None;
        }
        for k in from..from + n {
            to.push(to[k]);
        }
    }
    (to.len() == end).then_some(())
}

/// The bytes a [`Packer`] was given, as far as `b` has whole runs of them.
#[must_use]
pub fn opened(mut b: &[u8]) -> Vec<u8> {
    let mut to = Vec::new();
    while let Some((head, rest)) = b.split_at_checked(4) {
        let packed = u16::from_le_bytes([head[0], head[1]]);
        let len = usize::from(u16::from_le_bytes([head[2], head[3]]));
        let Some((run, rest)) = rest.split_at_checked(usize::from(packed & !PLAIN)) else {
            break;
        };
        let good = to.len();
        if packed & PLAIN != 0 {
            to.extend_from_slice(run);
        } else if open(run, len, &mut to).is_none() {
            to.truncate(good);
            break;
        }
        b = rest;
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    fn packed(all: &[u8], each: usize) -> Vec<u8> {
        let (mut p, mut to) = (Packer::new(), Vec::new());
        all.chunks(each).for_each(|r| p.run(r, &mut to));
        to
    }

    /// Bytes with no order in them.
    fn noise(n: usize) -> Vec<u8> {
        let mut x = 1u32;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn what_is_packed_comes_back_as_it_was() {
        let far: Vec<u8> = noise(20_000).repeat(12);
        for all in [
            vec![],
            vec![7],
            vec![0; 100_000],
            noise(300_000),
            far,
            (0..200_000u32)
                .flat_map(|n| (n / 9).to_le_bytes())
                .collect(),
        ] {
            for each in [1000, 4097, RUN] {
                assert!(
                    opened(&packed(&all, each)) == all,
                    "{} by {each}",
                    all.len()
                );
            }
        }
    }

    #[test]
    fn repeats_take_little_and_noise_no_more_than_its_lengths() {
        assert!(packed(&vec![0; 1 << 20], RUN).len() < 6 << 10);
        // (the nearer it was, the more of it is found again: 11,178,
        // 30,644 and 110,886 of the 240,000 as measured)
        for (each, most) in [(2_000, 12_000), (6_000, 32_000), (20_000, 120_000)] {
            let all = noise(each).repeat(240_000 / each);
            assert!(packed(&all, RUN).len() < most, "{each}");
        }
        assert_eq!(packed(&noise(10 * RUN), RUN).len(), 10 * (RUN + 4));
    }

    #[test]
    fn one_cut_or_damaged_gives_what_was_whole_before() {
        let all: Vec<u8> = (0..60_000u32).flat_map(|n| (n / 5).to_le_bytes()).collect();
        let p = packed(&all, RUN);
        for cut in (0..p.len()).step_by(977) {
            let got = opened(&p[..cut]);
            assert!(all.starts_with(&got) && got.len().is_multiple_of(RUN));
        }
        for k in (0..p.len()).step_by(331) {
            let mut bad = p.clone();
            bad[k] ^= 0x5A;
            // (it ends, whatever the bytes say)
            let _ = opened(&bad);
        }
    }

    /// A recording on this PC, packed: `RP_TAPE=<file>`.
    #[test]
    #[ignore = "reads a recording named by hand"]
    fn a_real_recording() {
        for f in std::env::var("RP_TAPE").unwrap().split(';') {
            let file = std::fs::read(f).unwrap();
            let all = super::super::reel::tape_of(&file).unwrap();
            let t = std::time::Instant::now();
            let p = packed(&all, RUN);
            let ms = t.elapsed().as_millis();
            assert!(opened(&p) == all[..]);
            std::eprintln!(
                "{f}: {} to {} ({}%), {ms} ms",
                all.len(),
                p.len(),
                100 * p.len() / all.len()
            );
        }
    }
}
