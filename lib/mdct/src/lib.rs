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

/// A mixed-radix FFT's twiddles into `tw` (`2 big` words): cos then -sin
/// of 2 pi k / big, interleaved, for every k below `big`.
pub fn twiddles_any(big: usize, tw: &mut [i32]) {
    for k in 0..big {
        let (s, c) = sin_cos((((k as u64) << 32) / big as u64) as u32);
        tw[2 * k] = c;
        tw[2 * k + 1] = -s;
    }
}

/// e^(-2 pi i / 3)'s sine and e^(-2 pi i / 5), e^(-4 pi i / 5) in Q31:
/// the radix-3 and radix-5 butterflies' constants.
const SIN_3: (i64, i64) = (0, -1859775393);
const ROOT_5A: (i64, i64) = (663608942, -2042378317);
const ROOT_5B: (i64, i64) = (-1737350766, -1262259218);

/// `a x w` for complex `a` and a twiddle `w` (cos, -sin in Q31).
#[inline]
fn cmul(ar: i32, ai: i32, wr: i32, wi: i32) -> (i32, i32) {
    (
        ((i64::from(ar) * i64::from(wr) - i64::from(ai) * i64::from(wi) + (1 << 30)) >> 31) as i32,
        ((i64::from(ar) * i64::from(wi) + i64::from(ai) * i64::from(wr) + (1 << 30)) >> 31) as i32,
    )
}

/// `(v + half) >> s`.
#[inline]
fn rsh(v: i32, s: u32) -> i32 {
    (v + (1 << (s - 1))) >> s
}

/// A forward FFT of any size made of 2s, 3s and 5s (Opus' CELT takes
/// 60 x 2^k points): `inp` to `out` (interleaved complex, `n` points each),
/// `tw` a `big`-point table ([`twiddles_any`]) that `n` divides. Each radix's
/// stage is scaled down by its own power of two (2: 1/2, 4 and 3: 1/4, 5:
/// 1/8), so the input may hold 28 bits; the total halvings made, or `None`
/// for a size with another factor.
///
/// Rule 0: kiss_fft (Opus' and FFmpeg's) runs it in floating point or with
/// a fixed scale of 1/n folded into every butterfly; ours scales each stage
/// by the power of two at or above its radix (a gain the caller's exponent
/// takes back exactly), and makes its twiddles at a stream's start from the
/// integer sin rather than carrying a table per size.
pub fn fft_any(inp: &[i32], out: &mut [i32], n: usize, tw: &[i32], big: usize) -> Option<u32> {
    let mut fac = [(0usize, 0usize); 16];
    let (mut nf, mut rest, mut halvings) = (0, n, 0);
    while rest > 1 {
        let p = [4, 2, 3, 5].into_iter().find(|p| rest % p == 0)?;
        rest /= p;
        fac[nf] = (p, rest);
        nf += 1;
        halvings += match p {
            2 => 1,
            5 => 3,
            _ => 2,
        };
    }
    if nf == 0 || !big.is_multiple_of(n) {
        return None;
    }
    fft_work(out, inp, 0, 1, &fac[..nf], tw, big / n);
    Some(halvings)
}

/// kiss_fft's decimation in time: the `p` sub-FFTs of every `p`-th input,
/// then this stage's butterflies.
fn fft_work(
    out: &mut [i32],
    inp: &[i32],
    base: usize,
    fstride: usize,
    fac: &[(usize, usize)],
    tw: &[i32],
    s0: usize,
) {
    let (p, m) = fac[0];
    if m == 1 {
        for j in 0..p {
            let k = base + j * fstride;
            out[2 * j] = inp[2 * k];
            out[2 * j + 1] = inp[2 * k + 1];
        }
    } else {
        for j in 0..p {
            fft_work(
                &mut out[2 * j * m..2 * (j + 1) * m],
                inp,
                base + j * fstride,
                fstride * p,
                &fac[1..],
                tw,
                s0,
            );
        }
    }
    let ts = fstride * s0;
    let w = |i: usize| (tw[2 * i], tw[2 * i + 1]);
    match p {
        2 => {
            for u in 0..m {
                let (wr, wi) = w(u * ts);
                let (tr, ti) = cmul(out[2 * (m + u)], out[2 * (m + u) + 1], wr, wi);
                let (ar, ai) = (out[2 * u], out[2 * u + 1]);
                out[2 * u] = rsh(ar + tr, 1);
                out[2 * u + 1] = rsh(ai + ti, 1);
                out[2 * (m + u)] = rsh(ar - tr, 1);
                out[2 * (m + u) + 1] = rsh(ai - ti, 1);
            }
        }
        4 => {
            for k in 0..m {
                let at = |q: usize| (out[2 * (k + q * m)], out[2 * (k + q * m) + 1]);
                let (a0, a1, a2, a3) = (at(0), at(1), at(2), at(3));
                let s0 = cmul(a1.0, a1.1, w(k * ts).0, w(k * ts).1);
                let s1 = cmul(a2.0, a2.1, w(2 * k * ts).0, w(2 * k * ts).1);
                let s2 = cmul(a3.0, a3.1, w(3 * k * ts).0, w(3 * k * ts).1);
                // halved before the second sum so nothing passes 31 bits
                let s5 = ((a0.0 - s1.0) >> 1, (a0.1 - s1.1) >> 1);
                let f0 = ((a0.0 + s1.0) >> 1, (a0.1 + s1.1) >> 1);
                let s3 = ((s0.0 + s2.0) >> 1, (s0.1 + s2.1) >> 1);
                let s4 = ((s0.0 - s2.0) >> 1, (s0.1 - s2.1) >> 1);
                let put = |o: &mut [i32], q: usize, v: (i32, i32)| {
                    o[2 * (k + q * m)] = rsh(v.0, 1);
                    o[2 * (k + q * m) + 1] = rsh(v.1, 1);
                };
                put(out, 2, (f0.0 - s3.0, f0.1 - s3.1));
                put(out, 0, (f0.0 + s3.0, f0.1 + s3.1));
                put(out, 1, (s5.0 + s4.1, s5.1 - s4.0));
                put(out, 3, (s5.0 - s4.1, s5.1 + s4.0));
            }
        }
        3 => {
            // the stage's twiddles once, then the 3-point DFT by its
            // symmetry: one constant times the difference (kiss_fft's
            // bfly3), not six complex multiplies; sums in Q31 products,
            // a quarter at the end as before
            let (_, si) = SIN_3;
            for u in 0..m {
                let a0 = (out[2 * u], out[2 * u + 1]);
                let a1 = cmul(
                    out[2 * (u + m)],
                    out[2 * (u + m) + 1],
                    w(u * ts).0,
                    w(u * ts).1,
                );
                let a2 = cmul(
                    out[2 * (u + 2 * m)],
                    out[2 * (u + 2 * m) + 1],
                    w(2 * u * ts).0,
                    w(2 * u * ts).1,
                );
                let (s3r, s3i) = (
                    i64::from(a1.0) + i64::from(a2.0),
                    i64::from(a1.1) + i64::from(a2.1),
                );
                let (dr, di) = (
                    i64::from(a1.0) - i64::from(a2.0),
                    i64::from(a1.1) - i64::from(a2.1),
                );
                let (a0r, a0i) = (i64::from(a0.0) << 31, i64::from(a0.1) << 31);
                let (mr, mi) = (a0r - (s3r << 30), a0i - (s3i << 30));
                let (sdr, sdi) = (dr * si, di * si);
                let fin = |v: i64| ((v + (1 << 32)) >> 33) as i32;
                out[2 * u] = fin(a0r + (s3r << 31));
                out[2 * u + 1] = fin(a0i + (s3i << 31));
                out[2 * (u + m)] = fin(mr - sdi);
                out[2 * (u + m) + 1] = fin(mi + sdr);
                out[2 * (u + 2 * m)] = fin(mr + sdi);
                out[2 * (u + 2 * m) + 1] = fin(mi - sdr);
            }
        }
        _ => {
            // the 5-point DFT the same way (kiss_fft's bfly5): four
            // twiddles, then eight constant products, where the plain
            // sum took twenty complex multiplies; an eighth at the end
            let ((yar, yai), (ybr, ybi)) = (ROOT_5A, ROOT_5B);
            for u in 0..m {
                let s0 = (out[2 * u], out[2 * u + 1]);
                // q u ts stays below the table's size (u below m)
                let t = |q: usize, o: &[i32]| {
                    let k = q * u * ts;
                    cmul(o[2 * (u + q * m)], o[2 * (u + q * m) + 1], w(k).0, w(k).1)
                };
                let (s1, s2, s3, s4) = (t(1, out), t(2, out), t(3, out), t(4, out));
                let add = |a: (i32, i32), b: (i32, i32)| {
                    (
                        i64::from(a.0) + i64::from(b.0),
                        i64::from(a.1) + i64::from(b.1),
                    )
                };
                let sub = |a: (i32, i32), b: (i32, i32)| {
                    (
                        i64::from(a.0) - i64::from(b.0),
                        i64::from(a.1) - i64::from(b.1),
                    )
                };
                let (s7, s10, s8, s9) = (add(s1, s4), sub(s1, s4), add(s2, s3), sub(s2, s3));
                let (z0r, z0i) = (i64::from(s0.0) << 31, i64::from(s0.1) << 31);
                let s5 = (z0r + s7.0 * yar + s8.0 * ybr, z0i + s7.1 * yar + s8.1 * ybr);
                let s6 = (s10.1 * yai + s9.1 * ybi, -(s10.0 * yai + s9.0 * ybi));
                let s11 = (z0r + s7.0 * ybr + s8.0 * yar, z0i + s7.1 * ybr + s8.1 * yar);
                let s12 = (-s10.1 * ybi + s9.1 * yai, s10.0 * ybi - s9.0 * yai);
                let fin = |v: i64| ((v + (1 << 33)) >> 34) as i32;
                let put = |o: &mut [i32], q: usize, re: i64, im: i64| {
                    o[2 * (u + q * m)] = fin(re);
                    o[2 * (u + q * m) + 1] = fin(im);
                };
                put(
                    out,
                    0,
                    z0r + ((s7.0 + s8.0) << 31),
                    z0i + ((s7.1 + s8.1) << 31),
                );
                put(out, 1, s5.0 - s6.0, s5.1 - s6.1);
                put(out, 4, s5.0 + s6.0, s5.1 + s6.1);
                put(out, 2, s11.0 + s12.0, s11.1 + s12.1);
                put(out, 3, s11.0 - s12.0, s11.1 - s12.1);
            }
        }
    }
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

    /// The mixed-radix FFT is the DFT at CELT's sizes (60 to 480) and
    /// others of 2s, 3s and 5s, to 1e-6 of the input's top.
    #[test]
    fn the_mixed_radix_fft_is_the_dft() {
        let big = 480;
        let mut tw = std::vec![0; 2 * big];
        twiddles_any(big, &mut tw);
        let mut seed = 9u32;
        for n in [480, 240, 120, 60, 30, 15, 5, 3, 2, 4, 8, 16, 96, 160] {
            let inp: Vec<i32> = (0..2 * n)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (seed as i32) >> 4
                })
                .collect();
            let mut out = std::vec![0; 2 * n];
            let h = fft_any(&inp, &mut out, n, &tw, big).unwrap();
            let mut worst = 0f64;
            for k in 0..n {
                let (mut re, mut im) = (0f64, 0f64);
                for j in 0..n {
                    let a = -2.0 * core::f64::consts::PI * (j * k % n) as f64 / n as f64;
                    let (x, y) = (f64::from(inp[2 * j]), f64::from(inp[2 * j + 1]));
                    re += x * a.cos() - y * a.sin();
                    im += x * a.sin() + y * a.cos();
                }
                let s = f64::from(1u32 << h);
                worst = worst
                    .max((f64::from(out[2 * k]) * s - re).abs())
                    .max((f64::from(out[2 * k + 1]) * s - im).abs());
            }
            let top = f64::from(1 << 27);
            assert!(worst < top * n as f64 * 1e-6, "n {n}: {worst}");
        }
        assert_eq!(fft_any(&[0; 14], &mut [0; 14], 7, &tw, big), None);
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

/// The requantizer's curve both AAC and MP3 use: n^(4/3) with
/// [`POW43_FRAC`] fraction bits for n up to 1,026, each the cube root of
/// n^4 * 2^51 rounded down exactly, built by the compiler.
///
/// Rule 0: FAAD2, FFmpeg and libmad each carry their own x^(4/3) table per
/// codec (in float or their own fixed point); ours had two as well, AAC's
/// in Q13 and MP3's in Q17, 8 KB of the image for one curve. One table at
/// the finer precision serves both: AAC takes it to its Q13 rounded
/// ([`pow43_q13`]), so its output is unchanged, and the image has 4 KB
/// back (R876: rp-today sits a page from Game Mode's megabyte).
pub static POW43: [u32; 1027] = {
    let mut t = [0u32; 1027];
    let mut n = 0;
    while n < 1027 {
        let n4 = (n as u128) * (n as u128) * (n as u128) * (n as u128);
        t[n] = cube_root(n4 << (3 * POW43_FRAC)) as u32;
        n += 1;
    }
    t
};

/// [`POW43`]'s fraction bits.
pub const POW43_FRAC: u32 = 17;

/// n^(4/3) in Q13 for n up to 1,024, rounded to nearest from [`POW43`].
#[must_use]
#[inline]
pub fn pow43_q13(n: usize) -> u32 {
    (POW43[n] + (1 << (POW43_FRAC - 14))) >> (POW43_FRAC - 13)
}

/// The largest integer whose cube is at most `x`.
const fn cube_root(x: u128) -> u128 {
    let (mut lo, mut hi) = (0u128, 1u128 << 43);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if mid * mid > x / mid || mid * mid * mid > x {
            hi = mid - 1;
        } else {
            lo = mid;
        }
    }
    lo
}

#[cfg(test)]
mod pow43_tests {
    /// The shared curve within a unit of the true n^(4/3) in Q17, and
    /// AAC's Q13 from it the nearest value (AAC's own former table, all
    /// 1,025 entries, was exactly this: checked 2026-12-18 when it went).
    #[test]
    fn the_codecs_shared_curve_is_exact_in_both_precisions() {
        for n in 0..1027usize {
            let x = (n as f64).powf(4.0 / 3.0);
            let q17 = f64::from(super::POW43[n]);
            assert!(
                x * 131_072.0 - q17 >= -1e-6 && x * 131_072.0 - q17 < 1.0,
                "{n}"
            );
            if n <= 1024 {
                let q13 = f64::from(super::pow43_q13(n));
                assert!((x * 8192.0 - q13).abs() <= 0.5 + 1e-6, "{n}");
            }
        }
    }
}
