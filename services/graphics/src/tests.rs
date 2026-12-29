//! The service on both engines' models at once (one memory, one register
//! window): the 2D engine's (`rp-mbx-render`) and the 3D core's
//! (`rp-mbx3d-render`), each as measured on the X51v.

extern crate std;

use rp_draw::{Cmd, Frame, Rect};
use rp_drv_mbx_display::clock::MBXCLK;
use rp_hal_api::RegisterBus;
use rp_mbx_render::model as m2;
use rp_mbx_render::{Layout, Mbx2dRenderer};
use rp_mbx3d_render::model::SimClock;
use rp_mbx3d_render::{Picture, format};
use rp_vram_map::{POOL, SCREENS};

use super::*;

use crate::host::{Both, LINE_NS, both};

std::thread_local! {
    static NOW: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}
fn now() -> u32 {
    NOW.with(|n| {
        let t = n.get();
        n.set(t.wrapping_add(1));
        t
    })
}

/// Exact in RGB565 (the screens' format since ADR-0023's 16-bit vote), as
/// every colour these tests check is.
const GREY: u32 = 0xFF21_2021;
const BLUE: u32 = 0xFF00_00FF;
const WHITE: u32 = 0xFFFF_FFFF;

type Held = rp_vram_map::Held<'static, m2::Mem>;

std::thread_local! {
    /// The words a rig's kept stores have (R824): the device's, or a test's.
    static HELD: core::cell::Cell<usize> = const { core::cell::Cell::new(rp_vram_map::HELD_WORDS) };
}

/// `mem` as the device's image has it: its stores can be kept back (R824).
fn held(mem: &m2::Shared) -> Held {
    let words = std::boxed::Box::leak(std::vec![0; HELD.get()].into_boxed_slice());
    Held::new(m2::Mem(mem.clone()), words)
}

struct Rig {
    g: Graphics<'static, Both, Held>,
    mem: m2::Shared,
    clock: SimClock,
}

fn rig() -> Rig {
    let mem = m2::memory();
    let clock = SimClock::default();
    let bus = both(&mem, &clock);
    // (a look at the clock 1 us, as the modelled scan's: a wait for a line
    // gives up after a refresh, not after 18 looks)
    let mut two = Mbx2dRenderer::new(bus, held(&mem), Layout::X51V, now, 1000);
    let row = [GREY; 480];
    for y in 0..640 {
        two.wallpaper_row(y, &row);
    }
    two.show(|_| {});
    two.dither = false; // exact colours to compare
    let mut rig = Rig {
        // Leaked: a test's renderer lives as long as the test process.
        g: Graphics::new(
            std::boxed::Box::leak(std::boxed::Box::new(two)),
            Pool::new(POOL),
            Some(std::boxed::Box::leak(std::boxed::Box::new(ThreeD::new()))),
        ),
        mem,
        clock,
    };
    // The models copy in no time, so no copy is ever timed here; on the
    // X51v each takes milliseconds. A copy's time known, as after the
    // device's first large copy (tests of the hold clear it).
    copies_timed(&mut rig);
    rig
}

impl Rig {
    /// A pixel of `pic` as 8-bit xRGB (an RGB565 one widened as the
    /// engines read it).
    fn px(&self, pic: Picture, x: u32, y: u32) -> u32 {
        let a = (pic.at + y * pic.stride + pic.format.bytes() * x) as usize;
        let m = self.mem.borrow();
        if pic.format.bytes() == 2 {
            m2::widen(u16::from_le_bytes([m[a], m[a + 1]]))
        } else {
            u32::from_le_bytes(m[a..a + 4].try_into().unwrap())
        }
    }

    /// The picture on screen.
    fn shown(&mut self) -> Picture {
        let scadr = self
            .g
            .two_d()
            .parts()
            .0
            .regs
            .two
            .reg(rp_drv_mbx_display::reg::GSCADR);
        Picture {
            at: (scadr & 0x7F_FFFF) * 16,
            ..Picture::screen(0)
        }
    }

    /// A pixel of the picture on screen (colour only).
    fn on_screen(&mut self, x: u32, y: u32) -> u32 {
        let pic = self.shown();
        self.px(pic, x, y) & 0xFF_FFFF
    }

    /// Runs a frame to its end.
    fn frame(&mut self, f: &Frame) -> Step {
        let mut step = match self.g.frame(f, &mut self.clock) {
            // The planes going back to one first: asked again after.
            Err(Error::Busy) => {
                self.cleared();
                self.g.frame(f, &mut self.clock).unwrap()
            }
            r => r.unwrap(),
        };
        for _ in 0..10_000 {
            match step {
                Step::Wait(t) => {
                    self.clock.set(t);
                    step = self.g.poll(&mut self.clock);
                }
                s => return s,
            }
        }
        panic!("never finished");
    }

    /// The planes going back to one, polled as told until done.
    fn cleared(&mut self) {
        assert_eq!(self.g.job, Job::Clear);
        let mut looks = 0;
        while let Step::Wait(t) = self.g.poll(&mut self.clock) {
            self.clock.set(t);
            looks += 1;
            assert!(looks < 4, "looked more than slept");
        }
        assert!(self.g.planes_alone() && !self.g.busy());
    }
}

fn texels() -> [u16; 64] {
    [0x001F; 64]
}

/// A 2D frame: a fill over `r`, damaged.
fn fill(r: Rect, c: u32) -> Frame {
    let mut f = Frame::new();
    f.damage(r);
    f.push(Cmd::Fill { r, color: c });
    f
}

/// The shell's frames carry the whole scene, `damage` only what changed:
/// a white bar, then a green band across the 3D area.
fn scene_2d(green: bool, damage: Option<Rect>) -> Frame {
    let mut f = Frame::new();
    if let Some(r) = damage {
        f.damage(r);
    }
    f.push(Cmd::Fill {
        r: Rect::new(0, 0, 480, 32),
        color: WHITE,
    });
    if green {
        f.push(Cmd::Fill {
            r: Rect::new(0, 300, 480, 80),
            color: 0xFF00_FF00,
        });
    }
    f
}

const AREA: (u16, u16, u16, u16) = (200, 304, 64, 64);

#[test]
fn clients_reach_only_their_own_memory_within_their_quota() {
    let mut r = rig();
    let a = r.g.client(256).unwrap();
    let b = r.g.client(1024).unwrap();
    let free = |r: &Rig| r.g.pool.free_bytes();
    let before = free(&r);
    let ta = r.g.upload_texture(a, 0, format::RGB565, &texels()).unwrap();
    assert_eq!(r.g.used(a), 128);
    assert_eq!(
        r.g.upload_texture(a, 1, format::RGB565, &[0; 256]),
        Err(Error::Quota)
    );
    r.g.upload_texture(a, 0, format::RGB565, &texels()).unwrap();
    assert_eq!(
        r.g.upload_texture(a, 0, format::RGB565, &texels()),
        Err(Error::Quota),
        "256 used"
    );
    // B can't name A's texture, in a quad or to free it.
    let (x, y, w, h) = AREA;
    r.g.open_scene(b, x, y, w, h).unwrap();
    let q = Quad::rect(0, 0, 8, 16, Fill::texture(ta));
    assert_eq!(r.g.set(b, 0, Some(&q)), Err(Error::BadHandle));
    assert_eq!(r.g.free(b, ta), Err(Error::BadHandle));
    // Nor A B's scene; one scene at a time.
    assert_eq!(r.g.set(a, 0, None), Err(Error::NotYourScene));
    assert_eq!(r.g.open_scene(a, x, y, w, h), Err(Error::Busy));
    // A freed handle is dead, even if its slot is reused.
    r.g.free(a, ta).unwrap();
    assert_eq!(r.g.free(a, ta), Err(Error::BadHandle));
    let tb = r.g.upload_texture(b, 0, format::RGB565, &texels()).unwrap();
    assert_eq!(r.g.free(a, tb), Err(Error::BadHandle), "slot reused by B");
    // Closing gives everything back.
    r.g.close(a).unwrap();
    r.g.close(b).unwrap();
    assert_eq!(free(&r), before);
    assert_eq!(r.g.used(a), 0);
    assert_eq!(
        r.g.upload_texture(a, 0, format::RGB565, &texels()),
        Err(Error::NoClient)
    );
}

#[test]
fn the_scene_owns_its_area_and_nothing_half_drawn_reaches_the_screen() {
    let mut r = rig();
    let c = r.g.client(64 * 1024).unwrap();
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    r.g.set_background(c, Some(BLUE)).unwrap();
    let tex =
        r.g.upload_texture(c, 0, format::RGB565, &[0xF800; 64])
            .unwrap();
    r.g.set(c, 0, Some(&Quad::rect(16, 16, 32, 32, Fill::texture(tex))))
        .unwrap();
    // The first frame: 2D's white bar and its wallpaper, the scene's area.
    assert_eq!(
        r.frame(&scene_2d(false, Some(Rect::new(0, 0, 480, 32)))),
        Step::Shown
    );
    // The scene renders into the 16-bit screen with the core's dither
    // (`0x650` 9), at the screen's stride (`0x660`: bytes / 4).
    let three = &r.g.two_d().parts().0.regs.three;
    assert_eq!((three.reg(0x650), three.reg(0x660)), (9, 480 * 2 / 4));
    let check = |r: &mut Rig, quad_at: u32| {
        assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF, "2D's bar");
        assert_eq!(
            r.on_screen(210, 310),
            BLUE & 0xFF_FFFF,
            "the scene's background"
        );
        assert_eq!(r.on_screen(quad_at, 336), 0xFF_0000, "the textured quad");
        assert_eq!(
            r.on_screen(199, 310),
            GREY & 0xFF_FFFF,
            "left of the area: 2D's"
        );
        assert_eq!(r.on_screen(264, 310), GREY & 0xFF_FFFF, "right of it");
    };
    check(&mut r, 232);
    // 2D draws a fill right across the area: the area stays the scene's,
    // in this frame and the next (both pictures).
    for _ in 0..2 {
        assert_eq!(
            r.frame(&scene_2d(true, Some(Rect::new(0, 300, 480, 80)))),
            Step::Shown
        );
        assert_eq!(r.on_screen(210, 310), BLUE & 0xFF_FFFF);
        assert_eq!(r.on_screen(5, 310), 0x00_FF00, "2D's fill beside it");
    }
    // A change in the scene only: shown with no 2D frame, 2D intact.
    r.g.set(c, 0, Some(&Quad::rect(24, 16, 32, 32, Fill::texture(tex))))
        .unwrap();
    assert_eq!(r.frame(&scene_2d(true, None)), Step::Shown);
    assert_eq!(
        r.shown().at,
        SCREENS[0].at,
        "rendered into screen 0, on screen"
    );
    assert_eq!(r.on_screen(240, 336), 0xFF_0000);
    assert_eq!(r.on_screen(218, 336), BLUE & 0xFF_FFFF, "where it was");
    assert_eq!(
        r.on_screen(5, 310),
        0x00_FF00,
        "2D's frame in that picture too"
    );
    assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF);
    // Nothing changed: nothing to do.
    assert_eq!(r.frame(&scene_2d(true, None)), Step::Idle);
    assert_eq!(r.frame(&scene_2d(true, None)), Step::Idle);
}

/// C71 ruling R-B: the 3D core renders only into screen 0 (inside the safe
/// region) while screen 0 is on screen; screen 1 stays 2D's back picture,
/// and the scene's area is carried into it, so a 2D frame flipped there
/// shows the scene current.
#[test]
fn the_3d_core_draws_only_into_screen_0_on_screen() {
    let mut r = rig();
    let c = r.g.client(64 * 1024).unwrap();
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    r.g.set_background(c, Some(BLUE)).unwrap();
    let tex =
        r.g.upload_texture(c, 0, format::RGB565, &[0xF800; 64])
            .unwrap();
    let both = |r: &mut Rig, px: u32, py: u32| {
        let s0 = Picture {
            at: SCREENS[0].at,
            ..Picture::screen(0)
        };
        let s1 = Picture {
            at: SCREENS[1].at,
            ..Picture::screen(0)
        };
        (r.px(s0, px, py) & 0xFF_FFFF, r.px(s1, px, py) & 0xFF_FFFF)
    };
    for k in 0..6u16 {
        // Odd frames move the quad (3D work), even ones change 2D only
        // outside the area; every third has both.
        let moved = k % 2 == 1 || k % 3 == 0;
        if moved {
            r.g.set(
                c,
                0,
                Some(&Quad::rect(
                    8 + 4 * i32::from(k),
                    16,
                    32,
                    32,
                    Fill::texture(tex),
                )),
            )
            .unwrap();
        }
        let bar = Rect::new(0, 0, 480, 32);
        let colour = if k % 2 == 0 { WHITE } else { 0xFF00_FF00 };
        let mut f = Frame::new();
        f.damage(bar);
        f.push(Cmd::Fill {
            r: bar,
            color: colour,
        });
        assert_eq!(r.frame(&f), Step::Shown, "frame {k}");
        if moved {
            assert_eq!(
                r.shown().at,
                SCREENS[0].at,
                "frame {k}: 3D shown from screen 0"
            );
        }
        // Both screens hold the whole frame: 2D's bar, the scene's quad.
        assert_eq!(r.on_screen(5, 5), colour & 0xFF_FFFF, "frame {k}");
        let (a, b) = both(&mut r, 210, 310);
        assert_eq!(
            (a, b),
            (BLUE & 0xFF_FFFF, BLUE & 0xFF_FFFF),
            "frame {k}: the background"
        );
    }
    // The last quad, at 8 + 4 * 5 = 28 in the area, in both screens.
    let at = u32::from(x) + 28 + 16;
    assert_eq!(
        both(&mut r, at, 336),
        (0xFF_0000, 0xFF_0000),
        "the quad carried"
    );
    // A 2D frame with no 3D work may flip to screen 1: the scene is current
    // there.
    let bar = Rect::new(0, 0, 480, 32);
    let mut f = Frame::new();
    f.damage(bar);
    f.push(Cmd::Fill {
        r: bar,
        color: WHITE,
    });
    assert_eq!(r.frame(&f), Step::Shown);
    assert_eq!(r.on_screen(at, 336), 0xFF_0000);
    assert_eq!(r.on_screen(210, 310), BLUE & 0xFF_FFFF);
}

/// R190 (C71 R-B): a scene opened while 2D frames have screen 1 on screen
/// brings screen 0 back before the 3D core works, the frame whole there.
#[test]
fn a_scene_opened_on_screen_1_starts_with_screen_0_shown() {
    let mut r = rig();
    let bar = Rect::new(0, 0, 480, 32);
    for k in 0..6u16 {
        let colour = if k % 2 == 0 { 0xFF00_00FF } else { WHITE };
        let mut f = Frame::new();
        f.damage(bar);
        f.push(Cmd::Fill {
            r: bar,
            color: colour,
        });
        assert_eq!(r.frame(&f), Step::Shown, "2D frame {k}");
        if r.shown().at == SCREENS[1].at {
            break;
        }
    }
    assert_eq!(r.shown().at, SCREENS[1].at, "2D frames flip to screen 1");
    let shown_bar = r.on_screen(5, 5);
    let c = r.g.client(64 * 1024).unwrap();
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    r.g.set_background(c, Some(BLUE)).unwrap();
    let tex =
        r.g.upload_texture(c, 0, format::RGB565, &[0xF800; 64])
            .unwrap();
    r.g.set(c, 0, Some(&Quad::rect(40, 16, 32, 32, Fill::texture(tex))))
        .unwrap();
    let mut step = r.frame(&Frame::new());
    for _ in 0..3 {
        if step == Step::Shown {
            break;
        }
        step = r.frame(&Frame::new());
    }
    assert_eq!(step, Step::Shown, "the 3D frame");
    assert_eq!(r.shown().at, SCREENS[0].at, "3D shown from screen 0");
    assert_eq!(r.on_screen(5, 5), shown_bar, "the 2D frame kept");
    assert_eq!(
        r.on_screen(u32::from(x) + 40 + 16, 336),
        0xFF_0000,
        "the quad"
    );
}

#[test]
fn one_job_at_a_time() {
    let mut r = rig();
    let c = r.g.client(0).unwrap();
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    let step =
        r.g.frame(&fill(Rect::new(0, 0, 480, 32), WHITE), &mut r.clock);
    assert!(matches!(step, Ok(Step::Wait(_))), "{step:?}");
    assert_eq!(r.g.frame(&Frame::new(), &mut r.clock), Err(Error::Busy));
    assert_eq!(r.g.set(c, 0, None), Err(Error::Busy));
    assert_eq!(r.g.close_scene(c), Err(Error::Busy));
    assert!(!r.g.idle(u32::MAX / 2));
}

#[test]
fn a_3d_hang_resets_the_mbx_and_the_2d_engine_carries_on() {
    let mut r = rig();
    let c = r.g.client(0).unwrap();
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    assert_eq!(r.frame(&Frame::new()), Step::Shown);
    r.g.set(c, 0, Some(&Quad::rect(0, 0, 8, 16, Fill::Flat(BLUE))))
        .unwrap();
    r.g.two_d().parts().0.regs.three.hang_next = true;
    assert_eq!(r.frame(&Frame::new()), Step::Recovered);
    // The 2D engine works after the shared reset, and the scene comes
    // back whole.
    assert_eq!(
        r.frame(&fill(Rect::new(0, 600, 480, 40), 0xFF00_FF00)),
        Step::Shown
    );
    assert_eq!(r.on_screen(5, 610), 0x00_FF00);
    assert_eq!(r.on_screen(202, 306), BLUE & 0xFF_FFFF);
}

/// The model engine's FIFO reported full for good: the next submit stalls.
fn stall(two: &mut Mbx2dRenderer<Both, Held>) {
    two.parts().0.regs.two.full_reads = u32::MAX;
}

/// A frame that moves the scene's quad to `qx` and fills the top bar.
fn moved(r: &mut Rig, c: ClientId, tex: Handle, qx: i32, colour: u32) -> Frame {
    r.g.set(c, 0, Some(&Quad::rect(qx, 16, 32, 32, Fill::texture(tex))))
        .unwrap();
    let bar = Rect::new(0, 0, 480, 32);
    let mut f = Frame::new();
    f.damage(bar);
    f.push(Cmd::Fill {
        r: bar,
        color: colour,
    });
    f
}

#[test]
fn a_stalled_copy_between_the_screens_is_reported_and_the_next_frame_whole() {
    // The frame's copy (2D's changes and the scene's area together into
    // screen 0 behind the scan: a frame changing both goes by the copy).
    // A stall in 2D's own copy: `after_a_stall_...`.
    for nth in [1u8] {
        let mut r = rig();
        let c = r.g.client(64 * 1024).unwrap();
        let (x, y, w, h) = AREA;
        r.g.open_scene(c, x, y, w, h).unwrap();
        r.g.set_background(c, Some(BLUE)).unwrap();
        let tex =
            r.g.upload_texture(c, 0, format::RGB565, &[0xF800; 64])
                .unwrap();
        // Two frames so screen 0 is on screen and screen 1 drawn into.
        let f = moved(&mut r, c, tex, 8, WHITE);
        assert_eq!(r.frame(&f), Step::Shown);
        let f = moved(&mut r, c, tex, 12, WHITE);
        assert_eq!(r.frame(&f), Step::Shown);
        assert_eq!(r.g.copy_stalls(), 0);
        // The stalled frame is reported, never Shown.
        let f = moved(&mut r, c, tex, 20, 0xFF00_FF00);
        r.g.before_copy = Some((nth, stall));
        let step = r.frame(&f);
        r.g.two_d().parts().0.regs.two.full_reads = 0;
        assert_eq!(step, Step::Recovered, "copy {nth}");
        assert_eq!(r.g.copy_stalls(), 1, "copy {nth}: counted");
        // The next frame (the client's same list) shows it all, on both
        // screens.
        assert_eq!(r.frame(&f), Step::Shown, "copy {nth}");
        let qx = u32::from(x) + 20 + 16;
        assert_eq!(r.on_screen(qx, 336), 0xFF_0000, "copy {nth}: the quad");
        assert_eq!(r.on_screen(5, 5), 0x00_FF00, "copy {nth}: 2D's bar");
        for s in SCREENS {
            let pic = Picture {
                at: s.at,
                ..Picture::screen(0)
            };
            assert_eq!(r.px(pic, qx, 336) & 0xFF_FFFF, 0xFF_0000, "copy {nth}");
            assert_eq!(r.px(pic, 5, 5) & 0xFF_FFFF, 0x00_FF00, "copy {nth}");
        }
        assert_eq!(r.g.copy_stalls(), 1, "copy {nth}");
    }
}

#[test]
fn closing_the_scene_gives_its_area_back_and_the_clock_goes_off_when_idle() {
    let mut r = rig();
    let c = r.g.client(0).unwrap();
    assert!(!r.g.idle(0), "no scene");
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    r.g.set_background(c, Some(BLUE)).unwrap();
    assert_eq!(r.frame(&Frame::new()), Step::Shown);
    assert_eq!(r.on_screen(210, 310), BLUE & 0xFF_FFFF);
    let later = r.clock.0.get() + 200_000;
    assert!(r.g.idle(later));
    assert_eq!(r.g.two_d().parts().0.regs.read32(MBXCLK) & 3, 1, "2D only");
    r.g.close(c).unwrap();
    // The next frames redraw the area as 2D's.
    assert_eq!(r.frame(&Frame::new()), Step::Shown);
    assert_eq!(r.on_screen(210, 310), GREY & 0xFF_FFFF);
    let d = r.g.client(0).unwrap();
    r.g.open_scene(d, x, y, w, h).unwrap();
}

/// One opaque pixel: a command that is never part of the background.
static DOT: rp_draw::Image = rp_draw::Image {
    w: 1,
    h: 1,
    px: &[0xFF00_0000],
};

/// A tap's answer as the shell draws one: the screen's base (unchanged, so
/// the background is kept), something drawn over it (a dot: an icon, text),
/// and `r` filled over that, damaged. A fill over nothing but the
/// background would be part of it, and a change to it redraws everything.
fn tap(r: Rect, c: u32) -> Frame {
    let mut f = Frame::new();
    f.damage(r);
    f.push(Cmd::Fill {
        r: Rect::new(0, 0, 480, 640),
        color: GREY,
    });
    f.push(Cmd::Image {
        x: r.x,
        y: r.y,
        img: &DOT,
    });
    f.push(Cmd::Fill { r, color: c });
    f
}

#[test]
fn a_2d_change_with_no_scene_is_copied_into_the_shown_screen_behind_the_scan() {
    // R115 part 2 (approval 2026-10-30): no flip and no wait for the
    // blanking. The frame is drawn into screen 1, its changed rectangles
    // copied into screen 0 (shown) at a line the copy stays behind the
    // scan; screen 0 never leaves the screen, both screens hold the frame,
    // and a scene opened afterwards needs no flip back.
    let mut r = rig();
    let screen0 = SCREENS[0].at;
    // The first frame (the whole screen) and a tap-sized change after it.
    assert_eq!(r.frame(&tap(Rect::new(0, 0, 480, 32), WHITE)), Step::Shown);
    assert_eq!(r.frame(&tap(Rect::new(0, 0, 480, 32), BLUE)), Step::Shown);
    let st0 = r.g.starts();
    // The first frame (the whole screen) flipped; from then on the
    // picture shown, whichever it is, takes every change by the copy.
    let shown = r.shown().at;
    let mut drawn_at = 0;
    for (k, (y, colour)) in [(100u16, BLUE), (420, WHITE), (560, BLUE)]
        .into_iter()
        .enumerate()
    {
        r.clock.set(at_line(&r, 300 + 100 * k as u64));
        let rect = Rect::new(40, y, 160, 48);
        let mut step = r.g.frame(&tap(rect, colour), &mut r.clock).unwrap();
        for _ in 0..100 {
            assert_eq!(
                r.shown().at,
                shown,
                "change {k}: the same picture shown throughout"
            );
            match step {
                Step::Wait(t) => {
                    r.clock.set(t);
                    step = r.g.poll(&mut r.clock);
                }
                _ => break,
            }
        }
        assert_eq!(step, Step::Shown, "change {k}");
        let line = r.g.starts().last_2d_line.expect("copied");
        // Only the tap's rectangle drawn (the background kept), so only it
        // copied, from a line inside its own window (behind the scan).
        assert_eq!(r.g.two_d().drawn(), &[rect], "change {k}");
        let (from, to) = r.g.copy_window(&[rect]).unwrap();
        assert!(
            (from..=to).contains(&line),
            "change {k}: {line} in {from}-{to}"
        );
        for s in SCREENS.iter().take(2) {
            let pic = Picture {
                at: s.at,
                ..Picture::screen(0)
            };
            assert_eq!(
                r.px(pic, 100, u32::from(y) + 10) & 0xFF_FFFF,
                colour & 0xFF_FFFF,
                "change {k}: both screens hold it"
            );
        }
        drawn_at += 1;
    }
    let st = r.g.starts();
    assert_eq!(
        st.two_d_behind - st0.two_d_behind,
        drawn_at,
        "each by the copy"
    );
    assert_eq!(st.flips_waited, st0.flips_waited, "no flip");
    assert_eq!(st.two_d_now, st0.two_d_now, "none at once");
    // Polled a few lines before its window opens (a caller waking late):
    // the copy waits those lines on the CPU and lands now, not a refresh
    // later.
    let rect = Rect::new(40, 100, 160, 48);
    let (from, _) = r.g.copy_window(&[rect]).unwrap();
    r.clock
        .set(at_line(&r, u64::from(from) - 8) - 645 * LINE_NS as u32 / 1000 - 1);
    let t0 = r.clock.0.get();
    assert_eq!(
        r.g.frame(&tap(rect, WHITE), &mut r.clock).unwrap(),
        Step::Shown
    );
    assert!(
        r.clock.0.get() - t0 < FLIP_LEAD_US,
        "waited only the few lines"
    );
    assert_eq!(r.shown().at, shown);
    // A large change (over a quarter of the screen) flips instead.
    let before = r.g.starts();
    let _ = r.frame(&tap(Rect::new(0, 0, 480, 400), BLUE));
    let after = r.g.starts();
    assert_eq!(after.two_d_behind, before.two_d_behind, "not copied");
    assert_eq!(after.flips_waited, before.flips_waited + 1, "flipped");
    assert_eq!(after.flips_large, before.flips_large + 1, "as large");
    // A small change right after a flip copies into the picture the flip
    // showed (it doesn't flip back: today-0015's every-frame flips).
    let shown = r.shown().at;
    let before = r.g.starts();
    let _ = r.frame(&tap(Rect::new(40, 100, 160, 48), WHITE));
    assert_eq!(r.shown().at, shown, "no flip back");
    assert_eq!(r.g.starts().two_d_behind, before.two_d_behind + 1);
    // A scene opened now is drawn with screen 0 shown (C71 R-B).
    let _ = scene(&mut r);
    let _ = r.frame(&Frame::new());
    assert_eq!(r.shown().at, screen0);
    assert_eq!(r.on_screen(210, 310), BLUE & 0xFF_FFFF, "the scene drawn");
}

/// The clock (us) at which the modelled scan reaches `line` of the
/// refresh after the clock's own.
fn at_line(r: &Rig, line: u64) -> u32 {
    let now = u64::from(r.clock.0.get());
    let refresh = (now * 1000 / LINE_NS) / 645;
    ((refresh + 1) * 645 + line)
        .saturating_mul(LINE_NS)
        .div_ceil(1000) as u32
}

#[test]
fn a_2d_flip_is_the_chips_own_where_the_plane_is_alone() {
    // R610: a 2D frame done early in the scan is posted at once; the old
    // picture shows until line 643, the caller sleeps past it, and a wake
    // most of a refresh late loses nothing.
    let mut r = rig();
    r.g.copies.reset();
    r.g.two_d()
        .post_flips(Some(rp_vram_map::FLIP_LIST.at as usize));
    let mut before = r.shown().at;
    for late in [0u32, 5_000, 12_000] {
        r.clock.set(at_line(&r, 100));
        let t0 = r.clock.0.get();
        let step =
            r.g.frame(&fill(Rect::new(0, 0, 480, 32), WHITE), &mut r.clock)
                .unwrap();
        assert!(r.clock.0.get() - t0 < 100, "the CPU waited");
        let Step::Wait(t) = step else {
            panic!("{step:?}: not posted");
        };
        assert!(
            t.abs_diff(t0 + 544 * LINE_NS as u32 / 1000) <= 60,
            "{t0} {t}"
        );
        r.clock.set(t - 100);
        assert!(matches!(r.g.poll(&mut r.clock), Step::Wait(_)));
        assert_eq!(r.shown().at, before, "the old picture until line 643");
        assert!(r.g.busy());
        r.clock.set(t + late);
        assert_eq!(r.g.poll(&mut r.clock), Step::Shown);
        assert_ne!(r.shown().at, before, "flipped");
        before = r.shown().at;
        assert!(!r.g.busy());
    }
    let st = r.g.starts();
    assert_eq!((st.flips_posted, st.flips_waited), (3, 3));
    assert_eq!(r.g.two_d().late_flips, 0);
}

#[test]
fn a_display_that_ignores_lists_gets_its_flips_written() {
    // The emulator's (rp-v0.55.0): the first posted flip is written by the
    // CPU two refreshes later, and every one after it as before R610.
    let mut r = rig();
    r.g.copies.reset();
    r.g.two_d()
        .post_flips(Some(rp_vram_map::FLIP_LIST.at as usize));
    r.g.two_d().parts().0.regs.no_lists = true;
    for k in 0..3 {
        r.clock.set(at_line(&r, 100));
        let (before, t0) = (r.shown().at, r.clock.0.get());
        assert_eq!(r.frame(&fill(Rect::new(0, 0, 480, 32), WHITE)), Step::Shown);
        assert_ne!(r.shown().at, before, "flip {k}");
        let most = if k == 0 { 4 } else { 1 } * REFRESH_US;
        assert!(r.clock.0.get() - t0 <= most, "flip {k}");
        r.g.copies.reset();
    }
    let st = r.g.starts();
    assert_eq!((st.flips_posted, st.flips_refused), (0, 1));
    let spun = r.g.two_d().line_wait_worst;
    assert!(spun < 100, "slept to the lines, not spun: {spun} us");
}

#[test]
fn a_refused_flip_seen_to_late_sleeps_to_the_flip_lines() {
    // The loop comes back mid-screen to a posted flip the display never
    // took (emu-today-tear, 2026-12-25: from line 403, 6,155 us spun).
    let mut r = rig();
    r.g.copies.reset();
    r.g.two_d()
        .post_flips(Some(rp_vram_map::FLIP_LIST.at as usize));
    r.g.two_d().parts().0.regs.no_lists = true;
    r.clock.set(at_line(&r, 100));
    let (before, t0) = (r.shown().at, r.clock.0.get());
    let mut step =
        r.g.frame(&fill(Rect::new(0, 0, 480, 32), WHITE), &mut r.clock)
            .unwrap();
    while r.clock.0.get() - t0 <= 2 * REFRESH_US {
        r.clock.set(r.clock.0.get() + 1_000);
        if r.clock.0.get() - t0 <= 2 * REFRESH_US {
            step = r.g.poll(&mut r.clock);
        }
    }
    assert!(matches!(step, Step::Wait(_)));
    r.clock.set(at_line(&r, 403));
    while let Step::Wait(t) = r.g.poll(&mut r.clock) {
        r.clock.set(t);
    }
    assert_ne!(r.shown().at, before);
    assert_eq!(r.g.starts().flips_refused, 1);
    let spun = r.g.two_d().line_wait_worst;
    assert!(spun < 100, "from line 403: {spun} us spun");
    assert_eq!(r.g.two_d().late_flips, 0);
}

#[test]
fn a_2d_flip_waits_for_the_blanking_without_the_cpu() {
    // R115 (approval 2026-10-30): a 2D frame (no scene) done early in the
    // scan isn't flipped by spinning until the blanking: the poll returns
    // at once with a wait until the scan is FLIP_LEAD_US (86 lines) from
    // it, the flip still written only in the blanking. With no copy timed
    // (the flip is the copy path's fallback, R115 part 2).
    let mut r = rig();
    r.g.copies.reset();
    r.clock.set(at_line(&r, 100));
    let before = r.shown().at;
    let late = r.g.two_d().late_flips;
    let step =
        r.g.frame(&fill(Rect::new(0, 0, 480, 32), WHITE), &mut r.clock)
            .unwrap();
    let lead = u64::from(FLIP_LEAD_US * 1000).div_ceil(LINE_NS);
    assert_eq!(lead, 86);
    let from = at_line(&r, 643 - lead) - 645 * LINE_NS as u32 / 1000 - 1;
    let Step::Wait(t) = step else {
        panic!("{step:?}: the flip spun the CPU");
    };
    assert!(
        t.abs_diff(from) <= 1,
        "{t} against {from}: a wait until line 557"
    );
    assert!(r.g.busy());
    assert_eq!(r.shown().at, before, "not flipped yet");
    assert_eq!(r.g.two_d().late_flips, late);
    // Polled again before line 557 (a pass of the caller's loop): still
    // waiting, nothing written.
    r.clock.set(t - 1_000);
    assert!(matches!(r.g.poll(&mut r.clock), Step::Wait(_)));
    assert_eq!(r.shown().at, before);
    // Polled in the blanking: flipped at once, not late, not slipped.
    r.clock
        .set(at_line(&r, 641) - 645 * LINE_NS as u32 / 1000 - 1);
    assert_eq!(r.g.poll(&mut r.clock), Step::Shown);
    assert_eq!(mixed(&mut r), [], "never on the lines still being sent");
    assert_ne!(r.shown().at, before, "flipped");
    assert_eq!(r.g.two_d().late_flips, late, "in the blanking");
    assert!(!r.g.busy());
    let st = r.g.starts();
    assert_eq!((st.flips_waited, st.flips_slipped), (1, 0));
    assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF);
    // A caller that polls only a refresh and more later: flipped then, in
    // its blanking, and counted as slipped.
    r.g.copies.reset();
    let before = r.shown().at;
    r.clock.set(at_line(&r, 100));
    let _ =
        r.g.frame(&fill(Rect::new(0, 0, 480, 32), BLUE), &mut r.clock)
            .unwrap();
    r.clock.set(at_line(&r, 642));
    assert_eq!(r.g.poll(&mut r.clock), Step::Shown);
    assert_ne!(r.shown().at, before);
    assert_eq!(r.g.starts().flips_slipped, 1);
}

/// The ruling of 2026-11-12 on R191: a client's screen kept as it leaves
/// it; a return started from it shows the kept screen with only the
/// frame's damage drawn over it, by `frame` or by a commit (one with
/// nothing changed since included); only the keeper may start from it, a
/// start is one call's (taken even when refused as busy), and one that
/// turned unusable draws the frame whole.
#[test]
fn a_return_starts_from_the_kept_screen_for_its_keeper_only() {
    let mut r = rig();
    let a = r.g.client(4096).unwrap();
    let b = r.g.client(4096).unwrap();
    // Today: blue with a white bar.
    let today = |damage: Option<Rect>| {
        let mut f = scene_2d(false, damage);
        f.push(Cmd::Fill {
            r: Rect::new(0, 100, 480, 40),
            color: BLUE,
        });
        f
    };
    assert_eq!(
        r.frame(&today(Some(Rect::new(0, 0, 480, 640)))),
        Step::Shown
    );
    assert_eq!(
        r.g.seed_next_frame(a),
        Err(Error::BadHandle),
        "nothing kept"
    );
    // Left: kept by the next frame, another screen (grey) drawn twice.
    r.g.keep_screen(a).unwrap();
    let away = fill(Rect::new(0, 0, 480, 640), GREY);
    r.frame(&away);
    r.frame(&away);
    assert_eq!(r.on_screen(10, 110), GREY & 0xFF_FFFF);
    assert_eq!(
        r.g.seed_next_frame(b),
        Err(Error::BadHandle),
        "another client's"
    );
    // Back by `frame`, nothing marked: the kept screen.
    r.g.seed_next_frame(a).unwrap();
    r.frame(&today(None));
    assert!(r.g.two_d().last.seeded);
    assert_eq!(r.on_screen(10, 10), WHITE & 0xFF_FFFF);
    assert_eq!(r.on_screen(10, 110), BLUE & 0xFF_FFFF);
    assert_eq!(r.on_screen(10, 300), GREY & 0xFF_FFFF);
    // A start is the next call's: that call refused, it is gone.
    r.g.keep_screen(a).unwrap();
    r.frame(&away);
    r.g.seed_next_frame(a).unwrap();
    r.g.close(b).unwrap();
    assert_eq!(
        r.g.frame_commit(b, &today(None), None, false, &mut r.clock),
        Err(Error::NoClient)
    );
    r.frame(&away);
    assert!(!r.g.two_d().last.seeded);
    assert_eq!(r.on_screen(10, 110), GREY & 0xFF_FFFF);
    // Back by a commit with nothing changed: the kept screen all the same.
    r.g.seed_next_frame(a).unwrap();
    let mut step =
        r.g.frame_commit(a, &today(None), None, false, &mut r.clock)
            .unwrap();
    for _ in 0..10_000 {
        if !r.g.commit_pending() && !r.g.busy() {
            break;
        }
        if let Step::Wait(t) = step {
            r.clock.set(t);
        }
        step = r.g.poll(&mut r.clock);
    }
    assert!(r.g.two_d().last.seeded);
    assert_eq!(r.on_screen(10, 110), BLUE & 0xFF_FFFF);
    // Asked for, then the wallpaper changed: drawn whole, marked or not.
    r.g.keep_screen(a).unwrap();
    r.frame(&away);
    r.g.seed_next_frame(a).unwrap();
    r.g.two_d().wallpaper_changed();
    r.frame(&today(None));
    assert!(!r.g.two_d().last.seeded);
    assert_eq!(r.on_screen(10, 110), BLUE & 0xFF_FFFF);
    assert_eq!(r.on_screen(10, 10), WHITE & 0xFF_FFFF);
    // Composed ahead while away (nothing shown changes), then back from it.
    r.frame(&away);
    r.frame(&away);
    let mut ahead = today(Some(Rect::new(0, 0, 480, 640)));
    ahead.push(Cmd::Fill {
        r: Rect::new(0, 400, 480, 20),
        color: WHITE,
    });
    let mut step = r.g.compose_kept(a, &ahead, &mut r.clock).unwrap();
    while r.g.busy() {
        if let Step::Wait(t) = step {
            r.clock.set(t);
        }
        step = r.g.poll(&mut r.clock);
    }
    assert!(r.g.two_d().kept_ok(), "usable once landed");
    assert_eq!(
        r.on_screen(10, 410),
        GREY & 0xFF_FFFF,
        "nothing shown changed"
    );
    r.frame(&away);
    r.g.seed_next_frame(a).unwrap();
    let mut back = today(None);
    back.push(Cmd::Fill {
        r: Rect::new(0, 400, 480, 20),
        color: WHITE,
    });
    r.frame(&back);
    assert!(r.g.two_d().last.seeded);
    assert_eq!(r.on_screen(10, 410), WHITE & 0xFF_FFFF);
    assert_eq!(r.on_screen(10, 110), BLUE & 0xFF_FFFF);
    assert_eq!(r.on_screen(10, 300), GREY & 0xFF_FFFF);
}

/// R973: a ring face is taken from the page drawn for it a pass before. A
/// screen kept between the two leaves the kept picture usable with another
/// screen in it (Today left and come back to), and a new wallpaper leaves it
/// unusable: the number tells both from the page still there.
#[test]
fn a_kept_screen_is_known_by_its_number() {
    let mut r = rig();
    let a = r.g.client(4096).unwrap();
    let whole = Rect::new(0, 0, 480, 640);
    r.frame(&scene_2d(false, Some(whole)));
    r.frame(&scene_2d(false, None));
    assert_eq!(r.g.kept_number(), None, "nothing kept yet");
    let compose = |r: &mut Rig| {
        let page = fill(whole, GREY);
        let mut step = r.g.compose_kept(a, &page, &mut r.clock).unwrap();
        while r.g.busy() {
            if let Step::Wait(t) = step {
                r.clock.set(t);
            }
            step = r.g.poll(&mut r.clock);
        }
        r.g.kept_number()
    };
    let page = compose(&mut r);
    assert!(page.is_some());
    // Today's own frames between leave it.
    r.frame(&scene_2d(false, Some(Rect::new(0, 100, 480, 40))));
    assert_eq!(r.g.kept_number(), page, "the same page still there");
    // Today left: kept by the next frame drawn.
    r.g.keep_screen(a).unwrap();
    r.frame(&fill(whole, BLUE));
    let today = r.g.kept_number();
    assert!(today.is_some() && today != page, "usable, another screen");
    let again = compose(&mut r);
    assert!(again.is_some() && again != today && again != page);
    // A new wallpaper: none usable, and the page drawn over it is another.
    r.g.two_d().wallpaper_changed();
    assert_eq!(r.g.kept_number(), None);
    assert!(compose(&mut r).is_some_and(|n| Some(n) != again));
}

/// R589 (emu-happy 2026-12-06 and 2026-12-09: the ring opened from
/// Agenda's orb, "the kept picture turned unusable: drawn whole", 307,200
/// pixels converted): the screens' contents unknown (another engine's area
/// back: a scene closed, the 3D list's compose ended) never made the kept
/// picture unusable. A seeded frame copies it whole as its base, so what
/// the screens held before doesn't matter; only the kept picture's own
/// state (its wallpaper, a keep cut short, memory lost) does.
#[test]
fn a_return_starts_from_the_kept_screen_after_another_engine_drew() {
    let mut r = rig();
    let a = r.g.client(4096).unwrap();
    let mut today = scene_2d(false, Some(Rect::new(0, 0, 480, 640)));
    today.push(Cmd::Fill {
        r: Rect::new(0, 100, 480, 40),
        color: BLUE,
    });
    r.frame(&today);
    r.g.keep_screen(a).unwrap();
    let away = fill(Rect::new(0, 0, 480, 640), GREY);
    r.frame(&away);
    r.frame(&away);
    // Another engine drew the screens (the 3D list's compose, a scene).
    r.g.two_d().invalidate_all();
    r.g.seed_next_frame(a).unwrap();
    r.frame(&scene_2d(false, None));
    assert!(r.g.two_d().last.seeded, "the kept picture is as it was");
    assert_eq!(r.on_screen(10, 110), BLUE & 0xFF_FFFF);
    assert_eq!(r.on_screen(10, 300), GREY & 0xFF_FFFF);
    // The frame after brings the whole screen forward: still Today.
    r.frame(&scene_2d(false, None));
    assert_eq!(r.on_screen(10, 110), BLUE & 0xFF_FFFF);
}

#[test]
fn the_service_stays_small() {
    // It lives next to the 2D renderer and a frame (rp-today overflowed its
    // 24 KiB stack when the service held the renderer: 11 KiB here then;
    // 5.4 KiB with the 3D state inside, 2026-10-17). The 3D state is lent
    // only by programs that use 3D. Host sizes (64-bit) bound the device's.
    // 1,032 since 2026-11-14: the renderer's floor (an app's own window,
    // its backdrop picture) and the floor picture's slot, 40 bytes.
    // 1,056 since 2026-11-25: the 3D compose's lent RAM (R414), a slice.
    // 1,088 since 2026-12-02: each schedule's lower bounds (quality audit
    // C92), eight half-words in each of the two. 1,096 since 2026-12-05:
    // the memory epoch (a game's return heard by every client).
    let size = core::mem::size_of::<Graphics<'static, Both, m2::Mem>>();
    // 1,112 since 2026-12-06: a steady scene's plan and its put-off carry
    // (R571), 16 bytes. 1,128 since 2026-12-15: the renders' time by
    // target, on the die and in SDRAM (K9's measure), 16 bytes.
    // 1,144 since 2026-12-15 (later): K9's copy waits and their window,
    // the frames whose 2D part rode the scene's copy (1,168 with the last
    // one's rectangles).
    // 1,576 with K9's render costs by tile kind (32 kept, a measurement:
    // they go when K9 closes).
    // 1,640 since 2026-12-15: a steady scene's times kept through a late
    // look (R801), two half-words for each of eight frames in each of the
    // two schedules.
    // 1,704 since 2026-12-16: each time against its prediction (R479), as
    // many again; 1,744 with why frames weren't made ahead, counted (R824).
    // 1,768 later the same day: a list slid on the layer (R524), its
    // switch, picture, place and counts, 24 bytes (its glass, 1.3 KiB, in
    // the lent 3D state).
    // 1,784 since 2026-12-25: a posted flip's moment and two counts (R610),
    // and the looks that found the engine busy (V17), 16 bytes.
    // 1,800 since 2026-12-26: the pool's border between its two ends and
    // where it records what it is asked for (R1185), 16 bytes. 1,848 later
    // that day: a card flying off in the picture that fades (R1197), 48.
    assert!(size <= 1848, "{size} bytes");
}

#[test]
fn without_3d_state_frames_are_2d_and_3d_is_refused() {
    let mem = m2::memory();
    let clock = SimClock::default();
    let bus = both(&mem, &clock);
    let mut two = Mbx2dRenderer::new(bus, held(&mem), Layout::X51V, now, 1);
    let row = [GREY; 480];
    for y in 0..640 {
        two.wallpaper_row(y, &row);
    }
    two.show(|_| {});
    two.dither = false;
    let mut r = Rig {
        g: Graphics::new(
            std::boxed::Box::leak(std::boxed::Box::new(two)),
            Pool::new(POOL),
            None,
        ),
        mem,
        clock,
    };
    let c = r.g.client(4096).unwrap();
    let (x, y, w, h) = AREA;
    assert_eq!(r.g.open_scene(c, x, y, w, h), Err(Error::No3d));
    assert_eq!(
        r.g.upload_texture(c, 0, format::RGB565, &texels()),
        Err(Error::No3d)
    );
    assert_eq!(r.g.used(c), 0);
    assert_eq!(r.frame(&fill(Rect::new(0, 0, 480, 32), BLUE)), Step::Shown);
    assert_eq!(r.on_screen(10, 10), BLUE & 0xFF_FFFF);
    assert!(!r.g.idle(0));
    r.g.close(c).unwrap();
}

#[test]
fn compressed_textures_count_at_their_size() {
    // PVRTC 4 bpp: a 16 x 16 texture is 128 bytes against the quota (16-bit
    // texels: 512); 32-bit texels count 4 a texel.
    let mut r = rig();
    let c = r.g.client(128 + 256).unwrap();
    let blocks = [0u32, 0xFC00_FC00].repeat(16);
    r.g.upload_pvrtc(c, 1, format::PVRTC4, &blocks).unwrap();
    assert_eq!(r.g.used(c), 128);
    r.g.upload_texture32(c, 0, &[0xFFFF_0000; 64]).unwrap();
    assert_eq!(r.g.used(c), 384);
    assert_eq!(
        r.g.upload_texture(c, 0, format::RGB565, &texels()),
        Err(Error::Quota)
    );
}

#[test]
fn mipmapped_textures_count_their_levels() {
    let mut r = rig();
    let c = r.g.client(172).unwrap();
    r.g.upload_mipmapped(c, 0, format::RGB565, &texels())
        .unwrap();
    assert_eq!(r.g.used(c), 128 + 32 + 8 + 4);
    assert_eq!(
        r.g.upload_mipmapped(c, 0, format::RGB565, &texels()),
        Err(Error::Quota)
    );
}

/// The scene's renderer (R20's tests set its tile order).
fn scene_r(r: &mut Rig) -> &mut r3d::Renderer {
    &mut r
        .g
        .three_d
        .as_deref_mut()
        .unwrap()
        .scene
        .as_mut()
        .unwrap()
        .r
}

/// A scene in [`AREA`] on a blue background with a red quad: its texture.
fn scene(r: &mut Rig) -> (ClientId, Handle) {
    let c = r.g.client(64 * 1024).unwrap();
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    r.g.set_background(c, Some(BLUE)).unwrap();
    let tex =
        r.g.upload_texture(c, 0, format::RGB565, &[0xF800; 64])
            .unwrap();
    (c, tex)
}

/// Both screens hold the quad at `qx` in the area and 2D's bar `bar`.
fn both_hold(r: &Rig, qx: i32, bar: u32, what: &str) {
    let x = u32::from(AREA.0) + qx as u32 + 16;
    for (k, s) in SCREENS.iter().enumerate() {
        let pic = Picture {
            at: s.at,
            ..Picture::screen(0)
        };
        let px = |x, y| r.px(pic, x, y) & 0xFF_FFFF;
        assert_eq!(px(x, 336), 0xFF_0000, "{what}: the quad in screen {k}");
        assert_eq!(px(210, 310), BLUE & 0xFF_FFFF, "{what}: screen {k}");
        assert_eq!(px(5, 5), bar & 0xFF_FFFF, "{what}: 2D in screen {k}");
    }
}

/// The 2D scene `moved` draws, unchanged (no damage): a frame with the
/// 3D scene's change only.
/// The scene's quad moved to `qx` with 2D unchanged (`still`): a frame the
/// scan can lead (2D's and the scene's changes together go by the copy).
fn scene_only(r: &mut Rig, c: ClientId, tex: Handle, qx: i32) -> Frame {
    r.g.set(c, 0, Some(&Quad::rect(qx, 16, 32, 32, Fill::texture(tex))))
        .unwrap();
    still(WHITE)
}

fn still(colour: u32) -> Frame {
    let mut f = Frame::new();
    f.push(Cmd::Fill {
        r: Rect::new(0, 0, 480, 32),
        color: colour,
    });
    f
}

/// The scene's band of screen rows.
fn band() -> (u32, u32) {
    (u32::from(AREA.1), u32::from(AREA.3))
}

#[test]
fn the_divide_1_cures_are_on_for_renders_into_screen_1_alone_and_off_by_default() {
    // R121 (the pick 2026-10-30): at divide 1 a render into SDRAM (screen
    // 1, the copy fallback) needs the underlay and the alpha-0 overlay; a
    // render into screen 0 (on die) needs neither, and the overlay would
    // cost ~3 ms there. The pictures are the same either way.
    for on in [false, true] {
        let mut r = rig();
        let (c, tex) = scene(&mut r);
        copies_timed(&mut r);
        r.g.sdram_cures(on);
        let (mut aside, mut behind) = (0, 0);
        for k in 0..12 {
            let f = if k == 0 {
                moved(&mut r, c, tex, 4, WHITE)
            } else {
                scene_only(&mut r, c, tex, 4 + 2 * k)
            };
            let before = r.g.starts();
            assert_eq!(r.frame(&f), Step::Shown, "frame {k}");
            let after = r.g.starts();
            let (under, over) = (scene_r(&mut r).underlay(), scene_r(&mut r).overlay());
            if after.screen1 > before.screen1 {
                assert_eq!((under, over), (on, on), "frame {k}: into screen 1");
                aside += 1;
            } else {
                assert_eq!(after.behind, before.behind + 1, "frame {k}");
                assert_eq!((under, over), (false, false), "frame {k}: into screen 0");
                behind += 1;
            }
            both_hold(&r, 4 + 2 * k, WHITE, "frame");
        }
        assert!(aside >= 1 && behind >= 9, "{aside} {behind}");
    }
}

/// The cures by the clock (the default; ADR-0035 amendment proposed
/// 2026-11-06): renders into screen 1 take them at divide 1 above 74.75
/// MHz, never at divide 2 or at 74.75 / 1, and renders into screen 0 never;
/// the rung read from the 2700G's registers at each render.
#[test]
fn the_divide_1_cures_follow_the_clock_for_screen_1_renders() {
    use rp_drv_mbx_display::clock::{self, COREPLL};
    // (COREPLL, MBXCLK, cures wanted into screen 1)
    let cases = [
        (11 << 7 | 1 << 4 | 1, 0x2, true),           // 143.00 / 1
        (23 << 7 | 2 << 4 | 1, 0x2, true),           // 149.50 / 1
        (23 << 7 | 2 << 4 | 1, 1 << 2 | 0x2, false), // 149.50 / 2
        (0xBC1, 0x2, false),                         // 74.75 / 1
        (0xBB1, 1 << 2 | 0x2, false),                // Windows Mobile's 99.67 / 2
    ];
    for (pll, mbxclk, want) in cases {
        let mut r = rig();
        let (c, tex) = scene(&mut r);
        copies_timed(&mut r);
        {
            let regs = &mut r.g.two_d().parts().0.regs;
            regs.write32(COREPLL, pll);
            let _ = clock::restore(regs, mbxclk);
        }
        let (mut aside, mut behind) = (0, 0);
        for k in 0..12 {
            let f = if k == 0 {
                moved(&mut r, c, tex, 4, WHITE)
            } else {
                scene_only(&mut r, c, tex, 4 + 2 * k)
            };
            let before = r.g.starts();
            assert_eq!(r.frame(&f), Step::Shown, "frame {k}");
            let after = r.g.starts();
            let (under, over) = (scene_r(&mut r).underlay(), scene_r(&mut r).overlay());
            if after.screen1 > before.screen1 {
                assert_eq!(
                    (under, over),
                    (want, want),
                    "pll 0x{pll:x} mbxclk 0x{mbxclk:x}: into screen 1"
                );
                aside += 1;
            } else {
                assert_eq!((under, over), (false, false), "into screen 0");
                behind += 1;
            }
            both_hold(&r, 4 + 2 * k, WHITE, "frame");
        }
        assert!(aside >= 1 && behind >= 9, "{aside} {behind}");
    }
}

/// R571: a scene whose frames are alike (the carousel's ring) starts each
/// behind the scan from the steady band, tear-free for every time in it,
/// and puts off the carry into screen 1; the next thing that needs screen
/// 1 (2D's frame, with or without the scene's own change) finds it level.
#[test]
fn a_steady_scene_s_frames_put_their_carry_off_until_screen_1_is_needed() {
    for with_scene in [false, true] {
        let mut r = rig();
        let (c, tex) = scene(&mut r);
        copies_timed(&mut r);
        r.g.scene_steady(c, true);
        let mut put_off = 0;
        for k in 0..14 {
            let f = if k == 0 {
                moved(&mut r, c, tex, 4, WHITE)
            } else {
                scene_only(&mut r, c, tex, 4 + 2 * k)
            };
            let before = r.g.starts();
            let times = r.g.sched.band_steady();
            assert_eq!(r.frame(&f), Step::Shown, "frame {k}");
            let after = r.g.starts();
            assert_eq!(r.shown().at, SCREENS[0].at, "frame {k}");
            let x = u32::from(AREA.0) + (4 + 2 * k) as u32 + 16;
            assert_eq!(r.on_screen(x, 336), 0xFF_0000, "frame {k}: on screen");
            if after.carries_put_off > before.carries_put_off {
                assert_eq!(after.behind, before.behind + 1, "frame {k}");
                let line = after.last_line.unwrap();
                let (fast, slow) = times.unwrap();
                for t in [fast, slow] {
                    assert!(
                        scan::tear_free_rows(&scan::X51V_60HZ, band(), line, t),
                        "frame {k}: a {t} us render from line {line}"
                    );
                }
                put_off += 1;
            }
        }
        assert!(put_off >= 8, "{put_off}");
        assert_eq!(r.g.starts().outran, 0);
        // 2D changes (and the scene with it, or not): both screens whole.
        let green = 0xFF00_FF00;
        let qx = if with_scene {
            let f = moved(&mut r, c, tex, 6, green);
            assert_eq!(r.frame(&f), Step::Shown);
            6
        } else {
            let bar = Rect::new(0, 0, 480, 32);
            let mut f = Frame::new();
            f.damage(bar);
            f.push(Cmd::Fill {
                r: bar,
                color: green,
            });
            assert_eq!(r.frame(&f), Step::Shown);
            4 + 2 * 13
        };
        both_hold(&r, qx, green, "after the steady frames");
    }
}

/// R571: a steady scene's next frame set and its lists made beside the
/// render before it: the 2700G's memory isn't written while the core reads
/// it, only the start is left to do, and each frame shown is the one set
/// in turn. A render that hangs loses nothing that was kept.
#[test]
fn a_steady_scene_s_next_frame_is_made_beside_its_last_one_s_render() {
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    copies_timed(&mut r);
    assert!(!r.g.scene_beside(c), "not a steady scene");
    r.g.scene_steady(c, true);
    let f = moved(&mut r, c, tex, 4, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    for k in 1..6 {
        let f = scene_only(&mut r, c, tex, 4 + 2 * k);
        assert_eq!(r.frame(&f), Step::Shown);
    }
    assert!(!r.g.scene_beside(c), "nothing rendering");
    let (mut made, mut hung) = (0, 0);
    let mut f = scene_only(&mut r, c, tex, 20);
    for k in 0..12 {
        let qx = 20 + 2 * k;
        r.g.two_d().parts().0.regs.three.hang_next = k == 6;
        let mut step = r.g.frame(&f, &mut r.clock).unwrap();
        let mut set = false;
        while let Step::Wait(t) = step {
            if !set && r.g.job_kind() == 4 {
                let before = r.mem.borrow().clone();
                assert!(r.g.scene_beside(c));
                f = scene_only(&mut r, c, tex, qx + 2);
                r.g.scene_made(&mut r.clock);
                assert!(*r.mem.borrow() == before, "frame {k}: written to");
                assert!(
                    matches!(r.g.set(c, 0, None), Err(crate::Error::Busy)),
                    "set again once made"
                );
                set = true;
            }
            r.clock.set(t);
            step = r.g.poll(&mut r.clock);
        }
        if set {
            assert!(r.g.scene_kept(c), "frame {k}");
            made += 1;
        } else {
            f = scene_only(&mut r, c, tex, qx + 2);
        }
        if k == 6 {
            assert_eq!(step, Step::Recovered);
            hung += 1;
            continue;
        }
        assert_eq!(step, Step::Shown, "frame {k}");
        let x = u32::from(AREA.0) + qx as u32 + 16;
        assert_eq!(r.on_screen(x, 336), 0xFF_0000, "frame {k}: on screen");
        assert_eq!(r.on_screen(x - 17, 336), BLUE & 0xFF_FFFF, "frame {k}");
    }
    assert!(made >= 8 && hung == 1, "{made} made beside a render");
}

/// R571: the steady band's slow side is 5/4 of the last frame once four
/// are known (never under the slowest x 11/10), where the spike rule's is
/// twice it; a 14.5 ms render then has a window on the ring's rows.
#[test]
fn the_steady_band_gives_a_render_near_a_refresh_long_a_window() {
    let mut s = scan::Schedule::new();
    for _ in 0..3 {
        s.record(14_500);
    }
    assert_eq!(s.band_steady(), s.band(), "three frames: the spike rule");
    s.record(14_500);
    assert_eq!(s.band(), Some((11_600, 29_000)));
    assert_eq!(s.band_steady(), Some((11_600, 18_125)));
    let rows = (40, 560);
    assert_eq!(
        scan::window_for(&scan::X51V_60HZ, s.band().unwrap(), rows),
        None
    );
    let (from, to) =
        scan::window_for(&scan::X51V_60HZ, s.band_steady().unwrap(), rows).expect("a window");
    for line in [from, to] {
        for t in [11_600, 14_500, 18_125] {
            assert!(
                scan::tear_free_rows(&scan::X51V_60HZ, rows, line, t),
                "{line} {t}"
            );
        }
    }
    // One slow frame among them: never under it x 11/10.
    s.record(20_000);
    s.record(14_500);
    assert_eq!(s.band_steady(), Some((11_600, 22_000)));
}

/// today-0138: a start whose window had narrowed to a few lines, its caller
/// waking a pass late each time, was missed ten refreshes running (168 ms):
/// met in the refresh it was planned for.
#[test]
fn a_narrow_start_is_met_by_a_caller_waking_late() {
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    copies_timed(&mut r);
    let f = moved(&mut r, c, tex, 4, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    for k in 0..8 {
        let q = Quad::rect(6 + 2 * k, 16, 32, 32, Fill::texture(tex));
        r.g.set(c, 0, Some(&q)).unwrap();
        // asked for ten lines after its window's end
        let (from, to) = (300, 303);
        r.clock.set(at_line(&r, u64::from(to) + 10));
        let t0 = r.clock.0.get();
        let mut step = r.g.arm(Start::Screen0 { from, to }, &mut r.clock);
        // (each wake 1.5 ms after the one asked for)
        while let Job::Armed { .. } = r.g.job {
            let Step::Wait(t) = step else { panic!() };
            assert!(r.clock.0.get() - t0 < 200_000, "frame {k}: never met");
            r.clock.set(t + 1_500);
            step = r.g.poll(&mut r.clock);
        }
        let took = r.clock.0.get() - t0;
        assert!(took < 18_000, "frame {k}: {took} us");
        let line = r.g.starts().last_line.unwrap();
        assert!((from..=to).contains(&line), "frame {k}: {line}");
        while let Step::Wait(t) = step {
            r.clock.set(t);
            step = r.g.poll(&mut r.clock);
        }
    }
}

#[test]
fn frames_the_scan_can_lead_start_behind_it_and_never_tear() {
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    copies_timed(&mut r);
    let mut seen_behind = 0;
    for k in 0..12 {
        // The scene alone changes after the first frame (2D's and the
        // scene's changes together go by the copy: the ruling).
        let f = if k == 0 {
            moved(&mut r, c, tex, 4, WHITE)
        } else {
            r.g.set(
                c,
                0,
                Some(&Quad::rect(4 + 2 * k, 16, 32, 32, Fill::texture(tex))),
            )
            .unwrap();
            still(WHITE)
        };
        let before = r.g.starts();
        let plan = r.g.sched.window(&scan::X51V_60HZ, true, band());
        assert_eq!(r.frame(&f), Step::Shown, "frame {k}");
        let after = r.g.starts();
        if let Some((from, to)) = plan.filter(|_| after.behind > before.behind) {
            let line = after.last_line.unwrap();
            // The device run's log (R110): the window, the start, the time.
            assert_eq!(after.last_window, Some((from, to)), "frame {k}");
            assert!(after.last_start_us.is_some() && after.last_render_us.is_some());
            // Started inside its window, behind the scan, on screen 0.
            assert_eq!(after.behind, before.behind + 1, "frame {k}");
            assert!(
                (from..=to).contains(&line),
                "frame {k}: {line} in {from}-{to}"
            );
            let (fast, slow) = r.g.sched.band().unwrap();
            for t in [fast, slow] {
                assert!(
                    scan::tear_free_rows(&scan::X51V_60HZ, band(), line, t),
                    "frame {k}: a {t} us render from line {line}"
                );
            }
            seen_behind += 1;
        } else {
            // No render history yet: the copy fallback (a copy timed).
            assert_eq!(after.screen1, before.screen1 + 1, "frame {k}");
        }
        assert_eq!(r.shown().at, SCREENS[0].at, "frame {k}: screen 0");
        both_hold(&r, 4 + 2 * k, WHITE, "frame");
    }
    assert!(seen_behind >= 9, "{seen_behind}");
    // The first frame (no history), and the one after it while 2D catches
    // its other screen up (a 2D change too: by the copy).
    assert!(r.g.starts().screen1 <= 2, "{:?}", r.g.starts());
    assert_eq!(r.g.starts().held, 0);
}

/// The open scene's next start, as its frame would plan it.
fn plan(r: &mut Rig) -> Option<Start> {
    let mut clock = r.clock.clone();
    r.g.plan_3d(true, &[], &mut clock)
}

#[test]
fn the_copy_is_on_and_option_1_and_the_blanking_start_are_gone() {
    // The ruling 2026-10-29 after GC2DF on the X51v: the copy on; a frame
    // the scan can't lead and no copy can place is held, never started on
    // screen 0 where it would tear.
    let mut r = rig();
    assert!(r.g.screen1_3d, "the copy on by default");
    let _ = scene(&mut r);
    scene_r(&mut r).set_tile_order(r3d::TileOrder::Checker);
    copies_timed(&mut r);
    assert!(matches!(plan(&mut r), Some(Start::Screen1 { .. })));
    r.g.allow_screen1_3d(false);
    assert_eq!(plan(&mut r), Some(Start::Hold));
    r.g.allow_screen1_3d(true);
    r.g.copies.reset();
    assert_eq!(plan(&mut r), Some(Start::Hold));
}

#[test]
fn with_the_copy_off_unplaceable_frames_are_held_and_2d_still_shows() {
    // A checkerboard order (the divide-1 cure) never starts behind the
    // scan; with the copy off (a clock whose soak hasn't passed), every
    // such frame is held: 2D's changes shown, the scene not rendered.
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    scene_r(&mut r).set_tile_order(r3d::TileOrder::Checker);
    r.g.allow_screen1_3d(false);
    for k in 0..4u32 {
        let colour = [WHITE, 0xFF00_FF00][k as usize % 2];
        let f = moved(&mut r, c, tex, 8 + 4 * k as i32, colour);
        assert_eq!(r.frame(&f), Step::Shown, "frame {k}");
        assert_eq!(r.shown().at, SCREENS[0].at, "frame {k}");
        assert_eq!(r.on_screen(5, 5), colour & 0xFF_FFFF, "frame {k}: 2D shown");
        assert_ne!(
            r.on_screen(232, 336),
            0xFF_0000,
            "frame {k}: no scene drawn"
        );
    }
    let st = r.g.starts();
    assert_eq!((st.behind, st.held, st.screen1), (0, 4, 0));
    assert_eq!(st.last_line, None, "nothing started on screen 0");
}

/// GC2DE's whole-screen copy at 149.50 / 2 (3,149 us), as the copies'
/// history.
fn copies_timed(r: &mut Rig) {
    r.g.copies.reset();
    r.g.copies.record(3_149);
}

#[test]
fn once_screen_1_is_proven_unplaceable_frames_render_there_and_are_copied_behind_the_scan() {
    // The ruling 2026-10-29: the frame renders into screen 1 with screen
    // 0 shown, then the area (and 2D's changes held in screen 1) is
    // copied into screen 0 at a line inside the copy's window. Screen 0
    // is shown throughout: nothing flips.
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    scene_r(&mut r).set_tile_order(r3d::TileOrder::Checker);
    r.g.allow_screen1_3d(true);
    copies_timed(&mut r);
    for (k, two_d) in [(0, true), (1, true), (2, false), (3, true), (4, false)] {
        let colour = if k % 2 == 0 { WHITE } else { 0xFF00_FF00 };
        let mut f = moved(&mut r, c, tex, 8 + 4 * k, colour);
        if !two_d {
            f = still(0xFF00_FF00);
        }
        let mut step = r.g.frame(&f, &mut r.clock).unwrap();
        let (mut aside_seen, mut window) = (false, None);
        for _ in 0..10_000 {
            assert_eq!(r.shown().at, SCREENS[0].at, "frame {k}: screen 0 shown");
            if let Job::Aside { from, to, .. } = r.g.job {
                aside_seen = true;
                window = Some((from, to));
            }
            match step {
                Step::Wait(t) => {
                    r.clock.set(t);
                    step = r.g.poll(&mut r.clock);
                }
                _ => break,
            }
        }
        assert_eq!(step, Step::Shown, "frame {k}");
        assert!(aside_seen, "frame {k}: rendered into screen 1");
        let (from, to) = window.expect("copied");
        let line = r.g.starts().last_copy_line.unwrap();
        assert!(
            (from..=to).contains(&line),
            "frame {k}: {line} in {from}-{to}"
        );
        assert_eq!(r.shown().at, SCREENS[0].at, "frame {k}: never flipped");
        assert!(r.g.two_d().landed().is_none(), "frame {k}: nothing held");
        let bar = if two_d { colour } else { 0xFF00_FF00 };
        both_hold(&r, 8 + 4 * k, bar, &format!("copied frame {k}"));
    }
    let st = r.g.starts();
    assert_eq!((st.behind, st.held, st.screen1), (0, 0, 5));
    assert_eq!(r.g.copy_stalls(), 0);
}

#[test]
fn the_copy_waits_for_its_window_and_lands_behind_the_scan() {
    // A whole-screen scene (the copy's window from GC2DE's time: lines
    // 557-637): however the render ends, the copy starts inside the
    // window, and a copy of that time from that line is tear-free.
    let mut r = rig();
    let c = r.g.client(64 * 1024).unwrap();
    r.g.open_scene(c, 0, 0, 480, 640).unwrap();
    r.g.set_background(c, Some(BLUE)).unwrap();
    scene_r(&mut r).set_tile_order(r3d::TileOrder::Checker);
    r.g.allow_screen1_3d(true);
    copies_timed(&mut r);
    let area = [(0, 640, 480 * 640)];
    let (from, to) =
        scan::copy_window(&scan::X51V_60HZ, r.g.copies.band().unwrap(), &area).unwrap();
    for k in 0..6u32 {
        let colour = [WHITE, BLUE][k as usize % 2];
        r.g.set_background(c, Some(colour)).unwrap();
        // Frames asked for at lines spread over the refresh.
        r.clock.set(r.clock.0.get() + 2_731 * k);
        assert_eq!(r.frame(&still(WHITE)), Step::Shown, "frame {k}");
        let line = r.g.starts().last_copy_line.unwrap();
        assert!((from..=to).contains(&line), "frame {k}: {line}");
        assert!(scan::tear_free_rows(
            &scan::X51V_60HZ,
            (0, 640),
            line,
            3_149
        ));
        assert_eq!(r.on_screen(240, 320), colour & 0xFF_FFFF, "frame {k}");
    }
    assert_eq!(r.g.starts().screen1, 6);
}

#[test]
fn before_any_copy_is_timed_frames_are_held_then_drawn() {
    // The copy on, but no copy's time known yet: the frame is held (2D
    // shown, the scene still dirty); once a copy is timed the next frame
    // draws it.
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    scene_r(&mut r).set_tile_order(r3d::TileOrder::Checker);
    r.g.copies.reset();
    let f = moved(&mut r, c, tex, 8, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    let st = r.g.starts();
    assert_eq!((st.held, st.screen1), (1, 0));
    assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF, "2D shown");
    assert_ne!(scene_r(&mut r).dirty(), 0, "the scene still to draw");
    copies_timed(&mut r);
    let f = moved(&mut r, c, tex, 12, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    assert_eq!(r.g.starts().screen1, 1);
    both_hold(&r, 12, WHITE, "after the hold");
}

#[test]
fn a_held_frame_keeps_the_scenes_last_picture_where_2d_drew_over_it() {
    // A frame drawn (the copy), then one held while 2D's frame paints a
    // green band across the area: the band shows outside the area, the
    // area keeps the scene's last picture (blue, the quad), never 2D's
    // layer under it. (2D's frame into screen 0 while screen 1 is shown:
    // `after_a_stall_2d_into_screen_0_is_shown_with_the_scene_drawn_again`.)
    for k in 0..1 {
        let mut r = rig();
        let (c, tex) = scene(&mut r);
        scene_r(&mut r).set_tile_order(r3d::TileOrder::Checker);
        copies_timed(&mut r);
        let f = moved(&mut r, c, tex, 8, WHITE);
        assert_eq!(r.frame(&f), Step::Shown);
        both_hold(&r, 8, WHITE, "drawn");
        if k == 1 {
            // A 2D-only change (outside the area) flips to screen 1: 2D's
            // next frame goes into screen 0, not shown.
            // (2D's first frames are drawn whole, over the area too.)
            for _ in 0..3 {
                if r.shown().at == SCREENS[1].at {
                    break;
                }
                assert_eq!(
                    r.frame(&fill(Rect::new(0, 600, 480, 40), WHITE)),
                    Step::Shown
                );
            }
            assert_eq!(r.shown().at, SCREENS[1].at, "screen 1 shown");
        }
        r.g.copies.reset();
        // The scene changes too (its quad moved), so its frame is held: 2D
        // under an opaque scene alone needs no render (R110 run 3).
        r.g.set(c, 0, Some(&Quad::rect(12, 16, 32, 32, Fill::texture(tex))))
            .unwrap();
        let band = Rect::new(0, 300, 480, 80);
        assert_eq!(r.frame(&scene_2d(true, Some(band))), Step::Shown);
        {
            assert_eq!(r.g.starts().held, 1, "case {k}");
            assert_eq!(r.shown().at, SCREENS[0].at, "case {k}");
            // 2D's band shown on every side of the area: left, right, above,
            // below (the area is 200-263 x 304-367).
            for (x, y) in [(100, 340), (400, 340), (232, 302), (232, 372)] {
                assert_eq!(r.on_screen(x, y), 0x00_FF00, "case {k}: ({x}, {y})");
            }
            assert_eq!(
                r.on_screen(100, 340),
                0x00_FF00,
                "the band outside the area"
            );
            assert_eq!(
                r.on_screen(210, 310),
                BLUE & 0xFF_FFFF,
                "the scene's background kept"
            );
            assert_eq!(r.on_screen(232, 336), 0xFF_0000, "the scene's quad kept");
        }
    }
}

/// Tests: the copy takes 1 ms on the clock.
fn copy_takes_a_ms(two: &mut Mbx2dRenderer<Both, Held>) {
    let now = &two.parts().0.regs.now;
    now.set(now.get() + 1_000);
}

#[test]
fn copies_are_timed_per_whole_screen_and_small_ones_left_out() {
    let mut r = rig();
    let [safe, other] = r.g.two_d().screens();
    r.g.copies.reset();
    // A quarter of the screen in 1 ms: 4 ms a whole screen.
    r.g.before_copy = Some((1, copy_takes_a_ms));
    assert!(r.g.copy_screens(other, safe, &[Rect::new(0, 0, 480, 160)], &mut r.clock));
    assert_eq!(r.g.copies.band().map(|b| b.0), Some(3_200), "4 ms x 4/5");
    // A small one (under an eighth) is mostly the blit's own cost: left out.
    r.g.before_copy = Some((1, copy_takes_a_ms));
    assert!(r.g.copy_screens(other, safe, &[Rect::new(0, 0, 480, 32)], &mut r.clock));
    r.g.before_copy = Some((1, copy_takes_a_ms));
    assert!(r.g.copy_screens(other, safe, &[Rect::new(0, 0, 480, 80)], &mut r.clock));
    let (fast, slow) = r.g.copies.band().unwrap();
    assert_eq!(
        (fast, slow),
        (3_200, 16_000),
        "4 ms and the eighth's 8 ms kept (4/5 of the fastest, twice the last); the small one (15 ms) not"
    );
}

#[test]
fn a_spike_takes_the_fallback_and_the_scan_is_led_again_after() {
    // The rule: a frame suddenly much longer than the last must never
    // overtake the scan. After steady 6 ms frames the band allows a 12 ms
    // spike; a 30 ms one leaves no window: the next frame takes the
    // fallback, and the one after that starts behind the scan again.
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    r.g.sched.reset();
    for _ in 0..8 {
        r.g.sched.record(6_000);
    }
    assert!(matches!(plan(&mut r), Some(Start::Screen0 { .. })));
    let (fast, slow) = r.g.sched.band().unwrap();
    assert!(slow >= 12_000, "{slow}");
    let (from, to) = r.g.sched.window(&scan::X51V_60HZ, true, band()).unwrap();
    for line in [from, to] {
        assert!(scan::tear_free_rows(&scan::X51V_60HZ, band(), line, 12_000));
        assert!(scan::tear_free_rows(&scan::X51V_60HZ, band(), line, fast));
    }
    r.g.sched.record(30_000);
    r.g.copies.reset();
    assert_eq!(plan(&mut r), Some(Start::Hold), "no copy timed");
    copies_timed(&mut r);
    assert!(matches!(plan(&mut r), Some(Start::Screen1 { .. })));
    // A real frame after the spike: the copy fallback, then its own (fast)
    // time brings the scan back.
    let f = moved(&mut r, c, tex, 12, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    assert_eq!(r.g.starts().screen1, 1);
    for _ in 0..8 {
        r.g.sched.record(6_000);
    }
    // The scene alone changing (2D caught up first): led by the scan again.
    for qx in [14, 16] {
        let f = scene_only(&mut r, c, tex, qx);
        assert_eq!(r.frame(&f), Step::Shown);
    }
    assert!(r.g.starts().behind >= 1, "{:?}", r.g.starts());
    assert_eq!(r.shown().at, SCREENS[0].at);
    both_hold(&r, 16, WHITE, "after the spike");
}

#[test]
fn an_unmeasured_pixel_clock_never_starts_behind_the_scan() {
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    r.g.two_d().parts().0.regs.pll = 0x1234;
    for _ in 0..8 {
        r.g.sched.record(6_000);
    }
    for k in 0..3 {
        let f = moved(&mut r, c, tex, 8 + 4 * k, WHITE);
        assert_eq!(r.frame(&f), Step::Shown);
    }
    let st = r.g.starts();
    assert_eq!(
        (st.behind, st.held),
        (0, 3),
        "held: never behind, no copy window"
    );
    // Windows Mobile's 56 Hz has its own measured scan.
    r.g.two_d().parts().0.regs.pll = rp_drv_mbx_display::pll::WM;
    for qx in [22, 24] {
        let f = scene_only(&mut r, c, tex, qx);
        assert_eq!(r.frame(&f), Step::Shown);
    }
    assert!(r.g.starts().behind >= 1, "{:?}", r.g.starts());
}

#[test]
fn a_hang_in_screen_1_keeps_screen_0_shown_and_the_next_frame_whole() {
    for two_d in [true, false] {
        let mut r = rig();
        let (c, tex) = scene(&mut r);
        scene_r(&mut r).set_tile_order(r3d::TileOrder::Checker);
        r.g.allow_screen1_3d(true);
        copies_timed(&mut r);
        let f = moved(&mut r, c, tex, 8, WHITE);
        assert_eq!(r.frame(&f), Step::Shown);
        assert_eq!(r.g.starts().screen1, 1);
        let mut f = moved(&mut r, c, tex, 12, 0xFF00_FF00);
        if !two_d {
            f = still(WHITE);
        }
        r.g.two_d().parts().0.regs.three.hang_next = true;
        assert_eq!(r.frame(&f), Step::Recovered, "2D {two_d}");
        assert_eq!(r.shown().at, SCREENS[0].at, "2D {two_d}: screen 0 kept");
        if two_d {
            assert_eq!(r.on_screen(5, 5), 0x00_FF00, "2D's frame shown");
        }
        // The schedule forgot (the hang), and the next frame is whole.
        assert!(r.g.sched.band().is_none());
        let f = moved(&mut r, c, tex, 20, WHITE);
        assert_eq!(r.frame(&f), Step::Shown, "2D {two_d}");
        both_hold(&r, 20, WHITE, "after the hang");
    }
}

#[test]
fn the_copy_runs_down_the_screen_and_copies_nothing_twice() {
    let area = Rect::new(200, 304, 64, 64);
    let mut out = [Rect::default(); MAX_DIRTY + 1];
    // 2D's changes below and above the area: top first.
    let held = [Rect::new(0, 600, 480, 40), Rect::new(0, 0, 480, 32)];
    let n = copy_rects(&mut out, area, &held);
    assert_eq!(&out[..n], &[held[1], area, held[0]]);
    // A whole-screen 2D frame holds the area: copied once.
    let n = copy_rects(&mut out, area, &[Rect::new(0, 0, 480, 640)]);
    assert_eq!(&out[..n], &[Rect::new(0, 0, 480, 640)]);
    // A change inside the area, or the same rectangle twice: once.
    let n = copy_rects(&mut out, area, &[Rect::new(210, 310, 8, 8), area]);
    assert_eq!(&out[..n], &[area]);
}

#[test]
fn a_copy_is_timed_before_the_first_scene_frame_so_none_is_held() {
    // Approval 2026-10-29 (start-up copy timing, audit C94): a service
    // with a scene and no copy's time times one before its first frame,
    // so a frame the scan can't lead goes by the copy at once.
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    scene_r(&mut r).set_tile_order(r3d::TileOrder::Checker);
    r.g.copies.reset();
    r.g.before_copy = Some((1, copy_takes_a_ms));
    let f = moved(&mut r, c, tex, 8, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    assert!(r.g.copy_times().is_some(), "a copy timed");
    let st = r.g.starts();
    assert_eq!((st.held, st.screen1), (0, 1));
    both_hold(&r, 8, WHITE, "the first frame");
}

#[test]
fn the_timing_copy_goes_from_the_shown_picture_and_changes_nothing_shown() {
    // Screen 1 shown (a 2D-only frame flipped there): the timing copy goes
    // into screen 0, not shown; what's shown doesn't change, and the hidden
    // picture then holds it too.
    let mut r = rig();
    for k in 0..3 {
        let colour = [WHITE, BLUE, 0xFF00_FF00][k];
        assert_eq!(
            r.frame(&fill(Rect::new(0, 0, 480, 40), colour)),
            Step::Shown
        );
    }
    let shown = r.shown();
    let before = (r.on_screen(5, 5), r.on_screen(240, 320));
    assert!(r.g.time_copy(&mut r.clock));
    assert_eq!(r.shown().at, shown.at, "nothing flipped");
    assert_eq!((r.on_screen(5, 5), r.on_screen(240, 320)), before);
    let hidden = SCREENS.iter().find(|s| s.at != shown.at).unwrap();
    let pic = Picture {
        at: hidden.at,
        ..Picture::screen(0)
    };
    assert_eq!(
        r.px(pic, 5, 5) & 0xFF_FFFF,
        before.0,
        "the hidden picture holds it too"
    );
    // Never with work in flight.
    r.g.job = Job::TwoD;
    assert!(!r.g.time_copy(&mut r.clock));
    r.g.job = Job::None;
}

#[test]
fn a_clock_change_forgets_both_times_and_the_next_frame_times_a_copy() {
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    let f = moved(&mut r, c, tex, 8, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    assert!(r.g.sched.band().is_some() && r.g.copy_times().is_some());
    r.g.clock_changed();
    assert!(r.g.sched.band().is_none(), "the renders' times forgotten");
    assert!(r.g.copy_times().is_none(), "the copies' times forgotten");
    r.g.before_copy = Some((1, copy_takes_a_ms));
    let f = moved(&mut r, c, tex, 12, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    assert!(r.g.copy_times().is_some(), "timed again");
    assert_eq!(r.g.starts().held, 0);
    both_hold(&r, 12, WHITE, "after the clock change");
}

#[test]
fn only_the_scenes_owner_sets_its_tile_order_and_never_mid_frame() {
    let mut r = rig();
    let (c, _) = scene(&mut r);
    let other = r.g.client(1024).unwrap();
    assert_eq!(
        r.g.set_tile_order(other, r3d::TileOrder::Checker),
        Err(Error::NotYourScene)
    );
    assert_eq!(scene_r(&mut r).tile_order(), r3d::TileOrder::Rows);
    r.g.set_tile_order(c, r3d::TileOrder::Checker).unwrap();
    assert_eq!(scene_r(&mut r).tile_order(), r3d::TileOrder::Checker);
    // A frame in flight: refused, the order kept.
    r.g.job = Job::TwoD;
    assert_eq!(
        r.g.set_tile_order(c, r3d::TileOrder::Rows),
        Err(Error::Busy)
    );
    assert_eq!(scene_r(&mut r).tile_order(), r3d::TileOrder::Checker);
    r.g.job = Job::None;
}

#[test]
fn a_2d_change_beside_an_opaque_scene_goes_in_behind_the_scan_and_never_redraws_it() {
    // R110 run 3 on the X51v: 2D's changes copied into the shown screen as
    // they landed tore every frame and drew the scene again for nothing.
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    copies_timed(&mut r);
    for k in 0..6 {
        let f = moved(&mut r, c, tex, 4 + 2 * k, WHITE);
        assert_eq!(r.frame(&f), Step::Shown);
    }
    for (i, colour) in [GREY, WHITE, BLUE].into_iter().enumerate() {
        let before = r.g.starts();
        let mut step =
            r.g.frame(&fill(Rect::new(0, 0, 480, 32), colour), &mut r.clock)
                .unwrap();
        let mut waited = None;
        for _ in 0..10_000 {
            if let Job::Copy2d { from, to, .. } = r.g.job {
                waited = Some((from, to));
            }
            match step {
                Step::Wait(t) => {
                    r.clock.set(t);
                    step = r.g.poll(&mut r.clock);
                }
                _ => break,
            }
        }
        assert_eq!(step, Step::Shown, "frame {i}");
        let a = r.g.starts();
        // Copied at a line inside its window (at once when the scan was
        // already inside it).
        let line = a.last_2d_line.unwrap();
        if let Some((from, to)) = waited {
            assert!(
                (from..=to).contains(&line),
                "frame {i}: {line} in {from}-{to}"
            );
        }
        assert_eq!(a.two_d_behind, before.two_d_behind + 1, "frame {i}");
        assert_eq!(a.two_d_now, before.two_d_now);
        assert_eq!(
            (a.behind, a.screen1, a.held),
            (before.behind, before.screen1, before.held),
            "frame {i}: the scene not drawn again"
        );
        assert_eq!(r.shown().at, SCREENS[0].at, "frame {i}: screen 0 shown");
        both_hold(&r, 14, colour, &format!("2D frame {i}"));
    }
}

#[test]
fn two_d_drawn_under_an_opaque_scene_never_reaches_the_shown_area() {
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    copies_timed(&mut r);
    for k in 0..6 {
        let f = moved(&mut r, c, tex, 4 + 2 * k, WHITE);
        assert_eq!(r.frame(&f), Step::Shown);
    }
    // A green band across the area (2D's layer under the scene).
    let before = r.g.starts();
    let band = Rect::new(0, 300, 480, 80);
    assert_eq!(r.frame(&scene_2d(true, Some(band))), Step::Shown);
    let a = r.g.starts();
    assert_eq!(
        (a.behind, a.screen1),
        (before.behind, before.screen1),
        "no render"
    );
    assert_eq!(r.on_screen(100, 340), 0x00_FF00, "the band beside the area");
    // The area keeps the scene in both screens (screen 1's made current).
    both_hold(&r, 14, WHITE, "after the band");
}

#[test]
fn two_d_under_a_translucent_scene_draws_the_scene_again() {
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    r.g.set_background(c, None).unwrap();
    copies_timed(&mut r);
    for k in 0..6 {
        let f = moved(&mut r, c, tex, 4 + 2 * k, WHITE);
        assert_eq!(r.frame(&f), Step::Shown);
    }
    let before = r.g.starts();
    let band = Rect::new(0, 300, 480, 80);
    assert_eq!(r.frame(&scene_2d(true, Some(band))), Step::Shown);
    let a = r.g.starts();
    assert_eq!(
        a.behind + a.screen1 + a.held,
        before.behind + before.screen1 + before.held + 1,
        "2D under it shows through: the scene drawn again"
    );
}

#[test]
fn after_a_stall_2d_into_screen_0_is_shown_with_the_scene_drawn_again() {
    // The one way screen 1 is shown with a scene open: a stalled copy of
    // 2D's changes. 2D's next frame goes into screen 0 (not shown): the
    // area is put back from screen 1 before screen 0 is shown, and the
    // scene, invalidated by the stall, is drawn again.
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    copies_timed(&mut r);
    for k in 0..6 {
        let f = moved(&mut r, c, tex, 4 + 2 * k, WHITE);
        assert_eq!(r.frame(&f), Step::Shown);
    }
    r.g.before_copy = Some((1, stall));
    assert_eq!(
        r.frame(&fill(Rect::new(0, 0, 480, 32), GREY)),
        Step::Recovered
    );
    assert_eq!(
        r.shown().at,
        SCREENS[1].at,
        "screen 1 shown after the stall"
    );
    assert_eq!(r.g.copy_stalls(), 1);
    r.g.two_d().parts().0.regs.two.full_reads = 0;
    let before = r.g.starts();
    let mut step =
        r.g.frame(&fill(Rect::new(0, 0, 480, 32), WHITE), &mut r.clock)
            .unwrap();
    for _ in 0..10_000 {
        match step {
            Step::Wait(t) => {
                r.clock.set(t);
                step = r.g.poll(&mut r.clock);
            }
            _ => break,
        }
    }
    let a = r.g.starts();
    assert_eq!(r.shown().at, SCREENS[0].at, "screen 0 shown again");
    assert_eq!(
        a.behind + a.screen1,
        before.behind + before.screen1 + 1,
        "drawn again"
    );
    // On screen: the scene and 2D's bar (screen 1 catches 2D up on 2D's
    // next frame, as ever).
    let qx = u32::from(AREA.0) + 14 + 16;
    assert_eq!(r.on_screen(qx, 336), 0xFF_0000, "the quad");
    assert_eq!(r.on_screen(210, 310), BLUE & 0xFF_FFFF, "the background");
    assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF, "2D's bar");
}

#[test]
fn frames_where_2d_and_the_scene_both_change_go_by_one_copy() {
    // The ruling 2026-10-29 after R110 run 4 on the X51v: 2D's copy then a
    // render behind the scan showed 2D a refresh before the scene; by the
    // copy both land in the same refresh.
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    copies_timed(&mut r);
    // Render history: the scene alone changing, so the scan could lead.
    let f = moved(&mut r, c, tex, 4, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    for k in 1..6 {
        r.g.set(
            c,
            0,
            Some(&Quad::rect(4 + 2 * k, 16, 32, 32, Fill::texture(tex))),
        )
        .unwrap();
        assert_eq!(r.frame(&still(WHITE)), Step::Shown);
    }
    assert!(
        r.g.sched.window(&scan::X51V_60HZ, true, band()).is_some(),
        "the scan could lead"
    );
    for (i, colour) in [GREY, BLUE, WHITE].into_iter().enumerate() {
        let before = r.g.starts();
        let f = moved(&mut r, c, tex, 20 + 2 * i as i32, colour);
        assert_eq!(r.frame(&f), Step::Shown, "frame {i}");
        let a = r.g.starts();
        assert_eq!(a.screen1, before.screen1 + 1, "frame {i}: by the copy");
        assert_eq!(a.behind, before.behind, "frame {i}");
        assert_eq!(
            a.two_d_behind + a.two_d_now,
            before.two_d_behind + before.two_d_now,
            "frame {i}: one copy"
        );
        assert_eq!(r.shown().at, SCREENS[0].at, "frame {i}");
        both_hold(&r, 20 + 2 * i as i32, colour, &format!("frame {i}"));
    }
}

#[test]
fn a_stalled_area_copy_after_a_render_behind_the_scan_is_reported() {
    // A frame the scan leads (the scene alone changed) renders into screen
    // 0, then its area is copied into screen 1: a stall there is reported
    // and the next frame draws it all again.
    let mut r = rig();
    let (c, tex) = scene(&mut r);
    copies_timed(&mut r);
    let f = moved(&mut r, c, tex, 4, WHITE);
    assert_eq!(r.frame(&f), Step::Shown);
    for qx in [6, 8, 10] {
        let f = scene_only(&mut r, c, tex, qx);
        assert_eq!(r.frame(&f), Step::Shown);
    }
    let before = r.g.starts().behind;
    r.g.before_copy = Some((1, stall));
    let f = scene_only(&mut r, c, tex, 12);
    let step = r.frame(&f);
    r.g.two_d().parts().0.regs.two.full_reads = 0;
    assert_eq!(r.g.starts().behind, before + 1, "rendered behind the scan");
    assert_eq!(step, Step::Recovered);
    assert_eq!(r.g.copy_stalls(), 1);
    let f = scene_only(&mut r, c, tex, 14);
    assert_eq!(r.frame(&f), Step::Shown);
    assert_eq!(r.on_screen(u32::from(AREA.0) + 14 + 16, 336), 0xFF_0000);
}

#[test]
fn a_scene_keeps_its_lists_on_die_unless_told_not_to() {
    // R116 (the pick C): the first 704 KiB are faster memory.
    let mut r = rig();
    let (c, _) = scene(&mut r);
    assert_eq!(scene_r(&mut r).params(), rp_vram_map::LISTS_ON_DIE);
    assert_eq!(r.g.list_spills(), 0);
    r.g.close_scene(c).unwrap();
    r.g.lists_on_die(false);
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    assert_eq!(scene_r(&mut r).params(), rp_vram_map::PARAMS);
}

// ---- the page layer (ADR-0034 C4 as changed, L2) ----------------------------

use rp_drv_mbx_display::layers::reg as lreg;

/// `VSCADR`'s stream bit: the video plane on.
const STREAM: u32 = 1 << 31;

/// A register of the display as last written.
fn dreg_of(r: &mut Rig, off: usize) -> u32 {
    r.g.two_d().parts().0.regs.two.reg(off)
}

/// The clock at `line` of the next refresh.
fn to_line(r: &mut Rig, line: u64) {
    let t = at_line(r, line);
    r.clock.set(t);
}

/// Polls until the commit is written (the clock moved to each wait).
fn settle_commit(r: &mut Rig) {
    for _ in 0..100 {
        match r.g.poll(&mut r.clock) {
            Step::Wait(t) => r.clock.set(t),
            _ if !r.g.commit_pending() => return,
            _ => {}
        }
    }
    panic!("the commit never landed");
}

/// The plane writes so far that the X51v would show a mixed refresh for.
fn mixed(r: &mut Rig) -> std::vec::Vec<(usize, u32)> {
    core::mem::take(&mut r.g.two_d().parts().0.regs.mixed)
}

/// The Weather page's window over a 480 x 1,332 picture, scrolled.
const fn page_win(scroll: u16) -> Window {
    Window {
        x: 0,
        y: 94,
        w: 480,
        h: 462,
        row: 120 + scroll,
        col: 0,
    }
}

/// A client with a 480 x 1,332 page picture, its first word `first`.
fn page_rig(first: u32) -> (Rig, ClientId, Handle) {
    let mut r = rig();
    let c = r.g.client(4 << 20).unwrap();
    let h = r.g.picture(c, 480, 1332).unwrap();
    r.g.write_picture(c, h, 0, &[first]).unwrap();
    (r, c, h)
}

#[test]
fn page_pictures_are_the_clients_own_within_its_quota() {
    let mut r = rig();
    let a = r.g.client(1 << 20).unwrap();
    let b = r.g.client(4 << 20).unwrap();
    assert_eq!(
        r.g.picture(a, 480, 1332),
        Err(Error::Quota),
        "1.2 MiB over 1 MiB"
    );
    let h = r.g.picture(b, 480, 1332).unwrap();
    assert_eq!(r.g.used(b), 960 * 1332);
    assert_eq!(r.g.picture_size(b, h), Ok((480, 1332, 960)));
    // Another client's handle names nothing of its own.
    assert_eq!(r.g.write_picture(a, h, 0, &[0]), Err(Error::BadHandle));
    // Past its end, or off a word.
    assert_eq!(
        r.g.write_picture(b, h, 960 * 1332, &[0]),
        Err(Error::BadWindow)
    );
    assert_eq!(r.g.write_picture(b, h, 2, &[0]), Err(Error::BadWindow));
    r.g.free_picture(b, h).unwrap();
    assert_eq!(r.g.used(b), 0);
    assert_eq!(
        r.g.write_picture(b, h, 0, &[0]),
        Err(Error::BadHandle),
        "a stale handle"
    );
}

#[test]
fn a_commit_is_written_only_in_the_plane_window_and_whole() {
    use rp_drv_mbx_display::layers::{Blend, Layer, Scale, Slot, VideoFormat, VideoPlane};
    let (mut r, c, h) = page_rig(0xF00F_F00F);
    to_line(&mut r, 100);
    let st = LayerState {
        src: Source::Picture(h),
        win: page_win(0),
    };
    let step =
        r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
            .unwrap();
    assert!(
        matches!(step, Step::Wait(_)),
        "{step:?}: written mid-refresh"
    );
    assert_eq!(dreg_of(&mut r, lreg::VSCADR) & STREAM, 0, "not yet on");
    assert!(r.g.commit_pending());
    settle_commit(&mut r);
    let cm = r.g.commits();
    assert_eq!((cm.done, cm.late), (1, 0));
    assert!(super::layer::window_line(cm.last_line.unwrap()), "{cm:?}");
    assert_eq!(r.g.layer(), Some(st));
    // The plane: the picture's row 120 at screen line 94, per-pixel alpha.
    let at = r.g.picture_at(c, h).unwrap();
    let mut v = VideoPlane::new(VideoFormat::Argb4444, 480, 462, (at + 120 * 960) as usize);
    v.stride = 960;
    let want = v.registers_scaled(
        Layer {
            slot: Slot::Middle,
            blend: Blend::PixelAlpha,
        },
        false,
        Scale {
            x: 0,
            y: 94,
            ..Scale::NONE
        },
    );
    for (off, val) in want {
        assert_eq!(dreg_of(&mut r, off), val, "register {off:#x}");
    }
    assert_ne!(dreg_of(&mut r, lreg::VSCADR) & STREAM, 0, "on");
}

#[test]
fn a_moved_window_writes_only_what_changed_and_the_latest_wins() {
    let (mut r, c, h) = page_rig(0);
    let st = LayerState {
        src: Source::Picture(h),
        win: page_win(0),
    };
    r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    let start = dreg_of(&mut r, lreg::VSCADR);
    // A drag: two windows staged before the blanking; only the second shows.
    to_line(&mut r, 200);
    r.g.move_layer(c, page_win(10)).unwrap();
    r.g.move_layer(c, page_win(30)).unwrap();
    settle_commit(&mut r);
    let cm = r.g.commits();
    assert_eq!((cm.done, cm.late, cm.last_regs), (2, 0, 1), "VSCADR alone");
    assert_eq!(dreg_of(&mut r, lreg::VSCADR), start + 30 * 960 / 16);
    assert_eq!(r.g.layer().unwrap().win, page_win(30));
    // Nothing staged: nothing written.
    let _ = r.g.poll(&mut r.clock);
    assert_eq!(r.g.commits().done, 2);
}

#[test]
fn windows_that_cant_be_shown_are_refused() {
    let (mut r, c, h) = page_rig(0);
    let bad = [
        // Odd, empty, past its picture, off the screen, off the 16-byte grid.
        Window {
            w: 478,
            x: 1,
            ..page_win(0)
        },
        Window {
            h: 0,
            ..page_win(0)
        },
        Window {
            row: 1332 - 461,
            ..page_win(0)
        },
        Window {
            x: 8,
            ..page_win(0)
        },
        Window {
            col: 4,
            w: 400,
            ..page_win(0)
        },
        Window {
            w: 479,
            ..page_win(0)
        },
    ];
    for w in bad {
        let st = LayerState {
            src: Source::Picture(h),
            win: w,
        };
        let res =
            r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock);
        // An odd-placed but even-sized window inside everything shows.
        if w.x == 1 {
            assert!(res.is_ok(), "{w:?}");
            settle_commit(&mut r);
            continue;
        }
        assert_eq!(res, Err(Error::BadWindow), "{w:?}");
    }
    // On the grid (8 pixels at 2 bytes) it shows.
    let st = LayerState {
        src: Source::Picture(h),
        win: Window {
            col: 8,
            w: 400,
            ..page_win(0)
        },
    };
    r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    // Nor moved anywhere wrong, nor its picture freed while shown.
    assert_eq!(
        r.g.move_layer(
            c,
            Window {
                w: 3,
                ..page_win(0)
            }
        ),
        Err(Error::BadWindow)
    );
    assert_eq!(r.g.free_picture(c, h), Err(Error::Busy));
    let other = r.g.client(1 << 20).unwrap();
    assert_eq!(r.g.move_layer(other, page_win(0)), Err(Error::BadHandle));
}

/// R1111: the plane lent to a film: refused while a page has it, and while
/// it is a film's no page, scene or posted flip takes it; the 2D frames go
/// on. The blocks lent count against the quota.
#[test]
fn a_film_has_the_plane_alone_and_its_frames_from_the_pool() {
    let (mut r, c, h) = page_rig(0);
    let st = LayerState {
        src: Source::Picture(h),
        win: page_win(0),
    };
    r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
        .unwrap();
    assert!(!r.g.lend_plane(true), "a page's, staged");
    settle_commit(&mut r);
    assert!(!r.g.lend_plane(true), "a page's, shown");
    r.g.frame_commit(c, &Frame::new(), None, false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    assert!(r.g.lend_plane(true) && r.g.plane_lent());
    assert_eq!(
        r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock),
        Err(Error::Busy)
    );
    assert_eq!(r.g.open_scene(c, 0, 0, 64, 64), Err(Error::LayerAnd3d));
    let film = r.g.client(0x12_0000).unwrap();
    let (a, b) = (
        r.g.block(film, 0x9_0000).unwrap(),
        r.g.block(film, 0x9_0000).unwrap(),
    );
    assert!(a % 4096 == 0 && b % 4096 == 0 && a.abs_diff(b) >= 0x9_0000);
    assert_eq!(r.g.block(film, 4096), Err(Error::Quota));
    r.g.block_back(film, a, 0x9_0000);
    r.g.block_back(film, b, 0x9_0000);
    assert_eq!(r.g.used(film), 0);
    assert!(r.g.lend_plane(false) && !r.g.plane_lent());
    r.g.open_scene(c, 0, 0, 64, 64).unwrap();
    assert!(!r.g.lend_plane(true), "a program's scene");
}

#[test]
fn the_layer_and_a_3d_scene_never_show_together() {
    // ADR-0034 amendment P rules 2 and 4: the layer's pictures lie outside
    // the safe region.
    let (mut r, c, h) = page_rig(0);
    let st = LayerState {
        src: Source::Picture(h),
        win: page_win(0),
    };
    r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
        .unwrap();
    assert_eq!(
        r.g.open_scene(c, 0, 0, 64, 64),
        Err(Error::LayerAnd3d),
        "staged"
    );
    settle_commit(&mut r);
    assert_eq!(
        r.g.open_scene(c, 0, 0, 64, 64),
        Err(Error::LayerAnd3d),
        "shown"
    );
    r.g.frame_commit(c, &Frame::new(), None, false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    assert_eq!(r.g.layer(), None);
    assert_eq!(dreg_of(&mut r, lreg::VSCADR) & STREAM, 0, "off");
    r.g.open_scene(c, 0, 0, 64, 64).unwrap();
    assert_eq!(
        r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock),
        Err(Error::LayerAnd3d)
    );
}

#[test]
fn a_hand_off_flips_the_screen_and_sets_the_layer_in_one_commit() {
    let (mut r, c, h) = page_rig(0);
    to_line(&mut r, 100);
    let before = r.shown().at;
    let st = LayerState {
        src: Source::Picture(h),
        win: page_win(0),
    };
    let _ =
        r.g.frame_commit(
            c,
            &fill(Rect::new(0, 0, 480, 94), WHITE),
            Some(st),
            false,
            &mut r.clock,
        )
        .unwrap();
    // Drawn, but neither shown before the window.
    assert_eq!(r.shown().at, before);
    assert_eq!(r.g.layer(), None);
    settle_commit(&mut r);
    assert_ne!(r.shown().at, before, "flipped");
    assert_eq!(r.g.layer(), Some(st), "with the layer");
    assert_eq!(r.g.commits().done, 1, "one commit");
    assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF);
}

#[test]
fn an_app_composed_aside_shows_through_the_window_then_takes_the_screen() {
    // Reveal: the app drawn into the picture not on screen, shown only
    // through the growing window; then one commit shows the same picture
    // on the graphics plane and the layer goes off.
    let (mut r, c, _) = page_rig(0);
    let before = r.shown().at;
    let card = Window {
        x: 16,
        y: 210,
        w: 448,
        h: 140,
        row: 210,
        col: 16,
    };
    let st = LayerState {
        src: Source::Aside,
        win: card,
    };
    let _ =
        r.g.frame_commit(
            c,
            &fill(Rect::new(0, 0, 480, 640), BLUE),
            Some(st),
            true,
            &mut r.clock,
        )
        .unwrap();
    settle_commit(&mut r);
    assert!(r.g.aside_held());
    assert_eq!(
        r.shown().at,
        before,
        "the graphics plane keeps the Today screen"
    );
    let aside = r.g.two_d().landed().unwrap() as u32;
    assert_ne!(aside, before);
    assert_eq!(
        dreg_of(&mut r, lreg::VSCADR) & 0x7F_FFFF,
        (aside + 210 * 960 + 32) / 16,
        "the window reads the aside picture"
    );
    // Off the 16-byte grid at RGB565: refused.
    assert_eq!(
        r.g.move_layer(
            c,
            Window {
                col: 4,
                x: 4,
                ..card
            }
        ),
        Err(Error::BadWindow)
    );
    // Grown to the screen under the title bar.
    r.g.move_layer(
        c,
        Window {
            x: 0,
            y: 36,
            w: 480,
            h: 604,
            row: 36,
            col: 0,
        },
    )
    .unwrap();
    settle_commit(&mut r);
    // No other 2D frame while it is held.
    assert_eq!(r.g.frame(&still(GREY), &mut r.clock), Err(Error::Busy));
    r.g.show_aside(c, None).unwrap();
    settle_commit(&mut r);
    assert!(!r.g.aside_held());
    assert_eq!(r.shown().at, aside, "the same picture, now the screen");
    assert_eq!(r.g.layer(), None);
    assert_eq!(r.on_screen(5, 300), BLUE & 0xFF_FFFF);
    assert_eq!(r.g.commits().late, 0);
}

#[test]
fn the_screen_and_its_layer_compose_as_the_display_mixes_them() {
    // The scan-out model (as run WG checked on the X51v, M1): an opaque
    // pixel shows the picture, a clear one the screen, at the window's
    // place.
    let (mut r, c, h) = page_rig(0);
    // Row 120 (the window's top at scroll 0): an opaque white pixel, then a
    // clear one.
    r.g.write_picture(c, h, 120 * 960, &[0x0000_FFFF]).unwrap();
    let st = LayerState {
        src: Source::Picture(h),
        win: page_win(0),
    };
    r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    let regs: std::collections::HashMap<usize, u32> = {
        let bus = &mut r.g.two_d().parts().0.regs.two;
        (0..0x2400).step_by(4).map(|o| (o, bus.reg(o))).collect()
    };
    // The display enabled (the rig never switches its sync on).
    let mut regs = regs;
    regs.insert(rp_drv_mbx_display::reg::DSCTRL, 1 << 31);
    let mut out = std::vec![0u8; 480 * 640 * 3];
    let mem = r.mem.borrow();
    rp_drv_mbx_display::scanout::compose(|o| regs.get(&o).copied().unwrap_or(0), &mem, &mut out);
    let px = |x: usize, y: usize| {
        let k = 3 * (y * 480 + x);
        u32::from(out[k]) << 16 | u32::from(out[k + 1]) << 8 | u32::from(out[k + 2])
    };
    assert_eq!(px(0, 94), 0xFF_FFFF, "opaque white over the screen");
    // The screen as the display widens RGB565, above the window and
    // through a clear pixel alike.
    assert_ne!(px(0, 93), 0xFF_FFFF, "above the window: the screen");
    assert_eq!(px(1, 94), px(1, 93), "clear: the screen");
}

/// Audit C99: the screen read back only by the client holding the grant;
/// any other sees its own layer's pixels inside its own window and
/// nothing else, never another client's.
#[test]
fn a_client_reads_back_only_its_own_pixels_unless_granted() {
    let (mut r, c, h) = page_rig(0);
    // Row 120 (the window's top at scroll 0): an opaque white pixel.
    r.g.write_picture(c, h, 120 * 960, &[0x0000_FFFF]).unwrap();
    let st = LayerState {
        src: Source::Picture(h),
        win: page_win(0),
    };
    r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    let other = r.g.client(64 * 1024).expect("a second client");
    let w = page_win(0);
    let (x, y) = (w.x, w.y);
    // The layer's owner: its own pixel inside its window, nothing outside.
    assert_eq!(r.g.shown_at(c, x, y), Some(0xFF_FFFF), "its own picture");
    assert_eq!(r.g.shown_at(c, x, w.y - 1), None, "outside its window");
    assert_eq!(
        r.g.shown_parts_at(c, x, y),
        None,
        "no planes without the grant"
    );
    // Another client: nothing of the first's, inside or out.
    assert_eq!(r.g.shown_at(other, x, y), None, "another client's pixel");
    assert_eq!(r.g.shown_at(other, x, w.y - 1), None, "the screen under it");
    // Granted: the whole screen (the composed pixel), then taken back.
    r.g.grant_readback(Some(other));
    assert_eq!(r.g.shown_at(other, x, y), Some(0xFF_FFFF));
    assert!(r.g.shown_at(other, x, w.y - 1).is_some(), "the screen too");
    assert!(r.g.shown_parts_at(other, x, y).is_some());
    r.g.grant_readback(None);
    assert_eq!(r.g.shown_at(other, x, y), None);
}

#[test]
fn a_layer_goes_on_moves_grows_and_goes_off_without_a_mixed_refresh() {
    let (mut r, c, h) = page_rig(0xF00F_F00F);
    let at = |win| LayerState {
        src: Source::Picture(h),
        win,
    };
    // Grown to the last row, its top edge moving; then scrolled alone.
    let tall = Window {
        x: 0,
        y: 36,
        w: 480,
        h: 604,
        row: 20,
        col: 0,
    };
    for asked in [0, 100, 554, 600, 640, 641, 642, 643, 644, 2, 3] {
        let _ = mixed(&mut r);
        let done = r.g.commits();
        for want in [Some(at(page_win(0))), Some(at(tall)), None] {
            to_line(&mut r, asked);
            r.g.frame_commit(c, &Frame::new(), want, false, &mut r.clock)
                .unwrap();
            settle_commit(&mut r);
            assert_eq!(r.g.layer(), want);
            assert_eq!(mixed(&mut r), [], "asked on line {asked}: {want:?}");
        }
        let cm = r.g.commits();
        assert_eq!((cm.done, cm.late), (done.done + 3, done.late));
    }
    // A window already at its place only waits for the flip lines.
    r.g.frame_commit(c, &Frame::new(), Some(at(page_win(0))), false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    to_line(&mut r, 644);
    r.g.move_layer(c, page_win(8)).unwrap();
    assert_eq!(r.g.poll(&mut r.clock), Step::Shown);
    assert_eq!(mixed(&mut r), []);
}

#[test]
fn a_window_whose_place_misses_its_line_waits_a_refresh_and_is_whole() {
    // The CPU held up 100 us in the place's own write: past line 643, so
    // the chip takes it a refresh later. The rest waits with it.
    let (mut r, c, h) = page_rig(0xF00F_F00F);
    let st = LayerState {
        src: Source::Picture(h),
        win: page_win(0),
    };
    r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    let (_, late) = (mixed(&mut r), r.g.commits().late);
    to_line(&mut r, 640);
    r.g.two_d().parts().0.regs.write_us = 100;
    let win = Window {
        y: 60,
        ..page_win(0)
    };
    r.g.move_layer(c, win).unwrap();
    let t0 = r.clock.0.get();
    assert!(matches!(r.g.poll(&mut r.clock), Step::Wait(_)));
    r.g.two_d().parts().0.regs.write_us = 0;
    settle_commit(&mut r);
    assert_eq!(r.g.layer().unwrap().win, win);
    assert_eq!(mixed(&mut r), []);
    assert_eq!(r.g.commits().late, late + 1, "counted");
    let took = r.clock.0.get() - t0;
    assert!((16_000..18_000).contains(&took), "{took} us: one refresh");
}

#[test]
fn the_layer_takes_the_screens_gamma_and_never_starts_on_the_windows_last_line() {
    let (mut r, c, h) = page_rig(0);
    // The screen's gamma on (the look): the layer's too.
    let gsctrl = dreg_of(&mut r, rp_drv_mbx_display::reg::GSCTRL);
    r.g.two_d()
        .parts()
        .0
        .regs
        .write32(rp_drv_mbx_display::reg::GSCTRL, gsctrl | 1 << 26);
    let st = LayerState {
        src: Source::Picture(h),
        win: page_win(0),
    };
    r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    assert_ne!(
        dreg_of(&mut r, lreg::VSCTRL) & 1 << 26,
        0,
        "gamma as the screen's"
    );
    // Staged with the scan on line 2 (the window's last): written in the
    // next window, not now.
    to_line(&mut r, 2);
    let before = r.g.commits().done;
    r.g.move_layer(c, page_win(8)).unwrap();
    let step = r.g.poll(&mut r.clock);
    assert!(matches!(step, Step::Wait(_)), "{step:?}");
    assert_eq!(r.g.commits().done, before, "not on the last line");
    settle_commit(&mut r);
    let cm = r.g.commits();
    assert_eq!((cm.done, cm.late), (before + 1, 0));
}

#[test]
fn an_app_composed_ahead_lands_in_its_picture_and_shows_opaque() {
    let mut r = rig();
    let c = r.g.client(4 << 20).unwrap();
    let h = r.g.picture_rgb565(c).unwrap();
    let before = r.shown().at;
    let screen = r.on_screen(5, 300);
    let step =
        r.g.compose_into(c, &fill(Rect::new(0, 0, 480, 640), BLUE), h, &mut r.clock)
            .unwrap();
    let mut step = step;
    for _ in 0..100 {
        match step {
            Step::Wait(t) => {
                r.clock.set(t);
                step = r.g.poll(&mut r.clock);
            }
            _ => break,
        }
    }
    assert_eq!(step, Step::Shown);
    assert!(!r.g.busy());
    // In its picture, the screen untouched.
    let at = r.g.picture_at(c, h).unwrap();
    let pic = Picture {
        at,
        ..Picture::screen(0)
    };
    assert_eq!(r.px(pic, 5, 300) & 0xFF_FFFF, BLUE & 0xFF_FFFF);
    assert_eq!(r.shown().at, before);
    assert_eq!(r.on_screen(5, 300), screen);
    // Shown through the layer: RGB565, opaque.
    let st = LayerState {
        src: Source::Picture(h),
        win: Window {
            x: 16,
            y: 52,
            w: 448,
            h: 196,
            row: 104,
            col: 16,
        },
    };
    r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
        .unwrap();
    settle_commit(&mut r);
    let vsctrl = dreg_of(&mut r, lreg::VSCTRL);
    assert_eq!(vsctrl >> 27 & 0xF, 0x7, "RGB565");
    assert_eq!(dreg_of(&mut r, lreg::VSCADR) >> 29 & 3, 0, "opaque");
    assert_eq!(r.shown().at, before, "the screen still the Today screen");
}

#[test]
fn reveal_ends_with_the_screen_on_a_picture_composed_ahead_then_hands_back() {
    let (mut r, c, page) = page_rig(0);
    let chrome = r.g.picture_rgb565(c).unwrap();
    let mut step =
        r.g.compose_into(
            c,
            &fill(Rect::new(0, 0, 480, 640), BLUE),
            chrome,
            &mut r.clock,
        )
        .unwrap();
    while let Step::Wait(t) = step {
        r.clock.set(t);
        step = r.g.poll(&mut r.clock);
    }
    let renderer_screen = r.shown().at;
    // One commit: the screen plane on the picture, the page on the layer.
    let st = LayerState {
        src: Source::Picture(page),
        win: page_win(0),
    };
    r.g.commit_screen(c, chrome, Some(st)).unwrap();
    settle_commit(&mut r);
    assert_eq!(r.g.commits().done, 1, "one commit");
    assert_eq!(r.shown().at, r.g.picture_at(c, chrome).unwrap());
    assert_eq!(r.g.layer(), Some(st));
    assert_eq!(r.on_screen(5, 300), BLUE & 0xFF_FFFF);
    // The next frame, drawn whole by the renderer and flipped with the
    // layer kept: the renderer's own screen on show again.
    r.g.frame_commit(
        c,
        &fill(Rect::new(0, 0, 480, 640), BLUE),
        Some(st),
        false,
        &mut r.clock,
    )
    .unwrap();
    settle_commit(&mut r);
    assert_ne!(r.shown().at, r.g.picture_at(c, chrome).unwrap());
    assert!(
        r.shown().at == renderer_screen || r.g.two_d().screens().contains(&(r.shown().at as usize))
    );
    assert_eq!(r.on_screen(5, 300), BLUE & 0xFF_FFFF);
}

/// R184 step 2: the radar's frames as wallpaper bands. Only a client's
/// own RGB565 pictures, 480 wide, with the band's rows inside them, are
/// taken; a picture a band reads is never given back until the bands stop
/// naming it; the other client's picture is refused.
#[test]
fn wallpaper_bands_take_only_the_clients_own_pictures_and_hold_them() {
    let mut r = rig();
    let c = r.g.client(4 << 20).unwrap();
    let other = r.g.client(1 << 20).unwrap();
    let a = r.g.picture_rgb565_rows(c, 80).unwrap();
    let glass = r.g.picture(c, 480, 80).unwrap();
    let narrow = r.g.picture(c, 240, 80).unwrap();
    let theirs = r.g.picture_rgb565_rows(other, 40).unwrap();
    assert_eq!(r.g.used(c), 3 * 960 * 80 - 480 * 80);
    let all = Rect::new(0, 70, 480, 80);
    for (bands, why) in [
        (&[Some((glass, 0))][..], "ARGB4444 glass"),
        (&[Some((narrow, 0))][..], "not 480 wide"),
        (&[Some((a, 50))][..], "the band's rows past its end"),
        (&[None; 17][..], "more bands than the renderer has"),
    ] {
        assert_eq!(
            r.g.wallpaper_bands(c, 70, 40, bands, &[all]),
            Err(Error::BadWindow),
            "{why}"
        );
    }
    assert_eq!(
        r.g.wallpaper_bands(c, 70, 40, &[Some((theirs, 0))], &[all]),
        Err(Error::BadHandle),
        "another client's picture"
    );
    assert_eq!(
        r.g.wallpaper_bands(c, 70, 40, &[None, Some((a, 40))], &[all]),
        Ok(())
    );
    assert_eq!(r.g.free_picture(c, a), Err(Error::Busy), "a band reads it");
    assert_eq!(r.g.wallpaper_bands(c, 70, 40, &[], &[all]), Ok(()));
    assert_eq!(r.g.free_picture(c, a), Ok(()));
    assert_eq!(
        r.g.wallpaper_bands(c, 70, 40, &[Some((a, 0))], &[all]),
        Err(Error::BadHandle),
        "a picture given back"
    );
}

/// R190 (C71 R-B): the flip back to screen 0 in `Graphics::frame` itself.
/// 2D frames flip to screen 1 with no scene open; an idle frame then
/// catches screen 0 up without a flip (both screens hold the frame,
/// screen 1 still on screen). A scene opened after that leaves the 2D
/// renderer nothing to draw, so only that branch can bring screen 0 back
/// before the 3D core draws (the scene opened right after the 2D frames
/// reaches screen 0 by the 2D renderer's own catch-up instead).
#[test]
fn a_scene_after_an_idle_frame_on_screen_1_flips_back_to_screen_0() {
    let mut r = rig();
    let bar = Rect::new(0, 0, 480, 32);
    for k in 0..6u16 {
        let colour = if k % 2 == 0 { 0xFF00_00FF } else { WHITE };
        let mut f = Frame::new();
        f.damage(bar);
        f.push(Cmd::Fill {
            r: bar,
            color: colour,
        });
        r.frame(&f);
        if r.shown().at == SCREENS[1].at {
            break;
        }
    }
    assert_eq!(r.shown().at, SCREENS[1].at, "2D frames flip to screen 1");
    // An idle frame: screen 0 caught up, screen 1 kept on screen.
    r.frame(&Frame::new());
    assert_eq!(r.shown().at, SCREENS[1].at, "the idle frame flips nothing");
    assert_eq!(
        r.g.two_d().back(),
        Some(SCREENS[0].at as usize),
        "screen 0 holds the frame"
    );
    let shown_bar = r.on_screen(5, 5);
    let c = r.g.client(64 * 1024).unwrap();
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    let tex =
        r.g.upload_texture(c, 0, format::RGB565, &[0xF800; 64])
            .unwrap();
    r.g.set(c, 0, Some(&Quad::rect(40, 16, 32, 32, Fill::texture(tex))))
        .unwrap();
    // The branch: screen 0 shown before the 3D core is started.
    let mut step = r.g.frame(&Frame::new(), &mut r.clock).unwrap();
    assert!(matches!(step, Step::Wait(_)), "{step:?}");
    assert_eq!(
        r.shown().at,
        SCREENS[0].at,
        "screen 0 back before the 3D work"
    );
    while let Step::Wait(t) = step {
        r.clock.set(t);
        step = r.g.poll(&mut r.clock);
    }
    assert_eq!(step, Step::Shown, "the 3D frame");
    assert_eq!(r.shown().at, SCREENS[0].at, "3D shown from screen 0");
    assert_eq!(r.on_screen(5, 5), shown_bar, "the 2D frame kept");
    assert_eq!(
        r.on_screen(u32::from(x) + 40 + 16, 336),
        0xFF_0000,
        "the quad"
    );
}

#[test]
fn a_frame_that_lands_nothing_on_screen_ends_its_job() {
    // The apps kit run today-0013 on the X51v (2026-11-24, R395): an app's
    // opening captured its first frame into the 2D renderer's layer B (no
    // flip), the job waited for a frame landed on screen that never came,
    // and every frame after was refused as busy: the screen froze with
    // the loop still running. A captured frame (and a dropped one) shows
    // nothing: its job ends when the engine is done, and the next frames
    // go on.
    use rp_draw::LayerOp;
    let mut r = rig();
    assert_eq!(
        r.frame(&fill(Rect::new(0, 0, 480, 640), WHITE)),
        Step::Shown
    );
    for part in 0..4 {
        let mut f = fill(Rect::new(0, 0, 480, 640), BLUE);
        f.push(Cmd::Layers {
            op: LayerOp::Capture { part, of: 4 },
        });
        // The engine still at it when the frame is queued, as on the X51v.
        r.g.two_d().parts().0.regs.two.hold = true;
        let step = r.g.frame(&f, &mut r.clock).unwrap();
        assert!(matches!(step, Step::Wait(_)), "part {part}: {step:?}");
        assert!(r.g.busy());
        r.g.two_d().parts().0.regs.two.run_held();
        let mut step = r.g.poll(&mut r.clock);
        for _ in 0..100 {
            let Step::Wait(t) = step else { break };
            r.clock.set(t);
            step = r.g.poll(&mut r.clock);
        }
        assert!(!r.g.busy(), "part {part}: the job ended ({step:?})");
        assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF, "nothing shown");
    }
    // The steps and the landing show, and ordinary frames go on.
    let mut f = fill(Rect::new(0, 0, 480, 640), BLUE);
    f.push(Cmd::Layers {
        op: LayerOp::Show {
            card: Rect::new(0, 36, 480, 604),
            from: Rect::new(0, 36, 480, 604),
            arriving_in_card: true,
            band: 36,
        },
    });
    assert_eq!(r.frame(&f), Step::Shown);
    assert_eq!(r.on_screen(5, 300), BLUE & 0xFF_FFFF);
    let mut f = fill(Rect::new(0, 0, 480, 640), BLUE);
    f.push(Cmd::Layers { op: LayerOp::Land });
    assert_eq!(r.frame(&f), Step::Shown);
    assert_eq!(r.frame(&fill(Rect::new(0, 0, 480, 32), WHITE)), Step::Shown);
    assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF);
    assert!(!r.g.busy());
}

/// Polls until the frame in flight and any staged commit are done:
/// `Recovered` if any step said so, else the last step.
fn drive(r: &mut Rig, mut step: Step) -> Step {
    let mut recovered = step == Step::Recovered;
    for _ in 0..200 {
        if let Step::Wait(t) = step {
            r.clock.set(t);
        } else if !r.g.busy() && !r.g.commit_pending() {
            return if recovered { Step::Recovered } else { step };
        }
        step = r.g.poll(&mut r.clock);
        recovered |= step == Step::Recovered;
    }
    panic!("the frame never ended ({step:?})");
}

#[test]
fn a_dropped_frame_ends_the_plane_paths_compose_and_commit() {
    // R396, the siblings of R395's freeze: a frame the 2D renderer drops on
    // a full FIFO lands nothing, so the plane path's compose (into a
    // picture) and commit (2D's frame with the layer) waited for good and
    // every frame after was refused as busy. Each ends at once now, told
    // as `Recovered`: the compose's picture marked not ready, the commit's
    // layer part going ahead without its 2D frame (an aside one off), and
    // the next frames go on whole. The engine is held while each is queued
    // (the model's `hold`), as on the X51v, so the job is seen waiting
    // first.
    let mut r = rig();
    assert_eq!(
        r.frame(&fill(Rect::new(0, 0, 480, 640), WHITE)),
        Step::Shown
    );
    let c = r.g.client(4 << 20).unwrap();
    let h = r.g.picture_rgb565(c).unwrap();
    let at = r.g.picture_at(c, h).unwrap();
    let pic = Picture {
        at,
        ..Picture::screen(0)
    };
    let shown = r.shown().at;
    let drop_next = |r: &mut Rig| {
        let regs = &mut r.g.two_d().parts().0.regs.two;
        regs.hold = true;
        // ~100,000 readings time a command out (1 us each); 150,000 leave
        // the FIFO room again by the frame's fence (the renderer's own test).
        regs.full_reads = 150_000;
    };
    let release = |r: &mut Rig| r.g.two_d().parts().0.regs.two.run_held();

    // The compose: dropped, it ends, the picture not ready.
    drop_next(&mut r);
    let step =
        r.g.compose_into(c, &fill(Rect::new(0, 0, 480, 640), BLUE), h, &mut r.clock)
            .unwrap();
    assert!(matches!(step, Step::Wait(_)), "compose: {step:?}");
    assert!(r.g.busy());
    release(&mut r);
    assert_eq!(drive(&mut r, step), Step::Recovered, "compose");
    assert!(!r.g.busy(), "the compose's job ended");
    assert!(!r.g.picture_ready(c, h), "the picture isn't that frame");
    assert_eq!(r.shown().at, shown, "nothing shown changed");
    assert_eq!(r.on_screen(5, 300), WHITE & 0xFF_FFFF);
    // Composed again, whole: ready, and holding it.
    let step =
        r.g.compose_into(c, &fill(Rect::new(0, 0, 480, 640), BLUE), h, &mut r.clock)
            .unwrap();
    assert_eq!(drive(&mut r, step), Step::Shown, "the compose again");
    assert!(r.g.picture_ready(c, h));
    assert_eq!(r.px(pic, 5, 300) & 0xFF_FFFF, BLUE & 0xFF_FFFF);

    // The commit (a page on the layer, the chrome drawn by 2D): dropped,
    // it ends; the layer goes on, the screen keeps its picture.
    let st = LayerState {
        src: Source::Picture(h),
        win: Window {
            x: 16,
            y: 52,
            w: 448,
            h: 196,
            row: 104,
            col: 16,
        },
    };
    drop_next(&mut r);
    let step =
        r.g.frame_commit(
            c,
            &fill(Rect::new(0, 0, 480, 32), GREY),
            Some(st),
            false,
            &mut r.clock,
        )
        .unwrap();
    assert!(matches!(step, Step::Wait(_)), "commit: {step:?}");
    assert!(r.g.commit_pending());
    release(&mut r);
    assert_eq!(drive(&mut r, step), Step::Recovered, "commit");
    assert!(!r.g.busy() && !r.g.commit_pending(), "the commit ended");
    // E6: its layer is held for the next frame, never shown over the
    // screen's previous one, at any refresh until that frame lands.
    for _ in 0..3 {
        let t = r.clock.now_us().wrapping_add(16_700);
        r.clock.set(t);
        assert_eq!(r.g.poll(&mut r.clock), Step::Idle, "nothing due");
        assert_eq!(r.g.layer(), None, "the layer held");
        assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF, "the screen as it was");
    }
    // The next frame (rp-today's whole redraw after `Recovered`, a plain
    // frame) lands with the held layer, in one refresh.
    let step =
        r.g.frame(&fill(Rect::new(0, 0, 480, 32), GREY), &mut r.clock)
            .unwrap();
    assert_ne!(drive(&mut r, step), Step::Recovered, "the redraw");
    assert_eq!(r.g.layer(), Some(st), "the layer with its frame");
    assert_eq!(r.on_screen(5, 5), GREY & 0xFF_FFFF);
    assert!(!r.g.commit_pending());
    // A commit made while one is held replaces it: the latest wins.
    drop_next(&mut r);
    let step =
        r.g.frame_commit(
            c,
            &fill(Rect::new(0, 0, 480, 32), WHITE),
            None,
            false,
            &mut r.clock,
        )
        .unwrap();
    release(&mut r);
    assert_eq!(drive(&mut r, step), Step::Recovered, "dropped again");
    assert_eq!(r.g.layer(), Some(st), "still the shown layer");
    // The next commit goes on, and its frame shows.
    let step =
        r.g.frame_commit(
            c,
            &fill(Rect::new(0, 0, 480, 32), GREY),
            None,
            false,
            &mut r.clock,
        )
        .unwrap();
    assert_ne!(drive(&mut r, step), Step::Recovered, "the next commit");
    assert_eq!(r.g.layer(), None);
    assert_eq!(r.on_screen(5, 5), GREY & 0xFF_FFFF);

    // An aside commit (Reveal's start): dropped, nothing is held aside and
    // the layer stays off; the next commit isn't refused.
    let aside = LayerState {
        src: Source::Aside,
        ..st
    };
    drop_next(&mut r);
    let step =
        r.g.frame_commit(
            c,
            &fill(Rect::new(0, 0, 480, 640), BLUE),
            Some(aside),
            true,
            &mut r.clock,
        )
        .unwrap();
    assert!(matches!(step, Step::Wait(_)), "aside: {step:?}");
    release(&mut r);
    assert_eq!(drive(&mut r, step), Step::Recovered, "aside");
    assert!(!r.g.aside_held(), "nothing held aside");
    assert_eq!(r.g.layer(), None, "the layer off: nothing to show");
    assert!(!r.g.busy() && !r.g.commit_pending());
    assert_eq!(r.on_screen(5, 5), GREY & 0xFF_FFFF, "the screen as it was");
    assert_eq!(
        r.frame(&fill(Rect::new(0, 0, 480, 32), WHITE)),
        Step::Shown,
        "ordinary frames go on"
    );
    assert_eq!(r.on_screen(5, 5), WHITE & 0xFF_FFFF);
}

mod moving {
    //! R414 build step 3: a moving list composed by the 3D core, on both
    //! engines' models, held to the CPU renderer (the look's reference)
    //! and to the 2D path's own screen.

    use super::*;
    use rp_draw::{Font, Glyph, NO_CLIP};
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;
    use std::vec::Vec;

    static DOT: Glyph = Glyph {
        w: 3,
        h: 5,
        left: 0,
        top: 5,
        advance: 4,
        cover: &[
            255, 128, 40, 200, 255, 90, 10, 60, 255, 180, 70, 30, 255, 255, 255,
        ],
        sub: 0,
    };
    static FONT: Font = Font {
        line: 10,
        ascent: 8,
        first: b'A',
        glyphs: &[DOT, DOT, DOT],
        glow: None,
        glows: false,
        more: None,
    };

    /// The list's window: off the 4-pixel grid at the top, an odd height.
    const WIN: Rect = Rect::new(0, 102, 480, 403);
    /// What the 3D core composes of it.
    const AREA: Rect = Rect::new(0, 104, 480, 400);

    /// The backdrop picture: every channel moving (RGB565).
    fn backdrop() -> Vec<u16> {
        (0..480 * 640u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u16)
            .collect()
    }

    /// A list at `offset` (rows skipped outside the window, as apps do),
    /// row `odd` recoloured: every tile kind (banded glass a fill a row,
    /// opaque rows, a translucent gradient and text over glass: content,
    /// gaps: bare), chrome above and below it.
    fn list(offset: i32, odd: Option<i32>) -> Frame {
        list_with(offset, odd, false, None)
    }

    /// [`list`], with chrome under the list in its area (`under`: drawn
    /// before it), and with a letter strip over it (`strip`: the letter
    /// in the focus colour), as Contacts' (R420): its app clip set back
    /// after the list, 26 letters down the right.
    fn list_with(offset: i32, odd: Option<i32>, under: bool, strip: Option<u16>) -> Frame {
        let chrome = Cmd::Fill {
            r: Rect::new(400, 480, 40, 40),
            color: BLUE,
        };
        list_under(offset, odd, under.then_some(chrome), strip)
    }

    /// [`list_with`], with `under` drawn before the list.
    fn list_under(offset: i32, odd: Option<i32>, under: Option<Cmd>, strip: Option<u16>) -> Frame {
        let mut f = Frame::new();
        list_into(&mut f, offset, odd, under, strip);
        f
    }

    /// [`list_under`] built in `f`, as the shell builds each frame in its one.
    fn list_into(
        f: &mut Frame,
        offset: i32,
        odd: Option<i32>,
        under: Option<Cmd>,
        strip: Option<u16>,
    ) {
        f.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
        f.set_floor_picture(true);
        f.damage(Rect::new(0, 0, 480, 640));
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, 100),
            color: WHITE,
        });
        if let Some(c) = under {
            f.push(c);
        }
        f.push(Cmd::Moving { r: WIN, offset });
        for k in 0..60 {
            let y = 102 + 34 * k - offset;
            if y + 30 <= 102 || y >= 505 {
                continue;
            }
            // (below 0: three rows from there, a picture's height)
            let on = odd.is_some_and(|o| k == o || o < 0 && (-o..3 - o).contains(&k));
            let tint = if on { 0x30 } else { 0 };
            match k % 4 {
                0 => {
                    for j in 0..30 {
                        let yy = y + j;
                        if (102..505).contains(&yy) {
                            f.push(Cmd::Fill {
                                r: Rect::new(16, yy as u16, 448, 1),
                                color: 0x7000_4080 | (j as u32 * 6 + tint) << 16,
                            });
                        }
                    }
                }
                1 => f.push(Cmd::Fill {
                    r: Rect::new(0, y.max(0) as u16, 480, 30),
                    color: 0xFF20_6040 | tint,
                }),
                2 => f.push(Cmd::HGradient {
                    r: Rect::new(8, y.max(0) as u16, 464, 30),
                    left: 0x9030_10F0,
                    right: 0x40F0_8010 | tint,
                }),
                _ => {
                    f.push(Cmd::Fill {
                        r: Rect::new(24, y.max(0) as u16, 432, 30),
                        color: 0x50FF_FFFF,
                    });
                    if y > 0 {
                        f.text(
                            40 + tint as u16,
                            (y + 20) as u16,
                            &FONT,
                            0xFF10_1010,
                            b"ABCAB",
                        );
                    }
                }
            }
        }
        if let Some(hl) = strip {
            f.push(Cmd::Clip {
                r: Rect::new(0, 36, 480, 564),
            });
            for k in 0..26u16 {
                let c = [b"A", b"B", b"C"][usize::from(k % 3)];
                let col = if k == hl { 0xFF20_90F0 } else { 0xB0E0_E0F0 };
                f.text(447, 124 + 18 * k, &FONT, col, c);
            }
        }
        f.push(Cmd::Clip { r: NO_CLIP });
        f.push(Cmd::Fill {
            r: Rect::new(0, 560, 480, 80),
            color: 0xFF80_4020,
        });
    }

    /// The CPU reference's pixels of `f` over the backdrop (32 bits).
    fn reference(f: &Frame, back: &[u16]) -> Vec<u32> {
        let (mut px, mut plane) = (std::vec![0; 480 * 640], std::vec![0u8; 0]);
        let layer = Layer::new(&mut px, 480, 640, 480).unwrap();
        let mut cpu = CpuRenderer::new(layer, &mut plane, 0, PlaneFormat::Argb8888);
        cpu.set_floor_picture(Some(back));
        rp_draw::Renderer::draw(&mut cpu, f);
        let _ = cpu;
        px
    }

    /// A rig whose screens are dithered as on the device, the backdrop
    /// picture in its pool, the 3D compose lent its RAM.
    fn rig_moving(back: &[u16]) -> Rig {
        let mut r = rig();
        r.g.two_d().dither = true;
        let at = r.g.pool.alloc(480 * 640 * 2, 128).unwrap() as usize;
        {
            let mut m = r.mem.borrow_mut();
            for (i, p) in back.iter().enumerate() {
                m[at + 2 * i..at + 2 * i + 2].copy_from_slice(&p.to_le_bytes());
            }
        }
        r.g.two_d().set_floor_picture(Some(at));
        let words =
            std::boxed::Box::leak(std::vec![0x5A5A_5A5Au32; compose::WORDS].into_boxed_slice());
        assert!(r.g.lend_rows(words));
        r
    }

    impl Rig {
        fn frame_moving(&mut self, f: &mut Frame) -> Step {
            let mut step = self.g.frame_moving(f, &mut self.clock).unwrap();
            for _ in 0..10_000 {
                match step {
                    Step::Wait(t) => {
                        self.clock.set(t);
                        step = self.g.poll(&mut self.clock);
                    }
                    s => return s,
                }
            }
            panic!("never finished");
        }

        /// The scene rendered whole again into a 32-bit picture: the 3D
        /// path's own pixels before the dither.
        fn scene_32(&mut self) -> Vec<u32> {
            let at = self.g.pool.alloc(480 * 400 * 4, 128).unwrap();
            let pic = Picture::packed(at, 480, 400, rp_mbx3d_render::PixelFormat::Argb8888);
            let s = self
                .g
                .three_d
                .as_deref_mut()
                .unwrap()
                .scene
                .as_mut()
                .unwrap();
            s.r.invalidate_all();
            let (e, mem) = self.g.two_d.parts();
            let t = r3d::Target {
                picture: pic,
                x: 0,
                y: 0,
            };
            let due =
                s.r.render(&mut e.regs, mem, &mut self.clock, t)
                    .unwrap()
                    .unwrap();
            self.clock.set(due);
            loop {
                match s.r.poll(&mut e.regs, mem, &mut self.clock) {
                    Poll::Done(_) => break,
                    Poll::Wait(t) => self.clock.set(t),
                    p => panic!("{p:?}"),
                }
            }
            let px = (0..480 * 400)
                .map(|i| self.px(pic, i % 480, i / 480))
                .collect();
            assert!(self.g.pool.free(at, 480 * 400 * 4));
            px
        }
    }

    fn near(a: u32, b: u32, tol: u32) -> bool {
        [0, 8, 16]
            .iter()
            .all(|&s| ((a >> s) & 0xFF).abs_diff((b >> s) & 0xFF) <= tol)
    }

    /// Within a step of RGB565 in each channel (widened pixels).
    fn near565(a: u32, b: u32) -> bool {
        [(16, 3), (8, 2), (0, 3)]
            .iter()
            .all(|&(s, k)| ((a >> s & 0xFF) >> k).abs_diff((b >> s & 0xFF) >> k) <= 1)
    }

    #[test]
    fn the_cores_dither_is_the_2d_frames() {
        for (y, row) in rp_mbx_render::DITHER_3D.iter().enumerate() {
            assert_eq!(row[..], rp_mbx3d_render::model::DITHER[4 * y..4 * y + 4]);
        }
    }

    #[test]
    fn the_area_is_the_windows_whole_tiles_on_the_dither_grid() {
        assert_eq!(compose::area_of(WIN), Some(AREA));
        assert_eq!(
            compose::area_of(Rect::new(3, 0, 480, 640)),
            Some(Rect::new(4, 0, 472, 512))
        );
        assert_eq!(compose::area_of(Rect::new(0, 0, 480, 15)), None);
        assert_eq!(compose::area_of(Rect::new(0, 2, 7, 100)), None);
        assert_eq!(compose::eligible(&list(0, None)).map(|e| e.2), Ok(AREA));
        // Chrome under the list in its area: the 2D path.
        assert_eq!(
            compose::eligible(&list_with(0, None, true, None)),
            Err(compose::Why::Covered)
        );
        // Text over it (after it: Contacts' letter strip, R420): its
        // overlay, composed; a fill over it too (R757: a toast; the overlay
        // sets it over the floor, opaque, as the 2D path does), where the
        // window has a floor.
        assert_eq!(
            compose::eligible(&list_with(0, None, false, Some(3))).map(|e| e.2),
            Ok(AREA)
        );
        let mut f = list_with(0, None, false, Some(3));
        f.push(Cmd::Fill {
            r: Rect::new(400, 480, 40, 40),
            color: BLUE,
        });
        assert_eq!(compose::eligible(&f).map(|e| e.2), Ok(AREA));
        let mut f = list(0, None);
        f.set_floor_picture(false);
        assert_eq!(compose::eligible(&f), Err(compose::Why::Floor));
        assert_eq!(
            compose::eligible(&fill(AREA, BLUE)),
            Err(compose::Why::NoList)
        );
    }

    /// R1111 (ADR-0042 decision 17): with the plane a film's, whose places
    /// are in the 3D core's parameter memory, no way in opens a scene, and
    /// none calls it a want of room (nothing is dropped for it).
    #[test]
    fn no_scene_opens_while_a_film_has_the_plane() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let c = r.g.client(2 << 20).unwrap();
        let full = r.g.picture_texture(c, 6, 1, 576).unwrap();
        let half = r.g.picture_texture(c, 5, 1, 288).unwrap();
        assert!(r.g.lend_plane(true));
        // A moving list, its rows ahead, a client's scene, a halving.
        assert_eq!(r.frame_moving(&mut list(0, None)), Step::Shown);
        let st = r.g.compose_stats().unwrap();
        assert_eq!((st.frames, st.why), (0, Some(compose::Why::Layer)));
        assert!(!compose::Why::Layer.room());
        assert!(!r.g.rows_warm(&list(0, None)));
        assert_eq!(r.g.open_scene(c, 0, 36, 480, 560), Err(Error::LayerAnd3d));
        assert_eq!(
            r.g.halve_into(c, full, half, (480, 576), 0, &mut r.clock),
            Err(Error::LayerAnd3d)
        );
        assert_eq!(r.g.core_free(), Err(Error::LayerAnd3d));
        assert!(r.g.open().is_none());
        // Given back, the 3D core is the list's again, once its rows are
        // drawn ahead (asked for above).
        assert!(r.g.lend_plane(false));
        assert!((0..1000).any(|_| !r.g.rows_warm(&list(13, None))));
        assert_eq!(r.frame_moving(&mut list(13, None)), Step::Shown);
        assert_eq!(r.g.compose_stats().unwrap().frames, 1);
    }

    /// The compose is a speed-up: with its scene open (an app's list just
    /// composed), a client's own scene (the carousel's, SPB-3e) and a
    /// face's halving take the 3D core from it, its area drawn by 2D next.
    #[test]
    fn a_clients_scene_and_a_halving_take_the_3d_core_from_the_compose() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut f = list(0, None);
        assert_eq!(r.frame_moving(&mut f), Step::Shown);
        assert_eq!(r.g.compose_stats().unwrap().frames, 1);
        assert!(r.g.open().is_some(), "the compose holds its scene");
        let c = r.g.client(2 << 20).unwrap();
        let full = r.g.picture_texture(c, 6, 1, 576).unwrap();
        let half = r.g.picture_texture(c, 5, 1, 288).unwrap();
        assert_eq!(
            r.g.halve_into(c, full, half, (480, 576), 0, &mut r.clock),
            Ok(())
        );
        let mut f = list(13, None);
        assert_eq!(r.frame_moving(&mut f), Step::Shown);
        assert!(r.g.open().is_some(), "composed again");
        r.g.open_scene(c, 0, 36, 480, 560).unwrap();
        assert_eq!(r.g.open().map(|s| s.owner), Some(c.0));
        // The compose stays off while the client's scene is open.
        let mut f = list(26, None);
        assert_eq!(r.frame_moving(&mut f), Step::Shown);
        assert_eq!(r.g.open().map(|s| s.owner), Some(c.0));
        r.g.close_scene(c).unwrap();
    }

    /// K9: a drag's next frame has its rows drawn into the ring while the
    /// last frame renders and is copied ([`Graphics::rows_ahead`]): the
    /// screens show the very pixels of the same frames composed in turn,
    /// no row the render in flight samples is drawn before it ends, and the
    /// frame's own compose draws only what was left.
    #[test]
    fn a_drag_s_rows_drawn_ahead_while_the_last_frame_renders_are_the_frames_composed_in_turn() {
        assert_eq!(drag_ahead(false, false, false, &DRAG), [0, 0]);
    }

    /// R824: a render that hangs with the next frame made beside it: the
    /// words kept are stored once the core is stopped, its array written
    /// again, and the next frame is whole.
    #[test]
    fn a_hang_with_the_next_frame_made_beside_it_costs_only_that_render() {
        let made = drag_ahead(true, true, false, &DRAG);
        assert!(made[1] > 4, "{made:?}");
    }

    /// R824: more words than the room to keep them: the frame is composed
    /// again when it is handed in, every object set anew, and looks the same.
    #[test]
    fn a_frame_made_beside_a_render_past_its_room_is_made_again() {
        HELD.set(64);
        let made = drag_ahead(true, false, false, &DRAG);
        assert!(made[0] > 5 && made[1] == 0, "{made:?}");
        HELD.set(0);
        assert_eq!(
            drag_ahead(true, false, false, &DRAG),
            [0, 0],
            "no room lent: never"
        );
        HELD.set(rp_vram_map::HELD_WORDS);
    }

    /// A frame's keys are made once while it stands, and again whenever its
    /// commands change (cleared and built again at the same length, its
    /// colours mapped), so a kept set never hides a changed row.
    #[test]
    fn a_frame_s_stamp_changes_with_its_commands() {
        let mut f = Frame::new();
        let fill = |color| Cmd::Fill {
            r: Rect::new(0, 0, 8, 8),
            color,
        };
        f.push(fill(BLUE));
        assert_eq!(f.stamp(), None, "never cleared: never kept");
        f.clear();
        f.push(fill(BLUE));
        let a = f.stamp();
        assert!(a.is_some() && a == f.stamp());
        f.push(fill(BLUE));
        let b = f.stamp();
        assert_ne!(a, b, "a push");
        f.clear();
        f.push(fill(WHITE));
        f.push(fill(BLUE));
        let c = f.stamp();
        assert_ne!(b, c, "built again, as long");
        f.map_colors(|c, _| !c);
        assert_ne!(c, f.stamp(), "its colours mapped");

        // Through the compose: a row recoloured where the list stands, in
        // the same frame cleared, is drawn again.
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut f = list(0, None);
        f.clear();
        let fill_in = |f: &mut Frame, color| {
            f.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
            f.set_floor_picture(true);
            f.damage(Rect::new(0, 0, 480, 640));
            f.push(Cmd::Moving { r: WIN, offset: 0 });
            f.push(Cmd::Fill {
                r: Rect::new(16, 200, 448, 32),
                color,
            });
            f.push(Cmd::Clip {
                r: rp_draw::NO_CLIP,
            });
        };
        let mut rows = std::vec::Vec::new();
        for color in [0xFF20_6040, 0xFF20_6040, 0xFFC0_2040] {
            f.clear();
            fill_in(&mut f, color);
            assert_eq!(r.frame_moving(&mut f), Step::Shown);
            rows.push(r.g.compose_stats().unwrap().rows);
        }
        assert_eq!((rows[1] - rows[0], rows[2] - rows[1]), (0, 32));
    }

    /// R813: a page's list new to the ring goes by 2D while its rows are
    /// drawn a few a call ([`Graphics::rows_warm`]), then the first frame of
    /// a drag is composed with only the rows it scrolled in to draw, and
    /// shows the very pixels of one composed cold (the 2D path's own frame may
    /// round a blend by a step, as it always has beside the 3D core's). A list changed whole (a
    /// tab, a jump) waits the same way.
    #[test]
    fn a_still_list_s_rows_are_drawn_before_a_finger_comes() {
        let back = backdrop();
        let (mut warm, mut cold) = (rig_moving(&back), rig_moving(&back));
        let stats = |r: &Rig| r.g.compose_stats().unwrap();
        let same = |a: &mut Rig, b: &mut Rig, what: &str| {
            for y in 0..640 {
                for x in 0..480 {
                    assert_eq!(a.on_screen(x, y), b.on_screen(x, y), "{what} ({x}, {y})");
                }
            }
        };
        let warmed = |r: &mut Rig, f: &Frame| {
            let rows = stats(r).rows;
            let (mut calls, mut most) = (0, 0);
            loop {
                let at = stats(r).rows;
                let more = r.g.rows_warm(f);
                most = most.max(stats(r).rows - at);
                calls += 1;
                assert!(calls < 200, "never done");
                if !more {
                    break;
                }
            }
            assert!(
                most <= compose::STRIP_ROWS as u32 / 2,
                "{most} rows in one call"
            );
            stats(r).rows - rows
        };
        // the page before any list: the program's passes have begun
        assert!(!warm.g.rows_warm(&Frame::new()));
        for (from, odd) in [(0, None), (900, Some(30))] {
            let mut f = list(from, odd);
            let frames = stats(&warm).frames;
            assert_eq!(warm.frame_moving(&mut f), Step::Shown);
            assert_eq!(stats(&warm).frames, frames, "composed cold");
            assert_eq!(stats(&warm).why, Some(compose::Why::Cold));
            assert_eq!(cold.frame_moving(&mut list(from, odd)), Step::Shown);
            assert_eq!(warmed(&mut warm, &f), 400, "the area's rows");
            assert_eq!(warmed(&mut warm, &f), 0, "once");
            let (rows, frames) = (stats(&warm).rows, stats(&warm).frames);
            assert_eq!(warm.frame_moving(&mut list(from + 12, odd)), Step::Shown);
            assert_eq!(cold.frame_moving(&mut list(from + 12, odd)), Step::Shown);
            assert_eq!(stats(&warm).frames, frames + 1, "{:?}", stats(&warm).why);
            assert_eq!(stats(&warm).rows - rows, 12, "only what scrolled in");
            same(&mut warm, &mut cold, "dragged");
            // a row pressed where the list stands is the 3D core's still;
            // a picture as tall as three rows moving in it is the 2D's
            let frames = stats(&warm).frames;
            let pressed = odd.map_or(Some(from / 34 + 3), |_| None);
            assert_eq!(
                warm.frame_moving(&mut list(from + 12, pressed)),
                Step::Shown
            );
            assert_eq!(stats(&warm).frames, frames + 1, "{:?}", stats(&warm).why);
            assert_eq!(
                cold.frame_moving(&mut list(from + 12, pressed)),
                Step::Shown
            );
            let picture = Some(-(from / 34 + 4));
            assert_eq!(
                warm.frame_moving(&mut list(from + 12, picture)),
                Step::Shown
            );
            assert_eq!(stats(&warm).frames, frames + 1, "the CPU drew it");
            assert_eq!(
                cold.frame_moving(&mut list(from + 12, picture)),
                Step::Shown
            );
        }
    }

    /// The same with every render chasing the scan on the shown screen, as
    /// the X51v's drags run: the rows wait in the program's RAM and the
    /// 2700G's memory isn't written while the core reads it.
    #[test]
    fn a_drag_s_rows_drawn_beside_a_render_chasing_the_scan_wait_for_its_end() {
        // R824: and nearly every whole frame is made beside the last one's
        // render, only its start left to do
        let made = drag_ahead(true, false, false, &DRAG);
        assert!(made[1] > 5 && made[0] == made[1], "{made:?}");
    }

    /// today-0144 on the X51v: Music's song list moved at 33 fps, its
    /// renders longer than a refresh and each frame wanted near the end of
    /// the last one's: it was then made after that, not beside it.
    #[test]
    fn a_frame_wanted_as_the_last_render_ends_is_made_beside_it_all_the_same() {
        let made = drag_ahead(true, false, true, &DRAG);
        assert!(made[1] > 5 && made[0] == made[1], "{made:?}");
    }

    /// Radio's stations and Music's Songs, flicked hard: some fifty new rows
    /// a frame at 30 fps. All are drawn beside the last render, so the frame
    /// is ready as it ends and the list can get back to a frame a refresh.
    #[test]
    fn a_hard_flick_s_fifty_rows_a_frame_are_all_drawn_beside_the_last_render() {
        let flick = [0, 51, 102, 153, 204, 255, 204, 153, 102, 51];
        let made = drag_ahead(true, false, false, &flick);
        assert!(made[1] > 5 && made[0] == made[1], "{made:?}");
    }

    /// A finger's drag: each frame scrolls in new rows.
    const DRAG: [i32; 10] = [0, 18, 37, 55, 74, 90, 71, 52, 30, 9];

    /// The frames made beside a render, and those handed in so. `hang`: the
    /// fourth's render never ends. `late`: each frame wanted only as the
    /// last one's render is about to be looked at (a slow render's).
    fn drag_ahead(chase: bool, hang: bool, late: bool, offsets: &[i32]) -> [u32; 2] {
        let back = backdrop();
        let mut ahead = rig_moving(&back);
        let mut turn = rig_moving(&back);
        let quick = |r: &mut Rig| {
            for _ in 0..if chase { 8 } else { 0 } {
                r.g.sched.record(6_000);
            }
        };
        // the list alone changing (2D's part would send a frame aside)
        let list = |o: i32, odd| {
            let mut f = list(o, odd);
            if chase && o != 0 {
                f.cut_damage(Rect::new(0, 0, 480, 104));
                f.cut_damage(Rect::new(0, 504, 480, 136));
            }
            f
        };
        assert_eq!(ahead.frame_moving(&mut list(offsets[0], None)), Step::Shown);
        assert_eq!(turn.frame_moving(&mut list(offsets[0], None)), Step::Shown);
        // (one frame, built again for each, as the shell's)
        let mut f = Frame::new();
        let build = |f: &mut Frame, o: i32| {
            f.clear();
            list_into(f, o, None, None, None);
            if chase {
                f.cut_damage(Rect::new(0, 0, 480, 104));
                f.cut_damage(Rect::new(0, 504, 480, 136));
            }
        };
        build(&mut f, offsets[1]);
        let (mut early, mut own_rows, mut turn_rows) = (0u32, 0u32, 0u32);
        let mut beside = 0;
        for (n, &o) in offsets.iter().enumerate().skip(1) {
            quick(&mut ahead);
            quick(&mut turn);
            let rows0 = ahead.g.compose_stats().unwrap().rows;
            let hangs = hang && n == 4;
            ahead.g.two_d().parts().0.regs.three.hang_next = hangs;
            turn.g.two_d().parts().0.regs.three.hang_next = hangs;
            let end = if hangs { Step::Recovered } else { Step::Shown };
            let mut step = ahead.g.frame_moving(&mut f, &mut ahead.clock).unwrap();
            own_rows += ahead.g.compose_stats().unwrap().rows - rows0;
            let next = offsets.get(n + 1);
            if let Some(&o2) = next {
                build(&mut f, o2);
            }
            for _ in 0..10_000 {
                if late && let Step::Wait(t) = step {
                    ahead.clock.set(t);
                }
                if next.is_some() {
                    let nf = &f;
                    let chasing = ahead.g.job_kind() == 4;
                    let before = chasing.then(|| ahead.mem.borrow().clone());
                    let drawn = ahead.g.rows_ahead(nf, &mut ahead.clock);
                    early += drawn;
                    if let Some(m) = before {
                        beside += drawn;
                        assert!(
                            *ahead.mem.borrow() == m,
                            "frame {n}: the core's memory written"
                        );
                    }
                }
                match step {
                    Step::Wait(t) => {
                        ahead.clock.set(t);
                        step = ahead.g.poll(&mut ahead.clock);
                    }
                    _ => break,
                }
            }
            assert_eq!(step, end, "frame {n}");
            let t0 = turn.g.compose_stats().unwrap().rows;
            assert_eq!(turn.frame_moving(&mut list(o, None)), end, "frame {n}");
            turn_rows += turn.g.compose_stats().unwrap().rows - t0;
            if hangs {
                continue;
            }
            for y in 0..640 {
                for x in 0..480 {
                    assert_eq!(
                        ahead.on_screen(x, y),
                        turn.on_screen(x, y),
                        "frame {n} ({x}, {y})"
                    );
                }
            }
        }
        let st = ahead.g.starts();
        std::println!(
            "{early} rows drawn ahead; {own_rows} at the frames' own composes, {turn_rows} in turn; {} behind the scan, {} aside",
            st.behind,
            st.screen1
        );
        let made = ahead.g.compose_stats().unwrap();
        std::println!(
            "{:?} made beside a render, then handed in so; the looks by how they ended: {:?}",
            made.aheads,
            made.ahead_whys
        );
        assert!(early > 0, "no row drawn ahead");
        assert_eq!(chase, beside > 0, "{beside} beside a chasing render");
        assert!(own_rows < turn_rows, "{own_rows} vs {turn_rows}");
        // every row drawn once: ahead or at its frame, never both
        assert_eq!(early + own_rows, turn_rows);
        made.aheads
    }

    #[test]
    fn a_moving_list_composed_by_the_3d_core_is_the_references_and_the_2d_paths() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut two = rig_moving(&back);
        let frames = [
            (0, None),
            (13, None),
            (13, Some(5)),
            (61, Some(5)),
            (-9, None),
        ];
        for (n, (offset, odd)) in frames.into_iter().enumerate() {
            let rows0 = r.g.compose_stats().unwrap().rows;
            let mut f = list(offset, odd);
            let want = reference(&f, &back);
            assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {n}");
            let st = r.g.compose_stats().unwrap();
            assert_eq!(
                (st.frames, st.skipped),
                (n as u32 + 1, 0),
                "frame {n}: {st:?}"
            );
            let drawn = st.rows - rows0;
            std::println!("frame {n}: {drawn} rows drawn, {st:?}");
            match n {
                // Everything first; in place, one row recoloured: its rows.
                0 => assert_eq!(drawn, 400),
                2 => assert_eq!(drawn, 30),
                _ => assert!(drawn < 400),
            }
            // At 32 bits the 3D path is the reference within 2.
            let got = r.scene_32();
            for y in 0..400u32 {
                for x in 0..480u32 {
                    let g = got[(y * 480 + x) as usize];
                    let w = want[((y + 104) * 480 + x) as usize];
                    assert!(
                        near(g, w, 2),
                        "frame {n} ({x}, {}): {g:08x} vs {w:08x}",
                        y + 104
                    );
                }
            }
            // On screen (RGB565, both dithered by the one matrix): the 2D
            // path's frame within a step, and the same pixels outside.
            two.frame(&list(offset, odd));
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    let inside = AREA.contains_point(x as u16, y as u16);
                    assert!(
                        if inside { near565(a, b) } else { a == b },
                        "frame {n} ({x}, {y}): 3D {a:06x} vs 2D {b:06x}"
                    );
                }
            }
        }
        let st = r.g.compose_stats().unwrap();
        assert!(st.tiles.iter().all(|&t| t > 0), "every kind drawn: {st:?}");
    }

    /// Notes' home as the run of 2026-12-03 drew it: two columns of opaque
    /// sheets (each a paper fill and a line of text), whole sheets only
    /// while the list is still and any part while the pen holds it (R469's
    /// `List::shows`).
    fn sheets(offset: i32, held: bool) -> Frame {
        let mut f = Frame::new();
        f.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
        f.set_floor_picture(true);
        f.damage(Rect::new(0, 0, 480, 640));
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, 100),
            color: WHITE,
        });
        f.push(Cmd::Moving { r: WIN, offset });
        let (top, bottom) = (i32::from(WIN.y), i32::from(WIN.bottom()));
        let mut col = [0i32, 0];
        for k in 0..24 {
            let c = usize::from(col[1] < col[0]);
            let h = 64 + 22 * (k % 3);
            let y = top + col[c] - offset;
            col[c] += h + 8;
            let shown = if held {
                y + h > top && y < bottom
            } else {
                y >= top && y + h <= bottom
            };
            if !shown || y < 0 {
                continue;
            }
            let x = 16 + 228 * c as u16;
            f.push(Cmd::Fill {
                r: Rect::new(x, y as u16, 220, h as u16),
                color: 0xFFF0_E8C0 - (k as u32) * 0x0004_0300,
            });
            f.text(x + 12, (y + 26) as u16, &FONT, 0xFF10_1010, b"ABCAB");
        }
        f.push(Cmd::Clip { r: NO_CLIP });
        f.push(Cmd::Fill {
            r: Rect::new(0, 560, 480, 80),
            color: 0xFF80_4020,
        });
        f
    }

    #[test]
    fn notes_sheets_dragged_from_still_are_the_2d_paths_every_frame() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut two = rig_moving(&back);
        // Still at the top, the pen down and dragged up 7 px a refresh,
        // then down again, lifted and still.
        let mut frames = std::vec![(0, false)];
        frames.extend((1..=20).map(|k| (7 * k, true)));
        frames.extend((0..=20).rev().map(|k| (5 * k + 3, true)));
        frames.push((3, false));
        let mut bad = std::vec::Vec::new();
        for (n, &(offset, held)) in frames.iter().enumerate() {
            let mut f = sheets(offset, held);
            r.frame_moving(&mut f);
            two.frame(&sheets(offset, held));
            let mut wrong = 0;
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    let inside = AREA.contains_point(x as u16, y as u16);
                    if !(if inside { near565(a, b) } else { a == b }) {
                        wrong += 1;
                    }
                }
            }
            if wrong > 0 {
                bad.push((n, offset, held, wrong));
            }
        }
        let st = r.g.compose_stats().unwrap();
        assert!(st.frames > 0, "{st:?}");
        assert!(
            bad.is_empty(),
            "frames unlike the 2D path's (n, offset, held, pixels): {bad:?}; {st:?}"
        );
    }

    /// R813: a list's window that grows as a drag starts (its large title
    /// folding) copies only its new rows of the backdrop, and draws what
    /// the 2D path does, wherever its top lies; back to its old size, none.
    #[test]
    fn a_window_that_grows_copies_only_its_new_backdrop_rows() {
        let list = |win: Rect, offset: i32| {
            let mut f = Frame::new();
            f.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
            f.set_floor_picture(true);
            f.damage(Rect::new(0, 0, 480, 640));
            f.push(Cmd::Moving { r: win, offset });
            for k in 0..40 {
                let y = i32::from(win.y) + 34 * k - offset;
                let r = Rect::new(16, y.max(0) as u16, 448, 20);
                if y >= i32::from(win.y) && r.bottom() <= win.bottom() {
                    f.push(Cmd::Fill {
                        r,
                        color: 0x6000_40A0,
                    });
                }
            }
            f.push(Cmd::Clip {
                r: rp_draw::NO_CLIP,
            });
            f
        };
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut two = rig_moving(&back);
        // (window, offset, rows copied for it)
        let (small, tall) = (Rect::new(0, 184, 480, 368), Rect::new(0, 144, 480, 416));
        for (k, (win, offset, rows)) in [
            (small, 0, 368),
            (tall, 10, 48),
            (small, 24, 0),
            (tall, 3, 0),
            // past the texture's 512 rows: the new rows over the old
            (Rect::new(0, 32, 480, 320), 0, 112),
            (tall, 0, 208),
        ]
        .into_iter()
        .enumerate()
        {
            let before = r.g.compose_stats().unwrap().backs;
            let mut f = list(win, offset);
            assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {k}");
            let st = r.g.compose_stats().unwrap();
            assert_eq!(st.frames, k as u32 + 1, "{:?}", st.why);
            assert_eq!(st.backs - before, rows, "frame {k}");
            two.frame(&list(win, offset));
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    let inside = win.contains_point(x as u16, y as u16);
                    assert!(
                        if inside { near565(a, b) } else { a == b },
                        "frame {k} ({x}, {y}): 3D {a:06x} vs 2D {b:06x}"
                    );
                }
            }
        }
    }

    /// K9: Music's black glass (A2) dims the wallpaper with one
    /// see-through fill under its list; the compose takes the list (it was
    /// refused as covered, 20-22 fps on the X51v) and its frames are the
    /// 2D path's on screen, frame after frame as it moves. An opaque fill,
    /// or one over part of the area, stays the 2D path's.
    #[test]
    fn a_dimmed_floor_under_the_list_is_composed_as_the_2d_path_draws_it() {
        let dim = Cmd::Fill {
            r: Rect::new(0, 36, 480, 604),
            color: 0x5800_0000,
        };
        assert_eq!(
            compose::eligible(&list_under(0, None, Some(dim), None)).map(|e| e.2),
            Ok(AREA)
        );
        for c in [
            Cmd::Fill {
                r: Rect::new(0, 36, 480, 604),
                color: 0xFF00_0000,
            },
            Cmd::Fill {
                r: Rect::new(0, 200, 480, 40),
                color: 0x5800_0000,
            },
        ] {
            assert_eq!(
                compose::eligible(&list_under(0, None, Some(c), None)),
                Err(compose::Why::Covered)
            );
        }
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut two = rig_moving(&back);
        for (k, offset) in [0, 13, 61, -9].into_iter().enumerate() {
            let mut f = list_under(offset, None, Some(dim), None);
            assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {k}");
            assert_eq!(r.g.compose_stats().unwrap().frames, k as u32 + 1);
            let bands = AREA.h / 16 / compose::CHECK_TILE_ROWS + 1;
            for _ in 0..bands {
                let c = r.g.check_compose(&f).expect("checked");
                assert_eq!(c.wrong, 0, "frame {k}: {c:?}");
            }
            two.frame(&list_under(offset, None, Some(dim), None));
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    let inside = AREA.contains_point(x as u16, y as u16);
                    assert!(
                        if inside { near565(a, b) } else { a == b },
                        "frame {k} ({x}, {y}): 3D {a:06x} vs 2D {b:06x}"
                    );
                }
            }
        }
    }

    /// A layer's commit (a page's Reveal) takes the 3D core from the
    /// compose's scene: the X51v's os-0037-paging-4 froze on Weather, its
    /// composed page holding the core and every commit refused
    /// (LayerAnd3d). A client's own scene still refuses it.
    #[test]
    fn a_layer_commit_takes_the_3d_core_from_the_compose() {
        let dim = Cmd::Fill {
            r: Rect::new(0, 36, 480, 604),
            color: 0x5800_0000,
        };
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut f = list_under(0, None, Some(dim), None);
        assert_eq!(r.frame_moving(&mut f), Step::Shown);
        assert_eq!(r.g.compose_stats().unwrap().frames, 1);
        let c = r.g.client(4 << 20).unwrap();
        let h = r.g.picture(c, 480, 1332).unwrap();
        r.g.write_picture(c, h, 0, &[0]).unwrap();
        let st = LayerState {
            src: Source::Picture(h),
            win: page_win(0),
        };
        assert_eq!(
            r.g.frame_commit(c, &Frame::new(), Some(st), false, &mut r.clock)
                .map(|_| ()),
            Ok(())
        );
    }

    /// R840 (kit os-0041: scrolling sometimes left square
    /// holes in the glass): a glass list dragged both ways through
    /// many offsets, the damage only its window's as the shell gives it
    /// while it moves, each composed frame read back tile by tile against
    /// the CPU's reference (the device check, R471): no tile wrong.
    #[test]
    fn a_glass_list_dragged_both_ways_leaves_no_tile_wrong() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        // (both ways, odd steps so rows meet tiles at every phase)
        let mut offsets: Vec<i32> = (0..8).map(|k| k * 37).collect();
        offsets.extend((0..8).rev().map(|k| k * 37 + 11));
        let mut read = 0u32;
        let bands = AREA.h / 16 / compose::CHECK_TILE_ROWS + 1;
        let mut wrong = Vec::new();
        for (n, &o) in offsets.iter().enumerate() {
            for (kind, mut f) in [
                ("glass", glass_list(o, 58, 66).0),
                ("faded", faded_list(o, 32, 32, 0)),
                ("black glass", faded_list(o, 32, 32, 0x5800_0000)),
            ] {
                if n > 0 {
                    f.cut_damage(Rect::new(0, 0, 480, 640));
                    f.damage(WIN);
                }
                assert_eq!(r.frame_moving(&mut f), Step::Shown, "{kind} {o}");
                if r.g.compose_stats().is_none_or(|s| s.frames == 0) {
                    continue;
                }
                for _ in 0..bands {
                    if let Ok(c) = r.g.check_compose(&f) {
                        read += u32::from(c.tiles);
                        if c.wrong > 0 {
                            wrong.push((kind, o, c.wrong, c.named[0]));
                        }
                    }
                }
            }
        }
        assert!(
            r.g.compose_stats().is_some_and(|s| s.frames > 20) && read > 20_000,
            "composed: {:?}, {read} tiles read",
            r.g.compose_stats()
        );
        assert!(
            wrong.is_empty(),
            "{} frames with tiles wrong, first {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(6)]
        );
    }

    /// R840: a composed drag handed back to the 2D path, the still frames
    /// after it damaged only where they change (a clock in the bar), as the
    /// shell's are: the screen is what a whole 2D redraw shows.
    #[test]
    fn a_composed_drag_handed_back_to_2d_leaves_nothing_stale() {
        let back = backdrop();
        for kind in 0..3 {
            let make = |o: i32| match kind {
                0 => glass_list(o, 58, 66).0,
                1 => faded_list(o, 32, 32, 0),
                _ => list_under(o, None, None, None),
            };
            let mut r = rig_moving(&back);
            let mut two = rig_moving(&back);
            for (n, o) in [0, 17, 41, 77, 120, 151].into_iter().enumerate() {
                let mut f = make(o);
                if n > 0 {
                    f.cut_damage(Rect::new(0, 0, 480, 640));
                    f.damage(WIN);
                }
                assert_eq!(r.frame_moving(&mut f), Step::Shown);
            }
            assert!(
                r.g.compose_stats().is_some_and(|s| s.frames > 0),
                "{kind}: composed"
            );
            for k in 0..3 {
                let mut f = make(151);
                f.cut_damage(Rect::new(0, 0, 480, 640));
                f.damage(Rect::new(0, 0, 480, 40));
                assert_eq!(r.frame(&f), Step::Shown);
                two.frame(&make(151));
                let (a, b) = (r.mixed_all(), two.mixed_all());
                let (mut n, mut worst, mut bx) = (0u32, 0u32, Rect::new(0, 0, 0, 0));
                let mut big = 0u32;
                for i in 0..a.len() {
                    if a[i] != b[i] {
                        n += 1;
                        let d = [0, 8, 16]
                            .iter()
                            .map(|s| ((a[i] >> s) & 0xFF).abs_diff((b[i] >> s) & 0xFF))
                            .max()
                            .unwrap_or(0);
                        worst = worst.max(d);
                        big += u32::from(d > 8);
                        bx = bx.union(&Rect::new((i % 480) as u16, (i / 480) as u16, 1, 1));
                    }
                }
                std::println!(
                    "{kind} still {k}: {n} px differ, {big} by more than a step, worst {worst}, in {bx:?}"
                );
                assert!(
                    big == 0,
                    "{kind}: still frame {k}: {big} px off by more than a step"
                );
            }
        }
    }

    #[test]
    fn the_device_check_finds_a_composed_frame_right_and_names_a_tile_gone() {
        // R471: what the X51v reads back after a composed frame. Right,
        // every band of tiles matches the CPU's reference; a sheet wiped
        // back to the backdrop on screen (the notes disappear) is named,
        // with its tile's kind.
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut f = sheets(30, true);
        r.frame_moving(&mut f);
        assert_eq!(r.g.compose_stats().unwrap().frames, 1);
        let bands = AREA.h / 16 / compose::CHECK_TILE_ROWS + 1;
        let mut tiles = 0;
        for _ in 0..bands {
            let c = r.g.check_compose(&f).expect("checked");
            assert_eq!(c.area, AREA);
            assert_eq!(c.wrong, 0, "{c:?}");
            tiles += c.tiles;
        }
        assert!(
            tiles >= AREA.w / 8 * (AREA.h / 16),
            "every tile read: {tiles}"
        );
        // A sheet's tile (left column, the first sheet's rows) wiped to the
        // backdrop on screen.
        let front = r.g.two_d().front();
        let (x0, y0) = (24usize, 104usize + 16 * 3);
        {
            let mut m = r.mem.borrow_mut();
            for y in y0..y0 + 16 {
                for x in x0..x0 + 8 {
                    let i = y * 480 + x;
                    m[front + 2 * i..front + 2 * i + 2].copy_from_slice(&back[i].to_le_bytes());
                }
            }
        }
        let mut found = None;
        for _ in 0..bands {
            let c = r.g.check_compose(&f).expect("checked");
            if c.wrong > 0 {
                found = Some(c);
            }
        }
        let c = found.expect("the wiped tile found");
        assert_eq!(c.wrong, 1, "{c:?}");
        let t = c.named[0];
        assert_eq!(
            (
                usize::from(t.tx) * 8 + usize::from(AREA.x),
                usize::from(t.ty) * 16 + usize::from(AREA.y)
            ),
            (x0, y0)
        );
        assert_eq!(t.kind, 2, "an opaque sheet's tile");
        // Nothing composed (a 2D frame): no check.
        let mut g = list_with(0, None, true, None);
        r.frame_moving(&mut g);
        assert!(r.g.check_compose(&g).is_err());
    }

    /// An Aero panel's art (radius 12, its corners' edge the shell's own),
    /// made once.
    fn aero() -> &'static rp_draw::PanelArt {
        // Made once, as a shell's art is (its address is in the rows' keys:
        // made again each frame, every row read as changed).
        static ART: std::sync::OnceLock<&'static rp_draw::PanelArt> = std::sync::OnceLock::new();
        ART.get_or_init(aero_made)
    }

    fn aero_made() -> &'static rp_draw::PanelArt {
        use std::boxed::Box;
        // The shell's own corners, each pixel's share of the glass kept (a
        // made-up edge, one soft pixel a row, let the 2D engine's frost and
        // the 3D core's cut part by 10 pixels a corner of the real one, whose
        // edge fades over two or three: kit 21's `emu-game --swap`, R1172).
        let real = rp_shell::glass::Glass::over(None, [50, 50], 50, rp_shell::NO_SHADES)
            .art(rp_shell::glass::Which::Panel, true);
        let corner = |fx: bool, fy: bool| -> &'static rp_draw::Image {
            let img = real.corners[usize::from(fx) + 2 * usize::from(fy)];
            assert_eq!((img.w, img.h), (12, 12));
            let body = img.px[if fy { 0 } else { 11 * 12 } + if fx { 0 } else { 11 }] >> 24;
            let px: std::vec::Vec<u32> = img
                .px
                .iter()
                .map(|&p| (96 * (p >> 24)).div_ceil(body).min(255) << 24 | 0x0040_5060)
                .collect();
            Box::leak(Box::new(rp_draw::Image {
                w: 12,
                h: 12,
                px: Box::leak(px.into_boxed_slice()),
            }))
        };
        Box::leak(Box::new(rp_draw::PanelArt {
            radius: 12,
            rows: Box::leak(Box::new([0x6040_5060; 64])),
            top: [0x90FF_FFFF, 0x6040_5060],
            bottom: [0x6040_5060, 0x9000_0000],
            side: 0x6040_5060,
            corners: [
                corner(false, false),
                corner(true, false),
                corner(false, true),
                corner(true, true),
            ],
            frost: true,
            xf: rp_draw::Xf::NONE,
        }))
    }

    /// A list of Aero glass panels `h` tall every `pitch` rows, words on
    /// every other one; the panels' rectangles with it.
    fn glass_list(offset: i32, h: i32, pitch: i32) -> (Frame, Vec<Rect>) {
        let art = aero();
        let mut f = Frame::new();
        f.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
        f.set_floor_picture(true);
        f.damage(Rect::new(0, 0, 480, 640));
        f.push(Cmd::Moving { r: WIN, offset });
        let mut panels = Vec::new();
        for k in 0..40 {
            let y = 102 + pitch * k - offset;
            if y + h <= 102 || !(0..505).contains(&y) {
                continue;
            }
            let r = Rect::new(16, y as u16, 448, h as u16);
            f.push(Cmd::Panel {
                r,
                art,
                cut: 0,
                left: 0,
            });
            panels.push(r);
            if k % 2 == 0 {
                f.text(40, (y + 20) as u16, &FONT, 0xFF10_1010, b"ABCAB");
            }
        }
        f.push(Cmd::Clip { r: NO_CLIP });
        (f, panels)
    }

    /// [`glass_list`] faded `over` rows at its top and `under` at its foot,
    /// over the page's black glass `dim` (0: none), as Music's.
    fn faded_list(offset: i32, over: u16, under: u16, dim: u32) -> Frame {
        let mut f = Frame::new();
        f.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
        f.set_floor_picture(true);
        f.damage(Rect::new(0, 0, 480, 640));
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, 60),
            color: WHITE,
        });
        if dim != 0 {
            f.push(Cmd::Fill {
                r: Rect::new(0, 60, 480, 580),
                color: dim,
            });
        }
        for c in glass_list(offset, 58, 66).0.cmds() {
            f.push(*c);
        }
        for (h, up) in [(over, true), (under, false)] {
            if h > 0 {
                let y = if up { WIN.y } else { WIN.bottom() - h };
                f.push(Cmd::Fade {
                    r: Rect::new(WIN.x, y, WIN.w, h),
                    dim,
                    up,
                });
            }
        }
        f
    }

    /// R524, the switch (2026-12-16): a list slid on the page layer shows, through the display's own
    /// mixing, what the 2D path draws outside its rows (the fades and the rest of the screen) to the bit,
    /// and in them the look's own reference (the CPU's 32-bit pixels, the layer's rows being 32-bit: no
    /// dither) within a step of RGB565 (the lit backdrop's), the streaks where they are, but a few pixels
    /// where a corner's curve meets the lit pieces' cut (as the 3D path); a list standing still is handed
    /// back to the 2D path, the layer off, both screens whole again.
    #[test]
    fn a_list_slid_on_the_layer_shows_what_the_2d_path_draws() {
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        for dim in [0u32, 0x5800_0000] {
            let mut r = rig_glass(&back, true);
            r.g.set_slide_lists(true);
            let mut two = rig_glass(&back, true);
            let moves = [
                (0, 0, 32),
                (13, 13, 32),
                (61, 32, 32),
                (66, 32, 32),
                (-9, 0, 32),
                (300, 32, 32),
                (301, 32, 32),
            ];
            for (n, (offset, over, under)) in moves.into_iter().enumerate() {
                let panels = glass_list(offset, 58, 66).1;
                let mut f = faded_list(offset, over, under, dim);
                assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {n}");
                let st = r.g.slide_stats();
                assert_eq!((st.frames, st.begun), (n as u32 + 1, 1), "{n}: {st:?}");
                assert!(r.video().0, "{n}: the layer is on");
                two.frame(&faded_list(offset, over, under, dim));
                let (a, b) = (r.mixed_all(), two.mixed_all());
                let cpu = reference(&faded_list(offset, over, under, dim), &back);
                // (the rows between the fades, an even number of them)
                let top = AREA.y.max(WIN.y + over);
                let bottom = AREA.bottom().min(WIN.bottom() - under);
                let mid = Rect::new(AREA.x, top, AREA.w, (bottom - top) & !1);
                let (mut worst, mut bad) = (0, 0);
                let (mut out_n, mut out_box) = (0, Rect::new(0, 0, 0, 0));
                for y in 0..640u16 {
                    for x in 0..480u16 {
                        let i = usize::from(y) * 480 + usize::from(x);
                        if !mid.contains_point(x, y) {
                            if a[i] != b[i] {
                                out_n += 1;
                                out_box = out_box.union(&Rect::new(x, y, 1, 1));
                            }
                            continue;
                        }
                        // (the look's reference: the CPU's 32-bit pixels)
                        let d = [0, 8, 16]
                            .iter()
                            .map(|s| ((a[i] >> s) & 0xFF).abs_diff((cpu[i] >> s) & 0xFF))
                            .max()
                            .unwrap_or(0);
                        if d > 8 {
                            // (as the 3D path: only where a corner's curve
                            // is cut by a line, in a card's corner square)
                            let corner = panels.iter().any(|p| {
                                p.contains_point(x, y)
                                    && (x < p.x + 12 || x >= p.right() - 12)
                                    && (y < p.y + 12 || y >= p.bottom() - 12)
                            });
                            assert!(
                                corner,
                                "{dim:x} {n}: ({x}, {y}) {:06x} vs {:06x}",
                                a[i], b[i]
                            );
                            bad += 1;
                            continue;
                        }
                        worst = worst.max(d);
                    }
                }
                std::println!(
                    "{dim:x} frame {n}: {worst} the most off in the rows, {bad} corner pixels; outside {out_n} in {out_box:?}"
                );
                assert_eq!(out_n, 0, "{dim:x} {n}: outside the rows");
                // (Over the page's black glass the three paths part at the
                // corners, each its own way: R829.)
                assert!(
                    dim != 0 || bad <= 7 * panels.len(),
                    "{dim:x} {n}: {bad} corner pixels"
                );
            }
            // Standing still: handed back.
            let mut f = faded_list(301, 32, 32, dim);
            f.cut_damage(Rect::new(0, 0, 480, 640));
            f.damage(Rect::new(0, 0, 480, 40));
            assert_eq!(r.frame_moving(&mut f), Step::Shown);
            assert_eq!(r.g.slide_stats().ended, 1);
            assert!(!r.video().0, "the layer is off");
            for k in 0..3 {
                let mut f = faded_list(301, 32, 32, dim);
                if k > 0 {
                    f.cut_damage(Rect::new(0, 0, 480, 640));
                    f.damage(Rect::new(0, 0, 480, 40));
                }
                // (frame() alone: the slide's switch is the service's)
                r.frame(&f);
                two.frame(&faded_list(301, 32, 32, dim));
                assert!(
                    r.mixed_all() == two.mixed_all(),
                    "{dim:x}: after, frame {k}"
                );
            }
        }
    }

    /// R524, slide-4 on the X51v (2026-12-17): with the switch on, the 3D
    /// compose neither warms rows nor composes, and gives its ring back at
    /// the next moving frame, so the slide's picture has the pool's room.
    #[test]
    fn the_switch_on_gives_the_composes_room_to_the_slide() {
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let mut r = rig_glass(&back, true);
        for k in 0..3 {
            let _ = r.frame_moving(&mut faded_list(10 * k, 32, 32, 0));
        }
        let ring = |r: &Rig| {
            r.g.three_d
                .as_deref()
                .is_some_and(|t| t.compose.ring.is_some())
        };
        assert!(ring(&r), "the compose built its ring");
        r.g.set_slide_lists(true);
        assert!(!r.g.rows_warm(&faded_list(30, 32, 32, 0)), "no rows warmed");
        assert_eq!(r.frame_moving(&mut faded_list(40, 32, 32, 0)), Step::Shown);
        assert!(!ring(&r), "its ring given back");
        assert_eq!(r.g.slide_stats().begun, 1, "slid");
        // Switched off again: handed back, the picture given back, and the
        // compose builds its ring once more.
        r.g.set_slide_lists(false);
        for k in 5..9 {
            // (its rows warmed in the idle passes, as the image does)
            let mut n = 0;
            while r.g.rows_warm(&faded_list(10 * k, 32, 32, 0)) && n < 64 {
                n += 1;
            }
            let _ = r.frame_moving(&mut faded_list(10 * k, 32, 32, 0));
        }
        assert_eq!(r.g.slide_stats().ended, 1, "handed back");
        assert!(!r.video().0, "the layer is off");
        assert!(ring(&r), "the compose's ring again");
    }

    /// R524, slide-5 on the X51v (2026-12-17): a slide refused its picture
    /// for room closes the client it opened, so frame after frame it is
    /// refused for room, never for want of a client.
    #[test]
    fn a_slide_refused_its_picture_leaves_no_client_open() {
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let mut r = rig_glass(&back, true);
        r.g.set_slide_lists(true);
        // (the pool left with less than the picture: twice the area's rows)
        let free = r.g.pool.free_bytes();
        let need = 2 * u32::from(AREA.h) * u32::from(AREA.w) * 4;
        assert!(free > need);
        let _ = r.g.pool.alloc(free - need / 2, 128).unwrap();
        for k in 0..40 {
            let _ = r.frame_moving(&mut faded_list(4 * k, 32, 32, 0));
            let st = r.g.slide_stats();
            assert_eq!(st.begun, 0, "{k}");
            assert_eq!(st.why, Some(crate::compose::Why::RoomRing), "{k}: {st:?}");
        }
    }

    /// [`faded_list`] in a taller window (another page's list), 80 rows
    /// more.
    fn tall_list(offset: i32) -> Frame {
        let win = Rect::new(0, 62, 480, 483);
        let mut f = Frame::new();
        f.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
        f.set_floor_picture(true);
        f.damage(Rect::new(0, 0, 480, 640));
        f.push(Cmd::Moving { r: win, offset });
        for k in 0..40 {
            let y = 62 + 66 * k - offset;
            if y + 58 <= 62 || !(0..545).contains(&y) {
                continue;
            }
            f.push(Cmd::Panel {
                r: Rect::new(16, y as u16, 448, 58),
                art: aero(),
                cut: 0,
                left: 0,
            });
        }
        f.push(Cmd::Clip { r: NO_CLIP });
        for up in [true, false] {
            let y = if up { win.y } else { win.bottom() - 32 };
            f.push(Cmd::Fade {
                r: Rect::new(win.x, y, win.w, 32),
                dim: 0,
                up,
            });
        }
        f
    }

    /// R524, slide-11 on the X51v (2026-12-17, today-0157): a live slide
    /// whose list changes for a taller one (another page) with no room for
    /// a taller picture hands the layer back with the picture it shows;
    /// that picture freed first and the new one refused, the slide stayed
    /// live with the layer showing freed memory for a closed client, and
    /// every list after it went by 2D alone (both the slide and the 3D
    /// compose refused for the layer).
    #[test]
    fn a_live_slide_whose_list_grows_past_the_room_hands_the_layer_back() {
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let mut r = rig_glass(&back, true);
        r.g.set_slide_lists(true);
        for k in 0..3 {
            assert_eq!(
                r.frame_moving(&mut faded_list(40 + 4 * k, 32, 32, 0)),
                Step::Shown
            );
        }
        assert!(r.video().0, "slid");
        // (room for the picture it holds again, not for a taller one)
        let free = r.g.pool.free_bytes();
        let _ = r.g.pool.alloc(free - 4096, 128).unwrap();
        for k in 0..6 {
            let _ = r.frame_moving(&mut tall_list(4 * k));
        }
        let st = r.g.slide_stats();
        assert_eq!(st.ended, 1, "handed back: {st:?}");
        assert!(!r.video().0, "the layer is off");
        assert_eq!(st.why, Some(crate::compose::Why::RoomRing), "{st:?}");
    }

    /// R524, slide-2 on the X51v (2026-12-16): a list slides only while it
    /// moves. Standing still (a picture changing in it, as the Music card's
    /// record), its slide lasts its first frame and a pause, then is handed
    /// back and never begun again while it stands; moved, it slides; a
    /// pause of a few frames keeps the slide; standing longer hands it back.
    #[test]
    fn a_list_slides_only_while_it_moves() {
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let mut r = rig_glass(&back, true);
        r.g.set_slide_lists(true);
        // (each frame changes the whole screen: the list's content too)
        for _ in 0..9 {
            assert_eq!(r.frame_moving(&mut faded_list(40, 32, 32, 0)), Step::Shown);
        }
        let st = r.g.slide_stats();
        assert_eq!(
            (st.begun, st.ended, st.frames),
            (1, 1, 5),
            "standing still: {st:?}"
        );
        assert!(!r.video().0, "the layer is off");
        let rows = r.g.slide_stats().rows;
        assert_eq!(r.frame_moving(&mut faded_list(52, 32, 32, 0)), Step::Shown);
        assert_eq!(r.g.slide_stats().begun, 2, "moved: slid");
        // (its rows kept from the slide before: only those it scrolled in
        // drawn, slide-10 on the X51v)
        let drawn = r.g.slide_stats().rows - rows;
        assert!(drawn <= 12 + 2, "{drawn} rows drawn again");
        for k in 0..4 {
            assert_eq!(r.frame_moving(&mut faded_list(52, 32, 32, 0)), Step::Shown);
            let st = r.g.slide_stats();
            assert_eq!((st.frames, st.ended), (7 + k, 1), "a pause, {k}: {st:?}");
        }
        assert_eq!(r.frame_moving(&mut faded_list(52, 32, 32, 0)), Step::Shown);
        let st = r.g.slide_stats();
        assert_eq!((st.frames, st.ended), (10, 2), "stood: handed back {st:?}");
        assert!(!r.video().0, "the layer is off");
    }

    /// R524, slide-1 on the X51v (2026-12-16): a slid frame's move waits
    /// for the blanking, and a caller (going by `busy`, the engine's work)
    /// may hand the next frame in meanwhile: it waits as busy, the slide
    /// goes on, and once the move lands the next frame slides on.
    #[test]
    fn a_frame_handed_in_before_the_slides_move_lands_waits_and_the_slide_goes_on() {
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let mut r = rig_glass(&back, true);
        r.g.set_slide_lists(true);
        assert_eq!(r.frame_moving(&mut faded_list(0, 0, 32, 0)), Step::Shown);
        // Early in the scan: the move waits for the blanking.
        r.clock.set(at_line(&r, 100));
        let mut f = faded_list(13, 13, 32, 0);
        let step = r.g.frame_moving(&mut f, &mut r.clock).unwrap();
        assert!(matches!(step, Step::Wait(_)), "{step:?}");
        assert!(r.g.commit_pending() && !r.g.busy());
        // The next frame, now: busy, the slide not ended.
        let mut f = faded_list(26, 26, 32, 0);
        assert_eq!(r.g.frame_moving(&mut f, &mut r.clock), Err(Error::Busy));
        let st = r.g.slide_stats();
        assert_eq!((st.begun, st.ended, st.frames), (1, 0, 2), "{st:?}");
        // In the blanking: the move lands, and the next frame slides on.
        r.clock
            .set(at_line(&r, 641) - 645 * LINE_NS as u32 / 1000 - 1);
        assert_eq!(r.g.poll(&mut r.clock), Step::Shown);
        assert!(!r.g.commit_pending());
        let mut f = faded_list(26, 26, 32, 0);
        let _ = r.g.frame_moving(&mut f, &mut r.clock).unwrap();
        let st = r.g.slide_stats();
        assert_eq!((st.begun, st.ended, st.frames), (1, 0, 3), "{st:?}");
        assert!(r.video().0, "the layer is on");
    }

    /// 2026-12-16: a list's cut edges faded into the page, growing from
    /// nothing as it scrolls, are the same picture by the 3D core, the 2D
    /// engine and the CPU; the page itself at the outer row, the list
    /// untouched at the inner; and a fade that goes leaves nothing behind
    /// it. Over the page's black glass too.
    #[test]
    fn a_list_s_faded_edges_are_one_picture_by_every_path() {
        let back = backdrop();
        for dim in [0u32, 0x5800_0000] {
            let faded = |offset: i32, over: u16, under: u16| {
                let mut f = glass_list(offset, 58, 66).0;
                if dim != 0 {
                    f = Frame::new();
                    f.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
                    f.set_floor_picture(true);
                    f.damage(Rect::new(0, 0, 480, 640));
                    f.push(Cmd::Fill {
                        r: Rect::new(0, 60, 480, 580),
                        color: dim,
                    });
                    for c in glass_list(offset, 58, 66).0.cmds() {
                        if !matches!(c, Cmd::Text { .. }) {
                            f.push(*c);
                        }
                    }
                }
                assert_eq!(f.dim_behind(WIN), dim);
                for (h, up) in [(over, true), (under, false)] {
                    if h > 0 {
                        let y = if up { WIN.y } else { WIN.bottom() - h };
                        let r = Rect::new(WIN.x, y, WIN.w, h);
                        f.push(Cmd::Fade { r, dim, up });
                    }
                }
                f
            };
            let mut r = rig_glass(&back, true);
            let mut two = rig_glass(&back, true);
            for (n, (offset, over, under)) in [
                (0, 0, 32),
                (5, 5, 32),
                (90, 32, 32),
                (91, 32, 7),
                (92, 32, 0),
                (0, 0, 32),
            ]
            .into_iter()
            .enumerate()
            {
                let mut f = faded(offset, over, under);
                assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {n}");
                let st = r.g.compose_stats().unwrap();
                assert_eq!((st.frames, st.skipped), (n as u32 + 1, 0), "{n}: {st:?}");
                two.frame(&faded(offset, over, under));
                let cpu = reference(&faded(offset, over, under), &back);
                let (mut worst, mut edge) = ([0u32; 2], [0u32; 2]);
                for y in usize::from(WIN.y)..usize::from(WIN.bottom()) {
                    let d_top = (y - usize::from(WIN.y)) as u16;
                    let d_foot = (usize::from(WIN.bottom()) - 1 - y) as u16;
                    if d_top >= over && d_foot >= under {
                        continue;
                    }
                    for x in 30..450usize {
                        let a = r.on_screen(x as u32, y as u32);
                        let b = two.on_screen(x as u32, y as u32);
                        for (k, (p, q)) in [(a, b), (b, cpu[y * 480 + x])].into_iter().enumerate() {
                            for s in [0, 8, 16] {
                                let d = ((p >> s) & 0xFF).abs_diff((q >> s) & 0xFF);
                                worst[k] = worst[k].max(d);
                            }
                        }
                        // the outermost whole row: the page's own pixel
                        if (over == 32 && d_top == 0) || (under == 32 && d_foot == 0) {
                            let page = m2::widen(back[y * 480 + x]);
                            let keep = 255 - (dim >> 24);
                            for (k, p) in [a, b].into_iter().enumerate() {
                                for s in [0, 8, 16] {
                                    let want = ((page >> s) & 0xFF) * keep / 255;
                                    edge[k] = edge[k].max(((p >> s) & 0xFF).abs_diff(want));
                                }
                            }
                        }
                    }
                }
                std::println!("dim {dim:08x} frame {n}: 3D-2D, 2D-CPU {worst:?}; edge {edge:?}");
                assert!(
                    worst.iter().all(|&w| w <= 20),
                    "dim {dim:08x} frame {n}: {worst:?}"
                );
                assert!(
                    edge.iter().all(|&w| w <= 14),
                    "dim {dim:08x} frame {n}: {edge:?}"
                );
                for _ in 0..AREA.h / 16 / compose::CHECK_TILE_ROWS + 1 {
                    let c = r.g.check_compose(&f).expect("checked");
                    assert_eq!(c.wrong, 0, "frame {n}: {c:?}");
                }
            }
        }
    }

    /// Settings' Wallpaper page (run os-0012: 72 of its frames drawn by the
    /// CPU, `Floor`): a list of Aero panels with no floor, the wallpaper
    /// itself behind it and its frost under the glass, composed by the 3D
    /// core as the 2D paths draw it, but a few pixels a corner.
    #[test]
    fn a_list_over_the_wallpaper_itself_is_composed_as_the_2d_paths() {
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let rig_wall = || {
            let mut r = rig();
            r.g.two_d().dither = true;
            for (y, row) in back.as_chunks::<480>().0.iter().enumerate() {
                let wide: std::vec::Vec<u32> = row.iter().map(|&p| m2::widen(p)).collect();
                r.g.two_d().wallpaper_row(y as u16, &wide);
                let mut l = *row;
                rp_draw::frost::light(y, &mut l, rp_draw::frost::Streaks::DARK);
                r.g.two_d().frost_row(y as u16, &l);
            }
            r.g.two_d().wallpaper_changed();
            let words =
                std::boxed::Box::leak(std::vec![0x5A5A_5A5Au32; compose::WORDS].into_boxed_slice());
            assert!(r.g.lend_rows(words));
            r
        };
        let wall_list = |offset| {
            let (mut f, panels) = glass_list(offset, 58, 66);
            f.set_floor(None);
            f.set_floor_picture(false);
            (f, panels)
        };
        let mut r = rig_wall();
        let mut two = rig_wall();
        for (n, offset) in [0, 13, 61, -9].into_iter().enumerate() {
            let (mut f, panels) = wall_list(offset);
            assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {n}");
            let st = r.g.compose_stats().unwrap();
            assert_eq!(
                (st.frames, st.skipped),
                (n as u32 + 1, 0),
                "frame {n}: {st:?}"
            );
            two.frame(&wall_list(offset).0);
            let mut off = 0;
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    if near565(a, b) {
                        continue;
                    }
                    let (px, py) = (x as u16, y as u16);
                    let corner = panels.iter().any(|p| {
                        p.contains_point(px, py)
                            && (px < p.x + 12 || px >= p.right() - 12)
                            && (py < p.y + 12 || py >= p.bottom() - 12)
                    });
                    assert!(corner, "frame {n} ({x}, {y}): 3D {a:06x} vs 2D {b:06x}");
                    off += 1;
                }
            }
            assert_eq!(off, 0, "frame {n}: pixels off");
            for _ in 0..AREA.h / 16 / compose::CHECK_TILE_ROWS + 1 {
                let c = r.g.check_compose(&f).expect("checked");
                assert_eq!(c.wrong, 0, "frame {n}: {c:?}");
            }
        }
    }

    /// R1172 (emu-game --swap on kit 21, 2026-12-26: 68 pixels round
    /// Today's panes, the 3D core's before a game and the 2D engine's
    /// after it): all 32 real corners of the shell's Aero panels, both
    /// looks', at rest and pressed, are the same moving and at rest, over a
    /// black wallpaper blurred white and a white one blurred black; and
    /// where a corner is clear neither path lets the blur show.
    #[test]
    fn every_real_corner_is_the_same_moving_and_at_rest() {
        let rig_wall = |wall: u32, blur: u16| {
            let mut r = rig();
            r.g.two_d().dither = true;
            for y in 0..640 {
                r.g.two_d().wallpaper_row(y, &[wall; 480]);
                r.g.two_d().frost_row(y, &[blur; 480]);
            }
            r.g.two_d().wallpaper_changed();
            let words =
                std::boxed::Box::leak(std::vec![0x5A5A_5A5Au32; compose::WORDS].into_boxed_slice());
            assert!(r.g.lend_rows(words));
            r
        };
        let panes: Vec<_> = (0..8)
            .map(|i| {
                let r = Rect::new(16, 110 + 48 * i, 448, 40);
                (r, rp_shell::glass::source(usize::from(i)))
            })
            .collect();
        let frame = || {
            let mut f = Frame::new();
            f.damage(Rect::new(0, 0, 480, 640));
            f.push(Cmd::Moving { r: WIN, offset: 0 });
            for &(r, art) in &panes {
                f.push(Cmd::Panel {
                    r,
                    art,
                    cut: 0,
                    left: 0,
                });
            }
            f.push(Cmd::Clip { r: NO_CLIP });
            f
        };
        for (wall, blur) in [(0xFF00_0000, 0xFFFF), (0xFFFF_FFFF, 0)] {
            let (mut moving, mut still) = (rig_wall(wall, blur), rig_wall(wall, blur));
            assert_eq!(moving.frame_moving(&mut frame()), Step::Shown);
            still.frame(&frame());
            let (mut off, mut shows) = (Vec::new(), Vec::new());
            for (i, &(r, art)) in panes.iter().enumerate() {
                assert!(art.frost && art.radius == 12, "panel {i}");
                for (c, img) in art.corners.iter().enumerate() {
                    let x0 = if c % 2 == 0 { r.x } else { r.right() - 12 };
                    let y0 = if c < 2 { r.y } else { r.bottom() - 12 };
                    for (k, p) in img.px.iter().enumerate() {
                        let (x, y) = (u32::from(x0) + k as u32 % 12, u32::from(y0) + k as u32 / 12);
                        let (a, b) = (moving.on_screen(x, y), still.on_screen(x, y));
                        if !near565(a, b) {
                            off.push((i, c, k % 12, k / 12, a, b));
                        }
                        if p >> 24 == 0 && [a, b].iter().any(|&v| !near565(v, wall & 0xFF_FFFF)) {
                            shows.push((i, c, k % 12, k / 12, a, b));
                        }
                    }
                }
            }
            assert!(
                off.is_empty() && shows.is_empty(),
                "wallpaper {wall:08X}: {} pixels of 32 corners differ, {} show the blur outside the curve; the first (panel, corner, x, y, moving, still) {:x?} {:x?}",
                off.len(),
                shows.len(),
                off.first(),
                shows.first()
            );
        }
    }

    /// R963 (emu-game, since 15175c58): the Classic music card's Play key,
    /// a 64-px key (the shell's light key art: rows, no frost) on a glass
    /// panel over the wallpaper, as the 3D core composes it and the 2D
    /// path draws it: within one RGB565 step but its corners.
    #[test]
    fn a_key_on_a_glass_panel_is_composed_as_the_2d_paths() {
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let rig_wall = || {
            let mut r = rig();
            r.g.two_d().dither = true;
            for (y, row) in back.as_chunks::<480>().0.iter().enumerate() {
                let wide: std::vec::Vec<u32> = row.iter().map(|&p| m2::widen(p)).collect();
                r.g.two_d().wallpaper_row(y as u16, &wide);
                let mut l = *row;
                rp_draw::frost::light(y, &mut l, rp_draw::frost::Streaks::DARK);
                r.g.two_d().frost_row(y as u16, &l);
            }
            r.g.two_d().wallpaper_changed();
            let words =
                std::boxed::Box::leak(std::vec![0x5A5A_5A5Au32; compose::WORDS].into_boxed_slice());
            assert!(r.g.lend_rows(words));
            r
        };
        static ROWS: [u32; 64] = [
            0xF0D0D4D8, 0xF0D0D0D8, 0xF0D0D0D8, 0xF0D0D0D8, 0xF0C8D0D8, 0xF0C8D0D8, 0xF0C8D0D8,
            0xF0C8CCD0, 0xF0C8CCD0, 0xF0C8CCD0, 0xF0C8CCD0, 0xF0C8CCD0, 0xF0C8C8D0, 0xF0C8C8D0,
            0xF0C8C8D0, 0xF0C0C8D0, 0xF0C0C8D0, 0xF0C0C8D0, 0xF0C0C4D0, 0xF0C0C4D0, 0xF0C0C4C8,
            0xF0C0C4C8, 0xF0C0C4C8, 0xF0C0C0C8, 0xF0C0C0C8, 0xF0B8C0C8, 0xF0B8C0C8, 0xF0B8C0C8,
            0xF0B8BCC8, 0xF0B8BCC8, 0xF0B8BCC8, 0xF0A8ACB8, 0xF0A8ACB8, 0xF0A8ACB8, 0xF0A8ACB8,
            0xF0A0ACB8, 0xF0A0A8B8, 0xF0A0A8B8, 0xF0A0A8B8, 0xF0A0A8B0, 0xF0A0A8B0, 0xF0A0A8B0,
            0xF0A0A8B0, 0xF0A0A4B0, 0xF0A0A4B0, 0xF0A0A4B0, 0xF0A0A4B0, 0xF0A0A4B0, 0xF098A4B0,
            0xF098A4B0, 0xF098A0B0, 0xF098A0B0, 0xF098A0B0, 0xF098A0B0, 0xF098A0B0, 0xF098A0A8,
            0xF098A0A8, 0xF0989CA8, 0xF0989CA8, 0xF0989CA8, 0xF0909CA8, 0xF0909CA8, 0xF0909CA8,
            0xF09098A8,
        ];
        let glass = aero();
        let key: &'static rp_draw::PanelArt =
            std::boxed::Box::leak(std::boxed::Box::new(rp_draw::PanelArt {
                rows: &ROWS,
                top: [0xF0EE_F0F6, 0xF0A8_ACB6],
                bottom: [0xF070_747E, 0xF0C4_C8D2],
                side: 0xF092_96A0,
                frost: false,
                // the user's glass on it (a key: half the shade's share)
                xf: rp_draw::Xf {
                    level: 100,
                    share: 40,
                    toward: 0xFFE0_9060,
                },
                ..*glass
            }));
        let list = || {
            let (mut f, mut panels) = glass_list(0, 128, 140);
            f.set_floor(None);
            f.set_floor_picture(false);
            let k = Rect::new(344, 134, 64, 64);
            f.push(Cmd::Panel {
                r: k,
                art: key,
                cut: 0,
                left: 0,
            });
            panels.push(k);
            (f, panels)
        };
        let mut r = rig_wall();
        let mut two = rig_wall();
        let (mut f, panels) = list();
        assert_eq!(r.frame_moving(&mut f), Step::Shown);
        two.frame(&list().0);
        let mut off = std::vec::Vec::new();
        for y in 134..198 {
            for x in 344..408 {
                let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                if near565(a, b) {
                    continue;
                }
                let (px, py) = (x as u16, y as u16);
                let corner = panels.iter().any(|p| {
                    p.contains_point(px, py)
                        && (px < p.x + 12 || px >= p.right() - 12)
                        && (py < p.y + 12 || py >= p.bottom() - 12)
                });
                if !corner {
                    off.push((x, y, a, b));
                }
            }
        }
        assert!(
            off.is_empty(),
            "{} off, first {:x?}",
            off.len(),
            off.first()
        );
    }

    /// R963: a key in a sliding list, drawn cut at the window's top, then
    /// slid whole into view: the 3D core's list draws it as a fresh frame
    /// at that place does (its rows kept from the cut frame would not).
    #[test]
    fn a_key_slid_into_view_is_drawn_whole() {
        static ROWS: [u32; 64] = {
            let mut r = [0u32; 64];
            let mut i = 0;
            while i < 64 {
                let c = 0xF0 - 2 * i as u32;
                r[i] = 0xF000_0000 | c << 16 | c << 8 | 0xF0;
                i += 1;
            }
            r
        };
        let glass = aero();
        let key: &'static rp_draw::PanelArt =
            std::boxed::Box::leak(std::boxed::Box::new(rp_draw::PanelArt {
                rows: &ROWS,
                frost: false,
                ..*glass
            }));
        // the card at content 40, the key 6 rows into it
        let frame = |offset: i32| {
            let mut f = Frame::new();
            f.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
            f.set_floor_picture(true);
            f.damage(Rect::new(0, 0, 480, 640));
            f.push(Cmd::Moving { r: WIN, offset });
            for (x, cy, w, h, art) in [(12, 40, 456, 76, glass), (346, 46, 64, 64, key)] {
                let y = i32::from(WIN.y) + cy - offset;
                let cut = (i32::from(WIN.y) - y).max(0);
                if cut >= h {
                    continue;
                }
                f.push(Cmd::Panel {
                    r: Rect::new(x, (y + cut) as u16, w, (h - cut) as u16),
                    art,
                    cut: cut as u16,
                    left: 0,
                });
            }
            f.push(Cmd::Clip { r: NO_CLIP });
            f
        };
        let mut slid = rig();
        for offset in [70, 58, 50, 20, 0] {
            assert_eq!(
                slid.frame_moving(&mut frame(offset)),
                Step::Shown,
                "{offset}"
            );
        }
        let mut fresh = rig();
        assert_eq!(fresh.frame_moving(&mut frame(0)), Step::Shown);
        let mut off = 0;
        let mut first = None;
        for y in 142..206u32 {
            for x in 346..410u32 {
                let (a, b) = (slid.on_screen(x, y), fresh.on_screen(x, y));
                if !near565(a, b) {
                    off += 1;
                    first.get_or_insert((x, y, a, b));
                }
            }
        }
        assert_eq!(off, 0, "first {first:x?}");
    }

    /// R963: Classic's music card as emu-game draws it (the shell's own
    /// light card and light key, no transform, over the wallpaper and its
    /// frost): the 3D core's list and the 2D path within one RGB565 step
    /// but at the corners.
    #[test]
    fn classic_music_cards_key_is_composed_as_the_2d_path() {
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let rig_wall = || {
            let mut r = rig();
            r.g.two_d().dither = true;
            for (y, row) in back.as_chunks::<480>().0.iter().enumerate() {
                let wide: std::vec::Vec<u32> = row.iter().map(|&p| m2::widen(p)).collect();
                r.g.two_d().wallpaper_row(y as u16, &wide);
                let mut l = *row;
                rp_draw::frost::light(y, &mut l, rp_draw::frost::Streaks::LIGHT);
                r.g.two_d().frost_row(y as u16, &l);
            }
            r.g.two_d().wallpaper_changed();
            let words =
                std::boxed::Box::leak(std::vec![0x5A5A_5A5Au32; compose::WORDS].into_boxed_slice());
            assert!(r.g.lend_rows(words));
            r
        };
        let card = Rect::new(12, 254, 456, 76);
        let key = Rect::new(346, 260, 64, 64);
        let frame = || {
            let mut f = Frame::new();
            f.damage(Rect::new(0, 0, 480, 640));
            f.push(Cmd::Moving { r: WIN, offset: 0 });
            // the approved art: the run's had no transform (level 50, share 0)
            let g = rp_shell::glass::Glass::over(None, [50, 50], 50, rp_shell::NO_SHADES);
            for (r, art) in [
                (card, g.art(rp_shell::glass::Which::Panel, true)),
                (key, g.art(rp_shell::glass::Which::Key, true)),
            ] {
                f.push(Cmd::Panel {
                    r,
                    art,
                    cut: 0,
                    left: 0,
                });
            }
            f.push(Cmd::Clip { r: NO_CLIP });
            f
        };
        let mut three = rig_wall();
        let mut two = rig_wall();
        assert_eq!(three.frame_moving(&mut frame()), Step::Shown);
        two.frame(&frame());
        let mut off = std::vec::Vec::new();
        for y in u32::from(card.y)..u32::from(card.bottom()) {
            for x in u32::from(card.x)..u32::from(card.right()) {
                let (a, b) = (three.on_screen(x, y), two.on_screen(x, y));
                if near565(a, b) {
                    continue;
                }
                let (px, py) = (x as u16, y as u16);
                let corner = [card, key].iter().any(|p| {
                    p.contains_point(px, py)
                        && (px < p.x + 12 || px >= p.right() - 12)
                        && (py < p.y + 12 || py >= p.bottom() - 12)
                });
                if !corner {
                    off.push((x, y, a, b));
                }
            }
        }
        let in_key = off
            .iter()
            .filter(|o| key.contains_point(o.0 as u16, o.1 as u16))
            .count();
        let mut at = |x: u32, y: u32| (three.on_screen(x, y), two.on_screen(x, y));
        let samples = [at(378, 278), at(378, 310), at(100, 290)];
        assert!(
            off.is_empty(),
            "{} off ({in_key} in the key), first {:?}; key middle (3D, 2D) {:06x?} {:06x?}, card body {:06x?}",
            off.len(),
            off.first(),
            samples[0],
            samples[1],
            samples[2]
        );
    }

    /// R963: a key cut at the top (slid up past a clip: `cut` rows gone)
    /// draws its lower rows as the whole key does, on both paths: the list
    /// comparison keys a panel by its whole place, not the cut (R813), so a
    /// cut key that drew other rows is never drawn again.
    #[test]
    fn a_cut_key_draws_the_whole_keys_rows() {
        static ROWS: [u32; 64] = {
            let mut r = [0u32; 64];
            let mut i = 0;
            while i < 64 {
                let c = 0xF0 - 2 * i as u32;
                r[i] = 0xF000_0000 | c << 16 | c << 8 | 0xF0;
                i += 1;
            }
            r
        };
        let glass = aero();
        let key: &'static rp_draw::PanelArt =
            std::boxed::Box::leak(std::boxed::Box::new(rp_draw::PanelArt {
                rows: &ROWS,
                frost: false,
                ..*glass
            }));
        let frame = |cut: u16| {
            let (mut f, _) = glass_list(0, 128, 140);
            f.set_floor(None);
            f.set_floor_picture(false);
            f.push(Cmd::Panel {
                r: Rect::new(344, 134 + cut, 64, 64 - cut),
                art: key,
                cut,
                left: 0,
            });
            f
        };
        for cut in [6u16, 20] {
            let (mut whole3, mut cut3) = (rig(), rig());
            let (mut whole2, mut cut2) = (rig(), rig());
            assert_eq!(whole3.frame_moving(&mut frame(0)), Step::Shown);
            assert_eq!(cut3.frame_moving(&mut frame(cut)), Step::Shown);
            whole2.frame(&frame(0));
            cut2.frame(&frame(cut));
            let mut off = [0usize; 2];
            let mut first = [None; 2];
            for y in 134 + u32::from(cut) + 12..198 - 12 {
                for x in 344 + 12..408 - 12 {
                    for (k, (a, b)) in [
                        (whole3.on_screen(x, y), cut3.on_screen(x, y)),
                        (whole2.on_screen(x, y), cut2.on_screen(x, y)),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if !near565(a, b) {
                            off[k] += 1;
                            first[k].get_or_insert((x, y, a, b));
                        }
                    }
                }
            }
            assert_eq!(off, [0, 0], "cut {cut}: (3D, 2D) off, first {first:x?}");
        }
    }

    /// [`rig_moving`], the backdrop's copy lit by the glass streaks under
    /// it (`lit`), read by Aero glass: the frost whole.
    fn rig_glass(back: &[u16], lit: bool) -> Rig {
        let mut r = rig();
        r.g.two_d().dither = true;
        let at = r.g.pool.alloc(480 * 640 * 4, 128).unwrap() as usize;
        {
            let mut m = r.mem.borrow_mut();
            for (y, row) in back.as_chunks::<480>().0.iter().enumerate() {
                let mut l = *row;
                rp_draw::frost::light(y, &mut l, rp_draw::frost::Streaks::DARK);
                for (k, row) in [row, &l].into_iter().enumerate() {
                    for (x, p) in row.iter().enumerate() {
                        let i = at + k * 480 * 640 * 2 + 2 * (y * 480 + x);
                        m[i..i + 2].copy_from_slice(&p.to_le_bytes());
                    }
                }
            }
        }
        for y in 0..640 {
            r.g.two_d().frost_row(y, &[0x07E0; 480]);
        }
        r.g.two_d().set_floor_picture(Some(at));
        r.g.two_d().set_floor_frost(lit);
        let words =
            std::boxed::Box::leak(std::vec![0x5A5A_5A5Au32; compose::WORDS].into_boxed_slice());
        assert!(r.g.lend_rows(words));
        r
    }

    #[test]
    fn a_moving_lists_aero_glass_has_the_streaks_as_the_2d_paths() {
        // R536 (2026-12-05; `emu-apps` 2026-12-05: Calendar's list of
        // calendars composed with no streaks in its two panels, 40,785
        // pixels off the 2D path's). A dim backdrop, so the streaks' light
        // is far from it.
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let mut r = rig_glass(&back, true);
        let mut two = rig_glass(&back, true);
        let mut plain = rig_glass(&back, false);
        // Five frames of the narrow layout, then two of fourteen panels
        // (R592: App background's style cards, the wide layout).
        let lists = [
            (0, 58, 66),
            (13, 58, 66),
            (61, 58, 66),
            (-9, 58, 66),
            (300, 58, 66),
            (0, 28, 30),
            (17, 28, 30),
        ];
        for (n, (offset, ph, pitch)) in lists.into_iter().enumerate() {
            let (mut f, panels) = glass_list(offset, ph, pitch);
            assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {n}");
            let st = r.g.compose_stats().unwrap();
            assert_eq!(
                (st.frames, st.skipped),
                (n as u32 + 1, 0),
                "frame {n}: {st:?}"
            );
            if ph == 28 {
                assert!(3 * panels.len() > 30, "frame {n}: the wide layout's");
            }
            two.frame(&glass_list(offset, ph, pitch).0);
            plain.frame(&glass_list(offset, ph, pitch).0);
            let (mut off, mut streaks) = (0, 0);
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    let inside = AREA.contains_point(x as u16, y as u16);
                    if !inside {
                        assert_eq!(a, b, "frame {n} ({x}, {y})");
                        continue;
                    }
                    streaks += u32::from(!near(b, plain.on_screen(x, y), 24));
                    if near565(a, b) {
                        continue;
                    }
                    // Off only where a corner's curve is cut by a line: in
                    // a panel's corner square, at its soft edge.
                    let (px, py) = (x as u16, y as u16);
                    let corner = panels.iter().any(|p| {
                        p.contains_point(px, py)
                            && (px < p.x + 12 || px >= p.right() - 12)
                            && (py < p.y + 12 || py >= p.bottom() - 12)
                    });
                    assert!(corner, "frame {n} ({x}, {y}): 3D {a:06x} vs 2D {b:06x}");
                    off += 1;
                }
            }
            // The 2D path's glass has the streaks (the test sees them),
            // and the composed one is its pixels, corners and all (R1172).
            assert!(streaks > 20_000, "frame {n}: no streaks to see ({streaks})");
            assert_eq!(off, 0, "frame {n}: pixels off at the corners");
            std::println!("frame {n}: {off} corner pixels off, {streaks} lit");
            // The device's check reads the lit backdrop under the glass.
            for _ in 0..AREA.h / 16 / compose::CHECK_TILE_ROWS + 1 {
                let c = r.g.check_compose(&f).expect("checked");
                assert_eq!(c.wrong, 0, "frame {n}: {c:?}");
            }
        }
        // More panels than the wide layout's slots hold: the 2D path, the
        // streaks in it.
        let (mut f, panels) = glass_list(0, 26, 26);
        assert!(3 * panels.len() > compose::LITS);
        assert_eq!(r.frame_moving(&mut f), Step::Shown);
        let st = r.g.compose_stats().unwrap();
        assert_eq!((st.skipped, st.why), (1, Some(compose::Why::Glass)));
        two.frame(&glass_list(0, 26, 26).0);
        for y in 0..640 {
            for x in 0..480 {
                assert_eq!(r.on_screen(x, y), two.on_screen(x, y), "({x}, {y})");
            }
        }
    }

    #[test]
    fn a_see_through_fill_on_a_lists_aero_glass_has_the_streaks_under_it() {
        // R538 (`emu-apps`, 2026-12-05: the pages' Applications, letter
        // tiles on its glass see-through in the light look). A see-through
        // fill starts from the backdrop (ADR-0023 rule 3): the 2D path
        // took the plain one, the compose had the lit piece under it:
        // 4,600-5,753 pixels of 307,200 past a step where the streaks
        // fall. Wholly on the glass both read the lit copy now
        // (`rp_draw::on_glass`); across the glass's side, or a panel that
        // isn't Aero on it, the list is the 2D path's, its very pixels.
        let back: Vec<u16> = backdrop().iter().map(|p| (p >> 2) & 0x39E7).collect();
        let art = aero();
        let plain: &'static rp_draw::PanelArt =
            std::boxed::Box::leak(std::boxed::Box::new(rp_draw::PanelArt {
                frost: false,
                xf: rp_draw::Xf::NONE,
                ..*art
            }));
        let list = |over: &dyn Fn(&mut Frame, Rect)| {
            let mut g = Frame::new();
            g.set_floor(Some((Rect::new(0, 0, 480, 640), 0xFF10_2030, 0xFF30_2010)));
            g.set_floor_picture(true);
            g.damage(Rect::new(0, 0, 480, 640));
            g.push(Cmd::Moving { r: WIN, offset: 0 });
            for p in glass_list(0, 108, 144).1 {
                g.push(Cmd::Panel {
                    r: p,
                    art,
                    cut: 0,
                    left: 0,
                });
                for k in 0..4u16 {
                    over(&mut g, Rect::new(p.x + 36 + k * 112, p.y + 18, 40, 40));
                }
            }
            g.push(Cmd::Clip { r: NO_CLIP });
            g
        };
        type Over<'a> = &'a dyn Fn(&mut Frame, Rect);
        let fill = |color: u32| move |g: &mut Frame, r: Rect| g.push(Cmd::Fill { r, color });
        // 40 to the left: the first of a panel's four is across its side.
        let across = |g: &mut Frame, r: Rect| {
            g.push(Cmd::Fill {
                r: Rect::new(r.x - 40, r.y, r.w, r.h),
                color: 0x3050_5866,
            });
        };
        let key = rp_shell::glass::Glass::over(None, [50, 50], 50, rp_shell::NO_SHADES)
            .art(rp_shell::glass::Which::Key, true);
        assert!(key.frost);
        let cases: [(Over, bool); 10] = [
            (&fill(0xFF50_5866), true),
            (&fill(0x3050_5866), true),
            (&fill(0xC050_5866), true),
            (&fill(0x18FF_FFFF), true),
            (&across, false),
            (
                &|g, r| {
                    g.push(Cmd::HGradient {
                        r,
                        left: 0x2050_5866,
                        right: 0x8050_5866,
                    });
                },
                true,
            ),
            (
                &|g, r| {
                    g.push(Cmd::HGradient {
                        r,
                        left: 0xFF50_5866,
                        right: 0x8050_5866,
                    });
                },
                true,
            ),
            // A gel wholly on the glass reads the lit glass in both paths
            // (R702: Wireless's buttons on its cards).
            (
                &|g, r| {
                    g.push(Cmd::Panel {
                        r,
                        art: plain,
                        cut: 0,
                        left: 0,
                    })
                },
                true,
            ),
            // The shell's own key, the pane's glass itself (R722): glass on
            // glass, the pane shows through it moving as at rest.
            (
                &|g, r| {
                    g.push(Cmd::Panel {
                        r,
                        art: key,
                        cut: 0,
                        left: 0,
                    })
                },
                true,
            ),
            // Across the glass's side: the plain backdrop, by the 2D path.
            (
                &|g, r| {
                    g.push(Cmd::Panel {
                        r: Rect::new(r.x - 40, r.y, r.w, r.h),
                        art: plain,
                        cut: 0,
                        left: 0,
                    })
                },
                false,
            ),
        ];
        for (n, (over, composed)) in cases.into_iter().enumerate() {
            let mut r = rig_glass(&back, true);
            let mut two = rig_glass(&back, true);
            let mut f = list(over);
            let mut out = [compose::Piece::default(); compose::LITS];
            assert_eq!(
                compose::lit_pieces(&f, AREA, &mut out).is_ok(),
                composed,
                "case {n}"
            );
            if composed {
                // what lies on a pane has the pane's lit pieces under it
                let panes = glass_list(0, 108, 144).1.len();
                let n_lit = compose::lit_pieces(&f, AREA, &mut out).unwrap();
                assert!(n_lit <= 3 * panes, "case {n}: {n_lit} pieces");
            }
            assert_eq!(r.frame_moving(&mut f), Step::Shown, "case {n}");
            let st = r.g.compose_stats().unwrap();
            let why = (!composed).then_some(compose::Why::Glass);
            assert_eq!((st.frames, st.why), (u32::from(composed), why), "case {n}");
            two.frame(&list(over));
            // The device's check reads the lit copy under them too.
            for _ in 0..AREA.h / 16 / compose::CHECK_TILE_ROWS + 1 {
                if composed {
                    let c = r.g.check_compose(&f).expect("checked");
                    assert_eq!(c.wrong, 0, "case {n}: {c:?}");
                }
            }
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    // (Composed: a step under the glass, the corners' cuts.)
                    let corner = !(28..452).contains(&x) && composed;
                    assert!(
                        a == b || composed && (near565(a, b) || corner),
                        "case {n} ({x}, {y}): {a:06x} vs {b:06x}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_lit_piece_is_its_panels_shape_cut_to_the_area() {
        let art = aero();
        let mut f = Frame::new();
        f.push(Cmd::Panel {
            r: Rect::new(16, 300, 448, 58),
            art,
            cut: 0,
            left: 0,
        });
        f.push(Cmd::Moving { r: WIN, offset: 0 });
        // Above the area's first row by 20, and one whole.
        f.push(Cmd::Panel {
            r: Rect::new(16, 84, 448, 58),
            art,
            cut: 0,
            left: 0,
        });
        f.push(Cmd::Panel {
            r: Rect::new(16, 200, 448, 58),
            art,
            cut: 0,
            left: 0,
        });
        f.push(Cmd::Clip { r: NO_CLIP });
        f.push(Cmd::Panel {
            r: Rect::new(16, 400, 448, 58),
            art,
            cut: 0,
            left: 0,
        });
        let mut out = [compose::Piece::default(); compose::LITS];
        // Only the list's panels: the cut one's body and bottom, the whole
        // one's three.
        assert_eq!(compose::lit_pieces(&f, AREA, &mut out), Ok(5));
        let lit = |x, y| out[..5].iter().filter(|p| p.covers(x, y)).count();
        assert_eq!(rp_draw::corner_line(12), 7);
        // The body: the panel's whole width, no pixel twice.
        assert_eq!(
            (lit(16, 104), lit(463, 104), lit(15, 104), lit(464, 104)),
            (1, 1, 0, 0)
        );
        assert_eq!((lit(16, 103), lit(240, 142)), (0, 0));
        // A corner: row 0 from its 7th pixel, a pixel more a row.
        assert_eq!(
            (lit(21, 200), lit(22, 200), lit(457, 200), lit(458, 200)),
            (0, 1, 1, 0)
        );
        assert_eq!((lit(16, 205), lit(16, 206), lit(16, 207)), (0, 1, 1));
        assert_eq!(
            (lit(22, 257), lit(21, 257), lit(16, 251), lit(240, 258)),
            (1, 0, 1, 0)
        );
        // The 2D path's line, to the pixel.
        for j in 0..12u16 {
            let lead = i32::from(rp_draw::corner_from(12, j));
            let ours = (0..12)
                .position(|i| lit(16 + i, 200 + i32::from(j)) == 1)
                .unwrap_or(12) as i32;
            assert_eq!(lead, ours, "row {j}");
        }
        // A panel across the area's side: not composed.
        let mut g = Frame::new();
        g.push(Cmd::Moving { r: WIN, offset: 0 });
        g.push(Cmd::Panel {
            r: Rect::new(16, 200, 448, 58),
            art,
            cut: 0,
            left: 0,
        });
        let narrow = Rect::new(24, 104, 440, 400);
        assert_eq!(
            compose::lit_pieces(&g, narrow, &mut out),
            Err(compose::Why::Glass)
        );
    }

    /// The device's check reads an overlay's tiles right (run today-0016:
    /// its reference had left the overlay out, and named Contacts' strip
    /// letters as wrong tiles, the screen right). The strip here bold (each
    /// letter six times a pixel apart) so its tiles are well past the
    /// check's quarter-tile mark.
    #[test]
    fn the_device_check_lays_the_overlay_on_its_reference() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut f = list_with(13, None, false, Some(3));
        for k in 0..20u16 {
            for dx in 0..6 {
                f.text(446 + dx, 130 + 18 * k, &FONT, 0xFFF0_F0F0, b"B");
            }
        }
        assert!(!f.overflowed());
        assert_eq!(r.frame_moving(&mut f), Step::Shown);
        assert_eq!(r.g.compose_stats().unwrap().frames, 1);
        let bands = AREA.h / 16 / compose::CHECK_TILE_ROWS + 1;
        for _ in 0..bands {
            let c = r.g.check_compose(&f).expect("checked");
            assert_eq!(c.wrong, 0, "{c:?}");
        }
    }

    /// R420: a list with Contacts' letter strip over it composed by the 3D
    /// core, the strip its overlay: held to the reference and the 2D path
    /// as the list moves, its highlight moves, and the strip goes.
    #[test]
    fn a_list_with_a_strip_over_it_is_composed_with_the_strip_as_its_overlay() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut two = rig_moving(&back);
        let frames = [
            (0, Some(0)),
            (13, Some(0)),
            (13, Some(7)),
            (61, Some(7)),
            (-9, None),
            (20, Some(25)),
        ];
        for (n, (offset, hl)) in frames.into_iter().enumerate() {
            let mut f = list_with(offset, None, false, hl);
            let want = reference(&f, &back);
            assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {n}");
            let st = r.g.compose_stats().unwrap();
            assert_eq!(
                (st.frames, st.skipped),
                (n as u32 + 1, 0),
                "frame {n}: {st:?}"
            );
            let got = r.scene_32();
            // At 32 bits: the reference within 2, as the rows' own guard,
            // but where the overlay's text blends over the rows: two of the
            // core's blends stacked (each rounding once), within 4.
            let mut over2 = 0;
            for y in 0..400u32 {
                for x in 0..480u32 {
                    let g = got[(y * 480 + x) as usize];
                    let w = want[((y + 104) * 480 + x) as usize];
                    assert!(
                        near(g, w, 4),
                        "frame {n} ({x}, {}): {g:08x} vs {w:08x}",
                        y + 104
                    );
                    if !near(g, w, 2) {
                        assert!(x >= 440, "frame {n} ({x}, {}): off the strip", y + 104);
                        over2 += 1;
                    }
                }
            }
            assert!(over2 < 40, "frame {n}: {over2} pixels past 2");
            two.frame(&list_with(offset, None, false, hl));
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    let inside = AREA.contains_point(x as u16, y as u16);
                    assert!(
                        if inside { near565(a, b) } else { a == b },
                        "frame {n} ({x}, {y}): 3D {a:06x} vs 2D {b:06x}"
                    );
                }
            }
        }
        // The overlay's texture given back with the list's others.
        let c = r.g.three_d.as_deref().unwrap().compose.client.unwrap();
        assert!(r.g.used(c) >= 5 << 19);
        let mut f = fill(Rect::new(0, 0, 480, 640), GREY);
        r.frame_moving(&mut f);
        assert_eq!(r.g.used(c), 0);
    }

    /// R757 (kit os-0026: a toast over the Bluetooth page sent every frame
    /// of a search by the 2D path): a see-through plate and its words over
    /// the list's foot are its overlay, the plate over the window's floor as
    /// the 2D path sets it, so the list composes under it and the screen is
    /// the 2D path's as the list moves under the toast.
    #[test]
    fn a_toast_over_a_list_is_its_overlay_and_the_list_composes_under_it() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut two = rig_moving(&back);
        let toast = |f: &mut Frame| {
            f.push(Cmd::Fill {
                r: Rect::new(40, 440, 400, 40),
                color: 0xB020_3048,
            });
            f.text(60, 466, &FONT, 0xFFF0_F0F0, b"Bluetooth: looking");
        };
        for (n, offset) in [0, 13, 61, -9, 20].into_iter().enumerate() {
            let mut f = list_with(offset, None, false, None);
            toast(&mut f);
            assert!(!f.overflowed());
            assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {n}");
            let st = r.g.compose_stats().unwrap();
            assert_eq!(
                (st.frames, st.skipped),
                (n as u32 + 1, 0),
                "frame {n}: {st:?}"
            );
            let mut f2 = list_with(offset, None, false, None);
            toast(&mut f2);
            two.frame(&f2);
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    let inside = AREA.contains_point(x as u16, y as u16);
                    assert!(
                        if inside { near565(a, b) } else { a == b },
                        "frame {n} ({x}, {y}): 3D {a:06x} vs 2D {b:06x}"
                    );
                }
            }
        }
    }

    /// R487 (the pick B: what is laid on a pane is a tint of its glass): a
    /// pane with a tinted line on it, over the list's foot, is still the
    /// list's overlay, and its pixels are the 2D path's; a tint with no
    /// pane of its own under it is not (the overlay has nothing of the
    /// list to blend it with).
    #[test]
    fn a_tint_on_its_own_pane_over_a_list_is_its_overlay() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut two = rig_moving(&back);
        let key: &'static rp_draw::PanelArt =
            std::boxed::Box::leak(std::boxed::Box::new(rp_draw::PanelArt {
                frost: false,
                ..*aero()
            }));
        let pane = Rect::new(40, 436, 400, 48);
        let toast = |f: &mut Frame| {
            f.push(Cmd::Panel {
                r: pane,
                art: key,
                cut: 0,
                left: 0,
            });
            f.tint(Rect::new(60, 460, 360, 1), 0x4CFF_FFFF);
        };
        for (n, offset) in [0, 13, 61].into_iter().enumerate() {
            let mut f = list_with(offset, None, false, None);
            toast(&mut f);
            assert_eq!(r.frame_moving(&mut f), Step::Shown, "frame {n}");
            let st = r.g.compose_stats().unwrap();
            assert_eq!((st.frames, st.skipped), (n as u32 + 1, 0), "{st:?}");
            let mut f2 = list_with(offset, None, false, None);
            toast(&mut f2);
            two.frame(&f2);
            for y in 450..470 {
                for x in 56..424 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    assert!(near565(a, b), "frame {n} ({x}, {y}): {a:06x} {b:06x}");
                }
            }
        }
        let mut f = list_with(0, None, false, None);
        f.tint(Rect::new(60, 460, 360, 1), 0x4CFF_FFFF);
        assert_eq!(compose::eligible(&f), Err(compose::Why::Covered));
    }

    /// R821 (the X51v's today-0136: 143-204 ms as Start opened over an app):
    /// a menu over most of a list that stands still is the 2D engine's, the
    /// list composed again once it has gone; under a list that moves it is
    /// the overlay as before. The screen is the 2D path's throughout.
    #[test]
    fn a_menu_over_a_still_list_is_the_2d_engines() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let mut two = rig_moving(&back);
        let menu = |f: &mut Frame, lit: u16| {
            f.push(Cmd::Fill {
                r: Rect::new(0, 200, 400, 300),
                color: 0xE020_3048,
            });
            f.text(20, 240 + 30 * lit, &FONT, 0xFFF0_F0F0, b"Calendar");
        };
        let frames = [
            (0, None, true),
            (13, None, true),
            (13, Some(0), false),
            (13, Some(3), false),
            (13, None, true),
            (40, None, true),
            // (its first frame under one by 2D, then by the overlay)
            (61, Some(1), false),
            (80, Some(1), true),
            (80, None, true),
            // Another list's first frame, one over it already.
            (200, Some(2), false),
        ];
        let mut composed = 0;
        for (n, (offset, lit, by_3d)) in frames.into_iter().enumerate() {
            let frame = || {
                let mut f = list_with(offset, None, false, None);
                if let Some(k) = lit {
                    menu(&mut f, k);
                }
                f
            };
            assert_eq!(r.frame_moving(&mut frame()), Step::Shown, "frame {n}");
            let st = r.g.compose_stats().unwrap();
            composed += u32::from(by_3d);
            assert_eq!(st.frames, composed, "frame {n}: {st:?}");
            if !by_3d {
                assert_eq!(st.why, Some(compose::Why::Covered), "frame {n}");
            }
            two.frame(&frame());
            for y in 0..640 {
                for x in 0..480 {
                    let (a, b) = (r.on_screen(x, y), two.on_screen(x, y));
                    let inside = AREA.contains_point(x as u16, y as u16);
                    assert!(
                        if inside { near565(a, b) } else { a == b },
                        "frame {n} ({x}, {y}): 3D {a:06x} vs 2D {b:06x}"
                    );
                }
            }
        }
    }

    /// R559 (run os-0009; Contacts' list composed 46 frames and went by
    /// the 2D path 183 times, the last reason room): the compose gives its
    /// textures back each time a list rests, so the next drag asks again.
    /// A list refused for room composes again as soon as another client
    /// gives some back (the shell's pages lend theirs, as to the radar),
    /// and the pool's room is there to be logged.
    #[test]
    fn a_list_refused_for_room_composes_once_a_client_gives_some_back() {
        let back = backdrop();
        let mut r = rig_moving(&back);
        let other = r.g.client(u32::MAX).unwrap();
        let mut held = Vec::new();
        // Large pictures first (the pages' 32-bit Hourly is 2.3 MB), then
        // smaller, until the pool has no block a list's ring fits.
        for rows in [1024, 512, 128, 32] {
            while let Ok(h) = r.g.picture_argb8888(other, 480, rows) {
                held.push(h);
            }
        }
        let (free, largest) = r.g.pool_room();
        assert!(largest <= free && largest < 1 << 20, "{free} {largest}");
        let mut f = list(7, None);
        assert_eq!(r.frame_moving(&mut f), Step::Shown, "drawn by 2D");
        let st = r.g.compose_stats().unwrap();
        assert_eq!((st.frames, st.why), (0, Some(compose::Why::RoomRing)));
        assert!(compose::Why::RoomRing.room() && !compose::Why::Covered.room());
        // The other client gives back, a picture at a time, until the list
        // composes: it does before everything is given back.
        let mut composed = false;
        while let Some(h) = held.pop() {
            r.g.free_picture(other, h).unwrap();
            let mut f = list(14, None);
            assert_eq!(r.frame_moving(&mut f), Step::Shown);
            if r.g.compose_stats().unwrap().frames == 1 {
                composed = true;
                break;
            }
        }
        assert!(composed && !held.is_empty(), "{} still held", held.len());
        assert!(r.g.open().is_some(), "the list's scene open");
    }

    #[test]
    fn without_its_state_or_with_chrome_over_it_the_list_goes_by_the_2d_path() {
        let back = backdrop();
        // No RAM lent: 2D.
        let mut r = rig();
        r.g.two_d().dither = true;
        let mut f = list(7, None);
        assert_eq!(r.frame_moving(&mut f), Step::Shown);
        assert_eq!(r.g.compose_stats().unwrap().frames, 0);
        // Composed, then chrome under it: the scene closes, 2D draws it.
        let mut r = rig_moving(&back);
        let mut f = list(7, None);
        r.frame_moving(&mut f);
        assert!(r.g.open().is_some());
        let mut f = list_with(7, None, true, None);
        r.frame_moving(&mut f);
        assert!(r.g.open().is_none());
        assert_eq!(
            r.g.compose_stats().unwrap().why,
            Some(compose::Why::Covered)
        );
        // No list: the ring and backdrop given back.
        let c = r.g.three_d.as_deref().unwrap().compose.client.unwrap();
        assert!(r.g.used(c) >= 3 << 19);
        let mut f = fill(Rect::new(0, 0, 480, 640), GREY);
        r.frame_moving(&mut f);
        assert_eq!(r.g.used(c), 0);
    }
}

impl Rig {
    /// What the glass shows at (`x`, `y`): the planes mixed as scan-out
    /// mixes them (`rp_drv_mbx_display::layers::shown_at`), 0xRRGGBB.
    fn glass(&mut self, x: u16, y: u16) -> u32 {
        let mem = self.mem.clone();
        let vram = mem.borrow().len();
        let load = move |at: usize| {
            let m = mem.borrow();
            m.get(at..at + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        };
        let regs = &mut self.g.two_d().parts().0.regs;
        rp_drv_mbx_display::layers::shown_at(regs, load, vram, x, y).expect("the glass read")
    }

    /// The glass at (`x`, `y`) by the display's whole mixing model
    /// (`rp_drv_mbx_display::scanout`: any plane order, the background
    /// colour under them), 0xRRGGBB. [`Self::glass`] reads a video plane
    /// only over the graphics plane.
    fn mixed(&mut self, x: usize, y: usize) -> u32 {
        let mut out = std::vec![0u8; 480 * 640 * 3];
        let mem = self.mem.clone();
        let regs = std::cell::RefCell::new(&mut self.g.two_d().parts().0.regs);
        rp_drv_mbx_display::scanout::compose(
            // (The rig never starts the panel's sync, which the model
            // takes for a dark screen.)
            |o| {
                let v = regs.borrow_mut().read32(o);
                if o == rp_drv_mbx_display::reg::DSCTRL {
                    v | 1 << 31
                } else {
                    v
                }
            },
            &mem.borrow(),
            &mut out,
        );
        let p = &out[(y * 480 + x) * 3..][..3];
        u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2])
    }

    /// The whole screen by the display's mixing model, 0xRRGGBB a pixel.
    fn mixed_all(&mut self) -> Vec<u32> {
        let mut out = std::vec![0u8; 480 * 640 * 3];
        let mem = self.mem.clone();
        let regs = std::cell::RefCell::new(&mut self.g.two_d().parts().0.regs);
        rp_drv_mbx_display::scanout::compose(
            |o| {
                let v = regs.borrow_mut().read32(o);
                if o == rp_drv_mbx_display::reg::DSCTRL {
                    v | 1 << 31
                } else {
                    v
                }
            },
            &mem.borrow(),
            &mut out,
        );
        out.as_chunks::<3>()
            .0
            .iter()
            .map(|p| u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]))
            .collect()
    }

    /// The video plane's stream bit and global alpha.
    fn video(&mut self) -> (bool, u32) {
        let regs = &mut self.g.two_d().parts().0.regs;
        let v = regs.read32(rp_drv_mbx_display::layers::reg::VSCADR);
        let a = regs.read32(rp_drv_mbx_display::layers::reg::VBBASE) >> 24;
        (v >> 31 != 0, a)
    }
}

#[test]
fn the_looks_fade_is_one_alpha_a_refresh_written_in_the_blanking() {
    // R442 L4 (approval, 2026-12-01): the old look's picture on the video
    // plane over the new one's, its alpha stepped down once a refresh in
    // the blanking over 250 ms, then the plane off. Nothing on the glass
    // changes at the start, and nothing is drawn for the fade.
    let mut r = rig();
    let whole = Rect::new(0, 0, 480, 640);
    assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
    assert_eq!(r.glass(10, 10), BLUE & 0xFF_FFFF);
    let old = r.shown().at;
    r.g.fade_begin().unwrap();
    assert!(r.g.fading());
    // Set up unseen; it goes on with the new look's flip.
    assert_eq!(r.video(), (false, 255));
    assert_eq!(r.glass(10, 10), BLUE & 0xFF_FFFF, "nothing changed yet");
    assert_eq!(r.g.fade_begin(), Err(NoFade::Fading));
    // The new look's frame, whole: flipped under the old picture (never
    // copied into it), the glass still the old look.
    assert_eq!(r.frame(&fill(whole, WHITE)), Step::Shown);
    assert_ne!(r.shown().at, old, "flipped");
    assert_eq!(r.video(), (true, 255));
    assert_eq!(r.on_screen(10, 10), WHITE & 0xFF_FFFF);
    assert_eq!(r.glass(10, 10), BLUE & 0xFF_FFFF);
    // The fade: every write in the blanking, the alpha only falling, the
    // glass between the two looks, about 15 refreshes.
    let t0 = r.clock.0.get();
    let (mut writes, mut last) = (0, 255);
    while let Some(t) = r.g.fade_poll(&mut r.clock) {
        let (on, a) = r.video();
        if on && a != last {
            let line = r.g.scan_line();
            assert!(
                rp_drv_mbx_display::flip_line(line),
                "alpha {a} written at line {line}"
            );
            assert!(a < last, "{a} after {last}");
            // Blue's red 0 over white's 255: the glass's red is 255 - a.
            let red = r.glass(10, 10) >> 16;
            assert!(red.abs_diff(255 - a) <= 1, "red {red} at alpha {a}");
            last = a;
            writes += 1;
        }
        assert!(
            t.wrapping_sub(r.clock.0.get()) as i32 >= 0,
            "a wait into the past"
        );
        r.clock.set(t);
        assert!(writes < 40, "the fade never ended");
    }
    let took = r.clock.0.get() - t0;
    assert!(
        (FADE_US - 7_000..=FADE_US + 17_000).contains(&took),
        "{took} us: the fade's 250 ms (its last alpha rounds to 0 up to 6.4 \
         ms before), ended at the blanking after it"
    );
    assert!(
        (13..=16).contains(&writes),
        "{writes} alphas: one a refresh"
    );
    assert!(!r.g.fading());
    assert!(!r.video().0, "the plane off at the end");
    assert_eq!(mixed(&mut r), []);
    assert_eq!(r.glass(10, 10), WHITE & 0xFF_FFFF);
}

/// The step waiting landed: its writes on the flip lines.
fn land(r: &mut Rig, g: &mut glide::Glide, alphas: (Option<u8>, Option<u8>)) {
    for _ in 0..200 {
        match r.g.glide_land(g, alphas, &mut r.clock) {
            Some(t) => r.clock.set(t),
            None => {
                let line = r.g.scan_line();
                assert!(rp_drv_mbx_display::flip_line(line), "landed on line {line}");
                return;
            }
        }
    }
    panic!("never landed");
}

#[test]
fn the_globe_flies_whole_over_the_floor_and_today_and_leaves_both_clean() {
    // R860, the startup screen: the floor (blue) fades over Today (white)
    // while a grey square goes from the floor into Start, a size a step.
    let mut r = rig();
    let whole = Rect::new(0, 0, 480, 640);
    assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
    let floor = r.shown();
    // the floor's clean path, as `floor_up` keeps it
    assert!(r.g.two_d().sprite_keep(
        (
            rp_vram_map::PARAMS.at as usize,
            i32::from(glide::PATH.w) * 2
        ),
        floor.at as usize,
        glide::PATH
    ));
    let rest = Rect::new(160, 225, 160, 160);
    assert!(r.g.glide_in(rest).is_none(), "nothing fades yet");
    r.g.fade_begin().unwrap();
    assert_eq!(r.frame(&fill(whole, WHITE)), Step::Shown);
    let today = r.shown();
    assert_ne!(floor.at, today.at);
    let mut g = r.g.glide_in(rest).unwrap();
    let words = std::vec![GREY | 0xFF00_0000; 160 * 160];
    let mut was = rest;
    for k in 0..=17u16 {
        let side = 160 - 8 * k;
        let at = Rect::new(160 - 9 * k, 225 - 12 * k, side, side);
        assert!(r.g.glide_step(&mut g, &words, at), "step {k}");
        land(&mut r, &mut g, (Some(255 - 15 * k as u8), None));
        for (pic, clean) in [(floor, BLUE), (today, WHITE)] {
            let (x, y) = (u32::from(at.x), u32::from(at.y));
            assert_eq!(r.px(pic, x, y), GREY, "step {k}: its corner");
            let end = (u32::from(at.right()) - 1, u32::from(at.bottom()) - 1);
            assert_eq!(r.px(pic, end.0, end.1), GREY, "its other");
            if k > 0 {
                let left = (u32::from(was.right()) - 1, u32::from(was.bottom()) - 1);
                assert_eq!(r.px(pic, left.0, left.1), clean, "step {k}: behind it");
            }
        }
        was = at;
    }
    assert!(!r.g.glide_step(&mut g, &words, rest), "never a jump");
    r.g.glide_one(&mut g);
    assert!(!r.video().0, "the floor's plane off");
    r.g.glide_done();
    // the frames after are right all over
    assert_eq!(r.frame(&fill(whole, WHITE)), Step::Shown);
    assert_eq!(r.on_screen(20, 25), WHITE & 0xFF_FFFF);
}

#[test]
fn the_way_out_empties_start_only_as_the_globe_leaves_and_ends_black() {
    // R860, the shutdown screen: Today (white) with a blue mark in Start.
    let mut r = rig();
    let whole = Rect::new(0, 0, 480, 640);
    let start = Rect::new(10, 6, 24, 24);
    let mut f = fill(whole, WHITE);
    f.push(Cmd::Fill {
        r: start,
        color: BLUE,
    });
    assert_eq!(r.frame(&f), Step::Shown);
    let today = r.shown();
    let bare = fill(start, WHITE);
    let mut g =
        r.g.glide_out(start, &bare, &mut r.clock, |_, row| row.fill(0x001F))
            .unwrap();
    let floor = r.shown();
    assert_ne!(floor.at, today.at);
    assert!(r.video().0, "Today over the floor");
    assert_eq!(r.px(today, 20, 15), BLUE, "its mark still there");
    assert_eq!(r.px(floor, 400, 600), BLUE, "the floor under it");
    assert_eq!(r.px(floor, 20, 15), BLUE, "the floor bare");
    let words = std::vec![GREY | 0xFF00_0000; 160 * 160];
    let at = Rect::new(30, 40, 32, 32);
    assert!(r.g.glide_step(&mut g, &words, at));
    land(&mut r, &mut g, (Some(200), None));
    assert_eq!(r.px(today, 12, 8), WHITE, "Start empty");
    assert_eq!(r.px(today, 40, 50), GREY);
    assert_eq!(r.px(floor, 40, 50), GREY);
    r.g.glide_one(&mut g);
    assert!(!r.video().0);
    let mirror = Rect::new(160, 385, 160, 160);
    r.g.glide_mirror(&mut g, &words, mirror);
    land(&mut r, &mut g, (None, Some(0)));
    assert_eq!(r.px(floor, 200, 500), GREY);
    r.g.glide_done();
    r.g.glide_black();
    for (x, y) in [(0, 0), (240, 305), (479, 639)] {
        assert_eq!(r.on_screen(x, y), 0);
    }
}

#[test]
fn a_flick_to_today_moves_the_card_in_the_picture_that_fades() {
    // R1197: Today's kept picture by an empty frame, the stack's last one
    // fading over it for 300 ms, its card going up in it by the mock-up's
    // spring and what it lay on put back, a step a refresh.
    let mut r = rig();
    let c = r.g.client(4 << 20).unwrap();
    let whole = Rect::new(0, 0, 480, 640);
    let card = Rect::new(72, 164, 336, 400);
    assert_eq!(r.frame(&fill(whole, WHITE)), Step::Shown);
    r.g.keep_screen(c).unwrap();
    let mut stack = fill(whole, BLUE);
    stack.push(Cmd::Fill {
        r: card,
        color: GREY,
    });
    assert_eq!(r.frame(&stack), Step::Shown);
    let under = r.g.picture_texture(c, 6, 1, 400).unwrap();
    // under it: the same blue, but its top 32 rows white, drawn in 3D
    let mut quads = [Quad::rect(0, 0, 336, 32, Fill::Flat(WHITE))].into_iter();
    r.g.draw_into(c, under, (336, 400), BLUE, &mut quads, &mut r.clock)
        .unwrap();
    assert!(!r.g.fade_fly(c, under, card, 36, 2_000), "no fade begun");
    r.g.fade_begin().unwrap();
    assert!(r.g.fade_fly(c, under, card, 36, 2_000) && r.g.flying());
    let old = r.shown();
    r.g.seed_next_frame(c).unwrap();
    let mut empty = Frame::default();
    empty.clear();
    assert_eq!(r.frame(&empty), Step::Shown);
    assert!(r.g.two_d().last.seeded);
    assert_eq!(r.on_screen(200, 300), WHITE & 0xFF_FFFF, "Today");
    let Some(fade::Fade::Fading(t0)) = r.g.fade else {
        panic!("not fading");
    };
    let (mut steps, mut last) = (0, 0);
    while let Some(t) = r.g.fade_poll(&mut r.clock) {
        let up = u32::from(risen(r.clock.0.get() - t0, 2_000));
        // the card's middle, and the first row it left
        let foot = (564 - up).max(36);
        if r.g.fade_steps() > 0 && foot > 80 {
            let near =
                |r: &Rig, y: u32, want: u32| (y - 3..=y + 3).any(|y| r.px(old, 200, y) == want);
            assert!(near(&r, foot - 8, GREY), "{up} rows up");
            assert!(up < 8 || near(&r, foot + 5, if foot < 192 { WHITE } else { BLUE }));
            assert_eq!(r.px(old, 60, foot), BLUE, "beside it");
            assert_eq!(r.px(old, 200, 20), BLUE, "above the window");
        }
        assert!(up >= last);
        (steps, last) = (steps + 1, up);
        r.clock.set(t);
        assert!(steps < 60, "the fade never ended");
    }
    let took = r.clock.0.get() - t0;
    assert!(
        (FLY_US - 8_000..=FLY_US + 17_000).contains(&took),
        "{took} us"
    );
    assert!(
        r.g.fade_steps() >= 16,
        "a step a refresh: {}",
        r.g.fade_steps()
    );
    assert!(last > 280, "{last} rows");
    assert!(!r.g.flying() && !r.video().0);
    // the next frame is right though the old picture was drawn over
    assert_eq!(r.frame(&fill(Rect::new(0, 0, 480, 32), GREY)), Step::Shown);
    assert_eq!(r.on_screen(200, 300), WHITE & 0xFF_FFFF);
    assert_eq!(r.on_screen(200, 10), GREY & 0xFF_FFFF);
}

#[test]
fn the_bars_go_on_in_the_picture_that_fades_as_a_frame_would_draw_them() {
    // R1197, after a short flick to Today: bars of glass drawn into the
    // fading picture are the pixels a frame of their own shows; Today, the
    // rest of the old picture and the frames after are as without them.
    let whole = Rect::new(0, 0, 480, 640);
    let bars = [Rect::new(0, 0, 480, 36), Rect::new(0, 600, 480, 40)];
    let list = |k: u32| {
        let mut f = Frame::default();
        f.clear();
        for r in bars {
            f.damage(r);
            f.push(Cmd::HGradient {
                r,
                left: 0x4C20_3040 + (k << 24),
                right: 0x8CC0_C8D0,
            });
            f.push(Cmd::Tint {
                r: Rect::new(240, r.y + 6, 1, 24),
                color: 0xC0FF_FFFF,
            });
        }
        f
    };
    // as a frame of its own
    let mut r = rig();
    assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
    assert_eq!(r.frame(&list(9)), Step::Shown);
    let at = r.shown();
    let want: Vec<u32> = (0..640 * 480).map(|i| r.px(at, i % 480, i / 480)).collect();
    // and in the fade
    let mut r = rig();
    let c = r.g.client(4 << 20).unwrap();
    assert_eq!(r.frame(&fill(whole, WHITE)), Step::Shown);
    r.g.keep_screen(c).unwrap();
    assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
    assert!(!r.g.fade_draw(&list(0)), "no fade");
    let old = r.shown();
    r.g.fade_begin().unwrap();
    assert!(!r.g.fade_draw(&list(0)), "its frame not on yet");
    r.g.seed_next_frame(c).unwrap();
    let mut empty = Frame::default();
    empty.clear();
    assert_eq!(r.frame(&empty), Step::Shown);
    let (new, kept) = (r.shown(), r.g.kept_number());
    let (mut k, mut drawn) = (0, 0);
    while let Some(t) = r.g.fade_poll(&mut r.clock) {
        if k < 10 && r.g.two_d().poll() {
            assert!(r.g.fade_draw(&list(k)));
            (k, drawn) = (k + 1, drawn + 1);
        }
        r.clock.set(t);
        assert_eq!(r.shown(), new, "never flipped");
    }
    assert_eq!(drawn, 10);
    for (i, &w) in want.iter().enumerate() {
        let (x, y) = (i as u32 % 480, i as u32 / 480);
        assert_eq!(r.px(old, x, y), w, "({x}, {y})");
        assert_eq!(r.on_screen(x, y), WHITE & 0xFF_FFFF, "Today");
    }
    assert_eq!(r.g.kept_number(), kept, "the kept picture is untouched");
    // the frames after, in both pictures
    for color in [GREY, BLUE] {
        let tap = Rect::new(0, 100, 480, 32);
        assert_eq!(r.frame(&fill(tap, color)), Step::Shown);
        assert_eq!(r.on_screen(200, 10), WHITE & 0xFF_FFFF);
        assert_eq!(r.on_screen(200, 620), WHITE & 0xFF_FFFF);
        assert_eq!(r.on_screen(200, 110), color & 0xFF_FFFF);
    }
}

#[test]
fn a_frame_during_the_fade_ends_it_before_drawing_into_the_old_picture() {
    // A tap mid-fade answers at once: the next frame would draw into the
    // old picture (the renderer's back one now), so the plane goes off
    // first and the glass shows only the new frames.
    let mut r = rig();
    let whole = Rect::new(0, 0, 480, 640);
    assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
    r.g.fade_begin().unwrap();
    assert_eq!(r.frame(&fill(whole, WHITE)), Step::Shown);
    for _ in 0..3 {
        let t = r.g.fade_poll(&mut r.clock).unwrap();
        r.clock.set(t);
    }
    assert!(r.g.fading());
    let tap = Rect::new(0, 0, 480, 32);
    let _ = r.frame(&fill(tap, GREY));
    assert!(!r.g.fading());
    assert!(!r.video().0);
    assert_eq!(r.glass(10, 10), GREY & 0xFF_FFFF);
    assert_eq!(r.glass(10, 100), WHITE & 0xFF_FFFF);
    assert_eq!(r.g.fade_poll(&mut r.clock), None);
}

/// A whole-screen frame of one colour with a layers step.
fn layered(c: u32, op: rp_draw::LayerOp) -> Frame {
    let mut f = fill(Rect::new(0, 0, 480, 640), c);
    f.push(Cmd::Layers { op });
    f
}

#[test]
fn an_opening_in_depth_is_two_planes_with_alphas_written_in_the_blanking() {
    // R521 (the pick "4", 2026-12-05): the leaving screen on the video
    // plane, the arriving one on the graphics plane over it; their
    // alphas written once a refresh in the blanking, between the frames;
    // the landing back to one plane.
    use rp_draw::LayerOp;
    let mut r = rig();
    let whole = Rect::new(0, 0, 480, 640);
    assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
    for part in 0..2 {
        let _ = r.frame(&layered(WHITE, LayerOp::Capture { part, of: 2 }));
    }
    assert_eq!(r.glass(10, 10), BLUE & 0xFF_FFFF, "captured, not shown");
    assert_eq!(r.g.depth_poll(&mut r.clock), None);
    let depth = layered(WHITE, LayerOp::Depth { p: 0, back: false });
    assert_eq!(r.frame(&depth), Step::Shown);
    assert!(r.video().0, "the leaving screen is on the video plane");
    assert_eq!(r.g.fade_begin(), Err(NoFade::Busy));
    let galpha = |r: &mut Rig| {
        r.g.two_d()
            .parts()
            .0
            .regs
            .read32(rp_drv_mbx_display::reg::GBBASE)
            >> 24
    };
    let (mut last, mut writes) = (galpha(&mut r), 0);
    for _ in 0..40 {
        NOW.with(|n| n.set(n.get().wrapping_add(16_000)));
        let t = r.g.depth_poll(&mut r.clock).expect("an opening is shown");
        let a = galpha(&mut r);
        if a != last {
            let line = r.g.scan_line();
            assert!(
                rp_drv_mbx_display::flip_line(line),
                "alpha {a} written at line {line}"
            );
            assert!(a > last, "{a} after {last}");
            // Blue's red 0 under white's 255: the glass's red follows the
            // arriving screen's alpha (through the panel's gamma table).
            let red = r.mixed(240, 320) >> 16;
            assert!(red.abs_diff(a) <= 2 + a / 24, "red {red} at alpha {a}");
            (last, writes) = (a, writes + 1);
        }
        assert!(t.wrapping_sub(r.clock.0.get()) as i32 >= 0);
        r.clock.set(t);
    }
    assert!(writes >= 8, "{writes} alphas in the motion");
    assert_eq!(last, 255, "the arriving screen ends opaque");
    // The landing: one plane again, the app whole.
    assert_eq!(r.frame(&layered(WHITE, LayerOp::Land)), Step::Shown);
    assert!(!r.video().0);
    assert_eq!(mixed(&mut r), []);
    assert_eq!(r.glass(10, 10), WHITE & 0xFF_FFFF);
    assert_eq!(r.g.depth_poll(&mut r.clock), None);
    assert!(r.g.fade_begin().is_ok(), "the video plane is free again");
}

#[test]
fn a_frame_after_a_flip_the_cpu_wrote_starts_without_waiting_a_refresh() {
    // Run radiorun19-fifth (X51v, 2026-12-25): each of an opening's frames
    // spun up to 14.7 ms for scan-out to leave the old picture, 39.3 fps in
    // place of 60. The flip, written from line 643 on, had cleared line
    // 643's own event and the next frame waited for the next one's.
    use rp_draw::LayerOp;
    let mut r = rig();
    let whole = Rect::new(0, 0, 480, 640);
    assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
    for part in 0..2 {
        let _ = r.frame(&layered(WHITE, LayerOp::Capture { part, of: 2 }));
    }
    let opening = r.clock.0.get();
    for n in 0..20 {
        let t0 = r.clock.0.get();
        let depth = layered(WHITE, LayerOp::Depth { p: 0, back: false });
        assert_eq!(r.frame(&depth), Step::Shown);
        let waited = r.g.two_d().last.wait_us;
        assert!(waited < 200, "frame {n} waited {waited} us for scan-out");
        let took = r.clock.0.get().wrapping_sub(t0);
        assert!(n < 2 || took <= 17_000, "frame {n} took {took} us");
    }
    let took = r.clock.0.get().wrapping_sub(opening);
    assert!(took <= 22 * 16_600, "20 frames in {took} us");
    // The landing's flip is the CPU's too.
    assert_eq!(r.frame(&layered(WHITE, LayerOp::Land)), Step::Shown);
    let _ = r.frame(&fill(whole, BLUE));
    let waited = r.g.two_d().last.wait_us;
    assert!(waited < 200, "after the landing: {waited} us");
    assert_eq!(mixed(&mut r), []);
}

/// The rig with an opening in depth `n` frames in.
fn opened(n: usize) -> Rig {
    use rp_draw::LayerOp;
    let mut r = rig();
    let whole = Rect::new(0, 0, 480, 640);
    assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
    for part in 0..2 {
        let _ = r.frame(&layered(WHITE, LayerOp::Capture { part, of: 2 }));
    }
    for _ in 0..n {
        let f = layered(WHITE, LayerOp::Depth { p: 0, back: false });
        assert_eq!(r.frame(&f), Step::Shown);
    }
    r
}

/// The scan moved to `line` of its next refresh.
fn scan_to(r: &mut Rig, line: u32) {
    let t = r.g.when_line(line, &mut r.clock);
    r.clock.set(t);
}

#[test]
fn an_opening_ended_part_way_sleeps_to_the_flip_lines() {
    // Something else drawn while an app opens (a tap back, a page): the
    // planes went back to one on the CPU's spin, up to a refresh. Now a job
    // slept through, from any line, the planes changed on the flip lines.
    for line in [3, 100, 400] {
        let mut r = opened(4);
        assert!(r.video().0);
        scan_to(&mut r, line);
        r.g.two_d().line_wait_worst = 0;
        let t0 = r.clock.0.get();
        let frame = fill(Rect::new(0, 0, 480, 640), GREY);
        r.g.seed = true;
        assert_eq!(r.g.frame(&frame, &mut r.clock), Err(Error::Busy));
        assert!(r.g.seed, "a refused frame's start from the kept screen");
        r.g.seed = false;
        assert_eq!(r.clock.0.get(), t0, "refused at once, from line {line}");
        assert!(r.video().0, "still on at line {line}");
        r.cleared();
        assert!(!r.video().0);
        let at = r.g.scan_line();
        assert!(rp_drv_mbx_display::flip_line(at), "cleared at line {at}");
        assert!(r.clock.0.get().wrapping_sub(t0) <= 17_000);
        assert!(r.g.two_d().line_wait_worst < 100, "from line {line}");
        assert_eq!(r.frame(&frame), Step::Shown);
        assert_eq!(mixed(&mut r), []);
        assert_eq!(r.glass(10, 10), GREY & 0xFF_FFFF);
    }
    // Close to the lines there is nothing to sleep for: the frame goes on.
    let mut r = opened(4);
    scan_to(&mut r, 600);
    let t0 = r.clock.0.get();
    let frame = fill(Rect::new(0, 0, 480, 640), GREY);
    assert!(r.g.frame(&frame, &mut r.clock).is_ok());
    assert!(!r.video().0);
    assert!(r.clock.0.get().wrapping_sub(t0) <= FLIP_LEAD_US);
}

#[test]
fn an_opening_turned_round_part_way_clears_the_planes_first() {
    // (its new way starts again from the ends: the planes went off where
    // the scan stood)
    use rp_draw::LayerOp;
    let mut r = opened(4);
    scan_to(&mut r, 200);
    let back = layered(WHITE, LayerOp::Depth { p: 0, back: true });
    assert_eq!(r.g.frame(&back, &mut r.clock), Err(Error::Busy));
    assert!(r.video().0);
    r.cleared();
    assert_eq!(r.frame(&back), Step::Shown);
    assert!(r.video().0, "the other way, from its start");
}

#[test]
fn a_scene_opened_during_an_opening_waits_for_the_planes() {
    let mut r = opened(4);
    scan_to(&mut r, 200);
    let c = r.g.client(1 << 20).unwrap();
    assert_eq!(r.g.open_scene(c, 0, 64, 480, 512), Err(Error::Busy));
    r.cleared();
    assert!(!r.video().0);
    assert_eq!(r.g.open_scene(c, 0, 64, 480, 512), Ok(()));
}

#[test]
fn a_tap_in_the_looks_fade_ends_it_on_the_flip_lines() {
    // Its plane went off wherever the scan stood: one refresh of two looks.
    for line in [3, 200, 500] {
        let mut r = rig();
        let whole = Rect::new(0, 0, 480, 640);
        assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
        r.g.fade_begin().unwrap();
        assert_eq!(r.frame(&fill(whole, WHITE)), Step::Shown);
        let t = r.g.fade_poll(&mut r.clock).unwrap();
        r.clock.set(t);
        scan_to(&mut r, line);
        let tap = fill(Rect::new(0, 0, 480, 32), GREY);
        assert_eq!(r.g.frame(&tap, &mut r.clock), Err(Error::Busy));
        assert!(r.video().0, "still on at line {line}");
        r.cleared();
        let at = r.g.scan_line();
        assert!(rp_drv_mbx_display::flip_line(at), "off at line {at}");
        assert!(!r.video().0);
        let _ = r.frame(&tap);
        assert_eq!(r.glass(10, 10), GREY & 0xFF_FFFF);
        assert_eq!(r.glass(10, 100), WHITE & 0xFF_FFFF);
    }
}

#[test]
fn an_openings_first_flip_held_up_sleeps_to_the_next_refresh() {
    // The loop held up (an interrupt, another thread) after the video
    // plane's set-up: the flip then spun a whole refresh. Now set up apart,
    // it is taken on the next refresh's lines, asleep until then, however
    // late each look comes.
    use rp_draw::LayerOp;
    for late in [0, 150, 400, 3_000, 9_000, 16_000] {
        let mut r = opened(0);
        r.g.two_d().line_wait_worst = 0;
        let f = layered(WHITE, LayerOp::Depth { p: 0, back: false });
        let mut step = r.g.frame(&f, &mut r.clock).unwrap();
        let mut held = 0;
        while let Step::Wait(t) = step {
            assert!(!r.video().0, "unseen until its flip");
            // the first looks held up, then on time
            let by = if held < 3 { late } else { 0 };
            held += 1;
            assert!(held < 12, "late by {late}: never shown");
            r.clock.set(t.wrapping_add(by));
            step = r.g.poll(&mut r.clock);
        }
        assert_eq!(step, Step::Shown);
        assert!(r.video().0);
        let line = r.g.scan_line();
        assert!(rp_drv_mbx_display::flip_line(line), "shown at line {line}");
        let spun = r.g.two_d().line_wait_worst;
        assert!(spun < 100, "late by {late}: spun {spun} us");
        assert_eq!(r.g.two_d().late_flips, 0);
    }
}

#[test]
fn an_openings_frame_is_shown_at_the_first_blanking_whichever_look_meets_it() {
    // Finding 24 (today-0303): the loop looks at the frame in flight as a
    // pass begins and at the fade further on. Woken by the fade's step, each
    // pass's first look came too soon for the blanking and its second one
    // met it, stepped the fade and left the frame held: up to 88 refreshes
    // running, the fade long done, the arriving screen still 3 to 7% too
    // large, then whole at once: Today, or an app, moved up to 1.5 s later.
    use rp_draw::LayerOp;
    for (op, name) in [
        (
            LayerOp::Depth {
                p: 128,
                back: false,
            },
            "a frame",
        ),
        (LayerOp::Land, "the landing"),
    ] {
        // (how long a pass sleeps says which look meets the blanking)
        for nap in (600..1_600).step_by(100) {
            let mut r = opened(0);
            let first = layered(WHITE, LayerOp::Depth { p: 0, back: false });
            assert_eq!(r.frame(&first), Step::Shown);
            let after = |r: &Rig, us: u32| r.clock.set(r.clock.0.get().wrapping_add(us));
            after(&r, 110_000);
            let _ = r.g.frame(&layered(WHITE, op), &mut r.clock).unwrap();
            let from = r.clock.0.get();
            while r.g.busy() {
                let _ = r.g.poll(&mut r.clock);
                // (the pass between its two looks, then its sleep)
                after(&r, 900);
                let _ = r.g.depth_poll(&mut r.clock);
                after(&r, nap);
                let held = r.clock.0.get().wrapping_sub(from);
                assert!(
                    held < 40_000,
                    "{name}, asleep {nap} us a pass: held {held} us"
                );
            }
            assert_eq!(mixed(&mut r), []);
        }
    }
}

#[test]
fn an_opening_in_depth_gives_way_where_the_video_plane_is_taken() {
    // A scene's frames copy into the shown screen (and the page layer
    // owns the video plane): there the opening shows the arriving screen
    // at once, on the one plane.
    use rp_draw::LayerOp;
    let mut r = rig();
    let whole = Rect::new(0, 0, 480, 640);
    assert_eq!(r.frame(&fill(whole, BLUE)), Step::Shown);
    let (_c, _tex) = scene(&mut r);
    for part in 0..2 {
        let _ = r.frame(&layered(WHITE, LayerOp::Capture { part, of: 2 }));
    }
    let _ = r.frame(&layered(WHITE, LayerOp::Depth { p: 0, back: false }));
    assert_eq!(
        r.g.depth_poll(&mut r.clock),
        None,
        "no opening on the planes"
    );
    assert!(!r.video().0);
    let _ = r.frame(&layered(WHITE, LayerOp::Land));
    assert_eq!(r.on_screen(10, 10), WHITE & 0xFF_FFFF);
}

#[test]
fn a_fade_starts_only_from_a_plain_2d_screen() {
    // The video plane is the page layer's, and a scene's frames copy into
    // the shown screen: there (and with a frame in flight) the look
    // changes at once, as before.
    let mut r = rig();
    r.clock.set(at_line(&r, 100));
    let _ =
        r.g.frame(&fill(Rect::new(0, 0, 480, 640), WHITE), &mut r.clock)
            .unwrap();
    assert!(r.g.busy());
    assert_eq!(r.g.fade_begin(), Err(NoFade::Busy));
    while let Step::Wait(t) = r.g.poll(&mut r.clock) {
        r.clock.set(t);
    }
    let (_c, _tex) = scene(&mut r);
    assert_eq!(r.g.fade_begin(), Err(NoFade::Scene));
    assert!(!r.video().0);
}

#[test]
fn the_fades_alpha_eases_from_opaque_to_clear() {
    assert_eq!(alpha_at(0), 255);
    assert_eq!(alpha_at(FADE_US), 0);
    assert_eq!(alpha_at(u32::MAX), 0);
    let mid = alpha_at(FADE_US / 2);
    assert!((127..=128).contains(&mid), "{mid}");
    // Eased: slow at both ends, faster in the middle.
    let step = |t: u32| alpha_at(t) - alpha_at(t + FADE_US / 16);
    assert!(step(0) < step(FADE_US / 2 - FADE_US / 32));
    assert!(step(FADE_US - FADE_US / 16) < step(FADE_US / 2 - FADE_US / 32));
    let mut last = 255;
    for t in (0..=FADE_US).step_by(1_000) {
        let a = alpha_at(t);
        assert!(a <= last, "{a} after {last} at {t}");
        last = a;
    }
}

/// Game Mode's hand-back (os-build.md O4c-7): lent, the game writing over
/// every byte of the chip's memory and the display's registers, taken
/// back: the desktop's last screen shows at once, the registers are the
/// OS's, nothing kept before the game is used (the kept screen refused),
/// and the frames after it draw right on both screens.
#[test]
fn a_game_s_hand_back_shows_the_last_screen_at_once_and_draws_right_after() {
    let mut r = rig();
    let a = r.g.client(4096).unwrap();
    let today = |damage: Option<Rect>| {
        let mut f = scene_2d(false, damage);
        f.push(Cmd::Fill {
            r: Rect::new(0, 100, 480, 40),
            color: BLUE,
        });
        f
    };
    r.frame(&today(Some(Rect::new(0, 0, 480, 640))));
    r.g.keep_screen(a).unwrap();
    r.frame(&today(Some(Rect::new(0, 0, 480, 640))));
    let regs = |r: &mut Rig, off: usize| r.g.two_d().parts().0.regs.read32(off);
    let before = [
        rp_drv_mbx_display::reg::GSCADR,
        rp_drv_mbx_display::reg::GSCTRL,
        MBXCLK,
    ]
    .map(|o| regs(&mut r, o));
    let mut kept = std::vec![0u32; SHOWN_WORDS];
    assert!(!r.g.busy());
    let lent = r.g.lend(Some(&mut kept));
    // The game.
    for (i, b) in r.mem.borrow_mut().iter_mut().enumerate() {
        *b = (i * 13 + 7) as u8;
    }
    {
        let bus = &mut r.g.two_d().parts().0.regs;
        bus.write32(
            rp_drv_mbx_display::reg::GSCADR,
            0x8000_0000 | (0x80_0000 >> 4),
        );
        bus.write32(rp_drv_mbx_display::reg::GSCTRL, 0x1234);
        rp_drv_mbx_display::clock::restore(bus, 0x6);
    }
    let epoch = r.g.memory_epoch();
    assert!(r.g.take_back(&lent, Some(&kept)) >= 3);
    // Every client hears its memory came back holding the game's bytes.
    assert_eq!(r.g.memory_epoch(), epoch.wrapping_add(1));
    let after = [
        rp_drv_mbx_display::reg::GSCADR,
        rp_drv_mbx_display::reg::GSCTRL,
        MBXCLK,
    ]
    .map(|o| regs(&mut r, o));
    assert_eq!(after, before, "the display's registers as the OS left them");
    // The last screen at once, before any frame.
    assert_eq!(r.on_screen(10, 10), WHITE & 0xFF_FFFF);
    assert_eq!(r.on_screen(10, 110), BLUE & 0xFF_FFFF);
    assert_eq!(r.on_screen(10, 300), GREY & 0xFF_FFFF);
    // Nothing kept before the game is used.
    assert_eq!(r.g.seed_next_frame(a), Err(Error::BadHandle));
    // The wallpaper stored again (the caller's), then frames: right.
    let row = [GREY; 480];
    for y in 0..640 {
        r.g.two_d().wallpaper_row(y, &row);
    }
    r.g.two_d().wallpaper_changed();
    let mut moved = today(Some(Rect::new(0, 0, 480, 640)));
    moved.push(Cmd::Fill {
        r: Rect::new(0, 400, 480, 20),
        color: WHITE,
    });
    for k in 0..3 {
        r.frame(&moved);
        assert_eq!(r.on_screen(10, 10), WHITE & 0xFF_FFFF, "frame {k}");
        assert_eq!(r.on_screen(10, 110), BLUE & 0xFF_FFFF, "frame {k}");
        assert_eq!(r.on_screen(10, 300), GREY & 0xFF_FFFF, "frame {k}");
        assert_eq!(r.on_screen(10, 410), WHITE & 0xFF_FFFF, "frame {k}");
        assert_eq!(r.on_screen(479, 639), GREY & 0xFF_FFFF, "frame {k}");
        moved = today(None);
        moved.push(Cmd::Fill {
            r: Rect::new(0, 400, 480, 20),
            color: WHITE,
        });
    }
}

/// SPB-3d's faces: a page's rows of the shown screen copied into a picture
/// read in place (a 512-texel stride), then drawn 1:1 into a half picture
/// by the 3D core with its averaging write-out: each half pixel the
/// average of its 2 x 2 block, nothing past the half's rows; freed whole.
#[test]
fn a_page_picture_is_copied_from_the_screen_and_halved_by_the_3d_core() {
    let mut r = rig();
    let c = r.g.client(2 << 20).unwrap();
    let free = |r: &Rig| r.g.pool.free_bytes();
    let before = free(&r);
    // The screen's rows 36..600: red the column pair, blue by the pixel's
    // place in its 2 x 2 block (0, 8, 16, 24: their average 12).
    let shown = r.shown();
    let px565 = |x: u32, y: u32| -> u16 {
        let red = (x / 2) % 32;
        let blue = (x & 1) * 16 + ((y - 36) & 1) * 8;
        (red << 11 | blue) as u16
    };
    {
        let mut m = r.mem.borrow_mut();
        for y in 36..600u32 {
            for x in 0..480u32 {
                let a = (shown.at + y * shown.stride + 2 * x) as usize;
                m[a..a + 2].copy_from_slice(&px565(x, y).to_le_bytes());
            }
        }
    }
    let full = r.g.picture_texture(c, 6, 1, 564).unwrap();
    let half = r.g.picture_texture(c, 5, 1, 288).unwrap();
    assert_eq!(r.g.used(c), 512 * 2 * 564 + 256 * 2 * 288);
    r.g.keep_rows(c, full, 36, 564).unwrap();
    let (ft, ht) = (r.g.texture(c, full).unwrap(), r.g.texture(c, half).unwrap());
    let at = |pic: u32, stride: u32, x: u32, y: u32| {
        let a = (pic + y * stride + 2 * x) as usize;
        let m = r.mem.borrow();
        u16::from_le_bytes([m[a], m[a + 1]])
    };
    for (x, y) in [(0, 0), (479, 0), (17, 300), (479, 563)] {
        assert_eq!(at(ft.at, 1024, x, y), px565(x, y + 36), "full ({x}, {y})");
    }
    r.g.halve_into(c, full, half, (480, 576), 0, &mut r.clock)
        .unwrap();
    for (x, y) in [(0, 0), (1, 0), (239, 140), (100, 281)] {
        let want = (((2 * x / 2) % 32) << 11 | 12) as u16;
        assert_eq!(at(ht.at, 512, x, y), want, "half ({x}, {y})");
    }
    // In bands (the image's 288-row band, made twice): the second band's
    // half lands from row 144, the first band's rows left as they were.
    let mark = at(ht.at, 512, 10, 10);
    r.g.halve_into(c, full, half, (480, 288), 144, &mut r.clock)
        .unwrap();
    assert_eq!(at(ht.at, 512, 10, 10), mark, "the first band untouched");
    for (x, y) in [(0, 0), (239, 100), (100, 143)] {
        let want = (((2 * x / 2) % 32) << 11 | 12) as u16;
        assert_eq!(at(ht.at, 512, x, 144 + y), want, "band 2 ({x}, {y})");
    }
    // Past the face's rows: refused, nothing written.
    assert_eq!(
        r.g.halve_into(c, full, half, (480, 288), 145, &mut r.clock),
        Err(Error::BadHandle)
    );
    // A scene opens after it as before (the room given back).
    let (x, y, w, h) = AREA;
    r.g.open_scene(c, x, y, w, h).unwrap();
    r.g.set(
        c,
        0,
        Some(&Quad {
            fill: Fill::Projected {
                tex: half,
                uv: [
                    (0, 0),
                    (r3d::UV_ONE, 0),
                    (r3d::UV_ONE, r3d::UV_ONE),
                    (0, r3d::UV_ONE),
                ],
                tints: [WHITE; 4],
                rhw: r3d::projected_rhw([1.0; 4]),
            },
            ..Quad::rect(0, 0, 32, 32, Fill::Flat(0))
        }),
    )
    .unwrap();
    r.g.close_scene(c).unwrap();
    r.g.free(c, full).unwrap();
    r.g.free(c, half).unwrap();
    assert_eq!(r.g.used(c), 0);
    assert_eq!(free(&r), before);
}

/// R504: a carousel face kept on the card comes back word for word: its
/// words read out, written into a new face, read again the same; another
/// client's face, a word past the rows held, or an offset off a word are
/// refused.
#[test]
fn a_face_s_words_read_out_and_written_back_are_the_same_face() {
    let mut r = rig();
    let c = r.g.client(2 << 20).unwrap();
    let other = r.g.client(1 << 20).unwrap();
    let a = r.g.picture_texture(c, 5, 1, 288).unwrap();
    let b = r.g.picture_texture(c, 5, 1, 288).unwrap();
    let held = 256 * 2 * 288u32;
    let made: Vec<u32> = (0..held / 4).map(|k| k.wrapping_mul(0x9E37_79B9)).collect();
    r.g.texture_words(c, a, 0, Words::Write(&made)).unwrap();
    // Out in chunks, as the card's scratch takes them, then into `b`.
    let mut out = vec![0u32; made.len()];
    for (k, chunk) in out.chunks_mut(8192).enumerate() {
        r.g.texture_words(c, a, (k * 8192 * 4) as u32, Words::Read(chunk))
            .unwrap();
    }
    assert_eq!(out, made);
    r.g.texture_words(c, b, 0, Words::Write(&out)).unwrap();
    let mut again = vec![0u32; made.len()];
    r.g.texture_words(c, b, 0, Words::Read(&mut again)).unwrap();
    assert_eq!(again, made);
    // Refused: the last word past the rows held, an odd offset, another
    // client's handle.
    let mut one = [0u32; 1];
    assert!(
        r.g.texture_words(c, a, held, Words::Read(&mut one))
            .is_err()
    );
    assert!(
        r.g.texture_words(c, a, held - 4, Words::Read(&mut one))
            .is_ok()
    );
    assert!(r.g.texture_words(c, a, 2, Words::Read(&mut one)).is_err());
    assert!(
        r.g.texture_words(other, a, 0, Words::Read(&mut one))
            .is_err()
    );
    assert!(r.g.texture_words(other, a, 0, Words::Write(&one)).is_err());
}
