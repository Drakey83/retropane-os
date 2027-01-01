//! OpenGL ES 1.0 Common-Lite for the old games (ADR-0043,
//! docs/design/legacy-layer.md): what a game asks of `libgles_cl`, made
//! into the 2700G's own frame words (`ports/include/retropane.h`), as our
//! own ports make them.
//!
//! Iterate, don't imitate. The vendor's library wrote the chip's window a
//! call at a time and waited on it. Ours:
//!
//! - **No floating point, anywhere.** These games speak 16.16 and the chip
//!   takes 16.16 corners (run port-runner-0002: 7,200 of 7,200 blocks the
//!   same as floats), so a corner is four long multiplies a row and one
//!   reciprocal from the game's array to the chip.
//! - **One path for every shape.** Strips, fans and lists become triangles,
//!   are dropped where they can't be seen (back to back, off the picture),
//!   and leave as the longest strips they make: a corner of a grid is sent
//!   once or twice, not six times, and each word is 120 ns of the bus.
//! - **A corner is worked once a draw**, however many triangles name it.
//! - **The picture is the X51v's own 480 x 640**, whatever the game was
//!   made for: a 240 x 320 game has every edge at four times the pixels.
//! - **1/w has 20 bits in every draw** (one shift for its corners, the
//!   nearest as 16), where one scale for all left far walls a few.
//!
//! Not here yet, and said by [`Gl::missed`]: lamps' cones, fog, lines and points,
//! part of a texture, a texture's mixing by a colour of its own (`GL_BLEND`).

#![no_std]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod light;
pub mod matrix;
mod order;
pub mod over;
#[cfg(test)]
mod tests;
pub mod textures;
pub mod unpack;
pub mod words;

use alloc::vec::Vec;

use light::{Lights, Ready};
use matrix::{Matrix, Rows, part, recip};
use textures::{Given, Textures, palette, texel, texel_bytes};
use words::*;

/// The program's memory (an address it gave us, or it ends).
pub trait Memory {
    /// Bytes from it.
    fn read(&self, at: u32, to: &mut [u8]);

    /// `f` with `len` bytes of it, where they lie if they can be lent: a
    /// draw's arrays are read once each, so a copy of them is only more for
    /// the memory to do. `f` lets nothing of the program's run.
    fn lend(&self, at: u32, len: usize, f: &mut dyn FnMut(&[u8])) {
        let mut b = alloc::vec![0; len];
        self.read(at, &mut b);
        f(&b);
    }

    /// Whether what is read must be the same whatever is seen of a draw: a
    /// recording has the bytes in the order they were read, and no more, and
    /// is played by whatever this has become since.
    fn told(&self) -> bool {
        false
    }
}

/// The 2700G as the port layer gives it.
pub trait Chip {
    /// Texels written `at` bytes into the texture memory.
    fn store(&mut self, at: u32, texels: &[u16]);
    /// Texels read back from there: a slow way, for a few.
    fn load(&mut self, at: u32, to: &mut [u16]);
    /// A frame's words, drawn while the next is made; the one before is
    /// drawn once this returns.
    fn frame(&mut self, words: &[u32]);
    /// The next words of the frame being made, as many as go to the chip
    /// without a wait: how many it took. [`Self::frame`] gives the rest.
    fn pour(&mut self, _words: &[u32]) -> usize {
        0
    }
    /// Waits until the last frame is drawn.
    fn wait(&mut self);
}

/// The picture a game draws in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// As the game has it.
    pub size: (u32, u32),
    /// Turned to the right on the upright screen (a game held sideways).
    pub turned: bool,
}

/// The screen, upright.
const SCREEN: (i32, i32) = (480, 640);

/// Built for the emulator's 2700G (`RP_CE_MODEL`, as the program's own
/// `solid.rs` says): its model draws a packed picture as one colour every
/// 4 x 4 texels, so such a build unpacks them itself. The X51v's chip reads
/// them packed, a quarter of the memory.
pub const FOR_THE_MODEL: bool = option_env!("RP_CE_MODEL").is_some();

/// What isn't here yet, as [`Gl::missed`]'s bits.
pub mod miss {
    #![allow(missing_docs, reason = "each is its own words")]
    pub const LINES: u32 = 1;
    pub const TEXELS: u32 = 2;
    pub const LEVELS: u32 = 4;
    /// (a texture mixed by the unit's own colour: it multiplies)
    pub const MIXED: u32 = 8;
    pub const CONES: u32 = 16;
    pub const FOG: u32 = 32;
    /// (a texture with no room: it is drawn white)
    pub const ROOM: u32 = 64;
    /// (some of red, green and blue kept from the picture: all are drawn)
    pub const MASKED: u32 = 128;
}

/// A `gl*Pointer`.
#[derive(Clone, Copy, Debug, Default)]
struct Array {
    on: bool,
    size: u32,
    kind: u32,
    stride: u32,
    at: u32,
}

/// A texture unit: what is bound to it, whether it is on, how its texels
/// meet the colour so far, and its place in the picture a corner.
#[derive(Clone, Copy, Debug, Default)]
struct Unit {
    bound: u32,
    on: bool,
    env: Env,
    coords: Array,
    /// Its place where no array has it (`glMultiTexCoord4x`).
    held: [i32; 2],
}

/// One of an array's numbers, 16.16 or whole, and its kind's bytes.
fn number(b: &[u8], kind: u32) -> i32 {
    match kind {
        BYTE => i32::from(b[0] as i8),
        SHORT => i32::from(i16::from_le_bytes([b[0], b[1]])),
        _ => i32::from_le_bytes([b[0], b[1], b[2], b[3]]),
    }
}

/// Numbers `0..N` of an array's entry `k`, from its part `raw`: those it
/// has, and `or` for the rest.
///
/// Iterate: the kind is looked at once an entry and not once a number, and
/// whole words are read as words: a corner has ten numbers, and the byte at
/// a time way was a tenth of Heretic's drawing on the X51v (2026-12-29).
#[inline(always)]
fn numbers<const N: usize>(a: &Array, raw: &[u8], k: usize, or: [i32; N]) -> [i32; N] {
    let mut to = or;
    let stride = a.stride as usize;
    let n = N.min(a.size as usize);
    if !matches!(a.kind, BYTE | UNSIGNED_BYTE | SHORT)
        && stride.is_multiple_of(4)
        && let Some(w) = rp_hal_mem::bytes_as_words(raw)
    {
        // (each number by itself: a loop over `n` is made a call to copy, one
        // for every array of every corner)
        let w = &w[k * (stride / 4)..][..n];
        return core::array::from_fn(|i| match w.get(i) {
            Some(w) => w.to_le().cast_signed(),
            None => or[i],
        });
    }
    let (b, each) = (&raw[k * stride..], bytes_of(a.kind) as usize);
    for (i, t) in to[..n].iter_mut().enumerate() {
        *t = number(&b[i * each..], a.kind);
    }
    to
}

const fn bytes_of(kind: u32) -> u32 {
    match kind {
        BYTE | UNSIGNED_BYTE => 1,
        SHORT => 2,
        _ => 4,
    }
}

/// The first of the picture's six sides a corner may be past.
const NEAR: u8 = 1;

/// A corner, worked: 40 bytes, so that a model's few hundred stay in the
/// processor's 32 KB.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
struct Corner {
    /// On the screen, 16.16; the depth with 20 bits after the point.
    x: i32,
    y: i32,
    z: i32,
    /// 1/w: `r / 2^62`, `up` places further up.
    r: u32,
    colour: u32,
    up: u8,
    /// The sides it is past.
    out: u8,
    /// Its place in each unit's texture.
    uv: [[i32; 2]; 2],
}

/// A corner before the division: x, y, z, w, all under the draw's one
/// shift. Only a triangle cut by the picture's sides needs it.
type Before = [i64; 4];

/// How a triangle is seen: not at all, cut by the picture's sides, whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    No,
    Cut,
    Whole,
}

/// Triangle `k`'s three of a draw's names.
fn three(mode: u32, k: usize) -> [usize; 3] {
    match mode {
        TRIANGLES => [k * 3, k * 3 + 1, k * 3 + 2],
        TRIANGLE_STRIP if k & 1 != 0 => [k + 1, k, k + 2],
        TRIANGLE_STRIP => [k, k + 1, k + 2],
        _ => [0, k + 1, k + 2],
    }
}

/// Where a draw's picture lies: made from the viewport, the scissor and
/// the depth range.
#[derive(Clone, Copy, Debug)]
struct Place {
    /// The screen's x and y: each its middle, and how far one side is from
    /// it (16.16); `cross`: x is GL's y.
    mid: [i32; 2],
    half: [i32; 2],
    cross: bool,
    /// The sides drawn to, of -1 to 1 with 30 bits after the point: left,
    /// right, bottom, top.
    sides: [i64; 4],
    near: i32,
    deep: i32,
    /// The sides are the viewport's own, -1 and 1.
    whole: bool,
}

/// The state, and the frame being made.
pub struct Gl {
    picture: Picture,
    /// Whether packed pictures are unpacked here, as the recording played says.
    #[cfg(not(target_os = "none"))]
    unpacks: bool,
    /// The texture memory's place, as the chip names it.
    base: u32,
    textures: Textures,
    units: [Unit; 2],
    /// The texture unit named last, and the one for `glTexCoordPointer`.
    unit: usize,
    coords_unit: usize,

    mode: u32,
    /// The model's, the projection's, and each unit's texture's.
    stacks: [Vec<Matrix>; 4],
    /// Projection times model, made when next drawn with.
    joined: Option<Matrix>,

    vertex: Array,
    colours: Array,
    normals: Array,
    colour: u32,
    normal: [i32; 3],
    lights: Lights,
    /// They, ready for the model as it is.
    lit: Option<Ready>,

    viewport: [i32; 4],
    scissor: Option<[i32; 4]>,
    scissor_box: [i32; 4],
    range: [i32; 2],
    place: Option<Place>,

    smooth: bool,
    cull: bool,
    cull_side: u32,
    front: u32,
    blend: bool,
    factors: (u32, u32),
    depth: bool,
    depth_by: u32,
    depth_write: bool,
    alpha: bool,
    alpha_by: (u32, u32),

    /// `glColorMask` lets the picture's colours be drawn.
    coloured: bool,
    clear_colour: u32,
    clear_depth: i32,
    error: u32,
    missed: u32,

    frame: Vec<u32>,
    /// The state block the frame's last shape has.
    said: [u32; 9],

    corners: Vec<Corner>,
    /// How the picture is held, by its last flat drawing.
    held: Option<over::Right>,
    /// How many of the frame's words the chip has.
    poured: usize,
    /// Those wanted before the division, where a triangle is cut.
    before: Vec<Before>,
    cut: bool,
    /// The draw's triangles, how each is seen; and the corners those have.
    seen: Vec<Seen>,
    wanted: Vec<u32>,
    /// The draw each of `corners` was worked in.
    worked: Vec<u32>,
    draw: u32,
    names: Vec<u32>,
    /// The best orders of the lists drawn over and over.
    orders: order::Orders,
}

impl Gl {
    /// GL as it starts, for `picture`; the chip's texture memory is `room`
    /// bytes at `base`.
    pub fn new(picture: Picture, base: u32, room: u32, chip: &mut impl Chip) -> Self {
        let all = [0, 0, picture.size.0 as i32, picture.size.1 as i32];
        Self {
            picture,
            #[cfg(not(target_os = "none"))]
            unpacks: FOR_THE_MODEL,
            base,
            textures: Textures::new(room, chip),
            units: [Unit::default(); 2],
            unit: 0,
            coords_unit: 0,
            mode: 0,
            stacks: [(); 4].map(|()| alloc::vec![Matrix::ONE]),
            joined: None,
            vertex: Array::default(),
            colours: Array::default(),
            normals: Array::default(),
            colour: 0xFFFF_FFFF,
            normal: [0, 0, 1 << 16],
            lights: Lights::default(),
            lit: None,
            viewport: all,
            scissor: None,
            scissor_box: all,
            range: [0, 1 << 16],
            place: None,
            smooth: true,
            cull: false,
            cull_side: BACK,
            front: CCW,
            blend: false,
            factors: (1, 0),
            depth: false,
            depth_by: 1,
            depth_write: true,
            alpha: false,
            alpha_by: (7, 0),
            coloured: true,
            clear_colour: 0,
            clear_depth: 1 << 16,
            error: 0,
            missed: 0,
            frame: Vec::new(),
            said: [0; 9],
            corners: Vec::new(),
            held: None,
            poured: 0,
            before: Vec::new(),
            cut: false,
            seen: Vec::new(),
            wanted: Vec::new(),
            worked: Vec::new(),
            draw: 0,
            names: Vec::new(),
            orders: order::Orders::default(),
        }
    }

    /// What was asked for that isn't here ([`miss`]), once.
    pub fn missed(&mut self) -> u32 {
        core::mem::take(&mut self.missed)
    }

    /// `glGetError`.
    pub fn error(&mut self) -> u32 {
        core::mem::take(&mut self.error)
    }

    fn wrong(&mut self, e: u32) {
        if self.error == 0 {
            self.error = e;
        }
    }

    // ---- what is on ----

    /// `glEnable`, `glDisable`.
    pub fn enable(&mut self, what: u32, on: bool) {
        match what {
            CULL_FACE => self.cull = on,
            DEPTH_TEST => self.depth = on,
            ALPHA_TEST => self.alpha = on,
            BLEND => self.blend = on,
            TEXTURE_2D => self.units[self.unit].on = on,
            SCISSOR_TEST => {
                self.scissor = on.then_some(self.scissor_box);
                self.place = None;
            }
            LIGHTING..=NORMALIZE | RESCALE_NORMAL | LIGHT0..=0x4007 => {
                let l = &mut self.lights;
                match what {
                    LIGHTING => l.on = on,
                    COLOR_MATERIAL => l.by_colour = on,
                    NORMALIZE | RESCALE_NORMAL => l.unit = on,
                    LIGHT0..=0x4007 => l.all[(what - LIGHT0) as usize].on = on,
                    FOG if on => self.missed |= miss::FOG,
                    _ => {}
                }
                self.lit = None;
            }
            // (dither: the chip's own)
            _ => {}
        }
    }

    /// `glEnableClientState`, `glDisableClientState`.
    pub fn enable_array(&mut self, what: u32, on: bool) {
        match what {
            VERTEX_ARRAY => self.vertex.on = on,
            COLOR_ARRAY => self.colours.on = on,
            TEXTURE_COORD_ARRAY => self.units[self.coords_unit].coords.on = on,
            NORMAL_ARRAY => self.normals.on = on,
            _ => self.wrong(INVALID_ENUM),
        }
    }

    /// `glVertexPointer`, `glColorPointer`, `glTexCoordPointer` and
    /// `glNormalPointer` (three a corner): `what` as `glEnableClientState`
    /// names it.
    pub fn pointer(&mut self, what: u32, size: u32, kind: u32, stride: u32, at: u32) {
        let to = match what {
            VERTEX_ARRAY => &mut self.vertex,
            COLOR_ARRAY => &mut self.colours,
            NORMAL_ARRAY => &mut self.normals,
            TEXTURE_COORD_ARRAY => &mut self.units[self.coords_unit].coords,
            _ => return,
        };
        let stride = if stride == 0 {
            size * bytes_of(kind)
        } else {
            stride
        };
        *to = Array {
            on: to.on,
            size,
            kind,
            stride,
            at,
        };
    }

    /// `glActiveTexture` (`arrays`: `glClientActiveTexture`).
    pub fn active_texture(&mut self, unit: u32, arrays: bool) {
        let unit = unit.wrapping_sub(0x84C0);
        match (unit, arrays) {
            (2.., _) => self.wrong(INVALID_ENUM),
            (_, true) => self.coords_unit = unit as usize,
            (_, false) => self.unit = unit as usize,
        }
    }

    /// `glColor4x`.
    pub fn color(&mut self, rgba: [i32; 4]) {
        self.colour = argb(rgba);
    }

    /// `glNormal3x`.
    pub fn normal(&mut self, n: [i32; 3]) {
        self.normal = n;
    }

    /// `glLightxv` (`glLightx`: the first of `v`).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn light(&mut self, light: u32, what: u32, v: [i32; 4]) {
        let model = self.stacks[0].last().copied().unwrap_or(Matrix::ONE);
        match self
            .lights
            .light(light.wrapping_sub(LIGHT0), what, v, &model)
        {
            None => self.wrong(INVALID_ENUM),
            Some(false) => self.missed |= miss::CONES,
            Some(true) => {}
        }
        self.lit = None;
    }

    /// `glMaterialxv` (`glMaterialx`: the first of `v`).
    pub fn material(&mut self, what: u32, v: [i32; 4]) {
        if !self.lights.material(what, v) {
            self.wrong(INVALID_ENUM);
        }
        self.lit = None;
    }

    /// `glLightModelxv`.
    pub fn light_model(&mut self, what: u32, v: [i32; 4]) {
        if what == LIGHT_MODEL_AMBIENT {
            self.lights.ambient(v);
            self.lit = None;
        }
    }

    /// `glShadeModel`.
    pub fn shade_model(&mut self, how: u32) {
        self.smooth = how != FLAT;
    }

    /// `glCullFace`.
    pub fn cull_face(&mut self, side: u32) {
        self.cull_side = side;
    }

    /// `glFrontFace`.
    pub fn front_face(&mut self, way: u32) {
        self.front = way;
    }

    /// `glBlendFunc`.
    pub fn blend_func(&mut self, from: u32, to: u32) {
        match (blend_factor(from), blend_factor(to)) {
            (Some(f), Some(t)) => self.factors = (f, t),
            _ => self.wrong(INVALID_ENUM),
        }
    }

    /// `glDepthFunc`.
    pub fn depth_func(&mut self, by: u32) {
        match compare(by) {
            Some(c) => self.depth_by = c,
            None => self.wrong(INVALID_ENUM),
        }
    }

    /// `glDepthMask`.
    pub fn depth_mask(&mut self, on: bool) {
        self.depth_write = on;
    }

    /// `glAlphaFuncx`.
    pub fn alpha_func(&mut self, by: u32, least: i32) {
        match compare(by) {
            Some(c) => self.alpha_by = (c, byte(least)),
            None => self.wrong(INVALID_ENUM),
        }
    }

    // ---- where it is drawn ----

    /// `glViewport`.
    pub fn viewport(&mut self, at: [i32; 4]) {
        self.viewport = at;
        self.place = None;
    }

    /// `glScissor`.
    pub fn scissor(&mut self, at: [i32; 4]) {
        self.scissor_box = at;
        self.scissor = self.scissor.map(|_| at);
        self.place = None;
    }

    /// `glDepthRangex`.
    pub fn depth_range(&mut self, near: i32, far: i32) {
        self.range = [near, far].map(|v| v.clamp(0, 1 << 16));
        self.place = None;
    }

    /// The place of `at` (x, y from the bottom, across, up) on the screen.
    fn lay(&self, at: [i32; 4]) -> ([i32; 2], [i32; 2], bool) {
        let (w, h) = (self.picture.size.0 as i32, self.picture.size.1 as i32);
        let [x, y, across, up] = at.map(i64::from);
        // (16.16 of the screen for a pixel of the game's; its y goes up)
        let scale = |v: i64, of: i32, on: i32| ((v * i64::from(on)) << 15) / i64::from(of.max(1));
        let (mx, my) = (2 * x + across, 2 * (i64::from(h) - y) - up);
        let (sw, sh) = SCREEN;
        let to = |v: [i64; 2]| v.map(|v| v as i32);
        if self.picture.turned {
            // (its top to the right: x = the game's y from the top turned)
            (
                to([(i64::from(sw) << 16) - scale(my, h, sw), scale(mx, w, sh)]),
                to([scale(up, h, sw), scale(across, w, sh)]),
                true,
            )
        } else {
            (
                to([scale(mx, w, sw), scale(my, h, sh)]),
                to([scale(across, w, sw), -scale(up, h, sh)]),
                false,
            )
        }
    }

    fn placed(&mut self) -> Place {
        if let Some(p) = self.place {
            return p;
        }
        let v = self.viewport;
        let (mid, half, cross) = self.lay(v);
        let mut sides = [-(1 << 30), 1 << 30, -(1 << 30), 1 << 30];
        // the scissor's box, and the picture itself, as parts of the
        // viewport
        let all = [0, 0, self.picture.size.0 as i32, self.picture.size.1 as i32];
        for b in [Some(all), self.scissor].into_iter().flatten() {
            for k in 0..2 {
                let (from, size) = (i64::from(v[k]), i64::from(v[k + 2].max(1)));
                let of = |p: i32| ((i64::from(p) - from) * 2 - size) * (1 << 30) / size;
                let (lo, hi) = (of(b[k]), of(b[k].saturating_add(b[k + 2])));
                sides[k * 2] = lo.max(sides[k * 2]);
                sides[k * 2 + 1] = hi.min(sides[k * 2 + 1]);
            }
        }
        let p = Place {
            mid,
            half,
            cross,
            sides,
            near: self.range[0],
            deep: self.range[1] - self.range[0],
            whole: sides == [-(1 << 30), 1 << 30, -(1 << 30), 1 << 30],
        };
        self.place = Some(p);
        p
    }

    // ---- matrices ----

    /// `glMatrixMode`.
    pub fn matrix_mode(&mut self, mode: u32) {
        match mode {
            MODELVIEW..=TEXTURE => self.mode = mode - MODELVIEW,
            _ => self.wrong(INVALID_ENUM),
        }
    }

    /// The stack `glMatrixMode` names: each unit has a texture's of its own.
    const fn stack(&self) -> usize {
        self.mode as usize + if self.mode == 2 { self.unit } else { 0 }
    }

    fn top(&mut self, change: impl FnOnce(&Matrix) -> Matrix) {
        let k = self.stack();
        if let Some(m) = self.stacks[k].last_mut() {
            *m = change(m);
        }
        self.joined = None;
        self.lit = None;
    }

    /// `glPushMatrix`.
    pub fn push(&mut self) {
        let k = self.stack();
        let s = &mut self.stacks[k];
        match s.last().copied() {
            Some(m) if s.len() < 32 => s.push(m),
            _ => self.wrong(STACK_OVERFLOW),
        }
    }

    /// `glPopMatrix`.
    pub fn pop(&mut self) {
        let k = self.stack();
        let s = &mut self.stacks[k];
        if s.len() > 1 {
            s.pop();
            self.joined = None;
            self.lit = None;
        } else {
            self.wrong(STACK_UNDERFLOW);
        }
    }

    /// `glLoadIdentity`.
    pub fn load_identity(&mut self) {
        self.top(|_| Matrix::ONE);
    }

    /// `glLoadMatrixx`.
    pub fn load(&mut self, m: &[i32; 16]) {
        self.top(|_| Matrix::of(m));
    }

    /// `glMultMatrixx`.
    pub fn mult(&mut self, m: &[i32; 16]) {
        self.top(|t| t.times(&Matrix::of(m)));
    }

    /// `glTranslatex`.
    pub fn translate(&mut self, x: i32, y: i32, z: i32) {
        let one = 1 << 16;
        self.mult(&[one, 0, 0, 0, 0, one, 0, 0, 0, 0, one, 0, x, y, z, one]);
    }

    /// `glScalex`.
    pub fn scale(&mut self, x: i32, y: i32, z: i32) {
        self.mult(&[x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1 << 16]);
    }

    /// `glRotatex`: `angle` in degrees about the way (x, y, z).
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn rotate(&mut self, angle: i32, x: i32, y: i32, z: i32) {
        let v = [x, y, z].map(i64::from);
        let long = v.iter().map(|v| (v * v) as u64).sum::<u64>().isqrt() as i64;
        if long == 0 {
            return;
        }
        // (the way made one long, with 28 bits)
        let [x, y, z] = v.map(|v| (v << 28) / long);
        let (s, c) = sin_cos(angle);
        let by = |a: i64, b: i64| (a * b + (1 << 27)) >> 28;
        let left = (1 << 28) - c;
        let m = [
            by(by(x, x), left) + c,
            by(by(x, y), left) + by(z, s),
            by(by(x, z), left) - by(y, s),
            0,
            by(by(x, y), left) - by(z, s),
            by(by(y, y), left) + c,
            by(by(y, z), left) + by(x, s),
            0,
            by(by(x, z), left) + by(y, s),
            by(by(y, z), left) - by(x, s),
            by(by(z, z), left) + c,
            0,
            0,
            0,
            0,
            1 << 28,
        ];
        let m = Matrix {
            m: m.map(|v| v.clamp(-(1 << 28), 1 << 28) as i32),
            q: 28,
        };
        self.top(|t| t.times(&m));
    }

    /// `glOrthox`, and `glFrustumx` where `deep`: left, right, bottom, top,
    /// near, far.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn view(&mut self, b: [i32; 6], deep: bool) {
        let [l, r, d, u, n, f] = b.map(i64::from);
        if l == r || d == u || n == f || deep && (n <= 0 || f <= 0) {
            return self.wrong(INVALID_VALUE);
        }
        // (each number with 28 bits after the point, or as many as fit:
        // the wide product keeps them all, and they are brought under one
        // shift last)
        let of = |a: i128, b: i64| matrix::divide(a << 32, i128::from(b));
        let one = |v: i64| i128::from(v);
        let (w, h, t) = (r - l, u - d, f - n);
        let mut m = [0_i128; 16];
        if deep {
            m[0] = of(one(2 * n), w);
            m[5] = of(one(2 * n), h);
            m[8] = of(one(r + l), w);
            m[9] = of(one(u + d), h);
            m[10] = -of(one(f + n), t);
            m[11] = -(1 << 32);
            m[14] = -of(one(2 * f) * one(n), t) >> 16;
        } else {
            m[0] = of(2 << 16, w);
            m[5] = of(2 << 16, h);
            m[10] = -of(2 << 16, t);
            m[12] = -of(one(r + l), w);
            m[13] = -of(one(u + d), h);
            m[14] = -of(one(f + n), t);
            m[15] = 1 << 32;
        }
        let m = Matrix::wide(m, 32);
        self.top(|t| t.times(&m));
    }

    // ---- textures ----

    /// `glGenTextures`: one name.
    pub fn gen_texture(&mut self) -> u32 {
        self.textures.fresh()
    }

    /// `glDeleteTextures`: one name.
    pub fn delete_texture(&mut self, name: u32) {
        self.textures.delete(name);
        for u in &mut self.units {
            if u.bound == name {
                u.bound = 0;
            }
        }
    }

    /// `glBindTexture`.
    pub fn bind_texture(&mut self, name: u32) {
        self.units[self.unit].bound = name;
    }

    /// `glTexParameterx`. (A filter between mipmaps is as its first level's.)
    pub fn tex_parameter(&mut self, what: u32, value: u32) {
        let t = self.textures.named(self.units[self.unit].bound);
        match what {
            TEXTURE_MAG_FILTER => t.linear = value == LINEAR,
            TEXTURE_WRAP_S => t.repeat[0] = value == REPEAT,
            TEXTURE_WRAP_T => t.repeat[1] = value == REPEAT,
            // (nearest and linear, the four after take a smaller picture)
            TEXTURE_MIN_FILTER => t.far = value > LINEAR,
            _ => self.wrong(INVALID_ENUM),
        }
    }

    /// `glTexEnvx`.
    pub fn tex_env(&mut self, what: u32, value: u32) {
        if what == TEXTURE_ENV_MODE {
            let env = match value {
                MODULATE => Env::Times,
                REPLACE => Env::Alone,
                DECAL => Env::Over,
                ADD => Env::Plus,
                BLEND => {
                    self.missed |= miss::MIXED;
                    Env::Times
                }
                _ => return self.wrong(INVALID_ENUM),
            };
            self.units[self.unit].env = env;
        }
    }

    /// `glTexImage2D`: the bound texture's `level`, `size` texels as
    /// `kind` (GL's format and type), `at` in the program's memory (0:
    /// none given), a row starting on `align` bytes.
    pub fn tex_image(
        &mut self,
        level: u32,
        size: (u32, u32),
        (format, kind): (u32, u32),
        at: u32,
        align: u32,
        (memory, chip): (&dyn Memory, &mut impl Chip),
    ) {
        let good = |s: u32| s.is_power_of_two() && s <= 1024;
        let Some(each) = texel_bytes(format, kind) else {
            return self.wrong(INVALID_ENUM);
        };
        if !good(size.0) || !good(size.1) {
            return self.wrong(INVALID_VALUE);
        }
        // Iterate: a picture given without texels is undefined in GL, and the
        // usual way is a cleared one. Heretic does it to its round light
        // right after loading it, which then lit nothing: one of the same
        // size keeps what it had, and nothing is copied.
        let had = self.textures.drawn(Some(self.units[self.unit].bound));
        if at == 0 && had.holds(level, size) {
            return;
        }
        let row = (size.0 * each).next_multiple_of(align.max(1));
        let mut b = alloc::vec![0; (row * size.1) as usize];
        if at != 0 {
            memory.read(at, &mut b);
        }
        let of = |x: u32, y: u32| texel(&b[(y * row + x * each) as usize..], format, kind);
        if level > 0 {
            let given = Given::Texels(&of);
            self.smaller(level, size, chip, given);
        } else if !self
            .textures
            .fill(self.units[self.unit].bound, size, chip, &of)
        {
            self.no_room();
        }
    }

    /// `glTexSubImage2D`: as [`Self::tex_image`], over the part of the bound
    /// texture that starts at `from`.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn tex_part(
        &mut self,
        level: u32,
        (from, size): ((u32, u32), (u32, u32)),
        (format, kind): (u32, u32),
        at: u32,
        align: u32,
        (memory, chip): (&dyn Memory, &mut impl Chip),
    ) {
        let Some(each) = texel_bytes(format, kind) else {
            return self.wrong(INVALID_ENUM);
        };
        if level > 0 {
            self.missed |= miss::LEVELS;
            return;
        }
        let name = self.units[self.unit].bound;
        let Some(all) = self.textures.size(name) else {
            self.missed |= miss::TEXELS;
            return self.wrong(INVALID_OPERATION);
        };
        let inside = |a: u32, n: u32, all: u32| a.checked_add(n).is_some_and(|e| e <= all);
        if !inside(from.0, size.0, all.0) || !inside(from.1, size.1, all.1) {
            return self.wrong(INVALID_VALUE);
        }
        if size.0 == 0 || size.1 == 0 || at == 0 {
            return;
        }
        // (the last row has no more than its texels: they may be the last
        // of the program's memory)
        let row = (size.0 * each).next_multiple_of(align.max(1));
        let mut b = alloc::vec![0; (row * (size.1 - 1) + size.0 * each) as usize];
        memory.read(at, &mut b);
        let of = |x: u32, y: u32| texel(&b[(y * row + x * each) as usize..], format, kind);
        let part = (from.0, from.1, size.0, size.1);
        if !self.textures.part(name, part, chip, &of) {
            self.no_room();
        }
    }

    /// A call GL allows and this one can't do: GL's own error for it.
    pub fn refused(&mut self) {
        self.wrong(INVALID_OPERATION);
    }

    /// `glMultiTexCoord4x`: a unit's place for corners no array gives one.
    pub fn held_coords(&mut self, unit: u32, at: [i32; 2]) {
        match self.units.get_mut(unit.wrapping_sub(0x84C0) as usize) {
            Some(u) => u.held = at,
            None => self.wrong(INVALID_ENUM),
        }
    }

    /// `glColorMask`: red, green, blue. (The picture has no alpha.) All or
    /// none is as asked; some of them are drawn as all.
    pub fn colour_mask(&mut self, on: [bool; 3]) {
        self.coloured = on != [false; 3];
        if self.coloured && on != [true; 3] {
            self.missed |= miss::MASKED;
        }
    }

    /// A texture found no room: GL's error, which few games ask for, and a
    /// word for the run's log.
    fn no_room(&mut self) {
        self.missed |= miss::ROOM;
        self.wrong(OUT_OF_MEMORY);
    }

    /// A smaller picture of the bound texture; one it can't have is said.
    fn smaller(&mut self, level: u32, size: (u32, u32), chip: &mut impl Chip, given: Given<'_>) {
        let had = self
            .textures
            .smaller(self.units[self.unit].bound, (level, size), chip, given);
        if !had && size != (1, 1) {
            self.missed |= miss::LEVELS;
        }
    }

    /// `glCompressedTexImage2D`: a palette, then the texels' places in it,
    /// which every library of this kind reads; or the 2700G's own packed
    /// kind. (Others are missed.)
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn compressed(
        &mut self,
        level: u32,
        size: (u32, u32),
        format: u32,
        at: u32,
        (memory, chip): (&dyn Memory, &mut impl Chip),
    ) {
        if let 0x8C00..=0x8C03 = format {
            return self.packed(level, size, format, at, (memory, chip));
        }
        // (four bits a texel or eight; their colours' five kinds)
        let Some((wide, colours)) = palette(format) else {
            self.missed |= miss::TEXELS;
            return;
        };
        let good = |s: u32| s.is_power_of_two() && s <= 1024;
        if !good(size.0) || !good(size.1) || at == 0 {
            return self.wrong(INVALID_VALUE);
        }
        // (a level of 0 or below holds the smaller pictures too)
        if level.cast_signed() > 0 {
            self.missed |= miss::LEVELS;
            return;
        }
        let each = texel_bytes(colours.0, colours.1).unwrap_or(4);
        let n = if wide { 256 } else { 16 };
        let mut b = alloc::vec![0; (n * each) as usize];
        memory.read(at, &mut b);
        let known: Vec<u32> = b
            .chunks_exact(each as usize)
            .map(|c| texel(c, colours.0, colours.1))
            .collect();
        let texels = size.0 * size.1;
        let mut b = alloc::vec![0; if wide { texels } else { texels.div_ceil(2) } as usize];
        memory.read(at.wrapping_add(n * each), &mut b);
        // (of two in a byte, the first is the high one)
        let of = |x: u32, y: u32| {
            let k = (y * size.0 + x) as usize;
            let c = match wide {
                true => b[k],
                false if k & 1 == 0 => b[k / 2] >> 4,
                false => b[k / 2] & 15,
            };
            known[usize::from(c)]
        };
        if !self
            .textures
            .fill(self.units[self.unit].bound, size, chip, &of)
        {
            self.no_room();
        }
    }

    /// Whether packed pictures are unpacked here ([`FOR_THE_MODEL`]).
    #[cfg(target_os = "none")]
    #[expect(clippy::unused_self, reason = "the PC's asks the recording")]
    const fn unpacks(&self) -> bool {
        FOR_THE_MODEL
    }
    #[cfg(not(target_os = "none"))]
    const fn unpacks(&self) -> bool {
        self.unpacks
    }

    /// As the build a recording was made by had it: the PC plays either's.
    #[cfg(not(target_os = "none"))]
    pub const fn made_by(&mut self, for_the_model: bool) {
        self.unpacks = for_the_model;
    }

    /// [`Self::compressed`] for `GL_COMPRESSED_RGB_PVRTC_4BPPV1_IMG` and
    /// the three after it.
    fn packed(
        &mut self,
        level: u32,
        size: (u32, u32),
        format: u32,
        at: u32,
        (memory, chip): (&dyn Memory, &mut impl Chip),
    ) {
        if at == 0 || size.0 == 0 {
            return self.wrong(INVALID_VALUE);
        }
        let kind = (format & 1 != 0, format & 2 != 0);
        let read = |b: &mut [u8]| memory.read(at, b);
        if self.unpacks() && !kind.0 && size.0 == size.1 {
            let mut b = alloc::vec![0; unpack::bytes(size.0) as usize];
            read(&mut b);
            let holes = unpack::holes(&mut b, size.0);
            // (a big one at half its size: the same memory as packed)
            let less = unpack::less(size.0, level);
            let side = size.0 / less;
            let of = |x, y| unpack::texel(&b, size.0, x * less, y * less);
            if level > 0 {
                self.smaller(level, (side, side), chip, Given::Texels(&of));
            } else if self
                .textures
                .fill(self.units[self.unit].bound, (side, side), chip, &of)
            {
                self.textures.named(self.units[self.unit].bound).holes = holes;
            } else {
                self.no_room();
            }
            return;
        }
        if level > 0 {
            let given = Given::Packed(kind.0, &read);
            return self.smaller(level, size, chip, given);
        }
        let done = (size.0 == size.1)
            .then(|| {
                self.textures
                    .packed(self.units[self.unit].bound, size.0, kind, chip, read)
            })
            .flatten();
        match done {
            Some(true) => {}
            Some(false) => self.no_room(),
            None => self.missed |= miss::TEXELS,
        }
    }

    // ---- drawing ----

    /// `glClearColorx`.
    pub fn clear_color(&mut self, rgba: [i32; 4]) {
        self.clear_colour = argb(rgba);
    }

    /// `glClearDepthx`.
    pub fn clear_depth(&mut self, z: i32) {
        self.clear_depth = z.clamp(0, 1 << 16);
    }

    /// `glClear`: a square over the picture (or the scissor's box) that
    /// passes every test. One that covers all that was drawn takes its
    /// place: the chip never draws what isn't seen.
    pub fn clear(&mut self, what: u32) {
        let colour = what & COLOR_BUFFER_BIT != 0 && self.coloured;
        let depth = what & DEPTH_BUFFER_BIT != 0;
        if !colour && !depth {
            return;
        }
        // (what the chip has already is drawn over)
        if colour && depth && self.scissor.is_none() && self.poured == 0 {
            self.frame.clear();
            self.said = [0; 9];
        }
        // (the depth alone: the picture kept, by a square that adds nothing)
        let blend = (!colour).then_some((0, 1));
        let tsp = tsp(false, false, blend, (7, depth));
        let t = self.textures.drawn(None).words(self.base);
        self.say([tsp, 0xE000_0000], t, None);
        let all = [0, 0, self.picture.size.0 as i32, self.picture.size.1 as i32];
        let (mid, half, _) = self.lay(self.scissor.unwrap_or(all));
        let half = half.map(i32::abs);
        self.frame.push(STRIP | 4);
        for (x, y) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
            self.frame.extend([
                on_screen(mid[0] + x * half[0], 0),
                on_screen(mid[1] + y * half[1], 1),
                ((self.clear_depth << 4) + BEHIND) as u32,
                1 << 16,
                self.clear_colour,
                0,
                0,
            ]);
        }
    }

    /// The whole screen, as the state block has it.
    fn clip(&self) -> u32 {
        rp_drv_mbx3d::ta::clip(SCREEN.0 as u32, SCREEN.1 as u32)
    }

    /// A state block, where the last one said differs: the TSP and the ISP
    /// word, the first unit's texture and, where it is on, the second's.
    fn say(&mut self, [tsp, isp]: [u32; 2], t: [u32; 3], second: Option<[u32; 3]>) {
        // (none is all nothing: no texture's TEX2 is)
        let [a, b, c] = second.unwrap_or_default();
        let block = [tsp, isp, t[0], t[1], t[2], a, b, c, self.clip()];
        if self.said != block {
            self.said = block;
            if second.is_some() {
                self.frame.push(STATE2);
                self.frame.push(tsp & !TSP_PLACES | TSP_TWO);
                self.frame.extend(&block[1..]);
            } else {
                self.frame.push(STATE);
                self.frame.extend(&block[..5]);
                self.frame.push(block[8]);
            }
            self.frame.push(FIXED_STATE);
        }
    }

    /// `glDrawArrays`.
    pub fn draw_arrays(&mut self, mode: u32, first: u32, count: u32, memory: &dyn Memory) {
        let mut names = core::mem::take(&mut self.names);
        names.clear();
        names.extend(first..first.saturating_add(count.min(0xFFFF)));
        self.shapes(mode, &names, None, memory);
        self.names = names;
    }

    /// `glDrawElements`.
    pub fn draw_elements(
        &mut self,
        mode: u32,
        count: u32,
        kind: u32,
        at: u32,
        memory: &dyn Memory,
    ) {
        let each = match kind {
            UNSIGNED_BYTE => 1,
            UNSIGNED_SHORT => 2,
            _ => return self.wrong(INVALID_ENUM),
        };
        let mut names = core::mem::take(&mut self.names);
        names.clear();
        let mut order = None;
        memory.lend(at, count as usize * each, &mut |raw| {
            match each {
                1 => names.extend(raw.iter().map(|&b| u32::from(b))),
                _ => names.extend(
                    raw.as_chunks()
                        .0
                        .iter()
                        .map(|&b| u32::from(u16::from_le_bytes(b))),
                ),
            }
            if mode == TRIANGLES {
                order = self.orders.of(at, raw, each);
            }
        });
        self.shapes(mode, &names, order, memory);
        self.names = names;
    }

    fn shapes(&mut self, mode: u32, names: &[u32], order: Option<usize>, memory: &dyn Memory) {
        if !(TRIANGLES..=TRIANGLE_FAN).contains(&mode) {
            if mode < TRIANGLES {
                self.missed |= miss::LINES;
            } else {
                self.wrong(INVALID_ENUM);
            }
            return;
        }
        let (low, high) = match order.map_or(&[][..], |o| self.orders.once(o)) {
            [low, .., high] => (u32::from(*low), u32::from(*high)),
            _ => match (names.iter().min(), names.iter().max()) {
                (Some(&low), Some(&high)) => (low, high),
                _ => return,
            },
        };
        if names.len() < 3 || !self.vertex.on || self.cull && self.cull_side == FRONT_AND_BACK {
            return;
        }
        let place = self.placed();
        // GL's front is counted with y up; the screen's goes down, and
        // turning it changes nothing
        let shown = match (self.cull, self.front == CW, self.cull_side == FRONT) {
            (false, _, _) => 0,
            (true, cw, front) => {
                if cw != front {
                    1
                } else {
                    -1
                }
            }
        };
        let all = (low, (high - low) as usize + 1);
        let (told, mut far_up, mut any) = (memory.told(), 0, false);
        let (at, len) = lies(&self.vertex, all);
        memory.lend(at, len, &mut |places| {
            let orders = core::mem::take(&mut self.orders);
            let once = order.map_or(&[][..], |o| orders.once(o));
            far_up = self.place((names, once), all, &place, places);
            self.orders = orders;
            if !told {
                any = self.look(mode, names, low, shown);
                if !any {
                    return;
                }
            }
            let (least, part) = if told {
                (0, all)
            } else {
                let least = self.wanted.iter().copied().min().unwrap_or(0);
                let most = self.wanted.iter().copied().max().unwrap_or(0);
                let n = (most - least) as usize + 1;
                (least, (low.wrapping_add(least), n))
            };
            let arrays = self.others(part);
            lent(
                memory,
                &arrays,
                [places, &[], &[], &[], &[]],
                1,
                &mut |raw| {
                    if told {
                        any = self.look(mode, names, low, shown);
                    }
                    if any {
                        self.finish(least, raw);
                    }
                },
            );
        });
        if any {
            self.ready((mode, order), names, low, &place, (far_up, shown));
        }
    }

    /// Which of the draw's triangles are seen, and whose corners are wanted;
    /// whether any is.
    ///
    /// Iterate: most of a busy frame's triangles face away, so that answer
    /// comes first and by the least: a look at the sides, one product, its
    /// sign.
    fn look(&mut self, mode: u32, names: &[u32], low: u32, shown: i64) -> bool {
        let count = match mode {
            TRIANGLES => names.len() / 3,
            _ => names.len() - 2,
        };
        let mut seen = core::mem::take(&mut self.seen);
        let mut wanted = core::mem::take(&mut self.wanted);
        seen.clear();
        seen.reserve(count);
        wanted.clear();
        let mut cut = false;
        let new = self.draw + 1;
        let (corners, worked) = (&self.corners[..], &mut self.worked[..]);
        let mut one = |names: [u32; 3]| {
            let t = names.map(|n| (n - low) as usize);
            let c = [&corners[t[0]], &corners[t[1]], &corners[t[2]]];
            let how = if c[0].out | c[1].out | c[2].out != 0 {
                if c[0].out & c[1].out & c[2].out != 0 {
                    Seen::No
                } else {
                    cut = true;
                    Seen::Cut
                }
            } else if hidden(c, shown) || unseen(c) {
                Seen::No
            } else {
                Seen::Whole
            };
            seen.push(how);
            if how != Seen::No {
                for i in t {
                    if worked[i] != new {
                        worked[i] = new;
                        wanted.push(i as u32);
                    }
                }
            }
        };
        if mode == TRIANGLES {
            names.as_chunks().0.iter().for_each(|&t| one(t));
        } else {
            (0..count).for_each(|k| one(three(mode, k).map(|i| names[i])));
        }
        let any = !wanted.is_empty();
        (self.seen, self.wanted, self.cut) = (seen, wanted, cut);
        any
    }

    /// The shapes of corners worked already, into the frame.
    fn ready(
        &mut self,
        (mode, order): (u32, Option<usize>),
        names: &[u32],
        low: u32,
        place: &Place,
        (far_up, shown): (u32, i64),
    ) {
        // (no colours let through: mixed as nothing of the new, all of the old)
        let blend = match self.coloured {
            true => self.blend.then_some(self.factors),
            false => Some((0, 1)),
        };
        for u in self.units.iter().filter(|u| u.on) {
            self.textures.drawn_with(u.bound);
        }
        let z = if self.depth {
            (self.depth_by, self.depth_write)
        } else {
            Z_OFF
        };
        // (a texture's own holes are left out where the game tests nothing)
        let u = &self.units[0];
        let holes = u.on && self.textures.drawn(Some(u.bound)).holes;
        let (by, least) = match (self.alpha, holes) {
            (true, _) => self.alpha_by,
            (_, true) => (6, 128),
            _ => (7, 0),
        };
        let words = |k: usize| {
            let u = &self.units[k];
            let t = self.textures.drawn(u.on.then_some(u.bound));
            let [a, b, _] = t.words(self.base);
            // (one that is off is white, and changes nothing)
            let env = if u.on { u.env } else { Env::Times };
            [a, b, env.word(k, t.alpha)]
        };
        let (t, second) = (words(0), self.units[1].on.then(|| words(1)));
        let test = (self.alpha || holes).then_some((by, least));
        let texels = |k: usize| {
            let u = &self.units[k];
            let t = self.textures.drawn(u.on.then_some(u.bound));
            Texels::of(t.alpha, t.tex0)
        };
        let texels = texels(0).max(texels(1));
        let mut alphas = self
            .wanted
            .iter()
            .map(|&i| self.corners[i as usize].colour >> 24);
        let first = alphas.next().unwrap_or(255);
        let even = alphas.all(|a| a == first).then_some(first);
        let Some((test, blend, z)) = one_kind(test, blend, z, texels, even) else {
            return;
        };
        let (by, least) = test.unwrap_or((7, 0));
        // (a picture drawn over with nothing to test or mix is the quick
        // kind; the alpha test acts on its own kind alone)
        let tsp = tsp(self.smooth, test.is_some(), blend, z);
        let isp = rp_drv_mbx3d::alpha_test(by, least);
        self.say([tsp, isp], t, second);
        let two = second.is_some();

        let mut out = Strips {
            words: core::mem::take(&mut self.frame),
            head: 0,
            n: 0,
            tail: [0; 3],
            up: far_up,
            two,
        };
        let corners = core::mem::take(&mut self.corners);
        // (the nearest wins whatever comes first: any order does)
        let order = match order {
            Some(o) if blend.is_none() && z.1 && matches!(z.0, 1 | 3) => self.orders.at(o),
            _ => &[],
        };
        for k in 0..self.seen.len() {
            let k = order.get(k).map_or(k, |&k| k.into());
            let seen = self.seen[k];
            if seen == Seen::No {
                continue;
            }
            let t = three(mode, k).map(|i| names[i] - low);
            let c = t.map(|i| &corners[i as usize]);
            if seen == Seen::Cut {
                out.end();
                let c = t.map(|i| (self.before[i as usize], corners[i as usize]));
                clipped(&mut out.words, c, place, shown, (self.smooth, two));
                continue;
            }
            if self.smooth {
                out.triangle(t, &corners);
            } else {
                // (GL's one colour is the last corner's, the chip's the
                // first's: each alone, all three in it)
                out.end();
                out.words.push(STRIP | 3);
                for p in c {
                    let p = Corner {
                        colour: c[2].colour,
                        ..*p
                    };
                    put(&mut out.words, &p, far_up, two);
                }
            }
        }
        out.end();
        self.frame = out.words;
        self.corners = corners;
    }

    /// The corners `names` (or `once`, each once, where that is known) placed, each
    /// once; the most any's 1/w is shifted up.
    ///
    /// Iterate: GL's own order works a corner whole and then looks at the
    /// triangle. Of a busy frame of Heretic's 16,000 triangles 9,900 face
    /// away, so here a corner is only placed, and the light, the colour and
    /// the texture's place are worked ([`Self::finish`]) for those that a
    /// triangle that is seen has.
    fn place(
        &mut self,
        (names, once): (&[u32], &[u16]),
        (low, n): (u32, usize),
        place: &Place,
        raw: &[u8],
    ) -> u32 {
        let joined = *self.joined.get_or_insert_with(|| {
            let last = |s: &Vec<Matrix>| s.last().copied().unwrap_or(Matrix::ONE);
            last(&self.stacks[1]).times(&last(&self.stacks[0]))
        });
        // (flat: every corner as far, as a game's text and its counters)
        let m = &joined.m;
        if m[3] | m[7] | m[11] == 0 && m[0] | m[1] != 0 {
            let [x, y] = [m[0], m[1]].map(i64::from);
            let (x, y) = if place.cross { (y, x) } else { (x, y) };
            let [a, b] = place.half.map(|h| i64::from(h.signum()));
            self.held = Some(over::Right::of(x * a, y * b));
        }
        // (two numbers a draw: placed, and wanted)
        self.draw = self.draw.wrapping_add(2).max(2) & !1;
        if self.corners.len() < n {
            self.corners.resize(n, Corner::default());
            self.worked.resize(n, 0);
        }
        let v = self.vertex;
        let or = [0, 0, 0, one_of(v.kind)];
        let rows = Rows::of(&joined, or[3]);
        let mut far_up = 0;
        let mut one = |c: &mut Corner, k: usize| {
            let at = if v.size < 4 {
                rows.on(numbers(&v, raw, k, [0; 3]))
            } else {
                let p = numbers(&v, raw, k, or);
                core::array::from_fn(|r| joined.row(r, p))
            };
            c.up = 0;
            c.out = past(&at, place);
            if c.out == 0 {
                project(c, &at, place);
                far_up = far_up.max(c.up);
            }
        };
        if once.is_empty() {
            for &name in names {
                let k = (name - low) as usize;
                if self.worked[k] != self.draw {
                    self.worked[k] = self.draw;
                    one(&mut self.corners[k], k);
                }
            }
        } else {
            for &name in once {
                let k = (u32::from(name) - low) as usize;
                one(&mut self.corners[k], k);
            }
        }
        far_up.into()
    }

    /// Where the arrays past the corners' own places lie, in the order they
    /// are asked for, and how long they are (nothing: not used); `part` is
    /// the first entry and how many.
    fn others(&self, part: (u32, usize)) -> [(u32, usize); 4] {
        let placed = self.units.map(|u| u.on && u.coords.on);
        let normals = self.lights.on && self.normals.on;
        [
            (&self.colours, self.colours.on),
            (&self.units[0].coords, placed[0]),
            (&self.normals, normals),
            (&self.units[1].coords, placed[1]),
        ]
        .map(|(a, on)| if on { lies(a, part) } else { (0, 0) })
    }

    /// The corners wanted given their colour and their textures' places:
    /// `raw` is the places' array and [`Self::others`]', those from corner
    /// `least` on.
    fn finish(&mut self, least: u32, raw: [&[u8]; 5]) {
        let on = self.units.map(|u| u.on);
        let placed = self.units.map(|u| u.on && u.coords.on);
        let turned = [2, 3].map(|k| {
            let m = self.stacks[k].last().copied();
            m.filter(|m| *m != Matrix::ONE)
        });
        let lit = self.lights.on.then(|| {
            let model = self.stacks[0].last().copied().unwrap_or(Matrix::ONE);
            *self.lit.get_or_insert_with(|| self.lights.ready(&model))
        });
        // (no colour of the corner's: a texture that replaces it)
        let plain = if self.units[0].on && self.units[0].env == Env::Alone {
            0x00FF_FFFF
        } else {
            0
        };
        let up = if self.vertex.kind == FIXED { 0 } else { 16 };
        // (the few cut are worked once more, so that the rest hold less)
        if self.cut {
            let joined = self.joined.unwrap_or(Matrix::ONE);
            let or = [0, 0, 0, one_of(self.vertex.kind)];
            if self.before.len() < self.corners.len() {
                self.before.resize(self.corners.len(), Before::default());
            }
            for &i in &self.wanted {
                let p = numbers(&self.vertex, raw[0], i as usize, or);
                self.before[i as usize] = core::array::from_fn(|r| joined.row(r, p));
            }
        }
        for &name in &self.wanted {
            let (i, k) = (name as usize, (name - least) as usize);
            let mut colour = self.colour;
            if self.colours.on {
                let a = self.colours;
                let b = &raw[1][k * a.stride as usize..];
                let part = |i: usize| match a.kind {
                    _ if i >= a.size as usize => 255,
                    UNSIGNED_BYTE => u32::from(b[i]),
                    kind => byte(number(&b[i * bytes_of(kind) as usize..], kind)),
                };
                colour = part(3) << 24 | part(0) << 16 | part(1) << 8 | part(2);
            }
            if let Some(lit) = &lit {
                let mut normal = self.normal;
                if self.normals.on {
                    let a = &self.normals;
                    // (a whole number's most is one)
                    let by = match a.kind {
                        BYTE => 516,
                        SHORT => 2,
                        _ => 1,
                    };
                    normal = numbers(a, raw[3], k, [0; 3]).map(|v| v * by);
                }
                let p = numbers(&self.vertex, raw[0], i, [0; 3]);
                colour = lit.at(p.map(|v| v << up), normal, colour);
            }
            let mut uv = [[0; 2]; 2];
            for (u, from) in [(0, 2), (1, 4)] {
                if placed[u] {
                    let a = &self.units[u].coords;
                    let up = if a.kind == FIXED { 0 } else { 16 };
                    uv[u] = numbers(a, raw[from], k, [0; 2]).map(|n| n << up);
                } else if on[u] {
                    uv[u] = self.units[u].held;
                } else {
                    continue;
                }
                if let Some(m) = &turned[u] {
                    let p = [uv[u][0], uv[u][1], 0, 1 << 16];
                    uv[u] = [0, 1].map(|r| shifted(m.row(r, p), m.q));
                }
            }
            let c = &mut self.corners[i];
            (c.colour, c.uv) = (colour | plain, uv);
        }
    }

    /// What the frame has so far given to a chip that has room, whole shapes
    /// at a time: asked after a draw, which may be far from the frame's end.
    pub fn pour(&mut self, chip: &mut impl Chip) {
        if self.poured < self.frame.len() {
            self.poured += chip.pour(&self.frame[self.poured..]);
        }
    }

    /// `eglSwapBuffers`.
    pub fn swap(&mut self, chip: &mut impl Chip) {
        if self.frame.is_empty() {
            return;
        }
        chip.frame(&self.frame[core::mem::take(&mut self.poured)..]);
        self.textures.next_frame();
        self.frame.clear();
        self.said = [0; 9];
    }
}

/// Where entries `from` and on, `n` of them, of array `a` lie, and how long
/// they are.
fn lies(a: &Array, (from, n): (u32, usize)) -> (u32, usize) {
    let last = a.size * bytes_of(a.kind);
    let len = (n - 1) * a.stride as usize + last as usize;
    (a.at.wrapping_add(from.wrapping_mul(a.stride)), len)
}

/// `f` with `have`, its places from `k` on filled with the stretches `of`
/// the program's memory.
fn lent(
    memory: &dyn Memory,
    of: &[(u32, usize)],
    have: [&[u8]; 5],
    k: usize,
    f: &mut dyn FnMut([&[u8]; 5]),
) {
    match of {
        [] => f(have),
        [(_, 0), rest @ ..] => lent(memory, rest, have, k + 1, f),
        [(at, len), rest @ ..] => memory.lend(*at, *len, &mut |b| {
            let mut have = have;
            have[k] = b;
            lent(memory, rest, have, k + 1, f);
        }),
    }
}

/// One, in an array's kind.
const fn one_of(kind: u32) -> i32 {
    if kind == FIXED { 1 << 16 } else { 1 }
}

/// `v / 2^q`, held to 32 bits.
fn shifted(v: i64, q: i32) -> i32 {
    let v = match q {
        64.. => 0,
        1..64 => v >> q,
        _ => v.saturating_mul(1 << (-q).min(62)),
    };
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// A 16.16 part of one as a byte.
fn byte(v: i32) -> u32 {
    ((v.clamp(0, 1 << 16) * 255 + (1 << 15)) >> 16) as u32
}

fn argb(rgba: [i32; 4]) -> u32 {
    let [r, g, b, a] = rgba.map(byte);
    a << 24 | r << 16 | g << 8 | b
}

/// A place on the screen, never past it (rounding may be, by one part in
/// 65,536).
fn on_screen(v: i32, way: usize) -> u32 {
    v.clamp(0, [SCREEN.0, SCREEN.1][way] << 16) as u32
}

/// How far inside side `side` of the picture `at` is: below zero past it.
/// Near, far, left, right, bottom, top.
fn inside(at: &[i64; 4], side: usize, place: &Place) -> i64 {
    let w = at[3];
    let of = |part: i64| match part {
        0x4000_0000 => w,
        -0x4000_0000 => -w,
        _ => ((i128::from(w) * i128::from(part)) >> 30) as i64,
    };
    match side {
        0 => at[2] + w,
        1 => w - at[2],
        2 => at[0] - of(place.sides[0]),
        3 => of(place.sides[1]) - at[0],
        4 => at[1] - of(place.sides[2]),
        _ => of(place.sides[3]) - at[1],
    }
}

/// The sides `at` is past, a bit each: by more than a thousandth of a
/// pixel, as a square over the whole picture has its corners on the sides
/// and the last bit falls either way ([`on_screen`] holds them).
fn past(at: &[i64; 4], place: &Place) -> u8 {
    // (nearly every corner is inside: three tests for its six sides)
    let w = at[3];
    if place.whole && w > 0 {
        let most = w + (w >> 18);
        if at[0].abs() <= most && at[1].abs() <= most && at[2].abs() <= most {
            return 0;
        }
    }
    let mut out = if at[3] <= 0 { NEAR } else { 0 };
    for side in 0..6 {
        if inside(at, side, place) < -(at[3].max(0) >> 18) {
            out |= 1 << side;
        }
    }
    out
}

/// How far past its depth a clear lies: half of the least a 16-bit depth
/// tells apart, in the chip's 20 bits. What is drawn exactly as far (a sky,
/// `glDepthRange(1, 1)`) is there by OpenGL's rule, but the chip works its
/// depth out again at each pixel and came out a hair farther at one in some
/// 15 (Quake 3's sky, 2026-12-30: 682 black pixels of 10,000 looked at).
pub const BEHIND: i32 = 8;

/// A corner on the picture put on the screen.
fn project(c: &mut Corner, at: &Before, p: &Place) {
    let w = at[3];
    // (w's top bit at 62, so that x and y, no longer than it, fit)
    let up = w.leading_zeros() - 1;
    let r = recip((w << up >> 31) as u32);
    let ndc = |v: i64| ((v << up >> 31) * i64::from(r)) >> 32;
    let (x, y, z) = (ndc(at[0]), ndc(at[1]), ndc(at[2]));
    let (a, b) = if p.cross { (y, x) } else { (x, y) };
    let to = |k: usize, v: i64| p.mid[k] + ((v * i64::from(p.half[k]) + (1 << 29)) >> 30) as i32;
    (c.x, c.y) = (to(0, a), to(1, b));
    // (from -1 and 1 to near and far, with 20 bits after the point)
    let deep = ((z + (1 << 30)) >> 1).clamp(0, 1 << 30);
    c.z = (p.near << 4) + ((deep * i64::from(p.deep)) >> 26) as i32;
    (c.r, c.up) = (r, up as u8);
}

/// Whether three corners on the screen turn the way that isn't `shown` (0:
/// both are), or are no wider than nothing.
fn hidden(c: [&Corner; 3], shown: i64) -> bool {
    let d = |k: usize| (i64::from(c[k].x - c[0].x), i64::from(c[k].y - c[0].y));
    let ((ax, ay), (bx, by)) = (d(1), d(2));
    let area = ax * by - ay * bx;
    match shown {
        0 => area == 0,
        1.. => area <= 0,
        _ => area >= 0,
    }
}

/// Whether three corners on the screen have no pixel's centre between them:
/// the chip fills a pixel by its centre (measured on the X51v, 2700g.md), so
/// nothing of the triangle would show.
///
/// Iterate: the vendor's library sends every triangle that faces the glass.
/// A third to near a half of a Heretic level's 5,400 to 8,900 are such ones
/// (its far models), at a corner's full price to the processor, the bus and
/// the chip. A sixteenth of a pixel is given each way, so that a triangle
/// the chip rounds onto a centre is never left out.
fn unseen(c: [&Corner; 3]) -> bool {
    const HALF: i32 = 1 << 15;
    const NEAR_BY: i32 = 1 << 12;
    // (the centres in the box around it, the first and the last)
    let span = |v: [i32; 3]| {
        let (lo, hi) = (v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2]));
        (
            (lo - HALF - NEAR_BY + 0xFFFF) >> 16,
            (hi - HALF + NEAR_BY) >> 16,
        )
    };
    let (x0, x1) = span(c.map(|c| c.x));
    let (y0, y1) = span(c.map(|c| c.y));
    if x1 < x0 || y1 < y0 {
        return true;
    }
    if x1 - x0 > 1 || y1 - y0 > 1 {
        return false;
    }
    // (four at most: each looked at from the three sides)
    let side = |a: &Corner, b: &Corner, x: i32, y: i32| {
        let (dx, dy) = (i64::from(b.x - a.x), i64::from(b.y - a.y));
        (
            dx * i64::from(y - a.y) - dy * i64::from(x - a.x),
            i64::from(NEAR_BY) * (dx.abs() + dy.abs()),
        )
    };
    let turn = side(c[0], c[1], c[2].x, c[2].y).0.signum();
    !(x0..=x1).any(|x| {
        (y0..=y1).any(|y| {
            let (x, y) = ((x << 16) + HALF, (y << 16) + HALF);
            [(0, 1), (1, 2), (2, 0)].iter().all(|&(a, b)| {
                let (far, by) = side(c[a], c[b], x, y);
                turn * far >= -by
            })
        })
    })
}

/// A corner's words, with its place in the second texture where there are
/// `two`; `far_up` is the most any of its draw's 1/w is shifted.
fn put(words: &mut Vec<u32>, c: &Corner, far_up: u32, two: bool) {
    // (room asked for once, and each a push: `extend` calls to copy)
    words.reserve(9);
    words.push(on_screen(c.x, 0));
    words.push(on_screen(c.y, 1));
    words.push(c.z as u32);
    // (the nearest from 8 to 16; the farthest never nothing)
    let r = c.r.checked_shr(11 + far_up - u32::from(c.up));
    words.push(r.unwrap_or(0).max(1));
    words.push(c.colour);
    words.push(c.uv[0][0] as u32);
    words.push(c.uv[0][1] as u32);
    if two {
        words.push(c.uv[1][0] as u32);
        words.push(c.uv[1][1] as u32);
    }
}

/// Triangles joined into strips as they come.
///
/// Iterate: a triangle whose side the last two corners sent make goes on
/// from them for one corner more. The second of a strip may turn the first
/// round to make it so, which finds the quads of a list and the pairs of a
/// fan too, with no list of neighbours kept.
struct Strips {
    words: Vec<u32>,
    /// Where the open strip starts, and its corners (0: none is open).
    head: usize,
    n: u32,
    /// Its last three.
    tail: [u32; 3],
    up: u32,
    /// Its corners have a place in the second texture.
    two: bool,
}

impl Strips {
    fn end(&mut self) {
        if self.n > 0 {
            self.words[self.head] |= self.n;
            self.n = 0;
        }
    }

    fn triangle(&mut self, t: [u32; 3], corners: &[Corner]) {
        let corner = CORNER + if self.two { 2 } else { 0 };
        if self.n == 3 {
            // (the one corner of the first that the new one hasn't goes to
            // its front)
            let others = self.tail.iter().filter(|c| !t.contains(c));
            if others.count() == 1
                && let Some(k) = self.tail.iter().position(|c| !t.contains(c))
            {
                self.tail.rotate_left(k);
                let at = self.head + 1;
                self.words[at..at + 3 * corner].rotate_left(k * corner);
            }
        }
        // (a strip of four covers the same with its middle two the other way
        // round: turned so where that is the way on, as a grid's rows need)
        if self.n == 4
            && t.contains(&self.tail[0])
            && t.contains(&self.tail[2])
            && !t.contains(&self.tail[1])
        {
            self.tail.swap(0, 1);
            let at = self.head + 1 + corner;
            self.words[at..at + 2 * corner].rotate_left(corner);
        }
        let [_, a, b] = self.tail;
        if self.n > 0
            && self.n < 255
            && t.contains(&a)
            && t.contains(&b)
            && let Some(&c) = t.iter().find(|&&c| c != a && c != b)
        {
            put(&mut self.words, &corners[c as usize], self.up, self.two);
            self.tail = [a, b, c];
            self.n += 1;
            return;
        }
        self.end();
        self.head = self.words.len();
        self.words.push(STRIP);
        for c in t {
            put(&mut self.words, &corners[c as usize], self.up, self.two);
        }
        (self.tail, self.n) = (t, 3);
    }
}

/// A triangle partly off the picture, cut to it: a fan of what is left.
#[cold]
#[inline(never)]
fn clipped(
    words: &mut Vec<u32>,
    c: [(Before, Corner); 3],
    place: &Place,
    shown: i64,
    (smooth, two): (bool, bool),
) {
    let mut now = [(Before::default(), Corner::default()); 10];
    let mut n = 3;
    now[..3].copy_from_slice(&c);
    if !smooth {
        for p in &mut now[..3] {
            p.1.colour = c[2].1.colour;
        }
    }
    let past = c[0].1.out | c[1].1.out | c[2].1.out;
    for side in (0..6).filter(|s| past >> s & 1 != 0) {
        let mut next = [(Before::default(), Corner::default()); 10];
        let mut m = 0;
        for k in 0..n {
            let (a, b) = (&now[k], &now[(k + 1) % n]);
            let (da, db) = (inside(&a.0, side, place), inside(&b.0, side, place));
            if da >= 0 && m < next.len() {
                next[m] = *a;
                m += 1;
            }
            if (da >= 0) != (db >= 0) && m < next.len() {
                // (from the inside out, whichever way round: two triangles
                // with this side cut it at the same place)
                next[m] = if da >= 0 {
                    between(a, b, part(da, da - db))
                } else {
                    between(b, a, part(db, db - da))
                };
                m += 1;
            }
        }
        (now, n) = (next, m);
        if n < 3 {
            return;
        }
    }
    let mut up = 0;
    for (at, c) in &mut now[..n] {
        if at[3] <= 0 {
            return;
        }
        // (cut on the side, or past it by the last bit)
        for (k, s) in [(0, 0), (1, 2)] {
            let w = i128::from(at[3]);
            let of = |p: i64| ((w * i128::from(p)) >> 30) as i64;
            let (lo, hi) = (of(place.sides[s]), of(place.sides[s + 1]));
            at[k] = at[k].max(lo).min(hi.max(lo));
        }
        at[2] = at[2].clamp(-at[3], at[3]);
        project(c, at, place);
        up = up.max(c.up);
    }
    // (cut, it turns the way it did: any three of its corners say so, but
    // the first may be in a line)
    let seen = (1..n - 1).any(|k| {
        let c = [&now[0].1, &now[k].1, &now[k + 1].1];
        !hidden(c, shown) && !unseen(c)
    });
    if seen {
        words.push(FAN | n as u32);
        for (_, c) in &now[..n] {
            put(words, c, up.into(), two);
        }
    }
}

/// The corner `t` (30 bits after the point) of the way from `a` to `b`.
fn between((pa, a): &(Before, Corner), (pb, b): &(Before, Corner), t: i64) -> (Before, Corner) {
    let wide = |a: i64, b: i64| {
        a + (((i128::from(b) - i128::from(a)) * i128::from(t) + (1 << 29)) >> 30) as i64
    };
    let mut colour = 0;
    for s in [0, 8, 16, 24] {
        let of = |c: u32| i64::from(c >> s & 255);
        colour |= (wide(of(a.colour), of(b.colour)) as u32) << s;
    }
    let at = core::array::from_fn(|k| wide(pa[k], pb[k]));
    let c = Corner {
        colour,
        uv: core::array::from_fn(|u| {
            let of = |k: usize| wide(i64::from(a.uv[u][k]), i64::from(b.uv[u][k])) as i32;
            [of(0), of(1)]
        }),
        ..Corner::default()
    };
    (at, c)
}

/// The sine and the cosine of `angle` (16.16 degrees), 28 bits after the
/// point.
///
/// Iterate: a table with lines between its points is right to a dozen bits
/// and is a kilobyte; the series to the ninth power within an eighth of a
/// turn is eight multiplies, right to 27 bits.
#[must_use]
pub fn sin_cos(angle: i32) -> (i64, i64) {
    const ONE: i64 = 1 << 28;
    let turn = 360 << 16;
    // (from the nearest quarter: -45 to 45 degrees)
    let a = i64::from(angle).rem_euclid(turn);
    let quarter = (a + (45 << 16)) / (90 << 16);
    let left = a - quarter * (90 << 16);
    // a degree of 16.16 is pi / 180 / 65,536: with 28 + 32 bits
    let x = (left * 0x47_7D1A_894A) >> 32;
    let by = |a: i64, b: i64| (a * b + (1 << 27)) >> 28;
    let xx = by(x, x);
    let s = by(
        x,
        ONE - by(
            xx,
            ONE / 6 - by(xx, ONE / 120 - by(xx, ONE / 5040 - by(xx, ONE / 362_880))),
        ),
    );
    let c = ONE
        - by(
            xx,
            ONE / 2 - by(xx, ONE / 24 - by(xx, ONE / 720 - by(xx, ONE / 40_320))),
        );
    match quarter & 3 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}
