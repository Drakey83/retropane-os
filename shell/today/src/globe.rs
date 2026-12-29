//! The globe of the startup and shutdown screens (R860, the picks of
//! 2026-12-25: B, and A), and the polished floor it rests on: made by the
//! CPU, a sprite a refresh, put on the screen by the graphics service
//! (`rp_graphics::glide`).
//!
//! **Rule 0.** The usual way is a film or a run of frames (Windows' boot
//! animation is ~100 pictures; Android's a zip of them), megabytes and one
//! size only. Ours is one 160-pixel picture, 7 KB packed, and arithmetic:
//! the floor is two soft lights worked out from their formula, the globe is
//! drawn afresh at each step's own size and place to 1/256 of a pixel, and
//! the night side is worked out from the day's. A new logo is a new picture
//! (`tools/shell-assets/start_art.py`), nothing else.
//!
//! The figures are the moving mock-ups' own
//! (`docs/design/mockups/r860/`, `tools/mockups/start_screens.py`).

use crate::{H, W};

/// The globe's side at rest on the floor, pixels.
pub const SIDE: u16 = 160;
/// Its centre there.
pub const REST: (u16, u16) = (240, 305);
/// The Start button's globe: its centre and side (`Shell`'s mark).
pub const IN_START: (u16, u16, u16) = (22, 18, 24);
/// The floor's edge: what is above it is mirrored below.
const EDGE: u16 = 385;
/// The mirrored globe's place.
pub const MIRROR: (u16, u16) = (REST.0 - SIDE / 2, EDGE);
/// The mirror's strength, of 256 (0.16).
const MIRRORED: u32 = 41;

/// The globe, packed by the build: its R, G, B and A planes.
static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/globe.rppl"));
/// The packed picture's width: half the globe's when its halves mirror.
const PACKED_W: usize = PLANES_LEN / 4 / SIDE as usize;
/// The packed picture's bytes, unpacked.
const PLANES_LEN: usize = include_bytes!("start-globe.planes").len();

/// Pixels a row of a sprite takes in its room (the engine's strides are
/// whole 16-byte steps).
pub const SPRITE_W: usize = SIDE as usize;
const S: usize = SIDE as usize;
/// The globe at 160, 80 and 40 pixels, its colours times its cover.
const LEVELS: usize = S * S + S * S / 4 + S * S / 16;
/// Words [`Globe::make`] wants: the levels, a sprite, the floor's lights.
pub const ROOM: usize = LEVELS + S * S + LIGHTS;
const LIGHTS: usize = 256 + 2 * 256 + H;

/// `t` of `len` along the mock-ups' `t^2 (3 - 2t)`, 0 to 65,536.
#[must_use]
pub fn smooth(t: i32, len: u32) -> u32 {
    let t = u64::from(t.max(0) as u32);
    if t >= u64::from(len) {
        return 1 << 16;
    }
    let s = (t << 16) / u64::from(len);
    ((((s * s) >> 16) * (3 * 65_536 - 2 * s)) >> 16) as u32
}

/// `a` to `b`, `q` of 65,536 of the way, in 1/256.
fn between(a: u16, b: u16, q: u32) -> i32 {
    let (a, b) = (i64::from(a) << 8, i64::from(b) << 8);
    (a + (((b - a) * i64::from(q)) >> 16)) as i32
}

/// Where the globe is `q` of 65,536 of the way from the floor to Start: its
/// centre and its side, in 1/256 pixel.
#[must_use]
pub fn place(q: u32) -> (i32, i32, i32) {
    (
        between(REST.0, IN_START.0, q),
        between(REST.1, IN_START.1, q),
        between(SIDE, IN_START.2, q),
    )
}

/// The ordered dither under one step of the panel's 16 bits: 0 to 7.
const fn grain(x: usize, y: usize) -> u32 {
    const B: [u8; 16] = [0, 4, 1, 5, 6, 2, 7, 3, 1, 5, 0, 4, 7, 3, 6, 2];
    B[(y & 3) * 4 + (x & 3)] as u32
}

/// `exp(-(d / s)^2)` for `d` from 0, in 1/65,536ths: each from the one
/// before by two products, so no `exp` and no table in the image. `(a, b)`:
/// `exp(-1 / s^2)` and its square, in 2^-30.
fn bell(out: impl Iterator<Item = usize>, (a, b): (u32, u32), mut put: impl FnMut(usize, u32)) {
    let (mut g, mut r) = (1u64 << 30, u64::from(a));
    for i in out {
        put(i, (g >> 14) as u32);
        g = (g * r + (1 << 29)) >> 30;
        r = (r * u64::from(b) + (1 << 29)) >> 30;
    }
}

/// `exp(-1 / s^2)` and `exp(-2 / s^2)` in 2^-30, for the lights' widths:
/// across the floor (210) and the wall behind (260), down the floor (120)
/// and up the wall (170).
const BELLS: [(u32, u32); 4] = [
    (1_073_717_476, 1_073_693_129),
    (1_073_725_940, 1_073_710_057),
    (1_073_667_261, 1_073_592_704),
    (1_073_704_671, 1_073_667_519),
];

/// The day's colour `c` as the globe's night side: `dusk` of 256.
fn darken(c: [u32; 3], dusk: u32) -> [u32; 3] {
    if dusk == 0 {
        return c;
    }
    // (its grey, a tenth of it, a little blue, never quite black)
    let sum = c[0] + c[1] + c[2];
    let night = [2_185, 2_621, 3_277].map(|k| ((sum * k) >> 16) + 5);
    core::array::from_fn(|i| (c[i] * (256 - dusk) + night[i] * dusk) >> 8)
}

/// The globe's pictures and the floor's lights, in its caller's words.
pub struct Globe<'a> {
    levels: &'a mut [u32],
    /// The last sprite made, [`SPRITE_W`] words a row.
    sprite: &'a mut [u32],
    /// The floor's colour for each brightness: 10 bits a channel, two of
    /// them under the panel's own 8; the floor's, then the wall's.
    shades: &'a mut [u32],
    /// The lights across (both, 16 bits each), from the middle out.
    across: &'a mut [u32],
    /// The light on each row.
    down: &'a mut [u32],
}

/// A sprite made: its place on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    /// Left, top.
    pub at: (u16, u16),
    /// Columns and rows.
    pub size: (u16, u16),
}

impl<'a> Globe<'a> {
    /// The globe unpacked and the floor's lights worked out in `words`
    /// ([`ROOM`]); `None`: too few, or the picture damaged.
    pub fn make(words: &'a mut [u32]) -> Option<Self> {
        let mut g = Self::split(words)?;
        let Self {
            levels,
            sprite,
            shades,
            across,
            down,
        } = &mut g;
        {
            // unpacked where a sprite goes later
            let planes = &mut rp_hal_mem::words_as_bytes_mut(sprite)[..PLANES_LEN];
            rp_inflate::unpack_planes(PACKED, &[(PACKED_W, S); 4], planes).ok()?;
            let n = PACKED_W * S;
            for (y, row) in levels[..S * S]
                .as_chunks_mut::<S>()
                .0
                .iter_mut()
                .enumerate()
            {
                for (x, p) in row.iter_mut().enumerate() {
                    let k = y * PACKED_W + if x < PACKED_W { x } else { S - 1 - x };
                    let a = u32::from(planes[3 * n + k]);
                    let c = |i: usize| (u32::from(planes[i * n + k]) * a + 127) / 255;
                    *p = a << 24 | c(0) << 16 | c(1) << 8 | c(2);
                }
            }
        }
        let (mut from, mut side) = (0, S);
        for _ in 0..2 {
            let (big, small) = levels[from..].split_at_mut(side * side);
            for y in 0..side / 2 {
                for x in 0..side / 2 {
                    let k = 2 * (y * side + x);
                    let four = [big[k], big[k + 1], big[k + side], big[k + side + 1]];
                    let sum = |shift: u32| -> u32 {
                        (four.iter().map(|p| p >> shift & 0xFF).sum::<u32>() + 2) >> 2
                    };
                    small[y * side / 2 + x] = sum(24) << 24 | sum(16) << 16 | sum(8) << 8 | sum(0);
                }
            }
            from += side * side;
            side /= 2;
        }
        for (light, half) in [[20, 38, 56], [10, 17, 26]]
            .iter()
            .zip(shades.chunks_mut(256))
        {
            for (s, c) in half.iter_mut().enumerate() {
                let of = |base: u32, up: u32| base * 4 + (up * 4 * s as u32 + 127) / 255;
                *c = of(5, light[0]) << 20 | of(6, light[1]) << 10 | of(9, light[2]);
            }
        }
        bell(0..256, BELLS[0], |i, g| across[i] = g.min(0xFFFF));
        bell(0..256, BELLS[1], |i, g| across[i] |= g.min(0xFFFF) << 16);
        bell(usize::from(EDGE)..H, BELLS[2], |i, g| down[i] = g);
        // (the wall's light is centred on row 290)
        bell(290..usize::from(EDGE), BELLS[3], |i, g| {
            down[i] = g;
        });
        bell(290..581, BELLS[3], |i, g| down[580 - i] = g);
        Some(g)
    }

    /// The floor's colour at `(x, y)`, 10 bits a channel.
    fn ground(&self, x: usize, y: usize) -> u32 {
        let a = self.across[x.abs_diff(W / 2) & 255];
        let (a, half) = if y >= usize::from(EDGE) {
            (a & 0xFFFF, 0)
        } else {
            (a >> 16, 256)
        };
        self.shades[half + ((a * (self.down[y] >> 1) + (1 << 22)) >> 23).min(255) as usize]
    }

    /// Row `y` of the bare floor, for the panel.
    pub fn floor_row(&self, y: usize, out: &mut [u16; W]) {
        for (x, o) in out.iter_mut().enumerate() {
            let (c, g) = (self.ground(x, y), grain(x, y));
            // (8 and 4 steps under the panel's 5 and 6 bits)
            let c = c + (g << 22 | g << 11 | g << 2);
            *o = ((c >> 25 & 31) << 11 | (c >> 14 & 63) << 5 | c >> 5 & 31) as u16;
        }
    }

    /// The floor's colour at `(x, y)`, 8 bits a channel.
    fn ground8(&self, x: usize, y: usize) -> [u32; 3] {
        let c = self.ground(x, y);
        [c >> 22, c >> 12 & 0xFF, c >> 2 & 0xFF]
    }

    /// `c` at `(x, y)` as a word for the engine, grained for the panel.
    fn word(c: [u32; 3], a: u32, x: usize, y: usize) -> u32 {
        let g = grain(x, y);
        let up = |v: u32, by: u32| (v + by).min(255);
        a << 24 | up(c[0], g) << 16 | up(c[1], g >> 1) << 8 | up(c[2], g)
    }

    /// The globe with its centre at `(cx, cy)`, `side` across (1/256 pixel,
    /// at most [`SIDE`]), `dusk` of 256 into its night: straight colours and
    /// cover, for the engine to lay over a picture.
    pub fn sprite(&mut self, (cx, cy, side): (i32, i32, i32), dusk: u32) -> Made {
        let side = side.clamp(256, i32::from(SIDE) << 8);
        let (left, top) = (cx - side / 2, cy - side / 2);
        let (x0, y0) = ((left >> 8).max(0), (top >> 8).max(0));
        let end = |from: i32, most: usize| ((from + side + 255) >> 8).min(most as i32);
        let w = (end(left, W) - x0).clamp(0, S as i32) as usize;
        let h = (end(top, H) - y0).clamp(0, S as i32) as usize;
        // the smallest picture that still has a pixel for each of ours
        let (mut from, mut n) = (0, S);
        while n > S / 4 && side <= (n as i32 / 2) << 8 {
            from += n * n;
            n /= 2;
        }
        let level = &self.levels[from..from + n * n];
        // texels a pixel, and the first pixel's middle, in 1/65,536 texel
        let step = ((n as i64) << 24) / i64::from(side);
        let first = |at: i32, from: i32| {
            ((i64::from((at << 8) + 128 - from) * step) >> 8) as i32 - (1 << 15)
        };
        let (u0, v0) = (first(x0, left), first(y0, top));
        let step = step as i32;
        let texel = |x: i32, y: i32| {
            let inside = (0..n as i32).contains(&x) && (0..n as i32).contains(&y);
            if inside {
                level[y as usize * n + x as usize]
            } else {
                0
            }
        };
        // two channels a word, eight bits apart
        let mix = |a: u32, b: u32, f: u32| {
            let two = |a: u32, b: u32| ((a * (256 - f) + b * f) >> 8) & 0x00FF_00FF;
            two(a & 0x00FF_00FF, b & 0x00FF_00FF)
                | two(a >> 8 & 0x00FF_00FF, b >> 8 & 0x00FF_00FF) << 8
        };
        let mut v = v0;
        for (j, row) in self
            .sprite
            .as_chunks_mut::<SPRITE_W>()
            .0
            .iter_mut()
            .take(h)
            .enumerate()
        {
            let (ty, fy) = (v >> 16, (v >> 8 & 0xFF) as u32);
            let mut u = u0;
            for (i, p) in row[..w].iter_mut().enumerate() {
                let (tx, fx) = (u >> 16, (u >> 8 & 0xFF) as u32);
                u += step;
                let c = mix(
                    mix(texel(tx, ty), texel(tx + 1, ty), fx),
                    mix(texel(tx, ty + 1), texel(tx + 1, ty + 1), fx),
                    fy,
                );
                let a = c >> 24;
                if a == 0 {
                    *p = 0;
                    continue;
                }
                let mut rgb = [c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF];
                if a < 255 {
                    rgb = rgb.map(|v| (v * 255 / a).min(255));
                }
                *p = Self::word(darken(rgb, dusk), a, x0 as usize + i, y0 as usize + j);
            }
            v += step;
        }
        Made {
            at: (x0 as u16, y0 as u16),
            size: (w as u16, h as u16),
        }
    }

    /// The globe mirrored in the floor at `show` of 256 of its strength,
    /// opaque, the floor under it.
    pub fn mirror(&mut self, show: u32) -> Made {
        let (x0, y0) = (usize::from(MIRROR.0), usize::from(MIRROR.1));
        let k = MIRRORED * show;
        for j in 0..S {
            for i in 0..S {
                let c = self.levels[(S - 1 - j) * S + i];
                let g = self.ground8(x0 + i, y0 + j);
                let a = (c >> 24) * k / 255;
                let on = |g: u32, c: u32| (g * (65_536 - a) + c * k) >> 16;
                let rgb = [
                    on(g[0], c >> 16 & 0xFF),
                    on(g[1], c >> 8 & 0xFF),
                    on(g[2], c & 0xFF),
                ];
                self.sprite[j * SPRITE_W + i] = Self::word(rgb, 255, x0 + i, y0 + j);
            }
        }
        Made {
            at: MIRROR,
            size: (SIDE, SIDE),
        }
    }

    /// The last sprite's words, [`SPRITE_W`] a row.
    #[must_use]
    pub fn words(&self) -> &[u32] {
        self.sprite
    }

    /// Row `j` of the sprite `made` last, laid over the floor, for the
    /// panel: `made`'s columns.
    pub fn lay(&self, made: Made, j: usize, out: &mut [u16; S]) {
        let (x0, y) = (usize::from(made.at.0), usize::from(made.at.1) + j);
        let row = &self.sprite[j * SPRITE_W..][..usize::from(made.size.0)];
        for ((i, &p), o) in row.iter().enumerate().zip(out) {
            *o = over(p, self.ground8(x0 + i, y), x0 + i, y);
        }
    }

    /// A sum of all but the sprite, to know them again ([`Self::again`]).
    #[must_use]
    pub fn sum(&self) -> u32 {
        [&*self.levels, &*self.shades, &*self.across, &*self.down]
            .into_iter()
            .flatten()
            .fold(1, |s: u32, w| s.rotate_left(1).wrapping_add(*w))
    }

    /// What [`Self::make`] left in `words`, if it is all still there.
    pub fn again(words: &'a mut [u32], sum: u32) -> Option<Self> {
        let g = Self::split(words)?;
        (g.sum() == sum).then_some(g)
    }

    fn split(words: &'a mut [u32]) -> Option<Self> {
        let words = words.get_mut(..ROOM)?;
        let (levels, rest) = words.split_at_mut(LEVELS);
        let (sprite, rest) = rest.split_at_mut(S * S);
        let (shades, rest) = rest.split_at_mut(512);
        let (across, down) = rest.split_at_mut(256);
        Some(Self {
            levels,
            sprite,
            shades,
            across,
            down,
        })
    }

    /// Row `y` of the name under the globe, over the floor's row in `out`.
    pub fn name_row(&self, y: usize, out: &mut [u16; W]) {
        let font = &crate::fonts::TITLE;
        let glyph = |c: u8| font.glyphs.get(usize::from(c.wrapping_sub(font.first)));
        let wide: usize = NAME
            .iter()
            .filter_map(|&c| glyph(c))
            .map(|g| usize::from(g.advance))
            .sum();
        let mut x = W / 2 - (wide + 2) / 2;
        let base = NAME_Y - usize::from(font.line) / 2 + usize::from(font.ascent);
        for g in NAME.iter().filter_map(|&c| glyph(c)) {
            let top = base as i32 - i32::from(g.top);
            let mut cover = [0u8; 64];
            if let Ok(j) = usize::try_from(y as i32 - top)
                && j < usize::from(g.h)
                && g.row_into(j, &mut cover)
            {
                for (i, &a) in cover.iter().take(usize::from(g.w)).enumerate() {
                    let at = (x as i32 + i32::from(g.left)) as usize + i;
                    if a > 0 && at < W {
                        let ink = u32::from(a) << 24 | 0x00EC_F1F6;
                        out[at] = over(ink, self.ground8(at, y), at, y);
                    }
                }
            }
            x += usize::from(g.advance);
        }
    }
}

/// The system's name, and the row its line is centred on.
const NAME: &[u8] = b"RetroPane";
const NAME_Y: usize = 576;
/// The columns and rows it may touch.
pub const NAME_COLUMNS: core::ops::Range<usize> = W / 2 - 96..W / 2 + 96;
/// See [`NAME_COLUMNS`].
pub const NAME_ROWS: core::ops::Range<usize> = NAME_Y - 24..NAME_Y + 24;

/// `p` (straight colour and cover) over the floor's `g`, for the panel.
fn over(p: u32, g: [u32; 3], x: usize, y: usize) -> u16 {
    let a = p >> 24;
    let on = |c: u32, g: u32| (c * a + g * (255 - a) + 127) / 255;
    let k = if a == 255 { 0 } else { grain(x, y) };
    let r = (on(p >> 16 & 0xFF, g[0]) + k).min(255);
    let gr = (on(p >> 8 & 0xFF, g[1]) + (k >> 1)).min(255);
    let b = (on(p & 0xFF, g[2]) + k).min(255);
    ((r >> 3) << 11 | (gr >> 2) << 5 | b >> 3) as u16
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{boxed::Box, vec, vec::Vec};

    use super::*;

    fn globe() -> Globe<'static> {
        Globe::make(Box::leak(vec![0u32; ROOM].into_boxed_slice())).unwrap()
    }

    /// The mock-up's floor, its formula word for word.
    fn mock(x: usize, y: usize) -> [f64; 3] {
        let (dx, y) = (x as f64 - 240.0, y as f64);
        let bell = |a: f64, b: f64, c: f64| (-((dx / a).powi(2) + ((y - b) / c).powi(2))).exp();
        let (g, up) = if y >= 385.0 {
            (bell(210.0, 385.0, 120.0), [20.0, 38.0, 56.0])
        } else {
            (bell(260.0, 290.0, 170.0), [10.0, 17.0, 26.0])
        };
        [5.0 + g * up[0], 6.0 + g * up[1], 9.0 + g * up[2]]
    }

    #[test]
    fn the_floor_is_the_mock_up_s() {
        let g = globe();
        for y in 0..H {
            for x in 0..W {
                let c = g.ground(x, y);
                for (k, want) in mock(x, y).into_iter().enumerate() {
                    let got = f64::from(c >> (20 - 10 * k) & 1023) / 4.0;
                    assert!(
                        (got - want).abs() < 0.6,
                        "({x}, {y}) {k}: {got}, not {want}"
                    );
                }
            }
        }
        // and on the panel, over each 4 by 4 block, the same colour
        let mut rows = [[0u16; W]; 4];
        for (j, r) in rows.iter_mut().enumerate() {
            g.floor_row(400 + j, r);
        }
        for x in (0..W).step_by(4) {
            let sum: u32 = rows
                .iter()
                .flat_map(|r| &r[x..x + 4])
                .map(|p| u32::from(p & 31))
                .sum();
            let got = f64::from(sum) / 16.0 * 8.0;
            assert!((got - mock(x + 2, 402)[2]).abs() < 1.5, "{x}: {got}");
        }
    }

    #[test]
    fn at_rest_the_globe_is_its_picture_and_on_its_way_it_shrinks_whole() {
        let mut g = globe();
        let rest = g.sprite(place(0), 0);
        assert_eq!((rest.at, rest.size), ((160, 225), (160, 160)));
        // (the middle's own colour, but for the grain)
        let (got, own) = (g.sprite[80 * S + 80], g.levels[80 * S + 80]);
        for shift in [0, 8, 16] {
            assert!((got >> shift & 0xFF).abs_diff(own >> shift & 0xFF) <= 7);
        }
        let mass = |g: &Globe| g.sprite.iter().map(|p| u64::from(p >> 24)).sum::<u64>();
        let whole = mass(&g) as f64;
        let mut last = 161;
        for q in (0..=1 << 16).step_by(1 << 11) {
            g.sprite.fill(0);
            let (cx, cy, side) = place(q);
            let m = g.sprite((cx, cy, side), 0);
            assert!(m.size.0 <= last && m.size.0 <= SIDE && m.size.1 <= SIDE);
            last = m.size.0 + 1;
            let want = whole * (f64::from(side) / 40_960.0).powi(2);
            assert!((mass(&g) as f64 / want - 1.0).abs() < 0.03, "at {q}");
        }
        let (x, y, side) = IN_START;
        let end = g.sprite(place(1 << 16), 0);
        assert_eq!(
            (end.at, end.size),
            ((x - side / 2, y - side / 2), (side, side))
        );
    }

    #[test]
    fn its_night_is_dark_and_its_mirror_faint() {
        let mut g = globe();
        let light = |p: &u32| (p >> 16 & 0xFF) + (p >> 8 & 0xFF) + (p & 0xFF);
        let _ = g.sprite(place(0), 0);
        let day: u32 = g.sprite.iter().map(light).sum();
        let _ = g.sprite(place(0), 256);
        // (5.7 times darker by the mock-up's figures, less the grain)
        assert!(g.sprite.iter().map(light).sum::<u32>() * 4 < day);
        let m = g.mirror(0);
        assert_eq!(m.at, (160, 385));
        let bare: u32 = g.sprite.iter().map(light).sum();
        let _ = g.mirror(256);
        let lit: u32 = g.sprite.iter().map(light).sum();
        assert!(lit > bare && lit < bare + day / 4);
    }

    #[test]
    fn what_was_made_is_known_again_until_a_word_of_it_changes() {
        let mut words = vec![0u32; ROOM];
        let sum = Globe::make(&mut words).unwrap().sum();
        let mut g = Globe::again(&mut words, sum).unwrap();
        let _ = g.sprite(place(9_000), 0);
        assert!(Globe::again(&mut words, sum).is_some());
        words[100] ^= 1;
        assert!(Globe::again(&mut words, sum).is_none());
    }

    #[test]
    fn the_curve_starts_and_ends_still() {
        assert_eq!((smooth(-5, 100), smooth(0, 100)), (0, 0));
        assert_eq!((smooth(50, 100), smooth(100, 100)), (32_768, 65_536));
        assert!(smooth(1, 100) < 40 && smooth(99, 100) > 65_490);
    }

    /// The resting picture, for a look beside the mock-up's:
    /// `RP_GLOBE_OUT=<file.ppm>`.
    #[test]
    fn the_resting_picture_holds_the_globe_its_mirror_and_the_name() {
        let mut g = globe();
        let mut px: Vec<[u16; W]> = vec![[0; W]; H];
        for (y, r) in px.iter_mut().enumerate() {
            g.floor_row(y, r);
            if NAME_ROWS.contains(&y) {
                g.name_row(y, r);
            }
        }
        let bright = |p: u16| p >> 11 > 24;
        let name = px[NAME_ROWS]
            .iter()
            .flatten()
            .filter(|&&p| bright(p))
            .count();
        assert!((400..4_000).contains(&name), "{name}");
        for (y, r) in px.iter().enumerate() {
            let out = |x: &usize| !NAME_COLUMNS.contains(x);
            assert!((0..W).filter(out).all(|x| !bright(r[x])), "row {y}");
        }
        for made in [g.sprite(place(0), 0), g.mirror(256)] {
            // (made one at a time: the room holds one)
            let _ = if made.at == MIRROR {
                g.mirror(256)
            } else {
                g.sprite(place(0), 0)
            };
            for j in 0..S {
                let mut row = [0u16; S];
                g.lay(made, j, &mut row);
                px[usize::from(made.at.1) + j][160..320].copy_from_slice(&row);
            }
        }
        if let Ok(to) = std::env::var("RP_GLOBE_OUT") {
            let mut out = std::format!("P6 {W} {H} 255\n").into_bytes();
            for p in px.iter().flatten().map(|&p| u32::from(p)) {
                out.extend([p >> 11 << 3, (p >> 5 & 63) << 2, (p & 31) << 3].map(|v| v as u8));
            }
            std::fs::write(to, out).unwrap();
        }
    }
}
