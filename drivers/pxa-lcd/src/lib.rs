//! The processor's own LCD controller, lighting the X51v's panel through the
//! 2700G (docs/hw/2700g.md "Desk step 7", ADR-0022's amendment): while the
//! 2700G shows a monitor, or for a still face with the 2700G at rest.
//!
//! It reads its picture from memory by itself, over and over, so the
//! picture's size is its cost. Dell has one 16-bit picture in main memory.
//! Here a picture may also have 256, 16 or 4 colors: a 16-color screen is
//! 153,600 bytes and fits the processor's 256 KB of internal memory, so a
//! clock face needs neither the 2700G nor main memory.
//!
//! **Never run on an X51v.** The caller turns the controller's clock on
//! (`CKEN` bit 16) and gives it its pins ([`PINS`]) first, and only then
//! hands the panel's port over
//! (`rp_drv_mbx_display::monitor::Panel::Processor`).
#![no_std]
#![forbid(unsafe_code)]

use rp_hal_api::RegisterBus;

/// Where the controller's registers are.
pub const BASE: usize = 0x4400_0000;
/// The panel's pins, each in alternate function 2 (as Dell's driver).
pub const PINS: core::ops::RangeInclusive<u8> = 58..=77;
/// The panel's width.
pub const WIDTH: u32 = 480;
/// The panel's height.
pub const HEIGHT: u32 = 640;

const LCCR0: usize = 0x000;
const LCCR1: usize = 0x004;
const LCCR2: usize = 0x008;
const LCCR3: usize = 0x00C;
const LCCR5: usize = 0x014;
const FBR0: usize = 0x020;
const LCSR1: usize = 0x034;
const LCSR0: usize = 0x038;
const FDADR0: usize = 0x200;

const ENABLE: u32 = 1;
const DISABLE_AT_FRAME_END: u32 = 1 << 10;
/// `LCCR0` with every interrupt masked, for an active (TFT) panel: Dell's.
const QUIET: u32 = 0x01B0_08F8;
/// `LCSR0`: the last picture finished after a disable.
const DONE: u32 = 1;
/// `LCCR3`: both sync signals low while active, data on the falling edge:
/// Dell's for this panel, and what the 2700G gives it.
const POLARITY: u32 = 7 << 20;
/// A descriptor's command: this transfer fills the palette.
const PALETTE: u32 = 1 << 26;

/// Colors a picture may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// 4 colors from the palette: 76,800 bytes a screen.
    Four,
    /// 16 colors from the palette: 153,600 bytes.
    Sixteen,
    /// 256 colors from the palette: 307,200 bytes.
    Many,
    /// RGB565, no palette: 614,400 bytes.
    Rgb565,
}

impl Depth {
    const fn code(self) -> u32 {
        match self {
            Self::Four => 1,
            Self::Sixteen => 2,
            Self::Many => 3,
            Self::Rgb565 => 4,
        }
    }

    /// A whole screen's bytes.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        WIDTH * HEIGHT * (1 << self.code()) / 8
    }

    /// The palette's bytes, two a color.
    #[must_use]
    pub const fn palette_bytes(self) -> u32 {
        match self {
            Self::Rgb565 => 0,
            _ => 2 << (1 << self.code()),
        }
    }
}

/// The three timing words for one speed of the controller's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    lccr1: u32,
    lccr2: u32,
    lccr3: u32,
    /// The pixel clock.
    pub pixel_hz: u32,
    /// Pixels in a line, the hidden ones too.
    pub line: u32,
}

/// Lines in a picture, the hidden ones too: what the 2700G gives this
/// panel, proven on the X51v (one before, two of sync, one after).
pub const LINES: u32 = 644;
const SYNC: u32 = 64;
const AFTER_SYNC: u32 = 16;

impl Timing {
    /// 60 pictures a second from the controller's clock `lclk` (Hz), inside
    /// the panel maker's limits (Sharp LCP-04006A table 7: 19.4 to 28 MHz,
    /// 35.5 to 39.5 thousand lines a second). `None` if that clock can't.
    /// The clock follows the processor's: ask again before it changes.
    #[must_use]
    pub const fn at(lclk: u32) -> Option<Self> {
        let mut pcd = 0;
        while pcd < 256 {
            let hz = lclk / (2 * (pcd + 1));
            if hz <= 28_000_000 {
                let per_second = 60 * LINES;
                let line = (hz + per_second / 2) / per_second;
                let shown = SYNC + AFTER_SYNC + WIDTH;
                if hz < 19_400_000 || line <= shown || line - shown > 256 {
                    return None;
                }
                let before_sync = line - shown;
                return Some(Self {
                    lccr1: (AFTER_SYNC - 1) << 24
                        | (before_sync - 1) << 16
                        | (SYNC - 1) << 10
                        | (WIDTH - 1),
                    lccr2: 1 << 24 | 1 << 16 | 1 << 10 | (HEIGHT - 1),
                    lccr3: POLARITY | pcd,
                    pixel_hz: hz,
                    line,
                });
            }
            pcd += 1;
        }
        None
    }

    /// Bytes a second read from memory for a picture of `depth`.
    #[must_use]
    pub const fn traffic(&self, depth: Depth) -> u32 {
        // Pictures a second first, in hundredths, to stay in 32 bits.
        let centi = self.pixel_hz / self.line * 100 / LINES;
        depth.bytes() / 100 * centi
    }
}

/// The controller's clock (Hz) at the processor's `L` (`CCCR` bits 4-0).
#[must_use]
pub const fn lclk_hz(l: u32) -> Option<u32> {
    match l {
        2..=7 => Some(13_000_000 * l),
        8..=16 => Some(6_500_000 * l),
        17..=31 => Some(3_250_000 * l),
        _ => None,
    }
}

/// A picture the controller shows, by physical addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The pixels, on a 16-byte boundary.
    pub pixels: u32,
    /// The palette (RGB565 a color), on a 16-byte boundary; not read for
    /// [`Depth::Rgb565`].
    pub palette: u32,
    /// How many colors.
    pub depth: Depth,
}

/// The controller's list: written by the caller at a physical address on a
/// 16-byte boundary, uncached, and left alone while the panel is lit.
pub type List = [u32; 8];

impl Picture {
    /// The list for this picture, to stand at physical address `at`: the
    /// palette if it has one, then the pixels, for ever. `None` if an
    /// address is off its boundary.
    #[must_use]
    pub const fn list(&self, at: u32) -> Option<List> {
        if (at | self.pixels) & 15 != 0 {
            return None;
        }
        let bytes = self.depth.bytes();
        let palette = self.depth.palette_bytes();
        if palette == 0 {
            return Some([at, self.pixels, 0, bytes, 0, 0, 0, 0]);
        }
        if self.palette & 15 != 0 {
            return None;
        }
        // The palette is read once a picture: a color changes at once.
        let pixels_at = at + 16;
        Some([
            pixels_at,
            self.palette,
            0,
            PALETTE | palette,
            at,
            self.pixels,
            0,
            bytes,
        ])
    }
}

/// Starts the controller on the list at physical address `list`.
pub fn start<B: RegisterBus>(regs: &mut B, timing: &Timing, depth: Depth, list: u32) {
    regs.write32(LCCR0, 0);
    // What an earlier use left: masks on, status cleared, no list waiting.
    regs.write32(LCCR5, 0x3F3F_3F3F);
    regs.write32(FBR0, 0);
    regs.write32(LCSR0, 0x7FF);
    regs.write32(LCSR1, 0x3E3F_3F3F);
    regs.write32(LCCR1, timing.lccr1);
    regs.write32(LCCR2, timing.lccr2);
    regs.write32(LCCR3, timing.lccr3 | depth.code() << 24);
    regs.write32(FDADR0, list);
    regs.write32(LCCR0, QUIET);
    regs.write32(LCCR0, QUIET | ENABLE);
}

/// Stops it at the end of the picture it is on, so the panel never sees half
/// of one (Dell cuts it short). `wait` is asked for a pause each time round;
/// false if the end never came within `tries`, and it is then cut short.
pub fn stop<B: RegisterBus>(regs: &mut B, tries: u32, mut wait: impl FnMut()) -> bool {
    if regs.read32(LCCR0) & ENABLE == 0 {
        return true;
    }
    regs.write32(LCSR0, DONE);
    regs.write32(LCCR0, QUIET | ENABLE | DISABLE_AT_FRAME_END);
    for _ in 0..tries {
        if regs.read32(LCSR0) & DONE != 0 {
            return true;
        }
        wait();
    }
    regs.write32(LCCR0, 0);
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_mock::MockBus;

    #[test]
    fn dell_s_own_words_read_as_this_panel() {
        // LCCR1 0x484811DF, LCCR2 0x0306027F, LCCR3 0x04700001 (ddi_2700g).
        assert_eq!(0x4848_11DF & 0x3FF, WIDTH - 1);
        assert_eq!(0x0306_027F & 0x3FF, HEIGHT - 1);
        assert_eq!(0x0470_0001 & !0xFF, POLARITY | Depth::Rgb565.code() << 24);
        // At 104 MHz: 26 MHz, 631 pixels a line, over the panel's 39.5 kHz.
        let line = 480 + (0x11DF >> 10 & 63) + 1 + 73 + 73;
        assert_eq!(line, 631);
        assert!(26_000_000 / line > 39_500);
    }

    #[test]
    fn every_clock_it_takes_is_inside_the_panel_s_limits() {
        let mut taken = 0;
        for l in 2..=31 {
            let lclk = lclk_hz(l).unwrap();
            let Some(t) = Timing::at(lclk) else { continue };
            taken += 1;
            assert!((19_400_000..=28_000_000).contains(&t.pixel_hz), "L {l}");
            assert!((35_500..=39_500).contains(&(t.pixel_hz / t.line)), "L {l}");
            let centi = u64::from(t.pixel_hz) * 100 / u64::from(t.line * LINES);
            assert!((5990..=6010).contains(&centi), "L {l}: {centi}");
            // The words say what the numbers do.
            let f = |v: u32, at: u32, mask: u32| (v >> at & mask) + 1;
            let line = f(t.lccr1, 0, 0x3FF)
                + f(t.lccr1, 10, 0x3F)
                + f(t.lccr1, 16, 0xFF)
                + f(t.lccr1, 24, 0xFF);
            assert_eq!(line, t.line);
            let lines = f(t.lccr2, 0, 0x3FF)
                + f(t.lccr2, 10, 0x3F)
                + (t.lccr2 >> 16 & 0xFF)
                + (t.lccr2 >> 24);
            assert_eq!(lines, LINES);
            assert_eq!(lclk / (2 * ((t.lccr3 & 0xFF) + 1)), t.pixel_hz);
        }
        assert_eq!(taken, 12);
        // Every speed Dell's table and ours use (clocks.md): L 7, 8 and 16.
        for l in [7, 8, 16] {
            assert!(Timing::at(lclk_hz(l).unwrap()).is_some(), "L {l}");
        }
        assert_eq!(lclk_hz(1), None);
    }

    #[test]
    fn sizes_and_what_fits_inside() {
        assert_eq!(Depth::Rgb565.bytes(), 614_400);
        assert_eq!(Depth::Sixteen.bytes(), 153_600);
        assert_eq!(Depth::Four.bytes(), 76_800);
        assert_eq!(Depth::Four.palette_bytes(), 8);
        assert_eq!(Depth::Sixteen.palette_bytes(), 32);
        assert_eq!(Depth::Many.palette_bytes(), 512);
        assert!(Depth::Sixteen.bytes() + 32 + 32 <= 256 * 1024);
        let t = Timing::at(104_000_000).unwrap();
        let (all, few) = (t.traffic(Depth::Rgb565), t.traffic(Depth::Four));
        assert!((36_000_000..37_000_000).contains(&all), "{all}");
        assert_eq!(all / few, 8);
    }

    #[test]
    fn a_list_goes_round() {
        let p = Picture {
            pixels: 0xA3F0_0000,
            palette: 0xA3EF_FFE0,
            depth: Depth::Sixteen,
        };
        let l = p.list(0xA3EF_FF00).unwrap();
        assert_eq!(l[0], 0xA3EF_FF10); // palette, then
        assert_eq!(l[3], PALETTE | 32);
        assert_eq!(l[4], 0xA3EF_FF00); // pixels, then the palette again
        assert_eq!(l[7], 153_600);
        let whole = Picture {
            depth: Depth::Rgb565,
            ..p
        };
        assert_eq!(
            whole.list(0xA3EF_FF00).unwrap()[..4],
            [0xA3EF_FF00, 0xA3F0_0000, 0, 614_400]
        );
        assert_eq!(p.list(0xA3EF_FF08), None);
        assert_eq!(Picture { pixels: 4, ..p }.list(0), None);
        assert_eq!(Picture { palette: 4, ..p }.list(0), None);
    }

    #[test]
    fn it_starts_last_and_stops_at_a_picture_s_end() {
        let mut b = MockBus::new();
        let t = Timing::at(104_000_000).unwrap();
        start(&mut b, &t, Depth::Rgb565, 0xA3EF_FF00);
        assert_eq!(b.writes().last(), Some(&(LCCR0, QUIET | ENABLE)));
        assert_eq!(b.value(FDADR0), 0xA3EF_FF00);
        assert_eq!(b.value(LCCR3), 0x0470_0001); // Dell's, to the bit
        b.script_reads(LCSR0, &[0, 0, 1]);
        let mut pauses = 0;
        assert!(stop(&mut b, 10, || pauses += 1));
        assert_eq!(pauses, 2);
        assert_eq!(b.value(LCCR0) & DISABLE_AT_FRAME_END, DISABLE_AT_FRAME_END);
    }

    #[test]
    fn it_is_cut_short_when_no_end_comes_and_left_alone_when_off() {
        let mut b = MockBus::new();
        assert!(stop(&mut b, 3, || ()));
        assert!(b.writes().is_empty());
        b.preset(LCCR0, QUIET | ENABLE);
        b.script_reads(LCSR0, &[0, 0, 0]);
        assert!(!stop(&mut b, 3, || ()));
        assert_eq!(b.value(LCCR0), 0);
    }
}
