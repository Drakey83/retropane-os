//! Covers decoded once, ever (R1067, the owner, 2026-12-24: "it should need
//! to load once and then never need to be loaded agin", "fetching all t hat
//! also wastes cumpute for no reason").
//!
//! Each program that shows a cover (the Music app, Today's Music card) found
//! it on the card, read its JPEG and decoded it for itself, at every start
//! and every size: song 6's five times in one run (today-0270), 14 to 18 ms
//! of the CPU each. Here the finished picture, as the screen takes it
//! (16 bits a pixel, dithered), is kept in one file on the install's card
//! the first time it is made, and every later showing is one read.
//!
//! Rule 0. Windows Media Player keeps small JPEGs beside the songs (decoded
//! again each time) and an iPod's `.ithmb` files are finished pictures, but
//! made by a PC and named by a database that a moved song breaks. Ours are
//! made on the X51v the first time they are shown and found by what the
//! cover *is* (its length and two pieces of its bytes, hashed), so one
//! picture serves every song and program that shows it, a song moved or
//! renamed on a PC keeps it, and a cover changed is a new one. The list of
//! what is kept is 2 KB a size, read with the picture: nothing held in RAM.
//!
//! The file is one run of blocks: a sector that says it is ours, the four
//! sizes' lists, then each size's pictures in slots of its own length. A
//! picture is written before its list names it, and a slot reused is taken
//! off the list first, so power lost at any point leaves no half picture.

use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;

/// The file, beside the system's other working files.
pub const PATH: &str = "RPSYS/COVERS.RPC";
/// The sides kept: Now Playing's sleeve, Albums' covers, the Music card's
/// and Songs' (`rp_app::kit`'s `MUSIC_*`).
pub const SIDES: [u16; 4] = [176, 128, 98, 88];
/// Pictures kept at each size (the library lists 250 songs at most).
const SLOTS: usize = 256;
const MAGIC: [u8; 16] = *b"RetroPane covers";
/// Bumped when a kept picture's pixels would differ (the dither, the
/// decoder): the old ones are then made again.
const VERSION: u8 = 1;
/// The first list's sector, and a list's sectors.
const LISTS: u32 = 8;
const LIST: u32 = (SLOTS * 8 / 512) as u32;
/// The first picture's sector.
const PICTURES: u32 = LISTS + LIST * SIDES.len() as u32;

const fn sectors(side: u16) -> u32 {
    (side as u32 * side as u32 * 2).div_ceil(512)
}

/// Where size `k`'s pictures begin.
const fn begins(k: usize) -> u32 {
    let (mut at, mut i) = (PICTURES, 0);
    while i < k {
        at += sectors(SIDES[i]) * SLOTS as u32;
        i += 1;
    }
    at
}

/// The file's sectors.
pub const BLOCKS: u32 = begins(SIDES.len());

/// A picture's bytes at `side`.
#[must_use]
pub const fn bytes(side: u16) -> usize {
    side as usize * side as usize * 2
}

fn size_of(side: u16) -> Option<usize> {
    SIDES.iter().position(|&s| s == side)
}

/// FNV-1a, 64 bits, from `h`.
fn hash(h: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(h, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

/// 0 means an empty slot: never a key.
const fn never_empty(h: u64) -> u64 {
    if h == 0 { 1 } else { h }
}

const SEED: u64 = 0xCBF2_9CE4_8422_2325;

/// A cover's bytes from an offset, its length first.
pub type Piece<'a> = dyn FnMut(u32, &mut [u8]) -> Result<usize, &'static str> + 'a;

/// A cover's key from its own bytes: its length, its first 508 and the 508
/// from its middle (two covers with the same tables and length differ in
/// their pixels). `piece` reads as `cardfiles::cover_piece` does: the whole
/// length in four bytes, then the bytes from an offset.
///
/// # Errors
/// As `piece`.
#[optimize(size)]
pub fn key_of(piece: &mut Piece<'_>) -> Result<u64, &'static str> {
    let mut b = [0u8; 512];
    let n = piece(0, &mut b)?;
    let whole = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    if n <= 4 || whole == 0 {
        return Err("no cover");
    }
    let h = hash(SEED, &b[..n]);
    let n = piece(whole / 2, &mut b)?;
    Ok(never_empty(hash(h, &b[..n])))
}

/// The key of a cover known by a name (a radio song's title, a station's
/// logo), apart from the covers known by their bytes.
#[must_use]
pub fn key_named(name: &[u8]) -> u64 {
    never_empty(hash(hash(SEED, b"named:"), name))
}

fn head() -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..16].copy_from_slice(&MAGIC);
    h[16] = VERSION;
    h
}

/// The file's first sector if the card has it, ours and whole (nothing is
/// written: a card never shown a cover has none).
pub fn find<D: BlockDevice>(card: &mut D, start: u32) -> Option<u32> {
    find_run(card, start, (PATH, BLOCKS), &head())
}

/// Whether this card has the kept covers' file at `lba`.
fn ours<D: BlockDevice>(card: &mut D, lba: u32) -> bool {
    is_ours(card, lba, &head())
}

/// [`find`], or the file made.
fn open<D: BlockDevice>(card: &mut D, start: u32, scratch: &mut [u8]) -> Result<u32, &'static str> {
    make_run(
        card,
        start,
        (PATH, BLOCKS),
        &head(),
        LISTS..PICTURES,
        scratch,
    )
}

/// The first sector of the kept file at `file` (its path and sectors) if
/// the card has it whole and its first sector is `head`.
#[optimize(size)]
#[inline(never)]
pub(crate) fn find_run<D: BlockDevice>(
    card: &mut D,
    start: u32,
    file: (&str, u32),
    head: &[u8; 512],
) -> Option<u32> {
    let run = AnyVolume::mount(&mut *card, start)
        .ok()?
        .extent(file.0)
        .ok()
        .filter(|r| r.sectors >= file.1)?;
    is_ours(card, run.lba, head).then_some(run.lba)
}

#[optimize(size)]
#[inline(never)]
fn is_ours<D: BlockDevice>(card: &mut D, lba: u32, head: &[u8; 512]) -> bool {
    let mut h = [0u8; 512];
    card.read_blocks(lba, &mut h).is_ok() && h == *head
}

/// [`make_run`] with the card's own scratch.
pub(crate) fn kept_run<D: BlockDevice>(
    card: &mut D,
    start: u32,
    file: (&str, u32),
    head: &[u8; 512],
    lists: core::ops::Range<u32>,
) -> Result<u32, &'static str> {
    crate::cardread::with(|scratch| make_run(card, start, file, head, lists, scratch))
}

/// [`find_run`], or the file made: its clusters linked in one run with
/// nothing written into them, its `lists` emptied, and last the sector that
/// says so.
///
/// # Errors
/// The card not writable, or no run of free clusters that long (what it
/// would keep is then made each time, as before).
#[optimize(size)]
#[inline(never)]
fn make_run<D: BlockDevice>(
    card: &mut D,
    start: u32,
    (path, blocks): (&str, u32),
    head: &[u8; 512],
    lists: core::ops::Range<u32>,
    scratch: &mut [u8],
) -> Result<u32, &'static str> {
    if let Some(lba) = find_run(card, start, (path, blocks), head) {
        return Ok(lba);
    }
    let said = |e| match e {
        Error::Fragmented | Error::NoRoom => "no room on the card for the kept pictures",
        _ => "the card not writable",
    };
    let lba = {
        let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
        match vol.extent(path) {
            Ok(r) if r.sectors >= blocks => r.lba,
            _ => {
                let st = vol
                    .stage(path, blocks as usize * 512, scratch)
                    .map_err(said)?;
                let lba = st.lba;
                vol.commit(path, st, scratch).map_err(said)?;
                lba
            }
        }
    };
    for k in lists {
        card.write_blocks(lba + k, &[0u8; 512])
            .map_err(|_| "the card not writable")?;
    }
    card.write_blocks(lba, head)
        .map_err(|_| "the card not writable")?;
    Ok(lba)
}

/// Where `key` is in size `k`'s list, and where a new one goes: the first
/// empty slot, else one the key itself picks (whether that slot is in use).
fn look<D: BlockDevice>(
    card: &mut D,
    lba: u32,
    k: usize,
    key: u64,
) -> Result<(Option<usize>, usize, bool), &'static str> {
    let mut empty = None;
    let mut b = [0u8; 512];
    for s in 0..LIST {
        card.read_blocks(lba + LISTS + LIST * k as u32 + s, &mut b)
            .map_err(|_| "the card not readable")?;
        for (i, e) in b.as_chunks::<8>().0.iter().enumerate() {
            let at = s as usize * 64 + i;
            match u64::from_le_bytes(*e) {
                0 if empty.is_none() => empty = Some(at),
                e if e == key => return Ok((Some(at), at, true)),
                _ => {}
            }
        }
    }
    let at = empty.unwrap_or((key >> 32) as usize % SLOTS);
    Ok((None, at, empty.is_none()))
}

/// Slot `at` of size `k`'s list set to `key` (0: empty).
fn mark<D: BlockDevice>(
    card: &mut D,
    lba: u32,
    k: usize,
    at: usize,
    key: u64,
) -> Result<(), &'static str> {
    let block = lba + LISTS + LIST * k as u32 + at as u32 / 64;
    let mut b = [0u8; 512];
    card.read_blocks(block, &mut b)
        .map_err(|_| "the card not readable")?;
    b[at % 64 * 8..][..8].copy_from_slice(&key.to_le_bytes());
    card.write_blocks(block, &b)
        .map_err(|_| "the card not writable")
}

/// The picture kept for `key` at `side`, read into `out` from the file at
/// `lba` ([`find`]): its bytes.
///
/// # Errors
/// None kept, or the card not readable.
#[optimize(size)]
#[inline(never)]
pub fn get<D: BlockDevice>(
    card: &mut D,
    lba: u32,
    side: u16,
    key: u64,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    let k = size_of(side).ok_or("not a size kept")?;
    let (Some(at), ..) = look(card, lba, k, key)? else {
        return Err("not kept yet");
    };
    let n = sectors(side);
    let out = out.get_mut(..n as usize * 512).ok_or("no room")?;
    card.read_blocks(lba + begins(k) + n * at as u32, out)
        .map_err(|_| "the card not readable")?;
    Ok(bytes(side))
}

/// A key as an app names it: 16 hex digits.
#[must_use]
pub fn key_from(hex: &[u8]) -> Option<u64> {
    let hex = core::str::from_utf8(hex).ok().filter(|h| h.len() == 16)?;
    u64::from_str_radix(hex, 16).ok().filter(|&k| k != 0)
}

/// The room a picture waits in while it is written ([`Keeping`]): the
/// largest side's sectors.
pub const ROOM: usize = sectors(SIDES[0]) as usize * 512;

/// A picture being kept, a few sectors at a time (R1120: a radio song's
/// cover written in one go held the X51v 158 ms, the hero standing still
/// as each new cover came).
///
/// Rule 0: a system with a write-back cache takes the bytes at once and
/// writes them when it likes, any order, and a card pulled meanwhile keeps
/// a torn file. Ours takes the bytes at once too, but writes only what
/// fits between two frames, looks before each piece that the card is still
/// this one and the slot still free, and names the picture last: whole, or
/// not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keeping {
    lba: u32,
    k: usize,
    at: usize,
    key: u64,
    done: usize,
}

impl Keeping {
    /// A picture for `key` at `side` taken into `room` ([`ROOM`] bytes) from
    /// `fill` (from `at` into a piece: how many), its slot picked. The file
    /// is the one at `lies` ([`find`]) if this card has it there, else
    /// looked for, and made the first time. `None`: it was kept already.
    ///
    /// # Errors
    /// Not a size kept, the picture short, the card full or not writable.
    #[optimize(size)]
    #[inline(never)]
    pub fn begin<D: BlockDevice>(
        card: &mut D,
        start: u32,
        lies: Option<u32>,
        (side, key): (u16, u64),
        room: &mut [u8],
        fill: &mut dyn FnMut(usize, &mut [u8]) -> usize,
    ) -> Result<Option<Self>, &'static str> {
        let k = size_of(side).ok_or("not a size kept")?;
        let room = room.get_mut(..ROOM).ok_or("no room")?;
        let lba = match lies.filter(|&l| ours(card, l)) {
            Some(l) => l,
            None => open(card, start, room)?,
        };
        let (kept, at, used) = look(card, lba, k, key)?;
        if kept.is_some() {
            return Ok(None);
        }
        let mut n = 0;
        while n < bytes(side) {
            let got = fill(n, &mut room[n..bytes(side)]);
            if got == 0 {
                return Err("the picture ended short");
            }
            n += got;
        }
        room[n..].fill(0);
        if used {
            mark(card, lba, k, at, 0)?;
        }
        Ok(Some(Self {
            lba,
            k,
            at,
            key,
            done: 0,
        }))
    }

    /// At most `most` bytes (whole sectors, one at least) of the picture in
    /// `room` written; `true` once it is kept, its name in the list.
    ///
    /// # Errors
    /// Another card, the slot taken meanwhile, or the card not writable:
    /// the picture isn't kept (made again when next shown).
    #[optimize(size)]
    #[inline(never)]
    pub fn step<D: BlockDevice>(
        &mut self,
        card: &mut D,
        room: &[u8],
        most: usize,
    ) -> Result<bool, &'static str> {
        if !ours(card, self.lba) {
            return Err("another card");
        }
        let mut b = [0u8; 512];
        let list = self.lba + LISTS + LIST * self.k as u32 + self.at as u32 / 64;
        card.read_blocks(list, &mut b)
            .map_err(|_| "the card not readable")?;
        if b[self.at % 64 * 8..][..8] != [0; 8] {
            return Err("its slot taken");
        }
        let n = sectors(SIDES[self.k]);
        let all = n as usize * 512;
        let to = all.min(self.done + (most / 512).max(1) * 512);
        let part = room.get(self.done..to).ok_or("no room")?;
        let first = self.lba + begins(self.k) + n * self.at as u32;
        card.write_blocks(first + (self.done / 512) as u32, part)
            .map_err(|_| "the card not writable")?;
        self.done = to;
        if to == all {
            mark(card, self.lba, self.k, self.at, self.key)?;
        }
        Ok(to == all)
    }
}

/// The picture just read into `whole` ([`get`]) kept for `key` as well: a
/// song's big cover whose album has a small copy is asked for by the big
/// one's bytes first at every start, and found the long way (74 ms on the
/// X51v) unless its own key answers. The file is found on this card again,
/// as [`Keeping::begin`] does. `false`: it was kept already, nothing written.
///
/// # Errors
/// Not a size kept, no file on the card, or the card not writable.
#[optimize(size)]
#[inline(never)]
pub fn also<D: BlockDevice>(
    card: &mut D,
    start: u32,
    side: u16,
    key: u64,
    whole: &mut [u8],
) -> Result<bool, &'static str> {
    let k = size_of(side).ok_or("not a size kept")?;
    let n = sectors(side);
    let whole = whole.get_mut(..n as usize * 512).ok_or("no room")?;
    whole[bytes(side)..].fill(0);
    let lba = find(card, start).ok_or("no kept covers")?;
    let (kept, at, used) = look(card, lba, k, key)?;
    if kept.is_some() {
        return Ok(false);
    }
    if used {
        mark(card, lba, k, at, 0)?;
    }
    card.write_blocks(lba + begins(k) + n * at as u32, whole)
        .map_err(|_| "the card not writable")?;
    mark(card, lba, k, at, key)?;
    Ok(true)
}

/// Every picture kept forgotten (its list emptied, the pictures left): an
/// album's cover was chosen by hand, and a song's big cover may name the
/// picture chosen before it ([`also`]). Each is made again when next shown.
///
/// # Errors
/// The card not writable.
#[optimize(size)]
#[inline(never)]
pub fn forget<D: BlockDevice>(card: &mut D, start: u32) -> Result<(), &'static str> {
    let Some(lba) = find(card, start) else {
        return Ok(());
    };
    for k in LISTS..PICTURES {
        card.write_blocks(lba + k, &[0u8; 512])
            .map_err(|_| "the card not writable")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_api::BlockError;

    struct Card {
        data: Vec<u8>,
        /// Writes left before the card stops taking them (power lost).
        writes: usize,
        reads: usize,
    }

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            self.reads += 1;
            let o = lba as usize * 512;
            let src = self
                .data
                .get(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            if self.writes == 0 {
                return Err(BlockError::OutOfRange);
            }
            self.writes -= 1;
            let o = lba as usize * 512;
            let dst = self
                .data
                .get_mut(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }

    fn card(mib: usize) -> (Card, u32) {
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: (mib << 20) as u32 / 512,
            sectors_per_cluster: 8,
            files: &[],
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        let c = Card {
            data: img,
            writes: usize::MAX,
            reads: 0,
        };
        (c, start)
    }

    fn picture(seed: u8, side: u16) -> Vec<u8> {
        (0..bytes(side))
            .map(|i| (i as u8).wrapping_mul(31) ^ seed)
            .collect()
    }

    fn keep(c: &mut Card, start: u32, side: u16, key: u64, p: &[u8]) -> Result<bool, &'static str> {
        let mut room = vec![7u8; ROOM];
        let lies = find(c, start);
        let job = Keeping::begin(c, start, lies, (side, key), &mut room, &mut |at, out| {
            // in odd pieces, as an app gives them
            let n = out.len().min(1000).min(p.len() - at);
            out[..n].copy_from_slice(&p[at..at + n]);
            n
        })?;
        let Some(mut job) = job else {
            return Ok(false);
        };
        while !job.step(c, &room, 4096)? {}
        Ok(true)
    }

    /// R1120: written over many passes, other work between them: never
    /// named before it is whole, never over a picture that took its slot,
    /// never onto another card, and each piece no more than asked.
    #[test]
    fn a_cover_kept_a_piece_at_a_time_is_whole_or_not_there() {
        let (mut c, start) = card(64);
        let first = picture(1, 88);
        keep(&mut c, start, 88, 1, &first).unwrap();
        let lba = find(&mut c, start).unwrap();
        let p = picture(9, 176);
        let mut room = vec![0u8; ROOM];
        let mut out = vec![0u8; 70_000];
        let begin = |c: &mut Card, room: &mut [u8], key| {
            Keeping::begin(c, start, Some(lba), (176, key), room, &mut |at, out| {
                out.copy_from_slice(&p[at..at + out.len()]);
                out.len()
            })
            .unwrap()
            .unwrap()
        };
        let mut job = begin(&mut c, &mut room, 5);
        let mut passes = 1;
        while !job.step(&mut c, &room, 4096).unwrap() {
            assert!(get(&mut c, lba, 176, 5, &mut out).is_err(), "half there");
            passes += 1;
        }
        assert_eq!(passes, ROOM.div_ceil(4096));
        let n = get(&mut c, lba, 176, 5, &mut out).unwrap();
        assert!(out[..n] == p[..]);
        // another took the slot between two pieces: left whole
        let mut job = begin(&mut c, &mut room, 6);
        assert_eq!(job.step(&mut c, &room, 4096), Ok(false));
        let other = picture(3, 176);
        assert_eq!(keep(&mut c, start, 176, 7, &other), Ok(true));
        assert_eq!(job.step(&mut c, &room, 4096), Err("its slot taken"));
        let n = get(&mut c, lba, 176, 7, &mut out).unwrap();
        assert!(out[..n] == other[..]);
        // another card in the slot: nothing written on it
        let mut job = begin(&mut c, &mut room, 8);
        let (mut new, _) = card(64);
        let was = new.data.clone();
        assert_eq!(job.step(&mut new, &room, 4096), Err("another card"));
        assert!(new.data == was);
    }

    #[test]
    fn a_cover_kept_comes_back_whole_at_every_size_after_a_restart() {
        let (mut c, start) = card(64);
        assert_eq!(find(&mut c, start), None, "a new card has none");
        for (i, side) in SIDES.into_iter().enumerate() {
            let p = picture(i as u8, side);
            assert_eq!(keep(&mut c, start, side, 77, &p), Ok(true));
        }
        // found afresh, as after a restart
        let lba = find(&mut c, start).unwrap();
        for (i, side) in SIDES.into_iter().enumerate() {
            let mut out = vec![0u8; 70_000];
            let n = get(&mut c, lba, side, 77, &mut out).unwrap();
            assert_eq!(out[..n], picture(i as u8, side)[..], "side {side}");
            assert_eq!(
                get(&mut c, lba, side, 78, &mut out),
                Err("not kept yet"),
                "another's never shown"
            );
        }
        // kept again: nothing written
        c.writes = 0;
        assert_eq!(keep(&mut c, start, 176, 77, &picture(0, 176)), Ok(false));
        assert_eq!(
            get(&mut c, lba, 44, 77, &mut [0u8; 4096]),
            Err("not a size kept")
        );
        assert!(get(&mut c, lba, 176, 77, &mut [0u8; 4096]).is_err());
    }

    #[test]
    fn a_full_size_gives_a_slot_up_and_never_mixes_two_pictures() {
        let (mut c, start) = card(64);
        let mut keys = vec![];
        for i in 0..SLOTS as u64 + 40 {
            let key = key_named(&i.to_le_bytes());
            assert_eq!(
                keep(&mut c, start, 88, key, &picture(i as u8, 88)),
                Ok(true)
            );
            keys.push((key, i as u8));
        }
        let lba = find(&mut c, start).unwrap();
        let mut out = vec![0u8; 70_000];
        let mut kept = 0;
        for (key, seed) in keys {
            if let Ok(n) = get(&mut c, lba, 88, key, &mut out) {
                kept += 1;
                assert_eq!(out[..n], picture(seed, 88)[..]);
            }
        }
        assert_eq!(kept, SLOTS);
    }

    /// A big cover's own key answers with its small copy's picture once that
    /// was shown, whole or not at all if power is lost at any write; a
    /// cover chosen by hand forgets both.
    #[test]
    fn a_big_covers_key_answers_too_once_its_small_copy_was_shown() {
        let (mut fresh, start) = card(64);
        let (small, big) = (5, 6);
        for (i, side) in SIDES.into_iter().enumerate() {
            keep(&mut fresh, start, side, small, &picture(i as u8, side)).unwrap();
        }
        for (i, side) in SIDES.into_iter().enumerate() {
            let p = picture(i as u8, side);
            for writes in 0..3 {
                let mut c = Card {
                    data: fresh.data.clone(),
                    writes,
                    reads: 0,
                };
                let lba = find(&mut c, start).unwrap();
                let mut out = vec![0xFFu8; 70_000];
                get(&mut c, lba, side, small, &mut out).unwrap();
                let done = also(&mut c, start, side, big, &mut out);
                assert_eq!(out[..bytes(side)], p[..], "the answer is untouched");
                let mut again = vec![0u8; 70_000];
                let got = get(&mut c, lba, side, big, &mut again);
                assert_eq!(done.is_ok(), writes == 2);
                assert_eq!(got.is_ok(), writes == 2);
                if let Ok(n) = got {
                    assert_eq!(again[..n], p[..], "side {side}");
                    // kept already: nothing written
                    assert_eq!(also(&mut c, start, side, big, &mut out), Ok(false));
                    c.writes = usize::MAX;
                    forget(&mut c, start).unwrap();
                    for key in [small, big] {
                        assert!(get(&mut c, lba, side, key, &mut again).is_err());
                    }
                }
            }
        }
        let (mut none, start) = card(64);
        assert_eq!(forget(&mut none, start), Ok(()));
        assert!(also(&mut none, start, 98, big, &mut [0u8; 70_000]).is_err());
    }

    /// Power lost after any write: the cover is whole or not there, and is
    /// kept the next time.
    #[test]
    fn power_lost_at_any_write_leaves_no_half_picture() {
        // (a first making cut off can lose its run to the FAT, as any file:
        // room for another)
        let (fresh, start) = card(128);
        let p = picture(9, 176);
        for writes in 0..80 {
            let mut c = Card {
                data: fresh.data.clone(),
                writes,
                reads: 0,
            };
            let done = keep(&mut c, start, 176, 5, &p).is_ok();
            c.writes = usize::MAX;
            let mut out = vec![0u8; 70_000];
            let lba = find(&mut c, start);
            match lba.map(|l| get(&mut c, l, 176, 5, &mut out)) {
                Some(Ok(n)) => assert_eq!(out[..n], p[..], "{writes} writes"),
                _ => assert!(!done, "{writes} writes"),
            }
            assert_eq!(
                keep(&mut c, start, 176, 5, &p).map(|_| ()),
                Ok(()),
                "{writes} writes"
            );
            let lba = find(&mut c, start).unwrap();
            assert!(get(&mut c, lba, 176, 5, &mut out).is_ok());
            if done {
                return;
            }
        }
        panic!("never written whole");
    }

    #[test]
    fn a_short_picture_and_a_full_card_keep_nothing() {
        let (mut c, start) = card(64);
        let p = picture(1, 88);
        let mut room = vec![0u8; ROOM];
        let r = Keeping::begin(&mut c, start, None, (88, 3), &mut room, &mut |at, out| {
            let n = out.len().min(5000usize.saturating_sub(at));
            out[..n].copy_from_slice(&p[at..at + n]);
            n
        });
        assert_eq!(r, Err("the picture ended short"));
        let lba = find(&mut c, start).unwrap();
        assert!(get(&mut c, lba, 88, 3, &mut vec![0u8; 70_000]).is_err());
        let (mut c, start) = card(16);
        assert_eq!(
            keep(&mut c, start, 88, 3, &p),
            Err("no room on the card for the kept pictures")
        );
    }

    /// The key is the cover's own: the same wherever it lies, another for
    /// one of the same length and first bytes.
    #[test]
    fn a_covers_key_is_its_own_bytes() {
        let read = |j: &[u8]| {
            key_of(&mut |at, out| {
                out[..4].copy_from_slice(&(j.len() as u32).to_le_bytes());
                let from = &j[(at as usize).min(j.len())..];
                let n = from.len().min(out.len() - 4);
                out[4..4 + n].copy_from_slice(&from[..n]);
                Ok(4 + n)
            })
        };
        let a: Vec<u8> = (0..6000u32).map(|i| (i * 7) as u8).collect();
        let mut b = a.clone();
        b[3100] ^= 1;
        assert_eq!(read(&a), read(&a));
        assert_ne!(read(&a), read(&b));
        assert_eq!(read(&[]), Err("no cover"));
        assert_ne!(key_named(b"song:a\tb"), key_named(b"song:a\tc"));
        const { assert!(BLOCKS * 512 <= 32 << 20, "32 MB at most") };
    }
}
