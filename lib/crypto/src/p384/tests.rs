extern crate std;

use super::{B, P, Point, ecdh, public, scalar_ok, to_mont};
use std::vec::Vec;

mod vectors;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn k48(s: &str) -> [u8; 48] {
    unhex(s).try_into().unwrap()
}

#[test]
fn keys_and_secrets_agree_with_openssl() {
    for (a, pa, b, pb, shared) in vectors::ALL {
        let (a, b) = (k48(a), k48(b));
        assert_eq!(public(&a).unwrap().to_vec(), unhex(pa));
        assert_eq!(public(&b).unwrap().to_vec(), unhex(pb));
        assert_eq!(ecdh(&a, &unhex(pb)).unwrap().to_vec(), unhex(shared));
        assert_eq!(ecdh(&b, &unhex(pa)).unwrap().to_vec(), unhex(shared));
    }
}

#[test]
fn b_is_the_curves_in_montgomery_form() {
    let raw = super::hex(concat!(
        "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875a",
        "c656398d8a2ed19d2a85c8edd3ec2aef"
    ));
    assert_eq!(to_mont(&raw), B);
    assert_eq!(P[0], u32::MAX, "the quotient is the low word only so");
}

#[test]
fn bad_keys_and_points_are_refused() {
    assert!(!scalar_ok(&[0; 48]));
    assert!(!scalar_ok(&[0xff; 48]));
    let pa = unhex(vectors::ALL[0].1);
    let mut off = pa.clone();
    off[60] ^= 1;
    assert!(
        ecdh(&k48(vectors::ALL[0].2), &off).is_none(),
        "off the curve"
    );
    assert!(ecdh(&k48(vectors::ALL[0].2), &pa[..96]).is_none());
    let mut compressed = pa.clone();
    compressed[0] = 2;
    assert!(ecdh(&k48(vectors::ALL[0].2), &compressed).is_none());
    let g = Point::generator();
    assert_eq!(g.add(&Point::identity()).to_affine(), g.to_affine());
    assert_eq!(g.add(&g).to_affine(), g.double().to_affine());
}
