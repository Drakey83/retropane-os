//! The globe's way between the startup and shutdown screens' floor and the
//! Start button (R860, the picks of 2026-12-25): a sprite of a new size
//! every refresh over two pictures at once, the floor and Today, while one
//! fades into the other.
//!
//! **Rule 0.** A phone draws three full-screen layers in the GPU for each of
//! these frames; on the 2700G that is 12 to 27 ms a layer, a few frames a
//! second. Ours never draws a full screen: the display mixes the two
//! pictures as it scans them (a register a refresh, as [`crate::fade`]'s),
//! and the globe, the one thing that moves, is put into both of them, so it
//! stays whole while they change over. Each step is one upload of the globe
//! at its size (at most 100 KB), two small compositions out of sight and two
//! copies in the blanking, begun ahead of the scan and ~9 times as fast.
//!
//! Its rooms are the 3D core's parameter memory ([`rp_vram_map::PARAMS`]):
//! the core reads it only while a scene is open, and none is as the OS
//! starts and stops. Every way in refuses if one is.

use rp_draw::{Rect, Renderer as _};
use rp_drv_mbx_display::layers::{Blend, Layer, Slot, VideoFormat, VideoPlane, reg as lreg};
use rp_drv_mbx_display::reg as dreg;
use rp_hal_api::RegisterBus;
use rp_mbx_render::{LocalMem, Mbx2dRenderer};
use rp_mbx3d_render::Clock;

use crate::fade::Fade;
use crate::{Graphics, Job, Step};

/// What of a screen the globe crosses, kept without it: from the Start
/// button to the floor.
pub const PATH: Rect = Rect::new(0, 0, 336, 388);
const PATH_STRIDE: i32 = PATH.w as i32 * 2;
/// The most a step may cover, each way: the globe where it was and where it
/// is.
pub const STEP_MOST: u16 = 176;
const STEP_STRIDE: i32 = STEP_MOST as i32 * 4;
/// The sprite's and the mirror's rows, words.
const SPRITE: u16 = 160;
const SPRITE_STRIDE: i32 = SPRITE as i32 * 4;

/// The rooms: the two clean paths, the two steps, the globe, its mirror.
const CLEAN: [usize; 2] = [
    rp_vram_map::PARAMS.at as usize,
    rp_vram_map::PARAMS.at as usize + PATH_BYTES,
];
const PATH_BYTES: usize = PATH.w as usize * 2 * PATH.h as usize;
const STEPS: [usize; 2] = [CLEAN[1] + PATH_BYTES, CLEAN[1] + PATH_BYTES + STEP_BYTES];
const STEP_BYTES: usize = STEP_MOST as usize * STEP_MOST as usize * 4;
const GLOBE: usize = STEPS[1] + STEP_BYTES;
const SPRITE_BYTES: usize = SPRITE as usize * SPRITE as usize * 4;
const MIRROR: usize = GLOBE + SPRITE_BYTES;
const _: () = assert!(MIRROR + SPRITE_BYTES <= rp_vram_map::PARAMS.end() as usize);

/// A glide's place between its steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Glide {
    /// The pictures the globe goes into (their addresses), each over its
    /// own clean path: the floor, Today.
    into: [Option<usize>; 2],
    /// Where the globe is in them, and what the step waiting covers.
    was: Rect,
    area: Rect,
    /// The mirror waiting too: its picture and place.
    mirror: Option<(usize, Rect)>,
}

/// Both rectangles in one.
fn both(a: Rect, b: Rect) -> Rect {
    if a.is_empty() {
        return b;
    }
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}

/// `at` (a whole RGB565 screen) set up on the video plane over the graphics
/// plane, opaque, its stream still off (`on` sets it).
pub(crate) fn plane_over<R: RegisterBus>(regs: &mut R, at: usize) {
    let plane = VideoPlane::new(VideoFormat::Rgb565, rp_mbx_render::W, rp_mbx_render::H, at);
    let over = Layer {
        slot: Slot::Middle,
        blend: Blend::Global(255),
    };
    let gamma = regs.read32(dreg::GSCTRL) & 1 << 26 != 0;
    let v = regs.read32(lreg::VSCADR);
    regs.write32(lreg::VSCADR, v & !(1 << 31));
    let c = regs.read32(lreg::VOVRCLK);
    regs.write32(lreg::VOVRCLK, c | 1);
    for (offset, value) in plane.registers(over, gamma) {
        let off = if offset == lreg::VSCADR { 1 << 31 } else { 0 };
        regs.write32(offset, value & !off);
    }
}

/// The plane [`plane_over`] set up, on.
pub(crate) fn plane_on<R: RegisterBus>(regs: &mut R) {
    let v = regs.read32(lreg::VSCADR);
    regs.write32(lreg::VSCADR, v | 1 << 31);
}

/// The video plane's opacity.
pub fn video_alpha<R: RegisterBus>(regs: &mut R, a: u8) {
    let v = regs.read32(lreg::VBBASE);
    regs.write32(lreg::VBBASE, (v & 0x00FF_FFFF) | u32::from(a) << 24);
}

/// The graphics plane's opacity over black (255: opaque and alone again).
fn screen_alpha<R: RegisterBus>(regs: &mut R, a: u8) {
    let layer = if a == 255 {
        Layer::SOLO
    } else {
        Layer {
            slot: Slot::Bottom,
            blend: Blend::Global(a),
        }
    };
    regs.write32(lreg::BGCOLOR, 0);
    let b = regs.read32(dreg::GBBASE);
    regs.write32(dreg::GBBASE, layer.bbase(b));
    let s = regs.read32(dreg::GSCADR);
    regs.write32(dreg::GSCADR, layer.scadr(s));
}

/// The first picture of a start, before the graphics service is made: the
/// bare floor is in screen 1 (`Mbx2dRenderer::screen_part`), and goes on the
/// video plane over whatever shows; screen 0 comes on under it with the
/// floor as well, its clean path kept. The caller then draws what rests on
/// the floor into screen 0 and lowers the video plane's opacity
/// ([`video_alpha`]). `false`: the engine stalled (the floor stays).
pub fn floor_up<R: RegisterBus, M: LocalMem>(
    r: &mut Mbx2dRenderer<R, M>,
    delay_us: fn(u32),
) -> bool {
    let [zero, one] = r.screens();
    r.parts().1.sync();
    let regs = &mut r.parts().0.regs;
    plane_over(regs, one);
    plane_on(regs);
    r.show(delay_us);
    r.copy_screens(
        zero,
        one,
        &[Rect::new(0, 0, rp_mbx_render::W, rp_mbx_render::H)],
    ) && r.sprite_keep((CLEAN[0], PATH_STRIDE), one, PATH)
}

impl<R: RegisterBus, M: LocalMem> Graphics<'_, R, M> {
    /// Whether nothing else has the planes, the engine or the glide's rooms.
    fn glide_free(&self) -> bool {
        self.job == Job::None
            && !self.aside_held()
            && !self.commit_pending()
            && !self.two_d.depth_busy()
            && self.layer().is_none()
            && !self.plane_lent
            && self.open().is_none()
    }

    /// The globe's way from the floor to Start begins: the floor fades over
    /// Today's first picture, just flipped under it ([`Self::fade_begin`]
    /// before that frame). `None`: not now (the fade then goes on alone).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn glide_in(&mut self, globe: Rect) -> Option<Glide> {
        if !matches!(self.fade, Some(Fade::Fading(_))) || !self.glide_free() {
            return None;
        }
        let (floor, today) = (self.faded, self.two_d.front());
        self.two_d
            .sprite_keep((CLEAN[1], PATH_STRIDE), today, PATH)
            .then_some(Glide {
                into: [Some(floor), Some(today)],
                was: globe,
                ..Glide::default()
            })
    }

    /// The globe's way from Start to the floor begins: the picture on screen
    /// goes on the video plane, and the bare floor, which `row` gives a row
    /// at a time, comes on under it. `bare`'s areas (Start without its
    /// globe) go into Today's clean path only, made out of sight: the
    /// picture on screen keeps its globe until the first step moves it, so
    /// it never blinks. `None`: not now.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn glide_out<C: Clock>(
        &mut self,
        globe: Rect,
        bare: &rp_draw::Frame,
        clock: &mut C,
        mut row: impl FnMut(usize, &mut [u16; rp_mbx_render::W as usize]),
    ) -> Option<Glide> {
        if self.fade.is_some() || !self.glide_free() || !self.two_d.finish() {
            return None;
        }
        self.two_d.settle();
        let today = self.two_d.front();
        let [zero, one] = self.two_d.screens();
        let floor = if today == zero { one } else { zero };
        if !(self.two_d.copy_screens(floor, today, &[PATH])
            && self.two_d.draw_over(bare, floor)
            && self.glide_drawn(clock)
            && self.two_d.sprite_keep((CLEAN[1], PATH_STRIDE), floor, PATH))
        {
            return None;
        }
        let mut px = [0u16; rp_mbx_render::W as usize];
        for y in 0..rp_mbx_render::H {
            row(usize::from(y), &mut px);
            self.two_d.screen_part(floor, (0, y), &px);
        }
        self.two_d.parts().1.sync();
        if !self.two_d.sprite_keep((CLEAN[0], PATH_STRIDE), floor, PATH) {
            return None;
        }
        plane_over(&mut self.two_d.parts().0.regs, today);
        self.glide_line(clock);
        plane_on(&mut self.two_d.parts().0.regs);
        self.two_d.show_other();
        self.faded = today;
        self.fade = Some(Fade::Fading(clock.now_us()));
        Some(Glide {
            into: [Some(floor), Some(today)],
            was: globe,
            ..Glide::default()
        })
    }

    /// The glide's next step made out of sight: `words` ([`SPRITE`] a row),
    /// the globe at `at`, over both pictures' clean paths. Whether it fits a
    /// step (else a shorter one is asked for).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn glide_step(&mut self, g: &mut Glide, words: &[u32], at: Rect) -> bool {
        let area = both(g.was, at).intersect(&PATH);
        if area.w > STEP_MOST || area.h > STEP_MOST || at.intersect(&area) != at {
            return false;
        }
        // (what the engine still reads of the last one)
        let _ = self.two_d.finish();
        let n = words.len().min(usize::from(at.h) * usize::from(SPRITE));
        let mem = self.two_d.parts().1;
        mem.store(GLOBE, &words[..n]);
        mem.sync();
        for (k, _) in g.into.iter().enumerate().filter(|(_, at)| at.is_some()) {
            let (clean, room) = (CLEAN[k], STEPS[k]);
            self.two_d.sprite_over(
                (clean, PATH_STRIDE),
                (room, STEP_STRIDE),
                area,
                (GLOBE, SPRITE_STRIDE),
                at,
            );
        }
        (g.area, g.was) = (area, at);
        true
    }

    /// The mirror's next picture (`words`, opaque) at `at` of the floor, to
    /// come with the step.
    pub fn glide_mirror(&mut self, g: &mut Glide, words: &[u32], at: Rect) {
        // (the engine may still read the last one)
        let _ = self.two_d.finish();
        let mem = self.two_d.parts().1;
        mem.store(MIRROR, words);
        mem.sync();
        g.mirror = g.into[0].map(|floor| (floor, at));
    }

    /// The frame just handed in done, by its own fence (`finish` would write
    /// a newer one over it, and the renderer wait for it for good).
    fn glide_drawn<C: Clock>(&mut self, clock: &mut C) -> bool {
        (0..400).any(|_| {
            let done = self.two_d.poll();
            if !done {
                clock.delay_us(100);
            }
            done
        })
    }

    /// On to the flip lines, a refresh at most.
    fn glide_line<C: Clock>(&mut self, clock: &mut C) {
        let (start, end) = super::FLIP_LINES;
        let t0 = clock.now_us();
        while self.scan().is_some()
            && clock.now_us().wrapping_sub(t0) < 40_000
            && let Some(Step::Wait(at)) = self.reach_line(start, end, clock)
        {
            let us = at.wrapping_sub(clock.now_us());
            clock.delay_us(us.min(1_000));
        }
    }

    /// The step waiting put on the glass in the next blanking, with the
    /// video plane's and the screen's opacity from then. `Some(t)`: ask again
    /// at `t` (the service's clock).
    pub fn glide_land<C: Clock>(
        &mut self,
        g: &mut Glide,
        (video, screen): (Option<u8>, Option<u8>),
        clock: &mut C,
    ) -> Option<u32> {
        let (start, end) = super::FLIP_LINES;
        if self.scan().is_some()
            && let Some(Step::Wait(t)) = self.reach_line(start, end, clock)
        {
            return Some(t);
        }
        let regs = &mut self.two_d.parts().0.regs;
        if let Some(a) = video {
            video_alpha(regs, a);
        }
        if let Some(a) = screen {
            screen_alpha(regs, a);
        }
        if !g.area.is_empty() {
            for (into, &room) in g.into.iter().zip(&STEPS) {
                if let Some(into) = *into {
                    self.two_d.sprite_land(into, (room, STEP_STRIDE), g.area);
                }
            }
            g.area = Rect::default();
        }
        if let Some((into, at)) = g.mirror.take() {
            self.two_d.sprite_land(into, (MIRROR, SPRITE_STRIDE), at);
        }
        None
    }

    /// The video plane's picture has gone (its opacity 0): the plane off,
    /// and the globe goes on in the other one alone. Right after
    /// [`Self::glide_land`].
    pub fn glide_one(&mut self, g: &mut Glide) {
        for at in &mut g.into {
            if *at == Some(self.faded) {
                *at = None;
            }
        }
        self.fade_end();
    }

    /// The glide over: the engine done, the next frames drawn whole.
    pub fn glide_done(&mut self) {
        let _ = self.two_d.finish();
        self.fade_end();
        self.two_d.screen_taken();
    }

    /// The screen black, both pictures, and the graphics plane opaque again:
    /// the end of the way out, for the next program.
    pub fn glide_black(&mut self) {
        let row = [0u16; rp_mbx_render::W as usize];
        for at in self.two_d.screens() {
            for y in 0..rp_mbx_render::H {
                self.two_d.screen_part(at, (0, y), &row);
            }
        }
        self.two_d.parts().1.sync();
        screen_alpha(&mut self.two_d.parts().0.regs, 255);
        self.two_d.screen_taken();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_covers_where_it_was_and_where_it_is() {
        let (a, b) = (Rect::new(160, 225, 160, 160), Rect::new(150, 214, 156, 156));
        assert_eq!(both(a, b), Rect::new(150, 214, 170, 171));
        assert_eq!(both(Rect::default(), b), b);
    }

    #[test]
    fn the_rooms_lie_apart_in_the_parameter_memory() {
        let mut at = rp_vram_map::PARAMS.at as usize;
        for (room, bytes) in [
            (CLEAN[0], PATH_BYTES),
            (CLEAN[1], PATH_BYTES),
            (STEPS[0], STEP_BYTES),
            (STEPS[1], STEP_BYTES),
            (GLOBE, SPRITE_BYTES),
            (MIRROR, SPRITE_BYTES),
        ] {
            assert!(room >= at && room % 16 == 0);
            at = room + bytes;
        }
    }
}
