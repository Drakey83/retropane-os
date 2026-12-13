//! CELT's concealment (libopus' `celt_decode_lost`), for the 5 ms bridge
//! Opus plays when a stream leaves CELT (or a hybrid frame's upper bands)
//! with no redundant frame (RFC 6716 4.5.2).
//!
//! - **Pitch** (after a CELT frame): the history's pitch found on a
//!   half-rate copy, its last period whitened by a 24th-order LPC
//!   (Levinson on the windowed last 1,024 samples), repeated and faded by
//!   how the last two periods' energies fell, back through the LPC filter;
//!   held under the history's own level, and folded into the frame before's
//!   overlap with the pitch post-filter taken off and put back.
//! - **Noise** (after a hybrid frame): each band of noise at its last energy
//!   lowered 6.75 dB, never under the background level the frames before
//!   kept, through the usual synthesis and post-filter.
//!
//! libopus' float build is the reference; ours is integers. Each stage
//! normalizes its signal by a power of two first (the history to 19 bits,
//! the pitch search's copy to 15), takes its sums in 64 bits and its
//! Levinson recursion and correlation ratios in 128, so no step depends on
//! a level, and nothing rounds coarser than the float's 24-bit mantissa.

use super::*;

/// The pitch search's range at 48 kHz (libopus' `PLC_PITCH_LAG_MAX/MIN`).
const LAG_MAX: usize = 720;
const LAG_MIN: usize = 100;
const MAX_PERIOD: usize = 1024;
const ORDER: usize = 24;
/// Work rows, in the arena's frame buffers (idle between frames).
const SIG: usize = at::X; // the history, normalized (1,464)
const EXC: usize = SIG + 2 * LAG_MAX + ORDER; // its excitation (1,440)
const LP: usize = EXC + 2 * LAG_MAX; // the half-rate copy, then the extrapolation (1,080)
const _: () = assert!(LP + 960 + OVERLAP <= at::IY);
/// Q20 coefficients.
const QC: u32 = 20;

/// `x << s` for either sign of `s`, rounded.
fn scale(x: i64, s: i32) -> i64 {
    if s >= 0 {
        x << s
    } else {
        (x + (1 << (-s - 1))) >> -s
    }
}

/// The shift that brings `max` under `2^bits`.
fn norm_shift(max: i64, bits: i32) -> i32 {
    bits - (64 - max.max(1).leading_zeros() as i32)
}

/// Levinson-Durbin (libopus' `_celt_lpc`): `p` coefficients of the
/// prediction error filter 1 + sum a_k z^-k for the autocorrelation `ac`,
/// stopping once the error is under a thousandth of `ac[0]`; Q20 out.
#[inline(never)]
fn lpc(ac: &[i64], p: usize, out: &mut [i64]) {
    out[..p].fill(0);
    if ac[0] <= 0 {
        return;
    }
    let s = norm_shift(ac[0], 31);
    let a = |i: usize| i128::from(scale(ac[i], s));
    let mut l = [0i128; ORDER];
    let mut err = a(0);
    let thresh = err / 1000;
    for i in 0..p {
        let mut rr: i128 = l
            .iter()
            .take(i)
            .enumerate()
            .map(|(j, &v)| v * a(i - j))
            .sum();
        rr = (rr >> 30) + a(i + 1);
        let r = -((rr << 30) / err);
        l[i] = r;
        for j in 0..(i + 1) >> 1 {
            let (t1, t2) = (l[j], l[i - 1 - j]);
            l[j] = t1 + ((r * t2) >> 30);
            l[i - 1 - j] = t2 + ((r * t1) >> 30);
        }
        err -= (((r * r) >> 30) * err) >> 30;
        if err <= thresh {
            break;
        }
    }
    let lim = i128::from(i32::MAX);
    for (o, &v) in out.iter_mut().zip(l.iter()).take(p) {
        *o = (v >> (30 - QC)).clamp(-lim, lim) as i64;
    }
}

/// The ratio `a / b` (both positive, `a` at most `b`) as its square
/// root, Q30.
fn sqrt_ratio(a: i64, b: i64) -> i64 {
    let (a, b) = (i128::from(a), i128::from(b));
    // both to 63 bits first, so a << 60 cannot overflow
    let sh = (128 - b.max(1).leading_zeros() as i32 - 63).max(0);
    let (a, b) = (a >> sh, (b >> sh).max(1));
    let r = ((a << 60) / b).min(i128::from(u64::MAX >> 1));
    isqrt64(r as u64) as i64
}

/// The noise floor and lag window libopus' float build puts on an
/// autocorrelation before Levinson: ac0 x 1.0001, ac_i x (1 - (0.008 i)^2).
fn condition(ac: &mut [i64]) {
    ac[0] += ac[0] / 10_000;
    for (i, v) in ac.iter_mut().enumerate().skip(1) {
        let i = i as i64;
        // 64 i^2 / 10^6 = i^2 / 15,625, split so nothing overflows
        let (q, r) = (*v / 15_625, *v % 15_625);
        *v -= q * i * i + r * i * i / 15_625;
    }
}

/// libopus' `find_best_pitch`: the two lags whose correlation squared over
/// the energy under them is largest. `y(i)` reads the reference.
fn best_pitch(xc: &[i64], y: impl Fn(usize) -> i64, len: usize) -> [usize; 2] {
    // the correlations to 31 bits, so their squares fit the comparison
    let max = xc.iter().copied().max().unwrap_or(0);
    let s = norm_shift(max, 31).min(0);
    let mut syy: i64 = 1 + (0..len).map(|j| y(j) * y(j)).sum::<i64>();
    let mut num = [-1i128; 2];
    let mut den = [0i128; 2];
    let mut best = [0usize, 1];
    for (i, &x) in xc.iter().enumerate() {
        if x > 0 {
            let x = i128::from(scale(x, s));
            let n = x * x;
            let d = i128::from(syy);
            if n * den[1] > num[1] * d {
                if n * den[0] > num[0] * d {
                    num[1] = num[0];
                    den[1] = den[0];
                    best[1] = best[0];
                    num[0] = n;
                    den[0] = d;
                    best[0] = i;
                } else {
                    num[1] = n;
                    den[1] = d;
                    best[1] = i;
                }
            }
        }
        syy += y(i + len) * y(i + len) - y(i) * y(i);
        syy = syy.max(1);
    }
    best
}

/// The history's pitch (libopus' `celt_plc_pitch_search`): a half-rate copy
/// of every channel summed, whitened by a 4th-order LPC with a zero at
/// 0.8, searched at a quarter rate, then refined at half rate around the
/// two best lags.
#[inline(never)]
fn pitch(arena: &mut [i32], cc: usize) -> usize {
    let half = DEC_BUF / 2;
    let mut max = 1i64;
    for c in 0..cc {
        let b = at::SYN + c * SYN_LEN;
        for i in 0..DEC_BUF {
            max = max.max(i64::from(arena[b + i]).abs());
        }
    }
    // (x[-1] + 2 x[0] + x[1]) / 4 at even samples, to 15 bits
    let s = norm_shift(4 * max * cc as i64, 15);
    for i in 0..half {
        let mut v = 0i64;
        for c in 0..cc {
            let b = at::SYN + c * SYN_LEN;
            let x = |k: usize| i64::from(arena[b + k]);
            v += 2 * x(2 * i) + x(2 * i + 1) + if i > 0 { x(2 * i - 1) } else { 0 };
        }
        arena[LP + i] = scale(v, s) as i32;
    }
    macro_rules! lp {
        ($i:expr) => {
            i64::from(arena[LP + $i])
        };
    }
    let mut ac = [0i64; 5];
    for (k, a) in ac.iter_mut().enumerate() {
        *a = (k..half).map(|i| lp!(i) * lp!(i - k)).sum();
    }
    condition(&mut ac);
    let mut l = [0i64; 4];
    lpc(&ac, 4, &mut l);
    // 0.9^(k+1), then the zero at 0.8, Q20
    const BW: [i64; 4] = [943_718, 849_347, 764_412, 687_971];
    const C1: i64 = 838_861;
    for (v, &b) in l.iter_mut().zip(BW.iter()) {
        *v = (*v * b) >> QC;
    }
    let l2 = [
        l[0] + C1,
        l[1] + ((C1 * l[0]) >> QC),
        l[2] + ((C1 * l[1]) >> QC),
        l[3] + ((C1 * l[2]) >> QC),
        (C1 * l[3]) >> QC,
    ];
    let mut mem = [0i64; 5];
    for i in 0..half {
        let x = lp!(i);
        let sum = (x << QC) + (0..5).map(|k| l2[k] * mem[k]).sum::<i64>();
        mem.copy_within(0..4, 1);
        mem[0] = x;
        arena[LP + i] = ((sum + (1 << (QC - 1))) >> QC) as i32;
    }
    // libopus' pitch_search(lp + LAG_MAX / 2, lp, DEC_BUF - LAG_MAX, LAG_MAX - LAG_MIN)
    let len = DEC_BUF - LAG_MAX;
    let max_pitch = LAG_MAX - LAG_MIN;
    let x0 = LP + LAG_MAX / 2;
    let xl = |j: usize| i64::from(arena[x0 + j]);
    let yl = |j: usize| i64::from(arena[LP + j]);
    let mut xc4 = [0i64; (LAG_MAX - LAG_MIN) / 4];
    for (i, v) in xc4.iter_mut().enumerate() {
        *v = (0..len >> 2).map(|j| xl(2 * j) * yl(2 * (i + j))).sum();
    }
    let b4 = best_pitch(&xc4, |j| yl(2 * j), len >> 2);
    let mut xc = [0i64; (LAG_MAX - LAG_MIN) / 2];
    for (i, v) in xc.iter_mut().enumerate() {
        let near = |b: usize| (i as isize - 2 * b as isize).abs() <= 2;
        if near(b4[0]) || near(b4[1]) {
            *v = (0..len >> 1)
                .map(|j| xl(j) * yl(i + j))
                .sum::<i64>()
                .max(-1);
        }
    }
    let b = best_pitch(&xc, yl, len >> 1)[0];
    let mut off = 0;
    if b > 0 && b < (max_pitch >> 1) - 1 {
        let (a, m, c) = (xc[b - 1], xc[b], xc[b + 1]);
        // 0.7 in Q15
        if (c - a) > ((i128::from(m - a) * 22938) >> 15) as i64 {
            off = 1;
        } else if (a - c) > ((i128::from(m - c) * 22938) >> 15) as i64 {
            off = -1;
        }
    }
    LAG_MAX - (2 * b as isize - off) as usize
}

impl Celt {
    /// A lost frame of `n` samples per channel into the history (Q8, at
    /// `SYN + c * SYN_LEN + DEC_BUF - n`), ready for the de-emphasis:
    /// pitch-based from band 0, noise from a hybrid frame's `start`.
    pub fn conceal(&mut self, arena: &mut [i32], n: usize, cc: usize, start: usize) {
        if start == 0 {
            self.conceal_pitch(arena, n, cc);
        } else {
            self.conceal_noise(arena, n, cc, start);
        }
    }

    #[inline(never)]
    fn conceal_pitch(&mut self, arena: &mut [i32], n: usize, cc: usize) {
        let pitch = pitch(arena, cc);
        // two periods of excitation, at most 1,024 samples
        let exc_len = (2 * pitch).min(MAX_PERIOD);
        let win = arena[at::WIN..at::WIN + OVERLAP].to_vec_fixed();
        let ext_n = n + OVERLAP;
        for c in 0..cc {
            let base = at::SYN + c * SYN_LEN;
            let h0 = base + DEC_BUF - MAX_PERIOD - ORDER;
            let max = (0..MAX_PERIOD + ORDER)
                .map(|i| i64::from(arena[h0 + i]).abs())
                .max()
                .unwrap_or(0);
            let s = norm_shift(max, 22);
            for i in 0..MAX_PERIOD + ORDER {
                arena[SIG + i] = scale(i64::from(arena[h0 + i]), s) as i32;
            }
            macro_rules! sig {
                ($i:expr) => {
                    i64::from(arena[SIG + ORDER + $i])
                };
            }
            // the LPC of the last 1,024 samples, windowed at both ends
            arena.copy_within(SIG + ORDER..SIG + ORDER + MAX_PERIOD, LP);
            for (i, &w) in win.iter().enumerate() {
                let (a, b) = (LP + i, LP + MAX_PERIOD - 1 - i);
                arena[a] = mul64(i64::from(arena[a]), w) as i32;
                arena[b] = mul64(i64::from(arena[b]), w) as i32;
            }
            let mut ac = [0i64; ORDER + 1];
            for (k, a) in ac.iter_mut().enumerate() {
                let mut sum = 0i64;
                for i in k..MAX_PERIOD {
                    sum += i64::from(arena[LP + i]) * i64::from(arena[LP + i - k]);
                }
                *a = sum;
            }
            condition(&mut ac);
            let mut a = [0i64; ORDER];
            lpc(&ac, ORDER, &mut a);
            // the excitation of the last two periods
            for i in MAX_PERIOD - exc_len..MAX_PERIOD {
                let mut e = sig!(i) << QC;
                for (k, &ak) in a.iter().enumerate() {
                    e += ak * i64::from(arena[SIG + ORDER + i - 1 - k]);
                }
                arena[EXC + i] = ((e + (1 << (QC - 1))) >> QC).clamp(-(1 << 26), 1 << 26) as i32;
            }
            macro_rules! exc {
                ($i:expr) => {
                    i64::from(arena[EXC + $i])
                };
            }
            // the fade: how the last period's energy fell from the one before
            let dl = exc_len / 2;
            let energy = |from: usize| {
                let mut e = 1i64;
                for i in from..from + dl {
                    e += exc!(i) * exc!(i);
                }
                e
            };
            let e1 = energy(MAX_PERIOD - dl);
            let e2 = energy(MAX_PERIOD - 2 * dl);
            let decay = sqrt_ratio(e1.min(e2), e2);
            arena.copy_within(base + n..base + DEC_BUF, base);
            // the last period repeated, a step quieter each time, Q30
            let off = MAX_PERIOD - pitch;
            let mut att = decay;
            let mut j = 0;
            let mut s1 = 0i64;
            for i in 0..ext_n {
                if j >= pitch {
                    j -= pitch;
                    att = (att * decay) >> 30;
                }
                arena[LP + i] = ((exc!(off + j) * att) >> 30) as i32;
                let t = sig!(off + j);
                s1 += t * t;
                j += 1;
            }
            // back through the LPC filter, from the history's last samples
            let mut s2 = 0i64;
            for i in 0..ext_n {
                let mut acc = i64::from(arena[LP + i]) << QC;
                for (k, &ak) in a.iter().enumerate() {
                    let y = if i > k {
                        i64::from(arena[LP + i - 1 - k])
                    } else {
                        sig!(MAX_PERIOD + i - 1 - k)
                    };
                    acc -= ak * y;
                }
                let y = ((acc + (1 << (QC - 1))) >> QC).clamp(-(1 << 26), 1 << 26);
                arena[LP + i] = y as i32;
                s2 += y * y;
            }
            // never louder than the history: silence if it blew up, else
            // its level held to the history's, eased in over the overlap
            if i128::from(s1) * 5 <= i128::from(s2) {
                arena[LP..LP + ext_n].fill(0);
            } else if s1 < s2 {
                let ratio = sqrt_ratio(s1 + 1, s2 + 1);
                for i in 0..ext_n {
                    let g = if i < OVERLAP {
                        (1 << 30) - ((i64::from(win[i]) * ((1 << 30) - ratio)) >> 31)
                    } else {
                        ratio
                    };
                    arena[LP + i] = ((i64::from(arena[LP + i]) * g) >> 30) as i32;
                }
            }
            let o = base + DEC_BUF - n;
            for i in 0..ext_n {
                arena[o + i] =
                    scale(i64::from(arena[LP + i]), -s).clamp(-(1 << 29), 1 << 29) as i32;
            }
        }
    }

    #[inline(never)]
    fn conceal_noise(&mut self, arena: &mut [i32], n: usize, cc: usize, start: usize) {
        let lm = (n / SHORT).trailing_zeros() as usize;
        let end = self.end.min(NB);
        for c in 0..cc {
            let base = at::SYN + c * SYN_LEN;
            arena.copy_within(base + n..base + DEC_BUF + OVERLAP, base);
        }
        // 1.5 steps (9 dB) down from the good frame's, never under the
        // background
        let decay = 3 << (EQ - 1);
        for c in 0..cc {
            for i in start..end {
                let k = c * NB + i;
                self.old_e[k] = (self.old_e[k] - decay).max(self.bg[k]);
            }
        }
        let mut seed = self.rng;
        for c in 0..cc {
            for i in start..end {
                let from = at::X + n * c + (eb(i) << lm);
                let len = (eb(i + 1) - eb(i)) << lm;
                for v in &mut arena[from..from + len] {
                    seed = lcg(seed);
                    *v = (seed as i32) >> 20;
                }
                renormalise(&mut arena[from..from + len], 32768);
            }
        }
        self.rng = seed;
        self.synthesis(arena, start, end, cc, cc, false, lm, n, false);
        let win = arena[at::WIN..at::WIN + OVERLAP].to_vec_fixed();
        self.pf_period = self.pf_period.max(MIN_PERIOD);
        self.pf_period_old = self.pf_period_old.max(MIN_PERIOD);
        for c in 0..cc {
            let o = at::SYN + c * SYN_LEN + DEC_BUF - n;
            comb_filter(
                arena,
                o,
                self.pf_period_old,
                self.pf_period,
                SHORT,
                self.pf_gain_old,
                self.pf_gain,
                self.pf_tapset_old,
                self.pf_tapset,
                &win,
            );
            if lm != 0 {
                comb_filter(
                    arena,
                    o + SHORT,
                    self.pf_period,
                    self.pf_period,
                    n - SHORT,
                    self.pf_gain,
                    self.pf_gain,
                    self.pf_tapset,
                    self.pf_tapset,
                    &win,
                );
            }
        }
        self.pf_period_old = self.pf_period;
        self.pf_gain_old = self.pf_gain;
        self.pf_tapset_old = self.pf_tapset;
    }
}

/// `v` times a Q31 window value.
fn mul64(v: i64, w: i32) -> i64 {
    (v * i64::from(w) + (1 << 30)) >> 31
}
