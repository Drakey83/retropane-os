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
/// block (run, 2026-12-05 from the 21st face on); half height, so
/// holding it costs 288 KiB, not 576.
pub(super) const BAND_ROWS: u16 = 288;
/// The carousel's 2700G memory: eight faces and the task switcher's, one an
/// app open (R479), the band, the glow and the
/// focus glow, eight plain cards.
pub(super) const RING_QUOTA: u32 = (8 + rp_shell::switcher::APPS as u32) * 512 * FACE_ROWS as u32
    + 1024 * BAND_ROWS as u32
    // (the app just left, whole, until it is halved: R479)
    + 1024 * 2 * BAND_ROWS as u32
    // (what a card flying off lay on, 0.3 s: R1197)
    + 1024 * 2 * BAND_ROWS as u32
    // (a press that may lift the ring: the screen, and its face)
    + 1024 * 2 * BAND_ROWS as u32
    + 512 * FACE_ROWS as u32
    + 2 * 64 * 64 * 2
    + 8 * 128
    // (the apps' empty windows: their heads, and what is under them)
    + 512 * (FACE_ROWS as u32 + rp_app::EMPTY_HEAD as u32 / 2 * rp_app::system::APPS.len() as u32)
    + 4096;
/// The 3D area: whole 16-row tiles from the window's top (560 of its
/// 564 rows; the shell draws the stage under it).
pub(super) const RING_AREA: (u16, u16, u16, u16) = (0, rp_ring::TOP as u16, 480, 560);

/// The ring's pages drawn behind Today for their faces (R504, the run
/// os-0007: cards). Each card with no face, while Today is up and still:
/// the pages program entered on that page and held behind Today
/// (`Shell::hold_behind`), its card questions answered as an open program's
/// are, then, once they stop, its page composed whole into the kept picture
/// and the card's face halved from it. One step a pass, and one program for
/// them all: turned to the next page that wants a face
/// (`Shell::turn_behind`), let go after the last.
#[derive(Default)]
pub(super) struct Warm {
    /// The card held behind Today (1 ..= 7) and since when (ms).
    pub(super) card: Option<(usize, u64)>,
    /// How far its face is.
    pub(super) at: Face,
    /// Passes with the card free and nothing asked, since the last ask.
    pub(super) quiet: u8,
    /// Cards that failed in this memory epoch (a bit each): not tried
    /// again every pass.
    pub(super) failed: u32,
    pub(super) epoch: u32,
    /// Since when Today has been up and still (ms).
    pub(super) still_since: u64,
    /// Since when any page has been up and still (ms).
    pub(super) any_since: u64,
}

/// How far the page behind is with its card's face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Face {
    /// Its files and pictures coming in.
    #[default]
    Asks,
    /// Whole in the kept picture, its number there.
    Drawn(u32),
    /// Taken (or not to be had): the next page's turn.
    Over,
}

/// The first card that wants its page drawn behind Today; past the ring's
/// own, and once no open app waits for its picture, an app's empty window
/// ([`rp_app::INTENT_EMPTY`]).
fn face_due(r: &Ring, failed: u32, shell: &Shell) -> Option<usize> {
    let open = |k: &usize| failed & 1 << *k == 0;
    (1..rp_ring::PAGES)
        .find(|k| (r.faces[*k].is_none() || r.stale & 1 << *k != 0) && open(k))
        .or_else(|| {
            let n = r.empty_due().filter(|_| r.card_due(shell).is_none())?;
            Some(rp_ring::PAGES + n).filter(open)
        })
}
const _: () = assert!(
    rp_app::INTENT_EMPTY - rp_app::INTENT_PAGE + 1 == rp_ring::PAGES as u8
        && rp_ring::PAGES + rp_app::system::APPS.len() <= 32
);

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

/// The screen kept as a press began that may lift the ring, and card
/// `card`'s face halved from it while the stylus still decides: the ring's
/// first frame has its picture. Taken as the ring opened it held the loop
/// 27 to 37 ms (today-0273, -0274: the opening at 13 and 20 fps). Rule 0:
/// iOS and Android snapshot a window once the gesture is recognized, the
/// GPU's work in its first frames; ours starts at the touch, a command to
/// the 2D engine, and the picture is never older than the finger.
pub(super) struct Lift {
    card: usize,
    /// The window's rows in two halves, each let go once halved.
    bands: [Option<Handle>; 2],
    /// The face made from them, put in the card's place if the ring opens.
    face: Handle,
    at: u32,
}

/// A press held longer than this before it lifts the ring takes the screen
/// again (the sky moved on under it).
const LIFT_TICKS: u32 = 1_000 * 3_250;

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
    /// The order the cards stood in then (each page's dots show its place).
    pub(super) order: rp_app::system::RingOrder,
    /// The focus glow round the card in focus (`rp_ring::halo`).
    pub(super) halo: Option<Handle>,
    /// A lifted card's shadow (`rp_ring::shadow_texel`, R1146).
    pub(super) shadow: Option<Handle>,
    /// Faces kept on the card (R504, `rp_today::facecard`): the next
    /// card to bring back (`None`: all brought back), the face coming
    /// in (its card, its next piece, its picture), the faces brought
    /// back and not yet drawn again this start (a bit a card), the faces
    /// taken and not yet written, the face going out (its steps, and the
    /// longest so far in ticks).
    pub(super) load_from: Option<usize>,
    pub(super) loading: Option<(usize, usize, Handle)>,
    pub(super) stale: u8,
    pub(super) dirty: u8,
    /// Faces still of the look before (a bit a card): shown until this
    /// look's come from the card or are drawn (ADR-0044, 10).
    pub(super) other_look: u8,
    pub(super) saving: Option<(rp_today::facecard::Saving, u32)>,
    pub(super) open: bool,
    /// The scene refused this opening: logged once, the 2D stage
    /// shown until the carousel closes (never tried every pass).
    pub(super) refused: bool,
    pub(super) drawn: Option<rp_shell::carousel::View>,
    /// `drawn` was set beside the render of the frame before it and waits
    /// for its end; how many were, this opening.
    pub(super) beside: bool,
    pub(super) besides: u32,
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
    /// K9: each frame's render (ms, the service's last render as the
    /// frame was set), the first 24 of a swoop, to find which renders
    /// widen the plan's band past a refresh (os-0037: a band to 45 ms for
    /// renders of ~20 ms on average, so 14-18 of 20 frames went aside and
    /// paid a copy).
    pub(super) renders: [u8; 24],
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
    /// The screen as the press that may lift the ring began ([`Lift`]).
    pub(super) lift: Option<Lift>,
    /// The task switcher's pictures and scene (R479).
    pub(super) apps: super::cards::Cards,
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
            shadow: None,
            wash: None,
            light: false,
            glass: [0; 3],
            air: 0,
            order: rp_app::system::RingOrder::DEFAULT,
            load_from: None,
            loading: None,
            stale: 0,
            dirty: 0,
            other_look: 0,
            saving: None,
            open: false,
            refused: false,
            drawn: None,
            beside: false,
            besides: 0,
            shown: None,
            left_page: false,
            frames: 0,
            gaps: 0,
            worst: 0,
            last: None,
            renders: [0; 24],
            notes: RingNotes::default(),
            rec_owed: 0,
            retired: [None; rp_ring::PAGES],
            started: (0, 0, 0),
            outran: 0,
            lift: None,
            apps: super::cards::Cards::default(),
        };
        r.make(gfx);
        Some(r)
    }

    /// One face given back, the last thing to go (a film whose frames fit
    /// nowhere else): how many. They come back from the card, or are drawn
    /// again behind Today.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn face_lend(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>) -> u32 {
        if self.open {
            return 0;
        }
        if let Some((_, _, h)) = self.loading.take() {
            let _ = gfx.free(self.c, h);
        }
        self.load_from = Some(0);
        self.stop_saving();
        // (one the recorder still reads out stays)
        let owed = self.rec_owed;
        let Some(k) = (0..rp_ring::PAGES).rfind(|&k| owed & 1 << k == 0 && self.faces[k].is_some())
        else {
            return 0;
        };
        self.notes.face(k, |m| &mut m.gone);
        self.faces[k]
            .take()
            .map_or(0, |h| u32::from(gfx.free(self.c, h).is_ok()))
    }

    /// What was going to the card isn't any more: an app's picture goes
    /// again from its start (a face is drawn again).
    fn stop_saving(&mut self) {
        if let Some((s, _)) = self.saving.take()
            && let Some(n) = s.card.checked_sub(rp_today::facecard::CARDS)
        {
            self.apps.cut_off(n);
        }
    }

    /// Whether a film is to wait for a picture to be on the card
    /// ([`super::cards::Cards::waited_for`]).
    pub(super) fn film_waits(&mut self) -> bool {
        let app = |s: &rp_today::facecard::Saving| s.card >= rp_today::facecard::CARDS;
        let going = self.saving.as_ref().is_some_and(|(s, _)| app(s));
        self.apps.waited_for(going)
    }

    /// What the ring holds of the 2700G's memory (bytes).
    pub(super) fn holds(&self, gfx: &Graphics<'static, Mmio, Vram>) -> u32 {
        gfx.used(self.c)
    }

    /// The glow, the focus glow and the plain cards made (again: what
    /// was there before freed first); the faces dropped, each made
    /// again as its page is next shown.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn make(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>) {
        let c = self.c;
        self.lift_drop(gfx);
        if let Some((_, _, h)) = self.loading.take() {
            let _ = gfx.free(c, h);
        }
        // The faces brought back from the card (in the look now), then
        // drawn again behind Today; any half written is not kept.
        self.stop_saving();
        (self.load_from, self.stale, self.dirty) = (Some(0), 0, 0);
        self.other_look = 0;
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
            &mut self.shadow,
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
        self.shadow = gfx
            .upload_texture_from(
                c,
                rp_ring::SHADOW_CODE,
                rp_mbx3d_render::format::ARGB4444,
                &rp_ring::shadow_texel,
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
            self.apps.look_changed();
            // The old look's faces stand until each has its successor: they
            // were dropped here, and on the X51v the ring opened with 1, 1,
            // 2 and 3 of its 8 cards, as Today never stood still for long
            // (kit 22.1, 8). One a recording reads out goes its own way.
            let mut held = [None; rp_ring::PAGES];
            for (k, h) in held.iter_mut().enumerate() {
                if self.rec_owed & 1 << k == 0 {
                    *h = self.faces[k].take();
                }
            }
            self.make(gfx);
            for (k, h) in held.into_iter().enumerate().filter(|(_, h)| h.is_some()) {
                self.faces[k] = h;
                self.notes.face(k, |m| &mut m.held);
                self.other_look |= 1 << k;
                self.stale |= 1 << k;
            }
            let _ = rp_logln!(
                RunLog,
                "carousel: made for the {} look, the faces to be drawn again",
                if light { "light" } else { "dark" }
            );
        }
    }

    /// The faces kept up with the glass sliders (R560). Run os-0011
    /// (2026-12-06): 52 glass changes in the log, and the faces
    /// dropped only at a look switch, so every card but the System
    /// page kept the glass it was taken with. Rule 0: Windows 7's Flip
    /// 3D took its thumbnails live, a window a frame (a compositor the
    /// 2700G can't afford eight times over); ours marks the faces
    /// stale, the old one shown until its page, held behind Today, is
    /// taken again (`Warm`, one a pass while still): never a plain
    /// card flashing in, no frame spent on it.
    pub(super) fn set_glass(&mut self, s: &rp_app::system::System) {
        let g = [s.tints[usize::from(self.light)], s.glass, s.streaks];
        if self.glass != g {
            self.glass = g;
            self.apps.look_changed();
            let held = (0..rp_ring::PAGES)
                .filter(|&k| self.faces[k].is_some())
                .fold(0u8, |m, k| m | 1 << k);
            if held != 0 {
                self.stale |= held;
                let _ = rp_logln!(
                    RunLog,
                    "carousel: the glass changed (shade {} transparency {} streaks {}): the faces to be taken again",
                    g[0],
                    g[1],
                    g[2]
                );
            }
        }
    }

    /// The faces kept up with the radios: a headset or a controller
    /// connected or gone, a radio switched, and the faces showing them
    /// ([`rp_app::RADIO_PAGES`]) are taken again, as [`Self::set_glass`]
    /// does for the glass. Only those: kit 20 took all seven again each
    /// time a headset came or went, three of them the same as before.
    pub(super) fn set_air(&mut self, key: u32) {
        if self.air != key {
            self.air = key;
            let held = (1..rp_ring::PAGES)
                .filter(|&k| self.faces[k].is_some() && rp_app::RADIO_PAGES & 1 << (k - 1) != 0)
                .fold(0u8, |m, k| m | 1 << k);
            if held != 0 {
                self.stale |= held;
                let _ = rp_logln!(
                    RunLog,
                    "carousel: the radios changed: the faces that show them to be taken again"
                );
            }
        }
    }

    /// The faces kept up with the ring's order (R1146): each page's dots
    /// show its place, so all are taken again, as [`Self::set_glass`] does
    /// (the old face shown until then).
    pub(super) fn set_order(&mut self, order: rp_app::system::RingOrder) {
        if self.order != order {
            self.order = order;
            // (Today, card 0, has no dots)
            self.stale |= (1..rp_ring::PAGES)
                .filter(|&k| self.faces[k].is_some())
                .fold(0u8, |m, k| m | 1 << k);
            let _ = rp_logln!(
                RunLog,
                "carousel: its cards in the order {:?}, the faces to be taken again",
                order.cards()
            );
        }
    }

    /// Made again if a game had the 2700G since they were made.
    pub(super) fn check_memory(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>) {
        if self.epoch != gfx.memory_epoch() {
            self.apps.forget();
            self.make(gfx);
            let _ = rp_logln!(
                RunLog,
                "carousel: the 2700G came back from a game: its glow and cards made again, the faces to be taken again"
            );
        }
    }

    /// The press that may lift the ring (`want`: its card, `None` once it
    /// is over) followed: the screen kept as it begins, then its face
    /// halved, a half a pass (~9 ms), each only while no frame is wanted
    /// (`quiet`), so a pressed key's own frame goes first.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn lift_watch(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        want: Option<usize>,
        quiet: bool,
        clock: &mut impl Clock,
    ) {
        let Some(card) = want else {
            self.lift_drop(gfx);
            return;
        };
        if !quiet || self.open || self.apps.open || gfx.busy() {
            return;
        }
        match &mut self.lift {
            None => {
                // (the first refusal frees what was made: tried again next
                // pass only while the press lasts, a few words of work)
                let c = self.c;
                let band = |gfx: &mut Graphics<'static, Mmio, Vram>| {
                    gfx.picture_texture(c, rp_ring::CODE, rp_ring::TALLER, BAND_ROWS)
                        .ok()
                };
                let bands = [band(gfx), band(gfx)];
                let face = gfx
                    .picture_texture(c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS)
                    .ok();
                let kept = (0..2u16).zip(bands).all(|(k, b)| {
                    b.is_some_and(|b| {
                        gfx.keep_rows(c, b, rp_ring::TOP as u16 + k * BAND_ROWS, BAND_ROWS)
                            .is_ok()
                    })
                });
                match face.filter(|_| kept) {
                    Some(face) => {
                        self.lift = Some(Lift {
                            card,
                            bands,
                            face,
                            at: rt::ticks(),
                        });
                    }
                    None => {
                        for h in bands.into_iter().chain([face]).flatten() {
                            let _ = gfx.free(c, h);
                        }
                    }
                }
            }
            Some(l) => {
                if let Some(k) = l.bands.iter().position(Option::is_some) {
                    Self::lift_halve(self.c, gfx, l, k, clock);
                }
            }
        }
    }

    /// Half `k` of the kept screen into its face; whether it is made.
    fn lift_halve(
        c: ClientId,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        l: &mut Lift,
        k: usize,
        clock: &mut impl Clock,
    ) -> bool {
        let Some(b) = l.bands[k] else { return true };
        let to = k as u16 * BAND_ROWS / 2;
        let done = gfx
            .halve_into(c, b, l.face, (480, BAND_ROWS), to, clock)
            .is_ok();
        if done {
            l.bands[k] = None;
            let _ = gfx.free(c, b);
        }
        done
    }

    /// The press over with no ring, or its picture not used.
    pub(super) fn lift_drop(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>) {
        if let Some(l) = self.lift.take() {
            for h in l.bands.into_iter().flatten().chain([l.face]) {
                let _ = gfx.free(self.c, h);
            }
        }
    }

    /// Card `card`'s face put in place from the press that lifted the ring,
    /// what is left of it halved now; whether it was.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn lift_face(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        card: usize,
        clock: &mut impl Clock,
    ) -> bool {
        let t0 = rt::ticks();
        let left = self
            .lift
            .as_ref()
            .map_or(0, |l| l.bands.iter().flatten().count());
        let ready = self.lift.as_mut().is_some_and(|l| {
            l.card == card
                && t0.wrapping_sub(l.at) < LIFT_TICKS
                && (0..2).all(|k| Self::lift_halve(self.c, gfx, l, k, clock))
        });
        if !ready {
            self.lift_drop(gfx);
            return false;
        }
        let Some(l) = self.lift.take() else {
            return false;
        };
        if let Some(old) = self.faces[card].replace(l.face) {
            // (one the recorder still reads out is freed when read)
            if self.rec_owed & 1 << card != 0 && self.retired[card].is_none() {
                self.retired[card] = Some(old);
                self.rec_owed &= !(1 << card);
            } else {
                let _ = gfx.free(self.c, old);
            }
        }
        let _ = rp_logln!(
            RunLog,
            "carousel: card {card}'s face from the press's start, {left} halves left to make, in {} us",
            rt::ticks().wrapping_sub(t0) / 13 * 4
        );
        self.notes.face(card, |n| &mut n.shown);
        self.dirty |= 1 << card;
        self.stale &= !(1 << card);
        true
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
        if matches!(from, rp_graphics::Shot::Shown) && self.lift_face(gfx, card, clock) {
            return true;
        }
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
            let _ = rp_logln!(RunLog, "carousel: card {card}'s face: no room");
            return false;
        };
        let Some(band) = self.band else {
            let _ = rp_logln!(RunLog, "carousel: card {card}'s face: no band");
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
                let _ = rp_logln!(RunLog, "carousel: card {card}'s face taken in {us} us");
            }
            Err(e) => {
                let _ = rp_logln!(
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
            self.other_look &= !(1 << card);
        }
        r.is_ok()
    }

    /// One piece of the faces' card work (R504, `rp_today::facecard`):
    /// a face coming back from the card first, else (`may_save`: Today
    /// still, the ring closed) a face taken and not yet written going
    /// out. 32 KiB a pass, a few milliseconds; called with the engines
    /// idle. `back`: an open app whose picture is to come back, after the
    /// faces ([`Self::card_back`]). Whether anything was done.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn card_work(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        card: &mut Card,
        kept: &mut rp_today::facecard::Kept,
        (faces, apps): (bool, bool),
        back: Option<u8>,
    ) -> bool {
        use rp_graphics::Words;
        use rp_today::facecard as fc;
        let (c, light) = (self.c, self.light);
        if self.loading.is_none()
            && let Some(from) = self.load_from
        {
            // (one of the look before gives way to this look's)
            let next = (from..rp_ring::PAGES).find(|&k| {
                (self.faces[k].is_none() || self.other_look & 1 << k != 0) && kept.has(light, k)
            });
            self.load_from = None;
            if let Some(k) = next {
                match gfx.picture_texture(c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS) {
                    Ok(h) => self.loading = Some((k, 0, h)),
                    Err(e) => {
                        let _ = rp_logln!(
                            RunLog,
                            "carousel: card {k}'s face from the card: no room ({e:?})"
                        );
                    }
                }
            }
        }
        if self.loading.is_none()
            && self.load_from.is_none()
            && let Some(n) = back.map(usize::from)
        {
            match gfx.picture_texture(c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS) {
                Ok(h) => self.loading = Some((fc::CARDS + n, 0, h)),
                Err(e) => {
                    self.apps.came(n, None);
                    let _ = rp_logln!(
                        RunLog,
                        "switcher: app {n}'s picture from the card: no room ({e:?})"
                    );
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
                Ok(()) if let Some(n) = k.checked_sub(fc::CARDS) => {
                    if let Some(h) = self.apps.came(n, Some(h)) {
                        let _ = gfx.free(c, h);
                    }
                    let _ = rp_logln!(RunLog, "switcher: app {n}'s picture from the card");
                }
                Err(e) if let Some(n) = k.checked_sub(fc::CARDS) => {
                    let _ = gfx.free(c, h);
                    self.apps.came(n, None);
                    let _ = rp_logln!(RunLog, "switcher: app {n}'s picture from the card: {e}");
                }
                Ok(()) => {
                    if let Some(old) = self.faces[k].replace(h) {
                        let _ = gfx.free(c, old);
                    }
                    self.other_look &= !(1 << k);
                    self.notes.face(k, |n| &mut n.held);
                    self.stale |= 1 << k;
                    self.drawn = None;
                    self.load_from = Some(k + 1);
                    let _ = rp_logln!(
                        RunLog,
                        "carousel: card {k}'s face from the card ({} look), its last piece in {} us",
                        if light { "light" } else { "dark" },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                Err(e) => {
                    let _ = gfx.free(c, h);
                    self.load_from = Some(k + 1);
                    let _ = rp_logln!(RunLog, "carousel: card {k}'s face from the card: {e}");
                }
            }
            return true;
        }
        if self.open || self.load_from.is_some() {
            // A face half sent: whether the card is done is asked all the
            // same, so its host was used just now for as long as it
            // programs (the low voltage waits for that, R659).
            if self.saving.is_some() {
                card.log_ready();
            }
            return false;
        }
        if self.saving.is_none() {
            let face = (0..rp_ring::PAGES).find(|&k| self.dirty & 1 << k != 0);
            if let Some(k) = face.filter(|_| faces) {
                self.dirty &= !(1 << k);
                if self.faces[k].is_none() {
                    return true;
                }
                self.saving = Some((fc::Saving::new(light, k), 0));
            } else if let Some(n) = self.apps.to_card().filter(|_| apps) {
                self.apps.on_card(n, false);
                self.saving = Some((fc::Saving::new(light, fc::CARDS + n), 0));
            } else {
                return false;
            }
        }
        let may = |s: &fc::Saving| if s.card < fc::CARDS { faces } else { apps };
        let Some((mut s, longest)) = self.saving.take_if(|(s, _)| may(s)) else {
            return false;
        };
        let k = s.card;
        let app = k.checked_sub(fc::CARDS);
        // Drawn again while going out: written again from its start.
        let still = match app {
            Some(n) => self.apps.picture(n).filter(|_| !self.apps.newer(n)),
            None => self.faces[k].filter(|_| self.dirty & 1 << k == 0),
        };
        let Some(h) = still else {
            return true;
        };
        let t0 = rt::ticks();
        let r = rp_today::cardread::with(|scratch| {
            fc::save_step(card, kept, &mut s, scratch, &mut |off, w| {
                gfx.texture_words(c, h, off, Words::Read(w)).is_ok()
            })
        });
        let longest = longest.max(rt::ticks().wrapping_sub(t0));
        match (r, app) {
            (Ok(fc::Saved::Goes | fc::Saved::Waits), _) => self.saving = Some((s, longest)),
            (Ok(done), Some(n)) => {
                self.apps.on_card(n, true);
                let _ = rp_logln!(
                    RunLog,
                    "switcher: app {n}'s picture {}, its longest step {} us",
                    if done == fc::Saved::Same {
                        "is as the card has it"
                    } else {
                        "to the card"
                    },
                    longest / 13 * 4
                );
            }
            (Err(e), Some(n)) => {
                let _ = rp_logln!(RunLog, "switcher: app {n}'s picture to the card: {e}");
            }
            (Ok(fc::Saved::Done), None) => {
                let _ = rp_logln!(
                    RunLog,
                    "carousel: card {k}'s face to the card ({} look), its longest step {} us",
                    if light { "light" } else { "dark" },
                    longest / 13 * 4
                );
            }
            (Ok(fc::Saved::Same), None) => {
                let _ = rp_logln!(
                    RunLog,
                    "carousel: card {k}'s face is as the card has it: not written, its longest step {} us",
                    longest / 13 * 4
                );
            }
            (Err(e), None) => {
                let _ = rp_logln!(RunLog, "carousel: card {k}'s face to the card: {e}");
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
                let _ = rp_logln!(
                    RunLog,
                    "carousel: closed ({}), {} frames, {} us apart (mean), longest {} us; behind the scan {}, via screen 1 {}, held {}, outran plan {}, made beside a render {}; last render {:?} us, band plan {} us, whole copy {} us",
                    if self.light { "light" } else { "dark" },
                    self.frames,
                    us(self.gaps) / n,
                    us(self.worst),
                    st.behind.wrapping_sub(b),
                    st.screen1.wrapping_sub(s1),
                    st.held.wrapping_sub(h),
                    st.outran.wrapping_sub(self.outran),
                    self.besides,
                    st.last_render_us,
                    super::OptPair(gfx.render_times()),
                    super::OptPair(gfx.copy_times())
                );
                // K9: where the renders' time goes, on the die (screen 0
                // behind the scan) against SDRAM (screen 1), the run so far
                let [(d, dn), (m, mn)] = st.render_by_target;
                let _ = rp_logln!(
                    RunLog,
                    "carousel: renders so far, on the die {} us on average of {dn}, into screen 1 in SDRAM {} us of {mn}",
                    d / dn.max(1),
                    m / mn.max(1)
                );
                let k = (self.frames as usize).min(self.renders.len());
                let _ = rp_logln!(
                    RunLog,
                    "carousel: each frame's last render (ms) {:?}",
                    &self.renders[..k]
                );
                self.renders = [0; 24];
                (self.open, self.drawn) = (false, None);
                (self.beside, self.besides) = (false, 0);
                (self.frames, self.gaps, self.worst, self.last) = (0, 0, 0, None);
            }
            return false;
        };
        let beside = gfx.busy();
        if beside {
            // The next frame's quads set while the core draws this one
            // (R571: set after it, 2.5 to 4.4 ms a frame with the core
            // idle, the ring turned at 40 to 51 fps on the X51v).
            if self.beside || !self.open || self.drawn == Some(v) {
                return self.beside || self.drawn != Some(v);
            }
            if self.drawn.is_none() || !gfx.scene_beside(self.c) {
                return true;
            }
        } else if core::mem::take(&mut self.beside) {
            if gfx.scene_kept(self.c) && self.drawn.is_some() {
                return true;
            }
            self.drawn = None;
        }
        if self.refused {
            return false;
        }
        if !self.open {
            // (an opening or the look's fade ended first, slept to)
            if !gfx.planes_clear(clock) {
                return self.drawn != Some(v);
            }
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
                    let _ = rp_logln!(
                        RunLog,
                        "carousel: opened, {faces} of {} cards with their faces",
                        rp_ring::PAGES
                    );
                }
                Err(e) => {
                    let _ = rp_logln!(RunLog, "carousel: the scene refused ({e:?})");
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
        let shadow_tag = tag(2 * rp_ring::PAGES as u32 + 2);
        let cam = v.cam();
        let top = rp_ring::TOP as i32 * rp_mbx3d_render::SUB;
        let (c, glow, wash, shadow) = (self.c, self.glow, self.wash, self.shadow);
        let (faces, plain) = (&self.faces, &self.plain);
        rp_ring::scene_each(
            rp_ring::Look::of(self.light),
            &cam,
            v.spin,
            &v.places,
            &full,
            Some(&half),
            (glow_tag, wash_tag, shadow_tag),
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
                    } else if k == 2 * rp_ring::PAGES + 2 {
                        shadow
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
                let d = rp_ring::halo(&cam, v.spin, &v.places, v.focus, glow_tag)?;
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
        if beside {
            gfx.scene_made(clock);
            self.beside = true;
            self.besides += 1;
        }
        self.notes.frame = Some((v, self.light, halo.is_some()));
        self.drawn = Some(v);
        // A frame while it moves: the time since the last one (a pause
        // at rest, over 100 ms, isn't a frame's time).
        let t = rt::ticks();
        if let Some(r) = self.renders.get_mut(self.frames as usize) {
            *r = gfx
                .starts()
                .last_render_us
                .map_or(0, |u| (u / 1000).min(255) as u8);
        }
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
    if let Some(four) = painter.flat() {
        return flat_backdrop(gfx, pc, h, lit, painter, &four, n);
    }
    // The look's streaks (R542: the light look's at a quarter).
    let b = painter.backdrop();
    let look = rp_draw::frost::Streaks::of(b.light).at_strength(b.streaks);
    let mut pair = [0u32; rp_app::aurora::W];
    let mut ok = true;
    let (t0, w0) = (rt::ticks(), written(gfx));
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
    BACKDROPS.with(|b| {
        b.0 += u64::from(rt::ticks().wrapping_sub(t0));
        b.1 += written(gfx) - w0;
    });
    ok
}

/// [`backdrop_bands`] for a backdrop of one color, a kind of row at a time
/// (each as good as [`rp_app::aurora::BANDS`]` / KINDS` bands): its rows are
/// pieces of one line made once, so there is next to nothing but the
/// writing. (R1199: of the 18.0 s the backdrops took in the X51v's
/// today-0303, 4.8 were writing, the rest these same few rows worked out
/// pixel by pixel.)
#[inline(never)]
#[optimize(size)]
fn flat_backdrop(
    gfx: &mut Graphics<'static, Mmio, Vram>,
    pc: ClientId,
    h: Handle,
    lit: bool,
    painter: &mut rp_app::aurora::Painter,
    four: &[[u16; 4]; 4],
    n: usize,
) -> bool {
    use rp_app::aurora::{BANDS, H, KINDS, W};
    use rp_draw::frost;
    let b = painter.backdrop();
    let look = frost::Streaks::of(b.light).at_strength(b.streaks);
    let mut line = [0u32; frost::FLAT_LINE];
    let mut ok = true;
    let (t0, w0) = (rt::ticks(), written(gfx));
    let second = (W * H * 2) as u32;
    for _ in 0..n.div_ceil(BANDS / KINDS) {
        let Some(kind) = painter.kind() else { break };
        let [a, b, c, d] = four[kind & 3].map(u32::from);
        let rows = || (0..H).filter(|y| frost::flat_row(*y).0 == kind);
        line.as_chunks_mut().0.fill([a | b << 16, c | d << 16]);
        for y in rows() {
            let at = (y * W * 2) as u32;
            ok &= gfx.write_picture(pc, h, at, &line[..W / 2]).is_ok();
        }
        if lit {
            frost::light_flat(kind, four, look, &mut line);
            for y in rows() {
                let (at, from) = (second + (y * W * 2) as u32, frost::flat_row(y).1);
                let row = &line[from..from + W / 2];
                ok &= gfx.write_picture(pc, h, at, row).is_ok();
            }
        }
    }
    BACKDROPS.with(|b| {
        b.0 += u64::from(rt::ticks().wrapping_sub(t0));
        b.1 += written(gfx) - w0;
    });
    ok
}

/// The windows' backdrops so far: the time they took and how much of it was
/// writing them to the 2700G (ticks, R1199).
pub(super) static BACKDROPS: rt::Global<(u64, u64)> = rt::Global::new((0, 0));

/// The time every timed write to the 2700G's memory has taken (ticks).
fn written(gfx: &mut Graphics<'static, Mmio, Vram>) -> u64 {
    let t = gfx.two_d().mem().inner().times();
    t.dma.ticks + t.cpu.ticks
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
    let _ = rp_logln!(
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
/// picture in place, no second one asked (kit os-0013: a tap on
/// Hourly's graph did nothing, its new 2.3 MB picture refused for room
/// while the old one was held, the old left on screen). The rows are
/// written top down over the shown picture: only what changed (the
/// graph's mark, the hour's card) differs while they are. A page's
/// picture being drawn (R779 M3): begun by [`page_begin`], drawn one
/// band at a time by [`page_step`] (each band's rows written out as
/// soon as it is drawn, so the CPU's plane holds nothing between two
/// steps and any other use of it may come between), finished by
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
    /// Pieces cut shorter than their band (R779 M3), for the run log.
    pub(super) pieces: u16,
}

/// R779 M3 (O12c): what a row of each page (Now, Hourly, Days) took lately
/// to draw and write, in ticks ([`rp_today::row_cost`]): 0 until measured,
/// so a page's first band is drawn whole and measured.
static ROW_COST: rt::Global<[u32; 3]> = rt::Global::new([0; 3]);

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
    // ms of CPU drawing was thrown away at each NoMemory). Hourly at 32
    // bits (ARGB8888): its anti-aliased line stays smooth (at ARGB4444
    // it banded and dithered: 2026-10-31). The others at 16: nothing on
    // them needs it, and Hourly's tall picture (4.6 MB) leaves the pool
    // no room for three at 32.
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
                let _ = rp_logln!(RunLog, "page {tab}: a picture again after {n} refusals");
            }
            h
        }
        Err(e) => {
            // Once a streak (the run log is 64 KiB in the emulator,
            // 256 KiB on the card: R589's repeats filled it), the
            // count when it ends.
            let n = page_refused(tab, |n| n.saturating_add(1));
            if n == 0 {
                let _ = rp_logln!(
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
        pieces: 0,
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
    budget: Option<u32>,
) -> Option<bool> {
    let (tab, rows, wide, h) = (job.tab, job.rows, job.wide, job.h);
    let top = job.top;
    if top >= rows {
        return Some(true);
    }
    let t0 = rt::ticks();
    // R779 M3 (O12c): the band's rest, or as much of it as fits the slice
    // at the rows' measured cost; the key still folds whole bands (the
    // check's `page_key`), taken as each band begins.
    let band = rp_today::PAGE_BAND - top % rp_today::PAGE_BAND;
    let band = band.min(rows - top);
    let n = budget.map_or(band, |b| {
        rp_today::page_piece_rows(band, ROW_COST.with(|c| c[usize::from(tab.min(2))]), b)
    });
    if top % rp_today::PAGE_BAND == 0 {
        shell.page_band(tab, f, top, band);
        job.key = rp_today::frame_key(f, job.key);
    }
    if n != band || top % rp_today::PAGE_BAND != 0 {
        shell.page_patch(tab, f, rp_draw::Rect::new(0, top, W as u16, n));
    }
    // The screen recorder (R554): the band, where it goes first.
    if tap.r.live.is_none() {
        super::live::band_missed();
    } else {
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
    let t2 = rt::ticks();
    job.written = job.written.wrapping_add(t2.wrapping_sub(t1));
    ROW_COST.with(|c| {
        let k = &mut c[usize::from(tab.min(2))];
        *k = rp_today::row_cost(*k, t2.wrapping_sub(t0), n);
    });
    if n != band {
        job.pieces = job.pieces.wrapping_add(1);
    }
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
    let _ = rp_logln!(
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
    while !page_step(&mut job, gfx, pc, shell, cpu, f, tap, None)? {}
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

/// The default pack's file read a piece a pass while still, never under
/// an opening (R777: replay 6's Weather Reveal waited 1.6 s at its end
/// while its pieces were read).
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn pack_file_pass(
    still: bool,
    ls: &mut Loop<'static>,
    shell: &mut Shell,
    card: &mut Option<(crate::image::Card, u32)>,
    def_file: &mut [u8],
    maker: &mut rp_today::Maker<'static>,
) {
    // (R777) never under an opening: replay 6's Weather Reveal
    // waited 1.6 s at its end while this file's pieces were read
    // (2,182 ms in all, its glide 430 ms of that)
    if still && !ls.revealing && !shell.opening_app() && ls.def_index.is_none() && !ls.def_failed {
        if !ls.card_tried {
            ls.card_tried = true;
            *card = take_card();
        }
        let l = ls.def_load.get_or_insert(FileLoad {
            got: 0,
            part: 0,
            off: 0,
            read_us: 0,
            from_cf: false,
        });
        let t0 = rt::ticks();
        let out = &mut def_file[l.got..];
        let got = if l.from_cf {
            ls.cf
                .as_mut()
                .and_then(|(c, start)| read_chunk(c, *start, *b"RPIC0", l.part, l.off, out))
        } else {
            card.as_mut()
                .and_then(|(c, start)| read_chunk(c, *start, *b"RPIC0", l.part, l.off, out))
        };
        l.read_us += rt::ticks().wrapping_sub(t0) / 13 * 4;
        let done = match got {
            Some(0) => {
                l.part += 1;
                l.off = 0;
                l.part > 25 || l.got == def_file.len()
            }
            Some(k) => {
                l.got += k;
                l.off += k as u64;
                false
            }
            None => true,
        };
        if done {
            let (got, from_cf) = (l.got, l.from_cf);
            ls.def_index = rp_today::PackIndex::read(&def_file[..got])
                .filter(|i| i.file_len() as usize <= got);
            ls.def_failed = ls.def_index.is_none();
            ls.def_on_card = !ls.def_failed;
            maker.forget();
            let _ = rp_logln!(
                RunLog,
                "icons: the default pack {} ({got} bytes from the {} card in {} us, kept in RAM)",
                if ls.def_failed { "not usable" } else { "read" },
                if from_cf { "CF" } else { "SD" },
                l.read_us,
            );
            ls.def_load = None;
            if ls.def_failed && !from_cf {
                // Not on the SD card: the CF card, if the loader
                // left one attached.
                *ls.cf = take_cf_card();
                if ls.cf.is_some() {
                    ls.def_failed = false;
                    ls.def_load = Some(FileLoad {
                        got: 0,
                        part: 0,
                        off: 0,
                        read_us: 0,
                        from_cf: true,
                    });
                }
            }
            if ls.def_failed && NET {
                // On neither card: the PC through the dock.
                ls.relay_got = Some(0);
            }
        }
    }
}

/// `frame`, a program's screen nobody is shown (a ring page behind Today,
/// a kept app's card), composed into the kept picture, its window's
/// backdrop `key` painted first where it is another. Whether it was.
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
fn unseen_page(
    ls: &mut Loop<'static>,
    gfx: &mut Graphics<'static, Mmio, Vram>,
    pc: ClientId,
    shell: &mut Shell,
    frame: &mut Frame,
    key: Option<rp_app::aurora::Backdrop>,
) -> bool {
    let mut ok = true;
    if frame.floor_picture()
        && key != ls.window_key
        && let (Some(h), Some(b)) = (ls.window_pic, key)
    {
        ok = paint_backdrop(gfx, &mut ls.gclock, pc, (h, ls.window_lit.is_some()), b);
        ls.window_key = key;
    }
    let composed = ok
        && match gfx.compose_kept(pc, frame, &mut ls.gclock) {
            Ok(mut st) => {
                while let Step::Wait(_) = st {
                    st = gfx.poll(&mut ls.gclock);
                }
                // (the kept screen now holds one the recording doesn't have)
                if let Some(l) = ls.recording.live.as_mut() {
                    l.kept = false;
                }
                true
            }
            Err(e) => {
                let _ = rp_logln!(RunLog, "a screen behind Today not composed ({e:?})");
                false
            }
        };
    // The kept picture is this screen's now, not Today's.
    shell.kept_reused();
    composed
}

/// While the screen is still (or only the living sky moves): Hourly's
/// graph painted again for a new forecast's hours, and the pictures kept
/// made.
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn still_pass(
    still: bool,
    sky_gap: bool,
    shell: &mut Shell,
    pics: &'static rp_draw::pics::Pics<'static>,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    batch: &mut Batch,
    def_file: &mut [u8],
    maker: &mut rp_today::Maker<'static>,
) {
    if still || sky_gap {
        // A new forecast's hours: Hourly's graph painted again.
        let t0 = rt::ticks();
        if rp_today::keep_graph(shell, pics, &mut ls.graph_key) {
            ls.pages_check = true;
            let _ = rp_logln!(
                RunLog,
                "graph: Hourly's line painted again in {} us",
                rt::ticks().wrapping_sub(t0) / 13 * 4
            );
        }
        let tag = match ls.chosen {
            Some((n, _)) => n,
            None if ls.def_index.is_some() => 0,
            None => NOT_YET,
        };
        if !ls.snap_tried
            && still
            // (never read over the file while it goes out)
            && matches!(ls.snap_step, SnapStep::Idle | SnapStep::Build)
        {
            ls.snap_tried = true;
            if !ls.card_tried {
                ls.card_tried = true;
                *card = take_card();
            }
            if let Some((k, n)) = snap_read(card, ls.pack_shown, ls.look_key, ls.snap_file) {
                (ls.snap_key, ls.snap_len) = (Some(k), n);
            }
        }
        let t_pass = rt::ticks();
        let mut made = 0u32;
        let (worst, card_failed) = (&mut batch.worst, &mut batch.card_failed);
        let snap: Option<rp_today::snap::Snap<'_>> = ls
            .snap_key
            .and_then(|k| rp_today::snap::Snap::read(&ls.snap_file[..ls.snap_len], k));
        let hit = core::cell::Cell::new(false);
        let mut last_hit = false;
        // One picture a pass: a decode at size is ~70 ms on the
        // X51v (the option C run, 2026-10-31: four a pass held the
        // screen ~0.17 s), so a touch waits at most one. A kept
        // picture is a copy (~1 ms): they go in together.
        // They are made a part a pass (8 ms: beside a moving sky each kept
        // to one refresh of its own; one whole held it up to 84 ms,
        // today-0273), a card's pack's too: its packed bytes wait in the
        // default pack's spare end (`rp_today::Tail`). No room there: whole.
        let mut later = false;
        // The default pack's bytes in its memory, all it will take of it.
        let used = match (ls.def_index, ls.def_load.as_ref(), ls.relay_got) {
            (Some(i), ..) => i.file_len() as usize,
            (None, l, r) => match l.map_or(0, |l| l.got).max(r.unwrap_or(0)) {
                0 => 0,
                n => rp_today::PackIndex::read(&def_file[..n])
                    .map_or(usize::MAX, |i| i.file_len() as usize),
            },
        };
        while made < 1 || (last_hit && made < 32) {
            let def_file: &mut [u8] = &mut *def_file;
            let tail = &mut ls.tail;
            hit.set(false);
            let k = ls.keeper.step(shell, pics, tag, |size, i, p| {
                // kept made (R706): straight into the store
                if let Some(s) = snap
                    && let Some((w, h, px)) = s.get(size, i)
                    && let Some(pic) = p.alloc(w, h)
                {
                    if p.write(pic, |o| rp_today::snap::copy_into(px, o)) {
                        hit.set(true);
                        return rp_today::Made::Pic(pic);
                    }
                    p.free(pic);
                }
                let mut pic = rp_today::Made::None;
                if let Some((n, idx)) = ls.chosen
                    && !*card_failed
                {
                    let buf = &mut *ls.stream_buf;
                    let mut read = |off: u64, out: &mut [u8]| {
                        let stem = [b'R', b'P', b'I', b'C', b'0' + n];
                        card.as_mut()
                            .is_some_and(|(c, start)| read_span(c, *start, stem, off, out))
                    };
                    let read_failed = core::cell::Cell::new(false);
                    let came = match maker.needs(n, &idx, i) {
                        Some(b) => tail.bring(n, b, def_file, used, &mut read),
                        None => rp_today::Brought::In,
                    };
                    match came {
                        rp_today::Brought::In => {
                            let file: &[u8] = def_file;
                            let bytes = |b| tail.bytes(b, file);
                            pic = maker.make_part(n, &idx, size, i, p, bytes, &mut || {
                                rt::ticks().wrapping_sub(t_pass) < 26_000
                            });
                        }
                        rp_today::Brought::More => return rp_today::Made::Later,
                        rp_today::Brought::Failed => read_failed.set(true),
                        rp_today::Brought::NoRoom => {
                            pic = maker
                                .make(n, &idx, size, i, p, |b| {
                                    let got = buf.get_mut(..b.len as usize).and_then(|out| {
                                        read(u64::from(b.off), out).then_some(&*out)
                                    });
                                    read_failed.set(got.is_none());
                                    got
                                })
                                .into();
                        }
                    }
                    // The card gone mid-run: the rest from the
                    // default file, quietly. Only a read that
                    // failed says so: a full store (the old picture
                    // still in its slot until the keeper frees it)
                    // was taken for a gone card, and every pick
                    // showed the default pack's pictures (run,
                    // 2026-10-31).
                    *card_failed |= read_failed.get();
                }
                if pic == rp_today::Made::None
                    && (ls.chosen.is_none() || *card_failed)
                    && let Some(idx) = ls.def_index
                {
                    let file = |b: rp_today::Big| {
                        def_file.get(b.off as usize..(b.off as usize).checked_add(b.len as usize)?)
                    };
                    pic = maker.make_part(0, &idx, size, i, p, file, &mut || {
                        rt::ticks().wrapping_sub(t_pass) < 26_000
                    });
                }
                let (a, b) = maker.last;
                if matches!(pic, rp_today::Made::Pic(_)) && a + b > worst.0 + worst.1 {
                    *worst = (a, b);
                }
                pic
            });
            if k == rp_today::Kept::Idle {
                // (one part way made that nothing shows any more)
                maker.give_up(pics);
                ls.tail.coming = false;
                break;
            }
            if k == rp_today::Kept::Later {
                later = true;
                break;
            }
            made += 1;
            last_hit = hit.get();
            if last_hit {
                batch.kept += 1;
            }
            match k {
                rp_today::Kept::Made(..) => batch.made += 1,
                rp_today::Kept::Missing(..) => batch.missing += 1,
                _ => {}
            }
        }
        let spent = rt::ticks().wrapping_sub(t_pass) / 13 * 4;
        if made > 0 || later {
            ls.pages_check |= made > 0;
            batch.us += spent;
            batch.passes += 1;
            batch.held = batch.held.max(spent);
        } else if batch.passes > 0 {
            // The batch done (the store holds what the screens
            // show): one line for it, not one a pass (a line a
            // pass filled the 64 KiB log, emu-today 2026-10-31).
            if batch.made > 0 || batch.missing > 0 {
                let _ = rp_logln!(
                    RunLog,
                    "icons: {} made, {} missing in {} passes, {} us (slowest {} us: inflate {}, shrink {}; {} inflates; {} of {} slots); the longest pass {} us{}",
                    batch.made,
                    batch.missing,
                    batch.passes,
                    batch.us,
                    batch.worst.0 + batch.worst.1,
                    batch.worst.0,
                    batch.worst.1,
                    maker.inflates,
                    pics.used(),
                    pics.slots(),
                    batch.held,
                    if batch.card_failed {
                        "; the card failed, the rest from the default"
                    } else {
                        ""
                    },
                );
                cards_line(shell, pics);
            }
            // Some made the long way: what the screens show kept
            // made for the next start (R706), written a piece a
            // pass while still.
            if batch.made > batch.kept && matches!(ls.snap_step, SnapStep::Idle) {
                ls.snap_step = SnapStep::Build;
            }
            *batch = Batch::default();
        }
    }
}

/// The pages' program opened behind Today at ring face `k`, for its card:
/// whether it is held there, and why not (1 no file, 2 not laid out, 3 made
/// for another shell). On its own for its frame: an opening is large.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn face_open(
    shell: &mut Shell,
    coming: Option<&mut rp_today::program::Coming>,
    card: &mut Option<(crate::image::Card, u32)>,
    bufs: (&mut [u8], &mut [u8]),
    (stem, k): ([u8; 5], usize),
) -> (bool, u8) {
    // Read and laid out as an app's opening is (nothing
    // is pressed: Today is still).
    let pi = usize::from(rp_app::system::PAGES);
    let came = match coming {
        Some(coming) => rooms::place(
            shell,
            (pi, pack_read(pi, stem)),
            coming,
            card,
            (&mut *bufs.0, &mut *bufs.1),
        ),
        None => rooms::Came::none(),
    };
    let loaded = came.placed;
    let mut opening = rp_app::Opening::new(shell.today_days());
    opening.intent = rp_app::INTENT_PAGE + (k - 1) as u8;
    opening.system = shell.system();
    let mut why = match &loaded {
        None => 1u8,
        Some(Err(_)) => 2,
        Some(Ok(_)) => 0,
    };
    let held = match loaded {
        Some(Ok(placed)) => {
            if !walled::open(pi, placed, &mut opening) {
                opening_fault();
                opening.program = None;
            }
            if opening.layout != opening.theirs {
                why = 3;
            }
            opening.program.take().is_some_and(|p| shell.hold_behind(p))
        }
        _ => false,
    };
    (held, why)
}

/// A Reveal ended, `done` commits by now: its line in the log. A frame of
/// its own, off [`plane_pass`]'s.
#[inline(never)]
fn reveal_done(ls: &mut Loop<'static>, done: u32, now_ms: u64) {
    let n = done - ls.reveal_c0;
    let ms = now_ms - ls.reveal_t0;
    // (the pace from the glide's first commit to its last:
    // os-0033 on the X51v counted 1.4 s waiting on a card
    // answer after the glide into its "~6 fps")
    let glide: u32 = ls.reveal_gaps[..ls.reveal_n].iter().sum();
    let _ = rp_logln!(
        RunLog,
        "open: {now_ms} ms, Reveal done: {n} commits in {ms} ms, the glide's {} at ~{} fps, the app on its own planes",
        ls.reveal_n + 1,
        ls.reveal_n as u64 * 1_000_000 / u64::from(glide.max(1))
    );
    reveal_line(
        ls.reveal_t0,
        &mut ls.reveal_gaps[..ls.reveal_n],
        ls.reveal_cpu,
        ls.reveal_split,
    );
    let n = ls.reveal_eng[6].max(1);
    let _ = rp_logln!(
        RunLog,
        "open: the Reveal's {} frames on the 2D renderer, each on average: engine {} us, waited {} us, {} rectangles, {} px copied, {} blended, {} converted (R777)",
        ls.reveal_eng[6],
        ls.reveal_eng[0] / n,
        ls.reveal_eng[1] / n,
        ls.reveal_eng[2] / n,
        ls.reveal_eng[3] / n,
        ls.reveal_eng[4] / n,
        ls.reveal_eng[5] / n
    );
}

/// A Reveal begins, `done` commits by now: its counts from nothing.
#[inline(never)]
fn reveal_begin(ls: &mut Loop<'static>, done: u32, now_ms: u64) {
    ls.opens += 1;
    let opens = ls.opens;
    ls.revealing = true;
    ls.reveal_t0 = now_ms;
    ls.reveal_c0 = done;
    ls.reveal_started = false;
    (ls.reveal_n, ls.reveal_last, ls.reveal_cpu) = (0, 0, (0, 0, 0));
    (ls.reveal_staged, ls.reveal_split, ls.reveal_eng) = (0, (0, 0), [0; 8]);
    ls.reveal_done = ls.reveal_c0;
    ls.trace_n = 0;
    ls.trace_end = None;
    ls.trace_on = true;
    ls.trace_tail = 30;
    let _ = rp_logln!(
        RunLog,
        "open {opens}: Reveal, the page gliding on its layer, screen 0 inside the window"
    );
}

/// One more commit of a Reveal, the `done`th: its time kept.
#[inline(never)]
fn reveal_tick(ls: &mut Loop<'static>, done: u32) {
    ls.reveal_done = done;
    let t = rt::ticks();
    if ls.reveal_staged != 0 {
        ls.reveal_split.0 = ls
            .reveal_split
            .0
            .saturating_add(t.wrapping_sub(ls.reveal_staged) / 13 * 4);
        ls.reveal_staged = 0;
    }
    if ls.reveal_last != 0 && ls.reveal_n < ls.reveal_gaps.len() {
        ls.reveal_gaps[ls.reveal_n] = t.wrapping_sub(ls.reveal_last) / 13 * 4;
        ls.reveal_n += 1;
    }
    ls.reveal_last = t;
}

/// The page being made ahead, its next band. A frame of its own: the job is
/// taken out and put back whole.
#[inline(never)]
#[expect(clippy::too_many_arguments, reason = "the pass's own parts, lent on")]
fn page_ahead(
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    pc: rp_graphics::ClientId,
    shell: &mut Shell,
    cpu: &mut rp_gfx::render::CpuRenderer<'_>,
    frame: &mut Frame,
    ls: &mut Loop<'static>,
    card: &mut Option<(crate::image::Card, u32)>,
    pics: &'static rp_draw::pics::Pics<'static>,
    now_ms: u64,
    pages: &mut [Option<(rp_graphics::Handle, u32)>; 3],
) {
    if let Some((mut job, i, t0, light)) = ls.page_job.take() {
        let pass0 = rt::ticks();
        if pages[i].is_some() {
            let _ = gfx.free_picture(pc, job.h);
        } else {
            match page_step(
                &mut job,
                gfx,
                pc,
                shell,
                cpu,
                frame,
                &mut RecTap {
                    r: &mut *ls.recording,
                    card: &mut *card,
                    pics,
                    now: now_ms,
                    streaks: ls.window_lit.is_some(),
                },
                Some(rp_today::SLICE_TICKS),
            ) {
                Some(true) => {
                    pages[i] = page_end(&job, shell);
                    ls.page_light[i] = (light == shell.light()).then_some(light);
                    ls.pages_lent &= !(1 << i);
                    let _ = rp_logln!(
                        RunLog,
                        "page {i}: made again ahead while still, a piece a pass ({} cut to the slice), {} us from its start",
                        job.pieces,
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                Some(false) => ls.page_job = Some((job, i, t0, light)),
                None => {
                    ls.no_room[i] = Some((page_key(shell, frame, job.tab), gfx.pool_room()));
                }
            }
        }
        let us = rt::ticks().wrapping_sub(pass0) / 13 * 4;
        ls.page_ahead_us = (
            ls.page_ahead_us.0.saturating_add(us),
            ls.page_ahead_us.1.max(us),
        );
    }
}

/// The faces kept on the card, opened, at the first quiet moment; `None`:
/// none there. (Its reading's room is on the stack: apart, so that it isn't
/// in [`plane_pass`]'s frame at every pass.)
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn kept_faces(c: &mut crate::image::Card, start: u32) -> Option<rp_today::facecard::Kept> {
    rp_today::cardread::with(|s| rp_today::facecard::open(c, start, rp_drawn_by::STAMP, s))
        .map_err(|e| {
            let _ = rp_logln!(RunLog, "carousel: no faces on the card ({e})");
        })
        .ok()
}

/// The plane path: the page layer shown, handed off and taken down, its
/// pages made and lent, once the pages it needs are ready (or the layer
/// goes down).
#[inline(never)]
// steering only (the pixels are the renderers', at full speed): built
// small to keep rp-today in its 2,916,352 B (R898, R899)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn plane_pass(
    pc: Option<rp_graphics::ClientId>,
    pages_ready: bool,
    layer_down: bool,
    want_refused: bool,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    ls: &mut Loop<'static>,
    shell: &mut Shell,
    now_ms: u64,
    pen_down: bool,
    pages: &mut [Option<(rp_graphics::Handle, u32)>; 3],
    cpu: &mut rp_gfx::render::CpuRenderer<'_>,
    frame: &mut Frame,
    card: &mut Option<(crate::image::Card, u32)>,
    pics: &'static rp_draw::pics::Pics<'static>,
    commit: &mut Option<(Option<rp_graphics::LayerState>, bool, bool)>,
) {
    if let Some(pc) = pc.filter(|_| pages_ready || layer_down || want_refused) {
        if !gfx.busy() && !gfx.commit_pending() {
            if gfx.aside_held() {
                // A frame composed aside (none of ours now): the
                // screen takes it.
                let _ = gfx.show_aside(pc, None);
                ls.shown_tab = None;
            } else {
                // Reveal (R470): its first refresh is the hand-off
                // below (the page onto its layer with screen 0's
                // first frame, one commit); each refresh after it
                // one commit too (the moves, below). Counted here.
                if shell.gliding() && !ls.revealing {
                    reveal_begin(ls, gfx.commits().done, now_ms);
                } else if ls.revealing
                    && !shell.gliding()
                    // (no page on the layer any more: no commit will carry
                    // the frames a Reveal holds back, so it ends now)
                    && (!shell.needs_frame() || shell.page_layer().is_none())
                {
                    reveal_done(ls, gfx.commits().done, now_ms);
                    ls.revealing = false;
                }
                // (R777) each commit the engine finished while the
                // window glides, timed (a pass stages many; the
                // latest wins)
                if ls.revealing && shell.gliding() && gfx.commits().done != ls.reveal_done {
                    reveal_tick(ls, gfx.commits().done);
                }
                let want = shell.page_layer();
                let still = !(shell.animating() || pen_down);
                if want.map(|v| v.tab) != ls.shown_tab {
                    // The picture as built: nothing is checked or
                    // drawn on the tap (the first device run: 40-70
                    // ms of CPU here); checks run while still.
                    if let Some(v) = want {
                        // A page made in the other look is made
                        // again first (~110 ms once, only when the
                        // ahead-of-time rebuild hasn't reached it):
                        // never shown light in the dark look or the
                        // other way (run r184s3c).
                        let i = usize::from(v.tab);
                        if pages[i].is_some() && ls.page_light[i] != Some(shell.light()) {
                            let t0 = rt::ticks();
                            if let Some((h, _)) = pages[i].take() {
                                let _ = gfx.free_picture(pc, h);
                            }
                            pages[i] = build_page(
                                gfx,
                                pc,
                                shell,
                                cpu,
                                frame,
                                v.tab,
                                &mut RecTap {
                                    r: &mut *ls.recording,
                                    card: &mut *card,
                                    pics,
                                    now: now_ms,
                                    streaks: ls.window_lit.is_some(),
                                },
                            );
                            ls.page_light[i] = Some(shell.light());
                            let _ = rp_logln!(
                                RunLog,
                                "page {i}: made again in the look shown before it was handed over ({} us)",
                                rt::ticks().wrapping_sub(t0) / 13 * 4
                            );
                        }
                        if let Some((h, _)) = pages[i] {
                            *commit = Some((Some(page_state(h, v)), false, true));
                            ls.shown_tab = Some(v.tab);
                        } else {
                            // Its page not held (lent, no room to
                            // make it): the layer down and the
                            // pages drawn on screen 0, never the
                            // old page left showing over it
                            // (os-0016's first photo: Now over
                            // Radar's map)
                            if ls.shown_tab.is_some() {
                                *commit = Some((None, false, true));
                                ls.shown_tab = None;
                            }
                            ls.planes_lost = true;
                            shell.use_planes(false);
                            let _ = rp_logln!(
                                RunLog,
                                "plane path: off, page {i} not held (no room): the pages on screen 0"
                            );
                        }
                    } else {
                        *commit = Some((None, false, true));
                        ls.shown_tab = None;
                    }
                    ls.pages_check = true;
                } else if let Some(v) = want
                    && ls.retire.is_none()
                    && pages[usize::from(v.tab)].is_some()
                    && ls.page_light[usize::from(v.tab)] != Some(shell.light())
                {
                    // The look changed under the page on the layer
                    // (Auto at sunrise or sunset, or the dock's
                    // settings arriving: the X51v's run today-0065,
                    // 2026-11-08, the relay's settings turned the
                    // look dark and the chrome went dark 84 ms
                    // before the light page was made again): the
                    // page made again now and swapped in with the
                    // chrome's frame, one commit, the old picture
                    // given back after it (R185's class).
                    let i = usize::from(v.tab);
                    let t0 = rt::ticks();
                    let old = pages[i].take();
                    let old_light = ls.page_light[i];
                    pages[i] = build_page(
                        gfx,
                        pc,
                        shell,
                        cpu,
                        frame,
                        v.tab,
                        &mut RecTap {
                            r: &mut *ls.recording,
                            card: &mut *card,
                            pics,
                            now: now_ms,
                            streaks: ls.window_lit.is_some(),
                        },
                    );
                    ls.page_light[i] = Some(shell.light());
                    if let Some((h, _)) = pages[i] {
                        *commit = Some((Some(page_state(h, v)), false, true));
                        ls.retire = old.map(|(h, _)| h);
                        let _ = rp_logln!(
                            RunLog,
                            "page {i}: made again in the look shown under the layer, one commit with the chrome ({} us)",
                            rt::ticks().wrapping_sub(t0) / 13 * 4
                        );
                    } else {
                        pages[i] = old;
                        ls.page_light[i] = old_light;
                    }
                    ls.pages_check = true;
                } else if want.is_some() && shell.needs_frame() && still {
                    // Something changed on screen: the pictures are
                    // checked once it is still.
                    ls.pages_check = true;
                }
            }
        }
        // Moves: the window follows (staged; the latest wins).
        if commit.is_none() {
            if let Some(v) = shell.page_layer()
                && ls.shown_tab == Some(v.tab)
                && let Some((h, _)) = pages[usize::from(v.tab)]
            {
                let st = page_state(h, v);
                if ls.revealing {
                    // Reveal (R470): the window's new edge and the
                    // gliding band drawn on screen 0 and the page's
                    // window in one commit, so they move as one (a
                    // busy engine: both wait a pass).
                    if shell.needs_frame() && !gfx.busy() {
                        *commit = Some((Some(st), false, true));
                        if shell.gliding() && ls.reveal_staged == 0 {
                            let t = rt::ticks();
                            if ls.reveal_last != 0 {
                                ls.reveal_split.1 = ls
                                    .reveal_split
                                    .1
                                    .saturating_add(t.wrapping_sub(ls.reveal_last) / 13 * 4);
                            }
                            ls.reveal_staged = t;
                        }
                    }
                } else if gfx.layer().map(|l| l.win) != Some(st.win) {
                    let _ = gfx.move_layer(pc, st.win);
                }
            }
        }
        // Hourly's hour picked: the shown picture patched in place
        // at once, the pen still down (R698): never the whole page.
        if ls.shown_tab == Some(1)
            && commit.is_none()
            && !gfx.busy()
            && !gfx.commit_pending()
            && let Some((h, key)) = pages[1]
            && let Some(k) = patch_hourly(gfx, pc, shell, cpu, frame, h, key)
        {
            pages[1] = Some((h, k));
        }
        // Ahead of need, while still: a page not shown whose draw
        // list changed (the clock's minute) is rebuilt, one a pass,
        // so opening or turning to it never waits for a build. (Not
        // while the living sky moves: a page's build holds the CPU
        // ~110 ms, the sky stopping 3-4 steps, the run of
        // 2026-11-01, today-0048. A page out of date is built when
        // the app first hands over to it, above.) The headset's
        // chime playing (R712): its frames go 100 ms ahead from this
        // loop, so no optional job that holds the CPU longer runs
        // under it (kit os-0019: Today composed ahead for 911 ms of
        // CPU as TEST was pressed, the chime cut up). Each waits for
        // the chime's end, a second at most.
        let hs_due = sound::bt(|bt| bt.is_some_and(|b| b.hs.is_some()));
        // So does a film playing (R1253): on the X51v (2026-12-31) page 0
        // made again and Today composed ahead took 1.0 of its 20 s of CPU,
        // its pictures late. Its pause or its end lets them go on.
        let film = film::playing();
        // (A list on the screen has its rows drawn first, R813: its frame
        // is in `frame`, which every job here writes over. Home's pages
        // ahead before one drag and Today before the next had left Music's
        // rows never drawn, its drags at 26-28 fps, today-0099.)
        if ls.pages_check
            && !ls.dials_due
            && !ls.rows_cold
            && !hs_due
            && !film
            && commit.is_none()
            && now_ms.saturating_sub(ls.input_ms) >= HANDS_OFF_MS
            && !shell.animating()
            && !pen_down
            && !shell.needs_frame()
            && !gfx.busy()
            && !gfx.commit_pending()
            && !gfx.aside_held()
        {
            // The page shown is replaced only while it is on the
            // layer and no replaced picture still waits to go back:
            // otherwise its new picture had nowhere to go and was
            // lost (today-0036: with the place menu open, each pass
            // built one and kept none, until the pool ran out).
            // The page being made ahead: its next band (none made
            // here if the shown path made the page meanwhile).
            let stepped = ls.page_job.is_some();
            page_ahead(gfx, pc, shell, cpu, frame, ls, card, pics, now_ms, pages);
            let layer_on = shell.page_layer().is_some();
            let radar_open =
                shell.weather_page().0 >= 3 && matches!(shell.screen(), rp_shell::Screen::Weather);
            let stale = if stepped {
                None
            } else {
                (0..3u8).find(|&t| {
                    let i = usize::from(t);
                    let shown_now = Some(t) == ls.shown_tab;
                    // Lent to the radar or to an open app's list
                    // (R559): made again only once neither needs it.
                    let lent = ls.pages_lent & 1 << t != 0
                        && pages[i].is_none()
                        && !radar_open
                        && matches!(
                            shell.screen(),
                            rp_shell::Screen::Today | rp_shell::Screen::Weather
                        );
                    if (shown_now && !(layer_on && ls.retire.is_none()))
                        || !(lent || pages[i].is_some())
                    {
                        return false;
                    }
                    let key = page_key(shell, frame, t);
                    ls.no_room[i] != Some((key, gfx.pool_room()))
                        && (lent || pages[i].is_some_and(|(_, k)| k != key))
                })
            };
            match stale {
                // The page shown: a new picture, swapped in by a
                // commit, the old one given back after it.
                Some(t) if Some(t) == ls.shown_tab => {
                    let i = usize::from(t);
                    let old = pages[i].take();
                    let old_light = ls.page_light[i];
                    pages[i] = build_page(
                        gfx,
                        pc,
                        shell,
                        cpu,
                        frame,
                        t,
                        &mut RecTap {
                            r: &mut *ls.recording,
                            card: &mut *card,
                            pics,
                            now: now_ms,
                            streaks: ls.window_lit.is_some(),
                        },
                    );
                    ls.page_light[i] = Some(shell.light());
                    match (pages[i], shell.page_layer()) {
                        (Some((h, _)), Some(v)) => {
                            *commit = Some((Some(page_state(h, v)), false, true));
                            ls.retire = old.map(|(h, _)| h);
                        }
                        // Not shown after all: the new one goes back.
                        (Some((h, _)), None) => {
                            let _ = gfx.free_picture(pc, h);
                            pages[i] = old;
                            ls.page_light[i] = old_light;
                        }
                        // No room for a second picture: the page
                        // drawn again into the shown one, in place.
                        (None, _) => {
                            let again = old.and_then(|(h, _)| {
                                build_page_into(
                                    gfx,
                                    pc,
                                    shell,
                                    cpu,
                                    frame,
                                    t,
                                    &mut RecTap {
                                        r: &mut *ls.recording,
                                        card: &mut *card,
                                        pics,
                                        now: now_ms,
                                        streaks: ls.window_lit.is_some(),
                                    },
                                    Some(h),
                                )
                            });
                            if again.is_some() {
                                pages[i] = again;
                            } else {
                                ls.no_room[i] = Some((page_key(shell, frame, t), gfx.pool_room()));
                                pages[i] = old;
                                ls.page_light[i] = old_light;
                            }
                        }
                    }
                }
                // Another page: begun now, made a band a pass
                // (above), missing meanwhile (the lent mark: the
                // shown path makes it at once if it's wanted).
                Some(t) => {
                    let i = usize::from(t);
                    if let Some((h, _)) = pages[i].take() {
                        let _ = gfx.free_picture(pc, h);
                    }
                    ls.pages_lent |= 1 << i;
                    ls.page_job =
                        page_begin(gfx, pc, t, None).map(|j| (j, i, rt::ticks(), shell.light()));
                    if ls.page_job.is_none() {
                        ls.no_room[i] = Some((page_key(shell, frame, t), gfx.pool_room()));
                    }
                }
                None => ls.pages_check = stepped,
            }
        }
        // Today composed ahead into its kept picture while another
        // screen is up and still for a second, when Today's list no
        // longer matches the kept one (a look switch, a new minute),
        // so a return finds it drawn (the ruling of 2026-11-12 on
        // R191, the app-ahead pattern above; run today-0139: kept
        // light, back dark, half the screen drawn).
        if shell.screen() == rp_shell::Screen::Today
            || shell.animating()
            || pen_down
            || shell.needs_frame()
        {
            ls.away_quiet_since = now_ms;
        }
        if shell.screen() == rp_shell::Screen::Today {
            ls.ahead_for = None;
        }
        let ahead_key = (now_ms / 60_000, shell.light());
        if ls.ahead_for != Some(ahead_key)
            && !ls.rows_cold
            && !sound::bt(|bt| bt.is_some_and(|b| b.hs.is_some()))
            && !film
            && now_ms.saturating_sub(ls.away_quiet_since) >= 1000
            && commit.is_none()
            && !ls.revealing
            && !gfx.busy()
            && !gfx.commit_pending()
            && !gfx.aside_held()
        {
            ls.away_quiet_since = now_ms;
            ls.ahead_for = Some(ahead_key);
            let t0 = rt::ticks();
            if shell.today_ahead(frame) == Some(false) {
                match gfx.compose_kept(pc, frame, &mut ls.gclock) {
                    Ok(_) => {
                        rec_frame_to(
                            &mut *ls.recording,
                            card,
                            frame,
                            pics,
                            rp_capture::event::KEPT_NEXT,
                            &[],
                            now_ms,
                        );
                        if let Some(l) = ls.recording.live.as_mut() {
                            l.kept = true;
                        }
                        shell.today_composed(frame);
                        let _ = rp_logln!(
                            RunLog,
                            "today: composed ahead into its kept picture at {now_ms} ms ({} us of CPU)",
                            rt::ticks().wrapping_sub(t0) / 13 * 4
                        );
                    }
                    Err(e) => {
                        let _ = rp_logln!(RunLog, "today: not composed ahead ({e:?})");
                    }
                }
            }
            frame.clear();
        }
        // The ring's pages drawn behind Today for their faces
        // (R504, [`Warm`]): every face there before the ring first
        // lifts, and again after a game took the 2700G.
        if let Some(r) = ls.ring3d.as_mut() {
            r.check_memory(gfx);
            if ls.warm.epoch != r.epoch {
                (ls.warm.epoch, ls.warm.failed) = (r.epoch, 0);
            }
            let today_still = shell.screen() == rp_shell::Screen::Today
                && shell.carousel_view().is_none()
                && shell.switcher().is_none()
                && !shell.animating()
                && !pen_down
                // The living sky's own steps are not activity
                // (R504: the run os-0009, overcast, drew a frame
                // every 133 ms, Today never still for the second
                // the faces wait for: one face in 22 minutes, the
                // rest plain colors).
                && (!shell.needs_frame() || shell.only_sky_changed())
                && commit.is_none()
                && !ls.revealing;
            if !today_still {
                ls.warm.still_since = now_ms;
            }
            // (an open app's picture goes to the card on any still page: from
            // app to app Today may never be up)
            let still = today_still
                || (shell.carousel_view().is_none()
                    && shell.switcher().is_none()
                    && !shell.animating()
                    && !pen_down
                    && !shell.needs_frame()
                    && commit.is_none()
                    && !ls.revealing
                    && !gfx.plane_lent());
            if !still {
                ls.warm.any_since = now_ms;
            }
            let idle = !gfx.busy() && !gfx.commit_pending() && !gfx.aside_held();
            let quiet = now_ms.saturating_sub(ls.warm.still_since) >= 1000;
            // The faces kept on the card brought back first (at the
            // start, after a game, at a look switch), those drawn
            // since written out while Today is still (R504).
            let mut carded = false;
            // (never under a movement: a piece is 32 KiB read, a
            // few ms, and a frame's whole budget is 16.7, R777)
            if idle && ls.warm.card.is_none() && !shell.animating() && !pen_down {
                if !ls.card_tried {
                    ls.card_tried = true;
                    *card = take_card();
                }
                if let Some((c, start)) = card.as_mut().filter(|_| !super::visiting()) {
                    rp_hal_x51v::cardsink::settle_sd();
                    let fc = ls.face_card.get_or_insert_with(|| kept_faces(c, *start));
                    if let Some(kept) = fc.as_mut() {
                        // (not under a film: its frames want that room)
                        if gfx.plane_lent() {
                            r.apps.ask_again();
                        }
                        let back = r.card_back(shell).filter(|_| !gfx.plane_lent());
                        let apps = r.apps.hurried()
                            || (still && now_ms.saturating_sub(ls.warm.any_since) >= 1000);
                        let save = (today_still && quiet, apps);
                        carded = r.card_work(gfx, c, kept, save, back);
                    }
                }
            }
            let loading = r.load_from.is_some() || r.loading.is_some();
            match ls.warm.card {
                None if today_still
                    && idle
                    && quiet
                    && !carded
                    && !loading
                    && shell.can_hold_behind() =>
                {
                    if let Some(k) = face_due(r, ls.warm.failed, shell) {
                        let t0 = rt::ticks();
                        let (_, stem) =
                            rp_today::program::PROGRAMS[usize::from(rp_app::system::PAGES)];
                        if !ls.card_tried {
                            ls.card_tried = true;
                            *card = take_card();
                        }
                        let (held, why) = face_open(
                            shell,
                            ls.coming.as_deref_mut(),
                            card,
                            (&mut *ls.game_file, &mut *ls.prog_scratch),
                            (stem, k),
                        );
                        if held {
                            ls.warm.card = Some((k, now_ms));
                            (ls.warm.at, ls.warm.quiet) = (Face::Asks, 0);
                            // Drawn once now, so what it shows asks
                            // for its files and pictures.
                            let _ = shell.behind_frame(frame);
                            frame.clear();
                        } else {
                            ls.warm.failed |= 1 << k;
                        }
                        carousel_line(k, held, why, rt::ticks().wrapping_sub(t0) / 13 * 4);
                    } else if let Some(n) = r.card_due(shell) {
                        // Every face there: an open app's card for the
                        // task switcher (R479).
                        let t0 = rt::ticks();
                        let done = shell
                            .kept_frame(n, frame)
                            .is_some_and(|key| unseen_page(ls, gfx, pc, shell, frame, key));
                        frame.clear();
                        let done = done
                            && ls.ring3d.as_mut().is_some_and(|r| {
                                r.card_taken(
                                    gfx,
                                    n,
                                    cards::From::Screen(rp_graphics::Shot::Kept),
                                    &mut ls.gclock,
                                )
                            });
                        if !done && let Some(r) = ls.ring3d.as_mut() {
                            r.card_failed(n);
                        }
                        let _ = rp_logln!(
                            RunLog,
                            "switcher: app {n}'s card {} behind Today in {} us",
                            if done { "drawn" } else { "not drawn" },
                            rt::ticks().wrapping_sub(t0) / 13 * 4
                        );
                    }
                }
                // (something else came up: drawn again once Today is still)
                Some(_) if !today_still => {
                    if matches!(ls.warm.at, Face::Drawn(_)) {
                        ls.warm.at = Face::Asks;
                    }
                }
                Some((k, since))
                    if idle
                        && ls.warm.at == Face::Asks
                        && ((ls.warm.quiet >= 2 && !shell.behind_asking())
                            || now_ms.saturating_sub(since) >= WARM_CAP_MS) =>
                {
                    let t0 = rt::ticks();
                    let composed = shell.behind_frame(frame) && {
                        let key = shell.behind_backdrop_key();
                        unseen_page(ls, gfx, pc, shell, frame, key)
                    };
                    frame.clear();
                    let drawn = gfx.kept_number().filter(|_| composed);
                    if let Some(n) = drawn {
                        ls.warm.at = Face::Drawn(n);
                    } else {
                        ls.warm.at = Face::Over;
                        ls.warm.failed |= 1 << k;
                    }
                    let (what, whose) = match k.checked_sub(rp_ring::PAGES) {
                        Some(n) => ("switcher: app", (n, "empty window")),
                        None => ("carousel: card", (k, "face")),
                    };
                    let _ = rp_logln!(
                        RunLog,
                        "{what} {}'s {} drawn behind Today {} ms after its page was held{}, in {} us",
                        whose.0,
                        whose.1,
                        now_ms.saturating_sub(since),
                        if now_ms.saturating_sub(since) >= WARM_CAP_MS {
                            " (its questions not all answered)"
                        } else {
                            ""
                        },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                // The face halved from it, a pass of its own: only while its
                // page is what the kept picture holds (Today kept there
                // meanwhile, or a new wallpaper: drawn again, not failed).
                Some((k, _)) if idle && matches!(ls.warm.at, Face::Drawn(_)) => {
                    if gfx.kept_number().map(Face::Drawn) != Some(ls.warm.at) {
                        ls.warm.at = Face::Asks;
                        let _ = rp_logln!(
                            RunLog,
                            "carousel: card {k}'s page gone from the kept picture before its face was taken: drawn again"
                        );
                    } else {
                        let taken = match k.checked_sub(rp_ring::PAGES) {
                            Some(n) => r.empty_taken(gfx, n, &mut ls.gclock),
                            None => r.take_face(gfx, k, rp_graphics::Shot::Kept, &mut ls.gclock),
                        };
                        if !taken {
                            ls.warm.failed |= 1 << k;
                        }
                        ls.warm.at = Face::Over;
                    }
                }
                // The same program turned to the next page that wants one
                // (not while faces are to come from the card first: a look
                // switched), or let go.
                Some(_) if idle && ls.warm.at == Face::Over => {
                    let t0 = rt::ticks();
                    let next = face_due(r, ls.warm.failed, shell).filter(|_| !loading);
                    ls.warm.card = None;
                    match next {
                        Some(k) if shell.turn_behind(rp_app::INTENT_PAGE + (k - 1) as u8) => {
                            ls.warm.card = Some((k, now_ms));
                            (ls.warm.at, ls.warm.quiet) = (Face::Asks, 0);
                            // (drawn once, so what it shows asks for its files)
                            let _ = shell.behind_frame(frame);
                            frame.clear();
                            let _ = rp_logln!(
                                RunLog,
                                "carousel: the page behind Today turned to card {k}'s in {} us",
                                rt::ticks().wrapping_sub(t0) / 13 * 4
                            );
                        }
                        // (it would not turn: that page is opened afresh)
                        Some(_) => {}
                        None => {
                            shell.drop_behind();
                        }
                    }
                }
                _ => {}
            }
        }
        // A replaced picture goes back once nothing shows it.
        if let Some(h) = ls.retire
            && !gfx.commit_pending()
            && gfx.free_picture(pc, h).is_ok()
        {
            ls.retire = None;
        }
    }
}
