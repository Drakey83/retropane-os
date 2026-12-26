//! The task switcher's cards (R479, docs/design/multitasking.md): each open
//! app's picture, halved by the 2700G from the screen as the app is left,
//! and the stack of them drawn as one 3D scene.
//!
//! Rule 0: Android and iOS keep a stored screenshot a task and decode it as
//! the switcher opens; Vista's Flip 3D drew every window live. Ours takes
//! the picture from the screen already drawn (no app asked, no CPU work)
//! and the 3D core moves it: a frame of the switcher is a few quads.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_shell::switcher::{APPS as WARM, Card, Switcher};

/// The quads a frame sets at most: every app's card and the glow.
const SLOTS: usize = WARM + 1;

/// What an app's picture is halved from.
#[derive(Clone, Copy)]
pub(super) enum From {
    /// A screen, the app's on it now.
    Screen(rp_graphics::Shot),
    /// The screen kept whole as the app was left ([`Cards::left`]).
    Whole(Handle),
}

/// The pictures and the scene.
#[derive(Default)]
pub(super) struct Cards {
    pics: [Option<Handle>; WARM],
    /// The app on the screen with nothing over it, as last seen.
    shown: Option<u8>,
    /// The app just left and its screen, whole, kept to be halved once
    /// nothing moves.
    /// (`true`: in the look still shown).
    left: Option<(u8, Handle, bool)>,
    open: bool,
    /// Refused this opening: said once, not tried every pass.
    refused: bool,
    /// Pictures in a look or a glass since changed, to be drawn again, and
    /// those that couldn't be (a bit an app): tried again at the next
    /// change or the app's next opening.
    stale: u32,
    failed: u32,
    /// The cards as last set, and whether the front one glowed.
    drawn: ([Option<Card>; WARM], bool),
    frames: u32,
    worst: u32,
    sum: u32,
    last: Option<u32>,
    /// What a screen recording is told, taken each pass.
    pub(super) notes: CardNotes,
    /// Pictures the recorder still reads out (a bit an app): a new one goes
    /// beside, the old kept in `retired` until read.
    pub(super) owed: u32,
    pub(super) retired: [Option<Handle>; WARM],
}

/// The cards' changes since the last pass: pictures taken from the shown
/// screen, from the kept one, or gone (a bit an app, the last change
/// counts), and the frame set ([`rp_capture::event::CARDS`]'s bytes).
#[derive(Clone, Copy)]
pub(super) struct CardNotes {
    pub(super) shown: u32,
    pub(super) kept: u32,
    pub(super) gone: u32,
    pub(super) frame: [u8; rp_capture::cards::MAX],
    /// The frame's bytes; 0: none set.
    pub(super) n: u8,
}

impl Default for CardNotes {
    fn default() -> Self {
        Self {
            shown: 0,
            kept: 0,
            gone: 0,
            frame: [0; rp_capture::cards::MAX],
            n: 0,
        }
    }
}

impl CardNotes {
    /// App `n`'s picture changed to `how` (one of the bit sets).
    fn changed(&mut self, n: usize, how: fn(&mut Self) -> &mut u32) {
        let b = 1u32 << n;
        for m in [&mut self.shown, &mut self.kept, &mut self.gone] {
            *m &= !b;
        }
        *how(self) |= b;
    }
}

impl CardNotes {
    /// Quad `q` of the frame being set: app `app`'s card, or the glow.
    fn tell(&mut self, app: Option<u8>, q: &rp_graphics::Quad, tint: u32) {
        let at = |v: i32| v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let (a, b) = (q.corners[0], q.corners[2]);
        let n = usize::from(self.n);
        if let Some(to) = self.frame.get_mut(n..n + rp_capture::cards::QUAD) {
            let q = rp_capture::cards::Quad {
                app,
                alpha: (tint >> 24) as u8,
                lit: tint as u8,
                at: [at(a.x), at(a.y), at(b.x), at(b.y)],
            };
            to.copy_from_slice(&q.bytes());
            self.n += rp_capture::cards::QUAD as u8;
        }
    }
}

const _: () = assert!(WARM == rp_capture::cards::APPS);

impl Cards {
    /// The 2700G's memory is new (back from a game): nothing is held.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
        self.notes.gone = u32::MAX;
    }

    /// App `n`'s picture.
    pub(super) fn picture(&self, n: usize) -> Option<Handle> {
        self.pics.get(n).copied().flatten()
    }

    /// The look or the glass changed: every picture is of the old one.
    pub(super) fn look_changed(&mut self) {
        (self.stale, self.failed) = (u32::MAX, 0);
        if let Some((.., now)) = &mut self.left {
            *now = false;
        }
    }
}

impl Ring {
    /// An app's picture taken as the screen stops showing it alone, and let
    /// go with the app.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn cards_watch(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        shell: &Shell,
        clock: &mut TickClock,
    ) {
        let now = shell.app_shown();
        // the app left last, halved while nothing moves
        if self.apps.left.is_some()
            && now == self.apps.shown
            && !shell.animating()
            && !shell.needs_frame()
            && !gfx.busy()
            && !gfx.commit_pending()
            && gfx.layer().is_none()
            && !gfx.plane_lent()
        {
            self.cards_halve(gfx, clock);
        }
        let Some(was) = self.apps.shown.filter(|_| now != self.apps.shown) else {
            self.apps.shown = now;
            return;
        };
        self.apps.shown = now;
        // (by need: a picture only while its app is open)
        let open = shell.open_apps();
        for (n, h) in self.apps.pics.iter_mut().enumerate() {
            if !open.apps().contains(&(n as u8))
                && let Some(h) = h.take()
            {
                self.apps.notes.changed(n, |m| &mut m.gone);
                // (one a recording still reads out is freed when read)
                let old = &mut self.apps.retired[n];
                if self.apps.owed & 1 << n != 0 && old.is_none() {
                    *old = Some(h);
                } else {
                    let _ = gfx.free(self.c, h);
                }
            }
        }
        if let Some((n, h, _)) = self.apps.left.take_if(|(n, ..)| !open.apps().contains(n)) {
            self.apps.notes.changed(usize::from(n), |m| &mut m.gone);
            let _ = gfx.free(self.c, h);
        }
        let k = usize::from(was);
        if self.open || self.apps.open || !open.apps().contains(&was) || k >= WARM {
            return;
        }
        // (left again before the last one's was halved: that one first)
        self.cards_halve(gfx, clock);
        // the app's last frame lands first
        while matches!(gfx.poll(clock), Step::Wait(_)) {}
        // The whole screen copied by the engine before it draws the next
        // frame, nothing waited for; halved by the 3D core later. Rule 0:
        // Android reads the window back as it is left, on the GPU but in
        // the animation's first frames; ours costs that frame a command.
        if let Ok(h) = gfx.picture_texture(self.c, rp_ring::CODE, rp_ring::TALLER, 2 * BAND_ROWS) {
            match gfx.keep_rows(self.c, h, rp_ring::TOP as u16, 2 * BAND_ROWS) {
                Ok(()) => {
                    self.apps.left = Some((was, h, true));
                    self.apps.notes.changed(k, |m| &mut m.shown);
                    return;
                }
                Err(_) => {
                    let _ = gfx.free(self.c, h);
                }
            }
        }
        let _ = self.card_taken(gfx, was, From::Screen(rp_graphics::Shot::Shown), clock);
    }

    /// One open app's picture given back for a film's frames: how many
    /// (0: none left to give). The app in front's first (it is taken anew
    /// as it is left), then the one left longest ago. Each is drawn again
    /// behind Today, before anyone looks ([`Self::card_due`]); an app put
    /// away couldn't draw its own, so that one stays.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn card_lend(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        shell: &Shell,
    ) -> u32 {
        if self.apps.open {
            return 0;
        }
        let open = shell.open_apps();
        let (front, others) = open.apps().split_at(open.apps().len().min(1));
        for &n in front.iter().chain(others.iter().rev()) {
            let k = usize::from(n);
            // (one a recording still reads out stays)
            if k >= WARM || self.apps.owed & 1 << k != 0 || rp_kernel_os::room_len(k) == 0 {
                continue;
            }
            let left = self.apps.left.take_if(|(app, ..)| *app == n).map(|l| l.1);
            if let Some(h) = left.or_else(|| self.apps.pics[k].take()) {
                self.apps.notes.changed(k, |m| &mut m.gone);
                return u32::from(gfx.free(self.c, h).is_ok());
            }
        }
        0
    }

    /// The next open app with no picture, or one in the look before.
    pub(super) fn card_due(&self, shell: &Shell) -> Option<u8> {
        let a = &self.apps;
        shell.open_apps().apps().iter().copied().find(|&n| {
            let (k, bit) = (usize::from(n), 1u32 << (n & 31));
            let pending = a.left.is_some_and(|(app, ..)| app == n);
            k < WARM
                && !pending
                && a.failed & bit == 0
                && (a.pics[k].is_none() || a.stale & bit != 0)
                // (one put away has no memory to draw from)
                && rp_kernel_os::room_len(k) > 0
        })
    }

    /// App `n`'s picture couldn't be drawn: not tried again every pass.
    pub(super) fn card_failed(&mut self, n: u8) {
        self.apps.failed |= 1 << (n & 31);
    }

    /// App `was`'s picture halved from the screen `from`; whether it is.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn card_taken(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        was: u8,
        from: From,
        clock: &mut TickClock,
    ) -> bool {
        let t0 = rt::ticks();
        let k = usize::from(was);
        if self.apps.owed & 1 << k != 0 && self.apps.retired[k].is_none() {
            self.apps.retired[k] = self.apps.pics[k].take();
            self.apps.owed &= !(1 << k);
        }
        let pic = self.apps.pics[k].or_else(|| {
            gfx.picture_texture(self.c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS)
                .ok()
        });
        let Some(pic) = pic else {
            let _ = rp_logln!(RunLog, "switcher: no room for app {was}'s picture");
            return false;
        };
        self.apps.pics[k] = Some(pic);
        let r = match (from, self.band) {
            (From::Whole(h), _) => gfx.halve_into(self.c, h, pic, (480, 2 * BAND_ROWS), 0, clock),
            (From::Screen(shot), Some(band)) => (0..2u16).try_for_each(|half| {
                let top = rp_ring::TOP as u16 + half * BAND_ROWS;
                gfx.copy_rows_into(self.c, band, shot, top, BAND_ROWS)?;
                let to = half * BAND_ROWS / 2;
                gfx.halve_into(self.c, band, pic, (480, BAND_ROWS), to, clock)
            }),
            (From::Screen(_), None) => Err(rp_graphics::Error::NoMemory),
        };
        let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        match r {
            Ok(()) => {
                let _ = rp_logln!(RunLog, "switcher: app {was}'s picture taken in {us} us");
                let bit = 1 << (was & 31);
                self.apps.stale &= !bit;
                self.apps.failed &= !bit;
                match from {
                    From::Screen(rp_graphics::Shot::Shown) => {
                        self.apps.notes.changed(k, |m| &mut m.shown);
                    }
                    From::Screen(_) => self.apps.notes.changed(k, |m| &mut m.kept),
                    // (told as it was left)
                    From::Whole(_) => {}
                }
                true
            }
            Err(e) => {
                let _ = rp_logln!(RunLog, "switcher: app {was}'s picture refused ({e:?})");
                // half made, never shown
                self.apps.pics[k] = None;
                self.apps.notes.changed(k, |m| &mut m.gone);
                let _ = gfx.free(self.c, pic);
                false
            }
        }
    }

    /// The app just left's screen halved into its picture (one render, ~15
    /// ms), and let go.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn cards_halve(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>, clock: &mut TickClock) {
        let Some((app, whole, now)) = self.apps.left.take() else {
            return;
        };
        while matches!(gfx.poll(clock), Step::Wait(_)) {}
        let _ = self.card_taken(gfx, app, From::Whole(whole), clock);
        if !now {
            self.apps.stale |= 1 << (app & 31);
        }
        let _ = gfx.free(self.c, whole);
    }

    /// The switcher's scene for this pass; whether a frame is to be drawn.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(super) fn cards_step(
        &mut self,
        gfx: &mut Graphics<'static, Mmio, Vram>,
        up: Option<&Switcher>,
        clock: &mut TickClock,
    ) -> bool {
        let Some(up) = up else {
            self.apps.refused = false;
            if self.apps.open {
                // (as the ring's: closed on a later pass while the core
                // still renders)
                if gfx.close_scene(self.c) == Err(rp_graphics::Error::Busy) {
                    return false;
                }
                let us = |t: u32| t / 13 * 4;
                let a = &mut self.apps;
                let _ = rp_logln!(
                    RunLog,
                    "switcher: closed, {} frames, {} us apart on average, the longest {} us",
                    a.frames,
                    us(a.sum) / a.frames.max(1),
                    us(a.worst)
                );
                (a.open, a.drawn, a.last) = (false, ([None; WARM], false), None);
                (a.frames, a.sum, a.worst) = (0, 0, 0);
            }
            return false;
        };
        let mut cards = [None; WARM];
        for (to, c) in cards.iter_mut().zip(up.cards()) {
            *to = Some(c);
        }
        // the front card glows once it stands still
        let glow = !up.moving();
        let new = self.apps.drawn != (cards, glow);
        if gfx.busy() || self.open {
            return new && !self.open;
        }
        if self.apps.refused {
            return false;
        }
        if !self.apps.open {
            // (an opening or the look's fade ended first, slept to)
            if !gfx.planes_clear(clock) {
                return new;
            }
            self.cards_halve(gfx, clock);
            let (x, y, w, h) = RING_AREA;
            if let Err(e) = gfx.open_scene(self.c, x, y, w, h) {
                let _ = rp_logln!(RunLog, "switcher: the scene refused ({e:?})");
                self.apps.refused = true;
                return false;
            }
            let _ = gfx.set_background(self.c, Some(rp_ring::Look::of(self.light).stage));
            gfx.scene_steady(self.c, true);
            self.apps.open = true;
            let held = self.apps.pics.iter().flatten().count();
            let _ = rp_logln!(RunLog, "switcher: opened, {held} pictures held");
        }
        if !new {
            return false;
        }
        let mut slot = 0;
        let mut told = CardNotes::default();
        told.frame[0] = u8::from(self.light);
        told.n = 1;
        for (i, c) in cards.iter().enumerate() {
            let Some(c) = c else { continue };
            // the glow under the card it is round
            if c.focus
                && glow
                && let Some(h) = self.halo
            {
                let q = quad(c, rp_ring::HALO_SCALE, h, (1.0, 1.0), 0xFFFF_FFFF);
                told.tell(None, &q, 0xFFFF_FFFF);
                let _ = gfx.set(self.c, slot, Some(&q));
                slot += 1;
            }
            let n = usize::from(c.app);
            // the part of the half picture the window fills (480 x 564
            // halved, in 256 x 512)
            let (pic, part) = match self.apps.pics.get(n).copied().flatten() {
                Some(h) => (Some(h), (240.0 / 256.0, 282.0 / 512.0)),
                None => (self.plain[n % rp_ring::PAGES], (1.0, 1.0)),
            };
            if let Some(h) = pic {
                let mut q = quad(c, 1.0, h, part, c.tint());
                told.tell(Some(c.app), &q, c.tint());
                // a fading card only where it shows
                if q.blend.is_some() {
                    let k = c.shows(cards[i + 1..].iter().flatten().copied());
                    if k < 1.0 {
                        let (x, y, w, h_px) = c.rect;
                        let cut = Card {
                            rect: (x, y, w, h_px * k),
                            ..*c
                        };
                        q = quad(&cut, 1.0, h, (part.0, part.1 * k), c.tint());
                    }
                }
                let _ = gfx.set(self.c, slot, Some(&q));
                slot += 1;
            }
        }
        for s in slot..SLOTS {
            let _ = gfx.set(self.c, s, None);
        }
        let a = &mut self.apps;
        (a.notes.frame, a.notes.n) = (told.frame, told.n);
        a.drawn = (cards, glow);
        let t = rt::ticks();
        if let Some(l) = a.last.replace(t) {
            let gap = t.wrapping_sub(l);
            // (a pause at rest isn't a frame's time)
            if gap < 100_000 / 4 * 13 {
                a.sum = a.sum.wrapping_add(gap);
                a.worst = a.worst.max(gap);
                a.frames += 1;
            }
        }
        true
    }
}

/// Card `c`'s quad, `grow` times its size, showing `part` of `tex`.
fn quad(c: &Card, grow: f32, tex: Handle, part: (f32, f32), tint: u32) -> rp_graphics::Quad {
    const ONE: f32 = 65_536.0;
    let (u, v) = ((part.0 * ONE) as i32, (part.1 * ONE) as i32);
    let at = c.corners(grow, rp_mbx3d_render::SUB, rp_ring::TOP as f32);
    let clear = tint >> 24 != 0xFF || grow > 1.0;
    rp_graphics::Quad {
        corners: at.map(|(x, y)| rp_mbx3d_render::Point { x, y }),
        // (flat, yet "projected": the core darkens an opaque picture only
        // so; a plain textured quad's tint is let be)
        fill: rp_graphics::Fill::Projected {
            tex,
            uv: [(0, 0), (u, 0), (u, v), (0, v)],
            tints: [tint; 4],
            rhw: [1.0f32.to_bits(); 4],
        },
        blend: clear.then_some((
            rp_mbx3d_render::factor::SRC_ALPHA,
            rp_mbx3d_render::factor::INV_SRC_ALPHA,
        )),
        depth: None,
        alpha: None,
    }
}
