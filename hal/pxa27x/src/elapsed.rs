//! Elapsed time that outlasts the OS timer's wrap.
//!
//! `OSCR0` counts at 3.25 MHz in 32 bits, so it wraps every 1,321.5 s (22 min
//! 1.5 s). `ticks().wrapping_sub(t0)` is right only for spans shorter than
//! that; a longer span silently comes out small. That froze
//! `rp-screen-measure` 22 minutes into a 26-minute run (2026-10-17): its next
//! patch was due just past the wrap, and "milliseconds since the start" fell
//! back to zero and never reached it.
//!
//! [`Elapsed`] keeps a 64-bit tick total and folds in the counter's
//! difference on every read, so it stays right for any length of run as long
//! as it is read at least once per wrap (every wait loop reads it far more
//! often than that). Any span that can exceed a few minutes uses it.

/// OS timer frequency (`OSCR0`).
pub const TICK_HZ: u32 = 3_250_000;

/// The longest span `ticks().wrapping_sub(t0)` measures correctly, in
/// milliseconds (2^32 ticks at 3.25 MHz).
pub const WRAP_MS: u64 = (1u64 << 32) * 1000 / TICK_HZ as u64;

/// Whether a sleep until OS-timer value `at` is over at `now`: a signal,
/// the caller's own condition, the alarm's tick, or `at` itself reached.
///
/// The last is what the alarm's tick stands for, read off the counter: a
/// tick can be lost. `rt::set_alarm` (the scheduler arming a thread's
/// deadline while the loop sleeps) clears the timer's match flag before
/// re-arming, so a match of the sleeper's deadline pending behind masked
/// interrupts was cleared with it, and the deadline, passed, was armed for
/// no more. Waiting for the tick then waited forever: the sleeper napped,
/// each nap a wait for a passed deadline that returned at once, the CPU
/// circling through `set_alarm` with IRQs masked, no thread checking in
/// (kit os-0035's motion run on the X51v, 2026-12-15: `FAULT RunLimit` in
/// `set_alarm`, the carousel just opened).
#[must_use]
pub const fn sleep_over(signalled: bool, ready: bool, ticked: bool, at: u32, now: u32) -> bool {
    signalled || ready || ticked || at.wrapping_sub(now) as i32 <= 0
}

/// Reads of the counter in a row with the same value after which it is
/// taken as standing still (quality audit C126). It moves every 308 ns and
/// a read is at least one core cycle (1.6 ns at 624 MHz), so a running
/// counter gives at most ~200.
pub const DEAD_READS: u32 = 100_000;

/// How many counter reads stand for one tick once the counter stands
/// still: a read taken as 50 ns (an estimate, not measured on the X51v).
pub const READS_PER_TICK: u32 = 6;

/// A timed wait that ends even with the OS timer standing still (quality
/// audit C126: a crash report must get home whatever broke). By the
/// counter while it moves; once [`DEAD_READS`] reads agree, what is left
/// is counted off in reads instead, roughly timed.
#[derive(Clone, Copy, Debug)]
pub struct Wait {
    start: u32,
    ticks: u32,
    last: u32,
    same: u32,
    left: Option<u32>,
}

impl Wait {
    /// A wait of `ticks` from the counter's value `now`.
    #[must_use]
    pub const fn new(now: u32, ticks: u32) -> Self {
        Self {
            start: now,
            ticks,
            last: now,
            same: 0,
            left: None,
        }
    }

    /// Whether the wait is over, the counter just read as `now`. Call it in
    /// a loop with a fresh reading each time.
    // One copy for every caller (ADR-0005 rule 8: size).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn over(&mut self, now: u32) -> bool {
        if let Some(left) = &mut self.left {
            *left = left.saturating_sub(1);
            return *left == 0;
        }
        let gone = now.wrapping_sub(self.start);
        if gone >= self.ticks {
            return true;
        }
        if now == self.last {
            self.same += 1;
            if self.same >= DEAD_READS {
                self.left = Some((self.ticks - gone).saturating_mul(READS_PER_TICK));
            }
        } else {
            self.last = now;
            self.same = 0;
        }
        false
    }
}

/// Whether a sleep that only the periodic tick ends may start (quality
/// audit C126): only while ticks are seen to arrive, read off the counter
/// and not off an interrupt. A loop asks at every pass and stays awake on
/// `false`, so a lost timer interrupt costs power and never the loop.
#[derive(Clone, Copy, Debug)]
pub struct TickWatch {
    count: u32,
    at: Option<u32>,
}

impl TickWatch {
    /// Longest gap between two ticks still taken as arriving: 20 ms.
    pub const GAP: u32 = TICK_HZ / 50;

    /// Nothing seen yet: no sleep until a first tick is.
    #[must_use]
    pub const fn new(count: u32) -> Self {
        Self { count, at: None }
    }

    /// Whether a sleep may start, with the tick count and the counter as
    /// they read now.
    pub fn may_sleep(&mut self, count: u32, now: u32) -> bool {
        if count != self.count {
            self.count = count;
            self.at = Some(now);
        }
        // Forgotten once too old, so the counter's wrap can't revive it.
        if self.at.is_some_and(|at| now.wrapping_sub(at) > Self::GAP) {
            self.at = None;
        }
        self.at.is_some()
    }
}

/// Time since a start, past any number of timer wraps.
///
/// Counts whole milliseconds plus a remainder of ticks, with only 32-bit
/// division (a 64-bit one would pull a library routine into the loader).
#[derive(Clone, Copy, Debug)]
pub struct Elapsed {
    last: u32,
    ms: u64,
    rest: u32,
}

/// OS timer ticks per millisecond.
const TICKS_PER_MS: u32 = TICK_HZ / 1000;

impl Elapsed {
    /// Starts counting at the timer value `now`.
    #[must_use]
    pub const fn starting_at(now: u32) -> Self {
        Self {
            last: now,
            ms: 0,
            rest: 0,
        }
    }

    /// Milliseconds since the start, given the timer value `now`. Must be
    /// called at least once per wrap ([`WRAP_MS`]).
    pub fn ms_at(&mut self, now: u32) -> u64 {
        let d = now.wrapping_sub(self.last);
        self.last = now;
        // `rest` < TICKS_PER_MS, so this can't overflow: d % 3250 + 3249.
        let rest = d % TICKS_PER_MS + self.rest;
        self.ms += u64::from(d / TICKS_PER_MS + rest / TICKS_PER_MS);
        self.rest = rest % TICKS_PER_MS;
        self.ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sleep_ends_at_its_deadline_without_the_alarms_tick() {
        // os-0035: the tick lost, the deadline passed: over all the same
        assert!(sleep_over(false, false, false, 1000, 1000));
        assert!(sleep_over(false, false, false, 1000, 1001));
        // before it, only a signal, the condition or the tick ends it
        assert!(!sleep_over(false, false, false, 1000, 999));
        assert!(sleep_over(true, false, false, 1000, 0));
        assert!(sleep_over(false, true, false, 1000, 0));
        assert!(sleep_over(false, false, true, 1000, 0));
        // across the counter's wrap, both ways
        assert!(!sleep_over(false, false, false, 5, u32::MAX - 5));
        assert!(sleep_over(false, false, false, u32::MAX - 5, 5));
    }

    /// By the counter while it moves, across its wrap too.
    #[test]
    fn a_wait_ends_by_the_counter() {
        for start in [0, u32::MAX - 50] {
            let mut w = Wait::new(start, 100);
            for t in 0..100 {
                assert!(!w.over(start.wrapping_add(t)), "over at {t}");
            }
            assert!(w.over(start.wrapping_add(100)));
        }
        assert!(Wait::new(7, 0).over(7));
    }

    /// C126: the counter stops part way, and the wait still ends.
    #[test]
    fn a_wait_ends_with_the_counter_dead() {
        let mut w = Wait::new(0, 1000);
        assert!(!w.over(400));
        let mut reads = 0u32;
        while !w.over(400) {
            reads += 1;
            assert!(reads < 10 * DEAD_READS, "never ends");
        }
        assert!(reads >= DEAD_READS + 600 * READS_PER_TICK - 2, "{reads}");
    }

    /// A slow counter is not a dead one.
    #[test]
    fn a_slow_counter_is_waited_for() {
        let mut w = Wait::new(0, 3);
        for t in 0..3 {
            for _ in 0..DEAD_READS - 1 {
                assert!(!w.over(t));
            }
        }
        assert!(w.over(3));
    }

    /// C126: no sleep before a first tick, none once they stop coming (by
    /// the counter, its wrap included), and again when they are back.
    #[test]
    fn a_sleep_needs_ticks_arriving() {
        let mut w = TickWatch::new(0);
        assert!(!w.may_sleep(0, 10));
        assert!(!w.may_sleep(0, 10 + 10 * TickWatch::GAP));
        assert!(w.may_sleep(1, 100));
        assert!(w.may_sleep(1, 100 + TickWatch::GAP));
        assert!(!w.may_sleep(1, 101 + TickWatch::GAP));
        assert!(!w.may_sleep(1, 100));
        assert!(w.may_sleep(2, 200));
    }

    #[test]
    fn the_wrap_is_22_minutes() {
        assert_eq!(WRAP_MS, 1_321_528);
    }

    /// The bug's own numbers: started near the top of the counter, read every
    /// 20 ms for 30 minutes; elapsed time keeps growing through the wrap.
    #[test]
    fn counts_through_the_wrap() {
        let t0 = u32::MAX - 5_000 * TICKS_PER_MS;
        let mut e = Elapsed::starting_at(t0);
        let mut now = t0;
        let mut prev = 0;
        for step in 1..=(30 * 60 * 1000 / 20_u32) {
            now = now.wrapping_add(20 * TICKS_PER_MS);
            let ms = e.ms_at(now);
            assert!(ms > prev, "time went back at step {step}: {prev} -> {ms}");
            assert_eq!(ms, u64::from(step) * 20);
            prev = ms;
        }
        // The plain 32-bit difference has long since wrapped.
        assert!(u64::from(now.wrapping_sub(t0) / TICKS_PER_MS) < prev);
    }

    #[test]
    fn many_wraps() {
        let mut e = Elapsed::starting_at(0);
        let mut now = 0u32;
        for _ in 0..10 * 4 {
            // Quarter-wrap steps: ten whole wraps, about 3.7 hours.
            now = now.wrapping_add(1 << 30);
            e.ms_at(now);
        }
        assert_eq!(e.ms_at(now), (10u64 << 32) / u64::from(TICKS_PER_MS));
    }

    /// Odd-sized steps lose nothing to rounding: the remainder carries.
    #[test]
    fn remainders_carry() {
        let mut e = Elapsed::starting_at(7);
        let mut now = 7u32;
        let mut ticks = 0u64;
        for i in 0..100_000u32 {
            let d = 1 + i * 7919 % 9000;
            now = now.wrapping_add(d);
            ticks += u64::from(d);
            assert_eq!(e.ms_at(now), ticks / u64::from(TICKS_PER_MS));
        }
    }
}
