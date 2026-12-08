//! ADR-0040 step 7g6's second probe of the strip header's bit 17
//! (`-rpta17x`, with `-rpnochain`; docs/hw/2700g.md "Bit 17 read again"):
//! the one run that settles whether the 2700G's tile accelerator takes a
//! corner's words as fixed point.
//!
//! Iterate, don't imitate (rule 0). Dell's GLES and D3D drivers send every
//! corner as 16.16 words with header bit 17, and the first probe copied
//! just that (`-rpta17`, runs 143 and 145): a black screen, one layout a
//! run, judged by the owner's eye and an end picture. Read again, both
//! drivers also send the state block's bit 6 word as `0x80000010` with
//! those draws and 0 with their float draws; ours is always 0. So this
//! probe asks the chip every reading in one run, on the game's own frames:
//! each probed frame is fed twice, as it is (floats: the reference) and as
//! one [`FixedForm`], both rendered and the two pictures compared block by
//! block here, so a form's answer is a count in the log, not an
//! impression. Beyond Dell's layout it tries what Dell never used: more
//! fraction bits (12.20) and the depth words scaled up, either of which
//! would give 1/w the precision 16.16 lacks far away.
//!
//! The stop rule (written before the run): this run, once. If no form
//! with fixed-point words draws the floats' picture, bit 17 is closed as a
//! way to send fixed-point corners and the floats stay.

use core::fmt::Arguments;

use rp_drv_mbx3d::ta;
use rp_hal_mem::load32_volatile;
use rp_hal_pxa27x::{Mmio, cpu, rt};
use rp_port::gfx::{FIXED, FIXED_STATE, FixedForm, STATE, STATE2, send_runs};

use super::probe4f::feed_cpu;
use super::{CLOCK, Open, TA_LIMIT_US, W};

/// The forms, in the order tried: the known failure first (it proves the
/// compare sees a wrong picture), then Dell's exact words, then words no
/// driver sends (they may stall the TA: each such frame costs the feed's
/// limit and a core reset, and a form whose first two frames both fail is
/// left).
pub const FORMS: [FixedForm; 8] = [
    FixedForm {
        name: "bit 17 alone, 16.16 words (run 143's black screen: the compare's own check)",
        header: FIXED,
        state: None,
        frac: Some(16),
        depth_up: 0,
    },
    FixedForm {
        name: "Dell's: bit 17, the bit 6 word 0x80000010, 16.16 words",
        header: FIXED,
        state: Some(FIXED_STATE),
        frac: Some(16),
        depth_up: 0,
    },
    FixedForm {
        name: "Dell's with the depth words times 16",
        header: FIXED,
        state: Some(FIXED_STATE),
        frac: Some(16),
        depth_up: 4,
    },
    FixedForm {
        name: "the bit 6 word 0x80000010 alone, float words",
        header: 0,
        state: Some(FIXED_STATE),
        frac: None,
        depth_up: 0,
    },
    FixedForm {
        name: "bit 17 and the bit 6 word 0x80000010, float words",
        header: FIXED,
        state: Some(FIXED_STATE),
        frac: None,
        depth_up: 0,
    },
    FixedForm {
        name: "bit 17, the bit 6 word 0x80000000 (its top bit only), 16.16 words",
        header: FIXED,
        state: Some(0x8000_0000),
        frac: Some(16),
        depth_up: 0,
    },
    FixedForm {
        name: "bit 17, the bit 6 word 0x00000010 (its low field only), 16.16 words",
        header: FIXED,
        state: Some(0x0000_0010),
        frac: Some(16),
        depth_up: 0,
    },
    FixedForm {
        name: "bit 17, the bit 6 word 0x80000014, 12.20 words (is the low field the fraction bits?)",
        header: FIXED,
        state: Some(0x8000_0014),
        frac: Some(20),
        depth_up: 0,
    },
];

/// Frames each form is tried on.
const FRAMES: u32 = 6;
/// The probe waits for the game's steady frames: this many frames in, and
/// a frame of at least [`STRIPS`] strips (a view of the world, not a menu
/// or a loading screen).
const FROM: u32 = 300;
const STRIPS: u32 = 100;
/// The pictures are compared in blocks of this many pixels a side.
const BLOCK: u32 = 16;
const COLS: usize = (W / BLOCK) as usize;
const ROWS: usize = 40;
/// Two blocks are the same when each colour's sum is within one level a
/// pixel (fixed-point words round a corner by up to 1/65536 of a pixel and
/// 1/w by more: edges may move a pixel, the picture not).
const NEAR: u16 = (BLOCK * BLOCK) as u16;

/// A block's red, green and blue sums (5, 6 and 5 bits a pixel).
type Sums = [u16; 3];

/// The reference picture's blocks.
static CONTROL: rt::Global<[Sums; COLS * ROWS]> = rt::Global::new([[0; 3]; COLS * ROWS]);

/// One form's results.
#[derive(Clone, Copy, Default)]
struct Tally {
    frames: u32,
    /// The form's TA never said done (the core reset).
    stuck: u32,
    /// The form's render hung (the core reset).
    hung: u32,
    /// The reference itself failed: the frame not judged.
    no_control: u32,
    blocks: u32,
    same: u32,
    /// Blocks not black, in the form's picture and in the reference.
    lit: u32,
    lit_control: u32,
    /// The largest difference of any block's colour sum.
    worst: u16,
    ta_us: u32,
    ta_us_control: u32,
}

/// The probe's place in its run.
pub struct Ta17 {
    /// Probed frames so far, over all forms.
    n: u32,
    form: usize,
    tally: Tally,
}

impl Ta17 {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            n: 0,
            form: 0,
            tally: Tally {
                frames: 0,
                stuck: 0,
                hung: 0,
                no_control: 0,
                blocks: 0,
                same: 0,
                lit: 0,
                lit_control: 0,
                worst: 0,
                ta_us: 0,
                ta_us_control: 0,
            },
        }
    }

    /// Whether this frame (the screen's `frame`th, of `strips` strips) is
    /// the probe's.
    #[must_use]
    pub fn due(&self, frame: u32, strips: u32) -> bool {
        self.form < FORMS.len() && frame >= FROM && strips >= STRIPS
    }

    /// One probed frame: the floats' pass, then the form's, each rendered
    /// and read back. The form's picture (or, if it failed, the floats')
    /// stays on the screen.
    pub(super) fn frame(
        &mut self,
        o: &mut Open,
        regs: &mut Mmio,
        parts: &[&[u32]],
        bg: &[u32],
        log: fn(Arguments<'_>),
    ) {
        let form = &FORMS[self.form];
        if self.n == 0 {
            log(format_args!(
                "rp-ta17: the bit 17 probe starts: {} forms, {FRAMES} frames each, every frame drawn as floats then as the form, the pictures compared in {} blocks of {BLOCK} x {BLOCK} (the same: every colour within one level a pixel)",
                FORMS.len(),
                COLS * ROWS,
            ));
        }
        if self.tally.frames == 0 {
            // said before the form's first word, so the card has it if the
            // chip takes the form badly
            log(format_args!(
                "rp-ta17: form {} of {}: {}",
                self.form + 1,
                FORMS.len(),
                form.name
            ));
        }
        self.n += 1;
        let t = &mut self.tally;
        t.frames += 1;
        let height = o.lay.ta.height;
        let _ = o.wait_render(regs);
        // The reference.
        let fed = feed_cpu(o, regs, parts, bg);
        let mut lit_control = 0;
        let control = fed.done
            && picture(o, regs, height, |row, sums| {
                lit_control += sums.iter().filter(|s| **s != [0; 3]).count() as u32;
                CONTROL.with(|c| c[row * COLS..(row + 1) * COLS].copy_from_slice(sums));
            });
        if !control {
            t.no_control += 1;
            if !fed.done {
                o.recover(regs);
            }
            o.warm_owed = true;
        } else {
            // The form.
            let fed2 = feed_form(o, regs, parts, bg, form);
            if fed2.done {
                let (mut blocks, mut same, mut lit, mut worst) = (0, 0, 0, t.worst);
                let drawn = picture(o, regs, height, |row, sums| {
                    CONTROL.with(|c| {
                        for (a, b) in sums.iter().zip(&c[row * COLS..(row + 1) * COLS]) {
                            let d = (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
                            blocks += 1;
                            same += u32::from(d <= NEAR);
                            lit += u32::from(*a != [0; 3]);
                            worst = worst.max(d);
                        }
                    });
                });
                if drawn {
                    t.blocks += blocks;
                    t.same += same;
                    t.lit += lit;
                    t.lit_control += lit_control;
                    t.worst = worst;
                    t.ta_us += fed2.ta_us;
                    t.ta_us_control += fed.ta_us;
                } else {
                    t.hung += 1;
                    o.warm_owed = true;
                }
            } else {
                t.stuck += 1;
                o.recover(regs);
                o.warm_owed = true;
            }
        }
        let failing = t.frames == 2 && t.stuck + t.hung == 2;
        if t.frames == FRAMES || failing {
            let judged = t.frames - t.stuck - t.hung - t.no_control;
            log(format_args!(
                "rp-ta17: form {} ({}): {} frames, {judged} judged ({} the TA never finished, {} the render hung, {} without a reference){}; blocks the same {} of {}; not black {} against the floats' {}; the worst block {} of {} apart; the TA {} us against the floats' {}",
                self.form + 1,
                form.name,
                t.frames,
                t.stuck,
                t.hung,
                t.no_control,
                if failing {
                    ", left after two failures"
                } else {
                    ""
                },
                t.same,
                t.blocks,
                t.lit,
                t.lit_control,
                t.worst,
                63 * BLOCK * BLOCK,
                t.ta_us / judged.max(1),
                t.ta_us_control / judged.max(1),
            ));
            *t = Tally::default();
            self.form += 1;
            if self.form == FORMS.len() {
                log(format_args!(
                    "rp-ta17: the probe is over ({} frames): the frames after it are the game's own",
                    self.n
                ));
            }
        }
    }
}

/// The frame by the CPU as `form` sends it: each state block's bit 6 word,
/// each strip's and fan's header and corners rewritten; the background as
/// it always goes (floats, bit 6 word 0: Dell's own clear before its
/// fixed-point draws).
fn feed_form(
    o: &mut Open,
    regs: &mut Mmio,
    parts: &[&[u32]],
    bg: &[u32],
    form: &FixedForm,
) -> ta::Fed {
    let _ = ta::clear(o.vram, &o.lay.ta);
    cpu::drain_write_buffer();
    let mut feed = ta::Feed::start(regs, &o.ready, &o.lay.ta, CLOCK, TA_LIMIT_US);
    let _ = ta::draws(&[bg]).all(|i| feed.put(i));
    for words in parts {
        // (send_runs starts every part with one texture unit)
        let mut two = false;
        let mut prim = None;
        send_runs(
            words,
            &mut feed,
            |f, ws| {
                if let Some(h) = prim.take() {
                    let mut buf = [0u32; 64];
                    let mut k = 0;
                    for chunk in ws.chunks(buf.len()) {
                        for (to, &w) in buf.iter_mut().zip(chunk) {
                            *to = form.word(h, two, k, w);
                            k += 1;
                        }
                        if !f.put_words(&buf[..chunk.len()]) {
                            return false;
                        }
                    }
                    return true;
                }
                match ws {
                    [w] => {
                        prim = Some(*w);
                        f.put_words(&[form.header(*w)])
                    }
                    [w, ..] if (*w == STATE || *w == STATE2) && ws.len() <= 11 => {
                        two = *w == STATE2;
                        let mut block = [0u32; 11];
                        let n = ws.len();
                        block[..n].copy_from_slice(ws);
                        if let Some(s) = form.state {
                            block[n - 1] = s;
                        }
                        f.put_words(&block[..n])
                    }
                    _ => f.put_words(ws),
                }
            },
            |f| f.put(ta::Item::End),
        );
    }
    feed.finish()
}

/// The render started and waited for, then the picture's blocks summed,
/// a row of blocks at a time to `row_done`; false if the render hung (the
/// core then reset by `wait_render`).
fn picture(
    o: &mut Open,
    regs: &mut Mmio,
    height: u32,
    mut row_done: impl FnMut(usize, &[Sums; COLS]),
) -> bool {
    o.start_render(regs);
    if o.wait_render(regs).is_err() {
        return false;
    }
    for row in 0..((height / BLOCK) as usize).min(ROWS) {
        let mut sums = [[0u16; 3]; COLS];
        for y in 0..BLOCK {
            let line = ((row as u32 * BLOCK + y) * W * 2) as usize;
            for (col, block) in sums.iter_mut().enumerate() {
                for pair in 0..(BLOCK / 2) as usize {
                    let at = line + (col * (BLOCK / 2) as usize + pair) * 4;
                    let w = load32_volatile(o.vram, at).unwrap_or(0);
                    for p in [w & 0xFFFF, w >> 16] {
                        block[0] += (p >> 11) as u16;
                        block[1] += (p >> 5 & 63) as u16;
                        block[2] += (p & 31) as u16;
                    }
                }
            }
        }
        row_done(row, &sums);
    }
    true
}
