//! How often a running counter is written to the run log (the living sky's
//! "N steps, M of them moved something" line).
//!
//! Iterate, don't imitate (rule 0): the textbook heartbeat writes on a fixed
//! period; the sky's line every 5 s filled the 256 KB card log in 5.2 hours
//! (run today-0012 on the X51v, 2026-11-24: 3,754 lines, 79% of the log) and
//! the crash after it went unrecorded. Ours writes the first lines 5 s apart,
//! doubles the gap while the pace holds (up to 5 minutes), and goes back to
//! 5 s the moment the pace changes by a quarter or more: an 8-hour run costs
//! ~100 lines, and a stall or a slowdown still shows at 5 s detail.

/// The first gap and the one a change of pace goes back to.
pub const FIRST_MS: u64 = 5_000;
/// The longest gap while the pace holds.
pub const MOST_MS: u64 = 300_000;

/// Steps a minute over a window of `ms` (0 for an empty window).
#[must_use]
pub fn per_minute(steps: u32, ms: u64) -> u32 {
    if ms == 0 {
        return 0;
    }
    u32::try_from(u64::from(steps) * 60_000 / ms).unwrap_or(u32::MAX)
}

/// The gap until the next line, after a window with pace `now` (steps a
/// minute) that followed one with pace `before` and a gap of `gap`.
#[must_use]
pub fn next_gap(gap: u64, before: u32, now: u32) -> u64 {
    let (lo, hi) = (before.min(now), before.max(now));
    // A change of a quarter or more (integers: 4 * |a - b| >= max).
    if u64::from(hi - lo) * 4 >= u64::from(hi).max(1) && hi > 0 {
        FIRST_MS
    } else {
        (gap.saturating_mul(2)).min(MOST_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_steady_pace_doubles_the_gap_up_to_five_minutes() {
        let mut gap = FIRST_MS;
        let mut lines = 0;
        let mut t = 0;
        while t < 8 * 3_600_000 {
            t += gap;
            lines += 1;
            gap = next_gap(gap, 1800, 1810);
        }
        assert_eq!(gap, MOST_MS);
        assert!(lines < 110, "{lines} lines in 8 hours");
    }

    #[test]
    fn a_change_of_a_quarter_goes_back_to_five_seconds_and_less_does_not() {
        assert_eq!(next_gap(MOST_MS, 1800, 1300), FIRST_MS, "slower");
        assert_eq!(next_gap(MOST_MS, 1800, 2400), FIRST_MS, "faster");
        assert_eq!(next_gap(MOST_MS, 1800, 0), FIRST_MS, "stalled");
        assert_eq!(next_gap(MOST_MS, 0, 600), FIRST_MS, "started");
        assert_eq!(
            next_gap(40_000, 1800, 1500),
            80_000,
            "a sixth slower: holds"
        );
        assert_eq!(next_gap(40_000, 0, 0), 80_000, "still nothing: holds");
    }

    #[test]
    fn the_pace_is_steps_a_minute() {
        assert_eq!(per_minute(150, 5_000), 1_800);
        assert_eq!(per_minute(0, 5_000), 0);
        assert_eq!(per_minute(5, 0), 0);
        assert_eq!(per_minute(u32::MAX, 1), u32::MAX);
    }
}
