//! RSA signature checks (RFC 8017): PKCS #1 v1.5, which certificates are
//! signed with, and PSS, which TLS 1.3's CertificateVerify requires of
//! an RSA server key (RFC 8446 §4.2.3). Verification only, public values
//! only, over [`crate::bignum`] sized to the key: 2048, 3072 and 4096 bits
//! each run at their own size, not padded to the largest.

use crate::bignum::{Limbs, Modulus, from_be, to_be};
use crate::sha512::{Sha384, Sha512};
use crate::{Sha256, ct_eq};

/// The digests RSA signatures here are made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    /// SHA-256.
    Sha256,
    /// SHA-384.
    Sha384,
    /// SHA-512.
    Sha512,
}

impl Hash {
    /// The digest's length.
    #[must_use]
    pub const fn len(self) -> usize {
        match self {
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }

    /// Never empty (clippy's pair to `len`).
    #[must_use]
    pub const fn is_empty(self) -> bool {
        false
    }

    /// The digest of the parts, in the first `len()` bytes of the result.
    fn digest(self, parts: &[&[u8]]) -> [u8; 64] {
        let mut out = [0u8; 64];
        match self {
            Self::Sha256 => {
                let mut h = Sha256::new();
                for p in parts {
                    h.update(p);
                }
                out[..32].copy_from_slice(&h.finish());
            }
            Self::Sha384 => {
                let mut h = Sha384::new();
                for p in parts {
                    h.update(p);
                }
                out[..48].copy_from_slice(&h.finish());
            }
            Self::Sha512 => {
                let mut h = Sha512::new();
                for p in parts {
                    h.update(p);
                }
                out = h.finish();
            }
        }
        out
    }

    /// DigestInfo's DER prefix (RFC 8017 §9.2 note 1).
    const fn prefix(self) -> &'static [u8] {
        match self {
            Self::Sha256 => &[
                0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
                0x01, 0x05, 0x00, 0x04, 0x20,
            ],
            Self::Sha384 => &[
                0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
                0x02, 0x05, 0x00, 0x04, 0x30,
            ],
            Self::Sha512 => &[
                0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
                0x03, 0x05, 0x00, 0x04, 0x40,
            ],
        }
    }
}

/// The largest key: 4096 bits.
pub const MAX_BYTES: usize = 512;

/// `sig^e mod n` into `em` (`n`'s length), at the limb count `N`.
fn public_op<const N: usize>(n: &[u8], e: &[u8], sig: &[u8], em: &mut [u8]) -> bool {
    let (Some(nl), Some(s)) = (from_be::<N>(n), from_be::<N>(sig)) else {
        return false;
    };
    let Some(m) = Modulus::<N>::new(nl) else {
        return false;
    };
    // s < n (RFC 8017 §5.2.2)
    if !below(&s, &nl) {
        return false;
    }
    let r = m.from_mont(&m.pow(&m.to_mont(&s), e));
    to_be(&r, em);
    true
}

fn below<const N: usize>(a: &Limbs<N>, b: &Limbs<N>) -> bool {
    for i in (0..N).rev() {
        if a[i] != b[i] {
            return a[i] < b[i];
        }
    }
    false
}

/// The public operation at the key's own size; `None` for a key outside
/// 2048..=4096 bits, an exponent outside 3..2^32 or even, or a signature
/// not exactly the key's length.
fn open(n: &[u8], e: &[u8], sig: &[u8], em: &mut [u8; MAX_BYTES]) -> Option<usize> {
    let start = n.iter().position(|&x| x != 0)?;
    let n = &n[start..];
    let bits = n.len() * 8 - n[0].leading_zeros() as usize;
    if !(2048..=4096).contains(&bits) || sig.len() != n.len() {
        return None;
    }
    let e_start = e.iter().position(|&x| x != 0)?;
    let e = &e[e_start..];
    if e.len() > 4 || e[e.len() - 1] & 1 == 0 || (e.len() == 1 && e[0] < 3) {
        return None;
    }
    let k = n.len();
    let em = &mut em[..k];
    let ok = match k.div_ceil(4) {
        ..=64 => public_op::<64>(n, e, sig, em),
        65..=96 => public_op::<96>(n, e, sig, em),
        _ => public_op::<128>(n, e, sig, em),
    };
    ok.then_some(k)
}

/// PKCS #1 v1.5 (RFC 8017 §8.2.2): `00 01 FF.. 00 DigestInfo`, compared
/// whole against the one encoding the hash allows (so no parsing of what
/// the signer wrote).
#[must_use]
pub fn verify_pkcs1(n: &[u8], e: &[u8], hash: Hash, digest: &[u8], sig: &[u8]) -> bool {
    let mut em = [0u8; MAX_BYTES];
    let Some(k) = open(n, e, sig, &mut em) else {
        return false;
    };
    let prefix = hash.prefix();
    let t = prefix.len() + hash.len();
    if digest.len() != hash.len() || k < t + 11 {
        return false;
    }
    let mut want = [0xFFu8; MAX_BYTES];
    want[0] = 0;
    want[1] = 1;
    want[k - t - 1] = 0;
    want[k - t..k - hash.len()].copy_from_slice(prefix);
    want[k - hash.len()..k].copy_from_slice(digest);
    ct_eq(&em[..k], &want[..k])
}

/// PSS (RFC 8017 §9.1.2) with MGF1 on the same hash and a salt the
/// hash's length, as TLS 1.3 requires (RFC 8446 §4.2.3).
#[must_use]
pub fn verify_pss(n: &[u8], e: &[u8], hash: Hash, digest: &[u8], sig: &[u8]) -> bool {
    let mut em = [0u8; MAX_BYTES];
    let Some(k) = open(n, e, sig, &mut em) else {
        return false;
    };
    let h_len = hash.len();
    if digest.len() != h_len {
        return false;
    }
    // emBits = modBits - 1: when modBits - 1 is a whole number of bytes the
    // encoding is one byte shorter and the first byte must be zero
    let n0 = n[n.iter().position(|&x| x != 0).unwrap_or(0)];
    let mod_bits = k * 8 - n0.leading_zeros() as usize;
    let em_bits = mod_bits - 1;
    let em_len = em_bits.div_ceil(8);
    let em = if em_len < k {
        if em[0] != 0 {
            return false;
        }
        &mut em[1..k]
    } else {
        &mut em[..k]
    };
    let s_len = h_len;
    if em_len < h_len + s_len + 2 || em[em_len - 1] != 0xBC {
        return false;
    }
    let db_len = em_len - h_len - 1;
    let top_mask = 0xFFu8 >> (8 * em_len - em_bits);
    if em[0] & !top_mask != 0 {
        return false;
    }
    let mut h = [0u8; 64];
    h[..h_len].copy_from_slice(&em[db_len..db_len + h_len]);
    // DB = maskedDB xor MGF1(H)
    let mut counter = 0u32;
    let mut at = 0;
    while at < db_len {
        let block = hash.digest(&[&h[..h_len], &counter.to_be_bytes()]);
        for (d, m) in em[at..db_len].iter_mut().zip(&block[..h_len]) {
            *d ^= m;
        }
        at += h_len;
        counter += 1;
    }
    em[0] &= top_mask;
    // DB = 00.. 01 salt
    let pad = db_len - s_len - 1;
    if em[..pad].iter().any(|&b| b != 0) || em[pad] != 1 {
        return false;
    }
    let salt = &em[pad + 1..db_len];
    let m_hash = hash.digest(&[&[0u8; 8], digest, salt]);
    ct_eq(&m_hash[..h_len], &h[..h_len])
}

#[cfg(test)]
mod tests;
