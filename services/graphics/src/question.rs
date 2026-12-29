//! "Half-Life has stopped answering" (R482, the pick C of 2026-12-26,
//! `docs/design/mockups/r482/`): the frozen picture blurred and darkened,
//! the game's name large, Wait and Close game one under the other. Drawn
//! while a game holds the machine and the shell's memory is frozen, so with
//! registers, the 2700G's own memory and a kilobyte of stack.
//!
//! **Rule 0.** Windows Mobile puts up a gray box and Android a white one
//! over whatever froze; a phone's blur is several full-screen passes of its
//! GPU, which here is the game's and may be what hung. Ours needs no engine
//! and no memory from anyone: the picture is averaged once into 60 x 80
//! cells, softened there (4,800 numbers, not 307,200) and drawn back large
//! by straight lines between them, which is the blur. It goes into the
//! 2700G memory no game's layout uses, and the display is pointed at it: the
//! game's own picture is never touched, so Wait is one register back and a
//! game that wakes finds its screen as it left it.
//!
//! The game is played sideways: the picture is 640 x 480 as the player holds
//! it ([`turned`]).

use rp_drv_mbx_display::layers::{Layer, Snapshot};
use rp_drv_mbx_display::{
    PixelFormat, Plane, X51V_VGA, flip_start, graphics_set, reg as dreg, scan_line,
};
use rp_hal_api::RegisterBus;

pub mod words;

/// A word's mask as the picture has it: its box and its runs, each byte
/// `(pixels less one) << 4 | strength of 15`.
#[derive(Debug)]
pub struct Word {
    x: u16,
    y: u16,
    w: u16,
    /// Its rows (the runs end with the last).
    #[allow(dead_code, reason = "the tests hold the runs to it")]
    h: u16,
    runs: &'static [u8],
}

/// The 2700G's memory a word at a time.
pub trait Memory {
    /// The word at `at`.
    fn word(&self, at: usize) -> u32;
    /// Word `v` at `at`.
    fn put(&mut self, at: usize, v: u32);
}

/// Where it is drawn: past the end of every game's texture memory (the
/// runner's layout ends at 15 MiB; the shell's own things there are made
/// again after a game).
pub const AT: usize = 0x00F0_0000;
const W: usize = 480;
const H: usize = 640;
/// The averaged picture, a word a cell, after the screen.
const CELLS: usize = AT + W * H * 2;
const CELL: usize = 8;
const CW: usize = W / CELL;
const CH: usize = H / CELL;
/// The two keys as they look with Wait lit and with Close game lit, drawn
/// before the question shows: moving the light is one copy of 67 KB, and
/// nothing is seen half drawn.
const KEYS: usize = CELLS + CW * CH * 4;
/// Where they are on the upright screen: left, top, right, bottom.
const KEYS_AT: [usize; 4] = [272, 170, 384, 470];
const KEYS_BYTES: usize = 2 * (KEYS_AT[2] - KEYS_AT[0]) * (KEYS_AT[3] - KEYS_AT[1]);
const _: () = assert!(KEYS + 2 * KEYS_BYTES <= rp_vram_map::FENCE.at as usize);

/// The keys, as the player sees them: left, top, right, bottom.
const WAIT: [i32; 4] = [170, 272, 470, 322];
const CLOSE: [i32; 4] = [170, 334, 470, 384];

/// The upright screen's point for the player's (`x`, `y`).
const fn turned(x: i32, y: i32) -> (i32, i32) {
    (y, H as i32 - 1 - x)
}

/// The question up.
#[derive(Debug)]
pub struct Question {
    kept: Snapshot,
    /// Wait is lit (else Close game).
    wait: bool,
}

impl Question {
    /// Draws it over what the display shows and shows it. `safe`: the last
    /// save is known to be whole. A picture that won't hold still (the 3D
    /// core or the game still drawing it, [`TRIES`] looks long) or can't be
    /// read gives way to a plain dark ground: this never waits for the game
    /// or its engine. `None`, nothing changed, only when the game's own
    /// picture lies where this goes.
    pub fn ask<R: RegisterBus, M: Memory>(
        regs: &mut R,
        mem: &mut M,
        name: &str,
        safe: bool,
    ) -> Option<Self> {
        let shown = Plane::decode(
            regs.read32(dreg::GSCTRL),
            regs.read32(dreg::GSCADR),
            regs.read32(dreg::GSADR),
            rp_vram_map::SIZE as usize,
        );
        if shown.is_some_and(|p| p.offset + p.stride * usize::from(p.height) > AT) {
            return None;
        }
        let still = shown
            .filter(|p| p.format == PixelFormat::Rgb565)
            .is_some_and(|p| {
                average(mem, &p);
                (1..TRIES).any(|_| !average(mem, &p))
            });
        if still {
            soften(mem);
        } else {
            for k in 0..CW * CH {
                mem.put(CELLS + 4 * k, PLAIN);
            }
        }
        ground(mem, [0, 0, W as i32, H as i32]);
        let name = words::NAMES.iter().find(|(n, _)| *n == name);
        if let Some((_, w)) = name {
            word(mem, w, [255, 255, 255]);
        }
        word(mem, &words::STOPPED, [220, 226, 232]);
        if safe {
            word(mem, &words::SAFE, [180, 190, 200]);
        }
        let q = Self {
            kept: Snapshot::take(regs),
            wait: true,
        };
        for wait in [false, true] {
            draw_keys(mem, wait);
            copy_keys(mem, wait, true);
        }
        between(regs);
        let mut plane = Plane::fullscreen(&X51V_VGA, PixelFormat::Rgb565);
        plane.offset = AT;
        graphics_set(regs, &plane, Layer::SOLO, false);
        Some(q)
    }

    /// The other key lit: Wait, or Close game.
    pub fn light<M: Memory>(&mut self, mem: &mut M, wait: bool) {
        if self.wait != wait {
            self.wait = wait;
            copy_keys(mem, wait, false);
        }
    }

    /// Whether Wait is the key lit.
    #[must_use]
    pub const fn waits(&self) -> bool {
        self.wait
    }

    /// The game's own picture again.
    pub fn put_away<R: RegisterBus>(&self, regs: &mut R) {
        between(regs);
        self.kept.restore(regs);
    }
}

fn draw_keys<M: Memory>(mem: &mut M, wait: bool) {
    key(mem, WAIT, wait);
    word(mem, &words::WAIT, [255, 255, 255]);
    key(mem, CLOSE, !wait);
    word(mem, &words::CLOSE, [255, 255, 255]);
}

/// The keys with Wait lit or not: kept from the screen, or put on it.
fn copy_keys<M: Memory>(mem: &mut M, wait: bool, keep: bool) {
    let mut kept = KEYS + usize::from(wait) * KEYS_BYTES;
    for y in KEYS_AT[1]..KEYS_AT[3] {
        for x in (KEYS_AT[0]..KEYS_AT[2]).step_by(2) {
            let at = AT + 2 * (y * W + x);
            let (from, to) = if keep { (at, kept) } else { (kept, at) };
            let v = mem.word(from);
            mem.put(to, v);
            kept += 4;
        }
    }
}

/// The key under the upright screen's (`x`, `y`): `true` for Wait.
#[must_use]
pub fn key_at(x: u16, y: u16) -> Option<bool> {
    let (lx, ly) = (H as i32 - 1 - i32::from(y), i32::from(x));
    let on = |k: [i32; 4]| lx >= k[0] && lx < k[2] && ly >= k[1] && ly < k[3];
    if on(WAIT) {
        Some(true)
    } else {
        on(CLOSE).then_some(false)
    }
}

/// Waits for the blanking (a frame at most, and no longer if the display
/// stands still).
fn between<R: RegisterBus>(regs: &mut R) {
    for _ in 0..200_000 {
        if flip_start(scan_line(regs)) {
            return;
        }
    }
}

fn half<M: Memory>(mem: &M, at: usize) -> u32 {
    mem.word(at & !3) >> (8 * (at & 2)) & 0xFFFF
}

/// Looks at the picture until two agree. The core's own status can't say
/// whether it draws: its one bit for a render's end is cleared by the game
/// that saw it, so an idle core and a stuck one read alike. The picture
/// can: what still changes is still being drawn, by whichever engine.
const TRIES: usize = 6;
/// The plain ground's cells: a dark gray, before its half.
const PLAIN: u32 = 130 << 20 | 140 << 10 | 150;

/// The picture shown into the cells, ten bits a color: whether any differs
/// from what was there.
fn average<M: Memory>(mem: &mut M, p: &Plane) -> bool {
    let mut changed = false;
    let (pw, ph) = (usize::from(p.width), usize::from(p.height));
    for cy in 0..CH {
        for cx in 0..CW {
            let (mut r, mut g, mut b) = (0, 0, 0);
            // (two pixels a read: the chip's memory is slow to read)
            let (mut last, mut two) = (usize::MAX, 0);
            for y in cy * CELL..(cy + 1) * CELL {
                let row = p.offset + y * ph / H * p.stride;
                for x in cx * CELL..(cx + 1) * CELL {
                    let at = row + x * pw / W * 2;
                    if at & !3 != last {
                        last = at & !3;
                        two = mem.word(last);
                    }
                    let v = two >> (8 * (at & 2)) & 0xFFFF;
                    r += v >> 11;
                    g += v >> 5 & 63;
                    b += v & 31;
                }
            }
            // (sums of 64: 31 x 64 and 63 x 64 are 1023)
            let ten = |s: u32, top: u32| (s * 1023 + top * 32) / (top * 64);
            let v = ten(r, 31) << 20 | ten(g, 63) << 10 | ten(b, 31);
            let at = CELLS + 4 * (cy * CW + cx);
            changed |= mem.word(at) != v;
            mem.put(at, v);
        }
    }
    changed
}

/// The cells softened by 1 2 1, twice each way: with the averaging before
/// and the lines after, the picture's blur (9 pixels).
fn soften<M: Memory>(mem: &mut M) {
    let mut line = [0u32; CH];
    let mut pass = |n: usize, from: usize, step: usize| {
        for (k, l) in line[..n].iter_mut().enumerate() {
            *l = mem.word(CELLS + 4 * (from + k * step));
        }
        for _ in 0..2 {
            let mut left = line[0];
            for k in 0..n {
                let (here, right) = (line[k], line[(k + 1).min(n - 1)]);
                let part = |m: u32, half: u32| {
                    (((left & m) + 2 * (here & m) + (right & m) + half) >> 2) & m
                };
                line[k] = part(0x3FF0_03FF, 0x0020_0002) | part(0x000F_FC00, 0x800);
                left = here;
            }
        }
        for (k, l) in line[..n].iter().enumerate() {
            mem.put(CELLS + 4 * (from + k * step), *l);
        }
    };
    for y in 0..CH {
        pass(CW, y * CW, 1);
    }
    for x in 0..CW {
        pass(CH, x, CW);
    }
}

/// A 4 x 4 ordered dither: dark and smooth, the ground bands without it.
const DITHER: [[u32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Where pixel `p` lies between the centers of `n` cells: the first one and
/// sixteenths of the next.
fn between_cells(p: usize, n: usize) -> (usize, usize, u32) {
    let t = (2 * p + 1).saturating_sub(CELL);
    let c = (t / (2 * CELL)).min(n - 1);
    (c, (c + 1).min(n - 1), (t % (2 * CELL)) as u32)
}

/// The cells drawn large at half their light, in `r` of the upright screen
/// (left, top, right, bottom; its sides even).
fn ground<M: Memory>(mem: &mut M, r: [i32; 4]) {
    let [x0, y0, x1, y1] = r.map(|v| v.max(0) as usize);
    let mut row = [[0u32; 3]; CW];
    for y in y0..y1.min(H) {
        let (a, b, f) = between_cells(y, CH);
        for (cx, c) in row.iter_mut().enumerate() {
            let (p, q) = (
                mem.word(CELLS + 4 * (a * CW + cx)),
                mem.word(CELLS + 4 * (b * CW + cx)),
            );
            *c = [20, 10, 0].map(|s| (p >> s & 1023) * (16 - f) + (q >> s & 1023) * f);
        }
        for x in (x0..x1.min(W)).step_by(2) {
            let px = |x: usize| {
                let (a, b, f) = between_cells(x, CW);
                let d = 2 * DITHER[y % 4][x % 4] + 1;
                // (1023 x 256 is white, halved; a thirty-second a step)
                let one = |k: usize, top: u32| {
                    let v = row[a][k] * (16 - f) + row[b][k] * f;
                    ((v / 16) * top + d * 1023) / (1023 * 32)
                };
                one(0, 31) << 11 | one(1, 63) << 5 | one(2, 31)
            };
            mem.put(AT + 2 * (y * W + x), px(x) | px(x + 1) << 16);
        }
    }
}

/// `color` over the player's pixel (`x`, `y`), `a` of 255.
fn over<M: Memory>(mem: &mut M, x: i32, y: i32, color: [u32; 3], a: u32) {
    let (px, py) = turned(x, y);
    if a == 0 || !(0..W as i32).contains(&px) || !(0..H as i32).contains(&py) {
        return;
    }
    let at = AT + 2 * (py as usize * W + px as usize);
    let v = half(mem, at);
    let mix = |was: u32, top: u32, c: u32| {
        (was * 255 * (255 - a) + c * top * a + 255 * 127) / (255 * 255)
    };
    let v = mix(v >> 11, 31, color[0]) << 11
        | mix(v >> 5 & 63, 63, color[1]) << 5
        | mix(v & 31, 31, color[2]);
    let (word, s) = (at & !3, 8 * (at & 2));
    let was = mem.word(word) & !(0xFFFF << s);
    mem.put(word, was | v << s);
}

fn word<M: Memory>(mem: &mut M, w: &Word, color: [u32; 3]) {
    let mut at = 0;
    for run in w.runs {
        for _ in 0..=run >> 4 {
            let (x, y) = (at % i32::from(w.w), at / i32::from(w.w));
            let a = u32::from(run & 15) * 17;
            over(mem, i32::from(w.x) + x, i32::from(w.y) + y, color, a);
            at += 1;
        }
    }
}

/// The glass of a key, top to bottom: down to its middle, then from it.
const LIT: [[i32; 3]; 4] = [
    [120, 170, 225],
    [38, 98, 176],
    [16, 66, 146],
    [52, 120, 200],
];
const UNLIT: [[i32; 3]; 4] = [[74, 80, 88], [22, 26, 31], [8, 10, 13], [30, 34, 40]];
/// Its corners' radius, and sixteenths of a pixel.
const RADIUS: i32 = 8;

/// The key in `k`, its ground drawn first.
fn key<M: Memory>(mem: &mut M, k: [i32; 4], lit: bool) {
    let [x0, y0, x1, y1] = k;
    let ((l, b), (r, t)) = (turned(x0, y0), turned(x1 - 1, y1 - 1));
    ground(mem, [l, t, r + 1, b + 1]);
    let tops = if lit { LIT } else { UNLIT };
    let (w, h) = (x1 - x0, y1 - y0);
    for y in 0..h {
        // twice the way down, of h - 1
        let (from, to, d) = if 2 * y < h - 1 {
            (tops[0], tops[1], 2 * y)
        } else {
            (tops[2], tops[3], 2 * y - (h - 1))
        };
        let body: [u32; 3] =
            core::array::from_fn(|c| (from[c] + (to[c] - from[c]) * d / (h - 1)) as u32);
        for x in 0..w {
            let deep = inside(x, y, w, h);
            // the picture's glass (93%) and its rim, 3/4 to 2 pixels in (80%)
            over(mem, x0 + x, y0 + y, body, (deep.min(16) * 237 / 16) as u32);
            let rim = (deep.min(32) - (deep - 16).max(12)).max(0);
            over(
                mem,
                x0 + x,
                y0 + y,
                [196, 206, 214],
                (rim * 204 / 16) as u32,
            );
        }
    }
}

/// How far the far side of pixel (`x`, `y`) lies inside a rounded box `w` x
/// `h`, sixteenths of a pixel (16: the whole pixel is in).
fn inside(x: i32, y: i32, w: i32, h: i32) -> i32 {
    let (dx, dy) = (x.min(w - 1 - x), y.min(h - 1 - y));
    if dx >= RADIUS || dy >= RADIUS {
        return 16 * (dx.min(dy) + 1);
    }
    let away = |d: i32| (16 * (RADIUS - d) - 8) as u32;
    let (ax, ay) = (away(dx), away(dy));
    (16 * RADIUS + 8 - (ax * ax + ay * ay).isqrt() as i32).max(0)
}

#[cfg(test)]
mod tests;
