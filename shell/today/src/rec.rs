//! The screen recorder's ring and card file (R554, docs/design/screen-capture.md
//! "On the X51v"): the recording (`rp_capture`) goes into a ring in the
//! RAM pool and out to a card file in whole sectors as it goes, into one
//! free run found ahead of time while the screen is still ([`Ahead`],
//! R573: starting costs no search), claimed whole as the recording starts
//! ([`claim`], R578: nothing written meanwhile can take its clusters) and
//! cut to its real length at the stop ([`finish`]): a reset part way
//! leaves the file with what was recorded (LegacySync plays it to its last
//! whole record) and the rest of its run allocated until it is deleted.
//!
//! **Rule 0:** Windows Mobile had no recorder; Android's and iOS's encode
//! video on a hardware encoder and write MP4 through the file system's
//! cache, appending cluster by cluster. The X51v has no encoder and every
//! FAT append rewrites the FAT and the directory entry: ours records the
//! draw lists (~3 KB a second, screen-capture.md's measurements) and
//! writes them straight into sectors already reserved, so a recording's
//! card writes are data only, a few a second, made while the screen is
//! still (the ring holds what a busy moment makes until then).

use rp_capture::Sink;
use rp_fat::{AnyVolume, Error, Staged};
use rp_hal_api::BlockDevice;

/// The ring: 224 KiB (a minute of a busy screen's frames, or the first
/// pictures' definitions, held until the screen is still).
pub const RING: usize = 224 * 1024;
/// What the full ring writes to make room, in one card command.
const FULL: usize = 32 * 1024;

/// A station's sound on its way into the ring: 32 KiB, over a second of a
/// 192K station with the loop away (an app opening), out of the ring's 256
/// so that recording a station takes no more RAM.
pub const TAP: usize = 32 * 1024;

/// The card's sector.
const SECTOR: usize = 512;

/// What goes to the link at once (one frame of its seal).
const PIECE: usize = 512;
/// A stream's ring this full (R827): the screen's frames wait for the link,
/// the room left is for what can't be made again (its events, the layers).
pub const FULL_ENOUGH: usize = RING / 4 * 3;

/// The words of the RAM pool the recorder takes: its working room
/// (`rp_capture::Room`, ~33 KB) and the ring.
pub const WORDS: usize = (rp_capture::ROOM_BUF + rp_capture::ROOM_OUT + RING + TAP) / 4
    + rp_capture::lz::TABLE / 2
    + rp_capture::PIC_ROOM;

/// The run reserved for a recording, tried largest first (a card with no
/// free run that long tries the next): 64 MiB is about five hours of a
/// busy screen's frames after its definitions.
pub const RESERVE: [usize; 4] = [64 << 20, 16 << 20, 4 << 20, 1 << 20];

/// The run for an old program's tape: Heretic filled 64 MiB in minutes and
/// Wolfenstein 41 in 95 s (2026-12-30, before they were packed). What isn't
/// used goes back to the card after the game.
const TAPE_RESERVE: [usize; 5] = [512 << 20, 128 << 20, 32 << 20, 4 << 20, 1 << 20];

/// The folder recordings go in, at the card's root.
pub const FOLDER: &str = "Recordings";

/// The pool's words split into the recorder's room, the ring and the
/// station's [`TAP`].
#[must_use]
#[optimize(size)]
pub fn carve(words: &mut [u32]) -> Option<(rp_capture::Room<'_>, &mut [u8], &mut [u8])> {
    let (pics, rest) = words.split_at_mut_checked(rp_capture::PIC_ROOM)?;
    let (table, rest) = rest.split_at_mut_checked(rp_capture::lz::TABLE / 2)?;
    let table = rp_hal_mem::bytes_as_pixels_mut(rp_hal_mem::words_as_bytes_mut(table))?;
    let bytes = rp_hal_mem::words_as_bytes_mut(rest);
    let (buf, rest) = bytes.split_at_mut_checked(rp_capture::ROOM_BUF)?;
    let (out, ring) = rest.split_at_mut_checked(rp_capture::ROOM_OUT)?;
    let (ring, tap) = ring.split_at_mut_checked(RING)?;
    (tap.len() >= TAP).then_some((
        rp_capture::Room {
            buf,
            out,
            table,
            pics,
        },
        ring,
        &mut tap[..TAP],
    ))
}

/// A recording's file name: `Screen Recording 2026-12-06 140533.rpcap`
/// (Windows 11's own recordings' pattern, so they sort by time beside
/// them).
#[must_use]
#[optimize(size)]
pub fn name(year: i64, month: u8, day: u8, h: u8, m: u8, s: u8) -> [u8; 64] {
    let mut out = [0u8; 64];
    let mut n = 0;
    let mut put = |b: &[u8]| {
        out[n..n + b.len()].copy_from_slice(b);
        n += b.len();
    };
    put(FOLDER.as_bytes());
    put(b"/Screen Recording ");
    let d = |v: u32, w: usize| {
        let mut b = [b'0'; 4];
        let mut v = v;
        for i in (0..w).rev() {
            b[i] = b'0' + (v % 10) as u8;
            v /= 10;
        }
        b
    };
    put(&d(year.clamp(0, 9999) as u32, 4));
    put(b"-");
    put(&d(u32::from(month), 2)[..2]);
    put(b"-");
    put(&d(u32::from(day), 2)[..2]);
    put(b" ");
    for v in [h, m, s] {
        put(&d(u32::from(v), 2)[..2]);
    }
    put(b".rpcap");
    out
}

/// The game's hand-over (R570): a recording running when a game starts
/// writes this file in the port's folder (`ports/runner`: its `FOLDER`
/// and `DEMO_FILE`), and the runner, at its start, adds its words to the
/// game's command line and removes it: `-rpdemo <name>`, the engine's own
/// demo recorded beside the screen recording.
pub const GAME_DEMO_FILE: &str = "rp-xash/demo.txt";

/// The game's demo's name for recording `name` ([`name`]):
/// `rec-YYYYMMDD-HHMMSS`, one word (the engine's console splits a
/// command at spaces), the same time as the recording's so the two are
/// found together. `games`: how many the recording has been through already;
/// each after the first has a letter more (`b`, `c`, ...), or it would be
/// written over the one before. Its length is the second value; `None` if
/// `name` has not its fourteen digits, or past `z`.
#[must_use]
#[optimize(size)]
pub fn demo_name(name: &[u8; 64], games: u8) -> Option<([u8; 24], usize)> {
    let mut digits = [0u8; 14];
    let mut n = 0;
    for &b in name.iter().skip(FOLDER.len()) {
        if b.is_ascii_digit() {
            if n == digits.len() {
                return None;
            }
            digits[n] = b;
            n += 1;
        }
    }
    if n != digits.len() {
        return None;
    }
    let mut out = [0u8; 24];
    out[..4].copy_from_slice(b"rec-");
    out[4..12].copy_from_slice(&digits[..8]);
    out[12] = b'-';
    out[13..19].copy_from_slice(&digits[8..]);
    if games == 0 {
        return Some((out, 19));
    }
    out[19] = b'a' + games;
    (games < 26).then_some((out, 20))
}

/// An old program's tape (R1351) beside the recording it was made in: its
/// path from [`demo_name`]'s word.
#[must_use]
#[optimize(size)]
pub fn tape_path(word: &[u8]) -> Option<([u8; 40], usize)> {
    let mut out = [0; 40];
    let mut n = 0;
    for part in [FOLDER.as_bytes(), b"/", word, b".rpop"] {
        out.get_mut(n..n + part.len())?.copy_from_slice(part);
        n += part.len();
    }
    Some((out, n))
}

/// The tape a game's hand-over ([`GAME_DEMO_FILE`]) asks for, claimed on the
/// card: its first block and how many. The hand-over is taken away: a port
/// started next would record by it.
#[inline(never)]
#[optimize(size)]
pub fn tape_claimed<D: BlockDevice>(
    card: &mut D,
    start: u32,
    scratch: &mut [u8],
) -> Option<(u32, u32)> {
    let (mut said, mut n) = ([0u8; 40], 0);
    let mut vol = AnyVolume::mount(&mut *card, start).ok()?;
    vol.read_range(GAME_DEMO_FILE, 0, 40, scratch, &mut |b| {
        if let Some(to) = said.get_mut(n..n + b.len()) {
            to.copy_from_slice(b);
            n += b.len();
        }
    })
    .ok()?;
    vol.remove(GAME_DEMO_FILE).ok()?;
    let word = said[..n].strip_prefix(b"-rpdemo ")?.trim_ascii();
    let (path, len) = tape_path(word)?;
    let path = core::str::from_utf8(&path[..len]).ok()?;
    let mut st = claim_of(&mut *card, start, path, (None, &TAPE_RESERVE), scratch).ok()?;
    // (an old first block there is no recording of ours)
    piece(&mut *card, start, (&mut st, path), 0, &[0; 512]).then_some((st.lba, st.sectors))
}

/// That tape cut to what the program wrote, after it: its bytes. One with
/// nothing on it is taken away.
#[inline(never)]
#[optimize(size)]
pub fn tape_cut<D: BlockDevice>(
    card: &mut D,
    start: u32,
    word: &[u8],
    scratch: &mut [u8],
) -> Option<u32> {
    let (path, len) = tape_path(word)?;
    let path = core::str::from_utf8(&path[..len]).ok()?;
    let (mut head, mut n) = ([0u8; 8], 0);
    let mut vol = AnyVolume::mount(&mut *card, start).ok()?;
    vol.read_range(path, 0, 8, scratch, &mut |b| {
        if let Some(to) = head.get_mut(n..n + b.len()) {
            to.copy_from_slice(b);
            n += b.len();
        }
    })
    .ok()?;
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    if head[..4] != TAPE_HEAD || len == 0 {
        let _ = vol.remove(path);
        return Some(0);
    }
    let all = len.checked_add(512)?;
    vol.truncate_in(path, all, scratch).ok()?;
    Some(all)
}

/// What an old program's tape starts with (`rp_ce_load::sys::tape::reel`).
const TAPE_HEAD: [u8; 4] = *b"RPOU";

/// [`name`]'s bytes as the path (its zeros left off).
#[must_use]
#[inline(never)]
#[optimize(size)]
pub fn path(name: &[u8; 64]) -> &str {
    let n = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    core::str::from_utf8(&name[..n]).unwrap_or(FOLDER)
}

/// The run for the next recording looked for ahead of time (R573), a few
/// FAT sectors a still pass: the search, the size it is on (its place in
/// [`RESERVE`]), the run found, or the card has none even 1 MiB long.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ahead {
    search: Option<rp_fat::RunSearch>,
    size: usize,
    found: Option<Staged>,
    none: bool,
}

impl Ahead {
    /// None looked for yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            search: None,
            size: 0,
            found: None,
            none: false,
        }
    }

    /// Whether a run is ready (or none can be).
    #[must_use]
    pub const fn settled(&self) -> bool {
        self.found.is_some() || self.none
    }

    /// One step: at most `sectors` of the FAT (or bitmap) looked at.
    /// Whether the card was read.
    #[inline(never)]
    #[optimize(size)]
    pub fn step<D: BlockDevice>(
        &mut self,
        card: D,
        start: u32,
        sectors: u32,
        scratch: &mut [u8],
    ) -> bool {
        if self.settled() {
            return false;
        }
        let Ok(mut vol) = AnyVolume::mount(card, start) else {
            self.none = true;
            return false;
        };
        let size = RESERVE[self.size.min(RESERVE.len() - 1)];
        let s = self.search.get_or_insert(rp_fat::RunSearch::new(size));
        match vol.search_step(s, sectors, scratch) {
            Ok(Some(st)) => self.found = Some(st),
            Ok(None) => {}
            Err(Error::Fragmented | Error::NoRoom) if self.size + 1 < RESERVE.len() => {
                self.size += 1;
                self.search = None;
            }
            Err(_) => self.none = true,
        }
        true
    }

    /// The run found (if any), the search started again for the next.
    pub fn take(&mut self) -> Option<Staged> {
        let f = self.found.take();
        *self = Self::new();
        f
    }
}

/// The recording's file at `path` claimed whole at its start: the run
/// found ahead ([`Ahead`]) if it is still free (the commit checks), else
/// one found now ([`stage`]'s sizes); linked at once at the run's full
/// length, so a file written while it records goes elsewhere (R578).
///
/// # Errors
/// The card's, or [`Error::Fragmented`]: no free run even 1 MiB long.
#[inline(never)]
#[optimize(size)]
pub fn claim<D: BlockDevice>(
    card: D,
    start: u32,
    path: &str,
    ahead: Option<Staged>,
    scratch: &mut [u8],
) -> Result<Staged, Error> {
    claim_of(card, start, path, (ahead, &RESERVE), scratch)
}

/// [`claim`] with the lengths to try, the longest first.
#[inline(never)]
#[optimize(size)]
fn claim_of<D: BlockDevice>(
    card: D,
    start: u32,
    path: &str,
    (ahead, lengths): (Option<Staged>, &[usize]),
    scratch: &mut [u8],
) -> Result<Staged, Error> {
    let mut vol = AnyVolume::mount(card, start)?;
    if let Some(st) = ahead {
        match vol.commit(path, st, scratch) {
            Ok(_) => return Ok(st),
            // Taken since it was found: one looked for now.
            Err(Error::Fragmented) => {}
            Err(e) => return Err(e),
        }
    }
    let mut last = Error::Fragmented;
    for &bytes in lengths {
        match vol.stage(path, bytes, scratch) {
            Ok(st) => {
                vol.commit(path, st, scratch)?;
                return Ok(st);
            }
            Err(e @ (Error::Fragmented | Error::NoRoom)) => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// A claimed recording cut to the `len` bytes it wrote (the rest of its
/// run freed).
///
/// # Errors
/// The card's.
#[inline(never)]
#[optimize(size)]
pub fn finish<D: BlockDevice>(
    card: D,
    start: u32,
    path: &str,
    len: usize,
    scratch: &mut [u8],
) -> Result<(), Error> {
    let len = u32::try_from(len).unwrap_or(u32::MAX);
    AnyVolume::mount(card, start)?.truncate_in(path, len, scratch)
}

/// A free run reserved for a recording at `path` (its folder made if
/// missing), the largest of [`RESERVE`] the card has.
///
/// # Errors
/// The card's, or [`Error::Fragmented`]: no free run even 1 MiB long.
#[inline(never)]
#[optimize(size)]
pub fn stage<D: BlockDevice>(
    card: D,
    start: u32,
    path: &str,
    scratch: &mut [u8],
) -> Result<Staged, Error> {
    let mut vol = AnyVolume::mount(card, start)?;
    let mut last = Error::Fragmented;
    for bytes in RESERVE {
        match vol.stage(path, bytes, scratch) {
            Ok(s) => return Ok(s),
            Err(e @ (Error::Fragmented | Error::NoRoom)) => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// Whether a file is at `path` (a recording's name is never reused).
#[inline(never)]
#[optimize(size)]
pub fn taken<D: BlockDevice>(card: D, start: u32, path: &str) -> bool {
    AnyVolume::mount(card, start).is_ok_and(|mut v| !matches!(v.extent(path), Err(Error::NotFound)))
}

/// Whole sectors of a claimed recording from its sector `at`, twice if
/// the card says no.
///
/// Iterate: a stage is refused once anything else changed the card, which
/// is right for clusters still free and wrong for a file's own. A program's
/// install (or a file renamed) ended the recording it was in (R1462, on the
/// X51v 2026-12-30). The directory is asked once where the file lies now,
/// and only one that is gone or moved is refused.
#[inline(never)]
#[optimize(size)]
pub fn piece<D: BlockDevice>(
    card: D,
    start: u32,
    (s, path): (&mut Staged, &str),
    at: u32,
    data: &[u8],
) -> bool {
    let Ok(mut v) = AnyVolume::mount(card, start) else {
        return false;
    };
    if s.stale() {
        match v.extent(path).ok().and_then(|now| s.still(now)) {
            Some(now) => *s = now,
            None => return false,
        }
    }
    v.stage_write(s, at, data).is_ok() || v.stage_write(s, at, data).is_ok()
}

/// A saved recording deleted (the banner's DELETE).
#[inline(never)]
#[optimize(size)]
pub fn remove<D: BlockDevice>(card: D, start: u32, path: &str) -> bool {
    AnyVolume::mount(card, start).is_ok_and(|mut v| v.remove(path).is_ok())
}

/// A window's backdrop as `rp_capture::event::BACKDROP`'s bytes and their
/// count (none: 0): its tint, light, style (its place in
/// `rp_app::aurora::Style::ALL`), contrast.
#[must_use]
#[optimize(size)]
pub fn backdrop_bytes(b: Option<rp_app::aurora::Backdrop>) -> ([u8; 8], usize) {
    let mut d = [0u8; 8];
    let Some(b) = b else { return (d, 0) };
    let style = rp_app::aurora::Style::ALL
        .iter()
        .position(|&s| s == b.style)
        .unwrap_or(0) as u8;
    d[..4].copy_from_slice(&b.tint.to_le_bytes());
    d[4] = u8::from(b.light);
    d[5] = style;
    d[6] = b.lightness;
    // The streaks' strength (R560; seven bytes before it: 50).
    d[7] = b.streaks;
    (d, 8)
}

/// The ring: what the recorder has made, written out to the card's
/// reserved run in whole sectors.
pub struct Ring<'a> {
    buf: &'a mut [u8],
    /// Bytes made so far.
    head: u64,
    /// Bytes written to the card (whole sectors).
    done: u64,
    /// The run reserved, bytes.
    cap: u64,
    failed: bool,
}

/// A card write: the run's sector and whole sectors; false if refused.
pub type Write<'w> = &'w mut dyn FnMut(u32, &[u8]) -> bool;

/// The ring as the recorder's [`Sink`]: what doesn't fit is written to
/// the card first.
pub struct ToCard<'r, 'a, 'w> {
    /// The ring.
    pub ring: &'r mut Ring<'a>,
    /// The card.
    pub write: Write<'w>,
}

impl Sink for ToCard<'_, '_, '_> {
    #[optimize(size)]
    fn put(&mut self, b: &[u8]) {
        self.ring.put(b, self.write);
    }
}

impl<'a> Ring<'a> {
    /// Emptied for a new recording into a run of `cap` bytes.
    #[optimize(size)]
    pub fn reset(&mut self, cap: usize) {
        self.head = 0;
        self.done = 0;
        self.cap = cap as u64;
        self.failed = false;
    }

    /// An empty ring over `buf` (whole sectors) for a run of `cap` bytes.
    #[must_use]
    #[optimize(size)]
    pub fn new(buf: &'a mut [u8], cap: usize) -> Self {
        let len = buf.len() / SECTOR * SECTOR;
        Self {
            buf: &mut buf[..len],
            head: 0,
            done: 0,
            cap: cap as u64,
            failed: false,
        }
    }

    /// Bytes made so far (the file's length).
    #[must_use]
    pub const fn len(&self) -> u64 {
        self.head
    }

    /// Nothing made yet.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.head == 0
    }

    /// Emptied for a stream over the link (R827): no end but the link's.
    pub fn stream(&mut self) {
        self.reset(usize::MAX);
    }

    /// The stream goes on from its byte `at` (the other end has those
    /// before it): `false` when that byte was never made, never sent, or is
    /// written over.
    #[optimize(size)]
    pub fn back_to(&mut self, at: u64) -> bool {
        let there = !self.failed && at <= self.done && self.head - at <= self.buf.len() as u64;
        if there {
            self.done = at;
        }
        there
    }

    /// Up to `most` bytes given to the link in pieces it takes whole or not
    /// at all: how many it took.
    #[optimize(size)]
    pub fn give(&mut self, tell: &mut dyn FnMut(&[u8]) -> bool, most: usize) -> usize {
        let r = self.buf.len() as u64;
        let mut went = 0;
        while went < most && self.done < self.head {
            let at = (self.done % r) as usize;
            let n = (self.head - self.done)
                .min(r - at as u64)
                .min(PIECE as u64)
                .min((most - went) as u64) as usize;
            if !tell(&self.buf[at..at + n]) {
                break;
            }
            self.done += n as u64;
            went += n;
        }
        went
    }

    /// Bytes given out so far.
    #[must_use]
    pub const fn sent(&self) -> u64 {
        self.done
    }

    /// Bytes not yet on the card.
    #[must_use]
    pub const fn pending(&self) -> u64 {
        self.head - self.done
    }

    /// A write was refused or the run is full: the recording stops (what
    /// is on the card is kept).
    #[must_use]
    pub const fn failed(&self) -> bool {
        self.failed
    }

    /// Whether the run has less than `margin` bytes left.
    #[must_use]
    pub const fn nearly_full(&self, margin: u64) -> bool {
        self.head + margin >= self.cap
    }

    #[optimize(size)]
    fn put(&mut self, mut b: &[u8], w: Write<'_>) {
        if self.failed {
            return;
        }
        if self.head + b.len() as u64 > self.cap {
            self.failed = true;
            return;
        }
        let r = self.buf.len() as u64;
        while !b.is_empty() {
            let free = r - (self.head - self.done);
            if free == 0 {
                // (R1075: it was one sector, 7 ms each on the card, 2.9 s
                // for the fonts of one frame, today-0272)
                if !self.flush(w, FULL) {
                    return;
                }
                continue;
            }
            let at = (self.head % r) as usize;
            let n = b.len().min(free as usize).min(self.buf.len() - at);
            self.buf[at..at + n].copy_from_slice(&b[..n]);
            self.head += n as u64;
            b = &b[n..];
        }
    }

    /// Up to `most` bytes (whole sectors, at least one if any is whole)
    /// written to the card. False if a write was refused.
    #[optimize(size)]
    pub fn flush(&mut self, w: Write<'_>, most: usize) -> bool {
        if self.failed {
            return false;
        }
        let r = self.buf.len() as u64;
        let whole = self.head / SECTOR as u64 * SECTOR as u64;
        let mut left = (most.max(SECTOR) / SECTOR * SECTOR) as u64;
        while self.done < whole && left > 0 {
            let at = (self.done % r) as usize;
            let n = (whole - self.done).min(r - at as u64).min(left) as usize;
            let sector = (self.done / SECTOR as u64) as u32;
            if !w(sector, &self.buf[at..at + n]) {
                self.failed = true;
                return false;
            }
            self.done += n as u64;
            left -= n as u64;
        }
        true
    }

    /// Everything written so far on the card for a recording that goes
    /// on (R570: a game is about to take the machine and may not give it
    /// back): the whole sectors flushed, the last part-sector written
    /// padded with zeros but kept, so the bytes after it complete it and
    /// it is written again whole. False if a write was refused.
    #[optimize(size)]
    pub fn sync(&mut self, w: Write<'_>) -> bool {
        if !self.flush(w, usize::MAX) {
            return false;
        }
        let n = (self.head - self.done) as usize;
        if n > 0 {
            let at = (self.done % self.buf.len() as u64) as usize;
            let mut last = [0u8; SECTOR];
            last[..n].copy_from_slice(&self.buf[at..at + n]);
            if !w((self.done / SECTOR as u64) as u32, &last) {
                self.failed = true;
                return false;
            }
        }
        true
    }

    /// Everything written, the last sector padded with zeros. False if a
    /// write was refused.
    #[optimize(size)]
    pub fn finish(&mut self, w: Write<'_>) -> bool {
        if !self.flush(w, usize::MAX) {
            return false;
        }
        let n = (self.head - self.done) as usize;
        if n > 0 {
            let at = (self.done % self.buf.len() as u64) as usize;
            let mut last = [0u8; SECTOR];
            last[..n].copy_from_slice(&self.buf[at..at + n]);
            if !w((self.done / SECTOR as u64) as u32, &last) {
                self.failed = true;
                return false;
            }
            self.done = self.head;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_writes_whole_sectors_in_order_and_pads_the_last() {
        let mut card = vec![0xEEu8; 64 * 1024];
        let mut writes = 0;
        let mut w = |at: u32, d: &[u8]| {
            assert_eq!(d.len() % 512, 0, "whole sectors");
            let a = at as usize * 512;
            card[a..a + d.len()].copy_from_slice(d);
            writes += 1;
            true
        };
        let mut buf = vec![0u8; 2048];
        let mut ring = Ring::new(&mut buf, 64 * 1024);
        let mut want = Vec::new();
        for k in 0..300u32 {
            // Pieces of every size, some past the ring (written through).
            let piece: Vec<u8> = (0..(k * 37) % 3000).map(|i| (i ^ k) as u8).collect();
            ToCard {
                ring: &mut ring,
                write: &mut w,
            }
            .put(&piece);
            want.extend_from_slice(&piece);
            if want.len() > 40_000 {
                break;
            }
            if k % 7 == 0 {
                assert!(ring.flush(&mut w, 1024));
            }
            assert!(ring.pending() <= 2048);
        }
        assert!(ring.finish(&mut w));
        assert!(!ring.failed());
        assert_eq!(ring.len() as usize, want.len());
        let _ = writes;
        assert_eq!(&card[..want.len()], &want[..]);
        let end = want.len().div_ceil(512) * 512;
        assert!(card[want.len()..end].iter().all(|&b| b == 0), "padded");
        assert!(card[end..].iter().all(|&b| b == 0xEE), "nothing past it");
    }

    /// R1075: more than the ring holds, all at once (a frame's fonts, 412
    /// KB, today-0272: 376 commands of one sector, 2.9 s): a few commands
    /// of a good size, not one a sector.
    #[test]
    fn a_full_ring_writes_big_pieces_never_a_sector_at_a_time() {
        let mut card = vec![0u8; 512 * 1024];
        let mut writes = 0;
        let mut w = |at: u32, d: &[u8]| {
            let a = at as usize * 512;
            card[a..a + d.len()].copy_from_slice(d);
            writes += 1;
            true
        };
        let mut buf = vec![0u8; RING];
        let mut ring = Ring::new(&mut buf, 512 * 1024);
        let want: Vec<u8> = (0..412 * 1024u32).map(|i| (i % 251) as u8).collect();
        for glyph in want.chunks(90) {
            ToCard {
                ring: &mut ring,
                write: &mut w,
            }
            .put(glyph);
        }
        assert!(ring.finish(&mut w));
        assert_eq!(&card[..want.len()], &want[..]);
        assert!(writes <= 412 / 32 + 4, "{writes} commands");
    }

    /// R827: a stream cut and taken up again holds every byte once, from
    /// wherever the other end says it is; a byte written over since, or one
    /// never sent, begins it anew.
    #[test]
    fn a_stream_goes_on_from_the_byte_the_other_end_has() {
        let mut buf = vec![0u8; 4096];
        let mut ring = Ring::new(&mut buf, 0);
        ring.stream();
        let put = |ring: &mut Ring<'_>, b: &[u8]| {
            ToCard {
                ring,
                write: &mut |_, _| false,
            }
            .put(b);
        };
        let all: Vec<u8> = (0..9000u32).map(|i| (i % 253) as u8).collect();
        let mut got: Vec<u8> = Vec::new();
        put(&mut ring, &all[..3000]);
        // (a link that takes two pieces, then no more)
        let mut left = 2;
        let mut some = |b: &[u8]| {
            let ok = left > 0;
            if ok {
                left -= 1;
                got.extend_from_slice(b);
            }
            ok
        };
        assert_eq!(ring.give(&mut some, 10_000), 1024);
        // cut: the last piece never came
        got.truncate(700);
        assert!(!ring.back_to(1025), "never sent");
        assert!(ring.back_to(700));
        put(&mut ring, &all[3000..4700]);
        let mut rest = |b: &[u8]| {
            got.extend_from_slice(b);
            true
        };
        assert_eq!(ring.give(&mut rest, usize::MAX), 4000);
        assert!(!ring.back_to(603), "written over");
        put(&mut ring, &all[4700..8000]);
        assert_eq!(ring.give(&mut rest, usize::MAX), 3300);
        assert_eq!(got, all[..8000]);
        // more than it holds and nobody takes it: it is over, never wrong
        put(&mut ring, &[1; 5000]);
        assert!(ring.failed() && !ring.back_to(8000));
        ring.stream();
        assert!(!ring.failed() && ring.is_empty());
    }

    #[test]
    fn a_recording_s_demo_is_named_by_its_time_in_one_word() {
        let n = name(2026, 12, 7, 1, 5, 9);
        let (d, len) = demo_name(&n, 0).unwrap();
        assert_eq!(&d[..len], b"rec-20261207-010509");
        // the next games in the same recording
        let (d, len) = demo_name(&n, 1).unwrap();
        assert_eq!(&d[..len], b"rec-20261207-010509b");
        assert!(demo_name(&n, 25).is_some() && demo_name(&n, 26).is_none());
        // Not one of ours: no name.
        let mut odd = [0u8; 64];
        odd[..20].copy_from_slice(b"Recordings/odd.rpcap");
        assert_eq!(demo_name(&odd, 0), None);
    }

    /// R570: a recording synced as a game takes the machine holds every
    /// byte so far on the card (its last part-sector padded), and one that
    /// goes on after the game completes that sector: the card is the
    /// whole recording, the sync's padding nowhere in it.
    #[test]
    fn a_ring_synced_for_a_game_and_written_on_after_holds_every_byte() {
        let card = core::cell::RefCell::new(vec![0xEEu8; 64 * 1024]);
        let mut w = |at: u32, d: &[u8]| {
            assert_eq!(d.len() % 512, 0, "whole sectors");
            let a = at as usize * 512;
            card.borrow_mut()[a..a + d.len()].copy_from_slice(d);
            true
        };
        let mut buf = vec![0u8; 2048];
        let mut ring = Ring::new(&mut buf, 64 * 1024);
        let before: Vec<u8> = (0..1_700u32).map(|i| (i * 7) as u8).collect();
        ToCard {
            ring: &mut ring,
            write: &mut w,
        }
        .put(&before);
        assert!(ring.sync(&mut w));
        assert_eq!(
            &card.borrow()[..1_700],
            &before[..],
            "all of it before the game"
        );
        assert!(
            card.borrow()[1_700..2_048].iter().all(|&b| b == 0),
            "the sync's padding"
        );
        let after: Vec<u8> = (0..900u32).map(|i| (i * 13 + 5) as u8).collect();
        ToCard {
            ring: &mut ring,
            write: &mut w,
        }
        .put(&after);
        assert!(ring.finish(&mut w));
        let mut want = before.clone();
        want.extend_from_slice(&after);
        assert_eq!(
            &card.borrow()[..want.len()],
            &want[..],
            "the sector completed"
        );
        assert_eq!(ring.len() as usize, want.len());
    }

    #[test]
    fn a_full_run_or_a_refused_write_stops_the_ring() {
        let mut buf = vec![0u8; 1024];
        let mut ring = Ring::new(&mut buf, 1500);
        let mut ok = |_: u32, _: &[u8]| true;
        ToCard {
            ring: &mut ring,
            write: &mut ok,
        }
        .put(&[1; 1400]);
        assert!(!ring.failed() && ring.nearly_full(200));
        ToCard {
            ring: &mut ring,
            write: &mut ok,
        }
        .put(&[1; 200]);
        assert!(ring.failed(), "past the run");
        let mut buf = vec![0u8; 1024];
        let mut ring = Ring::new(&mut buf, 1 << 20);
        let mut no = |_: u32, _: &[u8]| false;
        ToCard {
            ring: &mut ring,
            write: &mut no,
        }
        .put(&[1; 3000]);
        assert!(ring.failed(), "the card refused");
    }

    #[test]
    fn the_pool_carves_into_a_whole_room_and_its_names_sort() {
        let mut words = vec![0u32; WORDS];
        let (room, ring, tap) = carve(&mut words).expect("carved");
        assert_eq!((ring.len(), tap.len()), (RING, TAP));
        let mut file = Vec::new();
        struct V<'a>(&'a mut Vec<u8>);
        impl Sink for V<'_> {
            fn put(&mut self, b: &[u8]) {
                self.0.extend_from_slice(b);
            }
        }
        assert!(rp_capture::Recorder::new(room, b"t", 0, &mut V(&mut file)).is_some());
        assert_eq!(
            path(&name(2026, 12, 6, 14, 5, 33)),
            "Recordings/Screen Recording 2026-12-06 140533.rpcap"
        );
    }

    /// A card as the emulator's and a fresh X51v's: 16 MiB, the icon pack
    /// and nothing else (no `Recordings` folder yet).
    struct Card(std::vec::Vec<u8>);

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), rp_hal_api::BlockError> {
            let o = lba as usize * 512;
            let src = self
                .0
                .get(o..o + buf.len())
                .ok_or(rp_hal_api::BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), rp_hal_api::BlockError> {
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(rp_hal_api::BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }

    fn fresh_card() -> (Card, u32) {
        let pack = std::vec![7u8; 1_408_989];
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 16 * 1024 * 1024 / 512,
            sectors_per_cluster: 8,
            files: &[rp_fat::format::Entry {
                name: "RPIC0A.PAK",
                data: &pack,
            }],
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        (Card(img), start)
    }

    fn read(c: &mut Card, start: u32, p: &str) -> std::vec::Vec<u8> {
        let mut back = std::vec::Vec::new();
        AnyVolume::mount(c, start)
            .unwrap()
            .read_range(p, 0, u64::MAX, &mut [0u8; 4096], &mut |b| {
                back.extend_from_slice(b);
            })
            .unwrap();
        back
    }

    /// R1351: an old program's tape asked for by the hand-over, claimed,
    /// written by the program's own blocks, and cut to what its head says;
    /// one with nothing on it goes, and no hand-over is no tape.
    #[test]
    fn an_old_programs_tape_is_claimed_and_cut() {
        let (mut c, start) = fresh_card();
        let mut scratch = std::vec![0u8; 32 * 1024];
        assert!(tape_claimed(&mut c, start, &mut scratch).is_none());
        let word = b"rec-20261228-150000";
        let tape = "Recordings/rec-20261228-150000.rpop";
        for wrote in [true, false] {
            let mut vol = AnyVolume::mount(&mut c, start).unwrap();
            let said = b"-rpdemo rec-20261228-150000\n";
            vol.put(GAME_DEMO_FILE, said, &mut scratch).unwrap();
            let (lba, blocks) = tape_claimed(&mut c, start, &mut scratch).unwrap();
            assert!(blocks >= 2048);
            assert!(taken(&mut c, start, tape));
            assert!(!taken(&mut c, start, GAME_DEMO_FILE), "the next port's");
            if wrote {
                let mut b = std::vec![5u8; 1536];
                b[..8].copy_from_slice(b"RPOU\x58\x02\0\0");
                c.write_blocks(lba, &b).unwrap();
                assert_eq!(tape_cut(&mut c, start, word, &mut scratch), Some(1112));
                assert_eq!(read(&mut c, start, tape), b[..1112]);
            } else {
                assert_eq!(tape_cut(&mut c, start, word, &mut scratch), Some(0));
                assert!(!taken(&mut c, start, tape));
            }
        }
    }

    /// R573 + R578 on a fresh card (no Recordings folder yet): the run
    /// found ahead a few FAT sectors a pass (more than one pass), claimed
    /// whole at RECORD with its folder made, a file written meanwhile
    /// kept apart, the recording's pieces in, then cut to its length.
    #[test]
    fn a_recording_is_found_ahead_claimed_written_and_cut_on_a_fresh_card() {
        let (mut c, start) = fresh_card();
        let name = name(2024, 1, 1, 12, 0, 7);
        let p = path(&name);
        assert!(!taken(&mut c, start, p));
        let mut scratch = std::vec![0u8; 32 * 1024];
        let mut ahead = Ahead::new();
        let mut passes = 0;
        while !ahead.settled() {
            assert!(ahead.step(&mut c, start, 4, &mut scratch));
            passes += 1;
            assert!(passes < 10_000, "never settled");
        }
        assert!(passes > 1, "a few sectors a pass: {passes}");
        let s = match claim(&mut c, start, p, ahead.take(), &mut scratch) {
            Ok(s) => s,
            Err(e) => panic!("claimed: {}", e.name()),
        };
        assert!(!ahead.settled(), "taken: the next search starts afresh");
        assert!(taken(&mut c, start, p), "linked at RECORD");
        // A forecast written while it records goes elsewhere.
        let other: std::vec::Vec<u8> = (0..70_000u32).map(|i| (i * 7) as u8).collect();
        AnyVolume::mount(&mut c, start)
            .unwrap()
            .put("Forecast/f.bin", &other, &mut scratch)
            .unwrap();
        let data: std::vec::Vec<u8> = (0..5000u32).map(|i| i as u8).collect();
        let mut whole = data.clone();
        whole.resize(data.len().div_ceil(512) * 512, 0);
        let mut s = s;
        assert!(piece(&mut c, start, (&mut s, p), 0, &whole[..512]));
        // An install (or a rename) says the card changed: its file is where
        // it was, so it goes on (R1462).
        rp_fat::card_left();
        assert!(s.stale());
        assert!(piece(&mut c, start, (&mut s, p), 1, &whole[512..]));
        assert!(!s.stale(), "looked for once");
        if let Err(e) = finish(&mut c, start, p, data.len(), &mut scratch) {
            panic!("cut: {}", e.name());
        }
        assert_eq!(read(&mut c, start, p), data);
        assert_eq!(read(&mut c, start, "Forecast/f.bin"), other);
    }

    /// A run found ahead and taken by something else before RECORD: the
    /// claim finds one now instead; none found ahead at all, the same.
    #[test]
    fn a_run_taken_since_it_was_found_is_looked_for_again() {
        let (mut c, start) = fresh_card();
        let mut scratch = std::vec![0u8; 32 * 1024];
        let mut ahead = Ahead::new();
        while !ahead.settled() {
            ahead.step(&mut c, start, 64, &mut scratch);
        }
        let stale = ahead.take().expect("a run");
        // Something claims that very run first.
        AnyVolume::mount(&mut c, start)
            .unwrap()
            .commit("Other/big.bin", stale, &mut scratch)
            .unwrap();
        let first = name(2024, 1, 1, 12, 0, 8);
        let p = path(&first);
        let s = match claim(&mut c, start, p, Some(stale), &mut scratch) {
            Ok(s) => s,
            Err(e) => panic!("claimed: {}", e.name()),
        };
        assert_ne!(s.lba, stale.lba, "a run of its own");
        let name2 = name(2024, 1, 1, 12, 0, 9);
        let s2 = match claim(&mut c, start, path(&name2), None, &mut scratch) {
            Ok(s) => s,
            Err(e) => panic!("claimed now: {}", e.name()),
        };
        assert!(s2.lba != s.lba && s2.lba != stale.lba);
    }
}
