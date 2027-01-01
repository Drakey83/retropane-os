//! A program's windows: which there are, what is over what, and what has to
//! be painted (ADR-0043 rule 7).
//!
//! Rule 0. Windows CE keeps them in its window server, with a list of
//! rectangles for each window's visible part, worked out again at every
//! change. A program here has the screen, or its place on it, to itself and
//! draws into one picture, so all that is kept is a rectangle a window that
//! must be painted: one bounding box, not a list. A program may be asked to
//! paint a little more than it must; it can't see the difference.
//!
//! Nothing here calls the program: a caller asks what is to be told, lets go
//! of the lock, then tells it, since a window's function may call back in.

use rp_ce_api::handles::{Handle, Table};

/// What is inside it isn't painted with it.
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
/// Takes no input.
pub const WS_DISABLED: u32 = 0x0800_0000;
/// Shown, if what it is in is.
pub const WS_VISIBLE: u32 = 0x1000_0000;
/// Inside another.
pub const WS_CHILD: u32 = 0x4000_0000;

/// Left, top, right and bottom, the last two just outside (`RECT`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    /// Left.
    pub l: i32,
    /// Top.
    pub t: i32,
    /// Right.
    pub r: i32,
    /// Bottom.
    pub b: i32,
}

impl Rect {
    /// From its four numbers.
    #[must_use]
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Self {
        Self { l, t, r, b }
    }

    /// Whether nothing is in it.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.l >= self.r || self.t >= self.b
    }

    /// Whether the place is in it.
    #[must_use]
    pub const fn has(self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }

    /// The part in both; empty is all zeros.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn both(self, o: Self) -> Self {
        let r = Self::new(
            self.l.max(o.l),
            self.t.max(o.t),
            self.r.min(o.r),
            self.b.min(o.b),
        );
        if r.is_empty() { Self::default() } else { r }
    }

    /// The smallest around both.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn around(self, o: Self) -> Self {
        match (self.is_empty(), o.is_empty()) {
            (true, _) => o,
            (_, true) => self,
            _ => Self::new(
                self.l.min(o.l),
                self.t.min(o.t),
                self.r.max(o.r),
                self.b.max(o.b),
            ),
        }
    }

    /// What is left of it with `o` cut out: over, under, left and right of
    /// that; some may be empty.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn without(self, o: Self) -> [Self; 4] {
        let b = self.both(o);
        if b.is_empty() {
            return [self, b, b, b];
        }
        [
            Self::new(self.l, self.t, self.r, b.t),
            Self::new(self.l, b.b, self.r, self.b),
            Self::new(self.l, b.t, b.l, b.b),
            Self::new(b.r, b.t, self.r, b.b),
        ]
    }

    /// Moved; a program's wildest numbers stay numbers.
    #[must_use]
    pub const fn by(self, x: i32, y: i32) -> Self {
        Self::new(
            self.l.saturating_add(x),
            self.t.saturating_add(y),
            self.r.saturating_add(x),
            self.b.saturating_add(y),
        )
    }
}

/// One window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Window {
    /// The window it is in; 0: none.
    pub parent: u32,
    /// `WS_...`.
    pub style: u32,
    /// `WS_EX_...`.
    pub ex_style: u32,
    /// The program's function for its messages.
    pub function: u32,
    /// The program's own word for it (`GWL_USERDATA`).
    pub user: u32,
    /// The window a window without a parent belongs to (`GetParent`); 0: none.
    pub owner: u32,
    /// The stylus goes through it to what is under it.
    pub through: bool,
    /// It goes round others: it covers none of what is under it.
    pub round: bool,
    /// A child's number, another's menu.
    pub id: u32,
    /// Its class's place.
    pub class: u16,
    /// The thread that made it, the only one told of it.
    pub thread: u8,
    /// All of it, in its parent's inside (or on the screen).
    pub frame: Rect,
    /// Its frame's thickness on each side.
    pub edge: Rect,
    /// To be painted, in its own inside; empty: nothing.
    dirty: Rect,
    /// The background is to be wiped first.
    erase: bool,
    /// The one just under it among its parent's; 0: it is the last.
    below: u32,
    /// Its topmost child.
    child: u32,
}

/// All a program has, up to `N`.
pub struct Windows<const N: usize> {
    table: Table<Window, N>,
    /// The topmost without a parent.
    top: u32,
    /// How many times one was painted, or said to be.
    pub painted: u32,
}

impl<const N: usize> Windows<N> {
    /// None, of the program with that number.
    #[must_use]
    pub const fn new(process: u8) -> Self {
        Self {
            table: Table::new(process),
            top: 0,
            painted: 0,
        }
    }

    /// The window of `h`.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn get(&self, h: u32) -> Option<&Window> {
        self.table.get(Handle::from_program(h))
    }

    /// The window of `h`, to change.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn get_mut(&mut self, h: u32) -> Option<&mut Window> {
        self.table.get_mut(Handle::from_program(h))
    }

    /// The topmost inside `parent` (0: of all).
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn first(&self, parent: u32) -> u32 {
        if parent == 0 {
            self.top
        } else {
            self.get(parent).map_or(0, |w| w.child)
        }
    }

    /// Those right inside `parent` (0: the program's own), topmost first.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn inside(&self, parent: u32) -> impl Iterator<Item = u32> + '_ {
        let mut next = self.first(parent);
        core::iter::from_fn(move || {
            let h = next;
            next = self.get(h)?.below;
            Some(h)
        })
    }

    /// The link that says `h` is next: its parent's, or that of the one
    /// over it.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn link(&mut self, h: u32) -> Option<&mut u32> {
        let parent = self.get(h)?.parent;
        let over = self
            .inside(parent)
            .find(|&o| self.get(o).is_some_and(|w| w.below == h));
        match over {
            Some(o) => self.get_mut(o).map(|w| &mut w.below),
            None if parent == 0 => Some(&mut self.top),
            None => self.get_mut(parent).map(|w| &mut w.child),
        }
    }

    /// `w` made, on top of those beside it. `None`: there are too many, or
    /// its parent isn't one.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn open(&mut self, w: Window) -> Option<u32> {
        if w.parent != 0 {
            self.get(w.parent)?;
        }
        let parent = w.parent;
        let below = self.first(parent);
        let new = Window {
            below,
            child: 0,
            dirty: Rect::default(),
            ..w
        };
        let h = self.table.open(new).ok()?.value();
        if parent == 0 {
            self.top = h;
        } else if let Some(p) = self.get_mut(parent) {
            p.child = h;
        }
        self.invalidate(h, None, true);
        Some(h)
    }

    /// `h` put just under `over` (0: on top), among those beside it.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn restack(&mut self, h: u32, over: u32) -> bool {
        let Some(w) = self.get(h).copied() else {
            return false;
        };
        if over == h || (over != 0 && self.get(over).is_none_or(|o| o.parent != w.parent)) {
            return false;
        }
        if let Some(l) = self.link(h) {
            *l = w.below;
        }
        let below = if over == 0 {
            self.first(w.parent)
        } else {
            self.get(over).map_or(0, |o| o.below)
        };
        let to = if over != 0 {
            self.get_mut(over).map(|o| &mut o.below)
        } else if w.parent == 0 {
            Some(&mut self.top)
        } else {
            self.get_mut(w.parent).map(|p| &mut p.child)
        };
        if let Some(to) = to {
            *to = h;
        }
        if let Some(w) = self.get_mut(h) {
            w.below = below;
        }
        self.invalidate(h, None, true);
        true
    }

    /// The one after `h` in `root` and all inside it, each before what is in
    /// it: the order in which windows are told they go.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn after(&self, h: u32, root: u32) -> Option<u32> {
        let w = self.get(h)?;
        if w.child != 0 {
            return Some(w.child);
        }
        let mut at = h;
        while at != root {
            let w = self.get(at)?;
            if w.below != 0 {
                return Some(w.below);
            }
            at = w.parent;
        }
        None
    }

    /// The outermost window `h` is in; itself, if it is in none.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn top_of(&self, h: u32) -> u32 {
        let mut at = h;
        while let Some(p) = self.get(at).map(|w| w.parent).filter(|&p| p != 0) {
            at = p;
        }
        at
    }

    /// Whether `h` is `root` or somewhere inside it.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn is_in(&self, h: u32, root: u32) -> bool {
        let mut at = h;
        while let Some(w) = self.get(at) {
            if at == root {
                return true;
            }
            at = w.parent;
        }
        false
    }

    /// `h` gone, and all inside it: `gone` hears each, the innermost first.
    /// What it covered is to be painted.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn close(&mut self, h: u32, gone: &mut dyn FnMut(u32, Window)) -> bool {
        let Some(w) = self.get(h).copied() else {
            return false;
        };
        self.uncover(h);
        if let Some(l) = self.link(h) {
            *l = w.below;
        }
        let mut at = h;
        loop {
            // down to one with nothing in it, which goes
            while let Some(c) = self.get(at).map(|w| w.child).filter(|&c| c != 0) {
                at = c;
            }
            let Some(old) = self.table.close(Handle::from_program(at)) else {
                return false;
            };
            gone(at, old);
            if at == h {
                return true;
            }
            at = old.parent;
            if let Some(p) = self.get_mut(at) {
                p.child = old.below;
            }
        }
    }

    /// Whether it and all it is in are shown.
    #[must_use]
    pub fn is_shown(&self, h: u32) -> bool {
        let mut at = h;
        while let Some(w) = self.get(at) {
            if w.style & WS_VISIBLE == 0 {
                return false;
            }
            if w.parent == 0 {
                return true;
            }
            at = w.parent;
        }
        false
    }

    /// Its frame and its inside on the screen.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn place(&self, h: u32) -> Option<(Rect, Rect)> {
        let w = self.get(h)?;
        let (mut frame, mut at) = (w.frame, w.parent);
        while let Some(p) = self.get(at) {
            let (x, y) = (
                p.frame.l.saturating_add(p.edge.l),
                p.frame.t.saturating_add(p.edge.t),
            );
            frame = frame.by(x, y);
            at = p.parent;
        }
        let e = w.edge;
        let inside = Rect::new(
            frame.l.saturating_add(e.l),
            frame.t.saturating_add(e.t),
            frame.r.saturating_sub(e.r),
            frame.b.saturating_sub(e.b),
        );
        Some((frame, inside))
    }

    /// The size of its inside (`GetClientRect`).
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn client(&self, h: u32) -> Option<Rect> {
        let (_, i) = self.place(h)?;
        let (w, h) = (i.r.saturating_sub(i.l), i.b.saturating_sub(i.t));
        Some(Rect::new(0, 0, w.max(0), h.max(0)))
    }

    /// The part of its inside that can be seen past the edges of all it is
    /// in, on the screen: where its drawing may land.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn bounds(&self, h: u32) -> Option<Rect> {
        self.past_edges(h, self.place(h)?.1)
    }

    /// The part of `seen`, on the screen, past the edges of all `h` is in.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn past_edges(&self, h: u32, mut seen: Rect) -> Option<Rect> {
        let mut at = self.get(h)?.parent;
        while let Some(p) = self.get(at) {
            seen = seen.both(self.place(at)?.1);
            at = p.parent;
        }
        Some(seen)
    }

    /// `part` of its inside (`None`: all) is to be painted, and what is over
    /// it in windows inside, unless it leaves those alone (`InvalidateRect`).
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn invalidate(&mut self, h: u32, part: Option<Rect>, erase: bool) {
        self.owe(h, part, erase, false);
    }

    /// The same; `bare`: what was over it is gone, so all inside lost its
    /// picture too, whatever the window leaves alone when it paints.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn owe(&mut self, h: u32, part: Option<Rect>, erase: bool, bare: bool) {
        let (Some(all), Some((_, here))) = (self.client(h), self.place(h)) else {
            return;
        };
        let part = part.map_or(all, |p| p.both(all));
        if part.is_empty() {
            return;
        }
        let on_screen = part.by(here.l, here.t);
        let mut at = Some(h);
        while let Some(o) = at {
            let Some((frame, inside)) = self.place(o) else {
                return;
            };
            let all = self.client(o).unwrap_or_default();
            let mine = on_screen
                .by(0i32.saturating_sub(inside.l), 0i32.saturating_sub(inside.t))
                .both(all);
            let hit = !on_screen.both(frame).is_empty();
            let Some(w) = self.get_mut(o) else { return };
            if !mine.is_empty() {
                w.dirty = w.dirty.around(mine);
                w.erase |= erase || o != h;
            }
            at = if hit && (bare || w.style & WS_CLIPCHILDREN == 0) {
                self.after(o, h)
            } else {
                self.past(o, h)
            };
        }
    }

    /// The one after `h` in `root`, leaving out what is inside `h`.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn past(&self, h: u32, root: u32) -> Option<u32> {
        let mut at = h;
        while at != root {
            let w = self.get(at)?;
            if w.below != 0 {
                return Some(w.below);
            }
            at = w.parent;
        }
        None
    }

    /// `part` (`None`: all) needs no painting any more. A piece out of the
    /// middle stays to be painted: one box is kept, never less than is owed.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn validate(&mut self, h: u32, part: Option<Rect>) {
        self.painted = self.painted.wrapping_add(1);
        let Some(w) = self.get_mut(h) else { return };
        let d = w.dirty;
        let Some(p) = part else {
            (w.dirty, w.erase) = (Rect::default(), false);
            return;
        };
        let (wide, high) = (p.l <= d.l && p.r >= d.r, p.t <= d.t && p.b >= d.b);
        if wide && p.b > d.t && p.t <= d.t {
            w.dirty.t = p.b;
        } else if wide && p.t < d.b && p.b >= d.b {
            w.dirty.b = p.t;
        } else if high && p.r > d.l && p.l <= d.l {
            w.dirty.l = p.r;
        } else if high && p.l < d.r && p.r >= d.r {
            w.dirty.r = p.l;
        }
        if w.dirty.is_empty() {
            (w.dirty, w.erase) = (Rect::default(), false);
        }
    }

    /// What `BeginPaint` gives: the part, and whether to wipe it first. It
    /// is owed no longer.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn paint(&mut self, h: u32) -> Option<(Rect, bool)> {
        self.painted = self.painted.wrapping_add(1);
        let w = self.get_mut(h)?;
        Some((core::mem::take(&mut w.dirty), core::mem::take(&mut w.erase)))
    }

    /// The part still to be painted (`GetUpdateRect`).
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn owed(&self, h: u32) -> Rect {
        self.get(h).map_or(Rect::default(), |w| w.dirty)
    }

    /// A window of `thread`'s to be painted that `wanted` takes. Of those on
    /// the screen itself the topmost first, as Windows does: one behind that
    /// never says it painted would keep a dialog over it from ever being
    /// drawn. In each from the bottom up, and each before what is in it, so
    /// none is painted over. What lies wholly under others isn't asked for
    /// until it is seen.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn to_paint(&self, thread: u8, wanted: &dyn Fn(u32) -> bool) -> Option<u32> {
        let fits = |top: u32, h: u32, w: &Window| {
            w.thread == thread
                && !w.dirty.is_empty()
                && wanted(h)
                && self.is_shown(h)
                && !self.is_under(top, h, w.dirty)
        };
        self.inside(0).find_map(|top| {
            if fits(top, top, self.get(top)?) {
                Some(top)
            } else {
                self.search(top, &|h, w| fits(top, h, w))
            }
        })
    }

    /// Whether `part` of `h`'s inside is all behind the windows over `top`,
    /// the one on the screen that `h` is or is in.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn is_under(&self, top: u32, h: u32, part: Rect) -> bool {
        let Some((_, i)) = self.place(h) else {
            return false;
        };
        let mut parts = alloc::vec![part.by(i.l, i.t)];
        for o in self.inside(0).take_while(|&o| o != top) {
            let covers = self
                .get(o)
                .is_some_and(|w| w.style & WS_VISIBLE != 0 && !w.round);
            if let (true, Some((f, _))) = (covers, self.place(o)) {
                parts = parts
                    .iter()
                    .flat_map(|p| p.without(f))
                    .filter(|p| !p.is_empty())
                    .collect();
            }
        }
        parts.is_empty()
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn search(&self, parent: u32, wanted: &dyn Fn(u32, &Window) -> bool) -> Option<u32> {
        // (the last found among those beside each other is the lowest)
        self.inside(parent)
            .filter_map(|h| {
                if wanted(h, self.get(h)?) {
                    Some(h)
                } else {
                    self.search(h, wanted)
                }
            })
            .last()
    }

    /// What `h` covers, for those under it: it goes, moves or hides.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn uncover(&mut self, h: u32) {
        let (Some((frame, _)), Some(w)) = (self.place(h), self.get(h).copied()) else {
            return;
        };
        if !self.is_shown(h) {
            return;
        }
        let mut under = w.below;
        while let Some(u) = self.get(under).copied() {
            self.expose(under, frame);
            under = u.below;
        }
        if w.parent != 0 {
            // (only itself: those beside `h` over it lost nothing)
            self.expose_only(w.parent, frame);
        }
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn expose(&mut self, h: u32, on_screen: Rect) {
        if let Some((_, i)) = self.place(h) {
            let part = on_screen.by(0i32.saturating_sub(i.l), 0i32.saturating_sub(i.t));
            self.owe(h, Some(part), true, true);
        }
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn expose_only(&mut self, h: u32, on_screen: Rect) {
        let (Some((_, i)), Some(all)) = (self.place(h), self.client(h)) else {
            return;
        };
        let part = on_screen.by(0i32.saturating_sub(i.l), 0i32.saturating_sub(i.t));
        if let Some(w) = self.get_mut(h) {
            let part = part.both(all);
            w.dirty = w.dirty.around(part);
            w.erase |= !part.is_empty();
        }
    }

    /// `ShowWindow`: whether it was shown before.
    pub fn show(&mut self, h: u32, on: bool) -> bool {
        let Some(was) = self.get(h).map(|w| w.style & WS_VISIBLE != 0) else {
            return false;
        };
        if was && !on {
            self.uncover(h);
        }
        if let Some(w) = self.get_mut(h) {
            w.style = w.style & !WS_VISIBLE | if on { WS_VISIBLE } else { 0 };
        }
        if on && !was {
            self.invalidate(h, None, true);
        }
        was
    }

    /// `h` put at `frame` in its parent's inside.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn put(&mut self, h: u32, frame: Rect) -> bool {
        match self.get(h).map(|w| w.frame) {
            None => return false,
            Some(f) if f == frame => return true,
            Some(_) => self.uncover(h),
        }
        if let Some(w) = self.get_mut(h) {
            w.frame = frame;
            w.dirty = Rect::default();
        }
        self.invalidate(h, None, true);
        true
    }

    /// The window at a place on the screen: the topmost, the innermost, that
    /// is shown. One switched off lets what it is in have the touch, if it is
    /// inside another, as Windows does.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn at(&self, x: i32, y: i32) -> Option<u32> {
        let mut found = None;
        let mut parent = 0;
        loop {
            let hit = self.inside(parent).find(|&h| {
                self.get(h).is_some_and(|w| {
                    let off = w.style & WS_DISABLED != 0 && w.parent != 0;
                    w.style & WS_VISIBLE != 0 && !off && !w.through
                }) && self.place(h).is_some_and(|(f, _)| f.has(x, y))
            });
            let Some(h) = hit else { return found };
            found = hit;
            if self.place(h).is_none_or(|(_, i)| !i.has(x, y)) {
                return found;
            }
            parent = h;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOWN: u32 = WS_VISIBLE;

    fn w(parent: u32, style: u32, frame: Rect) -> Window {
        Window {
            parent,
            style,
            frame,
            ..Window::default()
        }
    }

    fn r(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect::new(l, t, r, b)
    }

    /// A main window with two children that overlap, the second over the
    /// first, and one inside the first.
    fn some(style: u32) -> (Windows<8>, [u32; 4]) {
        let mut all = Windows::new(0);
        let mut main = w(0, style, r(0, 26, 240, 320));
        main.edge = r(1, 1, 1, 1);
        let main = all.open(main).unwrap();
        let a = all.open(w(main, SHOWN, r(10, 10, 110, 110))).unwrap();
        let b = all.open(w(main, SHOWN, r(60, 60, 160, 160))).unwrap();
        let c = all.open(w(a, SHOWN, r(80, 80, 200, 200))).unwrap();
        (all, [main, a, b, c])
    }

    fn painted(all: &mut Windows<8>) -> Vec<u32> {
        let mut v = vec![];
        while let Some(h) = all.to_paint(0, &|_| true) {
            all.paint(h);
            v.push(h);
            assert!(v.len() < 9);
        }
        v
    }

    #[test]
    fn places_add_up_and_are_cut_by_what_they_are_in() {
        let (all, [main, a, _, c]) = some(SHOWN);
        assert_eq!(all.client(main), Some(r(0, 0, 238, 292)));
        assert_eq!(all.place(a).unwrap().0, r(11, 37, 111, 137));
        assert_eq!(all.place(c).unwrap().0, r(91, 117, 211, 237));
        assert_eq!(all.bounds(c), Some(r(91, 117, 111, 137)));
    }

    #[test]
    fn the_touch_goes_to_the_innermost_on_top() {
        let (mut all, [main, a, b, c]) = some(SHOWN);
        assert_eq!(all.at(100, 130), Some(b), "over what is inside a");
        assert_eq!(all.at(20, 50), Some(a));
        assert_eq!(all.at(0, 26), Some(main), "its frame");
        assert_eq!(all.at(0, 0), None);
        assert!(all.restack(a, 0));
        assert_eq!(all.at(100, 130), Some(c));
        all.get_mut(c).unwrap().style |= WS_DISABLED;
        assert_eq!(all.at(100, 130), Some(a));
        assert!(all.show(a, false));
        assert_eq!(all.at(100, 130), Some(b));
        assert!(all.restack(b, a) && !all.restack(b, b) && !all.restack(b, c));
        assert_eq!(all.inside(main).collect::<Vec<_>>(), [a, b]);
    }

    #[test]
    fn painting_goes_from_the_bottom_up() {
        let (mut all, [main, a, b, c]) = some(SHOWN);
        assert_eq!(painted(&mut all), [main, a, c, b]);
        all.invalidate(main, Some(r(0, 0, 20, 20)), false);
        assert_eq!(all.owed(a), r(0, 0, 10, 10));
        assert!(all.owed(b).is_empty() && all.owed(c).is_empty());
        assert_eq!(all.paint(main), Some((r(0, 0, 20, 20), false)));
        assert_eq!(all.paint(a), Some((r(0, 0, 10, 10), true)));
        // one that leaves its children alone
        let (mut all, [main, ..]) = some(SHOWN | WS_CLIPCHILDREN);
        painted(&mut all);
        all.invalidate(main, None, true);
        assert_eq!(painted(&mut all), [main]);
        // hidden: owed, not asked for
        all.show(main, false);
        all.invalidate(main, None, true);
        assert_eq!(painted(&mut all), []);
        all.show(main, true);
        assert_eq!(painted(&mut all)[0], main);
        assert_eq!(all.to_paint(1, &|_| true), None, "another thread's");
    }

    #[test]
    fn the_topmost_is_painted_first_and_what_is_covered_waits() {
        let mut all = Windows::<8>::new(1);
        let behind = all.open(w(0, SHOWN, r(0, 0, 240, 320))).unwrap();
        let over = all.open(w(0, SHOWN, r(0, 0, 240, 200))).unwrap();
        all.restack(over, 0);
        // (it never says it painted: the one over it is drawn all the same)
        assert_eq!(all.to_paint(0, &|_| true), Some(over));
        all.paint(over);
        assert_eq!(all.to_paint(0, &|_| true), Some(behind));
        // all that is owed is out of sight: not asked for until it is seen
        all.paint(behind);
        all.invalidate(behind, Some(r(0, 0, 50, 50)), true);
        assert_eq!(all.to_paint(0, &|_| true), None);
        all.show(over, false);
        assert_eq!(all.to_paint(0, &|_| true), Some(behind));
    }

    #[test]
    fn what_goes_or_moves_uncovers_what_was_under_it() {
        let (mut all, [main, a, b, c]) = some(SHOWN);
        painted(&mut all);
        assert!(all.put(b, r(150, 150, 170, 170)));
        assert_eq!(all.owed(a), r(50, 50, 100, 100));
        assert_eq!(all.owed(main), r(60, 60, 160, 160));
        assert!(!all.owed(c).is_empty());
        painted(&mut all);
        let mut gone = vec![];
        assert!(all.close(a, &mut |h, _| gone.push(h)));
        assert_eq!(gone, [c, a], "the innermost first");
        assert_eq!(painted(&mut all), [main]);
        assert!(all.get(a).is_none() && !all.close(a, &mut |_, _| ()));
        assert_eq!(all.inside(main).collect::<Vec<_>>(), [b]);
        assert!(all.close(main, &mut |_, _| ()));
        assert_eq!(all.inside(0).count(), 0);
    }

    #[test]
    fn a_dropped_list_gone_shows_the_button_that_was_under_it() {
        let (mut all, [main, a, ..]) = some(SHOWN | WS_CLIPCHILDREN);
        let list = all.open(Window {
            frame: r(0, 0, 400, 400),
            style: SHOWN,
            ..Window::default()
        });
        painted(&mut all);
        all.restack(list.unwrap(), 0);
        painted(&mut all);
        assert!(all.close(list.unwrap(), &mut |_, _| ()));
        assert!(!all.owed(main).is_empty() && !all.owed(a).is_empty());
    }

    #[test]
    fn the_family_is_told_from_the_outside_in() {
        let (all, [main, a, b, c]) = some(SHOWN);
        let mut at = main;
        let mut told = vec![main];
        while let Some(h) = all.after(at, main) {
            told.push(h);
            at = h;
        }
        assert_eq!(told, [main, b, a, c]);
        assert_eq!(all.after(b, b), None, "nothing past its own");
        assert!(all.is_in(c, main) && !all.is_in(b, a) && !all.is_in(0, main));
    }

    #[test]
    fn part_of_it_painted_is_owed_no_longer() {
        let (mut all, [main, ..]) = some(SHOWN);
        painted(&mut all);
        all.invalidate(main, Some(r(0, 0, 100, 100)), true);
        all.validate(main, Some(r(20, 20, 40, 40)));
        assert_eq!(all.owed(main), r(0, 0, 100, 100), "a hole isn't kept");
        all.validate(main, Some(r(-5, -5, 200, 30)));
        assert_eq!(all.owed(main), r(0, 30, 100, 100));
        all.validate(main, Some(r(90, 0, 100, 100)));
        assert_eq!(all.owed(main), r(0, 30, 90, 100));
        all.validate(main, None);
        assert!(all.owed(main).is_empty());
    }

    #[test]
    fn a_full_table_and_wild_numbers_are_survived() {
        let mut all: Windows<2> = Windows::new(0);
        let big = all.open(w(0, SHOWN, r(i32::MIN, i32::MIN, i32::MAX, i32::MAX)));
        let big = big.unwrap();
        assert!(all.open(w(1234, SHOWN, r(0, 0, 1, 1))).is_none());
        let in_it = r(i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        let odd = all.open(w(big, SHOWN, in_it)).unwrap();
        assert!(all.open(w(0, SHOWN, r(0, 0, 1, 1))).is_none(), "full");
        all.invalidate(big, Some(r(i32::MIN, 0, i32::MAX, i32::MAX)), true);
        assert!(all.owed(odd).is_empty());
        assert_eq!(all.at(5, 5), Some(big));
        assert!(all.put(big, r(0, 0, 10, 10)));
    }
}
