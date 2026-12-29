//! What the drivers' test writes to a card and how it is checked there
//! (`image::grouptest`, R740, ADR-0013).
//!
//! `rp-wmbench` writes one piece over and over, the same 256 bytes all
//! through it: a sector written to the wrong place, twice, or not at all
//! over the round before's reads back as right. Here every word says which
//! run, which area and which place it is, so any of those is seen, in one
//! byte or in a whole sector.

/// The word at byte `at` of the area `area` (under 4,096) in the run `run`.
/// Within a run no two places of any two areas hold the same word (areas
/// up to 4 MB): both steps can be undone.
#[must_use]
pub const fn word(run: u32, area: u32, at: u32) -> u32 {
    let x = (area << 20 | (at / 4) & 0xF_FFFF).wrapping_mul(0x9E37_79B1);
    x ^ x >> 15 ^ run
}

/// `piece` filled as the part of the area from byte `at` on (a multiple of
/// 4, as is its length).
pub fn fill(piece: &mut [u8], run: u32, area: u32, at: u32) {
    for (i, w) in piece.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *w = word(run, area, at + 4 * i as u32).to_le_bytes();
    }
}

/// What reading an area back found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Bytes looked at.
    pub read: u32,
    /// Bytes not as written.
    pub wrong: u32,
    /// The first of them, from the area's start.
    pub first: u32,
}

impl Found {
    /// The next `got` bytes of the area compared, every one. (Each part a
    /// multiple of 4 long, as sectors are.)
    pub fn look(&mut self, got: &[u8], run: u32, area: u32) {
        for g in got.chunks(4) {
            let want = word(run, area, self.read).to_le_bytes();
            for (k, b) in g.iter().enumerate() {
                if *b != want[k] {
                    if self.wrong == 0 {
                        self.first = self.read + k as u32;
                    }
                    self.wrong += 1;
                }
            }
            self.read += g.len() as u32;
        }
    }

    /// All `len` bytes looked at and every one right.
    #[must_use]
    pub const fn whole(&self, len: u32) -> bool {
        self.read == len && self.wrong == 0
    }
}

/// Where the test's own file lies, read back from the card's file system
/// once the file is on it: the only sectors the test ever writes itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Own {
    runs: [(u32, u32); 8],
    n: usize,
}

impl Own {
    /// One more run of the file's; `false`: no room to keep it (that part
    /// is then never written).
    pub fn add(&mut self, first: u32, sectors: u32) -> bool {
        let Some(r) = self.runs.get_mut(self.n) else {
            return false;
        };
        *r = (first, sectors);
        self.n += 1;
        true
    }

    /// The runs, first sector and how many.
    #[must_use]
    pub fn runs(&self) -> &[(u32, u32)] {
        &self.runs[..self.n]
    }

    /// Whether every one of `sectors` sectors from `lba` on is the file's,
    /// in one run.
    #[must_use]
    pub fn holds(&self, lba: u32, sectors: usize) -> bool {
        let (from, to) = (u64::from(lba), u64::from(lba) + sectors as u64);
        sectors > 0
            && self.runs().iter().any(|&(first, n)| {
                u64::from(first) <= from && to <= u64::from(first) + u64::from(n)
            })
    }

    /// The first `blocks` whole erase blocks of `block` sectors on end in it.
    #[must_use]
    pub fn whole(&self, block: u32, blocks: u32) -> Option<u32> {
        self.runs().iter().find_map(|&(first, _)| {
            let at = first.checked_next_multiple_of(block)?;
            self.holds(at, (block * blocks) as usize).then_some(at)
        })
    }
}

/// A new file `path` of `bytes`, made by the file system on the volume at
/// `start`, and where it lies. What is in it is whatever the card held
/// there. The caller has seen that there is no such file.
///
/// # Errors
/// The file system's, by name.
pub fn own<D: rp_hal_api::BlockDevice>(
    dev: D,
    start: u32,
    path: &str,
    bytes: usize,
    work: &mut [u8],
) -> Result<Own, &'static str> {
    let mut vol = rp_fat::AnyVolume::mount(dev, start).map_err(|e| e.name())?;
    let s = vol.stage(path, bytes, work).map_err(|e| e.name())?;
    vol.commit(path, s, work).map_err(|e| e.name())?;
    let mut own = Own::default();
    vol.runs(path, &mut |first, n| own.add(first, n))
        .map_err(|e| e.name())?;
    Ok(own)
}

/// The folder the ordinary files go in: the test's own, gone after it.
pub const FOLDER: &str = "rp-group";
/// How many files that folder holds at once.
const MANY: usize = 64;
/// The lengths each small file takes: around a sector's, a cluster's and a
/// write run's edges, and none of them.
const LENGTHS: [usize; 11] = [
    1, 3, 511, 512, 513, 4_095, 4_097, 32_775, 65_536, 65_537, 100_001,
];
/// What is added to a file at its end.
const MORE: usize = 777;
const LARGE: usize = 2_000_003;
const PIECE: usize = 64 * 1024;
/// The room [`everyday`] wants: a file's bytes, off a line too, and the
/// file system's.
pub const ROOM: usize = 192 * 1024;

/// Any length of an area from byte `at` on (a multiple of 4).
fn words(piece: &mut [u8], run: u32, area: u32, at: u32) {
    for (i, w) in piece.chunks_mut(4).enumerate() {
        let n = w.len();
        w.copy_from_slice(&word(run, area, at + 4 * i as u32).to_le_bytes()[..n]);
    }
}

/// `rp-group/f000.bin` and on.
fn path(k: usize) -> [u8; 17] {
    let mut p = *b"rp-group/f000.bin";
    for (at, by) in [(10, 100), (11, 10), (12, 1)] {
        p[at] += (k / by % 10) as u8;
    }
    p
}

/// The OS's ordinary way of keeping files, over and over in a folder of the
/// test's own, each volume opened afresh as its callers do.
struct Everyday<'a, D> {
    dev: &'a mut D,
    start: u32,
    data: &'a mut [u8],
    scratch: &'a mut [u8],
    run: u32,
    area: u32,
    fresh: &'a mut dyn FnMut(),
    done: Kept,
}

/// What [`everyday`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// Files written.
    pub writes: u32,
    /// Files read back whole and compared.
    pub looks: u32,
    /// Bytes compared.
    pub bytes: u32,
    /// Free bytes before and after.
    pub free: (u64, u64),
}

/// [`everyday`]'s word for a byte that came back wrong.
pub const WRONG: &str = "a file read back wrong";

type Did<T = ()> = Result<T, &'static str>;

impl<D: rp_hal_api::BlockDevice> Everyday<'_, D> {
    fn vol(&mut self) -> Did<rp_fat::AnyVolume<&mut D>> {
        (self.fresh)();
        rp_fat::AnyVolume::mount(&mut *self.dev, self.start).map_err(|e| e.name())
    }

    /// `len` bytes of the area kept as `path`, from `off` bytes into the
    /// buffer.
    fn keep(&mut self, k: usize, area: u32, off: usize, len: usize) -> Did {
        words(&mut self.data[off..off + len], self.run, area, 0);
        (self.fresh)();
        let mut vol = rp_fat::AnyVolume::mount(&mut *self.dev, self.start).map_err(|e| e.name())?;
        let p = path(k);
        let p = core::str::from_utf8(&p).unwrap_or("");
        vol.put(p, &self.data[off..off + len], self.scratch)
            .map_err(|e| e.name())?;
        self.done.writes += 1;
        Ok(())
    }

    fn new_area(&mut self) -> u32 {
        self.area += 1;
        self.area
    }

    /// The file read back whole, every byte and its length right.
    fn look(&mut self, k: usize, area: u32, len: usize) -> Did {
        (self.fresh)();
        let mut vol = rp_fat::AnyVolume::mount(&mut *self.dev, self.start).map_err(|e| e.name())?;
        let p = path(k);
        let p = core::str::from_utf8(&p).unwrap_or("");
        let mut found = Found::default();
        let run = self.run;
        vol.read_back(p, self.scratch, &mut |b| found.look(b, run, area))
            .map_err(|e| e.name())?;
        self.done.looks += 1;
        self.done.bytes += found.read;
        if found.whole(len as u32) {
            Ok(())
        } else {
            Err(WRONG)
        }
    }

    fn gone(&mut self, k: usize) -> Did {
        let p = path(k);
        let p = core::str::from_utf8(&p).unwrap_or("");
        self.vol()?.remove(p).map_err(|e| e.name())
    }

    fn free(&mut self) -> Did<u64> {
        let (mut all, mut from) = (0, Some(2));
        while let Some(at) = from {
            let (n, next) = self.vol()?.count_free(at, 32_768).map_err(|e| e.name())?;
            (all, from) = (all + n, next);
        }
        Ok(all)
    }

    /// One file made, written over, made longer and cut short, its bytes on
    /// a line and off one.
    fn one(&mut self, k: usize, len: usize) -> Did {
        for off in [0, 1, 4, 32] {
            let area = self.new_area();
            self.keep(k, area, off, len)?;
            self.look(k, area, len)?;
            self.keep(k, area, off, len + MORE)?;
            self.look(k, area, len + MORE)?;
        }
        let cut = (len + MORE) / 2;
        let area = self.area;
        let p = path(k);
        let p = core::str::from_utf8(&p).unwrap_or("");
        self.vol()?.truncate(p, cut as u32).map_err(|e| e.name())?;
        self.look(k, area, cut)
    }

    /// A long file a piece at a time, a small one read between the pieces.
    fn long(&mut self, k: usize, beside: (usize, u32, usize)) -> Did {
        let area = self.new_area();
        let p = path(k);
        let p = core::str::from_utf8(&p).unwrap_or("");
        (self.fresh)();
        let st = rp_fat::AnyVolume::mount(&mut *self.dev, self.start)
            .and_then(|mut v| v.stage(p, LARGE, self.scratch))
            .map_err(|e| e.name())?;
        for at in (0..LARGE).step_by(PIECE) {
            let n = (LARGE - at).min(PIECE);
            let whole = n.next_multiple_of(512);
            self.data[..whole].fill(0);
            words(&mut self.data[..n], self.run, area, at as u32);
            (self.fresh)();
            rp_fat::AnyVolume::mount(&mut *self.dev, self.start)
                .and_then(|mut v| v.stage_write(&st, (at / 512) as u32, &self.data[..whole]))
                .map_err(|e| e.name())?;
            if at % (8 * PIECE) == 0 {
                self.look(beside.0, beside.1, beside.2)?;
            }
        }
        (self.fresh)();
        rp_fat::AnyVolume::mount(&mut *self.dev, self.start)
            .and_then(|mut v| v.commit(p, st, self.scratch))
            .map_err(|e| e.name())?;
        self.done.writes += 1;
        self.look(k, area, LARGE)
    }

    fn all(&mut self) -> Did {
        for (k, len) in LENGTHS.into_iter().enumerate() {
            self.one(k, len)?;
        }
        // the folder filled, every other file removed and made anew
        let first = LENGTHS.len();
        let len = |k: usize, turn: usize| 37 + (k * 97 + turn * 1_301) % 5_000;
        let mut has = [(0u32, 0usize); MANY];
        for (k, h) in has.iter_mut().enumerate() {
            *h = (self.new_area(), len(k, 0));
            self.keep(first + k, h.0, k % 5, h.1)?;
        }
        for k in (0..MANY).step_by(2) {
            self.gone(first + k)?;
        }
        for k in (0..MANY).step_by(2) {
            has[k] = (self.new_area(), len(k, 1));
            self.keep(first + k, has[k].0, k % 3, has[k].1)?;
        }
        self.long(first + MANY, (first, has[0].0, has[0].1))?;
        for (k, h) in has.iter().enumerate() {
            self.look(first + k, h.0, h.1)?;
        }
        for k in 0..=first + MANY {
            self.gone(k)?;
        }
        self.vol()?.remove(FOLDER).map_err(|e| e.name())
    }
}

/// Files kept as the OS keeps them (R1272): made, written over, made longer,
/// cut short, a folder of [`MANY`] of them, a long one; short and odd
/// lengths, from memory on a cache line and off one; every byte read back
/// and compared. All in [`FOLDER`], which must not be there, and gone after
/// it, the free space as it was. `fresh` is called before each step (what
/// the OS keeps of the card forgotten). On an error the files stay.
///
/// # Errors
/// The file system's by name, [`WRONG`], or what else was not as it was.
pub fn everyday<D: rp_hal_api::BlockDevice>(
    dev: &mut D,
    start: u32,
    room: &mut [u8],
    run: u32,
    fresh: &mut dyn FnMut(),
) -> (Kept, Did) {
    let Some((data, scratch)) = room
        .get_mut(..ROOM)
        .and_then(|r| r.split_at_mut_checked(ROOM - PIECE))
    else {
        return (Kept::default(), Err("no room"));
    };
    let mut e = Everyday {
        dev,
        start,
        data,
        scratch,
        run,
        area: 1_024,
        fresh,
        done: Kept::default(),
    };
    let r = (|| {
        match e.vol()?.list(FOLDER, &mut |_, _, _| {}) {
            Err(rp_fat::Error::NotFound) => {}
            Ok(()) => return Err("its folder is already on the card: nothing written"),
            Err(x) => return Err(x.name()),
        }
        e.done.free.0 = e.free()?;
        e.all()?;
        e.done.free.1 = e.free()?;
        if e.done.free.0 == e.done.free.1 {
            Ok(())
        } else {
            Err("the free space is not as it was")
        }
    })();
    (e.done, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A write one sector outside the file, at either end, is refused; so is
    /// one across two runs that don't touch, and one of nothing.
    #[test]
    fn only_the_files_own_sectors_may_be_written() {
        let mut o = Own::default();
        assert!(!o.holds(0, 1), "no file, nothing");
        assert!(o.add(1000, 128) && o.add(2000, 64));
        assert!(o.holds(1000, 128) && o.holds(1000, 1) && o.holds(1127, 1));
        assert!(!o.holds(999, 128) && !o.holds(999, 1), "one before");
        assert!(!o.holds(1001, 128) && !o.holds(1128, 1), "one after");
        assert!(o.holds(2000, 64) && !o.holds(1999, 64) && !o.holds(2001, 64));
        assert!(!o.holds(1064, 1000) && !o.holds(1000, 0));
        assert!(!o.holds(u32::MAX, 2), "past the last sector there is");
    }

    #[test]
    fn whole_erase_blocks_lie_inside_the_file() {
        let mut o = Own::default();
        assert!(o.add(8193, 2 * 8192));
        assert_eq!(o.whole(8192, 1), Some(16384));
        assert_eq!(o.whole(8192, 2), None, "one sector short");
        assert!(o.add(40959, 2 * 8192 + 1));
        assert_eq!(o.whole(8192, 2), Some(40960));
    }

    use rp_hal_api::BlockError;

    struct Ram(Vec<u8>);
    impl rp_hal_api::BlockDevice for Ram {
        fn read_blocks(&mut self, lba: u32, b: &mut [u8]) -> Result<(), BlockError> {
            let at = lba as usize * 512;
            b.copy_from_slice(&self.0[at..at + b.len()]);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, b: &[u8]) -> Result<(), BlockError> {
            let at = lba as usize * 512;
            self.0[at..at + b.len()].copy_from_slice(b);
            Ok(())
        }
    }

    fn card() -> (Ram, u32) {
        let ram = Ram(rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 131_072,
            sectors_per_cluster: 8,
            files: &[rp_fat::format::Entry {
                name: "A.BIN",
                data: &[7; 300_000],
            }],
            blocked_clusters: &[],
            ballast: 0,
        }));
        let start = u32::from_le_bytes(ram.0[454..458].try_into().unwrap());
        (ram, start)
    }

    /// The ordinary files on a card in memory: all right, all gone, the FAT
    /// sound and the file beside them whole.
    #[test]
    fn the_everyday_files_leave_the_card_as_it_was() {
        let (mut ram, start) = card();
        let mut room = vec![0; ROOM];
        let mut steps = 0;
        let (k, r) = everyday(&mut ram, start, &mut room, 9, &mut || steps += 1);
        assert_eq!(r, Ok(()), "{k:?}");
        assert!(
            k.writes > 180 && k.bytes > 4_500_000 && steps > 300,
            "{k:?}"
        );
        let mut vol = rp_fat::Volume::mount(&mut ram, start).unwrap();
        let health = vol.check(&mut vec![0; 64 * 1024], &mut room).unwrap();
        assert!(health.clean(), "{health:?}");
        let f = vol.find("A.BIN").unwrap();
        let mut n = 0;
        vol.read_file(&f, &mut room, |p| {
            assert!(p.iter().all(|&b| b == 7));
            n += p.len();
        })
        .unwrap();
        assert_eq!(n, 300_000);
        // (a folder of that name there already: not touched)
        let mut v = rp_fat::AnyVolume::mount(&mut ram, start).unwrap();
        v.put("rp-group/his.txt", b"his", &mut room).unwrap();
        let (k, r) = everyday(&mut ram, start, &mut room, 9, &mut || {});
        assert!(k.writes == 0 && r.is_err());
    }

    /// One bit of one write changed on its way: seen, whichever it is.
    #[test]
    fn an_everyday_file_gone_wrong_is_seen() {
        struct Bad(Ram, u32);
        impl rp_hal_api::BlockDevice for Bad {
            fn read_blocks(&mut self, lba: u32, b: &mut [u8]) -> Result<(), BlockError> {
                self.0.read_blocks(lba, b)
            }
            fn write_blocks(&mut self, lba: u32, b: &[u8]) -> Result<(), BlockError> {
                self.0.write_blocks(lba, b)?;
                // (a long run's: the files' own bytes)
                if b.len() > 4_096 {
                    self.1 = self.1.wrapping_sub(1);
                    if self.1 == 0 {
                        self.0.0[lba as usize * 512 + 4_100] ^= 1;
                    }
                }
                Ok(())
            }
        }
        for nth in [1, 9, 20] {
            let (ram, start) = card();
            let mut bad = Bad(ram, nth);
            let r = everyday(&mut bad, start, &mut vec![0; ROOM], 9, &mut || {});
            assert_eq!(r.1, Err(WRONG), "write {nth}");
        }
    }

    /// Every sector of the test's file written over: the files around it are
    /// as they were, and it goes again.
    #[test]
    fn the_files_around_it_are_untouched() {
        const PATH: &str = "rp-group-r.tmp";
        let theirs: Vec<Vec<u8>> = (1..4u8).map(|k| vec![k; 300_000]).collect();
        let names = ["A.BIN", "B.BIN", "C.BIN"];
        let files: Vec<_> = names
            .iter()
            .zip(&theirs)
            .map(|(name, data)| rp_fat::format::Entry { name, data })
            .collect();
        let mut ram = Ram(rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 131_072,
            sectors_per_cluster: 8,
            files: &files,
            blocked_clusters: &[],
            ballast: 0,
        }));
        let start = u32::from_le_bytes(ram.0[454..458].try_into().unwrap());
        let mut work = vec![0; 64 * 1024];
        let o = own(&mut ram, start, PATH, 12 << 20, &mut work).unwrap();
        assert!(o.whole(8192, 2).is_some(), "{o:?}");
        for &(first, n) in o.runs() {
            let at = first as usize * 512;
            ram.0[at..at + n as usize * 512].fill(0xEE);
        }
        let mut vol = rp_fat::AnyVolume::mount(&mut ram, start).unwrap();
        for (name, data) in names.iter().zip(&theirs) {
            let mut got = Vec::new();
            vol.read_back(name, &mut work, &mut |p| got.extend_from_slice(p))
                .unwrap();
            assert!(got[..data.len()] == data[..], "{name}");
        }
        vol.remove(PATH).unwrap();
        assert!(vol.runs(PATH, &mut |_, _| true).is_err());
    }

    const LEN: usize = 256 * 1024;

    fn area(run: u32, area: u32) -> Vec<u8> {
        let mut v = vec![0; LEN];
        for (i, p) in v.chunks_mut(64 * 1024).enumerate() {
            fill(p, run, area, (i * 64 * 1024) as u32);
        }
        v
    }

    fn found(got: &[u8]) -> Found {
        let mut f = Found::default();
        // (read back in other pieces than it was written in)
        for p in got.chunks(4096) {
            f.look(p, 7, 3);
        }
        f
    }

    #[test]
    fn what_was_written_is_right() {
        let f = found(&area(7, 3));
        assert!(f.whole(LEN as u32), "{f:?}");
    }

    /// Every way a write goes wrong that the old check could not see.
    #[test]
    fn a_wrong_write_is_seen() {
        let good = area(7, 3);
        let sector = |v: &[u8], n: usize| v[n * 512..(n + 1) * 512].to_vec();
        // two sectors changed about
        let mut v = good.clone();
        let (a, b) = (sector(&v, 5), sector(&v, 9));
        v[5 * 512..6 * 512].copy_from_slice(&b);
        v[9 * 512..10 * 512].copy_from_slice(&a);
        let f = found(&v);
        assert!(f.wrong > 900 && f.first / 512 == 5, "{f:?}");
        // one written over the next
        let mut v = good.clone();
        let a = sector(&v, 100);
        v[101 * 512..102 * 512].copy_from_slice(&a);
        assert_eq!(found(&v).first / 512, 101);
        // never written: the run before's, and another area's
        for old in [area(6, 3), area(7, 2)] {
            let mut v = good.clone();
            v[300 * 512..301 * 512].copy_from_slice(&old[300 * 512..301 * 512]);
            let f = found(&v);
            assert!(f.wrong > 400 || old == area(6, 3), "{f:?}");
            assert_eq!(f.first / 512, 300);
        }
        // one bit
        let mut v = good.clone();
        v[LEN - 1] ^= 0x10;
        assert_eq!(
            found(&v),
            Found {
                read: LEN as u32,
                wrong: 1,
                first: LEN as u32 - 1
            }
        );
        // the end missing
        assert!(!found(&good[..LEN - 512]).whole(LEN as u32));
    }

    #[test]
    fn no_word_is_there_twice() {
        let mut all: Vec<u32> = (0..3u32)
            .flat_map(|a| (0..1u32 << 18).map(move |i| word(7, a, 4 * i)))
            .collect();
        all.sort_unstable();
        assert!(all.windows(2).all(|w| w[0] != w[1]));
    }
}
