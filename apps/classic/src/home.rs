//! The desktop itself (R811, R1146): its pages of icons and widgets, how
//! they are put in order by hand, and what is kept.
//!
//! Iterate, don't imitate (rule 0): the iPhone and Android enter an edit
//! mode and drag; the D-pad was never thought of. Ours designs the D-pad's
//! way first (pick up, arrows, put down, or Cancel and it is back) and the
//! stylus does the same thing with the same undo. What makes room moves on
//! the ring's own spring, from wherever it is at the speed it has, and at
//! rest nothing is drawn.

use super::*;
use crate::grid::{CH, COLS, CW, OWN, Size, Tile};
use crate::widget::{Kind, Show};
use rp_app::dials::DIALS;
use rp_ring::motion::Spring;

/// A cell, in pixels: a page is exactly its window.
const _: () = assert!(CW == W / COLS as u16 && CH == VIEW.h / grid::ROWS as u16);
/// An arrow's step with an icon off the grid (px).
const STEP: u16 = 12;
/// The Add list's rows at once: more turn over under them.
const ADD_AT_ONCE: usize = 14;

/// The glow round what is chosen or carried.
const GLOW: Argb = keep(0xFF5A_C8FF);

/// The cells `t` takes, on the screen.
fn cells(t: &Tile) -> Rect {
    if let Some((x, y)) = t.free() {
        return Rect::new(x, VIEW.y + y, CW, CH);
    }
    let (w, h) = t.size.cells();
    Rect::new(
        u16::from(t.at % COLS) * CW,
        VIEW.y + u16::from(t.at / COLS) * CH,
        u16::from(w) * CW,
        u16::from(h) * CH,
    )
}

/// A widget's glass in its cells.
fn glass(c: Rect) -> Rect {
    Rect::new(c.x + 6, c.y + 5, c.w - 12, c.h - 10)
}

/// Where a thing is on the screen (its cells' top left), on its springs.
type At = (Spring, Spring);

fn at(r: Rect) -> At {
    (Spring::at(f32::from(r.x)), Spring::at(f32::from(r.y)))
}

/// A spring's pixel, never off the screen's top or left.
fn px(s: &Spring) -> u16 {
    (s.x + 0.5).clamp(0.0, 640.0) as u16
}

/// The shown page's things on their way to their cells.
pub struct Glide {
    at: [At; grid::CELLS],
    /// The carried thing's own place, and how far it is lifted (0 to 1).
    hand: At,
    up: Spring,
    /// The thing just put down, drawn over the others until it is there.
    top: Option<u8>,
    ms: Option<u32>,
    /// Something is still moving.
    on: bool,
}

impl Glide {
    pub const NONE: Self = Self {
        at: [(Spring::at(0.0), Spring::at(0.0)); grid::CELLS],
        hand: (Spring::at(0.0), Spring::at(0.0)),
        up: Spring::at(0.0),
        top: None,
        ms: None,
        on: false,
    };

    /// Everything of `d` where it belongs.
    fn rest(&mut self, d: &Desk) {
        self.rest_at(d.tiles().iter().map(cells));
    }

    fn rest_at(&mut self, places: impl Iterator<Item = Rect>) {
        for (a, c) in self.at.iter_mut().zip(places) {
            *a = at(c);
        }
        (self.top, self.on, self.ms) = (None, false, None);
    }

    /// Everything of `d` sent to where it belongs.
    fn aim(&mut self, d: &Desk, still: bool) {
        self.aim_at(d.tiles().iter().map(cells), still);
    }

    fn aim_at(&mut self, places: impl Iterator<Item = Rect>, still: bool) {
        for (a, c) in self.at.iter_mut().zip(places) {
            (a.0.target, a.1.target) = (f32::from(c.x), f32::from(c.y));
        }
        if !self.on {
            (self.on, self.ms) = (true, None);
        }
        if still {
            self.end();
        }
    }

    /// The carried thing sent to `c`, lifted or put down.
    fn send(&mut self, c: Rect, up: bool) {
        (self.hand.0.target, self.hand.1.target) = (f32::from(c.x), f32::from(c.y));
        self.up.target = f32::from(u8::from(up));
    }

    fn all(&mut self) -> impl Iterator<Item = &mut Spring> {
        self.at
            .iter_mut()
            .chain(core::iter::once(&mut self.hand))
            .flat_map(|a| [&mut a.0, &mut a.1])
            .chain(core::iter::once(&mut self.up))
    }

    /// Everything there at once (no motion).
    fn end(&mut self) {
        for s in self.all() {
            *s = Spring::at(s.target);
        }
        (self.top, self.on) = (None, false);
    }

    /// One step; whether it goes on.
    fn step(&mut self, ms: u32) -> bool {
        if !self.on {
            return false;
        }
        let dt = ms.wrapping_sub(self.ms.unwrap_or(ms));
        self.ms = Some(ms);
        let mut on = false;
        for s in self.all() {
            s.step(dt);
            // Under half a pixel and slow: there (nothing left to see).
            if (s.x - s.target).abs() < 0.02 && s.v.abs() < 1.0
                || (s.target > 1.0 && (s.x - s.target).abs() < 0.5 && s.v.abs() < 12.0)
            {
                *s = Spring::at(s.target);
            }
            on |= !s.resting() || s.x != s.target;
        }
        if !on {
            self.end();
        }
        on
    }

    /// Whether it still moves.
    pub const fn moving(&self) -> bool {
        self.on
    }
}

/// A thing in the hand.
#[derive(Clone, Copy, Debug)]
pub struct Moving {
    /// It, at the cell it would land in on the page shown.
    pub tile: Tile,
    /// Its number on the page shown, while `fits`.
    pub k: u8,
    /// Where it came from: the page, as it was, and its number there.
    pub from: (u8, Desk, u8),
    /// The page shown without its moves.
    base: Desk,
    /// The stylus's place on it (`None`: the arrows carry it).
    pub grab: Option<(i32, i32)>,
    /// There is room for it here.
    pub fits: bool,
}

/// The widget chosen and the key of its strip the D-pad is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Chosen {
    pub k: u8,
    pub key: u8,
}

/// A key of the strip beside a chosen widget (Vista's: close, size, grip).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StripKey {
    Remove,
    Options,
    Size,
    Grip,
}

/// The gallery (3A): the widget shown, its size, and whether the D-pad is
/// on the sizes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Gallery {
    pub on: u8,
    pub size: u8,
    pub sizes: bool,
    /// Add found no room on any page.
    pub full: bool,
}

/// Widgets on one page of the gallery.
const SHELF: u8 = 4;

impl Gallery {
    pub const fn new() -> Self {
        Self {
            on: 0,
            size: 0,
            sizes: false,
            full: false,
        }
    }

    pub fn kind(&self) -> Kind {
        Kind::ALL[usize::from(self.on) % Kind::ALL.len()]
    }

    /// Widget `on` shown, at the size it was seen in.
    pub fn show(&mut self, on: u8) {
        self.on = on.min(Kind::ALL.len() as u8 - 1);
        let sizes = self.kind().sizes();
        self.size = sizes.iter().position(|&s| s == Size::Small).unwrap_or(0) as u8;
        self.full = false;
    }

    /// The gallery's page turned.
    pub fn turn(&mut self, dir: i32) {
        let n = Kind::ALL.len().div_ceil(usize::from(SHELF)) as i32;
        let p = (i32::from(self.on / SHELF) + dir).rem_euclid(n);
        self.show(p as u8 * SHELF);
    }

    fn key(&mut self, k: Key) {
        let (col, row) = (self.on % 2, self.on % SHELF / 2);
        let last = Kind::ALL.len() as u8 - 1;
        if self.sizes {
            let n = self.kind().sizes().len() as u8;
            match k {
                Key::Left => self.size = self.size.saturating_sub(1),
                Key::Right => self.size = (self.size + 1).min(n - 1),
                Key::Up => self.sizes = false,
                _ => {}
            }
            return;
        }
        match k {
            Key::Left if col == 1 => self.show(self.on - 1),
            // (the far column of the page before)
            Key::Left if self.on >= SHELF => self.show(self.on - 3),
            Key::Right if col == 0 && self.on < last => self.show(self.on + 1),
            Key::Right if self.on - self.on % SHELF + SHELF <= last => self.show(self.on + 3),
            Key::Up if row == 1 => self.show(self.on - 2),
            Key::Down if row == 0 && self.on + 2 <= last => self.show(self.on + 2),
            Key::Down => self.sizes = true,
            _ => {}
        }
    }
}

/// The dots' place on the bar, between the softkeys: a tap opens the page
/// wall (2B).
pub const DOTS: Rect = Rect::new(168, VIEW.y + VIEW.h, 144, 40);

/// The page wall (2B): every page small, put in order by hand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wall {
    /// The place the D-pad is on: a page, or the new one past the last.
    pub on: u8,
    /// A page in the hand, by its place when it was lifted; `on` is where
    /// it would go.
    pub from: Option<u8>,
    /// The stylus's place on it (`None`: the arrows carry it).
    pub grab: Option<(i16, i16)>,
}

impl Wall {
    /// Where page `p` stands while the one lifted would go to `on`.
    fn place(&self, p: u8) -> u8 {
        match self.from {
            Some(from) if p == from => self.on,
            Some(from) if from < p && p <= self.on => p - 1,
            Some(from) if self.on <= p && p < from => p + 1,
            _ => p,
        }
    }
}

/// Small page `k` of `n` (the new one counted): two by two, then three
/// across.
fn small(k: u8, n: u8) -> Rect {
    let k = u16::from(k);
    if n <= 4 {
        Rect::new(38 + k % 2 * 228, 104 + k / 2 * 240, 176, 188)
    } else {
        Rect::new(15 + k % 3 * 155, 116 + k / 3 * 226, 140, 158)
    }
}

/// Small page `c`'s name under it, clear of its glass (the shell gives a
/// word on the wallpaper its glow).
fn name_on_wall(f: &mut Frame, cx: &Ctx, c: Rect, s: &[u8]) {
    let font = cx.fonts.ui;
    let x = c.x + c.w.saturating_sub(font.width(s)) / 2;
    // (twice as strong a glow, as Today's section names have, R1191: a lone
    // figure read 2.8 to 1 on white with the shell's own)
    let start = f.len();
    f.text(x, c.bottom() + 26, font.glow.unwrap_or(font), WHITE, s);
    f.glow_twice(start);
}

/// A key with words.
fn word_key(f: &mut Frame, cx: &Ctx, r: Rect, s: &[u8], on: bool) {
    kit::key(f, cx, r, if on { KeyState::On } else { KeyState::Rest });
    let c = if on { WHITE } else { TEXT };
    kit::centred(f, r, r.y + r.h / 2 + 7, cx.fonts.ui, c, s);
}

/// The X on `r`.
/// A key's drawn mark, in the words' own ink: a drawn shape in their color
/// is made fainter on the light glass, and read as a key that can't be
/// pressed. White on a lit key, in both looks.
pub(super) fn ink(f: &mut Frame, cx: &Ctx, lit: bool, r: Rect) {
    let c = if cx.look.light && !lit { DARK } else { WHITE };
    f.tint(r, c);
}

/// The light look's words.
const DARK: Argb = kit::keep(0xFF1A_1F29);

fn cross(f: &mut Frame, cx: &Ctx, lit: bool, r: Rect) {
    let (x, y) = (r.x + r.w / 2 - 6, r.y + r.h / 2 - 6);
    for k in 0..12u16 {
        ink(f, cx, lit, Rect::new(x + k, y + k, 2, 2));
        ink(f, cx, lit, Rect::new(x + 11 - k, y + k, 2, 2));
    }
}

/// The glow round `r`, `lit` of it (0 to 1: it comes and goes as a thing
/// is lifted and put down, never at once).
fn chosen_glow(f: &mut Frame, r: Rect, lit: f32) {
    for (k, a) in (0u16..).zip([255.0f32, 192.0, 96.0]) {
        let a = ((a * lit) as u32) << 24;
        f.push(Cmd::Outline {
            r: Rect::new(r.x - k, r.y - k, r.w + 2 * k, r.h + 2 * k),
            color: keep(GLOW & 0x00FF_FFFF | a),
        });
    }
}

/// The page a new Classic starts with, or an arrangement from before the
/// grid: the weather and music first, then the icons in order; what has no
/// room is given to `over`.
pub fn first_page(
    weather: Option<Size>,
    column: bool,
    music: bool,
    ids: &[u8],
    mut over: impl FnMut(u8),
) -> Desk {
    let mut d = Desk::EMPTY;
    let widget = |d: &mut Desk, kind: Kind, size, at| {
        let t = Tile {
            at,
            size,
            ..Tile::icon(kind.id())
        };
        if let Some((e, _)) = d.entered(t) {
            *d = e;
        }
    };
    if column {
        // W3's column: four tiles down the right.
        for (r, k) in (0u8..).zip([Kind::Weather, Kind::Next, Kind::Tasks, Kind::Owner]) {
            widget(&mut d, k, Size::One, r * COLS + 3);
        }
    }
    let mut row = 0;
    if let Some(s) = weather {
        widget(&mut d, Kind::Weather, s, 0);
        row = s.cells().1;
    }
    if music {
        // (under the icons beside the column, which is four rows)
        widget(
            &mut d,
            Kind::Music,
            Size::Strip,
            if column { 4 } else { row } * COLS,
        );
    }
    for &id in ids {
        if d.add(Tile::icon(id)).is_none() {
            over(id);
        }
    }
    d
}

impl Classic {
    // ---- the pages ----

    /// The page shown.
    pub(super) fn desk(&self) -> &Desk {
        &self.desks[usize::from(self.at)]
    }

    fn page(&self, p: u8) -> &Desk {
        &self.desks[usize::from(p)]
    }

    fn on_main(&self) -> bool {
        self.at == self.main
    }

    /// The page `dir` of the one shown, if there is one.
    pub(super) fn beside(&self, dir: i32) -> Option<u8> {
        let p = i32::from(self.at) + dir;
        (p >= 0 && p < i32::from(self.pages)).then_some(p as u8)
    }

    /// Whether an empty page waits past the last (2A, "there is always one
    /// more"): never two of them.
    pub(super) fn one_more(&self) -> bool {
        usize::from(self.pages) < PAGES && !self.page(self.pages - 1).tiles().is_empty()
    }

    /// The page `dir` of the one shown, the empty one past the last made
    /// as it is come to. Left empty it goes ([`Self::prune`]), and it is
    /// never kept.
    fn next_page(&mut self, dir: i32) -> Option<u8> {
        if dir > 0 && self.at + 1 == self.pages && self.one_more() {
            self.insert_page(self.pages);
        }
        self.beside(dir)
    }

    /// Page `p` shown, sliding in from its side.
    pub(super) fn show_page(&mut self, p: u8) {
        if p == self.at {
            return;
        }
        let w = i32::from(W);
        let from = if p > self.at { w } else { -w };
        self.at = p;
        self.fsel = None;
        self.chosen = None;
        let d = *self.desk();
        self.glide.rest(&d);
        self.slide_from(from);
    }

    /// The shown page slid to rest from `off` (there at once where motion
    /// is off).
    fn slide_from(&mut self, off: i32) {
        self.turn =
            (off != 0 && self.sys.motion.moves(rp_app::system::Cause::Hand)).then_some(Turn {
                off,
                from: off,
                t0: None,
                pen: None,
            });
    }

    /// One step of a slide to rest; whether it goes on.
    fn turn_step(&mut self, ms: u32) -> bool {
        let Some(t) = self.turn.as_mut() else {
            return false;
        };
        if t.pen.is_some() {
            return false;
        }
        let gone = ms.wrapping_sub(*t.t0.get_or_insert(ms)).min(TURN_MS);
        // Ease out: the cube of what is left.
        let (left, span) = ((TURN_MS - gone) as i32, TURN_MS as i32);
        t.off = t.from * left / span * left / span * left / span;
        if t.off == 0 {
            self.turn = None;
        }
        true
    }

    /// An empty page made at place `p`, nothing shown changed.
    pub(super) fn insert_page(&mut self, p: u8) {
        let (n, i) = (usize::from(self.pages), usize::from(p));
        self.desks.copy_within(i..n, i + 1);
        self.desks[i] = Desk::EMPTY;
        self.pages += 1;
        self.main += u8::from(self.main >= p);
        self.at += u8::from(self.at >= p);
        if let Some(m) = self.moving.as_mut() {
            m.from.0 += u8::from(m.from.0 >= p);
        }
    }

    /// Page `p` (a side page) gone; when it was shown, the one beside it
    /// toward the main page comes in.
    fn remove_page(&mut self, p: u8) {
        if p == self.main || p >= self.pages {
            return;
        }
        if p == self.at {
            let to = if p < self.main { p + 1 } else { p - 1 };
            self.show_page(to);
        }
        let i = usize::from(p);
        self.desks.copy_within(i + 1..usize::from(self.pages), i);
        self.pages -= 1;
        self.main -= u8::from(self.main > p);
        self.at -= u8::from(self.at > p);
    }

    /// Every side page left empty and not shown gone: none is left to
    /// clear up.
    fn prune(&mut self) {
        let mut p = self.pages;
        while p > 0 {
            p -= 1;
            if p != self.at && self.page(p).tiles().is_empty() {
                self.remove_page(p);
            }
        }
    }

    /// `t` put on the page shown, else the first after it with room, else
    /// the one past the last; that page shown. `None`: no room anywhere.
    fn put(&mut self, t: Tile) -> Option<u8> {
        for p in self.at..PAGES as u8 {
            if p == self.pages {
                self.insert_page(p);
            }
            if let Some(k) = self.desks[usize::from(p)].add(t) {
                self.show_page(p);
                let d = *self.desk();
                self.glide.rest(&d);
                self.changed = true;
                return Some(k);
            }
        }
        None
    }

    /// Whether `id` has an icon on any page.
    fn has_icon(&self, id: u8) -> bool {
        let pages = &self.desks[..usize::from(self.pages)];
        pages.iter().any(|d| d.find(id).is_some())
    }

    /// Thing `k` of the page shown taken off; the others stay put.
    pub(super) fn take(&mut self, k: u8) {
        let id = self.desk().tiles().get(usize::from(k)).map(|t| t.id);
        self.desks[usize::from(self.at)].remove(k);
        let own = id.filter(|id| id & OWN != 0 && !self.has_icon(*id));
        let own = own.and_then(|id| mine::shown(&self.own, &self.mine, id));
        if let Some(k) = own.and_then(|k| k.checked_sub(MINE)) {
            self.mine.deleted(k);
        }
        let d = *self.desk();
        self.glide.rest(&d);
        (self.fsel, self.chosen) = (None, None);
        self.changed = true;
    }

    // ---- moving a thing ----

    /// Thing `k` of the page shown picked up, by the stylus at `pen` or
    /// for the arrows.
    pub(super) fn lift(&mut self, k: u8, pen: Option<(u16, u16)>) {
        let d = *self.desk();
        let Some(&tile) = d.get(k) else { return };
        let c = cells(&tile);
        self.glide.rest(&d);
        self.glide.hand = at(c);
        self.glide.send(c, true);
        self.moving = Some(Moving {
            tile,
            k,
            from: (self.at, d, k),
            base: d,
            grab: pen.map(|(x, y)| (i32::from(x) - i32::from(c.x), i32::from(y) - i32::from(c.y))),
            fits: true,
        });
        (self.menu, self.chosen, self.fsel, self.press) = (Menu::None, None, None, None);
        self.aim();
    }

    /// The shown page's things sent to their cells.
    fn aim(&mut self) {
        let d = *self.desk();
        self.glide
            .aim(&d, !self.sys.motion.moves(rp_app::system::Cause::Hand));
    }

    /// The page shown worked out again with the carried thing at its cell.
    fn land(&mut self) {
        let Some(mut m) = self.moving else { return };
        let i = usize::from(self.at);
        if self.at == m.from.0 && m.tile.free().is_some() {
            self.desks[i] = m.base.let_go(m.k, m.tile);
            m.fits = true;
        } else if self.at == m.from.0 {
            match m.base.moved(m.k, m.tile.at) {
                Some(d) => self.desks[i] = d,
                // no room for that: where it last could be
                None => m.tile.at = self.desks[i].get(m.k).map_or(0, |t| t.at),
            }
            m.fits = true;
        } else {
            let on = m.base.entered(m.tile);
            m.fits = on.is_some();
            (self.desks[i], m.k) = on.unwrap_or((m.base, 0));
        }
        self.moving = Some(m);
        self.aim();
    }

    /// The carried thing sent to the stylus at `x`, `y`, and to the cell
    /// it is over.
    fn carry_to(&mut self, x: u16, y: u16) {
        let Some(m) = self.moving.as_mut() else {
            return;
        };
        let Some((gx, gy)) = m.grab else { return };
        let c = cells(&m.tile);
        let hx = (i32::from(x) - gx).clamp(0, i32::from(W - c.w)) as u16;
        let hy =
            (i32::from(y) - gy).clamp(i32::from(VIEW.y), i32::from(VIEW.bottom() - c.h)) as u16;
        self.glide.hand = at(Rect::new(hx, hy, c.w, c.h));
        if self.free && !m.tile.widget() {
            // (off the grid: where it is, exactly)
            m.tile.let_go(hx, hy - VIEW.y);
            return self.land();
        }
        // (over a cell once half way on it)
        let cell = m.tile.size.near(
            i32::from((hx + CW / 2) / CW),
            i32::from((hy - VIEW.y + CH / 2) / CH),
        );
        if cell != m.tile.at || !m.fits {
            m.tile.at = cell;
            self.land();
        }
    }

    /// The carried thing to the page `dir` of this one, a page made for it
    /// if none is there; `false` where there is none and can be none.
    fn carry(&mut self, dir: i32) -> bool {
        let Some(m) = self.moving else { return false };
        let to = match self.beside(dir) {
            Some(p) => p,
            None => {
                // (a side page's only thing would leave it to be made again)
                let alone = !self.on_main() && self.desk().tiles().len() == 1;
                if alone || usize::from(self.pages) == PAGES {
                    return false;
                }
                let p = if dir < 0 { 0 } else { self.pages };
                self.insert_page(p);
                p
            }
        };
        // The page left as it is without the thing.
        self.desks[usize::from(self.at)] = self.without();
        self.show_page(to);
        let back = to == self.moving.map_or(to, |m| m.from.0);
        let base = if back { m.from.1 } else { *self.desk() };
        if let Some(m) = self.moving.as_mut() {
            (m.base, m.k) = (base, if back { m.from.2 } else { 0 });
            if m.grab.is_none() {
                // The arrows: in at the side it came over, on its row.
                let c = if dir > 0 { 0 } else { i32::from(COLS) };
                m.tile.at = m.tile.size.near(c, i32::from(m.tile.at / COLS));
                if let Some((_, y)) = m.tile.free() {
                    m.tile.let_go(if dir > 0 { 0 } else { W }, y);
                }
            }
        }
        self.desks[usize::from(to)] = base;
        self.glide.rest(&base);
        self.land();
        if let Some(m) = self.moving
            && m.grab.is_none()
        {
            let c = cells(&m.tile);
            self.glide.hand = at(c);
            self.glide.send(c, true);
        }
        true
    }

    /// The page shown without the thing carried over it.
    fn without(&self) -> Desk {
        let Some(m) = self.moving else {
            return *self.desk();
        };
        let mut d = m.base;
        if self.at == m.from.0 {
            d.remove(m.from.2);
        }
        d
    }

    /// The carried thing put down where it would land, or (with no room)
    /// back where it came from.
    fn put_down(&mut self) {
        let Some(m) = self.moving else { return };
        if !m.fits {
            return self.put_back();
        }
        self.moving = None;
        if self.at != m.from.0 || *self.desk() != m.from.1 {
            self.changed = true;
            if !m.tile.widget() {
                // (a move by hand turns Auto arrange off, as XP)
                self.auto = false;
                self.arrange = Arrange::Placed;
            }
        }
        self.settle(m);
    }

    /// The carried thing back where it came from, and everything with it.
    pub(super) fn put_back(&mut self) {
        let Some(m) = self.moving.take() else { return };
        if self.at != m.from.0 {
            self.desks[usize::from(self.at)] = m.base;
        }
        self.desks[usize::from(m.from.0)] = m.from.1;
        self.show_page(m.from.0);
        self.settle(Moving { k: m.from.2, ..m });
    }

    /// Thing `m.k` of the page shown gliding down into its cells.
    fn settle(&mut self, m: Moving) {
        if let Some(t) = self.desk().get(m.k) {
            let c = cells(t);
            self.glide.send(c, false);
            self.glide.top = Some(m.k);
            // its own number starts from the hand's place
            self.glide.at[usize::from(m.k)] = at(c);
            if m.grab.is_none() {
                self.fsel = Some(HomeHit::Tile(m.k));
            }
        }
        self.edge = None;
        self.aim();
    }

    /// The arrows with a thing in the hand.
    fn move_key(&mut self, k: Key) -> Reply {
        let Some(m) = self.moving else {
            return Reply::Nothing;
        };
        let (w, h) = m.tile.size.cells();
        let (c, r) = (m.tile.at % COLS, m.tile.at / COLS);
        let (dc, dr): (i32, i32) = match k {
            Key::Left => (-1, 0),
            Key::Right => (1, 0),
            Key::Up => (0, -1),
            Key::Down => (0, 1),
            Key::Enter | Key::SoftLeft => {
                self.put_down();
                return Reply::Animate;
            }
            Key::SoftRight => {
                self.put_back();
                return Reply::Animate;
            }
            Key::App => return Reply::Nothing,
        };
        if self.free && !m.tile.widget() {
            return self.move_free(m, dc, dr);
        }
        // Over the page's edge: to the page there, one made past the last
        // (and before the first only from its first cell, so Left on a row
        // never makes one by accident).
        if dc < 0 && c == 0 && (self.beside(-1).is_some() || r == 0) || dc > 0 && c + w == COLS {
            return if self.carry(dc) {
                Reply::Animate
            } else {
                Reply::Nothing
            };
        }
        // The next cell that way it can be in.
        let (mut c, mut r) = (i32::from(c) + dc, i32::from(r) + dr);
        while c >= 0
            && r >= 0
            && c + i32::from(w) <= i32::from(COLS)
            && r + i32::from(h) <= i32::from(grid::ROWS)
        {
            let to = m.tile.size.near(c, r);
            if let Some(m) = self.moving.as_mut() {
                m.tile.at = to;
            }
            self.land();
            let Some(n) = self.moving else { break };
            if n.tile.at == to {
                self.glide.send(cells(&n.tile), true);
                self.aim();
                return Reply::Animate;
            }
            (c, r) = (c + dc, r + dr);
        }
        Reply::Nothing
    }

    /// An arrow with an icon in the hand and the grid off: a step that way,
    /// on to the page there from its edge.
    fn move_free(&mut self, mut m: Moving, dc: i32, dr: i32) -> Reply {
        let c = cells(&m.tile);
        let (x, y) = (i32::from(c.x), i32::from(c.y - VIEW.y));
        if dc < 0 && x == 0 && (self.beside(-1).is_some() || y == 0) || dc > 0 && c.right() == W {
            return if self.carry(dc) {
                Reply::Animate
            } else {
                Reply::Nothing
            };
        }
        let step = i32::from(STEP);
        m.tile
            .let_go((x + dc * step).max(0) as u16, (y + dr * step).max(0) as u16);
        self.moving = Some(m);
        self.land();
        self.glide.send(cells(&m.tile), true);
        self.aim();
        Reply::Animate
    }

    /// The D-pad over the page's edge (Launcher3's rule: the row is kept),
    /// or `false` where something is still that way, or no page.
    fn key_turn(&mut self, dir: i32) -> bool {
        let row = match self.fsel {
            Some(HomeHit::Tile(k)) => {
                let Some(t) = self.desk().get(k) else {
                    return false;
                };
                let (r, c) = (t.at / COLS, cells(t));
                let more = self.desk().tiles().iter().any(|t| {
                    let o = cells(t);
                    let level = o.y < c.bottom() && c.y < o.bottom();
                    let past = if dir > 0 {
                        o.x >= c.right()
                    } else {
                        o.right() <= c.x
                    };
                    level && past && self.there(t.id)
                });
                if more {
                    return false;
                }
                Some(r)
            }
            _ => None,
        };
        let Some(to) = self.next_page(dir) else {
            return false;
        };
        self.show_page(to);
        if self.desk().tiles().is_empty() {
            self.fsel = Some(HomeHit::NewWidget);
        } else if let Some(row) = row {
            // The nearest row's thing at the side come in by.
            let far = |t: &Tile| {
                let c = t.at % COLS;
                let c = if dir > 0 {
                    c
                } else {
                    COLS - c - t.size.cells().0
                };
                let (r, h) = (t.at / COLS, t.size.cells().1);
                (
                    r.saturating_sub(row).max((row + 1).saturating_sub(r + h)),
                    c,
                )
            };
            let near = (0u8..)
                .zip(self.desk().tiles())
                .filter(|(_, t)| self.there(t.id))
                .min_by_key(|(_, t)| far(t));
            self.fsel = near.map(|(k, _)| HomeHit::Tile(k));
        }
        true
    }

    /// The stylus's stroke at `x` leading the page: 1:1 with one beside it,
    /// a third as far with none.
    fn turn_to_pen(&mut self, x: u16, ms: u32) {
        let Some(Turn {
            pen: Some((x0, ax, at)),
            ..
        }) = self.turn
        else {
            return;
        };
        let d = i32::from(x) - i32::from(x0);
        let off = match self.next_page(if d < 0 { 1 } else { -1 }) {
            Some(_) => d,
            None => d / 3,
        };
        let back = if ms.wrapping_sub(at) > 40 {
            (x, ms)
        } else {
            (ax, at)
        };
        self.turn = Some(Turn {
            off,
            from: off,
            t0: None,
            pen: Some((x0, back.0, back.1)),
        });
    }

    /// The stylus let go at `x`: on to the page beside it past
    /// [`TURN_PX`] or flicked, else back.
    fn turn_let_go(&mut self, x: u16, ms: u32) {
        let Some(Turn {
            off,
            pen: Some((_, ax, at)),
            ..
        }) = self.turn
        else {
            return;
        };
        let dir = if off < 0 { 1 } else { -1 };
        let v = (i32::from(x) - i32::from(ax)) * 1000 / ms.wrapping_sub(at).max(1) as i32;
        let on = if v.abs() >= FLICK {
            (v < 0) == (off < 0)
        } else {
            off.abs() >= TURN_PX
        };
        let mut rest = off;
        if on && let Some(p) = self.beside(dir) {
            self.show_page(p);
            rest = off + dir * i32::from(W);
        }
        self.slide_from(rest);
    }

    // ---- what changes the arrangement ----

    /// Every page's icons in the order chosen.
    fn sort_all(&mut self) {
        let (by, uses) = (self.arrange, self.uses);
        if by == Arrange::Placed {
            return;
        }
        let (own, mine) = (&self.own, &self.mine);
        let first = |id: u8| match by {
            Arrange::Placed | Arrange::Name => 0,
            Arrange::Type if id & OWN != 0 => Group::Game as u8,
            Arrange::Type => ITEMS[usize::from(id)].kind as u8,
            // (the shell counts how often a game was played, not we)
            Arrange::Used => 255 - uses.get(usize::from(id)).unwrap_or(&0),
        };
        let name = |id| mine::shown(own, mine, id).map(|k| item(mine, k).1);
        for d in &mut self.desks[..usize::from(self.pages)] {
            d.sort(|a, b| {
                let (na, nb) = (name(a), name(b));
                let low = |n: &Option<Text<40>>| n.is_none();
                let words = |n: &Option<Text<40>>| n.unwrap_or(Text::EMPTY);
                (first(a), low(&na))
                    .cmp(&(first(b), low(&nb)))
                    .then_with(|| by_name(words(&na).get(), words(&nb).get()))
            });
        }
        let d = *self.desk();
        self.glide.rest(&d);
    }

    fn restore_defaults(&mut self) {
        (self.pages, self.at, self.main, self.turn) = (1, 0, 0, None);
        self.desks[0] = first_page(Some(Size::Wide), false, true, &DEFAULT_DESK, |_| ());
        self.arrange = Arrange::Placed;
        (self.auto, self.free) = (false, false);
        // (the games put on it again)
        (self.own, self.mine.news) = ([0; OWN_MOST], true);
        let d = *self.desk();
        self.glide.rest(&d);
        self.changed = true;
    }

    /// Item `id` opened: counted, put first in the recent strip, and the
    /// shell sent there.
    pub(super) fn open(&mut self, id: u8) -> Reply {
        if id & OWN != 0 {
            return mine::shown(&self.own, &self.mine, id)
                .map_or(Reply::Nothing, |k| self.open_mine(k));
        }
        let Some(it) = ITEMS.get(usize::from(id)) else {
            return Reply::Nothing;
        };
        let u = &mut self.uses[usize::from(id)];
        *u = u.saturating_add(1);
        let at = self.recent.iter().position(|&r| r == id).unwrap_or(5);
        self.recent.copy_within(0..at, 1);
        self.recent[0] = id;
        if self.auto && self.arrange == Arrange::Used {
            self.sort_all();
        }
        self.changed = true;
        Reply::Open(it.to)
    }

    // ---- the cards' own games and programs ----

    /// What Start calls `id`, a card's own, opened: a file by the shell, which
    /// says which app it is for.
    pub(super) fn open_mine(&mut self, id: u8) -> Reply {
        match id.checked_sub(MINE).and_then(|k| self.mine.get(k)) {
            Some(o) if o.file().is_some() => {
                let number = o.number();
                self.mine.open(number);
                Reply::Wait
            }
            _ => Reply::Open(item(&self.mine, id).2),
        }
    }

    /// Whether thing `id` can be shown: a card's game only while the card
    /// is in (its place is kept for it).
    pub(super) fn there(&self, id: u8) -> bool {
        id & OWN == 0 || mine::shown(&self.own, &self.mine, id).is_some()
    }

    /// The desktop's id for what Start calls `id`; a card's own is given
    /// one here, `None` with none left.
    pub(super) fn desk_id(&mut self, id: u8) -> Option<u8> {
        let Some(k) = id.checked_sub(MINE) else {
            return Some(id);
        };
        let number = self.mine.get(k)?.number();
        let at = |own: &[u32], n| own.iter().position(|&o| o == n);
        let slot = at(&self.own, number)
            .or_else(|| at(&self.own, 0))
            .or_else(|| {
                // (one of a game that is gone and has no icon)
                (0..OWN_MOST).find(|&s| {
                    let used = |d: &Desk| d.find(OWN | s as u8).is_some();
                    self.mine.numbered(self.own[s]).is_none() && !self.desks.iter().any(used)
                })
            })?;
        self.own[slot] = number;
        Some(OWN | slot as u8)
    }

    /// The games new on the cards given an icon each, as an installer puts
    /// one on Windows' desktop: on the main page, then those after it. Once
    /// a game: one he took off stays off.
    pub(super) fn put_games(&mut self) {
        if !self.mine.news || self.menu != Menu::None || !self.at_rest() {
            return;
        }
        self.mine.news = false;
        let mut put = false;
        for k in 0..self.mine.len() {
            let on = self.own_shown() & 1 << k != 0;
            let new = |o: &&mine::One| {
                (o.game() || o.file().is_some()) && !self.own.contains(&o.number())
            };
            let sent = self.mine.get(k).is_some_and(mine::One::sent);
            if sent && on {
                // (it has its icon already)
                self.mine.put_on(k);
                continue;
            }
            if !sent && self.mine.get(k).filter(new).is_none() {
                continue;
            }
            let Some(id) = self.desk_id(MINE + k) else {
                break;
            };
            for p in self.main..PAGES as u8 {
                if p == self.pages {
                    self.insert_page(p);
                }
                if self.desks[usize::from(p)].add(Tile::icon(id)).is_some() {
                    self.mine.put_on(k);
                    put = true;
                    break;
                }
            }
        }
        if put {
            if self.auto {
                self.sort_all();
            }
            let d = *self.desk();
            self.glide.rest(&d);
            self.changed = true;
        }
    }

    /// Which of the cards' own have an icon on a page, by their places in
    /// the list.
    pub(super) fn own_shown(&self) -> u64 {
        (0..self.pages)
            .flat_map(|p| self.page(p).tiles())
            .filter(|t| t.id & OWN != 0)
            .filter_map(|t| mine::shown(&self.own, &self.mine, t.id))
            .fold(0, |m, k| m | 1 << (k - MINE))
    }

    // ---- what the pages show ----

    /// The widgets on page `p`.
    fn kinds(&self, p: u8) -> impl Iterator<Item = Kind> + '_ {
        self.page(p).tiles().iter().filter_map(|t| Kind::of(t.id))
    }

    /// Whether a `kind` is on any page.
    pub(super) fn has(&self, kind: Kind) -> bool {
        (0..self.pages).any(|p| self.kinds(p).any(|k| k == kind))
    }

    /// The dials it has on any page (or all, in the gallery) and what each
    /// shows: the clock's minute, a gauge's share.
    pub(super) fn dials_had(&self, cx: &Ctx) -> [Option<u16>; DIALS] {
        let gallery = matches!(self.menu, Menu::Gallery(_));
        let had = |kind: Kind| {
            gallery
                || self.desks[..usize::from(self.pages)].iter().any(|d| {
                    let dial = |t: &Tile| t.id == kind.id() && t.size != Size::One && t.opt == 0;
                    d.tiles().iter().any(dial)
                })
        };
        let of = |memory| self.space.and_then(|s| s.share(memory)).unwrap_or(0);
        let charge = self.sys.charge.map_or(0, |c| c.0);
        [
            had(Kind::Clock).then_some(cx.now.minute),
            had(Kind::Battery).then_some(charge.into()),
            had(Kind::Memory).then(|| of(true).into()),
            had(Kind::Storage).then(|| of(false).into()),
            had(Kind::Stopwatch).then(|| self.watch.share().into()),
        ]
    }

    /// The slide show's glass on the page shown, and whether it changes by
    /// the day.
    pub(super) fn slides_here(&self) -> Option<(Rect, bool)> {
        let is = |t: &&Tile| t.id == Kind::Slides.id();
        let t = self.page(self.at).tiles().iter().find(is)?;
        Some((glass(cells(t)), t.opt == 1))
    }

    /// Which of the dials are on the page shown.
    pub(super) fn dials_here(&self) -> [bool; DIALS] {
        [
            Kind::Clock,
            Kind::Battery,
            Kind::Memory,
            Kind::Storage,
            Kind::Stopwatch,
        ]
        .map(|k| self.shows(|s| s == k))
    }

    /// Whether nothing moves and nothing is held: only then is a dial's
    /// piece painted, so a swipe or a drag loses no frame to one.
    pub(super) fn at_rest(&self) -> bool {
        self.turn.is_none()
            && self.slide.is_none()
            && self.press.is_none()
            && self.moving.is_none()
            && !self.glide.moving()
            && !self.puzzle.sliding()
            && !self.running.up()
    }

    /// Whether the page shown has a widget that is `yes`.
    pub(super) fn shows(&self, yes: impl Fn(Kind) -> bool) -> bool {
        matches!(self.menu, Menu::Gallery(_)) || self.kinds(self.at).any(yes)
    }

    /// Every page's icons, as a mask of items (so a turn never waits for
    /// the card).
    pub(super) fn all_icons(&self) -> u32 {
        (0..self.pages)
            .flat_map(|p| self.page(p).tiles())
            .filter(|t| !t.widget() && t.id & OWN == 0)
            .fold(0, |m, t| m | 1 << t.id)
    }

    /// Where the icon named `label` is on the screen on the main page (the
    /// emulator's tests press it there).
    #[must_use]
    pub fn icon_at(&self, label: &str) -> Option<Rect> {
        let id = ITEMS.iter().position(|i| i.label == label.as_bytes())?;
        let d = self.page(self.main);
        Some(cells(d.get(d.find(id as u8)?)?))
    }

    /// The strip's keys for a widget of `kind`.
    fn strip_keys(kind: Kind) -> &'static [StripKey] {
        use StripKey::{Grip, Options, Remove, Size};
        match (kind.ways().is_empty(), kind.sizes().len() > 1) {
            (false, _) => &[Remove, Options, Size, Grip],
            (true, true) => &[Remove, Size, Grip],
            (true, false) => &[Remove, Grip],
        }
    }

    // ---- drawing ----

    /// Thing `t` in the cells `c`; `on`: pressed. Its number, for its hits.
    fn tile_draw(&mut self, f: &mut Frame, cx: &Ctx, t: Tile, c: Rect, k: Option<u8>, on: bool) {
        if !self.there(t.id) {
            return;
        }
        if let Some(k) = k {
            self.hits.add(c.intersect(&VIEW), HomeHit::Tile(k));
        }
        if let Some(kind) = Kind::of(t.id) {
            let game_pics = self.game_pics();
            let hits = &mut self.hits;
            let mut show = Show {
                wx: &self.wx,
                wx_pic: self.big[0],
                glance: &self.glance,
                now: &mut self.now,
                dials: &self.dials,
                faces: &mut self.faces,
                charge: self.sys.charge,
                radios: self.sys.radios,
                space: self.space,
                puzzle: &self.puzzle,
                slides: &self.slides,
                watch: &self.watch,
                games: &self.games,
                radar: &self.radar,
                radio: &self.tuner,
                game_pics,
            };
            widget::draw(
                f,
                cx,
                (kind, t.size, t.opt),
                glass(c),
                &mut show,
                &mut |r, n| {
                    if let Some(k) = k {
                        hits.add(r.intersect(&VIEW), HomeHit::Key(k, n));
                    }
                },
            );
            return;
        }
        let Some(id) = mine::shown(&self.own, &self.mine, t.id) else {
            return;
        };
        let it = item(&self.mine, id);
        if on {
            kit::key(
                f,
                cx,
                Rect::new(c.x + 6, c.y, c.w - 12, c.h - 2),
                KeyState::On,
            );
        }
        let size = if self.small { 32 } else { 48 };
        let down = 6 + (48 - size) / 2;
        let (x, y) = (c.x + (c.w - size) / 2, c.y + down);
        match id.checked_sub(MINE).and_then(|k| self.mine.big(k)) {
            Some(pic) => f.push(Cmd::Pic {
                x,
                y: y as i16,
                pic,
            }),
            None => self.icon(f, cx, it.0, size, x, i32::from(y)),
        }
        Self::label(f, cx, c, it.1.get(), on);
    }

    /// Page `p`: what is on it, each on its way where it is moving.
    fn page_draw(&mut self, f: &mut Frame, cx: &Ctx, p: u8) {
        let d = *self.page(p);
        let here = p == self.at;
        if d.tiles().is_empty() && self.moving.is_none() {
            return self.new_page_draw(f, cx);
        }
        let hand = self.moving.filter(|m| here && m.fits).map(|m| m.k);
        // (off the grid it stays where it is let go)
        if let Some(t) = hand.and_then(|k| d.get(k)).filter(|t| t.free().is_none()) {
            // Where it will land.
            let c = cells(t);
            let r = if t.widget() {
                glass(c)
            } else {
                Rect::new(c.x + 4, c.y, c.w - 8, c.h - 4)
            };
            f.push(Cmd::Outline {
                r,
                color: 0xFF7F_D0FF,
            });
            f.push(Cmd::Tint {
                r: Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2),
                color: 0x307F_D0FF,
            });
        }
        let over = hand.or(self.glide.top.filter(|_| here));
        // (those off the grid last: they may lie over another)
        let last = |free: bool| {
            let all = (0u8..).zip(d.tiles());
            all.filter(move |(_, t)| t.free().is_some() == free)
        };
        for (k, &t) in last(false).chain(last(true)) {
            if over == Some(k) {
                continue;
            }
            let mut c = cells(&t);
            if here
                && matches!(self.menu, Menu::Options(_))
                && let Some(t) = self.chosen.and_then(|c| d.get(c.k))
                && !Self::options_room(t).intersect(&c).is_empty()
            {
                continue;
            }
            if here && self.glide.on {
                let a = &self.glide.at[usize::from(k)];
                (c.x, c.y) = (px(&a.0), px(&a.1));
            }
            let on =
                matches!(self.press, Some(Press { hit: Some(HomeHit::Tile(p)), .. }) if p == k);
            self.tile_draw(f, cx, t, c, Some(k), on);
        }
    }

    /// The empty page past the last: what can be put on it.
    fn new_page_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let r = Rect::new(96, 196, 288, 200);
        kit::panel(f, cx, r);
        let font = cx.fonts.title;
        let s: &[u8] = if self.on_main() {
            b"Empty page"
        } else {
            b"New page"
        };
        f.text(
            r.x + (r.w - font.width(s).min(r.w)) / 2,
            r.y + 44,
            font,
            TEXT,
            s,
        );
        for (y, s, hit) in [
            (66, &b"Add a widget"[..], HomeHit::NewWidget),
            (126, b"Add icons", HomeHit::NewIcons),
        ] {
            let k = Rect::new(r.x + 24, r.y + y, r.w - 48, 50);
            word_key(f, cx, k, s, self.fsel == Some(hit));
            self.hits.add(k, hit);
        }
    }

    /// The thing in the hand, or just put down: over the pages (which may
    /// be turning under it), its shadow under it and the glow round it as
    /// far as it is lifted.
    fn carried_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let (t, k) = match (self.moving, self.glide.top) {
            (Some(m), _) => (m.tile, None),
            (None, Some(k)) => match self.desk().get(k) {
                Some(&t) => (t, Some(k)),
                None => return,
            },
            _ => return,
        };
        let mut c = cells(&t);
        (c.x, c.y) = (px(&self.glide.hand.0), px(&self.glide.hand.1));
        let up = self.glide.up.x.clamp(0.0, 1.0);
        let (s, a) = ((10.0 * up) as u16, (80.0 * up) as u32);
        if t.widget() {
            let g = glass(c);
            f.push(Cmd::Tint {
                r: Rect::new(g.x + s, g.y + s, g.w, g.h),
                color: a << 24,
            });
            self.tile_draw(f, cx, t, c, k, false);
            chosen_glow(f, g, up);
        } else {
            f.push(Cmd::Tint {
                r: Rect::new(c.x + 42, c.y + 56, 36, 5),
                color: a << 24,
            });
            // (off its cell by its shadow's height)
            c.y = c.y.saturating_sub(s).max(VIEW.y);
            self.tile_draw(f, cx, t, c, k, up > 0.5 && self.moving.is_some());
        }
    }

    /// Vista's strip beside the chosen widget: close, size, the grip.
    fn strip_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let Some(ch) = self.chosen else { return };
        let Some(t) = self.desk().get(ch.k).copied() else {
            return;
        };
        let Some(kind) = Kind::of(t.id) else { return };
        let g = glass(cells(&t));
        chosen_glow(f, g, 1.0);
        let keys = Self::strip_keys(kind);
        let h = 8 + 42 * keys.len() as u16;
        // A tile's stands beside it; a wider widget's on its own right
        // side, so no other widget's words are under it: in a row where it
        // is one row high.
        let over = g.w > CW;
        let along = over && h > g.h;
        let r = if along {
            Rect::new(g.right() - h - 2, g.y + (g.h - 48) / 2, h, 48)
        } else {
            let x = match (over, g.right() + 48 <= W) {
                (true, _) => g.right() - 48,
                (_, true) => g.right() + 4,
                _ => g.x - 48,
            };
            Rect::new(x, g.y.min(VIEW.bottom() - h - 4), 44, h)
        };
        // (over the widget's own glass its keys stand alone: glass on
        // glass shows the wallpaper square at its corners)
        if !over {
            kit::panel(f, cx, r);
        }
        for (n, key) in (0u8..).zip(keys) {
            let step = u16::from(n) * 42;
            let (dx, dy) = if along { (step, 0) } else { (0, step) };
            let k = Rect::new(r.x + 4 + dx, r.y + 4 + dy, 36, 40);
            let on = ch.key == n;
            kit::key(f, cx, k, if on { KeyState::On } else { KeyState::Rest });
            match key {
                StripKey::Remove => cross(f, cx, on, k),
                StripKey::Options => {
                    // (three slides, each set somewhere)
                    for (n, at) in [(0u16, 14u16), (1, 4), (2, 10)] {
                        let y = k.y + 11 + n * 9;
                        ink(f, cx, on, Rect::new(k.x + 8, y, 20, 2));
                        ink(f, cx, on, Rect::new(k.x + 8 + at, y - 2, 4, 6));
                    }
                }
                StripKey::Size => {
                    for n in [12u16, 20] {
                        f.push(Cmd::Outline {
                            r: Rect::new(k.x + 8, k.y + 30 - n, n, n),
                            color: if cx.look.light && !on { DARK } else { WHITE },
                        });
                    }
                }
                StripKey::Grip => {
                    for n in 0..6u16 {
                        let (x, y) = (k.x + 11 + n % 2 * 10, k.y + 8 + n / 2 * 10);
                        ink(f, cx, on, Rect::new(x, y, 4, 4));
                    }
                }
            }
            self.hits.add(k, HomeHit::Strip(*key));
        }
    }

    /// The gallery (3A): live widgets, four to a page, the chosen one's
    /// name, what it needs and its sizes.
    fn gallery_draw(&mut self, f: &mut Frame, cx: &Ctx, g: Gallery) {
        self.hits.add(VIEW, HomeHit::Away);
        let r = Rect::new(4, 40, 472, 554);
        kit::panel(f, cx, r);
        self.hits.add(r, HomeHit::Row(MenuRow::Close));
        f.text(r.x + 16, r.y + 36, cx.fonts.title, TEXT, b"Widgets");
        let x = Rect::new(r.right() - 48, r.y + 10, 38, 34);
        kit::key(f, cx, x, KeyState::Rest);
        cross(f, cx, false, x);
        self.hits.add(x, HomeHit::Away);
        let pages = (Kind::ALL.len() as u8).div_ceil(SHELF);
        let p = g.on / SHELF;
        if pages > 1 {
            let mut b = [0u8; 12];
            let mut o = rp_app::Bytes::new(&mut b);
            let _ = core::fmt::Write::write_fmt(&mut o, format_args!("{} OF {pages} >", p + 1));
            let n = o.len();
            let k = Rect::new(r.right() - 140, r.y + 10, 84, 34);
            kit::key(f, cx, k, KeyState::Rest);
            kit::centred(f, k, k.y + 23, cx.fonts.label, TEXT, &b[..n]);
            self.hits.add(k, HomeHit::More);
        }
        self.glance = widget::Glance::read(cx);
        let game_pics = self.game_pics();
        for n in 0..SHELF {
            let i = p * SHELF + n;
            let Some(&kind) = Kind::ALL.get(usize::from(i)) else {
                break;
            };
            let n = u16::from(n);
            let c = Rect::new(18 + n % 2 * 228, 98 + n / 2 * 182, 216, 170);
            let mut show = Show {
                wx: &self.wx,
                wx_pic: self.big[0],
                glance: &self.glance,
                now: &mut self.now,
                dials: &self.dials,
                faces: &mut self.faces,
                charge: self.sys.charge,
                radios: self.sys.radios,
                space: self.space,
                puzzle: &self.puzzle,
                slides: &self.slides,
                watch: &self.watch,
                games: &self.games,
                radar: &self.radar,
                radio: &self.tuner,
                game_pics,
            };
            widget::draw(f, cx, (kind, Size::Small, 0), c, &mut show, &mut |_, _| ());
            if g.on == i {
                chosen_glow(f, c, 1.0);
            }
            self.hits.add(c, HomeHit::Pick(i));
        }
        let kind = g.kind();
        kit::text(f, 22, 490, cx.fonts.ui, TEXT, kind.name());
        let needs = if g.full {
            b"No room on five pages"
        } else {
            kind.needs()
        };
        kit::right(f, 458, 490, cx.fonts.ui, DIM, needs);
        let sizes = kind.sizes();
        let n = sizes.len() as u16;
        let w = (300 - (n - 1) * 8) / n;
        for (k, &s) in (0u16..).zip(sizes) {
            let c = Rect::new(18 + k * (w + 8), 506, w, 46);
            let on = u16::from(g.size) == k;
            word_key(f, cx, c, widget::size_word(s), on);
            if on && g.sizes {
                ring(f, Some(c));
            }
            self.hits.add(c, HomeHit::SizeKey(k as u8));
        }
        let add = Rect::new(330, 506, 132, 46);
        word_key(f, cx, add, b"Add", true);
        self.hits.add(add, HomeHit::AddIt);
    }

    /// The ways the page's thing `k` can be shown.
    pub(super) fn ways(&self, k: u8) -> &'static [&'static [u8]] {
        let kind = self.desk().get(k).and_then(|t| Kind::of(t.id));
        kind.map_or(&[], Kind::ways)
    }

    /// The chosen widget shown the way `n` from now on (it is drawn so at
    /// once, behind its window).
    pub(super) fn set_way(&mut self, n: u8) {
        if let Some(c) = self.chosen {
            self.desks[usize::from(self.at)].set_opt(c.k, n);
        }
    }

    /// The options window closed, its choice kept (`save`) or undone.
    fn options_done(&mut self, save: bool) -> Reply {
        let Menu::Options(was) = self.menu else {
            return Reply::Nothing;
        };
        if save {
            self.changed = true;
        } else {
            self.set_way(was);
        }
        self.menu = Menu::None;
        Reply::Redraw
    }

    /// Where that window is: two whole rows of the page, so its glass has
    /// only the wallpaper under it (what is there is not drawn meanwhile).
    fn options_room(t: &Tile) -> Rect {
        let row = if t.at / COLS < 3 { 4 } else { 0 };
        Rect::new(6, VIEW.y + row * 94 + 5, 468, 178)
    }

    /// The options window (3A): the ways the chosen widget can be shown,
    /// over the half of the page it isn't in.
    fn options_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        let Some(t) = self.chosen.and_then(|c| self.desk().get(c.k)).copied() else {
            return;
        };
        let Some(kind) = Kind::of(t.id) else { return };
        chosen_glow(f, glass(cells(&t)), 1.0);
        self.hits.add(VIEW, HomeHit::Away);
        let r = Self::options_room(&t);
        kit::panel(f, cx, r);
        self.hits.add(r, HomeHit::Row(MenuRow::Close));
        f.text(r.x + 18, r.y + 40, cx.fonts.title, TEXT, kind.name());
        let x = Rect::new(r.right() - 48, r.y + 10, 38, 34);
        kit::key(f, cx, x, KeyState::Rest);
        cross(f, cx, false, x);
        self.hits.add(x, HomeHit::Away);
        let ways = kind.ways();
        let n = ways.len().max(1) as u16;
        let w = (r.w - 36 - (n - 1) * 8) / n;
        for (k, s) in (0u8..).zip(ways) {
            let c = Rect::new(r.x + 18 + u16::from(k) * (w + 8), r.y + 92, w, 54);
            word_key(f, cx, c, s, t.opt == k);
            self.hits.add(c, HomeHit::Way(k));
        }
    }

    /// The timer started or stopped, now that the store is at hand.
    fn timer_ask(&mut self, cx: &Ctx) {
        let Some(m) = self.timer.take() else { return };
        if let Some(mut g) = cx.pim.and_then(|c| c.try_borrow_mut().ok())
            && let Some(s) = g.as_mut().filter(|s| s.loaded())
        {
            let at = (m > 0).then(|| widget::minutes(cx.now) + u32::from(m));
            rp_pim::alarm::set_timer(s, at);
        }
    }

    /// Key `n` of the widget numbered `k` pressed.
    fn widget_key(&mut self, k: u8, n: u8, ms: u32) -> Reply {
        let Some(t) = self.desk().get(k).copied() else {
            return Reply::Nothing;
        };
        if Kind::of(t.id) == Some(Kind::Timer) {
            match n {
                2 if self.glance.timer.is_some() => self.timer = Some(0),
                2 => self.timer = Some(widget::timer_minutes(t.opt)),
                _ => {
                    let to = widget::timer_step(t.opt, n == 1);
                    self.desks[usize::from(self.at)].set_opt(k, to);
                    self.changed = true;
                }
            }
        } else if Kind::of(t.id) == Some(Kind::Wireless) {
            use rp_app::radio::{Ask, BtNow, WifiNow};
            self.radio = Some(if n == 0 {
                Ask::WifiPower(matches!(self.sys.radios.wifi, WifiNow::Off))
            } else {
                Ask::Power(matches!(self.sys.radios.bt, BtNow::Off))
            });
        } else if Kind::of(t.id) == Some(Kind::Stopwatch) {
            self.watch.press(n, ms);
        } else if Kind::of(t.id) == Some(Kind::Puzzle) {
            self.puzzle.press(n, ms);
            return Reply::Animate;
        } else if Kind::of(t.id) == Some(Kind::Game) {
            self.games.step(n == 1, true);
        } else if Kind::of(t.id) == Some(Kind::Radar) {
            self.radar.play();
        } else if Kind::of(t.id) == Some(Kind::Radio) {
            self.tuner.press(n, ms);
        } else {
            self.now.press(n);
        }
        Reply::Redraw
    }

    /// Widget `w`'s glass, if it is the Radar's.
    fn radar_glass(&self, w: u8) -> Option<Rect> {
        let t = self.desk().get(w)?;
        (t.id == Kind::Radar.id()).then(|| glass(cells(t)))
    }

    fn is_game(&self, w: u8) -> bool {
        self.desk().get(w).and_then(|t| Kind::of(t.id)) == Some(Kind::Game)
    }

    /// Each game's own icon, then the Games icon, at 64 px (at 48 from a card
    /// with an older file).
    pub(crate) fn game_pics(&self) -> [Option<Pic>; rp_app::system::GAMES.len() + 1] {
        core::array::from_fn(|k| {
            let icon = rp_app::system::GAME_ICONS.get(k).copied();
            let big = icon.map_or(1, |_| rp_app::system::WIDGET_GAMES + k);
            self.big[big].or_else(|| {
                self.pics[0]
                    .get(usize::from(icon.unwrap_or(super::I_GAMES)))
                    .copied()
                    .flatten()
                    .map(super::mine::Held::pic)
            })
        })
    }

    /// The D-pad among a widget's own keys: Right from the widget goes into
    /// them, an arrow with no key that way comes out again. `None`: not
    /// there, the arrows are the page's.
    fn key_inside(&mut self, k: Key) -> Option<Reply> {
        let (w, on) = match self.fsel? {
            HomeHit::Tile(w) if k == Key::Right || k == Key::Left && self.is_game(w) => (w, None),
            HomeHit::Key(w, n) => (w, Some(n)),
            _ => return None,
        };
        if !matches!(k, Key::Up | Key::Down | Key::Left | Key::Right) {
            return None;
        }
        let kind = Kind::of(self.desk().get(w)?.id)?;
        if kind == Kind::Game {
            // (its arrows are the D-pad's own: no key to go to)
            let stepped =
                matches!(k, Key::Left | Key::Right) && self.games.step(k == Key::Right, false);
            self.fsel = Some(HomeHit::Tile(w));
            return stepped.then_some(Reply::Redraw);
        }
        // (the hour on the bar: Left and Right, out past its ends)
        if kind == Kind::Radar
            && on.is_some()
            && matches!(k, Key::Left | Key::Right)
            && self.radar.step(k == Key::Right)
        {
            return Some(Reply::Redraw);
        }
        let mut nav = [(Rect::new(0, 0, 0, 0), 0u8); 10];
        let mut n = 0;
        for i in 0..kind.keys() {
            if let Some(r) = self.hits.find(HomeHit::Key(w, i)) {
                nav[n] = (r, i);
                n += 1;
            }
        }
        let to = match on {
            None => nav[..n].first().map(|e| e.1),
            Some(_) => step(on, k, &nav[..n]).map(|e| e.1),
        };
        match to {
            Some(i) => {
                self.fsel = Some(HomeHit::Key(w, i));
                Some(Reply::Redraw)
            }
            None => {
                // (out: the arrow then goes on from the widget itself)
                self.fsel = Some(HomeHit::Tile(w));
                None
            }
        }
    }

    /// A page small in `c`: its icons as they stand, its widgets' glass
    /// with their names.
    fn small_draw(&self, f: &mut Frame, cx: &Ctx, p: u8, c: Rect) {
        kit::panel(f, cx, c);
        let (cw, ch) = (c.w / u16::from(COLS), c.h / grid::ROWS as u16);
        for t in self.page(p).tiles() {
            let (w, h) = t.size.cells();
            let at = cells(t);
            let r = Rect::new(
                c.x + at.x * cw / CW,
                c.y + (at.y - VIEW.y) * ch / CH,
                u16::from(w) * cw,
                u16::from(h) * ch,
            );
            match Kind::of(t.id) {
                Some(kind) => {
                    let g = Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4);
                    kit::key(f, cx, g, KeyState::Rest);
                    if w > 1 {
                        let y = g.y + g.h / 2 + 5;
                        kit::centred(f, g, y, cx.fonts.label, TEXT, kind.name());
                    }
                }
                None => {
                    let Some(id) = mine::shown(&self.own, &self.mine, t.id) else {
                        continue;
                    };
                    let (x, y) = (r.x + (r.w - 24) / 2, r.y + (r.h - 24) / 2);
                    match id.checked_sub(MINE).and_then(|k| self.mine.pic(k)) {
                        Some(pic) => f.push(Cmd::Pic {
                            x,
                            y: y as i16,
                            pic,
                        }),
                        None => self.icon(f, cx, item(&self.mine, id).0, 24, x, i32::from(y)),
                    }
                }
            }
        }
    }

    /// The places on the wall: the pages, and the new one if there can be.
    fn slots(&self) -> u8 {
        self.pages + u8::from(self.one_more())
    }

    /// The page wall (2B).
    fn wall_draw(&mut self, f: &mut Frame, cx: &Ctx, w: Wall) {
        // (the wallpaper as it is: glass shows it through at its corners,
        // so a shade under the pages would be cut there)
        f.text(20, 78, cx.fonts.title, WHITE, b"Pages");
        let n = self.slots();
        for p in 0..n {
            let at_rest = small(w.place(p), n);
            let mut c = at_rest;
            if self.glide.on {
                let a = &self.glide.at[usize::from(p)];
                (c.x, c.y) = (px(&a.0), px(&a.1));
            }
            let words: &[u8] = if p == self.pages {
                b"New page"
            } else if p == self.main {
                b"Today"
            } else {
                &[b"12345"[usize::from(w.place(p))]]
            };
            name_on_wall(f, cx, c, words);
            self.hits.add(at_rest, HomeHit::Page(p));
            if w.from == Some(p) || self.glide.top == Some(p) {
                // Where it will land; itself is drawn last.
                f.push(Cmd::Outline {
                    r: at_rest,
                    color: 0xFF7F_D0FF,
                });
                continue;
            }
            if p == self.pages {
                kit::panel(f, cx, c);
                let (x, y) = (c.x + c.w / 2, c.y + c.h / 2);
                ink(f, cx, false, Rect::new(x - 20, y - 2, 40, 4));
                ink(f, cx, false, Rect::new(x - 2, y - 20, 4, 18));
                ink(f, cx, false, Rect::new(x - 2, y + 2, 4, 18));
            } else {
                self.small_draw(f, cx, p, c);
            }
            if w.from.is_none() {
                if w.on == p {
                    chosen_glow(f, c, 1.0);
                }
                if p < self.pages && p != self.main {
                    let x = Rect::new(c.right() - 30, c.y - 10, 36, 36);
                    kit::key(f, cx, x, KeyState::Rest);
                    cross(f, cx, false, x);
                    self.hits.add(x, HomeHit::PageX(p));
                }
            }
        }
        if let Some(p) = w.from.or(self.glide.top) {
            let mut c = small(0, n);
            (c.x, c.y) = (px(&self.glide.hand.0), px(&self.glide.hand.1));
            let up = self.glide.up.x.clamp(0.0, 1.0);
            let s = (10.0 * up) as u16;
            f.push(Cmd::Tint {
                r: Rect::new(c.x + s, c.y + s, c.w, c.h),
                color: ((80.0 * up) as u32) << 24,
            });
            self.small_draw(f, cx, p, c);
            chosen_glow(f, c, up);
        }
    }

    /// The wall opened, the page shown chosen.
    fn open_wall(&mut self) -> Reply {
        self.turn = None;
        self.chosen = None;
        self.menu = Menu::Wall(Wall {
            on: self.at,
            from: None,
            grab: None,
        });
        Reply::Redraw
    }

    /// The wall closed on page `p`.
    fn close_wall(&mut self, p: u8) -> Reply {
        (self.menu, self.fsel) = (Menu::None, None);
        self.at = p;
        let d = *self.desk();
        self.glide.rest(&d);
        Reply::Redraw
    }

    /// The wall as it is now `w`: every page sent to its place.
    fn wall_to(&mut self, w: Wall) {
        self.menu = Menu::Wall(w);
        let n = self.slots();
        let still = !self.sys.motion.moves(rp_app::system::Cause::Hand);
        self.glide
            .aim_at((0..n).map(|p| small(w.place(p), n)), still);
        if w.from.is_some() && w.grab.is_none() {
            self.glide.send(small(w.on, n), true);
        }
    }

    /// Page `p` lifted on the wall.
    fn wall_lift(&mut self, p: u8, grab: Option<(i16, i16)>) {
        let n = self.slots();
        self.glide.rest_at((0..n).map(|p| small(p, n)));
        self.glide.hand = at(small(p, n));
        self.glide.send(small(p, n), true);
        self.wall_to(Wall {
            on: p,
            from: Some(p),
            grab,
        });
    }

    /// The page in the hand put down at `on` (or, `back`, where it was).
    fn wall_down(&mut self, mut w: Wall, back: bool) {
        let Some(from) = w.from else { return };
        if back {
            w.on = from;
        }
        let (a, b) = (usize::from(from), usize::from(w.on));
        if a < b {
            self.desks[a..=b].rotate_left(1);
        } else {
            self.desks[b..=a].rotate_right(1);
        }
        (self.main, self.at) = (w.place(self.main), w.place(self.at));
        self.changed |= a != b;
        // The pages' springs follow them to their new numbers.
        let was = self.glide.at;
        for p in 0..self.pages {
            self.glide.at[usize::from(w.place(p))] = was[usize::from(p)];
        }
        let n = self.slots();
        self.wall_to(Wall {
            on: w.on,
            from: None,
            grab: None,
        });
        self.glide.send(small(w.on, n), false);
        self.glide.at[b] = at(small(w.on, n));
        self.glide.top = Some(w.on);
        if !self.sys.motion.moves(rp_app::system::Cause::Hand) {
            self.glide.end();
        }
    }

    /// Page `p` taken off, its icons the others lack kept
    /// ([`Self::drop_page`]).
    fn wall_remove(&mut self, p: u8) -> Reply {
        if p >= self.pages || p == self.main {
            return Reply::Nothing;
        }
        let n = self.slots();
        self.drop_page(p);
        self.turn = None;
        // (the ones after it close up, each from where it stood)
        self.glide
            .rest_at((0..self.slots()).map(|k| small(k + u8::from(k >= p), n)));
        self.wall_to(Wall {
            on: p.min(self.pages - 1),
            from: None,
            grab: None,
        });
        Reply::Animate
    }

    /// Page `p` (a side page) gone, its icons the main page lacks put there
    /// or on the first page with room.
    fn drop_page(&mut self, p: u8) {
        let d = *self.page(p);
        for id in d.icons() {
            if self.page(self.main).find(id).is_none() {
                let (main, n) = (usize::from(self.main), usize::from(self.pages));
                let _ = core::iter::once(main)
                    .chain((0..n).filter(|&k| k != main && k != usize::from(p)))
                    .any(|k| self.desks[k].add(Tile::icon(id)).is_some());
            }
        }
        self.remove_page(p);
        self.changed = true;
    }

    /// The wall's place `p` opened: its page, or a new one made.
    fn wall_open(&mut self, p: u8) -> Reply {
        if p == self.pages {
            self.insert_page(p);
        }
        let r = self.close_wall(p);
        if self.desk().tiles().is_empty() {
            self.fsel = Some(HomeHit::NewWidget);
        }
        r
    }

    fn wall_key(&mut self, mut w: Wall, k: Key) -> Reply {
        let n = if w.from.is_some() {
            self.pages
        } else {
            self.slots()
        };
        let across = if self.slots() <= 4 { 2 } else { 3 };
        let to = match k {
            Key::Left => w.on.checked_sub(1),
            Key::Right => Some(w.on + 1),
            Key::Up => w.on.checked_sub(across),
            Key::Down => Some(w.on + across),
            Key::Enter => {
                // The centre picks a page up; pressed again on it, it opens.
                return match w.from {
                    None if w.on == self.pages => self.wall_open(w.on),
                    None => {
                        self.wall_lift(w.on, None);
                        Reply::Animate
                    }
                    Some(p) if p == w.on => {
                        self.glide.end();
                        self.wall_open(p)
                    }
                    Some(_) => {
                        self.wall_down(w, false);
                        Reply::Animate
                    }
                };
            }
            Key::SoftLeft | Key::App if w.from.is_none() => return self.close_wall(self.at),
            Key::SoftLeft | Key::App => {
                self.wall_down(w, false);
                return Reply::Animate;
            }
            Key::SoftRight if w.from.is_some() => {
                self.wall_down(w, true);
                return Reply::Animate;
            }
            Key::SoftRight => return self.wall_remove(w.on),
        };
        let Some(to) = to.filter(|&t| t < n) else {
            return Reply::Nothing;
        };
        w.on = to;
        if w.from.is_some() {
            self.wall_to(w);
            Reply::Animate
        } else {
            self.menu = Menu::Wall(w);
            Reply::Redraw
        }
    }

    /// The stylus moved on the wall: a page dragged is lifted at once (a
    /// tap opens it), and goes where its middle is.
    fn wall_drag(&mut self, mut w: Wall, x: u16, y: u16) -> Reply {
        if w.from.is_none() {
            let Some(Press {
                hit: Some(HomeHit::Page(p)),
                x: px,
                y: py,
                ..
            }) = self.press
            else {
                return Reply::Nothing;
            };
            if p >= self.pages || x.abs_diff(px).max(y.abs_diff(py)) <= 8 {
                return Reply::Nothing;
            }
            let c = small(p, self.slots());
            self.wall_lift(p, Some((px as i16 - c.x as i16, py as i16 - c.y as i16)));
            let Menu::Wall(now) = self.menu else {
                return Reply::Nothing;
            };
            w = now;
        }
        let Some((gx, gy)) = w.grab else {
            return Reply::Nothing;
        };
        let n = self.slots();
        let c = small(0, n);
        let hx = (i32::from(x) - i32::from(gx)).clamp(0, i32::from(W - c.w)) as u16;
        let low = i32::from(VIEW.bottom() - c.h);
        let hy = (i32::from(y) - i32::from(gy)).clamp(i32::from(VIEW.y), low) as u16;
        self.glide.hand = at(Rect::new(hx, hy, c.w, c.h));
        let (mx, my) = (hx + c.w / 2, hy + c.h / 2);
        let over = (0..self.pages).find(|&k| small(k, n).contains_point(mx, my));
        if let Some(k) = over.filter(|&k| k != w.on) {
            w.on = k;
            self.wall_to(w);
        }
        Reply::Animate
    }

    /// The gallery's widget put on the page, chosen.
    fn add_widget(&mut self, mut g: Gallery) -> Reply {
        let kind = g.kind();
        let sizes = kind.sizes();
        let t = Tile {
            size: sizes[usize::from(g.size) % sizes.len()],
            ..Tile::icon(kind.id())
        };
        match self.put(t) {
            Some(k) => {
                self.menu = Menu::None;
                self.chosen = Some(Chosen { k, key: 0 });
                self.now.refresh();
                Reply::Animate
            }
            None => {
                g.full = true;
                self.menu = Menu::Gallery(g);
                Reply::Redraw
            }
        }
    }

    /// The home's picture.
    pub(super) fn home_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.hits.clear();
        self.hits.add(VIEW, HomeHit::Wall);
        if self.shows(Kind::glances) {
            self.glance = widget::Glance::read(cx);
        }
        if let Menu::Wall(w) = self.menu {
            return self.wall_draw(f, cx, w);
        }
        if let Some(t) = self.turn {
            self.turn_draw(f, cx, t.off);
        } else {
            // the player asked again whenever the desktop is drawn (a song
            // started from the Music page shows up on the way back)
            self.now.refresh();
            self.page_draw(f, cx, self.at);
        }
        self.carried_draw(f, cx);
        if self.menu == Menu::None && self.moving.is_none() && self.turn.is_none() {
            // The D-pad's ring (never under a menu: its rows glow instead).
            // (a chosen widget has its glow instead)
            let on = self.fsel.filter(|h| {
                self.chosen.is_none() && matches!(h, HomeHit::Tile(_) | HomeHit::Key(..))
            });
            ring(f, on.and_then(|h| self.hits.find(h)));
            self.strip_draw(f, cx);
        }
        match self.menu {
            Menu::Gallery(g) => self.gallery_draw(f, cx, g),
            Menu::Options(_) => self.options_draw(f, cx),
            Menu::Wall(_) => {}
            _ => self.menu_draw(f, cx),
        }
    }

    /// A turn's frame: the shown page `off` px from its place and the one
    /// on the side it leaves open, each drawn as at rest and moved whole.
    fn turn_draw(&mut self, f: &mut Frame, cx: &Ctx, off: i32) {
        let outer = f.clip_now();
        f.push(Cmd::Clip {
            r: VIEW.intersect(&outer),
        });
        let dir = if off < 0 { 1 } else { -1 };
        if off != 0
            && let Some(p) = self.beside(dir)
        {
            let from = f.mark();
            self.page_draw(f, cx, p);
            f.shift_from(from, off + dir * i32::from(W));
            self.hits.clear();
            self.hits.add(VIEW, HomeHit::Wall);
        }
        let from = f.mark();
        self.page_draw(f, cx, self.at);
        f.shift_from(from, off);
        f.push(Cmd::Clip { r: outer });
    }

    // ---- the menus ----

    /// The rows of the menu open, in the D-pad's order.
    pub(super) fn menu_rows(&self) -> &'static [MenuRow] {
        use MenuRow as M;
        match self.menu {
            Menu::Icon(_) => &[
                M::Open,
                M::Rename,
                M::ChangeIcon,
                M::Move,
                M::Remove,
                M::IconProps,
            ],
            Menu::Desk(None) => &[
                M::NewShortcut,
                M::NewWidget,
                M::NewFolder,
                M::ArrangeBy,
                M::AutoArrange,
                M::AlignGrid,
                M::IconSize,
                M::Pages,
                M::Wallpaper,
                M::DeskProps,
            ],
            Menu::Desk(Some(Sub::Add)) => &ADD_ROWS[..1 + N_ITEMS + usize::from(self.mine.len())],
            Menu::Desk(Some(Sub::Arrange)) => &[
                M::By(Arrange::Name),
                M::By(Arrange::Type),
                M::By(Arrange::Used),
            ],
            Menu::Desk(Some(Sub::Size)) => &[M::Size(false), M::Size(true)],
            Menu::Props => &[M::Restore, M::Close],
            Menu::None | Menu::Gallery(_) | Menu::Wall(_) | Menu::Options(_) => &[],
        }
    }

    pub(super) fn row_words(&self, m: MenuRow) -> (Text<40>, bool, Option<bool>) {
        let (word, more, check) = self.row_said(m);
        if let MenuRow::Add(id) = m {
            return (item(&self.mine, id).1, more, check);
        }
        (Text::of(word), more, check)
    }

    fn row_said(&self, m: MenuRow) -> (&'static [u8], bool, Option<bool>) {
        use MenuRow as M;
        match m {
            M::Open => (b"Open", false, None),
            M::Rename => (b"Rename", false, None),
            M::ChangeIcon => (b"Change icon...", false, None),
            M::Move => (b"Move", false, None),
            M::Remove => (b"Delete", false, None),
            M::IconProps => (b"Properties", false, None),
            M::NewShortcut => (b"Add icons", true, None),
            M::NewWidget => (b"Add a widget", false, None),
            M::Pages => (b"Pages", false, None),
            M::Add(id) => {
                let on = |t: &Tile| mine::shown(&self.own, &self.mine, t.id) == Some(id);
                let icons = |t: &&Tile| !t.widget();
                let on = self.desk().tiles().iter().filter(icons).any(on);
                (b"", false, Some(on))
            }
            M::MoreIcons => (b"More...", false, None),
            M::Browse => (b"From File Explorer...", false, None),
            M::NewFolder => (b"New folder", false, None),
            M::ArrangeBy => (b"Arrange icons by", true, None),
            M::AutoArrange => (b"Auto arrange", false, Some(self.auto)),
            M::AlignGrid => (b"Align to grid", false, Some(!self.free)),
            M::IconSize => (b"Icon size", true, None),
            M::Wallpaper => (b"Change wallpaper...", false, None),
            M::DeskProps => (b"Properties", false, None),
            M::By(a) => (
                match a {
                    Arrange::Name | Arrange::Placed => b"Name",
                    Arrange::Type => b"Type",
                    Arrange::Used => b"Most used",
                },
                false,
                Some(self.arrange == a),
            ),
            M::Size(s) => (
                if s { b"Small (32)" } else { b"Large (48)" },
                false,
                Some(self.small == s),
            ),
            M::Restore => (b"Restore default icons", false, None),
            M::Close => (b"Close", false, None),
        }
    }

    fn menu_draw(&mut self, f: &mut Frame, cx: &Ctx) {
        if self.menu == Menu::None {
            return;
        }
        // A tap outside closes it (that tap does nothing else).
        self.hits.add(VIEW, HomeHit::Away);
        let rh = 42u16;
        let (main, sub): (&[MenuRow], Option<&[MenuRow]>) = match self.menu {
            Menu::Desk(Some(_)) => {
                let keep_sub = self.menu;
                let s = self.menu_rows();
                self.menu = Menu::Desk(None);
                let m = self.menu_rows();
                self.menu = keep_sub;
                (m, Some(s))
            }
            _ => (self.menu_rows(), None),
        };
        // (a line over the row that begins another kind of thing)
        let parted = |m: MenuRow| {
            matches!(
                m,
                MenuRow::Rename
                    | MenuRow::IconProps
                    | MenuRow::ArrangeBy
                    | MenuRow::Pages
                    | MenuRow::DeskProps
            )
        };
        let gaps = main.iter().filter(|&&m| parted(m)).count() as u16;
        let h = main.len() as u16 * rh + gaps * 5 + 16;
        let (x, y) = match self.menu {
            Menu::Icon(k) => {
                let c = self.desk().get(k).map_or(VIEW, cells);
                let x = if c.x + c.w / 2 > W / 2 { 16 } else { 180 };
                (x, (c.y + c.h / 2).clamp(VIEW.y + 4, VIEW.bottom() - h - 4))
            }
            Menu::Props => (60, 200),
            _ => (40, 96),
        };
        let props = self.menu == Menu::Props;
        let w = if props { 360 } else { 284 };
        let p = Rect::new(x, y, w, h + if props { 60 } else { 0 });
        kit::panel(f, cx, p);
        self.hits.add(p, HomeHit::Row(MenuRow::Close));
        let mut ry = p.y + 8;
        if props {
            kit::text(f, p.x + 14, ry + 22, cx.fonts.label, DIM, b"DESKTOP");
            let icons = self.desk().icons().count();
            let side = if self.small { 32 } else { 48 };
            let mut t = [0u8; 48];
            let mut o = rp_app::Bytes::new(&mut t);
            let _ = core::fmt::Write::write_fmt(&mut o, format_args!("{icons} icons, {side} px"));
            let n = o.len();
            kit::text(f, p.x + 14, ry + 50, cx.fonts.ui, TEXT, &t[..n]);
            ry += 60;
        }
        let on_main = if sub.is_some() { None } else { Some(self.row) };
        let mut open_y = p.y;
        for (k, &m) in main.iter().enumerate() {
            if parted(m) {
                f.tint(Rect::new(p.x + 8, ry + 2, p.w - 16, 1), 0x40FF_FFFF);
                ry += 5;
            }
            let open_sub = matches!(self.menu, Menu::Desk(Some(s)) if s.row() == m);
            if open_sub {
                open_y = ry;
            }
            let r = Rect::new(p.x + 8, ry, p.w - 16, rh);
            let on = on_main == Some(k as u8) || open_sub;
            self.row_draw(f, cx, r, self.row_words(m), on, m);
            ry += rh;
        }
        // The sub-menu over the main one.
        if let Some(s) = sub {
            // (a long list a part at a time: the part its row is in)
            let from = if s.len() > ADD_AT_ONCE + 1 {
                usize::from(self.row) / ADD_AT_ONCE * ADD_AT_ONCE
            } else {
                0
            };
            let part = s
                .len()
                .min(from + ADD_AT_ONCE + usize::from(from == 0 && s.len() == ADD_AT_ONCE + 1));
            let more = s.len() > ADD_AT_ONCE + 1;
            let all = s.len();
            let s = &s[from..part];
            let n = if more { ADD_AT_ONCE + 1 } else { all };
            // (the list of every program: its rows a little closer, so it
            // stands whole on the page)
            let rh = if n > 10 {
                ((VIEW.h - 36) / n as u16).min(40)
            } else {
                rh
            };
            let sw = match self.menu {
                Menu::Desk(Some(Sub::Add)) => 216,
                _ => 190,
            };
            let sp = Rect::new(
                (p.right() - 24).min(W - sw - 6),
                (open_y + 2).min(VIEW.bottom() - n as u16 * rh - 20),
                sw,
                n as u16 * rh + 16,
            );
            kit::panel(f, cx, sp);
            self.hits.add(sp, HomeHit::Row(MenuRow::Close));
            let end = more.then_some((ADD_AT_ONCE, &MenuRow::MoreIcons));
            for (k, &m) in s.iter().enumerate().chain(end) {
                let r = Rect::new(sp.x + 8, sp.y + 8 + k as u16 * rh, sp.w - 16, rh);
                let on = usize::from(self.row) == from + k && m != MenuRow::MoreIcons;
                self.row_draw(f, cx, r, self.row_words(m), on, m);
            }
        }
    }

    /// A menu row (D2, D4): its words, the blue glow on the D-pad's row,
    /// an arrow for one that opens another, a tick for one that is on.
    fn row_draw(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        r: Rect,
        words: (Text<40>, bool, Option<bool>),
        on: bool,
        hit: MenuRow,
    ) {
        let (word, more, check) = words;
        if on {
            kit::key(f, cx, r, KeyState::On);
        }
        let mut x = r.x + 12;
        if let Some(c) = check {
            let b = Rect::new(x, r.y + (r.h - 18) / 2, 18, 18);
            f.push(Cmd::Outline { r: b, color: TEXT });
            if c {
                f.push(Cmd::Tint {
                    r: Rect::new(b.x + 4, b.y + 4, 10, 10),
                    color: TEXT,
                });
            }
            x += 28;
        }
        let room = r.right().saturating_sub(x + 4);
        kit::fitted(f, x, r.y + r.h / 2 + 7, cx.fonts.ui, TEXT, word.get(), room);
        if more {
            // (drawn: a letter for it looked like one)
            for n in 0..5u16 {
                let (x, y) = (r.right() - 18 + n, r.y + r.h / 2);
                f.tint(Rect::new(x, y - (5 - n), 1, 2 * (5 - n)), DIM);
            }
        }
        self.hits.add(r, HomeHit::Row(hit));
    }

    // ---- the home's input ----

    /// The gallery opened.
    fn open_gallery(&mut self) -> Reply {
        let mut g = Gallery::new();
        g.show(0);
        self.menu = Menu::Gallery(g);
        self.row = 0;
        Reply::Redraw
    }

    /// A menu row chosen (by the stylus or the centre key).
    pub(super) fn act(&mut self, m: MenuRow) -> Reply {
        use MenuRow as M;
        let at = match self.menu {
            Menu::Icon(k) => Some(k),
            _ => None,
        };
        let sub = |s: &mut Self, m: Sub, row: u8| {
            s.menu = Menu::Desk(Some(m));
            s.row = row;
            Reply::Redraw
        };
        match m {
            // (these stay open, or open another)
            M::NewShortcut => return sub(self, Sub::Add, 0),
            M::NewWidget => return self.open_gallery(),
            M::Pages => {
                self.row = 0;
                return self.open_wall();
            }
            M::ArrangeBy => return sub(self, Sub::Arrange, 0),
            M::IconSize => return sub(self, Sub::Size, u8::from(self.small)),
            M::Browse => {
                self.menu = Menu::None;
                return Reply::Open(Place::App(rp_app::system::FILES));
            }
            M::MoreIcons => {
                let n = self.menu_rows().len();
                let next = (usize::from(self.row) / ADD_AT_ONCE + 1) * ADD_AT_ONCE;
                self.row = if next < n { next as u8 } else { 0 };
                return Reply::Redraw;
            }
            M::Add(id) => {
                let Some(id) = self.desk_id(id) else {
                    return Reply::Nothing;
                };
                match self.desk().find(id) {
                    Some(k) => self.take(k),
                    None => {
                        self.put(Tile::icon(id));
                        if self.auto {
                            self.sort_all();
                        }
                    }
                }
                // the list stays open for the next
                return Reply::Animate;
            }
            M::AutoArrange => {
                self.auto = !self.auto;
                if self.auto && self.arrange == Arrange::Placed {
                    self.arrange = Arrange::Name;
                }
                if self.auto {
                    self.sort_all();
                }
                self.changed = true;
                return Reply::Redraw;
            }
            // Windows' own: ticked, an icon let go snaps to the grid (and
            // those off it go to it now); not, it stays where it is let go.
            M::AlignGrid => {
                self.free = !self.free;
                if !self.free {
                    for d in &mut self.desks {
                        d.align();
                    }
                    self.aim();
                }
                self.changed = true;
                return Reply::Animate;
            }
            M::DeskProps => {
                self.menu = Menu::Props;
                self.row = 0;
                return Reply::Redraw;
            }
            _ => {}
        }
        (self.menu, self.row) = (Menu::None, 0);
        match m {
            M::Open => {
                let id = at.and_then(|k| self.desk().get(k)).map(|t| t.id);
                return id.map_or(Reply::Redraw, |id| self.open(id));
            }
            M::Rename => return Reply::Open(not_yet(b"Rename")),
            M::ChangeIcon => return Reply::Open(not_yet(b"Change icon")),
            M::IconProps => return Reply::Open(not_yet(b"Properties")),
            M::NewFolder => return Reply::Open(not_yet(b"New folder")),
            M::Wallpaper => return Reply::Open(Place::Wallpaper),
            M::Move => {
                if let Some(k) = at {
                    self.lift(k, None);
                }
                return Reply::Animate;
            }
            M::Remove => {
                if let Some(k) = at {
                    self.take(k);
                }
            }
            M::By(a) => {
                self.arrange = a;
                self.sort_all();
                self.changed = true;
            }
            M::Size(s) => {
                self.small = s;
                self.changed = true;
            }
            M::Restore => self.restore_defaults(),
            _ => {}
        }
        Reply::Redraw
    }

    /// A tap on the home's target `h`.
    pub(super) fn tap(&mut self, h: HomeHit) -> Reply {
        if matches!(self.menu, Menu::Options(_)) {
            // (outside it, or its X: as it was)
            return match h {
                HomeHit::Way(n) => {
                    self.set_way(n);
                    Reply::Redraw
                }
                HomeHit::Away => self.options_done(false),
                _ => Reply::Nothing,
            };
        }
        if self.chosen.is_some() && !matches!(h, HomeHit::Strip(_)) {
            // away from its strip: done with it
            self.chosen = None;
            return Reply::Redraw;
        }
        match h {
            HomeHit::Tile(k) => {
                let Some(t) = self.desk().get(k) else {
                    return Reply::Nothing;
                };
                match Kind::of(t.id) {
                    // (it has no app: its face is its first key)
                    Some(Kind::Stopwatch) => self.widget_key(k, 0, self.ms),
                    Some(Kind::Game) => Reply::Open(self.games.opens()),
                    Some(kind) => Reply::Open(kind.opens()),
                    None => self.open(t.id),
                }
            }
            HomeHit::Key(k, n) => self.widget_key(k, n, self.ms),
            HomeHit::Way(_) => Reply::Nothing,
            HomeHit::Strip(s) => self.strip_act(s),
            HomeHit::NewWidget => self.open_gallery(),
            HomeHit::NewIcons => {
                self.menu = Menu::Desk(Some(Sub::Add));
                self.row = 0;
                Reply::Redraw
            }
            HomeHit::Row(m) => self.act(m),
            HomeHit::Pick(_) | HomeHit::SizeKey(_) | HomeHit::AddIt | HomeHit::More => {
                let Menu::Gallery(mut g) = self.menu else {
                    return Reply::Nothing;
                };
                match h {
                    HomeHit::Pick(i) => g.show(i),
                    HomeHit::SizeKey(s) => g.size = s,
                    HomeHit::More => g.turn(1),
                    _ => return self.add_widget(g),
                }
                self.menu = Menu::Gallery(g);
                Reply::Redraw
            }
            HomeHit::Away => {
                self.menu = Menu::None;
                Reply::Redraw
            }
            HomeHit::Dots => self.open_wall(),
            HomeHit::Page(p) => self.wall_open(p),
            HomeHit::PageX(p) => self.wall_remove(p),
            HomeHit::Wall => Reply::Nothing,
        }
    }

    /// The strip's key `s` pressed.
    fn strip_act(&mut self, s: StripKey) -> Reply {
        let Some(ch) = self.chosen else {
            return Reply::Nothing;
        };
        match s {
            StripKey::Remove => {
                self.take(ch.k);
                Reply::Redraw
            }
            StripKey::Grip => {
                self.lift(ch.k, None);
                Reply::Animate
            }
            StripKey::Options => {
                let opt = self.desk().get(ch.k).map_or(0, |t| t.opt);
                self.menu = Menu::Options(opt);
                Reply::Redraw
            }
            StripKey::Size => {
                let Some(t) = self.desk().get(ch.k).copied() else {
                    return Reply::Nothing;
                };
                let sizes = Kind::of(t.id).map_or(&[][..], Kind::sizes);
                let n = sizes.len();
                let now = sizes.iter().position(|&s| s == t.size).unwrap_or(0);
                // The next size there is room for.
                for k in 1..n {
                    if let Some(d) = self.desk().sized(ch.k, sizes[(now + k) % n]) {
                        self.desks[usize::from(self.at)] = d;
                        self.changed = true;
                        self.aim();
                        // (it is drawn at its new size where it is)
                        let i = usize::from(ch.k);
                        self.glide.at[i] = at(cells(&d.tiles()[i]));
                        return Reply::Animate;
                    }
                }
                Reply::Nothing
            }
        }
    }

    pub(super) fn home_key(&mut self, k: Key) -> Reply {
        if self.moving.is_some() {
            return self.move_key(k);
        }
        if let Menu::Gallery(mut g) = self.menu {
            return match k {
                // (the centre goes to its sizes first: Down from a widget
                // in the top row is the one under it)
                Key::Enter if !g.sizes && g.kind().sizes().len() > 1 => {
                    g.sizes = true;
                    self.menu = Menu::Gallery(g);
                    Reply::Redraw
                }
                Key::Enter | Key::SoftRight => self.add_widget(g),
                Key::SoftLeft | Key::App => {
                    self.menu = Menu::None;
                    Reply::Redraw
                }
                k => {
                    g.key(k);
                    self.menu = Menu::Gallery(g);
                    Reply::Redraw
                }
            };
        }
        if let Menu::Wall(w) = self.menu {
            return self.wall_key(w, k);
        }
        if let (Menu::Options(_), Some(c)) = (self.menu, self.chosen) {
            let n = self.ways(c.k).len() as u8;
            let on = self.desk().get(c.k).map_or(0, |t| t.opt);
            match k {
                Key::Left => self.set_way(on.saturating_sub(1)),
                Key::Right => self.set_way((on + 1).min(n.saturating_sub(1))),
                Key::Enter | Key::SoftRight => return self.options_done(true),
                Key::SoftLeft | Key::App => return self.options_done(false),
                _ => return Reply::Nothing,
            }
            return Reply::Redraw;
        }
        if self.menu != Menu::None {
            return self.menu_key(k);
        }
        if let Some(ch) = self.chosen {
            let kind = self.desk().get(ch.k).and_then(|t| Kind::of(t.id));
            let keys = kind.map_or(&[][..], Self::strip_keys);
            let n = keys.len() as u8;
            let to = match k {
                Key::Up | Key::Left => ch.key.checked_sub(1).unwrap_or(n.saturating_sub(1)),
                Key::Down | Key::Right => (ch.key + 1) % n.max(1),
                Key::Enter => {
                    return keys
                        .get(usize::from(ch.key))
                        .map_or(Reply::Nothing, |&s| self.strip_act(s));
                }
                Key::SoftRight if keys.contains(&StripKey::Options) => {
                    return self.strip_act(StripKey::Options);
                }
                _ => {
                    self.chosen = None;
                    self.fsel = Some(HomeHit::Tile(ch.k));
                    return Reply::Redraw;
                }
            };
            self.chosen = Some(Chosen { key: to, ..ch });
            return Reply::Redraw;
        }
        if let Some(r) = self.key_inside(k) {
            return r;
        }
        match k {
            Key::Left if self.key_turn(-1) => Reply::Animate,
            Key::Right if self.key_turn(1) => Reply::Animate,
            Key::Up | Key::Down | Key::Left | Key::Right => {
                let (nav, n) = self.home_nav();
                let Some(to) = step(self.fsel, k, &nav[..n]) else {
                    // Up from the top row: the shell's (Start).
                    if k == Key::Up {
                        self.fsel = None;
                    }
                    return Reply::Nothing;
                };
                self.fsel = Some(to.1);
                Reply::Redraw
            }
            Key::Enter => match self.fsel {
                Some(h) => self.tap(h),
                None => Reply::Nothing,
            },
            // Calendar, the home's left softkey (decided 2026-10-12).
            Key::SoftLeft => Reply::Open(Place::App(0)),
            // Edit Today: the focused icon's menu or widget's strip, else
            // the desktop's (D4: "or Edit Today"), so all are reached by
            // the keys.
            Key::SoftRight => {
                self.edit(match self.fsel {
                    Some(HomeHit::Tile(k) | HomeHit::Key(k, _)) => Some(k),
                    _ => None,
                });
                Reply::Redraw
            }
            Key::App => Reply::Nothing,
        }
    }

    /// Thing `k`'s own menu or strip, else the desktop's menu.
    fn edit(&mut self, k: Option<u8>) {
        self.row = 0;
        match k.and_then(|k| Some((k, self.desk().get(k)?.widget()))) {
            Some((k, true)) => self.chosen = Some(Chosen { k, key: 0 }),
            Some((k, false)) => self.menu = Menu::Icon(k),
            None => self.menu = Menu::Desk(None),
        }
    }

    fn menu_key(&mut self, k: Key) -> Reply {
        let rows = self.menu_rows().len() as u8;
        match k {
            Key::Up => {
                self.row = self.row.checked_sub(1).unwrap_or(rows - 1);
                Reply::Redraw
            }
            Key::Down => {
                self.row = (self.row + 1) % rows;
                Reply::Redraw
            }
            Key::Right | Key::Enter => {
                let m = self.menu_rows()[usize::from(self.row.min(rows - 1))];
                let (_, more, _) = self.row_words(m);
                if k == Key::Right && !more {
                    return Reply::Nothing;
                }
                self.act(m)
            }
            Key::Left => {
                if let Menu::Desk(Some(s)) = self.menu {
                    self.menu = Menu::Desk(None);
                    let rows = self.menu_rows();
                    self.row = rows.iter().position(|&m| m == s.row()).unwrap_or(0) as u8;
                    Reply::Redraw
                } else {
                    Reply::Nothing
                }
            }
            Key::SoftLeft | Key::SoftRight | Key::App => {
                self.menu = Menu::None;
                self.row = 0;
                Reply::Redraw
            }
        }
    }

    /// The home's targets for the D-pad: everything on the page.
    pub(super) fn home_nav(&self) -> ([(Rect, HomeHit); grid::CELLS + 1], usize) {
        let mut out = [(Rect::new(0, 0, 0, 0), HomeHit::Wall); grid::CELLS + 1];
        let mut n = 0;
        let there = |(_, t): &(u8, &Tile)| self.there(t.id);
        for (k, t) in (0u8..).zip(self.desk().tiles()).filter(there) {
            out[n] = (cells(t), HomeHit::Tile(k));
            n += 1;
        }
        if n == 0 {
            for h in [HomeHit::NewWidget, HomeHit::NewIcons] {
                if let Some(r) = self.hits.find(h) {
                    out[n] = (r, h);
                    n += 1;
                }
            }
        }
        // Down past the last row: the pages' dots (2B).
        out[n] = (DOTS, HomeHit::Dots);
        (out, n + 1)
    }

    /// One event on the home, then the pages left empty gone once nothing
    /// is being changed.
    pub(super) fn home_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let r = match e {
            Event::Key(k) => self.home_key(k),
            _ => self.home_pen(e, cx),
        };
        self.timer_ask(cx);
        if self.pages > 1 && self.menu == Menu::None && self.moving.is_none() && self.turn.is_none()
        {
            self.prune();
        }
        // The player asked only while its widget is on a page or shown.
        let on = matches!(self.menu, Menu::Gallery(_)) || self.has(Kind::Music);
        if on != self.now.shown() {
            self.now.set_on(on);
        }
        r
    }

    /// The thing whose cells hold `x`, `y`.
    pub(super) fn under(&self, x: u16, y: u16) -> Option<u8> {
        let tiles = self.desk().tiles();
        let off = |t: &Tile| t.free().is_some() && self.there(t.id);
        let at = |t: &Tile| cells(t).contains_point(x, y);
        if let Some(k) = tiles.iter().rposition(|t| off(t) && at(t)) {
            return Some(k as u8);
        }
        let c = x / CW;
        let r = y.checked_sub(VIEW.y)? / CH;
        (c < u16::from(COLS) && r < u16::from(grid::ROWS))
            .then(|| self.desk().on(r as u8 * COLS + c as u8))
            .flatten()
            .filter(|&k| self.there(tiles[usize::from(k)].id))
    }

    fn home_pen(&mut self, e: Event, cx: &Ctx) -> Reply {
        let ms = cx.ms;
        match e {
            Event::PenDown { x, y } => {
                self.fsel = None;
                // a page or thing still sliding to rest is there (its
                // targets are)
                self.turn = None;
                self.glide.end();
                let mut hit = self.hits.at(x, y);
                if self.moving.is_some() {
                    // Carried by the keys: a tap puts it where it lands.
                    if let Some(m) = self.moving.as_mut() {
                        m.tile.at = m.tile.size.near(
                            i32::from(x / CW),
                            (i32::from(y) - i32::from(VIEW.y)) / i32::from(CH),
                        );
                        if self.free && !m.tile.widget() {
                            m.tile.let_go(
                                x.saturating_sub(CW / 2),
                                y.saturating_sub(VIEW.y + CH / 2),
                            );
                        }
                    }
                    self.land();
                    self.put_down();
                    return Reply::Animate;
                }
                let menu = self.menu != Menu::None;
                // The Radar widget's bar: the hour goes with the pen, the
                // page stays.
                if let Some(HomeHit::Key(w, _)) = hit
                    && !menu
                    && self.chosen.is_none()
                    && let Some(r) = self.radar_glass(w)
                {
                    self.radar.down(x, r, ms);
                    return Reply::Redraw;
                }
                if DOTS.contains_point(x, y) {
                    hit = Some(HomeHit::Dots);
                }
                if let Menu::Wall(w) = self.menu
                    && w.from.is_some()
                {
                    // Carried by the arrows: the touch puts it down.
                    self.wall_down(w, false);
                    return Reply::Animate;
                }
                self.press = Some(Press {
                    hit,
                    x,
                    y,
                    ms,
                    held: menu,
                });
                if menu {
                    return Reply::Nothing;
                }
                // The clock's steps for the hold.
                Reply::Animate
            }
            Event::PenMove { x, .. } if self.radar.held() => {
                let is = |t: &&Tile| t.id == Kind::Radar.id();
                let r = self.desk().tiles().iter().find(is).map(|t| glass(cells(t)));
                match r {
                    Some(r) if self.radar.moved(x, r) => Reply::Redraw,
                    _ => Reply::Nothing,
                }
            }
            Event::PenUp { .. } if self.radar.held() => {
                self.radar.up();
                Reply::Nothing
            }
            Event::PenMove { x, y } => {
                if self.moving.is_some_and(|m| m.grab.is_some()) {
                    self.carry_to(x, y);
                    // Held at the screen's side: on to the page there.
                    let dir = i32::from(x >= W - EDGE_PX) - i32::from(x < EDGE_PX);
                    self.edge = match self.edge {
                        _ if dir == 0 => None,
                        Some((d, since)) if d == dir => Some((d, since)),
                        _ => Some((dir, ms)),
                    };
                    return if dir == 0 && !self.glide.on {
                        Reply::Redraw
                    } else {
                        Reply::Animate
                    };
                }
                if self.turn.is_some_and(|t| t.pen.is_some()) {
                    self.turn_to_pen(x, ms);
                    return Reply::Redraw;
                }
                if let Menu::Wall(w) = self.menu {
                    return self.wall_drag(w, x, y);
                }
                let Some(p) = self.press else {
                    return Reply::Nothing;
                };
                if self.menu != Menu::None || p.hit == Some(HomeHit::Dots) {
                    return Reply::Nothing;
                }
                let (dx, dy) = (x.abs_diff(p.x), y.abs_diff(p.y));
                let far = dx.max(dy);
                // Its grip, or a chosen widget itself: lifted as soon as it
                // is dragged.
                if let Some(ch) = self.chosen {
                    let on = p.hit == Some(HomeHit::Strip(StripKey::Grip))
                        || self.under(p.x, p.y) == Some(ch.k)
                            && !matches!(p.hit, Some(HomeHit::Strip(_)));
                    if on && far > 8 {
                        self.lift(ch.k, Some((p.x, p.y)));
                        self.carry_to(x, y);
                        return Reply::Animate;
                    }
                }
                if p.held {
                    // Held, then dragged: lifted (D3).
                    if far > rp_app::scroll::DRAG_PX / 2
                        && let Some(k) = self.under(p.x, p.y)
                    {
                        self.lift(k, Some((p.x, p.y)));
                        self.carry_to(x, y);
                        return Reply::Animate;
                    }
                    return Reply::Nothing;
                }
                // Across: the page follows (R811).
                if dx > rp_app::scroll::DRAG_PX && dx > dy {
                    (self.press, self.chosen) = (None, None);
                    self.turn = Some(Turn {
                        off: 0,
                        from: 0,
                        t0: None,
                        pen: Some((p.x, p.x, p.ms)),
                    });
                    self.turn_to_pen(x, ms);
                    return Reply::Redraw;
                }
                if dy > rp_app::scroll::DRAG_PX {
                    // Off what it began on: no tap, no hold.
                    self.press = None;
                    return Reply::Redraw;
                }
                Reply::Nothing
            }
            Event::PenUp { x, y } => {
                self.edge = None;
                if self.turn.is_some_and(|t| t.pen.is_some()) {
                    self.turn_let_go(x, ms);
                    return Reply::Animate;
                }
                if self.moving.is_some() {
                    // Let go on the softkey that says Cancel: back.
                    if y >= VIEW.bottom() && x >= W / 2 {
                        self.put_back();
                    } else {
                        self.put_down();
                    }
                    return Reply::Animate;
                }
                let Some(p) = self.press.take() else {
                    return Reply::Nothing;
                };
                if let Menu::Wall(w) = self.menu {
                    if w.from.is_some() {
                        self.wall_down(w, y >= VIEW.bottom() && x >= W / 2);
                        return Reply::Animate;
                    }
                    if p.hit == Some(HomeHit::Dots) && DOTS.contains_point(x, y) {
                        // (the dots again: closed)
                        return self.close_wall(self.at);
                    }
                }
                if p.hit == Some(HomeHit::Dots) {
                    return if DOTS.contains_point(x, y) && self.menu == Menu::None {
                        self.open_wall()
                    } else {
                        Reply::Nothing
                    };
                }
                if self.menu != Menu::None {
                    // The gallery turned by a stroke across it.
                    if let Menu::Gallery(mut g) = self.menu
                        && x.abs_diff(p.x) > 60
                    {
                        g.turn(if x < p.x { 1 } else { -1 });
                        self.menu = Menu::Gallery(g);
                        return Reply::Redraw;
                    }
                    // A row acts where the touch went down and came up.
                    return match (p.hit, self.hits.at(x, y)) {
                        (Some(a), Some(b)) if a == b => self.tap(a),
                        _ => Reply::Nothing,
                    };
                }
                if p.held {
                    // Held and let go where it was: its menu or strip.
                    self.chosen = None;
                    self.edit(self.under(p.x, p.y));
                    return Reply::Redraw;
                }
                p.hit.map_or(Reply::Redraw, |h| match self.tap(h) {
                    Reply::Nothing => Reply::Redraw,
                    r => r,
                })
            }
            Event::Tick => {
                let mut on = self.turn_step(ms);
                on |= self.glide.step(ms);
                if let Some((dir, since)) = self.edge {
                    if ms.wrapping_sub(since) >= EDGE_MS {
                        self.edge = self.carry(dir).then_some((dir, ms));
                    }
                    return Reply::Animate;
                }
                if let Some(p) = self.press
                    && !p.held
                    && p.hit != Some(HomeHit::Dots)
                {
                    if ms.wrapping_sub(p.ms) >= HOLD_MS {
                        self.press = Some(Press { held: true, ..p });
                        return Reply::Redraw;
                    }
                    return Reply::Animate;
                }
                if on { Reply::Animate } else { Reply::Nothing }
            }
            _ => Reply::Nothing,
        }
    }

    // ---- kept ----

    /// The arrangement for the settings' record. Five pages full of icons
    /// off the grid are more than it holds: then each is kept by its cell,
    /// and if that is still too much, without the cards' own (put on again
    /// at the next start); so nothing he placed is ever lost whole.
    pub(super) fn keep_into(&self, out: &mut [u8]) -> usize {
        let mut b = [0u8; 9 + N_ITEMS + 1 + 4 * OWN_MOST + PAGES * Desk::KEPT];
        let mut n = 0;
        for (free, own) in [(true, true), (false, true), (false, false)] {
            n = self.kept(&mut b, free, own);
            if n <= out.len() {
                break;
            }
        }
        let n = n.min(out.len());
        out[..n].copy_from_slice(&b[..n]);
        n
    }

    #[inline(never)]
    fn kept(&self, b: &mut [u8], free: bool, own: bool) -> usize {
        b[0] = 4;
        b[1] = u8::from(self.small)
            | (self.arrange as u8) << 3
            | u8::from(self.auto) << 5
            | u8::from(self.free) << 7;
        b[2..8].copy_from_slice(&self.recent);
        b[8..8 + N_ITEMS].copy_from_slice(&self.uses);
        let mut k = 9 + N_ITEMS;
        // Which game each of the cards' own is.
        let used = self.own.iter().rposition(|&n| n != 0).map_or(0, |k| k + 1);
        let used = if own { used } else { 0 };
        b[k] = used as u8;
        k += 1;
        for n in &self.own[..used] {
            b[k..k + 4].copy_from_slice(&n.to_le_bytes());
            k += 4;
        }
        // (a side page with nothing on it isn't kept)
        let mut pages = 0;
        let mut main = 0;
        for p in 0..self.pages {
            // while a thing is in the hand, the pages as they were
            let d = match &self.moving {
                Some(m) if m.from.0 == p => &m.from.1,
                Some(m) if self.at == p => &m.base,
                _ => self.page(p),
            };
            if p == self.main {
                main = pages;
            } else if d.tiles().is_empty() {
                continue;
            }
            let mut one = [0u8; Desk::KEPT];
            let n = d.write(&mut one, free, own);
            b[k..k + n].copy_from_slice(&one[..n]);
            k += n;
            pages += 1;
        }
        b[8 + N_ITEMS] = pages | main << 4;
        k
    }

    pub(super) fn restore_from(&mut self, kept: &[u8]) {
        let done = match kept.split_first() {
            Some((&4, rest)) => self.restore_grid(rest, N_ITEMS, true),
            Some((&3, rest)) => self.restore_grid(rest, N_ITEMS, false),
            Some((&2, rest)) => self.restore_grid(rest, OLD_ITEMS, false),
            Some((&1, rest)) => self.restore_flow(rest),
            _ => None,
        };
        if done.is_some() {
            if kept[0] < 3 {
                // My Device never opened anything: LegacySync where it was
                for d in &mut self.desks {
                    d.stand_in(MY_DEVICE, LEGACYSYNC_ID);
                }
            }
            self.turn = None;
            (self.menu, self.moving, self.chosen, self.fsel) = (Menu::None, None, None, None);
            let d = *self.desk();
            self.glide.rest(&d);
            self.now.set_on(self.has(Kind::Music));
        }
    }

    /// The flags every version keeps.
    fn restore_flags(&mut self, flags: u8) {
        self.small = flags & 1 != 0;
        self.arrange = match flags >> 3 & 3 {
            1 => Arrange::Name,
            2 => Arrange::Type,
            3 => Arrange::Used,
            _ => Arrange::Placed,
        };
        self.auto = flags & 1 << 5 != 0;
        self.free = flags & 1 << 7 != 0;
    }

    /// An arrangement on the grid (version 4; 3 without the cards' `own`;
    /// 2 with the `n` items of its day), whole or not at all.
    fn restore_grid(&mut self, b: &[u8], n: usize, own: bool) -> Option<()> {
        let (&flags, b) = b.split_first()?;
        let (recent, b) = b.split_first_chunk::<6>()?;
        let (used, b) = b.split_at_checked(n)?;
        let (&head, mut b) = b.split_first()?;
        let (pages, main) = (head & 15, head >> 4);
        if pages == 0
            || usize::from(pages) > PAGES
            || main >= pages
            || recent.iter().any(|&id| usize::from(id) >= n)
        {
            return None;
        }
        let mut mine = [0u32; OWN_MOST];
        if own {
            let (&many, rest) = b.split_first()?;
            let (all, rest) = rest.split_at_checked(4 * usize::from(many))?;
            b = rest;
            for (k, w) in all.as_chunks::<4>().0.iter().enumerate() {
                *mine.get_mut(k)? = u32::from_le_bytes(*w);
            }
        }
        let known = |id: u8| mine.get(usize::from(id & !OWN)).is_some_and(|&n| n != 0);
        let mut desks = [Desk::EMPTY; PAGES];
        for d in &mut desks[..usize::from(pages)] {
            (*d, b) = Desk::read(b, |id, size| match Kind::of(id) {
                None if id & OWN != 0 => known(id) && size == Size::One,
                Some(k) => k.sizes().contains(&size),
                None => usize::from(id) < n && size == Size::One,
            })?;
        }
        let mut uses = [0; N_ITEMS];
        uses[..n].copy_from_slice(used);
        (self.recent, self.uses, self.desks) = (*recent, uses, desks);
        (self.own, self.mine.news) = (mine, true);
        (self.pages, self.at, self.main) = (pages, main, main);
        self.restore_flags(flags);
        Some(())
    }

    /// An arrangement from before the grid (version 1): the icons in their
    /// order under the weather and the music, a page's too many on one of
    /// their own.
    fn restore_flow(&mut self, b: &[u8]) -> Option<()> {
        let ids_of = |b: &[u8]| -> Option<()> {
            let mut seen = 0u32;
            for &id in b {
                if usize::from(id) >= OLD_ITEMS || seen & 1 << id != 0 {
                    return None;
                }
                seen |= 1 << id;
            }
            Some(())
        };
        let (&[flags, n], b) = b.split_first_chunk::<2>()?;
        let (ids, b) = b.split_at_checked(usize::from(n))?;
        let (recent, b) = b.split_first_chunk::<6>()?;
        let (used, b) = b.split_first_chunk::<OLD_ITEMS>()?;
        ids_of(ids)?;
        if recent.iter().any(|&id| usize::from(id) >= OLD_ITEMS) {
            return None;
        }
        // The side pages (R811): all of them, or none where anything about
        // them can't be.
        let side = |mut b: &[u8]| -> Option<([Desk; PAGES], u8, u8)> {
            let (&head, rest) = b.split_first()?;
            b = rest;
            let (pages, main) = (head & 15, head >> 4);
            if pages < 2 || usize::from(pages) > PAGES || main >= pages {
                return None;
            }
            let mut desks = [Desk::EMPTY; PAGES];
            for p in (0..pages).filter(|&p| p != main) {
                let (&n, rest) = b.split_first()?;
                let (ids, rest) = rest.split_at_checked(usize::from(n))?;
                ids_of(ids)?;
                for &id in ids {
                    desks[usize::from(p)].add(Tile::icon(id));
                }
                b = rest;
            }
            Some((desks, pages, main))
        };
        let (weather, column) = match flags >> 1 & 3 {
            1 => (Some(Size::Strip), false),
            2 => (None, false),
            3 => (None, true),
            _ => (Some(Size::Wide), false),
        };
        let (desks, pages, main) = side(b).unwrap_or(([Desk::EMPTY; PAGES], 1, 0));
        (self.desks, self.pages, self.at, self.main) = (desks, pages, main, main);
        let mut over = Desk::EMPTY;
        self.desks[usize::from(main)] =
            first_page(weather, column, flags & 1 << 6 == 0, ids, |id| {
                over.add(Tile::icon(id));
            });
        if !over.tiles().is_empty() {
            if usize::from(self.pages) < PAGES {
                let p = self.main + 1;
                self.insert_page(p);
                self.desks[usize::from(p)] = over;
            } else {
                for id in over.icons() {
                    let _ = self
                        .desks
                        .iter_mut()
                        .any(|d| d.add(Tile::icon(id)).is_some());
                }
            }
        }
        (self.own, self.mine.news) = ([0; OWN_MOST], true);
        self.recent = *recent;
        self.uses = [0; N_ITEMS];
        self.uses[..OLD_ITEMS].copy_from_slice(used);
        self.restore_flags(flags);
        Some(())
    }
}
