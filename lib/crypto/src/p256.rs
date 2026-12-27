//! P-256 (NIST, secp256r1) in constant time, for secrets: WPA3's SAE
//! (group 19, the one WPA3-Personal requires) and TLS 1.3's ECDHE with
//! servers that don't offer X25519. Signature checks on public values stay
//! in [`crate::ecdsa`].
//!
//! The field and the scalars in Montgomery form on eight 32-bit limbs
//! (each product one XScale UMULL; P-256's lowest word makes each
//! reduction's quotient the low word itself), every conditional by mask;
//! points in homogeneous projective coordinates with Renes, Costello and
//! Batina's complete formulas (2016, algorithms 4 and 6 for a = -3), so
//! the identity, doubling through addition and P + (-P) need no branch;
//! scalar multiplication in fixed 4-bit windows, each window's point read
//! from all sixteen by mask. Checked against OpenSSL.

/// Eight 32-bit limbs, least significant first.
type L = [u32; 8];

/// An odd modulus and its Montgomery constants (R = 2^256).
struct Mont {
    m: L,
    /// -m^-1 mod 2^32.
    inv: u32,
    /// R^2 mod m.
    r2: L,
}

/// `x` hex (64 digits, big-endian) into limbs, at compile time.
const fn hex(s: &str) -> L {
    let b = s.as_bytes();
    assert!(b.len() == 64);
    let mut l = [0u32; 8];
    let mut i = 0;
    while i < 64 {
        let c = b[i];
        let v = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("hex"),
        } as u32;
        let k = 63 - i;
        l[k / 8] |= v << (4 * (k % 8));
        i += 1;
    }
    l
}

const P: Mont = Mont {
    m: hex("ffffffff00000001000000000000000000000000ffffffffffffffffffffffff"),
    inv: 1,
    r2: hex("00000004fffffffdfffffffffffffffefffffffbffffffff0000000000000003"),
};

const N: Mont = Mont {
    m: hex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551"),
    inv: 0xee00_bc4f,
    r2: hex("66e12d94f3d956202845b2392b6bec594699799c49bd6fa683244c95be79eea2"),
};

/// b in Montgomery form (b R mod p).
const B: L = hex("dc30061d04874834e5a220abf7212ed6acf005cd78843090d89cdf6229c4bddf");
/// The generator's coordinates.
const GX: L = hex("6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296");
const GY: L = hex("4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5");

/// All ones when `c` is 1, zero when 0.
const fn mask(c: u32) -> u32 {
    0u32.wrapping_sub(c)
}

/// `a - b`; the borrow (0 or 1).
fn sub_b(a: &L, b: &L) -> (L, u32) {
    let mut d = [0u32; 8];
    let mut borrow = 0u64;
    for i in 0..8 {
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
    let mut s = [0u32; 8];
    let mut carry = 0u64;
    for i in 0..8 {
        let v = u64::from(a[i]) + u64::from(b[i]) + carry;
        s[i] = v as u32;
        carry = v >> 32;
    }
    (s, carry as u32)
}

/// `if m { a } else { b }`, by mask.
fn pick(m: u32, a: &L, b: &L) -> L {
    let mut r = [0u32; 8];
    for i in 0..8 {
        r[i] = (a[i] & m) | (b[i] & !m);
    }
    r
}

impl Mont {
    /// `(a + b) mod m`, both below m.
    fn add(&self, a: &L, b: &L) -> L {
        let (s, carry) = add_c(a, b);
        let (t, borrow) = sub_b(&s, &self.m);
        pick(mask(carry | (borrow ^ 1)), &t, &s)
    }

    /// `(a - b) mod m`, both below m.
    fn sub(&self, a: &L, b: &L) -> L {
        let (d, borrow) = sub_b(a, b);
        let (t, _) = add_c(&d, &self.m);
        pick(mask(borrow), &t, &d)
    }

    /// Montgomery product `a b R^-1 mod m` (CIOS), the last subtraction
    /// by mask.
    fn mul(&self, a: &L, b: &L) -> L {
        let mut t = [0u32; 8];
        let mut hi = 0u32;
        for &ai in a {
            let mut c = 0u64;
            for j in 0..8 {
                let v = u64::from(t[j]) + u64::from(ai) * u64::from(b[j]) + c;
                t[j] = v as u32;
                c = v >> 32;
            }
            let v = u64::from(hi) + c;
            let (top, top2) = (v as u32, (v >> 32) as u32);
            let q = t[0].wrapping_mul(self.inv);
            let mut c = (u64::from(t[0]) + u64::from(q) * u64::from(self.m[0])) >> 32;
            for j in 1..8 {
                let v = u64::from(t[j]) + u64::from(q) * u64::from(self.m[j]) + c;
                t[j - 1] = v as u32;
                c = v >> 32;
            }
            let v = u64::from(top) + c;
            t[7] = v as u32;
            hi = top2 + (v >> 32) as u32;
        }
        let (s, borrow) = sub_b(&t, &self.m);
        pick(mask(hi | (borrow ^ 1)), &s, &t)
    }

    fn to_mont(&self, a: &L) -> L {
        self.mul(a, &self.r2)
    }

    fn leave_mont(&self, a: &L) -> L {
        let mut one = [0u32; 8];
        one[0] = 1;
        self.mul(a, &one)
    }

    /// `a^e` for a public exponent `e` (its bits may steer), Montgomery
    /// form in and out.
    fn pow(&self, a: &L, e: &L) -> L {
        let mut r = self.to_mont(&[1, 0, 0, 0, 0, 0, 0, 0]);
        for i in (0..256).rev() {
            r = self.mul(&r, &r);
            if (e[i / 32] >> (i % 32)) & 1 == 1 {
                r = self.mul(&r, a);
            }
        }
        r
    }

    /// `a^(m - 2)` (the inverse for a prime m; 0 for 0), Montgomery form
    /// in and out; the exponent public, so its bits may steer.
    fn inv(&self, a: &L) -> L {
        let mut two = [0u32; 8];
        two[0] = 2;
        let (e, _) = sub_b(&self.m, &two);
        let mut r = self.to_mont(&{
            let mut one = [0u32; 8];
            one[0] = 1;
            one
        });
        for i in (0..256).rev() {
            r = self.mul(&r, &r);
            if (e[i / 32] >> (i % 32)) & 1 == 1 {
                r = self.mul(&r, a);
            }
        }
        r
    }
}

/// Whether `a < m`, by mask (all ones if so).
fn below(a: &L, m: &L) -> u32 {
    mask(sub_b(a, m).1)
}

/// Whether every limb is zero, by mask.
fn zero(a: &L) -> u32 {
    let any = a.iter().fold(0u32, |x, &y| x | y);
    // any == 0 -> 1
    mask(((u64::from(any)).wrapping_sub(1) >> 63) as u32)
}

/// Big-endian 32 bytes into limbs.
fn from_be(b: &[u8; 32]) -> L {
    let mut l = [0u32; 8];
    for (i, w) in b.as_chunks::<4>().0.iter().rev().enumerate() {
        l[i] = u32::from_be_bytes(*w);
    }
    l
}

/// Limbs into big-endian 32 bytes.
fn to_be(l: &L) -> [u8; 32] {
    let mut b = [0u8; 32];
    for (w, v) in b.as_chunks_mut::<4>().0.iter_mut().zip(l.iter().rev()) {
        *w = v.to_be_bytes();
    }
    b
}

/// A point (X : Y : Z), field elements in Montgomery form; Z = 0 the
/// identity.
#[derive(Clone, Copy)]
pub struct Point {
    x: L,
    y: L,
    z: L,
}

impl Point {
    /// The identity (0 : 1 : 0).
    #[must_use]
    pub fn identity() -> Self {
        Self {
            x: [0; 8],
            y: P.to_mont(&[1, 0, 0, 0, 0, 0, 0, 0]),
            z: [0; 8],
        }
    }

    /// The generator.
    #[must_use]
    pub fn generator() -> Self {
        Self {
            x: P.to_mont(&GX),
            y: P.to_mont(&GY),
            z: P.to_mont(&[1, 0, 0, 0, 0, 0, 0, 0]),
        }
    }

    /// From affine coordinates (big-endian), checked below p and on the
    /// curve; `None` otherwise (public input: may branch).
    #[must_use]
    pub fn from_affine(x: &[u8; 32], y: &[u8; 32]) -> Option<Self> {
        let (x, y) = (from_be(x), from_be(y));
        if below(&x, &P.m) == 0 || below(&y, &P.m) == 0 {
            return None;
        }
        let (x, y) = (P.to_mont(&x), P.to_mont(&y));
        let three_x = P.add(&P.add(&x, &x), &x);
        let rhs = P.add(&P.sub(&P.mul(&P.mul(&x, &x), &x), &three_x), &B);
        (P.mul(&y, &y) == rhs).then(|| Self {
            x,
            y,
            z: P.to_mont(&[1, 0, 0, 0, 0, 0, 0, 0]),
        })
    }

    /// From SEC 1's uncompressed form (0x04, X, Y).
    #[must_use]
    pub fn from_sec1(b: &[u8]) -> Option<Self> {
        let b: &[u8; 65] = b.try_into().ok()?;
        if b[0] != 4 {
            return None;
        }
        Self::from_affine(b[1..33].try_into().ok()?, b[33..].try_into().ok()?)
    }

    /// Affine coordinates (big-endian), `None` for the identity (whether
    /// it is the identity is the one thing that may be told).
    #[must_use]
    pub fn to_affine(&self) -> Option<([u8; 32], [u8; 32])> {
        let zi = P.inv(&self.z);
        let x = P.leave_mont(&P.mul(&self.x, &zi));
        let y = P.leave_mont(&P.mul(&self.y, &zi));
        (zero(&self.z) == 0).then(|| (to_be(&x), to_be(&y)))
    }

    /// SEC 1's uncompressed form, `None` for the identity.
    #[must_use]
    pub fn to_sec1(&self) -> Option<[u8; 65]> {
        let (x, y) = self.to_affine()?;
        let mut b = [0u8; 65];
        b[0] = 4;
        b[1..33].copy_from_slice(&x);
        b[33..].copy_from_slice(&y);
        Some(b)
    }

    /// -P.
    #[must_use]
    pub fn neg(&self) -> Self {
        Self {
            x: self.x,
            y: P.sub(&[0; 8], &self.y),
            z: self.z,
        }
    }

    /// P + Q, complete (algorithm 4): any two points, the same code.
    #[must_use]
    pub fn add(&self, q: &Self) -> Self {
        let f = &P;
        let (x1, y1, z1) = (&self.x, &self.y, &self.z);
        let (x2, y2, z2) = (&q.x, &q.y, &q.z);
        let mut t0 = f.mul(x1, x2);
        let mut t1 = f.mul(y1, y2);
        let mut t2 = f.mul(z1, z2);
        let mut t3 = f.add(x1, y1);
        let mut t4 = f.add(x2, y2);
        t3 = f.mul(&t3, &t4);
        t4 = f.add(&t0, &t1);
        t3 = f.sub(&t3, &t4);
        t4 = f.add(y1, z1);
        let mut x3 = f.add(y2, z2);
        t4 = f.mul(&t4, &x3);
        x3 = f.add(&t1, &t2);
        t4 = f.sub(&t4, &x3);
        x3 = f.add(x1, z1);
        let mut y3 = f.add(x2, z2);
        x3 = f.mul(&x3, &y3);
        y3 = f.add(&t0, &t2);
        y3 = f.sub(&x3, &y3);
        let mut z3 = f.mul(&B, &t2);
        x3 = f.sub(&y3, &z3);
        z3 = f.add(&x3, &x3);
        x3 = f.add(&x3, &z3);
        z3 = f.sub(&t1, &x3);
        x3 = f.add(&t1, &x3);
        y3 = f.mul(&B, &y3);
        t1 = f.add(&t2, &t2);
        t2 = f.add(&t1, &t2);
        y3 = f.sub(&y3, &t2);
        y3 = f.sub(&y3, &t0);
        t1 = f.add(&y3, &y3);
        y3 = f.add(&t1, &y3);
        t1 = f.add(&t0, &t0);
        t0 = f.add(&t1, &t0);
        t0 = f.sub(&t0, &t2);
        t1 = f.mul(&t4, &y3);
        t2 = f.mul(&t0, &y3);
        y3 = f.mul(&x3, &z3);
        y3 = f.add(&y3, &t2);
        x3 = f.mul(&t3, &x3);
        x3 = f.sub(&x3, &t1);
        z3 = f.mul(&t4, &z3);
        t1 = f.mul(&t3, &t0);
        z3 = f.add(&z3, &t1);
        Self {
            x: x3,
            y: y3,
            z: z3,
        }
    }

    /// 2P, complete (algorithm 6).
    #[must_use]
    pub fn double(&self) -> Self {
        let f = &P;
        let (x, y, z) = (&self.x, &self.y, &self.z);
        let mut t0 = f.mul(x, x);
        let t1 = f.mul(y, y);
        let mut t2 = f.mul(z, z);
        let mut t3 = f.mul(x, y);
        t3 = f.add(&t3, &t3);
        let mut z3 = f.mul(x, z);
        z3 = f.add(&z3, &z3);
        let mut y3 = f.mul(&B, &t2);
        y3 = f.sub(&y3, &z3);
        let mut x3 = f.add(&y3, &y3);
        y3 = f.add(&x3, &y3);
        x3 = f.sub(&t1, &y3);
        y3 = f.add(&t1, &y3);
        y3 = f.mul(&x3, &y3);
        x3 = f.mul(&x3, &t3);
        t3 = f.add(&t2, &t2);
        t2 = f.add(&t2, &t3);
        z3 = f.mul(&B, &z3);
        z3 = f.sub(&z3, &t2);
        z3 = f.sub(&z3, &t0);
        t3 = f.add(&z3, &z3);
        z3 = f.add(&z3, &t3);
        t3 = f.add(&t0, &t0);
        t0 = f.add(&t3, &t0);
        t0 = f.sub(&t0, &t2);
        t0 = f.mul(&t0, &z3);
        y3 = f.add(&y3, &t0);
        t0 = f.mul(y, z);
        t0 = f.add(&t0, &t0);
        z3 = f.mul(&t0, &z3);
        x3 = f.sub(&x3, &z3);
        z3 = f.mul(&t0, &t1);
        z3 = f.add(&z3, &z3);
        z3 = f.add(&z3, &z3);
        Self {
            x: x3,
            y: y3,
            z: z3,
        }
    }

    /// k P for a secret `k` (big-endian, any 256-bit value: reduced by
    /// the group's order as it goes). Fixed 4-bit windows, top first;
    /// each window's multiple read from all sixteen by mask.
    #[must_use]
    pub fn mul(&self, k: &[u8; 32]) -> Self {
        let mut table = [Self::identity(); 16];
        table[1] = *self;
        for i in 2..16 {
            table[i] = table[i - 1].add(self);
        }
        let mut r = Self::identity();
        for byte in k {
            for nib in [byte >> 4, byte & 15] {
                r = r.double().double().double().double();
                let mut pick = Self::identity();
                for (i, t) in table.iter().enumerate() {
                    let m = mask(u32::from(i as u8 == nib));
                    for j in 0..8 {
                        pick.x[j] = (t.x[j] & m) | (pick.x[j] & !m);
                        pick.y[j] = (t.y[j] & m) | (pick.y[j] & !m);
                        pick.z[j] = (t.z[j] & m) | (pick.z[j] & !m);
                    }
                }
                r = r.add(&pick);
            }
        }
        r
    }
}

/// `(p + 1) / 4`: a square root's exponent (p is 3 mod 4).
const SQRT_E: L = hex("3fffffffc0000000400000000000000000000000400000000000000000000000");

/// `x` (any 48 bytes, big-endian) mod p, in Montgomery form:
/// `hi 2^256 + lo` with `hi` under 2^128, so `hi R + lo` reduced.
fn wide_mod_p(x: &[u8; 48]) -> L {
    let mut hi = [0u8; 32];
    hi[16..].copy_from_slice(&x[..16]);
    let lo = from_be(x[16..].try_into().unwrap_or(&[0; 32]));
    // lo < 2^256 < 2p: one subtraction by mask
    let (t, borrow) = sub_b(&lo, &P.m);
    let lo = pick(mask(borrow), &lo, &t);
    // mul(hi, R^2) = hi 2^256 mod p as a plain value; added to lo, then
    // into Montgomery form once
    let hi_r = P.mul(&from_be(&hi), &P.r2);
    P.to_mont(&P.add(&hi_r, &lo))
}

/// Field helpers on Montgomery elements.
fn fe_eq(a: &L, b: &L) -> u32 {
    let mut d = 0u32;
    for i in 0..8 {
        d |= a[i] ^ b[i];
    }
    zero(&[d, 0, 0, 0, 0, 0, 0, 0])
}

impl Point {
    /// RFC 9380's simplified SWU map for P-256 (section 6.6.2, Z = -10),
    /// straight-line: `u` is the 48 bytes reduced mod p (as WPA3's
    /// hash-to-element takes them, IEEE 802.11-2020 12.4.4.2.3); every
    /// choice by mask, so the time is the same for any input.
    #[must_use]
    pub fn map_to_curve(u_wide: &[u8; 48]) -> Self {
        let f = &P;
        let one = f.to_mont(&[1, 0, 0, 0, 0, 0, 0, 0]);
        let three = f.to_mont(&[3, 0, 0, 0, 0, 0, 0, 0]);
        let z = f.sub(&[0; 8], &f.to_mont(&[10, 0, 0, 0, 0, 0, 0, 0]));
        let a = f.sub(&[0; 8], &three);
        // c1 = -B / A, c2 = B / (Z A)
        let c1 = f.mul(&f.sub(&[0; 8], &B), &f.inv(&a));
        let c2 = f.mul(&B, &f.inv(&f.mul(&z, &a)));
        let u = wide_mod_p(u_wide);
        let tv = f.mul(&z, &f.mul(&u, &u));
        let tv1 = f.inv(&f.add(&f.mul(&tv, &tv), &tv));
        let x1 = pick(zero(&tv1), &c2, &f.mul(&c1, &f.add(&one, &tv1)));
        let g = |x: &L| f.add(&f.sub(&f.mul(&f.mul(x, x), x), &f.mul(&three, x)), &B);
        let gx1 = g(&x1);
        let x2 = f.mul(&tv, &x1);
        let gx2 = g(&x2);
        let y1 = f.pow(&gx1, &SQRT_E);
        let y2 = f.pow(&gx2, &SQRT_E);
        let square = fe_eq(&f.mul(&y1, &y1), &gx1);
        let x = pick(square, &x1, &x2);
        let mut y = pick(square, &y1, &y2);
        // sgn0: the canonical value's lowest bit
        let flip = (f.leave_mont(&u)[0] ^ f.leave_mont(&y)[0]) & 1;
        y = pick(mask(flip), &f.sub(&[0; 8], &y), &y);
        Self { x, y, z: one }
    }

    /// The point with x `x` (big-endian) and y's lowest bit `odd`, and a
    /// mask, all ones when `x` is below p and on the curve (WPA3's
    /// hunting and pecking: the mask stays secret, so it is never a
    /// branch). Constant time.
    #[must_use]
    pub fn lift_x(x: &[u8; 32], odd: u8) -> (u32, Self) {
        let f = &P;
        let xl = from_be(x);
        let ok_range = below(&xl, &f.m);
        let xm = f.to_mont(&pick(ok_range, &xl, &[0; 8]));
        let three = f.to_mont(&[3, 0, 0, 0, 0, 0, 0, 0]);
        let gx = f.add(
            &f.sub(&f.mul(&f.mul(&xm, &xm), &xm), &f.mul(&three, &xm)),
            &B,
        );
        let y = f.pow(&gx, &SQRT_E);
        let square = fe_eq(&f.mul(&y, &y), &gx);
        let flip = (f.leave_mont(&y)[0] ^ u32::from(odd)) & 1;
        let y = pick(mask(flip), &f.sub(&[0; 8], &y), &y);
        (
            ok_range & square,
            Self {
                x: xm,
                y,
                z: f.to_mont(&[1, 0, 0, 0, 0, 0, 0, 0]),
            },
        )
    }

    /// `if m { a } else { b }` by mask (m all ones or zero).
    #[must_use]
    pub fn select(m: u32, a: &Self, b: &Self) -> Self {
        Self {
            x: pick(m, &a.x, &b.x),
            y: pick(m, &a.y, &b.y),
            z: pick(m, &a.z, &b.z),
        }
    }

    /// Whether this is the identity (public: may be told).
    #[must_use]
    pub fn is_identity(&self) -> bool {
        zero(&self.z) != 0
    }
}

/// `val mod (n - 1) + 1` for a 32-byte hash `val` (big-endian), a scalar
/// in [1, n - 1] (WPA3's `val` for the password element), by mask.
#[must_use]
pub fn scalar_from_hash(val: &[u8; 32]) -> [u8; 32] {
    let mut n1 = N.m;
    n1[0] -= 1;
    let v = from_be(val);
    // v < 2^256 < 2 (n - 1): one subtraction by mask
    let (t, borrow) = sub_b(&v, &n1);
    let r = pick(mask(borrow), &v, &t);
    let (r, _) = add_c(&r, &[1, 0, 0, 0, 0, 0, 0, 0]);
    to_be(&r)
}

/// The x coordinate's 32 bytes (SAE's `F`), `None` for the identity.
#[must_use]
pub fn x_of(p: &Point) -> Option<[u8; 32]> {
    p.to_affine().map(|(x, _)| x)
}

/// A scalar in [1, n - 1] as big-endian bytes: `true` when `k` is one.
/// Constant time.
#[must_use]
pub fn scalar_ok(k: &[u8; 32]) -> bool {
    let l = from_be(k);
    below(&l, &N.m) & !zero(&l) != 0
}

/// `(a + b) mod n` for scalars below n (SAE's commit scalar).
#[must_use]
pub fn scalar_add(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
    to_be(&N.add(&from_be(a), &from_be(b)))
}

/// `(a * b) mod n`.
#[must_use]
pub fn scalar_mul(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
    let m = N.mul(&N.to_mont(&from_be(a)), &N.to_mont(&from_be(b)));
    to_be(&N.leave_mont(&m))
}

/// The public key for the private `k` (SEC 1 uncompressed), `None` for a
/// `k` outside [1, n - 1].
#[must_use]
pub fn public(k: &[u8; 32]) -> Option<[u8; 65]> {
    if !scalar_ok(k) {
        return None;
    }
    Point::generator().mul(k).to_sec1()
}

/// ECDH: the shared secret's x coordinate with the peer's SEC 1 point,
/// `None` for a bad key or point (off the curve, not uncompressed) or the
/// identity.
#[must_use]
pub fn ecdh(k: &[u8; 32], peer: &[u8]) -> Option<[u8; 32]> {
    if !scalar_ok(k) {
        return None;
    }
    let q = Point::from_sec1(peer)?;
    q.mul(k).to_affine().map(|(x, _)| x)
}

#[cfg(test)]
mod tests;
