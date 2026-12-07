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
/// `VEVENT0` is set once a refresh has ended since it was cleared.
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
    }
}

impl Both {
    /// The scan's line count since time 0.
    fn lines(&self) -> u64 {
        u64::from(self.now.get()) * 1000 / LINE_NS
    }
}

fn is_3d(off: usize) -> bool {
    off == MBXCLK || (MBX + 0x600..MBX + 0x900).contains(&off)
}

impl RegisterBus for Both {
    fn read32(&mut self, off: usize) -> u32 {
        use rp_drv_mbx_display::{event::VEVENT0, reg as dreg};
        if off == dreg::DVLNUM {
            return (self.lines() % 645) as u32;
        }
        if off == dreg::DISPPLL {
            return self.pll;
        }
        if off == dreg::DINTRS {
            let ended = self.lines() / 645 > u64::from(self.acked) * 1000 / LINE_NS / 645;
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
