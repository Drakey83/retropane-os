//! Modular arithmetic for signature checks: one Montgomery form generic
//! over its limb count, serving P-256 (8 limbs), P-384 (12) and RSA to
//! 4096 bits (128). Only public values pass through it (certificates,
//! signatures, public keys), so it may branch on them; nothing secret is
//! ever given to it (the key exchange has its own constant-time field,
//! [`crate::x25519`]).

/// A number of `N` 32-bit limbs, least significant first.
pub type Limbs<const N: usize> = [u32; N];

/// `a >= b`.
fn ge<const N: usize>(a: &Limbs<N>, b: &Limbs<N>) -> bool {
    for i in (0..N).rev() {
        if a[i] != b[i] {
            return a[i] > b[i];
        }
    }
    true
}

/// `a - b` in place; the borrow out.
fn sub_in<const N: usize>(a: &mut Limbs<N>, b: &Limbs<N>) -> bool {
    let mut borrow = 0u64;
    for (x, y) in a.iter_mut().zip(b) {
        let d = u64::from(*x)
            .wrapping_sub(u64::from(*y))
            .wrapping_sub(borrow);
        *x = d as u32;
        borrow = (d >> 63) & 1;
    }
    borrow != 0
}

/// `a + b` in place; the carry out.
fn add_in<const N: usize>(a: &mut Limbs<N>, b: &Limbs<N>) -> bool {
    let mut carry = 0u64;
    for (x, y) in a.iter_mut().zip(b) {
        let s = u64::from(*x) + u64::from(*y) + carry;
        *x = s as u32;
        carry = s >> 32;
    }
    carry != 0
}

/// Big-endian bytes into limbs (`None` if longer than `N` limbs hold
/// once leading zeros are dropped).
#[must_use]
pub fn from_be<const N: usize>(b: &[u8]) -> Option<Limbs<N>> {
    let start = b.iter().position(|&x| x != 0).unwrap_or(b.len());
    let b = &b[start..];
    if b.len() > 4 * N {
        return None;
    }
    let mut l = [0u32; N];
    for (i, byte) in b.iter().rev().enumerate() {
        l[i / 4] |= u32::from(*byte) << (8 * (i % 4));
    }
    Some(l)
}

/// Limbs into `out` big-endian (its length; the high part dropped).
pub fn to_be<const N: usize>(l: &Limbs<N>, out: &mut [u8]) {
    let n = out.len();
    for (i, o) in out.iter_mut().enumerate() {
        let k = n - 1 - i;
        *o = if k / 4 < N {
            (l[k / 4] >> (8 * (k % 4))) as u8
        } else {
            0
        };
    }
}

/// Whether it is zero.
#[must_use]
pub fn is_zero<const N: usize>(a: &Limbs<N>) -> bool {
    a.iter().all(|&x| x == 0)
}

/// An odd modulus and its Montgomery constants (R = 2^(32 N)).
#[derive(Clone, Copy, Debug)]
pub struct Modulus<const N: usize> {
    m: Limbs<N>,
    /// -m^-1 mod 2^32.
    inv: u32,
    /// R^2 mod m.
    r2: Limbs<N>,
}

impl<const N: usize> Modulus<N> {
    /// `None` for an even modulus or one below 3.
    #[must_use]
    #[inline(never)]
    pub fn new(m: Limbs<N>) -> Option<Self> {
        if m[0] & 1 == 0 {
            return None;
        }
        let mut small = [0u32; N];
        small[0] = 3;
        if !ge(&m, &small) {
            return None;
        }
        // Newton's iteration for m0^-1 mod 2^32
        let mut x = 1u32;
        for _ in 0..5 {
            x = x.wrapping_mul(2u32.wrapping_sub(m[0].wrapping_mul(x)));
        }
        let mut s = Self {
            m,
            inv: x.wrapping_neg(),
            r2: [0; N],
        };
        // R^2 mod m: 1 doubled 64 N times
        let mut r = [0u32; N];
        r[0] = 1;
        for _ in 0..64 * N {
            r = s.add(&r, &r);
        }
        s.r2 = r;
        Some(s)
    }

    /// The modulus.
    #[must_use]
    pub const fn m(&self) -> &Limbs<N> {
        &self.m
    }

    /// `a mod m` for any `a` of `N` limbs.
    #[must_use]
    pub fn reduce(&self, a: &Limbs<N>) -> Limbs<N> {
        // a * R / R: Montgomery with R^2 then 1 keeps a < m
        let one = self.one_plain();
        self.mul(&self.mul(a, &self.r2), &one)
    }

    fn one_plain(&self) -> Limbs<N> {
        let mut one = [0u32; N];
        one[0] = 1;
        one
    }

    /// `(a + b) mod m`, both below m.
    #[must_use]
    pub fn add(&self, a: &Limbs<N>, b: &Limbs<N>) -> Limbs<N> {
        let mut s = *a;
        let carry = add_in(&mut s, b);
        if carry || ge(&s, &self.m) {
            sub_in(&mut s, &self.m);
        }
        s
    }

    /// `(a - b) mod m`, both below m.
    #[must_use]
    pub fn sub(&self, a: &Limbs<N>, b: &Limbs<N>) -> Limbs<N> {
        let mut d = *a;
        if sub_in(&mut d, b) {
            add_in(&mut d, &self.m);
        }
        d
    }

    /// Montgomery product `a b R^-1 mod m` (CIOS).
    #[must_use]
    pub fn mul(&self, a: &Limbs<N>, b: &Limbs<N>) -> Limbs<N> {
        let mut t = [0u32; N];
        self.mul_to(a, b, &mut t);
        t
    }

    /// [`Self::mul`] into `t`, whatever it held.
    fn mul_to(&self, a: &Limbs<N>, b: &Limbs<N>, t: &mut Limbs<N>) {
        t.fill(0);
        let mut t_hi = 0u64;
        for &ai in a {
            let mut c = 0u64;
            for j in 0..N {
                let v = u64::from(t[j]) + u64::from(ai) * u64::from(b[j]) + c;
                t[j] = v as u32;
                c = v >> 32;
            }
            let v = t_hi + c;
            let (top, top2) = (v as u32, v >> 32);
            let q = t[0].wrapping_mul(self.inv);
            let mut c = (u64::from(t[0]) + u64::from(q) * u64::from(self.m[0])) >> 32;
            for j in 1..N {
                let v = u64::from(t[j]) + u64::from(q) * u64::from(self.m[j]) + c;
                t[j - 1] = v as u32;
                c = v >> 32;
            }
            let v = u64::from(top) + c;
            t[N - 1] = v as u32;
            t_hi = top2 + (v >> 32);
        }
        if t_hi != 0 || ge(t, &self.m) {
            sub_in(t, &self.m);
        }
    }

    /// `s^e mod m` in `s`, plain in and out, `s` below m: for a public `e`
    /// (big-endian, its first byte not 0), whose bits decide the time.
    ///
    /// Three numbers held and reused where the plain chain of `to_mont`,
    /// `pow` and `from_mont` made a new one each step (a 4,096-bit key's
    /// check kept 5.7 KB in one frame), and the top bit's two products
    /// skipped.
    #[inline(never)]
    pub fn pow_public(&self, s: &mut Limbs<N>, e: &[u8]) {
        let bits = e.len() * 8 - e.first().map_or(0, |b| b.leading_zeros() as usize);
        debug_assert!(bits > 0 && e[0] != 0);
        let (mut a, mut x, mut y) = ([0u32; N], [0u32; N], [0u32; N]);
        self.mul_to(s, &self.r2, &mut a);
        x.copy_from_slice(&a);
        let (mut r, mut t) = (&mut x, &mut y);
        for i in (0..bits.saturating_sub(1)).rev() {
            self.mul_to(r, r, t);
            core::mem::swap(&mut r, &mut t);
            if e[e.len() - 1 - i / 8] >> (i % 8) & 1 == 1 {
                self.mul_to(r, &a, t);
                core::mem::swap(&mut r, &mut t);
            }
        }
        // out of Montgomery form: times a plain 1
        a.fill(0);
        a[0] = 1;
        self.mul_to(r, &a, s);
    }

    /// Into Montgomery form (`a R mod m`), `a` below m.
    #[must_use]
    pub fn to_mont(&self, a: &Limbs<N>) -> Limbs<N> {
        self.mul(a, &self.r2)
    }

    /// Out of Montgomery form.
    #[must_use]
    pub fn from_mont(&self, a: &Limbs<N>) -> Limbs<N> {
        self.mul(a, &self.one_plain())
    }

    /// 1 in Montgomery form.
    #[must_use]
    pub fn one(&self) -> Limbs<N> {
        self.to_mont(&self.one_plain())
    }

    /// `a^e` for `a` in Montgomery form and `e` big-endian bytes; the
    /// result in Montgomery form.
    #[must_use]
    pub fn pow(&self, a: &Limbs<N>, e: &[u8]) -> Limbs<N> {
        let mut r = self.one();
        for byte in e {
            for bit in (0..8).rev() {
                r = self.mul(&r, &r);
                if byte >> bit & 1 == 1 {
                    r = self.mul(&r, a);
                }
            }
        }
        r
    }

    /// The inverse of `a` (Montgomery form) for a prime modulus, by
    /// Fermat: `a^(m - 2)`.
    #[must_use]
    pub fn inv_prime(&self, a: &Limbs<N>) -> Limbs<N> {
        let mut e = self.m;
        let mut two = [0u32; N];
        two[0] = 2;
        sub_in(&mut e, &two);
        let mut be = [0u8; 512];
        let be = &mut be[..4 * N];
        to_be(&e, be);
        self.pow(a, be)
    }
}

#[cfg(test)]
mod tests {
    use super::{Modulus, from_be, to_be};

    /// The public power is the plain chain's, at every shape of exponent.
    #[test]
    fn the_public_power_is_the_plain_chain_s() {
        let mut x = 0x9E37_79B9u32;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for _ in 0..8 {
            let mut n: [u32; 8] = core::array::from_fn(|_| next());
            n[0] |= 1;
            n[7] |= 1 << 31;
            let m = Modulus::new(n).unwrap();
            let mut s: [u32; 8] = core::array::from_fn(|_| next());
            s[7] >>= 1;
            let e4: &[u8] = &[1, 0, 1];
            for e in [&[1u8][..], &[3], &[17], e4, &[0xFF, 0xFF, 0xFF, 0xFF]] {
                let want = m.from_mont(&m.pow(&m.to_mont(&s), e));
                let mut got = s;
                m.pow_public(&mut got, e);
                assert_eq!(got, want, "e {e:?}");
            }
        }
    }

    #[test]
    fn montgomery_products_and_powers_match_plain_arithmetic() {
        // m = 2^61 - 1 in two limbs: small enough to check with u128
        let m: u128 = (1 << 61) - 1;
        let md = Modulus::<2>::new([m as u32, (m >> 32) as u32]).unwrap();
        let limbs = |v: u128| [v as u32, (v >> 32) as u32];
        let back = |l: [u32; 2]| u128::from(l[0]) | u128::from(l[1]) << 32;
        for (a, b) in [
            (3u128, 5u128),
            (m - 1, m - 1),
            (123_456_789_012, 987_654_321_098),
        ] {
            let (am, bm) = (md.to_mont(&limbs(a)), md.to_mont(&limbs(b)));
            assert_eq!(back(md.from_mont(&md.mul(&am, &bm))), a * b % m);
            assert_eq!(back(md.add(&limbs(a), &limbs(b))), (a + b) % m);
            assert_eq!(back(md.sub(&limbs(a), &limbs(b))), (a + m - b) % m);
            // a^(m-1) = 1 (m prime), and the inverse
            assert_eq!(back(md.from_mont(&md.inv_prime(&am))) * a % m, 1);
        }
        assert!(Modulus::<2>::new([10, 0]).is_none());
        assert!(Modulus::<2>::new([1, 0]).is_none());
    }

    #[test]
    fn bytes_round_trip_and_oversize_is_refused() {
        let l = from_be::<2>(&[0, 0, 1, 2, 3, 4, 5]).unwrap();
        assert_eq!(l, [0x0203_0405, 0x01]);
        let mut out = [0u8; 8];
        to_be(&l, &mut out);
        assert_eq!(out, [0, 0, 0, 1, 2, 3, 4, 5]);
        assert!(from_be::<1>(&[1, 2, 3, 4, 5]).is_none());
        assert_eq!(from_be::<1>(&[0, 0, 0, 0, 0, 7]), Some([7]));
    }
}
