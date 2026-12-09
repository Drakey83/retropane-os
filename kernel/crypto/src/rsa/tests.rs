extern crate std;

use super::{verify_pkcs1, verify_pss};
use std::vec::Vec;

mod vectors;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn check(pss: bool, h: super::Hash, n: &[u8], e: &[u8], d: &[u8], s: &[u8]) -> bool {
    if pss {
        verify_pss(n, e, h, d, s)
    } else {
        verify_pkcs1(n, e, h, d, s)
    }
}

#[test]
fn openssl_signatures_pass_at_every_size_hash_and_padding() {
    for (pss, h, n, e, d, s) in vectors::ALL {
        let (n, e, d, s) = (unhex(n), unhex(e), unhex(d), unhex(s));
        assert!(
            check(*pss, *h, &n, &e, &d, &s),
            "{} bits {h:?} pss {pss}",
            n.len() * 8
        );
        // the other padding never passes for it
        assert!(!check(!*pss, *h, &n, &e, &d, &s));
    }
}

#[test]
fn any_change_fails() {
    for (pss, h, n, e, d, s) in vectors::ALL {
        let (n, e, d, s) = (unhex(n), unhex(e), unhex(d), unhex(s));
        let mut d2 = d.clone();
        d2[0] ^= 0x80;
        assert!(!check(*pss, *h, &n, &e, &d2, &s));
        let mut s2 = s.clone();
        *s2.last_mut().unwrap() ^= 1;
        assert!(!check(*pss, *h, &n, &e, &d, &s2));
        // a different exponent, a short signature, the wrong hash's length
        assert!(!check(*pss, *h, &n, &[3], &d, &s));
        assert!(!check(*pss, *h, &n, &e, &d, &s[1..]));
        assert!(!check(*pss, *h, &n, &e, &d[1..], &s));
        // s = n and s above it
        assert!(!check(*pss, *h, &n, &e, &d, &n));
        assert!(!check(*pss, *h, &n, &e, &d, &std::vec![0xFF; n.len()]));
    }
}

#[test]
fn keys_and_exponents_outside_the_limits_are_refused() {
    let (pss, h, n, e, d, s) = vectors::ALL[0];
    let (n, e, d, s) = (unhex(n), unhex(e), unhex(d), unhex(s));
    assert!(check(pss, h, &n, &e, &d, &s));
    // an even or tiny exponent
    assert!(!check(pss, h, &n, &[0x01, 0x00, 0x00], &d, &s));
    assert!(!check(pss, h, &n, &[1], &d, &s));
    assert!(!check(pss, h, &n, &[0, 0, 0, 0, 0, 1], &d, &s));
    // a 1024-bit key
    assert!(!check(pss, h, &n[..128], &e, &d, &s[..128]));
    // an even modulus
    let mut even = n.clone();
    *even.last_mut().unwrap() &= 0xFE;
    assert!(!check(pss, h, &even, &e, &d, &s));
}
