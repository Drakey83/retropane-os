//! Which start an image may hand back from (quality audit C77).
//!
//! The loader starts an image with a token in `r0` (`handoff::launch_with`)
//! and keeps the same token in the run log's header; the image hands back
//! to the loader only if the two match. A soft reset keeps RAM, so a loader
//! and its open run log can outlive the boot that made them; an image HaRET
//! starts afterwards has `r0` = 0 (Linux's boot convention, as QEMU's) and
//! so finishes on its own screen instead of jumping into a loader whose USB
//! and card state are from before the reset.
//!
//! Rule 0: Linux and Windows Mobile hand nothing back (a boot is one way);
//! a RAM marker alone (our signature and open log, as before) can't tell
//! this boot from the last one, and a boot counter or the reset cause
//! (RCSR) would need every starter to keep it in step. The one thing a soft
//! reset always changes is who starts the image, and `r0` says that for
//! free: no new memory, no register of the CPU's, one compare.

/// A start's token: never 0 (what HaRET, QEMU and Linux's convention put
/// in `r0`), its low 4 bits clear (the run log's flags live there), mixed
/// from `seed` (the loader passes its OS timer; an odd multiplier is one to
/// one, so any 2^28 ticks give distinct tokens) and spread over all 28 bits,
/// so a stray `r0` from any other starter matches about once in 2^28.
#[must_use]
pub const fn token(seed: u32) -> u32 {
    let t = seed.wrapping_mul(0x9E37_79B1) << 4;
    if t == 0 { 0x10 } else { t }
}

/// Whether a hand-back is this start's: the image's `r0` is a token, and
/// the one the loader `logged` with the run log.
#[must_use]
pub const fn is_ours(r0: u32, logged: u32) -> bool {
    r0 != 0 && r0 & 0xF == 0 && r0 == logged
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn a_start_hands_back_only_with_its_own_token() {
        for seed in [0, 1, 0xF, 0x10, 12_345, 0x8000_0000, u32::MAX] {
            let t = token(seed);
            assert_ne!(t, 0, "{seed:#x}");
            assert_eq!(t & 0xF, 0, "{seed:#x}: the flags' bits");
            // The loader's own start returns.
            assert!(is_ours(t, t));
            // HaRET (or QEMU) after a soft reset: r0 = 0, log left open.
            assert!(!is_ours(0, t));
            // A log with no token (an old loader) never matches.
            assert!(!is_ours(t, 0));
            assert!(!is_ours(0, 0));
            // Another start's token, or the flags' bits in r0.
            assert!(!is_ours(token(seed.wrapping_add(1)), t));
            assert!(!is_ours(t | 2, t | 2));
        }
    }

    #[test]
    fn tokens_spread_over_the_timers_ticks() {
        // Starts a tick apart, or a second apart (3.25 MHz), differ.
        let mut seen = std::collections::HashSet::new();
        for i in 0..100_000u32 {
            assert!(seen.insert(token(i)), "tick {i}");
        }
        for s in 0..1000u32 {
            assert_ne!(token(s * 3_250_000), token((s + 1) * 3_250_000));
        }
    }
}
