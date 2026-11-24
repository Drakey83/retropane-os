//! A game's clock profiles (G7a-2, `SYS_CLOCK`): the game names a profile,
//! never a register, and the kernel works out the PXA270's operating point
//! and CS3's bus timing from it.
//!
//! - **ADR-0031's points only**, never past Dell's 624 MHz (a point past
//!   Intel's rating waits for the per-device self-test, R71).
//! - **Never faster than the session ran:** the kernel doesn't drive the
//!   core voltage, so the point found when the game started carries the
//!   voltage there is; a profile whose core clock is above it keeps the
//!   session's point instead (the core's voltage need rises with its
//!   clock: ADR-0031's table), so a game always gets the fastest the
//!   voltage allows, and the call answers with the clock it got.
//! - **CS3 at one of Dell's two tiers**, the one ADR-0035's rung needs:
//!   Windows Mobile's for the ladder's rungs (99.67 MHz and up), the long
//!   one while the game's 2700G clock moves (safe at any clock).
//!
//! Every profile keeps the fast bus and the memory clock at 208 MHz (the
//! points from 208 MHz up), so CS3's timing in memory clocks means the same
//! nanoseconds under each. Pure: the kernel applies it (`clocks::change`,
//! `diag::set_cs3_vlio`) and puts the found clocks back on every way out.

/// CS3's VLIO timing: RDF, RDN, RRR (`diag::cs3_vlio`'s fields).
pub type Cs3 = (u32, u32, u32);

/// CS3 as Windows Mobile leaves it (Dell's tier for 99 MHz and up):
/// `rp-drv-mbx-display::clock::CS3_WM`.
pub const CS3_WM: Cs3 = (8, 4, 2);
/// Dell's long tier, safe at any 2700G clock: `clock::CS3_LONG`.
pub const CS3_LONG: Cs3 = (13, 9, 7);

/// A profile's operating point: the core PLL's L and 2N and the turbo bit
/// (the fast bus and the alternate memory clock always on, as every
/// ADR-0031 point has them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cpu {
    /// The run multiplier.
    pub l: u8,
    /// The turbo multiplier (2N).
    pub n2: u8,
    /// Turbo on.
    pub turbo: bool,
}

impl Cpu {
    /// The core clock in kHz: 13 MHz x L, x 2N / 2 in turbo.
    #[must_use]
    pub const fn core_khz(self) -> u32 {
        let run = 13_000 * self.l as u32;
        if self.turbo {
            run * self.n2 as u32 / 2
        } else {
            run
        }
    }
}

/// Dell's 624 MHz point (ADR-0031's top): L 16, 2N 6, turbo.
pub const AT_624: Cpu = Cpu {
    l: 16,
    n2: 6,
    turbo: true,
};
/// 208 MHz: the run clock alone (L 16, turbo off), bus and memory as at
/// 624 MHz.
pub const AT_208: Cpu = Cpu {
    l: 16,
    n2: 2,
    turbo: false,
};

/// The profiles a game may name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Profile {
    /// The session's clocks and CS3 timing as the game found them.
    Full = 0,
    /// Dell's 624 MHz, CS3 at Windows Mobile's tier.
    Game = 1,
    /// 624 MHz, CS3's long tier: while the game moves its 2700G's clock.
    GpuMoving = 2,
    /// 208 MHz, CS3 at Windows Mobile's tier: a menu or a pause.
    Quiet = 3,
}

impl Profile {
    /// The profile numbered `n`, or `None`.
    #[must_use]
    pub const fn from_u32(n: u32) -> Option<Self> {
        Some(match n {
            0 => Self::Full,
            1 => Self::Game,
            2 => Self::GpuMoving,
            3 => Self::Quiet,
            _ => return None,
        })
    }
}

/// What a profile asks the kernel to set: `None` puts back what was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    /// The operating point.
    pub cpu: Option<Cpu>,
    /// CS3's timing.
    pub cs3: Option<Cs3>,
}

/// The settings for profile `n`, the session having run its core at
/// `found_khz`: a profile's point faster than that keeps the session's
/// (`cpu: None`). `None` for an unknown profile.
#[must_use]
pub const fn want(n: u32, found_khz: u32) -> Option<Want> {
    let Some(p) = Profile::from_u32(n) else {
        return None;
    };
    let (cpu, cs3) = match p {
        Profile::Full => (None, None),
        Profile::Game => (Some(AT_624), Some(CS3_WM)),
        Profile::GpuMoving => (Some(AT_624), Some(CS3_LONG)),
        Profile::Quiet => (Some(AT_208), Some(CS3_WM)),
    };
    let cpu = match cpu {
        Some(c) if c.core_khz() > found_khz => None,
        c => c,
    };
    Some(Want { cpu, cs3 })
}

/// CS3's RDF, RDN and RRR as `MSC1` holds them (its upper half: RDF bits
/// 23-20, RDN 27-24, RRR 30-28), to put a found timing back.
#[must_use]
pub const fn cs3_of(msc1: u32) -> Cs3 {
    ((msc1 >> 20) & 0xF, (msc1 >> 24) & 0xF, (msc1 >> 28) & 0x7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_points_are_adr_0031s() {
        assert_eq!(AT_624.core_khz(), 624_000);
        assert_eq!(AT_208.core_khz(), 208_000);
        // Both run at 208 MHz: the bus and memory clocks don't move.
        assert_eq!(13_000 * u32::from(AT_624.l), 208_000);
        assert_eq!(AT_624.l, AT_208.l);
    }

    #[test]
    fn each_profile_names_its_point_and_tier() {
        let w = |n| want(n, 624_000);
        assert_eq!(
            w(0),
            Some(Want {
                cpu: None,
                cs3: None
            })
        );
        assert_eq!(
            w(1),
            Some(Want {
                cpu: Some(AT_624),
                cs3: Some(CS3_WM)
            })
        );
        assert_eq!(
            w(2),
            Some(Want {
                cpu: Some(AT_624),
                cs3: Some(CS3_LONG)
            })
        );
        assert_eq!(
            w(3),
            Some(Want {
                cpu: Some(AT_208),
                cs3: Some(CS3_WM)
            })
        );
        for n in [4, 7, 0xFF, u32::MAX] {
            assert_eq!(w(n), None, "{n}");
        }
    }

    #[test]
    fn never_faster_than_the_session_ran() {
        let cpu = |n, found| want(n, found).map(|w| w.cpu);
        // At 624 found: each its own; just below (the emulator's 520, or
        // 416): 624 keeps the session's point, 208 doesn't; below 208:
        // every profile keeps it. The CS3 tier is the profile's either way.
        assert_eq!(cpu(1, 624_000), Some(Some(AT_624)));
        assert_eq!(cpu(1, 623_999), Some(None));
        assert_eq!(cpu(2, 520_000), Some(None));
        assert_eq!(want(2, 520_000).map(|w| w.cs3), Some(Some(CS3_LONG)));
        assert_eq!(cpu(3, 208_000), Some(Some(AT_208)));
        assert_eq!(cpu(3, 207_999), Some(None));
        assert_eq!(cpu(0, 0), Some(None), "putting back is never refused");
        // Never past 624, whatever was found (a C2 test image's 832).
        for n in 0..4 {
            if let Some(Want { cpu: Some(c), .. }) = want(n, 832_000) {
                assert!(c.core_khz() <= 624_000);
            }
        }
    }

    #[test]
    fn cs3_fields_read_back_from_msc1() {
        // Windows Mobile's MSC1 (docs/hw: 0x2484_2481) and Dell's long one.
        assert_eq!(cs3_of(0x2484_2481), CS3_WM);
        assert_eq!(cs3_of(0x79D4_2481), CS3_LONG);
        // Edges: every field at its widest, the RBUFF bit (31) not RRR's.
        assert_eq!(cs3_of(0xFFF0_0000), (0xF, 0xF, 0x7));
        assert_eq!(cs3_of(0x000F_FFFF), (0, 0, 0));
    }
}
