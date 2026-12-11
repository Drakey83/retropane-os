//! What Game Mode grants a game (G7, os-build.md O4c): every device window
//! with its physical place, its address in the game, its rights, the clock
//! it needs and whether a DMA chain may name it. One table both sides read:
//! the kernel maps from it and enables the clocks, the HAL's user build
//! (`rp-hal-pxa27x`, feature `user`) turns each driver's physical address
//! into the game's through it, so the runner's drivers stay the bare
//! image's code.
//!
//! Page windows sit at [`GRANT_VA`](crate::GRANT_VA), one 4 KiB page each
//! in [`Device`] order; the 2700G's memory and register megabyte sit as
//! uncached sections at the top of the large region (one TLB entry a
//! megabyte, as the bare image's 1:1 map had them).

use crate::Device;

/// A device's clock-enable bit when it has none (always clocked).
pub const NO_CLOCK: u8 = 0xFF;

/// Where the 2700G's 16 MiB of memory sits in a game.
pub const VRAM_VA: u32 = 0x7E00_0000;
/// Where the megabyte holding the 2700G's registers sits in a game.
pub const MBX_REGS_VA: u32 = 0x7F00_0000;
/// The large region's end for a game holding the 2700G: the device
/// sections above it.
pub const LARGE_TOP: u32 = VRAM_VA;

const MIB: u32 = 1 << 20;

/// One device window a game may be granted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    /// Which.
    pub device: Device,
    /// Its physical base (a page's or a megabyte's).
    pub phys: u32,
    /// Its length: 4 KiB for a page window, whole megabytes for sections.
    pub len: u32,
    /// Written as well as read.
    pub write: bool,
    /// Its `CKEN` bit (the kernel enables it when it grants), or
    /// [`NO_CLOCK`].
    pub cken: u8,
    /// A DMA chain may name it (a FIFO or device memory): the kernel's
    /// `SYS_DMA` check accepts addresses inside it.
    pub dma_side: bool,
}

impl Grant {
    /// Where it sits in a game.
    #[must_use]
    pub const fn va(&self) -> u32 {
        match self.device {
            Device::Vram => VRAM_VA,
            Device::MbxRegs => MBX_REGS_VA,
            d => d.va() as u32,
        }
    }

    /// Mapped as sections (whole megabytes) rather than a page.
    #[must_use]
    pub const fn sections(&self) -> bool {
        self.len >= MIB
    }

    /// The game's address of physical `phys`, if it is inside this window.
    #[must_use]
    pub const fn va_of(&self, phys: u32) -> Option<u32> {
        if phys >= self.phys && phys - self.phys < self.len {
            Some(self.va() + (phys - self.phys))
        } else {
            None
        }
    }
}

const fn page(device: Device, phys: u32, write: bool, cken: u8, dma_side: bool) -> Grant {
    Grant {
        device,
        phys,
        len: 4096,
        write,
        cken,
        dma_side,
    }
}

impl Device {
    /// The device's window.
    #[must_use]
    pub const fn grant(self) -> Grant {
        match self {
            // The backlight.
            Self::Pwm0 => page(self, 0x40B0_0000, true, 0, false),
            // The OS timer, read only: a game's clock (its match registers
            // are the kernel's).
            Self::Ost => page(self, 0x40A0_0000, false, NO_CLOCK, false),
            // The DMA controller's channel status, read only (chains start
            // through `SYS_DMA`).
            Self::DmaStatus => page(self, 0x4000_0000, false, 24, false),
            // Keys, the stylus's pen line, the codec's and the screen's
            // pins.
            Self::Gpio => page(self, 0x40E0_0000, true, NO_CLOCK, false),
            Self::Keypad => page(self, 0x4150_0000, true, 19, false),
            // The codec's control bus (its registers at 0x680 of the page).
            Self::I2c => page(self, 0x4030_1000, true, 14, false),
            // The codec's sample bus: its FIFO is a DMA side.
            Self::I2s => page(self, 0x4040_0000, true, 8, true),
            // The touch screen's controller.
            Self::Ssp1 => page(self, 0x4100_0000, true, 23, false),
            // The card: its FIFOs are DMA sides.
            Self::Mmc => page(self, 0x4110_0000, true, 12, true),
            // The board's CPLD (CS4), its 0x20-byte register window.
            Self::Cpld => page(self, 0x1000_0000, true, NO_CLOCK, false),
            // The 2700G's memory (CS3's first 16 MiB): a DMA side (the
            // screen's and the textures' copies).
            Self::Vram => Grant {
                device: self,
                phys: 0x0C00_0000,
                len: 16 * MIB,
                write: true,
                cken: NO_CLOCK,
                dma_side: true,
            },
            // The megabyte holding the 2700G's 128 KiB register block
            // (CS3 + 0x3FE0000): a DMA side (the frame's chain feeds the
            // tile accelerator's window there).
            // The Bluetooth radio's UART: its FIFO is a DMA side (the
            // headset's media sent by the BTUART's channel, M7b).
            Self::BtUart => page(self, 0x4020_0000, true, 7, true),
            Self::MbxRegs => Grant {
                device: self,
                phys: 0x0FF0_0000,
                len: MIB,
                write: true,
                cken: NO_CLOCK,
                dma_side: true,
            },
        }
    }
}

/// Every window, in [`Device`] order.
pub const ALL: [Device; 13] = [
    Device::Pwm0,
    Device::Ost,
    Device::DmaStatus,
    Device::Gpio,
    Device::Keypad,
    Device::I2c,
    Device::I2s,
    Device::Ssp1,
    Device::Mmc,
    Device::Cpld,
    Device::Vram,
    Device::MbxRegs,
    Device::BtUart,
];

/// What the port runner is granted (os-build.md O4c): its screen, keys,
/// stylus, sound, card and board, the clock and the DMA status. Not the
/// interrupt controller, the clock manager or the memory controller: the
/// kernel's.
pub const RUNNER: [Device; 13] = ALL;

/// What the G7a probe game is granted: the clock and the DMA status.
pub const PROBE: [Device; 2] = [Device::Ost, Device::DmaStatus];

/// The game's address of physical `phys` among `granted`, if any window
/// holds it.
#[must_use]
pub fn va_of(granted: &[Device], phys: u32) -> Option<u32> {
    granted.iter().find_map(|d| d.grant().va_of(phys))
}

/// The grant holding the game's address `va` among `granted`, and the
/// physical address there.
#[must_use]
pub fn phys_of(granted: &[Device], va: u32) -> Option<(Grant, u32)> {
    granted.iter().find_map(|d| {
        let g = d.grant();
        let at = g.va();
        (va >= at && va - at < g.len).then(|| (g, g.phys + (va - at)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_window_is_aligned_apart_and_in_order() {
        for (i, d) in ALL.iter().enumerate() {
            let g = d.grant();
            assert_eq!(g.device, *d);
            assert_eq!(*d as usize, i, "ALL in Device order");
            if g.sections() {
                assert!(g.len.is_multiple_of(MIB) && g.phys.is_multiple_of(MIB));
                assert!(g.va().is_multiple_of(MIB));
                // Above the large region a game's heap may use, below the
                // kernel.
                assert!(g.va() >= LARGE_TOP && u64::from(g.va()) + u64::from(g.len) <= 0x8000_0000);
            } else {
                assert_eq!(g.len, 4096);
                assert!(g.phys.is_multiple_of(4096));
                assert_eq!(g.va() as usize, crate::GRANT_VA + i * 4096);
            }
            assert!(g.cken == NO_CLOCK || g.cken < 32);
        }
        // No two windows overlap, in either space.
        for a in ALL {
            for b in ALL {
                if a == b {
                    continue;
                }
                let (x, y) = (a.grant(), b.grant());
                assert!(
                    x.va() + x.len <= y.va() || y.va() + y.len <= x.va(),
                    "{a:?} {b:?}"
                );
                assert!(
                    x.phys + x.len <= y.phys || y.phys + y.len <= x.phys,
                    "{a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn addresses_go_both_ways_at_every_edge() {
        for d in ALL {
            let g = d.grant();
            for off in [0, 4, g.len - 4] {
                let va = va_of(&RUNNER, g.phys + off).unwrap();
                assert_eq!(va, g.va() + off);
                assert_eq!(phys_of(&RUNNER, va), Some((g, g.phys + off)));
            }
            // One past either end is not this window's.
            assert_ne!(g.va_of(g.phys + g.len), Some(g.va() + g.len));
            if g.phys > 0 {
                assert_eq!(g.va_of(g.phys - 4), None);
            }
        }
        // The registers the drivers use land inside their windows: the
        // 2700G's block, the codec's I2C, the OS timer's counter.
        assert_eq!(va_of(&RUNNER, 0x0FFE_0000), Some(MBX_REGS_VA + 0xE_0000));
        assert_eq!(
            va_of(&RUNNER, 0x4030_1680),
            Some(Device::I2c.va() as u32 + 0x680)
        );
        assert_eq!(
            va_of(&RUNNER, 0x40A0_0010),
            Some(Device::Ost.va() as u32 + 0x10)
        );
        // The clock manager and the interrupt controller are never granted.
        for kernel_only in [0x4130_0004, 0x40D0_0000, 0x4800_0000] {
            assert_eq!(va_of(&RUNNER, kernel_only), None);
        }
        // The probe holds only its two.
        assert_eq!(va_of(&PROBE, 0x40E0_0000), None);
        assert!(va_of(&PROBE, 0x40A0_0010).is_some());
    }
}
