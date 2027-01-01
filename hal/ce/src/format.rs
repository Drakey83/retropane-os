//! `printf`'s formatting, both widths from one body, as Microsoft documents
//! it for Windows CE: checked on the PC.
//!
//! The arguments come as the program passed them: words, one after another,
//! an eight-byte one in two with no gap (Windows CE's ARM convention; ours
//! would leave one, so nothing here goes through the compiler's own).
//!
//! Rule 0. The C library turns a double into 17 digits and rounds those, a
//! second rounding that can go the wrong way. Here every digit comes from the
//! number itself, in whole-number steps of nine digits (no floating point,
//! which this processor hasn't): exact at any precision, and in less code
//! than the usual tables of powers. What a program can see is kept: a half
//! rounds up, exponents have three digits, infinity is `1.#INF`.

use core::ffi::c_void;

/// Where the arguments are taken from, and the output goes.
pub struct Printer<'a> {
    /// The next argument's word.
    pub next: &'a mut dyn FnMut() -> u32,
    /// A character out.
    pub put: &'a mut dyn FnMut(u32),
    count: i32,
    wide: bool,
}

/// What a `%` asks for.
#[derive(Clone, Copy, Default)]
struct Spec {
    left: bool,
    plus: bool,
    space: bool,
    alt: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

/// Limbs of nine digits each: a double has at most 309 digits before its
/// point and 1,074 after.
const BEFORE: usize = 35;
const LIMBS: usize = BEFORE + 120;
const LIMB: u32 = 1_000_000_000;

/// A double's digits, all of them.
struct Digits {
    limb: [u32; LIMBS],
    /// The place of the first digit that isn't 0: 0 the last before the
    /// point, 1 the first after it, -1 the one before the last.
    first: i32,
}

impl Digits {
    /// Of `m` times 2 to the `e`.
    #[optimize(size)]
    fn new(m: u64, e: i32) -> Self {
        let mut limb = [0; LIMBS];
        limb[BEFORE - 1] = (m % u64::from(LIMB)) as u32;
        limb[BEFORE - 2] = (m / u64::from(LIMB)) as u32;
        let mut e = e;
        while e > 0 {
            let by = e.min(29);
            let mut carry = 0;
            for l in limb[..BEFORE].iter_mut().rev() {
                let v = (u64::from(*l) << by) + carry;
                *l = (v % u64::from(LIMB)) as u32;
                carry = v / u64::from(LIMB);
            }
            e -= by;
        }
        while e < 0 {
            // (9: what is left over times 10^9 divides by 2^9 with no rest)
            let by = (-e).min(9);
            let mut rest = 0;
            for l in &mut limb {
                let v = *l;
                *l = (v >> by) + rest;
                rest = (v & ((1 << by) - 1)) * (LIMB >> by);
            }
            e += by;
        }
        let mut d = Self { limb, first: 0 };
        d.find();
        d
    }

    #[optimize(size)]
    fn find(&mut self) {
        let from = -(9 * BEFORE as i32 - 1);
        let to = 9 * (LIMBS - BEFORE) as i32;
        self.first = (from..=to).find(|&p| self.at(p) != 0).unwrap_or(0);
    }

    /// The digit at `place`.
    #[optimize(size)]
    fn at(&self, place: i32) -> u32 {
        let i = place + 9 * BEFORE as i32 - 1;
        let Some(&l) = usize::try_from(i / 9).ok().and_then(|k| self.limb.get(k)) else {
            return 0;
        };
        if i < 0 {
            return 0;
        }
        l / 10u32.pow(8 - (i % 9) as u32) % 10
    }

    /// Rounded to end at `place`, a half up.
    #[optimize(size)]
    fn round(&mut self, place: i32) {
        let up = self.at(place + 1) >= 5;
        let i = place + 9 * BEFORE as i32 - 1;
        // (before all there are: 0 or, from a half, not reached)
        let Some(k) = usize::try_from(i).ok().map(|i| i / 9) else {
            return;
        };
        let Some(l) = self.limb.get_mut(k) else {
            return;
        };
        let unit = 10u32.pow(8 - (i % 9) as u32);
        *l -= *l % unit;
        let mut carry = if up { unit } else { 0 };
        for l in self.limb[..=k].iter_mut().rev() {
            *l += carry;
            carry = u32::from(*l >= LIMB);
            *l -= carry * LIMB;
        }
        self.limb[k + 1..].fill(0);
        self.find();
    }
}

/// The `i`th character at `at`, of either width: one body for both, since an
/// engine for each took 6 KB more.
///
/// # Safety
/// There is one there.
unsafe fn char_at(at: *const c_void, wide: bool, i: usize) -> u32 {
    // SAFETY: the caller's.
    unsafe {
        if wide {
            u32::from(at.cast::<u16>().add(i).read_unaligned())
        } else {
            u32::from(at.cast::<u8>().add(i).read())
        }
    }
}

impl<'a> Printer<'a> {
    /// Taking words from `next`, giving characters to `put`; `wide`: the
    /// 16-bit functions' conventions.
    pub fn new(next: &'a mut dyn FnMut() -> u32, put: &'a mut dyn FnMut(u32), wide: bool) -> Self {
        Self {
            next,
            put,
            count: 0,
            wide,
        }
    }

    /// `v` alone, as `%e` or `%f` (`kind`) has it to `places` places.
    #[optimize(size)]
    pub fn point(mut self, v: f64, kind: u8, places: usize) {
        let mut s = Spec {
            precision: Some(places),
            ..Spec::default()
        };
        self.double(&mut s, v.to_bits(), kind, false);
    }

    fn out(&mut self, c: u32) {
        (self.put)(c);
        self.count = self.count.wrapping_add(1);
    }

    #[optimize(size)]
    fn times(&mut self, c: u8, n: usize) {
        for _ in 0..n {
            self.out(u32::from(c));
        }
    }

    #[optimize(size)]
    fn long(&mut self) -> u64 {
        let low = (self.next)();
        u64::from((self.next)()) << 32 | u64::from(low)
    }

    /// `prefix` and `n` characters that `body` puts, in the width asked for.
    #[optimize(size)]
    fn field(&mut self, s: &Spec, prefix: &[u8], n: usize, body: &mut dyn FnMut(&mut Self)) {
        let pad = s.width.saturating_sub(prefix.len() + n);
        if !s.left && !s.zero {
            self.times(b' ', pad);
        }
        for &c in prefix {
            self.out(u32::from(c));
        }
        if !s.left && s.zero {
            self.times(b'0', pad);
        }
        body(self);
        if s.left {
            self.times(b' ', pad);
        }
    }

    #[optimize(size)]
    fn whole(&mut self, s: &mut Spec, v: u64, base: u32, upper: bool, prefix: &[u8]) {
        let mut b = [0u8; 24];
        let (mut n, mut left) = (0, v);
        while left != 0 {
            let d = (left % u64::from(base)) as u8;
            left /= u64::from(base);
            b[n] = match d {
                0..=9 => b'0' + d,
                _ if upper => b'A' + d - 10,
                _ => b'a' + d - 10,
            };
            n += 1;
        }
        // (a precision: at least so many digits, and no zeros for width)
        s.zero &= s.precision.is_none();
        let least = s.precision.unwrap_or(1);
        let least = least.max(if s.alt && base == 8 { n + 1 } else { 0 });
        let zeros = least.saturating_sub(n);
        self.field(s, prefix, zeros + n, &mut |p| {
            p.times(b'0', zeros);
            for &c in b[..n].iter().rev() {
                p.out(u32::from(c));
            }
        });
    }

    /// # Safety
    /// `at` is null or a string, or as many characters as the precision.
    #[optimize(size)]
    unsafe fn string(&mut self, s: &Spec, at: *const c_void, wide: bool) {
        let (at, wide) = if at.is_null() {
            (c"(null)".as_ptr().cast(), false)
        } else {
            (at, wide)
        };
        let most = s.precision.unwrap_or(usize::MAX);
        let mut n = 0;
        // SAFETY: up to its end or the precision, whichever is first.
        while n < most && unsafe { char_at(at, wide, n) } != 0 {
            n += 1;
        }
        self.field(s, b"", n, &mut |p| {
            for i in 0..n {
                // SAFETY: inside it.
                p.out(unsafe { char_at(at, wide, i) });
            }
        });
    }

    /// A double by `kind`: `e`, `f` or `g`.
    #[optimize(size)]
    fn double(&mut self, s: &mut Spec, bits: u64, kind: u8, upper: bool) {
        let prefix: &[u8] = match (bits >> 63 != 0, s.plus, s.space) {
            (true, ..) => b"-",
            (_, true, _) => b"+",
            (.., true) => b" ",
            _ => b"",
        };
        let (e, m) = ((bits >> 52 & 0x7FF) as i32, bits & ((1 << 52) - 1));
        let mut precision = s.precision.unwrap_or(6);
        if e == 0x7FF {
            let name: &[u8] = match (m, bits >> 63) {
                (0, _) => b"1.#INF",
                (0x8_0000_0000_0000, 1) => b"1.#IND",
                _ => b"1.#QNAN",
            };
            // (as many places as asked for, zeros past the letters)
            let zeros = if kind == b'g' {
                0
            } else {
                (precision + 2).saturating_sub(name.len())
            };
            s.zero = false;
            return self.field(s, prefix, name.len() + zeros, &mut |p| {
                for &c in name {
                    p.out(u32::from(c));
                }
                p.times(b'0', zeros);
            });
        }
        let mut d = if e == 0 {
            Digits::new(m, -1074)
        } else {
            Digits::new(m | 1 << 52, e - 1075)
        };
        let nought = bits << 1 == 0;
        let mut exponent = kind == b'e';
        if kind == b'g' {
            precision = precision.max(1);
            d.round(d.first + precision as i32 - 1);
            let x = -d.first;
            exponent = !nought && (x < -4 || x >= precision as i32);
            // digits after the point; without `#`, no zeros at the end
            let after = if exponent {
                precision as i32 - 1
            } else {
                precision as i32 - 1 - x
            };
            let base = if exponent { d.first } else { 0 };
            let after = if s.alt {
                after
            } else {
                (0..=after)
                    .rev()
                    .find(|&k| k == 0 || d.at(base + k) != 0)
                    .unwrap_or(0)
            };
            precision = after.max(0) as usize;
        } else {
            d.round(precision as i32 + if exponent { d.first } else { 0 });
        }
        // The first digit's place, and how many come before the point.
        let start = if exponent { d.first } else { d.first.min(0) };
        let whole = if exponent { 1 } else { (1 - start) as usize };
        let point = precision > 0 || s.alt;
        let n = whole + usize::from(point) + precision + if exponent { 5 } else { 0 };
        self.field(s, prefix, n, &mut |p| {
            for k in 0..whole + precision {
                if k == whole && point {
                    p.out(u32::from(b'.'));
                }
                p.out(u32::from(b'0') + d.at(start + k as i32));
            }
            if precision == 0 && point {
                p.out(u32::from(b'.'));
            }
            if exponent {
                let x = if nought { 0 } else { -d.first };
                p.out(u32::from(if upper { b'E' } else { b'e' }));
                p.out(u32::from(if x < 0 { b'-' } else { b'+' }));
                for by in [100, 10, 1] {
                    p.out(u32::from(b'0') + x.unsigned_abs() / by % 10);
                }
            }
        });
    }

    /// The format at `f`; how many characters came out.
    ///
    /// # Safety
    /// `f` is a string, and each argument what it says there.
    #[optimize(size)]
    pub unsafe fn run(mut self, f: *const c_void) -> i32 {
        let own = self.wide;
        let mut at = 0;
        let mut read = || {
            // SAFETY: up to the string's end, which is read once.
            let c = unsafe { char_at(f, own, at) };
            at += usize::from(c != 0);
            c
        };
        let ascii = |c: u32| u8::try_from(c).unwrap_or(b'?');
        loop {
            let c = read();
            if c == 0 {
                return self.count;
            }
            if c != u32::from(b'%') {
                self.out(c);
                continue;
            }
            let mut s = Spec::default();
            let mut c = read();
            loop {
                match ascii(c) {
                    b'-' => s.left = true,
                    b'+' => s.plus = true,
                    b' ' => s.space = true,
                    b'#' => s.alt = true,
                    b'0' => s.zero = true,
                    _ => break,
                }
                c = read();
            }
            // (no wider than any screen or file asks: a program's mistake
            // isn't written out for minutes)
            const WIDEST: usize = 1 << 16;
            let number =
                |c: &mut u32, read: &mut dyn FnMut() -> u32, next: &mut dyn FnMut() -> u32| {
                    if *c == u32::from(b'*') {
                        *c = read();
                        return next() as i32;
                    }
                    let mut n = 0;
                    while let d @ b'0'..=b'9' = ascii(*c) {
                        n = (n * 10 + i32::from(d - b'0')).min(WIDEST as i32);
                        *c = read();
                    }
                    n
                };
            let width = number(&mut c, &mut read, self.next);
            s.left |= width < 0;
            s.width = (width.unsigned_abs() as usize).min(WIDEST);
            if c == u32::from(b'.') {
                c = read();
                let n = number(&mut c, &mut read, self.next);
                s.precision = usize::try_from(n).ok().map(|n| n.min(WIDEST));
            }
            // The argument's size: `h` short (and narrow), `l` long (and
            // wide), `I64` and `ll` eight bytes.
            let (mut short, mut wide, mut long) = (false, false, false);
            loop {
                match ascii(c) {
                    b'h' => short = true,
                    b'l' => (long, wide) = (wide, true),
                    b'w' => wide = true,
                    b'L' => {}
                    b'I' => {
                        // (its number: read past, one digit at a time)
                        c = read();
                        long = c == u32::from(b'6');
                        if matches!(ascii(c), b'6' | b'3') {
                            read();
                            c = read();
                        }
                        continue;
                    }
                    _ => break,
                }
                c = read();
            }
            let kind = ascii(c);
            // `%s` is the function's own width, `%S` the other.
            let wide = !short && (wide || own != matches!(kind, b'S' | b'C'));
            match kind {
                b'd' | b'i' => {
                    let v = if long {
                        self.long() as i64
                    } else if short {
                        i64::from((self.next)() as i16)
                    } else {
                        i64::from((self.next)() as i32)
                    };
                    let sign: &[u8] = match (v < 0, s.plus, s.space) {
                        (true, ..) => b"-",
                        (_, true, _) => b"+",
                        (.., true) => b" ",
                        _ => b"",
                    };
                    self.whole(&mut s, v.unsigned_abs(), 10, false, sign);
                }
                b'u' | b'x' | b'X' | b'o' => {
                    let v = if long {
                        self.long()
                    } else if short {
                        u64::from((self.next)() as u16)
                    } else {
                        u64::from((self.next)())
                    };
                    let (base, prefix): (_, &[u8]) = match kind {
                        b'u' => (10, b""),
                        b'o' => (8, b""),
                        b'x' if s.alt && v != 0 => (16, b"0x"),
                        b'X' if s.alt && v != 0 => (16, b"0X"),
                        _ => (16, b""),
                    };
                    self.whole(&mut s, v, base, kind == b'X', prefix);
                }
                b'p' => {
                    s.precision = Some(8);
                    let v = (self.next)();
                    self.whole(&mut s, u64::from(v), 16, true, b"");
                }
                b'c' | b'C' => {
                    let v = (self.next)();
                    let v = if wide { v & 0xFFFF } else { v & 0xFF };
                    self.field(&s, b"", 1, &mut |p| p.out(v));
                }
                b's' | b'S' => {
                    let at = (self.next)() as usize as *const c_void;
                    // SAFETY: the caller's, of the width it said.
                    unsafe { self.string(&s, at, wide) };
                }
                b'e' | b'E' | b'f' | b'g' | b'G' => {
                    let bits = self.long();
                    self.double(&mut s, bits, kind | 0x20, kind.is_ascii_uppercase());
                }
                b'n' => {
                    let at = (self.next)() as usize as *mut i32;
                    // SAFETY: the program's own number, as it says.
                    unsafe { at.write_unaligned(self.count) };
                }
                // (`%%`, and what is no conversion: itself)
                _ if c == 0 => return self.count,
                _ => self.out(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (`%s` can't be tried here with a real address: a PC's is longer than
    /// a word. `string` is, by itself.)
    fn say(f: &str, args: &[u32]) -> String {
        let f: Vec<u8> = f.bytes().chain([0]).collect();
        let mut args = args.iter().copied();
        let mut got = vec![];
        let mut next = || args.next().expect("an argument");
        let mut put = |c: u32| got.push(c as u8);
        // SAFETY: a string with its end; no pointers among the arguments.
        let n = unsafe { Printer::new(&mut next, &mut put, false).run(f.as_ptr().cast()) };
        assert_eq!(n as usize, got.len());
        assert_eq!(args.next(), None, "all taken");
        String::from_utf8(got).unwrap()
    }

    fn dbl(f: &str, v: f64) -> String {
        let b = v.to_bits();
        say(f, &[b as u32, (b >> 32) as u32])
    }

    #[test]
    fn whole_numbers() {
        assert_eq!(say("a%d,%i%%", &[7, -8i32 as u32]), "a7,-8%");
        assert_eq!(
            say("[%5d][%-5d][%05d]", &[42, 42, -42i32 as u32]),
            "[   42][42   ][-0042]"
        );
        assert_eq!(say("%+d % d %.3d %5.3d", &[1, 2, 3, 4]), "+1  2 003   004");
        assert_eq!(
            say("%x %X %#x %#X %#o %o", &[255, 255, 255, 0, 8, 8]),
            "ff FF 0xff 0 010 10"
        );
        assert_eq!(say("%08lX %p", &[0xAB, 0x10000]), "000000AB 00010000");
        assert_eq!(say("%u %d", &[u32::MAX, 1 << 31]), "4294967295 -2147483648");
        assert_eq!(say("%hd %hu", &[0xFFFF, 0x1_FFFF]), "-1 65535");
        assert_eq!(say("%I64d %d", &[u32::MAX, u32::MAX, 5]), "-1 5");
        assert_eq!(
            say("%I64u|%lld|%I32d|%ld", &[0, 1, 1, 0, 3, 4]),
            "4294967296|1|3|4"
        );
        assert_eq!(say("%*d|%-*d|%.*d", &[4, 1, 4, 1, 2, 1]), "   1|1   |01");
        assert_eq!(say("%*d|%.0d|", &[-3i32 as u32, 1, 0]), "1  ||");
        assert_eq!(say("%c%3c", &[65, 66]), "A  B");
        assert_eq!(say("%", &[]), "");
        assert_eq!(say("50%!", &[]), "50!");
    }

    #[test]
    fn a_string_ends_at_its_end_or_its_precision() {
        let one = |s: Spec, at: *const u8| {
            let mut got = vec![];
            let mut put = |c: u32| got.push(c as u8);
            let mut none = || 0;
            // SAFETY: strings of ours.
            unsafe { Printer::new(&mut none, &mut put, false).string(&s, at.cast(), false) };
            String::from_utf8(got).unwrap()
        };
        let to = |precision| Spec {
            width: 4,
            precision,
            ..Spec::default()
        };
        assert_eq!(one(to(None), c"abcde".as_ptr().cast()), "abcde");
        assert_eq!(one(to(None), c"ab".as_ptr().cast()), "  ab");
        assert_eq!(one(to(Some(3)), b"abc".as_ptr()), " abc", "no end needed");
        assert_eq!(one(to(Some(3)), c"a".as_ptr().cast()), "   a");
        assert_eq!(one(to(None), core::ptr::null()), "(null)");
    }

    #[test]
    fn doubles() {
        assert_eq!(dbl("%f", 3.25), "3.250000");
        assert_eq!(dbl("%.2f", -1234.565), "-1234.57");
        assert_eq!(dbl("%8.1f|", 9.96), "    10.0|");
        assert_eq!(dbl("%08.2f", -1.5), "-0001.50");
        assert_eq!(dbl("%.0f", 0.5), "1", "a half rounds up");
        assert_eq!(dbl("%.0f", 2.5), "3");
        assert_eq!(dbl("%#.0f", 0.4), "0.");
        assert_eq!(dbl("%.0f", 0.04), "0");
        assert_eq!(dbl("%f", 0.0), "0.000000");
        assert_eq!(dbl("%f", -0.0), "-0.000000");
        assert_eq!(dbl("%e", 0.0), "0.000000e+000");
        assert_eq!(dbl("%.3e", 123456.0), "1.235e+005");
        assert_eq!(dbl("%.1E", 9.99e-10), "1.0E-009");
        assert_eq!(dbl("%g", 0.0001), "0.0001");
        assert_eq!(dbl("%g", 0.00001), "1e-005");
        assert_eq!(dbl("%g", 100000.0), "100000");
        assert_eq!(dbl("%g", 999999.5), "1e+006");
        assert_eq!(dbl("%g", 0.0), "0");
        assert_eq!(dbl("%g", 1.5), "1.5");
        assert_eq!(dbl("%#g", 1.5), "1.50000");
        assert_eq!(dbl("%.3g", 1234.0), "1.23e+003");
        assert_eq!(dbl("%f", f64::INFINITY), "1.#INF00");
        assert_eq!(dbl("%f", f64::NEG_INFINITY), "-1.#INF00");
        assert_eq!(dbl("%.20f", 0.1), "0.10000000000000000555");
        assert_eq!(dbl("%.0f", 1e300), format!("{:.0}", 1e300));
        assert_eq!(dbl("%.1074f", 5e-324), format!("{:.1074}", 5e-324));
        assert_eq!(dbl("%.1f", f64::MAX), format!("{:.1}", f64::MAX));
    }

    /// Against Rust's own, which is exact too (but rounds a half to even:
    /// none of these is one).
    #[test]
    fn any_double_comes_out_exact() {
        let mut seed = 1u64;
        for _ in 0..4000 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let v = f64::from_bits(seed);
            if !v.is_finite() {
                continue;
            }
            for p in [0, 3, 17] {
                // (an exact half: up here, to even there)
                let longer = format!("{v:.0$e}", p + 60);
                let (digits, _) = longer.split_once('e').unwrap();
                if digits.ends_with(&format!("5{:059}", 0)) {
                    continue;
                }
                let want = format!("{v:.p$e}");
                let (m, e) = want.split_once('e').unwrap();
                let e: i32 = e.parse().unwrap();
                let sign = if e < 0 { '-' } else { '+' };
                assert_eq!(
                    dbl(&format!("%.{p}e"), v),
                    format!("{m}e{sign}{:03}", e.abs())
                );
            }
            let small = f64::from_bits(seed >> 2 & !(0x7FF << 52) | (1000 + (seed & 63)) << 52);
            assert_eq!(dbl("%.12f", small), format!("{small:.12}"));
        }
    }
}
