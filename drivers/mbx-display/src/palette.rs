//! The display's 256-entry look-up table (`GPLUT`), loaded in the window
//! the X51v measured and checked entry by entry (R606).
//!
//! **The hardware fact** (run blend-0010 on the X51v, docs/hw/2700g.md
//! "Bit 17 answered, the table's window measured"): a write of `index <<
//! 24 | 0x00RRGGBB` to `GPLUT` lands only at scan line 643 and the line or
//! lines after the frame's wrap (18 of 20 writes at line 643, 1 of 9,919
//! on lines 16-639; about 78 us a frame), and a read of `GPLUT` after the
//! write returns the word only if it landed.
//!
//! **Rule 0.** Linux mbxfb writes the table whenever it is asked, which
//! loses entries (run blend-0009: 5 of 8 chunks); Dell's driver never
//! loads it. Ours is pumped from the frame event's interrupt (line 643,
//! where Dell writes its flip), writes only the entries that changed since
//! the last load, reads each back, and stops at the first that does not
//! read back: the window has closed, and the rest go at the next frame.
//! No entry is ever lost, a palette animation of a few entries costs a few
//! microseconds, and a whole new palette takes 3 frames (about 90 entries
//! a window at the measured 0.84 us a write and read-back).

use rp_hal_api::RegisterBus;

/// Entries in the table.
pub const ENTRIES: usize = 256;

/// A colour never loaded: no `0x00RRGGBB` equals it.
const UNKNOWN: u32 = 0xFFFF_FFFF;

/// The table as wanted and as the chip holds it.
#[derive(Clone, Debug)]
pub struct Palette {
    want: [u32; ENTRIES],
    have: [u32; ENTRIES],
    /// Entries whose `want` is not yet `have`, a bit each.
    dirty: [u32; ENTRIES / 32],
    /// Where the next pump starts looking.
    next: usize,
    /// Pumps in a row that loaded nothing with entries waiting.
    stalled: u32,
}

impl Default for Palette {
    fn default() -> Self {
        Self::new()
    }
}

impl Palette {
    /// Every entry black and none known to be loaded: the first pumps
    /// load them all.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            want: [0; ENTRIES],
            have: [UNKNOWN; ENTRIES],
            dirty: [u32::MAX; ENTRIES / 32],
            next: 0,
            stalled: 0,
        }
    }

    /// Wants entry `index` to be `rgb` (`0x00RRGGBB`; the top byte is
    /// dropped). Nothing is written until [`Palette::pump`].
    pub fn set(&mut self, index: u8, rgb: u32) {
        let i = usize::from(index);
        let rgb = rgb & 0x00FF_FFFF;
        self.want[i] = rgb;
        if self.have[i] == rgb {
            self.dirty[i / 32] &= !(1 << (i % 32));
        } else {
            self.dirty[i / 32] |= 1 << (i % 32);
        }
    }

    /// Wants the whole table to be `rgb`.
    pub fn set_all(&mut self, rgb: &[u32; ENTRIES]) {
        for (i, &c) in rgb.iter().enumerate() {
            self.set(i as u8, c);
        }
    }

    /// Entries still to load.
    #[must_use]
    pub fn waiting(&self) -> u32 {
        self.dirty.iter().map(|w| w.count_ones()).sum()
    }

    /// Pumps in a row that loaded nothing while entries waited: more than
    /// a few means the caller is not pumping in the window (or the chip's
    /// table is off), which a caller reports rather than waits on.
    #[must_use]
    pub const fn stalled(&self) -> u32 {
        self.stalled
    }

    /// What the chip is known to hold for `index` (`None`: never loaded).
    #[must_use]
    pub fn loaded(&self, index: u8) -> Option<u32> {
        let c = self.have[usize::from(index)];
        (c != UNKNOWN).then_some(c)
    }

    /// Forgets what the chip holds (after a reset of the chip or a power
    /// state that loses the table): every entry loads again.
    pub fn forget(&mut self) {
        self.have = [UNKNOWN; ENTRIES];
        self.dirty = [u32::MAX; ENTRIES / 32];
        self.next = 0;
    }

    /// Loads waiting entries, at most `most`: call it from the frame
    /// event's interrupt, as its first work. Each entry is written and
    /// read back; the first that does not read back ends the pump (the
    /// window has closed) and stays waiting. How many were loaded.
    pub fn pump<B: RegisterBus>(&mut self, regs: &mut B, most: usize) -> usize {
        let waiting = self.waiting() as usize;
        let mut done = 0;
        let mut i = self.next;
        let mut looked = 0;
        // What the port reads before this pump's first write: a write of
        // that very word would read back whether it landed or not (the
        // port after a reset reads 0, entry 0's black).
        let mut before = if waiting > 0 && most > 0 {
            Some(regs.read32(crate::reg::GPLUT))
        } else {
            None
        };
        while done < most.min(waiting) && looked < ENTRIES {
            if self.dirty[i / 32] & (1 << (i % 32)) == 0 {
                i = (i + 1) % ENTRIES;
                looked += 1;
                continue;
            }
            let word = (i as u32) << 24 | self.want[i];
            if before.take() == Some(word) {
                // the entry with one colour bit turned first: its landing
                // shows, and the right word after it shows too
                regs.write32(crate::reg::GPLUT, word ^ 1);
                if regs.read32(crate::reg::GPLUT) != word ^ 1 {
                    break;
                }
            }
            regs.write32(crate::reg::GPLUT, word);
            if regs.read32(crate::reg::GPLUT) != word {
                break;
            }
            self.have[i] = self.want[i];
            self.dirty[i / 32] &= !(1 << (i % 32));
            done += 1;
            i = (i + 1) % ENTRIES;
            looked += 1;
        }
        self.next = i;
        if waiting == 0 || done > 0 {
            self.stalled = 0;
        } else {
            self.stalled = self.stalled.saturating_add(1);
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chip whose table takes a write only while `open` writes are left
    /// in the window, and whose `GPLUT` reads back the last word that
    /// landed.
    struct Chip {
        table: [u32; ENTRIES],
        last: u32,
        open: usize,
        writes: usize,
    }

    impl Chip {
        fn new() -> Self {
            Self {
                table: [0x00AB_CDEF; ENTRIES],
                last: 0,
                open: 0,
                writes: 0,
            }
        }
    }

    impl RegisterBus for Chip {
        fn read32(&mut self, offset: usize) -> u32 {
            assert_eq!(offset, crate::reg::GPLUT);
            self.last
        }

        fn write32(&mut self, offset: usize, value: u32) {
            assert_eq!(offset, crate::reg::GPLUT);
            self.writes += 1;
            if self.open > 0 {
                self.open -= 1;
                self.table[(value >> 24) as usize] = value & 0x00FF_FFFF;
                self.last = value;
            }
        }
    }

    fn ramp() -> [u32; ENTRIES] {
        core::array::from_fn(|i| ((i as u32) * 0x0001_0203) & 0x00FF_FFFF)
    }

    /// A whole palette goes in over windows of 90 entries, none lost,
    /// each window's closing costing one write that is tried again.
    #[test]
    fn a_whole_table_loads_over_windows_with_no_entry_lost() {
        let (mut chip, mut p) = (Chip::new(), Palette::new());
        p.set_all(&ramp());
        assert_eq!(p.waiting(), 256);
        let mut frames = 0;
        while p.waiting() > 0 {
            chip.open = 90;
            p.pump(&mut chip, ENTRIES);
            frames += 1;
            assert!(frames <= 3, "256 entries at 90 a window");
        }
        assert_eq!(frames, 3);
        assert_eq!(chip.table, ramp());
        // one refused write a closed window, and the first pump's entry 0
        // (black, the word the port read before it) by way of its twin
        assert_eq!(chip.writes, 256 + 2 + 1);
        assert_eq!(p.stalled(), 0);
        assert_eq!(p.loaded(7), Some(ramp()[7]));
    }

    /// Only what changed is written: an animation of three entries is
    /// three writes, and setting an entry to what it holds is none.
    #[test]
    fn only_changed_entries_are_written() {
        let (mut chip, mut p) = (Chip::new(), Palette::new());
        p.set_all(&ramp());
        chip.open = 1000;
        assert_eq!(p.pump(&mut chip, ENTRIES), 256);
        chip.writes = 0;
        p.set(5, ramp()[5]);
        p.set(9, 0xFF11_2233); // the top byte dropped
        p.set(200, 0x0044_5566);
        p.set(255, 0);
        p.set(9, ramp()[9]); // and back: nothing to do for it
        assert_eq!(p.waiting(), 2);
        assert_eq!(p.pump(&mut chip, ENTRIES), 2);
        assert_eq!(chip.writes, 2);
        assert_eq!(chip.table[200], 0x0044_5566);
        assert_eq!(chip.table[255], 0);
        assert_eq!(chip.table[9], ramp()[9]);
        assert_eq!(p.pump(&mut chip, ENTRIES), 0);
        assert_eq!(chip.writes, 2, "nothing waiting, nothing written");
    }

    /// Outside the window nothing is marked loaded, one write is spent,
    /// and the stall is counted; `most` bounds an interrupt's work; a
    /// forgotten table loads again.
    #[test]
    fn a_closed_window_a_bound_and_a_reset() {
        let (mut chip, mut p) = (Chip::new(), Palette::new());
        p.set_all(&ramp());
        // entry 0 is black and the port reads 0: without the twin write it
        // would count as loaded with the window shut
        assert_eq!(p.pump(&mut chip, ENTRIES), 0);
        assert_eq!(p.pump(&mut chip, ENTRIES), 0);
        assert_eq!((chip.writes, p.waiting(), p.stalled()), (2, 256, 2));
        assert_eq!(p.loaded(0), None);
        assert_eq!(chip.table, [0x00AB_CDEF; ENTRIES]);
        chip.open = 1000;
        assert_eq!(p.pump(&mut chip, 40), 40);
        assert_eq!((p.waiting(), p.stalled()), (216, 0));
        assert_eq!(p.pump(&mut chip, ENTRIES), 216);
        p.forget();
        assert_eq!(p.waiting(), 256);
        assert_eq!(p.pump(&mut chip, ENTRIES), 256);
        assert_eq!(chip.table, ramp());
    }
}
