//! The carousel (docs/design/spb-pages.md SPB-3e, the owner's ruling of
//! 2026-12-05): a swipe across Modern's Today lifts the ring into the
//! overview as the stylus moves, right to left with Games in the glow,
//! left to right with System; in the overview a drag moves it every way
//! at once (R577, the owner 2026-12-06: "move your finger or stylus all
//! around ... up should move the cards closer and down further away"):
//! sideways spins it with momentum and lands on a card, up brings it nearer
//! and down sends it further, under the stylus, and it rests where it is
//! let go (the owner's ruling 2026-12-07, "A"); the D-pad moves the glow a
//! card at a time and Up and Down step the nearness, a tap on the glowing
//! card (or Enter) swoops into it and opens it, a tap on another card turns
//! the ring to it, Home swoops back into Today.
//!
//! All motion is `rp_ring::motion`'s one damped spring (rule 0 in the
//! design: no decelerate-then-snap kink); the camera between the level
//! view and the overview is a second spring on `pull`, 0 to 1.

use rp_ring::motion::{
    Flick, PROJECT_S, Spring, card_at, front, land, pull_for, px_per_page, round, tall,
    tall_per_pull,
};
use rp_ring::{Cam, PAGES};

/// The stylus's travel across Today that lifts the ring all the way.
pub const LIFT_PX: f32 = 240.0;
/// A swipe starts the carousel once it has moved this far across, and
/// twice as far across as down.
pub const START_PX: i32 = TAP_PX; // R841: a press's wander never starts it
/// Past this share of the lift (its flick projected), a lifted swipe opens
/// the overview; short of it the ring falls back to Today.
pub const OPEN_AT: f32 = 0.3;
/// A press that moves less than this is a tap (R841: the one measured
/// value, [`rp_app::scroll::DRAG_PX`]).
pub const TAP_PX: i32 = rp_app::scroll::DRAG_PX as i32;
/// The swoop into a card, eased (the design: 0.4 s, not SPB's 1 s).
pub const SWOOP_MS: u32 = 400;
/// The D-pad's Up and Down step the nearness this share of the way.
pub const NEAR_STEP: f32 = 0.25;

/// Where the carousel is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// Following the swipe that opened it (`dir` +1 toward Games, -1
    /// toward System).
    Lifting { x0: u16, dir: f32 },
    /// Following a drag up from the orb that began at `y0` (SPB Shell 3D's
    /// bottom centre button, dragged up), the card in front kept.
    Rising { y0: u16 },
    /// The overview, the ring free.
    Open,
    /// Falling back to Today (a short swipe).
    Closing,
    /// Swooping into card `card` since `t0`.
    Swoop { t0: u32, card: usize },
}

/// A press in the overview.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Press {
    x0: u16,
    y0: u16,
    /// The stylus's x at the last move the ring followed.
    lx: u16,
    /// The front card's height on the screen as the pen went down
    /// ([`tall`]): the drag takes a pixel off it for every pixel down.
    tall0: f32,
    moved: bool,
}

/// What the shell does after the carousel moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// Nothing changed.
    Still,
    /// It moved: draw a frame.
    Moved,
    /// It ended on Today (fell back, or swooped into Today's card).
    Today,
    /// It swooped into card `n` (1 ..= 7: the ring's pages after Today),
    /// or fell back to it (a drag up from that page's orb let go short).
    Page(usize),
}

/// What the image draws: the camera between the level view and the
/// overview, the ring's turn, the card in the glow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// 0 the level view, 1 the overview.
    pub pull: f32,
    /// The swoop's share, 0 to 1 (eased by `rp_ring::swoop`), if swooping.
    pub swoop: Option<f32>,
    /// The ring's turn, in cards.
    pub spin: f32,
    /// The card in the glow.
    pub focus: usize,
}

impl View {
    /// Its camera.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn cam(&self) -> Cam {
        let lifted = rp_ring::between(&rp_ring::level(0.0), &rp_ring::overview(), self.pull);
        match self.swoop {
            Some(s) => rp_ring::swoop(&lifted, &rp_ring::level(0.0), s),
            None => lifted,
        }
    }
}

/// The carousel's state.
#[derive(Clone, Copy, Debug)]
pub struct Carousel {
    phase: Phase,
    pull: Spring,
    spin: Spring,
    press: Option<Press>,
    flick: Flick,
    /// The stylus's y, for the nearness's flick.
    flick_y: Flick,
    last: u32,
}

impl Carousel {
    /// A swipe across Today began at `x0` and has moved `dx` (negative:
    /// right to left): the ring starts lifting, turning toward Games
    /// (right to left) or System.
    #[must_use]
    pub fn lift(x0: u16, dx: i32, now: u32) -> Self {
        let dir = if dx < 0 { 1.0 } else { -1.0 };
        let mut c = Self {
            phase: Phase::Lifting { x0, dir },
            pull: Spring::at(0.0),
            spin: Spring::at(0.0),
            press: None,
            flick: Flick::default(),
            flick_y: Flick::default(),
            last: now,
        };
        c.flick.add(now, f32::from(x0));
        c.follow(i32::from(x0) + dx, 0, now);
        c
    }

    /// Opened by the D-pad (the key past Today's last target on that side,
    /// as a swipe that way): the ring lifts into the overview by itself,
    /// turning toward Games (`toward_games`) or System.
    #[must_use]
    pub fn by_key(toward_games: bool, now: u32) -> Self {
        let dir = if toward_games { 1.0 } else { -1.0 };
        Self {
            phase: Phase::Open,
            pull: Spring {
                x: 0.0,
                v: 0.0,
                target: 1.0,
            },
            spin: Spring {
                x: 0.0,
                v: 0.0,
                target: dir,
            },
            press: None,
            flick: Flick::default(),
            flick_y: Flick::default(),
            last: now,
        }
    }

    /// Opened by the orb (a tap, or Enter on it) on card `card`'s page
    /// (0 Today): the ring lifts into the overview by itself, that card in
    /// front and in the glow.
    #[must_use]
    pub fn open_at(card: usize, now: u32) -> Self {
        let mut c = Self::by_key(true, now);
        c.spin = Spring::at(signed(card));
        c
    }

    /// A drag up from the orb began at `y0` on card `card`'s page: the
    /// camera rises with the stylus, the card kept in front.
    #[must_use]
    pub fn rise(y0: u16, card: usize, now: u32) -> Self {
        let mut c = Self::open_at(card, now);
        c.phase = Phase::Rising { y0 };
        c.pull = Spring::at(0.0);
        c.flick.add(now, f32::from(y0));
        c
    }

    /// Whether the stylus leads it (a swipe or a drag up lifting it).
    fn led(&self) -> bool {
        matches!(self.phase, Phase::Lifting { .. } | Phase::Rising { .. })
    }

    /// The swipe moved to `(x, y)`.
    fn follow(&mut self, x: i32, y: i32, now: u32) {
        match self.phase {
            Phase::Lifting { x0, dir } => {
                let p = ((i32::from(x0) - x) as f32 * dir / LIFT_PX).clamp(0.0, 1.0);
                self.pull = Spring::at(p);
                self.spin = Spring::at(dir * p);
                self.flick.add(now, x as f32);
            }
            Phase::Rising { y0 } => {
                let p = ((i32::from(y0) - y) as f32 / LIFT_PX).clamp(0.0, 1.0);
                self.pull = Spring::at(p);
                self.flick.add(now, y as f32);
            }
            _ => {}
        }
    }

    /// What to draw.
    #[must_use]
    pub fn view(&self, now: u32) -> View {
        let swoop = match self.phase {
            Phase::Swoop { t0, .. } => {
                Some((now.wrapping_sub(t0) as f32 / SWOOP_MS as f32).min(1.0))
            }
            _ => None,
        };
        View {
            // A flick's spring may carry a hair past the two views.
            pull: self.pull.x.clamp(0.0, 1.0),
            swoop,
            spin: self.spin.x,
            focus: front(self.spin.target),
        }
    }

    /// Whether it moves by itself (the caller keeps drawing).
    #[must_use]
    pub fn moving(&self) -> bool {
        matches!(self.phase, Phase::Swoop { .. } | Phase::Closing)
            || (self.press.is_none()
                && !self.led()
                && !(self.pull.resting() && self.spin.resting()))
    }

    /// Time on to `now`.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn tick(&mut self, now: u32) -> Out {
        let dt = now.wrapping_sub(self.last);
        self.last = now;
        if self.led() || self.press.is_some() {
            return Out::Still;
        }
        let was = (self.pull, self.spin);
        self.pull.step(dt);
        self.spin.step(dt);
        match self.phase {
            Phase::Swoop { t0, card } if now.wrapping_sub(t0) >= SWOOP_MS => {
                return if card == 0 {
                    Out::Today
                } else {
                    Out::Page(card)
                };
            }
            Phase::Swoop { .. } => return Out::Moved,
            Phase::Closing if self.pull.resting() && self.spin.resting() => {
                return match front(self.spin.target) {
                    0 => Out::Today,
                    n => Out::Page(n),
                };
            }
            _ => {}
        }
        if (self.pull, self.spin) == was {
            Out::Still
        } else {
            Out::Moved
        }
    }

    /// The pen went down at `(x, y)`.
    pub fn pen_down(&mut self, x: u16, y: u16, now: u32) -> Out {
        if self.phase != Phase::Open {
            return Out::Still;
        }
        // A touch catches the moving ring where it is, near and far too.
        self.spin = Spring::at(self.spin.x);
        self.pull = Spring::at(self.pull.x.clamp(0.0, 1.0));
        self.press = Some(Press {
            x0: x,
            y0: y,
            lx: x,
            tall0: tall(self.pull.x),
            moved: false,
        });
        self.flick.clear();
        self.flick.add(now, f32::from(x));
        self.flick_y.clear();
        self.flick_y.add(now, f32::from(y));
        self.last = now;
        Out::Moved
    }

    /// The pen moved to `(x, y)`.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn pen_move(&mut self, x: u16, y: u16, now: u32) -> Out {
        if self.led() {
            self.follow(i32::from(x), i32::from(y), now);
            return Out::Moved;
        }
        let Some(mut p) = self.press else {
            return Out::Still;
        };
        let (dx, dy) = (
            i32::from(x) - i32::from(p.x0),
            i32::from(y) - i32::from(p.y0),
        );
        p.moved |= dx.abs() >= TAP_PX || dy.abs() >= TAP_PX;
        if !p.moved {
            return Out::Still;
        }
        // Both ways at once, no railing (R577). Sideways: the ring turns by
        // the stylus's step over a card's width as it is drawn now, so the
        // card under it follows it 1:1 near and far alike. Up and down:
        // the front card is as tall as when the pen went down less the
        // stylus's travel down (up: nearer, down: further), clamped to the
        // level view and the overview.
        let ppp = px_per_page(&self.view(now).cam());
        let step = i32::from(x) - i32::from(p.lx);
        self.spin = Spring::at(self.spin.x - step as f32 / ppp);
        self.pull = Spring::at(pull_for(p.tall0 - dy as f32, self.pull.x));
        p.lx = x;
        self.press = Some(p);
        self.flick.add(now, f32::from(x));
        self.flick_y.add(now, f32::from(y));
        Out::Moved
    }

    /// The pen lifted at `(x, y)`.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn pen_up(&mut self, x: u16, y: u16, now: u32) -> Out {
        self.last = now;
        if let Phase::Lifting { dir, .. } = self.phase {
            self.follow(i32::from(x), i32::from(y), now);
            // Lift speed, shares a second (the flick is in pixels).
            let v = -self.flick.speed(now) * dir / LIFT_PX;
            let open = self.pull.x + v * rp_ring::motion::PROJECT_S >= OPEN_AT;
            self.pull.v = v;
            self.spin.v = v * dir;
            if open {
                self.phase = Phase::Open;
                self.pull.target = 1.0;
                self.spin.target = dir;
            } else {
                self.phase = Phase::Closing;
                self.pull.target = 0.0;
                self.spin.target = 0.0;
            }
            return Out::Moved;
        }
        if let Phase::Rising { y0 } = self.phase {
            self.follow(i32::from(x), i32::from(y), now);
            // Rise speed, shares a second (the flick is in pixels, up
            // negative). Hardly moved is a tap: it opens.
            let v = -self.flick.speed(now) / LIFT_PX;
            let tap = (i32::from(y0) - i32::from(y)).abs() < TAP_PX;
            self.pull.v = v;
            if tap || self.pull.x + v * rp_ring::motion::PROJECT_S >= OPEN_AT {
                self.phase = Phase::Open;
                self.pull.target = 1.0;
            } else {
                self.phase = Phase::Closing;
                self.pull.target = 0.0;
            }
            return Out::Moved;
        }
        let Some(p) = self.press.take() else {
            return Out::Still;
        };
        let cam = self.view(now).cam();
        if p.moved {
            let ppp = px_per_page(&cam);
            let v = -self.flick.speed(now) / ppp;
            self.spin.v = v;
            self.spin.target = land(self.spin.x, v);
            // The nearness runs on at the stylus's speed and rests where
            // it slows, at any nearness (the owner's ruling, "A"), or at
            // the level view or the overview if it gets there first.
            let v = self.flick_y.speed(now) / tall_per_pull(self.pull.x);
            self.pull.v = v;
            self.pull.target = (self.pull.x + v * PROJECT_S).clamp(0.0, 1.0);
            return Out::Moved;
        }
        match card_at(&cam, self.spin.x, f32::from(x), f32::from(y)) {
            Some(c) if c == front(self.spin.x) => self.swoop(c, now),
            Some(c) => {
                self.turn_to(c);
                Out::Moved
            }
            None => Out::Still,
        }
    }

    /// The ring's target moved to card `c` the shortest way round.
    fn turn_to(&mut self, c: usize) {
        let here = round(self.spin.target);
        let mut d = (c as i32 - front(here) as i32).rem_euclid(PAGES as i32);
        if d > PAGES as i32 / 2 {
            d -= PAGES as i32;
        }
        self.spin.target = here + d as f32;
    }

    /// A key: Left and Right move the glow a card, Up and Down bring the
    /// ring nearer and send it further (a quarter of the way at a time,
    /// R577), Enter swoops into the card in the glow, Home swoops back into
    /// Today. `None` for a key it doesn't take.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn key(&mut self, k: crate::Key, now: u32) -> Option<Out> {
        if self.phase != Phase::Open || self.press.is_some() {
            return Some(Out::Still);
        }
        self.last = now;
        match k {
            crate::Key::Left => {
                self.spin.target = round(self.spin.target) - 1.0;
                Some(Out::Moved)
            }
            crate::Key::Right => {
                self.spin.target = round(self.spin.target) + 1.0;
                Some(Out::Moved)
            }
            crate::Key::Up | crate::Key::Down => {
                // To the next quarter mark that way, so a drag's rest
                // anywhere steps onto the marks.
                let q = self.pull.target / NEAR_STEP;
                let m = if k == crate::Key::Up {
                    (q - 1e-3) as i32
                } else {
                    (q + 1e-3) as i32 + 1
                };
                self.pull.target = (m as f32 * NEAR_STEP).clamp(0.0, 1.0);
                Some(Out::Moved)
            }
            crate::Key::Enter => Some(self.swoop(front(self.spin.target), now)),
            crate::Key::Home => {
                self.turn_to(0);
                Some(self.swoop(0, now))
            }
            _ => None,
        }
    }

    /// Swoops into card `c` (its turn lands as the camera comes down).
    fn swoop(&mut self, c: usize, now: u32) -> Out {
        self.turn_to(c);
        self.phase = Phase::Swoop { t0: now, card: c };
        self.last = now;
        Out::Moved
    }

    /// Whether it is following the swipe that opened it.
    #[must_use]
    pub fn lifting(&self) -> bool {
        self.led()
    }
}

/// Card `card` as a turn of the ring the short way from Today (7: -1).
fn signed(card: usize) -> f32 {
    let c = (card % PAGES) as i32;
    (if c > PAGES as i32 / 2 {
        c - PAGES as i32
    } else {
        c
    }) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(c: &mut Carousel, from: u32, to: u32) -> (u32, Out) {
        let mut t = from;
        while t < to {
            t += 16;
            match c.tick(t) {
                Out::Still | Out::Moved => {}
                o => return (t, o),
            }
        }
        (t, Out::Still)
    }

    /// A swipe across Today from `x0` by `dx` over `ms`, in 10 ms samples.
    fn swipe(x0: u16, dx: i32, ms: u32) -> (Carousel, u32) {
        let mut c = Carousel::lift(x0, dx.signum() * START_PX, 0);
        let steps = ms / 10;
        for k in 1..=steps {
            let x = i32::from(x0) + dx * k as i32 / steps as i32;
            c.pen_move(x as u16, 300, k * 10);
        }
        let end = (i32::from(x0) + dx) as u16;
        c.pen_up(end, 300, ms);
        (c, ms)
    }

    #[test]
    fn right_to_left_opens_the_overview_with_games_in_the_glow() {
        let (mut c, t) = swipe(400, -200, 200);
        let (_, o) = run(&mut c, t, t + 600);
        assert_eq!(o, Out::Still);
        let v = c.view(t + 600);
        assert_eq!((v.pull, v.focus), (1.0, 1), "{v:?}");
        assert!(!c.moving());
    }

    #[test]
    fn left_to_right_opens_it_with_system_in_the_glow() {
        let (mut c, t) = swipe(80, 200, 200);
        run(&mut c, t, t + 600);
        assert_eq!(c.view(t + 600).focus, 7);
    }

    #[test]
    fn the_ring_follows_the_stylus_as_it_lifts() {
        let mut c = Carousel::lift(400, -START_PX, 0);
        c.pen_move(280, 300, 50);
        let v = c.view(50);
        assert!(
            (v.pull - 0.5).abs() < 1e-6 && (v.spin - 0.5).abs() < 1e-6,
            "{v:?}"
        );
        assert!(c.lifting());
    }

    #[test]
    fn a_short_slow_swipe_falls_back_to_today() {
        let (mut c, t) = swipe(400, -40, 400);
        let (_, o) = run(&mut c, t, t + 600);
        assert_eq!(o, Out::Today);
    }

    #[test]
    fn a_short_fast_flick_still_opens_it() {
        let (mut c, t) = swipe(400, -60, 40);
        run(&mut c, t, t + 600);
        assert_eq!(c.view(t + 600).pull, 1.0);
    }

    fn open(focus_games: bool) -> (Carousel, u32) {
        let (mut c, t) = swipe(400, if focus_games { -200 } else { 200 }, 200);
        run(&mut c, t, t + 600);
        (c, t + 600)
    }

    #[test]
    fn the_d_pad_moves_the_glow_and_enter_opens_the_card() {
        let (mut c, t) = open(true);
        assert_eq!(c.key(crate::Key::Right, t), Some(Out::Moved));
        assert_eq!(c.key(crate::Key::Right, t), Some(Out::Moved));
        assert_eq!(c.view(t).focus, 3);
        assert_eq!(c.key(crate::Key::Left, t), Some(Out::Moved));
        let (t, _) = run(&mut c, t, t + 400);
        assert_eq!(c.view(t).focus, 2);
        c.key(crate::Key::Enter, t);
        let (end, o) = run(&mut c, t, t + 1000);
        assert_eq!(o, Out::Page(2));
        assert!(end - t >= SWOOP_MS && end - t < SWOOP_MS + 32);
    }

    #[test]
    fn the_d_pad_opens_it_lifting_by_itself() {
        let mut c = Carousel::by_key(true, 0);
        assert!(c.moving());
        run(&mut c, 0, 600);
        let v = c.view(600);
        assert_eq!((v.pull, v.focus), (1.0, 1));
        let mut c = Carousel::by_key(false, 0);
        run(&mut c, 0, 600);
        assert_eq!(c.view(600).focus, 7);
    }

    #[test]
    fn home_swoops_back_into_today_the_short_way() {
        let (mut c, t) = open(false);
        c.key(crate::Key::Home, t);
        assert_eq!(c.view(t).focus, 0);
        assert!(c.view(t).spin < 0.0, "System is a card before Today");
        let (_, o) = run(&mut c, t, t + 1000);
        assert_eq!(o, Out::Today);
    }

    #[test]
    fn a_drag_spins_the_ring_and_lands_on_a_card() {
        let (mut c, mut t) = open(true);
        let ppp = px_per_page(&c.view(t).cam());
        c.pen_down(300, 400, t);
        // Two cards' worth, steadily, then let go.
        for k in 1..=20 {
            t += 10;
            c.pen_move((300.0 - 2.0 * ppp * k as f32 / 20.0) as u16, 400, t);
        }
        c.pen_up((300.0 - 2.0 * ppp) as u16, 400, t);
        let (t, _) = run(&mut c, t, t + 800);
        let v = c.view(t);
        // Moving when let go: it runs on past the third card.
        assert!(v.spin >= 3.0 && v.spin == round(v.spin), "{v:?}");
        assert!(!c.moving());
    }

    /// A stroke from `(x0, y0)` to `(x1, y1)` in 10 ms samples over `ms`,
    /// held still for `hold` ms at its end, then let go.
    fn stroke(
        c: &mut Carousel,
        t: u32,
        from: (i32, i32),
        to: (i32, i32),
        ms: u32,
        hold: u32,
    ) -> u32 {
        c.pen_down(from.0 as u16, from.1 as u16, t);
        let steps = ms / 10;
        for k in 1..=steps {
            let x = from.0 + (to.0 - from.0) * k as i32 / steps as i32;
            let y = from.1 + (to.1 - from.1) * k as i32 / steps as i32;
            c.pen_move(x as u16, y as u16, t + k * 10);
        }
        let end = t + ms + hold;
        c.pen_up(to.0 as u16, to.1 as u16, end);
        end
    }

    #[test]
    fn up_brings_the_ring_nearer_and_down_sends_it_further_under_the_stylus() {
        // R577, the owner: "up should move the cards closer and down
        // further away".
        let (mut c, t) = open(true);
        let h1 = tall(1.0);
        c.pen_down(240, 500, t);
        for k in 1..=20u32 {
            c.pen_move(240, (500 - 10 * k) as u16, t + 10 * k);
            // (inside the measured slop it may still be a tap, R841)
            if (10 * k as i32) < TAP_PX {
                continue;
            }
            // Every pixel up a pixel on the front card's height.
            let h = tall(c.view(t + 10 * k).pull);
            assert!(
                (h - (h1 + 10.0 * k as f32)).abs() < 1.0,
                "{k}: {h} want {}",
                h1 + 10.0 * k as f32
            );
        }
        let near = c.view(t + 200).pull;
        assert!(near > 0.2 && near < 0.8, "{near}");
        // Back down where it began: as far as it was.
        for k in 1..=20u32 {
            c.pen_move(240, (300 + 10 * k) as u16, t + 200 + 10 * k);
        }
        assert!(c.view(t + 400).pull > 0.999);
        // Further down: held at the overview, nothing past it.
        c.pen_move(240, 630, t + 410);
        assert_eq!(c.view(t + 410).pull, 1.0);
        // Up past the level view: held there.
        c.pen_move(240, 0, t + 420);
        c.pen_move(240, 0, t + 430);
        assert!(c.view(t + 430).pull < 0.1, "{:?}", c.view(t + 430));
    }

    #[test]
    fn one_stroke_moves_it_both_ways_at_once() {
        let (mut c, t) = open(true);
        let ppp = px_per_page(&c.view(t).cam());
        // Up and to the left, slowly, then held still and let go.
        let end = stroke(&mut c, t, (300, 500), (300 - ppp as i32 / 2, 380), 400, 100);
        let v = c.view(end);
        assert!(v.pull < 0.9, "no nearer: {v:?}");
        assert!(v.spin > 0.2 + 1.0, "no turn: {v:?}");
    }

    #[test]
    fn let_go_it_rests_where_it_is_and_lands_on_a_card() {
        // The owner's ruling (2026-12-07): A, the ring rests where it is
        // let go.
        let (mut c, t) = open(true);
        let end = stroke(&mut c, t, (240, 500), (260, 380), 300, 100);
        let held = c.view(end).pull;
        let (t, _) = run(&mut c, end, end + 800);
        let v = c.view(t);
        assert!((v.pull - held).abs() < 0.02, "{held} -> {v:?}");
        assert!(v.pull > 0.1 && v.pull < 0.9, "{v:?}");
        assert!(v.spin == round(v.spin), "{v:?}");
        assert!(!c.moving());
        // A tap now still swoops into the card in front.
        c.pen_down(240, 450, t);
        c.pen_up(240, 450, t + 40);
        let (_, o) = run(&mut c, t + 40, t + 1000);
        assert_eq!(o, Out::Page(1));
    }

    #[test]
    fn a_flick_down_runs_on_further_and_stops_at_the_overview() {
        let (mut c, t) = open(true);
        // Slowly up to about halfway, then a fast flick down.
        let t = stroke(&mut c, t, (240, 500), (240, 300), 400, 100);
        let (t, _) = run(&mut c, t, t + 800);
        let mid = c.view(t).pull;
        let end = stroke(&mut c, t, (240, 300), (240, 360), 30, 0);
        let let_go = c.view(end).pull;
        let mut top = let_go;
        let mut s = end;
        while s < end + 800 {
            s += 16;
            c.tick(s);
            let p = c.view(s).pull;
            assert!(
                p <= 1.0 && p + 1e-6 >= top,
                "it turned back: {top} then {p}"
            );
            top = p;
        }
        assert!(top > let_go + 0.05, "{mid} {let_go} {top}");
        assert!(!c.moving());
    }

    #[test]
    fn the_d_pad_s_up_and_down_step_the_nearness() {
        let (mut c, t) = open(true);
        assert_eq!(c.key(crate::Key::Up, t), Some(Out::Moved));
        let (t, _) = run(&mut c, t, t + 600);
        assert_eq!(c.view(t).pull, 0.75);
        c.key(crate::Key::Up, t);
        c.key(crate::Key::Up, t);
        c.key(crate::Key::Up, t);
        c.key(crate::Key::Up, t);
        let (t, _) = run(&mut c, t, t + 600);
        assert_eq!(c.view(t).pull, 0.0);
        // A drag's rest between marks: the keys step onto them.
        let end = stroke(&mut c, t, (240, 200), (240, 300), 400, 100);
        let (t, _) = run(&mut c, end, end + 800);
        let p = c.view(t).pull;
        assert!(p > 0.0 && p < 0.5 && p % 0.25 != 0.0, "{p}");
        c.key(crate::Key::Down, t);
        let (t, _) = run(&mut c, t, t + 600);
        let q = c.view(t).pull;
        assert!(q > p && q % 0.25 == 0.0 && q - p <= 0.25, "{p} -> {q}");
        // Enter still opens the card in the glow, near or far.
        c.key(crate::Key::Enter, t);
        let (_, o) = run(&mut c, t, t + 1000);
        assert_eq!(o, Out::Page(1));
    }

    #[test]
    fn a_tap_on_the_front_card_swoops_into_it_and_on_another_turns_to_it() {
        let (mut c, t) = open(true);
        // Card 2 is right of the front (card 1).
        let cam = c.view(t).cam();
        let (q, _, _) = rp_ring::motion::card(&cam, c.view(t).spin, 2).unwrap();
        let (x, y) = ((q[0].0 + q[2].0) / 2.0, (q[0].1 + q[2].1) / 2.0);
        c.pen_down(x as u16, y as u16, t);
        c.pen_up(x as u16, y as u16, t + 50);
        let (t, _) = run(&mut c, t + 50, t + 600);
        assert_eq!(c.view(t).focus, 2);
        c.pen_down(240, 400, t);
        c.pen_up(240, 400, t + 50);
        let (_, o) = run(&mut c, t + 50, t + 1000);
        assert_eq!(o, Out::Page(2));
    }
}
