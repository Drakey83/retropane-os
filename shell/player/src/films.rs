//! The films on the cards (R1111, docs/design/videos-rule0.md): found
//! wherever they lie, a folder at a time between the screen's frames, and
//! what was learned of each (its picture, size and length, or why it can't
//! play) kept on the install's card for good.
//!
//! Rule 0. Windows Media Player 10 Mobile searched when told to ("Update
//! library"), Android and the iPod kept a database that a moved file broke,
//! and each made a film's small picture again when its cache was dropped.
//! Ours walks both cards by itself, one folder a pass, so nothing on screen
//! waits for it; a film is known by what names it (its path and its size),
//! so a card put back is known at once, and a file that turned out to be no
//! film is not looked at again either, until the player is another one (kit
//! 20's refusals stood on kit 21, which might have played the film) or the
//! user taps it.
//!
//! The kept file is one run of blocks: a sector that says it is ours, the
//! list (32 bytes a film: its key and all but the picture, read whole once
//! a walk), then the pictures. A picture is written before the list names
//! it, and a slot taken over is struck off first, so power lost at any
//! point leaves no half entry.

use rp_fat::AnyVolume;
use rp_hal_api::BlockDevice;
use rp_video::call::{VERSION, Why};

use crate::{cardfiles::walk, coverart::kept_run};

/// Films listed at most: numbered in one byte in what crosses.
pub const MOST: usize = 200;
/// The longest path held.
pub const PATH: usize = 240;
/// Bytes for the films' paths, and for the folders still to walk.
const PATHS: usize = 12 * 1024;
const FOLDERS: usize = 6 * 1024;

/// The kept file, beside the system's other working files.
pub const FILE: &str = "RPSYS/FILMS.RPC";
const MAGIC: [u8; 16] = *b"RetroPane films\x01";
/// Films kept: more than a list has, so a full list never turns its own
/// films out.
const SLOTS: usize = 256;
/// An entry's bytes, and the list's first sector and how many.
const ENTRY: usize = 32;
const LIST: u32 = 8;
const LISTS: u32 = (SLOTS * ENTRY / 512) as u32;
/// A small picture: its size, bytes and sectors.
pub const PICTURE: (u16, u16) = (96, 54);
/// A small picture's bytes: 16-bit pixels.
pub const PICTURE_BYTES: usize = PICTURE.0 as usize * PICTURE.1 as usize * 2;
const EACH: u32 = PICTURE_BYTES.div_ceil(512) as u32;
/// A picture's bytes in whole sectors: the room [`Films::keep`] and
/// [`picture`] take.
pub const ROOM: usize = EACH as usize * 512;
const BLOCKS: u32 = LIST + LISTS + EACH * SLOTS as u32;

/// The files taken for films. Some hold a kind that can't be played (H.264
/// in Matroska or Flash): listed all the same, each saying so, as a file
/// missing from the list says nothing.
const KINDS: [&[u8]; 17] = [
    b".avi", b".divx", b".mp4", b".m4v", b".mov", b".3gp", b".wmv", b".asf", b".mkv", b".webm",
    b".mpg", b".mpeg", b".vob", b".ts", b".m2ts", b".mts", b".flv",
];

/// Folders of the root that hold no film of the user's: the system's
/// working files, the games, our driver test's clip, what Windows keeps on
/// every card.
const NOT_HERE: [&[u8]; 6] = [
    b"RPSYS",
    b"Ports",
    b"rp-wmdrivers",
    b"System Volume Information",
    b"RECYCLER",
    b"LOST.DIR",
];

/// What is known of a film.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    /// Nothing yet.
    NotYet,
    /// It plays.
    Plays(About),
    /// It can't.
    No(Why),
}

/// A film that plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// Its picture in pixels.
    pub size: (u16, u16),
    /// A picture's time on screen (us).
    pub each: u32,
    /// Its length (ms).
    pub length: u32,
    /// Where it was left (ms).
    pub place: u32,
    /// The color of its light ([`tint_of`]); 0: none worked out.
    pub tint: u16,
    /// The larger, the later it was seen; 0: never.
    pub seen: u16,
}

#[derive(Clone, Copy)]
struct Film {
    /// Its path in [`Films::paths`], and where its name starts in it.
    at: u16,
    len: u8,
    name: u8,
    /// Which card: 0 the SD card, 1 the CF card.
    card: u8,
    /// Its slot in the kept file plus one; 0 none.
    slot: u16,
    size: u64,
    key: u64,
    known: Known,
    /// It plays, but its small picture is a dark moment's: looked at again.
    again: bool,
}

const NO_FILM: Film = Film {
    at: 0,
    len: 0,
    name: 0,
    card: 0,
    slot: 0,
    size: 0,
    key: 0,
    known: Known::NotYet,
    again: false,
};

/// The list, held for the session: neither card is walked twice.
pub struct Films {
    films: [Film; MOST],
    /// Their numbers in the order shown: by name.
    order: [u8; MOST],
    n: usize,
    paths: [u8; PATHS],
    used: usize,
    /// Folders to walk, the next first: a card, a length and a path each.
    folders: [u8; FOLDERS],
    waiting: usize,
    /// The kept list was read for the films found so far.
    matched: usize,
    /// Counted up with every change of what [`Self::film`] answers.
    pub version: u32,
    /// The film whose picture is kept large ([`crate::largepic`]).
    pub large: crate::largepic::Kept,
}

/// FNV-1a, 64 bits; never 0 (an empty slot's key).
fn key_of(path: &[u8], size: u64) -> u64 {
    let of = |h: u64, b: &[u8]| {
        b.iter().fold(h, |h, b| {
            (h ^ u64::from(b.to_ascii_lowercase())).wrapping_mul(0x0000_0100_0000_01B3)
        })
    };
    of(of(0xCBF2_9CE4_8422_2325, path), &size.to_le_bytes()).max(1)
}

/// Whether a file called `name` is taken for a film.
#[must_use]
pub fn is_film(name: &[u8]) -> bool {
    KINDS
        .iter()
        .any(|k| name.len() > k.len() && name[name.len() - k.len()..].eq_ignore_ascii_case(k))
}

/// Whether name `a` comes before `b`, case ignored.
fn before(a: &[u8], b: &[u8]) -> bool {
    let low = |s: &[u8], k: usize| {
        s.get(k)
            .map_or(0, |c| u16::from(c.to_ascii_lowercase()) + 1)
    };
    (0..a.len().max(b.len()))
        .map(|k| (low(a, k), low(b, k)))
        .find(|(x, y)| x != y)
        .is_some_and(|(x, y)| x < y)
}

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn get32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The color a film lends the glass around it: the mean of its small
/// picture (16-bit pixels), brought up to three quarters of full so that a
/// dark film tints and doesn't dirty; the darker, the nearer to gray, as a
/// black film's few lit pixels are noise and no color. Never 0.
#[must_use]
pub fn tint_of(picture: &[u8]) -> u16 {
    let px = picture.as_chunks::<2>().0;
    let mut sum = [0u32; 3];
    for p in px {
        let p = u32::from(u16::from_le_bytes(*p));
        // (5, 6 and 5 bits, all as 6)
        for (s, v) in sum
            .iter_mut()
            .zip([p >> 11 << 1, p >> 5 & 63, (p & 31) << 1])
        {
            *s += v;
        }
    }
    // (a pixel is at most 63: 5184 of them, times 191, fit)
    let few = 2 * px.len().max(1) as u32;
    let top = sum[0].max(sum[1]).max(sum[2]) + few;
    let [r, g, b] = sum.map(|s| (s + few) * 191 / top);
    (r >> 3 << 11 | g >> 2 << 5 | b >> 3) as u16
}

/// Whether a small picture shows next to nothing: fewer than a tenth of its
/// pixels lighter than an eighth of white. Two of the nine films had a
/// black one from kit 21, two more nearly so (2026-12-26).
#[must_use]
pub fn dull(picture: &[u8]) -> bool {
    let px = picture.as_chunks::<2>().0;
    let lit = |p: &&[u8; 2]| {
        let p = u32::from(u16::from_le_bytes(**p));
        (p >> 11) * 2 + (p >> 5 & 63) + (p & 31) * 2 > 24
    };
    px.iter().filter(lit).count() * 10 < px.len()
}

impl Known {
    fn write(self, key: u64) -> [u8; ENTRY] {
        let mut b = [0; ENTRY];
        b[..8].copy_from_slice(&key.to_le_bytes());
        match self {
            Self::NotYet => {}
            Self::No(why) => {
                let [c, more] = why.to_words();
                put32(&mut b, 8, c);
                put32(&mut b, 12, more);
                put32(&mut b, 16, VERSION);
            }
            Self::Plays(a) => {
                b[12..14].copy_from_slice(&a.tint.to_le_bytes());
                b[14..16].copy_from_slice(&a.seen.to_le_bytes());
                b[16..18].copy_from_slice(&a.size.0.to_le_bytes());
                b[18..20].copy_from_slice(&a.size.1.to_le_bytes());
                put32(&mut b, 20, a.each);
                put32(&mut b, 24, a.length);
                put32(&mut b, 28, a.place);
            }
        }
        b
    }

    fn read(b: &[u8; ENTRY]) -> Self {
        if get32(b, 8) != 0 {
            // (a refusal is the player's that made it: another looks again)
            if get32(b, 16) != VERSION {
                return Self::NotYet;
            }
            return Self::No(Why::from_words([get32(b, 8), get32(b, 12)]));
        }
        Self::Plays(About {
            size: (
                u16::from_le_bytes([b[16], b[17]]),
                u16::from_le_bytes([b[18], b[19]]),
            ),
            each: get32(b, 20).clamp(1, 10_000_000),
            length: get32(b, 24),
            place: get32(b, 28),
            tint: u16::from_le_bytes([b[12], b[13]]),
            seen: u16::from_le_bytes([b[14], b[15]]),
        })
    }
}

impl Films {
    /// Empty, straight into `m`.
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Films {
            films: @each NO_FILM,
            order: [0; MOST],
            n: 0,
            paths: @each 0,
            used: 0,
            folders: @each 0,
            waiting: 0,
            matched: 0,
            version: 0,
            large: crate::largepic::Kept::default(),
        })
    }

    /// Everything forgotten: a card changed.
    pub fn clear(&mut self) {
        (self.n, self.used, self.waiting, self.matched) = (0, 0, 0, 0);
        self.version += 1;
    }

    /// Card `card`'s root to be walked.
    pub fn search(&mut self, card: u8) {
        self.wait_for(card, b"");
    }

    fn wait_for(&mut self, card: u8, path: &[u8]) {
        // No room left: that folder is not looked in. 6 KB of folders not
        // yet walked is some two hundred of them.
        let Some(e) = self
            .folders
            .get_mut(self.waiting..self.waiting + 2 + path.len())
        else {
            return;
        };
        (e[0], e[1]) = (card, path.len() as u8);
        e[2..].copy_from_slice(path);
        self.waiting += 2 + path.len();
    }

    /// The card whose folder [`Self::step`] walks next; none when all is
    /// walked.
    #[must_use]
    pub const fn walks(&self) -> Option<u8> {
        if self.waiting > 0 && self.n < MOST {
            Some(self.folders[0])
        } else {
            None
        }
    }

    /// The next folder walked, on the card [`Self::walks`] says.
    #[optimize(size)]
    #[inline(never)]
    pub fn step<D: BlockDevice>(&mut self, card: &mut D, start: u32) {
        if self.waiting == 0 {
            return;
        }
        let (which, len) = (self.folders[0], usize::from(self.folders[1]));
        let mut dir = [0; PATH];
        dir[..len].copy_from_slice(&self.folders[2..2 + len]);
        self.folders.copy_within(2 + len..self.waiting, 0);
        self.waiting -= 2 + len;
        let Ok(folder) = core::str::from_utf8(&dir[..len]) else {
            return;
        };
        let Ok(mut vol) = AnyVolume::mount(&mut *card, start) else {
            return;
        };
        walk(&mut vol, folder, &mut |name, size, is_dir, _| {
            let from = if len == 0 { 0 } else { len + 1 };
            if from + name.len() > PATH || matches!(name.first(), None | Some(b'.' | b'$')) {
                return;
            }
            let mut path = [0; PATH];
            path[..len].copy_from_slice(folder.as_bytes());
            if len > 0 {
                path[len] = b'/';
            }
            path[from..from + name.len()].copy_from_slice(name);
            let path = &path[..from + name.len()];
            if !is_dir {
                if is_film(name) && size > 0 {
                    self.add(which, path, from, size);
                }
            } else if len > 0 || !NOT_HERE.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                self.wait_for(which, path);
            }
        });
    }

    fn add(&mut self, card: u8, path: &[u8], name: usize, size: u64) {
        let room = self.paths.get_mut(self.used..self.used + path.len());
        let (Some(room), true) = (room, self.n < MOST) else {
            return;
        };
        room.copy_from_slice(path);
        self.films[self.n] = Film {
            at: self.used as u16,
            len: path.len() as u8,
            name: name as u8,
            card,
            size,
            key: key_of(path, size),
            ..NO_FILM
        };
        self.used += path.len();
        let row = self.order[..self.n]
            .iter()
            .position(|&k| before(&path[name..], self.name(k.into())))
            .unwrap_or(self.n);
        self.order.copy_within(row..self.n, row + 1);
        self.order[row] = self.n as u8;
        self.n += 1;
        self.version += 1;
    }

    /// Films found so far.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.n
    }

    /// Whether none is.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// The number of the film in row `row`: it keeps it while others are
    /// found.
    #[must_use]
    pub fn row(&self, row: usize) -> Option<usize> {
        self.order[..self.n].get(row).map(|&k| k.into())
    }

    /// The number of the film called `name` of `size` bytes on card `card`,
    /// if it is found yet.
    #[must_use]
    pub fn numbered(&self, card: u8, name: &[u8], size: u64) -> Option<usize> {
        (0..self.n).find(|&n| {
            let f = &self.films[n];
            f.card == card && f.size == size && self.name(n) == name
        })
    }

    fn film(&self, n: usize) -> Option<&Film> {
        self.films[..self.n].get(n)
    }

    /// Film `n`'s card, its path there and its bytes.
    #[must_use]
    pub fn place(&self, n: usize) -> Option<(u8, &[u8], u64)> {
        let f = self.film(n)?;
        let at = usize::from(f.at);
        Some((f.card, &self.paths[at..at + usize::from(f.len)], f.size))
    }

    /// Its file's name.
    #[must_use]
    pub fn name(&self, n: usize) -> &[u8] {
        let Some(f) = self.film(n) else {
            return b"";
        };
        let at = usize::from(f.at);
        &self.paths[at + usize::from(f.name)..at + usize::from(f.len)]
    }

    /// What is known of it.
    #[must_use]
    pub fn known(&self, n: usize) -> Known {
        self.film(n).map_or(Known::NotYet, |f| f.known)
    }

    /// Film `n`'s name on the card; 0: no such film.
    #[must_use]
    pub fn key(&self, n: usize) -> u64 {
        self.film(n).map_or(0, |f| f.key)
    }

    /// Whether it plays and is to be looked at again for its small picture.
    #[must_use]
    pub fn again(&self, n: usize) -> bool {
        self.film(n).is_some_and(|f| f.again)
    }

    /// Whether it is known to play.
    #[must_use]
    pub fn plays(&self, n: usize) -> bool {
        matches!(self.known(n), Known::Plays(_))
    }

    /// Whether its picture is kept.
    #[must_use]
    pub fn has_picture(&self, n: usize) -> bool {
        self.film(n)
            .is_some_and(|f| f.slot > 0 && matches!(f.known, Known::Plays(_)))
    }

    /// Film `n` is the one seen last, from now on. Whether another was.
    pub fn seen(&mut self, n: usize) -> bool {
        let of = |f: &Film| match f.known {
            Known::Plays(a) => a.seen,
            _ => 0,
        };
        let others = self.films[..self.n].iter().enumerate();
        let top = others.filter(|o| o.0 != n).map(|o| of(o.1)).max();
        let top = top.unwrap_or(0);
        match self.films[..self.n].get_mut(n).map(|f| &mut f.known) {
            Some(Known::Plays(a)) if a.seen == 0 || a.seen <= top => {
                a.seen = top.saturating_add(1);
                self.version += 1;
                true
            }
            _ => false,
        }
    }

    /// The row of the film `at` places down from the one seen last: those
    /// seen, the latest first; those begun; the rest; what can't be played.
    /// By name where nothing else tells two apart.
    #[must_use]
    pub fn recent(&self, at: usize) -> Option<usize> {
        // (the smaller, the nearer to the first; a row's number its last part)
        let key = |r: usize| {
            let rank = match self.known(self.row(r).unwrap_or(0)) {
                Known::Plays(a) if a.seen > 0 => u32::from(u16::MAX - a.seen),
                Known::Plays(a) if a.place > 0 => 1 << 16,
                Known::No(_) => 3 << 16,
                _ => 2 << 16,
            };
            rank << 8 | r as u32
        };
        let mut last = None;
        for _ in 0..=at {
            last = (0..self.n)
                .map(key)
                .filter(|&k| last.is_none_or(|l| k > l))
                .min();
            last?;
        }
        last.map(|k| (k & 0xFF) as usize)
    }

    /// The first film in the order shown of which nothing is known, once
    /// both cards are walked and the kept list was asked.
    #[must_use]
    pub fn unknown(&self) -> Option<usize> {
        if self.walks().is_some() || self.matched < self.n {
            return None;
        }
        (0..self.n)
            .filter_map(|r| self.row(r))
            .find(|&k| self.known(k) == Known::NotYet || self.films[k].again)
    }

    /// Whether the kept list is still to be asked about films found
    /// ([`Self::recall`]): once, when the walk is over.
    #[must_use]
    pub const fn forgetful(&self) -> bool {
        self.walks().is_none() && self.matched < self.n
    }

    /// What the install's card keeps of the films found: its list read
    /// once, whole.
    #[optimize(size)]
    #[inline(never)]
    pub fn recall<D: BlockDevice>(&mut self, card: &mut D, start: u32) {
        self.matched = self.n;
        if self.large.key == 0 {
            self.large = crate::largepic::recall(card, start);
        }
        let Some(lba) = find(card, start) else {
            return;
        };
        for s in 0..LISTS {
            let mut b = [0; 512];
            if card.read_blocks(lba + LIST + s, &mut b).is_err() {
                return;
            }
            for (i, e) in b.as_chunks::<ENTRY>().0.iter().enumerate() {
                let key = u64::from_le_bytes([e[0], e[1], e[2], e[3], e[4], e[5], e[6], e[7]]);
                // (one file on both cards is known on both)
                for f in &mut self.films[..self.n] {
                    if key != 0 && f.key == key {
                        f.slot = (s as usize * (512 / ENTRY) + i + 1) as u16;
                        f.known = Known::read(e);
                    }
                }
            }
        }
        self.version += 1;
    }

    /// What was learned of film `n`, told to the list and to the card:
    /// with a film that plays, its small picture in `picture` ([`ROOM`]
    /// bytes, the last few of them no picture's).
    ///
    /// # Errors
    /// The card not writable, or no room on it: known until the next start.
    #[optimize(size)]
    #[inline(never)]
    pub fn keep<D: BlockDevice>(
        &mut self,
        card: &mut D,
        start: u32,
        n: usize,
        known: Known,
        picture: &[u8],
    ) -> Result<(), &'static str> {
        let mut known = known;
        if let (Known::Plays(a), Some(p)) = (&mut known, picture.get(..PICTURE_BYTES)) {
            a.tint = tint_of(p);
        }
        let Some(f) = self.films[..self.n].get_mut(n) else {
            return Ok(());
        };
        (f.known, f.slot, f.again) = (known, 0, false);
        let key = f.key;
        self.version += 1;
        let lba = kept_run(card, start, (FILE, BLOCKS), &head(), LIST..LIST + LISTS)?;
        let slot = self.slot_for(card, lba, key)?;
        if let (Known::Plays(_), Some(p)) = (known, picture.get(..ROOM)) {
            card.write_blocks(lba + LIST + LISTS + EACH * slot as u32, p)
                .map_err(|_| NOT_WRITABLE)?;
        }
        write_entry(card, lba, slot, &known.write(key))?;
        self.films[n].slot = slot as u16 + 1;
        Ok(())
    }

    /// No card holds a kept list (the install's own is out): nothing is
    /// known of the films found but what is learned from here on.
    pub const fn none_kept(&mut self) {
        self.matched = self.n;
    }

    /// What was learned of film `n`, until the next start alone: there is
    /// no card to keep it on.
    pub fn learned(&mut self, n: usize, known: Known) {
        if let Some(f) = self.films[..self.n].get_mut(n) {
            (f.known, f.slot, f.again) = (known, 0, false);
            self.version += 1;
        }
    }

    /// Film `n` can't be played for now: known until the cards are walked
    /// again, not kept. One that plays and was looked at for a better small
    /// picture plays all the same.
    pub fn know_not(&mut self, n: usize, why: Why) {
        if let Some(f) = self.films[..self.n].get_mut(n) {
            if core::mem::take(&mut f.again) {
                return;
            }
            f.known = Known::No(why);
            self.version += 1;
        }
    }

    /// Film `n` left at `place` (ms), for the next time; and what else has
    /// changed of it ([`Self::seen`]).
    ///
    /// # Errors
    /// The card not writable.
    pub fn left<D: BlockDevice>(
        &mut self,
        card: &mut D,
        start: u32,
        n: usize,
        place: u32,
    ) -> Result<(), &'static str> {
        let Some(f) = self.films[..self.n].get_mut(n) else {
            return Ok(());
        };
        let Known::Plays(a) = &mut f.known else {
            return Ok(());
        };
        a.place = place;
        self.rewrite(card, start, n)
    }

    /// Film `n`'s entry on the card as it is known now.
    #[inline(never)]
    fn rewrite<D: BlockDevice>(
        &self,
        card: &mut D,
        start: u32,
        n: usize,
    ) -> Result<(), &'static str> {
        let f = &self.films[n];
        let (Some(slot), entry) = (f.slot.checked_sub(1), f.known.write(f.key)) else {
            return Ok(());
        };
        let lba = find(card, start).ok_or("no kept films on this card")?;
        // Another card in the slot since: its films are its own.
        let (sector, at) = spot(lba, slot.into());
        let mut b = [0; 512];
        card.read_blocks(sector, &mut b).map_err(|_| NOT_READABLE)?;
        if b[at..at + 8] != entry[..8] {
            return Err("another card");
        }
        write_entry(card, lba, slot.into(), &entry)
    }

    /// Where `key` goes: its own slot, an empty one, or one of a film not
    /// in the list.
    fn slot_for<D: BlockDevice>(
        &self,
        card: &mut D,
        lba: u32,
        key: u64,
    ) -> Result<usize, &'static str> {
        let (mut empty, mut other) = (None, None);
        for s in 0..LISTS {
            let mut b = [0; 512];
            card.read_blocks(lba + LIST + s, &mut b)
                .map_err(|_| NOT_READABLE)?;
            for (i, e) in b.as_chunks::<ENTRY>().0.iter().enumerate() {
                let at = s as usize * (512 / ENTRY) + i;
                let k = u64::from_le_bytes([e[0], e[1], e[2], e[3], e[4], e[5], e[6], e[7]]);
                if k == key {
                    return Ok(at);
                }
                if k == 0 {
                    empty = empty.or(Some(at));
                } else if other.is_none() && self.films[..self.n].iter().all(|f| f.key != k) {
                    other = Some(at);
                }
            }
        }
        if let Some(at) = empty {
            return Ok(at);
        }
        let at = other.ok_or("no slot free")?;
        write_entry(card, lba, at, &[0; ENTRY])?;
        Ok(at)
    }

    /// Film `n`'s small picture read into `out` ([`ROOM`] bytes) from the
    /// install's card.
    ///
    /// # Errors
    /// None kept, or the card not readable.
    pub fn picture<D: BlockDevice>(
        &mut self,
        card: &mut D,
        start: u32,
        n: usize,
        out: &mut [u8],
    ) -> Result<usize, &'static str> {
        let slot = self.film(n).map_or(0, |f| f.slot);
        if !self.has_picture(n) {
            return Err("no picture kept");
        }
        let lba = find(card, start).ok_or("no kept films on this card")?;
        let out = out.get_mut(..ROOM).ok_or("no room")?;
        card.read_blocks(lba + LIST + LISTS + EACH * (u32::from(slot) - 1), out)
            .map_err(|_| NOT_READABLE)?;
        // Kept before films had a tint: worked out this once.
        // A dark one is no picture: its film is looked at again, once (what
        // is learned from then on has a tint, however dark it stays).
        let small = &out[..PICTURE_BYTES];
        if let Some(f) = self.films[..self.n].get_mut(n)
            && let Known::Plays(a) = &mut f.known
            && a.tint == 0
        {
            if dull(small) {
                f.again = true;
                return Ok(PICTURE_BYTES);
            }
            a.tint = tint_of(&out[..PICTURE_BYTES]);
            self.version += 1;
            // (not written: worked out again after the next start)
            let _ = self.rewrite(card, start, n);
        }
        Ok(PICTURE_BYTES)
    }
}

const NOT_READABLE: &str = "the card not readable";
const NOT_WRITABLE: &str = "the card not writable";

/// Slot `slot`'s sector and its place there.
const fn spot(lba: u32, slot: usize) -> (u32, usize) {
    let per = 512 / ENTRY;
    (lba + LIST + (slot / per) as u32, slot % per * ENTRY)
}

fn write_entry<D: BlockDevice>(
    card: &mut D,
    lba: u32,
    slot: usize,
    entry: &[u8; ENTRY],
) -> Result<(), &'static str> {
    let (sector, at) = spot(lba, slot);
    let mut b = [0; 512];
    card.read_blocks(sector, &mut b).map_err(|_| NOT_READABLE)?;
    b[at..at + ENTRY].copy_from_slice(entry);
    card.write_blocks(sector, &b).map_err(|_| NOT_WRITABLE)
}

fn head() -> [u8; 512] {
    let mut h = [0; 512];
    h[..16].copy_from_slice(&MAGIC);
    h
}

fn find<D: BlockDevice>(card: &mut D, start: u32) -> Option<u32> {
    crate::coverart::find_run(card, start, (FILE, BLOCKS), &head())
}

#[cfg(test)]
#[path = "films_tests.rs"]
pub(crate) mod tests;
