//! The screen recorder's ring and card file (R554, docs/design/screen-capture.md
//! "On the X51v"): the recording (`rp_capture`) goes into a ring in the
//! RAM pool and out to a card file in whole sectors as it goes, into one
//! free run reserved at the start (`rp_fat`'s stage) and linked with its
//! real length at the stop (`Staged::shorten`, then the commit): a reset
//! part way leaves nothing allocated and no half file.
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

/// The ring: 256 KiB (a minute of a busy screen's frames, or the first
/// pictures' definitions, held until the screen is still).
pub const RING: usize = 256 * 1024;

/// The card's sector.
const SECTOR: usize = 512;

/// The words of the RAM pool the recorder takes: its working room
/// (`rp_capture::Room`, ~33 KB) and the ring.
pub const WORDS: usize = (rp_capture::ROOM_BUF + rp_capture::ROOM_OUT + RING) / 4
    + rp_capture::lz::TABLE / 2
    + rp_capture::PIC_SLOTS;

/// The run reserved for a recording, tried largest first (a card with no
/// free run that long tries the next): 64 MiB is about five hours of a
/// busy screen's frames after its definitions.
pub const RESERVE: [usize; 4] = [64 << 20, 16 << 20, 4 << 20, 1 << 20];

/// The folder recordings go in, at the card's root.
pub const FOLDER: &str = "Recordings";

/// The pool's words split into the recorder's room and the ring.
#[must_use]
#[optimize(size)]
pub fn carve(words: &mut [u32]) -> Option<(rp_capture::Room<'_>, &mut [u8])> {
    let (pics, rest) = words.split_at_mut_checked(rp_capture::PIC_SLOTS)?;
    let (table, rest) = rest.split_at_mut_checked(rp_capture::lz::TABLE / 2)?;
    let table = rp_hal_mem::bytes_as_pixels_mut(rp_hal_mem::words_as_bytes_mut(table))?;
    let bytes = rp_hal_mem::words_as_bytes_mut(rest);
    let (buf, rest) = bytes.split_at_mut_checked(rp_capture::ROOM_BUF)?;
    let (out, ring) = rest.split_at_mut_checked(rp_capture::ROOM_OUT)?;
    (ring.len() >= RING).then_some((
        rp_capture::Room {
            buf,
            out,
            table,
            pics,
        },
        &mut ring[..RING],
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

/// [`name`]'s bytes as the path (its zeros left off).
#[must_use]
#[inline(never)]
#[optimize(size)]
pub fn path(name: &[u8; 64]) -> &str {
    let n = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    core::str::from_utf8(&name[..n]).unwrap_or(FOLDER)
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

/// Whole sectors of a staged recording from its sector `at`.
#[inline(never)]
#[optimize(size)]
pub fn piece<D: BlockDevice>(card: D, start: u32, s: &Staged, at: u32, data: &[u8]) -> bool {
    AnyVolume::mount(card, start).is_ok_and(|mut v| v.stage_write(s, at, data).is_ok())
}

/// A staged recording linked as `path` with its real length `len`.
///
/// # Errors
/// The card's or the volume's.
#[inline(never)]
#[optimize(size)]
pub fn commit<D: BlockDevice>(
    card: D,
    start: u32,
    path: &str,
    mut s: Staged,
    len: usize,
    scratch: &mut [u8],
) -> Result<(), Error> {
    s.shorten(len)?;
    AnyVolume::mount(card, start)?.commit(path, s, scratch)?;
    Ok(())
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
    d[6] = b.contrast;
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
                if !self.flush(w, SECTOR) {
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
        let (room, ring) = carve(&mut words).expect("carved");
        assert_eq!(ring.len(), RING);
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

    #[test]
    fn a_recording_is_staged_written_and_linked_on_a_fresh_card() {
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
        let mut c = Card(img);
        let name = name(2024, 1, 1, 12, 0, 7);
        let p = path(&name);
        assert!(!taken(&mut c, start, p));
        let mut scratch = std::vec![0u8; 32 * 1024];
        let s = match stage(&mut c, start, p, &mut scratch) {
            Ok(s) => s,
            Err(e) => panic!("staged: {}", e.name()),
        };
        let data: std::vec::Vec<u8> = (0..5000u32).map(|i| i as u8).collect();
        let mut whole = data.clone();
        whole.resize(data.len().div_ceil(512) * 512, 0);
        assert!(piece(&mut c, start, &s, 0, &whole));
        if let Err(e) = commit(&mut c, start, p, s, data.len(), &mut scratch) {
            panic!("linked: {}", e.name());
        }
        assert!(taken(&mut c, start, p));
        let mut back = std::vec::Vec::new();
        AnyVolume::mount(&mut c, start)
            .unwrap()
            .read_range(p, 0, u64::MAX, &mut [0u8; 4096], &mut |b| {
                back.extend_from_slice(b);
            })
            .unwrap();
        assert_eq!(back, data);
    }
}
