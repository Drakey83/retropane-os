//! `Mbx2dRenderer` on the engine model against the reference: the CPU
//! renderer's ARGB8888 layer mixed over the same wallpaper as the display
//! mixes planes (`scanout::mix`). The composition (at 32 bits) is equal
//! within 2 per channel: the CPU rounds a ÷255, the engine weighs alpha
//! out of 256 (measured); the screen is that truncated to RGB565, so each
//! channel lies between the reference's ±2 truncated.

extern crate std;

use std::vec::Vec;

use rp_draw::{Cmd, Font, Frame, Glyph, Image, PanelArt, Rect, Renderer};
use rp_drv_mbx_display::scanout::mix;
use rp_gfx::layer::{Layer, PlaneFormat};
use rp_gfx::render::CpuRenderer;

use super::model::{self, Bus, Mem};
use super::*;

// Each test's own clock (R389): a static shared by the tests let one
// test's reads move another's time (libtest runs them on parallel threads,
// one thread a test).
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

/// The wallpaper: a pattern with every channel moving, already quantised
/// to RGB565 (as `rp-today` hands it over), so the 16-bit wallpaper holds
/// it exactly.
fn wall(x: u16, y: u16) -> u32 {
    let (x, y) = (u32::from(x), u32::from(y));
    let raw = 0xFF00_0000 | ((x * 255 / 479) << 16) | ((y * 255 / 639) << 8) | ((x + y) & 0xFF);
    model::widen(to565(raw))
}

/// The renderer on the model, the wallpaper stored, shown.
fn gpu() -> (Mbx2dRenderer<Bus, Mem>, model::Shared) {
    gpu_ticking(1)
}

/// [`gpu`] with its clock at `ticks_per_ms` (each look at the clock one
/// tick).
fn gpu_ticking(ticks_per_ms: u32) -> (Mbx2dRenderer<Bus, Mem>, model::Shared) {
    let mem = model::memory();
    let mut r = Mbx2dRenderer::new(
        Bus::new(mem.clone()),
        Mem(mem.clone()),
        Layout::X51V,
        now,
        ticks_per_ms,
    );
    let mut row = [0u32; W as usize];
    for y in 0..H {
        for (x, p) in row.iter_mut().enumerate() {
            *p = wall(x as u16, y);
        }
        r.wallpaper_row(y, &row);
    }
    r.show(|_| {});
    r.dither = false;
    (r, mem)
}

/// The picture the plane shows (RGB565, widened as the engine reads it).
fn shown(r: &mut Mbx2dRenderer<Bus, Mem>, mem: &model::Shared) -> Vec<u32> {
    let scadr = r.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
    let base = ((scadr & 0x7F_FFFF) * 16) as usize;
    let m = mem.borrow();
    m[base..base + SCREEN_BYTES]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| model::widen(u16::from_le_bytes(*b)) & 0x00FF_FFFF)
        .collect()
}

/// The work picture (32 bpp), as the last rectangle composed it.
fn work(mem: &model::Shared) -> Vec<u32> {
    let base = Layout::X51V.work;
    let m = mem.borrow();
    m[base..base + PICTURE_BYTES]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b) & 0x00FF_FFFF)
        .collect()
}

/// The CPU renderer's layer over the wallpaper, as scan-out mixes it.
struct Reference {
    work: Vec<u8>,
    plane: Vec<u8>,
    /// The window's backdrop picture, if the test gave one.
    backdrop: Option<Vec<u16>>,
}

impl Reference {
    fn new() -> Self {
        Self {
            work: std::vec![0; PICTURE_BYTES],
            plane: std::vec![0; PICTURE_BYTES],
            backdrop: None,
        }
    }

    /// Draws `f` (the layer persists between calls, as on the device).
    fn draw(&mut self, f: &Frame) -> Vec<u32> {
        let layer = Layer::in_bytes(&mut self.work, u32::from(W), u32::from(H)).expect("layer");
        let mut cpu = CpuRenderer::new(layer, &mut self.plane, STRIDE, PlaneFormat::Argb8888);
        cpu.set_floor_picture(self.backdrop.as_deref());
        cpu.draw(f);
        self.plane
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let l = u32::from_le_bytes(*b);
                let w = wall((i % 480) as u16, (i / 480) as u16);
                let k = (l >> 24) as u8;
                let ch = |sh: u32| u32::from(mix((l >> sh) as u8, (w >> sh) as u8, k)) << sh;
                ch(16) | ch(8) | ch(0)
            })
            .collect()
    }
}

/// How much further below the reference the engine may land. It cuts both
/// of a blend's products before the sum (R135, measured on the X51v), the
/// reference after it, so each blend is up to a level low and never high,
/// and a stack of them adds up: one more is enough for every scene here but
/// the text on a tinted panel over a backdrop picture, which needs two.
const CUT_LOW: u32 = 2;

/// Every pixel of the 16-bit screen `got` (widened) a truncation of the
/// 32-bit reference within `tol` per channel: between `want - tol` and
/// `want + tol`, each truncated to the channel's bits, and [`CUT_LOW`] more
/// below. Reports the first that isn't.
fn same(got: &[u32], want: &[u32], tol: u32) -> Result<(), std::string::String> {
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        if [(0, 5), (8, 6), (16, 5)].iter().any(|&(sh, bits)| {
            let lost = 8 - bits;
            let (g, w) = ((g >> sh) & 0xFF, (w >> sh) & 0xFF);
            let lo = w.saturating_sub(tol + CUT_LOW) >> lost;
            let hi = (w + tol).min(255) >> lost;
            !(lo..=hi).contains(&(g >> lost))
        }) {
            return Err(std::format!(
                "({}, {}): engine {g:06x}, reference {w:06x}",
                i % 480,
                i / 480
            ));
        }
    }
    Ok(())
}

static ICON_PX: [u32; 12] = [
    0xFFFF_0000,
    0x80FF_0000,
    0x00FF_0000,
    0x40FF_FFFF, //
    0xFF00_FF00,
    0xC000_FF00,
    0x2000_00FF,
    0xFF00_00FF, //
    0x0000_0000,
    0x7F12_3456,
    0xFFFF_FFFF,
    0x0100_0000,
];
static ICON: Image = Image {
    w: 4,
    h: 3,
    px: &ICON_PX,
};

static COVER_A: [u8; 12] = [0, 64, 128, 255, 255, 128, 64, 0, 10, 200, 255, 1];
static GLYPHS: [Glyph; 2] = [
    Glyph {
        w: 4,
        h: 3,
        left: -1,
        top: 3,
        advance: 4,
        cover: &COVER_A,
        sub: 0,
    },
    Glyph {
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        advance: 3,
        cover: &[],
        sub: 0,
    },
];
static FONT: Font = Font {
    line: 5,
    ascent: 4,
    first: b'A',
    glyphs: &GLYPHS,
    glow: None,
    glows: false,
    more: None,
};

/// A glass panel: rows darkening down, a lit rim, corners of their own.
static PANEL_ROWS: [u32; 64] = {
    let mut r = [0u32; 64];
    let mut i = 0;
    while i < 64 {
        r[i] = 0xF0B0_B2B8 - (i as u32) * 0x0001_0101;
        i += 1;
    }
    r
};
static CORNER_PX: [[u32; 16]; 4] = [
    [
        0,
        0x40FF_FFFF,
        0xC0E0_E0E0,
        0xF0D0_D0D0,
        0x40FF_FFFF,
        0xF0F0_F0F0,
        0xF0C0_C0C0,
        0xF0B0_B2B8,
        0xC0E0_E0E0,
        0xF0C0_C0C0,
        0xF0B0_B2B8,
        0xF0B0_B2B8,
        0xF0D0_D0D0,
        0xF0B0_B2B8,
        0xF0B0_B2B8,
        0xF0B0_B2B8,
    ],
    [
        0xF0D0_D0D0,
        0xC0E0_E0E0,
        0x40FF_FFFF,
        0,
        0xF0B0_B2B8,
        0xF0C0_C0C0,
        0xF0F0_F0F0,
        0x40FF_FFFF,
        0xF0B0_B2B8,
        0xF0B0_B2B8,
        0xF0C0_C0C0,
        0xC0E0_E0E0,
        0xF0B0_B2B8,
        0xF0B0_B2B8,
        0xF0B0_B2B8,
        0xF0D0_D0D0,
    ],
    [
        0xF080_8288,
        0xF070_7278,
        0xF070_7278,
        0xF070_7278,
        0xC0A0_A0A0,
        0xF080_8288,
        0xF070_7278,
        0xF070_7278,
        0x40C0_C0C0,
        0xF0A0_A0A0,
        0xF080_8288,
        0xF070_7278,
        0,
        0x40C0_C0C0,
        0xC0A0_A0A0,
        0xF080_8288,
    ],
    [
        0xF070_7278,
        0xF070_7278,
        0xF070_7278,
        0xF080_8288,
        0xF070_7278,
        0xF070_7278,
        0xF080_8288,
        0xC0A0_A0A0,
        0xF070_7278,
        0xF080_8288,
        0xF0A0_A0A0,
        0x40C0_C0C0,
        0xF080_8288,
        0xC0A0_A0A0,
        0x40C0_C0C0,
        0,
    ],
];
static CORNERS: [Image; 4] = [
    Image {
        w: 4,
        h: 4,
        px: &CORNER_PX[0],
    },
    Image {
        w: 4,
        h: 4,
        px: &CORNER_PX[1],
    },
    Image {
        w: 4,
        h: 4,
        px: &CORNER_PX[2],
    },
    Image {
        w: 4,
        h: 4,
        px: &CORNER_PX[3],
    },
];
static PANEL: PanelArt = PanelArt {
    radius: 4,
    rows: &PANEL_ROWS,
    top: [0xF0F8_F8F8, 0xF0D8_D8DC],
    bottom: [0xF090_9298, 0xF0A0_A2A8],
    side: 0xF0C8_C8CC,
    corners: [&CORNERS[0], &CORNERS[1], &CORNERS[2], &CORNERS[3]],
    frost: false,
    xf: rp_draw::Xf::NONE,
};

/// A scene with every command, glass under text and icons.
fn scene(f: &mut Frame, shift: u16) {
    f.clear();
    scene_in(f, shift);
}

fn scene_in(f: &mut Frame, shift: u16) {
    f.push(Cmd::Fill {
        r: Rect::new(0, 0, 480, 40),
        color: 0xFF20_3040,
    });
    f.push(Cmd::Fill {
        r: Rect::new(10 + shift, 60, 200, 120),
        color: 0x8040_8080,
    });
    f.push(Cmd::HGradient {
        r: Rect::new(20, 200, 300, 50),
        left: 0x10FF_FFFF,
        right: 0xC000_0040,
    });
    f.push(Cmd::HGradient {
        r: Rect::new(20, 260, 300, 10),
        left: 0xFF00_0000,
        right: 0xFFFF_FFFF,
    });
    f.push(Cmd::Outline {
        r: Rect::new(5 + shift, 55, 210, 130),
        color: 0x60FF_FFFF,
    });
    f.push(Cmd::Image {
        x: 30 + shift,
        y: 80,
        img: &ICON,
    });
    f.text(12 + shift, 100, &FONT, 0xFFFF_FFFF, b"ABAA");
    f.text(40, 230, &FONT, 0x80FF_FF00, b"AAB A");
    // Glass panels: one tall (every row its own), one short (rows
    // joined), one too small for its corners (left out).
    f.push(Cmd::Panel {
        r: Rect::new(330, 60 + shift, 140, 200),
        art: &PANEL,
        cut: 0,
        left: 0,
    });
    f.push(Cmd::Panel {
        r: Rect::new(330, 300, 90, 30),
        art: &PANEL,
        cut: 0,
        left: 0,
    });
    f.push(Cmd::Panel {
        r: Rect::new(430, 300, 8, 8),
        art: &PANEL,
        cut: 0,
        left: 0,
    });
    f.text(340, 100 + shift, &FONT, 0xFF10_1010, b"AB");
    // A label's pill over the tall panel and the text on it (R487): the
    // panel darkened under it, never the wallpaper through it.
    f.tint(Rect::new(336, 86 + shift, 60, 22), 0x5800_0000);
}

#[test]
fn every_command_matches_the_reference() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let mut f = Frame::new();
    scene(&mut f, 0);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
    assert_eq!(r.stalls, 0);
}

/// R811: a page slid along, its left part off the screen: every command as
/// the reference draws it, at each kind of cut (in a corner, through a
/// body, all but a column, all of it).
#[test]
fn a_page_slid_partly_off_the_screen_matches_the_reference() {
    for dx in [
        -1, -12, -33, -100, -335, -400, -469, -479, -480, 1, 200, 479,
    ] {
        let (mut r, mem) = gpu();
        let mut cpu = Reference::new();
        let mut f = Frame::new();
        f.tint(Rect::new(0, 0, 4, 4), 0x80FF_FFFF);
        let from = f.mark();
        scene_in(&mut f, 0);
        f.shift_from(from, dx);
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap_or_else(|e| panic!("{dx}: {e}"));
    }
}

/// A slow engine (the FIFO full for longer than the 100 ms a command may
/// wait): the frame is dropped, counted apart from stalls, never shown, and
/// the next frame is drawn whole and right, with no reset.
#[test]
fn a_full_fifo_drops_the_frame_without_calling_it_a_hang() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let mut f = Frame::new();
    scene(&mut f, 0);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
    let before = shown(&mut r, &mem);
    // The fake clock moves 1 ms a reading: ~100 readings time a command
    // out; 150 leave the FIFO room again by the frame's fence.
    scene(&mut f, 40);
    f.damage(Rect::new(0, 0, W, H));
    r.parts().0.regs.full_reads = 150;
    r.draw(&f);
    assert_eq!((r.fifo_full, r.last.fifo_full, r.stalls), (1, 1, 0));
    assert!(r.poll(), "the fence landed");
    assert_eq!(shown(&mut r, &mem), before, "the dropped frame isn't shown");
    // The next frame: whole, right.
    r.draw(&f);
    assert!(r.poll());
    assert_eq!((r.fifo_full, r.last.fifo_full, r.stalls), (1, 0, 0));
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
}

#[test]
fn small_changes_redraw_both_pictures_right() {
    // Buffer age 2: each picture is two frames old when drawn into.
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let mut f = Frame::new();
    for (k, shift) in [0u16, 0, 7, 3, 3, 40, 0].into_iter().enumerate() {
        scene(&mut f, shift);
        if k == 0 {
            f.damage(Rect::new(0, 0, W, H));
        } else {
            // What moved: the glass panel's area, old and new.
            f.damage(Rect::new(0, 50, 300, 140));
        }
        r.draw(&f);
        assert!(r.poll());
        same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap_or_else(|e| panic!("frame {k}: {e}"));
    }
}

#[test]
fn a_still_screen_rests_on_screen_0_and_the_next_frames_are_right() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let mut f = Frame::new();
    let mut moved = 0;
    for (k, shift) in [0u16, 0, 7, 3, 40, 0, 9, 12].into_iter().enumerate() {
        scene(&mut f, shift);
        if k == 0 {
            f.damage(Rect::new(0, 0, W, H));
        } else {
            f.damage(Rect::new(0, 50, 300, 140));
        }
        r.draw(&f);
        assert!(r.poll());
        let want = cpu.draw(&f);
        let before = shown(&mut r, &mem);
        same(&before, &want, 2).unwrap_or_else(|e| panic!("frame {k}: {e}"));
        // from either screen shown, twice in a row and after a gap
        if [2, 3, 6].contains(&k) {
            let was = r.front();
            for _ in 0..100 {
                if r.rest_on_screen_0() {
                    break;
                }
            }
            assert!(r.rest_on_screen_0(), "frame {k} never rested");
            assert_eq!(r.front(), r.screens()[0]);
            assert_eq!(
                shown(&mut r, &mem),
                before,
                "frame {k}: the picture changed"
            );
            moved += u32::from(was != r.front());
        }
    }
    assert!(moved > 0, "screen 1 was never the one shown");
}

#[test]
fn a_still_screen_rests_with_a_whole_drawing_still_owed() {
    // One frame drawn since everything was told to be drawn anew, or none,
    // and nothing more to draw: screen 1 shown, the other not known.
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let mut f = Frame::new();
    let mut from_1 = [0; 2];
    for k in 0..12u16 {
        scene(&mut f, k);
        f.damage(Rect::new(0, 0, W, H));
        let after = usize::from(k % 3 == 2);
        if after == 0 {
            r.invalidate_all();
        }
        r.draw(&f);
        assert!(r.poll());
        if after == 1 {
            r.invalidate_all();
        }
        let want = cpu.draw(&f);
        let before = shown(&mut r, &mem);
        same(&before, &want, 2).unwrap_or_else(|e| panic!("frame {k}: {e}"));
        from_1[after] += u32::from(r.front() != r.screens()[0]);
        assert!(
            (0..100).any(|_| r.rest_on_screen_0()),
            "frame {k} never rested"
        );
        assert_eq!(
            shown(&mut r, &mem),
            before,
            "frame {k}: the picture changed"
        );
        // (the next one comes out right, a small change alone where the
        // rest isn't to be drawn anew)
        scene(&mut f, k + 20);
        f.damage(if after == 1 {
            Rect::new(0, 0, W, H)
        } else {
            Rect::new(0, 50, 300, 140)
        });
        r.draw(&f);
        assert!(r.poll());
        same(&shown(&mut r, &mem), &cpu.draw(&f), 2)
            .unwrap_or_else(|e| panic!("after frame {k}: {e}"));
        if k % 4 == 1 {
            r.draw(&f);
            assert!(r.poll());
        }
    }
    assert!(
        from_1.iter().all(|&n| n > 0),
        "never from screen 1: {from_1:?}"
    );
}

#[test]
fn many_translucent_fills_wrap_the_row_ring() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let mut f = Frame::new();
    for k in 0..100u16 {
        f.push(Cmd::Fill {
            r: Rect::new(k * 4, k * 6, 30, 30),
            color: 0x3000_0000 | (u32::from(k) * 0x0201),
        });
    }
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
}

#[test]
fn nothing_changed_draws_nothing() {
    let (mut r, mem) = gpu();
    let mut f = Frame::new();
    scene(&mut f, 0);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    r.draw(&f);
    assert!(r.poll());
    // No damage: the back picture still lacks the last frame's, once.
    f.clear();
    scene(&mut f, 0);
    assert_ne!(r.draw(&f), Drawn::default());
    assert!(r.poll());
    let before = shown(&mut r, &mem);
    let ops = r.parts().0.regs.ops;
    assert_eq!(r.draw(&f), Drawn::default());
    assert_eq!(r.parts().0.regs.ops, ops);
    assert_eq!(shown(&mut r, &mem), before);
}

#[test]
fn place_clips_like_the_cpu_renderer() {
    let clip = Rect::new(10, 10, 20, 20);
    assert_eq!(
        place(4, 4, 8, 8, clip),
        Some((Rect::new(10, 10, 2, 2), 2, 2))
    );
    assert_eq!(
        place(4, 4, -2, 12, Rect::new(0, 0, 50, 50)),
        Some((Rect::new(0, 12, 2, 4), 2, 0))
    );
    assert_eq!(place(4, 4, 40, 40, clip), None);
}

/// The 3D core's rule (`rp-mbx3d-render`'s model of run P2): channel `v`
/// to `bits`, one step up where the fraction lost reaches `t` sixteenths
/// of a step, never past the top.
fn core_dither(v: u32, bits: u32, t: u32) -> u32 {
    let lost = 8 - bits;
    let (q, frac) = (v >> lost, v & ((1 << lost) - 1));
    if frac * 16 >= t << lost && q < (1 << bits) - 1 {
        q + 1
    } else {
        q
    }
}

#[test]
fn the_pattern_then_truncation_is_the_3d_cores_dither() {
    // Every level at every place, each channel: adding `dither_at`
    // (saturating) then truncating gives what the 3D core writes.
    for (y, row) in DITHER_3D.iter().enumerate() {
        for (x, &t) in row.iter().enumerate() {
            let a = dither_at(x, y);
            for (sh, bits) in [(16, 5), (8, 6), (0, 5)] {
                let add = (a >> sh) & 0xFF;
                assert!(add < 1 << (8 - bits), "below one step");
                for v in 0..256 {
                    assert_eq!(
                        (v + add).min(255) >> (8 - bits),
                        core_dither(v, bits, t),
                        "v {v}, place ({x}, {y}), {bits} bits"
                    );
                }
            }
        }
    }
    // The pattern repeats every 4 pixels both ways.
    assert_eq!(dither_at(5, 6), dither_at(1, 2));
}

#[test]
fn the_screen_is_the_work_picture_dithered_as_the_3d_core_would() {
    let (mut r, mem) = gpu();
    let mut f = Frame::new();
    scene(&mut f, 0);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    // Whole-screen frames: the work picture holds the whole composition.
    let composed = work(&mem);
    r.dither = true;
    r.draw(&f);
    assert!(r.poll());
    let screen = shown(&mut r, &mem);
    let mut raised = 0;
    for (i, (c, s)) in composed.iter().zip(&screen).enumerate() {
        let (x, y) = (i % 480, i / 480);
        for (sh, bits) in [(16, 5), (8, 6), (0, 5)] {
            let want = core_dither((c >> sh) & 0xFF, bits, DITHER_3D[y % 4][x % 4]);
            let got = ((s >> sh) & 0xFF) >> (8 - bits);
            assert_eq!(got, want, "pixel ({x}, {y}), {bits} bits at {sh}");
            raised += u32::from(got != ((c >> sh) & 0xFF) >> (8 - bits));
        }
    }
    assert!(raised > 10_000, "the dither changed something: {raised}");
}

#[test]
fn glass_goes_in_the_background_once() {
    let (mut r, _mem) = gpu();
    let mut f = Frame::new();
    scene(&mut f, 0);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    assert!(r.last.background, "first frame builds it");
    // Same glass, new text: the glass seen twice goes in (R414: glass is
    // hoisted the second frame it stays, so moving glass never is).
    scene(&mut f, 0);
    f.text(300, 400, &FONT, 0xFFFF_FFFF, b"AB");
    f.damage(Rect::new(290, 390, 40, 20));
    r.draw(&f);
    assert!(r.poll());
    assert!(r.last.background);
    // And again: no rebuild.
    scene(&mut f, 0);
    f.text(300, 400, &FONT, 0xFFFF_FFFF, b"AB");
    f.damage(Rect::new(290, 390, 40, 20));
    r.draw(&f);
    assert!(r.poll());
    assert!(!r.last.background);
    // The glass moves: its old place rebuilt (it left).
    scene(&mut f, 9);
    f.damage(Rect::new(0, 50, 300, 140));
    r.draw(&f);
    assert!(r.poll());
    assert!(r.last.background);
}

#[test]
fn a_new_wallpaper_redraws_everything_and_no_cached_area_shows_the_old_one() {
    let (mut r, mem) = gpu();
    let mut f = Frame::new();
    // The same frame, again and again: its areas are kept, then reused.
    let mut hits = 0;
    for _ in 0..4 {
        scene(&mut f, 0);
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        hits += r.last.cache_hits;
    }
    assert!(hits > 0, "the cache was used before the change");
    let before = shown(&mut r, &mem);
    // Where the wallpaper shows through untouched.
    let bare: std::vec::Vec<usize> = (0..before.len())
        .filter(|&i| before[i] == wall((i % 480) as u16, (i / 480) as u16) & 0xFF_FFFF)
        .collect();
    assert!(bare.len() > 10_000);
    // A new wallpaper: one colour.
    let row = [0xFF10_2031u32; W as usize];
    for y in 0..H {
        r.wallpaper_row(y, &row);
    }
    r.wallpaper_changed();
    for k in 0..2 {
        scene(&mut f, 0);
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        if k == 0 {
            assert!(r.last.background, "the background is made again");
        }
        let now = shown(&mut r, &mem);
        let stale = bare.iter().filter(|&&i| now[i] != 0x10_2031).count();
        assert_eq!(
            stale, 0,
            "frame {k}: pixels still showing the old wallpaper"
        );
    }
}

/// Game Mode's hand-back (os-build.md O4c-7): every byte of the chip's
/// memory overwritten but the screen shown, the wallpaper stored again and
/// the renderer told; the next frames (both screens) are exactly the
/// screen before the game, every cache that was warm then made again.
#[test]
fn after_the_memory_is_lost_the_frames_match_a_whole_redraw() {
    let (mut r, mem) = gpu();
    let mut f = Frame::new();
    for _ in 0..4 {
        scene(&mut f, 0);
        f.damage(SCREEN);
        r.draw(&f);
        assert!(r.poll());
    }
    assert!(r.last.cache_hits > 0, "warm before the game");
    let before = shown(&mut r, &mem);
    same(&before, &scene_whole(0), 6).expect("the scene as the reference draws it");
    // The game: every byte but the screen shown.
    let scadr = r.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
    let front = ((scadr & 0x7F_FFFF) * 16) as usize;
    for (i, b) in mem.borrow_mut().iter_mut().enumerate() {
        if !(front..front + SCREEN_BYTES).contains(&i) {
            *b = (i * 7 + 0x5A) as u8;
        }
    }
    let mut row = [0u32; W as usize];
    for y in 0..H {
        for (x, p) in row.iter_mut().enumerate() {
            *p = wall(x as u16, y);
        }
        r.wallpaper_row(y, &row);
    }
    r.wallpaper_changed();
    r.memory_lost();
    for k in 0..3 {
        scene(&mut f, 0);
        // The shell's frame after the game: marked whole once, then only
        // what changes (nothing).
        if k == 0 {
            f.damage(SCREEN);
        }
        r.draw(&f);
        assert!(r.poll());
        same(&shown(&mut r, &mem), &before, 0).unwrap_or_else(|e| panic!("frame {k}: {e}"));
    }
}

/// [`scene`] at `shift`, drawn whole by the CPU reference from nothing.
fn scene_whole(shift: u16) -> Vec<u32> {
    let mut g = Frame::new();
    scene(&mut g, shift);
    g.damage(SCREEN);
    Reference::new().draw(&g)
}

/// Where a frame drawn from `new` differs from one drawn from `old`, the
/// shell's way (`rp_draw::changes`), marked on `new`.
fn damage_from_lists(old: &Frame, new: &mut Frame) {
    use rp_draw::changes::{KEY_WORDS, changed_areas, cmd_keys};
    let (mut a, mut b) = (
        std::vec![0; MAX_CMDS * KEY_WORDS],
        std::vec![0; MAX_CMDS * KEY_WORDS],
    );
    let m = cmd_keys(old, &mut a).expect("room");
    let n = cmd_keys(new, &mut b).expect("room");
    let mut marks = Vec::new();
    changed_areas(&a[..m * KEY_WORDS], &b[..n * KEY_WORDS], |r| marks.push(r));
    for r in marks {
        new.damage(r);
    }
}

/// The ruling of 2026-11-12 on R191: the screen kept as it is left and a
/// return started from it, drawing only where the list differs from the
/// kept screen's, shows exactly what a whole redraw would, at a fraction
/// of its drawing; the frames after it stay right (the other picture
/// brought forward whole once).
#[test]
fn a_return_started_from_the_kept_screen_matches_a_whole_redraw() {
    let (mut r, mem) = gpu();
    let mut today = Frame::new();
    scene(&mut today, 0);
    today.damage(SCREEN);
    r.draw(&today);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &scene_whole(0), 2).unwrap();
    // Left: the next frame keeps it, then another screen, twice (both
    // pictures hold the other screen).
    r.keep_shown();
    assert!(!r.kept_ok(), "nothing kept until a frame copies it");
    let other = fill_frame(SCREEN, 0xFF30_6090);
    r.draw(&other);
    assert!(r.last.kept);
    assert!(!r.kept_ok(), "not until that frame lands");
    assert!(r.poll());
    assert!(r.kept_ok());
    r.draw(&other);
    assert!(r.poll());
    // Back, the list changed a little (the panel and the icon moved).
    assert!(r.seed());
    let mut back = Frame::new();
    scene(&mut back, 3);
    damage_from_lists(&today, &mut back);
    assert!(!back.dirty().is_empty() && back.dirty().iter().all(|d| *d != SCREEN));
    r.draw(&back);
    assert!(r.poll());
    assert!(r.last.seeded);
    assert!(
        r.last.px_convert < u32::from(W) * u32::from(H) / 2,
        "only the change drawn"
    );
    same(&shown(&mut r, &mem), &scene_whole(3), 2).unwrap();
    // Nothing changes: still right; then a small change: right in the
    // picture brought forward.
    let mut still = Frame::new();
    scene(&mut still, 3);
    r.draw(&still);
    assert!(r.poll());
    assert!(!r.last.seeded);
    same(&shown(&mut r, &mem), &scene_whole(3), 2).unwrap();
    let mut next = Frame::new();
    scene(&mut next, 6);
    damage_from_lists(&still, &mut next);
    r.draw(&next);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &scene_whole(6), 2).unwrap();
    // Back with nothing changed: no damage at all, the kept screen shown.
    r.keep_shown();
    r.draw(&other);
    assert!(r.poll());
    assert!(r.seed());
    let mut same_again = Frame::new();
    scene(&mut same_again, 6);
    r.draw(&same_again);
    assert!(r.poll());
    assert!(r.last.seeded);
    same(&shown(&mut r, &mem), &scene_whole(6), 2).unwrap();
}

/// The kept screen is used only while it is whole and drawn over the
/// wallpaper as it is: a new wallpaper, or a band read from elsewhere,
/// refuses it; one turning unusable after the frame asked for it is drawn
/// whole, never the stale base under a partial damage.
#[test]
fn a_kept_screen_is_refused_after_the_wallpaper_changes_and_a_late_refusal_draws_whole() {
    let (mut r, mem) = gpu();
    let mut today = Frame::new();
    scene(&mut today, 0);
    today.damage(SCREEN);
    r.draw(&today);
    assert!(r.poll());
    r.keep_shown();
    let other = fill_frame(SCREEN, 0xFF30_6090);
    r.draw(&other);
    assert!(r.poll());
    assert!(r.kept_ok());
    // A band read from elsewhere: refused while it is.
    let pool = rp_vram_map::POOL.at as usize;
    write_bands(&mut r, &[pool], 40);
    r.wallpaper_bands(100, 40, &[Some(pool)], &[Rect::new(0, 100, W, 40)]);
    assert!(!r.kept_ok() && !r.seed());
    r.wallpaper_bands(100, 40, &[], &[Rect::new(0, 100, W, 40)]);
    assert!(r.kept_ok());
    // Asked for, then a band switched in before the frame: drawn whole.
    assert!(r.seed());
    r.wallpaper_bands(100, 40, &[Some(pool)], &[]);
    let mut back = Frame::new();
    scene(&mut back, 3);
    damage_from_lists(&today, &mut back);
    r.draw(&back);
    assert!(r.poll());
    assert!(!r.last.seeded);
    r.wallpaper_bands(100, 40, &[], &[Rect::new(0, 100, W, 40)]);
    r.draw(&back);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &scene_whole(3), 2).unwrap();
    // A new wallpaper: refused.
    r.keep_shown();
    r.draw(&other);
    assert!(r.poll());
    assert!(r.kept_ok());
    r.wallpaper_changed();
    assert!(!r.kept_ok() && !r.seed());
    // A named wallpaper: kept over it, another written over it (unnamed:
    // refused, or named otherwise: refused), then it written again: the
    // kept screen usable, and a return from it right (run today-0138: the
    // radar's map into the wallpaper and back refused Today's kept screen).
    r.wallpaper_is(7);
    r.draw(&today_whole());
    assert!(r.poll());
    r.keep_shown();
    r.draw(&other);
    assert!(r.poll());
    assert!(r.kept_ok());
    let mut row = [0xFF10_2030u32; W as usize];
    for y in 0..H {
        r.wallpaper_row(y, &row);
    }
    r.wallpaper_changed();
    assert!(!r.kept_ok());
    r.wallpaper_is(8);
    assert!(!r.kept_ok());
    for y in 0..H {
        for (x, p) in row.iter_mut().enumerate() {
            *p = wall(x as u16, y);
        }
        r.wallpaper_row(y, &row);
    }
    r.wallpaper_changed();
    r.wallpaper_is(7);
    r.draw(&other);
    assert!(r.poll());
    r.draw(&other);
    assert!(r.poll());
    assert!(r.kept_ok() && r.seed());
    let mut back = Frame::new();
    scene(&mut back, 3);
    damage_from_lists(&today, &mut back);
    r.draw(&back);
    assert!(r.poll());
    assert!(r.last.seeded);
    same(&shown(&mut r, &mem), &scene_whole(3), 2).unwrap();
}

/// The ruling (b) of 2026-11-12 on R191's Start menu: a panel opened over
/// the screen draws only itself, what is over it, and what shows through
/// its corners. Its body starts from the wallpaper, so the commands under
/// it are never drawn there (run today-0140, frame 191: Today's 85
/// commands under the menu's glass, 38.6 ms); the screen is what a whole
/// redraw makes, corners included, and a later frame changing what lies
/// under a corner stays right.
#[test]
fn a_panel_opened_over_the_screen_draws_nothing_under_its_body() {
    let (mut r, mem) = gpu();
    let menu = Rect::new(0, 36, 280, 300);
    // The screen under it: an opaque fill across the corners (they show
    // it through their clear pixels), glass, text, an icon.
    let under = |f: &mut Frame, c: u32| {
        scene(f, 0);
        f.push(Cmd::Fill {
            r: Rect::new(0, 30, 300, 320),
            color: c,
        });
        f.text(20, 120, &FONT, 0xFFFF_FFFF, b"ABBA");
    };
    let mut f = Frame::new();
    under(&mut f, 0xFF60_2040);
    f.damage(SCREEN);
    r.draw(&f);
    assert!(r.poll());
    r.draw(&f);
    assert!(r.poll());
    // Opened: the menu's area marked, as `set_menu` does.
    let open = |f: &mut Frame, c: u32| {
        under(f, c);
        f.push(Cmd::Panel {
            r: menu,
            art: &PANEL,
            cut: 0,
            left: 0,
        });
        f.text(16, 70, &FONT, 0xFFFF_FFFF, b"AB");
    };
    let mut g = Frame::new();
    open(&mut g, 0xFF60_2040);
    g.damage(menu);
    r.draw(&g);
    assert!(r.poll());
    let mut whole = Frame::new();
    open(&mut whole, 0xFF60_2040);
    whole.damage(SCREEN);
    let reference = Reference::new().draw(&whole);
    same(&shown(&mut r, &mem), &reference, 2).unwrap();
    // Under the body: the scene's image and text, and the new text (the
    // fill across the corners is drawn there, and the glass is in the
    // background, copied only into the corners).
    assert_eq!(r.last.hidden, 4, "commands under the body not drawn");
    // The frame after: the other picture brought forward, still right.
    r.draw(&g);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &reference, 2).unwrap();
    // What lies under changes while it is open (the corners show it).
    let mut h = Frame::new();
    open(&mut h, 0xFF20_8040);
    h.damage(Rect::new(0, 30, 300, 320));
    r.draw(&h);
    assert!(r.poll());
    let mut whole = Frame::new();
    open(&mut whole, 0xFF20_8040);
    whole.damage(SCREEN);
    same(&shown(&mut r, &mem), &Reference::new().draw(&whole), 2).unwrap();
    // A damage area reaching past the panel draws what is outside it.
    let mut k = Frame::new();
    open(&mut k, 0xFF20_8040);
    k.damage(Rect::new(0, 20, 320, 340));
    r.draw(&k);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &Reference::new().draw(&whole), 2).unwrap();
}

#[test]
fn pieces_around_a_hole_cover_the_rest_exactly() {
    let c = Rect::new(0, 0, 100, 60);
    let mut p = Pieces::default();
    p.r[0] = c;
    p.n = 1;
    let q = p.minus(Rect::new(10, 10, 20, 20)).unwrap();
    assert_eq!(q.n, 4);
    let area: u32 = q
        .all()
        .iter()
        .map(|r| u32::from(r.w) * u32::from(r.h))
        .sum();
    assert_eq!(area, 100 * 60 - 400);
    for (i, a) in q.all().iter().enumerate() {
        assert!(a.intersect(&Rect::new(10, 10, 20, 20)).is_empty());
        for b in &q.all()[i + 1..] {
            assert!(a.intersect(b).is_empty());
        }
    }
    // A hole missing it keeps it; one covering it leaves nothing.
    assert_eq!(p.minus(Rect::new(200, 0, 5, 5)).unwrap(), p);
    assert_eq!(p.minus(Rect::new(0, 0, 100, 60)).unwrap().n, 0);
    // Too many pieces, none sharing an edge: refused.
    let mut many = Pieces::default();
    for (i, r) in many.r.iter_mut().enumerate() {
        *r = Rect::new(i as u16 * 10, 0, 5, 10);
    }
    many.n = UNDER;
    assert_eq!(many.minus(Rect::new(1, 3, 2, 2)), None);
    // Pieces sharing a whole edge are joined to make room (R414): a
    // column of slivers cut at each card's top and bottom.
    let mut col = Pieces::default();
    for (i, r) in col.r.iter_mut().enumerate() {
        *r = Rect::new(0, i as u16 * 10, 8, 10);
    }
    col.n = UNDER;
    let q = col.minus(Rect::new(4, 3, 2, 2)).unwrap();
    let area: u32 = q
        .all()
        .iter()
        .map(|r| u32::from(r.w) * u32::from(r.h))
        .sum();
    assert_eq!(area, 8 * 10 * UNDER as u32 - 4);
    for (i, a) in q.all().iter().enumerate() {
        for b in &q.all()[i + 1..] {
            assert!(a.intersect(b).is_empty());
        }
    }
}

/// [`scene`] at 0, damaged whole.
fn today_whole() -> Frame {
    let mut f = Frame::new();
    scene(&mut f, 0);
    f.damage(SCREEN);
    f
}

/// A frame filling `r` with `colour`, damaged.
fn fill_frame(r: Rect, colour: u32) -> Frame {
    let mut f = Frame::new();
    f.damage(r);
    f.push(Cmd::Fill { r, color: colour });
    f
}

#[test]
fn every_flip_is_written_in_the_blanking() {
    // R113 on the X51v: a GSCADR write shows at once, so one written
    // mid-refresh tears it. The scan moves 7 lines a look: the flip waits
    // for lines 640-644 (each look at the clock 1 us).
    let (mut r, _) = gpu_ticking(1000);
    r.parts().0.regs.scan_step = 7;
    r.parts().0.regs.flip_lines.clear();
    for (i, c) in [0xFFFF_0000u32, 0xFF00_FF00, 0xFF00_00FF]
        .into_iter()
        .enumerate()
    {
        r.draw(&fill_frame(Rect::new(0, 600, 480, 40), c));
        while !r.poll() {}
        r.flip();
        assert!(i < 3);
    }
    let lines = r.parts().0.regs.flip_lines.clone();
    assert!(lines.len() >= 3, "{lines:?}");
    for l in &lines {
        // Whole on the X51v (night-2700g-edge): not the constant under test.
        assert!(
            matches!(l, 643 | 644 | 0..=2),
            "a flip written at line {l}: {lines:?}"
        );
    }
    assert_eq!(r.late_flips, 0);
}

/// R135: (source, destination, result) of run night-2700g-line's raw log:
/// source alphas 0, 1, 2, 63, 127, 128, 129, 200, 254 and 255.
const OVER_ON_THE_X51V: [(u32, u32, u32); 10] = [
    (0x00AF_50FA, 0xFFA4_8136, 0xFFA4_8136),
    (0x01AB_11D2, 0xFFE3_8AE9, 0xFFE2_89E8),
    (0x027E_FAF8, 0xFF46_2A5E, 0xFF45_2A5E),
    (0x3F5F_236E, 0xFF3C_870A, 0xFF44_6D22),
    (0x7F09_3943, 0xFFB4_0843, 0xFF5E_2042),
    (0x8040_78F5, 0xFFED_908C, 0xFE95_83C0),
    (0x81EE_A419, 0xFFC8_2F3D, 0xFEDA_6A2A),
    (0xC8AE_3CAF, 0xFF71_3FC2, 0xFEA0_3CB2),
    (0xFE1E_5AA0, 0xFF14_4F34, 0xFE1D_599F),
    (0xFFE2_12FF, 0xFF15_84D6, 0xFFE2_12FF),
];

#[test]
fn over_is_the_x51vs() {
    for (s, d, out) in OVER_ON_THE_X51V {
        assert_eq!(model::over(s, d), out, "{s:08x} over {d:08x}");
    }
}

#[test]
fn each_frames_end_raises_the_line_once_its_fence_is_in() {
    // V17: off, no edge; on, one for each frame, also when something (a
    // core reset, the 3D core's set-up) took the enables away between two,
    // and for a frame the engine is still at when the CPU first looks.
    let (mut r, _) = gpu();
    r.draw(&fill_frame(Rect::new(0, 600, 480, 40), 0xFFFF_0000));
    assert!(r.poll());
    assert_eq!(r.parts().0.regs.edges, 0);
    r.end_on_line(true);
    for k in 1..=4u32 {
        if k == 3 {
            r.parts().0.regs.write32(MBX + reg::ENABLE, 0x0004);
        }
        r.parts().0.regs.hold = true;
        r.draw(&fill_frame(
            Rect::new(0, 600, 480, 40),
            0xFF00_0000 | (k * 0x20_2020),
        ));
        assert!(!r.poll(), "the engine is still at it");
        assert_eq!(r.parts().0.regs.edges, k - 1);
        r.parts().0.regs.run_held();
        assert_eq!(r.parts().0.regs.edges, k, "one edge a frame");
        assert!(r.poll(), "the line woke the CPU with the fence in");
    }
    assert_eq!(
        r.parts().0.regs.reg(MBX + reg::ENABLE),
        0x8404,
        "the 3D core's enable kept"
    );
    r.end_on_line(false);
    assert_eq!(r.parts().0.regs.reg(MBX + reg::ENABLE), 0x0004);
}

#[test]
fn a_posted_flip_lands_at_line_643_and_the_cpu_does_not_wait() {
    // R610: the scan mid-refresh; the flip returns with the scan where it
    // was (not one look at it), the old picture still shown; the chip takes
    // the list at line 643 and the new picture shows.
    const AT: usize = 0x0083_2800;
    let (mut r, mem) = gpu_ticking(1000);
    r.post_flips(Some(AT));
    r.parts().0.regs.scan_step = 7;
    for c in [0xFFFF_0000u32, 0xFF00_FF00, 0xFF00_00FF] {
        r.hold = true;
        r.draw(&fill_frame(Rect::new(0, 600, 480, 40), c));
        while r.landed().is_none() {
            r.poll();
        }
        while !(100..300).contains(&r.parts().0.regs.read32(rp_drv_mbx_display::reg::DVLNUM)) {}
        let (before, line) = (shown(&mut r, &mem), r.parts().0.regs.scan_line());
        r.parts().0.regs.flip_lines.clear();
        assert!(r.post_flip() && r.flip_posted());
        assert_eq!(r.parts().0.regs.scan_line(), line, "the CPU waited");
        assert_eq!(shown(&mut r, &mem), before, "shown before the blanking");
        while r.parts().0.regs.flip_lines.is_empty() {
            let _ = r.parts().0.regs.read32(rp_drv_mbx_display::reg::DVLNUM);
        }
        assert_eq!(r.parts().0.regs.flip_lines, [643]);
        assert_eq!(shown(&mut r, &mem)[620 * 480 + 9], c & 0x00FF_FFFF);
    }
    assert_eq!(r.late_flips, 0);
}

#[test]
fn a_written_flip_is_never_undone_by_one_still_posted() {
    // A flip posted, then another written: the plane must end on the last.
    const AT: usize = 0x0083_2800;
    let (mut r, mem) = gpu_ticking(1000);
    r.parts().0.regs.scan_step = 7;
    r.post_flips(Some(AT));
    r.hold = true;
    r.draw(&fill_frame(Rect::new(0, 600, 480, 40), 0xFFFF_0000));
    while r.landed().is_none() {
        r.poll();
    }
    assert!(r.post_flip());
    r.hold = false;
    r.draw(&fill_frame(Rect::new(0, 600, 480, 40), 0xFF00_FF00));
    while !r.poll() {}
    for _ in 0..200 {
        let _ = r.parts().0.regs.read32(rp_drv_mbx_display::reg::DVLNUM);
    }
    assert_eq!(shown(&mut r, &mem)[620 * 480 + 9], 0x0000_FF00);
}

#[test]
fn an_opening_in_depth_takes_back_a_flip_still_posted() {
    // Picture 1 posted at line 643 itself (it would land a refresh later),
    // then picture 0 written by the CPU, as an opening's planes are: the
    // posted one must not land over it.
    let (mut r, _) = gpu_ticking(1000);
    r.parts().0.regs.scan_step = 1;
    r.post_flips(Some(0x0083_2800));
    while r.parts().0.regs.scan_line() != 643 {
        let _ = r.parts().0.regs.read32(rp_drv_mbx_display::reg::DVLNUM);
    }
    r.landed = Some(1);
    assert!(r.post_flip());
    r.depth_next = true;
    r.present(0);
    for _ in 0..1300 {
        let _ = r.parts().0.regs.read32(rp_drv_mbx_display::reg::DVLNUM);
    }
    let g = r.parts().0.regs.reg(rp_drv_mbx_display::reg::GSCADR);
    assert_eq!((g & 0x7F_FFFF) as usize * 16, Layout::X51V.screens[0]);
}

#[test]
fn a_scan_that_never_reaches_the_blanking_flips_late_and_counts_it() {
    // The scan stuck at line 320 (a stopped display): each flip waits a
    // refresh at most, then is written anyway, counted.
    let (mut r, _) = gpu();
    r.parts().0.regs.scan_step = 320;
    let _ = r.parts().0.regs.read32(rp_drv_mbx_display::reg::DVLNUM);
    r.parts().0.regs.scan_step = 645;
    r.parts().0.regs.flip_lines.clear();
    r.draw(&fill_frame(Rect::new(0, 600, 480, 40), 0xFFFF_0000));
    while !r.poll() {}
    r.flip();
    assert!(r.late_flips >= 1);
    assert!(!r.parts().0.regs.flip_lines.is_empty(), "written anyway");
}

/// Glass sliding sideways (the Weather page's entrance, a dragged list):
/// moving glass is drawn in place, the background made again only where
/// glass settles or leaves, the frame after isn't drawn whole, and every
/// frame matches the reference (2026-10-30: each such frame rebuilt the
/// whole screen's background and forced two whole frames, 53-58 ms of CPU
/// on the X51v; R414: then still its old and new places every frame).
#[test]
fn moving_glass_rebuilds_only_its_old_and_new_places() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let mut f = Frame::new();
    scene(&mut f, 0);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    assert_eq!(r.last.background_px, u32::from(W) * u32::from(H));
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
    for (k, shift) in [6u16, 12, 18, 18, 30, 0].into_iter().enumerate() {
        scene(&mut f, shift);
        f.damage(Rect::new(0, 50, 300, 140));
        r.draw(&f);
        assert!(r.poll());
        // Frame 0: the still glass (seen twice now) goes in; the moving
        // panel is drawn in place while it moves, never rebuilt under it
        // (R414); it goes in when it stays (3) and its place is rebuilt
        // when it leaves (4).
        let rebuilt = [true, false, false, true, true, false][k];
        assert_eq!(r.last.background, rebuilt, "frame {k}");
        if rebuilt {
            // The fill and the outline, old and new: well under a screen.
            assert!(
                r.last.background_px > 0 && r.last.background_px < 80_000,
                "frame {k}: {} px rebuilt",
                r.last.background_px
            );
        }
        assert!(r.last.rects <= 2, "frame {k}: drawn whole");
        same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap_or_else(|e| panic!("frame {k}: {e}"));
    }
}

/// Two hoisted panels swapping order where they overlap: the overlap is
/// made again (each one's key carries the keys it lies over).
#[test]
fn glass_changing_order_is_rebuilt_where_it_overlaps() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let a = Cmd::Fill {
        r: Rect::new(50, 50, 100, 100),
        color: 0x80FF_0000,
    };
    let b = Cmd::Fill {
        r: Rect::new(100, 100, 100, 100),
        color: 0x8000_00FF,
    };
    for (k, order) in [[a, b], [b, a]].into_iter().enumerate() {
        let mut f = Frame::new();
        for c in order {
            f.push(c);
        }
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        assert!(r.last.background, "frame {k}");
        same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap_or_else(|e| panic!("frame {k}: {e}"));
    }
}

/// The same gradient on many rows and frames is written into the ring
/// once; a different one never reuses it.
#[test]
fn a_gradient_row_is_written_once_and_reused_only_for_the_same_colours() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let rows = |f: &mut Frame, right: u32, dy: u16| {
        f.clear();
        // Text first, so the glass after it isn't hoisted: drawn each frame.
        f.text(5, 8, &FONT, 0xFFFF_FFFF, b"A");
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 40, 640),
            color: 0x40FF_FFFF,
        });
        for k in 0..10u16 {
            f.push(Cmd::HGradient {
                r: Rect::new(16, 20 + dy + k * 45, 448, 42),
                left: 0xB810_1418,
                right,
            });
        }
    };
    let mut f = Frame::new();
    rows(&mut f, 0x8C4C_545C, 0);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    assert_eq!(r.last.rows_written, 2, "one fill row, one gradient row");
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
    rows(&mut f, 0x8C4C_545C, 3);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    assert_eq!(r.last.rows_written, 0, "the next frame reuses them");
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
    rows(&mut f, 0x8C4C_5460, 3);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    assert_eq!(r.last.rows_written, 1, "another colour: a row of its own");
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
}

/// More distinct rows than the ring holds in one frame: rows still read
/// by the engine are never overwritten (the frame waits first).
#[test]
fn a_full_ring_waits_before_overwriting_a_row_in_use() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let mut f = Frame::new();
    f.text(5, 8, &FONT, 0xFFFF_FFFF, b"A");
    for k in 0..150u16 {
        f.push(Cmd::Fill {
            r: Rect::new(k * 3, k * 4, 30, 8),
            color: 0x2000_0000 | (u32::from(k) * 0x0103),
        });
    }
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    assert!(r.last.waits > 0);
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
}

/// A clip limits everything after it, glass, pictures and text, and the
/// background honours it too.
#[test]
fn a_clip_limits_the_commands_after_it() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    for dy in [0u16, 17, 33] {
        let mut f = Frame::new();
        f.clip(Some(Rect::new(0, 60, W, 150)));
        for k in 0..6u16 {
            let y = 40 + dy + k * 40;
            f.push(Cmd::HGradient {
                r: Rect::new(16, y, 448, 36),
                left: 0xB810_1418,
                right: 0x8C4C_545C,
            });
            f.push(Cmd::Image {
                x: 30,
                y: y + 2,
                img: &ICON,
            });
            f.text(60, y + 6, &FONT, 0xFFFF_FFFF, b"ABBA");
        }
        f.clip(None);
        f.push(Cmd::Fill {
            r: Rect::new(0, 300, W, 20),
            color: 0x8000_0000,
        });
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        let got = shown(&mut r, &mem);
        same(&got, &cpu.draw(&f), 2).unwrap_or_else(|e| panic!("dy {dy}: {e}"));
        // Nothing of the rows outside the clip: the wallpaper there.
        for y in (40..60).chain(210..300) {
            for x in [20usize, 200, 400] {
                assert_eq!(
                    got[y * 480 + x],
                    wall(x as u16, y as u16) & 0xFF_FFFF,
                    "dy {dy}: ({x}, {y})"
                );
            }
        }
    }
}

/// A store picture draws exactly as the same pixels as a static picture,
/// and a slot freed and reused for another picture is uploaded again (its
/// copy is kept by slot and era), never shown stale.
/// Music's row of albums under a finger (R813, R1095): seven sleeves
/// standing and two turning, those two new pictures each frame. Only the
/// new ones are sent: until 2026-12-25 what the old ones left fitted
/// neither, and all nine went again (the X51v's today-0275).
#[test]
fn a_turning_row_of_sleeves_sends_only_the_two_that_turn() {
    use rp_draw::pics::Pics;
    let pics: &'static Pics<'static> = std::boxed::Box::leak(std::boxed::Box::new(Pics::new(
        std::boxed::Box::leak(std::vec![0; 37 * 220 * 8 + 88 * 220 * 4].into_boxed_slice()),
        &[(37, 220, 8), (88, 220, 4)],
    )));
    let make = |w: u16, c: u32| {
        let p = pics.alloc(w / 2, 220).expect("a slot");
        assert!(pics.write(p, |px| px.fill(c)));
        p
    };
    let (mut r, _mem) = gpu();
    r.set_pics(pics);
    let still: std::vec::Vec<_> = (0..7).map(|k| make(74, 0x1111_1111 * k)).collect();
    let mut sent = std::vec::Vec::new();
    let mut turning = [None; 2];
    for step in 0..40u32 {
        // two albums' turns are one: as one opens the other closes
        let turn = (step * 7) % 65;
        for (k, t) in [turn, 64 - turn].into_iter().enumerate() {
            if let Some(old) = turning[k].take() {
                pics.free(old);
            }
            let w = (176 - 102 * t / 64) as u16 & !1;
            turning[k] = Some(make(w, 0x0123_4567 ^ step ^ (k as u32) << 16));
        }
        let mut f = Frame::new();
        for (k, &pic) in still.iter().chain(turning.iter().flatten()).enumerate() {
            f.push(Cmd::Pic16 {
                x: 8 + 40 * k as u16,
                y: 100,
                pic,
            });
        }
        f.damage(Rect::new(0, 100, W, 220));
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(r.last.pics_missed.n, 0);
        sent.push(r.last.images);
    }
    assert_eq!(sent[0], 9, "the row as it opens");
    assert!(sent[1..].iter().all(|&n| n == 2), "{sent:?}");
}

/// R571: a big still picture with something moving over it (the radio
/// dial's glass under its scale) is blended once, into the background, and
/// each frame after is what drawing it whole gives: moved, changed or gone
/// too.
#[test]
fn a_big_still_picture_is_blended_once_under_what_moves_over_it() {
    use rp_draw::pics::Pics;
    let (pw, ph) = (58u16, 150u16);
    let pics: &'static Pics<'static> = std::boxed::Box::leak(std::boxed::Box::new(Pics::new(
        std::boxed::Box::leak(std::vec![0; 58 * 150 * 2].into_boxed_slice()),
        &[(58, 150, 2)],
    )));
    let make = |seed: u32| {
        let p = pics.alloc_exact(pw, ph).expect("a slot");
        assert!(pics.write(p, |px| {
            for (i, p) in px.iter_mut().enumerate() {
                *p = (i as u32 % 256) << 24 | seed.wrapping_mul(i as u32 / 58 + 1) & 0xFF_FFFF;
            }
        }));
        p
    };
    let (one, two) = (make(0x01_0305), make(0x07_0201));
    let frame = |k: u16, glass: &[(u16, i16, rp_draw::pics::Pic)]| {
        let mut f = Frame::new();
        for &(x, y, pic) in glass {
            f.push(Cmd::Pic { x, y, pic });
        }
        f.push(Cmd::Tint {
            r: Rect::new(60 + 3 * k, 130, 9, 60),
            color: 0x80FF_C060,
        });
        f
    };
    let (mut r, mem) = gpu();
    r.set_pics(pics);
    let mut blended = std::vec::Vec::new();
    for k in 0..14u16 {
        let glass: &[_] = match k {
            0..6 => &[(50, 100, one), (108, 100, one)],
            6..10 => &[(50, 100, one), (108, 100, two)],
            _ => &[(50, 100, one)],
        };
        let mut f = frame(k, glass);
        f.damage(Rect::new(50, 100, 116, 150));
        r.draw(&f);
        assert!(r.poll());
        blended.push(r.last.px_blend);
        let (mut w, mem_w) = gpu();
        w.set_pics(pics);
        let mut f = frame(k, glass);
        f.damage(Rect::new(0, 0, W, H));
        w.draw(&f);
        assert!(w.poll());
        assert_eq!(shown(&mut r, &mem), shown(&mut w, &mem_w), "frame {k}");
    }
    let glass = 2 * u32::from(pw) * u32::from(ph);
    assert!(blended[0] >= glass, "{blended:?}");
    for k in [2, 3, 4, 5, 8, 9, 12, 13] {
        assert!(blended[k] <= 1_000, "frame {k}: {blended:?}");
    }
}

#[test]
fn a_store_picture_draws_as_an_image_and_a_reused_slot_is_uploaded_again() {
    use rp_draw::pics::Pics;
    let pics: &'static Pics<'static> = std::boxed::Box::leak(std::boxed::Box::new(Pics::new(
        std::boxed::Box::leak(std::vec![0; 16].into_boxed_slice()),
        &[(4, 4, 1)],
    )));
    let pic = pics.alloc(ICON.w, ICON.h).unwrap();
    assert!(pics.write(pic, |px| px.copy_from_slice(&ICON_PX)));
    let draw = |r: &mut Mbx2dRenderer<Bus, Mem>, mem: &model::Shared, c: Cmd| {
        let mut f = Frame::new();
        f.push(c);
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        shown(r, mem)
    };
    let (mut a, mem_a) = gpu();
    let want = draw(
        &mut a,
        &mem_a,
        Cmd::Image {
            x: 30,
            y: 80,
            img: &ICON,
        },
    );
    let (mut b, mem_b) = gpu();
    b.set_pics(pics);
    let got = draw(&mut b, &mem_b, Cmd::Pic { x: 30, y: 80, pic });
    assert_eq!(got, want);
    assert_eq!(b.last.images, 1);
    // The same handle again: no upload.
    draw(&mut b, &mem_b, Cmd::Pic { x: 30, y: 80, pic });
    assert_eq!(b.last.images, 0);
    // Freed, the slot reused for other pixels: uploaded again and shown.
    pics.free(pic);
    let other = pics.alloc(ICON.w, ICON.h).unwrap();
    assert!(pics.write(other, |px| px.fill(0xFF00_00FF)));
    let again = draw(
        &mut b,
        &mem_b,
        Cmd::Pic {
            x: 30,
            y: 80,
            pic: other,
        },
    );
    assert_eq!(b.last.images, 1);
    let blue = again[80 * usize::from(W) + 30];
    assert_eq!(blue & 0x00FF_FFFF, 0x0000_00FF, "{blue:08X}");
    // The old handle draws nothing at all.
    let (mut c, mem_c) = gpu();
    c.set_pics(pics);
    let none = draw(&mut c, &mem_c, Cmd::Pic { x: 30, y: 80, pic });
    // ... and says so (R181).
    assert_eq!(c.last.pics_missed.n, 1);
    assert_eq!(
        c.last.pics_missed.last,
        Some((pic, rp_draw::pics::Miss::Stale))
    );
    assert_eq!(b.last.pics_missed.n, 0, "a picture drawn isn't missed");
    let (mut d, mem_d) = gpu();
    let bare = draw(
        &mut d,
        &mem_d,
        Cmd::Fill {
            r: Rect::new(0, 0, 0, 0),
            color: 0,
        },
    );
    assert_eq!(none, bare);
}

/// Band `k`'s pixel at (x, y) in a test's band pictures: unlike the
/// wallpaper anywhere, already RGB565.
fn band_px(k: usize, x: usize, y: usize) -> u32 {
    let raw =
        0xFF00_0000 | (((k * 70 + x) & 0xFF) << 16) as u32 | (((y * 5) & 0xFF) << 8) as u32 | 0x40;
    model::widen(to565(raw))
}

/// Writes band pictures (480 x `h`, RGB565) at `at[k]`.
fn write_bands(r: &mut Mbx2dRenderer<Bus, Mem>, at: &[usize], h: usize) {
    for (k, &a) in at.iter().enumerate() {
        for y in 0..h {
            let words: Vec<u32> = (0..240)
                .map(|i| {
                    u32::from(to565(band_px(k, 2 * i, y)))
                        | u32::from(to565(band_px(k, 2 * i + 1, y))) << 16
                })
                .collect();
            r.parts().1.store(a + y * STRIDE16, &words);
        }
    }
}

/// R184 step 2: a radar frame's bands switched in draws exactly the
/// screen a rewritten wallpaper would, but makes the background and the
/// screen again only in the changed box (not whole, not two whole frames);
/// switching back shows the wallpaper again; a cached area over the box is
/// never shown stale.
#[test]
fn a_band_switch_redraws_only_its_box_and_matches_a_rewritten_wallpaper() {
    let (top, h) = (100u16, 40u16);
    let pool = rp_vram_map::POOL.at as usize;
    let at = [pool, pool + usize::from(h) * STRIDE16];
    let mut f = Frame::new();
    let (mut r, mem) = gpu();
    // The reference: the same bands written into its wallpaper, changed
    // whole.
    let (mut want, wmem) = gpu();
    for y in top + h..top + 3 * h {
        let k = usize::from((y - top) / h) - 1;
        let row: Vec<u32> = (0..480)
            .map(|x| band_px(k, x, usize::from((y - top) % h)))
            .collect();
        want.wallpaper_row(y, &row);
    }
    want.wallpaper_changed();
    for _ in 0..4 {
        scene(&mut f, 0);
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
    }
    let before = shown(&mut r, &mem);
    write_bands(&mut r, &at, usize::from(h));
    let changed = Rect::new(0, top + h, W, 2 * h);
    r.wallpaper_bands(top, h, &[None, Some(at[0]), Some(at[1])], &[changed]);
    for k in 0..3 {
        scene(&mut f, 0);
        if k == 0 {
            f.damage(Rect::new(0, 0, W, H));
        }
        want.draw(&f);
        assert!(want.poll());
        scene(&mut f, 0);
        r.draw(&f);
        assert!(r.poll());
        if k == 0 {
            assert!(r.last.background, "the box's background made again");
            assert_eq!(r.last.background_px, u32::from(W) * u32::from(2 * h));
            assert!(r.last.rects <= 1, "the box only, not the screen");
        }
        assert_eq!(
            shown(&mut r, &mem),
            shown(&mut want, &wmem),
            "frame {k} after the switch"
        );
    }
    // Back to the wallpaper alone.
    r.wallpaper_bands(0, 1, &[], &[changed]);
    for k in 0..2 {
        scene(&mut f, 0);
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(
            shown(&mut r, &mem),
            before,
            "frame {k} after switching back"
        );
    }
}

/// The bands' rows are read from their pictures and every other row from
/// the wallpaper, in as few copies as the sources allow.
#[test]
fn bands_read_their_rows_and_the_wallpaper_the_rest() {
    let (top, h) = (70u16, 33u16);
    let pool = rp_vram_map::POOL.at as usize;
    let (mut r, mem) = gpu();
    write_bands(&mut r, &[pool], usize::from(h));
    let mut f = Frame::new();
    r.wallpaper_bands(top, h, &[None, None, Some(pool)], &[Rect::new(0, 0, W, H)]);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    let got = shown(&mut r, &mem);
    for y in [0u16, 69, 70, 135, 136, 168, 169, 639] {
        for x in [0usize, 239, 479] {
            let want = if (136..169).contains(&y) {
                band_px(0, x, usize::from(y - 136))
            } else {
                wall(x as u16, y)
            };
            assert_eq!(
                got[usize::from(y) * 480 + x],
                want & 0xFF_FFFF,
                "({x}, {y})"
            );
        }
    }
}

/// A band switch's areas are redrawn each on its own (rain at the left of
/// one band and the right of another: two areas, not their bounding box),
/// and the screen still equals a rewritten wallpaper's.
#[test]
fn a_band_switch_redraws_each_changed_area_not_their_bounding_box() {
    let (top, h) = (100u16, 40u16);
    let pool = rp_vram_map::POOL.at as usize;
    let at = [pool, pool + usize::from(h) * STRIDE16];
    let (mut r, mem) = gpu();
    let (mut want, wmem) = gpu();
    for y in top..top + 2 * h {
        let k = usize::from((y - top) / h);
        let row: Vec<u32> = (0..480)
            .map(|x| band_px(k, x, usize::from((y - top) % h)))
            .collect();
        want.wallpaper_row(y, &row);
    }
    want.wallpaper_changed();
    let mut f = Frame::new();
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    write_bands(&mut r, &at, usize::from(h));
    // The bands differ everywhere, so the areas name all of them, apart.
    let areas = [Rect::new(0, top, 200, h), Rect::new(200, top + h, 280, h)];
    r.wallpaper_bands(top, h, &[Some(at[0]), Some(at[1])], &[areas[0], areas[1]]);
    // Nothing else changed: the areas are the band switch's alone.
    let f = Frame::new();
    r.draw(&f);
    assert!(r.poll());
    assert_eq!(
        r.last.background_px,
        200 * 40 + 280 * 40,
        "the two areas only"
    );
    let mut w = Frame::new();
    w.damage(Rect::new(0, 0, W, H));
    want.draw(&w);
    assert!(want.poll());
    let (got, exp) = (shown(&mut r, &mem), shown(&mut want, &wmem));
    for a in areas {
        for y in a.y..a.y + a.h {
            for x in a.x..a.x + a.w {
                let i = usize::from(y) * 480 + usize::from(x);
                assert_eq!(got[i], exp[i], "({x}, {y})");
            }
        }
    }
}

/// A font of `n` 32 x 32 glyphs from 'A', its coverage a ramp (leaked: a
/// test's fonts live as long as the renderer).
fn big_font(n: usize, seed: u8) -> &'static Font {
    let glyphs: Vec<Glyph> = (0..n)
        .map(|k| {
            let cover: Vec<u8> = (0..32 * 32)
                .map(|i| {
                    (i as u8)
                        .wrapping_mul(7)
                        .wrapping_add(seed)
                        .wrapping_add(k as u8)
                })
                .collect();
            Glyph {
                w: 32,
                h: 32,
                left: 0,
                top: 32,
                advance: 34,
                cover: std::boxed::Box::leak(cover.into_boxed_slice()),
                sub: 0,
            }
        })
        .collect();
    std::boxed::Box::leak(std::boxed::Box::new(Font {
        line: 36,
        ascent: 32,
        first: b'A',
        glyphs: std::boxed::Box::leak(glyphs.into_boxed_slice()),
        glow: None,
        glows: false,
        more: None,
    }))
}

/// Each font in its colour, every one of its glyphs drawn (in lines of
/// 13: the glyph memory takes only the glyphs drawn), the whole screen
/// damaged.
fn all_glyphs_frame(fonts: &[(&'static Font, u32)]) -> Frame {
    let mut f = Frame::new();
    let mut line = 0u16;
    for &(font, colour) in fonts {
        let chars: Vec<u8> = (0..font.glyphs.len())
            .map(|k| font.first + k as u8)
            .collect();
        for part in chars.chunks(13) {
            f.text(8, 40 + 38 * line, font, colour, part);
            line += 1;
        }
    }
    f.damage(Rect::new(0, 0, W, H));
    f
}

/// R172: a look switch that keeps some (font, colour) pairs and adds new
/// ones, with the glyph memory full, uploads only the new pairs: the old
/// look's unused atlases are evicted one at a time, the shared ones stay
/// (flushing the whole memory uploaded every atlas still in use again).
/// The text stays right through the evictions.
#[test]
fn a_look_switch_uploads_only_its_new_atlases() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    // Five fonts that fill the glyph memory between them.
    let n = (Layout::X51V.glyphs.1 / 5 / 4096).min(super::GLYPHS);
    let fonts: Vec<&'static Font> = (0..5).map(|k| big_font(n, k as u8 * 31)).collect();
    // (a hair see-through: opaque words go as 4 bpp since R914, an eighth
    // of the memory, and never fill it; these keep the 32 bpp atlases)
    let (dark, light) = (0xFEE0_E0E0, 0xFE20_2020);
    // The second look draws its new pairs first, as a screen may: a flush
    // then would drop the shared ones in the same frame.
    let look = |second: bool| -> Vec<(&'static Font, u32)> {
        let mut v: Vec<_> = fonts
            .iter()
            .enumerate()
            .map(|(k, &f)| (f, if k >= 3 && second { light } else { dark }))
            .collect();
        if second {
            v.reverse();
        }
        v
    };
    let a = all_glyphs_frame(&look(false));
    r.draw(&a);
    assert!(r.poll());
    assert_eq!(r.last.atlases, 5, "the first look uploads its five");
    same(&shown(&mut r, &mem), &cpu.draw(&a), 2).unwrap();
    // The switch: three pairs kept, two new, no room for them.
    let b = all_glyphs_frame(&look(true));
    r.draw(&b);
    assert!(r.poll());
    assert_eq!(r.last.atlases, 2, "only the two new pairs are uploaded");
    assert_eq!(
        r.last.atlases_evicted, 2,
        "the old look's two unused ones go"
    );
    same(&shown(&mut r, &mem), &cpu.draw(&b), 2).unwrap();
    // And back: the same again the other way.
    r.draw(&a);
    assert!(r.poll());
    assert_eq!(r.last.atlases, 2);
    same(&shown(&mut r, &mem), &cpu.draw(&a), 2).unwrap();
    assert_eq!(r.stalls, 0);
}

/// The ruling of 2026-11-10 (ADR-0023 rule 4 amended): the image cache
/// evicts one picture at a time, the oldest not drawn this frame, where
/// it used to empty whole. Two big pictures fit, a third doesn't: the
/// one not drawn goes, the one drawn every frame stays uploaded.
#[test]
fn a_full_picture_cache_evicts_the_oldest_picture_not_the_whole_cache() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    // Three pictures of ~150 KB: two fit the 384 KiB cache, three don't.
    let big = |k: u32| -> &'static Image {
        let (w, h) = (250u16, 150u16);
        let px: &'static [u32] = Box::leak(
            (0..u32::from(w) * u32::from(h))
                .map(|i| 0xFF00_0000 | ((i % 251) << 16) | ((k * 60) << 8) | (i % 7))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );
        Box::leak(Box::new(Image { w, h, px }))
    };
    assert!(2 * 250 * 150 * 4 <= Layout::X51V.images.1);
    assert!(3 * 250 * 150 * 4 > Layout::X51V.images.1);
    let (a, b, c) = (big(1), big(2), big(3));
    let frame = |imgs: &[&'static Image]| {
        let mut f = Frame::new();
        f.clear();
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, 640),
            color: 0xFF10_2030,
        });
        for (k, &img) in imgs.iter().enumerate() {
            f.push(Cmd::Image {
                x: 20 + k as u16 * 200,
                y: 20 + k as u16 * 160,
                img,
            });
        }
        f.damage(Rect::new(0, 0, W, H));
        f
    };
    for (imgs, uploaded, evicted) in [
        (vec![a], 1, 0),
        (vec![b], 1, 0),
        // A drawn again, C new: B (not drawn this frame) goes, A stays.
        (vec![a, c], 1, 1),
        // Both kept: nothing uploaded.
        (vec![a, c], 0, 0),
    ] {
        let f = frame(&imgs);
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(
            (r.last.images, r.last.images_evicted),
            (uploaded, evicted),
            "pictures uploaded, evicted"
        );
        same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
    }
}

/// A list's edge fade (R1111: the volume over a film, a wrong band across
/// the list for as long as it was up): its two ramps and the page set aside
/// are three pictures, and room made for one when this frame's own pictures
/// fill the cache took the place of another already in hand.
#[test]
fn a_fade_with_the_picture_cache_full_has_its_own_ramps() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let pic = |w: u16, h: u16, k: u32| -> &'static Image {
        let px: &'static [u32] = Box::leak(
            (0..u32::from(w) * u32::from(h))
                .map(|i| 0xFF00_0000 | ((i % 251) << 16) | ((k * 60) << 8) | (i % 7))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );
        Box::leak(Box::new(Image { w, h, px }))
    };
    // 100 KB drawn once, then 150 and 130 KB beside the fade: the first
    // gives its place to a ramp, and nothing is left for the next.
    let (a, b, c) = (pic(200, 125, 1), pic(250, 150, 2), pic(200, 162, 3));
    let frame = |imgs: &[&'static Image], fade: bool| {
        let mut f = Frame::new();
        f.clear();
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, 640),
            color: 0xFF10_2030,
        });
        for (k, &img) in imgs.iter().enumerate() {
            f.push(Cmd::Image {
                x: 20 + k as u16 * 10,
                y: 20 + k as u16 * 200,
                img,
            });
        }
        if fade {
            f.push(Cmd::Fill {
                r: Rect::new(8, 500, 464, 96),
                color: 0xFFB0_B0A8,
            });
            for (y, up) in [(500, true), (564, false)] {
                f.push(Cmd::Fade {
                    r: Rect::new(8, y, 464, 32),
                    dim: 0,
                    up,
                });
            }
        }
        f.damage(Rect::new(0, 0, W, H));
        f
    };
    for f in [
        frame(&[a, b], false),
        frame(&[b, c], true),
        frame(&[b, c], true),
    ] {
        r.draw(&f);
        assert!(r.poll());
        same(&shown(&mut r, &mem), &cpu.draw(&f), 3).unwrap();
    }
    assert_eq!((r.stalls, r.refused), (0, 0));
}

/// An app's own window (R201): with a floor every command still matches
/// the CPU renderer (glass over the window, not the wallpaper), and with
/// it gone a change drawn later is over the wallpaper again.
#[test]
fn a_window_floor_matches_the_reference_and_goes() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let floor = Some((Rect::new(0, 36, W, 564), 0xFF10_1418, 0xFF2A_3440));
    let mut f = Frame::new();
    scene(&mut f, 0);
    f.set_floor(floor);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    let with = cpu.draw(&f);
    same(&shown(&mut r, &mem), &with, 2).unwrap();
    // The window is opaque: no wallpaper pixel inside it.
    let at = |v: &[u32], x: u16, y: u16| v[usize::from(y) * 480 + usize::from(x)];
    assert_ne!(at(&with, 470, 590) & 0xFF_FFFF, wall(470, 590) & 0xFF_FFFF);
    // Off: the same scene a little moved, over the wallpaper again.
    let mut g = Frame::new();
    scene(&mut g, 3);
    g.damage(Rect::new(0, 0, W, H));
    r.draw(&g);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &cpu.draw(&g), 2).unwrap();
}

/// The window's backdrop picture under the glass (design-language.md
/// version 3): a frame whose floor is the picture matches the CPU
/// renderer with the same picture, and a frame without the flag falls back
/// to the floor's row.
#[test]
fn a_backdrop_picture_under_the_glass_matches_the_reference() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    // A picture with a slope in every channel, in the pool.
    let at = 0xF0_0000usize;
    let pic: Vec<u16> = (0..usize::from(H))
        .flat_map(|y| {
            (0..usize::from(W))
                .map(move |x| ((x * 31 / 479) << 11 | (y * 63 / 639) << 5 | 9) as u16)
        })
        .collect();
    {
        let mut m = mem.borrow_mut();
        for (y, row) in pic.chunks(usize::from(W)).enumerate() {
            for (x, p) in row.iter().enumerate() {
                let i = at + y * STRIDE16 + x * 2;
                m[i..i + 2].copy_from_slice(&p.to_le_bytes());
            }
        }
    }
    r.set_floor_picture(Some(at));
    cpu.backdrop = Some(pic);
    let mut f = Frame::new();
    scene(&mut f, 0);
    f.set_floor(Some((Rect::new(0, 0, W, H), 0xFF10_1418, 0xFF2A_3440)));
    f.set_floor_picture(true);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
    // Without the flag: the row, in both.
    let mut g = Frame::new();
    scene(&mut g, 2);
    g.set_floor(Some((Rect::new(0, 0, W, H), 0xFF10_1418, 0xFF2A_3440)));
    g.damage(Rect::new(0, 0, W, H));
    r.draw(&g);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &cpu.draw(&g), 2).unwrap();
}

/// Ink's coverage picture (`Cmd::Cover`) draws exactly as the same pixels
/// would as a 32-bit picture in its colour (each pixel's four bits widened
/// by repeating them), the first pixel in a byte's high half, from an
/// eighth of the bytes.
#[test]
fn a_coverage_picture_draws_as_its_colour_through_four_bits_a_pixel() {
    use rp_draw::pics::Pics;
    let pics: &'static Pics<'static> = std::boxed::Box::leak(std::boxed::Box::new(Pics::new(
        std::boxed::Box::leak(std::vec![0; 4 + 32].into_boxed_slice()),
        &[(2, 2, 1), (16, 2, 1)],
    )));
    // Sixteen pixels a row, two rows: coverage 0, 1, .. 15, then back.
    let nib = |x: usize, y: usize| if y == 0 { x as u32 } else { 15 - x as u32 };
    let cover = pics.alloc(2, 2).unwrap();
    assert!(pics.write(cover, |w| {
        for (i, word) in w.iter_mut().enumerate() {
            let (y, x0) = (i / 2, (i % 2) * 8);
            *word = (0..8usize).fold(0, |acc, k| {
                let shift = 8 * (k / 2) as u32 + if k.is_multiple_of(2) { 4 } else { 0 };
                acc | nib(x0 + k, y) << shift
            });
        }
    }));
    let colour = 0xFFC0_3030;
    let argb = pics.alloc(16, 2).unwrap();
    assert!(pics.write(argb, |px| {
        for (i, p) in px.iter_mut().enumerate() {
            *p = (nib(i % 16, i / 16) * 17) << 24 | (colour & 0x00FF_FFFF);
        }
    }));
    let draw = |c: Cmd| {
        let (mut r, mem) = gpu();
        r.set_pics(pics);
        let mut f = Frame::new();
        f.push(Cmd::Fill {
            r: Rect::new(20, 70, 40, 20),
            color: 0xFF20_6080,
        });
        f.push(c);
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(r.last.pics_missed.n, 0);
        (shown(&mut r, &mem), r.last.image_bytes)
    };
    let (want, big) = draw(Cmd::Pic {
        x: 30,
        y: 80,
        pic: argb,
    });
    let (got, small) = draw(Cmd::Cover {
        x: 30,
        y: 80,
        pic: cover,
        color: colour,
    });
    assert_eq!(got, want);
    assert_eq!((small, big), (16, 128), "an eighth of the bytes uploaded");
    // Placed off the left edge and above the top, it is cut, not skewed.
    let (cut_want, _) = draw(Cmd::Pic {
        x: 0,
        y: -1,
        pic: argb,
    });
    let (cut_got, _) = draw(Cmd::Cover {
        x: 0,
        y: -1,
        pic: cover,
        color: colour,
    });
    assert_eq!(cut_got, cut_want);
}

/// An opaque 16-bit picture (`Cmd::Pic16`) draws exactly as the same pixels
/// would as a 32-bit opaque picture widened as the engine widens RGB565
/// (each channel's top bits repeated), two pixels a word with the first in
/// the low half, from half the bytes; cut at the top as `Pic` is.
#[test]
fn a_16_bit_picture_draws_as_its_widened_pixels_from_half_the_bytes() {
    use rp_draw::pics::Pics;
    let pics: &'static Pics<'static> = std::boxed::Box::leak(std::boxed::Box::new(Pics::new(
        std::boxed::Box::leak(std::vec![0; 8 * 3 + 16 * 3].into_boxed_slice()),
        &[(8, 3, 1), (16, 3, 1)],
    )));
    // Sixteen pixels a row, three rows, every channel's range walked.
    let p565 = |x: usize, y: usize| {
        ((x * 2 + y) as u16) << 11 | ((x * 4 + y * 7) as u16 & 0x3F) << 5 | (31 - x as u16)
    };
    let half = pics.alloc(8, 3).unwrap();
    assert!(pics.write(half, |w| {
        for (i, word) in w.iter_mut().enumerate() {
            let (y, x) = (i / 8, (i % 8) * 2);
            *word = u32::from(p565(x, y)) | u32::from(p565(x + 1, y)) << 16;
        }
    }));
    let full = pics.alloc(16, 3).unwrap();
    assert!(pics.write(full, |px| {
        for (i, p) in px.iter_mut().enumerate() {
            *p = rp_gfx::render::from565(p565(i % 16, i / 16));
        }
    }));
    let draw = |c: Cmd| {
        let (mut r, mem) = gpu();
        r.set_pics(pics);
        let mut f = Frame::new();
        f.push(Cmd::Fill {
            r: Rect::new(20, 70, 40, 20),
            color: 0xFF20_6080,
        });
        f.push(c);
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(r.last.pics_missed.n, 0);
        (shown(&mut r, &mem), r.last.image_bytes)
    };
    for (x, y) in [(30, 80), (0, -1), (470, 637)] {
        let (want, big) = draw(Cmd::Pic { x, y, pic: full });
        let (got, small) = draw(Cmd::Pic16 { x, y, pic: half });
        assert_eq!(got, want, "at ({x}, {y})");
        assert_eq!((small, big), (96, 192), "half the bytes uploaded");
    }
}

/// What is under a solid 16-bit picture is not drawn (R1111: the Videos
/// card's large picture out of the dark), and the screen is what drawing it
/// all makes; a picture that can't be had hides nothing.
#[test]
fn nothing_is_drawn_under_a_solid_16_bit_picture() {
    use rp_draw::pics::Pics;
    let pics: &'static Pics<'static> = std::boxed::Box::leak(std::boxed::Box::new(Pics::new(
        std::boxed::Box::leak(std::vec![0; 60 * 80 + 120 * 80].into_boxed_slice()),
        &[(60, 80, 1), (120, 80, 1)],
    )));
    let half = pics.alloc(60, 80).unwrap();
    assert!(pics.write(half, |w| w.fill(0x1234_1234)));
    let full = pics.alloc(120, 80).unwrap();
    assert!(pics.write(full, |px| px.fill(rp_gfx::render::from565(0x1234))));
    let draw = |c: Option<Cmd>, area: Rect| {
        let (mut r, mem) = gpu();
        r.set_pics(pics);
        for damage in [SCREEN, SCREEN, area, area] {
            let mut f = Frame::new();
            scene(&mut f, 0);
            f.push(Cmd::Panel {
                r: Rect::new(20, 40, 300, 300),
                art: &PANEL,
                cut: 0,
                left: 0,
            });
            f.text(60, 120, &FONT, 0xFFFF_FFFF, b"ABBA");
            if let Some(c) = c {
                f.push(c);
            }
            // The dark over it, as it comes out.
            f.push(Cmd::Tint {
                r: Rect::new(50, 100, 120, 80),
                color: 0x8000_0000,
            });
            f.damage(damage);
            r.draw(&f);
            assert!(r.poll());
        }
        (shown(&mut r, &mem), r.last)
    };
    let (x, y) = (50, 100);
    // Its own place, one inside it, one past its edges.
    for (area, all) in [
        (Rect::new(50, 100, 120, 80), true),
        (Rect::new(60, 110, 60, 40), true),
        (Rect::new(44, 96, 140, 100), false),
    ] {
        let (want, open) = draw(Some(Cmd::Pic { x, y, pic: full }), area);
        let (got, shut) = draw(Some(Cmd::Pic16 { x, y, pic: half }), area);
        assert_eq!(got, want, "in {area:?}");
        assert!(shut.px_blend < open.px_blend, "{shut:?} {open:?}");
        if all {
            // The picture's own copy, and nothing before it.
            assert_eq!(shut.px_copy, u32::from(area.w) * u32::from(area.h));
        }
    }
    // Gone from the store: what is under it shows, as with none.
    let area = Rect::new(50, 100, 120, 80);
    let (none, _) = draw(None, area);
    pics.free(half);
    let (got, last) = draw(Some(Cmd::Pic16 { x, y, pic: half }), area);
    assert_eq!(last.pics_missed.n, 1);
    assert_eq!(got, none);
}

/// Two 16-bit pictures of 300 KB, which the 384 KiB picture cache can't
/// hold together, over a panel.
fn two_large(
    first: Option<rp_draw::pics::Pic>,
    second: Option<rp_draw::pics::Pic>,
) -> std::boxed::Box<Frame> {
    let mut f = std::boxed::Box::new(Frame::new());
    f.push(Cmd::Panel {
        r: Rect::new(0, 0, 480, 640),
        art: &PANEL,
        cut: 0,
        left: 0,
    });
    f.text(60, 420, &FONT, 0xFFFF_FFFF, b"ABBA");
    for (pic, y) in [(first, 0), (second, 320)] {
        if let Some(pic) = pic {
            f.push(Cmd::Pic16 { x: 0, y, pic });
        }
    }
    f.damage(SCREEN);
    f
}

fn large_store() -> &'static rp_draw::pics::Pics<'static> {
    use rp_draw::pics::Pics;
    std::boxed::Box::leak(std::boxed::Box::new(Pics::new(
        std::boxed::Box::leak(std::vec![0; 2 * 240 * 320].into_boxed_slice()),
        &[(240, 320, 2)],
    )))
}

/// Looking for solid pictures loads none: two that don't fit together cost
/// no more uploads with the rule than without it, frame after frame.
#[test]
fn hiding_under_solid_pictures_loads_none_to_find_out() {
    let run = |solids: bool| {
        let pics = large_store();
        let [a, b] = [0x1234_1234, 0x4321_4321].map(|c| {
            let p = pics.alloc(240, 320).unwrap();
            assert!(pics.write(p, |w| w.fill(c)));
            p
        });
        let (mut r, mem) = gpu();
        r.solids = solids;
        r.set_pics(pics);
        let mut cost = Vec::new();
        for _ in 0..3 {
            r.draw(&two_large(Some(a), Some(b)));
            assert!(r.poll());
            assert_eq!(r.last.pics_missed.n, 0);
            cost.push((r.last.image_bytes, r.last.images_evicted));
        }
        (cost, shown(&mut r, &mem))
    };
    let ((with, got), (without, want)) = (run(true), run(false));
    for (a, b) in with.iter().zip(&without) {
        assert!(a.0 <= b.0 && a.1 <= b.1, "{with:?} against {without:?}");
    }
    assert!(
        without[1].0 > 0,
        "they fit together: the test shows nothing"
    );
    assert!(got == want, "other pixels");
}

/// A picture in the cache when the frame begins, pushed out by the frame's
/// own before its turn and gone from the store: what it hid is drawn.
#[test]
fn a_solid_picture_lost_before_its_turn_leaves_what_was_under_it() {
    let run = |solids: bool| {
        let pics = large_store();
        let kept = pics.alloc(240, 320).unwrap();
        assert!(pics.write(kept, |w| w.fill(0x1234_1234)));
        let other = pics.alloc(240, 320).unwrap();
        assert!(pics.write(other, |w| w.fill(0x4321_4321)));
        let (mut r, mem) = gpu();
        r.solids = solids;
        r.set_pics(pics);
        for _ in 0..2 {
            r.draw(&two_large(None, Some(kept)));
            assert!(r.poll());
        }
        pics.free(kept);
        r.draw(&two_large(Some(other), Some(kept)));
        assert!(r.poll());
        assert_eq!(r.last.pics_missed.n, 1);
        shown(&mut r, &mem)
    };
    let got = run(true);
    assert!(got == run(false), "other pixels");
    // The panel under it, not the picture.
    let row = &got[500 * usize::from(W)..][..usize::from(W)];
    assert!(row.iter().all(|&p| p != model::widen(0x1234) & 0x00FF_FFFF));
}

/// One cell of a 16-bit atlas drawn through a clip, the picture placed so
/// the cell lands in the clip (Contacts' picture chooser, R397: twelve
/// thumbnails in the program's map slot, each its own clipped `Pic16`):
/// inside the clip the cell's pixels exactly, outside it the screen as it
/// was.
#[test]
fn a_clipped_16_bit_picture_shows_one_cell_of_its_atlas() {
    use rp_draw::pics::Pics;
    let pics: &'static Pics<'static> = std::boxed::Box::leak(std::boxed::Box::new(Pics::new(
        std::boxed::Box::leak(std::vec![0; 8 * 8].into_boxed_slice()),
        &[(8, 8, 1)],
    )));
    // Sixteen pixels by eight: cells of 4, four across, two down.
    let p565 = |x: usize, y: usize| ((x * 2 + y) as u16) << 11 | ((y * 8 + x) as u16) << 5 | 7;
    let atlas = pics.alloc(8, 8).unwrap();
    assert!(pics.write(atlas, |w| {
        for (i, word) in w.iter_mut().enumerate() {
            let (y, x) = (i / 8, (i % 8) * 2);
            *word = u32::from(p565(x, y)) | u32::from(p565(x + 1, y)) << 16;
        }
    }));
    let frame = |cell: Option<(u16, u16, usize, usize)>| {
        let (mut r, mem) = gpu();
        r.set_pics(pics);
        let mut f = Frame::new();
        f.push(Cmd::Fill {
            r: Rect::new(90, 190, 30, 30),
            color: 0xFF20_6080,
        });
        if let Some((x, y, ox, oy)) = cell {
            f.clip(Some(Rect::new(x, y, 4, 4)));
            f.push(Cmd::Pic16 {
                x: x - ox as u16,
                y: y as i16 - oy as i16,
                pic: atlas,
            });
            f.clip(None);
        }
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(r.last.pics_missed.n, 0);
        shown(&mut r, &mem)
    };
    let before = frame(None);
    // Cell 6 (third across, second down), at an odd x on the screen.
    for (x, y) in [(101u16, 201u16), (100, 200)] {
        let got = frame(Some((x, y, 8, 4)));
        for sy in 185..225u16 {
            for sx in 85..125u16 {
                let at = usize::from(sy) * usize::from(W) + usize::from(sx);
                let inside = (x..x + 4).contains(&sx) && (y..y + 4).contains(&sy);
                let want = if inside {
                    let (cx, cy) = (usize::from(sx - x) + 8, usize::from(sy - y) + 4);
                    model::widen(p565(cx, cy)) & 0x00FF_FFFF
                } else {
                    before[at]
                };
                assert_eq!(got[at], want, "({sx}, {sy}) with the cell at ({x}, {y})");
            }
        }
    }
}

/// A zoom's layers (`Cmd::Layers`, Calendar's zoom D): a captured frame is
/// drawn whole into layer B and the screen shown kept in layer A, the
/// screen untouched; a shown frame is A whole with B's content scaled into
/// the card by the scale word (nearest pixel, source `(i * s) >> 5`, B9),
/// both ways; the next ordinary frame is drawn whole and right.
#[test]
fn a_zoom_shows_one_layer_whole_and_the_other_scaled_into_its_card() {
    use rp_draw::LayerOp;
    let scene = |f: &mut Frame, k: u32| {
        f.push(Cmd::Fill {
            r: Rect::new(0, 36, W, 564),
            color: 0xFF00_0000 | (k * 0x30_2010),
        });
        for i in 0..8u16 {
            f.push(Cmd::Fill {
                r: Rect::new(20 + i * 50, 60 + i * 40, 30 + i * 3, 25),
                color: 0xFF00_0000 | (u32::from(i) * 0x1F_0B07 + k * 0x55_0000),
            });
        }
    };
    let frame = |k: u32, op: Option<LayerOp>| {
        let mut f = Frame::new();
        scene(&mut f, k);
        if let Some(op) = op {
            f.push(Cmd::Layers { op });
        }
        f.damage(Rect::new(0, 0, W, H));
        f
    };
    // What each view looks like drawn plainly.
    let plain = |k: u32| {
        let (mut r, mem) = gpu();
        r.draw(&frame(k, None));
        assert!(r.poll());
        shown(&mut r, &mem)
    };
    let (month, day) = (plain(1), plain(2));
    for zoom_in in [true, false] {
        let (mut r, mem) = gpu();
        r.draw(&frame(1, None));
        assert!(r.poll());
        assert_eq!(shown(&mut r, &mem), month);
        // Captured: nothing shown changes. Only where the lists differ is
        // drawn (the content: the shell's difference), the rest from the
        // screen shown, and the landing shows exactly the day (below).
        let mut f = Frame::new();
        scene(&mut f, 2);
        f.push(Cmd::Layers {
            op: LayerOp::Capture { part: 0, of: 2 },
        });
        f.damage(Rect::new(0, 36, W, 564));
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(r.last.rects, 1, "only the damage drawn, its top half");
        assert_eq!(shown(&mut r, &mem), month, "the screen stays as it was");
        // Part 1: the same list (no damage of its own), its bottom half.
        let mut f = Frame::new();
        scene(&mut f, 2);
        f.push(Cmd::Layers {
            op: LayerOp::Capture { part: 1, of: 2 },
        });
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(r.last.rects, 1, "the damage's bottom half");
        assert_eq!(shown(&mut r, &mem), month, "the screen still as it was");
        // Layer A is the month (on screen at the capture), B the day; the
        // card holds B zooming in, A zooming out.
        let (whole, inner) = (&month, &day);
        let content = Rect::new(0, 36, W, 564);
        for card in [
            Rect::new(80, 166, 64, 46),
            Rect::new(46, 111, 239, 264),
            Rect::new(0, 36, W, 564),
        ] {
            r.draw(&frame(
                2,
                Some(LayerOp::Show {
                    card,
                    from: content,
                    arriving_in_card: zoom_in,
                    band: 0,
                }),
            ));
            assert!(r.poll());
            let got = shown(&mut r, &mem);
            let (sx, sy) = (
                u32::from(content.w) * 32 / u32::from(card.w),
                u32::from(content.h) * 32 / u32::from(card.h),
            );
            let (bg, fg) = if zoom_in {
                (whole, inner)
            } else {
                (inner, whole)
            };
            for (y, x) in (0..H)
                .step_by(7)
                .flat_map(|y| (0..W).step_by(5).map(move |x| (y, x)))
            {
                let i = usize::from(y) * usize::from(W) + usize::from(x);
                let want = if card.contains_point(x, y) {
                    let fx = u32::from(content.x) + ((u32::from(x - card.x) * sx) >> 5);
                    let fy = u32::from(content.y) + ((u32::from(y - card.y) * sy) >> 5);
                    fg[fy as usize * usize::from(W) + fx as usize]
                } else {
                    bg[i]
                };
                assert_eq!(got[i], want, "{card:?} at ({x}, {y}), in {zoom_in}");
            }
        }
        // Landed: layer B, the frame captured, is the screen's; then
        // ordinary frames go on from it drawing nothing again (the other
        // picture brought forward whole once), right every time.
        r.draw(&frame(2, Some(LayerOp::Land)));
        assert!(r.poll());
        assert_eq!(shown(&mut r, &mem), day, "landed on the captured frame");
        let mut once = true;
        for _ in 0..3 {
            let mut f = frame(2, None);
            // (The shell's difference: the list as the landed frame's, no
            // damage.)
            f.clear();
            scene(&mut f, 2);
            r.draw(&f);
            assert!(r.poll());
            assert_eq!(shown(&mut r, &mem), day);
            if once {
                assert_eq!(r.last.forward, 1, "the other picture brought forward");
                once = false;
            }
            assert_eq!(r.last.rects, 0, "nothing drawn again");
        }
    }
    // A zoom left before it lands: ordinary frames drawn whole, right.
    let (mut r, mem) = gpu();
    r.draw(&frame(1, None));
    assert!(r.poll());
    r.draw(&frame(2, Some(LayerOp::Capture { part: 0, of: 2 })));
    assert!(r.poll());
    r.draw(&frame(2, Some(LayerOp::Capture { part: 1, of: 2 })));
    assert!(r.poll());
    r.draw(&frame(
        2,
        Some(LayerOp::Show {
            card: Rect::new(46, 111, 239, 264),
            from: Rect::new(0, 36, W, 564),
            arriving_in_card: true,
            band: 0,
        }),
    ));
    assert!(r.poll());
    for _ in 0..3 {
        let mut f = Frame::new();
        scene(&mut f, 2);
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(shown(&mut r, &mem), day);
    }
}

/// An app's window opening on the layers (R395): each step shows B's part
/// of the window as it is (no scale word) and the title bar beside it, over
/// A; the whole of A is copied only while the back picture doesn't already
/// hold it round the last window (the first step), so a growing window
/// costs its window, one copy; a shrinking one copies A whole again. Right
/// pixel for pixel every step.
#[test]
fn an_opening_window_shows_its_part_of_b_and_copies_only_what_grew() {
    use rp_draw::LayerOp;
    let scene = |f: &mut Frame, k: u32| {
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, W, H),
            color: 0xFF00_0000 | (k * 0x30_2010),
        });
        for i in 0..8u16 {
            f.push(Cmd::Fill {
                r: Rect::new(20 + i * 50, 10 + i * 70, 30 + i * 3, 25),
                color: 0xFF00_0000 | (u32::from(i) * 0x1F_0B07 + k * 0x55_0000),
            });
        }
    };
    let frame = |k: u32, op: Option<LayerOp>| {
        let mut f = Frame::new();
        scene(&mut f, k);
        if let Some(op) = op {
            f.push(Cmd::Layers { op });
        }
        f
    };
    let plain = |k: u32| {
        let (mut r, mem) = gpu();
        let mut f = frame(k, None);
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        shown(&mut r, &mem)
    };
    let (today, app) = (plain(1), plain(2));
    let (mut r, mem) = gpu();
    let mut f = frame(1, None);
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    for part in 0..4 {
        let mut f = frame(2, Some(LayerOp::Capture { part, of: 4 }));
        if part == 0 {
            f.damage(Rect::new(0, 0, W, H));
        }
        r.draw(&f);
        assert!(r.poll());
        assert_eq!(shown(&mut r, &mem), today, "the screen as it was");
    }
    let title = Rect::new(0, 0, W, 36);
    let screen = u32::from(W) * u32::from(H);
    let mut held = false;
    for (i, card) in [
        Rect::new(52, 252, 96, 96),
        Rect::new(40, 200, 200, 200),
        Rect::new(10, 100, 400, 450),
        Rect::new(0, 36, W, H - 36),
        // Smaller again (not an opening's, but the picture must be right).
        Rect::new(100, 300, 50, 50),
    ]
    .into_iter()
    .enumerate()
    {
        r.draw(&frame(
            2,
            Some(LayerOp::Show {
                card,
                from: card,
                arriving_in_card: true,
                band: 36,
            }),
        ));
        assert!(r.poll());
        let got = shown(&mut r, &mem);
        for (y, x) in (0..H)
            .step_by(3)
            .flat_map(|y| (0..W).step_by(3).map(move |x| (y, x)))
        {
            let k = usize::from(y) * usize::from(W) + usize::from(x);
            let want = if card.contains_point(x, y) || title.contains_point(x, y) {
                app[k]
            } else {
                today[k]
            };
            assert_eq!(got[k], want, "step {i}: {card:?} at ({x}, {y})");
        }
        let window = u32::from(card.w) * u32::from(card.h) + u32::from(W) * 36;
        // Steps 0 and 1 copy A whole (neither picture holds it round a
        // window yet: step 1's back is the screen captured, A exactly, so
        // only step 0 must); step 4 shrank.
        let whole = r.last.px_copy == screen + window;
        assert!(
            whole || r.last.px_copy == window,
            "step {i}: {}",
            r.last.px_copy
        );
        match i {
            0 | 4 => assert!(whole, "step {i}: A whole"),
            _ => {
                assert!(!whole, "step {i}: only the window");
                held = true;
            }
        }
    }
    assert!(held);
    // Landed: the app, then ordinary frames go on from it, right.
    r.draw(&frame(2, Some(LayerOp::Land)));
    assert!(r.poll());
    assert_eq!(shown(&mut r, &mem), app);
    for _ in 0..2 {
        r.draw(&frame(2, None));
        assert!(r.poll());
        assert_eq!(shown(&mut r, &mem), app);
    }
}

/// A list dragged (R414): rows of opaque and see-through fills redrawn at
/// a new offset each frame. Last frame's damage comes forward only where
/// this frame's misses it (a corner, not the whole window again), no
/// background is copied under a fill (each writes its whole rectangle),
/// glass moving every frame never rebuilds the background, and every
/// frame matches the reference.
#[test]
fn a_dragged_list_copies_only_what_it_must() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let window = Rect::new(20, 100, 420, 400);
    let list = |f: &mut Frame, off: u16| {
        f.clear();
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, 40),
            color: 0xFF20_3040,
        });
        f.push(Cmd::Clip { r: window });
        for k in 0..9u16 {
            let y = 100 + k * 50 - off;
            f.push(Cmd::Fill {
                r: Rect::new(20, y, 420, 40),
                color: if k % 2 == 0 { 0xFF30_4050 } else { 0x9040_5060 },
            });
            f.text(40, y + 28, &FONT, 0xFFFF_FFFF, b"AB");
        }
    };
    let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
    let mut f = Frame::new();
    list(&mut f, 0);
    f.damage(SCREEN);
    r.draw(&f);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
    // The window whole, then all of it but its lower right corner (a
    // damage that misses 20 x 200 of the frame before's).
    let corner = [Rect::new(20, 100, 420, 200), Rect::new(20, 300, 400, 200)];
    for (k, off) in [3u16, 7, 12, 18, 25].into_iter().enumerate() {
        list(&mut f, off);
        if k % 2 == 0 {
            f.damage(window);
        } else {
            for d in corner {
                f.damage(d);
            }
        }
        r.draw(&f);
        assert!(r.poll());
        let drawn: u32 = f.dirty().iter().map(area).sum();
        // (Frame 0: the still bar, seen twice, goes in.)
        assert_eq!(r.last.background, k == 0, "frame {k}: background");
        // Drawn: the fills' pixels and the gaps between them, plus what
        // comes forward (the corner at most; frame 0 follows a whole frame
        // and brings the whole screen forward).
        assert!(
            k == 0 || r.last.px_copy <= drawn + 20 * 200,
            "frame {k}: {} px copied for {drawn} drawn",
            r.last.px_copy
        );
        same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap_or_else(|e| panic!("frame {k}: {e}"));
    }
}

/// R414: Notes' paper, each sheet a rounded rectangle (two crossing opaque
/// fills) over a binding drawn under it, a translucent strip half under
/// the next sheet and text the next sheet hides: every pixel is written
/// once, not once a fill (the binding and the first fill only where the
/// second leaves them; the text under a sheet not drawn), same pixels.
#[test]
fn opaque_paper_is_drawn_once_not_once_a_fill() {
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let window = Rect::new(20, 100, 420, 400);
    let sheets = |f: &mut Frame, off: u16| {
        f.clear();
        f.push(Cmd::Clip { r: window });
        for k in 0..5u16 {
            let y = 104 + k * 80 - off;
            // The binding, peeking out above the sheet.
            f.push(Cmd::Fill {
                r: Rect::new(60, y, 340, 12),
                color: 0xFF60_5040,
            });
            // A translucent strip, its lower half under the sheet.
            f.push(Cmd::Fill {
                r: Rect::new(30, y + 2, 400, 16),
                color: 0x8020_6080,
            });
            // Text the sheet hides whole.
            f.text(80, y + 30, &FONT, 0xFF10_1010, b"AB");
            // The sheet: a rounded rectangle, two crossing fills.
            f.push(Cmd::Fill {
                r: Rect::new(34, y + 10, 392, 70),
                color: 0xFFF0_E8D0,
            });
            f.push(Cmd::Fill {
                r: Rect::new(30, y + 14, 400, 62),
                color: 0xFFF0_E8D0,
            });
            f.text(50, y + 40, &FONT, 0xFF20_2020, b"AB");
        }
    };
    let area = |r: &Rect| u32::from(r.w) * u32::from(r.h);
    let mut f = Frame::new();
    sheets(&mut f, 0);
    f.damage(SCREEN);
    r.draw(&f);
    assert!(r.poll());
    same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap();
    for (k, off) in [4u16, 9, 15, 22].into_iter().enumerate() {
        sheets(&mut f, off);
        f.damage(window);
        r.draw(&f);
        assert!(r.poll());
        // Each pixel of the window copied (background or opaque fill) at
        // most once (frame 0 follows a whole one: the screen comes forward);
        // the strips blended only where no sheet covers them
        // (8 rows of 400 a sheet, and the 4 x 4 of each end beside the
        // sheet's narrower fill).
        assert!(
            k == 0 || r.last.px_copy <= area(&window),
            "frame {k}: {} px copied for a {} px window",
            r.last.px_copy,
            area(&window)
        );
        assert!(
            r.last.px_blend <= 5 * (400 * 8 + 4 * 8),
            "frame {k}: {} px blended",
            r.last.px_blend
        );
        // The hidden text of each sheet in the window, not drawn.
        assert!(r.last.hidden >= 4, "frame {k}: {} hidden", r.last.hidden);
        same(&shown(&mut r, &mem), &cpu.draw(&f), 2).unwrap_or_else(|e| panic!("frame {k}: {e}"));
    }
}

static FROSTED: PanelArt = PanelArt {
    radius: 4,
    rows: &[0; 64],
    top: [0; 2],
    bottom: [0; 2],
    side: 0,
    corners: [&CORNERS[0], &CORNERS[1], &CORNERS[2], &CORNERS[3]],
    frost: true,
    xf: rp_draw::Xf::NONE,
};

/// A corner clear only at its outer pixel, and all but clear elsewhere.
static CURVE_PX: [u32; 16] = {
    let mut p = [0x0100_0000u32; 16];
    p[0] = 0;
    p
};
static CURVE: Image = Image {
    w: 4,
    h: 4,
    px: &CURVE_PX,
};
static FROSTED_CURVE: PanelArt = PanelArt {
    radius: 4,
    rows: &[0; 64],
    top: [0; 2],
    bottom: [0; 2],
    side: 0,
    corners: [&CURVE, &CURVE, &CURVE, &CURVE],
    frost: true,
    xf: rp_draw::Xf::NONE,
};

/// The photo, 2026-12-05 (square corners on every glass plate): inside a
/// corner's curve the frost, as under the body; outside it (the corner
/// clear there) the sharp wallpaper.
#[test]
fn an_aero_corner_has_the_frost_inside_its_curve_and_the_wallpaper_outside() {
    let (mut r, mem) = gpu();
    let mut f = Frame::new();
    let frost = [0x07E0u16; W as usize];
    for y in 0..H {
        r.frost_row(y, &frost);
    }
    f.clear();
    f.push(Cmd::Panel {
        r: Rect::new(100, 100, 300, 200),
        art: &FROSTED_CURVE,
        cut: 0,
        left: 0,
    });
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    let v = shown(&mut r, &mem);
    let near = |a: u32, b: u32| {
        (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= 2)
    };
    let green = model::widen(0x07E0) & 0xFF_FFFF;
    assert_eq!(
        v[100 * 480 + 100],
        wall(100, 100) & 0xFF_FFFF,
        "outside the curve"
    );
    assert!(
        near(v[101 * 480 + 101], green),
        "inside the curve: the frost"
    );
    assert!(
        near(v[103 * 480 + 102], green),
        "the corner's square, inside"
    );
    // The body beside it, the frost too: no square seam.
    assert!(near(v[101 * 480 + 110], green));
}

/// The photo of kit 20 (2026-12-25): what a page drew round a pane
/// stays outside each corner's curve. The backdrop was put back there,
/// a dark wedge at each corner over anything but the bare backdrop: a
/// page's wash, a card under a key.
#[test]
fn a_corner_leaves_what_is_drawn_outside_its_curve() {
    let (mut r, mem) = gpu();
    let frost = [0x07E0u16; W as usize];
    for y in 0..H {
        r.frost_row(y, &frost);
    }
    let wash = 0xFFC0_C0C8u32;
    let panel = |r: Rect| Cmd::Panel {
        r,
        art: &FROSTED_CURVE,
        cut: 0,
        left: 0,
    };
    let (card, key) = (Rect::new(40, 60, 400, 300), Rect::new(42, 160, 180, 40));
    for floor in [false, true] {
        let mut f = Frame::new();
        if floor {
            f.set_floor(Some((Rect::new(0, 0, W, H), 0xFF20_4060, 0xFF20_4060)));
        }
        f.push(Cmd::Tint {
            r: Rect::new(0, 0, W, H),
            color: wash,
        });
        f.push(panel(card));
        // (a mark over the card, to tell it from the frost: 2 px from its
        // side, where a volume key lies 8 px from its sheet's)
        f.push(Cmd::Tint {
            r: Rect::new(41, 100, 398, 200),
            color: 0xFF80_2010,
        });
        f.push(panel(key));
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        let v = shown(&mut r, &mem);
        for (q, under) in [(card, wash), (key, 0xFF80_2010)] {
            // (this art's corners are clear at their first pixel only; the
            // real art's four are held by xtask's every-screen check)
            let got = v[usize::from(q.y) * 480 + usize::from(q.x)];
            assert_eq!(
                got,
                model::widen(to565(under)) & 0xFF_FFFF,
                "the corner of {q:?}, a window's floor {floor}: {got:06X}"
            );
        }
    }
}

/// R201 under the frost (the kit of 2026-12-05 showed the wallpaper through
/// every app): an Aero panel inside an app's window reads the window's
/// floor, never the frost; outside the window, the frost.
#[test]
fn aero_glass_in_an_app_window_reads_its_floor_not_the_wallpaper() {
    let (mut r, mem) = gpu();
    let frost = [0x07E0u16; W as usize];
    for y in 0..H {
        r.frost_row(y, &frost);
    }
    let floor = 0xFF20_4060u32;
    let mut f = Frame::new();
    // The window: the lower half; the panel across both halves.
    f.set_floor(Some((Rect::new(0, 320, W, 320), floor, floor)));
    f.push(Cmd::Panel {
        r: Rect::new(100, 200, 300, 300),
        art: &FROSTED_CURVE,
        cut: 0,
        left: 0,
    });
    f.damage(Rect::new(0, 0, W, H));
    r.draw(&f);
    assert!(r.poll());
    let v = shown(&mut r, &mem);
    let near = |a: u32, b: u32| {
        (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= 4)
    };
    let green = model::widen(0x07E0) & 0xFF_FFFF;
    assert!(
        near(v[250 * 480 + 250], green),
        "above the window: the frost"
    );
    assert!(
        near(v[400 * 480 + 250], floor & 0xFF_FFFF),
        "in the window: its floor, {:08X}",
        v[400 * 480 + 250]
    );
    // The corners inside the window too (bottom ones at y 496..500).
    // (The test corner's alpha of 1 is a sixteenth in the engine: ~6%.)
    let dim = |a: u32, b: u32| {
        (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= 10)
    };
    assert!(
        dim(v[498 * 480 + 102], floor & 0xFF_FFFF) && !near(v[498 * 480 + 102], green),
        "a corner in the window: {:08X} (the body beside it {:08X})",
        v[498 * 480 + 102],
        v[498 * 480 + 150]
    );
}

/// The glass streaks in every glass panel (2026-12-05): with a backdrop
/// picture of two screens, Aero glass inside the window reads the second
/// (the first lit by the streaks); the window's bare backdrop, and glass
/// that is not Aero, read the first.
#[test]
fn aero_glass_in_an_app_window_reads_the_backdrops_lit_copy() {
    let (mut r, mem) = gpu();
    let frost = [0x07E0u16; W as usize];
    for y in 0..H {
        r.frost_row(y, &frost);
    }
    // The backdrop: a screen of dark blue, and under it a screen of red
    // (standing for its lit copy: unmistakable).
    let at = rp_vram_map::POOL.at as usize;
    let (plain, lit) = (0x0010u16, 0xF800u16);
    {
        let mut m = mem.borrow_mut();
        for (k, px) in [plain, lit].into_iter().enumerate() {
            for i in 0..usize::from(W) * usize::from(H) {
                let o = at + k * crate::SCREEN_BYTES + i * 2;
                m[o..o + 2].copy_from_slice(&px.to_le_bytes());
            }
        }
    }
    let draw = |r: &mut Mbx2dRenderer<Bus, Mem>, art: &'static PanelArt| {
        let mut f = Frame::new();
        f.set_floor(Some((Rect::new(0, 0, W, H), 0xFF00_0000, 0xFF00_0000)));
        f.set_floor_picture(true);
        f.push(Cmd::Panel {
            r: Rect::new(100, 200, 300, 300),
            art,
            cut: 0,
            left: 0,
        });
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
    };
    let near = |a: u32, b: u16| {
        let b = model::widen(b);
        (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= 8)
    };
    let (body, bare) = (350 * 480 + 250, 50 * 480 + 250);
    // One screen only: glass reads the backdrop as it is (as before).
    r.set_floor_picture(Some(at));
    draw(&mut r, &FROSTED);
    let v = shown(&mut r, &mem);
    assert!(near(v[body], plain) && near(v[bare], plain));
    // Two: Aero glass reads the lit copy, the bare backdrop the plain one.
    r.set_floor_picture(Some(at));
    r.set_floor_frost(true);
    draw(&mut r, &FROSTED);
    let v = shown(&mut r, &mem);
    assert!(near(v[body], lit), "under Aero glass: {:08X}", v[body]);
    assert!(near(v[bare], plain), "the bare backdrop: {:08X}", v[bare]);
}

/// SPB-7b: under an Aero panel (clear glass here, so what is under it shows
/// as it is) the wallpaper until every frost row is in, then the frost;
/// a new frost (from row 0) is read once it is whole.
#[test]
fn aero_glass_reads_the_frost_once_it_is_whole() {
    let (mut r, mem) = gpu();
    let mut f = Frame::new();
    let body = (300usize, 200usize); // a pixel inside the body
    let draw = |r: &mut Mbx2dRenderer<Bus, Mem>, f: &mut Frame| {
        f.clear();
        f.push(Cmd::Panel {
            r: Rect::new(100, 100, 300, 200),
            art: &FROSTED,
            cut: 0,
            left: 0,
        });
        f.damage(Rect::new(0, 0, W, H));
        r.draw(f);
        assert!(r.poll());
    };
    let at = |v: &[u32]| v[body.1 * 480 + body.0];
    let frost = 0x07E0u16; // green
    let row = [frost; W as usize];
    // Half the rows: not yet.
    for y in 0..H / 2 {
        r.frost_row(y, &row);
    }
    draw(&mut r, &mut f);
    assert_eq!(at(&shown(&mut r, &mem)), wall(300, 200) & 0xFF_FFFF);
    for y in H / 2..H {
        r.frost_row(y, &row);
    }
    for _ in 0..2 {
        draw(&mut r, &mut f);
        assert_eq!(at(&shown(&mut r, &mem)), model::widen(frost) & 0xFF_FFFF);
    }
    // Outside the panel: the wallpaper, sharp.
    assert_eq!(shown(&mut r, &mem)[50 * 480 + 50], wall(50, 50) & 0xFF_FFFF);
    // A new frost: not read until it is whole, then read.
    let blue = [0x001Fu16; W as usize];
    for y in 0..H / 2 {
        r.frost_row(y, &blue);
    }
    for _ in 0..2 {
        draw(&mut r, &mut f);
    }
    assert_eq!(at(&shown(&mut r, &mem)), wall(300, 200) & 0xFF_FFFF);
    for y in H / 2..H {
        r.frost_row(y, &blue);
    }
    for _ in 0..2 {
        draw(&mut r, &mut f);
    }
    assert_eq!(at(&shown(&mut r, &mem)), model::widen(0x001F) & 0xFF_FFFF);
}

/// The screen as the display mixes it (the reference the emulator matches:
/// `rp_drv_mbx_display::scanout`), RGB888 a pixel.
fn mixed(r: &mut Mbx2dRenderer<Bus, Mem>, mem: &model::Shared) -> Vec<[u8; 3]> {
    let mut out = vec![0u8; usize::from(W) * usize::from(H) * 3];
    let regs = &r.parts().0.regs;
    // (The rig never starts the panel's sync, which the model takes for a
    // dark screen: every picture would compare equal, black.)
    let read = |o| regs.reg(o) | u32::from(o == rp_drv_mbx_display::reg::DSCTRL) << 31;
    rp_drv_mbx_display::scanout::compose(read, &mem.borrow(), &mut out);
    out.as_chunks::<3>().0.to_vec()
}

/// An app closing in depth captures Today in one frame: the kept picture
/// of Today is layer B's base (`seed`), so only what the frame marks is
/// drawn, never Today whole, and never the app's pixels under it. The
/// motion then runs backwards from the app whole and ends on Today.
#[test]
fn an_app_closing_in_depth_starts_todays_picture_from_the_kept_one() {
    use rp_draw::LayerOp;
    let frame = |k: u32, op: Option<LayerOp>, mark: Rect| {
        let mut f = Frame::new();
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, W, H),
            color: 0xFF00_0000 | (k * 0x30_2010),
        });
        for i in 0..8u16 {
            f.push(Cmd::Fill {
                r: Rect::new(20 + i * 50, 60 + i * 60, 30 + i * 3, 45),
                color: 0xFF00_0000 | (u32::from(i) * 0x1F_0B07 + k * 0x55_0000),
            });
        }
        if let Some(op) = op {
            f.push(Cmd::Layers { op });
        }
        f.damage(mark);
        f
    };
    let whole = Rect::new(0, 0, W, H);
    let show = |r: &mut Mbx2dRenderer<Bus, Mem>, f: &Frame| {
        r.draw(f);
        assert!(r.poll());
        r.flip();
    };
    let (mut r, mem) = gpu();
    show(&mut r, &frame(1, None, whole));
    let home = mixed(&mut r, &mem);
    // Today left: kept by the next draw, the app's.
    r.keep_shown();
    show(&mut r, &frame(2, None, whole));
    let app = mixed(&mut r, &mem);
    assert_ne!(home, app);
    // Back: Today's frame differs from the kept picture nowhere but a
    // corner it marks; one captured frame.
    assert!(r.seed());
    let blits0 = r.last.blits;
    let _ = blits0;
    show(
        &mut r,
        &frame(
            1,
            Some(LayerOp::Capture { part: 0, of: 1 }),
            Rect::new(0, 0, 40, 40),
        ),
    );
    assert!(r.last.seeded, "from the kept picture");
    assert_eq!(mixed(&mut r, &mem), app, "captured, not shown");
    let back = LayerOp::Depth { p: 0, back: true };
    show(&mut r, &frame(1, Some(back), Rect::default()));
    assert!(r.depth_shown());
    assert_eq!(mixed(&mut r, &mem), app, "nothing changes as it starts");
    for _ in 0..20 {
        NOW.with(|n| n.set(n.get().wrapping_add(18)));
        show(&mut r, &frame(1, Some(back), Rect::default()));
    }
    // (R877) a refresh's step counted once, however often it is ticked in
    // its blanking; the next refresh's counted again
    let t0 = r.depth_ticks;
    assert!(r.depth_tick());
    assert!(r.depth_tick());
    assert_eq!(r.depth_ticks, t0.wrapping_add(1), "one a refresh");
    NOW.with(|n| n.set(n.get().wrapping_add(17)));
    assert!(r.depth_tick());
    assert_eq!(r.depth_ticks, t0.wrapping_add(2), "the next refresh's");
    assert_eq!(mixed(&mut r, &mem), home, "Today whole as the motion ends");
    show(&mut r, &frame(1, Some(LayerOp::Land), Rect::default()));
    assert!(!r.depth_shown());
    assert_eq!(mixed(&mut r, &mem), home, "landed on Today, every pixel");
}

/// An app opening in depth (`LayerOp::Depth`, the pick of 2026-12-05):
/// from its first frame the display mixes the two layers (the leaving one
/// on the video plane over black, the arriving one on the graphics plane
/// over it); nothing changes on the glass as it starts, the mix on the way
/// is the two layers at their size steps and alphas, and it ends on the
/// arriving layer with the planes as they always are. Closing runs it
/// backwards; left mid-way, or with the video plane taken, the screen is
/// simply right.
#[test]
fn an_opening_in_depth_mixes_the_two_layers_on_the_planes() {
    use rp_draw::{LayerOp, depth};
    use rp_drv_mbx_display::layers::reg as lreg;
    let scene = |f: &mut Frame, k: u32| {
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, W, H),
            color: 0xFF00_0000 | (k * 0x30_2010),
        });
        for i in 0..8u16 {
            f.push(Cmd::Fill {
                r: Rect::new(20 + i * 50, 60 + i * 60, 30 + i * 3, 45),
                color: 0xFF00_0000 | (u32::from(i) * 0x1F_0B07 + k * 0x55_0000),
            });
        }
    };
    let frame = |k: u32, op: Option<LayerOp>| {
        let mut f = Frame::new();
        scene(&mut f, k);
        if let Some(op) = op {
            f.push(Cmd::Layers { op });
        }
        f.damage(Rect::new(0, 0, W, H));
        f
    };
    let plain = |k: u32| {
        let (mut r, mem) = gpu();
        r.draw(&frame(k, None));
        assert!(r.poll());
        mixed(&mut r, &mem)
    };
    let (home, app) = (plain(1), plain(2));
    assert!(
        home != app && home.iter().any(|p| *p != [0; 3]),
        "pictures read"
    );
    let solo = |r: &mut Mbx2dRenderer<Bus, Mem>| {
        let regs = &r.parts().0.regs;
        let g = regs.reg(rp_drv_mbx_display::reg::GSCADR);
        (
            g & (3 << 27 | 3 << 24),
            regs.reg(lreg::VSCADR) >> 31,
            regs.reg(rp_drv_mbx_display::reg::GBBASE) >> 24,
        )
    };
    let captured = || {
        let (mut r, mem) = gpu();
        r.draw(&frame(1, None));
        assert!(r.poll());
        for part in 0..2 {
            r.draw(&frame(2, Some(LayerOp::Capture { part, of: 2 })));
            assert!(r.poll());
        }
        assert_eq!(mixed(&mut r, &mem), home);
        (r, mem)
    };
    let later = |ms: u32| NOW.with(|n| n.set(n.get().wrapping_add(ms)));
    let at = |pic: &[[u8; 3]], x: u32, y: u32| pic[(y * u32::from(W) + x) as usize];
    for back in [false, true] {
        let (mut r, mem) = captured();
        // Opening: A (home) leaves, B (the app) arrives. Closing: B rises
        // under A leaving, so it starts on A whole as well.
        let (far, near) = if back { (&app, &home) } else { (&home, &app) };
        r.draw(&frame(2, Some(LayerOp::Depth { p: 0, back })));
        assert!(r.poll());
        r.flip();
        assert!(r.depth_shown());
        if !back {
            assert_eq!(mixed(&mut r, &mem), home, "nothing changes as it starts");
        }
        let mut seen_steps = std::collections::BTreeSet::new();
        for _ in 0..12 {
            later(18);
            r.draw(&frame(2, Some(LayerOp::Depth { p: 0, back })));
            assert!(r.poll());
            r.flip();
            let regs = &r.parts().0.regs;
            let a = regs.reg(rp_drv_mbx_display::reg::GBBASE) >> 24;
            let d = regs.reg(lreg::VBBASE) >> 24;
            // The alphas are one place of the motion's.
            let q = a as u8;
            assert_eq!(d, u32::from(depth::dim(q)), "the dimming with the fade");
            // The mix is the two layers at the size steps drawn (a frame
            // ahead of the alphas' place at most), every pixel.
            let dp = r.depth.expect("under way");
            let (fs, ns) = (
                u32::from(dp.far.unwrap()),
                u32::from(dp.near[r.front].unwrap()),
            );
            let (sunk, crop) = (
                Rect::new(
                    (W - (u32::from(W) * 32 / fs) as u16) / 2,
                    (H - (u32::from(H) * 32 / fs) as u16) / 2,
                    (u32::from(W) * 32 / fs) as u16,
                    (u32::from(H) * 32 / fs) as u16,
                ),
                (
                    (W - (u32::from(W) * ns / 32) as u16) / 2,
                    (H - (u32::from(H) * ns / 32) as u16) / 2,
                ),
            );
            let got = mixed(&mut r, &mem);
            for y in 0..u32::from(H) {
                for x in 0..u32::from(W) {
                    let n = at(
                        near,
                        u32::from(crop.0) + ((x * ns) >> 5),
                        u32::from(crop.1) + ((y * ns) >> 5),
                    );
                    let f = if sunk.contains_point(x as u16, y as u16) {
                        at(
                            far,
                            ((x - u32::from(sunk.x)) * fs) >> 5,
                            ((y - u32::from(sunk.y)) * fs) >> 5,
                        )
                    } else {
                        [0; 3]
                    };
                    for ch in 0..3 {
                        let v = (u32::from(f[ch]) * d + 127) / 255;
                        let want = (u32::from(n[ch]) * a + v * (255 - a) + 127) / 255;
                        assert_eq!(
                            u32::from(at(&got, x, y)[ch]),
                            want,
                            "({x}, {y}) at alpha {a}, dim {d}, steps {fs} {ns}, closing {back}"
                        );
                    }
                }
            }
            seen_steps.insert((fs, ns));
        }
        assert!(seen_steps.len() >= 3, "the sizes stepped: {seen_steps:?}");
        // Past its length: the arriving layer whole and opaque; landed,
        // the planes are the graphics plane alone and the picture B.
        later(300);
        assert!(r.depth_tick());
        let end = mixed(&mut r, &mem);
        r.draw(&frame(2, Some(LayerOp::Land)));
        assert!(r.poll());
        r.flip();
        assert_eq!(solo(&mut r), (0, 0, 0xFF), "the planes as they always are");
        assert!(!r.depth_shown());
        assert_eq!(mixed(&mut r, &mem), app, "landed on layer B");
        if !back {
            assert_eq!(end, app, "nothing pops as it lands");
        }
    }
    // Left mid-way by an ordinary frame: the planes put back, the screen
    // drawn whole, right.
    let (mut r, mem) = captured();
    for _ in 0..3 {
        later(30);
        r.draw(&frame(2, Some(LayerOp::Depth { p: 0, back: false })));
        assert!(r.poll());
        r.flip();
    }
    assert!(r.depth_shown());
    r.draw(&frame(2, None));
    assert_eq!(solo(&mut r), (0, 0, 0xFF), "put back before it draws");
    assert!(r.poll());
    r.flip();
    assert_eq!(mixed(&mut r, &mem), app);
    // The video plane taken (the page layer, the look's fade): the frame
    // lands at once, the planes untouched.
    let (mut r, mem) = captured();
    r.allow_depth(false);
    r.draw(&frame(2, Some(LayerOp::Depth { p: 0, back: false })));
    assert!(r.poll());
    r.flip();
    assert_eq!(solo(&mut r), (0, 0, 0xFF));
    assert_eq!(mixed(&mut r, &mem), app);
}

static SOLID_PX: [u32; 16] = [0xFF33_6699; 16];
static SOLID: Image = Image {
    w: 4,
    h: 4,
    px: &SOLID_PX,
};
static SOLID_ROWS: [u32; 64] = [0xFF33_6699; 64];
static SOLID_ART: PanelArt = PanelArt {
    radius: 4,
    rows: &SOLID_ROWS,
    top: [0xFF33_6699; 2],
    bottom: [0xFF33_6699; 2],
    side: 0xFF33_6699,
    corners: [&SOLID, &SOLID, &SOLID, &SOLID],
    frost: false,
    xf: rp_draw::Xf::NONE,
};

/// R630: the contrast dial reaches a panel's fills and its corner
/// pictures, and a change of dial never shows a corner kept from the old
/// one (the corners are kept by the art's place, which the dial doesn't
/// change): set, changed back, set again, each frame's corner is the
/// body's colour through that frame's map.
#[test]
fn the_contrast_dial_maps_a_panel_and_a_new_dial_drops_its_kept_corners() {
    let (mut r, mem) = gpu();
    let key = (9u8, false);
    let m = rp_draw::look::from_default(key.0, key.1);
    let near = |a: u32, b: u32| {
        (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= 8)
    };
    let mut f = Frame::new();
    for (k, dial) in [None, Some(key), None, Some(key)].into_iter().enumerate() {
        f.clear();
        f.set_dial(dial);
        f.push(Cmd::Panel {
            r: Rect::new(100, 100, 200, 120),
            art: &SOLID_ART,
            cut: 0,
            left: 0,
        });
        f.damage(Rect::new(0, 0, W, H));
        r.draw(&f);
        assert!(r.poll());
        let v = shown(&mut r, &mem);
        let want = rp_draw::dialed(0xFF33_6699, dial.map(|_| &m)) & 0xFF_FFFF;
        for (x, y, what) in [(101, 101, "corner"), (150, 150, "body"), (101, 160, "side")] {
            let got = v[y * 480 + x];
            assert!(
                near(got, want),
                "frame {k} ({what}): {got:06X}, want {want:06X}"
            );
        }
    }
}

/// The backdrop behind a slid list (R524): told only what turned since the
/// picture it paints was shown (two frames ago), every frame shown is the
/// plain backdrop with its lit copy where the glass is, alone or after a
/// frame's own drawing outside the area (under the same fence), and a frame
/// drawn after the slide is whole on both screens.
#[test]
fn the_backdrop_behind_a_slid_list_is_exact_and_drawing_goes_on_after_it() {
    let (mut r, mem) = gpu();
    let at = rp_vram_map::POOL.at as usize;
    let px = |lit: bool, i: usize| -> u16 {
        // (every place its own colour, so a copy to the wrong place shows)
        (i as u16).wrapping_mul(if lit { 40_503 } else { 25_173 })
    };
    {
        let mut m = mem.borrow_mut();
        for lit in [false, true] {
            for i in 0..usize::from(W) * usize::from(H) {
                let o = at + usize::from(lit) * SCREEN_BYTES + i * 2;
                m[o..o + 2].copy_from_slice(&px(lit, i).to_le_bytes());
            }
        }
    }
    let floor = (at, at + SCREEN_BYTES);
    let area = Rect::new(0, 100, W, 400);
    let mark = |color| Cmd::Fill {
        r: Rect::new(20, 20, 60, 30),
        color,
    };
    let frame = |color, damage: &[Rect]| {
        let mut f = Frame::new();
        f.push(mark(color));
        for d in damage {
            f.damage(*d);
        }
        f
    };
    let all = Rect::new(0, 0, W, H);
    for _ in 0..3 {
        r.draw(&frame(0xFF20_40C0, &[all]));
        assert!(r.poll());
    }
    // The glass: one card, moved every frame; the mark outside the area
    // changes in some frames (drawn, then the copies, one fence).
    let card = |k: u16| Rect::new(16, 120 + 13 * k, 448, 60);
    let colour = |k: u16| if k % 3 == 1 { 0xFFC0_4020 } else { 0xFF20_40C0 };
    let mut want_head = std::vec::Vec::new();
    for k in 0..7u16 {
        let now = card(k);
        let changed = k > 0 && colour(k) != colour(k - 1);
        let mark_at = [Rect::new(20, 20, 60, 30)];
        let f = frame(colour(k), if changed { &mark_at[..] } else { &[] });
        r.draw(&f);
        assert!(r.behind(area, floor, (0, 0, 0, &[]), &mut |put| {
            if k < 2 {
                // (neither screen holds the backdrop yet)
                put(area, false);
            } else {
                put(card(k - 2), false);
            }
            put(now, true);
        }));
        assert!(r.poll());
        let v = shown(&mut r, &mem);
        let (mut plain, pm) = gpu();
        plain.draw(&frame(colour(k), &[all]));
        assert!(plain.poll());
        want_head = shown(&mut plain, &pm)[..100 * 480].to_vec();
        assert!(v[..100 * 480] == want_head, "above the area, frame {k}");
        for y in area.y..area.bottom() {
            for x in 0..W {
                let i = usize::from(y) * 480 + usize::from(x);
                let lit = !now.intersect(&Rect::new(x, y, 1, 1)).is_empty();
                assert_eq!(v[i], model::widen(px(lit, i)) & 0xFF_FFFF, "{k} {x} {y}");
            }
        }
    }
    assert!(!want_head.is_empty());
    // Drawn again: the area whole once, then a small change; both screens
    // then hold what a renderer that never slid has.
    let c = colour(6);
    let (mut plain, pm) = gpu();
    plain.draw(&frame(c, &[all]));
    assert!(plain.poll());
    let want = shown(&mut plain, &pm);
    r.draw(&frame(c, &[area]));
    assert!(r.poll());
    assert!(shown(&mut r, &mem) == want, "the first frame after");
    r.draw(&frame(c, &[Rect::new(0, 0, 2, 2)]));
    assert!(r.poll());
    assert!(shown(&mut r, &mem) == want, "the second");
}

/// R1183: strips a few pixels apart (Now Playing's meters) are drawn as one
/// area; far ones, and any the area cache would keep, stay their own; all
/// that was listed is still covered.
#[test]
fn areas_near_each_other_are_drawn_as_one() {
    let mut l = [Rect::default(); MAX_DIRTY];
    l[0] = Rect::new(184, 182, 64, 64);
    for i in 0..7u16 {
        l[1 + usize::from(i)] = Rect::new(336 + 14 * i, 211 + 2 * i, 10, 125 - 2 * i);
    }
    let was = l;
    let mut n = 8;
    super::join(&mut l, &mut n);
    assert_eq!(n, 2, "{:?}", &l[..n]);
    assert!(
        was.iter()
            .all(|r| l[..n].iter().any(|d| d.intersect(r) == *r))
    );
    // one large enough for the cache keeps its rectangle
    let big = Rect::new(0, 0, 200, 100);
    let mut l = [big, Rect::new(200, 0, 2, 100)];
    let mut n = 2;
    super::join(&mut l, &mut n);
    assert_eq!((n, l[0]), (2, big));
    let mut n = 0;
    super::join(&mut l, &mut n);
    assert_eq!(n, 0);
}

/// Letters past ASCII (R1128): each a plain letter and its own part, drawn
/// as the CPU draws them, in opaque and see-through words; more of them at
/// once than the table holds ([`MORE`]) still all draw, and a pair given up
/// for room comes back right.
#[test]
fn letters_past_ascii_draw_as_the_cpu_draws_them_past_their_table_too() {
    use rp_draw::{Extra, HALF, More};
    const N: usize = 249;
    let leak = |v: Vec<u8>| -> &'static [u8] { Box::leak(v.into_boxed_slice()) };
    let codes: Vec<u16> = (0..N as u16).map(|k| 0xA1 + k).collect();
    let extras: Vec<Extra> = (0..N)
        .map(|k| Extra {
            at: k as u16,
            w: 2 + (k % 5) as u8,
            h: 1 + (k % 4) as u8,
            left: (k % 6) as i8 - 2,
            top: 10 + (k % 3) as i8,
            advance: 9,
            base: if k % 7 == 0 { 0 } else { b'A' },
        })
        .collect();
    let more: &'static More = Box::leak(Box::new(More {
        codes: Box::leak(codes.into_boxed_slice()),
        extras: Box::leak(extras.into_boxed_slice()),
        cover: leak((0..N + 16).map(|k| (k * 57 + 13) as u8).collect()),
    }));
    let glyphs: &'static [Glyph] = Box::leak(Box::new([Glyph {
        w: 7,
        h: 8,
        left: 0,
        top: 8,
        advance: 9,
        cover: leak((0..28).map(|k| (k * 91 + 5) as u8).collect()),
        sub: HALF,
    }]));
    let font: &'static Font = Box::leak(Box::new(Font {
        line: 18,
        ascent: 14,
        first: b'A',
        glyphs,
        glow: None,
        glows: false,
        more: Some(more),
    }));
    let words: Vec<std::string::String> = (0..N as u32)
        .map(|k| char::from_u32(0xA1 + k).unwrap())
        .collect::<Vec<char>>()
        .chunks(40)
        .map(|c| c.iter().collect())
        .collect();
    let frame = |colors: &[u32], words: &[std::string::String]| {
        let mut f = Frame::new();
        let mut y = 20;
        for &color in colors {
            for w in words {
                f.text(20, y, font, color, w.as_bytes());
                y += 20;
            }
        }
        f.damage(Rect::new(0, 0, W, H));
        f
    };
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    // (first a pair with none of them, the oldest when their table fills:
    // giving it up makes no room there, so the next goes too)
    let plain = [std::string::String::from("A")];
    for (colors, words) in [
        (&[0xFF40_8040][..], &plain[..]),
        (&[0xFFE0_E0E0], &words[..2]),
        (&[0x9020_4060], &words[..]),
        (&[0xFFE0_E0E0, 0x9020_4060, 0xFF10_2030], &words[..]),
        (&[0xFFE0_E0E0], &words[..2]),
    ] {
        let f = frame(colors, words);
        r.draw(&f);
        assert!(r.poll());
        let want = cpu.draw(&f);
        same(&shown(&mut r, &mem), &want, 2).unwrap();
        assert_ne!(want, cpu.draw(&frame(&[], &[])), "the words show");
        cpu.draw(&f);
    }
    assert_eq!((r.stalls, r.refused), (0, 0));
}

/// The ring opening over Today (today-0274 on the X51v: all of Today drawn
/// under the carousel's stage, "0 hidden"): the last fill hides everything
/// before it however many smaller fills came first.
#[test]
fn a_stage_over_a_busy_screen_hides_it_all_past_the_covers_kept() {
    let (mut r, mem) = gpu();
    let stage = Rect::new(0, 36, 480, 564);
    let mut f = Frame::new();
    for k in 0..48u16 {
        let (x, y) = (8 + k % 6 * 76, 40 + k / 6 * 54);
        f.push(Cmd::Fill {
            r: Rect::new(x, y, 60 + k % 3, 40),
            color: 0xFF20_3040 + u32::from(k) * 0x0102,
        });
        f.text(x + 4, y + 24, &FONT, 0xFFFF_FFFF, b"AB");
    }
    f.push(Cmd::Fill {
        r: stage,
        color: 0xFF10_1828,
    });
    f.damage(SCREEN);
    r.draw(&f);
    assert!(r.poll());
    let reference = Reference::new().draw(&f);
    assert_eq!(r.last.hidden, 96, "the fills and words under the stage");
    same(&shown(&mut r, &mem), &reference, 2).unwrap();
}

/// R1062: every color of a font drawn from one set of colorless letters, and
/// every glow, black or white, from another: each word still comes out in its
/// own color and its own glow, beside the others in one frame, whole and at
/// each of the engine's sixteen steps of fading.
#[test]
fn words_that_share_their_letters_keep_their_own_color_and_glow() {
    static GLOWS: Font = Font {
        glows: true,
        ..FONT
    };
    let (mut r, mem) = gpu();
    let mut cpu = Reference::new();
    let inks = [0xFF_FFFF, 0x00_0000, 0xFF_C040, 0x10_40A0, 0xE0_2020];
    // (white, gold: a black glow; black, blue, red: a white one)
    let ring = |c| rp_draw::glow_ring(&GLOWS, 0xFF00_0000 | c, b"A");
    let dark = |c| ring(c) == Some(0xFF00_0000);
    assert!(inks.iter().all(|&c| ring(c).is_some()));
    assert!(inks.iter().any(|&c| dark(c)) && !inks.iter().all(|&c| dark(c)));
    let words = |step: u32| {
        let mut f = Frame::new();
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, W, H),
            color: 0xFF60_7080,
        });
        for (k, c) in inks.iter().enumerate() {
            f.text(
                20,
                40 + 30 * k as u16,
                &GLOWS,
                (step * 17) << 24 | c,
                b"AAAA",
            );
        }
        f.damage(Rect::new(0, 0, W, H));
        f
    };
    for step in (1..=15).rev() {
        let f = words(step);
        r.draw(&f);
        assert!(r.poll());
        let got = shown(&mut r, &mem);
        same(&got, &cpu.draw(&f), 2).unwrap_or_else(|e| panic!("step {step}: {e}"));
        // one set for the words' step, and the glows' the once
        assert_eq!(
            r.last.atlases,
            if step == 15 { 2 } else { 1 },
            "step {step}"
        );
    }
}
