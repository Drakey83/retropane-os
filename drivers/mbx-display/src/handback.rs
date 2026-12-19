//! The display as the OS left it, kept while a game holds the 2700G and
//! put back when the game gives it back (Game Mode, os-build.md O4c-7).
//!
//! A game (the Half-Life runner) programs the display its own way: the
//! route switch's planes and base (`game_route`), the video plane's scaler
//! and coefficients, perhaps the gamma table, the cursor or the 2700G's
//! clock. [`Kept::take`] reads every register of the display the OS sets
//! or depends on, before the game starts; [`Kept::restore`] writes back,
//! after it, only those that differ, the clock first and the planes last.
//!
//! **Rule 0.** Windows CE's display drivers (and Dell's for this chip) run
//! the whole mode set again on resume: the timings, the clock, every plane,
//! the panel scanning a half-set display meanwhile. Android's SurfaceFlinger
//! asks the hardware composer for a fresh configuration. Ours knows exactly
//! which registers the OS uses, keeps their values and writes only those
//! the game changed, the video stream off while the planes are put back
//! ([`Snapshot::restore`]'s order): a game that changed nothing costs no
//! write, and nothing is ever re-derived (the values are the ones that
//! were showing, not recomputed ones that might differ).

use crate::clock::{self, MBXCLK};
use crate::layers::Snapshot;
use crate::reg;
use rp_hal_api::RegisterBus;

/// The display's other registers the OS sets or depends on, beside the
/// planes' and the cursor's ([`crate::layers::TOUCHED`]) and the gamma
/// table: the panel's timings and control, the display's interrupt enables.
pub const OTHERS: [usize; 12] = [
    reg::DSCTRL,
    reg::DHT01,
    reg::DHT02,
    reg::DHT03,
    reg::DVT01,
    reg::DVT02,
    reg::DVT03,
    reg::DMCTRL,
    reg::DVECTRL,
    reg::DHDET,
    reg::DVDET,
    reg::DINTRE,
];

/// R891: the game's last frame (`screen` bytes at 0, where a game's
/// plane is) copied to `to`, where the panel's plane goes back to as the
/// game ends, before it moves there. That memory was the game's (its
/// tables, its textures) and the OS writes its own screen back only once
/// it is thawed and takes the chip back ([`Kept::restore`], ~1.1 s on):
/// shown meanwhile, it looked corrupt (the owner, 2026-12-19). The open's
/// copy the other way (the shell's screen to 0) is the same rule. `false`
/// when `to` overlaps the frame or runs past the memory (nothing copied).
pub fn last_frame_to(vram: &mut [u8], to: usize, screen: usize) -> bool {
    if to < screen || to.checked_add(screen).is_none_or(|e| e > vram.len()) {
        return false;
    }
    vram.copy_within(0..screen, to);
    true
}

/// Gamma table entries (`GFXGAM0` on, a word each).
pub const GAMMA: usize = 17;

/// The display's state while a game holds the 2700G.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    clock: u32,
    others: [u32; OTHERS.len()],
    gamma: [u32; GAMMA],
    planes: Snapshot,
}

impl Kept {
    /// Reads every register kept.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn take<B: RegisterBus>(regs: &mut B) -> Self {
        Self {
            clock: regs.read32(MBXCLK),
            others: OTHERS.map(|o| regs.read32(o)),
            gamma: core::array::from_fn(|k| regs.read32(reg::GFXGAM0 + 4 * k)),
            planes: Snapshot::take(regs),
        }
    }

    /// Writes back what differs: the clock, the timings and the rest, the
    /// gamma table, then the planes (with the video stream off while they
    /// change, if any does). Returns the registers written.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn restore<B: RegisterBus>(&self, regs: &mut B) -> u32 {
        let mut n = 0;
        if regs.read32(MBXCLK) != clock::never_off(self.clock) {
            clock::restore(regs, self.clock);
            n += 1;
        }
        let gamma = (0..GAMMA).map(|k| (reg::GFXGAM0 + 4 * k, self.gamma[k]));
        for (o, v) in OTHERS.iter().copied().zip(self.others).chain(gamma) {
            if regs.read32(o) != v {
                regs.write32(o, v);
                n += 1;
            }
        }
        if Snapshot::take(regs) != self.planes {
            self.planes.restore(regs);
            n += crate::layers::TOUCHED.len() as u32 + 1;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R891: the plane goes back onto the game's last frame, never onto
    /// what the game left there; a place overlapping it or past the end is
    /// refused, nothing copied.
    #[test]
    fn the_plane_goes_back_onto_the_game_s_last_frame() {
        let mut vram = std::vec![0xEEu8; 64];
        for (i, b) in vram[..16].iter_mut().enumerate() {
            *b = i as u8;
        }
        assert!(last_frame_to(&mut vram, 32, 16));
        assert_eq!(vram[32..48], vram[..16].to_vec()[..], "the frame there");
        assert!(vram[16..32].iter().all(|&b| b == 0xEE), "nothing else");
        assert!(!last_frame_to(&mut vram, 8, 16), "overlapping");
        assert!(!last_frame_to(&mut vram, 56, 16), "past the end");
        assert!(!last_frame_to(&mut vram, usize::MAX - 4, 16), "overflow");
    }
    use crate::layers::{TOUCHED, reg as lreg};

    /// A register file that records every write.
    struct Regs {
        v: std::collections::BTreeMap<usize, u32>,
        log: std::vec::Vec<(usize, u32)>,
    }

    impl RegisterBus for Regs {
        fn read32(&mut self, off: usize) -> u32 {
            self.v.get(&off).copied().unwrap_or(0)
        }
        fn write32(&mut self, off: usize, v: u32) {
            self.v.insert(off, v);
            self.log.push((off, v));
        }
    }

    /// Every kept register at a value of its own, the stream on.
    fn os() -> Regs {
        let mut v = std::collections::BTreeMap::new();
        let all = OTHERS
            .iter()
            .chain(&TOUCHED)
            .copied()
            .chain((0..GAMMA).map(|k| reg::GFXGAM0 + 4 * k));
        for (i, o) in all.enumerate() {
            v.insert(o, 0x100 + i as u32);
        }
        v.insert(lreg::VSCADR, 0x8000_0123);
        v.insert(MBXCLK, 0x5);
        Regs {
            v,
            log: std::vec::Vec::new(),
        }
    }

    #[test]
    fn no_register_is_kept_twice() {
        for o in OTHERS {
            assert!(!TOUCHED.contains(&o), "{o:#x}");
            assert!(
                !(reg::GFXGAM0..reg::GFXGAM0 + 4 * GAMMA).contains(&o),
                "{o:#x}"
            );
        }
    }

    #[test]
    fn a_game_that_changed_nothing_costs_no_write() {
        let mut r = os();
        let k = Kept::take(&mut r);
        assert_eq!(k.restore(&mut r), 0);
        assert!(r.log.is_empty());
    }

    #[test]
    fn everything_a_game_changed_comes_back_the_clock_first_the_planes_last() {
        let mut r = os();
        let before = r.v.clone();
        let k = Kept::take(&mut r);
        // The game: another clock, a timing, the gamma, the cursor on, its
        // route's planes, the stream on another base.
        for o in [
            MBXCLK,
            reg::DHT02,
            reg::GFXGAM0 + 8,
            reg::DINTRE,
            lreg::HCCTRL,
            reg::GSADR,
        ] {
            r.v.insert(o, 0xDEAD_0000 | o as u32);
        }
        r.v.insert(lreg::VSCADR, 0x8000_0999);
        let n = k.restore(&mut r);
        assert_eq!(r.v, before, "every register as the OS left it");
        // The clock first; the stream off before any plane changes and back
        // on last.
        assert_eq!(r.log[0], (MBXCLK, 0x5));
        let first_plane = r.log.iter().position(|w| TOUCHED[1..].contains(&w.0));
        let off = r.log.iter().position(|w| w.0 == lreg::VSCADR);
        assert!(off < first_plane, "{:?}", r.log);
        assert_eq!(
            r.log[off.unwrap()].1 & 0x8000_0000,
            0,
            "the stream off first"
        );
        assert_eq!(*r.log.last().unwrap(), (lreg::VSCADR, 0x8000_0123));
        assert_eq!(n, 4 + TOUCHED.len() as u32 + 1);
    }

    #[test]
    fn a_clock_left_off_comes_back_on() {
        let mut r = os();
        r.v.insert(MBXCLK, 0x4);
        let k = Kept::take(&mut r);
        r.log.clear();
        // Kept off: the restore turns 2D on (the clocks go off only
        // through `clock::stop`).
        k.restore(&mut r);
        assert_eq!(r.v[&MBXCLK], 0x5);
    }
}
