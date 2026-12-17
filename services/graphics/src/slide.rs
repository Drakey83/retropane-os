//! A moving list slid by the display (R524, docs/design/list-3d-compose.md):
//! its rows once in an ARGB4444 picture on the page layer, the backdrop
//! still behind them on the screen, and of that only what turned repainted.
//!
//! Rule 0. A scrolled layer is kept in tiles made again as they leave the
//! window (Core Animation's, Android's), each joined to the next by the GPU
//! that blends them. The display here reads one straight run of rows and
//! joins nothing, so ours keeps every row twice, a ring apart: whatever
//! the offset, the window's rows lie in one run, and a list of any length
//! slides with nothing ever moved or started over. The ring is the list's
//! own area (the most its window shows), so the picture is twice the area
//! and no more (slide-5 on the X51v, 2026-12-17: a fixed 512-row ring made
//! 1.97 MB, past the 1.79 MB the pool has with an app open).

use rp_draw::{Cmd, Frame, Rect};
use rp_hal_api::RegisterBus;
use rp_mbx_render::LocalMem;
use rp_mbx3d_render::Clock;

use crate::compose::{
    self, KEYS, LITS, MAX_W, NOW, Piece, STRIP_ROWS, Why, draw_strip, key_at, lay_dim, put64,
    salt_of,
};
use crate::{ClientId, Error, Graphics, Handle, Job, LayerState, Source, Step, Window};

/// The picture's two rows for content row `row`, its ring `ring` rows (the
/// picture `2 * ring` rows: each content row twice).
#[must_use]
pub const fn places(row: i32, ring: u16) -> [usize; 2] {
    let at = row.rem_euclid(ring as i32) as usize;
    [at, at + ring as usize]
}

/// The picture's row a window from content row `first` starts at: it and
/// the `ring` after it are the rows from `first` on.
#[must_use]
pub const fn start(first: i32, ring: u16) -> u16 {
    first.rem_euclid(ring as i32) as u16
}

/// Content row `row`'s pixels as a 16-bit picture would have them, two to a
/// word (the measure's, `cargo xtask motion-cost`: the slide's picture is
/// 32-bit). The
/// dither goes by the row's place in the list, so it rides with it.
#[cfg(test)]
pub fn pack(row: i32, px: &[u32], out: &mut [u32]) {
    let y = row.rem_euclid(4) as usize;
    for (i, (p, o)) in px.as_chunks::<2>().0.iter().zip(out).enumerate() {
        let q = |k: usize| u32::from(rp_gfx::layer::to_4444_dithered(p[k], 2 * i + k, y));
        *o = q(0) | q(1) << 16;
    }
}

/// Pieces of glass side by side on one row, at most.
const ACROSS: usize = 4;
/// A row's ends of glass: glass from each even one to the next.
type Ends = ([i32; 2 * ACROSS], usize);

/// Where the glass begins and ends on screen row `y`; `None`: more pieces
/// than [`ACROSS`].
#[cfg_attr(target_os = "none", optimize(size))]
fn ends(pieces: &[Piece], y: i32) -> Option<Ends> {
    let (mut e, mut n) = ([0; 2 * ACROSS], 0);
    for (a, b) in pieces.iter().filter_map(|p| p.span(y)) {
        if n + 2 > e.len() {
            return None;
        }
        // (kept in order across)
        let mut at = n;
        while at > 0 && e[at - 2] > a {
            (e[at], e[at + 1]) = (e[at - 2], e[at - 1]);
            at -= 2;
        }
        (e[at], e[at + 1]) = (a, b);
        n += 2;
    }
    Some((e, n))
}

/// What lies behind the rows in `area` and is not as it was when the glass
/// was `was`: each part, and whether it is glass now (the lit backdrop goes
/// there; the plain one otherwise). `false`: not to be told so (too much
/// glass across one row), and the area is to be painted whole.
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn turned(was: &[Piece], now: &[Piece], area: Rect, each: &mut dyn FnMut(Rect, bool)) -> bool {
    /// Parts of a row that turned, at most.
    const PARTS: usize = 4 * ACROSS;
    let (x0, x1) = (i32::from(area.x), i32::from(area.right()));
    // (the parts still open: from, to, lit; since which row)
    let mut open = [(0i32, 0i32, false); PARTS];
    let (mut n, mut since) = (0usize, 0i32);
    for y in i32::from(area.y)..=i32::from(area.bottom()) {
        let (mut row, mut k) = ([(0, 0, false); PARTS], 0);
        if y < i32::from(area.bottom()) {
            let (Some((a, an)), Some((b, bn))) = (ends(was, y), ends(now, y)) else {
                return false;
            };
            // across both rows' ends in order: where one has glass and the
            // other none
            let (mut i, mut j, mut x) = (0, 0, x0);
            while x < x1 {
                let next = |e: &[i32], at: usize, n: usize| if at < n { e[at] } else { x1 };
                let to = next(&a, i, an).min(next(&b, j, bn)).clamp(x, x1);
                if to > x && i % 2 != j % 2 {
                    let Some(r) = row.get_mut(k) else {
                        return false;
                    };
                    (*r, k) = ((x, to, j % 2 == 1), k + 1);
                }
                i += usize::from(i < an && a[i] <= to);
                j += usize::from(j < bn && b[j] <= to);
                if to == x1 {
                    break;
                }
                x = to;
            }
        }
        if row[..k] == open[..n] && y < i32::from(area.bottom()) {
            continue;
        }
        for &(a, b, lit) in &open[..n] {
            each(
                Rect::new(a as u16, since as u16, (b - a) as u16, (y - since) as u16),
                lit,
            );
        }
        (open, n, since) = (row, k, y);
    }
    true
}

/// A client's room for the rows picture (480 x 1,024 at 4 bytes a pixel).
const QUOTA: u32 = 2 << 20;

/// The glass behind the rows on one screen, as last painted there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glass {
    p: [Piece; LITS],
    n: usize,
}

impl Glass {
    fn all(&self) -> &[Piece] {
        &self.p[..self.n]
    }
}

/// The slides so far (R524), for the run log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlideStats {
    /// Frames slid.
    pub frames: u32,
    /// Rows drawn into the picture.
    pub rows: u32,
    /// Slides begun, and handed back.
    pub begun: u32,
    /// ... handed back.
    pub ended: u32,
    /// Why the last frame wasn't slid with the switch on.
    pub why: Option<Why>,
    /// Backdrop pixels painted behind the rows, all frames.
    pub painted: u32,
}

/// The slide's state in the service.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Slide {
    /// The owner's switch.
    pub(crate) on: bool,
    /// Its client and rows picture, and that picture's width and ring.
    pic: Option<(ClientId, Handle, u16, u16)>,
    /// The layer shows the rows over [`Self::mid`], the screens the
    /// backdrop there.
    live: bool,
    /// Where the rows show: the list's area less its fades.
    mid: Rect,
    /// This frame's backdrop (plain, lit), for [`Graphics::slide_paint`].
    floor: (usize, usize),
    pub(crate) stats: SlideStats,
}

/// The glass behind the rows, kept in the lent 3D state (the service
/// itself lives on the program's stack).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glasses {
    /// Each screen's as last painted (by screen); `None`: painted whole
    /// next.
    screens: [Option<Glass>; 2],
    /// This frame's, for [`Graphics::slide_paint`].
    now: Option<Glass>,
    /// The list's window and offset at the last frame that had one, and
    /// frames since it last moved: a slide only while it moves.
    last: Option<(Rect, i32)>,
    still: u8,
    /// The service's time on slid frames, us (its clock's): planning,
    /// the rows into the picture, the commit (its 2D frame and the
    /// backdrop behind), and of that the backdrop's copies queued, the 2D
    /// frame's commands queued, and the commit's last poll; of the rows,
    /// their keys, their drawing (and dim), and their writes.
    pub(crate) took: [u32; 9],
    /// This frame's rows to be copied to their twins by the 2D engine
    /// (from, to, rows), and how many.
    twins: [(u16, u16, u16); 8],
    tn: u8,
    /// The slid frames' 2D parts, summed (R524's run log): rectangles,
    /// blits, pixels copied, blended, text, converted, and waits.
    pub(crate) two_d: [u32; 7],
}

impl Glasses {
    pub(crate) const NEW: Self = Self {
        screens: [None, None],
        now: None,
        last: None,
        still: 0,
        took: [0; 9],
        twins: [(0, 0, 0); 8],
        tn: 0,
        two_d: [0; 7],
    };
}

/// Frames a slid list may stand still before it is handed back (a finger
/// pausing mid-drag keeps its slide; a picture moving in a still list, the
/// Music card's record, never holds one: slide-2 on the X51v, 2026-12-16,
/// the record's rows drawn into the picture every frame, Music at 20 fps).
const STILL_FRAMES: u8 = 4;

/// A frame slid: where, and what lies behind.
struct Plan {
    area: Rect,
    mid: Rect,
    /// The content row at the area's top.
    c0: i32,
    floor: (usize, usize),
    glass: Glass,
}

impl<R: RegisterBus, M: LocalMem> Graphics<'_, R, M> {
    /// A moving frame slid, or a slide handed back (`None`: neither, the
    /// frame goes on by the other paths).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn slide_frame<C: Clock>(
        &mut self,
        frame: &mut Frame,
        clock: &mut C,
    ) -> Option<Result<Step, Error>> {
        // The slide's own move still waits for the blanking: this frame
        // waits a pass (`busy` counts the engine's work only, so a caller
        // may hand one in now; slide-1 on the X51v, 2026-12-16: every
        // slide ended on its second frame, refused for its own layer).
        if self.slide.live && self.commit_pending() {
            return Some(Err(Error::Busy));
        }
        // Switched off, and handed back: the picture given back, so the
        // compose has the room again.
        if !self.slide.on
            && !self.slide.live
            && self.job == Job::None
            && let Some((c, h, ..)) = self.slide.pic.take()
        {
            let _ = self.free_picture(c, h);
            self.forget_rows();
        }
        if !self.slide.on && !self.slide.live
            || self.job != Job::None
            || self.aside_held()
            || self.fade_wants_flip_soon()
        {
            return None;
        }
        let ticks = self.row_ticks();
        let t0 = ticks();
        let plan = if self.slide.on {
            self.slide_plan(frame)
        } else {
            Err(Why::NoList)
        };
        match plan {
            Ok(p) => {
                // The compose's scene closed and its ring and backdrops
                // given back before the picture is asked for: the slide
                // stands in for it (slide-4, 2026-12-17: the ring held the
                // pool).
                self.quit(frame, Why::NoList);
                let t1 = ticks();
                let rows = self.slide_rows(frame, &p);
                let t2 = ticks();
                let r = match rows {
                    Ok(c) => Some(self.slide_commit(frame, c, p, clock)),
                    Err(why) => self.slide_refused(frame, why, clock),
                };
                let t3 = ticks();
                if let Some(t) = self.three_d.as_deref_mut() {
                    let took = &mut t.slide.took;
                    for (k, d) in [
                        t1.wrapping_sub(t0),
                        t2.wrapping_sub(t1),
                        t3.wrapping_sub(t2),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        took[k] = took[k].wrapping_add(d);
                    }
                }
                r
            }
            Err(why) => self.slide_refused(frame, why, clock),
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn slide_refused<C: Clock>(
        &mut self,
        frame: &mut Frame,
        why: Why,
        clock: &mut C,
    ) -> Option<Result<Step, Error>> {
        if self.slide.on && why != Why::NoList {
            self.slide.stats.why = Some(why);
        }
        if !self.slide.live {
            return None;
        }
        // Handed back: the frame draws the list's middle again and the
        // layer goes, in one commit.
        let Some((c, ..)) = self.slide.pic else {
            // (never: a live slide keeps its picture until handed back; if
            // it did, never stuck live)
            debug_assert!(false, "a live slide with no picture");
            self.slide_over();
            return None;
        };
        frame.damage(self.slide.mid);
        self.slide_over();
        self.slide.stats.ended += 1;
        Some(self.commit_frame(c, frame, None, false, false, clock))
    }

    /// The slide over: nothing behind the rows known. The rows' keys stay
    /// while the switch is on: the picture keeps its rows for the list's
    /// next drag (slide-10 on the X51v, 2026-12-17: every slide began by
    /// drawing its whole middle again, ~300 ms); the 3D compose, which
    /// shares them, is off then.
    fn slide_over(&mut self) {
        self.slide.live = false;
        self.forget_glass();
        if !self.slide.on {
            self.forget_rows();
        }
    }

    /// The rows' keys forgotten: every row drawn again.
    fn forget_rows(&mut self) {
        if let Some(w) = self.rows.as_deref_mut() {
            w[KEYS..NOW].fill(0);
        }
    }

    /// Nothing behind the rows known on either screen.
    fn forget_glass(&mut self) {
        if let Some(t) = self.three_d.as_deref_mut() {
            t.slide.screens = [None; 2];
        }
    }

    /// Another client takes the layer while a list is slid: the screens
    /// are drawn whole again (the list's middle holds its backdrop alone).
    pub(crate) fn slide_taken(&mut self, c: ClientId) {
        if self.slide.live && self.slide.pic.is_some_and(|p| p.0 != c) {
            self.slide_over();
            self.slide.stats.ended += 1;
            self.two_d.invalidate_all();
        }
    }

    /// Whether `frame`'s list can be slid now, and how.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn slide_plan(&mut self, frame: &Frame) -> Result<Plan, Why> {
        let (win, offset, area) = compose::eligible(frame)?;
        if self.three_d.is_none() || self.rows.is_none() {
            return Err(Why::No3d);
        }
        // Only while it moves (a few frames' pause kept).
        let live = self.slide.live;
        if let Some(t) = self.three_d.as_deref_mut() {
            let g = &mut t.slide;
            // (a list first seen counts as moved: a drag's first frame
            // is the one the 3D compose's scene isn't yet busy on;
            // slide-3, 2026-12-17: with it left to the compose, no slide
            // began at all)
            let moved = g.last != Some((win, offset));
            g.last = Some((win, offset));
            g.still = if moved { 0 } else { g.still.saturating_add(1) };
            if !moved && (!live || g.still > STILL_FRAMES) {
                return Err(Why::Still);
            }
        }
        if self.two_d.depth_busy() || self.opening {
            return Err(Why::Depth);
        }
        let mine = self.slide.pic.map(|p| p.0.0);
        let compose = self.three_d.as_deref().and_then(|t| t.compose.client);
        if self
            .open()
            .is_some_and(|s| Some(s.owner) != compose.map(|c| c.0))
        {
            return Err(Why::Scene);
        }
        if self.layer_owner().is_some_and(|o| Some(o) != mine) || self.layer_due() {
            return Err(Why::Layer);
        }
        if !frame.dirty().iter().any(|d| !d.intersect(&area).is_empty()) {
            return Err(Why::Still);
        }
        let ((plain, _), lit) = self.floor_of(frame).ok_or(Why::Floor)?;
        // The fades stay the 2D engine's, fixed on the screen: the rows
        // show between them.
        let (mut top, mut bottom) = (area.y, area.bottom());
        for (r, _) in frame.fades(area).into_iter().flatten() {
            let r = r.intersect(&area);
            if r.y <= area.y {
                top = top.max(r.bottom());
            } else {
                bottom = bottom.min(r.y);
            }
        }
        let h = bottom.saturating_sub(top) & !1;
        if h < 2 {
            return Err(Why::Small);
        }
        let mid = Rect::new(area.x, top, area.w, h);
        // Nothing drawn over the rows there (it would be under them).
        let mut over = false;
        frame.over_cmds(area, &mut |c: &Cmd, cut| {
            over |= !c.bounds(frame).intersect(&cut).intersect(&mid).is_empty();
        });
        if over {
            return Err(Why::Covered);
        }
        let mut glass = Glass {
            p: [Piece::default(); LITS],
            n: 0,
        };
        if lit.is_some() {
            glass.n = compose::lit_pieces(frame, area, &mut glass.p)?;
        }
        Ok(Plan {
            area,
            mid,
            c0: i32::from(area.y) - i32::from(win.y) + offset,
            floor: (plain, lit.unwrap_or(plain)),
            glass,
        })
    }

    /// The rows picture made if none, and the rows the middle shows that
    /// it doesn't hold drawn into it.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn slide_rows(&mut self, frame: &Frame, p: &Plan) -> Result<ClientId, Why> {
        let (c, h) = match self.slide.pic {
            Some((c, h, w, ring)) if w == p.area.w && ring == p.area.h => (c, h),
            // Another list's size while the layer shows the picture: handed
            // back with it first, the picture changed on the next frame
            // (slide-11 on the X51v, 2026-12-17: freed under the layer and
            // its successor refused, the slide stayed live for a closed
            // client and every list after it went by 2D alone).
            Some(_) if self.slide.live => return Err(Why::Layer),
            held => {
                let c = match held {
                    Some((c, h, ..)) => {
                        let _ = self.free_picture(c, h);
                        c
                    }
                    None => self.client(QUOTA).ok_or(Why::RoomClient)?,
                };
                self.slide.pic = None;
                let Ok(h) = self.picture_argb8888(c, p.area.w, 2 * p.area.h) else {
                    // (the client closed again: slide-5's refused pictures
                    // each left one open, until none was left)
                    let _ = self.close(c);
                    return Err(Why::RoomRing);
                };
                self.slide.pic = Some((c, h, p.area.w, p.area.h));
                self.slide_over();
                self.forget_rows();
                (c, h)
            }
        };
        if !self.slide.live {
            self.slide_over();
        }
        let stride = self.picture_size(c, h).map_err(|_| Why::RoomRing)?.2 as usize;
        let ticks = self.row_ticks();
        let tk = ticks();
        self.keys_of(frame, p.c0, p.area.h)?;
        let mut spent = [ticks().wrapping_sub(tk), 0, 0];
        let pics = self.two_d.pics();
        let w = self.rows.take().ok_or(Why::No3d)?;
        let dim = compose::dim_under(frame, p.area);
        let salt = salt_of(dim);
        let fresh = |w: &[u32], i: usize| (key_at(&w[NOW..], i) ^ salt) | 1;
        let ring = |i: usize| (p.c0 + i as i32).rem_euclid(i32::from(p.area.h)) as usize;
        let (ax, aw) = (usize::from(p.area.x), usize::from(p.area.w));
        let first = usize::from(p.mid.y - p.area.y);
        let end = first + usize::from(p.mid.h);
        let mut out = Ok(c);
        let mut i = first;
        while i < end {
            if key_at(&w[KEYS..], ring(i)) == fresh(w, i) {
                i += 1;
                continue;
            }
            let start = i;
            while i < end && i - start < STRIP_ROWS && key_at(&w[KEYS..], ring(i)) != fresh(w, i) {
                i += 1;
            }
            let rows = i - start;
            let td = ticks();
            if let Err(why) = draw_strip(
                &mut w[..MAX_W * rows],
                pics,
                frame,
                u32::from(p.area.y) + start as u32,
                None,
            ) {
                out = Err(why);
                break;
            }
            lay_dim(&mut w[..MAX_W * rows], dim);
            let tw = ticks();
            spent[1] = spent[1].wrapping_add(tw.wrapping_sub(td));
            // The strip laid out as the picture's rows (its stride), then
            // written in one run per copy, cut only where the ring comes
            // round: each write of a row's 480 words is a DMA the CPU waits
            // for (`rp_vram_map::staged`), and row by row slide-6 on the
            // X51v spent 0.5 ms a row (2026-12-17).
            let sw = stride / 4;
            if sw > MAX_W || sw < aw {
                out = Err(Why::RoomRingRows);
                break;
            }
            for j in 0..rows {
                w.copy_within(j * MAX_W + ax..j * MAX_W + ax + aw, j * sw);
            }
            let n = usize::from(p.area.h);
            let mut j = 0;
            while j < rows {
                let at = places(p.c0 + (start + j) as i32, p.area.h)[0];
                let run = (rows - j).min(n - at);
                let px = &w[j * sw..(j + run) * sw];
                // Once by the CPU; the twin by the 2D engine in the commit
                // (its list full: by the CPU too).
                let twin = self.twin(at as u16, (at + n) as u16, run as u16);
                for a in [at, at + n].into_iter().take(if twin { 1 } else { 2 }) {
                    if self
                        .write_picture_cpu(c, h, (a * stride) as u32, px)
                        .is_err()
                    {
                        out = Err(Why::RoomRingRows);
                    }
                }
                j += run;
            }
            for j in 0..rows {
                let k = fresh(w, start + j);
                put64(w, KEYS + 2 * ring(start + j), k);
            }
            spent[2] = spent[2].wrapping_add(ticks().wrapping_sub(tw));
            self.slide.stats.rows += rows as u32;
        }
        self.rows = Some(w);
        if let Some(t) = self.three_d.as_deref_mut() {
            for (k, s) in spent.into_iter().enumerate() {
                t.slide.took[6 + k] = t.slide.took[6 + k].wrapping_add(s);
            }
        }
        out
    }

    /// The frame with its rows on the layer: the middle cut from its
    /// damage, the backdrop behind the rows painted after it, the layer
    /// moved with its flip.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn slide_commit<C: Clock>(
        &mut self,
        frame: &mut Frame,
        c: ClientId,
        p: Plan,
        clock: &mut C,
    ) -> Result<Step, Error> {
        let (_, h, ..) = self.slide.pic.ok_or(Error::BadHandle)?;
        if !self.slide.live || self.slide.mid != p.mid {
            self.forget_glass();
        }
        // The compose's scene (if open) closed where it lies, its area in
        // this frame (no screen drawn whole for it).
        self.quit(frame, Why::Layer);
        frame.cut_damage(p.mid);
        self.slide.mid = p.mid;
        self.slide.floor = p.floor;
        if let Some(t) = self.three_d.as_deref_mut() {
            t.slide.now = Some(p.glass);
        }
        let row = start(p.c0 + i32::from(p.mid.y - p.area.y), p.area.h);
        let layer = LayerState {
            src: Source::Picture(h),
            win: Window {
                x: p.mid.x,
                y: p.mid.y,
                w: p.mid.w,
                h: p.mid.h,
                row,
                col: 0,
            },
        };
        let r = self.commit_frame(c, frame, Some(layer), false, true, clock);
        if r.is_ok() {
            self.slide.stats.begun += u32::from(!self.slide.live);
            self.slide.live = true;
            self.slide.stats.frames += 1;
        } else {
            // (rows whose twins weren't copied drawn again)
            self.forget_glass();
            if let Some(w) = self.rows.as_deref_mut() {
                w[KEYS..NOW].fill(0);
            }
        }
        if let Some(t) = self.three_d.as_deref_mut() {
            t.slide.tn = 0;
        }
        r
    }

    /// Run `n` rows from picture row `from` to be copied to `to` by the 2D
    /// engine in this frame's commit (joined to the last run where they
    /// meet); `false`: the list is full, the caller writes it.
    fn twin(&mut self, from: u16, to: u16, n: u16) -> bool {
        let Some(t) = self.three_d.as_deref_mut() else {
            return false;
        };
        let g = &mut t.slide;
        let k = usize::from(g.tn);
        if let Some(last) = k.checked_sub(1).map(|i| &mut g.twins[i])
            && last.0 + last.2 == from
            && last.1 + last.2 == to
        {
            last.2 += n;
            return true;
        }
        let Some(slot) = g.twins.get_mut(k) else {
            return false;
        };
        *slot = (from, to, n);
        g.tn += 1;
        true
    }

    /// The backdrop behind the slid rows into the screen the frame just
    /// drawn goes to: what turned there since that screen's last, and all
    /// of it where it isn't known (a screen not yet painted, or drawn over
    /// by the frame).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn slide_paint(&mut self) {
        let Some(now) = self.three_d.as_deref_mut().and_then(|t| t.slide.now.take()) else {
            return;
        };
        let screens = self.two_d.screens();
        let back = usize::from(screens[0] == self.two_d.front());
        let mid = self.slide.mid;
        let mut over = [Rect::default(); 8];
        let mut n = 0;
        for d in self.two_d.drawn() {
            let r = d.intersect(&mid);
            if r.is_empty() {
                continue;
            }
            if n < over.len() {
                over[n] = r;
                n += 1;
            } else {
                over[n - 1] = over[n - 1].union(&r);
            }
        }
        let was = self.three_d.as_deref().and_then(|t| t.slide.screens[back]);
        let mut px = 0u32;
        let ticks = self.row_ticks();
        let t0 = ticks();
        // The rows' twins, copied first under the same fence.
        let (twins, tn) = self
            .three_d
            .as_deref_mut()
            .map_or(([(0, 0, 0); 8], 0), |t| {
                (t.slide.twins, core::mem::take(&mut t.slide.tn))
            });
        let pic = self.slide.pic.and_then(|(c, h, w, _)| {
            let at = self.picture_at(c, h).ok()? as usize;
            let stride = self.picture_size(c, h).ok()?.2;
            Some((at, stride as i32, w))
        });
        let (at, stride, w) = pic.unwrap_or((0, 0, 0));
        let runs = if pic.is_some() {
            &twins[..usize::from(tn)]
        } else {
            &[]
        };
        let painted = self
            .two_d
            .behind(mid, self.slide.floor, (at, stride, w, runs), &mut |put| {
                let mut put = |r: Rect, lit: bool| {
                    px += u32::from(r.w) * u32::from(r.h);
                    put(r, lit);
                };
                let told = was.is_some_and(|w| turned(w.all(), now.all(), mid, &mut put));
                if !told {
                    whole(now.all(), mid, &mut put);
                }
                for &r in &over[..n] {
                    whole(now.all(), r, &mut put);
                }
            });
        self.slide.stats.painted = self.slide.stats.painted.wrapping_add(px);
        if let Some(t) = self.three_d.as_deref_mut() {
            t.slide.took[3] = t.slide.took[3].wrapping_add(ticks().wrapping_sub(t0));
            t.slide.screens[back] = painted.then_some(now);
        }
    }
}

/// All of `r` behind the rows: the plain backdrop, then the lit one where
/// the glass is.
#[cfg_attr(target_os = "none", optimize(size))]
fn whole(glass: &[Piece], r: Rect, put: &mut dyn FnMut(Rect, bool)) {
    put(r, false);
    for p in glass {
        let (y0, y1, body) = p.rows();
        let (y0, y1) = (y0.max(i32::from(r.y)), y1.min(i32::from(r.bottom())));
        let mut y = y0;
        while y < y1 {
            // A body's sides are straight: all its rows at once.
            let to = if body { y1 } else { y + 1 };
            if let Some((a, b)) = p.span(y) {
                let s = Rect::new(
                    a.max(0) as u16,
                    y as u16,
                    (b - a.max(0)) as u16,
                    (to - y) as u16,
                );
                let s = s.intersect(&r);
                if !s.is_empty() {
                    put(s, true);
                }
            }
            y = to;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    const AREA: Rect = Rect::new(0, 100, 480, 400);

    /// A card's three pieces, as `compose::lit_pieces` makes them.
    fn card(x0: i16, x1: i16, y0: i16, y1: i16) -> Vec<Piece> {
        [
            (y0, y0 + 6, x0 + 6, -1),
            (y0 + 6, y1 - 6, x0, 0),
            (y1 - 6, y1, x0, 1),
        ]
        .into_iter()
        .map(|(a, b, l, s)| Piece::of((a, b), (l, x0 + x1 - l), s))
        .collect()
    }

    fn list(by: i16, tall: i16, two: bool) -> Vec<Piece> {
        (0..40)
            .map(|k| k * (tall + 5) - by)
            .filter(|y| *y > 100 && y + tall < 500)
            .flat_map(|y| {
                let mut v = card(8, if two { 230 } else { 472 }, y, y + tall);
                if two {
                    v.extend(card(240, 472, y, y + tall));
                }
                v
            })
            .collect()
    }

    /// A piece's span is the pixels it covers, on every row.
    #[test]
    fn a_span_is_what_the_piece_covers() {
        for p in card(8, 472, 120, 166) {
            for y in 110..180 {
                let (a, b) = p.span(y).unwrap_or((0, 0));
                for x in 0..480 {
                    assert_eq!(p.covers(x, y), x >= a && x < b, "{p:?} {x} {y}");
                }
            }
        }
    }

    /// What is told turns the old picture into the new one exactly: nothing
    /// missed, nothing told that hadn't turned, nothing twice.
    #[test]
    fn only_what_turned_is_told_and_all_of_it() {
        for (two, tall) in [(false, 45), (false, 12), (true, 60)] {
            let mut was = Vec::new();
            for by in [0i16, 0, 1, 7, 37, 30, -12, 200] {
                let now = list(by, tall, two);
                let lit = |p: &[Piece], x, y| p.iter().any(|p| p.covers(x, y));
                let mut told = vec![None; 480 * 640];
                let mut n = 0;
                assert!(turned(&was, &now, AREA, &mut |r, on| {
                    n += 1;
                    for y in r.y..r.bottom() {
                        for x in r.x..r.right() {
                            let t = &mut told[usize::from(y) * 480 + usize::from(x)];
                            assert_eq!(*t, None, "{x} {y} twice");
                            *t = Some(on);
                        }
                    }
                }));
                for y in 0..640i32 {
                    for x in 0..480i32 {
                        let (a, b) = (lit(&was, x, y), lit(&now, x, y));
                        let want = ((100..500).contains(&y) && a != b).then_some(b);
                        assert_eq!(told[(y * 480 + x) as usize], want, "{by} {x} {y}");
                    }
                }
                std::println!("{two} {tall} by {by}: {n} parts");
                was = now;
            }
        }
    }

    /// Five pieces across a row: said, not told wrong.
    #[test]
    fn too_much_glass_across_is_said() {
        let now: Vec<Piece> = (0..5)
            .flat_map(|k| card(k * 90, k * 90 + 80, 120, 160))
            .collect();
        assert!(!turned(&[], &now, AREA, &mut |_, _| {}));
    }

    /// Any window's rows lie in one run, whatever was scrolled, and each is
    /// its row's pixels with its own dither.
    #[test]
    fn a_window_is_one_run_of_the_picture() {
        for ring in [448u16, 512] {
            let n = usize::from(ring);
            let mut pic = vec![0u32; 2 * n];
            for first in [-700, -513, -1, 0, 1, 300, 447, 511, 512, 5000] {
                for row in first..first + n as i32 {
                    for p in places(row, ring) {
                        pic[p] = row as u32;
                    }
                }
                let at = usize::from(start(first, ring));
                for k in 0..n {
                    assert_eq!(pic[at + k], (first + k as i32) as u32, "{ring} {first} {k}");
                }
            }
        }
        let px = [0xFF80_4020, 0x8012_3456, 0x0000_0000, 0x33FF_FFFF];
        for row in [-3, 0, 6] {
            let mut out = [0; 2];
            pack(row, &px, &mut out);
            for (x, p) in px.iter().enumerate() {
                let want = rp_gfx::layer::to_4444_dithered(*p, x, row.rem_euclid(4) as usize);
                assert_eq!((out[x / 2] >> (16 * (x % 2))) as u16, want);
            }
        }
    }
}
