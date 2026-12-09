//! X25519 (RFC 7748), TLS 1.3's key exchange: the client's key share and
//! the shared secret.
//!
//! The field mod 2^255 - 19 in ten limbs of 26 and 25 bits alternately
//! (ref10's layout), so each product is one 32 x 32 multiply into 64 bits
//! (the XScale's `SMULL`/`SMLAL`) and a whole product sums in an `i64`;
//! the Montgomery ladder of RFC 7748 §5 with a masked swap, the scalar's
//! bits the only thing that varies and none of them chooses a branch or
//! an address; the inverse by the fixed 254-squaring chain. Written from
//! the RFC; checked against its vectors and against OpenSSL.

/// A field element: ten signed limbs, bit `26 * ceil(i / 2) + 25 *
/// floor(i / 2)` the start of limb `i`.
#[derive(Clone, Copy)]
struct Fe([i64; 10]);

/// The width of limb `i`.
const fn width(i: usize) -> u32 {
    if i.is_multiple_of(2) { 26 } else { 25 }
}

impl Fe {
    const ZERO: Self = Self([0; 10]);
    const ONE: Self = Self([1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);

    /// From 32 little-endian bytes, the top bit ignored (RFC 7748 §5).
    fn from_bytes(b: &[u8; 32]) -> Self {
        let mut w = [0u8; 40];
        w[..32].copy_from_slice(b);
        w[31] &= 0x7F;
        let mut f = [0i64; 10];
        let mut pos = 0usize;
        for (i, l) in f.iter_mut().enumerate() {
            let byte = pos / 8;
            let mut v = 0u64;
            for k in 0..5 {
                v |= u64::from(w[byte + k]) << (8 * k);
            }
            *l = ((v >> (pos % 8)) & ((1 << width(i)) - 1)) as i64;
            pos += width(i) as usize;
        }
        Self(f)
    }

    /// Each limb back inside its width (rounded, so limbs may be
    /// negative), the top limb's carry times 19 into the bottom.
    fn carry(mut self) -> Self {
        let h = &mut self.0;
        for _ in 0..2 {
            for i in 0..10 {
                let w = width(i);
                let c = (h[i] + (1 << (w - 1))) >> w;
                h[i] -= c << w;
                if i == 9 {
                    h[0] += c * 19;
                } else {
                    h[i + 1] += c;
                }
            }
        }
        self
    }

    fn add(self, g: Self) -> Self {
        let mut h = self;
        for (a, b) in h.0.iter_mut().zip(g.0) {
            *a += b;
        }
        h.carry()
    }

    fn sub(self, g: Self) -> Self {
        let mut h = self;
        for (a, b) in h.0.iter_mut().zip(g.0) {
            *a -= b;
        }
        h.carry()
    }

    fn mul(self, g: Self) -> Self {
        let (f, g) = (self.0, g.0);
        let mut h = [0i64; 10];
        for i in 0..10 {
            for j in 0..10 {
                // two 25-bit limbs meet half a bit low: twice; past bit
                // 255, 2^255 = 19
                let mut p = f[i] * g[j];
                if i % 2 == 1 && j % 2 == 1 {
                    p *= 2;
                }
                if i + j >= 10 {
                    h[i + j - 10] += p * 19;
                } else {
                    h[i + j] += p;
                }
            }
        }
        Self(h).carry()
    }

    fn square(self) -> Self {
        self.mul(self)
    }

    fn mul_small(self, k: i64) -> Self {
        let mut h = self;
        for a in &mut h.0 {
            *a *= k;
        }
        h.carry()
    }

    /// `self` squared `n` times.
    fn squares(mut self, n: u32) -> Self {
        for _ in 0..n {
            self = self.square();
        }
        self
    }

    /// `self^(p - 2)`, the inverse (0 for 0), by the fixed chain.
    fn invert(self) -> Self {
        let z = self;
        let z2 = z.square();
        let z9 = z2.squares(2).mul(z);
        let z11 = z9.mul(z2);
        let z5_0 = z11.square().mul(z9);
        let z10_0 = z5_0.squares(5).mul(z5_0);
        let z20_0 = z10_0.squares(10).mul(z10_0);
        let z40_0 = z20_0.squares(20).mul(z20_0);
        let z50_0 = z40_0.squares(10).mul(z10_0);
        let z100_0 = z50_0.squares(50).mul(z50_0);
        let z200_0 = z100_0.squares(100).mul(z100_0);
        let z250_0 = z200_0.squares(50).mul(z50_0);
        z250_0.squares(5).mul(z11)
    }

    /// Swaps `a` and `b` when `swap` is 1, by mask.
    fn cswap(a: &mut Self, b: &mut Self, swap: i64) {
        let mask = -swap;
        for (x, y) in a.0.iter_mut().zip(b.0.iter_mut()) {
            let t = mask & (*x ^ *y);
            *x ^= t;
            *y ^= t;
        }
    }

    /// The canonical 32 bytes (fully reduced mod p).
    fn to_bytes(self) -> [u8; 32] {
        let mut h = self.carry().0;
        // q: whether h >= p, carried from the top (ref10's fe_tobytes)
        let mut q = (19 * h[9] + (1 << 24)) >> 25;
        for (i, l) in h.iter().enumerate() {
            q = (l + q) >> width(i);
        }
        h[0] += 19 * q;
        for i in 0..9 {
            let w = width(i);
            let c = h[i] >> w;
            h[i + 1] += c;
            h[i] -= c << w;
        }
        h[9] &= (1 << 25) - 1;
        let mut out = [0u8; 32];
        let (mut acc, mut bits, mut n) = (0u64, 0u32, 0usize);
        for (i, l) in h.iter().enumerate() {
            acc |= (*l as u64) << bits;
            bits += width(i);
            while bits >= 8 && n < 32 {
                out[n] = acc as u8;
                acc >>= 8;
                bits -= 8;
                n += 1;
            }
        }
        if n < 32 {
            out[n] = acc as u8;
        }
        out
    }
}

/// The base point's u (9).
pub const BASE: [u8; 32] = {
    let mut b = [0u8; 32];
    b[0] = 9;
    b
};

/// `X25519(k, u)` (RFC 7748 §5): the scalar clamped, the ladder run.
#[must_use]
pub fn x25519(k: &[u8; 32], u: &[u8; 32]) -> [u8; 32] {
    let mut k = *k;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    let x1 = Fe::from_bytes(u);
    let (mut x2, mut z2, mut x3, mut z3) = (Fe::ONE, Fe::ZERO, x1, Fe::ONE);
    let mut swap = 0i64;
    for t in (0..255).rev() {
        let bit = i64::from((k[t / 8] >> (t % 8)) & 1);
        swap ^= bit;
        Fe::cswap(&mut x2, &mut x3, swap);
        Fe::cswap(&mut z2, &mut z3, swap);
        swap = bit;
        let a = x2.add(z2);
        let aa = a.square();
        let b = x2.sub(z2);
        let bb = b.square();
        let e = aa.sub(bb);
        let c = x3.add(z3);
        let d = x3.sub(z3);
        let da = d.mul(a);
        let cb = c.mul(b);
        x3 = da.add(cb).square();
        z3 = x1.mul(da.sub(cb).square());
        x2 = aa.mul(bb);
        z2 = e.mul(aa.add(e.mul_small(121_665)));
    }
    Fe::cswap(&mut x2, &mut x3, swap);
    Fe::cswap(&mut z2, &mut z3, swap);
    k.fill(0);
    x2.mul(z2.invert()).to_bytes()
}

/// The public key for the private `k`.
#[must_use]
pub fn public(k: &[u8; 32]) -> [u8; 32] {
    x25519(k, &BASE)
}

/// The shared secret with the peer's public `u`, or `None` when it is all
/// zeros (a peer's point of small order: RFC 7748 §6.1 and RFC 8446
/// §7.4.2 require the check); the test reads every byte either way.
#[must_use]
pub fn shared(k: &[u8; 32], u: &[u8; 32]) -> Option<[u8; 32]> {
    let s = x25519(k, u);
    let any = s.iter().fold(0u8, |a, &b| a | b);
    (any != 0).then_some(s)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{BASE, public, shared, x25519};
    use std::vec::Vec;

    fn hex32(s: &str) -> [u8; 32] {
        let v: Vec<u8> = (0..64)
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect();
        v.try_into().unwrap()
    }

    #[test]
    fn it_matches_rfc_7748_5_2() {
        assert_eq!(
            x25519(
                &hex32("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"),
                &hex32("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c")
            ),
            hex32("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552")
        );
        assert_eq!(
            x25519(
                &hex32("4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d"),
                &hex32("e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493")
            ),
            hex32("95cbde9476e8907d7aade45cb4b873f88b595a68799fa152e6f8f7647aac7957")
        );
    }

    #[test]
    fn it_matches_rfc_7748_5_2_iterated_1000_times() {
        let (mut k, mut u) = (BASE, BASE);
        for i in 1..=1000 {
            let r = x25519(&k, &u);
            u = k;
            k = r;
            if i == 1 {
                assert_eq!(
                    k,
                    hex32("422c8e7a6227d7bca1350b3e2bb7279f7897b87bb6854b783c60e80311ae3079")
                );
            }
        }
        assert_eq!(
            k,
            hex32("684cf59ba83309552800ef566f2f4d3c1c3887c49360e3875f2eb94d99532c51")
        );
    }

    #[test]
    fn alice_and_bob_agree_as_rfc_7748_6_1_shows() {
        let a = hex32("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let b = hex32("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
        let (pa, pb) = (public(&a), public(&b));
        assert_eq!(
            pa,
            hex32("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
        );
        assert_eq!(
            pb,
            hex32("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f")
        );
        let k = hex32("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
        assert_eq!(shared(&a, &pb), Some(k));
        assert_eq!(shared(&b, &pa), Some(k));
    }

    #[test]
    fn a_small_order_point_gives_no_secret() {
        // u = 0 and u = 1: points of small order, the result all zeros
        let a = hex32("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        assert_eq!(shared(&a, &[0; 32]), None);
        let mut one = [0u8; 32];
        one[0] = 1;
        assert_eq!(shared(&a, &one), None);
    }

    #[test]
    fn a_non_canonical_u_is_taken_mod_p_and_its_top_bit_ignored() {
        // p + 9 and 9 with the top bit set: both the base point's u
        let mut p9 = [0xFFu8; 32];
        p9[0] = 0xED + 9;
        p9[31] = 0x7F;
        let mut top = BASE;
        top[31] |= 0x80;
        let k = hex32("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4");
        assert_eq!(x25519(&k, &p9), x25519(&k, &BASE));
        assert_eq!(x25519(&k, &top), x25519(&k, &BASE));
    }
}
