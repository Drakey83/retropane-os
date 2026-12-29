//! The carousel (docs/design/spb-pages.md SPB-3e, the ruling of
//! 2026-12-05): a swipe across Modern's Today lifts the ring into the
//! overview as the stylus moves, right to left with Games in the glow, left
//! to right with System; in the overview a drag moves it every way at once
//! (R577, 2026-12-06): sideways spins it with momentum and lands on a card,
//! up brings it nearer and down sends it further, under the stylus, and it
//! rests where it is let go (the ruling 2026-12-07, "A"); the D-pad moves
//! the glow a card at a time and Up and Down step the nearness, a tap on
//! the glowing card (or Enter) swoops into it and opens it, a tap on
//! another card turns the ring to it, Home swoops back into Today.
//!
//! All motion is `rp_ring::motion`'s one damped spring (rule 0 in the
//! design: no decelerate-then-snap kink); the camera between the level
//! view and the overview is a second spring on `pull`, 0 to 1.
//!
//! The cards in the user's own order (R1146, the pick 1A, 2026-12-25,
//! docs/design/arrange-and-widgets.md): a card held under the stylus for
//! [`HOLD_MS`] (or Enter held, or the Edit softkey) rises out of the ring;
//! dragged, or sent on by Left and Right, it goes round, the others moving
//! over once it is past half way across them; near a side the ring turns
//! under it; let go (Enter, Done) it lands, and Cancel (Home, or let go on
//! that softkey) puts all back. Phones rearrange in a mode of its own, every
//! icon shaking until Done, and wait 650 ms before the others make room.
//! Ours has no mode and no wait: the held card is the only state, and
//! everything moves on the ring's one spring.

use rp_ring::motion::{
    Flick, PROJECT_S, Spring, card_at, front, land, pull_for, px_per_page, round, tall,
    tall_per_pull,
};
use rp_ring::{Cam, PAGES, Places};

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
/// A card held this long under a still stylus rises out of the ring.
pub const HOLD_MS: u32 = 500;
/// A held card within this of a side turns the ring under it...
const EDGE_PX: f32 = 72.0;
/// ...at up to this many cards a second.
const EDGE_TURN: f32 = 3.0;
/// The others move over once the held card is this far into their place
/// (past half: a stylus resting on the line can't make two change to and
/// fro).
const OVER: f32 = 0.6;
/// How far from the front a held card goes before the ring turns instead.
const REACH: f32 = 1.4;
/// The ring's cards as they ship, by place.
pub const SHIPPED: [u8; PAGES] = [0, 1, 2, 3, 4, 5, 6, 7];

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
    /// When it went down.
    t0: u32,
}

/// The card held out of the ring.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    card: usize,
    /// The place it was lifted from, and the one it would land in
    /// (counted on round the ring, past 7 and below 0).
    from: i32,
    place: i32,
    pen: Option<Grip>,
}

/// The stylus on the held card.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grip {
    x0: u16,
    x: u16,
    /// Where the card was as it was taken, in cards from the front.
    off: f32,
    /// It has been carried (or was lifted by this very press): letting go
    /// drops it.
    carried: bool,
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
    /// It swooped into card `n` (1..= 7: the ring's pages after Today),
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
    /// Where the cards stand, and the one lifted.
    pub places: Places,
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
    /// The card in each place.
    order: [u8; PAGES],
    /// Each card's place, moving over.
    at: [Spring; PAGES],
    held: Option<Held>,
    /// The card above the ring (held, or still landing) and how far.
    top: Option<usize>,
    up: Spring,
    /// A card was put down in a new place, not yet told
    /// ([`Self::rearranged`]).
    moved_on: bool,
    /// The D-pad's centre went down then: let go it opens the card in the
    /// glow, held [`HOLD_MS`] it lifts it.
    centre: Option<u32>,
    /// The D-pad turns it from one card's page to the next ([`Self::turn`]).
    turns: bool,
}

impl Carousel {
    /// At rest on `spin` of the ring in `order`.
    fn still(phase: Phase, order: [u8; PAGES], now: u32) -> Self {
        let mut at = [Spring::at(0.0); PAGES];
        for (place, &card) in order.iter().enumerate() {
            at[usize::from(card) % PAGES] = Spring::at(place as f32);
        }
        Self {
            phase,
            pull: Spring::at(0.0),
            spin: Spring::at(0.0),
            press: None,
            flick: Flick::default(),
            flick_y: Flick::default(),
            last: now,
            order,
            at,
            held: None,
            top: None,
            up: Spring::at(0.0),
            moved_on: false,
            centre: None,
            turns: false,
        }
    }

    /// A swipe across Today began at `x0` and has moved `dx` (negative:
    /// right to left): the ring starts lifting, turning toward Games
    /// (right to left) or System, as the ring ships (`order`: the card in
    /// each place, Today first).
    #[must_use]
    pub fn lift(x0: u16, dx: i32, order: [u8; PAGES], now: u32) -> Self {
        let dir = if dx < 0 { 1.0 } else { -1.0 };
        let mut c = Self::still(Phase::Lifting { x0, dir }, order, now);
        c.flick.add(now, f32::from(x0));
        c.follow(i32::from(x0) + dx, 0, now);
        c
    }

    /// Opened by the D-pad (the key past Today's last target on that side,
    /// as a swipe that way): the ring lifts into the overview by itself,
    /// turning toward the card after Today (`onward`) or the last.
    #[must_use]
    pub fn by_key(onward: bool, order: [u8; PAGES], now: u32) -> Self {
        let mut c = Self::still(Phase::Open, order, now);
        c.pull.target = 1.0;
        c.spin.target = if onward { 1.0 } else { -1.0 };
        c
    }

    /// Opened by the orb (a tap, or Enter on it) on card `card`'s page
    /// (0 Today): the ring lifts into the overview by itself, that card in
    /// front and in the glow.
    #[must_use]
    pub fn open_at(card: usize, order: [u8; PAGES], now: u32) -> Self {
        let mut c = Self::by_key(true, order, now);
        c.spin = Spring::at(signed(c.place_of(card)));
        c
    }

    /// The D-pad past a card's side: the ring at full size, turned from
    /// card `from` to card `to` beside it, then `to`'s page.
    #[must_use]
    pub fn turn(from: usize, to: usize, order: [u8; PAGES], now: u32) -> Self {
        let mut c = Self::still(Phase::Closing, order, now);
        c.spin = Spring::at(signed(c.place_of(from)));
        c.turn_to(to);
        c.turns = true;
        c
    }

    /// The card a turn by the D-pad ends on, while it lasts.
    #[must_use]
    pub fn turning(&self) -> Option<usize> {
        self.turns.then(|| self.in_front(self.spin.target))
    }

    /// Card `card`'s place.
    fn place_of(&self, card: usize) -> usize {
        self.order
            .iter()
            .position(|&c| usize::from(c) == card)
            .unwrap_or(0)
    }

    /// The card in front with the ring turned `spin`.
    fn in_front(&self, spin: f32) -> usize {
        usize::from(self.order[front(spin)])
    }

    /// A drag up from the orb began at `y0` on card `card`'s page: the
    /// camera rises with the stylus, the card kept in front.
    #[must_use]
    pub fn rise(y0: u16, card: usize, order: [u8; PAGES], now: u32) -> Self {
        let mut c = Self::open_at(card, order, now);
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
            focus: self
                .held
                .map_or_else(|| self.in_front(self.spin.target), |h| h.card),
            places: Places {
                at: self.at.map(|s| s.x),
                up: self.top.map(|c| (c, self.up.x.clamp(0.0, 1.0))),
            },
        }
    }

    /// Whether a card is held out of the ring: the softkeys are Done and
    /// Cancel.
    #[must_use]
    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// The cards in their new order, Today first, once after one was put
    /// down in another place: the shell keeps it. Today leads because a ring
    /// has no first place: moving Today and moving all the others the other
    /// way are the same ring.
    pub fn rearranged(&mut self) -> Option<[u8; PAGES]> {
        core::mem::take(&mut self.moved_on).then(|| {
            let mut o = self.order;
            o.rotate_left(self.place_of(0));
            o
        })
    }

    /// Card `card` lifted out of the ring, by the stylus at `x` (none: a
    /// key), the camera going up to the overview.
    fn pick_up(&mut self, card: usize, x: Option<u16>) -> Out {
        let place = round(self.at[card].target) as i32;
        // The turn that shows it, wherever the ring has been turned to.
        let turns = round((self.spin.x - place as f32) / PAGES as f32) as i32;
        let place = place + turns * PAGES as i32;
        let off = place as f32 - self.at[card].target;
        self.at[card].x += off;
        self.at[card].target += off;
        self.press = None;
        self.held = Some(Held {
            card,
            from: place,
            place,
            pen: x.map(|x| Grip {
                x0: x,
                x,
                off: self.at[card].x - self.spin.x,
                carried: true,
            }),
        });
        self.top = Some(card);
        self.up.target = 1.0;
        self.pull.target = 1.0;
        if x.is_none() {
            self.spin.target = place as f32;
        }
        Out::Moved
    }

    /// The held card's landing place moved to `to`, each card it passes
    /// stepping over into the place it left.
    fn pass(&mut self, h: &mut Held, to: i32) {
        let n = PAGES as i32;
        while h.place != to {
            let step = (to - h.place).signum();
            let (here, next) = (h.place.rem_euclid(n), (h.place + step).rem_euclid(n));
            let other = self.order[next as usize];
            self.order[here as usize] = other;
            self.order[next as usize] = h.card as u8;
            self.at[usize::from(other)].target -= step as f32;
            h.place += step;
        }
    }

    /// The held card put down where it is, or (`back`) where it came from.
    fn put_down(&mut self, back: bool) -> Out {
        let Some(mut h) = self.held.take() else {
            return Out::Still;
        };
        if back {
            let from = h.from;
            self.pass(&mut h, from);
        }
        self.at[h.card].target = h.place as f32;
        self.spin.target = h.place as f32;
        self.up.target = 0.0;
        self.moved_on |= (h.place - h.from).rem_euclid(PAGES as i32) != 0;
        Out::Moved
    }

    /// The held card put back where it was lifted from (Cancel).
    pub fn cancel(&mut self) -> Out {
        self.put_down(true)
    }

    /// The Edit softkey: the card in the glow lifted, or the one held put
    /// down (Done).
    pub fn edit(&mut self, now: u32) -> Out {
        if self.phase != Phase::Open || self.press.is_some() {
            return Out::Still;
        }
        self.last = now;
        if self.held.is_some() {
            return self.put_down(false);
        }
        self.pick_up(self.in_front(self.spin.target), None)
    }

    /// The D-pad's centre went down (`true`) or up with the overview open: a
    /// press opens the card in the glow as it lifts, so holding it can lift
    /// the card instead; with a card held, the press puts it down.
    pub fn centre(&mut self, down: bool, now: u32) -> Out {
        if !down {
            return match self.centre.take() {
                Some(_) => self.key(crate::Key::Enter, now).unwrap_or(Out::Still),
                None => Out::Still,
            };
        }
        if self.held.is_some() {
            return self.key(crate::Key::Enter, now).unwrap_or(Out::Still);
        }
        self.centre = (self.phase == Phase::Open && self.press.is_none()).then_some(now);
        Out::Still
    }

    /// Whether the held card is on the stylus.
    #[must_use]
    pub fn carried(&self) -> bool {
        self.held.and_then(|h| h.pen).is_some_and(|g| g.carried)
    }

    /// The held card under its stylus, and the ring turning under it near a
    /// side, `dt` ms on.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn carry(&mut self, dt: u32, now: u32) {
        let Some(mut h) = self.held else { return };
        if let Some(g) = h.pen {
            let x = f32::from(g.x);
            let w = rp_ring::W as f32;
            let near = |d: f32| ((EDGE_PX - d) / EDGE_PX).clamp(0.0, 1.0);
            if g.carried {
                let turn = near(w - x) - near(x);
                self.spin =
                    Spring::at(self.spin.x + turn * EDGE_TURN * dt.min(100) as f32 / 1000.0);
            }
            let ppp = px_per_page(&self.view(now).cam());
            let off = g.off + (x - f32::from(g.x0)) / ppp;
            let at = self.spin.x + off.clamp(-REACH, REACH);
            self.at[h.card] = Spring::at(at);
            let past = at - h.place as f32;
            if past.abs() >= OVER {
                let to = round(at) as i32;
                self.pass(&mut h, to);
            }
        }
        self.held = Some(h);
    }

    /// Whether the stylus on a held card has the ring turning.
    fn at_a_side(&self) -> bool {
        self.held.and_then(|h| h.pen).is_some_and(|g| {
            let x = f32::from(g.x);
            g.carried && (x < EDGE_PX || rp_ring::W as f32 - x < EDGE_PX)
        })
    }

    /// Where it was going, at once (Motion None): `None` with nothing on
    /// its way, or with a card or the ring under the stylus.
    pub fn at_once(&mut self) -> Option<Out> {
        if self.led() || self.press.is_some() || self.held.is_some() || self.centre.is_some() {
            return None;
        }
        if !self.moving() {
            return None;
        }
        for s in [&mut self.pull, &mut self.spin, &mut self.up]
            .into_iter()
            .chain(&mut self.at)
        {
            *s = Spring::at(s.target);
        }
        self.top = None;
        let to = match self.phase {
            Phase::Swoop { card, .. } => card,
            Phase::Closing => self.in_front(self.spin.x),
            _ => return Some(Out::Moved),
        };
        Some(if to == 0 { Out::Today } else { Out::Page(to) })
    }

    /// Whether it moves by itself (the caller keeps drawing).
    #[must_use]
    pub fn moving(&self) -> bool {
        matches!(self.phase, Phase::Swoop { .. } | Phase::Closing)
            // (a still press may be a card about to be lifted)
            || self.press.is_some_and(|p| !p.moved)
            || self.centre.is_some()
            || self.at_a_side()
            || !self.up.resting()
            || self.at.iter().any(|s| !s.resting())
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
        if self.centre.is_some_and(|t| now.wrapping_sub(t) >= HOLD_MS) {
            self.centre = None;
            return self.edit(now);
        }
        if let Some(p) = self.press
            && !p.moved
            && now.wrapping_sub(p.t0) >= HOLD_MS
        {
            let cam = self.view(now).cam();
            let under = card_at(
                &cam,
                self.spin.x,
                &self.view(now).places,
                f32::from(p.x0),
                f32::from(p.y0),
            );
            return match under {
                Some(c) => self.pick_up(c, Some(p.x0)),
                None => Out::Still,
            };
        }
        if self.led() || self.press.is_some() {
            return Out::Still;
        }
        let was = (self.pull, self.spin, self.up, self.at);
        self.pull.step(dt);
        if self.held.is_none_or(|h| h.pen.is_none()) {
            self.spin.step(dt);
        }
        self.up.step(dt);
        for s in &mut self.at {
            if *s != Spring::at(s.target) {
                s.step(dt);
            }
        }
        self.carry(dt, now);
        if self.held.is_none() && self.up == Spring::at(0.0) {
            self.top = None;
        }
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
                return match self.in_front(self.spin.target) {
                    0 => Out::Today,
                    n => Out::Page(n),
                };
            }
            _ => {}
        }
        if (self.pull, self.spin, self.up, self.at) == was {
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
        if let Some(h) = self.held.as_mut() {
            // A card lifted by a key, taken by the stylus from here.
            let off = self.at[h.card].x - self.spin.x;
            self.spin = Spring::at(self.spin.x);
            h.pen = Some(Grip {
                x0: x,
                x,
                off,
                carried: false,
            });
            self.last = now;
            return Out::Moved;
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
            t0: now,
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
        if let Some(g) = self.held.as_mut().and_then(|h| h.pen.as_mut()) {
            g.x = x;
            g.carried |= i32::from(x).abs_diff(i32::from(g.x0)) >= TAP_PX as u32;
            if !g.carried {
                return Out::Still;
            }
            // (the ring's own turn near a side is the clock's)
            self.carry(0, now);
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
        if let Some(mut h) = self.held
            && let Some(g) = h.pen.take()
        {
            self.held = Some(h);
            if g.carried {
                return self.put_down(false);
            }
            // A tap with a card held: on itself it lands, on another it
            // goes to that one's place and stays up.
            let v = self.view(now);
            let (x, y) = (f32::from(x), f32::from(y));
            return match card_at(&v.cam(), v.spin, &v.places, x, y) {
                Some(c) if c == h.card => self.put_down(false),
                Some(c) => {
                    let to = h.place + self.steps(h.place, self.place_of(c));
                    self.hand_on(h, to)
                }
                None => {
                    self.spin.target = h.place as f32;
                    Out::Moved
                }
            };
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
            // it slows, at any nearness (the ruling, "A"), or at the
            // level view or the overview if it gets there first.
            let v = self.flick_y.speed(now) / tall_per_pull(self.pull.x);
            self.pull.v = v;
            self.pull.target = (self.pull.x + v * PROJECT_S).clamp(0.0, 1.0);
            return Out::Moved;
        }
        let places = self.view(now).places;
        match card_at(&cam, self.spin.x, &places, f32::from(x), f32::from(y)) {
            Some(c) if c == self.in_front(self.spin.x) => self.swoop(c, now),
            Some(c) => {
                self.turn_to(c);
                Out::Moved
            }
            None => Out::Still,
        }
    }

    /// The steps from `here` to place `to`, the short way round.
    fn steps(&self, here: i32, to: usize) -> i32 {
        let n = PAGES as i32;
        let d = (to as i32 - here).rem_euclid(n);
        if d > n / 2 { d - n } else { d }
    }

    /// The ring's target moved to card `c` the shortest way round.
    fn turn_to(&mut self, c: usize) {
        let here = round(self.spin.target);
        self.spin.target = here + self.steps(here as i32, self.place_of(c)) as f32;
    }

    /// The held card sent on to place `to`, the ring turning with it.
    fn hand_on(&mut self, mut h: Held, to: i32) -> Out {
        self.pass(&mut h, to);
        self.at[h.card].target = to as f32;
        self.spin.target = to as f32;
        self.held = Some(h);
        Out::Moved
    }

    /// A key: Left and Right move the glow a card, Up and Down bring the
    /// ring nearer and send it further (a quarter of the way at a time,
    /// R577), Enter swoops into the card in the glow, Home swoops back into
    /// Today. With a card held, Left and Right send it on a place, Enter
    /// puts it down and Home puts it back. `None` for a key it doesn't take.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn key(&mut self, k: crate::Key, now: u32) -> Option<Out> {
        // (a turn under way goes on to the next card)
        if self.turns && matches!(k, crate::Key::Left | crate::Key::Right) {
            self.spin.target =
                round(self.spin.target) + if k == crate::Key::Right { 1.0 } else { -1.0 };
            return Some(Out::Moved);
        }
        if self.phase != Phase::Open || self.press.is_some() {
            return Some(Out::Still);
        }
        self.last = now;
        if let Some(h) = self.held {
            // (carried by the stylus: the D-pad waits)
            if h.pen.is_some() {
                return Some(Out::Still);
            }
            return match k {
                crate::Key::Left => Some(self.hand_on(h, h.place - 1)),
                crate::Key::Right => Some(self.hand_on(h, h.place + 1)),
                crate::Key::Up | crate::Key::Down => Some(Out::Still),
                crate::Key::Enter => Some(self.put_down(false)),
                crate::Key::Home => Some(self.cancel()),
                _ => None,
            };
        }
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
            crate::Key::Enter => Some(self.swoop(self.in_front(self.spin.target), now)),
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

/// Place `card` as a turn of the ring the short way from Today (7: -1).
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
        let mut c = Carousel::lift(x0, dx.signum() * START_PX, SHIPPED, 0);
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
        let mut c = Carousel::lift(400, -START_PX, SHIPPED, 0);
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
        let mut c = Carousel::by_key(true, SHIPPED, 0);
        assert!(c.moving());
        run(&mut c, 0, 600);
        let v = c.view(600);
        assert_eq!((v.pull, v.focus), (1.0, 1));
        let mut c = Carousel::by_key(false, SHIPPED, 0);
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
        // R577, the user.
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
        // The ruling (2026-12-07): A, the ring rests where it is let go.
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
        let (q, _, _) = rp_ring::motion::card(&cam, c.view(t).spin, &c.view(t).places, 2).unwrap();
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

    /// Every card in one place, every place one card, and at rest each
    /// where the order says.
    fn whole(c: &Carousel) {
        let mut o = c.order;
        o.sort_unstable();
        assert_eq!(o, SHIPPED, "{:?}", c.order);
        for (p, &card) in c.order.iter().enumerate() {
            let at = c.at[usize::from(card)];
            // The card on the stylus: no further from the place it would
            // land in than the line it changes over at.
            if let Some(h) = c
                .held
                .filter(|h| h.pen.is_some() && h.card == usize::from(card))
            {
                assert_eq!(h.place.rem_euclid(8) as usize, p);
                assert!((at.x - h.place as f32).abs() < OVER, "{at:?} {}", h.place);
                continue;
            }
            assert_eq!(
                (at.target as i32).rem_euclid(8) as usize,
                p,
                "{:?} {at:?}",
                c.order
            );
        }
    }

    #[test]
    fn edit_and_the_d_pad_move_a_card_and_done_keeps_its_order() {
        let (mut c, t) = open(true);
        // Games (card 1) lifted, two places on, put down.
        assert_eq!(c.edit(t), Out::Moved);
        assert!(c.holding());
        c.key(crate::Key::Right, t);
        c.key(crate::Key::Right, t + 40);
        whole(&c);
        let (t, _) = run(&mut c, t + 40, t + 700);
        let v = c.view(t);
        assert_eq!(v.focus, 1, "the held card keeps the glow");
        assert_eq!(v.places.up, Some((1, 1.0)));
        assert_eq!(c.rearranged(), None, "nothing kept until it is put down");
        assert_eq!(c.key(crate::Key::Enter, t), Some(Out::Moved));
        assert!(!c.holding());
        assert_eq!(c.rearranged(), Some([0, 2, 3, 1, 4, 5, 6, 7]));
        assert_eq!(c.rearranged(), None, "told once");
        let (t, _) = run(&mut c, t, t + 700);
        assert_eq!(c.view(t).places.up, None);
        assert!(!c.moving());
        whole(&c);
        // Enter now opens the card itself, by its own number.
        c.key(crate::Key::Enter, t);
        let (_, o) = run(&mut c, t, t + 1000);
        assert_eq!(o, Out::Page(1));
    }

    #[test]
    fn cancel_puts_every_card_back_whichever_way_it_went_round() {
        for k in [crate::Key::Left, crate::Key::Right] {
            for steps in [1, 3, 8, 11] {
                let (mut c, t) = open(false);
                c.edit(t);
                for _ in 0..steps {
                    c.key(k, t);
                }
                whole(&c);
                assert_eq!(c.key(crate::Key::Home, t), Some(Out::Moved));
                assert_eq!(c.order, SHIPPED, "{k:?} {steps}");
                assert_eq!(c.rearranged(), None);
                let (t, o) = run(&mut c, t, t + 900);
                assert_eq!(o, Out::Still, "Cancel never leaves the ring");
                assert!(!c.moving());
                assert_eq!(c.view(t).focus, 7);
                whole(&c);
            }
        }
    }

    #[test]
    fn a_card_all_the_way_round_is_the_same_ring() {
        let (mut c, t) = open(true);
        c.edit(t);
        // Past the seven others: the same ring, seen from Today.
        for _ in 0..7 {
            c.key(crate::Key::Right, t);
        }
        whole(&c);
        c.key(crate::Key::Enter, t);
        assert_eq!(c.rearranged(), Some(SHIPPED));
    }

    #[test]
    fn today_itself_moves_and_the_order_still_begins_with_it() {
        let mut c = Carousel::open_at(0, SHIPPED, 0);
        let (t, _) = run(&mut c, 0, 700);
        c.edit(t);
        c.key(crate::Key::Right, t);
        c.key(crate::Key::Enter, t);
        // Games, Today, Applications...: from Today, Applications first and
        // Games last.
        assert_eq!(c.rearranged(), Some([0, 2, 3, 4, 5, 6, 7, 1]));
    }

    /// A card's middle on the screen.
    fn middle(c: &Carousel, t: u32, card: usize) -> (u16, u16) {
        let v = c.view(t);
        let (q, _, _) = rp_ring::motion::card(&v.cam(), v.spin, &v.places, card).unwrap();
        let m = |f: fn(&(f32, f32)) -> f32| q.iter().map(f).sum::<f32>() / 4.0;
        (m(|p| p.0) as u16, m(|p| p.1) as u16)
    }

    #[test]
    fn a_still_press_lifts_the_card_under_it_and_a_drag_carries_it() {
        let (mut c, t) = open(true);
        let (x, y) = middle(&c, t, 1);
        c.pen_down(x, y, t);
        let (t, _) = run(&mut c, t, t + HOLD_MS - 20);
        assert!(!c.holding(), "not before half a second");
        let (mut t, _) = run(&mut c, t, t + 60);
        assert!(c.holding());
        // To the right, short of the side: past the card beside it.
        let ppp = px_per_page(&c.view(t).cam());
        for k in 1..=30 {
            t += 16;
            c.pen_move(x + (0.8 * ppp * k as f32 / 30.0) as u16, y, t);
            c.tick(t);
            whole(&c);
        }
        assert_eq!(c.order, [0, 2, 1, 3, 4, 5, 6, 7]);
        // Under the stylus all the while.
        let at = middle(&c, t, 1).0;
        assert!(at > x + 40, "{x} -> {at}");
        c.pen_up(x + (0.8 * ppp) as u16, y, t);
        assert_eq!(c.rearranged(), Some([0, 2, 1, 3, 4, 5, 6, 7]));
        let (t, _) = run(&mut c, t, t + 800);
        assert!(!c.moving());
        assert_eq!(c.view(t).focus, 1, "it lands in front");
    }

    #[test]
    fn at_a_side_the_ring_turns_under_the_held_card() {
        let (mut c, t) = open(true);
        let (x, y) = middle(&c, t, 1);
        c.pen_down(x, y, t);
        let (mut t, _) = run(&mut c, t, t + HOLD_MS + 40);
        c.pen_move(470, y, t);
        let from = c.view(t).spin;
        for _ in 0..60 {
            t += 16;
            assert!(c.moving());
            c.tick(t);
            whole(&c);
        }
        assert!(c.view(t).spin > from + 2.0, "{from} -> {}", c.view(t).spin);
        c.pen_up(470, y, t);
        let o = c.rearranged().expect("moved on");
        assert_ne!(o, SHIPPED);
        run(&mut c, t, t + 900);
        assert!(!c.moving());
        whole(&c);
    }

    #[test]
    fn a_stylus_resting_between_two_places_changes_them_over_once() {
        let (mut c, t) = open(true);
        let (x, y) = middle(&c, t, 1);
        c.pen_down(x, y, t);
        let (mut t, _) = run(&mut c, t, t + HOLD_MS + 40);
        let ppp = px_per_page(&c.view(t).cam());
        let mut changes = 0;
        let mut was = c.order;
        for k in 0..200 {
            t += 16;
            let jitter = if k % 2 == 0 { 3.0 } else { -3.0 };
            c.pen_move((f32::from(x) + 0.6 * ppp + jitter) as u16, y, t);
            c.tick(t);
            changes += usize::from(c.order != was);
            was = c.order;
        }
        assert_eq!(changes, 1, "no flicker on the line");
    }

    #[test]
    fn the_centre_opens_on_the_lift_and_held_lifts_the_card() {
        let (mut c, t) = open(true);
        assert_eq!(c.centre(true, t), Out::Still);
        assert!(c.moving(), "its half second is counted");
        let (t, _) = run(&mut c, t, t + 200);
        assert_eq!(c.centre(false, t), Out::Moved);
        let (_, o) = run(&mut c, t, t + 1000);
        assert_eq!(o, Out::Page(1), "a press opens it");

        let (mut c, t) = open(true);
        c.centre(true, t);
        let (t, _) = run(&mut c, t, t + HOLD_MS + 40);
        assert!(c.holding());
        assert_eq!(c.centre(false, t), Out::Still, "letting go isn't a press");
        assert!(c.holding());
        c.key(crate::Key::Left, t);
        // The next press puts it down, and its lift does nothing more.
        assert_eq!(c.centre(true, t), Out::Moved);
        assert_eq!(c.centre(false, t + 80), Out::Still);
        assert!(!c.holding());
        assert_eq!(c.rearranged(), Some([0, 2, 3, 4, 5, 6, 7, 1]));
    }

    #[test]
    fn a_drag_before_the_half_second_turns_the_ring_as_ever() {
        let (mut c, mut t) = open(true);
        c.pen_down(300, 400, t);
        for k in 1..=60u16 {
            t += 16;
            c.pen_move(300 - k, 400, t);
            c.tick(t);
        }
        assert!(!c.holding(), "a drag that began in time is never a lift");
        assert!(c.view(t).spin > 1.0);
    }

    #[test]
    fn a_kept_order_opens_on_its_own_cards() {
        let order = [0, 3, 1, 2, 4, 5, 7, 6];
        let mut c = Carousel::open_at(3, order, 0);
        run(&mut c, 0, 700);
        assert_eq!(c.view(700).focus, 3);
        c.key(crate::Key::Right, 700);
        assert_eq!(c.view(700).focus, 1);
        let c = Carousel::by_key(false, order, 0);
        assert_eq!(c.view(0).focus, 6, "the last card, back from Today");
        whole(&c);
    }
}
