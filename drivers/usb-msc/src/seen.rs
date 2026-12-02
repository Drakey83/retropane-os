//! What the host has seen of a unit since its last fresh look (quality
//! audit C82): the sectors it read or wrote, as a few merged ranges.
//!
//! The host caches what it read (Windows' and macOS's file caches outlive
//! the file's close), so a device that changes sectors the host has seen
//! and keeps its view (the loader's vouch after a run, R22) leaves the host
//! showing old contents. The loader asks [`Seen::overlaps`] before it
//! vouches: changed sectors the host never saw cost nothing; seen ones make
//! the unit go away, and the host re-reads.
//!
//! Rule 0: Linux's mass storage gadget and Windows Mobile's keep no such
//! record (a device-side change is always a full medium change, the host's
//! whole cache dropped); a per-sector bitmap of a 32 GB card is 8 MB. Ours
//! keeps [`RANGES`] ranges, merging the two closest when full: it can only
//! grow what it covers, so it never misses a sector the host saw, and a
//! host's look at a card (boot sector, FAT, a few folders) fits in it.

/// Ranges kept per unit.
pub const RANGES: usize = 16;

/// Sectors the host has seen: `ranges[..len]`, each `[first, end)`, sorted
/// and apart (never touching), in plain words so it can be kept across a
/// run (`rp_hal_x51v::cardlog::State::seen`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// `[first, end)` sector ranges; the first `len` are used.
    pub ranges: [[u32; 2]; RANGES],
    /// Ranges in use; [`Seen::ALL`] when the record was lost (everything
    /// counts as seen).
    pub len: u32,
}

impl Seen {
    /// The record lost (or never kept): every sector counts as seen.
    pub const ALL: u32 = u32::MAX;

    /// Nothing seen (the host's fresh look starts here).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ranges: [[0; 2]; RANGES],
            len: 0,
        }
    }

    /// Everything counts as seen (a record that can't be trusted).
    #[must_use]
    pub const fn all() -> Self {
        Self {
            ranges: [[0; 2]; RANGES],
            len: Self::ALL,
        }
    }

    /// Whether the record is usable: a kept one may be anything.
    fn used(&self) -> Option<&[[u32; 2]]> {
        let n = self.len as usize;
        if n > RANGES {
            return None;
        }
        let r = &self.ranges[..n];
        r.iter()
            .all(|[a, b]| a < b)
            .then_some(())
            .filter(|()| r.windows(2).all(|w| w[0][1] < w[1][0]))
            .map(|()| r)
    }

    /// The host saw `count` sectors from `lba`.
    pub fn add(&mut self, lba: u32, count: u32) {
        if count == 0 || self.used().is_none() {
            return;
        }
        let (mut a, mut b) = (lba, lba.saturating_add(count));
        let n = self.len as usize;
        // Every range touching [a, b) joins it.
        let mut out = [[0u32; 2]; RANGES + 1];
        let mut m = 0;
        let mut placed = false;
        for &[x, y] in &self.ranges[..n] {
            if y < a {
                out[m] = [x, y];
                m += 1;
            } else if x > b {
                if !placed {
                    out[m] = [a, b];
                    m += 1;
                    placed = true;
                }
                out[m] = [x, y];
                m += 1;
            } else {
                a = a.min(x);
                b = b.max(y);
            }
        }
        if !placed {
            out[m] = [a, b];
            m += 1;
        }
        // Full: the two closest neighbours become one (covering the gap).
        if m > RANGES {
            let k = (0..m - 1)
                .min_by_key(|&i| out[i + 1][0] - out[i][1])
                .unwrap_or(0);
            out[k][1] = out[k + 1][1];
            out.copy_within(k + 2..m, k + 1);
            m -= 1;
        }
        self.ranges[..m].copy_from_slice(&out[..m]);
        self.len = m as u32;
    }

    /// Whether the host may have seen any of `count` sectors from `lba`
    /// (always, for a record that can't be trusted).
    #[must_use]
    pub fn overlaps(&self, lba: u32, count: u32) -> bool {
        let end = lba.saturating_add(count);
        self.used()
            .is_none_or(|r| r.iter().any(|&[a, b]| a < end && lba < b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plain per-sector model of what was seen.
    fn model(seen: &[(u32, u32)], lba: u32, count: u32) -> bool {
        seen.iter().any(|&(a, n)| a < lba + count && lba < a + n)
    }

    #[test]
    fn it_never_misses_a_sector_the_host_saw() {
        let mut rnd = 0x2545_F491u32;
        let mut next = move || {
            rnd ^= rnd << 13;
            rnd ^= rnd >> 17;
            rnd ^= rnd << 5;
            rnd
        };
        for _ in 0..200 {
            let mut s = Seen::new();
            let mut log = std::vec::Vec::new();
            for _ in 0..60 {
                let (a, n) = (next() % 100_000, 1 + next() % 64);
                s.add(a, n);
                log.push((a, n));
                assert!(s.len as usize <= RANGES);
                assert!(s.used().is_some(), "{s:?}");
            }
            for _ in 0..500 {
                let (a, n) = (next() % 100_000, 1 + next() % 128);
                if model(&log, a, n) {
                    assert!(s.overlaps(a, n), "missed {a}+{n}");
                }
            }
        }
    }

    #[test]
    fn a_hosts_look_at_a_card_leaves_its_log_files_unseen() {
        // Explorer opening a card: the boot sector, the FAT, the root
        // folder and two folders, a few times over.
        let mut s = Seen::new();
        for _ in 0..3 {
            s.add(0, 1);
            s.add(32, 8);
            for f in 0..30 {
                s.add(32 + 8 + f * 16, 16);
            }
            s.add(8192, 64);
            s.add(9000, 64);
            s.add(12_000, 64);
        }
        assert!(s.len as usize <= RANGES);
        // The log slots, written past what was read, stay unseen.
        assert!(!s.overlaps(20_000, 128));
        assert!(!s.overlaps(8256, 64));
        // What was read is seen.
        assert!(s.overlaps(9050, 1));
        assert!(s.overlaps(0, 1));
    }

    #[test]
    fn neighbours_join_and_a_full_record_merges_the_closest() {
        let mut s = Seen::new();
        s.add(10, 5);
        s.add(15, 5); // touching: one range
        assert_eq!(s.len, 1);
        assert_eq!(s.ranges[0], [10, 20]);
        let mut s = Seen::new();
        for i in 0..RANGES as u32 {
            s.add(i * 1000, 10);
        }
        assert_eq!(s.len as usize, RANGES);
        s.add(5500, 10); // a 17th: two closest neighbours merge
        assert_eq!(s.len as usize, RANGES);
        assert!(s.overlaps(5500, 1));
        assert!(s.overlaps(0, 1) && s.overlaps(15_000, 1));
    }

    #[test]
    fn a_lost_record_counts_everything_seen() {
        assert!(Seen::all().overlaps(123, 1));
        let mut s = Seen::new();
        s.len = 3; // ranges all zero: not a record
        assert!(s.overlaps(5, 1));
        s.add(5, 1);
        assert_eq!(s.len, 3, "a broken record stays broken");
        assert!(!Seen::new().overlaps(5, 1));
    }
}
