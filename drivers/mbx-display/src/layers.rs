//! The display controller's layers: the video plane, and how the planes
//! are mixed during scan-out (docs/hw/2700g.md, "Plane composition").
//!
//! Each plane has a **layer slot** (0 bottom, 1 middle, 2 top) and a
//! **blend mode** saying how it covers what lies below: opaque, with its
//! pixels' alpha, the inverse of that, or one global alpha. Behind every
//! plane is the background colour. Register layouts are from the public
//! Linux `mbxfb` definitions; their meaning is checked on the device by
//! `rp-blend`.

use rp_hal_api::{Field, RegisterBus};

use crate::filter::{self, Filter};

/// Register offsets for the layers.
pub mod reg {
    /// Video overlay clock (bit 0 enables).
    pub const VOVRCLK: usize = 0x0044;
    /// Video surface control.
    pub const VSCTRL: usize = 0x2004;
    /// Video blending base: global alpha `[31:24]`, colour key.
    pub const VBBASE: usize = 0x2024;
    /// Video stream control / start address.
    pub const VSCADR: usize = 0x2064;
    /// Video U (Cb) plane base.
    pub const VUBASE: usize = 0x2084;
    /// Video V (Cr) plane base.
    pub const VVBASE: usize = 0x20A4;
    /// Video stride / position.
    pub const VSADR: usize = 0x20C4;
    /// Hardware cursor control.
    pub const HCCTRL: usize = 0x2100;
    /// Hardware cursor size, and its layer slot in bits 30-29.
    pub const HCSIZE: usize = 0x2110;
    /// Hardware cursor position: blink 29-24, x 23-12, y 11-0.
    pub const HCPOS: usize = 0x2120;
    /// Hardware cursor plane alpha (31-24) and key.
    pub const HCBADR: usize = 0x2130;
    /// Background colour, `0x00RRGGBB`, behind every plane.
    pub const BGCOLOR: usize = 0x2174;
    /// Scaler: pitch and order control.
    pub const SPOCTRL: usize = 0x2190;
    /// Scaler: the vertical filter's two initial phases.
    pub const SVCTRL: usize = 0x2194;
    /// Scaler: the vertical filter's coefficients, five words from here.
    pub const VSCOEFF0: usize = 0x2198;
    /// Scaler: horizontal control.
    pub const SHCTRL: usize = 0x21B0;
    /// Scaler: the horizontal filter's coefficients, nine words from here.
    pub const HSCOEFF0: usize = 0x21B4;
    /// Scaler: output size.
    pub const SSSIZE: usize = 0x21D8;
}

/// Stream enable, in `GSCADR` and `VSCADR`.
pub(crate) const SCADR_STR_EN: Field = Field::bit(31);
const SCADR_COLKEY_EN: Field = Field::bit(30);
const SCADR_BLEND_M: Field = Field::new(27, 2);
const SCADR_BLEND_POS: Field = Field::new(24, 2);
const SCADR_BASE: Field = Field::new(0, 23);
const BBASE_GLALPHA: Field = Field::new(24, 8);
const VSCTRL_FMT: Field = Field::new(27, 4);
const VSCTRL_GAMMA_EN: Field = Field::bit(26);
const VSCTRL_CSC_EN: Field = Field::bit(25);
const VSCTRL_WIDTH: Field = Field::new(11, 11);
const VSCTRL_HEIGHT: Field = Field::new(0, 11);
const VUBASE_UVHALFSTR: Field = Field::bit(31);
const CBASE: Field = Field::new(0, 24);
const VSADR_STRIDE: Field = Field::new(22, 10);
const HCCTRL_CUR_EN: Field = Field::bit(31);
const HCSIZE_SLOT: Field = Field::new(29, 2);
const VOVRCLK_EN: Field = Field::bit(0);
const SPOCTRL_H_BYPASS: u32 = 1 << 31;
const SPOCTRL_V_BYPASS: u32 = 1 << 30;
/// `SPOCTRL` bit 29: the across scaler before the down scaler. An RGB
/// plane keeps its own colours through the scaler only in this order
/// (run blend-0025; down first, the reset order, exchanges red and green
/// and sticks the odd columns at `0xFF`, run blend-0024).
const SPOCTRL_H_FIRST: u32 = 1 << 29;
/// `VSCTRL` bit 22, co-sited: with [`SPOCTRL_H_FIRST`] an RGB plane's
/// colours are exact to the bit (run blend-0025, whole screen blend-0026).
const VSCTRL_COSITED: u32 = 1 << 22;
/// `SPOCTRL` bit 27, mbxfb's `SPOCTRL_VS_UR_C` (cleared by mbxfb, set by
/// Windows Mobile: `0xC8030000`, probe 2026-10-11): meaning undocumented;
/// the gate's P9 run 1 saw the video stream underrun (`DINTRS` bit 5)
/// without it when scaling down.
// inherited: iv-A10 C70, Windows Mobile (SPOCTRL 0xC8030000, probe 2026-10-11)
const SPOCTRL_VS_UR_C: u32 = 1 << 27;
/// The scaler's filter as Linux mbxfb loads it at start-up (`mbxfb_setup`:
/// `SVCTRL`'s two initial phases `1 << 10`, then `VSCOEFF0-4` and
/// `HSCOEFF0-8`, "good for scaling up; for scaling down, the application
/// has to calculate them"). Windows Mobile leaves all fifteen at 0 with the
/// scaler bypassed (`SPOCTRL` `0xC8030000`, run S1), and Dell's drivers
/// never write them (`ddi_2700g` read 2026-10-24): the gate's P9 runs
/// scaled with them at 0 and showed one flat colour. Loaded only when the
/// plane scales ([`VideoPlane::scales`]).
// inherited: iv-A10 C73, Linux mbxfb (drivers/video/fbdev/mbx/mbxfb.c, mbxfb_setup)
pub const SCALER_FILTER: [(usize, u32); 15] = [
    (reg::SVCTRL, (1 << 10) << 16 | 1 << 10),
    (reg::VSCOEFF0, 0xFF00_0100),
    (reg::VSCOEFF0 + 4, 0xFDFC_FDFE),
    (reg::VSCOEFF0 + 8, 0x170D_0500),
    (reg::VSCOEFF0 + 12, 0x3D37_2D22),
    (reg::VSCOEFF0 + 16, 0x0000_0040),
    (reg::HSCOEFF0, 0xFF01_0100),
    (reg::HSCOEFF0 + 4, 0x0000_0000),
    (reg::HSCOEFF0 + 8, 0x0201_0000),
    (reg::HSCOEFF0 + 12, 0x0102_0302),
    (reg::HSCOEFF0 + 16, 0xF9FB_FE00),
    (reg::HSCOEFF0 + 20, 0xFBF7_F6F7),
    (reg::HSCOEFF0 + 24, 0x1C11_0700),
    (reg::HSCOEFF0 + 28, 0x3E39_3127),
    (reg::HSCOEFF0 + 32, 0x0000_0040),
];

/// Scaler pitch for 1:1 (source / output in 5.11 fixed point).
const PITCH_1_TO_1: u32 = 1 << 11;
/// `VSADR`'s screen position (mbxfb's `VSADR_XSTART`/`YSTART`; as the
/// plane's place on screen **assumed** until the gate's P9 run shows it).
const VSADR_X: Field = Field::new(11, 11);
const VSADR_Y: Field = Field::new(0, 11);
/// `SPOCTRL`'s vertical filter taps (mbxfb `SPOCTRL_VORDER`: 0 one tap,
/// 1 two, 3 four) and its vertical pitch, 5.11 (`SPOCTRL_VPITCH`).
const SPOCTRL_VORDER: Field = Field::new(16, 2);
const SPOCTRL_VPITCH: Field = Field::new(0, 16);
/// `SHCTRL`'s first-phase offset (mbxfb sets `4 << 11` at start-up;
/// Windows Mobile's `0x20000000` holds the same: probe 2026-10-11) and its
/// horizontal pitch, 5.11 (`SHCTRL_HPITCH`, 15 bits). The phase `4 << 11`
/// is the hardware's own: Intel's datasheet (4.14.4) asks for the centre
/// tap, 4.000 for this filter's 8 taps.
// inherited: C70, mbxfb and Windows Mobile (SHCTRL 0x20000000)
const SHCTRL_HINITIAL: Field = Field::new(16, 16);
const SHCTRL_HPITCH: Field = Field::new(0, 15);
/// The largest ratios the scaler is driven at: 2:1 down (mbxfb has a
/// decimate bit for more, not used) and 8:1 up (the pitch then 0x100).
const MAX_DOWN: u32 = 2;
const MAX_UP: u32 = 8;

/// The video plane's scaler and place on screen: the source picture
/// (`VideoPlane`'s size) shown `out_w` x `out_h` with its top left at
/// (`x`, `y`). An output size of 0 keeps the source's in that direction;
/// [`Scale::NONE`] is 1:1 at the corner, the scaler bypassed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    /// Width on screen, pixels (0: the source's).
    pub out_w: u16,
    /// Height on screen, pixels (0: the source's).
    pub out_h: u16,
    /// Left edge on screen.
    pub x: u16,
    /// Top edge on screen.
    pub y: u16,
    /// Vertical filter taps: 1, 2 or 4.
    pub taps: u8,
    /// `SPOCTRL` bit 27 (`VS_UR_C`), as Windows Mobile sets it.
    pub ur_c: bool,
    /// The filter loaded when the plane scales.
    pub filter: ScalerFilter,
}

/// Which filter the scaler is loaded with (see [`crate::filter`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScalerFilter {
    /// mbxfb's start-up set ([`SCALER_FILTER`]): proven on the X51v up 2x
    /// and down to 1/2 and 3/4 (`p9c`, 2026-10-24).
    Mbxfb,
    /// [`Filter::fitted`] to this plane's scale (unproven until P9d).
    Fitted,
    /// A given set (P9d's proofs of the format).
    Given(Filter),
    /// [`Filter::stretched`] by `num / den` (P9e's candidates).
    Stretched(u8, u8),
    /// [`Filter::designed`] for this plane's scale (unproven until P9e).
    Designed,
}

impl Scale {
    /// The source's own size at the top left.
    pub const NONE: Self = Self {
        out_w: 0,
        out_h: 0,
        x: 0,
        y: 0,
        taps: 1,
        ur_c: false,
        filter: ScalerFilter::Mbxfb,
    };
}

/// A layer slot: which plane covers which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// Slot 0, drawn first, over the background colour.
    Bottom = 0,
    /// Slot 1.
    Middle = 1,
    /// Slot 2, drawn last.
    Top = 2,
}

/// How a plane covers what lies below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    /// Fully covers it.
    Opaque,
    /// Each pixel's alpha (ARGB formats; others count as opaque).
    PixelAlpha,
    /// One minus each pixel's alpha.
    InverseAlpha,
    /// One alpha for the whole plane, 0 (invisible) to 255 (opaque).
    Global(u8),
}

impl Blend {
    const fn mode(self) -> u32 {
        match self {
            Self::Opaque => 0,
            Self::InverseAlpha => 1,
            Self::Global(_) => 2,
            Self::PixelAlpha => 3,
        }
    }

    const fn global(self) -> u32 {
        match self {
            Self::Global(a) => a as u32,
            _ => 0xFF,
        }
    }
}

/// A plane's place in the mix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer {
    /// Where it sits.
    pub slot: Slot,
    /// How it covers what's below.
    pub blend: Blend,
}

impl Layer {
    /// Opaque, at the bottom: how a lone graphics plane is shown.
    pub const SOLO: Self = Self {
        slot: Slot::Bottom,
        blend: Blend::Opaque,
    };

    /// `xSCADR` with this layer's slot and mode, colour keying off.
    #[must_use]
    pub const fn scadr(self, scadr: u32) -> u32 {
        let v = SCADR_BLEND_M.insert(scadr, self.blend.mode());
        let v = SCADR_BLEND_POS.insert(v, self.slot as u32);
        SCADR_COLKEY_EN.insert(v, 0)
    }

    /// `xBBASE` with this layer's global alpha (the colour key kept).
    #[must_use]
    pub const fn bbase(self, bbase: u32) -> u32 {
        BBASE_GLALPHA.insert(bbase, self.blend.global())
    }
}

/// Video plane pixel formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoFormat {
    /// Packed 4:2:2, bytes U Y0 V Y1 ("UYVY"): 2 bytes a pixel.
    Uyvy,
    /// Planar 4:2:0: a Y plane, then U and V planes of half width and half
    /// height ("YV12"/"I420", what JPEG decodes to): 1.5 bytes a pixel.
    Yuv420,
    /// RGB565, 2 bytes a pixel: the graphics plane's format on the video
    /// plane (`VSCTRL` code 7, the colour-space conversion off), shown
    /// exactly on the X51v (`rp-gpubench` run D, 2026-10-19). A 3D target
    /// shown through the scaler without the graphics plane's reads.
    Rgb565,
    /// ARGB8888, 4 bytes a pixel (`VSCTRL` code 8, conversion off): read
    /// as ARGB8888 on the X51v (run D, 2026-10-19). With
    /// [`Blend::PixelAlpha`] the Weather page layer of ADR-0034 C4 as
    /// changed (L2); its per-pixel alpha on this plane is the sheet's M1
    /// (`docs/research/sheets/weather-gpu-movement.md`), unproven until it.
    Argb8888,
    /// ARGB4444, 2 bytes a pixel (`VSCTRL` code 4, conversion off): read as
    /// ARGB4444 by run D; the page layer's half-memory depth (V3, open).
    Argb4444,
    /// An RGB picture for the scaler's exact 2x, 4 bytes a pixel
    /// (`VSCTRL` code 8, as [`Self::Argb8888`]): red, green and blue in
    /// their ARGB8888 places and **green again in the top byte**
    /// ([`grgb`] packs a pixel). The across scaler reads an RGB row as
    /// two places a pixel, the pixel's green and its top byte, and shows
    /// the top byte as the green of the output column between two source
    /// pixels (runs blend-0028 and blend-0029: RGB565, whose top place
    /// reads `0xFF`, shows `0xFF` green there; with green in the top byte
    /// all 16 pixels read right on two cards with no under/overrun). Not
    /// a blended layer: its top byte is not an alpha. Scaled, it is shown
    /// only at exactly twice its width and height
    /// ([`VideoPlane::registers_scaled`]), under mbxfb's table
    /// ([`VideoPlane::scale_to`] picks it: run blend-0030 read all 16
    /// pixels of a green ramp right under it, and the 2x table fitted for
    /// video a quarter pixel and 3 of 255 off on every other line).
    Grgb8888,
}

/// One [`VideoFormat::Grgb8888`] pixel: `r`, `g`, `b` in their ARGB8888
/// places and, in the top byte, the green of the output column the 2x
/// scaler puts between this pixel and the next: the mean of `g` and
/// `g_next` (the next pixel's green; the row's last pixel passes its
/// own). Red and blue the scaler interpolates itself (run blend-0029:
/// 12.0, 12.5, 13.0, 13.5 across four output columns); the mean gives
/// green the same line: run blend-0030 put a green ramp (`C0`, `D0`
/// at source columns 12 and 13) through this packing and read `C0 C8 D0
/// D8` on all 16 pixels; the pixel's own green there read `C0 C0 D0
/// D0`, the next pixel's `C0 D0 D0 E0`, so the between column is this
/// pixel's top byte.
#[must_use]
pub const fn grgb(r: u8, g: u8, b: u8, g_next: u8) -> u32 {
    let between = (g as u32 + g_next as u32).div_ceil(2);
    between << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// The video plane: shown under (or over) the graphics plane, in YUV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoPlane {
    /// Pixel format.
    pub format: VideoFormat,
    /// Width in pixels (even).
    pub width: u16,
    /// Height in pixels (even).
    pub height: u16,
    /// Start of the (Y or packed) plane in 2700G memory, 16-byte aligned.
    pub offset: usize,
    /// Bytes per line of that plane, a multiple of 32 for 4:2:0 (so the
    /// chroma planes, at half the stride, stay 16-byte aligned).
    pub stride: usize,
    /// Start of the U plane (4:2:0 only), 8-byte aligned.
    pub u_offset: usize,
    /// Start of the V plane (4:2:0 only), 8-byte aligned.
    pub v_offset: usize,
}

impl VideoPlane {
    /// A `width` × `height` plane at `offset`, tightly packed, the chroma
    /// planes (4:2:0) right after the Y plane.
    #[must_use]
    pub const fn new(format: VideoFormat, width: u16, height: u16, offset: usize) -> Self {
        let (stride, u_offset, v_offset) = match format {
            VideoFormat::Uyvy | VideoFormat::Rgb565 | VideoFormat::Argb4444 => {
                ((width as usize * 2).div_ceil(16) * 16, 0, 0)
            }
            VideoFormat::Argb8888 | VideoFormat::Grgb8888 => {
                ((width as usize * 4).div_ceil(16) * 16, 0, 0)
            }
            VideoFormat::Yuv420 => {
                let stride = (width as usize).div_ceil(32) * 32;
                let u = offset + stride * height as usize;
                (stride, u, u + stride / 2 * (height as usize / 2))
            }
        };
        Self {
            format,
            width,
            height,
            offset,
            stride,
            u_offset,
            v_offset,
        }
    }

    /// Bytes of 2700G memory it covers, from `offset`.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        match self.format {
            VideoFormat::Uyvy
            | VideoFormat::Rgb565
            | VideoFormat::Argb8888
            | VideoFormat::Grgb8888
            | VideoFormat::Argb4444 => self.stride * self.height as usize,
            VideoFormat::Yuv420 => {
                self.v_offset + self.stride / 2 * (self.height as usize / 2) - self.offset
            }
        }
    }

    /// The video registers as `(offset, value)` pairs in a safe programming
    /// order: the chroma bases before `VSCTRL` (mbxfb: switching to a planar
    /// format with them unset hangs the chip), the scaler set to 1:1, the
    /// stream enable last. `gamma` keeps the gamma bit Windows Mobile set.
    ///
    /// # Panics
    /// If the layout isn't aligned as documented on the fields, or a size is
    /// out of range for the hardware fields.
    #[must_use]
    pub fn registers(&self, layer: Layer, gamma: bool) -> [(usize, u32); 9] {
        self.registers_scaled(layer, gamma, Scale::NONE)
    }

    /// Whether `scale` makes the scaler change the picture's size (either
    /// direction), so its filter ([`SCALER_FILTER`]) is in use.
    #[must_use]
    pub fn scales(&self, scale: Scale) -> bool {
        (scale.out_w != 0 && scale.out_w != self.width)
            || (scale.out_h != 0 && scale.out_h != self.height)
    }

    /// The filter's fifteen writes for `scale` (see [`ScalerFilter`]).
    #[must_use]
    pub fn filter_words(&self, scale: Scale) -> [(usize, u32); 15] {
        let or = |o: u16, s: u16| u32::from(if o == 0 { s } else { o });
        match scale.filter {
            ScalerFilter::Mbxfb => SCALER_FILTER,
            ScalerFilter::Fitted => Filter::fitted(
                (u32::from(self.width), u32::from(self.height)),
                (or(scale.out_w, self.width), or(scale.out_h, self.height)),
            )
            .words(),
            ScalerFilter::Given(f) => f.words(),
            ScalerFilter::Stretched(n, d) => Filter::stretched(u32::from(n), u32::from(d)).words(),
            ScalerFilter::Designed => {
                let (h, oh) = (u32::from(self.height), or(scale.out_h, self.height));
                let mut w = Filter::designed(
                    (u32::from(self.width), h),
                    (or(scale.out_w, self.width), oh),
                )
                .words();
                if oh != h {
                    w[0].1 = filter::svctrl(h, oh);
                }
                w
            }
        }
    }

    /// The scale for showing this plane `out_w` x `out_h` at (`x`, `y`) as
    /// the X51v showed right (P9d, 2026-10-25): four vertical taps, and
    /// `SPOCTRL` bit 27 whenever the vertical scaler runs (without it a
    /// vertical shrink tears the picture, step 10; the ruling, 2026-10-24:
    /// keep bit 27 where the look needs it); the designed tables
    /// ([`Filter::designed`]: proven on the X51v by P9e, the choice
    /// 2026-10-25: no stripes, as sharp as Linux's set), which take R79's
    /// fitted set for an exact 2x enlargement (the ruling 2026-10-29) and
    /// [`crate::filter::UP`]'s for any other enlargement; both directions
    /// start where this scale belongs ([`crate::filter::start`]).
    #[must_use]
    pub fn scale_to(&self, out_w: u16, out_h: u16, x: u16, y: u16) -> Scale {
        Scale {
            out_w,
            out_h,
            x,
            y,
            taps: 4,
            ur_c: out_h != 0 && out_h != self.height,
            // The designed set's 2x table is fitted to video's rows; an
            // RGB picture's row is right under mbxfb's (blend-0030).
            filter: if matches!(self.format, VideoFormat::Grgb8888) {
                ScalerFilter::Mbxfb
            } else {
                ScalerFilter::Designed
            },
        }
    }

    /// As [`Self::registers`], shown through the scaler at `scale`'s size
    /// and place (mbxfb's overlay set-up: the output size in `SSSIZE`, each
    /// pitch source / output in 5.11, a direction bypassed when 1:1).
    ///
    /// **RGB565 across: not right on the X51v** (GC2CC-GC2CF, 2026-10-28,
    /// 2700g.md): through the horizontal scaler its colours come out wrong
    /// with `SPOCTRL` bit 29 clear, and with it set the output stops at the
    /// source's width; only UYVY scales across right. RGB565's height
    /// alone scales right (GC2CE test 6). Runs blend-0024 to blend-0029
    /// (2026-12-08) found why and the one way through: the scaler reads an
    /// RGB row as two places a pixel (green, then the top byte), so
    /// RGB565 shows `0xFF` green between source pixels at 2x and no table
    /// or decimation cures it; **[`VideoFormat::Grgb8888`] at exactly 2x
    /// both ways is right** and takes its own set here: the across scaler
    /// first (`SPOCTRL` bit 29), co-sited (`VSCTRL` bit 22), both pitches
    /// `0x400`, 4 taps, and `VSCTRL`'s width half the source's (the fetch
    /// counts an RGB row at two places a pixel; the full width overruns
    /// the row, blend-0029 setting 11).
    ///
    /// # Panics
    /// As [`Self::registers`]; also if the output or place leaves the
    /// 11-bit fields, the ratio is past 2:1 down or 8:1 up, `taps` isn't
    /// 1, 2 or 4, or a [`VideoFormat::Grgb8888`] plane is scaled any way
    /// but exactly 2x both ways with 4 taps (nothing else is measured).
    #[must_use]
    pub fn registers_scaled(&self, layer: Layer, gamma: bool, scale: Scale) -> [(usize, u32); 9] {
        let w = u32::from(self.width);
        let h = u32::from(self.height);
        assert!(
            (2..=2048).contains(&w)
                && (2..=2048).contains(&h)
                && w.is_multiple_of(2)
                && h.is_multiple_of(2)
        );
        assert!(
            self.offset.is_multiple_of(16) && self.stride.is_multiple_of(16),
            "unaligned video plane"
        );
        assert!(
            self.stride >= 16 && self.stride / 16 <= 1024,
            "stride out of range"
        );
        let (fmt, ubase, vbase) = match self.format {
            VideoFormat::Uyvy => (0xC, 0, 0),
            VideoFormat::Rgb565 => (0x7, 0, 0),
            VideoFormat::Argb8888 | VideoFormat::Grgb8888 => (0x8, 0, 0),
            VideoFormat::Argb4444 => (0x4, 0, 0),
            VideoFormat::Yuv420 => {
                assert!(self.stride.is_multiple_of(32), "chroma stride unaligned");
                assert!(
                    self.u_offset.is_multiple_of(8) && self.v_offset.is_multiple_of(8),
                    "unaligned chroma"
                );
                let base = |o: usize| CBASE.insert(0, (o / 8) as u32);
                (
                    0x9,
                    VUBASE_UVHALFSTR.insert(base(self.u_offset), 1),
                    base(self.v_offset),
                )
            }
        };
        let ow = if scale.out_w == 0 {
            w
        } else {
            u32::from(scale.out_w)
        };
        let oh = if scale.out_h == 0 {
            h
        } else {
            u32::from(scale.out_h)
        };
        let (x, y) = (u32::from(scale.x), u32::from(scale.y));
        assert!(
            ow <= 2048 && oh <= 2048 && x < 2048 && y < 2048,
            "scaled size out of range"
        );
        for (src, out) in [(w, ow), (h, oh)] {
            assert!(
                src <= out * MAX_DOWN && out <= src * MAX_UP,
                "scale ratio out of range"
            );
        }
        let vorder = match scale.taps {
            1 => 0,
            2 => 1,
            4 => 3,
            _ => panic!("taps must be 1, 2 or 4"),
        };
        let pitch = |src: u32, out: u32| (src << 11) / out;
        let mut spoctrl = SPOCTRL_VPITCH.insert(SPOCTRL_VORDER.insert(0, vorder), pitch(h, oh));
        // The one scaled RGB set that is right on the X51v (blend-0029).
        let rgb_2x = self.format == VideoFormat::Grgb8888 && (ow != w || oh != h);
        if rgb_2x {
            assert!(
                ow == 2 * w && oh == 2 * h && scale.taps == 4 && w.is_multiple_of(4),
                "a Grgb8888 plane scales only 2x both ways, 4 taps, its width a multiple of 4"
            );
            spoctrl |= SPOCTRL_H_FIRST;
        }
        if ow == w {
            spoctrl |= SPOCTRL_H_BYPASS;
        }
        if oh == h {
            spoctrl |= SPOCTRL_V_BYPASS;
        }
        if scale.ur_c {
            spoctrl |= SPOCTRL_VS_UR_C;
        }
        let shctrl = if ow == w {
            PITCH_1_TO_1
        } else {
            // (the tap the hardware counts from, and for our own tables the
            // place this scale starts at, before the first pixel or after)
            let first = match scale.filter {
                ScalerFilter::Designed => filter::start(w, ow),
                _ => 0,
            };
            let first = ((4 << 11) + first) as u32;
            SHCTRL_HPITCH.insert(SHCTRL_HINITIAL.insert(0, first), pitch(w, ow))
        };
        let vsctrl = VSCTRL_FMT.insert(0, fmt);
        // The colour-space conversion is for YUV; RGB is shown as it is.
        let yuv = matches!(self.format, VideoFormat::Uyvy | VideoFormat::Yuv420);
        let vsctrl = VSCTRL_CSC_EN.insert(vsctrl, u32::from(yuv));
        let vsctrl = VSCTRL_GAMMA_EN.insert(vsctrl, u32::from(gamma));
        let vsctrl = if rgb_2x {
            VSCTRL_WIDTH.insert(vsctrl | VSCTRL_COSITED, w / 2 - 1)
        } else {
            VSCTRL_WIDTH.insert(vsctrl, w - 1)
        };
        let vsctrl = VSCTRL_HEIGHT.insert(vsctrl, h - 1);
        let vscadr = SCADR_STR_EN.insert(
            layer.scadr(SCADR_BASE.insert(0, (self.offset / 16) as u32)),
            1,
        );
        [
            (reg::VUBASE, ubase),
            (reg::VVBASE, vbase),
            (reg::VSCTRL, vsctrl),
            (
                reg::VSADR,
                VSADR_Y.insert(
                    VSADR_X.insert(VSADR_STRIDE.insert(0, (self.stride / 16 - 1) as u32), x),
                    y,
                ),
            ),
            (reg::SSSIZE, ((ow - 1) << 16) | (oh - 1)),
            (reg::SPOCTRL, spoctrl),
            (reg::SHCTRL, shctrl),
            (reg::VBBASE, layer.bbase(0)),
            (reg::VSCADR, vscadr),
        ]
    }
}

/// Makes the graphics plane the only thing on screen: opaque in the bottom
/// slot, video stream and hardware cursor off. Touches only those bits, so
/// a plane already scanning out doesn't flicker.
pub(crate) fn solo<B: RegisterBus>(regs: &mut B) {
    let g = regs.read32(crate::reg::GSCADR);
    let solo = Layer::SOLO.scadr(g);
    if solo != g {
        regs.write32(crate::reg::GSCADR, solo);
    }
    for (offset, field) in [(reg::VSCADR, SCADR_STR_EN), (reg::HCCTRL, HCCTRL_CUR_EN)] {
        if regs.read_field(offset, field) != 0 {
            regs.modify(offset, field, 0);
        }
    }
    park_hidden_video(regs);
}

/// Keeps a hidden video plane out of the graphics plane's slot: **a plane
/// with its stream off still takes part in the slot order**, and one left
/// in the graphics plane's slot changes the picture (`rp-gpubench` GC2DC
/// run 2, 2026-10-29: after `video_hide` left it in the bottom slot under
/// a solo graphics plane, native's signature came back only when `VSCADR`
/// alone was written back). Dell's driver and Linux mbxfb hide the plane
/// by its stream bit alone and never meet this (neither moves the video
/// plane into the graphics plane's slot). A hidden plane sharing the slot
/// moves to the middle, where Windows Mobile leaves it (`0x01000000`), or
/// to the bottom when the graphics plane holds the middle (unmeasured). A
/// shown video plane, or a hidden one in another slot, is left alone. Every
/// path that writes a plane's slot ends with it.
///
/// **The cursor plane likewise** (R606; runs blend-0009 and blend-0010 on
/// the X51v: the cursor, switched off, left in the graphics plane's slot
/// garbled that plane and then removed it from the screen). mbxfb lets
/// planes share a slot; Windows Mobile never moves the cursor from the
/// top. Here a hidden cursor that shares a slot with the graphics plane
/// or the video plane moves to the slot neither holds, so the three
/// planes' slots are apart whenever this has run; a shown cursor is the
/// caller's and is left alone.
pub fn park_hidden_video<B: RegisterBus>(regs: &mut B) {
    let g = SCADR_BLEND_POS.extract(regs.read32(crate::reg::GSCADR));
    let mut v = regs.read32(reg::VSCADR);
    if SCADR_STR_EN.extract(v) == 0 && SCADR_BLEND_POS.extract(v) == g {
        let park = if g == Slot::Middle as u32 {
            Slot::Bottom
        } else {
            Slot::Middle
        };
        v = SCADR_BLEND_POS.insert(v, park as u32);
        regs.write32(reg::VSCADR, v);
    }
    if regs.read_field(reg::HCCTRL, HCCTRL_CUR_EN) != 0 {
        return;
    }
    let v = SCADR_BLEND_POS.extract(v);
    let size = regs.read32(reg::HCSIZE);
    let c = HCSIZE_SLOT.extract(size);
    if c != g && c != v {
        return;
    }
    // the slot neither holds, the top one first (Windows Mobile's place)
    let free = [Slot::Top, Slot::Middle, Slot::Bottom]
        .into_iter()
        .map(|s| s as u32)
        .find(|&s| s != g && s != v)
        .unwrap_or(Slot::Top as u32);
    regs.write32(reg::HCSIZE, HCSIZE_SLOT.insert(size, free));
}

/// The hardware cursor's picture (ADR-0033 P4, the mouse's pointer):
/// ARGB4444, `side` pixels square with rows `side` pixels long, at `at`
/// bytes into the chip's memory (16-byte aligned).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorPic {
    /// Its place in the chip's memory, bytes.
    pub at: u32,
    /// Its side: 8 to 64 pixels, a multiple of 8.
    pub side: u16,
}

/// Shows the hardware cursor `pic` with its top left at `(x, y)` and
/// plane alpha `alpha`, over every other plane. The fields as run
/// blend-0008 showed them on the X51v (steps 16-21): `HCCTRL` enable 31,
/// blend 27-26 (3, the pixel's alpha), format 25-23 (4, ARGB4444), the
/// picture's place 22-0 in 16 bytes; `HCSIZE` slot 30-29, width 18-16 and
/// height 2-0 in 8 pixels less one, the rows as long as the width (step
/// 17); `HCPOS` x 23-12, y 11-0; `HCBADR` the plane alpha in 31-24 (step
/// 18). Dell's driver and Windows Mobile never use the cursor plane.
///
/// R952 (the user, three times): the plane switched on mid-scan starts its
/// fetch part way down a frame; a plane whose fetch falls short flags its
/// underrun (`DINTRS` bit 6 for the cursor) and the display sends no good
/// picture until the flag is cleared (docs/hw/2700g.md, runs S and U: the
/// graphics stream's bit 4 held the screen dark). So the plane is switched on
/// in the vertical blanking (as the graphics plane's flips are, R113), and
/// the cursor's underrun flag cleared after (Dell's way,
/// [`crate::ack_events`]). Returns `DINTRS`'s underrun bits (4-6) as they
/// stood just after the plane went on, for the log: the cause shown.
pub fn cursor_show<B: RegisterBus>(regs: &mut B, pic: CursorPic, x: u16, y: u16, alpha: u8) -> u32 {
    let code = u32::from(pic.side / 8).clamp(1, 8) - 1;
    // the slot neither the graphics plane nor the video plane holds, the
    // top one first: a shared slot garbles a plane (R606)
    let g = SCADR_BLEND_POS.extract(regs.read32(crate::reg::GSCADR));
    let v = SCADR_BLEND_POS.extract(regs.read32(reg::VSCADR));
    let slot = [Slot::Top, Slot::Middle, Slot::Bottom]
        .into_iter()
        .map(|s| s as u32)
        .find(|&s| s != g && s != v)
        .unwrap_or(Slot::Top as u32);
    regs.write32(reg::HCSIZE, slot << 29 | code << 16 | code);
    cursor_move(regs, x, y, alpha);
    // the blanking: at most a frame's worth of line reads (a refresh is
    // ~16.7 ms; each read of `DVLNUM` well over 0.5 us), then on anyway
    for _ in 0..40_000 {
        if crate::scan_line(regs) >= crate::FLIP_FROM {
            break;
        }
    }
    regs.write32(
        reg::HCCTRL,
        1 << 31 | 3 << 26 | 4 << 23 | (pic.at / 16) & 0x7F_FFFF,
    );
    let under = regs.read32(crate::reg::DINTRS) & CURSOR_UNDERRUN_BITS;
    crate::ack_events(regs, 1 << 6);
    under
}

/// `DINTRS`'s underrun bits: the graphics stream (4), the video stream
/// (5) and the cursor (6) (docs/hw/2700g.md, the mbxfb header).
pub const CURSOR_UNDERRUN_BITS: u32 = 0b111 << 4;

/// The three planes' slot registers as they stand (`GSCADR`, `VSCADR`,
/// `HCSIZE`), for the log (R952: the screen flashed as the pointer was
/// first shown; these say whether two planes shared a slot).
pub fn slots<B: RegisterBus>(regs: &mut B) -> [u32; 3] {
    [
        regs.read32(crate::reg::GSCADR),
        regs.read32(reg::VSCADR),
        regs.read32(reg::HCSIZE),
    ]
}

/// Moves the shown cursor to `(x, y)` with plane alpha `alpha` (its fade):
/// two register writes, nothing redrawn.
pub fn cursor_move<B: RegisterBus>(regs: &mut B, x: u16, y: u16, alpha: u8) {
    regs.write32(
        reg::HCPOS,
        u32::from(x & 0xFFF) << 12 | u32::from(y & 0xFFF),
    );
    regs.write32(reg::HCBADR, u32::from(alpha) << 24);
}

/// Hides the cursor, its slot kept clear of the other planes'.
pub fn cursor_hide<B: RegisterBus>(regs: &mut B) {
    if regs.read_field(reg::HCCTRL, HCCTRL_CUR_EN) != 0 {
        regs.modify(reg::HCCTRL, HCCTRL_CUR_EN, 0);
    }
    park_hidden_video(regs);
}

/// Switches the video stream on (with its overlay clock) or off.
pub(crate) fn video_clock<B: RegisterBus>(regs: &mut B, on: bool) {
    regs.modify(reg::VOVRCLK, VOVRCLK_EN, u32::from(on));
}

/// Every register the layer code may change, in the order to put them
/// back: the video stream off first, the graphics plane last.
pub const TOUCHED: [usize; 35] = [
    reg::VSCADR,
    reg::VOVRCLK,
    reg::VUBASE,
    reg::VVBASE,
    reg::VSCTRL,
    reg::VSADR,
    reg::VBBASE,
    reg::SSSIZE,
    reg::SPOCTRL,
    reg::SHCTRL,
    reg::SVCTRL,
    reg::VSCOEFF0,
    reg::VSCOEFF0 + 4,
    reg::VSCOEFF0 + 8,
    reg::VSCOEFF0 + 12,
    reg::VSCOEFF0 + 16,
    reg::HSCOEFF0,
    reg::HSCOEFF0 + 4,
    reg::HSCOEFF0 + 8,
    reg::HSCOEFF0 + 12,
    reg::HSCOEFF0 + 16,
    reg::HSCOEFF0 + 20,
    reg::HSCOEFF0 + 24,
    reg::HSCOEFF0 + 28,
    reg::HSCOEFF0 + 32,
    reg::HCSIZE,
    reg::HCPOS,
    reg::HCBADR,
    reg::HCCTRL,
    reg::BGCOLOR,
    crate::reg::GSCTRL,
    crate::reg::GBBASE,
    crate::reg::GDRCTRL,
    crate::reg::GSADR,
    crate::reg::GSCADR,
];

/// The values of [`TOUCHED`] at one moment, to put back later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot(pub [u32; TOUCHED.len()]);

impl Snapshot {
    /// Reads every register in [`TOUCHED`].
    pub fn take<B: RegisterBus>(regs: &mut B) -> Self {
        Self(TOUCHED.map(|o| regs.read32(o)))
    }

    /// The saved value of register `offset`, if it is one of [`TOUCHED`].
    #[must_use]
    pub fn get(&self, offset: usize) -> Option<u32> {
        TOUCHED.iter().position(|&o| o == offset).map(|i| self.0[i])
    }

    /// Writes the saved values back. The video stream goes off before
    /// anything else changes and comes back (if it was on) only at the end,
    /// so the chip never scans a half-programmed plane.
    pub fn restore<B: RegisterBus>(&self, regs: &mut B) {
        let vscadr = self.0[0];
        regs.write32(reg::VSCADR, SCADR_STR_EN.insert(vscadr, 0));
        for (&o, &v) in TOUCHED.iter().zip(&self.0).skip(1) {
            regs.write32(o, v);
        }
        regs.write32(reg::VSCADR, vscadr);
    }
}

/// What the panel shows at screen point (`x`, `y`), as 0xRRGGBB, rebuilt
/// from the display's live registers and its memory (`load`: the 32-bit
/// word at a byte offset of the 2700G's local memory, `vram` bytes of it):
/// the graphics plane's pixel, and over it the video plane's where its
/// window covers the point, blended by its mode. The eyes of an unattended
/// run (sheet `docs/research/sheets/r185-look-check-unattended.md`): it
/// reads what the hardware scans out, not what the program believes it
/// asked for. `None` when the graphics plane is off or isn't RGB565, the
/// point is off it, or the video plane is scaled or of a format it doesn't
/// read (YUV): unknown, never guessed.
pub fn shown_at<B: RegisterBus>(
    regs: &mut B,
    load: impl Fn(usize) -> Option<u32>,
    vram: usize,
    x: u16,
    y: u16,
) -> Option<u32> {
    shown_parts_at(regs, load, vram, x, y).map(|s| s.out)
}

/// What [`shown_parts_at`] found: the graphics plane's pixel, the video
/// plane's over it (its colour and alpha, `None` where it doesn't cover the
/// point or sits under), the video plane's under it (`below`: an app
/// opening in depth, R534), and the pixel shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The graphics plane's pixel, 0xRRGGBB.
    pub under: u32,
    /// The video plane's colour and alpha (0-255) at the point.
    pub over: Option<(u32, u32)>,
    /// The video plane's colour and alpha at the point where it sits under
    /// the graphics plane.
    pub below: Option<(u32, u32)>,
    /// The pixel shown, 0xRRGGBB.
    pub out: u32,
}

/// The video plane as the chip has it now, read off its registers (R697:
/// what covers the screen, whatever the code meant): `None` when its
/// stream is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoNow {
    /// Over the graphics plane (its blend position above the graphics').
    pub over: bool,
    /// The window on screen: x, y, w, h.
    pub win: (u32, u32, u32, u32),
    /// The raw `VSCADR`, `VSADR`, `VSCTRL` and `SSSIZE`.
    pub regs: [u32; 4],
}

/// See [`VideoNow`].
pub fn video_now<B: RegisterBus>(regs: &mut B) -> Option<VideoNow> {
    let vscadr = regs.read32(reg::VSCADR);
    if SCADR_STR_EN.extract(vscadr) == 0 {
        return None;
    }
    let gscadr = regs.read32(crate::reg::GSCADR);
    let (vsadr, vsctrl, size) = (
        regs.read32(reg::VSADR),
        regs.read32(reg::VSCTRL),
        regs.read32(reg::SSSIZE),
    );
    Some(VideoNow {
        over: SCADR_BLEND_POS.extract(vscadr) > SCADR_BLEND_POS.extract(gscadr),
        win: (
            VSADR_X.extract(vsadr),
            VSADR_Y.extract(vsadr),
            (size >> 16) + 1,
            (size & 0xFFFF) + 1,
        ),
        regs: [vscadr, vsadr, vsctrl, size],
    })
}

/// As [`shown_at`], with each plane's part: why a pixel looks as it does.
pub fn shown_parts_at<B: RegisterBus>(
    regs: &mut B,
    load: impl Fn(usize) -> Option<u32>,
    vram: usize,
    x: u16,
    y: u16,
) -> Option<Shown> {
    let only = |under: u32| Shown {
        under,
        over: None,
        below: None,
        out: under,
    };
    let half = |at: usize| -> Option<u32> {
        let w = load(at & !3)?;
        Some(if at & 2 == 0 { w & 0xFFFF } else { w >> 16 })
    };
    let gscadr = regs.read32(crate::reg::GSCADR);
    let g = crate::Plane::decode(
        regs.read32(crate::reg::GSCTRL),
        gscadr,
        regs.read32(crate::reg::GSADR),
        vram,
    )?;
    if g.format != crate::PixelFormat::Rgb565 || x >= g.width || y >= g.height {
        return None;
    }
    let p = half(g.offset + usize::from(y) * g.stride + usize::from(x) * 2)?;
    let under = rgb565_888(p);
    let vscadr = regs.read32(reg::VSCADR);
    if SCADR_STR_EN.extract(vscadr) == 0 {
        return Some(only(under));
    }
    let vsctrl = regs.read32(reg::VSCTRL);
    let vsadr = regs.read32(reg::VSADR);
    let (w, h) = (
        VSCTRL_WIDTH.extract(vsctrl) + 1,
        VSCTRL_HEIGHT.extract(vsctrl) + 1,
    );
    let size = regs.read32(reg::SSSIZE);
    if size != ((w - 1) << 16) | (h - 1) {
        return None;
    }
    let (wx, wy) = (VSADR_X.extract(vsadr), VSADR_Y.extract(vsadr));
    let (px, py) = (u32::from(x), u32::from(y));
    if px < wx || py < wy || px >= wx + w || py >= wy + h {
        return Some(only(under));
    }
    let stride = (VSADR_STRIDE.extract(vsadr) as usize + 1) * 16;
    let row = SCADR_BASE.extract(vscadr) as usize * 16 + (py - wy) as usize * stride;
    let (rgb, alpha) = match VSCTRL_FMT.extract(vsctrl) {
        0x4 => {
            let v = half(row + (px - wx) as usize * 2)?;
            let n = |s: u32| ((v >> s) & 0xF) * 0x11;
            ((n(8) << 16) | (n(4) << 8) | n(0), n(12))
        }
        0x8 => {
            let v = load(row + (px - wx) as usize * 4)?;
            (v & 0xFF_FFFF, v >> 24)
        }
        0x7 => (rgb565_888(half(row + (px - wx) as usize * 2)?), 0xFF),
        _ => return None,
    };
    let over_graphics = SCADR_BLEND_POS.extract(vscadr) > SCADR_BLEND_POS.extract(gscadr);
    let a = match SCADR_BLEND_M.extract(vscadr) {
        0 => 0xFF,
        1 => 0xFF - alpha,
        2 => BBASE_GLALPHA.extract(regs.read32(reg::VBBASE)),
        _ => alpha,
    };
    let mix = |top: u32, bottom: u32, a: u32| {
        let m = |s: u32| {
            let (t, b) = ((top >> s) & 0xFF, (bottom >> s) & 0xFF);
            ((t * a + b * (0xFF - a) + 127) / 0xFF) << s
        };
        m(16) | m(8) | m(0)
    };
    // The video plane under the graphics plane (an app opening in depth:
    // the home screen sinking on the video plane, the app's window over it
    // at a part alpha): mixed from the bottom up as the chip does and
    // `scanout::compose` models, the background colour, the video plane by
    // its mode, the graphics plane by its own. R534: this returned the
    // graphics plane's pixel alone, right only while that plane is opaque.
    if !over_graphics {
        let ga = match SCADR_BLEND_M.extract(gscadr) {
            // RGB565 has no alpha of its own: opaque by its pixels, and
            // clear by their inverse.
            0 | 3 => 0xFF,
            1 => 0,
            _ => BBASE_GLALPHA.extract(regs.read32(crate::reg::GBBASE)),
        };
        if ga == 0xFF {
            return Some(only(under));
        }
        let floor = mix(rgb, regs.read32(reg::BGCOLOR) & 0xFF_FFFF, a);
        return Some(Shown {
            under,
            over: None,
            below: Some((rgb, a)),
            out: mix(under, floor, ga),
        });
    }
    Some(Shown {
        under,
        over: Some((rgb, a)),
        below: None,
        out: mix(rgb, under, a),
    })
}

/// An RGB565 pixel as 0xRRGGBB, each channel's top bits repeated low.
const fn rgb565_888(p: u32) -> u32 {
    let (r, g, b) = ((p >> 11) & 0x1F, (p >> 5) & 0x3F, p & 0x1F);
    (((r << 3) | (r >> 2)) << 16) | (((g << 2) | (g >> 4)) << 8) | ((b << 3) | (b >> 2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_hal_mock::MockBus;

    /// The panel's pixel rebuilt from the registers: the graphics plane
    /// alone, then a pixel-alpha ARGB4444 video plane over it (the page
    /// layer), outside and inside its window, half and fully opaque.
    /// R697's read: off, then over the graphics plane at its window, then
    /// under it, as the registers the driver writes say.
    #[test]
    fn video_now_reads_the_plane_as_written() {
        let g = crate::Plane {
            format: crate::PixelFormat::Rgb565,
            width: 480,
            height: 640,
            offset: 0,
            stride: 960,
        };
        let mut bus = MockBus::new();
        for (o, v) in g.registers() {
            bus.preset(o, v);
        }
        bus.preset(reg::VSCADR, 0);
        assert_eq!(video_now(&mut bus), None, "stream off");
        let v = VideoPlane::new(VideoFormat::Argb4444, 480, 100, 0xA_0000);
        for (slot, over) in [(Slot::Middle, true), (Slot::Bottom, false)] {
            let l = Layer {
                slot,
                blend: Blend::PixelAlpha,
            };
            for (o, val) in v.registers_scaled(l, false, v.scale_to(480, 100, 0, 20)) {
                bus.preset(o, val);
            }
            let n = video_now(&mut bus).expect("on");
            assert_eq!((n.over, n.win), (over, (0, 20, 480, 100)));
        }
    }

    #[test]
    fn shown_at_rebuilds_the_planes_from_the_registers() {
        let mut mem = vec![0u32; 0x4_0000];
        let g = crate::Plane {
            format: crate::PixelFormat::Rgb565,
            width: 480,
            height: 640,
            offset: 0,
            stride: 960,
        };
        // The graphics plane: pure red at (10, 20).
        let at = 20 * 960 + 10 * 2;
        mem[at / 4] |= 0xF800 << (8 * (at & 2));
        let mut bus = MockBus::new();
        for (o, v) in g.registers() {
            bus.preset(o, v);
        }
        let load = |m: &[u32]| {
            let m = m.to_vec();
            move |a: usize| m.get(a / 4).copied()
        };
        assert_eq!(
            shown_at(&mut bus, load(&mem), 0x10_0000, 10, 20),
            Some(0xFF_0000)
        );
        assert_eq!(shown_at(&mut bus, load(&mem), 0x10_0000, 11, 20), Some(0));
        assert_eq!(shown_at(&mut bus, load(&mem), 0x10_0000, 480, 0), None);
        // A 16 x 16 ARGB4444 plane at screen (8, 16), over it, pixel alpha.
        let v = VideoPlane::new(VideoFormat::Argb4444, 16, 16, 0xA_0000);
        let top = Layer {
            slot: Slot::Middle,
            blend: Blend::PixelAlpha,
        };
        for (o, val) in v.registers_scaled(top, false, v.scale_to(16, 16, 8, 16)) {
            bus.preset(o, val);
        }
        // Its pixel (2, 4) = screen (10, 20): white at alpha 8 of 15; its
        // pixel (3, 4): blue, opaque.
        let put = |m: &mut [u32], at: usize, px: u32| m[at / 4] |= px << (8 * (at & 2));
        put(&mut mem, 0xA_0000 + 4 * 32 + 2 * 2, 0x8FFF);
        put(&mut mem, 0xA_0000 + 4 * 32 + 3 * 2, 0xF00F);
        let half = (0xFF * 0x88 + 0xFF * (0xFF - 0x88) + 127) / 0xFF;
        let green = (0xFF * 0x88 + 127) / 0xFF;
        assert_eq!(
            shown_at(&mut bus, load(&mem), 0x10_0000, 10, 20),
            Some((half << 16) | (green << 8) | green),
            "white half over red"
        );
        assert_eq!(
            shown_at(&mut bus, load(&mem), 0x10_0000, 11, 20),
            Some(0xFF),
            "opaque blue"
        );
        assert_eq!(
            shown_at(&mut bus, load(&mem), 0x10_0000, 7, 20),
            Some(0),
            "left of the window"
        );
        // The same plane under the graphics plane (R534: an app opening
        // in depth). The graphics plane opaque: its pixel alone.
        let floor = Layer {
            slot: Slot::Bottom,
            blend: Blend::PixelAlpha,
        };
        for (o, val) in v.registers_scaled(floor, false, v.scale_to(16, 16, 8, 16)) {
            bus.preset(o, val);
        }
        let over = |a: u8| Layer {
            slot: Slot::Middle,
            blend: Blend::Global(a),
        };
        let gscadr = g
            .registers()
            .iter()
            .find(|r| r.0 == crate::reg::GSCADR)
            .unwrap()
            .1;
        let lift = |bus: &mut MockBus, a: u8| {
            bus.preset(crate::reg::GSCADR, over(a).scadr(gscadr));
            bus.preset(crate::reg::GBBASE, over(a).bbase(0));
        };
        lift(&mut bus, 0xFF);
        let s = shown_parts_at(&mut bus, load(&mem), 0x10_0000, 10, 20).unwrap();
        assert_eq!((s.out, s.over, s.below), (0xFF_0000, None, None));
        // At a part alpha over it, from the bottom up: the background
        // colour (a dark blue), the half-white plane, the red at 0x40.
        bus.preset(reg::BGCOLOR, 0x00_0040);
        lift(&mut bus, 0x40);
        let m = |t: u32, b: u32, a: u32| (t * a + b * (0xFF - a) + 127) / 0xFF;
        let (fr, fb) = (m(0xFF, 0, 0x88), m(0xFF, 0x40, 0x88));
        let want = (m(0xFF, fr, 0x40) << 16) | (m(0, fr, 0x40) << 8) | m(0, fb, 0x40);
        let s = shown_parts_at(&mut bus, load(&mem), 0x10_0000, 10, 20).unwrap();
        assert_eq!(
            (s.out, s.over, s.below),
            (want, None, Some((0xFF_FFFF, 0x88))),
            "red at 0x40 over white half over the background"
        );
        // Left of the video plane's window: the graphics plane's pixel, as
        // before (the background under a part-alpha plane isn't read here).
        assert_eq!(shown_at(&mut bus, load(&mem), 0x10_0000, 7, 20), Some(0));
        // Scaled: unknown.
        bus.preset(reg::SSSIZE, (31 << 16) | 31);
        assert_eq!(shown_at(&mut bus, load(&mem), 0x10_0000, 10, 20), None);
    }

    #[test]
    fn layer_bits_match_mbxfb() {
        let top = Layer {
            slot: Slot::Middle,
            blend: Blend::PixelAlpha,
        };
        // mbxfb: BLEND_PIX = 3 << 27, BLEND_VID (slot 1) = 1 << 24.
        assert_eq!(top.scadr(0x8000_0000), 0x8000_0000 | (3 << 27) | (1 << 24));
        // Colour keying is switched off, the address kept.
        assert_eq!(Layer::SOLO.scadr(0xC000_1234), 0x8000_1234);
        let g = Layer {
            slot: Slot::Top,
            blend: Blend::Global(0x80),
        };
        assert_eq!(g.scadr(0) >> 24, (2 << 3) | 2);
        assert_eq!(g.bbase(0x00AB_CDEF), 0x80AB_CDEF);
    }

    #[test]
    fn yuv420_layout_and_registers() {
        let v = VideoPlane::new(VideoFormat::Yuv420, 480, 640, 0x50_0000);
        assert_eq!(v.stride, 480);
        assert_eq!(v.u_offset, 0x50_0000 + 480 * 640);
        assert_eq!(v.v_offset, v.u_offset + 240 * 320);
        assert_eq!(v.bytes(), 480 * 640 * 3 / 2);
        let r = v.registers(
            Layer {
                slot: Slot::Bottom,
                blend: Blend::Opaque,
            },
            false,
        );
        // Chroma bases are written before VSCTRL, the enable last.
        assert_eq!(r[0].0, reg::VUBASE);
        assert_eq!(r[1].0, reg::VVBASE);
        assert_eq!(r[2].0, reg::VSCTRL);
        assert_eq!(r[8], (reg::VSCADR, 0x8000_0000 | (0x50_0000 / 16)));
        assert_eq!(r[0].1, (1 << 31) | (v.u_offset / 8) as u32);
        assert_eq!(VSCTRL_FMT.extract(r[2].1), 9);
        assert_eq!(VSCTRL_CSC_EN.extract(r[2].1), 1);
        assert_eq!(VSCTRL_WIDTH.extract(r[2].1), 479);
        assert_eq!(VSCTRL_HEIGHT.extract(r[2].1), 639);
        assert_eq!(VSADR_STRIDE.extract(r[3].1), 29);
    }

    #[test]
    fn rgb565_layout_is_the_graphics_formats_code_with_conversion_off() {
        let v = VideoPlane::new(VideoFormat::Rgb565, 480, 320, 0x4B000);
        assert_eq!(v.stride, 960);
        assert_eq!(v.bytes(), 480 * 320 * 2);
        let r = v.registers(Layer::SOLO, false);
        assert_eq!(VSCTRL_FMT.extract(r[2].1), 7);
        assert_eq!(VSCTRL_CSC_EN.extract(r[2].1), 0);
        assert_eq!(VSCTRL_WIDTH.extract(r[2].1), 479);
        assert_eq!(VSCTRL_HEIGHT.extract(r[2].1), 319);
        assert_eq!(VSADR_STRIDE.extract(r[3].1), 59);
        // Shown at twice its height: the vertical pitch 1:2, bit 27 set.
        let s = v.registers_scaled(Layer::SOLO, false, v.scale_to(480, 640, 0, 0));
        assert_eq!(SPOCTRL_VPITCH.extract(s[5].1), 0x400);
        assert_ne!(s[5].1 & SPOCTRL_VS_UR_C, 0);
    }

    #[test]
    fn argb_layouts_are_the_graphics_codes_with_conversion_off() {
        // The Weather page layer (L2): 480 x 462 of a 480-wide ARGB picture.
        for (f, code, bytes) in [(VideoFormat::Argb8888, 8, 4), (VideoFormat::Argb4444, 4, 2)] {
            let v = VideoPlane::new(f, 480, 462, 0x7A_0000);
            assert_eq!(v.stride, 480 * bytes);
            assert_eq!(v.bytes(), 480 * 462 * bytes);
            let r = v.registers(
                Layer {
                    slot: Slot::Middle,
                    blend: Blend::PixelAlpha,
                },
                false,
            );
            assert_eq!(VSCTRL_FMT.extract(r[2].1), code);
            assert_eq!(VSCTRL_CSC_EN.extract(r[2].1), 0);
            assert_eq!(VSCTRL_HEIGHT.extract(r[2].1), 461);
            assert_eq!(VSADR_STRIDE.extract(r[3].1), (480 * bytes / 16 - 1) as u32);
            assert_eq!(SCADR_BLEND_M.extract(r[8].1), 3);
            assert_eq!(SCADR_BLEND_POS.extract(r[8].1), 1);
        }
    }

    #[test]
    fn uyvy_layout() {
        let v = VideoPlane::new(VideoFormat::Uyvy, 480, 640, 0x40_0000);
        assert_eq!(v.stride, 960);
        assert_eq!(v.bytes(), 480 * 640 * 2);
        let r = v.registers(Layer::SOLO, true);
        assert_eq!(VSCTRL_FMT.extract(r[2].1), 0xC);
        assert_eq!(VSCTRL_GAMMA_EN.extract(r[2].1), 1);
        assert_eq!(VSADR_STRIDE.extract(r[3].1), 59);
    }

    #[test]
    fn unscaled_registers_are_the_bypassed_one_to_one() {
        let v = VideoPlane::new(VideoFormat::Uyvy, 480, 640, 0x40_0000);
        let r = v.registers(Layer::SOLO, false);
        assert_eq!(r[3], (reg::VSADR, 59 << 22));
        assert_eq!(r[4], (reg::SSSIZE, (479 << 16) | 639));
        assert_eq!(r[5], (reg::SPOCTRL, (1 << 31) | (1 << 30) | 0x800));
        assert_eq!(r[6], (reg::SHCTRL, 0x800));
        assert_eq!(r, v.registers_scaled(Layer::SOLO, false, Scale::NONE));
    }

    #[test]
    fn scaled_registers_follow_mbxfb() {
        // 240 x 320 up to the full screen: both pitches 1:2 (0x400).
        let v = VideoPlane::new(VideoFormat::Uyvy, 240, 320, 0x40_0000);
        let up = Scale {
            out_w: 480,
            out_h: 640,
            x: 0,
            y: 0,
            taps: 4,
            ur_c: false,
            filter: ScalerFilter::Mbxfb,
        };
        let r = v.registers_scaled(Layer::SOLO, false, up);
        assert_eq!(VSCTRL_WIDTH.extract(r[2].1), 239, "VSCTRL keeps the source");
        assert_eq!(r[4], (reg::SSSIZE, (479 << 16) | 639));
        assert_eq!(r[5], (reg::SPOCTRL, (3 << 16) | 0x400));
        assert_eq!(r[6], (reg::SHCTRL, (0x2000 << 16) | 0x400));
        // 480 x 640 down to 240 x 320 at (120, 160): pitches 2:1 (0x1000).
        let v = VideoPlane::new(VideoFormat::Uyvy, 480, 640, 0x40_0000);
        let down = Scale {
            out_w: 240,
            out_h: 320,
            x: 120,
            y: 160,
            taps: 1,
            ur_c: false,
            filter: ScalerFilter::Mbxfb,
        };
        let r = v.registers_scaled(Layer::SOLO, false, down);
        assert_eq!(r[3], (reg::VSADR, (59 << 22) | (120 << 11) | 160));
        assert_eq!(r[5], (reg::SPOCTRL, 0x1000));
        assert_eq!(SHCTRL_HPITCH.extract(r[6].1), 0x1000);
        // Windows Mobile's bit 27 on: only SPOCTRL changes.
        let r2 = v.registers_scaled(Layer::SOLO, false, Scale { ur_c: true, ..down });
        assert_eq!(r2[5], (reg::SPOCTRL, 0x1000 | (1 << 27)));
        assert_eq!(r2[..5], r[..5]);
        assert_eq!(r2[6..], r[6..]);
        // An RGB picture at 2x (blend-0029's setting 10, its registers
        // read back in the run's log): the across scaler first, co-sited,
        // the declared width halved, both pitches 0x400, 4 taps.
        let g = VideoPlane::new(VideoFormat::Grgb8888, 240, 320, 0x50_0000);
        assert_eq!((g.stride, g.bytes()), (960, 960 * 320));
        let r = g.registers_scaled(Layer::SOLO, false, g.scale_to(480, 640, 0, 0));
        // Its table is mbxfb's (blend-0030; the run wrote
        // `Filter::MBXFB`'s words, the same fifteen), video's the designed.
        assert_eq!(g.scale_to(480, 640, 0, 0).filter, ScalerFilter::Mbxfb);
        assert_eq!(g.filter_words(g.scale_to(480, 640, 0, 0)), SCALER_FILTER);
        assert_eq!(crate::filter::Filter::MBXFB.words(), SCALER_FILTER);
        let video = VideoPlane::new(VideoFormat::Uyvy, 240, 320, 0x50_0000);
        assert_eq!(
            video.scale_to(480, 640, 0, 0).filter,
            ScalerFilter::Designed
        );
        assert_eq!(r[2], (reg::VSCTRL, 0x4043_B93F));
        assert_eq!(r[4], (reg::SSSIZE, 0x01DF_027F));
        assert_eq!(r[5], (reg::SPOCTRL, 0x2803_0400));
        assert_eq!(r[6], (reg::SHCTRL, 0x2000_0400));
        // Unscaled it is ARGB8888's registers, the width whole.
        let a = VideoPlane::new(VideoFormat::Argb8888, 240, 320, 0x50_0000);
        assert_eq!(
            g.registers_scaled(Layer::SOLO, false, Scale::NONE),
            a.registers_scaled(Layer::SOLO, false, Scale::NONE)
        );
        // ARGB8888 itself keeps the registers it had (the page layer).
        let r = a.registers_scaled(Layer::SOLO, false, a.scale_to(480, 640, 0, 0));
        assert_eq!(r[2].1 & VSCTRL_COSITED, 0);
        assert_eq!(VSCTRL_WIDTH.extract(r[2].1), 239);
        assert_eq!(r[5].1 & SPOCTRL_H_FIRST, 0);
        // Anything but 2x both ways, 4 taps, is refused.
        for (ow, oh, taps) in [(480, 320, 4), (240, 640, 4), (360, 480, 4), (480, 640, 2)] {
            let sc = Scale {
                out_w: ow,
                out_h: oh,
                taps,
                ..Scale::NONE
            };
            assert!(
                std::panic::catch_unwind(move || g.registers_scaled(Layer::SOLO, false, sc))
                    .is_err(),
                "{ow} x {oh}, {taps} taps"
            );
        }
        // The packed pixel: green twice when the next is the same, the
        // mean (rounded up) between two greens, the ends exact.
        assert_eq!(grgb(0x12, 0x82, 0x34, 0x82), 0x8212_8234);
        assert_eq!(grgb(0, 0xC0, 0, 0xD0), 0xC800_C000);
        assert_eq!(grgb(0xFF, 0xFF, 0xFF, 0xFF), 0xFFFF_FFFF);
        assert_eq!(grgb(0, 0, 0, 1) >> 24, 1);
        assert_eq!(grgb(0, 0, 0, 0), 0);
        // Horizontal only: the vertical bypassed, its pitch 1:1.
        let wide = Scale {
            out_w: 720,
            ..Scale::NONE
        };
        let r = v.registers_scaled(Layer::SOLO, false, wide);
        assert_eq!(r[5].1, (1 << 30) | 0x800);
        assert_eq!(SHCTRL_HPITCH.extract(r[6].1), (480 << 11) / 720);
        // Vertical only: the horizontal bypassed and left 1:1.
        let tall = Scale {
            out_h: 960,
            ..Scale::NONE
        };
        let r = v.registers_scaled(Layer::SOLO, false, tall);
        assert_eq!(r[5].1, (1 << 31) | ((640 << 11) / 960));
        assert_eq!(r[6].1, 0x800);
        // Placement alone, 1:1: both bypassed, the place in VSADR.
        let placed = Scale {
            x: 2047,
            y: 2047,
            ..Scale::NONE
        };
        let r = v.registers_scaled(Layer::SOLO, false, placed);
        assert_eq!(r[5].1 >> 30, 3);
        assert_eq!(r[3].1 & 0x3F_FFFF, (2047 << 11) | 2047);
    }

    #[test]
    fn scale_edges() {
        let v = VideoPlane::new(VideoFormat::Uyvy, 480, 640, 0x40_0000);
        let s = |out_w, out_h| Scale {
            out_w,
            out_h,
            ..Scale::NONE
        };
        // Exactly 2:1 down and 8:1 up pass.
        let _ = v.registers_scaled(Layer::SOLO, false, s(240, 320));
        let small = VideoPlane::new(VideoFormat::Uyvy, 64, 64, 0x40_0000);
        let r = small.registers_scaled(Layer::SOLO, false, s(512, 512));
        assert_eq!(SHCTRL_HPITCH.extract(r[6].1), 0x100);
        assert_eq!(SPOCTRL_VPITCH.extract(r[5].1), 0x100);
        let bad = |p: VideoPlane, sc: Scale| {
            std::panic::catch_unwind(move || p.registers_scaled(Layer::SOLO, false, sc)).is_err()
        };
        for sc in [s(239, 640), s(480, 319), s(2049, 640), s(480, 2049)] {
            assert!(bad(v, sc), "{sc:?}");
        }
        assert!(bad(small, s(514, 64)));
        assert!(bad(small, s(64, 514)));
        for sc in [
            Scale {
                x: 2048,
                ..Scale::NONE
            },
            Scale {
                y: 2048,
                ..Scale::NONE
            },
            Scale {
                taps: 3,
                ..Scale::NONE
            },
        ] {
            assert!(bad(v, sc), "{sc:?}");
        }
    }

    #[test]
    fn the_scaler_filter_is_mbxfbs_and_is_put_back() {
        // mbxfb_setup's words, register by register.
        assert_eq!(SCALER_FILTER[0], (0x2194, 0x0400_0400));
        let v: Vec<u32> = SCALER_FILTER[1..6].iter().map(|r| r.1).collect();
        assert_eq!(
            v,
            [0xFF00_0100, 0xFDFC_FDFE, 0x170D_0500, 0x3D37_2D22, 0x40]
        );
        let h: Vec<u32> = SCALER_FILTER[6..].iter().map(|r| r.1).collect();
        assert_eq!(
            h,
            [
                0xFF01_0100,
                0,
                0x0201_0000,
                0x0102_0302,
                0xF9FB_FE00,
                0xFBF7_F6F7,
                0x1C11_0700,
                0x3E39_3127,
                0x40
            ]
        );
        let offsets: Vec<usize> = SCALER_FILTER.iter().map(|r| r.0).collect();
        let want: Vec<usize> = (0x2194..=0x21A8)
            .step_by(4)
            .chain((0x21B4..=0x21D4).step_by(4))
            .collect();
        assert_eq!(offsets, want);
        // Every register the filter writes is snapshotted and put back.
        for (o, _) in SCALER_FILTER {
            assert!(TOUCHED.contains(&o), "{o:#x}");
        }
    }

    #[test]
    fn scales_only_when_a_size_differs() {
        let v = VideoPlane::new(VideoFormat::Uyvy, 240, 320, 0x40_0000);
        let s = |out_w, out_h| Scale {
            out_w,
            out_h,
            ..Scale::NONE
        };
        assert!(!v.scales(Scale::NONE));
        assert!(!v.scales(s(240, 320)));
        assert!(!v.scales(s(240, 0)));
        assert!(!v.scales(s(0, 320)));
        assert!(v.scales(s(241, 320)));
        assert!(v.scales(s(240, 319)));
        assert!(v.scales(s(480, 0)));
        assert!(v.scales(s(0, 160)));
        // A placed 1:1 plane doesn't scale.
        assert!(!v.scales(Scale {
            x: 100,
            y: 100,
            ..Scale::NONE
        }));
    }

    #[test]
    #[should_panic(expected = "unaligned")]
    fn rejects_unaligned_video() {
        let mut v = VideoPlane::new(VideoFormat::Uyvy, 480, 640, 0x40_0000);
        v.offset += 8;
        let _ = v.registers(Layer::SOLO, false);
    }

    /// R952: the plane goes on in the vertical blanking, and the cursor's
    /// underrun flag is cleared after (the graphics stream's left alone);
    /// the underrun bits as found are returned for the log.
    #[test]
    fn the_cursor_goes_on_in_the_blanking_and_its_underrun_is_cleared() {
        let mut bus = MockBus::new();
        bus.preset(crate::reg::GSCADR, 0x8000_0000);
        bus.preset(reg::VSCADR, 0x0100_0000);
        bus.preset(crate::reg::DVLNUM, 641);
        bus.preset(crate::reg::DINTRS, 1 << 6 | 1 << 4 | 1);
        let pic = CursorPic { at: 0x40, side: 32 };
        let under = cursor_show(&mut bus, pic, 5, 5, 0xFF);
        assert_eq!(under, 1 << 6 | 1 << 4);
        // the enable written, then DINTRS written back without bit 6
        let w = bus.writes();
        let on = w.iter().position(|&(r, _)| r == reg::HCCTRL).unwrap();
        let ack = w
            .iter()
            .rposition(|&(r, _)| r == crate::reg::DINTRS)
            .unwrap();
        assert!(ack > on);
        assert_eq!(w[ack].1, 1 << 4 | 1);
    }

    #[test]
    fn the_cursor_is_written_as_run_blend_0008_showed_it() {
        // step 16's cursor: 64 square ARGB4444 with pixel alpha at
        // (100, 200), HCCTRL 0x8E0E8000, HCSIZE 0x40070007, HCPOS
        // 0x000640C8, plane alpha 0xFF; the graphics plane solo in the
        // bottom slot, the video plane parked in the middle
        let mut bus = MockBus::new();
        bus.preset(crate::reg::GSCADR, 0x8000_0000);
        bus.preset(reg::VSCADR, 0x0100_0000);
        let pic = CursorPic {
            at: 0x0E_8000 * 16,
            side: 64,
        };
        cursor_show(&mut bus, pic, 100, 200, 0xFF);
        assert_eq!(bus.value(reg::HCCTRL), 0x8E0E_8000);
        assert_eq!(bus.value(reg::HCSIZE), 0x4007_0007);
        assert_eq!(bus.value(reg::HCPOS), 0x0006_40C8);
        assert_eq!(bus.value(reg::HCBADR), 0xFF00_0000);
        // the pointer's 32 square: code 3 (step 17's size)
        cursor_show(&mut bus, CursorPic { at: 0x40, side: 32 }, 0, 0, 0x80);
        assert_eq!(bus.value(reg::HCSIZE), 0x4003_0003);
        assert_eq!(bus.value(reg::HCCTRL) & 0x7F_FFFF, 4);
        // moving: the place and the alpha, nothing else
        let before = bus.writes().len();
        cursor_move(&mut bus, 479, 639, 0x40);
        let w = &bus.writes()[before..];
        assert_eq!(w.len(), 2);
        assert_eq!(bus.value(reg::HCPOS), 479 << 12 | 639);
        assert_eq!(bus.value(reg::HCBADR), 0x4000_0000);
        // hidden: off, its slot (top) clear of the others' already
        cursor_hide(&mut bus);
        assert_eq!(bus.value(reg::HCCTRL) >> 31, 0);
        assert_eq!(bus.value(reg::HCSIZE) >> 29, 2);
        // a graphics plane on top: the cursor takes the slot left free
        let mut bus = MockBus::new();
        bus.preset(crate::reg::GSCADR, 0x8000_0000 | 2 << 24);
        bus.preset(reg::VSCADR, 0x0100_0000);
        cursor_show(&mut bus, pic, 1, 1, 0xFF);
        assert_eq!(bus.value(reg::HCSIZE) >> 29, 0);
        // every cursor register is put back on the way out
        for o in [reg::HCCTRL, reg::HCSIZE, reg::HCPOS, reg::HCBADR] {
            assert!(TOUCHED.contains(&o), "{o:#x}");
        }
    }

    #[test]
    fn solo_turns_off_video_and_cursor_without_needless_writes() {
        let mut bus = MockBus::new();
        bus.preset(crate::reg::GSCADR, 0x8000_0000); // WM's: already solo
        bus.preset(reg::VSCADR, 0x0100_0000); // WM's: stream off
        bus.preset(reg::HCCTRL, 0x0600_0000);
        bus.preset(reg::HCSIZE, 0x4000_0000); // WM's: the cursor on top
        solo(&mut bus);
        assert!(bus.writes().is_empty(), "no flicker on WM's state");

        let mut bus = MockBus::new();
        bus.preset(
            crate::reg::GSCADR,
            0x8000_0000 | (3 << 27) | (1 << 24) | 0x1_0000,
        );
        bus.preset(reg::VSCADR, 0x8000_0000 | 0x5_0000);
        bus.preset(reg::HCCTRL, 0x8600_0000);
        bus.preset(reg::HCSIZE, 0x4000_0000);
        solo(&mut bus);
        assert_eq!(bus.value(crate::reg::GSCADR), 0x8001_0000);
        // The hidden video plane parked out of the graphics plane's slot
        // (it sat in the bottom one: GC2DC run 2).
        assert_eq!(bus.value(reg::VSCADR), 0x0105_0000);
        assert_eq!(bus.value(reg::HCCTRL), 0x0600_0000);
    }

    /// R606's guard (runs blend-0009, blend-0010): whatever slots the
    /// three planes start in, a hidden cursor ends in a slot of its own,
    /// only its slot bits change, and a shown cursor is never moved.
    #[test]
    fn a_hidden_cursor_never_shares_a_slot() {
        for gs in 0..3u32 {
            for vs in 0..3u32 {
                for cs in 0..3u32 {
                    for (von, con) in [(false, false), (true, false), (false, true), (true, true)] {
                        let mut bus = MockBus::new();
                        let g = 0x8000_0000 | (gs << 24) | 0x1_0000;
                        let size = (cs << 29) | 0x0007_0007;
                        bus.preset(crate::reg::GSCADR, g);
                        bus.preset(reg::VSCADR, (u32::from(von) << 31) | (vs << 24));
                        bus.preset(reg::HCCTRL, u32::from(con) << 31 | 0x0E0E_8000);
                        bus.preset(reg::HCSIZE, size);
                        park_hidden_video(&mut bus);
                        let got = bus.value(reg::HCSIZE);
                        let v = SCADR_BLEND_POS.extract(bus.value(reg::VSCADR));
                        let c = HCSIZE_SLOT.extract(got);
                        assert_eq!(got & !(3 << 29), size & !(3 << 29), "only the slot");
                        assert_eq!(bus.value(crate::reg::GSCADR), g);
                        if con {
                            assert_eq!(got, size, "a shown cursor is the caller's");
                        } else {
                            assert!(c != gs && c != v && c < 3, "{gs} {vs} {cs} {von}: {c}");
                            if cs != gs && cs != v {
                                assert_eq!(got, size, "apart already: not written");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_hidden_video_plane_never_shares_the_graphics_planes_slot() {
        // Every slot of each plane, the video stream on and off.
        for gs in 0..3u32 {
            for vs in 0..3u32 {
                for on in [false, true] {
                    let mut bus = MockBus::new();
                    let g = 0x8000_0000 | (gs << 24) | 0x1_0000;
                    let v = (u32::from(on) << 31) | (vs << 24) | (2 << 27) | 0x5_0000;
                    bus.preset(crate::reg::GSCADR, g);
                    bus.preset(reg::VSCADR, v);
                    bus.preset(reg::HCCTRL, 0x8000_0000); // a shown cursor: left alone
                    park_hidden_video(&mut bus);
                    let got = bus.value(reg::VSCADR);
                    assert_eq!(bus.value(crate::reg::GSCADR), g, "graphics untouched");
                    if on || vs != gs {
                        assert_eq!(got, v, "{gs} {vs} {on}: left alone");
                        assert!(bus.writes().is_empty());
                    } else {
                        let want = if gs == 1 { 0 } else { 1 };
                        assert_eq!(SCADR_BLEND_POS.extract(got), want, "{gs} {vs}");
                        assert_eq!(got & !(3 << 24), v & !(3 << 24), "only the slot moves");
                    }
                }
            }
        }
    }

    #[test]
    fn snapshot_restores_everything_video_off_first() {
        let mut bus = MockBus::new();
        for (i, &o) in TOUCHED.iter().enumerate() {
            bus.preset(o, 0x8000_0000 | i as u32);
        }
        let snap = Snapshot::take(&mut bus);
        assert_eq!(snap.get(reg::VOVRCLK), Some(0x8000_0001));
        let mut bus = MockBus::new();
        snap.restore(&mut bus);
        let w = bus.writes();
        assert_eq!(w.first(), Some(&(reg::VSCADR, 0)));
        assert_eq!(w.last(), Some(&(reg::VSCADR, 0x8000_0000)));
        for (i, &o) in TOUCHED.iter().enumerate() {
            assert_eq!(bus.value(o), 0x8000_0000 | i as u32);
        }
    }

    #[test]
    fn scale_to_sets_bit_27_whenever_the_height_scales() {
        let v = VideoPlane::new(VideoFormat::Uyvy, 480, 640, 0x40_0000);
        // Height changed (down or up): bit 27 on, four taps.
        for out_h in [320, 480, 639, 641, 1280] {
            let s = v.scale_to(480, out_h, 0, 0);
            assert!(s.ur_c && s.taps == 4, "{out_h}");
        }
        // Height kept (as is, or 0 = the source's): off, width alone.
        for (out_w, out_h) in [(240, 640), (240, 0), (480, 640), (0, 0)] {
            assert!(!v.scale_to(out_w, out_h, 0, 0).ur_c, "{out_w} {out_h}");
        }
        assert_eq!(v.scale_to(240, 320, 1, 2).filter, ScalerFilter::Designed);
        // Enlarging 2x through scale_to loads R79's fitted set (the
        // ruling 2026-10-29); any other enlargement our own table for it.
        // Each starts where its scale belongs.
        let up = v.scale_to(960, 1280, 0, 0);
        assert_eq!(
            v.filter_words(up)[1..],
            Filter::from_2x(filter::FIT_2X_H, filter::FIT_2X_V).words()[1..]
        );
        assert_eq!(v.filter_words(up)[0], (reg::SVCTRL, 0));
        let first =
            |s: Scale| SHCTRL_HINITIAL.extract(v.registers_scaled(Layer::SOLO, false, s)[6].1);
        assert_eq!(
            first(up),
            (4 << 11) - 384,
            "a quarter pixel before the first"
        );
        // Linux's own set, and a picture shown as it is, stay as they were.
        let linux = Scale {
            filter: ScalerFilter::Mbxfb,
            ..up
        };
        assert_eq!(first(linux), 4 << 11);
        assert_eq!(first(v.scale_to(480, 640, 0, 0)), 0);
        assert_eq!(v.filter_words(v.scale_to(480, 640, 0, 0)), SCALER_FILTER);
        assert_ne!(v.filter_words(up), SCALER_FILTER);
        let up = v.scale_to(720, 960, 0, 0);
        assert_eq!(v.filter_words(up)[1..], filter::UP[0].1.words()[1..]);
        assert_eq!(
            (v.scale_to(240, 320, 1, 2).x, v.scale_to(240, 320, 1, 2).y),
            (1, 2)
        );
    }
}
