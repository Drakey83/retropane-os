//! C's `scanf`, and the numbers in text it and `strtol` read.

use alloc::vec::Vec;

use super::Cx;

/// The text read: a byte or a wide character at a time, one of them put
/// back at most.
pub struct Text<'a> {
    next: &'a mut dyn FnMut() -> Option<u16>,
    back: Option<u16>,
    /// How many were taken.
    pub taken: u32,
}

impl<'a> Text<'a> {
    /// What `next` gives, until its end.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn new(next: &'a mut dyn FnMut() -> Option<u16>) -> Self {
        Self {
            next,
            back: None,
            taken: 0,
        }
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn peek(&mut self) -> Option<u16> {
        if self.back.is_none() {
            self.back = (self.next)();
        }
        self.back
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn take(&mut self) -> Option<u16> {
        let c = self.peek();
        self.back = None;
        self.taken += u32::from(c.is_some());
        c
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn take_if(&mut self, left: &mut u32, f: impl Fn(u16) -> bool) -> Option<u8> {
        let c = self.peek().filter(|&c| *left > 0 && f(c))?;
        *left -= 1;
        self.take();
        Some(c as u8)
    }

    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(is_space) {
            self.take();
        }
    }

    /// Whether one was looked at and not taken.
    #[must_use]
    pub const fn put_back(&self) -> bool {
        self.back.is_some()
    }

    /// A whole number in `base` (0: as it is written), `left` characters at
    /// most: its sign, and it, no more than `u32::MAX`; `None`: no digit.
    /// Past the most, the third is true.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn whole(&mut self, base: u32, mut left: u32) -> Option<(bool, u32, bool)> {
        self.skip_spaces();
        let is = |a: u8| move |c: u16| c == u16::from(a);
        let minus = self.take_if(&mut left, is(b'-')).is_some();
        if !minus {
            self.take_if(&mut left, is(b'+'));
        }
        let mut base = base;
        let mut any = false;
        if (base == 0 || base == 16) && self.take_if(&mut left, is(b'0')).is_some() {
            any = true;
            if self.take_if(&mut left, |c| c | 0x20 == 0x78).is_some() {
                base = 16;
            } else if base == 0 {
                base = 8;
            }
        }
        let base = if base == 0 { 10 } else { base };
        let (mut v, mut over) = (0u32, false);
        let digit = |c: u16| {
            char::from_u32(u32::from(c))
                .and_then(|c| c.to_digit(36))
                .filter(|&d| d < base)
        };
        while let Some(c) = self.take_if(&mut left, |c| digit(c).is_some()) {
            any = true;
            let d = digit(u16::from(c)).unwrap_or(0);
            match v.checked_mul(base).and_then(|v| v.checked_add(d)) {
                Some(n) => v = n,
                None => (v, over) = (u32::MAX, true),
            }
        }
        any.then_some((minus, v, over))
    }

    /// A number with a point or a power, `left` characters at most.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    pub fn real(&mut self, mut left: u32) -> Option<f64> {
        self.skip_spaces();
        // (as it is written, then read by the library: exact)
        let mut s = Vec::new();
        s.extend(self.take_if(&mut left, |c| c == 0x2D || c == 0x2B));
        let digit = |c: u16| (0x30..0x3A).contains(&c);
        let mut digits = 0;
        let mut run = |t: &mut Self, s: &mut Vec<u8>, left: &mut u32| {
            while let Some(c) = t.take_if(left, digit) {
                s.push(c);
                digits += 1;
            }
        };
        run(self, &mut s, &mut left);
        if let Some(p) = self.take_if(&mut left, |c| c == 0x2E) {
            s.push(p);
            run(self, &mut s, &mut left);
        }
        if digits == 0 {
            return None;
        }
        if self.take_if(&mut left, |c| c | 0x20 == 0x65).is_some() {
            let whole = s.len();
            s.push(b'e');
            s.extend(self.take_if(&mut left, |c| c == 0x2D || c == 0x2B));
            let from = s.len();
            while let Some(c) = self.take_if(&mut left, digit) {
                s.push(c);
            }
            if s.len() == from {
                s.truncate(whole);
            }
        }
        Some(number(&s))
    }
}

/// A number's text as a number: exact for what people and settings files
/// write (15 digits, a power of ten to 22), a few last bits off past that (the very
/// largest there is may come out as without end).
/// (Rust's own reader is exact for all and takes 13 KB of tables.)
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn number(s: &[u8]) -> f64 {
    let (mut m, mut e, mut point, mut at) = (0u64, 0i32, false, 0);
    while let Some(&c) = s.get(at) {
        at += 1;
        match c {
            b'0'..=b'9' if m < u64::MAX / 10 - 9 => {
                m = m * 10 + u64::from(c - b'0');
                e -= i32::from(point);
            }
            // (past 18 digits only their number counts)
            b'0'..=b'9' => e += i32::from(!point),
            b'.' => point = true,
            b'e' => break,
            _ => {}
        }
    }
    let (mut said, mut minus) = (0i32, false);
    for &c in &s[at..] {
        match c {
            b'-' => minus = true,
            b'0'..=b'9' => said = (said * 10 + i32::from(c - b'0')).min(9_999),
            _ => {}
        }
    }
    e += if minus { -said } else { said };
    let mut v = m as f64;
    if e.unsigned_abs() <= 22 {
        let ten = (0..e.unsigned_abs()).fold(1.0, |t, _| t * 10.0);
        v = if e < 0 { v / ten } else { v * ten };
    } else if m != 0 {
        const TENS: [f64; 9] = [1e1, 1e2, 1e4, 1e8, 1e16, 1e32, 1e64, 1e128, 1e256];
        let mut n = e.unsigned_abs();
        if n >= 512 {
            // (far past what there is: nothing, or without end)
            return if e < 0 { 0.0 } else { f64::INFINITY } * sign(s);
        }
        for t in TENS {
            if n & 1 != 0 {
                v = if e < 0 { v / t } else { v * t };
            }
            n >>= 1;
        }
    }
    v * sign(s)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn sign(s: &[u8]) -> f64 {
    if s.first() == Some(&b'-') { -1.0 } else { 1.0 }
}

/// Whether C calls it a space.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn is_space(c: u16) -> bool {
    c == 0x20 || (9..14).contains(&c)
}

/// `scanf`: `from` read as the format at `format` says (`wide`: of wide
/// characters), the places for what is found from argument list `list` on.
/// How many were filled; -1: the text ended before the first.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn scan(cx: &Cx<'_>, from: &mut Text<'_>, format: u32, wide: bool, mut list: u32) -> i32 {
    let step = if wide { 2 } else { 1 };
    let mut at = format;
    let mut next = || {
        let c = if wide {
            cx.half(at)
        } else {
            u16::from(cx.byte(at))
        };
        at += step;
        c
    };
    let mut filled = 0;
    let mut c = next();
    while c != 0 {
        if is_space(c) {
            from.skip_spaces();
            c = next();
            continue;
        }
        if c != u16::from(b'%') {
            if from.peek() != Some(c) {
                return ended(from, filled);
            }
            from.take();
            c = next();
            continue;
        }
        c = next();
        let store = c != u16::from(b'*');
        if !store {
            c = next();
        }
        let mut most = 0;
        while (0x30..0x3A).contains(&c) {
            most = most * 10 + u32::from(c - 0x30);
            c = next();
        }
        let mut size = 0u8;
        while let Some(s) = u8::try_from(c).ok().filter(|c| b"hlLwI".contains(c)) {
            c = next();
            size = s;
            if s == b'I' {
                // `I64`
                (_, c) = (next(), next());
            }
        }
        let kind = u8::try_from(c).unwrap_or(0);
        if kind == b'%' {
            from.skip_spaces();
            if from.peek() != Some(c) {
                return ended(from, filled);
            }
            from.take();
            c = next();
            continue;
        }
        let to = if store && kind != 0 {
            list += 4;
            cx.word(list - 4)
        } else {
            0
        };
        let left = if most == 0 { u32::MAX } else { most };
        if !matches!(kind, b'c' | b'C' | b'[' | b'n') {
            from.skip_spaces();
        }
        if kind != b'n' && from.peek().is_none() {
            return ended(from, filled);
        }
        match kind {
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' => {
                let base = match kind {
                    b'i' => 0,
                    b'x' | b'X' | b'p' => 16,
                    b'o' => 8,
                    _ => 10,
                };
                let Some((minus, v, _)) = from.whole(base, left) else {
                    return filled;
                };
                let v = if minus { v.wrapping_neg() } else { v };
                if store {
                    match size {
                        b'h' => cx.m.write(to, &(v as u16).to_le_bytes()),
                        b'I' => {
                            let high = if minus { u32::MAX } else { 0 };
                            cx.put(to, &[v, high]);
                        }
                        _ => cx.put(to, &[v]),
                    }
                }
            }
            b'f' | b'e' | b'g' | b'E' | b'G' => {
                let Some(v) = from.real(left) else {
                    return filled;
                };
                if store && size == b'l' {
                    cx.m.write(to, &v.to_le_bytes());
                } else if store {
                    cx.m.write(to, &(v as f32).to_le_bytes());
                }
            }
            b's' | b'S' | b'c' | b'C' | b'[' => {
                let set = if kind == b'[' {
                    let mut set = Vec::new();
                    let mut k = next();
                    let not = k == u16::from(b'^');
                    if not {
                        k = next();
                    }
                    // (a bracket first is one of them)
                    loop {
                        set.push(k);
                        k = next();
                        if k == u16::from(b']') || k == 0 {
                            break;
                        }
                    }
                    Some((not, set))
                } else {
                    None
                };
                // (small letters: as wide as the format; capitals: the other)
                let small = kind.is_ascii_lowercase() || kind == b'[';
                let wide_to = match size {
                    b'h' => false,
                    b'l' | b'w' => true,
                    _ => small == wide,
                };
                let one = matches!(kind, b'c' | b'C');
                let left = if one { most.max(1) } else { left };
                let mut put = to;
                let mut n = 0;
                let step = if wide_to { 2 } else { 1 };
                while n < left
                    && let Some(c) = from.peek()
                    && match &set {
                        None => one || !is_space(c),
                        Some((not, s)) => in_set(s, c) != *not,
                    }
                {
                    from.take();
                    n += 1;
                    if store {
                        cx.m.write(put, &c.to_le_bytes()[..step]);
                        put += step as u32;
                    }
                }
                if n == 0 || (one && n < left) {
                    return filled;
                }
                if store && !one {
                    cx.m.write(put, &[0; 2][..step]);
                }
            }
            b'n' => cx.put(to, &[from.taken]),
            _ => return filled,
        }
        filled += i32::from(store && kind != b'n');
        c = next();
    }
    filled
}

/// The text didn't go on as asked: -1 if it was over before anything.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn ended(from: &mut Text<'_>, filled: i32) -> i32 {
    if filled == 0 && from.peek().is_none() {
        -1
    } else {
        filled
    }
}

/// Whether `c` is in what stood between the brackets: `a-z` is a run.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn in_set(set: &[u16], c: u16) -> bool {
    let mut k = 0;
    while let Some(&a) = set.get(k) {
        if set.get(k + 1) == Some(&0x2D)
            && let Some(&b) = set.get(k + 2)
        {
            if (a..=b).contains(&c) {
                return true;
            }
            k += 3;
        } else {
            if a == c {
                return true;
            }
            k += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_reads_as_the_exact_reader_says() {
        for s in [
            "0",
            "1.5",
            "-0.1",
            "640.480",
            "3.141592653589793",
            "1e22",
            "123456789012345",
            "9.80665",
        ] {
            assert_eq!(number(s.as_bytes()), s.parse::<f64>().unwrap(), "{s}");
        }
        for s in [
            "1.7976e308",
            "2.5e-300",
            "12345678901234567890123",
            "0.00000000000000000000000012345",
            "6.02214076e23",
        ] {
            let want: f64 = s.parse().unwrap();
            assert!((number(s.as_bytes()) / want - 1.0).abs() < 2e-15, "{s}");
        }
        assert_eq!(number(b"1e999"), f64::INFINITY);
        assert_eq!(number(b"-1e-999"), 0.0);
    }
}
