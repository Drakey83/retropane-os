//! Windows Mobile's 3D scenes on our own path (`RP_TABENCH_WM=1`, R1151,
//! docs/drivers/3d.toml): `rp-wmprobe`'s "RGB565 texture bilinear" and "2000
//! small Gouraud triangles" (tools/wmbench/rp-wmprobe.c `module_gl`), whose
//! Dell figures are in `local/rp-wmprobe-5.txt`: 20 frames a scene after one
//! that isn't timed, each cleared, drawn and shown before the next begins,
//! the total over 20. The triangles' corners are anywhere on the screen, so
//! they are large ones, whatever the probe calls them; the same `rand`
//! sequence makes the same ones.
//!
//! Rule 0. Dell's driver clears, feeds the tile accelerator from the CPU and
//! flips at the refresh. Ours feeds it in tight runs, one state block and one
//! list for the scene, draws off screen and copies the picture in with the
//! 2D engine as the panel's blanking begins (ADR-0034, as the OS shows
//! every picture). Both clocks: Windows Mobile's, then the OS's.
//!
//! The corners are turned into floats and the colours packed every frame, as
//! `glDrawArrays` must for Dell's. Nothing for the owner to do; it returns by
//! itself.
//!
//! Built with `RP_TABENCH_WORDS=1` instead (R1151, `3d.tsp` and
//! `3d.ta-table`): the words copied from Dell's driver whose meaning isn't
//! known, each changed alone, on the textured quad and on 2,000 triangles
//! under 3 pixels across (where a size or edge limit would show). The picture
//! against Dell's word's, the pixels lit, and both stages' times say whether
//! the chip needs the word, ignores it or does better without; Dell's own
//! again after each, so a change that sticks isn't blamed on the next.
//!
//! Built with `RP_TABENCH_DIRECT=1` (R1151), two scenes more, the ones above
//! unchanged and the textured one run again as the control. On 2026-12-26
//! its 17.0 ms of work (TA 1.4, render 12.5, copy 3.1) just missed the 16.4
//! ms refresh, so every frame took two.
//!
//! - **The textured frame straight into the screen** (ADR-0034 P1 C, as the
//!   OS draws): no copy, so 13.9 ms of work. *Dell's* driver keeps three
//!   pictures (two more of 600 KiB) and flips in the blanking, a refresh or
//!   two late; a textbook's double buffer costs one. Ours has one picture and
//!   draws top down behind the panel's beam, begun at the line the last
//!   render's own time says is safe ([`safe_from`]). The next frame's TA
//!   memory is zeroed while this one is drawn. The TA itself never runs
//!   beside a render: Half-Life's runner saw that hang the core (R340).
//!   Then the same frames with each tile row's landing watched against the
//!   beam: how many showed whole.
//! - **2,000 small triangles** ([`small`]), where the probe's cover the
//!   screen 152 times: `rp-wmprobe`'s "triangles" part draws the same.
//! - **The probe's triangles, each a little nearer than the last**
//!   ([`Scene::Nearest`]), beside the same as Dell's driver sends them. Dell
//!   draws opaque triangles with the depth compare "always" and no depth
//!   written, and ours copied it: on 2026-12-26 the render took 705 ms, 1.1
//!   core clocks for every pixel of all 152 layers, so nearly all of it went
//!   into pixels painted over later. The chip can drop a covered pixel before
//!   colouring it if it knows which is in front. In a list drawn in order the
//!   later one is, so the driver can say so itself: a rising depth, written.
//!   The picture must stay the same to the bit.
//! - **All of them at the clock games run at** ([`GAME`]), a figure of its
//!   own beside the everyday one, each picture held to the everyday clock's.
//!   Straight into the screen only: off screen isn't safe there.

use core::fmt::Write;

use rp_drv_blit2d::{self as cmd, Engine, MBX, reg, reset_core};
use rp_drv_mbx_display::clock;
use rp_drv_mbx_display::reg::GSCADR;
use rp_drv_mbx_display::{PixelFormat, Plane, flip_start, scan_line};
use rp_drv_mbx3d::{self as m3, ta};
use rp_hal_api::RegisterBus;
use rp_hal_mem::{bytes_as_pixels_mut, store32_volatile, words_as_bytes_mut};
use rp_hal_pxa27x::{Mmio, cpu, rt};
use rp_hal_x51v::devices::RunLog;
use rp_mbx3d_render::{
    LocalMem, Picture, PixelFormat as TargetFormat, Target, Texture, UV_ONE, binner, fixed, format,
    upload,
};
use rp_vram_map::{FENCE, POOL, Pool, SAFE_END};

use super::{
    CLOCK, DIRECT, FROM_TA, FROM_TA_NEXT, FULL, H, MARKER, Rig, SPOT, TA, TA_LIMIT_US, TA_NEXT,
    TARGET, TARGET_WORDS, Vram, W, WORDS, background_strip, us_since,
};

#[path = "spot.rs"]
mod spot;

macro_rules! log {
    ($($t:tt)*) => {{ let _ = writeln!(RunLog, $($t)*); }};
}

/// What the screen is filled with before a watched frame: a colour the
/// texture doesn't hold two of side by side (full red and blue, no green).
const FILLED: u32 = 0xF81F_F81F;
/// The probe's `RENDERS`.
const FRAMES: u32 = 20;
/// The probe's triangles.
const TRIANGLES: usize = 2_000;
/// ... and of a scene whose untimed frame took longer than [`SLOW_US`]: the
/// emulator's 3D core is software, and the triangles cover the screen some
/// 150 times over.
const SLOW_FRAMES: u32 = 2;
const SLOW_US: u32 = 2_000_000;
/// The longest a render may take (Dell's slowest frame here is 613 ms; the
/// emulator's takes seconds).
const RENDER_LIMIT_US: u32 = 30_000_000;
/// The words' own, as what they do on the chip isn't known and there are 60
/// of them: until Dell's word is timed, then 20 times what it took and this
/// at least; and the whole part's ([`Bench::words`]).
const WORD_FIRST_US: u32 = 2_000_000;
/// ... and a frame's of `spot.rs`: the X51v takes some 9 ms, the emulator
/// a good part of a second.
const SPOT_LIMIT_US: u32 = 5_000_000;
const WORD_LEAST_US: u32 = 200_000;
const WORDS_LIMIT_US: u32 = 220_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scene {
    Textured,
    Triangles,
    /// [`tiny`]'s, their corners in 1/16 pixels.
    Tiny,
    /// [`small`]'s, their corners in 1/16 pixels.
    Small,
    /// [`corners`]'s, each nearer than the one before it.
    Nearest,
    /// [`small`]'s, each in its first corner's colour.
    SmallFlat,
    /// [`small`]'s, textured, white.
    SmallTextured,
    /// [`small`]'s, textured and shaded: what a game's models are.
    SmallShaded,
}
/// The scenes of the direct build whose pictures the game clock is held to.
const HELD: [Scene; 4] = [
    Scene::Textured,
    Scene::Small,
    Scene::Triangles,
    Scene::Nearest,
];

/// The panel's lines a refresh (0-644, the picture's first 640).
const LINES: u32 = 645;
/// The clock Half-Life runs at, 13 x 29 / 3 = 125.67 MHz with the cores at
/// divide 1: the owner's step for scenes the TA sorts, as all of these are
/// (ADR-0035, "The TA path's step"). Not the 136.50 / 1 of scenes sorted by
/// the CPU: there the TA's hung about once in five.
const GAME: clock::Rung = clock::Rung {
    speed: clock::Speed::ladder(29 << 7 | 3 << 4 | 1),
    div: 1,
};
// As run 32 proved it on the X51v (local/cardlog/port-runner-0032.txt:
// 1,200 frames, no hang), the memory timing word too.
const _: () = assert!(GAME.speed.khz() == 125_666 && GAME.speed.lmtim == 0x844B2);
/// Timed frames of the triangles that cover the screen, in this build.
const COVERED_FRAMES: u32 = 3;
/// Lines the beam keeps ahead of the render's own pace at the bottom: three
/// tile rows, 1.2 ms.
const AHEAD: u32 = 48;
/// Frames watched row by row.
const WATCHED: u32 = 5;

/// The first line the beam may be on when a top-down render of `render_us`
/// begins, for the render never to pass it: a render quicker than the beam
/// gains on it all the way down, so the beam gets what it gains as a start.
const fn safe_from(render_us: u32, refresh_us: u32) -> u32 {
    let beam = render_us.saturating_mul(LINES) / refresh_us;
    let from = (H + AHEAD).saturating_sub(beam);
    if from < AHEAD {
        AHEAD
    } else if from > H {
        H
    } else {
        from
    }
}
const _: () = assert!(safe_from(12_496, 16_432) == 198 && safe_from(16_000, 16_432) == 60);
const _: () = assert!(safe_from(30_000, 16_432) == AHEAD && safe_from(0, 16_432) == H);

/// Whether tile row `row`, landing with the beam `beam` lines from the top of
/// the refresh the render began in, shows in one piece: after the beam has
/// left its last line and before it is back at its first.
const fn whole(row: u32, beam: u32) -> bool {
    beam > row * 16 + 15 && beam < LINES + row * 16
}
const _: () = assert!(whole(0, 16) && !whole(0, 15) && whole(39, 644) && !whole(39, 639));
const _: () = assert!(whole(0, 644) && !whole(0, 645) && !whole(39, 645 + 624));

/// Dell's words with no known reason, and what each is tried as: the TSP
/// word's bit (register 0), or the TA start table's register. The rest of the
/// TSP word is known (`rp_drv_mbx3d`'s constants: source ONE, no fog, depth
/// always, no depth write), as is `0x85C` bit 7 (audit C78).
const TRIED: [(&str, usize, u32); 15] = [
    ("TSP without bit 21", 0, 1 << 21),
    ("0x848 as 0", 0x848, 0),
    ("0x848 as 0x7FFF", 0x848, 0x7FFF),
    ("0x848 as 0xFF0000", 0x848, 0x00FF_0000),
    ("0x848 as 4", 0x848, 4),
    ("0x854 as 0", 0x854, 0),
    ("0x854 as 0.001", 0x854, 0x3A83_126F),
    ("0x854 as 1.0", 0x854, 0x3F80_0000),
    ("0x858 as 0", 0x858, 0),
    ("0x858 as 0.001", 0x858, 0x3A83_126F),
    ("0x858 as 1.0", 0x858, 0x3F80_0000),
    ("0x85C without bit 0", 0x85C, 1),
    ("0x85C without bit 5", 0x85C, 1 << 5),
    ("0x85C with Dell's bit 6", 0x85C, ta::DROP_SMALL),
    ("0x85C without bit 18", 0x85C, 1 << 18),
];

impl Scene {
    const fn name(self) -> &'static str {
        match self {
            Self::Textured => "textured",
            Self::Triangles => "triangles",
            Self::Tiny => "tiny triangles",
            Self::Small => "small triangles",
            Self::Nearest => "triangles, each nearer than the last",
            Self::SmallFlat => "small flat triangles",
            Self::SmallTextured => "small textured triangles",
            Self::SmallShaded => "small textured, shaded triangles",
        }
    }
}

/// One frame's parts, in microseconds.
#[derive(Clone, Copy, Default)]
struct Parts {
    feed: u32,
    ta: u32,
    render: u32,
    copy: u32,
}

struct Bench {
    e: Engine<Mmio>,
    mem: Vram,
    ready: ta::Ready,
    screen: Plane,
    tex: Texture,
    /// Two words a corner: `x | y << 16`, then its colour.
    corners: &'static mut [u32],
    /// The one of [`TRIED`] in place now.
    tried: Option<usize>,
    /// The CPU kept off the 2700G's memory while it draws ([`Bench::direct`]
    /// clears the other TA memory after the render, not during it).
    quiet: bool,
    /// When a render is given up on, and when the words began.
    render_limit: u32,
    words_from: Option<u32>,
    /// One hung, or their time ran out: no more are asked.
    words_over: bool,
    /// The checksums of [`HELD`]'s pictures at the last off-screen clock.
    held: [Option<u32>; 4],
}

fn set_cs3(c: clock::Cs3) {
    let _ = rp_hal_pxa27x::diag::set_cs3_vlio(c.0, c.1, c.2);
}

/// The crash path's put-back: Windows Mobile's clock and bus timing.
fn put_back() {
    if let Some((mut regs, _)) = rp_hal_x51v::devices::emergency_mbx() {
        let _ = clock::put_back(&mut regs, rt::delay_us, set_cs3);
    }
}

/// A picture's checksum, from its words.
fn hash_of(words: impl Iterator<Item = u32>) -> u32 {
    words.fold(0x811C_9DC5, |h, w| (h ^ w).wrapping_mul(0x0100_0193))
}

/// Windows CE's `rand` (the C library's: 214,013 and 2,531,011, bits 30-16).
struct Rand(u32);

impl Rand {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(214_013).wrapping_add(2_531_011);
        self.0 >> 16 & 0x7FFF
    }
}

/// The probe's corners: x, y, red, green, blue in its order, opaque.
fn corners(out: &mut [u32]) {
    let mut r = Rand(7);
    for c in out.chunks_exact_mut(2) {
        let x = r.next() % W;
        c[0] = x | r.next() % H << 16;
        let red = r.next() & 255;
        let green = r.next() & 255;
        c[1] = 0xFF00_0000 | red << 16 | green << 8 | r.next() & 255;
    }
}

/// 2,000 triangles under 3 pixels across, corners in 1/16 pixels: many of
/// them slivers, some with no area at all.
fn tiny(out: &mut [u32]) {
    let mut r = Rand(11);
    for t in out.chunks_exact_mut(6) {
        let (x, y) = (r.next() % ((W - 4) * 16), r.next() % ((H - 4) * 16));
        let colour = 0xFF80_8080 | r.next() << 8;
        for c in t.chunks_exact_mut(2) {
            c[0] = x + r.next() % 48 | (y + r.next() % 48) << 16;
            c[1] = colour;
        }
    }
}

/// 2,000 triangles, each inside 16 x 16 pixels, its corners in 1/16 pixels
/// and coloured as [`corners`]'s: a game's size of triangle. The same
/// sequence as `rp-wmprobe`'s "triangles" part.
fn small(out: &mut [u32]) {
    let mut r = Rand(13);
    for t in out.chunks_exact_mut(6) {
        let (x, y) = (r.next() % (W - 16), r.next() % (H - 16));
        for c in t.chunks_exact_mut(2) {
            let right = x * 16 + r.next() % 256;
            c[0] = right | (y * 16 + r.next() % 256) << 16;
            let red = r.next() & 255;
            let green = r.next() & 255;
            c[1] = 0xFF00_0000 | red << 16 | green << 8 | r.next() & 255;
        }
    }
}

/// The probe's 256 x 256 RGB565 texture, filtered.
fn texture(mem: &mut Vram, buf: &mut [u32]) -> Option<Texture> {
    let texels = bytes_as_pixels_mut(words_as_bytes_mut(&mut buf[..256 * 256 / 2]))?;
    for (i, t) in texels.iter_mut().enumerate() {
        let (x, y) = (i % 256, i / 256);
        *t = ((x >> 3) << 11 | ((x + y) >> 2 & 63) << 5 | y >> 3) as u16;
    }
    let mut tex = upload(&mut Pool::new(POOL), mem, 5, format::RGB565, texels)?;
    tex.linear = true;
    Some(tex)
}

/// The whole-screen textured quad: Dell's textured state block and a strip.
fn quad(tex: Texture) -> [u32; 9 + 4 * ta::TEX_VERTEX_WORDS] {
    let mut s = [0u32; 9 + 4 * ta::TEX_VERTEX_WORDS];
    let t = tex.words();
    s[..9].copy_from_slice(&[
        0x1000_0057,
        ta::TSP_DELL_TEXTURED,
        m3::ISP_ALWAYS,
        t[0],
        t[1],
        t[2],
        ta::clip(W, H),
        0,
        ta::STRIP,
    ]);
    let one = 1.0f32.to_bits();
    let f = |v: i32| fixed::f32_bits(v, 0);
    let uv = |v: i32| fixed::f32_bits(v, UV_ONE.trailing_zeros());
    for (k, v) in s[9..].chunks_exact_mut(ta::TEX_VERTEX_WORDS).enumerate() {
        let (right, down) = ((k & 1) as i32, (k >> 1) as i32);
        v.copy_from_slice(&[
            f(right * W as i32),
            f(down * H as i32),
            one,
            one,
            0xFFFF_FFFF,
            uv(right * UV_ONE),
            uv(down * UV_ONE),
        ]);
    }
    s
}

impl Bench {
    /// The scene's words into the TA; false once it is stuck.
    fn feed(&mut self, scene: Scene) -> ta::Fed {
        self.feed_into(scene, &TA)
    }

    /// [`Self::feed`] for `layout`.
    fn feed_into(&mut self, scene: Scene, layout: &ta::Layout) -> ta::Fed {
        let (off, v) = match self.tried {
            Some(i) => (TRIED[i].1, TRIED[i].2),
            None => (0, 0),
        };
        let tsp = if off == 0 { v } else { 0 };
        let mut feed = ta::Feed::start_word(
            &mut self.e.regs,
            &self.ready,
            layout,
            CLOCK,
            TA_LIMIT_US,
            off,
            // `0x85C` holds the grid too: only the bit named changes, off, or
            // on for Dell's bit 6, which ours leaves off.
            |ours| if off == 0x85C { ours ^ v } else { v },
        );
        let mut back = background_strip();
        if scene == Scene::Nearest {
            // Behind them all: its depth 0, written.
            back[1] = m3::depth_test(back[1], m3::depth::ALWAYS, true);
            for corner in back[6..].chunks_exact_mut(5) {
                corner[2] = 0;
            }
        }
        let mut ok = feed.put_words(&back) && feed.put(ta::Item::End);
        match scene {
            Scene::Textured => {
                let mut q = quad(self.tex);
                q[1] &= !tsp;
                ok = ok && feed.put_words(&q);
            }
            Scene::SmallTextured | Scene::SmallShaded => {
                let shaded = scene == Scene::SmallShaded;
                let mut state = quad(self.tex);
                if shaded {
                    state[1] |= m3::TSP_GOURAUD;
                    // (without it the texture covers the colours: the
                    // picture was the plain textured kind's)
                    state[5] = rp_mbx3d_render::TEX2_MODULATE_OPAQUE;
                }
                state[8] = ta::LIST;
                ok = ok && feed.put_words(&state[..9]);
                let one = 1.0f32.to_bits();
                let mut words = [0u32; 24 * 3 * ta::TEX_VERTEX_WORDS];
                for run in self.corners.chunks(24 * 3 * 2) {
                    let n = run.len() / 2 * ta::TEX_VERTEX_WORDS;
                    for (c, v) in run
                        .chunks_exact(2)
                        .zip(words.chunks_exact_mut(ta::TEX_VERTEX_WORDS))
                    {
                        let (x, y) = ((c[0] & 0xFFFF) as i32, (c[0] >> 16) as i32);
                        // The texture lies over the whole screen: a pixel of
                        // it for every two or so across.
                        let uv = |p: i32, of: u32| {
                            fixed::f32_bits(
                                p * (UV_ONE / (of as i32 * 16)),
                                UV_ONE.trailing_zeros(),
                            )
                        };
                        v.copy_from_slice(&[
                            fixed::f32_bits(x, 4),
                            fixed::f32_bits(y, 4),
                            one,
                            one,
                            if shaded { c[1] } else { 0xFFFF_FFFF },
                            uv(x, W),
                            uv(y, H),
                        ]);
                    }
                    ok = ok && feed.put_words(&words[..n]);
                }
            }
            Scene::Triangles | Scene::Tiny | Scene::Small | Scene::SmallFlat | Scene::Nearest => {
                let part = match scene {
                    Scene::Tiny | Scene::Small | Scene::SmallFlat => 4,
                    _ => 0,
                };
                let nearer = scene == Scene::Nearest;
                let mut state = (m3::TSP_DELL | m3::TSP_GOURAUD) & !tsp;
                if scene == Scene::SmallFlat {
                    state &= !m3::TSP_GOURAUD;
                }
                if nearer {
                    state = m3::depth_test(state, m3::depth::GEQUAL, true);
                }
                ok = ok
                    && feed.put_words(&[
                        0x1000_0053,
                        state,
                        m3::ISP_ALWAYS,
                        ta::clip(W, H),
                        0,
                        ta::LIST,
                    ]);
                let one = 1.0f32.to_bits();
                // 24 triangles at a time through a small buffer in the cache.
                let mut words = [0u32; 24 * 3 * 5];
                for (part24, run) in self.corners.chunks(24 * 3 * 2).enumerate() {
                    let n = run.len() / 2 * 5;
                    if nearer {
                        for (k, v) in words[..n].chunks_exact_mut(15).enumerate() {
                            // 1/4096 a triangle, from just above 0.
                            let z = fixed::f32_bits((part24 * 24 + k + 1) as i32, 12);
                            (v[2], v[7], v[12]) = (z, z, z);
                        }
                    }
                    for (c, v) in run.chunks_exact(2).zip(words.chunks_exact_mut(5)) {
                        v[0] = fixed::f32_bits((c[0] & 0xFFFF) as i32, part);
                        v[1] = fixed::f32_bits((c[0] >> 16) as i32, part);
                        if !nearer {
                            v[2] = one;
                        }
                        v[3] = one;
                        v[4] = c[1];
                    }
                    ok = ok && feed.put_words(&words[..n]);
                }
            }
        }
        let _ = ok && feed.put(ta::Item::End);
        feed.finish()
    }

    /// The 3D stage on what the TA wrote; its time, or `None` past the limit.
    fn render(&mut self) -> Option<u32> {
        self.render_into(&FROM_TA, FULL, &mut |_, _| {})
    }

    /// [`Self::render`] from `from` into `target`; `during` runs between the
    /// looks at the core with the time since the start.
    fn render_into(
        &mut self,
        from: &binner::Layout,
        target: Target,
        during: &mut dyn FnMut(&mut Vram, u32),
    ) -> Option<u32> {
        let regs = &mut self.e.regs;
        let en = regs.read32(MBX + reg::ENABLE);
        regs.write32(MBX + reg::CLEAR, m3::RENDER_DONE);
        regs.write32(MBX + reg::ENABLE, en | m3::RENDER_DONE);
        let t0 = rt::ticks();
        for (off, v) in binner::start_table(from, target) {
            regs.write32(MBX + off, v);
        }
        let mut us = None;
        while us_since(t0) < self.render_limit {
            rt::check_in();
            if regs.read32(MBX + reg::STATUS) & m3::RENDER_DONE != 0 {
                us = Some(us_since(t0));
                break;
            }
            during(&mut self.mem, us_since(t0));
        }
        regs.write32(MBX + reg::CLEAR, m3::RENDER_DONE);
        regs.write32(MBX + reg::ENABLE, en);
        us
    }

    /// The picture onto the screen as the blanking begins, finished: ahead
    /// of the panel's beam all the way down.
    fn show(&mut self) -> Option<u32> {
        let (w, n) = cmd::copy(
            cmd::Format::RGB565,
            (self.screen.offset, self.screen.stride),
            (TARGET as usize, 2 * W as usize),
            (0, 0),
            (0, 0, W as u16, H as u16),
            0,
        )?;
        let t0 = rt::ticks();
        while !flip_start(scan_line(&mut self.e.regs)) {
            if us_since(t0) > 50_000 {
                return None;
            }
        }
        let t0 = rt::ticks();
        self.e.submit(&w[..n]).ok()?;
        self.e.finish(self.mem.0, 100_000).ok()?;
        Some(us_since(t0))
    }

    /// One frame, begun, drawn and shown.
    fn frame(&mut self, scene: Scene) -> Option<Parts> {
        let parts = self.draw(scene)?;
        let Some(copy) = self.show() else {
            log!("WM3D {}: not shown", scene.name());
            return None;
        };
        Some(Parts { copy, ..parts })
    }

    /// One frame, begun and drawn off screen.
    fn draw(&mut self, scene: Scene) -> Option<Parts> {
        rt::check_in();
        let _ = ta::clear(self.mem.0, &TA);
        cpu::drain_write_buffer();
        let fed = self.feed(scene);
        if !fed.done {
            log!(
                "WM3D {}: the TA never said done (stuck {:x?})",
                scene.name(),
                fed.stuck
            );
            return None;
        }
        let Some(render) = self.render() else {
            log!("WM3D {}: no render in 30 s", scene.name());
            return None;
        };
        Some(Parts {
            feed: fed.feed_us,
            ta: fed.ta_us,
            render,
            copy: 0,
        })
    }

    /// The core reset and the TA's memory manager ready, after a clock step
    /// or a hang.
    fn recover(&mut self) -> bool {
        let r = self.ready.recover(
            &mut self.e.regs,
            self.mem.0,
            rt::delay_us,
            cpu::drain_write_buffer,
            CLOCK,
        );
        self.e.after_core_reset();
        r.is_ok()
    }

    /// The first frame after a set-up can hang (audit C81), so it isn't one
    /// that counts: up to three tries.
    fn warm(&mut self) -> bool {
        (0..3).any(|_| self.recover() && self.frame(Scene::Textured).is_some())
    }

    fn hash(&self) -> u32 {
        hash_of((0..TARGET_WORDS).map(|k| self.mem.load(TARGET as usize + 4 * k).unwrap_or(0)))
    }

    /// The probe's timing: a frame, then [`FRAMES`] back to back.
    fn time(&mut self, scene: Scene, at: &str) -> bool {
        let Some(warm) = self.frame(scene) else {
            return false;
        };
        let frames = if warm.render > SLOW_US {
            SLOW_FRAMES
        } else if DIRECT && matches!(scene, Scene::Triangles | Scene::Nearest) {
            COVERED_FRAMES
        } else {
            FRAMES
        };
        let first = self.hash();
        if let Some(k) = HELD.iter().position(|s| *s == scene) {
            self.held[k] = Some(first);
        }
        let mut last = Parts::default();
        let t0 = rt::ticks();
        for _ in 0..frames {
            match self.frame(scene) {
                Some(p) => last = p,
                None => return false,
            }
        }
        let total = us_since(t0);
        let same = self.hash() == first;
        log!(
            "WM3D {}: {} us a frame ({frames} frames drawn and shown in {total} us) at {at}; the last: fed {} us, TA done {}, rendered {}, copied {}; the picture {}",
            scene.name(),
            total / frames,
            last.feed,
            last.ta,
            last.render,
            last.copy,
            if same { "the same" } else { "DIFFERENT" }
        );
        same
    }

    /// Pixels of the picture that aren't black.
    fn lit(&self) -> u32 {
        (0..TARGET_WORDS).fold(0, |n, k| {
            let w = self.mem.load(TARGET as usize + 4 * k).unwrap_or(0);
            n + u32::from(w & 0xFFFF != 0) + u32::from(w >> 16 != 0)
        })
    }

    /// `scene` three times: the picture's checksum, the pixels lit, the
    /// shortest TA and render times. A hang is recovered from.
    fn word(&mut self, scene: Scene) -> Option<(u32, u32, u32, u32)> {
        let mut best = (u32::MAX, u32::MAX);
        let mut hash = None;
        for _ in 0..3 {
            let Some(p) = self.draw(scene) else {
                let _ = self.recover();
                return None;
            };
            best = (best.0.min(p.ta), best.1.min(p.render));
            let h = self.hash();
            if hash.is_some_and(|was| was != h) {
                log!("WORDS {}: not the same picture twice", scene.name());
            }
            hash = Some(h);
        }
        Some((hash?, self.lit(), best.0, best.1))
    }

    /// Every one of [`TRIED`] against Dell's words; how many were asked.
    fn words(&mut self, at: &str) -> u32 {
        if self.words_over {
            return 0;
        }
        let from = *self.words_from.get_or_insert_with(rt::ticks);
        self.render_limit = WORD_FIRST_US;
        if !self.warm() {
            log!("WORDS: no frame drawn at {at}");
            return 0;
        }
        let mut asked = 0;
        for scene in [Scene::Textured, Scene::Tiny, Scene::Small, Scene::Nearest] {
            self.tried = None;
            self.render_limit = WORD_FIRST_US;
            let Some(dell) = self.word(scene) else {
                log!(
                    "WORDS {}: STOPPED, our own words hung at {at}",
                    scene.name()
                );
                self.words_over = true;
                return asked;
            };
            log!(
                "WORDS {} ours: {:08x}, {} pixels lit, TA {} us, render {} us at {at}",
                scene.name(),
                dell.0,
                dell.1,
                dell.2,
                dell.3
            );
            self.render_limit = dell.3.saturating_mul(20).max(WORD_LEAST_US);
            for (i, t) in TRIED.iter().enumerate() {
                if us_since(from) > WORDS_LIMIT_US {
                    log!(
                        "WORDS: STOPPED at {} s, {asked} asked at {at}",
                        WORDS_LIMIT_US / 1_000_000
                    );
                    self.words_over = true;
                    return asked;
                }
                self.tried = Some(i);
                let got = self.word(scene);
                self.tried = None;
                // Dell's again, after a hang too: the chip as it was?
                let back = (0..2).any(|_| self.word(scene).is_some_and(|b| b.0 == dell.0));
                match got {
                    Some(g) => log!(
                        "WORDS {} {}: {}, {} pixels lit, TA {} us, render {} us; ours after {}",
                        scene.name(),
                        t.0,
                        if g.0 == dell.0 {
                            "the same picture"
                        } else {
                            "ANOTHER PICTURE"
                        },
                        g.1,
                        g.2,
                        g.3,
                        if back { "right" } else { "WRONG" }
                    ),
                    None => log!(
                        "WORDS {} {}: NO PICTURE; ours after {}",
                        scene.name(),
                        t.0,
                        if back { "right" } else { "WRONG" }
                    ),
                }
                asked += 1;
                if got.is_none() {
                    log!("WORDS: STOPPED at the first that hung, {asked} asked at {at}");
                    self.words_over = true;
                    return asked;
                }
            }
        }
        asked
    }

    /// The panel's refresh, over eight of them.
    fn refresh_us(&mut self) -> Option<u32> {
        let mut top = || {
            let t0 = rt::ticks();
            let mut was = 0;
            while us_since(t0) < 50_000 {
                let line = scan_line(&mut self.e.regs);
                if line < was {
                    return Some(rt::ticks());
                }
                was = line;
            }
            None
        };
        let t0 = top()?;
        for _ in 0..7 {
            top()?;
        }
        Some(top()?.wrapping_sub(t0) / 13 * 4 / 8)
    }

    /// The screen as the 3D core's target.
    fn on_screen(&self) -> Target {
        Target {
            picture: Picture {
                stride: self.screen.stride as u32,
                ..Picture::packed(
                    self.screen.offset as u32,
                    W as u16,
                    H as u16,
                    TargetFormat::Rgb565,
                )
            },
            x: 0,
            y: 0,
        }
    }

    /// One frame of `scene` straight into the screen, its TA memory (`next`:
    /// which of the two) zero already and the other's zeroed during the
    /// render. `last`: the last render's time, for the line to begin at.
    /// `watch`: each tile row's landing noted as the beam's distance.
    fn direct(
        &mut self,
        scene: Scene,
        next: bool,
        last: u32,
        refresh: u32,
        mut watch: Option<&mut [u32; 40]>,
    ) -> Option<Parts> {
        rt::check_in();
        let (mine, from, other) = if next {
            (TA_NEXT, FROM_TA_NEXT, TA)
        } else {
            (TA, FROM_TA, TA_NEXT)
        };
        cpu::drain_write_buffer();
        let fed = self.feed_into(scene, &mine);
        if !fed.done {
            log!(
                "WM3D direct: the TA never said done (stuck {:x?})",
                fed.stuck
            );
            return None;
        }
        let safe = safe_from(last, refresh);
        let t0 = rt::ticks();
        let begun = loop {
            let line = scan_line(&mut self.e.regs);
            if line >= safe && line < LINES {
                break line;
            }
            if us_since(t0) > 50_000 {
                log!("WM3D direct: the beam never came to line {safe}");
                return None;
            }
        };
        let target = self.on_screen();
        let (at, stride) = (self.screen.offset, self.screen.stride);
        let (mut cleared, quiet) = (false, self.quiet);
        let render = self.render_into(&from, target, &mut |mem, us| {
            if let Some(rows) = watch.as_deref_mut() {
                // A row has landed once its last line's middle isn't the
                // colour the screen was filled with.
                for (r, seen) in rows.iter_mut().enumerate() {
                    if *seen == 0
                        && mem.load(at + (16 * r + 15) * stride + W as usize) != Some(FILLED)
                    {
                        *seen = begun + us * LINES / refresh;
                    }
                }
            } else if !cleared && !quiet {
                let _ = ta::clear(mem.0, &other);
                cleared = true;
            }
        })?;
        if !cleared {
            let _ = ta::clear(self.mem.0, &other);
        }
        Some(Parts {
            feed: fed.feed_us,
            ta: fed.ta_us,
            render,
            copy: begun,
        })
    }

    /// `scene` straight into the screen, back to back, held to its picture
    /// drawn off screen; then, for the textured one, [`WATCHED`] more with
    /// every row's landing watched.
    fn straight(&mut self, scene: Scene, at: &str) -> bool {
        let right = HELD
            .iter()
            .position(|s| *s == scene)
            .and_then(|k| self.held[k]);
        let (Some(refresh), Some(right)) = (self.refresh_us(), right) else {
            log!("WM3D {}: no refresh or no picture to hold to", scene.name());
            return false;
        };
        let mut next = false;
        let _ = ta::clear(self.mem.0, &TA);
        let _ = ta::clear(self.mem.0, &TA_NEXT);
        // Its render's time isn't known yet: begun in the blanking, where
        // any render quicker than the beam or slower is as safe as can be.
        let Some(mut last) = self.direct(scene, next, 0, refresh, None) else {
            return false;
        };
        next = !next;
        let frames = match scene {
            _ if last.render > SLOW_US => SLOW_FRAMES,
            Scene::Triangles | Scene::Nearest => COVERED_FRAMES,
            _ => FRAMES,
        };
        let (mut slowest, mut begun) = (0, (u32::MAX, 0));
        let t0 = rt::ticks();
        for _ in 0..frames {
            let t = rt::ticks();
            let Some(p) = self.direct(scene, next, last.render, refresh, None) else {
                return false;
            };
            slowest = slowest.max(us_since(t));
            begun = (begun.0.min(p.copy), begun.1.max(p.copy));
            (last, next) = (p, !next);
        }
        let total = us_since(t0);
        let shown = self.screen_hash();
        log!(
            "WM3D {}, straight into the screen: {} us a frame ({frames} frames drawn in {total} us, the slowest {slowest}) at {at}; the last: fed {} us, TA done {}, rendered {}; begun at lines {} to {}, a refresh {refresh} us; the picture {}",
            scene.name(),
            total / frames,
            last.feed,
            last.ta,
            last.render,
            begun.0,
            begun.1,
            if shown == right { "right" } else { "WRONG" }
        );
        if scene != Scene::Textured {
            return shown == right;
        }
        let (mut clean, mut rows_whole, mut in_order) = (0, 0, 0);
        for _ in 0..WATCHED {
            if !self.fill() {
                log!("WM3D direct: the screen not filled");
                return false;
            }
            let mut rows = [0u32; 40];
            let Some(p) = self.direct(scene, next, last.render, refresh, Some(&mut rows)) else {
                return false;
            };
            // One that landed in the last look before the render's end.
            for r in rows.iter_mut().filter(|r| **r == 0) {
                *r = p.copy + p.render * LINES / refresh;
            }
            let n = (0..40).filter(|&r| whole(r, rows[r as usize])).count();
            rows_whole += n;
            clean += u32::from(n == 40);
            in_order += u32::from(rows.is_sorted());
            (last, next) = (p, !next);
        }
        log!(
            "WM3D textured, straight into the screen, watched: {clean} of {WATCHED} frames shown whole, {rows_whole} of {} rows, {in_order} landed top down, at {at}",
            40 * WATCHED
        );
        shown == right
    }

    /// The screen in [`FILLED`], finished.
    fn fill(&mut self) -> bool {
        let words = self.screen.stride / 4 * H as usize;
        (0..words)
            .all(|k| store32_volatile(self.mem.0, self.screen.offset + 4 * k, FILLED).is_some())
    }

    /// The screen's picture as [`Self::hash`] sums the target's.
    fn screen_hash(&self) -> u32 {
        let mut h = 0x811C_9DC5u32;
        for y in 0..H as usize {
            for x in 0..W as usize / 2 {
                let at = self.screen.offset + y * self.screen.stride + 4 * x;
                h = (h ^ self.mem.load(at).unwrap_or(0)).wrapping_mul(0x0100_0193);
            }
        }
        h
    }

    fn both(&mut self, at: &str, words: bool) -> u32 {
        if words {
            tiny(self.corners);
            return self.words(at);
        }
        if !self.warm() {
            log!("WM3D: no frame drawn at {at}");
            return 0;
        }
        if DIRECT {
            small(self.corners);
            let mut right = u32::from(self.time(Scene::Textured, at))
                + u32::from(self.straight(Scene::Textured, at))
                + u32::from(self.time(Scene::Small, at));
            corners(self.corners);
            right += u32::from(self.time(Scene::Triangles, at));
            let same = self.time(Scene::Nearest, at) && self.held[2] == self.held[3];
            log!(
                "WM3D triangles: the picture with the covered ones dropped is {} at {at}",
                if same { "the same" } else { "ANOTHER" }
            );
            return right + u32::from(same);
        }
        u32::from(self.time(Scene::Textured, at)) + u32::from(self.time(Scene::Triangles, at))
    }
}

impl Bench {
    /// The scenes at Windows Mobile's clock, then at the OS's.
    fn clocks(&mut self, words: bool) -> u32 {
        corners(self.corners);
        let right = self.both("Windows Mobile's clock", words);
        if clock::step(&mut self.e.regs, clock::Rung::TOP, rt::delay_us, set_cs3).is_none() {
            log!("WM3D: the clock step failed");
            return right;
        }
        set_cs3(clock::CS3_OURS);
        right + self.both("the OS's clock", words)
    }

    /// [`HELD`]'s scenes at the clock games run at, into the screen.
    fn games(&mut self) -> u32 {
        self.in_safe_region(|b| b.games_at("Half-Life's clock, 125.67 / 1"))
    }

    /// `f` with the screen in the safe region.
    fn in_safe_region<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        // The X51v's screen is at 0x0 already; the emulator's loader leaves
        // its own past the safe region, so there it moves for this part.
        let (home, scadr) = (self.screen.offset, self.e.regs.read32(GSCADR));
        let end = home + self.screen.stride * H as usize;
        if end > SAFE_END as usize {
            log!(
                "WM3D: the screen ends at {end:#x}, past the safe region: moved to 0x0 for this part"
            );
            self.mem.0.copy_within(home..end, 0);
            self.screen.offset = 0;
            self.e.regs.write32(GSCADR, scadr & !0x7F_FFFF); // its place, in 16s
        }
        let right = f(self);
        if self.screen.offset != home {
            self.screen.offset = home;
            self.e.regs.write32(GSCADR, scadr);
        }
        right
    }

    /// The 2700G to `rung`, a frame drawn there; false (and said) if not.
    fn step_to(&mut self, rung: clock::Rung, at: &str) -> bool {
        // From Windows Mobile's clock, as every Half-Life run since
        // 2026-11-16 steps (local/half-life/run51-load.txt), never straight
        // from the OS's; the line on the card before it.
        log!("WM3D: next, the step from Windows Mobile's 99.67 / 2 to {at}");
        rp_hal_x51v::cardsink::flush();
        if clock::put_back(&mut self.e.regs, rt::delay_us, set_cs3).is_none()
            || clock::step(&mut self.e.regs, rung, rt::delay_us, set_cs3).is_none()
        {
            log!("WM3D: the step to {at} failed");
            return false;
        }
        if rung == clock::Rung::TOP {
            set_cs3(clock::CS3_OURS);
        }
        // The first frame after a set-up can hang (audit C81).
        let warm = (0..3).any(|_| {
            let up = self.recover();
            let _ = ta::clear(self.mem.0, &TA);
            let refresh = self.refresh_us();
            up && refresh.is_some_and(|r| self.direct(Scene::Textured, false, 0, r, None).is_some())
        });
        if !warm {
            log!("WM3D: no frame drawn at {at}");
        }
        warm
    }

    /// [`Self::games`], the screen in the safe region.
    fn games_at(&mut self, at: &str) -> u32 {
        if !self.step_to(GAME, at) {
            return 0;
        }
        small(self.corners);
        let mut right = u32::from(self.straight(Scene::Textured, at))
            + u32::from(self.straight(Scene::Small, at));
        corners(self.corners);
        for scene in [Scene::Triangles, Scene::Nearest] {
            right += u32::from(self.straight(scene, at));
        }
        right
    }
}

/// Both scenes at both clocks; everything put back; the loader.
pub(super) fn run(g: Rig, clk0: u32) -> ! {
    let Rig {
        regs,
        mut mem,
        screen,
        staging,
        reference,
        ready,
        ..
    } = g;
    rp_image::on_crash(put_back);
    let tex = texture(&mut mem, staging);
    let list = &mut staging[..TRIANGLES * 3 * 2];
    let mut e = Engine::new(regs, FENCE.at as usize, rt::ticks, 3_250);
    let (mut right, mut asked) = (0, 0);
    let mut spots = (0, 0, false);
    match (tex, ready) {
        (Some(tex), Some(ready)) if screen.format == PixelFormat::Rgb565 => {
            let mut b = Bench {
                e,
                mem,
                ready,
                screen,
                tex,
                corners: list,
                tried: None,
                quiet: false,
                render_limit: RENDER_LIMIT_US,
                words_from: None,
                words_over: false,
                held: [None; 4],
            };
            if SPOT {
                b.render_limit = SPOT_LIMIT_US;
                spots = b.in_safe_region(|b| b.spots(reference));
            } else if DIRECT || !WORDS {
                right = b.clocks(false);
            }
            if DIRECT {
                right += b.games();
                log!(
                    "WM3D: straight into the screen, small and covered triangles, {right} of 14 right"
                );
            }
            // The words nobody explains last: what hangs there costs
            // nothing measured before it.
            if WORDS {
                let _ = clock::put_back(&mut b.e.regs, rt::delay_us, set_cs3);
                asked = b.clocks(true);
                log!(
                    "WORDS: {asked} of {} of Dell's words asked",
                    8 * TRIED.len()
                );
            }
            e = b.e;
        }
        _ => log!("WM3D: no texture, no TA or not a 16-bit screen"),
    }
    let _ = clock::put_back(&mut e.regs, rt::delay_us, set_cs3);
    reset_core(&mut e.regs, rt::delay_us);
    clock::restore(&mut e.regs, clk0);
    if SPOT {
        let (asked, right, seen) = spots;
        log!(
            "SPOT: {asked} of {} settings asked, {right} right in every frame",
            spot::ASKED
        );
        let all = asked == spot::ASKED && seen;
        log!(
            "{MARKER}: DONE - {}",
            if all { "ANSWERED" } else { "NOT ANSWERED" }
        );
    } else if WORDS || DIRECT {
        let all = (!DIRECT || right == 14) && (!WORDS || asked as usize == 8 * TRIED.len());
        log!("{MARKER}: DONE - {}", if all { "PASS" } else { "FAIL" });
    } else {
        log!(
            "{MARKER}: DONE - Windows Mobile's 3D scenes, {right} of 4 timed with the same picture"
        );
    }
    rp_image::finish()
}
