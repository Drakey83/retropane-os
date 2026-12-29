//! The page layer (ADR-0034 C4 as changed, L2; sheet
//! `docs/research/sheets/weather-gpu-movement.md`, "The plane path build, as
//! built"): a page's glass and text drawn once into an ARGB4444 picture (V3)
//! with per-pixel alpha, shown on the video plane over a still screen, and
//! moved by repointing the plane in the blanking: no engine runs a frame.
//!
//! - **One atomic commit a refresh** (the modern way: Linux's atomic mode
//!   setting). The layer's picture, window and on/off, and the 2D
//!   renderer's held flip, are staged and written for one refresh, the
//!   changed registers only: the window's place in scan lines 640-642, the
//!   rest from 643 on (the chip takes the place once, as line 643 begins,
//!   and everything else at once: night-2700g-split and -ends2 on the
//!   X51v). A newer window
//!   replaces a staged one: the latest wins, never a queue of stale frames.
//!   A hand-off between the composed screen and the screen with its layer
//!   is one commit, so it lands in one refresh (M4).
//! - **Pictures by handle** (ADR-0030 G3, ADR-0027): pool blocks under the
//!   client's quota; a window reading outside its picture or starting off
//!   the plane's 16-byte grid is refused, never shown.
//! - **Amendment P by construction** (ADR-0034 rules 2 and 4): the layer's
//!   pictures lie outside the safe region, so the layer can't show while a
//!   3D scene is open, nor a scene open while it shows.
//! - **An app composed aside** ([`Source::Aside`]): a 2D frame drawn into
//!   the picture not on screen and shown only through the layer's window
//!   (RGB565, opaque): Reveal's app growing out of the Today card, handed
//!   over by one commit that shows the same pixels on the graphics plane.

use rp_draw::{Frame, Renderer as _};
use rp_drv_mbx_display::layers::{self, Blend, Layer, Scale, Slot, VideoFormat, VideoPlane};
use rp_hal_api::{Field, RegisterBus};
use rp_mbx_render::LocalMem;
use rp_mbx3d_render::Clock;

use super::{ClientId, Error, Graphics, Handle, Job, Step};

/// Page pictures at once, all clients together (a page, the next page, a
/// turn's strip, the app composed ahead and its chrome), and the radar's
/// band pictures (R184 step 2: three at most, its frames' rainy bands
/// handed out inside them by the radar itself).
pub const PICTURES: usize = 9;

/// The lines the window's place is written on
/// ([`rp_drv_mbx_display::PLACE_LINES`]): a commit that moves it, or puts the
/// layer on, begins here and ends on the flip lines, 77 us later at most.
/// Written wholly on 643 (as first built) the window came a refresh after
/// its picture (today-0048); wholly on 640-642, a flip or a window reaching
/// the last rows mixed two pictures (night-2700g-edge, -split).
const PLACE: (u32, u32) = (
    *rp_drv_mbx_display::PLACE_LINES.start(),
    *rp_drv_mbx_display::PLACE_LINES.end(),
);
/// The layer's nine registers as last written, in the driver's order; while
/// it is off none is known (a value none of them is ever given).
#[derive(Clone, Copy, Debug)]
struct Regs([u32; 9]);

impl Default for Regs {
    fn default() -> Self {
        Self([!0; 9])
    }
}
/// The screens' stride (RGB565, 480 wide): an app composed aside.
const SCREEN_STRIDE: u32 = 960;

/// Where the layer shows on screen and what of its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// The window's left edge on screen.
    pub x: u16,
    /// Its top edge.
    pub y: u16,
    /// Its width (even).
    pub w: u16,
    /// Its height (even).
    pub h: u16,
    /// The picture's row shown at the window's top.
    pub row: u16,
    /// The picture's column shown at its left (on the plane's 16-byte grid:
    /// a multiple of 8 pixels at 2 bytes a pixel).
    pub col: u16,
}

/// What the layer shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// One of the client's page pictures (ARGB4444, per-pixel alpha).
    Picture(Handle),
    /// The 2D frame composed aside (RGB565, opaque), while one is held
    /// ([`Graphics::frame_commit`] with `aside`).
    Aside,
}

/// The layer's state: its source and window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerState {
    /// What it shows.
    pub src: Source,
    /// Where.
    pub win: Window,
}

/// A page picture's record.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pic {
    live: bool,
    owner: u8,
    generation: u16,
    at: u32,
    w: u16,
    h: u16,
    /// RGB565 and opaque (an app composed ahead), else ARGB4444 glass.
    rgb565: bool,
    /// ARGB8888 glass: 4 bytes a pixel, its edges kept smooth (a page whose
    /// anti-aliased drawing ARGB4444 would band and dither: Hourly's line,
    /// 2026-10-31).
    argb8888: bool,
    /// The last compose into it landed nothing whole (a frame the renderer
    /// dropped on a full FIFO, or a copy out that stalled): its pixels are
    /// not that frame's ([`Graphics::picture_ready`], R396).
    stale: bool,
}

impl Pic {
    /// Bytes a row.
    const fn stride(&self) -> u32 {
        let bpp = if self.argb8888 { 4 } else { 2 };
        (self.w as u32 * bpp).div_ceil(16) * 16
    }
}

/// The next commit: the layer as it should be from the next blanking (its
/// owner), and whether the held 2D frame is flipped with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Staged {
    layer: Option<(LayerState, u8)>,
    flip: bool,
    /// The layer's registers, worked out when staged (the blanking then
    /// only writes them); `None` until an aside source has landed.
    regs: Option<[(usize, u32); 9]>,
    /// The screen plane pointed at this RGB565 picture (an app's screen
    /// composed ahead), with the commit.
    screen_at: Option<u32>,
    /// Its 2D frame was dropped (audit E6): the commit waits for the next
    /// 2D frame (drawn whole after the drop) and is flipped with it, never
    /// its layer shown over the screen's previous frame.
    held: bool,
}

/// The layer's own state in the service.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LayerRec {
    pics: [Pic; PICTURES],
    /// The layer on screen and its owner.
    shown: Option<(LayerState, u8)>,
    /// Its nine registers' values as last written (in the driver's order).
    regs: Regs,
    /// The commit waiting for the blanking.
    staged: Option<Staged>,
    /// The pictures the 2D renderer's wallpaper bands read (by slot):
    /// never given back while it does.
    bands: u32,
    /// The picture that is the 2D renderer's floor (by slot): never given
    /// back while it is ([`Graphics::floor_picture`]).
    floor: Option<u16>,
    /// A 2D frame held aside (shown only through the layer).
    aside: bool,
}

/// The layer's counts, for the logs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Commits {
    /// Commits written.
    pub done: u32,
    /// ... of them, ending outside the plane window (may have torn).
    pub late: u32,
    /// The scan line the last commit ended on.
    pub last_line: Option<u32>,
    /// Registers written by the last commit.
    pub last_regs: u32,
}

/// Bytes a line of a `w`-pixel ARGB4444 picture, on the plane's 16-byte
/// grid.
const fn stride(w: u16) -> u32 {
    (w as u32 * 2).div_ceil(16) * 16
}

impl LayerRec {
    /// Every picture's pixels lost (Game Mode's hand-back): each live one
    /// stale until composed into again, none read by the renderer's bands
    /// or floor (the renderer forgets them too), no frame held aside and no
    /// commit staged. The pictures stay their owners', and the layer shown
    /// stays as the registers put back say.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(crate) fn memory_lost(&mut self) {
        for p in self.pics.iter_mut().filter(|p| p.live) {
            p.stale = true;
        }
        self.bands = 0;
        self.floor = None;
        self.aside = false;
        self.staged = None;
    }
}

impl<R: RegisterBus, M: LocalMem> Graphics<'_, R, M> {
    /// A `w` x `h` ARGB4444 page picture for client `c`, within its quota
    /// (cleared to transparent by the caller's first write).
    pub fn picture(&mut self, c: ClientId, w: u16, h: u16) -> Result<Handle, Error> {
        let rec = self.rec(c)?;
        if !(2..=2048).contains(&w) || !(2..=2048).contains(&h) {
            return Err(Error::BadWindow);
        }
        let bytes = stride(w) * u32::from(h);
        if rec.used.saturating_add(bytes) > rec.quota {
            return Err(Error::Quota);
        }
        let k = self
            .layer
            .pics
            .iter()
            .position(|p| !p.live)
            .ok_or(Error::NoMemory)?;
        let at = self.pool.alloc(bytes, 16).ok_or(Error::NoMemory)?;
        let p = &mut self.layer.pics[k];
        *p = Pic {
            live: true,
            owner: c.0,
            generation: p.generation,
            at,
            w,
            h,
            rgb565: false,
            argb8888: false,
            stale: false,
        };
        self.clients[usize::from(c.0)].used += bytes;
        Ok(Handle {
            slot: k as u16,
            generation: p.generation,
        })
    }

    /// A `w` x `h` ARGB8888 page picture for client `c` (4 bytes a pixel,
    /// `VSCTRL` code 8 with per-pixel alpha: proven on the X51v, run WG),
    /// within its quota.
    pub fn picture_argb8888(&mut self, c: ClientId, w: u16, h: u16) -> Result<Handle, Error> {
        // Allocated as a 16-bit picture twice as wide: the same bytes.
        let wide = w.checked_mul(2).ok_or(Error::BadWindow)?;
        let h2 = self.picture(c, wide, h)?;
        let p = &mut self.layer.pics[usize::from(h2.slot)];
        p.w = w;
        p.argb8888 = true;
        Ok(h2)
    }

    /// A 480 x 640 RGB565 picture for client `c` (an app composed ahead by
    /// [`Self::compose_into`], shown opaque through the layer: Reveal's
    /// window from the first refresh after the tap).
    pub fn picture_rgb565(&mut self, c: ClientId) -> Result<Handle, Error> {
        let h = self.picture(c, 480, 640)?;
        self.layer.pics[usize::from(h.slot)].rgb565 = true;
        Ok(h)
    }

    /// A 480 x `h` RGB565 picture for client `c` (R184 step 2: a radar
    /// frame's bands, composed once over the map), within its quota.
    pub fn picture_rgb565_rows(&mut self, c: ClientId, h: u16) -> Result<Handle, Error> {
        let p = self.picture(c, 480, h)?;
        self.layer.pics[usize::from(p.slot)].rgb565 = true;
        Ok(p)
    }

    /// The 2D renderer's wallpaper read band by band (R184 step 2): rows
    /// from `top` on, `h` at a time, band `k` from `bands[k]` (client
    /// `c`'s RGB565 picture, 480 wide, from its row: checked here, so the
    /// renderer is only ever given the allocator's addresses, ADR-0023
    /// rule 7) or the wallpaper where `None`; `changed` is the screen
    /// this changes, drawn again there only
    /// (`Mbx2dRenderer::wallpaper_bands`). The pictures named can't be
    /// given back until another call stops naming them; `&[]` reads the
    /// wallpaper alone again.
    pub fn wallpaper_bands(
        &mut self,
        c: ClientId,
        top: u16,
        h: u16,
        bands: &[Option<(Handle, u16)>],
        changed: &[rp_draw::Rect],
    ) -> Result<(), Error> {
        self.rec(c)?;
        if bands.len() > rp_mbx_render::BANDS
            || h == 0
            || u32::from(top) + u32::from(h) * bands.len() as u32 > 640
        {
            return Err(Error::BadWindow);
        }
        let mut at = [None; rp_mbx_render::BANDS];
        let mut used = 0u32;
        for (out, b) in at.iter_mut().zip(bands) {
            let Some((ph, row)) = *b else {
                continue;
            };
            let p = self.pic(c.0, ph)?;
            if !p.rgb565 || p.w != 480 || u32::from(row) + u32::from(h) > u32::from(p.h) {
                return Err(Error::BadWindow);
            }
            *out = Some((p.at + u32::from(row) * p.stride()) as usize);
            used |= 1 << ph.slot;
        }
        self.layer.bands = used;
        self.two_d
            .wallpaper_bands(top, h, &at[..bands.len()], changed);
        Ok(())
    }

    /// The 2D renderer's floor picture (design-language.md version 3: the
    /// window's backdrop, light behind the glass): client `c`'s own
    /// 480 x 640 RGB565 picture `h`, read where a frame whose floor is the
    /// picture would read the wallpaper (`Mbx2dRenderer::set_floor_picture`).
    /// Checked here, so the renderer is only ever given the allocator's
    /// address (ADR-0023 rule 7). Call again after its pixels change;
    /// `None` gives it back. The picture can't be freed while it is the
    /// floor.
    pub fn floor_picture(&mut self, c: ClientId, h: Option<Handle>) -> Result<(), Error> {
        self.rec(c)?;
        let at = match h {
            Some(h) => {
                let p = self.pic(c.0, h)?;
                // One screen, or two: the second the first lit by the
                // glass streaks, read under Aero glass in the window
                // (`Mbx2dRenderer::set_floor_frost`).
                if !p.rgb565 || p.w != 480 || (p.h != 640 && p.h != 1280) {
                    return Err(Error::BadWindow);
                }
                Some((p.at as usize, h.slot, p.h == 1280))
            }
            None => None,
        };
        self.layer.floor = at.map(|(_, slot, _)| slot);
        self.two_d.set_floor_picture(at.map(|(a, _, _)| a));
        self.two_d
            .set_floor_frost(at.is_some_and(|(_, _, lit)| lit));
        Ok(())
    }

    /// Composes the 2D `frame` (drawn whole: its damage the screen) into
    /// client `c`'s RGB565 picture `h`, not shown: the 2D renderer draws it
    /// into the picture not on screen, the 2D engine copies it out, and the
    /// renderer redraws its next two frames whole (its back picture held
    /// something else). [`Self::poll`] drives it.
    pub fn compose_into<C: Clock>(
        &mut self,
        c: ClientId,
        frame: &Frame,
        h: Handle,
        clock: &mut C,
    ) -> Result<Step, Error> {
        self.rec(c)?;
        let p = self.pic(c.0, h)?;
        if !p.rgb565 {
            return Err(Error::BadHandle);
        }
        if self.job != Job::None || self.layer.aside || self.commit_pending() {
            return Err(Error::Busy);
        }
        self.two_d.draw(frame);
        self.job = Job::Compose { at: p.at };
        Ok(self.poll(clock))
    }

    /// Composes client `c`'s screen `frame` (drawn whole: its damage the
    /// screen) into the kept picture, not shown, as [`Self::compose_into`]
    /// does into a picture: Today composed ahead while it isn't shown, so a
    /// return to it finds its list already drawn (the ruling of 2026-11-12
    /// on R191, the Reveal pattern reused; run today-0139: kept in the
    /// light look and come back to in the dark, the return drew half the
    /// screen, 60.3 ms). The kept screen is unusable until it lands, then
    /// `c`'s ([`Self::seed_next_frame`]).
    pub fn compose_kept<C: Clock>(
        &mut self,
        c: ClientId,
        frame: &Frame,
        clock: &mut C,
    ) -> Result<Step, Error> {
        self.rec(c)?;
        if self.job != Job::None || self.layer.aside || self.commit_pending() {
            return Err(Error::Busy);
        }
        self.kept_owner = Some(c.0);
        self.two_d.kept_composed(None);
        self.two_d.draw(frame);
        self.job = Job::Compose {
            at: self.two_d.kept_at() as u32,
        };
        Ok(self.poll(clock))
    }

    /// The composed frame landed: copied into its picture, the renderer
    /// told its back picture is stale. A frame that lands nothing (the
    /// renderer dropped it on a full FIFO: never drawn whole) ends the job
    /// at once with the picture marked not composed, as a failed copy out
    /// does: [`Step::Recovered`] (R396; waiting for a landing that never
    /// comes left every compose and commit after it refused as busy, R395's
    /// freeze on the 2D path).
    pub(crate) fn compose_landed<C: Clock>(&mut self, at: u32, clock: &mut C) -> Step {
        let done = self.two_d.landed().is_some() || self.two_d.poll();
        let Some(src) = self.two_d.landed() else {
            if !done {
                self.starts.two_d_looks = self.starts.two_d_looks.wrapping_add(1);
                return Step::Wait(clock.now_us().wrapping_add(self.two_d_wait()));
            }
            self.composed(at, false);
            self.job = Job::None;
            return Step::Recovered;
        };
        let all = [rp_draw::Rect::new(0, 0, 480, 640)];
        // Out to its picture, then the screen on show copied back over the
        // renderer's back picture: both hold the shown frame again, so no
        // frame after is redrawn whole (run, 2026-10-31: two whole
        // redraws, 758,785 px, hitched a swipe).
        let front = self.two_d.front();
        let ok = self.copy_screens(at as usize, src, &all, clock)
            && self.copy_screens(src, front, &all, clock);
        self.two_d.keep_front();
        if !ok {
            self.two_d.invalidate_all();
        }
        self.composed(at, ok);
        self.job = Job::None;
        if ok { Step::Shown } else { Step::Recovered }
    }

    /// The compose into the picture at `at` ended: whole (`ok`) or not
    /// (the kept screen then unusable, a page picture marked stale).
    fn composed(&mut self, at: u32, ok: bool) {
        if at as usize == self.two_d.kept_at() {
            self.two_d.kept_composed(Some(ok));
        }
        if let Some(p) = self.layer.pics.iter_mut().find(|p| p.live && p.at == at) {
            p.stale = !ok;
        }
    }

    /// Whether client `c`'s picture `h` holds the last frame composed into
    /// it (false after a compose that landed nothing whole: compose it
    /// again before showing it, R396).
    pub fn picture_ready(&self, c: ClientId, h: Handle) -> bool {
        self.pic(c.0, h).is_ok_and(|p| !p.stale)
    }

    /// Client `c`'s picture behind `h`.
    fn pic(&self, c: u8, h: Handle) -> Result<Pic, Error> {
        match self.layer.pics.get(usize::from(h.slot)) {
            Some(p) if p.live && p.owner == c && p.generation == h.generation => Ok(*p),
            _ => Err(Error::BadHandle),
        }
    }

    /// A picture's size and stride (bytes a line).
    pub fn picture_size(&self, c: ClientId, h: Handle) -> Result<(u16, u16, u32), Error> {
        let p = self.pic(c.0, h)?;
        Ok((p.w, p.h, p.stride()))
    }

    /// Writes `words` (two ARGB4444 pixels each, the left one low) into
    /// client `c`'s picture `h` from byte `offset` on, rows in order at its
    /// stride. Refused if they'd run past its end.
    pub fn write_picture(
        &mut self,
        c: ClientId,
        h: Handle,
        offset: u32,
        words: &[u32],
    ) -> Result<(), Error> {
        self.write_picture_by(c, h, offset, words, usize::MAX)
    }

    /// [`Self::write_picture`] by the CPU's own stores, in pieces shorter
    /// than the staged DMA takes (`rp_vram_map::staged::SEND_MIN_WORDS`),
    /// synced once: a slid list's rows (R524). On the X51v it is 6% faster
    /// than the staged DMA for 480-word rows, no more: the same 384 rows,
    /// each written twice, took 134.3 ms staged (slide-8, today-0154) and
    /// 126.0 ms this way (slide-9b, today-0155), both about 12 MB/s. (This
    /// said 109 MB/s until 2026-12-26: wrong, as the bus takes 32-41 MB/s at
    /// most, docs/hw/2700g.md "The bus timing" and ADR-0022.) Why both stay
    /// at a third of what `rp-cs3bus` measured, 33 MB/s, is not known.
    pub(crate) fn write_picture_cpu(
        &mut self,
        c: ClientId,
        h: Handle,
        offset: u32,
        words: &[u32],
    ) -> Result<(), Error> {
        self.write_picture_by(c, h, offset, words, rp_vram_map::staged::SEND_MIN_WORDS - 1)
    }

    /// The words stored `piece` at a time (one store each), synced once.
    #[inline(never)]
    fn write_picture_by(
        &mut self,
        c: ClientId,
        h: Handle,
        offset: u32,
        words: &[u32],
        piece: usize,
    ) -> Result<(), Error> {
        let p = self.pic(c.0, h)?;
        let end = u64::from(offset) + 4 * words.len() as u64;
        if !offset.is_multiple_of(4) || end > u64::from(p.stride()) * u64::from(p.h) {
            return Err(Error::BadWindow);
        }
        self.tell_memory();
        let (_, mem) = self.two_d.parts();
        let mut at = (p.at + offset) as usize;
        for chunk in words.chunks(piece) {
            mem.store(at, chunk);
            at += 4 * chunk.len();
        }
        mem.sync();
        Ok(())
    }

    /// Gives a page picture back; refused while the layer shows it or a
    /// commit is about to.
    pub fn free_picture(&mut self, c: ClientId, h: Handle) -> Result<(), Error> {
        self.rec(c)?;
        let p = self.pic(c.0, h)?;
        let uses = |s: Option<(LayerState, u8)>| {
            s.is_some_and(|(st, o)| o == c.0 && st.src == Source::Picture(h))
        };
        if uses(self.layer.shown)
            || self.layer.staged.is_some_and(|s| uses(s.layer))
            || self.layer.bands & 1 << h.slot != 0
            || self.layer.floor == Some(h.slot)
        {
            return Err(Error::Busy);
        }
        let bytes = p.stride() * u32::from(p.h);
        let freed = self.pool.free(p.at, bytes);
        debug_assert!(freed, "page picture not in the pool");
        let owner = usize::from(c.0);
        self.clients[owner].used = self.clients[owner].used.saturating_sub(bytes);
        let r = &mut self.layer.pics[usize::from(h.slot)];
        r.live = false;
        r.generation = r.generation.wrapping_add(1);
        Ok(())
    }

    /// Client `c`'s pictures given back (closing it); `Busy` if the layer
    /// shows one of them.
    pub(crate) fn free_pictures(&mut self, c: ClientId) -> Result<(), Error> {
        for k in 0..PICTURES {
            let p = self.layer.pics[k];
            if p.live && p.owner == c.0 {
                self.free_picture(
                    c,
                    Handle {
                        slot: k as u16,
                        generation: p.generation,
                    },
                )?;
            }
        }
        Ok(())
    }

    /// The source's place, stride, format and blend, or why not.
    fn source(
        &mut self,
        owner: u8,
        src: Source,
    ) -> Result<(u32, u32, u16, u16, VideoFormat, Blend), Error> {
        match src {
            Source::Picture(h) => {
                let p = self.pic(owner, h)?;
                let (fmt, blend) = if p.rgb565 {
                    (VideoFormat::Rgb565, Blend::Opaque)
                } else if p.argb8888 {
                    (VideoFormat::Argb8888, Blend::PixelAlpha)
                } else {
                    (VideoFormat::Argb4444, Blend::PixelAlpha)
                };
                Ok((p.at, p.stride(), p.w, p.h, fmt, blend))
            }
            Source::Aside => {
                let at = match self.two_d.landed() {
                    Some(at) if self.layer.aside => at as u32,
                    _ => return Err(Error::BadWindow),
                };
                Ok((
                    at,
                    SCREEN_STRIDE,
                    480,
                    640,
                    VideoFormat::Rgb565,
                    Blend::Opaque,
                ))
            }
        }
    }

    /// The layer's nine registers for `st` (client `owner`'s), or why the
    /// window can't be shown: odd or empty sizes, off the screen, outside
    /// its picture, or a start off the 16-byte grid.
    fn registers(&mut self, owner: u8, st: LayerState) -> Result<[(usize, u32); 9], Error> {
        let (base, stride, pw, ph, fmt, blend) = self.source(owner, st.src)?;
        let w = st.win;
        // Bytes a pixel of the source (32-bit pages: 4).
        let bpp = if matches!(fmt, VideoFormat::Argb8888) {
            4
        } else {
            2
        };
        let fits = (2..=480).contains(&w.w)
            && (2..=640).contains(&w.h)
            && w.w.is_multiple_of(2)
            && w.h.is_multiple_of(2)
            && u32::from(w.x) + u32::from(w.w) <= 480
            && u32::from(w.y) + u32::from(w.h) <= 640
            && u32::from(w.col) + u32::from(w.w) <= u32::from(pw)
            && u32::from(w.row) + u32::from(w.h) <= u32::from(ph)
            && (u32::from(w.col) * bpp).is_multiple_of(16);
        if !fits {
            return Err(Error::BadWindow);
        }
        // The look's gamma as the screen has it (the picture,
        // display-calibration.md): the video plane's own bit follows the
        // graphics plane's, so a page on the layer and the screen under it
        // go through the same curve.
        let gamma = self
            .two_d
            .parts()
            .0
            .regs
            .read32(rp_drv_mbx_display::reg::GSCTRL)
            >> 26
            & 1
            != 0;
        let mut v = VideoPlane::new(fmt, w.w, w.h, 0);
        v.offset = (base + u32::from(w.row) * stride + bpp * u32::from(w.col)) as usize;
        v.stride = stride as usize;
        let scale = Scale {
            x: w.x,
            y: w.y,
            ..Scale::NONE
        };
        Ok(v.registers_scaled(
            Layer {
                slot: Slot::Middle,
                blend,
            },
            gamma,
            scale,
        ))
    }

    /// Whether a scene is open or about to be: the layer can't show then.
    fn scene_open(&self) -> bool {
        self.open().is_some()
    }

    /// Starts a commit: the 2D `frame` drawn (into the picture not on
    /// screen), then, in the next plane window once it's done, shown (or
    /// kept aside, shown only through the layer, if `aside`) together with
    /// the layer set to `layer` (`None`: off). A hand-off between the
    /// composed screen and screen + layer in one refresh. [`Self::poll`]
    /// drives it.
    pub fn frame_commit<C: Clock>(
        &mut self,
        c: ClientId,
        frame: &Frame,
        layer: Option<LayerState>,
        aside: bool,
        clock: &mut C,
    ) -> Result<Step, Error> {
        self.slide_taken(c);
        self.commit_frame(c, frame, layer, aside, false, clock)
    }

    /// [`Self::frame_commit`]; `slide`: the backdrop behind a slid list's
    /// rows painted into the same 2D part, after the frame ([`Self::slide_paint`]).
    pub(crate) fn commit_frame<C: Clock>(
        &mut self,
        c: ClientId,
        frame: &Frame,
        layer: Option<LayerState>,
        aside: bool,
        slide: bool,
        clock: &mut C,
    ) -> Result<Step, Error> {
        // A start from the kept screen is this call's whether it draws or
        // not (`Graphics::seed_next_frame`).
        let seed = core::mem::take(&mut self.seed);
        self.rec(c)?;
        if self.job != Job::None || self.layer.aside || self.layer.staged.is_some_and(|s| s.flip) {
            return Err(Error::Busy);
        }
        // A commit draws into the picture not on screen: a fade's old one.
        if !self.planes_clear(clock) {
            self.seed = seed;
            return Err(Error::Busy);
        }
        self.fade_frame(false);
        // The compose's scene is only a speed-up: a layer takes the 3D
        // core from it, as a client's own scene and a one-off render do
        // (os-0037-paging-4 on the X51v, 2026-12-15: Weather's page,
        // composed once its see-through dim was taken, held the core
        // through the Reveal; every commit refused, the screen still).
        if layer.is_some() {
            self.compose_yield();
        }
        if layer.is_some() && self.plane_lent {
            return Err(Error::Busy);
        }
        if layer.is_some() && self.scene_open() {
            return Err(Error::LayerAnd3d);
        }
        // An aside source shows the frame this commit draws: checked once
        // it has landed. Any other is checked now.
        let mut regs = None;
        if let Some(st) = layer
            && !(aside && st.src == Source::Aside)
        {
            regs = Some(self.registers(c.0, st)?);
        }
        if aside && self.copies.band().is_none() {
            // As `frame`: a copy's time known first (it copies between the
            // screens, so before anything is held aside).
            self.time_copy(clock);
        }
        self.layer.staged = Some(Staged {
            layer: layer.map(|st| (st, c.0)),
            flip: false,
            regs,
            screen_at: None,
            held: false,
        });
        // Nothing to draw: the layer alone (Reveal's start), no 2D work (a
        // renderer told to redraw whole would redraw and flip the screen).
        // A start from the kept screen draws (its copy) even with nothing
        // changed since it was kept.
        if frame.dirty().is_empty() && !aside && !seed && !slide {
            return Ok(self.poll(clock));
        }
        // Unusable since it was asked for: drawn whole (the frame's damage
        // assumed the kept screen under it).
        if seed && !self.two_d.seed() {
            self.two_d.invalidate_all();
        }
        let ticks = self.row_ticks();
        let t0 = ticks();
        self.two_d.draw(frame);
        let t1 = ticks();
        if slide {
            self.slide_paint();
        }
        if self.two_d.landed().is_some() || !self.two_d.poll() {
            self.job = Job::Commit { aside };
        }
        let t2 = ticks();
        let step = self.poll(clock);
        // R524: the slide's commit timed by part (the run log's line)
        if slide && let Some(t) = self.three_d.as_deref_mut() {
            let l = &self.two_d.last;
            let add = [
                l.rects,
                l.blits,
                l.px_copy,
                l.px_blend,
                l.px_text,
                l.px_convert,
                l.waits,
            ];
            for (s, a) in t.slide.two_d.iter_mut().zip(add) {
                *s = s.wrapping_add(a);
            }
            t.slide.took[4] = t.slide.took[4].wrapping_add(t1.wrapping_sub(t0));
            t.slide.took[5] = t.slide.took[5].wrapping_add(ticks().wrapping_sub(t2));
        }
        Ok(step)
    }

    /// The 2D part of a commit landed: kept aside, or flipped with the
    /// layer. `None` while the engine works.
    ///
    /// A 2D part that lands nothing (dropped on a full FIFO) ends the job
    /// too, `Some(false)` (R396), and the client is told
    /// [`Step::Recovered`] so the next frame, drawn whole (the renderer's
    /// own rule after a drop), comes. The commit is held for that frame and
    /// flipped with it (audit E6: never the new layer over the screen's
    /// previous frame, ADR-0030 rule 3); a commit made meanwhile replaces
    /// it. An aside commit's layer goes ahead instead: its source has
    /// nothing to show, so the layer goes off (`apply_commit`'s rule) over
    /// a screen that never changed.
    pub(crate) fn commit_landed(&mut self, aside: bool) -> Option<bool> {
        if self.two_d.landed().is_none() {
            let done = self.two_d.poll();
            if self.two_d.landed().is_none() {
                if !done {
                    return None;
                }
                self.job = Job::None;
                if !aside && let Some(s) = self.layer.staged.as_mut() {
                    s.held = true;
                }
                return Some(false);
            }
        }
        self.job = Job::None;
        if aside {
            self.layer.aside = true;
            // The aside source now exists: its registers worked out.
            if let Some(mut s) = self.layer.staged
                && let Some((st, owner)) = s.layer
            {
                s.regs = self.registers(owner, st).ok();
                self.layer.staged = Some(s);
            }
        } else if let Some(s) = self.layer.staged.as_mut() {
            s.flip = true;
        }
        Some(true)
    }

    /// The frame held aside shown on the graphics plane, and the layer set
    /// to `layer` (`None`: off), in one commit: the end of Reveal (the same
    /// pixels both sides).
    pub fn show_aside(&mut self, c: ClientId, layer: Option<LayerState>) -> Result<(), Error> {
        self.slide_taken(c);
        self.rec(c)?;
        if !self.layer.aside || self.job != Job::None {
            return Err(Error::Busy);
        }
        let mut regs = None;
        if let Some(st) = layer {
            if st.src == Source::Aside {
                return Err(Error::BadWindow);
            }
            regs = Some(self.registers(c.0, st)?);
        }
        self.layer.staged = Some(Staged {
            layer: layer.map(|st| (st, c.0)),
            flip: true,
            regs,
            screen_at: None,
            held: false,
        });
        Ok(())
    }

    /// Moves the layer's window (its source kept) at the next blanking: a
    /// drag, a fling, an entrance. A window already staged is replaced.
    pub fn move_layer(&mut self, c: ClientId, win: Window) -> Result<(), Error> {
        self.rec(c)?;
        let staged = self.layer.staged;
        let (cur, owner) = match staged.map(|s| s.layer) {
            Some(l) => l,
            None => self.layer.shown,
        }
        .ok_or(Error::BadWindow)?;
        if owner != c.0 {
            return Err(Error::BadHandle);
        }
        let st = LayerState { src: cur.src, win };
        // An aside source waiting for its frame to land is checked then.
        let mut regs = None;
        if !(st.src == Source::Aside && !self.layer.aside) {
            regs = Some(self.registers(owner, st)?);
        }
        self.layer.staged = Some(Staged {
            layer: Some((st, owner)),
            flip: staged.is_some_and(|s| s.flip),
            regs,
            screen_at: staged.and_then(|s| s.screen_at),
            held: staged.is_some_and(|s| s.held),
        });
        Ok(())
    }

    /// At the next blanking, the screen plane shows client `c`'s RGB565
    /// picture `h` (an app's screen composed ahead) and the layer is set to
    /// `layer`, in one commit: Reveal's end with nothing drawn. The 2D
    /// renderer's own screens come back with the next [`Self::frame_commit`]
    /// (its flip), which the caller makes next.
    pub fn commit_screen(
        &mut self,
        c: ClientId,
        h: Handle,
        layer: Option<LayerState>,
    ) -> Result<(), Error> {
        self.slide_taken(c);
        self.rec(c)?;
        let p = self.pic(c.0, h)?;
        if !p.rgb565 || self.job != Job::None || self.layer.aside {
            return Err(Error::Busy);
        }
        let regs = match layer {
            Some(st) => Some(self.registers(c.0, st)?),
            None => None,
        };
        self.layer.staged = Some(Staged {
            layer: layer.map(|st| (st, c.0)),
            flip: false,
            regs,
            screen_at: Some(p.at),
            held: false,
        });
        Ok(())
    }

    /// Lets client `c` read back the whole screen with [`Self::shown_at`]
    /// (`None`: nobody). For the service's owner only, never a client's to
    /// ask for itself (audit C99): in one process the program that made
    /// the service (the test image's look check); hosted (ADR-0030 G4),
    /// the compositor's own process or the test harness, never a request
    /// over IPC.
    pub fn grant_readback(&mut self, c: Option<ClientId>) {
        self.readback = c;
    }

    /// What the panel shows at (`x`, `y`) now, as 0xRRGGBB, read back from
    /// the display's registers and memory ([`layers::shown_at`]): the
    /// unattended look check's eyes (R185, sheet
    /// `docs/research/sheets/r185-look-check-unattended.md`). A few
    /// uncached reads; nothing written. Only what client `c` may see
    /// (audit C99): the whole screen if it holds the grant
    /// ([`Self::grant_readback`]); else only its own layer's pixel inside
    /// its own window (its own picture, not what lies under it); else
    /// `None`. One client never reads another's pixels.
    pub fn shown_at(&mut self, c: ClientId, x: u16, y: u16) -> Option<u32> {
        if self.readback == Some(c) {
            return self.shown_parts_at(c, x, y).map(|s| s.out);
        }
        let (st, owner) = self.layer.shown?;
        let w = st.win;
        let inside = x >= w.x && y >= w.y && x < w.x + w.w && y < w.y + w.h;
        if owner != c.0 || !inside {
            return None;
        }
        self.read_parts(x, y)?.over.map(|(rgb, _)| rgb)
    }

    /// As [`Self::shown_at`] with each plane's part
    /// ([`layers::shown_parts_at`]): the whole screen's, so for the
    /// client holding the grant alone (`None` for any other).
    pub fn shown_parts_at(&mut self, c: ClientId, x: u16, y: u16) -> Option<layers::Shown> {
        if self.readback != Some(c) {
            return None;
        }
        self.read_parts(x, y)
    }

    /// The panel's pixel and its planes' parts, unchecked.
    fn read_parts(&mut self, x: u16, y: u16) -> Option<layers::Shown> {
        let (e, mem) = self.two_d.parts();
        let mem = &*mem;
        layers::shown_parts_at(
            &mut e.regs,
            |at| mem.load(at),
            rp_vram_map::SIZE as usize,
            x,
            y,
        )
    }

    /// The layer on screen (`None`: off).
    #[must_use]
    pub fn layer(&self) -> Option<LayerState> {
        self.layer.shown.map(|(st, _)| st)
    }

    /// The layer's owner, while it shows.
    pub(crate) fn layer_owner(&self) -> Option<u8> {
        self.layer.shown.map(|(_, o)| o)
    }

    /// Whether a commit waits for the blanking (the caller wakes for it:
    /// [`Self::poll`] says when).
    #[must_use]
    pub fn commit_pending(&self) -> bool {
        self.layer.staged.is_some_and(|s| !s.held) || matches!(self.job, Job::Commit { .. })
    }

    /// Whether a layer is due: a commit pending, or one held for the next
    /// 2D frame after a drop (E6); or the plane is a film's. A 3D scene waits for either.
    pub(crate) fn layer_due(&self) -> bool {
        self.layer.staged.is_some() || self.plane_wanted || matches!(self.job, Job::Commit { .. })
    }

    /// The commit held by a drop (E6) released to the next 2D frame, which
    /// becomes its 2D part, flipped with its layer. Whether there was one.
    pub(crate) fn take_held(&mut self) -> bool {
        match self.layer.staged.as_mut() {
            Some(s) if s.held => {
                s.held = false;
                true
            }
            _ => false,
        }
    }

    /// Whether a 2D frame is held aside.
    #[must_use]
    pub const fn aside_held(&self) -> bool {
        self.layer.aside
    }

    /// The commits so far.
    #[must_use]
    pub const fn commits(&self) -> Commits {
        self.commits
    }

    /// Drives the frame in flight and the staged commit.
    // Control code, generic (compiled at the image crate's level):
    // held to size as the crate's profile means (R427's class).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn poll<C: Clock>(&mut self, clock: &mut C) -> Step {
        let s = self.poll_inner(clock);
        // K9: when it next wants polling, for rows drawn ahead meanwhile
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose.wake = match s {
                Step::Wait(w) => Some(w),
                _ => None,
            };
        }
        s
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn poll_inner<C: Clock>(&mut self, clock: &mut C) -> Step {
        self.tell_memory();
        let job = self.poll_job(clock);
        if self.layer.staged.is_none_or(|s| s.held) || matches!(self.job, Job::Commit { .. }) {
            return job;
        }
        let commit = self.poll_commit(clock);
        match (job, commit) {
            (Step::Wait(a), Step::Wait(b)) => {
                // The sooner, on the clock's wrapping count.
                let now = clock.now_us();
                if a.wrapping_sub(now) <= b.wrapping_sub(now) {
                    Step::Wait(a)
                } else {
                    Step::Wait(b)
                }
            }
            (Step::Wait(t), Step::Shown) | (Step::Shown, Step::Wait(t)) => Step::Wait(t),
            (Step::Idle, c) => c,
            (j, _) => j,
        }
    }

    /// No layer on screen and none staged.
    pub(crate) fn no_layer(&self) -> bool {
        self.layer.shown.is_none() && self.layer.staged.is_none() && !self.plane_lent
    }

    /// The staged commit written once the scan is on its lines (the CPU
    /// waiting at most `FLIP_LEAD_US` for them), else a wait until it
    /// nearly is. Part of it missing its lines waits for the next refresh's,
    /// never written late. A clock with no measured scan writes at once.
    fn poll_commit<C: Clock>(&mut self, clock: &mut C) -> Step {
        // A flip still posted would land over the commit's own.
        if self.two_d.flip_posted() {
            return Step::Wait(self.when_line(super::POSTED_BY, clock));
        }
        let scan = self.scan().is_some();
        let want = self.wanted();
        if self.place_due(want.as_ref()) {
            if scan && let Some(wait) = self.reach_line(PLACE.0, PLACE.1, clock) {
                return wait;
            }
            self.write_place(want.as_ref());
            if scan && !rp_drv_mbx_display::PLACE_LINES.contains(&self.scan_line()) {
                // Not taken this refresh: the rest is the next one's too.
                self.commits.late += 1;
                while rp_drv_mbx_display::flip_line(self.scan_line()) {
                    clock.delay_us(5);
                }
            }
        }
        let (from, to) = super::FLIP_LINES;
        if scan && let Some(wait) = self.reach_line(from, to, clock) {
            return wait;
        }
        self.apply_commit(want);
        Step::Shown
    }

    /// The staged commit's layer: its registers, worked out when staged;
    /// only an aside source not yet landed then is worked out here (never
    /// shown half-checked: off if it can't be).
    fn wanted(&mut self) -> Option<Wanted> {
        let s = self.layer.staged?;
        let (st, owner) = s.layer?;
        match s.regs {
            Some(r) => Some((r, st, owner)),
            None => self.registers(owner, st).ok().map(|r| (r, st, owner)),
        }
    }

    /// Whether register `off` belongs to a commit's first part: the place,
    /// and all but the stream's own of a layer still off (unseen).
    fn early(&self, off: usize) -> bool {
        off == layers::reg::VSADR || (self.layer.shown.is_none() && off != layers::reg::VSCADR)
    }

    /// Whether the commit has a first part still to write.
    fn place_due(&self, want: Option<&Wanted>) -> bool {
        want.is_some_and(|(r, ..)| {
            r.iter()
                .zip(&self.layer.regs.0)
                .any(|(&(off, v), &is)| v != is && self.early(off))
        })
    }

    /// Writes the commit's first part.
    fn write_place(&mut self, want: Option<&Wanted>) {
        let Some((r, ..)) = want else { return };
        if self.layer.shown.is_none() {
            let regs = &mut self.two_d.parts().0.regs;
            regs.modify(layers::reg::VOVRCLK, Field::bit(0), 1);
        }
        for (k, &(off, v)) in r.iter().enumerate() {
            if v != self.layer.regs.0[k] && self.early(off) {
                self.two_d.parts().0.regs.write32(off, v);
                self.layer.regs.0[k] = v;
            }
        }
    }

    /// Writes the rest of the staged commit: the layer's changed registers
    /// in the driver's order (the stream bit last), then the held frame
    /// flipped.
    fn apply_commit(&mut self, want: Option<Wanted>) {
        let Some(s) = self.layer.staged.take() else {
            return;
        };
        let mut n = u32::from(s.flip);
        let regs = &mut self.two_d.parts().0.regs;
        match want {
            Some((r, st, owner)) => {
                for (k, &(off, v)) in r.iter().enumerate() {
                    if self.layer.regs.0[k] != v {
                        regs.write32(off, v);
                        self.layer.regs.0[k] = v;
                        n += 1;
                    }
                }
                self.layer.shown = Some((st, owner));
            }
            None => {
                // (or set up and never switched on)
                if self.layer.regs.0 != Regs::default().0 {
                    rp_drv_mbx_display::video_hide(regs);
                    n += 1;
                }
                self.layer.shown = None;
                self.layer.regs = Regs::default();
            }
        }
        if s.flip {
            self.two_d.flip();
            self.layer.aside = false;
        }
        if let Some(at) = s.screen_at {
            let regs = &mut self.two_d.parts().0.regs;
            let g = regs.read32(rp_drv_mbx_display::reg::GSCADR);
            regs.write32(
                rp_drv_mbx_display::reg::GSCADR,
                (g & !0x007F_FFFF) | (at / 16),
            );
        }
        let line = self.scan_line();
        self.commits.done += 1;
        self.commits.late +=
            u32::from(self.scan().is_some() && !rp_drv_mbx_display::flip_line(line));
        self.commits.last_line = Some(line);
        self.commits.last_regs = n;
    }
}

/// A layer to show: its registers, what it shows, whose it is.
type Wanted = ([(usize, u32); 9], LayerState, u8);

#[cfg(test)]
pub(crate) const fn window_line(line: u32) -> bool {
    rp_drv_mbx_display::flip_line(line)
}

impl<R: RegisterBus, M: LocalMem> Graphics<'_, R, M> {
    /// A picture's place in 2700G memory (tests, and the slid rows' twins).
    pub(crate) fn picture_at(&self, c: ClientId, h: Handle) -> Result<u32, Error> {
        self.pic(c.0, h).map(|p| p.at)
    }
}
