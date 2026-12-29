//! The second screen: a monitor on the sync connector's analog pins
//! (docs/hw/2700g.md "Desk step 7", R668).
//!
//! The 2700G has two output ports and one picture maker. Port 1 is the
//! X51v's own panel, port 2 the monitor. A port shows either the 2700G's
//! picture or, passed through, the one the processor's own LCD controller
//! makes. The 2700G has one set of timings, so while a monitor is on, the
//! panel can't take the 2700G's picture: it is [off](Panel::Off) or [lit by
//! the processor](Panel::Processor), whose picture may be another one.
//!
//! Dell lights both and has the CPU copy the desktop into the monitor's
//! buffer ten times a second at most. Here the monitor shows the frame the
//! 2700G already made, where it lies: no copy, every frame.
//!
//! **Never run on an X51v.** The board's own switch for the output is the
//! caller's to throw ([`Monitor::on`]'s `power`), so that no code reaches
//! it by accident.

use rp_hal_api::RegisterBus;

use crate::{DSCTRL_SYNCGEN_EN, PanelTiming, pll, reg, timing_registers};

/// The LCD configuration word (Intel's 4.6.1).
pub const LCD_CONFIG: usize = 0x060;
/// Bits 30-28: the processor's picture comes in as RGB565.
const IN_565: u32 = 2 << 28;
/// Port 1's signals change on the clock edge the panel wants (Dell's).
const PANEL_EDGES: u32 = 7 << 25;
const PANEL_DRIVEN: u32 = 1 << 19;
const PANEL_CLOCK_STRONG: u32 = 1 << 17;
const PANEL_FROM_PROCESSOR: u32 = 1 << 16;
/// Port 2's signals change on the falling clock edge (Dell's).
const MONITOR_EDGES: u32 = 0xF << 20;
const MONITOR_DRIVEN: u32 = 1 << 3;
const MONITOR_CLOCK_STRONG: u32 = 1 << 1;

/// `DSCTRL`: the sync signals low while active (Intel's 4.13.1).
const VS_LOW: u32 = 1 << 3;
const HS_LOW: u32 = 1 << 1;

/// The clock pins' limit: Intel's 9 ns shortest period (table 5-7).
const PIXEL_MAX_HZ: u32 = 111_000_000;

/// What the X51v's own panel does while the monitor is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    /// Port 1 let go: nothing drives the panel. Put the panel to sleep and
    /// its light out first.
    Off,
    /// The processor's LCD controller drives it, through the 2700G. Have
    /// that controller running first.
    Processor,
}

/// The configuration word with only the panel on: what Windows Mobile, and
/// so RetroPane, runs (measured `0x2EFA0000`).
pub const PANEL_ONLY: u32 =
    IN_565 | PANEL_EDGES | MONITOR_EDGES | PANEL_DRIVEN | PANEL_CLOCK_STRONG;

/// The configuration word with the monitor on.
#[must_use]
pub const fn config(panel: Panel) -> u32 {
    let one = match panel {
        Panel::Off => 0,
        Panel::Processor => PANEL_DRIVEN | PANEL_FROM_PROCESSOR,
    };
    IN_565
        | PANEL_EDGES
        | PANEL_CLOCK_STRONG
        | MONITOR_EDGES
        | MONITOR_DRIVEN
        | MONITOR_CLOCK_STRONG
        | one
}

/// The display PLL's pixel clock at setting `v`, in Hz (13 MHz x M / N /
/// 2^P); 0 for one that makes none.
#[must_use]
pub const fn clock_hz(v: u32) -> u32 {
    let (m, n, p) = (v >> 7 & 63, v >> 4 & 7, v >> 1 & 7);
    if v & 1 == 0 || n == 0 {
        return 0;
    }
    13_000_000 * m / (n << p)
}

/// The PLL setting nearest to `hz`, above or below. The PLL's own speed
/// (13 MHz x M / N) stays in the 47-168 MHz Dell's driver allows it; of two
/// as near, the slower one. Worked out when built, not on the device.
#[must_use]
pub const fn pll_for(hz: u32) -> u32 {
    let (mut best, mut off, mut speed) = (0, u32::MAX, u32::MAX);
    let mut n = 1;
    while n < 8 {
        let mut m = 1;
        while m < 64 {
            let vco = 13_000_000 * m / n;
            if vco >= 47_000_000 && vco <= 168_000_000 {
                let mut p = 0;
                while p < 8 {
                    let v = m << 7 | n << 4 | p << 1 | 1;
                    let d = clock_hz(v).abs_diff(hz);
                    if clock_hz(v) <= PIXEL_MAX_HZ && (d < off || (d == off && vco < speed)) {
                        (best, off, speed) = (v, d, vco);
                    }
                    p += 1;
                }
            }
            m += 1;
        }
        n += 1;
    }
    best
}

/// A signal every monitor knows (VESA's), and how to make it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    /// Its size and timing.
    pub timing: PanelTiming,
    /// Both sync signals low while active.
    sync_low: bool,
    pll: u32,
}

const fn mode(across: [u16; 4], down: [u16; 4], hz: u32, sync_low: bool) -> Mode {
    Mode {
        timing: PanelTiming {
            hactive: across[0],
            hfp: across[1],
            hsync: across[2],
            hbp: across[3],
            vactive: down[0],
            vfp: down[1],
            vsync: down[2],
            vbp: down[3],
            pixel_clock_hz: hz,
        },
        sync_low,
        pll: pll_for(hz),
    }
}

/// The four signals the 2700G can make, 60 pictures a second each, smallest
/// first. Dell's list of seven is these, some with a smaller picture inside.
pub const MODES: [Mode; 4] = [
    mode([640, 16, 96, 48], [480, 10, 2, 33], 25_175_000, true),
    mode([800, 40, 128, 88], [600, 1, 4, 23], 40_000_000, false),
    mode([1024, 24, 136, 160], [768, 3, 6, 29], 65_000_000, true),
    mode([1280, 48, 112, 248], [1024, 1, 3, 38], 108_000_000, false),
];

/// How a picture sits on the monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    /// The signal.
    pub mode: Mode,
    /// Each pixel shown this many times each way: 1 or 2.
    pub times: u16,
    /// The picture's top left corner.
    pub x: u16,
    /// The picture's top left corner.
    pub y: u16,
}

/// The signal and size that fill most of a monitor with a picture `w` x `h`,
/// in the middle and in its own shape. Only 1:1 and exactly twice: the
/// 2700G's scaler shows RGB right at no other size (runs blend-0024 to
/// 0029). A monitor stretches each signal to its own glass, so the share
/// filled is what the user sees. `None` if it fits no signal.
#[must_use]
pub fn fit(w: u16, h: u16) -> Option<Fit> {
    let mut best: Option<(u64, u64, Fit)> = None;
    for mode in MODES {
        let (mw, mh) = (mode.timing.hactive, mode.timing.vactive);
        let whole = u64::from(mw) * u64::from(mh);
        for times in [1, 2] {
            let (Some(pw), Some(ph)) = (w.checked_mul(times), h.checked_mul(times)) else {
                continue;
            };
            if pw == 0 || ph == 0 || pw > mw || ph > mh {
                continue;
            }
            let area = u64::from(pw) * u64::from(ph);
            if best.is_none_or(|(a, all, _)| area * all > a * whole) {
                let (x, y) = ((mw - pw) / 2, (mh - ph) / 2);
                best = Some((area, whole, Fit { mode, times, x, y }));
            }
        }
    }
    best.map(|b| b.2)
}

/// The pixel clock never locked: the panel's own signal is back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoClock;

/// The monitor, on. Holds what the panel ran with, to put back.
#[derive(Debug)]
#[must_use]
pub struct Monitor {
    sync: u32,
    pll: u32,
    config: u32,
}

impl Monitor {
    /// Turns the monitor on. The 2700G's signal stops first, so no screen
    /// sees a half-set one; `power(true)` must switch the board's output on
    /// and wait until it is ready (Dell: 100 ms); then the signal starts.
    /// The caller then places its planes by [`Fit`].
    ///
    /// # Errors
    /// [`NoClock`]; `power` was not called.
    pub fn on<B: RegisterBus>(
        regs: &mut B,
        mode: &Mode,
        panel: Panel,
        power: impl FnOnce(bool),
    ) -> Result<Self, NoClock> {
        let was = Self {
            sync: regs.read32(reg::DSCTRL),
            pll: regs.read32(reg::DISPPLL),
            config: regs.read32(LCD_CONFIG),
        };
        let off = was.sync & !DSCTRL_SYNCGEN_EN.mask();
        regs.write32(reg::DSCTRL, off);
        if !clock(regs, mode.pll) {
            clock(regs, was.pll);
            regs.write32(reg::DSCTRL, was.sync);
            return Err(NoClock);
        }
        for (at, v) in timing_registers(&mode.timing) {
            regs.write32(at, v);
        }
        let low = if mode.sync_low { VS_LOW | HS_LOW } else { 0 };
        let sync = off & !(VS_LOW | HS_LOW) | low;
        regs.write32(reg::DSCTRL, sync);
        regs.write32(LCD_CONFIG, config(panel));
        power(true);
        regs.write32(reg::DSCTRL, sync | DSCTRL_SYNCGEN_EN.mask());
        Ok(was)
    }

    /// Turns the monitor off and gives the panel, whose timing is `panel`,
    /// back to the 2700G as it was. False: the panel's clock did not lock
    /// in time (it is running all the same).
    pub fn off<B: RegisterBus>(
        self,
        regs: &mut B,
        panel: &PanelTiming,
        power: impl FnOnce(bool),
    ) -> bool {
        let sync = self.sync & !DSCTRL_SYNCGEN_EN.mask();
        regs.write32(reg::DSCTRL, sync);
        power(false);
        regs.write32(LCD_CONFIG, self.config);
        let locked = clock(regs, self.pll);
        for (at, v) in timing_registers(panel) {
            regs.write32(at, v);
        }
        regs.write32(reg::DSCTRL, self.sync);
        locked
    }
}

/// Sets the pixel clock and waits for its lock, a bounded time.
fn clock<B: RegisterBus>(regs: &mut B, v: u32) -> bool {
    regs.write32(reg::DISPPLL, v);
    (0..10_000).any(|_| regs.read32(reg::PLLSTAT) & 1 != 0)
}

const _: () = assert!(pll_for(25_175_000) == pll::SIXTY);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::X51V_VGA;
    use core::cell::Cell;
    use rp_hal_mock::MockBus;

    fn running() -> MockBus {
        let mut b = MockBus::new();
        b.preset(reg::DSCTRL, 0x8000_002A)
            .preset(reg::DISPPLL, pll::SIXTY)
            .preset(reg::PLLSTAT, 7)
            .preset(LCD_CONFIG, 0x2EFA_0000);
        b
    }

    #[test]
    fn the_words_are_the_ones_seen_and_read() {
        assert_eq!(PANEL_ONLY, 0x2EFA_0000); // measured on the X51v
        assert_eq!(config(Panel::Processor), 0x2EFB_000A); // Dell's, both lit
        assert_eq!(config(Panel::Off), 0x2EF2_000A);
        assert_eq!(clock_hz(pll::WM), 23_562_500);
    }

    #[test]
    fn every_signal_is_a_monitor_s_own() {
        for m in MODES {
            let t = m.timing;
            let line = u32::from(t.hactive + t.hfp + t.hsync + t.hbp);
            let lines = u32::from(t.vactive + t.vfp + t.vsync + t.vbp);
            let hz = clock_hz(m.pll);
            // VESA allows the clock 0.5 percent.
            assert!(hz.abs_diff(t.pixel_clock_hz) * 200 <= t.pixel_clock_hz);
            assert!(hz <= PIXEL_MAX_HZ);
            let centihertz = u64::from(hz) * 100 / u64::from(line * lines);
            assert!((5900..=6100).contains(&centihertz), "{centihertz}");
        }
    }

    #[test]
    fn a_picture_fills_as_much_as_it_can_and_stays_inside() {
        let f = fit(480, 640).unwrap();
        assert_eq!((f.mode, f.times, f.x, f.y), (MODES[2], 1, 272, 64));
        let f = fit(640, 480).unwrap();
        assert_eq!((f.mode, f.times, f.x, f.y), (MODES[0], 1, 0, 0));
        let f = fit(320, 240).unwrap();
        assert_eq!((f.mode, f.times, f.x, f.y), (MODES[0], 2, 0, 0));
        assert_eq!(fit(1281, 10), None);
        assert_eq!(fit(0, 10), None);
        for w in (1..1400).step_by(7) {
            for h in (1..1100).step_by(7) {
                if let Some(f) = fit(w, h) {
                    assert!(f.x + w * f.times <= f.mode.timing.hactive);
                    assert!(f.y + h * f.times <= f.mode.timing.vactive);
                }
            }
        }
    }

    #[test]
    fn on_and_off_leave_the_panel_as_it_was() {
        for panel in [Panel::Off, Panel::Processor] {
            let mut b = running();
            let power = Cell::new(false);
            let m = Monitor::on(&mut b, &MODES[2], panel, |on| power.set(on)).unwrap();
            assert!(power.get());
            assert_eq!(b.value(LCD_CONFIG), config(panel));
            assert_eq!(b.value(reg::DSCTRL), 0x8000_002A);
            assert_eq!(b.value(reg::DHT01), 136 << 16 | 1344);
            assert_eq!(b.value(reg::DVT01), 6 << 16 | 806);
            // The signal is stopped first and started last.
            let w = b.writes();
            assert_eq!(w.first(), Some(&(reg::DSCTRL, 0x2A)));
            assert_eq!(w.last(), Some(&(reg::DSCTRL, 0x8000_002A)));

            assert!(m.off(&mut b, &X51V_VGA, |on| power.set(on)));
            assert!(!power.get());
            assert_eq!(b.value(LCD_CONFIG), 0x2EFA_0000);
            assert_eq!(b.value(reg::DISPPLL), pll::SIXTY);
            assert_eq!(b.value(reg::DSCTRL), 0x8000_002A);
            for (at, v) in timing_registers(&X51V_VGA) {
                assert_eq!(b.value(at), v);
            }
        }
    }

    #[test]
    fn sync_is_high_where_the_signal_wants_it() {
        let mut b = running();
        let _on = Monitor::on(&mut b, &MODES[1], Panel::Off, |_| ()).unwrap();
        assert_eq!(b.value(reg::DSCTRL), 0x8000_0020);
    }

    #[test]
    fn no_clock_changes_nothing_and_switches_nothing_on() {
        let mut b = running();
        b.preset(reg::PLLSTAT, 6);
        let r = Monitor::on(&mut b, &MODES[3], Panel::Off, |_| panic!("switched on"));
        assert_eq!(r.unwrap_err(), NoClock);
        assert_eq!(b.value(reg::DISPPLL), pll::SIXTY);
        assert_eq!(b.value(reg::DSCTRL), 0x8000_002A);
        assert!(!b.writes().iter().any(|w| w.0 == LCD_CONFIG));
    }
}
