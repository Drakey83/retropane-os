//! The CPU renderer (ADR-0021): draws an `rp_draw::Frame` into the
//! interface [`Layer`] and flushes the changed rectangles to the 2700G's
//! graphics plane.
//!
//! For each dirty rectangle: clear it, draw every command that meets it
//! (clipped to it), in order. Then one flush of all of them, widened to
//! whole words, in the plane's format. Commands that miss a rectangle cost
//! a bounds check. The MBX renderer (item 69) replaces this whole type and
//! nothing else.

use rp_draw::{Cmd, Drawn, Frame, Renderer};

use crate::Rect;
use crate::layer::{self, Argb, ArgbImage, CLEAR, Layer, Mask, PlaneFormat};

/// The widest gradient (the screen in either orientation).
/// Columns made at a time (a gradient's run on the stack: the stack
/// rule, docs/design/weather-rule0.md P6).
const RUN: usize = 128;
/// The widest picture row widened at once (`Cmd::Pic16`).
const MAX_W: usize = 640;

/// An `rp_draw` rectangle as `rp-gfx`'s.
#[must_use]
pub fn rect(r: rp_draw::Rect) -> Rect {
    Rect::new(
        u32::from(r.x),
        u32::from(r.y),
        u32::from(r.w),
        u32::from(r.h),
    )
}

/// Column `k` of `w` going from `left` to `right`, each channel rounded.
#[must_use]
pub fn gradient_at(left: Argb, right: Argb, k: u32, w: u32) -> Argb {
    let span = w.saturating_sub(1).max(1);
    let k = k.min(span);
    let mut out = 0;
    for shift in [0, 8, 16, 24] {
        let (a, b) = ((left >> shift) & 0xFF, (right >> shift) & 0xFF);
        // a + (b - a) * k / span, rounded, without going negative.
        let v = (a * (span - k) + b * k + span / 2) / span;
        out |= v << shift;
    }
    out
}

/// [`gradient_at`]'s columns in order from column `first`, with no
/// division a column: each channel's quotient and remainder stepped
/// (four divisions a row, where `gradient_at` a column took four each:
/// 140 us a 480-column row on the X51v's CPU as the emulator counts it,
/// and a glass window's rows are written by the dozen, R209). The same
/// values exactly (`steps_are_gradient_at`).
pub struct Gradient {
    /// A channel: its value, the remainder, and a step's two parts.
    ch: [(i32, i32, i32, i32); 4],
    span: i32,
    left: u32,
}

impl Gradient {
    /// From column `first` of `w` going from `left` to `right`.
    #[must_use]
    #[inline(never)]
    pub fn new(left: Argb, right: Argb, first: u32, w: u32) -> Self {
        let span = w.saturating_sub(1).max(1) as i32;
        let k = first.min(span as u32) as i32;
        let mut ch = [(0, 0, 0, 0); 4];
        for (c, shift) in ch.iter_mut().zip([0, 8, 16, 24]) {
            let (a, b) = (
                ((left >> shift) & 0xFF) as i32,
                ((right >> shift) & 0xFF) as i32,
            );
            let n = a * (span - k) + b * k + span / 2;
            *c = (
                n / span,
                n % span,
                (b - a).div_euclid(span),
                (b - a).rem_euclid(span),
            );
        }
        Self {
            ch,
            span,
            left: (span - k) as u32,
        }
    }

    /// The next columns' colours into `out` (the last one's held past the
    /// gradient's end). One copy of the loop, not one a caller (rp-today's
    /// size budget).
    #[inline(never)]
    pub fn fill(&mut self, out: &mut [Argb]) {
        for c in out {
            *c = self.step();
        }
    }

    /// This column's colour; then on to the next (the last one's held).
    #[inline(never)]
    pub fn step(&mut self) -> Argb {
        let mut out = 0;
        let go = self.left > 0;
        self.left = self.left.saturating_sub(1);
        for (c, shift) in self.ch.iter_mut().zip([0, 8, 16, 24]) {
            out |= (c.0 as u32) << shift;
            if go {
                c.0 += c.2;
                c.1 += c.3;
                if c.1 >= self.span {
                    c.1 -= self.span;
                    c.0 += 1;
                }
            }
        }
        out
    }
}

/// Draws frames on the CPU into a layer, out to a plane.
pub struct CpuRenderer<'a> {
    layer: Layer<'a>,
    plane: &'a mut [u8],
    stride: usize,
    fmt: PlaneFormat,
    pics: Option<&'a rp_draw::pics::Pics<'static>>,
    /// Pictures not drawn so far, and the last (R181: never silent).
    pub missed: rp_draw::pics::Misses,
    /// An app's window body ([`Self::set_floor`]).
    floor: Option<(Rect, rp_draw::Rect, Argb, Argb)>,
    /// The window's backdrop picture (a screen of RGB565) and whether this
    /// frame's floor is it ([`Self::set_floor_picture`]).
    floor_px: Option<FloorPx<'a>>,
    floor_is_pic: bool,
    /// Aero glass's streaks on a layer shown over a window's backdrop (the
    /// Weather pages on the page layer): the screen row of the layer's
    /// row 0 ([`Self::set_streaks`]).
    streaks: Option<i32>,
    /// While an Aero panel is drawn on a floor: the backdrop under its
    /// fills lit by the streaks.
    streak_floor: bool,
    /// The look's streaks, the frame's (R542).
    streak_look: rp_draw::frost::Streaks,
    /// The contrast dial's map for panels ([`Frame::dial`], R630).
    dial: rp_draw::DialMap,
}

/// The backdrop picture's pixels, by index (`y * stride + x`): a screen of
/// RGB565 in RAM, or read where it lives (the 3D compose's overlay reads
/// the 2D engine's copy in the 2700G's memory, R757: no 600 KB copy in RAM).
#[derive(Clone, Copy)]
pub enum FloorPx<'a> {
    /// The pixels in RAM.
    Slice(&'a [u16]),
    /// A pixel read by its index.
    Read(&'a dyn Fn(usize) -> Option<u16>),
}

impl FloorPx<'_> {
    fn get(&self, i: usize) -> Option<u16> {
        match self {
            Self::Slice(px) => px.get(i).copied(),
            Self::Read(f) => f(i),
        }
    }
}

impl<'a> CpuRenderer<'a> {
    /// Aero glass drawn with the streaks of a window's glass (R509): the
    /// frames drawn next are a layer shown over a window's backdrop whose
    /// row 0 is screen row `dy` (the Weather pages on the page layer), or
    /// `None` (the streaks only inside a floor's window).
    pub fn set_streaks(&mut self, dy: Option<i32>) {
        self.streaks = dy;
    }

    /// Draws into `layer`, flushing to `plane` (rows `stride` bytes apart,
    /// the layer's size) in `fmt`.
    pub fn new(layer: Layer<'a>, plane: &'a mut [u8], stride: usize, fmt: PlaneFormat) -> Self {
        Self {
            layer,
            plane,
            stride,
            fmt,
            pics: None,
            missed: rp_draw::pics::Misses::default(),
            floor: None,
            floor_px: None,
            floor_is_pic: false,
            streaks: None,
            streak_floor: false,
            streak_look: rp_draw::frost::Streaks::DARK,
            dial: rp_draw::DialMap::NONE,
        }
    }

    /// An app's own window, as the 2D engine's renderer has it
    /// (`set_floor` there): inside `r` what is under everything is the
    /// row `left` to `right` (opaque), so glass sets the window's colour
    /// under it, not the wallpaper. Taken from each frame drawn.
    fn set_floor(&mut self, floor: Option<(rp_draw::Rect, Argb, Argb)>) {
        self.floor = floor.map(|(r, a, b)| (rect(r), r, a | 0xFF00_0000, b | 0xFF00_0000));
    }

    /// The window's backdrop picture, as the 2D engine's renderer has it
    /// (`set_floor_picture` there): a screen of RGB565, read where a frame
    /// whose floor is the picture would read the wallpaper.
    pub fn set_floor_picture(&mut self, px: Option<&'a [u16]>) {
        self.floor_px = px.map(FloorPx::Slice);
    }

    /// [`Self::set_floor_picture`] read a pixel at a time where it lives.
    pub fn set_floor_reader(&mut self, read: Option<&'a dyn Fn(usize) -> Option<u16>>) {
        self.floor_px = read.map(FloorPx::Read);
    }

    /// Sets `to` to `col(x)` per column, over the floor where there is one
    /// (the rule every fill and gradient takes; outside it, as before).
    /// A run of columns at a time on the stack ([`RUN`]): the rows outside
    /// the floor take it as it is, then it is blended over the floor for
    /// the rows inside (the device's stack, emu-apps' measurement).
    #[inline(never)]
    /// `(left, right, x0, span)`: column `x` takes the gradient's
    /// `x - x0` of `span` (`left == right`: one colour). One copy of it,
    /// not one per caller (rp-today's size budget).
    fn set_columns(&mut self, to: Rect, (left, right, x0, span): (Argb, Argb, u32, u32)) {
        if to.is_empty() {
            return;
        }
        let Some((fr, d, a, b)) = self.floor else {
            self.columns_plain(to, (left, right, x0, span));
            return;
        };
        let inside = fr.intersect(&to);
        if inside.is_empty() {
            self.columns_plain(to, (left, right, x0, span));
            return;
        }
        let (top, bottom) = (inside.y, inside.bottom());
        let pic = self.floor_px.filter(|_| self.floor_is_pic);
        let stride = self.layer.bounds().w as usize;
        // In runs of RUN columns, each run's gradient started at its own
        // column (exact: `Gradient::new` computes any column directly), so
        // no whole row sits on the stack (the stack rule, R630).
        let mut g = Gradient::new(left, right, to.x - x0, span);
        let mut cols = [0; RUN];
        let mut run = [0; RUN];
        for k0 in (0..to.w).step_by(RUN) {
            let n = (to.w - k0).min(RUN as u32);
            let (x, cols) = (to.x + k0, &mut cols[..n as usize]);
            g.fill(cols);
            for y in [to.y..top, bottom..to.bottom()] {
                if !y.is_empty() {
                    self.layer
                        .fill_columns(Rect::new(x, y.start, n, y.end - y.start), cols);
                }
            }
            // The floor's own gradient from this run's first floor column
            // (`x - fr.x`, as the whole row stepped it).
            let floor_at = |x: u32| Gradient::new(a, b, x.max(fr.x) - fr.x, u32::from(d.w));
            let in_floor = |x: u32| x >= fr.x && x < fr.right();
            if let Some(px) = pic {
                // The backdrop picture: each row its own pixels under the
                // columns (widened as the engine widens RGB565: the top
                // bits).
                for y in top..bottom {
                    for (i, c) in run.iter_mut().take(n as usize).enumerate() {
                        let xi = x + i as u32;
                        *c = cols[i];
                        if in_floor(xi)
                            && let Some(p) = px.get(y as usize * stride + xi as usize)
                        {
                            // Widened as the engine widens RGB565: each
                            // channel's top bits repeated below it.
                            let p = u32::from(p);
                            let (r, g, b) = (p >> 11, (p >> 5) & 0x3F, p & 0x1F);
                            let under = 0xFF00_0000
                                | ((r << 3) | (r >> 2)) << 16
                                | ((g << 2) | (g >> 4)) << 8
                                | ((b << 3) | (b >> 2));
                            let under = if self.streak_floor {
                                rp_draw::frost::lit(
                                    under,
                                    xi as usize,
                                    y as usize,
                                    self.streak_look,
                                )
                            } else {
                                under
                            };
                            *c = layer::over(cols[i], under);
                        }
                    }
                    self.layer
                        .fill_columns(Rect::new(x, y, n, 1), &run[..n as usize]);
                }
            } else if self.streak_floor {
                // The streaks are per pixel: row by row, each over its
                // floor pixel lit.
                for y in top..bottom {
                    let mut f = floor_at(x);
                    for (i, c) in run.iter_mut().take(n as usize).enumerate() {
                        let xi = x + i as u32;
                        *c = if in_floor(xi) {
                            let under = rp_draw::frost::lit(
                                f.step(),
                                xi as usize,
                                y as usize,
                                self.streak_look,
                            );
                            layer::over(cols[i], under)
                        } else {
                            cols[i]
                        };
                    }
                    self.layer
                        .fill_columns(Rect::new(x, y, n, 1), &run[..n as usize]);
                }
            } else {
                let mut f = floor_at(x);
                for (i, c) in cols.iter_mut().enumerate() {
                    if in_floor(x + i as u32) {
                        *c = layer::over(*c, f.step());
                    }
                }
                self.layer
                    .fill_columns(Rect::new(x, top, n, bottom - top), cols);
            }
        }
    }

    /// Columns with no floor under them, in runs ([`Self::set_columns`]).
    fn columns_plain(&mut self, to: Rect, (left, right, x0, span): (Argb, Argb, u32, u32)) {
        let mut g = Gradient::new(left, right, to.x - x0, span);
        let mut cols = [0; RUN];
        for k0 in (0..to.w).step_by(RUN) {
            let n = (to.w - k0).min(RUN as u32);
            let cols = &mut cols[..n as usize];
            g.fill(cols);
            self.layer
                .fill_columns(Rect::new(to.x + k0, to.y, n, to.h), cols);
        }
    }

    /// The picture store `Cmd::Pic` reads from (none: they draw nothing).
    pub fn set_pics(&mut self, pics: &'a rp_draw::pics::Pics<'static>) {
        self.pics = Some(pics);
    }

    /// The layer as drawn (tests, screenshots).
    #[must_use]
    pub fn layer(&self) -> &Layer<'a> {
        &self.layer
    }

    /// The layer's pixels as scratch while this renderer draws nothing (Game
    /// Mode keeps the screen shown there, `rp-today`); whatever is left in
    /// them is drawn over by the next draw's damage, so a caller that may
    /// leave anything clears them first.
    pub fn scratch(&mut self) -> &mut [Argb] {
        self.layer.pixels_mut().0
    }

    /// Paints `r` of the layer with `paint(pixels, stride)` (what the
    /// draw commands can't: Hourly's curve, a line per pixel), then flushes
    /// `r` out to the plane as a draw does.
    pub fn paint(&mut self, r: Rect, paint: impl FnOnce(&mut [Argb], usize)) {
        let r = r.intersect(&self.layer.bounds());
        if r.is_empty() {
            return;
        }
        let (px, stride) = self.layer.pixels_mut();
        paint(px, stride);
        let out = [crate::dirty::widen(r).intersect(&self.layer.bounds())];
        let _ = layer::flush(&self.layer.view(), self.fmt, self.plane, self.stride, &out);
    }

    /// The plane's bytes (tests).
    #[must_use]
    pub fn plane(&self) -> &[u8] {
        self.plane
    }

    /// The frame's moving list (its first [`Cmd::Moving`], R414) drawn
    /// alone: its window's part on screen rows `rows` (clipped to the
    /// window and the layer, which may be a strip: [`Layer::at_row`])
    /// cleared to [`CLEAR`], then the list's own commands over it with no
    /// floor: the rows' pixels with their alpha, the content a compositor
    /// (the 3D core) lays over the window's backdrop. Over that backdrop
    /// they give [`Renderer::draw`]'s pixels within rounding (straight
    /// alpha's `over` is associative up to it: a fill over the floor and
    /// text over that, against text over the fill laid over the floor).
    /// Returns the window and its offset; `None` (nothing drawn) when the
    /// frame has no moving list. Nothing goes to the plane.
    pub fn draw_moving(&mut self, frame: &Frame, rows: Rect) -> Option<(rp_draw::Rect, i32)> {
        let floor = self.floor.take();
        let mut found = None;
        let mut clip = Rect::default();
        for cmd in frame.cmds() {
            match *cmd {
                Cmd::Moving { r, offset } if found.is_none() => {
                    found = Some((r, offset));
                    clip = rect(r).intersect(&rows).intersect(&self.layer.bounds());
                    self.layer.fill(clip, CLEAR);
                }
                // The list ends at the next clip (or a second list).
                Cmd::Moving { .. } | Cmd::Clip { .. } => clip = Rect::default(),
                _ if clip.is_empty() => {}
                _ => {
                    if !rect(cmd.bounds(frame)).intersect(&clip).is_empty() {
                        self.command(frame, cmd, clip);
                    }
                }
            }
        }
        self.floor = floor;
        found
    }

    /// The moving list's overlay in `area` ([`Frame::over_cmds`], R420:
    /// what lies over the list, Contacts' letter strip) drawn alone into
    /// the layer's `rows`, over clear: `area` cleared there, then each of
    /// its commands in its clip. Text and pictures draw over what is there;
    /// fills and panels over the frame's floor, opaque (as
    /// [`Renderer::draw`] sets them), so laid over the window composed
    /// without it, it gives [`Renderer::draw`]'s pixels within rounding (a
    /// glass corner's curve over the rows aside: lit there, unlit here).
    /// The floor picture, where the frame's floor is it, is the one given
    /// ([`Self::set_floor_picture`], [`Self::set_floor_reader`]). Nothing
    /// goes to the plane.
    pub fn draw_over(&mut self, frame: &Frame, rows: Rect, area: rp_draw::Rect) {
        // The frame's floor (R757): a fill or a panel in the overlay (a
        // toast) sets its pixels over the window's floor as the 2D path
        // does, opaque, so laid over the rows it hides them as it does
        // there; text and pictures draw over clear as before.
        let (floor, pic) = (self.floor, self.floor_is_pic);
        self.set_floor(frame.floor());
        self.floor_is_pic = frame.floor_picture() && self.floor_px.is_some();
        self.streak_look = frame.streak_look();
        self.dial.follow(frame.dial());
        let a = rect(area).intersect(&rows).intersect(&self.layer.bounds());
        self.layer.fill(a, CLEAR);
        frame.over_cmds(area, &mut |cmd, clip| {
            let clip = rect(clip).intersect(&a);
            if !clip.is_empty() {
                self.command(frame, cmd, clip);
            }
        });
        (self.floor, self.floor_is_pic) = (floor, pic);
    }

    /// A piece of a panel ([`rp_draw::panel_cmds`]): its corners in the
    /// user's glass setting (R560; the fills come transformed).
    /// Through the frame's contrast dial too ([`Frame::dial`], R630).
    fn panel_part(&mut self, frame: &Frame, p: &Cmd, xf: rp_draw::Xf, clip: Rect) {
        let mut px = [0; 256];
        let dial = self.dial.map();
        match *p {
            Cmd::Image { x, y, img }
                if (!xf.is_none() || dial.is_some())
                    && usize::from(img.w) * usize::from(img.h) <= px.len() =>
            {
                let n = usize::from(img.w) * usize::from(img.h);
                for (d, &c) in px.iter_mut().zip(&img.px[..n.min(img.px.len())]) {
                    *d = rp_draw::dialed(xf.apply(c), dial);
                }
                let src = ArgbImage {
                    px: &px[..n],
                    w: u32::from(img.w),
                    h: u32::from(img.h),
                };
                self.layer
                    .draw_over_in(&src, i32::from(x.cast_signed()), i32::from(y), clip);
            }
            Cmd::Fill { r, color } if dial.is_some() => {
                let c = Cmd::Fill {
                    r,
                    color: rp_draw::dialed(color, dial),
                };
                self.command(frame, &c, clip);
            }
            _ => self.command(frame, p, clip),
        }
    }

    fn command(&mut self, frame: &Frame, cmd: &Cmd, clip: Rect) {
        match *cmd {
            // Its fills and images, each drawn as such.
            Cmd::Panel { r, art, cut, left } => {
                // Aero glass in a window shows the backdrop lit by the
                // streaks under it, as the GPU's twin does (R509).
                if !art.frost {
                    // A gel (a key, a chip) wholly on a glass card with no
                    // lit floor under the list (a window's floor: the lit
                    // backdrop is set under it, as here by its clears): the
                    // card already drawn shows through its body, as the 2D
                    // path draws it (R705's branch of `see_through`), so its clears
                    // are skipped and its rows blended over the card, not
                    // set in its place (R963: the clears and rows set the
                    // layer's alpha to the key's, and the core blended
                    // Classic's Play key over the wallpaper: 2 steps off).
                    let gel_on_glass = frame.floor().is_none()
                        && self.floor.is_none()
                        && self.streaks.is_none()
                        && rp_draw::on_glass(frame, cmd, r);
                    rp_draw::panel_cmds(r, art, cut, left, |p| match p {
                        Cmd::Fill { r: f, color } if gel_on_glass => {
                            if color != rp_draw::CLEAR {
                                let c = rp_draw::dialed(color, self.dial.map());
                                self.layer.fill_over(rect(f).intersect(&clip), c);
                            }
                        }
                        p => self.panel_part(frame, &p, art.xf, clip),
                    });
                } else if rp_draw::on_drawn(frame, cmd, r, false) {
                    // Glass on glass (a key on its card, R722): the card
                    // already drawn, streaks and all, shows through it, as
                    // the 2D path draws it (R705), so its clears are skipped
                    // and its rows blended over. Cleared, a key was darker
                    // while its list moved than once it stopped (by 8 of 255).
                    rp_draw::panel_cmds(r, art, cut, left, |p| match p {
                        Cmd::Fill { r: f, color } => {
                            if color != rp_draw::CLEAR {
                                let c = rp_draw::dialed(color, self.dial.map());
                                self.layer.fill_over(rect(f).intersect(&clip), c);
                            }
                        }
                        p => self.panel_part(frame, &p, art.xf, clip),
                    });
                } else if let Some(dy) = self.streaks {
                    // On the page layer: each glass pixel made to show over
                    // the plain backdrop as it would over the lit one
                    // (`streak_argb`, exact), its clear pixels left clear.
                    rp_draw::panel_cmds(r, art, cut, left, |p| {
                        self.panel_part(frame, &p, art.xf, clip)
                    });
                    self.layer
                        .streak(rect(r).intersect(&clip), dy, self.streak_look, |_, _, p| {
                            p >> 24 != 0
                        });
                } else if let Some((win, ..)) = self.floor {
                    // On a floor: the backdrop under the glass lit as the
                    // fills compose over it ([`Self::set_columns`]), and
                    // under each corner's curve before it is drawn over.
                    self.streak_floor = true;
                    let within = clip.intersect(&win);
                    rp_draw::panel_cmds(r, art, cut, left, |p| {
                        if let Cmd::Image { x, y, img } = p {
                            let gone = x.cast_signed().min(0).unsigned_abs();
                            let x = u32::from(x.cast_signed().max(0).cast_unsigned());
                            let at = Rect::new(
                                x,
                                u32::from(y),
                                u32::from(img.w - gone),
                                u32::from(img.h),
                            );
                            let look = self.streak_look;
                            self.layer.light(at.intersect(&within), look, |px, py| {
                                let i = (py - u32::from(y)) as usize * usize::from(img.w)
                                    + (px - x) as usize
                                    + usize::from(gone);
                                img.px.get(i).is_some_and(|&c| c >> 24 != 0)
                            });
                        }
                        self.panel_part(frame, &p, art.xf, clip);
                    });
                    self.streak_floor = false;
                } else {
                    rp_draw::panel_cmds(r, art, cut, left, |p| {
                        self.panel_part(frame, &p, art.xf, clip)
                    });
                }
            }
            Cmd::Fill { r, color } if self.floor.is_some() => {
                self.set_columns(rect(r).intersect(&clip), (color, color, 0, 1));
            }
            Cmd::Fill { r, color } => self.layer.fill(rect(r).intersect(&clip), color),
            // No layers here: the frame's other commands hold the arriving
            // view whole (the change made at once).
            Cmd::Clip { .. } | Cmd::Moving { .. } | Cmd::Layers { .. } => {}
            Cmd::HGradient { r, left, right } => {
                let full = rect(r);
                let to = full.intersect(&clip);
                if to.is_empty() {
                    return;
                }
                if self.floor.is_some() {
                    self.set_columns(to, (left, right, full.x, full.w));
                    return;
                }
                self.columns_plain(to, (left, right, full.x, full.w));
            }
            Cmd::Tint { r, color } => {
                self.layer.fill_over(rect(r).intersect(&clip), color);
            }
            Cmd::Fade { r, dim, up } => {
                let r = rect(r);
                let share = |y: u32| {
                    let k = if up { r.bottom() - 1 - y } else { y - r.y };
                    rp_draw::fade_alpha(k as u16)
                };
                let stride = self.layer.bounds().w as usize;
                let pic = self.floor_px.filter(|_| self.floor_is_pic);
                let floor = self.floor;
                self.layer.fade(r.intersect(&clip), share, |x, y| {
                    let under = match floor {
                        Some((fr, d, a, b)) if x >= fr.x && x < fr.right() => pic
                            .and_then(|px| px.get(y as usize * stride + x as usize))
                            .map_or_else(
                                || Gradient::new(a, b, x - fr.x, u32::from(d.w)).step(),
                                from565,
                            ),
                        _ => CLEAR,
                    };
                    layer::over(dim, under)
                });
            }
            Cmd::Outline { r, color } => {
                let r = rect(r);
                if r.is_empty() {
                    return;
                }
                let inner = r.h.saturating_sub(2);
                for edge in [
                    Rect::new(r.x, r.y, r.w, 1),
                    Rect::new(r.x, r.bottom() - 1, r.w, u32::from(r.h > 1)),
                    Rect::new(r.x, r.y + 1, 1, inner),
                    Rect::new(r.right() - 1, r.y + 1, u32::from(r.w > 1), inner),
                ] {
                    self.layer.fill_over(edge.intersect(&clip), color);
                }
            }
            Cmd::Image { x, y, img } => {
                let src = ArgbImage {
                    px: img.px,
                    w: u32::from(img.w),
                    h: u32::from(img.h),
                };
                self.layer
                    .draw_over_in(&src, i32::from(x.cast_signed()), i32::from(y), clip);
            }
            Cmd::Pic { x, y, pic } => {
                let Some(pics) = self.pics else {
                    self.missed.note(pic, rp_draw::pics::Miss::NoStore);
                    return;
                };
                let layer = &mut self.layer;
                let drawn = pics.read(pic, |px| {
                    let src = ArgbImage {
                        px,
                        w: u32::from(pic.w),
                        h: u32::from(pic.h),
                    };
                    layer.draw_over_in(&src, i32::from(x.cast_signed()), i32::from(y), clip);
                });
                if drawn.is_none() {
                    self.missed.note(pic, pics.why_not(pic));
                }
            }
            Cmd::Pic16 { x, y, pic } => {
                let Some(pics) = self.pics else {
                    self.missed.note(pic, rp_draw::pics::Miss::NoStore);
                    return;
                };
                let layer = &mut self.layer;
                let drawn = pics.read(pic, |words| {
                    // Each row widened to opaque ARGB as the engine widens
                    // RGB565 (each channel's top bits repeated below). Only
                    // the rows the clip shows: a list draws one at a time,
                    // and each of them widened the whole picture for it.
                    let w = usize::from(pic.w) * 2;
                    let mut row = [0u32; MAX_W];
                    let of = |v: u32| (v as i32 - i32::from(y)).max(0) as usize;
                    let (first, end) = (of(clip.y), of(clip.bottom()));
                    let lines = words.chunks_exact(usize::from(pic.w).max(1));
                    for (k, line) in lines.enumerate().take(end).skip(first) {
                        for (i, &pair) in line.iter().enumerate() {
                            if 2 * i + 1 < MAX_W {
                                row[2 * i] = from565(pair as u16);
                                row[2 * i + 1] = from565((pair >> 16) as u16);
                            }
                        }
                        let src = ArgbImage {
                            px: &row[..w.min(MAX_W)],
                            w: w.min(MAX_W) as u32,
                            h: 1,
                        };
                        layer.draw_over_in(
                            &src,
                            i32::from(x.cast_signed()),
                            i32::from(y) + k as i32,
                            clip,
                        );
                    }
                });
                if drawn.is_none() {
                    self.missed.note(pic, pics.why_not(pic));
                }
            }
            Cmd::Cover { x, y, pic, color } => {
                let Some(pics) = self.pics else {
                    self.missed.note(pic, rp_draw::pics::Miss::NoStore);
                    return;
                };
                let layer = &mut self.layer;
                let drawn = pics.read(pic, |words| {
                    layer.draw_cover4_in(
                        words,
                        (u32::from(pic.w) * 8, u32::from(pic.h)),
                        color,
                        i32::from(x.cast_signed()),
                        i32::from(y),
                        clip,
                    );
                });
                if drawn.is_none() {
                    self.missed.note(pic, pics.why_not(pic));
                }
            }
            Cmd::Text {
                x,
                baseline,
                font,
                color,
                text,
            } => {
                // a glowing font's glow under the word first: each
                // glyph's glow mask, its own shape (R722)
                let words = frame.text_of(text);
                if let Some(gc) = rp_draw::glow_ring(font, color, words) {
                    self.glows(
                        font,
                        gc,
                        i32::from(x.cast_signed()),
                        i32::from(baseline),
                        words,
                        clip,
                    );
                }
                self.glyphs(
                    font,
                    color,
                    i32::from(x.cast_signed()),
                    i32::from(baseline),
                    words,
                    clip,
                );
            }
        }
    }

    /// `text`'s glyphs' glow masks ([`rp_draw::Glyph::glow_row`]) in
    /// `color` from pen `x` on baseline `baseline`.
    fn glows(
        &mut self,
        font: &rp_draw::Font,
        color: Argb,
        x: i32,
        baseline: i32,
        text: &[u8],
        clip: Rect,
    ) {
        let pad = i32::from(rp_draw::GLOW_PAD);
        let mut pen = x;
        for (_, g) in font.letters(text) {
            let gx = pen + i32::from(g.left) - pad;
            let gy = baseline - i32::from(g.top) - pad;
            pen += i32::from(g.advance);
            let gw = usize::from(g.w) + 2 * pad as usize;
            // only the rows that show: a list's strips draw a letter's
            // glow in two or three pieces
            let gh = i32::from(g.h) + 2 * pad;
            let (top, end) = (clip.y as i32 - gy, clip.bottom() as i32 - gy);
            let (top, end) = (top.clamp(0, gh) as usize, end.clamp(0, gh) as usize);
            if top >= end || gx >= clip.right() as i32 || gx + gw as i32 <= clip.x as i32 {
                continue;
            }
            let mut row = [0u8; rp_draw::GLOW_ROW_MAX];
            for y in top..end {
                if !g.glow_row(y, &mut row) {
                    break;
                }
                let mask = Mask {
                    cover: &row[..gw],
                    w: gw as u32,
                    h: 1,
                };
                self.layer
                    .draw_mask_in(&mask, color, gx, gy + y as i32, clip);
            }
        }
    }

    /// `text`'s glyphs in `color` from pen `x` on baseline `baseline`.
    fn glyphs(
        &mut self,
        font: &rp_draw::Font,
        color: Argb,
        x: i32,
        baseline: i32,
        text: &[u8],
        clip: Rect,
    ) {
        let mut pen = x;
        // a word drawn from masks in the 2700G's 16 coverage steps, as it
        // keeps them (`rp_draw::mask_step`, R914): the same picture on both
        let steps = rp_draw::mask_step(color);
        let color = if steps.is_some() {
            color | 0xFF00_0000
        } else {
            color
        };
        for (_, g) in font.letters(text) {
            let gx = pen + i32::from(g.left);
            let gy = baseline - i32::from(g.top);
            pen += i32::from(g.advance);
            // Its rows one at a time (256 bytes on the stack): a glyph
            // moved by quarter pixels (R565) mixed, an opaque word's
            // stepped; one path for both, the image's code the smaller.
            let mut row = [0u8; 256];
            for y in 0..usize::from(g.h) {
                if !g.row_into(y, &mut row) {
                    break;
                }
                if let Some(n) = steps {
                    for c in &mut row[..usize::from(g.w)] {
                        *c = rp_draw::step_at(*c, n);
                    }
                }
                let mask = Mask {
                    cover: &row[..usize::from(g.w)],
                    w: u32::from(g.w),
                    h: 1,
                };
                self.layer
                    .draw_mask_in(&mask, color, gx, gy + y as i32, clip);
            }
        }
    }
}

/// Dirty rectangles a flush takes at once (`rp_draw::MAX_DIRTY`).
const MAX_DIRTY: usize = rp_draw::MAX_DIRTY;

impl Renderer for CpuRenderer<'_> {
    fn draw(&mut self, frame: &Frame) -> Drawn {
        let mut drawn = Drawn::default();
        let mut out = [Rect::default(); MAX_DIRTY];
        let mut n = 0;
        self.set_floor(frame.floor());
        self.floor_is_pic = frame.floor_picture() && self.floor_px.is_some();
        self.streak_look = frame.streak_look();
        self.dial.follow(frame.dial());
        for d in frame.dirty() {
            let clip = rect(*d).intersect(&self.layer.bounds());
            if clip.is_empty() {
                continue;
            }
            if self.floor.is_some() {
                self.set_columns(clip, (CLEAR, CLEAR, 0, 1));
            } else {
                self.layer.fill(clip, CLEAR);
            }
            for (cmd, own) in frame.cmds_clipped() {
                let clip = rect(own).intersect(&clip);
                if rect(cmd.bounds(frame)).intersect(&clip).is_empty() {
                    continue;
                }
                self.command(frame, cmd, clip);
                drawn.cmds += 1;
            }
            if let Some(slot) = out.get_mut(n) {
                *slot = crate::dirty::widen(clip).intersect(&self.layer.bounds());
                n += 1;
            }
        }
        drawn.pixels = layer::flush(
            &self.layer.view(),
            self.fmt,
            self.plane,
            self.stride,
            &out[..n],
        );
        drawn
    }
}

#[cfg(test)]
mod tests;

/// An RGB565 pixel as opaque ARGB, each channel's top bits repeated below
/// (the 2D engine's widening: rp-mbx-blend B1-B3, modelled in the fork).
#[must_use]
pub const fn from565(p: u16) -> u32 {
    let (r, g, b) = (
        (p >> 11) as u32,
        ((p >> 5) & 0x3F) as u32,
        (p & 0x1F) as u32,
    );
    0xFF00_0000 | (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2)
}
