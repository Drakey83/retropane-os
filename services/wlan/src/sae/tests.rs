use super::{COMMIT_LEN, Commit, Refused, pt, pwe};

const STA: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];
const AP: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x02];

/// A scalar in [1, r - 1] from a seed byte (tests only).
fn scalar(seed: u8) -> [u8; 32] {
    let mut k = [seed; 32];
    k[0] = 0x3F;
    k
}

fn both(sta_pw: &[u8], ap_pw: &[u8]) -> (Commit, Commit) {
    let s = pwe(&pt(b"RetroPane-WPA3", sta_pw, None), &STA, &AP);
    let a = pwe(&pt(b"RetroPane-WPA3", ap_pw, None), &AP, &STA);
    (
        Commit::new(&s, &scalar(1), &scalar(2)).unwrap(),
        Commit::new(&a, &scalar(3), &scalar(4)).unwrap(),
    )
}

#[test]
fn both_sides_agree_and_confirm_with_the_same_password() {
    let (sta, ap) = both(b"correct horse", b"correct horse");
    let xs = sta.process(&ap.body()).unwrap();
    let xa = ap.process(&sta.body()).unwrap();
    let ks = xa.accept(&xs.confirm(1)).unwrap();
    let ka = xs.accept(&xa.confirm(1)).unwrap();
    assert_eq!(ks, ka);
    assert_ne!(ks.pmk, [0; 32]);
    assert_ne!(ks.kck, ks.pmk);
    // the order of the addresses doesn't matter: both made the same PWE
    assert_eq!(
        pwe(&pt(b"n", b"p", None), &STA, &AP).to_sec1(),
        pwe(&pt(b"n", b"p", None), &AP, &STA).to_sec1()
    );
}

#[test]
fn a_wrong_password_fails_at_the_confirm() {
    let (sta, ap) = both(b"correct horse", b"correct horsf");
    let xs = sta.process(&ap.body()).unwrap();
    let xa = ap.process(&sta.body()).unwrap();
    assert_eq!(xa.accept(&xs.confirm(1)), Err(Refused::Confirm));
    assert_eq!(xs.accept(&xa.confirm(1)), Err(Refused::Confirm));
}

#[test]
fn the_identifier_the_ssid_and_the_password_each_change_pt() {
    let base = pt(b"net", b"pw", None).to_sec1();
    assert_ne!(base, pt(b"net", b"pw", Some(b"id")).to_sec1());
    assert_ne!(base, pt(b"neu", b"pw", None).to_sec1());
    assert_ne!(base, pt(b"net", b"px", None).to_sec1());
    assert_eq!(base, pt(b"net", b"pw", None).to_sec1());
}

#[test]
fn a_bad_peer_commit_is_refused_before_any_secret_is_used() {
    let (sta, ap) = both(b"pw", b"pw");
    let good = ap.body();
    // reflection: our own commit sent back
    assert!(matches!(sta.process(&sta.body()), Err(Refused::Reflected)));
    // the wrong group, the wrong length
    let mut g = good;
    g[0] = 20;
    assert!(matches!(sta.process(&g), Err(Refused::Malformed)));
    assert!(matches!(
        sta.process(&good[..COMMIT_LEN - 1]),
        Err(Refused::Malformed)
    ));
    // scalars 0, 1 and r
    for s in [[0u8; 32], {
        let mut one = [0u8; 32];
        one[31] = 1;
        one
    }] {
        let mut b = good;
        b[2..34].copy_from_slice(&s);
        assert!(matches!(sta.process(&b), Err(Refused::Scalar)));
    }
    let r = [
        0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xbc,
        0xe6, 0xfa, 0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51,
    ];
    let mut b = good;
    b[2..34].copy_from_slice(&r);
    assert!(matches!(sta.process(&b), Err(Refused::Scalar)));
    // an element off the curve, and all zeros (not a point)
    let mut b = good;
    b[COMMIT_LEN - 1] ^= 1;
    assert!(matches!(sta.process(&b), Err(Refused::Element)));
    let mut b = good;
    b[34..].fill(0);
    assert!(matches!(sta.process(&b), Err(Refused::Element)));
}

#[test]
fn commits_out_of_range_are_not_made() {
    let p = pwe(&pt(b"n", b"p", None), &STA, &AP);
    assert!(Commit::new(&p, &[0; 32], &scalar(2)).is_none());
    assert!(Commit::new(&p, &scalar(2), &[0xFF; 32]).is_none());
}

mod hnp;

fn unhex(s: &str) -> std::vec::Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn hunting_and_pecking_finds_the_element_the_standard_describes() {
    for (pw, id, a, b, x, y, _) in hnp::HNP {
        let id = unhex(id);
        let a: [u8; 6] = unhex(a).try_into().unwrap();
        let b: [u8; 6] = unhex(b).try_into().unwrap();
        let p =
            super::pwe_hunting(&unhex(pw), (!id.is_empty()).then_some(&id[..]), &a, &b).unwrap();
        let (gx, gy) = p.to_affine().unwrap();
        assert_eq!((gx.to_vec(), gy.to_vec()), (unhex(x), unhex(y)));
    }
}

#[test]
fn both_sides_agree_by_hunting_and_pecking_too() {
    let s = super::pwe_hunting(b"correct horse", None, &STA, &AP).unwrap();
    let a = super::pwe_hunting(b"correct horse", None, &AP, &STA).unwrap();
    let cs = Commit::new(&s, &scalar(5), &scalar(6)).unwrap();
    let ca = Commit::new(&a, &scalar(7), &scalar(8)).unwrap();
    let xs = cs.process(&ca.body()).unwrap();
    let xa = ca.process(&cs.body()).unwrap();
    assert_eq!(
        xa.accept(&xs.confirm(1)).unwrap(),
        xs.accept(&xa.confirm(1)).unwrap()
    );
}
