//! The two bars while the app switcher's front card leaves the app's window
//! or fills it (R1197, the moving mock-up the decision was to, 2026-12-26):
//! the app's own bars turn into the switcher's with the card, not in one
//! frame.
//!
//! Rule 0: Android and iOS fade a picture of the old bar out over the new
//! one, two layers of words mixed on the GPU. On the 2700G a layer more is
//! a frame's time. Ours is one set of words at any moment: the old ones out
//! by half the way, the new ones in from there, over one background mixed
//! offline of the two (two colors a bar, no layer), so a bar costs what it
//! costs at rest, and the words that stay (Start, Back) never move.

use rp_draw::{Argb, Frame};

use crate::{Shell, switcher::APPS};

/// The steps from one bar to the other: the bars are drawn again only as
/// one is passed.
const STEPS: u8 = 16;

/// Where the bars are between the app's and the switcher's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mix {
    /// The app whose card it is.
    pub app: u8,
    /// How far to the switcher's, of [`STEPS`] (less: whole, it is `None`).
    at: u8,
}

/// What a bar's words that come and go were drawn as: the commands from one
/// number to another, at most four runs.
pub(crate) type Runs = [(u16, u16); 4];

impl Mix {
    /// Whether the words are still the app's.
    pub const fn old(self) -> bool {
        self.at < STEPS / 2
    }

    /// How solid the words drawn are, 0 to 256, eased: the app's go by half
    /// the way, the switcher's come from there.
    fn ink(self) -> u32 {
        let half = u32::from(STEPS / 2);
        let t = u32::from(self.at).abs_diff(half) * 256 / half;
        (t * t * (768 - 2 * t)) >> 16
    }

    /// The background: `app`'s going to `home`'s, each over the same
    /// wallpaper, as one color with its own opacity.
    pub fn back(self, app: Argb, home: Argb) -> Argb {
        let (k, n) = (u32::from(self.at), u32::from(STEPS));
        let (wa, wh) = ((n - k) * (app >> 24), k * (home >> 24));
        let sum = wa + wh;
        if sum == 0 {
            return 0;
        }
        let of = |s: u32| {
            let (a, h) = ((app >> s) & 0xFF, (home >> s) & 0xFF);
            ((a * wa + h * wh + sum / 2) / sum) << s
        };
        (((sum + n / 2) / n) << 24) | of(16) | of(8) | of(0)
    }
}

impl Shell {
    /// Where the bars are: `None` when they are all the screen's own.
    pub(crate) fn bar_mix(&self) -> Option<Mix> {
        let up = self.switcher()?;
        let at = (up.pulled() * f32::from(STEPS)) as u8;
        let app = up.front_app().filter(|&n| usize::from(n) < APPS)?;
        (at < STEPS && self.lock.is_none()).then_some(Mix { app, at })
    }

    /// Kept app `n`'s own title and softkeys, as its bars had them: the
    /// copy made as it was left, since its memory may be put away (R1508).
    pub(crate) fn kept_words(&self, n: u8) -> (&str, (&str, &str)) {
        match self.warm.get(usize::from(n)).and_then(Option::as_ref) {
            Some((g, _)) => {
                let [title, left, right] = g.left_words();
                (title, (left, right))
            }
            None => (
                rp_app::system::APPS
                    .get(usize::from(n))
                    .copied()
                    .unwrap_or(""),
                ("Back", ""),
            ),
        }
    }

    /// The bars marked if they come to another step than `was`.
    pub(crate) fn bars_moved(&mut self, was: Option<Mix>) {
        if self.bar_mix() != was {
            self.dirty(crate::TITLE);
            self.dirty(crate::SOFTKEYS);
        }
    }

    /// A flick to Today left the bars part of the way (R1197): they go on
    /// to the switcher's in the picture that fades, `up` the switcher as it
    /// was left.
    pub(crate) fn bars_go_on(&mut self, up: Option<crate::switcher::Up>) {
        self.bars_left = up.map(|up| (up, None, self.now));
    }

    /// The bars as they are at `now` after a flick to Today, in `f` with
    /// their two places marked, for the picture that fades. `false`: as they
    /// were drawn last, or all the way (`f` is then left alone).
    pub fn bars_after(&mut self, f: &mut Frame, now: u32) -> bool {
        if self.screen != crate::Screen::Today || self.switcher().is_some() || self.lock.is_some() {
            self.bars_left = None;
        }
        let Some((mut up, last, at)) = self.bars_left.take() else {
            return false;
        };
        up.go_on(now.wrapping_sub(at));
        // (drawn as the switcher draws them: it is up for this alone)
        self.put_switcher(Some(up));
        let step = self.bar_mix().map_or(STEPS, |m| m.at);
        let new = last != Some(step);
        if new {
            f.clear();
            f.damage(crate::TITLE);
            f.damage(crate::SOFTKEYS);
            self.scene(f);
            self.look(f);
            self.home_over(f);
            self.glow_pass(f, 0);
            self.contrast_pass(f, 0);
            self.bars_fade(f);
            f.tint_the_glass(); // (as `frame` ends, R487)
        }
        if let Some(up) = self.put_switcher(None)
            && step < STEPS
        {
            self.bars_left = Some((up, Some(step), now));
        }
        new
    }

    /// The words that come or go made as solid as the way has come, after
    /// every pass over their colors (the look's, the glow's, the dial's).
    pub(crate) fn bars_fade(&self, f: &mut Frame) {
        let Some(m) = self.bar_mix() else {
            return;
        };
        let ink = m.ink();
        for (from, to) in self.bar_runs.get() {
            f.map_colors_in(usize::from(from)..usize::from(to), |c, _| {
                ((((c >> 24) * ink) >> 8) << 24) | (c & 0x00FF_FFFF)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{boxed::Box, string::String, vec::Vec};

    use super::*;
    use crate::{Input, Screen, tests::drawn};
    use rp_draw::Cmd;

    struct Named(&'static str);
    impl rp_app::Program for Named {
        fn title(&self) -> &'static str {
            "Milk and eggs"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            (self.0, "New")
        }
        fn draw(&mut self, _: &mut rp_app::Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn reopen(&mut self, _: u8) -> bool {
            true
        }
    }

    /// An app left is never read again for its bars (R1508: its memory may
    /// be put away): the words are the shell's copy, nothing of the app's
    /// is pointed at, and the app says its own again once it is back.
    #[test]
    fn an_app_left_has_its_words_in_the_shell_s_memory() {
        use rp_app::Program as _;
        static APPS: [&str; 2] = ["Milk and eggs", "Home"];
        let mut s = crate::tests::shell(true);
        s.use_programs(true);
        drawn(&mut s);
        s.open_program_n(3, Box::leak(Box::new(Named(APPS[1]))));
        s.end_opening();
        drawn(&mut s);
        s.leave_program();
        let (title, (left, right)) = s.kept_words(3);
        assert_eq!((title, left, right), (APPS[0], "Home", "New"));
        assert!(left.as_ptr() != APPS[1].as_ptr(), "the app's own memory");
        let (g, _) = s.warm[3].as_ref().unwrap();
        assert_eq!((g.title(), g.softkeys()), ("", ("", "")));
        let g = s.take_warm(3, 0).unwrap();
        assert_eq!((g.title(), g.softkeys()), (APPS[0], ("Home", "New")));
    }

    /// What `f` draws in the two bars.
    fn bars(f: &Frame) -> Vec<String> {
        f.cmds()
            .filter(|c| {
                let y = match c {
                    Cmd::Text { baseline, .. } => *baseline,
                    Cmd::HGradient { r, .. }
                    | Cmd::Tint { r, .. }
                    | Cmd::Outline { r, .. }
                    | Cmd::Fill { r, .. } => r.y,
                    Cmd::Cover { y, .. } => (*y).max(0) as u16,
                    _ => return false,
                };
                !(36..600).contains(&y)
            })
            .map(|c| match c {
                // (its words, not where the frame keeps them)
                Cmd::Text {
                    x,
                    baseline,
                    font,
                    color,
                    text,
                } => {
                    let t = String::from_utf8_lossy(f.text_of(*text));
                    std::format!("{t} {x} {baseline} {color:x} {:p}", *font)
                }
                c => std::format!("{c:?}"),
            })
            .collect()
    }

    /// The words of `f`'s bars and how solid each is.
    fn words(f: &Frame) -> Vec<(String, u32)> {
        f.cmds()
            .filter_map(|c| match c {
                Cmd::Text {
                    baseline,
                    color,
                    text,
                    ..
                } if !(36..600).contains(baseline) => {
                    let t = f.text_of(*text);
                    Some((String::from_utf8_lossy(t).into_owned(), color >> 24))
                }
                _ => None,
            })
            .collect()
    }

    /// From an app up into the stack and back: each end is the bar that is
    /// there at rest, command for command, and no word goes from one frame
    /// to the next while it shows.
    #[test]
    fn the_bars_go_with_the_card_from_the_app_s_to_the_switcher_s_and_back() {
        use rp_weather::settings::Appearance;
        for look in [Appearance::Dark, Appearance::Light] {
            for left in ["Back", "Home"] {
                let mut s = crate::tests::shell(true);
                s.use_programs(true);
                s.wset.appearance = look;
                drawn(&mut s);
                s.open_program_n(3, Box::leak(Box::new(Named(left))));
                s.end_opening();
                let app = bars(&drawn(&mut s));
                s.input(Input::PenDown { x: 400, y: 630 });
                s.now += 10;
                s.input(Input::PenMove { x: 400, y: 602 });
                assert!(s.switcher().is_some());
                assert_eq!(bars(&drawn(&mut s)), app, "{look:?}: its first frame");
                let mut last = words(&drawn(&mut s));
                let mut step = |s: &mut Shell| {
                    let f = drawn(s);
                    let now = words(&f);
                    let solid = |l: &[(String, u32)], w: &str| {
                        l.iter().filter(|x| x.0 == w).map(|x| x.1).max()
                    };
                    for (w, _) in last.iter().chain(&now) {
                        let (a, b) = (solid(&last, w), solid(&now, w));
                        let (a, b) = (a.unwrap_or(0), b.unwrap_or(0));
                        assert!(a.abs_diff(b) <= 80, "{look:?}: {w} from {a} to {b}");
                    }
                    assert_eq!(solid(&now, "Start"), solid(&last, "Start"));
                    if left == "Back" {
                        assert!(solid(&now, "Back") >= Some(0xF0), "it stays");
                    }
                    last = now;
                    f
                };
                for up in (0..=88u16).step_by(4) {
                    s.now += 60;
                    s.input(Input::PenMove {
                        x: 400,
                        y: 602 - up,
                    });
                    step(&mut s);
                }
                s.now += 300;
                s.input(Input::PenUp { x: 400, y: 514 });
                while s.animating() {
                    s.tick(s.now + 8);
                    step(&mut s);
                }
                assert!(s.bar_mix().is_none() && s.switcher().is_some());
                let stack = step(&mut s);
                assert!(!words(&stack).iter().any(|w| w.0 == "New"));
                assert!(words(&stack).iter().any(|w| w.0 == "Close"));
                // and back into it, its bars there before it is
                let _ = s.switcher_back();
                let mut end = Vec::new();
                while s.screen() == Screen::Today {
                    if s.switcher().is_some() {
                        end = bars(&step(&mut s));
                    }
                    match s.tick(s.now + 8) {
                        crate::Action::OpenProgram(n) => {
                            s.open_program_n(n, Box::leak(Box::new(Named(left))));
                        }
                        _ => assert!(s.now < 60_000),
                    }
                }
                s.end_opening();
                let app = bars(&drawn(&mut s));
                assert_eq!(end, app, "{look:?}: the app's as it opens");
            }
        }
    }

    /// After a flick shorter than the way the bars take, they go on as they
    /// would have: no word jumps, and the end is the stack's at rest,
    /// command for command, while Today's own frames know nothing of it.
    #[test]
    fn after_a_short_flick_the_bars_go_on_to_the_switcher_s() {
        use rp_weather::settings::Appearance;
        for look in [Appearance::Dark, Appearance::Light] {
            for (up, speed) in [(30u16, 1_000u32), (50, 1_140), (80, 3_000)] {
                let open = || {
                    let mut s = crate::tests::shell(true);
                    s.use_programs(true);
                    s.wset.appearance = look;
                    drawn(&mut s);
                    s.open_program_n(3, Box::leak(Box::new(Named("Home"))));
                    s.end_opening();
                    drawn(&mut s);
                    s.input(Input::PenDown { x: 400, y: 630 });
                    s.now += 8;
                    s.input(Input::PenMove { x: 400, y: 602 });
                    s
                };
                // the stack at rest
                let mut s = open();
                s.input(Input::PenMove { x: 400, y: 480 });
                s.now += 400;
                s.input(Input::PenUp { x: 400, y: 480 });
                while s.animating() {
                    s.tick(s.now + 8);
                }
                assert!(s.switcher().is_some() && s.bar_mix().is_none());
                let rest = bars(&drawn(&mut s));
                // let go at once, and the second stroke while the stack
                // still comes to rest
                let mut s = open();
                s.now += 8;
                s.input(Input::PenUp { x: 400, y: 600 });
                for _ in 0..12 {
                    s.tick(s.now + 8);
                }
                assert!(s.switcher().is_some());
                s.input(Input::PenDown { x: 400, y: 630 });
                s.now += 8;
                s.input(Input::PenMove { x: 400, y: 602 });
                let mut y = 602;
                let mut last = words(&drawn(&mut s));
                while y > 602 - up {
                    let by = (speed * 8 / 1_000) as u16;
                    y = y.saturating_sub(by).max(602 - up);
                    s.now += u32::from(by) * 1_000 / speed;
                    s.input(Input::PenMove { x: 400, y });
                    last = words(&drawn(&mut s));
                }
                s.input(Input::PenUp { x: 400, y });
                assert!(s.flicked().is_some(), "{up} rows at {speed}");
                assert!(s.switcher().is_none());
                let mut f = Box::<Frame>::default();
                let (mut end, mut steps, t0) = (Vec::new(), 0, s.now);
                for t in (17..=300).step_by(17) {
                    if !s.bars_after(&mut f, t0 + t) {
                        continue;
                    }
                    steps += 1;
                    assert_eq!(f.dirty(), [crate::TITLE, crate::SOFTKEYS]);
                    let now = words(&f);
                    let solid = |l: &[(String, u32)], w: &str| {
                        l.iter().filter(|x| x.0 == w).map(|x| x.1).max()
                    };
                    assert_eq!(solid(&now, "Start"), solid(&last, "Start"));
                    // never the old words again once the new ones show
                    if solid(&last, "Close") > Some(0) {
                        assert_eq!(solid(&now, "New"), None, "{t} ms");
                        assert!(solid(&now, "Close") >= solid(&last, "Close"));
                    }
                    (last, end) = (now, bars(&f));
                    assert!(s.switcher().is_none(), "Today is up");
                }
                // (the first stroke and the 96 ms after it took them most of
                // the way)
                assert!(steps >= 1, "{look:?} {up}: {steps} steps");
                assert_eq!(end, rest, "{look:?} {up}: the switcher's own");
                assert!(!s.bars_after(&mut f, t0 + 400), "once there, no more");
            }
        }
    }

    #[test]
    fn the_words_are_whole_at_the_app_s_end_and_gone_half_way() {
        let at = |at| Mix { app: 1, at };
        assert_eq!((at(0).ink(), at(STEPS / 2).ink()), (256, 0));
        assert!(at(STEPS / 2 - 1).old() && !at(STEPS / 2).old());
        for k in 1..STEPS / 2 {
            assert!(at(k).ink() < at(k - 1).ink());
            assert!(at(STEPS / 2 + k).ink() > at(STEPS / 2 + k - 1).ink());
        }
        // the background: the app's own at its end, over any wallpaper the
        // mix of what the two would be
        let (app, home) = (0xFF12_171D, 0x4CC0_C8D0);
        assert_eq!(at(0).back(app, home), app);
        let over = |c: u32, w: u32| {
            let a = c >> 24;
            ((c & 0xFF) * a + w * (255 - a)) as f32 / 255.0
        };
        for k in 0..STEPS {
            for w in [0, 90, 255] {
                let t = f32::from(k) / f32::from(STEPS);
                let want = over(app, w) * (1.0 - t) + over(home, w) * t;
                let got = over(at(k).back(app, home), w);
                assert!((got - want).abs() < 1.5, "{k} over {w}: {got}, not {want}");
            }
        }
    }
}
