//! The living sky behind the Today screen's weather picture, to try (W6 in
//! docs/design/weather-flows.md, "decided for v1": the clouds drift at the
//! forecast's wind speed and direction, rain or snow falls at its strength;
//! ui.md's signature idea 2; the ask of 2026-11-01 to see it on the X51v).
//! [`LIVING_SKY`] off reverts to the still picture.
//!
//! Iterate (rule 0): phone weather apps play a canned video loop per
//! condition (megabytes of frames, the same rain whatever the forecast
//! says); ui.md planned it on the 3D core's compositor, which isn't built
//! yet. Ours is computed from the forecast itself each frame and costs
//! almost nothing: the drops, flakes and cloud puffs are the glyphs of a
//! small font made by the build ([`SKY`]), because text is what the 2D
//! engine blends over what is under it (a fill sets the layer) and its
//! masks stay on the GPU once uploaded, one colour, one atlas. A frame is a
//! dozen text runs, ~10 a second, only while the forecast is a real one
//! (never the sample's: nothing pretends).

use rp_app::Program;
use rp_draw::{Argb, Cmd, Font, Frame, Glyph, Rect};

use super::{Screen, Shell, skyrest};

/// Off: the Today picture stands still (the user may revert, 2026-11-01).
pub const LIVING_SKY: bool = true;

/// How often the sky moves (ms), on its own grid (R777): 30 a second
/// (Claude's call: clouds move a whole pixel a few steps apart, so 60 would
/// draw the same frame half the time at twice the CPU, against the battery
/// rule; rain and snow are the heavy animations the floor is for). The floor
/// for anything that moves (the first build's 80 ms, ui.md's 10-15 Hz,
/// measured ~10 fps on the X51v and read as ~5). A step cost ~4 ms of CPU on
/// the X51v (the run of 2026-11-01): ~12% at 30 a second.
pub const STEP_MS: u32 = 33;

/// Where the sky moves: the whole weather panel, under its words and its
/// picture (the first try kept to the picture's box, which the picture all
/// but covers: testing showed only a smudge or two). Inside the card's
/// rim, taken from the card itself (a fixed copy stayed where the card was
/// before it moved down 27 px: the run, 2026-11-01).
pub(crate) const AREA: Rect = Rect::new(
    crate::HERO.x + 1,
    crate::HERO.y + 1,
    crate::HERO.w - 2,
    crate::HERO.h - 2,
);
const FALL: Rect = AREA;

/// The sky's colours, one a frame (its glyphs' coverage gives each its
/// strength), chosen for each look and left alone by the light look's
/// mapping ([`is_ink`]): mapped like text, rain and snow came out black on
/// the white glass (2026-11-01). Dark look: pale blue rain, white snow;
/// light look: a deep blue rain, a steel blue snow, slate clouds, dark on
/// its light glass (runs, 2026-11-01 in light, with white snow and clouds
/// and with blue-grey ones).
const RAIN_DARK: Argb = 0xFFB4_D2F2;
const SNOW_DARK: Argb = 0xFFF6_FAFF;
const RAIN_LIGHT: Argb = 0xFF24_5C9E;
const SNOW_LIGHT: Argb = 0xFF6E_90C0;
/// The clouds: near white by night, a dark grey on the light glass (a mid
/// grey, 2026-11-01).
const CLOUD_DARK: Argb = 0xFFE4_ECF6;
const CLOUD_LIGHT: Argb = 0xFF56_5A60;

/// Whether `c` is one of the sky's colours (the light look keeps them).
#[must_use]
pub const fn is_ink(c: Argb) -> bool {
    matches!(
        c,
        RAIN_DARK | SNOW_DARK | RAIN_LIGHT | SNOW_LIGHT | CLOUD_DARK | CLOUD_LIGHT
    ) || {
        // (a large cloud's, at any thickness)
        let c = c & 0x00FF_FFFF;
        let [[a, b], [d, e]] = LARGE_INKS;
        c == a || c == b || c == d || c == e
    }
}

/// The large clouds' shade and light (RGB), for the dark look and the light:
/// the ones the pick was drawn in (R1274). The light look's light is a hair
/// off white, so no word's white is taken for it.
const LARGE_INKS: [[Argb; 2]; 2] = [[0x34_3C4C, 0xC4_CEDE], [0x78_808E, 0xFE_FFFE]];
/// How thick, of the engine's 15 steps, at most: above, and behind the
/// small words, where a cloud is thinner so they read; each look's.
const THICK: [[u8; 2]; 2] = [[12, 9], [14, 11]];

/// A raindrop: a 2 x 14 streak, faint at its top.
const DROP_W: usize = 2;
const DROP_H: usize = 14;
const fn drop_cover() -> [u8; DROP_W * DROP_H] {
    let mut c = [0u8; DROP_W * DROP_H];
    let mut y = 0;
    while y < DROP_H {
        let a = (40 + 170 * y / (DROP_H - 1)) as u8;
        c[y * DROP_W] = a;
        c[y * DROP_W + 1] = a / 2;
        y += 1;
    }
    c
}

/// A snowflake: a soft dot, 6 across.
const FLAKE: usize = 6;
const fn flake_cover() -> [u8; FLAKE * FLAKE] {
    let mut c = [0u8; FLAKE * FLAKE];
    let mut i = 0;
    while i < FLAKE * FLAKE {
        let (x, y) = ((i % FLAKE) as i32 * 2 - 5, (i / FLAKE) as i32 * 2 - 5);
        let d = x * x + y * y;
        c[i] = if d >= 36 {
            0
        } else {
            (235 - d * 235 / 36) as u8
        };
        i += 1;
    }
    c
}

/// The clouds: eight whole clouds, four long and four small or double (2026-11-01; earlier: one
/// whole cloud, clouds built of puffs), soft uneven masses with wispy edges lit from above, made
/// offline by tools/shell-assets/sky_cloud.py (fractal noise bent by noise in soft envelopes) to
/// sit with VClouds' realistic pictures. They never fade: each drifts in under one edge of the
/// weather panel and out under the other, as clouds cross a window (fades by glyph strength
/// stepped).
const BIG: (usize, usize) = (128, 40);
const SMALL: (usize, usize) = (80, 32);
const SHAPES: usize = 8;
/// The clouds' covers end to end, the four long then the four small, as
/// `sky-cloud.alpha` holds them (30,720 B).
pub const CLOUD_BYTES: usize = 4 * BIG.0 * BIG.1 + 4 * SMALL.0 * SMALL.1;
/// The long clouds' covers as one plane (four 128 x 40 masks, one under
/// the other) and the small ones' (four 80 x 32), for packing.
pub const CLOUD_PLANES: [(usize, usize); 2] = [(BIG.0, 4 * BIG.1), (SMALL.0, 4 * SMALL.1)];

/// The covers built in, off the X51v (the PC's tests and tools). The X51v's
/// image carries them packed and unpacks them into the RAM pool at start
/// ([`cloud_glyphs`], [`clouds_font`], `Shell::set_clouds`;
/// docs/research/os-slim-2026-12-21.md F7: 30,720 B raw in the image was
/// both loaded bytes and the image's span, Game Mode's line).
#[cfg(not(target_os = "none"))]
static CLOUD_ALL: [u8; CLOUD_BYTES] = *include_bytes!("sky-cloud.alpha");

/// The large clouds (R1274, the pick): each its width and height. Their
/// masks lie end to end, a cloud's cover and then its light, made by
/// `tools/shell-assets/sky_cloud_3d.py bake`.
///
/// Iterate, don't imitate (rule 0): weather apps loop a video, the same
/// clouds in the same places every few seconds; a game draws a lit volume
/// with a shader, which the 2700G hasn't got. Ours are lit in 3D on the PC
/// and kept as two masks, the shade and the light on it, so the engine
/// draws depth with the blend it has. One mask is two shapes ([`MIRROR`]),
/// and [`COMING`] brings no two together twice in a round.
const LARGE: [(usize, usize); 7] = [
    (141, 51),
    (137, 54),
    (145, 45),
    (124, 43),
    (139, 38),
    (113, 45),
    (133, 41),
];
/// The widest: a mask reaches at most 128 px left of its pen, and
/// [`AREA`] is 17 px in, so none may be over 145.
const LARGE_W: i64 = 145;
/// The large clouds' masks as planes, for packing.
pub const LARGE_PLANES: [(usize, usize); LARGE.len()] = {
    let mut p = LARGE;
    let mut k = 0;
    while k < p.len() {
        p[k].1 *= 2;
        k += 1;
    }
    p
};
/// Their bytes.
pub const LARGE_BYTES: usize = {
    let (mut n, mut k) = (0, 0);
    while k < LARGE.len() {
        n += 2 * LARGE[k].0 * LARGE[k].1;
        k += 1;
    }
    n
};
/// A font a cloud and one its mirror, so that the engine's memory gives a
/// cloud back whole once it has left, and a recording holds only those
/// seen.
pub const LARGE_FONTS: usize = 2 * LARGE.len();
/// Such a font's glyphs: the four quarters of its cover, then of its light.
pub type LargeGlyphs = [[Glyph; 2 * QUARTERS]; LARGE_FONTS];
/// The large clouds' fonts.
pub type Large = [Font; LARGE_FONTS];
/// [`Font::first`] of a large cloud's.
const LARGE_FIRST: u8 = 2;

/// The order the large ones come in: every two that can follow each other
/// do so once in the round, and no three in a row have one twice.
const COMING: [u8; 42] = [
    0, 1, 4, 0, 5, 3, 1, 2, 3, 0, 4, 1, 3, 6, 2, 1, 5, 4, 3, 2, 5, 0, 3, 4, 5, 1, 6, 5, 2, 0, 6, 1,
    0, 2, 4, 6, 3, 5, 6, 4, 2, 6,
];

#[cfg(not(target_os = "none"))]
static LARGE_ALL: [u8; LARGE_BYTES] = *include_bytes!("sky-large.alpha");
#[cfg(not(target_os = "none"))]
static LARGE_GLYPHS: LargeGlyphs = large_glyphs(&LARGE_ALL);
#[cfg(not(target_os = "none"))]
static LARGE_CLOUDS: Large = large_fonts(&LARGE_GLYPHS);

/// Glyph `q` (a quarter; from 4 on, the light's) of large font `k`, its
/// mask in `all`.
const fn large_glyph(all: &'static [u8], k: usize, q: usize) -> Glyph {
    let (w, h) = LARGE[k / 2];
    let (mut at, mut i) = (0, 0);
    while i < k / 2 {
        at += 2 * LARGE[i].0 * LARGE[i].1;
        i += 1;
    }
    let cover: &'static [u8] = if all.is_empty() {
        all
    } else {
        let (_, from) = all.split_at(at + q / QUARTERS * w * h);
        from.split_at(w * h).0
    };
    let sub = (q % QUARTERS) as u8;
    Glyph {
        w: (w + (sub > 0) as usize) as u8,
        h: h as u8,
        // its pen its right edge, or as near it as a byte holds
        left: if w > 128 { -128 } else { -(w as i16) as i8 },
        top: (h / 2) as i8,
        advance: 0,
        cover,
        sub: if k % 2 == 1 {
            sub | rp_draw::MIRROR
        } else {
            sub
        },
    }
}

/// The large clouds' glyphs of the masks `all`.
#[must_use]
pub const fn large_glyphs(all: &'static [u8; LARGE_BYTES]) -> LargeGlyphs {
    let mut g = [[space(0); 2 * QUARTERS]; LARGE_FONTS];
    let mut n = 0;
    while n < LARGE_FONTS * 2 * QUARTERS {
        let (k, q) = (n / (2 * QUARTERS), n % (2 * QUARTERS));
        g[k][q] = large_glyph(all, k, q);
        n += 1;
    }
    g
}

const fn large_font(glyphs: &'static [Glyph]) -> Font {
    Font {
        line: 60,
        ascent: 30,
        first: LARGE_FIRST,
        glyphs,
        glow: None,
        glows: false,
        more: None,
    }
}

/// The fonts of `glyphs` ([`large_glyphs`]).
#[must_use]
pub const fn large_fonts(glyphs: &'static LargeGlyphs) -> Large {
    let mut f = [const { large_font(&[]) }; LARGE_FONTS];
    let mut k = 0;
    while k < LARGE_FONTS {
        f[k].glyphs = &glyphs[k];
        k += 1;
    }
    f
}

/// The large clouds a shell starts with: none on the X51v until its image
/// has unpacked them ([`Shell::set_large_clouds`]).
pub(crate) const fn start_large() -> Option<&'static Large> {
    #[cfg(not(target_os = "none"))]
    {
        Some(&LARGE_CLOUDS)
    }
    #[cfg(target_os = "none")]
    {
        None
    }
}

/// The card's sides a cloud thins over, in pixels: whole 8s, a word of the
/// strip's picture each.
///
/// Iterate, don't imitate (rule 0): a phone draws the layer apart and
/// masks it, a screen more to blend. The first try here was strips of the
/// cloud's own glyph at six strengths: the 2D engine keeps a glyph once a
/// strength, up to six more copies of every shape. Now the last pixels are
/// a small picture of their own, the cloud's coverage thinned pixel by pixel
/// (`Cmd::Cover`, four bits each: under 700 bytes), made as the cloud
/// moves; no glyph more is kept.
const EDGE: u16 = 24;
/// A strip's picture: as tall as the tallest cloud.
pub const EDGE_PIC: (u16, u16) = (EDGE / 8, 54);
/// How many there are: three clouds at a side, each its shade and its light.
pub const EDGES: usize = 6;
const _: () = {
    let mut k = 0;
    while k < LARGE.len() {
        assert!(LARGE[k].1 <= EDGE_PIC.1 as usize);
        k += 1;
    }
    assert!(BIG.1 <= EDGE_PIC.1 as usize && SMALL.1 <= EDGE_PIC.1 as usize);
};

/// The strips' pictures, each by what it shows ([`Strip::key`]).
pub(crate) type Edges = [core::cell::Cell<Option<(u32, rp_draw::pics::Pic)>>; EDGES];
pub(crate) const fn no_edges() -> Edges {
    [const { core::cell::Cell::new(None) }; EDGES]
}

/// A cloud's glyph at one of the card's sides.
struct Strip<'a> {
    g: &'a Glyph,
    /// Which it is, of all the clouds' (its font and glyph).
    name: u16,
    /// Its first column, from the strip's.
    from: i32,
    right: bool,
    /// Of 15 steps.
    thick: u8,
}

impl Strip<'_> {
    const fn key(&self) -> u32 {
        (self.name as u32) << 16
            | (self.right as u32) << 15
            | (self.thick as u32) << 9
            | (self.from + 256) as u32 & 0x1FF
    }

    /// Eight pixels a word, the first in the high half of the first byte,
    /// each at the very step its glyph has it at, less the nearer the side.
    fn paint(&self, px: &mut [Argb]) {
        for (y, out) in px.chunks_exact_mut(usize::from(EDGE_PIC.0)).enumerate() {
            out.fill(0);
            if y >= usize::from(self.g.h) {
                continue;
            }
            for n in 0..EDGE {
                let c =
                    usize::try_from(i32::from(n) - self.from).map_or(0, |x| self.g.cover_at(x, y));
                let k = if self.right { EDGE - 1 - n } else { n };
                let c = u16::from(c) * (2 * k + 1) / (2 * EDGE);
                let step = u32::from(rp_draw::step_at(c as u8, self.thick) >> 4);
                out[usize::from(n / 8)] |= step << (n % 8 / 2 * 8 + (1 - n % 2) * 4);
            }
        }
    }
}

/// Whether `font` holds clouds, small or large.
pub(crate) fn is_clouds(font: &Font) -> bool {
    // (their line is no other font's)
    font.line == 60 && matches!(font.first, LARGE_FIRST | b'A')
}

/// The order clouds come in: long and small by turns.
const ORDER: [usize; SHAPES] = [0, 4, 1, 5, 2, 6, 3, 7];

static DROP: [u8; DROP_W * DROP_H] = drop_cover();
static FLAKE_PX: [u8; FLAKE * FLAKE] = flake_cover();

const fn space(advance: u8) -> Glyph {
    Glyph {
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        advance,
        cover: &[],
        sub: 0,
    }
}

const fn cloud_glyph(w: usize, h: usize, cover: &'static [u8], sub: u8) -> Glyph {
    Glyph {
        // A moved one a column wider (its cover mixed into it).
        w: (w + (sub > 0) as usize) as u8,
        h: h as u8,
        // Its pen its right edge: entering from the left the pen is never
        // off the screen (a centred pen went below 0 and was held there, the
        // cloud standing still for its first ~50 px: the motion test).
        left: -(w as i16) as i8,
        top: (h / 2) as i8,
        advance: 0,
        cover,
        sub,
    }
}

/// The sky's glyphs: spaces of 1 to 64 px (any gap in a few bytes), then a
/// drop and a flake, each centred on the pen and the baseline and moving it
/// nowhere.
static GLYPHS: [Glyph; 9] = [
    space(1),
    space(2),
    space(4),
    space(8),
    space(16),
    space(32),
    space(64),
    Glyph {
        w: DROP_W as u8,
        h: DROP_H as u8,
        left: 0,
        top: (DROP_H / 2) as i8,
        advance: 0,
        cover: &DROP,
        sub: 0,
    },
    Glyph {
        w: FLAKE as u8,
        h: FLAKE as u8,
        left: -(FLAKE as i8 / 2),
        top: (FLAKE / 2) as i8,
        advance: 0,
        cover: &FLAKE_PX,
        sub: 0,
    },
];

/// A cloud's quarters of a pixel (R565): each shape four times, moved
/// right by 0 to 3 quarters, so a cloud moves every 33 ms step at its
/// same 7.5 px/s (30 fps, interaction.md's floor for the sky) where it
/// moved a whole pixel every fourth (7.5 fps).
const QUARTERS: usize = 4;

/// Cloud glyph `k` (shape `k % SHAPES`, quarter `k / SHAPES`), its cover
/// in `all`.
const fn cloud_k(all: &'static [u8; CLOUD_BYTES], k: usize) -> Glyph {
    let (shape, q) = (k % SHAPES, (k / SHAPES) as u8);
    let (w, h, at) = if shape < 4 {
        (BIG.0, BIG.1, shape * BIG.0 * BIG.1)
    } else {
        (
            SMALL.0,
            SMALL.1,
            4 * BIG.0 * BIG.1 + (shape - 4) * SMALL.0 * SMALL.1,
        )
    };
    let (_, from) = all.as_slice().split_at(at);
    let (cover, _) = from.split_at(w * h);
    cloud_glyph(w, h, cover, q)
}

/// The clouds, a font of their own: its atlas only in the clouds' colour
/// (in the sky's font, the rain's colour made a second copy). Iterate,
/// don't imitate (rule 0, R565): a game moves a sprite by sub-pixels with
/// a filtered texture each frame, a 2005 handheld by whole pixels (ours
/// hopped at 7.5 fps). Ours keeps one cover per shape: the quarters are
/// glyphs sharing it, each mixed once when the 2700G's renderer first
/// uploads it into the chip's own memory (no flash, no system RAM, the
/// same one blend a frame as before), and the recorder writes the mixed
/// mask, so a recording plays alike.
///
/// The glyphs of covers `all` ([`CLOUD_BYTES`], laid out as
/// `sky-cloud.alpha`): the X51v's image makes them at start from the
/// covers it unpacked into the RAM pool, the same glyphs as the PC's.
#[must_use]
pub const fn cloud_glyphs(all: &'static [u8; CLOUD_BYTES]) -> [Glyph; SHAPES * QUARTERS] {
    let mut g = [cloud_k(all, 0); SHAPES * QUARTERS];
    let mut k = 1;
    while k < SHAPES * QUARTERS {
        g[k] = cloud_k(all, k);
        k += 1;
    }
    g
}

/// Cloud glyphs, as many as [`cloud_glyphs`] makes.
pub const CLOUD_GLYPH_COUNT: usize = SHAPES * QUARTERS;

#[cfg(not(target_os = "none"))]
static CLOUD_GLYPHS: [Glyph; SHAPES * QUARTERS] = cloud_glyphs(&CLOUD_ALL);

/// The sky's font: rain and snow (its line spans every glyph, for the
/// renderers' bounds).
pub static SKY: Font = Font {
    line: 40,
    ascent: 20,
    first: b' ',
    glyphs: &GLYPHS,
    glow: None,
    glows: false,
    more: None,
};

const RAIN: u8 = b' ' + 7;
const SNOW: u8 = b' ' + 8;

/// The clouds' font of `glyphs` ([`cloud_glyphs`]; its line spans a large
/// cloud).
#[must_use]
pub const fn clouds_font(glyphs: &'static [Glyph]) -> Font {
    Font {
        line: 60,
        ascent: 30,
        first: b'A',
        glyphs,
        glow: None,
        glows: false,
        more: None,
    }
}

/// The clouds' font, built in (off the X51v).
#[cfg(not(target_os = "none"))]
pub static CLOUDS: Font = clouds_font(&CLOUD_GLYPHS);

/// No clouds yet: the X51v's shell until the image gives it the font it
/// made at start (`Shell::set_clouds`). Every cloud's place is still worked
/// out from its glyph's size ([`Cloud::rect`]), not from this.
#[cfg(target_os = "none")]
static NO_CLOUDS: Font = clouds_font(&[]);

/// The clouds' font a shell starts with.
pub(crate) fn start_clouds() -> &'static Font {
    #[cfg(not(target_os = "none"))]
    {
        &CLOUDS
    }
    #[cfg(target_os = "none")]
    {
        &NO_CLOUDS
    }
}

/// A cloud glyph's mask and placement with no cover: what [`Cloud::rect`]
/// reads, the same with covers in or not.
const fn cloud_shape(k: usize) -> Glyph {
    let shape = k % SHAPES;
    let (w, h) = if shape < 4 { BIG } else { SMALL };
    cloud_glyph(w, h, &[], (k / SHAPES) as u8)
}

/// A run of particles at x offsets `xs` (ascending, from the run's start):
/// each gap in spaces, then the particle.
fn run(buf: &mut [u8; 48], xs: &[i32], what: u8) -> usize {
    let mut n = 0;
    let mut at = 0;
    for &x in xs {
        let mut gap = (x - at).max(0);
        at += gap;
        let mut k = 6u8;
        while gap > 0 && n < buf.len() - 1 {
            let step = 1i32 << k;
            if gap >= step {
                buf[n] = b' ' + k;
                n += 1;
                gap -= step;
            } else {
                k -= 1;
            }
        }
        if n < buf.len() {
            buf[n] = what;
            n += 1;
        }
    }
    n
}

/// Cloud `g` of `clouds` crossing in `life` steps, at sky step `t`: its
/// birth number (every cloud's births counted in order: cloud g's are at
/// (c x clouds - g) x life / clouds) and how far across it is.
const fn birth(t: i64, g: i64, clouds: i64, life: i64, pace: i64) -> (i64, i64) {
    let at = t + g * life / clouds / pace * pace;
    (at.div_euclid(life) * clouds - g, at.rem_euclid(life))
}

/// A number from `i` that looks random (the same each frame).
const fn scatter(i: u32) -> u32 {
    let mut h = i.wrapping_mul(0x9E37_79B9) ^ 0x5EED;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}

/// sin(`deg`) x 1024 (Bhaskara's approximation, within 0.2%).
const fn sin1024(deg: i32) -> i32 {
    let d = deg.rem_euclid(360);
    let (x, sign) = if d > 180 { (d - 180, -1) } else { (d, 1) };
    sign * 4096 * x * (180 - x) / (40_500 - x * (180 - x))
}

/// What [`Shell::sky_report`] says about the living sky.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SkyReport {
    /// Whether it runs.
    pub live: bool,
    /// If not, the first reason.
    pub why: &'static str,
    /// The sky test's weather (0: the forecast's), and its name.
    pub test: u8,
    /// See [`SkyReport::test`].
    pub test_name: &'static str,
    /// Its steps so far, and how many changed the screen.
    pub steps: u32,
    /// See [`SkyReport::steps`].
    pub moved: u32,
    /// Whether the weather shown has anything that moves.
    pub moving: bool,
    /// The sky drawn (its weather code and cloud cover) and the words the
    /// hero shows under it (R183: they name the same sky).
    pub wmo: u8,
    /// See [`SkyReport::wmo`].
    pub cover: u8,
    /// See [`SkyReport::wmo`].
    pub words: &'static str,
}

/// The sky test's weathers: its notice, the weather code, the cloud cover.
const SKY_TESTS: [(&str, u8, u8); 6] = [
    ("Sky: the forecast's", 0, 0),
    ("Sky test: rain", 63, 90),
    ("Sky test: heavy rain", 65, 100),
    ("Sky test: snow", 73, 90),
    ("Sky test: storm", 95, 100),
    ("Sky test: cloudy", 3, 80),
];

/// What the sky shows: rain (its strength 1-3), snow, a storm's flashes,
/// how cloudy (0-3 groups of puffs).
/// A cloud as drawn: its pen, its baseline, its glyph.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Cloud {
    x: u16,
    y: u16,
    /// A small one's glyph; a large one's quarter.
    glyph: u8,
    /// A large one's font ([`Large`]), else [`SMALL_ONE`].
    font: u8,
    /// How thick a large one is, of 15 steps; 0: it isn't there.
    thick: u8,
}

/// [`Cloud::font`] of a small one.
const SMALL_ONE: u8 = u8::MAX;

impl Cloud {
    const NONE: Self = Self {
        x: 0,
        y: 0,
        glyph: b'A',
        font: 0,
        thick: 0,
    };

    /// Where its mask falls (wholly left of its pen).
    fn rect(&self) -> Rect {
        // its glyph's size and place: the same with the covers in or not
        let k = usize::from(self.glyph.wrapping_sub(b'A'));
        let g = if self.font != SMALL_ONE {
            (self.thick > 0)
                .then(|| large_glyph(&[], usize::from(self.font), usize::from(self.glyph)))
        } else {
            (k < SHAPES * QUARTERS).then(|| cloud_shape(k))
        };
        let (l, r, t, b) = if let Some(g) = g {
            let (x0, y0) = (i32::from(g.left), -i32::from(g.top));
            (x0, x0 + i32::from(g.w), y0, y0 + i32::from(g.h))
        } else {
            (0, 0, 0, 0)
        };
        let x0 = (i32::from(self.x) + l).max(0);
        let y0 = (i32::from(self.y) + t).max(0);
        let x1 = (i32::from(self.x) + r).max(x0);
        let y1 = (i32::from(self.y) + b).max(y0);
        Rect::new(x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Weather {
    rain: u8,
    snow: bool,
    storm: bool,
    clouds: u8,
}

fn weather_of(sky: rp_weather::Sky) -> Weather {
    let (rain, snow) = match sky.wmo {
        51 | 53 | 56 | 61 | 80 => (1, false),
        55 | 57 | 63 | 66 | 81 => (2, false),
        65 | 67 | 82 | 95..=99 => (3, false),
        71..=77 | 85 | 86 => (0, true),
        _ => (0, false),
    };
    // Two or three at once (2026-11-01).
    let clouds = if sky.cover < 50 { 2 } else { 3 };
    Weather {
        rain,
        snow,
        storm: matches!(sky.wmo, 95..=99),
        clouds,
    }
}

impl Shell {
    /// The clouds' font the X51v's image made at start, its covers in the
    /// RAM pool ([`cloud_glyphs`], [`clouds_font`]).
    pub fn set_clouds(&mut self, clouds: &'static Font) {
        self.clouds = clouds;
    }

    /// The large ones, as [`Self::set_clouds`]' ([`large_glyphs`],
    /// [`large_fonts`]).
    pub fn set_large_clouds(&mut self, large: &'static Large) {
        self.large = Some(large);
    }

    /// The clouds' font drawn with.
    #[must_use]
    pub fn clouds(&self) -> &'static Font {
        self.clouds
    }

    /// Whether the sky moves now: on the Today screen, nothing over it, a
    /// real forecast (or the previews' word, [`Shell::preview_sky`]). Not
    /// under the carousel (K9, os-0033 on the X51v: the sky stepped ~23
    /// times a second under the ring, hidden, its 2D work on the same local
    /// memory as the ring's 3D render, 34-42 ms a frame; the ring took
    /// Today's face as it opened and draws Today whole as it closes), nor
    /// under the standby clock (R1192, kit 21 on the X51v: the tick ends at
    /// the clock and never takes the step, so it stayed due and the loop
    /// woke ~285 times a second for it), the PIN's page or the app switcher
    /// (its solid stage over the whole card, as the carousel's).
    #[must_use]
    pub fn sky_live(&self) -> bool {
        LIVING_SKY
            && self.wset.living_sky
            && self.sky_allowed()
            && self.screen == Screen::Today
            && !self.bare
            && self.align.is_none()
            && self.carousel.is_none()
            && self.standby.is_none()
            && self.lock.is_none()
            && self.switch.is_none()
            && (self.kept_for.is_some() || self.sky_forced || self.sky_test > 0)
    }

    /// Whether it has a next step: [`Self::sky_live`], and not at rest
    /// ([`crate::skyrest`]).
    #[must_use]
    pub fn sky_moves(&self) -> bool {
        self.sky_live() && !(self.sky_stood && self.sky_idle(self.now) >= skyrest::REST_MS)
    }

    /// How long no touch and no button came (ms); the previews' sky never
    /// rests, nor one set to keep moving (Weather's settings).
    fn sky_idle(&self, now: u32) -> u32 {
        if self.sky_forced || self.wset.sky_keeps {
            0
        } else {
            now.wrapping_sub(self.last_input)
        }
    }

    /// The test image's "Sky test" (2026-11-01): each tap the next weather
    /// drawn over the real forecast's sky, then the forecast's again; its
    /// name in a notice.
    pub fn next_sky_test(&mut self) {
        self.sky_test = (self.sky_test + 1) % SKY_TESTS.len() as u8;
        self.show_notice(SKY_TESTS[usize::from(self.sky_test)].0);
        self.dirty(AREA);
    }

    /// The sky drawn: the forecast's now, or the sky test's.
    pub(crate) fn sky_now(&self) -> rp_weather::Sky {
        let mut sky = self.wx.now.sky;
        if let Some(&(_, wmo, cover)) = SKY_TESTS
            .get(usize::from(self.sky_test))
            .filter(|_| self.sky_test > 0)
        {
            sky.wmo = wmo;
            sky.cover = cover;
        }
        sky
    }

    /// The previews' sky moving with the sample forecast (the image's
    /// moves only with a real one).
    pub fn preview_sky(&mut self, on: bool) {
        self.sky_forced = on;
        self.dirty(AREA);
    }

    /// How long until the sky's next step (ms) while it moves, for the
    /// image's wait: woken when it is due, not a fixed sleep after it (a
    /// fixed 80 ms sleep plus the frame gave ~99 ms steps).
    #[must_use]
    pub fn sky_due_in(&self, now: u32) -> Option<u32> {
        self.sky_moves()
            .then(|| STEP_MS.saturating_sub(now.wrapping_sub(self.sky_at)).max(1))
    }

    /// Whether only the sky changed since the last frame (the image then
    /// keeps the Weather app it composed ahead: nothing of it changed).
    #[must_use]
    pub fn only_sky_changed(&self) -> bool {
        self.damaged > 0
            && self.damage[..self.damaged]
                .iter()
                .all(|d| AREA.intersect(d) == *d)
    }

    /// What the frame just drawn was of a motion the open app paces itself
    /// ([`rp_app::Program::paced`]), told once a drawing of its page. The
    /// app's alone, and so in no movement, only with nothing opening or
    /// moving and no notice over it.
    #[must_use]
    pub fn paced(&self) -> rp_app::Paced {
        if self.screen != Screen::Program || !self.prog_drew.take() {
            return rp_app::Paced::NONE;
        }
        let p = self.program.borrow();
        let mut p = p.as_ref().map_or(rp_app::Paced::NONE, Program::paced);
        p.alone &= !self.animating() && self.notice.is_none();
        p
    }

    /// The page on the screen, by its name, that says it moves by the clock
    /// now ([`rp_app::Program::quick`]: a list let go, a deck, the Videos
    /// card), for the image to grade as a movement. Never one with a pace
    /// of its own: a film, the radar's loop, a list filling, a clock, the
    /// lyrics' roll ([`Self::paced`]).
    #[must_use]
    pub fn page_moves(&self) -> Option<&'static str> {
        let moves = self.program.borrow().as_ref().is_some_and(|p| {
            p.quick() && {
                let own = p.paced();
                !own.alone && own.step.is_none()
            }
        });
        if moves { self.app_seen() } else { None }
    }

    /// The app whose page is what the screen shows, by name: none with
    /// another screen up, something over the whole of it, or the light off.
    #[must_use]
    pub fn app_seen(&self) -> Option<&'static str> {
        let covered = self.standby.is_some()
            || self.lock.is_some()
            || self.switch.is_some()
            || self.carousel.is_some();
        if self.screen != Screen::Program || covered {
            return None;
        }
        let p = self.program.borrow();
        Some(self.name_kept(p.as_ref()?.title()))
    }

    /// The shell's own copy of the open app's name `t`, for whoever keeps it
    /// past the app: `t` itself lies in the app's memory, which goes when the
    /// app is let go (R1238: the lyrics' roll still held Music's; compared
    /// with the next app's name of its length, a data abort on the X51v).
    fn name_kept(&self, t: &str) -> &'static str {
        let own = self.open_n.and_then(|(n, _)| {
            let pages = if n == rp_app::system::PAGES {
                &rp_app::system::RING_PAGES[..]
            } else {
                &[]
            };
            pages
                .iter()
                .find(|&&page| page == t)
                .or_else(|| rp_app::system::APPS.get(usize::from(n)))
        });
        own.copied().unwrap_or("an app")
    }

    /// The sky's next step if due at `now`: what it changes marked to
    /// draw. Rain or snow move every step: the whole area. Clouds alone
    /// move a whole pixel every few steps: only where a cloud was and is
    /// now, and nothing at all on a step where none moved (the same
    /// pixels; 2026-11-01, ~14 ms of CPU a step, every step, the whole
    /// card).
    pub(crate) fn sky_step(&mut self, now: u32) -> bool {
        if !self.sky_live() {
            return false;
        }
        let w = weather_of(self.sky_now());
        let idle = self.sky_idle(now);
        self.sky_pace.on_to(now, idle, w.storm);
        if self.sky_pace.stands() && self.sky_stood {
            return false;
        }
        if now.wrapping_sub(self.sky_at) < STEP_MS {
            return false;
        }
        // Held while an app's window opens or closes over Today: the
        // motion is drawn from one captured picture, and a sky that moved
        // under it ended the motion and drew Today again whole (kit
        // os-0018, 2026-12-11, on every card page).
        if self.prog_step.is_some() {
            return false;
        }
        // (the step it comes to a stand on is still drawn: with a flash's
        // end it changes the picture)
        self.sky_stood = self.sky_pace.stands();
        // On the step's grid, not from when the loop came to it (R777: from
        // `now`, each step began a little late and os-0030's sky ran at
        // 33,972 us a step, 29.4 fps, under the 30 floor); a loop held
        // longer than a step starts the grid again rather than catching up.
        let late = now.wrapping_sub(self.sky_at);
        self.sky_at = if late < 2 * STEP_MS {
            self.sky_at.wrapping_add(STEP_MS)
        } else {
            now
        };
        let before = self.cloud_places(w, i64::from(self.sky_n));
        // (slowing, a step of the clouds' only when their time is there: a
        // quarter of a pixel each, so they glide to the stand)
        self.sky_part += self.sky_pace.speed();
        self.sky_n = self.sky_n.wrapping_add(self.sky_part >> 16);
        self.sky_part &= 0xFFFF;
        // The weather changed since the last step (a new forecast, the sky
        // test): the whole card once (R183: a dry step redraws only moved
        // clouds, which would leave the old rain's streaks standing).
        let now_w = (w.rain, w.snow, w.storm, w.clouds);
        let changed = self.sky_was.is_some_and(|was| was != now_w);
        self.sky_was = Some(now_w);
        if changed || w.rain > 0 || w.snow || w.storm {
            self.dirty(AREA);
            self.sky_moved += 1;
            return true;
        }
        let after = self.cloud_places(w, i64::from(self.sky_n));
        let mut moved = false;
        for (a, b) in before.0[..before.1].iter().zip(&after.0[..after.1]) {
            if a != b {
                // (a large one's turn over, the next comes in at the other
                // side: the two places, not the card between them)
                let (a, b) = (a.rect().intersect(&AREA), b.rect().intersect(&AREA));
                if a.w == 0 || b.w == 0 {
                    for r in [a, b] {
                        if r.w > 0 {
                            self.dirty(r);
                            moved = true;
                        }
                    }
                } else {
                    self.dirty(a.union(&b));
                    moved = true;
                }
            }
        }
        if before.1 != after.1 {
            self.dirty(AREA);
            moved = true;
        }
        self.sky_moved += u32::from(moved);
        moved
    }

    /// The living sky for the device's log: whether it runs, and if not the
    /// first reason; the sky test's weather (0: the forecast's) and its
    /// name; its steps so far and how many moved anything; and whether the
    /// weather shown has anything that moves (clouds, rain, snow, storm).
    #[must_use]
    pub fn sky_report(&self) -> SkyReport {
        let why = if !LIVING_SKY {
            "off in this build"
        } else if !self.wset.living_sky {
            "off in Settings"
        } else if self.screen != Screen::Today {
            "not on Today"
        } else if self.bare {
            "the bare screen"
        } else if self.align.is_some() {
            "aligning the screen"
        } else if !self.sky_allowed() {
            "the Motion setting, or a desktop with no sky"
        } else if !(self.kept_for.is_some() || self.sky_forced || self.sky_test > 0) {
            "no forecast yet"
        } else {
            ""
        };
        let sky = self.sky_now();
        let w = weather_of(sky);
        SkyReport {
            wmo: sky.wmo,
            cover: sky.cover,
            words: rp_weather::Icon::of(sky).words(),
            live: why.is_empty(),
            why,
            test: self.sky_test,
            test_name: SKY_TESTS[usize::from(self.sky_test)].0,
            steps: self.sky_n,
            moved: self.sky_moved,
            moving: w.clouds > 0 || w.rain > 0 || w.snow || w.storm,
        }
    }

    /// The clouds at step `steps`: one after another across the panel,
    /// evenly spaced, each drifting in under one edge and out under the
    /// other (the clip is the panel's inside, its glass edge the window
    /// frame): those on screen are always the last two or three to come
    /// in. Each takes the next shape in turn of eight, large and small by
    /// turns, so none seen together are alike, and its own height lane. A
    /// whole pixel every few steps, evenly (by the clock, under a pixel a
    /// step, a cloud hopped; a pixel every step it was too
    /// fast): 7.5 px/s, 15 in a wind of 20 km/h and over, now in
    /// quarter pixels (R565: a quarter every step, two in the wind), so
    /// a cloud moves on every 33 ms step.
    fn cloud_places(&self, w: Weather, steps: i64) -> ([Cloud; 3], usize) {
        if self.large.is_some() && !self.wset.small_clouds {
            return self.large_places(steps);
        }
        let kmh = i32::from(self.wx.now.sky.wind) / 10;
        let across = sin1024(i32::from(self.wx.now.wind_from) + 180);
        let pace = if kmh >= 20 { 2 } else { 4 };
        let dir = if across < 0 { -1 } else { 1 };
        let clouds = i64::from(w.clouds.clamp(1, 3));
        let path = i64::from(AREA.w) + BIG.0 as i64;
        let life = path * pace;
        let mut out = [Cloud::NONE; 3];
        for (g, c) in out.iter_mut().enumerate().take(clouds as usize) {
            // Spaced in whole paces, so every cloud moves on the same step
            // and the steps between draw nothing.
            let (j, u) = birth(steps, g as i64, clouds, life, pace);
            let s = scatter(j as u32);
            let shape = ORDER[j.rem_euclid(SHAPES as i64) as usize];
            // The cloud's right edge (its pen): from the panel's left edge
            // (all of it hidden) to past its right edge by its width.
            // In quarters: `QUARTERS / pace` a step.
            let along = u * QUARTERS as i64 / pace;
            let q = if dir > 0 {
                along
            } else {
                (i64::from(AREA.w) + BIG.0 as i64) * QUARTERS as i64 - along
            };
            let (x, quarter) = (q.div_euclid(QUARTERS as i64), q.rem_euclid(QUARTERS as i64));
            let lane = 120 / clouds;
            let y = 44 + j.rem_euclid(clouds) * lane + i64::from(s >> 9) % (lane / 3 + 1);
            *c = Cloud {
                x: (i64::from(AREA.x) + x).max(0) as u16,
                y: (i64::from(AREA.y) + y) as u16,
                glyph: b'A' + (shape + quarter as usize * SHAPES) as u8,
                font: SMALL_ONE,
                thick: 15,
            };
        }
        (out, clouds as usize)
    }

    /// The large clouds at step `steps`, one to three by the forecast's
    /// cover: begun one after another, evenly, in [`COMING`]'s order, so no
    /// two on the card are the same shape. Each has a height, a mirror, a
    /// thickness and a speed of its own (as the small ones' and up to half
    /// as fast again), and one behind the small words is thinner. A quick
    /// one leaves before its turn is over and its place stays empty.
    fn large_places(&self, steps: i64) -> ([Cloud; 3], usize) {
        let kmh = i32::from(self.wx.now.sky.wind) / 10;
        let across = sin1024(i32::from(self.wx.now.wind_from) + 180);
        let pace = if kmh >= 20 { 2 } else { 4 };
        let clouds = match self.sky_now().cover {
            0..30 => 1,
            30..80 => 2,
            _ => 3,
        };
        let quarters = QUARTERS as i64;
        let life = (i64::from(AREA.w) + LARGE_W) * pace;
        let mut out = [Cloud::NONE; 3];
        for (g, c) in out.iter_mut().enumerate().take(clouds as usize) {
            let (j, u) = birth(steps, g as i64, clouds, life, pace);
            let s = scatter(j as u32);
            let shape = COMING[j.rem_euclid(COMING.len() as i64) as usize];
            let w = LARGE[usize::from(shape)].0 as i64;
            let path = (i64::from(AREA.w) + w) * quarters;
            // (16 to 24 sixteenths of the small ones' speed)
            let along = u * quarters / pace * i64::from(16 + (s >> 4) % 9) / 16;
            if along >= path {
                continue;
            }
            // its right edge, from the card's left one
            let q = if across < 0 { path - along } else { along };
            // The rows, top to bottom, not begun in that order.
            let row = j.rem_euclid(clouds);
            let (y, room) = match (clouds, row) {
                (1, _) => (44, 60),
                (2, 0) => (36, 24),
                (2, _) => (118, 34),
                (_, 0) => (32, 16),
                (_, 1) => (138, 18),
                _ => (82, 20),
            };
            let y = y + i64::from(s >> 9) % room;
            let thick = THICK[usize::from(self.light())][usize::from(y > 70)];
            let x = q.div_euclid(quarters) - (w - 128).max(0);
            *c = Cloud {
                x: (i64::from(AREA.x) + x).max(0) as u16,
                y: (i64::from(AREA.y) + y) as u16,
                glyph: q.rem_euclid(quarters) as u8,
                font: 2 * shape + (s >> 17 & 1) as u8,
                thick: thick - (s >> 20 & 1) as u8,
            };
        }
        (out, clouds as usize)
    }

    /// The strip's picture: the one made for the same before, or made now in
    /// the place of its last. `used`: this scene's, a bit each.
    fn edge(&self, s: &Strip<'_>, used: &mut u8) -> Option<rp_draw::pics::Pic> {
        let pics = self.app_pics?;
        let key = s.key();
        let had = |k: usize| self.sky_edges[k].get().filter(|(_, p)| pics.is_live(*p));
        let find = |ok: &dyn Fn(Option<u32>) -> bool| {
            (0..EDGES).find(|&k| *used & 1 << k == 0 && ok(had(k).map(|h| h.0)))
        };
        if let Some(k) = find(&|h| h == Some(key)) {
            *used |= 1 << k;
            return had(k).map(|h| h.1);
        }
        // (its own from the step before, else an empty one, else any)
        let k = find(&|h| h.is_some_and(|h| (h ^ key) >> 15 == 0))
            .or_else(|| find(&|h| h.is_none()))
            .or_else(|| find(&|_| true))?;
        if let Some((_, p)) = had(k) {
            pics.free(p);
        }
        self.sky_edges[k].set(None);
        let p = pics.alloc_exact(EDGE_PIC.0, EDGE_PIC.1)?;
        pics.write(p, |px| s.paint(px));
        self.sky_edges[k].set(Some((key, p)));
        *used |= 1 << k;
        Some(p)
    }

    /// Glyph `glyph` of clouds `font` (`name`: which font) at the pen, `k`
    /// times over: whole between the card's sides, thinning over the last
    /// [`EDGE`] pixels of each.
    fn cloud(
        &self,
        f: &mut Frame,
        (x, y): (u16, u16),
        (font, name): (&'static Font, u8),
        color: Argb,
        (glyph, k): (u8, usize),
        used: &mut u8,
    ) {
        let i = glyph.wrapping_sub(font.first);
        let Some(g) = font.glyphs.get(usize::from(i)) else {
            return;
        };
        let l = i32::from(x) + i32::from(g.left);
        let r = l + i32::from(g.w);
        let part = |x: u16, w: u16| {
            let there = l < i32::from(x + w) && r > i32::from(x);
            there.then(|| Rect::new(x, AREA.y, w, AREA.h))
        };
        let text = [glyph; 2];
        if let Some(c) = part(AREA.x + EDGE, AREA.w - 2 * EDGE) {
            f.clip(Some(c));
            f.text(x, y, font, color, &text[..k]);
        }
        for right in [false, true] {
            let at = if right { AREA.right() - EDGE } else { AREA.x };
            let Some(c) = part(at, EDGE) else { continue };
            f.clip(Some(c));
            let s = Strip {
                g,
                name: u16::from(name) << 8 | u16::from(i),
                from: l - i32::from(at),
                right,
                thick: (color >> 24) as u8 / 17,
            };
            match self.edge(&s, used) {
                Some(pic) => {
                    for _ in 0..k {
                        f.push(Cmd::Cover {
                            x: at,
                            y: y.cast_signed() - i16::from(g.top),
                            pic,
                            color: color | 0xFF00_0000,
                        });
                    }
                }
                // (no picture to be had: as before, to the side)
                None => f.text(x, y, font, color, &text[..k]),
            }
        }
    }

    /// The sky at `self.now`, behind the weather picture: cloud puffs
    /// drifting with the wind, then the rain or snow falling through them,
    /// all cut to [`AREA`].
    pub(crate) fn sky_scene(&self, f: &mut Frame) {
        if !self.sky_live() {
            return;
        }
        let w = weather_of(self.sky_now());
        let t = i64::from(self.sky_pace.time(self.now));
        let (aw, ah) = (i32::from(FALL.w), i32::from(FALL.h));
        f.clip(Some(AREA));
        let mut buf = [0u8; 48];
        // The clouds' own grey and the rain's or snow's colour (two
        // atlases: one colour for both made the light look's clouds blue
        // in rain, the run, 2026-11-01).
        let cloud_ink = if self.light() {
            CLOUD_LIGHT
        } else {
            CLOUD_DARK
        };
        let ink = match (self.light(), w.snow) {
            (false, false) => RAIN_DARK,
            (false, true) => SNOW_DARK,
            (true, false) => RAIN_LIGHT,
            (true, true) => SNOW_LIGHT,
        };

        let kmh = i32::from(self.wx.now.sky.wind) / 10;
        let toward = i32::from(self.wx.now.wind_from) + 180;
        let across = sin1024(toward);
        let speed = (kmh * 2).clamp(6, 70);
        let vx = speed * across / 1024;
        let vx = if vx == 0 { 4 } else { vx };
        let flash = w.storm && t % i64::from(skyrest::FLASH.0) < i64::from(skyrest::FLASH.1);
        let (places, n) = self.cloud_places(w, i64::from(self.sky_n));
        // The storm's flash lights the first cloud there is.
        let struck = places[..n].iter().position(|c| c.thick > 0);
        let mut used = 0;
        for (g, c) in places[..n].iter().enumerate() {
            let at = (c.x, c.y);
            let flash = flash && struck == Some(g);
            // (a small one: twice over)
            let k = if flash { 2 } else { 1 };
            if c.font == SMALL_ONE {
                let font = (self.clouds, SMALL_ONE);
                self.cloud(f, at, font, cloud_ink, (c.glyph, k), &mut used);
            } else if c.thick > 0
                && let Some(font) = self.large.and_then(|l| l.get(usize::from(c.font)))
            {
                // the shade, then the light on it; struck, it is lit from
                // within, its underside too (the same mask in the light's
                // color: nothing new for the engine to make)
                let [shade, light] = LARGE_INKS[usize::from(self.light())];
                let shade = if flash { light } else { shade };
                let a = (u32::from(c.thick) * 17) << 24;
                let first = LARGE_FIRST + c.glyph;
                let font = (font, c.font);
                self.cloud(f, at, font, a | shade, (first, 1), &mut used);
                let lit = first + QUARTERS as u8;
                self.cloud(f, at, font, a | light, (lit, k), &mut used);
            }
        }
        // (a strip no cloud is at any more)
        for (k, e) in self.sky_edges.iter().enumerate() {
            if used & 1 << k == 0
                && let (Some((_, p)), Some(pics)) = (e.take(), self.app_pics)
            {
                pics.free(p);
            }
        }
        f.clip(Some(FALL));

        // Rain or snow: lanes of a few particles each, at their own phase.
        let (lanes, per, fall, what) = if w.rain > 0 {
            (
                8 + 2 * u32::from(w.rain),
                1 + u32::from(w.rain),
                260 + 70 * i64::from(w.rain),
                RAIN,
            )
        } else if w.snow {
            (10, 2, 38, SNOW)
        } else {
            return f.clip(None);
        };
        for lane in 0..lanes {
            let s = scatter(lane + 101);
            let y = ((s >> 7) as i64 + t * fall / 1000).rem_euclid(i64::from(ah + 20)) as i32 - 10;
            let sway = if what == SNOW {
                sin1024(((t / 12) as i32 + (s % 360) as i32) % 360) * 6 / 1024
            } else {
                0
            };
            let drift = (t * i64::from(vx) / 4000).rem_euclid(i64::from(aw)) as i32;
            let mut xs = [0i32; 4];
            for (k, x) in xs.iter_mut().enumerate().take(per as usize) {
                *x = ((scatter(lane * 7 + k as u32) % aw as u32) as i32 + drift + sway)
                    .rem_euclid(aw);
            }
            let xs = &mut xs[..per as usize];
            rp_draw::sort_small(xs, |&v| v);
            let n = run(&mut buf, xs, what);
            f.text(
                FALL.x,
                (i32::from(FALL.y) + y).max(0) as u16,
                &SKY,
                ink,
                &buf[..n],
            );
        }
        f.clip(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_puts_each_particle_at_its_place() {
        let mut buf = [0u8; 48];
        let n = run(&mut buf, &[0, 37, 200], RAIN);
        let mut x = 0;
        let mut at = [0i32; 3];
        let mut k = 0;
        for &c in &buf[..n] {
            if c == RAIN {
                at[k] = x;
                k += 1;
            } else {
                x += i32::from(SKY.glyph(c).unwrap().advance);
            }
        }
        assert_eq!(at, [0, 37, 200]);
    }

    #[test]
    fn the_sine_is_close() {
        for (d, want) in [
            (0, 0),
            (30, 512),
            (90, 1024),
            (180, 0),
            (270, -1024),
            (330, -512),
        ] {
            assert!((sin1024(d) - want).abs() <= 3, "{d}: {}", sin1024(d));
        }
    }
}

#[cfg(test)]
mod lanes {
    use super::*;

    /// Clouds seen together are in different lanes and of different
    /// shapes, at any moment, for two or three clouds (shapes come in a
    /// round of eight, so three in a row are never alike).
    #[test]
    fn clouds_seen_together_never_share_a_lane_or_a_shape() {
        let life = (i64::from(AREA.w) + BIG.0 as i64) * 4;
        for clouds in 1..=3i64 {
            for t in (0..20_000i64).step_by(7) {
                let mut lanes = [false; 3];
                let mut shapes = [false; SHAPES];
                for g in 0..clouds {
                    let (j, _) = birth(t, g, clouds, life, 4);
                    let lane = j.rem_euclid(clouds) as usize;
                    let shape = ORDER[j.rem_euclid(SHAPES as i64) as usize];
                    assert!(!lanes[lane] && !shapes[shape], "{clouds} clouds at {t}");
                    lanes[lane] = true;
                    shapes[shape] = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod large {
    use super::*;

    /// No pair comes twice in a round, so none twice in a row; no three
    /// running have one shape twice, so none on the card together are
    /// alike; every shape comes as often as another.
    #[test]
    fn no_two_large_clouds_come_together_twice_in_a_round() {
        let n = COMING.len();
        let mut pairs = std::collections::BTreeSet::new();
        for k in 0..n {
            let [a, b, c] = [0, 1, 2].map(|i| COMING[(k + i) % n]);
            assert!(a != b && b != c && a != c, "at {k}");
            assert!(pairs.insert((a, b)), "{a} then {b} twice");
        }
        for shape in 0..LARGE.len() as u8 {
            assert_eq!(COMING.iter().filter(|&&c| c == shape).count(), 6);
        }
        // and each both ways round, at more than a few heights, in a day
        let seen: std::collections::BTreeSet<_> = (0..400i64)
            .map(|j| {
                let s = scatter(j as u32);
                (COMING[j as usize % n], s >> 17 & 1, (s >> 9) % 24 / 4)
            })
            .collect();
        assert!(seen.len() > 70, "{} looks", seen.len());
    }

    /// Every mask is whole, wide enough for no jump at the left edge, and
    /// empty at no size the engine refuses; a mirror is its twin read back.
    #[test]
    fn the_large_clouds_masks_are_whole_and_each_mirror_is_its_twin() {
        assert!(LARGE.iter().all(|&(w, _)| w as i64 <= LARGE_W));
        assert!(LARGE_W < 128 + i64::from(AREA.x) + 1);
        for (k, font) in LARGE_CLOUDS.iter().enumerate() {
            assert!(is_clouds(font));
            for (q, g) in font.glyphs.iter().enumerate() {
                assert!(g.whole(), "font {k} glyph {q}");
            }
        }
        for pair in LARGE_CLOUDS.chunks(2) {
            let (a, b) = (&pair[0].glyphs[0], &pair[1].glyphs[0]);
            let (mut x, mut y) = ([0; 256], [0; 256]);
            let w = usize::from(a.w);
            for row in 0..usize::from(a.h) {
                assert!(a.row_into(row, &mut x) && b.row_into(row, &mut y));
                y[..w].reverse();
                assert_eq!(x[..w], y[..w]);
            }
        }
    }
}
