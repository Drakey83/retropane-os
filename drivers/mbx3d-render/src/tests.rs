//! The renderer against the model of the 3D core: every device result of
//! `rp-mbx3d` versions 19-23 reproduced through the API, and the bus cost
//! of each frame checked.

extern crate std;

use std::vec::Vec;

use rp_drv_blit2d::{MBX, reg};
use rp_drv_mbx_display::clock::MBXCLK;
use rp_vram_map::{POOL, Pool, Region};

use super::model::{Gpu, Mem, SimClock, memory};
use super::*;

const GREY: u32 = 0xFF20_2020;
const RED: u32 = 0xFFFF_0000;
const BLUE: u32 = 0xFF00_00FF;
const SCREEN: Picture = Picture::bench32(0);
const FULL: Target = Target {
    picture: SCREEN,
    x: 0,
    y: 0,
};

struct Rig {
    mem: Mem,
    gpu: Gpu,
    clock: SimClock,
    pool: Pool,
    r: Renderer,
}

fn rig(w: u16, h: u16) -> Rig {
    let m = memory();
    let clock = SimClock::default();
    let mut pool = Pool::new(POOL);
    let r = Renderer::new(&mut pool, w, h).expect("renderer");
    Rig {
        mem: Mem::new(m.clone()),
        gpu: Gpu::new(m, &clock),
        clock,
        pool,
        r,
    }
}

impl Rig {
    fn set(&mut self, slot: usize, d: Option<Draw>) {
        self.r.set(&mut self.mem, slot, d.as_ref()).expect("set");
    }

    /// Renders into `t` and polls at the times it asks for until done.
    fn frame_into(&mut self, t: Target) -> FrameStats {
        let due = self
            .r
            .render(&mut self.gpu, &mut self.mem, &mut self.clock, t)
            .expect("render")
            .expect("something to render");
        self.clock.set(due);
        loop {
            match self.r.poll(&mut self.gpu, &mut self.mem, &mut self.clock) {
                Poll::Done(s) => return s,
                Poll::Wait(at) => self.clock.set(at),
                p => panic!("{p:?}"),
            }
        }
    }

    fn frame(&mut self) -> FrameStats {
        self.frame_into(FULL)
    }

    fn px(&self, x: u32, y: u32) -> u32 {
        self.mem.px(SCREEN.at, SCREEN.stride, x, y)
    }
}

fn square(x: i32, y: i32, side: i32, paint: Paint) -> Draw {
    Draw::rect(x, y, side, side, paint)
}

#[test]
fn first_frame_draws_everything_then_nothing_until_a_change() {
    let mut g = rig(480, 640);
    g.r.set_background(Some(GREY)).unwrap();
    g.set(0, Some(square(100, 100, 200, Paint::Flat(BLUE))));
    let s = g.frame();
    assert_eq!(s.tiles, 2400);
    assert_eq!(s.lists, 2, "the background alone, and with the square");
    // Edges exact: [100, 300) both ways.
    for (x, y, want) in [
        (100, 100, BLUE),
        (299, 299, BLUE),
        (200, 150, BLUE),
        (99, 150, GREY),
        (300, 150, GREY),
        (150, 99, GREY),
        (150, 300, GREY),
        (0, 0, GREY),
        (479, 639, GREY),
    ] {
        assert_eq!(g.px(x, y), want, "({x}, {y})");
    }
    // Nothing changed: no render, not a word on the bus.
    let n = g.gpu.writes.len();
    let reads = g.gpu.status_reads;
    let r = g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL);
    assert_eq!(r, Ok(None));
    // The same quad again changes nothing either.
    g.set(0, Some(square(100, 100, 200, Paint::Flat(BLUE))));
    let r = g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL);
    assert_eq!(r, Ok(None));
    assert_eq!(g.gpu.writes.len(), n);
    assert_eq!(g.gpu.status_reads, reads);
}

#[test]
fn a_frame_after_the_first_costs_the_start_one_status_read_and_its_clear() {
    let mut g = rig(480, 640);
    // (the model's core runs at the prediction's clock: its pace, learned)
    g.r.pace = 256;
    g.r.set_background(Some(GREY)).unwrap();
    g.set(0, Some(square(100, 100, 200, Paint::Flat(BLUE))));
    g.frame();
    let n = g.gpu.writes.len();
    let reads = g.gpu.status_reads;
    g.mem.1 = 0;
    g.set(0, Some(square(108, 100, 200, Paint::Flat(BLUE))));
    let s = g.frame();
    assert_eq!(
        g.gpu.writes[n..],
        [(MBX + m3::START, 1), (MBX + reg::CLEAR, m3::RENDER_DONE)]
    );
    assert_eq!(s.reg_writes, 1);
    assert!(
        (1..=10).contains(&(g.gpu.status_reads - reads)),
        "polled from 7/8 of the learned time in steps of 1/64: {}",
        g.gpu.status_reads - reads
    );
    // Only the tiles the square left or reached: columns 12-38, rows 6-18.
    assert_eq!(s.tiles, 27 * 13);
    assert_eq!(g.gpu.tiles, s.tiles);
    // Words: the square's two objects, 2 a tile, and the one new list
    // (the square now reaches column 38 alone with the background: the
    // list for "background and square" exists already).
    assert_eq!(s.lists, 0, "both lists reused");
    // One four-corner object (22 words: the default form) and the entries.
    assert_eq!(s.mem_words, 22 + 2 * s.tiles);
    assert_eq!(g.mem.1, s.mem_words, "the count is what reached memory");
    assert_eq!(g.px(107, 150), GREY);
    assert_eq!(g.px(108, 150), BLUE);
    assert_eq!(g.px(307, 150), BLUE);
    assert_eq!(g.px(308, 150), GREY);
    assert!(
        s.predicted_us == predict_us(s.tiles, s.quads * quad_cost(None, false))
            && s.done_us >= s.predicted_us
    );
    assert_eq!(
        s.quads,
        26 * 13,
        "the square in all its tiles but the column it left"
    );
}

#[test]
fn a_clean_start_resets_the_core_and_writes_every_register_again() {
    let mut g = rig(480, 640);
    g.r.set_background(Some(GREY)).unwrap();
    g.set(0, Some(square(100, 100, 200, Paint::Flat(BLUE))));
    let first = g.frame();
    g.r.invalidate_all();
    assert_eq!(
        g.frame().reg_writes,
        1,
        "only the start: the shadow holds the rest"
    );
    let resets = g.r.core_resets();
    let n = g.gpu.writes.len();
    g.r.start_clean();
    g.r.invalidate_all();
    let clean = g.frame();
    assert_eq!(g.r.core_resets(), resets + 1);
    assert!(
        g.gpu.writes[n..].contains(&(MBX + reg::RESET, 0x111)),
        "the core reset"
    );
    assert_eq!(clean.reg_writes, first.reg_writes, "every register again");
    assert_eq!(clean.tiles, 2400);
    assert_eq!(g.px(150, 150), BLUE);
    assert_eq!(g.px(50, 50), GREY);
    // Only the one render: the next is back to the shadow's diff.
    g.r.invalidate_all();
    assert_eq!(g.frame().reg_writes, 1);
}

#[test]
fn unlisted_tiles_are_left_untouched() {
    let mut g = rig(480, 640);
    g.r.set_background(Some(GREY)).unwrap();
    g.set(0, Some(square(100, 100, 200, Paint::Flat(BLUE))));
    g.frame();
    // Something else (the 2D engine) draws far away.
    g.mem
        .fill(SCREEN.at, SCREEN.stride, (400, 600, 8, 16), 0xFFFF_00FF);
    g.mem
        .fill(SCREEN.at, SCREEN.stride, (96, 400, 8, 16), 0xFFFF_00FF);
    g.set(0, Some(square(100, 116, 200, Paint::Flat(RED))));
    g.frame();
    assert_eq!(g.px(400, 600), 0xFFFF_00FF);
    assert_eq!(g.px(100, 408), 0xFFFF_00FF);
    assert_eq!(g.px(150, 300), RED);
    assert_eq!(g.px(150, 110), GREY);
    // Told about it, the renderer draws over it again.
    g.r.invalidate(96, 400, 8, 16);
    let s = g.frame();
    assert_eq!(s.tiles, 1);
    assert_eq!(g.px(100, 408), GREY);
    assert_eq!(g.px(400, 600), 0xFFFF_00FF);
}

#[test]
fn a_sub_rectangle_target_lands_in_place_with_the_stride_kept() {
    // Version 20's T3: a 4 x 4 tile block at (0,0), (0,100), (64,100),
    // (8,100) and (1,100): exact corners, nothing outside.
    for (x, y) in [(0u16, 0u16), (0, 100), (64, 100), (8, 100), (1, 100)] {
        let mut g = rig(32, 64);
        g.mem.fill(SCREEN.at, SCREEN.stride, (0, 0, 480, 640), GREY);
        g.r.set_background(Some(BLUE)).unwrap();
        let s = g.frame_into(Target {
            picture: SCREEN,
            x,
            y,
        });
        assert_eq!(s.tiles, 16);
        let (x, y) = (u32::from(x), u32::from(y));
        assert_eq!(g.px(x, y), BLUE);
        assert_eq!(g.px(x + 31, y + 63), BLUE);
        assert_eq!(g.px(x + 32, y), GREY);
        assert_eq!(g.px(x, y + 64), GREY);
        if x > 0 {
            assert_eq!(g.px(x - 1, y), GREY);
        }
        if (x, y) != (0, 0) {
            assert_eq!(g.px(0, 0), GREY, "the picture's origin untouched");
        }
        assert_eq!(g.gpu.reg(0x65C), SCREEN.at + y * SCREEN.stride + 4 * x);
        assert_eq!(g.gpu.reg(0x660), SCREEN.stride / 4);
    }
}

#[test]
fn targets_that_dont_fit_are_refused() {
    let mut g = rig(32, 64);
    let off = |x, y| Target {
        picture: SCREEN,
        x,
        y,
    };
    for t in [off(449, 0), off(0, 577)] {
        assert_eq!(
            g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, t),
            Err(Error::BadTarget)
        );
    }
    let mut pool = Pool::new(POOL);
    assert!(
        Renderer::new(&mut pool, 30, 64).is_none(),
        "not whole tiles"
    );
    assert!(Renderer::new(&mut pool, 32, 60).is_none());
    assert!(Renderer::new(&mut pool, 0, 64).is_none());
    assert!(
        Renderer::new(&mut pool, 1032, 16).is_none(),
        "128 columns at most"
    );
    assert!(Renderer::new(&mut pool, 480, 640).is_some());
    assert!(Renderer::new(&mut pool, 640, 480).is_some(), "landscape");
}

#[test]
fn double_buffered_pictures_each_get_the_changes_they_missed() {
    let mut g = rig(480, 640);
    let pic = [Picture::bench32(0), Picture::bench32(1)];
    let into = |n: usize| Target {
        picture: pic[n],
        x: 0,
        y: 0,
    };
    let px = |g: &Rig, n: usize, x, y| g.mem.px(pic[n].at, pic[n].stride, x, y);
    g.r.set_background(Some(GREY)).unwrap();
    assert_eq!(g.frame_into(into(0)).tiles, 2400);
    assert_eq!(g.frame_into(into(1)).tiles, 2400, "never drawn: all of it");
    g.set(0, Some(square(0, 0, 8, Paint::Flat(RED))));
    assert_eq!(g.frame_into(into(0)).tiles, 1);
    g.set(1, Some(square(8, 0, 8, Paint::Flat(BLUE))));
    assert_eq!(g.frame_into(into(0)).tiles, 1, "the same picture again");
    // Picture 1 missed both.
    assert_eq!(g.frame_into(into(1)).tiles, 2);
    assert_eq!((px(&g, 1, 0, 0), px(&g, 1, 8, 0)), (RED, BLUE));
    g.set(0, None);
    assert_eq!(g.frame_into(into(0)).tiles, 1);
    assert_eq!(px(&g, 0, 0, 0), GREY);
    assert_eq!(g.frame_into(into(1)).tiles, 1, "the removal it missed");
    assert_eq!(px(&g, 1, 0, 0), GREY);
    assert_eq!(px(&g, 1, 8, 0), BLUE);
}

#[test]
fn gouraud_corners_and_middle() {
    let mut g = rig(480, 640);
    let c = [0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0xFFFF_FFFF];
    g.set(0, Some(square(100, 100, 256, Paint::Gouraud(c))));
    g.frame();
    let near = |a: u32, b: u32| {
        (0..4).all(|i| ((a >> (8 * i)) & 0xFF).abs_diff((b >> (8 * i)) & 0xFF) <= 4)
    };
    assert!(near(g.px(100, 100), c[0]), "{:08x}", g.px(100, 100));
    assert!(near(g.px(355, 100), c[1]), "{:08x}", g.px(355, 100));
    assert!(near(g.px(355, 355), c[2]), "{:08x}", g.px(355, 355));
    assert!(near(g.px(100, 355), c[3]), "{:08x}", g.px(100, 355));
    // Flat is the first vertex's colour.
    g.set(0, Some(square(100, 100, 256, Paint::Flat(c[1]))));
    g.frame();
    assert_eq!(g.px(300, 300), c[1]);
}

#[test]
fn reversed_tiles_draw_the_same_picture_and_list_every_tile() {
    // Gouraud under a textured quad whose corner sits mid-tile (run GC2K's
    // scene, smaller): rendered whole in row order, then reversed.
    let mut g = rig(480, 640);
    let tex = columns(&mut g);
    let c = [0xFF00_0000, 0xFFFF_FFFF, 0xFF10_20A0, 0xFFFF_E000];
    g.set(0, Some(Draw::rect(0, 0, 480, 640, Paint::Gouraud(c))));
    g.set(1, Some(Draw::rect(43, 45, 400, 560, Paint::texture(tex))));
    let fwd = g.frame();
    let words = |g: &Rig| -> Vec<u32> {
        (0..480 * 640)
            .map(|i| g.mem.px(SCREEN.at, SCREEN.stride, i % 480, i / 480))
            .collect()
    };
    let a = words(&g);
    g.r.set_tiles_reversed(true);
    g.r.invalidate_all();
    let rev = g.frame();
    assert_eq!(words(&g), a);
    assert_eq!(rev.tiles, fwd.tiles);
    assert_eq!(rev.tiles, 60 * 40);
    // Columns reversed (rows still from the top): the same again.
    g.r.set_tile_order(TileOrder::ColumnsReversed);
    g.r.invalidate_all();
    let cols = g.frame();
    assert_eq!(words(&g), a);
    assert_eq!(cols.tiles, 60 * 40);
    // Back to row order: the same again.
    g.r.set_tiles_reversed(false);
    g.r.invalidate_all();
    g.frame();
    assert_eq!(words(&g), a);
}

/// An 8 x 8 RGB565 texture whose column `x` is colour `x`.
fn columns(g: &mut Rig) -> Texture {
    let texels: Vec<u16> = (0..64).map(|i| ((i % 8) as u16 + 1) * 0x0841).collect();
    upload(&mut g.pool, &mut g.mem, 0, format::RGB565, &texels).expect("upload")
}

fn column_colour(x: u32) -> u32 {
    let t = (x + 1) * 0x0841;
    let (r, gg, b) = (t >> 11, (t >> 5) & 63, t & 31);
    0xFF00_0000 | (r << 3 | r >> 2) << 16 | (gg << 2 | gg >> 4) << 8 | (b << 3 | b >> 2)
}

#[test]
fn textured_quads_sample_twiddled_texels_exactly() {
    // Version 21's checker: 8 x 8 texels over 64 x 64 pixels, texel
    // boundaries every 8 pixels.
    let mut g = rig(480, 640);
    let mut texels = [0u16; 64];
    for (i, t) in texels.iter_mut().enumerate() {
        let (x, y) = (i % 8, i / 8);
        *t = if (x + y) % 2 == 0 { 0xF800 } else { 0x001F };
    }
    texels[7] = 0x07E0; // texel (7, 0) green
    let tex = upload(&mut g.pool, &mut g.mem, 0, format::RGB565, &texels).unwrap();
    assert_eq!(tex.at % 128, 0);
    g.set(0, Some(square(100, 100, 64, Paint::texture(tex))));
    g.frame();
    assert_eq!(g.px(100, 100), RED);
    assert_eq!(g.px(107, 107), RED);
    assert_eq!(g.px(108, 100), BLUE);
    assert_eq!(g.px(100, 108), BLUE);
    assert_eq!(g.px(156, 100), 0xFF00_FF00);
    assert_eq!(g.px(163, 107), 0xFF00_FF00);
    assert_eq!(g.px(163, 108), RED, "texel (7, 1)");
    assert_eq!(g.px(164, 100), 0xFF00_0000, "the background past it");
}

#[test]
fn address_modes_wrap_mirror_and_clamp() {
    // u from 0 to 2 over 128 pixels: 8 pixels a texel. Version 22: past 1,
    // wrap repeats, mirror reflects, clamp holds the edge texel.
    for (mode, after_edge, near_end) in [
        (address::WRAP, 0, 7),
        (address::MIRROR, 7, 0),
        (address::CLAMP, 7, 7),
    ] {
        let mut g = rig(480, 640);
        let tex = columns(&mut g).with_modes(mode, address::CLAMP);
        let uv = [(0, 0), (2 * UV_ONE, 0), (2 * UV_ONE, UV_ONE), (0, UV_ONE)];
        g.set(
            0,
            Some(Draw::rect(
                0,
                0,
                128,
                64,
                Paint::Texture {
                    tex,
                    uv,
                    tint: 0xFFFF_FFFF,
                },
            )),
        );
        g.frame();
        assert_eq!(g.px(4, 10), column_colour(0));
        assert_eq!(g.px(60, 10), column_colour(7));
        assert_eq!(g.px(68, 10), column_colour(after_edge), "mode {mode}");
        assert_eq!(g.px(124, 10), column_colour(near_end), "mode {mode}");
    }
}

#[test]
fn alpha_blends_as_measured() {
    // Version 23: a flat square at alpha 0x80 over red, source alpha /
    // inverse: 0xBF7F007F; an ARGB4444 texture at alpha 8/15: 0xBF770087.
    let mut g = rig(480, 640);
    g.r.set_background(Some(RED)).unwrap();
    g.set(
        0,
        Some(square(100, 100, 200, Paint::Flat(0x8000_00FF)).over()),
    );
    let tex = upload(&mut g.pool, &mut g.mem, 0, format::ARGB4444, &[0x800F; 64]).unwrap();
    g.set(1, Some(square(320, 100, 64, Paint::texture(tex)).over()));
    g.frame();
    assert_eq!(g.px(200, 200), 0xBF7F_007F);
    assert_eq!(g.px(350, 130), 0xBF77_0087);
    // Additive (one, one): red + blue (version 21).
    g.set(
        0,
        Some(Draw {
            blend: Some((factor::ONE, factor::ONE)),
            ..square(100, 100, 200, Paint::Flat(BLUE))
        }),
    );
    g.frame();
    assert_eq!(g.px(200, 200), 0xFFFF_00FF);
}

#[test]
fn depth_larger_z_is_nearer() {
    // Version 23's T7b and rp-mbx3d-api run 2, through the API: red at 0.5
    // writing depth, blue at 0.3 or 0.8 with "greater".
    let z = |tenths: u32| (tenths * 65536 / 10) as u16;
    let red = |z0| {
        square(100, 100, 200, Paint::Flat(RED)).with_depth(Depth {
            mode: depth::ALWAYS,
            write: true,
            z: z0,
        })
    };
    let blue = |mode, z0| {
        square(200, 200, 200, Paint::Flat(BLUE)).with_depth(Depth {
            mode,
            write: true,
            z: z0,
        })
    };
    for (mode, zb, overlap, alone) in [
        (depth::GREATER, 8, BLUE, BLUE),
        (depth::GREATER, 3, RED, BLUE),
        (depth::GEQUAL, 3, RED, BLUE),
    ] {
        let mut g = rig(480, 640);
        g.r.set_background(Some(GREY)).unwrap();
        g.set(0, Some(red(z(5))));
        g.set(1, Some(blue(mode, z(zb))));
        g.frame();
        assert_eq!(g.px(250, 250), overlap, "mode {mode} z 0.{zb}");
        assert_eq!(g.px(350, 350), alone, "mode {mode} z 0.{zb}");
        assert_eq!(g.px(150, 150), RED);
    }
}

#[test]
fn the_overlay_is_an_alpha_0_slot_quad_over_the_scene_listed_last_and_redraws_nothing() {
    // R121 (gpubench-0239, -0241): an alpha-0 full-screen quad blended over
    // the scene, with the underlay, cures divide 1's write-out fault into
    // SDRAM with the display on. The renderer's overlay must be that very
    // object (the full-screen rect a slot holds, drawn over), listed last
    // in every tile, after the underlay and the scene; the picture must
    // not change; switching it must redraw nothing by itself; its cost
    // must count in the prediction.
    let mut g = rig(480, 640);
    g.set(0, Some(square(40, 40, 200, Paint::Flat(BLUE))));
    g.set(1, Some(square(300, 400, 120, Paint::Flat(RED))));
    let sample = |g: &Rig| -> Vec<u32> {
        (0..640)
            .step_by(7)
            .flat_map(|y| (0..480).step_by(5).map(move |x| (x, y)))
            .map(|(x, y)| g.px(x, y))
            .collect()
    };
    let plain = g.frame();
    let want = sample(&g);
    g.r.set_overlay(true).unwrap();
    assert!(g.r.overlay());
    let r = g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL);
    assert_eq!(
        r,
        Ok(None),
        "switching the overlay on redraws nothing by itself"
    );
    g.r.set_underlay(true).unwrap();
    g.r.invalidate_all();
    let on = g.frame();
    assert_eq!(sample(&g), want, "the same picture");
    assert_eq!(on.tiles, plain.tiles);
    assert!(
        on.predicted_us > plain.predicted_us,
        "the overlay's blend counts: {} against {}",
        on.predicted_us,
        plain.predicted_us
    );
    let base = rp_vram_map::PARAMS.at;
    let load = |m: &Mem, at: u32| -> Vec<u32> {
        (0..SLOT_WORDS as u32)
            .map(|w| m.load(at as usize + 4 * w as usize).unwrap())
            .collect()
    };
    let over = load(&g.mem, base + OVER_AT);
    // The object a slot holds for the same rect drawn over, word for word.
    let mut s = rig(480, 640);
    s.set(5, Some(Draw::rect(0, 0, 480, 640, Paint::Flat(0)).over()));
    let _ = s.frame();
    let slot = load(&s.mem, base + SLOTS_AT + 5 * SLOT_BYTES);
    let n = slot.iter().rposition(|&w| w != 0).map_or(0, |k| k + 1);
    assert!(n > 0);
    assert_eq!(
        over[..n],
        slot[..n],
        "the overlay is a full-screen slot quad, drawn over"
    );
    // A tile's list: the background, the underlay, the scene, the overlay,
    // the end (the arena's first list is the first tile's: the background
    // alone with the two extra objects).
    let lists = (base + ARENA_AT) as usize;
    let words: Vec<u32> = (0..8).map(|i| g.mem.load(lists + 4 * i).unwrap()).collect();
    let end = words
        .iter()
        .position(|&w| w == m3::END)
        .expect("an end word");
    assert_eq!(words[0] & 0x001F_FFFF, BG_AT / 4, "the background first");
    assert_eq!(words[1] & 0x001F_FFFF, UNDER_AT / 4, "the underlay second");
    assert!(
        (OVER_AT / 4..ARENA_AT / 4).contains(&(words[end - 1] & 0x001F_FFFF)),
        "the overlay last"
    );
    // Without a background the overlay is still listed (the underlay
    // isn't: it is the background's colour).
    g.r.set_background(None).unwrap();
    g.r.invalidate_all();
    let _ = g.frame();
    let first = g.mem.load(lists).unwrap();
    assert_eq!(
        first & 0x001F_FFFF,
        OVER_AT / 4,
        "the overlay alone in an empty tile"
    );
    // Off again: nothing redrawn, and no overlay listed.
    g.r.set_overlay(false).unwrap();
    assert!(!g.r.overlay());
    let r = g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL);
    assert_eq!(r, Ok(None), "switching it off redraws nothing by itself");
    g.r.invalidate_all();
    let _ = g.frame();
    let first = g.mem.load(lists).unwrap();
    assert_ne!(
        first & 0x001F_FFFF,
        OVER_AT / 4,
        "no overlay listed when off"
    );
}

#[test]
fn the_underlay_is_a_full_screen_slot_quad_under_the_scene_and_changes_no_pixel() {
    // R118 (gpubench-0230): a full-screen quad of the background's colour
    // under the scene cures divide 1's last-rows fault into SDRAM. The
    // renderer's underlay must be that very object (a full-screen rect in
    // a slot), listed right after the background in every tile, and the
    // picture must not change.
    let mut g = rig(480, 640);
    g.set(0, Some(square(40, 40, 200, Paint::Flat(BLUE))));
    g.set(1, Some(square(300, 400, 120, Paint::Flat(RED))));
    let sample = |g: &Rig| -> Vec<u32> {
        (0..640)
            .step_by(7)
            .flat_map(|y| (0..480).step_by(5).map(move |x| (x, y)))
            .map(|(x, y)| g.px(x, y))
            .collect()
    };
    let _ = g.frame();
    let want = sample(&g);
    g.r.set_underlay(true).unwrap();
    assert!(g.r.underlay());
    let r = g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL);
    assert_eq!(
        r,
        Ok(None),
        "switching the underlay redraws nothing by itself"
    );
    g.r.invalidate_all();
    let on = g.frame();
    assert_eq!(sample(&g), want, "the same picture");
    let base = rp_vram_map::PARAMS.at;
    let under: Vec<u32> = (0..SLOT_WORDS as u32)
        .map(|w| {
            g.mem
                .load((base + UNDER_AT) as usize + 4 * w as usize)
                .unwrap()
        })
        .collect();
    // The object a slot holds for the same rect, word for word.
    let mut s = rig(480, 640);
    s.set(
        5,
        Some(Draw::rect(0, 0, 480, 640, Paint::Flat(0xFF00_0000))),
    );
    let _ = s.frame();
    let slot: Vec<u32> = (0..SLOT_WORDS as u32)
        .map(|w| {
            s.mem
                .load((base + SLOTS_AT + 5 * SLOT_BYTES) as usize + 4 * w as usize)
                .unwrap()
        })
        .collect();
    let n = slot.iter().rposition(|&w| w != 0).map_or(0, |k| k + 1);
    assert!(n > 0);
    assert_eq!(
        under[..n],
        slot[..n],
        "the underlay is a full-screen slot quad"
    );
    // Every tile's list: the background, the underlay, then the scene.
    let lists = (base + ARENA_AT) as usize;
    let first = g.mem.load(lists).unwrap();
    let second = g.mem.load(lists + 4).unwrap();
    assert_eq!(first & 0x001F_FFFF, BG_AT / 4, "the background first");
    assert_eq!(second & 0x001F_FFFF, UNDER_AT / 4, "the underlay second");
    g.r.set_underlay(false).unwrap();
    g.r.invalidate_all();
    let off = g.frame();
    assert_eq!(sample(&g), want);
    assert_eq!(on.tiles, off.tiles, "every tile drawn again each time");
    assert_eq!(on.lists, off.lists, "the same lists");
    let first_off = g.mem.load(lists + 4).unwrap();
    assert_ne!(
        first_off & 0x001F_FFFF,
        UNDER_AT / 4,
        "no underlay listed when off"
    );
}

#[test]
fn depth_needs_something_to_write_it_first() {
    // Run 1 on the device: with the background not writing depth, "greater"
    // failed wherever only the background was under it (a tile's depth
    // isn't cleared). The background writes depth now; without one, a
    // quad must.
    let mut g = rig(480, 640);
    g.r.set_background(None).unwrap();
    let d = |mode, write, z| Depth { mode, write, z };
    let under = |write| square(0, 0, 480, Paint::Flat(GREY)).with_depth(d(depth::ALWAYS, write, 0));
    let blue = square(100, 100, 100, Paint::Flat(BLUE)).with_depth(d(depth::GREATER, true, 40_000));
    g.set(0, Some(under(false)));
    g.set(1, Some(blue));
    g.frame();
    assert_eq!(g.px(150, 150), GREY, "nothing wrote depth: greater fails");
    g.set(0, Some(under(true)));
    g.frame();
    assert_eq!(g.px(150, 150), BLUE);
}

#[test]
fn no_quad_sets_a_tsp_bit_that_hangs_the_core() {
    // TSP bits 16 and 19 hung the device's core (versions 21-22): no
    // combination of paint, blend and depth may set them.
    let tex = Texture {
        at: 0x0094_0000,
        code: 0,
        format: format::ARGB4444 as u8,
        u_mode: 0,
        v_mode: 0,
        linear: false,
        levels: 1,
        alpha32: false,
        rows: false,
        taller: 0,
    };
    let paints = [
        Paint::Flat(RED),
        Paint::Gouraud([RED; 4]),
        Paint::texture(tex),
    ];
    let mut seen = 0;
    for paint in paints {
        for blend in core::iter::once(None).chain((0..64).map(|k| Some((k >> 3, k & 7)))) {
            for d in core::iter::once(None).chain((0..16).map(|k| {
                Some(Depth {
                    mode: k & 7,
                    write: k >= 8,
                    z: 1,
                })
            })) {
                let (w, n, kind) = encode(
                    &Draw {
                        blend,
                        depth: d,
                        ..square(0, 0, 8, paint)
                    },
                    Objects::Triangles,
                    false,
                    0,
                );
                let (tsp_at, words) = match kind {
                    Kind::Textured => (4, tex::WORDS),
                    _ => (1, m3::TRIANGLE_WORDS),
                };
                for t in [tsp_at, words + tsp_at] {
                    assert_eq!(w[t] & (1 << 16 | 1 << 19), 0, "{:08x}", w[t]);
                }
                assert_eq!(n, 2 * words);
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 3 * 65 * 17);
}

#[test]
fn a_hung_render_is_recovered_and_the_next_frame_redraws_everything() {
    let mut g = rig(480, 640);
    g.r.set_background(Some(GREY)).unwrap();
    g.frame();
    g.set(0, Some(square(100, 100, 8, Paint::Flat(BLUE))));
    g.gpu.hang_next = true;
    let due =
        g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL)
            .unwrap()
            .unwrap();
    g.clock.set(due);
    let mut recovered = false;
    for _ in 0..5000 {
        match g.r.poll(&mut g.gpu, &mut g.mem, &mut g.clock) {
            Poll::Wait(t) => g.clock.set(t),
            Poll::Recovered => {
                recovered = true;
                break;
            }
            p => panic!("{p:?}"),
        }
    }
    assert!(recovered);
    assert!(!g.gpu.hung(), "reset");
    assert_eq!(g.r.core_resets(), 2, "set-up, then the recovery");
    assert!(!g.r.busy());
    let s = g.frame();
    assert_eq!(s.tiles, 2400);
    assert_eq!(g.px(104, 104), BLUE);
}

/// Audit C53: a hang that a core reset alone doesn't clear (the TA path's
/// two-unit hang on the X51v, rp-glesfeat M2: the control drew 0 of 3
/// after the reset, 3 of 3 with the 3D clock off and on first) is
/// recovered: the clock cycled before the reset, the next frame drawn.
#[test]
fn a_hang_a_reset_alone_keeps_is_recovered_by_cycling_the_3d_clock() {
    let mut g = rig(480, 640);
    g.r.set_background(Some(GREY)).unwrap();
    g.frame();
    g.set(0, Some(square(100, 100, 8, Paint::Flat(BLUE))));
    g.gpu.hang_next = true;
    g.gpu.hang_needs_clock = true;
    let due =
        g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL)
            .unwrap()
            .unwrap();
    g.clock.set(due);
    let mut recovered = false;
    for _ in 0..5000 {
        match g.r.poll(&mut g.gpu, &mut g.mem, &mut g.clock) {
            Poll::Wait(t) => g.clock.set(t),
            Poll::Recovered => {
                recovered = true;
                break;
            }
            p => panic!("{p:?}"),
        }
    }
    assert!(recovered);
    assert!(!g.gpu.hung(), "the clock cycled, then the reset");
    // The clock went off then on, ahead of the core's reset.
    let w = &g.gpu.writes;
    let reset = w
        .iter()
        .rposition(|x| *x == (MBX + reg::RESET, 0x111))
        .unwrap();
    let off = w[..reset]
        .iter()
        .rposition(|x| x.0 == MBXCLK && x.1 & 3 == 1)
        .unwrap();
    assert!(w[off..reset].iter().any(|x| x.0 == MBXCLK && x.1 & 3 == 2));
    let s = g.frame();
    assert_eq!(s.tiles, 2400);
    assert_eq!(g.px(104, 104), BLUE);
}

#[test]
fn the_3d_clock_is_on_for_work_and_off_when_idle() {
    let mut g = rig(480, 640);
    assert_eq!(g.gpu.read32(MBXCLK), 0x5);
    g.frame();
    assert_eq!(g.gpu.read32(MBXCLK), 0x6, "on for the render");
    let now = g.clock.0.get();
    assert!(!g.r.idle(&mut g.gpu, now + 1_000));
    let due = g.r.idle_due().unwrap();
    assert!(g.r.idle(&mut g.gpu, due));
    assert_eq!(g.gpu.read32(MBXCLK), 0x5, "off after 100 ms idle");
    // Back on and drawing, nothing set up again (T9: the core keeps its
    // state across the clock off).
    let inits = |g: &Rig| g.gpu.writes.iter().filter(|w| w.0 == MBX + 0x838).count();
    let before = inits(&g);
    g.clock.set(due);
    g.set(0, Some(square(0, 0, 8, Paint::Flat(BLUE))));
    let s = g.frame();
    assert_eq!(inits(&g), before);
    assert_eq!(s.reg_writes, 1, "the start alone");
    assert_eq!(g.px(0, 0), BLUE);
}

#[test]
fn changes_wait_while_a_render_is_in_flight() {
    let mut g = rig(480, 640);
    g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL)
        .unwrap()
        .unwrap();
    let d = square(0, 0, 8, Paint::Flat(BLUE));
    assert_eq!(g.r.set(&mut g.mem, 0, Some(&d)), Err(Error::Busy));
    assert_eq!(g.r.set_background(None), Err(Error::Busy));
    assert_eq!(
        g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL),
        Err(Error::Busy)
    );
    assert_eq!(
        g.r.set(&mut g.mem, MAX_SLOTS, Some(&d)),
        Err(Error::Busy),
        "busy first"
    );
}

#[test]
fn slots_draw_in_order_and_out_of_range_is_refused() {
    let mut g = rig(480, 640);
    let d = square(0, 0, 8, Paint::Flat(BLUE));
    assert_eq!(
        g.r.set(&mut g.mem, MAX_SLOTS, Some(&d)),
        Err(Error::BadSlot)
    );
    // All 64 slots: a diagonal of small squares, then one over them all.
    for s in 0..MAX_SLOTS {
        let k = s as i32;
        g.set(
            s,
            Some(square(
                7 * k,
                9 * k,
                6,
                Paint::Flat(0xFF00_0000 | (s as u32 + 1)),
            )),
        );
    }
    g.frame();
    for s in 0..MAX_SLOTS as u32 {
        assert_eq!(
            g.px(7 * s + 2, 9 * s + 2),
            0xFF00_0000 | (s + 1),
            "slot {s}"
        );
    }
    g.set(63, Some(square(0, 0, 480, Paint::Flat(RED))));
    g.frame();
    assert_eq!(g.px(2, 2), RED, "the highest slot is on top");
}

#[test]
fn without_a_background_uncovered_pixels_come_out_white() {
    // The core writes whole tiles from its own buffer: the scene must
    // cover what it renders (measured: uncovered pixels white).
    let mut g = rig(480, 640);
    g.r.set_background(None).unwrap();
    g.set(0, Some(square(0, 0, 4, Paint::Flat(BLUE))));
    g.frame();
    assert_eq!(g.px(1, 1), BLUE);
    assert_eq!(g.px(6, 1), 0xFFFF_FFFF);
}

#[test]
fn lists_are_reclaimed_between_frames_and_too_much_is_refused() {
    // The smallest parameter memory the renderer accepts: lists for one
    // frame of a few quads at a time.
    let small = Region {
        name: "small",
        at: rp_vram_map::PARAMS.at,
        size: ARENA_AT + 4 * LIST_MAX as u32,
        align: 0x1000,
    };
    let m = memory();
    let mut clock = SimClock::default();
    let mut pool = Pool::new(POOL);
    let mut r = Renderer::new_in(&mut pool, 480, 640, small, rp_vram_map::PM_TABLE).unwrap();
    let mut mem = Mem::new(m.clone());
    let mut gpu = Gpu::new(m, &clock);
    let frame = |r: &mut Renderer, mem: &mut Mem, gpu: &mut Gpu, clock: &mut SimClock| {
        let due = r.render(gpu, mem, clock, FULL)?.unwrap();
        clock.set(due);
        loop {
            match r.poll(gpu, mem, clock) {
                Poll::Done(_) => return Ok(()),
                Poll::Wait(t) => clock.set(t),
                p => panic!("{p:?}"),
            }
        }
    };
    // A square moving, a flat one turning textured and back: lists keep
    // being written, and are reclaimed.
    let tex = upload(&mut pool, &mut mem, 0, format::RGB565, &[0xF800; 64]).unwrap();
    for k in 0..40 {
        let paint = if k % 2 == 0 {
            Paint::Flat(BLUE)
        } else {
            Paint::texture(tex)
        };
        r.set(&mut mem, 0, Some(&square(8 * k, 16 * k, 8, paint)))
            .unwrap();
        r.set(
            &mut mem,
            1,
            Some(&square(400 - 8 * k, 16 * k, 8, Paint::Flat(RED))),
        )
        .unwrap();
        frame(&mut r, &mut mem, &mut gpu, &mut clock).expect("fits");
        let px = |x: i32, y: i32| mem.px(SCREEN.at, SCREEN.stride, x as u32, y as u32);
        assert_eq!(
            px(8 * k + 1, 16 * k + 1),
            if k % 2 == 0 { BLUE } else { RED }
        );
        assert_eq!(px(400 - 8 * k + 1, 16 * k + 1), RED);
    }
    // 64 squares in tiles of their own: 65 lists don't fit.
    for s in 0..MAX_SLOTS {
        let k = s as i32;
        r.set(
            &mut mem,
            s,
            Some(&square(8 * k % 480, 16 * (k / 8), 8, Paint::Flat(BLUE))),
        )
        .unwrap();
    }
    assert_eq!(
        frame(&mut r, &mut mem, &mut gpu, &mut clock),
        Err(Error::TooComplex)
    );
    // With a spill region (R116: lists on die, SDRAM behind them): the
    // parameter memory moves there once, the frame is drawn, every square
    // in place, and the next frame stays there.
    let big = Region {
        name: "spill",
        at: rp_vram_map::PARAMS.at + 0x8_0000,
        size: 0x8_0000,
        align: 0x1000,
    };
    assert_eq!(r.set_spill(Some(small)), Ok(()));
    r.set_spill(Some(big)).unwrap();
    frame(&mut r, &mut mem, &mut gpu, &mut clock).expect("spilled and drawn");
    assert_eq!((r.spills(), r.params().at), (1, big.at));
    for s in 0..MAX_SLOTS as u32 {
        let (x, y) = (8 * s % 480, 16 * (s / 8));
        assert_eq!(
            mem.px(SCREEN.at, SCREEN.stride, x + 1, y + 1),
            BLUE,
            "square {s}"
        );
    }
    r.set(&mut mem, 0, Some(&square(0, 0, 8, Paint::Flat(RED))))
        .unwrap();
    frame(&mut r, &mut mem, &mut gpu, &mut clock).expect("drawn");
    assert_eq!(mem.px(SCREEN.at, SCREEN.stride, 1, 1), RED);
    assert_eq!(r.spills(), 1, "moved once");
    // A spill region too small for the objects is refused.
    let tiny = Region { size: 64, ..big };
    assert_eq!(r.set_spill(Some(tiny)), Err(Error::BadTarget));
}

#[test]
fn textures_come_from_the_pool_and_go_back() {
    let mut g = rig(480, 640);
    let free = g.pool.free_bytes();
    assert!(upload(&mut g.pool, &mut g.mem, 0, format::RGB565, &[0; 63]).is_none());
    assert!(
        upload(&mut g.pool, &mut g.mem, 0, 1, &[0; 64]).is_none(),
        "undecoded format"
    );
    assert!(upload(&mut g.pool, &mut g.mem, 8, format::RGB565, &[0; 64]).is_none());
    let t = upload(&mut g.pool, &mut g.mem, 1, format::ARGB1555, &[0; 256]).unwrap();
    assert_eq!(t.bytes(), 512);
    assert!(t.has_alpha());
    assert_eq!(t.words()[2], TEX2_ALPHA);
    assert_eq!(
        t.with_modes(address::WRAP, address::MIRROR).words()[0] >> 28,
        0b0001
    );
    assert_eq!(g.pool.free_bytes(), free - 512);
    assert!(release(&mut g.pool, t));
    assert_eq!(g.pool.free_bytes(), free);
    let regions = 2400 * 8;
    let r = core::mem::replace(&mut g.r, Renderer::new(&mut g.pool, 8, 16).unwrap());
    let before = g.pool.free_bytes();
    assert!(r.release(&mut g.pool));
    assert_eq!(g.pool.free_bytes(), before + regions);
}

#[test]
fn untwiddle_inverts_twiddle() {
    for i in 0..4096 {
        let (x, y) = untwiddle(i);
        assert_eq!(tex::twiddle(x, y), i);
    }
}

#[test]
fn the_set_up_is_the_proven_sequence() {
    // Clock on, reset, the memory manager's six pairs (`0x838` last), then
    // Dell's fourteen pairs, the target, the start (versions 19-23).
    let mut g = rig(480, 640);
    g.frame();
    let w: Vec<usize> = g
        .gpu
        .writes
        .iter()
        .map(|w| w.0)
        .filter(|&o| {
            o == MBXCLK || (MBX + 0x600..MBX + 0x900).contains(&o) || o == MBX + reg::RESET
        })
        .collect();
    let mbx = |o: &[usize]| o.iter().map(|o| MBX + o).collect::<Vec<_>>();
    let mut want = std::vec![MBXCLK, MBX + reg::RESET, MBX + reg::RESET];
    want.extend(mbx(&[0x824, 0x828, 0x82C, 0x83C, 0x6D8, 0x838]));
    want.extend(mbx(&[
        0x608, 0x60C, 0x610, 0x644, 0x650, 0x654, 0x658, 0x660, 0x6D8, 0x61C, 0x614, 0x618, 0x648,
        0x6DC, 0x65C, 0x680,
    ]));
    assert_eq!(w, want);
}

#[test]
fn the_prediction_fits_run_2s_exact_times() {
    // rp-mbx3d-api run 2 (local/rp-mbx3d-api-run2.txt): tiles, flat,
    // textured and blended quads summed over the tiles, the exact time.
    let flat = quad_cost(None, false);
    // Run 2's textured quads: 8 x 8 textures shown 8x (0.125 texels a
    // pixel).
    let textured = quad_cost(Some(2), false);
    let blended = quad_cost(None, true);
    for (tiles, cost, exact) in [
        (1, flat, 15),
        (16, 0, 93),
        (2400, 0, 12_521),
        (100, 100 * flat, 559),
        (600, 600 * flat, 3_323),
        (325, 416 * flat, 1_888),
        (2400, 512 * flat, 12_683),
        (32, 64 * flat, 218),
        (2400, 285 * textured, 12_813),
        (338, 338 * blended, 3_387),
        (2400, 378 * blended, 14_342),
    ] {
        let p = predict_us(tiles, cost);
        // 6%, or 25 us on the smallest frames (the start's own spread).
        assert!(
            p.abs_diff(exact) * 100 <= exact * 6 || p.abs_diff(exact) <= 25,
            "{tiles} tiles: {p} vs {exact}"
        );
    }
}

#[test]
fn the_prediction_fits_the_gates_limits_run() {
    // rp-gpubench run LIM (X51v, 2026-10-24, local/rp-gpubench-runLIM.txt):
    // a 16-bit target at Windows Mobile's clock, 2400 tiles, the median of
    // 3 renders (quality audit C20).
    let q = quad_cost;
    for (what, cost, exact) in [
        ("63 flat 64 x 64 quads", 2016 * q(None, false), 12_519),
        (
            "63 textured 64 x 64 quads, 1:1",
            2016 * q(Some(16), false),
            23_679,
        ),
        ("8 translucent layers", 8 * 2400 * q(None, true), 111_917),
        ("32 translucent layers", 32 * 2400 * q(None, true), 410_218),
        (
            "a 64 texture over the screen",
            2400 * q(Some(2), false),
            15_637,
        ),
        (
            "a 128 texture over the screen",
            2400 * q(Some(4), false),
            17_531,
        ),
        (
            "a 256 texture over the screen",
            2400 * q(Some(8), false),
            20_343,
        ),
        (
            "a 512 texture over the screen",
            2400 * q(Some(17), false),
            25_098,
        ),
        (
            "a 1024 texture over the screen",
            2400 * q(Some(34), false),
            30_203,
        ),
    ] {
        let p = predict_us(2400, cost);
        assert!(
            p.abs_diff(exact) * 100 <= exact * 6,
            "{what}: {p} vs {exact}"
        );
    }
}

#[test]
fn texels_a_pixel_follow_the_quads_size_and_its_textures_span() {
    let t = Texture {
        at: 0,
        code: 4, // 128 texels a side
        format: format::RGB565 as u8,
        u_mode: address::CLAMP as u8,
        v_mode: address::CLAMP as u8,
        linear: false,
        levels: 1,
        alpha32: false,
        rows: false,
        taller: 0,
    };
    let full = [(0, 0), (UV_ONE, 0), (UV_ONE, UV_ONE), (0, UV_ONE)];
    let at = |w, h, uv| {
        texels16(&Draw::rect(
            0,
            0,
            w,
            h,
            Paint::Texture {
                tex: t,
                uv,
                tint: 0xFFFF_FFFF,
            },
        ))
    };
    assert_eq!(at(128, 128, full), Some(16), "1:1");
    assert_eq!(at(64, 64, full), Some(32), "shrunk 2:1");
    assert_eq!(at(200, 260, full), Some(10), "W5's cards: 0.64");
    assert_eq!(at(128, 64, full), Some(32), "the more-sampled axis");
    let twice = [(0, 0), (2 * UV_ONE, 0), (2 * UV_ONE, UV_ONE), (0, UV_ONE)];
    assert_eq!(at(128, 128, twice), Some(32), "wrapped twice across");
    assert_eq!(at(0, 128, full), None, "no size");
    assert_eq!(texels16(&Draw::rect(0, 0, 8, 8, Paint::Flat(0))), None);
    // The table's edges: each band's first value, and the far end.
    for (r, want) in [
        (0, 5),
        (2, 5),
        (3, 8),
        (6, 13),
        (12, 21),
        (24, 30),
        (48, 38),
        (u32::MAX, 38),
    ] {
        assert_eq!(quad_cost(Some(r), false), want, "{r}");
        assert_eq!(quad_cost(Some(r), true), want + 13, "{r} translucent");
    }
    assert_eq!(quad_cost(None, false), 1);
    assert_eq!(quad_cost(None, true), 21);
}

#[test]
fn every_depth_and_alpha_mode_is_accepted_and_only_those() {
    // rp-glesfeat (2026-10-18): all eight behave; version 23's "less"
    // failure was the depth mode written into the alpha-test bits.
    let mut g = rig(480, 640);
    for mode in 0..10 {
        let want = if mode <= depth::ALWAYS {
            Ok(())
        } else {
            Err(Error::Unsupported)
        };
        let d = square(0, 0, 8, Paint::Flat(BLUE)).with_depth(Depth {
            mode,
            write: true,
            z: 1,
        });
        assert_eq!(g.r.set(&mut g.mem, 0, Some(&d)), want, "depth {mode}");
        let a = square(0, 0, 8, Paint::Flat(BLUE)).with_alpha_test(AlphaTest {
            func: mode,
            reference: 1,
        });
        assert_eq!(g.r.set(&mut g.mem, 0, Some(&a)), want, "alpha {mode}");
    }
}

#[test]
fn the_depth_mode_never_reaches_the_alpha_bits() {
    // The class of 2026-10-15's mistake: the second word carries only the
    // alpha test, whatever the depth test.
    for mode in 0..8 {
        for paint in [Paint::Flat(RED), Paint::Gouraud([RED; 4])] {
            let (w, _, _) = encode(
                &square(0, 0, 8, paint).with_depth(Depth {
                    mode,
                    write: true,
                    z: 1,
                }),
                Objects::Triangles,
                false,
                0,
            );
            assert_eq!(w[0], m3::ISP_ALWAYS, "mode {mode}");
        }
    }
    let (w, _, _) = encode(
        &square(0, 0, 8, Paint::Flat(RED)).with_alpha_test(AlphaTest {
            func: depth::GREATER,
            reference: 128,
        }),
        Objects::Triangles,
        false,
        0,
    );
    assert_eq!(w[0], 0x9000_0000);
}

#[test]
fn depth_less_passes_the_smaller_z() {
    // rp-glesfeat D on the device: red at 0.5 writing, the background at 0
    // writing; blue with "less" over red where its z is smaller, never
    // over the background.
    let z = |tenths: u32| (tenths * 65536 / 10) as u16;
    let red = square(100, 100, 200, Paint::Flat(RED)).with_depth(Depth {
        mode: depth::ALWAYS,
        write: true,
        z: z(5),
    });
    for (mode, zb, overlap, alone) in [
        (depth::LESS, 3, BLUE, GREY),
        (depth::LEQUAL, 3, BLUE, GREY),
        (depth::LESS, 8, RED, GREY),
        (depth::GREATER, 8, BLUE, BLUE),
    ] {
        let mut g = rig(480, 640);
        g.r.set_background(Some(GREY)).unwrap();
        g.set(0, Some(red));
        g.set(
            1,
            Some(square(200, 200, 200, Paint::Flat(BLUE)).with_depth(Depth {
                mode,
                write: true,
                z: z(zb),
            })),
        );
        g.frame();
        assert_eq!(g.px(250, 250), overlap, "mode {mode} z 0.{zb}");
        assert_eq!(g.px(350, 350), alone, "mode {mode} z 0.{zb}");
    }
}

#[test]
fn the_alpha_test_cuts_out_pixels() {
    // rp-glesfeat A on the device: alpha 64 over grey.
    for (func, reference, drawn) in [
        (depth::ALWAYS, 0, true),
        (depth::GREATER, 128, false),
        (depth::GREATER, 32, true),
        (depth::LESS, 128, true),
        (depth::LESS, 0, false),
    ] {
        let mut g = rig(480, 640);
        g.r.set_background(Some(GREY)).unwrap();
        g.set(
            0,
            Some(
                square(100, 100, 200, Paint::Flat(0x40FF_0000))
                    .with_alpha_test(AlphaTest { func, reference }),
            ),
        );
        g.frame();
        let want = if drawn { 0x40FF_0000 } else { GREY };
        assert_eq!(g.px(200, 200), want, "func {func} ref {reference}");
    }
}

#[test]
fn clock_policies_redo_what_they_say() {
    // T9's three answers: after the clock is off and on, a full set-up, the
    // registers again, or nothing. The model keeps its state across the
    // clock (whether the device does is T9's question).
    for (policy, inits, starts_only) in [
        (ClockPolicy::SetUpAgain, 1, false),
        (ClockPolicy::RewriteRegisters, 0, false),
        (ClockPolicy::KeepAll, 0, true),
    ] {
        let mut g = rig(480, 640);
        g.r.set_clock_policy(policy);
        g.frame();
        let due = g.r.idle_due().unwrap();
        assert!(g.r.idle(&mut g.gpu, due));
        g.clock.set(due);
        let n = g.gpu.writes.len();
        let count = |g: &Rig, off| {
            g.gpu.writes[n..]
                .iter()
                .filter(|w| w.0 == MBX + off)
                .count()
        };
        g.set(0, Some(square(0, 0, 8, Paint::Flat(BLUE))));
        let s = g.frame();
        assert_eq!(count(&g, 0x838), inits, "{policy:?}");
        assert_eq!(
            s.reg_writes == 1,
            starts_only,
            "{policy:?}: {}",
            s.reg_writes
        );
        assert_eq!(g.px(0, 0), BLUE, "{policy:?}");
        assert_eq!(g.gpu.read32(MBXCLK), 0x6);
    }
}

/// The checker of version 21/24: 8 x 8 red/white, texel (x, y) red when
/// x + y is even.
fn checker(g: &mut Rig) -> Texture {
    let texels: Vec<u16> = (0..64)
        .map(|i| {
            if (i % 8 + i / 8) % 2 == 0 {
                0xF800
            } else {
                0xFFFF
            }
        })
        .collect();
    upload(&mut g.pool, &mut g.mem, 0, format::RGB565, &texels).unwrap()
}

#[test]
fn bilinear_filtering_as_measured() {
    // rp-mbx3d run 24, T12: the checker over 64 px at (100,100), y 104,
    // x 100-114 step 2: point steps at 108, linear ramps.
    for (linear, want) in [
        (
            false,
            [
                0xFFFF_0000u32,
                0xFFFF_0000,
                0xFFFF_0000,
                0xFFFF_0000,
                0xFFFF_FFFF,
                0xFFFF_FFFF,
                0xFFFF_FFFF,
                0xFFFF_FFFF,
            ],
        ),
        (
            true,
            [
                0xFFFF_0000,
                0xFFFF_0000,
                0xFFFF_0000,
                0xFFFF_3F3F,
                0xFFFF_7F7F,
                0xFFFF_BFBF,
                0xFFFF_FFFF,
                0xFFFF_BFBF,
            ],
        ),
    ] {
        let mut g = rig(480, 640);
        let tex = checker(&mut g).with_linear(linear);
        assert_eq!(tex.words()[1] >> 31, u32::from(linear));
        g.set(0, Some(square(100, 100, 64, Paint::texture(tex))));
        g.frame();
        let row: Vec<u32> = (0..8).map(|k| g.px(100 + 2 * k, 104)).collect();
        assert_eq!(row, want, "linear {linear}");
    }
}

#[test]
fn texels_of_32_bits_and_pvrtc_as_measured() {
    // Run 24, T13: quadrants red/green/blue/white (alpha 0x80, drawn
    // opaque) and PVRTC solid and half-and-half blocks.
    let mut g = rig(480, 640);
    let q32: Vec<u32> = (0..64)
        .map(|i| match (i % 8 < 4, i / 8 < 4) {
            (true, true) => 0xFFFF_0000,
            (false, true) => 0xFF00_FF00,
            (true, false) => 0xFF00_00FF,
            (false, false) => 0x80FF_FFFF,
        })
        .collect();
    let t = upload32(&mut g.pool, &mut g.mem, 0, &q32).unwrap();
    assert_eq!(t.bytes(), 256);
    g.set(0, Some(square(100, 100, 64, Paint::texture(t))));
    g.frame();
    let quad = |g: &Rig| {
        [
            g.px(108, 108),
            g.px(156, 108),
            g.px(108, 156),
            g.px(156, 156),
        ]
    };
    // The white texel's alpha 0x80 comes out 0xFF: TEX2's opaque word.
    assert_eq!(
        quad(&g),
        [0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0xFFFF_FFFF]
    );
    // PVRTC 4 bpp, 16 x 16: 16 blocks (modulation word, colour word).
    const RED: u32 = 0xFC00_FC00;
    const GREEN: u32 = 0x83E0_83E0;
    let solid: Vec<u32> = (0..32).map(|k| if k % 2 == 0 { 0 } else { RED }).collect();
    let p4 = upload_pvrtc(&mut g.pool, &mut g.mem, 1, format::PVRTC4, &solid).unwrap();
    assert_eq!(p4.bytes(), 128);
    g.set(0, Some(square(100, 100, 64, Paint::texture(p4))));
    g.frame();
    assert_eq!(quad(&g), [0xFFFF_0000; 4]);
    // 2 bpp: 8 blocks of 8 x 4.
    let p2 = upload_pvrtc(&mut g.pool, &mut g.mem, 1, format::PVRTC2, &solid[..16]).unwrap();
    g.set(0, Some(square(100, 100, 64, Paint::texture(p2))));
    g.frame();
    assert_eq!(quad(&g), [0xFFFF_0000; 4]);
    // Blocks 0-1 of each 4 red, 2-3 green.
    let half: Vec<u32> = (0..32)
        .map(|w| match (w % 2, (w / 2) % 4 < 2) {
            (0, _) => 0,
            (_, true) => RED,
            _ => GREEN,
        })
        .collect();
    let ph = upload_pvrtc(&mut g.pool, &mut g.mem, 1, format::PVRTC4, &half).unwrap();
    g.set(0, Some(square(100, 100, 64, Paint::texture(ph))));
    g.frame();
    assert_eq!(
        quad(&g),
        [0xFFFF_0000, 0xFF00_FF00, 0xFFFF_0000, 0xFF00_FF00]
    );
    // Wrong sizes are refused.
    assert!(upload_pvrtc(&mut g.pool, &mut g.mem, 1, format::PVRTC4, &solid[..30]).is_none());
    assert!(upload_pvrtc(&mut g.pool, &mut g.mem, 1, format::RGB565, &solid).is_none());
    assert!(upload32(&mut g.pool, &mut g.mem, 0, &q32[..60]).is_none());
}

#[test]
fn render_done_raises_the_interrupt_only_when_switched_on() {
    // Run 24, T10: 0x130 bits 15 and 2 and MINTENABLE 0x800F: one edge on
    // GPIO85 at render done; bit 2 alone: none.
    let mut g = rig(480, 640);
    g.frame();
    assert_eq!(g.gpu.irqs, 0, "off by default");
    g.r.set_interrupt(true);
    g.set(0, Some(square(0, 0, 8, Paint::Flat(BLUE))));
    g.frame();
    assert_eq!(g.gpu.irqs, 1);
    assert_eq!(g.gpu.read32(MBX + reg::ENABLE) & 0x8004, 0x8004);
    assert_eq!(g.gpu.read32(crate::MINTENABLE), crate::MINTENABLE_DELL);
    g.r.set_interrupt(false);
    g.set(0, Some(square(8, 0, 8, Paint::Flat(BLUE))));
    g.frame();
    assert_eq!(g.gpu.irqs, 1, "off again");
    assert_eq!(g.gpu.read32(MBX + reg::ENABLE) & 0x8000, 0);
}

#[test]
fn mipmaps_as_measured() {
    // rp-mbx3d run 25, T12b, layout B: a 64 x 64 texture, levels in
    // colours (64 red, 32 green, 16 blue, 8 yellow, smaller cyan), the
    // base first; a 16 px quad drew the 16 level, an 8 px quad the 8
    // level. Without levels (version 24's TEX0 bits 12-9 = 0): the base.
    let mut g = rig(480, 640);
    let mut t = Texture {
        levels: 7,
        alpha32: false,
        ..upload(&mut g.pool, &mut g.mem, 3, format::RGB565, &[0; 4096]).unwrap()
    };
    let at = g.pool.alloc(t.bytes(), 128).unwrap();
    t.at = at;
    let colours: [u16; 7] = [0xF800, 0x07E0, 0x001F, 0xFFE0, 0x07FF, 0x07FF, 0x07FF];
    let mut off = 0;
    for (k, &c) in colours.iter().enumerate() {
        let side = 64u32 >> k;
        let n = (side * side).div_ceil(2) as usize;
        let w = u32::from(c) | u32::from(c) << 16;
        g.mem.store((at + off) as usize, &std::vec![w; n]);
        off += side * side * 2;
    }
    assert_eq!(
        t.words()[0] >> 9 & 15,
        6,
        "TEX0 bits 12-9: the highest level"
    );
    assert_eq!(t.words()[1] & 0xE000_0000, 0x2000_0000, "nearest mipmap");
    for (size, want) in [
        (64, 0xFFFF_0000u32),
        (32, 0xFF00_FF00),
        (16, 0xFF00_00FF),
        (8, 0xFFFF_FF00),
    ] {
        g.set(0, Some(square(200, 200, size, Paint::texture(t))));
        g.frame();
        let c = 200 + size as u32 / 2;
        assert_eq!(g.px(c, c), want, "{size} px");
    }
    let base_only = Texture { levels: 1, ..t };
    g.set(0, Some(square(200, 200, 8, Paint::texture(base_only))));
    g.frame();
    assert_eq!(g.px(204, 204), 0xFFFF_0000);
}

#[test]
fn mip_levels_are_made_by_averaging() {
    // The checker (red/white) averaged 2 x 2: RGB565 (31, 32, 16).
    let mut g = rig(480, 640);
    let texels: Vec<u16> = (0..64)
        .map(|i| {
            if (i % 8 + i / 8) % 2 == 0 {
                0xF800
            } else {
                0xFFFF
            }
        })
        .collect();
    let t = upload_mipmapped(&mut g.pool, &mut g.mem, 0, format::RGB565, &texels).unwrap();
    assert_eq!(t.levels, 4, "8 x 8 down to 1 x 1");
    assert_eq!(
        t.bytes(),
        128 + 32 + 8 + 4,
        "a 1 x 1 level takes a whole word"
    );
    g.set(0, Some(square(100, 100, 4, Paint::texture(t))));
    g.frame();
    assert_eq!(
        g.px(101, 101),
        0xFFFF_8284,
        "level 1: red and white averaged"
    );
    // Too large or not 16-bit: refused.
    assert!(upload_mipmapped(&mut g.pool, &mut g.mem, 8, format::RGB565, &texels).is_none());
    assert!(upload_mipmapped(&mut g.pool, &mut g.mem, 0, format::ARGB8888, &texels).is_none());
}

/// The performance gate's T6: mip levels are made on the CPU side, never
/// by reading 2700G memory back (12 MB/s, the bus's slowest direction),
/// and they're exactly the level-by-level 2 x 2 cascade.
#[test]
fn mip_levels_read_nothing_back_and_match_the_cascade() {
    struct NoReads {
        words: std::collections::BTreeMap<usize, u32>,
    }
    impl LocalMem for NoReads {
        fn store(&mut self, at: usize, words: &[u32]) {
            for (k, &w) in words.iter().enumerate() {
                self.words.insert(at + 4 * k, w);
            }
        }
        fn load(&self, _at: usize) -> Option<u32> {
            // Any load at all is the failure.
            panic!("upload_mipmapped read 2700G memory back");
        }
        fn sync(&mut self) {}
    }
    let side = 64usize;
    let base: Vec<u16> = (0..side * side)
        .map(|i| (i as u32).wrapping_mul(0x9E37_79B9).rotate_right(7) as u16)
        .collect();
    let mut pool = Pool::new(POOL);
    let mut mem = NoReads {
        words: std::collections::BTreeMap::new(),
    };
    let t = upload_mipmapped(&mut pool, &mut mem, 3, format::RGB565, &base).unwrap();
    // The reference: each level from the one above, as Vecs.
    let mut level = base.clone();
    let mut s = side;
    let mut offset = 0u32;
    for _ in 0..t.levels {
        for y in 0..s {
            for x in 0..s {
                let a = t.at + offset + 2 * tex::twiddle(x as u32, y as u32);
                let w = mem.words[&((a & !3) as usize)];
                let got = (if a & 2 == 0 { w } else { w >> 16 }) as u16;
                assert_eq!(got, level[y * s + x], "level size {s} at ({x}, {y})");
            }
        }
        offset += (s * s * 2).max(4) as u32;
        if s == 1 {
            break;
        }
        let n = s / 2;
        level = (0..n * n)
            .map(|i| {
                let (x, y) = (i % n, i / n);
                let at = |dx: usize, dy: usize| level[(2 * y + dy) * s + 2 * x + dx];
                average4(format::RGB565, [at(0, 0), at(1, 0), at(0, 1), at(1, 1)])
            })
            .collect();
        s = n;
    }
}

#[test]
fn sixteen_bit_targets_as_measured() {
    // rp-mbx3d run 26, S26b: a 4 x 4 tile block, quarters red, green, blue
    // and white: RGB565 (0x650 1) and ARGB1555 (0x650 3), 0x660 the stride
    // in bytes / 4.
    for (format, want) in [
        (PixelFormat::Rgb565, [0xF800u32, 0x07E0, 0x001F, 0xFFFF]),
        (PixelFormat::Argb1555, [0xFC00, 0x83E0, 0x801F, 0xFFFF]),
    ] {
        let mut g = rig(32, 64);
        g.r.set_background(None).unwrap();
        for (k, c) in [RED, 0xFF00_FF00, BLUE, 0xFFFF_FFFF]
            .into_iter()
            .enumerate()
        {
            let (x, y) = (16 * (k as i32 % 2), 32 * (k as i32 / 2));
            g.set(k, Some(Draw::rect(x, y, 16, 32, Paint::Flat(c))));
        }
        let pic = Picture::packed(0x00A0_0000, 480, 640, format);
        g.frame_into(Target {
            picture: pic,
            x: 0,
            y: 0,
        });
        assert_eq!(g.gpu.reg(0x650), format.code());
        assert_eq!(g.gpu.reg(0x660), 240, "960 bytes a line / 4");
        let p16 = |g: &Rig, x: u32, y: u32| {
            let a = (pic.at + y * pic.stride + 2 * x) as usize;
            (g.mem.load(a & !3).unwrap() >> (8 * (a & 2))) & 0xFFFF
        };
        assert_eq!(
            [
                p16(&g, 2, 2),
                p16(&g, 18, 2),
                p16(&g, 2, 34),
                p16(&g, 18, 34)
            ],
            want
        );
        assert_eq!(
            p16(&g, 32, 2),
            0,
            "the block ends at 32 px: tiles stay 8 x 16"
        );
    }
}

/// `rp-gpubench` run P (X51v, 2026-10-21): every `0x650` layout, bits 2-0
/// (codes 8-15 lay out like 0-7), each as the device wrote pixel (1, 0) of
/// the placed texture: red 8, green 0, blue `0xA0`, opaque.
#[test]
fn every_target_layout_as_run_p_measured() {
    const C: u32 = 0xFF08_00A0;
    for (code, bytes, want) in [
        (0u32, 2usize, 0x0414u32),
        (1, 2, 0x0814),
        (2, 2, 0xF00A),
        (3, 2, 0x8414),
        (4, 3, 0x0800A0),
        (5, 4, 0x0008_00A0),
        (6, 4, 0xFF08_00A0),
        (7, 2, 0xF00A),
        (9, 2, 0x0814),
        (0x0010_0006, 4, 0xFF08_00A0),
    ] {
        let mut g = rig(32, 32);
        g.set(0, Some(Draw::rect(0, 0, 32, 32, Paint::Flat(C))));
        let pic = Picture::packed(0x00A0_0000, 32, 32, PixelFormat::Argb8888);
        let t = Target {
            picture: pic,
            x: 0,
            y: 0,
        };
        g.frame_into(t);
        // The renderer writes only changed registers: run P's own way in.
        g.gpu.write32(MBX + 0x650, code);
        g.r.invalidate_all();
        g.frame_into(t);
        let row = pic.at + pic.stride;
        let got = (0..bytes).fold(0, |v, k| {
            let a = row as usize + bytes + k;
            v | ((g.mem.load(a & !3).unwrap() >> (8 * (a & 3))) & 0xFF) << (8 * k)
        });
        assert_eq!(got, want, "code {code:#x}");
    }
}

/// `rp-gpubench` run P2 (X51v, 2026-10-21): bit 3 dithers 16-bit layouts
/// by a 4 x 4 matrix from the target's first pixel, and code 3 writes the
/// top bit 1 even for a transparent pixel (P2c: alpha 0 drawn as 0xE208).
#[test]
fn dither_and_forced_alpha_bit_as_run_p2_measured() {
    // (code, colour, pixel, value): grey 76 is 9.5 steps of 8 (565 red
    // and blue), 19 of 4 (green): up where the matrix's threshold is 8 or
    // less for 5 bits, 16 or less (never 16 itself) for 6 bits.
    for (code, c, (x, y), want) in [
        (9u32, 0xFF4C_4C4Cu32, (0u32, 0u32), 9 << 11 | 19 << 5 | 9),
        (9, 0xFF4C_4C4C, (1, 0), 10 << 11 | 19 << 5 | 10),
        (9, 0xFF4C_4C4C, (3, 3), 9 << 11 | 19 << 5 | 9),
        (1, 0xFF4C_4C4C, (1, 0), 9 << 11 | 19 << 5 | 9),
        // 4444 at level 72 (4.5 steps of 16): up where the threshold is 8
        // or less.
        (10, 0xFF48_4848, (0, 0), 0xF444),
        (10, 0xFF48_4848, (1, 0), 0xF555),
        (3, 0x00C0_8040, (0, 0), 0xE208),
    ] {
        let mut g = rig(32, 32);
        g.set(0, Some(Draw::rect(0, 0, 32, 32, Paint::Flat(c))));
        let pic = Picture::packed(0x00A0_0000, 32, 32, PixelFormat::Argb8888);
        let t = Target {
            picture: pic,
            x: 0,
            y: 0,
        };
        g.frame_into(t);
        g.gpu.write32(MBX + 0x650, code);
        g.r.invalidate_all();
        g.frame_into(t);
        let a = (pic.at + y * pic.stride + 2 * x) as usize;
        let got = (g.mem.load(a & !3).unwrap() >> (8 * (a & 2))) & 0xFFFF;
        assert_eq!(got, want, "code {code}, pixel ({x}, {y})");
    }
}

/// `rp-gpubench` run T (X51v, 2026-10-21): `0x644` bit 0 halves the rows
/// on write-out, bit 1 the columns, each pixel the average of the rendered
/// ones; with run P's placed colours (red `x * 8`, green `y * 8`) the
/// device wrote row 0, 1 as green `0x04`, `0x14` (bit 0) and pixel 0, 1 as
/// red `0x04`, `0x14` (bit 1).
#[test]
fn write_out_downsample_as_run_t_measured() {
    for (v, want) in [
        (1u32, [0xFF00_04A0u32, 0xFF08_04A0, 0xFF00_14A0]),
        (2, [0xFF04_00A0, 0xFF14_00A0, 0xFF04_08A0]),
        (3, [0xFF04_04A0, 0xFF14_04A0, 0xFF04_14A0]),
    ] {
        let mut g = rig(32, 32);
        let texels: Vec<u32> = (0..1024u32)
            .map(|i| 0xFF00_00A0 | ((i % 32) << 3) << 16 | ((i / 32) << 3) << 8)
            .collect();
        let tex = upload32(&mut g.pool, &mut g.mem, 2, &texels).unwrap();
        g.set(0, Some(Draw::rect(0, 0, 32, 32, Paint::texture(tex))));
        let pic = Picture::packed(0x00A0_0000, 32, 32, PixelFormat::Argb8888);
        let t = Target {
            picture: pic,
            x: 0,
            y: 0,
        };
        g.frame_into(t);
        g.gpu.write32(MBX + 0x644, v);
        g.r.invalidate_all();
        g.frame_into(t);
        let px = |x: u32, y: u32| {
            g.mem
                .load((pic.at + y * pic.stride + 4 * x) as usize)
                .unwrap()
        };
        assert_eq!([px(0, 0), px(1, 0), px(0, 1)], want, "0x644 = {v}");
    }
}

/// [`Renderer::set_halve`] (SPB-3d's half pictures): a 32 x 32 picture
/// drawn 1:1 with the write-out halved lands as its 2 x 2 averages in a
/// 16 x 16 picture at that picture's own stride; off again, full size.
#[test]
fn set_halve_writes_each_2x2_block_averaged_at_the_half_stride() {
    let mut g = rig(32, 32);
    let texels: Vec<u32> = (0..1024u32)
        .map(|i| 0xFF00_00A0 | ((i % 32) << 3) << 16 | ((i / 32) << 3) << 8)
        .collect();
    let tex = upload32(&mut g.pool, &mut g.mem, 2, &texels).unwrap();
    g.set(0, Some(Draw::rect(0, 0, 32, 32, Paint::texture(tex))));
    let half = Picture {
        stride: 16 * 4,
        ..Picture::packed(0x00A0_0000, 32, 32, PixelFormat::Argb8888)
    };
    g.r.set_halve(true);
    g.frame_into(Target {
        picture: half,
        x: 0,
        y: 0,
    });
    let px = |g: &Rig, x: u32, y: u32| {
        g.mem
            .load((half.at + y * half.stride + 4 * x) as usize)
            .unwrap()
    };
    // Pixel (x, y) averages rendered (2x..2x+1, 2y..2y+1): red 8 * (2x +
    // 0.5), green 8 * (2y + 0.5), truncated.
    for (x, y) in [(0, 0), (1, 0), (0, 1), (15, 15)] {
        let want = 0xFF00_00A0 | (16 * x + 4) << 16 | (16 * y + 4) << 8;
        assert_eq!(px(&g, x, y), want, "({x}, {y})");
    }
    // Nothing written past the half picture's 16 rows.
    assert_eq!(g.mem.load((half.at + 16 * half.stride) as usize), Some(0));
    g.r.set_halve(false);
    g.r.invalidate_all();
    let full = Picture::packed(0x00B0_0000, 32, 32, PixelFormat::Argb8888);
    g.frame_into(Target {
        picture: full,
        x: 0,
        y: 0,
    });
    assert_eq!(
        g.mem.load((full.at + 31 * full.stride + 4 * 31) as usize),
        Some(0xFF00_00A0 | (31 * 8) << 16 | (31 * 8) << 8)
    );
}

#[test]
fn slot_words_at_finds_the_texture_words_set_stored() {
    let mut g = rig(480, 640);
    let t = upload(&mut g.pool, &mut g.mem, 1, format::RGB565, &[0; 256]).unwrap();
    g.set(5, Some(Draw::rect(0, 0, 16, 16, Paint::texture(t))));
    let at = g.r.slot_words_at(5).expect("slot");
    let words: Vec<u32> = (0..64)
        .map(|k| g.mem.load(at as usize + 4 * k).unwrap())
        .collect();
    // The four-corner object carries TEX0 once (the probes change it
    // there).
    assert_eq!(words.iter().filter(|&&w| w == t.words()[0]).count(), 1);
    assert_eq!(g.r.slot_words_at(MAX_SLOTS), None);
}

/// `rp-gpubench` G4a as the device drew it: a 64 x 32 RGB565 texture
/// (TEX0's size codes apart, the rectangle twiddle order) drawn 1:1 shows
/// each texel at its own pixel.
#[test]
fn rectangular_textures_draw_as_the_device_did() {
    let mut g = rig(480, 640);
    let (bu, bv) = (6u32, 5u32);
    let at = g.pool.alloc(2 << (bu + bv), 128).unwrap();
    // Texel (x, y): green the column, red and blue the row.
    let colour = |x: u32, y: u32| (((y >> 5) & 31) << 11 | (x & 63) << 5 | (y & 31)) as u16;
    let words: Vec<u32> = (0..(1u32 << (bu + bv)) / 2)
        .map(|w| {
            let texel = |i: u32| {
                // The inverse of twiddle_rect for a wider-than-tall texture.
                let (x, y) = untwiddle(i & ((1 << (2 * bv)) - 1));
                u32::from(colour(x | (i >> (2 * bv)) << bv, y))
            };
            texel(2 * w) | texel(2 * w + 1) << 16
        })
        .collect();
    g.mem.store(at as usize, &words);
    let t = Texture {
        at,
        code: 3,
        format: format::RGB565 as u8,
        u_mode: address::CLAMP as u8,
        v_mode: address::CLAMP as u8,
        linear: false,
        levels: 1,
        alpha32: false,
        rows: false,
        taller: 0,
    };
    g.set(0, Some(Draw::rect(64, 64, 64, 32, Paint::texture(t))));
    // TEX0 as the renderer built it (64 x 64), its height code made 2.
    let slot = g.r.slot_words_at(0).unwrap();
    let square = t.words()[0];
    let rect = (square & !0x00F0_0000) | 2 << 20;
    for k in 0..64 {
        let a = slot as usize + 4 * k;
        if g.mem.load(a) == Some(square) {
            g.mem.store(a, &[rect]);
        }
    }
    g.frame_into(FULL);
    for (x, y) in [(0u32, 0u32), (37, 3), (63, 31), (32, 16), (5, 30)] {
        let p = g.px(64 + x, 64 + y);
        let c = u32::from(colour(x, y));
        let want = (((c >> 11) << 3 | (c >> 11) >> 2) << 16)
            | (((c >> 5) & 63) << 2 | ((c >> 5) & 63) >> 4) << 8
            | ((c & 31) << 3 | (c & 31) >> 2);
        assert_eq!(p & 0xFF_FFFF, want, "texel ({x},{y})");
    }
}

/// The CPU binner (P4 step 3) against the model of the 3D core.
mod binner_scenes {
    use super::*;
    use crate::binner::{self, Binned, Layout, Scratch};

    const LAYOUT: Layout = Layout {
        params: 0x0010_0000,
        params_size: 0x0010_0000,
        regions: 0x0048_0000,
        w: 480,
        h: 640,
    };
    const PM_TABLE: u32 = 0x000F_C000;

    /// A 2700G memory and core with the 3D clock on and the memory
    /// manager set up for [`LAYOUT`].
    struct Bench {
        mem: Mem,
        gpu: Gpu,
        clock: SimClock,
        starts: Vec<u32>,
        entries: Vec<u16>,
        objects: Vec<u32>,
    }

    fn bench(quads: usize) -> Bench {
        let m = memory();
        let clock = SimClock::default();
        let mut gpu = Gpu::new(m.clone(), &clock);
        rp_drv_mbx_display::clock::restore(&mut gpu, rp_drv_mbx_display::clock::with_3d(0x5));
        for (off, v) in m3::pm_init_table(LAYOUT.params, LAYOUT.params_size, PM_TABLE) {
            gpu.write32(MBX + off, v);
        }
        clock.advance(200);
        Bench {
            mem: Mem::new(m),
            gpu,
            clock,
            starts: std::vec![0; 2401],
            entries: std::vec![0; 64 * quads + 64],
            objects: std::vec![0; quads],
        }
    }

    impl Bench {
        fn bin(&mut self, bg: Option<u32>, draws: &[Draw]) -> Result<Binned, Error> {
            binner::bin(
                &mut self.mem,
                &LAYOUT,
                bg,
                draws,
                Scratch {
                    starts: &mut self.starts,
                    entries: &mut self.entries,
                    objects: &mut self.objects,
                },
            )
        }

        /// Renders whatever the region array lists; true if it finished.
        fn render(&mut self) -> bool {
            self.gpu.write32(MBX + reg::CLEAR, m3::RENDER_DONE);
            for (off, v) in binner::start_table(&LAYOUT, FULL) {
                self.gpu.write32(MBX + off, v);
            }
            // Long enough for every tile reading every object (Dell's way).
            self.clock.advance(10_000_000);
            self.gpu.read32(MBX + reg::STATUS) & m3::RENDER_DONE != 0
        }

        fn px(&self, x: u32, y: u32) -> u32 {
            self.mem.px(SCREEN.at, SCREEN.stride, x, y)
        }

        fn picture(&self) -> Vec<u32> {
            (0..640)
                .flat_map(|y| (0..480).map(move |x| (x, y)))
                .map(|(x, y)| self.px(x, y))
                .collect()
        }
    }

    /// An 8 x 8 RGB565 texture, column `x` colour `x`, from `pool`.
    fn texture_in(pool: &mut Pool, mem: &mut Mem) -> Texture {
        let texels: Vec<u16> = (0..64).map(|i| ((i % 8) as u16 + 1) * 0x0841).collect();
        upload(pool, mem, 0, format::RGB565, &texels).expect("upload")
    }

    /// [`texture_in`] a fresh pool (the bench keeps nothing else there).
    fn texture(mem: &mut Mem) -> Texture {
        texture_in(&mut Pool::new(POOL), mem)
    }

    /// `n` quads of `side` pixels scattered by a fixed sequence, some off
    /// the screen's edges, flat, Gouraud and textured in turn, some
    /// blended.
    fn scene(n: usize, side: i32, tex: Texture) -> Vec<Draw> {
        let mut s = 0x2545_F491u32;
        let mut next = |m: u32| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) % m
        };
        (0..n)
            .map(|k| {
                let x = next(480 + side as u32) as i32 - side / 2;
                let y = next(640 + side as u32) as i32 - side / 2;
                let c = 0xFF00_0000 | next(0x0100_0000);
                let paint = match k % 4 {
                    0 => Paint::Flat(c),
                    1 => Paint::Gouraud([c, !c | 0xFF00_0000, c ^ 0x00FF_00FF, RED]),
                    _ => Paint::texture(tex),
                };
                let d = Draw::rect(x, y, side, side, paint);
                if k % 7 == 3 { d.over() } else { d }
            })
            .collect()
    }

    #[test]
    fn a_binned_scene_draws_what_the_renderer_draws() {
        // 60 quads: within the renderer's 64 slots.
        let mut g = rig(480, 640);
        let t = texture_in(&mut g.pool, &mut g.mem);
        let draws = scene(60, 40, t);
        g.r.set_background(Some(GREY)).unwrap();
        for (k, d) in draws.iter().enumerate() {
            g.set(k, Some(*d));
        }
        g.frame();
        let want: Vec<u32> = (0..640)
            .flat_map(|y| (0..480).map(move |x| (x, y)))
            .map(|(x, y)| g.px(x, y))
            .collect();

        let mut b = bench(60);
        // The same texels at the same place in the bench's memory.
        let texels: Vec<u32> = (0..t.bytes() / 4)
            .map(|k| g.mem.load((t.at + 4 * k) as usize).unwrap())
            .collect();
        b.mem.store(t.at as usize, &texels);
        let binned = b.bin(Some(GREY), &draws).unwrap();
        assert!(b.render());
        assert_eq!(b.gpu.tiles, 2400);
        let got = b.picture();
        let wrong = got.iter().zip(&want).filter(|(a, b)| a != b).count();
        assert_eq!(wrong, 0, "pixels unlike the renderer's");
        assert_eq!(binned.tiles, 2400);
        assert_eq!(binned.region_words, 4800);
    }

    #[test]
    fn quads_binned_as_four_corner_objects_draw_the_same_in_fewer_words() {
        // R78 item 3: 250 sprites (flat, Gouraud, textured, some blended)
        // binned as two triangles, then as one four-corner object each.
        let mut b = bench(250);
        let t = texture(&mut b.mem);
        let draws = scene(250, 16, t);
        let tris = b.bin(Some(GREY), &draws).unwrap();
        assert!(b.render());
        let want = b.picture();
        let quads = binner::bin_objects(
            &mut b.mem,
            &LAYOUT,
            Some(GREY),
            (draws.len(), |i| draws[i]),
            Scratch {
                starts: &mut b.starts,
                entries: &mut b.entries,
                objects: &mut b.objects,
            },
            Objects::Quads,
        )
        .unwrap();
        assert!(b.render());
        let got = b.picture();
        assert_eq!(got.iter().zip(&want).filter(|(a, b)| a != b).count(), 0);
        // Objects: 2 x 17 -> 22 flat or Gouraud, 2 x 26 -> 33 textured
        // (the background's 17 in both); lists: one word an entry, not two.
        // Only the quads on the screen have objects (R78 item 4).
        let shown: Vec<&Draw> = draws
            .iter()
            .filter(|d| !draw_tiles(d, 60, 40).is_empty())
            .collect();
        assert!(
            shown.len() < draws.len(),
            "the scene has quads off the screen"
        );
        let textured = shown
            .iter()
            .filter(|d| matches!(d.paint, Paint::Texture { .. }))
            .count();
        let flat = shown.len() - textured;
        assert_eq!(
            tris.object_words,
            17 + 34 * flat as u32 + 52 * textured as u32
        );
        assert_eq!(
            quads.object_words,
            17 + 22 * flat as u32 + 33 * textured as u32
        );
        assert_eq!(tris.list_words - quads.list_words, tris.entries);
        assert_eq!(quads.entries, tris.entries);
        assert_eq!(quads.region_words, tris.region_words);
    }

    #[test]
    fn quads_off_the_screen_are_never_written() {
        // R78 item 4: a level four screens wide and two high, 200 quads, the
        // view in the middle; binned whole, then only the quads on screen.
        let mut b = bench(200);
        let t = texture(&mut b.mem);
        let world: Vec<Draw> = (0..200u32)
            .map(|i| {
                let h = i.wrapping_mul(0x9E37_79B1) ^ (i << 7);
                let x = (h % 1920) as i32 - 720;
                let y = ((h >> 11) % 1280) as i32 - 320;
                let p = if i % 2 == 0 {
                    Paint::Flat(0xFF00_0000 | h)
                } else {
                    Paint::texture(t)
                };
                Draw::rect(x, y, 40, 40, p)
            })
            .collect();
        let shown: Vec<Draw> = world
            .iter()
            .copied()
            .filter(|d| !draw_tiles(d, 60, 40).is_empty())
            .collect();
        assert!((10..100).contains(&shown.len()), "{}", shown.len());
        let all = binner::bin_objects(
            &mut b.mem,
            &LAYOUT,
            Some(GREY),
            (world.len(), |i| world[i]),
            Scratch {
                starts: &mut b.starts,
                entries: &mut b.entries,
                objects: &mut b.objects,
            },
            Objects::Quads,
        )
        .unwrap();
        assert!(b.render());
        let got = b.picture();
        let off = b.objects[..world.len()].iter().filter(|&&p| p == 0).count();
        assert_eq!(off, world.len() - shown.len());
        let only = binner::bin_objects(
            &mut b.mem,
            &LAYOUT,
            Some(GREY),
            (shown.len(), |i| shown[i]),
            Scratch {
                starts: &mut b.starts,
                entries: &mut b.entries,
                objects: &mut b.objects,
            },
            Objects::Quads,
        )
        .unwrap();
        assert!(b.render());
        assert_eq!(b.picture(), got);
        // The same words as the quads on screen alone: nothing for the rest.
        assert_eq!(all.words(), only.words());
        assert_eq!(all.entries, only.entries);
    }

    /// Dell's way, the reference: every tile lists every object.
    fn one_list(b: &mut Bench, n: usize) {
        let mut list = std::vec![m3::STRIP_ONE_TRIANGLE | (64 / 4)];
        // Quads off the screen have no object (their word 0: R78 item 4).
        for &p in b.objects[..n].iter().filter(|&&p| p != 0) {
            list.extend([p, p + object_words(p)]);
        }
        list.push(m3::END);
        let at = LAYOUT.params + 0xF_0000;
        b.mem.store(at as usize, &list);
        let mut regions = std::vec![0u32; 4800];
        m3::region_array(&mut regions, 60, 40, at).unwrap();
        b.mem.store(LAYOUT.regions as usize, &regions);
    }

    fn object_words(p: u32) -> u32 {
        if p & 0xFFE0_0000 == tex::STRIP_GAME {
            tex::WORDS as u32
        } else {
            m3::TRIANGLE_WORDS as u32
        }
    }

    /// The list words for the tiles that have quads (background, two
    /// pointers an entry, the end), from the binner's tile ends.
    fn listed(b: &Bench, entries: u32) -> u32 {
        let (mut begin, mut words) = (0, 0);
        for &stop in &b.starts[..2400] {
            if stop != begin {
                words += 2 + 2 * (stop - begin);
            }
            begin = stop;
        }
        assert_eq!(begin, entries);
        words
    }

    #[test]
    fn hundreds_of_quads_binned_equal_every_tile_reading_every_object() {
        // 16 x 16 quads (a game's sprites): 250, as many as one list holds
        // in the model (512 entries).
        let mut b = bench(250);
        let t = texture(&mut b.mem);
        let draws = scene(250, 16, t);
        let binned = b.bin(Some(GREY), &draws).unwrap();
        assert!(b.render());
        let got = b.picture();
        // The lists: the shared empty one (background, end) and the rest.
        assert_eq!(binned.list_words, 2 + listed(&b, binned.entries));
        // A 16 x 16 quad touches 2-3 columns and 1-2 rows (fewer at the
        // screen's edges).
        assert!((250..=250 * 6).contains(&binned.entries), "{binned:?}");
        one_list(&mut b, 250);
        assert!(b.render());
        let want = b.picture();
        assert_eq!(got.iter().zip(&want).filter(|(a, b)| a != b).count(), 0);
    }

    #[test]
    fn quads_keep_their_draw_order_in_every_tile() {
        // Three opaque squares over one another: the last on top.
        let mut b = bench(3);
        let draws = [
            Draw::rect(100, 100, 60, 60, Paint::Flat(RED)),
            Draw::rect(120, 120, 60, 60, Paint::Flat(BLUE)),
            Draw::rect(140, 140, 60, 60, Paint::Flat(0xFF00_FF00)),
        ];
        b.bin(Some(GREY), &draws).unwrap();
        assert!(b.render());
        assert_eq!(b.px(110, 110), RED);
        assert_eq!(b.px(130, 130), BLUE);
        assert_eq!(b.px(150, 150), 0xFF00_FF00);
        assert_eq!(b.px(50, 50), GREY);
    }

    #[test]
    fn a_binned_scene_renders_again_with_nothing_written() {
        let mut b = bench(100);
        let t = texture(&mut b.mem);
        let before = b.mem.1;
        let binned = b.bin(Some(GREY), &scene(100, 16, t)).unwrap();
        // The objects, lists and region array each stored once.
        assert_eq!(b.mem.1 - before, binned.words());
        assert!(b.render());
        let first = b.picture();
        let stored = b.mem.1;
        assert!(b.render());
        assert_eq!(b.mem.1, stored, "a repeated frame stores nothing");
        assert_eq!(b.picture(), first);
    }

    #[test]
    fn no_background_leaves_empty_tiles_white_and_lists_only_the_quads() {
        let mut b = bench(1);
        let binned = b
            .bin(None, &[Draw::rect(0, 0, 8, 16, Paint::Flat(RED))])
            .unwrap();
        assert!(b.render());
        assert_eq!(b.px(4, 8), RED);
        assert_eq!(b.px(20, 8), 0xFFFF_FFFF);
        // One tile: two pointers and the end; the shared empty list: the
        // end.
        assert_eq!((binned.entries, binned.most), (1, 1));
        assert_eq!(binned.list_words, 1 + 3);
    }

    #[test]
    fn too_little_room_is_refused_not_overrun() {
        let mut b = bench(10);
        let t = texture(&mut b.mem);
        let draws = scene(10, 64, t);
        let mut try_with = |objects: usize, entries: usize, l: &Layout| {
            binner::bin(
                &mut b.mem,
                l,
                None,
                &draws,
                Scratch {
                    starts: &mut b.starts,
                    entries: &mut b.entries[..entries],
                    objects: &mut b.objects[..objects],
                },
            )
        };
        // Scratch for 9 quads' objects; entries for 5.
        assert_eq!(try_with(9, 700, &LAYOUT), Err(Error::NoMemory));
        assert_eq!(try_with(10, 5, &LAYOUT), Err(Error::NoMemory));
        // A parameter memory too small for the objects.
        let small = Layout {
            params_size: 1024,
            ..LAYOUT
        };
        assert_eq!(try_with(10, 700, &small), Err(Error::TooComplex));
        // Room for the objects, not the lists.
        let tight = Layout {
            params_size: 256 + 10 * 4 * 52 + 64,
            ..LAYOUT
        };
        assert_eq!(try_with(10, 700, &tight), Err(Error::TooComplex));
        // An unknown depth mode.
        let bad = [draws[0].with_depth(Depth {
            mode: 8,
            write: false,
            z: 0,
        })];
        assert_eq!(b.bin(None, &bad), Err(Error::Unsupported));
    }
}

/// GC2AN's orders: each lists every tile exactly once (Columns' and
/// Scrambled's first half, Checker's two passes), Checker never lists a
/// tile's neighbour next, and every order draws the same picture as row
/// order through the model.
#[test]
fn new_tile_orders_list_every_tile_once_and_draw_the_same() {
    for (cols, rows) in [(60, 40), (7, 5), (1, 1), (128, 128)] {
        let n = cols * rows;
        for order in [
            TileOrder::Columns,
            TileOrder::Checker,
            TileOrder::Scrambled,
            TileOrder::Interleaved,
        ] {
            let got: Vec<usize> = (0..2 * n)
                .filter_map(|i| crate::order_tile(order, i, cols, rows))
                .collect();
            let mut sorted = got.clone();
            sorted.sort_unstable();
            assert_eq!(
                sorted,
                (0..n).collect::<Vec<_>>(),
                "{order:?} {cols}x{rows}"
            );
            // Interleaved: no side-by-side neighbour next (rows of 4 tiles
            // or more), and the rows strictly from the top.
            if order == TileOrder::Interleaved && cols >= 4 {
                for w in got.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    assert!(
                        !(a / cols == b / cols && (a % cols).abs_diff(b % cols) == 1),
                        "{cols}x{rows}: {a} then {b}"
                    );
                    assert!(b / cols >= a / cols, "top down");
                }
            }
            if order == TileOrder::Checker {
                for w in got.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let (dx, dy) = ((a % cols).abs_diff(b % cols), (a / cols).abs_diff(b / cols));
                    assert!(dx + dy != 1, "{cols}x{rows}: {a} then its neighbour {b}");
                }
            }
        }
    }
    let mut g = rig(480, 640);
    let tex = columns(&mut g);
    let c = [0xFF00_0000, 0xFFFF_FFFF, 0xFF10_20A0, 0xFFFF_E000];
    g.set(0, Some(Draw::rect(0, 0, 480, 640, Paint::Gouraud(c))));
    g.set(1, Some(Draw::rect(43, 45, 400, 560, Paint::texture(tex))));
    g.frame();
    let words = |g: &Rig| -> Vec<u32> {
        (0..480 * 640)
            .map(|i| g.mem.px(SCREEN.at, SCREEN.stride, i % 480, i / 480))
            .collect()
    };
    let a = words(&g);
    for order in [
        TileOrder::Columns,
        TileOrder::Checker,
        TileOrder::Scrambled,
        TileOrder::Interleaved,
    ] {
        g.r.set_tile_order(order);
        g.r.invalidate_all();
        let f = g.frame();
        assert_eq!(f.tiles, 60 * 40, "{order:?}");
        assert_eq!(words(&g), a, "{order:?}");
    }
}

/// GC2AP's hook: a flip changes exactly that header word of both triangles
/// of a textured slot, nothing of a flat one, and (0, 0) or a word past
/// the header nothing at all.
#[test]
fn the_header_flip_changes_only_its_word() {
    // The two-triangle form's layout (GC2AP's probes ran on it).
    let mut g = rig(480, 640);
    g.r.set_objects(Objects::Triangles);
    let tex = columns(&mut g);
    let at = |g: &Rig, w: usize| {
        g.mem
            .load((rp_vram_map::PARAMS.at + SLOTS_AT) as usize + 4 * w)
            .unwrap()
    };
    let draw = Draw::rect(43, 45, 400, 560, Paint::texture(tex));
    g.set(0, Some(draw));
    let base: Vec<u32> = (0..2 * m3::tex::WORDS).map(|w| at(&g, w)).collect();
    for (word, mask) in [(1usize, 1u32 << 7), (4, 1 << 22), (0, 1 << 3)] {
        g.r.set_header_xor(word, mask);
        g.set(0, Some(draw));
        for (w, &b) in base.iter().enumerate() {
            let flipped = w % m3::tex::WORDS == word;
            let want = if flipped { b ^ mask } else { b };
            assert_eq!(at(&g, w), want, "word {word} mask {mask:#x}: {w}");
        }
    }
    for (word, mask) in [(0usize, 0u32), (5, 1)] {
        g.r.set_header_xor(word, mask);
        g.set(0, Some(draw));
        for (w, &b) in base.iter().enumerate() {
            assert_eq!(at(&g, w), b, "({word}, {mask}) flips nothing");
        }
    }
    // Several words at once (run GC2CH): each word its own mask.
    let masks = [0, 1, 1 << 3, 1 << 31, 0];
    g.r.set_header_xors(masks);
    g.set(0, Some(draw));
    for (w, &b) in base.iter().enumerate() {
        let mask = masks.get(w % m3::tex::WORDS).copied().unwrap_or(0);
        assert_eq!(at(&g, w), b ^ mask, "masks {masks:x?}: {w}");
    }
    // A flat slot is never flipped.
    g.r.set_header_xor(0, u32::MAX);
    let flat = Draw::rect(0, 0, 64, 64, Paint::Flat(0xFF12_3456));
    g.set(1, Some(flat));
    let f1: Vec<u32> = (0..SLOT_WORDS)
        .map(|w| {
            g.mem
                .load((rp_vram_map::PARAMS.at + SLOTS_AT + SLOT_BYTES) as usize + 4 * w)
                .unwrap()
        })
        .collect();
    g.r.set_header_xor(0, 0);
    g.set(1, Some(Draw::rect(0, 0, 64, 32, Paint::Flat(0xFF12_3456))));
    g.set(1, Some(flat));
    let f2: Vec<u32> = (0..SLOT_WORDS)
        .map(|w| {
            g.mem
                .load((rp_vram_map::PARAMS.at + SLOTS_AT + SLOT_BYTES) as usize + 4 * w)
                .unwrap()
        })
        .collect();
    assert_eq!(f1, f2);
}

/// GC2AQ's hook: the bits land in the TSP word of both triangles of a flat
/// and of a textured slot, and nowhere else; 0 changes nothing.
#[test]
fn the_tsp_bits_land_in_every_objects_tsp() {
    // The two-triangle form's layout (GC2AQ's probes ran on it).
    let mut g = rig(480, 640);
    g.r.set_objects(Objects::Triangles);
    let tex = columns(&mut g);
    let word = |g: &Rig, slot: u32, w: usize| {
        g.mem
            .load((rp_vram_map::PARAMS.at + SLOTS_AT + slot * SLOT_BYTES) as usize + 4 * w)
            .unwrap()
    };
    let flat = Draw::rect(0, 0, 64, 64, Paint::Flat(0xFF12_3456));
    let textured = Draw::rect(43, 45, 400, 560, Paint::texture(tex));
    g.set(0, Some(flat));
    g.set(1, Some(textured));
    let f0: Vec<u32> = (0..2 * m3::TRIANGLE_WORDS)
        .map(|w| word(&g, 0, w))
        .collect();
    let t0: Vec<u32> = (0..2 * m3::tex::WORDS).map(|w| word(&g, 1, w)).collect();
    g.r.set_tsp_or(1 << 14);
    g.set(0, Some(flat));
    g.set(1, Some(textured));
    for (w, &b) in f0.iter().enumerate() {
        let tsp = w % m3::TRIANGLE_WORDS == 1;
        assert_eq!(
            word(&g, 0, w),
            if tsp { b | 1 << 14 } else { b },
            "flat {w}"
        );
    }
    for (w, &b) in t0.iter().enumerate() {
        let tsp = w % m3::tex::WORDS == 4;
        assert_eq!(
            word(&g, 1, w),
            if tsp { b | 1 << 14 } else { b },
            "textured {w}"
        );
    }
    g.r.set_tsp_or(0);
    g.set(0, Some(flat));
    g.set(1, Some(textured));
    for (w, &b) in f0.iter().enumerate() {
        assert_eq!(word(&g, 0, w), b);
    }
    for (w, &b) in t0.iter().enumerate() {
        assert_eq!(word(&g, 1, w), b);
    }
}

/// Two renderers on one core (a measurement image's case): after one has
/// drawn, the other's shadow of the core's registers is stale and its next
/// frame draws the first one's lists, unless it is told the core was taken
/// (`core_taken`: the core set up again before it draws).
#[test]
fn two_renderers_on_one_core() {
    let small = rp_vram_map::Region {
        name: "second renderer's lists",
        at: 0x0034_0000,
        size: 0x0001_0000,
        align: 0x1000,
    };
    let mut g = rig(480, 640);
    let mut r2 = Renderer::new_in(&mut g.pool, 480, 640, small, rp_vram_map::PM_TABLE).unwrap();
    let frame2 = |r2: &mut Renderer, g: &mut Rig| {
        let due = r2
            .render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL)
            .expect("render")
            .expect("something to render");
        g.clock.set(due);
        loop {
            match r2.poll(&mut g.gpu, &mut g.mem, &mut g.clock) {
                Poll::Done(_) => break,
                Poll::Wait(at) => g.clock.set(at),
                p => panic!("{p:?}"),
            }
        }
    };
    // The first renderer draws a blue square top left, the second a red
    // one bottom right, on the same grey background.
    g.r.set_background(Some(GREY)).unwrap();
    g.set(0, Some(square(0, 0, 64, Paint::Flat(BLUE))));
    r2.set_background(Some(GREY)).unwrap();
    r2.set(&mut g.mem, 0, Some(&square(400, 560, 64, Paint::Flat(RED))))
        .unwrap();
    g.frame();
    assert_eq!(g.px(10, 10) & 0xFF_FFFF, BLUE & 0xFF_FFFF);
    frame2(&mut r2, &mut g);
    assert_eq!(g.px(410, 570) & 0xFF_FFFF, RED & 0xFF_FFFF);
    assert_eq!(
        g.px(10, 10) & 0xFF_FFFF,
        GREY & 0xFF_FFFF,
        "the second's picture"
    );
    // Back to the first without telling it: the core still holds the
    // second's region array, so its frame draws the second's picture.
    g.r.invalidate_all();
    g.frame();
    assert_eq!(
        g.px(410, 570) & 0xFF_FFFF,
        RED & 0xFF_FFFF,
        "the stale shadow's frame"
    );
    // Told, it draws its own.
    g.r.core_taken();
    g.r.invalidate_all();
    g.frame();
    assert_eq!(
        g.px(10, 10) & 0xFF_FFFF,
        BLUE & 0xFF_FFFF,
        "after core_taken"
    );
    assert_eq!(
        g.px(410, 570) & 0xFF_FFFF,
        GREY & 0xFF_FFFF,
        "after core_taken"
    );
    // And the second likewise.
    r2.core_taken();
    r2.invalidate_all();
    frame2(&mut r2, &mut g);
    assert_eq!(
        g.px(410, 570) & 0xFF_FFFF,
        RED & 0xFF_FFFF,
        "the second after core_taken"
    );
    assert_eq!(
        g.px(10, 10) & 0xFF_FFFF,
        GREY & 0xFF_FFFF,
        "the second after core_taken"
    );
    assert!(r2.release(&mut g.pool));
}

/// A render looked at by work that runs past its end, then polled 5 ms
/// late: its time is when it was seen done, not when the poll came, and a
/// glance before its first look reads nothing.
#[test]
fn a_glance_keeps_when_a_render_ended_for_a_late_poll() {
    let mut g = rig(480, 640);
    g.r.set_background(Some(GREY)).unwrap();
    g.set(0, Some(square(0, 0, 480, Paint::Flat(BLUE))));
    let s = g.frame();
    g.r.invalidate_all();
    let due =
        g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL)
            .unwrap()
            .unwrap();
    g.r.glance(&mut g.gpu, &mut g.clock);
    assert_eq!(g.r.pending.unwrap().seen, None);
    let began = g.r.pending.unwrap().start;
    let end = due.wrapping_add(s.predicted_us);
    g.clock.set(end);
    g.r.glance(&mut g.gpu, &mut g.clock);
    g.clock.set(end.wrapping_add(5_000));
    let Poll::Done(st) = g.r.poll(&mut g.gpu, &mut g.mem, &mut g.clock) else {
        panic!("not done");
    };
    let seen = end.wrapping_sub(began);
    assert!(
        st.done_us >= seen && st.done_us < seen + 1_000,
        "{st:?}, {seen}"
    );
}

/// The pace learned (GC2CP: at divide 1 every frame waited to a
/// prediction fitted at Windows Mobile's clock): with the core twice as
/// fast as predicted, a few frames in the end is seen within a few percent
/// of the real time, not at the prediction; slowed again, it follows.
#[test]
fn the_poll_learns_the_cores_real_pace() {
    let mut g = rig(480, 640);
    g.r.set_background(Some(GREY)).unwrap();
    g.set(0, Some(square(0, 0, 480, Paint::Flat(BLUE))));
    g.gpu.time_q8 = 128;
    let mut s = g.frame();
    let real = s.predicted_us / 2;
    assert!(s.done_us >= real);
    for _ in 0..8 {
        g.r.invalidate_all();
        s = g.frame();
    }
    assert!(
        s.done_us >= real && s.done_us <= real + real / 16,
        "seen done at {} us, the render {real} us",
        s.done_us
    );
    // C92: the last look that saw it running bounds it from below.
    assert!(
        s.running_us > 0 && s.running_us < real,
        "last seen running at {} us, the render {real} us",
        s.running_us
    );
    g.gpu.time_q8 = 256;
    for _ in 0..8 {
        g.r.invalidate_all();
        s = g.frame();
    }
    let real = s.predicted_us;
    assert!(
        s.done_us >= real && s.done_us <= real + real / 16,
        "slowed: seen done at {} us, the render {real} us",
        s.done_us
    );
}

/// A scene opened again ([`Renderer::reset`]) keeps the pace: its first
/// render is seen done on time, not at the prediction's (each list drag on
/// the X51v lost up to 19 ms a frame to it, today-0103). A new renderer
/// starts near the X51v's pace.
#[test]
fn a_scene_opened_again_keeps_the_learned_pace() {
    let mut g = rig(480, 640);
    g.r.set_background(Some(GREY)).unwrap();
    g.gpu.time_q8 = 96;
    let on_time = |s: FrameStats, what: &str| {
        let real = s.predicted_us * 96 / 256;
        assert!(
            s.done_us >= real && s.done_us <= real + real / 8,
            "{what}: seen done at {} us, the render {real} us",
            s.done_us
        );
    };
    g.set(0, Some(square(0, 0, 480, Paint::Flat(BLUE))));
    on_time(g.frame(), "a new renderer's first");
    g.gpu.time_q8 = 48;
    for _ in 0..8 {
        g.r.invalidate_all();
        g.frame();
    }
    let (params, table) = (g.r.params, g.r.pm_table);
    assert!(g.r.release_in_place(&mut g.pool));
    assert!(g.r.reset(&mut g.pool, (480, 640), params, table));
    g.r.set_background(Some(GREY)).unwrap();
    g.set(0, Some(square(0, 0, 480, Paint::Flat(BLUE))));
    let s = g.frame();
    let real = s.predicted_us * 48 / 256;
    assert!(
        s.done_us >= real && s.done_us <= real + real / 8,
        "opened again: seen done at {} us, the render {real} us",
        s.done_us
    );
}

/// GC2CP's light switch and split render (`rp-gpubench`, R78 item 2): a
/// renderer told only that its registers were taken draws its own lists
/// again with no core reset, and a render prepared (lists written) while
/// another renderer's frame is in flight, started after it, draws what
/// `render` draws. Prepare is refused while the core needs setting up.
#[test]
fn registers_taken_and_a_prepared_render() {
    let small = rp_vram_map::Region {
        name: "second renderer's lists",
        at: 0x0034_0000,
        size: 0x0001_0000,
        align: 0x1000,
    };
    let mut g = rig(480, 640);
    let mut r2 = Renderer::new_in(&mut g.pool, 480, 640, small, rp_vram_map::PM_TABLE).unwrap();
    let wait = |r: &mut Renderer, g: &mut Rig, due: u32| {
        g.clock.set(due);
        loop {
            match r.poll(&mut g.gpu, &mut g.mem, &mut g.clock) {
                Poll::Done(_) => break,
                Poll::Wait(at) => g.clock.set(at),
                p => panic!("{p:?}"),
            }
        }
    };
    assert_eq!(
        r2.prepare(&mut g.gpu, &mut g.mem, &mut g.clock, FULL),
        Err(Error::Busy),
        "the core not set up for it"
    );
    g.r.set_background(Some(GREY)).unwrap();
    g.set(0, Some(square(0, 0, 64, Paint::Flat(BLUE))));
    r2.set_background(Some(GREY)).unwrap();
    r2.set(&mut g.mem, 0, Some(&square(400, 560, 64, Paint::Flat(RED))))
        .unwrap();
    g.frame();
    let due = r2
        .render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL)
        .unwrap()
        .unwrap();
    wait(&mut r2, &mut g, due);
    assert_eq!(g.px(410, 570) & 0xFF_FFFF, RED & 0xFF_FFFF);
    // Back to the first, told only that its registers were taken.
    let resets = (g.r.core_resets(), r2.core_resets());
    g.r.registers_taken();
    g.r.invalidate_all();
    g.frame();
    assert_eq!(g.px(10, 10) & 0xFF_FFFF, BLUE & 0xFF_FFFF, "its own lists");
    assert_eq!(
        g.px(410, 570) & 0xFF_FFFF,
        GREY & 0xFF_FFFF,
        "its own lists"
    );
    // The second's lists written while the first renders, started after.
    g.r.invalidate_all();
    let due =
        g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL)
            .unwrap()
            .unwrap();
    r2.invalidate_all();
    assert_eq!(
        r2.prepare(&mut g.gpu, &mut g.mem, &mut g.clock, FULL),
        Ok(true)
    );
    g.clock.set(due);
    while let Poll::Wait(at) = g.r.poll(&mut g.gpu, &mut g.mem, &mut g.clock) {
        g.clock.set(at);
    }
    r2.registers_taken();
    let due = r2
        .start_prepared(&mut g.gpu, &mut g.clock)
        .unwrap()
        .unwrap();
    wait(&mut r2, &mut g, due);
    assert_eq!(g.px(410, 570) & 0xFF_FFFF, RED & 0xFF_FFFF, "prepared");
    assert_eq!(g.px(10, 10) & 0xFF_FFFF, GREY & 0xFF_FFFF, "prepared");
    assert_eq!(
        (g.r.core_resets(), r2.core_resets()),
        resets,
        "no core set-up for either"
    );
    assert_eq!(
        r2.start_prepared(&mut g.gpu, &mut g.clock),
        Ok(None),
        "nothing prepared"
    );
    assert!(r2.release(&mut g.pool));
}

#[test]
fn diagonal_flip_splits_the_quad_the_other_way() {
    let d = square(100, 100, 200, Paint::Flat(BLUE));
    let (w, n, kind) = encode(&d, Objects::Triangles, false, 0);
    let (f, nf, kindf) = encode(&d, Objects::Triangles, true, 0);
    assert_eq!((n, kind), (nf, kindf));
    assert_eq!(kind, Kind::Flat);
    let xy = |w: &[u32; SLOT_WORDS], t: usize, k: usize| {
        let at = t * m3::TRIANGLE_WORDS;
        (
            f32::from_bits(w[at + 2 + 2 * k]),
            f32::from_bits(w[at + 3 + 2 * k]),
        )
    };
    // As proven: (TL, TR, BL), (TR, BR, BL).
    assert_eq!(xy(&w, 0, 2), (100.0, 300.0));
    assert_eq!(xy(&w, 1, 0), (300.0, 100.0));
    // Flipped: (TL, TR, BR), (TL, BR, BL).
    assert_eq!(xy(&f, 0, 2), (300.0, 300.0));
    assert_eq!(xy(&f, 1, 0), (100.0, 100.0));
    assert_eq!(xy(&f, 1, 1), (300.0, 300.0));
    assert_eq!(xy(&f, 1, 2), (100.0, 300.0));
    // The outline and the colours are the same.
    for t in 0..2 {
        let at = t * m3::TRIANGLE_WORDS;
        assert_eq!(w[at], f[at]);
        assert_eq!(w[at + 1], f[at + 1]);
        assert_eq!(w[at + 14..at + 17], f[at + 14..at + 17]);
    }
}

#[test]
fn vertex_rotate_and_flat_xor() {
    let d = square(100, 100, 200, Paint::Flat(BLUE));
    let (w, _, _) = encode(&d, Objects::Triangles, false, 0);
    let (r, _, _) = encode(&d, Objects::Triangles, false, 1);
    let at = |w: &[u32; SLOT_WORDS], t: usize, k: usize| {
        let a = t * m3::TRIANGLE_WORDS;
        (w[a + 2 + 2 * k], w[a + 3 + 2 * k], w[a + 14 + k])
    };
    // Rotated one place: vertex k is the original's k + 1, both triangles.
    for t in 0..2 {
        for k in 0..3 {
            assert_eq!(at(&r, t, k), at(&w, t, (k + 1) % 3));
        }
    }
    let (r3, _, _) = encode(&d, Objects::Triangles, false, 3);
    assert_eq!(r3, w, "three places is none");
    // The flat XOR reaches the slot's words through `set`.
    let mut pool = Pool::new(POOL);
    let mut rr = Renderer::new(&mut pool, 480, 640).unwrap();
    rr.set_flat_xor(1, 1 << 9);
    assert_eq!(rr.flat_xor, (1, 1 << 9));
    rr.set_flat_xor(2, 1);
    assert_eq!(rr.flat_xor, (0, 0), "only the ISP and TSP words");
    rr.set_vertex_rotate(4);
    assert_eq!(rr.vertex_rotate, 1);
}

/// R78 item 3: each quad as one four-corner object ([`Objects::Quads`])
/// against two triangles, through the renderer and the model.
mod quad_objects {
    use super::*;

    /// A scene of every kind the renderer draws: a warped mesh (shared
    /// corners, no quad a parallelogram), Gouraud, textured point sampled
    /// and bilinear with wrap and mirror, blended, depth tested, alpha
    /// tested.
    fn scene(t: Texture, alpha: Texture) -> Vec<Draw> {
        let corner = |gx: i32, gy: i32| {
            let wobble = |a: i32, b: i32| ((a * 7 + b * 13) % 11 - 5) * SUB * 3 + (a * 5 + b) % 16;
            let x = 480 * SUB * gx / 6 + if gx % 6 == 0 { 0 } else { wobble(gx, gy) };
            let y = 640 * SUB * gy / 5 + if gy % 5 == 0 { 0 } else { wobble(gy, gx) };
            Point { x, y }
        };
        let mut v = Vec::new();
        for gy in 0..5 {
            for gx in 0..6 {
                let c = [
                    corner(gx, gy),
                    corner(gx + 1, gy),
                    corner(gx + 1, gy + 1),
                    corner(gx, gy + 1),
                ];
                let k = (gy * 6 + gx) as u32;
                let col = 0xFF00_0000 | k.wrapping_mul(0x0012_3457) & 0x00FF_FFFF;
                let paint = match k % 4 {
                    0 => Paint::Flat(col),
                    1 => Paint::Gouraud([col, !col | 0xFF00_0000, col ^ 0x00FF_00FF, RED]),
                    2 => Paint::Texture {
                        tex: t.with_modes(address::WRAP, address::MIRROR),
                        uv: c.map(|p| (p.x * 40, p.y * 33)),
                        tint: 0xFFFF_FFFF,
                    },
                    _ => Paint::Texture {
                        tex: t.with_linear(true),
                        uv: c.map(|p| (p.x * 9, p.y * 11)),
                        tint: col,
                    },
                };
                let mut d = Draw::rect(0, 0, 1, 1, paint);
                d.corners = c;
                v.push(d);
            }
        }
        // Over the mesh: a translucent band, a depth-tested pair, a
        // cut-out sprite, a slanted textured quad.
        v.push(Draw::rect(30, 200, 420, 90, Paint::Flat(0x80FF_FFFF)).over());
        let z = |mode, write, z| Depth { mode, write, z };
        v.push(
            Draw::rect(60, 400, 200, 120, Paint::Flat(BLUE)).with_depth(z(
                depth::ALWAYS,
                true,
                0x8000,
            )),
        );
        v.push(
            Draw::rect(160, 450, 200, 120, Paint::Flat(RED)).with_depth(z(
                depth::GREATER,
                false,
                0x4000,
            )),
        );
        v.push(
            Draw::rect(300, 60, 128, 128, Paint::texture(alpha)).with_alpha_test(AlphaTest {
                func: depth::GREATER,
                reference: 0x80,
            }),
        );
        let mut slant = Draw::rect(0, 0, 1, 1, Paint::texture(t));
        slant.corners = [
            Point::px(20, 20),
            Point::px(250, 45),
            Point::px(230, 170),
            Point::px(5, 140),
        ];
        v.push(slant.over());
        v
    }

    fn textures(g: &mut Rig) -> (Texture, Texture) {
        let t = columns(g);
        let texels: Vec<u16> = (0..64u16)
            .map(|i| {
                if (i % 8 + i / 8) % 3 == 0 {
                    0x0F0F
                } else {
                    0xF0F0 | i
                }
            })
            .collect();
        let a = upload(&mut g.pool, &mut g.mem, 0, format::ARGB4444, &texels).unwrap();
        (t, a)
    }

    fn picture(g: &Rig) -> Vec<u32> {
        (0..640)
            .flat_map(|y| (0..480).map(move |x| (x, y)))
            .map(|(x, y)| g.px(x, y))
            .collect()
    }

    /// The scene drawn with `objects` (the diagonal flipped or not): its
    /// picture and the frame's words.
    fn draw(objects: Objects, flip: bool) -> (Vec<u32>, FrameStats) {
        let mut g = rig(480, 640);
        g.r.set_background(Some(GREY)).unwrap();
        g.r.set_objects(objects);
        g.r.set_diagonal_flip(flip);
        let (t, a) = textures(&mut g);
        for (k, d) in scene(t, a).iter().enumerate() {
            g.set(k, Some(*d));
        }
        let s = g.frame();
        (picture(&g), s)
    }

    #[test]
    fn a_four_corner_object_draws_what_its_two_triangles_draw() {
        for flip in [false, true] {
            let (want, tris) = draw(Objects::Triangles, flip);
            let (got, quads) = draw(Objects::Quads, flip);
            let wrong = got.iter().zip(&want).filter(|(a, b)| a != b).count();
            // Unflipped, each triangle keeps its corners' order: exact. The
            // flipped diagonal (a measurement's, run GC2BU) can't: a strip's
            // diagonal is `v1`-`v2`, so its first triangle leads with
            // another corner and the model's sums round otherwise at exact
            // ties (26 pixels of 307,200 here since CR1, 2026-12-04: the
            // tinted opaque quads show their texels' colour unmodulated, as
            // the X51v draws them, so a tie's texel shows whole; 10 before).
            let most = if flip { 32 } else { 0 };
            assert!(wrong <= most, "flip {flip}: {wrong} pixels differ");
            assert_eq!((quads.tiles, quads.quads), (tris.tiles, tris.quads));
            // Fewer words: a third of each quad's objects, and one list word
            // an entry in place of two.
            assert!(quads.mem_words < tris.mem_words, "{quads:?} {tris:?}");
        }
        // The flipped diagonal draws differently (the test can see it).
        assert_ne!(draw(Objects::Quads, false).0, draw(Objects::Quads, true).0);
    }

    #[test]
    fn a_quad_takes_22_or_33_words_and_one_list_word() {
        let mut g = rig(480, 640);
        let t = columns(&mut g);
        g.r.set_objects(Objects::Quads);
        let before = g.r.mem_words;
        g.set(0, Some(square(8, 16, 8, Paint::Flat(RED))));
        assert_eq!(g.r.mem_words - before, 22);
        g.set(1, Some(square(8, 16, 8, Paint::texture(t))));
        assert_eq!(g.r.mem_words - before, 22 + 33);
        g.r.set_objects(Objects::Triangles);
        g.set(2, Some(square(8, 16, 8, Paint::Flat(RED))));
        g.set(3, Some(square(8, 16, 8, Paint::texture(t))));
        assert_eq!(g.r.mem_words - before, 22 + 33 + 34 + 52);
        // Tile (1, 1)'s list: background, one word for each quad slot, two
        // for each triangle slot, the end.
        let s = g.frame();
        assert_eq!(s.quads, 4);
        let at = g.r.lists[..g.r.nlists]
            .iter()
            .find(|l| l.mask == 0b1111)
            .expect("the four slots' list")
            .at;
        let words: Vec<u32> = (0..8)
            .map(|k| g.mem.load((g.r.params.at + at + 4 * k) as usize).unwrap())
            .collect();
        let slot = |s: u32| (SLOTS_AT + s * SLOT_BYTES) / 4;
        assert_eq!(
            words,
            [
                m3::STRIP_ONE_TRIANGLE | (BG_AT / 4),
                m3::STRIP_QUAD | slot(0),
                tex::STRIP_QUAD | slot(1),
                m3::STRIP_ONE_TRIANGLE | slot(2),
                m3::STRIP_ONE_TRIANGLE | (slot(2) + 17),
                tex::STRIP_GAME | slot(3),
                tex::STRIP_GAME | (slot(3) + 26),
                m3::END,
            ]
        );
    }

    #[test]
    fn switching_forms_rewrites_the_slot_and_its_lists() {
        let mut g = rig(480, 640);
        g.r.set_objects(Objects::Triangles);
        g.r.set_background(Some(GREY)).unwrap();
        let d = square(100, 100, 64, Paint::Flat(BLUE));
        g.set(0, Some(d));
        g.frame();
        let want = picture(&g);
        g.r.set_objects(Objects::Quads);
        let before = g.r.mem_words;
        g.set(0, Some(d));
        assert_eq!(
            g.r.mem_words - before,
            22,
            "the same draw in the other form is written"
        );
        let s = g.frame();
        assert!(s.lists > 0, "lists naming the slot written again");
        assert_eq!(picture(&g), want);
    }

    #[test]
    fn the_quad_words_sit_where_dells_rectangle_has_them() {
        // `ddi_2700g.dll` 0x02117d9c / 0x02118414 / 0x02118608: flat x/y
        // from word 2, z 10-13, 1/w 14-17 (1.0), colours 18-21; textured
        // TEX0-2 1-3, TSP 4, x/y from 5, z 13-16, 1/w 17-20, then colour,
        // u, v from 21, 3 words a corner, 0x21 words in all.
        let f = |v: f32| v.to_bits();
        let v = |k: u32| m3::Vertex {
            x: k as f32,
            y: 10.0 + k as f32,
            z: 0.5,
            rhw: 1.0,
            argb: 0xC0 + k,
        };
        let w = m3::quad(1, 2, &[v(0), v(1), v(2), v(3)]);
        assert_eq!(w.len(), 22);
        assert_eq!(&w[..4], &[1, 2, f(0.0), f(10.0)]);
        assert_eq!(w[8..10], [f(3.0), f(13.0)]);
        assert_eq!(w[10..14], [f(0.5); 4]);
        assert_eq!(w[14..18], [f(1.0); 4]);
        assert_eq!(w[18..22], [0xC0, 0xC1, 0xC2, 0xC3]);
        let tv = |k: u32| tex::Vertex {
            x: k as f32,
            y: 10.0 + k as f32,
            z: 0.5,
            rhw: 1.0,
            argb: 0xC0 + k,
            u: 0.25 * k as f32,
            v: 0.125 * k as f32,
        };
        let w = tex::quad(1, [2, 3, 4], 5, &[tv(0), tv(1), tv(2), tv(3)]);
        assert_eq!(w.len(), 0x21);
        assert_eq!(&w[..7], &[1, 2, 3, 4, 5, f(0.0), f(10.0)]);
        assert_eq!(w[11..13], [f(3.0), f(13.0)]);
        assert_eq!(w[13..17], [f(0.5); 4]);
        assert_eq!(w[17..21], [f(1.0); 4]);
        assert_eq!(w[21..24], [0xC0, f(0.0), f(0.0)]);
        assert_eq!(w[30..33], [0xC3, f(0.75), f(0.375)]);
    }
}

/// R88: the per-tile set-up's shortcuts (the hashed list cache, its kept
/// counts and costs, region entries kept on a whole frame again) never
/// change what is drawn or predicted.
mod set_up {
    use super::*;

    fn picture(g: &Rig, t: Target) -> Vec<u32> {
        let p = t.picture;
        (0..u32::from(p.h))
            .flat_map(|y| (0..u32::from(p.w)).map(move |x| (x, y)))
            .map(|(x, y)| g.mem.px(p.at, p.stride, x, y))
            .collect()
    }

    const SECOND: Target = Target {
        picture: Picture::bench32(1),
        x: 0,
        y: 0,
    };

    #[test]
    fn a_whole_frame_again_stores_no_region_word() {
        let mut g = rig(480, 640);
        g.r.set_tile_order(TileOrder::Checker);
        let t = columns(&mut g);
        for k in 0..30 {
            let (x, y) = ((k % 5) * 96 + 3, (k / 5) * 106 + 5);
            let p = if k % 3 == 0 {
                Paint::texture(t)
            } else {
                Paint::Flat(0xFF00_0000 | (k as u32 * 0x0001_0203))
            };
            g.set(k, Some(Draw::rect(x as i32, y as i32, 90, 100, p)));
        }
        let first = g.frame();
        assert_eq!(first.tiles, 2400);
        let want = picture(&g, FULL);
        // The same scene, every tile again: nothing stored at all.
        g.r.invalidate_all();
        let again = g.frame();
        assert_eq!(again.tiles, 2400);
        assert_eq!((again.mem_words, again.lists), (0, 0), "{again:?}");
        assert_eq!(
            (again.quads, again.predicted_us),
            (first.quads, first.predicted_us)
        );
        // Drawn again over a poisoned picture: every tile right.
        g.mem
            .fill(SCREEN.at, SCREEN.stride, (0, 0, 480, 640), 0x5A5A_5A5A);
        g.r.invalidate_all();
        g.frame();
        assert_eq!(picture(&g, FULL), want);
        // One quad moved: only the entries of the tiles it left and reached
        // (and its lists) stored.
        g.set(7, Some(Draw::rect(200, 200, 40, 40, Paint::Flat(RED))));
        g.r.invalidate_all();
        let moved = g.frame();
        let touched = 2 * (12 + 12 * 7); // the old rect 12 x 7 tiles, the new 6 x 3 inside it
        assert!(moved.mem_words <= touched as u32 + 64, "{moved:?}");
        assert!(moved.mem_words > 0);
        // Another order: every entry again.
        g.r.set_tile_order(TileOrder::Rows);
        g.r.invalidate_all();
        assert!(g.frame().mem_words >= 4800);
        g.r.invalidate_all();
        assert_eq!(g.frame().mem_words, 0);
    }

    /// A fresh renderer's frame of the same scene: its picture and stats.
    fn fresh(
        draws: &[Option<Draw>],
        bg: Option<u32>,
        order: TileOrder,
        tex: &[u32],
        t: Texture,
    ) -> (Vec<u32>, FrameStats) {
        let mut f = rig(480, 640);
        f.mem.store(t.at as usize, tex);
        f.r.set_background(bg).unwrap();
        f.r.set_tile_order(order);
        for (k, d) in draws.iter().enumerate() {
            f.set(k, *d);
        }
        let s = f.frame();
        // Then each tile row alone (60 tiles: never more sets of quads than
        // the cache holds), so the picture compared never depends on a list
        // given up and made again.
        for y in 0..40 {
            f.r.invalidate(0, y * 16, 480, 16);
            f.frame();
        }
        (picture(&f, FULL), s)
    }

    #[test]
    fn every_shortcut_draws_and_predicts_what_a_fresh_renderer_does() {
        // A few large quads (the cache never fills), then all 64 slots of
        // small ones (more sets of quads than it holds: lists given up and
        // made again every frame).
        let lists = shortcuts(12, 200, 60);
        assert!(lists < LISTS, "{lists}");
        let lists = shortcuts(64, 180, 40);
        assert!(lists >= LISTS, "the cache must fill: {lists}");
    }

    /// The randomised run over `n` slots of quads up to `side` pixels,
    /// `steps` frames; the most lists the cache held.
    fn shortcuts(n: usize, side: u32, steps: usize) -> usize {
        let mut g = rig(480, 640);
        let t = columns(&mut g);
        let tex: Vec<u32> = (0..t.bytes() / 4)
            .map(|k| g.mem.load((t.at + 4 * k) as usize).unwrap())
            .collect();
        let orders = [
            TileOrder::Rows,
            TileOrder::Checker,
            TileOrder::Interleaved,
            TileOrder::Reversed,
        ];
        let mut draws: [Option<Draw>; 64] = [None; 64];
        let draws = &mut draws[..n];
        let mut most = 0;
        // Every slot filled from the start: small quads scattered over
        // one another.
        let mut fill = 0x2545_F491u32;
        for (k, d) in draws.iter_mut().enumerate() {
            fill = fill.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let h = fill >> 8;
            let (x, y) = ((h % 470) as i32, ((h >> 9) % 630) as i32);
            let (w, hh) = (8 + (h % side) as i32, 8 + ((h >> 4) % side) as i32);
            *d = Some(Draw::rect(x, y, w, hh, Paint::Flat(0xFF00_0000 | h)));
            g.set(k, *d);
        }
        let mut bg = Some(GREY);
        g.r.set_background(bg).unwrap();
        let mut order = TileOrder::Rows;
        let mut seed = 0x9E37_79B9u32;
        let mut next = |m: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % m
        };
        for step in 0..steps {
            // A change or two, then a frame into one target or the other.
            for _ in 0..1 + next(2) {
                match next(10) {
                    0..=5 => {
                        let k = next(n as u32) as usize;
                        draws[k] = if next(6) == 0 {
                            None
                        } else {
                            let (x, y) = (next(500) as i32 - 20, next(660) as i32 - 20);
                            let (w, h) = (8 + next(side) as i32, 8 + next(side) as i32);
                            let paint = match next(3) {
                                0 => Paint::Flat(0xFF00_0000 | next(0x0100_0000)),
                                1 => Paint::Gouraud([RED, BLUE, GREY, 0xFF00_FF00]),
                                // Textured at another scale: another cost.
                                _ => Paint::Texture {
                                    tex: t,
                                    uv: [
                                        (0, 0),
                                        (UV_ONE * (1 + next(4) as i32), 0),
                                        (UV_ONE, UV_ONE),
                                        (0, UV_ONE),
                                    ],
                                    tint: 0xFFFF_FFFF,
                                },
                            };
                            let d = Draw::rect(x, y, w, h, paint);
                            Some(if next(4) == 0 { d.over() } else { d })
                        };
                        g.set(k, draws[k]);
                    }
                    6 => {
                        order = orders[next(4) as usize];
                        g.r.set_tile_order(order);
                    }
                    7 => {
                        bg = if bg.is_some() && next(3) == 0 {
                            None
                        } else {
                            Some(0xFF00_0000 | next(0x0100_0000))
                        };
                        g.r.set_background(bg).unwrap();
                    }
                    8 => g.r.set_objects(if next(2) == 0 {
                        Objects::Quads
                    } else {
                        Objects::Triangles
                    }),
                    _ => g.r.invalidate(next(480) as i32, next(640) as i32, 40, 40),
                }
            }
            if bg.is_none() {
                // The quads must cover what's rendered: a full-screen one
                // first.
                draws[0] = Some(Draw::rect(0, 0, 480, 640, Paint::Flat(BLUE)));
                g.set(0, draws[0]);
            }
            g.r.invalidate_all();
            let target = if step % 3 == 2 { SECOND } else { FULL };
            let s = g.frame_into(target);
            most = most.max(g.r.nlists);
            assert!(g.r.cache_ok(), "step {step}: the list cache's chains broke");
            let (want, ws) = fresh(draws, bg, order, &tex, t);
            let wrong = picture(&g, target)
                .iter()
                .zip(&want)
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(wrong, 0, "step {step}");
            assert_eq!(
                (s.tiles, s.quads, s.predicted_us),
                (ws.tiles, ws.quads, ws.predicted_us),
                "step {step}"
            );
        }
        most
    }
}

#[test]
fn a_quad_off_the_screen_stores_nothing_until_it_shows() {
    // R78 item 4: the renderer's slots.
    let mut g = rig(480, 640);
    g.r.set_background(Some(GREY)).unwrap();
    g.frame();
    let before = g.r.mem_words;
    g.set(0, Some(square(-300, 100, 64, Paint::Flat(BLUE))));
    g.set(1, Some(square(100, 900, 64, Paint::Flat(RED))));
    assert_eq!(
        g.r.mem_words, before,
        "nothing stored for quads off the screen"
    );
    assert_eq!(
        g.r.render(&mut g.gpu, &mut g.mem, &mut g.clock, FULL),
        Ok(None)
    );
    // Moved on: written, drawn; moved off and back to the same place:
    // written again (its words were never overwritten, but nothing relies
    // on that).
    g.set(0, Some(square(100, 100, 64, Paint::Flat(BLUE))));
    assert_eq!(g.r.mem_words - before, 22);
    g.frame();
    assert_eq!(
        (g.px(100, 100), g.px(163, 163), g.px(164, 100)),
        (BLUE, BLUE, GREY)
    );
    g.set(0, Some(square(-300, 100, 64, Paint::Flat(BLUE))));
    g.frame();
    assert_eq!(g.px(100, 100), GREY);
    g.set(0, Some(square(100, 100, 64, Paint::Flat(BLUE))));
    g.frame();
    assert_eq!(g.px(100, 100), BLUE);
}

/// R414: the rows ring holds content row y in texel row y mod 512,
/// twiddled; a strip crossing the ring's bottom wraps to its top, pairs
/// and lone rows alike, and nothing else in the ring changes.
#[test]
fn the_rows_ring_wraps_its_strips_twiddled() {
    let mut g = rig(480, 640);
    let t = ring(&mut g.pool).unwrap();
    assert_eq!((t.side(), t.bytes()), (512, 1 << 20));
    assert_eq!(
        (u32::from(t.u_mode), u32::from(t.v_mode)),
        (address::CLAMP, address::WRAP)
    );
    for i in 0..4096 {
        let (x, y) = untwiddle(i);
        assert_eq!(twiddle(x, y), i);
    }
    let texel = |g: &Rig, x: u32, y: u32| g.mem.load((t.at + 4 * twiddle(x, y)) as usize).unwrap();
    // Content rows 1021..1028: texel rows 509, 510, 511, 0, 1, 2, 3 (odd
    // start: a lone row, then pairs, a lone row at the end).
    let w = 480;
    let strip: Vec<u32> = (0..7 * w).map(|i| 0x8000_0000 | i).collect();
    for y in [508, 4] {
        g.mem
            .store((t.at + 4 * twiddle(0, y)) as usize, &[0x1234_5678]);
    }
    assert!(ring_store(&mut g.mem, &t, 1021, &strip, (w, w as usize, 7)));
    for k in 0..7u32 {
        let y = (1021 + k) % 512;
        for x in [0, 1, 2, 239, 478, 479] {
            assert_eq!(texel(&g, x, y), 0x8000_0000 | (k * w + x), "row {k} x {x}");
        }
    }
    assert_eq!(texel(&g, 0, 508), 0x1234_5678, "above the strip");
    assert_eq!(texel(&g, 0, 4), 0x1234_5678, "below it");
    // Negative content rows (a list pulled down) wrap the other way.
    assert!(ring_store(
        &mut g.mem,
        &t,
        -1,
        &strip[..w as usize],
        (w, w as usize, 1)
    ));
    assert_eq!(texel(&g, 5, 511), 0x8000_0005);
    // A narrower strip of a wider buffer: its stride kept.
    assert!(ring_store(
        &mut g.mem,
        &t,
        600,
        &strip[3..],
        (8, w as usize, 2)
    ));
    assert_eq!(texel(&g, 0, 88), 0x8000_0003);
    assert_eq!(texel(&g, 7, 89), 0x8000_0000 | (w + 10));
    // Refused: too wide, short, a stride under the width.
    assert!(!ring_store(&mut g.mem, &t, 0, &[0; 513], (513, 513, 1)));
    assert!(!ring_store(
        &mut g.mem,
        &t,
        0,
        &strip[..w as usize + 1],
        (w, w as usize, 2)
    ));
    assert!(!ring_store(&mut g.mem, &t, 0, &strip, (w, 8, 2)));
}

#[test]
fn a_selection_lists_each_tile_only_the_objects_its_kind_allows() {
    // Two whole-target quads; kinds 0 red only, 1 blue only, 2 both
    // (blue over red), 3 neither (the background).
    let mut g = rig(32, 32);
    g.set(0, Some(Draw::rect(0, 0, 32, 32, Paint::Flat(RED))));
    g.set(1, Some(Draw::rect(0, 0, 32, 32, Paint::Flat(BLUE))));
    g.r.set_select(Some([0b01, 0b10, 0b11, 0]));
    for (x, k) in [(0, 0), (1, 1), (2, 2), (3, 3)] {
        g.r.set_kind(x, 0, k);
        g.r.set_kind(x, 1, 3 - k);
    }
    let s = g.frame_into(Target {
        picture: SCREEN,
        x: 0,
        y: 0,
    });
    assert_eq!(s.tiles, 8);
    for (x, want) in [(0, RED), (1, BLUE), (2, BLUE), (3, 0xFF00_0000)] {
        assert_eq!(g.px(x * 8 + 3, 5), want, "row 0 tile {x}");
    }
    for (x, want) in [(0, 0xFF00_0000), (1, BLUE), (2, BLUE), (3, RED)] {
        assert_eq!(g.px(x * 8 + 3, 20), want, "row 1 tile {x}");
    }
    // Kinds alone mark nothing; a tile invalidated takes its new list.
    g.r.set_kind(0, 0, 3);
    assert_eq!(g.r.dirty(), 0);
    g.r.invalidate(0, 0, 8, 16);
    g.frame_into(FULL);
    assert_eq!(g.px(3, 5), 0xFF00_0000);
    assert_eq!(g.px(11, 5), BLUE, "untouched");
    // A quiet set marks nothing; off again, every touching quad.
    g.r.set_quiet(&mut g.mem, 1, None).unwrap();
    assert_eq!(g.r.dirty(), 0);
    g.r.set_select(None);
    g.r.invalidate_all();
    g.frame_into(FULL);
    assert_eq!(g.px(3, 5), RED);
}

/// What tile `k`'s entry in the region array says: its first word, and the
/// words of the list it names.
fn listed(g: &Rig, k: u32) -> (u32, Vec<u32>) {
    let at = g.r.regions + 8 * k;
    let e = [
        g.mem.load(at as usize).unwrap(),
        g.mem.load(at as usize + 4).unwrap(),
    ];
    let base = m3::region_entry(0, 0, 0, false)[1];
    let mut list = (e[1] - base) as usize;
    let mut words = Vec::new();
    loop {
        let w = g.mem.load(list).unwrap();
        words.push(w);
        if w == m3::END {
            return (e[0], words);
        }
        list += 4;
    }
}

/// R817: a moving list's frames write only the region entries that name
/// another list, and the array, its lists, the sums and the pixels are those
/// of a renderer that writes it whole every frame, through kinds, quads that
/// move, change kind or cost, and a cache that overflows.
#[test]
fn a_moving_list_s_regions_are_the_whole_array_s_at_a_fraction_of_the_words() {
    let (mut g, mut whole) = (rig(480, 496), rig(480, 496));
    let mut seed = 0x9E37_79B9u32;
    let mut rnd = move |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    let allow = [0x3F, 0b1_0011, 0b10_0101, u64::MAX];
    let (mut few, mut all) = (0u64, 0u64);
    for step in 0..120u32 {
        let mut ops: Vec<(usize, Option<Draw>)> = Vec::new();
        if step == 0 {
            for s in 0..4 {
                ops.push((
                    s,
                    Some(Draw::rect(0, 0, 480, 496, Paint::Flat(RED + s as u32))),
                ));
            }
        }
        // every frame: a layer's words alone change
        ops.push((
            1,
            Some(Draw::rect(0, 0, 480, 496, Paint::Flat(BLUE ^ step))),
        ));
        if step % 7 == 3 {
            let (x, y) = (rnd(400) as i32, rnd(400) as i32);
            let d = Draw::rect(
                x,
                y,
                1 + rnd(79) as i32,
                1 + rnd(90) as i32,
                Paint::Flat(RED),
            );
            ops.push((
                4 + rnd(20) as usize,
                (rnd(4) != 0).then_some(if rnd(2) == 0 { d } else { d.over() }),
            ));
        }
        let (row, a, b) = (rnd(31), u64::from(rnd(u32::MAX)), u64::from(rnd(u32::MAX)));
        for r in [&mut g, &mut whole] {
            if step == 0 || step == 60 {
                r.r.set_select(Some(allow));
            }
            if step == 50 {
                r.r.set_select(None);
            }
            for (s, d) in &ops {
                r.set(*s, *d);
            }
            r.r.set_kind_row(row, [a << 20 | b, b << 9 ^ a]);
            r.r.set_kind(row, 30 - row, (a & 3) as u8);
            r.r.invalidate_all();
        }
        whole.r.regions_full = None;
        let (s, w) = (g.frame_into(FULL), whole.frame_into(FULL));
        assert_eq!(
            (s.tiles, s.quads, s.predicted_us),
            (w.tiles, w.quads, w.predicted_us),
            "step {step}"
        );
        for k in 0..60 * 31 {
            assert_eq!(listed(&g, k), listed(&whole, k), "step {step} tile {k}");
        }
        assert!(g.r.cache_ok());
        if step > 0 {
            few += u64::from(s.mem_words);
            all += u64::from(w.mem_words);
        }
    }
    assert!(few * 4 < all, "{few} words of {all}");
}

#[test]
fn a_row_of_tiles_reads_and_flips_as_its_tiles_do() {
    for cols in [1u32, 8, 31, 33, 60, 64] {
        let mut t = Tiles::new();
        let mut v = 0x9E37_79B9_7F4A_7C15u64;
        for y in 0..20 {
            v = v.rotate_left(7) ^ u64::from(y);
            let keep = u64::MAX >> (64 - cols);
            t.flip_row(y, cols, v);
            assert_eq!(t.row(y, cols), v & keep, "{cols} {y}");
            for x in 0..cols {
                assert_eq!(
                    t.has((y * cols + x) as usize),
                    v >> x & 1 != 0,
                    "{cols} {x} {y}"
                );
            }
            t.add_row(y, cols, 0b101);
            assert_eq!(t.row(y, cols), (v | 0b101) & keep);
            if y > 0 {
                let _ = t.row(y - 1, cols);
            }
        }
    }
}

#[test]
fn rows_stored_from_a_column_land_there_and_nowhere_else() {
    // R420's overlay: a box's columns only, from an odd column (a 2 x 2
    // block shared with the column left of the box), odd row count.
    let mut g = rig(480, 640);
    let t = ring(&mut g.pool).unwrap();
    let texel = |g: &Rig, x: u32, y: u32| g.mem.load((t.at + 4 * twiddle(x, y)) as usize).unwrap();
    for (x, y) in [(440, 6), (447, 6), (469, 8), (443, 3)] {
        g.mem
            .store((t.at + 4 * twiddle(x, y)) as usize, &[0x1234_5678]);
    }
    let (w, stride) = (26u32, 480usize);
    let strip: Vec<u32> = (0..5 * stride as u32).map(|i| 0x8000_0000 | i).collect();
    assert!(store_rows(&mut g.mem, &t, (443, 4), &strip, (w, stride, 5)));
    for k in 0..5u32 {
        for x in 0..w {
            assert_eq!(
                texel(&g, 443 + x, 4 + k),
                0x8000_0000 | (k * stride as u32 + x),
                "row {k} x {x}"
            );
        }
    }
    assert_eq!(texel(&g, 440, 6), 0x1234_5678, "left of the box");
    assert_eq!(texel(&g, 469, 8), 0x1234_5678, "right of it");
    assert_eq!(texel(&g, 443, 3), 0x1234_5678, "above it");
    // Past the side: refused, nothing written.
    assert!(!store_rows(
        &mut g.mem,
        &t,
        (500, 0),
        &strip,
        (13, stride, 1)
    ));
}

#[test]
fn the_rings_texels_blend_by_their_own_alpha() {
    // The ring sets alpha32 (TEX2's alpha word): its texel alpha blends,
    // where `upload32`'s textures stay opaque (R419: the device's answer
    // is owed; this is the model's).
    let mut g = rig(32, 32);
    let t = ring(&mut g.pool).unwrap();
    assert!(t.has_alpha() && t.alpha32);
    let strip = [0x8000_00FFu32; 32 * 2];
    assert!(ring_store(&mut g.mem, &t, 0, &strip, (32, 32, 2)));
    g.set(0, Some(Draw::rect(0, 0, 32, 32, Paint::Flat(RED))));
    let uv = [
        (0, 0),
        (UV_ONE / 16, 0),
        (UV_ONE / 16, UV_ONE / 256),
        (0, UV_ONE / 256),
    ];
    g.set(
        1,
        Some(
            Draw::rect(
                0,
                0,
                32,
                2,
                Paint::Texture {
                    tex: t,
                    uv,
                    tint: 0xFFFF_FFFF,
                },
            )
            .over(),
        ),
    );
    g.frame();
    // 0x80 of blue over red: (255 x 128 >> 8) each way, alpha blended
    // too (the device's 0xBF7F007F for this pair, the model's note).
    assert_eq!(g.px(5, 1), 0xBF7F_007F);
    let opaque = upload32(&mut g.pool, &mut g.mem, 0, &[0x8000_00FF; 64]).unwrap();
    assert!(!opaque.has_alpha());
}

/// A 32 x 64 ARGB8888 picture in row order (texel `(x, y)` =
/// `0xFF00_0000 | x << 16 | y << 8`), read in place as a texture.
fn rows_picture(g: &mut Rig) -> Texture {
    let t = Texture::rows_at(0, 2, 1, format::ARGB8888);
    assert_eq!((t.side(), t.height(), t.bytes()), (32, 64, 32 * 64 * 4));
    let at = g.pool.alloc(t.bytes(), 128).unwrap();
    for y in 0..64u32 {
        let row: Vec<u32> = (0..32u32).map(|x| 0xFF00_0000 | x << 16 | y << 8).collect();
        g.mem.store((at + 4 * 32 * y) as usize, &row);
    }
    Texture { at, ..t }
}

#[test]
fn a_row_order_picture_is_a_texture_as_it_stands() {
    // R491 / R31: GC2CI on the X51v read TEX0 bit 0 with TEX1 bit 29 as
    // rows at the declared width; 256 x 512 drew in order.
    let mut g = rig(480, 640);
    let t = rows_picture(&mut g);
    let [tex0, tex1, _] = t.words();
    assert_eq!(tex0 & TEX0_ROWS, TEX0_ROWS);
    assert_eq!(tex1 & 0x6000_0000, tex::TEX1_MIP_NEAREST);
    g.set(0, Some(Draw::rect(64, 64, 32, 64, Paint::texture(t))));
    g.frame();
    for (x, y) in [(0, 0), (31, 0), (0, 63), (17, 40), (31, 63)] {
        assert_eq!(
            g.px(64 + x, 64 + y),
            0xFF00_0000 | x << 16 | y << 8,
            "({x}, {y})"
        );
    }
}

#[test]
fn a_projected_quad_maps_its_texture_in_perspective() {
    // A page turned away (R491): its left edge near (w 1), its right edge
    // twice as far (w 2), drawn 100 -> 300 across. Perspective
    // interpolates u / w and 1 / w across the screen, so u = 0.5 sits where
    // s / 2 / (1 - s / 2) = 0.5, s = 2 / 3: x = 233.3 (the far half
    // squeezed), where an affine quad puts it at 200.
    let mut g = rig(480, 640);
    let t = rows_picture(&mut g);
    let corners = [
        Point::px(100, 100),
        Point::px(300, 150),
        Point::px(300, 250),
        Point::px(100, 300),
    ];
    let quad = |rhw| Draw {
        corners,
        paint: Paint::Projected {
            tex: t,
            uv: [(0, 0), (UV_ONE, 0), (UV_ONE, UV_ONE), (0, UV_ONE)],
            tints: [0xFFFF_FFFF; 4],
            rhw,
        },
        blend: None,
        depth: None,
        alpha: None,
    };
    let column = |g: &Rig, x: u32| (g.px(x, 200) >> 16) & 0xFF;
    g.set(0, Some(quad(projected_rhw([1.0, 2.0, 2.0, 1.0]))));
    g.frame();
    assert!(column(&g, 228) < 16 && column(&g, 238) >= 16, "perspective");
    // All corners alike: the affine quad Paint::Texture draws.
    g.set(0, Some(quad(projected_rhw([1.0; 4]))));
    g.frame();
    assert!(column(&g, 195) < 16 && column(&g, 205) >= 16, "affine");
}

#[test]
fn a_projected_quads_corner_colours_fade_its_reflection() {
    // The floor reflection (R491): the page's texture, alpha 0x60 at the
    // top corners and 0 at the bottom, blended over black: brightest at
    // the top, fading to nothing.
    let mut g = rig(480, 640);
    let t = rows_picture(&mut g);
    let d = Draw {
        corners: [
            Point::px(64, 64),
            Point::px(96, 64),
            Point::px(96, 128),
            Point::px(64, 128),
        ],
        paint: Paint::Projected {
            tex: t,
            uv: [(0, 0), (UV_ONE, 0), (UV_ONE, UV_ONE), (0, UV_ONE)],
            tints: [0x60FF_FFFF, 0x60FF_FFFF, 0x00FF_FFFF, 0x00FF_FFFF],
            rhw: projected_rhw([1.0; 4]),
        },
        blend: None,
        depth: None,
        alpha: None,
    }
    .over();
    g.set(
        0,
        Some(Draw::rect(0, 0, 480, 640, Paint::Flat(0xFF00_0000))),
    );
    g.set(1, Some(d));
    g.frame();
    let red = |y: u32| (g.px(95, y) >> 16) & 0xFF;
    assert!(
        red(65) > red(96) && red(96) > red(126),
        "{} {} {}",
        red(65),
        red(96),
        red(126)
    );
    assert!(red(65) <= 31 * 0x60 / 0xFF + 1);
}

/// A texture made texel by texel as it is written (`upload_from`, the
/// carousel's glow) draws exactly as the same picture held whole.
#[test]
fn a_texture_made_by_a_formula_draws_as_the_same_picture_held_whole() {
    let f = |x: u32, y: u32| (((x * 7) ^ (y * 13)) as u16) << 5 | (x + y) as u16 & 31;
    let mut g = rig(480, 640);
    let mut texels = [0u16; 64 * 64];
    for (i, t) in texels.iter_mut().enumerate() {
        *t = f((i % 64) as u32, (i / 64) as u32);
    }
    let held = upload(&mut g.pool, &mut g.mem, 3, format::RGB565, &texels).unwrap();
    let made = upload_from(&mut g.pool, &mut g.mem, 3, format::RGB565, &f).unwrap();
    assert_ne!(held.at, made.at);
    g.set(0, Some(square(0, 0, 64, Paint::texture(held))));
    g.set(1, Some(square(100, 0, 64, Paint::texture(made))));
    g.frame();
    for y in 0..64 {
        for x in 0..64 {
            assert_eq!(g.px(x, y), g.px(100 + x, y), "({x}, {y})");
        }
    }
    // A code past the largest, or a 32-bit format: refused as `upload`.
    assert!(upload_from(&mut g.pool, &mut g.mem, 8, format::RGB565, &f).is_none());
}

/// A list's layers slid to another row are, to the word, the layers set
/// there; a set after it writes its slot whole; and what isn't a textured
/// quad is never slid.
#[test]
fn layers_slid_are_the_layers_set_to_the_word() {
    let (mut a, mut b) = (rig(480, 496), rig(480, 496));
    let (ta, tb) = (checker(&mut a), checker(&mut b));
    let layer = |tex, x: i32, v0: i32| {
        let v1 = v0 + 496 * (UV_ONE / 512);
        let uv = [(x, v0), (x, v0), (x, v1), (x, v1)];
        let tint = 0xFFFF_FFFF;
        Some(Draw::rect(16 * x, 0, 16, 496, Paint::Texture { tex, uv, tint }).over())
    };
    for x in 0..30 {
        a.set(4 + x as usize, layer(ta, x, 0));
        b.set(4 + x as usize, layer(tb, x, 0));
    }
    let words = |g: &Rig| {
        let at = g.r.slot_words_at(4).unwrap() as usize;
        (0..30 * SLOT_BYTES as usize / 4)
            .map(|k| g.mem.load(at + 4 * k))
            .collect::<Vec<_>>()
    };
    for (n, row) in [13, 0, 511, 77, -5].into_iter().enumerate() {
        let v0 = row * (UV_ONE / 512);
        assert!(a.r.slide(&mut a.mem, 4..34, (v0, v0 + 496 * (UV_ONE / 512))));
        for x in 0..30 {
            b.set(4 + x as usize, layer(tb, x, v0));
        }
        assert!(words(&a) == words(&b), "step {n}");
    }
    a.set(9, layer(ta, 5, 0));
    b.set(9, layer(tb, 5, 0));
    assert!(words(&a) == words(&b), "set after");
    let was = words(&a);
    assert!(!a.r.slide(&mut a.mem, 3..34, (0, 1)), "an empty slot");
    a.set(3, Some(Draw::rect(0, 0, 480, 496, Paint::Flat(RED))));
    assert!(!a.r.slide(&mut a.mem, 3..34, (0, 1)), "a plain color");
    assert!(!a.r.slide(&mut a.mem, 60..65, (0, 1)), "no such slots");
    assert!(words(&a) == was);
}
