//! A small heap over one fixed piece of RAM, for the one part of an image
//! that needs `alloc` (TLS, on its own thread).
//!
//! What others do: dlmalloc, Windows CE's LocalAlloc and the usual
//! embedded linked lists keep free blocks on lists threaded through the
//! memory, so a stray write corrupts the allocator's own pointers and a
//! freed block is found by following them. Ours keeps no pointers: blocks
//! lie end to end, each behind its length, and are walked by index within
//! the piece, joined as they are passed. It is safe code, can't leave its
//! piece whatever is written there, and takes first fit's few dozen steps
//! at the hundred blocks a handshake holds.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// The heap: `w` is headers (length in words, doubled, plus 1 if used) and
/// the blocks behind them.
pub struct Heap<'a> {
    w: &'a mut [u64],
    /// Words held, headers included, and the most ever.
    held: usize,
    most: usize,
}

impl<'a> Heap<'a> {
    /// All of `w` free.
    #[must_use]
    pub fn new(w: &'a mut [u64]) -> Self {
        if let Some(n) = w.len().checked_sub(1) {
            w[0] = (n as u64) << 1;
        }
        Self {
            w,
            held: 0,
            most: 0,
        }
    }

    /// Bytes held now, and the most ever (headers included).
    #[must_use]
    pub const fn held(&self) -> (usize, usize) {
        (self.held * 8, self.most * 8)
    }

    fn head(&self, i: usize) -> Option<(usize, bool)> {
        let h = *self.w.get(i)?;
        let n = (h >> 1) as usize;
        // a header written over ends the walk, never leaves the piece
        (n < self.w.len() - i).then_some((n, h & 1 != 0))
    }

    /// A block of `bytes`, 8-aligned: its first word's index.
    pub fn take(&mut self, bytes: usize) -> Option<usize> {
        let want = bytes.div_ceil(8).max(1);
        let mut i = 0;
        while let Some((mut n, used)) = self.head(i) {
            if !used {
                while let Some((m, false)) = self.head(i + 1 + n) {
                    n += 1 + m;
                }
                if n >= want {
                    if n > want {
                        self.w[i + 1 + want] = ((n - want - 1) as u64) << 1;
                        n = want;
                    }
                    self.w[i] = (n as u64) << 1 | 1;
                    self.held += n + 1;
                    self.most = self.most.max(self.held);
                    return Some(i + 1);
                }
                self.w[i] = (n as u64) << 1;
            }
            i += 1 + n;
        }
        None
    }

    /// The block at `at` ([`Self::take`]'s) given back: whether it was one.
    pub fn give(&mut self, at: usize) -> bool {
        let Some(i) = at.checked_sub(1) else {
            return false;
        };
        let Some((n, true)) = self.head(i) else {
            return false;
        };
        self.w[i] = (n as u64) << 1;
        self.held -= n + 1;
        true
    }

    /// The piece itself.
    pub fn words(&mut self) -> &mut [u64] {
        self.w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_never_overlap_keep_their_bytes_and_all_come_back() {
        let mut ram = vec![0u64; 1_024];
        let mut h = Heap::new(&mut ram);
        let mut live: Vec<(usize, usize, u64)> = Vec::new();
        let mut s = 0x9E37_79B9u32;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as usize
        };
        let (mut made, mut full) = (0, 0);
        for k in 0..20_000u64 {
            if rnd() % 5 < 3 {
                let bytes = rnd() % 900;
                if let Some(at) = h.take(bytes) {
                    let n = bytes.div_ceil(8);
                    h.words()[at..at + n].fill(k);
                    live.push((at, n, k));
                    made += 1;
                } else {
                    full += 1;
                }
            } else if !live.is_empty() {
                let (at, n, v) = live.swap_remove(rnd() % live.len());
                assert!(h.words()[at..at + n].iter().all(|&w| w == v));
                assert!(h.give(at));
                assert!(!h.give(at), "not twice");
            }
        }
        assert!(made > 5_000 && full > 100, "{made} {full}");
        for (at, n, v) in live {
            assert!(h.words()[at..at + n].iter().all(|&w| w == v));
            assert!(h.give(at));
        }
        assert_eq!(h.held().0, 0);
        assert!(h.take(1_023 * 8).is_some(), "whole again");
        assert!(h.take(0).is_none());
    }

    #[test]
    fn no_room_odd_places_and_a_spoiled_header_are_refused() {
        assert!(Heap::new(&mut []).take(1).is_none());
        assert!(Heap::new(&mut [0]).take(1).is_none());
        let mut ram = [0u64; 64];
        let mut h = Heap::new(&mut ram);
        assert!(!h.give(0) && !h.give(1) && !h.give(1_000));
        let a = h.take(8).unwrap();
        h.words()[a + 1] = u64::MAX;
        assert!(h.take(8).is_none(), "the walk ends there");
        assert!(h.give(a));
    }
}
