//! The look's cross-fade (R442 L4, approval of 2026-12-01 to look sheet
//! item 8's first question at a light/dark switch, never in the middle
//! of a touch).
//!
//! **Rule 0.** Phones fade by drawing both screens into a third one every
//! frame (Android's theme change: a screenshot of the old screen faded out
//! over the new one, composited by the GPU each frame); ui.md planned the
//! same on the 3D core. On the 2700G that is a full-screen 3D effect a
//! frame (compositor.md C3: ~20-35 frames a second at today's clock). The
//! display controller already mixes its planes during scan-out with one
//! global alpha (`VBBASE`, mode 2: proven on the X51v by `rp-blend`
//! 2026-10-12; the gate harness's wake fade, 0-8 us a frame). So the old
//! picture, already in 2700G memory as the shown screen, goes onto the
//! video plane over the graphics plane, opaque; the new look's frame is
//! drawn and flipped under it as any whole-screen frame; then the video
//! plane's alpha steps down once a refresh, written in the blanking, and
//! the plane goes off. Nothing is drawn or copied for the fade: a register
//! write a refresh, every refresh of the 250 ms, at 60 frames a second.
//!
//! **Where it can't:** the video plane is the page layer's (ADR-0034 C4 as
//! changed, L2) and a 3D scene's frames copy into the shown screen
//! (amendment P), so a fade starts only from a plain 2D screen: no layer,
//! no commit, no scene, nothing in flight. Elsewhere the look changes at
//! once, as before (logged; quality-audit C105).
//!
//! **Never over a newer frame:** the faded picture is the renderer's back
//! picture once the new one shows, so any frame after the first ends the
//! fade before it draws (a tap during the fade answers at once, the 50 ms
//! promise first).

use rp_drv_mbx_display::layers::reg as lreg;
use rp_hal_api::RegisterBus;
use rp_mbx_render::LocalMem;
use rp_mbx3d_render::Clock;

use crate::fly::{FLY_US, Fly};
use crate::{ClientId, Graphics, Handle, Job, Step};

/// The fade's length (ui.md L4), us.
pub const FADE_US: u32 = 250_000;

/// Where the fade is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fade {
    /// The old picture is over the screen, opaque; the new look's frame
    /// not yet asked for.
    Armed,
    /// Its frame is drawn and waiting for its flip.
    Drawn,
    /// The new frame is on screen since this time (the service's clock);
    /// the old one fading over it.
    Fading(u32),
}

/// Why a fade wasn't started (the look then changes at once).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoFade {
    /// A frame or commit is in flight, or one is held aside.
    Busy,
    /// The page layer is on screen (it holds the video plane).
    Layer,
    /// A 3D scene is open (its frames copy into the shown screen).
    Scene,
    /// A fade is running already.
    Fading,
}

/// The old picture's opacity `t` us into the fade: 255 down to 0 along a
/// smoothstep (`3s^2 - 2s^3`), so the change eases in and out rather than
/// starting and stopping on a step; in whole steps of the 8-bit alpha.
#[must_use]
pub fn alpha_at(t: u32) -> u8 {
    alpha_of(t, FADE_US)
}

/// [`alpha_at`] in a fade `len` us long.
fn alpha_of(t: u32, len: u32) -> u8 {
    if t >= len {
        return 0;
    }
    // s in 1/65536ths; s^2 (3 - 2s) in the same.
    let s = (u64::from(t) << 16) / u64::from(len);
    let eased = (((s * s) >> 16) * (3 * 65_536 - 2 * s)) >> 16;
    (255 - (eased * 255 + 32_768) / 65_536) as u8
}

impl<R: RegisterBus, M: LocalMem> Graphics<'_, R, M> {
    /// Starts the look's cross-fade: the picture on screen put on the video
    /// plane over it, opaque (nothing on the glass changes), for the next
    /// [`Self::frame`] to draw the new look under. Then [`Self::fade_poll`]
    /// each pass while [`Self::fading`].
    ///
    /// # Errors
    /// [`NoFade`]: the look then changes at once, as any frame.
    // Control code, once a pass or a look change: held to size (R427's
    // class), out of line so the frame paths stay as they were.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn fade_begin(&mut self) -> Result<(), NoFade> {
        if self.fade.is_some() {
            return Err(NoFade::Fading);
        }
        if self.job != Job::None
            || self.aside_held()
            || self.commit_pending()
            || self.two_d.depth_busy()
        {
            return Err(NoFade::Busy);
        }
        if self.layer().is_some() || self.plane_lent {
            return Err(NoFade::Layer);
        }
        if self.open().is_some() {
            return Err(NoFade::Scene);
        }
        // `video_show`'s steps without its scaler (1:1 here: its filter
        // code is kilobytes rp-today has no room for): the stream off, the
        // overlay clock on, the plane's registers; the gamma bit the
        // graphics plane's. The stream goes on with the new frame's flip
        // ([`Self::fade_rise`]): switched on here, whatever the line, it
        // showed one mixed refresh (night-2700g-ends2: 8 of 8).
        let at = self.two_d.front();
        crate::glide::plane_over(&mut self.two_d.parts().0.regs, at);
        self.fade = Some(Fade::Armed);
        (self.fly, self.fade_steps) = (None, 0);
        self.faded = self.two_d.front();
        Ok(())
    }

    /// The fade begun carries a card flying off (R1197, a flick to Today;
    /// [`crate::fly`]): `card` of the old picture goes up from its place as
    /// the picture fades, never above row `top`, let go at `v` rows a
    /// second, and client `c`'s picture `under` (its first pixel the one
    /// under the card's) is what it uncovers. The fade is [`FLY_US`] long.
    /// Keep `under` until [`Self::fading`] is over. `false`: no fade waits
    /// for its frame, or `under` is not the client's.
    pub fn fade_fly(
        &mut self,
        c: ClientId,
        under: Handle,
        card: rp_draw::Rect,
        top: u16,
        v: u32,
    ) -> bool {
        let Ok(t) = self.texture(c, under) else {
            return false;
        };
        let ready = self.fade == Some(Fade::Armed);
        if ready {
            self.fly = Some(Fly::new(card, top, v, (t.at, t.side() * 2)));
        }
        ready
    }

    /// `frame`'s areas drawn on in the picture that fades (R1197: the bars
    /// going on to the switcher's after a short flick to Today). Call it
    /// just after a step of [`Self::fade_poll`]: the step's copies go
    /// first, and what is drawn here lands well before the next. `false`:
    /// no fade runs, or the last one drawn is still on its way.
    ///
    /// Rule 0: a phone keeps the old window's layer alive to finish its
    /// bars. The picture that fades is the renderer's own back one, drawn
    /// whole again after anyway, so ours goes on in it: no layer, no
    /// memory, the same steps and pixels as under the finger.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn fade_draw(&mut self, frame: &rp_draw::Frame) -> bool {
        matches!(self.fade, Some(Fade::Fading(_)))
            && self.job == Job::None
            && self.two_d.draw_over(frame, self.faded)
    }

    /// The refreshes the last fade has changed.
    #[must_use]
    pub const fn fade_steps(&self) -> u32 {
        self.fade_steps
    }

    /// Whether the fade running carries a card.
    #[must_use]
    pub const fn flying(&self) -> bool {
        self.fade.is_some() && self.fly.is_some()
    }

    /// Whether a fade is running (the caller polls [`Self::fade_poll`]).
    #[must_use]
    pub const fn fading(&self) -> bool {
        self.fade.is_some()
    }

    /// The fade's step: once the new frame is on screen, the old one's
    /// alpha for now, written in the blanking (a write mid-refresh would
    /// show two alphas in one refresh), and the plane off at the end.
    /// `Some(t)`: poll again at `t` (the next blanking, the service's
    /// clock); `None`: no fade.
    // Control code, once a pass or a look change: held to size (R427's
    // class), out of line so the frame paths stay as they were.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn fade_poll<C: Clock>(&mut self, clock: &mut C) -> Option<u32> {
        let since = match self.fade? {
            Fade::Fading(since) => since,
            // The new frame not on screen yet: the frame's own poll wakes
            // the caller.
            Fade::Armed | Fade::Drawn => return Some(clock.now_us().wrapping_add(1_000)),
        };
        let (start, end) = super::FLIP_LINES;
        if self.scan().is_some()
            && let Some(Step::Wait(t)) = self.reach_line(start, end, clock)
        {
            return Some(t);
        }
        if self.held_first(clock) && !self.fading() {
            return None;
        }
        let t = clock.now_us().wrapping_sub(since);
        let a = match self.fly {
            Some(_) => alpha_of(t, FLY_US),
            None => alpha_at(t),
        };
        if a == 0 {
            self.fade_end();
            return None;
        }
        let (e, _) = self.two_d.parts();
        let v = e.regs.read32(lreg::VBBASE);
        e.regs
            .write32(lreg::VBBASE, (v & 0x00FF_FFFF) | u32::from(a) << 24);
        self.fade_steps += 1;
        // (begun in the blanking, the copies stay ahead of the scan)
        if let Some(f) = self.fly.as_mut()
            && let Some(m) = f.step(t)
        {
            let under = (f.under.0 as usize, f.under.1 as i32);
            self.two_d
                .lift_card(self.faded, m.card, m.strip, under, m.under);
        }
        // The next blanking, a refresh on.
        Some(self.when_line(start, clock))
    }

    /// Whether the graphics plane is alone on screen, or the video plane is
    /// only set up, unseen: nothing of a fade or an opening in depth to end
    /// before a frame that needs the planes.
    #[must_use]
    pub const fn planes_alone(&self) -> bool {
        !matches!(self.fade, Some(Fade::Fading(_))) && !self.two_d.depth_shown()
    }

    /// The planes back to one before a frame, a scene or a commit that needs
    /// them (a tap during the look's fade; anything that ends an app's
    /// opening part-way): `true` if they are. Else it is begun as a job of
    /// its own, done on the next flip lines: the caller asks again once
    /// [`Self::busy`] is over, asleep meanwhile. (Ended where the scan
    /// stood, the fade showed one mixed refresh; an opening spun for the
    /// lines, up to a refresh of the CPU.)
    pub fn planes_clear<C: Clock>(&mut self, clock: &mut C) -> bool {
        if self.planes_alone() {
            return true;
        }
        if self.job == Job::None {
            self.job = Job::Clear;
            self.poll_job(clock);
        }
        self.planes_alone()
    }

    /// [`Self::planes_clear`] for a 2D frame: an opening in depth's own
    /// frames go on; any other's planes are cleared first.
    pub(crate) fn make_way<C: Clock>(&mut self, frame: &rp_draw::Frame, clock: &mut C) -> bool {
        let ends = matches!(self.fade, Some(Fade::Fading(_))) || self.two_d.ends_depth(frame);
        !ends || self.planes_clear(clock)
    }

    /// [`Job::Clear`]'s step.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(crate) fn clear_poll<C: Clock>(&mut self, clock: &mut C) -> Step {
        let (start, end) = super::FLIP_LINES;
        if !self.planes_alone()
            && self.scan().is_some()
            && let Some(wait) = self.reach_line(start, end, clock)
        {
            return wait;
        }
        self.job = Job::None;
        self.fade_end();
        self.two_d.depth_end();
        Step::Idle
    }

    /// Ends the fade: the video plane off (parked, its clock off). At once:
    /// the caller is on the flip lines, or the plane isn't on yet.
    // Control code, once a pass or a look change: held to size (R427's
    // class), out of line so the frame paths stay as they were.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn fade_end(&mut self) {
        self.fly = None;
        if self.fade.take().is_some() {
            let (e, _) = self.two_d.parts();
            rp_drv_mbx_display::video_hide(&mut e.regs);
        }
    }

    /// Called by every way a frame starts: the fade's own frame (the first
    /// [`Self::frame`] after [`Self::fade_begin`], `first`) goes on, any
    /// other ends the fade first.
    // Control code, once a pass or a look change: held to size (R427's
    // class), out of line so the frame paths stay as they were.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(crate) fn fade_frame(&mut self, first: bool) {
        // The video plane is this path's from here: an app opening in
        // depth on it ends first (a scene, a page commit). A 2D frame
        // decides for itself (its own op goes on; any other ends it).
        if !first {
            self.two_d.depth_end();
        }
        match self.fade {
            Some(Fade::Armed) if first => self.fade = Some(Fade::Drawn),
            Some(_) => self.fade_end(),
            None => {}
        }
    }

    /// The fade's frame is about to flip: the old picture's plane on first,
    /// so the old look stays what is seen. The caller is on the flip lines
    /// and flips at once.
    pub(crate) fn fade_rise(&mut self) {
        if self.fade == Some(Fade::Drawn) {
            crate::glide::plane_on(&mut self.two_d.parts().0.regs);
        }
    }

    /// The fade's frame went on screen (its flip): the fade starts now.
    pub(crate) fn fade_flipped<C: Clock>(&mut self, clock: &mut C) {
        if self.fade == Some(Fade::Drawn) {
            self.fade = Some(Fade::Fading(clock.now_us()));
        }
    }

    /// The fade's frame must flip, never be copied into the old picture.
    pub(crate) const fn fade_wants_flip(&self) -> bool {
        matches!(self.fade, Some(Fade::Drawn))
    }

    /// An app opening in depth's alphas for this refresh, between its
    /// frames (`rp_draw::depth`: the fade and the dimming are every
    /// refresh's, register writes in the blanking as the fade's; the sizes
    /// change with its frames). `Some(t)`: poll again at `t`; `None`: no
    /// opening is on the planes.
    // Control code, once a pass: held to size (R427's class).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn depth_poll<C: Clock>(&mut self, clock: &mut C) -> Option<u32> {
        if !self.two_d.depth_shown() {
            return None;
        }
        let (start, end) = super::FLIP_LINES;
        if self.scan().is_some()
            && let Some(Step::Wait(t)) = self.reach_line(start, end, clock)
        {
            return Some(t);
        }
        if !self.held_first(clock) {
            self.two_d.depth_tick();
        }
        Some(self.when_line(start, clock))
    }

    /// On the flip lines for a step of a fade: a frame held for them (or
    /// the planes' clearing) goes first, whichever look met them. Left to
    /// its own look at a pass's start it could miss every blanking, as this
    /// look, further on in the pass, took each one: 88 running on the X51v
    /// (finding 24). `true` if one was held: a flip writes the alphas too.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn held_first<C: Clock>(&mut self, clock: &mut C) -> bool {
        let held = matches!(self.job, Job::Flip { posted: None, .. } | Job::Clear);
        if held {
            self.poll_job(clock);
        }
        held
    }

    /// The next frame is the fade's (drawn whole by 2D, no scene).
    pub(crate) const fn fade_wants_flip_soon(&self) -> bool {
        matches!(self.fade, Some(Fade::Armed))
    }
}
