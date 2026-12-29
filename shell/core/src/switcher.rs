//! The task switcher (R479; docs/design/multitasking.md, "The task
//! switcher"): the open apps as a stack of cards, the last left in front,
//! the older ones fanned behind it. This is its order, its motion and its
//! input; the shell owns the apps and the image draws the cards.
//!
//! Rule 0: Windows Mobile hid its running programs in Settings > Memory,
//! names only; Vista's Flip 3D redrew every live window; Android and iOS
//! decode a stored picture a task as the switcher opens. Ours moves
//! pictures the 2700G already took as each app was left, so nothing is
//! woken or decoded, on the carousel's one spring (`rp_ring::motion`): the
//! front card follows the stylus pixel for pixel, down and up to go through
//! the stack and to either side to close (the directions, 2026-12-26,
//! R1197), and the D-pad and the softkeys do all of it too.

use rp_ring::motion::{Flick, PROJECT_S, Spring, round};

use crate::{
    Action, Input, Key, ORB, Rect, SOFT_LEFT, SOFT_RIGHT, SOFTKEYS_TOP, Screen, Shell, W,
    warm::WARM,
};

/// The front card: its width, its picture's (the window's 480 x 564)
/// height at that width, its top.
pub const FRONT: (f32, f32, f32) = (320.0, 376.0, 136.0);
/// The window a card opens into.
const FULL: (f32, f32, f32) = (480.0, 564.0, 36.0);
/// Each card behind is this much narrower and this much higher.
const STEP: (f32, f32) = (30.0, 28.0);
/// Cards seen behind the front one; the next fades out.
const BEHIND: f32 = 3.0;
/// Each card behind is this much darker.
const SHADE: f32 = 0.16;
/// A card gone through leaves downward over this travel (its top at the
/// bottom bar's), a pixel of it for a pixel of the stylus.
const TRAVEL: f32 = FULL.2 + FULL.1 - FRONT.2;
/// How far a flick through the stack runs on, in seconds of its speed.
/// Twice the ring's ([`PROJECT_S`]): a card's travel here is most of the
/// screen, and with the ring's a hard flick of 3,000 px/s passed one card
/// of up to eight.
const RUN_S: f32 = 0.25;
/// A press that moves less than this is a tap (R841: the one measured
/// value, [`rp_app::scroll::DRAG_PX`]).
const TAP_PX: i32 = rp_app::scroll::DRAG_PX as i32;
/// The cards go with the stylus from here; a stroke lifted before
/// [`TAP_PX`] is a swipe only if it was still on its way
/// ([`MOVING`]). Of the 277 recorded taps one gets past both; of the
/// recorded swipes cut short at 14 to 26 px, nearly all.
const START_PX: i32 = 14;
/// A movement waits for a frame that comes later than this (ms), longest
/// this long: on the X51v each opening had one 60 to 93 ms late among
/// frames 20 ms apart, and the cards, moved by the clock alone, leapt over
/// what it should have shown.
const LATE_MS: u32 = 34;
const HELD_MS: u32 = 250;
/// Still on its way as it lifted: this fast the way it had gone, px/s.
const MOVING: f32 = 100.0;
/// The stylus back on the glass this soon after it left never left: the
/// panel lost it. The recorded strokes broken in two came back after 3 to
/// 84 ms, the quickest second tap after 95.
use crate::strokes::JOIN_MS;
/// Dragged this far aside (its flick projected), a card let go closes.
const CLOSE_PX: f32 = 120.0;
/// A card this far aside is off the screen.
const GONE_PX: f32 = (FULL.0 + FRONT.0) / 2.0;
/// The bar's stroke from the app filling its window to its card in the
/// stack: the way its foot goes, a pixel for a pixel of the stylus.
const LIFT_PX: f32 = FULL.2 + FULL.1 - (FRONT.2 + FRONT.1);
/// A stroke up from the bar always opens the open apps, at any speed; a
/// second one goes to Today (R1245). The front card leaves at least this
/// fast, rows a second, however slow that stroke was.
const FLICK: f32 = 1_000.0;
/// The front card's glow comes this long after a stroke from the bar let it
/// go, whole at the second (the mock-up's: none while the stylus lifts it).
const SHINE_MS: (u32, u32) = (167, 300);
/// How far past the stack's ends a drag pulls: this share of the stylus.
const PAST: f32 = 0.3;

/// The most apps it can show (a number each).
pub const APPS: usize = WARM;

/// The apps in the order they were last used, the newest first.
#[derive(Clone, Copy, Debug)]
pub struct Recent {
    list: [u8; WARM],
    n: usize,
}

impl Default for Recent {
    fn default() -> Self {
        Self::new()
    }
}

impl Recent {
    /// None used yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            list: [0; WARM],
            n: 0,
        }
    }

    /// App `n` was opened: it is the newest.
    pub fn used(&mut self, n: u8) {
        if usize::from(n) >= WARM {
            return;
        }
        self.forget(n);
        self.list.copy_within(0..self.n, 1);
        self.list[0] = n;
        self.n += 1;
    }

    /// App `n` is no longer kept.
    pub fn forget(&mut self, n: u8) {
        if let Some(k) = self.apps().iter().position(|&a| a == n) {
            self.list.copy_within(k + 1..self.n, k);
            self.n -= 1;
        }
    }

    /// Them, the newest first.
    #[must_use]
    pub fn apps(&self) -> &[u8] {
        &self.list[..self.n]
    }
}

/// What the shell does after the switcher moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// Nothing changed.
    Still,
    /// It moved: draw a frame.
    Moved,
    /// Open this app where it was.
    Open(u8),
    /// This app's card has gone: let it go.
    Close(u8),
    /// Back to what was shown before.
    Leave,
    /// To Today, a flick up from the bar.
    Today,
}

/// A quad of the glow's ring ([`Card::rim`]).
pub type Piece = ([(i32, i32); 4], (f32, f32, f32, f32));

/// A card to draw, the hindmost first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    /// The app.
    pub app: u8,
    /// Its left, top, width and height.
    pub rect: (f32, f32, f32, f32),
    /// How solid it is, 0 to 1.
    pub alpha: f32,
    /// In the glow: the one Enter opens.
    pub focus: bool,
    /// How lit it is, 0 to 1: the further behind, the darker.
    pub lit: f32,
}

impl Card {
    /// Its corners, or those of a quad `grow` times its size round it, from
    /// the top left round to the bottom left, in `sub`ths of a pixel with
    /// row `top` as 0.
    #[must_use]
    pub fn corners(&self, grow: f32, sub: i32, top: f32) -> [(i32, i32); 4] {
        let (x, y, w, h) = self.rect;
        let (dx, dy) = (w * (grow - 1.0) / 2.0, h * (grow - 1.0) / 2.0);
        let at = |v: f32| (v.clamp(-4096.0, 4096.0) * sub as f32) as i32;
        let (l, r) = (at(x - dx), at(x + w + dx));
        let (t, b) = (at(y - dy - top), at(y + h + dy - top));
        [(l, t), (r, t), (r, b), (l, b)]
    }

    /// The ring round it that the glow's picture shows in, that picture
    /// spread over `grow` times its size: four quads meeting its edges
    /// exactly, each with its corners (as [`Self::corners`]) and its part
    /// of the picture (left, top, right, bottom, of 1). The middle is clear
    /// and lies under the card, yet the 3D core draws a see-through quad in
    /// full: 120,320 of the glow's 173,261 pixels for nothing, each frame.
    #[must_use]
    pub fn rim(&self, grow: f32, sub: i32, top: f32) -> [Piece; 4] {
        let out = self.corners(grow, sub, top);
        let own = self.corners(1.0, sub, top);
        let xs = [out[0].0, own[0].0, own[2].0, out[2].0];
        let ys = [out[0].1, own[0].1, own[2].1, out[2].1];
        let e = (1.0 - 1.0 / grow) / 2.0;
        let part = [0.0, e, 1.0 - e, 1.0];
        [(0, 0, 3, 1), (0, 1, 1, 2), (2, 1, 3, 2), (0, 2, 3, 3)].map(|(l, t, r, b)| {
            (
                [
                    (xs[l], ys[t]),
                    (xs[r], ys[t]),
                    (xs[r], ys[b]),
                    (xs[l], ys[b]),
                ],
                (part[l], part[t], part[r], part[b]),
            )
        })
    }

    /// How much of its height shows, from its top, 0 to 1, with the cards
    /// `over` it. The hindmost fades as the stack goes by, and the 3D core
    /// draws a see-through picture in full under whatever hides it (only
    /// solid ones are dropped, docs/hw/2700g.md): 15 of the 31 ms a frame
    /// of the drag took on the X51v (today-0137), for a strip 28 rows high.
    #[must_use]
    pub fn shows(&self, over: impl Iterator<Item = Self>) -> f32 {
        let (x, y, w, h) = self.rect;
        let mut end = y + h;
        for c in over {
            let (cx, cy, cw, ch) = c.rect;
            if c.tint() >> 24 == 0xFF && cx <= x && cx + cw >= x + w && cy + ch >= end {
                // (a row more: the card over it may start inside one)
                end = end.min(cy + 1.0);
            }
        }
        within((end - y) / h, 1.0)
    }

    /// Its tint, `0xAARRGGBB`: its light and how solid it is.
    #[must_use]
    pub fn tint(&self) -> u32 {
        let of = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u32;
        let g = of(self.lit);
        of(self.alpha) << 24 | g << 16 | g << 8 | g
    }
}

/// What a stroke is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Not moved yet: a tap if it lifts here.
    Tap,
    /// Going through the stack.
    Through,
    /// Taking the front card aside.
    Aside,
    /// The stroke up from the bar that opened it. `card`: the app's window
    /// shrinks into its card with the stylus (else the stack comes forward by
    /// itself); `home`: it began anywhere but on Today; `again`: the stack was
    /// up already, so it goes on to Today.
    Lift { card: bool, home: bool, again: bool },
}

#[derive(Clone, Copy, Debug)]
struct Press {
    x0: u16,
    y0: u16,
    spin0: f32,
    side0: f32,
    way: Way,
    /// The card in front as it began.
    target0: f32,
    /// When it began.
    t0: u32,
    /// It has gone [`TAP_PX`]: a swipe, its way chosen.
    set: bool,
    /// How many times the panel lost it.
    breaks: u16,
}

/// A stroke in the stack as it lifted, for the log.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    dx: i32,
    dy: i32,
    ms: u32,
    v: i32,
    breaks: u16,
    what: &'static str,
}

/// `v` held between 0 and `end`. Not `f32::clamp`: with an end it can't know
/// it keeps a panic that prints both, and that brought ~20 KB of decimal
/// printing into the image (R479).
fn within(v: f32, end: f32) -> f32 {
    v.min(end).max(0.0)
}

/// How far what a stroke moves has come when the stylus has gone `d` and it
/// moves from `start` on: nothing there, all of `d` from three times as far,
/// so no card leaps to the stylus as it takes hold (they went 14 rows, one
/// aside 28 pixels, in one frame).
fn eased(d: i32, start: i32) -> f32 {
    let far = d.abs();
    let come = if far >= 3 * start {
        far as f32
    } else {
        (far - start).max(0) as f32 * 1.5
    };
    if d < 0 { -come } else { come }
}

/// The switcher's state.
#[derive(Clone, Copy, Debug)]
pub struct Switcher {
    apps: Recent,
    /// The card in front, as a place in the stack.
    spin: Spring,
    /// 0 the front card fills the window, 1 the stack.
    pull: Spring,
    /// How far aside the front card is, pixels, right of its place.
    side: Spring,
    /// The room a closed card left: the cards from this place on stand
    /// this many places further back, coming forward.
    gap: (usize, Spring),
    press: Option<Press>,
    /// The stroke that lifted last and when, till it can't come back
    /// ([`JOIN_MS`]).
    broke: Option<(Press, u32)>,
    /// When the stylus's sample was taken, if it was said.
    pub(crate) pen_ms: Option<u32>,
    /// Beside the cards was tapped, then: it goes once that can't have been
    /// a part of a stroke.
    leaving: Option<u32>,
    /// The last stroke, for the log.
    stroke: Option<Stroke>,
    /// Across and along (the bar's stroke: along).
    flick_x: Flick,
    flick: Flick,
    closing: bool,
    opening: bool,
    /// How fast the front card flies off for Today, rows a second.
    thrown: u32,
    /// How long since the stroke from the bar let the card go, ms: its glow
    /// comes then ([`SHINE_MS`]).
    since_lift: u32,
    /// The bar's stroke: when and at which row it began, and whether from an
    /// app or a screen of the shell's (not Today).
    began: (u32, u16, bool),
    /// The bar's stroke as it lifted: its speed up (rows a second) and how
    /// far the app had shrunk (hundredths), for the log.
    lifted: Option<Lifted>,
    last: u32,
    /// When it moved first since a frame of it was last drawn.
    unseen: Option<u32>,
}

impl Switcher {
    /// Up over the apps `apps` (the newest first). `from_app`: the newest
    /// is on the screen now and shrinks into its card; else the stack comes
    /// forward. `None` with no app open.
    #[must_use]
    pub fn open(apps: Recent, from_app: bool, now: u32) -> Option<Self> {
        if apps.n == 0 {
            return None;
        }
        let going = |x, target| Spring { x, v: 0.0, target };
        Some(Self {
            apps,
            spin: Spring::at(0.0),
            pull: going(if from_app { 0.0 } else { 1.0 }, 1.0),
            side: Spring::at(0.0),
            gap: (0, going(if from_app { 0.0 } else { 1.0 }, 0.0)),
            press: None,
            broke: None,
            pen_ms: None,
            leaving: None,
            stroke: None,
            flick_x: Flick::default(),
            flick: Flick::default(),
            closing: false,
            opening: false,
            thrown: 0,
            since_lift: SHINE_MS.1,
            began: (0, 0, false),
            lifted: None,
            last: now,
            unseen: None,
        })
    }

    /// The stylus that opened it still holds it: a stroke up the bar from
    /// `from` (when, its row), at row `y` now. Where it has come to is where
    /// the card starts, so nothing jumps to the stylus.
    pub(crate) fn lift(&mut self, from: (u32, u16), y: u16, card: bool, home: bool, now: u32) {
        if card {
            self.since_lift = 0;
        }
        self.press = Some(Press {
            x0: 0,
            y0: y,
            spin0: 0.0,
            side0: 0.0,
            way: Way::Lift {
                card,
                home,
                again: false,
            },
            target0: 0.0,
            t0: from.0,
            set: true,
            breaks: 0,
        });
        self.began = (from.0, from.1, home);
        // (a stroke too quick for a move between has its speed all the same)
        self.flick.clear();
        self.flick.add(from.0, f32::from(from.1));
        self.flick.add(now, f32::from(y));
    }

    /// A second stroke up the bar, from `from` (when, its row), at row `y`
    /// now: the front card rises a little with the stylus.
    pub(crate) fn again(&mut self, from: (u32, u16), y: u16, now: u32) {
        if let Some(p) = self.press.take() {
            // (what the press had scrubbed so far)
            (self.spin.x, self.spin.target) = (p.spin0, p.target0);
        }
        self.lift(from, y, true, true, now);
        if let Some(p) = self.press.as_mut() {
            p.way = Way::Lift {
                card: true,
                home: true,
                again: true,
            };
        }
    }

    /// Whether the stylus holds the app's window as it shrinks.
    fn lifting(&self) -> bool {
        self.press
            .is_some_and(|p| matches!(p.way, Way::Lift { card: true, .. }))
    }

    /// The apps it shows, the newest first.
    #[must_use]
    pub fn apps(&self) -> &[u8] {
        self.apps.apps()
    }

    /// The place in front once it rests.
    fn front(&self) -> usize {
        (self.spin.target.max(0.0) as usize).min(self.apps.n.saturating_sub(1))
    }

    /// How far the front card is from filling the window, 0, to its place
    /// in the stack, 1.
    pub(crate) fn pulled(&self) -> f32 {
        within(self.pull.x, 1.0)
    }

    /// The app of the card in front: the one a tap opens.
    pub(crate) fn front_app(&self) -> Option<u8> {
        self.apps().get(self.front()).copied()
    }

    /// Whether it ends by itself now: a card flying off or opening.
    fn busy(&self) -> bool {
        self.closing || self.opening
    }

    /// Whether it moves by itself (the caller keeps drawing).
    #[must_use]
    pub fn moving(&self) -> bool {
        self.busy()
            || self.leaving.is_some()
            || !self.lifting() && self.since_lift < SHINE_MS.1
            || !((self.pull.resting() || self.lifting()) && self.gap.1.resting())
            || (!self.holds(Way::Through) && !self.spin.resting())
            || (!self.holds(Way::Aside) && !self.side.resting())
    }

    /// Whether the stylus holds what a stroke going `way` moves: a press
    /// not moved yet holds all of it.
    fn holds(&self, way: Way) -> bool {
        self.press
            .is_some_and(|p| p.way == way || p.way == Way::Tap)
    }

    /// How bright the front card's glow is, 0 to 1: full while the card is
    /// in its place or goes aside, fading as the stack moves off it, so it
    /// never pops on or off.
    #[must_use]
    pub fn glow(&self) -> f32 {
        const FADE: f32 = 5.0;
        let off = (self.spin.x - self.front() as f32).abs().max(self.gap.1.x);
        let from = self.since_lift.saturating_sub(SHINE_MS.0) as f32;
        within(
            (1.0 - off * FADE)
                .min(1.0 - (1.0 - self.pull.x) * FADE)
                .min(from / (SHINE_MS.1 - SHINE_MS.0) as f32),
            1.0,
        )
    }

    /// Card `k` as it is now; `None` when none of it shows.
    #[must_use]
    pub fn card(&self, k: usize) -> Option<Card> {
        let app = *self.apps().get(k)?;
        let back = if k >= self.gap.0 { self.gap.1.x } else { 0.0 };
        let d = k as f32 - self.spin.x + back;
        if d <= -1.0 || d >= BEHIND + 1.0 {
            return None;
        }
        let focus = k == self.front();
        let b = d.max(0.0);
        let w = FRONT.0 - STEP.0 * b;
        let (mut w, mut h) = (w, w * FULL.1 / FULL.0);
        let mut top = FRONT.2 - STEP.1 * b + TRAVEL * (-d).max(0.0);
        let mut x = (FULL.0 - w) / 2.0;
        if focus {
            let p = self.pull.x.clamp(0.0, 1.0);
            let mix = |full: f32, card: f32| full + (card - full) * p;
            (w, h) = (mix(FULL.0, w), mix(FULL.1, h));
            (x, top) = (mix(0.0, x) + self.side.x, mix(FULL.2, top));
            // (pulled up past its place, or flying off)
            top -= (self.pull.x - 1.0).max(0.0) * LIFT_PX;
        }
        Some(Card {
            app,
            rect: (x, top, w, h),
            alpha: (BEHIND + 1.0 - d).clamp(0.0, 1.0),
            focus,
            lit: 1.0 - SHADE * b.min(BEHIND + 1.0),
        })
    }

    /// The cards to draw, the hindmost first.
    pub fn cards(&self) -> impl Iterator<Item = Card> + '_ {
        (0..self.apps.n).rev().filter_map(|k| self.card(k))
    }

    /// A frame of the cards as they are was drawn.
    pub fn drawn(&mut self) {
        self.unseen = None;
    }

    /// Time on to `now`.
    pub fn tick(&mut self, now: u32) -> Out {
        let dt = now.wrapping_sub(self.last);
        self.last = now;
        self.tick_at(now, dt)
    }

    /// `ms` on from the last step, whatever the clock says.
    fn tick_by(&mut self, ms: u32) -> Out {
        self.unseen = None;
        self.leaving = self.leaving.map(|t| t.wrapping_sub(ms));
        self.tick_at(self.last, ms)
    }

    fn tick_at(&mut self, now: u32, dt: u32) -> Out {
        if !self.moving() {
            self.unseen = None;
            return Out::Still;
        }
        // (nothing drawn for so long isn't a late frame: it goes on unseen)
        let unseen = now.wrapping_sub(*self.unseen.get_or_insert(now));
        let dt = if (LATE_MS..HELD_MS).contains(&unseen) {
            0
        } else {
            dt
        };
        if self.leaving.is_some_and(|t| now.wrapping_sub(t) >= JOIN_MS) {
            self.leaving = None;
            return Out::Leave;
        }
        if !self.lifting() {
            self.pull.step(dt);
            self.since_lift = (self.since_lift + dt).min(SHINE_MS.1);
        }
        self.gap.1.step(dt);
        if !self.holds(Way::Through) {
            self.spin.step(dt);
        }
        if !self.holds(Way::Aside) {
            self.side.step(dt);
        }
        if self.opening && self.pull.resting() {
            return Out::Open(self.apps()[self.front()]);
        }
        if self.closing && self.side.x.abs() >= GONE_PX {
            return self.gone();
        }
        Out::Moved
    }

    /// The front card has left the screen: the ones behind come forward.
    fn gone(&mut self) -> Out {
        let k = self.front();
        let app = self.apps()[k];
        self.apps.forget(app);
        self.closing = false;
        self.broke = None;
        self.side = Spring::at(0.0);
        if k == self.apps.n {
            // the hindmost closed: the one before comes back from below
            self.spin.target = k.saturating_sub(1) as f32;
        } else {
            let left = if self.gap.0 == k { self.gap.1.x } else { 0.0 };
            self.gap = (
                k,
                Spring {
                    x: left + 1.0,
                    v: self.gap.1.v,
                    target: 0.0,
                },
            );
        }
        Out::Close(app)
    }

    /// Closes the card in front (the right softkey).
    pub fn close(&mut self, now: u32) -> Out {
        if self.busy() || self.press.is_some() || self.apps.n == 0 {
            return Out::Still;
        }
        self.last = now;
        self.spin = Spring::at(self.spin.target);
        // (to the softkey's own side)
        self.fly(0.0, GONE_PX);
        Out::Moved
    }

    /// The front card on its way off the screen on `to`'s side, from `v`
    /// pixels a second.
    fn fly(&mut self, v: f32, to: f32) {
        self.closing = true;
        self.side.v = v;
        // past the edge, so it leaves at speed rather than easing to a stop
        self.side.target = if to < 0.0 { -GONE_PX } else { GONE_PX } * 1.5;
    }

    /// Opens the card in front.
    fn enter(&mut self, now: u32) -> Out {
        if self.apps.n == 0 {
            return Out::Leave;
        }
        self.last = now;
        self.opening = true;
        self.spin.v = 0.0;
        self.side.target = 0.0;
        self.pull.target = 0.0;
        Out::Moved
    }

    /// Opens app `n`'s card, wherever it stands; `false` if it has none or
    /// a card is on its way already.
    fn enter_app(&mut self, n: u8, now: u32) -> bool {
        let Some(k) = self.apps().iter().position(|&a| a == n) else {
            return false;
        };
        if self.busy() {
            return false;
        }
        self.spin.target = k as f32;
        let _ = self.enter(now);
        true
    }

    /// The pen went down at `(x, y)`: a moving stack is caught where it is.
    /// Back within [`JOIN_MS`], it is the stroke before going on.
    pub fn pen_down(&mut self, x: u16, y: u16, now: u32) -> Out {
        let at = self.pen_ms.unwrap_or(now);
        if self.joins(now) {
            return self.go_on(x, y, now);
        }
        self.broke = None;
        if self.busy() {
            return Out::Still;
        }
        self.spin = Spring {
            x: self.spin.x,
            v: 0.0,
            target: self.spin.target,
        };
        self.press = Some(Press {
            x0: x,
            y0: y,
            spin0: self.spin.x,
            side0: self.side.x,
            way: Way::Tap,
            target0: self.spin.target,
            t0: at,
            set: false,
            breaks: 0,
        });
        self.flick.clear();
        self.flick.add(at, f32::from(y));
        self.flick_x.clear();
        self.flick_x.add(at, f32::from(x));
        self.last = now;
        Out::Still
    }

    /// Whether a stylus that lands now is the last stroke's, lost by the
    /// panel for a moment.
    pub(crate) fn joins(&self, now: u32) -> bool {
        let at = self.pen_ms.unwrap_or(now);
        self.press.is_none()
            && self
                .broke
                .is_some_and(|(_, t)| at.wrapping_sub(t) < JOIN_MS)
    }

    /// The last stroke goes on at `(x, y)`: what its lift began (a card
    /// opening, flying off, the stack going) is taken back where it is.
    fn go_on(&mut self, x: u16, y: u16, now: u32) -> Out {
        let Some((mut p, _)) = self.broke.take() else {
            return Out::Still;
        };
        p.breaks = p.breaks.saturating_add(1);
        (self.opening, self.closing, self.leaving) = (false, false, None);
        self.pull.target = 1.0;
        self.side.target = 0.0;
        self.spin.v = 0.0;
        if p.way == Way::Tap {
            self.spin.target = p.target0;
        }
        self.press = Some(p);
        self.last = now;
        let _ = self.pen_move(x, y, now);
        Out::Moved
    }

    /// The pen moved to `(x, y)`.
    pub fn pen_move(&mut self, x: u16, y: u16, now: u32) -> Out {
        let at = self.pen_ms.unwrap_or(now);
        let Some(mut p) = self.press else {
            return Out::Still;
        };
        let (dx, dy) = (
            i32::from(x) - i32::from(p.x0),
            i32::from(y) - i32::from(p.y0),
        );
        if let Way::Lift { card, again, .. } = p.way {
            self.flick.add(at, f32::from(y));
            if !card {
                return Out::Still;
            }
            let up = (-dy).max(0) as f32 / LIFT_PX;
            if again {
                self.pull.x = 1.0 + up * PAST;
                return Out::Moved;
            }
            let in_place = up.min(1.0);
            self.pull.x = in_place + (up - in_place) * PAST;
            return Out::Moved;
        }
        self.flick.add(at, f32::from(y));
        self.flick_x.add(at, f32::from(x));
        if !p.set {
            let far = dx.abs().max(dy.abs());
            if p.way == Way::Tap && far < START_PX {
                return Out::Still;
            }
            // chosen once a stroke, and only half as far again across as
            // along closes: a slanted scrub lets no app go. Till then the
            // cards only go up and down with it
            p.set = far >= TAP_PX;
            let across = dx.abs() * 2 > dy.abs() * 3;
            p.way = match (across, p.set) {
                (false, _) => Way::Through,
                (true, true) => Way::Aside,
                (true, false) => Way::Tap,
            };
            if across {
                (self.spin.x, self.spin.target) = (p.spin0, p.target0);
            }
        }
        self.press = Some(p);
        if p.way == Way::Aside {
            self.side = Spring::at(p.side0 + eased(dx, TAP_PX));
        } else {
            let end = (self.apps.n - 1) as f32;
            let to = p.spin0 + eased(dy, START_PX) / TRAVEL;
            let held = within(to, end);
            self.spin.x = held + (to - held) * PAST;
            // the title and the glow go with the card come to
            if self.pull.resting() {
                self.spin.target = round(held);
            }
        }
        Out::Moved
    }

    /// The pen lifted at `(x, y)`.
    pub fn pen_up(&mut self, x: u16, y: u16, now: u32) -> Out {
        let _ = self.pen_move(x, y, now);
        let Some(mut p) = self.press.take() else {
            return Out::Still;
        };
        self.last = now;
        let at = self.pen_ms.unwrap_or(now);
        self.broke = Some((p, at));
        let (dx, dy) = (
            i32::from(x) - i32::from(p.x0),
            i32::from(y) - i32::from(p.y0),
        );
        let across = p.way == Way::Aside || p.way == Way::Tap && dx.abs() > dy.abs();
        let (v, gone) = if across {
            (self.flick_x.speed(at), dx)
        } else {
            (self.flick.speed(at), dy)
        };
        // still on its way: a swipe however short
        let on = gone.abs() >= START_PX && (if gone < 0 { -v } else { v }) >= MOVING;
        let way = match p.way {
            Way::Through if !p.set && !on => {
                (self.spin.target, p.way) = (p.target0, Way::Tap);
                Way::Tap
            }
            way => way,
        };
        let what = match way {
            Way::Lift { .. } => "",
            Way::Through => "through the cards",
            Way::Aside => "a card aside",
            Way::Tap if on => "nothing, a short one across",
            Way::Tap => "a tap",
        };
        self.stroke = (!what.is_empty()).then_some(Stroke {
            dx,
            dy,
            ms: at.wrapping_sub(p.t0),
            v: v as i32,
            breaks: p.breaks,
            what,
        });
        match way {
            Way::Lift { card, home, again } => {
                self.lifted = Some(Lifted {
                    v: -v as i32,
                    way: (self.pull.x * 100.0) as i32,
                    up: i32::from(self.began.1) - i32::from(y),
                    ms: at.wrapping_sub(self.began.0),
                    home,
                    again,
                });
                if again && v < MOVING {
                    let v = v.min(-FLICK);
                    // (the card goes on up as Today fades in, moved in the
                    // picture that fades: `rp_graphics`' fly.rs)
                    self.thrown = -v as u32;
                    // (and the bars with it: [`Shell::bars_after`])
                    self.pull.x = self.pulled();
                    self.pull.target = 1.25;
                    self.pull.v = -v / LIFT_PX * 0.4;
                    self.broke = None;
                    return Out::Today;
                } else if card
                    && !again
                    && v >= MOVING
                    && self.pull.x - v / LIFT_PX * PROJECT_S < 0.5
                {
                    // brought back down: into the app again
                    return self.enter(now);
                }
                Out::Moved
            }
            Way::Through => {
                let v = v / TRAVEL;
                self.spin.v = v;
                // it runs on and settles on a card, never past the ends
                let mut to = round(self.spin.x + v * RUN_S);
                // (one card at least for a stroke still on its way)
                if on && to == p.target0 {
                    to += if gone < 0 { -1.0 } else { 1.0 };
                }
                self.spin.target = within(to, (self.apps.n - 1) as f32);
                Out::Moved
            }
            Way::Aside => {
                let to = self.side.x + v * PROJECT_S;
                // (flicked back across its place, it stays)
                if to.abs() >= CLOSE_PX && to * self.side.x > 0.0 {
                    self.fly(v, to);
                } else {
                    self.side.v = v;
                    self.side.target = 0.0;
                }
                Out::Moved
            }
            Way::Tap if on => Out::Moved,
            Way::Tap => match self.at(f32::from(x), f32::from(y)) {
                Some(k) if k == self.front() => self.enter(now),
                Some(k) => {
                    self.spin.target = k as f32;
                    Out::Moved
                }
                None => {
                    self.leaving = Some(now);
                    Out::Moved
                }
            },
        }
    }

    /// The card shown at `(x, y)`, the foremost.
    fn at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.apps.n).find(|&k| {
            self.card(k).is_some_and(|c| {
                let (l, t, w, h) = c.rect;
                x >= l && x < l + w && y >= t && y < t + h
            })
        })
    }

    /// A key: Down goes to the next older card and Up back, as the stylus
    /// does; Enter opens the one in front, Home leaves. Left and Right do
    /// nothing: a wrong press closes no app. `None` for one it doesn't take.
    pub fn key(&mut self, k: Key, now: u32) -> Option<Out> {
        if self.busy() || self.press.is_some() {
            return Some(Out::Still);
        }
        let step = match k {
            Key::Down => 1.0,
            Key::Up => -1.0,
            Key::Left | Key::Right => return Some(Out::Still),
            Key::Enter => return Some(self.enter(now)),
            Key::Home => return Some(Out::Leave),
            _ => return None,
        };
        let to = within(
            self.spin.target + step,
            self.apps.n.saturating_sub(1) as f32,
        );
        if to == self.spin.target {
            return Some(Out::Still);
        }
        self.last = now;
        self.spin.target = to;
        Some(Out::Moved)
    }
}

/// The switcher while it is up: its stack, and what it was opened over.
#[derive(Clone, Copy, Debug)]
pub struct Up {
    stack: Switcher,
    /// The app it was opened from: leaving goes back into it.
    from: Option<u8>,
    /// The softkey a stroke went down on (Home for Back, Enter for Close).
    soft: Option<Key>,
    /// A stroke that began on the bottom bar (when, where), until its way
    /// is clear.
    bar: Option<(u32, u16, u16)>,
}

impl Up {
    /// Its front card's way out of the app `ms` further, nothing else.
    pub(crate) fn go_on(&mut self, ms: u32) {
        self.stack.pull.step(ms);
    }
}

/// A stroke that went down on the bottom bar: when and where, and whether
/// it has gone up out of it with no card to follow the stylus (Classic's
/// list opens as it lifts; with no app open it goes to Today).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bar {
    at: u32,
    x: u16,
    y: u16,
    up: bool,
}

/// The bar's stroke as it lifted, for the log: its speed up, how much of the
/// way it had come, how far and how long it went, and whether it may go to
/// Today (it began anywhere but there).
#[derive(Clone, Copy, Debug)]
struct Lifted {
    v: i32,
    way: i32,
    up: i32,
    ms: u32,
    home: bool,
    again: bool,
}

/// A stroke that began on the bottom bar or just over it, until it is taken
/// for the open apps': where and when it began, and what keeps it from them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Missed {
    x: u16,
    y: u16,
    at: u32,
    why: &'static str,
}

/// How far over the bar a stroke up may begin and still be logged as one
/// that may have been meant for it, rows.
const NEAR: u16 = 40;

impl Up {
    /// Whether it moves by itself.
    #[must_use]
    pub fn moving(&self) -> bool {
        self.stack.moving()
    }
}

impl Shell {
    /// The apps open now, the last used first: the one on the screen and
    /// every one kept warm. The ring's pages aren't apps.
    #[must_use]
    pub fn open_apps(&self) -> Recent {
        let mut open = Recent::new();
        let up = self.open_n.filter(|_| self.program_open()).map(|(n, _)| n);
        for &n in self.recent.apps().iter().rev() {
            if n != rp_app::system::PAGES && (up == Some(n) || self.is_warm(n)) {
                open.used(n);
            }
        }
        open
    }

    /// The task switcher up over whatever is shown; nothing with no app
    /// open. Under a desktop of its own the desktop shows its list.
    pub fn open_switcher(&mut self) -> Action {
        let apps = self.open_apps();
        let from = self
            .open_n
            .filter(|&(n, _)| self.screen == Screen::Program && apps.apps().first() == Some(&n))
            .map(|(n, _)| n);
        if self.has_desk() {
            if apps.apps().is_empty() {
                return Action::Nothing;
            }
            self.set_shade(false);
            self.set_pressed(None);
            if self.screen != Screen::Today {
                self.go_today();
            }
            self.end_opening();
            self.tell_running();
            return Action::Redraw;
        }
        let Some(stack) = Switcher::open(apps, from.is_some(), self.now) else {
            return Action::Nothing;
        };
        self.set_shade(false);
        self.set_pressed(None);
        if self.screen != Screen::Today {
            self.go_today();
        }
        // its own motion is the way out of the app: no window closing under
        // it (the carousel's lift, R571)
        self.end_opening();
        self.switch = Some(Up {
            stack,
            from,
            soft: None,
            bar: None,
        });
        self.dirty(Rect::new(0, 0, W, crate::H));
        Action::Redraw
    }

    /// The bottom bar's stroke up (R1197, the pick of 2026-12-26): the open
    /// apps, the one on the screen shrinking into its card with the stylus.
    /// The orb's drag stays the ring's, and what lies over the screen
    /// (menus, the pull-down, the volume, a notice, a film) has had its
    /// touch before this. `None`: not its.
    pub(crate) fn bar_stroke_input(&mut self, e: Input) -> Option<Action> {
        // (the keyboard's button held: its sizes are up over the bar, and the
        // slide to one of them is theirs, R1128)
        if self.kb_sizes.is_some() {
            self.bar_stroke = None;
            return None;
        }
        let desk = self.has_desk();
        match e {
            Input::PenDown { x, y } => {
                let free = y >= SOFTKEYS_TOP
                    && !self.menu_open
                    && !self.desk_start
                    && !(self.orb_shown() && ORB.contains_point(x, y));
                self.bar_stroke = free.then_some(Bar {
                    at: self.pen_ms.unwrap_or(self.now),
                    x,
                    y,
                    up: false,
                });
                None
            }
            Input::PenMove { x, y } => {
                let b = self.bar_stroke?;
                if b.up {
                    return (!desk).then_some(Action::Nothing);
                }
                let across = (i32::from(x) - i32::from(b.x)).abs();
                let up = i32::from(b.y) - i32::from(y);
                if across.max(up.abs()) < TAP_PX {
                    return None;
                }
                // its first clear direction, once
                self.bar_stroke = None;
                if up <= across {
                    if let Some(m) = self.bar_missed.as_mut() {
                        m.why = "it set off sideways";
                    }
                    return None;
                }
                let later = Some(Bar { up: true, ..b });
                if desk {
                    // (the desktop goes on seeing its stroke)
                    self.bar_missed = None;
                    self.bar_stroke = later;
                    return None;
                }
                let today = self.screen == Screen::Today;
                if self.open_apps().apps().is_empty() {
                    if today {
                        if let Some(m) = self.bar_missed.as_mut() {
                            m.why = "no app is open";
                        }
                        return None;
                    }
                    self.bar_missed = None;
                    self.set_pressed(None);
                    self.bar_stroke = later;
                    return Some(Action::Redraw);
                }
                self.today_stroke = None;
                self.bar_missed = None;
                let a = self.open_switcher();
                let now = self.pen_ms.unwrap_or(self.now);
                if let Some(u) = self.switch.as_mut() {
                    u.stack.lift((b.at, b.y), y, u.from.is_some(), !today, now);
                }
                Some(a)
            }
            Input::PenUp { x, y } => {
                self.bar_stroke?;
                // (no move reported between: the lift is the move)
                let a = self.bar_stroke_input(Input::PenMove { x, y });
                if self.switch.is_some() {
                    return self.switcher_input(e).or(a);
                }
                if desk {
                    return None;
                }
                if self.bar_stroke.take()?.up {
                    self.go_today();
                    return Some(Action::Redraw);
                }
                None
            }
            _ => None,
        }
    }

    /// The stylus lifted and a desktop of its own is up: its list, if the
    /// stroke went up from the bar.
    pub(crate) fn bar_stroke_lifted(&mut self) -> Action {
        match self.bar_stroke.take() {
            Some(b) if b.up && self.has_desk() => self.open_switcher(),
            _ => Action::Nothing,
        }
    }

    /// Home held on after the press that went to Today (or lifted the ring,
    /// which gives way): the stack of open apps comes forward over it. With
    /// no app open the ring stays.
    pub(crate) fn home_held(&mut self) -> Action {
        if !core::mem::take(&mut self.home_press) || self.open_apps().apps().is_empty() {
            return Action::Nothing;
        }
        self.close_carousel();
        self.open_switcher()
    }

    /// The stack was left by a flick for Today: how fast its front card goes
    /// up, rows a second (0: it has none that does). Today fades in over
    /// the stack's last picture.
    #[must_use]
    pub const fn flicked(&self) -> Option<u32> {
        self.flicked
    }

    /// [`Self::flicked`], once.
    pub const fn take_flicked(&mut self) -> Option<u32> {
        self.flicked.take()
    }

    /// Whether the picture kept of Today can be shown as it is: in the look
    /// of now, of Today and not a desktop's (whose glass it lacks). What it
    /// differs by is drawn over it after.
    #[must_use]
    pub fn today_kept_shows(&self) -> bool {
        self.screen == crate::Screen::Today
            && !self.has_desk()
            && self.today_kept_n.is_some()
            && self.today_kept_light == self.light()
    }

    /// A stroke going down at `(x, y)`: if it goes up and isn't taken for
    /// the open apps', the log says so ([`Self::log_missed`]).
    pub(crate) fn may_miss(&self, x: u16, y: u16) -> Option<Missed> {
        let why = if y + NEAR < SOFTKEYS_TOP || self.switch.is_some() {
            return None;
        } else if y < SOFTKEYS_TOP {
            "it began over the bar"
        } else if self.kb_sizes.is_some() {
            "the keyboard's sizes are up"
        } else if self.menu_open || self.desk_start {
            "a menu is up"
        } else if self.orb_shown() && ORB.contains_point(x, y) {
            "it began on the orb"
        } else {
            "something over the screen had it"
        };
        let at = self.now;
        Some(Missed { x, y, at, why })
    }

    /// The stylus lifted at `(x, y)`: a stroke up from the bar that was not
    /// taken for the open apps', in the log with what kept it.
    pub(crate) fn log_missed(&mut self, x: u16, y: u16) {
        let Some(m) = self.bar_missed.take() else {
            return;
        };
        if i32::from(m.y) - i32::from(y) < TAP_PX {
            return;
        }
        let ms = self.now.wrapping_sub(m.at);
        let mut buf = [0u8; 128];
        let mut line = rp_app::Bytes::new(&mut buf);
        let _ = core::fmt::Write::write_fmt(
            &mut line,
            format_args!(
                "switcher: a stroke up not taken, {}: {},{} to {x},{y} in {ms} ms\n",
                m.why, m.x, m.y
            ),
        );
        let n = line.len();
        self.push_log(&buf[..n]);
    }

    /// When the stylus's next sample was taken: a slow frame hands over many
    /// at once, and by the frame's own clock they had no speed.
    pub const fn pen_at(&mut self, ms: u32) {
        self.pen_ms = Some(ms);
    }

    /// A stroke in the stack, in the log: how it went and what it was.
    fn log_stroke(&mut self, s: Stroke) {
        let mut buf = [0u8; 160];
        let mut line = rp_app::Bytes::new(&mut buf);
        let _ = core::fmt::Write::write_fmt(
            &mut line,
            format_args!(
                "switcher: a stroke {},{} px in {} ms, lifted at {} px/s, lost {} times: {}\n",
                s.dx, s.dy, s.ms, s.v, s.breaks, s.what
            ),
        );
        let n = line.len();
        self.push_log(&buf[..n]);
    }

    /// The bar's stroke in the log: how it lifted, and what it did.
    fn log_lifted(&mut self, l: Lifted, o: Out) {
        let Lifted {
            v,
            way,
            up,
            ms,
            home,
            again,
        } = l;
        let from = match (again, home) {
            (true, _) => " again",
            (_, true) => "",
            _ => " on Today",
        };
        let to = match self.switch.as_ref().map(|u| u.stack) {
            Some(s) if s.opening => "back into the app",
            Some(_) if o != Out::Today => "the open apps",
            _ => "Today",
        };
        let mut buf = [0u8; 160];
        let mut line = rp_app::Bytes::new(&mut buf);
        let _ = core::fmt::Write::write_fmt(
            &mut line,
            format_args!(
                "switcher: up from the bar{from}, {up} px in {ms} ms, lifted at {v} px/s, {way}% of the way: {to}\n"
            ),
        );
        let n = line.len();
        self.push_log(&buf[..n]);
    }

    /// The app on the screen with nothing over it, for the image to keep its
    /// picture as that ends (a menu, the pull-down, Home, another app): the
    /// screen still shows the app clean then.
    #[must_use]
    pub fn app_shown(&self) -> Option<u8> {
        let clean = self.screen == Screen::Program
            && !self.opening_app()
            && !self.menu_open
            && !self.shade_open()
            && !self.volume_open()
            && !self.radio_map_open()
            && self.lock.is_none()
            && self.standby.is_none()
            && self.notice().is_none();
        self.open_n
            .map(|(n, _)| n)
            .filter(|&n| clean && n != rp_app::system::PAGES)
    }

    /// Whether Music is the open app, whatever is over it (a menu, the
    /// dimmed light): its lyrics and meters follow the song.
    #[must_use]
    pub fn music_in_front(&self) -> bool {
        self.screen == Screen::Program
            && self.open_n.is_some_and(|(n, _)| n == rp_app::system::MUSIC)
    }

    /// The desktop told what is open, for its Running Programs.
    pub(crate) fn tell_running(&mut self) {
        use rp_app::desktop::Home as _;
        use rp_app::system::Name;
        let open = self.open_apps();
        let mut list = [rp_app::desktop::Running {
            name: Name::of(b""),
            app: 0,
            on: Name::of(b""),
        }; WARM];
        for (to, &n) in list.iter_mut().zip(open.apps()) {
            let name = rp_app::system::APPS
                .get(usize::from(n))
                .map_or(&b""[..], |s| s.as_bytes());
            // what it is on: its own title, where that isn't its name
            let on = self
                .warm
                .get(usize::from(n))
                .and_then(Option::as_ref)
                .map_or("", |(g, _)| rp_app::Program::title(g));
            let on = if on.as_bytes() == name { "" } else { on };
            *to = rp_app::desktop::Running {
                name: Name::of(name),
                app: n,
                on: Name::of(on.as_bytes()),
            };
        }
        if let Some(d) = self.desk.borrow_mut().as_mut() {
            d.running(&list[..open.apps().len()]);
        }
        self.dirty(Rect::new(0, 0, W, crate::H));
    }

    /// App `n` let go, or every one ([`rp_app::desktop::STOP_ALL`]), as the
    /// desktop's list asked; the list told what is left.
    pub(crate) fn stop_app(&mut self, n: u8) -> Action {
        for &a in self.open_apps().apps() {
            if n == a || n == rp_app::desktop::STOP_ALL {
                self.end_app(a);
            }
        }
        self.tell_running();
        Action::Redraw
    }

    /// The cards for the image to draw over the home's area, while up.
    #[must_use]
    pub fn switcher(&self) -> Option<&Switcher> {
        self.switch.as_ref().map(|u| &u.stack)
    }

    /// The cards' frame was drawn ([`Switcher::drawn`]).
    pub fn switcher_drawn(&mut self) {
        if let Some(u) = self.switch.as_mut() {
            u.stack.drawn();
        }
    }

    /// The front card's app, for the title bar; empty with none up.
    pub(crate) fn switcher_title(&self) -> &'static str {
        self.switch
            .as_ref()
            .and_then(|u| u.stack.apps().get(u.stack.front()))
            .and_then(|&n| rp_app::system::APPS.get(usize::from(n)))
            .copied()
            .unwrap_or("")
    }

    /// The switcher put up or away as it is, nothing marked; the one there
    /// was.
    pub(crate) const fn put_switcher(&mut self, up: Option<Up>) -> Option<Up> {
        core::mem::replace(&mut self.switch, up)
    }

    fn close_switcher(&mut self) {
        if self.switch.take().is_some() {
            self.dirty(Rect::new(0, 0, W, crate::H));
        }
    }

    pub(crate) fn switcher_tick(&mut self, now: u32) -> Option<Action> {
        if self.screen != Screen::Today || self.lock.is_some() {
            // something else came up over it
            self.close_switcher();
        }
        let bars = self.bar_mix();
        let slow = self.motion_allowed();
        let stack = &mut self.switch.as_mut()?.stack;
        let mut o = stack.tick(now);
        // (Motion None: every step there is, in this one)
        for _ in 0..if slow { 0 } else { 200 } {
            if o != Out::Moved || !stack.moving() {
                break;
            }
            o = stack.tick_by(16);
        }
        self.bars_moved(bars);
        // (still: the home's own clock goes on)
        (o != Out::Still).then(|| self.switcher_out(o))
    }

    fn switcher_out(&mut self, o: Out) -> Action {
        match o {
            Out::Still => Action::Nothing,
            Out::Moved => Action::Redraw,
            Out::Close(n) => {
                self.end_app(n);
                if let Some(u) = self.switch.as_mut() {
                    u.from = u.from.filter(|&f| f != n);
                    if u.stack.apps().is_empty() {
                        self.close_switcher();
                    }
                }
                // the title bar names the next card
                self.dirty(crate::TITLE);
                Action::Redraw
            }
            Out::Open(n) => {
                self.close_switcher();
                // the card growing was the entrance
                self.open_in_place = true;
                Action::OpenProgram(n)
            }
            Out::Leave => {
                // back into the app it was opened from, its card growing
                let now = self.now;
                if let Some(u) = self.switch.as_mut()
                    && let Some(n) = u.from
                    && u.stack.enter_app(n, now)
                {
                    return Action::Redraw;
                }
                self.close_switcher();
                Action::Redraw
            }
            Out::Today => {
                self.flicked = Some(self.switch.as_ref().map_or(0, |u| u.stack.thrown));
                self.bars_go_on(self.switch);
                self.close_switcher();
                Action::Redraw
            }
        }
    }

    /// A keyboard's Esc while it is up, as its Back softkey; `None`: it
    /// isn't. A card already on its way ends first.
    pub(crate) fn switcher_back(&mut self) -> Option<Action> {
        if self.switch.as_ref()?.stack.busy() {
            return Some(Action::Nothing);
        }
        let a = self.switcher_out(Out::Leave);
        // the title bar names the app it goes back to
        self.dirty(crate::TITLE);
        Some(a)
    }

    /// A touch or key for the switcher while it is up; `None`: not its.
    pub(crate) fn switcher_input(&mut self, e: Input) -> Option<Action> {
        let now = self.now;
        let before = self.switcher_title();
        let bars = self.bar_mix();
        let at = self.pen_ms;
        let u = self.switch.as_mut()?;
        u.stack.pen_ms = at;
        let soft = |x, y| {
            if SOFT_LEFT.contains_point(x, y) {
                Some(Key::Home)
            } else if SOFT_RIGHT.contains_point(x, y) {
                Some(Key::Enter)
            } else {
                None
            }
        };
        match e {
            Input::PenDown { x, y } => {
                let bar = y >= SOFTKEYS_TOP && !u.stack.joins(now);
                u.bar = bar.then_some((at.unwrap_or(now), x, y));
            }
            Input::PenMove { x, y } | Input::PenUp { x, y } => {
                if let Some((t, x0, y0)) = u.bar {
                    let across = (i32::from(x) - i32::from(x0)).abs();
                    let up = i32::from(y0) - i32::from(y);
                    if across.max(up.abs()) >= TAP_PX {
                        // its first clear direction, once
                        u.bar = None;
                        if up > across && !u.stack.busy() {
                            u.soft = None;
                            u.stack.again((t, y0), y, now);
                        }
                    }
                }
            }
            _ => {}
        }
        let o = match e {
            // (a stroke the panel lost for a moment goes on, wherever)
            Input::PenDown { x, y } if u.soft.is_none() && u.stack.joins(now) => {
                Some(u.stack.pen_down(x, y, now))
            }
            // Start and the status bar keep their jobs: they put it away
            Input::PenDown { y, .. } if y < crate::TITLE.h => None,
            Input::PenDown { x, y } if soft(x, y).is_some() => {
                u.soft = soft(x, y);
                Some(Out::Still)
            }
            Input::PenMove { .. } if u.soft.is_some() => Some(Out::Still),
            Input::PenUp { x, y } if u.soft.is_some() => {
                let k = u.soft.take().filter(|&k| soft(x, y) == Some(k));
                Some(match k {
                    Some(Key::Home) => Out::Leave,
                    Some(_) => u.stack.close(now),
                    None => Out::Still,
                })
            }
            Input::PenDown { x, y } => Some(u.stack.pen_down(x, y, now)),
            Input::PenMove { x, y } => Some(u.stack.pen_move(x, y, now)),
            Input::PenUp { x, y } => Some(u.stack.pen_up(x, y, now)),
            // Home is the home's: the switcher goes, Today stays
            Input::Key(Key::Home) => {
                u.from = None;
                Some(Out::Leave)
            }
            Input::Key(k) => u.stack.key(k, now),
            _ => Some(Out::Still),
        };
        let Some(o) = o else {
            self.close_switcher();
            return None;
        };
        self.bars_moved(bars);
        if let Some(l) = self.switch.as_mut().and_then(|u| u.stack.lifted.take()) {
            self.log_lifted(l, o);
        }
        if let Some(s) = self.switch.as_mut().and_then(|u| u.stack.stroke.take()) {
            self.log_stroke(s);
        }
        let a = self.switcher_out(o);
        if self.switch.is_some() && self.switcher_title() != before {
            self.dirty(crate::TITLE);
        }
        Some(a)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    use super::*;

    fn recent(apps: &[u8]) -> Recent {
        let mut r = Recent::new();
        for &a in apps.iter().rev() {
            r.used(a);
        }
        r
    }

    /// The stack at rest over `apps`, the newest first.
    fn up(apps: &[u8]) -> (Switcher, u32) {
        let mut s = Switcher::open(recent(apps), true, 0).unwrap();
        let (t, o) = run(&mut s, 0);
        assert_eq!(o, Out::Still);
        (s, t)
    }

    /// Ticked until it rests or says something.
    fn run(s: &mut Switcher, mut t: u32) -> (u32, Out) {
        for _ in 0..200 {
            t += 16;
            // (each frame drawn, as the loop does)
            s.drawn();
            match s.tick(t) {
                Out::Moved => {}
                Out::Still => return (t, Out::Still),
                o => return (t, o),
            }
        }
        panic!("never came to rest: {s:?}");
    }

    fn stroke(s: &mut Switcher, t: u32, from: (i32, i32), to: (i32, i32), ms: u32) -> (u32, Out) {
        s.pen_down(from.0 as u16, from.1 as u16, t);
        let n = (ms / 10) as i32;
        for k in 1..=n {
            let at = |a: i32, b: i32| (a + (b - a) * k / n) as u16;
            s.pen_move(at(from.0, to.0), at(from.1, to.1), t + k as u32 * 10);
        }
        (t + ms, s.pen_up(to.0 as u16, to.1 as u16, t + ms))
    }

    /// No card leaps: neither as the stylus takes hold of the stack or of
    /// one card, nor over a frame that came late, and a frame that never
    /// comes doesn't hold them for good.
    #[test]
    fn no_card_leaps_as_the_stylus_takes_hold_or_a_frame_is_late() {
        let place = |s: &Switcher| s.card(s.front()).unwrap().rect;
        for (step, limit) in [((0, 1), 1.6), ((1, 0), 1.6)] {
            let (mut s, t) = up(&[1, 2, 3, 4]);
            s.spin = Spring::at(1.0);
            s.pen_down(200, 300, t);
            let mut was = place(&s);
            for k in 1..=100 {
                let (x, y) = (200 + step.0 * k, 300 + step.1 * k);
                s.pen_move(x as u16, y as u16, t + k as u32 * 10);
                let now = place(&s);
                let leap = (now.0 - was.0).abs().max((now.1 - was.1).abs());
                assert!(leap <= limit, "{step:?} at {k}: {leap} px");
                was = now;
            }
            assert!(
                (was.0 - 80.0 - 100.0 * step.0 as f32).abs() < 1.0,
                "{was:?}"
            );
        }
        let open = || Switcher::open(recent(&[1, 2]), true, 0).unwrap();
        let (mut late, mut smooth) = (open(), open());
        for t in (16..=48).step_by(16) {
            smooth.tick(t);
            smooth.drawn();
        }
        // the first frame 90 ms late, its passes 4 ms apart
        for t in (4..=94).step_by(4) {
            late.tick(t);
        }
        assert!(late.pull.x <= smooth.pull.x, "{late:?}");
        late.drawn();
        let was = late.pull.x;
        late.tick(108);
        assert!(late.pull.x > was);
        let (mut s, mut t) = (open(), 0);
        while s.moving() {
            t += 16;
            s.tick(t);
            assert!(t < 2_000, "held for good");
        }
    }

    #[test]
    fn the_last_used_comes_first_and_only_once() {
        let mut r = recent(&[3, 5, 1]);
        assert_eq!(r.apps(), [3, 5, 1]);
        r.used(1);
        assert_eq!(r.apps(), [1, 3, 5]);
        r.forget(3);
        r.forget(9);
        assert_eq!(r.apps(), [1, 5]);
        // every app at once, and one that can't be kept
        for n in 0..=WARM as u8 {
            r.used(n);
        }
        assert_eq!(r.apps().len(), WARM);
        r.used(0);
        assert_eq!((r.apps().len(), r.apps()[0]), (WARM, 0));
    }

    #[test]
    fn with_no_app_open_there_is_no_switcher() {
        assert!(Switcher::open(Recent::new(), false, 0).is_none());
    }

    #[test]
    fn the_app_on_the_screen_shrinks_into_its_card() {
        let s = Switcher::open(recent(&[4, 2]), true, 0).unwrap();
        assert_eq!(s.card(0).unwrap().rect, (0.0, 36.0, 480.0, 564.0));
        let (s, _) = up(&[4, 2]);
        assert_eq!(s.card(0).unwrap().rect, (80.0, 136.0, 320.0, 376.0));
    }

    #[test]
    fn older_cards_stand_behind_higher_and_narrower_and_five_deep_is_unseen() {
        let (s, _) = up(&[1, 2, 3, 4, 5, 6]);
        let cards: [Card; 4] = core::array::from_fn(|k| s.card(k).unwrap());
        for w in cards.windows(2) {
            assert!(w[1].rect.1 < w[0].rect.1 && w[1].rect.2 < w[0].rect.2);
            assert!(w[1].rect.1 >= 36.0, "over the status bar");
        }
        assert!(s.card(4).is_none());
        // drawn back to front, one in the glow
        assert_eq!(s.cards().last().unwrap().app, 1);
        assert_eq!(s.cards().filter(|c| c.focus).count(), 1);
    }

    #[test]
    fn the_card_follows_the_stylus_pixel_for_pixel() {
        let (mut s, t) = up(&[1, 2, 3]);
        s.pen_down(200, 300, t);
        s.pen_move(200, 400, t + 50);
        let r = s.card(0).unwrap().rect;
        assert!((r.1 - 236.0).abs() < 0.01 && r.0 == 80.0, "{r:?}");
        for (to, left) in [(300, 180.0), (100, -20.0)] {
            let (mut s, t) = up(&[1, 2, 3]);
            s.pen_down(200, 400, t);
            s.pen_move(to, 400, t + 50);
            let r = s.card(0).unwrap().rect;
            assert!((r.0 - left).abs() < 0.01 && r.1 == FRONT.2, "{r:?}");
        }
    }

    #[test]
    fn the_axis_is_chosen_once_and_a_slanted_scrub_closes_nothing() {
        // as far across as down, then straight across: still a scrub
        let (mut s, t) = up(&[1, 2, 3]);
        s.pen_down(100, 200, t);
        s.pen_move(140, 240, t + 20);
        s.pen_move(400, 240, t + 60);
        s.pen_up(400, 240, t + 70);
        let (_, o) = run(&mut s, t + 70);
        assert_eq!((o, s.apps().len()), (Out::Still, 3));
        // across, then down: the card stays with the stylus's sideways way
        let (mut s, t) = up(&[1, 2, 3]);
        s.pen_down(100, 200, t);
        s.pen_move(150, 210, t + 20);
        s.pen_move(150, 500, t + 60);
        assert_eq!(s.card(0).unwrap().rect.1, FRONT.2);
        assert_eq!(s.spin.x, 0.0);
    }

    #[test]
    fn a_hard_flick_runs_past_a_card_and_a_slow_drag_does_not() {
        let (mut s, t) = up(&[1, 2, 3, 4, 5]);
        let (t, _) = stroke(&mut s, t, (240, 200), (240, 450), 80);
        run(&mut s, t);
        assert_eq!(s.front(), 2);
        assert_eq!(s.spin.x, 2.0, "between two cards");
        let (mut s, t) = up(&[1, 2, 3, 4, 5]);
        let (t, _) = stroke(&mut s, t, (240, 200), (240, 500), 1500);
        run(&mut s, t);
        assert_eq!(s.front(), 1);
    }

    #[test]
    fn a_card_caught_coming_back_goes_on_from_there() {
        let (mut s, t) = up(&[1, 2]);
        s.pen_down(100, 300, t);
        s.pen_move(200, 300, t + 50);
        s.pen_up(200, 300, t + 400);
        s.tick(t + 432);
        s.tick(t + 492);
        let left = s.card(0).unwrap().rect.0;
        assert!(left > 81.0 && left < 180.0, "{left}");
        // caught and scrubbed: it still finds its place
        s.pen_down(240, 300, t + 492);
        s.tick(t + 500);
        assert_eq!(s.card(0).unwrap().rect.0, left, "held where caught");
        s.pen_move(240, 340, t + 510);
        assert!(s.moving());
        for k in 1..60 {
            s.tick(t + 510 + k * 16);
        }
        assert_eq!(s.card(0).unwrap().rect.0, 80.0);
    }

    #[test]
    fn a_drag_goes_through_the_stack_and_stops_at_its_ends() {
        let (mut s, t) = up(&[1, 2, 3]);
        let (t, _) = stroke(&mut s, t, (240, 150), (240, 450), 200);
        let (t, o) = run(&mut s, t);
        assert_eq!(o, Out::Still);
        assert!(s.front() >= 1);
        let (t, _) = stroke(&mut s, t, (240, 60), (240, 590), 60);
        let (t, _) = run(&mut s, t);
        assert_eq!(s.front(), 2);
        assert_eq!(s.spin.x, 2.0);
        for _ in 0..3 {
            stroke(&mut s, t, (240, 590), (240, 60), 60);
            run(&mut s, t + 60);
        }
        assert_eq!((s.front(), s.spin.x), (0, 0.0));
    }

    #[test]
    fn flicked_to_either_side_it_closes_there_and_the_next_comes_without_a_jump() {
        for to in [140, 340] {
            let (mut s, t) = up(&[1, 2, 3]);
            let (mut t, _) = stroke(&mut s, t, (240, 400), (to, 400), 60);
            let behind = s.card(1).unwrap().rect;
            let mut last = s.card(0).unwrap().rect.0;
            let o = loop {
                t += 16;
                s.drawn();
                match s.tick(t) {
                    Out::Moved => {
                        let x = s.card(0).unwrap().rect.0;
                        assert_eq!(x > last, to > 240, "the other way");
                        last = x;
                    }
                    o => break o,
                }
            };
            assert_eq!(o, Out::Close(1));
            assert_eq!(s.apps(), [2, 3]);
            assert_eq!(s.card(0).unwrap().rect, behind, "it jumped");
            let (_, o) = run(&mut s, t);
            assert_eq!(o, Out::Still);
            assert_eq!(s.card(0).unwrap().rect.1, FRONT.2);
        }
    }

    #[test]
    fn dragged_aside_and_flicked_back_it_stays() {
        let (mut s, t) = up(&[1, 2]);
        s.pen_down(100, 300, t);
        for (k, x) in [200, 300, 260, 200, 130].into_iter().enumerate() {
            s.pen_move(x, 300, t + 16 * (k as u32 + 1));
        }
        s.pen_up(110, 300, t + 96);
        let (_, o) = run(&mut s, t + 96);
        assert_eq!((o, s.apps().len()), (Out::Still, 2));
    }

    #[test]
    fn dragged_aside_a_little_and_held_it_comes_back() {
        let (mut s, t) = up(&[1, 2]);
        s.pen_down(240, 400, t);
        s.pen_move(300, 400, t + 50);
        s.pen_up(300, 400, t + 400);
        let (_, o) = run(&mut s, t + 400);
        assert_eq!((o, s.apps().len()), (Out::Still, 2));
        assert_eq!(s.card(0).unwrap().rect.0, 80.0);
    }

    #[test]
    fn closing_the_oldest_then_the_last_leaves_none() {
        let (mut s, t) = up(&[1, 2]);
        s.key(Key::Down, t);
        let (t, _) = run(&mut s, t);
        assert_eq!(s.close(t), Out::Moved);
        assert_eq!(s.close(t), Out::Still, "one at a time");
        let (t, o) = run(&mut s, t);
        assert_eq!(o, Out::Close(2));
        let (t, _) = run(&mut s, t);
        assert!(s.card(0).unwrap().focus);
        s.close(t);
        let (t, o) = run(&mut s, t);
        assert_eq!(o, Out::Close(1));
        assert!(s.apps().is_empty());
        assert_eq!(s.cards().count(), 0);
        assert_eq!(s.key(Key::Enter, t), Some(Out::Leave));
    }

    #[test]
    fn the_d_pad_walks_opens_and_leaves() {
        let (mut s, t) = up(&[7, 8, 9]);
        assert_eq!(s.key(Key::Up, t), Some(Out::Still), "at the front");
        s.key(Key::Down, t);
        s.key(Key::Down, t);
        assert_eq!(s.key(Key::Down, t), Some(Out::Still), "at the back");
        let (t, _) = run(&mut s, t);
        for k in [Key::Left, Key::Right] {
            assert_eq!(s.key(k, t), Some(Out::Still), "closes nothing");
        }
        assert_eq!((s.front(), s.apps().len()), (2, 3));
        s.key(Key::Up, t);
        s.key(Key::Enter, t);
        let (_, o) = run(&mut s, t);
        assert_eq!(o, Out::Open(8));
        assert_eq!(s.card(1).unwrap().rect.2, 480.0, "filled the window");
        let (mut s, t) = up(&[7]);
        assert_eq!(s.key(Key::Home, t), Some(Out::Leave));
        assert_eq!(s.key(Key::Calendar, t), None, "a program button goes on");
    }

    #[test]
    fn a_tap_opens_the_front_card_brings_another_forward_or_leaves() {
        let (mut s, t) = up(&[1, 2, 3]);
        // the strip of card 2 (place 1) over the front one
        let (t, _) = stroke(&mut s, t, (240, 120), (240, 120), 40);
        let (t, o) = run(&mut s, t);
        assert_eq!((o, s.front()), (Out::Still, 1));
        let (t, _) = stroke(&mut s, t, (240, 300), (240, 300), 40);
        assert_eq!(run(&mut s, t).1, Out::Open(2));
        let (mut s, t) = up(&[1]);
        // (beside the cards: once it can't have been a part of a stroke)
        let (t, o) = stroke(&mut s, t, (20, 570), (20, 570), 40);
        assert_eq!(o, Out::Moved);
        assert_eq!(run(&mut s, t).1, Out::Leave);
    }

    /// The recorded strokes through the touch filter as the shell gets them:
    /// each press, its moves and its lift, with their times.
    pub(crate) type Touch = std::vec::Vec<(u32, u16, u16)>;

    pub(crate) fn recorded(text: &str) -> std::vec::Vec<Touch> {
        use rp_touch_cal::{Calibration, Filter, Pen, Sample};
        let map = |x, y| Calibration::X51V_DEFAULT.to_screen(x, y, (480, 640));
        let (mut f, mut out) = (Filter::new(), std::vec::Vec::new());
        let (mut last, mut told) = (None::<u32>, false);
        let mut feed = |s: Option<Sample>, ms: u32| match f.sample(s, ms) {
            Pen::Down(x, y) => out.push(std::vec![(ms, map(x, y).0, map(x, y).1)]),
            Pen::Move(x, y) | Pen::Up(x, y) => {
                let q = map(x, y);
                out.last_mut().unwrap().push((ms, q.0, q.1));
            }
            Pen::Hold(..) | Pen::Nothing => {}
        };
        for line in text.lines() {
            let v: std::vec::Vec<&str> = line.split_whitespace().collect();
            let n = |i: usize| v[i].parse::<u16>().unwrap();
            let ms: u32 = v[1].parse().unwrap();
            let s = (v[2] != "-").then(|| Sample {
                x: n(2),
                y: n(3),
                z1: n(4),
            });
            // (a touch lost before it was told left no line: a gap)
            if let Some(t) = last.filter(|&t| s.is_some() && !told && ms - t > 30) {
                feed(None, t + 1);
                feed(None, t + 2);
            }
            told = match v[6] {
                "D" | "M" | "H" => true,
                "U" => false,
                _ => told && s.is_some(),
            };
            last = s.map(|_| ms);
            feed(s, ms);
            if v[6] == "U" {
                feed(None, ms + 1);
            }
        }
        out
    }

    pub(crate) fn far(t: &[(u32, u16, u16)]) -> u16 {
        let (_, x, y) = t[0];
        t.iter()
            .map(|p| p.1.abs_diff(x).max(p.2.abs_diff(y)))
            .max()
            .unwrap()
    }

    /// Whether a stroke of these touches, its first landing moved to the
    /// middle of the front card of a stack at its second, is a tap: a card
    /// opened or the stack left.
    fn taps(touches: &[Touch]) -> bool {
        let (mut s, t) = up(&[1, 2, 3, 4]);
        s.spin = Spring::at(1.0);
        let (t0, x0, y0) = touches[0][0];
        let mut now = t;
        let at = |v: u16, v0: u16, mid: i32| (i32::from(v) - i32::from(v0) + mid).max(0) as u16;
        let mut out = false;
        for touch in touches {
            let end = touch.len() - 1;
            for (k, &(ms, x, y)) in touch.iter().enumerate() {
                let to = t + 1 + ms - t0;
                while now + 16 < to {
                    now += 16;
                    out |= matches!(s.tick(now), Out::Open(_) | Out::Leave);
                }
                now = to;
                let (x, y) = (at(x, x0, 240), at(y, y0, 330));
                let o = match k {
                    0 => s.pen_down(x, y, now),
                    k if k == end => s.pen_up(x, y, now),
                    _ => s.pen_move(x, y, now),
                };
                out |= o == Out::Leave;
            }
        }
        out | matches!(run(&mut s, now).1, Out::Open(_) | Out::Leave)
    }

    /// (taps, read as swipes; broken swipes, read as taps; swipes cut short,
    /// read as taps) of the recordings.
    fn judged(tapping: &[&str], swiping: &[&str]) -> [usize; 6] {
        let mut n = [0; 6];
        for t in tapping.iter().flat_map(|f| recorded(f)) {
            if far(&t) <= 40 {
                n[0] += 1;
                n[1] += usize::from(!taps(&[t]));
            }
        }
        for all in swiping.iter().map(|f| recorded(f)) {
            // a stroke broken by the panel: back within a tenth of a second
            for g in all.chunk_by(|a, b| b[0].0 - a.last().unwrap().0 < 90) {
                let whole = g.concat();
                if g.len() > 1 && far(&whole) >= 28 {
                    n[2] += 1;
                    n[3] += usize::from(taps(g));
                }
            }
            // each long one lifted early, still moving
            for t in all.iter().filter(|t| far(t) > 60) {
                for cut in [14, 18, 22, 26] {
                    let k = (1..t.len()).find(|&k| far(&t[..=k]) >= cut).unwrap();
                    let mut short = t[..=k].to_vec();
                    let (ms, x, y) = t[k];
                    short.push((ms + 5, x, y));
                    if far(&short) < 28 {
                        n[4] += 1;
                        n[5] += usize::from(taps(&[short]));
                    }
                }
            }
        }
        n
    }

    /// Kit 22: swipes through the cards opened one. The recorded strokes
    /// both ways: before, 2 of the 282 taps were swipes, 7 of the 11 swipes
    /// the panel broke were taps, and all 149 short quick ones.
    #[test]
    fn the_recorded_swipes_open_no_card_and_the_taps_still_do() {
        macro_rules! data {
            ($($f:literal),*) => {
                [$(include_str!(concat!("../../../drivers/touch-cal/tests/data/", $f, ".txt"))),*]
            };
        }
        let tapping = data!(
            "session-2026-10-13",
            "session-2026-10-13-free",
            "session-2026-10-13-session3",
            "session-2026-10-14-gpu2",
            "session-2026-10-14-gpu3",
            "session-2026-10-14-gpu4",
            "session-2026-10-14-merge",
            "session-2026-10-17-12k"
        );
        let swiping = data!("session-2026-10-30-drags", "session-2026-10-31-weather");
        assert_eq!(judged(&tapping, &swiping), [282, 3, 11, 0, 149, 1]);
    }

    /// The panel loses the stylus as a swipe lands: the card that began to
    /// open is taken back, and the cards go with the rest of it. Lost past
    /// [`JOIN_MS`] it was a tap, and the card opens as soon as ever.
    #[test]
    fn a_swipe_the_panel_broke_opens_nothing() {
        for (gap, joined) in [(8, true), (45, true), (JOIN_MS - 1, true), (JOIN_MS, false)] {
            let (mut s, t) = up(&[1, 2, 3]);
            s.pen_down(240, 200, t);
            s.pen_up(240, 200, t + 17);
            assert!(s.opening, "at once");
            for k in (0..gap).step_by(16) {
                assert_eq!(s.tick(t + 17 + k), Out::Moved);
            }
            let t = t + 17 + gap;
            s.pen_down(240, 260, t);
            assert_eq!(s.opening, !joined, "{gap}");
            for k in 1..=30u16 {
                s.pen_move(240, 260 + 10 * k, t + 10 * u32::from(k));
            }
            s.pen_up(240, 560, t + 300);
            let (_, o) = run(&mut s, t + 300);
            assert_eq!(o, if joined { Out::Still } else { Out::Open(1) }, "{gap}");
            assert_eq!(s.front() > 0, joined);
        }
        // beside the cards: the stack stays; across: a card flying off is back
        let (mut s, t) = up(&[1, 2, 3]);
        s.pen_down(20, 570, t);
        s.pen_up(20, 570, t + 10);
        s.pen_down(20, 500, t + 40);
        s.pen_up(20, 500, t + 60);
        assert_eq!(run(&mut s, t + 60).1, Out::Still);
        let (mut s, t) = up(&[1, 2, 3]);
        let (t, _) = stroke(&mut s, t, (100, 300), (240, 300), 60);
        assert!(s.closing);
        s.pen_down(250, 300, t + 30);
        assert!(!s.closing);
        s.pen_move(105, 300, t + 400);
        s.pen_up(105, 300, t + 600);
        assert_eq!((run(&mut s, t + 600).1, s.apps().len()), (Out::Still, 3));
    }

    /// Short and still going as it lifts, a stroke goes on one card; short
    /// and across it does nothing; come to rest it is a tap.
    #[test]
    fn a_short_quick_stroke_goes_on_one_card() {
        for (to, ms, front, o) in [
            ((240, 280), 40, 2, Out::Still),
            ((240, 320), 40, 0, Out::Still),
            ((262, 300), 40, 1, Out::Still),
            ((240, 280), 400, 1, Out::Open(2)),
        ] {
            let (mut s, t) = up(&[1, 2, 3]);
            s.spin = Spring::at(1.0);
            // (down the glass goes back in the stack, up comes forward)
            let to = (to.0, 600 - to.1);
            s.pen_down(240, 300, t);
            for k in 1..=4 {
                let at = |a: i32, b: i32| (a + (b - a) * k / 4) as u16;
                s.pen_move(at(240, to.0), at(300, to.1), t + 10 * k as u32);
            }
            s.pen_up(to.0 as u16, to.1 as u16, t + ms);
            assert_eq!(run(&mut s, t + ms).1, o, "{to:?} {ms}");
            assert_eq!(s.front(), front, "{to:?} {ms}");
            assert_eq!(s.apps().len(), 3);
        }
    }

    /// The end of a broken swipe over a softkey is still the swipe's; its
    /// line in the log says how often it was lost; and strokes handed over
    /// all at once after a slow frame have the speed they had.
    #[test]
    fn a_broken_swipe_ends_over_the_softkeys_and_says_so() {
        let mut s = with_apps(&[0, 1, 2]);
        let _ = s.open_switcher();
        settle(&mut s);
        let _ = logged(&mut s);
        let pen = |s: &mut Shell, ms: u32, e: Input| {
            s.pen_at(1_000_000 + ms);
            s.input(e)
        };
        let x = SOFT_RIGHT.x + SOFT_RIGHT.w / 2;
        pen(&mut s, 0, Input::PenDown { x, y: 300 });
        pen(&mut s, 60, Input::PenMove { x, y: 420 });
        pen(&mut s, 90, Input::PenUp { x, y: 480 });
        pen(&mut s, 120, Input::PenDown { x, y: 610 });
        pen(&mut s, 150, Input::PenUp { x, y: 630 });
        let l = logged(&mut s);
        assert!(l.contains("0,180 px in 90 ms"), "{l}");
        assert!(l.contains("0,330 px in 150 ms"), "{l}");
        assert!(l.contains("lost 1 times: through the cards"), "{l}");
        assert!(!l.contains("lifted at 0 px/s"), "{l}");
        settle(&mut s);
        assert_eq!(s.switcher().unwrap().apps().len(), 3, "none closed");
    }

    /// The glow's ring meets the card's edges and covers what the whole
    /// glow did, but for the middle under the card.
    #[test]
    fn the_glow_is_drawn_only_round_the_card() {
        let (s, _) = up(&[1]);
        let c = s.card(0).unwrap();
        let area = |p: &[(i32, i32); 4]| i64::from(p[2].0 - p[0].0) * i64::from(p[2].1 - p[0].1);
        let rim = c.rim(1.2, 16, 36.0);
        let (whole, own) = (c.corners(1.2, 16, 36.0), c.corners(1.0, 16, 36.0));
        let sum: i64 = rim.iter().map(|p| area(&p.0)).sum();
        assert_eq!(sum, area(&whole) - area(&own));
        // each piece shows the part of the picture that lay there before
        let (w, h) = (
            (whole[2].0 - whole[0].0) as f32,
            (whole[2].1 - whole[0].1) as f32,
        );
        for (q, (l, t, r, b)) in rim {
            for (at, x, y) in [(q[0], l, t), (q[2], r, b)] {
                let was = (
                    (at.0 - whole[0].0) as f32 / w,
                    (at.1 - whole[0].1) as f32 / h,
                );
                assert!((was.0 - x).abs() < 0.001 && (was.1 - y).abs() < 0.001);
            }
        }
    }

    #[test]
    fn the_glow_and_the_title_go_with_the_scrub_and_never_pop() {
        let (mut s, t) = up(&[1, 2, 3]);
        assert_eq!(s.glow(), 1.0);
        s.pen_down(240, 150, t);
        let (mut last, mut least) = (1.0f32, 1.0f32);
        for k in 1..=116u16 {
            s.pen_move(240, 150 + k * 4, t + u32::from(k) * 16);
            let g = s.glow();
            // (the slop is taken up in the first step)
            assert!(k <= 7 || (g - last).abs() < 0.1, "{last} to {g}");
            (last, least) = (g, least.min(g));
        }
        assert_eq!((least, s.front_app()), (0.0, Some(2)));
        assert!(last > 0.99);
        // aside, it goes with the card
        let (mut s, t) = up(&[1, 2, 3]);
        s.pen_down(100, 300, t);
        s.pen_move(200, 300, t + 16);
        assert_eq!(s.glow(), 1.0);
        // opening, it is gone before the card fills the window
        s.pen_up(100, 300, t + 500);
        run(&mut s, t + 500);
        s.enter(t + 5_000);
        s.tick(t + 5_100);
        assert!(s.pull.x > 0.0 && s.glow() == 0.0);
    }

    /// Apps `open` opened in turn and left, Today up.
    fn with_apps(open: &[u8]) -> Shell {
        let mut s = crate::tests::shell(true);
        s.use_programs(true);
        crate::tests::drawn(&mut s);
        for &n in open {
            s.open_program_n(n, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
            s.end_opening();
            s.go_today();
            s.end_opening();
        }
        s
    }

    pub(crate) struct Plain;
    impl rp_app::Program for Plain {
        fn title(&self) -> &'static str {
            "Plain"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _: &mut rp_app::Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn reopen(&mut self, _: u8) -> bool {
            true
        }
    }

    /// Ticked until an action other than drawing, or still.
    fn settle(s: &mut Shell) -> Action {
        for _ in 0..200 {
            let t = s.now + 16;
            match s.switcher_tick(t) {
                None => return Action::Nothing,
                Some(Action::Redraw) => s.now = t,
                Some(a) => return a,
            }
        }
        panic!("never still");
    }

    fn tap(s: &mut Shell, r: Rect) -> Action {
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        s.input(Input::PenDown { x, y });
        s.input(Input::PenUp { x, y })
    }

    #[test]
    fn the_status_bar_s_row_opens_it_by_stylus_and_d_pad_and_only_with_an_app_open() {
        use crate::shade::{BAR, apps_key};
        let mut s = with_apps(&[]);
        tap(&mut s, BAR);
        tap(&mut s, apps_key(false));
        assert!(s.switcher().is_none() && s.shade_open(), "no app open");
        // the stylus
        let mut s = with_apps(&[0, 3, 6]);
        assert_eq!(s.open_apps().apps(), [3, 0], "the ring's pages aren't apps");
        tap(&mut s, BAR);
        tap(&mut s, apps_key(false));
        assert!(s.switcher().is_some() && !s.shade_open());
        assert_eq!((s.title(), s.softkeys()), ("Notes", ("Back", "Close")));
        // the D-pad: Down to the row, Enter; Down to Calendar, Enter
        let mut s = with_apps(&[0, 3]);
        tap(&mut s, BAR);
        s.input(Input::Key(Key::Down));
        s.input(Input::Key(Key::Enter));
        assert!(s.switcher().is_some());
        settle(&mut s);
        s.input(Input::Key(Key::Down));
        assert_eq!(s.title(), "Calendar");
        settle(&mut s);
        s.input(Input::Key(Key::Enter));
        assert_eq!(settle(&mut s), Action::OpenProgram(0));
        assert!(s.switcher().is_none());
        assert!(s.is_warm(0), "for the caller to open where it was");
    }

    #[test]
    fn up_in_the_shade_goes_back_to_the_look_and_the_recorder_s_row_is_passed_through() {
        let mut s = with_apps(&[0]);
        s.use_recorder(true);
        tap(&mut s, crate::shade::BAR);
        s.input(Input::Key(Key::Down));
        assert!(s.rec_key_focused() && !s.shade_apps_focus);
        s.input(Input::Key(Key::Down));
        assert!(!s.rec_key_focused() && s.shade_apps_focus);
        s.input(Input::Key(Key::Up));
        assert!(s.rec_key_focused() && !s.shade_apps_focus);
        s.input(Input::Key(Key::Up));
        assert!(!s.rec_key_focused() && s.shade_open());
    }

    #[test]
    fn music_is_in_front_under_a_menu_and_the_dimmed_light_but_not_from_today() {
        let mut s = with_apps(&[]);
        assert!(!s.music_in_front(), "Today");
        s.open_program_n(
            rp_app::system::MUSIC,
            std::boxed::Box::leak(std::boxed::Box::new(Plain)),
        );
        s.end_opening();
        assert!(s.music_in_front());
        s.enter_standby();
        assert!(s.music_in_front(), "dimmed over it, its lyrics still roll");
        s.leave_standby();
        tap(&mut s, crate::START);
        assert!(s.music_in_front(), "the Start menu over it");
    }

    #[test]
    fn the_app_s_picture_is_kept_only_from_a_screen_with_nothing_over_it() {
        let mut s = with_apps(&[]);
        assert_eq!(s.app_shown(), None);
        s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
        s.end_opening();
        assert_eq!(s.app_shown(), Some(3));
        assert!(!s.music_in_front(), "another app");
        tap(&mut s, crate::shade::BAR);
        assert_eq!(s.app_shown(), None, "the pull-down over it");
        s.set_shade(false);
        tap(&mut s, crate::START);
        assert_eq!(s.app_shown(), None, "the Start menu over it");
        s.go_today();
        s.end_opening();
        assert_eq!(s.app_shown(), None);
    }

    /// The fading card is cut to the strip that shows; a card beside it,
    /// one see-through itself or one that leaves its foot bare cuts nothing.
    #[test]
    fn a_fading_card_is_drawn_only_where_it_shows() {
        let at = |rect, alpha| Card {
            app: 0,
            rect,
            alpha,
            focus: false,
            lit: 1.0,
        };
        let back = at((100.0, 100.0, 200.0, 200.0), 0.5);
        let over = |r, a| back.shows([at(r, a)].into_iter());
        assert_eq!(back.shows([].into_iter()), 1.0);
        assert_eq!(over((90.0, 149.0, 220.0, 260.0), 1.0), 0.25);
        assert_eq!(over((90.0, 149.0, 220.0, 260.0), 0.9), 1.0, "see-through");
        assert_eq!(over((120.0, 149.0, 220.0, 260.0), 1.0), 1.0, "gone aside");
        assert_eq!(over((90.0, 149.0, 220.0, 100.0), 1.0), 1.0, "its foot bare");
        assert_eq!(over((90.0, 50.0, 220.0, 300.0), 1.0), 0.0, "all hidden");
        // in the stack itself, half a card gone through
        let mut s = Switcher::open(recent(&[6, 5, 4, 3, 2, 1, 0]), false, 0).unwrap();
        for t in 1..200 {
            s.tick(t * 16);
        }
        s.spin = Spring::at(0.5);
        let cards: Vec<Card> = s.cards().collect();
        let (hind, rest) = cards.split_first().unwrap();
        assert!(hind.alpha < 1.0);
        let k = hind.shows(rest.iter().copied());
        assert!(k > 0.0 && k < 0.15, "{k}");
    }

    #[test]
    fn a_card_s_corners_its_glow_s_and_its_tint() {
        let c = Card {
            app: 0,
            rect: (80.0, 136.0, 320.0, 376.0),
            alpha: 1.0,
            focus: true,
            lit: 1.0,
        };
        let (l, t, r, b) = (80 * 16, 100 * 16, 400 * 16, 476 * 16);
        assert_eq!(c.corners(1.0, 16, 36.0), [(l, t), (r, t), (r, b), (l, b)]);
        let g = c.corners(1.5, 16, 36.0);
        assert_eq!(g[0], (0, 6 * 16));
        assert_eq!(g[2], (480 * 16, 570 * 16));
        assert_eq!(c.tint(), 0xFFFF_FFFF);
        let half = Card {
            alpha: 0.5,
            lit: 0.0,
            ..c
        };
        assert_eq!(half.tint(), 0x7F00_0000);
        // the ones behind are darker
        let s = Switcher::open(recent(&[2, 1, 0]), false, 0).unwrap();
        let mut s = s;
        for t in 1..200 {
            s.tick(t * 16);
        }
        let lit = |k| s.card(k).unwrap().lit;
        assert!(lit(0) > 0.99 && lit(1) < lit(0) && lit(2) < lit(1) && lit(2) > 0.5);
    }

    /// A desktop that keeps what it is told is running.
    struct Desk(&'static std::cell::RefCell<std::vec::Vec<u8>>);
    impl rp_app::desktop::Home for Desk {
        fn name(&self) -> &'static str {
            "Desk"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, _: &mut rp_app::Frame, _: &rp_app::Ctx) {}
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn start_draw(&mut self, _: &mut rp_app::Frame, _: &rp_app::Ctx) {}
        fn start_event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            rp_app::Reply::Nothing
        }
        fn running(&mut self, list: &[rp_app::desktop::Running]) {
            *self.0.borrow_mut() = list.iter().map(|r| r.app).collect();
        }
    }

    #[test]
    fn under_a_desktop_of_its_own_the_row_gives_it_the_list_and_stop_lets_go() {
        let told = std::boxed::Box::leak(std::boxed::Box::default());
        let mut s = with_apps(&[0, 3, 1]);
        s.set_desktop(Some(std::boxed::Box::leak(std::boxed::Box::new(Desk(
            told,
        )))));
        tap(&mut s, crate::shade::BAR);
        tap(&mut s, crate::shade::apps_key(false));
        assert!(s.switcher().is_none() && !s.shade_open());
        assert_eq!(*told.borrow(), [1, 3, 0]);
        s.stop_app(3);
        assert_eq!(*told.borrow(), [1, 0]);
        assert!(!s.is_warm(3) && s.is_warm(0) && s.is_warm(1));
        s.stop_app(rp_app::desktop::STOP_ALL);
        assert!(told.borrow().is_empty() && !s.is_warm(0) && !s.is_warm(1));
    }

    #[test]
    fn close_lets_the_app_go_and_the_last_one_closed_puts_it_away() {
        let mut s = with_apps(&[0, 3]);
        s.open_switcher();
        settle(&mut s);
        tap(&mut s, SOFT_RIGHT);
        assert_eq!(settle(&mut s), Action::Nothing);
        assert!(!s.is_warm(3) && s.is_warm(0), "only the one in front");
        assert_eq!(s.title(), "Calendar");
        tap(&mut s, SOFT_RIGHT);
        settle(&mut s);
        assert!(!s.is_warm(0) && s.switcher().is_none());
        assert_eq!(s.open_switcher(), Action::Nothing);
    }

    /// An app up over two more, for the bar's stroke.
    fn in_notes() -> Shell {
        let mut s = with_apps(&[0, 1]);
        s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
        s.end_opening();
        s
    }

    /// A stroke from `(x, y)` up by `up` rows, `px_s` rows a second, a move
    /// each 10 ms; still held.
    fn pull(s: &mut Shell, (x, y): (u16, u16), up: u16, px_s: u32) -> u16 {
        s.input(Input::PenDown { x, y });
        let step = (px_s / 100).max(1) as u16;
        let mut at = 0;
        while at < up {
            at = (at + step).min(up);
            s.now += 10;
            s.input(Input::PenMove { x, y: y - at });
            s.switcher_tick(s.now);
        }
        y - at
    }

    fn lift(s: &mut Shell, x: u16, y: u16) -> Action {
        s.now += 10;
        s.input(Input::PenUp { x, y })
    }

    fn logged(s: &mut Shell) -> std::string::String {
        let mut t = std::string::String::new();
        s.take_log(|l| t.push_str(core::str::from_utf8(l).unwrap()));
        t
    }

    #[test]
    fn a_stroke_up_the_bar_shrinks_the_app_with_the_stylus_pixel_for_pixel() {
        for x in [80, 240, 400] {
            let mut s = in_notes();
            s.input(Input::PenDown { x, y: 630 });
            s.input(Input::PenMove { x, y: 603 });
            assert!(s.switcher().is_none(), "within a tap's wander");
            s.now += 10;
            s.input(Input::PenMove { x, y: 602 });
            let card = |s: &Shell| s.switcher().unwrap().card(0).unwrap();
            assert_eq!(card(&s).rect, (0.0, 36.0, 480.0, 564.0), "no jump");
            assert_eq!((s.title(), s.softkeys()), ("Notes", ("Back", "Close")));
            for up in [10u16, 44, 88] {
                s.now += 200;
                s.input(Input::PenMove { x, y: 602 - up });
                s.switcher_tick(s.now);
                let (_, t, _, h) = card(&s).rect;
                assert!((t + h - f32::from(600 - up)).abs() < 0.01, "{up}: {t} {h}");
            }
            // past its place it follows a third as far
            s.input(Input::PenMove { x, y: 602 - 188 });
            let (_, t, _, h) = card(&s).rect;
            assert!((t + h - (512.0 - 30.0)).abs() < 0.01);
            // held still nothing asks for a frame, and let go it stays
            assert!(!s.switcher().unwrap().moving());
            s.now += 200;
            assert_eq!(lift(&mut s, x, 602 - 188), Action::Redraw);
            assert_eq!(settle(&mut s), Action::Nothing);
            assert_eq!(card(&s).rect.1, FRONT.2);
            assert!(logged(&mut s).contains("the open apps"));
            // the next stroke scrubs
            s.input(Input::PenDown { x: 240, y: 150 });
            s.input(Input::PenMove { x: 240, y: 614 });
            s.now += 200;
            s.input(Input::PenUp { x: 240, y: 614 });
            settle(&mut s);
            assert_eq!(s.title(), "Contacts");
        }
    }

    #[test]
    fn music_s_card_slid_away_stops_its_song_and_another_s_does_not() {
        let music = rp_app::system::MUSIC;
        for (app, stops) in [(music, true), (0, false)] {
            let mut s = with_apps(&[app]);
            s.open_switcher();
            settle(&mut s);
            let _ = s.take_stop_music();
            s.input(Input::PenDown { x: 240, y: 300 });
            for x in [280, 340, 400] {
                s.now += 20;
                s.input(Input::PenMove { x, y: 300 });
            }
            s.now += 20;
            s.input(Input::PenUp { x: 440, y: 300 });
            settle(&mut s);
            assert!(!s.is_warm(app), "closed");
            assert_eq!(s.take_stop_music(), stops);
        }
        // and by Classic's list
        let mut s = with_apps(&[music]);
        s.stop_app(rp_app::desktop::STOP_ALL);
        assert!(s.take_stop_music());
    }

    #[test]
    fn any_stroke_up_the_bar_opens_the_open_apps_and_a_second_goes_to_today() {
        // (rows, ms, a move reported between)
        for (up, ms, moves) in [
            (30u16, 20u32, false),
            (30, 600, true),
            (100, 150, false),
            (140, 40, false),
            (220, 150, false),
            (220, 60, true),
            (300, 900, true),
        ] {
            let mut s = in_notes();
            let _ = logged(&mut s);
            for x in [80, 240, 400] {
                let again = s.switcher().is_some();
                s.input(Input::PenDown { x, y: 620 });
                if moves {
                    s.now += ms / 2;
                    s.input(Input::PenMove { x, y: 620 - up / 2 });
                    s.switcher_tick(s.now);
                }
                s.now += ms - if moves { ms / 2 } else { 0 };
                s.input(Input::PenUp { x, y: 620 - up });
                assert_eq!(settle(&mut s), Action::Nothing);
                let l = logged(&mut s);
                if again {
                    // from a softkey's place as from between them
                    assert!(s.switcher().is_none(), "{up} rows in {ms}: {l}");
                    assert_eq!(s.screen(), Screen::Today);
                    assert!(l.contains("the bar again") && l.contains(": Today"), "{l}");
                    assert!(s.take_flicked().expect("flicked") >= FLICK as u32);
                    assert_eq!(s.take_flicked(), None, "once");
                    assert!(s.is_warm(3), "still open");
                    break;
                }
                assert!(s.switcher().is_some(), "{up} rows in {ms}: {l}");
                assert_eq!(s.title(), "Notes", "the front card stays");
                assert!(l.contains("the open apps"), "{l}");
                s.now += 200;
            }
        }
        // from between the softkeys, slowly, nothing is scrubbed
        let mut s = in_notes();
        let y = pull(&mut s, (80, 620), 200, 2_000);
        lift(&mut s, 80, y);
        settle(&mut s);
        s.now += 200;
        let y = pull(&mut s, (240, 625), 60, 100);
        assert_eq!(s.title(), "Notes");
        lift(&mut s, 240, y);
        assert!(s.switcher().is_none() && s.screen() == Screen::Today);
        // brought back down: the app again
        let mut s = in_notes();
        let y = pull(&mut s, (80, 620), 80, 400);
        for d in [20, 40, 60] {
            s.now += 20;
            s.input(Input::PenMove { x: 80, y: y + d });
        }
        lift(&mut s, 80, y + 70);
        assert_eq!(settle(&mut s), Action::OpenProgram(3));
        assert!(logged(&mut s).contains("back into the app"));
    }

    #[test]
    fn the_bar_s_other_strokes_stay_what_they_were() {
        // a tap is the softkey's; sideways, slanted and down are nobody's
        for to in [(200, 620), (130, 580), (82, 610)] {
            let mut s = in_notes();
            s.input(Input::PenDown { x: 80, y: 620 });
            s.input(Input::PenMove { x: to.0, y: to.1 });
            s.input(Input::PenMove { x: to.0, y: 300 });
            assert_eq!(s.switcher().is_some(), to.0 == 82, "{to:?}");
        }
        // Today: the orb's drag is the ring's, the rest of the bar the stack
        let mut s = with_apps(&[0, 3]);
        pull(&mut s, (240, 620), 100, 500);
        assert!(s.switcher().is_none() && s.carousel_view().is_some());
        let mut s = with_apps(&[0, 3]);
        let y = pull(&mut s, (100, 620), 100, 2_000);
        lift(&mut s, 100, y - 20);
        settle(&mut s);
        assert!(s.switcher().is_some(), "opened from Today it stays");
        // no app open: nothing on Today; from a screen of the shell's, Today
        let mut s = with_apps(&[]);
        pull(&mut s, (100, 620), 100, 500);
        assert!(s.switcher().is_none());
        s.open(Screen::Weather);
        s.settle();
        let y = pull(&mut s, (100, 620), 100, 500);
        lift(&mut s, 100, y);
        assert_eq!(s.screen(), Screen::Today);
        // the Start menu keeps its touches
        let mut s = in_notes();
        tap(&mut s, crate::START);
        pull(&mut s, (300, 620), 100, 500);
        assert!(s.switcher().is_none());
        // Classic's list, as the stroke lifts
        let told = std::boxed::Box::leak(std::boxed::Box::default());
        let mut s = with_apps(&[0, 3]);
        s.set_desktop(Some(std::boxed::Box::leak(std::boxed::Box::new(Desk(
            told,
        )))));
        told.borrow_mut().clear();
        let y = pull(&mut s, (100, 620), 100, 500);
        assert!(told.borrow().is_empty());
        lift(&mut s, 100, y);
        assert!(s.switcher().is_none());
        assert_eq!(*told.borrow(), [3, 0]);
    }

    /// A stroke up from the bar that the open apps don't take says why in
    /// the log; one they take, a tap and one further up the page say nothing.
    #[test]
    fn a_stroke_up_the_bar_not_taken_says_why() {
        let went = |s: &mut Shell, from: (u16, u16), to: (u16, u16)| {
            let _ = logged(s);
            s.input(Input::PenDown {
                x: from.0,
                y: from.1,
            });
            s.now += 60;
            s.input(Input::PenMove { x: to.0, y: to.1 });
            s.now += 60;
            s.input(Input::PenUp { x: to.0, y: to.1 });
            let t = logged(s);
            t.lines()
                .find(|l| l.contains("not taken"))
                .map(std::string::String::from)
        };
        let s = &mut in_notes();
        assert_eq!(
            went(s, (80, 590), (90, 400)).as_deref(),
            Some(
                "switcher: a stroke up not taken, it began over the bar: 80,590 to 90,400 in 120 ms"
            )
        );
        let l = went(s, (80, 620), (200, 540)).unwrap();
        assert!(l.contains("sideways"), "{l}");
        assert_eq!(went(s, (80, 620), (82, 610)), None, "a tap");
        assert_eq!(went(s, (80, 500), (82, 300)), None, "the page's own");
        assert_eq!(went(&mut in_notes(), (80, 620), (82, 400)), None, "taken");
        let l = went(&mut with_apps(&[]), (100, 620), (100, 400)).unwrap();
        assert!(l.contains("no app is open"), "{l}");
        let l = went(&mut with_apps(&[0]), (240, 620), (240, 400)).unwrap();
        assert!(l.contains("the orb"), "{l}");
    }

    /// Kit 21 on the X51v drew all of Today, 42 ms, as the stack went.
    #[test]
    fn today_comes_back_from_its_kept_picture_after_the_stack_too() {
        let mut s = with_apps(&[0, 1]);
        s.keep_today_list(std::vec![0; crate::LIST_WORDS].leak());
        crate::tests::drawn(&mut s);
        crate::tests::drawn(&mut s);
        let _ = (s.take_left_today(), s.take_from_kept());
        for how in ["from Today", "from an app"] {
            if how == "from an app" {
                s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
                s.end_opening();
                crate::tests::drawn(&mut s);
                assert!(s.take_left_today(), "{how}: kept");
            }
            s.open_switcher();
            let f = crate::tests::drawn(&mut s);
            assert_eq!(s.take_left_today(), how == "from Today", "{how}");
            assert!(!s.take_from_kept(), "{how}: the stage isn't Today");
            let all = Rect::new(0, 0, W, crate::H);
            assert!(f.dirty().contains(&all), "{how}: {:?}", f.dirty());
            settle(&mut s);
            crate::tests::drawn(&mut s);
            s.switcher_out(Out::Today);
            let f = crate::tests::drawn(&mut s);
            assert!(s.take_from_kept(), "{how}: from the kept picture");
            let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
            let marked: u32 = f.dirty().iter().map(area).sum();
            assert!(marked < 480 * 64, "{how}: {:?}", f.dirty());
        }
    }

    #[test]
    fn alt_tab_goes_to_the_app_used_before_and_through_the_stack() {
        use crate::hwkeys::Typed::SwitchApps;
        let mut s = in_notes();
        assert_eq!(s.typed(SwitchApps), Action::OpenProgram(1));
        assert!(s.is_warm(3), "the one left is kept");
        // no other open: Today, as before
        let mut s = with_apps(&[]);
        s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
        s.end_opening();
        s.typed(SwitchApps);
        assert_eq!(s.screen(), Screen::Today);
        let mut s = with_apps(&[0, 3]);
        s.open_switcher();
        settle(&mut s);
        s.typed(SwitchApps);
        assert_eq!(s.title(), "Calendar");
    }

    /// Locked, neither the bar's stroke nor Home held shows what is open.
    #[test]
    fn the_lock_keeps_the_open_apps_to_itself() {
        let mut s = in_notes();
        s.lock_up(crate::lock::Mode::Unlock);
        s.input(Input::PenDown { x: 80, y: 620 });
        s.input(Input::PenMove { x: 80, y: 400 });
        assert!(s.switcher().is_none());
        s.input(Input::PenUp { x: 80, y: 400 });
        s.input(Input::Key(Key::Home));
        s.input(Input::Held(Key::Home));
        assert!(s.switcher().is_none() && s.lock_shown());
    }

    /// The swipe that wakes the standby clock over an app only wakes it; the
    /// next one brings the open apps up.
    #[test]
    fn a_swipe_that_wakes_the_clock_brings_no_open_apps() {
        let mut s = in_notes();
        let swipe = |s: &mut Shell| {
            s.input(Input::PenDown { x: 80, y: 620 });
            for y in [600, 560, 500, 400] {
                s.input(Input::PenMove { x: 80, y });
            }
            let seen = s.switcher().is_some();
            s.input(Input::PenUp { x: 80, y: 400 });
            seen || s.switcher().is_some()
        };
        s.enter_standby();
        assert!(!swipe(&mut s) && !s.on_standby());
        assert_eq!(s.screen(), Screen::Program);
        assert!(swipe(&mut s), "awake, the same swipe does");
    }

    #[test]
    fn home_held_brings_the_open_apps_over_today_and_the_ring_gives_way() {
        let held = Input::Held(Key::Home);
        let mut s = in_notes();
        s.input(Input::Key(Key::Home));
        assert_eq!(s.screen(), Screen::Today);
        assert_eq!(s.input(held), Action::Redraw);
        settle(&mut s);
        assert_eq!(s.title(), "Notes");
        // Home again leaves it, and held on it is there again
        s.input(Input::Key(Key::Home));
        assert!(s.switcher().is_none());
        s.input(held);
        assert!(s.switcher().is_some());
        // on Today the press lifts the ring
        let mut s = with_apps(&[0]);
        s.input(Input::Key(Key::Home));
        assert!(s.carousel_view().is_some());
        s.input(held);
        assert!(s.carousel_view().is_none() && s.switcher().is_some());
        // no app open: the ring stays
        let mut s = with_apps(&[]);
        s.input(Input::Key(Key::Home));
        assert_eq!(s.input(held), Action::Nothing);
        assert!(s.carousel_view().is_some());
        // the press that only woke it opens nothing, however long it is held
        let mut s = with_apps(&[0]);
        s.enter_standby();
        s.input(Input::Key(Key::Home));
        assert_eq!(s.input(held), Action::Nothing);
        assert!(s.switcher().is_none());
    }

    #[test]
    fn from_an_app_back_returns_to_it_and_home_leaves_for_today() {
        let up = || {
            let mut s = with_apps(&[0]);
            s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
            s.end_opening();
            assert_eq!(s.open_switcher(), Action::Redraw);
            assert_eq!(s.switcher().unwrap().card(0).unwrap().rect.2, 480.0);
            settle(&mut s);
            s.input(Input::Key(Key::Down));
            settle(&mut s);
            s
        };
        let mut s = up();
        tap(&mut s, SOFT_LEFT);
        assert_eq!(settle(&mut s), Action::OpenProgram(3));
        let mut s = up();
        s.input(Input::Key(Key::Home));
        assert!(s.switcher().is_none() && s.is_warm(3) && s.is_warm(0));
        // a keyboard's Esc, as Back; not while a card is on its way
        let mut s = up();
        assert_eq!(s.switcher_back(), Some(Action::Redraw));
        assert_eq!(s.switcher_back(), Some(Action::Nothing));
        assert_eq!(settle(&mut s), Action::OpenProgram(3));
        assert_eq!(s.switcher_back(), None);
        // Start's job stays Start's
        let mut s = up();
        tap(&mut s, crate::START);
        assert!(s.switcher().is_none());
    }

    /// Says which look it was last told, and counts what else reaches it.
    use rp_app::{Program, system::Light};

    struct Looked {
        light: bool,
        reached: &'static core::cell::Cell<u32>,
    }

    impl Program for Looked {
        fn title(&self) -> &'static str {
            "Looked"
        }
        fn softkeys(&self) -> (&'static str, &'static str) {
            ("", "")
        }
        fn draw(&mut self, f: &mut rp_app::Frame, cx: &rp_app::Ctx) {
            let w: &[u8] = if self.light { b"LIGHT" } else { b"DARK" };
            f.text(40, 200, cx.fonts.ui, 0xFFFF_FFFF, w);
        }
        fn event(&mut self, _: rp_app::Event, _: &rp_app::Ctx) -> rp_app::Reply {
            self.reached.set(self.reached.get() + 1);
            rp_app::Reply::Nothing
        }
        fn system(&mut self, s: &rp_app::system::System) -> rp_app::Reply {
            self.light = s.light == Light::Light;
            rp_app::Reply::Nothing
        }
        fn reopen(&mut self, _: u8) -> bool {
            self.reached.set(self.reached.get() + 1);
            true
        }
    }

    /// R479: a kept app's card is drawn again in the look now, the same
    /// frame its opening would show, without opening it or waking Today.
    #[test]
    fn a_kept_app_draws_its_card_in_the_new_look_unseen() {
        let mut s = crate::tests::shell(true);
        s.use_programs(true);
        crate::tests::drawn(&mut s);
        let reached: &'static core::cell::Cell<u32> =
            std::boxed::Box::leak(std::boxed::Box::new(core::cell::Cell::new(0)));
        let light = s.light();
        let p = std::boxed::Box::leak(std::boxed::Box::new(Looked { light, reached }));
        s.open_program_n(3, p);
        s.end_opening();
        let mut f = rp_app::Frame::new();
        assert!(s.kept_frame(3, &mut f).is_none(), "it is on the screen");
        s.go_today();
        let mut sys = s.system();
        sys.light = if light { Light::Dark } else { Light::Light };
        s.set_system(sys);
        crate::tests::drawn(&mut s);
        let quiet = s.needs_frame();
        assert!(s.kept_frame(0, &mut f).is_none(), "not open");
        assert!(s.kept_frame(3, &mut f).is_some());
        assert_eq!((s.needs_frame(), s.screen()), (quiet, Screen::Today));
        assert!(s.is_warm(3), "kept as it was");
        assert_eq!(reached.get(), 0, "neither opened nor touched");
        let words = |f: &rp_app::Frame| {
            f.cmds()
                .filter_map(|c| match c {
                    rp_draw::Cmd::Text { text, .. } => Some(f.text_of(*text).to_vec()),
                    _ => None,
                })
                .collect::<std::vec::Vec<_>>()
        };
        let want: &[u8] = if light { b"DARK" } else { b"LIGHT" };
        assert!(words(&f).iter().any(|t| t == want), "{:?}", words(&f));
    }
}
