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

/// Renders and TAs remembered.
pub const WINDOW: usize = 32;
/// The pump sees a render's end up to 1 ms late; a TA's own start lags.
pub const MARGIN_US: u32 = 2_500;
/// Strict order after a miss, in ms (the caller turns it into its clock).
pub const BACK_OFF_MS: u32 = 4_000;

/// The window and the strict spell.
#[derive(Clone, Copy)]
pub struct Beside {
    /// The last renders and TAs (us), a ring each.
    renders: [u32; WINDOW],
    tas: [u32; WINDOW],
    rn: u32,
    tn: u32,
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
            tas: [0; WINDOW],
            rn: 0,
            tn: 0,
            back_until: None,
            misses: 0,
        }
    }

    /// A render's time (us), once it has ended.
    pub fn note_render(&mut self, us: u32) {
        self.renders[self.rn as usize % WINDOW] = us;
        self.rn = self.rn.wrapping_add(1);
    }

    /// A TA's time (us), once it is done.
    pub fn note_ta(&mut self, us: u32) {
        self.tas[self.tn as usize % WINDOW] = us;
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

    /// The bound's two sides (us): the render's floor and the TA's
    /// ceiling with its margin; `None` until the window is full.
    pub fn bound(&self) -> Option<(u32, u32)> {
        if (self.rn as usize) < WINDOW || (self.tn as usize) < WINDOW {
            return None;
        }
        let floor = self.renders.iter().copied().min().unwrap_or(0) / 4 * 3;
        let ta = self.tas.iter().copied().max().unwrap_or(u32::MAX);
        Some((floor, ta.saturating_add(ta / 4).saturating_add(MARGIN_US)))
    }

    /// A TA may start now beside a render that began `elapsed_us` ago
    /// (`now`: the clock [`Beside::miss`] was given).
    pub fn safe(&mut self, elapsed_us: u32, now: u32) -> bool {
        if let Some(t) = self.back_until {
            if (t.wrapping_sub(now) as i32) > 0 {
                return false;
            }
            self.back_until = None;
        }
        match self.bound() {
            Some((floor, ta)) => elapsed_us.saturating_add(ta) < floor,
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(render: u32, ta: u32) -> Beside {
        let mut b = Beside::new();
        for _ in 0..WINDOW {
            b.note_render(render);
            b.note_ta(ta);
        }
        b
    }

    #[test]
    fn t0a0s_frame_arms_beside_at_the_render_start() {
        // today-0222: renders 32-38 ms, TAs 11-13 ms
        let mut b = filled(32_400, 12_800);
        // floor 24.3 ms; TA 16 + 2.5 = 18.5 ms
        assert!(b.safe(0, 0));
        assert!(b.safe(5_000, 0));
        assert!(!b.safe(6_000, 0));
    }

    #[test]
    fn one_quick_render_in_the_window_rules_the_floor() {
        let mut b = filled(33_000, 11_000);
        b.note_render(15_000);
        assert!(!b.safe(0, 0), "a 15 ms render seen: 11.25 ms floor");
    }

    #[test]
    fn nothing_beside_until_the_window_is_full() {
        let mut b = Beside::new();
        for _ in 0..WINDOW - 1 {
            b.note_render(40_000);
            b.note_ta(5_000);
        }
        assert!(!b.safe(0, 0));
        b.note_render(40_000);
        b.note_ta(5_000);
        assert!(b.safe(0, 0));
    }

    #[test]
    fn a_miss_holds_strict_order_then_needs_a_fresh_window() {
        let mut b = filled(33_000, 11_000);
        b.miss(1_000 + BACK_OFF_MS);
        assert_eq!(b.misses, 1);
        for _ in 0..WINDOW {
            b.note_render(33_000);
            b.note_ta(11_000);
        }
        assert!(!b.safe(0, 4_999), "still backing off");
        assert!(b.safe(0, 5_000));
    }

    #[test]
    fn the_clock_wrapping_does_not_end_the_back_off_early() {
        let mut b = filled(33_000, 11_000);
        b.miss((u32::MAX - 100).wrapping_add(BACK_OFF_MS));
        for _ in 0..WINDOW {
            b.note_render(33_000);
            b.note_ta(11_000);
        }
        assert!(!b.safe(0, 50));
        assert!(b.safe(0, BACK_OFF_MS));
    }
}
