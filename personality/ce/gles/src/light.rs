//! Lights and materials.
//!
//! Iterate. The textbook way takes each corner's normal into the eye's
//! space (nine multiplies, and a root to make it one long again) and lights
//! it there. Here the lights are taken into the model's space, once a
//! draw: a far light on a corner is then one product of three, and a normal
//! that is nearly one long is put right without a root.
//!
//! Right where the model is turned and scaled alike in every way, as games'
//! are; a stretched one is lit a little off where the game asks for its
//! normals to be made one long. A lamp's cone isn't here yet
//! ([`crate::miss::CONES`]).

use crate::matrix::{Matrix, divide, part};
use crate::words::*;

/// Colours here are 16.16, red, green, blue and alpha.
pub type Colour = [i32; 4];

const ONE: i32 = 1 << 16;
/// The way to a light is kept with this many bits after the point.
const WAY: u32 = 28;

/// A `GL_LIGHTi`, its place in the eye's space.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// `GL_LIGHTi` is on.
    pub on: bool,
    ambient: Colour,
    diffuse: Colour,
    specular: Colour,
    /// The way to it (28 bits, one long), or where it is (16.16).
    at: [i64; 3],
    near: bool,
    /// How it fades: with nothing, the way there, and its square.
    fade: [i32; 3],
}

impl Light {
    const fn new(white: bool) -> Self {
        let c = if white { [ONE; 4] } else { [0, 0, 0, ONE] };
        Self {
            on: false,
            ambient: [0, 0, 0, ONE],
            diffuse: c,
            specular: c,
            at: [0, 0, 1 << WAY],
            near: false,
            fade: [ONE, 0, 0],
        }
    }
}

/// `GL_FRONT_AND_BACK`'s material.
#[derive(Clone, Copy, Debug)]
struct Material {
    ambient: Colour,
    diffuse: Colour,
    specular: Colour,
    emission: Colour,
    shine: i32,
}

/// All that lights a scene.
#[derive(Debug)]
pub struct Lights {
    /// `GL_LIGHTING`.
    pub on: bool,
    /// `GL_COLOR_MATERIAL`: the corner's colour is the material's.
    pub by_colour: bool,
    /// `GL_NORMALIZE` or `GL_RESCALE_NORMAL`.
    pub unit: bool,
    /// `GL_LIGHT0` and on.
    pub all: [Light; 8],
    material: Material,
    ambient: Colour,
}

impl Default for Lights {
    fn default() -> Self {
        let grey = |v: i32| [v, v, v, ONE];
        Self {
            on: false,
            by_colour: false,
            unit: false,
            all: core::array::from_fn(|k| Light::new(k == 0)),
            material: Material {
                ambient: grey(ONE / 5),
                diffuse: grey(ONE / 5 * 4),
                specular: [0, 0, 0, ONE],
                emission: [0, 0, 0, ONE],
                shine: 0,
            },
            ambient: grey(ONE / 5),
        }
    }
}

impl Lights {
    /// `glLightxv`, the model as it is. None: no such thing; `Some(false)`:
    /// a cone.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn light(&mut self, k: u32, what: u32, v: Colour, model: &Matrix) -> Option<bool> {
        let l = self.all.get_mut(k as usize)?;
        match what {
            AMBIENT => l.ambient = v,
            DIFFUSE => l.diffuse = v,
            SPECULAR => l.specular = v,
            POSITION => {
                let p = [0, 1, 2].map(|r| model.row(r, v));
                l.near = v[3] != 0;
                l.at = if l.near {
                    // (its w is one, as good as always)
                    p.map(|p| i64::from(crate::shifted(p, model.q)))
                } else {
                    one_long(p)
                };
            }
            FADES..=FADES_LAST => l.fade[(what - FADES) as usize] = v[0].max(0),
            // (a cone of half a turn is none)
            SPOT_CUTOFF => return Some(v[0] >= 180 << 16),
            SPOT_DIRECTION | SPOT_EXPONENT => {}
            _ => return None,
        }
        Some(true)
    }

    /// `glMaterialxv`; false: no such thing.
    pub fn material(&mut self, what: u32, v: Colour) -> bool {
        let m = &mut self.material;
        match what {
            AMBIENT => m.ambient = v,
            DIFFUSE => m.diffuse = v,
            AMBIENT_AND_DIFFUSE => (m.ambient, m.diffuse) = (v, v),
            SPECULAR => m.specular = v,
            EMISSION => m.emission = v,
            SHININESS => m.shine = v[0].clamp(0, 128 << 16),
            _ => return false,
        }
        true
    }

    /// `glLightModelxv`'s ambient.
    pub fn ambient(&mut self, v: Colour) {
        self.ambient = v;
    }

    /// Ready for a draw of a model at `model`.
    #[must_use]
    pub fn ready(&self, model: &Matrix) -> Ready {
        let m = &self.material;
        let back = Back::new(model);
        // (the corner's colour comes in at the end, or the material's now)
        let by = |light: Colour, own: Colour| {
            if self.by_colour {
                light
            } else {
                times(light, own)
            }
        };
        let mut r = Ready {
            by_colour: self.by_colour,
            unit: self.unit,
            base: by(self.ambient, m.ambient),
            emission: m.emission,
            alpha: m.diffuse[3],
            shine: (m.shine >> 16) as u32,
            size: back.size,
            grow: match back.size {
                s @ 1.. if !self.unit => ((1_i64 << 32) / s).min(256 << 16) as i32,
                _ => ONE,
            },
            n: 0,
            lights: [Near::default(); 8],
        };
        for l in self.all.iter().filter(|l| l.on) {
            let specular = times(l.specular, m.specular);
            let shines = specular[..3].iter().any(|&c| c > 0);
            let at = if l.near {
                back.place(l.at)
            } else {
                back.way(l.at, self.unit)
            };
            // (half way between the light and the eye, which is at +z)
            let half = one_long([l.at[0], l.at[1], l.at[2] + (1 << WAY)]);
            r.lights[r.n] = Near {
                at,
                near: l.near,
                fade: l.fade,
                ambient: by(l.ambient, m.ambient),
                diffuse: by(l.diffuse, m.diffuse),
                specular: shines.then_some(specular),
                half: back.way(half, self.unit),
                eye: back.way([0, 0, 1 << WAY], true),
            };
            r.n += 1;
        }
        r
    }
}

/// The way back from the eye's space to the model's.
struct Back {
    /// The model's cofactors and determinant, `q` its shift.
    c: [[i64; 3]; 3],
    det: i128,
    q: i32,
    moved: [i64; 3],
    /// How long one of the model's units is in the eye's space, 16.16.
    size: i64,
}

impl Back {
    fn new(model: &Matrix) -> Self {
        let m = |r: usize, c: usize| i64::from(model.m[c * 4 + r]);
        // (cofactors: 57 bits)
        let c = core::array::from_fn(|r| {
            core::array::from_fn(|k| {
                let (a, b) = ((r + 1) % 3, (r + 2) % 3);
                let (d, e) = ((k + 1) % 3, (k + 2) % 3);
                m(a, d) * m(b, e) - m(a, e) * m(b, d)
            })
        });
        let det = (0..3)
            .map(|k| i128::from(m(0, k)) * i128::from(c_at(&c, 0, k)))
            .sum();
        let long = (0..3)
            .map(|r| m(r, 0) * m(r, 0))
            .sum::<i64>()
            .unsigned_abs()
            .isqrt();
        Self {
            c,
            det,
            q: model.q,
            moved: [0, 1, 2].map(|r| i64::from(crate::shifted(m(r, 3) << 16, model.q))),
            size: i64::from(crate::shifted((long as i64) << 16, model.q)),
        }
    }

    /// `v` turned and scaled back.
    fn turned(&self, v: [i64; 3]) -> [i64; 3] {
        if self.det == 0 {
            return [0; 3];
        }
        [0, 1, 2].map(|k| {
            let s: i128 = (0..3)
                .map(|r| i128::from(c_at(&self.c, r, k)) * i128::from(v[r]))
                .sum();
            // (the matrix is m / 2^q: back again is c * 2^q / det)
            let (s, det) = match self.q {
                ..0 => (s, self.det << (-self.q).min(36)),
                q => (s << q.min(36), self.det >> (q - 36).clamp(0, 90)),
            };
            let v = if det == 0 { 0 } else { divide(s, det) };
            v.clamp(-(1 << 44), 1 << 44) as i64
        })
    }

    fn way(&self, v: [i64; 3], unit: bool) -> [i64; 3] {
        let v = self.turned(v);
        if unit { one_long(v) } else { v }
    }

    fn place(&self, v: [i64; 3]) -> [i64; 3] {
        self.turned(core::array::from_fn(|k| v[k] - self.moved[k]))
    }
}

const fn c_at(c: &[[i64; 3]; 3], r: usize, k: usize) -> i64 {
    c[r][k]
}

/// A light in the model's space, its colours by the material's.
#[derive(Clone, Copy, Debug, Default)]
struct Near {
    at: [i64; 3],
    near: bool,
    fade: [i32; 3],
    ambient: Colour,
    diffuse: Colour,
    specular: Option<Colour>,
    half: [i64; 3],
    eye: [i64; 3],
}

/// The lights for one draw.
#[derive(Clone, Copy, Debug)]
pub struct Ready {
    by_colour: bool,
    unit: bool,
    base: Colour,
    emission: Colour,
    alpha: i32,
    shine: u32,
    size: i64,
    /// What a lamp's product is multiplied by where the normals are left as
    /// the model's scale makes them.
    grow: i32,
    n: usize,
    lights: [Near; 8],
}

impl Ready {
    /// The colour (`0xAARRGGBB`) of a corner at `p` whose normal is `n`
    /// (both 16.16); `own` is its own colour.
    #[must_use]
    pub fn at(&self, p: [i32; 3], n: [i32; 3], own: u32) -> u32 {
        let n = if self.unit { unit(n) } else { n.map(i64::from) };
        let mut c = self.base;
        let mut shine = [0; 3];
        for l in &self.lights[..self.n] {
            let (way, half, left) = if l.near {
                let (way, far) = to(l.at, p);
                let left = fade(l.fade, (i64::from(far) * self.size) >> 16);
                let half = core::array::from_fn(|k| way[k] + l.eye[k]);
                (way, l.specular.map(|_| one_long(half)), left)
            } else {
                (l.at, Some(l.half), ONE)
            };
            let grown = |v: i32| {
                if l.near {
                    mul(v, self.grow).min(ONE)
                } else {
                    v
                }
            };
            let lit = grown(dot(n, way));
            let add = |to: &mut i32, of: i32, by: i32| {
                *to = to.saturating_add(mul(mul(of, by), left));
            };
            for k in 0..3 {
                add(&mut c[k], l.ambient[k], ONE);
            }
            if lit == 0 {
                continue;
            }
            for k in 0..3 {
                add(&mut c[k], l.diffuse[k], lit);
            }
            if let (Some(s), Some(half)) = (l.specular, half) {
                let bright = power(grown(dot(n, half)), self.shine);
                if bright > 0 {
                    for k in 0..3 {
                        add(&mut shine[k], s[k], bright);
                    }
                }
            }
        }
        let mut out = if self.by_colour {
            own & 0xFF00_0000
        } else {
            crate::byte(self.alpha) << 24
        };
        for (k, down) in [16, 8, 0].into_iter().enumerate() {
            let own = (own >> down & 255) as i32;
            let c = if self.by_colour {
                // (a byte's part of one: 257 / 65,535, near enough 1 / 255)
                mul(c[k], own * 257 + (own >> 7))
            } else {
                c[k]
            };
            let sum = c.saturating_add(self.emission[k]).saturating_add(shine[k]);
            out |= crate::byte(sum) << down;
        }
        out
    }
}

fn mul(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b) + (1 << 15)) >> 16) as i32
}

fn times(a: Colour, b: Colour) -> Colour {
    core::array::from_fn(|k| mul(a[k], b[k]))
}

/// How much of `way` (28 bits after the point) `n` (16) goes: 0 to one.
fn dot(n: [i64; 3], way: [i64; 3]) -> i32 {
    let s: i64 = (0..3).map(|k| n[k].saturating_mul(way[k]) >> 2).sum();
    (s >> (WAY - 2)).clamp(0, i64::from(ONE)) as i32
}

/// `x` to the power `n`.
fn power(x: i32, mut n: u32) -> i32 {
    let (mut x, mut y) = (x, ONE);
    while n > 0 {
        if n & 1 != 0 {
            y = mul(y, x);
        }
        x = mul(x, x);
        n >>= 1;
    }
    y
}

/// `v` made one long, with [`WAY`] bits after the point.
fn one_long(v: [i64; 3]) -> [i64; 3] {
    let (v, long, _) = length(v);
    if long == 0 {
        return [0; 3];
    }
    v.map(|v| {
        let p = part(v.abs(), long) >> (30 - WAY);
        if v < 0 { -p } else { p }
    })
}

/// `v` brought to 31 bits, its length, and how far it was brought down.
fn length(v: [i64; 3]) -> ([i64; 3], i64, i32) {
    let most = v.iter().fold(0, |a, v| a | v.unsigned_abs());
    let up = most.leading_zeros() as i32 - 34;
    let v = v.map(|v| if up >= 0 { v << up.min(29) } else { v >> -up });
    let long = v
        .iter()
        .map(|v| (v * v).unsigned_abs())
        .sum::<u64>()
        .isqrt();
    (v, long as i64, -up.min(29))
}

/// The way from `p` to `at`, one long, and how far it is (16.16).
fn to(at: [i64; 3], p: [i32; 3]) -> ([i64; 3], i32) {
    let v = core::array::from_fn(|k| at[k] - i64::from(p[k]));
    let (_, long, down) = length(v);
    let far = if down >= 0 {
        long.saturating_mul(1 << down.min(40))
    } else {
        long >> -down
    };
    (one_long(v), far.min(i64::from(i32::MAX)) as i32)
}

/// What is left of a light `far` away.
fn fade([k, l, q]: [i32; 3], far: i64) -> i32 {
    let far = far.clamp(0, i64::from(i32::MAX));
    let by = |v: i32, far: i64| i64::from(v).saturating_mul(far) >> 16;
    let sum = i64::from(k)
        .saturating_add(by(l, far))
        .saturating_add(by(q, far.saturating_mul(far) >> 16));
    match sum {
        ..=0 => ONE,
        // (one that grows: rare, so the compiler's division will do)
        s if s < i64::from(ONE) => ((1_i64 << 32) / s).min(16 << 16) as i32,
        s => (part(i64::from(ONE), s) >> 14) as i32,
    }
}

/// A normal one long, 16.16.
///
/// One that is nearly so (as they are, but for their rounding) needs no
/// root: the first step of Newton's from one is right to 0.0002 within a
/// hundredth.
fn unit(n: [i32; 3]) -> [i64; 3] {
    let n = n.map(i64::from);
    let square = n.iter().map(|n| n * n).sum::<i64>() >> 16;
    let off = square - i64::from(ONE);
    if off.abs() < 1300 {
        let by = i64::from(ONE) - off / 2;
        return n.map(|n| (n * by + (1 << 15)) >> 16);
    }
    one_long(n).map(|n| n >> (WAY - 16))
}
