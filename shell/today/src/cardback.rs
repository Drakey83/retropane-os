//! The SD card out of its slot and in again without a restart (R740,
//! docs/hw/sd.md): whether the card in the slot now is the one everything
//! kept in memory speaks of.
//!
//! Rule 0. Windows Mobile unmounts at once and mounts what comes as new, so
//! a file open across a card lifted by a pocket is lost, though the same
//! card is back a second later. Ours goes on where it was, once this has
//! looked at the card itself: the same volume, and every file the system
//! writes by its place still at that place.
//!
//! Any other card is a visitor ([`place`]). Windows Mobile keeps its own
//! files off the cards, so another card is only another card; ours starts
//! from one, so what it writes by place could land in a visitor's files. The
//! usual cure is to find and refresh everything that remembers a place, and
//! one forgotten spoils a card. Here a visitor's sectors have numbers of
//! their own: a place remembered from any other card isn't on this one, so
//! it fails by itself, and what the system owes its card waits for it.

use rp_fat::AnyVolume;
use rp_hal_api::BlockDevice;

/// The card the system started with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Was {
    /// Its volume's serial number.
    pub serial: u32,
    /// Where its volume starts.
    pub start: u32,
    /// Its sectors.
    pub blocks: u32,
}

/// Whether the user is told that the card in the slot is failing (R1438),
/// `rescued`: its reads that failed whole and then gave their blocks one by
/// one, since it was started; `told`: how many when it was last said.
///
/// Rule 0. Windows Mobile says nothing and hands back what it gets; a PC
/// tests the whole card, minutes of it, when asked. Ours costs nothing: a
/// weak place shows itself as the user's own files are read, and a card
/// pulled out can't be taken for one, as nothing is rescued from it. One
/// place may be a fluke, so two are waited for; then each two more say it
/// again, never every read.
#[must_use]
pub const fn failing(rescued: u32, told: &mut u32) -> bool {
    // (fewer than before: another card, or the same one started again)
    if rescued < *told {
        *told = 0;
    }
    let says = rescued >= *told + 2;
    if says {
        *told = rescued;
    }
    says
}

/// The bits of a sector's number that say which card it is on.
const VISIT: u32 = 30;
/// The most sectors a visitor may have for its numbers to fit (512 GB).
pub const MOST: u32 = 1 << VISIT;

/// The visit after `visit`: 1 to 3, never the system's own card's 0.
#[must_use]
pub const fn next_visit(visit: u32) -> u32 {
    visit % 3 + 1
}

/// Sector `lba` of the visitor of `visit`, as the system knows it.
#[must_use]
pub const fn place(visit: u32, lba: u32) -> u32 {
    visit << VISIT | lba
}

/// The sector of the card in the slot now (of `visit`, 0 the system's own)
/// that the system knows as `lba`; `None`: it is another card's.
#[must_use]
pub const fn sector(visit: u32, lba: u32) -> Option<u32> {
    if visit == 0 {
        // (any number: its card may be larger than a visitor may, and past
        // its end the driver refuses)
        Some(lba)
    } else if lba >> VISIT == visit {
        Some(lba & (MOST - 1))
    } else {
        None
    }
}

/// The card `card` (of `blocks` sectors, its volume at `start`), if it has a
/// volume that reads.
pub fn seen<D: BlockDevice>(card: &mut D, start: u32, blocks: u32) -> Option<Was> {
    let serial = AnyVolume::serial(card, start).ok()?;
    Some(Was {
        serial,
        start,
        blocks,
    })
}

/// The run log's files on a card (`rp_hal_x51v::cardlog`): how many, and
/// the path of each into a buffer (its length).
pub type Logs = (usize, fn(usize, &mut [u8; 32]) -> usize);

/// Whether `now` is the card that `was`, with each file of `held` still
/// lying at its first sector, and one of `logs` at `log`'s (0: no log).
///
/// # Errors
/// Why not, for the run log.
// (kept apart: `sd_back` asks three such in turn, and their buffers together
// were a 5.8 KB frame)
#[inline(never)]
#[optimize(size)]
pub fn same<D: BlockDevice>(
    card: &mut D,
    (was, now): (Option<Was>, Option<Was>),
    held: &[(&str, u32)],
    (log, logs): (u32, Logs),
) -> Result<(), &'static str> {
    let now = now.ok_or("no volume on it")?;
    if was != Some(now) {
        return Err("another card");
    }
    let mut vol = AnyVolume::mount(card, now.start).map_err(|_| "no volume on it")?;
    for &(path, lba) in held {
        if !vol.extent(path).is_ok_and(|r| r.lba == lba) {
            return Err("a file of the system's was moved");
        }
    }
    let mut b = [0u8; 32];
    let there = log == 0
        || (0..logs.0).any(|k| {
            let n = (logs.1)(k, &mut b);
            core::str::from_utf8(&b[..n]).is_ok_and(|p| vol.extent(p).is_ok_and(|r| r.lba == log))
        });
    there.then_some(()).ok_or("the run log was moved")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_api::BlockError;

    #[derive(Clone)]
    struct Ram(Vec<u8>);

    impl BlockDevice for Ram {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let from = self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?;
            buf.copy_from_slice(from);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            self.0[o..o + buf.len()].copy_from_slice(buf);
            Ok(())
        }
    }

    const START: u32 = rp_fat::format::PARTITION_START;
    const LOGS: Logs = (4, |k, out| {
        out[..11].copy_from_slice(b"rplog/0.txt");
        out[6] += k as u8;
        11
    });

    /// A card with the system's file and the third log's, and where they lie.
    fn card() -> (Ram, u32, u32) {
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 16 * 1024 * 1024 / 512,
            sectors_per_cluster: 8,
            files: &[],
            ballast: 0,
            blocked_clusters: &[],
        });
        let mut c = Ram(img);
        let mut v = AnyVolume::mount(&mut c, START).unwrap();
        let mut b = vec![0; 4096];
        let a = v.reserve("RPSYS/A.RPS", 1024, &mut b).unwrap().lba;
        let log = v.reserve("rplog/2.txt", 1024, &mut b).unwrap().lba;
        (c, a, log)
    }

    fn check(c: &mut Ram, was: Option<Was>, a: u32, log: u32) -> Result<(), &'static str> {
        let now = seen(c, START, 9);
        same(c, (was, now), &[("RPSYS/A.RPS", a)], (log, LOGS))
    }

    /// R1438: said at the second weak place, then only as more are found;
    /// a card started afresh is judged afresh.
    #[test]
    fn a_failing_card_is_said_once_for_every_two_weak_places() {
        let mut told = 0;
        let said: std::vec::Vec<_> = [0, 1, 1, 2, 2, 3, 4, 4, 0, 1, 2]
            .map(|n| super::failing(n, &mut told))
            .to_vec();
        let on = [3, 6, 10];
        for (k, s) in said.iter().enumerate() {
            assert_eq!(*s, on.contains(&k), "look {k}");
        }
    }

    #[test]
    fn the_same_card_is_known_though_a_pc_put_files_on_it() {
        let (mut c, a, log) = card();
        let was = seen(&mut c, START, 9);
        assert!(was.is_some());
        assert_eq!(check(&mut c, was, a, log), Ok(()));
        let mut v = AnyVolume::mount(&mut c, START).unwrap();
        v.put("Music/new.mp3", &[1; 9000], &mut [0; 4096]).unwrap();
        assert_eq!(check(&mut c, was, a, log), Ok(()));
        assert_eq!(check(&mut c, was, a, 0), Ok(()), "no log on it");
    }

    /// The card in the slot as the system reaches it.
    struct In(Ram, u32);

    impl BlockDevice for In {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let lba = sector(self.1, lba).ok_or(BlockError::Device)?;
            self.0.read_blocks(lba, buf)
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let lba = sector(self.1, lba).ok_or(BlockError::Device)?;
            self.0.write_blocks(lba, buf)
        }
    }

    #[test]
    fn a_visitor_is_read_and_written_and_no_other_cards_place_is_on_it() {
        let (own, a, log) = card();
        let mut last = 0;
        for _ in 0..5 {
            let visit = next_visit(last);
            assert!(visit != last && (1..=3).contains(&visit));
            let before = own.clone();
            let mut c = In(own.clone(), visit);
            for lba in [0, a, log, place(last, a), place(last, START)] {
                assert!(c.write_blocks(lba, &[7; 512]).is_err());
                assert!(c.read_blocks(lba, &mut [0; 512]).is_err());
            }
            assert!(c.0.0 == before.0, "nothing written");
            let at = place(visit, START);
            let mut v = AnyVolume::mount(&mut c, at).unwrap();
            v.put("My Documents/a.txt", &[3; 70_000], &mut [0; 4096])
                .unwrap();
            let r = v.extent("My Documents/a.txt").unwrap();
            assert_eq!(r.lba >> VISIT, visit, "its places are its own");
            // and the same file is there when that card is the system's
            let mut home = c.0;
            let mut v = AnyVolume::mount(&mut home, START).unwrap();
            assert_eq!(
                v.extent("My Documents/a.txt").unwrap().lba,
                r.lba & (MOST - 1)
            );
            last = visit;
        }
        assert_eq!(sector(0, u32::MAX), Some(u32::MAX), "a large card's own");
    }

    #[test]
    fn any_other_card_and_a_moved_file_are_refused() {
        let (mut c, a, log) = card();
        let was = seen(&mut c, START, 9);
        let other = was.map(|w| Was {
            serial: w.serial ^ 1,
            ..w
        });
        assert_eq!(check(&mut c, other, a, log), Err("another card"));
        assert_eq!(check(&mut c, None, a, log), Err("another card"));
        assert!(check(&mut c, was, a, log + 8).is_err());
        // deleted and made again behind another file: its old place is not its
        let mut v = AnyVolume::mount(&mut c, START).unwrap();
        v.remove("RPSYS/A.RPS").unwrap();
        v.put("pc.bin", &[1; 4096], &mut [0; 4096]).unwrap();
        assert!(check(&mut c, was, a, log).is_err(), "gone");
        let mut v = AnyVolume::mount(&mut c, START).unwrap();
        let moved = v.reserve("RPSYS/A.RPS", 1024, &mut [0; 4096]).unwrap().lba;
        if moved != a {
            assert!(check(&mut c, was, a, log).is_err(), "moved");
        }
        assert!(check(&mut Ram(vec![0; 1 << 20]), was, a, log).is_err());
    }
}
