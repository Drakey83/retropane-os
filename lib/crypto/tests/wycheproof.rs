//! Every cipher, key exchange and signature TLS and LegacySync's link use,
//! against Google's Wycheproof sets (C2SP): the known ways to get each one
//! wrong (points of small order, not on the curve or written another way,
//! signatures of odd DER, r or s out of range, padding a lax reader takes,
//! tags with one bit changed). A line marked `acceptable` may go either way,
//! but what we give for it must be what it says.

use rp_crypto::{
    Sha256, aead, aes::Aes128, ecdsa, gcm, hkdf, p256, p384, rsa, sha512::Sha384, x25519,
};

fn hex(s: &str) -> Vec<u8> {
    if s == "-" {
        return Vec::new();
    }
    assert!(s.len().is_multiple_of(2), "{s}");
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// Each case of `set`: its key line's fields, its result, its own fields.
fn each(set: &str, least: usize, mut f: impl FnMut(&[Vec<u8>], &str, &[Vec<u8>])) {
    let (mut key, mut n) = (Vec::new(), 0);
    for l in set.lines().filter(|l| !l.starts_with('#')) {
        let mut w = l.split(' ');
        let what = w.next().unwrap();
        let v: Vec<_> = w.map(hex).collect();
        if what == "K" {
            key = v;
        } else {
            f(&key, what, &v);
            n += 1;
        }
    }
    assert!(n >= least, "only {n} cases read");
}

/// Whether taking (`took`) a case marked `result` is right.
fn right(result: &str, took: bool) -> bool {
    match result {
        "valid" => took,
        "invalid" => !took,
        "acceptable" => true,
        r => panic!("{r}"),
    }
}

/// `b` without the zeros a DER integer may lead with.
fn bare(b: &[u8]) -> &[u8] {
    &b[b.iter().take_while(|b| **b == 0).count()..]
}

/// A private key as wide as the curve's (the sets write DER integers).
fn wide<const N: usize>(b: &[u8]) -> [u8; N] {
    let b = bare(b);
    let mut k = [0; N];
    k[N - b.len()..].copy_from_slice(b);
    k
}

#[test]
fn x25519() {
    each(include_str!("wycheproof/x25519.txt"), 500, |_, r, v| {
        let (u, k) = (v[0][..].try_into().unwrap(), v[1][..].try_into().unwrap());
        let s = x25519::shared(&k, &u);
        let zero = v[2].iter().all(|b| *b == 0);
        // (an all-zero secret is refused: RFC 8446 7.4.2)
        assert_eq!(s.map(|s| s.to_vec()), (!zero).then(|| v[2].clone()), "{r}");
        assert!(right(r, s.is_some()));
    });
}

fn sealed(
    set: &str,
    least: usize,
    seal: impl Fn(&[u8], &[u8; 12], &[u8], &mut [u8]) -> [u8; 16],
    open: impl Fn(&[u8], &[u8; 12], &[u8], &mut [u8], &[u8; 16]) -> bool,
) {
    each(set, least, |_, r, v| {
        let [key, iv, aad, msg, ct, tag] = v else {
            panic!("{v:?}")
        };
        let (iv, tag) = (iv[..].try_into().unwrap(), tag[..].try_into().unwrap());
        let mut b = ct.clone();
        let ok = open(key, &iv, aad, &mut b, &tag);
        assert!(right(r, ok), "{r} {key:x?}");
        assert_eq!(&b, if ok { msg } else { ct }, "a refused one stays sealed");
        if ok {
            assert_eq!(seal(key, &iv, aad, &mut b), tag);
            assert_eq!(&b, ct);
        }
    });
}

#[test]
fn chacha20_poly1305() {
    let k = |k: &[u8]| -> [u8; 32] { k.try_into().unwrap() };
    sealed(
        include_str!("wycheproof/chacha20_poly1305.txt"),
        250,
        |key, n, a, d| aead::seal(&k(key), n, a, d),
        |key, n, a, d, t| aead::open(&k(key), n, a, d, t),
    );
}

#[test]
fn aes_128_gcm() {
    let k = |k: &[u8]| Aes128::new(k.try_into().unwrap());
    sealed(
        include_str!("wycheproof/aes_gcm.txt"),
        60,
        |key, n, a, d| gcm::seal(&k(key), n, a, d),
        |key, n, a, d, t| gcm::open(&k(key), n, a, d, t),
    );
}

#[test]
fn hkdf_sha256() {
    each(include_str!("wycheproof/hkdf_sha256.txt"), 80, |_, r, v| {
        // (an invalid one asks for more than HKDF can give, and names none)
        let mut out = vec![
            0;
            if r == "invalid" {
                255 * 32 + 1
            } else {
                v[3].len()
            }
        ];
        let ok = hkdf::expand(&hkdf::extract(&v[1], &v[0]), &[&v[2]], &mut out);
        assert!(right(r, ok));
        assert!(!ok || out == v[3]);
    });
}

#[test]
fn ecdsa_p256_sha256() {
    let set = include_str!("wycheproof/ecdsa_secp256r1_sha256.txt");
    each(set, 450, |k, r, v| {
        let ok = ecdsa::P256.verify_der(&k[0], &Sha256::digest(&v[0]), &v[1]);
        assert!(right(r, ok), "{r} {:x?}", v[1]);
    });
}

#[test]
fn ecdsa_p384_sha384() {
    let set = include_str!("wycheproof/ecdsa_secp384r1_sha384.txt");
    each(set, 450, |k, r, v| {
        let ok = ecdsa::P384.verify_der(&k[0], &Sha384::digest(&v[0]), &v[1]);
        assert!(right(r, ok), "{r} {:x?}", v[1]);
    });
}

#[test]
fn rsa_pkcs1() {
    let set = include_str!("wycheproof/rsa_signature_2048_sha256.txt");
    each(set, 250, |k, r, v| {
        let d = Sha256::digest(&v[0]);
        let ok = rsa::verify_pkcs1(bare(&k[0]), bare(&k[1]), rsa::Hash::Sha256, &d, &v[1]);
        assert!(right(r, ok), "{r} {:x?}", v[1]);
    });
}

#[test]
fn rsa_pss() {
    let set = include_str!("wycheproof/rsa_pss_2048_sha256_mgf1_32.txt");
    each(set, 100, |k, r, v| {
        let d = Sha256::digest(&v[0]);
        let ok = rsa::verify_pss(bare(&k[0]), bare(&k[1]), rsa::Hash::Sha256, &d, &v[1]);
        assert!(right(r, ok), "{r} {:x?}", v[1]);
    });
}

#[test]
fn ecdh_p256() {
    let set = include_str!("wycheproof/ecdh_secp256r1_ecpoint.txt");
    each(set, 350, |_, r, v| {
        let s = p256::ecdh(&wide(&v[1]), &v[0]);
        // (acceptable: a compressed point, which TLS 1.3 forbids)
        assert!(right(r, s.is_some()), "{r} {:x?}", v[0]);
        assert!(s.is_none_or(|s| s[..] == v[2]));
    });
}

#[test]
fn ecdh_p384() {
    let set = include_str!("wycheproof/ecdh_secp384r1_ecpoint.txt");
    each(set, 750, |_, r, v| {
        let s = p384::ecdh(&wide(&v[1]), &v[0]);
        assert!(right(r, s.is_some()), "{r} {:x?}", v[0]);
        assert!(s.is_none_or(|s| s[..] == v[2]));
    });
}
