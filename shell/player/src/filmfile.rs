//! The open film's file (R1111): where on the card each of its pieces
//! lies, found once as it opens, so a read at any place is one read of the
//! card, whatever pieces a much used card keeps it in.
//!
//! Rule 0: a file system's own reads follow the file's chain of clusters
//! to the place asked for (Windows CE's from the start of the file each
//! time it goes back); a film is read at two places by turns and sought
//! back and forth through 700 MB, thousands of links each time. Ours reads
//! the chain once and keeps its runs, 8 bytes each: one for a film copied
//! to a fresh card.

use rp_fat::AnyVolume;
use rp_hal_api::BlockDevice;

use crate::films::PATH;

/// Pieces held; what lies past them is read by the chain, slower.
const MOST: usize = 1024;
const SECTOR: u64 = 512;

/// One film's file.
pub struct FilmFile {
    /// Each piece: the file's sector after it, its first on the card.
    pieces: [(u32, u32); MOST],
    n: usize,
    /// Its bytes; 0: none is open.
    pub size: u64,
    path: [u8; PATH],
    len: usize,
}

impl FilmFile {
    /// None open, in place.
    #[must_use]
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, FilmFile {
            pieces: @each (0, 0),
            n: 0,
            size: 0,
            path: [0; PATH],
            len: 0,
        })
    }

    /// The file at `path` found. False when it can't be.
    #[optimize(size)]
    #[inline(never)]
    pub fn open<D: BlockDevice>(&mut self, card: &mut D, start: u32, path: &[u8]) -> bool {
        (self.n, self.size, self.len) = (0, 0, path.len());
        let Some(kept) = self.path.get_mut(..path.len()) else {
            return false;
        };
        kept.copy_from_slice(path);
        let Ok(name) = core::str::from_utf8(path) else {
            return false;
        };
        let Ok(mut vol) = AnyVolume::mount(card, start) else {
            return false;
        };
        let (pieces, n) = (&mut self.pieces, &mut self.n);
        let mut end = 0;
        self.size = vol
            .runs(name, &mut |lba, sectors| {
                end += sectors;
                pieces[*n] = (end, lba);
                *n += 1;
                *n < MOST
            })
            .unwrap_or(0);
        self.size > 0
    }

    /// How many pieces it lies in.
    #[must_use]
    pub const fn pieces(&self) -> usize {
        self.n
    }

    /// `out` filled from byte `at`; false when it can't be, or the file
    /// ends first.
    #[inline(never)]
    pub fn read<D: BlockDevice>(
        &self,
        card: &mut D,
        start: u32,
        mut at: u64,
        mut out: &mut [u8],
    ) -> bool {
        if at
            .checked_add(out.len() as u64)
            .is_none_or(|end| end > self.size)
        {
            return false;
        }
        while !out.is_empty() {
            let sector = (at / SECTOR) as u32;
            let k = self.pieces[..self.n].partition_point(|p| p.0 <= sector);
            let Some(&(end, lba)) = self.pieces[..self.n].get(k) else {
                return self.by_chain(card, start, at, out);
            };
            let first = if k == 0 { 0 } else { self.pieces[k - 1].0 };
            let lba = lba + (sector - first);
            let within = (at % SECTOR) as usize;
            let n = if within == 0 && out.len() >= SECTOR as usize {
                let n = (out.len() / 512).min((end - sector) as usize) * 512;
                if card.read_blocks(lba, &mut out[..n]).is_err() {
                    return false;
                }
                n
            } else {
                let mut b = [0; SECTOR as usize];
                if card.read_blocks(lba, &mut b).is_err() {
                    return false;
                }
                let n = out.len().min(b.len() - within);
                out[..n].copy_from_slice(&b[within..within + n]);
                n
            };
            at += n as u64;
            out = &mut out[n..];
        }
        true
    }

    #[optimize(size)]
    #[inline(never)]
    fn by_chain<D: BlockDevice>(&self, card: &mut D, start: u32, at: u64, out: &mut [u8]) -> bool {
        let Ok(name) = core::str::from_utf8(&self.path[..self.len]) else {
            return false;
        };
        let Ok(mut vol) = AnyVolume::mount(card, start) else {
            return false;
        };
        let mut n = 0;
        crate::cardread::with(|scratch| {
            vol.read_range(name, at, out.len() as u64, scratch, &mut |c| {
                if let Some(o) = out.get_mut(n..n + c.len()) {
                    o.copy_from_slice(c);
                }
                n += c.len();
            })
            .is_ok()
        }) && n == out.len()
    }
}

#[cfg(test)]
mod tests {
    use std::{boxed::Box, format, vec, vec::Vec};

    use rp_hal_api::BlockError;

    use super::*;

    struct Card {
        data: Vec<u8>,
        reads: usize,
    }

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            self.reads += 1;
            let at = lba as usize * 512;
            let from = self.data.get(at..at + buf.len());
            buf.copy_from_slice(from.ok_or(BlockError::OutOfRange)?);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let at = lba as usize * 512;
            let to = self.data.get_mut(at..at + buf.len());
            to.ok_or(BlockError::OutOfRange)?.copy_from_slice(buf);
            Ok(())
        }
    }

    /// A film in `n` pieces and more between them, on either kind of card.
    fn scattered(fs: rp_fat::mkfs::Fs, n: usize) -> (Card, u32, Vec<u8>) {
        let sectors = if fs == rp_fat::mkfs::Fs::Fat32 {
            80
        } else {
            16
        } << 11;
        let l = rp_fat::mkfs::plan(
            sectors,
            &rp_fat::mkfs::Options {
                fs: Some(fs),
                cluster_bytes: Some(1024),
                align_sectors: None,
                label: "FILMS",
                serial: 1,
            },
        )
        .unwrap();
        let mut card = Card {
            data: vec![0; sectors as usize * 512],
            reads: 0,
        };
        let mut scratch = vec![0; 64 * 1024];
        rp_fat::mkfs::write(&mut card, &l, &mut scratch).unwrap();
        let start = l.part_start;
        let mut vol = AnyVolume::mount(&mut card, start).unwrap();
        for k in 0..2 * n {
            vol.put(&format!("h/{k}"), &[1; 1000], &mut scratch)
                .unwrap();
        }
        let (mut size, mut k) = (16 << 20, 0);
        let filler = vec![3; size];
        while size >= 1024 {
            match vol.put(&format!("f/{k}"), &filler[..size], &mut scratch) {
                Ok(_) => k += 1,
                Err(_) => size /= 2,
            }
        }
        for k in (0..2 * n).step_by(2) {
            vol.remove(&format!("h/{k}")).unwrap();
        }
        let film: Vec<u8> = (0..n as u32 * 1024 - 1500)
            .map(|k| (k.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        vol.put("film.avi", &film, &mut scratch).unwrap();
        (card, start, film)
    }

    fn whole_film(fs: rp_fat::mkfs::Fs, n: usize) {
        let (mut card, start, film) = scattered(fs, n);
        let f = FilmFile::make(Box::leak(Box::new_uninit()));
        assert!(!f.open(&mut card, start, b"other.avi"));
        assert!(f.open(&mut card, start, b"film.avi"));
        assert_eq!(f.size, film.len() as u64);
        assert!(f.pieces() > n / 2, "{}", f.pieces());
        let mut out = vec![0; 9000];
        for at in (0..film.len() - 9000).step_by(film.len() / 40) {
            for len in [1, 511, 512, 9000] {
                assert!(f.read(&mut card, start, at as u64, &mut out[..len]));
                assert_eq!(out[..len], film[at..at + len], "{fs:?} {at} {len}");
            }
        }
        let n = film.len() as u64;
        assert!(f.read(&mut card, start, n - 7, &mut out[..7]));
        assert!(!f.read(&mut card, start, n - 7, &mut out[..8]));
        assert!(!f.read(&mut card, start, u64::MAX, &mut out[..8]));
        // A place in it is read once, the chain never looked at again.
        card.reads = 0;
        assert!(f.read(&mut card, start, 512 * 20, &mut out[..512]));
        assert_eq!(card.reads, 1);
    }

    #[test]
    fn a_film_in_pieces_is_read_as_it_was_written() {
        whole_film(rp_fat::mkfs::Fs::Fat32, 200);
        whole_film(rp_fat::mkfs::Fs::ExFat, 200);
    }

    #[test]
    fn a_film_in_more_pieces_than_are_held_is_read_all_the_same() {
        whole_film(rp_fat::mkfs::Fs::ExFat, 1300);
    }
}
