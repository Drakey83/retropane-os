//! A tape's way to the card: whole pieces into a run of blocks set aside
//! before the program, its first block saying how much of it is written.
//!
//! Iterate: a phone's recorder appends to a file through the file system,
//! which writes its tables again as the file grows, and one cut short has no
//! index and doesn't play. Here the file is made whole beforehand (the shell
//! cuts it to its length after), a piece is one write with no table touched,
//! and the length is on the card again every [`OFTEN`] pieces: a program that
//! falls over, or the battery out, leaves a recording that plays to there.

use alloc::vec::Vec;

/// The first block's first word, and its second: bytes after the block.
pub const HEAD: u32 = u32::from_le_bytes(*b"RPOT");
/// A block's words.
const BLOCK: usize = 128;
/// A piece's bytes: one write.
pub const PIECE: usize = 16 << 10;
/// The length is written each so many pieces.
const OFTEN: u32 = 8;

/// The run, and what isn't on the card yet.
pub struct Reel {
    words: Vec<u32>,
    /// Bytes in `words`.
    n: usize,
    /// The next piece's block, and the run's blocks.
    at: u32,
    room: u32,
    pieces: u32,
}

/// Whether a write of words at a block was done.
pub type Put<'a> = &'a mut dyn FnMut(u32, &[u32]) -> bool;

impl Reel {
    /// A run of `room` blocks; `None`: too short for one piece.
    #[must_use]
    pub fn new(room: u32) -> Option<Self> {
        (room as usize > PIECE / 512).then(|| Self {
            words: alloc::vec![0; PIECE / 4],
            n: 0,
            at: 1,
            room,
            pieces: 0,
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

    /// `bytes` after those before. `false`: the run is full or the card
    /// refused, and the recording ends with what is there.
    #[must_use]
    pub fn add(&mut self, mut bytes: &[u8], put: Put<'_>) -> bool {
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
            if self.n == PIECE && !self.piece(PIECE / 512, put) {
                return false;
            }
        }
        true
    }

    /// The first `blocks` of `words` onto the card.
    fn piece(&mut self, blocks: usize, put: Put<'_>) -> bool {
        let end = self.at + blocks as u32;
        if end > self.room || !put(self.at, &self.words[..blocks * BLOCK]) {
            let _ = self.head(self.there(), put);
            return false;
        }
        (self.at, self.n) = (end, 0);
        self.pieces += 1;
        !self.pieces.is_multiple_of(OFTEN) || self.head(self.there(), put)
    }

    /// The end: what is left, and the length. Whether it is all there.
    pub fn end(mut self, put: Put<'_>) -> bool {
        let (n, had) = (self.n, self.there());
        let words = n.div_ceil(4);
        if !n.is_multiple_of(4) {
            self.words[words - 1] &= (1 << (8 * (n % 4))) - 1;
        }
        self.words[words..].fill(0);
        let blocks = n.div_ceil(512);
        let last = blocks == 0
            || self.at + blocks as u32 <= self.room && put(self.at, &self.words[..blocks * BLOCK]);
        self.head(had + if last { n as u32 } else { 0 }, put) && last
    }
}

/// The tape in a file as [`Reel`] left it.
#[must_use]
pub fn tape_of(file: &[u8]) -> Option<&[u8]> {
    let (head, rest) = file.split_at_checked(512)?;
    let four = head.as_chunks::<4>().0;
    let len = u32::from_le_bytes(four[1]) as usize;
    (u32::from_le_bytes(four[0]) == HEAD).then(|| &rest[..len.min(rest.len())])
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
        let mut ok = bytes.chunks(each).all(|b| r.add(b, &mut put));
        if ok && ends {
            ok = r.end(&mut put);
        }
        (all, ok)
    }

    fn some(n: usize) -> Vec<u8> {
        (0..n).map(|i| ((i * 31) >> 3) as u8 | 1).collect()
    }

    #[test]
    fn what_is_recorded_is_what_is_on_the_card() {
        for n in [1, 3, 511, 512, PIECE - 1, PIECE, PIECE + 5, 9 * PIECE + 77] {
            for each in [1, 7, 4096, 100_000] {
                let (all, ok) = card(&some(n), each, 400, usize::MAX, true);
                assert!(ok);
                assert_eq!(tape_of(&all), Some(&some(n)[..]), "{n} by {each}");
            }
        }
    }

    #[test]
    fn a_program_that_falls_over_leaves_what_its_length_says() {
        let all = some(10 * PIECE);
        let (c, _) = card(&all, 5000, 400, usize::MAX, false);
        assert_eq!(tape_of(&c), Some(&all[..8 * PIECE]));
        // before the first length: no recording, not a wrong one
        let (c, _) = card(&all[..PIECE], 5000, 400, usize::MAX, false);
        assert_eq!(tape_of(&c), None);
    }

    #[test]
    fn a_full_run_ends_the_recording_with_what_is_there() {
        let all = some(6 * PIECE);
        let (c, ok) = card(&all, 5000, 1 + 4 * (PIECE / 512) as u32, usize::MAX, true);
        assert!(!ok);
        assert_eq!(tape_of(&c), Some(&all[..4 * PIECE]));
        assert!(Reel::new(8).is_none());
    }
}
