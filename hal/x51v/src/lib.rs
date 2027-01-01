//! Board description for the Dell Axim X51v.
//!
//! Every hardware fact carries a [`Confidence`] and a source, following the
//! spec rules in `docs/CLEANROOM.md` §4. Facts marked [`Confidence::Guess`] must
//! be confirmed on the device before a driver relies on them.

#![no_std]
// Cold code built for size on the device (ADR-0005 rule 8).
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

pub mod atags;
pub mod board;
pub mod bootlog;
pub mod cardlog;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod cardsink;
pub mod cardwrite;
pub mod carve;
pub mod cfsocket;
#[cfg(all(target_arch = "arm", target_os = "none", not(feature = "user")))]
pub mod devices;
#[cfg(all(target_arch = "arm", target_os = "none", feature = "user"))]
#[path = "udevices.rs"]
pub mod devices;
pub mod flashguard;
pub mod kept;
#[cfg(any(
    test,
    all(target_arch = "arm", target_os = "none", not(feature = "user"))
))]
pub mod lowstandby;
#[cfg(any(
    test,
    all(target_arch = "arm", target_os = "none", not(feature = "user"))
))]
pub mod lowvolt;
pub mod panel;
pub mod savings;
pub mod vcore;

/// The device's model, as it names itself to a PC (MTP's model, ADR-0037
/// rule 12): from the board, so another board's port names its own.
pub const MODEL: &str = "Axim X51v";

/// How sure we are of a hardware fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confidence {
    /// Confirmed by a datasheet, or by working code *and* a test on the device.
    Confirmed,
    /// Supported by working prior code or several sources, not yet tested by us.
    Likely,
    /// Inferred; must be verified before use.
    Guess,
}

/// A region of the physical address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// Short identifier.
    pub name: &'static str,
    /// Physical base address.
    pub base: u32,
    /// Size in bytes.
    pub size: u32,
    /// How sure we are.
    pub confidence: Confidence,
    /// Where the fact comes from.
    pub source: &'static str,
}

impl Region {
    /// One past the last byte, as a `u64` so the top of the 4 GB space fits.
    #[must_use]
    pub const fn end(&self) -> u64 {
        self.base as u64 + self.size as u64
    }

    /// Whether the two regions share any address.
    #[must_use]
    pub const fn overlaps(&self, other: &Region) -> bool {
        (self.base as u64) < other.end() && (other.base as u64) < self.end()
    }
}

const PXA_MANUAL: &str = "PXA27x Developer's Manual, memory map";
const AXDROID: &str = "AxDroid board file (aximx50.c), facts only";

/// The X51v physical memory map, as currently understood.
pub const MEMORY_MAP: &[Region] = &[
    Region {
        name: "cs0_flash",
        base: 0x0000_0000,
        size: 0x0400_0000,
        confidence: Confidence::Likely,
        source: "docs/hw/flash.md: Dell's TrueFFS.dll and bootloader",
    },
    Region {
        name: "cs3_2700g",
        base: 0x0C00_0000,
        size: 0x0400_0000,
        confidence: Confidence::Likely,
        source: AXDROID,
    },
    Region {
        name: "cs4_cpld",
        base: 0x1000_0000,
        size: 0x0400_0000,
        confidence: Confidence::Likely,
        source: AXDROID,
    },
    Region {
        name: "pcmcia0_wifi",
        base: 0x2000_0000,
        size: 0x1000_0000,
        confidence: Confidence::Likely,
        source: AXDROID,
    },
    Region {
        name: "pcmcia1_cf",
        base: 0x3000_0000,
        size: 0x1000_0000,
        confidence: Confidence::Confirmed,
        source: PXA_MANUAL,
    },
    Region {
        name: "peripherals",
        base: 0x4000_0000,
        size: 0x0400_0000,
        confidence: Confidence::Confirmed,
        source: PXA_MANUAL,
    },
    Region {
        name: "lcd",
        base: 0x4400_0000,
        size: 0x0400_0000,
        confidence: Confidence::Confirmed,
        source: PXA_MANUAL,
    },
    Region {
        name: "memory_ctrl",
        base: 0x4800_0000,
        size: 0x0400_0000,
        confidence: Confidence::Confirmed,
        source: PXA_MANUAL,
    },
    Region {
        name: "sdram",
        base: 0xA800_0000,
        size: 64 * 1024 * 1024,
        confidence: Confidence::Confirmed,
        source: "Dell OAL address table (PA 0xA8000000, 64 MiB; docs/hw/memory-map.md) + HaRET ramaddr",
    },
];

/// Offset of the 2700G register block inside its chip-select window.
pub const MBX_REG_OFFSET: u32 = 0x03FE_0000;
/// Size of the modelled 2700G register window.
pub const MBX_REG_SIZE: u32 = 0x2_0000;
/// 2700G local memory size on the X51v (2700G7).
pub const MBX_VRAM_SIZE: u32 = 16 * 1024 * 1024;
/// Confidence in [`MBX_REG_OFFSET`]: Dell's display driver uses the block at
/// the matching virtual address (docs/hw/2700g.md), agreeing with AxDroid.
pub const MBX_REG_CONFIDENCE: Confidence = Confidence::Confirmed;

/// Looks up a region by name.
#[must_use]
pub fn region(name: &str) -> Option<&'static Region> {
    MEMORY_MAP.iter().find(|r| r.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_do_not_overlap() {
        for (i, a) in MEMORY_MAP.iter().enumerate() {
            for b in &MEMORY_MAP[i + 1..] {
                assert!(!a.overlaps(b), "{} overlaps {}", a.name, b.name);
            }
        }
    }

    #[test]
    fn regions_fit_in_32_bits_and_are_page_aligned() {
        for r in MEMORY_MAP {
            assert!(r.end() <= 1 << 32, "{} runs past 4 GB", r.name);
            assert_eq!(r.base % 4096, 0, "{} base not page aligned", r.name);
        }
    }

    #[test]
    fn mbx_registers_sit_inside_the_2700g_window() {
        let cs3 = region("cs3_2700g").unwrap();
        assert!(MBX_REG_OFFSET < cs3.size);
    }

    #[test]
    fn overlap_detection_works() {
        let a = Region {
            name: "a",
            base: 0,
            size: 0x100,
            confidence: Confidence::Guess,
            source: "",
        };
        let b = Region { base: 0xFF, ..a };
        let c = Region { base: 0x100, ..a };
        assert!(a.overlaps(&b));
        assert!(!a.overlaps(&c));
    }

    /// Every device window this HAL hands out (`va(region(..))` in
    /// devices.rs, and the CF socket's windows inside its region) is in the
    /// kernel's device map, or a program under the kernel panics on its
    /// first touch: the kernel's first X51v run (2026-11-23) did, on the CF
    /// card log's window.
    #[test]
    fn every_device_handed_out_is_in_the_kernel_map() {
        use rp_hal_pxa27x::devmap::{KERNEL_WINDOWS, translate};
        let src = include_str!("devices.rs");
        let mut seen = 0;
        for (i, _) in src.match_indices("va(region(\"") {
            let rest = &src[i + "va(region(\"".len()..];
            let name = &rest[..rest.find('"').unwrap()];
            seen += 1;
            let r = region(name).unwrap();
            if name == "cs0_flash" {
                // Dell's bootloader lives there: the running OS and its
                // apps have no way to it at all, only a test image has.
                assert!(translate(KERNEL_WINDOWS, r.base + 0x1000).is_none());
                continue;
            }
            assert!(
                translate(KERNEL_WINDOWS, r.base).is_some(),
                "{name} at {:#x} is handed out but not in the kernel map",
                r.base
            );
        }
        assert!(seen >= 6, "the scan found the hand-outs ({seen})");
        // Every PC Card socket's attribute and common windows (handed out
        // from the region's base plus an offset, which the scan above
        // cannot see: socket 0's Wi-Fi windows were missed that way until
        // the shell's own Wi-Fi panicked in the emulator, 2026-12-11).
        let mut sockets = 0;
        for (i, _) in src.match_indices("region(\"pcmcia") {
            let rest = &src[i + "region(\"".len()..];
            let name = &rest[..rest.find('"').unwrap()];
            let base = region(name).unwrap().base;
            sockets += 1;
            for off in [0x0800_0000u32, 0x0C00_0000] {
                for at in [base + off, base + off + 0xFFC] {
                    assert!(
                        translate(KERNEL_WINDOWS, at).is_some(),
                        "{name}'s window {at:#x} is handed out but not in the kernel map"
                    );
                }
            }
        }
        assert!(sockets >= 2, "both sockets' hand-outs found ({sockets})");
        let cs3 = region("cs3_2700g").unwrap();
        assert!(translate(KERNEL_WINDOWS, cs3.base + cs3.size - 4).is_some());
    }

    #[test]
    fn unknown_region_is_none() {
        assert!(region("nope").is_none());
    }
}
