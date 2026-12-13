//! The music codecs' inverse MDCT in fixed point (R758): AAC's two sizes
//! and Vorbis' any power of two from 64 to 8192, one routine.
//!
//! Rule 0 (vendor way; ours; why it wins):
//! - **libvorbis, FFmpeg and FAAD2** keep an MDCT in floating point each;
//!   Tremor (Xiph's integer Vorbis) has its own fixed MDCT with a fixed
//!   scale and tables for each size built into the library.
//! - **Ours** is one routine for every codec: an N/4-point complex FFT
//!   between a pre- and post-twiddle, each stage halved so nothing
//!   overflows and the halvings counted back into the caller's exponent
//!   (the caller sets the input's top at 2^26: 28 bits of every band, not a
//!   fixed scale). The twiddles of any size are made once, at a stream's
//!   start, by [`sin_cos`]: integers only, within 3e-9 of the true values,
//!   so a codec carries no table for a size it may never meet.
//! - **Proven** against the standard's sum in f64 (tests), to 1e-5 of the
//!   peak (-100 dB, under 16-bit's floor).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// sin and cos of `turn` (a full circle is 2^32), in Q31 (1.0 saturated
/// to `i32::MAX`). Integers only, 64-bit (128-bit products cost the ARMv5
/// three times the code), and `const` (tables made at build time where a
/// codec wants them fixed): the angle folded into its first octant, then
/// the Taylor series to x^13 and x^14 in Q30, within 3e-9 of the true
/// values.
#[must_use]
pub const fn sin_cos(turn: u32) -> (i32, i32) {
    const ONE: i64 = 1 << 30;
    const fn mul(a: i64, b: i64) -> i64 {
        (a * b + (1 << 29)) >> 30
    }
    const fn q31(v: i64) -> i32 {
        let r = v << 1;
        let top = (1i64 << 31) - 1;
        (if r > top {
            top
        } else if r < -top {
            -top
        } else {
            r
        }) as i32
    }
    // the octant and the angle within it (an eighth of a circle at most:
    // pi/4 in Q30), rounded from the turn's 29 bits
    let oct = turn >> 29;
    let mut f = turn & 0x1FFF_FFFF;
    if oct & 1 == 1 {
        f = 0x2000_0000 - f;
    }
    // 2 pi x 2^30 over 2^32: the angle in Q30
    const TWO_PI_Q30: i64 = 6_746_518_852;
    let x = (f as i64 * TWO_PI_Q30 + (1 << 31)) >> 32;
    let x2 = mul(x, x);
    // sin: x (1 - x^2/6 (1 - x^2/20 (1 - ...))), cos likewise
    let sd = [156i64, 110, 72, 42, 20, 6];
    let mut s = ONE;
    let mut k = 0;
    while k < sd.len() {
        s = ONE - mul(x2, s) / sd[k];
        k += 1;
    }
    let s = mul(x, s);
    let cd = [182i64, 132, 90, 56, 30, 12, 2];
    let mut c = ONE;
    k = 0;
    while k < cd.len() {
        c = ONE - mul(x2, c) / cd[k];
        k += 1;
    }
    // back to the octant's sin and cos
    let (s, c) = match oct {
        0 | 7 => (s, c),
        1 | 6 => (c, s),
        2 | 5 => (c, -s),
        _ => (s, -c),
    };
    let s = if oct >= 4 { -s } else { s };
    (q31(s), q31(c))
}

/// An IMDCT size's twiddles into `tw` (`n/2` words): cos then -sin of
/// 2 pi (k + 1/8) / n for k below n/4.
pub fn twiddles(n: usize, tw: &mut [i32]) {
    let q = n / 4;
    for k in 0..q {
        let turn = ((8 * k as u64 + 1) << 32) / (8 * n as u64);
        let (s, c) = sin_cos(turn as u32);
        tw[k] = c;
        tw[q + k] = -s;
    }
}

/// An FFT size's roots into `roots` (`m` words): cos then -sin of
/// 2 pi k / m for k below m/2.
pub fn roots(m: usize, roots: &mut [i32]) {
    let h = m / 2;
    for k in 0..h {
        let (s, c) = sin_cos(((k as u64) << 32).checked_div(m as u64).unwrap_or(0) as u32);
        roots[k] = c;
        roots[h + k] = -s;
    }
}

/// An `M`-point FFT's roots made at build time (cos then -sin, as
/// [`roots`]).
#[must_use]
pub const fn roots_const<const M: usize>() -> [i32; M] {
    let mut r = [0i32; M];
    let mut k = 0;
    while k < M / 2 {
        let (s, c) = sin_cos((((k as u64) << 32) / M as u64) as u32);
        r[k] = c;
        r[M / 2 + k] = -s;
        k += 1;
    }
    r
}

/// `a x b` with `b` in Q31.
#[inline]
#[must_use]
pub fn mulq31(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b) + (1 << 30)) >> 31) as i32
}

/// `v x 2^shift`, rounded, saturated to 31 bits.
#[inline]
#[must_use]
pub fn shl(v: i64, shift: i32) -> i32 {
    let r = if shift >= 0 {
        if shift >= 32 {
            if v == 0 { 0 } else { v.signum() * i64::MAX }
        } else {
            v.saturating_mul(1 << shift)
        }
    } else if shift <= -63 {
        0
    } else {
        let s = -shift;
        (v + (1 << (s - 1))) >> s
    };
    r.clamp(-(1 << 31) + 1, (1 << 31) - 1) as i32
}

/// An in-place radix-2 FFT of `z` (interleaved complex, `z.len() / 2`
/// points), forward, each stage halved; `roots` hold a `big`-point FFT's
/// roots (cos then -sin, `big / 2` each), of which this size takes every
/// `big / points`-th. The halvings made.
#[inline(never)]
pub fn fft(z: &mut [i32], roots: &[i32], big: usize) -> u32 {
    let n = z.len() / 2;
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if j > i {
            z.swap(2 * i, 2 * j);
            z.swap(2 * i + 1, 2 * j + 1);
        }
    }
    let half_big = big / 2;
    let step_all = big / n;
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        let step = step_all * (n / len);
        for start in (0..n).step_by(len) {
            for k in 0..half {
                let (c, s) = (roots[k * step], roots[half_big + k * step]);
                let (a, b) = (start + k, start + k + half);
                let (br, bi) = (z[2 * b], z[2 * b + 1]);
                let tr = mulq31(br, c) - mulq31(bi, s);
                let ti = mulq31(br, s) + mulq31(bi, c);
                let (ar, ai) = (z[2 * a] >> 1, z[2 * a + 1] >> 1);
                let (tr, ti) = (tr >> 1, ti >> 1);
                z[2 * a] = ar + tr;
                z[2 * a + 1] = ai + ti;
                z[2 * b] = ar - tr;
                z[2 * b + 1] = ai - ti;
            }
        }
        len *= 2;
    }
    bits
}

/// The IMDCT of `spec` (`n/2` values) into `out` (`n` samples):
/// `out[i] = sum_k spec[k] cos(2 pi / n (i + 1/2 + n/4)(k + 1/2)) x
/// 2^shift`. `work` holds `n/2` words; `tw` is [`twiddles`]' for `n`;
/// `roots` a `big`-point FFT's ([`roots`]), `big` at least `n/4`.
#[inline(never)]
pub fn imdct(
    spec: &[i32],
    work: &mut [i32],
    out: &mut [i32],
    tw: &[i32],
    roots: &[i32],
    big: usize,
    shift: i32,
) {
    let n = out.len();
    let (n2, n4, n8) = (n / 2, n / 4, n / 8);
    let z = &mut work[..n2];
    // pre-twiddle: z[k] = (X[2k] + i X[N/2-1-2k]) x e^(-i theta_k)
    for k in 0..n4 {
        let (re, im) = (spec[2 * k], spec[n2 - 1 - 2 * k]);
        let (c, s) = (tw[k], tw[n4 + k]);
        z[2 * k] = mulq31(re, c) - mulq31(im, s);
        z[2 * k + 1] = mulq31(re, s) + mulq31(im, c);
    }
    let halvings = fft(z, roots, big);
    for k in 0..n4 {
        let (re, im) = (z[2 * k], z[2 * k + 1]);
        let (c, s) = (tw[k], tw[n4 + k]);
        z[2 * k] = mulq31(re, c) - mulq31(im, s);
        z[2 * k + 1] = mulq31(re, s) + mulq31(im, c);
    }
    // the reordering into n samples (the IMDCT's symmetries)
    let re = |k: usize| z[2 * k];
    let im = |k: usize| z[2 * k + 1];
    for k in 0..n8 {
        out[2 * k] = re(n8 + k);
        out[2 * k + 1] = -im(n8 - 1 - k);
        out[n4 + 2 * k] = im(k);
        out[n4 + 2 * k + 1] = -re(n4 - 1 - k);
        out[n2 + 2 * k] = im(n8 + k);
        out[n2 + 2 * k + 1] = -re(n8 - 1 - k);
        out[n2 + n4 + 2 * k] = -re(k);
        out[n2 + n4 + 2 * k + 1] = im(n4 - 1 - k);
    }
    // the scale: the FFT's halvings restored, and the caller's shift
    let total = shift + halvings as i32;
    if total < 0 {
        let s = (-total).min(31) as u32;
        let half = (1i32 << s) >> 1;
        for v in out.iter_mut() {
            *v = v.saturating_add(half) >> s;
        }
    } else if total > 0 {
        for v in out.iter_mut() {
            *v = shl(i64::from(*v), total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn build_time_roots_are_the_run_time_s() {
        const R: [i32; 64] = roots_const::<64>();
        let mut r = [0; 64];
        roots(64, &mut r);
        assert_eq!(R, r);
    }

    #[test]
    fn sin_and_cos_are_within_three_parts_in_a_billion() {
        let mut worst = 0f64;
        for i in 0..200_000u64 {
            let turn = (i * 21_474_836_479) as u32;
            let (s, c) = sin_cos(turn);
            let a = f64::from(turn) / 4_294_967_296.0 * 2.0 * core::f64::consts::PI;
            let q = 2_147_483_648.0;
            worst = worst
                .max((f64::from(s) / q - a.sin()).abs())
                .max((f64::from(c) / q - a.cos()).abs());
        }
        assert!(worst < 3e-9, "{worst}");
        assert_eq!(sin_cos(0), (0, i32::MAX));
        assert_eq!(sin_cos(1 << 30).0, i32::MAX);
    }

    /// Every size's IMDCT is the standard's sum, to 1e-5 of its peak.
    #[test]
    fn every_size_is_the_standard_s_sum() {
        let mut seed = 5u32;
        for bits in 6..=13 {
            let n = 1usize << bits;
            let spec: Vec<i32> = (0..n / 2)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    // the input's top at 2^26, as the codecs set it
                    (seed as i32) >> 5
                })
                .collect();
            let mut tw = std::vec![0; n / 2];
            twiddles(n, &mut tw);
            let big = (n / 4).max(2);
            let mut r = std::vec![0; big];
            roots(big, &mut r);
            let mut work = std::vec![0; n / 2];
            let mut out = std::vec![0; n];
            // the output scaled down so its sums fit 31 bits
            let down = bits / 2;
            imdct(&spec, &mut work, &mut out, &tw, &r, big, -down);
            let n0 = n as f64 / 4.0 + 0.5;
            let mut peak = 0f64;
            let mut worst = 0f64;
            for (i, &o) in out.iter().enumerate() {
                let mut sum = 0.0;
                for (k, &x) in spec.iter().enumerate() {
                    sum += f64::from(x)
                        * (2.0 * core::f64::consts::PI / n as f64
                            * (i as f64 + n0)
                            * (k as f64 + 0.5))
                            .cos();
                }
                let sum = sum / f64::from(1 << down);
                peak = peak.max(sum.abs());
                worst = worst.max((f64::from(o) - sum).abs());
            }
            assert!(worst < peak * 1e-5, "n {n}: {worst} of {peak}");
        }
    }
}
