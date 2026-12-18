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
//! front card follows the stylus pixel for pixel, sideways to go through
//! the stack and up to close, and the D-pad does all of it too.

use rp_ring::motion::{Flick, PROJECT_S, Spring, land};

use crate::{Action, Input, Key, Rect, SOFT_LEFT, SOFT_RIGHT, Screen, Shell, W, warm::WARM};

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
/// A card gone through leaves to the right over this travel (its whole
/// width off the screen), a pixel of it for a pixel of the stylus.
const TRAVEL: f32 = 400.0;
/// A press that moves less than this is a tap (R841: the one measured
/// value, [`rp_app::scroll::DRAG_PX`]).
const TAP_PX: i32 = rp_app::scroll::DRAG_PX as i32;
/// Lifted this far (its flick projected), a card let go closes.
const CLOSE_PX: f32 = 120.0;
/// A card lifted this far is off the screen.
const GONE_PX: f32 = 520.0;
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
}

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
    /// Lifting the front card.
    Lift,
}

#[derive(Clone, Copy, Debug)]
struct Press {
    x0: u16,
    y0: u16,
    spin0: f32,
    way: Way,
}

/// `v` held between 0 and `end`. Not `f32::clamp`: with an end it can't know
/// it keeps a panic that prints both, and that brought ~20 KB of decimal
/// printing into the image (R479).
fn within(v: f32, end: f32) -> f32 {
    v.min(end).max(0.0)
}

/// The switcher's state.
#[derive(Clone, Copy, Debug)]
pub struct Switcher {
    apps: Recent,
    /// The card in front, as a place in the stack.
    spin: Spring,
    /// 0 the front card fills the window, 1 the stack.
    pull: Spring,
    /// The front card's lift, pixels.
    lift: Spring,
    /// The room a closed card left: the cards from this place on stand
    /// this many places further back, coming forward.
    gap: (usize, Spring),
    press: Option<Press>,
    flick: Flick,
    closing: bool,
    opening: bool,
    last: u32,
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
            lift: Spring::at(0.0),
            gap: (0, going(if from_app { 0.0 } else { 1.0 }, 0.0)),
            press: None,
            flick: Flick::default(),
            closing: false,
            opening: false,
            last: now,
        })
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
            || !(self.pull.resting() && self.gap.1.resting())
            || (self.press.is_none() && !(self.spin.resting() && self.lift.resting()))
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
        let mut top = FRONT.2 - STEP.1 * b;
        let mut x = (FULL.0 - w) / 2.0 + TRAVEL * (-d).max(0.0);
        if focus {
            let p = self.pull.x.clamp(0.0, 1.0);
            let mix = |full: f32, card: f32| full + (card - full) * p;
            (w, h) = (mix(FULL.0, w), mix(FULL.1, h));
            (x, top) = (mix(0.0, x), mix(FULL.2, top) - self.lift.x);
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

    /// Time on to `now`.
    pub fn tick(&mut self, now: u32) -> Out {
        let dt = now.wrapping_sub(self.last);
        self.last = now;
        if !self.moving() {
            return Out::Still;
        }
        self.pull.step(dt);
        self.gap.1.step(dt);
        if self.press.is_none() {
            self.spin.step(dt);
            self.lift.step(dt);
        }
        if self.opening && self.pull.resting() {
            return Out::Open(self.apps()[self.front()]);
        }
        if self.closing && self.lift.x >= GONE_PX {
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
        self.lift = Spring::at(0.0);
        if k == self.apps.n {
            // the hindmost closed: the one before comes back from the right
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
        self.fly(0.0);
        Out::Moved
    }

    /// The front card on its way off the screen, from `v` pixels a second.
    fn fly(&mut self, v: f32) {
        self.closing = true;
        self.lift.v = v;
        // past the edge, so it leaves at speed rather than easing to a stop
        self.lift.target = GONE_PX * 1.5;
    }

    /// Opens the card in front.
    fn enter(&mut self, now: u32) -> Out {
        if self.apps.n == 0 {
            return Out::Leave;
        }
        self.last = now;
        self.opening = true;
        self.spin = Spring::at(self.spin.target);
        self.lift.target = 0.0;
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
    pub fn pen_down(&mut self, x: u16, y: u16, now: u32) -> Out {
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
            way: Way::Tap,
        });
        self.flick.clear();
        self.last = now;
        Out::Still
    }

    /// The pen moved to `(x, y)`.
    pub fn pen_move(&mut self, x: u16, y: u16, now: u32) -> Out {
        let Some(mut p) = self.press else {
            return Out::Still;
        };
        let (dx, dy) = (
            i32::from(x) - i32::from(p.x0),
            i32::from(y) - i32::from(p.y0),
        );
        if p.way == Way::Tap {
            if dx.abs().max(dy.abs()) < TAP_PX {
                return Out::Still;
            }
            // up more than across lifts the card; all else goes through
            p.way = if -dy > dx.abs() {
                Way::Lift
            } else {
                Way::Through
            };
            if p.way == Way::Lift {
                self.spin = Spring::at(self.spin.target);
            }
        }
        self.press = Some(p);
        if p.way == Way::Lift {
            self.lift = Spring::at((-dy).max(0) as f32);
            self.flick.add(now, f32::from(y));
        } else {
            let end = (self.apps.n - 1) as f32;
            let to = p.spin0 + dx as f32 / TRAVEL;
            let held = within(to, end);
            self.spin.x = held + (to - held) * PAST;
            self.flick.add(now, f32::from(x));
        }
        Out::Moved
    }

    /// The pen lifted at `(x, y)`.
    pub fn pen_up(&mut self, x: u16, y: u16, now: u32) -> Out {
        let _ = self.pen_move(x, y, now);
        let Some(p) = self.press.take() else {
            return Out::Still;
        };
        self.last = now;
        let v = self.flick.speed(now);
        match p.way {
            Way::Through => {
                let v = v / TRAVEL;
                self.spin.v = v;
                // a card a stroke at least in reach, never past the ends
                self.spin.target = within(land(self.spin.x, v), (self.apps.n - 1) as f32);
                Out::Moved
            }
            Way::Lift => {
                if self.lift.x - v * PROJECT_S >= CLOSE_PX {
                    self.fly(-v);
                } else {
                    self.lift.v = -v;
                    self.lift.target = 0.0;
                }
                Out::Moved
            }
            Way::Tap => match self.at(f32::from(x), f32::from(y)) {
                Some(k) if k == self.front() => self.enter(now),
                Some(k) => {
                    self.spin.target = k as f32;
                    Out::Moved
                }
                None => Out::Leave,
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

    /// A key: Right goes to the next older card and Left back, Enter opens
    /// the one in front, Home leaves. `None` for one it doesn't take.
    pub fn key(&mut self, k: Key, now: u32) -> Option<Out> {
        if self.busy() || self.press.is_some() {
            return Some(Out::Still);
        }
        let step = match k {
            Key::Right => 1.0,
            Key::Left => -1.0,
            Key::Up | Key::Down => return Some(Out::Still),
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
}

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
        });
        self.dirty(Rect::new(0, 0, W, crate::H));
        Action::Redraw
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
            && self.lock.is_none()
            && self.standby.is_none()
            && self.notice().is_none();
        self.open_n
            .map(|(n, _)| n)
            .filter(|&n| clean && n != rp_app::system::PAGES)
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
                self.drop_warm(a);
                self.recent.forget(a);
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

    /// The front card's app, for the title bar; empty with none up.
    pub(crate) fn switcher_title(&self) -> &'static str {
        self.switch
            .as_ref()
            .and_then(|u| u.stack.apps().get(u.stack.front()))
            .and_then(|&n| rp_app::system::APPS.get(usize::from(n)))
            .copied()
            .unwrap_or("")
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
        let o = self.switch.as_mut()?.stack.tick(now);
        // (still: the home's own clock goes on)
        (o != Out::Still).then(|| self.switcher_out(o))
    }

    fn switcher_out(&mut self, o: Out) -> Action {
        match o {
            Out::Still => Action::Nothing,
            Out::Moved => Action::Redraw,
            Out::Close(n) => {
                self.drop_warm(n);
                self.recent.forget(n);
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
        }
    }

    /// A touch or key for the switcher while it is up; `None`: not its.
    pub(crate) fn switcher_input(&mut self, e: Input) -> Option<Action> {
        let now = self.now;
        let before = self.switcher_title();
        let u = self.switch.as_mut()?;
        let soft = |x, y| {
            if SOFT_LEFT.contains_point(x, y) {
                Some(Key::Home)
            } else if SOFT_RIGHT.contains_point(x, y) {
                Some(Key::Enter)
            } else {
                None
            }
        };
        let o = match e {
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
        let a = self.switcher_out(o);
        if self.switch.is_some() && self.switcher_title() != before {
            self.dirty(crate::TITLE);
        }
        Some(a)
    }
}

#[cfg(test)]
mod tests {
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
        s.pen_move(300, 300, t + 50);
        assert!((s.card(0).unwrap().rect.0 - 180.0).abs() < 0.01);
        let (mut s, t) = up(&[1, 2, 3]);
        s.pen_down(200, 400, t);
        s.pen_move(200, 310, t + 50);
        assert!((s.card(0).unwrap().rect.1 - 46.0).abs() < 0.01);
    }

    #[test]
    fn a_drag_goes_through_the_stack_and_stops_at_its_ends() {
        let (mut s, t) = up(&[1, 2, 3]);
        let (t, _) = stroke(&mut s, t, (100, 300), (400, 300), 200);
        let (t, o) = run(&mut s, t);
        assert_eq!(o, Out::Still);
        assert!(s.front() >= 1);
        let (t, _) = stroke(&mut s, t, (60, 300), (470, 300), 60);
        let (t, _) = run(&mut s, t);
        assert_eq!(s.front(), 2);
        assert_eq!(s.spin.x, 2.0);
        for _ in 0..3 {
            stroke(&mut s, t, (470, 300), (20, 300), 60);
            run(&mut s, t + 60);
        }
        assert_eq!((s.front(), s.spin.x), (0, 0.0));
    }

    #[test]
    fn flicked_up_it_closes_and_the_next_comes_forward_without_a_jump() {
        let (mut s, t) = up(&[1, 2, 3]);
        let (t, _) = stroke(&mut s, t, (240, 400), (240, 300), 60);
        let behind = s.card(1).unwrap().rect;
        let (t, o) = run(&mut s, t);
        assert_eq!(o, Out::Close(1));
        assert_eq!(s.apps(), [2, 3]);
        assert_eq!(s.card(0).unwrap().rect, behind, "it jumped");
        let (_, o) = run(&mut s, t);
        assert_eq!(o, Out::Still);
        assert_eq!(s.card(0).unwrap().rect.1, FRONT.2);
    }

    #[test]
    fn lifted_a_little_and_held_it_falls_back() {
        let (mut s, t) = up(&[1, 2]);
        s.pen_down(240, 400, t);
        s.pen_move(240, 340, t + 50);
        s.pen_up(240, 340, t + 400);
        let (_, o) = run(&mut s, t + 400);
        assert_eq!((o, s.apps().len()), (Out::Still, 2));
        assert_eq!(s.card(0).unwrap().rect.1, FRONT.2);
    }

    #[test]
    fn closing_the_oldest_then_the_last_leaves_none() {
        let (mut s, t) = up(&[1, 2]);
        s.key(Key::Right, t);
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
        assert_eq!(s.key(Key::Left, t), Some(Out::Still), "at the front");
        s.key(Key::Right, t);
        s.key(Key::Right, t);
        assert_eq!(s.key(Key::Right, t), Some(Out::Still), "at the back");
        let (t, _) = run(&mut s, t);
        s.key(Key::Left, t);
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
        assert_eq!(stroke(&mut s, t, (20, 570), (20, 570), 40).1, Out::Leave);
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

    struct Plain;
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
        // the D-pad: Down to the row, Enter; Right to Calendar, Enter
        let mut s = with_apps(&[0, 3]);
        tap(&mut s, BAR);
        s.input(Input::Key(Key::Down));
        s.input(Input::Key(Key::Enter));
        assert!(s.switcher().is_some());
        settle(&mut s);
        s.input(Input::Key(Key::Right));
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
    fn the_app_s_picture_is_kept_only_from_a_screen_with_nothing_over_it() {
        let mut s = with_apps(&[]);
        assert_eq!(s.app_shown(), None);
        s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
        s.end_opening();
        assert_eq!(s.app_shown(), Some(3));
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

    #[test]
    fn from_an_app_back_returns_to_it_and_home_leaves_for_today() {
        let up = || {
            let mut s = with_apps(&[0]);
            s.open_program_n(3, std::boxed::Box::leak(std::boxed::Box::new(Plain)));
            s.end_opening();
            assert_eq!(s.open_switcher(), Action::Redraw);
            assert_eq!(s.switcher().unwrap().card(0).unwrap().rect.2, 480.0);
            settle(&mut s);
            s.input(Input::Key(Key::Right));
            settle(&mut s);
            s
        };
        let mut s = up();
        tap(&mut s, SOFT_LEFT);
        assert_eq!(settle(&mut s), Action::OpenProgram(3));
        let mut s = up();
        s.input(Input::Key(Key::Home));
        assert!(s.switcher().is_none() && s.is_warm(3) && s.is_warm(0));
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
