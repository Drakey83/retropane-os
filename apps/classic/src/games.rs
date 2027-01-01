//! The Game widget (R1146, B with arrows): the game played last, a tap
//! plays it, the arrows go to the others that were played.
//!
//! Iterate, don't imitate (rule 0): a phone's game widget is a folder of
//! small icons or one fixed shortcut a game. Ours is one glass that starts
//! where the player left off and steps through the rest, each a whole
//! target a stylus can't miss; the cards are asked once which games are
//! there, and again only when none was and the page is come back to.

use rp_app::kit::{self, DIM, TEXT};
use rp_app::system::{GAMES, GAMES_PLAYED, PAGE_GAMES, Place};
use rp_app::{Cmd, Ctx, Frame, NetAsk, Rect, Text};

use crate::widget::Show;

/// Which of `n` is shown.
pub struct Order {
    pub n: u8,
    pub at: u8,
}

impl Order {
    /// The next one, or the one before; `round`: past an end to the other
    /// (the stylus), else there is none that way and the arrow is the
    /// page's (the D-pad, never caught in a widget).
    pub const fn step(&mut self, next: bool, round: bool) -> bool {
        if self.n < 2 {
            return false;
        }
        let end = if next { self.n - 1 } else { 0 };
        self.at = match (self.at == end, next) {
            (true, _) if !round => return false,
            (true, true) => 0,
            (true, false) => self.n - 1,
            (false, true) => self.at + 1,
            (false, false) => self.at - 1,
        };
        true
    }
}

/// The games there are, and the one shown.
pub struct Games {
    /// Those whose files are on a card (a bit each), once told.
    here: Option<u32>,
    /// Those that really started once (a bit each): the only ones offered.
    started: u32,
    /// Last played first.
    order: [u8; GAMES.len()],
    /// Which of those here is shown.
    at: u8,
    /// Its page was up at the last look.
    up: bool,
    due: bool,
    asked: bool,
}

impl Games {
    pub const NEW: Self = Self {
        here: None,
        started: 0,
        order: [0; GAMES.len()],
        at: 0,
        up: false,
        due: false,
        asked: false,
    };

    pub const fn asked(&self) -> bool {
        self.asked
    }

    /// Whether the cards are still being looked through.
    pub const fn due(&self) -> bool {
        self.due
    }

    /// Whether the shown page has it: come to, the game played last is the
    /// one shown, and the cards are asked if none was there before.
    pub fn check(&mut self, cx: &Ctx, up: bool) {
        if core::mem::replace(&mut self.up, up) || !up {
            return;
        }
        self.due |= self.here.is_none_or(|h| h == 0);
        self.at = 0;
        let mut b = [0u8; GAMES.len() * 4];
        let _ = rp_app::menu::load(cx, GAMES_PLAYED, &mut b);
        let when = |g: u8| {
            let b = b.as_chunks::<4>().0;
            b.get(usize::from(g)).map_or(0, |b| u32::from_le_bytes(*b))
        };
        self.started = 0;
        for (g, o) in (0u8..).zip(&mut self.order) {
            *o = g;
            self.started |= u32::from(when(g) != 0) << g;
        }
        self.order
            .sort_unstable_by_key(|&g| (core::cmp::Reverse(when(g)), g));
    }

    /// The question for the cards, if one is due.
    pub fn ask(&mut self) -> Option<NetAsk> {
        if !core::mem::take(&mut self.due) {
            return None;
        }
        self.asked = true;
        Some(NetAsk {
            what: b"CARDGAMES",
            arg: Text::of(b"0 0 "),
        })
    }

    /// Its answer: whether the widget looks another way. The first line is
    /// "still looking, programs, then a 1 (SD) or 2 (CF) a game there".
    pub fn answer(&mut self, ok: bool, body: &[u8]) -> bool {
        self.asked = false;
        if !ok {
            return false;
        }
        let head = body.split(|&c| c == b'\n').next().unwrap_or(b"");
        let mut words = head.split(|&c| c == b' ');
        let looking = words.next() == Some(b"1");
        let here = (0..GAMES.len())
            .zip(words.skip(1))
            .filter(|(_, w)| matches!(*w, b"1" | b"2"))
            .fold(0, |m, (g, _)| m | 1 << g);
        self.due = looking;
        let new = (!looking || here != 0).then_some(here);
        let was = self.here;
        self.here = new.or(was);
        self.at = self.at.min(self.count().saturating_sub(1));
        self.here != was
    }

    /// Those to step through.
    fn list(&self) -> impl Iterator<Item = u8> + '_ {
        let here = self.here.unwrap_or(0) & self.started;
        self.order
            .iter()
            .copied()
            .filter(move |g| here >> g & 1 == 1)
    }

    pub fn count(&self) -> u8 {
        self.list().count() as u8
    }

    pub const fn at(&self) -> u8 {
        self.at
    }

    /// Whether the cards have been looked through.
    pub const fn told(&self) -> bool {
        self.here.is_some()
    }

    pub fn shown(&self) -> Option<u8> {
        self.list().nth(usize::from(self.at))
    }

    /// The next one, or the one before ([`Order::step`]).
    pub fn step(&mut self, next: bool, round: bool) -> bool {
        let mut o = Order {
            n: self.count(),
            at: self.at,
        };
        let moved = o.step(next, round);
        self.at = o.at;
        moved
    }

    /// Where a tap goes: the game, or the Games page, where one is added.
    pub fn opens(&self) -> Place {
        self.shown().map_or(Place::Page(PAGE_GAMES), Place::Game)
    }
}

/// The Game widget's arrows: their width; they reach the glass's edges.
const ARROW_W: u16 = 56;

/// The game shown, "Tap to play" under it; with others, the arrows to them
/// and a dot each.
pub fn draw(f: &mut Frame, cx: &Ctx, r: Rect, show: &Show, key: &mut dyn FnMut(Rect, u8)) {
    let g = show.games;
    let on = g.shown();
    let n = GAMES.len();
    let own = on.and_then(|g| show.game_pics.get(usize::from(g)).copied().flatten());
    if let Some(pic) = own.or(show.game_pics[n]) {
        let x = r.x + r.w.saturating_sub(pic.w) / 2;
        if on.is_some() {
            // (they are native games: R1459)
            let feet = i32::from(r.y) + 80;
            kit::sunrise(f, cx, kit::Rise::Icon48, r.x + r.w / 2, feet);
        }
        f.push(Cmd::Pic {
            x,
            // (its feet where they are at any size, clear of the name)
            y: (r.y + 90 - pic.h.min(90)) as i16,
            pic,
        });
    }
    let (name, under): (&[u8], &[u8]) = match on {
        Some(g) => (GAMES[usize::from(g)].as_bytes(), b"Tap to play"),
        None if g.told() => (b"Games", b"Tap to pick one"),
        None => (b"Games", b"Looking on the cards"),
    };
    // (as large as it fits between the arrows)
    let room = r.w - if g.count() > 1 { 2 * ARROW_W } else { 24 };
    let font = [cx.fonts.title, cx.fonts.ui, cx.fonts.label];
    let fits = font.into_iter().find(|t| t.width(name) <= room);
    kit::centred(f, r, r.y + 118, fits.unwrap_or(cx.fonts.label), TEXT, name);
    kit::centred(f, r, r.y + 146, cx.fonts.ui, DIM, under);
    if g.count() < 2 {
        return;
    }
    for (k, x) in [(0u8, r.x), (1, r.right() - ARROW_W)] {
        // a chevron, two strokes of slanting pieces
        let (mid, y) = (
            x + if k == 0 { 12 } else { ARROW_W - 23 },
            r.y + r.h / 2 - 11,
        );
        for i in 0..22u16 {
            let far = i.abs_diff(11).min(10);
            let dx = if k == 0 { far } else { 10 - far };
            crate::home::ink(f, cx, false, Rect::new(mid + dx, y + i, 4, 1));
        }
        key(Rect::new(x, r.y, ARROW_W, r.h), k);
    }
    // (as large as each other, the others fainter: the picked picture)
    let n = u16::from(g.count());
    let x = r.x + (r.w - (n * 12 - 6)) / 2;
    for k in 0..n {
        let d = Rect::new(x + k * 12, r.bottom() - 14, 6, 6);
        if k == u16::from(g.at()) {
            crate::home::ink(f, cx, false, Rect::new(d.x + 1, d.y, 4, 6));
            crate::home::ink(f, cx, false, Rect::new(d.x, d.y + 1, 6, 4));
        } else {
            let c = if cx.look.light {
                0x701A_1F29
            } else {
                0x70FF_FFFF
            };
            f.tint(Rect::new(d.x + 1, d.y, 4, 6), c);
            f.tint(Rect::new(d.x, d.y + 1, 1, 4), c);
            f.tint(Rect::new(d.x + 5, d.y + 1, 1, 4), c);
        }
    }
}
