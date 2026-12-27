//! The 2700G's two engines modelled behind one register window, for host
//! use of the service (its tests, LegacySync's replay of a recording:
//! audit C112, a moving list composed by the 3D core as the X51v does).

extern crate std;

use std::cell::Cell;
use std::rc::Rc;

use rp_drv_blit2d::{MBX, reg};
use rp_drv_mbx_display::clock::MBXCLK;
use rp_hal_api::RegisterBus;
use rp_mbx_render::model as m2;
use rp_mbx3d_render::model::{self as m3, SimClock};

/// The register window: the 3D core's registers (and the clock) to its
/// model, the 2D engine's to its own; reset, enables and status to both.
/// The display's scan modelled on the test's clock (R20): `DVLNUM` counts
/// [`LINE_NS`] lines of a 645-line refresh, `DISPPLL` reads [`Both::pll`],
/// `VEVENT0` is set at each line 643 (as on the X51v, docs/hw/2700g.md)
/// since it was cleared.
pub struct Both {
    /// The 2D engine's model.
    pub two: m2::Bus,
    /// The 3D core's model.
    pub three: m3::Gpu,
    /// The clock's time (the test's `SimClock`), microseconds.
    pub now: Rc<Cell<u32>>,
    /// What `DISPPLL` reads.
    pub pll: u32,
    acked: u32,
    /// The scan line (since time 0) a posted register list is taken at.
    list_due: Option<u64>,
    /// `DVLNUM` reads in a row: a caller spinning on the scan sees time
    /// pass, 1 us a look.
    spins: u32,
    /// Plane writes that would show a mixed refresh on the X51v: the
    /// register, and the line it was written on.
    #[cfg(test)]
    pub mixed: std::vec::Vec<(usize, u32)>,
    /// When the window's place was last written, in lines since time 0.
    #[cfg(test)]
    placed: u64,
    /// What a plane write takes, microseconds (a CPU held up inside one).
    #[cfg(test)]
    pub write_us: u32,
    /// The display ignores register lists, as the emulator's does
    /// (rp-v0.55.0).
    pub no_lists: bool,
}

/// The modelled scan's line: RetroPane's 60 Hz set-up as measured (R111).
pub const LINE_NS: u64 = 25_687;

/// Both models on `mem`, the scan on `clock`.
pub fn both(mem: &m2::Shared, clock: &SimClock) -> Both {
    Both {
        two: m2::Bus::new(mem.clone()),
        three: m3::Gpu::new(mem.clone(), clock),
        now: clock.0.clone(),
        pll: rp_drv_mbx_display::pll::SIXTY,
        acked: 0,
        list_due: None,
        spins: 0,
        #[cfg(test)]
        mixed: std::vec::Vec::new(),
        #[cfg(test)]
        placed: 0,
        #[cfg(test)]
        write_us: 0,
        no_lists: false,
    }
}

impl Both {
    /// The scan's line count since time 0.
    fn lines(&self) -> u64 {
        u64::from(self.now.get()) * 1000 / LINE_NS
    }

    /// A posted register list taken once the scan has reached its line 643
    /// (R610: night-2700g-flip, posted at 13 lines, always there).
    pub fn take_list(&mut self) {
        if !self.no_lists && self.list_due.is_some_and(|at| self.lines() >= at) {
            self.list_due = None;
            self.two.take_list();
        }
    }
}

#[cfg(test)]
impl Both {
    /// What the X51v showed of a plane write (runs night-2700g-edge, -split
    /// and -ends2): the window's place is taken as line 643 begins, all else
    /// at once and whole only on lines 643 to 2.
    fn judge(&mut self, off: usize, v: u32) {
        use rp_drv_mbx_display::{layers::reg as lreg, reg as dreg};
        const VIDEO: [usize; 7] = [
            lreg::VSCTRL,
            lreg::VSCADR,
            lreg::VBBASE,
            lreg::VUBASE,
            lreg::VVBASE,
            lreg::SSSIZE,
            lreg::VSADR,
        ];
        let n = self.lines();
        let line = (n % 645) as u32;
        let was = self.two.reg(off);
        let on = self.two.reg(lreg::VSCADR) >> 31 != 0;
        let shown = VIDEO.contains(&off) && (on || off == lreg::VSCADR && v >> 31 != 0)
            || off == dreg::GSCADR
            || off == dreg::GBBASE;
        if v != was && shown {
            // the refresh whose registers are being written for
            let taken = n.saturating_sub((n + 2) % 645);
            let bad = if off == lreg::VSADR {
                rp_drv_mbx_display::flip_line(line)
            } else {
                !rp_drv_mbx_display::flip_line(line) || (self.placed >= taken && self.placed > 0)
            };
            if bad {
                self.mixed.push((off, line));
            }
        }
        if v != was && (shown || VIDEO.contains(&off)) {
            self.now.set(self.now.get().wrapping_add(self.write_us));
        }
        if off == lreg::VSADR && v != was {
            // (as the write ends)
            self.placed = self.lines();
        }
    }
}

fn is_3d(off: usize) -> bool {
    off == MBXCLK || (MBX + 0x600..MBX + 0x900).contains(&off)
}

impl RegisterBus for Both {
    fn read32(&mut self, off: usize) -> u32 {
        use rp_drv_mbx_display::{event::VEVENT0, reg as dreg};
        self.spins = if off == dreg::DVLNUM {
            self.spins + 1
        } else {
            0
        };
        if self.spins > 16 {
            self.now.set(self.now.get().wrapping_add(1));
        }
        self.take_list();
        if off == dreg::DVLNUM {
            return (self.lines() % 645) as u32;
        }
        if off == dreg::DISPPLL {
            return self.pll;
        }
        if off == dreg::DINTRS {
            // (at line 0 here until run radiorun19-fifth, which hid a wait
            // of a refresh after every flip written from line 643 on)
            let events = |lines: u64| (lines + 645 - 643) / 645;
            let ended = events(self.lines()) > events(u64::from(self.acked) * 1000 / LINE_NS);
            return self.two.read32(off) & !VEVENT0 | if ended { VEVENT0 } else { 0 };
        }
        if off == MBX + reg::STATUS {
            self.two.read32(off) | self.three.read32(off)
        } else if is_3d(off) || off == MBX + reg::ENABLE {
            self.three.read32(off)
        } else {
            self.two.read32(off)
        }
    }

    fn write32(&mut self, off: usize, v: u32) {
        self.spins = 0;
        self.take_list();
        #[cfg(test)]
        self.judge(off, v);
        if off == rp_drv_mbx_display::reglist::DLLCTRL {
            let n = self.lines();
            // (posted on line 643 itself it is taken there: 8 of 8)
            let at = n - n % 645 + 643;
            self.list_due = (v & 1 << 23 != 0).then_some(if at < n { at + 645 } else { at });
        }
        if off == rp_drv_mbx_display::reg::DINTRS && v & rp_drv_mbx_display::event::VEVENT0 == 0 {
            self.acked = self.now.get();
        }
        if is_3d(off) {
            self.three.write32(off, v);
        } else if off == MBX + reg::RESET || off == MBX + reg::CLEAR || off == MBX + reg::ENABLE {
            self.two.write32(off, v);
            self.three.write32(off, v);
        } else {
            self.two.write32(off, v);
        }
    }
}

// Each test's own clock (R389): a static shared by the tests let one
// test's reads move another's time (libtest runs them on parallel threads,
// one thread a test).
