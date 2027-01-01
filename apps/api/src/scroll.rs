//! The kit's one scroll (R414: moved here from the shell's motion.rs so every app's lists move as the shell's do). A
//! list's scroll as the pen moves it (2026-10-30; pull-to-scroll and the rebound): it follows the pen 1:1, keeps going
//! after a flick and slows down, and past either end gives way (a rubber band) then springs back.
//!
//! Fixed point throughout (the PXA270 has no FPU): positions in 1/256 px,
//! speeds in 1/256 px a millisecond, stepped a millisecond at a time, so the
//! same pen gives the same movement on the device, in the preview and in
//! the tests.
//!
//! Iterate, don't imitate (rule 0): WM5 lists moved a row per D-pad press
//! or by a scroll bar, with no momentum; iOS and Android fling with an
//! exponential slow-down and spring back past the ends (the textbook values
//! are a starting point, not the answer). Ours: the same feel in integers,
//! the speed measured over the pen's last 80 ms (its samples come ~7 ms
//! apart on the X51v), and a critically damped spring so a rebound never
//! wobbles. The constants are first drafts to tune on the device (R124's
//! run records the flicks).

/// One pixel.
const PX: i32 = 256;
/// The speed kept per millisecond of a fling, in 1/4096 (0.998: iOS's
/// "normal" deceleration, a first draft).
const KEEP: i32 = 4088;
/// A fling slower than this stops (1/256 px a ms: 0.02 px/ms).
const STOP: i32 = 5;
/// Pen samples older than this don't count towards the speed.
const SPEED_WINDOW_MS: u32 = 80;
/// The spring past an end: stiffness and damping per ms, critically damped
/// (`c = 2 sqrt(k)`), settling in ~250 ms: k = 0.0004, c = 0.04, both in
/// 1/10,000.
const SPRING_K: i32 = 4;
const SPRING_C: i32 = 400;
/// How far past an end a pull may show, as a share of the pull (1/3) and at
/// most this many pixels.
const BAND_MAX_PX: i32 = 120;

/// One list's scroll.
#[derive(Clone, Copy, Debug)]
pub struct Scroll {
    pos: i32,
    max: i32,
    vel: i32,
    /// The pen's last y while it drags.
    pen: Option<i32>,
    /// Where the pen has pulled the content, unbanded (1/256 px), while
    /// dragging: `pos` is this with the band applied past an end.
    raw: i32,
    /// Recent pen samples (ms, y in px), newest last.
    samples: [(u32, i32); 6],
    n: usize,
    last_ms: u32,
}

impl Scroll {
    /// At the top, able to scroll `max_px` (0: content that fits, which
    /// still gives way and springs back).
    #[must_use]
    pub const fn new(max_px: u16) -> Self {
        Self {
            pos: 0,
            max: max_px as i32 * PX,
            vel: 0,
            pen: None,
            raw: 0,
            samples: [(0, 0); 6],
            n: 0,
            last_ms: 0,
        }
    }

    /// How far the content is scrolled, in pixels (negative: pulled down
    /// past the top; past `max`: pulled up past the bottom).
    #[must_use]
    pub const fn offset(&self) -> i32 {
        (self.pos + PX / 2).div_euclid(PX)
    }

    /// The furthest it scrolls, in pixels.
    #[must_use]
    pub const fn max(&self) -> i32 {
        self.max / PX
    }

    /// Whether it is moving by itself (a fling or a rebound).
    #[must_use]
    pub const fn moving(&self) -> bool {
        self.pen.is_none() && (self.vel != 0 || self.pos < 0 || self.pos > self.max)
    }

    /// Whether the pen holds it.
    #[must_use]
    pub const fn held(&self) -> bool {
        self.pen.is_some()
    }

    /// The content's length changed: it scrolls `max_px` now (where it is
    /// kept, inside the new end).
    pub fn set_max(&mut self, max_px: u16) {
        self.set_max_long(u32::from(max_px));
    }

    /// [`Self::set_max`] for a list longer than 65,535 px (a folder of 2,048
    /// files or more); it ends at 8 million.
    pub fn set_max_long(&mut self, max_px: u32) {
        self.max = max_px
            .min((i32::MAX / PX - 1).cast_unsigned())
            .cast_signed()
            * PX;
        if self.pen.is_none() && self.vel == 0 {
            self.pos = self.pos.clamp(0, self.max);
        }
    }

    /// Jumps to `px` (clamped), stopping any movement (the D-pad's rows).
    pub fn set(&mut self, px: i32) {
        self.pos = (px * PX).clamp(0, self.max);
        self.vel = 0;
    }

    /// Moves on by `px` as a fling does, coming to rest there (the
    /// more-below key).
    pub fn glide(&mut self, px: i32, now: u32) {
        // under 512 the friction takes exactly 1 a ms (its rounding), so a
        // speed v runs v * v / 2: 400 px in 450 ms
        let v = (2 * PX * px.clamp(0, 500)).cast_unsigned().isqrt();
        self.vel = v.cast_signed().max(STOP) + 1;
        self.pen = None;
        self.last_ms = now;
    }

    /// The pen takes hold at `y`: a fling stops where it is (as on a
    /// phone, a touch catches a moving list).
    pub fn press(&mut self, y: u16, now: u32) {
        self.vel = 0;
        self.pen = Some(i32::from(y));
        self.raw = self.pos + self.overshoot() * 2;
        self.samples[0] = (now, i32::from(y));
        self.n = 1;
        self.last_ms = now;
    }

    /// Past an end now, in 1/256 px (signed; 0 inside).
    const fn overshoot(&self) -> i32 {
        if self.pos < 0 {
            self.pos
        } else if self.pos > self.max {
            self.pos - self.max
        } else {
            0
        }
    }

    /// The pen moved to `y`: the content follows 1:1 inside, a third as
    /// far past an end (and no further than [`BAND_MAX_PX`]).
    pub fn drag(&mut self, y: u16, now: u32) {
        let Some(last) = self.pen else { return };
        let y = i32::from(y);
        let d = (last - y) * PX;
        self.pen = Some(y);
        if self.n == self.samples.len() {
            self.samples.copy_within(1.., 0);
            self.n -= 1;
        }
        self.samples[self.n] = (now, y);
        self.n += 1;
        self.last_ms = now;
        self.raw += d;
        let band = BAND_MAX_PX * PX;
        self.pos = if self.raw < 0 {
            (self.raw / 3).max(-band)
        } else if self.raw > self.max {
            (self.max + (self.raw - self.max) / 3).min(self.max + band)
        } else {
            self.raw
        };
    }

    /// The pen lifted: the speed of its last 80 ms carries on (or the
    /// spring takes it back inside).
    pub fn release(&mut self, now: u32) {
        if self.pen.take().is_none() {
            return;
        }
        let recent = &self.samples[..self.n];
        let first = recent
            .iter()
            .find(|(t, _)| now.wrapping_sub(*t) <= SPEED_WINDOW_MS)
            .copied();
        let last = recent.last().copied();
        self.vel = match (first, last) {
            (Some((t0, y0)), Some((t1, y1))) if t1 != t0 && now.wrapping_sub(t1) < 40 => {
                (y0 - y1) * PX / t1.wrapping_sub(t0) as i32
            }
            _ => 0,
        };
        // Only away from an end it is pulled past: towards it the spring
        // does the work.
        if self.overshoot() != 0 {
            self.vel = 0;
        }
        self.last_ms = now;
    }

    /// Moves it on to `now` (ms); true if it moved.
    pub fn step(&mut self, now: u32) -> bool {
        let dt = now.wrapping_sub(self.last_ms).min(100);
        self.last_ms = now;
        if !self.moving() {
            return false;
        }
        let before = self.offset();
        for _ in 0..dt {
            let x = self.overshoot();
            if x == 0 {
                self.vel = self.vel * KEEP / 4096;
                if self.vel.abs() < STOP {
                    self.vel = 0;
                }
            } else {
                // Spring: a = -k x - c v.
                let a = (-SPRING_K * x - SPRING_C * self.vel) / 10_000;
                self.vel += if a == 0 { -x.signum() } else { a };
            }
            self.pos += self.vel;
            // Back inside from past an end: it stops at the end.
            let x2 = self.overshoot();
            if x != 0 && (x2 == 0 || x2.signum() != x.signum()) {
                self.pos = if x < 0 { 0 } else { self.max };
                self.vel = 0;
            }
            if self.vel == 0 && self.overshoot() == 0 {
                break;
            }
        }
        self.offset() != before || !self.moving()
    }
}

/// How far a touch moves before it is a drag and not a tap (px): one value
/// for every scroller, app and shell (R841, kit os-0041). Fitted to the
/// 256 recorded presses on the X51v replayed through the touch filter
/// (`rp-touch-cal`'s `a_still_press_wanders_this_far`): a press meant
/// still wanders a median 4 px, p90 12, p98 22, at most 31 (the stylus
/// sliding as it lands, then held), and the deliberate drags start at 61.
/// The textbook 8 px (Android's 8 dp is ~11 px here) read 53 of the 256
/// presses as swipes; 28 px reads 2. A drag still moves by the whole way
/// from where the pen landed, so nothing of the stroke is lost.
pub const DRAG_PX: u16 = 28;

/// A list in an app (R414): its [`Scroll`] and the touch on it, so every
/// app's list follows the stylus, flings and springs back the same way.
#[derive(Clone, Copy, Debug)]
pub struct List {
    /// The scroll.
    pub scroll: Scroll,
    down: Option<(u16, u16)>,
    dragging: bool,
    /// At rest with more below (R809): the screen row its window ends on,
    /// and the key under it naming what comes next.
    more: Option<(u16, crate::Rect)>,
    /// How far a tap on that key moves on (px).
    on: u16,
    /// The window's lower rows under what stands over the page (the
    /// keyboard): the content scrolls that much further, so its last rows
    /// come up past it.
    under_kb: u16,
    /// The content's length ([`List::fit`]'s).
    content: u32,
    /// Its page shows where it stands another way (Songs' letters, R1103):
    /// no more-below key, the rows cut at the foot fade there at rest too.
    pub fades: bool,
}

/// The rows the more-below key takes under a list at rest (R809).
pub const CUE_H: u16 = 34;
/// Less than this left to scroll is the end: no key for a few rows of air.
const END_PX: i32 = 8;

/// A list's share of an event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// Not the list's.
    Not,
    /// Taken, nothing to draw.
    Nothing,
    /// It moved: draw, and keep the frames coming ([`List::moving`]).
    Moved,
    /// A tap at this point (the content's own: the app finds its row).
    Tap(u16, u16),
}

impl List {
    /// Whether a row at `y` (on screen), `h` tall, is drawn in the list's
    /// window `view`: any part of it inside, still or moving, cut at the
    /// window's edge (the user on the X51v, 2026-12-03, R471; R469 had
    /// drawn only whole rows at rest, so the cut ones vanished as a drag
    /// ended).
    #[must_use]
    pub fn shows(&self, view: crate::Rect, y: i32, h: i32) -> bool {
        let (top, bottom) = (i32::from(view.y), i32::from(view.y) + i32::from(view.h));
        y + h > top && y < bottom
    }

    /// At the top, nothing to scroll yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            scroll: Scroll::new(0),
            down: None,
            dragging: false,
            more: None,
            on: 0,
            under_kb: 0,
            content: 0,
            fades: false,
        }
    }

    /// The content's top's offset (px; the rows are drawn this far up).
    #[must_use]
    pub const fn offset(&self) -> i32 {
        self.scroll.offset()
    }

    /// Whether it moves by itself (the app answers `Reply::Animate`).
    #[must_use]
    pub const fn moving(&self) -> bool {
        self.scroll.moving()
    }

    /// The content is `content` px tall in a window `view_h` tall.
    pub fn fit(&mut self, content: u16, view_h: u16) {
        self.fit_long(u32::from(content), view_h);
    }

    /// [`Self::fit`] for content longer than 65,535 px.
    pub fn fit_long(&mut self, content: u32, view_h: u16) {
        // the window as [`Self::window`] shows it (whole tiles), so the
        // list's end still scrolls fully into it
        let h = whole_tiles(crate::Rect::new(0, 0, 1, view_h)).h;
        self.content = content;
        self.scroll
            .set_max_long(content.saturating_sub(u32::from(h.saturating_sub(self.under_kb))));
    }

    /// Back to the top, still.
    pub fn top(&mut self) {
        self.scroll.set(0);
    }

    /// The touch is another's now (a sideways stroke that turns the page):
    /// the list stays where it is.
    pub fn let_go(&mut self, ms: u32) {
        self.down = None;
        self.dragging = false;
        self.scroll.release(ms);
        self.scroll.set(self.offset());
    }

    /// A touch in `view` (the list's window) at `ms`: a drag moves the
    /// list 1:1 and its lift flings it; a touch that didn't move is a tap;
    /// a Tick moves a fling or a rebound on.
    pub fn event(&mut self, e: crate::Event, view: crate::Rect, ms: u32) -> Answer {
        use crate::Event;
        match e {
            Event::PenDown { x, y } if view.contains_point(x, y) => {
                let was = self.scroll.moving();
                self.scroll.press(y, ms);
                self.down = Some((x, y));
                // A touch on a moving list only catches it.
                self.dragging = was;
                Answer::Nothing
            }
            // A new touch elsewhere: the last one's lift was lost (off the
            // page), and this one isn't the list's.
            Event::PenDown { .. } if self.down.is_some() => {
                self.let_go(ms);
                Answer::Not
            }
            Event::PenMove { x, y } if self.down.is_some() => {
                let (x0, y0) = self.down.unwrap_or((x, y));
                // Up and down only: a sideways swipe stays the row's (Tasks'
                // tick and actions).
                if !self.dragging && y.abs_diff(y0) > DRAG_PX && y.abs_diff(y0) >= x.abs_diff(x0) {
                    self.dragging = true;
                }
                if self.dragging {
                    self.scroll.drag(y, ms);
                    return Answer::Moved;
                }
                Answer::Nothing
            }
            // under the last whole row: the key moves on, the rest is air
            Event::PenUp { x, y }
                if !self.dragging
                    && self.down.is_some()
                    && let Some((end, key)) = self.more
                    && y >= end =>
            {
                self.down = None;
                self.scroll.release(ms);
                let (x0, x1) = (key.x.saturating_sub(12), key.right() + 12);
                if x < x0 || x >= x1 {
                    return Answer::Nothing;
                }
                self.scroll.glide(i32::from(self.on), ms);
                Answer::Moved
            }
            Event::PenUp { x, y } if self.down.is_some() => {
                self.down = None;
                if self.dragging {
                    self.dragging = false;
                    self.scroll.drag(y, ms);
                    self.scroll.release(ms);
                    return Answer::Moved;
                }
                self.scroll.release(ms);
                Answer::Tap(x, y)
            }
            Event::Tick if self.scroll.moving() => {
                self.scroll.step(ms);
                Answer::Moved
            }
            _ => Answer::Not,
        }
    }

    /// Opens the list's window `view` in `f` (inside the clip already
    /// there): the commands after it, up to the next `Clip`, are its rows,
    /// drawn at `view.y - offset` (R414: `Cmd::Moving`, so a renderer may
    /// compose the window from its content drawn once). Returns the clip
    /// to put back after the rows (`Cmd::Clip { r: outer }`).
    pub fn window(&self, f: &mut crate::Frame, view: crate::Rect) -> crate::Rect {
        let outer = f.clip_now();
        let r = whole_tiles(view).intersect(&outer);
        // Content row c is drawn at view.y - offset + c: from the
        // window's own top, offset + (r.y - view.y).
        let offset = self.offset() + i32::from(r.y) - i32::from(view.y);
        f.push(crate::Cmd::Moving { r, offset });
        outer
    }

    /// Closes the list's window ([`Self::window`]; `outer`: what it gave), its content's
    /// length told by [`Self::fit`] first. At rest with more below (R809, the pick B) the
    /// window ends on the last whole row and a glass key under it names what comes next; a
    /// tap on it moves on.
    ///
    /// No edge is a hard line (2026-12-16): where rows go on past the
    /// window they fade into the page, at its top and its bottom, by as
    /// many rows as have gone past, so nothing pops in as a drag starts; at
    /// rest the last row's card runs on under the key and fades there, no
    /// words cut. Moving, the 3D core lays the backdrop it already holds
    /// over the edge: no row drawn for it.
    pub fn close(
        &mut self,
        f: &mut crate::Frame,
        cx: &crate::Ctx,
        view: crate::Rect,
        outer: crate::Rect,
    ) {
        self.more = None;
        let win = self.shown(view, outer);
        let shown = win;
        let left = self.scroll.max() - self.offset();
        let dim = f.dim_behind(shown);
        let gone = |px: i32| px.clamp(0, i32::from(crate::FADE_H.min(shown.h / 4))) as u16;
        let (over, under) = (gone(self.offset()), gone(left));
        let top = crate::Cmd::Fade {
            r: crate::Rect::new(shown.x, shown.y, shown.w, over),
            dim,
            up: true,
        };
        if !self.rests(win) {
            f.push(crate::Cmd::Clip { r: outer });
            if over > 0 {
                f.push(top);
            }
            if under > 0 {
                f.push(crate::Cmd::Fade {
                    r: crate::Rect::new(shown.x, shown.bottom() - under, shown.w, under),
                    dim,
                    up: false,
                });
            }
            return;
        }
        let limit = win.bottom() - CUE_H;
        let (end, next) = f.list_rest(limit, cx.fonts.label);
        self.on = end.saturating_sub(view.y);
        // The glass cut there, drawn on past it and faded.
        let mut glass = [None; 4];
        let n = f.glass_at(end, &mut glass);
        f.trim_list(end);
        f.push(crate::Cmd::Clip { r: outer });
        if over > 0 {
            f.push(top);
        }
        if n > 0 && end < shown.bottom() {
            let h = crate::FADE_H.min(shown.bottom() - end);
            let r = crate::Rect::new(shown.x, end, shown.w, h);
            f.push(crate::Cmd::Clip { r });
            for c in glass.into_iter().flatten() {
                f.push(c);
            }
            f.push(crate::Cmd::Fade { r, dim, up: false });
            f.push(crate::Cmd::Clip { r: outer });
        }
        let mut b = [0u8; 24];
        let n = next.map_or(0, |t| {
            let t = f.text_of(t);
            let n = t.len().min(b.len());
            b[..n].copy_from_slice(&t[..n]);
            n
        });
        let words: &[u8] = if n == 0 { b"MORE" } else { &b[..n] };
        self.more = Some((end, crate::kit::more_key(f, cx, win, end, words)));
    }

    /// The part of window `view` inside `outer`, the content's end kept
    /// within reach of it.
    /// [`Self::close`] for a list of plain lines `row` px each that fills
    /// its box (File Explorer's ten to a page): a line standing whole at an
    /// edge is shown whole, one cut there fades by as much of it as shows or
    /// is gone, whichever is less, so the fade grows from nothing as a drag
    /// starts and is gone again as the next line lands. A bar beside the
    /// list says there is more ([`Self::close`]'s last line fades for that).
    pub fn close_rows(
        &mut self,
        f: &mut crate::Frame,
        (view, outer): (crate::Rect, crate::Rect),
        row: u16,
    ) {
        self.more = None;
        let shown = self.shown(view, outer);
        let (off, row) = (self.offset(), i32::from(row.max(1)));
        let dim = f.dim_behind(shown);
        let cut = |past: i32| {
            let c = past.rem_euclid(row);
            c.min(row - c) as u16
        };
        let left = self.scroll.max() - off;
        let over = if off > 0 { cut(off) } else { 0 };
        let under = if left > 0 {
            cut(off + i32::from(shown.bottom()) - i32::from(view.y))
        } else {
            0
        };
        f.push(crate::Cmd::Clip { r: outer });
        for (h, y, up) in [
            (over, shown.y, true),
            (under, shown.bottom().saturating_sub(under), false),
        ] {
            if h > 0 {
                let r = crate::Rect::new(shown.x, y, shown.w, h);
                f.push(crate::Cmd::Fade { r, dim, up });
            }
        }
    }

    fn shown(&mut self, view: crate::Rect, outer: crate::Rect) -> crate::Rect {
        let whole = whole_tiles(view);
        let shown = whole.intersect(&outer);
        // Under the keyboard (the page is cut at its top): those rows are
        // still to come, from this very frame on.
        let hid = if shown.is_empty() {
            0
        } else {
            whole.bottom() - shown.bottom()
        };
        if hid != self.under_kb {
            self.under_kb = hid;
            self.fit_long(self.content, whole.h);
        }
        shown
    }

    /// Whether the more-below key stands under the list now.
    fn rests(&self, shown: crate::Rect) -> bool {
        let left = self.scroll.max() - self.offset();
        !(self.fades || self.dragging || self.moving() || left <= END_PX || shown.h < 4 * CUE_H)
    }

    /// Whether the screen's row `y` is under the list's last whole row (the
    /// more-below key's, or air): nothing of the page is shown there.
    #[must_use]
    pub fn under(&self, y: u16) -> bool {
        self.more.is_some_and(|(end, _)| y >= end)
    }

    /// The window's foot while more lies below: the key's rows are its.
    fn foot(&self, bottom: i32, max_left: i32) -> i32 {
        if max_left > END_PX && !self.fades {
            bottom - i32::from(CUE_H)
        } else {
            bottom
        }
    }

    /// The D-pad's focus on row `r` (on screen, drawn at the list's
    /// offset, perhaps outside the window `view`): the list scrolled just
    /// far enough that the row is inside the window (its top when it is
    /// taller). Returns how far the rows moved up (px; negative: down), so
    /// the caller moves its focus ring with them (R475: every screen by
    /// the D-pad and the stylus alike).
    pub fn reveal(&mut self, r: crate::Rect, view: crate::Rect) -> i32 {
        // the window as shown (K9: whole tiles; the keyboard's rows not)
        let mut view = whole_tiles(view);
        view.h = view.h.saturating_sub(self.under_kb);
        let (top, bottom) = (i32::from(view.y), i32::from(view.y) + i32::from(view.h));
        let (y0, y1) = (i32::from(r.y), i32::from(r.y) + i32::from(r.h));
        let bottom = self.foot(bottom, self.scroll.max() - self.offset());
        let d = if y0 < top {
            y0 - top
        } else if y1 > bottom {
            (y1 - bottom).min(y0 - top)
        } else {
            0
        };
        if d == 0 {
            return 0;
        }
        let before = self.offset();
        self.scroll.set(before + d);
        self.offset() - before
    }

    /// Brings rows `top..top + h` of the content into a window `view_h`
    /// tall (the D-pad's row), moving only as far as needed.
    pub fn show(&mut self, top: i32, h: i32, view_h: i32) {
        let off = self.offset();
        // the window as shown, as [`Self::reveal`]'s (its whole tiles: up
        // to 15 px of the row the D-pad was on lay under the more-below
        // key, and a tap there was the key's, R689)
        let view_h = i32::from(whole_tiles(crate::Rect::new(0, 0, 1, view_h.max(0) as u16)).h)
            - i32::from(self.under_kb);
        if top < off {
            self.scroll.set(top);
        } else if top + h > self.foot(off + view_h, self.scroll.max() - off) {
            // (something as tall as the window keeps its top: a letter
            // jumped to starts the window)
            let to = top + h - self.foot(view_h, self.scroll.max() - off);
            self.scroll.set(to.min(top));
        }
    }
}

impl Default for List {
    fn default() -> Self {
        Self::new()
    }
}

/// K9: a list's window cut to end on a whole 16-row tile, so the 3D
/// compose (whole tiles only) holds all of it. Calendar's 322-row agenda
/// left a 2-row sliver to the 2D frame, changed every frame, and a frame
/// with a 2D part goes aside and is copied (the ruling 2026-10-29: the two
/// shown in one refresh): 29.7 fps on the X51v (os-0037-paging-38, -39).
/// At most 15 rows less window; [`List::fit`] counts the same rows.
#[must_use]
pub const fn whole_tiles(view: crate::Rect) -> crate::Rect {
    let mut v = view;
    if v.h > 16 {
        v.h -= v.h % 16;
    }
    v
}

#[cfg(test)]
mod list_tests {
    use super::*;

    #[test]
    fn the_d_pad_s_row_outside_the_window_is_scrolled_into_it() {
        let mut l = List::new();
        let view = crate::Rect::new(0, 100, 480, 300);
        l.fit(1000, 300);
        // (the window shown is 288 rows, whole tiles: K9)
        // A row under the window: scrolled up by its overhang.
        // and the more-below key's rows (R809).
        assert_eq!(l.reveal(crate::Rect::new(16, 380, 448, 52), view), 78);
        assert_eq!(l.offset(), 78);
        // Inside: nothing moves.
        assert_eq!(l.reveal(crate::Rect::new(16, 200, 448, 52), view), 0);
        // Above it: down by as much.
        assert_eq!(l.reveal(crate::Rect::new(16, 80, 448, 52), view), -20);
        assert_eq!(l.offset(), 58);
        // Past the end: as far as the content goes.
        assert_eq!(
            l.reveal(crate::Rect::new(16, 1500, 448, 52), view),
            712 - 58
        );
    }

    #[test]
    fn a_row_cut_by_the_window_s_edge_is_drawn_still_or_moving() {
        // R471: a row half past the top or the bottom bar shows its half,
        // never vanishes as the list comes to rest.
        let l = List::new();
        let view = crate::Rect::new(0, 100, 480, 300);
        assert!(!l.moving());
        assert!(l.shows(view, 60, 80), "cut by the top");
        assert!(l.shows(view, 360, 80), "cut by the bottom");
        assert!(l.shows(view, 150, 80), "whole");
        assert!(!l.shows(view, 10, 90), "wholly above");
        assert!(!l.shows(view, 400, 80), "wholly below");
    }
    use crate::{Event, Rect};

    const VIEW: Rect = Rect::new(0, 100, 480, 400);

    #[test]
    fn a_drag_moves_it_one_to_one_a_still_touch_is_a_tap_and_a_flick_flies_on() {
        let mut l = List::new();
        l.fit(2000, 400);
        assert_eq!(
            l.event(Event::PenDown { x: 100, y: 300 }, VIEW, 0),
            Answer::Nothing
        );
        assert_eq!(
            l.event(Event::PenUp { x: 101, y: 302 }, VIEW, 80),
            Answer::Tap(101, 302)
        );
        l.event(Event::PenDown { x: 100, y: 400 }, VIEW, 100);
        for k in 1..=10u32 {
            l.event(
                Event::PenMove {
                    x: 100,
                    y: (400 - k * 20) as u16,
                },
                VIEW,
                100 + k * 8,
            );
        }
        assert_eq!(l.offset(), 200, "1:1");
        assert_eq!(
            l.event(Event::PenUp { x: 100, y: 200 }, VIEW, 182),
            Answer::Moved
        );
        assert!(l.moving(), "flung");
        let mut ms = 182;
        while l.moving() && ms < 10_000 {
            ms += 30;
            l.event(Event::Tick, VIEW, ms);
        }
        assert!(l.offset() > 200 && l.offset() <= 1600, "{}", l.offset());
    }

    #[test]
    fn the_d_pads_row_is_brought_into_view() {
        let mut l = List::new();
        l.fit(2000, 400);
        l.show(900, 54, 400);
        assert_eq!(l.offset(), 554 + 34);
        l.show(100, 54, 400);
        assert_eq!(l.offset(), 100);
    }

    /// R414: the window is marked `Moving` inside the clip already set,
    /// its offset counted from the marked window's own top (content row
    /// `screen_y - r.y + offset`), and the old clip comes back to put back.
    #[test]
    fn the_window_is_marked_with_its_contents_offset() {
        let mut l = List::new();
        l.fit(2000, 400);
        l.scroll.set(120);
        let mut f = crate::Frame::new();
        f.clip(Some(Rect::new(0, 150, 480, 600)));
        let outer = l.window(&mut f, VIEW);
        assert_eq!(outer, Rect::new(0, 150, 480, 600));
        let Some(&crate::Cmd::Moving { r, offset }) = f.cmds().last() else {
            panic!("no Moving");
        };
        assert_eq!(r, Rect::new(0, 150, 480, 350));
        // Content row 170 is drawn at 100 - 120 + 170 = 150, r's top.
        assert_eq!(offset, 170);
        assert_eq!(f.clip_now(), r, "it clips as a Clip does");
    }
}
