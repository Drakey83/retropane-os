//! The window backdrop: light behind the glass (design-language.md
//! version 3, "Materials").
//!
//! 2026-11-14: an app's window.
//!
//! - **Windows Vista** shipped Aurora as a 1920 x 1440 painted picture and
//!   put glass over it; **XP's Luna** used flat blue chrome over a photo;
//!   **Windows Mobile** a flat system colour. A designer's file per app and
//!   look would be ten 600 KB pictures in the image.
//! - **Ours** computes it: a field of light from the app's tint alone,
//!   worked out on a coarse grid (one node per 8 x 8 pixels, the picture has
//!   nothing finer in it) in integers, then spread across the pixels with a
//!   bilinear blend and an ordered dither down to the panel's 16 bits, so
//!   the gradients don't band. A tall falling light (bright under the title
//!   bar, deep at the softkeys), three sweeping ribbons (Aurora's) placed by
//!   the tint's own bits so each app's sky is its own, a glow from the top
//!   left where the Aero light comes from. No file, 4,941 nodes of work
//!   when an app opens, and any theme colour gets its own backdrop.

use crate::Argb;

/// The picture's size (the screen's).
pub const W: usize = 480;
/// The picture's height.
pub const H: usize = 640;
/// A node every this many pixels.
const CELL: usize = 8;
const GW: usize = W / CELL + 1;
const GH: usize = H / CELL + 1;

/// The 4 x 4 ordered dither the screen's own conversion uses (the 3D
/// core's matrix, `rp_mbx_render::DITHER_3D`'s order), 0-15.
const DITHER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// One channel of `a` toward `b`, `k` of 256.
const fn lerp(a: i32, b: i32, k: i32) -> i32 {
    a + (b - a) * k / 256
}

/// A colour's channels.
const fn rgb(c: Argb) -> [i32; 3] {
    [
        ((c >> 16) & 0xFF) as i32,
        ((c >> 8) & 0xFF) as i32,
        (c & 0xFF) as i32,
    ]
}

/// A soft bell around 0, 256 at the centre: `w^4 / (w^2 + d^2)^2`, no
/// table and no square root (a Lorentzian squared: Gaussian enough for
/// light, and exact in integers).
#[cfg_attr(target_os = "none", optimize(size))]
fn bell(d: i32, w: i32) -> i32 {
    // 32 bits hold it (no 64-bit divide on the X51v's CPU: slow, and its
    // routine was most of the painter's size): distances are clamped to
    // 2,047, widths are under 512, so w^2 * 256 is under 2^26 and the sum
    // under 2^23.
    let d = d.clamp(-2047, 2047);
    let (d2, w2) = (d * d, w * w);
    let q = w2 * 256 / (w2 + d2);
    q * q / 256
}

/// The styles a backdrop comes in (Settings > App background), in the
/// page's order. The rules for them, 2026-12-05: one colour only (its
/// darks and lights), nothing sharp behind the glass, kept simple.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Style {
    /// One dark, quiet colour.
    Solid,
    /// Three wide, soft ribbons of light (the first backdrop's, without
    /// its thin bright cores: they were finer than the grid and showed as
    /// beads, docs/research/rule0-deep-dive-2026-12.md section B). The
    /// default (2026-12-05).
    #[default]
    SoftRibbons,
    /// A dark room with one low glow at the foot.
    Stage,
    /// Brushed metal: fine strokes across.
    Metal,
    /// A fine diagonal weave.
    Weave,
    /// The top lit, the foot deep, nothing else.
    FallingLight,
    /// Slow folds of cloth.
    Silk,
    /// Etched glass: a fine even grain.
    Frost,
    /// Woven cloth: fine threads across and down.
    Linen,
    /// Slow rings from beyond the lower right corner.
    Ripples,
}

impl Style {
    /// Every style, in the page's order.
    pub const ALL: [Self; 10] = [
        Self::Solid,
        Self::SoftRibbons,
        Self::Stage,
        Self::Metal,
        Self::Weave,
        Self::FallingLight,
        Self::Silk,
        Self::Frost,
        Self::Linen,
        Self::Ripples,
    ];

    /// The styles' names, as the page shows them.
    pub const NAMES: [&'static str; 10] = [
        "Solid",
        "Soft ribbons",
        "The stage",
        "Brushed metal",
        "Fine weave",
        "Falling light",
        "Silk",
        "Frosted grain",
        "Linen",
        "Ripples",
    ];

    /// Style number `n`, if there is one.
    #[must_use]
    pub const fn of(n: u8) -> Option<Self> {
        if (n as usize) < Self::ALL.len() {
            Some(Self::ALL[n as usize])
        } else {
            None
        }
    }

    /// Whether the style has a texture finer than the grid (a material):
    /// made a pixel at a time over the grid's light.
    #[must_use]
    pub const fn textured(self) -> bool {
        matches!(self, Self::Metal | Self::Weave | Self::Frost | Self::Linen)
    }
}

/// One backdrop: what [`rows`] paints, and the key a host keeps to know
/// whether the one painted is still the one wanted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Backdrop {
    /// Its one colour.
    pub tint: Argb,
    /// The light look (the dark one otherwise).
    pub light: bool,
    /// Its style.
    pub style: Style,
    /// How light the whole picture is, 0 to 100 ([`LIGHTNESS`]: the style
    /// as drawn; under it darker, over it lighter, its own light and shade
    /// kept: [`Backdrop::exposure`]). 2026-12-06 (R567, the Contrast
    /// slider it replaces).
    pub lightness: u8,
    /// The glass streaks' strength lit into its copy under glass, 0-100
    /// (50 the approved; System's Streaks slider, R560): part of the
    /// backdrop's key, so a change paints it again.
    pub streaks: u8,
}

/// A style as it was drawn ([`Backdrop::lightness`]).
pub const LIGHTNESS: u8 = 50;

/// [`Backdrop::exposure`] at lightness 0, 10,... 50, then 50... 100, of
/// 256: 2^(stops / 2.2) in the display's gamma, -1.9 stops at 0 and +1.5
/// at 100, made offline (the PXA270 has no FPU) and spread evenly in
/// stops so each tenth of the slider is the same step to the eye.
const DARKER: [i32; 6] = [141, 159, 179, 202, 227, 256];
/// See [`DARKER`].
const LIGHTER: [i32; 6] = [256, 281, 309, 339, 373, 410];
/// [`DARKER`] in the light look: -2.8 stops at 0, spread the same way
/// (R1016, the user; its words are on the light glass, near-opaque and
/// made to read over black, so the backdrop's dark end is the look's
/// choice).
const DARKER_LIGHT: [i32; 6] = [106, 126, 151, 180, 215, 256];

/// The light look's palest patch at any lightness, x 16: black words keep
/// 7:1 on glass over it.
const LIGHT_CAP: i32 = 232 * 16;
/// The light look's darkest patch, x 16 (R1016: was 84, the knee 120; the
/// request was for darker. Measured over every style and tint at Lightness
/// 0: the picture's mean 71-74 of 255 against ~99 before and ~141 as
/// drawn; its words are on the light glass, which reads over black).
const LIGHT_FLOOR: i32 = 44 * 16;
/// The dark look's palest patch, x 16: a white title keeps 3:1 on the
/// bare backdrop.
const DARK_CAP: i32 = 147 * 16;
/// Where each knee starts bending, x 16: past the palest (or under the
/// darkest) any style draws on its own in that look, so the style as
/// drawn is never bent.
const LIGHT_KNEE_HI: i32 = 215 * 16;
/// See [`LIGHT_KNEE_HI`].
const LIGHT_KNEE_LO: i32 = 88 * 16;
/// See [`LIGHT_KNEE_HI`].
const DARK_KNEE_HI: i32 = 128 * 16;

impl Backdrop {
    /// `tint`'s backdrop in the default style.
    #[must_use]
    pub const fn of(tint: Argb, light: bool) -> Self {
        Self {
            tint,
            light,
            style: Style::SoftRibbons,
            lightness: LIGHTNESS,
            streaks: 50,
        }
    }

    /// The picture's light multiplied by this, of 256 (256 at
    /// [`LIGHTNESS`]): between [`DARKER`]'s and [`LIGHTER`]'s tenths,
    /// straight.
    ///
    /// Rule 0 (R567): the textbook's brightness adds one amount to every
    /// pixel, which flattens the darks against the lights (washed out) and
    /// clips; a plain multiply of linear light keeps contrast but crushes
    /// the darks to black. Ours multiplies in the display's gamma: every
    /// pixel's ratio to its neighbours is kept, so the picture has the
    /// same contrast at every setting, and the two ends bend into soft
    /// knees ([`knee`]) at each look's readability limits rather than
    /// clip.
    const fn exposure(self) -> i32 {
        let c = if self.lightness > 100 {
            100
        } else {
            self.lightness as i32
        };
        let (t, c) = if c < 50 && self.light {
            (&DARKER_LIGHT, c)
        } else if c < 50 {
            (&DARKER, c)
        } else {
            (&LIGHTER, c - 50)
        };
        let (i, f) = ((c / 10) as usize, c % 10);
        if i >= 5 {
            return t[5];
        }
        t[i] + (t[i + 1] - t[i]) * f / 10
    }
}

/// The one flat colour of `t` (Solid's), x 16.
#[cfg_attr(target_os = "none", optimize(size))]
fn flat(t: [i32; 3], light: bool) -> [i32; 3] {
    if light {
        return sky(t, H as i32 * 110 / 256, true);
    }
    let tg = (t[0] + t[1] + t[2]) / 3;
    let c = |k: usize| ((tg * 16 + (t[k] - tg) * 16 * 62 / 100) * 30 / 100) + 5 * 16;
    [c(0), c(1), c(2)]
}

/// A sine: `p` in 65,536ths of a turn, the answer x 4,096. A parabola a
/// half turn, squared once toward the true curve (within 0.1%): no table.
#[cfg_attr(target_os = "none", optimize(size))]
fn sin(p: i32) -> i32 {
    let x = ((p + 32768) & 0xFFFF) - 32768;
    let y = (x * (32768 - x.abs())) >> 16;
    y + 225 * (((y * y.abs()) >> 12) - y) / 1000
}

/// The square root of `n` (1 to 2^20), rounded down: Newton's, from above.
#[cfg_attr(target_os = "none", optimize(size))]
fn sqrt(n: i32) -> i32 {
    let mut x = 1024;
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// The first backdrop's falling light at row `y`, x 16: the top lit and
/// the foot deep (dark look), or the top clear and the foot tinted (light).
fn sky(t: [i32; 3], y: i32, light: bool) -> [i32; 3] {
    let (top, mid, bottom): ([i32; 3], [i32; 3], [i32; 3]) = if light {
        // A soft light, not a white one (the user on the X51v, 2026-11-15;
        // the first values were 252 at the top, 206 at the foot; then 208
        // and 158). Measured, not guessed: a light screen was 60-74% of
        // white's light on average (relative luminance, the previews). The
        // W3C's low-vision needs name low overall luminance with contrast
        // kept; ours is set from that: the backdrop at 30% falling to 17%,
        // the glass over it near 40%, so black words still stand at 7:1
        // and a screen averages about a third of white.
        (
            [150, 153, 158],
            [
                lerp(136, t[0], 30),
                lerp(141, t[1], 30),
                lerp(149, t[2], 30),
            ],
            [
                lerp(114, t[0], 64),
                lerp(121, t[1], 64),
                lerp(133, t[2], 64),
            ],
        )
    } else {
        (
            [
                lerp(20, t[0], 104),
                lerp(26, t[1], 104),
                lerp(38, t[2], 104),
            ],
            [lerp(10, t[0], 44), lerp(13, t[1], 44), lerp(20, t[2], 44)],
            [3, 4, 7],
        )
    };
    let ky = y * 256 / H as i32;
    let mut c = [0i32; 3];
    for (k, ch) in c.iter_mut().enumerate() {
        *ch = if ky < 110 {
            lerp(top[k], mid[k], ky * 256 / 110)
        } else {
            lerp(mid[k], bottom[k], (ky - 110) * 256 / 146)
        } * 16;
    }
    c
}

/// The light at pixel (`x`, `y`) for `b`, each channel 0-255 in 8.4 fixed
/// point (x16), before any texture. Nothing in it is finer than the grid
/// (a test holds every style to that: the beads' class).
// Once a node (4,941 an app's opening): built for size.
// Built for speed (R744): every backdrop painted asks this 4,941 times and
// every style tile about a thousand; it was built for size from its first
// day with no measure of what that cost.
fn field(x: i32, y: i32, b: Backdrop) -> [i32; 3] {
    let Backdrop {
        tint, light, style, ..
    } = b;
    // The accents are muted for marks on glass (55% chroma); light behind
    // glass wants the colour back: each channel pushed from the tint's
    // grey by half again.
    let m = rgb(tint);
    let grey = (m[0] + m[1] + m[2]) / 3;
    let t = [
        (m[0] + (m[0] - grey) * 3 / 4).clamp(0, 255),
        (m[1] + (m[1] - grey) * 3 / 4).clamp(0, 255),
        (m[2] + (m[2] - grey) * 3 / 4).clamp(0, 255),
    ];
    let (w, h) = (W as i32, H as i32);
    // The Aero light, from the top left (0-256).
    let glow = bell((x + 40) * 3 / 4, 260) * bell(y + 60, 250) / 256;
    // The dark look's plain fall: `top` and `foot` of the colour (of 256)
    // at the two ends, `lift` levels over it.
    let fall = |top: i32, foot: i32, lift: i32| {
        let mut c = [0i32; 3];
        for (k, ch) in c.iter_mut().enumerate() {
            let (a, z) = (t[k] * top / 16 + 8 * 16, t[k] * foot / 16 + 3 * 16);
            *ch = a + (z - a) * y / h + lift * 16;
        }
        c
    };
    // The style's own light (dark look), or the light look's sky, then
    // how much of the Aero light goes over it (of 256).
    let (mut c, aero) = match (style, light) {
        (Style::SoftRibbons, _) => (sky(t, y, light), if light { 36 } else { 34 }),
        (Style::Solid, _) | (Style::Stage, true) => (flat(t, light), 0),
        (Style::Stage, false) => ([4 * 16, 5 * 16, 8 * 16], 0),
        (Style::Metal, _) => {
            // Grey steel, lit from the top left, one slow sheen across.
            let (base, drop, lit, sheen) = if light {
                (126, 30, 24, 80)
            } else {
                (38, 34, 40, 96)
            };
            let g = base * 16
                + (h - y) * drop * 16 / h
                + glow * lit * 16 / 256
                + ((sin(x * 134 + y * 82) * sheen) >> 12);
            let c = [g * 96 / 100, g * 98 / 100, g * 104 / 100];
            let k = if light { 26 } else { 33 };
            (
                [
                    lerp(c[0], t[0] * 16, k),
                    lerp(c[1], t[1] * 16, k),
                    lerp(c[2], t[2] * 16, k),
                ],
                0,
            )
        }
        (_, true) => (sky(t, y, true), 36),
        (Style::Weave, false) => (fall(41, 13, 8), 36),
        (Style::FallingLight, false) => (fall(118, 13, 0), 26),
        (Style::Silk, false) => (fall(77, 31, 5), 20),
        (Style::Frost, false) => (fall(67, 26, 14), 41),
        (Style::Linen, false) => (fall(77, 33, 10), 31),
        (Style::Ripples, false) => (fall(67, 23, 4), 26),
    };
    // The style's shapes over it.
    match style {
        Style::SoftRibbons => {
            // The tint's bits place the ribbons: each colour its own sky.
            let seed = (tint ^ (tint >> 7) ^ (tint >> 13)) as i32;
            let s = |k: i32, m: i32| (seed >> k).rem_euclid(m);
            // Fanning up from the lower left to the upper right, as
            // Aurora's do: (where it starts on the left, its rise across,
            // its bow, its glow's width, its strength).
            let ribbons: [(i32, i32, i32, i32, i32); 3] = [
                (230 + s(0, 50), -150 - s(3, 40), 70, 58, 120),
                (410 + s(5, 40), -170 - s(9, 30), 110, 44, 150),
                (590 + s(2, 30), -150 - s(11, 40), 150, 34, 110),
            ];
            for (y0, slope, bow, wide, strength) in ribbons {
                let u = x * 256 / w;
                let line = y0 + slope * u / 256 + bow * u / 256 * (256 - u) / 256;
                // One wide glow (half again the first backdrop's width, a
                // quarter stronger, no thin core inside it), brighter
                // toward the right where the ribbon rises into the light.
                let rise = 96 + u * 160 / 256;
                let b = bell(y - line, wide * 3 / 2) * strength / 256 * rise / 256 * 5 / 4;
                for (k, ch) in c.iter_mut().enumerate() {
                    let to = if light {
                        lerp(t[k], 255, 30)
                    } else {
                        lerp(t[k], 255, 70)
                    } * 16;
                    let amount = (if light { b * 96 / 256 } else { b * 124 / 256 }).min(256);
                    *ch = lerp(*ch, to, amount);
                }
            }
        }
        Style::Stage => {
            // One low glow at the foot, a faint one above the top.
            let low = bell((x - w / 2) * 55 / 100, 260) * bell(y - h * 96 / 100, 95) / 256;
            let high = bell((x - w / 2) / 2, 300) * bell(y + 40, 150) / 256;
            for (k, ch) in c.iter_mut().enumerate() {
                let (to_low, to_high, kl, kh) = if light {
                    (lerp(t[k], 255, 30) * 16, 255 * 16, 40, 20)
                } else {
                    (t[k] * 16 * 9 / 10, (t[k] / 2 + 40) * 16, 62, 35)
                };
                *ch = lerp(*ch, to_low, (low * kl / 100).min(256));
                *ch = lerp(*ch, to_high, (high * kh / 100).min(256));
            }
        }
        Style::Silk => {
            // Folds running down the screen: two slow sines of one bent
            // coordinate.
            let u = x * 193 + y * 95 + ((sin(y * 61 + x * 26) * 16689) >> 12);
            let fold = sin(u) * 6 / 10 + sin(u * 47 / 100 + 13560) * 4 / 10;
            let k = if light { 10 } else { 55 };
            for ch in &mut c {
                *ch += ((*ch * fold) >> 12) * k / 100;
            }
        }
        Style::Ripples => {
            // One plain sine of the distance, fading with it:
            // exp(-r / 600) as 2^(-r / 416), its fraction a parabola.
            let (dx, dy) = (x - w * 115 / 100, y - h * 105 / 100);
            let r = sqrt(dx * dx + dy * dy);
            let n = r * 256 / 416;
            let f = n & 255;
            let fade = (4096 - f * 2704 / 256 + f * f * 656 / 65536) >> (n >> 8);
            let wave = (sin(r * 549) * fade) >> 12;
            let k = if light { 7 } else { 36 };
            for ch in &mut c {
                *ch += ((*ch * wave) >> 12) * k / 100;
            }
        }
        _ => {}
    }
    for ch in &mut c {
        *ch = lerp(*ch, 255 * 16, glow * aero / 256);
    }
    if style == Style::SoftRibbons && !light {
        // The foot's corners fall away into the dark (a vignette).
        let centre = bell(x - w / 2, 300);
        let fall = (256 - centre) * y / h;
        for ch in &mut c {
            *ch = lerp(*ch, *ch * 5 / 10, fall);
        }
    }
    if b.lightness != LIGHTNESS {
        // One factor for all three channels (hue and saturation kept),
        // bent by the channel nearest the limit it moves toward: the
        // brightest when lighter, the darkest when the light look darkens.
        let m = b.exposure();
        let v = if m > 256 {
            c[0].max(c[1]).max(c[2])
        } else {
            c[0].min(c[1]).min(c[2])
        };
        if v > 0 {
            let to = knee(v, v * m / 256, light);
            for ch in &mut c {
                *ch = (*ch * to / v).max(0);
            }
        } else {
            for ch in &mut c {
                *ch = (*ch * m / 256).max(0);
            }
        }
    }
    c
}

/// `v` (a pixel's channel as drawn, x 16) moved to `to` by the
/// lightness, bent where it passes a knee so it nears the look's limit
/// and never reaches it: the part past `max(knee, v)` goes in as
/// `d r / (d + r)` (slope 1 at the knee, `r` the room left), so the slider
/// is smooth, nothing clips into a flat plateau behind the glass, and a
/// pixel the style draws past a knee itself is never moved further out.
fn knee(v: i32, to: i32, light: bool) -> i32 {
    let soft = |d: i32, r: i32| if r <= 0 || d <= 0 { 0 } else { d * r / (d + r) };
    let (hi, cap) = if light {
        (LIGHT_KNEE_HI, LIGHT_CAP)
    } else {
        (DARK_KNEE_HI, DARK_CAP)
    };
    if to > v {
        let base = if v > hi { v } else { hi };
        return if to > base {
            base + soft(to - base, cap - base)
        } else {
            to
        };
    }
    if light {
        let base = if v < LIGHT_KNEE_LO { v } else { LIGHT_KNEE_LO };
        return if to < base {
            base - soft(base - to, base - LIGHT_FLOOR)
        } else {
            to
        };
    }
    if to < 0 { 0 } else { to }
}

/// The light at node (`gx`, `gy`).
fn node(gx: usize, gy: usize, b: Backdrop) -> [i32; 3] {
    field((gx * CELL) as i32, (gy * CELL) as i32, b)
}

/// The materials' textures repeat across every this many pixels (a grain
/// with no shapes in it: the repeat can't be seen, and the state stays
/// small enough for the stack).
const TILE: usize = 128;

/// A random number for texture cell (`x`, `y`), -128 to 127: a hash, so a
/// row can be made again later (a column's thread leaving the sum).
#[inline]
fn noise(x: i32, y: i32, salt: u32) -> i32 {
    let mut v = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ salt;
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B_3C6D);
    v ^= v >> 12;
    i32::from((v >> 8) as u8 as i8)
}

/// A material's texture, made a row at a time, top to bottom.
///
/// - **A designer's file** (Vista's brushed metal, any phone's linen
///   wallpaper) is a 600 KB picture a look and a colour; **the textbook**
///   keeps a noise tile in the image (4 KB a material) and blurs it.
/// - **Ours** makes the grain as it paints: a hashed noise, blurred by
///   running sums (one add and one subtract a pixel however long the
///   stroke), a few rows kept. No file, no table, under 1 KB of stack, and
///   it scales each pixel's light (`mul`) and lifts it (`add`), so the
///   one colour stays the one colour.
struct Grain {
    style: Style,
    light: bool,
    /// The picture's exposure ([`Backdrop::exposure`]): the grain's lift
    /// scaled with it (its multiply already is).
    gain: i32,
    /// The last rows blurred across (Frost: five; Linen's weft: three).
    ring: [[i8; TILE]; 5],
    /// Linen's warp: each column's sum down its thread.
    cols: [i16; TILE],
    /// The columns a row is made for, from the left ([`W`]; a tile's
    /// width for [`thumb`], which was making 480 to use 76).
    width: usize,
}

/// Frost's blur across and down (of 13).
const SOFT: [i32; 5] = [1, 3, 5, 3, 1];
/// A stroke's length, Metal's.
const STROKE: i32 = 41;
/// A thread's length, Linen's.
const THREAD: i32 = 61;

impl Grain {
    const fn new(b: Backdrop) -> Self {
        Self {
            style: b.style,
            light: b.light,
            gain: b.exposure(),
            ring: [[0; TILE]; 5],
            cols: [0; TILE],
            width: W,
        }
    }

    /// Frost's row `r` blurred across, into its place in the ring.
    fn frost_row(&mut self, r: i32) {
        let to = &mut self.ring[r.rem_euclid(5) as usize];
        for (x, o) in to.iter_mut().enumerate() {
            let mut sum = 0;
            for (i, k) in SOFT.iter().enumerate() {
                sum += k * noise((x as i32 + i as i32 - 2) & (TILE as i32 - 1), r, 3);
            }
            *o = (sum / 16) as i8;
        }
    }

    /// Linen's weft row `r` (threads across), into its place in the ring.
    fn weft_row(&mut self, r: i32) {
        let to = &mut self.ring[r.rem_euclid(3) as usize];
        let at = |x: i32| noise(x & (TILE as i32 - 1), r, 12);
        let mut sum: i32 = (-THREAD / 2..=THREAD / 2).map(at).sum();
        for (x, o) in to.iter_mut().enumerate() {
            *o = (sum / 16).clamp(-127, 127) as i8;
            let x = x as i32;
            sum += at(x + THREAD / 2 + 1) - at(x - THREAD / 2);
        }
    }

    /// Row `y`'s texture: how each pixel's light is scaled (`mul`, of 256)
    /// and lifted (`add`, eighths of a level).
    // Kept out of line: its rows are its own frame, not the painter's.
    // Built for speed, as [`band`] is: the crate's `z` (least bytes) made a
    // pixel of a backdrop 250 clocks (today-0136).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(speed))]
    /// `mul` and `add` hold [`Self::width`] columns and a whole [`TILE`]
    /// at least (Frost makes its tile whole; R761: a thumbnail's are its
    /// own width, not the screen's, so [`thumb`]'s frame stays under the
    /// stack rule's 4 KB).
    fn row(&mut self, y: usize, mul: &mut [i8], add: &mut [i8]) {
        let yi = y as i32;
        let light = self.light;
        let i8of = |v: i32| v.clamp(-127, 127) as i8;
        match self.style {
            Style::Weave => {
                // One light thread up, one dark thread down, every six
                // pixels: (255 - c) x 5.5% lighter, then c x 20% darker
                // (8% in the light look).
                let (down, both) = if light {
                    (-20, (-33, 103))
                } else {
                    (-51, (-62, 90))
                };
                for x in 0..self.width {
                    let up = (x + y).is_multiple_of(6);
                    let dn = (x as i32 - yi).rem_euclid(6) == 0;
                    (mul[x], add[x]) = match (up, dn) {
                        (true, true) => both,
                        (true, false) => (-14, 112),
                        (false, true) => (down, 0),
                        (false, false) => (0, 0),
                    };
                }
            }
            Style::Metal => {
                // Strokes across: each pixel the sum of the 41 round it.
                // Each number made once and kept the stroke's length (it
                // comes into the sum and leaves it 41 pixels later).
                const N: usize = STROKE as usize;
                let k = if light { 30 } else { 61 };
                let at = |x: i32| noise(x, yi, 7);
                let mut kept = [0i8; N];
                let mut sum = 0;
                for (o, x) in kept.iter_mut().zip(-STROKE / 2..) {
                    *o = at(x) as i8;
                    sum += i32::from(*o);
                }
                mul[..self.width].fill(0);
                let (mut next, mut old) = (STROKE / 2 + 1, 0);
                for a in &mut add[..self.width] {
                    *a = i8of((sum * k) >> 10);
                    let new = at(next);
                    sum += new - i32::from(kept[old]);
                    kept[old] = new as i8;
                    next += 1;
                    old = if old + 1 == N { 0 } else { old + 1 };
                }
            }
            Style::Frost => {
                if y == 0 {
                    for r in -2..2 {
                        self.frost_row(r);
                    }
                }
                self.frost_row(yi + 2);
                let (km, ka) = if light { (33, 30) } else { (143, 71) };
                for x in 0..TILE {
                    let mut g = 0;
                    for (j, k) in SOFT.iter().enumerate() {
                        let r = (yi + j as i32 - 2).rem_euclid(5) as usize;
                        g += k * i32::from(self.ring[r][x]);
                    }
                    mul[x] = i8of((g * km) >> 10);
                    add[x] = i8of((g * ka) >> 10);
                }
            }
            Style::Linen => {
                let t = TILE as i32 - 1;
                if y == 0 {
                    self.weft_row(-1);
                    self.weft_row(0);
                    for (x, c) in self.cols.iter_mut().enumerate() {
                        *c = (-THREAD / 2..=THREAD / 2)
                            .map(|r| noise(x as i32, r, 21))
                            .sum::<i32>() as i16;
                    }
                } else {
                    for (x, c) in self.cols.iter_mut().enumerate() {
                        let x = x as i32;
                        *c += (noise(x, yi + THREAD / 2, 21) - noise(x, yi - THREAD / 2 - 1, 21))
                            as i16;
                    }
                }
                self.weft_row(yi + 1);
                let (km, ka) = if light { (48, 45) } else { (133, 61) };
                for x in 0..TILE {
                    let weft = |d: i32| i32::from(self.ring[(yi + d).rem_euclid(3) as usize][x]);
                    let warp = |d: i32| i32::from(self.cols[((x as i32 + d) & t) as usize]);
                    let n =
                        weft(-1) + 2 * weft(0) + weft(1) + (warp(-1) + 2 * warp(0) + warp(1)) / 16;
                    mul[x] = i8of((n * km) >> 10);
                    add[x] = i8of((n * ka) >> 10);
                }
            }
            _ => return,
        }
        if matches!(self.style, Style::Frost | Style::Linen) {
            // The tile, across.
            for x in TILE..self.width {
                mul[x] = mul[x - TILE];
                add[x] = add[x - TILE];
            }
        }
        if self.gain != 256 {
            // The backdrop's lightness: the grain's lift with it (its
            // multiply scales with the light it multiplies).
            for a in &mut add[..self.width] {
                *a = i8of((i32::from(*a) * self.gain) >> 8);
            }
        }
    }
}

/// A tile's light is asked for at every this many of its pixels, each
/// way, and drawn straight between ([`thumb`]).
const THUMB_STEP: usize = 4;
/// How far a square's middle may be from its corners' mean, x 16, before
/// the square is asked for at every second pixel: two of a channel's 256
/// levels, a quarter of the coarser channels' step.
const THUMB_BEND: i32 = 32;
/// The widest tile [`thumb`] makes (its rows of light are in its frame).
pub const THUMB_MAX_W: usize = 160;

/// A place's light, x 16, as [`thumb`] keeps it.
type Light = [i16; 3];

/// A small picture of `b`, `w` x `h` (`w` even, [`THUMB_MAX_W`] at most),
/// as a 16-bit picture's words (two RGB565 pixels a word, the left one
/// low: `Cmd::Pic16`, half a 32-bit picture's RAM), rows `w / 2` words
/// apart into `out`: the light at each pixel's place on the screen,
/// dithered as the screen's is, and a material's grain over it at its real
/// size (a corner of it: a grain shrunk is no grain). Settings' style
/// tiles.
///
/// Rule 0 (R744; kit os-0023: the tiles): the first version asked
/// [`field`] for every pixel, the textbook's way, 7,600 askings a tile:
/// more than the whole screen's painter makes (its 61 x 81 places),
/// 100-170 ms a tile on the X51v, so a color drag drew 5 frames a second
/// and the ten tiles took over a second. A tile is the screen shrunk six
/// times and nothing in a backdrop is sharp, so the light is asked at
/// every fourth pixel each way and drawn straight between, as the
/// screen's painter does between its own places; a square whose middle is
/// not its corners' mean (a ribbon's edge bends inside it) is asked at
/// every second pixel instead. The same picture within one step of the
/// dither (the test over every style), for a seventh to a quarter of the
/// askings.
pub fn thumb(b: Backdrop, w: usize, h: usize, out: &mut [u32]) {
    const S: usize = THUMB_STEP;
    const N: usize = THUMB_MAX_W / S + 1;
    let mut grain = Grain::new(b);
    let mut mul = [0i8; if THUMB_MAX_W > TILE {
        THUMB_MAX_W
    } else {
        TILE
    }];
    let mut add = [0i8; if THUMB_MAX_W > TILE {
        THUMB_MAX_W
    } else {
        TILE
    }];
    let w = w.clamp(2, THUMB_MAX_W) & !1;
    grain.width = w;
    let n = w.div_ceil(S);
    // The light at tile pixel (x, y), on or past the tile's edge too.
    let at = |x: usize, y: usize| -> Light {
        let c = field(
            ((2 * x + 1) * W / (2 * w)).min(W - 1) as i32,
            ((2 * y + 1) * H / (2 * h)).min(H - 1) as i32,
            b,
        );
        c.map(|v| v.clamp(-32768, 32767) as i16)
    };
    let (mut top, mut foot) = ([[0i16; 3]; N], [[0i16; 3]; N]);
    // A bent square's five more places: the middle, then the middles of
    // its top, left, right and foot edges.
    let mut more = [[[0i16; 3]; 5]; N];
    let mut bent = [false; N];
    for (k, c) in foot.iter_mut().enumerate().take(n + 1) {
        *c = at(k * S, 0);
    }
    for (y, row) in out.chunks_exact_mut(w / 2).take(h).enumerate() {
        let fy = y % S;
        if fy == 0 {
            top = foot;
            for (k, c) in foot.iter_mut().enumerate().take(n + 1) {
                *c = at(k * S, y + S);
            }
            for k in 0..n {
                let (x, half) = (k * S, S / 2);
                let mid = at(x + half, y + half);
                bent[k] = (0..3).any(|ch| {
                    let mean = (i32::from(top[k][ch])
                        + i32::from(top[k + 1][ch])
                        + i32::from(foot[k][ch])
                        + i32::from(foot[k + 1][ch]))
                        / 4;
                    (mean - i32::from(mid[ch])).abs() > THUMB_BEND
                });
                if bent[k] {
                    more[k] = [
                        mid,
                        at(x + half, y),
                        at(x, y + half),
                        at(x + S, y + half),
                        at(x + half, y + S),
                    ];
                }
            }
        }
        if b.style.textured() {
            grain.row(y, &mut mul, &mut add);
        }
        let put = |row: &mut [u32], x: usize, c: [i32; 3]| {
            let (m, l) = (i32::from(mul[x]), i32::from(add[x]) * 2);
            let d = i32::from(DITHER[y & 3][x & 3]);
            // x16, the dither's threshold under the bits kept.
            let q = |v: i32, lost: i32| {
                ((v + (v >> 8) * m + l + (d << lost)) >> 4).clamp(0, 255) >> lost
            };
            let p = ((q(c[0], 3) << 11) | (q(c[1], 2) << 5) | q(c[2], 3)) as u32;
            let word = &mut row[x / 2];
            *word = if x & 1 == 0 {
                *word & 0xFFFF_0000 | p
            } else {
                *word & 0xFFFF | p << 16
            };
        };
        for k in 0..n {
            let x0 = k * S;
            // The square's light down its left and right at this row, in
            // `cols` columns, drawn straight between; `shift` takes the
            // two scales off (shifts, never a divide: the PXA270 has none).
            let (edges, cols, shift): ([[i32; 3]; 3], usize, u32) = if bent[k] {
                let m = &more[k];
                let grid = [
                    [top[k], m[1], top[k + 1]],
                    [m[2], m[0], m[3]],
                    [foot[k], m[4], foot[k + 1]],
                ];
                let (sy, ty) = (fy / 2, (fy % 2) as i32);
                let mut e = [[0i32; 3]; 3];
                for (sx, e) in e.iter_mut().enumerate() {
                    for (ch, v) in e.iter_mut().enumerate() {
                        *v = i32::from(grid[sy][sx][ch]) * (2 - ty)
                            + i32::from(grid[sy + 1][sx][ch]) * ty;
                    }
                }
                (e, 2, 2)
            } else {
                let fy = fy as i32;
                let mut e = [[0i32; 3]; 3];
                for (side, e) in e.iter_mut().enumerate().take(2) {
                    for (ch, v) in e.iter_mut().enumerate() {
                        *v = i32::from(top[k + side][ch]) * (S as i32 - fy)
                            + i32::from(foot[k + side][ch]) * fy;
                    }
                }
                (e, S, 4)
            };
            for fx in 0..S.min(w - x0) {
                let (sx, tx) = (fx / cols, (fx % cols) as i32);
                let (l, r) = (&edges[sx], &edges[sx + 1]);
                let c = [0, 1, 2].map(|ch| (l[ch] * (cols as i32 - tx) + r[ch] * tx) >> shift);
                put(row, x0 + fx, c);
            }
        }
    }
}

/// [`thumb`] the first way, the light asked at every pixel: what the
/// quick one is held to.
#[cfg(test)]
fn thumb_exact(b: Backdrop, w: usize, h: usize, out: &mut [u32]) {
    let mut grain = Grain::new(b);
    let mut mul = [0i8; W];
    let mut add = [0i8; W];
    for (y, row) in out.chunks_exact_mut(w / 2).take(h).enumerate() {
        if b.style.textured() {
            grain.row(y, &mut mul, &mut add);
        }
        for (x2, word) in row.iter_mut().enumerate() {
            let mut px = [0u32; 2];
            for (i, p) in px.iter_mut().enumerate() {
                let x = 2 * x2 + i;
                let c = field(
                    ((2 * x + 1) * W / (2 * w)) as i32,
                    ((2 * y + 1) * H / (2 * h)) as i32,
                    b,
                );
                let (m, l) = (i32::from(mul[x]), i32::from(add[x]) * 2);
                let d = i32::from(DITHER[y & 3][x & 3]);
                let q = |v: i32, lost: i32| {
                    ((v + (v >> 8) * m + l + (d << lost)) / 16).clamp(0, 255) >> lost
                };
                *p = ((q(c[0], 3) << 11) | (q(c[1], 2) << 5) | q(c[2], 3)) as u32;
            }
            *word = px[0] | px[1] << 16;
        }
    }
}

/// Paints `b` into `out` (`W` x `H` RGB565, row by row).
pub fn paint(out: &mut [u16], b: Backdrop) {
    rows(b, |y, row| {
        if let Some(to) = out.get_mut(y * W..(y + 1) * W) {
            to.copy_from_slice(row);
        }
    });
}

/// [`paint`] a row at a time, top to bottom, each given to `emit` with its
/// number: the X51v writes them straight into the renderer's picture and
/// never holds the picture in RAM (600 KB).
pub fn rows(b: Backdrop, mut emit: impl FnMut(usize, &[u16; W])) {
    rows_to(b, 0..0, &mut emit);
}

/// [`rows`] but those in `hidden` (the radar's map lies over them): never
/// painted, the others bit for bit as [`rows`] gives them. Painted and
/// thrown away, they were most of the 101 ms the X51v's loop stood still
/// for as Weather's Radar opened (kit 20).
pub fn rows_round(
    b: Backdrop,
    hidden: core::ops::Range<usize>,
    mut emit: impl FnMut(usize, &[u16; W]),
) {
    rows_to(b, hidden, &mut emit);
}

/// [`rows`], one copy in an image however many places paint; out of line,
/// its rows in its own frame, not its caller's (the stack rule).
#[inline(never)]
fn rows_to(b: Backdrop, hidden: core::ops::Range<usize>, emit: &mut dyn FnMut(usize, &[u16; W])) {
    let mut p = Painter::new(b);
    p.hidden = hidden;
    p.bands(BANDS, emit);
}

/// The bands of [`CELL`] rows a backdrop is painted in.
pub const BANDS: usize = GH - 1;

/// A backdrop being painted a few bands at a time, top to bottom: what
/// [`rows`] does in one go, in slices a caller fits between its frames
/// (R547: painted whole inside the frame that opens a window it was 37 ms
/// of that frame; the shell's image paints it ahead while the stylus is
/// still down). Two rows of nodes and the grain's few rows are all it
/// keeps (under 2 KB), and its rows are [`rows`]' rows, bit for bit.
pub struct Painter {
    b: Backdrop,
    gy: usize,
    above: [[i32; 3]; GW],
    grain: Grain,
    /// Rows not painted ([`rows_round`]).
    hidden: core::ops::Range<usize>,
    /// Solid's whole picture: one color, so its dither's four rows of four
    /// pixels, over and over.
    flat: Option<[[u16; 4]; 4]>,
}

/// The kinds of row [`Painter::kind`] counts.
pub const KINDS: usize = 16;

impl Painter {
    /// `b`, nothing painted yet.
    #[must_use]
    pub fn new(b: Backdrop) -> Self {
        let mut above = [[0i32; 3]; GW];
        for (gx, n) in above.iter_mut().enumerate() {
            *n = node(gx, 0, b);
        }
        let flat = (b.style == Style::Solid).then(|| {
            let v = above[0].map(|c| c * CELL as i32);
            let none = ([0i8; CELL], [0i8; CELL]);
            DITHER.map(|d| {
                let mut px = [0u16; CELL];
                let d = d.map(|d| i32::from(d) << 8);
                cell::<false, false>(&mut px, &v, &v, (&none.0, &none.1), &d);
                [px[0], px[1], px[2], px[3]]
            })
        });
        Self {
            b,
            gy: 0,
            above,
            grain: Grain::new(b),
            hidden: 0..0,
            flat,
        }
    }

    /// Its picture when it is one color: row `y`'s pixel `x` is
    /// `[y & 3][x & 3]` of it.
    #[must_use]
    pub const fn flat(&self) -> Option<[[u16; 4]; 4]> {
        self.flat
    }

    /// For a caller that makes a one-color picture ([`Self::flat`]) not
    /// down the screen but a kind of row at a time ([`KINDS`]): the next
    /// kind, painted once this has said it. Not to be mixed with
    /// [`Self::bands`].
    pub const fn kind(&mut self) -> Option<usize> {
        if self.done() {
            return None;
        }
        let k = self.gy / (BANDS / KINDS);
        self.gy += BANDS / KINDS;
        Some(k)
    }

    /// What it paints.
    #[must_use]
    pub const fn backdrop(&self) -> Backdrop {
        self.b
    }

    /// Whether every row has been given.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.gy >= BANDS
    }

    /// The next `n` bands (fewer at the end), each row given to `emit`
    /// with its number.
    pub fn bands(&mut self, n: usize, emit: &mut dyn FnMut(usize, &[u16; W])) {
        let mut below = [[0i32; 3]; GW];
        for _ in 0..n {
            if self.done() {
                return;
            }
            if let Some(four) = &self.flat {
                flat_band(four, self.gy, &self.hidden, emit);
                self.gy += 1;
                continue;
            }
            for (gx, node_below) in below.iter_mut().enumerate() {
                *node_below = node(gx, self.gy + 1, self.b);
            }
            band(
                &self.above,
                &below,
                self.gy,
                &mut self.grain,
                &self.hidden,
                emit,
            );
            self.above = below;
            self.gy += 1;
        }
    }
}

/// Eight rows of one color.
#[inline(never)]
fn flat_band(
    four: &[[u16; 4]; 4],
    gy: usize,
    hidden: &core::ops::Range<usize>,
    emit: &mut dyn FnMut(usize, &[u16; W]),
) {
    let mut row = [0u16; W];
    for y in gy * CELL..(gy + 1) * CELL {
        if !hidden.contains(&y) {
            row.as_chunks_mut().0.fill(four[y & 3]);
            emit(y, &row);
        }
    }
}

const _: () = assert!(BANDS.is_multiple_of(KINDS));

/// The eight rows between two rows of nodes.
// Out of line: its rows are its own frame (no frame of 4 KB, `cargo xtask
// stacks`).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(speed))]
fn band(
    above: &[[i32; 3]; GW],
    below: &[[i32; 3]; GW],
    gy: usize,
    grain: &mut Grain,
    hidden: &core::ops::Range<usize>,
    emit: &mut dyn FnMut(usize, &[u16; W]),
) {
    let mut row = [0u16; W];
    let textured = grain.style.textured();
    // (Metal's strokes only lift the light)
    let scaled = textured && grain.style != Style::Metal;
    let mut mul = [0i8; W];
    let mut add = [0i8; W];
    for cy in 0..CELL {
        let y = gy * CELL + cy;
        if textured {
            // (a hidden row's too: the next row's grain is made from it)
            grain.row(y, &mut mul, &mut add);
        }
        if hidden.contains(&y) {
            continue;
        }
        // Down the cell first: this row's own nodes (x CELL, exact),
        // GW blends a row instead of one a pixel.
        let mut here = [[0i32; 3]; GW];
        for (h, (a, b)) in here.iter_mut().zip(above.iter().zip(below)) {
            for k in 0..3 {
                h[k] = a[k] * (CELL - cy) as i32 + b[k] * cy as i32;
            }
        }
        // Across each cell the colour moves by a constant step: one
        // add a channel a pixel, no multiply and no divide (the X51v
        // paints this when a window opens: 307,200 pixels, and the
        // first version's nine blends a pixel took a frame's budget).
        // Values are x16 (the nodes) x CELL (down) x CELL (across):
        // shifted by 10, the dither's threshold added below the bits
        // kept (8 levels lost for red and blue, 4 for green). A
        // material's texture goes on each pixel before the dither: its
        // light scaled and lifted.
        let d = DITHER[y & 3].map(|d| i32::from(d) << 8);
        let cells = row.as_chunks_mut::<CELL>().0.iter_mut();
        let grains = mul.as_chunks::<CELL>().0.iter().zip(add.as_chunks().0);
        for ((px, ends), g) in cells.zip(here.windows(2)).zip(grains) {
            if scaled {
                cell::<true, true>(px, &ends[0], &ends[1], g, &d);
            } else if textured {
                cell::<false, true>(px, &ends[0], &ends[1], g, &d);
            } else {
                cell::<false, false>(px, &ends[0], &ends[1], g, &d);
            }
        }
        emit(y, &row);
    }
}

/// One cell's eight pixels of a row between its two nodes `a` and `b`,
/// scaled (`M`) and lifted (`L`) by its grain, dithered (`d`: the row's
/// thresholds, x 256).
#[inline(always)]
fn cell<const M: bool, const L: bool>(
    px: &mut [u16; CELL],
    a: &[i32; 3],
    b: &[i32; 3],
    (mul, add): (&[i8; CELL], &[i8; CELL]),
    d: &[i32; 4],
) {
    let (dr, dg, db) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    let n = CELL as i32;
    let (mut r, mut g, mut bl) = (a[0] * n, a[1] * n, a[2] * n);
    let level = |v: i32| (v >> 10).clamp(0, 255) as u32;
    for (cx, px) in px.iter_mut().enumerate() {
        // (green loses two bits where red and blue lose three)
        let t = d[cx & 3];
        let l = if L { i32::from(add[cx]) << 7 } else { 0 };
        let m = i32::from(mul[cx]);
        let lit = |v: i32| if M { v + (v >> 8) * m + l } else { v + l };
        let (cr, cg, cb) = (
            level(lit(r) + 2 * t),
            level(lit(g) + t),
            level(lit(bl) + 2 * t),
        );
        *px = ((cr >> 3) << 11 | (cg >> 2) << 5 | cb >> 3) as u16;
        r += dr;
        g += dg;
        bl += db;
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// [`band`] as it was until 2026-12-16, a pixel at a time, the sum
    /// plainly: what the quick one is held to.
    fn band_plain(
        above: &[[i32; 3]; GW],
        below: &[[i32; 3]; GW],
        gy: usize,
        grain: &mut Grain,
        emit: &mut dyn FnMut(usize, &[u16; W]),
    ) {
        let mut row = [0u16; W];
        let textured = grain.style.textured();
        let mut mul = [0i8; W];
        let mut add = [0i8; W];
        for cy in 0..CELL {
            let y = gy * CELL + cy;
            if textured {
                grain.row(y, &mut mul, &mut add);
            }
            // Down the cell first: this row's own nodes (x CELL, exact),
            // GW blends a row instead of one a pixel.
            let mut here = [[0i32; 3]; GW];
            for (h, (a, b)) in here.iter_mut().zip(above.iter().zip(below)) {
                for k in 0..3 {
                    h[k] = a[k] * (CELL - cy) as i32 + b[k] * cy as i32;
                }
            }
            // Across each cell the colour moves by a constant step: one
            // add a channel a pixel, no multiply and no divide (the X51v
            // paints this when a window opens: 307,200 pixels, and the
            // first version's nine blends a pixel took a frame's budget).
            // Values are x16 (the nodes) x CELL (down) x CELL (across):
            // shifted by 10, the dither's threshold added below the bits
            // kept (8 levels lost for red and blue, 4 for green). A
            // material's texture goes on each pixel before the dither: its
            // light scaled and lifted.
            let dither = &DITHER[y & 3];
            for gx in 0..GW - 1 {
                let (a, b) = (here[gx], here[gx + 1]);
                let step = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let mut v = [a[0] * CELL as i32, a[1] * CELL as i32, a[2] * CELL as i32];
                for (cx, px) in row[gx * CELL..(gx + 1) * CELL].iter_mut().enumerate() {
                    let d = i32::from(dither[cx & 3]);
                    let q =
                        |v: i32, lost: i32| ((v + (d << (lost + 6))) >> 10).clamp(0, 255) >> lost;
                    let c = if textured {
                        let (m, l) = (
                            i32::from(mul[gx * CELL + cx]),
                            i32::from(add[gx * CELL + cx]) << 7,
                        );
                        [
                            v[0] + (v[0] >> 8) * m + l,
                            v[1] + (v[1] >> 8) * m + l,
                            v[2] + (v[2] >> 8) * m + l,
                        ]
                    } else {
                        v
                    };
                    *px = ((q(c[0], 3) << 11) | (q(c[1], 2) << 5) | q(c[2], 3)) as u16;
                    v[0] += step[0];
                    v[1] += step[1];
                    v[2] += step[2];
                }
            }
            emit(y, &row);
        }
    }

    #[test]
    fn the_quick_rows_are_the_plain_ones() {
        for style in Style::ALL {
            for light in [false, true] {
                for (tint, lightness) in [
                    (crate::kit::tint::NOTES, 50),
                    (crate::kit::tint::WEATHER, 0),
                    (0xFFFF_FFFF, 100),
                ] {
                    let b = Backdrop {
                        tint,
                        light,
                        style,
                        lightness,
                        streaks: 50,
                    };
                    let (mut quick, mut plain) = (Painter::new(b), Painter::new(b));
                    for gy in 0..BANDS {
                        let mut rows = Vec::new();
                        quick.bands(1, &mut |_, r| rows.push(*r));
                        let mut below = [[0i32; 3]; GW];
                        for (gx, n) in below.iter_mut().enumerate() {
                            *n = node(gx, gy + 1, b);
                        }
                        let mut want = Vec::new();
                        band_plain(&plain.above, &below, gy, &mut plain.grain, &mut |_, r| {
                            want.push(*r);
                        });
                        plain.above = below;
                        assert!(rows == want, "{style:?}, light {light}, band {gy}");
                    }
                }
            }
        }
    }

    /// Metal's strokes as the plain sum of the 41 numbers round each pixel.
    #[test]
    fn metals_strokes_are_the_plain_sums() {
        for (light, k) in [(false, 61), (true, 30)] {
            let mut g = Grain::new(Backdrop {
                tint: 0xFF80_8080,
                light,
                style: Style::Metal,
                lightness: 50,
                streaks: 50,
            });
            let (mut mul, mut add) = ([1i8; W], [0i8; W]);
            for y in [0, 1, 77, 639] {
                g.row(y, &mut mul, &mut add);
                assert_eq!(mul, [0; W]);
                for (x, &a) in add.iter().enumerate() {
                    let sum: i32 = (-20..=20).map(|d| noise(x as i32 + d, y as i32, 7)).sum();
                    assert_eq!(i32::from(a), ((sum * k) >> 10).clamp(-127, 127), "{x} {y}");
                }
            }
        }
    }

    #[test]
    fn round_a_map_its_rows_are_the_whole_backdrops() {
        for style in Style::ALL {
            for light in [false, true] {
                let b = Backdrop {
                    style,
                    light,
                    tint: crate::kit::tint::NOTES,
                    lightness: 70,
                    streaks: 50,
                };
                let mut whole = vec![0u16; W * H];
                paint(&mut whole, b);
                let mut n = 0;
                rows_round(b, 70..532, |y, row| {
                    assert!(!(70..532).contains(&y), "{style:?}: row {y}");
                    assert!(row[..] == whole[y * W..(y + 1) * W], "{style:?}: row {y}");
                    n += 1;
                });
                assert_eq!(n, H - 462);
            }
        }
    }

    /// Solid is one color at every Lightness and in both looks: its four
    /// rows are the whole picture, and its kinds are counted once each.
    #[test]
    fn solid_is_four_rows_over_and_over_and_no_other_style_is() {
        for style in Style::ALL {
            for (light, lightness) in [(false, 50), (true, 50), (false, 0), (true, 100)] {
                let b = Backdrop {
                    tint: crate::kit::tint::WEATHER,
                    light,
                    style,
                    lightness,
                    streaks: 50,
                };
                let mut p = Painter::new(b);
                let Some(four) = p.flat() else {
                    assert_ne!(style, Style::Solid);
                    continue;
                };
                assert_eq!(style, Style::Solid);
                let (mut above, mut grain) = (p.above, Grain::new(b));
                for gy in 0..BANDS {
                    let mut below = [[0i32; 3]; GW];
                    for (gx, n) in below.iter_mut().enumerate() {
                        *n = node(gx, gy + 1, b);
                    }
                    band_plain(&above, &below, gy, &mut grain, &mut |y, r| {
                        assert!(r.iter().enumerate().all(|(x, c)| *c == four[y & 3][x & 3]));
                    });
                    above = below;
                }
                let kinds: Vec<usize> = core::iter::from_fn(|| p.kind()).collect();
                assert!(kinds.iter().copied().eq(0..KINDS) && p.done());
            }
        }
    }

    #[test]
    fn painted_in_slices_it_is_the_same_picture_row_for_row() {
        // R547: the image paints a backdrop a few bands at a time before
        // the window opens. Every style (the grained ones keep rows from
        // band to band), both looks, slices of 1, 7 and 10 bands.
        for style in Style::ALL {
            for light in [false, true] {
                let b = Backdrop {
                    tint: crate::kit::tint::NOTES,
                    light,
                    style,
                    lightness: 70,
                    streaks: 50,
                };
                let mut whole = vec![0u16; W * H];
                paint(&mut whole, b);
                for step in [1, 7, 10] {
                    let mut got = vec![0u16; W * H];
                    let mut rows = 0;
                    let mut p = Painter::new(b);
                    assert_eq!(p.backdrop(), b);
                    while !p.done() {
                        p.bands(step, &mut |y, row| {
                            assert_eq!(y, rows, "rows in order");
                            got[y * W..(y + 1) * W].copy_from_slice(row);
                            rows += 1;
                        });
                    }
                    assert_eq!(rows, H);
                    assert!(
                        got == whole,
                        "{style:?}, light {light}, {step} bands a slice"
                    );
                    // Done: nothing more is given.
                    p.bands(step, &mut |_, _| panic!("a row after the last"));
                }
            }
        }
    }

    const TINTS: [Argb; 6] = [
        crate::kit::tint::CALENDAR,
        crate::kit::tint::CONTACTS,
        crate::kit::tint::TASKS,
        crate::kit::tint::NOTES,
        crate::kit::tint::CALCULATOR,
        crate::kit::tint::WEATHER,
    ];

    fn lum(p: u16) -> i32 {
        let (r, g, b) = (
            i32::from(p >> 11) << 3,
            i32::from((p >> 5) & 0x3F) << 2,
            i32::from(p & 0x1F) << 3,
        );
        (r * 2 + g * 5 + b) / 8
    }

    fn painted(tint: Argb, light: bool, style: Style) -> Vec<u16> {
        let mut px = vec![0u16; W * H];
        paint(
            &mut px,
            Backdrop {
                tint,
                light,
                style,
                lightness: LIGHTNESS,
                streaks: 50,
            },
        );
        px
    }

    #[test]
    fn the_default_is_soft_ribbons_and_every_style_has_its_name() {
        assert_eq!(Style::default(), Style::SoftRibbons);
        assert_eq!(Style::ALL[1], Style::SoftRibbons);
        assert_eq!(Backdrop::of(1, true).style, Style::SoftRibbons);
        for (n, s) in Style::ALL.iter().enumerate() {
            assert_eq!(*s as usize, n);
            assert_eq!(Style::of(n as u8), Some(*s));
            assert!(!Style::NAMES[n].is_empty());
        }
        assert_eq!(Style::of(10), None);
        assert_eq!(Style::of(255), None);
    }

    #[test]
    fn the_dark_backdrop_is_lit_at_the_top_and_deep_at_the_foot() {
        let px = painted(0xFFD9_907E, false, Style::SoftRibbons);
        let mean = |y0: usize| {
            px[y0 * W..(y0 + 40) * W]
                .iter()
                .map(|&p| lum(p))
                .sum::<i32>()
                / (40 * W) as i32
        };
        assert!(mean(40) > mean(560) + 12, "{} {}", mean(40), mean(560));
    }

    #[test]
    fn every_dark_style_stays_dark_enough_for_white_words_on_glass() {
        // The look's 4.5:1 anywhere, in every app's colour: no patch of
        // the screen (16 x 16, a letter's size: a material's single grains
        // are finer than a letter's strokes) past 120 of 255 (the
        // brightest: Silk's first fold in Notes' yellow, 120).
        for style in Style::ALL {
            for tint in TINTS {
                let px = painted(tint, false, style);
                for by in 0..H / 16 {
                    for bx in 0..W / 16 {
                        let mut sum = 0;
                        for y in by * 16..by * 16 + 16 {
                            for x in bx * 16..bx * 16 + 16 {
                                sum += lum(px[y * W + x]);
                            }
                        }
                        assert!(sum / 256 <= 120, "{style:?} {tint:08X} ({bx}, {by})");
                    }
                }
            }
        }
    }

    #[test]
    fn every_light_style_stays_light_and_never_glares() {
        for style in Style::ALL {
            for tint in TINTS {
                let px = painted(tint, true, style);
                let (lo, hi) = px
                    .iter()
                    .map(|&p| lum(p))
                    .fold((255, 0), |(lo, hi), l| (lo.min(l), hi.max(l)));
                assert!(lo > 96 && hi < 232, "{style:?} {tint:08X}: {lo} to {hi}");
            }
        }
    }

    #[test]
    fn neighbours_never_jump_so_gradients_do_not_band() {
        // Dithered 16-bit: a pixel and its neighbour (across and down)
        // differ by at most the dither's step plus one level of slope, in
        // every channel, in every style that is light alone.
        for style in Style::ALL.into_iter().filter(|s| !s.textured()) {
            for (tint, light) in [(0xFF74_9DD3u32, false), (0xFFD2_B37B, true)] {
                let px = painted(tint, light, style);
                for y in 1..H {
                    for x in 1..W {
                        let b = px[y * W + x];
                        for a in [px[y * W + x - 1], px[(y - 1) * W + x]] {
                            let step = |sh: u32, m: u16| {
                                (i32::from((a >> sh) & m) - i32::from((b >> sh) & m)).abs()
                            };
                            assert!(
                                step(11, 31) <= 2 && step(5, 63) <= 2 && step(0, 31) <= 2,
                                "{style:?} ({x}, {y})"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_in_a_style_is_finer_than_the_grid() {
        // The beads' class (the first backdrop's thin ribbon cores, 7 to
        // 11 pixels wide on a grid of 8, were 13.5 levels out and wobbled
        // along the ridge): the light worked out at every pixel is within
        // three levels of the light spread from the nodes (whole-number
        // rounding is most of that), everywhere, in
        // every style and colour.
        for style in Style::ALL {
            for light in [false, true] {
                for tint in TINTS {
                    for lightness in [0, LIGHTNESS, 100] {
                        let b = Backdrop {
                            tint,
                            light,
                            style,
                            lightness,
                            streaks: 50,
                        };
                        let mut worst = 0;
                        for gy in 0..GH - 1 {
                            for gx in 0..GW - 1 {
                                let n = |dx: usize, dy: usize| node(gx + dx, gy + dy, b);
                                let (x, y) = (gx * CELL + CELL / 2, gy * CELL + CELL / 2);
                                let exact = field(x as i32, y as i32, b);
                                for (k, e) in exact.iter().enumerate() {
                                    let spread =
                                        (n(0, 0)[k] + n(1, 0)[k] + n(0, 1)[k] + n(1, 1)[k]) / 4;
                                    worst = worst.max((spread - e).abs());
                                }
                            }
                        }
                        assert!(
                            worst <= 3 * 16 * b.exposure().max(256) / 256,
                            "{style:?} {tint:08X} {light} at {lightness}: {worst}/16"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_materials_grain_is_fine_and_even() {
        // A texture, never a shape: the mean of any 32 x 32 block is
        // within a few levels of the same block without the grain's sign
        // (its neighbours), and no pixel is a step of more than a quarter
        // of the range from the one beside it.
        for style in Style::ALL.into_iter().filter(|s| s.textured()) {
            for light in [false, true] {
                let px = painted(0xFF74_9DD3, light, style);
                for y in 0..H {
                    for x in 1..W {
                        let d = (lum(px[y * W + x]) - lum(px[y * W + x - 1])).abs();
                        assert!(d < 64, "{style:?} {light} ({x}, {y}): {d}");
                    }
                }
                let block = |bx: usize, by: usize| {
                    let mut s = 0;
                    for y in by * 32..by * 32 + 32 {
                        for x in bx * 32..bx * 32 + 32 {
                            s += lum(px[y * W + x]);
                        }
                    }
                    s / 1024
                };
                for by in 0..H / 32 {
                    for bx in 1..W / 32 {
                        let d = (block(bx, by) - block(bx - 1, by)).abs();
                        assert!(d <= 8, "{style:?} {light} block ({bx}, {by}): {d}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_sine_and_the_root_are_right() {
        for p in (-70_000..140_000).step_by(37) {
            let want = (f64::from(p) / 65536.0 * core::f64::consts::TAU).sin() * 4096.0;
            assert!((f64::from(sin(p)) - want).abs() < 8.0, "{p}");
        }
        for n in (1..1 << 20).step_by(997).chain([1, 2, 3, 4, 1 << 20]) {
            let r = sqrt(n);
            assert!(r * r <= n && (r + 1) * (r + 1) > n, "{n}: {r}");
        }
    }

    /// R567: the whole picture lighter or darker with its own light and
    /// shade kept. Every style, look and colour: the mean rises with the
    /// slider; away from the knees each 16-pixel patch is the drawn one
    /// times the exposure (so their ratios, the contrast, are kept); at
    /// both ends the looks' limits hold (a white title's 3:1 on the dark
    /// look, the light look neither glaring nor murky); 50 is the style
    /// exactly as drawn. R1016 (os-slim kit): the light look at Lightness
    /// 0, every style and tint, under 62% of its light as drawn (it was
    /// ~70%), and still over 40% (a light look).
    #[test]
    fn the_light_look_goes_darker_at_lightness_0() {
        let mean = |b: Backdrop| {
            let mut px = vec![0u16; W * H];
            paint(&mut px, b);
            px.iter().map(|&p| lum(p)).sum::<i32>() / px.len() as i32
        };
        for style in Style::ALL {
            for tint in TINTS {
                let b = |lightness| Backdrop {
                    tint,
                    light: true,
                    style,
                    lightness,
                    streaks: 50,
                };
                let (dark, drawn) = (mean(b(0)), mean(b(LIGHTNESS)));
                assert!(
                    dark * 100 < drawn * 62 && dark * 100 > drawn * 40,
                    "{style:?} {tint:08X}: {dark} at 0 of {drawn} as drawn"
                );
            }
        }
    }

    #[test]
    fn lightness_moves_the_whole_picture_and_keeps_its_contrast() {
        let patches = |b: Backdrop| {
            let mut px = vec![0u16; W * H];
            paint(&mut px, b);
            // Each patch's mean light, and its palest and darkest channel
            // (where the knees act).
            let mut out = Vec::new();
            for by in 0..H / 16 {
                for bx in 0..W / 16 {
                    let (mut sum, mut hi, mut lo) = (0, 0, 255);
                    for y in by * 16..by * 16 + 16 {
                        for x in bx * 16..bx * 16 + 16 {
                            let p = px[y * W + x];
                            sum += lum(p);
                            let ch = [
                                i32::from(p >> 11) << 3,
                                i32::from((p >> 5) & 0x3F) << 2,
                                i32::from(p & 0x1F) << 3,
                            ];
                            hi = ch.into_iter().fold(hi, i32::max);
                            lo = ch.into_iter().fold(lo, i32::min);
                        }
                    }
                    out.push((sum / 256, hi, lo));
                }
            }
            out
        };
        let mean = |p: &[(i32, i32, i32)]| p.iter().map(|p| p.0).sum::<i32>() / p.len() as i32;
        for style in Style::ALL {
            for light in [false, true] {
                for tint in TINTS {
                    let b = |lightness: u8| Backdrop {
                        tint,
                        light,
                        style,
                        lightness,
                        streaks: 50,
                    };
                    let at = |l: u8| patches(b(l));
                    let mid = at(LIGHTNESS);
                    let means: Vec<i32> = [0, 25, 50, 75, 100]
                        .iter()
                        .map(|&l| if l == 50 { mean(&mid) } else { mean(&at(l)) })
                        .collect();
                    assert!(
                        means.windows(2).all(|w| w[0] < w[1]),
                        "{style:?} {tint:08X} {light}: {means:?}"
                    );
                    // Ratios kept: a patch well inside the knees is the
                    // drawn one times the exposure, within the dither's
                    // and the grain's rounding.
                    for l in [20u8, 80] {
                        let m = b(l).exposure();
                        let got = at(l);
                        let (lo, hi) = if light {
                            (LIGHT_KNEE_LO / 16, LIGHT_KNEE_HI / 16)
                        } else {
                            (0, DARK_KNEE_HI / 16)
                        };
                        for (k, (&(d, dh, dl), &(g, ..))) in mid.iter().zip(&got).enumerate() {
                            let want = d * m / 256;
                            let (top, bottom) = (dh.max(dh * m / 256), dl.min(dl * m / 256));
                            if bottom > lo + 4 && top < hi - 4 {
                                assert!(
                                    (g - want).abs() <= 3,
                                    "{style:?} {tint:08X} {light} at {l}, patch {k}: {d} -> {g}, not {want}"
                                );
                            }
                        }
                    }
                    let (low, high) = (at(0), at(100));
                    if light {
                        assert!(
                            low.iter().all(|p| p.0 > 48) && high.iter().all(|p| p.0 < 236),
                            "{style:?} {tint:08X}: {:?} .. {:?}",
                            low.iter().map(|p| p.0).min(),
                            high.iter().map(|p| p.0).max()
                        );
                    } else {
                        assert!(
                            high.iter().all(|p| p.0 <= 147),
                            "{style:?} {tint:08X}: {:?}",
                            high.iter().map(|p| p.0).max()
                        );
                    }
                }
            }
        }
        // 50 is no change at all: the knees bend only a change.
        for v in (0..4096).step_by(7) {
            for light in [false, true] {
                assert_eq!(knee(v, v, light), v);
            }
        }
    }

    #[test]
    fn the_quick_tile_is_the_exact_one_within_a_step() {
        // R744: every style, both looks, dark to light in three colors:
        // the tile drawn between every fourth pixel's light is the one
        // asked at every pixel, a step of the 5- or 6-bit channel at
        // most, and nearly everywhere the same.
        let (w, h) = (76, 100);
        let (mut worst, mut off, mut all) = (0i32, 0u32, 0u32);
        for style in Style::ALL {
            let was = (worst, off, all);
            (worst, off, all) = (0, 0, 0);
            for light in [false, true] {
                for (lightness, tint) in [(0, TINTS[0]), (LIGHTNESS, TINTS[2]), (100, TINTS[4])] {
                    {
                        let b = Backdrop {
                            tint,
                            light,
                            style,
                            lightness,
                            streaks: 50,
                        };
                        let mut quick = vec![0u32; w / 2 * h];
                        let mut exact = vec![0u32; w / 2 * h];
                        thumb(b, w, h, &mut quick);
                        thumb_exact(b, w, h, &mut exact);
                        for (q, e) in quick.iter().zip(&exact) {
                            for half in [0, 16] {
                                let (q, e) = ((q >> half) as u16, (e >> half) as u16);
                                for (shift, mask) in [(11, 31), (5, 63), (0, 31)] {
                                    let d =
                                        i32::from(q >> shift & mask) - i32::from(e >> shift & mask);
                                    worst = worst.max(d.abs());
                                    off += u32::from(d != 0);
                                    all += 1;
                                }
                            }
                        }
                    }
                }
            }
            std::println!("{style:?}: worst {worst}, {off} of {all}");
            (worst, off, all) = (worst.max(was.0), off + was.1, all + was.2);
        }
        std::println!("worst {worst}, {off} of {all} channels differ");
        assert!(worst <= 1, "a channel {worst} steps off");
        assert!(off * 25 < all, "{off} of {all} channels differ");
    }

    #[test]
    fn a_small_picture_is_the_big_one_shrunk() {
        // Each of a tile's pixels is the screen's light at its place,
        // within the dither's step (and a material's grain).
        for style in Style::ALL {
            let b = Backdrop {
                tint: TINTS[2],
                light: false,
                style,
                lightness: LIGHTNESS,
                streaks: 50,
            };
            let big = painted(b.tint, b.light, style);
            let (w, h) = (76, 100);
            let mut small = vec![0u32; w / 2 * h];
            thumb(b, w, h, &mut small);
            let slack = if style.textured() { 6 } else { 2 };
            for y in 0..h {
                for x in 0..w {
                    let p = big[((2 * y + 1) * H / (2 * h)) * W + (2 * x + 1) * W / (2 * w)];
                    let s = (small[y * (w / 2) + x / 2] >> (16 * (x & 1))) as u16;
                    let d = i32::from(p >> 11) - i32::from(s >> 11);
                    assert!(d.abs() <= slack, "{style:?} ({x}, {y}): {d}");
                }
            }
        }
    }

    /// `RP_AURORA_DUMP=<dir>`: writes each style in both looks (Calendar's
    /// colour), and Soft ribbons in each app's, as PPM files there (for
    /// the eye).
    #[test]
    fn dump_for_the_eye() {
        let Some(dir) = std::env::var("RP_AURORA_DUMP")
            .ok()
            .filter(|d| !d.is_empty())
        else {
            return;
        };
        let write = |name: &str, tint: Argb, light: bool, style: Style| {
            let px = painted(tint, light, style);
            let mut out = std::format!("P6\n{W} {H}\n255\n").into_bytes();
            for p in px {
                out.extend_from_slice(&[
                    ((p >> 11) << 3) as u8,
                    (((p >> 5) & 0x3F) << 2) as u8,
                    ((p & 0x1F) << 3) as u8,
                ]);
            }
            let look = if light { "light" } else { "dark" };
            std::fs::write(std::format!("{dir}/aurora-{name}-{look}.ppm"), out).unwrap();
        };
        for (name, tint) in [
            "calendar",
            "contacts",
            "tasks",
            "notes",
            "calculator",
            "weather",
        ]
        .into_iter()
        .zip(TINTS)
        {
            for light in [false, true] {
                write(name, tint, light, Style::SoftRibbons);
            }
        }
        for (n, style) in Style::ALL.into_iter().enumerate() {
            for light in [false, true] {
                write(&std::format!("style{:02}", n + 1), TINTS[0], light, style);
            }
        }
    }

    #[test]
    fn each_tint_and_style_has_its_own_and_the_same_the_same() {
        let a = painted(0xFFD9_907E, false, Style::SoftRibbons);
        assert_ne!(a, painted(0xFF74_B1A7, false, Style::SoftRibbons));
        assert_eq!(a, painted(0xFFD9_907E, false, Style::SoftRibbons));
        let all: Vec<_> = Style::ALL
            .into_iter()
            .map(|s| painted(0xFFD9_907E, false, s))
            .collect();
        for i in 0..all.len() {
            for j in 0..i {
                assert_ne!(all[i], all[j], "styles {i} and {j}");
            }
        }
    }
}

#[cfg(test)]
mod cost_probe {
    #[test]
    #[ignore = "a timing probe, run by hand"]
    fn tile_against_paint() {
        extern crate std;
        use super::*;
        let mut worst = (0.0f64, Style::ALL[0]);
        for style in Style::ALL {
            let b = Backdrop {
                tint: crate::kit::tint::NOTES,
                light: false,
                style,
                lightness: 70,
                streaks: 50,
            };
            let mut full = std::vec![0u16; W * H];
            let mut tile = std::vec![0u32; 38 * 100];
            let t = std::time::Instant::now();
            for _ in 0..20 {
                paint(&mut full, b);
            }
            let p = t.elapsed() / 20;
            let t = std::time::Instant::now();
            for _ in 0..200 {
                thumb(b, 76, 100, &mut tile);
            }
            let q = t.elapsed() / 200;
            let r = q.as_secs_f64() / p.as_secs_f64();
            std::println!("{style:?}: paint {p:?} tile {q:?} ratio {r:.3}");
            if r > worst.0 {
                worst = (r, style);
            }
        }
        std::println!("worst {worst:?}");
    }
}
