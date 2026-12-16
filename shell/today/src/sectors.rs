//! The card's sectors read ahead and kept (R801): a folder looked through or
//! a file table followed asks the card for one sector at a time, and a card
//! answers eight in nearly the time of one (its command's start-up is most of
//! the wait, docs/hw/sd.md). So a single sector brings the 4 KB around it,
//! and the last [`KEPT`] such pieces answer again: listing the music, finding
//! a song, opening a program or a picture all go through here.
//!
//! Only what the card holds is ever given: a write drops every piece it
//! touches, a longer read goes to the card itself, and the owner of the card
//! calls [`Sectors::forget`] when anything else has driven it (a game) or it
//! is another card.

use rp_hal_api::{BlockDevice, BlockError};

/// A sector's bytes.
const S: usize = 512;
/// Sectors a piece holds (4 KB, on its own multiple: a cluster's part).
const PER: usize = 8;
/// Pieces kept: the boot sector's, the file table's, and six of folders.
pub const KEPT: usize = 8;

/// A piece of the card, where the card's DMA can write it.
#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct Piece([u8; PER * S]);

impl Piece {
    const EMPTY: Self = Self([0; PER * S]);
}

/// The pieces kept, of one card at a time.
pub struct Sectors {
    data: [Piece; KEPT],
    /// Each piece's first sector, and when it last answered (0: empty).
    at: [(u32, u32); KEPT],
    now: u32,
    /// Which card they are of (the caller's number).
    of: u8,
}

impl Default for Sectors {
    fn default() -> Self {
        Self::new()
    }
}

impl Sectors {
    /// Nothing kept.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            data: [Piece::EMPTY; KEPT],
            at: [(0, 0); KEPT],
            now: 0,
            of: 0,
        }
    }

    /// [`Self::new`] made in its place (32 KB: never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Sectors {
            data: @each Piece::EMPTY,
            at: [(0, 0); KEPT],
            now: 0,
            of: 0,
        })
    }

    /// Everything kept let go.
    pub fn forget(&mut self) {
        self.at = [(0, 0); KEPT];
    }

    /// The pieces are of card `of` from here on: another's let go.
    fn turn_to(&mut self, of: u8) {
        if self.of != of {
            self.forget();
            self.of = of;
        }
    }

    /// `buf` read from sector `lba` of `card` (number `of`): one sector from
    /// what is kept, or with the piece around it; more straight off the card.
    ///
    /// # Errors
    /// The card's own.
    pub fn read<D: BlockDevice>(
        &mut self,
        card: &mut D,
        of: u8,
        lba: u32,
        buf: &mut [u8],
    ) -> Result<(), BlockError> {
        if buf.len() != S {
            return card.read_blocks(lba, buf);
        }
        self.turn_to(of);
        let first = lba - lba % PER as u32;
        let from = (lba - first) as usize * S;
        self.now = self.now.wrapping_add(1).max(1);
        let held = self.at.iter().position(|&(a, t)| t != 0 && a == first);
        let k = if let Some(k) = held {
            k
        } else {
            // the one that answered longest ago (an empty one first)
            let k = (0..KEPT).min_by_key(|&k| self.at[k].1).unwrap_or(0);
            self.at[k] = (0, 0);
            if card.read_blocks(first, &mut self.data[k].0).is_err() {
                // past the card's end, or a bad sector beside it: the one
                // asked for, alone
                return card.read_blocks(lba, buf);
            }
            k
        };
        self.at[k] = (first, self.now);
        buf.copy_from_slice(&self.data[k].0[from..from + S]);
        Ok(())
    }

    /// `sectors` from `lba` of card `of` are being written: every piece they
    /// touch let go (before the write, so one that fails half way leaves
    /// nothing old here).
    pub fn written(&mut self, of: u8, lba: u32, sectors: u32) {
        if self.of != of {
            return;
        }
        let end = lba.saturating_add(sectors);
        for p in &mut self.at {
            if p.1 != 0 && p.0 < end && lba < p.0.saturating_add(PER as u32) {
                *p = (0, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// A card of numbered sectors that counts its commands.
    struct Disk(Vec<u8>, u32);

    impl BlockDevice for Disk {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            self.1 += 1;
            let a = lba as usize * S;
            buf.copy_from_slice(self.0.get(a..a + buf.len()).ok_or(BlockError::OutOfRange)?);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let a = lba as usize * S;
            self.0[a..a + buf.len()].copy_from_slice(buf);
            Ok(())
        }
    }

    fn disk(sectors: usize) -> Disk {
        Disk((0..sectors * S).map(|i| (i / S * 7 + i) as u8).collect(), 0)
    }

    #[test]
    fn a_folder_walked_is_an_eighth_of_the_commands_and_free_again() {
        let (mut d, mut s) = (disk(64), Sectors::new());
        let mut b = [0u8; S];
        for _ in 0..2 {
            for lba in 0..64 {
                s.read(&mut d, 1, lba, &mut b).unwrap();
                assert_eq!(b, d.0[lba as usize * S..][..S]);
            }
        }
        assert_eq!(d.1, 8);
    }

    #[test]
    fn the_card_s_last_sectors_are_still_read() {
        let (mut d, mut s) = (disk(13), Sectors::new());
        let mut b = [0u8; S];
        s.read(&mut d, 1, 12, &mut b).unwrap();
        assert_eq!(b, d.0[12 * S..]);
        assert!(s.read(&mut d, 1, 13, &mut b).is_err());
    }

    #[test]
    fn another_card_or_a_forget_reads_again() {
        let (mut a, mut b, mut s) = (disk(16), disk(16), Sectors::new());
        b.0.fill(9);
        let mut x = [0u8; S];
        s.read(&mut a, 1, 3, &mut x).unwrap();
        s.read(&mut b, 2, 3, &mut x).unwrap();
        assert_eq!(x, [9; S]);
        b.0.fill(8);
        s.forget();
        s.read(&mut b, 2, 3, &mut x).unwrap();
        assert_eq!(x, [8; S]);
    }

    /// Any order of reads and writes, long and short: always what the card
    /// holds.
    #[test]
    fn never_a_stale_sector() {
        let (mut d, mut s) = (disk(200), Sectors::new());
        let mut r = 0x1234_5678u32;
        let mut next = |n: u32| {
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            r % n
        };
        for i in 0..50_000u32 {
            let n = 1 + next(12);
            let lba = next(200 - n);
            if next(4) == 0 {
                s.written(1, lba, n);
                let new: Vec<u8> = (0..n as usize * S).map(|k| (k as u32 ^ i) as u8).collect();
                d.write_blocks(lba, &new).unwrap();
            } else {
                let n = if next(3) == 0 { n } else { 1 };
                let mut b = std::vec![0u8; n as usize * S];
                s.read(&mut d, 1, lba, &mut b).unwrap();
                assert_eq!(b, d.0[lba as usize * S..][..n as usize * S]);
            }
        }
    }
}
