#![no_std]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

//! The carousel's ring (R491, docs/design/spb-pages.md "Rule 0 for the
//! carousel on the X51v" and "Rule 0 for the build"), shared by run CR1-CR4
//! (`rp-gpubench`, which timed it on the X51v) and the shell: the
//! carousel's ring of eight pages as the OS will draw it, each page a
//! picture in row order read as a texture where it lies (TEX0 bit 0, TEX1
//! bit 29: GC2CI), each page and its floor reflection one quad seen in
//! perspective (each corner's 1/w: `Paint::Projected`), dimmed by depth
//! with a colour per corner, the floor's glow one more quad: 17 quads.
//!
//! The geometry is `tools/mockups/carousel_3d.py`'s (the mock-ups the
//! user judged), in `f32` with this file's own square root and sine (the
//! image has no `libm`), so the host's model and the X51v get the same
//! corners bit for bit.

#[cfg(test)]
extern crate std;

pub mod motion;

use rp_mbx3d_render::{Draw, Paint, Point, SUB, Texture, UV_ONE, projected_rhw};

/// The screen.
pub const W: u32 = 480;
/// The screen's height.
pub const H: u32 = 640;
/// The ring lives between the shell's bars.
pub const TOP: f32 = 36.0;
/// The ring's height on the screen.
pub const VIEW_H: f32 = 564.0;
/// Pages on the ring.
pub const PAGES: usize = 8;
/// A page's picture: 480 x 564 at a 512-texel stride, RGB565.
pub const PAGE_W: u32 = 480;
/// A page's height.
pub const PAGE_H: u32 = 564;
/// A page picture's row stride, in texels.
pub const STRIDE: u32 = 512;
/// Its texture: 512 across (size code 6), declared 1,024 down (one step
/// taller); only the page's 564 rows are read (clamped), so only they are
/// held.
pub const CODE: u8 = 6;
/// Steps taller than wide its texture is declared.
pub const TALLER: u8 = 1;
/// A page picture's bytes.
pub const PAGE_BYTES: u32 = STRIDE * PAGE_H * 2;
/// A page's half-size picture (the mip level the row mode can't hold:
/// TEX1 bit 29 is the row stride's and the levels' bit both): 240 x 282
/// at a 256-texel stride (code 5), declared 512 down. On the OS the 3D
/// core makes it from the page with `0x644`'s 2 x 2 average (run T3: free);
/// run CR1 has the CPU average.
pub const HALF_W: u32 = PAGE_W / 2;
/// The half picture's height.
pub const HALF_H: u32 = PAGE_H / 2;
/// The half picture's row stride, in texels.
pub const HALF_STRIDE: u32 = STRIDE / 2;
/// The half picture's size code.
pub const HALF_CODE: u8 = CODE - 1;
/// A half picture's bytes.
pub const HALF_BYTES: u32 = HALF_STRIDE * HALF_H * 2;
/// A page drawn narrower than this (pixels across its top edge) takes its
/// half-size picture: below 0.6 of the page's own width, a texel of the
/// full picture is under 0.6 of a pixel, so point sampling skips texels.
pub const HALF_BELOW_PX: f32 = 288.0;

/// The floor glow's texture: 64 x 64, [`glow_over_stage`]'s RGB565 (size
/// code 3).
pub const GLOW_CODE: u8 = 3;
/// Quads a frame: the glow, eight reflections, eight pages.
pub const SLOTS: usize = 2 * PAGES + 1;
/// Each card's own colour (RGB565): its plain face before its page has
/// been shown, and run CR1's test cards.
pub const PAGE_COLOURS: [u16; PAGES] = [
    0x3A9F, 0x2D7C, 0x7B5F, 0x5D2A, 0xC2AB, 0x4C9E, 0x2B92, 0x8A3F,
];
/// The stage: near black (the pick, 2026-12-04).
pub const STAGE: u32 = 0xFF04_060A;

/// The ring's look (ui.md "Light and dark, from the start": every colour a
/// light and a dark value, both designed together; R511). The dark look is
/// the black stage as built; the light look the pick of the three light
/// stages (2026-12-05,
/// `docs/design/mockups/ring/stage-light-dark-sheet.jpg`): a pale grey
/// darkening down to the floor, the floor glow's blue kept (an accent),
/// the focus glow in the light accent twin (`rp_shell::look_color`'s for
/// `0xFF66BBFF`), far pages fading toward the pearl as the dark look's
/// fade toward black.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The floor's colour, `0xAARRGGBB` (opaque): the stage below the
    /// floor glow's far edge, what the glow is baked over, the strip under
    /// the 3D area.
    pub stage: u32,
    /// The stage's colour at the top of the view, shaded down to
    /// [`Self::stage`] at the floor glow's far edge (the dark look: the
    /// same, one flat colour).
    pub top: u32,
    /// What a far page fades toward (the light look's wash over it).
    pub fade: u32,
    /// The light look: the depth fade by a wash quad over each page (the
    /// dark look's tint can only darken).
    pub light: bool,
}

impl Look {
    /// The owner's black stage.
    pub const DARK: Self = Self {
        stage: STAGE,
        top: STAGE,
        fade: STAGE,
        light: false,
    };
    /// The owner's light stage: L2, pearl.
    pub const LIGHT: Self = Self {
        stage: 0xFFC4_CCD8,
        top: 0xFFE8_ECF2,
        fade: 0xFFE8_ECF2,
        light: true,
    };

    /// The look for the shell's `light`.
    #[must_use]
    pub const fn of(light: bool) -> Self {
        if light { Self::LIGHT } else { Self::DARK }
    }
}

/// The scene's slots in both looks: the stage's shading (the light look's
/// pearl; none in the dark look), the glow, the pages far to near, a lifted
/// card last ([`PAGE_AT`]), the reflections ([`REFLECTION_AT`]), the pages'
/// washes ([`WASH_AT`]: the light look's depth fade; none in the dark look),
/// then a lifted card's shadow ([`SHADOW_AT`]).
pub const LOOK_SLOTS: usize = SHADOW_AT + 1;

/// The pages' first slot, far to near.
pub const PAGE_AT: usize = 2;
/// The reflections' first slot, page for page.
pub const REFLECTION_AT: usize = PAGE_AT + PAGES;
/// The washes' first slot, page for page.
pub const WASH_AT: usize = REFLECTION_AT + PAGES;
/// The slot of the shadow a lifted card throws; empty with none lifted.
pub const SHADOW_AT: usize = WASH_AT + PAGES;

/// How far apart two pages' depths are (greater is nearer; the stage and
/// the glow lie at 0).
const RANK: u16 = 4_000;

/// The depth of the ring's `layer`: a page's, `k` pages from the farthest,
/// written; what is blended lies half a step over what it goes on (a
/// reflection over the floor, a wash over its page) and writes none.
///
/// The usual way (and ours until R571's 2026-12-25 work) is painter's
/// order: every blended layer after what lies under it and before what
/// hides it. The picture is right, but the 3D core shades a blended layer
/// everywhere it covers, hidden or not (CR3 and CR4 on the X51v), and with
/// a wash between two pages it shades both pages too. With the pages first,
/// each at its own depth (CR3: the same picture on the X51v), a reflection
/// or a wash passes only where its floor or page is seen, so what is hidden
/// is never shaded. The same picture, pixel for pixel
/// (`the_ring_by_depth_is_the_ring_in_painter_s_order`).
const fn at_depth(z: u16, write: bool) -> rp_mbx3d_render::Depth {
    rp_mbx3d_render::Depth {
        mode: rp_mbx3d_render::depth::GREATER,
        write,
        z,
    }
}

/// Page `k`'s depth.
const fn page_depth(k: usize) -> u16 {
    RANK * (k as u16 + 1)
}

/// How far a lifted card rises, comes toward the viewer (the ring's
/// units) and grows, all the way up (R1146, the pick 1A).
const LIFT_UP: f32 = 0.42;
const LIFT_OUT: f32 = 0.30;
const LIFT_GROW: f32 = 0.10;

/// Where each card stands on the ring (R1146: its cards put in another
/// order by hand). A card keeps its number, so its face, its texture and
/// its file on the card stay its own; only its place moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    /// Card `i`'s place, in cards round the ring (between two while it
    /// moves over).
    pub at: [f32; PAGES],
    /// The card lifted out of the ring and how far, 0 to 1.
    pub up: Option<(usize, f32)>,
}

impl Places {
    /// The ring as it ships, nothing lifted.
    pub const REST: Self = Self {
        at: [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
        up: None,
    };

    /// As the screen recorder keeps them: each place, the card lifted (0xFF:
    /// none) and how far, exactly.
    #[must_use]
    pub fn bytes(&self) -> [u8; 37] {
        let mut b = [0u8; 37];
        for (b, p) in b.as_chunks_mut::<4>().0.iter_mut().zip(self.at) {
            *b = p.to_le_bytes();
        }
        let (card, k) = self.up.map_or((0xFF, 0.0), |(c, k)| (c as u8, k));
        b[32] = card;
        b[33..].copy_from_slice(&k.to_le_bytes());
        b
    }

    /// [`Self::bytes`] read back; `None` for anything they can't be.
    #[must_use]
    pub fn of(b: &[u8]) -> Option<Self> {
        let b: &[u8; 37] = b.try_into().ok()?;
        let f = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let at: [f32; PAGES] = core::array::from_fn(|k| f(4 * k));
        let k = f(33);
        let up = match b[32] {
            0xFF => None,
            c if usize::from(c) < PAGES && (0.0..=1.0).contains(&k) => Some((usize::from(c), k)),
            _ => return None,
        };
        at.iter()
            .all(|p| p.is_finite() && p.abs() < 1.0e6)
            .then_some(Self { at, up })
    }

    /// How far card `i` is lifted, 0 to 1.
    fn lift(&self, i: usize) -> f32 {
        match self.up {
            Some((c, k)) if c == i => k,
            _ => 0.0,
        }
    }

    /// Card `i` with the ring turned `spin`: its middle, its edge to the
    /// right (one unit long) and which way it faces.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn frame(&self, spin: f32, i: usize) -> (V3, V3, V3) {
        let th = (self.at[i] - spin) * 2.0 * PI / PAGES as f32;
        let (s, c) = (sin(th), cos(th));
        let k = self.lift(i);
        let out = APOTHEM + LIFT_OUT * k;
        ([out * s, LIFT_UP * k, out * c], [c, 0.0, -s], [s, 0.0, c])
    }

    /// Card `i`'s corners (top left, top right, bottom right, bottom left),
    /// `scale` times its size.
    fn corners(&self, spin: f32, i: usize, scale: f32) -> [V3; 4] {
        let (mid, right, _) = self.frame(spin, i);
        let scale = scale * (1.0 + LIFT_GROW * self.lift(i));
        let u = mul(right, PW / 2.0 * scale);
        let up = [0.0, PH / 2.0 * scale, 0.0];
        [
            add(sub(mid, u), up),
            add(add(mid, u), up),
            sub(add(mid, u), up),
            sub(sub(mid, u), up),
        ]
    }
}

impl Default for Places {
    fn default() -> Self {
        Self::REST
    }
}

/// A page's width and height in the ring's units.
const PW: f32 = 1.0;
const PH: f32 = PW * VIEW_H / W as f32;
/// The ring's radius to a page's middle: 1.3 x edge to edge (gaps).
const APOTHEM: f32 = 1.3 * PW / (2.0 * 0.414_213_57); // tan(pi / 8)
const PI: f32 = core::f32::consts::PI;
/// How far down the floor reflection runs, as a share of the page.
const REFLECT: f32 = 0.55;

/// Square root by Newton's method from a bit-trick start (exact enough
/// for corners, and the same on both sides).
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut y = f32::from_bits((x.to_bits() >> 1) + 0x1FBD_1DF5);
    for _ in 0..4 {
        y = 0.5 * (y + x / y);
    }
    y
}

/// Sine by range reduction to [-pi, pi] and the odd series to x^13.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn sin(x: f32) -> f32 {
    let mut x = x % (2.0 * PI);
    if x > PI {
        x -= 2.0 * PI;
    } else if x < -PI {
        x += 2.0 * PI;
    }
    let x2 = x * x;
    let mut term = x;
    let mut sum = x;
    let mut k = 1.0;
    for _ in 0..6 {
        term *= -x2 / ((2.0 * k) * (2.0 * k + 1.0));
        sum += term;
        k += 1.0;
    }
    sum
}

/// Cosine, by [`sin`].
#[must_use]
pub fn cos(x: f32) -> f32 {
    sin(x + PI / 2.0)
}

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> V3 {
    mul(a, 1.0 / sqrt(dot(a, a)))
}

/// A camera: where it is, its forward, right and up, and its focal length
/// in pixels.
#[derive(Clone, Copy, Debug)]
pub struct Cam {
    eye: V3,
    f: V3,
    r: V3,
    u: V3,
    focal: f32,
}

impl Cam {
    /// A camera at `eye` looking at `target`, `focal` its focal length
    /// in pixels.
    #[must_use]
    pub fn look(eye: V3, target: V3, focal: f32) -> Self {
        let f = norm(sub(target, eye));
        let r = norm(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(r, f);
        Self {
            eye,
            f,
            r,
            u,
            focal,
        }
    }

    /// Screen x, y (pixels) and the view depth of `p`.
    fn project(&self, p: V3) -> (f32, f32, f32) {
        let d = sub(p, self.eye);
        let z = dot(d, self.f);
        (
            W as f32 / 2.0 + self.focal * dot(d, self.r) / z,
            TOP + VIEW_H / 2.0 - self.focal * dot(d, self.u) / z,
            z,
        )
    }
}

/// The level camera: `pull` 0, the front page fills the window exactly.
#[must_use]
pub fn level(pull: f32) -> Cam {
    let d = 1.0 / (1.0 - pull * 0.6);
    Cam::look([0.0, 0.0, APOTHEM + d], [0.0, 0.0, 0.0], W as f32 / PW)
}

/// The overview: up 27 degrees and back, the whole ring in view.
#[must_use]
pub fn overview() -> Cam {
    let t = 27.0 * PI / 180.0;
    let dist = 4.7;
    Cam::look(
        [0.0, dist * sin(t), dist * cos(t)],
        [0.0, -0.2, 0.25],
        W as f32 * 1.2,
    )
}

/// The swoop from `a` to `b`, `s` 0 to 1, eased (smootherstep).
#[must_use]
pub fn swoop(a: &Cam, b: &Cam, s: f32) -> Cam {
    between(a, b, s * s * s * (s * (6.0 * s - 15.0) + 10.0))
}

/// The camera `s` of the way from `a` to `b` (0 to 1, not eased: a
/// gesture or a spring drives it).
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn between(a: &Cam, b: &Cam, s: f32) -> Cam {
    let eye = add(a.eye, mul(sub(b.eye, a.eye), s));
    let ta = add(a.eye, mul(a.f, 3.0));
    let tb = add(b.eye, mul(b.f, 3.0));
    Cam::look(
        eye,
        add(ta, mul(sub(tb, ta), s)),
        a.focal + (b.focal - a.focal) * s,
    )
}

/// Page `page`'s texel `(x, y)`, RGB565: a card that shows its place (a
/// title bar, a 40-pixel grid, the page's number as bars, a fine checker
/// that shimmers if minified badly) in the page's own colour.
#[must_use]
pub fn texel(page: usize, x: u32, y: u32) -> u16 {
    const BODY: [u16; PAGES] = PAGE_COLOURS;
    if x >= PAGE_W || y >= PAGE_H {
        return 0;
    }
    if y < 48 {
        return if (12..36).contains(&y) && (16..16 + 24 * (page as u32 + 1)).contains(&x) {
            0xFFFF
        } else {
            0x18E3
        };
    }
    if x.is_multiple_of(40) || y.is_multiple_of(40) {
        return 0xDEFB;
    }
    if (100..300).contains(&y) && x >= 40 && x < 40 + 40 * (page as u32 + 1) && (x - 40) % 40 < 30 {
        return 0xFFFF;
    }
    if (380..540).contains(&y) && (300..460).contains(&x) {
        return if (x / 2 + y / 2).is_multiple_of(2) {
            0x0000
        } else {
            0xFFFF
        };
    }
    BODY[page]
}

/// The half-size picture's texel `(x, y)`: the 2 x 2 average of the
/// page's texels, each channel (as `0x644`'s box, truncated).
#[must_use]
pub fn half_texel(page: usize, x: u32, y: u32) -> u16 {
    let t = [
        texel(page, 2 * x, 2 * y),
        texel(page, 2 * x + 1, 2 * y),
        texel(page, 2 * x, 2 * y + 1),
        texel(page, 2 * x + 1, 2 * y + 1),
    ];
    let ch =
        |sh: u32, m: u16| (t.iter().map(|&v| u32::from((v >> sh) & m)).sum::<u32>() / 4) as u16;
    ch(11, 31) << 11 | ch(5, 63) << 5 | ch(0, 31)
}

/// The floor glow's texel `(x, y)` as the ring draws it: [`glow`] blended
/// once, here, over the stage at the quad's alpha (0xC0), in RGB565 and
/// drawn opaque. The stage is one flat colour, so the pixels are the
/// blend's; opaque, the 3D core's hidden-surface pass skips it under the
/// pages, where a blended layer is shaded everywhere (CR3, 2026-12-04: the
/// blended glow cost 5-6 ms a frame at 149.50 / 2).
#[must_use]
pub fn glow_over_stage(x: u32, y: u32) -> u16 {
    glow_over(Look::DARK, x, y)
}

/// [`glow_over_stage`] over the light look's floor, the glow at 0x80
/// rather than 0xC0 (a pale blue pool on the pearl floor, as the mock-up
/// `stage-light-dark-sheet.jpg`'s L2).
#[must_use]
pub fn glow_over_light_stage(x: u32, y: u32) -> u16 {
    glow_over(Look::LIGHT, x, y)
}

fn glow_over(look: Look, x: u32, y: u32) -> u16 {
    let t = u32::from(glow(x, y));
    let strength = if look.light { 0x80 } else { 0xC0 };
    let a = ((t >> 12) & 15) * 17 * strength / 255;
    let mix = |src: u32, dst: u32| (src * a + dst * (255 - a) + 127) / 255;
    let ch = |sh: u32, st: u32| mix(((t >> sh) & 15) * 17, (look.stage >> st) & 0xFF);
    let (r, g, b) = (ch(8, 16), ch(4, 8), ch(0, 0));
    ((r >> 3) << 11 | (g >> 2) << 5 | b >> 3) as u16
}

/// The floor glow's texel `(x, y)`, ARGB4444: blue, its alpha falling off
/// from the middle.
#[must_use]
pub fn glow(x: u32, y: u32) -> u16 {
    let (dx, dy) = (x as i32 * 2 - 63, y as i32 * 2 - 63);
    let r2 = (dx * dx + dy * dy) as u32;
    let a = 15u32.saturating_sub(r2 * 15 / (63 * 63));
    (a << 12 | 0x3 << 8 | 0x7 << 4 | 0xD) as u16
}

/// The focus glow's texture: 64 x 64 (size code 3), ARGB4444.
pub const HALO_CODE: u8 = 3;
/// The focus glow's quad: this many times the card's size, in its plane.
pub const HALO_SCALE: f32 = 1.2;

/// The focus glow's texel `(x, y)`, ARGB4444: clear over the card (the
/// middle `1 / HALO_SCALE` of the quad), our selection blue fading out
/// from its edge (the Aero look's glow, not a flat frame).
#[must_use]
pub fn halo_texel(x: u32, y: u32) -> u16 {
    halo_in(0x6BF, x, y)
}

/// [`halo_texel`] in the light look's accent twin (`0xFF437DAB`, 4444).
#[must_use]
pub fn halo_light_texel(x: u32, y: u32) -> u16 {
    halo_in(0x47A, x, y)
}

fn halo_in(rgb: u32, x: u32, y: u32) -> u16 {
    let edge = 0.5 / HALO_SCALE;
    let at = |c: u32| ((c as f32 + 0.5) / 64.0 - 0.5).abs();
    let out = (at(x) - edge).max(at(y) - edge).max(0.0);
    let k = 1.0 - out / (0.5 - edge);
    let a = if at(x) <= edge && at(y) <= edge {
        0
    } else {
        (15.0 * k * k) as u32
    };
    (a << 12 | rgb) as u16
}

/// A lifted card's shadow's texture: 32 x 32 (size code 2), ARGB4444, 2 KB.
pub const SHADOW_CODE: u8 = 2;

/// The shadow's texel `(x, y)`: whole under the card (the glow's is clear
/// there, so a shadow made of it showed a gap), fading out round it over
/// [`HALO_SCALE`]'s border.
#[must_use]
pub fn shadow_texel(x: u32, y: u32) -> u16 {
    let edge = 0.5 / HALO_SCALE;
    let out = |c: u32| (((c as f32 + 0.5) / 32.0 - 0.5).abs() - edge).max(0.0) / (0.5 - edge);
    let (a, b) = (1.0 - out(x), 1.0 - out(y));
    ((15.0 * a * a * b * b) as u16) << 12
}

/// The glow round card `i` (the card in focus) seen by `cam`, the ring
/// turned `spin`: a quad [`HALO_SCALE`] times the card in its plane, `tex`
/// [`halo_texel`]'s, blended; drawn after the ring's quads. `None` when the
/// card faces away or is behind the camera.
#[must_use]
pub fn halo(cam: &Cam, spin: f32, places: &Places, i: usize, tex: Texture) -> Option<Draw> {
    round_card(cam, spin, places, i, tex, (0.0, 0.0), 0xFFFF_FFFF)
}

/// `tex` round card `i`, moved `by` pixels and tinted: its glow, or a
/// lifted card's shadow.
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
fn round_card(
    cam: &Cam,
    spin: f32,
    places: &Places,
    i: usize,
    tex: Texture,
    by: (f32, f32),
    tint: u32,
) -> Option<Draw> {
    let (mid, _, n) = places.frame(spin, i);
    if dot(n, norm(sub(cam.eye, mid))) <= 0.05 {
        return None;
    }
    let p = places.corners(spin, i, HALO_SCALE).map(|q| cam.project(q));
    if p.iter().any(|q| q.2 <= 0.05) {
        return None;
    }
    Some(
        Draw {
            corners: p.map(|(x, y, z)| point((x + by.0, y + by.1, z))),
            paint: Paint::Projected {
                tex,
                uv: [(0, 0), (UV_ONE, 0), (UV_ONE, UV_ONE), (0, UV_ONE)],
                tints: [tint; 4],
                rhw: projected_rhw(p.map(|q| q.2)),
            },
            blend: None,
            depth: None,
            alpha: None,
        }
        .over(),
    )
}

/// A corner on the screen, clamped far off (the core draws corners 6
/// million pixels away right: R289).
fn point((x, y, _): (f32, f32, f32)) -> Point {
    let c = |v: f32| (v.clamp(-1.0e6, 1.0e6) * SUB as f32) as i32;
    Point { x: c(x), y: c(y) }
}

fn grey(shade: f32, alpha: u32) -> u32 {
    let c = (shade.clamp(0.0, 1.0) * 255.0) as u32;
    alpha << 24 | c << 16 | c << 8 | c
}

/// The ring seen by `cam`, turned by `spin` pages, as the renderer's
/// slots in painter's order (the glow, the reflections far to near, the
/// pages far to near); a quad with a corner behind the camera is left out.
/// `pages` the page textures, `halves` their half-size pictures (a page
/// drawn narrower than [`HALF_BELOW_PX`] takes its own), `glow_tex` the
/// floor's.
#[must_use]
pub fn scene(
    cam: &Cam,
    spin: f32,
    pages: &[Texture; PAGES],
    halves: Option<&[Texture; PAGES]>,
    glow_tex: Texture,
) -> [Option<Draw>; SLOTS] {
    let all = scene_in(
        Look::DARK,
        cam,
        spin,
        &Places::REST,
        pages,
        halves,
        (glow_tex, glow_tex, glow_tex),
    );
    let mut out = [None; SLOTS];
    // (painter's order, as the bench timed it)
    let flat = |d: Option<Draw>| d.map(|d| Draw { depth: None, ..d });
    out[0] = all[1];
    for k in 0..PAGES {
        out[1 + k] = flat(all[REFLECTION_AT + k]);
        out[1 + PAGES + k] = flat(all[PAGE_AT + k]);
    }
    out
}

/// [`scene`] in `look`: slots [`LOOK_SLOTS`], what is solid first and what
/// is blended after it, by depth ([`PAGE_AT`]); each page has its wash
/// (`wash_tex`, white, tinted the stage at the fade's alpha: the
/// light look's fade toward its stage, as the reflections' path draws on
/// the X51v; none in the dark look, whose tint darkens). `places` where the
/// cards stand; a lifted card is drawn over the rest, its shadow
/// (`shadow_tex`, [`shadow_texel`]'s) under it.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn scene_in(
    look: Look,
    cam: &Cam,
    spin: f32,
    places: &Places,
    pages: &[Texture; PAGES],
    halves: Option<&[Texture; PAGES]>,
    texs: (Texture, Texture, Texture),
) -> [Option<Draw>; LOOK_SLOTS] {
    let mut out = [None; LOOK_SLOTS];
    scene_each(look, cam, spin, places, pages, halves, texs, &mut |k, d| {
        out[k] = d;
    });
    out
}

/// [`scene_in`] slot by slot: `put(slot, draw)` once for every slot (none
/// for a quad not drawn), so no caller holds the whole scene (25 draws,
/// 4.4 KB: the stack rule).
#[allow(clippy::too_many_arguments)]
#[cfg_attr(target_os = "none", optimize(size))]
#[inline(never)]
pub fn scene_each(
    look: Look,
    cam: &Cam,
    spin: f32,
    places: &Places,
    pages: &[Texture; PAGES],
    halves: Option<&[Texture; PAGES]>,
    (glow_tex, wash_tex, shadow_tex): (Texture, Texture, Texture),
    put: &mut dyn FnMut(usize, Option<Draw>),
) {
    let floor = -PH / 2.0;
    // Each page's centre, its right-pointing edge, its normal, its depth.
    let mut order = [(0.0f32, 0usize); PAGES];
    let mut frames = [([0.0f32; 3], [0.0f32; 3], [0.0f32; 3]); PAGES];
    for (i, f) in frames.iter_mut().enumerate() {
        *f = places.frame(spin, i);
        order[i] = (dot(sub(f.0, cam.eye), cam.f), i);
    }
    // Far first (insertion sort: the same order on both sides).
    for k in 1..PAGES {
        let mut j = k;
        while j > 0 && order[j - 1].0 < order[j].0 {
            order.swap(j - 1, j);
            j -= 1;
        }
    }
    let (near, far) = (order[PAGES - 1].0, order[0].0);
    // A lifted card over all the others, wherever it stands.
    if let Some(at) = places
        .up
        .and_then(|(c, _)| order.iter().position(|o| o.1 == c))
    {
        order[at..].rotate_left(1);
    }
    let depth_shade = |z: f32| 1.0 - 0.55 * (z - near) / (far - near).max(1e-6);
    let u1 = UV_ONE * PAGE_W as i32 / STRIDE as i32;
    let v1 = (i64::from(UV_ONE) * i64::from(PAGE_H) / (i64::from(STRIDE) << TALLER)) as i32;
    let v_reflect = (i64::from(v1) * ((1.0 - REFLECT) * 1000.0) as i64 / 1000) as i32;
    // The half-size pictures' corners: the same share of their textures.
    let hu1 = UV_ONE * HALF_W as i32 / HALF_STRIDE as i32;
    let hv1 = (i64::from(UV_ONE) * i64::from(HALF_H) / (i64::from(HALF_STRIDE) << TALLER)) as i32;
    let hv_reflect = (i64::from(hv1) * ((1.0 - REFLECT) * 1000.0) as i64 / 1000) as i32;
    let quad = |corners: [V3; 4], tex: Texture, uv: [(i32, i32); 4], tints: [u32; 4]| {
        let p = corners.map(|c| cam.project(c));
        if p.iter().any(|c| c.2 <= 0.05) {
            return None;
        }
        Some(Draw {
            corners: p.map(point),
            paint: Paint::Projected {
                tex,
                uv,
                tints,
                rhw: projected_rhw(p.map(|c| c.2)),
            },
            blend: None,
            depth: None,
            alpha: None,
        })
    };
    // The floor's glow: a square under the ring, opaque, blended over the
    // stage beforehand (`glow_over_stage`).
    let g = APOTHEM * 1.5;
    // The stage's shading (the light look's pearl): an opaque quad from
    // the view's top down to the glow's far edge, the top colour to the
    // floor's, the white wash texture tinted per corner (the pages' own
    // path); below it the background, the floor's colour, which the glow
    // is baked over, so its edges meet the floor exactly.
    let shade_to = cam.project([0.0, floor, -g]).1;
    let backdrop = (look.top != look.stage && shade_to > TOP).then(|| {
        let bottom = shade_to.min(TOP + VIEW_H);
        let at = |x: f32, y: f32| point((x, y, 1.0));
        Draw {
            corners: [
                at(0.0, TOP),
                at(W as f32, TOP),
                at(W as f32, bottom),
                at(0.0, bottom),
            ],
            paint: Paint::Projected {
                tex: wash_tex,
                uv: [(0, 0), (UV_ONE, 0), (UV_ONE, UV_ONE), (0, UV_ONE)],
                tints: [look.top, look.top, look.stage, look.stage],
                rhw: projected_rhw([1.0; 4]),
            },
            blend: None,
            depth: None,
            alpha: None,
        }
    });
    put(0, backdrop);
    put(
        1,
        quad(
            [
                [-g, floor, -g],
                [g, floor, -g],
                [g, floor, g],
                [-g, floor, g],
            ],
            glow_tex,
            [(0, 0), (UV_ONE, 0), (UV_ONE, UV_ONE), (0, UV_ONE)],
            [0xFFFF_FFFF; 4],
        ),
    );
    for (k, &(z, i)) in order.iter().enumerate() {
        let (c, _, n) = frames[i];
        let facing = dot(n, norm(sub(cam.eye, c)));
        let corners = places.corners(spin, i, 1.0);
        let [tl, tr, br, bl] = corners;
        let up = places.lift(i);
        // Lifted, it leaves the ring's dimness for the full light.
        let lit_up = |v: f32| v + (1.0 - v) * up;
        let shade = depth_shade(z);
        // The picture for its size on the screen: its top edge's width.
        let wide = (cam.project(tr).0 - cam.project(tl).0).abs();
        let (tex, u1, v1, v_reflect) = match halves {
            Some(h) if wide < HALF_BELOW_PX => (h[i], hu1, hv1, hv_reflect),
            _ => (pages[i], u1, v1, v_reflect),
        };
        if facing > 0.05 {
            // The reflection: the page's foot mirrored down the floor (in
            // the light look faded by its alpha alone, into the light
            // stage, never darkened). A lifted card's slides down the floor
            // as far as the card has risen, fainter, and back as it lands:
            // never switched on or off (2026-12-25).
            let drop = [0.0, -PH * REFLECT, 0.0];
            let sunk = |p: V3| [p[0], 2.0 * floor - p[1], p[2]];
            let (bl, br) = if up > 0.0 {
                (sunk(bl), sunk(br))
            } else {
                (bl, br)
            };
            let there = 0x60 as f32 * shade * facing * (1.0 - 0.55 * up);
            let (lit, a) = if look.light {
                (1.0, there as u32)
            } else {
                (shade, there as u32)
            };
            put(
                REFLECTION_AT + k,
                quad(
                    [bl, br, add(br, drop), add(bl, drop)],
                    tex,
                    [(0, v1), (u1, v1), (u1, v_reflect), (0, v_reflect)],
                    [grey(lit, a), grey(lit, a), grey(lit, 0), grey(lit, 0)],
                )
                .map(|d| d.over().with_depth(at_depth(RANK / 2, false))),
            );
        } else {
            put(REFLECTION_AT + k, None);
        }
        // The shadow a lifted card (always the nearest) throws on all it is
        // over, washes and reflections too: it lies between that card and
        // the rest, so nothing of it is shaded under the card.
        if k == PAGES - 1 {
            let shadow = (up > 0.0)
                .then(|| {
                    let by = (9.0 * up, 16.0 * up);
                    let a = (150.0 * up) as u32;
                    round_card(cam, spin, places, i, shadow_tex, by, a << 24 | 0xFF_FFFF)
                })
                .flatten()
                .map(|d| d.with_depth(at_depth(page_depth(k) - RANK / 2, false)));
            put(SHADOW_AT, shadow);
        }
        let depth = corners.map(|p| lit_up(depth_shade(dot(sub(p, cam.eye), cam.f))));
        let tints = depth.map(|s| {
            if look.light {
                // The angle's light kept, softer (a turned page lit less);
                // the depth in the wash below.
                let t = if facing > 0.0 {
                    0.6 + 0.4 * lit_up(0.35 + 0.65 * facing)
                } else {
                    1.0
                };
                grey(t, 0xFF)
            } else if facing > 0.0 {
                grey(s * lit_up(0.35 + 0.65 * facing), 0xFF)
            } else {
                // Its back: the page through dark glass.
                let s = s * 0.5;
                0xFF00_0000
                    | ((s * 90.0) as u32) << 16
                    | ((s * 130.0) as u32) << 8
                    | (s * 200.0) as u32
            }
        });
        let uv = if facing > 0.0 {
            [(0, 0), (u1, 0), (u1, v1), (0, v1)]
        } else {
            [(u1, 0), (0, 0), (0, v1), (u1, v1)]
        };
        put(
            PAGE_AT + k,
            quad(corners, tex, uv, tints).map(|d| d.with_depth(at_depth(page_depth(k), true))),
        );
        let mut wash = None;
        if look.light {
            // The fade toward the light stage: the stage blended over the
            // page, at each corner's depth (`1 - shade` of the dark look's
            // 0.55 at the back), a back through frosted glass (0.6 of the
            // stage more).
            let alpha = depth.map(|s| {
                let f = (1.0 - s).clamp(0.0, 1.0);
                let f = if facing > 0.0 {
                    f
                } else {
                    1.0 - 0.4 * (1.0 - f)
                };
                (f * 255.0) as u32
            });
            if alpha.iter().any(|&a| a >= 8) {
                let rgb = look.fade & 0x00FF_FFFF;
                wash = quad(
                    corners,
                    wash_tex,
                    [(0, 0), (UV_ONE, 0), (UV_ONE, UV_ONE), (0, UV_ONE)],
                    alpha.map(|a| a << 24 | rgb),
                )
                .map(|d| {
                    d.over()
                        .with_depth(at_depth(page_depth(k) + RANK / 2, false))
                });
            }
        }
        put(WASH_AT + k, wash);
    }
}

/// A texture for the host tests.
#[cfg(test)]
pub(crate) fn tests_tex() -> Texture {
    Texture::rows_at(0, CODE, TALLER, rp_mbx3d_render::format::RGB565)
}

#[cfg(test)]
mod look_tests {
    use super::*;

    fn tex(k: u32) -> Texture {
        Texture::rows_at(k, CODE, TALLER, rp_mbx3d_render::format::RGB565)
    }

    fn ring(look: Look, cam: &Cam) -> [Option<Draw>; LOOK_SLOTS] {
        let pages: [Texture; PAGES] = core::array::from_fn(|k| tex(k as u32));
        scene_in(
            look,
            cam,
            0.0,
            &Places::REST,
            &pages,
            None,
            (tex(20), tex(21), tex(22)),
        )
    }

    fn alphas(d: &Draw) -> [u32; 4] {
        match d.paint {
            Paint::Projected { tints, .. } => tints.map(|t| t >> 24),
            _ => panic!("a projected quad"),
        }
    }

    /// Both looks designed together (ui.md, R511): the dark look draws no
    /// wash (its tint darkens toward the black stage, as built), and
    /// `scene` is exactly its slots; the light look washes every far page
    /// toward its own stage, the farthest most, the front page least,
    /// and never darkens a page by its depth.
    #[test]
    fn the_light_ring_fades_toward_its_own_stage_and_the_dark_one_is_as_built() {
        for cam in [overview(), level(0.6)] {
            let dark = ring(Look::DARK, &cam);
            for k in 0..PAGES {
                assert!(dark[WASH_AT + k].is_none(), "no wash in the dark look");
            }
            let pages: [Texture; PAGES] = core::array::from_fn(|k| tex(k as u32));
            let old = scene(&cam, 0.0, &pages, None, tex(20));
            for k in 0..PAGES {
                let page = dark[PAGE_AT + k].map(|d| Draw { depth: None, ..d });
                assert_eq!(old[1 + PAGES + k], page);
            }
            assert!(dark[0].is_none(), "the black stage is one colour");
            let light = ring(Look::LIGHT, &cam);
            // The pearl shaded from the top down to the floor, opaque.
            let back = light[0].expect("the pearl's shading");
            let Paint::Projected { tints, .. } = back.paint else {
                panic!()
            };
            assert_eq!(
                tints,
                [
                    Look::LIGHT.top,
                    Look::LIGHT.top,
                    Look::LIGHT.stage,
                    Look::LIGHT.stage
                ]
            );
            assert!(back.blend.is_none());
            let washes: std::vec::Vec<u32> = (0..PAGES)
                .map(|k| light[WASH_AT + k].map_or(0, |d| alphas(&d).iter().sum::<u32>()))
                .collect();
            assert!(washes[0] > 0, "the farthest page washed toward the stage");
            // The front page all but as it is (its far corners a touch, as
            // the dark look darkens them a touch).
            assert!(washes[PAGES - 1] * 8 < washes[0], "{washes:?}");
            for k in 0..PAGES {
                if let Some(d) = light[WASH_AT + k] {
                    let Paint::Projected { tints, .. } = d.paint else {
                        panic!()
                    };
                    assert!(
                        tints
                            .iter()
                            .all(|t| t & 0xFF_FFFF == Look::LIGHT.fade & 0xFF_FFFF)
                    );
                    assert!(d.blend.is_some(), "blended over its page");
                }
                if let Some(d) = light[PAGE_AT + k] {
                    let Paint::Projected { tints, .. } = d.paint else {
                        panic!()
                    };
                    // No depth darkening: the angle's light alone, at
                    // least 0.6 of white.
                    assert!(tints.iter().all(|t| t & 0xFF >= 0x99), "{tints:08X?}");
                }
            }
        }
    }

    /// R1146: a card lifted out of the ring is drawn last, over its shadow;
    /// its reflection slides down the floor and grows fainter with it, in
    /// steps no larger than the card's own, and is never switched on or off
    /// (2026-12-25: it).
    #[test]
    fn a_lifted_card_is_over_the_rest_and_its_reflection_goes_with_it() {
        for look in [Look::DARK, Look::LIGHT] {
            let cam = overview();
            let pages: [Texture; PAGES] = core::array::from_fn(|k| tex(k as u32));
            let at = |d: &Draw| match d.paint {
                Paint::Projected { tex, .. } => tex.at,
                _ => panic!(),
            };
            let mut last: Option<(i32, i32, u32)> = None;
            let rest = ring(look, &cam);
            for step in 0..=20 {
                let k = step as f32 / 20.0;
                let places = Places {
                    up: Some((0, k)),
                    ..Places::REST
                };
                let all = scene_in(
                    look,
                    &cam,
                    0.0,
                    &places,
                    &pages,
                    None,
                    (tex(20), tex(21), tex(22)),
                );
                if step == 0 {
                    assert_eq!(all, rest, "not yet lifted: the ring as it was");
                }
                let card = all[PAGE_AT + PAGES - 1].unwrap();
                assert_eq!(at(&card), 0, "the lifted card is the nearest");
                let z = |d: &Draw| d.depth.unwrap().z;
                assert!(
                    all[PAGE_AT..PAGE_AT + PAGES - 1]
                        .iter()
                        .flatten()
                        .all(|d| z(d) < z(&card)),
                    "over the rest"
                );
                if step > 0 {
                    let shadow = all[SHADOW_AT].expect("its shadow under it");
                    assert_eq!(at(&shadow), 22);
                    assert!(shadow.blend.is_some());
                    let next = z(&all[PAGE_AT + PAGES - 2].unwrap());
                    assert!(next < z(&shadow) && z(&shadow) < z(&card));
                }
                let floor = all[REFLECTION_AT..WASH_AT]
                    .iter()
                    .flatten()
                    .find(|d| at(d) == 0)
                    .expect("its reflection, at every height");
                let now = (card.corners[3].y, floor.corners[0].y, alphas(floor)[0]);
                if let Some(was) = last {
                    assert!(now.0 < was.0, "the card rises");
                    assert!(now.1 > was.1, "its reflection sinks");
                    assert!(now.2 <= was.2 && was.2 - now.2 <= 6, "{was:?} {now:?}");
                    assert!(now.1 - was.1 <= 12 * SUB, "no jump: {was:?} {now:?}");
                }
                last = Some(now);
            }
            assert!(last.unwrap().2 > 0, "fainter, never gone");
        }
    }

    #[test]
    fn places_come_back_from_a_recording_as_they_were() {
        let mut p = Places::REST;
        assert_eq!(Places::of(&p.bytes()), Some(p));
        p.at = [-3.25, 9.1, 2.0, 0.3, 4.0, 5.0, 6.0, 7.0];
        p.up = Some((6, 0.37));
        assert_eq!(Places::of(&p.bytes()), Some(p));
        assert_eq!(Places::of(&p.bytes()[..36]), None);
        let mut bad = p.bytes();
        bad[32] = 8;
        assert_eq!(Places::of(&bad), None);
        bad = p.bytes();
        bad[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(Places::of(&bad), None);
    }

    /// A card in another's place is drawn exactly as that place's was, with
    /// its own picture.
    #[test]
    fn two_cards_changed_over_are_each_other_s_quads_with_their_own_pictures() {
        let cam = overview();
        let pages: [Texture; PAGES] = core::array::from_fn(|k| tex(k as u32));
        let mut places = Places::REST;
        places.at.swap(2, 5);
        let texs = (tex(20), tex(21), tex(22));
        let was = ring(Look::DARK, &cam);
        let now = scene_in(Look::DARK, &cam, 0.0, &places, &pages, None, texs);
        for (a, b) in was.iter().zip(&now) {
            let (Some(a), Some(b)) = (a, b) else {
                assert_eq!(a, b);
                continue;
            };
            assert_eq!(a.corners, b.corners);
            let of = |d: &Draw| match d.paint {
                Paint::Projected { tex, .. } => tex.at,
                _ => panic!(),
            };
            let want = match of(a) {
                2 => 5,
                5 => 2,
                n => n,
            };
            assert_eq!(of(b), want);
        }
    }

    /// What the 3D core shades of the blended layers, counted a dot every 4
    /// pixels: all they cover in painter's order (CR3 and CR4 on the X51v),
    /// and by depth only what is seen.
    #[test]
    fn hidden_washes_and_reflections_are_not_shaded() {
        let inside = |d: &Draw, x: i32, y: i32| {
            (0..4).all(|i| {
                let (a, b) = (d.corners[i], d.corners[(i + 1) % 4]);
                i64::from(b.x - a.x) * i64::from(y - a.y)
                    >= i64::from(b.y - a.y) * i64::from(x - a.x)
            }) || (0..4).all(|i| {
                let (a, b) = (d.corners[i], d.corners[(i + 1) % 4]);
                i64::from(b.x - a.x) * i64::from(y - a.y)
                    <= i64::from(b.y - a.y) * i64::from(x - a.x)
            })
        };
        // (the most still shaded, a percent of before: the ring as it opens,
        // is pulled down and rests)
        for (cam, most) in [
            (level(0.0), 0),
            (level(0.3), 35),
            (level(0.6), 65),
            (level(1.0), 75),
            (overview(), 95),
        ] {
            let s = ring(Look::LIGHT, &cam);
            let (mut before, mut now) = (0u32, 0u32);
            for y in (TOP as i32..(TOP + VIEW_H) as i32).step_by(4) {
                for x in (0..W as i32).step_by(4) {
                    let (x, y) = (x * SUB, y * SUB);
                    let mut z = 0;
                    for d in s.iter().flatten().filter(|d| inside(d, x, y)) {
                        match (d.depth, d.blend.is_some()) {
                            (Some(dp), false) => z = z.max(dp.z),
                            (Some(dp), true) => {
                                before += 1;
                                now += u32::from(dp.z > z);
                            }
                            _ => {}
                        }
                    }
                }
            }
            assert!(now * 100 <= before * most, "{before} before, {now} now");
        }
    }

    /// The floor glow is baked over each look's own stage: its corners are
    /// the stage (RGB565), its middle blue in both.
    #[test]
    fn each_look_s_glow_lies_on_its_own_stage() {
        let to565 =
            |c: u32| (((c >> 19) & 31) << 11 | ((c >> 10) & 63) << 5 | ((c >> 3) & 31)) as u16;
        assert_eq!(glow_over_stage(0, 0), to565(STAGE));
        assert_eq!(glow_over_light_stage(0, 0), to565(Look::LIGHT.stage));
        for t in [glow_over_stage(32, 32), glow_over_light_stage(32, 32)] {
            let (r, b) = (t >> 11, t & 31);
            assert!(b > r, "blue in the middle: {t:04X}");
        }
        // A lifted card's shadow: whole under it, gone at the rim, black.
        assert_eq!(shadow_texel(16, 16), 0xF000);
        assert_eq!(shadow_texel(0, 16) >> 12, 0);
        assert!((0..32).all(|k| shadow_texel(k, k) & 0xFFF == 0));
        // The focus glow in each look's accent.
        assert_eq!(halo_texel(0, 0) & 0xFFF, 0x6BF);
        assert_eq!(halo_light_texel(0, 0) & 0xFFF, 0x47A);
    }
}
