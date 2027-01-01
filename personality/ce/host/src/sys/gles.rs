//! `libgles_cl.dll`: an old game's 3D, given to [`rp_ce_gles`].
//!
//! Rule 0. The vendor's library offered eight kinds of surface, which most
//! games walk through to find the one the glass has. Here there is that one:
//! 565 with a depth of 16 bits, on the whole screen. And it says it has one
//! texture unit, so a game with a path for one takes it; a second is drawn
//! once ours does.

use alloc::boxed::Box;
use alloc::vec::Vec;

use rp_ce_api::Dll;
use rp_ce_gles::{Chip, Gl, Memory, Picture, words};

use super::desk::desk;
use super::{Cx, library};

/// The one display, its one configuration, context and surface.
const ONE: u32 = 1;

/// The errors EGL has here.
const SUCCESS: u32 = 0x3000;
const NOT_INITIALIZED: u32 = 0x3001;

/// What the program's 3D remembers.
pub struct Drawing {
    gl: Gl,
    /// `GL_UNPACK_ALIGNMENT`.
    align: u32,
    /// The frames given, and what was asked for that isn't drawn yet.
    frames: u32,
    missed: u32,
    pace: Pace,
    counter: Option<super::fps::Counter>,
    /// Where `glGetString`'s answers lie, once asked for, and
    /// `eglQueryString`'s.
    said: [u32; 7],
}

/// How fast the frames came since the last line of the log: what a run on
/// the X51v is judged by (30 a second is 33 ms each).
#[derive(Clone, Copy, Default)]
struct Pace {
    last: u32,
    ms: u32,
    worst: u32,
    late: u32,
}

impl Pace {
    /// A frame given at `now` ms.
    fn frame(&mut self, now: u32) {
        let took = now.wrapping_sub(core::mem::replace(&mut self.last, now));
        self.ms += took;
        self.worst = self.worst.max(took);
        self.late += u32::from(took > 34);
    }
}

/// The program and the 2700G, as [`rp_ce_gles`] has them.
pub(super) struct Through<'a>(pub(super) &'a Cx<'a>);

impl Memory for Through<'_> {
    fn read(&self, at: u32, to: &mut [u8]) {
        self.0.m.read(at, to);
    }
    fn lend(&self, at: u32, len: usize, f: &mut dyn FnMut(&[u8])) {
        self.0.m.lend(at, len, f);
    }
    fn told(&self) -> bool {
        self.0.m.told()
    }
}

impl Chip for Through<'_> {
    fn store(&mut self, at: u32, texels: &[u16]) {
        self.0.m.texels(at, texels);
    }
    fn load(&mut self, at: u32, to: &mut [u16]) {
        self.0.m.texels_back(at, to);
    }
    fn frame(&mut self, words: &[u32]) {
        self.0.m.frame(words);
    }
    fn pour(&mut self, words: &[u32]) -> usize {
        self.0.m.pour(words)
    }
    fn wait(&mut self) {
        self.0.m.drawn();
    }
}

/// `f` with the program's 3D; nothing where it made none. It is taken from
/// the desk meanwhile, as drawing reads the program's memory and may wait.
fn with<R: Default>(cx: &Cx<'_>, f: impl FnOnce(&mut Drawing) -> R) -> R {
    let Some(mut d) = desk(cx, |d| d.drawing.take()) else {
        return R::default();
    };
    let r = f(&mut d);
    desk(cx, |k| k.drawing = Some(d));
    r
}

/// The same with GL alone, for a call that answers nothing.
fn gl(cx: &Cx<'_>, f: impl FnOnce(&mut Gl)) -> u64 {
    with(cx, |d| f(&mut d.gl));
    0
}

/// A draw, and what the frame has so far to the chip if it has room.
fn draws(cx: &Cx<'_>, f: impl FnOnce(&mut Gl)) -> u64 {
    with(cx, |d| {
        f(&mut d.gl);
        d.gl.pour(&mut Through(cx));
    });
    0
}

/// How many frames from one line of the log to the next.
const SAID_EVERY: u32 = 256;

fn swap(cx: &Cx<'_>) -> u64 {
    super::gx::solid(cx);
    with(cx, |d| {
        let now = cx.m.system(super::Sys::Clock, [0; 4]);
        if let Some(c) = &mut d.counter {
            c.frame(now, &mut d.gl, cx);
        }
        d.gl.swap(&mut Through(cx));
        if d.frames == 0 {
            d.pace.last = now;
            cx.m.note("3D frames given: ", 1);
        }
        cx.m.held(d.gl.way());
        d.pace.frame(now);
        d.frames = d.frames.wrapping_add(1);
        if d.frames.is_multiple_of(SAID_EVERY) {
            cx.m.note("3D frames given: ", d.frames);
            cx.m.note("  the last 256 took, ms: ", d.pace.ms);
            cx.m.note("  the longest, ms: ", d.pace.worst);
            cx.m.note("  longer than 34 ms: ", d.pace.late);
            d.pace = Pace {
                last: now,
                ..Pace::default()
            };
        }
        let new = d.gl.missed() & !d.missed;
        if new != 0 {
            d.missed |= new;
            cx.m.note(
                "3D it asked for that isn't drawn yet (gles miss bits): ",
                new,
            );
        }
    });
    1
}

fn initialize(cx: &Cx<'_>) -> u64 {
    if cx.m.solid().is_none() {
        return 0;
    }
    cx.put(cx.n(1), &[1]);
    cx.put(cx.n(2), &[0]);
    1
}

/// The one configuration given: `to` it goes, of `room`; how many to `n`.
fn configs(cx: &Cx<'_>, to: u32, room: u32, n: u32) -> u64 {
    if room > 0 {
        cx.put(to, &[ONE]);
    }
    cx.put(n, &[if to != 0 && room == 0 { 0 } else { 1 }]);
    1
}

/// `eglGetConfigAttrib`.
fn attribute(cx: &Cx<'_>) -> u64 {
    const NONE: u32 = 0x3038;
    let v = match cx.n(2) {
        // the color's bits, and red's, green's and blue's
        0x3020 | 0x3025 => 16,
        0x3022 | 0x3024 => 5,
        0x3023 => 6,
        // drawn on by GDI too; its number; a window's
        0x3028 | 0x302D => 1,
        0x3033 => 4,
        0x3027 | 0x302F | 0x3034 => NONE,
        // no alpha, stencil, levels, samples or pictures out of sight
        0x3021 | 0x3026 | 0x3029..=0x302C | 0x302E | 0x3030..=0x3032 => 0,
        _ => return 0,
    };
    cx.put(cx.n(3), &[v]);
    1
}

fn create_context(cx: &Cx<'_>) -> u64 {
    let Some((base, room)) = cx.m.solid() else {
        return 0;
    };
    let (w, h) = cx.m.screen();
    let picture = Picture {
        size: (w.cast_unsigned(), h.cast_unsigned()),
        turned: false,
    };
    cx.m.drawn();
    #[cfg_attr(
        target_os = "none",
        expect(unused_mut, reason = "the PC's follows the recording")
    )]
    let mut gl = Gl::new(picture, base, room, &mut Through(cx));
    #[cfg(not(target_os = "none"))]
    if let Some(on) = desk(cx, |d| d.for_the_model) {
        gl.made_by(on);
    }
    let made = Box::new(Drawing {
        gl,
        align: 4,
        frames: 0,
        pace: Pace::default(),
        counter: cx.m.shows_fps().then(super::fps::Counter::default),
        missed: 0,
        said: [0; 7],
    });
    desk(cx, |d| d.drawing = Some(made));
    u64::from(ONE)
}

fn destroy_context(cx: &Cx<'_>) -> u64 {
    cx.m.drawn();
    // (let go outside the desk)
    drop(desk(cx, |d| d.drawing.take()));
    1
}

fn egl_error(cx: &Cx<'_>) -> u64 {
    // (each call here either does what it says or there is no 3D)
    u64::from(if cx.m.solid().is_some() {
        SUCCESS
    } else {
        NOT_INITIALIZED
    })
}

/// `glGetString`: in the program's memory, once.
fn string(cx: &Cx<'_>) -> u64 {
    let which = cx.n(0).wrapping_sub(0x1F00);
    let s: &[u8] = match which {
        0 => b"RetroPane\0",
        1 => b"2700G\0",
        2 => b"OpenGL ES-CL 1.0\0",
        // (no extension with functions of its own: those aren't here)
        3 => b"GL_IMG_texture_compression_pvrtc \0",
        _ => return 0,
    };
    with(cx, |d| told(cx, &mut d.said[which as usize], s))
}

/// `s` in the program's memory, written the first time: `at`.
fn told(cx: &Cx<'_>, at: &mut u32, s: &[u8]) -> u64 {
    if *at == 0 {
        *at = cx.alloc(s.len() as u32);
        if *at != 0 {
            cx.m.write(*at, s);
        }
    }
    u64::from(*at)
}

/// `eglQueryString`: asked before there is a context too, when each asking
/// has its own (a few bytes, and a game asks once).
fn egl_string(cx: &Cx<'_>) -> u64 {
    let which = cx.n(1).wrapping_sub(0x3053);
    let s: &[u8] = match which {
        0 => b"RetroPane\0",
        1 => b"1.0\0",
        2 => b"\0",
        _ => return 0,
    };
    let kept = with(cx, |d| told(cx, &mut d.said[4 + which as usize], s));
    if kept != 0 { kept } else { told(cx, &mut 0, s) }
}

/// `eglQuerySurface`: the one surface is the whole screen.
fn query_surface(cx: &Cx<'_>) -> u64 {
    let (w, h) = cx.m.screen();
    let v = match cx.n(2) {
        0x3056 => h.cast_unsigned(),
        0x3057 => w.cast_unsigned(),
        0x3028 => ONE,
        _ => 0,
    };
    cx.put(cx.n(3), &[v]);
    1
}

/// The picture shown last, `w` by `h` of it from `x`, `y` (GL's, from the
/// bottom up), 565; black past its sides.
///
/// Iterate: GL reads the picture being made, which on this chip isn't drawn
/// until it is whole: the usual way draws it early and waits, a frame lost
/// each time. A game reads one for a picture of a saved place or a blur,
/// and the frame before does.
fn shown(cx: &Cx<'_>, (x, y): (i32, i32), (w, h): (u32, u32)) -> Vec<u16> {
    let (across, down) = cx.m.screen();
    let mut row = alloc::vec![0; 480];
    let mut out = Vec::with_capacity((w * h) as usize);
    cx.m.drawn();
    for k in 0..h.cast_signed() {
        let up = y.saturating_add(k);
        let there = (0..down).contains(&up);
        if there {
            cx.m.glass(((down - 1 - up) * 640 / down) as usize, &mut row);
        }
        out.extend((0..w.cast_signed()).map(|k| {
            let at = x.saturating_add(k);
            if there && (0..across).contains(&at) {
                row[(at * 480 / across) as usize]
            } else {
                0
            }
        }));
    }
    out
}

/// More than a texture, or the screen, ever is: a wrong number.
const fn too_big(size: (u32, u32)) -> bool {
    size.0 > 1024 || size.1 > 1024
}

/// `glReadPixels`: as RGBA bytes, or as 565.
fn read_pixels(cx: &Cx<'_>) -> u64 {
    let (size, kind) = ((cx.n(2), cx.n(3)), (cx.n(4), cx.n(5)));
    let bytes = match kind {
        (words::RGBA, words::UNSIGNED_BYTE) => 4,
        (words::RGB, words::US_565) => 2,
        _ => return gl(cx, Gl::refused),
    };
    if too_big(size) || size.0 == 0 {
        return gl(cx, Gl::refused);
    }
    let pixels = shown(cx, (cx.i(0), cx.i(1)), size);
    for (k, row) in pixels.chunks(size.0 as usize).enumerate() {
        // (rows start on four bytes, `GL_PACK_ALIGNMENT`'s first value)
        let at = cx.n(6) + k as u32 * (size.0 * bytes).next_multiple_of(4);
        let b: Vec<u8> = if bytes == 2 {
            row.iter().flat_map(|p| p.to_le_bytes()).collect()
        } else {
            row.iter()
                .flat_map(|&p| {
                    let wide = u32::from(p);
                    let of = |down: u32, most: u32| ((wide >> down & most) * 255 / most) as u8;
                    [of(11, 31), of(5, 63), of(0, 31), 255]
                })
                .collect()
        };
        cx.m.write(at, &b);
    }
    0
}

/// Texels of our own, for [`Gl`] to read: 565.
struct Ours(Vec<u16>);

impl Memory for Ours {
    fn read(&self, _: u32, to: &mut [u8]) {
        let from = self.0.iter().flat_map(|p| p.to_le_bytes());
        to.iter_mut().zip(from).for_each(|(t, v)| *t = v);
    }
}

/// `glCopyTexImage2D`: a texture of what is on the screen.
fn copy_image(cx: &Cx<'_>) -> u64 {
    let size = (cx.n(5), cx.n(6));
    if too_big(size) {
        return gl(cx, Gl::refused);
    }
    let from = Ours(shown(cx, (cx.i(3), cx.i(4)), size));
    let kind = (words::RGB, words::US_565);
    gl(cx, |g| {
        g.tex_image(cx.n(1), size, kind, 1, 1, (&from, &mut Through(cx)))
    })
}

/// `glCopyTexSubImage2D`: a part of one.
fn copy_part(cx: &Cx<'_>) -> u64 {
    let (to, size) = ((cx.n(2), cx.n(3)), (cx.n(6), cx.n(7)));
    if too_big(size) {
        return gl(cx, Gl::refused);
    }
    let from = Ours(shown(cx, (cx.i(4), cx.i(5)), size));
    let kind = (words::RGB, words::US_565);
    gl(cx, |g| {
        g.tex_part(cx.n(1), (to, size), kind, 1, 1, (&from, &mut Through(cx)))
    })
}

/// `glTexSubImage2D`.
fn tex_part(cx: &Cx<'_>) -> u64 {
    let part = ((cx.n(2), cx.n(3)), (cx.n(4), cx.n(5)));
    let kind = (cx.n(6), cx.n(7));
    with(cx, |d| {
        let io = (&Through(cx) as &dyn Memory, &mut Through(cx));
        d.gl.tex_part(cx.n(1), part, kind, cx.n(8), d.align, io);
    });
    0
}

/// `glGetIntegerv`.
fn integer(cx: &Cx<'_>) -> u64 {
    let v: &[u32] = match cx.n(0) {
        // the largest texture, its units, the lights
        0xD33 => &[1024],
        0x84E2 => &[2],
        0xD31 => &[8],
        // the stacks' depths
        0xD36 | 0xD38 | 0xD39 => &[32],
        0xD3A => &[1024, 1024],
        // red, green, blue, alpha, depth, stencil
        0xD52 | 0xD54 => &[5],
        0xD53 => &[6],
        0xD55 | 0xD57 => &[0],
        0xD56 => &[16],
        // `glDrawElements`' most
        0x80E8 | 0x80E9 => &[0xFFFF],
        // the palettes
        0x86A2 => &[14],
        0x86A3 => &[
            0x8B90, 0x8B91, 0x8B92, 0x8B93, 0x8B94, 0x8B95, 0x8B96, 0x8B97, 0x8B98, 0x8B99, 0x8C00,
            0x8C01, 0x8C02, 0x8C03,
        ],
        _ => return 0,
    };
    cx.put(cx.n(1), v);
    0
}

fn gen_textures(cx: &Cx<'_>) -> u64 {
    for k in 0..cx.n(0) {
        let name = with(cx, |d| d.gl.gen_texture());
        cx.put(cx.n(1) + 4 * k, &[name]);
    }
    0
}

fn delete_textures(cx: &Cx<'_>) -> u64 {
    for k in 0..cx.n(0) {
        let name = cx.word(cx.n(1) + 4 * k);
        gl(cx, |g| g.delete_texture(name));
    }
    0
}

fn tex_image(cx: &Cx<'_>) -> u64 {
    let to = &mut Through(cx);
    with(cx, |d| {
        let (size, kind) = ((cx.n(3), cx.n(4)), (cx.n(6), cx.n(7)));
        let from = &Through(cx);
        d.gl.tex_image(cx.n(1), size, kind, cx.n(8), d.align, (from, to));
    });
    0
}

fn compressed(cx: &Cx<'_>) -> u64 {
    let size = (cx.n(3), cx.n(4));
    gl(cx, |g| {
        let io = (&Through(cx) as &dyn Memory, &mut Through(cx));
        g.compressed(cx.n(1), size, cx.n(2), cx.n(7), io);
    })
}

/// `cx`'s first four words.
fn four(cx: &Cx<'_>) -> [i32; 4] {
    [0, 1, 2, 3].map(|k| cx.i(k))
}

/// The numbers argument `at` points to, as many as argument `what` has:
/// no more is read, as they may be the last of the program's memory.
fn given(cx: &Cx<'_>, what: u32, at: u32) -> [i32; 4] {
    let n = match cx.n(what) {
        words::SPOT_DIRECTION => 3,
        words::SPOT_EXPONENT..=words::FADES_LAST | words::SHININESS => 1,
        _ => 4,
    };
    let from = cx.n(at);
    core::array::from_fn(|k| {
        if k < n {
            cx.word(from + 4 * k as u32).cast_signed()
        } else {
            0
        }
    })
}

fn matrix(cx: &Cx<'_>) -> [i32; 16] {
    cx.words::<16>(cx.n(0)).map(u32::cast_signed)
}

fn view(cx: &Cx<'_>, deep: bool) -> u64 {
    let b = [0, 1, 2, 3, 4, 5].map(|k| cx.i(k));
    gl(cx, |g| g.view(b, deep))
}

library!(Dll::Gles, LIST, FUNS, 0, {
    "eglGetDisplay" => |_| u64::from(ONE),
    "eglGetError" => egl_error,
    "eglInitialize" => initialize,
    "eglTerminate" => destroy_context,
    "eglGetConfigs" => |c| configs(c, c.n(1), c.n(2), c.n(3)),
    "eglChooseConfig" => |c| configs(c, c.n(2), c.n(3), c.n(4)),
    "eglGetConfigAttrib" => attribute,
    "eglCreateContext" => create_context,
    "eglDestroyContext" => destroy_context,
    "eglCreateWindowSurface" => |_| u64::from(ONE),
    "eglDestroySurface" => |_| 1,
    "eglMakeCurrent" => |_| 1,
    "eglGetCurrentContext" => |c| u64::from(with(c, |_| ONE)),
    "eglGetCurrentDisplay" => |c| u64::from(with(c, |_| ONE)),
    "eglSwapBuffers" => swap,
    "eglWaitGL" => |_| 1,
    "eglWaitNative" => |_| 1,
    "glActiveTexture" => |c| gl(c, |g| g.active_texture(c.n(0), false)),
    "glAlphaFuncx" => |c| gl(c, |g| g.alpha_func(c.n(0), c.i(1))),
    "glBindTexture" => |c| gl(c, |g| g.bind_texture(c.n(1))),
    "glBlendFunc" => |c| gl(c, |g| g.blend_func(c.n(0), c.n(1))),
    "glClear" => |c| gl(c, |g| g.clear(c.n(0))),
    "glClearColorx" => |c| gl(c, |g| g.clear_color(four(c))),
    "glClearDepthx" => |c| gl(c, |g| g.clear_depth(c.i(0))),
    "glClientActiveTexture" => |c| gl(c, |g| g.active_texture(c.n(0), true)),
    "glColor4x" => |c| gl(c, |g| g.color(four(c))),
    "glColorPointer" => |c| pointer(c, words::COLOR_ARRAY),
    "glCompressedTexImage2D" => compressed,
    "glCullFace" => |c| gl(c, |g| g.cull_face(c.n(0))),
    "glDeleteTextures" => delete_textures,
    "glDepthFunc" => |c| gl(c, |g| g.depth_func(c.n(0))),
    "glDepthMask" => |c| gl(c, |g| g.depth_mask(c.n(0) & 255 != 0)),
    "glDepthRangex" => |c| gl(c, |g| g.depth_range(c.i(0), c.i(1))),
    "glDisable" => |c| gl(c, |g| g.enable(c.n(0), false)),
    "glDisableClientState" => |c| gl(c, |g| g.enable_array(c.n(0), false)),
    "glDrawArrays" => |c| draws(c, |g| g.draw_arrays(c.n(0), c.n(1), c.n(2), &Through(c))),
    "glDrawElements" => |c| draws(c, |g| g.draw_elements(c.n(0), c.n(1), c.n(2), c.n(3), &Through(c))),
    "glEnable" => |c| gl(c, |g| g.enable(c.n(0), true)),
    "glEnableClientState" => |c| gl(c, |g| g.enable_array(c.n(0), true)),
    "glFinish" => |_| 0,
    "glFlush" => |_| 0,
    "glFogx" => |_| 0,
    "glFogxv" => |_| 0,
    "glFrontFace" => |c| gl(c, |g| g.front_face(c.n(0))),
    "glFrustumx" => |c| view(c, true),
    "glGenTextures" => gen_textures,
    "glGetError" => |c| u64::from(with(c, |d| d.gl.error())),
    "glGetIntegerv" => integer,
    "glGetString" => string,
    "glHint" => |_| 0,
    "glLightModelx" => |_| 0,
    "glLightModelxv" => |c| { let v = given(c, 0, 1); gl(c, |g| g.light_model(c.n(0), v)) },
    "glLightx" => |c| gl(c, |g| g.light(c.n(0), c.n(1), [c.i(2), 0, 0, 0])),
    "glLightxv" => |c| { let v = given(c, 1, 2); gl(c, |g| g.light(c.n(0), c.n(1), v)) },
    "glLineWidthx" => |_| 0,
    "glLoadIdentity" => |c| gl(c, Gl::load_identity),
    "glLoadMatrixx" => |c| { let m = matrix(c); gl(c, |g| g.load(&m)) },
    "glMaterialx" => |c| gl(c, |g| g.material(c.n(1), [c.i(2), 0, 0, 0])),
    "glMaterialxv" => |c| { let v = given(c, 1, 2); gl(c, |g| g.material(c.n(1), v)) },
    "glMatrixMode" => |c| gl(c, |g| g.matrix_mode(c.n(0))),
    "glMultMatrixx" => |c| { let m = matrix(c); gl(c, |g| g.mult(&m)) },
    "glNormal3x" => |c| gl(c, |g| g.normal([c.i(0), c.i(1), c.i(2)])),
    "glNormalPointer" => |c| gl(c, |g| g.pointer(words::NORMAL_ARRAY, 3, c.n(0), c.n(1), c.n(2))),
    "glOrthox" => |c| view(c, false),
    "glPixelStorei" => align,
    "glPolygonOffsetx" => |_| 0,
    "glPopMatrix" => |c| gl(c, Gl::pop),
    "glPushMatrix" => |c| gl(c, Gl::push),
    "glRotatex" => |c| gl(c, |g| g.rotate(c.i(0), c.i(1), c.i(2), c.i(3))),
    "glScalex" => |c| gl(c, |g| g.scale(c.i(0), c.i(1), c.i(2))),
    "glScissor" => |c| gl(c, |g| g.scissor(four(c))),
    "glShadeModel" => |c| gl(c, |g| g.shade_model(c.n(0))),
    "glStencilFunc" => |_| 0,
    "glStencilOp" => |_| 0,
    "glTexCoordPointer" => |c| pointer(c, words::TEXTURE_COORD_ARRAY),
    "glTexEnvx" => |c| gl(c, |g| g.tex_env(c.n(1), c.n(2))),
    "glTexImage2D" => tex_image,
    "glTexParameterx" => |c| gl(c, |g| g.tex_parameter(c.n(1), c.n(2))),
    "glTranslatex" => |c| gl(c, |g| g.translate(c.i(0), c.i(1), c.i(2))),
    "glVertexPointer" => |c| pointer(c, words::VERTEX_ARRAY),
    "glViewport" => |c| gl(c, |g| g.viewport(four(c))),
    // (these after the others, out of their order: a recording names a call
    // by its place here, and those made before must still play)
    "glTexSubImage2D" => tex_part,
    "glReadPixels" => read_pixels,
    "glCopyTexImage2D" => copy_image,
    "glCopyTexSubImage2D" => copy_part,
    // (neither the chip's packed kind nor a palette can be given in part)
    "glCompressedTexSubImage2D" => |c| gl(c, Gl::refused),
    "glColorMask" => |c| gl(c, |g| g.colour_mask([0, 1, 2].map(|k| c.n(k) & 255 != 0))),
    "glMultiTexCoord4x" => |c| gl(c, |g| g.held_coords(c.n(0), [c.i(1), c.i(2)])),
    "glTexEnvxv" => |c| { let v = c.word(c.n(2)); gl(c, |g| g.tex_env(c.n(1), v)) },
    "glClearStencil" => |_| 0,
    "glLogicOp" => |_| 0,
    "glPointSizex" => |_| 0,
    "glSampleCoveragex" => |_| 0,
    "glStencilMask" => |_| 0,
    "eglGetCurrentSurface" => |c| u64::from(with(c, |_| ONE)),
    "eglQueryContext" => |c| { c.put(c.n(3), &[ONE]); u64::from(c.n(2) == 0x3028) },
    "eglQueryString" => egl_string,
    "eglQuerySurface" => query_surface,
    // (no surface but the screen's, and no function but the library's)
    "eglCreatePbufferSurface" => |_| 0,
    "eglCreatePixmapSurface" => |_| 0,
    "eglCopyBuffers" => |_| 0,
    "eglGetProcAddress" => |_| 0,
});

fn pointer(cx: &Cx<'_>, what: u32) -> u64 {
    gl(cx, |g| g.pointer(what, cx.n(0), cx.n(1), cx.n(2), cx.n(3)))
}

fn align(cx: &Cx<'_>) -> u64 {
    const UNPACK: u32 = 0xCF5;
    if cx.n(0) == UNPACK && matches!(cx.n(1), 1 | 2 | 4 | 8) {
        with(cx, |d| d.align = cx.n(1));
    }
    0
}

#[cfg(test)]
mod tests {
    use super::super::Machine;
    use super::super::find;
    use super::super::pretend::Pretend;
    use super::*;
    use rp_ce_api::Key;

    fn ask(p: &Pretend, name: &str, a: &[u32]) -> u32 {
        p.ask(Dll::Gles, name, a) as u32
    }

    /// Started as a game starts it.
    fn started() -> Pretend {
        let p = Pretend::new();
        let to = p.room(16);
        assert_eq!(ask(&p, "eglGetDisplay", &[0]), 1);
        assert_eq!(ask(&p, "eglInitialize", &[1, to, to + 4]), 1);
        assert_eq!((p.word(to), p.word(to + 4)), (1, 0));
        let want = p.room(8);
        p.write_words(want, &[0x3038]);
        assert_eq!(ask(&p, "eglChooseConfig", &[1, want, to, 1, to + 4]), 1);
        assert_eq!((p.word(to), p.word(to + 4)), (1, 1));
        assert_eq!(ask(&p, "eglGetConfigAttrib", &[1, 1, 0x3025, to]), 1);
        assert_eq!(p.word(to), 16, "the depth's bits");
        assert_eq!(ask(&p, "eglCreateWindowSurface", &[1, 1, 9, 0]), 1);
        assert_eq!(ask(&p, "eglCreateContext", &[1, 1, 0, 0]), 1);
        assert_eq!(ask(&p, "eglMakeCurrent", &[1, 1, 1, 1]), 1);
        assert_eq!(ask(&p, "eglGetError", &[]), SUCCESS);
        p
    }

    #[test]
    fn a_game_s_first_frame_reaches_the_chip() {
        let p = started();
        let one = 1 << 16;
        let to = p.room(8);
        ask(&p, "glGenTextures", &[2, to]);
        assert_eq!((p.word(to), p.word(to + 4)), (1, 2));
        ask(&p, "glBindTexture", &[0xDE1, 2]);
        // rows of 8 texels of 565, each padded to 32 bytes: not so here
        ask(&p, "glPixelStorei", &[0xCF5, 1]);
        let texels = p.put(&[0x1F, 0].repeat(64));
        ask(
            &p,
            "glTexImage2D",
            &[0xDE1, 0, 0x1907, 8, 8, 0, 0x1907, 0x8363, texels],
        );
        assert_eq!(p.texels.borrow().last(), Some(&(128, vec![0x1F; 64])));
        ask(&p, "glEnable", &[0xDE1]);
        ask(&p, "glMatrixMode", &[0x1701]);
        ask(
            &p,
            "glOrthox",
            &[0, 240 * one, 0, 320 * one, -65536_i32 as u32, one],
        );
        let v = p.room(24);
        p.write_words(v, &[0, 0, 240 * one, 0, 0, 320 * one]);
        ask(&p, "glEnableClientState", &[0x8074]);
        ask(&p, "glVertexPointer", &[2, 0x140C, 0, v]);
        ask(&p, "glClear", &[0x4100]);
        ask(&p, "glDrawArrays", &[4, 0, 3]);
        assert_eq!(ask(&p, "eglSwapBuffers", &[1, 1]), 1);
        assert_eq!(ask(&p, "glGetError", &[]), 0);
        let f = p.frames.borrow();
        assert_eq!(f.len(), 1);
        // the clear: a state block and a strip of four; then the triangle
        let tri = &f[0][8 + 1 + 28 + 8..];
        assert_eq!((tri[0], tri.len()), (0x4002_0003, 22));
        assert_eq!(
            (tri[1], tri[2]),
            (0, 640 << 16),
            "its first corner, at the foot"
        );
        drop(f);
        assert_eq!(ask(&p, "eglTerminate", &[1]), 1);
        assert_eq!(ask(&p, "eglGetCurrentContext", &[]), 0);
        assert_eq!(ask(&p, "glClear", &[0x4100]), 0, "asked of nothing");
    }

    /// What is on the screen read back, from the bottom up, and made into a
    /// texture; a part of one given; what EGL is asked.
    #[test]
    fn the_screen_is_read_back_and_parts_are_given() {
        let p = started();
        let (w, h) = p.screen();
        // the glass's top rows red, its last blue
        {
            let mut g = p.glass.borrow_mut();
            g[..960].fill(0xF800);
            g[638 * 480..].fill(0x1F);
        }
        let to = p.room(64);
        let rgba = [0x1908, 0x1401];
        let read = |x, y, w, h, [f, t]: [u32; 2]| {
            ask(&p, "glReadPixels", &[x, y, w, h, f, t, to]);
        };
        read(0, 0, 2, 1, rgba);
        assert_eq!(p.word(to), 0xFFFF_0000, "blue, as R G B A bytes");
        read((w - 1) as u32, (h - 1) as u32, 2, 1, rgba);
        assert_eq!([p.word(to), p.word(to + 4)], [0xFF00_00FF, 0xFF00_0000]);
        read(0, 0, 2, 1, [0x1907, 0x8363]);
        assert_eq!(p.word(to), 0x001F_001F);
        assert_eq!(ask(&p, "glGetError", &[]), 0);
        read(0, 0, 9999, 1, rgba);
        assert_eq!(ask(&p, "glGetError", &[]), words::INVALID_OPERATION);
        ask(&p, "glBindTexture", &[0xDE1, 1]);
        ask(&p, "glCopyTexImage2D", &[0xDE1, 0, 0x1907, 0, 0, 8, 8, 0]);
        let blue = |t: &[u16]| t.iter().filter(|&&t| t == 0x1F).count();
        assert_eq!(blue(&p.texels.borrow().last().unwrap().1), 8);
        let texels = p.put(&[0x1F, 0].repeat(4));
        let part = [0xDE1, 0, 2, 2, 2, 2, 0x1907, 0x8363, texels];
        ask(&p, "glTexSubImage2D", &part);
        assert_eq!(blue(&p.texels.borrow().last().unwrap().1), 4);
        assert_eq!(ask(&p, "glGetError", &[]), 0);
        ask(&p, "eglQuerySurface", &[1, 1, 0x3057, to]);
        assert_eq!(p.word(to), w as u32);
        let at = ask(&p, "eglQueryString", &[1, 0x3054]);
        assert_eq!(Cx::new(&p, 0).text(at), b"1.0");
        assert_eq!(ask(&p, "eglQueryString", &[1, 0x3054]), at);
    }

    #[test]
    fn a_game_is_told_what_there_is() {
        let p = started();
        let to = p.room(64);
        ask(&p, "glGetIntegerv", &[0xD33, to]);
        assert_eq!(p.word(to), 1024);
        let at = ask(&p, "glGetString", &[0x1F02]);
        assert_eq!(Cx::new(&p, 0).text(at), b"OpenGL ES-CL 1.0");
        assert_eq!(ask(&p, "glGetString", &[0x1F02]), at, "made once");
    }

    /// Every call the owner's games make, and every other the library has:
    /// one that isn't here ends the game.
    #[test]
    fn the_games_calls_are_here_by_number() {
        let here = |name: &str| {
            let n = rp_ce_api::number_of(Dll::Gles, name).unwrap();
            find(Dll::Gles, Key::Number(n)).is_some()
        };
        let backlog = include_str!("../../../../../docs/research/api-backlog-games.md");
        let part = backlog.split("## `libgles_cl.dll`").nth(1).unwrap();
        let part = part.split("\n## ").next().unwrap();
        let names: Vec<_> = part
            .split('`')
            .filter(|s| s.starts_with("gl") || s.starts_with("egl"))
            .collect();
        assert_eq!(names.len(), 76);
        let not: Vec<_> = names.into_iter().filter(|n| !here(n)).collect();
        assert_eq!(not, Vec::<&str>::new());
        let all = Dll::Gles.functions().len();
        assert_eq!(FUNS.len(), all, "every one of the library's");
        // (looked up as a game runs, a library with nothing in it isn't there)
        let has = super::super::has;
        assert!(has(Dll::Gles) && has(Dll::Gx) && has(Dll::Mmtimer) && has(Dll::Commctrl));
    }

    #[test]
    fn how_fast_frames_come_is_told_with_the_slowest() {
        let mut p = Pace {
            last: 1000,
            ..Pace::default()
        };
        for at in [1033, 1066, 1166, 1200] {
            p.frame(at);
        }
        assert_eq!((p.ms, p.worst, p.late), (200, 100, 1));
    }
}
