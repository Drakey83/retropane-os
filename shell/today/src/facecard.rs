//! The carousel's faces kept on the card (R504, the run os-0008 at
//! start, after a look switch and after a game).
//!
//! Iterate, don't imitate (rule 0): SPB Mobile Shell drew its carousel's
//! pages when it opened; Android keeps each task's snapshot as a reduced
//! picture file in its system folder and loads it at boot
//! (`TaskSnapshotPersister`), iOS keeps an app's last snapshot in its
//! caches to show in the switcher before the app is live. Both decode a
//! compressed file per snapshot through the file system. Ours: one file
//! reserved once, a face's raw half picture (RGB565, the 3D core's own row
//! layout) at a fixed place in it per look and card, read and written
//! straight off the card's sectors, 32 KiB read or 16 KiB sent a pass (no
//! decoding, no folder or FAT write after the first start; a read is ~5 ms,
//! and a write's programming is never waited for: [`save_step`]), so the
//! faces are on the ring a fraction of a second after the OS starts, a
//! game returns or the look changes, and the warm-up behind Today
//! (`Warm`) only refreshes them. A face is marked kept in the header only
//! after its last piece is written, and unmarked before its first: a
//! reset mid-write leaves it plain, never torn. A face drawn again the same
//! as the card's is not written at all. Generic over the card so
//! the host tests run on a card image; FAT and exFAT alike.
//!
//! The open apps' cards lie behind the faces (ADR-0044): one that went to a
//! film, or whose app was put away, comes back in five reads instead of
//! standing as a plain card. What they show ends with this start of the OS,
//! so which are there is known in RAM alone and the header is not written
//! for them.

use rp_fat::{AnyVolume, Error};
use rp_hal_api::{BlockDevice, BlockError};

/// The file (its folder made when missing).
pub const PATH: &str = "RPSYS/FACES.RPF";
const SECTOR: usize = 512;
const MAGIC: &[u8; 4] = b"RPF1";
/// The cards on the ring (`rp_ring::PAGES`).
pub const CARDS: usize = 8;
/// The open apps' cards after them (`rp_shell::switcher::APPS`): app `n`'s
/// is picture `CARDS + n`, one for both looks.
pub const APPS: usize = 16;
/// A face: 288 rows of 256 RGB565 texels (the half picture's rows held,
/// `rp_ring::HALF_CODE`, taller).
pub const FACE_BYTES: usize = 256 * 2 * 288;
const FACE_SECTORS: usize = FACE_BYTES / SECTOR;
/// Bytes read a pass (the card's scratch: 64 sectors).
pub const PIECE: usize = 32 * 1024;
/// Pieces a face takes.
pub const PIECES: usize = FACE_BYTES.div_ceil(PIECE);
/// Words copied at a time between the 2700G and the scratch (1 KiB of
/// stack).
const STEP: usize = 256;
const _: () = assert!(FACE_BYTES.is_multiple_of(SECTOR) && SEND.is_multiple_of(4 * STEP));

/// Where the file lies and which faces it holds (a bit a card, a look a
/// word: 0 dark, 1 light).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The file's first sector on the card (its header).
    pub lba: u32,
    valid: [u16; 2],
    /// Each kept face's picture, summed ([`add`]); 0 in a file from before
    /// they were kept, so its faces are written once more.
    sums: [[u64; CARDS]; 2],
    /// What drew them ([`rp_drawn_by::STAMP`]).
    drew: u64,
    /// The open apps' cards here since the file was opened, and their sums.
    apps: (u16, [u64; APPS]),
}

impl Kept {
    /// Whether card `k`'s face in the look (`light`) is kept.
    #[must_use]
    pub fn has(&self, light: bool, k: usize) -> bool {
        match k.checked_sub(CARDS) {
            None => self.valid[usize::from(light)] & 1 << k != 0,
            Some(n) => n < APPS && self.apps.0 & 1 << n != 0,
        }
    }

    /// Picture `k`'s sum.
    fn sum(&mut self, light: bool, k: usize) -> &mut u64 {
        match k.checked_sub(CARDS) {
            None => &mut self.sums[usize::from(light)][k],
            Some(n) => &mut self.apps.1[n],
        }
    }

    /// The first sector of card `k`'s face in the look.
    fn face_lba(&self, light: bool, k: usize) -> u32 {
        // (the apps' follow both looks' faces)
        let look = if k < CARDS { usize::from(light) } else { 1 };
        self.lba + 1 + ((look * CARDS + k) * FACE_SECTORS) as u32
    }
}

/// Where the sums lie in the header.
const SUMS_AT: usize = 16;
/// Where what drew the faces lies, after the sums: 0 in a file from before
/// it was kept (kit 21's and older).
const DREW_AT: usize = SUMS_AT + 2 * CARDS * 8;

#[optimize(size)]
fn header(kept: &Kept) -> [u8; SECTOR] {
    let valid = kept.valid;
    let mut b = [0u8; SECTOR];
    b[..4].copy_from_slice(MAGIC);
    b[4..8].copy_from_slice(&(FACE_BYTES as u32).to_le_bytes());
    b[8..10].copy_from_slice(&valid[0].to_le_bytes());
    b[10..12].copy_from_slice(&valid[1].to_le_bytes());
    let sums = b[SUMS_AT..].as_chunks_mut::<8>().0;
    for (o, s) in sums.iter_mut().zip(kept.sums.as_flattened()) {
        *o = s.to_le_bytes();
    }
    b[DREW_AT..DREW_AT + 8].copy_from_slice(&kept.drew.to_le_bytes());
    let crc = rp_pim::store::crc32(&b[..SECTOR - 4]);
    b[SECTOR - 4..].copy_from_slice(&crc.to_le_bytes());
    b
}

/// The file on the card's volume at `start`, found or made (`scratch`:
/// rp-fat's), and the faces it holds: none if its header is not whole, was
/// written for another face size, or its faces were drawn by anything but
/// `drew`, this build (R1230: after an update the ring showed the old
/// design's cards until each had been drawn again).
///
/// # Errors
/// The reason in words: no volume, or not writable.
#[optimize(size)]
pub fn open<D: BlockDevice>(
    card: &mut D,
    start: u32,
    drew: u64,
    scratch: &mut [u8],
) -> Result<Kept, &'static str> {
    let bytes = SECTOR + (2 * CARDS + APPS) * FACE_BYTES;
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
    let mut kept = Kept {
        lba,
        valid: [0; 2],
        sums: [[0; CARDS]; 2],
        drew,
        apps: (0, [0; APPS]),
    };
    if card.read_blocks(lba, &mut b).is_ok() {
        let crc = u32::from_le_bytes([b[508], b[509], b[510], b[511]]);
        if &b[..4] == MAGIC
            && b[4..8] == (FACE_BYTES as u32).to_le_bytes()
            && b[DREW_AT..DREW_AT + 8] == drew.to_le_bytes()
            && rp_pim::store::crc32(&b[..SECTOR - 4]) == crc
        {
            kept.valid = [
                u16::from_le_bytes([b[8], b[9]]),
                u16::from_le_bytes([b[10], b[11]]),
            ];
            let sums = b[SUMS_AT..].as_chunks::<8>().0;
            for (o, s) in kept.sums.as_flattened_mut().iter_mut().zip(sums) {
                *o = u64::from_le_bytes(*s);
            }
        }
    }
    Ok(kept)
}

/// A card that takes sectors and programs them while the OS goes on.
pub trait Sends {
    /// Whole sectors to the card from `lba`, returning once it has them.
    ///
    /// # Errors
    /// The card's.
    fn send(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError>;
    /// Whether what was sent last is on the card, asked and not waited for.
    ///
    /// # Errors
    /// It could not be programmed.
    fn sent(&mut self) -> Result<bool, BlockError>;
}

/// Bytes sent a step: half a read's piece, ~2.5 ms of the card's bus.
const SEND: usize = 16 * 1024;
/// Steps a face's picture takes.
const SENDS: usize = FACE_BYTES.div_ceil(SEND);

/// A face on its way to the card ([`save_step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saving {
    light: bool,
    /// Whose face.
    pub card: usize,
    /// Its picture still compared with the one on the card.
    same: bool,
    step: usize,
    /// The sum of what was read of it so far ([`add`]).
    sum: u64,
}

impl Saving {
    /// Card `k`'s face in the look, from its start.
    #[must_use]
    pub const fn new(light: bool, k: usize) -> Self {
        Self {
            light,
            card: k,
            same: true,
            step: 0,
            sum: 0,
        }
    }
}

/// `words` added to a picture's sum: FNV's step a word, its high half
/// turned back in. Each step is one to one, so two pictures one word apart
/// never have the same.
fn add(sum: u64, words: &[u32]) -> u64 {
    words.iter().fold(sum, |h, &w| {
        (h ^ u64::from(w))
            .wrapping_mul(0x0000_0100_0000_01B3)
            .rotate_left(29)
    })
}

/// What a step of [`save_step`] came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    /// The card still programs the step before: nothing done.
    Waits,
    /// A step done, more to come.
    Goes,
    /// The face is on the card and marked kept.
    Done,
    /// The card holds this very picture: nothing written.
    Same,
}

/// The next step of keeping a face. One the card holds already is read
/// through first and, if it is the same picture, left alone (kit 20 wrote
/// all seven again each time a headset came or went). Else: unmarked in the
/// header, its picture in steps of [`SEND`] (`take(offset, words)` fills
/// `words` from the face's byte `offset`; false: it could not), marked,
/// each sent only once the card has the one before, and never waited for.
/// (Waited for, a face's last piece and mark held the loop 23 to 128 ms on
/// the X51v, kit 20.)
///
/// # Errors
/// The face could not be read, or the card refused or lost a write: the
/// face is not kept.
#[inline(never)]
#[optimize(size)]
pub fn save_step(
    card: &mut dyn Sends,
    kept: &mut Kept,
    s: &mut Saving,
    scratch: &mut [u8],
    take: &mut dyn FnMut(u32, &mut [u32]) -> bool,
) -> Result<Saved, &'static str> {
    const REFUSED: &str = "the card refused the write";
    let (light, k) = (s.light, s.card);
    let look = usize::from(light);
    let app = k.checked_sub(CARDS);
    if k >= CARDS + APPS || scratch.len() < SEND {
        return Err("no such face");
    }
    // (a face not on the card has nothing to be compared with)
    s.same &= kept.has(light, k);
    if s.same && s.step == SENDS {
        if s.sum == *kept.sum(light, k) {
            return Ok(Saved::Same);
        }
        (s.same, s.step, s.sum) = (false, 0, 0);
    }
    if !s.same && !card.sent().map_err(|_| "the card lost a write")? {
        return Ok(Saved::Waits);
    }
    let mut next = *kept;
    // The picture's step now: compared from 0, sent after the unmarking.
    let at = if s.same {
        Some(s.step)
    } else {
        s.step.checked_sub(1)
    };
    match at {
        None if let Some(n) = app => kept.apps.0 &= !(1 << n),
        None => {
            next.valid[look] &= !(1 << k);
            card.send(kept.lba, &header(&next)).map_err(|_| REFUSED)?;
            *kept = next;
        }
        Some(n) if n < SENDS => {
            let at = n * SEND;
            let len = SEND.min(FACE_BYTES - at);
            let mut words = [0u32; STEP];
            for (i, out) in scratch[..len].chunks_mut(4 * STEP).enumerate() {
                let n = out.len() / 4;
                if !take((at + i * 4 * STEP) as u32, &mut words[..n]) {
                    return Err("the face could not be read");
                }
                s.sum = add(s.sum, &words[..n]);
                for (o, w) in out.as_chunks_mut::<4>().0.iter_mut().zip(&words[..n]) {
                    o.copy_from_slice(&w.to_le_bytes());
                }
            }
            if !s.same {
                let lba = kept.face_lba(light, k) + (at / SECTOR) as u32;
                card.send(lba, &scratch[..len]).map_err(|_| REFUSED)?;
            }
        }
        // (its last piece is on the card)
        Some(_) if let Some(n) = app => {
            kept.apps.0 |= 1 << n;
            *kept.sum(light, k) = s.sum;
            return Ok(Saved::Done);
        }
        Some(n) => {
            next.valid[look] |= 1 << k;
            next.sums[look][k] = s.sum;
            if n > SENDS {
                // the mark is on the card too
                *kept = next;
                return Ok(Saved::Done);
            }
            card.send(kept.lba, &header(&next)).map_err(|_| REFUSED)?;
        }
    }
    s.step += 1;
    Ok(Saved::Goes)
}

/// The bytes of piece `piece` (`0..PIECES`) of a face.
fn piece_len(piece: usize) -> usize {
    PIECE.min(FACE_BYTES - piece * PIECE)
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
        for (w, b) in words.iter_mut().zip(from.as_chunks::<4>().0) {
            *w = u32::from_le_bytes(*b);
        }
        if !put((piece * PIECE + i * 4 * STEP) as u32, &words[..n]) {
            return Err("the face could not be written");
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// Milliseconds a write may program by the SD specification at the
    /// longest, and those of each question the loop asks.
    const LONGEST_MS: u32 = 500;
    /// The build the tests' faces are drawn by.
    const DREW: u64 = 0x1234_5678_9ABC_DEF1;

    /// A card as the image drives it: what is sent is on it only once it
    /// was asked twice and then said so (or a read or a write, which waits
    /// for it first).
    #[derive(Default)]
    pub(crate) struct Card {
        pub(crate) bytes: Vec<u8>,
        /// Refuses writes.
        pub(crate) locked: bool,
        /// Sent and not on it yet: where, what, the questions left.
        pub(crate) pending: Option<(u32, Vec<u8>, u32)>,
        /// Loses what it is sent next.
        pub(crate) loses: bool,
        /// Out of its slot.
        pub(crate) pulled: bool,
        /// Runs sent, and the clock: now, when the card was last reached,
        /// when what it was sent is programmed at the latest.
        pub(crate) sends: usize,
        pub(crate) now: u32,
        pub(crate) used: u32,
        pub(crate) busy_until: u32,
    }

    impl Card {
        fn put(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let dst = self.bytes.get_mut(o..o + buf.len());
            dst.ok_or(BlockError::OutOfRange)?.copy_from_slice(buf);
            Ok(())
        }
        fn settle(&mut self) {
            if let Some((lba, b, _)) = self.pending.take() {
                self.put(lba, &b).unwrap();
            }
        }
        fn there(&self) -> Result<(), BlockError> {
            if self.pulled {
                return Err(BlockError::Device);
            }
            Ok(())
        }
    }

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            self.there()?;
            self.settle();
            let o = lba as usize * 512;
            let src = self.bytes.get(o..o + buf.len());
            buf.copy_from_slice(src.ok_or(BlockError::OutOfRange)?);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            self.there()?;
            self.settle();
            if self.locked {
                return Err(BlockError::ReadOnly);
            }
            self.put(lba, buf)
        }
    }

    impl Sends for Card {
        fn send(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            self.there()?;
            assert!(self.pending.is_none(), "sent while the card still programs");
            if self.locked {
                return Err(BlockError::ReadOnly);
            }
            self.pending = Some((lba, buf.to_vec(), 2));
            self.sends += 1;
            (self.used, self.busy_until) = (self.now, self.now + LONGEST_MS);
            Ok(())
        }
        fn sent(&mut self) -> Result<bool, BlockError> {
            let Some((lba, b, asks)) = self.pending.take() else {
                return Ok(true);
            };
            self.used = self.now;
            self.there()?;
            if asks > 0 {
                self.pending = Some((lba, b, asks - 1));
                return Ok(false);
            }
            if self.loses {
                return Err(BlockError::Device);
            }
            self.busy_until = self.now;
            self.put(lba, &b).map(|()| true)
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
        (
            Card {
                bytes: img,
                ..Card::default()
            },
            start,
        )
    }

    fn face(seed: u32) -> Vec<u32> {
        (0..FACE_BYTES as u32 / 4)
            .map(|k| k.wrapping_mul(0x9E37_79B9) ^ seed)
            .collect()
    }

    /// One pass of a face's saving.
    fn pass(
        c: &mut Card,
        kept: &mut Kept,
        s: &mut Saving,
        f: &[u32],
    ) -> Result<Saved, &'static str> {
        save_step(c, kept, s, &mut vec![0u8; PIECE], &mut |off, w| {
            let o = off as usize / 4;
            w.copy_from_slice(&f[o..o + w.len()]);
            true
        })
    }

    /// A face's saving until it is over or `stop` runs were sent.
    fn steps(
        c: &mut Card,
        kept: &mut Kept,
        (light, k): (bool, usize),
        f: &[u32],
        stop: usize,
    ) -> Result<Saved, &'static str> {
        let mut s = Saving::new(light, k);
        let from = c.sends;
        while c.sends - from < stop {
            match pass(c, kept, &mut s, f)? {
                Saved::Waits | Saved::Goes => {}
                over => return Ok(over),
            }
        }
        Ok(Saved::Goes)
    }

    fn save(c: &mut Card, kept: &mut Kept, light: bool, k: usize, f: &[u32]) {
        let from = c.sends;
        assert_eq!(steps(c, kept, (light, k), f, usize::MAX), Ok(Saved::Done));
        // (an open app's card has none in the header)
        let marks = if k < CARDS { 2 } else { 0 };
        assert_eq!(c.sends - from, SENDS + marks, "the picture and its marks");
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
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        assert!((0..CARDS).all(|k| !kept.has(false, k) && !kept.has(true, k)));
        let (d3, l3, d7) = (face(1), face(2), face(3));
        save(&mut c, &mut kept, false, 3, &d3);
        save(&mut c, &mut kept, true, 3, &l3);
        save(&mut c, &mut kept, false, 7, &d7);
        // A new start: the same file, the same faces, each in its place.
        let again = open(&mut c, start, DREW, &mut scratch).unwrap();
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
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        save(&mut c, &mut kept, false, 2, &face(9));
        // Rewritten, cut off after every number of steps: never half a
        // face, and the old one never shown for the new.
        let new = face(10);
        for stop in 1..=SENDS + 2 {
            let clean = c.bytes.clone();
            let mut k2 = kept;
            steps(&mut c, &mut k2, (false, 2), &new, stop).unwrap();
            c.pending = None; // what still programmed is lost
            let again = open(&mut c, start, DREW, &mut scratch).unwrap();
            if again.has(false, 2) {
                assert_eq!(stop, 1, "marked before it was whole");
                assert_eq!(load(&mut c, &again, false, 2).unwrap(), face(9));
            }
            c.bytes = clean;
        }
        // A face that could not be read leaves the card's alone; one the
        // card lost is not kept.
        let mut s = Saving::new(false, 2);
        let mut big = vec![0u8; PIECE];
        let r = save_step(&mut c, &mut kept, &mut s, &mut big, &mut |_, _| false);
        assert_eq!(r, Err("the face could not be read"));
        assert!(kept.has(false, 2));
        c.loses = true;
        assert_eq!(
            steps(&mut c, &mut kept, (false, 2), &new, 9),
            Err("the card lost a write")
        );
        assert!(!kept.has(false, 2));
    }

    /// Kit 20's log: 27 faces written in one session, the seven of them
    /// again each time a headset came or went.
    #[test]
    fn a_face_drawn_again_the_same_is_not_written_again() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        let f = face(3);
        save(&mut c, &mut kept, false, 4, &f);
        let (sends, bytes) = (c.sends, c.bytes.clone());
        for _ in 0..3 {
            let r = steps(&mut c, &mut kept, (false, 4), &f, usize::MAX);
            assert_eq!(r, Ok(Saved::Same));
        }
        // and after the next start
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        let r = steps(&mut c, &mut kept, (false, 4), &f, usize::MAX);
        assert_eq!(r, Ok(Saved::Same));
        assert_eq!(c.sends, sends);
        assert!(c.bytes == bytes, "the card not touched");
        // One pixel anywhere, two words changed for each other, the other
        // look and another card: written.
        for at in [0, 1, FACE_BYTES / 8, FACE_BYTES / 4 - 1] {
            for bit in [0, 15, 31] {
                let mut g = f.clone();
                g[at] ^= 1 << bit;
                save(&mut c, &mut kept, false, 4, &g);
                assert_eq!(load(&mut c, &kept, false, 4).unwrap(), g);
                save(&mut c, &mut kept, false, 4, &f);
            }
        }
        let mut g = f.clone();
        g.swap(100, 101);
        save(&mut c, &mut kept, false, 4, &g);
        save(&mut c, &mut kept, true, 4, &g);
        save(&mut c, &mut kept, false, 5, &g);
        // A file from before the sums: its faces come back, and are written
        // once more.
        let mut old = kept;
        old.sums = [[0; CARDS]; 2];
        c.put(kept.lba, &header(&old)).unwrap();
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        assert_eq!(load(&mut c, &kept, false, 4).unwrap(), g);
        save(&mut c, &mut kept, false, 4, &g);
    }

    /// The card pulled after every number of runs, while it still programs
    /// the last: the saving ends with an error, says so once and not kept,
    /// and what the card holds at the next start is the old face whole or
    /// none.
    #[test]
    fn the_card_pulled_in_the_middle_of_a_face() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        save(&mut c, &mut kept, false, 2, &face(1));
        let clean = c.bytes.clone();
        for stop in 0..=SENDS + 2 {
            let (mut k2, mut s) = (kept, Saving::new(false, 2));
            let from = c.sends;
            while c.sends - from < stop {
                pass(&mut c, &mut k2, &mut s, &face(2)).unwrap();
            }
            c.pulled = true;
            let mut passes = 0;
            let e = loop {
                match pass(&mut c, &mut k2, &mut s, &face(2)) {
                    Ok(Saved::Goes) => passes += 1,
                    Ok(o) => panic!("{o:?} with no card in (after {stop})"),
                    Err(e) => break e,
                }
            };
            // (none sent yet: the picture is still compared)
            assert!(passes <= SENDS && (stop == 0 || passes == 0), "{passes}");
            assert!(e.starts_with("the card "), "{e}");
            assert_eq!(k2.has(false, 2), stop == 0, "after {stop}");
            c.pulled = false;
            c.pending = None;
            let again = open(&mut c, start, DREW, &mut scratch).unwrap();
            if again.has(false, 2) {
                assert!(stop <= 1, "after {stop}");
                assert_eq!(load(&mut c, &again, false, 2).unwrap(), face(1));
            }
            c.bytes.copy_from_slice(&clean);
        }
    }

    /// Another file written between any two runs of a face, while the card
    /// still programs the first of them: both are whole, and the face goes
    /// on where it was.
    #[test]
    fn another_file_written_in_the_middle_of_a_face() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        for stop in 1..=SENDS + 2 {
            let (f, mut s) = (face(stop as u32), Saving::new(true, 6));
            let from = c.sends;
            while c.sends - from < stop {
                pass(&mut c, &mut kept, &mut s, &f).unwrap();
            }
            assert!(c.pending.is_some(), "the card still programs");
            let note = vec![stop as u8; 3_000 * stop];
            let mut v = AnyVolume::mount(&mut c, start).unwrap();
            v.put("NOTE.TXT", &note, &mut scratch).unwrap();
            while pass(&mut c, &mut kept, &mut s, &f).unwrap() != Saved::Done {}
            assert_eq!(c.sends - from, SENDS + 2, "nothing sent twice");
            let again = open(&mut c, start, DREW, &mut scratch).unwrap();
            assert_eq!(load(&mut c, &again, true, 6).unwrap(), f);
            let mut v = AnyVolume::mount(&mut c, start).unwrap();
            let mut back = Vec::new();
            v.read_range("NOTE.TXT", 0, u64::MAX, &mut [0u8; 512], &mut |b| {
                back.extend_from_slice(b);
            })
            .unwrap();
            assert!(back == note, "after {stop}");
        }
    }

    /// The clock face asks for the low voltage after every number of runs
    /// (R659: allowed once the card was not reached for 2 s, ADR-0031). The
    /// loop stops saving and asks only whether the card is done
    /// (`Ring::card_work`), so each ask is a use of it: when the voltage
    /// goes down nothing is programming, by the specification's longest
    /// even had it never been asked. Then the face goes on.
    #[test]
    fn the_low_voltage_asked_for_in_the_middle_of_a_face() {
        const QUIET_MS: u32 = 2_000;
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        for asks in [true, false] {
            for stop in 1..=SENDS + 2 {
                let (f, mut s) = (face(stop as u32), Saving::new(asks, 1));
                let from = c.sends;
                while c.sends - from < stop {
                    pass(&mut c, &mut kept, &mut s, &f).unwrap();
                    c.now += 10;
                }
                assert!(c.now < c.used + QUIET_MS, "refused at first");
                while c.now < c.used + QUIET_MS {
                    if asks {
                        c.sent().unwrap();
                    }
                    c.now += 10;
                }
                assert!(c.now >= c.busy_until, "down while the card programs");
                assert!(!asks || c.pending.is_none());
                while pass(&mut c, &mut kept, &mut s, &f).unwrap() != Saved::Done {}
                assert_eq!(load(&mut c, &kept, asks, 1).unwrap(), f);
            }
        }
    }

    #[test]
    fn a_header_not_whole_or_for_another_size_keeps_nothing() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        save(&mut c, &mut kept, false, 1, &face(4));
        let at = kept.lba as usize * 512;
        c.bytes[at + 20] ^= 1;
        assert!(
            !open(&mut c, start, DREW, &mut scratch)
                .unwrap()
                .has(false, 1)
        );
        c.bytes[at + 20] ^= 1;
        assert!(
            open(&mut c, start, DREW, &mut scratch)
                .unwrap()
                .has(false, 1)
        );
        let mut other = header(&Kept {
            valid: [0xFF; 2],
            ..kept
        });
        other[4..8].copy_from_slice(&1u32.to_le_bytes());
        c.bytes[at..at + 512].copy_from_slice(&other);
        let k = open(&mut c, start, DREW, &mut scratch).unwrap();
        assert!(!k.has(false, 1) && !k.has(true, 0));
    }

    /// The open apps' cards (ADR-0044): each comes back as it went, none
    /// disturbs a face of either look, none is there after a start, and a
    /// file of kit 22.1's length is made anew.
    #[test]
    fn an_open_app_s_card_comes_back_until_the_os_starts_again() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        AnyVolume::mount(&mut c, start)
            .unwrap()
            .reserve(PATH, SECTOR + 2 * CARDS * FACE_BYTES, &mut scratch)
            .unwrap();
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        for k in 0..CARDS {
            save(&mut c, &mut kept, false, k, &face(k as u32));
            save(&mut c, &mut kept, true, k, &face(20 + k as u32));
        }
        for n in 0..APPS {
            assert!(!kept.has(n % 2 == 0, CARDS + n));
            save(&mut c, &mut kept, false, CARDS + n, &face(40 + n as u32));
        }
        for n in 0..APPS {
            // (the look now doesn't matter)
            let it = load(&mut c, &kept, n % 2 == 0, CARDS + n);
            assert!(it.unwrap() == face(40 + n as u32), "app {n}");
        }
        let sends = c.sends;
        assert_eq!(
            steps(&mut c, &mut kept, (true, CARDS + 3), &face(43), 100),
            Ok(Saved::Same)
        );
        assert_eq!(c.sends, sends, "the same picture written again");
        let again = open(&mut c, start, DREW, &mut scratch).unwrap();
        for k in 0..CARDS {
            assert!(load(&mut c, &again, false, k).unwrap() == face(k as u32));
            assert!(load(&mut c, &again, true, k).unwrap() == face(20 + k as u32));
        }
        assert!((0..APPS).all(|n| !again.has(false, CARDS + n)));
    }

    #[test]
    fn a_card_that_refuses_writes_keeps_what_it_had() {
        let (mut c, start) = card();
        let mut scratch = vec![0u8; 4096];
        let mut kept = open(&mut c, start, DREW, &mut scratch).unwrap();
        save(&mut c, &mut kept, true, 5, &face(6));
        c.locked = true;
        assert!(steps(&mut c, &mut kept, (true, 5), &face(7), 1).is_err());
        assert!(kept.has(true, 5), "the header as it was");
        c.locked = false;
        assert_eq!(load(&mut c, &kept, true, 5).unwrap(), face(6));
    }

    /// R1230: a card from kit 21, its header as that kit wrote it (nothing
    /// said of what drew the faces), and one from another build of ours:
    /// not one of their cards is shown, in either look; the file is taken
    /// over where it lies, and each face drawn now comes back alone.
    #[test]
    fn faces_another_build_drew_are_never_shown() {
        for theirs in [0, DREW ^ 2] {
            let (mut c, start) = card();
            let mut scratch = vec![0u8; 4096];
            let mut kept = open(&mut c, start, theirs, &mut scratch).unwrap();
            for k in 0..CARDS {
                save(&mut c, &mut kept, false, k, &face(k as u32));
                save(&mut c, &mut kept, true, k, &face(20 + k as u32));
            }
            if theirs == 0 {
                // (kit 21's header, byte for byte: zeros past the sums)
                let at = kept.lba as usize * SECTOR;
                assert!(
                    c.bytes[at + DREW_AT..at + SECTOR - 4]
                        .iter()
                        .all(|&b| b == 0)
                );
            }
            let mut ours = open(&mut c, start, DREW, &mut scratch).unwrap();
            assert_eq!(ours.lba, kept.lba, "the same room");
            assert!((0..CARDS).all(|k| !ours.has(false, k) && !ours.has(true, k)));
            assert!(load(&mut c, &ours, true, 1).is_none());
            save(&mut c, &mut ours, true, 1, &face(50));
            let again = open(&mut c, start, DREW, &mut scratch).unwrap();
            let held = |l| (0..CARDS).filter(|&k| again.has(l, k)).collect::<Vec<_>>();
            assert_eq!((held(false), held(true)), (vec![], vec![1]));
            assert_eq!(load(&mut c, &again, true, 1).unwrap(), face(50));
        }
        assert_ne!(rp_drawn_by::STAMP, 0, "a build says what it draws");
    }
}
