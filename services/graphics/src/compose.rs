//! A moving list composed by the 3D core (R414 route (a),
//! `docs/design/list-3d-compose.md`, build step 3).
//!
//! A list's rows are translucent glass over the window's still backdrop,
//! so every pixel of its window changes as it moves, and moving composed
//! pixels would drag the backdrop (a look change). Here the window is
//! composed from two textures instead:
//!
//! - **The rows ring** (`rp_mbx3d_render::ring`, 512 x 512 ARGB8888, V
//!   wraps): the list's rows drawn alone by the CPU renderer (the look's
//!   reference: exact by construction), twiddled in. A row is drawn again
//!   only when its key changes (`rp_draw::changes::content_keys`: the
//!   commands drawing it, in content co-ordinates), so a fling draws only
//!   the rows it shows.
//! - **The backdrop**: the window's floor picture (RGB565, already the
//!   screen's own values: exact), copied into a texture once per picture.
//!
//! **Per-tile layers** (rule 0, the design's "build step 3"): the scene
//! holds a few whole-window objects (the backdrop, the ring translucent,
//! the ring opaque, and a band object per 8-pixel column sampling the ring
//! at a constant U), and each 8 x 16 tile lists only those its kind needs
//! (`Renderer::set_select`): content tiles the backdrop and the ring,
//! banded glass the backdrop and its column's band (each row one colour:
//! the row's own texel, exact, 16 texels a tile), opaque rows the ring
//! alone, empty glass the backdrop alone. The kinds come from per-row
//! class bits worked out as the rows are drawn.
//!
//! **The window's edge** (the second blocker): the core writes whole
//! tiles and dithers from the target's first pixel, so the area composed
//! starts on the screen's 4-pixel grid inside the window and is whole
//! tiles (at most the ring's 512 rows); the rest of the window stays in
//! the 2D frame, drawn there by its own path first (G2).
//!
//! The 32-bit texel's alpha in blending is **untested on the X51v**
//! (R419): this path is built and host-tested, never claimed to work on
//! the device before that check.

use rp_draw::changes::content_keys;
use rp_draw::{Cmd, Frame, NO_CLIP, Rect};
use rp_gfx::layer::{Layer, PlaneFormat};
use rp_gfx::render::CpuRenderer;
use rp_hal_api::RegisterBus;
use rp_mbx_render::LocalMem;
use rp_mbx3d_render::{self as r3d, Draw, KINDS, Paint, RING, Texture, UV_ONE, twiddle};

use crate::{ClientId, Graphics, Handle};

/// The widest window composed (the screen's).
pub const MAX_W: usize = 480;
/// Rows the CPU draws at a time (one tile row).
pub const STRIP_ROWS: usize = 16;
/// Ring rows: content row `y` lives in ring row `y mod 512`.
const RING_ROWS: usize = RING as usize;
/// Tile rows the area may have.
const TILE_ROWS: usize = RING_ROWS / 16;
/// 8-pixel columns the area may have.
const COLS: usize = MAX_W / 8;
/// The strip, then each ring row's key (two words), this frame's keys
/// (two words a row), and each ring row's class bits (three masks of two
/// words: all opaque, all clear, one colour, a bit an 8-pixel column).
const STRIP: usize = MAX_W * STRIP_ROWS;
const KEYS: usize = STRIP;
const NOW: usize = KEYS + 2 * RING_ROWS;
const CLASSES: usize = NOW + 2 * RING_ROWS;
/// Words of RAM the compose takes ([`Graphics::lend_rows`]): ~50 KB,
/// SDRAM the program lends (its RAM pool), not its zeroed RAM.
pub const WORDS: usize = CLASSES + 6 * RING_ROWS;

/// The scene's slots: the backdrop, the ring translucent and opaque, and
/// the band objects from [`BAND`] on, one an 8-pixel column.
const BACK: usize = 0;
const ROWS: usize = 1;
const SOLID: usize = 2;
const BAND: usize = 3;
const _: () = assert!(BAND + COLS <= r3d::MAX_SLOTS);
/// Tile kinds and the objects each lists (drawn in slot order).
const CONTENT: u8 = 0;
const BANDED: u8 = 1;
const OPAQUE: u8 = 2;
const BARE: u8 = 3;
const ALLOW: [u64; KINDS] = [
    1 << BACK | 1 << ROWS,
    1 << BACK | ((1 << COLS) - 1) << BAND,
    1 << SOLID,
    1 << BACK,
];
/// The ring and the backdrop (1 MiB and 512 KiB of the 2700G's pool).
const QUOTA: u32 = 3 << 19;
/// The backdrop texture's side code (512).
const BACK_CODE: u8 = 6;

/// Why a frame's list wasn't composed (it went by the 2D path).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No moving list in the frame.
    NoList,
    /// The program lent no 3D state or no RAM for the rows.
    No3d,
    /// The page layer or a commit is up (ADR-0034 amendment P rules 2, 4).
    Layer,
    /// The window holds no whole tile on the dither's grid.
    Small,
    /// The window's floor isn't the backdrop picture.
    Floor,
    /// Something other than the list draws inside the area.
    Covered,
    /// Another client's scene is open.
    Scene,
    /// No room: the pool or the quota, or the renderer refused.
    Memory,
    /// Nothing inside the area changed and no scene of ours is open.
    Still,
}

/// What the compose has done, for the run's log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Frames whose list the 3D core composed.
    pub frames: u32,
    /// Rows the CPU drew into the ring.
    pub rows: u32,
    /// Tiles marked to render, by kind: content, banded, opaque, bare.
    pub tiles: [u32; KINDS],
    /// Tiles left unrendered: the backdrop alone before and after.
    pub still: u32,
    /// Frames with a list that went by the 2D path, and the last reason.
    pub skipped: u32,
    /// The last reason one went by the 2D path.
    pub why: Option<Why>,
}

/// The compose's state, kept in the program's [`crate::ThreeD`].
pub(crate) struct State {
    pub(crate) client: Option<ClientId>,
    ring: Option<Handle>,
    /// The backdrop's block, and the floor picture (place, generation)
    /// and area it was copied from.
    back: Option<(Handle, (usize, u32), Rect)>,
    /// The last frame composed: its area, and its bare tiles (a bit a
    /// column) each tile row.
    last: Option<(Rect, [u64; TILE_ROWS])>,
    stats: Stats,
}

impl State {
    pub(crate) const NEW: Self = Self {
        client: None,
        ring: None,
        back: None,
        last: None,
        stats: Stats {
            frames: 0,
            rows: 0,
            tiles: [0; KINDS],
            still: 0,
            skipped: 0,
            why: None,
        },
    };
}

/// The area of `win` the 3D core composes: its top left rounded in to
/// the screen's 4-pixel grid (the core's dither starts at the target's
/// first pixel; the 2D frame's at the screen's), sized down to whole 8 x
/// 16 tiles and at most the ring's rows. `None` if no tile fits.
#[must_use]
pub fn area_of(win: Rect) -> Option<Rect> {
    let x = win.x.next_multiple_of(4);
    let y = win.y.next_multiple_of(4);
    let w = (win.right().saturating_sub(x) & !7).min(MAX_W as u16);
    let h = (win.bottom().saturating_sub(y) & !15).min(RING_ROWS as u16);
    (w > 0 && h > 0).then(|| Rect::new(x, y, w, h))
}

/// Whether `frame`'s list can be composed by the 3D core, read from the
/// frame alone (no GPU): its window, offset and area, or why not. The
/// floor must be the backdrop picture over the whole area, and nothing
/// but the list may draw inside the area (a command before it would be
/// under the backdrop, one after it under the render).
pub fn eligible(frame: &Frame) -> Result<(Rect, i32, Rect), Why> {
    let (win, offset) = frame.moving().ok_or(Why::NoList)?;
    let area = area_of(win).ok_or(Why::Small)?;
    if !frame.floor_picture()
        || !frame
            .floor()
            .is_some_and(|(r, _, _)| r.intersect(&area) == area)
    {
        return Err(Why::Floor);
    }
    let (mut first, mut inside, mut clip) = (true, false, NO_CLIP);
    for c in frame.cmds() {
        match *c {
            Cmd::Moving { r, .. } => {
                inside = first;
                first = false;
                clip = r;
            }
            Cmd::Clip { r } => {
                inside = false;
                clip = r;
            }
            _ if inside => {}
            _ => {
                if !c.bounds(frame).intersect(&clip).intersect(&area).is_empty() {
                    return Err(Why::Covered);
                }
            }
        }
    }
    Ok((win, offset, area))
}

/// Each tile row's columns all opaque, all clear, and each row one
/// colour (a bit an 8-pixel column).
type Kinds = [[u64; 3]; TILE_ROWS];

/// Tile column `tx`'s kind from its tile row's [`Kinds`].
const fn kind(k: &[u64; 3], tx: usize) -> u8 {
    let bit = 1 << tx;
    if k[0] & bit != 0 {
        OPAQUE
    } else if k[1] & bit != 0 {
        BARE
    } else if k[2] & bit != 0 {
        BANDED
    } else {
        CONTENT
    }
}

/// The frame's list drawn alone into `strip` (rows of [`MAX_W`], the
/// screen's rows from `y0`) by the CPU renderer: the rows' own pixels.
#[inline(never)]
fn draw_strip(
    strip: &mut [u32],
    pics: Option<&'static rp_draw::pics::Pics<'static>>,
    frame: &Frame,
    y0: u32,
) -> Result<(), Why> {
    let rows = (strip.len() / MAX_W) as u32;
    let layer = Layer::new(strip, MAX_W as u32, rows, MAX_W)
        .ok_or(Why::Memory)?
        .at_row(y0);
    let mut none: [u8; 0] = [];
    let mut cpu = CpuRenderer::new(layer, &mut none, 0, PlaneFormat::Argb8888);
    if let Some(p) = pics {
        cpu.set_pics(p);
    }
    cpu.draw_moving(frame, rp_gfx::Rect::new(0, y0, MAX_W as u32, rows));
    Ok(())
}

/// A row's 8-pixel columns: all opaque, all clear, all one colour (a bit
/// a column each).
#[inline(never)]
fn classes(px: &[u32]) -> [u64; 3] {
    let mut m = [0u64; 3];
    for (c, p) in px.as_chunks::<8>().0.iter().enumerate() {
        let (mut and, mut or, mut same) = (!0u32, 0u32, true);
        for &v in p {
            and &= v;
            or |= v;
            same &= v == p[0];
        }
        let bit = 1 << c;
        m[0] |= if and >> 24 == 0xFF { bit } else { 0 };
        m[1] |= if or >> 24 == 0 { bit } else { 0 };
        m[2] |= if same { bit } else { 0 };
    }
    m
}

/// `v` into `w[at]` (low) and `w[at + 1]` (high).
fn put64(w: &mut [u32], at: usize, v: u64) {
    w[at] = v as u32;
    w[at + 1] = (v >> 32) as u32;
}

/// A ring row's key: `(low, high)` words, 0 never a real one.
fn key_at(w: &[u32], i: usize) -> u64 {
    u64::from(w[2 * i + 1]) << 32 | u64::from(w[2 * i])
}

/// A whole-area quad over `tex`: `u` its U at the left and right, `v0`
/// its V at the top, one texel a pixel down.
fn layer(w: u16, h: u16, tex: Texture, u: (i32, i32), v0: i32) -> Draw {
    let v1 = v0 + i32::from(h) * (UV_ONE / RING as i32);
    Draw::rect(
        0,
        0,
        i32::from(w),
        i32::from(h),
        Paint::Texture {
            tex,
            uv: [(u.0, v0), (u.1, v0), (u.1, v1), (u.0, v1)],
            tint: 0xFFFF_FFFF,
        },
    )
}

/// Copies the floor picture's `area` (RGB565 at `at`, the screen's
/// layout) into the backdrop texture `t` (side 512), twiddled: two rows
/// at a time, each 2 x 2 block two words (texels `(x, y)`, `(x, y + 1)`,
/// `(x + 1, y)`, `(x + 1, y + 1)`).
fn store_back<M: LocalMem>(mem: &mut M, t: &Texture, at: usize, area: Rect) {
    let stride = 2 * MAX_W;
    let (w, h) = (usize::from(area.w), usize::from(area.h));
    for y in (0..h).step_by(2) {
        let row = |k: usize| at + (usize::from(area.y) + y + k) * stride + 2 * usize::from(area.x);
        for x in (0..w).step_by(2) {
            let a = mem.load(row(0) + 2 * x).unwrap_or(0);
            let b = mem.load(row(1) + 2 * x).unwrap_or(0);
            let i = twiddle(x as u32, y as u32);
            mem.store(
                t.at as usize + 2 * i as usize,
                &[a & 0xFFFF | b << 16, a >> 16 | b & 0xFFFF_0000],
            );
        }
    }
    mem.sync();
}

impl<'a, R: RegisterBus, M: LocalMem> Graphics<'a, R, M> {
    /// Lends the 3D compose its RAM ([`WORDS`] words: the strip the rows
    /// are drawn into, the ring rows' keys and classes), with the 3D state
    /// lent at [`Self::new`]. `false` (nothing lent) if too short.
    pub fn lend_rows(&mut self, words: &'a mut [u32]) -> bool {
        if words.len() < WORDS {
            return false;
        }
        // No ring row holds anything yet (0 is no key).
        words[KEYS..NOW].fill(0);
        // The scene's room, made now where the stack is shallow.
        if self.three_d.as_deref().is_some_and(|t| t.scene.is_none()) && self.scene_room().is_err()
        {
            return false;
        }
        self.rows = Some(words);
        true
    }

    /// What the 3D compose has done (`None`: no 3D state lent).
    #[must_use]
    pub fn compose_stats(&self) -> Option<Stats> {
        self.three_d.as_deref().map(|t| t.compose.stats)
    }

    /// [`Self::frame`], with the frame's moving list (`Cmd::Moving`)
    /// composed by the 3D core where it can be ([`eligible`], the 3D state
    /// and the rows' RAM lent, the pool's room): its rows drawn into the
    /// ring as they change, each tile of the area given its layers, the
    /// area cut out of the frame's damage (the 2D frame draws the rest of
    /// the window and the screen), and the scene rendered after it. Any
    /// other frame, or one that can't be composed, goes by the 2D path as
    /// [`Self::frame`]'s.
    pub fn frame_moving<C: r3d::Clock>(
        &mut self,
        frame: &mut Frame,
        clock: &mut C,
    ) -> Result<crate::Step, crate::Error> {
        if self.job == crate::Job::None && !self.aside_held() {
            match self.compose(frame) {
                Ok(Some(area)) => frame.cut_damage(area),
                Ok(None) => {}
                Err(why) => {
                    self.quit(frame, why);
                    if let Some(t) = self.three_d.as_deref_mut()
                        && !matches!(why, Why::NoList | Why::Still)
                    {
                        t.compose.stats.skipped += 1;
                        t.compose.stats.why = Some(why);
                    }
                }
            }
        }
        self.frame(frame, clock)
    }

    /// Ends the compose for this frame: the scene closed (its area back to
    /// 2D, the frame told to draw it if a held render owed it pixels), and
    /// with no list at all the ring and backdrop given back.
    #[inline(never)]
    fn quit(&mut self, frame: &mut Frame, why: Why) {
        let Some(t) = self.three_d.as_deref_mut() else {
            return;
        };
        let st = &mut t.compose;
        st.last = None;
        let Some(c) = st.client else {
            return;
        };
        if let Some(s) = t.scene.as_mut().filter(|s| s.live && s.owner == c.0) {
            // Both screens hold the area as last rendered (amendment P's
            // copies); only tiles a held render still owes are stale.
            if s.r.dirty() != 0 {
                frame.damage(Rect::new(s.x, s.y, s.w, s.h));
            }
            let freed = s.r.release_in_place(&mut self.pool);
            debug_assert!(freed, "the scene's regions not in the pool");
            // Closed where it lies, its room kept (taken out, it was a 12
            // KiB frame).
            s.live = false;
        }
        if why == Why::NoList {
            let st = &mut t.compose;
            let blocks = [st.ring.take(), st.back.take().map(|b| b.0)];
            for h in blocks.into_iter().flatten() {
                let _ = self.free(c, h);
            }
        }
    }

    /// The frame's list made ready for the 3D core (see
    /// [`Self::frame_moving`]): the area to cut from the 2D frame's
    /// damage, `None` with nothing to render (the scene kept), or why
    /// not.
    #[inline(never)]
    fn compose(&mut self, frame: &mut Frame) -> Result<Option<Rect>, Why> {
        let (win, offset, area) = eligible(frame)?;
        if self.three_d.is_none() || self.rows.is_none() {
            return Err(Why::No3d);
        }
        if self.layer().is_some() || self.commit_pending() {
            return Err(Why::Layer);
        }
        let floor = self.two_d.floor_picture().ok_or(Why::Floor)?;
        let mine = self.three_d.as_deref().and_then(|t| t.compose.client);
        let ours_same = match self.open() {
            Some(s) if Some(s.owner) != mine.map(|c| c.0) => return Err(Why::Scene),
            Some(s) => Rect::new(s.x, s.y, s.w, s.h) == area,
            None => false,
        };
        if !frame.dirty().iter().any(|d| !d.intersect(&area).is_empty()) {
            return if ours_same { Ok(None) } else { Err(Why::Still) };
        }
        let c = match mine {
            Some(c) => c,
            None => {
                let c = self.client(QUOTA).ok_or(Why::Memory)?;
                if let Some(t) = self.three_d.as_deref_mut() {
                    t.compose.client = Some(c);
                }
                c
            }
        };
        if !ours_same {
            if self.open().is_some() {
                self.quit(frame, Why::Still);
            }
            let params = if self.lists_on_die {
                rp_vram_map::LISTS_ON_DIE
            } else {
                rp_vram_map::PARAMS
            };
            // The scene's room was made at `lend_rows`: made again in
            // place here, no renderer on this deep stack.
            self.reopen(c, area, params).map_err(|_| Why::Memory)?;
            if let Some(s) = self.open_mut() {
                s.r.set_select(Some(ALLOW));
            }
        }
        let ring = self.ring_texture(c)?;
        let back = self.back_texture(c, floor, area)?;
        let c0 = i32::from(area.y) - i32::from(win.y) + offset;
        let kinds = self.draw_rows(frame, ring, area, c0)?;
        self.place(frame, area, c0, (ring, back), &kinds)?;
        Ok(Some(area))
    }

    /// The ring's texture, made (and every row forgotten) if none.
    fn ring_texture(&mut self, c: ClientId) -> Result<Texture, Why> {
        let held = self.three_d.as_deref().and_then(|t| t.compose.ring);
        let h = match held {
            Some(h) => h,
            None => {
                let h = self
                    .upload_with(c, r3d::RING_CODE, r3d::format::ARGB8888, 1, |pool, _| {
                        r3d::ring(pool)
                    })
                    .map_err(|_| Why::Memory)?;
                if let Some(w) = self.rows.as_deref_mut() {
                    w[KEYS..NOW].fill(0);
                }
                if let Some(t) = self.three_d.as_deref_mut() {
                    t.compose.ring = Some(h);
                }
                h
            }
        };
        self.texture(c, h).map_err(|_| Why::Memory)
    }

    /// The backdrop's texture, copied again from the floor picture when it
    /// or the area changed.
    fn back_texture(
        &mut self,
        c: ClientId,
        floor: (usize, u32),
        area: Rect,
    ) -> Result<Texture, Why> {
        let held = self.three_d.as_deref().and_then(|t| t.compose.back);
        let h = match held {
            Some((h, f, a)) if f == floor && a == area => h,
            old => {
                if let Some((h, _, _)) = old {
                    let _ = self.free(c, h);
                }
                let h = self
                    .upload_with(c, BACK_CODE, r3d::format::RGB565, 1, |pool, mem| {
                        let t = r3d::blank(pool, BACK_CODE, r3d::format::RGB565)?;
                        store_back(mem, &t, floor.0, area);
                        Some(t)
                    })
                    .map_err(|_| Why::Memory)?;
                if let Some(t) = self.three_d.as_deref_mut() {
                    t.compose.back = Some((h, floor, area));
                }
                h
            }
        };
        self.texture(c, h).map_err(|_| Why::Memory)
    }

    /// Draws into the ring the area's rows (content rows `c0..`) whose
    /// keys changed, sorting each drawn row's 8-pixel columns into the
    /// class bits; then gives each tile its kind. Returns each tile row's
    /// kinds: its columns all opaque, all clear, each row one colour.
    fn draw_rows(
        &mut self,
        frame: &Frame,
        ring: Texture,
        area: Rect,
        c0: i32,
    ) -> Result<Kinds, Why> {
        let pics = self.two_d.pics();
        let (_, mem) = self.two_d.parts();
        let w = self.rows.as_deref_mut().ok_or(Why::No3d)?;
        let n = usize::from(area.h);
        let (ax, cols) = (usize::from(area.x), usize::from(area.w) / 8);
        let _ = content_keys(frame, c0, &mut w[NOW..NOW + 2 * n]);
        let ring_row = |i: usize| (c0 + i as i32).rem_euclid(RING as i32) as usize;
        // Content keys are never 0 (0: nothing held): the low bit set.
        let fresh = |w: &[u32], i: usize| key_at(&w[NOW..], i) | 1;
        let mut drawn = 0;
        let mut i = 0;
        while i < n {
            if key_at(&w[KEYS..], ring_row(i)) == fresh(w, i) {
                i += 1;
                continue;
            }
            let start = i;
            while i < n && i - start < STRIP_ROWS && key_at(&w[KEYS..], ring_row(i)) != fresh(w, i)
            {
                i += 1;
            }
            let rows = i - start;
            let y0 = u32::from(area.y) + start as u32;
            draw_strip(&mut w[..MAX_W * rows], pics, frame, y0)?;
            for j in 0..rows {
                let m = classes(&w[j * MAX_W + ax..j * MAX_W + ax + 8 * cols]);
                let t = ring_row(start + j);
                let k = fresh(w, start + j);
                for (s, v) in m.into_iter().enumerate() {
                    put64(w, CLASSES + 6 * t + 2 * s, v);
                }
                put64(w, KEYS + 2 * t, k);
            }
            let ok = r3d::ring_store(
                mem,
                &ring,
                c0 + start as i32,
                &w[ax..],
                (u32::from(area.w), MAX_W, rows as u32),
            );
            if !ok {
                return Err(Why::Memory);
            }
            drawn += rows as u32;
        }
        // Each tile's kind from its 16 rows' class bits.
        let class = |w: &[u32], t: usize, s: usize| key_at(&w[CLASSES + 6 * t..], s);
        let mut kinds = [[0u64; 3]; TILE_ROWS];
        for (ty, k) in kinds.iter_mut().enumerate().take(n / 16) {
            *k = [!0; 3];
            for i in ty * 16..ty * 16 + 16 {
                for (s, m) in k.iter_mut().enumerate() {
                    *m &= class(w, ring_row(i), s);
                }
            }
        }
        let Some(t) = self.three_d.as_deref_mut() else {
            return Err(Why::No3d);
        };
        t.compose.stats.rows += drawn;
        let s = t.scene.as_mut().filter(|s| s.live).ok_or(Why::Scene)?;
        for (ty, k) in kinds.iter().enumerate().take(n / 16) {
            for tx in 0..cols {
                s.r.set_kind(tx as u32, ty as u32, kind(k, tx));
            }
        }
        Ok(kinds)
    }

    /// Sets the scene's objects at this frame's offset (marking nothing)
    /// and marks the tiles the frame's damage meets in the area, but those
    /// showing only the backdrop now and last frame.
    fn place(
        &mut self,
        frame: &Frame,
        area: Rect,
        c0: i32,
        (ring, back): (Texture, Texture),
        kinds: &Kinds,
    ) -> Result<(), Why> {
        let (_, mem) = self.two_d.parts();
        let Some(t) = self.three_d.as_deref_mut() else {
            return Err(Why::No3d);
        };
        let s = t.scene.as_mut().filter(|s| s.live).ok_or(Why::Scene)?;
        let (w, h) = (area.w, area.h);
        let texel = UV_ONE / RING as i32;
        let v0 = c0.rem_euclid(RING as i32) * texel;
        let wide = (0, i32::from(w) * texel);
        let cols = u32::from(w) / 8;
        for slot in 0..BAND + COLS {
            let c = slot.wrapping_sub(BAND) as u32;
            let d = match slot {
                BACK => Some(layer(w, h, back, wide, 0)),
                ROWS => Some(layer(w, h, ring, wide, v0).over()),
                SOLID => Some(layer(w, h, ring, wide, v0)),
                _ if c < cols => {
                    // The column's texel centre: every pixel of a row
                    // reads it.
                    let u = (16 * c as i32 + 1) * (texel / 2);
                    let mut band = layer(8, h, ring, (u, u), v0).over();
                    for p in &mut band.corners {
                        p.x += 8 * c as i32 * r3d::SUB;
                    }
                    Some(band)
                }
                _ => None,
            };
            s.r.set_quiet(mem, slot, d.as_ref())
                .map_err(|_| Why::Memory)?;
        }
        let st = &mut t.compose;
        let last = st.last.filter(|(a, _)| *a == area).map(|(_, b)| b);
        let (ax, ay) = (i32::from(area.x), i32::from(area.y));
        let mut marked = r3d::Tiles::new();
        for d in frame.dirty() {
            let i = d.intersect(&area);
            if i.is_empty() {
                continue;
            }
            let r = r3d::TileRect::of_pixels(
                i32::from(i.x) - ax,
                i32::from(i.y) - ay,
                i32::from(i.right()) - ax,
                i32::from(i.bottom()) - ay,
                cols,
                u32::from(h) / 16,
            );
            marked.add_rect(r, cols);
        }
        let mut bare = [0u64; TILE_ROWS];
        for (b, [a, z, _]) in bare.iter_mut().zip(kinds) {
            *b = z & !a;
        }
        for k in marked.iter() {
            let (tx, ty) = (k as u32 % cols, k / cols as usize);
            let b = 1u64 << tx;
            if bare[ty] & b != 0 && last.is_some_and(|l| l[ty] & b != 0) {
                st.stats.still += 1;
                continue;
            }
            st.stats.tiles[usize::from(kind(&kinds[ty], tx as usize))] += 1;
            s.r.invalidate(8 * tx as i32, 16 * ty as i32, 8, 16);
        }
        st.last = Some((area, bare));
        st.stats.frames += 1;
        Ok(())
    }
}
