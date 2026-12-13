//! SILK's concealment and comfort noise (libopus' `silk/PLC.c` and
//! `silk/CNG.c`, fixed point to the bit, as libopus' decoder always is).
//!
//! An Ogg file loses no packets, so the decoder conceals only where Opus
//! itself asks for it: a switch from SILK or hybrid to CELT with no
//! redundant frame (RFC 6716 4.5.2) bridges its first 5 ms with SILK's
//! guess at what came next, faded into CELT's start. That guess is made
//! from what every good frame leaves (`update`): the strongest pitch pulse
//! of its last subframes, its LPC filter, gains and excitation, and the
//! comfort noise's smoothed spectrum of the quiet frames.
//!
//! The glue step (`silk_PLC_glue_frames`, an energy match on the first good
//! frame after a concealed one) never runs here: after a concealed frame
//! CELT plays, and SILK comes back reset.

use super::*;

/// The concealed pitch gain's bounds, Q14 (0.7 and 0.95).
const PITCH_GAIN_MIN: i32 = 11469;
const PITCH_GAIN_MAX: i32 = 15565;
/// The concealment's random excitation is read from the last 128 samples.
const RAND_BUF: i32 = 128;
/// The harmonic and random parts' fade per subframe, Q15: the first lost
/// frame's, then every later one's.
const HARM_ATT: [i32; 2] = [32440, 31130];
const RAND_ATT_V: [i32; 2] = [31130, 26214];
const RAND_ATT_UV: [i32; 2] = [32440, 29491];

/// The concealment's state, carried from good frame to good frame.
#[derive(Clone, Copy)]
pub(super) struct Plc {
    fs: usize,
    pitch_q8: i32,
    ltp: [i32; 5],
    lpc: [i32; MAX_ORDER],
    seed: i32,
    scale_q14: i32,
    ltp_scale: i32,
    gain: [i32; 2],
    /// The last good frame's subframes and their length.
    nb: usize,
    subfr: usize,
}

/// The comfort noise's state.
#[derive(Clone, Copy)]
pub(super) struct Cng {
    fs: usize,
    nlsf: [i32; MAX_ORDER],
    gain: i32,
    seed: i32,
    state: [i32; MAX_ORDER],
}

impl Plc {
    pub(super) const fn new() -> Self {
        Self {
            fs: 0,
            pitch_q8: 0,
            ltp: [0; 5],
            lpc: [0; MAX_ORDER],
            seed: 0,
            scale_q14: 0,
            ltp_scale: 0,
            gain: [0; 2],
            nb: 2,
            subfr: 20,
        }
    }
}

impl Cng {
    pub(super) const fn new() -> Self {
        Self {
            fs: 0,
            nlsf: [0; MAX_ORDER],
            gain: 0,
            seed: 0,
            state: [0; MAX_ORDER],
        }
    }
}

/// `silk_PLC`'s rate check: a new internal rate starts the state over.
fn check_fs(ch: &mut Chan) {
    if ch.fs_khz != ch.plc.fs {
        ch.plc.pitch_q8 = (ch.frame as i32) << 7;
        ch.plc.gain = [1 << 16; 2];
        ch.plc.nb = 2;
        ch.plc.subfr = 20;
        ch.plc.fs = ch.fs_khz;
    }
}

/// After a good frame (`silk_PLC_update`): its strongest pitch pulse among
/// the last subframes, one centre tap held to 0.7..0.95, or for an
/// unvoiced frame the longest lag and no LTP; its filter, gains and
/// excitation.
#[inline(never)]
pub(super) fn update(ch: &mut Chan, arena: &mut [i32], b: usize, kind: usize, p: &Params) {
    check_fs(ch);
    let (nb, subfr) = (ch.nb_subfr, ch.subfr);
    let plc = &mut ch.plc;
    if kind == 2 {
        let mut gain = 0;
        let mut j = 0;
        while j * subfr < p.pitch[nb - 1] as usize {
            if j == nb {
                break;
            }
            let k = nb - 1 - j;
            let t: i32 = p.b[k * 5..k * 5 + 5].iter().sum();
            if t > gain {
                gain = t;
                plc.ltp.copy_from_slice(&p.b[k * 5..k * 5 + 5]);
                plc.pitch_q8 = p.pitch[k] << 8;
            }
            j += 1;
        }
        plc.ltp = [0; 5];
        plc.ltp[2] = gain;
        if gain < PITCH_GAIN_MIN {
            let s = (PITCH_GAIN_MIN << 10) / gain.max(1);
            for t in plc.ltp.iter_mut() {
                *t = smulbb(*t, s) >> 10;
            }
        } else if gain > PITCH_GAIN_MAX {
            let s = (PITCH_GAIN_MAX << 14) / gain.max(1);
            for t in plc.ltp.iter_mut() {
                *t = smulbb(*t, s) >> 14;
            }
        }
    } else {
        plc.pitch_q8 = ((ch.fs_khz * 18) << 8) as i32;
        plc.ltp = [0; 5];
    }
    plc.lpc[..ch.order].copy_from_slice(&p.a[1][..ch.order]);
    plc.ltp_scale = p.ltp_scale;
    plc.gain = [p.gains[nb - 2], p.gains[nb - 1]];
    plc.nb = nb;
    plc.subfr = subfr;
    arena.copy_within(W_EXC..W_EXC + ch.frame, b + EXC);
}

/// `silk_sum_sqr_shift`: the energy of `x` and the shift that keeps it in
/// 31 bits.
fn sum_sqr_shift(x: &[i32]) -> (i32, i32) {
    let len = x.len();
    let pass = |shft: u32| {
        let mut nrg = 0u32;
        let mut i = 0;
        while i + 1 < len {
            let t = (x[i] * x[i]) as u32;
            let t = t.wrapping_add((x[i + 1] * x[i + 1]) as u32);
            nrg = nrg.wrapping_add(t >> shft);
            i += 2;
        }
        if i < len {
            nrg = nrg.wrapping_add(((x[i] * x[i]) as u32) >> shft);
        }
        nrg
    };
    let shft = 31 - (len as u32).leading_zeros();
    let nrg = pass(shft).wrapping_add(len as u32);
    let shft = (shft as i32 + 3 - nrg.leading_zeros() as i32).max(0);
    (pass(shft as u32) as i32, shft)
}

/// `silk_bwexpander` (16-bit coefficients, rounded).
fn bwexpander16(a: &mut [i32], mut chirp: i32) {
    let less = chirp - 65536;
    let d = a.len();
    for v in a.iter_mut().take(d - 1) {
        *v = rround(chirp.wrapping_mul(*v), 16);
        chirp += rround(chirp.wrapping_mul(less), 16);
    }
    a[d - 1] = rround(chirp.wrapping_mul(a[d - 1]), 16);
}

fn rand(seed: i32) -> i32 {
    seed.wrapping_mul(196_314_165).wrapping_add(907_633_515)
}

/// A lost frame (`silk_PLC_conceal`) into `arena[out..out + frame]`: the
/// last pitch pulse repeated through its fading LTP tap, random
/// excitation from the last frame's quieter end, both through the last
/// LPC filter widened a little; the lag drifts 1% longer a subframe.
/// Returns the last lag.
#[inline(never)]
pub(super) fn conceal(ch: &mut Chan, arena: &mut [i32], b: usize, out: usize) -> i32 {
    check_fs(ch);
    let (nb, subfr, frame, ltp_mem, order) =
        (ch.nb_subfr, ch.subfr, ch.frame, ch.ltp_mem, ch.order);
    let first_loss = ch.loss == 0;
    let voiced = ch.prev_type == 2;
    let plc = &mut ch.plc;
    let gain_q10 = [plc.gain[0] >> 6, plc.gain[1] >> 6];
    if ch.first {
        plc.lpc = [0; MAX_ORDER];
    }
    // the last two subframes' excitation at their gains: the quieter one
    // feeds the noise
    // (libopus compares this frame's first two subframes of the last
    // excitation, and reads the noise from the last frame's own end)
    let mut buf = [0i32; 160];
    for k in 0..2 {
        for i in 0..subfr {
            let e = arena[b + EXC + i + (k + nb - 2) * subfr];
            buf[k * subfr + i] = sat16(smulww(e, gain_q10[k]) >> 8);
        }
    }
    let (e1, s1) = sum_sqr_shift(&buf[..subfr]);
    let (e2, s2) = sum_sqr_shift(&buf[subfr..2 * subfr]);
    let rand_at = if e1 >> s2 < e2 >> s1 {
        ((plc.nb * plc.subfr) as i32 - plc.subfr as i32 - RAND_BUF).max(0)
    } else {
        ((plc.nb * plc.subfr) as i32 - RAND_BUF).max(0)
    } as usize;
    let rand_at = b + EXC + rand_at;
    let mut taps = plc.ltp;
    let mut rand_scale = plc.scale_q14;
    let k = usize::from(!first_loss);
    let harm_gain = HARM_ATT[k];
    let mut rand_gain = if voiced {
        RAND_ATT_V[k]
    } else {
        RAND_ATT_UV[k]
    };
    bwexpander16(&mut plc.lpc[..order], 64881);
    let a = {
        let mut a = [0i32; MAX_ORDER];
        a[..order].copy_from_slice(&plc.lpc[..order]);
        a
    };
    if first_loss {
        rand_scale = 1 << 14;
        if voiced {
            rand_scale -= taps.iter().sum::<i32>();
            rand_scale = rand_scale.max(3277);
            rand_scale = smulbb(rand_scale, plc.ltp_scale) >> 14;
        } else {
            let inv = inverse_pred_gain(&a[..order]);
            let down = inv.clamp((1 << 30) >> 8, (1 << 30) >> 3) << 3;
            rand_gain = smulwb(down, rand_gain) >> 14;
        }
    }
    let mut seed = plc.seed;
    let mut lag = rround(plc.pitch_q8, 8) as usize;
    let mut buf_idx = ltp_mem;
    // rewhiten the history
    let start = ltp_mem - lag - order - 2;
    analysis(
        arena,
        W_SLTP + start,
        b + OUT_BUF + start,
        &a,
        ltp_mem - start,
        order,
    );
    let inv_gain = inverse32_varq(plc.gain[1], 46).min(i32::MAX >> 1);
    for i in start + order..ltp_mem {
        arena[W_SLTP_Q15 + i] = smulwb(inv_gain, arena[W_SLTP + i]);
    }
    // long-term synthesis
    for _ in 0..nb {
        let from = W_SLTP_Q15 + buf_idx - lag + 2;
        for pl in from..from + subfr {
            let mut pred = 2;
            for (t, &bt) in taps.iter().enumerate() {
                pred = smlawb(pred, arena[pl - t], bt);
            }
            seed = rand(seed);
            let idx = ((seed >> 25) & (RAND_BUF - 1)) as usize;
            arena[W_SLTP_Q15 + buf_idx] =
                smlawb(pred, arena[rand_at + idx], rand_scale).wrapping_shl(2);
            buf_idx += 1;
        }
        for t in taps.iter_mut() {
            *t = smulbb(harm_gain, *t) >> 15;
        }
        rand_scale = smulbb(rand_scale, rand_gain) >> 15;
        plc.pitch_q8 = smlawb(plc.pitch_q8, plc.pitch_q8, 655);
        plc.pitch_q8 = plc.pitch_q8.min(((18 * ch.fs_khz) << 8) as i32);
        lag = rround(plc.pitch_q8, 8) as usize;
    }
    // short-term synthesis
    let lpc_at = W_SLTP_Q15 + ltp_mem - MAX_ORDER;
    arena.copy_within(b + SLPC..b + SLPC + MAX_ORDER, lpc_at);
    for i in 0..frame {
        let mut pred = (order >> 1) as i32;
        for (j, &aj) in a.iter().enumerate().take(order) {
            pred = smlawb(pred, arena[lpc_at + MAX_ORDER + i - j - 1], aj);
        }
        let v = arena[lpc_at + MAX_ORDER + i].saturating_add(lshift_sat(pred, 4));
        arena[lpc_at + MAX_ORDER + i] = v;
        arena[out + i] = sat16(rround(smulww(v, gain_q10[1]), 8));
    }
    arena.copy_within(lpc_at + frame..lpc_at + frame + MAX_ORDER, b + SLPC);
    plc.seed = seed;
    plc.scale_q14 = rand_scale;
    plc.ltp = taps;
    lag as i32
}

/// `silk_SQRT_APPROX`.
fn sqrt_approx(x: i32) -> i32 {
    if x <= 0 {
        return 0;
    }
    let lz = x.leading_zeros() as i32;
    let frac = x.rotate_right((24 - lz).rem_euclid(32) as u32) & 0x7F;
    let mut y = if lz & 1 != 0 { 32768 } else { 46214 };
    y >>= lz >> 1;
    smlawb(y, y, smulbb(213, frac))
}

/// Comfort noise (`silk_CNG`): a good quiet frame (no voice activity)
/// moves the noise's smoothed spectrum and level toward its own and keeps
/// its loudest subframe's excitation; a lost frame gets that noise added
/// under the concealment, at the level the concealment lacks.
#[inline(never)]
pub(super) fn cng(ch: &mut Chan, arena: &mut [i32], b: usize, out: usize, p: Option<&Params>) {
    let (order, frame, subfr, nb) = (ch.order, ch.frame, ch.subfr, ch.nb_subfr);
    let c = &mut ch.cng;
    if ch.fs_khz != c.fs {
        let step = 32767 / (order as i32 + 1);
        for (i, v) in c.nlsf.iter_mut().enumerate().take(order) {
            *v = step * (i as i32 + 1);
        }
        c.gain = 0;
        c.seed = 3_176_576;
        c.fs = ch.fs_khz;
    }
    if let Some(p) = p
        && ch.loss == 0
        && ch.prev_type == 0
    {
        for i in 0..order {
            let prev = arena[b + PREV_NLSF + i];
            c.nlsf[i] += smulwb(prev - c.nlsf[i], 16348);
        }
        let mut best = 0;
        let mut max = 0;
        for (i, &g) in p.gains.iter().enumerate().take(nb) {
            if g > max {
                max = g;
                best = i;
            }
        }
        arena.copy_within(
            b + CNG_EXC..b + CNG_EXC + (nb - 1) * subfr,
            b + CNG_EXC + subfr,
        );
        arena.copy_within(
            b + EXC + best * subfr..b + EXC + (best + 1) * subfr,
            b + CNG_EXC,
        );
        for &g in p.gains.iter().take(nb) {
            c.gain += smulwb(g - c.gain, 4634);
            if smulww(c.gain, 46396) > g {
                c.gain = g;
            }
        }
    }
    if ch.loss == 0 {
        c.state[..order].fill(0);
        return;
    }
    let mut g = smulww(ch.plc.scale_q14, ch.plc.gain[1]);
    if g >= 1 << 21 || c.gain > 1 << 23 {
        g = smultt(g, g);
        g = smultt(c.gain, c.gain).wrapping_sub(g.wrapping_shl(5));
        g = sqrt_approx(g).wrapping_shl(16);
    } else {
        g = smulww(g, g);
        g = smulww(c.gain, c.gain).wrapping_sub(g.wrapping_shl(5));
        g = sqrt_approx(g).wrapping_shl(8);
    }
    let gain_q10 = g >> 6;
    let mut sig = [0i32; MAX_ORDER + 320];
    let mut mask = 255usize;
    while mask > frame {
        mask >>= 1;
    }
    let mut seed = c.seed;
    for v in sig[MAX_ORDER..MAX_ORDER + frame].iter_mut() {
        seed = rand(seed);
        *v = arena[b + CNG_EXC + ((seed >> 24) as usize & mask)];
    }
    c.seed = seed;
    let mut a = [0i32; MAX_ORDER];
    nlsf2a(&c.nlsf, order, &mut a);
    sig[..MAX_ORDER].copy_from_slice(&c.state);
    for i in 0..frame {
        let mut pred = (order >> 1) as i32;
        for (j, &aj) in a.iter().enumerate().take(order) {
            pred = smlawb(pred, sig[MAX_ORDER + i - j - 1], aj);
        }
        sig[MAX_ORDER + i] = sig[MAX_ORDER + i].saturating_add(lshift_sat(pred, 4));
        let s = sat16(rround(smulww(sig[MAX_ORDER + i], gain_q10), 8));
        arena[out + i] = sat16(arena[out + i] + s);
    }
    c.state.copy_from_slice(&sig[frame..frame + MAX_ORDER]);
}

fn smultt(a: i32, b: i32) -> i32 {
    (a >> 16).wrapping_mul(b >> 16)
}
