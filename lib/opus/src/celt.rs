//! CELT (RFC 6716 4.3): Opus' transform layer, every frame size (2.5 to
//! 20 ms), mono and stereo, bands `start` to `end`.
//!
//! Two kinds of arithmetic, kept apart:
//! - **What the bitstream means** (energy symbols, the allocation, band
//!   splits, the stereo angle, pulses, folding's seed) is the standard's
//!   integer arithmetic to the bit, since the encoder made its choices by
//!   it: `bitexact_cos`, `bitexact_log2tan`, the pulse cache, CWRS.
//! - **The signal** is ours: unit vectors in Q24 (libopus' fixed build keeps
//!   Q14), log energies in Q16 of a 6 dB step (its Q10), gains from an
//!   integer 2^x, each frame's spectrum scaled by its loudest band to 2^26
//!   before the IMDCT (a quiet passage keeps its bits), and the output kept
//!   in Q8 through the pitch filter and de-emphasis.

use crate::range::{BITRES, Range, ilog};
use crate::tables::*;
use rp_mdct::{fft_any, sin_cos};

mod plc;

const NB: usize = 21;
/// The short MDCT's size, the overlap, and the largest LM.
const SHORT: usize = 120;
const OVERLAP: usize = 120;
const MAX_LM: usize = 3;
/// Each channel's history (the pitch filter looks back up to 1,026
/// samples) and the IMDCT's folded tail.
pub const DEC_BUF: usize = 2048;
const SYN_LEN: usize = DEC_BUF + OVERLAP;
const MAX_FINE: i32 = 8;
const FINE_OFFSET: i32 = 21;
const Q24: i32 = 1 << 24;
/// Log energies: Q16 of one 6 dB step (log2 of amplitude).
const EQ: i32 = 16;
const SPREAD_NORMAL: usize = 2;
const SPREAD_AGGRESSIVE: usize = 3;
const MIN_PERIOD: usize = 15;

/// Arena layout (words), all from the arena's start.
pub mod at {
    use super::*;
    pub const SYN: usize = 0;
    pub const TRIG: usize = SYN + 2 * SYN_LEN;
    pub const FTW: usize = TRIG + 1800;
    pub const WIN: usize = FTW + 960;
    pub const X: usize = WIN + OVERLAP;
    pub const NORM: usize = X + 2 * 960;
    pub const FREQ: usize = NORM + 2 * 8 * 78;
    pub const ZA: usize = FREQ + 960;
    pub const ZB: usize = ZA + 960;
    pub const IY: usize = ZB + 960;
    pub const TMP: usize = IY + 176;
    pub const SCRATCH: usize = TMP + 176;
    pub const END: usize = SCRATCH + 176;
}

/// The decoder's state between frames (the big buffers are the arena's).
pub struct Celt {
    pub(crate) old_e: [i32; 2 * NB],
    old_log: [i32; 2 * NB],
    old_log2: [i32; 2 * NB],
    preemph: [i32; 2],
    pf_period: usize,
    pf_period_old: usize,
    pf_gain: i32,
    pf_gain_old: i32,
    pf_tapset: usize,
    pf_tapset_old: usize,
    /// Each band's background level (the slowest the energy has been,
    /// rising a thousandth of a step a frame), and the last frame's end
    /// band: what concealment's noise is built from.
    bg: [i32; 2 * NB],
    end: usize,
    pub rng: u32,
    tables: bool,
    /// The last frame's bits used and bits held (the tests' check that the
    /// parse held to the end).
    #[cfg(test)]
    pub told: (i32, i32),
}

/// What a frame is: its bands, channels and size.
pub struct Frame {
    pub start: usize,
    pub end: usize,
    /// Channels coded (the packet's) and put out (the stream's).
    pub c: usize,
    pub cc: usize,
    /// Samples per channel at 48 kHz: 120 << LM.
    pub n: usize,
}

#[inline]
fn mul(a: i32, b: i32, s: u32) -> i32 {
    ((i64::from(a) * i64::from(b) + (1i64 << (s - 1))) >> s) as i32
}

/// FRAC_MUL16: the standard's Q15 product, rounded.
#[inline]
fn frac_mul16(a: i32, b: i32) -> i32 {
    (16384 + i32::from(a as i16) * i32::from(b as i16)) >> 15
}

fn bitexact_cos(x: i32) -> i32 {
    let tmp = (4096 + x * x) >> 13;
    let x2 = tmp;
    let x2 = (32767 - x2) + frac_mul16(x2, -7651 + frac_mul16(x2, 8277 + frac_mul16(-626, x2)));
    1 + x2
}

fn bitexact_log2tan(isin: i32, icos: i32) -> i32 {
    let lc = ilog(icos as u32);
    let ls = ilog(isin as u32);
    let icos = icos << (15 - lc);
    let isin = isin << (15 - ls);
    (ls - lc) * (1 << 11) + frac_mul16(isin, frac_mul16(isin, -2597) + 7932)
        - frac_mul16(icos, frac_mul16(icos, -2597) + 7932)
}

fn isqrt32(v: u32) -> u32 {
    let (mut g, mut val) = (0u32, v);
    let mut bshift = (ilog(v) - 1) >> 1;
    let mut b = 1u32 << bshift.max(0);
    loop {
        let t = ((g << 1) + b) << bshift;
        if t <= val {
            g += b;
            val -= t;
        }
        b >>= 1;
        bshift -= 1;
        if bshift < 0 {
            break;
        }
    }
    g
}

fn isqrt64(v: u64) -> u64 {
    if v == 0 {
        return 0;
    }
    let mut x = 1u64 << ((64 - v.leading_zeros()).div_ceil(2));
    loop {
        let y = (x + v / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// C's signed division (towards zero).
#[inline]
fn sudiv(a: i32, b: i32) -> i32 {
    a / b
}

/// 2^(x / 2^16) as (mantissa in Q30, exponent): 1.0 <= m < 2.
fn exp2(x: i32) -> (i32, i32) {
    let e = x >> EQ;
    let f = i64::from(x & ((1 << EQ) - 1));
    // 2^f = e^(f ln 2), f in [0, 1): the series to the 9th power in Q30
    const LN2_Q30: i64 = 744_261_118;
    let y = (f * LN2_Q30) >> EQ;
    let mut term = 1i64 << 30;
    let mut sum = term;
    for k in 1..=10 {
        term = ((term * y) >> 30) / k;
        sum += term;
    }
    (sum.min(i64::from(i32::MAX)) as i32, e)
}

fn lcg(seed: u32) -> u32 {
    seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
}

fn get_pulses(i: i32) -> i32 {
    if i < 8 {
        i
    } else {
        (8 + (i & 7)) << ((i >> 3) - 1)
    }
}

fn cache_row(band: usize, lm: i32) -> Option<&'static [u8]> {
    let ix = CACHE_INDEX[(lm + 1) as usize * NB + band];
    if ix < 0 {
        None
    } else {
        Some(&CACHE_BITS[ix as usize..])
    }
}

fn bits2pulses(band: usize, lm: i32, bits: i32) -> i32 {
    let Some(cache) = cache_row(band, lm) else {
        return 0;
    };
    let (mut lo, mut hi) = (0i32, i32::from(cache[0]));
    let bits = bits - 1;
    for _ in 0..6 {
        let mid = (lo + hi + 1) >> 1;
        if i32::from(cache[mid as usize]) >= bits {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let low = if lo == 0 {
        -1
    } else {
        i32::from(cache[lo as usize])
    };
    if bits - low <= i32::from(cache[hi as usize]) - bits {
        lo
    } else {
        hi
    }
}

fn pulses2bits(band: usize, lm: i32, pulses: i32) -> i32 {
    match cache_row(band, lm) {
        Some(cache) if pulses > 0 => i32::from(cache[pulses as usize]) + 1,
        _ => 0,
    }
}

fn eb(i: usize) -> usize {
    usize::from(EBANDS[i])
}

/// The scaled unit vector `x` to `gain` (Q15) / its norm.
fn renormalise(x: &mut [i32], gain: i32) {
    let e: i64 = x.iter().map(|&v| i64::from(v) * i64::from(v)).sum();
    let s = isqrt64(e as u64) as i64;
    if s == 0 {
        return;
    }
    // r = gain / s in Q(24 + 15 - 15 + 30 - 24) = x's own scale x 2^30
    let r = (i64::from(gain) << 39) / s;
    for v in x.iter_mut() {
        *v = ((i64::from(*v) * r + (1 << 29)) >> 30) as i32;
    }
}

fn haar1(x: &mut [i32], n0: usize, stride: usize) {
    const H: i32 = 1_518_500_250; // 1/sqrt 2 in Q31
    for i in 0..stride {
        for j in 0..n0 / 2 {
            let (a, b) = (x[stride * 2 * j + i], x[stride * (2 * j + 1) + i]);
            x[stride * 2 * j + i] = mul(a.wrapping_add(b), H, 31);
            x[stride * (2 * j + 1) + i] = mul(a.wrapping_sub(b), H, 31);
        }
    }
}

fn ordery(stride: usize) -> &'static [u8] {
    &ORDERY[stride - 2..]
}

fn deinterleave(x: &mut [i32], tmp: &mut [i32], n0: usize, stride: usize, hadamard: bool) {
    let n = n0 * stride;
    for i in 0..stride {
        let row = if hadamard {
            usize::from(ordery(stride)[i])
        } else {
            i
        };
        for j in 0..n0 {
            tmp[row * n0 + j] = x[j * stride + i];
        }
    }
    x[..n].copy_from_slice(&tmp[..n]);
}

fn interleave(x: &mut [i32], tmp: &mut [i32], n0: usize, stride: usize, hadamard: bool) {
    let n = n0 * stride;
    for i in 0..stride {
        let row = if hadamard {
            usize::from(ordery(stride)[i])
        } else {
            i
        };
        for j in 0..n0 {
            tmp[j * stride + i] = x[row * n0 + j];
        }
    }
    x[..n].copy_from_slice(&tmp[..n]);
}

fn exp_rotation1(x: &mut [i32], len: usize, stride: usize, c: i32, s: i32) {
    if len <= stride {
        return;
    }
    for i in 0..len - stride {
        let (x1, x2) = (x[i], x[i + stride]);
        x[i + stride] = ((i64::from(c) * i64::from(x2) + i64::from(s) * i64::from(x1) + (1 << 30))
            >> 31) as i32;
        x[i] = ((i64::from(c) * i64::from(x1) - i64::from(s) * i64::from(x2) + (1 << 30)) >> 31)
            as i32;
    }
    if len < 2 * stride + 1 {
        return;
    }
    for i in (0..=len - 2 * stride - 1).rev() {
        let (x1, x2) = (x[i], x[i + stride]);
        x[i + stride] = ((i64::from(c) * i64::from(x2) + i64::from(s) * i64::from(x1) + (1 << 30))
            >> 31) as i32;
        x[i] = ((i64::from(c) * i64::from(x1) - i64::from(s) * i64::from(x2) + (1 << 30)) >> 31)
            as i32;
    }
}

/// The spreading rotation undone (dir -1, the decoder's).
fn exp_rotation(x: &mut [i32], len: usize, stride: usize, k: i32, spread: usize) {
    const FACTOR: [i32; 3] = [15, 10, 5];
    if 2 * k as usize >= len || spread == 0 {
        return;
    }
    let factor = FACTOR[spread - 1];
    // gain = len / (len + factor K), theta = gain^2 / 2: as a turn of the
    // circle that is theta / 4, and theta in Q30 is that turn in 2^32ths
    let gain = ((len as i64) << 30) / (len as i64 + i64::from(factor * k));
    let theta = (gain * gain) >> 31;
    let (s, c) = sin_cos(theta as u32);
    let mut stride2 = 0;
    if len >= 8 * stride {
        stride2 = 1;
        while (stride2 * stride2 + stride2) * stride + (stride >> 2) < len {
            stride2 += 1;
        }
    }
    let l = len / stride;
    for i in 0..stride {
        let v = &mut x[i * l..(i + 1) * l];
        if stride2 > 0 {
            exp_rotation1(v, l, stride2, s, c);
        }
        exp_rotation1(v, l, 1, c, s);
    }
}

/// The pulses' index into a vector (CWRS, RFC 6716 4.3.4.2), the row of
/// U(n, k) made as it goes rather than kept as libopus' 5 KB table.
fn decode_pulses(y: &mut [i32], n: usize, k: usize, u: &mut [u32], ec: &mut Range) -> i64 {
    // ncwrs_urow
    let len = k + 2;
    u[0] = 0;
    u[1] = 1;
    for (kk, v) in u.iter_mut().enumerate().take(len).skip(2) {
        *v = ((kk << 1) - 1) as u32;
    }
    for _ in 2..n {
        // unext(u + 1, k + 1, 1)
        let mut ui0 = 1u32;
        let ui = &mut u[1..];
        for j in 1..k + 1 {
            let ui1 = ui[j].wrapping_add(ui[j - 1]).wrapping_add(ui0);
            ui[j - 1] = ui0;
            ui0 = ui1;
        }
        ui[k] = ui0;
    }
    let total = u[k].wrapping_add(u[k + 1]);
    let mut i = if total > 1 { ec.uint(total) } else { 0 };
    // cwrsi
    let mut k = k;
    let mut yy = 0i64;
    for yj_out in y.iter_mut().take(n) {
        let p = u[k + 1];
        let s: i32 = if i >= p { -1 } else { 0 };
        if s != 0 {
            i -= p;
        }
        let mut yj = k as i32;
        let mut p = u[k];
        while p > i {
            k -= 1;
            p = u[k];
        }
        i -= p;
        yj -= k as i32;
        let yj = (yj + s) ^ s;
        *yj_out = yj;
        yy += i64::from(yj) * i64::from(yj);
        // uprev(u, k + 2, 0)
        let mut ui0 = 0u32;
        for j in 1..k + 2 {
            let ui1 = u[j].wrapping_sub(u[j - 1]).wrapping_sub(ui0);
            u[j - 1] = ui0;
            ui0 = ui1;
        }
        u[k + 1] = ui0;
    }
    yy
}

/// What the bands share as they are decoded.
struct Bands<'e, 'b> {
    ec: &'e mut Range<'b>,
    remaining: i32,
    seed: u32,
    spread: usize,
    tf_change: i32,
    intensity: usize,
    band: usize,
    iy: &'e mut [i32],
    u: &'e mut [u32],
    tmp: &'e mut [i32],
}

struct Split {
    inv: bool,
    imid: i32,
    iside: i32,
    delta: i32,
    itheta: i32,
    qalloc: i32,
}

fn compute_qn(n: usize, b: i32, offset: i32, pulse_cap: i32, stereo: bool) -> i32 {
    let mut n2 = 2 * n as i32 - 1;
    if stereo && n == 2 {
        n2 -= 1;
    }
    let qb = sudiv(b + n2 * offset, n2);
    let qb = qb.min(b - pulse_cap - (4 << BITRES)).min(8 << BITRES);
    if qb < (1 << BITRES >> 1) {
        1
    } else {
        let qn = EXP2_8[(qb & 7) as usize] >> (14 - (qb >> BITRES));
        ((qn + 1) >> 1) << 1
    }
}

impl Bands<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn compute_theta(
        &mut self,
        n: usize,
        b: &mut i32,
        bb: usize,
        b0: usize,
        lm: i32,
        stereo: bool,
        fill: &mut u32,
    ) -> Split {
        let i = self.band;
        let pulse_cap = i32::from(LOGN[i]) + lm * (1 << BITRES);
        let offset = (pulse_cap >> 1) - if stereo && n == 2 { 16 } else { 4 };
        let mut qn = compute_qn(n, *b, offset, pulse_cap, stereo);
        if stereo && i >= self.intensity {
            qn = 1;
        }
        let tell = self.ec.tell_frac();
        let mut itheta = 0i32;
        let mut inv = false;
        if qn != 1 {
            let qn = qn as u32;
            if stereo && n > 2 {
                let p0 = 3u32;
                let x0 = qn / 2;
                let ft = p0 * (x0 + 1) + x0;
                let fs = self.ec.decode(ft);
                let x = if fs < (x0 + 1) * p0 {
                    fs / p0
                } else {
                    x0 + 1 + (fs - (x0 + 1) * p0)
                };
                let (fl, fh) = if x <= x0 {
                    (p0 * x, p0 * (x + 1))
                } else {
                    ((x - 1 - x0) + (x0 + 1) * p0, (x - x0) + (x0 + 1) * p0)
                };
                self.ec.update(fl, fh, ft);
                itheta = x as i32;
            } else if b0 > 1 || stereo {
                itheta = self.ec.uint(qn + 1) as i32;
            } else {
                let h = qn >> 1;
                let ft = (h + 1) * (h + 1);
                let fm = self.ec.decode(ft);
                let (fl, fs);
                if fm < (h * (h + 1)) >> 1 {
                    let t = (isqrt32(8 * fm + 1) - 1) >> 1;
                    itheta = t as i32;
                    fs = t + 1;
                    fl = (t * (t + 1)) >> 1;
                } else {
                    let t = (2 * (qn + 1) - isqrt32(8 * (ft - fm - 1) + 1)) >> 1;
                    itheta = t as i32;
                    fs = qn + 1 - t;
                    fl = ft - (((qn + 1 - t) * (qn + 2 - t)) >> 1);
                }
                self.ec.update(fl, fl + fs, ft);
            }
            itheta = ((itheta as u32 * 16384) / qn) as i32;
        } else if stereo {
            if *b > 2 << BITRES && self.remaining > 2 << BITRES {
                inv = self.ec.bit_logp(2);
            }
            itheta = 0;
        }
        let qalloc = self.ec.tell_frac() - tell;
        *b -= qalloc;
        let (imid, iside, delta);
        if itheta == 0 {
            imid = 32767;
            iside = 0;
            *fill &= (1 << bb) - 1;
            delta = -16384;
        } else if itheta == 16384 {
            imid = 0;
            iside = 32767;
            *fill &= ((1 << bb) - 1) << bb;
            delta = 16384;
        } else {
            imid = bitexact_cos(itheta);
            iside = bitexact_cos(16384 - itheta);
            delta = frac_mul16(((n as i32) - 1) << 7, bitexact_log2tan(iside, imid));
        }
        Split {
            inv,
            imid,
            iside,
            delta,
            itheta,
            qalloc,
        }
    }

    fn quant_band_n1(
        &mut self,
        x: &mut [i32],
        y: Option<&mut [i32]>,
        lowband_out: Option<&mut [i32]>,
    ) -> u32 {
        let one = |ch: &mut [i32], s: &mut Self| {
            let mut sign = 0;
            if s.remaining >= 1 << BITRES {
                sign = s.ec.bits(1);
                s.remaining -= 1 << BITRES;
            }
            ch[0] = if sign != 0 { -Q24 } else { Q24 };
        };
        one(x, self);
        if let Some(y) = y {
            one(y, self);
        }
        if let Some(lo) = lowband_out {
            lo[0] = x[0];
        }
        1
    }

    /// One band (or a split half of one), mono, recursively split while
    /// it holds more bits than a codebook can use.
    #[allow(clippy::too_many_arguments)]
    fn quant_partition(
        &mut self,
        x: &mut [i32],
        n: usize,
        b: i32,
        bb: usize,
        lowband: Option<&[i32]>,
        lm: i32,
        gain: i32,
        fill: u32,
    ) -> u32 {
        let i = self.band;
        let b0 = bb;
        let split = lm != -1
            && n > 2
            && cache_row(i, lm).is_some_and(|c| b > i32::from(c[usize::from(c[0])]) + 12);
        if split {
            let n = n >> 1;
            let lm = lm - 1;
            let mut fill = fill;
            if bb == 1 {
                fill = (fill & 1) | (fill << 1);
            }
            let bb = (bb + 1) >> 1;
            let mut b = b;
            let sc = self.compute_theta(n, &mut b, bb, b0, lm, false, &mut fill);
            let (mid, side) = (sc.imid, sc.iside);
            let mut delta = sc.delta;
            if b0 > 1 && (sc.itheta & 0x3fff) != 0 {
                if sc.itheta > 8192 {
                    delta -= delta >> (4 - lm);
                } else {
                    delta = (delta + ((n as i32) << BITRES >> (5 - lm))).min(0);
                }
            }
            let mut mbits = ((b - delta) / 2).min(b).max(0);
            let mut sbits = b - mbits;
            self.remaining -= sc.qalloc;
            let (xa, ya) = x.split_at_mut(n);
            let next_lowband2 = lowband.map(|l| &l[n..]);
            let mut rebalance = self.remaining;
            let gm = mul(gain, mid, 15);
            let gs = mul(gain, side, 15);

            let cm = if mbits >= sbits {
                let c0 = self.quant_partition(xa, n, mbits, bb, lowband, lm, gm, fill);
                rebalance = mbits - (rebalance - self.remaining);
                if rebalance > 3 << BITRES && sc.itheta != 0 {
                    sbits += rebalance - (3 << BITRES);
                }
                c0 | (self.quant_partition(ya, n, sbits, bb, next_lowband2, lm, gs, fill >> bb)
                    << (b0 >> 1))
            } else {
                let c0 = self.quant_partition(ya, n, sbits, bb, next_lowband2, lm, gs, fill >> bb)
                    << (b0 >> 1);
                rebalance = sbits - (rebalance - self.remaining);
                if rebalance > 3 << BITRES && sc.itheta != 16384 {
                    mbits += rebalance - (3 << BITRES);
                }
                c0 | self.quant_partition(xa, n, mbits, bb, lowband, lm, gm, fill)
            };
            return cm;
        }
        let mut q = bits2pulses(i, lm, b);
        let mut curr = pulses2bits(i, lm, q);
        self.remaining -= curr;
        while self.remaining < 0 && q > 0 {
            self.remaining += curr;
            q -= 1;
            curr = pulses2bits(i, lm, q);
            self.remaining -= curr;
        }
        if q != 0 {
            let k = get_pulses(q) as usize;
            let yy = decode_pulses(self.iy, n, k, self.u, self.ec);
            // normalise_residual: iy x gain / sqrt(yy), in Q24
            let s = isqrt64((yy as u64) << 32) as i64; // sqrt(yy) in Q16
            if s > 0 {
                // gain (Q15) x 2^41 / sqrt(yy) (Q16): the ratio x 2^40, so
                // each pulse count x r >> 16 is in Q24
                let r = (i64::from(gain) << 41) / s;
                for j in 0..n {
                    x[j] = ((i64::from(self.iy[j]) * r + (1 << 15)) >> 16) as i32;
                }
            }
            exp_rotation(x, n, bb, k as i32, self.spread);
            if bb <= 1 {
                return 1;
            }
            let n0 = n / bb;
            let mut cm = 0;
            for blk in 0..bb {
                if self.iy[blk * n0..(blk + 1) * n0].iter().any(|&v| v != 0) {
                    cm |= 1 << blk;
                }
            }
            return cm;
        }
        let mask = ((1u64 << bb) - 1) as u32;
        let fill = fill & mask;
        if fill == 0 {
            x[..n].fill(0);
            return 0;
        }

        let cm = match lowband {
            None => {
                for v in x.iter_mut().take(n) {
                    self.seed = lcg(self.seed);
                    *v = (self.seed as i32) >> 20;
                }
                mask
            }
            Some(lo) => {
                // about 48 dB under the folded spectrum (RMS 1 there)
                for j in 0..n {
                    self.seed = lcg(self.seed);
                    let t = Q24 / 256;
                    x[j] = lo[j] + if self.seed & 0x8000 != 0 { t } else { -t };
                }
                fill
            }
        };
        renormalise(&mut x[..n], gain);
        cm
    }

    /// One whole band of one channel: its time-frequency changes, then
    /// [`Self::quant_partition`], then back, and the copy kept for folding.
    #[allow(clippy::too_many_arguments)]
    fn quant_band(
        &mut self,
        x: &mut [i32],
        n: usize,
        b: i32,
        bb: usize,
        lowband: Option<&mut [i32]>,
        lm: i32,
        lowband_out: Option<&mut [i32]>,
        gain: i32,
        fill: u32,
    ) -> u32 {
        let n0 = n;
        let mut n_b = n;
        let mut bb_ = bb;
        let mut b0 = bb;
        let mut time_divide = 0;
        let mut fill = fill;
        let long_blocks = b0 == 1;
        n_b /= bb_;
        if n == 1 {
            return self.quant_band_n1(x, None, lowband_out);
        }
        let mut tf_change = self.tf_change;
        let recombine = if tf_change > 0 { tf_change as usize } else { 0 };
        let mut lowband = lowband;
        const INTERLEAVE: [u32; 16] = [0, 1, 1, 1, 2, 3, 3, 3, 2, 3, 3, 3, 2, 3, 3, 3];
        for k in 0..recombine {
            if let Some(lo) = lowband.as_deref_mut() {
                haar1(lo, n >> k, 1 << k);
            }
            fill = INTERLEAVE[(fill & 0xF) as usize] | (INTERLEAVE[(fill >> 4) as usize] << 2);
        }
        bb_ >>= recombine;
        n_b <<= recombine;
        while n_b & 1 == 0 && tf_change < 0 {
            if let Some(lo) = lowband.as_deref_mut() {
                haar1(lo, n_b, bb_);
            }
            fill |= fill << bb_;
            bb_ <<= 1;
            n_b >>= 1;
            time_divide += 1;
            tf_change += 1;
        }
        b0 = bb_;
        let n_b0 = n_b;
        if b0 > 1
            && let Some(lo) = lowband.as_deref_mut()
        {
            deinterleave(lo, self.tmp, n_b >> recombine, b0 << recombine, long_blocks);
        }
        let mut cm = self.quant_partition(x, n, b, bb_, lowband.as_deref(), lm, gain, fill);
        if b0 > 1 {
            interleave(x, self.tmp, n_b >> recombine, b0 << recombine, long_blocks);
        }
        let mut n_b = n_b0;
        let mut bb_ = b0;
        for _ in 0..time_divide {
            bb_ >>= 1;
            n_b <<= 1;
            cm |= cm >> bb_;
            haar1(x, n_b, bb_);
        }
        const DEINTERLEAVE: [u32; 16] = [
            0x00, 0x03, 0x0C, 0x0F, 0x30, 0x33, 0x3C, 0x3F, 0xC0, 0xC3, 0xCC, 0xCF, 0xF0, 0xF3,
            0xFC, 0xFF,
        ];
        for k in 0..recombine {
            cm = DEINTERLEAVE[(cm & 0xF) as usize];
            haar1(x, n0 >> k, 1 << k);
        }
        bb_ <<= recombine;
        if let Some(lo) = lowband_out {
            // scaled for folding: RMS 1 per sample
            let s = isqrt64((n0 as u64) << 32) as i64; // sqrt(n0) in Q16
            for j in 0..n0 {
                lo[j] = ((i64::from(x[j]) * s + (1 << 15)) >> 16) as i32;
            }
        }
        cm & ((1u32 << bb_) - 1)
    }

    #[allow(clippy::too_many_arguments)]
    fn quant_band_stereo(
        &mut self,
        x: &mut [i32],
        y: &mut [i32],
        n: usize,
        b: i32,
        bb: usize,
        lowband: Option<&mut [i32]>,
        lm: i32,
        lowband_out: Option<&mut [i32]>,
        fill: u32,
    ) -> u32 {
        if n == 1 {
            return self.quant_band_n1(x, Some(y), lowband_out);
        }
        let orig_fill = fill;
        let mut fill = fill;
        let mut b = b;
        let sc = self.compute_theta(n, &mut b, bb, bb, lm, true, &mut fill);
        let (mid, side) = (sc.imid, sc.iside);
        let mut cm;
        if n == 2 {
            let mut mbits = b;
            let mut sbits = 0;
            if sc.itheta != 0 && sc.itheta != 16384 {
                sbits = 1 << BITRES;
            }
            mbits -= sbits;
            let c = sc.itheta > 8192;
            self.remaining -= sc.qalloc + sbits;
            let mut sign = 0;
            if sbits != 0 {
                sign = self.ec.bits(1) as i32;
            }
            let sign = 1 - 2 * sign;
            let (x2, y2) = if c {
                (&mut *y, &mut *x)
            } else {
                (&mut *x, &mut *y)
            };
            cm = self.quant_band(
                x2,
                n,
                mbits,
                bb,
                lowband,
                lm,
                lowband_out,
                1 << 15,
                orig_fill,
            );
            y2[0] = -sign * x2[1];
            y2[1] = sign * x2[0];
            x[0] = mul(mid, x[0], 15);
            x[1] = mul(mid, x[1], 15);
            y[0] = mul(side, y[0], 15);
            y[1] = mul(side, y[1], 15);
            let t = x[0];
            x[0] = t - y[0];
            y[0] += t;
            let t = x[1];
            x[1] = t - y[1];
            y[1] += t;
        } else {
            let mut mbits = ((b - sc.delta) / 2).min(b).max(0);
            let mut sbits = b - mbits;
            self.remaining -= sc.qalloc;
            let mut rebalance = self.remaining;
            if mbits >= sbits {
                cm = self.quant_band(x, n, mbits, bb, lowband, lm, lowband_out, 1 << 15, fill);
                rebalance = mbits - (rebalance - self.remaining);
                if rebalance > 3 << BITRES && sc.itheta != 0 {
                    sbits += rebalance - (3 << BITRES);
                }
                cm |= self.quant_band(y, n, sbits, bb, None, lm, None, side, fill >> bb);
            } else {
                cm = self.quant_band(y, n, sbits, bb, None, lm, None, side, fill >> bb);
                rebalance = sbits - (rebalance - self.remaining);
                if rebalance > 3 << BITRES && sc.itheta != 16384 {
                    mbits += rebalance - (3 << BITRES);
                }
                cm |= self.quant_band(x, n, mbits, bb, lowband, lm, lowband_out, 1 << 15, fill);
            }
            stereo_merge(x, y, mid, n);
        }
        if sc.inv {
            for v in y.iter_mut().take(n) {
                *v = -*v;
            }
        }
        cm
    }
}

/// Mid and side (side already scaled) back to left and right.
fn stereo_merge(x: &mut [i32], y: &mut [i32], mid: i32, n: usize) {
    // in Q24: xp = mid <X, Y>, side = <Y, Y>
    let mut xp = 0i64;
    let mut side = 0i64;
    for j in 0..n {
        xp += i64::from(y[j]) * i64::from(x[j]);
        side += i64::from(y[j]) * i64::from(y[j]);
    }
    // to Q32 from Q48
    let xp = ((xp >> 16) * i64::from(mid)) >> 15;
    let side = side >> 16;
    let m2 = (i64::from(mid) * i64::from(mid)) << 2; // mid^2 in Q32 (mid Q15)
    let el = m2 + side - 2 * xp;
    let er = m2 + side + 2 * xp;
    let floor = (6e-4 * 4_294_967_296.0) as i64;
    if er < floor || el < floor {
        y[..n].copy_from_slice(&x[..n]);
        return;
    }
    // 1 / sqrt(E) with E in Q32: sqrt in Q16, gains in Q30
    let lg = (1i64 << 46) / isqrt64(el as u64) as i64;
    let rg = (1i64 << 46) / isqrt64(er as u64) as i64;
    for j in 0..n {
        let l = mul(mid, x[j], 15);
        let r = y[j];
        x[j] = ((i64::from(l - r) * lg + (1 << 29)) >> 30) as i32;
        y[j] = ((i64::from(l + r) * rg + (1 << 29)) >> 30) as i32;
    }
}

impl Celt {
    pub const fn new() -> Self {
        Self {
            old_e: [0; 2 * NB],
            old_log: [-28 << EQ; 2 * NB],
            old_log2: [-28 << EQ; 2 * NB],
            preemph: [0; 2],
            pf_period: 0,
            pf_period_old: 0,
            pf_gain: 0,
            pf_gain_old: 0,
            pf_tapset: 0,
            pf_tapset_old: 0,
            bg: [0; 2 * NB],
            end: NB,
            rng: 0,
            tables: false,
            #[cfg(test)]
            told: (0, 0),
        }
    }

    /// Back to a fresh stream's state, keeping the arena's tables.
    pub fn reset(&mut self, arena: &mut [i32]) {
        let tables = self.tables;
        *self = Self::new();
        self.tables = tables;
        arena[at::SYN..at::TRIG].fill(0);
    }

    /// Makes the arena's tables (the IMDCT's four twiddle sets, the FFT's,
    /// the window), once per stream.
    pub fn make_tables(&mut self, arena: &mut [i32]) {
        if self.tables {
            return;
        }
        let mut o = at::TRIG;
        for s in 0..=MAX_LM {
            let n = 1920 >> s;
            rp_mdct::twiddles(n, &mut arena[o..o + n / 2]);
            o += n / 2;
        }
        rp_mdct::twiddles_any(480, &mut arena[at::FTW..at::FTW + 960]);
        // sin(pi/2 sin^2(pi/2 (i + 1/2) / overlap)), Q31
        for i in 0..OVERLAP {
            let turn = (((2 * i + 1) as u64) << 32) / (8 * OVERLAP as u64);
            let (s, _) = sin_cos(turn as u32);
            let s2 = (i64::from(s) * i64::from(s)) >> 31; // Q31
            let (w, _) = sin_cos((s2 >> 1) as u32);
            arena[at::WIN + i] = w;
        }
        self.tables = true;
    }

    /// Decodes one CELT frame from `ec` into the arena's history, its
    /// samples (Q8) at `SYN + c * SYN_LEN + DEC_BUF - n` for each channel.
    pub fn decode(&mut self, arena: &mut [i32], ec: &mut Range, f: &Frame) {
        let (start, end, c_n, cc) = (f.start, f.end.min(NB), f.c, f.cc);
        let n = f.n;
        let lm = (n / SHORT).trailing_zeros() as i32;
        let m = 1usize << lm;
        let len = ec.storage() as i32;
        if c_n == 1 {
            for i in 0..NB {
                self.old_e[i] = self.old_e[i].max(self.old_e[NB + i]);
            }
        }
        let total = len * 8;
        let mut tell = ec.tell();
        let silence = if tell >= total {
            true
        } else if tell == 1 {
            ec.bit_logp(15)
        } else {
            false
        };
        if silence {
            ec.skip_to(len * 8);
            tell = len * 8;
        }
        let (mut pf_pitch, mut pf_gain, mut pf_tapset) = (0usize, 0i32, 0usize);
        if start == 0 && tell + 16 <= total {
            if ec.bit_logp(1) {
                let octave = ec.uint(6);
                pf_pitch = ((16 << octave) + ec.bits(4 + octave) - 1) as usize;
                let qg = ec.bits(3) as i32;
                if ec.tell() + 2 <= total {
                    pf_tapset = ec.icdf(&[2, 1, 0], 2);
                }
                pf_gain = 3072 * (qg + 1);
            }
            tell = ec.tell();
        }
        let transient = if lm > 0 && tell + 3 <= total {
            let t = ec.bit_logp(3);
            tell = ec.tell();
            t
        } else {
            false
        };
        let intra = tell + 3 <= total && ec.bit_logp(3);
        self.coarse_energy(ec, start, end, intra, c_n, lm as usize);
        let mut tf_res = [0i32; NB];
        tf_decode(ec, start, end, transient, &mut tf_res, lm as usize);
        tell = ec.tell();
        let spread = if tell + 4 <= total {
            ec.icdf(&[25, 23, 2, 0], 5)
        } else {
            SPREAD_NORMAL
        };
        let mut cap = [0i32; NB];
        for (i, cp) in cap.iter_mut().enumerate() {
            let w = ((eb(i + 1) - eb(i)) << lm) as i32;
            *cp = ((i32::from(CACHE_CAPS[NB * (2 * lm as usize + c_n - 1) + i]) + 64)
                * c_n as i32
                * w)
                >> 2;
        }
        let mut offsets = [0i32; NB];
        let mut dynalloc_logp = 6;
        let mut total_b = total << BITRES;
        let mut tellf = ec.tell_frac();
        for i in start..end {
            let width = ((c_n * (eb(i + 1) - eb(i))) << lm) as i32;
            let quanta = (width << BITRES).min((6 << BITRES).max(width));
            let mut loop_logp = dynalloc_logp;
            let mut boost = 0;
            while tellf + (loop_logp << BITRES) < total_b && boost < cap[i] {
                let flag = ec.bit_logp(loop_logp as u32);
                tellf = ec.tell_frac();
                if !flag {
                    break;
                }
                boost += quanta;
                total_b -= quanta;
                loop_logp = 1;
            }
            offsets[i] = boost;
            if boost > 0 {
                dynalloc_logp = (dynalloc_logp - 1).max(2);
            }
        }
        let alloc_trim = if tellf + (6 << BITRES) <= total_b {
            ec.icdf(&[126, 124, 119, 109, 87, 41, 19, 9, 4, 2, 0], 7) as i32
        } else {
            5
        };
        let mut bits = ((len * 8) << BITRES) - ec.tell_frac() - 1;
        let anti_collapse_rsv = if transient && lm >= 2 && bits >= (lm + 2) << BITRES {
            1 << BITRES
        } else {
            0
        };
        bits -= anti_collapse_rsv;
        let mut pulses = [0i32; NB];
        let mut fine = [0i32; NB];
        let mut prio = [0i32; NB];
        let mut intensity = 0usize;
        let mut dual = false;
        let mut balance = 0;
        let coded = compute_allocation(
            ec,
            start,
            end,
            &offsets,
            &cap,
            alloc_trim,
            &mut intensity,
            &mut dual,
            bits,
            &mut balance,
            &mut pulses,
            &mut fine,
            &mut prio,
            c_n,
            lm,
        );
        // fine energy
        for i in start..end {
            if fine[i] <= 0 {
                continue;
            }
            for c in 0..c_n {
                let q2 = ec.bits(fine[i] as u32) as i32;
                self.old_e[i + c * NB] += ((2 * q2 + 1) << (EQ - 1 - fine[i])) - (1 << (EQ - 1));
            }
        }
        // the history moves on by a frame
        for c in 0..cc {
            let base = at::SYN + c * SYN_LEN;
            arena.copy_within(base + n..base + DEC_BUF + OVERLAP / 2, base);
        }
        // the bands
        let mut collapse = [0u8; 2 * NB];
        let short = if transient { m } else { 0 };
        let anti_collapse_on;
        {
            let (head, rest) = arena.split_at_mut(at::NORM);
            let xs = &mut head[at::X..at::X + 2 * n];
            let (norm, rest) = rest.split_at_mut(at::FREQ - at::NORM);
            let (_, rest) = rest.split_at_mut(at::IY - at::FREQ);
            let (iy, rest) = rest.split_at_mut(at::TMP - at::IY);
            let (tmp, rest) = rest.split_at_mut(at::SCRATCH - at::TMP);
            let scratch = &mut rest[..176];
            // CWRS' row of U(n, k), k at most 128 (the cache's largest)
            let mut ubuf = [0u32; 132];
            let mut st = Bands {
                ec,
                remaining: 0,
                seed: self.rng,
                spread,
                tf_change: 0,
                intensity,
                band: 0,
                iy,
                u: &mut ubuf,
                tmp,
            };
            quant_all_bands(
                &mut st,
                xs,
                norm,
                scratch,
                &mut collapse,
                &pulses,
                short,
                dual,
                &tf_res,
                (len * (8 << BITRES)) - anti_collapse_rsv,
                balance,
                lm,
                coded,
                start,
                end,
                c_n,
                n,
            );
            self.rng = st.seed;
            anti_collapse_on = anti_collapse_rsv > 0 && st.ec.bits(1) != 0;
        }
        // the rest of the bits into fine energy
        let mut left = len * 8 - ec.tell();
        for pr in 0..2 {
            for i in start..end {
                if left < c_n as i32 {
                    break;
                }
                if fine[i] >= MAX_FINE || prio[i] != pr {
                    continue;
                }
                for c in 0..c_n {
                    let q2 = ec.bits(1) as i32;
                    self.old_e[i + c * NB] += (2 * q2 - 1) << (EQ - 2 - fine[i]);
                    left -= 1;
                }
            }
        }
        if anti_collapse_on {
            self.anti_collapse(arena, &collapse, lm as usize, c_n, n, start, end, &pulses);
        }
        if silence {
            self.old_e = [-28 << EQ; 2 * NB];
        }
        self.synthesis(
            arena,
            start,
            end,
            c_n,
            cc,
            transient,
            lm as usize,
            n,
            silence,
        );
        // the pitch post-filter
        let win = arena[at::WIN..at::WIN + OVERLAP].to_vec_fixed();
        for c in 0..cc {
            let o = at::SYN + c * SYN_LEN + DEC_BUF - n;
            self.pf_period = self.pf_period.max(MIN_PERIOD);
            self.pf_period_old = self.pf_period_old.max(MIN_PERIOD);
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
                    pf_pitch,
                    n - SHORT,
                    self.pf_gain,
                    pf_gain,
                    self.pf_tapset,
                    pf_tapset,
                    &win,
                );
            }
        }
        self.pf_period_old = self.pf_period;
        self.pf_gain_old = self.pf_gain;
        self.pf_tapset_old = self.pf_tapset;
        self.pf_period = pf_pitch;
        self.pf_gain = pf_gain;
        self.pf_tapset = pf_tapset;
        if lm != 0 {
            self.pf_period_old = self.pf_period;
            self.pf_gain_old = self.pf_gain;
            self.pf_tapset_old = self.pf_tapset;
        }
        if c_n == 1 {
            let (a, b) = self.old_e.split_at_mut(NB);
            b.copy_from_slice(a);
        }
        if !transient {
            self.old_log2 = self.old_log;
            self.old_log = self.old_e;
        } else {
            for i in 0..2 * NB {
                self.old_log[i] = self.old_log[i].min(self.old_e[i]);
            }
        }
        let rise = ((m as i32) << EQ) / 1000;
        for (b, &e) in self.bg.iter_mut().zip(self.old_e.iter()) {
            *b = (*b + rise).min(e);
        }
        self.end = end;
        for c in 0..2 {
            for i in (0..start).chain(end..NB) {
                self.old_e[c * NB + i] = 0;
                self.old_log[c * NB + i] = -28 << EQ;
                self.old_log2[c * NB + i] = -28 << EQ;
            }
        }
        self.rng = ec.rng;
        #[cfg(test)]
        {
            self.told = (ec.tell(), len * 8);
        }
    }

    /// The de-emphasis into 16-bit samples, `n` per channel from each
    /// channel's newest frame, interleaved by `cc` into `out`.
    /// The last frame's `n` samples de-emphasized into `arena[out..]`,
    /// interleaved by `cc`, written or (a hybrid frame's upper bands over
    /// SILK) added.
    pub fn deemphasis(&mut self, arena: &mut [i32], n: usize, cc: usize, out: usize, add: bool) {
        const COEF: i64 = 27853; // 0.85000610 in Q15
        for c in 0..cc {
            let o = at::SYN + c * SYN_LEN + DEC_BUF - n;
            let mut m = self.preemph[c];
            for j in 0..n {
                let tmp = arena[o + j].saturating_add(m);
                m = ((COEF * i64::from(tmp) + (1 << 14)) >> 15) as i32;
                let s = (tmp + 128) >> 8;
                let d = &mut arena[out + j * cc + c];
                // kept to twice full scale: the soft clip after bends it in
                *d = if add { *d + s } else { s }.clamp(-65536, 65536);
            }
            self.preemph[c] = m;
        }
    }

    /// The window's square at `i` of the 2.5 ms overlap, Q31 (Opus'
    /// cross-fades between modes, RFC 6716 4.5.1.3).
    pub fn fade_weight(arena: &[i32], i: usize) -> i64 {
        let w = i64::from(arena[at::WIN + i]);
        (w * w) >> 31
    }

    fn coarse_energy(
        &mut self,
        ec: &mut Range,
        start: usize,
        end: usize,
        intra: bool,
        c_n: usize,
        lm: usize,
    ) {
        let prob = &E_PROB[(lm * 2 + usize::from(intra)) * 42..];
        let mut prev = [0i64; 2];
        let (coef, beta) = if intra {
            (0, 4915)
        } else {
            (PRED_COEF[lm], BETA_COEF[lm])
        };
        let budget = ec.storage() as i32 * 8;
        for i in start..end {
            for c in 0..c_n {
                let tell = ec.tell();
                let qi = if budget - tell >= 15 {
                    let pi = 2 * i.min(20);
                    ec.laplace(u32::from(prob[pi]) << 7, u32::from(prob[pi + 1]) << 6)
                } else if budget - tell >= 2 {
                    let q = ec.icdf(&[2, 1, 0], 2) as i32;
                    (q >> 1) ^ -(q & 1)
                } else if budget - tell >= 1 {
                    -i32::from(ec.bit_logp(1))
                } else {
                    -1
                };
                let q = i64::from(qi) << EQ;
                let e = &mut self.old_e[i + c * NB];
                *e = (*e).max(-9 << EQ);
                let tmp = ((i64::from(coef) * i64::from(*e)) >> 15) + prev[c] + q;
                *e = tmp.max(-28 << EQ) as i32;
                prev[c] = prev[c] + q - ((i64::from(beta) * q) >> 15);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn anti_collapse(
        &mut self,
        arena: &mut [i32],
        masks: &[u8],
        lm: usize,
        c_n: usize,
        size: usize,
        start: usize,
        end: usize,
        pulses: &[i32],
    ) {
        let mut seed = self.rng;
        for i in start..end {
            let n0 = eb(i + 1) - eb(i);
            let depth = (((1 + pulses[i]) as u32 / n0 as u32) >> lm) as i32;
            // thresh = 0.5 x 2^(-depth/8)
            let (tm, te) = exp2(-(depth << (EQ - 3)) - (1 << EQ));
            for c in 0..c_n {
                let mut p1 = self.old_log[c * NB + i];
                let mut p2 = self.old_log2[c * NB + i];
                if c_n == 1 {
                    p1 = p1.max(self.old_log[NB + i]);
                    p2 = p2.max(self.old_log2[NB + i]);
                }
                let ediff = (self.old_e[c * NB + i] - p1.min(p2)).max(0);
                // r = 2 x 2^(-ediff) (x sqrt 2 at LM 3), at most thresh
                let mut r = exp2(-ediff + (1 << EQ));
                if lm == 3 {
                    r = exp2(-ediff + (1 << EQ) + (1 << (EQ - 1)));
                }
                let as_q24 = |(mm, e): (i32, i32)| -> i64 {
                    let s = e - 6; // Q30 to Q24
                    if s >= 0 {
                        i64::from(mm) << s.min(30)
                    } else {
                        i64::from(mm) >> (-s).min(62)
                    }
                };
                let rv = as_q24(r).min(as_q24((tm, te)));
                // over sqrt(N0 << LM): the noise is renormalised below, so
                // only its level against what is there matters
                let s = isqrt64(((n0 << lm) as u64) << 32) as i64;
                let rv = ((rv << 16) / s.max(1)) as i32;
                let base = at::X + c * size + (eb(i) << lm);
                let mut renorm = false;
                for k in 0..1usize << lm {
                    if masks[i * c_n + c] & (1 << k) == 0 {
                        for j in 0..n0 {
                            seed = lcg(seed);
                            arena[base + (j << lm) + k] = if seed & 0x8000 != 0 { rv } else { -rv };
                        }
                        renorm = true;
                    }
                }
                if renorm {
                    renormalise(&mut arena[base..base + (n0 << lm)], 1 << 15);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn synthesis(
        &mut self,
        arena: &mut [i32],
        start: usize,
        end: usize,
        c_n: usize,
        cc: usize,
        transient: bool,
        lm: usize,
        n: usize,
        silence: bool,
    ) {
        let m = 1usize << lm;
        let (b_n, nb, shift) = if transient {
            (m, SHORT, MAX_LM)
        } else {
            (1, SHORT << lm, MAX_LM - lm)
        };
        // each channel's spectrum (a mono packet's to both, a stereo one's
        // averaged for a mono stream), scaled to its loudest band
        for c in 0..cc {
            let chans: &[usize] = match (c_n, cc) {
                (1, _) => &[0],
                (2, 1) => &[0, 1],
                _ => {
                    if c == 0 {
                        &[0]
                    } else {
                        &[1]
                    }
                }
            };
            // the loudest band's exponent across the channels summed
            let mut emax = i32::MIN;
            let mut lgs = [[0i32; NB]; 2];
            for (k, &ch) in chans.iter().enumerate() {
                for i in start..end {
                    let lg = (self.old_e[ch * NB + i] + (i32::from(E_MEANS[i]) << (EQ - 4)))
                        .min(32 << EQ);
                    lgs[k][i] = lg;
                    emax = emax.max((lg >> EQ) + 1);
                }
            }
            let freq = &mut arena[at::FREQ..at::FREQ + n];
            freq.fill(0);
            if !silence && emax > i32::MIN {
                let half = if chans.len() == 2 { 1 } else { 0 };
                for (k, &ch) in chans.iter().enumerate() {
                    for (i, &lg) in lgs[k].iter().enumerate().take(end).skip(start) {
                        // g = 2^(lg - emax) <= 1 in Q30, x (Q24) to 2^26
                        let (gm, ge) = exp2(lg - (emax << EQ));
                        let sh = 24 + 30 - 26 - ge + half;
                        for j in (m * eb(i))..(m * eb(i + 1)) {
                            let x = i64::from(arena[at::X + ch * n + j]);
                            let v = if sh < 63 {
                                (x * i64::from(gm)) >> sh
                            } else {
                                0
                            };
                            arena[at::FREQ + j] += v as i32;
                        }
                    }
                }
            }
            // to Q8 samples: 2^(emax - 26) back, 2^8 on
            let out_shift = if silence || emax == i32::MIN {
                -64
            } else {
                emax - 26 + 8
            };
            for b in 0..b_n {
                imdct(
                    arena,
                    at::SYN + c * SYN_LEN + DEC_BUF - n + nb * b,
                    b,
                    b_n,
                    shift,
                    out_shift,
                );
            }
        }
    }
}

/// libopus' clt_mdct_backward: the folded IMDCT of the frame's `b`-th
/// block (`stride` blocks interleaved) at MDCT size 1920 >> `shift`, its
/// N/2 outputs written at `out + overlap/2` and the overlap's TDAC mirror
/// made with the window. `scale`: the output's power of two.
fn imdct(arena: &mut [i32], out: usize, b: usize, stride: usize, shift: usize, scale: i32) {
    let nfull = 1920 >> shift;
    let (n2, n4) = (nfull / 2, nfull / 4);
    let trig_at = at::TRIG + [0, 960, 1440, 1680][shift];
    // pre-rotate into ZA
    for i in 0..n4 {
        let x1 = arena[at::FREQ + b + 2 * i * stride];
        let x2 = arena[at::FREQ + b + stride * (n2 - 1 - 2 * i)];
        let (t0, t1) = (arena[trig_at + i], arena[trig_at + n4 + i]);
        let yr = mul(x2, t0, 31).wrapping_add(mul(x1, t1, 31));
        let yi = mul(x1, t0, 31).wrapping_sub(mul(x2, t1, 31));
        arena[at::ZA + 2 * i + 1] = yr;
        arena[at::ZA + 2 * i] = yi;
    }
    let (lo, hi) = arena.split_at_mut(at::ZB);
    let za = &lo[at::ZA..at::ZA + 2 * n4];
    let ftw = &lo[at::FTW..at::FTW + 960];
    let zb = &mut hi[..2 * n4];
    let halvings = fft_any(za, zb, n4, ftw, 480).unwrap_or(0) as i32;
    let total = scale + halvings;
    let put = |v: i32| -> i32 {
        if total >= 0 {
            rp_mdct::shl(i64::from(v), total)
        } else if total <= -63 {
            0
        } else {
            ((i64::from(v) + (1i64 << (-total - 1))) >> -total) as i32
        }
    };
    let y = out + OVERLAP / 2;
    for j in 0..n4 {
        let (re, im) = (arena[at::ZB + 2 * j + 1], arena[at::ZB + 2 * j]);
        let (t0, t1) = (arena[trig_at + j], arena[trig_at + n4 + j]);
        let yr = mul(re, t0, 31).wrapping_add(mul(im, t1, 31));
        let yi = mul(re, t1, 31).wrapping_sub(mul(im, t0, 31));
        arena[y + 2 * j] = put(yr);
        arena[y + n2 - 1 - 2 * j] = put(yi);
    }
    // the TDAC mirror over the overlap, with the frame before's folded tail
    for i in 0..OVERLAP / 2 {
        let (w1, w2) = (arena[at::WIN + i], arena[at::WIN + OVERLAP - 1 - i]);
        let x1 = arena[out + OVERLAP - 1 - i];
        let x2 = arena[out + i];
        arena[out + i] = mul(w2, x2, 31).wrapping_sub(mul(w1, x1, 31));
        arena[out + OVERLAP - 1 - i] = mul(w1, x2, 31).wrapping_add(mul(w2, x1, 31));
    }
}

/// The pitch post-filter, in place on `arena[o..o + n]` (it reads its own
/// output back: an IIR comb), changing from (t0, g0, tapset0) to (t1, g1,
/// tapset1) across the overlap.
#[allow(clippy::too_many_arguments)]
fn comb_filter(
    arena: &mut [i32],
    o: usize,
    t0: usize,
    t1: usize,
    n: usize,
    g0: i32,
    g1: i32,
    tap0: usize,
    tap1: usize,
    win: &[i32; OVERLAP],
) {
    if g0 == 0 && g1 == 0 {
        return;
    }
    let (t0, t1) = (t0.max(MIN_PERIOD), t1.max(MIN_PERIOD));
    let g = |g: i32, t: usize, k: usize| mul(g, COMB_GAINS[3 * t + k], 15);
    let (g00, g01, g02) = (g(g0, tap0, 0), g(g0, tap0, 1), g(g0, tap0, 2));
    let (g10, g11, g12) = (g(g1, tap1, 0), g(g1, tap1, 1), g(g1, tap1, 2));
    let overlap = if g0 == g1 && t0 == t1 && tap0 == tap1 {
        0
    } else {
        OVERLAP.min(n)
    };
    let x = |a: &[i32], i: usize, d: isize| i64::from(a[((o + i) as isize + d) as usize]);
    for i in 0..overlap {
        // f = w^2 in Q15
        let f = ((i64::from(win[i]) * i64::from(win[i])) >> 47) as i32;
        let nf = 32768 - f;
        let a = &*arena;
        let t0i = t0 as isize;
        let t1i = t1 as isize;
        let acc = i64::from(mul(nf, g00, 15)) * x(a, i, -t0i)
            + i64::from(mul(nf, g01, 15)) * (x(a, i, -t0i + 1) + x(a, i, -t0i - 1))
            + i64::from(mul(nf, g02, 15)) * (x(a, i, -t0i + 2) + x(a, i, -t0i - 2))
            + i64::from(mul(f, g10, 15)) * x(a, i, -t1i)
            + i64::from(mul(f, g11, 15)) * (x(a, i, -t1i + 1) + x(a, i, -t1i - 1))
            + i64::from(mul(f, g12, 15)) * (x(a, i, -t1i + 2) + x(a, i, -t1i - 2));
        arena[o + i] =
            (i64::from(arena[o + i]) + ((acc + (1 << 14)) >> 15)).clamp(-(1 << 29), 1 << 29) as i32;
    }
    if g1 == 0 {
        return;
    }
    let t = t1 as isize;
    for i in overlap..n {
        let a = &*arena;
        let acc = i64::from(g10) * x(a, i, -t)
            + i64::from(g11) * (x(a, i, -t + 1) + x(a, i, -t - 1))
            + i64::from(g12) * (x(a, i, -t + 2) + x(a, i, -t - 2));
        arena[o + i] =
            (i64::from(arena[o + i]) + ((acc + (1 << 14)) >> 15)).clamp(-(1 << 29), 1 << 29) as i32;
    }
}

fn tf_decode(
    ec: &mut Range,
    start: usize,
    end: usize,
    transient: bool,
    tf_res: &mut [i32; NB],
    lm: usize,
) {
    let mut budget = ec.storage() as i32 * 8;
    let mut tell = ec.tell();
    let mut logp = if transient { 2 } else { 4 };
    let tf_select_rsv = lm > 0 && tell + logp < budget;
    budget -= i32::from(tf_select_rsv);
    let (mut changed, mut curr) = (0, 0);
    for r in tf_res.iter_mut().take(end).skip(start) {
        if tell + logp <= budget {
            curr ^= i32::from(ec.bit_logp(logp as u32));
            tell = ec.tell();
            changed |= curr;
        }
        *r = curr;
        logp = if transient { 4 } else { 5 };
    }
    let row = &TF_SELECT[8 * lm..8 * lm + 8];
    let t = 4 * usize::from(transient);
    let mut select = 0;
    if tf_select_rsv && row[t + changed as usize] != row[t + 2 + changed as usize] {
        select = usize::from(ec.bit_logp(1));
    }
    for r in tf_res.iter_mut().take(end).skip(start) {
        *r = i32::from(row[t + 2 * select + *r as usize]);
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_allocation(
    ec: &mut Range,
    start: usize,
    end: usize,
    offsets: &[i32; NB],
    cap: &[i32; NB],
    alloc_trim: i32,
    intensity: &mut usize,
    dual: &mut bool,
    total: i32,
    balance: &mut i32,
    pulses: &mut [i32; NB],
    ebits: &mut [i32; NB],
    prio: &mut [i32; NB],
    c_n: usize,
    lm: i32,
) -> usize {
    let c = c_n as i32;
    let mut total = total.max(0);
    let mut skip_start = start;
    let skip_rsv = if total >= 1 << BITRES { 1 << BITRES } else { 0 };
    total -= skip_rsv;
    let (mut intensity_rsv, mut dual_rsv) = (0, 0);
    if c_n == 2 {
        intensity_rsv = i32::from(LOG2_FRAC[end - start]);
        if intensity_rsv > total {
            intensity_rsv = 0;
        } else {
            total -= intensity_rsv;
            dual_rsv = if total >= 1 << BITRES { 1 << BITRES } else { 0 };
            total -= dual_rsv;
        }
    }
    let mut bits1 = [0i32; NB];
    let mut bits2 = [0i32; NB];
    let mut thresh = [0i32; NB];
    let mut trim_offset = [0i32; NB];
    for j in start..end {
        let w = (eb(j + 1) - eb(j)) as i32;
        thresh[j] = (c << BITRES).max(((3 * w) << lm << BITRES) >> 4);
        trim_offset[j] =
            (c * w * (alloc_trim - 5 - lm) * (end - j - 1) as i32 * (1 << (lm + BITRES as i32)))
                >> 6;
        if w << lm == 1 {
            trim_offset[j] -= c << BITRES;
        }
    }
    let (mut lo, mut hi) = (1i32, 10i32);
    let row = |v: i32, j: usize| -> i32 {
        let w = (eb(j + 1) - eb(j)) as i32;
        (c * w * i32::from(ALLOC[v as usize * NB + j])) << lm >> 2
    };
    loop {
        let mut done = false;
        let mut psum = 0;
        let mid = (lo + hi) >> 1;
        for j in (start..end).rev() {
            let mut b = row(mid, j);
            if b > 0 {
                b = (b + trim_offset[j]).max(0);
            }
            b += offsets[j];
            if b >= thresh[j] || done {
                done = true;
                psum += b.min(cap[j]);
            } else if b >= c << BITRES {
                psum += c << BITRES;
            }
        }
        if psum > total {
            hi = mid - 1;
        } else {
            lo = mid + 1;
        }
        if lo > hi {
            break;
        }
    }
    hi = lo;
    lo -= 1;
    for j in start..end {
        let mut b1 = row(lo, j);
        let mut b2 = if hi >= 11 { cap[j] } else { row(hi, j) };
        if b1 > 0 {
            b1 = (b1 + trim_offset[j]).max(0);
        }
        if b2 > 0 {
            b2 = (b2 + trim_offset[j]).max(0);
        }
        if lo > 0 {
            b1 += offsets[j];
        }
        b2 += offsets[j];
        if offsets[j] > 0 {
            skip_start = j;
        }
        bits1[j] = b1;
        bits2[j] = (b2 - b1).max(0);
    }
    // interp_bits2pulses
    let alloc_floor = c << BITRES;
    let stereo = i32::from(c_n > 1);
    let log_m = lm << BITRES;
    let (mut lo, mut hi) = (0i32, 64i32);
    for _ in 0..6 {
        let mid = (lo + hi) >> 1;
        let mut psum = 0;
        let mut done = false;
        for j in (start..end).rev() {
            let t = bits1[j] + ((mid * bits2[j]) >> 6);
            if t >= thresh[j] || done {
                done = true;
                psum += t.min(cap[j]);
            } else if t >= alloc_floor {
                psum += alloc_floor;
            }
        }
        if psum > total {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let bits = pulses;
    let mut psum = 0;
    let mut done = false;
    for j in (start..end).rev() {
        let mut t = bits1[j] + ((lo * bits2[j]) >> 6);
        if t < thresh[j] && !done {
            t = if t >= alloc_floor { alloc_floor } else { 0 };
        } else {
            done = true;
        }
        t = t.min(cap[j]);
        bits[j] = t;
        psum += t;
    }
    let mut coded = end;
    loop {
        let j = coded - 1;
        if j <= skip_start {
            total += skip_rsv;
            break;
        }
        let mut left = total - psum;
        let span = (eb(coded) - eb(start)) as i32;
        let percoeff = left / span;
        left -= span * percoeff;
        let rem = (left - (eb(j) - eb(start)) as i32).max(0);
        let band_width = (eb(coded) - eb(j)) as i32;
        let mut band_bits = bits[j] + percoeff * band_width + rem;
        if band_bits >= thresh[j].max(alloc_floor + (1 << BITRES)) {
            if ec.bit_logp(1) {
                break;
            }
            psum += 1 << BITRES;
            band_bits -= 1 << BITRES;
        }
        psum -= bits[j] + intensity_rsv;
        if intensity_rsv > 0 {
            intensity_rsv = i32::from(LOG2_FRAC[j - start]);
        }
        psum += intensity_rsv;
        if band_bits >= alloc_floor {
            psum += alloc_floor;
            bits[j] = alloc_floor;
        } else {
            bits[j] = 0;
        }
        coded -= 1;
    }
    *intensity = if intensity_rsv > 0 {
        start + ec.uint((coded + 1 - start) as u32) as usize
    } else {
        0
    };
    if *intensity <= start {
        total += dual_rsv;
        dual_rsv = 0;
    }
    *dual = dual_rsv > 0 && ec.bit_logp(1);
    let mut left = total - psum;
    let span = (eb(coded) - eb(start)) as i32;
    let percoeff = left / span;
    left -= span * percoeff;
    for (j, b) in bits.iter_mut().enumerate().take(coded).skip(start) {
        *b += percoeff * (eb(j + 1) - eb(j)) as i32;
    }
    for (j, b) in bits.iter_mut().enumerate().take(coded).skip(start) {
        let t = left.min((eb(j + 1) - eb(j)) as i32);
        *b += t;
        left -= t;
    }
    let mut bal = 0;
    let mut j = start;
    while j < coded {
        let n0 = (eb(j + 1) - eb(j)) as i32;
        let n = n0 << lm;
        let bit = bits[j] + bal;
        let mut excess;
        if n > 1 {
            excess = (bit - cap[j]).max(0);
            bits[j] = bit - excess;
            let den = c * n + i32::from(c_n == 2 && n > 2 && !*dual && j < *intensity);
            let nclogn = den * (i32::from(LOGN[j]) + log_m);
            let mut offset = (nclogn >> 1) - den * FINE_OFFSET;
            if n == 2 {
                offset += den << BITRES >> 2;
            }
            if bits[j] + offset < (den * 2) << BITRES {
                offset += nclogn >> 2;
            } else if bits[j] + offset < (den * 3) << BITRES {
                offset += nclogn >> 3;
            }
            ebits[j] = (bits[j] + offset + (den << (BITRES - 1))).max(0);
            ebits[j] = (ebits[j] as u32 / den as u32) as i32 >> BITRES;
            if c * ebits[j] > bits[j] >> BITRES {
                ebits[j] = bits[j] >> stereo >> BITRES;
            }
            ebits[j] = ebits[j].min(MAX_FINE);
            prio[j] = i32::from(ebits[j] * (den << BITRES) >= bits[j] + offset);
            bits[j] -= (c * ebits[j]) << BITRES;
        } else {
            excess = (bit - (c << BITRES)).max(0);
            bits[j] = bit - excess;
            ebits[j] = 0;
            prio[j] = 1;
        }
        if excess > 0 {
            let extra_fine = (excess >> (stereo + BITRES as i32)).min(MAX_FINE - ebits[j]);
            ebits[j] += extra_fine;
            let extra_bits = (extra_fine * c) << BITRES;
            prio[j] = i32::from(extra_bits >= excess - bal);
            excess -= extra_bits;
        }
        bal = excess;
        j += 1;
    }
    *balance = bal;
    while j < end {
        ebits[j] = bits[j] >> stereo >> BITRES;
        bits[j] = 0;
        prio[j] = i32::from(ebits[j] < 1);
        j += 1;
    }
    coded
}

#[allow(clippy::too_many_arguments)]
fn quant_all_bands(
    st: &mut Bands,
    xs: &mut [i32],
    norm: &mut [i32],
    scratch: &mut [i32],
    collapse: &mut [u8; 2 * NB],
    pulses: &[i32; NB],
    short: usize,
    dual_in: bool,
    tf_res: &[i32; NB],
    total_bits: i32,
    balance_in: i32,
    lm: i32,
    coded: usize,
    start: usize,
    end: usize,
    c_n: usize,
    n_frame: usize,
) {
    let m = 1usize << lm;
    let bb = if short > 0 { m } else { 1 };
    let norm_offset = m * eb(start);
    let norm2_at = m * eb(NB - 1) - norm_offset;
    let mut dual = dual_in;
    let mut balance = balance_in;
    let mut lowband_offset = 0usize;
    let mut update_lowband = true;
    let (xc, yc) = xs.split_at_mut(n_frame);
    for i in start..end {
        st.band = i;
        let last = i == end - 1;
        let x0 = m * eb(i);
        let n = m * eb(i + 1) - x0;
        let tell = st.ec.tell_frac();
        if i != start {
            balance -= tell;
        }
        let remaining = total_bits - tell - 1;
        st.remaining = remaining;
        let b = if i < coded {
            let curr = sudiv(balance, (coded - i).min(3) as i32);
            (remaining + 1).min(pulses[i] + curr).clamp(0, 16383)
        } else {
            0
        };
        if (x0 as isize - n as isize >= (m * eb(start)) as isize || i == start + 1)
            && (update_lowband || lowband_offset == 0)
        {
            lowband_offset = i;
        }
        if i == start + 1 {
            // special_hybrid_folding: the first band's fold data stretched
            // to cover the second (nothing in CELT-only frames)
            let n1 = m * (eb(start + 1) - eb(start));
            let n2 = m * (eb(start + 2) - eb(start + 1));
            if n2 > n1 {
                norm.copy_within(2 * n1 - n2..n1, n1);
                if dual {
                    norm.copy_within(norm2_at + 2 * n1 - n2..norm2_at + n1, norm2_at + n1);
                }
            }
        }
        st.tf_change = tf_res[i];
        let mut effective_lowband: Option<usize> = None;
        let (mut x_cm, mut y_cm);
        if lowband_offset != 0 && (st.spread != SPREAD_AGGRESSIVE || bb > 1 || st.tf_change < 0) {
            let eff = (m * eb(lowband_offset)).saturating_sub(norm_offset + n);
            effective_lowband = Some(eff);
            let mut fold_start = lowband_offset;
            loop {
                fold_start -= 1;
                if m * eb(fold_start) <= eff + norm_offset {
                    break;
                }
            }
            let mut fold_end = lowband_offset - 1;
            loop {
                fold_end += 1;
                if !(fold_end < i && m * eb(fold_end) < eff + norm_offset + n) {
                    break;
                }
            }
            x_cm = 0;
            y_cm = 0;
            for fi in fold_start..fold_end {
                x_cm |= u32::from(collapse[fi * c_n]);
                y_cm |= u32::from(collapse[fi * c_n + c_n - 1]);
            }
        } else {
            x_cm = (1 << bb) - 1;
            y_cm = x_cm;
        }
        if dual && i == st.intensity {
            dual = false;
            for j in 0..x0 - norm_offset {
                norm[j] = (norm[j] >> 1) + (norm[norm2_at + j] >> 1);
            }
        }
        let out_at = x0 - norm_offset;
        // the fold source copied out (the band's own changes act on it)
        let lowband = |src: usize, norm: &[i32], scratch: &mut [i32]| -> bool {
            match effective_lowband {
                Some(eff) => {
                    scratch[..n].copy_from_slice(&norm[src + eff..src + eff + n]);
                    true
                }
                None => false,
            }
        };
        let x = &mut xc[x0..x0 + n];
        if dual {
            let has = lowband(0, norm, scratch);
            let lo_out = if last {
                None
            } else {
                Some(&mut norm[out_at..out_at + n])
            };
            x_cm = st.quant_band(
                x,
                n,
                b / 2,
                bb,
                if has { Some(&mut scratch[..n]) } else { None },
                lm,
                lo_out,
                1 << 15,
                x_cm,
            );
            let has = lowband(norm2_at, norm, scratch);
            let y = &mut yc[x0..x0 + n];
            let lo_out = if last {
                None
            } else {
                Some(&mut norm[norm2_at + out_at..norm2_at + out_at + n])
            };
            y_cm = st.quant_band(
                y,
                n,
                b / 2,
                bb,
                if has { Some(&mut scratch[..n]) } else { None },
                lm,
                lo_out,
                1 << 15,
                y_cm,
            );
        } else {
            let has = lowband(0, norm, scratch);
            let lo_out = if last {
                None
            } else {
                Some(&mut norm[out_at..out_at + n])
            };
            let lo = if has { Some(&mut scratch[..n]) } else { None };
            if c_n == 2 {
                let y = &mut yc[x0..x0 + n];
                x_cm = st.quant_band_stereo(x, y, n, b, bb, lo, lm, lo_out, x_cm | y_cm);
            } else {
                x_cm = st.quant_band(x, n, b, bb, lo, lm, lo_out, 1 << 15, x_cm | y_cm);
            }
            y_cm = x_cm;
        }
        collapse[i * c_n] = x_cm as u8;
        collapse[i * c_n + c_n - 1] = y_cm as u8;
        balance += pulses[i] + tell;
        update_lowband = b > (n as i32) << BITRES;
    }
}

trait Fixed {
    fn to_vec_fixed(&self) -> [i32; OVERLAP];
}

impl Fixed for [i32] {
    fn to_vec_fixed(&self) -> [i32; OVERLAP] {
        let mut a = [0; OVERLAP];
        a.copy_from_slice(&self[..OVERLAP]);
        a
    }
}

/// 2^(x / 2^16) as (mantissa in Q30, exponent), for the header's gain.
pub fn exp2_pub(x: i32) -> (i32, i32) {
    exp2(x)
}
