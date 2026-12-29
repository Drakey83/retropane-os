//! Which timing the 2700G's bus and the CF card run at in the OS (R1159).
//!
//! Both have a faster one of ours, shown on the X51v in test images only
//! (`rp-cs3bus` 2026-10-27, `rp-storfast` 2026-12-26). Each runs in the OS in
//! a build of its own first, so a fault names its own: until then the OS
//! writes the same words as kit 21, which the tests here hold.

use rp_drv_mbx_display::clock::{self, Applied, Cs3, Rung};
use rp_hal_api::RegisterBus;

/// A build with the 2700G's bus at ours (`RP_TODAY_CS3_FAST=1`).
pub const CS3_FAST: bool = option_env!("RP_TODAY_CS3_FAST").is_some();
/// A build with the CF card at its own timings (by DMA: `RP_TODAY_CF_DMA`) (`RP_TODAY_CF_FAST=1`).
pub const CF_FAST: bool = option_env!("RP_TODAY_CF_FAST").is_some();

/// The 2700G to the OS's rung and its bus with it: Windows Mobile's timing,
/// ours when `fast`. `None`: refused, and the caller puts Windows Mobile's
/// clock back.
pub fn top<B: RegisterBus>(
    regs: &mut B,
    delay_us: impl FnMut(u32),
    mut set_cs3: impl FnMut(Cs3),
    fast: bool,
) -> Option<Applied> {
    let a = clock::step(regs, Rung::TOP, delay_us, &mut set_cs3)?;
    if fast {
        set_cs3(clock::CS3_OURS);
    }
    Some(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_drv_mbx_display::clock::{MBXCLK, PLLSTAT};
    use rp_hal_pxa27x::diag::cs3_vlio;

    /// `MSC1` as Windows Mobile leaves it on the X51v (the probe).
    const WM: u32 = 0x2484_2481;

    /// Every word a step writes to `MSC1`, from Windows Mobile's.
    fn words(fast: bool) -> Vec<u32> {
        let mut bus = rp_hal_mock::MockBus::new();
        bus.preset(PLLSTAT, 7).preset(MBXCLK, 0x6);
        let (mut msc1, mut out) = (WM, Vec::new());
        let set = |(rdf, rdn, rrr)| {
            msc1 = cs3_vlio(msc1, rdf, rdn, rrr).expect("in range");
            out.push(msc1);
        };
        assert!(top(&mut bus, |_| (), set, fast).is_some());
        out
    }

    /// The words, not the flag: kit 21 wrote the long timing while the clock
    /// moved, then Windows Mobile's own, and nothing after it.
    #[test]
    fn the_default_build_writes_kit_21s_words() {
        assert_eq!(words(CS3_FAST), [0x79D4_2481, WM]);
        assert_eq!(words(true), [0x79D4_2481, WM, 0x1374_2481]);
    }
}
