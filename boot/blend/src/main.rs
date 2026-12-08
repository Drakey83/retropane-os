//! Test image: plane blending at scan-out (overnight item 60). The
//! wallpaper goes in the 2700G's video plane (YUV), a glass panel with text
//! in the graphics plane with per-pixel alpha, and the display controller
//! mixes them as it scans out. Six stages ([`blendtest`]), each labelled
//! on screen and held [`STAGE_SECONDS`] so the owner can photograph it:
//! A video 4:2:2 + UI ARGB4444, B 4:2:0 + ARGB4444, C 4:2:0 + ARGB8888,
//! D as C with the video gamma bit off, E 4:2:0 + dithered ARGB4444, F as
//! E but drawn through `rp-gfx` (a RAM layer in the scratch region, dirty
//! flushes): the OS's own path, which should look identical to E. It
//! checks in with the hardware watchdog, since all six outlast the
//! deadline the loader sets at launch.
//!
//! The run log gets the display registers as found and, per stage, read
//! back after programming (do they hold what was written?). Every register
//! it changes is put back before it returns, and the loader takes the
//! screen with `Display::adopt` anyway, so even a crash here leaves the
//! loader's screen visible. Uses 2700G memory from 1 MiB up only; never
//! touches flash or the cards.
//!
//! [`blendtest`]: rp_drv_mbx_display::blendtest

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed (serial and run log) with the stage letter once a stage is up.
pub const MARKER: &str = "RETROPANE-BLEND-";
/// How long each stage stays up, unless the build sets `RP_BLEND_SECONDS`.
pub const STAGE_SECONDS: u32 = 15;
/// Which stages to show (letters), unless the build sets `RP_BLEND_STAGES`
/// (e.g. `RP_BLEND_STAGES=CDE RP_BLEND_SECONDS=20 cargo xtask load
/// rp-blend` to look at a few for longer).
pub const STAGES: &str = match option_env!("RP_BLEND_STAGES") {
    Some(s) => s,
    None => "ABCDEF",
};

/// The seconds per stage this build uses.
#[must_use]
pub fn stage_seconds() -> u32 {
    option_env!("RP_BLEND_SECONDS")
        .and_then(|s| s.parse().ok())
        .filter(|&n| (1..=60).contains(&n))
        .unwrap_or(STAGE_SECONDS)
}

/// The gate's P9/V5 run (`RP_BLEND_SCALE`, 2026-10-24): stage A's 4:2:2
/// wallpaper shown through the video plane's scaler and placed, each step
/// labelled with what should be seen and held [`stage_seconds`], the
/// display's under/overrun bits counted over it (the unattended part);
/// whether the picture is right is the owner's eye (the watched part).
pub const SCALE: bool = option_env!("RP_BLEND_SCALE").is_some();

/// Run P9d (`RP_BLEND_FILTER`, 2026-10-25, gate V5): the scaler filter's
/// format proven and a fitted one judged on a stripe pattern
/// (`blendtest::FILTER_STEPS`), then the graphics plane doubled (R16).
/// Watched: each step's picture is the owner's eye; the filter words read
/// back and the underrun bits are logged.
pub const FILTER: bool = option_env!("RP_BLEND_FILTER").is_some();

/// Run P9e (`RP_BLEND_FILTER2`, 2026-10-25, after P9d's photos): three
/// shrink filters' strengths at 3/4 size on the stripes and on the
/// wallpaper (`blendtest::FILTER2_STEPS`), for the owner's eye; then the
/// default scale (bit 27) at half height. Watched.
pub const FILTER2: bool = option_env!("RP_BLEND_FILTER2").is_some();

/// Run P10 (`RP_BLEND_PLANES`; device build `RP_BLEND_PLANES=1 cargo xtask
/// codegen-variant rp-blend planes`; gate V6, V7, V16): what the display
/// controller's planes can do that no run has shown: the graphics plane's
/// inverse alpha, colour key (value, mask, source bit) and 8-bit indexed
/// format with its palette, the video plane's colour key and its four
/// packed YUV orders, and the cursor plane. Watched: each step's picture
/// is the owner's eye, by its on-screen number ([`PLANE_STEPS`]); the
/// registers read back and the underrun bits are logged.
pub const PLANES: bool = option_env!("RP_BLEND_PLANES").is_some();

/// P10's steps: line 2 on screen (the name) and line 3 (the question).
pub const PLANE_STEPS: [(&str, &str); 22] = [
    ("CONTROL: 6 BLOCKS", "5 SEEN, BLUE ONE SEE-THROUGH?"),
    ("INVERSE ALPHA", "SOLID BLOCKS GONE, RED SHOWS?"),
    ("KEY FF00FF MASK FFFFFF", "MAGENTA BLOCK GONE?"),
    ("KEY F000F0 MASK F0F0F0", "MAGENTA BLOCK GONE?"),
    ("KEY F000F0 MASK 00F0F0", "WHICH BLOCKS ARE GONE?"),
    ("KEY FF00FF + BIT 29", "WHAT IS GONE NOW?"),
    ("KEY FF00FF MASK 000000", "ALL GONE, OR NONE?"),
    ("VIDEO PLANE KEY", "MAGENTA BLOCK NOW GREEN?"),
    ("8-BIT INDEXED + PALETTE", "RED-GREEN GRID, WHITE TEXT?"),
    ("INDEXED, PALETTE BIT OFF", "SAME, GREY, OR GARBAGE?"),
    ("ARGB4444 + PALETTE BIT", "AS STEP 1, OR COLORS OFF?"),
    ("YUV CODE C (U Y V Y)", "WALLPAPER, RIGHT COLORS?"),
    ("YUV CODE D (V Y U Y)", "WALLPAPER, RIGHT COLORS?"),
    ("YUV CODE E (Y U Y V)", "WALLPAPER, RIGHT COLORS?"),
    ("YUV CODE F (Y V Y U)", "WALLPAPER, RIGHT COLORS?"),
    ("CURSOR AT 100,200", "SQUARE WITH YELLOW X? SIZE?"),
    ("CURSOR SIZE CODE 3", "SMALLER? WHOLE X OR A PART?"),
    ("CURSOR AT 300,400 ALPHA 128", "MOVED, SEE-THROUGH?"),
    ("CURSOR KEY YELLOW", "YELLOW X GONE?"),
    ("CURSOR RGB332", "4 BARS RED GREEN BLUE WHITE?"),
    ("CURSOR BLINK FIELD 16", "DOES IT BLINK? HOW FAST?"),
    ("CURSOR SLOT 1, GRAPHICS 2", "CURSOR UNDER THE TEXT BAND?"),
];

/// Run P10b (`RP_BLEND_LUT`; device build `RP_BLEND_LUT=1 cargo xtask
/// codegen-variant rp-blend lut`; R601, gate V6, V16): what P10's photos
/// (run blend-0008) left open. The look-up table behind `GSCTRL` bit 31
/// is live (it blanked the indexed plane and darkened ARGB4444) but our
/// `GPLUT` writes did not load it: five ways of loading it, each read
/// back; then the 32 x 32 cursor from a 32-wide picture, the cursor half
/// under the label band with the graphics plane above it, and blend codes
/// 0-3 over a card of every alpha. Photographed: each step's number is on
/// screen (on the cursor plane where the table may blank the text).
pub const LUT: bool = option_env!("RP_BLEND_LUT").is_some();

/// P10b's steps: line 2 on screen (the name) and line 3 (what to see).
pub const LUT_STEPS: [(&str, &str); 12] = [
    ("INDEXED, TABLE OFF", "GRAY ROWS, WHITE TEXT"),
    ("TABLE ON, THEN LOADED", "RED-GREEN GRID?"),
    ("LOADED IN THE BLANK", "RED-GREEN GRID?"),
    ("COLOR HIGH, INDEX LOW", "RED-GREEN GRID?"),
    ("INDEX ONCE, THEN COLORS", "RED-GREEN GRID?"),
    ("EACH ENTRY TWICE", "RED-GREEN GRID?"),
    ("CURSOR 32, PICTURE 32 WIDE", "WHOLE SMALL X?"),
    ("CURSOR HALF UNDER THIS BAND", "ONLY ITS LOWER HALF?"),
    ("BLEND CODE 0", "BARS: WHICH SHOW?"),
    ("BLEND CODE 1", "BARS: WHICH SHOW?"),
    ("BLEND CODE 2 (PLANE ALPHA 128)", "BARS: WHICH SHOW?"),
    ("BLEND CODE 3 (PIXEL ALPHA)", "BARS FADE LEFT TO RIGHT?"),
];

/// Run P10c (`RP_BLEND_LUT2`; device build `RP_BLEND_LUT2=1 cargo xtask
/// codegen-variant rp-blend lut2`), what run blend-0009 left (R601): the
/// table loaded only for the chunks of the load that waited for a frame
/// event (three of eight landed), and the blend steps were garbled with
/// the plane alpha at 0x80 and the (off) cursor in the graphics plane's
/// slot. Step 1 measures which scan lines take a `GPLUT` write (each
/// write read back, tallied by `DVLNUM`), then loads the table by write,
/// read back, retry; the rest part the two suspects of the garble and
/// show blend codes 0-2.
pub const LUT2: bool = option_env!("RP_BLEND_LUT2").is_some();
/// P10c's steps: (label, what to look for).
pub const LUT2_STEPS: [(&str, &str); 7] = [
    (
        "TABLE: WRITE, READ BACK, RETRY",
        "RED-GREEN GRID, WHITE TEXT?",
    ),
    (
        "CODE 3, ALPHA FF, CURSOR SLOT 2",
        "BARS FADE LEFT TO RIGHT?",
    ),
    ("CODE 3, PLANE ALPHA 80", "GARBLED?"),
    ("CODE 3, CURSOR (OFF) IN SLOT 1", "GARBLED?"),
    ("BLEND CODE 0", "BARS: WHICH SHOW?"),
    ("BLEND CODE 1", "BARS: WHICH SHOW?"),
    ("BLEND CODE 2, PLANE ALPHA 80", "BARS: WHICH SHOW?"),
];
/// P10c's plane alpha, the cursor's slot and the blend code for step `i`
/// of [`LUT2_STEPS`] (the bar steps, 1-6).
#[must_use]
pub const fn lut2_blend(i: usize) -> (u32, u32, u32) {
    match i {
        2 => (0x80, 2, 3),
        3 => (0xFF, 1, 3),
        4 => (0xFF, 2, 0),
        5 => (0xFF, 2, 1),
        6 => (0x80, 2, 2),
        _ => (0xFF, 2, 3),
    }
}

/// P10b's blend card (ARGB4444) under the label band: sixteen bars across,
/// bar `k` with alpha `k`; white in the upper half, red in the lower.
#[must_use]
pub const fn alpha_bars(x: usize, y: usize) -> u16 {
    let a = (x * 16 / 480) as u16;
    a << 12 | if y < 368 { 0x0FFF } else { 0x0F00 }
}

/// One way of loading table entry `k` through `GPLUT`: the words to
/// write, in order (`form` as [`LUT_STEPS`] 1-5 name them; forms 1 and 2
/// write the same word and differ in when).
#[must_use]
pub const fn lut_words(form: usize, k: u32) -> [Option<u32>; 2] {
    let rgb = palette(k);
    match form {
        3 => [Some(rgb << 8 | k), None],
        4 => [Some(rgb), None],
        5 => [Some(k << 24 | rgb), Some(k << 24 | rgb)],
        _ => [Some(k << 24 | rgb), None],
    }
}

/// P10's test card on the graphics plane (ARGB4444), below the label
/// band: six blocks, or `None` where the plane stays clear. Magenta,
/// white and green are opaque; blue is half see-through; red has alpha 0
/// (invisible unless the alpha is ignored or inverted); the last is
/// magenta with its red one step lower (what a colour key's mask tells
/// apart).
#[must_use]
pub const fn card(x: usize, y: usize) -> Option<u16> {
    let col = if x >= 30 && x < 230 {
        0
    } else if x >= 250 && x < 450 {
        1
    } else {
        return None;
    };
    let row = if y >= 120 && y < 220 {
        0
    } else if y >= 240 && y < 340 {
        1
    } else if y >= 360 && y < 460 {
        2
    } else {
        return None;
    };
    Some([[0xFF0F, 0xFFFF], [0x800F, 0x0F00], [0xF0F0, 0xFE0F]][row][col])
}

/// The indexed plane's palette entry `i` (RGB888): the grid's cell (row
/// `i / 16`, column `i % 16`) is red by its column and green by its row
/// over half blue; 0 is the band's dark blue and 255 white (the text).
#[must_use]
pub const fn palette(i: u32) -> u32 {
    match i {
        0 => 0x10_1020,
        255 => 0xFF_FFFF,
        _ => (i % 16 * 17) << 16 | (i / 16 * 17) << 8 | 0x80,
    }
}

/// One packed 4:2:2 pixel pair, stored as `U Y0 V Y1` (code C, the order
/// every run so far has shown), in the byte order of `VSCTRL` format
/// `code` (mbxfb's names: D `V Y0 U Y1`, E `Y0 U Y1 V`, F `Y0 V Y1 U`).
#[must_use]
pub const fn repack([u, y0, v, y1]: [u8; 4], code: u32) -> [u8; 4] {
    match code {
        0xD => [v, y0, u, y1],
        0xE => [y0, u, y1, v],
        0xF => [y0, v, y1, u],
        _ => [u, y0, v, y1],
    }
}

/// The cursor's 64 x 64 ARGB4444 picture: a white border, a yellow X on
/// half see-through black, a red square in the top left corner (which
/// way up, and how much of it shows at a smaller size).
#[must_use]
pub const fn cursor(x: usize, y: usize) -> u16 {
    if x < 8 && y < 8 {
        0xFF00
    } else if x < 2 || y < 2 || x >= 62 || y >= 62 {
        0xFFFF
    } else if x.abs_diff(y) < 3 || x.abs_diff(63 - y) < 3 {
        0xFFF0
    } else {
        0x8000
    }
}

/// One scaler step: its name, what to expect, the source (x, y, w, h)
/// inside the 480 x 640 wallpaper, and the output (w, h, x, y, taps).
pub struct ScaleStep {
    /// Line 2 on screen.
    pub name: &'static str,
    /// Line 3 on screen: what the owner should see.
    pub expect: &'static str,
    /// The source rectangle in the wallpaper.
    pub src: (u16, u16, u16, u16),
    /// The output size (0: the source's), place and vertical taps.
    pub out: (u16, u16, u16, u16, u8),
    /// `SPOCTRL` bit 27 as Windows Mobile sets it (`layers::Scale::ur_c`).
    pub ur_c: bool,
}

/// The steps, in order.
pub const SCALE_STEPS: [ScaleStep; 9] = [
    ScaleStep {
        name: "1:1 FULL (CONTROL)",
        expect: "THE WALLPAPER, NORMAL",
        src: (0, 0, 480, 640),
        out: (0, 0, 0, 0, 1),
        ur_c: false,
    },
    ScaleStep {
        name: "QUARTER UP 2X, 4 TAP",
        expect: "TOP LEFT SKY FILLS ALL",
        src: (0, 0, 240, 320),
        out: (480, 640, 0, 0, 4),
        ur_c: false,
    },
    ScaleStep {
        name: "QUARTER UP 2X, 1 TAP",
        expect: "SAME, ROWS BLOCKIER?",
        src: (0, 0, 240, 320),
        out: (480, 640, 0, 0, 1),
        ur_c: false,
    },
    ScaleStep {
        name: "HALF SIZE AT 120,160",
        expect: "SMALL, CENTRED, GREEN AROUND",
        src: (0, 0, 480, 640),
        out: (240, 320, 120, 160, 4),
        ur_c: false,
    },
    ScaleStep {
        name: "3/4 SIZE AT 60,80",
        expect: "3/4 SIZE, GREEN BORDER",
        src: (0, 0, 480, 640),
        out: (360, 480, 60, 80, 4),
        ur_c: false,
    },
    ScaleStep {
        name: "BARS 1:1 AT 240,320",
        expect: "BARS, BOTTOM RIGHT QUARTER",
        src: (0, 400, 240, 240),
        out: (0, 0, 240, 320, 1),
        ur_c: false,
    },
    // Run 1 (2026-10-24): the video stream underran (DINTRS bit 5) on
    // steps 3-5 and never on 2 or 6; Windows Mobile's bit 27 tried on each.
    ScaleStep {
        name: "UP 2X 1 TAP + WM BIT 27",
        expect: "AS STEP 3",
        src: (0, 0, 240, 320),
        out: (480, 640, 0, 0, 1),
        ur_c: true,
    },
    ScaleStep {
        name: "HALF + WM BIT 27",
        expect: "AS STEP 4",
        src: (0, 0, 480, 640),
        out: (240, 320, 120, 160, 4),
        ur_c: true,
    },
    ScaleStep {
        name: "3/4 + WM BIT 27",
        expect: "AS STEP 5",
        src: (0, 0, 480, 640),
        out: (360, 480, 60, 80, 4),
        ur_c: true,
    },
];

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_mbx_display::blendtest::{self, Stage};
    use rp_drv_mbx_display::layers::{self, Snapshot};
    use rp_drv_mbx_display::{Display, reg};
    use rp_drv_pxa_uart::PxaUart;
    use rp_hal_api::RegisterBus;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices::RunLog;

    use rp_image::crash;

    rp_image::entry!(main);

    /// Registers worth recording, as found and per stage.
    const SHOWN: [(&str, usize); 6] = [
        ("VOVRCLK", layers::reg::VOVRCLK),
        ("VSCTRL", layers::reg::VSCTRL),
        ("VSCADR", layers::reg::VSCADR),
        ("VUBASE", layers::reg::VUBASE),
        ("GSCTRL", reg::GSCTRL),
        ("GSCADR", reg::GSCADR),
    ];

    fn record<B: RegisterBus>(regs: &mut B, what: &str) {
        let _ = write!(RunLog, "{what}:");
        for (name, off) in SHOWN {
            let _ = write!(RunLog, " {name} {:08X}", regs.read32(off));
        }
        let _ = writeln!(RunLog);
    }

    /// The label plane (ARGB4444, past stage F's): clear but a dark band
    /// at the top with three lines of big text.
    const LABEL_AT: usize = 0xB0_0000;
    const LABEL_BAND: usize = 96;

    fn label(vram: &mut [u8], lines: [&str; 3]) {
        use rp_drv_mbx_display::font;
        const W: usize = blendtest::W;
        let mut row = [0u8; W * 2];
        for y in 0..blendtest::H {
            for x in 0..W {
                let mut c: u16 = if y < LABEL_BAND { 0xF112 } else { 0 };
                for (k, text) in lines.iter().enumerate() {
                    let (scale, top) = if k == 0 {
                        (3, 6)
                    } else {
                        (2, 36 + (k - 1) * 26)
                    };
                    let (cw, ch) = ((font::WIDTH + 1) * scale, font::HEIGHT * scale);
                    if y < top || y >= top + ch || x < 8 {
                        continue;
                    }
                    if let Some(g) = text.chars().nth((x - 8) / cw) {
                        let (gx, gy) = ((x - 8) % cw / scale, (y - top) / scale);
                        if gx < font::WIDTH
                            && font::glyph(g)[gy] & (1 << (font::WIDTH - 1 - gx)) != 0
                        {
                            c = 0xFFFF;
                        }
                    }
                }
                row[x * 2..x * 2 + 2].copy_from_slice(&c.to_le_bytes());
            }
            let at = LABEL_AT + y * W * 2;
            vram[at..at + W * 2].copy_from_slice(&row);
        }
    }

    const CARD2_AT: usize = 0xC0_0000;
    const YUV2_AT: usize = 0xD0_0000;
    const IDX_AT: usize = 0xE0_0000;
    const CUR_AT: usize = 0xE8_0000;
    const CUR8_AT: usize = 0xE8_4000;

    /// The display registers P10 changes that [`Snapshot`] doesn't hold:
    /// the cursor's size, place, blend and key mask, the video key mask.
    const PLANE_EXTRA: [(&str, usize); 5] = [
        ("HCSIZE", 0x2110),
        ("HCPOS", 0x2120),
        ("HCBADR", 0x2130),
        ("HCCKMSK", 0x2140),
        ("VCMSK", 0x2044),
    ];
    const GPLUT: usize = 0x2150;

    /// Holds the step [`super::stage_seconds`], counting frame events and
    /// under/overrun polls; one log line.
    fn hold<B: RegisterBus>(d: &mut Display<B>, run: &str, i: usize, n: usize, name: &str) {
        use rp_drv_mbx_display::{ack_events, event};
        let _ = ack_events(d.regs(), event::UNDER_OVERRUN | event::VEVENT0);
        let (mut frames, mut faults, mut fault_polls) = (0u32, 0u32, 0u32);
        for _ in 0..super::stage_seconds() * 100 {
            rt::delay_us(10_000);
            let s = ack_events(d.regs(), event::UNDER_OVERRUN | event::VEVENT0);
            frames += u32::from(s & event::VEVENT0 != 0);
            if s & event::UNDER_OVERRUN != 0 {
                faults |= s & event::UNDER_OVERRUN;
                fault_polls += 1;
            }
            rt::check_in();
        }
        let _ = writeln!(
            RunLog,
            "{run} step {}/{n} {name}: frame events in {} polls of 10 ms: {frames}, under/overrun in {fault_polls} (bits {faults:08X})",
            i + 1,
            super::stage_seconds() * 100,
        );
    }

    /// Text for an 8-bit plane: index 255 on a band of index 0, as
    /// [`label`]'s.
    fn label8(vram: &mut [u8], at: usize, lines: [&str; 3]) {
        use rp_drv_mbx_display::font;
        const W: usize = blendtest::W;
        for y in 0..LABEL_BAND {
            let mut row = [0u8; W];
            for (k, text) in lines.iter().enumerate() {
                let (scale, top) = if k == 0 {
                    (3, 6)
                } else {
                    (2, 36 + (k - 1) * 26)
                };
                let (cw, ch) = ((font::WIDTH + 1) * scale, font::HEIGHT * scale);
                if y < top || y >= top + ch {
                    continue;
                }
                for (x, px) in row.iter_mut().enumerate().skip(8) {
                    if let Some(g) = text.chars().nth((x - 8) / cw) {
                        let (gx, gy) = ((x - 8) % cw / scale, (y - top) / scale);
                        if gx < font::WIDTH
                            && font::glyph(g)[gy] & (1 << (font::WIDTH - 1 - gx)) != 0
                        {
                            *px = 255;
                        }
                    }
                }
            }
            vram[at + y * W..at + (y + 1) * W].copy_from_slice(&row);
        }
    }

    /// Run P10's steps ([`super::PLANE_STEPS`]): each programmed from the
    /// same start (the wallpaper in the video plane, the label and test
    /// card in the graphics plane over it), then its own register words,
    /// read back and logged, held, and the cursor switched off again.
    fn plane_steps<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{Blend, Layer, Slot, VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        let (_, wall) = Stage::A.planes();
        d.regs().write32(layers::reg::BGCOLOR, 0x0000_6020);
        let extra: [u32; 5] = core::array::from_fn(|k| d.regs().read32(PLANE_EXTRA[k].1));
        let _ = write!(RunLog, "P10 found:");
        for ((name, _), v) in PLANE_EXTRA.iter().zip(&extra) {
            let _ = write!(RunLog, " {name} {v:08X}");
        }
        let _ = writeln!(RunLog);

        // What the steps show, drawn once. The card as an opaque picture
        // for the video plane: its blocks on dark grey, every alpha 15.
        for y in 0..H {
            let mut row = [0u8; W * 2];
            for x in 0..W {
                let c = super::card(x, y).unwrap_or(0x0333) | 0xF000;
                row[2 * x..2 * x + 2].copy_from_slice(&c.to_le_bytes());
            }
            vram[CARD2_AT + y * W * 2..][..W * 2].copy_from_slice(&row);
        }
        // The indexed picture: a 16 x 16 grid of every index under the band.
        for y in LABEL_BAND..H {
            let mut row = [0u8; W];
            for (x, px) in row.iter_mut().enumerate() {
                let cell = (y - LABEL_BAND) * 16 / (H - LABEL_BAND) * 16 + x * 16 / W;
                *px = cell.clamp(1, 254) as u8;
            }
            vram[IDX_AT + y * W..][..W].copy_from_slice(&row);
        }
        for y in 0..64 {
            for x in 0..64 {
                let at = CUR_AT + (y * 64 + x) * 2;
                vram[at..at + 2].copy_from_slice(&super::cursor(x, y).to_le_bytes());
                vram[CUR8_AT + y * 64 + x] = [0xE0, 0x1C, 0x03, 0xFF][x / 16];
            }
        }

        let label_plane = Plane {
            format: PixelFormat::Argb4444,
            width: W as u16,
            height: H as u16,
            offset: LABEL_AT,
            stride: W * 2,
        };
        let n = super::PLANE_STEPS.len();
        for (i, (name, expect)) in super::PLANE_STEPS.iter().enumerate() {
            let mut head = [0u8; 32];
            let mut l = Buf(&mut head, 0);
            let _ = write!(l, "STEP {} OF {n} (P10)", i + 1);
            let len = l.1;
            let head = core::str::from_utf8(&head[..len]).unwrap_or("STEP");
            // The start every step shares.
            label(vram, [head, name, expect]);
            if i != 7 {
                for y in LABEL_BAND..H {
                    for x in 0..W {
                        if let Some(c) = super::card(x, y) {
                            let at = LABEL_AT + (y * W + x) * 2;
                            vram[at..at + 2].copy_from_slice(&c.to_le_bytes());
                        }
                    }
                }
            }
            d.show_video(&wall, blendtest::VIDEO);
            d.set_graphics(&label_plane, blendtest::GRAPHICS);
            let key = |d: &mut Display<B>, key: u32, mask: u32, bits: u32| {
                let r = d.regs();
                let b = r.read32(reg::GBBASE);
                r.write32(reg::GBBASE, b & 0xFF00_0000 | key);
                let m = r.read32(reg::GDRCTRL);
                r.write32(reg::GDRCTRL, m & 0xFF00_0000 | mask);
                let a = r.read32(reg::GSCADR);
                r.write32(reg::GSCADR, a | bits);
            };
            // The cursor: (format, blend, place, size code, slot, global
            // alpha, key bits and key).
            let show_cursor = |d: &mut Display<B>,
                               (fmt, at): (u32, usize),
                               blend: u32,
                               (x, y): (u32, u32),
                               size: u32,
                               slot: u32,
                               alpha: u32,
                               key: Option<u32>,
                               blink: u32| {
                let r = d.regs();
                r.write32(0x2110, slot << 29 | size << 16 | size);
                r.write32(0x2120, blink << 24 | x << 12 | y);
                r.write32(0x2130, alpha << 24 | key.unwrap_or(0));
                r.write32(0x2140, 0x00FF_FFFF);
                r.write32(
                    layers::reg::HCCTRL,
                    1 << 31
                        | u32::from(key.is_some()) << 29
                        | blend << 26
                        | fmt << 23
                        | (at / 16) as u32,
                );
            };
            let argb = (4u32, CUR_AT);
            match i {
                1 => {
                    let a = d.regs().read32(reg::GSCADR);
                    d.regs().write32(reg::GSCADR, a & !(3 << 27) | 1 << 27);
                }
                2 => key(d, 0x00FF_00FF, 0x00FF_FFFF, 1 << 30),
                3 => key(d, 0x00F0_00F0, 0x00F0_F0F0, 1 << 30),
                4 => key(d, 0x00F0_00F0, 0x0000_F0F0, 1 << 30),
                5 => key(d, 0x00FF_00FF, 0x00FF_FFFF, 3 << 29),
                6 => key(d, 0x00FF_00FF, 0, 1 << 30),
                7 => {
                    let card = VideoPlane::new(VideoFormat::Argb4444, W as u16, H as u16, CARD2_AT);
                    d.show_video(&card, blendtest::VIDEO);
                    let r = d.regs();
                    let b = r.read32(layers::reg::VBBASE);
                    r.write32(layers::reg::VBBASE, b & 0xFF00_0000 | 0x00FF_00FF);
                    r.write32(0x2044, 0x00FF_FFFF);
                    let a = r.read32(layers::reg::VSCADR);
                    r.write32(layers::reg::VSCADR, a | 1 << 30);
                }
                8 | 9 => {
                    label8(vram, IDX_AT, [head, name, expect]);
                    d.hide_video();
                    // The plane's five registers as `Plane::registers`
                    // builds them, with format code 0 and 480-byte rows.
                    d.set_graphics(
                        &Plane {
                            format: PixelFormat::Argb4444,
                            width: W as u16,
                            height: H as u16,
                            offset: IDX_AT,
                            stride: W,
                        },
                        Layer {
                            slot: Slot::Bottom,
                            blend: Blend::Opaque,
                        },
                    );
                    let r = d.regs();
                    for k in 0..256u32 {
                        r.write32(GPLUT, k << 24 | super::palette(k));
                    }
                    let g = r.read32(reg::GSCTRL);
                    r.write32(reg::GSCTRL, g & !(0x1F << 27) | u32::from(i == 8) << 31);
                }
                10 => {
                    let g = d.regs().read32(reg::GSCTRL);
                    d.regs().write32(reg::GSCTRL, g | 1 << 31);
                }
                11..=14 => {
                    let code = 0xC + (i as u32 - 11);
                    for k in (0..W * H * 2).step_by(4) {
                        let px = [
                            vram[wall.offset + k],
                            vram[wall.offset + k + 1],
                            vram[wall.offset + k + 2],
                            vram[wall.offset + k + 3],
                        ];
                        vram[YUV2_AT + k..YUV2_AT + k + 4]
                            .copy_from_slice(&super::repack(px, code));
                    }
                    let v = VideoPlane::new(VideoFormat::Uyvy, W as u16, H as u16, YUV2_AT);
                    d.show_video(&v, blendtest::VIDEO);
                    // The format changed with the stream off, as a set-up.
                    let r = d.regs();
                    let a = r.read32(layers::reg::VSCADR);
                    r.write32(layers::reg::VSCADR, a & !(1 << 31));
                    let c = r.read32(layers::reg::VSCTRL);
                    r.write32(layers::reg::VSCTRL, c & !(0xF << 27) | code << 27);
                    r.write32(layers::reg::VSCADR, a);
                }
                15 => show_cursor(d, argb, 3, (100, 200), 7, 2, 0xFF, None, 0),
                16 => show_cursor(d, argb, 3, (100, 200), 3, 2, 0xFF, None, 0),
                17 => show_cursor(d, argb, 2, (300, 400), 7, 2, 0x80, None, 0),
                18 => show_cursor(d, argb, 3, (100, 200), 7, 2, 0xFF, Some(0x00FF_FF00), 0),
                19 => show_cursor(d, (3, CUR8_AT), 0, (100, 200), 7, 2, 0xFF, None, 0),
                20 => show_cursor(d, argb, 3, (100, 200), 7, 2, 0xFF, None, 16),
                21 => {
                    show_cursor(d, argb, 3, (100, 20), 7, 1, 0xFF, None, 0);
                    let a = d.regs().read32(reg::GSCADR);
                    d.regs().write32(reg::GSCADR, a & !(3 << 24) | 2 << 24);
                }
                _ => {}
            }
            record(d.regs(), name);
            let _ = write!(
                RunLog,
                "P10 read back: GBBASE {:08X} GDRCTRL {:08X} VBBASE {:08X} HCCTRL {:08X}",
                d.regs().read32(reg::GBBASE),
                d.regs().read32(reg::GDRCTRL),
                d.regs().read32(layers::reg::VBBASE),
                d.regs().read32(layers::reg::HCCTRL)
            );
            for (name, off) in PLANE_EXTRA {
                let _ = write!(RunLog, " {name} {:08X}", d.regs().read32(off));
            }
            let _ = writeln!(RunLog);
            hold(d, "P10", i, n, name);
            // Off again before the next step's start.
            d.regs().write32(layers::reg::HCCTRL, 0);
            let a = d.regs().read32(layers::reg::VSCADR);
            d.regs().write32(layers::reg::VSCADR, a & !(1 << 30));
        }
        for ((_, off), v) in PLANE_EXTRA.iter().zip(extra) {
            d.regs().write32(*off, v);
        }
        d.hide_video();
    }

    /// Run P10b's steps ([`super::LUT_STEPS`]), each held
    /// [`super::stage_seconds`] with its registers and `GPLUT` read-backs
    /// logged; the step's number is drawn on the cursor plane (top right)
    /// through the table steps, whose text the table may blank.
    fn lut_steps<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{Blend, Layer, Slot};
        use rp_drv_mbx_display::{PixelFormat, Plane, ack_events, event, font};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const CUR32_AT: usize = CUR_AT + 0x2000;
        let (_, wall) = Stage::A.planes();
        d.regs().write32(layers::reg::BGCOLOR, 0x0000_6020);
        let extra: [u32; 5] = core::array::from_fn(|k| d.regs().read32(PLANE_EXTRA[k].1));
        for y in LABEL_BAND..H {
            let mut row = [0u8; W];
            for (x, px) in row.iter_mut().enumerate() {
                let cell = (y - LABEL_BAND) * 16 / (H - LABEL_BAND) * 16 + x * 16 / W;
                *px = cell.clamp(1, 254) as u8;
            }
            vram[IDX_AT + y * W..][..W].copy_from_slice(&row);
        }
        for y in 0..32 {
            for x in 0..32 {
                let at = CUR32_AT + (y * 32 + x) * 2;
                vram[at..at + 2].copy_from_slice(&super::cursor(x * 2, y * 2).to_le_bytes());
            }
        }
        let cursor_on =
            |d: &mut Display<B>, at: usize, (x, y): (u32, u32), size: u32, slot: u32| {
                let r = d.regs();
                r.write32(0x2110, slot << 29 | size << 16 | size);
                r.write32(0x2120, x << 12 | y);
                r.write32(0x2130, 0xFF00_0000);
                r.write32(0x2140, 0x00FF_FFFF);
                r.write32(
                    layers::reg::HCCTRL,
                    1 << 31 | 3 << 26 | 4 << 23 | (at / 16) as u32,
                );
            };
        let label_plane = Plane {
            format: PixelFormat::Argb4444,
            width: W as u16,
            height: H as u16,
            offset: LABEL_AT,
            stride: W * 2,
        };
        let n = super::LUT_STEPS.len();
        for (i, (name, expect)) in super::LUT_STEPS.iter().enumerate() {
            let mut head = [0u8; 32];
            let mut l = Buf(&mut head, 0);
            let _ = write!(l, "STEP {} OF {n} (P10B)", i + 1);
            let len = l.1;
            let head = core::str::from_utf8(&head[..len]).unwrap_or("STEP");
            label(vram, [head, name, expect]);
            match i {
                0..=5 => {
                    // The step's number on the cursor plane: white on
                    // black, 64 x 64 at the top right.
                    for y in 0..64usize {
                        for x in 0..64usize {
                            let g = font::glyph((b'1' + i as u8) as char);
                            let (gx, gy) = (x.wrapping_sub(12) / 8, y.wrapping_sub(4) / 8);
                            let on = gx < font::WIDTH
                                && gy < font::HEIGHT
                                && g[gy] & (1 << (font::WIDTH - 1 - gx)) != 0;
                            let at = CUR_AT + (y * 64 + x) * 2;
                            let c: u16 = if on { 0xFFFF } else { 0xF000 };
                            vram[at..at + 2].copy_from_slice(&c.to_le_bytes());
                        }
                    }
                    label8(vram, IDX_AT, [head, name, expect]);
                    d.hide_video();
                    d.set_graphics(
                        &Plane {
                            format: PixelFormat::Argb4444,
                            width: W as u16,
                            height: H as u16,
                            offset: IDX_AT,
                            stride: W,
                        },
                        Layer {
                            slot: Slot::Bottom,
                            blend: Blend::Opaque,
                        },
                    );
                    let r = d.regs();
                    let g = r.read32(reg::GSCTRL) & !(0x1F << 27);
                    r.write32(reg::GSCTRL, g | u32::from(i != 0) << 31);
                    let before = r.read32(GPLUT);
                    if i == 4 {
                        r.write32(GPLUT, 0);
                    }
                    for k in 0..256u32 {
                        if i == 2 && k % 32 == 0 {
                            // Wait for the next frame event (the blank).
                            let _ = ack_events(r, event::VEVENT0);
                            for _ in 0..40_000 {
                                if ack_events(r, event::VEVENT0) & event::VEVENT0 != 0 {
                                    break;
                                }
                            }
                        }
                        if i != 0 {
                            for w in super::lut_words(i, k).into_iter().flatten() {
                                r.write32(GPLUT, w);
                            }
                        }
                    }
                    let after = [r.read32(GPLUT), r.read32(GPLUT), r.read32(GPLUT)];
                    r.write32(GPLUT, 0x2F00_0000);
                    let probe = r.read32(GPLUT);
                    let _ = writeln!(
                        RunLog,
                        "P10B table form {i}: GPLUT before {before:08X}, after the load {:08X} {:08X} {:08X}, after writing 2F000000 {probe:08X} (entry 0x2F is {:06X})",
                        after[0],
                        after[1],
                        after[2],
                        super::palette(0x2F),
                    );
                    if i != 0 {
                        // The probe write may have set entry 0x2F to 0.
                        for w in super::lut_words(i, 0x2F).into_iter().flatten() {
                            r.write32(GPLUT, w);
                        }
                    }
                    cursor_on(d, CUR_AT, (408, 104), 7, 2);
                }
                6 | 7 => {
                    for y in LABEL_BAND..H {
                        for x in 0..W {
                            if let Some(c) = super::card(x, y) {
                                let at = LABEL_AT + (y * W + x) * 2;
                                vram[at..at + 2].copy_from_slice(&c.to_le_bytes());
                            }
                        }
                    }
                    for y in 0..64 {
                        for x in 0..64 {
                            let at = CUR_AT + (y * 64 + x) * 2;
                            vram[at..at + 2].copy_from_slice(&super::cursor(x, y).to_le_bytes());
                        }
                    }
                    d.show_video(&wall, blendtest::VIDEO);
                    d.set_graphics(&label_plane, blendtest::GRAPHICS);
                    if i == 6 {
                        cursor_on(d, CUR32_AT, (100, 200), 3, 2);
                    } else {
                        cursor_on(d, CUR_AT, (208, LABEL_BAND as u32 - 32), 7, 1);
                        let a = d.regs().read32(reg::GSCADR);
                        d.regs().write32(reg::GSCADR, a & !(3 << 24) | 2 << 24);
                    }
                }
                _ => {
                    for y in LABEL_BAND..H {
                        for x in 0..W {
                            let at = LABEL_AT + (y * W + x) * 2;
                            vram[at..at + 2]
                                .copy_from_slice(&super::alpha_bars(x, y).to_le_bytes());
                        }
                    }
                    d.show_video(&wall, blendtest::VIDEO);
                    d.set_graphics(&label_plane, blendtest::GRAPHICS);
                    let r = d.regs();
                    let b = r.read32(reg::GBBASE);
                    r.write32(reg::GBBASE, b & 0x00FF_FFFF | 0x80 << 24);
                    let a = r.read32(reg::GSCADR);
                    r.write32(reg::GSCADR, a & !(3 << 27) | (i as u32 - 8) << 27);
                }
            }
            record(d.regs(), name);
            let _ = writeln!(
                RunLog,
                "P10B read back: GSCTRL {:08X} GSCADR {:08X} GBBASE {:08X} HCCTRL {:08X} HCSIZE {:08X} HCPOS {:08X}",
                d.regs().read32(reg::GSCTRL),
                d.regs().read32(reg::GSCADR),
                d.regs().read32(reg::GBBASE),
                d.regs().read32(layers::reg::HCCTRL),
                d.regs().read32(0x2110),
                d.regs().read32(0x2120),
            );
            hold(d, "P10B", i, n, name);
            d.regs().write32(layers::reg::HCCTRL, 0);
            let g = d.regs().read32(reg::GSCTRL);
            d.regs().write32(reg::GSCTRL, g & !(1 << 31));
            let b = d.regs().read32(reg::GBBASE);
            d.regs().write32(reg::GBBASE, b | 0xFF << 24);
        }
        for ((_, off), v) in PLANE_EXTRA.iter().zip(extra) {
            d.regs().write32(*off, v);
        }
        d.hide_video();
    }

    /// The P10c steps (R601, after run blend-0009).
    fn lut2_steps<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{Blend, Layer, Slot};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        let (_, wall) = Stage::A.planes();
        d.regs().write32(layers::reg::BGCOLOR, 0x0000_6020);
        let extra: [u32; 5] = core::array::from_fn(|k| d.regs().read32(PLANE_EXTRA[k].1));
        for y in LABEL_BAND..H {
            let mut row = [0u8; W];
            for (x, px) in row.iter_mut().enumerate() {
                let cell = (y - LABEL_BAND) * 16 / (H - LABEL_BAND) * 16 + x * 16 / W;
                *px = cell.clamp(1, 254) as u8;
            }
            vram[IDX_AT + y * W..][..W].copy_from_slice(&row);
        }
        let label_plane = Plane {
            format: PixelFormat::Argb4444,
            width: W as u16,
            height: H as u16,
            offset: LABEL_AT,
            stride: W * 2,
        };
        let n = super::LUT2_STEPS.len();
        for (i, (name, expect)) in super::LUT2_STEPS.iter().enumerate() {
            let mut head = [0u8; 32];
            let mut l = Buf(&mut head, 0);
            let _ = write!(l, "STEP {} OF {n} (P10C)", i + 1);
            let len = l.1;
            let head = core::str::from_utf8(&head[..len]).unwrap_or("STEP");
            label(vram, [head, name, expect]);
            if i == 0 {
                label8(vram, IDX_AT, [head, name, expect]);
                d.hide_video();
                d.set_graphics(
                    &Plane {
                        format: PixelFormat::Argb4444,
                        width: W as u16,
                        height: H as u16,
                        offset: IDX_AT,
                        stride: W,
                    },
                    Layer {
                        slot: Slot::Bottom,
                        blend: Blend::Opaque,
                    },
                );
                let r = d.regs();
                let g = r.read32(reg::GSCTRL) & !(0x1F << 27);
                r.write32(reg::GSCTRL, g | 1 << 31);
                // Which scan lines take a write: 40 passes over the table
                // with a marker colour, 137 us apart so the passes drift
                // through the frame; each write read back at once.
                let mut tried = [0u32; 48];
                let mut took = [0u32; 48];
                let mut fine_tried = [0u32; 48];
                let mut fine_took = [0u32; 48];
                let mut top = 0u32;
                for pass in 0..40u32 {
                    for k in 0..256u32 {
                        let w = k << 24 | (pass * 0x05_0301 + k) & 0x00FF_FFFF;
                        let line = r.read32(reg::DVLNUM) & 0xFFF;
                        r.write32(GPLUT, w);
                        let ok = r.read32(GPLUT) == w;
                        top = top.max(line);
                        let b = (line / 16).min(47) as usize;
                        tried[b] += 1;
                        took[b] += u32::from(ok);
                        if (624..672).contains(&line) {
                            let f = (line - 624) as usize;
                            fine_tried[f] += 1;
                            fine_took[f] += u32::from(ok);
                        }
                        rt::delay_us(137);
                    }
                    rt::check_in();
                }
                let _ = writeln!(RunLog, "P10C highest scan line seen {top}");
                for b in 0..48 {
                    if tried[b] != 0 {
                        let _ = writeln!(
                            RunLog,
                            "P10C lines {}-{}: {} of {} writes read back",
                            b * 16,
                            b * 16 + 15,
                            took[b],
                            tried[b]
                        );
                    }
                }
                for f in 0..48 {
                    if fine_tried[f] != 0 {
                        let _ = writeln!(
                            RunLog,
                            "P10C line {}: {} of {}",
                            624 + f,
                            fine_took[f],
                            fine_tried[f]
                        );
                    }
                }
                // The load a driver would ship: write, read back, retry.
                let t = rt::ticks();
                let (mut writes, mut lost) = (0u32, 0u32);
                for k in 0..256u32 {
                    let w = k << 24 | super::palette(k);
                    let mut ok = false;
                    for _ in 0..20_000 {
                        r.write32(GPLUT, w);
                        writes += 1;
                        if r.read32(GPLUT) == w {
                            ok = true;
                            break;
                        }
                    }
                    lost += u32::from(!ok);
                }
                let us = rt::ticks().wrapping_sub(t) / 13 * 4;
                let _ = writeln!(
                    RunLog,
                    "P10C verified load: 256 entries in {us} us, {writes} writes, {lost} never read back"
                );
            } else {
                for y in LABEL_BAND..H {
                    for x in 0..W {
                        let at = LABEL_AT + (y * W + x) * 2;
                        vram[at..at + 2].copy_from_slice(&super::alpha_bars(x, y).to_le_bytes());
                    }
                }
                let (alpha, slot, code) = super::lut2_blend(i);
                d.show_video(&wall, blendtest::VIDEO);
                d.set_graphics(&label_plane, blendtest::GRAPHICS);
                let r = d.regs();
                r.write32(0x2110, slot << 29 | 7 << 16 | 7);
                let b = r.read32(reg::GBBASE);
                r.write32(reg::GBBASE, b & 0x00FF_FFFF | alpha << 24);
                let a = r.read32(reg::GSCADR);
                r.write32(reg::GSCADR, a & !(3 << 27) | code << 27);
            }
            record(d.regs(), name);
            let _ = writeln!(
                RunLog,
                "P10C read back: GSCTRL {:08X} GSCADR {:08X} GBBASE {:08X} HCCTRL {:08X} HCSIZE {:08X}",
                d.regs().read32(reg::GSCTRL),
                d.regs().read32(reg::GSCADR),
                d.regs().read32(reg::GBBASE),
                d.regs().read32(layers::reg::HCCTRL),
                d.regs().read32(0x2110),
            );
            hold(d, "P10C", i, n, name);
            let g = d.regs().read32(reg::GSCTRL);
            d.regs().write32(reg::GSCTRL, g & !(1 << 31));
            let b = d.regs().read32(reg::GBBASE);
            d.regs().write32(reg::GBBASE, b | 0xFF << 24);
        }
        d.regs().write32(0x2110, 2 << 29 | 7 << 16 | 7);
        for ((_, off), v) in PLANE_EXTRA.iter().zip(extra) {
            d.regs().write32(*off, v);
        }
        d.hide_video();
    }

    /// The P9 steps: the label plane over the scaled wallpaper, the
    /// background dark green so the uncovered screen shows.
    fn scale_steps<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{Scale, VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane, ack_events, event};
        let (_, wall) = Stage::A.planes();
        d.regs().write32(layers::reg::BGCOLOR, 0x0000_6020);
        let n = super::SCALE_STEPS.len();
        for (i, step) in super::SCALE_STEPS.iter().enumerate() {
            let mut head = [0u8; 32];
            let mut l = Buf(&mut head, 0);
            let _ = write!(l, "STEP {} OF {} (P9)", i + 1, n);
            let len = l.1;
            let head = core::str::from_utf8(&head[..len]).unwrap_or("STEP");
            label(vram, [head, step.name, step.expect]);
            // The source rectangle inside the wallpaper: UYVY, 2 bytes a
            // pixel, every x here 0 so the start stays 16-byte aligned.
            let (sx, sy, sw, sh) = step.src;
            let mut src = VideoPlane::new(VideoFormat::Uyvy, sw, sh, wall.offset);
            src.stride = wall.stride;
            src.offset = wall.offset + usize::from(sy) * wall.stride + usize::from(sx) * 2;
            let (out_w, out_h, x, y, taps) = step.out;
            d.show_video_scaled(
                &src,
                blendtest::VIDEO,
                Scale {
                    out_w,
                    out_h,
                    x,
                    y,
                    taps,
                    ur_c: step.ur_c,
                    filter: layers::ScalerFilter::Mbxfb,
                },
            );
            d.set_graphics(
                &Plane {
                    format: PixelFormat::Argb4444,
                    width: blendtest::W as u16,
                    height: blendtest::H as u16,
                    offset: LABEL_AT,
                    stride: blendtest::W * 2,
                },
                blendtest::GRAPHICS,
            );
            record(d.regs(), step.name);
            let _ = writeln!(
                RunLog,
                "P9 scaler: VSADR {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                d.regs().read32(layers::reg::VSADR),
                d.regs().read32(layers::reg::SSSIZE),
                d.regs().read32(layers::reg::SPOCTRL),
                d.regs().read32(layers::reg::SHCTRL)
            );
            let _ = ack_events(d.regs(), event::UNDER_OVERRUN | event::VEVENT0);
            let (mut frames, mut faults, mut fault_polls) = (0u32, 0u32, 0u32);
            for _ in 0..super::stage_seconds() * 100 {
                rt::delay_us(10_000);
                let s = ack_events(d.regs(), event::UNDER_OVERRUN | event::VEVENT0);
                frames += u32::from(s & event::VEVENT0 != 0);
                if s & event::UNDER_OVERRUN != 0 {
                    faults |= s & event::UNDER_OVERRUN;
                    fault_polls += 1;
                }
                rt::check_in();
            }
            let _ = writeln!(
                RunLog,
                "P9 step {}/{n} {}: frame events in {frame_polls} polls of 10 ms: {frames}, under/overrun in {fault_polls} (bits {faults:08X})",
                i + 1,
                step.name,
                frame_polls = super::stage_seconds() * 100,
            );
        }
        d.hide_video();
    }

    /// Run P9d's steps ([`blendtest::FILTER_STEPS`]): the stripe pattern
    /// through the scaler, the label plane over it, each step held
    /// [`super::stage_seconds`] with its under/overrun polls counted; the
    /// filter's fifteen registers read back and logged.
    fn filter_steps<B: RegisterBus>(
        d: &mut Display<B>,
        vram: &mut [u8],
        work: &mut [u8],
        (steps, run): (&[blendtest::FilterStep], &str),
    ) {
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane, ack_events, event};
        d.regs().write32(layers::reg::BGCOLOR, 0x0000_6020);
        let n = steps.len();
        // What sits at FILTER_AT: the pattern or stage A's wallpaper.
        let mut shown_wallpaper = None;
        for (i, step) in steps.iter().enumerate() {
            if shown_wallpaper != Some(step.wallpaper) {
                if step.wallpaper {
                    blendtest::draw(Stage::A, vram, work);
                } else {
                    blendtest::draw_filter_pattern(vram);
                }
                shown_wallpaper = Some(step.wallpaper);
            }
            let mut head = [0u8; 32];
            let mut l = Buf(&mut head, 0);
            let _ = write!(l, "STEP {} OF {n} ({run})", i + 1);
            let len = l.1;
            let head = core::str::from_utf8(&head[..len]).unwrap_or("STEP");
            label(vram, [head, step.name, step.expect]);
            let (sx, sy, sw, sh) = step.src;
            let mut src = VideoPlane::new(VideoFormat::Uyvy, sw, sh, blendtest::FILTER_AT);
            src.stride = blendtest::W * 2;
            src.offset = blendtest::FILTER_AT + usize::from(sy) * src.stride + usize::from(sx) * 2;
            d.show_video_scaled(&src, blendtest::VIDEO, step.scale);
            d.set_graphics(
                &Plane {
                    format: PixelFormat::Argb4444,
                    width: blendtest::W as u16,
                    height: blendtest::H as u16,
                    offset: LABEL_AT,
                    stride: blendtest::W * 2,
                },
                blendtest::GRAPHICS,
            );
            if step.double {
                let g = d.regs().read32(reg::GDRCTRL);
                d.regs()
                    .write32(reg::GDRCTRL, g | blendtest::GDRCTRL_DOUBLE);
            }
            record(d.regs(), step.name);
            let _ = writeln!(
                RunLog,
                "P9 scaler: VSADR {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                d.regs().read32(layers::reg::VSADR),
                d.regs().read32(layers::reg::SSSIZE),
                d.regs().read32(layers::reg::SPOCTRL),
                d.regs().read32(layers::reg::SHCTRL)
            );
            let _ = write!(RunLog, "P9d filter:");
            for (off, _) in layers::SCALER_FILTER {
                let _ = write!(RunLog, " {:08X}", d.regs().read32(off));
            }
            let _ = writeln!(RunLog, "; GDRCTRL {:08X}", d.regs().read32(reg::GDRCTRL));
            let _ = ack_events(d.regs(), event::UNDER_OVERRUN | event::VEVENT0);
            let (mut frames, mut faults, mut fault_polls) = (0u32, 0u32, 0u32);
            for _ in 0..super::stage_seconds() * 100 {
                rt::delay_us(10_000);
                let s = ack_events(d.regs(), event::UNDER_OVERRUN | event::VEVENT0);
                frames += u32::from(s & event::VEVENT0 != 0);
                if s & event::UNDER_OVERRUN != 0 {
                    faults |= s & event::UNDER_OVERRUN;
                    fault_polls += 1;
                }
                rt::check_in();
            }
            if step.double {
                let g = d.regs().read32(reg::GDRCTRL);
                d.regs()
                    .write32(reg::GDRCTRL, g & !blendtest::GDRCTRL_DOUBLE);
            }
            let _ = writeln!(
                RunLog,
                "P9d step {}/{n} {}: frame events in {frame_polls} polls of 10 ms: {frames}, under/overrun in {fault_polls} (bits {faults:08X})",
                i + 1,
                step.name,
                frame_polls = super::stage_seconds() * 100,
            );
        }
        d.hide_video();
    }

    /// A formatting buffer on the stack.
    struct Buf<'a>(&'a mut [u8], usize);

    impl Write for Buf<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let n = s.len().min(self.0.len() - self.1);
            self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
            self.1 += n;
            Ok(())
        }
    }

    fn main() -> ! {
        rt::init_mmu();
        let Some((regs, vram)) = rp_image::take_mbx() else {
            crash(format_args!("no display"))
        };
        let mut uart = rt::take_ffuart().map(|bus| {
            let mut u = PxaUart::new(bus);
            u.init(115_200);
            u
        });
        let mut d = Display::new(regs);
        record(d.regs(), "found");
        // Panel timing and an opaque graphics plane, as every image does;
        // that state is what goes back at the end.
        let _ = d.adopt(MBX_VRAM_SIZE as usize);
        let before = Snapshot::take(d.regs());

        // Stage F's interface layer (1.2 MB) lives in the scratch region.
        let Some(work) = rp_hal_x51v::devices::take_scratch() else {
            crash(format_args!("no scratch RAM"))
        };
        for stage in Stage::ALL {
            let t = rt::ticks();
            blendtest::draw(stage, vram, work);
            // F is the OS's drawing path: its time (compose in RAM, a full
            // clear flush, the dirty flush, and the shared wallpaper) is the
            // device number for docs/perf.md. OS timer: 3.25 ticks a microsecond.
            let us = rt::ticks().wrapping_sub(t) / 13 * 4;
            let _ = writeln!(RunLog, "draw {}: {us} us", stage.letter());
        }
        if super::FILTER || super::FILTER2 {
            let plan = if super::FILTER2 {
                (&blendtest::FILTER2_STEPS[..], "P9E")
            } else {
                (&blendtest::FILTER_STEPS[..], "P9D")
            };
            filter_steps(&mut d, vram, work, plan);
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        if super::LUT2 {
            lut2_steps(&mut d, vram);
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        if super::LUT {
            lut_steps(&mut d, vram);
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        if super::PLANES {
            plane_steps(&mut d, vram);
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        if super::SCALE {
            scale_steps(&mut d, vram);
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        for stage in Stage::ALL
            .into_iter()
            .filter(|s| super::STAGES.contains(s.letter()))
        {
            blendtest::program(&mut d, stage);
            record(d.regs(), stage.label()[0]);
            let c = stage.letter();
            if let Some(u) = uart.as_mut() {
                let _ = writeln!(u, "{}{c}", super::MARKER);
            }
            let _ = writeln!(RunLog, "{}{c}", super::MARKER);
            for _ in 0..super::stage_seconds() * 10 {
                rt::delay_us(100_000);
                rt::check_in();
            }
        }
        before.restore(d.regs());
        record(d.regs(), "restored");
        rp_image::finish()
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(test)]
mod tests {
    /// P10's pictures: the card's six blocks and the clear plane around
    /// them, the palette's ends, each YUV order, the cursor's marks.
    #[test]
    fn plane_test_pictures() {
        use super::{card, cursor, palette, repack};
        assert_eq!(card(100, 150), Some(0xFF0F));
        assert_eq!(card(300, 150), Some(0xFFFF));
        assert_eq!(card(100, 300), Some(0x800F));
        assert_eq!(card(300, 300), Some(0x0F00));
        assert_eq!(card(300, 400), Some(0xFE0F));
        assert_eq!(
            (card(240, 150), card(100, 230), card(100, 50)),
            (None, None, None)
        );
        assert_eq!((palette(0), palette(255)), (0x10_1020, 0xFF_FFFF));
        assert_eq!(palette(0x2F), 0xFF_2280);
        let px = [1, 2, 3, 4];
        assert_eq!(repack(px, 0xC), [1, 2, 3, 4]);
        assert_eq!(repack(px, 0xD), [3, 2, 1, 4]);
        assert_eq!(repack(px, 0xE), [2, 1, 4, 3]);
        assert_eq!(repack(px, 0xF), [2, 3, 4, 1]);
        assert_eq!(
            (cursor(0, 0), cursor(30, 0), cursor(30, 30), cursor(30, 10)),
            (0xFF00, 0xFFFF, 0xFFF0, 0x8000)
        );
        assert_eq!(super::PLANE_STEPS.len(), 22);
    }

    /// P10c parts the plane alpha from the cursor's slot, one a step.
    #[test]
    fn lut2_steps_change_one_thing() {
        use super::{LUT2_STEPS, lut2_blend};
        assert_eq!(lut2_blend(1), (0xFF, 2, 3));
        assert_eq!(lut2_blend(2), (0x80, 2, 3));
        assert_eq!(lut2_blend(3), (0xFF, 1, 3));
        assert_eq!(lut2_blend(6), (0x80, 2, 2));
        assert_eq!(LUT2_STEPS.len(), 7);
    }

    /// P10b's card and the five ways of loading a table entry.
    #[test]
    fn lut_test_words() {
        use super::{alpha_bars, lut_words, palette};
        assert_eq!(alpha_bars(0, 200), 0x0FFF);
        assert_eq!(alpha_bars(479, 200), 0xFFFF);
        assert_eq!(alpha_bars(240, 500), 0x8F00);
        let rgb = palette(0x2F);
        assert_eq!(lut_words(1, 0x2F), [Some(0x2F00_0000 | rgb), None]);
        assert_eq!(lut_words(2, 0x2F), lut_words(1, 0x2F));
        assert_eq!(lut_words(3, 0x2F), [Some(rgb << 8 | 0x2F), None]);
        assert_eq!(lut_words(4, 0x2F), [Some(rgb), None]);
        assert_eq!(lut_words(5, 0x2F)[1], Some(0x2F00_0000 | rgb));
    }
}
