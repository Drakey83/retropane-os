//! GL's numbers (the published headers'), and the 2700G's words for them
//! (docs/hw/2700g.md; the port layer's frame, `ports/include/retropane.h`).

#![allow(missing_docs, reason = "GL's own names")]

use rp_drv_mbx3d::{TSP_BLEND, TSP_PLAIN, depth, factor, tex};

pub const TRIANGLES: u32 = 4;
pub const TRIANGLE_STRIP: u32 = 5;
pub const TRIANGLE_FAN: u32 = 6;

pub const DEPTH_BUFFER_BIT: u32 = 0x100;
pub const COLOR_BUFFER_BIT: u32 = 0x4000;

pub const FRONT: u32 = 0x404;
pub const BACK: u32 = 0x405;
pub const FRONT_AND_BACK: u32 = 0x408;
pub const CW: u32 = 0x900;
pub const CCW: u32 = 0x901;

pub const CULL_FACE: u32 = 0xB44;
pub const DEPTH_TEST: u32 = 0xB71;
pub const ALPHA_TEST: u32 = 0xBC0;
pub const FOG: u32 = 0xB60;
pub const BLEND: u32 = 0xBE2;
pub const SCISSOR_TEST: u32 = 0xC11;
pub const TEXTURE_2D: u32 = 0xDE1;

pub const BYTE: u32 = 0x1400;
pub const UNSIGNED_BYTE: u32 = 0x1401;
pub const SHORT: u32 = 0x1402;
pub const UNSIGNED_SHORT: u32 = 0x1403;
pub const FIXED: u32 = 0x140C;

pub const MODELVIEW: u32 = 0x1700;
pub const PROJECTION: u32 = 0x1701;
pub const TEXTURE: u32 = 0x1702;

pub const FLAT: u32 = 0x1D00;
pub const SMOOTH: u32 = 0x1D01;
pub const REPLACE: u32 = 0x1E01;
pub const MODULATE: u32 = 0x2100;
pub const DECAL: u32 = 0x2101;
pub const ADD: u32 = 0x104;
pub const TEXTURE_ENV_MODE: u32 = 0x2200;

pub const NEAREST: u32 = 0x2600;
pub const LINEAR: u32 = 0x2601;
pub const TEXTURE_MAG_FILTER: u32 = 0x2800;
pub const TEXTURE_MIN_FILTER: u32 = 0x2801;
pub const TEXTURE_WRAP_S: u32 = 0x2802;
pub const TEXTURE_WRAP_T: u32 = 0x2803;
pub const REPEAT: u32 = 0x2901;
pub const CLAMP_TO_EDGE: u32 = 0x812F;

pub const LIGHT_MODEL_AMBIENT: u32 = 0xB53;
pub const LIGHTING: u32 = 0xB50;
pub const COLOR_MATERIAL: u32 = 0xB57;
pub const NORMALIZE: u32 = 0xBA1;
pub const RESCALE_NORMAL: u32 = 0x803A;
pub const LIGHT0: u32 = 0x4000;
pub const AMBIENT: u32 = 0x1200;
pub const DIFFUSE: u32 = 0x1201;
pub const SPECULAR: u32 = 0x1202;
pub const POSITION: u32 = 0x1203;
pub const SPOT_DIRECTION: u32 = 0x1204;
pub const SPOT_EXPONENT: u32 = 0x1205;
pub const SPOT_CUTOFF: u32 = 0x1206;
/// Constant, linear and quadratic.
pub const FADES: u32 = 0x1207;
pub const FADES_LAST: u32 = 0x1209;
pub const EMISSION: u32 = 0x1600;
pub const SHININESS: u32 = 0x1601;
pub const AMBIENT_AND_DIFFUSE: u32 = 0x1602;

pub const VERTEX_ARRAY: u32 = 0x8074;
pub const NORMAL_ARRAY: u32 = 0x8075;
pub const COLOR_ARRAY: u32 = 0x8076;
pub const TEXTURE_COORD_ARRAY: u32 = 0x8078;

pub const ALPHA: u32 = 0x1906;
pub const RGB: u32 = 0x1907;
pub const RGBA: u32 = 0x1908;
pub const LUMINANCE: u32 = 0x1909;
pub const LUMINANCE_ALPHA: u32 = 0x190A;
pub const US_4444: u32 = 0x8033;
pub const US_5551: u32 = 0x8034;
pub const US_565: u32 = 0x8363;

pub const INVALID_ENUM: u32 = 0x500;
pub const INVALID_VALUE: u32 = 0x501;
pub const INVALID_OPERATION: u32 = 0x502;
pub const STACK_OVERFLOW: u32 = 0x503;
pub const STACK_UNDERFLOW: u32 = 0x504;
pub const OUT_OF_MEMORY: u32 = 0x505;

/// A frame's state block, its strip and its fan, with corners in 16.16
/// (run port-runner-0002: every colour as the float corners', the depth
/// words 16 times theirs the nearest of all).
pub const STATE: u32 = 0x1000_0057;
pub const FIXED_STATE: u32 = 0x8000_0010;
/// The TSP word's count of textures a corner has a place in, bits 19-17: the
/// chip takes a corner as five words and two for each. Said to be none, it
/// reads every corner after the first from the wrong word (Heretic's first
/// run on the X51v, 2026-12-29: noise, and a second a frame). Our model of
/// the chip goes by the state block's mask and drew it right all the same.
pub const TSP_PLACES: u32 = 7 << 17;
const TSP_ONE: u32 = 1 << 17;
/// A state block with a second texture's three words after the first's, and
/// its TSP word's: the corners have two places, `u1` and `v1` last
/// (Half-Life's world and its light in one pass, on the X51v).
pub const STATE2: u32 = 0x1000_005F;
pub const TSP_TWO: u32 = 1 << 16 | 2 << 17;
pub const STRIP: u32 = 0x4002_0000;
pub const FAN: u32 = 0x5002_0000;
/// A corner's words: x, y, z, 1/w, colour, u, v.
pub const CORNER: usize = 7;

/// The TSP word less what the state picks: Half-Life's world's.
const TSP: u32 = 0x0020_0000 | TSP_ONE | TSP_PLAIN;
/// The alpha test's own kind of object (R321).
const TSP_PUNCH: u32 = 1 << 14;

/// How a unit's texel meets the colour so far (the corner's, then the first
/// unit's): `GL_MODULATE`, `GL_REPLACE`, `GL_DECAL`, `GL_ADD`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Env {
    #[default]
    Times,
    Alone,
    Over,
    Plus,
}

/// TEX2, by unit, by [`Env`], for texels without alpha and with it: the
/// chip's own words for each (docs/hw/2700g.md, "The combine word"). The
/// first unit's [`Env::Alone`] is a multiplying by corners made white.
const TEX2: [[[u32; 2]; 4]; 2] = [
    [
        [0x8608_6610, 0x8608_4610],
        [0x8608_6610, 0x8608_4610],
        [0xD608_6610, 0xB184_6610],
        [0xC680_6610, 0xC680_4610],
    ],
    [
        [0x8E08_6E10, 0x8E08_4E10],
        [0xD608_6E10, 0xD608_7610],
        [0xD608_6E10, 0xB384_6E10],
        [0xCE80_6E10, 0xCE80_4E10],
    ],
];

impl Env {
    /// TEX2 for unit `unit`'s texture.
    #[must_use]
    pub const fn word(self, unit: usize, alpha: bool) -> u32 {
        TEX2[unit][self as usize][alpha as usize]
    }
}

/// A comparison's code, `GL_NEVER` to `GL_ALWAYS`.
#[must_use]
pub const fn compare(f: u32) -> Option<u32> {
    if f >= 0x200 && f <= 0x207 {
        Some(f - 0x200)
    } else {
        None
    }
}

/// A blend factor's code. The source's and the destination's colours are
/// "the other side's" on the chip, as each may only name the other.
#[must_use]
pub const fn blend_factor(f: u32) -> Option<u32> {
    Some(match f {
        0 => factor::ZERO,
        1 => factor::ONE,
        // (source colour, as the destination's factor; its reverse)
        0x300 | 0x306 => factor::OTHER_COLOR,
        0x301 | 0x307 => factor::INV_OTHER_COLOR,
        // (a source's alpha up to what the destination has left: with no
        // alpha kept in a 16-bit picture that is one)
        0x308 => factor::ONE,
        0x302 => factor::SRC_ALPHA,
        0x303 => factor::INV_SRC_ALPHA,
        0x304 => factor::DST_ALPHA,
        0x305 => factor::INV_DST_ALPHA,
        _ => return None,
    })
}

/// How a texture's alpha may be: none, all or nothing, anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Texels {
    Solid,
    Holed,
    Soft,
}

impl Texels {
    /// By whether it has alpha, and its TEX0's format.
    #[must_use]
    pub const fn of(alpha: bool, tex0: u32) -> Self {
        match (alpha, tex0 >> tex::FORMAT_SHIFT & 31) {
            (false, _) => Self::Solid,
            (true, tex::ARGB1555) => Self::Holed,
            _ => Self::Soft,
        }
    }
}

/// Whether alpha `a` passes comparison `by` against `least`.
#[must_use]
pub const fn passes((by, least): (u32, u32), a: u32) -> bool {
    match by {
        0 => false,
        1 => a < least,
        2 => a == least,
        3 => a <= least,
        4 => a > least,
        5 => a != least,
        6 => a >= least,
        _ => true,
    }
}

/// An alpha test, a blending's two factors, a depth test and its writing.
pub type Kind = (Option<(u32, u32)>, Option<(u32, u32)>, (u32, bool));

/// What a shape is drawn with, never tested and blended both; `None`: no
/// pixel of it passes. `even`: its corners' alpha, where all have the same.
///
/// Iterate: Dell's driver hands the 2700G a shape that is tested and blended
/// as both kinds in one (TSP bits 14 and 13). On the X51v that hangs the
/// render: of a lost frame's 3,959 shapes the 222 of that kind alone hang
/// it, and it draws without them (run heretic-quiet-0002, twice each way, in
/// two frames). Ours asks first whether the test can say no: with no alpha
/// in the texels it is answered here, once, and the shape is the quicker
/// kind too. Texels that are all or nothing are tested alone, which is the
/// same picture. Soft ones are blended alone, and claim no depth, so that
/// their clear parts hide nothing: where the test would have cut a faint
/// edge off, it is drawn as faint as it is.
#[must_use]
pub const fn one_kind(
    test: Option<(u32, u32)>,
    blend: Option<(u32, u32)>,
    z: (u32, bool),
    texels: Texels,
    even: Option<u32>,
) -> Option<Kind> {
    let Some(t) = test else {
        return Some((None, blend, z));
    };
    if let (Texels::Solid, Some(a)) = (texels, even) {
        return if passes(t, a) {
            Some((None, blend, z))
        } else {
            None
        };
    }
    match (blend, texels, even) {
        (None, ..)
        | (Some((factor::SRC_ALPHA, factor::INV_SRC_ALPHA)), Texels::Holed, Some(255)) => {
            Some((test, None, z))
        }
        _ => Some((None, blend, (z.0, false))),
    }
}

/// The TSP word: `blend` its two factors, `z` its comparison and whether
/// it is written.
#[must_use]
pub fn tsp(smooth: bool, punch: bool, blend: Option<(u32, u32)>, z: (u32, bool)) -> u32 {
    let (from, to, on) = match blend {
        Some((s, d)) => (s, d, TSP_BLEND),
        None => (factor::ONE, factor::ZERO, 0),
    };
    TSP | from << 29
        | to << 26
        | on
        | if smooth { rp_drv_mbx3d::TSP_GOURAUD } else { 0 }
        | if punch { TSP_PUNCH } else { 0 }
        | z.0 << 9
        | if z.1 { 0 } else { 1 << 7 }
}

/// No depth test: always, not written.
pub const Z_OFF: (u32, bool) = (depth::ALWAYS, false);
