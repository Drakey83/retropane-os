//! SILK, Opus' speech layer (RFC 6716 4.2): voice notes, podcasts and
//! low-rate music, at 8, 12 or 16 kHz inside, 10 or 20 ms a frame, mono or
//! mid-side stereo, resampled to 48 kHz to sit beside CELT (alone, or under
//! CELT's upper bands in a hybrid frame).
//!
//! What the standard fixes is kept exactly: every symbol and its table
//! (`silk_tables.rs`, each found in libopus' build), the gains, the NLSF
//! dequantization, stabilization and interpolation, NLSF to LPC with its
//! range and gain limits (the RFC asks for bit-exact here: an encoder's LPC
//! and the decoder's must not drift apart). The reconstruction the RFC
//! leaves free (LTP and LPC synthesis, stereo unmixing, the resampler) is
//! libopus' fixed point, so a stream plays as libopus plays it.
//!
//! No allocation: each channel's history (the last 20 ms out, the LPC
//! filter's state, the last NLSFs, the resampler's) lives in the arena
//! after the packet; a frame's working buffers borrow CELT's, idle while
//! SILK runs.

use crate::celt::at;
use crate::range::{Range, ilog};
use crate::silk_tables::*;

mod plc;

// One channel's history in the arena, from its base.
const OUT_BUF: usize = 0; // 480: the last ltp_mem samples out (and this frame's first half)
const SLPC: usize = 480; // 16: the LPC filter's last outputs, Q14
const PREV_NLSF: usize = 496; // 16
const S_IIR: usize = 512; // 6: the resampler's all-pass sections
const S_FIR: usize = 518; // 8: its FIR's last inputs
const DELAY: usize = 526; // 16: its input delay
const EXC: usize = 542; // 320: the last frame's excitation, Q14 (concealment)
const CNG_EXC: usize = 862; // 320: quiet frames' excitation (comfort noise)
/// Words one channel keeps.
pub const CH_WORDS: usize = 1182;
/// Words SILK keeps.
pub const WORDS: usize = 2 * CH_WORDS;

// A frame's work, in CELT's buffers.
const W_PULSES: usize = at::ZA; // 320
const W_SLTP: usize = at::X; // 640: the rewhitened history
const W_SLTP_Q15: usize = at::X + 640; // 640
const W_EXC: usize = at::X + 1280; // 320
const W_PRES: usize = at::X + 1600; // 80
const W_TMP: usize = at::NORM; // 2 x 322: each channel's frame after two history samples
const W_UP2: usize = at::ZB; // 2 x 160 + 8

const MAX_ORDER: usize = 16;

/// How a frame's first gain and lag are coded (RFC 4.2.7.4, 4.2.7.6).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cond {
    Independent,
    IndependentNoLtpScale,
    Conditional,
}

/// The resampler to 48 kHz (libopus' IIR then FIR: up by two through
/// three all-pass sections, then a 12-phase, 8-tap interpolator).
#[derive(Clone, Copy)]
struct Resampler {
    fs_in: usize,
    delay: usize,
    inv_ratio: i32,
}

/// One channel's decoder state.
#[derive(Clone, Copy)]
struct Chan {
    fs_khz: usize,
    nb_subfr: usize,
    subfr: usize,
    frame: usize,
    ltp_mem: usize,
    order: usize,
    first: bool,
    lag_prev: i32,
    last_gain: i32,
    prev_type: u8,
    prev_gain: i32,
    ec_prev_type: u8,
    ec_prev_lag: i32,
    vad: [bool; 3],
    lbrr: [bool; 3],
    decoded: usize,
    rs: Resampler,
    /// Frames concealed since the last good one, and the concealment's and
    /// comfort noise's state.
    loss: i32,
    plc: plc::Plc,
    cng: plc::Cng,
}

impl Chan {
    const fn new() -> Self {
        Self {
            fs_khz: 0,
            nb_subfr: 0,
            subfr: 0,
            frame: 0,
            ltp_mem: 0,
            order: 10,
            first: true,
            lag_prev: 100,
            last_gain: 10,
            prev_type: 0,
            prev_gain: 1 << 16,
            ec_prev_type: 0,
            ec_prev_lag: 0,
            vad: [false; 3],
            lbrr: [false; 3],
            decoded: 0,
            rs: Resampler {
                fs_in: 0,
                delay: 0,
                inv_ratio: 0,
            },
            loss: 0,
            plc: plc::Plc::new(),
            cng: plc::Cng::new(),
        }
    }
}

/// A frame's coded parameters (RFC 4.2.7, Table 5).
#[derive(Clone, Copy, Default)]
struct Idx {
    kind: usize,
    offset: usize,
    gains: [i32; 4],
    nlsf: [i32; 17],
    interp: i32,
    lag: i32,
    contour: usize,
    per: usize,
    ltp: [usize; 4],
    scale: usize,
    seed: i32,
}

/// What a frame decodes with (RFC 4.2.7.9).
#[derive(Clone, Copy)]
struct Params {
    gains: [i32; 4],
    a: [[i32; MAX_ORDER]; 2],
    pitch: [i32; 4],
    b: [i32; 20],
    ltp_scale: i32,
    /// The NLSF interpolation in force (4, none, on a first frame).
    interp: i32,
}

/// SILK for one Opus stream.
pub struct Silk {
    ch: [Chan; 2],
    internal: usize,
    api: usize,
    pred_prev: [i32; 2],
    s_mid: [i32; 2],
    s_side: [i32; 2],
    prev_mid_only: bool,
    frames: usize,
}

/// One call's shape (libopus' `silk_DecControlStruct`).
pub struct Call {
    /// 8, 12 or 16.
    pub khz: usize,
    /// The Opus frame's length, 10 to 60.
    pub ms: usize,
    /// Channels coded, and channels out.
    pub stream_c: usize,
    pub api_c: usize,
    /// The first call of a packet's frame.
    pub first: bool,
    /// No packet: the frame concealed (`khz` and the channels are the last
    /// frame's).
    pub lost: bool,
}

impl Silk {
    /// A decoder awaiting its first frame.
    pub const fn new() -> Self {
        Self {
            ch: [Chan::new(), Chan::new()],
            internal: 1,
            api: 1,
            pred_prev: [0; 2],
            s_mid: [0; 2],
            s_side: [0; 2],
            prev_mid_only: false,
            frames: 1,
        }
    }

    /// The last frame's internal rate in kHz, and its coded channels.
    pub fn last(&self) -> (usize, usize) {
        (self.ch[0].fs_khz, self.internal)
    }

    /// Everything forgotten (a seek, or SILK coming back after CELT).
    pub fn reset(&mut self, arena: &mut [i32], base: usize) {
        *self = Self::new();
        arena[base..base + WORDS].fill(0);
    }

    /// One internal frame (10 or 20 ms) of the Opus frame, resampled to 48
    /// kHz and written interleaved at `out`; samples per channel made.
    pub fn decode(
        &mut self,
        arena: &mut [i32],
        base: usize,
        ec: &mut Range,
        c: &Call,
        out: usize,
    ) -> usize {
        let khz = c.khz;
        // mono to stereo: the side channel starts fresh
        if c.stream_c > self.internal {
            self.ch[1] = Chan::new();
            let b = base + CH_WORDS;
            arena[b..b + CH_WORDS].fill(0);
        }
        let stereo_to_mono = c.stream_c == 1 && c.api_c == 2 && c.stream_c != self.internal;
        if c.first {
            for ch in self.ch.iter_mut().take(c.stream_c) {
                ch.decoded = 0;
            }
        }
        if self.ch[0].decoded == 0 {
            let (frames, nb_subfr) = match c.ms {
                10 => (1, 2),
                20 => (1, 4),
                40 => (2, 4),
                _ => (3, 4),
            };
            self.frames = frames;
            for (n, ch) in self.ch.iter_mut().enumerate().take(c.stream_c) {
                set_fs(ch, arena, base + n * CH_WORDS, khz, nb_subfr);
            }
        }
        if c.api_c == 2 && c.stream_c == 2 && (self.api == 1 || self.internal == 1) {
            self.pred_prev = [0; 2];
            self.s_side = [0; 2];
            self.ch[1].rs = self.ch[0].rs;
            let (b0, b1) = (base + S_IIR, base + CH_WORDS + S_IIR);
            arena.copy_within(b0..b0 + 30, b1);
        }
        self.internal = c.stream_c;
        self.api = c.api_c;
        let frames = self.frames;

        // the header bits and the LBRR frames (decoded only to pass them)
        if self.ch[0].decoded == 0 && !c.lost {
            for ch in self.ch.iter_mut().take(c.stream_c) {
                for v in ch.vad.iter_mut().take(frames) {
                    *v = ec.bit_logp(1);
                }
                let flag = ec.bit_logp(1);
                ch.lbrr = [false; 3];
                if flag {
                    if frames == 1 {
                        ch.lbrr[0] = true;
                    } else {
                        let t = if frames == 2 {
                            &ICDF_LBRR2[..]
                        } else {
                            &ICDF_LBRR3[..]
                        };
                        let sym = ec.icdf(t, 8) + 1;
                        for (i, l) in ch.lbrr.iter_mut().enumerate().take(frames) {
                            *l = sym >> i & 1 != 0;
                        }
                    }
                }
            }
            for i in 0..frames {
                for n in 0..c.stream_c {
                    if !self.ch[n].lbrr[i] {
                        continue;
                    }
                    if c.stream_c == 2 && n == 0 {
                        stereo_pred(ec);
                        if !self.ch[1].lbrr[i] {
                            ec.icdf(&ICDF_MID_ONLY, 8);
                        }
                    }
                    let cond = if i > 0 && self.ch[n].lbrr[i - 1] {
                        Cond::Conditional
                    } else {
                        Cond::Independent
                    };
                    let ch = &mut self.ch[n];
                    let idx = indices(ch, ec, true, cond);
                    pulses(
                        ec,
                        &mut arena[W_PULSES..W_PULSES + 320],
                        idx.kind,
                        idx.offset,
                        ch.frame,
                    );
                }
            }
        }

        // the stereo prediction and whether the side is coded
        let mut pred = self.pred_prev;
        let mut mid_only = false;
        if c.stream_c == 2 && !c.lost {
            pred = stereo_pred(ec);
            let k = self.ch[0].decoded;
            if !self.ch[1].vad[k] {
                mid_only = ec.icdf(&ICDF_MID_ONLY, 8) == 1;
            }
        }
        // the side's first coded frame after uncoded ones starts clean
        if c.stream_c == 2 && !mid_only && self.prev_mid_only {
            let b = base + CH_WORDS;
            arena[b + OUT_BUF..b + OUT_BUF + 480].fill(0);
            arena[b + SLPC..b + SLPC + 16].fill(0);
            let s = &mut self.ch[1];
            s.lag_prev = 100;
            s.last_gain = 10;
            s.prev_type = 0;
            s.first = true;
        }

        let frame = self.ch[0].frame;
        for n in 0..c.stream_c {
            let tmp = W_TMP + n * 322;
            if c.lost && (n == 0 || !self.prev_mid_only) {
                lost_frame(&mut self.ch[n], arena, base + n * CH_WORDS, tmp + 2);
            } else if c.lost {
                arena[tmp + 2..tmp + 2 + frame].fill(0);
            } else if n == 0 || !mid_only {
                let index = self.ch[0].decoded - n;
                let cond = if index == 0 {
                    Cond::Independent
                } else if n > 0 && self.prev_mid_only {
                    Cond::IndependentNoLtpScale
                } else {
                    Cond::Conditional
                };
                let active = self.ch[n].vad[index];
                decode_frame(
                    &mut self.ch[n],
                    arena,
                    base + n * CH_WORDS,
                    ec,
                    active,
                    cond,
                    tmp + 2,
                );
            } else {
                arena[tmp + 2..tmp + 2 + frame].fill(0);
            }
            self.ch[n].decoded += 1;
        }

        if c.api_c == 2 && c.stream_c == 2 {
            self.ms_to_lr(arena, pred, khz, frame);
        } else {
            // mono keeps stereo's one-sample delay
            let t = W_TMP;
            arena[t] = self.s_mid[0];
            arena[t + 1] = self.s_mid[1];
            self.s_mid = [arena[t + frame], arena[t + frame + 1]];
        }

        // to 48 kHz, each channel into the output
        let made = frame * 48 / khz;
        let api = c.api_c;
        let n_rs = api.min(c.stream_c);
        for (n, ch) in self.ch.iter().enumerate().take(n_rs) {
            let b = base + n * CH_WORDS;
            let rs = ch.rs;
            resample(arena, b, &rs, W_TMP + n * 322 + 1, frame, out + n, api);
        }
        if api == 2 && c.stream_c == 1 {
            if stereo_to_mono {
                let rs = self.ch[1].rs;
                resample(arena, base + CH_WORDS, &rs, W_TMP + 1, frame, out + 1, 2);
            } else {
                for i in 0..made {
                    arena[out + 2 * i + 1] = arena[out + 2 * i];
                }
            }
        }
        if c.lost {
            for ch in self.ch.iter_mut().take(self.internal) {
                ch.last_gain = 10;
            }
        } else {
            self.prev_mid_only = mid_only;
        }
        made
    }

    /// Mid-side to left-right (libopus' `silk_stereo_MS_to_LR`): the side
    /// predicted from the mid and its low-passed copy, the weights moved
    /// from the last frame's over the first 8 ms.
    fn ms_to_lr(&mut self, arena: &mut [i32], pred: [i32; 2], khz: usize, frame: usize) {
        let (x1, x2) = (W_TMP, W_TMP + 322);
        arena[x1] = self.s_mid[0];
        arena[x1 + 1] = self.s_mid[1];
        arena[x2] = self.s_side[0];
        arena[x2 + 1] = self.s_side[1];
        self.s_mid = [arena[x1 + frame], arena[x1 + frame + 1]];
        self.s_side = [arena[x2 + frame], arena[x2 + frame + 1]];
        let mut p0 = self.pred_prev[0];
        let mut p1 = self.pred_prev[1];
        let interp = 8 * khz;
        let denom = (1 << 16) / interp as i32;
        let d0 = rround(smulbb(pred[0] - self.pred_prev[0], denom), 16);
        let d1 = rround(smulbb(pred[1] - self.pred_prev[1], denom), 16);
        for n in 0..frame {
            if n < interp {
                p0 += d0;
                p1 += d1;
            } else {
                p0 = pred[0];
                p1 = pred[1];
            }
            let m = |k: usize| arena[x1 + n + k];
            let sum = ((m(0) + m(2)) + (m(1) << 1)) << 9;
            let sum = smlawb(arena[x2 + n + 1] << 8, sum, p0);
            let sum = smlawb(sum, arena[x1 + n + 1] << 11, p1);
            arena[x2 + n + 1] = sat16(rround(sum, 8));
        }
        self.pred_prev = pred;
        for n in 0..frame {
            let (m, s) = (arena[x1 + n + 1], arena[x2 + n + 1]);
            arena[x1 + n + 1] = sat16(m + s);
            arena[x2 + n + 1] = sat16(m - s);
        }
    }
}

/// A channel's rate and frame length set (libopus' `silk_decoder_set_fs`).
fn set_fs(ch: &mut Chan, arena: &mut [i32], b: usize, khz: usize, nb_subfr: usize) {
    ch.nb_subfr = nb_subfr;
    ch.subfr = 5 * khz;
    let frame = nb_subfr * ch.subfr;
    if ch.rs.fs_in != khz {
        // the resampler anew: its delay (libopus' decoder table) and step
        let fs_in = (khz * 1000) as i64;
        let mut inv = (((fs_in << 15) / 48_000) << 2) as i32;
        while (i64::from(inv) * 48_000) >> 16 < fs_in << 1 {
            inv += 1;
        }
        ch.rs = Resampler {
            fs_in: khz,
            delay: match khz {
                8 => 0,
                12 => 4,
                _ => 7,
            },
            inv_ratio: inv,
        };
        arena[b + S_IIR..b + S_IIR + 30].fill(0);
    }
    if ch.fs_khz != khz || ch.frame != frame {
        if ch.fs_khz != khz {
            ch.ltp_mem = 20 * khz;
            ch.order = if khz == 16 { 16 } else { 10 };
            ch.first = true;
            ch.lag_prev = 100;
            ch.last_gain = 10;
            ch.prev_type = 0;
            arena[b + OUT_BUF..b + OUT_BUF + 480].fill(0);
            arena[b + SLPC..b + SLPC + 16].fill(0);
        }
        ch.fs_khz = khz;
        ch.frame = frame;
    }
}

/// The stereo weights (RFC 4.2.7.1), Q13.
fn stereo_pred(ec: &mut Range) -> [i32; 2] {
    let n = ec.icdf(&ICDF_STEREO1, 8);
    let mut ix = [[0usize; 3]; 2];
    ix[0][2] = n / 5;
    ix[1][2] = n - 5 * ix[0][2];
    for i in ix.iter_mut() {
        i[0] = ec.icdf(&ICDF_UNIFORM3, 8);
        i[1] = ec.icdf(&ICDF_UNIFORM5, 8);
    }
    let mut p = [0i32; 2];
    for (k, i) in ix.iter().enumerate() {
        let w = i[0] + 3 * i[2];
        let low = i32::from(STEREO_W[w]);
        let step = smulwb(i32::from(STEREO_W[w + 1]) - low, 6554);
        p[k] = low + step * (2 * i[1] as i32 + 1);
    }
    p[0] -= p[1];
    p
}

/// A frame's symbols up to the excitation (libopus' `silk_decode_indices`).
fn indices(ch: &mut Chan, ec: &mut Range, active: bool, cond: Cond) -> Idx {
    let mut x = Idx::default();
    let t = if active {
        ec.icdf(&ICDF_TYPE_ACTIVE, 8) + 2
    } else {
        ec.icdf(&ICDF_TYPE_INACTIVE, 8)
    };
    x.kind = t >> 1;
    x.offset = t & 1;
    x.gains[0] = if cond == Cond::Conditional {
        ec.icdf(&ICDF_DELTA_GAIN, 8) as i32
    } else {
        let msb = ec.icdf(&ICDF_GAIN[x.kind * 8..x.kind * 8 + 8], 8) as i32;
        (msb << 3) + ec.icdf(&ICDF_UNIFORM8, 8) as i32
    };
    for g in x.gains.iter_mut().take(ch.nb_subfr).skip(1) {
        *g = ec.icdf(&ICDF_DELTA_GAIN, 8) as i32;
    }
    let wb = ch.order == 16;
    let cb1 = if wb {
        &ICDF_NLSF1_WB[..]
    } else {
        &ICDF_NLSF1_NB[..]
    };
    let i1 = ec.icdf(&cb1[(x.kind >> 1) * 32..(x.kind >> 1) * 32 + 32], 8);
    x.nlsf[0] = i1 as i32;
    let (sel, _) = unpack(wb, i1);
    let cb2 = if wb {
        &ICDF_NLSF2_WB[..]
    } else {
        &ICDF_NLSF2_NB[..]
    };
    for i in 0..ch.order {
        let mut v = ec.icdf(&cb2[sel[i]..sel[i] + 9], 8) as i32;
        if v == 0 {
            v -= ec.icdf(&ICDF_NLSF_EXT, 8) as i32;
        } else if v == 8 {
            v += ec.icdf(&ICDF_NLSF_EXT, 8) as i32;
        }
        x.nlsf[i + 1] = v - 4;
    }
    x.interp = if ch.nb_subfr == 4 {
        ec.icdf(&ICDF_INTERP, 8) as i32
    } else {
        4
    };
    if x.kind == 2 {
        let mut absolute = true;
        if cond == Cond::Conditional && ch.ec_prev_type == 2 {
            let d = ec.icdf(&ICDF_LAG_DELTA, 8) as i32;
            if d > 0 {
                x.lag = ch.ec_prev_lag + d - 9;
                absolute = false;
            }
        }
        if absolute {
            let low = match ch.fs_khz {
                8 => &ICDF_UNIFORM4[..],
                12 => &ICDF_UNIFORM6[..],
                _ => &ICDF_UNIFORM8[..],
            };
            x.lag = ec.icdf(&ICDF_LAG_HIGH, 8) as i32 * (ch.fs_khz as i32 >> 1);
            x.lag += ec.icdf(low, 8) as i32;
        }
        ch.ec_prev_lag = x.lag;
        let contour = match (ch.fs_khz, ch.nb_subfr) {
            (8, 4) => &ICDF_CONTOUR_NB20[..],
            (8, _) => &ICDF_CONTOUR_NB10[..],
            (_, 4) => &ICDF_CONTOUR_20[..],
            _ => &ICDF_CONTOUR_10[..],
        };
        x.contour = ec.icdf(contour, 8);
        x.per = ec.icdf(&ICDF_PERIODICITY, 8);
        let ltp = [&ICDF_LTP0[..], &ICDF_LTP1[..], &ICDF_LTP2[..]][x.per];
        for l in x.ltp.iter_mut().take(ch.nb_subfr) {
            *l = ec.icdf(ltp, 8);
        }
        x.scale = if cond == Cond::Independent {
            ec.icdf(&ICDF_LTP_SCALE, 8)
        } else {
            0
        };
    }
    ch.ec_prev_type = x.kind as u8;
    x.seed = ec.icdf(&ICDF_UNIFORM4, 8) as i32;
    x
}

/// Each coefficient's stage-2 table (its offset) and prediction weight,
/// from the packed selection (RFC Tables 17, 18, 21, 22).
fn unpack(wb: bool, i1: usize) -> ([usize; 16], [i32; 16]) {
    let order = if wb { 16 } else { 10 };
    let (sel, pred) = if wb {
        (&NLSF_SEL_WB[..], &NLSF_PRED_WB[..])
    } else {
        (&NLSF_SEL_NB[..], &NLSF_PRED_NB[..])
    };
    let mut ix = [0usize; 16];
    let mut p = [0i32; 16];
    for i in (0..order).step_by(2) {
        let e = usize::from(sel[i1 * order / 2 + i / 2]);
        ix[i] = (e >> 1 & 7) * 9;
        p[i] = i32::from(pred[i + (e & 1) * (order - 1)]);
        ix[i + 1] = (e >> 5 & 7) * 9;
        if i + 1 < order - 1 {
            p[i + 1] = i32::from(pred[i + 1 + (e >> 4 & 1) * (order - 1)]);
        }
    }
    (ix, p)
}

/// The excitation's pulses, LSBs and signs (RFC 4.2.7.8).
fn pulses(ec: &mut Range, out: &mut [i32], kind: usize, offset: usize, frame: usize) {
    let rate = ec.icdf(&ICDF_RATE[(kind >> 1) * 9..(kind >> 1) * 9 + 9], 8);
    let blocks = frame.div_ceil(16);
    let mut sum = [0i32; 20];
    let mut shifts = [0u32; 20];
    for i in 0..blocks {
        sum[i] = ec.icdf(&ICDF_PULSES[rate * 18..rate * 18 + 18], 8) as i32;
        while sum[i] == 17 {
            shifts[i] += 1;
            // rate level 10 is level 9 shifted by one (its 17 never comes)
            let at = 9 * 18 + usize::from(shifts[i] == 10);
            sum[i] = ec.icdf(&ICDF_PULSES[at..], 8) as i32;
        }
    }
    for i in 0..blocks {
        let blk = &mut out[i * 16..i * 16 + 16];
        if sum[i] > 0 {
            shell(ec, blk, sum[i]);
        } else {
            blk.fill(0);
        }
    }
    for i in 0..blocks {
        if shifts[i] > 0 {
            for q in out[i * 16..i * 16 + 16].iter_mut() {
                let mut a = *q;
                for _ in 0..shifts[i] {
                    a = (a << 1) + ec.icdf(&ICDF_LSB, 8) as i32;
                }
                *q = a;
            }
            sum[i] |= (shifts[i] << 5) as i32;
        }
    }
    // signs
    let base = 7 * (offset + 2 * kind);
    for i in 0..blocks {
        let p = sum[i];
        if p > 0 {
            let icdf = [ICDF_SIGN[base + ((p & 0x1F) as usize).min(6)], 0];
            for q in out[i * 16..i * 16 + 16].iter_mut() {
                if *q > 0 && ec.icdf(&icdf, 8) == 0 {
                    *q = -*q;
                }
            }
        }
    }
}

/// A shell block's pulses, by halving (RFC 4.2.7.8.3).
fn shell(ec: &mut Range, out: &mut [i32], total: i32) {
    fn split(ec: &mut Range, p: i32, t: &[u8]) -> (i32, i32) {
        if p <= 0 {
            return (0, 0);
        }
        const OFF: [usize; 17] = [
            0, 0, 2, 5, 9, 14, 20, 27, 35, 44, 54, 65, 77, 90, 104, 119, 135,
        ];
        let o = OFF[p as usize];
        let a = ec.icdf(&t[o..o + p as usize + 1], 8) as i32;
        (a, p - a)
    }
    // ICDF_SHELL0 is RFC Table 47 (16-sample partitions), down to
    // ICDF_SHELL3, Table 50 (2-sample)
    let (a3, b3) = split(ec, total, &ICDF_SHELL0);
    let mut q = [0i32; 16];
    let mut k = 0;
    for p3 in [a3, b3] {
        let (a2, b2) = split(ec, p3, &ICDF_SHELL1);
        for p2 in [a2, b2] {
            let (a1, b1) = split(ec, p2, &ICDF_SHELL2);
            for p1 in [a1, b1] {
                let (a0, b0) = split(ec, p1, &ICDF_SHELL3);
                q[k] = a0;
                q[k + 1] = b0;
                k += 2;
            }
        }
    }
    out.copy_from_slice(&q);
}

/// One SILK frame decoded into `arena[out..out + frame]` (libopus'
/// `silk_decode_frame` without loss).
fn decode_frame(
    ch: &mut Chan,
    arena: &mut [i32],
    b: usize,
    ec: &mut Range,
    active: bool,
    cond: Cond,
    out: usize,
) {
    let idx = indices(ch, ec, active, cond);
    pulses(
        ec,
        &mut arena[W_PULSES..W_PULSES + 320],
        idx.kind,
        idx.offset,
        ch.frame,
    );
    let p = parameters(ch, arena, b, &idx, cond);
    core(ch, arena, b, &idx, &p, out);
    plc::update(ch, arena, b, idx.kind, &p);
    ch.loss = 0;
    ch.prev_type = idx.kind as u8;
    ch.first = false;
    history(ch, arena, b, out);
    plc::cng(ch, arena, b, out, Some(&p));
    ch.lag_prev = p.pitch[ch.nb_subfr - 1];
}

/// The history moves on by a frame.
fn history(ch: &Chan, arena: &mut [i32], b: usize, out: usize) {
    let mv = ch.ltp_mem - ch.frame;
    arena.copy_within(
        b + OUT_BUF + ch.frame..b + OUT_BUF + ch.frame + mv,
        b + OUT_BUF,
    );
    arena.copy_within(out..out + ch.frame, b + OUT_BUF + mv);
}

/// A frame with no packet (libopus' `silk_decode_frame` lost): concealed,
/// comfort noise added.
fn lost_frame(ch: &mut Chan, arena: &mut [i32], b: usize, out: usize) {
    let lag = plc::conceal(ch, arena, b, out);
    ch.loss += 1;
    history(ch, arena, b, out);
    plc::cng(ch, arena, b, out, None);
    ch.lag_prev = lag;
}

/// Gains, LPC filters, pitch lags and LTP filters from the indices
/// (libopus' `silk_decode_parameters`).
fn parameters(ch: &mut Chan, arena: &mut [i32], b: usize, x: &Idx, cond: Cond) -> Params {
    let mut p = Params {
        gains: [0; 4],
        a: [[0; MAX_ORDER]; 2],
        pitch: [0; 4],
        b: [0; 20],
        ltp_scale: 0,
        interp: 4,
    };
    // gains (RFC 4.2.7.4)
    for k in 0..ch.nb_subfr {
        if k == 0 && cond != Cond::Conditional {
            ch.last_gain = x.gains[0].max(ch.last_gain - 16);
        } else {
            let t = x.gains[k] - 4;
            let thr = 2 * 36 - 64 + ch.last_gain;
            ch.last_gain += if t > thr { (t << 1) - thr } else { t };
        }
        ch.last_gain = ch.last_gain.clamp(0, 63);
        p.gains[k] = log2lin((smulwb(0x1D_1C71, ch.last_gain) + 2090).min(3967));
    }
    // NLSFs and their LPC filters
    let order = ch.order;
    let mut nlsf = [0i32; MAX_ORDER];
    nlsf_decode(x, order == 16, &mut nlsf);
    nlsf2a(&nlsf, order, &mut p.a[1]);
    let interp = if ch.first { 4 } else { x.interp };
    p.interp = interp;
    if interp < 4 {
        let mut n0 = [0i32; MAX_ORDER];
        for i in 0..order {
            let prev = arena[b + PREV_NLSF + i];
            n0[i] = prev + ((interp * (nlsf[i] - prev)) >> 2);
        }
        nlsf2a(&n0, order, &mut p.a[0]);
    } else {
        p.a[0] = p.a[1];
    }
    arena[b + PREV_NLSF..b + PREV_NLSF + order].copy_from_slice(&nlsf[..order]);
    if x.kind == 2 {
        // pitch lags (RFC 4.2.7.6.1)
        let khz = ch.fs_khz as i32;
        let (min, max) = (2 * khz, 18 * khz);
        let lag = min + x.lag;
        let (cb, size): (&[i8], usize) = match (ch.fs_khz, ch.nb_subfr) {
            (8, 4) => (&CONTOUR_NB20, 11),
            (8, _) => (&CONTOUR_NB10, 3),
            (_, 4) => (&CONTOUR_20, 34),
            _ => (&CONTOUR_10, 12),
        };
        for k in 0..ch.nb_subfr {
            p.pitch[k] = (lag + i32::from(cb[k * size + x.contour])).clamp(min, max);
        }
        let cbk = [&LTP_CB0[..], &LTP_CB1[..], &LTP_CB2[..]][x.per];
        for k in 0..ch.nb_subfr {
            for i in 0..5 {
                p.b[k * 5 + i] = i32::from(cbk[x.ltp[k] * 5 + i]) << 7;
            }
        }
        p.ltp_scale = [15565, 12288, 8192][x.scale];
    }
    p
}

/// The NLSFs from their two stages, weighted and stabilized (RFC
/// 4.2.7.5.2 to 4.2.7.5.4).
fn nlsf_decode(x: &Idx, wb: bool, out: &mut [i32; MAX_ORDER]) {
    let order = if wb { 16 } else { 10 };
    let i1 = x.nlsf[0] as usize;
    let cb1 = if wb {
        &NLSF_CB1_WB[i1 * 16..i1 * 16 + 16]
    } else {
        &NLSF_CB1_NB[i1 * 10..i1 * 10 + 10]
    };
    let (_, pred) = unpack(wb, i1);
    let qstep = if wb { 9830 } else { 11796 };
    let mut res = [0i32; MAX_ORDER];
    let mut q = 0i32;
    for i in (0..order).rev() {
        let pr = if i + 1 < order {
            smulbb(q, pred[i]) >> 8
        } else {
            0
        };
        q = x.nlsf[i + 1] << 10;
        if q > 0 {
            q -= 102;
        } else if q < 0 {
            q += 102;
        }
        q = smlawb(pr, q, qstep);
        res[i] = q;
    }
    for i in 0..order {
        let c = i32::from(cb1[i]);
        let prev = if i == 0 { 0 } else { i32::from(cb1[i - 1]) };
        let next = if i + 1 == order {
            256
        } else {
            i32::from(cb1[i + 1])
        };
        let w2 = (1024 / (c - prev) + 1024 / (next - c)) << 16;
        let l = ilog(w2 as u32);
        let f = (w2 >> (l - 8)) & 127;
        let y = (if l & 1 != 0 { 32768 } else { 46214 }) >> ((32 - l) >> 1);
        let w = y + ((213 * f * y) >> 16);
        out[i] = ((c << 7) + (res[i] << 14) / w).clamp(0, 32767);
    }
    let dmin = if wb {
        &NLSF_DELTA_MIN_WB[..]
    } else {
        &NLSF_DELTA_MIN_NB[..]
    };
    stabilize(&mut out[..order], dmin);
}

/// The NLSFs spaced at least their minimum apart (RFC 4.2.7.5.4).
fn stabilize(n: &mut [i32], dmin: &[i16]) {
    let l = n.len();
    let d = |k: usize| i32::from(dmin[k]);
    for _ in 0..20 {
        let mut min = n[0] - d(0);
        let mut at = 0;
        for i in 1..l {
            let v = n[i] - (n[i - 1] + d(i));
            if v < min {
                min = v;
                at = i;
            }
        }
        let v = 32768 - (n[l - 1] + d(l));
        if v < min {
            min = v;
            at = l;
        }
        if min >= 0 {
            return;
        }
        if at == 0 {
            n[0] = d(0);
        } else if at == l {
            n[l - 1] = 32768 - d(l);
        } else {
            let mut lo = 0;
            for k in 0..at {
                lo += d(k);
            }
            lo += d(at) >> 1;
            let mut hi = 32768;
            for k in (at + 1..=l).rev() {
                hi -= d(k);
            }
            hi -= d(at) >> 1;
            let centre = limit(rround(n[at - 1] + n[at], 1), lo, hi);
            n[at - 1] = centre - (d(at) >> 1);
            n[at] = n[at - 1] + d(at);
        }
    }
    // the fallback: sorted, then pushed apart from each end
    n.sort_unstable();
    n[0] = n[0].max(d(0));
    for i in 1..l {
        n[i] = n[i].max((n[i - 1] + d(i)).min(32767));
    }
    n[l - 1] = n[l - 1].min(32768 - d(l));
    for i in (0..l - 1).rev() {
        n[i] = n[i].min(n[i + 1] - d(i + 1));
    }
}

/// NLSFs to Q12 LPC coefficients, their range and the filter's gain
/// limited (RFC 4.2.7.5.6 to 4.2.7.5.8; libopus 1.3's checks).
fn nlsf2a(nlsf: &[i32], order: usize, a_q12: &mut [i32; MAX_ORDER]) {
    let ord = if order == 16 {
        &NLSF_ORDER_WB[..]
    } else {
        &NLSF_ORDER_NB[..]
    };
    let mut c = [0i32; MAX_ORDER];
    for k in 0..order {
        let i = (nlsf[k] >> 8) as usize;
        let f = nlsf[k] & 255;
        let cos = i32::from(LSF_COS[i]);
        let d = i32::from(LSF_COS[i + 1]) - cos;
        c[usize::from(ord[k])] = (cos * 256 + d * f + 4) >> 3;
    }
    let dd = order / 2;
    let mut pp = [0i32; MAX_ORDER / 2 + 1];
    let mut qq = [0i32; MAX_ORDER / 2 + 1];
    find_poly(&mut pp, &c, 0, dd);
    find_poly(&mut qq, &c, 1, dd);
    let mut a32 = [0i32; MAX_ORDER];
    for k in 0..dd {
        let pt = pp[k + 1] + pp[k];
        let qt = qq[k + 1] - qq[k];
        a32[k] = -qt - pt;
        a32[order - k - 1] = qt - pt;
    }
    lpc_fit(&mut a32[..order], &mut a_q12[..order]);
    let mut i = 0;
    while inverse_pred_gain(&a_q12[..order]) == 0 && i < 16 {
        bwexpander(&mut a32[..order], 65536 - (2 << i));
        for k in 0..order {
            a_q12[k] = rround(a32[k], 5);
        }
        i += 1;
    }
}

fn find_poly(out: &mut [i32], c: &[i32], first: usize, dd: usize) {
    out[0] = 1 << 16;
    out[1] = -c[first];
    for k in 1..dd {
        let f = i64::from(c[first + 2 * k]);
        out[k + 1] = (out[k - 1] << 1) - rround64(f * i64::from(out[k]), 16) as i32;
        for n in (2..=k).rev() {
            out[n] += out[n - 2] - rround64(f * i64::from(out[n - 1]), 16) as i32;
        }
        out[1] -= f as i32;
    }
}

/// Q17 to Q12, shrinking the filter's bandwidth until the coefficients
/// fit 16 bits (RFC 4.2.7.5.7).
fn lpc_fit(a: &mut [i32], q12: &mut [i32]) {
    let mut rounds = 0;
    while rounds < 10 {
        let mut max = 0;
        let mut at = 0;
        for (k, &v) in a.iter().enumerate() {
            if v.abs() > max {
                max = v.abs();
                at = k;
            }
        }
        let max = rround(max, 5);
        if max > 32767 {
            let max = max.min(163_838);
            let chirp = 65470 - ((max - 32767) << 14) / ((max * (at as i32 + 1)) >> 2);
            bwexpander(a, chirp);
            rounds += 1;
        } else {
            break;
        }
    }
    if rounds == 10 {
        for (q, v) in q12.iter_mut().zip(a.iter_mut()) {
            *q = sat16(rround(*v, 5));
            *v = *q << 5;
        }
    } else {
        for (q, v) in q12.iter_mut().zip(a.iter()) {
            *q = rround(*v, 5);
        }
    }
}

fn bwexpander(a: &mut [i32], mut chirp: i32) {
    let less = chirp - 65536;
    let d = a.len();
    for v in a.iter_mut().take(d - 1) {
        *v = smulww(chirp, *v);
        chirp += rround(chirp * less, 16);
    }
    a[d - 1] = smulww(chirp, a[d - 1]);
}

/// The filter's inverse prediction gain in Q30, 0 if it is unstable
/// (libopus' `silk_LPC_inverse_pred_gain`).
fn inverse_pred_gain(a_q12: &[i32]) -> i32 {
    const LIMIT: i32 = 16_773_022;
    let order = a_q12.len();
    let mut a = [0i32; MAX_ORDER];
    let mut dc = 0;
    for k in 0..order {
        dc += a_q12[k];
        a[k] = a_q12[k] << 12;
    }
    if dc >= 4096 {
        return 0;
    }
    let mut inv = 1 << 30;
    for k in (1..order).rev() {
        if a[k] > LIMIT || a[k] < -LIMIT {
            return 0;
        }
        let rc = -(a[k] << 7);
        let m1 = (1 << 30) - smmul(rc, rc);
        inv = smmul(inv, m1) << 2;
        if inv < 107_374 {
            return 0;
        }
        let m2q = 32 - (m1.unsigned_abs().leading_zeros() as i32);
        let m2 = inverse32_varq(m1, m2q + 30);
        for n in 0..(k + 1) >> 1 {
            let t1 = a[n];
            let t2 = a[k - n - 1];
            let v = rround64(
                i64::from(t1.saturating_sub(frac_q31(t2, rc))) * i64::from(m2),
                m2q,
            );
            if v > i64::from(i32::MAX) || v < i64::from(i32::MIN) {
                return 0;
            }
            a[n] = v as i32;
            let v = rround64(
                i64::from(t2.saturating_sub(frac_q31(t1, rc))) * i64::from(m2),
                m2q,
            );
            if v > i64::from(i32::MAX) || v < i64::from(i32::MIN) {
                return 0;
            }
            a[k - n - 1] = v as i32;
        }
    }
    if a[0] > LIMIT || a[0] < -LIMIT {
        return 0;
    }
    let rc = -(a[0] << 7);
    let m1 = (1 << 30) - smmul(rc, rc);
    inv = smmul(inv, m1) << 2;
    if inv < 107_374 { 0 } else { inv }
}

/// The excitation through the LTP and LPC filters (libopus'
/// `silk_decode_core`), 16-bit samples out.
fn core(ch: &mut Chan, arena: &mut [i32], b: usize, x: &Idx, p: &Params, out: usize) {
    let (subfr, frame, ltp_mem, order) = (ch.subfr, ch.frame, ch.ltp_mem, ch.order);
    let offset_q10 = [[100, 240], [32, 100]][x.kind >> 1][x.offset];
    let interp_flag = p.interp < 4;
    // the excitation, Q14
    let mut seed = x.seed;
    for i in 0..frame {
        seed = seed.wrapping_mul(196_314_165).wrapping_add(907_633_515);
        let q = arena[W_PULSES + i];
        let mut e = q << 14;
        if e > 0 {
            e -= 80 << 4;
        } else if e < 0 {
            e += 80 << 4;
        }
        e += offset_q10 << 4;
        if seed < 0 {
            e = -e;
        }
        arena[W_EXC + i] = e;
        seed = seed.wrapping_add(q);
    }
    let mut slpc = [0i32; MAX_ORDER + 80];
    slpc[..MAX_ORDER].copy_from_slice(&arena[b + SLPC..b + SLPC + MAX_ORDER]);
    let mut buf_idx = ltp_mem;
    let mut prev_gain = ch.prev_gain;
    for k in 0..ch.nb_subfr {
        let a = &p.a[k >> 1];
        let bq = &p.b[k * 5..k * 5 + 5];
        let gain_q10 = p.gains[k] >> 6;
        let mut inv_gain = inverse32_varq(p.gains[k], 47);
        let gain_adj = if p.gains[k] != prev_gain {
            let g = div32_varq(prev_gain, p.gains[k], 16);
            for v in slpc.iter_mut().take(MAX_ORDER) {
                *v = smulww(g, *v);
            }
            g
        } else {
            1 << 16
        };
        prev_gain = p.gains[k];
        let exc = W_EXC + k * subfr;
        if x.kind == 2 {
            let lag = p.pitch[k] as usize;
            if k == 0 || (k == 2 && interp_flag) {
                // rewhiten the history with this subframe's filter
                let start = ltp_mem - lag - order - 2;
                if k == 2 {
                    arena.copy_within(out..out + 2 * subfr, b + OUT_BUF + ltp_mem);
                }
                analysis(
                    arena,
                    W_SLTP + start,
                    b + OUT_BUF + start + k * subfr,
                    a,
                    ltp_mem - start,
                    order,
                );
                if k == 0 {
                    inv_gain = smulwb(inv_gain, p.ltp_scale) << 2;
                }
                for i in 0..lag + 2 {
                    arena[W_SLTP_Q15 + buf_idx - i - 1] =
                        smulwb(inv_gain, arena[W_SLTP + ltp_mem - i - 1]);
                }
            } else if gain_adj != 1 << 16 {
                for i in 0..lag + 2 {
                    let at = W_SLTP_Q15 + buf_idx - i - 1;
                    arena[at] = smulww(gain_adj, arena[at]);
                }
            }
            // long-term prediction
            let lag0 = W_SLTP_Q15 + buf_idx - lag + 2;
            for i in 0..subfr {
                let lag_at = lag0 + i;
                let mut pred = 2;
                for (t, &bt) in bq.iter().enumerate() {
                    pred = smlawb(pred, arena[lag_at - t], bt);
                }
                let r = arena[exc + i] + (pred << 1);
                arena[W_PRES + i] = r;
                arena[W_SLTP_Q15 + buf_idx] = r << 1;
                buf_idx += 1;
            }
        } else {
            arena.copy_within(exc..exc + subfr, W_PRES);
        }
        // short-term prediction
        for i in 0..subfr {
            let mut pred = (order >> 1) as i32;
            for j in 0..order {
                pred = smlawb(pred, slpc[MAX_ORDER + i - j - 1], a[j]);
            }
            let v = arena[W_PRES + i].saturating_add(lshift_sat(pred, 4));
            slpc[MAX_ORDER + i] = v;
            arena[out + k * subfr + i] = sat16(rround(smulww(v, gain_q10), 8));
        }
        slpc.copy_within(subfr..subfr + MAX_ORDER, 0);
    }
    arena[b + SLPC..b + SLPC + MAX_ORDER].copy_from_slice(&slpc[..MAX_ORDER]);
    ch.prev_gain = prev_gain;
}

/// The LPC residual of `len` samples at `inp` into `out` (libopus'
/// `silk_LPC_analysis_filter`), its first `order` zero.
fn analysis(
    arena: &mut [i32],
    out: usize,
    inp: usize,
    a: &[i32; MAX_ORDER],
    len: usize,
    order: usize,
) {
    for ix in order..len {
        let mut acc = 0i32;
        for j in 0..order {
            acc = acc.wrapping_add(smulbb(arena[inp + ix - 1 - j], a[j]));
        }
        let v = (arena[inp + ix] << 12).wrapping_sub(acc);
        arena[out + ix] = sat16(rround(v, 12));
    }
    arena[out..out + order].fill(0);
}

/// `len` samples at `inp` (8, 12 or 16 kHz) to 48 kHz, every `stride`th
/// word from `out` (libopus' `silk_resampler` with its IIR-FIR path).
fn resample(
    arena: &mut [i32],
    b: usize,
    rs: &Resampler,
    inp: usize,
    len: usize,
    out: usize,
    stride: usize,
) {
    let fs = rs.fs_in;
    let n = fs - rs.delay;
    arena.copy_within(inp..inp + n, b + DELAY + rs.delay);
    // the first millisecond from the delay line (copied out: it is read
    // while the filter state beside it moves)
    let mut first = [0i32; 16];
    first[..fs].copy_from_slice(&arena[b + DELAY..b + DELAY + fs]);
    let o = iir_fir(arena, b, rs, Src::Local(&first[..fs]), out, stride);
    iir_fir(arena, b, rs, Src::Arena(inp + n, len - fs), o, stride);
    arena.copy_within(inp + len - rs.delay..inp + len, b + DELAY);
}

#[derive(Clone, Copy)]
enum Src<'a> {
    Local(&'a [i32]),
    Arena(usize, usize),
}

fn iir_fir(
    arena: &mut [i32],
    b: usize,
    rs: &Resampler,
    src: Src,
    mut out: usize,
    stride: usize,
) -> usize {
    let (mut at, mut left) = match src {
        Src::Local(s) => (usize::MAX, s.len()),
        Src::Arena(a, l) => (a, l),
    };
    let mut done = 0;
    let buf = W_UP2;
    arena.copy_within(b + S_FIR..b + S_FIR + 8, buf);
    let batch = rs.fs_in * 10;
    loop {
        let n = left.min(batch);
        // up by two through the all-pass sections
        for k in 0..n {
            let x = match src {
                Src::Local(s) => s[done + k],
                Src::Arena(..) => arena[at + k],
            };
            let in32 = x << 10;
            let mut s = [0i32; 6];
            s.copy_from_slice(&arena[b + S_IIR..b + S_IIR + 6]);
            let even = allpass(&mut s[..3], in32, &UP2_0);
            let odd = allpass(&mut s[3..], in32, &UP2_1);
            arena[b + S_IIR..b + S_IIR + 6].copy_from_slice(&s);
            arena[buf + 8 + 2 * k] = sat16(rround(even, 10));
            arena[buf + 8 + 2 * k + 1] = sat16(rround(odd, 10));
        }
        // the fractional FIR
        let max = (n as i32) << 17;
        let mut idx = 0i32;
        while idx < max {
            let ti = smulwb(idx & 0xFFFF, 12) as usize;
            let p = buf + (idx >> 16) as usize;
            let f = |r: usize, c: usize| i32::from(FRAC_FIR[r * 4 + c]);
            let mut r = smulbb(arena[p], f(ti, 0));
            r += smulbb(arena[p + 1], f(ti, 1));
            r += smulbb(arena[p + 2], f(ti, 2));
            r += smulbb(arena[p + 3], f(ti, 3));
            r += smulbb(arena[p + 4], f(11 - ti, 3));
            r += smulbb(arena[p + 5], f(11 - ti, 2));
            r += smulbb(arena[p + 6], f(11 - ti, 1));
            r += smulbb(arena[p + 7], f(11 - ti, 0));
            arena[out] = sat16(rround(r, 15));
            out += stride;
            idx += rs.inv_ratio;
        }
        done += n;
        if at != usize::MAX {
            at += n;
        }
        left -= n;
        if left > 0 {
            arena.copy_within(buf + 2 * n..buf + 2 * n + 8, buf);
        } else {
            arena.copy_within(buf + 2 * n..buf + 2 * n + 8, b + S_FIR);
            break;
        }
    }
    out
}

fn allpass(s: &mut [i32], in32: i32, c: &[i16; 3]) -> i32 {
    let y = in32 - s[0];
    let x = smulwb(y, i32::from(c[0]));
    let o1 = s[0] + x;
    s[0] = in32 + x;
    let y = o1 - s[1];
    let x = smulwb(y, i32::from(c[1]));
    let o2 = s[1] + x;
    s[1] = o1 + x;
    let y = o2 - s[2];
    let x = smlawb(y, y, i32::from(c[2]));
    let o = s[2] + x;
    s[2] = o2 + x;
    o
}

// libopus' fixed-point helpers, as its macros define them.

fn smulwb(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b as i16)) >> 16) as i32
}
fn smlawb(a: i32, b: i32, c: i32) -> i32 {
    a.wrapping_add(smulwb(b, c))
}
fn smulww(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 16) as i32
}
fn smulbb(a: i32, b: i32) -> i32 {
    i32::from(a as i16) * i32::from(b as i16)
}
fn smmul(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 32) as i32
}
fn rround(a: i32, s: i32) -> i32 {
    if s == 1 {
        (a >> 1) + (a & 1)
    } else {
        ((a >> (s - 1)) + 1) >> 1
    }
}
fn rround64(a: i64, s: i32) -> i64 {
    if s == 1 {
        (a >> 1) + (a & 1)
    } else {
        ((a >> (s - 1)) + 1) >> 1
    }
}
fn sat16(a: i32) -> i32 {
    a.clamp(-32768, 32767)
}
fn lshift_sat(a: i32, s: i32) -> i32 {
    a.clamp(i32::MIN >> s, i32::MAX >> s) << s
}
fn frac_q31(a: i32, b: i32) -> i32 {
    rround64(i64::from(a) * i64::from(b), 31) as i32
}
fn limit(a: i32, l1: i32, l2: i32) -> i32 {
    if l1 > l2 {
        a.clamp(l2, l1)
    } else {
        a.clamp(l1, l2)
    }
}

/// 2^(x/128) (RFC 4.2.7.4's `silk_log2lin`).
fn log2lin(x: i32) -> i32 {
    if x < 0 {
        return 0;
    }
    if x >= 3967 {
        return i32::MAX;
    }
    let out = 1i32 << (x >> 7);
    let f = x & 0x7F;
    let t = smlawb(f, f * (128 - f), -174);
    if x < 2048 {
        out + ((out * t) >> 7)
    } else {
        out + (out >> 7) * t
    }
}

fn inverse32_varq(b: i32, q: i32) -> i32 {
    let head = b.unsigned_abs().leading_zeros() as i32 - 1;
    let nrm = b << head;
    let inv = (i32::MAX >> 2) / (nrm >> 16);
    let mut r = inv << 16;
    let err = ((1 << 29) - smulwb(nrm, inv)) << 3;
    r = r.wrapping_add(smulww(err, inv));
    let sh = 61 - head - q;
    if sh <= 0 {
        lshift_sat(r, -sh)
    } else if sh < 32 {
        r >> sh
    } else {
        0
    }
}

fn div32_varq(a: i32, b: i32, q: i32) -> i32 {
    let ah = a.unsigned_abs().leading_zeros() as i32 - 1;
    let mut an = a << ah;
    let bh = b.unsigned_abs().leading_zeros() as i32 - 1;
    let bn = b << bh;
    let inv = (i32::MAX >> 2) / (bn >> 16);
    let mut r = smulwb(an, inv);
    an = an.wrapping_sub(smmul(bn, r).wrapping_shl(3));
    r = smlawb(r, an, inv);
    let sh = 29 + ah - bh - q;
    if sh < 0 {
        lshift_sat(r, -sh)
    } else if sh < 32 {
        r >> sh
    } else {
        0
    }
}
