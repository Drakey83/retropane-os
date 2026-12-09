//! The screen through the 2700G (`rp_gfx_open`, `rp_gfx_frame`,
//! `rp_gfx_wait`, `rp_gfx_close` in `ports/include/retropane.h`;
//! docs/design/ref-rp.md step 3): the program hands a frame's words over
//! in one buffer and the port layer checks every one before any reaches
//! the tile accelerator.
//!
//! Iterate, don't imitate (rule 0). GL hands a driver hundreds of calls a
//! frame, a call a vertex, and trusts what it is given; a Windows Mobile
//! game on Dell's GLES writes the TA's window itself. Ours is one call a
//! frame whose words are the TA's own (no state machine in between), in a
//! form with one difference: a strip's word carries its corner count, so
//! the check knows where every primitive ends without a marker that a
//! vertex word could equal. Only the state block, the strip and the fan the
//! port layer knows pass, and only textures inside the program's own texture
//! memory: a wrong word stops the frame at the check instead of hanging
//! the chip (the TA hangs on words it does not take: audit C80, R288).

use rp_hal_cabi::{Errno, Gfx};

/// A state block's first word: the mask of the words after it (TSP, ISP,
/// texture unit 0's three words, the clip word, the bit 6 word), as P4's
/// textured draw and Dell's GLES send it (`ta_quads::TEXTURED_MASK`).
pub const STATE: u32 = 0x1000_0057;

/// R343: the screen's picture path's straight table (the picture as the
/// game made it), the owner's default look (M75, run 292) and the
/// daylight end (gamma 0.55): 17 points, `16 * i` in, out. The runner
/// writes step `level`'s table into the 2700G's gamma (`rp_gfx_look`);
/// LegacySync's PC player applies the same table to a recording's game
/// frames, so the video's picture is the screen's.
pub const LOOK_STRAIGHT: [u8; 17] = [
    0, 16, 32, 48, 64, 80, 96, 112, 128, 143, 159, 175, 191, 207, 223, 239, 255,
];
/// See [`LOOK_STRAIGHT`].
pub const LOOK_M75: [u8; 17] = [
    0, 26, 49, 69, 87, 104, 120, 135, 150, 164, 178, 192, 205, 218, 230, 243, 255,
];
const PICTURE_DAY: [u8; 17] = [
    0, 55, 81, 102, 119, 134, 149, 162, 174, 186, 197, 208, 218, 227, 237, 246, 255,
];
/// The path's steps (0 dark .. 8 bright) and its middle, the default.
pub const PICTURE_STEPS: u8 = 8;
/// See [`PICTURE_STEPS`].
pub const PICTURE_MID: u8 = 4;

/// Step `level`'s table: between the straight table and the default
/// look's below the middle, between the default look's and the daylight
/// one's above it.
#[must_use]
pub fn picture_table(level: u8) -> [u8; 17] {
    let level = level.min(PICTURE_STEPS);
    let (a, b, t) = if level <= PICTURE_MID {
        (&LOOK_STRAIGHT, &LOOK_M75, level)
    } else {
        (&LOOK_M75, &PICTURE_DAY, level - PICTURE_MID)
    };
    let (t, n) = (u32::from(t), u32::from(PICTURE_MID));
    core::array::from_fn(|i| ((u32::from(a[i]) * (n - t) + u32::from(b[i]) * t + n / 2) / n) as u8)
}

/// One 8-bit lane through a picture table, as the 2700G's scan-out does
/// (the fork's `gamma_lane`, `scanout::gamma`): linear between the points
/// at `16 * i`, truncated toward zero.
#[must_use]
pub fn picture_lane(t: &[u8; 17], v: u8) -> u8 {
    let (i, f) = (usize::from(v >> 4), i32::from(v & 15));
    let (lo, hi) = (i32::from(t[i]), i32::from(t[i + 1]));
    (lo + (hi - lo) * f / 16) as u8
}
/// Words after [`STATE`].
pub const STATE_WORDS: usize = 7;
/// A two-texture state block's first word (Half-Life kit 112, the world in
/// one pass: the texture times its lightmap on the 2700G's second texture
/// unit; ADR-0040, under ADR-0039): mask bit 3 adds texture unit 1's three
/// words after unit 0's, as Dell's GLES driver sends them (`0x2267868`).
/// The TSP word's bit 16 tells the TA the corners carry a second
/// coordinate pair (`rp-glesfeat` M). Corners of strips and fans after it
/// carry [`UNIT1_WORDS`] more words (u1, v1).
pub const STATE2: u32 = 0x1000_005F;
/// Words after [`STATE2`]: TSP, ISP, unit 0's TEX0-2, unit 1's TEX0-2, the
/// clip word, the bit 6 word.
pub const STATE2_WORDS: usize = 10;
/// The words a corner gains after a [`STATE2`] block.
pub const UNIT1_WORDS: usize = 2;
/// A strip of `n` corners: this, `| n`. The TA is sent the strip word
/// without the count.
pub const STRIP: u32 = 0x4000_0000;
/// A fan of `n` corners (the first corner shared by every triangle: the
/// TA's own fan, primitive word `0x5`, as Dell's GLES driver sends it;
/// docs/design/ref-rp.md step 4): this, `| n`. The TA is sent the fan word
/// without the count. Its corner counts are the strip's.
pub const FAN: u32 = 0x5000_0000;
/// The fewest and the most corners a strip may have (a face of the world
/// clipped by the near plane has at most its corners plus one: the emitter's
/// `RP_MAX_CORNERS` + 1).
pub const STRIP_CORNERS: (u32, u32) = (3, 255);
/// Words in a corner: x, y, z, 1/w, colour, u, v (the GLES driver's
/// textured vertex).
pub const CORNER_WORDS: usize = 7;
/// A strip's or fan's header bit 21 (ADR-0040 step 7g7, shown on the
/// X51v, run 144): its corners have no z word, [`CORNER_WORDS_NO_Z`]
/// words each (x, y, 1/w, colour, u, v), the depth taken from 1/w. Sent to
/// the TA with the header.
pub const NO_Z: u32 = 1 << 21;
/// Words in a corner of a [`NO_Z`] strip or fan.
pub const CORNER_WORDS_NO_Z: usize = 6;
/// A strip's or fan's header bits 19-18 (Half-Life kit 116, a probe): 1 or
/// 2, the TA asked to cull one winding (Dell's D3D driver sends `1`,
/// `0x40000`, on every strip; its GLES driver clears them and culls on the
/// CPU: `local/re/7g6-gles-findings.md`). 3 is refused. Sent to the TA
/// with the header.
pub const CULL: u32 = 3 << 18;

/// Whether `w` is a strip's or a fan's header (either corner layout,
/// float or fixed-point corners, a cull field of 0, 1 or 2).
#[must_use]
pub const fn is_prim(w: u32) -> bool {
    let k = w & !NO_Z & !CULL & !FIXED & 0xFFFF_FF00;
    (k == STRIP || k == FAN) && w & CULL != CULL
}

/// Words in each corner of the strip or fan whose header is `w`.
#[must_use]
pub const fn corner_words(w: u32) -> usize {
    if w & NO_Z != 0 {
        CORNER_WORDS_NO_Z
    } else {
        CORNER_WORDS
    }
}

/// Words in each corner of the strip or fan whose header is `w`, after a
/// [`STATE2`] block when `two`.
#[must_use]
pub const fn corner_words_in(w: u32, two: bool) -> usize {
    corner_words(w) + if two { UNIT1_WORDS } else { 0 }
}

/// A strip's or fan's header bit 17 (ADR-0040 step 7g6; **shown on the
/// X51v**, run port-runner-0002: docs/hw/2700g.md "Bit 17 answered"):
/// with the state block's bit 6 word [`FIXED_STATE`] the corners' words
/// are 16.16 fixed point, as Dell's GLES and D3D drivers send every such
/// draw. A program may send it (R607: Half-Life's emitter built with
/// `RETROPANE_XASH_TA17=1`); without the state word the picture is wrong
/// and nothing worse (the run's form 1: no TA left unfinished).
pub const FIXED: u32 = 1 << 17;
/// The state block's bit 6 word as both of Dell's drivers send it with
/// their fixed-point draws (GLES `0x225DF24`, D3D `0x20AEDE0`); their
/// float draws send 0, as every frame here does. Meaning unmeasured.
pub const FIXED_STATE: u32 = 0x8000_0010;

/// A float's bits as a fixed-point word with `frac` fraction bits: by
/// integers alone (the X51v has no FPU), rounded to nearest, saturated at
/// +-`0x7FFF_FFFF` (never `0x8000_0000`: Dell's D3D emitter replaces that
/// word, `0x20BC728`).
#[must_use]
pub const fn fixed_bits(w: u32, frac: u32) -> u32 {
    let e = ((w >> 23) & 0xFF) as i32;
    if e == 0 {
        return 0;
    }
    let m = (w & 0x007F_FFFF) | 0x0080_0000;
    // m x 2^(e - 150) is the value: times 2^frac
    let sh = e - 150 + frac as i32;
    let mag = if sh >= 8 {
        0x7FFF_FFFF
    } else if sh >= 0 {
        m << sh
    } else if sh >= -24 {
        let s = (-sh) as u32;
        (m + (1 << (s - 1))) >> s
    } else {
        0
    };
    if w >> 31 != 0 {
        mag.wrapping_neg()
    } else {
        mag
    }
}

/// One way of sending a frame's strips and fans as fixed-point words: a
/// candidate of the runner's bit 17 probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedForm {
    /// What the probe's log calls it.
    pub name: &'static str,
    /// Bits added to every strip's and fan's header ([`FIXED`] or 0).
    pub header: u32,
    /// Every state block's bit 6 word (its last), if replaced.
    pub state: Option<u32>,
    /// Fraction bits of the corners' words; `None` leaves them floats.
    pub frac: Option<u32>,
    /// More fraction bits for the depth words (z and 1/w), which then
    /// carry 2^`depth_up` times the value: every corner of the frame
    /// alike, so depth order and perspective (ratios) should not change.
    pub depth_up: u32,
}

impl FixedForm {
    /// The header `w` as sent.
    #[must_use]
    pub const fn header(&self, w: u32) -> u32 {
        w | self.header
    }

    /// Word `k` of the corners after the header `w` (`two`: after a
    /// [`STATE2`] block) as sent: x, y, the depth words, u, v as
    /// fixed-point words, the colour as it is.
    #[must_use]
    pub const fn word(&self, w: u32, two: bool, k: usize, word: u32) -> u32 {
        let Some(frac) = self.frac else {
            return word;
        };
        let colour = corner_words(w) - 3;
        let i = k % corner_words_in(w, two);
        if i == colour {
            word
        } else if i >= 2 && i < colour {
            fixed_bits(word, frac + self.depth_up)
        } else {
            fixed_bits(word, frac)
        }
    }
}

/// TEX0's texel formats a texture may have here, all 16 bits a texel
/// (`rp_drv_mbx3d::tex`: ARGB1555, RGB565, ARGB4444, RGB332).
const FORMATS_16: [u32; 4] = [0, 2, 4, 6];

/// TEX0's PVRTC 4 bpp format (run T13 on the X51v: drawn right; R425's
/// walls, compressed on the PC).
const FORMAT_PVRTC4: u32 = 28;

/// The fewest bytes a PVRTC level is counted at: 2 x 2 blocks of 8 bytes,
/// the least the chip's bilinear blend between blocks may read.
const PVRTC_FLOOR: u32 = 32;

/// The 2700G as the runner gives it to a program.
pub trait Screen {
    /// Takes the screen; what [`Gfx`] the program gets.
    ///
    /// # Errors
    /// Open already (`EBUSY`), or the chip would not set up (`EIO`).
    fn open(&mut self) -> Result<Gfx, Errno>;
    /// One checked frame's TA words ([`Piece`]s) drawn into the screen,
    /// in parts drawn in their order (each checked as a frame of its own:
    /// each starts with a state block).
    ///
    /// # Errors
    /// Not open (`EBADF`), the check refused a word (`EINVAL`: nothing of
    /// the frame drawn), or the chip did not finish (`EIO`).
    fn frame(&mut self, parts: &[&[u32]]) -> Result<(), Errno>;
    /// Waits until the last frame is drawn.
    ///
    /// # Errors
    /// Not open (`EBADF`), or the render did not finish (`EIO`).
    fn wait(&mut self) -> Result<(), Errno>;
    /// Gives the screen back.
    ///
    /// # Errors
    /// Not open (`EBADF`).
    fn close(&mut self) -> Result<(), Errno>;
    /// A look at work the chip does after [`Self::frame`] returned (a
    /// frame fed by DMA: its render started once the chip has taken it),
    /// never a wait: called from the program's clock reads, which a game
    /// makes many times a frame. Nothing by default.
    fn pump(&mut self) {}
    /// Nothing of a frame is in flight (no chain being fed, no render to
    /// start, no rebuild owed): the clock's reads may then pump less often
    /// (`SCREEN_IDLE_PUMP_US`, R437). False by default: pumped as ever.
    fn idle(&self) -> bool {
        false
    }
    /// Before the program writes texture memory itself (`rp_gfx_quiet`):
    /// false if the chip stopped answering (the write is skipped: the
    /// next frame says `ESTALE` and everything is placed again); with
    /// `hold`, the screen may first wait for a moment its chip takes such
    /// writes safely. A look that touches no chip register when the chip
    /// is lost. True by default.
    fn quiet(&mut self, _hold: bool) -> bool {
        true
    }
    /// The picture's brightness (`rp_gfx_look`): step `level` (0 to 8, 4
    /// the default) of this screen's path from dark to bright, at once.
    /// False by default (no such path).
    fn look(&mut self, _level: u8) -> bool {
        false
    }
}

/// One thing for the tile accelerator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// A word into the TA's window.
    Word(u32),
    /// The primitive ends (a `1` into the end window).
    End,
}

/// What the check counted in a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// State blocks.
    pub states: u32,
    /// Strips and fans.
    pub strips: u32,
    /// Corners.
    pub corners: u32,
}

/// Why a frame was refused: the word's place and what was wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The word's index in the frame.
    pub at: usize,
    /// What was wrong.
    pub why: Why,
}

/// See [`Refused`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Neither a state block, a strip nor a fan.
    Unknown,
    /// A strip or fan before any state block.
    NoState,
    /// A strip's or fan's corner count outside [`STRIP_CORNERS`].
    Corners,
    /// The frame ends inside a state block or a strip.
    Short,
    /// A texture not wholly inside the program's texture memory, or of a
    /// format not taken.
    Texture,
}

/// The bytes of the texture a state block names, and where it starts, from
/// its TEX0 and TEX1 words: `None` for a format not taken. The whole mip
/// chain is counted: TEX0 bits 12-9 are its highest level's index, each
/// level after the larger one (emulator.md "Mipmaps (version 25)"), a 16-bit
/// level its texels exactly (as ref_rp's chains are laid out), a PVRTC one at
/// least [`PVRTC_FLOOR`] bytes (R425: run 390a's chains of PVRTC
/// walls were refused whole frames, since only 16-bit was taken, and the
/// chains past a texture's base were never counted at all).
#[must_use]
pub fn texture(tex0: u32, tex1: u32) -> Option<(u32, u32)> {
    let format = (tex0 >> 13) & 0x1F;
    // bytes a texel as a fraction (16-bit 2/1, PVRTC 4 bpp 1/2) and the
    // fewest bytes a level
    let (num, den, floor) = if FORMATS_16.contains(&format) {
        (2u32, 1u32, 2u32)
    } else if format == FORMAT_PVRTC4 {
        (1, 2, PVRTC_FLOOR)
    } else {
        return None;
    };
    let (cu, cv) = ((tex0 >> 24) & 15, (tex0 >> 20) & 15);
    if cu > 8 || cv > 8 {
        return None;
    }
    let top = (tex0 >> 9) & 15;
    let mut bytes = 0u32;
    for k in 0..=top {
        let (w, h) = (((8u32 << cu) >> k).max(1), ((8u32 << cv) >> k).max(1));
        bytes += (w * h * num / den).max(floor);
    }
    Some(((tex1 & 0x01FF_FFFF) << 7, bytes))
}

/// Checks a frame's `words` against `g`'s texture memory: what is in it,
/// or the first word refused and why. Before [`send`]: a refused frame
/// gives the chip nothing.
///
/// # Errors
/// The first word refused, and why.
pub fn check(words: &[u32], g: &Gfx) -> Result<Counts, Refused> {
    walk(words, Some(g), |_| true)
}

/// A frame [`check`] took, as runs of words to `run` (a state block, a
/// strip's header, its corners) and each strip's end to `end`, in the
/// order [`send`] gives them word by word; either returning false stops it
/// (the chip stuck). What was sent. The feed writes a run in one tight
/// loop (run 39: the frame's words were costing ~100 ns each of software
/// on top of the bus's ~133).
pub fn send_runs<T>(
    words: &[u32],
    ctx: &mut T,
    mut run: impl FnMut(&mut T, &[u32]) -> bool,
    mut end: impl FnMut(&mut T) -> bool,
) -> Counts {
    let mut c = Counts::default();
    let mut at = 0;
    let mut two = false;
    while at < words.len() {
        let w = words[at];
        if w == STATE || w == STATE2 {
            let sw = if w == STATE2 {
                STATE2_WORDS
            } else {
                STATE_WORDS
            };
            let Some(block) = words.get(at..=at + sw) else {
                break;
            };
            two = w == STATE2;
            c.states += 1;
            if !run(ctx, block) {
                break;
            }
            at += 1 + sw;
        } else if is_prim(w) {
            let len = (w & 0xFF) as usize * corner_words_in(w, two);
            let Some(corners) = words.get(at + 1..=at + len) else {
                break;
            };
            c.strips += 1;
            c.corners += w & 0xFF;
            if !(run(ctx, &[w & 0xFFFF_FF00]) && run(ctx, corners) && end(ctx)) {
                break;
            }
            at += 1 + len;
        } else {
            break;
        }
    }
    c
}

/// A frame [`check`] took, as pieces to `put` in order; `put` returning
/// false stops it (the chip stuck). What was sent.
pub fn send(words: &[u32], put: impl FnMut(Piece) -> bool) -> Counts {
    walk(words, None, put).unwrap_or_default()
}

/// The frame's pieces to `put`; with `g`, every texture checked too.
fn walk(
    words: &[u32],
    g: Option<&Gfx>,
    mut put: impl FnMut(Piece) -> bool,
) -> Result<Counts, Refused> {
    let mut c = Counts::default();
    let mut at = 0;
    let mut stated = false;
    let mut two = false;
    let refuse = |at, why| Err(Refused { at, why });
    let inside = |start: u32, bytes: u32| {
        g.is_none_or(|g| {
            start >= g.tex_at
                && u64::from(start) + u64::from(bytes)
                    <= u64::from(g.tex_at) + u64::from(g.tex_bytes)
        })
    };
    while at < words.len() {
        let w = words[at];
        if w == STATE || w == STATE2 {
            let sw = if w == STATE2 {
                STATE2_WORDS
            } else {
                STATE_WORDS
            };
            let Some(block) = words.get(at + 1..=at + sw) else {
                return refuse(at, Why::Short);
            };
            match texture(block[2], block[3]) {
                Some((start, bytes)) if inside(start, bytes) => {}
                _ => return refuse(at, Why::Texture),
            }
            // unit 1's texture too, inside the program's memory as unit 0's
            if w == STATE2 {
                match texture(block[5], block[6]) {
                    Some((start, bytes)) if inside(start, bytes) => {}
                    _ => return refuse(at, Why::Texture),
                }
            }
            two = w == STATE2;
            stated = true;
            c.states += 1;
            if !(put(Piece::Word(w)) && block.iter().all(|&b| put(Piece::Word(b)))) {
                return Ok(c);
            }
            at += 1 + sw;
        } else if is_prim(w) {
            if !stated {
                return refuse(at, Why::NoState);
            }
            let n = w & 0xFF;
            if n < STRIP_CORNERS.0 || n > STRIP_CORNERS.1 {
                return refuse(at, Why::Corners);
            }
            let len = n as usize * corner_words_in(w, two);
            let Some(corners) = words.get(at + 1..=at + len) else {
                return refuse(at, Why::Short);
            };
            c.strips += 1;
            c.corners += n;
            if !(put(Piece::Word(w & 0xFFFF_FF00))
                && corners.iter().all(|&v| put(Piece::Word(v)))
                && put(Piece::End))
            {
                return Ok(c);
            }
            at += 1 + len;
        } else {
            return refuse(at, Why::Unknown);
        }
    }
    Ok(c)
}

/// R340: the 2700G's `SYSCFG` (the register block's first word): its
/// upper 24 bits are the host interface's time-out, how long the chip may
/// hold the PXA's bus (CS3: VLIO, paced by RDY) before it ends the cycle
/// itself. Windows Mobile leaves the word 0 on the X51v: no time-out, so a
/// wedged chip held the bus, and the whole device with it (the FIQ's run
/// limit included), until the watchdog reset it (free plays 273, 274).
/// Dell's driver writes `0xFFFFFF00` (SDRAM settings), Linux's mbxfb
/// `0xFFFFFF0C`; ours sets only the field, the low byte (Linux's drive
/// strength) as found, and puts the found word back at the close.
pub const SYSCFG: usize = 0x000;
/// [`SYSCFG`]'s time-out field at its longest (Dell's and Linux's):
/// measured on the X51v (run 280, 2026-11-20), one access to a wedged
/// chip ended after ~8.9 s at it (the chain's failure first seen 8.89 s
/// after its arm: the CPU held in one write, the 1 ms tick unable to run;
/// the frame froze 17 s over two such accesses before R344's rebuild):
/// ~530 ns a count of the field, if linear.
pub const SYSCFG_TIMEOUT_LONGEST: u32 = 0xFFFF_FF00;
/// Ours: field `0x010000`, ~35 ms by run 280's measure. Every access the
/// chip answers takes under a microsecond (the slowest status read under
/// DMA, 2 us in runs 279-280), and the longest wait it may hold the bus
/// for on purpose, a full TA FIFO, is bounded by a whole scene's TA time
/// (14 ms at the most in runs 279-280); so 35 ms ends only a wedge, two
/// hundred and fifty times sooner. Rule 0: Dell and Linux set the longest
/// because their drivers never meet a wedged chip mid-game.
pub const SYSCFG_TIMEOUT: u32 = 0x0100_0000;
const SYSCFG_FIELD: u32 = 0xFFFF_FF00;

/// [`SYSCFG`] with our time-out and the rest as `found`.
#[must_use]
pub const fn syscfg_timeout_on(found: u32) -> u32 {
    (found & !SYSCFG_FIELD) | SYSCFG_TIMEOUT
}

/// R340: a status read the chip answers takes well under a microsecond
/// (CS3's 17 clocks a beat, ~0.4 us with a DMA burst ahead of it); one that
/// took 100 us (the OS timer's 3.25 MHz ticks) was ended by the time-out,
/// not by the chip: the chip is wedged, and the read's word is not its
/// status.
pub const SLOW_READ_TICKS: u32 = 325;

/// Whether a status read that took `ticks` of the OS timer was ended by
/// the bus time-out (never taken as an answer; the waits' own limits
/// decide whether the chip hung).
#[must_use]
pub const fn bus_timed_out(ticks: u32) -> bool {
    ticks >= SLOW_READ_TICKS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R343/R620: the picture path's ends and middle are its three
    /// tables; a step between is between its neighbours at every point;
    /// a lane follows the scan-out's interpolation (the fork's
    /// `gamma_lane`: linear, truncated).
    #[test]
    fn the_picture_path_is_its_tables_at_the_ends_and_between_them_between() {
        assert_eq!(picture_table(0), LOOK_STRAIGHT);
        assert_eq!(picture_table(PICTURE_MID), LOOK_M75);
        assert_eq!(picture_table(PICTURE_STEPS), PICTURE_DAY);
        assert_eq!(
            picture_table(200),
            PICTURE_DAY,
            "a step past the end is the end"
        );
        for i in 0..17 {
            let (a, b, c) = (picture_table(2)[i], LOOK_STRAIGHT[i], LOOK_M75[i]);
            assert!(b.min(c) <= a && a <= b.max(c), "point {i}");
        }
        // straight below its 128 point: the lane is the value
        for v in 0..=128u8 {
            assert_eq!(picture_lane(&LOOK_STRAIGHT, v), v);
        }
        // M75 between its points 8 (150) and 9 (164): 4/16 of the way, truncated
        assert_eq!(picture_lane(&LOOK_M75, 132), 153);
        assert_eq!(picture_lane(&LOOK_M75, 255), 243 + (255 - 243) * 15 / 16);
    }

    /// The bit 17 probe's conversion against the float arithmetic it
    /// stands for: exact values, rounding both ways, both signs, zero,
    /// the smallest and largest that fit, saturation (never Dell's
    /// avoided `0x8000_0000`), infinities and denormals.
    #[test]
    fn fixed_bits_is_the_float_times_two_to_the_frac() {
        let f = |v: f32, q| fixed_bits(v.to_bits(), q) as i32;
        assert_eq!(f(1.0, 16), 0x1_0000);
        assert_eq!(f(-1.0, 16), -0x1_0000);
        assert_eq!(f(0.0, 16), 0);
        assert_eq!(f(-0.0, 16), 0);
        assert_eq!(f(479.5, 16), 479 * 65536 + 32768);
        assert_eq!(f(0.004, 16), 262);
        assert_eq!(f(0.027, 16), 1769);
        assert_eq!(f(0.027, 20), 28312);
        assert_eq!(f(1.0 / 65536.0, 16), 1);
        assert_eq!(f(0.5 / 65536.0, 16), 1);
        assert_eq!(f(0.49 / 65536.0, 16), 0);
        assert_eq!(f(-0.5 / 65536.0, 16), -1);
        assert_eq!(f(1.0e-30, 16), 0);
        assert_eq!(f(32767.0, 16), 0x7FFF_0000);
        assert_eq!(f(32768.0, 16), 0x7FFF_FFFF);
        assert_eq!(f(-32768.0, 16), -0x7FFF_FFFF);
        assert_eq!(f(f32::INFINITY, 16), 0x7FFF_FFFF);
        assert_eq!(f(f32::NEG_INFINITY, 16), -0x7FFF_FFFF);
        assert_eq!(fixed_bits(1, 16), 0, "a denormal");
        let mut x = 0x1234_5678u32;
        for _ in 0..20_000 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let v = (x as i32 >> 9) as f32 / 4096.0; // +-1024, 12 fraction bits
            for q in [8, 12, 16, 20] {
                let want = (f64::from(v) * f64::from(1u32 << q)).round() as i32;
                assert_eq!(f(v, q), want, "{v} at {q}");
            }
        }
    }

    /// The probe's forms rewrite only what they say: the colour never,
    /// the depth words (z and 1/w, or 1/w alone under [`NO_Z`]) by
    /// `depth_up` more bits, a second unit's u1, v1 too, and a form with
    /// no `frac` nothing.
    #[test]
    fn a_fixed_form_rewrites_every_word_but_the_colour() {
        let form = FixedForm {
            name: "t",
            header: FIXED,
            state: Some(FIXED_STATE),
            frac: Some(16),
            depth_up: 4,
        };
        let one = 1.0f32.to_bits();
        let colour = 0x3F80_0000; // a colour whose bits are 1.0's
        let seven = [one, one, one, one, colour, one, one, one, one];
        let got: Vec<u32> = (0..14)
            .map(|k| form.word(STRIP | 2, false, k, seven[k % 7]))
            .collect();
        let corner = [
            0x1_0000, 0x1_0000, 0x10_0000, 0x10_0000, colour, 0x1_0000, 0x1_0000,
        ];
        assert_eq!(got, [corner, corner].concat());
        let got: Vec<u32> = (0..6)
            .map(|k| {
                form.word(
                    STRIP | NO_Z | 1,
                    false,
                    k,
                    [one, one, one, colour, one, one][k],
                )
            })
            .collect();
        assert_eq!(
            got,
            [0x1_0000, 0x1_0000, 0x10_0000, colour, 0x1_0000, 0x1_0000]
        );
        let got: Vec<u32> = (0..9)
            .map(|k| form.word(FAN | 1, true, k, seven[k]))
            .collect();
        assert_eq!(got[4], colour);
        assert_eq!(got[5..], [0x1_0000; 4]);
        assert_eq!(form.header(STRIP | NO_Z), STRIP | NO_Z | FIXED);
        assert!(
            is_prim(form.header(STRIP)),
            "R607: a program may send bit 17"
        );
        assert!(is_prim(FAN | FIXED | NO_Z | 3) && !is_prim(STRIP | FIXED | CULL));
        assert_eq!(corner_words(STRIP | FIXED | NO_Z), CORNER_WORDS_NO_Z);
        let floats = FixedForm { frac: None, ..form };
        assert_eq!(floats.word(STRIP, false, 0, one), one);
    }

    /// R340's guard: the time-out on keeps the low byte, is ours (never
    /// the longest, run 280's 8.9 s an access), replaces any field found
    /// (Linux's after a rebuild), and is the same if set twice.
    #[test]
    fn syscfg_timeout_on_sets_the_field_only() {
        assert_eq!(syscfg_timeout_on(0), 0x0100_0000);
        assert_eq!(syscfg_timeout_on(0x0C), 0x0100_000C);
        assert_eq!(syscfg_timeout_on(0xFFFF_FF0C), 0x0100_000C);
        assert_eq!(syscfg_timeout_on(syscfg_timeout_on(0x0C)), 0x0100_000C);
        assert_eq!(syscfg_timeout_on(0x1234_56AB) & 0xFF, 0xAB);
        assert_ne!(SYSCFG_TIMEOUT, SYSCFG_TIMEOUT_LONGEST);
    }

    /// R340's guard: a read the chip answers is never a time-out (a
    /// microsecond, the slowest seen under DMA), one the time-out ended is
    /// (both directions, and the edge).
    #[test]
    fn a_slow_read_is_a_time_out() {
        assert!(!bus_timed_out(0));
        assert!(!bus_timed_out(4));
        assert!(!bus_timed_out(SLOW_READ_TICKS - 1));
        assert!(bus_timed_out(SLOW_READ_TICKS));
        assert!(bus_timed_out(u32::MAX));
    }

    /// R340's class guard: every read of the 3D core's status in the
    /// runner's 2700G code goes through its timed read (`status`), so no
    /// wait can take a word the bus time-out made up for an answer, and
    /// none waits on a chip that stopped answering.
    #[test]
    fn every_status_read_in_the_runner_is_timed() {
        for (name, text) in [
            ("gfx.rs", include_str!("../../runner/src/gfx.rs")),
            (
                "gfx/chain.rs",
                include_str!("../../runner/src/gfx/chain.rs"),
            ),
            (
                "gfx/probe4f.rs",
                include_str!("../../runner/src/gfx/probe4f.rs"),
            ),
        ] {
            let direct = text.matches("reg::STATUS)").count();
            let allowed = usize::from(name == "gfx.rs");
            assert_eq!(
                direct, allowed,
                "{name}: a status read outside the timed `status` (R340)"
            );
        }
    }

    const G: Gfx = Gfx {
        width: 480,
        height: 640,
        tex_at: 0x80_0000,
        tex_bytes: 0x70_0000,
        tex: core::ptr::null_mut(),
        screen: core::ptr::null(),
        flags: 0,
    };

    /// A state block naming a 512 x 512 RGB565 page at `addr`.
    fn state(addr: u32) -> [u32; 8] {
        let tex0 = 0xA000_0000 | 6 << 24 | 6 << 20 | 2 << 13;
        [
            STATE,
            0x2222_0C00,
            0,
            tex0,
            0x0E00_0000 | addr >> 7,
            0x8608_6610,
            0,
            0,
        ]
    }

    #[test]
    fn a_cull_field_of_one_or_two_is_sent_with_the_header_and_three_refused() {
        for c in [1u32, 2] {
            let mut words = state(G.tex_at).to_vec();
            words.push(FAN | NO_Z | c << 18 | 3);
            words.extend(0..3 * CORNER_WORDS_NO_Z as u32);
            let (r, out) = run(&words);
            let n = r.expect("accepted");
            assert_eq!((n.strips, n.corners), (1, 3));
            assert_eq!(out[8], Piece::Word(FAN | NO_Z | c << 18));
        }
        let mut words = state(G.tex_at).to_vec();
        words.push(STRIP | CULL | 3);
        words.extend(0..3 * CORNER_WORDS as u32);
        assert!(run(&words).0.is_err(), "a cull field of 3 is no header");
    }

    #[test]
    fn a_strip_without_z_words_has_six_word_corners_and_keeps_its_bit() {
        let mut words = state(G.tex_at).to_vec();
        words.push(STRIP | NO_Z | 3);
        words.extend(0..3 * CORNER_WORDS_NO_Z as u32);
        words.extend(strip(3, 100));
        let (r, out) = run(&words);
        let c = r.expect("accepted");
        assert_eq!((c.strips, c.corners), (2, 6));
        assert_eq!(out[8], Piece::Word(STRIP | NO_Z));
        assert_eq!(out[9 + 3 * CORNER_WORDS_NO_Z], Piece::End);
        assert_eq!(out[10 + 3 * CORNER_WORDS_NO_Z], Piece::Word(STRIP));
        let mut runs = Vec::new();
        send_runs(
            &words,
            &mut runs,
            |r, ws| {
                r.push(ws.to_vec());
                true
            },
            |_| true,
        );
        assert_eq!(runs[1], vec![STRIP | NO_Z]);
        assert_eq!(runs[2].len(), 3 * CORNER_WORDS_NO_Z);
    }

    fn strip(n: u32, first: u32) -> Vec<u32> {
        let mut v = vec![STRIP | n];
        v.extend((0..n * CORNER_WORDS as u32).map(|k| first + k));
        v
    }

    fn run(words: &[u32]) -> (Result<Counts, Refused>, Vec<Piece>) {
        let mut out = Vec::new();
        let r = check(words, &G);
        if r.is_ok() {
            let sent = send(words, |p| {
                out.push(p);
                true
            });
            assert_eq!(Ok(sent), r);
            // The runs give the same words and ends in the same order.
            let mut runs: Vec<Piece> = Vec::new();
            let counted = send_runs(
                words,
                &mut runs,
                |o, ws| {
                    o.extend(ws.iter().map(|&w| Piece::Word(w)));
                    true
                },
                |o| {
                    o.push(Piece::End);
                    true
                },
            );
            assert_eq!(Ok(counted), r);
            assert_eq!(runs, out);
        }
        (r, out)
    }

    #[test]
    fn a_two_texture_block_takes_nine_word_corners_and_checks_both_textures() {
        let mut b = vec![STATE2, 0x2225_0C00, 0xE000_0000];
        b.extend_from_slice(&state(G.tex_at)[3..6]);
        b.extend_from_slice(&state(G.tex_at + 0x1000)[3..6]);
        b.extend_from_slice(&[0, 0]);
        let mut f = b.clone();
        f.push(STRIP | 3);
        f.extend((0..27).map(|k| k as u32));
        let (r, _) = run(&f);
        assert_eq!(r.map(|c| (c.states, c.strips, c.corners)), Ok((1, 1, 3)));
        // 7-word corners after it are short by six words: refused
        let mut short = b.clone();
        short.push(STRIP | 3);
        short.extend((0..21).map(|k| k as u32));
        assert!(run(&short).0.is_err());
        // unit 1's texture outside the program's memory: refused
        let mut out = b;
        out[6] = state(G.tex_at + G.tex_bytes)[3];
        out[7] = state(G.tex_at + G.tex_bytes)[4];
        out.push(STRIP | 3);
        out.extend((0..27).map(|k| k as u32));
        assert!(run(&out).0.is_err());
    }

    #[test]
    fn a_frame_goes_through_word_for_word_each_strip_ended() {
        let mut f = state(0x80_0000).to_vec();
        f.extend(strip(4, 100));
        f.extend(strip(3, 0xF000_0000));
        let (r, out) = run(&f);
        assert_eq!(
            r,
            Ok(Counts {
                states: 1,
                strips: 2,
                corners: 7
            })
        );
        let mut want: Vec<Piece> = state(0x80_0000).iter().map(|&w| Piece::Word(w)).collect();
        want.push(Piece::Word(STRIP));
        want.extend((0..28).map(|k| Piece::Word(100 + k)));
        want.push(Piece::End);
        want.push(Piece::Word(STRIP));
        // A corner word equal to the TA's own end word is a word like any
        // other: the count, not a marker, ends the strip.
        want.extend((0..21).map(|k| Piece::Word(0xF000_0000 + k)));
        want.push(Piece::End);
        assert_eq!(out, want);
    }

    #[test]
    fn a_fan_goes_through_as_the_ta_s_fan_word() {
        let mut f = state(0x80_0000).to_vec();
        f.push(FAN | 5);
        f.extend((0..35).map(|k| 200 + k));
        f.extend(strip(3, 0));
        let (r, out) = run(&f);
        assert_eq!(
            r,
            Ok(Counts {
                states: 1,
                strips: 2,
                corners: 8
            })
        );
        assert_eq!(out[8], Piece::Word(FAN));
        assert_eq!(out[9], Piece::Word(200));
        assert_eq!(out[43], Piece::Word(234));
        assert_eq!(out[44], Piece::End);
        assert_eq!(out[45], Piece::Word(STRIP));
        // A fan's corner counts are the strip's.
        let mut g = state(0x80_0000).to_vec();
        g.push(FAN | 2);
        g.extend(0..14);
        assert_eq!(
            run(&g).0,
            Err(Refused {
                at: 8,
                why: Why::Corners
            })
        );
    }

    #[test]
    fn an_empty_frame_is_taken() {
        assert_eq!(run(&[]), (Ok(Counts::default()), vec![]));
    }

    #[test]
    fn a_refused_frame_is_named_by_its_first_wrong_word() {
        let cases: [(Vec<u32>, usize, Why); 7] = [
            (strip(3, 0), 0, Why::NoState),
            (
                [state(0x80_0000).to_vec(), vec![0x7000_0003]].concat(),
                8,
                Why::Unknown,
            ),
            (
                [state(0x80_0000).to_vec(), strip(2, 0)].concat(),
                8,
                Why::Corners,
            ),
            (
                [state(0x80_0000).to_vec(), strip(4, 0)[..20].to_vec()].concat(),
                8,
                Why::Short,
            ),
            (state(0x80_0000)[..5].to_vec(), 0, Why::Short),
            // Below the texture memory, and running past its end.
            (state(0x7F_FF80).to_vec(), 0, Why::Texture),
            (state(0xE8_0000 + 0x80).to_vec(), 0, Why::Texture),
        ];
        for (f, at, why) in cases {
            let (r, out) = run(&f);
            assert_eq!(r, Err(Refused { at, why }), "{f:x?}");
            assert!(out.is_empty(), "{f:x?}");
        }
        // The last page that fits is taken.
        assert!(run(&state(0xE8_0000)).0.is_ok());
    }

    #[test]
    fn a_texture_s_bytes_follow_its_size_codes_and_format() {
        let t0 = |cu: u32, cv: u32, f: u32| 0xA000_0000 | cu << 24 | cv << 20 | f << 13;
        assert_eq!(texture(t0(0, 0, 2), 0x0E00_0001), Some((0x80, 128)));
        assert_eq!(texture(t0(6, 6, 2), 0), Some((0, 512 * 512 * 2)));
        assert_eq!(texture(t0(7, 3, 4), 0), Some((0, 1024 * 64 * 2)));
        // 32-bit and PVRTC 2 bpp texels are not taken, nor a side past
        // 2,048.
        assert_eq!(texture(t0(3, 3, 12), 0), None);
        assert_eq!(texture(t0(3, 3, 16), 0), None);
        assert_eq!(texture(t0(9, 3, 2), 0), None);
        // PVRTC 4 bpp: half a byte a texel (R425's walls, run 390a).
        assert_eq!(texture(t0(4, 4, 28), 0), Some((0, 128 * 128 / 2)));
        assert_eq!(texture(t0(0, 0, 28), 0), Some((0, 32)));
    }

    #[test]
    fn a_mip_chain_is_counted_whole() {
        let t0 = |cu: u32, cv: u32, f: u32, top: u32| {
            0xA000_0000 | cu << 24 | cv << 20 | f << 13 | top << 9
        };
        // R425's 128 x 128 PVRTC wall down to 8 x 8: 5 levels, as pack.py writes
        assert_eq!(
            texture(t0(4, 4, 28, 4), 0),
            Some((0, 8192 + 2048 + 512 + 128 + 32))
        );
        // a 16-bit 64 x 32 chain to 1 x 1: every level's texels exactly
        let mut want = 0;
        for k in 0..=6u32 {
            want += (64u32 >> k).max(1) * (32u32 >> k).max(1) * 2;
        }
        assert_eq!(texture(t0(3, 2, 2, 6), 0), Some((0, want)));
        // the highest index past the sides is still bounded, never wraps
        assert!(texture(t0(8, 8, 2, 15), 0).unwrap().1 < 2_048 * 2_048 * 2 * 2);
    }

    #[test]
    fn a_stuck_chip_stops_the_feed() {
        let mut f = state(0x80_0000).to_vec();
        f.extend(strip(3, 0));
        let mut n = 0;
        assert!(check(&f, &G).is_ok());
        let sent = send(&f, |_| {
            n += 1;
            n < 5
        });
        assert_eq!(n, 5);
        assert_eq!(sent.states, 1);
    }
}
