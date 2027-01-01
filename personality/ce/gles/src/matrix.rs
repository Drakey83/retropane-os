//! Matrices and the one division, without floating point.
//!
//! Iterate: a GLES of the time keeps 16.16 matrices and multiplies them in
//! 16.16, so a small scale has a dozen good bits left after two of them.
//! Here a matrix is 28-bit numbers under one shift: as cheap to use (four
//! long multiplies a row on the XScale) and never fewer than 27 good bits
//! in its largest number, whatever the game's units are.

/// 16 numbers, column by column as GL has them, each `m / 2^q`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Matrix {
    /// Each at most `2^28` either way.
    pub m: [i32; 16],
    /// See [`Matrix`].
    pub q: i32,
}

impl Matrix {
    /// The identity.
    pub const ONE: Self = {
        let mut m = [0; 16];
        let one = 1 << 28;
        (m[0], m[5], m[10], m[15]) = (one, one, one, one);
        Self { m, q: 28 }
    };

    /// `w / 2^q`, brought to the most bits that fit.
    fn fit(w: [i64; 16], q: i32) -> Self {
        let most = w.iter().fold(0, |a, v| a | v.unsigned_abs());
        if most == 0 {
            return Self { m: [0; 16], q: 0 };
        }
        let down = 64 - most.leading_zeros() as i32 - 28;
        let m = w.map(|v| {
            if down > 0 {
                ((v + (1 << (down - 1))) >> down) as i32
            } else {
                (v << -down) as i32
            }
        });
        Self { m, q: q - down }
    }

    /// From a program's 16.16 numbers.
    #[must_use]
    pub fn of(x: &[i32; 16]) -> Self {
        Self::fit(x.map(i64::from), 16)
    }

    /// `w / 2^q` of wider numbers.
    #[must_use]
    pub fn wide(w: [i128; 16], q: i32) -> Self {
        let most = w.iter().fold(0, |a, v| a | v.unsigned_abs());
        let down = (128 - most.leading_zeros() as i32 - 62).max(0);
        Self::fit(w.map(|v| (v >> down) as i64), q - down)
    }

    /// `self` times `b`: `b` acts first.
    #[must_use]
    pub fn times(&self, b: &Self) -> Self {
        let mut w = [0; 16];
        for (at, w) in w.iter_mut().enumerate() {
            let (c, r) = (at / 4, at % 4);
            // (four products of 56 bits: 58)
            *w = (0..4)
                .map(|k| i64::from(self.m[k * 4 + r]) * i64::from(b.m[c * 4 + k]))
                .sum();
        }
        Self::fit(w, self.q + b.q)
    }

    /// Row `r` on the point `v` (at most `2^61` either way): a multiple of the answer, one for every
    /// row and point alike while `v` is in one form.
    #[must_use]
    pub fn row(&self, r: usize, v: [i32; 4]) -> i64 {
        (0..4)
            .map(|k| i64::from(self.m[k * 4 + r]) * i64::from(v[k]))
            .sum()
    }
}

/// A matrix's rows for a draw whose points all have the same last number:
/// what that number adds is worked once.
///
/// Iterate: GL's own four products a row are sixteen long multiplies a
/// corner; a game's corners end in one, so twelve do, to the same bit.
pub struct Rows<'a> {
    m: &'a [i32; 16],
    last: [i64; 4],
}

impl<'a> Rows<'a> {
    /// The rows of `m` for points that end in `one`.
    #[must_use]
    pub fn of(m: &'a Matrix, one: i32) -> Self {
        let last = core::array::from_fn(|r| i64::from(m.m[12 + r]) * i64::from(one));
        Self { m: &m.m, last }
    }

    /// As [`Matrix::row`] of every row on `x`, `y`, `z` and the last.
    #[must_use]
    pub fn on(&self, [x, y, z]: [i32; 3]) -> [i64; 4] {
        let [x, y, z] = [x, y, z].map(i64::from);
        let m = |k: usize| i64::from(self.m[k]);
        let row = |r: usize| self.last[r] + m(r) * x + m(4 + r) * y + m(8 + r) * z;
        [row(0), row(1), row(2), row(3)]
    }
}

/// `2^62 / d` for `d` from `2^31`: from `2^30` to `2^31`, right to 2 in the
/// last place.
///
/// Iterate: the XScale has no divide, and the compiler's is a loop of a
/// step a bit; three Newton steps are six long multiplies.
#[must_use]
pub fn recip(d: u32) -> u32 {
    let d = u64::from(d);
    // 48/17 - 32/17 d, d in [0.5, 1): within 1/17
    let mut x = (0xB4B4_B4B4_u64 - ((d * 0x7878_7878) >> 32)).min(0x7FFF_FFFF);
    for _ in 0..3 {
        // x (2 - d x), x with 30 bits after the point
        let e = (1_u64 << 31) - ((d * x) >> 32);
        x = ((x * e) >> 30).min(0x8000_0000);
    }
    x as u32
}

/// `n / d` with 30 bits after the point, for `0 <= n <= d` and `d > 0`.
#[must_use]
pub fn part(n: i64, d: i64) -> i64 {
    let (n, d) = (n.unsigned_abs(), d.unsigned_abs());
    let up = d.leading_zeros();
    let (n, d) = (n << up >> 32, (d << up >> 32) as u32);
    ((n * u64::from(recip(d)) + (1 << 31)) >> 32).min(1 << 30) as i64
}

/// `a / b` where it is asked for once a draw or less: one copy of a wide
/// division (4 KB of code), not one wherever it is written.
#[inline(never)]
#[must_use]
pub fn divide(a: i128, b: i128) -> i128 {
    a / b
}
