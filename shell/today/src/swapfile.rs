//! Game Mode's swap file on the card (design B's full tier, G8;
//! os-build.md O4c-6c): one run of blocks the kernel writes the frozen
//! shell's compressed RAM into while a game runs, so the game gets those
//! frames too.
//!
//! Found once (where it lies: no directory or FAT write after), made the
//! first time a game starts (zeros in one run of clusters, a few seconds
//! once), and written over by every game after: G8's measurement on the
//! X51v (2026-11-23) has a file written before at 5.0 MB/s against 3.4 the
//! first time over fresh blocks, so one kept file is the fast case. The
//! kernel encrypts what it writes (ChaCha12, a key for each game), so the
//! file never holds the shell's RAM in the clear.
//! Generic over the card so the host tests run on a card image.

use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;

/// The file (beside the settings' record).
pub const PATH: &str = "RPSYS/GAMEMODE.SWP";
/// Its size: 16 MiB, sixteen 1 MiB runs (8 before R995). The shell's store measured 3.6 MiB
/// (O4b, emu-game); a store larger than the file isn't written (the game
/// then runs with it in RAM). Claude's call (the owner's delegation
/// 2026-11-30): twice the measured store, against the card's room and the
/// one-time making (~2.4 s at the X51v's 3.4 MB/s over fresh blocks).
/// R995 (2026-12-22): 16 MiB, the frozen pages kept whole now going out
/// too (runs today-0223/-0227: a store of 962-1,054 frames and 1,013-1,295
/// whole pages, ten runs); an 8 MiB file found is made again at this size
/// once (~4.8 s), and the kernel writes what fits of a larger freeze.
pub const MIB: u32 = 16;
const BYTES: usize = (MIB as usize) << 20;
const BLOCKS: u32 = MIB * 2048;

/// Where the file lies: its first block and its blocks (whole megabytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// Its first block on the card.
    pub lba: u32,
    /// Its blocks.
    pub blocks: u32,
    /// Made now (it wasn't on the card, or was too small or in pieces).
    pub made: bool,
}

/// Finds the swap file, or makes it (`scratch`: the zeros' buffer, a
/// sector at least; larger writes faster).
///
/// # Errors
/// The card isn't readable, or has no run of free clusters that long.
#[optimize(size)]
pub fn open<D: BlockDevice>(
    card: &mut D,
    start: u32,
    scratch: &mut [u8],
) -> Result<Place, &'static str> {
    let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
    match vol.extent(PATH) {
        Ok(r) if r.sectors >= BLOCKS => Ok(Place {
            lba: r.lba,
            blocks: BLOCKS,
            made: false,
        }),
        Ok(_) | Err(Error::NotFound | Error::Fragmented) => {
            let r = vol.reserve(PATH, BYTES, scratch).map_err(|e| match e {
                Error::Fragmented | Error::NoRoom => "no room on the card for Game Mode's swap",
                _ => "the card not writable",
            })?;
            Ok(Place {
                lba: r.lba,
                blocks: BLOCKS,
                made: true,
            })
        }
        Err(_) => Err("the card's folder not readable"),
    }
}

/// The frozen pictures' swap file (R788, the card tier:
/// `rp_draw::frozen`), beside Game Mode's and apart from it (each game
/// writes over Game Mode's).
pub const FROZEN_PATH: &str = "RPSYS/FROZEN.SWP";
/// Its size: 16 MiB. The frozen store in RAM is 4.4 MB and holds two or
/// three programs' pictures, compressed; the card tier holds about four
/// times that, every warm program's set with room for the log to run on
/// before it writes over a copy still wanted. Claude's call (the owner's
/// delegation 2026-11-30): a few programs' worth against a card's room.
pub const FROZEN_MIB: u32 = 16;

/// Finds the frozen pictures' swap file, or makes it: one run of
/// clusters linked with nothing written into it (the tier reads only what
/// it wrote, so no zeros are needed: made in milliseconds, not the ~5 s
/// zeros would take at the X51v's 3.4 MB/s, and never in the loop's way).
///
/// # Errors
/// The card isn't readable, or has no run of free clusters that long.
#[optimize(size)]
pub fn open_frozen<D: BlockDevice>(
    card: &mut D,
    start: u32,
    scratch: &mut [u8],
) -> Result<Place, &'static str> {
    let blocks = FROZEN_MIB * 2048;
    let bytes = (FROZEN_MIB as usize) << 20;
    let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
    match vol.extent(FROZEN_PATH) {
        Ok(r) if r.sectors >= blocks => Ok(Place {
            lba: r.lba,
            blocks,
            made: false,
        }),
        Ok(_) | Err(Error::NotFound | Error::Fragmented) => {
            let room = |e| match e {
                Error::Fragmented | Error::NoRoom => {
                    "no room on the card for the frozen pictures' swap"
                }
                _ => "the card not writable",
            };
            let st = vol.stage(FROZEN_PATH, bytes, scratch).map_err(room)?;
            let lba = st.lba;
            vol.commit(FROZEN_PATH, st, scratch).map_err(room)?;
            Ok(Place {
                lba,
                blocks,
                made: true,
            })
        }
        Err(_) => Err("the card's folder not readable"),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use rp_hal_api::BlockError;
    use std::vec::Vec;

    struct Card(Vec<u8>);

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let src = self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }

    fn card(mib: usize, files: &[rp_fat::format::Entry<'_>]) -> (Card, u32) {
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: (mib << 20) as u32 / 512,
            sectors_per_cluster: 8,
            files,
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        (Card(img), start)
    }

    /// Made once, zeros, in one run inside the card; found where it lies
    /// after, with nothing written.
    #[test]
    fn made_once_then_found_where_it_lies() {
        let (mut c, start) = card(
            48,
            &[rp_fat::format::Entry {
                name: "RPIC0A.PAK",
                data: b"the icon pack",
            }],
        );
        let mut scratch = [0xAAu8; 8192];
        let first = open(&mut c, start, &mut scratch).unwrap();
        assert!(first.made);
        assert_eq!(first.blocks, BLOCKS);
        let at = first.lba as usize * 512;
        assert!(at + (BYTES) <= c.0.len(), "inside the card");
        assert!(c.0[at..at + BYTES].iter().all(|&b| b == 0), "zeros");
        let before = c.0.clone();
        let again = open(&mut c, start, &mut scratch).unwrap();
        assert_eq!(
            again,
            Place {
                made: false,
                ..first
            }
        );
        assert!(c.0 == before, "finding it writes nothing");
    }

    /// A file too small (an older build's, say) is made again whole.
    #[test]
    fn a_short_file_is_made_again() {
        let short = [7u8; 4096];
        let (mut c, start) = card(
            48,
            &[rp_fat::format::Entry {
                name: PATH,
                data: &short,
            }],
        );
        let mut scratch = [0u8; 4096];
        let p = open(&mut c, start, &mut scratch).unwrap();
        assert!(p.made);
        assert_eq!(open(&mut c, start, &mut scratch).unwrap().lba, p.lba);
    }

    /// A card with no run of the file's size free says so, and leaves no
    /// file.
    #[test]
    fn no_room_is_said_and_leaves_nothing() {
        let (mut c, start) = card(MIB as usize, &[]);
        let mut scratch = [0u8; 4096];
        assert_eq!(
            open(&mut c, start, &mut scratch),
            Err("no room on the card for Game Mode's swap")
        );
        let mut vol = AnyVolume::mount(&mut c, start).unwrap();
        assert!(matches!(vol.extent(PATH), Err(Error::NotFound)));
    }

    /// R788: the frozen pictures' file made in one run with nothing
    /// written into it (the card's old bytes left as they were), found
    /// after, and apart from Game Mode's.
    #[test]
    fn the_frozen_swap_is_made_with_nothing_written_into_it() {
        let (mut c, start) = card(64, &[]);
        let mut scratch = [0u8; 4096];
        let p = open_frozen(&mut c, start, &mut scratch).unwrap();
        assert!(p.made);
        assert_eq!(p.blocks, 32_768);
        let at = p.lba as usize * 512;
        assert!(at + (16 << 20) <= c.0.len(), "inside the card");
        let g = open(&mut c, start, &mut scratch).unwrap();
        let (a, b) = (p.lba..p.lba + p.blocks, g.lba..g.lba + g.blocks);
        assert!(
            a.end <= b.start || b.end <= a.start,
            "apart from Game Mode's"
        );
        let before = c.0.clone();
        let again = open_frozen(&mut c, start, &mut scratch).unwrap();
        assert_eq!(again, Place { made: false, ..p });
        assert!(c.0 == before, "finding it writes nothing");
        // what the tier writes there reads back
        let mut vol = AnyVolume::mount(&mut c, start).unwrap();
        assert_eq!(vol.extent(FROZEN_PATH).unwrap().lba, p.lba);
    }
}
