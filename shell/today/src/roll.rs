//! The lyrics' slow roll, graded by the image (R1064), and small counts of
//! how long something took, for motion that is judged by
//! its evenness and not by its frames a second (R1064: a slow roll of a
//! pixel at a time draws 10 to 20 frames a second and no more are wanted).
//!
//! Iterate (rule 0): the textbook keeps every sample and sorts them for a
//! median, 4 bytes each for as long as a song; here sixteen counts hold a
//! whole evening, the worst kept exactly and the median to one count's
//! width, never flattering (its upper edge is given).

/// Samples counted in sixteen widths of `W` each, the last open-ended.
#[derive(Clone, Copy, Debug)]
pub struct Steady<const W: u32> {
    /// How many were counted.
    pub n: u32,
    /// The longest.
    pub worst: u32,
    tally: [u16; 16],
}

impl<const W: u32> Steady<W> {
    /// None counted.
    pub const EMPTY: Self = Self {
        n: 0,
        worst: 0,
        tally: [0; 16],
    };

    /// One more.
    pub fn add(&mut self, v: u32) {
        self.n = self.n.saturating_add(1);
        self.worst = self.worst.max(v);
        let k = (v / W).min(15) as usize;
        if self.tally[k] == u16::MAX {
            // (halved alike: the median stays)
            self.tally = self.tally.map(|t| t / 2);
        }
        self.tally[k] += 1;
    }

    /// The median, to the upper edge of its width (0: none counted).
    #[must_use]
    pub fn median(&self) -> u32 {
        let all: u32 = self.tally.iter().map(|&t| u32::from(t)).sum();
        let mut seen = 0;
        for (k, &t) in self.tally.iter().enumerate() {
            seen += u32::from(t);
            if t > 0 && seen * 2 >= all {
                return ((k as u32 + 1) * W).min(self.worst);
            }
        }
        0
    }
}

/// A step later than this after its pixel was due is a stutter (ms).
const LATE_MS: u32 = 33;
/// A step of two pixels or more is a jump when the first of them was due
/// longer ago than a frame of the screen.
const FRAME_MS: u32 = 17;
/// A step this late was not late but not drawn at all: its page was off the
/// screen, or the page stood still.
const GONE_MS: u32 = 1000;
/// What a page's coming back takes, the window's own opening: all a step may
/// be late past the time its page was measured off the screen.
const BACK_MS: u32 = 450;

/// The slow roll of the app that paces one ([`rp_app::paced`]): how evenly
/// its steps came and what they cost, since the OS started.
pub struct Roll {
    late: Steady<4>,
    frames: Steady<4000>,
    stutters: u32,
    paused: u32,
    /// Steps that waited for the page to be on the screen again, and steps
    /// that waited with it there: the page stood still.
    away: u32,
    stood: u32,
    /// The first stutters: when each was drawn, how late, and the longest the
    /// loop slept past what it asked since the step before (ms).
    when: [(u32, u32, u32); 16],
    over: u32,
    /// The app that rolls, by its title.
    app: Option<&'static str>,
    /// The last pass's time, whether the page was off the screen at it, and
    /// for how long it has been since the last step.
    seen: u32,
    off: bool,
    gone: u32,
    /// The frame handed in is the roll's alone.
    frame: bool,
    /// Rolling so far, frame to frame (ms); its last frame; the letters made
    /// and the CPU's time in it (us).
    ms: u32,
    last: Option<u32>,
    letters: u32,
    cpu_us: u32,
    /// The clock's steps in it, a frame drawn for one or not: how many, and
    /// their time in the CPU timer's ticks (most are under its 4 us); then
    /// those since its last frame.
    ticks: (u32, u32),
    fresh: (u32, u32),
    /// How many steps there are when it is next said.
    next: u32,
}

impl Roll {
    /// Nothing rolled yet.
    pub const EMPTY: Self = Self {
        late: Steady::EMPTY,
        frames: Steady::EMPTY,
        stutters: 0,
        paused: 0,
        away: 0,
        stood: 0,
        when: [(0, 0, 0); 16],
        over: 0,
        app: None,
        seen: 0,
        off: false,
        gone: 0,
        frame: false,
        ms: 0,
        last: None,
        letters: 0,
        cpu_us: 0,
        ticks: (0, 0),
        fresh: (0, 0),
        next: 64,
    };

    /// A pass of the OS's loop at `now`, `up` the app whose page the screen
    /// shows. Only time between two passes that both found the page gone
    /// counts as off the screen, so a loop that stood still is never taken
    /// for it.
    pub fn pass(&mut self, now: u32, up: impl FnOnce() -> Option<&'static str>) {
        if self.app.is_none() {
            return;
        }
        let off = up() != self.app;
        if off && self.off {
            self.gone = self.gone.saturating_add(now.wrapping_sub(self.seen));
        }
        (self.seen, self.off) = (now, off);
    }

    /// The loop asked to sleep `asked` ticks of the CPU timer and slept
    /// `took`. A late step the CPU was busy through and one it slept through
    /// look alike in a log; under `-icount` the emulator adds the PC's own
    /// delays to a sleep, so only the second can be the PC's.
    pub fn slept(&mut self, asked: u32, took: u32) {
        self.over = self.over.max(took.saturating_sub(asked) / 3250);
    }

    /// The shell's step by the clock took `t` of the CPU timer's ticks: what
    /// the roll asks of the CPU between its frames.
    pub fn ticked(&mut self, t: u32) {
        if self.last.is_some() {
            self.fresh = (self.fresh.0 + 1, self.fresh.1.saturating_add(t));
        }
    }

    /// A frame handed in at `now` by the app `up`, `p` what it was of the
    /// roll, with `cpu_us` of the CPU's time and `letters` made for it;
    /// whether it is the roll's alone.
    pub fn drawn(
        &mut self,
        now: u32,
        up: Option<&'static str>,
        p: rp_app::Paced,
        cpu_us: u32,
        letters: u32,
    ) -> bool {
        self.frame = p.alone;
        let (n, ticks) = core::mem::take(&mut self.fresh);
        if p.alone {
            if let Some(t) = self
                .last
                .map(|l| now.wrapping_sub(l))
                .filter(|&t| t < GONE_MS)
            {
                self.ms = self.ms.saturating_add(t);
                self.ticks = (self.ticks.0 + n, self.ticks.1.saturating_add(ticks));
                self.letters = self.letters.saturating_add(letters);
                self.cpu_us = self.cpu_us.saturating_add(cpu_us);
            }
            self.last = Some(now);
        } else {
            self.last = None;
        }
        if let Some(s) = p.step {
            self.app = up.or(self.app);
            let excused =
                s.late > LATE_MS && self.gone > 0 && s.late <= self.gone.saturating_add(BACK_MS);
            if excused {
                self.away += 1;
            } else {
                self.late.add(s.late);
                self.stood += u32::from(s.late > GONE_MS);
                if s.late > LATE_MS || (s.jump && s.late > FRAME_MS) {
                    if let Some(w) = self.when.get_mut(self.stutters as usize) {
                        *w = (now, s.late, self.over);
                    }
                    self.stutters += 1;
                }
                self.paused += u32::from(s.held);
            }
            (self.gone, self.over) = (0, 0);
        }
        p.alone
    }

    /// The frame handed in landed after `us` of the CPU's and the 2700G's
    /// time.
    pub fn landed(&mut self, us: u32) {
        if core::mem::take(&mut self.frame) {
            self.frames.add(us);
        }
    }

    /// Whether its lines are due: at 64 steps and each doubling. The OS says
    /// them again as it is left, so the last hold every step.
    pub fn due(&mut self) -> bool {
        let due = self.late.n >= self.next;
        while self.next <= self.late.n {
            self.next = self.next.saturating_mul(2);
        }
        due
    }

    /// Whether anything rolled.
    #[must_use]
    pub const fn any(&self) -> bool {
        self.late.n > 0
    }
}

/// Its three lines (`cargo xtask motion` grades the first two; the third is
/// what it cost a second, measured), and when its stutters came, for the
/// log's other lines to say what was going on then.
impl core::fmt::Display for Roll {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let a_second = |v: u32| u64::from(v) * 1000 / u64::from(self.ms.max(1));
        write!(
            f,
            "lyrics roll: {} steps, median {} ms late, worst {} ms, {} stutters, {} paused, {} away, {} stood still\n\
             lyrics roll frames: {}, median {} us, worst {} us\n\
             lyrics roll cost: {} ms of rolling; a second: {} letters made, {} redraws, {} us of the CPU, {} steps of the clock in {} us more",
            self.late.n,
            self.late.median(),
            self.late.worst,
            self.stutters,
            self.paused,
            self.away,
            self.stood,
            self.frames.n,
            self.frames.median(),
            self.frames.worst,
            self.ms,
            a_second(self.letters),
            a_second(self.frames.n),
            a_second(self.cpu_us),
            a_second(self.ticks.0),
            a_second(self.ticks.1) * 4 / 13,
        )?;
        for (k, (at, late, over)) in self.when.iter().take(self.stutters as usize).enumerate() {
            let head = if k == 0 { "\nlyrics roll late: " } else { ", " };
            write!(f, "{head}{late} ms at {at} ms (slept {over} ms too long)")?;
        }
        if self.frames.n == 0 {
            f.write_str(
                "\nlyrics roll untimed: no frame was the roll's alone, something else drew the page",
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_app::{Paced, Step};

    #[test]
    fn the_median_is_never_flattered_and_the_worst_is_exact() {
        let mut s = Steady::<4>::EMPTY;
        assert_eq!((s.n, s.median(), s.worst), (0, 0, 0));
        for v in [3, 9, 9, 10, 70] {
            s.add(v);
        }
        assert_eq!((s.n, s.median(), s.worst), (5, 12, 70));
        // a long evening: no count runs over, the median stays
        for _ in 0..200_000 {
            s.add(9);
        }
        assert_eq!((s.median(), s.worst), (12, 70));
    }

    /// A late step names the sleep that ran over before it, and the next
    /// one never inherits it.
    #[test]
    fn a_late_step_says_how_long_the_loop_overslept() {
        let mut r = Roll::EMPTY;
        r.drawn(1_000, Some("Music"), step(8), 900, 1);
        r.slept(4 * 3250, 294 * 3250);
        r.slept(4 * 3250, 4 * 3250);
        r.drawn(1_300, Some("Music"), step(266), 900, 1);
        r.drawn(1_400, Some("Music"), step(40), 900, 1);
        let said = std::format!("{r}");
        assert!(
            said.contains("late: 266 ms at 1300 ms (slept 290 ms too long), 40 ms at 1400 ms (slept 0 ms too long)"),
            "{said}"
        );
    }

    fn step(late: u32) -> Paced {
        Paced {
            alone: true,
            glides: false,
            step: Some(Step {
                late,
                jump: false,
                held: false,
            }),
        }
    }

    /// Music rolled to 1,000 ms, then gone from the screen as `up` says at
    /// each 100 ms pass, and drawn again at 6,000 with a step `late`.
    fn left(late: u32, up: impl Fn(u32) -> Option<&'static str>) -> Roll {
        let mut r = Roll::EMPTY;
        r.drawn(1_000, Some("Music"), step(8), 900, 1);
        for t in (1_000..=6_000).step_by(100) {
            r.pass(t, || up(t));
        }
        r.drawn(6_000, Some("Music"), step(late), 900, 1);
        r
    }

    /// The coordinator's rule: a late step is excused only by a screen that
    /// showed something else, or nothing, for as long, and a window's
    /// opening past that.
    #[test]
    fn a_standstill_is_never_taken_for_another_screen() {
        let away = left(4_700, |t| {
            (t > 1_200 && t < 5_900)
                .then_some("Home")
                .or((t <= 1_200 || t >= 5_900).then_some("Music"))
        });
        assert_eq!((away.away, away.stood, away.stutters), (1, 0, 0));
        let dark = left(4_700, |t| (t <= 1_200 || t >= 5_900).then_some("Music"));
        assert_eq!((dark.away, dark.stood), (1, 0), "the light off");
        let still = left(4_700, |_| Some("Music"));
        assert_eq!((still.away, still.stood, still.stutters), (0, 1, 1));
        assert_eq!(still.late.worst, 4_700);
        // (another screen for one second of the five excuses none of it)
        let both = left(4_700, |t| if t < 2_200 { None } else { Some("Music") });
        assert_eq!((both.away, both.stood), (0, 1));
        // (nor does a page that stands still as it comes back: gone 4,500 ms
        // and what an opening takes is all it is let off)
        let gone = |t| (t <= 1_200 || t >= 5_900).then_some("Music");
        for (late, away) in [(4_950, 1), (4_951, 0), (5_500, 0)] {
            let r = left(late, gone);
            assert_eq!((r.away, r.stood), (away, 1 - away), "{late}");
        }
        // (a short look at another screen is let off the same way)
        let short = left(600, |t| (!(2_000..2_400).contains(&t)).then_some("Music"));
        assert_eq!((short.away, short.stutters), (1, 0));
        // (a loop that stood still is no other screen, whatever came after)
        let mut r = Roll::EMPTY;
        r.drawn(1_000, Some("Music"), step(8), 900, 1);
        r.pass(1_000, || Some("Music"));
        r.pass(5_900, || None);
        r.pass(5_950, || Some("Music"));
        r.drawn(6_000, Some("Music"), step(4_700), 900, 1);
        assert_eq!((r.away, r.stood), (0, 1));
    }

    #[test]
    fn a_late_step_and_a_late_jump_are_stutters() {
        for (late, jump, bad) in [(16, true, 0), (18, true, 1), (33, false, 0), (34, false, 1)] {
            let mut r = Roll::EMPTY;
            let mut p = step(late);
            p.step.as_mut().unwrap().jump = jump;
            r.drawn(0, Some("Music"), p, 0, 0);
            assert_eq!(r.stutters, bad, "{late} {jump}");
            let said = std::format!("{r}");
            assert_eq!(
                said.contains(&std::format!("\nlyrics roll late: {late} ms at 0 ms")),
                bad == 1,
                "{said}"
            );
            assert!(
                said.contains("lyrics roll untimed: "),
                "none landed: {said}"
            );
        }
    }

    #[test]
    fn the_roll_is_said_at_each_doubling_and_holds_every_step_at_the_end() {
        let mut r = Roll::EMPTY;
        let mut said = std::vec::Vec::new();
        for k in 1..=300 {
            // (four steps of 100 us a frame, only one of them drawn for)
            for _ in 0..4 {
                r.ticked(325);
            }
            r.drawn(k * 80, Some("Music"), step(9), 2_000, k % 2);
            r.landed(16_000);
            if r.due() {
                said.push(r.late.n);
            }
        }
        assert_eq!(said, [64, 128, 256]);
        assert_eq!(
            std::format!("{r}"),
            "lyrics roll: 300 steps, median 9 ms late, worst 9 ms, 0 stutters, 0 paused, 0 away, 0 stood still\n\
             lyrics roll frames: 300, median 16000 us, worst 16000 us\n\
             lyrics roll cost: 23920 ms of rolling; a second: 6 letters made, 12 redraws, 25000 us of the CPU, 50 steps of the clock in 5000 us more"
        );
    }
}
