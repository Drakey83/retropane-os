extern crate std;

use super::{Point, ecdh, public, scalar_add, scalar_from_hash, scalar_mul, scalar_ok};
use std::vec::Vec;

mod sswu;
mod vectors;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn k32(s: &str) -> [u8; 32] {
    unhex(s).try_into().unwrap()
}

#[test]
fn keys_secrets_and_scalars_agree_with_openssl() {
    for (a, pa, b, pb, shared, sum, prod) in vectors::ALL {
        let (a, b) = (k32(a), k32(b));
        assert_eq!(public(&a).unwrap().to_vec(), unhex(pa), "public({a:02x?})");
        assert_eq!(public(&b).unwrap().to_vec(), unhex(pb));
        assert_eq!(ecdh(&a, &unhex(pb)).unwrap().to_vec(), unhex(shared));
        assert_eq!(ecdh(&b, &unhex(pa)).unwrap().to_vec(), unhex(shared));
        assert_eq!(scalar_add(&a, &b).to_vec(), unhex(sum));
        assert_eq!(scalar_mul(&a, &b).to_vec(), unhex(prod));
    }
}

#[test]
fn the_complete_formulas_need_no_special_case() {
    let g = Point::generator();
    let o = Point::identity();
    assert!(o.to_affine().is_none());
    assert_eq!(o.add(&g).to_sec1(), g.to_sec1());
    assert_eq!(g.add(&o).to_sec1(), g.to_sec1());
    assert_eq!(g.add(&g).to_sec1(), g.double().to_sec1());
    assert!(g.add(&g.neg()).to_affine().is_none());
    assert!(o.double().to_affine().is_none());
    // n G is the identity; (n - 1) G is -G
    let n = k32("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551");
    assert!(g.mul(&n).to_affine().is_none());
    let mut n1 = n;
    n1[31] -= 1;
    assert_eq!(g.mul(&n1).to_sec1(), g.neg().to_sec1());
    // 0 G
    assert!(g.mul(&[0; 32]).to_affine().is_none());
}

#[test]
fn bad_keys_and_points_are_refused() {
    let (a, pa, _, pb, ..) = vectors::ALL[0];
    let (a, pa, pb) = (k32(a), unhex(pa), unhex(pb));
    let n = k32("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551");
    assert!(!scalar_ok(&[0; 32]) && !scalar_ok(&n) && !scalar_ok(&[0xFF; 32]));
    assert!(public(&[0; 32]).is_none() && public(&n).is_none());
    assert!(scalar_ok(&a));
    // off the curve, compressed form, short, coordinates at p
    let mut off = pb.clone();
    off[64] ^= 1;
    assert!(ecdh(&a, &off).is_none());
    let mut c = pb.clone();
    c[0] = 2;
    assert!(ecdh(&a, &c).is_none());
    assert!(ecdh(&a, &pb[..64]).is_none());
    let p = unhex("ffffffff00000001000000000000000000000000ffffffffffffffffffffffff");
    let mut atp = std::vec![4u8];
    atp.extend_from_slice(&p);
    atp.extend_from_slice(&pa[33..]);
    assert!(ecdh(&a, &atp).is_none());
    assert!(Point::from_sec1(&pa).is_some());
}

#[test]
fn the_swu_map_matches_rfc_9380_step_by_step() {
    for (w, x, y) in sswu::MAP {
        let w: [u8; 48] = unhex(w).try_into().unwrap();
        let (gx, gy) = Point::map_to_curve(&w).to_affine().unwrap();
        assert_eq!((gx.to_vec(), gy.to_vec()), (unhex(x), unhex(y)), "{w:02x?}");
    }
}

#[test]
fn a_hash_becomes_a_scalar_in_range() {
    for (v, want) in sswu::VAL {
        assert_eq!(scalar_from_hash(&k32(v)).to_vec(), unhex(want));
        assert!(scalar_ok(&scalar_from_hash(&k32(v))));
    }
}
