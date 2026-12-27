//! RAM shared with a device that reads and writes it by itself (the USB
//! host controller's descriptors, ADR-0033 R4), in cached memory: each read
//! discards the CPU's copy first, each write is in RAM when it returns.
//!
//! The DMA channels' buffers ([`crate::dma`]) belong to one side at a time;
//! here both sides use the room at once, so nothing may hold a reference
//! into it: words are copied in and out, volatile, and whole cache lines are
//! written, so a line never has two writers' bytes in it by accident.

use crate::cpu;

/// A cache line, in words.
const LINE: usize = cpu::LINE as usize / 4;

/// The room: words this value alone reaches from the CPU's side.
pub struct SharedWords {
    at: *mut u32,
    len: usize,
}

impl SharedWords {
    /// `len` words of `words`, from the first `align`-byte boundary (a power
    /// of two, a cache line at least); `None` when they don't fit.
    #[must_use]
    pub fn new(words: &'static mut [u32], len: usize, align: usize) -> Option<Self> {
        if !align.is_power_of_two() || align < 4 * LINE || len % LINE != 0 {
            return None;
        }
        let skip = words.as_ptr().align_offset(align);
        let room = words.get_mut(skip..skip.checked_add(len)?)?;
        // what the CPU wrote here before must not be written back later
        cpu::clean_invalidate_range(room.as_ptr() as u32, 4 * len as u32);
        Some(Self {
            at: room.as_mut_ptr(),
            len,
        })
    }

    /// Where the device finds it.
    #[must_use]
    pub fn bus(&self) -> u32 {
        crate::devmap::pa(self.at as usize) as u32
    }

    /// Copies words out from word `from`, as RAM holds them now. Words past
    /// the room read 0.
    pub fn read(&self, from: usize, out: &mut [u32]) {
        out.fill(0);
        let end = from.saturating_add(out.len()).min(self.len);
        if from >= end {
            return;
        }
        let base = self.at as u32;
        let first = from & !(LINE - 1);
        let past = end.next_multiple_of(LINE);
        // (whole lines, never dirty: `write` leaves none so)
        cpu::invalidate_range(base + 4 * first as u32, 4 * (past - first) as u32);
        for (i, o) in out.iter_mut().take(end - from).enumerate() {
            // SAFETY: `from + i < self.len`, inside the room `new` took for
            // good; volatile, since the device changes it on its own.
            *o = unsafe { self.at.add(from + i).read_volatile() };
        }
    }

    /// Copies `words` in from word `to`: whole cache lines, inside the room,
    /// or nothing is written.
    pub fn write(&mut self, to: usize, words: &[u32]) {
        let fits = to.checked_add(words.len()).is_some_and(|e| e <= self.len);
        if !fits || to % LINE != 0 || words.len() % LINE != 0 {
            debug_assert!(false, "a write of part of a line");
            return;
        }
        for (i, w) in words.iter().enumerate() {
            // SAFETY: as in `read`; `&mut self` is the CPU's only writer.
            unsafe { self.at.add(to + i).write_volatile(*w) };
        }
        cpu::clean_range(self.at as u32 + 4 * to as u32, 4 * words.len() as u32);
    }
}
