//! Which of the battery's savings are on in this run (R659, ADR-0031's
//! amendment "The savings in a kit"). None until the OS is up, has read what
//! the card says of the last start and has allowed them ([`allow`]); nothing
//! turns one off again in the same run, so no driver sees it change twice.
//!
//! Rule 0: Windows Mobile's power manager is on from its first instruction,
//! and one that hangs hangs at every start. Ours come on last, by themselves,
//! and stay off after a start they spoiled.

use core::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// Dell's 1,163 mV at 208 MHz.
pub const VOLTS: u8 = 1;
/// His 1,050 mV at 104 MHz.
pub const DEEP: u8 = 1 << 1;
/// The three clocks nothing uses, off.
pub const CLOCKS: u8 = 1 << 2;
/// The 2700G's memory, cores and PLL asleep on a still screen.
pub const CHIP: u8 = 1 << 3;
/// The sound's and the Wi-Fi chip's lines low while they have no supply.
pub const LINES: u8 = 1 << 4;
/// The panel's supplies off with its light.
pub const PANEL: u8 = 1 << 5;
/// A lit screen left alone at the low clock.
pub const LIT: u8 = 1 << 6;
/// The log's lines gathered while the voltage is low.
pub const LOG: u8 = 1 << 7;

/// Those a kit has. One that fails its check is taken out of this line.
const ALL: u8 = VOLTS | DEEP | CLOCKS | CHIP | LINES | PANEL | LIT | LOG;

const fn none(v: Option<&str>) -> bool {
    matches!(v, Some(v) if v.len() == 1 && v.as_bytes()[0] == b'0')
}

/// Those in this build: a kit's, but none in a measuring build, which
/// switches each by itself, nor in the drivers' test (`RP_TODAY_DRIVERS`),
/// whose figures are at the full clock, nor with `RP_SAVINGS=0`.
pub const KIT: u8 = if option_env!("RP_DRAW_RUN").is_some()
    || option_env!("RP_EIGHT_COLORS").is_some()
    || option_env!("RP_TODAY_DRIVERS").is_some()
    || none(option_env!("RP_SAVINGS"))
{
    0
} else {
    ALL
};

static ALLOWED: AtomicU8 = AtomicU8::new(0);

/// `parts` from now on, of those in the build.
pub fn allow(parts: u8) {
    ALLOWED.fetch_or(parts & KIT, Relaxed);
}

/// Whether `part` may be used now. `forced`: its own build switch is set (a
/// check's or a measuring run's), which asks nothing of the card.
#[must_use]
pub fn on(part: u8, forced: bool) -> bool {
    forced || KIT & part != 0 && ALLOWED.load(Relaxed) & part != 0
}

/// Whether `part` is in the build at all, so what is not costs no code.
#[must_use]
pub const fn built(part: u8, forced: bool) -> bool {
    forced || KIT & part != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (one test: the allowance is one for the whole program)
    #[test]
    fn none_is_on_until_allowed_and_then_only_that_one() {
        assert_eq!(KIT, ALL, "the tests are a kit's build");
        for k in 0..8 {
            assert!(built(1 << k, false) && !on(1 << k, false) && on(1 << k, true));
        }
        allow(CLOCKS);
        for k in 0..8 {
            assert_eq!(on(1 << k, false), 1 << k == CLOCKS);
        }
    }
}
