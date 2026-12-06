//! The carousel's faces kept on the card (R504, the owner's run os-0008:
//! "still showing just colored cards" at start, after a look switch and
//! after a game).
//!
//! Iterate, don't imitate (rule 0): SPB Mobile Shell drew its carousel's
//! pages when it opened; Android keeps each task's snapshot as a reduced
//! picture file in its system folder and loads it at boot
//! (`TaskSnapshotPersister`), iOS keeps an app's last snapshot in its
//! caches to show in the switcher before the app is live. Both decode a
//! compressed file per snapshot through the file system. Ours: one file
//! reserved once, a face's raw half picture (RGB565, the 3D core's own row
//! layout) at a fixed place in it per look and card, read and written
//! straight off the card's sectors in 32 KiB pieces a pass (no decoding,
//! no folder or FAT write after the first start; a piece is ~5 ms), so the
//! faces are on the ring a fraction of a second after the OS starts, a
//! game returns or the look changes, and the warm-up behind Today
//! (`Warm`) only refreshes them. A face is marked kept in the header only
//! after its last piece is written, and unmarked before its first: a
//! reset mid-write leaves it plain, never torn. Generic over the card so
//! the host tests run on a card image; FAT and exFAT alike.

use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;

/// The file (its folder made when missing).
pub const PATH: &str = "RPSYS/FACES.RPF";
const SECTOR: usize = 512;
const MAGIC: &[u8; 4] = b"RPF1";
/// The cards on the ring (`rp_ring::PAGES`).
pub const CARDS: usize = 8;
/// A face: 288 rows of 256 RGB565 texels (the half picture's rows held,
/// `rp_ring::HALF_CODE`, taller).
pub const FACE_BYTES: usize = 256 * 2 * 288;
const FACE_SECTORS: usize = FACE_BYTES / SECTOR;
/// Bytes read or written a pass (the card's scratch: 64 sectors).
pub const PIECE: usize = 32 * 1024;
/// Pieces a face takes.
pub const PIECES: usize = FACE_BYTES.div_ceil(PIECE);
/// Words copied at a time between the 2700G and the scratch (1 KiB of
/// stack).
const STEP: usize = 256;
const _: () = assert!(FACE_BYTES.is_multiple_of(SECTOR) && PIECE.is_multiple_of(4 * STEP));

/// Where the file lies and which faces it holds (a bit a card, a look a
/// word: 0 dark, 1 light).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The file's first sector on the card (its header).
    pub lba: u32,
    valid: [u16; 2],
}

impl Kept {
    /// Whether card `k`'s face in the look (`light`) is kept.
    #[must_use]
    pub fn has(&self, light: bool, k: usize) -> bool {
        k < CARDS && self.valid[usize::from(light)] & 1 << k != 0
    }

    /// The first sector of card `k`'s face in the look.
    fn face_lba(&self, light: bool, k: usize) -> u32 {
        self.lba + 1 + ((usize::from(light) * CARDS + k) * FACE_SECTORS) as u32
    }
}

#[optimize(size)]
fn header(valid: [u16; 2]) -> [u8; SECTOR] {
    let mut b = [0u8; SECTOR];
    b[..4].copy_from_slice(MAGIC);
    b[4..8].copy_from_slice(&(FACE_BYTES as u32).to_le_bytes());
    b[8..10].copy_from_slice(&valid[0].to_le_bytes());
    b[10..12].copy_from_slice(&valid[1].to_le_bytes());
    let crc = rp_pim::store::crc32(&b[..SECTOR - 4]);
    b[SECTOR - 4..].copy_from_slice(&crc.to_le_bytes());
    b
}

/// The file on the card's volume at `start`, found or made (`scratch`:
/// rp-fat's), and the faces it holds (none if its header is not whole or
/// was written for another face size).
///
/// # Errors
/// The reason in words: no volume, or not writable.
#[optimize(size)]
pub fn open<D: BlockDevice>(
    card: &mut D,
    start: u32,
    scratch: &mut [u8],
) -> Result<Kept, &'static str> {
    let bytes = SECTOR + 2 * CARDS * FACE_BYTES;
    let lba = {
        let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
        match vol.extent(PATH) {
            Ok(r) if r.sectors as usize >= bytes / SECTOR => r.lba,
            Ok(_) | Err(Error::NotFound | Error::Fragmented) => {
                let _ = vol.remove(PATH);
                vol.reserve(PATH, bytes, scratch)
                    .map_err(|_| "the card not writable")?
                    .lba
            }
            Err(_) => return Err("the card's folder not readable"),
        }
    };
    let mut b = [0u8; SECTOR];
    let mut valid = [0u16; 2];
    if card.read_blocks(lba, &mut b).is_ok() {
        let crc = u32::from_le_bytes([b[508], b[509], b[510], b[511]]);
        if &b[..4] == MAGIC
            && b[4..8] == (FACE_BYTES as u32).to_le_bytes()
            && rp_pim::store::crc32(&b[..SECTOR - 4]) == crc
        {
            valid = [
                u16::from_le_bytes([b[8], b[9]]),
                u16::from_le_bytes([b[10], b[11]]),
            ];
        }
    }
    Ok(Kept { lba, valid })
}

/// Marks card `k`'s face in the look kept (`on`) or not, in the header.
///
/// # Errors
/// The card refused the write (the header as it was).
pub fn mark<D: BlockDevice>(
    card: &mut D,
    kept: &mut Kept,
    light: bool,
    k: usize,
    on: bool,
) -> Result<(), &'static str> {
    if k >= CARDS {
        return Err("no such card");
    }
    let mut valid = kept.valid;
    let w = &mut valid[usize::from(light)];
    *w = if on { *w | 1 << k } else { *w & !(1 << k) };
    card.write_blocks(kept.lba, &header(valid))
        .map_err(|_| "the card refused the write")?;
    kept.valid = valid;
    Ok(())
}

/// The bytes of piece `piece` (`0..PIECES`) of a face.
fn piece_len(piece: usize) -> usize {
    PIECE.min(FACE_BYTES - piece * PIECE)
}

/// Writes piece `piece` of card `k`'s face in the look: `take(offset,
/// words)` fills `words` from the face's byte `offset` (false: it could
/// not, nothing written). The header is the caller's: [`mark`] the face
/// off before the first piece and on after the last.
///
/// # Errors
/// The face could not be read, or the card refused the write.
#[optimize(size)]
pub fn write_piece<D: BlockDevice>(
    card: &mut D,
    kept: &Kept,
    (light, k, piece): (bool, usize, usize),
    scratch: &mut [u8],
    take: &mut dyn FnMut(u32, &mut [u32]) -> bool,
) -> Result<(), &'static str> {
    if k >= CARDS || piece >= PIECES || scratch.len() < PIECE {
        return Err("no such piece");
    }
    let len = piece_len(piece);
    let mut words = [0u32; STEP];
    for (i, out) in scratch[..len].chunks_mut(4 * STEP).enumerate() {
        let n = out.len() / 4;
        if !take((piece * PIECE + i * 4 * STEP) as u32, &mut words[..n]) {
            return Err("the face could not be read");
        }
        for (o, w) in out.chunks_exact_mut(4).zip(&words[..n]) {
            o.copy_from_slice(&w.to_le_bytes());
        }
    }
    let lba = kept.face_lba(light, k) + (piece * PIECE / SECTOR) as u32;
    card.write_blocks(lba, &scratch[..len])
        .map_err(|_| "the card refused the write")
}

/// Reads piece `piece` of card `k`'s face in the look into `put(offset,
/// words)`.
///
/// # Errors
/// The face is not kept, the card refused the read, or `put` did.
#[optimize(size)]
pub fn read_piece<D: BlockDevice>(
    card: &mut D,
    kept: &Kept,
    (light, k, piece): (bool, usize, usize),
    scratch: &mut [u8],
    put: &mut dyn FnMut(u32, &[u32]) -> bool,
) -> Result<(), &'static str> {
    if !kept.has(light, k) || piece >= PIECES || scratch.len() < PIECE {
        return Err("no such face");
    }
    let len = piece_len(piece);
    let lba = kept.face_lba(light, k) + (piece * PIECE / SECTOR) as u32;
    card.read_blocks(lba, &mut scratch[..len])
        .map_err(|_| "the card refused the read")?;
    let mut words = [0u32; STEP];
    for (i, from) in scratch[..len].chunks(4 * STEP).enumerate() {
        let n = from.len() / 4;
        for (w, b) in words.iter_mut().zip(from.chunks_exact(4)) {
            *w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        if !put((piece * PIECE + i * 4 * STEP) as u32, &words[..n]) {
            return Err("the face could not be written");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use rp_hal_api::BlockError;
    use std::vec;
    use std::vec::Vec;

    struct Card(Vec<u8>, bool);

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let src = self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            if self.1 {
                return Err(BlockError::OutOfRange);
            }
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }

    fn card() -> (Card, u32) {
        let other = rp_fat::format::Entry {
            name: "RPIC0A.PAK",
            data: b"the icon pack",
        };
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 32 * 1024 * 1024 / 512,
            sectors_per_cluster: 8,
            files: &[other],
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        (Card(img, false), start)
    }

    fn face(seed: u32) -> Vec<u32> {
        (0..FACE_BYTES as u32 / 4)
            .map(|k| k.wrapping_mul(0x9E37_79B9) ^ seed)
            .collect()
    }

    fn save(c: &mut Card, kept: &mut Kept, light: bool, k: usize, f: &[u32]) {
        let mut scratch = vec![0u8; PIECE];
        mark(c, kept, light, k, false).unwrap();
        for piece in 0..PIECES {
            write_piece(c, kept, (light, k, piece), &mut scratch, &mut |off, w| {
                let o = off as usize / 4;
                w.copy_from_slice(&f[o..o + w.len()]);
                true
            })
            .unwrap();
        }
        mark(c, kept, light, k, true).unwrap();
    }

    fn load(c: &mut Card, kept: &Kept, light: bool, k: usize) -> Option<Vec<u32>> {
        let mut scratch = vec![0u8; PIECE];
        let mut out = vec![0u32; FACE_BYTES / 4];
        for piece in 0..PIECES {
            read_piece(c, kept, (light, k, piece), &mut scratch, &mut |off, w| {
                let o = off as usize / 4;
                out[o..o + w.len()].copy_from_slice(w);
                true
            })
            .ok()?;
        }
        Some(out)
    }

    #[test]
    fn each_look_s_faces_come_back_after_the_card_is_opened_again() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, &mut scratch).unwrap();
        assert!((0..CARDS).all(|k| !kept.has(false, k) && !kept.has(true, k)));
        let (d3, l3, d7) = (face(1), face(2), face(3));
        save(&mut c, &mut kept, false, 3, &d3);
        save(&mut c, &mut kept, true, 3, &l3);
        save(&mut c, &mut kept, false, 7, &d7);
        // A new start: the same file, the same faces, each in its place.
        let again = open(&mut c, start, &mut scratch).unwrap();
        assert_eq!(again, kept);
        assert_eq!(load(&mut c, &again, false, 3).unwrap(), d3);
        assert_eq!(load(&mut c, &again, true, 3).unwrap(), l3);
        assert_eq!(load(&mut c, &again, false, 7).unwrap(), d7);
        assert!(load(&mut c, &again, true, 7).is_none(), "never kept");
        assert!(load(&mut c, &again, false, 0).is_none());
    }

    #[test]
    fn a_face_cut_off_mid_write_is_not_kept() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, &mut scratch).unwrap();
        save(&mut c, &mut kept, false, 2, &face(9));
        // Rewritten, the start cut off after its first piece.
        let mut big = vec![0u8; PIECE];
        mark(&mut c, &mut kept, false, 2, false).unwrap();
        write_piece(&mut c, &kept, (false, 2, 0), &mut big, &mut |_, w| {
            w.fill(0);
            true
        })
        .unwrap();
        let again = open(&mut c, start, &mut scratch).unwrap();
        assert!(!again.has(false, 2), "half a face never shows");
        // A face that could not be read writes nothing.
        assert!(write_piece(&mut c, &kept, (false, 2, 1), &mut big, &mut |_, _| false).is_err());
    }

    #[test]
    fn a_header_not_whole_or_for_another_size_keeps_nothing() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, &mut scratch).unwrap();
        save(&mut c, &mut kept, false, 1, &face(4));
        let at = kept.lba as usize * 512;
        c.0[at + 20] ^= 1;
        assert!(!open(&mut c, start, &mut scratch).unwrap().has(false, 1));
        c.0[at + 20] ^= 1;
        assert!(open(&mut c, start, &mut scratch).unwrap().has(false, 1));
        let mut other = header([0xFF, 0xFF]);
        other[4..8].copy_from_slice(&1u32.to_le_bytes());
        c.0[at..at + 512].copy_from_slice(&other);
        let k = open(&mut c, start, &mut scratch).unwrap();
        assert!(!k.has(false, 1) && !k.has(true, 0));
    }

    #[test]
    fn a_card_that_refuses_writes_keeps_what_it_had() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, &mut scratch).unwrap();
        save(&mut c, &mut kept, true, 5, &face(6));
        c.1 = true;
        assert!(mark(&mut c, &mut kept, true, 5, false).is_err());
        assert!(kept.has(true, 5), "the header as it was");
        c.1 = false;
        assert_eq!(load(&mut c, &kept, true, 5).unwrap(), face(6));
    }
}
