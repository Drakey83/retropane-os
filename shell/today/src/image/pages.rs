//! The pages and the ring (out of main.rs, R787a): the carousel's ring of
//! cards and its faces, the backdrop, the pages' pictures made whole or a
//! band a pass (R779 M3a), the hourly strip patched, and a refresh's
//! watch.

#[allow(clippy::wildcard_imports)]
use super::*;

/// Page `tab`'s draw list's key, band by band (nothing drawn).
pub(super) fn page_key(shell: &mut Shell, f: &mut Frame, tab: u8) -> u32 {
    let rows = rp_shell::picture_rows(tab);
    let mut key = rp_today::KEY_START;
    let mut top = 0;
    while top < rows {
        let n = rp_today::PAGE_BAND.min(rows - top);
        shell.page_band(tab, f, top, n);
        key = rp_today::frame_key(f, key);
        top += n;
    }
    key
}

/// A half picture's rows held: 288 (the halved render of 576 rows: 36
/// tiles; the ring reads its first 282).
pub(super) const FACE_ROWS: u16 = 288;
/// The band a face is halved from, held for the ring's life: 288 rows
/// (18 tiles) at the 512 stride, half the window's; a face is made in
/// two bands. Held, so a face never waits on the pool for a large free
/// block (the owner's run, 2026-12-05: "no room for the page" from the
/// 21st face on); half height, so holding it costs 288 KiB, not 576.
pub(super) const BAND_ROWS: u16 = 288;
/// The carousel's 2700G memory: eight faces, the band, the glow and the
/// focus glow, eight plain cards.
pub(super) const RING_QUOTA: u32 =
    8 * 512 * FACE_ROWS as u32 + 1024 * BAND_ROWS as u32 + 2 * 64 * 64 * 2 + 8 * 128 + 4096;
/// The 3D area: whole 16-row tiles from the window's top (560 of its
/// 564 rows; the shell draws the stage under it).
pub(super) const RING_AREA: (u16, u16, u16, u16) = (0, rp_ring::TOP as u16, 480, 560);

/// The ring's pages drawn behind Today for their faces (R504, the
/// owner's run os-0007: cards "just loading as colored cards until they
/// are selected the first time, this is not acceptable"). Each card
/// with no face, while Today is up and still: the pages program entered
/// on that page and held behind Today (`Shell::hold_behind`), its card
/// questions answered as an open program's are, then, once they stop,
/// its page composed whole into the kept picture and the card's face
/// halved from it; the program let go. One step a pass.
#[derive(Default)]
pub(super) struct Warm {
    /// The card held behind Today (1 ..= 7) and since when (ms).
    pub(super) card: Option<(usize, u64)>,
    /// Passes with the card free and nothing asked, since the last ask.
    pub(super) quiet: u8,
    /// Cards that failed in this memory epoch (a bit each): not tried
    /// again every pass.
    pub(super) failed: u8,
    pub(super) epoch: u32,
    /// Since when Today has been up and still (ms).
    pub(super) still_since: u64,
}

/// A page held this long is drawn as it is (its questions unanswered:
/// a card slow or gone), never held for ever.
pub(super) const WARM_CAP_MS: u64 = 4000;

/// The card's answers kept in RAM (R541, `rp_today::askcache`): a
/// page's icon pack (~110 KB), its folders' lists and its pictures,
/// and Settings' eleven wallpaper tiles (364 KB, 2026-12-08: at 512 KB
/// the pages' packs pushed them out, so every visit read them again).
pub(super) const ASK_CACHE: usize = 1024 * 1024;

/// The window's backdrop painted straight into the renderer's picture
/// `h` (and, when `lit`, the same rows lit by the glass streaks into its
/// second screen, `rp_draw::frost::light_packed`), a row a write (no
/// 600 KB in RAM, and under the stack rule's 4 KiB: two rows a write
/// held 7 KB in this frame), with the engine idle; the renderer pointed
/// at them. Whether every write landed.
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub(super) fn paint_backdrop(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    gclock: &mut TickClock,
    pc: ClientId,
    (h, lit): (Handle, bool),
    backdrop: rp_app::aurora::Backdrop,
) -> bool {
    while matches!(gfx.poll(gclock), Step::Wait(_)) {}
    let mut row_px = [0u32; rp_app::aurora::W / 2];
    let mut ok = true;
    let second = (rp_app::aurora::W * rp_app::aurora::H * 2) as u32;
    rp_app::aurora::rows(backdrop, |y, row| {
        for (w, p) in row_px.iter_mut().zip(row.chunks_exact(2)) {
            *w = u32::from(p[0]) | u32::from(p[1]) << 16;
        }
        let off = (y * rp_app::aurora::W * 2) as u32;
        ok &= gfx.write_picture(pc, h, off, &row_px).is_ok();
        if lit {
            rp_draw::frost::light_packed(
                y,
                &mut row_px,
                rp_draw::frost::Streaks::of(backdrop.light).at_strength(backdrop.streaks),
            );
            ok &= gfx.write_picture(pc, h, second + off, &row_px).is_ok();
        }
    });
    ok &= gfx.floor_picture(pc, Some(h)).is_ok();
    ok
}

/// The carousel drawn by the 3D core (SPB-3d, SPB-3e): its client, the
/// cards' faces (half pictures, kept as each page is left), the plain
/// cards for pages never shown, the floor's glow, the scene's state.
pub(super) struct Ring {
    pub(super) c: ClientId,
    /// The band faces are halved from ([`BAND_ROWS`]).
    pub(super) band: Option<Handle>,
    /// The service's memory epoch its textures were made in: a game's
    /// return moves it, and everything here is made again.
    pub(super) epoch: u32,
    pub(super) faces: [Option<Handle>; rp_ring::PAGES],
    pub(super) plain: [Option<Handle>; rp_ring::PAGES],
    pub(super) glow: Option<Handle>,
    /// White, tinted the stage over a far page: the light look's depth
    /// fade (`rp_ring::scene_in`).
    pub(super) wash: Option<Handle>,
    /// The look its glow, focus glow and faces were made in (ui.md:
    /// both looks designed together, R511): a switch makes them again.
    pub(super) light: bool,
    /// The glass the faces were drawn with: the look's shade, the
    /// transparency and the streaks (R560). A change leaves every face
    /// to be drawn again behind Today ([`Ring::set_glass`]).
    pub(super) glass: [u8; 3],
    /// What the faces show of the radios ([`Shell::air_key`]) when
    /// they were taken.
    pub(super) air: u32,
    /// The focus glow round the card in focus (`rp_ring::halo`).
    pub(super) halo: Option<Handle>,
    /// Faces kept on the card (R504, `rp_today::facecard`): the next
    /// card to bring back (`None`: all brought back), the face coming
    /// in (its card, its next piece, its picture), the faces brought
    /// back and not yet drawn again this start (a bit a card), the faces
    /// taken and not yet written, the face going out (its card, its
    /// next piece).
    pub(super) load_from: Option<usize>,
    pub(super) loading: Option<(usize, usize, Handle)>,
    pub(super) stale: u8,
    pub(super) dirty: u8,
    pub(super) saving: Option<(usize, usize)>,
    pub(super) open: bool,
    /// The scene refused this opening: logged once, the 2D stage
    /// shown until the carousel closes (never tried every pass).
    pub(super) refused: bool,
    pub(super) drawn: Option<rp_shell::carousel::View>,
    /// The ring page on screen as last seen (its face taken as it goes).
    pub(super) shown: Option<u8>,
    /// A page was left for the ring (its orb) and Today not drawn since:
    /// the screen shown is that page's, so the opening keeps Today's
    /// face as it was.
    pub(super) left_page: bool,
    /// Its frames since it opened (R502, CR5 on the OS): how many, the
    /// time between them summed and the longest (ticks), the last's.
    pub(super) frames: u32,
    pub(super) gaps: u32,
    pub(super) worst: u32,
    pub(super) last: Option<u32>,
    /// What changed since the screen recorder last looked (R576).
    pub(super) notes: RingNotes,
    /// The cards whose face the recorder still reads out (a bit a
    /// card): taking a new face then puts it in a new picture and
    /// keeps the old in [`Self::retired`] until read.
    pub(super) rec_owed: u8,
    /// Faces replaced or dropped while the recorder still read them.
    pub(super) retired: [Option<Handle>; rp_ring::PAGES],
    /// How the service had started its 3D frames when it opened
    /// (`Starts`: behind the scan, into screen 1, held), so its close
    /// says how its own started (R571).
    pub(super) started: (u32, u32, u32),
    /// [`rp_graphics::Starts::outran`] as the ring opened.
    pub(super) outran: u32,
}

/// The carousel's changes the screen recorder records (R576): every
/// face dropped, the faces freed, taken from the shown screen, taken
/// from a kept one, brought back from the card (a bit a card each),
/// the ring last set (its view, look, focus glow drawn).
#[derive(Clone, Copy, Default)]
pub(super) struct RingNotes {
    pub(super) dropped: bool,
    pub(super) gone: u8,
    pub(super) shown: u8,
    pub(super) kept: u8,
    pub(super) held: u8,
    pub(super) frame: Option<(rp_shell::carousel::View, bool, bool)>,
}

impl RingNotes {
    /// Card `k`'s face changed to `how` (one of the bit sets).
    pub(super) fn face(&mut self, k: usize, how: fn(&mut Self) -> &mut u8) {
        let b = 1u8 << k;
        for m in [
            &mut self.gone,
            &mut self.shown,
            &mut self.kept,
            &mut self.held,
        ] {
            *m &= !b;
        }
        *how(self) |= b;
    }
}

impl Ring {
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn new(gfx: &mut Graphics<'static, Mmio, Vram>) -> Option<Self> {
        let c = gfx.client(RING_QUOTA)?;
        // The band first, while the pool is whole.
        let band = gfx
            .picture_texture(c, rp_ring::CODE, rp_ring::TALLER, BAND_ROWS)
            .ok();
        let mut r = Self {
            c,
            band,
            epoch: gfx.memory_epoch(),
            faces: [None; rp_ring::PAGES],
            plain: [None; rp_ring::PAGES],
            glow: None,
            halo: None,
            wash: None,
            light: false,
            glass: [0; 3],
            air: 0,
            load_from: None,
            loading: None,
            stale: 0,
            dirty: 0,
            saving: None,
            open: false,
            refused: false,
            drawn: None,
            shown: None,
            left_page: false,
            frames: 0,
            gaps: 0,
            worst: 0,
            last: None,
            notes: RingNotes::default(),
            rec_owed: 0,
            retired: [None; rp_ring::PAGES],
            started: (0, 0, 0),
            outran: 0,
        };
        r.make(gfx);
        Some(r)
    }

    /// The glow, the focus glow and the plain cards made (again: what
    /// was there before freed first); the faces dropped, each made
    /// again as its page is next shown.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn make(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>) {
        let c = self.c;
        if let Some((_, _, h)) = self.loading.take() {
            let _ = gfx.free(c, h);
        }
        // The faces brought back from the card (in the look now), then
        // drawn again behind Today; any half written is not kept.
        (self.load_from, self.stale, self.dirty, self.saving) = (Some(0), 0, 0, None);
        // A face the recorder still reads out is kept until read.
        for k in 0..rp_ring::PAGES {
            if self.rec_owed & 1 << k != 0 && self.retired[k].is_none() {
                self.retired[k] = self.faces[k].take();
            }
        }
        self.notes = RingNotes {
            dropped: true,
            ..RingNotes::default()
        };
        for h in self.faces.iter_mut().chain(self.plain.iter_mut()).chain([
            &mut self.glow,
            &mut self.halo,
            &mut self.wash,
        ]) {
            if let Some(h) = h.take() {
                let _ = gfx.free(c, h);
            }
        }
        self.epoch = gfx.memory_epoch();
        // Each texel made as it is written (the stack rule: the two
        // 64 x 64 pictures were 16 KB of this frame).
        type Texel = fn(u32, u32) -> u16;
        let (glow, halo): (Texel, Texel) = if self.light {
            (rp_ring::glow_over_light_stage, rp_ring::halo_light_texel)
        } else {
            (rp_ring::glow_over_stage, rp_ring::halo_texel)
        };
        let glow = gfx
            .upload_texture_from(
                c,
                rp_ring::GLOW_CODE,
                rp_mbx3d_render::format::RGB565,
                &glow,
            )
            .ok();
        let halo = gfx
            .upload_texture_from(
                c,
                rp_ring::HALO_CODE,
                rp_mbx3d_render::format::ARGB4444,
                &halo,
            )
            .ok();
        for (i, p) in self.plain.iter_mut().enumerate() {
            *p = gfx
                .upload_texture(
                    c,
                    0,
                    rp_mbx3d_render::format::RGB565,
                    &[rp_ring::PAGE_COLOURS[i]; 64],
                )
                .ok();
        }
        self.wash = gfx
            .upload_texture(c, 0, rp_mbx3d_render::format::RGB565, &[0xFFFF; 64])
            .ok();
        (self.glow, self.halo) = (glow, halo);
        self.drawn = None;
    }

    /// The ring in the shell's look: its glow, focus glow and stage
    /// made for it, the faces (pictures of the other look's screens)
    /// dropped to be drawn again (behind Today, [`Warm`]).
    pub(super) fn set_look(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>, light: bool) {
        if self.light != light && !self.open {
            self.light = light;
            self.make(gfx);
            let _ = writeln!(
                RunLog,
                "carousel: made for the {} look, the faces to be drawn again",
                if light { "light" } else { "dark" }
            );
        }
    }

    /// The faces kept up with the glass sliders (R560). Run os-0011
    /// (the owner, 2026-12-06: "the glass panes on the today screen
    /// still arent universally changing"): 52 glass changes in the
    /// log, and the faces dropped only at a look switch, so every
    /// card but the System page kept the glass it was taken with.
    /// Rule 0: Windows 7's Flip 3D took its thumbnails live, a window
    /// a frame (a compositor the 2700G can't afford eight times over);
    /// ours marks the faces stale, the old one shown until its page,
    /// held behind Today, is taken again (`Warm`, one a pass while
    /// still): never a plain card flashing in, no frame spent on it.
    pub(super) fn set_glass(&mut self, s: &rp_app::system::System) {
        let g = [s.tints[usize::from(self.light)], s.glass, s.streaks];
        if self.glass != g {
            self.glass = g;
            let held = (0..rp_ring::PAGES)
                .filter(|&k| self.faces[k].is_some())
                .fold(0u8, |m, k| m | 1 << k);
            if held != 0 {
                self.stale |= held;
                let _ = writeln!(
                    RunLog,
                    "carousel: the glass changed (shade {} transparency {} streaks {}): the faces to be taken again",
                    g[0], g[1], g[2]
                );
            }
        }
    }

    /// The faces kept up with the radios: a headset or a controller
    /// connected or gone, a radio switched, and the faces showing them
    /// (the Games and Music pages' Sound rows) are taken again, as
    /// [`Self::set_glass`] does for the glass.
    pub(super) fn set_air(&mut self, key: u32) {
        if self.air != key {
            self.air = key;
            let held = (0..rp_ring::PAGES)
                .filter(|&k| self.faces[k].is_some())
                .fold(0u8, |m, k| m | 1 << k);
            if held != 0 {
                self.stale |= held;
                let _ = writeln!(
                    RunLog,
                    "carousel: the radios changed: the faces to be taken again"
                );
            }
        }
    }

    /// Made again if a game had the 2700G since they were made.
    pub(super) fn check_memory(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>) {
        if self.epoch != gfx.memory_epoch() {
            self.make(gfx);
            let _ = writeln!(
                RunLog,
                "carousel: the 2700G came back from a game: its glow and cards made again, the faces to be taken again"
            );
        }
    }

    /// Card `card`'s face made from the screen shown now (`Shot::Shown`)
    /// or the kept one: its window's rows copied into a page picture,
    /// halved by the 3D core into the card's face, the page picture
    /// given back. Logged; `false` if anything refused.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn take_face(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        card: usize,
        from: rp_graphics::Shot,
        clock: &mut impl Clock,
    ) -> bool {
        let t0 = rt::ticks();
        // The face the recorder still reads out kept (retired) and the
        // new one put in a picture of its own; drawn over if no room.
        if self.rec_owed & 1 << card != 0
            && self.retired[card].is_none()
            && let Ok(h) =
                gfx.picture_texture(self.c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS)
        {
            self.retired[card] = self.faces[card].replace(h);
            self.rec_owed &= !(1 << card);
        }
        let face = match self.faces[card] {
            Some(h) => Some(h),
            None => gfx
                .picture_texture(self.c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS)
                .ok(),
        };
        self.faces[card] = face;
        let Some(face) = face else {
            let _ = writeln!(RunLog, "carousel: card {card}'s face: no room");
            return false;
        };
        let Some(band) = self.band else {
            let _ = writeln!(RunLog, "carousel: card {card}'s face: no band");
            return false;
        };
        // Two bands of 288 rows (the window's 564 and the 12 under
        // it), each halved into its half of the face.
        let mut r = Ok(());
        for k in 0..2u16 {
            r = r
                .and_then(|()| {
                    gfx.copy_rows_into(
                        self.c,
                        band,
                        from,
                        rp_ring::TOP as u16 + k * BAND_ROWS,
                        BAND_ROWS,
                    )
                })
                .and_then(|()| {
                    gfx.halve_into(
                        self.c,
                        band,
                        face,
                        (480, BAND_ROWS),
                        k * BAND_ROWS / 2,
                        clock,
                    )
                });
        }
        let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        match r {
            Ok(()) => {
                let _ = writeln!(RunLog, "carousel: card {card}'s face taken in {us} us");
            }
            Err(e) => {
                let _ = writeln!(
                    RunLog,
                    "carousel: card {card}'s face refused ({e:?}) in {us} us"
                );
            }
        }
        if r.is_err() {
            // A face half made is never shown: the plain card instead.
            if let Some(h) = self.faces[card].take() {
                let _ = gfx.free(self.c, h);
            }
            self.notes.face(card, |n| &mut n.gone);
        } else {
            self.notes.face(
                card,
                if matches!(from, rp_graphics::Shot::Shown) {
                    |n| &mut n.shown
                } else {
                    |n| &mut n.kept
                },
            );
            // Drawn now: written to the card when the loop is quiet.
            self.dirty |= 1 << card;
            self.stale &= !(1 << card);
        }
        r.is_ok()
    }

    /// One piece of the faces' card work (R504, `rp_today::facecard`):
    /// a face coming back from the card first, else (`may_save`: Today
    /// still, the ring closed) a face taken and not yet written going
    /// out. 32 KiB a pass, a few milliseconds; called with the engines
    /// idle. Whether anything was done.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn card_work(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        card: &mut Card,
        kept: &mut rp_today::facecard::Kept,
        may_save: bool,
    ) -> bool {
        use rp_graphics::Words;
        use rp_today::facecard as fc;
        let (c, light) = (self.c, self.light);
        if self.loading.is_none()
            && let Some(from) = self.load_from
        {
            let next =
                (from..rp_ring::PAGES).find(|&k| self.faces[k].is_none() && kept.has(light, k));
            self.load_from = None;
            if let Some(k) = next {
                match gfx.picture_texture(c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS) {
                    Ok(h) => self.loading = Some((k, 0, h)),
                    Err(e) => {
                        let _ = writeln!(
                            RunLog,
                            "carousel: card {k}'s face from the card: no room ({e:?})"
                        );
                    }
                }
            }
        }
        if let Some((k, piece, h)) = self.loading.take() {
            let t0 = rt::ticks();
            let r = rp_today::cardread::with(|scratch| {
                fc::read_piece(card, kept, (light, k, piece), scratch, &mut |off, w| {
                    gfx.texture_words(c, h, off, Words::Write(w)).is_ok()
                })
            });
            match r {
                Ok(()) if piece + 1 < fc::PIECES => self.loading = Some((k, piece + 1, h)),
                Ok(()) => {
                    self.faces[k] = Some(h);
                    self.notes.face(k, |n| &mut n.held);
                    self.stale |= 1 << k;
                    self.drawn = None;
                    self.load_from = Some(k + 1);
                    let _ = writeln!(
                        RunLog,
                        "carousel: card {k}'s face from the card ({} look), its last piece in {} us",
                        if light { "light" } else { "dark" },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                Err(e) => {
                    let _ = gfx.free(c, h);
                    self.load_from = Some(k + 1);
                    let _ = writeln!(RunLog, "carousel: card {k}'s face from the card: {e}");
                }
            }
            return true;
        }
        if !may_save || self.open || self.load_from.is_some() {
            return false;
        }
        if self.saving.is_none() {
            let Some(k) = (0..rp_ring::PAGES).find(|&k| self.dirty & 1 << k != 0) else {
                return false;
            };
            self.dirty &= !(1 << k);
            if self.faces[k].is_none() {
                return true;
            }
            if let Err(e) = fc::mark(card, kept, light, k, false) {
                let _ = writeln!(RunLog, "carousel: card {k}'s face to the card: {e}");
                return true;
            }
            self.saving = Some((k, 0));
        }
        let Some((k, piece)) = self.saving.take() else {
            return false;
        };
        // Drawn again while going out: written again from its start.
        let Some(h) = self.faces[k].filter(|_| self.dirty & 1 << k == 0) else {
            return true;
        };
        let t0 = rt::ticks();
        let r = rp_today::cardread::with(|scratch| {
            fc::write_piece(card, kept, (light, k, piece), scratch, &mut |off, w| {
                gfx.texture_words(c, h, off, Words::Read(w)).is_ok()
            })
        });
        match r {
            Ok(()) if piece + 1 < fc::PIECES => self.saving = Some((k, piece + 1)),
            Ok(()) => {
                let r = fc::mark(card, kept, light, k, true);
                let _ = writeln!(
                    RunLog,
                    "carousel: card {k}'s face to the card ({} look){}, its last piece in {} us",
                    if light { "light" } else { "dark" },
                    if r.is_ok() { "" } else { " (its mark refused)" },
                    rt::ticks().wrapping_sub(t0) / 13 * 4
                );
            }
            Err(e) => {
                let _ = writeln!(RunLog, "carousel: card {k}'s face to the card: {e}");
            }
        }
        true
    }

    /// The carousel's state on this pass: the scene opened (Today's face
    /// taken first) or closed, and the ring's quads set when the view
    /// changed. Returns whether a frame is due for it.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn step(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        view: Option<rp_shell::carousel::View>,
        clock: &mut impl Clock,
    ) -> bool {
        let Some(v) = view else {
            self.refused = false;
            // Left some other way (Home, Back): Today is drawn next.
            self.left_page = false;
            if self.open {
                // Refused while the core still renders the last frame
                // (Busy): kept open and closed on a later pass (the loop
                // passes while it is busy). Marked closed only once the
                // service has closed it: a scene left live refuses every
                // face and opening after it (emu-happy, 2026-12-05).
                if gfx.close_scene(self.c) == Err(rp_graphics::Error::Busy) {
                    return false;
                }
                let us = |t: u32| t / 13 * 4;
                let n = self.frames.saturating_sub(1).max(1);
                // How its frames started and what the 3D core took
                // (R571: a frame is a whole number of refreshes; which
                // number is decided by the render's time against the
                // scan, so the log names both).
                let st = gfx.starts();
                let (b, s1, h) = self.started;
                let _ = writeln!(
                    RunLog,
                    "carousel: closed ({} look), {} frames, {} us apart on average, the longest {} us; started behind the scan {}, into screen 1 then copied {}, held {}, outran their plan {}; the last render {:?} us, the band planned for {:?} us, a whole-screen copy {:?} us",
                    if self.light { "light" } else { "dark" },
                    self.frames,
                    us(self.gaps) / n,
                    us(self.worst),
                    st.behind.wrapping_sub(b),
                    st.screen1.wrapping_sub(s1),
                    st.held.wrapping_sub(h),
                    st.outran.wrapping_sub(self.outran),
                    st.last_render_us,
                    gfx.render_times(),
                    gfx.copy_times()
                );
                (self.open, self.drawn) = (false, None);
                (self.frames, self.gaps, self.worst, self.last) = (0, 0, 0, None);
            }
            return false;
        };
        if gfx.busy() {
            return self.drawn != Some(v);
        }
        if self.refused {
            return false;
        }
        if !self.open {
            // Today is on the screen as the swipe starts: its face.
            // Opened from a page's orb, the screen is still that page.
            if !core::mem::take(&mut self.left_page) {
                self.take_face(gfx, 0, rp_graphics::Shot::Shown, clock);
            }
            let (x, y, w, h) = RING_AREA;
            match gfx.open_scene(self.c, x, y, w, h) {
                Ok(()) => {
                    let _ = gfx.set_background(self.c, Some(rp_ring::Look::of(self.light).stage));
                    // The ring's frames are alike (the same pages,
                    // turned a little): planned and carried as such
                    // (R571).
                    gfx.scene_steady(self.c, true);
                    self.open = true;
                    let st = gfx.starts();
                    self.started = (st.behind, st.screen1, st.held);
                    self.outran = st.outran;
                    let faces = self.faces.iter().filter(|f| f.is_some()).count();
                    let _ = writeln!(
                        RunLog,
                        "carousel: opened, {faces} of {} cards with their faces",
                        rp_ring::PAGES
                    );
                }
                Err(e) => {
                    let _ = writeln!(RunLog, "carousel: the scene refused ({e:?})");
                    self.refused = true;
                    return false;
                }
            }
        }
        if self.drawn == Some(v) {
            return false;
        }
        // Tags for the ring's textures (its `at`): the card for a page
        // or its half, the glow; mapped to this client's handles.
        let tag = |k: u32| {
            rp_mbx3d_render::Texture::rows_at(
                k,
                rp_ring::CODE,
                rp_ring::TALLER,
                rp_mbx3d_render::format::RGB565,
            )
        };
        let full: [rp_mbx3d_render::Texture; rp_ring::PAGES] =
            core::array::from_fn(|k| tag(k as u32));
        let half: [rp_mbx3d_render::Texture; rp_ring::PAGES] =
            core::array::from_fn(|k| tag((rp_ring::PAGES + k) as u32));
        let glow_tag = tag(2 * rp_ring::PAGES as u32);
        let wash_tag = tag(2 * rp_ring::PAGES as u32 + 1);
        let cam = v.cam();
        let top = rp_ring::TOP as i32 * rp_mbx3d_render::SUB;
        let (c, glow, wash) = (self.c, self.glow, self.wash);
        let (faces, plain) = (&self.faces, &self.plain);
        rp_ring::scene_each(
            rp_ring::Look::of(self.light),
            &cam,
            v.spin,
            &full,
            Some(&half),
            (glow_tag, wash_tag),
            &mut |slot, d| {
                let q = d.and_then(|d| {
                    let rp_mbx3d_render::Paint::Projected {
                        tex,
                        uv,
                        tints,
                        rhw,
                    } = d.paint
                    else {
                        return None;
                    };
                    let k = tex.at as usize;
                    let h = if k == 2 * rp_ring::PAGES {
                        glow
                    } else if k == 2 * rp_ring::PAGES + 1 {
                        wash
                    } else {
                        let card = k % rp_ring::PAGES;
                        faces[card].or(plain[card])
                    }?;
                    Some(rp_graphics::Quad {
                        corners: d.corners.map(|p| rp_mbx3d_render::Point {
                            x: p.x,
                            y: p.y - top,
                        }),
                        fill: rp_graphics::Fill::Projected {
                            tex: h,
                            uv,
                            tints,
                            rhw,
                        },
                        blend: d.blend,
                        depth: d.depth,
                        alpha: d.alpha,
                    })
                });
                let _ = gfx.set(c, slot, q.as_ref());
            },
        );
        // The card in focus in our blue glow, after the ring (in the
        // overview; not while swooping in).
        let halo = (v.swoop.is_none() && v.pull > 0.5)
            .then_some(())
            .and(self.halo)
            .and_then(|h| {
                let d = rp_ring::halo(&cam, v.spin, v.focus, glow_tag)?;
                let rp_mbx3d_render::Paint::Projected { uv, tints, rhw, .. } = d.paint else {
                    return None;
                };
                Some(rp_graphics::Quad {
                    corners: d.corners.map(|p| rp_mbx3d_render::Point {
                        x: p.x,
                        y: p.y - top,
                    }),
                    fill: rp_graphics::Fill::Projected {
                        tex: h,
                        uv,
                        tints,
                        rhw,
                    },
                    blend: d.blend,
                    depth: d.depth,
                    alpha: d.alpha,
                })
            });
        let _ = gfx.set(self.c, rp_ring::LOOK_SLOTS, halo.as_ref());
        self.notes.frame = Some((v, self.light, halo.is_some()));
        self.drawn = Some(v);
        // A frame while it moves: the time since the last one (a pause
        // at rest, over 100 ms, isn't a frame's time).
        let t = rt::ticks();
        if let Some(l) = self.last.replace(t) {
            let gap = t.wrapping_sub(l);
            if gap < 100_000 / 4 * 13 {
                self.gaps = self.gaps.wrapping_add(gap);
                self.worst = self.worst.max(gap);
                self.frames += 1;
            }
        } else {
            self.frames = 1;
        }
        true
    }

    /// A ring page left (`shown` before, not now): its face taken from
    /// the screen still showing it.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn watch(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        now: Option<u8>,
        clock: &mut impl Clock,
    ) {
        self.check_memory(gfx);
        if let Some(p) = self.shown
            && now != self.shown
            && !self.open
            && !gfx.busy()
        {
            self.take_face(gfx, usize::from(p) + 1, rp_graphics::Shot::Shown, clock);
        }
        if self.shown.is_some() && now.is_none() {
            self.left_page = true;
        } else if now.is_some() {
            self.left_page = false;
        }
        self.shown = now;
    }
}

/// Page `tab` drawn once by the CPU, band by band, into its layer in
/// SDRAM (straight alpha) and out as ARGB4444 with the shipped dither
/// (V3), then written into a new picture of the pages' client: the
/// picture and its draw list's key; the times logged. Built for size
/// (ADR-0005 rule 8): glue around the CPU renderer and the uploads,
/// once a page's list changes.
#[optimize(size)]
/// The next `n` bands of a window's backdrop written into its
/// picture `h`, two rows a write (no 600 KB in RAM), and into the
/// picture's second screen the same rows lit by the glass streaks
/// when it has one (`lit`). The engine must be idle. Whether every
/// write was taken.
pub(super) fn backdrop_bands(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    pc: ClientId,
    h: Handle,
    lit: bool,
    painter: &mut rp_app::aurora::Painter,
    n: usize,
) -> bool {
    // The look's streaks (R542: the light look's at a quarter).
    let b = painter.backdrop();
    let look = rp_draw::frost::Streaks::of(b.light).at_strength(b.streaks);
    let mut pair = [0u32; rp_app::aurora::W];
    let mut ok = true;
    let second = (rp_app::aurora::W * rp_app::aurora::H * 2) as u32;
    painter.bands(n, &mut |y, row| {
        let half = rp_app::aurora::W / 2;
        let at = (y & 1) * half;
        for (w, p) in pair[at..].iter_mut().zip(row.as_chunks::<2>().0) {
            *w = u32::from(p[0]) | u32::from(p[1]) << 16;
        }
        if y & 1 == 1 {
            let off = ((y - 1) * rp_app::aurora::W * 2) as u32;
            ok &= gfx.write_picture(pc, h, off, &pair).is_ok();
            if lit {
                // The same two rows under the glass streaks, lit in
                // place, into the picture's second screen.
                let (a, b) = pair.split_at_mut(half);
                rp_draw::frost::light_packed(y - 1, a, look);
                rp_draw::frost::light_packed(y, b, look);
                ok &= gfx.write_picture(pc, h, second + off, &pair).is_ok();
            }
        }
    });
    ok
}

/// Each page's picture refusals in a row (R589's repeats logged once).
pub(super) static PAGE_REFUSED: rt::Global<[u16; 8]> = rt::Global::new([0; 8]);

/// The hour Hourly's shown picture has its graph's mark at, and the one
/// its card and grid cell show (R698): set by a whole build, moved by
/// [`patch_hourly`].
pub(super) static HOURLY_DRAWN: rt::Global<(u8, u8)> = rt::Global::new((0, 0));

/// Hourly's shown picture `h` patched in place for the hour now picked
/// (R698, kit os-0021: each pick redrew the whole page, 449 ms, and only
/// once the pen was still, so a drag showed nothing): while the pen is
/// held the graph's two marks alone (a few hundred pixels: the mark
/// follows the pen), once it lifts the card and the grid's two cells.
/// The page's key `key` is the picture's (with the mark's hour); `true`
/// with the new key when it was patched, `None` when something else on
/// the page changed too (a whole build's job) or the write failed.
#[inline(never)]
#[optimize(size)]
pub(super) fn patch_hourly(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    pc: ClientId,
    shell: &mut Shell,
    cpu: &mut CpuRenderer<'_>,
    f: &mut Frame,
    h: Handle,
    key: u32,
) -> Option<u32> {
    let (mark, card) = HOURLY_DRAWN.with(|d| *d);
    let pick = shell.hour_picked();
    let held = shell.hour_held();
    let marks = mark != pick;
    let cards = !held && card != pick;
    if !marks && !cards {
        return Some(key);
    }
    // only the pick differs: the page's key with the mark's hour is the
    // picture's
    let now = shell.swap_hour_pick(mark);
    let before = page_key(shell, f, 1);
    shell.swap_hour_pick(now);
    if before != key {
        return None;
    }
    let t0 = rt::ticks();
    let mut px = 0u32;
    let mut row = [0u32; W];
    for (from, all) in [(mark, false), (card, true)] {
        if (all && !cards) || (!all && !marks) {
            continue;
        }
        let (rects, n) = shell.hourly_patches(from, all);
        for r in &rects[..n] {
            // a card's patch also has the marks: drawn twice, harmless
            shell.page_patch(1, f, *r);
            let _ = cpu.draw(f);
            let bytes = cpu.plane();
            let (x, w) = (usize::from(r.x), usize::from(r.w).min(W));
            for y in usize::from(r.y)..usize::from(r.y + r.h) {
                for (k, word) in row[..w].iter_mut().enumerate() {
                    let a = (y * W + x + k) * 4;
                    *word =
                        u32::from_le_bytes([bytes[a], bytes[a + 1], bytes[a + 2], bytes[a + 3]]);
                }
                gfx.write_picture(pc, h, ((y * W + x) * 4) as u32, &row[..w])
                    .ok()?;
            }
            px += u32::from(r.w) * u32::from(r.h);
        }
    }
    HOURLY_DRAWN.with(|d| {
        d.0 = pick;
        if cards {
            d.1 = pick;
        }
    });
    let _ = writeln!(
        RunLog,
        "page 1: hour {pick} patched in place ({}{px} px) in {} us",
        if cards { "the card too, " } else { "" },
        rt::ticks().wrapping_sub(t0) / 13 * 4
    );
    Some(page_key(shell, f, 1))
}

/// Page `tab`'s refusals in a row, `f` making the new count of the old.
#[inline(never)]
pub(super) fn page_refused(tab: u8, f: impl FnOnce(u16) -> u16) -> u16 {
    PAGE_REFUSED.with(|r| {
        let slot = &mut r[usize::from(tab) % 8];
        let n = *slot;
        *slot = f(n);
        n
    })
}

pub(super) fn build_page(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    pc: ClientId,
    shell: &mut Shell,
    cpu: &mut CpuRenderer<'_>,
    f: &mut Frame,
    tab: u8,
    tap: &mut RecTap<'_>,
) -> Page {
    build_page_into(gfx, pc, shell, cpu, f, tab, tap, None)
}

/// [`build_page`], or with `into` the page drawn again into its own
/// picture in place, no second one asked (the owner, kit os-0013: a
/// tap on Hourly's graph did nothing, its new 2.3 MB picture refused
/// for room while the old one was held, the old left on screen). The
/// rows are written top down over the shown picture: only what changed
/// (the graph's mark, the hour's card) differs while they are.
/// A page's picture being drawn (R779 M3): begun by [`page_begin`],
/// drawn one band at a time by [`page_step`] (each band's rows written
/// out as soon as it is drawn, so the CPU's plane holds nothing between
/// two steps and any other use of it may come between), finished by
/// [`page_end`].
pub(super) struct PageJob {
    pub(super) tab: u8,
    pub(super) h: Handle,
    pub(super) into: bool,
    pub(super) rows: u16,
    pub(super) wide: bool,
    pub(super) top: u16,
    pub(super) key: u32,
    /// Ticks spent drawing and writing, for the run log.
    pub(super) drawn: u32,
    pub(super) written: u32,
}

/// [`PageJob`]'s picture asked for (or `into`, the shown one, drawn
/// again in place); `None` refused (counted, logged once a streak).
#[inline(never)]
pub(super) fn page_begin(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    pc: ClientId,
    tab: u8,
    into: Option<Handle>,
) -> Option<PageJob> {
    let rows = rp_shell::picture_rows(tab);
    // The picture first: a refusal costs nothing (R582: Hourly's ~290
    // ms of CPU drawing was thrown away at each NoMemory).
    // Hourly at 32 bits (ARGB8888): its anti-aliased line stays smooth
    // (at ARGB4444 it banded and dithered: the owner, 2026-10-31). The
    // others at 16: nothing on them needs it, and Hourly's tall picture
    // (4.6 MB) leaves the pool no room for three at 32.
    let wide = tab == 1;
    let h = match if let Some(h) = into {
        Ok(h)
    } else if wide {
        gfx.picture_argb8888(pc, W as u16, rows)
    } else {
        gfx.picture(pc, W as u16, rows)
    } {
        Ok(h) => {
            let n = page_refused(tab, |_| 0);
            if n > 1 {
                let _ = writeln!(RunLog, "page {tab}: a picture again after {n} refusals");
            }
            h
        }
        Err(e) => {
            // Once a streak (the run log is 64 KiB in the emulator,
            // 256 KiB on the card: R589's repeats filled it), the
            // count when it ends.
            let n = page_refused(tab, |n| n.saturating_add(1));
            if n == 0 {
                let _ = writeln!(
                    RunLog,
                    "page {tab}: no picture ({e:?}), its repeats counted"
                );
            }
            return None;
        }
    };
    Some(PageJob {
        tab,
        h,
        into: into.is_some(),
        rows,
        wide,
        top: 0,
        key: rp_today::KEY_START,
        drawn: 0,
        written: 0,
    })
}

/// One band of `job` drawn and its rows written: `Some(true)` when the
/// page is whole, `None` when a write failed (the picture given back
/// unless it was the shown one).
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn page_step(
    job: &mut PageJob,
    gfx: &mut Graphics<'static, Mmio, Vram>,
    pc: ClientId,
    shell: &mut Shell,
    cpu: &mut CpuRenderer<'_>,
    f: &mut Frame,
    tap: &mut RecTap<'_>,
) -> Option<bool> {
    let (tab, rows, wide, h) = (job.tab, job.rows, job.wide, job.h);
    let top = job.top;
    if top >= rows {
        return Some(true);
    }
    let t0 = rt::ticks();
    let n = rp_today::PAGE_BAND.min(rows - top);
    shell.page_band(tab, f, top, n);
    // The screen recorder (R554): the band, where it goes first.
    if tap.r.live.is_some() {
        let mut d = [0u8; 9];
        d[0] = tab;
        d[1..3].copy_from_slice(&top.to_le_bytes());
        d[3..5].copy_from_slice(&n.to_le_bytes());
        d[5..7].copy_from_slice(&rows.to_le_bytes());
        d[7] = u8::from(tab == 1);
        d[8] = u8::from(tap.streaks);
        rec_frame_to(
            tap.r,
            tap.card,
            f,
            tap.pics,
            rp_capture::event::PAGE_BAND,
            &d,
            tap.now,
        );
    }
    job.key = rp_today::frame_key(f, job.key);
    let _ = cpu.draw(f);
    let t1 = rt::ticks();
    job.drawn = job.drawn.wrapping_add(t1.wrapping_sub(t0));
    let bytes = cpu.plane();
    // The CPU's plane is the page at 32 bits; a 16-bit page's rows go
    // through the dithered conversion on the way out.
    let bpp = if wide { 4 } else { 2 };
    let mut row = [0u32; W];
    let mut half = [0u8; W * 2];
    let words = W * bpp / 4;
    for y in usize::from(top)..usize::from(top + n) {
        if wide {
            for (k, w) in row.iter_mut().enumerate() {
                let a = y * W * 4 + 4 * k;
                *w = u32::from_le_bytes([bytes[a], bytes[a + 1], bytes[a + 2], bytes[a + 3]]);
            }
        } else {
            let r = rp_gfx::Rect::new(0, y as u32, W as u32, 1);
            let _ = rp_gfx::layer::flush(
                &cpu.layer().view(),
                PlaneFormat::Argb4444Dithered,
                &mut half,
                0,
                &[r],
            );
            for (k, w) in row[..words].iter_mut().enumerate() {
                *w = u32::from_le_bytes([
                    half[4 * k],
                    half[4 * k + 1],
                    half[4 * k + 2],
                    half[4 * k + 3],
                ]);
            }
        }
        if gfx
            .write_picture(pc, h, (y * W * bpp) as u32, &row[..words])
            .is_err()
        {
            if !job.into {
                let _ = gfx.free_picture(pc, h);
            }
            return None;
        }
        if y % 64 == 0 {
            rt::check_in();
        }
    }
    job.written = job.written.wrapping_add(rt::ticks().wrapping_sub(t1));
    job.top = top + n;
    rt::check_in();
    Some(job.top >= rows)
}

/// `job` whole: logged, the page it makes.
#[inline(never)]
pub(super) fn page_end(job: &PageJob, shell: &mut Shell) -> Page {
    if job.tab == 1 {
        let pick = shell.hour_picked();
        HOURLY_DRAWN.with(|d| *d = (pick, pick));
    }
    let _ = writeln!(
        RunLog,
        "page {}: its picture (480 x {}, {}) drawn by the CPU in {} us, written in {} us",
        job.tab,
        job.rows,
        if job.wide { "ARGB8888" } else { "ARGB4444" },
        job.drawn / 13 * 4,
        job.written / 13 * 4
    );
    Some((job.h, job.key))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_page_into(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    pc: ClientId,
    shell: &mut Shell,
    cpu: &mut CpuRenderer<'_>,
    f: &mut Frame,
    tab: u8,
    tap: &mut RecTap<'_>,
    into: Option<Handle>,
) -> Page {
    let mut job = page_begin(gfx, pc, tab, into)?;
    while !page_step(&mut job, gfx, pc, shell, cpu, f, tap)? {}
    page_end(&job, shell)
}

/// The layer showing page picture `h` as the shell's view `v` has it.
#[inline(never)]
pub(super) fn page_state(h: Handle, v: rp_shell::PageView) -> LayerState {
    LayerState {
        src: Source::Picture(h),
        win: Window {
            x: v.win.x,
            y: v.win.y,
            w: v.win.w,
            h: v.win.h,
            row: v.row,
            // The page's picture is the screen's columns (Reveal's
            // window starts right of 0, R470).
            col: v.win.x,
        },
    }
}

/// One refresh of an opening, as the display had it: the time, the
/// display's signature of the picture it scanned out (`DSIG`), the plane
/// registers read back (`GSCADR`, `VSCADR`, `VSADR`, `VSCTRL`,
/// `SSSIZE`), and the window the code meant for it (x, y, w, h, row).
#[derive(Clone, Copy, Default)]
pub(super) struct Refresh {
    pub(super) ms: u32,
    pub(super) sig: u32,
    pub(super) regs: [u32; 5],
    pub(super) meant: (u16, u16, u16, u16, u16),
    /// The scan line the last commit ended on (where its writes
    /// landed).
    pub(super) line: u32,
}

impl Refresh {
    /// As ten words (kept in the RAM pool).
    pub(super) fn words(&self) -> [u32; 10] {
        let m = self.meant;
        [
            self.ms,
            self.sig,
            self.regs[0],
            self.regs[1],
            self.regs[2],
            self.regs[3],
            self.regs[4],
            u32::from(m.0) | u32::from(m.1) << 16,
            u32::from(m.2) | u32::from(m.3) << 16,
            u32::from(m.4) | self.line << 16,
        ]
    }

    /// Back from [`Self::words`].
    pub(super) fn from_words(w: &[u32]) -> Self {
        let lo = |v: u32| (v & 0xFFFF) as u16;
        Self {
            ms: w[0],
            sig: w[1],
            regs: [w[2], w[3], w[4], w[5], w[6]],
            meant: (lo(w[7]), lo(w[7] >> 16), lo(w[8]), lo(w[8] >> 16), lo(w[9])),
            line: w[9] >> 16,
        }
    }
}
