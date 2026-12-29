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

/// When the 3D-composed lists' line (R414's "3d list: ...") is written:
/// at the first composed frame, when a list goes from the 3D core to the
/// 2D path or the 2D path's reason changes, and every 256 frames of
/// either kind (the totals).
///
/// Iterate, don't imitate (rule 0): the first rule wrote a line at every
/// change of the skipped count, so each frame of an app's opening (its
/// window growing over the list: `Covered`, about 35 frames) was a line,
/// 29 KB of the run log's 64 KiB by the emulator's happy path's game
/// (2026-12-05: the game's own lines had no room left and the check timed
/// out). A transition log, as a state machine's trace is, says the same
/// with one line an opening.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Compose {
    /// The counts at the last line: (skipped, composed).
    logged: (u32, u32),
    /// The counts at the last frame.
    last: (u32, u32),
    /// The last frame went by the 2D path, for this reason.
    in_2d: bool,
    why: Option<u8>,
    /// A frame has been composed.
    seen_3d: bool,
}

impl Compose {
    /// After a frame whose totals are `skipped` and `frames` with the last
    /// skip's reason `why`: whether to write the line.
    pub fn line(&mut self, skipped: u32, frames: u32, why: Option<u8>) -> bool {
        let skipped_now = skipped != self.last.0;
        let composed_now = frames != self.last.1;
        let write = (composed_now && !self.seen_3d)
            || (skipped_now && (!self.in_2d || why != self.why))
            || skipped >= self.logged.0 + 256
            || frames >= self.logged.1 + 256;
        self.seen_3d |= composed_now;
        if skipped_now {
            (self.in_2d, self.why) = (true, why);
        } else if composed_now {
            self.in_2d = false;
        }
        self.last = (skipped, frames);
        if write {
            self.logged = (skipped, frames);
        }
        write
    }
}

/// The timer's ticks (3.25 MHz) as microseconds.
#[must_use]
pub const fn ticks_us(ticks: u32) -> u32 {
    ticks / 13 * 4
}

/// The time between two frames of a movement, us, from the timer's ticks
/// when each was queued (`last`, `now`) and when the later one was first
/// wanted (`asked`): `None` when it isn't a frame's period at all.
///
/// Iterate, don't imitate (rule 0): a frame-time counter divides frames by
/// time, in the clock's own unit. Ours did (whole milliseconds), and it
/// failed the movements it should pass and blamed the stylus's rests on
/// the frames (R571): a frame every refresh (16,569 us) read 17,000 us
/// more often than 16,000, a median of "58.8 fps" against a target of
/// 16,667; and under the finger a frame comes only when the stylus moved,
/// so a stroke of six positions held 150 ms each read "6.8 fps" with 0.26
/// ms of CPU a frame (emu-apps, 2026-12-06). Ours measures what the rule
/// is about, a frame that was wanted and came late: to the microsecond,
/// and under the finger an interval in which no frame was wanted until
/// more than a refresh after the last began is the stylus's, left out, its
/// lift's too (`finger`: down at either frame) (and
/// counted in the movement's line, so a pen read too seldom still shows).
#[must_use]
pub const fn period_us(finger: bool, last: u32, asked: u32, now: u32) -> Option<u32> {
    if finger && ticks_us(asked.wrapping_sub(last)) > REFRESH_TARGET_US {
        None
    } else {
        Some(ticks_us(now.wrapping_sub(last)))
    }
}

/// A frame every refresh, as interaction.md's 60 fps (us).
pub const REFRESH_TARGET_US: u32 = 16_667;

/// Where the time of an app's window opening or closing went.
///
/// Iterate, don't imitate (rule 0): a sampling profiler needs a build of its
/// own and misses what falls between its samples, and our own line gave the
/// frames and the engine's wait alone: kit 20's worst movement on the X51v
/// (Videos closed, 3 frames in 519 ms, 2.6 ms of CPU, the engine waited for
/// 0.1 ms) had some 500 ms in no counter. Ours adds up every stretch of the
/// loop between its checkpoints, so nothing is left unsaid, and keeps the
/// longest wait for a frame apart, by the same parts: the sum says what
/// ran, the wait what stopped the glide. The pass that asked for it counts
/// too: closing an app ends its work before the first frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glide {
    /// All since the loop began, now, and as this pass of it began.
    now: Spent,
    pass: Spent,
    /// The movement's start, its last frame, and the longest wait so far
    /// from one to the next. `None`: none going.
    going: Option<(Spent, Spent, Spent)>,
}

/// Ticks, wrapping: in all, in each part of the loop's pass (0 its sleep),
/// and in the film's and the sound's threads, which run inside those.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// In all.
    pub all: u32,
    /// By the part of the loop's pass.
    pub parts: [u32; 32],
    /// By the film's thread and the sound's.
    pub threads: [u32; 2],
}

impl Spent {
    fn since(&self, was: &Self) -> Self {
        let mut d = *self;
        d.all = d.all.wrapping_sub(was.all);
        for (a, b) in d.parts.iter_mut().zip(&was.parts) {
            *a = a.wrapping_sub(*b);
        }
        for (a, b) in d.threads.iter_mut().zip(&was.threads) {
            *a = a.wrapping_sub(*b);
        }
        d
    }

    /// The `N` longest parts, the longest first (0 ticks: no more).
    #[must_use]
    pub fn longest<const N: usize>(&self) -> [(u8, u32); N] {
        let mut out = [(0, 0); N];
        for (k, &t) in (0u8..).zip(&self.parts) {
            if let Some(at) = out.iter().position(|&(_, o)| t > o) {
                out.copy_within(at..N - 1, at + 1);
                out[at] = (k, t);
            }
        }
        out
    }
}

impl Glide {
    /// All of it since `was` (put on to now): a minute's split beside the
    /// battery's reading.
    pub fn since(&self, was: &mut Spent) -> Spent {
        let d = self.now.since(was);
        *was = self.now;
        d
    }

    /// `ticks` went by in part `id`; 0 ends the sleep, and a pass begins.
    pub fn spent(&mut self, id: u8, ticks: u32) {
        self.now.all = self.now.all.wrapping_add(ticks);
        if let Some(p) = self.now.parts.get_mut(usize::from(id)) {
            *p = p.wrapping_add(ticks);
        }
        if id == 0 {
            self.pass = self.now;
        }
    }

    /// A frame of the movement, the threads' time so far with it. The first
    /// starts it, from its pass's own start.
    pub fn frame(&mut self, threads: [u32; 2]) {
        self.now.threads = threads;
        let (start, last, worst) = self
            .going
            .unwrap_or((self.pass, self.pass, Spent::default()));
        let wait = self.now.since(&last);
        let worst = if wait.all > worst.all { wait } else { worst };
        self.going = Some((start, self.now, worst));
    }

    /// It is over: all of it, and its longest wait for a frame.
    pub fn over(&mut self) -> Option<(Spent, Spent)> {
        let (start, last, worst) = self.going.take()?;
        Some((last.since(&start), worst))
    }

    /// The threads' time as a pass begins (what they did before it isn't
    /// the movement's).
    pub fn pass_threads(&mut self, threads: [u32; 2]) {
        self.now.threads = threads;
        self.pass.threads = threads;
    }
}

/// The X51v's panel refresh, us (measured; every frame lands on one).
pub const REFRESH_US: u32 = 16_569;

/// One finger drag's frames, apart from the movement they are drawn in.
///
/// Iterate, don't imitate (rule 0): the usual frame meter grades a stretch
/// of drawing, and so did ours: a page that draws by itself (a record
/// turning, a station's dial) joined every drag on it into one stretch of
/// up to 75 s, called repaints and never graded, while the radio's dial ran
/// at 12 to 15 fps under the finger (the X51v's log today-0275, 2026-12-24).
/// Ours grades the finger's own frames wherever they fall, and keeps them
/// as counts by whole refreshes, the only periods the panel can show: exact
/// medians over a drag of any length in 32 bytes, where samples kept stop
/// at the store's end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drag {
    /// The first and last frame, ms (0, 0 with none).
    first: u32,
    last: u32,
    frames: u32,
    /// Frames by the refreshes they took: `by[0]` one or less, the last
    /// every longer one.
    by: [u16; 14],
    /// The longest period, us.
    worst: u32,
    /// Its frames' CPU time, us.
    cpu: u32,
}

/// A drag over: what its log line says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dragged {
    /// Its first frame, ms.
    pub first: u32,
    /// How long it lasted, ms.
    pub ms: u32,
    /// Its frames.
    pub frames: u32,
    /// Its periods counted.
    pub periods: u32,
    /// Their median, us (whole refreshes).
    pub median: u32,
    /// The longest, us.
    pub worst: u32,
    /// The frames that took more than two refreshes (under 30 fps).
    pub under_30: u32,
    /// The frames' CPU time, a mean, us.
    pub cpu: u32,
}

impl Dragged {
    /// Under its target: 60 fps, and no frame under 30.
    #[must_use]
    pub const fn missed(&self) -> bool {
        self.periods >= 4 && (self.median > REFRESH_TARGET_US || self.under_30 > 0)
    }
}

impl Drag {
    /// A frame the finger drove, at `now` ms: its period, unless it was the
    /// stylus's rest ([`period_us`]), and its CPU time.
    pub fn frame(&mut self, now: u32, period: Option<u32>, cpu: u32) {
        if self.frames == 0 {
            self.first = now;
        } else if let Some(us) = period {
            let n = (us + REFRESH_US / 2) / REFRESH_US;
            let k = (n.max(1) as usize - 1).min(self.by.len() - 1);
            self.by[k] = self.by[k].saturating_add(1);
            self.worst = self.worst.max(us);
        }
        self.last = now;
        self.frames += 1;
        self.cpu = self.cpu.saturating_add(cpu);
    }

    /// The drag, once `gap` ms have gone by without a frame of it (none
    /// going, or still going: `None`). The next frame starts another.
    pub fn over(&mut self, now: u32, gap: u32) -> Option<Dragged> {
        if self.frames == 0 || now.wrapping_sub(self.last) <= gap {
            return None;
        }
        let d = core::mem::take(self);
        let periods: u32 = d.by.iter().map(|&n| u32::from(n)).sum();
        let mut left = periods / 2;
        let mut median = 0;
        for (k, &n) in (1u32..).zip(&d.by) {
            if u32::from(n) > left {
                median = k * REFRESH_US;
                break;
            }
            left -= u32::from(n);
        }
        Some(Dragged {
            first: d.first,
            ms: d.last.wrapping_sub(d.first),
            frames: d.frames,
            periods,
            median,
            worst: d.worst,
            under_30: d.by[2..].iter().map(|&n| u32::from(n)).sum(),
            cpu: d.cpu / d.frames,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kit 20's Videos closing: the film's end in the pass that asked for
    /// it, a frame, 300 ms in the sound's part, a frame.
    #[test]
    fn a_glide_s_time_is_all_told_and_its_longest_wait_named() {
        let mut g = Glide::default();
        assert_eq!(g.over(), None, "none going");
        for _ in 0..3 {
            // (passes before it: not its)
            g.spent(0, 900);
            g.pass_threads([40, 7]);
            g.spent(24, 5_000);
        }
        g.spent(0, 100);
        g.pass_threads([50, 7]);
        g.spent(9, 700);
        g.spent(10, 30);
        g.frame([50, 7]);
        g.spent(7, 5);
        g.spent(0, 20);
        g.pass_threads([50, 7]);
        g.spent(24, 3_000);
        g.spent(10, 30);
        g.frame([1_050, 9]);
        g.spent(7, 5);
        g.spent(0, 200);
        g.pass_threads([1_060, 9]);
        g.spent(10, 40);
        g.frame([1_060, 9]);
        let (all, wait) = g.over().expect("one went");
        assert_eq!(all.all, 700 + 30 + 5 + 20 + 3_000 + 30 + 5 + 200 + 40);
        assert_eq!(all.parts.iter().sum::<u32>(), all.all, "nothing unsaid");
        assert_eq!(all.threads, [1_010, 2]);
        assert_eq!(all.longest::<3>(), [(24, 3_000), (9, 700), (0, 220)]);
        assert_eq!((wait.all, wait.threads), (3_055, [1_000, 2]));
        assert_eq!(wait.longest::<2>(), [(24, 3_000), (10, 30)]);
        assert_eq!(g.over(), None, "told once");
        // The clock's counts go round.
        let mut g = Glide::default();
        g.spent(0, u32::MAX - 10);
        g.pass_threads([u32::MAX, 0]);
        g.spent(9, 30);
        g.frame([4, 0]);
        let (all, wait) = g.over().expect("one went");
        assert_eq!((all.all, all.threads, wait), (30, [5, 0], all));
    }

    /// The X51v's dial (today-0275): 65 to 88 ms a frame under the finger
    /// inside a stretch its page drew by itself.
    #[test]
    fn a_drag_is_graded_by_its_own_frames() {
        let mut d = Drag::default();
        assert_eq!(d.over(9_000, 250), None, "none going");
        for k in 0..9u32 {
            d.frame(1_000 + k * 66, Some(66_200), 21_000);
        }
        assert_eq!(d.over(1_600, 250), None, "still going");
        let g = d.over(1_900, 250).expect("over");
        assert_eq!((g.first, g.ms, g.frames), (1_000, 528, 9));
        // (the first frame has no frame before it to be measured from)
        assert_eq!((g.periods, g.median), (8, 4 * REFRESH_US));
        assert_eq!((g.under_30, g.worst, g.cpu), (8, 66_200, 21_000));
        assert!(g.missed());
        assert_eq!(d, Drag::default(), "the next drag starts anew");

        // Every refresh, one frame of two: met. One of three: a drop under
        // 30, missed whatever the median. The stylus's rests aren't frames.
        for (odd, missed) in [(33_100, false), (49_700, true)] {
            for k in 0..20u32 {
                let p = match k {
                    7 => Some(odd),
                    12 => None,
                    _ => Some(16_400 + k * 20),
                };
                d.frame(k * 17, p, 4_000);
            }
            let g = d.over(5_000, 250).expect("over");
            assert_eq!((g.periods, g.median), (18, REFRESH_US));
            assert_eq!(g.missed(), missed);
        }
    }

    #[test]
    fn a_frame_every_refresh_passes_and_a_resting_stylus_is_not_a_slow_frame() {
        // The timer's ticks a microsecond: 3.25.
        let t = |us: u32| us / 4 * 13;
        // A frame every refresh of the X51v's panel (16,569 us), wanted 7
        // ms after the last (the next pen sample): its period to the
        // microsecond, under the 60 fps target, where whole milliseconds
        // read 17,000.
        let mut periods = std::vec::Vec::new();
        for k in 1..=20u32 {
            let (last, now) = (t((k - 1) * 16_569), t(k * 16_569));
            let p = period_us(true, last, last + t(7_000), now).expect("a period");
            periods.push(p);
        }
        periods.sort_unstable();
        let median = periods[periods.len() / 2];
        assert!((16_560..=16_572).contains(&median), "{median}");
        assert!(median <= REFRESH_TARGET_US);
        // A frame wanted at once and held two refreshes is a slow frame.
        assert_eq!(period_us(true, 0, t(7_000), t(33_138)), Some(33_136));
        // The stylus rested 150 ms, then moved: its frame came at once;
        // nothing was held, so no period.
        assert_eq!(period_us(true, 0, t(150_000), t(150_300)), None);
        // By itself (the sky, a fling) the cadence is the thing judged.
        assert_eq!(period_us(false, 0, t(133_000), t(133_300)), Some(133_300));
        // The timer wraps (every 22 minutes): still the difference.
        let last = u32::MAX - t(5_000);
        let p = period_us(
            true,
            last,
            last.wrapping_add(t(7_000)),
            last.wrapping_add(t(16_569)),
        );
        assert!(p.is_some_and(|p| (16_560..=16_572).contains(&p)), "{p:?}");
    }

    #[test]
    fn a_list_skipped_for_one_opening_writes_one_line_not_one_a_frame() {
        let mut c = Compose::default();
        let mut lines = 0;
        let (mut skipped, mut frames) = (0, 0);
        // Composed, then an opening of 35 covered frames, composed again,
        // three times over.
        for _ in 0..3 {
            for _ in 0..10 {
                frames += 1;
                lines += u32::from(c.line(skipped, frames, Some(5)));
            }
            for _ in 0..35 {
                skipped += 1;
                lines += u32::from(c.line(skipped, frames, Some(5)));
            }
        }
        // The first composed frame, then one line at each opening.
        assert_eq!(lines, 4);
    }

    #[test]
    fn a_new_reason_writes_and_the_totals_come_every_256() {
        let mut c = Compose::default();
        assert!(c.line(1, 0, Some(5)), "the first skip");
        assert!(!c.line(2, 0, Some(5)));
        assert!(c.line(3, 0, Some(8)), "a new reason");
        let mut lines = 0;
        for k in 4..4 + 600 {
            lines += u32::from(c.line(k, 0, Some(8)));
        }
        assert_eq!(lines, 2, "every 256 skipped");
        let mut c = Compose::default();
        assert!(c.line(0, 1, None), "the first composed frame");
        let n = (2..=600).filter(|&f| c.line(0, f, None)).count();
        assert_eq!(n, 2, "every 256 composed");
    }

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
