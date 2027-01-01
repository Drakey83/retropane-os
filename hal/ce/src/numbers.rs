//! What an old compiler asks the system for in place of a floating-point
//! chip: conversions and comparisons, on the numbers' bits.
//!
//! Rule 0. Windows Mobile sends each through its library's jump, to code
//! for any ARM; a compiler's own library converts through one general
//! routine for all widths. Here each is a few instructions for this
//! processor (its leading-zero count, its long shifts), with no stack, and
//! the program's import points straight at it (`crate::floats`): no jump of
//! ours in between. Past what fits, the answers are the compiler's own
//! (`as`): the nearest that does.

const SIGN: u32 = 0x8000_0000;

/// A `float`'s place in order, as a signed number: both zeros the same;
/// `None` is not a number.
#[inline(always)]
fn place(a: u32) -> Option<i32> {
    let size = a & !SIGN;
    if size > 0x7F80_0000 {
        return None;
    }
    let s = size.cast_signed();
    Some(if a & SIGN == 0 { s } else { -s })
}

/// How two `float`s compare: `f` of their places, false if either is not a
/// number.
#[inline(always)]
#[must_use]
pub fn order(a: u32, b: u32, f: impl Fn(i32, i32) -> bool) -> u32 {
    match (place(a), place(b)) {
        (Some(a), Some(b)) => u32::from(f(a, b)),
        _ => 0,
    }
}

/// A size of `n` and a sign, as a `float`.
#[inline(always)]
#[must_use]
pub fn to_single(n: u32, sign: u32) -> u32 {
    if n == 0 {
        return 0;
    }
    let lead = n.leading_zeros();
    let m = n << lead;
    // (24 bits kept of 32, to the nearest, a tie to the even)
    let kept = m >> 8;
    let rest = m & 0xFF;
    let up = u32::from(rest > 0x80 || (rest == 0x80 && kept & 1 == 1));
    // (the leading one adds one to the power, and so does rounding past it)
    (sign & SIGN) | (((157 - lead) << 23) + kept + up)
}

/// The same as a `double`: exact.
#[inline(always)]
#[must_use]
pub fn to_double(n: u32, sign: u32) -> u64 {
    if n == 0 {
        return 0;
    }
    let lead = n.leading_zeros();
    // (the leading one at bit 20 of the high word, which adds one)
    let m = n << lead;
    let high = ((1053 - lead) << 20) + (m >> 11);
    u64::from((sign & SIGN) | high) << 32 | u64::from(m << 21)
}

/// A `float`'s whole part's size, and whether it is below nothing; past
/// what 32 bits hold, the most. Not a number: 0.
#[inline(always)]
fn size_of_single(a: u32) -> u32 {
    let power = (a >> 23) & 0xFF;
    if power < 127 {
        return 0;
    }
    if power > 158 {
        return if a & !SIGN > 0x7F80_0000 { 0 } else { u32::MAX };
    }
    ((a << 8) | SIGN) >> (158 - power)
}

/// The same of a `double`.
#[inline(always)]
fn size_of_double(a: u64) -> u32 {
    let high = (a >> 32) as u32;
    let power = (high >> 20) & 0x7FF;
    if power < 1023 {
        return 0;
    }
    if power > 1054 {
        let nan = a & !(1 << 63) > 0x7FF << 52;
        return if nan { 0 } else { u32::MAX };
    }
    let m = SIGN | (high << 11) | ((a as u32) >> 21);
    m >> (1054 - power)
}

/// A size and a sign as a signed number, held to its ends.
#[inline(always)]
fn signed(size: u32, sign: u32) -> i32 {
    if sign & SIGN == 0 {
        size.min(i32::MAX as u32).cast_signed()
    } else {
        size.min(SIGN).wrapping_neg().cast_signed()
    }
}

/// `(int)` of a `float`.
#[inline(always)]
#[must_use]
pub fn single_to_int(a: u32) -> i32 {
    signed(size_of_single(a), a)
}

/// `(unsigned)` of a `float`; below nothing, as the `int` of it.
#[inline(always)]
#[must_use]
pub fn single_to_unsigned(a: u32) -> u32 {
    if a & SIGN == 0 {
        size_of_single(a)
    } else {
        single_to_int(a).cast_unsigned()
    }
}

/// `(int)` of a `double`.
#[inline(always)]
#[must_use]
pub fn double_to_int(a: u64) -> i32 {
    signed(size_of_double(a), (a >> 32) as u32)
}

/// `(unsigned)` of a `double`; below nothing, as the `int` of it.
#[inline(always)]
#[must_use]
pub fn double_to_unsigned(a: u64) -> u32 {
    if a >> 63 == 0 {
        size_of_double(a)
    } else {
        double_to_int(a).cast_unsigned()
    }
}

/// A `float` as a `double`: exact.
#[inline(always)]
#[must_use]
pub fn widen(a: u32) -> u64 {
    let sign = a & SIGN;
    let size = a & !SIGN;
    let power = size >> 23;
    let (high, low) = if power == 0 {
        if size == 0 {
            (0, 0)
        } else {
            // (one of the smallest: a power of its own there)
            let lead = size.leading_zeros();
            let m = size << lead;
            // (its value: size * 2^-149, the leading one at 31 - lead)
            ((904 - lead) * (1 << 20) + (m >> 11), m << 21)
        }
    } else if power == 0xFF {
        let quiet = if size > 0x7F80_0000 { 0x0008_0000 } else { 0 };
        (0x7FF0_0000 | ((size & 0x7F_FFFF) >> 3) | quiet, size << 29)
    } else {
        ((size >> 3) + (896 << 20), size << 29)
    };
    u64::from(sign | high) << 32 | u64::from(low)
}

/// `frexp`: the fraction, a half to one, and the power of two.
#[must_use]
pub fn split(x: f64) -> (f64, i32) {
    let b = x.to_bits();
    match b >> 52 & 0x7FF {
        // (none, or too small for a power of its own: made larger first)
        0 if b << 1 == 0 => (x, 0),
        0 => {
            let (part, n) = split(x * f64::from_bits(0x4350_0000_0000_0000));
            (part, n - 54)
        }
        0x7FF => (x, 0),
        e => (
            f64::from_bits(b & !(0x7FF << 52) | 0x3FE << 52),
            e as i32 - 0x3FE,
        ),
    }
}

/// `modf`: the fraction and the whole part, both of the number's sign.
#[must_use]
pub fn parts(x: f64) -> (f64, f64) {
    let b = x.to_bits();
    let sign = b & 1 << 63;
    let whole = match (b >> 52 & 0x7FF) as u32 {
        ..0x3FF => f64::from_bits(sign),
        e if e >= 0x3FF + 52 => x,
        e => f64::from_bits(b & !((1 << (0x3FF + 52 - e)) - 1)),
    };
    let part = if x.is_infinite() { 0.0 } else { x - whole };
    (f64::from_bits(part.to_bits() | sign), whole)
}

/// `fmod`: what is left of `a` with every whole `b` taken off, exactly, its
/// sign `a`'s.
///
/// Iterate: the textbook takes a bit of the quotient a turn, up to 2,046 of
/// them, and Rust's own writes those turns out, 4,072 bytes of the runner.
/// Here it is eleven bits a turn, what a word of 64 has free over a double's
/// 53, by the division that is there already.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn left(a: f64, b: f64) -> f64 {
    const ONE: u64 = 1 << 52;
    const NO_END: u64 = 0x7FF << 52;
    // (whole numbers alone: comparing them as fractions called three of the
    // float helpers, on a processor with no such unit)
    let sign = a.to_bits() & 1 << 63;
    let (a, b) = (a.to_bits() ^ sign, b.to_bits() & !(1 << 63));
    let part = |x: u64| {
        let e = (x >> 52) as u32;
        let m = x & (ONE - 1);
        if e == 0 { (1, m) } else { (e, m | ONE) }
    };
    if a >= NO_END || b > NO_END || b == 0 {
        return f64::NAN;
    }
    let ((mut e, mut m), (to, by)) = (part(a), part(b));
    if b == NO_END || e < to {
        return f64::from_bits(a | sign);
    }
    m %= by;
    while e > to && m != 0 {
        let k = (e - to).min(11);
        m = (m << k) % by;
        e -= k;
    }
    if m != 0 {
        // (its first bit where a double's is, or as near as the smallest go)
        let k = (m.leading_zeros() - 11).min(to - 1);
        m = (m << k) + (u64::from(to - k - 1) << 52);
    }
    f64::from_bits(m | sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers of every kind: each power with a few fractions, both signs,
    /// and a long run of others.
    fn words() -> Vec<u32> {
        let mut v = Vec::new();
        for power in 0..=255u32 {
            for part in [0, 1, 2, 0x40_0000, 0x7F_FFFE, 0x7F_FFFF, 0x12_3456] {
                v.push(power << 23 | part);
                v.push(SIGN | power << 23 | part);
            }
        }
        let mut x = 0x1234_5678u32;
        for _ in 0..200_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            v.push(x);
        }
        v
    }

    #[test]
    fn whole_numbers_convert_as_the_pc_s_own_chip_does() {
        for n in words().into_iter().chain([0, 1, u32::MAX, 0x8000_0000]) {
            assert_eq!(to_single(n, 0), (n as f32).to_bits(), "{n}");
            assert_eq!(to_double(n, 0), f64::from(n).to_bits(), "{n}");
            let s = n.cast_signed();
            let (size, sign) = (s.unsigned_abs(), n);
            assert_eq!(to_single(size, sign), (s as f32).to_bits(), "{s}");
            assert_eq!(to_double(size, sign), f64::from(s).to_bits(), "{s}");
        }
    }

    #[test]
    fn numbers_with_a_point_convert_as_the_pc_s_own_chip_does() {
        for a in words() {
            let f = f32::from_bits(a);
            let below = |i: i32| i.cast_unsigned();
            assert_eq!(single_to_int(a), f as i32, "{f}");
            let want = if f < 0.0 { below(f as i32) } else { f as u32 };
            assert_eq!(single_to_unsigned(a), want, "{f}");
            let wide = f64::from(f);
            if f.is_nan() {
                assert!(f64::from_bits(widen(a)).is_nan());
            } else {
                assert_eq!(widen(a), wide.to_bits(), "{f}");
            }
            for d in [wide, wide * 1.000_000_3, wide / 3.0] {
                assert_eq!(double_to_int(d.to_bits()), d as i32, "{d}");
                let want = if d < 0.0 { below(d as i32) } else { d as u32 };
                assert_eq!(double_to_unsigned(d.to_bits()), want, "{d}");
            }
        }
    }

    #[test]
    fn numbers_compare_as_the_pc_s_own_chip_does() {
        let v = words();
        for w in v.windows(2).chain([[0, SIGN].as_slice()]) {
            let (a, b) = (f32::from_bits(w[0]), f32::from_bits(w[1]));
            for (x, y, p, q) in [(w[0], w[1], a, b), (w[0], w[0], a, a)] {
                assert_eq!(order(x, y, |a, b| a < b), u32::from(p < q));
                assert_eq!(order(x, y, |a, b| a <= b), u32::from(p <= q));
                assert_eq!(order(x, y, |a, b| a == b), u32::from(p == q));
            }
        }
    }

    #[test]
    fn a_number_comes_apart_and_goes_together() {
        let small = f64::from_bits(3);
        for x in [
            1.0, -1.0, 0.75, 1024.5, -3.25e300, 1e-310, small, 0.1, 4.5e15, 1e17,
        ] {
            let (part, n) = split(x);
            assert!((0.5..1.0).contains(&part.abs()), "{x}");
            // (in two steps: the power alone may be too small)
            assert_eq!(part * 2f64.powi(n / 2) * 2f64.powi(n - n / 2), x);
            let (f, whole) = parts(x);
            assert_eq!((f, whole), (x.fract(), x.trunc()));
        }
        assert_eq!(split(0.0), (0.0, 0));
        assert_eq!(parts(-0.5).1.to_bits(), (-0.0f64).to_bits());
        assert_eq!(parts(f64::NEG_INFINITY), (-0.0, f64::NEG_INFINITY));
        assert!(parts(f64::NAN).0.is_nan());
    }

    #[test]
    fn what_is_left_is_exact() {
        let odd = [
            0.0,
            1.0,
            0.1,
            5e-324,
            3e-310,
            f64::MIN_POSITIVE,
            f64::MAX,
            f64::INFINITY,
            f64::NAN,
            360.0,
            core::f64::consts::TAU,
        ];
        let mut x = 88_172_645_463_325_252u64;
        let mut some = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            f64::from_bits(x)
        };
        let mut two: Vec<_> = (0..20_000).map(|_| (some(), some())).collect();
        // near each other, as a program's are
        two.extend((0..20_000).map(|_| (some() % 1e6, some() % 1e3)));
        for a in odd {
            two.extend(odd.map(|b| (a, b)));
        }
        let mut n = 0;
        for (a, b) in two {
            for a in [a, -a] {
                let (ours, its) = (left(a, b), a % b);
                let same = ours.to_bits() == its.to_bits() || ours.is_nan() && its.is_nan();
                assert!(same, "{a:e} {b:e}: {ours:e}, not {its:e}");
                n += 1;
            }
        }
        assert_eq!(n, 80_242);
    }
}
