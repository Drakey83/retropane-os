//! The display's register load list: registers written by the chip itself
//! at the start of the vertical blank, from a list in its own memory.
//!
//! **The hardware facts** (runs blend-0011 and blend-0012 on the X51v,
//! docs/hw/2700g.md "The register load list"; Intel's datasheet 4.13.20
//! and 4.13.21 name the two registers and no more):
//!
//! - A list is pairs of 32-bit words in the chip's memory, **the
//!   register's offset first, the data second** (the whole address
//!   `0x03FE_xxxx` is taken the same: the top bits are ignored).
//! - `DLLCTRL` (`0x2304`) posts it: the pair count in bits 31-24 (0 to
//!   255), valid in bit 23, the list's place in 16-byte units in bits
//!   22-0. **The chip takes it at scan line 643**, the first line of the
//!   vertical blank, and clears the valid bit there.
//! - A short list is written at once (three pairs inside one 4 us poll);
//!   a long one is written at about **65 us a pair** (255 pairs: 16.57
//!   ms, a whole frame), `DLSTS` (`0x2300`) bit 23 low while it runs.
//! - Pairs are written in order (the last write to a register stays) and
//!   the count is honoured (a count of 0 writes nothing).
//! - **A list may write `DLLCTRL`: the list it posts is taken at the next
//!   frame.** Two lists posting each other swapped the background colour
//!   every 16,568 us for as long as they were left, with no CPU write.
//!
//! **Rule 0.** *Dell and Linux's mbxfb:* neither uses the list; both
//! change the display's registers from the CPU, Dell from the frame
//! event's interrupt so that a flip lands in the blank. *Ours:* a change
//! of several registers that must land together (a plane's address, its
//! place and its alpha) is one posted list, exact to the frame whatever
//! the CPU is doing; and a movement known ahead (a fade by the gamma
//! table, a plane or the cursor gliding, a blink) is a [`Chain`] of
//! lists the chip plays by itself at the panel's 60 frames a second
//! while the CPU sleeps or works on something else. *Why it wins:* no
//! interrupt latency or busy CPU can make such a movement drop or tear a
//! frame, and it costs no CPU time while it plays.
//!
//! **Where a list lives** (ADR-0034's rules 2 and 4): the display reads a
//! list from the chip's memory as it reads a plane, so a list played
//! while the 3D core draws belongs where that ADR's layout lets the
//! display read (the runs here had no 3D running, lists at `0xEA0000`).
//! This module takes the place from its caller and decides none.

use rp_hal_api::RegisterBus;

/// `DLSTS`: bit 23 high when no list is being written, bits 22-0 the
/// place of the list last taken.
pub const DLSTS: usize = 0x2300;
/// `DLLCTRL`: see [`post_word`].
pub const DLLCTRL: usize = 0x2304;
/// The most pairs one list can hold (an 8-bit count).
pub const MAX_PAIRS: usize = 255;
/// Bytes a pair takes.
pub const PAIR_BYTES: usize = 8;
/// Microseconds a pair of a long list takes to be written (measured:
/// 255 pairs in 16,568 us).
pub const PAIR_US: u32 = 65;

/// `DLLCTRL` for a list of `pairs` pairs at byte `at` of the chip's
/// memory (a multiple of 16).
#[must_use]
pub const fn post_word(at: usize, pairs: usize) -> u32 {
    assert!(pairs <= MAX_PAIRS && at.is_multiple_of(16));
    (pairs as u32) << 24 | 1 << 23 | (at / 16) as u32
}

/// Posts the list at `at`: the chip takes it at the next line 643.
pub fn post<B: RegisterBus>(regs: &mut B, at: usize, pairs: usize) {
    regs.write32(DLLCTRL, post_word(at, pairs));
}

/// Takes back a posted list the chip has not taken yet. A [`Chain`] that
/// is playing is stopped with [`Chain::stop`] first: its lists post each
/// other.
pub fn cancel<B: RegisterBus>(regs: &mut B) {
    regs.write32(DLLCTRL, 0);
}

/// Whether a list is posted and not yet taken.
pub fn pending<B: RegisterBus>(regs: &mut B) -> bool {
    regs.read32(DLLCTRL) & 1 << 23 != 0
}

/// Whether the chip is writing a list's pairs now.
pub fn busy<B: RegisterBus>(regs: &mut B) -> bool {
    regs.read32(DLSTS) & 1 << 23 == 0
}

/// Writes pair `k` of the list at `at`.
fn put(mem: &mut [u8], at: usize, k: usize, off: usize, data: u32) {
    let p = at + k * PAIR_BYTES;
    mem[p..p + 4].copy_from_slice(&(off as u32).to_le_bytes());
    mem[p + 4..p + 8].copy_from_slice(&data.to_le_bytes());
}

/// Writes one list at `at` in the chip's memory and returns its
/// `DLLCTRL` word. `pairs` are (register offset, data).
///
/// # Panics
/// If there are more than [`MAX_PAIRS`] pairs or `at` is not a multiple
/// of 16.
pub fn write(mem: &mut [u8], at: usize, pairs: &[(usize, u32)]) -> u32 {
    for (k, &(off, data)) in pairs.iter().enumerate() {
        put(mem, at, k, off, data);
    }
    post_word(at, pairs.len())
}

/// A movement the chip plays by itself: one list a frame, each posting
/// the next, every list `per_frame` pairs of the caller's and one more
/// that posts the next list.
#[derive(Debug)]
pub struct Chain {
    at: usize,
    per_frame: usize,
    frames: usize,
}

impl Chain {
    /// A chain at byte `at` (a multiple of 16) of `per_frame` pairs a
    /// frame.
    ///
    /// # Panics
    /// If `per_frame` is 0 or leaves no room for the posting pair.
    #[must_use]
    pub const fn new(at: usize, per_frame: usize) -> Self {
        assert!(per_frame >= 1 && per_frame < MAX_PAIRS && at.is_multiple_of(16));
        Self {
            at,
            per_frame,
            frames: 0,
        }
    }

    /// Bytes from one frame's list to the next (16-byte places).
    #[must_use]
    pub const fn slot(&self) -> usize {
        ((self.per_frame + 1) * PAIR_BYTES).next_multiple_of(16)
    }

    /// Bytes of the chip's memory `frames` frames take.
    #[must_use]
    pub const fn bytes(&self, frames: usize) -> usize {
        self.slot() * frames
    }

    /// Frames added so far.
    #[must_use]
    pub const fn frames(&self) -> usize {
        self.frames
    }

    /// Adds the next frame's pairs (exactly `per_frame` of them).
    ///
    /// # Panics
    /// If `pairs` is not `per_frame` long.
    pub fn frame(&mut self, mem: &mut [u8], pairs: &[(usize, u32)]) {
        assert_eq!(pairs.len(), self.per_frame);
        let at = self.at + self.slot() * self.frames;
        for (k, &(off, data)) in pairs.iter().enumerate() {
            put(mem, at, k, off, data);
        }
        self.frames += 1;
    }

    /// Links the frames and returns the `DLLCTRL` word that starts the
    /// movement. `looped`: the last frame posts the first again, for
    /// ever; otherwise the movement stops on its last frame.
    ///
    /// # Panics
    /// If no frame was added.
    #[must_use]
    pub fn finish(&self, mem: &mut [u8], looped: bool) -> u32 {
        assert!(self.frames > 0);
        let last = self.frames - 1;
        let pairs_of = |k: usize| self.per_frame + usize::from(looped || k != last);
        for k in 0..self.frames {
            let next = if k == last { 0 } else { k + 1 };
            if k == last && !looped {
                break;
            }
            let word = post_word(self.at + self.slot() * next, pairs_of(next));
            put(
                mem,
                self.at + self.slot() * k,
                self.per_frame,
                DLLCTRL,
                word,
            );
        }
        post_word(self.at, pairs_of(0))
    }

    /// Stops a playing chain within two frames: every list's posting pair
    /// is made to post nothing, then nothing is posted. The registers
    /// stay as the last list played left them.
    pub fn stop<B: RegisterBus>(&self, regs: &mut B, mem: &mut [u8]) {
        for k in 0..self.frames {
            put(mem, self.at + self.slot() * k, self.per_frame, DLLCTRL, 0);
        }
        cancel(regs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The chip as the X51v showed it: takes a posted list at the frame's
    /// start and writes its pairs in order; a write to `DLLCTRL` posts
    /// the next frame's.
    fn play(mem: &[u8], mut word: u32, frames: usize, mut reg: impl FnMut(usize, usize, u32)) {
        for f in 0..frames {
            if word & 1 << 23 == 0 {
                return;
            }
            let (at, n) = ((word & 0x7F_FFFF) as usize * 16, (word >> 24) as usize);
            word = 0;
            for k in 0..n {
                let p = at + k * PAIR_BYTES;
                let off = u32::from_le_bytes(mem[p..p + 4].try_into().unwrap()) as usize;
                let data = u32::from_le_bytes(mem[p + 4..p + 8].try_into().unwrap());
                if off == DLLCTRL {
                    word = data;
                } else {
                    reg(f, off, data);
                }
            }
        }
    }

    #[test]
    fn the_words_are_the_ones_the_x51v_took() {
        // Run blend-0011: three pairs at 0xEA0000 read back as 0x030EA000
        // once taken (the valid bit cleared).
        assert_eq!(post_word(0xEA_0000, 3), 0x038E_A000);
        assert_eq!(post_word(0xEA_0000, 255), 0xFF8E_A000);
        let mut mem = [0u8; 64];
        let w = write(
            &mut mem,
            16,
            &[(0x2174, 0x00AA_0001), (0x2130, 0x00AA_0002)],
        );
        assert_eq!(w, 0x0280_0001);
        assert_eq!(mem[16..24], [0x74, 0x21, 0, 0, 0x01, 0, 0xAA, 0]);
        assert_eq!(mem[24..32], [0x30, 0x21, 0, 0, 0x02, 0, 0xAA, 0]);
    }

    #[test]
    fn a_chain_plays_a_frame_at_a_time_and_stops() {
        let mut mem = [0u8; 256];
        let mut c = Chain::new(32, 2);
        assert_eq!((c.slot(), c.bytes(3)), (32, 96));
        for v in 1..=3u32 {
            c.frame(&mut mem, &[(0x2174, v), (0x2120, v * 10)]);
        }
        let start = c.finish(&mut mem, false);
        // The first list has its posting pair, the last has none.
        assert_eq!(start, post_word(32, 3));
        let mut seen = [(0usize, 0usize, 0u32); 6];
        let mut n = 0;
        play(&mem, start, 10, |f, off, data| {
            seen[n] = (f, off, data);
            n += 1;
        });
        assert_eq!(n, 6);
        assert_eq!(seen[0], (0, 0x2174, 1));
        assert_eq!(seen[3], (1, 0x2120, 20));
        assert_eq!(seen[5], (2, 0x2120, 30));
    }

    #[test]
    fn a_looped_chain_goes_round_until_stopped() {
        struct Regs(u32);
        impl RegisterBus for Regs {
            fn read32(&mut self, _: usize) -> u32 {
                self.0
            }
            fn write32(&mut self, off: usize, v: u32) {
                assert_eq!(off, DLLCTRL);
                self.0 = v;
            }
        }
        let mut mem = [0u8; 256];
        let mut c = Chain::new(0, 1);
        c.frame(&mut mem, &[(0x2174, 0x11_1111)]);
        c.frame(&mut mem, &[(0x2174, 0x22_2222)]);
        let start = c.finish(&mut mem, true);
        let mut colours = [0u32; 7];
        play(&mem, start, 7, |f, _, data| colours[f] = data);
        assert_eq!(colours[0], 0x11_1111);
        assert_eq!(colours[1], 0x22_2222);
        assert_eq!(colours[6], 0x11_1111);
        let mut regs = Regs(start);
        c.stop(&mut regs, &mut mem);
        assert!(!pending(&mut regs));
        // A list taken just before the stop posts nothing more.
        let mut frames = 0;
        play(&mem, start, 7, |f, _, _| frames = f + 1);
        assert_eq!(frames, 1);
    }
}
