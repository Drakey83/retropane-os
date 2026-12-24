//! P-384 (NIST, secp384r1) ECDH in constant time, for TLS servers that
//! exchange keys on nothing else (R1058; today-0269: stream.radiojar.com,
//! whose 1.2 handshake picks P-384 over the P-256 listed with it, so its
//! stations never played). Signature checks on public values stay in
//! [`crate::ecdsa`].
//!
//! Built as [`crate::p256`] is, on twelve 32-bit limbs: Montgomery form
//! (P-384's lowest word is all ones, so each reduction's quotient is the
//! low word itself), every conditional by mask; Renes, Costello and
//! Batina's complete formulas (2016, algorithms 4 and 6, a = -3) in
//! homogeneous projective coordinates; fixed 4-bit windows, each
//! window's multiple read from all sixteen by mask. Checked against
//! OpenSSL.

/// Twelve 32-bit limbs, least significant first.
type L = [u32; 12];

/// `x` hex (96 digits, big-endian) into limbs, at compile time.
const fn hex(s: &str) -> L {
    let b = s.as_bytes();
    assert!(b.len() == 96);
    let mut l = [0u32; 12];
    let mut i = 0;
    while i < 96 {
        let c = b[i];
        let v = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("hex"),
        } as u32;
        let k = 95 - i;
        l[k / 8] |= v << (4 * (k % 8));
        i += 1;
    }
    l
}

/// p.
const P: L = hex(concat!(
    "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffe",
    "ffffffff0000000000000000ffffffff"
));
/// R^2 mod p (R = 2^384).
const R2: L = hex(concat!(
    "000000000000000000000000000000010000000200000000fffffffe00000000",
    "0000000200000000fffffffe00000001"
));
/// The group's order.
const N: L = hex(concat!(
    "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf",
    "581a0db248b0a77aecec196accc52973"
));
/// b in Montgomery form (b R mod p).
const B: L = hex(concat!(
    "cd08114b604fbff9b62b21f41f022094e3374bee94938ae277f2209b1920022e",
    "f729add87a4c32ec081188719d412dcc"
));
const GX: L = hex(concat!(
    "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a38",
    "5502f25dbf55296c3a545e3872760ab7"
));
const GY: L = hex(concat!(
    "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c0",
    "0a60b1ce1d7e819d7a431d7c90ea0e5f"
));

/// All ones when `c` is 1, zero when 0.
const fn mask(c: u32) -> u32 {
    0u32.wrapping_sub(c)
}

/// `a - b`; the borrow (0 or 1).
fn sub_b(a: &L, b: &L) -> (L, u32) {
    let mut d = [0u32; 12];
    let mut borrow = 0u64;
    for i in 0..12 {
        let v = u64::from(a[i])
            .wrapping_sub(u64::from(b[i]))
            .wrapping_sub(borrow);
        d[i] = v as u32;
        borrow = (v >> 63) & 1;
    }
    (d, borrow as u32)
}

/// `a + b`; the carry (0 or 1).
fn add_c(a: &L, b: &L) -> (L, u32) {
    let mut s = [0u32; 12];
    let mut carry = 0u64;
    for i in 0..12 {
        let v = u64::from(a[i]) + u64::from(b[i]) + carry;
        s[i] = v as u32;
        carry = v >> 32;
    }
    (s, carry as u32)
}

/// `if m { a } else { b }`, by mask.
fn pick(m: u32, a: &L, b: &L) -> L {
    let mut r = [0u32; 12];
    for i in 0..12 {
        r[i] = (a[i] & m) | (b[i] & !m);
    }
    r
}

/// `(a + b) mod p`, both below p.
fn add(a: &L, b: &L) -> L {
    let (s, carry) = add_c(a, b);
    let (t, borrow) = sub_b(&s, &P);
    pick(mask(carry | (borrow ^ 1)), &t, &s)
}

/// `(a - b) mod p`, both below p.
fn sub(a: &L, b: &L) -> L {
    let (d, borrow) = sub_b(a, b);
    let (t, _) = add_c(&d, &P);
    pick(mask(borrow), &t, &d)
}

/// Montgomery product `a b R^-1 mod p` (CIOS; -p^-1 mod 2^32 is 1, so
/// each quotient is the low word), the last subtraction by mask.
fn mul(a: &L, b: &L) -> L {
    let mut t = [0u32; 12];
    let mut hi = 0u32;
    for &ai in a {
        let mut c = 0u64;
        for j in 0..12 {
            let v = u64::from(t[j]) + u64::from(ai) * u64::from(b[j]) + c;
            t[j] = v as u32;
            c = v >> 32;
        }
        let v = u64::from(hi) + c;
        let (top, top2) = (v as u32, (v >> 32) as u32);
        let q = t[0];
        let mut c = (u64::from(t[0]) + u64::from(q) * u64::from(P[0])) >> 32;
        for j in 1..12 {
            let v = u64::from(t[j]) + u64::from(q) * u64::from(P[j]) + c;
            t[j - 1] = v as u32;
            c = v >> 32;
        }
        let v = u64::from(top) + c;
        t[11] = v as u32;
        hi = top2 + (v >> 32) as u32;
    }
    let (s, borrow) = sub_b(&t, &P);
    pick(mask(hi | (borrow ^ 1)), &s, &t)
}

const fn one() -> L {
    let mut l = [0u32; 12];
    l[0] = 1;
    l
}

fn to_mont(a: &L) -> L {
    mul(a, &R2)
}

fn leave_mont(a: &L) -> L {
    mul(a, &one())
}

/// `a^(p - 2)`: the inverse (0 for 0), Montgomery form in and out; the
/// exponent public, so its bits may steer.
fn inv(a: &L) -> L {
    let (e, _) = sub_b(&P, &{
        let mut two = [0u32; 12];
        two[0] = 2;
        two
    });
    let mut r = to_mont(&one());
    for i in (0..384).rev() {
        r = mul(&r, &r);
        if (e[i / 32] >> (i % 32)) & 1 == 1 {
            r = mul(&r, a);
        }
    }
    r
}

/// Whether `a < m`, by mask.
fn below(a: &L, m: &L) -> u32 {
    mask(sub_b(a, m).1)
}

/// Whether every limb is zero, by mask.
fn zero(a: &L) -> u32 {
    let any = a.iter().fold(0u32, |x, &y| x | y);
    mask(((u64::from(any)).wrapping_sub(1) >> 63) as u32)
}

/// Big-endian 48 bytes into limbs.
fn from_be(b: &[u8; 48]) -> L {
    let mut l = [0u32; 12];
    for (i, w) in b.as_chunks::<4>().0.iter().rev().enumerate() {
        l[i] = u32::from_be_bytes(*w);
    }
    l
}

/// Limbs into big-endian 48 bytes.
fn to_be(l: &L) -> [u8; 48] {
    let mut b = [0u8; 48];
    for (w, v) in b.as_chunks_mut::<4>().0.iter_mut().zip(l.iter().rev()) {
        *w = v.to_be_bytes();
    }
    b
}

/// A point (X : Y : Z), Montgomery form; Z = 0 the identity.
#[derive(Clone, Copy)]
struct Point {
    x: L,
    y: L,
    z: L,
}

impl Point {
    fn identity() -> Self {
        Self {
            x: [0; 12],
            y: to_mont(&one()),
            z: [0; 12],
        }
    }

    fn generator() -> Self {
        Self {
            x: to_mont(&GX),
            y: to_mont(&GY),
            z: to_mont(&one()),
        }
    }

    /// SEC 1's uncompressed form (0x04, X, Y), checked below p and on the
    /// curve (public input: may branch).
    fn from_sec1(b: &[u8]) -> Option<Self> {
        let b: &[u8; 97] = b.try_into().ok()?;
        if b[0] != 4 {
            return None;
        }
        let x = from_be(b[1..49].try_into().ok()?);
        let y = from_be(b[49..].try_into().ok()?);
        if below(&x, &P) == 0 || below(&y, &P) == 0 {
            return None;
        }
        let (x, y) = (to_mont(&x), to_mont(&y));
        let three_x = add(&add(&x, &x), &x);
        let rhs = add(&sub(&mul(&mul(&x, &x), &x), &three_x), &B);
        (mul(&y, &y) == rhs).then(|| Self {
            x,
            y,
            z: to_mont(&one()),
        })
    }

    /// Affine (big-endian), `None` for the identity.
    fn to_affine(&self) -> Option<([u8; 48], [u8; 48])> {
        let zi = inv(&self.z);
        let x = leave_mont(&mul(&self.x, &zi));
        let y = leave_mont(&mul(&self.y, &zi));
        (zero(&self.z) == 0).then(|| (to_be(&x), to_be(&y)))
    }

    /// P + Q, complete (algorithm 4).
    fn add(&self, q: &Self) -> Self {
        let (x1, y1, z1) = (&self.x, &self.y, &self.z);
        let (x2, y2, z2) = (&q.x, &q.y, &q.z);
        let mut t0 = mul(x1, x2);
        let mut t1 = mul(y1, y2);
        let mut t2 = mul(z1, z2);
        let mut t3 = add(x1, y1);
        let mut t4 = add(x2, y2);
        t3 = mul(&t3, &t4);
        t4 = add(&t0, &t1);
        t3 = sub(&t3, &t4);
        t4 = add(y1, z1);
        let mut x3 = add(y2, z2);
        t4 = mul(&t4, &x3);
        x3 = add(&t1, &t2);
        t4 = sub(&t4, &x3);
        x3 = add(x1, z1);
        let mut y3 = add(x2, z2);
        x3 = mul(&x3, &y3);
        y3 = add(&t0, &t2);
        y3 = sub(&x3, &y3);
        let mut z3 = mul(&B, &t2);
        x3 = sub(&y3, &z3);
        z3 = add(&x3, &x3);
        x3 = add(&x3, &z3);
        z3 = sub(&t1, &x3);
        x3 = add(&t1, &x3);
        y3 = mul(&B, &y3);
        t1 = add(&t2, &t2);
        t2 = add(&t1, &t2);
        y3 = sub(&y3, &t2);
        y3 = sub(&y3, &t0);
        t1 = add(&y3, &y3);
        y3 = add(&t1, &y3);
        t1 = add(&t0, &t0);
        t0 = add(&t1, &t0);
        t0 = sub(&t0, &t2);
        t1 = mul(&t4, &y3);
        t2 = mul(&t0, &y3);
        y3 = mul(&x3, &z3);
        y3 = add(&y3, &t2);
        x3 = mul(&t3, &x3);
        x3 = sub(&x3, &t1);
        z3 = mul(&t4, &z3);
        t1 = mul(&t3, &t0);
        z3 = add(&z3, &t1);
        Self {
            x: x3,
            y: y3,
            z: z3,
        }
    }

    /// 2P, complete (algorithm 6).
    fn double(&self) -> Self {
        let (x, y, z) = (&self.x, &self.y, &self.z);
        let mut t0 = mul(x, x);
        let t1 = mul(y, y);
        let mut t2 = mul(z, z);
        let mut t3 = mul(x, y);
        t3 = add(&t3, &t3);
        let mut z3 = mul(x, z);
        z3 = add(&z3, &z3);
        let mut y3 = mul(&B, &t2);
        y3 = sub(&y3, &z3);
        let mut x3 = add(&y3, &y3);
        y3 = add(&x3, &y3);
        x3 = sub(&t1, &y3);
        y3 = add(&t1, &y3);
        y3 = mul(&x3, &y3);
        x3 = mul(&x3, &t3);
        t3 = add(&t2, &t2);
        t2 = add(&t2, &t3);
        z3 = mul(&B, &z3);
        z3 = sub(&z3, &t2);
        z3 = sub(&z3, &t0);
        t3 = add(&z3, &z3);
        z3 = add(&z3, &t3);
        t3 = add(&t0, &t0);
        t0 = add(&t3, &t0);
        t0 = sub(&t0, &t2);
        t0 = mul(&t0, &z3);
        y3 = add(&y3, &t0);
        t0 = mul(y, z);
        t0 = add(&t0, &t0);
        z3 = mul(&t0, &z3);
        x3 = sub(&x3, &z3);
        z3 = mul(&t0, &t1);
        z3 = add(&z3, &z3);
        z3 = add(&z3, &z3);
        Self {
            x: x3,
            y: y3,
            z: z3,
        }
    }

    /// k P for a secret `k` (big-endian): fixed 4-bit windows, top first,
    /// each window's multiple read from all sixteen by mask.
    fn mul(&self, k: &[u8; 48]) -> Self {
        let mut table = [Self::identity(); 16];
        table[1] = *self;
        for i in 2..16 {
            table[i] = table[i - 1].add(self);
        }
        let mut r = Self::identity();
        for byte in k {
            for nib in [byte >> 4, byte & 15] {
                r = r.double().double().double().double();
                let mut got = Self::identity();
                for (i, t) in table.iter().enumerate() {
                    let m = mask(u32::from(i as u8 == nib));
                    got.x = pick(m, &t.x, &got.x);
                    got.y = pick(m, &t.y, &got.y);
                    got.z = pick(m, &t.z, &got.z);
                }
                r = r.add(&got);
            }
        }
        r
    }
}

/// Whether `k` is a private key: in [1, n - 1].
#[must_use]
pub fn scalar_ok(k: &[u8; 48]) -> bool {
    let l = from_be(k);
    below(&l, &N) & !zero(&l) != 0
}

/// The public key for the private `k` (SEC 1 uncompressed), `None` for a
/// `k` outside [1, n - 1].
#[must_use]
pub fn public(k: &[u8; 48]) -> Option<[u8; 97]> {
    if !scalar_ok(k) {
        return None;
    }
    let (x, y) = Point::generator().mul(k).to_affine()?;
    let mut b = [0u8; 97];
    b[0] = 4;
    b[1..49].copy_from_slice(&x);
    b[49..].copy_from_slice(&y);
    Some(b)
}

/// ECDH: the shared secret's x coordinate with the peer's SEC 1 point,
/// `None` for a bad key or point, or the identity.
#[must_use]
pub fn ecdh(k: &[u8; 48], peer: &[u8]) -> Option<[u8; 48]> {
    if !scalar_ok(k) {
        return None;
    }
    let q = Point::from_sec1(peer)?;
    q.mul(k).to_affine().map(|(x, _)| x)
}

#[cfg(test)]
mod tests;
