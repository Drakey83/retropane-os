extern crate std;

use super::{P256, P384, der_pair};
use std::vec::Vec;

mod vectors;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn check(bits: u16, key: &[u8], hash: &[u8], sig: &[u8]) -> bool {
    if bits == 256 {
        P256.verify_der(key, hash, sig)
    } else {
        P384.verify_der(key, hash, sig)
    }
}

#[test]
fn openssl_signatures_pass_on_both_curves() {
    for (bits, key, hash, sig) in vectors::ALL {
        assert!(
            check(*bits, &unhex(key), &unhex(hash), &unhex(sig)),
            "P-{bits} {sig}"
        );
    }
}

#[test]
fn any_change_fails() {
    for (bits, key, hash, sig) in vectors::ALL {
        let (key, hash, sig) = (unhex(key), unhex(hash), unhex(sig));
        // a hash bit
        let mut h = hash.clone();
        *h.last_mut().unwrap() ^= 1;
        assert!(!check(*bits, &key, &h, &sig));
        // the key off the curve
        let mut k = key.clone();
        *k.last_mut().unwrap() ^= 1;
        assert!(!check(*bits, &k, &hash, &sig));
        // the other curve's key
        let other = vectors::ALL.iter().find(|v| v.0 != *bits).unwrap();
        assert!(!check(*bits, &unhex(other.1), &hash, &sig));
        // r's last byte (r ends just before s's INTEGER header)
        let (r, _) = der_pair(&sig).unwrap();
        let at = 4 + usize::from(sig[1] > 0x7F) + r.len() - 1;
        let mut s = sig.clone();
        s[at] ^= 1;
        assert!(!check(*bits, &key, &hash, &s));
        // a byte after the SEQUENCE, a shortened one
        let mut longer = sig.clone();
        longer.push(0);
        assert!(!check(*bits, &key, &hash, &longer));
        assert!(!check(*bits, &key, &hash, &sig[..sig.len() - 1]));
    }
}

#[test]
fn r_or_s_out_of_range_is_refused_before_any_point_math() {
    let (_, key, hash, _) = vectors::ALL[0];
    let (key, hash) = (unhex(key), unhex(hash));
    let n = unhex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551");
    assert!(!P256.verify(&key, &hash, &[0], &[1]));
    assert!(!P256.verify(&key, &hash, &[1], &[0]));
    assert!(!P256.verify(&key, &hash, &n, &[1]));
    assert!(!P256.verify(&key, &hash, &[1], &n));
    // too long for the curve
    assert!(!P256.verify(&key, &hash, &[1; 33], &[1]));
}

#[test]
fn der_is_read_strictly() {
    // SEQUENCE { INTEGER 1, INTEGER 2 }
    assert!(der_pair(&[0x30, 6, 2, 1, 1, 2, 1, 2]).is_some());
    // negative
    assert!(der_pair(&[0x30, 6, 2, 1, 0x81, 2, 1, 2]).is_none());
    // needless leading zero
    assert!(der_pair(&[0x30, 7, 2, 2, 0, 1, 2, 1, 2]).is_none());
    // the zero a high bit needs is fine
    assert!(der_pair(&[0x30, 7, 2, 2, 0, 0x81, 2, 1, 2]).is_some());
    // long-form length under 128
    assert!(der_pair(&[0x30, 0x81, 6, 2, 1, 1, 2, 1, 2]).is_none());
    // wrong outer length, empty INTEGER, wrong tag
    assert!(der_pair(&[0x30, 7, 2, 1, 1, 2, 1, 2]).is_none());
    assert!(der_pair(&[0x30, 5, 2, 0, 2, 1, 2]).is_none());
    assert!(der_pair(&[0x31, 6, 2, 1, 1, 2, 1, 2]).is_none());
    assert!(der_pair(&[]).is_none());
}
