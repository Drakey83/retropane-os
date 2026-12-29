//! What an old program saved, put in its folder (ADR-0043 rule 8, the
//! pick of 2026-12-25: a space set aside).
//!
//! The space is one file on the card, [`PATH`], one run of blocks. Its first
//! unit is the shell's own and never the program's: whose saves are in there.
//! The kernel lets the program write in the rest, and nowhere else
//! ([`rp_kernel_gamemode::space`]). After the program, or at the next start
//! if the device went off, [`finish`] puts each file in place by
//! copy-then-swap (ADR-0013 rule 2).
//!
//! Rule 0. The usual way is a journal with a mark for each step done. Here
//! every step can be done again and come out the same (a file is made of the
//! space's pages and of itself, never of another file), so there is one mark:
//! done. Cut the power anywhere and doing it all again is right.
//!
//! What the table says is the program's word, so hostile: names stay in its
//! folder, a file grows by no more than the space holds, and an entry that
//! can't be put in place is counted and left, never a reason to stop.

use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;
use rp_kernel_gamemode::space::{Entry, TABLE_WORDS, TABLES, Table, UNIT, What, Writer};

/// The space.
pub const PATH: &str = "RPSYS/OLDSAVE.SPC";
/// Its size. Claude's call: the saves of the games in the ranking are tens
/// to hundreds of KiB each.
pub const MIB: u32 = 8;
const SECTOR: usize = 512;
/// Blocks a unit.
const EACH: u32 = UNIT / SECTOR as u32;

const MAGIC: [u8; 4] = *b"RPOS";
/// The folder's longest path.
const LONGEST: usize = 260;

/// Where the space lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    lba: u32,
    blocks: u32,
}

impl Space {
    /// The program's part: its first block on the card, and its units.
    #[must_use]
    pub fn program(&self) -> (u32, u32) {
        (self.lba + EACH, self.blocks / EACH - 1)
    }
}

/// What [`finish`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// Files put in place, folders made, files taken away.
    pub placed: usize,
    /// Entries that couldn't be.
    pub refused: usize,
}

/// The space on the card, if it was ever made.
///
/// # Errors
/// The card isn't readable.
pub fn find<D: BlockDevice>(vol: &mut AnyVolume<D>) -> Result<Option<Space>, Error> {
    match vol.extent(PATH) {
        Ok(r) if r.sectors / EACH > TABLES + 1 => Ok(Some(Space {
            lba: r.lba,
            blocks: r.sectors,
        })),
        Ok(_) | Err(Error::NotFound | Error::Fragmented) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The space, made of zeros if it isn't there (once a card: zeros, since the
/// program may read it all, and what was on the card before isn't its).
///
/// # Errors
/// The card's, or it has no run of free clusters that long.
pub fn open<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    bytes: u32,
    scratch: &mut [u8],
) -> Result<Space, Error> {
    if let Some(s) = find(vol)? {
        return Ok(s);
    }
    let r = vol.reserve(PATH, bytes as usize, scratch)?;
    Ok(Space {
        lba: r.lba,
        blocks: r.sectors,
    })
}

/// The shell's own block: the folder whose saves are waiting, empty: none.
#[inline(never)]
fn write_own<D: BlockDevice>(vol: &mut AnyVolume<D>, s: &Space, folder: &str) -> Result<(), Error> {
    let mut b = [0; SECTOR];
    let to = b.get_mut(8..8 + folder.len()).ok_or(Error::BadName)?;
    if folder.len() > LONGEST {
        return Err(Error::BadName);
    }
    to.copy_from_slice(folder.as_bytes());
    b[..4].copy_from_slice(&MAGIC);
    b[4..6].copy_from_slice(&(folder.len() as u16).to_le_bytes());
    vol.device_mut().write_blocks(s.lba, &b)?;
    Ok(())
}

/// The folder whose saves wait, in the shell's own block.
fn waits(own: &[u8; SECTOR]) -> Option<&str> {
    let len = usize::from(u16::from_le_bytes([own[4], own[5]]));
    let folder = own.get(8..8 + len).filter(|_| len <= LONGEST)?;
    let folder = core::str::from_utf8(folder).ok()?;
    (own[..4] == MAGIC && !folder.is_empty()).then_some(folder)
}

/// Whether anything waits for [`finish`]: one look-up on a volume already
/// open, and one block more on a card that has the space. Nothing written.
///
/// # Errors
/// The card isn't readable.
pub fn waiting<D: BlockDevice>(vol: &mut AnyVolume<D>) -> Result<bool, Error> {
    let Some(s) = find(vol)? else {
        return Ok(false);
    };
    let mut own = [0; SECTOR];
    vol.device_mut().read_blocks(s.lba, &mut own)?;
    Ok(waits(&own).is_some())
}

/// Ready for the program in `folder`: nothing saved yet. Only with nothing
/// waiting ([`finish`] first).
///
/// # Errors
/// The card's.
pub fn begin<D: BlockDevice>(vol: &mut AnyVolume<D>, s: &Space, folder: &str) -> Result<(), Error> {
    let mut words = [0; SECTOR / 4];
    let none = |w: &mut [u32]| Writer::new(w).map(|t| t.done(1));
    none(&mut words).ok_or(Error::Corrupt)?;
    let mut b = [0; SECTOR];
    for (to, w) in b.chunks_mut(4).zip(words) {
        to.copy_from_slice(&w.to_le_bytes());
    }
    // The other table first: what the program before left in it is no
    // table any more.
    let second = s.lba + EACH * (1 + TABLES / 2);
    vol.device_mut().write_blocks(second, &[0; SECTOR])?;
    vol.device_mut().write_blocks(s.lba + EACH, &b)?;
    write_own(vol, s, folder)
}

/// Puts what is waiting in place, if anything is. `tables` is
/// [`TABLE_WORDS`] twice; `scratch` two halves, each whole units. After an
/// error it is all still waiting.
///
/// # Errors
/// The card's, or it has no room.
#[inline(never)]
pub fn finish<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    s: &Space,
    tables: &mut [u32],
    scratch: &mut [u8],
) -> Result<Option<Done>, Error> {
    let mut own = [0; SECTOR];
    vol.device_mut().read_blocks(s.lba, &mut own)?;
    let Some(folder) = waits(&own) else {
        return Ok(None);
    };
    let half = scratch.len() / 2 / UNIT as usize * UNIT as usize;
    let (Some((a, b)), true) = (tables.split_at_mut_checked(TABLE_WORDS), half > 0) else {
        return Err(Error::NoRoom);
    };
    let (first, units) = s.program();
    let (scratch, chunk) = scratch.split_at_mut(half);
    for (k, t) in [&mut *a, &mut *b].into_iter().enumerate() {
        let mut lba = first + k as u32 * EACH * (TABLES / 2);
        for part in t.chunks_mut(UNIT as usize / 4) {
            let bytes = &mut scratch[..4 * part.len()];
            vol.device_mut().read_blocks(lba, bytes)?;
            for (w, four) in part.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *w = u32::from_le_bytes(*four);
            }
            lba += EACH;
        }
    }
    let mut done = Done::default();
    // (none that is whole: the program wrote over them, and saved nothing)
    if let Some(t) = Table::latest(a, b, units) {
        for e in t.entries() {
            let mut path = [0; 2 * LONGEST + 1];
            let r = match joined(&mut path, folder, e.name()) {
                Some(p) => entry(vol, first, units, p, &e, scratch, &mut chunk[..half]),
                None => Err(Error::BadName),
            };
            match r {
                Ok(()) => done.placed += 1,
                Err(e @ (Error::Device(_) | Error::NoRoom | Error::Fragmented)) => return Err(e),
                Err(_) => done.refused += 1,
            }
        }
    }
    write_own(vol, s, "")?;
    Ok(Some(done))
}

fn joined<'a>(to: &'a mut [u8], folder: &str, name: &str) -> Option<&'a str> {
    let n = folder.len() + 1 + name.len();
    let to = to.get_mut(..n)?;
    to[..folder.len()].copy_from_slice(folder.as_bytes());
    to[folder.len()] = b'/';
    to[folder.len() + 1..].copy_from_slice(name.as_bytes());
    core::str::from_utf8(to).ok()
}

/// One entry at `path`; the same however often it is done.
#[inline(never)]
fn entry<D: BlockDevice>(
    vol: &mut AnyVolume<D>,
    first: u32,
    units: u32,
    path: &str,
    e: &Entry<'_>,
    scratch: &mut [u8],
    chunk: &mut [u8],
) -> Result<(), Error> {
    let (size, kept) = match e.what {
        What::Folder => {
            return match vol.mkdir(path, scratch) {
                Err(Error::Exists) => Ok(()),
                r => r,
            };
        }
        What::Gone => {
            return match vol.remove(path) {
                Err(Error::NotFound) => Ok(()),
                r => r,
            };
        }
        What::File { size: 0, .. } => return vol.put(path, &[], scratch).map(|_| ()),
        What::File { size, kept } => (size, kept),
    };
    // It keeps no more than is there, and grows by no more than the space.
    if kept > 0 && vol.runs(path, &mut |_, _| true)? < u64::from(kept) || size - kept > units * UNIT
    {
        return Err(Error::Corrupt);
    }
    let staged = vol.stage(path, size as usize, scratch)?;
    let mut at = 0;
    while at < size {
        let n = (size - at).min(chunk.len() as u32);
        let whole = n.next_multiple_of(SECTOR as u32) as usize;
        chunk.fill(0);
        if at < kept {
            let mut to = 0;
            let end = u64::from(kept - at).min(u64::from(n));
            vol.read_range(path, u64::from(at), end, scratch, &mut |b| {
                if let Some(d) = chunk.get_mut(to..to + b.len()) {
                    d.copy_from_slice(b);
                }
                to += b.len();
            })?;
        }
        let page = at / UNIT;
        let pages = chunk.len() as u32 / UNIT;
        for r in e.runs() {
            let from = r.page.max(page);
            let to = (r.page + r.n).min(page + pages);
            if from < to {
                let lba = first + (r.unit + from - r.page) * EACH;
                let into = ((from - page) * UNIT) as usize;
                let len = ((to - from) * UNIT) as usize;
                vol.device_mut()
                    .read_blocks(lba, &mut chunk[into..into + len])?;
            }
        }
        // (past the file's end, nothing of what the program's page holds)
        chunk[n as usize..].fill(0);
        vol.stage_write(&staged, at / SECTOR as u32, &chunk[..whole])?;
        at += n;
    }
    vol.commit(path, staged, scratch).map(|_| ())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use rp_hal_api::BlockError;
    use rp_kernel_gamemode::space::Run;
    use std::{vec, vec::Vec};

    /// A card that stops taking writes after so many: the battery out.
    #[derive(Clone)]
    struct Card {
        all: Vec<u8>,
        left: usize,
        read: usize,
    }

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let o = lba as usize * SECTOR;
            let src = self.all.get(o..o + buf.len());
            buf.copy_from_slice(src.ok_or(BlockError::OutOfRange)?);
            self.read += buf.len() / SECTOR;
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            // (a command cut inside: its first blocks written)
            for (k, b) in buf.chunks(SECTOR).enumerate() {
                self.left = self.left.checked_sub(1).ok_or(BlockError::OutOfRange)?;
                let o = (lba as usize + k) * SECTOR;
                self.all[o..o + SECTOR].copy_from_slice(b);
            }
            Ok(())
        }
    }

    const FOLDER: &str = "Games/My game";
    const SPACE: u32 = 40 * UNIT;

    fn page(tag: u8) -> Vec<u8> {
        (0..UNIT).map(|i| tag ^ (i % 251) as u8).collect()
    }

    fn mounted(c: Card) -> AnyVolume<Card> {
        let start = u32::from_le_bytes(c.all[454..458].try_into().unwrap());
        AnyVolume::mount(c, start).unwrap()
    }

    fn read(vol: &mut AnyVolume<Card>, path: &str) -> Option<Vec<u8>> {
        let mut got = vec![];
        vol.read_range(path, 0, u64::MAX, &mut [0; 4096], &mut |b| {
            got.extend_from_slice(b);
        })
        .ok()?;
        Some(got)
    }

    fn go(vol: &mut AnyVolume<Card>, s: &Space) -> Result<Option<Done>, Error> {
        finish(vol, s, &mut vec![0; 2 * TABLE_WORDS], &mut vec![0; 16384])
    }

    /// A card with a game's folder, the space made and begun.
    fn begun() -> (AnyVolume<Card>, Space) {
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 4 * 2048,
            sectors_per_cluster: 2,
            files: &[],
            blocked_clusters: &[],
            ballast: 0,
        });
        let mut vol = mounted(Card {
            all: img,
            left: usize::MAX,
            read: 0,
        });
        let sc = &mut [0; 4096];
        let old: Vec<u8> = [page(1), page(2), page(3)].concat();
        vol.put("Games/My game/slot.sav", &old[..9000], sc).unwrap();
        vol.put("Games/My game/old.tmp", b"gone", sc).unwrap();
        vol.put("Games/other.txt", b"not its", sc).unwrap();
        let s = open(&mut vol, SPACE, sc).unwrap();
        assert_eq!(open(&mut vol, SPACE, sc).unwrap(), s, "made once");
        assert_eq!(go(&mut vol, &s), Ok(None), "nothing waits");
        begin(&mut vol, &s, FOLDER).unwrap();
        (vol, s)
    }

    /// As the program does: pages to their units, then the second table.
    fn save(vol: &mut AnyVolume<Card>, s: &Space, turn: u32, f: impl FnOnce(&mut Writer<'_>)) {
        let first = s.program().0;
        for u in TABLES..20 {
            let lba = first + u * EACH;
            vol.device_mut().write_blocks(lba, &page(u as u8)).unwrap();
        }
        let mut w = vec![0; TABLE_WORDS];
        let mut t = Writer::new(&mut w).unwrap();
        f(&mut t);
        t.done(turn);
        let b: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
        let lba = first + EACH * (TABLES / 2);
        vol.device_mut().write_blocks(lba, &b).unwrap();
    }

    fn run(page: u32, unit: u32, n: u32) -> Run {
        Run { page, unit, n }
    }

    /// One page of the save changed, a new file of five pages in a new
    /// folder, a file gone.
    fn usual(t: &mut Writer<'_>) {
        let slot = What::File {
            size: 9500,
            kept: 9000,
        };
        assert!(t.add("slot.sav", slot, [run(1, TABLES, 1)].into_iter()));
        assert!(t.add("more", What::Folder, [].into_iter()));
        let new = What::File {
            size: 5 * UNIT - 3,
            kept: 0,
        };
        let runs = [run(0, TABLES + 1, 2), run(3, TABLES + 5, 2)];
        assert!(t.add("more/new.sav", new, runs.into_iter()));
        assert!(t.add("old.tmp", What::Gone, [].into_iter()));
        let empty = What::File { size: 0, kept: 0 };
        assert!(t.add("empty", empty, [].into_iter()));
    }

    fn right(vol: &mut AnyVolume<Card>) {
        let u = |k: u32| page((TABLES + k) as u8);
        let mut slot = [page(1), u(0), page(3)].concat();
        slot.truncate(9000);
        slot.resize(9500, 0);
        assert!(read(vol, "Games/My game/slot.sav").unwrap() == slot);
        let mut new = [u(1), u(2), vec![0; 4096], u(5), u(6)].concat();
        new.truncate(5 * 4096 - 3);
        assert!(read(vol, "Games/My game/more/new.sav").unwrap() == new);
        assert_eq!(read(vol, "Games/My game/empty").unwrap(), []);
        assert!(read(vol, "Games/My game/old.tmp").is_none());
        assert_eq!(read(vol, "Games/other.txt").unwrap(), b"not its");
    }

    #[test]
    fn what_was_saved_is_put_in_place_once() {
        let (mut vol, s) = begun();
        save(&mut vol, &s, 2, usual);
        let done = Done {
            placed: 5,
            refused: 0,
        };
        assert_eq!(go(&mut vol, &s), Ok(Some(done)));
        right(&mut vol);
        assert_eq!(go(&mut vol, &s), Ok(None), "nothing waits any more");
        // The next program starts with nothing saved.
        begin(&mut vol, &s, "Games/Other game").unwrap();
        assert_eq!(go(&mut vol, &s), Ok(Some(Done::default())));
        right(&mut vol);
    }

    /// Every start and every game's end asks (load once, the rule): so it
    /// is a look-up, and never a write.
    #[test]
    fn asking_whether_saves_wait_is_a_look_up() {
        let asked = |vol: &mut AnyVolume<Card>| {
            vol.device_mut().left = 0;
            let before = vol.device_mut().read;
            let waits = waiting(vol).unwrap();
            vol.device_mut().left = usize::MAX;
            (waits, vol.device_mut().read - before)
        };
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 4 * 2048,
            sectors_per_cluster: 2,
            files: &[],
            blocked_clusters: &[],
            ballast: 0,
        });
        let mut vol = mounted(Card {
            all: img,
            left: usize::MAX,
            read: 0,
        });
        // no folder of ours; the folder, and no space in it
        let (waits, none) = asked(&mut vol);
        assert!(!waits && none <= 4, "{none} blocks read");
        vol.put("RPSYS/OTHER", b"x", &mut [0; 4096]).unwrap();
        let (waits, none) = asked(&mut vol);
        assert!(!waits && none <= 8, "{none} blocks read");
        let (mut vol, s) = begun();
        assert!(asked(&mut vol).0);
        assert!(go(&mut vol, &s).unwrap().is_some());
        assert!(!asked(&mut vol).0);
    }

    /// The battery out at every single block written: the old save or the
    /// new one is there whole meanwhile, and the next start puts all right.
    #[test]
    fn the_power_cut_at_any_write_loses_nothing() {
        let (mut vol, s) = begun();
        save(&mut vol, &s, 2, usual);
        let old = read(&mut vol, "Games/My game/slot.sav").unwrap();
        let before = vol.into_inner();
        let mut cut = 0;
        loop {
            let mut c = before.clone();
            c.left = cut;
            let mut vol = mounted(c);
            let whole = go(&mut vol, &s).is_ok();
            let mut c = vol.into_inner();
            c.left = usize::MAX;
            let mut vol = mounted(c);
            let slot = read(&mut vol, "Games/My game/slot.sav").unwrap();
            assert!(slot == old || slot.len() == 9500, "cut at {cut}");
            assert!(go(&mut vol, &s).is_ok(), "cut at {cut}");
            right(&mut vol);
            if whole {
                break;
            }
            cut += 1;
        }
        assert!(cut > 60, "{cut} writes");
    }

    #[test]
    fn what_can_not_be_is_refused_and_the_rest_is_placed() {
        let (mut vol, s) = begun();
        save(&mut vol, &s, 2, |t| {
            // keeps more than is there; keeps some of nothing; grows by more
            // than the space; a file where a folder is
            let file = |size, kept| What::File { size, kept };
            assert!(t.add("slot.sav", file(9001, 9001), [].into_iter()));
            assert!(t.add("none", file(9, 9), [].into_iter()));
            assert!(t.add("vast", file(1 << 30, 0), [].into_iter()));
            assert!(t.add("old.tmp/x", file(5, 0), [].into_iter()));
            assert!(t.add("good", file(5, 0), [run(0, TABLES, 1)].into_iter()));
        });
        let done = go(&mut vol, &s).unwrap().unwrap();
        assert_eq!((done.placed, done.refused), (1, 4));
        assert_eq!(
            read(&mut vol, "Games/My game/slot.sav").unwrap().len(),
            9000
        );
        assert_eq!(
            read(&mut vol, "Games/My game/good").unwrap(),
            page(TABLES as u8)[..5]
        );
    }

    #[test]
    fn a_full_card_keeps_it_waiting() {
        let (mut vol, s) = begun();
        save(&mut vol, &s, 2, usual);
        // all the room taken, then given back
        let mut n = 3 << 20;
        while n >= 1024 {
            let name = std::format!("fill{n}");
            if vol.put(&name, &vec![1; n], &mut [0; 4096]).is_err() {
                n /= 2;
                continue;
            }
            n /= 2;
        }
        assert!(go(&mut vol, &s).is_err());
        for k in 0..22 {
            let _ = vol.remove(&std::format!("fill{}", (3 << 20) >> k));
        }
        assert!(go(&mut vol, &s).unwrap().is_some());
        right(&mut vol);
    }
}
