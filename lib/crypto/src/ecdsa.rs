//! ECDSA signature checks (FIPS 186-5, SEC 1) on P-256 and P-384, for
//! TLS 1.3's CertificateVerify and the certificates' own signatures:
//! verification only, on public values, over [`crate::bignum`].
//!
//! Points in Jacobian coordinates (a = -3's doubling), u1 G + u2 Q in one
//! joint pass (Shamir's trick: one doubling a bit, not two); every input
//! checked before use: the key on the curve, r and s in [1, n - 1], the
//! signature's DER strict (no padding, no negative, nothing after).

use crate::bignum::{Limbs, Modulus, from_be, is_zero};

/// A curve y^2 = x^3 - 3x + b over p, its generator and order.
pub struct Curve<const N: usize> {
    p: Limbs<N>,
    n: Limbs<N>,
    b: Limbs<N>,
    gx: Limbs<N>,
    gy: Limbs<N>,
}

/// Hex (big-endian, `8 N` digits) into limbs, at compile time.
const fn hex<const N: usize>(s: &str) -> Limbs<N> {
    let b = s.as_bytes();
    assert!(b.len() == 8 * N);
    let mut l = [0u32; N];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let v = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("hex"),
        } as u32;
        let k = b.len() - 1 - i;
        l[k / 8] |= v << (4 * (k % 8));
        i += 1;
    }
    l
}

/// NIST P-256 (secp256r1).
pub const P256: Curve<8> = Curve {
    p: hex("ffffffff00000001000000000000000000000000ffffffffffffffffffffffff"),
    n: hex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551"),
    b: hex("5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b"),
    gx: hex("6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296"),
    gy: hex("4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5"),
};

/// NIST P-384 (secp384r1).
pub const P384: Curve<12> = Curve {
    p: hex(concat!(
        "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffe",
        "ffffffff0000000000000000ffffffff"
    )),
    n: hex(concat!(
        "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf",
        "581a0db248b0a77aecec196accc52973"
    )),
    b: hex(concat!(
        "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875a",
        "c656398d8a2ed19d2a85c8edd3ec2aef"
    )),
    gx: hex(concat!(
        "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a38",
        "5502f25dbf55296c3a545e3872760ab7"
    )),
    gy: hex(concat!(
        "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c0",
        "0a60b1ce1d7e819d7a431d7c90ea0e5f"
    )),
};

/// A point (X, Y, Z) in Montgomery form; Z = 0 the point at infinity.
#[derive(Clone, Copy)]
struct Pt<const N: usize> {
    x: Limbs<N>,
    y: Limbs<N>,
    z: Limbs<N>,
}

struct Field<'a, const N: usize> {
    f: &'a Modulus<N>,
}

impl<const N: usize> Field<'_, N> {
    fn m(&self, a: &Limbs<N>, b: &Limbs<N>) -> Limbs<N> {
        self.f.mul(a, b)
    }
    fn a(&self, a: &Limbs<N>, b: &Limbs<N>) -> Limbs<N> {
        self.f.add(a, b)
    }
    fn s(&self, a: &Limbs<N>, b: &Limbs<N>) -> Limbs<N> {
        self.f.sub(a, b)
    }

    fn inf(&self) -> Pt<N> {
        Pt {
            x: self.f.one(),
            y: self.f.one(),
            z: [0; N],
        }
    }

    /// 2P (dbl-2001-b, a = -3).
    fn double(&self, p: &Pt<N>) -> Pt<N> {
        if is_zero(&p.z) || is_zero(&p.y) {
            return self.inf();
        }
        let delta = self.m(&p.z, &p.z);
        let gamma = self.m(&p.y, &p.y);
        let beta = self.m(&p.x, &gamma);
        let t = self.m(&self.s(&p.x, &delta), &self.a(&p.x, &delta));
        let alpha = self.a(&self.a(&t, &t), &t);
        let beta4 = self.a(&beta, &beta);
        let beta4 = self.a(&beta4, &beta4);
        let x3 = self.s(&self.m(&alpha, &alpha), &self.a(&beta4, &beta4));
        let yz = self.a(&p.y, &p.z);
        let z3 = self.s(&self.s(&self.m(&yz, &yz), &gamma), &delta);
        let g2 = self.m(&gamma, &gamma);
        let g8 = self.a(&g2, &g2);
        let g8 = self.a(&g8, &g8);
        let g8 = self.a(&g8, &g8);
        let y3 = self.s(&self.m(&alpha, &self.s(&beta4, &x3)), &g8);
        Pt {
            x: x3,
            y: y3,
            z: z3,
        }
    }

    /// P + Q (add-2007-bl), the equal and opposite cases handled.
    fn add(&self, p: &Pt<N>, q: &Pt<N>) -> Pt<N> {
        if is_zero(&p.z) {
            return *q;
        }
        if is_zero(&q.z) {
            return *p;
        }
        let z1z1 = self.m(&p.z, &p.z);
        let z2z2 = self.m(&q.z, &q.z);
        let u1 = self.m(&p.x, &z2z2);
        let u2 = self.m(&q.x, &z1z1);
        let s1 = self.m(&self.m(&p.y, &q.z), &z2z2);
        let s2 = self.m(&self.m(&q.y, &p.z), &z1z1);
        let h = self.s(&u2, &u1);
        let r = self.s(&s2, &s1);
        if is_zero(&h) {
            return if is_zero(&r) {
                self.double(p)
            } else {
                self.inf()
            };
        }
        let h2 = self.a(&h, &h);
        let i = self.m(&h2, &h2);
        let j = self.m(&h, &i);
        let r = self.a(&r, &r);
        let v = self.m(&u1, &i);
        let x3 = self.s(&self.s(&self.m(&r, &r), &j), &self.a(&v, &v));
        let s1j = self.m(&s1, &j);
        let y3 = self.s(&self.m(&r, &self.s(&v, &x3)), &self.a(&s1j, &s1j));
        let zz = self.a(&p.z, &q.z);
        let z3 = self.m(&self.s(&self.s(&self.m(&zz, &zz), &z1z1), &z2z2), &h);
        Pt {
            x: x3,
            y: y3,
            z: z3,
        }
    }
}

/// Bit `i` of `a`.
fn bit<const N: usize>(a: &Limbs<N>, i: usize) -> bool {
    a[i / 32] >> (i % 32) & 1 == 1
}

impl<const N: usize> Curve<N> {
    /// The public key's point (SEC 1 uncompressed: 0x04, X, Y), checked
    /// to be on the curve with coordinates below p; in Montgomery form.
    fn point(&self, f: &Modulus<N>, key: &[u8]) -> Option<Pt<N>> {
        if key.len() != 1 + 8 * N || key[0] != 4 {
            return None;
        }
        let x = from_be::<N>(&key[1..=4 * N])?;
        let y = from_be::<N>(&key[1 + 4 * N..])?;
        if !lt(&x, &self.p) || !lt(&y, &self.p) {
            return None;
        }
        let (x, y) = (f.to_mont(&x), f.to_mont(&y));
        let fd = Field { f };
        // y^2 = x^3 - 3x + b
        let x3 = fd.m(&fd.m(&x, &x), &x);
        let three_x = fd.a(&fd.a(&x, &x), &x);
        let rhs = fd.a(&fd.s(&x3, &three_x), &f.to_mont(&self.b));
        (fd.m(&y, &y) == rhs).then_some(Pt { x, y, z: f.one() })
    }

    /// Checks the signature (r, s), big-endian integers, on `hash` (its
    /// leftmost bits, as many as n has) by the public `key`.
    #[must_use]
    pub fn verify(&self, key: &[u8], hash: &[u8], r: &[u8], s: &[u8]) -> bool {
        let (Some(f), Some(nm)) = (Modulus::new(self.p), Modulus::new(self.n)) else {
            return false;
        };
        let (Some(r), Some(s)) = (from_be::<N>(r), from_be::<N>(s)) else {
            return false;
        };
        if is_zero(&r) || is_zero(&s) || !lt(&r, &self.n) || !lt(&s, &self.n) {
            return false;
        }
        let Some(q) = self.point(&f, key) else {
            return false;
        };
        // e: the hash's leftmost bits (n is 32 N bits on both curves)
        let Some(e) = from_be::<N>(&hash[..hash.len().min(4 * N)]) else {
            return false;
        };
        let e = nm.reduce(&e);
        let w = nm.inv_prime(&nm.to_mont(&s));
        let u1 = nm.from_mont(&nm.mul(&nm.to_mont(&e), &w));
        let u2 = nm.from_mont(&nm.mul(&nm.to_mont(&r), &w));
        let fd = Field { f: &f };
        let g = Pt {
            x: f.to_mont(&self.gx),
            y: f.to_mont(&self.gy),
            z: f.one(),
        };
        let gq = fd.add(&g, &q);
        let mut acc = fd.inf();
        for i in (0..32 * N).rev() {
            acc = fd.double(&acc);
            match (bit(&u1, i), bit(&u2, i)) {
                (true, true) => acc = fd.add(&acc, &gq),
                (true, false) => acc = fd.add(&acc, &g),
                (false, true) => acc = fd.add(&acc, &q),
                (false, false) => {}
            }
        }
        if is_zero(&acc.z) {
            return false;
        }
        // x = X / Z^2, then mod n
        let zi = f.inv_prime(&acc.z);
        let x = f.from_mont(&f.mul(&acc.x, &f.mul(&zi, &zi)));
        let x = if lt(&x, &self.n) {
            x
        } else {
            nm.sub(&x, &self.n)
        };
        x == r
    }

    /// [`Curve::verify`] with the signature as DER's `ECDSA-Sig-Value`
    /// (a SEQUENCE of two INTEGERs), read strictly.
    #[must_use]
    pub fn verify_der(&self, key: &[u8], hash: &[u8], sig: &[u8]) -> bool {
        let Some((r, s)) = der_pair(sig) else {
            return false;
        };
        self.verify(key, hash, r, s)
    }
}

/// `a < b`.
fn lt<const N: usize>(a: &Limbs<N>, b: &Limbs<N>) -> bool {
    for i in (0..N).rev() {
        if a[i] != b[i] {
            return a[i] < b[i];
        }
    }
    false
}

/// One DER length (short or long form, minimal); the length and the
/// bytes after it.
fn der_len(b: &[u8]) -> Option<(usize, &[u8])> {
    let (&first, rest) = b.split_first()?;
    if first < 0x80 {
        return Some((usize::from(first), rest));
    }
    let n = usize::from(first & 0x7F);
    if n == 0 || n > 2 || rest.len() < n {
        return None;
    }
    let len = rest[..n]
        .iter()
        .fold(0usize, |a, &x| a << 8 | usize::from(x));
    // minimal: a long form only past 127, no leading zero byte
    if len < 0x80 || rest[0] == 0 {
        return None;
    }
    Some((len, &rest[n..]))
}

/// One DER INTEGER, positive and minimal; its magnitude and the rest.
fn der_uint(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let (&tag, rest) = b.split_first()?;
    if tag != 0x02 {
        return None;
    }
    let (len, rest) = der_len(rest)?;
    if len == 0 || rest.len() < len {
        return None;
    }
    let (v, rest) = rest.split_at(len);
    // negative, or a needless leading zero
    if v[0] & 0x80 != 0 || (len > 1 && v[0] == 0 && v[1] & 0x80 == 0) {
        return None;
    }
    Some((v, rest))
}

/// `SEQUENCE { INTEGER r, INTEGER s }` and nothing after.
fn der_pair(sig: &[u8]) -> Option<(&[u8], &[u8])> {
    let (&tag, rest) = sig.split_first()?;
    if tag != 0x30 {
        return None;
    }
    let (len, rest) = der_len(rest)?;
    if rest.len() != len {
        return None;
    }
    let (r, rest) = der_uint(rest)?;
    let (s, rest) = der_uint(rest)?;
    rest.is_empty().then_some((r, s))
}

#[cfg(test)]
mod tests;
