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

/// The pictures and the scene.
#[derive(Default)]
pub(super) struct Cards {
    pics: [Option<Handle>; WARM],
    /// The app on the screen with nothing over it, as last seen.
    shown: Option<u8>,
    /// The app just left and its screen, whole, kept to be halved once
    /// nothing moves.
    left: Option<(u8, Handle)>,
    open: bool,
    /// Refused this opening: said once, not tried every pass.
    refused: bool,
    /// The cards as last set, and whether the front one glowed.
    drawn: ([Option<Card>; WARM], bool),
    frames: u32,
    worst: u32,
    sum: u32,
    last: Option<u32>,
}

impl Cards {
    /// The 2700G's memory is new (back from a game): nothing is held.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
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
                let _ = gfx.free(self.c, h);
            }
        }
        if let Some((_, h)) = self.apps.left.take_if(|(n, _)| !open.apps().contains(n)) {
            let _ = gfx.free(self.c, h);
        }
        let k = usize::from(was);
        if self.open || self.apps.open || !open.apps().contains(&was) || k >= WARM {
            return;
        }
        // (left again before the last one's was halved: that one first)
        self.cards_halve(gfx, clock);
        let t0 = rt::ticks();
        // the app's last frame lands first
        while matches!(gfx.poll(clock), Step::Wait(_)) {}
        // The whole screen copied by the engine before it draws the next
        // frame, nothing waited for; halved by the 3D core later. Rule 0:
        // Android reads the window back as it is left, on the GPU but in
        // the animation's first frames; ours costs that frame a command.
        if let Ok(h) = gfx.picture_texture(self.c, rp_ring::CODE, rp_ring::TALLER, 2 * BAND_ROWS) {
            match gfx.keep_rows(self.c, h, rp_ring::TOP as u16, 2 * BAND_ROWS) {
                Ok(()) => {
                    self.apps.left = Some((was, h));
                    return;
                }
                Err(_) => {
                    let _ = gfx.free(self.c, h);
                }
            }
        }
        let pic = self.apps.pics[k].or_else(|| {
            gfx.picture_texture(self.c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS)
                .ok()
        });
        let (Some(pic), Some(band)) = (pic, self.band) else {
            let _ = writeln!(RunLog, "switcher: no room for app {was}'s picture");
            return;
        };
        self.apps.pics[k] = Some(pic);
        let mut r = Ok(());
        for half in 0..2u16 {
            let top = rp_ring::TOP as u16 + half * BAND_ROWS;
            r = r
                .and_then(|()| {
                    gfx.copy_rows_into(self.c, band, rp_graphics::Shot::Shown, top, BAND_ROWS)
                })
                .and_then(|()| {
                    let to = half * BAND_ROWS / 2;
                    gfx.halve_into(self.c, band, pic, (480, BAND_ROWS), to, clock)
                });
        }
        let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        match r {
            Ok(()) => {
                let _ = writeln!(RunLog, "switcher: app {was}'s picture taken in {us} us");
            }
            Err(e) => {
                let _ = writeln!(RunLog, "switcher: app {was}'s picture refused ({e:?})");
                // half made, never shown
                self.apps.pics[k] = None;
                let _ = gfx.free(self.c, pic);
            }
        }
    }

    /// The app just left's screen halved into its picture (one render, ~15
    /// ms), and let go.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn cards_halve(&mut self, gfx: &mut Graphics<'static, Mmio, Vram>, clock: &mut TickClock) {
        let Some((app, whole)) = self.apps.left.take() else {
            return;
        };
        let t0 = rt::ticks();
        while matches!(gfx.poll(clock), Step::Wait(_)) {}
        let at = &mut self.apps.pics[usize::from(app)];
        let pic = at.or_else(|| {
            gfx.picture_texture(self.c, rp_ring::HALF_CODE, rp_ring::TALLER, FACE_ROWS)
                .ok()
        });
        let r = pic.map(|pic| {
            gfx.halve_into(self.c, whole, pic, (480, 2 * BAND_ROWS), 0, clock)
                .map(|()| pic)
        });
        let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        *at = match r {
            Some(Ok(p)) => {
                let _ = writeln!(RunLog, "switcher: app {app}'s picture halved in {us} us");
                Some(p)
            }
            r => {
                let _ = writeln!(
                    RunLog,
                    "switcher: app {app}'s picture not made ({:?})",
                    r.map(Result::err)
                );
                // half made, never shown
                if let Some(p) = pic {
                    let _ = gfx.free(self.c, p);
                }
                None
            }
        };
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
                let _ = writeln!(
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
            self.cards_halve(gfx, clock);
            let (x, y, w, h) = RING_AREA;
            if let Err(e) = gfx.open_scene(self.c, x, y, w, h) {
                let _ = writeln!(RunLog, "switcher: the scene refused ({e:?})");
                self.apps.refused = true;
                return false;
            }
            let _ = gfx.set_background(self.c, Some(rp_ring::Look::of(self.light).stage));
            gfx.scene_steady(self.c, true);
            self.apps.open = true;
            let held = self.apps.pics.iter().flatten().count();
            let _ = writeln!(RunLog, "switcher: opened, {held} pictures held");
        }
        if !new {
            return false;
        }
        let mut slot = 0;
        for c in cards.iter().flatten() {
            // the glow under the card it is round
            if c.focus
                && glow
                && let Some(h) = self.halo
            {
                let q = quad(c, rp_ring::HALO_SCALE, h, (1.0, 1.0), 0xFFFF_FFFF);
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
                let _ = gfx.set(self.c, slot, Some(&quad(c, 1.0, h, part, c.tint())));
                slot += 1;
            }
        }
        for s in slot..SLOTS {
            let _ = gfx.set(self.c, s, None);
        }
        let a = &mut self.apps;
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
        fill: rp_graphics::Fill::Texture {
            tex,
            uv: [(0, 0), (u, 0), (u, v), (0, v)],
            tint,
            u_mode: rp_mbx3d_render::address::CLAMP,
            v_mode: rp_mbx3d_render::address::CLAMP,
            linear: true,
        },
        blend: clear.then_some((
            rp_mbx3d_render::factor::SRC_ALPHA,
            rp_mbx3d_render::factor::INV_SRC_ALPHA,
        )),
        depth: None,
        alpha: None,
    }
}
