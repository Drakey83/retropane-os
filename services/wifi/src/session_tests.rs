//! The session end to end (ADR-0041 S3): an open network and a WPA2
//! network joined, keyed, addressed and answering ARP; the wrong password
//! ends in `Down::Keys`; a lost message 4 is answered when message 3
//! comes again; a refused join ends in `Down::Join`.

extern crate std;

use std::vec::Vec;

use rp_drv_acx100::frame::{self, ASSOC_RESPONSE, AUTH, Bss, DEAUTH, HEADER, Protection};
use rp_net::arp::{self, Arp};
use rp_net::{Ip, Mac, ip};
use rp_wlan::authenticator::Authenticator;
use rp_wlan::ccmp::{self, snap};

use super::*;

pub(crate) const STA: Mac = [2, 0x52, 0, 0, 0, 9];
pub(crate) const AP: Mac = [2, 0x52, 0x50, 0, 0, 1];
pub(crate) const GW_MAC: Mac = [2, 0x47, 0x57, 0, 0, 1];
pub(crate) const GW: Ip = [192, 168, 80, 1];
pub(crate) const LEASED: Ip = [192, 168, 80, 23];
const PMK: [u8; 32] = [0x33; 32];
const GTK: [u8; 16] = [0x44; 16];
/// The RSN element of a WPA2-Personal access point (CCMP, PSK).
const AP_RSN: [u8; 22] = [
    48, 20, 1, 0, 0, 0x0F, 0xAC, 4, 1, 0, 0, 0x0F, 0xAC, 4, 1, 0, 0, 0x0F, 0xAC, 2, 0, 0,
];

pub(crate) fn bss(protection: Protection) -> Bss {
    let mut ssid = [0u8; 32];
    ssid[..4].copy_from_slice(b"Home");
    let mut rsn = [0u8; frame::RSN_MAX];
    let rsn_len = if protection == Protection::Rsn {
        rsn[..AP_RSN.len()].copy_from_slice(&AP_RSN);
        AP_RSN.len() as u8
    } else {
        0
    };
    Bss {
        bssid: AP,
        ssid,
        ssid_len: 4,
        channel: 6,
        top_rate: 22,
        ofdm: false,
        b_joins: true,
        protection,
        interval: 100,
        cap: 0x0011,
        rates: 0x0F,
        basic: 0x03,
        dtim: 1,
        rsn,
        rsn_len,
        psk_ccmp: protection == Protection::Rsn,
        sae_ccmp: false,
        h2e: false,
    }
}

/// A management frame from the access point to us.
pub(crate) fn mgmt(fc: u8, body: &[u8]) -> Vec<u8> {
    let mut f = std::vec![0u8; HEADER];
    f[0] = fc;
    f[4..10].copy_from_slice(&STA);
    f[10..16].copy_from_slice(&AP);
    f[16..22].copy_from_slice(&AP);
    f.extend_from_slice(body);
    f
}

/// A data frame from the access point to `da` (source `sa`), sealed by
/// `key` or in the clear.
pub(crate) fn data(
    da: Mac,
    sa: Mac,
    ethertype: u16,
    payload: &[u8],
    key: Option<&mut ccmp::Key>,
) -> Vec<u8> {
    let mut f = std::vec![0u8; 24];
    f[0] = 0x08;
    f[1] = 0x02;
    f[4..10].copy_from_slice(&da);
    f[10..16].copy_from_slice(&AP);
    f[16..22].copy_from_slice(&sa);
    f.extend_from_slice(&snap::header(ethertype));
    f.extend_from_slice(payload);
    let n = f.len();
    f.resize(n + ccmp::OVERHEAD, 0);
    let n = match key {
        Some(k) => k.seal(&mut f, n).unwrap(),
        None => n,
    };
    f.truncate(n);
    f
}

/// Our frame `out[..n]` as the access point reads it: to-DS from us,
/// opened by `key` (or in the clear): its ethertype and payload.
pub(crate) fn ours(out: &[u8], n: usize, key: Option<&mut ccmp::Key>) -> (u16, Vec<u8>) {
    let mut f = out[..n].to_vec();
    assert_eq!(f[1] & 0x03, 0x01, "to-DS");
    assert_eq!(f[10..16], STA);
    let body = match key {
        Some(k) => k.open(&mut f).expect("sealed by our pairwise key"),
        None => {
            assert_eq!(f[1] & 0x40, 0, "in the clear");
            24..f.len()
        }
    };
    let (t, p) = snap::parse(&f[body]).unwrap();
    (t, p.to_vec())
}

/// RetroPane-WPA2's DHCP server (Rapid Commit): the ACK for a DISCOVER
/// asking for it, as an IPv4 packet to the broadcast address.
pub(crate) fn dhcp_ack(ipv4: &[u8]) -> Vec<u8> {
    let p = ip::parse(ipv4).unwrap();
    let (68, 67, req) = ip::parse_udp(&p).unwrap() else {
        panic!("not DHCP")
    };
    assert_eq!(req[236..240], [99, 130, 83, 99]);
    let mut a = std::vec![0u8; 240];
    a[0] = 2;
    a[1] = 1;
    a[2] = 6;
    a[4..8].copy_from_slice(&req[4..8]);
    a[16..20].copy_from_slice(&LEASED);
    a[28..44].copy_from_slice(&req[28..44]);
    a[236..240].copy_from_slice(&[99, 130, 83, 99]);
    a.extend_from_slice(&[53, 1, 5, 54, 4]);
    a.extend_from_slice(&GW);
    a.extend_from_slice(&[1, 4, 255, 255, 255, 0, 3, 4]);
    a.extend_from_slice(&GW);
    a.extend_from_slice(&[6, 4]);
    a.extend_from_slice(&GW);
    a.extend_from_slice(&[51, 4, 0, 0, 0x0E, 0x10, 80, 0, 255]);
    let mut out = std::vec![0u8; 600];
    let n = ip::udp(&mut out, (GW, 67), ([255; 4], 68), 7, &a).unwrap();
    out.truncate(n);
    out
}

/// Joins `b` with `secret` up to `Act::Joined`.
pub(crate) fn join<'a>(b: &'a Bss, secret: Secret, out: &mut [u8]) -> Session<'a> {
    let (mut s, a) = Session::start(
        (STA, b, &frame::STA_RSN[..]),
        secret,
        ([0x77; 32], 0x1234_5678, None),
        1000,
        out,
    );
    assert!(matches!(a, Act::Send(_)), "{a:?}");
    assert_eq!(out[0], AUTH);
    assert_eq!(s.on_sent(true, 1001, out), Act::Wait);
    let a = s.on_frame(&mut mgmt(AUTH, &[0, 0, 2, 0, 0, 0]), 1010, out);
    assert!(matches!(a, Act::Send(_)), "{a:?}");
    let a = s.on_frame(
        &mut mgmt(ASSOC_RESPONSE, &[0x11, 0, 0, 0, 5, 0xC0]),
        1020,
        out,
    );
    assert_eq!(a, Act::Joined(5));
    s
}

/// DHCP over the link, the address announced, the gateway's broadcast
/// request answered: the rest of every join, `pk`/`gk` the access point's
/// keys (`None`: open).
fn address_and_arp(
    s: &mut Session<'_>,
    mut pk: Option<ccmp::Key>,
    mut gk: Option<ccmp::Key>,
    out: &mut [u8],
) {
    // the DISCOVER, broadcast, sealed when the network is
    let Act::Send(n) = s.on_tick(1100, out) else {
        panic!("no DISCOVER")
    };
    let (t, discover) = ours(out, n, pk.as_mut());
    assert_eq!(t, snap::IPV4);
    let ack = dhcp_ack(&discover);
    let a = s.on_frame(
        &mut data([0xFF; 6], GW_MAC, snap::IPV4, &ack, gk.as_mut()),
        1110,
        out,
    );
    let Act::Up(lease) = a else { panic!("{a:?}") };
    assert_eq!((lease.addr, lease.router), (LEASED, Some(GW)));
    assert!(s.up());
    // the address announced by ARP (RFC 5227), then nothing more to do
    let Act::Send(n) = s.on_tick(1120, out) else {
        panic!("no announcement")
    };
    let (t, p) = ours(out, n, pk.as_mut());
    assert_eq!(t, snap::ARP);
    let a = Arp::parse(&p).unwrap();
    assert_eq!((a.op, a.spa, a.tpa, a.sha), (1, LEASED, LEASED, STA));
    assert_eq!(s.on_tick(1130, out), Act::Wait);
    // R661: the gateway's broadcast "who has 192.168.80.23?" answered
    let mut req = [0u8; arp::LEN];
    Arp::request(GW_MAC, GW, LEASED).write(&mut req);
    let mut f = data([0xFF; 6], GW_MAC, snap::ARP, &req, gk.as_mut());
    let a = s.on_frame(&mut f, 5000, out);
    let Act::Deliver {
        ethertype: snap::ARP,
        reply: Some(n),
        ..
    } = a
    else {
        panic!("{a:?}")
    };
    let (t, p) = ours(out, n, pk.as_mut());
    assert_eq!(t, snap::ARP);
    let r = Arp::parse(&p).unwrap();
    assert_eq!(
        (r.op, r.sha, r.spa, r.tha, r.tpa),
        (2, STA, LEASED, GW_MAC, GW)
    );
    // the stack's own packets go out sealed
    let n = s.send(GW_MAC, snap::IPV4, &[0x45; 28], out).unwrap();
    assert_eq!(ours(out, n, pk.as_mut()).1, std::vec![0x45; 28]);
}

#[test]
fn an_open_network_is_joined_addressed_and_answers_arp() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    address_and_arp(&mut s, None, None, &mut out);
}

/// The 4-way handshake with `ap`, from message 1 to message 4 taken.
fn handshake(s: &mut Session<'_>, ap: &mut Authenticator<'_>, out: &mut [u8], lose4: bool) {
    let mut e = [0u8; 256];
    let m = ap.message1(&mut e).unwrap();
    let a = s.on_frame(&mut data(STA, AP, snap::EAPOL, &e[..m], None), 1030, out);
    let Act::Send(n) = a else { panic!("{a:?}") };
    let (t, m2) = ours(out, n, None);
    assert_eq!(t, snap::EAPOL);
    let m = ap.message2(&m2, &mut e).unwrap();
    let a = s.on_frame(&mut data(STA, AP, snap::EAPOL, &e[..m], None), 1040, out);
    let Act::Send(n) = a else { panic!("{a:?}") };
    let (_, mut m4) = ours(out, n, None);
    if lose4 {
        // the access point never heard message 4: message 3 again, with
        // the next replay counter, answered with message 4 again
        let m = ap.message3_again(&mut e).unwrap();
        let a = s.on_frame(&mut data(STA, AP, snap::EAPOL, &e[..m], None), 1050, out);
        let Act::Send(n) = a else { panic!("{a:?}") };
        m4 = ours(out, n, None).1;
    }
    ap.message4(&m4).unwrap();
}

#[test]
fn a_wpa2_network_is_joined_keyed_addressed_and_answers_arp() {
    let b = bss(Protection::Rsn);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Psk(PMK), &mut out);
    let mut ap = Authenticator::new(PMK, AP, STA, [0x55; 32], &AP_RSN, &frame::STA_RSN, (1, GTK));
    handshake(&mut s, &mut ap, &mut out, false);
    let tk = ap.tk().unwrap();
    address_and_arp(
        &mut s,
        Some(ccmp::Key::new(&tk, 0)),
        Some(ccmp::Key::new(&GTK, 1)),
        &mut out,
    );
}

#[test]
fn a_lost_message_4_is_sent_again_when_message_3_comes_again() {
    let b = bss(Protection::Rsn);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Psk(PMK), &mut out);
    let mut ap = Authenticator::new(PMK, AP, STA, [0x55; 32], &AP_RSN, &frame::STA_RSN, (1, GTK));
    handshake(&mut s, &mut ap, &mut out, true);
    let tk = ap.tk().unwrap();
    address_and_arp(
        &mut s,
        Some(ccmp::Key::new(&tk, 0)),
        Some(ccmp::Key::new(&GTK, 1)),
        &mut out,
    );
}

#[test]
fn the_wrong_password_ends_in_keys_after_the_limit() {
    let b = bss(Protection::Rsn);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Psk([0x99; 32]), &mut out);
    let mut ap = Authenticator::new(PMK, AP, STA, [0x55; 32], &AP_RSN, &frame::STA_RSN, (1, GTK));
    let mut e = [0u8; 256];
    let m = ap.message1(&mut e).unwrap();
    let Act::Send(n) = s.on_frame(
        &mut data(STA, AP, snap::EAPOL, &e[..m], None),
        1030,
        &mut out,
    ) else {
        panic!()
    };
    // the access point can't verify our message 2: nothing comes back
    assert!(ap.message2(&ours(&out, n, None).1, &mut e).is_err());
    assert_eq!(s.on_tick(1020 + KEYS_MS - 1, &mut out), Act::Wait);
    assert_eq!(s.on_tick(1020 + KEYS_MS, &mut out), Act::Down(Down::Keys));
    assert_eq!(s.down(), Some(Down::Keys));
    assert!(s.send(GW_MAC, snap::IPV4, &[0; 20], &mut out).is_none());
}

#[test]
fn a_sealed_networks_frames_in_the_clear_are_not_taken_once_keyed() {
    let b = bss(Protection::Rsn);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Psk(PMK), &mut out);
    let mut ap = Authenticator::new(PMK, AP, STA, [0x55; 32], &AP_RSN, &frame::STA_RSN, (1, GTK));
    handshake(&mut s, &mut ap, &mut out, false);
    // a DHCP answer in the clear on a keyed link: dropped
    let Act::Send(n) = s.on_tick(1100, &mut out) else {
        panic!()
    };
    let mut pk = ccmp::Key::new(&ap.tk().unwrap(), 0);
    let ack = dhcp_ack(&ours(&out, n, Some(&mut pk)).1);
    assert_eq!(
        s.on_frame(
            &mut data([0xFF; 6], GW_MAC, snap::IPV4, &ack, None),
            1110,
            &mut out
        ),
        Act::Wait
    );
    assert!(!s.up());
}

#[test]
fn a_refused_or_ended_join_says_why() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let (mut s, _) = Session::start(
        (STA, &b, &frame::STA_RSN[..]),
        Secret::Open,
        ([0; 32], 1, None),
        0,
        &mut out,
    );
    let a = s.on_frame(&mut mgmt(DEAUTH, &[15, 0]), 10, &mut out);
    assert!(matches!(a, Act::Down(Down::Join(_))), "{a:?}");
    assert!(s.down().is_some());
    // nothing more happens once down
    assert_eq!(s.on_tick(10_000, &mut out), Act::Wait);
}

#[test]
fn an_unanswered_join_tries_then_gives_up() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let (mut s, _) = Session::start(
        (STA, &b, &frame::STA_RSN[..]),
        Secret::Open,
        ([0; 32], 1, None),
        0,
        &mut out,
    );
    let mut t = 0;
    let mut down = None;
    for _ in 0..50 {
        t += 250;
        if let Act::Down(d) = s.on_tick(t, &mut out) {
            down = Some(d);
            break;
        }
    }
    assert!(matches!(down, Some(Down::Join(_))), "{down:?}");
}

/// A WPA3-Personal network (SAE with hash-to-element, CCMP, PMF).
fn wpa3_bss() -> Bss {
    let mut b = bss(Protection::Rsn);
    b.psk_ccmp = false;
    b.sae_ccmp = true;
    b.h2e = true;
    b.rsn[..frame::STA_RSN_SAE.len()].copy_from_slice(&frame::STA_RSN_SAE);
    b.rsn_len = frame::STA_RSN_SAE.len() as u8;
    b
}

#[test]
fn a_wpa3_network_is_joined_by_sae_keyed_and_addressed() {
    let b = wpa3_bss();
    let mut out = [0u8; 1600];
    let (s, _) = wpa3_up(&b, &mut out);
    assert!(s.up());
}

/// The IGTK the access point hands out.
const IGTK_KEY: [u8; 16] = [0x99; 16];

/// A session joined to `b` by SAE, keyed and addressed: it and the
/// pairwise key.
fn wpa3_up<'a>(b: &'a Bss, out: &mut [u8; 1600]) -> (Session<'a>, [u8; 16]) {
    let out: &mut [u8] = out;
    use rp_wlan::{Igtk, Wpa3, sae};
    let k = |b: u8| {
        let mut k = [b; 32];
        k[0] = 0x3F;
        k
    };
    let pt = sae::pt(b"Home", b"retropane-test", None);
    let mine = sae::Commit::new(&sae::pwe(&pt, &STA, &AP), &k(1), &k(2)).unwrap();
    let theirs = sae::Commit::new(&sae::pwe(&pt, &AP, &STA), &k(3), &k(4)).unwrap();
    let (mut s, a) = Session::start(
        (STA, b, &frame::STA_RSN_SAE[..]),
        Secret::Sae(mine),
        ([0x77; 32], 0x1234_5678, None),
        1000,
        out,
    );
    let Act::Send(n) = a else { panic!("{a:?}") };
    // our commit (algorithm 3, transaction 1, hash-to-element's status)
    assert_eq!(&out[HEADER..frame::AUTH_BODY], &[3, 0, 1, 0, 126, 0]);
    let xa = theirs.process(&out[frame::AUTH_BODY..n]).unwrap();
    let sae_frame = |t: u16, st: u16, body: &[u8]| {
        let mut v = std::vec![3, 0];
        v.extend_from_slice(&t.to_le_bytes());
        v.extend_from_slice(&st.to_le_bytes());
        v.extend_from_slice(body);
        mgmt(AUTH, &v)
    };
    let a = s.on_frame(&mut sae_frame(1, 126, &theirs.body()), 1010, out);
    let Act::Send(n) = a else { panic!("{a:?}") };
    let ap_keys = xa
        .accept(&out[frame::AUTH_BODY..n])
        .expect("our confirm checks");
    let a = s.on_frame(&mut sae_frame(2, 0, &xa.confirm(1)), 1020, out);
    let Act::Send(_) = a else { panic!("{a:?}") };
    assert_eq!(out[0], frame::ASSOC_REQUEST);
    let a = s.on_frame(
        &mut mgmt(ASSOC_RESPONSE, &[0x11, 0, 0, 0, 3, 0xC0]),
        1030,
        out,
    );
    assert_eq!(a, Act::Joined(3));
    let mut ap = Authenticator::<Wpa3>::with(
        ap_keys.pmk,
        AP,
        STA,
        [0x5A; 32],
        &frame::STA_RSN_SAE,
        &frame::STA_RSN_SAE,
        (2, GTK),
    )
    .with_igtk(Some(Igtk {
        id: 4,
        ipn: 1,
        key: IGTK_KEY,
    }));
    let mut e = [0u8; 256];
    let m = ap.message1(&mut e).unwrap();
    let Act::Send(n) = s.on_frame(&mut data(STA, AP, snap::EAPOL, &e[..m], None), 1040, out) else {
        panic!()
    };
    let m = ap.message2(&ours(out, n, None).1, &mut e).unwrap();
    let Act::Send(n) = s.on_frame(&mut data(STA, AP, snap::EAPOL, &e[..m], None), 1050, out) else {
        panic!()
    };
    ap.message4(&ours(out, n, None).1).unwrap();
    let tk = ap.tk().unwrap();
    address_and_arp(
        &mut s,
        Some(ccmp::Key::new(&tk, 0)),
        Some(ccmp::Key::new(&GTK, 2)),
        out,
    );
    (s, tk)
}

/// Our SA Query in `out[..n]`, opened by the access point's copy of the
/// pairwise key: (response, transaction ID).
fn our_query(out: &[u8], n: usize, key: &mut ccmp::Key) -> (bool, u16) {
    let mut f = out[..n].to_vec();
    assert_eq!(f[0], 0xD0, "an action frame");
    assert_eq!((&f[4..10], &f[10..16]), (&AP[..], &STA[..]));
    let body = key.open(&mut f).expect("sealed by the pairwise key");
    rp_wlan::pmf::sa_query_of(&f[body]).expect("an SA Query")
}

/// A management frame from the access point, sealed by `key`.
fn sealed_mgmt(fc: u8, body: &[u8], key: &mut ccmp::Key) -> Vec<u8> {
    let mut f = mgmt(fc, body);
    let n = f.len();
    f.resize(n + 16, 0);
    let m = key.seal(&mut f, n).unwrap();
    f.truncate(m);
    f
}

#[test]
fn under_wpa3_an_unprotected_deauthentication_is_checked_by_sa_query() {
    let b = wpa3_bss();
    let mut out = [0u8; 1600];
    let (mut s, tk) = wpa3_up(&b, &mut out);
    let mut theirs = ccmp::Key::new(&tk, 0);
    // forged: our query goes out, and the network's sealed answer ends it
    let Act::Send(n) = s.on_frame(&mut mgmt(DEAUTH, &[7, 0]), 6000, &mut out) else {
        panic!("no SA Query")
    };
    let (resp, id) = our_query(&out, n, &mut theirs);
    assert!(!resp);
    // a second forgery while asking: no second query
    assert_eq!(
        s.on_frame(&mut mgmt(DEAUTH, &[7, 0]), 6010, &mut out),
        Act::Wait
    );
    // an answer in the clear, or with another ID, ends nothing
    assert_eq!(
        s.on_frame(
            &mut mgmt(0xD0, &[8, 1, id as u8, (id >> 8) as u8]),
            6020,
            &mut out
        ),
        Act::Wait
    );
    let other = id.wrapping_add(1).to_le_bytes();
    assert_eq!(
        s.on_frame(
            &mut sealed_mgmt(0xD0, &[8, 1, other[0], other[1]], &mut theirs),
            6030,
            &mut out
        ),
        Act::Wait
    );
    let i = id.to_le_bytes();
    assert_eq!(
        s.on_frame(
            &mut sealed_mgmt(0xD0, &[8, 1, i[0], i[1]], &mut theirs),
            6040,
            &mut out
        ),
        Act::Wait
    );
    // answered: the query's clock is gone and the session stays up
    for t in [6300, 7100, 9000] {
        assert!(!matches!(s.on_tick(t, &mut out), Act::Down(_)));
    }
    assert!(s.up());
}

#[test]
fn under_wpa3_an_unanswered_sa_query_lets_the_deauthentication_stand() {
    let b = wpa3_bss();
    let mut out = [0u8; 1600];
    let (mut s, tk) = wpa3_up(&b, &mut out);
    let mut theirs = ccmp::Key::new(&tk, 0);
    let Act::Send(n) = s.on_frame(&mut mgmt(DEAUTH, &[6, 0]), 6000, &mut out) else {
        panic!()
    };
    let (_, id) = our_query(&out, n, &mut theirs);
    // asked again after 201 ms, the same ID
    assert_eq!(s.on_tick(6100, &mut out), Act::Wait);
    let Act::Send(n) = s.on_tick(6000 + SA_QUERY_RETRY_MS, &mut out) else {
        panic!("not asked again")
    };
    assert_eq!(our_query(&out, n, &mut theirs), (false, id));
    assert!(s.up());
    let a = s.on_tick(6000 + SA_QUERY_MAX_MS, &mut out);
    assert_eq!(
        a,
        Act::Down(Down::Join(rp_drv_acx100::join::Why::SentAway(6)))
    );
    assert!(!s.up());
}

#[test]
fn under_wpa3_a_protected_deauthentication_is_obeyed_and_a_forged_one_is_not() {
    let b = wpa3_bss();
    let mut out = [0u8; 1600];
    let (mut s, tk) = wpa3_up(&b, &mut out);
    // sealed by another key: forged, ignored (no query either)
    let mut wrong = ccmp::Key::new(&[0x13; 16], 0);
    assert_eq!(
        s.on_frame(
            &mut sealed_mgmt(DEAUTH, &[3, 0], &mut wrong),
            6000,
            &mut out
        ),
        Act::Wait
    );
    // a broadcast one without BIP's element: ignored
    let mut bc = mgmt(DEAUTH, &[3, 0]);
    bc[4..10].copy_from_slice(&[0xFF; 6]);
    assert_eq!(s.on_frame(&mut bc, 6010, &mut out), Act::Wait);
    assert!(s.up());
    // the network's own: obeyed at once
    let mut theirs = ccmp::Key::new(&tk, 0);
    let a = s.on_frame(
        &mut sealed_mgmt(DEAUTH, &[3, 0], &mut theirs),
        6020,
        &mut out,
    );
    assert_eq!(
        a,
        Act::Down(Down::Join(rp_drv_acx100::join::Why::SentAway(3)))
    );
}

#[test]
fn under_wpa3_the_networks_sa_query_is_answered() {
    let b = wpa3_bss();
    let mut out = [0u8; 1600];
    let (mut s, tk) = wpa3_up(&b, &mut out);
    let mut theirs = ccmp::Key::new(&tk, 0);
    let Act::Send(n) = s.on_frame(
        &mut sealed_mgmt(0xD0, &[8, 0, 0x34, 0x12], &mut theirs),
        6000,
        &mut out,
    ) else {
        panic!("not answered")
    };
    assert_eq!(our_query(&out, n, &mut theirs), (true, 0x1234));
    // in the clear: not answered (anyone could ask)
    assert_eq!(
        s.on_frame(&mut mgmt(0xD0, &[8, 0, 1, 0]), 6010, &mut out),
        Act::Wait
    );
}

#[test]
fn a_deauthentication_once_up_ends_an_open_or_wpa2_session() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    address_and_arp(&mut s, None, None, &mut out);
    let a = s.on_frame(&mut mgmt(DEAUTH, &[3, 0]), 9000, &mut out);
    assert_eq!(
        a,
        Act::Down(Down::Join(rp_drv_acx100::join::Why::SentAway(3)))
    );
    assert!(!s.up());
}

#[test]
fn leaving_sends_a_deauthentication_sealed_under_wpa3_and_clear_otherwise() {
    let b = wpa3_bss();
    let mut out = [0u8; 1600];
    let (mut s, tk) = wpa3_up(&b, &mut out);
    let n = s.leave(&mut out).expect("joined");
    let mut f = out[..n].to_vec();
    assert_eq!(
        (f[0], f[1] & 0x40),
        (0xC0, 0x40),
        "a sealed deauthentication"
    );
    assert_eq!((&f[4..10], &f[10..16]), (&AP[..], &STA[..]));
    let body = ccmp::Key::new(&tk, 0)
        .open(&mut f)
        .expect("the pairwise key's");
    assert_eq!(&f[body], &[3, 0]);
    assert!(!s.up());
    assert_eq!(s.leave(&mut out), None, "once");

    let b = bss(Protection::Open);
    let mut s = join(&b, Secret::Open, &mut out);
    address_and_arp(&mut s, None, None, &mut out);
    let n = s.leave(&mut out).unwrap();
    assert_eq!((n, out[0], out[1], out[24]), (26, 0xC0, 0, 3));
}

const SET: Ip = [192, 168, 80, 50];

fn manual() -> Manual {
    Manual {
        addr: SET,
        mask: [255, 255, 255, 0],
        router: GW,
        dns: [[9, 9, 9, 9], [0; 4]],
    }
}

#[test]
fn an_address_set_by_hand_is_probed_then_taken_with_its_name_servers() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    s.set_manual(manual());
    // two probes 300 ms apart, from no address, for the address set
    for (i, t) in [(0, 1100u64), (1, 1400)] {
        let Act::Send(n) = s.on_tick(t, &mut out) else {
            panic!("probe {i}")
        };
        let (et, p) = ours(&out, n, None);
        assert_eq!(et, snap::ARP, "not DHCP: no DISCOVER");
        let a = Arp::parse(&p).unwrap();
        assert_eq!((a.op, a.spa, a.tpa, a.sha), (1, [0; 4], SET, STA));
        assert_eq!(s.on_tick(t + 100, &mut out), Act::Wait);
    }
    // our own probe relayed back by the access point is no clash
    let mut own = [0u8; arp::LEN];
    Arp::probe(STA, SET).write(&mut own);
    let a = s.on_frame(
        &mut data([0xFF; 6], STA, snap::ARP, &own, None),
        1450,
        &mut out,
    );
    assert_eq!(a, Act::Wait);
    assert_eq!(
        s.on_tick(2399, &mut out),
        Act::Wait,
        "a second's wait after the last"
    );
    let Act::Up(l) = s.on_tick(2400, &mut out) else {
        panic!("taken")
    };
    assert_eq!(
        (l.addr, l.mask, l.router),
        (SET, [255, 255, 255, 0], Some(GW))
    );
    assert_eq!(
        l.dns,
        [Some([9, 9, 9, 9]), None],
        "the name server set by hand"
    );
    assert!(s.up());
    // announced, then the gateway's "who has" answered for it
    let Act::Send(n) = s.on_tick(2410, &mut out) else {
        panic!("no announcement")
    };
    let a = Arp::parse(&ours(&out, n, None).1).unwrap();
    assert_eq!((a.spa, a.tpa), (SET, SET));
    // never renewed: a day on, the network still there, nothing to send
    let a = s.on_frame(&mut mgmt(0x80, &[0; 12]), 2410 + 86_400_000, &mut out);
    assert_eq!(a, Act::Wait);
    assert_eq!(s.on_tick(2410 + 86_400_000, &mut out), Act::Wait);
    assert_eq!(s.renew(2410 + 86_400_001, &mut out), Act::Wait);
}

#[test]
fn an_address_set_by_hand_another_host_answers_for_is_a_clash() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    s.set_manual(manual());
    let Act::Send(_) = s.on_tick(1100, &mut out) else {
        panic!("probe")
    };
    // the holder answers our probe
    let held = Arp::probe(STA, SET).answer(GW_MAC, SET).unwrap();
    let mut r = [0u8; arp::LEN];
    held.write(&mut r);
    let a = s.on_frame(&mut data(STA, GW_MAC, snap::ARP, &r, None), 1120, &mut out);
    assert_eq!(a, Act::Down(Down::Clash));
    assert_eq!(s.down(), Some(Down::Clash));
    assert!(!s.up());
}

#[test]
fn name_servers_set_by_hand_replace_the_servers_on_a_dhcp_network() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    s.set_manual(Manual {
        dns: [[0; 4], [1, 1, 1, 1]],
        ..Manual::default()
    });
    let Act::Send(n) = s.on_tick(1100, &mut out) else {
        panic!("no DISCOVER")
    };
    let (t, discover) = ours(&out, n, None);
    assert_eq!(t, snap::IPV4, "by DHCP");
    let ack = dhcp_ack(&discover);
    let a = s.on_frame(
        &mut data([0xFF; 6], GW_MAC, snap::IPV4, &ack, None),
        1110,
        &mut out,
    );
    let Act::Up(l) = a else { panic!("{a:?}") };
    assert_eq!(l.addr, LEASED);
    assert_eq!(
        l.dns,
        [Some(GW), Some([1, 1, 1, 1])],
        "the server's first, ours second"
    );
}

#[test]
fn the_access_point_is_told_of_a_doze_by_a_null_frame_only_once_up() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    // joined but not addressed: the join's own frames go awake
    assert_eq!(s.doze_frame(true, &mut out), None);
    address_and_arp(&mut s, None, None, &mut out);
    let before = s.link().unwrap().seq();
    // dozing: null data (type 2, subtype 4), to the DS, the PM bit set,
    // the next sequence number, no body
    assert_eq!(s.doze_frame(true, &mut out), Some(24));
    let f = &out[..24];
    assert_eq!((f[0], f[1]), (0x48, 0x11));
    assert_eq!(&f[4..10], &b.bssid);
    assert_eq!(&f[10..16], &STA);
    assert_eq!(&f[16..22], &b.bssid);
    let seq = u16::from_le_bytes([f[22], f[23]]) >> 4;
    assert_eq!(seq, (before + 1) & 0x0FFF);
    // awake: the bit clear, the sequence on, and the link's next frame
    // after it
    assert_eq!(s.doze_frame(false, &mut out), Some(24));
    assert_eq!(out[1], 0x01);
    assert_eq!(
        u16::from_le_bytes([out[22], out[23]]) >> 4,
        (seq + 1) & 0x0FFF
    );
    assert_eq!(s.link().unwrap().seq(), (seq + 1) & 0x0FFF);
    // too small a buffer: nothing written
    assert_eq!(s.doze_frame(true, &mut out[..20]), None);
}

#[test]
fn power_save_keeps_bluetooths_coexistence_bit() {
    use crate::radio::{option_word, power_block};
    let base = rp_drv_acx100::coexist::options(false);
    let bt = rp_drv_acx100::coexist::options(true);
    assert_eq!(option_word(false, false), base);
    assert_eq!(option_word(false, true), base | 7);
    assert_eq!(option_word(true, true), bt | 7);
    assert_eq!(option_word(true, false), bt);
    // the doze bits are never Bluetooth's
    assert_eq!(base & 7, 0);
    assert_eq!(bt & 7, 0);
    assert_eq!(power_block(true), [0x80, 0, 1, 0x1E, 0, 0]);
    assert_eq!(power_block(false), [0, 0, 1, 0x1E, 0, 0]);
}

/// A WPA2 session up with its access point's side, the pairwise key as
/// the access point holds it, and the clock where it stands.
fn wpa2_up<'a>(
    b: &'a Bss,
    out: &mut [u8; 1600],
) -> (Session<'a>, Authenticator<'static>, ccmp::Key) {
    let out: &mut [u8] = out;
    let mut s = join(b, Secret::Psk(PMK), out);
    let mut ap = Authenticator::new(PMK, AP, STA, [0x55; 32], &AP_RSN, &frame::STA_RSN, (1, GTK));
    handshake(&mut s, &mut ap, out, false);
    let tk = ap.tk().unwrap();
    address_and_arp(
        &mut s,
        Some(ccmp::Key::new(&tk, 0)),
        Some(ccmp::Key::new(&GTK, 1)),
        out,
    );
    // the access point's own copy of the key, past the packet numbers
    // the join used
    let mut pk = ccmp::Key::new(&tk, 0);
    for _ in 0..8 {
        let mut f = [0u8; 64];
        f[0] = 0x08;
        pk.seal(&mut f, 24).unwrap();
    }
    (s, ap, pk)
}

/// Commit A of the "connected but reaches nothing" fixes: the group key
/// renewed (hourly on most routers) is answered under the pairwise key,
/// broadcasts open under the new key and, until the access point changes
/// over, under the old one; the key sent again keeps its counters.
#[test]
fn a_renewed_group_key_is_answered_and_broadcasts_still_open() {
    let b = bss(Protection::Rsn);
    let mut out = [0u8; 1600];
    let (mut s, mut ap, mut pk) = wpa2_up(&b, &mut out);
    let mut e = [0u8; 256];
    let new = [0x42; 16];
    let m = ap.renew((2, new), None, &mut e).unwrap();
    let mut f = data(STA, AP, snap::EAPOL, &e[..m], Some(&mut pk));
    let Act::Send(n) = s.on_frame(&mut f, 6000, &mut out) else {
        panic!("not answered")
    };
    let (t, a) = ours(&out, n, Some(&mut ccmp::Key::new(&ap.tk().unwrap(), 0)));
    assert_eq!(t, snap::EAPOL);
    ap.renewed(&a).expect("the answer checks out");
    assert_eq!(s.renewals(), 1);
    let ask = |s: &mut Session<'_>, key: &mut ccmp::Key, now: u64, out: &mut [u8]| {
        let mut req = [0u8; arp::LEN];
        Arp::request(GW_MAC, GW, LEASED).write(&mut req);
        let mut f = data([0xFF; 6], GW_MAC, snap::ARP, &req, Some(key));
        s.on_frame(&mut f, now, out)
    };
    // the old key, still in use at the access point (past its earlier
    // packet numbers), then the new one
    let mut old = ccmp::Key::new(&GTK, 1);
    let mut skip = [0u8; 64];
    skip[0] = 0x08;
    for _ in 0..4 {
        old.seal(&mut skip.clone(), 24).unwrap();
    }
    let mut key = ccmp::Key::new(&new, 2);
    for (k, now) in [(&mut old, 6010), (&mut key, 6020)] {
        let a = ask(&mut s, k, now, &mut out);
        assert!(matches!(a, Act::Deliver { reply: Some(_), .. }), "{a:?}");
    }
    // the same key sent again: answered, but a broadcast already heard
    // under it is still a replay
    let m = ap.renew((2, new), None, &mut e).unwrap();
    let mut f = data(STA, AP, snap::EAPOL, &e[..m], Some(&mut pk));
    assert!(matches!(s.on_frame(&mut f, 6030, &mut out), Act::Send(_)));
    assert_eq!(s.renewals(), 1);
    let a = ask(&mut s, &mut ccmp::Key::new(&new, 2), 6040, &mut out);
    assert_eq!(a, Act::Wait, "a replayed broadcast");
}

/// A group key handshake that came to a group address (any station holds
/// the group key) is nobody's: never answered, never installed.
#[test]
fn a_renewal_under_the_group_key_is_ignored() {
    let b = bss(Protection::Rsn);
    let mut out = [0u8; 1600];
    let (mut s, mut ap, _) = wpa2_up(&b, &mut out);
    let mut e = [0u8; 256];
    let m = ap.renew((2, [0x42; 16]), None, &mut e).unwrap();
    let mut gk = ccmp::Key::new(&GTK, 1);
    let mut skip = [0u8; 64];
    skip[0] = 0x08;
    for _ in 0..4 {
        gk.seal(&mut skip.clone(), 24).unwrap();
    }
    let mut f = data([0xFF; 6], AP, snap::EAPOL, &e[..m], Some(&mut gk));
    assert_eq!(s.on_frame(&mut f, 6000, &mut out), Act::Wait);
    assert_eq!(s.renewals(), 0);
}

/// Silence from the access point is asked about, and only silence that
/// goes on after the asks ends the association.
#[test]
fn a_silent_access_point_is_asked_then_given_up() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    address_and_arp(&mut s, None, None, &mut out);
    // the last frame heard at 5000 ms
    assert_eq!(s.on_tick(5000 + QUIET_MS - 1, &mut out), Act::Wait);
    // dozing: the ask keeps the mode told
    s.doze_frame(true, &mut out);
    let mut t = 5000 + QUIET_MS;
    assert_eq!(s.on_tick(t, &mut out), Act::Send(24));
    assert_eq!((out[0], out[1]), (0x48, 0x11), "null data, still dozing");
    assert_eq!(s.on_tick(t + 1, &mut out), Act::Wait, "one ask a turn");
    // acknowledged: all is well for another two seconds
    s.on_sent(true, t + 2, &mut out);
    assert_eq!(s.on_tick(t + ASK_MS, &mut out), Act::Wait);
    // a beacon counts as well as an acknowledgment
    t += QUIET_MS;
    s.on_frame(&mut mgmt(0x80, &[0; 12]), t, &mut out);
    assert_eq!(s.on_tick(t + QUIET_MS - 1, &mut out), Act::Wait);
    // another network's beacon doesn't
    let mut other = mgmt(0x80, &[0; 12]);
    other[15] ^= 1;
    s.on_frame(&mut other, t + QUIET_MS - 1, &mut out);
    t += QUIET_MS;
    for _ in 0..ASKS {
        assert_eq!(s.on_tick(t, &mut out), Act::Send(24));
        s.on_sent(false, t + 5, &mut out);
        t += ASK_MS;
    }
    assert_eq!(s.on_tick(t, &mut out), Act::Down(Down::Lost));
    assert_eq!(s.down(), Some(Down::Lost));
    assert!(QUIET_MS + u64::from(ASKS) * ASK_MS < 4000, "known in 4 s");
}

/// R1151: a beacon is let through before the access point would be asked,
/// at every beacon and at every fifth, and not again until it is due.
#[test]
fn a_beacon_is_looked_for_before_the_access_point_is_asked() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    address_and_arp(&mut s, None, None, &mut out);
    // the last frame heard at 5000 ms
    assert!(!s.beacon_due(5000 + LOOK_MS - 1));
    assert!(s.beacon_due(5000 + LOOK_MS));
    // the loop's 50 ms and five beacons on, still not asked
    let t = 5000 + LOOK_MS + 50 + 5 * 103;
    assert!(t < 5000 + QUIET_MS);
    s.on_frame(&mut mgmt(0x80, &[0; 12]), t, &mut out);
    assert!(!s.beacon_due(t), "one is enough");
    assert_eq!(s.on_tick(t + QUIET_MS - 1, &mut out), Act::Wait);
}

/// The OS away for ten seconds is not the network's silence: it is asked
/// afresh, never given up on the first look back.
#[test]
fn a_stalled_host_never_blames_the_network() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    address_and_arp(&mut s, None, None, &mut out);
    assert_eq!(s.on_tick(15_000, &mut out), Act::Send(24), "asked");
    s.on_sent(true, 15_010, &mut out);
    assert_eq!(s.on_tick(15_020, &mut out), Act::Wait);
    // and the chip started again under it starts the count afresh
    s.chip_restarted(30_000);
    assert_eq!(s.on_tick(30_010, &mut out), Act::Wait);
    assert!(s.up());
}

/// Beacons still heard, but nothing of ours acknowledged for ten seconds:
/// the access point no longer hears us.
#[test]
fn an_access_point_that_hears_us_no_more_is_left() {
    let b = bss(Protection::Open);
    let mut out = [0u8; 1600];
    let mut s = join(&b, Secret::Open, &mut out);
    address_and_arp(&mut s, None, None, &mut out);
    let beat = |s: &mut Session<'_>, t: u64, out: &mut [u8]| {
        s.on_frame(&mut mgmt(0x80, &[0; 12]), t, out);
        s.on_tick(t, out)
    };
    // unacknowledged now and then: never enough by itself
    for i in 0..20u64 {
        s.on_sent(i % 5 == 4, 5000 + i * 1000, &mut out);
        assert_eq!(beat(&mut s, 5000 + i * 1000, &mut out), Act::Wait);
    }
    // every one for ten seconds
    let t = 30_000;
    for i in 0..10u64 {
        s.on_sent(false, t + i * 1000, &mut out);
        assert_eq!(beat(&mut s, t + i * 1000, &mut out), Act::Wait);
    }
    assert_eq!(
        beat(&mut s, t + UNHEARD_MS, &mut out),
        Act::Down(Down::Lost)
    );
}
