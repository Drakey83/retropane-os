//! Test image (ADR-0025 S0-S2): the 2700G's MVED1 video decoder, under the
//! loader. Version 1.
//!
//! Everything it knows is static (docs/hw/2700g.md, "The MVED1 video
//! decoder"); each stage checks one finding, logs its evidence and stops
//! the run at the first surprise:
//!
//! - **S0, clock and identity:** `M24CLK` read (WM idles at `0x2`) and set
//!   on (`0x3`); only then the three registers Dell's library reads:
//!   capabilities `0xA0`, FIFO levels `0x50`, status `0x80`;
//! - **S1, reset:** `0x00` = 1, `0x00` = 0, `0x88` = 3; `0x50` and `0x80`
//!   again (expected: empty, 0);
//! - **S2, conversion (registers only):** a 64 x 64 planar 4:2:0 test frame
//!   (stride 256, the two chroma components side by side) at 4 MiB in
//!   2700G memory, far from the screen, converted to YUY2 (`0x30`-`0x3C`,
//!   `0x48` = 1); `0x80` bit 0 polled for 100 ms and timed; acknowledged
//!   with `0x88` = 1; the result compared with the host's YUY2 for both
//!   chroma orders, and 4 KiB guards either side checked (the unit is a
//!   bus master: did it write only where told?). Then mode 3 (3 bytes a
//!   pixel), compared with BT.601 RGB and BGR.
//!
//! The screen then shows the host's picture, the chip's YUY2 and its
//! mode-3 output (3x), and a square per stage (green passed, amber ran
//! with a surprise, red failed, grey not run), until a button.
//!
//! Safety: only `0x50`, `0x80` and `0xA0` are ever read (a wrong read may
//! hang the bus; [`rp_drv_mved::may_read`] is checked before each read);
//! the command windows are never touched; every wait has a timeout; on
//! the way out the unit is reset and `M24CLK` put back as found, as are
//! the display registers changed.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed with the verdict.
pub const MARKER: &str = "RETROPANE-MVED";

/// How a stage ended, for the log and its square on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Not reached (an earlier stage stopped the run).
    NotRun,
    /// Everything as the survey predicts.
    Passed,
    /// Ran to the end, but something differed from the prediction (still
    /// a finding: the run goes on only where it is safe).
    Surprise,
    /// Didn't finish (a timeout, a refused job, a guard hit).
    Failed,
}

impl Outcome {
    /// The square's colour (ARGB).
    #[must_use]
    pub const fn colour(self) -> u32 {
        match self {
            Self::NotRun => 0xFF60_6060,
            Self::Passed => 0xFF20_C040,
            Self::Surprise => 0xFFE0_A000,
            Self::Failed => 0xFFD0_2020,
        }
    }

    /// For the log.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotRun => "not run",
            Self::Passed => "passed",
            Self::Surprise => "surprise",
            Self::Failed => "FAILED",
        }
    }

    /// Whether the next stage may run after this one.
    #[must_use]
    pub const fn go_on(self) -> bool {
        matches!(self, Self::Passed)
    }
}

/// S0's or S1's verdict from the FIFO and status reads: both idle passes;
/// anything else is a surprise (the reset may clear it).
#[must_use]
pub fn idle(fifo: u32, status: u32) -> Outcome {
    let f = rp_drv_mved::Fifo::from_reg(fifo);
    if f.empty() && status & (rp_drv_mved::CONVERT_DONE | rp_drv_mved::FRAME_DONE) == 0 {
        Outcome::Passed
    } else {
        Outcome::Surprise
    }
}

/// A conversion's verdict: it must finish and stay inside its guards;
/// then a match with one hypothesis passes, none is a surprise.
#[must_use]
pub fn conversion(done: bool, guards_intact: bool, matched: bool) -> Outcome {
    match (done, guards_intact, matched) {
        (true, true, true) => Outcome::Passed,
        (true, true, false) => Outcome::Surprise,
        _ => Outcome::Failed,
    }
}

/// Whether this build runs the decoder's own stages, S3 and S4
/// (`RP_MVED_DECODE`; device build `RP_MVED_DECODE=1 cargo xtask
/// codegen-variant rp-mved decode`), after S0 and S1 as their set-up; the
/// conversions (S2) passed on 2026-10-25 and aren't run again.
pub const DECODE: bool = option_env!("RP_MVED_DECODE").is_some();

/// Whether this build runs S5 alone after S0 and S1 (`RP_MVED_S5`; device
/// build `RP_MVED_S5=1 cargo xtask codegen-variant rp-mved s5`): what a
/// working decoder still needs that S3 and S4 did not ask. A macroblock
/// with a prediction and a residual (by the chip's transform and by the
/// CPU's residuals), an intra block of residuals, two vectors on one
/// block, four vectors a macroblock, a second reference, and the
/// transform with several coefficients at once. Unattended.
pub const S5: bool = option_env!("RP_MVED_S5").is_some();

/// Whether this build runs S6 alone after S0 and S1 (`RP_MVED_S6`; device
/// build `RP_MVED_S6=1 cargo xtask codegen-variant rp-mved s6`): which
/// command bit reads the **second reference** (register `0x18`,
/// `M24VA_SetReferenceFrameAddress(2, ..)` in Dell's library; Dell's
/// decoder never calls it, so no code shows the bit). Each case predicts
/// macroblock (1, 1) from its own place with one unknown bit added to a
/// word, the second reference a different picture. Unattended.
pub const S6: bool = option_env!("RP_MVED_S6").is_some();

/// Whether this build runs S7 alone after S0 and S1 (`RP_MVED_S7`; device
/// build `RP_MVED_S7=1 cargo xtask codegen-variant rp-mved s7`): the two
/// things the hardware page still called open about the unit outside its
/// command words. Whether it can raise the 2700G's interrupt line
/// (GPIO85) and which `MINTENABLE` bit routes it (bit 2 is the MBX
/// core's and bit 15 the master, run T10; which of bits 0, 1 and 3 is the
/// display's was never asked one at a time); and what status bit 15 is,
/// which stayed set after the first conversion's acknowledge.
/// Unattended.
pub const S7: bool = option_env!("RP_MVED_S7").is_some();

/// S7's `MINTENABLE` values: each low bit alone under the master bit,
/// Dell's value, and the low bits without the master.
pub const S7_ENABLES: [u32; 6] = [0x8001, 0x8002, 0x8004, 0x8008, 0x800F, 0x000F];

/// S6's cases: (set-up word, select word, first vector's top nibble,
/// second vector's top nibble or `NONE`). The vector fields are always
/// the macroblock's own place.
pub const S6_NONE: u32 = 0xFF;

/// See [`S6`]: the cases and how many.
#[must_use]
pub fn s6_cases() -> ([(u32, u32, u32, u32); 48], usize) {
    const SETUP: u32 = 0x28;
    const SELECT: u32 = 0x0800_0000;
    const TWO: u32 = 0x400;
    let mut c = [(0, 0, 0, 0); 48];
    let mut n = 0;
    let mut put = |case| {
        c[n] = case;
        n += 1;
    };
    // The known form first, then the vector word's other top bits.
    for top in [0xC, 0x8, 0x4, 0x0, 0xE, 0xD, 0xA, 0x9] {
        put((SETUP, SELECT, top, S6_NONE));
    }
    // The set-up word's bits with no known job.
    for bit in [7, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20] {
        put((SETUP | 1 << bit, SELECT, 0xC, S6_NONE));
    }
    // The select word's (4 and 6 name the quarter).
    for bit in [0, 1, 2, 3, 5, 7, 8, 9, 10, 11, 12] {
        put((SETUP, SELECT | 1 << bit, 0xC, S6_NONE));
    }
    // Two vectors on the same place: a mean of the two references shows.
    for (first, second) in [
        (0xC, 0x8),
        (0xC, 0xA),
        (0xC, 0x9),
        (0x8, 0xC),
        (0x8, 0x8),
        (0xC, 0xC),
    ] {
        put((SETUP | TWO, SELECT, first, second));
    }
    for bit in [7, 11, 12] {
        put((SETUP | TWO | 1 << bit, SELECT, 0xC, 0x8));
    }
    for bit in [0, 1, 5, 7] {
        put((SETUP | TWO, SELECT | 1 << bit, 0xC, 0x8));
    }
    (c, n)
}

/// S6's second run (`RP_MVED_S6=2`): what run mved-0005 found, asked
/// whole. Vector bit 28 read the second reference there, so: the two
/// references with different vectors (a B frame's mean), at half and
/// quarter positions, with the rounding flag, in chroma; and the select
/// word's bits 0, 1 and 3, which changed the picture.
pub const S6_SECOND: bool = matches!(option_env!("RP_MVED_S6"), Some(v) if v.as_bytes()[0] == b'2');

/// The second run's cases: the name, the set-up flags, the select bits,
/// the first vector's top nibble and its offset from the macroblock's
/// own place (in the set-up's units), the second's (nibble
/// [`S6_NONE`] for none), and whether the chroma planes take the same
/// nibbles (their offsets 0).
pub type S6Second = (
    &'static str,
    u32,
    u32,
    (u32, i32, i32),
    (u32, i32, i32),
    bool,
);

/// See [`S6_SECOND`].
pub const S6_SECOND_CASES: [S6Second; 13] = [
    ("select bit 0", 0, 1, (0xC, 0, 0), (S6_NONE, 0, 0), false),
    ("select bit 1", 0, 2, (0xC, 0, 0), (S6_NONE, 0, 0), false),
    ("select bit 3", 0, 8, (0xC, 0, 0), (S6_NONE, 0, 0), false),
    (
        "select bits 0 and 1",
        0,
        3,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "ref 1 +1 pixel, ref 2 -1 pixel",
        0x400,
        0,
        (0xC, 2, 0),
        (0x9, -2, 0),
        false,
    ),
    (
        "ref 1 half across, ref 2 half down",
        0x400,
        0,
        (0xC, 1, 0),
        (0x9, 0, 1),
        false,
    ),
    (
        "ref 2 alone, half both ways",
        0,
        0,
        (0xD, 1, 1),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "both vectors ref 2, 0 and +1 pixel",
        0x400,
        0,
        (0xD, 0, 0),
        (0x9, 2, 0),
        false,
    ),
    (
        "quarter units: ref 1 half across, ref 2 half down",
        0x700,
        0,
        (0xC, 2, 0),
        (0x9, 0, 2),
        false,
    ),
    (
        "bit 6: ref 1 half across, ref 2 whole",
        0x440,
        0,
        (0xC, 1, 0),
        (0x9, 0, 0),
        false,
    ),
    (
        "ref 2 first (d), ref 1 second (8)",
        0x400,
        0,
        (0xD, 0, 0),
        (0x8, 0, 0),
        false,
    ),
    (
        "chroma from ref 2 alone",
        0,
        0,
        (0xD, 0, 0),
        (S6_NONE, 0, 0),
        true,
    ),
    (
        "chroma the two references' mean",
        0x400,
        0,
        (0xC, 0, 0),
        (0x9, 0, 0),
        true,
    ),
];

/// S6's third run (`RP_MVED_S6=3`): the select word's bits 0 to 3, which
/// run mved-0006 showed reading and writing every other line (most
/// likely interlaced video's field predictions), with 16 x 8 blocks
/// (set-up `0x18`) and vectors; and both chroma planes from reference 2.
/// A flags value with size bits is the whole set-up word.
pub const S6_THIRD: bool = matches!(option_env!("RP_MVED_S6"), Some(v) if v.as_bytes()[0] == b'3');

/// See [`S6_THIRD`].
pub const S6_THIRD_CASES: [S6Second; 14] = [
    (
        "chroma, both planes, ref 2",
        0,
        0,
        (0xD, 0, 0),
        (S6_NONE, 0, 0),
        true,
    ),
    ("select 5", 0, 5, (0xC, 0, 0), (S6_NONE, 0, 0), false),
    (
        "select 1, vector 1 pixel down",
        0,
        1,
        (0xC, 0, 2),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 1, 16 x 8",
        0x18,
        1,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 0, 16 x 8",
        0x18,
        0,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 2, 16 x 8",
        0x18,
        2,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    ("select a", 0, 0xA, (0xC, 0, 0), (S6_NONE, 0, 0), false),
    (
        "select 8, 16 x 8",
        0x18,
        8,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 3, 16 x 8",
        0x18,
        3,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select f, 16 x 8",
        0x18,
        0xF,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 2, vector 1 pixel across",
        0,
        2,
        (0xC, 2, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 2, vector 1 pixel down",
        0,
        2,
        (0xC, 0, 2),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 7, 16 x 8",
        0x18,
        7,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 10 (lower half), 16 x 8",
        0x18,
        0x10,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
];

/// S6's fourth run (`RP_MVED_S6=4`, variant `s6d`): what run mved-0007
/// measured and did not understand (R617): the select word's bit 3
/// (16 x 8 alone: rows 4-7 right, rows 0-3 not), a vector's bit 29 (as
/// the first word the macroblock was not drawn), and a whole
/// field-predicted macroblock, both fields in one macroblock.
pub const S6_FOURTH: bool = matches!(option_env!("RP_MVED_S6"), Some(v) if v.as_bytes()[0] == b'4');

/// A set-up word's marker (not sent): the macroblock takes a second
/// group, set-up as the first, its select bits in bits 16-23 and its
/// vector the case's second.
pub const S6_GROUP2: u32 = 1 << 31;

/// See [`S6_FOURTH`]. Vector offsets are in half pixels (2 = one line).
pub const S6_FOURTH_CASES: [S6Second; 16] = [
    (
        "select 8, 16 x 16",
        0,
        8,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 8, 16 x 8, vector 4 lines down",
        0x18,
        8,
        (0xC, 0, 8),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 8, 16 x 8, vector 4 lines up",
        0x18,
        8,
        (0xC, 0, -8),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 8, 16 x 8, vector 4 pixels across",
        0x18,
        8,
        (0xC, 8, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 9, 16 x 8",
        0x18,
        9,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select a, 16 x 8",
        0x18,
        0xA,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 18 (8 with the lower half), 16 x 8",
        0x18,
        0x18,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "select 8, 16 x 8, reference 2",
        0x18,
        8,
        (0xD, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "vector e (bit 29), 16 x 8",
        0x18,
        0,
        (0xE, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "vector f (bits 29 and 28)",
        0,
        0,
        (0xF, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "vector c then a (bit 29 in the second)",
        0x400,
        0,
        (0xC, 0, 0),
        (0xA, 0, 0),
        false,
    ),
    ("vector c then b", 0x400, 0, (0xC, 0, 0), (0xB, 0, 0), false),
    (
        "vector e with select 1",
        0,
        1,
        (0xE, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "field macroblock: select 3 then a second group select 7, one line down",
        0x18 | S6_GROUP2 | 7 << 16,
        3,
        (0xC, 0, 0),
        (0xC, 0, 2),
        false,
    ),
    (
        "field macroblock: select 3 then a second group select 7, the same vector",
        0x18 | S6_GROUP2 | 7 << 16,
        3,
        (0xC, 0, 0),
        (0xC, 0, 0),
        false,
    ),
    (
        "two halves: select 0 then a second group select 10 (lower half), 8 lines down",
        0x18 | S6_GROUP2 | 0x10 << 16,
        0,
        (0xC, 0, 0),
        (0xC, 0, 16),
        false,
    ),
];

/// S6's fifth run (`RP_MVED_S6=5`, variant `s6e`): select bit 3 wrote
/// four rows and bit 5 stalled the command window under 16- and 8-line
/// set-ups (runs mved-0007, -0009; R618). The set-up word's two size
/// fields have a code no decoder of Dell's sends (0, below 8's 1 and
/// 16's 2): if that is a 4, bits 3 and 5 are its "4 lower" and "4 to
/// the right", as bits 4 and 6 are 8's. Each case's vector is the
/// block's own place, so a block that lands where its bits say is the
/// reference there.
pub const S6_FIFTH: bool = matches!(option_env!("RP_MVED_S6"), Some(v) if v.as_bytes()[0] == b'5');

/// A set-up word's marker (not sent): the low 16 bits are the whole
/// set-up word (size codes 0 would otherwise read as "the default").
pub const S6_RAW: u32 = 1 << 30;

/// See [`S6_FIFTH`]. Vector offsets are in half pixels (8 = 4 lines).
/// The last three carry select bit 5, which stalled the window before:
/// each case starts with the unit's reset.
pub const S6_FIFTH_CASES: [S6Second; 16] = [
    (
        "set-up 04 (height code 0), select 0",
        0x04 | S6_RAW,
        0,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 04, select 8, 4 lines down",
        0x04 | S6_RAW,
        8,
        (0xC, 0, 8),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 04, select 18, 12 lines down",
        0x04 | S6_RAW,
        0x18,
        (0xC, 0, 24),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 04, select 48, 8 across 4 down",
        0x04 | S6_RAW,
        0x48,
        (0xC, 16, 8),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 08 (16 wide, height code 0), select 0",
        0x08 | S6_RAW,
        0,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 08, select 8, 4 lines down",
        0x08 | S6_RAW,
        8,
        (0xC, 0, 8),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 08 twice: select 0, then a second group select 8, 4 lines down",
        0x08 | S6_RAW | S6_GROUP2 | 8 << 16,
        0,
        (0xC, 0, 0),
        (0xC, 0, 8),
        false,
    ),
    (
        "set-up 08 twice: select 10, then select 18 (rows 8-11, 12-15)",
        0x08 | S6_RAW | S6_GROUP2 | 0x18 << 16,
        0x10,
        (0xC, 0, 16),
        (0xC, 0, 24),
        false,
    ),
    (
        "set-up 10 (width code 0, 8 tall), select 0",
        0x10 | S6_RAW,
        0,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 00 (both codes 0), select 0",
        S6_RAW,
        0,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 00, select 8, 4 lines down",
        S6_RAW,
        8,
        (0xC, 0, 8),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 24 (8 wide, 16 tall), select 0",
        0x24 | S6_RAW,
        0,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 30 (height code 3, width code 0), select 0",
        0x30 | S6_RAW,
        0,
        (0xC, 0, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 10, select 20 (bit 5), 4 across",
        0x10 | S6_RAW,
        0x20,
        (0xC, 8, 0),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 00, select 28 (bits 5 and 3), 4 across 4 down",
        S6_RAW,
        0x28,
        (0xC, 8, 8),
        (S6_NONE, 0, 0),
        false,
    ),
    (
        "set-up 00, select 78, 12 across 12 down",
        S6_RAW,
        0x78,
        (0xC, 24, 24),
        (S6_NONE, 0, 0),
        false,
    ),
];

/// Whether this build runs S8 alone after S0 and S1 (`RP_MVED_S8`,
/// variant `s8`; unattended): what sets `SINTSTAT`'s bits. Run
/// glesfeat-0042 found bits 0 and 4 set at its start (bit 0 is Intel's
/// "read timeout", bit 4 is in no datasheet; R618), and this page's
/// oldest rule says a read of an address with no register froze Windows
/// Mobile yet returned 0 under RetroPane. If such a read is what sets
/// them, the freeze was the system interrupt nobody answered, not the
/// bus. The words are read after each of a list of acts, mildest first;
/// the one act not known to return (a read of the decoder with its clock
/// off) runs last and only if nothing before it set bit 4.
pub const S8: bool = option_env!("RP_MVED_S8").is_some();

/// Whether this build runs S9 alone after S0 and S1 (`RP_MVED_S9`; device
/// build `RP_MVED_S9=1 cargo xtask codegen-variant rp-mved s9`): the
/// transform's exact arithmetic, vectors past the picture's edge, the
/// speed of whole 320 x 240 and 640 x 480 frames, and the decoder's own
/// frame layout on the display's video plane (`image/s9.rs`). Unattended,
/// under a minute.
pub const S9: bool = option_env!("RP_MVED_S9").is_some();

/// Whether this build runs S10 alone after S0 and S1 (`RP_MVED_S10`;
/// device build `python tools/video/clips.py`, then `RP_MVED_S10=1 cargo
/// xtask codegen-variant rp-mved s10`): ten generated films decoded on
/// the chip, every picture compared with its software twin byte for byte,
/// then timed as a player feeds them (`image/s10.rs`). Unattended, a few
/// minutes.
pub const S10: bool = option_env!("RP_MVED_S10").is_some();

/// S5's cases: the name, and whether the chip's transform is on.
pub const S5_CASES: [(&str, bool); 13] = [
    ("a: prediction + one coefficient 400 in block 0", true),
    ("b: prediction + one coefficient -400 in block 0", true),
    ("c: prediction + one header (block 8,8) only", true),
    ("d: prediction + residuals 0..63 in block 0", false),
    (
        "e: intra, residuals 100..163 in block 0, 77 elsewhere",
        false,
    ),
    (
        "f: two vectors, second +1 pixel, second word with bit 31",
        true,
    ),
    ("g: two vectors, second +1 pixel, second word bare", true),
    (
        "i: quarter units, two vectors, second +2 quarters, bit 31",
        true,
    ),
    (
        "j: quarter units, two vectors, second +2 quarters, bare",
        true,
    ),
    (
        "k: four vectors (+1 across, +1 down, -1 across, -1 down)",
        true,
    ),
    ("l: intra, five coefficients", true),
    ("m: intra, six coefficients", true),
    (
        "h: as f, with register 0x18 set to a second reference",
        true,
    ),
];

/// S5's two coefficient sets (cases l and m): (place in the block in
/// raster order, level), ascending.
pub const S5_COEFFICIENTS: [&[(u32, i16)]; 2] = [
    &[(0, 240), (1, -130), (8, 95), (18, -60), (63, 33)],
    &[(0, -300), (3, 77), (9, -45), (27, 120), (36, -88), (54, 29)],
];

/// One of S3's cases ([`S3_CASES`]).
pub type S3Case = (&'static str, u32, (i32, i32), (i32, i32), bool);

/// S3's cases: the name, the set-up flags, the luma and chroma offsets in
/// the vector's units, and whether the reference's luma is the noise
/// (the gradient otherwise).
pub const S3_CASES: [S3Case; 21] = [
    (
        "a: every block from its own place",
        0,
        (0, 0),
        (0, 0),
        false,
    ),
    ("b: luma and chroma +2 across", 0, (2, 0), (2, 0), false),
    ("c: +1 across", 0, (1, 0), (1, 0), false),
    ("d: +2 down", 0, (0, 2), (0, 2), false),
    (
        "e: bits 9-8 set, luma +4 across",
        0x300,
        (4, 0),
        (2, 0),
        false,
    ),
    ("f: +1 across, noise", 0, (1, 0), (1, 0), true),
    ("g: +1 across, bit 6, noise", 0x40, (1, 0), (1, 0), true),
    (
        "h: bits 9-8 set, +1 across, noise",
        0x300,
        (1, 0),
        (1, 0),
        true,
    ),
    ("i: +1 down, noise", 0, (0, 1), (0, 1), true),
    ("j: +1 across and down, noise", 0, (1, 1), (1, 1), true),
    // What run mved-0001's fit left unmeasured (R605's "not measured"):
    // the other quarter positions, the down direction with bits 9-8, and
    // bit 6 with them and with two directions. Luma only moves; the
    // reference is `noise`, known on the host, so the out rows are enough
    // to fit.
    ("k: bits 9-8, +2 across, noise", 0x300, (2, 0), (0, 0), true),
    ("l: bits 9-8, +3 across, noise", 0x300, (3, 0), (0, 0), true),
    ("m: bits 9-8, +1 down, noise", 0x300, (0, 1), (0, 0), true),
    ("n: bits 9-8, +2 down, noise", 0x300, (0, 2), (0, 0), true),
    ("o: bits 9-8, +3 down, noise", 0x300, (0, 3), (0, 0), true),
    ("p: bits 9-8, +1 both, noise", 0x300, (1, 1), (0, 0), true),
    ("q: bits 9-8, +2 both, noise", 0x300, (2, 2), (0, 0), true),
    ("r: bit 6, +1 both, noise", 0x40, (1, 1), (0, 0), true),
    (
        "s: bits 9-8 and 6, +1 across, noise",
        0x340,
        (1, 0),
        (0, 0),
        true,
    ),
    (
        "t: bits 9-8 and 6, +2 across, noise",
        0x340,
        (2, 0),
        (0, 0),
        true,
    ),
    ("u: bit 6, +1 down, noise", 0x40, (0, 1), (0, 0), true),
];

/// S4's cases: the name, the scan mode, and the one coefficient of the
/// measured block (zeros before it, its level).
pub const S4_CASES: [(&str, u32, u32, i16); 13] = [
    ("a: every coefficient 0", 3, 0, 0),
    ("b: the first coefficient 400", 3, 0, 400),
    ("c: the first coefficient -400", 3, 0, -400),
    ("d: scan 3, the 2nd", 3, 1, 400),
    ("e: scan 3, the 3rd", 3, 2, 400),
    ("f: scan 3, the 9th", 3, 8, 400),
    ("g: scan 3, the 64th", 3, 63, 400),
    ("h: scan 0, the 2nd", 0, 1, 400),
    ("i: scan 0, the 3rd", 0, 2, 400),
    ("j: scan 1, the 2nd", 1, 1, 400),
    ("k: scan 1, the 3rd", 1, 2, 400),
    ("l: scan 2, the 2nd", 2, 1, 400),
    ("m: scan 2, the 3rd", 2, 2, 400),
];

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_blit2d::{self as cmd, Engine, Format};
    use rp_drv_mbx_display::{Display, PixelFormat, Plane, font, layers::Layer, reg as dreg};
    use rp_drv_mved::{
        self as mv, CONVERT_DONE, ChromaOrder, Convert, Diff, Frame420, M24CLK, MVED,
        RESET_SEQUENCE, Rgb3, reg,
    };
    use rp_drv_pxa_keypad::{Keypad, Pressed};
    use rp_drv_pxa_uart::PxaUart;
    use rp_hal_api::RegisterBus;
    use rp_hal_mem::{load32_volatile, store32_volatile};
    use rp_hal_pxa27x::{Mmio, cpu, rt};
    use rp_hal_x51v::devices::RunLog;

    use super::{DECODE, MARKER, Outcome, S3_CASES, S4_CASES, conversion, idle};

    use rp_image::crash;

    rp_image::entry!(main);

    macro_rules! log {
        ($($t:tt)*) => {{ let _ = writeln!(RunLog, $($t)*); }};
    }

    mod s10;
    mod s9;

    /// This image's version, in its first log line.
    const VERSION: u32 = 2;

    /// Microseconds since `t0` (OSCR0 at 3.25 MHz).
    fn us_since(t0: u32) -> u32 {
        rt::ticks().wrapping_sub(t0) / 13 * 4
    }

    // 2700G local memory: the 32 bpp screen (2 MiB in, clear of the
    // loader's plane below 1 MiB); the test frame at 4 MiB and the two
    // destinations after it, each with a 4 KiB guard either side; the 2D
    // engine's fence.
    const TARGET: usize = 0x0020_0000;
    const W: u32 = 480;
    const H: u32 = 640;
    const STRIDE: usize = 480 * 4;
    const SRC: usize = 0x0040_0000;
    const DST_YUY2: usize = 0x0041_0000;
    const DST_RGB3: usize = 0x0042_0000;
    const GUARD: usize = 4096;
    const GUARD_WORD: u32 = 0xA5A5_A5A5;
    const FENCE: usize = 0x00FF_F000;
    /// The conversion's timeout (ADR-0025).
    const LIMIT_US: u32 = 100_000;
    /// Tolerance for the 3-byte format against BT.601 (the chip's exact
    /// arithmetic is unknown); YUY2 is a copy and must be exact.
    const RGB_TOLERANCE: u8 = 3;

    const GREY: u32 = 0xFF20_2020;
    const DARK: u32 = 0xFF40_4040;

    /// Reads a decoder register, only one of the three Dell's library
    /// reads: anything else stops the image before the read happens.
    fn read(regs: &mut Mmio, off: usize) -> u32 {
        if !mv::may_read(off) {
            crash(format_args!(
                "refused to read MVED 0x{off:02x} (bus-hang rule)"
            ))
        }
        regs.read32(MVED + off)
    }

    fn write(regs: &mut Mmio, off: usize, v: u32) {
        regs.write32(MVED + off, v);
    }

    fn byte(vram: &[u8], at: usize) -> u8 {
        let w = load32_volatile(vram, at & !3).unwrap_or(0);
        (w >> (8 * (at & 3))) as u8
    }

    fn put(vram: &mut [u8], x: u32, y: u32, c: u32) {
        let _ = store32_volatile(vram, TARGET + y as usize * STRIDE + 4 * x as usize, c);
    }

    /// Fills `[dst - GUARD, dst + bytes + GUARD)` with the guard word.
    fn arm_guards(vram: &mut [u8], dst: usize, bytes: usize) {
        for at in (dst - GUARD..dst + bytes + GUARD).step_by(4) {
            let _ = store32_volatile(vram, at, GUARD_WORD);
        }
        cpu::drain_write_buffer();
    }

    /// Whether both guards are untouched; how many destination words
    /// still hold the guard word (all of them: the chip wrote nothing).
    fn guards(vram: &[u8], dst: usize, bytes: usize) -> (bool, usize) {
        let intact = (dst - GUARD..dst)
            .chain(dst + bytes..dst + bytes + GUARD)
            .step_by(4)
            .all(|at| load32_volatile(vram, at) == Some(GUARD_WORD));
        let untouched = (dst..dst + bytes)
            .step_by(4)
            .filter(|&at| load32_volatile(vram, at) == Some(GUARD_WORD))
            .count();
        (intact, untouched)
    }

    /// Logs `n` bytes of row `y` of a destination.
    fn log_row(vram: &[u8], dst: usize, stride: u32, y: u32, n: usize) {
        let _ = write!(RunLog, "    row {y:2}:");
        for k in 0..n {
            let _ = write!(
                RunLog,
                " {:02x}",
                byte(vram, dst + (y * stride) as usize + k)
            );
        }
        log!();
    }

    /// Logs a comparison with one hypothesis.
    fn log_diff(name: &str, d: &Diff) {
        let _ = write!(
            RunLog,
            "    vs {name}: {} of {} bytes off, max diff {}",
            d.wrong, d.bytes, d.max
        );
        match d.first {
            Some((xb, y, got, want)) => {
                log!(", first byte {xb} of row {y}: 0x{got:02x}, wanted 0x{want:02x}")
            }
            None => log!(),
        }
    }

    /// Starts a job, polls `0x80` bit 0 for [`LIMIT_US`], acknowledges.
    /// Whether it finished.
    fn run_job(regs: &mut Mmio, job: &[(usize, u32)]) -> bool {
        let before = read(regs, reg::STATUS);
        let _ = write!(RunLog, "    status 0x{before:08x}; job");
        for &(off, v) in job {
            let _ = write!(RunLog, " 0x{off:02x}=0x{v:x}");
        }
        log!();
        let t0 = rt::ticks();
        for &(off, v) in job {
            write(regs, off, v);
        }
        let mut done = false;
        let mut last = before;
        let mut changes = 0;
        while us_since(t0) < LIMIT_US {
            let s = read(regs, reg::STATUS);
            if s != last && changes < 8 {
                changes += 1;
                log!("    {} us: status 0x{s:08x}", us_since(t0));
                last = s;
            }
            if s & CONVERT_DONE != 0 {
                done = true;
                break;
            }
        }
        let fifo = read(regs, reg::FIFO);
        write(regs, reg::ACK, CONVERT_DONE);
        log!(
            "    {} after {} us; FIFO 0x{fifo:08x}; after the ack 0x{:08x}",
            if done { "done" } else { "NOT DONE" },
            us_since(t0),
            read(regs, reg::STATUS)
        );
        done
    }

    /// Runs one conversion with the destination guarded, logs three rows;
    /// whether it finished and whether the guards held.
    fn run_conversion(
        regs: &mut Mmio,
        vram: &mut [u8],
        job: &Convert,
        words: &[(usize, u32)],
        bpp: u32,
    ) -> (bool, bool) {
        let bytes = job.dst_bytes(bpp);
        arm_guards(vram, job.dst, bytes);
        let done = run_job(regs, words);
        let (intact, untouched) = guards(vram, job.dst, bytes);
        log!(
            "    guards intact: {intact}; destination words unwritten: {untouched} of {}",
            bytes / 4
        );
        for y in [0, 1, 63] {
            log_row(vram, job.dst, job.dst_stride, y, 12);
        }
        (done, intact)
    }

    /// The YUY2 conversion; its verdict and the chroma order it matched.
    fn s2_yuy2(regs: &mut Mmio, vram: &mut [u8], job: &Convert) -> (Outcome, Option<ChromaOrder>) {
        log!(
            "S2: 64 x 64 4:2:0 at 0x{:x} to YUY2 at 0x{:x}",
            job.src,
            job.dst
        );
        let words = match mv::convert_yuy2(job, vram.len()) {
            Ok(w) => w,
            Err(e) => {
                log!("    the job was refused: {}", e.name());
                return (Outcome::Failed, None);
            }
        };
        let (done, intact) = run_conversion(regs, vram, job, &words, 2);
        let mut d = [Diff::default(); 2];
        for y in 0..job.frame.height {
            for xb in 0..job.frame.width * 2 {
                let got = byte(vram, job.dst + (y * job.dst_stride + xb) as usize);
                for (k, o) in ChromaOrder::ALL.iter().enumerate() {
                    d[k].add(xb, y, got, mv::yuy2_byte(*o, xb, y), 0);
                }
            }
        }
        let mut order = None;
        for (k, o) in ChromaOrder::ALL.iter().enumerate() {
            log_diff(o.name(), &d[k]);
            if d[k].matches() {
                order = Some(*o);
            }
        }
        (conversion(done, intact, order.is_some()), order)
    }

    /// The mode-3 conversion; its verdict and the closest hypothesis.
    fn s2_rgb3(regs: &mut Mmio, vram: &mut [u8], job: &Convert) -> (Outcome, Rgb3) {
        log!(
            "S2 mode 3: to 3 bytes a pixel at 0x{:x}, BT.601 within {RGB_TOLERANCE}",
            job.dst
        );
        let words = match mv::convert_rgb3(job, vram.len()) {
            Ok(w) => w,
            Err(e) => {
                log!("    the job was refused: {}", e.name());
                return (Outcome::Failed, Rgb3::ALL[0]);
            }
        };
        let (done, intact) = run_conversion(regs, vram, job, &words, 3);
        let mut d = [Diff::default(); 4];
        for y in 0..job.frame.height {
            for xb in 0..job.frame.width * 3 {
                let got = byte(vram, job.dst + (y * job.dst_stride + xb) as usize);
                for (k, h) in Rgb3::ALL.iter().enumerate() {
                    d[k].add(xb, y, got, mv::rgb3_byte(*h, xb, y), RGB_TOLERANCE);
                }
            }
        }
        let mut best = 0;
        for (k, h) in Rgb3::ALL.iter().enumerate() {
            log_diff(h.name(), &d[k]);
            if d[k].wrong < d[best].wrong {
                best = k;
            }
        }
        (conversion(done, intact, d[best].matches()), Rgb3::ALL[best])
    }

    /// A 64 x 64 picture at 3x, each colour from `f` (which may read the
    /// 2700G memory: no copy on the stack).
    fn panel(vram: &mut [u8], x0: u32, y0: u32, f: impl Fn(&[u8], u32, u32) -> u32) {
        for y in 0..64 {
            for x in 0..64 {
                let c = f(vram, x, y);
                for dy in 0..3 {
                    for dx in 0..3 {
                        put(vram, x0 + 3 * x + dx, y0 + 3 * y + dy, c);
                    }
                }
            }
        }
    }

    fn argb([r, g, b]: [u8; 3]) -> u32 {
        0xFF00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
    }

    /// The chip's YUY2 pixel, read as U first.
    fn yuy2_px(vram: &[u8], x: u32, y: u32) -> u32 {
        let at = |k: u32| byte(vram, DST_YUY2 + (y * 128 + (x & !1) * 2 + k) as usize);
        argb(mv::rgb601(at(2 * (x & 1)), at(1), at(3)))
    }

    /// The results for the owner's photo: the host's picture (top left),
    /// the chip's YUY2 read as U first (top right), its mode-3 output in
    /// the closest hypothesis' byte order (bottom left), the four stages'
    /// squares (bottom right).
    // ---------------------------------------------------- S3 and S4

    const REF: usize = 0x0044_0000;
    const OUT: usize = 0x0045_0000;

    /// The command windows' place in the register window, and each one's
    /// next word (they wrap at 512 words, as Dell's library writes them).
    struct Windows([usize; 2]);

    impl Windows {
        /// `words` into window `win` (0 commands, 1 coefficients), each
        /// only when its FIFO has room; false if the room never came in
        /// 20 ms.
        fn send(&mut self, regs: &mut Mmio, win: usize, words: &[u32]) -> bool {
            let mut room = 0;
            for &w in words {
                let t0 = rt::ticks();
                while room == 0 {
                    let f = mv::Fifo::from_reg(read(regs, reg::FIFO));
                    room = if win == 0 {
                        f.command_room()
                    } else {
                        f.coefficient_room()
                    };
                    if room == 0 && us_since(t0) > 20_000 {
                        log!(
                            "    window {win}: no room in 20 ms (FIFO 0x{:08x}, status 0x{:08x})",
                            read(regs, reg::FIFO),
                            read(regs, reg::STATUS)
                        );
                        return false;
                    }
                }
                regs.write32(
                    mv::WINDOWS.start + 0x1000 * win + 4 * (self.0[win] & 0x1FF),
                    w,
                );
                self.0[win] += 1;
                room -= 1;
            }
            true
        }
    }

    /// The decoder reset and the windows back at their start.
    fn decode_reset(regs: &mut Mmio) -> Windows {
        for (off, v) in RESET_SEQUENCE {
            write(regs, off, v);
            rt::delay_us(10);
        }
        Windows([0; 2])
    }

    /// The frame's end word, then status bit 1 polled for 100 ms and
    /// acknowledged; how long it took.
    fn end_frame(regs: &mut Mmio, win: &mut Windows) -> Option<u32> {
        let t0 = rt::ticks();
        if !win.send(regs, 0, &[mv::mc::END_FRAME]) {
            return None;
        }
        while us_since(t0) < LIMIT_US {
            if read(regs, reg::STATUS) & mv::FRAME_DONE != 0 {
                let us = us_since(t0);
                write(regs, reg::ACK, mv::FRAME_DONE);
                return Some(us);
            }
        }
        log!(
            "    the frame never said done (status 0x{:08x}, FIFO 0x{:08x})",
            read(regs, reg::STATUS),
            read(regs, reg::FIFO)
        );
        None
    }

    /// The reference frame: the gradient or the noise as luma, the two
    /// chroma halves as S2's.
    fn draw_reference(vram: &mut [u8], f: &Frame420, noisy: bool) {
        for off in (0..f.bytes()).step_by(4) {
            let (row, col) = (off / f.stride as usize, off % f.stride as usize);
            let w = if noisy && row < f.height as usize && col < f.width as usize {
                u32::from_le_bytes(core::array::from_fn(|k| {
                    mv::noise((col + k) as u32, row as u32)
                }))
            } else {
                mv::test_frame_word(f, off)
            };
            let _ = store32_volatile(vram, REF + off, w);
        }
        cpu::drain_write_buffer();
    }

    /// The output frame zeroed (no test value is 0) between its guards.
    fn clear_out(vram: &mut [u8], f: &Frame420) {
        arm_guards(vram, OUT, f.bytes());
        for off in (0..f.bytes()).step_by(4) {
            let _ = store32_volatile(vram, OUT + off, 0);
        }
        cpu::drain_write_buffer();
    }

    /// One plane of the output against the same place of the reference:
    /// the tally over the inside (a border of `edge` left out), and how
    /// many of all its pixels are still 0 (never written).
    fn tally(vram: &[u8], f: &Frame420, plane: usize, edge: u32) -> (mv::Shift, u32) {
        let (x0, y0, w, h) = match plane {
            0 => (0, 0, f.width, f.height),
            1 => (0, f.height, f.width / 2, f.height / 2),
            _ => (f.stride / 2, f.height, f.width / 2, f.height / 2),
        };
        let at = |x: u32, y: u32| ((y0 + y) * f.stride + x0 + x) as usize;
        let (mut s, mut unwritten) = (mv::Shift::default(), 0);
        for y in 0..h {
            for x in 0..w {
                let got = byte(vram, OUT + at(x, y));
                unwritten += u32::from(got == 0);
                if x >= edge && x < w - edge && y >= edge && y < h - edge {
                    s.add(got, byte(vram, REF + at(x, y)));
                }
            }
        }
        (s, unwritten)
    }

    fn log_tally(name: &str, (s, unwritten): &(mv::Shift, u32)) {
        let (d, n) = s.commonest();
        let _ = write!(
            RunLog,
            "    {name}: out - reference is {d:+} for {n} of {} inside pixels; by difference",
            s.total()
        );
        for (k, &c) in s.by.iter().enumerate() {
            if c != 0 {
                let _ = write!(RunLog, " {:+}:{c}", k as i32 - 8);
            }
        }
        log!("; beyond 8: {}; never written: {unwritten}", s.beyond);
    }

    /// `n` bytes of a frame from pixel (`x`, `y`) of its luma.
    fn log_bytes(what: &str, vram: &[u8], base: usize, f: &Frame420, (x, y): (u32, u32), n: u32) {
        let _ = write!(RunLog, "    {what} row {y} from x {x}:");
        for k in 0..n {
            let _ = write!(
                RunLog,
                " {:02x}",
                byte(vram, base + (y * f.stride + x + k) as usize)
            );
        }
        log!();
    }

    /// S3 (ADR-0025): motion compensation with no residual. Sixteen
    /// macroblocks a frame, each predicted whole as the decoder sends a
    /// skipped one, with the case's flags and offsets.
    ///
    /// Reading the log. The gradient's luma is `16 + 2x + y`, its chroma
    /// rises (falls) 2 a pixel across, so the commonest "out - reference"
    /// IS the shift: luma +2 = one pixel across, +1 = half a pixel
    /// across or one down; chroma +2 (-2 in the second half) = one pixel.
    /// Case a must be +0 everywhere with nothing unwritten: the words,
    /// the planes' order and the vectors' zero are right. b-e then give
    /// the vector's units with and without bits 9-8; the noise cases'
    /// rows are for fitting the filter and its rounding offline (bit 6
    /// against none).
    fn s3(regs: &mut Mmio, vram: &mut [u8], f: &Frame420) -> Outcome {
        let job = mv::Decode {
            frame: *f,
            out: OUT,
            reference: REF,
        };
        let Ok(start) = mv::decode_start(&job, false, vram.len()) else {
            log!("S3: the frames were refused");
            return Outcome::Failed;
        };
        let (mut verdict, mut noisy_now) = (Outcome::Passed, None);
        for (name, flags, luma, chroma, noisy) in S3_CASES {
            rt::check_in();
            if noisy_now != Some(noisy) {
                draw_reference(vram, f, noisy);
                noisy_now = Some(noisy);
            }
            clear_out(vram, f);
            let mut win = decode_reset(regs);
            for (off, v) in start {
                write(regs, off, v);
            }
            let mut sent = win.send(regs, 0, &[mv::mc::SESSION]);
            for mb in 0..16 {
                sent = sent
                    && win.send(
                        regs,
                        0,
                        &mv::mc::predicted(mb % 4, mb / 4, flags, luma, chroma),
                    );
            }
            let done = if sent {
                end_frame(regs, &mut win)
            } else {
                None
            };
            let (intact, _) = guards(vram, OUT, f.bytes());
            log!(
                "S3 {name} (flags 0x{flags:x}, luma {luma:?}, chroma {chroma:?}): words sent {sent}; done {done:?} us; guards intact {intact}"
            );
            let planes = [
                tally(vram, f, 0, 8),
                tally(vram, f, 1, 4),
                tally(vram, f, 2, 4),
            ];
            log_tally("luma", &planes[0]);
            log_tally("chroma, first half", &planes[1]);
            log_tally("chroma, second half", &planes[2]);
            if noisy {
                for y in [19, 20, 21] {
                    log_bytes("reference", vram, REF, f, (15, y), 20);
                }
                log_bytes("out      ", vram, OUT, f, (16, 20), 16);
                log_bytes("out row 24", vram, OUT, f, (16, 24), 16);
                log_bytes("out row 25", vram, OUT, f, (16, 25), 16);
            } else {
                log_bytes("out", vram, OUT, f, (0, 0), 12);
                log_bytes("out", vram, OUT, f, (52, 63), 12);
            }
            let exact = planes
                .iter()
                .all(|(s, u)| s.commonest() == (0, s.total()) && *u == 0);
            if done.is_none() || !intact {
                verdict = Outcome::Failed;
                // Nothing after a frame that didn't finish says anything.
                break;
            }
            if name.starts_with("a:") && !exact {
                verdict = Outcome::Surprise;
            }
        }
        verdict
    }

    /// A second reference for S5's last case: a plain pattern, not the
    /// noise.
    const REF2: usize = 0x0046_0000;

    /// S5 (see [`super::S5`]). Sixteen macroblocks a frame over the noise
    /// reference; fifteen are predicted whole from their own place, and
    /// macroblock (1, 1) is the case's. Its 16 luma rows are logged for
    /// fitting offline, with the count of pixels elsewhere that are not
    /// the reference's.
    fn s5(regs: &mut Mmio, vram: &mut [u8], f: &Frame420) -> Outcome {
        use mv::mc::{
            SELECT, TWO, block, coefficient, position, residuals, scan, select, setup,
            setup_quarter, vector, vector2,
        };
        draw_reference(vram, f, true);
        for y in 0..f.height {
            for x in (0..f.width).step_by(4) {
                let w = u32::from_le_bytes(core::array::from_fn(|k| {
                    (40 + 3 * (x + k as u32) + 2 * y) as u8
                }));
                let _ = store32_volatile(vram, REF2 + (y * f.stride + x) as usize, w);
            }
        }
        cpu::drain_write_buffer();
        let job = mv::Decode {
            frame: *f,
            out: OUT,
            reference: REF,
        };
        let chroma: [u32; 8] = [
            setup(1, 0),
            SELECT,
            vector(16, 16),
            position(1, 1, true),
            setup(2, 0),
            SELECT,
            vector(16, 16),
            position(1, 1, true),
        ];
        let mut verdict = Outcome::Passed;
        for (i, (name, transform)) in super::S5_CASES.into_iter().enumerate() {
            rt::check_in();
            let Ok(start) = mv::decode_start(&job, transform, vram.len()) else {
                log!("S5: the frames were refused");
                return Outcome::Failed;
            };
            clear_out(vram, f);
            let mut win = decode_reset(regs);
            for (off, v) in start {
                write(regs, off, v);
            }
            if i == 12 {
                write(regs, 0x18, (REF2 / 8) as u32);
            }
            let mut sent = win.send(regs, 0, &[mv::mc::SESSION])
                && (!transform || win.send(regs, 1, &[scan(3)]));
            for mb in 0..16u32 {
                if mb != 5 {
                    sent = sent
                        && win.send(
                            regs,
                            0,
                            &mv::mc::predicted(mb % 4, mb / 4, 0, (0, 0), (0, 0)),
                        );
                    continue;
                }
                let own = [setup(0, 0), SELECT, vector(32, 32)];
                let place = position(1, 1, false);
                let two = |flags: u32, per: i32, marked: bool| {
                    [
                        setup(0, flags | TWO),
                        SELECT,
                        vector(per, per),
                        vector2(per + 2, per, marked),
                        place,
                    ]
                };
                let mut data = [0u32; 192];
                let mut n = 0;
                let mut put = |w: u32| {
                    data[n] = w;
                    n += 1;
                };
                sent = sent
                    && match i {
                        0 | 1 => {
                            put(coefficient(0, if i == 0 { 400 } else { -400 }, true));
                            for _ in 0..3 {
                                put(coefficient(0, 0, true));
                            }
                            win.send(regs, 0, &own)
                                && win.send(
                                    regs,
                                    0,
                                    &[
                                        block(0, 0, 0, false),
                                        block(8, 0, 0, false),
                                        block(0, 8, 0, false),
                                        block(8, 8, 0, false),
                                        place,
                                    ],
                                )
                        }
                        2 => {
                            put(coefficient(0, 400, true));
                            win.send(regs, 0, &own)
                                && win.send(regs, 0, &[block(8, 8, 0, false), place])
                        }
                        3 => {
                            for k in (0..64i16).step_by(2) {
                                put(residuals(k, k + 1));
                            }
                            win.send(regs, 0, &own)
                                && win.send(regs, 0, &[block(0, 0, 0, false), place])
                        }
                        4 => {
                            for b in 0..6i16 {
                                for k in (0..64i16).step_by(2) {
                                    let v = |k: i16| if b == 0 { 100 + k } else { 77 };
                                    put(residuals(v(k), v(k + 1)));
                                }
                            }
                            // Dell's intra residual header: bit 1 and bit 7.
                            let h = |x: u32, y: u32| block(x, y, 0, true) | 0x80;
                            win.send(
                                regs,
                                0,
                                &[
                                    setup(0, 0),
                                    h(0, 0),
                                    h(8, 0),
                                    h(0, 8),
                                    h(8, 8),
                                    place,
                                    setup(1, 0),
                                    h(0, 0),
                                    position(1, 1, true),
                                    setup(2, 0),
                                    h(0, 0),
                                    position(1, 1, true),
                                ],
                            )
                        }
                        5 | 12 => win.send(regs, 0, &two(0, 32, true)),
                        6 => win.send(regs, 0, &two(0, 32, false)),
                        7 => win.send(regs, 0, &two(mv::mc::QUARTER, 64, true)),
                        8 => win.send(regs, 0, &two(mv::mc::QUARTER, 64, false)),
                        9 => {
                            let v = [(2, 0), (0, 2), (-2, 0), (0, -2)];
                            let mut ok = true;
                            for (q, (vx, vy)) in v.into_iter().enumerate() {
                                let (right, lower) = (q & 1 != 0, q & 2 != 0);
                                ok = ok
                                    && win.send(
                                        regs,
                                        0,
                                        &[
                                            setup_quarter(0),
                                            select(right, lower),
                                            vector(
                                                32 + 16 * i32::from(right) + vx,
                                                32 + 16 * i32::from(lower) + vy,
                                            ),
                                        ],
                                    );
                            }
                            ok && win.send(regs, 0, &[place])
                        }
                        _ => {
                            let set = super::S5_COEFFICIENTS[i - 10];
                            // The word's bits 15-1 are the coefficient's
                            // place in scan order, not a run of zeros (run
                            // mved-0003: sent as runs, case l decoded as the
                            // places 0, 0, 6, 9, 44, the second 0 replacing
                            // the first, 64 of 64 pixels).
                            for (k, &(pos, level)) in set.iter().enumerate() {
                                put(coefficient(pos, level, k + 1 == set.len()));
                            }
                            for _ in 0..5 {
                                put(coefficient(0, 0, true));
                            }
                            win.send(regs, 0, &mv::mc::intra(1, 1))
                        }
                    };
                // The chroma planes of a predicted macroblock (the intra
                // cases sent theirs above).
                if !matches!(i, 4 | 10 | 11) {
                    sent = sent && win.send(regs, 0, &chroma);
                }
                sent = sent && win.send(regs, 1, &data[..n]);
            }
            let done = if sent {
                end_frame(regs, &mut win)
            } else {
                None
            };
            let (intact, _) = guards(vram, OUT, f.bytes());
            let mut leak = 0;
            for y in 0..f.height {
                for x in 0..f.width {
                    let inside = (16..32).contains(&x) && (16..32).contains(&y);
                    let at = (y * f.stride + x) as usize;
                    leak += u32::from(!inside && byte(vram, OUT + at) != byte(vram, REF + at));
                }
            }
            log!(
                "S5 {name} (transform {transform}): words sent {sent}; done {done:?} us; guards intact {intact}; {leak} luma pixels outside the macroblock are not the reference's; status 0x{:08x}",
                read(regs, reg::STATUS)
            );
            for y in 16..32 {
                log_bytes("out", vram, OUT, f, (16, y), 16);
            }
            if done.is_none() || !intact {
                // A case the chip did not finish says nothing of the next:
                // the reset before each case is the recovery.
                verdict = Outcome::Surprise;
            }
        }
        verdict
    }

    /// S7 (see [`super::S7`]; measured, not judged).
    fn s7(regs: &mut Mmio, vram: &mut [u8]) -> Outcome {
        const MINTENABLE: usize = 0x018;
        const DINTRS: usize = 0x2178;
        const DINTRE: usize = 0x217C;
        const GPDR2: usize = 0x014;
        const PIN85: u32 = 1 << 21;
        let frame = Frame420::new(64, 64).unwrap_or(Frame420 {
            width: 64,
            height: 64,
            stride: 256,
        });
        for off in (0..frame.bytes()).step_by(4) {
            let _ = store32_volatile(vram, SRC + off, mv::test_frame_word(&frame, off));
        }
        cpu::drain_write_buffer();
        let job = Convert {
            frame,
            src: SRC,
            dst: DST_YUY2,
            dst_stride: 128,
        };
        let Ok(words) = mv::convert_yuy2(&job, vram.len()) else {
            log!("S7: the conversion was refused");
            return Outcome::Failed;
        };
        let found = (regs.read32(MINTENABLE), regs.read32(DINTRE));
        log!(
            "S7: found MINTENABLE 0x{:08x} DINTRE 0x{:08x} DINTRS 0x{:08x}",
            found.0,
            found.1,
            regs.read32(DINTRS)
        );

        // (a) Status bit 15: where it sets and what clears it.
        let s0 = read(regs, reg::STATUS);
        let done = run_job(regs, &words);
        let s1 = read(regs, reg::STATUS);
        write(regs, reg::ACK, 0x8000);
        let s2 = read(regs, reg::STATUS);
        write(regs, reg::ACK, 0xFFFF_FFFF);
        let s3 = read(regs, reg::STATUS);
        for (off, v) in RESET_SEQUENCE {
            write(regs, off, v);
            rt::delay_us(10);
        }
        let s4 = read(regs, reg::STATUS);
        let again = run_job(regs, &words);
        let s5 = read(regs, reg::STATUS);
        log!(
            "S7a status 0x80: before 0x{s0:08x}; after a conversion ({done}) and its ack of bit 0 0x{s1:08x}; after ack 0x8000 0x{s2:08x}; after ack of every bit 0x{s3:08x}; after the reset 0x{s4:08x}; after a second conversion ({again}) and its ack 0x{s5:08x}"
        );

        // (b) The interrupt line. GPIO85 an input, both edges counted.
        let gpio = rt::take_gpio();
        let irq = gpio.map(|mut g| {
            let d = g.read32(GPDR2);
            g.write32(GPDR2, d & !PIN85);
            rt::take_gpio_irq(85, rt::Edge::Both)
        });
        let Some(mut line) = irq.flatten() else {
            log!("S7b GPIO85's interrupt unavailable: not run");
            return Outcome::Surprise;
        };
        let edges_in = |line: &mut rt::IrqLine, us: u32, regs: &mut Mmio, clear_display: bool| {
            let (mut edges, t0) = (0u32, rt::ticks());
            while us_since(t0) < us {
                if line.take() {
                    edges += 1;
                    if clear_display {
                        let s = regs.read32(DINTRS);
                        if s & 1 << 2 != 0 {
                            rp_drv_mbx_display::ack_events(regs, 1 << 2);
                        }
                    }
                    line.done();
                }
            }
            edges
        };
        regs.write32(DINTRE, 0);
        rp_drv_mbx_display::ack_events(regs, 0xF);
        for m in super::S7_ENABLES {
            rt::check_in();
            regs.write32(MINTENABLE, m);
            let _ = line.take();
            line.done();
            // Nothing enabled: the line should be still.
            let idle = edges_in(&mut line, 20_000, regs, false);
            // The display's frame event (VEVENT0), cleared at each edge.
            rp_drv_mbx_display::ack_events(regs, 1 << 2);
            regs.write32(DINTRE, 1 << 2);
            let display = edges_in(&mut line, 100_000, regs, true);
            regs.write32(DINTRE, 0);
            rp_drv_mbx_display::ack_events(regs, 0xF);
            let _ = line.take();
            line.done();
            // A conversion: started, left unacknowledged for 5 ms after
            // its done bit, then acknowledged.
            let before = read(regs, reg::STATUS);
            for &(off, v) in &words {
                write(regs, off, v);
            }
            let t0 = rt::ticks();
            let mut done_at = None;
            while us_since(t0) < LIMIT_US {
                if read(regs, reg::STATUS) & CONVERT_DONE != 0 {
                    done_at = Some(us_since(t0));
                    break;
                }
            }
            let held = edges_in(&mut line, 5_000, regs, false);
            let unacked = read(regs, reg::STATUS);
            write(regs, reg::ACK, CONVERT_DONE);
            let after = edges_in(&mut line, 5_000, regs, false);
            log!(
                "S7b MINTENABLE 0x{m:04x}: idle edges in 20 ms {idle}; display event enabled, edges in 100 ms {display}; conversion (status before 0x{before:08x}) done at {done_at:?} us, edges in the 5 ms it stayed set {held} (status 0x{unacked:08x}), in the 5 ms after its ack {after}"
            );
        }
        regs.write32(MINTENABLE, found.0);
        rp_drv_mbx_display::ack_events(regs, 0xF);
        regs.write32(DINTRE, found.1);
        log!(
            "S7: put back MINTENABLE 0x{:08x} DINTRE 0x{:08x}",
            regs.read32(MINTENABLE),
            regs.read32(DINTRE)
        );
        if done && again {
            Outcome::Passed
        } else {
            Outcome::Surprise
        }
    }

    /// S8 (see [`super::S8`]). *Stop rule:* one run; an act that sets
    /// bit 4 names its source; none: the bit is not set by a bus access
    /// this image can make, recorded with the list, and the lead closes.
    fn s8(regs: &mut Mmio, clk_on: u32) -> Outcome {
        const MINTENABLE: usize = 0x018;
        const MINTSTAT: usize = 0x01C;
        const SINTENABLE: usize = 0x020;
        const SINTSTAT: usize = 0x024;
        const SINTCLR: usize = 0x028;
        // The system block's address with no register that run H1 read
        // under RetroPane (it returned 0), and its neighbour: were the
        // block to ignore the address's bit 8, a write of 0 there would
        // land on `SINTCLR` and clear nothing.
        const HOLE: usize = 0x12C;
        const HOLE_W: usize = 0x128;
        let found = (regs.read32(MINTENABLE), regs.read32(SINTENABLE));
        log!(
            "S8: found SINTSTAT 0x{:08x} MINTSTAT 0x{:08x} MINTENABLE 0x{:08x} SINTENABLE 0x{:08x}",
            regs.read32(SINTSTAT),
            regs.read32(MINTSTAT),
            found.0,
            found.1
        );
        regs.write32(MINTENABLE, 0);
        regs.write32(SINTENABLE, 0);
        // Which bits exist.
        regs.write32(SINTCLR, 0xFFFF_FFFF);
        let cleared = regs.read32(SINTSTAT);
        regs.write32(SINTSTAT, 0xFFFF_FFFF);
        let ones = regs.read32(SINTSTAT);
        regs.write32(SINTCLR, 0xFFFF_FFFF);
        let again = regs.read32(SINTSTAT);
        regs.write32(SINTENABLE, 0xFFFF_FFFF);
        let enables = regs.read32(SINTENABLE);
        regs.write32(SINTENABLE, 0);
        log!(
            "S8 bits: SINTSTAT after SINTCLR of every bit 0x{cleared:08x}; after all ones written 0x{ones:08x}; cleared again 0x{again:08x}; SINTENABLE takes 0x{enables:08x}"
        );
        let bit4 = core::cell::Cell::new(false);
        // Bit 4 counts as set by an act only if it read clear before it.
        let was = core::cell::Cell::new(again);
        let after = |regs: &mut Mmio, what: &str, us: u32, value: u32| {
            let s = regs.read32(SINTSTAT);
            bit4.set(bit4.get() || s & !was.get() & 0x10 != 0);
            regs.write32(SINTCLR, 0xFFFF_FFFF);
            was.set(regs.read32(SINTSTAT));
            log!(
                "S8 {what}: took {us} us, read 0x{value:08x}; SINTSTAT 0x{s:08x}, after its clear 0x{:08x}",
                regs.read32(SINTSTAT)
            );
        };
        rt::delay_us(50_000);
        after(regs, "50 ms idle", 50_000, 0);
        let t0 = rt::ticks();
        let v = regs.read32(SINTENABLE);
        after(
            regs,
            "a read of a register that exists (SINTENABLE)",
            us_since(t0),
            v,
        );
        log!("S8 next: a read of the system block's 0x12c (no register)");
        let t0 = rt::ticks();
        let v = regs.read32(HOLE);
        after(regs, "a read of 0x12c", us_since(t0), v);
        let t0 = rt::ticks();
        let v = regs.read32(HOLE);
        after(regs, "a second read of 0x12c", us_since(t0), v);
        log!("S8 next: a write of 0 to the system block's 0x128 (no register)");
        let t0 = rt::ticks();
        regs.write32(HOLE_W, 0);
        after(regs, "a write of 0 to 0x128", us_since(t0), 0);
        // The decoder, its clock on: a register that exists, read and
        // written.
        let t0 = rt::ticks();
        let v = read(regs, reg::STATUS);
        after(
            regs,
            "a read of the decoder's status, clock on",
            us_since(t0),
            v,
        );
        let t0 = rt::ticks();
        write(regs, mv::dreg::REFERENCE2, 0);
        after(
            regs,
            "a write of the decoder's second reference, clock on",
            us_since(t0),
            0,
        );
        // The command window flooded: 1024 words with no look at its
        // room (a skipped macroblock's words, over and over).
        let _ = decode_reset(regs);
        let words = mv::mc::predicted(0, 0, 0, (0, 0), (0, 0));
        let t0 = rt::ticks();
        for k in 0..1024usize {
            regs.write32(mv::WINDOWS.start + 4 * (k & 0x1FF), words[k % words.len()]);
        }
        let us = us_since(t0);
        let fifo = read(regs, reg::FIFO);
        after(
            regs,
            "1024 command words sent with no look at the room (FIFO word read)",
            us,
            fifo,
        );
        let _ = decode_reset(regs);
        after(regs, "the decoder's reset after it", 0, 0);
        let verdict = if bit4.get() {
            log!("S8: bit 4 was set by an act above: the clock-off read is not needed, not run");
            Outcome::Passed
        } else {
            // Not known to return: last, its line in the log first.
            log!(
                "S8 next: the decoder's clock off, then a write and a read of its registers (if nothing follows this line, the read never returned)"
            );
            regs.write32(M24CLK, clk_on & !1);
            rt::delay_us(1_000);
            let t0 = rt::ticks();
            write(regs, mv::dreg::REFERENCE2, 0);
            after(
                regs,
                "a write of the decoder's second reference, clock off",
                us_since(t0),
                0,
            );
            let t0 = rt::ticks();
            let v = read(regs, reg::STATUS);
            after(
                regs,
                "a read of the decoder's status, clock off",
                us_since(t0),
                v,
            );
            regs.write32(M24CLK, clk_on);
            rt::delay_us(1_000);
            Outcome::Passed
        };
        regs.write32(SINTCLR, 0xFFFF_FFFF);
        regs.write32(SINTENABLE, found.1);
        regs.write32(MINTENABLE, found.0);
        log!(
            "S8 put back: SINTSTAT 0x{:08x} MINTENABLE 0x{:08x} SINTENABLE 0x{:08x}",
            regs.read32(SINTSTAT),
            regs.read32(MINTENABLE),
            regs.read32(SINTENABLE)
        );
        verdict
    }

    /// S6 (see [`super::S6`]). As S5's frame; macroblock (1, 1) is the
    /// case's, predicted from its own place. The log counts its 256 luma
    /// pixels that are reference 1's, reference 2's, the two's mean
    /// (rounded up) and 0. *Stop rule:* one run; no case showing
    /// reference 2 closes the lead (R611).
    fn s6(regs: &mut Mmio, vram: &mut [u8], f: &Frame420) -> Outcome {
        use mv::mc::{SELECT, position, setup, vector};
        draw_reference(vram, f, true);
        for y in 0..f.height {
            for x in (0..f.width).step_by(4) {
                let w = u32::from_le_bytes(core::array::from_fn(|k| {
                    (40 + 3 * (x + k as u32) + 2 * y) as u8
                }));
                let _ = store32_volatile(vram, REF2 + (y * f.stride + x) as usize, w);
            }
        }
        cpu::drain_write_buffer();
        let job = mv::Decode {
            frame: *f,
            out: OUT,
            reference: REF,
        };
        let chroma: [u32; 8] = [
            setup(1, 0),
            SELECT,
            vector(16, 16),
            position(1, 1, true),
            setup(2, 0),
            SELECT,
            vector(16, 16),
            position(1, 1, true),
        ];
        let fields = vector(32, 32) & 0x0FFF_FFFF;
        let (cases, n) = super::s6_cases();
        let mut verdict = Outcome::Passed;
        if super::S6_SECOND || super::S6_THIRD || super::S6_FOURTH || super::S6_FIFTH {
            // The second reference whole, chroma too.
            for off in (0..f.bytes()).step_by(4) {
                let (row, col) = (
                    (off / f.stride as usize) as u32,
                    (off % f.stride as usize) as u32,
                );
                let w = u32::from_le_bytes(core::array::from_fn(|k| {
                    (40 + 3 * (col + k as u32) + 2 * row) as u8
                }));
                let _ = store32_volatile(vram, REF2 + off, w);
            }
            cpu::drain_write_buffer();
            let fourth = super::S6_FOURTH_CASES;
            let third = super::S6_THIRD_CASES;
            let second = super::S6_SECOND_CASES;
            let fifth = super::S6_FIFTH_CASES;
            let list: &[super::S6Second] = if super::S6_FIFTH {
                &fifth
            } else if super::S6_FOURTH {
                &fourth
            } else if super::S6_THIRD {
                &third
            } else {
                &second
            };
            for &(name, flags, sel, a, b, in_chroma) in list {
                let group2 = (flags & super::S6_GROUP2 != 0).then_some(flags >> 16 & 0xFF);
                let raw = flags & super::S6_RAW != 0;
                let flags = flags & 0xFFFF;
                rt::check_in();
                let Ok(start) = mv::decode_start(&job, true, vram.len()) else {
                    return Outcome::Failed;
                };
                clear_out(vram, f);
                let mut win = decode_reset(regs);
                for (off, v) in start {
                    write(regs, off, v);
                }
                write(regs, 0x18, (REF2 / 8) as u32);
                let per = if flags & mv::mc::QUARTER != 0 { 64 } else { 32 };
                let set = if raw || flags & 0x3C != 0 {
                    flags
                } else {
                    setup(0, flags)
                };
                let word = |(top, dx, dy): (u32, i32, i32), at: i32| {
                    top << 28 | (vector(at + dx, at + dy) & 0x0FFF_FFFF)
                };
                let mut sent = win.send(regs, 0, &[mv::mc::SESSION]);
                for mb in 0..16u32 {
                    if mb != 5 {
                        sent = sent
                            && win.send(
                                regs,
                                0,
                                &mv::mc::predicted(mb % 4, mb / 4, 0, (0, 0), (0, 0)),
                            );
                        continue;
                    }
                    sent = sent && win.send(regs, 0, &[set, SELECT | sel, word(a, per)]);
                    if let Some(sel2) = group2 {
                        sent = sent && win.send(regs, 0, &[set, SELECT | sel2, word(b, per)]);
                    } else if b.0 != super::S6_NONE {
                        sent = sent && win.send(regs, 0, &[word(b, per)]);
                    }
                    sent = sent && win.send(regs, 0, &[position(1, 1, false)]);
                    if in_chroma {
                        for plane in 1..3 {
                            sent = sent
                                && win.send(
                                    regs,
                                    0,
                                    &[setup(plane, flags & 0x400), SELECT, word((a.0, 0, 0), 16)],
                                );
                            if b.0 != super::S6_NONE {
                                sent = sent && win.send(regs, 0, &[word((b.0, 0, 0), 16)]);
                            }
                            sent = sent && win.send(regs, 0, &[position(1, 1, true)]);
                        }
                    } else {
                        sent = sent && win.send(regs, 0, &chroma);
                    }
                }
                let done = if sent {
                    end_frame(regs, &mut win)
                } else {
                    None
                };
                let (intact, _) = guards(vram, OUT, f.bytes());
                let mut leak = 0;
                for y in 0..f.height {
                    for x in 0..f.width {
                        let inside = (16..32).contains(&x) && (16..32).contains(&y);
                        let at = (y * f.stride + x) as usize;
                        leak += u32::from(!inside && byte(vram, OUT + at) != byte(vram, REF + at));
                    }
                }
                log!(
                    "S6b {name}: sent {sent}; done {done:?} us; guards {intact}; {leak} luma pixels changed outside; status 0x{:08x}",
                    read(regs, reg::STATUS)
                );
                for y in 16..32 {
                    log_bytes("out", vram, OUT, f, (16, y), 16);
                }
                if leak != 0 {
                    // The rows with a change outside the macroblock (the
                    // run log holds 64 KB: whole frames would fill it).
                    for y in 0..f.height {
                        let changed = (0..f.width).any(|x| {
                            let inside = (16..32).contains(&x) && (16..32).contains(&y);
                            let at = (y * f.stride + x) as usize;
                            !inside && byte(vram, OUT + at) != byte(vram, REF + at)
                        });
                        if changed || !super::S6_FIFTH {
                            log_bytes("all", vram, OUT, f, (0, y), f.width);
                        }
                    }
                }
                if in_chroma {
                    // The chroma planes lie under the luma, side by side.
                    for y in f.height + 8..f.height + 16 {
                        log_bytes("chroma", vram, OUT, f, (0, y), f.width);
                        log_bytes(
                            "chroma plane 2",
                            vram,
                            OUT,
                            f,
                            (f.stride / 2, y),
                            f.width / 2,
                        );
                        log_bytes(
                            "chroma plane 2 reference 2",
                            vram,
                            REF2,
                            f,
                            (f.stride / 2, y),
                            f.width / 2,
                        );
                    }
                    for y in f.height + 8..f.height + 16 {
                        log_bytes("chroma reference 1", vram, REF, f, (0, y), f.width);
                    }
                }
                if done.is_none() || !intact {
                    verdict = Outcome::Surprise;
                }
            }
            return verdict;
        }
        for (i, &(set, sel, first, second)) in cases[..n].iter().enumerate() {
            rt::check_in();
            let Ok(start) = mv::decode_start(&job, true, vram.len()) else {
                log!("S6: the frames were refused");
                return Outcome::Failed;
            };
            clear_out(vram, f);
            let mut win = decode_reset(regs);
            for (off, v) in start {
                write(regs, off, v);
            }
            write(regs, 0x18, (REF2 / 8) as u32);
            let mut sent = win.send(regs, 0, &[mv::mc::SESSION]);
            for mb in 0..16u32 {
                if mb != 5 {
                    sent = sent
                        && win.send(
                            regs,
                            0,
                            &mv::mc::predicted(mb % 4, mb / 4, 0, (0, 0), (0, 0)),
                        );
                    continue;
                }
                sent = sent && win.send(regs, 0, &[set, sel, first << 28 | fields]);
                if second != super::S6_NONE {
                    sent = sent && win.send(regs, 0, &[second << 28 | fields]);
                }
                sent = sent
                    && win.send(regs, 0, &[position(1, 1, false)])
                    && win.send(regs, 0, &chroma);
            }
            let done = if sent {
                end_frame(regs, &mut win)
            } else {
                None
            };
            let (intact, _) = guards(vram, OUT, f.bytes());
            let (mut leak, mut one, mut two, mut mean, mut zero) = (0, 0, 0, 0, 0);
            for y in 0..f.height {
                for x in 0..f.width {
                    let at = (y * f.stride + x) as usize;
                    let (o, a, b) = (
                        u32::from(byte(vram, OUT + at)),
                        u32::from(byte(vram, REF + at)),
                        u32::from(byte(vram, REF2 + at)),
                    );
                    if (16..32).contains(&x) && (16..32).contains(&y) {
                        one += u32::from(o == a);
                        two += u32::from(o == b);
                        mean += u32::from(o == (a + b + 1) >> 1);
                        zero += u32::from(o == 0);
                    } else {
                        leak += u32::from(o != a);
                    }
                }
            }
            log!(
                "S6 {i}: set-up 0x{set:08x} select 0x{sel:08x} vectors {first:x} {second:x}: sent {sent}; done {done:?} us; guards {intact}; of 256: reference-1 {one}, reference-2 {two}, mean {mean}, zero {zero}; {leak} changed outside; status 0x{:08x}",
                read(regs, reg::STATUS)
            );
            log_bytes("out", vram, OUT, f, (16, 16), 16);
            if done.is_none() || !intact {
                verdict = Outcome::Surprise;
            }
        }
        // WMV9's smaller blocks as Dell's decoder sends them
        // (`0x1000FAA0`): the CPU's residuals with a size code in the
        // header, code 2 an 8 x 4 block, 1 a 4 x 8, 3 a 4 x 4, each
        // placed in 4-pixel steps; its residuals in rows of its own
        // width. Here the second half (or the last quarter) of block 0.
        for (code, x, y, count) in [(2u32, 0u32, 4u32, 32i16), (1, 4, 0, 32), (3, 4, 4, 16)] {
            rt::check_in();
            let Ok(start) = mv::decode_start(&job, false, vram.len()) else {
                return Outcome::Failed;
            };
            clear_out(vram, f);
            let mut win = decode_reset(regs);
            for (off, v) in start {
                write(regs, off, v);
            }
            let mut sent = win.send(regs, 0, &[mv::mc::SESSION]);
            for mb in 0..16u32 {
                if mb != 5 {
                    sent = sent
                        && win.send(
                            regs,
                            0,
                            &mv::mc::predicted(mb % 4, mb / 4, 0, (0, 0), (0, 0)),
                        );
                    continue;
                }
                let mut data = [0u32; 16];
                for (k, w) in data.iter_mut().enumerate().take(count as usize / 2) {
                    let k = 2 * k as i16;
                    *w = mv::mc::residuals(10 + k, 11 + k);
                }
                sent =
                    sent && win.send(
                        regs,
                        0,
                        &[
                            setup(0, 0),
                            SELECT,
                            vector(32, 32),
                            mv::mc::block(x, y, code, false),
                            position(1, 1, false),
                        ],
                    ) && win.send(regs, 0, &chroma)
                        && win.send(regs, 1, &data[..count as usize / 2]);
            }
            let done = if sent {
                end_frame(regs, &mut win)
            } else {
                None
            };
            let (intact, _) = guards(vram, OUT, f.bytes());
            log!(
                "S6 size {code} at ({x}, {y}), {count} residuals 10..: sent {sent}; done {done:?} us; guards {intact}; status 0x{:08x}",
                read(regs, reg::STATUS)
            );
            for row in 16..32 {
                log_bytes("out", vram, OUT, f, (16, row), 16);
            }
            if done.is_none() || !intact {
                verdict = Outcome::Surprise;
            }
        }
        verdict
    }

    /// S4 (ADR-0025): the chip's inverse scan and transform. Sixteen
    /// intra macroblocks a frame; every block gets one coefficient of
    /// level 0 except the first luma block of macroblock (1, 1), which
    /// gets the case's (after `run` zeros).
    ///
    /// Reading the log. Case a gives the value an empty intra block
    /// decodes to. b and c give the transform's gain: for a first
    /// coefficient of 400, MPEG's transform (IEEE 1180) gives +50, WMV9's
    /// integer one +56. The 8 x 8 blocks of d-m, fitted offline against
    /// each basis picture of each transform, give the scan orders and
    /// say which transform the chip has (so whether MPEG-4 and MPEG-2
    /// can use it).
    fn s4(regs: &mut Mmio, vram: &mut [u8], f: &Frame420) -> Outcome {
        let job = mv::Decode {
            frame: *f,
            out: OUT,
            reference: REF,
        };
        let Ok(start) = mv::decode_start(&job, true, vram.len()) else {
            log!("S4: the frames were refused");
            return Outcome::Failed;
        };
        let mut verdict = Outcome::Passed;
        for (name, scan, run, level) in S4_CASES {
            rt::check_in();
            clear_out(vram, f);
            let mut win = decode_reset(regs);
            for (off, v) in start {
                write(regs, off, v);
            }
            let mut sent =
                win.send(regs, 0, &[mv::mc::SESSION]) && win.send(regs, 1, &[mv::mc::scan(scan)]);
            for mb in 0..16u32 {
                let mut coefficients = [mv::mc::coefficient(0, 0, true); 6];
                if mb == 5 {
                    coefficients[0] = mv::mc::coefficient(run, level, true);
                }
                sent = sent
                    && win.send(regs, 0, &mv::mc::intra(mb % 4, mb / 4))
                    && win.send(regs, 1, &coefficients);
            }
            let done = if sent {
                end_frame(regs, &mut win)
            } else {
                None
            };
            let (intact, _) = guards(vram, OUT, f.bytes());
            // The value most of the frame holds, and the pixels outside
            // the measured block that differ from it.
            let base = byte(vram, OUT + (40 * f.stride + 40) as usize);
            let mut leak = 0;
            for y in 0..f.height {
                for x in 0..f.width {
                    let inside = (16..24).contains(&x) && (16..24).contains(&y);
                    leak +=
                        u32::from(!inside && byte(vram, OUT + (y * f.stride + x) as usize) != base);
                }
            }
            log!(
                "S4 {name} (scan {scan}, {run} zeros then {level}): words sent {sent}; done {done:?} us; guards intact {intact}; luma elsewhere 0x{base:02x} ({leak} pixels outside the block differ); chroma 0x{:02x} and 0x{:02x}",
                byte(vram, OUT + f.chroma() + (8 * f.stride + 8) as usize),
                byte(
                    vram,
                    OUT + f.chroma() + (8 * f.stride + f.stride / 2 + 8) as usize
                )
            );
            for y in 16..24 {
                log_bytes("block", vram, OUT, f, (16, y), 8);
            }
            if done.is_none() || !intact {
                verdict = Outcome::Failed;
                break;
            }
        }
        verdict
    }

    /// The steps, for the label (the rule: every program shows it is
    /// running and its step from the first moment).
    const STEPS: u32 = 4;

    /// Two lines in a dark band across the top of `screen` (the 16-bit
    /// screen the loader shows, inside the safe region: no scan-out from
    /// outside it while the decoder writes 2700G memory; or the 32-bit
    /// results screen), white text at 3x.
    fn label(vram: &mut [u8], screen: &Plane, lines: [&str; 2]) {
        const BAND: u32 = 60;
        const SCALE: u32 = 3;
        let bpp = screen.format.bytes() as u32;
        if !matches!(screen.format, PixelFormat::Rgb565 | PixelFormat::Argb8888)
            || screen.offset + screen.stride * BAND as usize > vram.len()
        {
            return;
        }
        let (bg, fg) = if bpp == 2 {
            (0x1082_1082, 0xFFFF_FFFF)
        } else {
            (0xFF10_1020, 0xFFFF_FFFF)
        };
        let at = |x: u32, y: u32| screen.offset + y as usize * screen.stride + (x * bpp) as usize;
        for y in 0..BAND {
            for x in (0..u32::from(screen.width)).step_by((4 / bpp) as usize) {
                let _ = store32_volatile(vram, at(x, y), bg);
            }
        }
        for (k, text) in lines.iter().enumerate() {
            let y0 = 6 + 28 * k as u32;
            for (i, ch) in text.chars().enumerate() {
                let x0 = 12 + i as u32 * (font::WIDTH as u32 + 1) * SCALE;
                if x0 + font::WIDTH as u32 * SCALE > u32::from(screen.width) {
                    break;
                }
                for (gy, &bits) in font::glyph(ch).iter().enumerate() {
                    for gx in 0..font::WIDTH as u32 {
                        if bits & (1 << (font::WIDTH as u32 - 1 - gx)) == 0 {
                            continue;
                        }
                        for dy in 0..SCALE {
                            let y = y0 + gy as u32 * SCALE + dy;
                            // Whole words: 3 pixels at 16 bits round to 4
                            // (an even x), at 32 bits 3 words.
                            let x = x0 + gx * SCALE;
                            if bpp == 2 {
                                let x = x & !1;
                                for w in 0..2 {
                                    let _ = store32_volatile(vram, at(x + 2 * w, y), fg);
                                }
                            } else {
                                for dx in 0..SCALE {
                                    let _ = store32_volatile(vram, at(x + dx, y), fg);
                                }
                            }
                        }
                    }
                }
            }
        }
        cpu::drain_write_buffer();
    }

    /// [`label`] with the step line: "STEP n OF 4: what".
    fn step_label(vram: &mut [u8], screen: &Plane, n: u32, what: &str) {
        let mut buf = [0u8; 40];
        let len = {
            let mut l = Line(&mut buf, 0);
            let _ = write!(l, "STEP {n} OF {STEPS}: {what}");
            l.1
        };
        let line = core::str::from_utf8(&buf[..len]).unwrap_or("STEP");
        label(vram, screen, ["RP-MVED: VIDEO DECODER", line]);
    }

    /// A formatting buffer on the stack.
    struct Line<'a>(&'a mut [u8], usize);

    impl Write for Line<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let n = s.len().min(self.0.len() - self.1);
            self.0[self.1..self.1 + n].copy_from_slice(&s.as_bytes()[..n]);
            self.1 += n;
            Ok(())
        }
    }

    fn draw(
        e: &mut Engine<Mmio>,
        vram: &mut [u8],
        stages: &[Outcome; 4],
        yuy2: bool,
        rgb3: Option<Rgb3>,
    ) {
        let w = rp_image::need(
            cmd::fill(
                Format::BPP32,
                TARGET,
                STRIDE,
                (0, 0, W as u16, H as u16),
                GREY,
            ),
            "a 2D rectangle",
        );
        if e.submit(&w).and_then(|()| e.finish(vram, 200_000)).is_err() {
            log!("the 2D clear didn't finish: the screen may show old pixels");
        }
        panel(vram, 36, 60, |_, x, y| {
            let (u, v) = ChromaOrder::UFirst.uv(x / 2);
            argb(mv::rgb601(mv::luma(x, y), u, v))
        });
        if yuy2 {
            panel(vram, 252, 60, yuy2_px);
        } else {
            panel(vram, 252, 60, |_, _, _| DARK);
        }
        match rgb3 {
            Some(h) => panel(vram, 36, 300, |m, x, y| {
                let at = DST_RGB3 + (y * 192 + x * 3) as usize;
                let b = [byte(m, at), byte(m, at + 1), byte(m, at + 2)];
                argb(if h.bgr { [b[2], b[1], b[0]] } else { b })
            }),
            None => panel(vram, 36, 300, |_, _, _| DARK),
        }
        for (k, s) in stages.iter().enumerate() {
            let x0 = 252 + 52 * k as u32;
            for y in 300..344 {
                for x in x0..x0 + 44 {
                    put(vram, x, y, s.colour());
                }
            }
        }
        cpu::drain_write_buffer();
    }

    fn main() -> ! {
        rt::init_mmu();
        let Some((regs, vram)) = rp_image::take_mbx() else {
            crash(format_args!("no 2700G"))
        };
        let mut display = Display::new(regs);
        let (screen, _) = display.adopt(vram.len());
        step_label(vram, &screen, 1, "CLOCK + ID");
        let regs = display.into_inner();
        let mut e = Engine::new(regs, FENCE, rt::ticks, 3_250);
        let _ = store32_volatile(vram, FENCE, 0);
        cpu::drain_write_buffer();
        log!("{MARKER}: the MVED1 video decoder, S0-S2 (ADR-0025, version {VERSION})");
        let mut stages = [Outcome::NotRun; 4];

        // S0: the clock on, then the three readable registers.
        rt::check_in();
        let clk0 = e.regs.read32(M24CLK);
        let clk = mv::m24clk_on(clk0);
        e.regs.write32(M24CLK, clk);
        rt::delay_us(1_000);
        let caps = read(&mut e.regs, reg::CAPS);
        let fifo = read(&mut e.regs, reg::FIFO);
        let status = read(&mut e.regs, reg::STATUS);
        stages[0] = idle(fifo, status);
        log!(
            "S0: M24CLK 0x{clk0:x} (WM idles at 0x2){}, set to 0x{clk:x} (reads 0x{:x}); caps 0xA0 = 0x{caps:08x}; FIFO 0x50 = 0x{fifo:08x}; status 0x80 = 0x{status:08x}: {}",
            if clk0 == 0x2 {
                ""
            } else {
                " - not as expected"
            },
            e.regs.read32(M24CLK),
            stages[0].name()
        );

        // S1: the reset; S0's surprise, if any, may clear here.
        rt::check_in();
        step_label(vram, &screen, 2, "RESET");
        for (off, v) in RESET_SEQUENCE {
            write(&mut e.regs, off, v);
            rt::delay_us(10);
        }
        let fifo = read(&mut e.regs, reg::FIFO);
        let status = read(&mut e.regs, reg::STATUS);
        stages[1] = idle(fifo, status);
        log!(
            "S1: reset; FIFO 0x{fifo:08x}; status 0x{status:08x}: {}",
            stages[1].name()
        );

        if super::S10 {
            let mut v = [Outcome::NotRun; 3];
            if stages[1].go_on() {
                v = s10::run(&mut e.regs, vram, |vram, what| {
                    label(vram, &screen, ["RP-MVED: FILMS", what]);
                });
            } else {
                log!("S1 didn't leave the unit idle: nothing tried");
            }
            label(vram, &screen, ["RP-MVED: DONE", "LOG ON THE CARD"]);
            log!(
                "{MARKER}: S0 {}, S1 {}, S10 drawn {}, exact {}, speed {}",
                stages[0].name(),
                stages[1].name(),
                v[0].name(),
                v[1].name(),
                v[2].name()
            );
            for (off, v) in RESET_SEQUENCE {
                write(&mut e.regs, off, v);
                rt::delay_us(10);
            }
            e.regs.write32(M24CLK, clk0);
            log!("put back: the unit reset, M24CLK 0x{clk0:x}");
            rp_image::finish()
        } else if super::S9 {
            let frame = Frame420::new(64, 64).unwrap_or(Frame420 {
                width: 64,
                height: 64,
                stride: 256,
            });
            let mut v = [Outcome::NotRun; 4];
            if stages[1].go_on() {
                log!("S9: what a whole decoder needs: arithmetic, edges, speed, the video plane");
                v = s9::run(&mut e.regs, vram, &frame, |vram, what| {
                    label(vram, &screen, ["RP-MVED: VIDEO DECODER", what]);
                });
            } else {
                log!("S1 didn't leave the unit idle: nothing tried");
            }
            label(vram, &screen, ["RP-MVED: DONE", "LOG ON THE CARD"]);
            log!(
                "{MARKER}: S0 {}, S1 {}, S9a transform {}, S9b edges {}, S9c speed {}, S9d plane {}",
                stages[0].name(),
                stages[1].name(),
                v[0].name(),
                v[1].name(),
                v[2].name(),
                v[3].name()
            );
            for (off, v) in RESET_SEQUENCE {
                write(&mut e.regs, off, v);
                rt::delay_us(10);
            }
            e.regs.write32(M24CLK, clk0);
            log!("put back: the unit reset, M24CLK 0x{clk0:x}");
            rp_image::finish()
        } else if super::S8 {
            let mut s8v = Outcome::NotRun;
            if stages[1].go_on() {
                label(
                    vram,
                    &screen,
                    ["RP-MVED: VIDEO DECODER", "STEP 1 OF 1: SYSTEM STATUS BITS"],
                );
                log!("S8: what sets the system interrupt status bits");
                s8v = s8(&mut e.regs, clk);
            } else {
                log!("S1 didn't leave the unit idle: nothing tried");
            }
            label(vram, &screen, ["RP-MVED: DONE", "LOG ON THE CARD"]);
            log!(
                "{MARKER}: S0 {}, S1 {}, S8 {} (measured, not judged: the rows above)",
                stages[0].name(),
                stages[1].name(),
                s8v.name()
            );
            for (off, v) in RESET_SEQUENCE {
                write(&mut e.regs, off, v);
                rt::delay_us(10);
            }
            e.regs.write32(M24CLK, clk0);
            log!("put back: the unit reset, M24CLK 0x{clk0:x}");
            rp_image::finish()
        } else if super::S7 {
            let mut s7v = Outcome::NotRun;
            if stages[1].go_on() {
                label(
                    vram,
                    &screen,
                    ["RP-MVED: VIDEO DECODER", "STEP 1 OF 1: INTERRUPT LINE"],
                );
                log!("S7: the unit's interrupt line and status bit 15");
                s7v = s7(&mut e.regs, vram);
            } else {
                log!("S1 didn't leave the unit idle: nothing tried");
            }
            label(vram, &screen, ["RP-MVED: DONE", "LOG ON THE CARD"]);
            log!(
                "{MARKER}: S0 {}, S1 {}, S7 {} (measured, not judged: the rows above)",
                stages[0].name(),
                stages[1].name(),
                s7v.name()
            );
            // Unattended: no conversions' picture, no button (run
            // mved-0008 went on into S2 and its button screen).
            for (off, v) in RESET_SEQUENCE {
                write(&mut e.regs, off, v);
                rt::delay_us(10);
            }
            e.regs.write32(M24CLK, clk0);
            log!("put back: the unit reset, M24CLK 0x{clk0:x}");
            rp_image::finish()
        } else if super::S6 {
            let frame = Frame420::new(64, 64).unwrap_or(Frame420 {
                width: 64,
                height: 64,
                stride: 256,
            });
            let mut s6v = Outcome::NotRun;
            if stages[1].go_on() {
                label(
                    vram,
                    &screen,
                    ["RP-MVED: VIDEO DECODER", "STEP 1 OF 1: REFERENCE 2"],
                );
                log!("S6: which command bit reads the second reference");
                s6v = s6(&mut e.regs, vram, &frame);
            } else {
                log!("S1 didn't leave the unit idle: no decode tried");
            }
            label(vram, &screen, ["RP-MVED: DONE", "LOG ON THE CARD"]);
            log!(
                "{MARKER}: S0 {}, S1 {}, S6 {} (measured, not judged: the rows above)",
                stages[0].name(),
                stages[1].name(),
                s6v.name()
            );
            if super::S6_FOURTH || super::S6_FIFTH {
                log!(
                    "S6: SINTSTAT 0x{:08x} at the run's end (read only)",
                    e.regs.read32(0x024)
                );
                // Unattended: no conversions' picture, no button.
                for (off, v) in RESET_SEQUENCE {
                    write(&mut e.regs, off, v);
                    rt::delay_us(10);
                }
                e.regs.write32(M24CLK, clk0);
                log!("put back: the unit reset, M24CLK 0x{clk0:x}");
                rp_image::finish()
            }
        } else if super::S5 {
            let frame = Frame420::new(64, 64).unwrap_or(Frame420 {
                width: 64,
                height: 64,
                stride: 256,
            });
            let mut s5v = Outcome::NotRun;
            if stages[1].go_on() {
                label(
                    vram,
                    &screen,
                    ["RP-MVED: VIDEO DECODER", "STEP 1 OF 1: MACROBLOCKS"],
                );
                log!("S5: predictions with residuals, two and four vectors, more coefficients");
                s5v = s5(&mut e.regs, vram, &frame);
            } else {
                log!("S1 didn't leave the unit idle: no decode tried");
            }
            label(vram, &screen, ["RP-MVED: DONE", "LOG ON THE CARD"]);
            log!(
                "{MARKER}: S0 {}, S1 {}, S5 {} (measured, not judged: the rows above)",
                stages[0].name(),
                stages[1].name(),
                s5v.name()
            );
        } else if DECODE {
            // S3 and S4, unattended: nothing to photograph, no button.
            let frame = Frame420::new(64, 64).unwrap_or(Frame420 {
                width: 64,
                height: 64,
                stride: 256,
            });
            let (mut s3v, mut s4v) = (Outcome::NotRun, Outcome::NotRun);
            if stages[1].go_on() {
                label(
                    vram,
                    &screen,
                    ["RP-MVED: VIDEO DECODER", "STEP 1 OF 2: PREDICTION"],
                );
                log!("S3: motion compensation, no residual (64 x 64, 16 macroblocks a frame)");
                s3v = s3(&mut e.regs, vram, &frame);
                rt::check_in();
                label(
                    vram,
                    &screen,
                    ["RP-MVED: VIDEO DECODER", "STEP 2 OF 2: TRANSFORM"],
                );
                log!("S4: the inverse scan and transform (intra blocks, one coefficient)");
                s4v = s4(&mut e.regs, vram, &frame);
            } else {
                log!("S1 didn't leave the unit idle: no decode tried");
            }
            label(vram, &screen, ["RP-MVED: DONE", "LOG ON THE CARD"]);
            log!(
                "{MARKER}: S0 {}, S1 {}, S3 {}, S4 {} (measured, not judged: the tallies and blocks above)",
                stages[0].name(),
                stages[1].name(),
                s3v.name(),
                s4v.name()
            );
            for (off, v) in RESET_SEQUENCE {
                write(&mut e.regs, off, v);
                rt::delay_us(10);
            }
            e.regs.write32(M24CLK, clk0);
            log!("put back: the unit reset, M24CLK 0x{clk0:x}");
            rp_image::finish()
        }

        // S2: the conversions, if the unit is idle after its reset.
        let mut rgb3 = None;
        if stages[1].go_on() {
            rt::check_in();
            step_label(vram, &screen, 3, "CONVERT TO YUY2");
            let frame = Frame420::new(64, 64).unwrap_or(Frame420 {
                width: 64,
                height: 64,
                stride: 256,
            });
            for off in (0..frame.bytes()).step_by(4) {
                let _ = store32_volatile(vram, SRC + off, mv::test_frame_word(&frame, off));
            }
            cpu::drain_write_buffer();
            let job = Convert {
                frame,
                src: SRC,
                dst: DST_YUY2,
                dst_stride: 128,
            };
            let order;
            (stages[2], order) = s2_yuy2(&mut e.regs, vram, &job);
            log!(
                "S2 YUY2: {} ({})",
                stages[2].name(),
                order.map_or("no chroma order matched", |o| o.name())
            );
            // Mode 3 only after a conversion that finished inside its guards.
            if stages[2] != Outcome::Failed {
                rt::check_in();
                step_label(vram, &screen, 4, "CONVERT TO RGB");
                let job = Convert {
                    dst: DST_RGB3,
                    dst_stride: 192,
                    ..job
                };
                let (s, h) = s2_rgb3(&mut e.regs, vram, &job);
                stages[3] = s;
                rgb3 = (s != Outcome::Failed).then_some(h);
                log!("S2 mode 3: {}", s.name());
            }
        } else {
            log!("S1 didn't leave the unit idle: no conversion tried");
        }

        draw(
            &mut e,
            vram,
            &stages,
            stages[2] != Outcome::Failed && stages[2] != Outcome::NotRun,
            rgb3,
        );
        let results = Plane {
            format: PixelFormat::Argb8888,
            width: W as u16,
            height: H as u16,
            offset: TARGET,
            stride: STRIDE,
        };
        label(
            vram,
            &results,
            ["RP-MVED: DONE (LOG ON CARD)", "PRESS ANY BUTTON TO END"],
        );
        let saved = show_target(&mut e.regs);
        let keypad = arm_keypad();
        let verdict = match (stages[2], stages[3]) {
            (Outcome::NotRun, _) => "not idle after the reset (see S0/S1)",
            (Outcome::Failed, _) => "the YUY2 conversion didn't finish cleanly",
            (_, Outcome::Failed) => "YUY2 converted, mode 3 didn't finish cleanly",
            (Outcome::Passed, Outcome::Passed) => "both conversions match a host reference",
            _ => "both conversions ran, with a surprise (see the log)",
        };
        log!(
            "{MARKER}: S0 {}, S1 {}, S2 YUY2 {}, mode 3 {}: {verdict} - shown until a button",
            stages[0].name(),
            stages[1].name(),
            stages[2].name(),
            stages[3].name()
        );
        if let Some(bus) = rt::take_ffuart() {
            let mut uart = PxaUart::new(bus);
            uart.init(115_200);
            let _ = writeln!(uart, "{MARKER}: {verdict}");
        }
        hold_until_button(keypad);
        for (off, v) in saved {
            e.regs.write32(off, v);
        }
        for (off, v) in RESET_SEQUENCE {
            write(&mut e.regs, off, v);
            rt::delay_us(10);
        }
        e.regs.write32(M24CLK, clk0);
        log!("put back: the unit reset, M24CLK 0x{clk0:x}");
        rp_image::finish()
    }

    /// Points the graphics plane at the 32 bpp target (opaque); returns the
    /// registers as found.
    fn show_target(regs: &mut Mmio) -> [(usize, u32); 5] {
        let plane = Plane {
            format: PixelFormat::Argb8888,
            width: W as u16,
            height: H as u16,
            offset: TARGET,
            stride: STRIDE,
        };
        let new = plane.registers();
        let saved = new.map(|(off, _)| (off, regs.read32(off)));
        let gamma = regs.read32(dreg::GSCTRL) & (1 << 26);
        for (off, v) in new {
            let v = match off {
                dreg::GSCTRL => v | gamma,
                dreg::GSCADR => Layer::SOLO.scadr(v),
                dreg::GBBASE => Layer::SOLO.bbase(v),
                _ => v,
            };
            regs.write32(off, v);
        }
        saved
    }

    /// The keypad, enabled with earlier activity discarded, before the
    /// verdict goes out (a press right after it must count).
    fn arm_keypad() -> Option<Keypad<Mmio>> {
        let kp = rt::take_keypad()?;
        let mut keypad = Keypad::new(kp);
        keypad.enable();
        keypad.acknowledge();
        Some(keypad)
    }

    /// Holds until a button is pressed and released (5 minutes at most),
    /// checking in with the loader.
    fn hold_until_button(keypad: Option<Keypad<Mmio>>) {
        let Some(mut keypad) = keypad else {
            return;
        };
        let t0 = rt::ticks();
        let mut seen = false;
        while us_since(t0) < 300_000_000 {
            rt::check_in();
            seen |= keypad.acknowledge();
            if seen && keypad.pressed() == Pressed::NONE {
                return;
            }
            rt::delay_us(20_000);
        }
        log!("no button in 5 minutes: returning");
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(test)]
mod tests {
    use super::{Outcome, conversion, idle};

    #[test]
    fn s6_asks_each_free_bit_once() {
        let (cases, n) = super::s6_cases();
        assert_eq!(n, 43);
        assert_eq!(
            cases[0],
            (0x28, 0x0800_0000, 0xC, super::S6_NONE),
            "the known form first"
        );
        for (i, a) in cases[..n].iter().enumerate() {
            assert!(!cases[..i].contains(a), "case {i} is asked twice");
            // Bits with a known job stay as the known form has them.
            assert_eq!(a.0 & 0x37F, 0x28);
            assert_eq!(a.1 & 0x50, 0);
        }
    }

    #[test]
    fn idle_needs_empty_fifos_and_no_status() {
        assert_eq!(idle(0, 0), Outcome::Passed);
        assert_eq!(idle(0x3F, 0x4), Outcome::Passed, "outside the fields");
        assert_eq!(idle(1 << 6, 0), Outcome::Surprise);
        assert_eq!(idle(0, 1), Outcome::Surprise);
        assert_eq!(idle(0, 2), Outcome::Surprise);
    }

    #[test]
    fn a_conversion_must_finish_inside_its_guards() {
        assert_eq!(conversion(true, true, true), Outcome::Passed);
        assert_eq!(conversion(true, true, false), Outcome::Surprise);
        assert_eq!(
            conversion(true, false, true),
            Outcome::Failed,
            "wrote outside"
        );
        assert_eq!(conversion(false, true, false), Outcome::Failed, "timed out");
    }

    #[test]
    fn only_a_pass_goes_on() {
        assert!(Outcome::Passed.go_on());
        for o in [Outcome::NotRun, Outcome::Surprise, Outcome::Failed] {
            assert!(!o.go_on());
        }
    }
}
