//! A file written over many passes, on card space that is its own from
//! the first one (R1162).
//!
//! A staged run ([`AnyVolume::stage`]) is only *found* free: until its
//! commit, anything else put on the card meanwhile (a file, or the cluster
//! a folder grows by) is given the same clusters, and the next piece is
//! then written over it. The usual cure (a journal, or the space held in
//! the driver) needs a volume that stays mounted; ours is mounted a pass
//! at a time. So the run is linked at once under a name of its own
//! ([`Of`]), where nothing looks for a file, and takes the real name when
//! it is whole. A piece costs nothing more.
//!
//! What a pulled card, a reset or a power cut leaves is that name, never
//! the real one: [`sweep`] frees it at the next start.

use core::sync::atomic::{AtomicU32, Ordering};

use rp_fat::{AnyVolume, Error, Staged};
use rp_hal_api::BlockDevice;

/// Whose file it is: one under way each, so one name each. None lies in a
/// folder a phone or a page lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// A list of radio stations.
    Radio,
    /// A place's radar map.
    Map,
    /// Today's pictures kept made.
    Pictures,
    /// A file coming by Bluetooth.
    Share,
    /// The forecast kept for the next start.
    Forecast,
}

impl Of {
    /// Every one, for [`sweep`].
    const ALL: [Self; 5] = [
        Self::Radio,
        Self::Map,
        Self::Pictures,
        Self::Share,
        Self::Forecast,
    ];

    /// The name its space is held under.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Radio => "RPSYS/RADIO.TMP",
            Self::Map => "RPSYS/MAP.TMP",
            Self::Pictures => "RPSYS/PICTURES.TMP",
            Self::Share => "RPSYS/SHARE.TMP",
            Self::Forecast => "RPSYS/FORECAST.TMP",
        }
    }
}

/// Counts the sweeps: a claim made before the last one is no longer its
/// writer's (a game ran, and the card may be another one).
static SWEPT: AtomicU32 = AtomicU32::new(0);

/// A file's space, its own until [`link`], [`give_up`] or a [`sweep`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claim {
    run: Staged,
    of: Of,
    swept: u32,
}

impl Claim {
    /// Its whole sectors.
    #[must_use]
    pub const fn sectors(&self) -> u32 {
        self.run.sectors
    }

    /// Cut to the `len` bytes written, before [`link`]: the rest is freed
    /// there.
    ///
    /// # Errors
    /// As [`Staged::shorten`].
    pub fn shorten(&mut self, len: usize) -> Result<(), Error> {
        self.run.shorten(len)
    }

    fn good(&self) -> Result<(), Error> {
        if self.swept == SWEPT.load(Ordering::Relaxed) {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }
}

fn gone_ok(r: Result<(), Error>) -> Result<(), Error> {
    match r {
        Err(Error::NotFound) => Ok(()),
        r => r,
    }
}

/// One free run of `bytes` claimed for the file that will be `to`, whose
/// missing folders are made (what an earlier, broken-off writing holds is
/// freed first).
///
/// # Errors
/// The card's, or [`Error::Fragmented`]: no free run that long.
#[inline(never)]
#[optimize(size)]
pub fn claim<D: BlockDevice>(
    v: &mut AnyVolume<D>,
    of: Of,
    to: &str,
    bytes: usize,
    scratch: &mut [u8],
) -> Result<Claim, Error> {
    gone_ok(v.remove(of.name()))?;
    // (staging makes a path's folders: `to`'s here, the claim's own next,
    // so neither takes a cluster of the run once it is found)
    v.stage(to, 1, scratch)?;
    let run = v.stage(of.name(), bytes, scratch)?;
    v.commit(of.name(), run, scratch)?;
    Ok(Claim {
        run,
        of,
        swept: SWEPT.load(Ordering::Relaxed),
    })
}

/// Whole sectors of a claimed file, from its sector `at`.
///
/// # Errors
/// The card's, a piece past the run, or [`Error::NotFound`]: swept since.
#[inline(never)]
#[optimize(size)]
pub fn piece<D: BlockDevice>(
    v: &mut AnyVolume<D>,
    c: &Claim,
    at: u32,
    data: &[u8],
) -> Result<(), Error> {
    c.good()?;
    v.stage_write(&c.run, at, data)
}

/// The claimed file, whole now, made `to`. Its own name is given up and
/// the run committed in one pass, nothing between them, so a power cut
/// leaves the old `to` whole or the new one, as a commit always has.
///
/// # Errors
/// The card's, or [`Error::NotFound`]: the claim isn't there any more.
#[inline(never)]
#[optimize(size)]
pub fn link<D: BlockDevice>(
    v: &mut AnyVolume<D>,
    c: Claim,
    to: &str,
    scratch: &mut [u8],
) -> Result<(), Error> {
    c.good()?;
    if v.extent(c.of.name())?.lba != c.run.lba {
        return Err(Error::NotFound);
    }
    // (`to`'s folder, should it have gone meanwhile, made while the run is
    // still held: after, it could take a cluster of it)
    match v.stage(to, 1, scratch) {
        // (a card this file filled: only its folders were wanted)
        Ok(_) | Err(Error::Fragmented | Error::NoRoom) => {}
        Err(e) => return Err(e),
    }
    v.remove(c.of.name())?;
    v.commit(to, c.run, scratch).map(|_| ())
}

/// A claimed file not wanted after all: its space freed.
///
/// # Errors
/// The card's (then freed by the next claim or [`sweep`]).
#[inline(never)]
#[optimize(size)]
pub fn give_up<D: BlockDevice>(v: &mut AnyVolume<D>, c: Claim) -> Result<(), Error> {
    c.good()?;
    gone_ok(v.remove(c.of.name()))
}

/// At the start, and after a game had the card: every name still held is a
/// broken-off file's, freed, and no claim made before goes on. How many.
#[inline(never)]
#[optimize(size)]
pub fn sweep<D: BlockDevice>(v: &mut AnyVolume<D>) -> u32 {
    // (one core, and only the loop sweeps: no read-modify-write needed)
    SWEPT.store(
        SWEPT.load(Ordering::Relaxed).wrapping_add(1),
        Ordering::Relaxed,
    );
    Of::ALL
        .iter()
        .filter(|of| v.remove(of.name()).is_ok())
        .count() as u32
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::kept::tests::{Card, card, exfat_card, other_size};
    use rp_hal_api::BlockError;
    use std::string::String;
    use std::sync::{Mutex, MutexGuard};
    use std::vec::Vec;
    use std::{format, vec};

    /// Each writer's own file, as the image names it, and a length.
    const WRITERS: [(Of, &str, usize); 5] = [
        (Of::Radio, "RetroPane/Radio/popular.rpd", 90_001),
        (Of::Map, "RPMAPS/0A0B0C0D.RPM", 70_000),
        (Of::Pictures, "RPICSNAP.BIN", 81_920),
        (Of::Share, "Bluetooth/A photo from a phone.jpg", 60_123),
        (
            Of::Forecast,
            rp_weather::fcard::PATH,
            crate::fcard::FILE_MAX,
        ),
    ];

    /// [`SWEPT`] is one for the program: tests that sweep wait their turn.
    static TURN: Mutex<()> = Mutex::new(());
    pub(crate) fn turn() -> MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read<D: BlockDevice>(c: D, start: u32, path: &str) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        AnyVolume::mount(c, start)
            .ok()?
            .read_range(path, 0, u64::MAX, &mut [0u8; 512], &mut |b| {
                out.extend_from_slice(b);
            })
            .ok()?;
        Some(out)
    }

    fn bytes(n: usize, salt: u8) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 300) as u8 ^ salt).collect()
    }

    fn padded(f: &[u8]) -> Vec<u8> {
        let mut p = f.to_vec();
        p.resize(f.len().div_ceil(512) * 512, 0);
        p
    }

    fn old_name(i: usize) -> String {
        format!("Full/F{i:03}.TXT")
    }

    /// `(of, to, len)` written in two passes, each its own mount, and
    /// between them: a file put, a folder one entry short of full given a
    /// long name (it grows), and an old file moved into it. The claim's
    /// way, or only staged as before R1162. Whether the file itself, and
    /// everything else, is whole after.
    fn two_passes(make: fn() -> (Card, u32), w: (Of, &str, usize), claimed: bool) -> (bool, bool) {
        let (of, to, len) = w;
        let (mut c, start) = make();
        let mut sc = vec![0u8; 4096];
        let (file, put) = (bytes(len, 0), bytes(9_000, 0x55));
        let whole = padded(&file);
        let half = whole.len() / 1024 * 512;
        let mut v = AnyVolume::mount(&mut c, start).unwrap();
        v.put(to, b"the old one", &mut sc).unwrap();
        v.put("OLD.TXT", b"kept for years", &mut sc).unwrap();
        // (4 KiB a folder's cluster: 128 entries; exFAT's sets are 3)
        let n = if matches!(v, AnyVolume::ExFat(_)) {
            42
        } else {
            125
        };
        for i in 0..n {
            v.put(&old_name(i), format!("file {i}").as_bytes(), &mut sc)
                .unwrap();
        }
        let mut claim_ = None;
        let mut run = None;
        if claimed {
            claim_ = Some(claim(&mut v, of, to, len, &mut sc).unwrap());
        } else {
            run = Some(v.stage(to, len, &mut sc).unwrap());
        }
        let write = |v: &mut AnyVolume<&mut Card>, at: usize, d: &[u8]| match (&claim_, &run) {
            (Some(c), _) => piece(v, c, (at / 512) as u32, d).unwrap(),
            (_, Some(s)) => v.stage_write(s, (at / 512) as u32, d).unwrap(),
            _ => unreachable!(),
        };
        write(&mut v, 0, &whole[..half]);
        let mut v = AnyVolume::mount(&mut c, start).unwrap();
        v.put("Full/A long name that needs entries.txt", b"grown", &mut sc)
            .unwrap();
        v.rename("OLD.TXT", "Full/Moved here.txt", &mut sc).unwrap();
        v.put("SETTINGS.BIN", &put, &mut sc).unwrap();
        assert_eq!(read(&mut c, start, to).unwrap(), b"the old one");
        let mut v = AnyVolume::mount(&mut c, start).unwrap();
        write(&mut v, 0, &whole[..half]);
        write(&mut v, half, &whole[half..]);
        let linked = match (claim_, run) {
            (Some(c), _) => link(&mut v, c, to, &mut sc).is_ok(),
            (_, Some(s)) => v.commit(to, s, &mut sc).is_ok(),
            _ => unreachable!(),
        };
        let is = |c: &mut Card, p: &str, want: &[u8]| read(c, start, p).as_deref() == Some(want);
        let others = is(&mut c, "SETTINGS.BIN", &put)
            && is(&mut c, "Full/A long name that needs entries.txt", b"grown")
            && is(&mut c, "Full/Moved here.txt", b"kept for years");
        // files nothing touched meanwhile are never hit, either way
        for i in 0..n {
            assert!(is(&mut c, &old_name(i), format!("file {i}").as_bytes()));
        }
        assert_eq!(other_size(&mut c, start), 13);
        (linked && is(&mut c, to, &file), others)
    }

    #[test]
    fn everything_put_on_the_card_between_two_pieces_stays_whole() {
        let _t = turn();
        for w in WRITERS {
            for make in [card, exfat_card] {
                assert_eq!(two_passes(make, w, true), (true, true), "{w:?}");
            }
        }
    }

    /// What the claim is for: a run only staged is given to what comes
    /// next, and written over it.
    #[test]
    fn a_run_only_staged_is_written_over_what_came_between() {
        for w in WRITERS {
            for make in [card, exfat_card] {
                assert_eq!(two_passes(make, w, false), (false, false), "{w:?}");
            }
        }
    }

    /// A card that stops taking writes after `left` sectors (pulled, or the
    /// power gone), and keeps what it had.
    struct Cut<'a>(&'a mut Card, usize);
    impl BlockDevice for Cut<'_> {
        fn read_blocks(&mut self, lba: u32, b: &mut [u8]) -> Result<(), BlockError> {
            self.0.read_blocks(lba, b)
        }
        fn write_blocks(&mut self, lba: u32, b: &[u8]) -> Result<(), BlockError> {
            for (i, s) in b.chunks(512).enumerate() {
                self.1 = self.1.checked_sub(1).ok_or(BlockError::OutOfRange)?;
                self.0.write_blocks(lba + i as u32, s)?;
            }
            Ok(())
        }
    }

    /// The power gone after every single sector the whole writing makes:
    /// after the next start the file is the old one whole or the new one
    /// whole, and nothing is held.
    #[test]
    fn cut_after_any_sector_the_file_is_the_old_or_the_new_one_whole() {
        let _t = turn();
        let to = "RPMAPS/0A0B0C0D.RPM";
        let (old, new) = (bytes(6_000, 1), bytes(9_000, 2));
        let whole = padded(&new);
        for make in [card, exfat_card] {
            let (mut base, start) = make();
            let mut sc = vec![0u8; 4096];
            AnyVolume::mount(&mut base, start)
                .unwrap()
                .put(to, &old, &mut sc)
                .unwrap();
            let clean = base.0;
            let (mut c, mut cuts, mut news) = (Card(clean.clone()), 0, 0);
            loop {
                c.0.copy_from_slice(&clean);
                let done = (|| {
                    let mut v = AnyVolume::mount(Cut(&mut c, cuts), start)?;
                    let k = claim(&mut v, Of::Map, to, new.len(), &mut sc)?;
                    piece(&mut v, &k, 0, &whole[..4096])?;
                    piece(&mut v, &k, 8, &whole[4096..])?;
                    link(&mut v, k, to, &mut sc)
                })()
                .is_ok();
                let mut v = AnyVolume::mount(&mut c, start).unwrap();
                sweep(&mut v);
                assert_eq!(read(&mut c, start, Of::Map.name()), None, "cut {cuts}");
                let got = read(&mut c, start, to).expect("one of them");
                assert!(got == old || got == new, "cut {cuts}: neither whole");
                assert!(!done || got == new, "cut {cuts}");
                news += usize::from(got == new);
                assert_eq!(other_size(&mut c, start), 13);
                // and the next one is written as if nothing had been
                let mut v = AnyVolume::mount(&mut c, start).unwrap();
                let k = claim(&mut v, Of::Map, to, new.len(), &mut sc).unwrap();
                piece(&mut v, &k, 0, &whole).unwrap();
                link(&mut v, k, to, &mut sc).unwrap();
                assert_eq!(read(&mut c, start, to).unwrap(), new, "cut {cuts}");
                if done {
                    break;
                }
                cuts += 1;
            }
            assert!(cuts > 25 && news >= 1, "{cuts} cuts");
        }
    }

    /// After a game (or a start) no claim from before goes on: the card
    /// may be another one, and its sectors other files'.
    #[test]
    fn a_claim_from_before_a_sweep_writes_nothing() {
        let _t = turn();
        for make in [card, exfat_card] {
            let (mut c, start) = make();
            let mut sc = vec![0u8; 4096];
            let mut v = AnyVolume::mount(&mut c, start).unwrap();
            let k = claim(&mut v, Of::Share, "Bluetooth/a.jpg", 9_000, &mut sc).unwrap();
            assert_eq!(sweep(&mut v), 1);
            assert_eq!(sweep(&mut v), 0);
            v.put("NEXT.BIN", &bytes(9_000, 3), &mut sc).unwrap();
            let before = c.0.clone();
            let mut v = AnyVolume::mount(&mut c, start).unwrap();
            assert_eq!(piece(&mut v, &k, 0, &[9; 512]), Err(Error::NotFound));
            assert_eq!(
                link(&mut v, k, "Bluetooth/a.jpg", &mut sc),
                Err(Error::NotFound)
            );
            assert_eq!(give_up(&mut v, k), Err(Error::NotFound));
            assert!(c.0 == before, "nothing written");
        }
    }

    /// A file that takes the card's last free cluster is still linked, and
    /// 2,000 begun and dropped leave the space they had.
    #[test]
    fn a_full_card_links_and_dropped_files_hold_nothing() {
        let _t = turn();
        let (mut c, start) = card();
        let mut sc = vec![0u8; 32 * 1024];
        let mut v = AnyVolume::mount(&mut c, start).unwrap();
        for _ in 0..2_000 {
            claim(&mut v, Of::Share, "Bluetooth/a.bin", 1 << 20, &mut sc).unwrap();
        }
        let k = claim(&mut v, Of::Share, "Bluetooth/a.bin", 1 << 20, &mut sc).unwrap();
        give_up(&mut v, k).unwrap();
        v.put("RPSYS/x", b"x", &mut sc).unwrap();
        let mut n = 16 << 20;
        let k = loop {
            match claim(&mut v, Of::Share, "Bluetooth/a.bin", n, &mut sc) {
                Ok(k) => break k,
                Err(_) => n -= 4096,
            }
        };
        // (the gaps before it filled too)
        let mut i = 0;
        while v.put(&format!("G{i}"), b"x", &mut sc).is_ok() {
            i += 1;
        }
        assert!(!v.fits(1, &mut sc).unwrap(), "the card is full");
        piece(&mut v, &k, 0, &[7; 512]).unwrap();
        link(&mut v, k, "Bluetooth/a.bin", &mut sc).unwrap();
        assert_eq!(read(&mut c, start, "Bluetooth/a.bin").unwrap().len(), n);
    }
}
