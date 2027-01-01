//! A tape's way to the card: whole pieces into a run of blocks set aside
//! before the program, its first block saying how much of it is written.
//!
//! Iterate: a phone's recorder appends to a file through the file system,
//! which writes its tables again as the file grows, and one cut short has no
//! index and doesn't play. Here the file is made whole beforehand (the shell
//! cuts it to its length after), a piece is one write with no table touched,
//! and the length is on the card again every [`OFTEN`] pieces: a program that
//! falls over, or the battery out, leaves a recording that plays to there.

use alloc::borrow::Cow;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

use super::pack;

/// The first block's first word, and its second: bytes after the block. What
/// they are is packed ([`pack`]).
pub const HEAD: u32 = u32::from_le_bytes(*b"RPOU");
/// The first word of one from before 2026-12-30: its bytes as they are.
const PLAIN: u32 = u32::from_le_bytes(*b"RPOT");
/// A block's words.
const BLOCK: usize = 128;
/// A piece's bytes: one write.
pub const PIECE: usize = 16 << 10;
/// The length is written each so many pieces.
const OFTEN: u32 = 8;
/// And whatever there is after so many ms, its length with it: a game of few
/// changes filled no piece for minutes, and lost them when it fell over.
pub const SOON: u32 = 2000;

/// Pieces that stand in line for the card at most: 256 KB, half a second and
/// more of the busiest game seen (Quake 3), its longest pause.
const LINE: usize = 16;

/// The run, and what isn't on the card yet.
pub struct Reel {
    packer: pack::Packer,
    /// What isn't packed yet, less than a run of it, and a run packed.
    new: Vec<u8>,
    packed: Vec<u8>,
    words: Vec<u32>,
    /// Whole pieces in line, the oldest first; one that went, to be filled
    /// again; the length is to be written.
    line: VecDeque<Vec<u32>>,
    spare: Option<Vec<u32>>,
    owed: bool,
    /// Bytes in `words`.
    n: usize,
    /// The next piece's block, and the run's blocks.
    at: u32,
    room: u32,
    pieces: u32,
    /// When the length was last written, ms.
    told: u32,
}

/// Whether a write of words at a block was done.
pub type Put<'a> = &'a mut dyn FnMut(u32, &[u32]) -> bool;
/// Whether the card would take a write at once.
pub type Ready<'a> = &'a mut dyn FnMut() -> bool;

impl Reel {
    /// A run of `room` blocks; `None`: too short for one piece.
    #[must_use]
    pub fn new(room: u32) -> Option<Self> {
        (room as usize > PIECE / 512).then(|| Self {
            packer: pack::Packer::new(),
            new: Vec::with_capacity(pack::RUN),
            packed: Vec::with_capacity(pack::RUN + pack::RUN / 64),
            words: alloc::vec![0; PIECE / 4],
            line: VecDeque::new(),
            spare: None,
            owed: false,
            n: 0,
            at: 1,
            room,
            pieces: 0,
            told: 0,
        })
    }

    /// Bytes of the tape on the card.
    const fn there(&self) -> u32 {
        (self.at - 1) * 512
    }

    fn head(&self, len: u32, put: Put<'_>) -> bool {
        let mut b = [0; BLOCK];
        (b[0], b[1]) = (HEAD, len);
        put(0, &b)
    }

    /// `bytes` after those before, no card needed.
    pub fn add(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            // (a whole run of them where they lie: not copied to be packed)
            if self.new.is_empty()
                && let Some((run, rest)) = bytes.split_at_checked(pack::RUN)
            {
                self.run(run);
                bytes = rest;
                continue;
            }
            let some = bytes.len().min(pack::RUN - self.new.len());
            self.new.extend_from_slice(&bytes[..some]);
            bytes = &bytes[some..];
            if self.new.len() == pack::RUN {
                self.waiting();
            }
        }
    }

    /// Whether anything stands in line.
    #[must_use]
    pub fn waits(&self) -> bool {
        self.owed || !self.line.is_empty()
    }

    /// One write, if the card would take it at once or the line is full; with
    /// nothing in line and the last time [`SOON`] ago, the piece begun too,
    /// which is written again when it is full. `false`: the run is full or
    /// the card refused, and the recording ends with what is there.
    #[must_use]
    pub fn send(&mut self, now: u32, ready: Ready<'_>, put: Put<'_>) -> bool {
        let soon = now.wrapping_sub(self.told) >= SOON;
        while self.line.len() > LINE {
            if !self.one(put) {
                return false;
            }
        }
        if !(self.waits() || soon) || !ready() {
            return true;
        }
        if self.waits() {
            return self.one(put);
        }
        self.told = now;
        self.waiting();
        while !self.line.is_empty() {
            if !self.one(put) {
                return false;
            }
        }
        self.rest(put)
    }

    /// The next write in line.
    fn one(&mut self, put: Put<'_>) -> bool {
        if core::mem::take(&mut self.owed) {
            return self.head(self.there(), put);
        }
        let Some(piece) = self.line.pop_front() else {
            return true;
        };
        let end = self.at + (PIECE / 512) as u32;
        if end > self.room || !put(self.at, &piece) {
            let _ = self.head(self.there(), put);
            return false;
        }
        self.at = end;
        self.pieces += 1;
        self.owed = self.pieces.is_multiple_of(OFTEN);
        self.spare = Some(piece);
        true
    }

    /// The piece begun, and the length with it.
    fn rest(&mut self, put: Put<'_>) -> bool {
        let n = self.n;
        if !n.is_multiple_of(4) {
            self.words[n / 4] &= (1 << (8 * (n % 4))) - 1;
        }
        let blocks = n.div_ceil(512);
        let last = blocks == 0
            || self.at + blocks as u32 <= self.room && put(self.at, &self.words[..blocks * BLOCK]);
        self.head(self.there() + if last { n as u32 } else { 0 }, put) && last
    }

    /// What waited for a run's bytes, on its way.
    fn waiting(&mut self) {
        if self.new.is_empty() {
            return;
        }
        let mut new = core::mem::take(&mut self.new);
        self.run(&new);
        new.clear();
        self.new = new;
    }

    /// `run` packed and on its way.
    fn run(&mut self, run: &[u8]) {
        let mut packed = core::mem::take(&mut self.packed);
        packed.clear();
        self.packer.run(run, &mut packed);
        self.on(&packed);
        self.packed = packed;
    }

    fn on(&mut self, mut bytes: &[u8]) {
        while let Some(&b) = bytes.first() {
            if self.n.is_multiple_of(4) && bytes.len() >= 4 {
                let four = bytes.as_chunks::<4>().0;
                let to = &mut self.words[self.n / 4..];
                let k = four.len().min(to.len());
                for (w, b) in to.iter_mut().zip(four) {
                    *w = u32::from_le_bytes(*b);
                }
                self.n += 4 * k;
                bytes = &bytes[4 * k..];
            } else {
                let (w, by) = (self.n / 4, 8 * (self.n % 4));
                // (a word's first byte: what the last piece left there goes)
                let had = if by == 0 { 0 } else { self.words[w] };
                self.words[w] = had | u32::from(b) << by;
                self.n += 1;
                bytes = &bytes[1..];
            }
            if self.n == PIECE {
                let next = self.spare.take();
                let next = next.unwrap_or_else(|| alloc::vec![0; PIECE / 4]);
                self.line
                    .push_back(core::mem::replace(&mut self.words, next));
                self.n = 0;
            }
        }
    }

    /// The end: what is left, and the length. Whether it is all there.
    pub fn end(mut self, put: Put<'_>) -> bool {
        self.waiting();
        while !self.line.is_empty() {
            if !self.one(put) {
                return false;
            }
        }
        self.words[self.n.div_ceil(4)..].fill(0);
        self.rest(put)
    }
}

/// The tape in a file as [`Reel`] left it, as far as it is whole.
#[must_use]
pub fn tape_of(file: &[u8]) -> Option<Cow<'_, [u8]>> {
    let (head, rest) = file.split_at_checked(512)?;
    let four = head.as_chunks::<4>().0;
    let len = u32::from_le_bytes(four[1]) as usize;
    let all = &rest[..len.min(rest.len())];
    match u32::from_le_bytes(four[0]) {
        HEAD => Some(pack::opened(all).into()),
        PLAIN => Some(all.into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    /// `bytes` in pieces of `each`, onto a card of `room` blocks that
    /// refuses the write after `good` of them.
    fn card(bytes: &[u8], each: usize, room: u32, good: usize, ends: bool) -> (Vec<u8>, bool) {
        let mut all = vec![0xEE; room as usize * 512];
        let mut left = good;
        let mut put = |at: u32, w: &[u32]| {
            left = left.saturating_sub(1);
            if left == 0 {
                return false;
            }
            let b: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
            assert!(b.len().is_multiple_of(512));
            all[at as usize * 512..][..b.len()].copy_from_slice(&b);
            true
        };
        let mut r = Reel::new(room).unwrap();
        let mut ok = bytes.chunks(each).all(|b| {
            r.add(b);
            (0..9).all(|_| r.send(0, &mut || true, &mut put))
        });
        if ok && ends {
            ok = r.end(&mut put);
        }
        (all, ok)
    }

    /// Bytes that don't pack, but for the lengths before each run.
    fn some(n: usize) -> Vec<u8> {
        let mut x = 7u32;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect()
    }

    fn had(c: &[u8]) -> Vec<u8> {
        tape_of(c).unwrap().into_owned()
    }

    #[test]
    fn what_is_recorded_is_what_is_on_the_card() {
        for n in [1, 3, 511, 512, PIECE - 1, PIECE, PIECE + 5, 9 * PIECE + 77] {
            for each in [1, 7, 4096, 100_000] {
                let (all, ok) = card(&some(n), each, 400, usize::MAX, true);
                assert!(ok);
                assert!(had(&all) == some(n), "{n} by {each}");
            }
        }
    }

    #[test]
    fn a_program_that_falls_over_leaves_what_its_length_says() {
        let all = some(10 * PIECE);
        let (c, _) = card(&all, 5000, 400, usize::MAX, false);
        assert!(had(&c) == all[..had(&c).len()] && had(&c).len() > 7 * PIECE);
        // before the first length: no recording, not a wrong one
        let (c, _) = card(&all[..PIECE], 5000, 400, usize::MAX, false);
        assert_eq!(tape_of(&c), None);
    }

    #[test]
    fn a_full_run_ends_the_recording_with_what_is_there() {
        let all = some(6 * PIECE);
        let (c, ok) = card(&all, 5000, 1 + 4 * (PIECE / 512) as u32, usize::MAX, true);
        assert!(!ok);
        assert!(had(&c) == all[..had(&c).len()] && had(&c).len() > 3 * PIECE);
        assert!(Reel::new(8).is_none());
    }

    #[test]
    fn a_quiet_one_is_on_the_card_every_two_seconds() {
        let all = some(90_000);
        let mut to = vec![0u8; 400 * 512];
        let mut writes = 0;
        let mut r = Reel::new(400).unwrap();
        for (k, b) in all.chunks(1000).enumerate() {
            let mut put = |at: u32, w: &[u32]| {
                writes += 1;
                let b: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
                to[at as usize * 512..][..b.len()].copy_from_slice(&b);
                true
            };
            let now = 500 * (k as u32 + 4);
            r.add(b);
            assert!((0..3).all(|_| r.send(now, &mut || true, &mut put)));
            if k % 4 == 0 {
                // it falls over here: all of it is there
                assert!(had(&to) == all[..1000 * (k + 1)], "after {k}");
            }
        }
        assert!(writes < 60, "{writes}");
    }

    #[test]
    fn a_card_that_is_busy_is_not_waited_for_until_the_line_is_full() {
        let all = some(3 * LINE * PIECE);
        let (mut to, mut writes) = (vec![0u8; 4000 * 512], 0);
        let mut r = Reel::new(4000).unwrap();
        let mut put = |at: u32, w: &[u32]| {
            writes += 1;
            let b: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
            to[at as usize * 512..][..b.len()].copy_from_slice(&b);
            true
        };
        for (k, b) in all.chunks(PIECE).enumerate() {
            r.add(b);
            assert!(r.send(0, &mut || false, &mut put));
            assert_eq!(r.line.len(), (k + 1).min(LINE), "after {k}");
        }
        // it is free again: one write each time, none lost
        let left = r.line.len();
        assert!(r.send(0, &mut || true, &mut put) && r.waits());
        assert!(r.line.len() + 1 >= left && r.end(&mut put));
        assert!(writes < 3 * LINE + 12, "{writes}");
        assert!(had(&to) == all);
    }

    #[test]
    fn one_from_before_it_was_packed_still_plays() {
        let mut f = vec![0u8; 512];
        f[..8].copy_from_slice(b"RPOT\x05\0\0\0");
        f.extend_from_slice(b"hello, and more");
        assert_eq!(had(&f), b"hello");
    }
}
