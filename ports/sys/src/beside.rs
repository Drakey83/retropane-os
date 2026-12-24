//! R993: when a frame's TA may start beside the render in flight.
//!
//! The 2700G loses a scene when a render ends while a TA is still running
//! (R340, run 360a: the core's event bit 9, checkerboards, and now and then
//! the silent chip). Kit 113's overlap therefore armed no TA while a render
//! ran: run today-0222 (t0a0, 2026-12-22) shows what that costs. With the
//! overlap on, 636 of 638 judged frames waited for a render the TA would
//! have finished inside by 22 ms on average, and the frame rate went from
//! 20.6 to only 21.7 a second: the TA (11 ms) and the render (33 ms) still
//! ran one after the other.
//!
//! Iterate, don't imitate (rule 0). Dell's GLES blocks the caller until
//! the chip is free; run 314's `-rpbeside` guessed the render left from
//! the *last* frame's render and TA times, and a turn of the view broke
//! that guess 871 times in 18,387 frames (2 stalls). Ours bounds instead
//! of guessing: the render in flight is assumed no longer than the
//! *quickest* render of the last [`WINDOW`] (and only three quarters of
//! it), the TA no shorter than the *slowest* TA of the window plus a
//! quarter and the pump's late look; a TA starts beside the render only
//! when even that worst pairing ends the TA first. Should the chip still
//! say otherwise (bit 9 with a chain in flight), the order goes back to
//! strict for [`BACK_OFF_MS`] and the window is filled again before the
//! next beside arm: a miss costs one scene, never a run of them. Why ours
//! wins: the render's floor is what the hardware showed it can do in this
//! map, not what one frame did, so a sudden turn has to beat the whole
//! window's best by a third before the bound is wrong.

//!
//! R999 (2026-12-22): that bound stopped arming at all once R994 made the
//! render quick. Run today-0234 (t0a0, the see-through faces blended):
//! renders 16-22 ms, TAs 11-19 ms, so three quarters of the quickest render
//! never cleared the slowest TA and its quarter: 0 frames beside, each
//! frame's TA waiting 20 ms for the render (3,186 frames, 64.6 s), 3,158
//! of those waits needless by the frame's own TA time, and the frame the
//! render and the TA end to end (34 ms, 29 fps). The bound is now the
//! frame's own: its TA from its own words (the TA's time follows the
//! words it is fed) at the slowest rate of the window plus an eighth and
//! the margin, against the quickest of the last [`RECENT`] renders (the
//! scene in flight is the last ones' scene, a frame apart). Why it wins:
//! a big frame's TA is still held back, a small one goes beside, and a
//! turn of the view has to beat eight renders' best, not one guess.

//!
//! R1001 (2026-12-22): the frame logs of runs today-0236 and today-0237
//! (`gfx-frames.bin`) place every lost scene: a beside TA armed 3.2-4.2 ms
//! into a render lost it 7.4-8.2 ms later (16 of 237 beside arms, the
//! render 10.7-11.8 ms old), and one armed 14 ms in lost it where the
//! render ended (20 of 20); none of the ~150 armed in a render's first
//! 3.1 ms lost one. Each loss also cost 4 s of strict order, so only 237
//! frames of ~3,000 went beside. A TA now goes beside only in the
//! render's first [`EARLY_US`], and only when its bound says it ends
//! first. R1044 (run today-0252, the os-slim build): the window measured
//! again, narrower: all 10 lost scenes of its frame log were armed
//! 2.17-2.57 ms into the render (each again 8.4-9.7 ms before the loss,
//! the render 10.7-12.0 ms old, as in today-0237), with 17 losses in all
//! costing ~68 s of strict order of 150 (661 frames beside, 29.8 fps; R1001's
//! run had 1,072 and 1). The window is now 2.0 ms: ~25 of 403 good arms
//! fell after it, every loss after it. Run today-0253 at 2.0 ms: 972
//! beside, 6 lost, 30.3 fps; two of its logged losses were checked under
//! 2.0 ms and armed ~100 us later (2.10 ms), so the check is now 1.8 ms
//! (~15 of 613 good arms fell in 1.8-2.0 ms). Why it wins: the window is the
//! hardware's own answer in this game, not a guess at the chip's insides.

/// A TA beside a render only this early in the render (us).
pub const EARLY_US: u32 = 1_800;
/// TAs remembered (their rates); renders' ring.
pub const WINDOW: usize = 32;
/// Renders the render in flight is bounded by: the last ones.
pub const RECENT: usize = 8;
/// The pump sees a render's end up to 1 ms late; a TA's own start lags.
pub const MARGIN_US: u32 = 2_500;
/// Strict order after a miss, in ms (the caller turns it into its clock).
pub const BACK_OFF_MS: u32 = 4_000;

/// The window and the strict spell.
#[derive(Clone, Copy)]
pub struct Beside {
    /// The last renders (us) and TAs' rates (us per 1024 words), a ring
    /// each.
    renders: [u32; WINDOW],
    /// The TAs' times (us) and their words.
    rates: [u32; WINDOW],
    words: [u32; WINDOW],
    rn: u32,
    tn: u32,
    /// The words of the TA armed last (its rate once it is done).
    armed_words: u32,
    /// Strict until this time (the caller's wrapping clock) after a miss.
    back_until: Option<u32>,
    /// Bit 9 events with a chain in flight, since the open.
    pub misses: u32,
}

impl Default for Beside {
    fn default() -> Self {
        Self::new()
    }
}

impl Beside {
    /// An empty window: strict order until it is full.
    pub const fn new() -> Self {
        Self {
            renders: [0; WINDOW],
            rates: [0; WINDOW],
            words: [1; WINDOW],
            rn: 0,
            tn: 0,
            armed_words: 0,
            back_until: None,
            misses: 0,
        }
    }

    /// A render's time (us), once it has ended.
    pub fn note_render(&mut self, us: u32) {
        self.renders[self.rn as usize % WINDOW] = us;
        self.rn = self.rn.wrapping_add(1);
    }

    /// The next TA is fed `words` (its rate is taken when it is done).
    pub fn armed(&mut self, words: u32) {
        self.armed_words = words;
    }

    /// A TA's time (us), once it is done, kept with the words armed (no
    /// division here: this runs in the 1 ms pump, K13's bench crash in
    /// `__udivmoddi4`, 2026-12-22; the rate is worked in [`Beside::bound`],
    /// on the frame's own path).
    pub fn note_ta(&mut self, us: u32) {
        let i = self.tn as usize % WINDOW;
        self.rates[i] = us;
        self.words[i] = self.armed_words.max(1);
        self.tn = self.tn.wrapping_add(1);
    }

    /// The chip lost a scene to a render ending under a TA: strict order
    /// for a while, and a full window again before the next beside arm.
    /// `until`: the caller's clock [`BACK_OFF_MS`] on.
    pub fn miss(&mut self, until: u32) {
        self.misses = self.misses.wrapping_add(1);
        self.back_until = Some(until);
        self.rn = 0;
        self.tn = 0;
    }

    /// Strict order still (a miss's spell not over at `now`).
    pub fn backing(&mut self, now: u32) -> bool {
        if let Some(t) = self.back_until {
            if (t.wrapping_sub(now) as i32) > 0 {
                return true;
            }
            self.back_until = None;
        }
        false
    }

    /// The bound's two sides (us) for a TA of `words`: the render's floor
    /// (the quickest of the last [`RECENT`]) and the TA's ceiling with its
    /// eighth and margin; `None` until both windows are full.
    pub fn bound(&self, words: u32) -> Option<(u32, u32)> {
        if (self.rn as usize) < WINDOW || (self.tn as usize) < WINDOW {
            return None;
        }
        let last = self.rn as usize;
        let floor = (1..=RECENT)
            .map(|k| self.renders[(last - k) % WINDOW])
            .min()
            .unwrap_or(0);
        // the slowest rate (us per 1024 words) of the window
        let rate = self
            .rates
            .iter()
            .zip(self.words.iter())
            .map(|(&us, &w)| u64::from(us) * 1024 / u64::from(w.max(1)))
            .max()
            .unwrap_or(u64::from(u32::MAX));
        let ta = (u64::from(words) * rate / 1024).min(u64::from(u32::MAX / 2)) as u32;
        Some((floor, ta.saturating_add(ta / 8).saturating_add(MARGIN_US)))
    }

    /// A TA of `words` may start now beside a render that began
    /// `elapsed_us` ago (`now`: the clock [`Beside::miss`] was given).
    pub fn safe(&mut self, words: u32, elapsed_us: u32, now: u32) -> bool {
        if let Some(t) = self.back_until {
            if (t.wrapping_sub(now) as i32) > 0 {
                return false;
            }
            self.back_until = None;
        }
        match self.bound(words) {
            Some((floor, ta)) => elapsed_us <= EARLY_US && elapsed_us.saturating_add(ta) < floor,
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `render` us renders, and TAs of `ta` us over `words` words.
    fn filled(render: u32, ta: u32, words: u32) -> Beside {
        let mut b = Beside::new();
        for _ in 0..WINDOW {
            b.note_render(render);
            b.armed(words);
            b.note_ta(ta);
        }
        b
    }

    #[test]
    fn t0a0s_frame_now_arms_beside_its_quicker_render() {
        // today-0234: renders ~22 ms, TAs 12.9 ms over ~26,000 words
        let mut b = filled(22_000, 12_900, 26_000);
        // TA 12.9 + 1.6 + 2.5 = 17.0 ms against a 22 ms floor
        assert!(b.safe(26_000, 0, 0));
        assert!(b.safe(26_000, 1_800, 0));
        assert!(
            !b.safe(26_000, 2_000, 0),
            "today-0253: checked at 2.0, armed at 2.1, lost"
        );
        assert!(
            !b.safe(26_000, 2_169, 0),
            "today-0252: lost from 2.17 ms in"
        );
        assert!(!b.safe(26_000, 3_200, 0), "today-0237: lost from 3.2 ms in");
    }

    #[test]
    fn a_bigger_frame_is_held_back_by_its_own_words() {
        let mut b = filled(22_000, 12_900, 26_000);
        assert!(!b.safe(40_000, 0, 0), "40k words: ~22.3 ms of TA");
        assert!(b.safe(10_000, 2_000, 0), "10k words: ~8.7 ms");
        assert!(!b.safe(10_000, 10_000, 0), "past the early window");
    }

    #[test]
    fn the_slowest_rate_of_the_window_rules() {
        let mut b = filled(22_000, 12_900, 26_000);
        b.armed(13_000);
        b.note_ta(12_900); // twice the rate once
        assert!(!b.safe(26_000, 0, 0));
    }

    #[test]
    fn one_quick_render_among_the_last_eight_rules_the_floor() {
        let mut b = filled(33_000, 11_000, 26_000);
        b.note_render(12_000);
        assert!(!b.safe(26_000, 0, 0), "a 12 ms render just seen");
        for _ in 0..RECENT {
            b.note_render(33_000);
        }
        assert!(b.safe(26_000, 0, 0), "out of the last eight");
    }

    #[test]
    fn nothing_beside_until_the_window_is_full() {
        let mut b = Beside::new();
        for _ in 0..WINDOW - 1 {
            b.note_render(40_000);
            b.armed(10_000);
            b.note_ta(5_000);
        }
        assert!(!b.safe(10_000, 0, 0));
        b.note_render(40_000);
        b.armed(10_000);
        b.note_ta(5_000);
        assert!(b.safe(10_000, 0, 0));
    }

    #[test]
    fn a_miss_holds_strict_order_then_needs_a_fresh_window() {
        let mut b = filled(33_000, 11_000, 26_000);
        b.miss(1_000 + BACK_OFF_MS);
        assert_eq!(b.misses, 1);
        for _ in 0..WINDOW {
            b.note_render(33_000);
            b.armed(26_000);
            b.note_ta(11_000);
        }
        assert!(!b.safe(26_000, 0, 4_999), "still backing off");
        assert!(b.safe(26_000, 0, 5_000));
    }

    #[test]
    fn the_clock_wrapping_does_not_end_the_back_off_early() {
        let mut b = filled(33_000, 11_000, 26_000);
        b.miss((u32::MAX - 100).wrapping_add(BACK_OFF_MS));
        for _ in 0..WINDOW {
            b.note_render(33_000);
            b.armed(26_000);
            b.note_ta(11_000);
        }
        assert!(!b.safe(26_000, 0, 50));
        assert!(b.safe(26_000, 0, BACK_OFF_MS));
    }
}
