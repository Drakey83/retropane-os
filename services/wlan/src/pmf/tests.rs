extern crate std;

use super::{Bip, Refused, Verdict, judge, sa_query, sa_query_of};
use crate::{Igtk, ccmp};
use std::vec::Vec;

mod vectors;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn pairwise() -> ccmp::Key {
    ccmp::Key::new(&unhex(vectors::TK).try_into().unwrap(), 0)
}

fn bip() -> Bip {
    Bip::new(&Igtk {
        id: 4,
        ipn: 0x01_0203_0406,
        key: unhex(vectors::IGTK).try_into().unwrap(),
    })
}

#[test]
fn a_sealed_deauthentication_opens_and_is_obeyed() {
    let mut f = unhex(vectors::DEAUTH_SEALED);
    assert_eq!(
        judge(&mut f, &mut pairwise(), &mut bip()),
        Verdict::Leave(7)
    );
    // one bit changed anywhere: forged, ignored
    for at in [0usize, 4, 20, 25, 33, 34] {
        let mut g = unhex(vectors::DEAUTH_SEALED);
        g[at] ^= 0x04;
        assert_eq!(
            judge(&mut g, &mut pairwise(), &mut bip()),
            Verdict::Ignore,
            "byte {at}"
        );
    }
    // replayed: the same key sees it once
    let mut k = pairwise();
    let mut a = unhex(vectors::DEAUTH_SEALED);
    let mut b = a.clone();
    assert_eq!(judge(&mut a, &mut k, &mut bip()), Verdict::Leave(7));
    assert_eq!(judge(&mut b, &mut k, &mut bip()), Verdict::Ignore);
}

#[test]
fn a_sealed_sa_query_response_opens_with_its_transaction() {
    let mut f = unhex(vectors::SA_RESPONSE_SEALED);
    let body = pairwise().open(&mut f).unwrap();
    assert_eq!(sa_query_of(&f[body]), Some((true, 0xBEEF)));
    assert_eq!(sa_query_of(&[8, 2, 0, 0]), None);
    assert_eq!(sa_query_of(&[7, 1, 0, 0]), None);
}

#[test]
fn an_unprotected_deauthentication_to_us_asks_the_network_first() {
    let mut f = unhex(vectors::DEAUTH_SEALED)[..24].to_vec();
    f[1] &= !0x40;
    f.extend_from_slice(&[7, 0]);
    assert_eq!(judge(&mut f, &mut pairwise(), &mut bip()), Verdict::Query);
    // a probe response or data frame: not judged here
    f[0] = 0x50;
    assert_eq!(judge(&mut f, &mut pairwise(), &mut bip()), Verdict::Ignore);
}

#[test]
fn bip_checks_broadcast_deauthentications_and_their_ipn_only_rises() {
    let mut b = bip();
    let d = unhex(vectors::DEAUTH_BIP);
    let s = unhex(vectors::DISASSOC_BIP);
    assert_eq!(b.check(&d), Ok(d.len() - 18));
    // the same again, or an older one after a newer: replayed
    assert_eq!(b.check(&d), Err(Refused::Replayed));
    assert_eq!(b.check(&s), Ok(s.len() - 18));
    let mut b = bip();
    assert_eq!(
        judge(&mut s.clone(), &mut pairwise(), &mut b),
        Verdict::Leave(8)
    );
    assert_eq!(
        judge(&mut d.clone(), &mut pairwise(), &mut b),
        Verdict::Ignore,
        "older IPN"
    );
    // retry, power management and more data don't count; anything else does
    let mut retried = d.clone();
    retried[1] |= 0x38;
    assert_eq!(bip().check(&retried), Ok(d.len() - 18));
    for at in [0usize, 4, 10, 16, 24, 30, d.len() - 1] {
        let mut g = d.clone();
        g[at] ^= 0x01;
        // byte 4's low bit is the group bit itself: no longer broadcast
        assert!(bip().check(&g).is_err(), "byte {at}");
    }
    // another key ID, no MMIE, the IGTK's own starting IPN
    let mut k = d.clone();
    k[d.len() - 16] = 5;
    assert_eq!(bip().check(&k), Err(Refused::OtherKey));
    assert_eq!(bip().check(&d[..d.len() - 18]), Err(Refused::Malformed));
    let mut start = Bip::new(&Igtk {
        id: 4,
        ipn: 0x01_0203_0407,
        key: unhex(vectors::IGTK).try_into().unwrap(),
    });
    assert_eq!(start.check(&d), Err(Refused::Replayed));
}

#[test]
fn an_sa_query_is_an_action_frame_the_pairwise_key_seals() {
    let (sta, ap) = ([2, 0x52, 0, 0, 0, 9], [2, 0x52, 0x50, 0, 0, 1]);
    let mut f = [0u8; 64];
    let n = sa_query(&sta, &ap, 9, false, 0x1234, &mut f).unwrap();
    assert_eq!(n, 28);
    assert_eq!((f[0], &f[4..10], &f[10..16]), (0xD0, &ap[..], &sta[..]));
    assert_eq!(&f[24..28], &[8, 0, 0x34, 0x12]);
    // sealed by the pairwise key and opened by the other side's
    let tk = unhex(vectors::TK).try_into().unwrap();
    let m = ccmp::Key::new(&tk, 0).seal(&mut f, n).unwrap();
    assert_eq!(f[1] & 0x40, 0x40);
    let body = ccmp::Key::new(&tk, 0).open(&mut f[..m]).unwrap();
    assert_eq!(sa_query_of(&f[body]), Some((false, 0x1234)));
    assert_eq!(sa_query(&sta, &ap, 9, false, 1, &mut [0u8; 27]), None);
}
