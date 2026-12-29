//! Test image: plane blending at scan-out (overnight item 60). The
//! wallpaper goes in the 2700G's video plane (YUV), a glass panel with text
//! in the graphics plane with per-pixel alpha, and the display controller
//! mixes them as it scans out. Six stages ([`blendtest`]), each labelled on
//! screen and held [`STAGE_SECONDS`] so the user can photograph it: A video
//! 4:2:2 + UI ARGB4444, B 4:2:0 + ARGB4444, C 4:2:0 + ARGB8888, D as C with
//! the video gamma bit off, E 4:2:0 + dithered ARGB4444, F as E but drawn
//! through `rp-gfx` (a RAM layer in the scratch region, dirty flushes): the
//! OS's own path, which should look identical to E. It checks in with the
//! hardware watchdog, since all six outlast the deadline the loader sets at
//! launch.
//!
//! The run log gets the display registers as found and, per stage, read
//! back after programming (do they hold what was written?). Every register
//! it changes is put back before it returns, and the loader takes the
//! screen with `Display::adopt` anyway, so even a crash here leaves the
//! loader's screen visible. Uses 2700G memory from 1 MiB up only; never
//! touches flash or the cards.
//!
//! [`blendtest`]: rp_drv_mbx_display:blendtest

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
/// whether the picture is right is a look by eye (the watched part).
pub const SCALE: bool = option_env!("RP_BLEND_SCALE").is_some();

/// Run P9d (`RP_BLEND_FILTER`, 2026-10-25, gate V5): the scaler filter's
/// format proven and a fitted one judged on a stripe pattern
/// (`blendtest::FILTER_STEPS`), then the graphics plane doubled (R16).
/// Watched: each step's picture is a look by eye; the filter words read
/// back and the underrun bits are logged.
pub const FILTER: bool = option_env!("RP_BLEND_FILTER").is_some();

/// Run P9e (`RP_BLEND_FILTER2`, 2026-10-25, after P9d's photos): three
/// shrink filters' strengths at 3/4 size on the stripes and on the
/// wallpaper (`blendtest::FILTER2_STEPS`), for a look by eye; then the
/// default scale (bit 27) at half height. Watched.
pub const FILTER2: bool = option_env!("RP_BLEND_FILTER2").is_some();

/// Run P10 (`RP_BLEND_PLANES`; device build `RP_BLEND_PLANES=1 cargo xtask
/// codegen-variant rp-blend planes`; gate V6, V7, V16): what the display
/// controller's planes can do that no run has shown: the graphics plane's
/// inverse alpha, colour key (value, mask, source bit) and 8-bit indexed
/// format with its palette, the video plane's colour key and its four
/// packed YUV orders, and the cursor plane. Watched: each step's picture
/// is a look by eye, by its on-screen number ([`PLANE_STEPS`]); the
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
/// codegen-variant rp-blend lut`; R606, gate V6, V16): what P10's photos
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
/// codegen-variant rp-blend lut2`), what run blend-0009 left (R606): the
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

/// Run P10d (`RP_BLEND_KEYS`; device build `RP_BLEND_KEYS=1 cargo xtask
/// codegen-variant rp-blend keys`): the colour keys and the cursor by
/// Intel's datasheet (4.12.1.4, 4.12.2.4, 4.12.4), where run blend-0008
/// went by mbxfb's names and found no key. The datasheet's words, each a
/// claim until the panel shows it: `GSCADR`/`VSCADR` bit 30 enables the
/// key and **bit 29 picks the key's source: 0 compares the plane below
/// and shows this plane on a match, 1 compares this plane and shows the
/// one below on a match** (blend-0008 tried bit 29 once, with one key
/// form); a mask bit of 0 leaves that bit out of the compare; the cursor's
/// enable is `HCCTRL` bit 29 and **its source bit is 28** (blend-0008 set
/// 29 alone); `HCSIZE` holds a width and a height in 8-pixel units;
/// `HCPOS` bit 30 swaps two pictures as the cursor blinks and its
/// position is signed; `GPLUT`'s data is "RGB666". Watched.
pub const KEYS: bool = option_env!("RP_BLEND_KEYS").is_some();
/// P10d's steps: (label, what to look for).
pub const KEY_STEPS: [(&str, &str); 22] = [
    ("CONTROL: 6 BLOCKS", "5 SEEN, BLUE ONE SEE-THROUGH?"),
    ("OWN KEY F000F0 MASK F0F0F0", "TOP LEFT MAGENTA GONE?"),
    ("OWN KEY FF00FF MASK FFFFFF", "TOP LEFT MAGENTA GONE?"),
    ("OWN KEY F000F0 MASK FFFFFF", "TOP LEFT MAGENTA GONE?"),
    ("OWN KEY, MASK 000000", "ALL GONE, THIS TEXT TOO?"),
    ("OWN KEY 00F000 MASK 00F000", "WHITE, GREEN, TEXT GONE?"),
    ("BELOW KEY F000F0 MASK F0F0F0", "YELLOW ON TOP LEFT BLOCK?"),
    ("BELOW KEY, MASK 000000", "YELLOW EVERYWHERE?"),
    ("BELOW KEY 123456 MASK FFFFFF", "NO YELLOW, 6 BLOCKS?"),
    ("VIDEO OWN KEY F000F0", "TOP LEFT BLOCK DARK GREEN?"),
    ("CURSOR OWN KEY YELLOW", "YELLOW X GONE?"),
    ("CURSOR 64 WIDE 16 HIGH", "A WIDE STRIP, NOT A SQUARE?"),
    ("CURSOR TWO PICTURES", "SWAPS YELLOW X AND CYAN X?"),
    ("CURSOR AT X -32", "HALF A CURSOR AT LEFT EDGE?"),
    ("PALETTE, CHECKED LOAD", "RED-GREEN GRID, WHITE TEXT?"),
    ("PALETTE BY A REGISTER LIST", "GREEN-BLUE GRID, WHITE TEXT?"),
    ("GAMMA HALF, GRAPHICS", "BLOCKS+TEXT DIM, WALLPAPER NOT?"),
    ("GAMMA INVERTED, GRAPHICS", "BLOCK COLORS INVERTED?"),
    ("GAMMA RED ONLY, GRAPHICS", "BLOCKS RED OR BLACK ONLY?"),
    ("GAMMA HALF, VIDEO", "WALLPAPER DIM, BLOCKS NOT?"),
    ("CHIP PLAYS: CURSOR GLIDES", "SMOOTH LEFT TO RIGHT, LOOPS?"),
    ("CHIP PLAYS: FADE OUT AND IN", "SMOOTH FADE, NO FLICKER?"),
];
/// Run P10f (`RP_BLEND_KEYS=2`; device build `RP_BLEND_KEYS=2 cargo xtask
/// codegen-variant rp-blend keys2`): what run blend-0014 left of the
/// colour keys (R612). That run showed the graphics plane's bits 30 and
/// 29 keying on the **video** plane's pixel below it, bit 30 alone
/// showing neither plane, and no form removing a plane's own pixels.
/// Here: the video plane above the graphics plane with its own bits
/// (does a key always look at the plane below?), the graphics key under
/// the two other blends, bit 30 alone over the wallpaper, and the fade
/// with fewer pairs a frame (the 34-pair fade flashed a little). Watched.
pub const KEYS2: bool = matches!(option_env!("RP_BLEND_KEYS"), Some(v) if v.as_bytes()[0] == b'2');
/// P10h (`RP_BLEND_STREAM=1`, variant `stream`; unattended, ends by
/// itself): run GC2DC found the video plane's first refresh torn when its
/// stream is turned on, yet whole when it had been off one refresh only,
/// and left that not understood (R617). The plane turned off and on again
/// from the same scan line, for each time off in [`STREAM_OFF`] and each
/// line in [`STREAM_LINES`], by the stream bit alone and by the driver's
/// hide and show (the overlay clock off between); the four refreshes
/// after judged by the display's signature.
pub const STREAM: bool = option_env!("RP_BLEND_STREAM").is_some();
/// P10h's second run (`RP_BLEND_STREAM=2`, variant `stream2`): run
/// blend-0016 found the write's line the only thing that matters (line
/// 644 whole, lines 3 to 641 not, whatever the time off or the way), and
/// its read of the write's own refresh could miss a wrap on line 644.
/// Here every line around the frame's end, the stream bit alone, off 2
/// refreshes, and the scan line read back straight after the on-write.
pub const STREAM2: bool =
    matches!(option_env!("RP_BLEND_STREAM"), Some(v) if v.as_bytes()[0] == b'2');
/// P10h's third run (`RP_BLEND_STREAM=3`, variant `stream3`): runs
/// blend-0016 and -0018 found on-writes on scan lines 643 to 1 mix no
/// refresh and every other line one, and not why those lines (R618).
/// Here the plane is 400 lines tall and starts on line 100: a window
/// that moves with the picture is the plane's own fetch; one that stays
/// is the frame's.
pub const STREAM3: bool =
    matches!(option_env!("RP_BLEND_STREAM"), Some(v) if v.as_bytes()[0] == b'3');
/// See [`STREAM3`]: the plane's first line and its height.
pub const STREAM3_PLACE: (usize, usize) = (100, 400);
/// See [`STREAM`]: refreshes the plane stays off.
pub const STREAM_OFF: &[u32] = if STREAM2 || STREAM3 {
    &[2]
} else {
    &[1, 2, 3, 5, 10, 60]
};
/// See [`STREAM`]: the scan line both writes are made on (640 to 644
/// are the blanking).
pub const STREAM_LINES: &[u32] = if STREAM3 {
    &[
        90, 96, 97, 98, 99, 100, 101, 102, 103, 104, 110, 300, 490, 496, 497, 498, 499, 500, 501,
        502, 503, 504, 510, 600, 639, 640, 641, 642, 643, 644, 0, 1, 2, 3, 4,
    ]
} else if STREAM2 {
    &[
        620, 636, 638, 639, 640, 641, 642, 643, 644, 0, 1, 2, 3, 4, 8,
    ]
} else {
    &[3, 100, 320, 600, 641, 644]
};
/// One refresh of P10h as a letter: `n` the plane on, whole; `f` off,
/// whole; `X` neither (torn); `?` not read.
#[must_use]
pub const fn stream_class(sig: Option<u32>, on: u32, off: u32) -> u8 {
    match sig {
        None => b'?',
        Some(v) if v == on => b'n',
        Some(v) if v == off => b'f',
        Some(_) => b'X',
    }
}
/// P10i (`RP_BLEND_SIGS=1`, variant `sigs`, and `=2`, variant `rows`;
/// unattended, each ends by itself): what run blend-0017's photographs left
/// measured and not understood (R618), asked of the display's own
/// signature instead of an eye. A flat field of every value under each
/// format code gives that code's 256 signatures; two fields are the same
/// colour exactly when their signatures are equal, so each value under an
/// unnamed code is looked up in the known codes' tables (the palette's
/// 256 entries, the 256 greys, RGB565 at both ways of widening 3:3:2).
/// Code 2's high byte is swept with the plane above another and set
/// against ARGB4444's sixteen alphas. Then the scaler: how many source
/// rows and columns reach the screen at each pair of pitches, found by
/// halving on "does a change from row r down show", for RGB565 and UYVY,
/// three widths, two heights and the three tap counts.
pub const SIGS: bool = option_env!("RP_BLEND_SIGS").is_some();
/// P10i's scaler part alone (`RP_BLEND_SIGS=2`, variant `rows`): the two
/// parts are two images, each inside the image's size budget.
pub const SIG_ROWS: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'2');
/// P10i's third image (`RP_BLEND_SIGS=3`, variant `rgbs`; unattended):
/// run blend-0020 found the scaler steps a source row only when the
/// output line has used the source's whole declared width, and RGB565's
/// across pitch counts `0x1000` a pixel, twice UYVY's: at the driver's
/// pitch a line uses half the row and each row shows twice. Here RGB565
/// 32 x 32 is scaled to 64 x 64 at the pitch that uses the whole row
/// (and at the driver's), and 256 flat colours are each looked up among
/// the same colours shown unscaled: whether RGB comes through the scaler
/// with its colours right (run blend-0017's photographs showed black as
/// maroon, at one tap and the driver's pitch).
pub const SIG_RGB: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'3');
/// P10j (`RP_BLEND_SIGS=4`, variant `rgbs2`; unattended): run blend-0022
/// found RGB565 through the scaler a different colour from the same
/// value unscaled at every setting, 253 kinds each, and a table of
/// "same or not" cannot say which colour. *The textbook way* is a ramp
/// and a photograph. *Ours:* if the display's signature is a CRC it is
/// linear over the picture's bits, so the signatures of black and of
/// the 24 one-bit colours (ARGB8888, unscaled) are a basis: any flat
/// colour's signature then solves, off line, to its 24 bits. The image
/// logs the raw signatures: the basis and seven colours that check the
/// linearity, RGB565's 256 unscaled (which must solve to themselves),
/// the 256 through the scaler at four settings, and ARGB8888's basis
/// through the scaler. An opaque graphics plane with a 48 x 48 hole
/// hides the plane's edges, so a filter's edge cannot change a
/// signature. *Why it wins:* the transform to the bit, in one unattended
/// minute. *Stop rule:* one run. The checks solve: the transform is read
/// off and, where a register setting could undo it, that is the next
/// test. The signature is not linear, or the scaled ones do not solve:
/// recorded, and the colours are left to a watched ramp.
pub const SIG_RGB2: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'4');
/// P10k (`RP_BLEND_SIGS=5`, variant `rgbs3`; unattended): run blend-0023
/// proved the signature linear (7 of 7 checks, RGB565's 256 unscaled all
/// solved to themselves) and found the scaled picture not one flat
/// colour inside the hole: red comes out in green's place and blue in
/// its own, each less its lowest bit, and green's part does not solve.
/// A picture that differs from pixel to pixel cannot be solved through
/// a 48 x 48 hole (more unknowns than the signature has bits). *Ours:*
/// the hole made one pixel, so the signature reads that pixel alone:
/// for each of 16 pixels (4 x 4) the 25-signature basis is taken
/// through that hole, then the scaler's output there for ARGB8888's
/// basis and for 32 RGB565 values at 4 taps and at 2. *Stop rule:* one
/// run. Every probe solves: the scaler's RGB output is known pixel by
/// pixel and a register or a source layout that undoes it can be
/// looked for. Probes do not solve: recorded, and the colours go to a
/// watched ramp.
pub const SIG_RGB3: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'5');
/// P10k's probes' first pixel (x, y): 4 x 4 pixels from here, inside the
/// 64 x 64 video plane at line 128.
pub const SIG_PROBE: (usize, usize) = (24, 152);
/// P10k's 32 RGB565 values: black, the 16 one-bit ones, white, then
/// greens 3, 5, 6, 7, 31, 33, 63, reds 3 and 31, blues 3 and 31, two
/// greys and a mixed one.
pub const SIG_PROBE_565: [u16; 32] = {
    let mut t = [0u16; 32];
    let mut i = 0;
    while i < 16 {
        t[i + 1] = 1 << i;
        i += 1;
    }
    t[17] = 0xFFFF;
    t[18] = 3 << 5;
    t[19] = 5 << 5;
    t[20] = 6 << 5;
    t[21] = 7 << 5;
    t[22] = 31 << 5;
    t[23] = 33 << 5;
    t[24] = 63 << 5;
    t[25] = 3 << 11;
    t[26] = 31 << 11;
    t[27] = 3;
    t[28] = 31;
    t[29] = 0x8410;
    t[30] = 0x7BEF;
    t[31] = 0x45EF;
    t
};
/// P10l (`RP_BLEND_SIGS=6`, variant `rgbs4`; unattended): run blend-0024
/// read the scaler's RGB output pixel by pixel: green and red change
/// places, blue stays, 7 bits each, and on every odd column the red
/// output is `0xFF` whatever goes in (with 2 taps `0x7F`, and every
/// other line black). That is the shape of a 4:2:2 path: one channel
/// carried at half rate across. Intel's `VSCTRL` has a bit for how the
/// half-rate samples sit (22, co-sited) and the scaler has a bypass
/// each way, an order bit and a start position. *Dell and Windows
/// Mobile* never scale RGB. *Ours:* the same one-pixel probes on 4
/// pixels, 8 colours, under 14 settings: which of them, if any, gives
/// every pixel its own colour (after the green-red swap, which a source
/// written swapped undoes). *Stop rule:* one run. A setting gives all
/// four pixels the swapped colour: scaled RGB works at that setting,
/// and the driver takes it with this run as proof. None: the half-rate
/// channel is the scaler's own, recorded, and RGB through the scaler is
/// closed as not usable (UYVY stays the scaled route).
pub const SIG_RGB4: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'6');
/// P10l's 8 RGB565 values.
pub const SIG_FIX_565: [u16; 8] = [
    0x0000, 0xFFFF, 0x8000, 0x0400, 0x0010, 0x45EF, 0x7BEF, 0x1863,
];
/// One of P10l's settings: the output's width and height from a 32 x 32
/// source, the vertical taps, bits set in `VSCTRL`, bits set and bits
/// cleared in `SPOCTRL`, the across pitch (0: as the driver writes it),
/// the across start position (`None`: the driver's 4.0), and whether
/// the filter's coefficients are all written 0.
pub type SigFix = (u16, u16, u8, u32, u32, u32, u32, Option<u32>, bool);
/// P10l's settings.
pub const SIG_FIXES: [SigFix; 14] = [
    // 0: run blend-0024's setting.
    (64, 64, 4, 0, 0, 0, 0x800, None, false),
    // 1: `VSCTRL` bit 22, co-sited.
    (64, 64, 4, 1 << 22, 0, 0, 0x800, None, false),
    // 2: across before down (`SPOCTRL` bit 29).
    (64, 64, 4, 0, 1 << 29, 0, 0x800, None, false),
    // 3: both.
    (64, 64, 4, 1 << 22, 1 << 29, 0, 0x800, None, false),
    // 4: the across scaler bypassed (the driver's 1:1), down 2x.
    (32, 64, 4, 0, 0, 0, 0, None, false),
    // 5: the down scaler bypassed, across 2x.
    (64, 32, 4, 0, 0, 0, 0x800, None, false),
    // 6: across 1:1 through the scaler (no bypass, pitch 0x1000).
    (32, 64, 4, 0, 0, 1 << 31, 0x1000, None, false),
    // 7: the coefficients all 0 (as Windows Mobile leaves them).
    (64, 64, 4, 0, 0, 0, 0x800, None, true),
    // 8, 9: `VSCTRL`'s reserved bits 23 and 24.
    (64, 64, 4, 1 << 23, 0, 0, 0x800, None, false),
    (64, 64, 4, 1 << 24, 0, 0, 0x800, None, false),
    // 10: the across start position 0.
    (64, 64, 4, 0, 0, 0, 0x800, Some(0), false),
    // 11: one tap, co-sited.
    (64, 64, 1, 1 << 22, 0, 0, 0x800, None, false),
    // 12: across decimated first (`SHCTRL` bit 15), pitch 0x800.
    (64, 64, 4, 0, 0, 0, 0x8800, None, false),
    // 13: the colour conversion on (`VSCTRL` bit 25).
    (64, 64, 4, 1 << 25, 0, 0, 0x800, None, false),
];
/// P10m (`RP_BLEND_SIGS=7`, variant `rgbs5`; unattended): run blend-0025
/// found two settings that give an RGB plane its own colours through
/// the scaler on all four probes: across before down (`SPOCTRL` bit 29)
/// gave them less each channel's lowest bit, and with `VSCTRL` bit 22
/// (co-sited) as well, exact. But the first value after each change of
/// setting read the value before it (black read as the last colour), so
/// black is not shown, flat colours say nothing of where a source pixel
/// lands, and the picture was 64 x 64. Before the driver takes it: the
/// whole screen, 240 x 320 to 480 x 640, read on 16 pixels through
/// one-pixel holes, a refresh let go by after every change: 32 flat
/// colours at both settings, then a card whose red counts the source's
/// columns and whose blue counts its rows (so each output pixel says
/// which source pixel it shows) at five pitch and tap settings; the
/// underrun bit read after each; last the card shown whole for six
/// seconds, its signature read 16 times. *Stop rule:* one run. Colours
/// exact, the card's counts stepping one source pixel for two output
/// pixels at one of the pitches, no underrun, one signature: the driver
/// takes that setting for RGB planes. Any of them not: recorded, the
/// driver left, and what failed names the next test.
pub const SIG_RGB5: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'7');
/// P10m's card: RGB565 at source pixel (x, y): red the column's low 5
/// bits, blue the row's, green 0.
#[must_use]
pub const fn sig_card(x: usize, y: usize) -> u16 {
    ((x & 31) << 11 | (y & 31)) as u16
}
/// P10m's card settings: the across pitch, the down pitch, the taps.
pub const SIG_CARD_SETS: [(u32, u32, u8); 5] = [
    (0x800, 0x400, 4),
    (0x400, 0x400, 4),
    (0x1000, 0x400, 4),
    (0x800, 0x400, 1),
    (0x800, 0x400, 2),
];
/// P10n (`RP_BLEND_SIGS=8`, variant `rgbs6`; unattended): run blend-0026
/// showed the colours exact with the across scaler first (16 pixels, 32
/// colours, black too), the card steady for 6 s, and the geometry not
/// yet a 2x: at across `0x800` an output pixel steps one source pixel
/// (1:1 across, 2x down, right); at `0x400` it steps half a pixel, but
/// the rows then step at half their rate, the lines mix, and the odd
/// columns' green reads `0xFF`. (Its underrun reading was this image's
/// own mistake: `DINTRS` written with ones sets the bits.) The rows fit
/// run blend-0020's rule if the fetch still counts RGB's row at
/// `0x1000` a pixel while the filter steps at `0x800`: a line at
/// `0x400` then uses half the declared width. *Ours:* the card on the
/// same 16 pixels under 14 settings that follow from that reading: the
/// declared width halved, the down pitch doubled, the co-sited bit off,
/// the down scaler bypassed, 1 and 2 taps, a pitch between. *Stop
/// rule:* one run. A setting shows the card stepping half a source
/// pixel across and half a row down with no `0xFF` and no underrun: the
/// driver takes it for RGB planes. None: 2x across is not to be had for
/// RGB; the driver takes nothing, and what is proven (colours exact at
/// 1:1 across with the across scaler first) is recorded as the limit.
pub const SIG_RGB6: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'8');
/// One of P10n's settings: `VSCTRL` bits set, the across pitch, the down
/// pitch, the taps, the declared width (0: the source's 240), and
/// whether the output is 320 lines (the down scaler bypassed).
pub type SigGeo = (u32, u32, u32, u8, u32, bool);
/// P10n's settings (all with the across scaler first).
pub const SIG_GEOS: [SigGeo; 14] = [
    (1 << 22, 0x400, 0x400, 4, 0, false),
    (0, 0x400, 0x400, 4, 0, false),
    (1 << 22, 0x400, 0x400, 4, 120, false),
    (0, 0x400, 0x400, 4, 120, false),
    (1 << 22, 0x400, 0x400, 1, 0, false),
    (1 << 22, 0x400, 0x400, 1, 120, false),
    (1 << 22, 0x400, 0, 4, 0, true),
    (0, 0x400, 0, 4, 0, true),
    (1 << 22, 0x600, 0x400, 4, 0, false),
    (1 << 22, 0x800, 0x400, 4, 0, false),
    (1 << 22, 0x400, 0x800, 4, 0, false),
    (0, 0x400, 0x800, 4, 0, false),
    (1 << 22, 0x400, 0x800, 1, 0, false),
    (1 << 22, 0x400, 0x400, 2, 0, false),
];
/// P10o (`RP_BLEND_SIGS=9`, variant `rgbs7`; unattended): run blend-0027
/// found the geometry: with the across scaler first, across `0x400`,
/// down `0x400`, 4 taps and the declared width halved to 120, the card
/// steps half a source pixel across and half a row down on all 16
/// pixels, no underrun (the row rule's prediction held). One fault is
/// left in every 2x-across setting: green reads `0xFF` on the odd
/// columns, the output pixels that fall between two source pixels
/// (`0x7F` at the quarter positions of across `0x600`, 0 on whole
/// ones). A value that follows the filter's phase is the filter's:
/// with the coefficients all 0 the picture was black. *Mbxfb's table*
/// was written for YUV. *Ours:* the same geometry under 8 horizontal
/// tables (mbxfb's, the centre alone, a box, a tent, a wide tent, the
/// driver's fitted 2x, and a single weight one and two pixels out, which
/// show where each channel reads the table), on two cards (green 0 and
/// green half). *Stop rule:* one run. A table gives red, green and blue
/// right on all 16 pixels with both cards: the driver takes the setting
/// with that table for RGB planes. None: recorded with the eight
/// tables' readings; 2x across for RGB is closed and the limit (exact
/// at 1:1 across, scaled down) stands.
pub const SIG_RGB7: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'9');
/// P10o's horizontal half kernels (33 weights, 4 pixels out to the
/// centre, 64 = one).
pub const SIG_TABLES: [[i8; 33]; 8] = {
    let mut t = [[0i8; 33]; 8];
    // 0: mbxfb's.
    t[0] = [
        0, 1, 1, -1, 0, 0, 0, 0, 0, 0, 1, 2, 2, 3, 2, 1, 0, -2, -5, -7, -9, -10, -9, -5, 0, 7, 17,
        28, 39, 49, 57, 62, 64,
    ];
    // 1: the centre alone.
    t[1][32] = 64;
    // 2: a box half a pixel each way.
    t[2][28] = 32;
    t[2][29] = 64;
    t[2][30] = 64;
    t[2][31] = 64;
    t[2][32] = 64;
    // 3: a tent one pixel each way; 4: a tent two pixels each way.
    let mut k = 0;
    while k < 33 {
        if k >= 24 {
            t[3][k] = ((k - 24) * 8) as i8;
        }
        if k >= 16 {
            t[4][k] = ((k - 16) * 2) as i8;
        }
        k += 1;
    }
    // 5: the driver's fitted 2x (filled in the image from
    // `Filter::from_2x`; left 0 here).
    // 6: one weight, one pixel out; 7: one weight, two pixels out.
    t[6][24] = 64;
    t[7][16] = 64;
    t
};
/// P10p (`RP_BLEND_SIGS=A`, variant `rgbs8`; unattended): run blend-0028
/// put 8 horizontal tables under the 2x geometry. Red and blue were
/// right and the same under five of them; green told what the scaler
/// does: with a single weight one position out, green was `0xFF` on the
/// even columns and the card's own on the odd ones, the reverse of the
/// centre alone; with a tent two positions wide every pixel was the mean
/// of the card's green and `0xFF`. So the across filter runs over a row
/// of green, `0xFF`, green, `0xFF`: each RGB pixel fills two places of
/// the filter's row, its green and a fourth value that is `0xFF` for
/// RGB565, the place of the alpha an ARGB pixel carries. (That is why
/// the fetch counts an RGB row at twice the filter's step.) No
/// symmetric table can take green alone from such a row: the eight
/// tables close. Two things follow that are not tables. *Intel's
/// datasheet* has a bit that halves the row before the filter
/// (`SHCTRL` bit 15, "decimation"): if it drops the `0xFF` places the
/// row is green alone. And an ARGB8888 pixel's fourth value is ours to
/// write: with green written there too, every place holds green.
/// *Stop rule:* one run, 14 settings on the two cards and 16 pixels. A
/// setting gives red, green and blue right on all of them with no
/// under/overrun: the driver takes it for that format. None: 2x across
/// for an RGB plane is closed; the limit stands.
pub const SIG_RGB8: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'A');
/// One of P10p's settings: decimation (`SHCTRL` bit 15), the across
/// pitch, the declared width, the co-sited bit, an ARGB8888 source with
/// green in its alpha, and the centre-alone table instead of mbxfb's.
pub type SigDecim = (bool, u32, u32, bool, bool, bool);
/// P10p's settings (the across scaler first, down `0x400`, 4 taps).
pub const SIG_DECIMS: [SigDecim; 14] = [
    (false, 0x400, 120, true, false, false),
    (true, 0x400, 120, true, false, false),
    (true, 0x400, 240, true, false, false),
    (true, 0x200, 120, true, false, false),
    (true, 0x200, 240, true, false, false),
    (true, 0x800, 120, true, false, false),
    (true, 0x800, 240, true, false, false),
    (true, 0x400, 120, false, false, false),
    (true, 0x200, 240, false, false, false),
    (true, 0x400, 60, true, false, false),
    (false, 0x400, 120, true, true, false),
    (false, 0x400, 240, true, true, false),
    (false, 0x400, 120, true, true, true),
    (true, 0x400, 120, true, true, false),
];
/// P10q (`RP_BLEND_SIGS=B`, variant `rgbs9`; unattended): run blend-0029
/// found the one setting that shows an RGB plane right at 2x both ways:
/// ARGB8888 with green written in its top byte too, the across scaler
/// first, co-sited, both pitches `0x400`, 4 taps, the declared width
/// halved (16 of 16 pixels on both cards, no under/overrun); decimation
/// doubled the step across and closed. The driver took the setting as a
/// format of its own (`VideoFormat::Grgb8888`). What that run could not
/// show: its cards' green was flat, so which pixel's top byte fills the
/// column between two source pixels, and so what to write there for a
/// green that changes, is a prediction (this pixel's, so the mean of
/// this green and the next). *Dell and Windows Mobile* never scale an
/// RGB plane; *the textbook way* would trust the flat-green pass. *Ours:*
/// a green ramp across the card (16 a pixel) with four top bytes (this
/// pixel's green, the mean with the next, the next's, the mean with the
/// one before), each shown through the driver's own path, under mbxfb's
/// table and the driver's 2x one; it wins because the driver's
/// packing is then read off the hardware, not assumed, and the driver's
/// own code path is the thing proven. *Stop rule:* one run. A top byte
/// gives green on the line red and blue are on (source 12.0, 12.5, 13.0,
/// 13.5 → `C0 C8 D0 D8`) under the driver's table: `grgb` keeps or takes
/// that packing and 2x RGB is proven with it. None does: the format is
/// right for flat green alone, recorded so, and the driver says it.
pub const SIG_RGB9: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'B');
/// P10r (`RP_BLEND_SIGS=C`, variant `phase`; unattended, about 30 s): what
/// the scaler's control words do, copied from Linux and "not understood"
/// (docs/drivers/display.toml: `display.svctrl`, `display.svctrl-filter`,
/// `display.vscoeff`). *Linux and the textbook* set both of `SVCTRL`'s
/// phases and `SHCTRL`'s first one to one value at every scale. *Ours:* a
/// film's own format with a brightness that climbs one step a source pixel,
/// read back through one-pixel holes ([`rp_drv_mbx_display::sig::Basis`]):
/// each output pixel then says, to 1/20 of a pixel, which source place it
/// shows. Down under six `SVCTRL` values and across under three first
/// phases, at two enlargements, 2x and a shrink. Then one bright source
/// line under Linux's table and under the one computed for the chip
/// ([`rp_drv_mbx_display::filter::UP`]): the weights themselves come back.
/// *Why it wins:* a picture half a source pixel off its place looks merely
/// soft; this says by how much and which bits move it. *Stop rule:* one
/// run. The phases follow the words: the driver centres every scale and
/// takes the computed table. They don't: Linux's value is shown to do
/// nothing, and is recorded so.
pub const SIG_PHASE: bool =
    matches!(option_env!("RP_BLEND_SIGS"), Some(v) if v.as_bytes()[0] == b'C');
/// P10r's scales: the source's size, the output's.
pub const PHASE_SCALES: [((u16, u16), (u16, u16)); 4] = [
    ((240, 320), (480, 640)),
    ((320, 400), (480, 600)),
    ((360, 480), (480, 640)),
    ((480, 640), (360, 480)),
];
/// P10r's `SVCTRL` values: Linux's, none, twice it, each half alone, half it.
pub const PHASE_SVCTRL: [u32; 6] = [0x0400_0400, 0, 0x0800_0800, 0x400, 0x0400_0000, 0x0200_0200];
/// P10r's first phases across (5.11): the driver's 4.0, a quarter pixel less
/// and more.
pub const PHASE_FIRST: [u32; 3] = [4 << 11, (4 << 11) - 0x200, (4 << 11) + 0x200];
/// P10r's climb: this much brightness (luma) a source pixel.
pub const PHASE_CLIMB: usize = 21;
/// P10r's luma at source place `at` for a climb that starts at `from`.
#[must_use]
pub const fn phase_luma(at: usize, from: usize) -> u8 {
    let up = at.saturating_sub(from) * PHASE_CLIMB;
    (16 + if up > 219 { 219 } else { up }) as u8
}
/// The source place, in hundredths of a pixel, that a grey of `level` (the
/// screen's 0-255) shows on that climb.
#[must_use]
pub const fn phase_place(level: u32, from: usize) -> u32 {
    from as u32 * 100 + level * 219 * 100 / 255 / PHASE_CLIMB as u32
}
/// P10q's green at source column `x`: 16 a pixel (`0xC0` at 12, `0xD0`
/// at 13), wrapping every 16 columns.
#[must_use]
pub const fn sig_ramp(x: usize) -> u8 {
    (x * 16 % 256) as u8
}
/// P10j's basis: black, the 24 one-bit colours, then seven checks.
pub const SIG_BASIS: [u32; 32] = {
    let mut t = [0u32; 32];
    let mut i = 0;
    while i < 24 {
        t[i + 1] = 1 << i;
        i += 1;
    }
    t[25] = 0x00FF_FFFF;
    t[26] = 0x0012_3456;
    t[27] = 0x00AB_CDEF;
    t[28] = 0x0080_8080;
    t[29] = 0x0001_0101;
    t[30] = 0x00F8_FCF8;
    t[31] = 0x0000_0003;
    t
};
/// P10j's hole in the opaque graphics plane (left, top, right, bottom):
/// inside the 64 x 64 video plane at line 128, 8 pixels in.
pub const SIG_HOLE: (usize, usize, usize, usize) = (8, 136, 56, 184);
/// P10i's third image: colour `i` of its 256: 32 reds, 64 greens, 32
/// blues, 32 greys, then mixed ones.
#[must_use]
pub const fn sig_rgb_value(i: u32) -> u16 {
    (match i {
        0..=31 => i << 11,
        32..=95 => (i - 32) << 5,
        96..=127 => i - 96,
        128..=159 => {
            let v = i - 128;
            v << 11 | (v << 1 | v >> 4) << 5 | v
        }
        _ => i.wrapping_mul(0x6C8F) & 0xFFFF,
    }) as u16
}
/// RGB 3:3:2 as RGB565, the short fields widened by zeros (`false`) or by
/// repeating their top bits (`true`).
#[must_use]
pub const fn rgb332_as_565(v: u32, repeat: bool) -> u16 {
    let (r, g, b) = (v >> 5 & 7, v >> 2 & 7, v & 3);
    if repeat {
        ((r << 2 | r >> 1) << 11 | (g << 3 | g) << 5 | (b << 3 | b << 1 | b >> 1)) as u16
    } else {
        (r << 13 | g << 8 | b << 3) as u16
    }
}
/// P10i's scaler settings: (format: 0 RGB565, 1 UYVY; source width;
/// source height; vertical taps; whether the whole grid of pitches runs
/// or the short one).
pub const SIG_SCALES: [(u8, u16, u16, u8, bool); 9] = [
    (0, 240, 320, 1, true),
    (1, 240, 320, 1, true),
    (0, 120, 320, 1, false),
    (0, 400, 320, 1, false),
    (0, 240, 160, 1, false),
    (0, 240, 480, 1, false),
    (0, 240, 320, 2, false),
    (0, 240, 320, 4, false),
    (1, 240, 320, 4, false),
];
/// See [`SIG_SCALES`]: the across and down pitches of the whole grid and
/// of the short one.
pub const SIG_PITCHES: [(&[u32], &[u32]); 2] = [
    (
        &[0x1000, 0xC00, 0x800, 0x600, 0x400, 0x300, 0x200],
        &[0x1000, 0xC00, 0x800, 0x600, 0x400, 0x200],
    ),
    (&[0x1000, 0x800, 0x400], &[0x800, 0x400]),
];
/// P10g (`RP_BLEND_KEYS=3`, variant `keys3`; watched, 18 steps): three of
/// the questions the hardware page still asked (R617). The planes'
/// format codes 1, 2 and 3, which Intel's datasheet leaves out and run D
/// showed as 8, 16 and 8 bits a pixel: a picture whose bars are one bit
/// each, so a photograph names every bit's colour, beside the same
/// picture under a known code. And the destination key run blend-0015
/// found (`VSCADR` bit 30 alone) with a second colour and other masks.
/// And the scaler's two directions tied together for RGB (run GC2CD: the
/// picture's height followed the down pitch times the across ratio): a
/// picture of 16 bands through across pitches not tried before, where a
/// coupling that multiplies and one that switches give different counts.
pub const KEYS3: bool = matches!(option_env!("RP_BLEND_KEYS"), Some(v) if v.as_bytes()[0] == b'3');
/// See [`KEYS3`]: each step's name and the question on the screen.
pub const KEY3_STEPS: [(&str, &str); 18] = [
    (
        "8-BIT CONTROL: CODE 0, PALETTE ON",
        "8 BARS AND A RAMP IN COLOR?",
    ),
    ("CODE 0, PALETTE OFF", "THE SAME IN GREYS?"),
    ("CODE 1, PALETTE OFF", "WHAT COLOR IS EACH BAR?"),
    ("CODE 1, PALETTE ON", "WHAT COLOR IS EACH BAR?"),
    ("CODE 3, PALETTE OFF", "WHAT COLOR IS EACH BAR?"),
    ("CODE 3, PALETTE ON", "WHAT COLOR IS EACH BAR?"),
    (
        "16-BIT CONTROL: CODE 7 (565)",
        "5 BLUE, 6 GREEN, 5 RED BARS?",
    ),
    ("CODE 2, PALETTE OFF", "WHAT COLOR IS EACH BAR?"),
    ("CODE 2, PALETTE ON", "WHAT COLOR IS EACH BAR?"),
    ("VIDEO BIT 30, KEY YELLOW", "BLOCKS ON THE LEFT HALF ONLY?"),
    (
        "VIDEO BIT 30, GREEN MASK, KEY 0",
        "BLOCKS ON THE RIGHT HALF ONLY?",
    ),
    ("VIDEO BIT 30, MASK 0", "BLOCKS EVERYWHERE, OR NOWHERE?"),
    ("RGB ACROSS 800 DOWN 800", "16 BANDS IN THE TOP HALF?"),
    ("RGB ACROSS 400 DOWN 800", "16 BANDS FILL THE SCREEN?"),
    ("RGB ACROSS 1000 DOWN 800", "HOW MANY BANDS, HOW FAR DOWN?"),
    ("RGB ACROSS 600 DOWN 800", "HOW MANY BANDS, HOW FAR DOWN?"),
    ("RGB ACROSS 1000 DOWN 400", "HOW MANY BANDS, HOW FAR DOWN?"),
    ("UYVY ACROSS 400 DOWN 800", "16 BANDS IN THE TOP HALF?"),
];
/// P10g's scaler picture, 240 x 640 (the source is its top 320 rows):
/// sixteen bands of 20 rows, white and black in turn, each band's left
/// 40 pixels the other shade so a band is told from a blank screen;
/// under the source, mid grey. `0` black, `1` white, `2` grey.
#[must_use]
pub const fn bands(x: usize, y: usize) -> u8 {
    if y >= 320 {
        2
    } else {
        (y / 20 + (x < 40) as usize).is_multiple_of(2) as u8
    }
}
/// P10g's 8-bit picture below the label band: eight bars of one bit
/// each (bit 0 at the left), a ramp of all 256 values, and the values
/// 0 and 255 side by side.
#[must_use]
pub const fn bits8(x: usize, y: usize) -> u8 {
    if y < 360 {
        1 << (x / 60)
    } else if y < 500 {
        (x * 256 / 480) as u8
    } else if x < 240 {
        0
    } else {
        255
    }
}
/// P10g's 16-bit picture: sixteen bars of one bit each (bit 0 at the
/// left), then all bits set, then none.
#[must_use]
pub const fn bits16(x: usize, y: usize) -> u16 {
    if y < 440 {
        1 << (x / 30)
    } else if y < 540 {
        0xFFFF
    } else {
        0
    }
}
/// P10f's steps: (label, what to look for).
pub const KEY2_STEPS: [(&str, &str); 8] = [
    ("CONTROL: CARD OVER 2 HALVES", "6 SOLID BLOCKS ON GREY?"),
    (
        "VIDEO ON TOP, KEY BITS 30+29",
        "A BLOCK GONE, OR RIGHT HALF GONE?",
    ),
    ("VIDEO ON TOP, BIT 30 ALONE", "ANYTHING GONE?"),
    ("GRAPHICS KEY, PLANE ALPHA", "TOP LEFT MAGENTA GONE?"),
    ("GRAPHICS KEY, OPAQUE PLANE", "TOP LEFT MAGENTA GONE?"),
    ("BIT 30 ALONE OVER WALLPAPER", "BLOCKS AND WALLPAPER SEEN?"),
    ("CHIP FADES, 1 TABLE A FRAME", "SMOOTH FADE, NO FLASHING?"),
    (
        "CHIP FADES, HALF A TABLE A FRAME",
        "SMOOTH FADE, NO FLASHING?",
    ),
];
/// P10f's graphics plane under the video plane (steps 1 to 3): yellow on
/// the left, magenta on the right, opaque. The card's magenta block is on
/// the left, so a key on the video plane's own pixel opens yellow there,
/// and a key on the pixel below takes the right half.
#[must_use]
pub const fn halves(x: usize) -> u16 {
    if x < 240 { 0xFFF0 } else { 0xFF0F }
}
/// P10f's fades (steps 7 and 8): frame `f`'s pairs out of the two gamma
/// tables at `level` 64ths, `per` pairs a frame (17: one table a frame,
/// the planes in turn; 9: half a table a frame, the last pair repeated
/// where a half has 8).
#[must_use]
pub fn fade_pairs(f: u32, level: u32, per: usize) -> [(usize, u32); 17] {
    const GFXGAM: usize = 0x2250;
    const VIDGAM: usize = 0x2200;
    let table = gamma_ramp(level);
    let (base, from, n) = if per == 17 {
        (if f.is_multiple_of(2) { GFXGAM } else { VIDGAM }, 0, 17)
    } else {
        let base = if f % 4 < 2 { GFXGAM } else { VIDGAM };
        if f.is_multiple_of(2) {
            (base, 0, 9)
        } else {
            (base, 9, 8)
        }
    };
    core::array::from_fn(|k| {
        let i = from + if k < n { k } else { n - 1 };
        (base + 4 * i, table[i])
    })
}
/// P10d's second palette (step 16 of 22, loaded by a register list):
/// green by column, blue by row, so it cannot be taken for step 15's.
#[must_use]
pub const fn palette2(i: u32) -> u32 {
    match i {
        0 => 0x10_1020,
        255 => 0xFF_FFFF,
        _ => 0x80_0000 | (i % 16 * 17) << 8 | (i / 16 * 17),
    }
}
/// P10d's gamma table for step `i` (17 points): half, inverted, red
/// only; the video plane's half; otherwise none.
#[must_use]
pub const fn keys_gamma(i: usize) -> Option<[u32; 17]> {
    let one = gamma_ramp(64);
    match i {
        16 | 19 => Some(gamma_ramp(32)),
        17 => {
            let mut t = [0u32; 17];
            let mut k = 0;
            while k < 17 {
                t[k] = one[16 - k];
                k += 1;
            }
            Some(t)
        }
        18 => {
            let mut t = one;
            let mut k = 0;
            while k < 17 {
                t[k] &= 0xFF_0000;
                k += 1;
            }
            Some(t)
        }
        _ => None,
    }
}
/// P10d's graphics-plane key for step `i` of [`KEY_STEPS`]: (key, mask,
/// `GSCADR` bits), or none. Steps 1-5 compare the plane itself (bits 30
/// and 29), 6-8 the plane below (bit 30).
#[must_use]
pub const fn keys_gfx(i: usize) -> Option<(u32, u32, u32)> {
    match i {
        1 => Some((0x00F0_00F0, 0x00F0_F0F0, 3 << 29)),
        2 => Some((0x00FF_00FF, 0x00FF_FFFF, 3 << 29)),
        3 => Some((0x00F0_00F0, 0x00FF_FFFF, 3 << 29)),
        4 => Some((0x00F0_00F0, 0, 3 << 29)),
        5 => Some((0x0000_F000, 0x0000_F000, 3 << 29)),
        6 => Some((0x00F0_00F0, 0x00F0_F0F0, 1 << 30)),
        7 => Some((0x00F0_00F0, 0, 1 << 30)),
        8 => Some((0x0012_3456, 0x00FF_FFFF, 1 << 30)),
        _ => None,
    }
}
/// P10d's cursor for step `i`: `HCCTRL` without its address, `HCSIZE`,
/// `HCPOS`, `HCBADR`, `HCCKMSK`; or none. The cursor sits in slot 2.
#[must_use]
pub const fn keys_cursor(i: usize) -> Option<[u32; 5]> {
    // Enabled, pixel alpha, ARGB4444.
    const ON: u32 = 1 << 31 | 3 << 26 | 4 << 23;
    const SQUARE: u32 = 2 << 29 | 7 << 16 | 7;
    const AT: u32 = 100 << 12 | 200;
    const ALPHA: u32 = 0xFF << 24;
    match i {
        10 => Some([ON | 3 << 28, SQUARE, AT, ALPHA | 0x00F0_F000, 0x00F0_F0F0]),
        11 => Some([ON, 2 << 29 | 7 << 16 | 1, AT, ALPHA, 0]),
        12 => Some([ON, SQUARE, 1 << 30 | 16 << 24 | AT, ALPHA, 0]),
        13 => Some([ON, SQUARE, 0xFE0 << 12 | 300, ALPHA, 0]),
        _ => None,
    }
}
/// P10d's second cursor picture (step 13 of 15): [`cursor`] with the X
/// cyan and the inside half red.
#[must_use]
pub const fn cursor2(x: usize, y: usize) -> u16 {
    match cursor(x, y) {
        0xFFF0 => 0xF0FF,
        0x8000 => 0x8F00,
        c => c,
    }
}

/// Run P10e (`RP_BLEND_RLD`; device build `RP_BLEND_RLD=1 cargo xtask
/// codegen-variant rp-blend rld`), unattended, a few seconds: **the
/// display's register load list** (Intel's datasheet 4.13.20-21: `DLSTS`
/// `0x2300`, `DLLCTRL` `0x2304`), which neither Dell's driver nor mbxfb
/// uses and no run has tried. The datasheet's words: a list of register
/// address / data pairs (8 bytes each) held in the chip's memory, its
/// place (bits 22-0, in 16 bytes) and its length in pairs (bits 31-24)
/// given with a valid bit (23) that the chip clears at the start of
/// VSYNC as it takes the list. Not said: what an address is (the
/// register's offset or its whole address) and which word comes first.
/// The run finds both with harmless registers (the background colour,
/// the off cursor's blend word and key mask), then asks how long a list
/// takes, whether its length is honoured, and whether the palette and
/// the gamma tables (4.15, never tried either) load through it; and it
/// logs the gamma tables as found.
pub const RLD: bool = option_env!("RP_BLEND_RLD").is_some();
/// One pair of a register load list in the form the run found: the
/// address as the register's offset or as its whole address
/// (`0x03FE_0000` on), the address first or second.
#[must_use]
pub const fn rld_pair(absolute: bool, addr_first: bool, off: u32, data: u32) -> [u32; 2] {
    let a = if absolute { 0x03FE_0000 | off } else { off };
    if addr_first { [a, data] } else { [data, a] }
}
/// `DLLCTRL` for a list of `pairs` pairs at byte `at` of the chip's
/// memory, valid.
#[must_use]
pub const fn rld_post(at: usize, pairs: u32) -> u32 {
    pairs << 24 | 1 << 23 | (at / 16) as u32
}
/// A gamma table that leaves colours as they are scaled by `num` / 64:
/// 17 points, the last 255 at full scale (the datasheet's default).
#[must_use]
pub const fn gamma_ramp(num: u32) -> [u32; 17] {
    let mut t = [0u32; 17];
    let mut k = 0;
    while k < 17 {
        let full = if k == 16 { 255 } else { k as u32 * 16 };
        let v = full * num / 64;
        t[k] = v << 16 | v << 8 | v;
        k += 1;
    }
    t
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
    /// Line 3 on screen: what the user should see.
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

    #[inline(never)]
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

    /// The P10c steps (R606, after run blend-0009).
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

    /// Run P10e: the register load list (see [`super::RLD`]).
    fn rld_steps<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        const AT: usize = 0xEA_0000;
        const DLSTS: usize = 0x2300;
        const DLLCTRL: usize = 0x2304;
        const BG: usize = layers::reg::BGCOLOR;
        const HCBADR: usize = 0x2130;
        const HCCKMSK: usize = 0x2140;
        const GFXGAM: usize = 0x2250;
        const VIDGAM: usize = 0x2200;
        let us = |t: u32| rt::ticks().wrapping_sub(t) / 13 * 4;
        let saved = [
            d.regs().read32(BG),
            d.regs().read32(HCBADR),
            d.regs().read32(HCCKMSK),
        ];
        let _ = writeln!(
            RunLog,
            "P10E found: DLSTS {:08X} DLLCTRL {:08X} GSCTRL {:08X} VSCTRL {:08X} DINTRCNT {:08X}",
            d.regs().read32(DLSTS),
            d.regs().read32(DLLCTRL),
            d.regs().read32(reg::GSCTRL),
            d.regs().read32(layers::reg::VSCTRL),
            d.regs().read32(0x2180),
        );
        for (name, base) in [("GFXGAM", GFXGAM), ("VIDGAM", VIDGAM)] {
            let _ = write!(RunLog, "P10E found {name}:");
            for k in 0..17 {
                let _ = write!(RunLog, " {:06X}", d.regs().read32(base + 4 * k));
            }
            let _ = writeln!(RunLog);
        }
        // Posts a list and watches for 50 ms: when the valid bit went,
        // when the first of the three watched registers changed (time and
        // scan line), and the status at the end.
        let post = |d: &mut Display<B>,
                    vram: &mut [u8],
                    what: &str,
                    list: &[[u32; 2]],
                    len: u32|
         -> [u32; 3] {
            for (k, pair) in list.iter().enumerate() {
                vram[AT + 8 * k..AT + 8 * k + 4].copy_from_slice(&pair[0].to_le_bytes());
                vram[AT + 8 * k + 4..AT + 8 * k + 8].copy_from_slice(&pair[1].to_le_bytes());
            }
            let r = d.regs();
            for off in [BG, HCBADR, HCCKMSK] {
                r.write32(off, 0);
            }
            let before = r.read32(DLSTS);
            let line0 = r.read32(reg::DVLNUM) & 0xFFF;
            let t = rt::ticks();
            r.write32(DLLCTRL, super::rld_post(AT, len));
            let (mut gone, mut hit) = (None, None);
            let (mut busy, mut polls) = (0u32, 0u32);
            let mut busy_span: Option<(u32, u32)> = None;
            while us(t) < 50_000 {
                let c = r.read32(DLLCTRL);
                let s = r.read32(DLSTS);
                polls += 1;
                if s & 1 << 23 == 0 {
                    busy += 1;
                    let now = us(t);
                    busy_span = Some((busy_span.map_or(now, |b| b.0), now));
                }
                if gone.is_none() && c & 1 << 23 == 0 {
                    gone = Some((us(t), r.read32(reg::DVLNUM) & 0xFFF));
                }
                if hit.is_none() && (r.read32(BG) | r.read32(HCBADR) | r.read32(HCCKMSK)) != 0 {
                    hit = Some((us(t), r.read32(reg::DVLNUM) & 0xFFF));
                }
            }
            let out = [r.read32(BG), r.read32(HCBADR), r.read32(HCCKMSK)];
            let _ = writeln!(
                RunLog,
                "P10E {what}: {len} pairs posted at line {line0}; valid bit gone {gone:?} (us, line), a register changed {hit:?}; BGCOLOR {:08X} HCBADR {:08X} HCCKMSK {:08X}; DLSTS {before:08X} -> {:08X} (busy in {busy} of {polls} polls, first and last at {busy_span:?} us), DLLCTRL {:08X}",
                out[0],
                out[1],
                out[2],
                r.read32(DLSTS),
                r.read32(DLLCTRL),
            );
            r.write32(DLLCTRL, 0);
            rt::check_in();
            out
        };
        // The form: both words the same, so the order cannot matter.
        let a = post(
            d,
            vram,
            "offset form, both words 0x2174",
            &[[0x2174, 0x2174]],
            1,
        );
        let b = post(
            d,
            vram,
            "whole-address form, both words 0x03FE2174",
            &[[0x03FE_2174, 0x03FE_2174]],
            1,
        );
        let absolute = match (a[0] != 0, b[0] != 0) {
            (true, _) => false,
            (false, true) => true,
            (false, false) => {
                let _ = writeln!(
                    RunLog,
                    "P10E: neither form changed BGCOLOR: the list is not reached by the datasheet's words (stop rule)"
                );
                for (off, v) in [BG, HCBADR, HCCKMSK].into_iter().zip(saved) {
                    d.regs().write32(off, v);
                }
                return;
            }
        };
        // The order: the pair names BGCOLOR and the cursor's blend word,
        // each a harmless register's address and a harmless value.
        let pair = super::rld_pair(absolute, true, 0x2174, 0);
        let other = super::rld_pair(absolute, true, 0x2130, 0);
        let c = post(
            d,
            vram,
            "order: BGCOLOR's address, then HCBADR's",
            &[[pair[0], other[0]]],
            1,
        );
        let addr_first = c[0] != 0;
        let _ = writeln!(
            RunLog,
            "P10E form: address {}, {}",
            if absolute {
                "whole (0x03FE0000 on)"
            } else {
                "the register's offset"
            },
            if addr_first {
                "address first, data second"
            } else {
                "data first, address second"
            }
        );
        let p = |off: usize, data: u32| super::rld_pair(absolute, addr_first, off as u32, data);
        let three = [
            p(BG, 0x00AA_0001),
            p(HCBADR, 0x00AA_0002),
            p(HCCKMSK, 0x00AA_0003),
        ];
        post(d, vram, "three pairs", &three, 3);
        post(d, vram, "three pairs in memory, length 2", &three, 2);
        post(d, vram, "three pairs in memory, length 0", &three, 0);
        // The same register three times: which write stays.
        let same = [p(BG, 0x0011_1111), p(BG, 0x0022_2222), p(BG, 0x0033_3333)];
        post(d, vram, "BGCOLOR three times", &same, 3);
        // A long list: 255 pairs to BGCOLOR, the last its own mark.
        let mut long = [[0u32; 2]; 255];
        for (k, w) in long.iter_mut().enumerate() {
            *w = p(BG, 0x0050_0000 | k as u32);
        }
        post(
            d,
            vram,
            "255 pairs to BGCOLOR (the last 0x005000FE)",
            &long,
            255,
        );

        // Gamma by the CPU: does a write land anywhere in the frame (the
        // palette's lands only in the vertical blank)? Each write is the
        // found value with one bit turned, read back, and put back.
        let r = d.regs();
        let g0 = r.read32(GFXGAM + 4 * 8);
        let (mut ok_shown, mut n_shown, mut ok_blank, mut n_blank) = (0u32, 0u32, 0u32, 0u32);
        for _ in 0..4_000u32 {
            let line = r.read32(reg::DVLNUM) & 0xFFF;
            r.write32(GFXGAM + 4 * 8, g0 ^ 0x01_0101);
            let ok = r.read32(GFXGAM + 4 * 8) == g0 ^ 0x01_0101;
            r.write32(GFXGAM + 4 * 8, g0);
            if line < 640 {
                n_shown += 1;
                ok_shown += u32::from(ok);
            } else {
                n_blank += 1;
                ok_blank += u32::from(ok);
            }
            rt::delay_us(37);
        }
        let back = r.read32(GFXGAM + 4 * 8) == g0;
        let _ = writeln!(
            RunLog,
            "P10E gamma by the CPU (GFXGAM8, found {g0:08X}): read back in {ok_shown} of {n_shown} writes on shown lines, {ok_blank} of {n_blank} in the blank; put back: {back}"
        );
        rt::check_in();
        // Gamma by a list: the 17 points with one bit turned, then back.
        let found: [u32; 17] = core::array::from_fn(|k| d.regs().read32(GFXGAM + 4 * k));
        for (what, turn) in [("turned", 0x01_0101u32), ("put back", 0)] {
            let list: [[u32; 2]; 17] = core::array::from_fn(|k| p(GFXGAM + 4 * k, found[k] ^ turn));
            post(d, vram, "17 gamma points", &list, 17);
            let n = (0..17)
                .filter(|&k| d.regs().read32(GFXGAM + 4 * k) == found[k] ^ turn)
                .count();
            let _ = writeln!(
                RunLog,
                "P10E gamma by a list, {what}: {n} of 17 points read as sent"
            );
        }
        // The palette by a list: 255 entries, each its own colour; what
        // can be read is the register after it (the last entry's word).
        let mut pal = [[0u32; 2]; 255];
        for (k, w) in pal.iter_mut().enumerate() {
            *w = p(GPLUT, (k as u32) << 24 | super::palette(k as u32));
        }
        post(d, vram, "255 palette entries", &pal, 255);
        let _ = writeln!(
            RunLog,
            "P10E palette by a list: GPLUT reads {:08X} (the last entry sent {:08X})",
            d.regs().read32(GPLUT),
            pal[254][usize::from(addr_first)]
        );
        // What GPLUT reads by scan line (no write between): the first
        // word seen on shown lines and in the blank.
        let (mut shown, mut blank) = (None, None);
        for _ in 0..3_000u32 {
            let line = d.regs().read32(reg::DVLNUM) & 0xFFF;
            let v = d.regs().read32(GPLUT);
            if line < 640 {
                shown.get_or_insert(v);
            } else if line >= 644 {
                blank.get_or_insert(v);
            }
            rt::delay_us(29);
        }
        let _ = writeln!(
            RunLog,
            "P10E GPLUT read with no write: on shown lines {shown:08X?}, in the blank {blank:08X?}"
        );
        rt::check_in();
        // A list that posts the next list: two lists, each setting the
        // background colour and then DLLCTRL to the other. If the chip
        // takes a list posted by a list, the colour swaps every frame
        // with no CPU write.
        const AT2: usize = AT + 0x100;
        let a = [p(BG, 0x0011_1111), p(DLLCTRL, super::rld_post(AT2, 2))];
        let b = [p(BG, 0x0022_2222), p(DLLCTRL, super::rld_post(AT, 2))];
        for (at, list) in [(AT, a), (AT2, b)] {
            for (k, pair) in list.iter().enumerate() {
                vram[at + 8 * k..at + 8 * k + 4].copy_from_slice(&pair[0].to_le_bytes());
                vram[at + 8 * k + 4..at + 8 * k + 8].copy_from_slice(&pair[1].to_le_bytes());
            }
        }
        let r = d.regs();
        r.write32(BG, 0);
        let t = rt::ticks();
        r.write32(DLLCTRL, super::rld_post(AT, 2));
        let _ = write!(
            RunLog,
            "P10E a list posting a list, BGCOLOR's changes (us, value):"
        );
        let (mut last, mut changes) = (0u32, 0u32);
        while us(t) < 200_000 {
            let v = r.read32(BG);
            if v != last && changes < 16 {
                let _ = write!(RunLog, " ({}, {v:06X})", us(t));
                last = v;
                changes += 1;
            }
        }
        // Stop: the lists no longer post, then nothing is posted.
        for at in [AT, AT2] {
            let stop = p(BG, 0);
            vram[at + 8..at + 12].copy_from_slice(&stop[0].to_le_bytes());
            vram[at + 12..at + 16].copy_from_slice(&stop[1].to_le_bytes());
        }
        r.write32(DLLCTRL, 0);
        rt::delay_us(40_000);
        r.write32(DLLCTRL, 0);
        let _ = writeln!(
            RunLog,
            "; {changes} changes in 200 ms; stopped: DLLCTRL {:08X} DLSTS {:08X}",
            r.read32(DLLCTRL),
            r.read32(DLSTS)
        );
        rt::check_in();
        // The bus's read prefetch (datasheet 4.3.1-4.3.3: `SYSCFG` bit 0,
        // "acceleration of burst read transactions", between `PFBASE`
        // and `PFCEIL`; Windows Mobile leaves it off): 256 KiB of the
        // chip's memory read by the CPU a word at a time, off and on,
        // twice each, the sums compared. Stop rule: one run; a sum that
        // differs closes it as unsafe, a time within 2% as no gain.
        const SYSCFG: usize = 0;
        let r = d.regs();
        let cfg = r.read32(SYSCFG);
        let _ = writeln!(
            RunLog,
            "P10E bus: SYSCFG {cfg:08X} PFBASE {:08X} PFCEIL {:08X} POLLFLAG {:08X}; GPIOCGF {:08X} GPIOSTAT {:08X}; PWMCFG {:08X}",
            r.read32(0x4),
            r.read32(0x8),
            r.read32(0xC),
            r.read32(0x6C),
            r.read32(0x78),
            r.read32(0x204),
        );
        for k in 0..0x4_0000usize {
            vram[AT + k] = (k as u32).wrapping_mul(0x9E37_79B1).to_le_bytes()[3];
        }
        for (what, bit) in [("off", 0u32), ("on", 1), ("off", 0), ("on", 1)] {
            d.regs().write32(SYSCFG, cfg & !1 | bit);
            let t = rt::ticks();
            let mut sum = 0u32;
            for w in vram[AT..AT + 0x4_0000].chunks_exact(4) {
                let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                sum = sum.rotate_left(1) ^ core::hint::black_box(v);
            }
            let took = us(t);
            let _ = writeln!(
                RunLog,
                "P10E read prefetch {what} (SYSCFG reads {:08X}): 256 KiB in {took} us, sum {sum:08X}",
                d.regs().read32(SYSCFG)
            );
            rt::check_in();
        }
        d.regs().write32(SYSCFG, cfg);
        for (off, v) in [BG, HCBADR, HCCKMSK].into_iter().zip(saved) {
            d.regs().write32(off, v);
        }
    }

    /// The P10d steps ([`super::KEY_STEPS`]): the keys and the cursor by
    /// the datasheet's fields.
    fn key_steps<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{Blend, Layer, Slot, VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane, reglist};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        /// Clear yellow: unseen under pixel alpha, shown where a key
        /// puts the plane's own pixel on screen.
        const CLEAR_YELLOW: u16 = 0x0FF0;
        let (_, wall) = Stage::A.planes();
        d.regs().write32(layers::reg::BGCOLOR, 0x0000_6020);
        let extra: [u32; 5] = core::array::from_fn(|k| d.regs().read32(PLANE_EXTRA[k].1));
        let found = [
            d.regs().read32(reg::GBBASE),
            d.regs().read32(reg::GDRCTRL),
            d.regs().read32(layers::reg::VBBASE),
        ];
        const GFXGAM: usize = 0x2250;
        const VIDGAM: usize = 0x2200;
        /// The lists' place in the chip's memory.
        const LIST_AT: usize = 0xEA_0000;
        let gamma_found: [[u32; 17]; 2] =
            [GFXGAM, VIDGAM].map(|base| core::array::from_fn(|k| d.regs().read32(base + 4 * k)));
        // The card as an opaque picture for the video plane, the indexed
        // grid, the cursor's two pictures (the second 512 address units of
        // 16 bytes on: the datasheet's "CBASE_ADR + 64*64/8").
        for y in 0..H {
            let mut row = [0u8; W * 2];
            for x in 0..W {
                let c = super::card(x, y).unwrap_or(0x0333) | 0xF000;
                row[2 * x..2 * x + 2].copy_from_slice(&c.to_le_bytes());
            }
            vram[CARD2_AT + y * W * 2..][..W * 2].copy_from_slice(&row);
        }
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
                vram[at + 8192..at + 8194].copy_from_slice(&super::cursor2(x, y).to_le_bytes());
            }
        }
        let label_plane = Plane {
            format: PixelFormat::Argb4444,
            width: W as u16,
            height: H as u16,
            offset: LABEL_AT,
            stride: W * 2,
        };
        let n = super::KEY_STEPS.len();
        for (i, (name, expect)) in super::KEY_STEPS.iter().enumerate() {
            let mut head = [0u8; 32];
            let mut l = Buf(&mut head, 0);
            let _ = write!(l, "STEP {} OF {n} (P10D)", i + 1);
            let len = l.1;
            let head = core::str::from_utf8(&head[..len]).unwrap_or("STEP");
            label(vram, [head, name, expect]);
            // Under the band: the six blocks; for the steps that key on
            // the plane below, clear yellow all over; for the video
            // plane's own key and the cursor steps, nothing.
            for y in LABEL_BAND..H {
                for x in 0..W {
                    let c = match i {
                        0..=5 | 16..=19 | 21 => super::card(x, y),
                        6..=8 => Some(CLEAR_YELLOW),
                        _ => None,
                    };
                    if let Some(c) = c {
                        let at = LABEL_AT + (y * W + x) * 2;
                        vram[at..at + 2].copy_from_slice(&c.to_le_bytes());
                    }
                }
            }
            if (6..=9).contains(&i) {
                let card = VideoPlane::new(VideoFormat::Argb4444, W as u16, H as u16, CARD2_AT);
                d.show_video(&card, blendtest::VIDEO);
            } else {
                d.show_video(&wall, blendtest::VIDEO);
            }
            d.set_graphics(&label_plane, blendtest::GRAPHICS);
            let r = d.regs();
            r.write32(0x2110, 2 << 29 | 7 << 16 | 7);
            if let Some((key, mask, bits)) = super::keys_gfx(i) {
                let b = r.read32(reg::GBBASE);
                r.write32(reg::GBBASE, b & 0xFF00_0000 | key);
                let m = r.read32(reg::GDRCTRL);
                r.write32(reg::GDRCTRL, m & 0xFF00_0000 | mask);
                let a = r.read32(reg::GSCADR);
                r.write32(reg::GSCADR, a | bits);
            }
            if i == 9 {
                let b = r.read32(layers::reg::VBBASE);
                r.write32(layers::reg::VBBASE, b & 0xFF00_0000 | 0x00F0_00F0);
                r.write32(0x2044, 0x00F0_F0F0);
                let a = r.read32(layers::reg::VSCADR);
                r.write32(layers::reg::VSCADR, a | 3 << 29);
            }
            if let Some([ctrl, size, pos, badr, mask]) = super::keys_cursor(i) {
                r.write32(0x2110, size);
                r.write32(0x2120, pos);
                r.write32(0x2130, badr);
                r.write32(0x2140, mask);
                r.write32(layers::reg::HCCTRL, ctrl | (CUR_AT / 16) as u32);
            }
            let mut chain = None;
            if let Some(table) = super::keys_gamma(i) {
                // The table by the CPU (run blend-0011: a gamma write
                // lands on any line), the plane's gamma bit on, and the
                // cursor shown: is it dimmed with the graphics plane?
                let (base, ctrl) = if i == 19 {
                    (VIDGAM, layers::reg::VSCTRL)
                } else {
                    (GFXGAM, reg::GSCTRL)
                };
                for (k, v) in table.iter().enumerate() {
                    r.write32(base + 4 * k, *v);
                }
                let c = r.read32(ctrl);
                r.write32(ctrl, c | 1 << 26);
                r.write32(0x2120, 300 << 12 | 500);
                r.write32(0x2130, 0xFF << 24);
                r.write32(
                    layers::reg::HCCTRL,
                    1 << 31 | 3 << 26 | 4 << 23 | (CUR_AT / 16) as u32,
                );
            }
            if i == 20 {
                // The chip moves the cursor itself: 120 lists, one a
                // frame, each the cursor's place and the next list.
                r.write32(0x2130, 0xFF << 24);
                r.write32(0x2120, 300);
                r.write32(
                    layers::reg::HCCTRL,
                    1 << 31 | 3 << 26 | 4 << 23 | (CUR_AT / 16) as u32,
                );
                let mut c = reglist::Chain::new(LIST_AT, 1);
                for f in 0..120u32 {
                    c.frame(vram, &[(0x2120, (f * 416 / 119) << 12 | 300)]);
                }
                let start = c.finish(vram, true);
                d.regs().write32(reglist::DLLCTRL, start);
                chain = Some(c);
            } else if i == 21 {
                // The chip fades both planes out and in: 128 lists of
                // the two gamma tables.
                let r = d.regs();
                for ctrl in [reg::GSCTRL, layers::reg::VSCTRL] {
                    let c = r.read32(ctrl);
                    r.write32(ctrl, c | 1 << 26);
                }
                let mut c = reglist::Chain::new(LIST_AT, 34);
                for f in 0..128u32 {
                    let level = if f < 64 { 64 - f } else { f - 63 };
                    let table = super::gamma_ramp(level);
                    let pairs: [(usize, u32); 34] = core::array::from_fn(|k| {
                        let base = if k < 17 { GFXGAM } else { VIDGAM };
                        (base + 4 * (k % 17), table[k % 17])
                    });
                    c.frame(vram, &pairs);
                }
                let start = c.finish(vram, true);
                d.regs().write32(reglist::DLLCTRL, start);
                chain = Some(c);
            }
            if i == 15 {
                // The palette by two register lists (255 entries, then
                // the last), a frame apart; the plane as step 15's.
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
                let g = d.regs().read32(reg::GSCTRL) & !(0x1F << 27);
                d.regs().write32(reg::GSCTRL, g | 1 << 31);
                let pairs: [(usize, u32); 255] =
                    core::array::from_fn(|k| (GPLUT, (k as u32) << 24 | super::palette2(k as u32)));
                let word = reglist::write(vram, LIST_AT, &pairs);
                d.regs().write32(reglist::DLLCTRL, word);
                rt::delay_us(40_000);
                let word =
                    reglist::write(vram, LIST_AT, &[(GPLUT, 255 << 24 | super::palette2(255))]);
                d.regs().write32(reglist::DLLCTRL, word);
                rt::delay_us(40_000);
                let _ = writeln!(
                    RunLog,
                    "P10D palette by a list: DLLCTRL {:08X} DLSTS {:08X}",
                    d.regs().read32(reglist::DLLCTRL),
                    d.regs().read32(reglist::DLSTS)
                );
            }
            if i == 14 {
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
                // The load run blend-0010 measured: write, read back,
                // retry (a write lands only in the vertical blank).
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
                    if k % 32 == 31 {
                        rt::check_in();
                    }
                }
                let _ = writeln!(
                    RunLog,
                    "P10D checked load: {writes} writes, {lost} never read back"
                );
            }
            record(d.regs(), name);
            let _ = write!(
                RunLog,
                "P10D read back: GSCADR {:08X} GBBASE {:08X} GDRCTRL {:08X} VBBASE {:08X} HCCTRL {:08X}",
                d.regs().read32(reg::GSCADR),
                d.regs().read32(reg::GBBASE),
                d.regs().read32(reg::GDRCTRL),
                d.regs().read32(layers::reg::VBBASE),
                d.regs().read32(layers::reg::HCCTRL)
            );
            for (name, off) in PLANE_EXTRA {
                let _ = write!(RunLog, " {name} {:08X}", d.regs().read32(off));
            }
            let _ = writeln!(RunLog);
            hold(d, "P10D", i, n, name);
            // Off again before the next step's start.
            if let Some(c) = chain {
                c.stop(d.regs(), vram);
                rt::delay_us(40_000);
                let _ = writeln!(
                    RunLog,
                    "P10D chain of {} lists stopped: DLLCTRL {:08X} DLSTS {:08X}",
                    c.frames(),
                    d.regs().read32(reglist::DLLCTRL),
                    d.regs().read32(reglist::DLSTS)
                );
            }
            let r = d.regs();
            for (base, table) in [GFXGAM, VIDGAM].into_iter().zip(gamma_found) {
                for (k, v) in table.iter().enumerate() {
                    r.write32(base + 4 * k, *v);
                }
            }
            r.write32(layers::reg::HCCTRL, 0);
            let a = r.read32(reg::GSCADR);
            r.write32(reg::GSCADR, a & !(3 << 29));
            let a = r.read32(layers::reg::VSCADR);
            r.write32(layers::reg::VSCADR, a & !(3 << 29));
            let g = r.read32(reg::GSCTRL);
            r.write32(reg::GSCTRL, g & !(1 << 31));
        }
        let r = d.regs();
        r.write32(reg::GBBASE, found[0]);
        r.write32(reg::GDRCTRL, found[1]);
        r.write32(layers::reg::VBBASE, found[2]);
        for ((_, off), v) in PLANE_EXTRA.iter().zip(extra) {
            d.regs().write32(*off, v);
        }
        d.regs().write32(0x2110, 2 << 29 | 7 << 16 | 7);
        d.hide_video();
    }

    /// The P10f steps ([`super::KEY2_STEPS`]): the keys run blend-0014
    /// left, and two lighter fades.
    /// P10h ([`super::STREAM`]).
    fn stream_on<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{Blend, Layer, Slot, VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane, sig};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        // One refresh in timer ticks (16.6 ms at 3.25 MHz).
        const FRAME: u32 = 16_600 * 13 / 4;
        const STR_EN: u32 = 1 << 31;
        label(
            vram,
            [
                "RP-BLEND STREAM (P10H)",
                "STEP 1 OF 1: UNATTENDED",
                "ABOUT 2 MINUTES, ENDS BY ITSELF",
            ],
        );
        // The video plane: the card with the label's band on it. The
        // graphics plane under it: the two halves with the same band.
        for y in 0..H {
            let mut row = [0u8; W * 2];
            for x in 0..W {
                let c = if y < LABEL_BAND {
                    let at = LABEL_AT + (y * W + x) * 2;
                    u16::from_le_bytes([vram[at], vram[at + 1]])
                } else {
                    super::card(x, y).unwrap_or(0x0333)
                } | 0xF000;
                row[2 * x..2 * x + 2].copy_from_slice(&c.to_le_bytes());
            }
            vram[CARD2_AT + y * W * 2..][..W * 2].copy_from_slice(&row);
        }
        for y in LABEL_BAND..H {
            for x in 0..W {
                let at = LABEL_AT + (y * W + x) * 2;
                vram[at..at + 2].copy_from_slice(&super::halves(x).to_le_bytes());
            }
        }
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            Layer {
                slot: Slot::Bottom,
                blend: Blend::Opaque,
            },
        );
        let (y0, tall) = if super::STREAM3 {
            super::STREAM3_PLACE
        } else {
            (0, H)
        };
        let card = VideoPlane::new(
            VideoFormat::Argb4444,
            W as u16,
            tall as u16,
            CARD2_AT + y0 * W * 2,
        );
        let over = Layer {
            slot: Slot::Middle,
            blend: Blend::Opaque,
        };
        d.show_video(&card, over);
        if super::STREAM3 {
            let place = layers::Scale {
                y: y0 as u16,
                ..layers::Scale::NONE
            };
            for (off, v) in card.registers_scaled(over, false, place) {
                d.regs().write32(off, v);
            }
            let _ = write!(
                RunLog,
                "P10H the plane on lines {y0} to {}; timing words 0x2300..:",
                y0 + tall - 1
            );
            for off in (0x2300..0x2324).step_by(4) {
                let _ = write!(RunLog, " {:08X}", d.regs().read32(off));
            }
            let _ = writeln!(RunLog);
        }
        let next = |d: &mut Display<B>| sig::next(d.regs(), rt::ticks, FRAME);
        let settled = |d: &mut Display<B>| {
            let _ = next(d);
            let _ = next(d);
            (next(d), next(d))
        };
        let at_line = |d: &mut Display<B>, line: u32| {
            let t0 = rt::ticks();
            loop {
                if d.regs().read32(reg::DVLNUM) & 0xFFF == line {
                    return true;
                }
                if rt::ticks().wrapping_sub(t0) > 2 * FRAME {
                    return false;
                }
            }
        };
        let on = settled(d);
        let v = d.regs().read32(layers::reg::VSCADR);
        d.regs().write32(layers::reg::VSCADR, v & !STR_EN);
        let off = settled(d);
        d.regs().write32(layers::reg::VSCADR, v);
        let back = settled(d);
        let _ = writeln!(
            RunLog,
            "P10H signatures (two refreshes each): on {on:08X?}, stream bit off {off:08X?}, on again {back:08X?}; VSCADR {v:08X}"
        );
        let (Some(s_on), Some(s_off)) = (on.0, off.0) else {
            let _ = writeln!(RunLog, "P10H: a signature not read: nothing judged");
            return;
        };
        if s_on == s_off || on.0 != on.1 || off.0 != off.1 || back.0 != on.0 {
            let _ = writeln!(
                RunLog,
                "P10H: the signatures do not tell on from off, or do not hold: nothing judged"
            );
            return;
        }
        let _ = writeln!(
            RunLog,
            "P10H key: per trial four letters, the refresh the on-write fell in then the next three: n = on and whole, f = off and whole, X = neither (torn), ? = not read; - = a line not reached"
        );
        for way in 0..if super::STREAM2 || super::STREAM3 {
            1
        } else {
            2
        } {
            let name = [
                "the stream bit alone",
                "the driver's hide and show (overlay clock off)",
            ][way];
            for &off_frames in super::STREAM_OFF {
                for &line in super::STREAM_LINES {
                    let mut after = [0u32; 4];
                    let mut out = [b' '; 20];
                    let (mut torn, mut first_on) = (0u32, [0u32; 5]);
                    for t in 0..4 {
                        rt::check_in();
                        // On and whole before each trial.
                        let mut ready = false;
                        for _ in 0..8 {
                            if next(d) == Some(s_on) {
                                ready = true;
                                break;
                            }
                        }
                        let o = &mut out[t * 5..t * 5 + 4];
                        if !(ready && at_line(d, line)) {
                            o.copy_from_slice(b"----");
                            continue;
                        }
                        if way == 0 {
                            let v = d.regs().read32(layers::reg::VSCADR);
                            d.regs().write32(layers::reg::VSCADR, v & !STR_EN);
                        } else {
                            d.hide_video();
                        }
                        // The same line, `off_frames` refreshes on.
                        let mut reached = true;
                        for _ in 0..off_frames {
                            let t0 = rt::ticks();
                            while d.regs().read32(reg::DVLNUM) & 0xFFF == line {
                                if rt::ticks().wrapping_sub(t0) > FRAME {
                                    break;
                                }
                            }
                            reached &= at_line(d, line);
                            rt::check_in();
                        }
                        if way == 0 {
                            let v = d.regs().read32(layers::reg::VSCADR);
                            d.regs().write32(layers::reg::VSCADR, v | STR_EN);
                        } else {
                            d.show_video(&card, over);
                        }
                        after[t] = d.regs().read32(reg::DVLNUM) & 0xFFF;
                        if !reached {
                            o.copy_from_slice(b"----");
                            continue;
                        }
                        let mut seen_on = None;
                        for (k, c) in o.iter_mut().enumerate() {
                            *c = super::stream_class(next(d), s_on, s_off);
                            torn += u32::from(*c == b'X');
                            if *c == b'n' && seen_on.is_none() {
                                seen_on = Some(k);
                            }
                        }
                        first_on[seen_on.unwrap_or(4)] += 1;
                    }
                    let _ = writeln!(
                        RunLog,
                        "P10H {name}, off {off_frames} refreshes, line {line}: {} | torn refreshes {torn}; first whole-on refresh 0/1/2/3/none: {first_on:?}; the line read after each on-write {after:?}",
                        core::str::from_utf8(&out).unwrap_or("?")
                    );
                }
            }
        }
        d.hide_video();
    }

    /// P10i ([`super::SIGS`]): one whole refresh's signature after a
    /// change (the refresh the change fell in is passed over); 0 = not
    /// read.
    ///
    /// The display reads `vram`, which the compiler can't see: a pixel
    /// opened here, looked at and closed again was never written at all
    /// (visit 1 on the X51v, 2026-12-26: every hole stayed shut, 0 of 8 read;
    /// the machine code had the closing write alone). Passing `vram`
    /// through the barrier makes every write before a look a real one.
    #[inline(never)]
    fn snap<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) -> u32 {
        core::hint::black_box(&mut *vram);
        rp_hal_pxa27x::cpu::drain_write_buffer();
        const FRAME: u32 = 16_600 * 13 / 4;
        let _ = rp_drv_mbx_display::sig::next(d.regs(), rt::ticks, FRAME);
        rp_drv_mbx_display::sig::next(d.regs(), rt::ticks, FRAME).unwrap_or(0)
    }

    /// P10i: 256 signatures, `put` writing value `v`'s picture.
    fn sweep<B: RegisterBus>(
        d: &mut Display<B>,
        vram: &mut [u8],
        put: impl Fn(&mut [u8], u32),
    ) -> [u32; 256] {
        let mut out = [0u32; 256];
        for v in 0..256u32 {
            put(vram, v);
            out[v as usize] = snap(d, vram);
            if v % 16 == 15 {
                rt::check_in();
            }
        }
        out
    }

    /// P10i: a sweep's table. Each value as the first known table's
    /// letter and entry with the same signature, else `~` and the first
    /// value of this sweep with it (itself: a colour of its own).
    fn sig_table(name: &str, s: &[u32; 256], known: &[(char, &[u32])]) {
        let mut kinds = 0;
        for v in 0..256 {
            kinds += u32::from(!s[..v].contains(&s[v]));
        }
        let _ = writeln!(RunLog, "P10I {name}: {kinds} different signatures of 256");
        for row in 0..16 {
            let _ = write!(RunLog, "P10I   {:02X}:", row * 16);
            for v in row * 16..row * 16 + 16 {
                let hit = known.iter().find_map(|&(c, t)| {
                    t.iter().position(|&k| k == s[v] && k != 0).map(|i| (c, i))
                });
                let (c, i) =
                    hit.unwrap_or(('~', s[..=v].iter().position(|&k| k == s[v]).unwrap_or(v)));
                let _ = write!(RunLog, " {c}{i:02X}");
            }
            let _ = writeln!(RunLog);
        }
    }

    /// P10i, parts 1 and 2 ([`super::SIGS`]).
    fn sig_formats<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{Blend, Layer, Slot, VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        // The plane under test: the label's band and 32 lines of the
        // value, the background below.
        const ROWS: usize = LABEL_BAND + 32;
        const P16_AT: usize = YUV2_AT;
        d.regs().write32(layers::reg::BGCOLOR, 0x0000_6020);
        label(
            vram,
            [
                "RP-BLEND SIGS (P10I)",
                "STEP 1 OF 2: FORMAT CODES",
                "UNATTENDED, ABOUT 3 MINUTES",
            ],
        );
        for y in 0..LABEL_BAND {
            for x in 0..W {
                let at = (y * W + x) * 2;
                let c = u16::from_le_bytes([vram[LABEL_AT + at], vram[LABEL_AT + at + 1]]) | 0xF000;
                vram[CARD2_AT + at..][..2].copy_from_slice(&c.to_le_bytes());
            }
        }
        vram[IDX_AT..IDX_AT + ROWS * W].fill(0);
        vram[P16_AT..P16_AT + ROWS * W * 2].fill(0);
        let strip = VideoPlane::new(VideoFormat::Argb4444, W as u16, LABEL_BAND as u16, CARD2_AT);
        let over = Layer {
            slot: Slot::Middle,
            blend: Blend::Opaque,
        };
        let under = Layer {
            slot: Slot::Bottom,
            blend: Blend::Opaque,
        };
        let fill8 = |vram: &mut [u8], v: u32| {
            vram[IDX_AT + LABEL_BAND * W..IDX_AT + ROWS * W].fill(v as u8);
        };
        let fill16 = |vram: &mut [u8], v: u16| {
            for px in vram[P16_AT + LABEL_BAND * W * 2..P16_AT + ROWS * W * 2].chunks_exact_mut(2) {
                px.copy_from_slice(&v.to_le_bytes());
            }
        };
        // The graphics plane 8 or 16 bits a pixel, then its code and the
        // palette's bit written over the driver's.
        let gfx = |d: &mut Display<B>, wide: bool, layer: Layer, code: u32, lut: u32| {
            d.set_graphics(
                &Plane {
                    format: if wide {
                        PixelFormat::Rgb565
                    } else {
                        PixelFormat::Argb4444
                    },
                    width: W as u16,
                    height: ROWS as u16,
                    offset: if wide { P16_AT } else { IDX_AT },
                    stride: if wide { W * 2 } else { W },
                },
                layer,
            );
            let r = d.regs();
            let g = r.read32(reg::GSCTRL) & !(0x1F << 27);
            r.write32(reg::GSCTRL, g | lut << 31 | code << 27);
        };
        d.show_video(&strip, over);
        gfx(d, false, under, 0, 1);
        {
            let r = d.regs();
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
                if k % 32 == 31 {
                    rt::check_in();
                }
            }
            let _ = writeln!(
                RunLog,
                "P10I checked load: {writes} writes, {lost} never read back"
            );
        }
        let _ = writeln!(
            RunLog,
            "P10I key: each value as a known colour with the same signature: p = that palette entry (code 0, palette on), g = that grey (code 0, palette off), z / r = RGB 3:3:2 value as RGB565 widened by zeros / by repeating bits, a = ARGB4444 white at that alpha; ~ = no known colour, the first value of the same sweep with it"
        );
        let pal = sweep(d, vram, fill8);
        sig_table("code 0, palette on (the palette's entries)", &pal, &[]);
        gfx(d, false, under, 0, 0);
        let grey = sweep(d, vram, fill8);
        sig_table("code 0, palette off (the greys)", &grey, &[('p', &pal)]);
        gfx(d, true, under, 7, 0);
        let zero = sweep(d, vram, |m, v| fill16(m, super::rgb332_as_565(v, false)));
        let rept = sweep(d, vram, |m, v| fill16(m, super::rgb332_as_565(v, true)));
        let known: [(char, &[u32]); 4] = [('p', &pal), ('g', &grey), ('z', &zero), ('r', &rept)];
        sig_table("code 7, RGB 3:3:2 widened by zeros", &zero, &known[..2]);
        sig_table("code 7, RGB 3:3:2 widened by repeating", &rept, &known[..3]);
        for (code, lut) in [(1u32, 0u32), (1, 1), (3, 0), (3, 1)] {
            gfx(d, false, under, code, lut);
            let s = sweep(d, vram, fill8);
            let mut name = [0u8; 40];
            let mut l = Buf(&mut name, 0);
            let _ = write!(l, "code {code}, palette {}", ["off", "on"][lut as usize]);
            let n = l.1;
            sig_table(core::str::from_utf8(&name[..n]).unwrap_or("?"), &s, &known);
        }
        for lut in [0u32, 1] {
            gfx(d, true, under, 2, lut);
            let s = sweep(d, vram, |m, v| fill16(m, v as u16));
            sig_table(
                [
                    "code 2, palette off, the low byte swept (high 0)",
                    "code 2, palette on, the low byte swept (high 0)",
                ][lut as usize],
                &s,
                &known,
            );
            let s = sweep(d, vram, |m, v| fill16(m, (v << 8 | 0x35) as u16));
            sig_table(
                [
                    "code 2, palette off, the high byte swept (low 35)",
                    "code 2, palette on, the high byte swept (low 35)",
                ][lut as usize],
                &s,
                &known,
            );
        }
        // Part 2: code 2's high byte with the plane above another. The
        // video plane below carries the label and a flat green; the
        // graphics plane above blends by each pixel's alpha, its band 0.
        label(
            vram,
            [
                "RP-BLEND SIGS (P10I)",
                "STEP 2 OF 2: CODE 2 HIGH BYTE",
                "UNATTENDED, ABOUT 1 MINUTE",
            ],
        );
        for y in 0..ROWS {
            for x in 0..W {
                let at = (y * W + x) * 2;
                let c = if y < LABEL_BAND {
                    u16::from_le_bytes([vram[LABEL_AT + at], vram[LABEL_AT + at + 1]]) | 0xF000
                } else {
                    0xF0F0
                };
                vram[CARD2_AT + at..][..2].copy_from_slice(&c.to_le_bytes());
            }
        }
        let below = VideoPlane::new(VideoFormat::Argb4444, W as u16, ROWS as u16, CARD2_AT);
        d.show_video(&below, under);
        let above = Layer {
            slot: Slot::Middle,
            blend: Blend::PixelAlpha,
        };
        gfx(d, true, above, 4, 0);
        let mut alpha = [0u32; 256];
        for a in 0..16u32 {
            fill16(vram, (a << 12 | 0xFFF) as u16);
            alpha[a as usize] = snap(d, vram);
        }
        let _ = writeln!(
            RunLog,
            "P10I ARGB4444 white over green at alphas 0 to F: {:08X?}",
            &alpha[..16]
        );
        let known: [(char, &[u32]); 1] = [('a', &alpha[..16])];
        for (lut, low) in [(1u32, 0xFFu32), (0, 0xFF), (1, 0x35)] {
            gfx(d, true, above, 2, lut);
            let s = sweep(d, vram, |m, v| fill16(m, (v << 8 | low) as u16));
            let mut name = [0u8; 80];
            let mut l = Buf(&mut name, 0);
            let _ = write!(
                l,
                "code 2 above green by pixel alpha, palette {}, low byte {low:02X}, the high byte swept",
                ["off", "on"][lut as usize]
            );
            let n = l.1;
            sig_table(core::str::from_utf8(&name[..n]).unwrap_or("?"), &s, &known);
        }
        d.hide_video();
    }

    /// P10i's third image ([`super::SIG_RGB`]).
    fn sig_rgb<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const SRC_AT: usize = 0x40_0000;
        const FULL_AT: usize = 0x41_0000;
        const AT_Y: u16 = 128;
        label(
            vram,
            [
                "RP-BLEND RGBS (P10I)",
                "STEP 1 OF 1: RGB THROUGH THE SCALER",
                "UNATTENDED, ABOUT 1 MINUTE",
            ],
        );
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let fill = |vram: &mut [u8], at: usize, bytes: usize, v: u32| {
            let c = super::sig_rgb_value(v).to_le_bytes();
            for px in vram[at..at + bytes].chunks_exact_mut(2) {
                px.copy_from_slice(&c);
            }
        };
        // The same colours unscaled: 64 x 64 at the same place.
        let full = VideoPlane::new(VideoFormat::Rgb565, 64, 64, FULL_AT);
        let place = layers::Scale {
            y: AT_Y,
            ..layers::Scale::NONE
        };
        d.show_video(&full, blendtest::VIDEO);
        for (off, v) in full.registers_scaled(blendtest::VIDEO, false, place) {
            d.regs().write32(off, v);
        }
        let plain = sweep(d, vram, |m, v| fill(m, FULL_AT, 64 * 64 * 2, v));
        let _ = writeln!(
            RunLog,
            "P10I key: colours 00-1F red 0 to 31, 20-5F green 0 to 63, 60-7F blue 0 to 31, 80-9F grey 0 to 31, A0-FF mixed. u = the unscaled colour of that number with the same signature; ~ = none, the first value of the sweep with it"
        );
        sig_table("rgb unscaled, 64 x 64", &plain, &[]);
        let src = VideoPlane::new(VideoFormat::Rgb565, 32, 32, SRC_AT);
        for (name, across, down, taps) in [
            (
                "rgb scaled 2x, across 800 down 400, 4 taps",
                0x800u32,
                0x400u32,
                4u8,
            ),
            (
                "rgb scaled 2x, across 800 down 400, 2 taps",
                0x800,
                0x400,
                2,
            ),
            (
                "rgb scaled, the driver's across 400 down 400, 4 taps",
                0x400,
                0x400,
                4,
            ),
            (
                "rgb scaled, across 800 down 400, 1 tap (run blend-0017's kind)",
                0x800,
                0x400,
                1,
            ),
        ] {
            let scale = layers::Scale {
                out_w: 64,
                out_h: 64,
                y: AT_Y,
                taps,
                ..layers::Scale::NONE
            };
            d.show_video(&src, blendtest::VIDEO);
            for (off, v) in layers::SCALER_FILTER {
                d.regs().write32(off, v);
            }
            for (off, v) in src.registers_scaled(blendtest::VIDEO, false, scale) {
                d.regs().write32(off, v);
            }
            let r = d.regs();
            let v = r.read32(layers::reg::SPOCTRL);
            r.write32(layers::reg::SPOCTRL, v & !0xFFFF | down);
            let hc = r.read32(layers::reg::SHCTRL);
            r.write32(layers::reg::SHCTRL, hc & !0x7FFF | across);
            let _ = writeln!(
                RunLog,
                "P10I {name}: VSCTRL {:08X} VSADR {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                r.read32(layers::reg::VSCTRL),
                r.read32(layers::reg::VSADR),
                r.read32(layers::reg::SSSIZE),
                r.read32(layers::reg::SPOCTRL),
                r.read32(layers::reg::SHCTRL)
            );
            let s = sweep(d, vram, |m, v| fill(m, SRC_AT, 32 * 32 * 2, v));
            sig_table(name, &s, &[('u', &plain)]);
        }
        d.hide_video();
    }

    /// P10j ([`super::SIG_RGB2`]): raw signatures, eight a line.
    #[inline(never)]
    fn sig_raw(name: impl core::fmt::Display, s: &[u32]) {
        for (k, row) in s.chunks(8).enumerate() {
            let _ = write!(RunLog, "P10J {name} {:02X}:", k * 8);
            for v in row {
                let _ = write!(RunLog, " {v:08X}");
            }
            let _ = writeln!(RunLog);
        }
    }

    /// P10r ([`super::SIG_PHASE`]).
    #[inline(never)]
    fn sig_phase<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) -> bool {
        use rp_drv_mbx_display::filter::{Filter, UP};
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::sig::Basis;
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const SRC_AT: usize = 0x50_0000;
        const FULL_AT: usize = 0x48_0000;
        const N: usize = 8;
        const PX: (usize, usize) = super::SIG_PROBE;
        label(
            vram,
            [
                "RP-BLEND PHASE (P10R)",
                "STEP 1 OF 1: WHICH SOURCE PLACE SHOWS",
                "UNATTENDED, ABOUT 30 SECONDS",
            ],
        );
        for px in vram[LABEL_AT + LABEL_BAND * W * 2..LABEL_AT + H * W * 2].chunks_exact_mut(2) {
            px.copy_from_slice(&0xF000u16.to_le_bytes());
        }
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        // Eight holes down a diagonal, each with its own basis.
        let hole = |vram: &mut [u8], k: usize, open: bool| {
            let at = LABEL_AT + ((PX.1 + k) * W + PX.0 + k) * 2;
            let c: u16 = if open { 0 } else { 0xF000 };
            vram[at..at + 2].copy_from_slice(&c.to_le_bytes());
        };
        let full32 = VideoPlane::new(VideoFormat::Argb8888, 64, 64, FULL_AT);
        d.show_video(&full32, blendtest::VIDEO);
        let place = layers::Scale {
            y: 128,
            ..layers::Scale::NONE
        };
        for (off, v) in full32.registers_scaled(blendtest::VIDEO, false, place) {
            d.regs().write32(off, v);
        }
        let mut bases = [None; N];
        for (k, basis) in bases.iter_mut().enumerate() {
            hole(vram, k, true);
            let mut sigs = [0u32; 25];
            for (i, out) in sigs.iter_mut().enumerate() {
                let c = (0xFF00_0000 | super::SIG_BASIS[i]).to_le_bytes();
                for px in vram[FULL_AT..FULL_AT + 64 * 64 * 4].chunks_exact_mut(4) {
                    px.copy_from_slice(&c);
                }
                *out = snap(d, vram);
            }
            hole(vram, k, false);
            *basis = Basis::new(&sigs);
            if basis.is_none() {
                // Nothing after this could be read: stop, and say what came.
                let _ = writeln!(
                    RunLog,
                    "P10R STOPPED: hole {k} of {N} does not read its colours; black {:08X}, one bit each {:08X?}",
                    sigs[0],
                    &sigs[1..]
                );
                d.hide_video();
                return false;
            }
            rt::check_in();
        }
        let _ = writeln!(
            RunLog,
            "P10R {} of {N} holes read their colours; each line: the source place in hundredths of a pixel at output pixels {}.. (across) or {}.. (down)",
            bases.iter().flatten().count(),
            PX.0,
            PX.1
        );
        for (n, &((sw, sh), (ow, oh))) in super::PHASE_SCALES.iter().enumerate() {
            let src = VideoPlane::new(VideoFormat::Uyvy, sw, sh, SRC_AT);
            let scale = layers::Scale {
                out_w: ow,
                out_h: oh,
                taps: 4,
                ur_c: true,
                ..layers::Scale::NONE
            };
            // The climb begins two pixels before the first hole's place.
            let from = [
                (PX.0 * usize::from(sw) / usize::from(ow)).saturating_sub(2),
                (PX.1 * usize::from(sh) / usize::from(oh)).saturating_sub(2),
            ];
            let ours = UP[usize::from(n == 2)].1;
            for card in 0..4 {
                let down = card & 1;
                for y in 0..usize::from(sh) {
                    for x in 0..usize::from(sw) {
                        let at = if down == 1 { y } else { x };
                        let l = if card < 2 {
                            super::phase_luma(at, from[down])
                        } else if at == from[down] + 4 {
                            235
                        } else {
                            16
                        };
                        let to = SRC_AT + y * src.stride + x * 2;
                        vram[to..to + 2].copy_from_slice(&[128, l]);
                    }
                    if y % 64 == 0 {
                        rt::check_in();
                    }
                }
                let settings = match card {
                    0 => super::PHASE_FIRST.len(),
                    1 => super::PHASE_SVCTRL.len(),
                    _ => 2,
                };
                for set in 0..settings {
                    let table = if card >= 2 && set == 1 {
                        ours
                    } else {
                        Filter::MBXFB
                    };
                    d.show_video(&src, blendtest::VIDEO);
                    for (off, v) in table.words() {
                        d.regs().write32(off, v);
                    }
                    for (off, v) in src.registers_scaled(blendtest::VIDEO, false, scale) {
                        d.regs().write32(off, v);
                    }
                    let r = d.regs();
                    let word = if card == 0 {
                        let v = r.read32(layers::reg::SHCTRL) & 0xFFFF;
                        r.write32(layers::reg::SHCTRL, super::PHASE_FIRST[set] << 16 | v);
                        r.read32(layers::reg::SHCTRL)
                    } else {
                        if card == 1 {
                            r.write32(layers::reg::SVCTRL, super::PHASE_SVCTRL[set]);
                        }
                        r.read32(layers::reg::SVCTRL)
                    };
                    let _ = write!(
                        RunLog,
                        "P10R {sw}x{sh} to {ow}x{oh} {} {} {word:08X}:",
                        if down == 1 { "down" } else { "across" },
                        match (card < 2, set) {
                            (true, _) => "place",
                            (false, 0) => "weights Linux",
                            (false, _) => "weights ours",
                        }
                    );
                    for (k, basis) in bases.iter().enumerate() {
                        hole(vram, k, true);
                        let sig = snap(d, vram);
                        hole(vram, k, false);
                        match basis.as_ref().and_then(|b| b.colour(sig)) {
                            Some(c) if card < 2 => {
                                let at = super::phase_place(c >> 8 & 0xFF, from[down]);
                                let _ = write!(RunLog, " {}.{:02}", at / 100, at % 100);
                            }
                            Some(c) => {
                                let _ = write!(RunLog, " {}", c >> 8 & 0xFF);
                            }
                            None => {
                                let _ = write!(RunLog, " ?{sig:08X}");
                            }
                        }
                    }
                    let _ = writeln!(RunLog);
                    rt::check_in();
                }
            }
        }
        d.hide_video();
        true
    }

    /// P10q ([`super::SIG_RGB9`]).
    fn sig_rgb9<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::filter::{FIT_2X_H, FIT_2X_V, Filter};
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane, grgb};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const CARD_AT: [usize; 4] = [0x50_0000, 0x55_0000, 0x5A_0000, 0x5F_0000];
        const FULL_AT: usize = 0x48_0000;
        const AT_Y: u16 = 128;
        const SW: usize = 240;
        const SH: usize = 320;
        label(
            vram,
            [
                "RP-BLEND RGBS9 (P10Q)",
                "STEP 1 OF 1: SCALED RGB, A GREEN RAMP",
                "UNATTENDED, ABOUT 1 MINUTE",
            ],
        );
        for px in vram[LABEL_AT + LABEL_BAND * W * 2..LABEL_AT + H * W * 2].chunks_exact_mut(2) {
            px.copy_from_slice(&0xF000u16.to_le_bytes());
        }
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let place = layers::Scale {
            y: AT_Y,
            ..layers::Scale::NONE
        };
        let full32 = VideoPlane::new(VideoFormat::Argb8888, 64, 64, FULL_AT);
        // The four cards: red the column, blue the row, green a ramp;
        // the top byte this pixel's green, the mean with the next (the
        // driver's packing), the next's, the mean with the one before.
        for y in 0..SH {
            for x in 0..SW {
                let c = super::sig_card(x, y);
                let (r5, b5) = (c >> 11, c & 31);
                let (r, b) = ((r5 << 3 | r5 >> 2) as u8, (b5 << 3 | b5 >> 2) as u8);
                let g = super::sig_ramp(x);
                let next = super::sig_ramp(x + 1);
                let before = super::sig_ramp(x + 255);
                let own = grgb(r, g, b, g);
                let rgb = own & 0x00FF_FFFF;
                let words = [
                    own,
                    grgb(r, g, b, next),
                    u32::from(next) << 24 | rgb,
                    grgb(r, g, b, before) & 0xFF00_0000 | rgb,
                ];
                for (n, w) in words.into_iter().enumerate() {
                    let at = CARD_AT[n] + (y * SW + x) * 4;
                    vram[at..at + 4].copy_from_slice(&w.to_le_bytes());
                }
            }
        }
        let _ = writeln!(
            RunLog,
            "P10Q key: per pixel x,y: b0 = the basis; t0, t1 = the four cards (top byte own, mean next, next, mean before) under mbxfb's table and the driver's 2x one; un = the under/overrun bits after each of the 8; st = the last 8 times more"
        );
        let (px0, py0) = super::SIG_PROBE;
        for k in 0..16 {
            let (x, y) = (px0 + k % 4, py0 + k / 4);
            let at = LABEL_AT + (y * W + x) * 2;
            vram[at..at + 2].copy_from_slice(&0u16.to_le_bytes());
            d.show_video(&full32, blendtest::VIDEO);
            for (off, v) in full32.registers_scaled(blendtest::VIDEO, false, place) {
                d.regs().write32(off, v);
            }
            let mut basis = [0u32; 25];
            for (i, out) in basis.iter_mut().enumerate() {
                let c = (0xFF00_0000 | super::SIG_BASIS[i]).to_le_bytes();
                for px in vram[FULL_AT..FULL_AT + 64 * 64 * 4].chunks_exact_mut(4) {
                    px.copy_from_slice(&c);
                }
                *out = snap(d, vram);
            }
            sig_raw(format_args!("{x},{y}b0"), &basis);
            let mut under = [0u32; 8];
            for t in 0..2 {
                let mut out = [0u32; 4];
                for (n, &card_at) in CARD_AT.iter().enumerate() {
                    let plane =
                        VideoPlane::new(VideoFormat::Grgb8888, SW as u16, SH as u16, card_at);
                    // The driver's registers for the plane, nothing written
                    // after them; its table for an exact 2x given whole
                    // (the driver's chooser would bring every other
                    // table's code into the image).
                    let scale = plane.scale_to(W as u16, H as u16, 0, 0);
                    let filter = if t == 0 {
                        Filter::MBXFB
                    } else {
                        Filter::from_2x(FIT_2X_H, FIT_2X_V)
                    };
                    d.show_video(&plane, blendtest::VIDEO);
                    for (off, v) in filter.words() {
                        d.regs().write32(off, v);
                    }
                    for (off, v) in plane.registers_scaled(blendtest::VIDEO, false, scale) {
                        d.regs().write32(off, v);
                    }
                    if k == 0 && n == 0 {
                        let r = d.regs();
                        let _ = writeln!(
                            RunLog,
                            "P10Q table {t}: VSCTRL {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                            r.read32(layers::reg::VSCTRL),
                            r.read32(layers::reg::SSSIZE),
                            r.read32(layers::reg::SPOCTRL),
                            r.read32(layers::reg::SHCTRL)
                        );
                    }
                    let _ = snap(d, vram);
                    let _ = rp_drv_mbx_display::ack_events(
                        d.regs(),
                        rp_drv_mbx_display::event::UNDER_OVERRUN,
                    );
                    out[n] = snap(d, vram);
                    under[t * 4 + n] = d.regs().read32(rp_drv_mbx_display::reg::DINTRS)
                        & rp_drv_mbx_display::event::UNDER_OVERRUN;
                }
                sig_raw(format_args!("{x},{y}t{t}"), &out);
            }
            // Steady: the last setting eight times more.
            let mut steady = [0u32; 8];
            for s in &mut steady {
                *s = snap(d, vram);
            }
            sig_raw(format_args!("{x},{y}st"), &steady);
            sig_raw(format_args!("{x},{y}un"), &under);
            vram[at..at + 2].copy_from_slice(&0xF000u16.to_le_bytes());
            rt::check_in();
        }
        d.hide_video();
    }

    /// P10p ([`super::SIG_RGB8`]).
    fn sig_rgb8<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::filter::Filter;
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const SRC_AT: [usize; 2] = [0x40_0000, 0x44_0000];
        const WIDE_AT: [usize; 2] = [0x50_0000, 0x58_0000];
        const FULL_AT: usize = 0x48_0000;
        const AT_Y: u16 = 128;
        const SW: usize = 240;
        const SH: usize = 320;
        label(
            vram,
            [
                "RP-BLEND RGBS8 (P10P)",
                "STEP 1 OF 1: SCALED RGB, THE FOURTH VALUE",
                "UNATTENDED, ABOUT 1 MINUTE",
            ],
        );
        for px in vram[LABEL_AT + LABEL_BAND * W * 2..LABEL_AT + H * W * 2].chunks_exact_mut(2) {
            px.copy_from_slice(&0xF000u16.to_le_bytes());
        }
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let place = layers::Scale {
            y: AT_Y,
            ..layers::Scale::NONE
        };
        let full32 = VideoPlane::new(VideoFormat::Argb8888, 64, 64, FULL_AT);
        // The two cards (green 0 and green 0x82), as RGB565 and as
        // ARGB8888 with green in the alpha byte too.
        for y in 0..SH {
            for x in 0..SW {
                let c = super::sig_card(x, y);
                let (r5, b5) = (u32::from(c >> 11), u32::from(c & 31));
                let (r8, b8) = (r5 << 3 | r5 >> 2, b5 << 3 | b5 >> 2);
                for (n, g8) in [0u32, 0x82].into_iter().enumerate() {
                    let at = SRC_AT[n] + (y * SW + x) * 2;
                    let c16 = c | if n == 1 { 0x0400 } else { 0 };
                    vram[at..at + 2].copy_from_slice(&c16.to_le_bytes());
                    let at = WIDE_AT[n] + (y * SW + x) * 4;
                    let c32 = g8 << 24 | r8 << 16 | g8 << 8 | b8;
                    vram[at..at + 4].copy_from_slice(&c32.to_le_bytes());
                }
            }
        }
        let _ = writeln!(
            RunLog,
            "P10P key: per pixel x,y: b0 = the basis; c0, c1 = the cards (green 0, green 0x82) under the 14 settings; un = the under/overrun bits after each of the 28"
        );
        let (px0, py0) = super::SIG_PROBE;
        for k in 0..16 {
            let (x, y) = (px0 + k % 4, py0 + k / 4);
            let at = LABEL_AT + (y * W + x) * 2;
            vram[at..at + 2].copy_from_slice(&0u16.to_le_bytes());
            d.show_video(&full32, blendtest::VIDEO);
            for (off, v) in full32.registers_scaled(blendtest::VIDEO, false, place) {
                d.regs().write32(off, v);
            }
            let mut basis = [0u32; 25];
            for (i, out) in basis.iter_mut().enumerate() {
                let c = (0xFF00_0000 | super::SIG_BASIS[i]).to_le_bytes();
                for px in vram[FULL_AT..FULL_AT + 64 * 64 * 4].chunks_exact_mut(4) {
                    px.copy_from_slice(&c);
                }
                *out = snap(d, vram);
            }
            sig_raw(format_args!("{x},{y}b0"), &basis);
            let mut under = [0u32; 28];
            for c in 0..2 {
                let mut out = [0u32; 14];
                for (n, &(decim, across, declared, co, wide, centre)) in
                    super::SIG_DECIMS.iter().enumerate()
                {
                    let plane = if wide {
                        VideoPlane::new(VideoFormat::Argb8888, SW as u16, SH as u16, WIDE_AT[c])
                    } else {
                        VideoPlane::new(VideoFormat::Rgb565, SW as u16, SH as u16, SRC_AT[c])
                    };
                    let filter = if centre {
                        Filter {
                            vertical: Filter::MBXFB.vertical,
                            horizontal: super::SIG_TABLES[1],
                        }
                    } else {
                        Filter::MBXFB
                    };
                    let scale = layers::Scale {
                        out_w: W as u16,
                        out_h: H as u16,
                        taps: 4,
                        ur_c: true,
                        ..layers::Scale::NONE
                    };
                    d.show_video(&plane, blendtest::VIDEO);
                    for (off, v) in filter.words() {
                        d.regs().write32(off, v);
                    }
                    for (off, v) in plane.registers_scaled(blendtest::VIDEO, false, scale) {
                        d.regs().write32(off, v);
                    }
                    let r = d.regs();
                    let v = r.read32(layers::reg::VSCTRL) | u32::from(co) << 22;
                    r.write32(
                        layers::reg::VSCTRL,
                        v & !(0x7FF << 11) | (declared - 1) << 11,
                    );
                    let v = r.read32(layers::reg::SPOCTRL) | 1 << 29;
                    r.write32(layers::reg::SPOCTRL, v & !0xFFFF | 0x400);
                    let hc = r.read32(layers::reg::SHCTRL);
                    r.write32(
                        layers::reg::SHCTRL,
                        hc & !0xFFFF | u32::from(decim) << 15 | across,
                    );
                    if k == 0 && c == 0 {
                        let _ = writeln!(
                            RunLog,
                            "P10P setting {n:02}: VSCTRL {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                            r.read32(layers::reg::VSCTRL),
                            r.read32(layers::reg::SSSIZE),
                            r.read32(layers::reg::SPOCTRL),
                            r.read32(layers::reg::SHCTRL)
                        );
                    }
                    let _ = snap(d, vram);
                    let _ = rp_drv_mbx_display::ack_events(
                        d.regs(),
                        rp_drv_mbx_display::event::UNDER_OVERRUN,
                    );
                    out[n] = snap(d, vram);
                    under[c * 14 + n] = d.regs().read32(rp_drv_mbx_display::reg::DINTRS)
                        & rp_drv_mbx_display::event::UNDER_OVERRUN;
                }
                sig_raw(format_args!("{x},{y}c{c}"), &out);
            }
            sig_raw(format_args!("{x},{y}un"), &under);
            vram[at..at + 2].copy_from_slice(&0xF000u16.to_le_bytes());
            rt::check_in();
        }
        d.hide_video();
    }

    /// P10o ([`super::SIG_RGB7`]).
    fn sig_rgb7<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::filter::{FIT_2X_H, FIT_2X_V, Filter};
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const SRC_AT: usize = 0x40_0000;
        const SRC2_AT: usize = 0x44_0000;
        const FULL_AT: usize = 0x48_0000;
        const AT_Y: u16 = 128;
        const SW: usize = 240;
        const SH: usize = 320;
        label(
            vram,
            [
                "RP-BLEND RGBS7 (P10O)",
                "STEP 1 OF 1: SCALED RGB, 8 FILTER TABLES",
                "UNATTENDED, ABOUT 1 MINUTE",
            ],
        );
        for px in vram[LABEL_AT + LABEL_BAND * W * 2..LABEL_AT + H * W * 2].chunks_exact_mut(2) {
            px.copy_from_slice(&0xF000u16.to_le_bytes());
        }
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let place = layers::Scale {
            y: AT_Y,
            ..layers::Scale::NONE
        };
        let full32 = VideoPlane::new(VideoFormat::Argb8888, 64, 64, FULL_AT);
        let cards = [
            VideoPlane::new(VideoFormat::Rgb565, SW as u16, SH as u16, SRC_AT),
            VideoPlane::new(VideoFormat::Rgb565, SW as u16, SH as u16, SRC2_AT),
        ];
        // The second card: the first with green half (32 of 63).
        for y in 0..SH {
            for x in 0..SW {
                let c = super::sig_card(x, y);
                let at = (y * SW + x) * 2;
                vram[SRC_AT + at..SRC_AT + at + 2].copy_from_slice(&c.to_le_bytes());
                vram[SRC2_AT + at..SRC2_AT + at + 2].copy_from_slice(&(c | 0x0400).to_le_bytes());
            }
        }
        let _ = writeln!(
            RunLog,
            "P10O key: per pixel x,y: b0 = the basis; c0 = the card (red = source column & 31, blue = source row & 31, green 0) under tables 0 to 7; c1 = the same with green 0x82; un = the under/overrun bits after each of the 16. Across first, co-sited, across 400 down 400, 4 taps, declared width 120"
        );
        let (px0, py0) = super::SIG_PROBE;
        for k in 0..16 {
            let (x, y) = (px0 + k % 4, py0 + k / 4);
            let at = LABEL_AT + (y * W + x) * 2;
            vram[at..at + 2].copy_from_slice(&0u16.to_le_bytes());
            d.show_video(&full32, blendtest::VIDEO);
            for (off, v) in full32.registers_scaled(blendtest::VIDEO, false, place) {
                d.regs().write32(off, v);
            }
            let mut basis = [0u32; 25];
            for (i, out) in basis.iter_mut().enumerate() {
                let c = (0xFF00_0000 | super::SIG_BASIS[i]).to_le_bytes();
                for px in vram[FULL_AT..FULL_AT + 64 * 64 * 4].chunks_exact_mut(4) {
                    px.copy_from_slice(&c);
                }
                *out = snap(d, vram);
            }
            sig_raw(format_args!("{x},{y}b0"), &basis);
            let mut under = [0u32; 16];
            for (c, card) in cards.iter().enumerate() {
                let mut out = [0u32; 8];
                for (n, table) in super::SIG_TABLES.iter().enumerate() {
                    let filter = if n == 5 {
                        Filter::from_2x(FIT_2X_H, FIT_2X_V)
                    } else if n == 0 {
                        Filter::MBXFB
                    } else {
                        Filter {
                            vertical: Filter::MBXFB.vertical,
                            horizontal: *table,
                        }
                    };
                    let scale = layers::Scale {
                        out_w: W as u16,
                        out_h: H as u16,
                        taps: 4,
                        ur_c: true,
                        ..layers::Scale::NONE
                    };
                    d.show_video(card, blendtest::VIDEO);
                    for (off, v) in filter.words() {
                        d.regs().write32(off, v);
                    }
                    for (off, v) in card.registers_scaled(blendtest::VIDEO, false, scale) {
                        d.regs().write32(off, v);
                    }
                    let r = d.regs();
                    let v = r.read32(layers::reg::VSCTRL) | 1 << 22;
                    r.write32(layers::reg::VSCTRL, v & !(0x7FF << 11) | 119 << 11);
                    let v = r.read32(layers::reg::SPOCTRL) | 1 << 29;
                    r.write32(layers::reg::SPOCTRL, v & !0xFFFF | 0x400);
                    let hc = r.read32(layers::reg::SHCTRL);
                    r.write32(layers::reg::SHCTRL, hc & !0x7FFF | 0x400);
                    let _ = snap(d, vram);
                    let _ = rp_drv_mbx_display::ack_events(
                        d.regs(),
                        rp_drv_mbx_display::event::UNDER_OVERRUN,
                    );
                    out[n] = snap(d, vram);
                    under[c * 8 + n] = d.regs().read32(rp_drv_mbx_display::reg::DINTRS)
                        & rp_drv_mbx_display::event::UNDER_OVERRUN;
                }
                sig_raw(format_args!("{x},{y}c{c}"), &out);
            }
            sig_raw(format_args!("{x},{y}un"), &under);
            vram[at..at + 2].copy_from_slice(&0xF000u16.to_le_bytes());
            rt::check_in();
        }
        d.hide_video();
    }

    /// P10n ([`super::SIG_RGB6`]).
    fn sig_rgb6<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const SRC_AT: usize = 0x40_0000;
        const FULL_AT: usize = 0x48_0000;
        const AT_Y: u16 = 128;
        const SW: usize = 240;
        const SH: usize = 320;
        label(
            vram,
            [
                "RP-BLEND RGBS6 (P10N)",
                "STEP 1 OF 1: SCALED RGB, WHERE PIXELS LAND",
                "UNATTENDED, ABOUT 1 MINUTE",
            ],
        );
        for px in vram[LABEL_AT + LABEL_BAND * W * 2..LABEL_AT + H * W * 2].chunks_exact_mut(2) {
            px.copy_from_slice(&0xF000u16.to_le_bytes());
        }
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let place = layers::Scale {
            y: AT_Y,
            ..layers::Scale::NONE
        };
        let full32 = VideoPlane::new(VideoFormat::Argb8888, 64, 64, FULL_AT);
        let src = VideoPlane::new(VideoFormat::Rgb565, SW as u16, SH as u16, SRC_AT);
        for y in 0..SH {
            for x in 0..SW {
                let at = SRC_AT + (y * SW + x) * 2;
                vram[at..at + 2].copy_from_slice(&super::sig_card(x, y).to_le_bytes());
            }
        }
        let _ = writeln!(
            RunLog,
            "P10N key: per pixel x,y: b0 = the basis; cd = the card (red = source column & 31, blue = source row & 31) under the 14 settings; un = DINTRS's under/overrun bits after each (cleared before it)"
        );
        let (px0, py0) = super::SIG_PROBE;
        for k in 0..16 {
            let (x, y) = (px0 + k % 4, py0 + k / 4);
            let at = LABEL_AT + (y * W + x) * 2;
            vram[at..at + 2].copy_from_slice(&0u16.to_le_bytes());
            d.show_video(&full32, blendtest::VIDEO);
            for (off, v) in full32.registers_scaled(blendtest::VIDEO, false, place) {
                d.regs().write32(off, v);
            }
            let mut basis = [0u32; 25];
            for (i, out) in basis.iter_mut().enumerate() {
                let c = (0xFF00_0000 | super::SIG_BASIS[i]).to_le_bytes();
                for px in vram[FULL_AT..FULL_AT + 64 * 64 * 4].chunks_exact_mut(4) {
                    px.copy_from_slice(&c);
                }
                *out = snap(d, vram);
            }
            sig_raw(format_args!("{x},{y}b0"), &basis);
            let mut out = [0u32; 14];
            let mut under = [0u32; 14];
            for (n, &(vs, across, down, taps, declared, flat_v)) in
                super::SIG_GEOS.iter().enumerate()
            {
                let scale = layers::Scale {
                    out_w: W as u16,
                    out_h: if flat_v { SH as u16 } else { H as u16 },
                    taps,
                    ur_c: true,
                    ..layers::Scale::NONE
                };
                d.show_video(&src, blendtest::VIDEO);
                for (off, v) in layers::SCALER_FILTER {
                    d.regs().write32(off, v);
                }
                for (off, v) in src.registers_scaled(blendtest::VIDEO, false, scale) {
                    d.regs().write32(off, v);
                }
                let r = d.regs();
                let mut v = r.read32(layers::reg::VSCTRL) | vs;
                if declared != 0 {
                    v = v & !(0x7FF << 11) | (declared - 1) << 11;
                }
                r.write32(layers::reg::VSCTRL, v);
                let mut v = r.read32(layers::reg::SPOCTRL) | 1 << 29;
                if !flat_v {
                    v = v & !0xFFFF | down;
                }
                r.write32(layers::reg::SPOCTRL, v);
                let hc = r.read32(layers::reg::SHCTRL);
                r.write32(layers::reg::SHCTRL, hc & !0x7FFF | across);
                if k == 0 {
                    let _ = writeln!(
                        RunLog,
                        "P10N setting {n:02}: VSCTRL {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                        r.read32(layers::reg::VSCTRL),
                        r.read32(layers::reg::SSSIZE),
                        r.read32(layers::reg::SPOCTRL),
                        r.read32(layers::reg::SHCTRL)
                    );
                }
                let _ = snap(d, vram);
                let _ = rp_drv_mbx_display::ack_events(
                    d.regs(),
                    rp_drv_mbx_display::event::UNDER_OVERRUN,
                );
                out[n] = snap(d, vram);
                under[n] = d.regs().read32(rp_drv_mbx_display::reg::DINTRS)
                    & rp_drv_mbx_display::event::UNDER_OVERRUN;
            }
            sig_raw(format_args!("{x},{y}cd"), &out);
            sig_raw(format_args!("{x},{y}un"), &under);
            vram[at..at + 2].copy_from_slice(&0xF000u16.to_le_bytes());
            rt::check_in();
        }
        d.hide_video();
    }

    /// P10m ([`super::SIG_RGB5`]).
    fn sig_rgb5<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const SRC_AT: usize = 0x40_0000;
        const FULL_AT: usize = 0x48_0000;
        const AT_Y: u16 = 128;
        const SW: usize = 240;
        const SH: usize = 320;
        const DINTRS: usize = 0x2178;
        label(
            vram,
            [
                "RP-BLEND RGBS5 (P10M)",
                "STEP 1 OF 2: SCALED RGB, 16 PIXELS",
                "UNATTENDED, ABOUT 2 MINUTES",
            ],
        );
        let mask = |vram: &mut [u8], c: u16| {
            for px in vram[LABEL_AT + LABEL_BAND * W * 2..LABEL_AT + H * W * 2].chunks_exact_mut(2)
            {
                px.copy_from_slice(&c.to_le_bytes());
            }
        };
        mask(vram, 0xF000);
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let place = layers::Scale {
            y: AT_Y,
            ..layers::Scale::NONE
        };
        let full32 = VideoPlane::new(VideoFormat::Argb8888, 64, 64, FULL_AT);
        let src = VideoPlane::new(VideoFormat::Rgb565, SW as u16, SH as u16, SRC_AT);
        let flat = |vram: &mut [u8], c: u16| {
            for px in vram[SRC_AT..SRC_AT + SW * SH * 2].chunks_exact_mut(2) {
                px.copy_from_slice(&c.to_le_bytes());
            }
        };
        let card = |vram: &mut [u8]| {
            for y in 0..SH {
                for x in 0..SW {
                    let at = SRC_AT + (y * SW + x) * 2;
                    vram[at..at + 2].copy_from_slice(&super::sig_card(x, y).to_le_bytes());
                }
            }
        };
        // The whole screen from the 240 x 320 source: `vs` set in
        // `VSCTRL`, across before down, the pitches as given.
        let set = |d: &mut Display<B>, vs: u32, across: u32, down: u32, taps: u8| -> u32 {
            let scale = layers::Scale {
                out_w: W as u16,
                out_h: H as u16,
                taps,
                ur_c: true,
                ..layers::Scale::NONE
            };
            d.show_video(&src, blendtest::VIDEO);
            for (off, v) in layers::SCALER_FILTER {
                d.regs().write32(off, v);
            }
            for (off, v) in src.registers_scaled(blendtest::VIDEO, false, scale) {
                d.regs().write32(off, v);
            }
            let r = d.regs();
            let v = r.read32(layers::reg::VSCTRL);
            r.write32(layers::reg::VSCTRL, v | vs);
            let v = r.read32(layers::reg::SPOCTRL);
            r.write32(layers::reg::SPOCTRL, v & !0xFFFF | down | 1 << 29);
            let hc = r.read32(layers::reg::SHCTRL);
            r.write32(layers::reg::SHCTRL, hc & !0x7FFF | across);
            r.write32(DINTRS, 0xFFFF_FFFF);
            r.read32(layers::reg::SPOCTRL)
        };
        let _ = writeln!(
            RunLog,
            "P10M key: per pixel x,y: b0 = the basis; f3 = 32 flat colours (P10k's) with VSCTRL bit 22 and SPOCTRL bit 29, f2 = with bit 29 alone; cd = the card (red = source column & 31, blue = source row & 31) at across/down/taps 800/400/4, 400/400/4, 1000/400/4, 800/400/1, 800/400/2, bits 22 and 29; un = DINTRS after each of the seven (bit 5 the video stream's underrun)"
        );
        let (px0, py0) = super::SIG_PROBE;
        for k in 0..16 {
            let (x, y) = (px0 + k % 4, py0 + k / 4);
            let at = LABEL_AT + (y * W + x) * 2;
            vram[at..at + 2].copy_from_slice(&0u16.to_le_bytes());
            d.show_video(&full32, blendtest::VIDEO);
            for (off, v) in full32.registers_scaled(blendtest::VIDEO, false, place) {
                d.regs().write32(off, v);
            }
            let mut basis = [0u32; 25];
            for (i, out) in basis.iter_mut().enumerate() {
                let c = (0xFF00_0000 | super::SIG_BASIS[i]).to_le_bytes();
                for px in vram[FULL_AT..FULL_AT + 64 * 64 * 4].chunks_exact_mut(4) {
                    px.copy_from_slice(&c);
                }
                *out = snap(d, vram);
            }
            sig_raw(format_args!("{x},{y}b0"), &basis);
            let mut under = [0u32; 7];
            for (n, vs) in [(0usize, 1u32 << 22), (1, 0)] {
                flat(vram, 0x1863);
                let spo = set(d, vs, 0x800, 0x400, 4);
                let _ = snap(d, vram);
                let mut out = [0u32; 32];
                for (i, o) in out.iter_mut().enumerate() {
                    flat(vram, super::SIG_PROBE_565[i]);
                    *o = snap(d, vram);
                }
                under[n] = d.regs().read32(DINTRS);
                sig_raw(format_args!("{x},{y}f{}", 3 - n), &out);
                if k == 0 {
                    let _ = writeln!(
                        RunLog,
                        "P10M flat set {n}: VSCTRL {:08X} SSSIZE {:08X} SPOCTRL {spo:08X} SHCTRL {:08X}",
                        d.regs().read32(layers::reg::VSCTRL),
                        d.regs().read32(layers::reg::SSSIZE),
                        d.regs().read32(layers::reg::SHCTRL)
                    );
                }
            }
            card(vram);
            let mut out = [0u32; 5];
            for (n, &(across, down, taps)) in super::SIG_CARD_SETS.iter().enumerate() {
                let _ = set(d, 1 << 22, across, down, taps);
                let _ = snap(d, vram);
                out[n] = snap(d, vram);
                under[2 + n] = d.regs().read32(DINTRS);
            }
            sig_raw(format_args!("{x},{y}cd"), &out);
            sig_raw(format_args!("{x},{y}un"), &under);
            vram[at..at + 2].copy_from_slice(&0xF000u16.to_le_bytes());
            rt::check_in();
        }
        // Step 2: the card whole, nothing over it but the label.
        label(
            vram,
            [
                "RP-BLEND RGBS5 (P10M)",
                "STEP 2 OF 2: THE CARD AT 2X, 6 SECONDS",
                "RED RAMPS ACROSS, BLUE DOWN",
            ],
        );
        card(vram);
        let _ = set(d, 1 << 22, 0x800, 0x400, 4);
        let _ = snap(d, vram);
        let mut held = [0u32; 16];
        for (i, o) in held.iter_mut().enumerate() {
            rt::delay_us(350_000);
            *o = snap(d, vram);
            if i % 4 == 3 {
                rt::check_in();
            }
        }
        sig_raw("whole card", &held);
        let _ = writeln!(
            RunLog,
            "P10M whole card: DINTRS {:08X} after 6 s",
            d.regs().read32(DINTRS)
        );
        d.hide_video();
    }

    /// P10l ([`super::SIG_RGB4`]).
    fn sig_rgb4<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const SRC_AT: usize = 0x40_0000;
        const FULL_AT: usize = 0x41_0000;
        const AT_Y: u16 = 128;
        label(
            vram,
            [
                "RP-BLEND RGBS4 (P10L)",
                "STEP 1 OF 1: THE SCALER'S SETTINGS",
                "UNATTENDED, ABOUT 1 MINUTE",
            ],
        );
        for px in vram[LABEL_AT + LABEL_BAND * W * 2..LABEL_AT + H * W * 2].chunks_exact_mut(2) {
            px.copy_from_slice(&0xF000u16.to_le_bytes());
        }
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let place = layers::Scale {
            y: AT_Y,
            ..layers::Scale::NONE
        };
        let full32 = VideoPlane::new(VideoFormat::Argb8888, 64, 64, FULL_AT);
        let src = VideoPlane::new(VideoFormat::Rgb565, 32, 32, SRC_AT);
        let _ = writeln!(
            RunLog,
            "P10L key: per pixel x,y: b0 = the basis; cNN = setting NN's 8 values 0000 FFFF 8000 0400 0010 45EF 7BEF 1863 (RGB565)"
        );
        let (px0, py0) = super::SIG_PROBE;
        for k in 0..4 {
            let (x, y) = (px0 + k % 2, py0 + k / 2);
            let at = LABEL_AT + (y * W + x) * 2;
            vram[at..at + 2].copy_from_slice(&0u16.to_le_bytes());
            d.show_video(&full32, blendtest::VIDEO);
            for (off, v) in full32.registers_scaled(blendtest::VIDEO, false, place) {
                d.regs().write32(off, v);
            }
            let mut basis = [0u32; 25];
            for (i, out) in basis.iter_mut().enumerate() {
                let c = (0xFF00_0000 | super::SIG_BASIS[i]).to_le_bytes();
                for px in vram[FULL_AT..FULL_AT + 64 * 64 * 4].chunks_exact_mut(4) {
                    px.copy_from_slice(&c);
                }
                *out = snap(d, vram);
            }
            sig_raw(format_args!("{x},{y}b0"), &basis);
            for (n, &(ow, oh, taps, vs, spo, spo_off, across, start, zero)) in
                super::SIG_FIXES.iter().enumerate()
            {
                let scale = layers::Scale {
                    out_w: ow,
                    out_h: oh,
                    y: AT_Y,
                    taps,
                    ..layers::Scale::NONE
                };
                d.show_video(&src, blendtest::VIDEO);
                for (off, v) in layers::SCALER_FILTER {
                    d.regs().write32(off, if zero { 0 } else { v });
                }
                for (off, v) in src.registers_scaled(blendtest::VIDEO, false, scale) {
                    d.regs().write32(off, v);
                }
                let r = d.regs();
                let v = r.read32(layers::reg::VSCTRL);
                r.write32(layers::reg::VSCTRL, v | vs);
                let mut v = r.read32(layers::reg::SPOCTRL) & !spo_off | spo;
                if oh != 32 {
                    v = v & !0xFFFF | 0x400;
                }
                r.write32(layers::reg::SPOCTRL, v);
                let mut hc = r.read32(layers::reg::SHCTRL);
                if across != 0 {
                    hc = hc & !0xFFFF | across;
                }
                if let Some(s) = start {
                    hc = hc & 0xFFFF | s << 16;
                }
                r.write32(layers::reg::SHCTRL, hc);
                if k == 0 {
                    let _ = writeln!(
                        RunLog,
                        "P10L setting {n:02}: VSCTRL {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                        r.read32(layers::reg::VSCTRL),
                        r.read32(layers::reg::SSSIZE),
                        r.read32(layers::reg::SPOCTRL),
                        r.read32(layers::reg::SHCTRL)
                    );
                }
                let mut out = [0u32; 8];
                for (i, o) in out.iter_mut().enumerate() {
                    let c = super::SIG_FIX_565[i].to_le_bytes();
                    for px in vram[SRC_AT..SRC_AT + 32 * 32 * 2].chunks_exact_mut(2) {
                        px.copy_from_slice(&c);
                    }
                    *o = snap(d, vram);
                }
                sig_raw(format_args!("{x},{y}c{n:02}"), &out);
            }
            vram[at..at + 2].copy_from_slice(&0xF000u16.to_le_bytes());
            rt::check_in();
        }
        d.hide_video();
    }

    /// P10k ([`super::SIG_RGB3`]).
    fn sig_rgb3<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const SRC_AT: usize = 0x40_0000;
        const FULL_AT: usize = 0x41_0000;
        const AT_Y: u16 = 128;
        label(
            vram,
            [
                "RP-BLEND RGBS3 (P10K)",
                "STEP 1 OF 1: THE SCALER, PIXEL BY PIXEL",
                "UNATTENDED, ABOUT 2 MINUTES",
            ],
        );
        // Opaque below the label; the hole is one pixel, set per probe.
        for px in vram[LABEL_AT + LABEL_BAND * W * 2..LABEL_AT + H * W * 2].chunks_exact_mut(2) {
            px.copy_from_slice(&0xF000u16.to_le_bytes());
        }
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let hole = |vram: &mut [u8], x: usize, y: usize, open: bool| {
            let c: u16 = if open { 0 } else { 0xF000 };
            let at = LABEL_AT + (y * W + x) * 2;
            vram[at..at + 2].copy_from_slice(&c.to_le_bytes());
        };
        let fill16 = |vram: &mut [u8], at: usize, bytes: usize, c: u16| {
            for px in vram[at..at + bytes].chunks_exact_mut(2) {
                px.copy_from_slice(&c.to_le_bytes());
            }
        };
        let fill32 = |vram: &mut [u8], at: usize, bytes: usize, v: u32| {
            let c = (0xFF00_0000 | v).to_le_bytes();
            for px in vram[at..at + bytes].chunks_exact_mut(4) {
                px.copy_from_slice(&c);
            }
        };
        let place = layers::Scale {
            y: AT_Y,
            ..layers::Scale::NONE
        };
        let full32 = VideoPlane::new(VideoFormat::Argb8888, 64, 64, FULL_AT);
        let src = VideoPlane::new(VideoFormat::Rgb565, 32, 32, SRC_AT);
        let src32 = VideoPlane::new(VideoFormat::Argb8888, 32, 32, SRC_AT);
        let _ = writeln!(
            RunLog,
            "P10K key: per pixel x,y: b = the basis (ARGB8888 unscaled: black, bits 0 to 23) through that one-pixel hole; w4 = ARGB8888 scaled 2x at 4 taps, P10j's 32 values; r4, r2 = RGB565 scaled 2x at 4 and at 2 taps, 32 values: black, bits 0 to 15, FFFF, greens 3 5 6 7 31 33 63, reds 3 31, blues 3 31, 8410, 7BEF, 45EF"
        );
        let (px0, py0) = super::SIG_PROBE;
        for k in 0..16 {
            let (x, y) = (px0 + k % 4, py0 + k / 4);
            hole(vram, x, y, true);
            d.show_video(&full32, blendtest::VIDEO);
            for (off, v) in full32.registers_scaled(blendtest::VIDEO, false, place) {
                d.regs().write32(off, v);
            }
            let mut basis = [0u32; 25];
            for (i, out) in basis.iter_mut().enumerate() {
                fill32(vram, FULL_AT, 64 * 64 * 4, super::SIG_BASIS[i]);
                *out = snap(d, vram);
            }
            sig_raw(format_args!("{x},{y}b0"), &basis);
            for (tag, wide, taps) in [(b'w', true, 4u8), (b'r', false, 4), (b'r', false, 2)] {
                let plane = if wide { &src32 } else { &src };
                let scale = layers::Scale {
                    out_w: 64,
                    out_h: 64,
                    y: AT_Y,
                    taps,
                    ..layers::Scale::NONE
                };
                d.show_video(plane, blendtest::VIDEO);
                for (off, v) in layers::SCALER_FILTER {
                    d.regs().write32(off, v);
                }
                for (off, v) in plane.registers_scaled(blendtest::VIDEO, false, scale) {
                    d.regs().write32(off, v);
                }
                let r = d.regs();
                let v = r.read32(layers::reg::SPOCTRL);
                r.write32(layers::reg::SPOCTRL, v & !0xFFFF | 0x400);
                let hc = r.read32(layers::reg::SHCTRL);
                r.write32(layers::reg::SHCTRL, hc & !0x7FFF | 0x800);
                let mut out = [0u32; 32];
                for (i, o) in out.iter_mut().enumerate() {
                    if wide {
                        fill32(vram, SRC_AT, 32 * 32 * 4, super::SIG_BASIS[i]);
                    } else {
                        fill16(vram, SRC_AT, 32 * 32 * 2, super::SIG_PROBE_565[i]);
                    }
                    *o = snap(d, vram);
                }
                sig_raw(format_args!("{x},{y}{}{taps}", tag as char), &out);
            }
            hole(vram, x, y, false);
            rt::check_in();
        }
        d.hide_video();
    }

    /// P10j ([`super::SIG_RGB2`]).
    fn sig_rgb2<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const SRC_AT: usize = 0x40_0000;
        const FULL_AT: usize = 0x41_0000;
        const AT_Y: u16 = 128;
        label(
            vram,
            [
                "RP-BLEND RGBS2 (P10J)",
                "STEP 1 OF 1: THE SCALER'S COLOURS",
                "UNATTENDED, ABOUT 1 MINUTE",
            ],
        );
        // Opaque below the label but for the hole.
        let (l, t, r, b) = super::SIG_HOLE;
        for y in LABEL_BAND..H {
            for x in 0..W {
                let c: u16 = if (l..r).contains(&x) && (t..b).contains(&y) {
                    0
                } else {
                    0xF000
                };
                let at = LABEL_AT + (y * W + x) * 2;
                vram[at..at + 2].copy_from_slice(&c.to_le_bytes());
            }
        }
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let fill16 = |vram: &mut [u8], at: usize, bytes: usize, v: u32| {
            let c = super::sig_rgb_value(v).to_le_bytes();
            for px in vram[at..at + bytes].chunks_exact_mut(2) {
                px.copy_from_slice(&c);
            }
        };
        let fill32 = |vram: &mut [u8], at: usize, bytes: usize, v: u32| {
            let c = (0xFF00_0000 | v).to_le_bytes();
            for px in vram[at..at + bytes].chunks_exact_mut(4) {
                px.copy_from_slice(&c);
            }
        };
        let place = layers::Scale {
            y: AT_Y,
            ..layers::Scale::NONE
        };
        // The basis: ARGB8888 unscaled.
        let full32 = VideoPlane::new(VideoFormat::Argb8888, 64, 64, FULL_AT);
        d.show_video(&full32, blendtest::VIDEO);
        for (off, v) in full32.registers_scaled(blendtest::VIDEO, false, place) {
            d.regs().write32(off, v);
        }
        let mut basis = [0u32; 32];
        for (i, out) in basis.iter_mut().enumerate() {
            fill32(vram, FULL_AT, 64 * 64 * 4, super::SIG_BASIS[i]);
            *out = snap(d, vram);
        }
        let _ = writeln!(
            RunLog,
            "P10J key: basis = ARGB8888 unscaled: black, bits 0 to 23 (blue 0-7, green 8-15, red 16-23), then FFFFFF 123456 ABCDEF 808080 010101 F8FCF8 000003. The 256 colours as run blend-0022's. All behind an opaque plane with a 48 x 48 hole"
        );
        sig_raw("basis", &basis);
        rt::check_in();
        // RGB565 unscaled: must solve to its own colours widened.
        let full = VideoPlane::new(VideoFormat::Rgb565, 64, 64, FULL_AT);
        d.show_video(&full, blendtest::VIDEO);
        for (off, v) in full.registers_scaled(blendtest::VIDEO, false, place) {
            d.regs().write32(off, v);
        }
        let plain = sweep(d, vram, |m, v| fill16(m, FULL_AT, 64 * 64 * 2, v));
        sig_raw("rgb565 unscaled", &plain);
        let src = VideoPlane::new(VideoFormat::Rgb565, 32, 32, SRC_AT);
        let src32 = VideoPlane::new(VideoFormat::Argb8888, 32, 32, SRC_AT);
        for (name, wide, across, down, taps) in [
            ("rgb565 scaled a800 d400 t4", false, 0x800u32, 0x400u32, 4u8),
            ("rgb565 scaled a800 d400 t2", false, 0x800, 0x400, 2),
            ("rgb565 scaled a400 d400 t4", false, 0x400, 0x400, 4),
            ("rgb565 scaled a800 d400 t1", false, 0x800, 0x400, 1),
            ("argb8888 scaled a800 d400 t4", true, 0x800, 0x400, 4),
            ("argb8888 scaled a800 d400 t1", true, 0x800, 0x400, 1),
        ] {
            let plane = if wide { &src32 } else { &src };
            let scale = layers::Scale {
                out_w: 64,
                out_h: 64,
                y: AT_Y,
                taps,
                ..layers::Scale::NONE
            };
            d.show_video(plane, blendtest::VIDEO);
            for (off, v) in layers::SCALER_FILTER {
                d.regs().write32(off, v);
            }
            for (off, v) in plane.registers_scaled(blendtest::VIDEO, false, scale) {
                d.regs().write32(off, v);
            }
            let r = d.regs();
            let v = r.read32(layers::reg::SPOCTRL);
            r.write32(layers::reg::SPOCTRL, v & !0xFFFF | down);
            let hc = r.read32(layers::reg::SHCTRL);
            r.write32(layers::reg::SHCTRL, hc & !0x7FFF | across);
            let _ = writeln!(
                RunLog,
                "P10J {name}: VSCTRL {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                r.read32(layers::reg::VSCTRL),
                r.read32(layers::reg::SSSIZE),
                r.read32(layers::reg::SPOCTRL),
                r.read32(layers::reg::SHCTRL)
            );
            if wide {
                let mut out = [0u32; 32];
                for (i, o) in out.iter_mut().enumerate() {
                    fill32(vram, SRC_AT, 32 * 32 * 4, super::SIG_BASIS[i]);
                    *o = snap(d, vram);
                }
                sig_raw(name, &out);
            } else {
                let s = sweep(d, vram, |m, v| fill16(m, SRC_AT, 32 * 32 * 2, v));
                sig_raw(name, &s);
            }
            rt::check_in();
        }
        d.hide_video();
    }

    /// P10i, part 3 ([`super::SIGS`]): the scaler's rows and columns.
    fn sig_scaler<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        // The source's memory: rows of 2048 bytes (1024 pixels), so a
        // row read past its width meets its own row, not the next.
        const AT: usize = 0x40_0000;
        const STRIDE: usize = 2048;
        const ROWS: usize = 2048;
        const COLS: usize = 1024;
        label(
            vram,
            [
                "RP-BLEND ROWS (P10I)",
                "STEP 1 OF 1: SCALER ROWS",
                "UNATTENDED, ABOUT 3 MINUTES",
            ],
        );
        d.set_graphics(
            &Plane {
                format: PixelFormat::Argb4444,
                width: W as u16,
                height: H as u16,
                offset: LABEL_AT,
                stride: W * 2,
            },
            blendtest::GRAPHICS,
        );
        let _ = writeln!(
            RunLog,
            "P10I scaler key: asked out at 480 x 640. rows = source rows that reach the screen (a change from that row down shows nowhere), cols = source pixels of a row that do; scale = 640 / rows, 480 / cols. steady = different signatures in 8 refreshes of a picture with an edge in it (1 = holds still)"
        );
        for (yuv, w, h, taps, whole) in super::SIG_SCALES {
            let yuv = yuv == 1;
            // Two pixels of the plain colour and of the other.
            let px = |other: bool| -> [u8; 4] {
                match (yuv, other) {
                    (true, false) => [128, 16, 128, 16],
                    (true, true) => [128, 235, 128, 235],
                    (false, false) => [0; 4],
                    (false, true) => [0xFF; 4],
                }
            };
            for quad in vram[AT..AT + ROWS * STRIDE].chunks_exact_mut(4) {
                quad.copy_from_slice(&px(false));
            }
            rt::check_in();
            let src = VideoPlane {
                stride: STRIDE,
                ..VideoPlane::new(
                    if yuv {
                        VideoFormat::Uyvy
                    } else {
                        VideoFormat::Rgb565
                    },
                    w,
                    h,
                    AT,
                )
            };
            let scale = layers::Scale {
                out_w: W as u16,
                out_h: H as u16,
                taps,
                ..layers::Scale::NONE
            };
            d.show_video(&src, blendtest::VIDEO);
            for (off, v) in layers::SCALER_FILTER {
                d.regs().write32(off, v);
            }
            for (off, v) in src.registers_scaled(blendtest::VIDEO, false, scale) {
                d.regs().write32(off, v);
            }
            let _ = writeln!(
                RunLog,
                "P10I scaler {} {w} x {h}, {taps} taps: VSCTRL {:08X} VSADR {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                ["RGB565", "UYVY"][usize::from(yuv)],
                d.regs().read32(layers::reg::VSCTRL),
                d.regs().read32(layers::reg::VSADR),
                d.regs().read32(layers::reg::SSSIZE),
                d.regs().read32(layers::reg::SPOCTRL),
                d.regs().read32(layers::reg::SHCTRL)
            );
            let (acrosses, downs) = super::SIG_PITCHES[usize::from(!whole)];
            for &down in downs {
                for &across in acrosses {
                    rt::check_in();
                    let r = d.regs();
                    let v = r.read32(layers::reg::SPOCTRL);
                    r.write32(layers::reg::SPOCTRL, v & !0xFFFF | down);
                    let hc = r.read32(layers::reg::SHCTRL);
                    r.write32(layers::reg::SHCTRL, hc & !0x7FFF | across);
                    let flat = [snap(d, vram), snap(d, vram), snap(d, vram)];
                    // Rows: from `edge` down, each row's first 16 pixels
                    // are the other colour.
                    let mut edge = ROWS;
                    let mut rows_to = |vram: &mut [u8], to: usize| {
                        let (a, b, other) = if to < edge {
                            (to, edge, true)
                        } else {
                            (edge, to, false)
                        };
                        for y in a..b {
                            for quad in vram[AT + y * STRIDE..][..32].chunks_exact_mut(4) {
                                quad.copy_from_slice(&px(other));
                            }
                        }
                        edge = to;
                    };
                    let (mut lo, mut hi) = (0usize, ROWS);
                    rows_to(vram, 0);
                    let top_shows = !flat.contains(&snap(d, vram));
                    while top_shows && hi - lo > 1 {
                        let mid = (lo + hi) / 2;
                        rows_to(vram, mid);
                        if flat.contains(&snap(d, vram)) {
                            hi = mid;
                        } else {
                            lo = mid;
                        }
                    }
                    let rows = if top_shows { hi } else { 0 };
                    // A picture with an edge in it, eight refreshes.
                    rows_to(vram, rows / 2);
                    let mut seen = [0u32; 8];
                    let mut steady = 0;
                    for k in 0..8 {
                        seen[k] = snap(d, vram);
                        steady += u32::from(!seen[..k].contains(&seen[k]));
                    }
                    rows_to(vram, ROWS);
                    // Columns: on eight rows three quarters down what
                    // shows, every pixel from `edge` across is the other
                    // colour (in pairs: UYVY's unit).
                    let y0 = (rows * 3 / 4).min(ROWS - 8);
                    let mut edge = COLS;
                    let mut cols_to = |vram: &mut [u8], to: usize| {
                        let (a, b, other) = if to < edge {
                            (to, edge, true)
                        } else {
                            (edge, to, false)
                        };
                        for y in y0..y0 + 8 {
                            for quad in vram[AT + y * STRIDE + a * 2..AT + y * STRIDE + b * 2]
                                .chunks_exact_mut(4)
                            {
                                quad.copy_from_slice(&px(other));
                            }
                        }
                        edge = to;
                    };
                    let (mut lo, mut hi) = (0usize, COLS / 2);
                    cols_to(vram, 0);
                    let left_shows = !flat.contains(&snap(d, vram));
                    while left_shows && hi - lo > 1 {
                        let mid = (lo + hi) / 2;
                        cols_to(vram, mid * 2);
                        if flat.contains(&snap(d, vram)) {
                            hi = mid;
                        } else {
                            lo = mid;
                        }
                    }
                    let cols = if left_shows { hi * 2 } else { 0 };
                    cols_to(vram, COLS);
                    let _ = writeln!(
                        RunLog,
                        "P10I scaler across {across:04X} down {down:04X}: rows {rows} cols {cols} steady {steady} (flat {:08X} {:08X} {:08X})",
                        flat[0], flat[1], flat[2]
                    );
                }
            }
        }
        d.hide_video();
    }

    /// P10g ([`super::KEYS3`]).
    fn key3_steps<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{Blend, Layer, Slot, VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        d.regs().write32(layers::reg::BGCOLOR, 0x0000_6020);
        let extra: [u32; 5] = core::array::from_fn(|k| d.regs().read32(PLANE_EXTRA[k].1));
        let found = [
            d.regs().read32(reg::GBBASE),
            d.regs().read32(reg::GDRCTRL),
            d.regs().read32(layers::reg::VBBASE),
        ];
        // The label rides the video plane (ARGB4444, opaque, above), so
        // it reads the same whatever the graphics plane's code makes of
        // its own memory.
        let strip = VideoPlane::new(VideoFormat::Argb4444, W as u16, LABEL_BAND as u16, CARD2_AT);
        let over = Layer {
            slot: Slot::Middle,
            blend: Blend::Opaque,
        };
        let band = |vram: &mut [u8]| {
            for y in 0..LABEL_BAND {
                for x in 0..W {
                    let at = (y * W + x) * 2;
                    let c =
                        u16::from_le_bytes([vram[LABEL_AT + at], vram[LABEL_AT + at + 1]]) | 0xF000;
                    vram[CARD2_AT + at..][..2].copy_from_slice(&c.to_le_bytes());
                }
            }
        };
        let n = super::KEY3_STEPS.len();
        for (i, (name, expect)) in super::KEY3_STEPS.iter().enumerate() {
            let mut head = [0u8; 32];
            let mut l = Buf(&mut head, 0);
            let _ = write!(l, "STEP {} OF {n} (P10G)", i + 1);
            let len = l.1;
            let head = core::str::from_utf8(&head[..len]).unwrap_or("STEP");
            match i {
                // The 8-bit picture, the plane's code and the palette's
                // bit set after the driver's own registers.
                0..=5 => {
                    label(vram, [head, name, expect]);
                    band(vram);
                    for y in LABEL_BAND..H {
                        let row: [u8; W] = core::array::from_fn(|x| super::bits8(x, y));
                        vram[IDX_AT + y * W..][..W].copy_from_slice(&row);
                    }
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
                    d.show_video(&strip, over);
                    let (code, lut) = [(0u32, 1u32), (0, 0), (1, 0), (1, 1), (3, 0), (3, 1)][i];
                    let r = d.regs();
                    let g = r.read32(reg::GSCTRL) & !(0x1F << 27);
                    r.write32(reg::GSCTRL, g | lut << 31 | code << 27);
                    if i == 0 {
                        // The checked load (run blend-0010's).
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
                            if k % 32 == 31 {
                                rt::check_in();
                            }
                        }
                        let _ = writeln!(
                            RunLog,
                            "P10G checked load: {writes} writes, {lost} never read back"
                        );
                    }
                }
                6..=8 => {
                    label(vram, [head, name, expect]);
                    band(vram);
                    for y in LABEL_BAND..H {
                        for x in 0..W {
                            let at = LABEL_AT + (y * W + x) * 2;
                            vram[at..at + 2].copy_from_slice(&super::bits16(x, y).to_le_bytes());
                        }
                    }
                    d.set_graphics(
                        &Plane {
                            format: PixelFormat::Rgb565,
                            width: W as u16,
                            height: H as u16,
                            offset: LABEL_AT,
                            stride: W * 2,
                        },
                        Layer {
                            slot: Slot::Bottom,
                            blend: Blend::Opaque,
                        },
                    );
                    d.show_video(&strip, over);
                    let (code, lut) = [(7u32, 0u32), (2, 0), (2, 1)][i - 6];
                    let r = d.regs();
                    let g = r.read32(reg::GSCTRL) & !(0x1F << 27);
                    r.write32(reg::GSCTRL, g | lut << 31 | code << 27);
                }
                // The scaler: the bands 240 x 320 asked out at 480 x 640
                // (neither direction bypassed), then the two pitches
                // written over the driver's.
                12..=17 => {
                    label(vram, [head, name, expect]);
                    let yuv = i == 17;
                    for y in 0..H {
                        for x in 0..W / 2 {
                            let v = super::bands(x, y);
                            let at = CARD2_AT + (y * (W / 2) + x) * 2;
                            let px: [u8; 2] = if yuv {
                                [128, [16, 235, 128][usize::from(v)]]
                            } else {
                                [0u16, 0xFFFF, 0x8410][usize::from(v)].to_le_bytes()
                            };
                            vram[at..at + 2].copy_from_slice(&px);
                        }
                    }
                    let format = if yuv {
                        VideoFormat::Uyvy
                    } else {
                        VideoFormat::Rgb565
                    };
                    let src = VideoPlane::new(format, (W / 2) as u16, (H / 2) as u16, CARD2_AT);
                    let scale = layers::Scale {
                        out_w: W as u16,
                        out_h: H as u16,
                        ..layers::Scale::NONE
                    };
                    // The plane shown 1:1 first (its clock on), then
                    // mbxfb's filter and the scaled registers written
                    // here: the driver's scaled show would bring its
                    // filter designer into this image.
                    d.show_video(&src, blendtest::VIDEO);
                    for (off, v) in layers::SCALER_FILTER {
                        d.regs().write32(off, v);
                    }
                    for (off, v) in src.registers_scaled(blendtest::VIDEO, false, scale) {
                        d.regs().write32(off, v);
                    }
                    d.set_graphics(
                        &Plane {
                            format: PixelFormat::Argb4444,
                            width: W as u16,
                            height: H as u16,
                            offset: LABEL_AT,
                            stride: W * 2,
                        },
                        blendtest::GRAPHICS,
                    );
                    let (across, down) = [
                        (0x800u32, 0x800u32),
                        (0x400, 0x800),
                        (0x1000, 0x800),
                        (0x600, 0x800),
                        (0x1000, 0x400),
                        (0x400, 0x800),
                    ][i - 12];
                    let r = d.regs();
                    let v = r.read32(layers::reg::SPOCTRL);
                    r.write32(layers::reg::SPOCTRL, v & !0xFFFF | down);
                    let h = r.read32(layers::reg::SHCTRL);
                    r.write32(layers::reg::SHCTRL, h & !0x7FFF | across);
                    let _ = writeln!(
                        RunLog,
                        "P10G scaler: VSCTRL {:08X} VSADR {:08X} SSSIZE {:08X} SPOCTRL {:08X} SHCTRL {:08X}",
                        r.read32(layers::reg::VSCTRL),
                        r.read32(layers::reg::VSADR),
                        r.read32(layers::reg::SSSIZE),
                        r.read32(layers::reg::SPOCTRL),
                        r.read32(layers::reg::SHCTRL)
                    );
                }
                // The destination key: blend-0015's step 3 arrangement.
                _ => {
                    label(vram, [head, name, expect]);
                    for y in 0..H {
                        let mut row = [0u8; W * 2];
                        for x in 0..W {
                            let c = if y < LABEL_BAND {
                                let at = LABEL_AT + (y * W + x) * 2;
                                u16::from_le_bytes([vram[at], vram[at + 1]])
                            } else {
                                super::card(x, y).unwrap_or(0x0333)
                            } | 0xF000;
                            row[2 * x..2 * x + 2].copy_from_slice(&c.to_le_bytes());
                        }
                        vram[CARD2_AT + y * W * 2..][..W * 2].copy_from_slice(&row);
                    }
                    // The label stays in the graphics plane's band too,
                    // so a step that hides the whole video plane still
                    // says which step it is.
                    for y in LABEL_BAND..H {
                        for x in 0..W {
                            let at = LABEL_AT + (y * W + x) * 2;
                            vram[at..at + 2].copy_from_slice(&super::halves(x).to_le_bytes());
                        }
                    }
                    d.set_graphics(
                        &Plane {
                            format: PixelFormat::Argb4444,
                            width: W as u16,
                            height: H as u16,
                            offset: LABEL_AT,
                            stride: W * 2,
                        },
                        Layer {
                            slot: Slot::Bottom,
                            blend: Blend::Opaque,
                        },
                    );
                    let card = VideoPlane::new(VideoFormat::Argb4444, W as u16, H as u16, CARD2_AT);
                    d.show_video(
                        &card,
                        Layer {
                            slot: Slot::Middle,
                            blend: Blend::Opaque,
                        },
                    );
                    let (key, mask) = [
                        (0x00F0_F000u32, 0x00F0_F0F0u32),
                        (0x0000_0000, 0x0000_F000),
                        (0x00F0_00F0, 0x0000_0000),
                    ][i - 9];
                    let r = d.regs();
                    r.write32(0x2110, 2 << 29 | 7 << 16 | 7);
                    let b = r.read32(layers::reg::VBBASE);
                    r.write32(layers::reg::VBBASE, b & 0xFF00_0000 | key);
                    r.write32(0x2044, mask);
                    let a = r.read32(layers::reg::VSCADR);
                    r.write32(layers::reg::VSCADR, a | 1 << 30);
                }
            }
            record(d.regs(), name);
            let _ = writeln!(
                RunLog,
                "P10G read back: GSCTRL {:08X} GSCADR {:08X} VSCADR {:08X} VBBASE {:08X} VCMSK {:08X}",
                d.regs().read32(reg::GSCTRL),
                d.regs().read32(reg::GSCADR),
                d.regs().read32(layers::reg::VSCADR),
                d.regs().read32(layers::reg::VBBASE),
                d.regs().read32(0x2044)
            );
            hold(d, "P10G", i, n, name);
            let r = d.regs();
            let a = r.read32(layers::reg::VSCADR);
            r.write32(layers::reg::VSCADR, a & !(3 << 29));
            r.write32(reg::GBBASE, found[0]);
            r.write32(reg::GDRCTRL, found[1]);
            r.write32(layers::reg::VBBASE, found[2]);
            r.write32(0x2044, extra[4]);
        }
        for ((_, off), v) in PLANE_EXTRA.iter().zip(extra) {
            d.regs().write32(*off, v);
        }
        d.hide_video();
    }

    fn key2_steps<B: RegisterBus>(d: &mut Display<B>, vram: &mut [u8]) {
        use rp_drv_mbx_display::layers::{Blend, Layer, Slot, VideoFormat, VideoPlane};
        use rp_drv_mbx_display::{PixelFormat, Plane, reglist};
        const W: usize = blendtest::W;
        const H: usize = blendtest::H;
        const GFXGAM: usize = 0x2250;
        const VIDGAM: usize = 0x2200;
        const LIST_AT: usize = 0xEA_0000;
        const KEY: u32 = 0x00F0_00F0;
        const MASK: u32 = 0x00F0_F0F0;
        let (_, wall) = Stage::A.planes();
        d.regs().write32(layers::reg::BGCOLOR, 0x0000_6020);
        let extra: [u32; 5] = core::array::from_fn(|k| d.regs().read32(PLANE_EXTRA[k].1));
        let found = [
            d.regs().read32(reg::GBBASE),
            d.regs().read32(reg::GDRCTRL),
            d.regs().read32(layers::reg::VBBASE),
        ];
        let gamma_found: [[u32; 17]; 2] =
            [GFXGAM, VIDGAM].map(|base| core::array::from_fn(|k| d.regs().read32(base + 4 * k)));
        let label_plane = Plane {
            format: PixelFormat::Argb4444,
            width: W as u16,
            height: H as u16,
            offset: LABEL_AT,
            stride: W * 2,
        };
        let n = super::KEY2_STEPS.len();
        for (i, (name, expect)) in super::KEY2_STEPS.iter().enumerate() {
            let mut head = [0u8; 32];
            let mut l = Buf(&mut head, 0);
            let _ = write!(l, "STEP {} OF {n} (P10F)", i + 1);
            let len = l.1;
            let head = core::str::from_utf8(&head[..len]).unwrap_or("STEP");
            label(vram, [head, name, expect]);
            let over = i < 3;
            if over {
                // The video plane on top, opaque: the label band and the
                // card in one picture; the graphics plane below it the
                // two halves.
                for y in 0..H {
                    let mut row = [0u8; W * 2];
                    for x in 0..W {
                        let c = if y < LABEL_BAND {
                            let at = LABEL_AT + (y * W + x) * 2;
                            u16::from_le_bytes([vram[at], vram[at + 1]])
                        } else {
                            super::card(x, y).unwrap_or(0x0333)
                        } | 0xF000;
                        row[2 * x..2 * x + 2].copy_from_slice(&c.to_le_bytes());
                    }
                    vram[CARD2_AT + y * W * 2..][..W * 2].copy_from_slice(&row);
                }
                for y in 0..H {
                    for x in 0..W {
                        let at = LABEL_AT + (y * W + x) * 2;
                        vram[at..at + 2].copy_from_slice(&super::halves(x).to_le_bytes());
                    }
                }
                d.set_graphics(
                    &label_plane,
                    Layer {
                        slot: Slot::Bottom,
                        blend: Blend::Opaque,
                    },
                );
                let card = VideoPlane::new(VideoFormat::Argb4444, W as u16, H as u16, CARD2_AT);
                d.show_video(
                    &card,
                    Layer {
                        slot: Slot::Middle,
                        blend: Blend::Opaque,
                    },
                );
            } else {
                for y in LABEL_BAND..H {
                    for x in 0..W {
                        if let Some(c) = super::card(x, y) {
                            let at = LABEL_AT + (y * W + x) * 2;
                            vram[at..at + 2].copy_from_slice(&c.to_le_bytes());
                        }
                    }
                }
                d.show_video(&wall, blendtest::VIDEO);
                let blend = match i {
                    3 => Blend::Global(255),
                    4 => Blend::Opaque,
                    _ => Blend::PixelAlpha,
                };
                d.set_graphics(
                    &label_plane,
                    Layer {
                        slot: Slot::Middle,
                        blend,
                    },
                );
            }
            let r = d.regs();
            r.write32(0x2110, 2 << 29 | 7 << 16 | 7);
            match i {
                1 | 2 => {
                    let b = r.read32(layers::reg::VBBASE);
                    r.write32(layers::reg::VBBASE, b & 0xFF00_0000 | KEY);
                    r.write32(0x2044, MASK);
                    let a = r.read32(layers::reg::VSCADR);
                    r.write32(
                        layers::reg::VSCADR,
                        a | if i == 1 { 3 << 29 } else { 1 << 30 },
                    );
                }
                3..=5 => {
                    let b = r.read32(reg::GBBASE);
                    r.write32(reg::GBBASE, b & 0xFF00_0000 | KEY);
                    let m = r.read32(reg::GDRCTRL);
                    r.write32(reg::GDRCTRL, m & 0xFF00_0000 | MASK);
                    let a = r.read32(reg::GSCADR);
                    r.write32(reg::GSCADR, a | if i == 5 { 1 << 30 } else { 3 << 29 });
                }
                _ => {}
            }
            let mut chain = None;
            if i >= 6 {
                let per = if i == 6 { 17 } else { 9 };
                for ctrl in [reg::GSCTRL, layers::reg::VSCTRL] {
                    let c = r.read32(ctrl);
                    r.write32(ctrl, c | 1 << 26);
                }
                // Out and in over the same 128 frames as blend-0014's
                // fade; a table is written every second or fourth frame.
                let mut c = reglist::Chain::new(LIST_AT, per);
                for f in 0..128u32 {
                    let level = if f < 64 { 64 - f } else { f - 63 };
                    c.frame(vram, &super::fade_pairs(f, level, per)[..per]);
                }
                let start = c.finish(vram, true);
                d.regs().write32(reglist::DLLCTRL, start);
                chain = Some(c);
            }
            record(d.regs(), name);
            let _ = writeln!(
                RunLog,
                "P10F read back: GSCADR {:08X} GBBASE {:08X} GDRCTRL {:08X} VSCADR {:08X} VBBASE {:08X} VCMSK {:08X}",
                d.regs().read32(reg::GSCADR),
                d.regs().read32(reg::GBBASE),
                d.regs().read32(reg::GDRCTRL),
                d.regs().read32(layers::reg::VSCADR),
                d.regs().read32(layers::reg::VBBASE),
                d.regs().read32(0x2044)
            );
            hold(d, "P10F", i, n, name);
            if let Some(c) = chain {
                c.stop(d.regs(), vram);
                rt::delay_us(40_000);
                let _ = writeln!(
                    RunLog,
                    "P10F chain of {} lists stopped: DLLCTRL {:08X} DLSTS {:08X}",
                    c.frames(),
                    d.regs().read32(reglist::DLLCTRL),
                    d.regs().read32(reglist::DLSTS)
                );
            }
            let r = d.regs();
            for (base, table) in [GFXGAM, VIDGAM].into_iter().zip(gamma_found) {
                for (k, v) in table.iter().enumerate() {
                    r.write32(base + 4 * k, *v);
                }
            }
            let a = r.read32(reg::GSCADR);
            r.write32(reg::GSCADR, a & !(3 << 29));
            let a = r.read32(layers::reg::VSCADR);
            r.write32(layers::reg::VSCADR, a & !(3 << 29));
            r.write32(reg::GBBASE, found[0]);
            r.write32(reg::GDRCTRL, found[1]);
            r.write32(layers::reg::VBBASE, found[2]);
            r.write32(0x2044, extra[4]);
        }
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
        if super::RLD {
            rld_steps(&mut d, vram);
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        if super::SIGS {
            if super::SIG_PHASE {
                // Nothing measured is a failure, never a quiet end.
                let read = sig_phase(&mut d, vram);
                let _ = writeln!(
                    RunLog,
                    "{}PHASE: {}",
                    super::MARKER,
                    if read {
                        "DONE - every hole read its colours"
                    } else {
                        "FAIL - nothing measured"
                    }
                );
            } else if super::SIG_RGB9 {
                sig_rgb9(&mut d, vram);
            } else if super::SIG_RGB8 {
                sig_rgb8(&mut d, vram);
            } else if super::SIG_RGB7 {
                sig_rgb7(&mut d, vram);
            } else if super::SIG_RGB6 {
                sig_rgb6(&mut d, vram);
            } else if super::SIG_RGB5 {
                sig_rgb5(&mut d, vram);
            } else if super::SIG_RGB4 {
                sig_rgb4(&mut d, vram);
            } else if super::SIG_RGB3 {
                sig_rgb3(&mut d, vram);
            } else if super::SIG_RGB2 {
                sig_rgb2(&mut d, vram);
            } else if super::SIG_RGB {
                sig_rgb(&mut d, vram);
            } else if super::SIG_ROWS {
                sig_scaler(&mut d, vram);
            } else {
                sig_formats(&mut d, vram);
            }
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        if super::STREAM {
            stream_on(&mut d, vram);
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        if super::KEYS3 {
            key3_steps(&mut d, vram);
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        if super::KEYS2 {
            key2_steps(&mut d, vram);
            before.restore(d.regs());
            record(d.regs(), "restored");
            rp_image::finish()
        }
        if super::KEYS {
            key_steps(&mut d, vram);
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
    /// P10g's pictures name every bit once: each bar holds one set bit,
    /// bit 0 at the left, and the steps' table has a line per step.
    #[test]
    fn p10g_bars_are_one_bit_each() {
        use super::{KEY3_STEPS, bits8, bits16, halves};
        for b in 0..8 {
            assert_eq!(bits8(b * 60, 200), 1 << b);
            assert_eq!(bits8(b * 60 + 59, 359), 1 << b);
        }
        for b in 0..16 {
            assert_eq!(bits16(b * 30, 100), 1 << b);
            assert_eq!(bits16(b * 30 + 29, 439), 1 << b);
        }
        assert_eq!((bits8(0, 400), bits8(479, 400)), (0, 255));
        assert_eq!((bits8(0, 600), bits8(479, 600)), (0, 255));
        assert_eq!((bits16(5, 500), bits16(5, 600)), (0xFFFF, 0));
        // The key steps' answers: yellow (green F) left, magenta (green
        // 0) right.
        assert_eq!((halves(0) >> 4 & 0xF, halves(479) >> 4 & 0xF), (0xF, 0));
        // 3:3:2 widened: white is white both ways' top bits, black black.
        assert_eq!(super::rgb332_as_565(0xFF, true), 0xFFFF);
        assert_eq!(super::rgb332_as_565(0xFF, false), 0xE718);
        assert_eq!(super::rgb332_as_565(0xE0, true), 0xF800);
        assert_eq!(super::rgb332_as_565(0x03, true), 0x001F);
        assert_eq!(super::rgb332_as_565(0x1C, false), 0x0700);
        // P10q: the ramp steps 16 a column and is 0xC0 and 0xD0 under
        // the probe (source columns 12 and 13), wrapping at 16.
        assert_eq!(
            (
                super::sig_ramp(12),
                super::sig_ramp(13),
                super::sig_ramp(14)
            ),
            (0xC0, 0xD0, 0xE0)
        );
        assert_eq!((super::sig_ramp(15), super::sig_ramp(16)), (0xF0, 0));
        assert_eq!(super::SIG_PROBE.0 / 2, 12);
        // P10p: its settings' pitches and widths fit their fields.
        for (_, across, declared, _, _, _) in super::SIG_DECIMS {
            assert!((0x100..=0x7FFF).contains(&across) && (2..=240).contains(&declared));
        }
        // P10o: table 0 ends as mbxfb's does (the image takes the
        // driver's own for table 0); the box and the tents weigh one at
        // every phase (the centre twice a side's sum apart).
        assert_eq!(super::SIG_TABLES[0][32], 64);
        assert_eq!(super::SIG_TABLES[0][21], -10);
        for n in [2usize, 3, 4] {
            let t = &super::SIG_TABLES[n];
            for phase in 0..8usize {
                // Taps at distances phase/8 + j and j + 1 - phase/8.
                let mut sum = 0i32;
                for j in 0..4usize {
                    sum += i32::from(t[32 - (phase + 8 * j)]);
                    if phase != 0 {
                        sum += i32::from(t[32 - (8 * (j + 1) - phase)]);
                    } else if j > 0 {
                        sum += i32::from(t[32 - 8 * j]);
                    }
                }
                assert_eq!(sum, 64, "table {n} phase {phase}");
            }
        }
        // P10n: its settings touch only the bits and fields they name.
        for (vs, across, down, taps, declared, flat_v) in super::SIG_GEOS {
            assert!(vs & !(1 << 22) == 0 && (0x100..=0x7FFF).contains(&across));
            assert!(matches!(taps, 1 | 2 | 4) && (declared == 0 || declared == 120));
            assert!(flat_v == (down == 0) && down <= 0xFFFF);
        }
        // P10m: the card's red and blue count the source's columns and
        // rows; its pitches are ones the registers hold.
        assert_eq!(super::sig_card(0, 0), 0);
        assert_eq!(super::sig_card(13, 77), 13 << 11 | 13);
        assert_eq!(super::sig_card(33, 0), 1 << 11);
        for (across, down, taps) in super::SIG_CARD_SETS {
            assert!(across <= 0x7FFF && down <= 0xFFFF && matches!(taps, 1 | 2 | 4));
        }
        // P10l: every setting keeps the probes inside the picture (32
        // or 64 wide and high), with taps the scaler has, and touches
        // only the bits it names.
        for (ow, oh, taps, vs, spo, spo_off, across, start, _) in super::SIG_FIXES {
            assert!((ow == 32 || ow == 64) && (oh == 32 || oh == 64));
            assert!(matches!(taps, 1 | 2 | 4));
            assert!(vs & !(1 << 22 | 1 << 23 | 1 << 24 | 1 << 25) == 0);
            assert!(spo & !(1 << 29) == 0 && spo_off & !(1 << 31) == 0);
            assert!(across <= 0xFFFF && start.is_none_or(|s| s <= 0xFFFF));
        }
        assert!(super::SIG_PROBE.0 + 2 <= 32 && super::SIG_PROBE.1 + 2 <= 128 + 32);
        // P10k: its 32 RGB565 values differ, and its 16 probes lie
        // inside P10j's hole (so inside the video plane).
        for (i, a) in super::SIG_PROBE_565.iter().enumerate() {
            assert!(
                !super::SIG_PROBE_565[..i].contains(a),
                "probe value {i} twice"
            );
        }
        let (px, py) = super::SIG_PROBE;
        let (hl, ht, hr, hb) = super::SIG_HOLE;
        assert!(px >= hl && px + 4 <= hr && py >= ht && py + 4 <= hb);
        // P10j: the basis is black, 24 one-bit colours and seven
        // others, all different; the hole lies inside the video plane.
        for (i, a) in super::SIG_BASIS.iter().enumerate() {
            assert!(*a < 1 << 24);
            assert!(!super::SIG_BASIS[..i].contains(a), "basis {i} twice");
            assert!(i == 0 || i > 24 || a.count_ones() == 1);
        }
        let (l, t, r, b) = super::SIG_HOLE;
        assert!(l >= 8 && r <= 56 && t >= 128 + 8 && b <= 128 + 56 && l < r && t < b);
        // P10i's third image: black four times (each ramp's 0), every
        // other colour once.
        let mut seen = [false; 65536];
        let mut twice = 0;
        for i in 0..256 {
            let v = usize::from(super::sig_rgb_value(i));
            twice += u32::from(seen[v]);
            assert!(!seen[v] || v == 0, "colour {i} twice");
            seen[v] = true;
        }
        assert_eq!(twice, 3);
        for (_, w, h, taps, _) in super::SIG_SCALES {
            assert!(w != 480 && h != 640 && [1, 2, 4].contains(&taps));
        }
        assert!(super::STREAM_LINES.iter().all(|&l| l < 645));
        use super::stream_class;
        assert_eq!(
            [Some(5), Some(9), Some(7), None].map(|s| stream_class(s, 5, 9)),
            *b"nfX?"
        );
        // The scaler's picture: 16 bands of 20 rows, grey under them.
        use super::bands;
        assert_eq!((bands(100, 0), bands(100, 20), bands(100, 319)), (1, 0, 0));
        assert_eq!((bands(0, 0), bands(0, 20), bands(100, 320)), (0, 1, 2));
        assert!(
            KEY3_STEPS
                .iter()
                .all(|(a, b)| a.len() <= 38 && b.len() <= 38)
        );
    }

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

    /// P10d's words are the datasheet's: the plane's own key sets bits 30
    /// and 29, the key on the plane below bit 30 alone; the cursor's own
    /// key bits 29 and 28; a 64 x 16 cursor; the picture swap; x = -32.
    #[test]
    fn key_steps_follow_the_datasheet() {
        use super::{KEY_STEPS, cursor, cursor2, keys_cursor, keys_gfx};
        assert_eq!(KEY_STEPS.len(), 22);
        use super::{gamma_ramp, keys_gamma, palette2};
        assert_eq!(keys_gamma(16), Some(gamma_ramp(32)));
        let inv = keys_gamma(17).unwrap();
        assert_eq!((inv[0], inv[16]), (0xFF_FFFF, 0));
        let red = keys_gamma(18).unwrap();
        assert_eq!((red[8], red[16]), (0x80_0000, 0xFF_0000));
        assert!(keys_gamma(15).is_none() && keys_gamma(20).is_none());
        assert_eq!((palette2(0), palette2(255)), (0x10_1020, 0xFF_FFFF));
        assert_eq!(palette2(0x2F), 0x80_FF22);
        for (i, (name, expect)) in KEY_STEPS.iter().enumerate() {
            let own = (1..=5).contains(&i);
            let below = (6..=8).contains(&i);
            assert_eq!(keys_gfx(i).is_some(), own || below, "step {i}");
            if let Some((key, mask, bits)) = keys_gfx(i) {
                assert_eq!(bits, if own { 3 << 29 } else { 1 << 30 });
                assert_eq!((key | mask) >> 24, 0);
            }
            assert_eq!(keys_cursor(i).is_some(), (10..=13).contains(&i));
            assert!(name.len() <= 39 && expect.len() <= 39);
        }
        assert_eq!(keys_gfx(1), Some((0xF000F0, 0xF0F0F0, 0x6000_0000)));
        let [ctrl, size, pos, badr, mask] = keys_cursor(10).unwrap();
        assert_eq!(ctrl, 0xBE00_0000);
        assert_eq!((size, pos), (0x4007_0007, 0x0006_40C8));
        assert_eq!((badr, mask), (0xFFF0_F000, 0x00F0_F0F0));
        assert_eq!(keys_cursor(11).unwrap()[1], 0x4007_0001);
        assert_eq!(keys_cursor(12).unwrap()[2], 0x5006_40C8);
        assert_eq!(keys_cursor(13).unwrap()[2], 0x00FE_012C);
        assert_eq!((cursor(30, 30), cursor2(30, 30)), (0xFFF0, 0xF0FF));
        assert_eq!((cursor2(30, 10), cursor2(0, 0)), (0x8F00, 0xFF00));
    }

    /// P10f: the labels fit, the halves put yellow under the card's
    /// magenta block, and the fades write every point of both tables.
    #[test]
    fn p10f_steps_and_fades() {
        use super::{KEY2_STEPS, card, fade_pairs, gamma_ramp, halves};
        for (name, expect) in KEY2_STEPS {
            assert!(name.len() <= 39 && expect.len() <= 39, "{name}");
        }
        assert_eq!(card(100, 150), Some(0xFF0F));
        assert_eq!((halves(100), halves(300)), (0xFFF0, 0xFF0F));
        for (per, frames) in [(17usize, 2u32), (9, 4)] {
            let mut seen = std::collections::BTreeSet::new();
            for f in 0..frames {
                for &(reg, v) in &fade_pairs(f, 32, per)[..per] {
                    let k = (reg - if reg >= 0x2250 { 0x2250 } else { 0x2200 }) / 4;
                    assert_eq!(v, gamma_ramp(32)[k]);
                    seen.insert(reg);
                }
            }
            assert_eq!(seen.len(), 34, "{per}");
        }
    }

    /// P10r's climb stays inside its range over the eight holes at every
    /// scale and reads back as the place it was drawn for.
    #[test]
    fn the_phase_cards_climb_reads_back() {
        use super::{PHASE_SCALES, SIG_PROBE, phase_luma, phase_place};
        for ((sw, sh), (ow, oh)) in PHASE_SCALES {
            for (first, s, o) in [(SIG_PROBE.0, sw, ow), (SIG_PROBE.1, sh, oh)] {
                let (s, o) = (usize::from(s), usize::from(o));
                let from = first * s / o - 2;
                for k in 0..8 {
                    let at = (first + k) * s / o;
                    let l = u32::from(phase_luma(at + 1, from));
                    assert!(l < 235 || s > o, "{s}:{o} hole {k} off the climb");
                    if l < 235 {
                        let level = ((l - 16) * 255 + 109) / 219;
                        let back = phase_place(level, from);
                        assert!(back.abs_diff(100 * (at as u32 + 1)) <= 3, "{back}");
                    }
                }
            }
        }
    }

    /// P10e's words: the pair's two forms and orders, `DLLCTRL`'s
    /// fields, and the gamma ramp's ends.
    #[test]
    fn register_list_words() {
        use super::{gamma_ramp, rld_pair, rld_post};
        assert_eq!(rld_pair(false, true, 0x2174, 7), [0x2174, 7]);
        assert_eq!(rld_pair(false, false, 0x2174, 7), [7, 0x2174]);
        assert_eq!(rld_pair(true, true, 0x2174, 7), [0x03FE_2174, 7]);
        assert_eq!(rld_post(0xEA_0000, 255), 0xFF80_0000 | 0xEA000);
        assert_eq!(rld_post(0x10, 1), 0x0180_0001);
        let one = gamma_ramp(64);
        assert_eq!(
            (one[0], one[1], one[15], one[16]),
            (0, 0x10_1010, 0xF0_F0F0, 0xFF_FFFF)
        );
        let half = gamma_ramp(32);
        assert_eq!((half[2], half[16]), (0x10_1010, 0x7F_7F7F));
        assert_eq!(gamma_ramp(0), [0; 17]);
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
