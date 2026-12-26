//! RetroPane's own MBX 3D renderer (ADR-0026): built for RetroPane's
//! work, not a copy of Dell's driver (whose code stays a source of hardware
//! facts only).
//!
//! What it does differently from Dell's (docs/research/driver-inefficiencies.md):
//!
//! - **A retained scene** (D1, option A): up to [`MAX_SLOTS`] quads, each
//!   written into the 3D parameter memory once, when it changes; a frame
//!   that changes nothing writes nothing.
//! - **Only changed tiles are rendered** (D2, measured ~5.2 us a tile,
//!   `rp-mbx3d` version 19): a change marks the tiles it touched (before
//!   and after); the region array lists just those. A button of ~8 tiles
//!   renders in ~60 us where Dell's renders the whole screen (12.5 ms).
//! - **Lists shared by tiles**: each tile's object list holds only the
//!   quads that touch it, and tiles with the same quads share one list
//!   (kept from frame to frame), so a full screen of large quads needs a
//!   handful of lists, not 2400.
//! - **State written once** (D4): a [`Shadow`] of the 3D registers; a frame
//!   after the first costs the start write, one status read and its clear.
//! - **Straight into the screen picture** (D5, version 20: any pixel
//!   offset, stride kept): a [`Target`] is a rectangle of an ADR-0023
//!   picture, no copy.
//! - **The CPU doesn't spin** (D3): GPIO85 never edged for render done
//!   (version 20), so [`Renderer::render`] returns the predicted finish
//!   (~16 us + 5.2 us a tile) and [`Renderer::poll`] reads the status once
//!   then; the caller sleeps until it.
//! - **A hung render is recovered** (version 22's lesson): past a deadline
//!   the core is reset and the memory manager set up again, and the next
//!   frame redraws everything.
//! - **The 3D clock is on only while there's work** (D8, `clock::Gate`).
//! - **A quad as one object** ([`Objects::Quads`], R78 item 3, proven on
//!   the X51v by GC2CU): a four-corner object in place of two triangles, a
//!   third fewer words, one list word a tile instead of two, and divide
//!   1's texture fault gone on the game frames.
//! - **A cheap set-up a tile** (R88): no division in the tile walk, each
//!   tile's list from a hashed cache with its count and cost, and a whole
//!   frame again keeps the region entries whose quads didn't change
//!   (`rp-bench`'s `r3d_*`: 884 -> 353 instructions a tile).
//!
//! Every word reaching the chip costs ~120 ns over the bus (the real
//! bottleneck), so the renderer counts them ([`FrameStats`]).
//!
//! No floating-point arithmetic: positions are in 1/16 pixel, depths and
//! texture coordinates fixed point, and the floats the core reads are built
//! from them with integer operations ([`fixed`]).
//!
//! Hardware access goes through a [`RegisterBus`] (the 2700G register
//! window) and [`LocalMem`] (its memory) passed to each call, so the
//! graphics service (one GPU owner, D6) keeps both, and the same code runs
//! on the device and, with the `model` feature, against a model of the 3D
//! core.
//!
//! **A rendered tile is written whole**: the core fills it from its own
//! tile buffer (uncovered pixels white, measured), it doesn't load what the
//! picture held. So the scene must cover every tile it renders: the
//! [`Renderer::set_background`] colour (on by default) is drawn first in
//! every tile. It also writes depth (z 0): a tile's depth starts undefined
//! (run 1), so without a background, depth tests need a quad writing depth
//! under them first.

#![cfg_attr(not(any(test, feature = "model")), no_std)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

pub mod binner;
pub mod fixed;
#[cfg(any(test, feature = "model"))]
pub mod model;
pub mod scan;
mod shadow;
mod tiles;

pub use rp_drv_mbx3d::{depth, factor};
pub use rp_vram_map::LocalMem;
pub use shadow::Shadow;
pub use tiles::{MAX_TILES, TileRect, Tiles};

use rp_drv_blit2d::{MBX, reg, reset_core};
use rp_drv_mbx_display::clock::Gate;
use rp_drv_mbx3d::{self as m3, tex};
use rp_hal_api::RegisterBus;
use rp_vram_map::{Pool, Region};

/// Sub-pixel units a pixel: positions are in 1/16 pixel.
pub const SUB: i32 = 16;
/// Texture coordinate 1.0 (16.16 fixed point).
pub const UV_ONE: i32 = 1 << 16;
/// Quads a scene holds.
pub const MAX_SLOTS: usize = 64;
/// The 3D clock goes off this long after the last render (D8).
pub const CLOCK_IDLE_US: u32 = 100_000;
/// Tile kinds a selection tells apart ([`Renderer::set_select`]).
pub const KINDS: usize = 4;

/// Texel formats (TEX0 bits 15-13, version 18).
pub mod format {
    pub use rp_drv_mbx3d::tex::{ARGB1555, ARGB4444, ARGB8888, PVRTC2, PVRTC4, RGB332, RGB565};
}
/// What a texture coordinate past the texture does (TEX0 bits 31-28,
/// version 22).
pub mod address {
    pub use rp_drv_mbx3d::tex::{CLAMP, MIRROR, WRAP};
}

/// TEX0 bit 0: the texels in row order (`rp-gpubench` GC2CH, 2026-10-28:
/// 1,751 of 1,786 tries plain rows), the stride set by TEX1 bit 29 to the
/// declared width (GC2CI). [`Texture::rows`].
pub const TEX0_ROWS: u32 = 1;

/// TEX2 (the combine word) for textures without alpha: Dell's (version 21:
/// the 8 x 8 checker drew exactly).
// inherited: iv-A8, Dell's libGLES_CL combine word
pub const TEX2_OPAQUE: u32 = 0xD688_6610;
/// TEX2 for an opaque texture whose texels a corner colour multiplies:
/// Dell's GLES driver's MODULATE for kind 1 (its table, 2700g.md "The
/// combine word"; DoomGLES's captured word, its lit walls drawn on the
/// X51v). [`TEX2_OPAQUE`] is the table's DECAL / REPLACE neighbour: the
/// texel's colour, the corner's alpha (CR1, 2026-12-04).
// inherited: Dell's libGLES_CL MODULATE (kind 1), device-proven by DoomGLES
pub const TEX2_MODULATE_OPAQUE: u32 = 0x8608_6610;
/// TEX2 for textures with alpha: the GLES driver's RGBA modulate (version
/// 23: an ARGB4444 texture at alpha 8/15 blended exactly).
// inherited: iv-A8, Dell's libGLES_CL RGBA modulate
pub const TEX2_ALPHA: u32 = 0x8608_4610;

/// What the renderer redoes when the 3D clock comes back on (ADR-0026 D8).
/// Device test T9 (`rp-mbx3d-api` run 4, S9): the core keeps its registers
/// and the memory manager's set-up across `MBXCLK` 2 -> 1 -> 2 (1 ms and
/// 300 ms off), so nothing is redone by default: a clock-on frame's render
/// call took ~1.0 ms instead of ~5.6 ms with the set-up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClockPolicy {
    /// A core reset and the memory manager's set-up (~4.6 ms).
    SetUpAgain,
    /// Every state register written again on the next frame.
    RewriteRegisters,
    /// Nothing: the core keeps its state (T9, measured).
    #[default]
    KeepAll,
}

/// `0x130` bit 15: the MBX core's interrupts on (Dell's `0x87F5`; version
/// 24: without it render done never reached GPIO85).
pub const IRQ_MASTER: u32 = 1 << 15;
/// The 2700G's system interrupt enable (write-only: never read).
pub const MINTENABLE: usize = 0x018;
/// `MINTENABLE` as Dell writes it: bit 15 the master, bit 2 routes the MBX
/// core (version 24: 0x8004 and 0x800F edged GPIO85, 0x8001/2/8 and 0x000F
/// didn't), bits 0, 1, 3 the display's.
// inherited: iv-A7, Dell's ddi_2700g (bits 0, 1, 3 never needed by us)
pub const MINTENABLE_DELL: u32 = 0x800F;

/// Time and waiting, in microseconds (any wrapping clock).
pub trait Clock {
    /// Now.
    fn now_us(&mut self) -> u32;
    /// Waits `us`.
    fn delay_us(&mut self, us: u32);
}

/// A position in 1/16 pixel ([`SUB`]), from the target's top left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    /// Across.
    pub x: i32,
    /// Down.
    pub y: i32,
}

impl Point {
    /// Pixel `(x, y)`.
    #[must_use]
    pub const fn px(x: i32, y: i32) -> Self {
        Self {
            x: x * SUB,
            y: y * SUB,
        }
    }
}

/// A texture uploaded into 2700G memory: square, twiddled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texture {
    /// Where (128-byte aligned).
    pub at: u32,
    /// Side `8 << code` texels.
    pub code: u8,
    /// One of [`format`].
    pub format: u8,
    /// Across: one of [`address`].
    pub u_mode: u8,
    /// Down: one of [`address`].
    pub v_mode: u8,
    /// Bilinear filtering (TEX1 bit 31, `rp-mbx3d` version 24), or point
    /// sampling.
    pub linear: bool,
    /// Mip levels, the base included (1: none). Each level follows the
    /// larger one, the base first (version 25).
    pub levels: u8,
    /// A 32-bit texture's alpha blended (TEX2's alpha word, as ARGB4444's),
    /// or drawn opaque (`upload32`'s default). **Untested on the X51v**
    /// (R419: version 24 drew alpha 0x80 as 0xFF under Dell's opaque
    /// word); only the rows ring sets it ([`ring`]).
    pub alpha32: bool,
    /// Texels in row order at a stride of the texture's width, not
    /// twiddled (TEX0 bit 0 with TEX1 bit 29: `rp-gpubench` GC2CH and
    /// GC2CI on the X51v, 2026-10-28, point sampled, 32 to 1,024 across):
    /// a picture the 2D engine or the 3D core drew at that stride is a
    /// texture as it stands, with no copy (R31; R491's carousel pages). No
    /// mip levels (bit 29 is the levels' field too); bilinear on rows is
    /// unproven on the device (R491's probe CR1).
    pub rows: bool,
    /// The texture's height over its width as a power of two: `side() <<
    /// taller` rows (0: square). Rectangles drew right twiddled (G4a) and
    /// in rows (GC2CI's 256 x 512).
    pub taller: u8,
}

impl Texture {
    /// Texels a side.
    #[must_use]
    pub const fn side(&self) -> u32 {
        8 << self.code
    }

    /// A picture already in 2700G memory at `at` (128-byte aligned), its
    /// rows `8 << code` texels apart, `8 << (code + taller)` rows, in
    /// `format`, read as a texture in place ([`Texture::rows`]): no
    /// upload, no copy (R491: a carousel page's own picture). Clamped,
    /// point sampled, opaque.
    #[must_use]
    pub const fn rows_at(at: u32, code: u8, taller: u8, format: u32) -> Self {
        Self {
            at,
            rows: true,
            taller,
            ..texture(code, format)
        }
    }

    /// Rows (texels down): [`Texture::side`] times `2^taller`.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.side() << self.taller
    }

    /// Bytes it takes, its mip levels included.
    #[must_use]
    pub const fn bytes(&self) -> u32 {
        let mut total = 0;
        let mut k = 0;
        let levels = if self.levels == 0 {
            1
        } else {
            self.levels as u32
        };
        while k < levels {
            let side = self.side() >> k;
            let texels = side * (self.height() >> k);
            total += match self.format as u32 {
                tex::ARGB8888 => texels * 4,
                tex::PVRTC4 => texels / 2,
                tex::PVRTC2 => texels / 4,
                _ => texels * 2,
            };
            k += 1;
        }
        // Whole words: a 1 x 1 level is half a word.
        (total + 3) & !3
    }

    /// The same texture filtered bilinearly (`true`) or point sampled.
    #[must_use]
    pub const fn with_linear(self, linear: bool) -> Self {
        Self { linear, ..self }
    }

    /// The same texture with other address modes.
    #[must_use]
    pub const fn with_modes(self, u: u32, v: u32) -> Self {
        Self {
            u_mode: (u & 3) as u8,
            v_mode: (v & 3) as u8,
            ..self
        }
    }

    /// Whether its texels carry alpha.
    #[must_use]
    pub const fn has_alpha(&self) -> bool {
        match self.format as u32 {
            tex::ARGB1555 | tex::ARGB4444 => true,
            tex::ARGB8888 => self.alpha32,
            _ => false,
        }
    }

    /// TEX0, TEX1 and TEX2. A mipmapped texture: TEX0 bits 12-9 its
    /// highest level index (version 25: 0 drew only the base, 3-11 the
    /// right level), TEX1 the nearest level (bit 29; bit 30 hung the core,
    /// bilinear with levels untested: point within the level).
    #[must_use]
    pub fn words(&self) -> [u32; 3] {
        let mut tex0 = tex::with_address(
            tex::tex0_rect(
                self.code as u32,
                (self.code + self.taller) as u32,
                self.format as u32,
            ),
            self.u_mode as u32,
            self.v_mode as u32,
        );
        let filter = if self.rows {
            // Row order, the stride its width (GC2CI); bilinear with it
            // is CR1's question.
            tex0 |= TEX0_ROWS;
            tex::TEX1_MIP_NEAREST | if self.linear { tex::TEX1_LINEAR } else { 0 }
        } else if self.levels > 1 {
            tex0 |= (u32::from(self.levels) - 1) << 9;
            tex::TEX1_MIP_NEAREST
        } else if self.linear {
            tex::TEX1_LINEAR
        } else {
            0
        };
        let tex1 = tex::tex1(self.at, tex::TEX1_LOD, filter);
        let tex2 = if self.has_alpha() {
            TEX2_ALPHA
        } else {
            TEX2_OPAQUE
        };
        [tex0, tex1, tex2]
    }
}

/// How a quad is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    /// One colour, `0xAARRGGBB`.
    Flat(u32),
    /// A colour per corner (top left, top right, bottom right, bottom
    /// left), blended between them (TSP bit 22).
    Gouraud([u32; 4]),
    /// A texture, its coordinates per corner (16.16, [`UV_ONE`] = the far
    /// edge), times `tint` (white: the texture as it is).
    Texture {
        /// The texture.
        tex: Texture,
        /// Coordinates per corner.
        uv: [(i32, i32); 4],
        /// Colour the texels are multiplied by: alpha always, the colour
        /// only for textures with alpha. An opaque texture's combine word
        /// ([`TEX2_OPAQUE`]) replaces the colour with the texel's (`rp-gpubench`
        /// CR1 on the X51v, 2026-12-04: dark tints left opaque pages at full
        /// brightness); [`Paint::Projected`] modulates it.
        tint: u32,
    },
    /// A texture on a quad seen in perspective (R491, the carousel's
    /// pages): as [`Paint::Texture`], with each corner's `1/w` so the core
    /// interpolates the coordinates perspective-correct (the game path's
    /// corners carry the same word, and Half-Life's walls draw right on
    /// the X51v: `ports/xash/ref_rp/r_emit.c`), and a colour per corner
    /// blended between them (TSP bit 22) for depth dimming and the floor
    /// reflection's fade: the colour modulates the texels for opaque
    /// textures too ([`TEX2_MODULATE_OPAQUE`]). `rhw` all equal draws the
    /// coordinates as [`Paint::Texture`] does.
    Projected {
        /// The texture.
        tex: Texture,
        /// Coordinates per corner (top left, top right, bottom right,
        /// bottom left).
        uv: [(i32, i32); 4],
        /// Colour per corner the texels are multiplied by.
        tints: [u32; 4],
        /// Each corner's `1/w` (`f32` bits; [`projected_rhw`] makes them).
        rhw: [u32; 4],
    },
}

/// The `rhw` words of [`Paint::Projected`] for corners at view depths `w`
/// (any unit, larger farther), scaled so the nearest is 1.0: the core
/// needs only their ratios, and a nearest of 1.0 keeps them in the range
/// the device has drawn (`rhw` 1.0 on every UI quad).
#[must_use]
pub fn projected_rhw(w: [f32; 4]) -> [u32; 4] {
    let near = w.iter().copied().fold(f32::INFINITY, f32::min);
    w.map(|d| if d > 0.0 { (near / d).to_bits() } else { 0 })
}

/// A textured paint's parts: texture, coordinates, a colour and a `1/w`
/// per corner, and whether the colours differ (Gouraud).
type Textured = (Texture, [(i32, i32); 4], [u32; 4], [f32; 4], bool);

/// [`Textured`] from a paint, if it is textured.
fn textured(p: &Paint) -> Option<Textured> {
    match *p {
        Paint::Texture { tex, uv, tint } => Some((tex, uv, [tint; 4], [1.0; 4], false)),
        Paint::Projected {
            tex,
            uv,
            tints,
            rhw,
        } => {
            let gouraud = tints.iter().any(|&c| c != tints[0]);
            Some((tex, uv, tints, rhw.map(f32::from_bits), gouraud))
        }
        Paint::Flat(_) | Paint::Gouraud(_) => None,
    }
}

impl Paint {
    /// The whole of `tex`, once, untinted.
    #[must_use]
    pub const fn texture(tex: Texture) -> Self {
        Self::Texture {
            tex,
            uv: [(0, 0), (UV_ONE, 0), (UV_ONE, UV_ONE), (0, UV_ONE)],
            tint: 0xFFFF_FFFF,
        }
    }
}

/// A depth test: the quad's z against the depth stored at each pixel, by
/// `mode` ([`depth`], GL order: "less" passes a smaller z, "greater" a
/// larger). All eight modes behave on the device (`rp-glesfeat` D,
/// 2026-10-18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Depth {
    /// One of [`depth`].
    pub mode: u32,
    /// Whether passing pixels store their depth.
    pub write: bool,
    /// The quad's depth, `z / 65536` (each tile starts at 0).
    pub z: u16,
}

/// An alpha test: the quad's pixels are drawn only where their alpha
/// (after the texture) compares true against `reference` by `func` (GL
/// order, as [`depth`]). Cut-out shapes: leaves, fences, icons
/// (`rp_drv_mbx3d::alpha_test`, confirmed on the device 2026-10-18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlphaTest {
    /// One of [`depth`]'s modes.
    pub func: u32,
    /// 0-255.
    pub reference: u8,
}

/// One quad of the scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draw {
    /// Top left, top right, bottom right, bottom left.
    pub corners: [Point; 4],
    /// Its colour or texture.
    pub paint: Paint,
    /// Blend factors (source, destination: [`factor`]), or opaque.
    pub blend: Option<(u32, u32)>,
    /// A depth test, or none (drawn over whatever is there).
    pub depth: Option<Depth>,
    /// An alpha test, or none (every pixel drawn).
    pub alpha: Option<AlphaTest>,
}

impl Draw {
    /// A `w` x `h` pixel rectangle at `(x, y)`.
    #[must_use]
    pub const fn rect(x: i32, y: i32, w: i32, h: i32, paint: Paint) -> Self {
        Self {
            corners: [
                Point::px(x, y),
                Point::px(x + w, y),
                Point::px(x + w, y + h),
                Point::px(x, y + h),
            ],
            paint,
            blend: None,
            depth: None,
            alpha: None,
        }
    }

    /// Blended over what's below by its alpha (source alpha, inverse).
    #[must_use]
    pub const fn over(self) -> Self {
        Self {
            blend: Some((factor::SRC_ALPHA, factor::INV_SRC_ALPHA)),
            ..self
        }
    }

    /// With a depth test.
    #[must_use]
    pub const fn with_depth(self, d: Depth) -> Self {
        Self {
            depth: Some(d),
            ..self
        }
    }

    /// With an alpha test.
    #[must_use]
    pub const fn with_alpha_test(self, a: AlphaTest) -> Self {
        Self {
            alpha: Some(a),
            ..self
        }
    }
}

/// A picture in 2700G memory (32 bpp).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its first pixel.
    pub at: u32,
    /// Bytes a line.
    pub stride: u32,
    /// Width in pixels.
    pub w: u16,
    /// Height in pixels.
    pub h: u16,
    /// Its pixels.
    pub format: PixelFormat,
}

/// The pixels a target holds (`0x650`, `rp-mbx3d` version 26: tiles stay
/// 8 x 16 in every format, `0x660` the stride in bytes / 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// 32-bit `0xAARRGGBB` (`0x650` 6: Dell's).
    Argb8888,
    /// 16-bit RGB565 (`0x650` 1: the panel's own depth, half the bytes to
    /// write and keep).
    Rgb565,
    /// 16-bit ARGB1555 (`0x650` 3; opaque pixels with the alpha bit set).
    Argb1555,
    /// 16-bit RGB565 with the core's 4 x 4 ordered dither (`0x650` 9:
    /// `rp-gpubench` run P2, X51v 2026-10-21): ADR-0023's screens.
    Rgb565Dithered,
}

impl PixelFormat {
    /// `0x650`.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::Argb8888 => 6,
            Self::Rgb565 => 1,
            Self::Argb1555 => 3,
            Self::Rgb565Dithered => 9,
        }
    }

    /// Bytes a pixel.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Argb8888 => 4,
            _ => 2,
        }
    }
}

impl Picture {
    /// ADR-0023's screen picture `n` (0 or 1), from the memory map:
    /// RGB565, rendered with the core's dither (the owner's 2026-10-21
    /// vote: 32-bit renders are exact only under a 16-bit screen).
    #[must_use]
    pub const fn screen(n: usize) -> Self {
        Self {
            at: rp_vram_map::SCREENS[n & 1].at,
            stride: 480 * 2,
            w: 480,
            h: 640,
            format: PixelFormat::Rgb565Dithered,
        }
    }

    /// The test images' 32-bit picture `n` (0 or 1), at the frozen map's
    /// screens (`rp_vram_map::bench32`): what their device runs measured.
    #[must_use]
    pub const fn bench32(n: usize) -> Self {
        Self {
            at: rp_vram_map::bench32::SCREENS[n & 1].at,
            stride: 480 * 4,
            w: 480,
            h: 640,
            format: PixelFormat::Argb8888,
        }
    }

    /// A `w` x `h` picture of `format` at `at`, its lines packed.
    #[must_use]
    pub const fn packed(at: u32, w: u16, h: u16, format: PixelFormat) -> Self {
        Self {
            at,
            stride: w as u32 * format.bytes(),
            w,
            h,
            format,
        }
    }
}

/// Where a frame goes: the rectangle of `picture` at `(x, y)` the
/// renderer's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// The picture.
    pub picture: Picture,
    /// Left edge in it.
    pub x: u16,
    /// Top edge in it.
    pub y: u16,
}

impl Target {
    /// The rectangle's first pixel (`0x65C`).
    #[must_use]
    pub const fn addr(&self) -> u32 {
        self.picture.at
            + self.y as u32 * self.picture.stride
            + self.x as u32 * self.picture.format.bytes()
    }
}

/// Why a call was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A render is in flight: [`Renderer::poll`] it to the end first.
    Busy,
    /// No such slot.
    BadSlot,
    /// The target doesn't fit its picture, or isn't the renderer's size.
    BadTarget,
    /// The 2700G memory pool is full.
    NoMemory,
    /// The 3D core never said its memory manager was ready.
    NoCore,
    /// The frame's object lists don't fit the parameter memory.
    TooComplex,
    /// A depth or alpha-test mode that isn't one of [`depth`]'s eight.
    Unsupported,
}

/// What [`Renderer::poll`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    /// Nothing in flight.
    Idle,
    /// Not done: ask again at this time.
    Wait(u32),
    /// Done.
    Done(FrameStats),
    /// It hung past its deadline: the core was reset and set up again
    /// (whole MBX: the 2D engine's stream restarts, `Engine::after_core_reset`),
    /// and the next frame redraws everything.
    Recovered,
}

/// What a frame cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Tiles rendered.
    pub tiles: u32,
    /// Quads listed in them, summed over the tiles.
    pub quads: u32,
    /// Object lists written for it (the others reused).
    pub lists: u32,
    /// Words stored into 2700G memory since the previous frame (quads,
    /// lists, the region array).
    pub mem_words: u32,
    /// Register writes for it.
    pub reg_writes: u32,
    /// The predicted render time.
    pub predicted_us: u32,
    /// When the poll saw it done (an upper bound).
    pub done_us: u32,
    /// When the poll last saw it still running (a lower bound, quality
    /// audit C92); 0 when its first look saw it done (no lower bound).
    pub running_us: u32,
}

/// The predicted render time of `tiles` tiles whose quads (beyond the
/// background) cost `quarters` quarter-microseconds in all (see
/// [`quad_cost`]). Fitted to `rp-mbx3d-api` run 2's exact times: ~10 us
/// plus 5.25 us a tile (1 tile 15 us, 2400 tiles 12,521 us; 16 tiles
/// 92-95 us).
#[must_use]
pub const fn predict_us(tiles: u32, quarters: u32) -> u32 {
    10 + tiles * 21 / 4 + quarters / 4
}

/// What one quad adds to a tile's render time, in quarter-microseconds
/// (quality audit C20, refitted 2026-10-24): `texels16` is a textured
/// quad's texels a pixel x 16 ([`texels16`]), `None` for flat or Gouraud.
/// Measured on the X51v at Windows Mobile's clock into a 16-bit target
/// (`rp-gpubench` run LIM, 2026-10-24): an opaque flat quad almost nothing
/// (63 covering 2,016 tiles +37 us; `rp-mbx3d-api` run 2's small flat
/// quads ~0.3-0.45 us: 0.25 the compromise); a textured one by how many
/// texels a pixel it reads (a whole texture over the screen: 1.3, 2.1,
/// 3.3, 5.3, 7.4 us more a tile at 0.13, 0.27, 0.53, 1.06, 2.13 texels a
/// pixel; 63 textured 64 x 64 quads at 1:1 5.6 us a tile; run 2's 8x
/// magnified 0.75); a translucent flat layer 5.18 us (8 to 32 layers);
/// translucent and textured about 3.3 us more than textured (G2-G3: 8-9
/// us at 1:1).
#[must_use]
pub const fn quad_cost(texels16: Option<u32>, blended: bool) -> u32 {
    let textured = match texels16 {
        None => 0,
        Some(r) if r < 3 => 5,
        Some(r) if r < 6 => 8,
        Some(r) if r < 12 => 13,
        Some(r) if r < 24 => 21,
        Some(r) if r < 48 => 30,
        Some(_) => 38,
    };
    match (blended, texels16.is_some()) {
        (false, false) => 1,
        (false, true) => textured,
        (true, false) => 21,
        (true, true) => textured + 13,
    }
}

/// A draw's texels a pixel x 16 along its more-sampled axis, for
/// [`quad_cost`]: `None` unless it is textured with a size.
#[must_use]
pub fn texels16(d: &Draw) -> Option<u32> {
    let (tex, uv, ..) = textured(&d.paint)?;
    let span = |f: &dyn Fn(usize) -> i64| {
        let (lo, hi) = (0..4).fold((i64::MAX, i64::MIN), |(lo, hi), k| {
            (lo.min(f(k)), hi.max(f(k)))
        });
        hi - lo
    };
    let side = i64::from(tex.side());
    // Texels over UV_ONE, pixels over SUB, the ratio times 16.
    let r = |axis: usize| {
        let texels = span(&|k| i64::from(if axis == 0 { uv[k].0 } else { uv[k].1 })) * side;
        let pixels = span(&|k| {
            i64::from(if axis == 0 {
                d.corners[k].x
            } else {
                d.corners[k].y
            })
        });
        (pixels > 0).then(|| texels * 16 * i64::from(SUB) / (i64::from(UV_ONE) * pixels))
    };
    let (a, b) = (r(0)?, r(1)?);
    u32::try_from(a.max(b)).ok()
}

/// How a quad goes to the core (R78 item 3).
///
/// Dell's GLES driver sends a quad as a strip of four and its tile
/// accelerator writes one four-corner object (`rp-glesfeat` test G); its
/// display driver writes its rectangles as four-corner objects directly
/// (`ddi_2700g.dll` `0x02117d9c`); the textbook (and our first renderer)
/// splits every quad into two triangles. Ours: one four-corner object
/// written straight into the parameter memory (no tile accelerator), a
/// third fewer words a quad (22 for 34 flat, 33 for 52 textured) and half
/// the list words in every tile it touches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Objects {
    /// Two one-triangle objects a quad (the form every device run up to
    /// 2026-10-28 drew).
    Triangles,
    /// One four-corner object a quad (the default): on the X51v every
    /// kind of GC2 drew the same as two triangles, a warped textured quad
    /// too (GC2CU, GC2CV, 2026-10-28; a few pixels of exact texel ties
    /// round the other way), and the game frames were right at 74.75 / 1
    /// and 143.00 / 1 where two triangles hit divide 1's texture fault.
    #[default]
    Quads,
}

/// Where things sit in the parameter memory, in bytes from its start (the
/// start table's `0x60C`; strip pointers count words from it).
const BG_AT: u32 = 64;
const SLOTS_AT: u32 = 256;
/// A slot: two textured one-triangle objects (2 x 26 words) fit.
const SLOT_BYTES: u32 = 256;
/// The underlay's object ([`Renderer::set_underlay`]), a slot's size.
const UNDER_AT: u32 = SLOTS_AT + MAX_SLOTS as u32 * SLOT_BYTES;
/// The overlay's object ([`Renderer::set_overlay`]), a slot's size.
const OVER_AT: u32 = UNDER_AT + SLOT_BYTES;
const ARENA_AT: u32 = OVER_AT + SLOT_BYTES;
/// Object lists kept for reuse: more than a frame's distinct sets of quads
/// (GC2CP's game frames: 123-142 at 480 x 640 and 480 x 320, counted from
/// their meshes; the depth frame's 14 past 128 were written again on each
/// of their tiles, 336 lists and 7,218 words a frame on the X51v). Past it,
/// a list is evicted in turn (its words stay where they are).
const LISTS: usize = 192;
/// The longest list: the background, the underlay, two triangles a slot,
/// the overlay, the end.
const LIST_MAX: usize = 6 + 2 * MAX_SLOTS;
/// Words of a slot's two objects, at most.
const SLOT_WORDS: usize = 2 * tex::WORDS;
const _: () = assert!(SLOT_WORDS * 4 <= SLOT_BYTES as usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Empty,
    Flat,
    Textured,
    /// One four-corner object ([`Objects::Quads`]).
    FlatQuad,
    /// See [`Self::FlatQuad`].
    TexturedQuad,
}

impl Kind {
    /// The strip pointer flags, the words of one object and the objects a
    /// quad takes.
    const fn strip(self) -> (u32, u32, u32) {
        match self {
            Self::Textured => (tex::STRIP_GAME, tex::WORDS as u32, 2),
            Self::FlatQuad => (m3::STRIP_QUAD, m3::QUAD_WORDS as u32, 1),
            Self::TexturedQuad => (tex::STRIP_QUAD, tex::QUAD_WORDS as u32, 1),
            _ => (m3::STRIP_ONE_TRIANGLE, m3::TRIANGLE_WORDS as u32, 2),
        }
    }

    /// Whether its objects carry the texture words (the header `ISP,
    /// TEX0-2, TSP`).
    const fn textured(self) -> bool {
        matches!(self, Self::Textured | Self::TexturedQuad)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    kind: Kind,
    tiles: TileRect,
    hash: u64,
    /// [`quad_cost`].
    cost: u8,
}

#[derive(Clone, Copy, Debug, Default)]
struct List {
    mask: u64,
    at: u32,
    /// Its quads' [`quad_cost`]s summed (kept as slots change), and how
    /// many: each tile listing it adds these, no loop over its slots.
    cost: u16,
    quads: u8,
    /// The next list in its bucket ([`NO_LIST`] ends it).
    next: u8,
}

/// No list (a bucket's or a chain's end).
const NO_LIST: u8 = u8::MAX;
/// Buckets of the list cache: a tile's list found in a step or two, not a
/// scan of up to [`LISTS`] masks (R88).
const BUCKETS: usize = 64;
const _: () = assert!(LISTS < NO_LIST as usize && MAX_SLOTS <= 64 && MAX_SLOTS * 255 <= 0xFFFF);

/// A mask's bucket: its two halves folded and hashed (Fibonacci).
const fn bucket(mask: u64) -> usize {
    let x = (mask as u32) ^ (mask >> 32) as u32;
    (x.wrapping_mul(0x9E37_79B1) >> 26) as usize
}

/// The learned pace's range, x 256: a render a sixteenth to four times
/// [`predict_us`]'s time (the hang deadline stays on the prediction).
const PACE_MIN: u32 = 16;
/// The pace a renderer starts with: the X51v's own (a list's first render of
/// a drag waited 33.2 ms for [`predict_us`]'s time at Windows Mobile's clock
/// where it took 14.3, today-0103). Too early a first look costs a few
/// status reads, too late a whole frame.
const PACE_START: u32 = 96;
const PACE_MAX: u32 = 1024;
/// The shortest step between status reads, us.
const PACE_STEP_MIN: u32 = 8;

/// A render [`Renderer::prepare`] wrote and hasn't started.
#[derive(Clone, Copy, Debug)]
struct Staged {
    pic: Picture,
    addr: u32,
    same: bool,
    tiles: u32,
    quads: u32,
    cost: u32,
    lists: u32,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    start: u32,
    wait: u32,
    /// The time between status reads after the first.
    step: u32,
    deadline: u32,
    stats: FrameStats,
    /// When a glance saw it done ([`Renderer::glance`]), us after its start.
    seen: Option<u32>,
}

/// FNV-1a, 64 bits: whether a slot's words changed.
fn hash(words: &[u32], tiles: TileRect) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    let t = u32::from_le_bytes([tiles.x0, tiles.y0, tiles.x1, tiles.y1]);
    for w in words.iter().chain(core::iter::once(&t)) {
        // (a word a step, not a byte: every layer of a moving list is
        // hashed every frame, and the multiply is three of the X51v's)
        h = (h ^ u64::from(*w)).wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// The tiles of a `cols` x `rows` grid a quad's bounding box touches, its
/// corners floored and ceiled to whole pixels.
fn draw_tiles(d: &Draw, cols: u32, rows: u32) -> TileRect {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for p in d.corners {
        (x0, y0) = (x0.min(p.x), y0.min(p.y));
        (x1, y1) = (x1.max(p.x), y1.max(p.y));
    }
    // Floor and ceiling to whole pixels (1/16 units).
    TileRect::of_pixels(
        x0 >> 4,
        y0 >> 4,
        (x1 + SUB - 1) >> 4,
        (y1 + SUB - 1) >> 4,
        cols,
        rows,
    )
}

/// A textured paint's TEX0-2: a [`Paint::Projected`] colour that isn't
/// white modulates an opaque texture ([`TEX2_MODULATE_OPAQUE`]).
fn paint_words(p: &Paint, t: &Texture, tints: &[u32; 4]) -> [u32; 3] {
    let mut w = t.words();
    if matches!(p, Paint::Projected { .. })
        && !t.has_alpha()
        && tints.iter().any(|&c| c | 0xFF00_0000 != 0xFFFF_FFFF)
    {
        w[2] = TEX2_MODULATE_OPAQUE;
    }
    w
}

/// A textured quad's TSP word: Dell's textured word, with bit 22 when its
/// corners' colours differ ([`Paint::Projected`]: the game path's lit
/// corners use the same bit).
const fn textured_tsp(gouraud: bool) -> u32 {
    if gouraud {
        m3::ta::TSP_DELL_TEXTURED | m3::TSP_GOURAUD
    } else {
        m3::ta::TSP_DELL_TEXTURED
    }
}

/// A quad's objects (two triangles, or one four-corner object): the words
/// and their kind.
fn encode(d: &Draw, objects: Objects, flip: bool, rot: usize) -> ([u32; SLOT_WORDS], usize, Kind) {
    // The second word is the alpha test only; the depth mode goes in the
    // TSP (writing it here too made "less" test "alpha < 0": ADR-0026).
    let isp = match d.alpha {
        Some(a) => m3::alpha_test(a.func, u32::from(a.reference)),
        None => m3::ISP_ALWAYS,
    };
    let z = d.depth.map_or(0, |dp| fixed::f32_bits(i32::from(dp.z), 16));
    let state = |tsp: u32| {
        let tsp = match d.depth {
            Some(dp) => m3::depth_test(tsp, dp.mode, dp.write),
            None => tsp,
        };
        match d.blend {
            Some((s, t)) => m3::blend(tsp, s, t),
            None => tsp,
        }
    };
    let pos = |k: usize| {
        (
            f32::from_bits(fixed::f32_bits(d.corners[k].x, 4)),
            f32::from_bits(fixed::f32_bits(d.corners[k].y, 4)),
        )
    };
    let (z, rhw) = (f32::from_bits(z), f32::from_bits(fixed::ONE));
    // Top left, top right, bottom left; top right, bottom right, bottom
    // left (the proven squares' order, `rp-mbx3d` versions 21-23); or,
    // flipped, the other diagonal: top left, top right, bottom right; top
    // left, bottom right, bottom left (the same winding).
    let tris: [[usize; 3]; 2] = if flip {
        [[0, 1, 2], [0, 2, 3]]
    } else {
        [[0, 1, 3], [1, 2, 3]]
    };
    // The same two triangles as one strip of four (`v0 v1 v2`, then
    // `v1 v3 v2`, the winding kept): top left, top right, bottom left,
    // bottom right (test G2's order); flipped, top right, bottom right, top
    // left, bottom left. The vertex rotation is the triangles' alone (a
    // measurement's).
    let strip: [usize; 4] = if flip { [1, 2, 0, 3] } else { [0, 1, 3, 2] };
    let mut w = [0u32; SLOT_WORDS];
    if objects == Objects::Quads {
        return match d.paint {
            Paint::Flat(_) | Paint::Gouraud(_) => {
                let (colours, tsp) = match d.paint {
                    Paint::Gouraud(c) => (c, m3::TSP_DELL | m3::TSP_GOURAUD),
                    Paint::Flat(c) | Paint::Texture { tint: c, .. } => ([c; 4], m3::TSP_DELL),
                    Paint::Projected { tints, .. } => (tints, m3::TSP_DELL | m3::TSP_GOURAUD),
                };
                let v = strip.map(|k| {
                    let (x, y) = pos(k);
                    m3::Vertex {
                        x,
                        y,
                        z,
                        rhw,
                        argb: colours[k],
                    }
                });
                w[..m3::QUAD_WORDS].copy_from_slice(&m3::quad(isp, state(tsp), &v));
                (w, m3::QUAD_WORDS, Kind::FlatQuad)
            }
            Paint::Texture { .. } | Paint::Projected { .. } => {
                let Some((t, uv, tints, rhws, gouraud)) = textured(&d.paint) else {
                    unreachable!()
                };
                let tsp = state(textured_tsp(gouraud));
                let v = strip.map(|k| {
                    let (x, y) = pos(k);
                    tex::Vertex {
                        x,
                        y,
                        z,
                        rhw: rhw * rhws[k],
                        argb: tints[k],
                        u: f32::from_bits(fixed::f32_bits(uv[k].0, 16)),
                        v: f32::from_bits(fixed::f32_bits(uv[k].1, 16)),
                    }
                });
                w[..tex::QUAD_WORDS].copy_from_slice(&tex::quad(
                    isp,
                    paint_words(&d.paint, &t, &tints),
                    tsp,
                    &v,
                ));
                (w, tex::QUAD_WORDS, Kind::TexturedQuad)
            }
        };
    }
    match d.paint {
        Paint::Flat(_) | Paint::Gouraud(_) => {
            let (colours, tsp) = match d.paint {
                Paint::Gouraud(c) => (c, m3::TSP_DELL | m3::TSP_GOURAUD),
                Paint::Flat(c) | Paint::Texture { tint: c, .. } => ([c; 4], m3::TSP_DELL),
                Paint::Projected { tints, .. } => (tints, m3::TSP_DELL | m3::TSP_GOURAUD),
            };
            let tsp = state(tsp);
            for (t, tri) in tris.iter().enumerate() {
                let mut tri = *tri;
                tri.rotate_left(rot % 3);
                let v = tri.map(|k| {
                    let (x, y) = pos(k);
                    m3::Vertex {
                        x,
                        y,
                        z,
                        rhw,
                        argb: colours[k],
                    }
                });
                let at = t * m3::TRIANGLE_WORDS;
                w[at..at + m3::TRIANGLE_WORDS].copy_from_slice(&m3::triangle(isp, tsp, &v));
            }
            (w, 2 * m3::TRIANGLE_WORDS, Kind::Flat)
        }
        Paint::Texture { .. } | Paint::Projected { .. } => {
            let Some((t, uv, tints, rhws, gouraud)) = textured(&d.paint) else {
                unreachable!()
            };
            let tsp = state(textured_tsp(gouraud));
            for (n, tri) in tris.iter().enumerate() {
                let v = tri.map(|k| {
                    let (x, y) = pos(k);
                    tex::Vertex {
                        x,
                        y,
                        z,
                        rhw: rhw * rhws[k],
                        argb: tints[k],
                        u: f32::from_bits(fixed::f32_bits(uv[k].0, 16)),
                        v: f32::from_bits(fixed::f32_bits(uv[k].1, 16)),
                    }
                });
                let at = n * tex::WORDS;
                w[at..at + tex::WORDS].copy_from_slice(&tex::triangle(
                    isp,
                    paint_words(&d.paint, &t, &tints),
                    tsp,
                    &v,
                ));
            }
            (w, 2 * tex::WORDS, Kind::Textured)
        }
    }
}

/// Texel `i` of a twiddled texture: its `(x, y)` (x in the odd bits).
#[must_use]
pub const fn untwiddle(i: u32) -> (u32, u32) {
    let (mut x, mut y, mut b) = (0, 0, 0);
    while b < 16 {
        y |= ((i >> (2 * b)) & 1) << b;
        x |= ((i >> (2 * b + 1)) & 1) << b;
        b += 1;
    }
    (x, y)
}

/// A texture of side `8 << code` in `format`, not yet placed.
const fn texture(code: u8, format: u32) -> Texture {
    Texture {
        at: 0,
        code,
        format: format as u8,
        u_mode: tex::CLAMP as u8,
        v_mode: tex::CLAMP as u8,
        linear: false,
        levels: 1,
        alpha32: false,
        rows: false,
        taller: 0,
    }
}

/// Uploads a square texture of side `8 << code` (`texels` in rows, 16 bits
/// each, `format` one of [`format`]'s 16-bit ones) into a block from
/// `pool`, twiddled. Clamped at both edges (Dell's), point sampled; see
/// [`Texture::with_modes`] and [`Texture::with_linear`].
pub fn upload<M: LocalMem>(
    pool: &mut Pool,
    mem: &mut M,
    code: u8,
    format: u32,
    texels: &[u16],
) -> Option<Texture> {
    if code > 7
        || !matches!(
            format,
            tex::ARGB1555 | tex::RGB565 | tex::ARGB4444 | tex::RGB332
        )
    {
        return None;
    }
    let side = texture(code, format).side();
    if texels.len() != (side * side) as usize {
        return None;
    }
    upload_from(pool, mem, code, format, &|x, y| {
        texels[(y * side + x) as usize]
    })
}

/// [`upload`] with each texel asked for by its place (`texel(x, y)`), so a
/// texture that is a formula needs no array of its texels first (R535:
/// rp-today's carousel made two 8 KB arrays on its stack for its glow and
/// halo, 84% of the stack at start-up).
pub fn upload_from<M: LocalMem>(
    pool: &mut Pool,
    mem: &mut M,
    code: u8,
    format: u32,
    texel: &dyn Fn(u32, u32) -> u16,
) -> Option<Texture> {
    if code > 7
        || !matches!(
            format,
            tex::ARGB1555 | tex::RGB565 | tex::ARGB4444 | tex::RGB332
        )
    {
        return None;
    }
    let t = texture(code, format);
    let side = t.side();
    let at = pool.alloc(t.bytes(), 128)?;
    let texel = |i: u32| {
        let (x, y) = untwiddle(i);
        u32::from(texel(x, y))
    };
    let mut buf = [0u32; 32];
    let words = side * side / 2;
    let mut m = 0;
    while m < words {
        let n = (words - m).min(32);
        for (k, w) in buf[..n as usize].iter_mut().enumerate() {
            let i = 2 * (m + k as u32);
            *w = texel(i) | texel(i + 1) << 16;
        }
        mem.store((at + 4 * m) as usize, &buf[..n as usize]);
        m += n;
    }
    mem.sync();
    Some(Texture { at, ..t })
}

/// The bits of a 16-bit texel's channels (alpha, red, green, blue), from
/// the bottom: RGB332 in the low byte.
const fn channel_bits(format: u32) -> [u32; 4] {
    match format {
        tex::RGB565 => [0, 5, 6, 5],
        tex::ARGB1555 => [1, 5, 5, 5],
        tex::ARGB4444 => [4, 4, 4, 4],
        _ => [0, 3, 3, 2],
    }
}

/// The average of four 16-bit texels, channel by channel (rounded).
fn average4(format: u32, t: [u16; 4]) -> u16 {
    let bits = channel_bits(format);
    let mut out = 0u32;
    let mut shift = 0;
    for &b in bits.iter().rev() {
        let mask = (1 << b) - 1;
        let sum: u32 = t.iter().map(|&v| (u32::from(v) >> shift) & mask).sum();
        out |= ((sum + 2) / 4) << shift;
        shift += b;
    }
    out as u16
}

/// Texel `(x, y)` of mip level `k` of the `side`-wide square `base`: the
/// base itself at level 0, else the [`average4`] of the four level `k - 1`
/// texels under it (the cascade a level-by-level build computes, exactly).
fn cascade(format: u32, base: &[u16], side: u32, k: u32, x: u32, y: u32) -> u16 {
    if k == 0 {
        return base[(y * side + x) as usize];
    }
    let t = |dx: u32, dy: u32| cascade(format, base, side, k - 1, 2 * x + dx, 2 * y + dy);
    average4(format, [t(0, 0), t(1, 0), t(0, 1), t(1, 1)])
}

/// Uploads a square texture of 16-bit texels with its mip levels down to
/// 1 x 1, each made from the larger one by averaging 2 x 2 texels (on the
/// CPU, integer only): the base first, each level after the larger one,
/// each twiddled on its own (`rp-mbx3d` version 25: the 16 and 8 px quads
/// of a 64 x 64 texture drew the 16 and 8 levels). A third more memory
/// than the base alone; scaled-down pictures stop shimmering.
pub fn upload_mipmapped<M: LocalMem>(
    pool: &mut Pool,
    mem: &mut M,
    code: u8,
    format: u32,
    texels: &[u16],
) -> Option<Texture> {
    if code > 7
        || !matches!(
            format,
            tex::ARGB1555 | tex::RGB565 | tex::ARGB4444 | tex::RGB332
        )
    {
        return None;
    }
    let side = 8u32 << code;
    if texels.len() != (side * side) as usize {
        return None;
    }
    let levels = code + 4; // 8 << code down to 1
    let t = Texture {
        levels,
        ..texture(code, format)
    };
    let at = pool.alloc(t.bytes(), 128)?;
    // Each level made from the base texels in `texels` (SDRAM, cached), by
    // the same 2 x 2 cascade a level-by-level build does: a level-k texel
    // is the average of four level k-1 texels, each made the same way
    // down to the base. No read of 2700G memory (the bus's slowest
    // direction, 12 MB/s: the performance gate's T6 found the old build
    // reading each level back, ~64 K words for a 256 x 256 texture), and
    // no level-sized buffer (the stack). A level-k pass reads the base
    // once over: levels x side^2 SDRAM reads in all.
    let mut offset = 0u32;
    for k in 0..u32::from(levels) {
        let s = side >> k;
        let texel = |x: u32, y: u32| -> u16 { cascade(format, texels, side, k, x, y) };
        if s == 1 {
            // One texel: half a word (the next half is padding).
            let w = u32::from(texel(0, 0));
            mem.store((at + offset) as usize, &[w]);
        } else {
            let mut buf = [0u32; 32];
            let words = s * s / 2;
            let mut m = 0;
            while m < words {
                let n = (words - m).min(32);
                for (j, w) in buf[..n as usize].iter_mut().enumerate() {
                    let i = 2 * (m + j as u32);
                    let (x0, y0) = untwiddle(i);
                    let (x1, y1) = untwiddle(i + 1);
                    *w = u32::from(texel(x0, y0)) | u32::from(texel(x1, y1)) << 16;
                }
                mem.store((at + offset + 4 * m) as usize, &buf[..n as usize]);
                m += n;
            }
        }
        mem.sync();
        offset += s * s * 2;
    }
    Some(Texture { at, ..t })
}

/// Uploads a square texture of 32-bit texels, `0xAARRGGBB` (TEX0 code 12:
/// `rp-mbx3d` version 24 decoded red, green and blue exactly; its alpha in
/// blending is untested, so it's drawn opaque), in rows, twiddled.
pub fn upload32<M: LocalMem>(
    pool: &mut Pool,
    mem: &mut M,
    code: u8,
    texels: &[u32],
) -> Option<Texture> {
    let t = texture(code, tex::ARGB8888);
    let side = t.side();
    if code > 7 || texels.len() != (side * side) as usize {
        return None;
    }
    let at = pool.alloc(t.bytes(), 128)?;
    let mut buf = [0u32; 32];
    let words = side * side;
    let mut m = 0;
    while m < words {
        let n = (words - m).min(32);
        for (k, w) in buf[..n as usize].iter_mut().enumerate() {
            let (x, y) = untwiddle(m + k as u32);
            *w = texels[(y * side + x) as usize];
        }
        mem.store((at + 4 * m) as usize, &buf[..n as usize]);
        m += n;
    }
    mem.sync();
    Some(Texture { at, ..t })
}

/// Texel `(x, y)`'s place in a twiddled texture ([`untwiddle`]'s inverse:
/// y in the even bits, x in the odd). Each co-ordinate's bits spread apart
/// by four mask-and-shift steps (the Morton code's), not a step a bit:
/// ~10 instructions where the loop took ~100 (the CPU twiddles the rows
/// ring's strips, R414).
#[must_use]
pub const fn twiddle(x: u32, y: u32) -> u32 {
    spread(y) | spread(x) << 1
}

/// `v`'s low 16 bits moved to the even bits.
const fn spread(v: u32) -> u32 {
    let v = v & 0xFFFF;
    let v = (v | v << 8) & 0x00FF_00FF;
    let v = (v | v << 4) & 0x0F0F_0F0F;
    let v = (v | v << 2) & 0x3333_3333;
    (v | v << 1) & 0x5555_5555
}

/// The rows ring's side code (`8 << 6` = 512 texels).
pub const RING_CODE: u8 = 6;
/// The rows ring's side (texels): a moving list's content row `y` is
/// held in texel row `y mod RING`.
pub const RING: u32 = 8 << RING_CODE;

/// A moving list's rows ring (R414, `docs/design/list-3d-compose.md`): a
/// 512 x 512 ARGB8888 texture (1 MiB) from `pool`, clamped across and
/// wrapped down (`address::WRAP`), so a quad's V running past the bottom
/// reads the top: content row `y` sits in texel row `y mod 512`, and a
/// list that moved by `dy` needs only its `dy` new rows written
/// ([`ring_store`]). Point sampled: texel for pixel, exact. Its contents
/// are whatever the block held until written. Its alpha in blending is
/// untested on the X51v (R419, `upload32`'s note): never trusted before
/// that device check.
pub fn ring(pool: &mut Pool) -> Option<Texture> {
    let t = blank(pool, RING_CODE, tex::ARGB8888)?.with_modes(tex::CLAMP, tex::WRAP);
    Some(Texture { alpha32: true, ..t })
}

/// A square texture of side `8 << code` in `format` ([`format`]) from
/// `pool`, its texels whatever the block held (the caller writes them
/// twiddled: [`ring_store`], or its own rows). Clamped, point sampled.
pub fn blank(pool: &mut Pool, code: u8, format: u32) -> Option<Texture> {
    if code > 7 {
        return None;
    }
    let t = texture(code, format);
    let at = pool.alloc(t.bytes(), 128)?;
    Some(Texture { at, ..t })
}

/// Writes `h` rows of `rows` (each `w` texels of `0xAARRGGBB`, `stride`
/// apart: the CPU renderer's `draw_moving`) into ring `t` as content rows
/// `first..`, each at texel row `first mod 512` on, twiddled by the CPU
/// (ADR-0034 C1). A pair of rows sharing a twiddled 2 x 2 block goes in
/// one 4-word store a block; a lone row a word a texel. `false` (nothing
/// written) for a strip wider than the ring or its stride, taller than
/// the ring, or short.
pub fn ring_store<M: LocalMem>(
    mem: &mut M,
    t: &Texture,
    first: i32,
    rows: &[u32],
    (w, stride, h): (u32, usize, u32),
) -> bool {
    store_rows(mem, t, (0, first), rows, (w, stride, h))
}

/// [`ring_store`] from texel column `x0` (R420: the overlay's box, its
/// columns only): `x0 + w` at most the ring's side.
pub fn store_rows<M: LocalMem>(
    mem: &mut M,
    t: &Texture,
    (x0, first): (u32, i32),
    rows: &[u32],
    (w, stride, h): (u32, usize, u32),
) -> bool {
    if t.format as u32 != tex::ARGB8888
        || t.side() != RING
        || w == 0
        || x0.saturating_add(w) > RING
        || (w as usize) > stride
        || h > RING
        || (h > 0 && rows.len() < (h as usize - 1) * stride + w as usize)
    {
        return false;
    }
    let ty = |k: u32| (first + k as i32).rem_euclid(RING as i32) as u32;
    let mut k = 0;
    while k < h {
        let y = ty(k);
        // Rows y and y + 1 of one block (y even) both in the strip.
        let pair = y % 2 == 0 && k + 1 < h;
        if pair {
            let (a, b) = (
                &rows[k as usize * stride..],
                &rows[(k + 1) as usize * stride..],
            );
            let mut x = 0;
            while x < w {
                let tx = x0 + x;
                let at = t.at + 4 * twiddle(tx, y);
                let i = x as usize;
                if x + 1 < w && tx % 2 == 0 {
                    mem.store(at as usize, &[a[i], b[i], a[i + 1], b[i + 1]]);
                    x += 2;
                } else {
                    mem.store(at as usize, &[a[i], b[i]]);
                    x += 1;
                }
            }
            k += 2;
        } else {
            for x in 0..w {
                let at = t.at + 4 * twiddle(x0 + x, y);
                mem.store(at as usize, &[rows[k as usize * stride + x as usize]]);
            }
            k += 1;
        }
    }
    mem.sync();
    true
}

/// Uploads a PVRTC texture (`format` [`format::PVRTC4`] or
/// [`format::PVRTC2`]) of side `8 << code` as compressed on the PC: its
/// 64-bit blocks as pairs of words, the modulation word first (version 24:
/// the other way round drew black), in the order the encoder writes them
/// (PVRTC's twiddled block order; the device test couldn't tell it from
/// row order). 4 or 2 bits a texel: a 256 x 256 picture in 32 or 16 KiB
/// instead of 128.
pub fn upload_pvrtc<M: LocalMem>(
    pool: &mut Pool,
    mem: &mut M,
    code: u8,
    format: u32,
    blocks: &[u32],
) -> Option<Texture> {
    if code > 7 || !matches!(format, tex::PVRTC4 | tex::PVRTC2) {
        return None;
    }
    let t = texture(code, format);
    if blocks.len() * 4 != t.bytes() as usize {
        return None;
    }
    let at = pool.alloc(t.bytes(), 128)?;
    mem.store(at as usize, blocks);
    mem.sync();
    Some(Texture { at, ..t })
}

/// Gives a texture's block back to `pool`.
pub fn release(pool: &mut Pool, t: Texture) -> bool {
    pool.free(t.at, t.bytes())
}

/// The renderer: a retained scene of quads, rendered tile by tile into
/// targets of one size.
///
/// **One renderer drives the core at a time** (the graphics service owns
/// it, D6): its register shadow assumes nothing else writes the 3D
/// registers. A new renderer resets the core on its first render, so
/// renderers used one after another are safe; two used in turn are not.
/// Its resets reset the whole MBX: the 2D engine must be idle then, and its
/// stream restarts ([`Self::core_resets`]).
pub struct Renderer {
    /// `0x644` bits 0 and 1 at the next start: the write-out stores each
    /// 2 x 2 block's average (docs/hw/2700g.md runs T2, T3: free on the
    /// X51v), the target a quarter of the pixels ([`Self::set_halve`]).
    halve: bool,
    params: Region,
    pm_table: Region,
    regions: u32,
    w: u16,
    h: u16,
    cols: u32,
    rows: u32,
    shadow: Shadow,
    gate: Gate,
    ready: bool,
    background: Option<u32>,
    bg_stale: bool,
    /// A full-screen quad of the background's colour under the scene in
    /// every tile ([`Self::set_underlay`]): its object's kind once written.
    underlay: bool,
    under_kind: Kind,
    /// An alpha-0 full-screen quad blended over the scene in every tile
    /// ([`Self::set_overlay`]): its object's kind once written.
    overlay: bool,
    over_kind: Kind,
    slots: [Slot; MAX_SLOTS],
    dirty: Tiles,
    /// Tiles changed since the other picture was last rendered.
    other: Tiles,
    /// The last two targets rendered into, newest first.
    targets: [Option<u32>; 2],
    lists: [List; LISTS],
    nlists: usize,
    last: usize,
    /// The list cache's buckets: each its first list, chained by
    /// [`List::next`].
    buckets: [u8; BUCKETS],
    /// The cache's next list to give up when it's full.
    hand: u8,
    /// Tiles whose list may be another since the region array was last
    /// written: the tiles before and after of a quad that moved to others or
    /// became another kind of object (not one whose words alone changed: a
    /// list names its quads, it holds none of their words), and the tiles
    /// whose own kind changed ([`Self::set_kind`]).
    lists_changed: Tiles,
    /// Each tile's list in [`Self::lists`], as the last region array that
    /// listed every tile named it, while [`Self::sums`] holds.
    tile_list: [u8; MAX_TILES],
    /// That array's quads and cost, or `None` once [`Self::tile_list`]'s
    /// places no longer hold: the array is then walked whole.
    sums: Option<(u32, u32)>,
    /// A list was put in another's place in the cache since this was cleared.
    evicted: bool,
    /// The order of the last region array that listed every tile, while
    /// its entries still hold (no list forgotten since): a whole frame
    /// again in that order writes only the entries of [`Self::lists_changed`]
    /// tiles (R88: GC2CP's full frame wrote 4,800 region words a frame for
    /// 18 new list words).
    regions_full: Option<TileOrder>,
    /// Where the parameter memory moves if a frame's lists don't fit it
    /// even after it reclaims them all (R116: lists on die, SDRAM behind
    /// them); `None`: the frame is refused (`TooComplex`).
    spill: Option<Region>,
    /// Times the parameter memory moved to [`Self::spill`].
    spills: u32,
    arena: u32,
    pending: Option<Pending>,
    /// What [`Self::prepare`] wrote, waiting for [`Self::start_prepared`].
    staged: Option<Staged>,
    /// Something a frame is made of changed since [`Self::prepare`].
    touched: bool,
    /// Words kept during a render were lost ([`Self::take_lost`]).
    lost: bool,
    mem_words: u32,
    resets: u32,
    /// A render's time against [`predict_us`]'s, x 256, learned from the
    /// ends seen ([`Self::learn_pace`]).
    pace: u32,
    clock_policy: ClockPolicy,
    /// Render done raises the 2700G's interrupt (GPIO85).
    irq: bool,
    /// `irq` changed since the enables were last written.
    irq_stale: bool,
    /// The order the region array lists the tiles in (the core draws them
    /// in the array's order): a measurement's choice (`rp-gpubench` runs
    /// GC2L, GC2O), row order otherwise.
    tile_order: TileOrder,
    /// A measurement's bit flip in every textured object's header (run
    /// GC2AP; several words at once, run GC2CH): the bits XORed into each
    /// header word (0 ISP, 1-3 TEX0-2, 4 TSP); zeros never change anything.
    header_xor: [u32; 5],
    /// A measurement's bits ORed into every object's TSP word, flat and
    /// textured (run GC2AQ: TSP bit 14, the punch-through object kind, and
    /// bit 15); 0 changes nothing.
    tsp_or: u32,
    /// Every quad split along its other diagonal (`rp-gpubench` run
    /// GC2BU: the tile race's dropped groups sit on the diagonal).
    diagonal_flip: bool,
    /// Each flat triangle's vertices fed this many places rotated (the same
    /// triangle and winding; `rp-gpubench` run GC2BX: the set-up's
    /// arithmetic starts from another corner).
    vertex_rotate: usize,
    /// A measurement's mask XORed into word `.0` (0 ISP, 1 TSP) of every
    /// flat triangle (`rp-gpubench` run GC2BX's bit search).
    flat_xor: (usize, u32),
    /// How each quad goes to the core ([`Objects`]).
    objects: Objects,
    /// The objects each tile kind may list ([`Self::set_select`]), or
    /// every one that touches it.
    select: Option<[u64; KINDS]>,
    /// Each tile's kind ([`Self::set_kind`]): its bit 0's tiles, its bit 1's.
    kinds: [Tiles; 2],
}

/// Tiles side by side that the same quads touch ([`Renderer::list_of`]).
struct Run {
    /// Their row, and the quads on it.
    row: u32,
    row_mask: u64,
    /// Their columns, `from..to`.
    from: u32,
    to: u32,
    /// The quads touching each.
    mask: u64,
    /// Each tile kind's list in the cache, once looked up.
    lists: [u8; KINDS],
}

impl Run {
    const NONE: Self = Self {
        row: u32::MAX,
        row_mask: 0,
        from: 0,
        to: 0,
        mask: 0,
        lists: [NO_LIST; KINDS],
    };
}

/// The order the tiles are listed for the core in (the picture is the same
/// in each; when each tile is written differs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TileOrder {
    /// Row by row from the top, each row from the left (the default).
    #[default]
    Rows,
    /// The last tile first: row by row from the bottom, each from the right.
    Reversed,
    /// Row by row from the top, each row from the right.
    ColumnsReversed,
    /// Column by column from the right, each from the bottom: tiles drawn
    /// one after another sit a tile row (16 lines of the target) apart in
    /// memory, not side by side in the same lines (`rp-gpubench` run GC2AN:
    /// does the tile race at divide 1 need neighbours in memory?).
    Columns,
    /// A checkerboard: every tile whose x + y is even, from the last, then
    /// every odd one, from the last: no tile follows its neighbour (run
    /// GC2AN).
    Checker,
    /// Every tile once, in a fixed scrambled order (the region array's
    /// index stepped by [`SCRAMBLE`], a prime no target's tile count is a
    /// multiple of): consecutive tiles far apart and unrelated (run GC2AN).
    Scrambled,
    /// Row by row from the top, each row's even tiles first, then its odd
    /// ones: no tile follows its side-by-side neighbour (GC2AN: the tile
    /// race at divide 1 needs exactly that), and the picture still fills
    /// from the top down, as the display scans it out (R20's tear-free
    /// design), where the checkerboard and scrambled orders jump about
    /// (run GC2AO).
    Interleaved,
}

impl TileOrder {
    /// Whether the picture fills from the top down, as the display scans
    /// it out: what R20's scheduler ([`scan`]) can start behind the scan.
    #[must_use]
    pub const fn top_down(self) -> bool {
        matches!(self, Self::Rows | Self::ColumnsReversed | Self::Interleaved)
    }
}

/// [`TileOrder::Scrambled`]'s step: a prime above 128 (so it divides no
/// count of at most 128 x 128 tiles) and far from any row length.
pub const SCRAMBLE: usize = 1009;

/// The `i`th tile number (of `cols` x `rows`) [`TileOrder::Columns`],
/// [`TileOrder::Checker`] or [`TileOrder::Scrambled`] lists, for `i` in `0..2
/// * cols * rows` (the checkerboard's two passes; the others use the first
/// half); `None` where the order lists nothing at `i`.
#[must_use]
pub const fn order_tile(order: TileOrder, i: usize, cols: usize, rows: usize) -> Option<usize> {
    let n = cols * rows;
    match order {
        TileOrder::Columns if i < n => {
            let (x, y) = (cols - 1 - i / rows, rows - 1 - i % rows);
            Some(y * cols + x)
        }
        TileOrder::Checker => {
            let k = n - 1 - i % n;
            if (k % cols + k / cols) % 2 == i / n {
                Some(k)
            } else {
                None
            }
        }
        TileOrder::Scrambled if i < n => Some((n - 1 - i) * SCRAMBLE % n),
        TileOrder::Interleaved if i < n => {
            let (y, j, half) = (i / cols, i % cols, cols.div_ceil(2));
            let x = if j < half { 2 * j } else { 2 * (j - half) + 1 };
            Some(y * cols + x)
        }
        _ => None,
    }
}

impl Renderer {
    /// A renderer for targets of `w` x `h` pixels (a multiple of the 8 x 16
    /// tile: a rendered tile is written whole), its region array from
    /// `pool`, the parameter memory and its manager's block where the
    /// 2700G memory map puts them (ADR-0027).
    pub fn new(pool: &mut Pool, w: u16, h: u16) -> Option<Self> {
        Self::new_in(pool, w, h, rp_vram_map::PARAMS, rp_vram_map::PM_TABLE)
    }

    /// [`Self::new`] with the parameter memory and the manager's block
    /// given (tests; the memory map's are the ones the device proved).
    /// `#[inline]`: made in its caller's crate, and so in its instruction
    /// set (this crate is ARM, the shell's graphics Thumb: LLVM inlines
    /// across neither way, and the ~6 KiB renderer was made on the stack
    /// and copied into its slot, an 8.6 KB frame; os-slim F12).
    #[inline]
    pub fn new_in(
        pool: &mut Pool,
        w: u16,
        h: u16,
        params: Region,
        pm_table: Region,
    ) -> Option<Self> {
        let (cols, rows) = Self::grid_of(w, h, params)?;
        let regions = pool.alloc(cols * rows * 8, 64)?;
        let mut dirty = Tiles::new();
        dirty.add_first((cols * rows) as usize);
        Some(Self {
            params,
            pm_table,
            regions,
            w,
            h,
            cols,
            rows,
            shadow: Shadow::new(),
            gate: Gate::new(CLOCK_IDLE_US),
            halve: false,
            ready: false,
            background: Some(0xFF00_0000),
            bg_stale: true,
            underlay: false,
            under_kind: Kind::Empty,
            overlay: false,
            over_kind: Kind::Empty,
            slots: [Slot::default(); MAX_SLOTS],
            dirty,
            other: Tiles::new(),
            targets: [None; 2],
            lists: [List::default(); LISTS],
            nlists: 0,
            last: 0,
            buckets: [NO_LIST; BUCKETS],
            hand: 0,
            lists_changed: Tiles::new(),
            tile_list: [0; MAX_TILES],
            sums: None,
            evicted: false,
            regions_full: None,
            spill: None,
            spills: 0,
            arena: ARENA_AT,
            pending: None,
            staged: None,
            touched: false,
            lost: false,
            mem_words: 0,
            resets: 0,
            pace: PACE_START,
            clock_policy: ClockPolicy::KeepAll,
            irq: false,
            irq_stale: false,
            tile_order: TileOrder::Rows,
            header_xor: [0; 5],
            tsp_or: 0,
            diagonal_flip: false,
            vertex_rotate: 0,
            flat_xor: (0, 0),
            objects: Objects::Quads,
            select: None,
            kinds: [const { Tiles::new() }; 2],
        })
    }

    /// The tile grid of `w` x `h` targets, if the renderer can draw them
    /// with `params`.
    fn grid_of(w: u16, h: u16, params: Region) -> Option<(u32, u32)> {
        let (cols, rows) = (u32::from(w) / m3::TILE_W, u32::from(h) / m3::TILE_H);
        let ok = w != 0
            && h != 0
            && u32::from(w).is_multiple_of(m3::TILE_W)
            && u32::from(h).is_multiple_of(m3::TILE_H)
            && cols <= 128
            && rows <= 128
            && (cols * rows) as usize <= MAX_TILES
            && params.size >= ARENA_AT + 4 * LIST_MAX as u32
            && params.at as usize + params.size as usize <= m3::PM_REACH;
        ok.then_some((cols, rows))
    }

    /// Made again where it lies, as [`Self::new_in`] makes a new one, for
    /// targets of `w` x `h` (its old region array given back first with
    /// [`Self::release_in_place`]): an owner keeping one renderer's room
    /// (~6 KiB) opens scene after scene without a renderer on the stack
    /// (R414: a renderer made and moved in took a 12 KiB frame). `false`
    /// (nothing changed) if the size or the pool refuses.
    pub fn reset(
        &mut self,
        pool: &mut Pool,
        (w, h): (u16, u16),
        params: Region,
        pm_table: Region,
    ) -> bool {
        let Some((cols, rows)) = Self::grid_of(w, h, params) else {
            return false;
        };
        let Some(regions) = pool.alloc(cols * rows * 8, 64) else {
            return false;
        };
        (self.params, self.pm_table, self.regions) = (params, pm_table, regions);
        (self.w, self.h, self.cols, self.rows) = (w, h, cols, rows);
        self.shadow = Shadow::new();
        self.gate = Gate::new(CLOCK_IDLE_US);
        self.halve = false;
        (self.ready, self.background, self.bg_stale) = (false, Some(0xFF00_0000), true);
        (self.underlay, self.under_kind) = (false, Kind::Empty);
        (self.overlay, self.over_kind) = (false, Kind::Empty);
        self.slots.fill(Slot::default());
        self.dirty.clear();
        self.dirty.add_first((cols * rows) as usize);
        self.other.clear();
        self.targets = [None; 2];
        self.lists.fill(List::default());
        (self.nlists, self.last, self.hand) = (0, 0, 0);
        self.buckets.fill(NO_LIST);
        self.lists_changed.clear();
        self.sums = None;
        (self.regions_full, self.spill, self.spills) = (None, None, 0);
        self.arena = ARENA_AT;
        (self.pending, self.staged) = (None, None);
        (self.touched, self.lost) = (false, false);
        (self.mem_words, self.resets) = (0, 0);
        // (the pace learned is the core's, not the scene's: kept. Forgotten
        // here, each drag's first renders were seen done at 33, 26, 23, 20,
        // 18, 16 ms, the render 14 all along, and the scan's plan learned
        // those times too: today-0103)
        self.clock_policy = ClockPolicy::KeepAll;
        (self.irq, self.irq_stale) = (false, false);
        self.tile_order = TileOrder::Rows;
        (self.header_xor, self.tsp_or, self.flat_xor) = ([0; 5], 0, (0, 0));
        (self.diagonal_flip, self.vertex_rotate) = (false, 0);
        self.objects = Objects::Quads;
        self.select = None;
        self.kinds.iter_mut().for_each(Tiles::clear);
        true
    }

    /// Another renderer has used the 3D core since this one's last frame:
    /// the core's registers and its memory manager are no longer this
    /// renderer's (each keeps its own shadow of them, ADR-0026 rule 3,
    /// and writes only what it changed), so the next frame sets the core
    /// up again (a reset and the manager's set-up, ~4.6 ms) before it
    /// draws. The OS has one renderer on the core (rule 5); measurement
    /// images with two (`rp-gpubench` GC2AG, GC2BB, GC2BC) call this at
    /// every switch, or the frame draws the other renderer's lists (found
    /// 2026-10-27: GC2BB's "lists on-die" pairs compared on-die against
    /// on-die; the host test `two_renderers_on_one_core`).
    pub fn core_taken(&mut self) {
        self.ready = false;
    }

    /// The tiles listed for the core in reverse order (last tile first), or
    /// in row order (the default). The picture is the same either way; the
    /// order the core draws its tiles in is what changes.
    pub fn set_tiles_reversed(&mut self, on: bool) {
        self.set_tile_order(if on {
            TileOrder::Reversed
        } else {
            TileOrder::Rows
        });
    }

    /// A measurement's bit flip in every textured object's header from the
    /// next [`Self::set`] on: `mask` XORed into header word `word` (0 ISP,
    /// 1-3 TEX0-2, 4 TSP) of both triangles (`rp-gpubench` run GC2AP's
    /// search). A word past the header or a zero mask flips nothing. The
    /// slots' hashes cover the flipped words, so a slot set again with the
    /// same draw is written again.
    pub fn set_header_xor(&mut self, word: usize, mask: u32) {
        let mut masks = [0; 5];
        if let Some(m) = masks.get_mut(word) {
            *m = mask;
        }
        self.header_xor = masks;
    }

    /// [`Self::set_header_xor`] for every header word at once: `masks[w]`
    /// XORed into word `w` (run GC2CH: TEX0's bit 0 with a bit of TEX1 or
    /// TEX2 beside it).
    pub fn set_header_xors(&mut self, masks: [u32; 5]) {
        self.header_xor = masks;
    }

    /// A measurement's bits ORed into every object's TSP word from the next
    /// [`Self::set`] on, flat and textured (`rp-gpubench` run GC2AQ: GC2AP
    /// found TSP bit 14, the punch-through object kind, and bit 15 each end
    /// divide 1's texel-pick fault); 0 changes nothing.
    pub fn set_tsp_or(&mut self, mask: u32) {
        self.tsp_or = mask;
    }

    /// A measurement's split of every quad along its other diagonal from
    /// the next [`Self::set`] on (`rp-gpubench` run GC2BU); the words
    /// differ, so the slots' hashes see it.
    pub fn set_diagonal_flip(&mut self, flip: bool) {
        self.diagonal_flip = flip;
    }

    /// A measurement's rotation of every flat triangle's vertex order (0-2)
    /// from the next [`Self::set`] on (`rp-gpubench` run GC2BX).
    pub fn set_vertex_rotate(&mut self, k: usize) {
        self.vertex_rotate = k % 3;
    }

    /// A measurement's bit flip in every flat triangle from the next
    /// [`Self::set`] on: `mask` XORed into word `word` (0 ISP, 1 TSP); a word
    /// past 1 or a zero mask flips nothing (`rp-gpubench` run GC2BX).
    pub fn set_flat_xor(&mut self, word: usize, mask: u32) {
        self.flat_xor = if word < 2 { (word, mask) } else { (0, 0) };
    }

    /// How each quad goes to the core from the next [`Self::set`] on: one
    /// four-corner object (the default) or two triangles ([`Objects`]). A
    /// slot set again in the other form is written again, and the lists
    /// naming it with it.
    pub fn set_objects(&mut self, objects: Objects) {
        self.objects = objects;
    }

    /// The order the tiles are listed for the core in ([`TileOrder`]).
    pub fn set_tile_order(&mut self, order: TileOrder) {
        self.tile_order = order;
    }

    /// The background every tile starts from (`None`: the target's own
    /// pixels are drawn over, so what lies under the area shows through).
    #[must_use]
    pub const fn background(&self) -> Option<u32> {
        self.background
    }

    /// The order the tiles are listed in.
    #[must_use]
    pub const fn tile_order(&self) -> TileOrder {
        self.tile_order
    }

    /// Where its region array is (`rp-gpubench` run GC2BT logs it).
    #[must_use]
    pub fn regions_at(&self) -> u32 {
        self.regions
    }

    /// Gives the region array back to `pool`.
    pub fn release(self, pool: &mut Pool) -> bool {
        pool.free(self.regions, self.cols * self.rows * 8)
    }

    /// [`Self::release`] where the renderer lies (not moved out: it is
    /// ~6 KiB), for an owner that drops it in place next. Not to be
    /// rendered with after.
    pub fn release_in_place(&mut self, pool: &mut Pool) -> bool {
        pool.free(self.regions, self.cols * self.rows * 8)
    }

    /// The size of the targets it renders.
    #[must_use]
    pub const fn size(&self) -> (u16, u16) {
        (self.w, self.h)
    }

    /// Tiles across and down.
    #[must_use]
    pub const fn grid(&self) -> (u32, u32) {
        (self.cols, self.rows)
    }

    /// How many times it has reset the MBX core (set-up, the clock back on,
    /// recovery): when it changes, the 2D engine's stream restarts
    /// (`Engine::after_core_reset`).
    #[must_use]
    pub const fn core_resets(&self) -> u32 {
        self.resets
    }

    /// Render done raises the 2700G's interrupt line, GPIO85 (`rp-mbx3d`
    /// version 24: an edge the moment status bit 2 sets, with `0x130` bits
    /// 15 and 2 and `MINTENABLE` bits 15 and 2). The caller then sleeps
    /// until the interrupt instead of the predicted time, and calls
    /// [`Self::poll`] (one status read, which also clears it). The line
    /// also carries the display's events: a wake-up without render done
    /// polls `Wait`. Off by default.
    pub fn set_interrupt(&mut self, on: bool) {
        if on != self.irq {
            self.irq = on;
            self.irq_stale = true;
        }
    }

    /// What to redo when the 3D clock comes back on ([`ClockPolicy`]).
    pub fn set_clock_policy(&mut self, p: ClockPolicy) {
        self.clock_policy = p;
    }

    /// Whether a render is in flight.
    #[must_use]
    pub const fn busy(&self) -> bool {
        self.pending.is_some()
    }

    /// The colour drawn first in every tile (opaque, `0xFFRRGGBB`), or
    /// none: then the quads must cover every tile rendered (the core fills
    /// the rest white). Black by default.
    pub fn set_background(&mut self, argb: Option<u32>) -> Result<(), Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        if argb != self.background {
            if argb.is_some() != self.background.is_some() {
                self.forget_lists();
            }
            self.background = argb;
            self.bg_stale = true;
            self.invalidate_all();
        }
        Ok(())
    }

    /// `d`'s object words as a slot holds them (the renderer's object form,
    /// flips and the set-up's XORs applied).
    fn object_words(&self, d: &Draw) -> ([u32; SLOT_WORDS], usize, Kind) {
        let (mut words, n, kind) = encode(d, self.objects, self.diagonal_flip, self.vertex_rotate);
        // Each object's header sits where a triangle's does (the
        // four-corner forms keep it: `m3::quad`, `m3::tex::quad`).
        let (_, per, objs) = kind.strip();
        let (per, objs) = (per as usize, objs as usize);
        let (fw, fmask) = self.flat_xor;
        if !kind.textured() && fmask != 0 {
            for t in 0..objs {
                words[t * per + fw] ^= fmask;
            }
        }
        if kind.textured() {
            for (hw, &mask) in self.header_xor.iter().enumerate() {
                for t in 0..objs {
                    words[t * per + hw] ^= mask;
                }
            }
        }
        if self.tsp_or != 0 {
            // The TSP: word 4 of a textured object, word 1 of a
            // flat one (`m3::tex::triangle`, `m3::triangle`).
            let at = if kind.textured() { 4 } else { 1 };
            for t in 0..objs {
                words[t * per + at] |= self.tsp_or;
            }
        }
        (words, n, kind)
    }

    /// Puts `draw` in `slot` (drawn in slot order: higher over lower), or
    /// empties it. Writes the quad's words only if they changed, and marks
    /// the tiles it touched before and after.
    pub fn set<M: LocalMem>(
        &mut self,
        mem: &mut M,
        slot: usize,
        draw: Option<&Draw>,
    ) -> Result<(), Error> {
        self.put(mem, slot, draw, true)
    }

    /// [`Self::set`] marking no tile to render: for a caller that marks
    /// the tiles whose pixels change itself (a moving list's layers
    /// follow its offset every frame, but a tile showing only the
    /// backdrop before and after is the same, R414). Tiles already marked
    /// keep their marks.
    pub fn set_quiet<M: LocalMem>(
        &mut self,
        mem: &mut M,
        slot: usize,
        draw: Option<&Draw>,
    ) -> Result<(), Error> {
        self.put(mem, slot, draw, false)
    }

    /// The textured quads in `slots`, as last set, read their textures
    /// from V `v.0` (their tops) to `v.1`: a moving list's layers, the same
    /// but for the rows they start at, so four words each are written and
    /// the rest (33 made, hashed and compared a layer) left as they are.
    /// Marks no tile, as [`Self::set_quiet`]. `false`, nothing changed, if
    /// any isn't such a quad: the caller sets them whole.
    pub fn slide<M: LocalMem>(
        &mut self,
        mem: &mut M,
        slots: core::ops::Range<usize>,
        v: (i32, i32),
    ) -> bool {
        if self.in_flight(mem) || self.diagonal_flip || self.objects != Objects::Quads {
            return false;
        }
        let first = slots.start;
        let Some(held) = self.slots.get_mut(slots) else {
            return false;
        };
        if held
            .iter()
            .any(|s| s.kind != Kind::TexturedQuad || s.tiles.is_empty())
        {
            return false;
        }
        self.touched = true;
        let (top, foot) = (fixed::f32_bits(v.0, 16), fixed::f32_bits(v.1, 16));
        for (k, s) in held.iter_mut().enumerate() {
            let at = self.params.at + SLOTS_AT + (first + k) as u32 * SLOT_BYTES;
            // (the strip's order: top left, top right, bottom left, right)
            for (c, w) in [top, top, foot, foot].into_iter().enumerate() {
                mem.store(at as usize + 4 * tex::quad_v(c), &[w]);
            }
            // (no set's: the next one writes the slot whole)
            s.hash = 0;
        }
        self.mem_words += 4 * held.len() as u32;
        true
    }

    #[inline(never)]
    fn put<M: LocalMem>(
        &mut self,
        mem: &mut M,
        slot: usize,
        draw: Option<&Draw>,
        mark: bool,
    ) -> Result<(), Error> {
        if self.in_flight(mem) {
            return Err(Error::Busy);
        }
        let old = *self.slots.get(slot).ok_or(Error::BadSlot)?;
        if draw.is_some_and(|d| {
            d.depth.is_some_and(|dp| dp.mode > depth::ALWAYS)
                || d.alpha.is_some_and(|a| a.func > depth::ALWAYS)
        }) {
            return Err(Error::Unsupported);
        }
        let new = match draw {
            None => Slot::default(),
            Some(d) => {
                let (words, n, kind) = self.object_words(d);
                let tiles = draw_tiles(d, self.cols, self.rows);
                let s = Slot {
                    kind,
                    tiles,
                    hash: hash(&words[..n], tiles),
                    cost: quad_cost(texels16(d), d.blend.is_some()).min(255) as u8,
                };
                if s.kind == old.kind && s.hash == old.hash {
                    return Ok(());
                }
                // A quad touching no tile is never listed: its words wait
                // until it is set where it shows (R78 item 4; its hash
                // holds its tiles, so that set writes them).
                if !tiles.is_empty() {
                    let at = self.params.at + SLOTS_AT + slot as u32 * SLOT_BYTES;
                    mem.store(at as usize, &words[..n]);
                    self.mem_words += n as u32;
                }
                s
            }
        };
        if new.kind == Kind::Empty && old.kind == Kind::Empty {
            return Ok(());
        }
        self.touched = true;
        if new.kind != old.kind {
            // Lists naming this slot have the wrong strip pointers now.
            self.forget_lists_with(1 << slot);
        } else if new.cost != old.cost {
            // The lists naming it keep their words; their cost changes.
            for l in &mut self.lists[..self.nlists] {
                if l.mask & 1 << slot != 0 {
                    l.cost = l.cost - u16::from(old.cost) + u16::from(new.cost);
                }
            }
            self.sums = None;
        }
        if mark {
            self.dirty.add_rect(old.tiles, self.cols);
            self.dirty.add_rect(new.tiles, self.cols);
        }
        if old.tiles != new.tiles || old.kind != new.kind {
            self.lists_changed.add_rect(old.tiles, self.cols);
            self.lists_changed.add_rect(new.tiles, self.cols);
        }
        self.slots[slot] = new;
        Ok(())
    }

    /// Where slot `slot`'s object words sit in 2700G memory (as [`Self::set`]
    /// stores them), for device tests that change a word the renderer
    /// doesn't build yet (`rp-gpubench`'s texture-word probes) between a
    /// set and a render; `None` for no such slot.
    #[must_use]
    pub fn slot_words_at(&self, slot: usize) -> Option<u32> {
        (slot < MAX_SLOTS).then(|| self.params.at + SLOTS_AT + slot as u32 * SLOT_BYTES)
    }

    /// Marks pixels `[x, x + w)` x `[y, y + h)` to be rendered again (after
    /// something else drew there).
    pub fn invalidate(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let r = TileRect::of_pixels(x, y, x + w, y + h, self.cols, self.rows);
        self.dirty.add_rect(r, self.cols);
        self.touched = true;
    }

    /// Marks `tiles` (numbered in this target's own grid) to be rendered
    /// again.
    pub fn invalidate_tiles(&mut self, tiles: &Tiles) {
        self.dirty.add_all(tiles);
        self.touched = true;
    }

    /// Tile selection (R414, `docs/design/list-3d-compose.md`): with
    /// `Some(allow)`, a tile of kind `k` ([`Self::set_kind`]) lists only
    /// the quads that touch it **and** are in `allow[k]` (bit `s` slot
    /// `s`), so whole-target objects can be layered differently tile by
    /// tile (the region array and lists are ours: ADR-0026 D1 A); `None`
    /// lists every quad that touches a tile (the default). Marks nothing:
    /// the caller invalidates the tiles whose lists change.
    pub fn set_select(&mut self, allow: Option<[u64; KINDS]>) {
        if self.select != allow {
            // Any tile may list other quads now.
            (self.regions_full, self.sums) = (None, None);
            self.touched = true;
        }
        self.select = allow;
    }

    /// Tile `(x, y)`'s kind (0 to 3; see [`Self::set_select`]). Marks
    /// nothing. Tiles outside the grid are ignored.
    pub fn set_kind(&mut self, x: u32, y: u32, kind: u8) {
        if x < self.cols && y < self.rows {
            let k = (y * self.cols + x) as usize;
            let was = self.kind_of(k) as u8;
            for (b, plane) in self.kinds.iter_mut().enumerate() {
                if (was ^ kind) >> b & 1 != 0 {
                    plane.flip(k);
                    self.lists_changed.add(k);
                    self.touched = true;
                }
            }
        }
    }

    /// Row `y`'s kinds at once, a bit a tile from the left: bit 0 of each
    /// tile's kind, then bit 1 ([`Self::set_kind`] of every tile of a row 64
    /// wide at most; a wider grid's others keep theirs).
    pub fn set_kind_row(&mut self, y: u32, kinds: [u64; 2]) {
        if y >= self.rows {
            return;
        }
        for (plane, v) in self.kinds.iter_mut().zip(kinds) {
            let had = plane.row(y, self.cols);
            let v = v & (u64::MAX >> (64 - self.cols.min(64)));
            if had != v {
                plane.flip_row(y, self.cols, had ^ v);
                self.lists_changed.add_row(y, self.cols, had ^ v);
                self.touched = true;
            }
        }
    }

    /// Tile `k`'s kind (row order).
    fn kind_of(&self, k: usize) -> usize {
        usize::from(self.kinds[0].has(k)) | usize::from(self.kinds[1].has(k)) << 1
    }

    /// Marks every tile to be rendered again.
    pub fn invalidate_all(&mut self) {
        self.dirty.add_first((self.cols * self.rows) as usize);
        self.touched = true;
    }

    /// The next render starts clean: the core reset, its parameter memory
    /// manager set up again and every register written, none taken from
    /// the shadow (`rp-gpubench` run GC2's rule 5: no state carried from
    /// one clock setting into the next).
    pub fn start_clean(&mut self) {
        self.ready = false;
    }

    /// Tiles the next render into the last target would cover.
    #[must_use]
    pub fn dirty(&self) -> u32 {
        self.dirty.count()
    }

    /// The parameter memory moved to `to`: its slots' and background's
    /// words copied (the lists, relative to its start, are written again
    /// as needed), the core to be set up again over it.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn move_params<M: LocalMem>(&mut self, mem: &mut M, to: Region) {
        for w in 0..ARENA_AT / 4 {
            let v = mem.load((self.params.at + 4 * w) as usize).unwrap_or(0);
            mem.store((to.at + 4 * w) as usize, &[v]);
        }
        mem.sync();
        self.params = to;
        self.forget_lists();
        self.ready = false;
        self.targets = [None; 2];
        self.spills += 1;
    }

    /// Draws a full-screen quad of the background's colour under the scene
    /// in every tile it renders (R118,
    /// `docs/research/sheets/r118-flat-frame-sdram.md`): at divide 1
    /// (143.00 / 1 on the X51v) a tile with little to draw, rendered into
    /// SDRAM, comes out with wrong pixels in its last rows. This quad (the
    /// same object a full-screen [`Draw::rect`] in a slot is) cured all four
    /// game frames, 0 of 100 flat renders (gpubench-0230); the background
    /// listed twice didn't quite (2 of 100, gpubench-0231). The picture is
    /// the same; it costs ~0.1-1.1 ms a frame there. Only with a background.
    /// Changing it rewrites the lists but redraws nothing (the picture is
    /// the same, so a tile drawn without it needn't be drawn again; the
    /// graphics service switches it per render target). Refused while a
    /// render is in flight.
    pub fn set_underlay(&mut self, on: bool) -> Result<(), Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        if on != self.underlay {
            self.underlay = on;
            (self.bg_stale, self.touched) = (true, true);
            self.forget_lists();
        }
        Ok(())
    }

    /// Whether the underlay is drawn ([`Self::set_underlay`]).
    #[must_use]
    pub const fn underlay(&self) -> bool {
        self.underlay
    }

    /// Blends a full-screen quad of alpha 0 over the scene in every tile it
    /// renders (R121, `docs/research/sheets/r121-divide1-display-on.md`;
    /// the owner's pick 2026-10-30 over R120's speed switch): at divide 1
    /// (143.00 / 1 on the X51v) with the display scanning out, a render
    /// into SDRAM still misses a pixel of a tile's last row now and then
    /// with the underlay alone (2 of 100 light frames, gpubench-0238); this
    /// quad (the same object as a full-screen [`Draw::rect`] of
    /// `Paint::Flat(0)` drawn [`Draw::over`] in the last slot) paces the
    /// tile's write-out, and with the underlay every render was right: 0 of
    /// 400 (gpubench-0239), 0 of 32,592 in an hour (gpubench-0241), each
    /// light frame ~8.7 ms where the divide-2 switch took 9.2-11.3. The
    /// picture is the same (alpha 0 leaves every pixel as it was). Unlike
    /// the underlay it is drawn without a background too. Changing it
    /// rewrites the lists but redraws nothing: a render that changes no
    /// tile draws none. Refused while a render is in flight.
    pub fn set_overlay(&mut self, on: bool) -> Result<(), Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        if on != self.overlay {
            self.overlay = on;
            (self.bg_stale, self.touched) = (true, true);
            self.forget_lists();
        }
        Ok(())
    }

    /// Whether the overlay is drawn ([`Self::set_overlay`]).
    #[must_use]
    pub const fn overlay(&self) -> bool {
        self.overlay
    }

    /// Where the parameter memory moves if a frame's lists outgrow it
    /// (see [`Self::spills`]): set once, used once. A region too small to
    /// hold the renderer's own objects is refused (`BadTarget`).
    pub fn set_spill(&mut self, to: Option<Region>) -> Result<(), Error> {
        if to.is_some_and(|r| {
            r.size < ARENA_AT + 4 * LIST_MAX as u32
                || r.at as usize + r.size as usize > m3::PM_REACH
        }) {
            return Err(Error::BadTarget);
        }
        self.spill = to;
        Ok(())
    }

    /// Times the parameter memory moved to the spill region.
    #[must_use]
    pub const fn spills(&self) -> u32 {
        self.spills
    }

    /// Where the parameter memory is now.
    #[must_use]
    pub const fn params(&self) -> Region {
        self.params
    }

    fn forget_lists(&mut self) {
        self.nlists = 0;
        self.last = 0;
        self.arena = ARENA_AT;
        self.buckets = [NO_LIST; BUCKETS];
        self.hand = 0;
        // Lists come back at other places: every region entry with them.
        (self.regions_full, self.sums) = (None, None);
    }

    fn forget_lists_with(&mut self, bit: u64) {
        let mut k = 0;
        for i in 0..self.nlists {
            if self.lists[i].mask & bit == 0 {
                self.lists[k] = self.lists[i];
                k += 1;
            }
        }
        self.nlists = k;
        self.last = 0;
        self.sums = None;
        // The lists kept stay where they are (their tiles' entries hold);
        // the chains are rebuilt for their new places in the cache.
        self.buckets = [NO_LIST; BUCKETS];
        for i in 0..k {
            let b = bucket(self.lists[i].mask);
            self.lists[i].next = self.buckets[b];
            self.buckets[b] = i as u8;
        }
    }

    /// Halves the write-out from the next render on (`0x644` bits 0 and
    /// 1, runs T2 and T3): each 2 x 2 block of rendered pixels stored as
    /// its average, the target's rows and columns half the renderer's
    /// (its stride the halved picture's). A carousel face's half picture
    /// (SPB-3d): the page drawn 1:1, a quarter written, no CPU work.
    pub fn set_halve(&mut self, on: bool) {
        self.halve = on;
    }

    /// Starts rendering the changed tiles into `target` (with the changes
    /// that picture missed while another was rendered: double buffering).
    /// Returns the time to [`Self::poll`] at, or `None` if nothing changed.
    pub fn render<B: RegisterBus, M: LocalMem, C: Clock>(
        &mut self,
        bus: &mut B,
        mem: &mut M,
        clock: &mut C,
        target: Target,
    ) -> Result<Option<u32>, Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        self.staged = None;
        match self.stage(bus, mem, clock, target)? {
            Some(s) => Ok(Some(self.start(bus, clock, s))),
            None => Ok(None),
        }
    }

    /// [`Self::render`]'s first half alone: the region array and the lists
    /// for `target` written now and the core not started, so the CPU can
    /// write them while the core renders another renderer's frame
    /// (`rp-gpubench` run GC2CP: frame N's conversion overlapped with frame
    /// N + 1's lists); [`Self::start_prepared`] starts it. Nothing may be
    /// [`Self::set`] between the two. True if there is something to render.
    /// Refused (`Busy`) while this renderer has a render in flight, unless
    /// `mem` keeps its stores back until that ends ([`LocalMem::hold`],
    /// R824: the next frame's lists made beside the render, its memory not
    /// touched), or the core needs setting up (a reset, which would end the
    /// frame in flight).
    pub fn prepare<B: RegisterBus, M: LocalMem, C: Clock>(
        &mut self,
        bus: &mut B,
        mem: &mut M,
        clock: &mut C,
        target: Target,
    ) -> Result<bool, Error> {
        if self.in_flight(mem) || !self.ready || self.pending.is_some() && self.irq_stale {
            return Err(Error::Busy);
        }
        self.staged = self.stage(bus, mem, clock, target)?;
        self.touched = false;
        Ok(self.staged.is_some())
    }

    /// Whether [`Self::prepare`] made a frame for `target` and nothing it
    /// is made of has changed since: [`Self::start_prepared`] starts it.
    #[must_use]
    pub fn still_prepared(&self, target: &Target) -> bool {
        self.ready
            && !self.touched
            && self
                .staged
                .as_ref()
                .is_some_and(|s| s.addr == target.addr())
    }

    /// The predicted time of what [`Self::prepare`] made, us.
    #[must_use]
    pub fn prepared_us(&self) -> Option<u32> {
        self.staged.as_ref().map(|s| predict_us(s.tiles, s.cost))
    }

    /// Whether words kept while a render ran were lost since the last call
    /// (more than their room): every object has been forgotten and is to be
    /// set again.
    pub fn take_lost(&mut self) -> bool {
        core::mem::take(&mut self.lost)
    }

    /// A render is in flight and its memory would be written.
    fn in_flight<M: LocalMem>(&self, mem: &M) -> bool {
        self.pending.is_some() && !mem.holding()
    }

    /// The render over: the words kept back meanwhile stored.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn land<M: LocalMem>(&mut self, mem: &mut M) {
        if !mem.release() {
            self.slots = [Slot::default(); MAX_SLOTS];
            self.forget_lists();
            self.invalidate_all();
            self.staged = None;
            (self.bg_stale, self.lost) = (true, true);
        }
    }

    /// Starts what [`Self::prepare`] wrote: the start table's registers and
    /// the start. Returns the time to [`Self::poll`] at, or `None` if nothing
    /// was prepared.
    pub fn start_prepared<B: RegisterBus, C: Clock>(
        &mut self,
        bus: &mut B,
        clock: &mut C,
    ) -> Result<Option<u32>, Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        Ok(self.staged.take().map(|s| self.start(bus, clock, s)))
    }

    /// Another renderer started frames on the core since this one's last,
    /// and the core wasn't reset: only the start table's registers (the
    /// region array, the parameter memory, the target) are no longer this
    /// renderer's, so its next start writes them all again, with no reset
    /// and no memory manager set-up (the ~4.6 ms of [`Self::core_taken`]).
    /// Its lists must lie in their own parameter memory. Whether that is
    /// enough on the X51v (the memory manager is left as the last set-up
    /// wrote it) is what `rp-gpubench` run GC2CP measures, every picture
    /// checked; the OS keeps one renderer on the core (ADR-0026 point 5).
    pub fn registers_taken(&mut self) {
        self.shadow.forget();
    }

    /// The region array and the lists for `target`, the core set up first
    /// if it needs it: what a render starts, or `None` if nothing changed.
    fn stage<B: RegisterBus, M: LocalMem, C: Clock>(
        &mut self,
        bus: &mut B,
        mem: &mut M,
        clock: &mut C,
        target: Target,
    ) -> Result<Option<Staged>, Error> {
        let pic = target.picture;
        // Halved, the picture's rows hold half its width (its size the
        // rendered one's).
        let row_px = u32::from(pic.w) >> u32::from(self.halve);
        if u32::from(target.x) + u32::from(self.w) > u32::from(pic.w)
            || u32::from(target.y) + u32::from(self.h) > u32::from(pic.h)
            || pic.stride < row_px * pic.format.bytes()
            || !pic.stride.is_multiple_of(4)
            || !pic.at.is_multiple_of(4)
            || !target.addr().is_multiple_of(2)
        {
            return Err(Error::BadTarget);
        }
        let addr = target.addr();
        let mut todo = self.dirty.clone();
        let same = self.targets[0] == Some(addr);
        if !same {
            if self.targets[1] == Some(addr) {
                todo.add_all(&self.other);
            } else {
                todo.add_first((self.cols * self.rows) as usize);
            }
        }
        if todo.is_empty() {
            return Ok(None);
        }

        let now = clock.now_us();
        // (a render in flight: the clock is on, the core set up)
        if self.pending.is_none() && self.gate.work(bus, now) {
            clock.delay_us(1_000);
            match self.clock_policy {
                ClockPolicy::SetUpAgain => self.ready = false,
                ClockPolicy::RewriteRegisters => self.shadow.forget(),
                ClockPolicy::KeepAll => {}
            }
        }
        if !self.ready {
            self.bring_up(bus, mem, clock)?;
        }
        if self.bg_stale {
            self.write_background(mem);
        }
        if self.irq_stale {
            self.write_irq_enables(bus);
        }
        if self.arena - ARENA_AT > (self.params.size - ARENA_AT) / 2 {
            // Lists are referenced only by the frame being built: reclaim
            // them all between frames before space runs short.
            self.forget_lists();
        }
        let (tiles, quads, cost, lists) = match self.write_regions(mem, &todo) {
            Some(r) => r,
            None => {
                self.forget_lists();
                match self.write_regions(mem, &todo) {
                    Some(r) => r,
                    None => {
                        // Too many lists for this parameter memory even
                        // reclaimed: moved to the spill region once (the
                        // core set up again there), and the frame tried
                        // again whole.
                        // (never beside a render: it resets the core)
                        if self.pending.is_some() {
                            return Err(Error::Busy);
                        }
                        let to = self.spill.take().ok_or(Error::TooComplex)?;
                        self.move_params(mem, to);
                        self.bring_up(bus, mem, clock)?;
                        self.write_background(mem);
                        todo.add_first((self.cols * self.rows) as usize);
                        self.write_regions(mem, &todo).ok_or(Error::TooComplex)?
                    }
                }
            }
        };
        mem.sync();
        Ok(Some(Staged {
            pic,
            addr,
            same,
            tiles,
            quads,
            cost,
            lists,
        }))
    }

    /// Starts what [`Self::stage`] wrote (the start table and the start),
    /// then notes which tiles each picture has. Returns the time to poll at.
    fn start<B: RegisterBus, C: Clock>(&mut self, bus: &mut B, clock: &mut C, s: Staged) -> u32 {
        let writes0 = self.shadow.writes;
        let t = m3::start_table(
            self.regions,
            self.params.at,
            u32::from(s.pic.w),
            u32::from(s.pic.h),
            s.pic.stride,
        );
        for &(off, v) in &t[..14] {
            let v = match off {
                0x650 => s.pic.format.code(),
                0x644 if self.halve => 3,
                _ => v,
            };
            self.shadow.write(bus, off, v);
        }
        self.shadow.write(bus, 0x65C, s.addr);
        self.shadow.write(bus, m3::START, 1);

        let predicted = predict_us(s.tiles, s.cost);
        // The first look at 7/8 of the learned time, then a step of 1/64 of
        // it: the end seen within ~2% of it, ~9 status reads a frame.
        let expect = (u64::from(predicted) * u64::from(self.pace) / 256) as u32;
        let start = clock.now_us();
        self.pending = Some(Pending {
            start,
            wait: expect - expect / 8,
            step: (expect / 64).max(PACE_STEP_MIN),
            // Generous: lists with many quads take longer a tile than
            // version 19's one object (to measure).
            deadline: predicted.saturating_mul(4).saturating_add(20_000),
            seen: None,
            stats: FrameStats {
                tiles: s.tiles,
                quads: s.quads,
                lists: s.lists,
                mem_words: core::mem::take(&mut self.mem_words),
                reg_writes: self.shadow.writes - writes0,
                predicted_us: predicted,
                done_us: 0,
                running_us: 0,
            },
        });
        if s.same {
            self.other.add_all(&self.dirty);
        } else {
            self.other = self.dirty.clone();
            self.targets = [Some(s.addr), self.targets[0]];
        }
        self.dirty.clear();
        start.wrapping_add(expect - expect / 8)
    }

    /// Checks on the render in flight: reads the status once if its
    /// predicted time has come.
    pub fn poll<B: RegisterBus, M: LocalMem, C: Clock>(
        &mut self,
        bus: &mut B,
        mem: &mut M,
        clock: &mut C,
    ) -> Poll {
        let Some(mut p) = self.pending else {
            return Poll::Idle;
        };
        let now = clock.now_us();
        let gone = now.wrapping_sub(p.start);
        if gone < p.wait {
            return Poll::Wait(p.start.wrapping_add(p.wait));
        }
        if bus.read32(MBX + reg::STATUS) & m3::RENDER_DONE != 0 {
            bus.write32(MBX + reg::CLEAR, m3::RENDER_DONE);
            self.pending = None;
            self.land(mem);
            // (when it was seen done, not when this look came)
            let gone = p.seen.unwrap_or(gone);
            p.stats.done_us = gone;
            self.learn_pace(&p, gone);
            return Poll::Done(p.stats);
        }
        if gone >= p.deadline {
            self.pending = None;
            self.ready = false;
            self.targets = [None; 2];
            self.regions_full = None;
            self.invalidate_all();
            // Stop the hung core now: the 3D clock cycled first (a reset
            // alone left a TA hang hung: audit C53, rp-glesfeat M2); a
            // failure here is retried by the next render's set-up.
            rp_drv_mbx_display::clock::cycle_3d(bus, |us| clock.delay_us(us));
            // (the objects kept back meanwhile are this renderer's still;
            // a frame made ready isn't: the array is written again)
            self.land(mem);
            self.staged = None;
            let _ = self.bring_up(bus, mem, clock);
            return Poll::Recovered;
        }
        // Not yet: look again a step later (a status read is one bus read;
        // a coarse step wastes the GPU's time). Still running now: the
        // render's lower bound (C92).
        if let Some(q) = self.pending.as_mut() {
            q.stats.running_us = gone;
        }
        Poll::Wait(now.wrapping_add(p.step))
    }

    /// A look at the render in flight by a caller at work past the time
    /// [`Self::poll`] asked for (R824: the next frame made meanwhile): one
    /// status read once it is due, what it saw kept for the poll, which
    /// alone ends it. Without it a render's end was as late as the work,
    /// and the plan of the next starts with it.
    pub fn glance<B: RegisterBus, C: Clock>(&mut self, bus: &mut B, clock: &mut C) {
        let Some(p) = self.pending.as_mut().filter(|p| p.seen.is_none()) else {
            return;
        };
        let gone = clock.now_us().wrapping_sub(p.start);
        if gone < p.wait {
            return;
        }
        if bus.read32(MBX + reg::STATUS) & m3::RENDER_DONE != 0 {
            p.seen = Some(gone);
        } else {
            p.stats.running_us = gone;
        }
    }

    /// The pace learned from a render seen done `gone` us after its start:
    /// its time against [`predict_us`]'s, x 256. The prediction was fitted
    /// at Windows Mobile's clock; at divide 1 the core takes half or less of
    /// it (`rp-gpubench` GC2CP: every frame waited to the prediction, the
    /// same at 74.75 / 1 and 143.00 / 1). Seen done at the first look, the
    /// render ended some time before it, unknown how long: the pace drops
    /// a quarter below what was seen, so a faster clock is caught up with in
    /// a few frames; seen later, it is known to a step and averaged in.
    fn learn_pace(&mut self, p: &Pending, gone: u32) {
        let predicted = u64::from(p.stats.predicted_us.max(1));
        let seen = (u64::from(gone) * 256 / predicted) as u32;
        self.pace = if gone <= p.wait {
            seen * 3 / 4
        } else if seen < self.pace {
            seen
        } else {
            (3 * self.pace + seen) / 4
        }
        .clamp(PACE_MIN, PACE_MAX);
    }

    /// When idle: the 3D clock off once [`CLOCK_IDLE_US`] has passed since
    /// the last render. True if it switched off now.
    pub fn idle<B: RegisterBus>(&mut self, bus: &mut B, now_us: u32) -> bool {
        self.pending.is_none() && self.gate.idle(bus, now_us)
    }

    /// When [`Self::idle`] wants to be called (for a tickless timer).
    #[must_use]
    pub fn idle_due(&self) -> Option<u32> {
        self.gate.due()
    }

    /// Resets the core and sets its parameter memory manager up (Dell's
    /// sequence, `rp-mbx3d` versions 3-23), render done enabled.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn bring_up<B: RegisterBus, M: LocalMem, C: Clock>(
        &mut self,
        bus: &mut B,
        mem: &mut M,
        clock: &mut C,
    ) -> Result<(), Error> {
        self.ready = false;
        reset_core(bus, |us| clock.delay_us(us));
        self.resets += 1;
        self.shadow.forget();
        let zeros = [0u32; 64];
        for k in 0..self.pm_table.size / 256 {
            mem.store((self.pm_table.at + 256 * k) as usize, &zeros);
        }
        self.mem_words += self.pm_table.size / 4;
        mem.sync();
        let en = bus.read32(MBX + reg::ENABLE);
        bus.write32(MBX + reg::ENABLE, en | m3::PM_READY | m3::RENDER_DONE);
        bus.write32(MBX + reg::CLEAR, m3::PM_READY | m3::RENDER_DONE);
        for (off, v) in m3::pm_init_table(self.params.at, self.params.size, self.pm_table.at) {
            self.shadow.write(bus, off, v);
        }
        let t0 = clock.now_us();
        let ok = loop {
            if bus.read32(MBX + reg::STATUS) & m3::PM_READY != 0 {
                break true;
            }
            if clock.now_us().wrapping_sub(t0) > 100_000 {
                break false;
            }
            clock.delay_us(20);
        };
        bus.write32(MBX + reg::CLEAR, m3::PM_READY);
        bus.write32(MBX + reg::ENABLE, en | m3::RENDER_DONE);
        self.write_irq_enables(bus);
        self.ready = ok;
        if ok { Ok(()) } else { Err(Error::NoCore) }
    }

    /// `0x130` bit 15 (the MBX core's master enable) and `MINTENABLE`
    /// as Dell writes it (`0x800F`: bit 15 the master, bit 2 the MBX core,
    /// bits 0, 1, 3 the display's) when interrupts are on; bit 15 off when
    /// not (render done still sets the status bit).
    fn write_irq_enables<B: RegisterBus>(&mut self, bus: &mut B) {
        let en = bus.read32(MBX + reg::ENABLE);
        if self.irq {
            bus.write32(MBX + reg::ENABLE, en | IRQ_MASTER | m3::RENDER_DONE);
            bus.write32(MINTENABLE, MINTENABLE_DELL);
        } else {
            bus.write32(MBX + reg::ENABLE, en & !IRQ_MASTER);
        }
        self.irq_stale = false;
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn write_background<M: LocalMem>(&mut self, mem: &mut M) {
        if let Some(c) = self.background {
            // One triangle reaching twice the target's size covers it.
            let (w, h) = (i32::from(self.w) * 2, i32::from(self.h) * 2);
            let f = |v: i32| f32::from_bits(fixed::f32_bits(v, 0));
            let v = [(0, 0), (w, 0), (0, h)].map(|(x, y)| m3::Vertex {
                x: f(x),
                y: f(y),
                z: f(0),
                rhw: f(1),
                argb: c,
            });
            // It writes depth (z 0, the farthest): a tile's depth isn't
            // cleared by `0x6DC = 0` (rp-mbx3d-api run 1: "greater" failed
            // where nothing had written depth; version 23's background
            // wrote it and passed).
            let tsp = m3::depth_test(m3::TSP_DELL, depth::ALWAYS, true);
            let words = m3::triangle(m3::ISP_ALWAYS, tsp, &v);
            mem.store((self.params.at + BG_AT) as usize, &words);
            self.mem_words += words.len() as u32;
            if self.underlay {
                let d = Draw::rect(0, 0, i32::from(self.w), i32::from(self.h), Paint::Flat(c));
                let (words, n, kind) = self.object_words(&d);
                mem.store((self.params.at + UNDER_AT) as usize, &words[..n]);
                self.mem_words += n as u32;
                if kind != self.under_kind {
                    self.under_kind = kind;
                    self.forget_lists();
                }
            }
        }
        if self.overlay {
            let d = Draw::rect(0, 0, i32::from(self.w), i32::from(self.h), Paint::Flat(0)).over();
            let (words, n, kind) = self.object_words(&d);
            mem.store((self.params.at + OVER_AT) as usize, &words[..n]);
            self.mem_words += n as u32;
            if kind != self.over_kind {
                self.over_kind = kind;
                self.forget_lists();
            }
        }
        self.bg_stale = false;
    }

    /// The region array listing `todo`, each tile pointing at the list of
    /// the quads touching it. Returns (tiles, quads listed, their
    /// [`quad_cost`]s, lists written), or `None` if the lists ran out of
    /// parameter memory.
    ///
    /// Per tile (R88: ~2 us a tile on the X51v before, GC2CP): the walk
    /// gives its column and row with no division; its quads come from the
    /// row's (built once a row); its list from the cache's bucket, with its
    /// count and cost; and when every tile is listed again in the order of
    /// the last full array, a tile whose quads didn't change keeps its
    /// entry (nothing stored).
    fn write_regions<M: LocalMem>(
        &mut self,
        mem: &mut M,
        todo: &Tiles,
    ) -> Option<(u32, u32, u32, u32)> {
        let mut buf = [0u32; 64];
        // `buf` holds entries from `run` on; `n` tiles listed so far.
        let (mut nb, mut run, mut n, mut lists, mut stored) = (0usize, 0u32, 0u32, 0u32, 0u32);
        let (mut quads, mut cost) = (0, 0);
        let mut run_of = Run::NONE;
        let (cols, rows) = (self.cols, self.rows);
        let order = self.tile_order;
        let full = todo.count() == cols * rows;
        let reuse = full && self.regions_full == Some(order);
        // The last tile's entry is in `buf` (it carries the end bit).
        let mut last_in_buf = false;
        let changed = core::mem::take(&mut self.lists_changed);
        self.regions_full = None;
        if reuse
            && order == TileOrder::Rows
            && let Some(sums) = self.sums.take()
        {
            return self.relist(mem, &changed, sums);
        }
        (self.sums, self.evicted) = (None, false);
        tiles::walk(order, todo, (cols, rows), |k, x, y| {
            let (at, new, q, c) = self.list_of(mem, &mut run_of, (k, x, y))?;
            self.tile_list[k] = self.last as u8;
            quads += q;
            cost += c;
            lists += u32::from(new);
            if reuse && !new && !changed.has(k) {
                // Its entry from the last full array: the same tile at the
                // same place, the same list.
                if nb > 0 {
                    mem.store((self.regions + 4 * run) as usize, &buf[..nb]);
                    stored += nb as u32;
                    nb = 0;
                }
                n += 1;
                run = 2 * n;
                last_in_buf = false;
                return Some(());
            }
            if nb == buf.len() {
                mem.store((self.regions + 4 * run) as usize, &buf);
                stored += nb as u32;
                run += nb as u32;
                nb = 0;
            }
            let e = m3::region_entry(x, y, self.params.at + at, false);
            buf[nb] = e[0];
            buf[nb + 1] = e[1];
            nb += 2;
            n += 1;
            last_in_buf = true;
            Some(())
        })?;
        if last_in_buf {
            buf[nb - 2] |= m3::LAST_REGION;
        }
        if nb > 0 {
            mem.store((self.regions + 4 * run) as usize, &buf[..nb]);
            stored += nb as u32;
        }
        self.mem_words += stored;
        if full {
            self.regions_full = Some(order);
            self.sums = (!self.evicted).then_some((quads, cost));
        }
        Some((n, quads, cost, lists))
    }

    /// The quads on tile row `y`, a bit a slot.
    fn row_mask(&self, y: u32) -> u64 {
        let mut mask = 0;
        for (s, slot) in self.slots.iter().enumerate() {
            let t = slot.tiles;
            if slot.kind != Kind::Empty
                && !t.is_empty()
                && y >= u32::from(t.y0)
                && y < u32::from(t.y1)
            {
                mask |= 1 << s;
            }
        }
        mask
    }

    /// Those of `row` (its [`Self::row_mask`]) tile `k` at column `x` lists:
    /// the plain sum [`Self::list_of`] is held to, every tile of every test.
    #[cfg(any(test, feature = "model"))]
    fn tile_mask(&self, row: u64, x: u32, k: usize) -> u64 {
        let (mut mask, mut m) = (0u64, row);
        while m != 0 {
            let s = m.trailing_zeros() as usize;
            m &= m - 1;
            let t = self.slots[s].tiles;
            if x >= u32::from(t.x0) && x < u32::from(t.x1) {
                mask |= 1 << s;
            }
        }
        match self.select {
            Some(allow) => mask & allow[self.kind_of(k)],
            None => mask,
        }
    }

    /// Tile `k`'s list, at column `x` of row `y`, as [`Self::list_for`]
    /// gives it. `run` is the tile's neighbors' answer: which quads touch a
    /// tile changes along a row only at a quad's edge, so the quads are gone
    /// through once a run of tiles and a list is looked up once a kind in
    /// it. A textbook tiler bins each tile by itself; a moving list's few
    /// hundred changed tiles a frame cost the X51v 4.3 ms so (today-0135),
    /// the core waiting for them.
    #[inline]
    fn list_of<M: LocalMem>(
        &mut self,
        mem: &mut M,
        run: &mut Run,
        (k, x, y): (usize, u32, u32),
    ) -> Option<(u32, bool, u32, u32)> {
        if y != run.row || x < run.from || x >= run.to {
            self.run_at(run, x, y);
        }
        let kind = if self.select.is_some() {
            self.kind_of(k)
        } else {
            0
        };
        let known = run.lists[kind];
        if known != NO_LIST {
            self.last = usize::from(known);
            #[cfg(any(test, feature = "model"))]
            assert_eq!(
                self.lists[self.last].mask,
                self.tile_mask(self.row_mask(y), x, k)
            );
            let l = &self.lists[self.last];
            return Some((l.at, false, u32::from(l.quads), u32::from(l.cost)));
        }
        let mask = self.select.map_or(run.mask, |a| run.mask & a[kind]);
        #[cfg(any(test, feature = "model"))]
        assert_eq!(mask, self.tile_mask(self.row_mask(y), x, k));
        let found = self.list_for(mem, mask)?;
        if found.1 {
            // (a list written now may have taken a known one's place)
            run.lists = [NO_LIST; KINDS];
        }
        run.lists[kind] = self.last as u8;
        Some(found)
    }

    /// The run of tiles round column `x` of row `y` the same quads touch.
    #[inline(never)]
    fn run_at(&self, run: &mut Run, x: u32, y: u32) {
        if y != run.row {
            (run.row, run.row_mask) = (y, self.row_mask(y));
        }
        (run.from, run.to, run.mask) = (0, self.cols, 0);
        run.lists = [NO_LIST; KINDS];
        let mut m = run.row_mask;
        while m != 0 {
            let s = m.trailing_zeros() as usize;
            m &= m - 1;
            let t = self.slots[s].tiles;
            let (x0, x1) = (u32::from(t.x0), u32::from(t.x1));
            if x < x0 {
                run.to = run.to.min(x0);
            } else if x >= x1 {
                run.from = run.from.max(x1);
            } else {
                run.mask |= 1 << s;
                (run.from, run.to) = (run.from.max(x0), run.to.min(x1));
            }
        }
    }

    /// [`Self::write_regions`] of every tile again in row order, where the
    /// last array listed every tile too and summed to `sums`: the entries of
    /// the `changed` tiles alone, and only those now naming another list. A
    /// moving list's frame is this one (R817: its 1,860 tiles were each
    /// listed again and written to the 2700G's memory every frame, ~3.5 ms
    /// of the 9 the core waited for, and nearly all of them said the same
    /// again: the rows move in the texture, not in the lists).
    fn relist<M: LocalMem>(
        &mut self,
        mem: &mut M,
        changed: &Tiles,
        sums: (u32, u32),
    ) -> Option<(u32, u32, u32, u32)> {
        let (cols, rows) = (self.cols, self.rows);
        let n = cols * rows;
        let (mut quads, mut cost) = sums;
        let mut lists = 0;
        let mut run = Run::NONE;
        self.evicted = false;
        tiles::walk(TileOrder::Rows, changed, (cols, rows), |k, x, y| {
            let was = usize::from(self.tile_list[k]);
            let old = {
                let l = &self.lists[was];
                (u32::from(l.quads), u32::from(l.cost))
            };
            let (at, new, q, c) = self.list_of(mem, &mut run, (k, x, y))?;
            if self.evicted {
                // A place in the cache is another list's now: the tiles'
                // places may not hold, so the array is written whole.
                return None;
            }
            lists += u32::from(new);
            if self.last == was {
                return Some(());
            }
            quads = quads + q - old.0;
            cost = cost + c - old.1;
            self.tile_list[k] = self.last as u8;
            let mut e = m3::region_entry(x, y, self.params.at + at, false);
            if k as u32 == n - 1 {
                e[0] |= m3::LAST_REGION;
            }
            mem.store((self.regions + 8 * k as u32) as usize, &e);
            self.mem_words += 2;
            Some(())
        })?;
        self.regions_full = Some(TileOrder::Rows);
        self.sums = Some((quads, cost));
        Some((n, quads, cost, lists))
    }

    /// Whether the list cache holds together (tests): every cached list
    /// reached from its own bucket exactly once, every chain only its
    /// bucket's lists and ending.
    #[cfg(test)]
    fn cache_ok(&self) -> bool {
        let mut seen = [false; LISTS];
        for (b, &head) in self.buckets.iter().enumerate() {
            let mut i = head;
            let mut steps = 0;
            while i != NO_LIST {
                let k = usize::from(i);
                if k >= self.nlists || seen[k] || bucket(self.lists[k].mask) != b || steps > LISTS {
                    return false;
                }
                seen[k] = true;
                steps += 1;
                i = self.lists[k].next;
            }
        }
        seen[..self.nlists].iter().all(|&s| s)
    }

    /// The list of the quads in `mask` (after the background), in the
    /// parameter memory: reused if written before. Returns its offset,
    /// whether it was written now, its quads and their cost.
    fn list_for<M: LocalMem>(&mut self, mem: &mut M, mask: u64) -> Option<(u32, bool, u32, u32)> {
        let found = |l: &List| (l.at, false, u32::from(l.quads), u32::from(l.cost));
        // Neighbouring tiles mostly share their quads: try the last first.
        if self.last < self.nlists && self.lists[self.last].mask == mask {
            return Some(found(&self.lists[self.last]));
        }
        let b = bucket(mask);
        let mut i = self.buckets[b];
        while i != NO_LIST {
            let l = &self.lists[usize::from(i)];
            if l.mask == mask {
                self.last = usize::from(i);
                return Some(found(l));
            }
            i = l.next;
        }
        let mut w = [m3::END; LIST_MAX];
        let mut n = 0;
        if self.background.is_some() {
            w[0] = m3::STRIP_ONE_TRIANGLE | (BG_AT / 4);
            n = 1;
            if self.underlay && self.under_kind != Kind::Empty {
                let (flags, words, objs) = self.under_kind.strip();
                let base = UNDER_AT / 4;
                w[1] = flags | base;
                if objs == 2 {
                    w[2] = flags | (base + words);
                }
                n += objs as usize;
            }
        }
        let mut cost = 0u32;
        let mut m = mask;
        while m != 0 {
            let s = m.trailing_zeros();
            m &= m - 1;
            let slot = self.slots[s as usize];
            cost += u32::from(slot.cost);
            let (flags, words, objs) = slot.kind.strip();
            let base = (SLOTS_AT + s * SLOT_BYTES) / 4;
            w[n] = flags | base;
            if objs == 2 {
                w[n + 1] = flags | (base + words);
            }
            n += objs as usize;
        }
        if self.overlay && self.over_kind != Kind::Empty {
            let (flags, words, objs) = self.over_kind.strip();
            let base = OVER_AT / 4;
            w[n] = flags | base;
            if objs == 2 {
                w[n + 1] = flags | (base + words);
            }
            n += objs as usize;
            cost += quad_cost(None, true);
        }
        n += 1; // the end word
        let at = self.arena;
        if at + 4 * n as u32 > self.params.size {
            return None;
        }
        mem.store((self.params.at + at) as usize, &w[..n]);
        self.arena += 4 * n as u32;
        self.mem_words += n as u32;
        let quads = mask.count_ones();
        // A place in the cache: the next free one, or when it's full the
        // next in turn (never the one just used: the tile beside likely
        // wants it), taken out of its bucket's chain first. A list given
        // up so stays in the parameter memory (tiles listed with it this
        // frame or before keep their entries); if its quads come back it is
        // written again as new, so its tiles' entries are too.
        let i = if self.nlists < LISTS {
            self.nlists += 1;
            self.nlists - 1
        } else {
            let mut v = usize::from(self.hand) % LISTS;
            if v == self.last {
                v = (v + 1) % LISTS;
            }
            self.hand = ((v + 1) % LISTS) as u8;
            self.evicted = true;
            let old = bucket(self.lists[v].mask);
            if usize::from(self.buckets[old]) == v {
                self.buckets[old] = self.lists[v].next;
            } else {
                let mut j = usize::from(self.buckets[old]);
                while usize::from(self.lists[j].next) != v {
                    j = usize::from(self.lists[j].next);
                }
                self.lists[j].next = self.lists[v].next;
            }
            v
        };
        self.lists[i] = List {
            mask,
            at,
            cost: cost as u16,
            quads: quads as u8,
            next: self.buckets[b],
        };
        self.buckets[b] = i as u8;
        self.last = i;
        Some((at, true, quads, cost))
    }
}

#[cfg(test)]
mod tests;
