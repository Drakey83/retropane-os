//! The link layer's rules (ADR-0041 S1, R661): ARP answered in every
//! state, group frames opened with the group key, nothing answered on a
//! check that failed, the ring's pacing.

use super::*;

const STA: Mac = [0x00, 0x11, 0x22, 0x33, 0x44, 0x55];
const AP: Mac = [0x02, 0x52, 0x50, 0x00, 0x00, 0x01];
const GW: Mac = [0x02, 0x47, 0x57, 0x00, 0x00, 0x01];
const ME: Ip = [192, 168, 1, 50];
const GW_IP: Ip = [192, 168, 1, 1];
const TK: [u8; 16] = [7; 16];
const GTK: [u8; 16] = [9; 16];
const BROADCAST: Mac = [0xFF; 6];

fn sealed_link() -> Link {
    let mut l = Link::new(
        STA,
        AP,
        Keys::Ccmp {
            pairwise: ccmp::Key::new(&TK, 0),
            group: ccmp::Key::new(&GTK, 1),
        },
        0,
    );
    l.set_address(Some(ME));
    l
}

/// A from-DS data frame from the access point to `da` (source `sa`)
/// carrying `payload` of `ethertype`, sealed by `key` (or open).
fn from_ap(
    da: Mac,
    sa: Mac,
    ethertype: u16,
    payload: &[u8],
    key: Option<&mut ccmp::Key>,
) -> Vec<u8> {
    let mut f = vec![0u8; 24 + snap::LEN + payload.len() + ccmp::OVERHEAD];
    f[0] = 0x08;
    f[1] = 0x02;
    f[4..10].copy_from_slice(&da);
    f[10..16].copy_from_slice(&AP);
    f[16..22].copy_from_slice(&sa);
    f[24..32].copy_from_slice(&snap::header(ethertype));
    f[32..32 + payload.len()].copy_from_slice(payload);
    let n = 32 + payload.len();
    let n = match key {
        Some(k) => k.seal(&mut f, n).unwrap(),
        None => n,
    };
    f.truncate(n);
    f
}

fn arp_request(tpa: Ip) -> [u8; arp::LEN] {
    let mut b = [0u8; arp::LEN];
    Arp::request(GW, GW_IP, tpa).write(&mut b);
    b
}

/// The reply as the access point reads it: opened with the pairwise key,
/// to-DS, for the gateway, an ARP reply saying our address is ours.
fn check_arp_reply(out: &mut [u8]) {
    assert_eq!(out[1] & 0x03, 0x01, "to-DS");
    assert_eq!(out[4..10], AP);
    assert_eq!(out[10..16], STA);
    assert_eq!(out[16..22], GW);
    let mut ap = ccmp::Key::new(&TK, 0);
    let body = ap.open(out).expect("sealed with the pairwise key");
    let (t, p) = snap::parse(&out[body]).unwrap();
    assert_eq!(t, snap::ARP);
    let a = Arp::parse(p).unwrap();
    assert_eq!((a.op, a.sha, a.spa, a.tha, a.tpa), (2, STA, ME, GW, GW_IP));
}

#[test]
fn a_gateways_broadcast_arp_request_mid_idle_is_answered() {
    // R661's test: the link idle (nothing sent for a while), the gateway's
    // "who has 192.168.1.50?" arrives broadcast, sealed with the group key
    let mut l = sealed_link();
    let mut gk = ccmp::Key::new(&GTK, 1);
    let mut f = from_ap(BROADCAST, GW, snap::ARP, &arp_request(ME), Some(&mut gk));
    let mut out = [0u8; 256];
    let r = l.receive(&mut f, &mut out).unwrap();
    assert!(r.group);
    let n = r.reply.expect("answered");
    check_arp_reply(&mut out[..n]);
    // and the stack still gets the request, for its cache
    let (t, at) = r.deliver.unwrap();
    assert_eq!(t, snap::ARP);
    assert_eq!(Arp::parse(&f[at]).unwrap().sha, GW);
    assert_eq!(l.stats.arp_answered, 1);
}

#[test]
fn a_unicast_arp_request_is_answered_too() {
    let mut l = sealed_link();
    let mut pk = ccmp::Key::new(&TK, 0);
    let mut f = from_ap(STA, GW, snap::ARP, &arp_request(ME), Some(&mut pk));
    let mut out = [0u8; 256];
    let r = l.receive(&mut f, &mut out).unwrap();
    assert!(!r.group);
    let n = r.reply.unwrap();
    check_arp_reply(&mut out[..n]);
}

#[test]
fn nothing_is_answered_for_another_address_or_before_ours_is_known() {
    let mut out = [0u8; 256];
    let mut l = sealed_link();
    let mut gk = ccmp::Key::new(&GTK, 1);
    let mut f = from_ap(
        BROADCAST,
        GW,
        snap::ARP,
        &arp_request([192, 168, 1, 77]),
        Some(&mut gk),
    );
    assert_eq!(l.receive(&mut f, &mut out).unwrap().reply, None);
    l.set_address(None);
    let mut f = from_ap(BROADCAST, GW, snap::ARP, &arp_request(ME), Some(&mut gk));
    let r = l.receive(&mut f, &mut out).unwrap();
    assert_eq!(r.reply, None);
    assert!(r.deliver.is_some());
}

#[test]
fn a_forged_or_replayed_request_is_never_answered() {
    let mut out = [0u8; 256];
    let mut l = sealed_link();
    let mut gk = ccmp::Key::new(&GTK, 1);
    let good = from_ap(BROADCAST, GW, snap::ARP, &arp_request(ME), Some(&mut gk));
    let mut forged = good.clone();
    let last = forged.len() - 1;
    forged[last] ^= 1;
    assert_eq!(
        l.receive(&mut forged, &mut out),
        Err(Dropped::Refused(ccmp::Refused::Forged))
    );
    let mut first = good.clone();
    assert!(l.receive(&mut first, &mut out).unwrap().reply.is_some());
    let mut again = good;
    assert_eq!(
        l.receive(&mut again, &mut out),
        Err(Dropped::Refused(ccmp::Refused::Replayed))
    );
    assert_eq!(l.stats.arp_answered, 1);
    assert_eq!(l.stats.dropped, 2);
}

#[test]
fn an_unprotected_frame_on_a_sealed_link_is_dropped_unanswered() {
    let mut out = [0u8; 256];
    let mut l = sealed_link();
    let mut f = from_ap(BROADCAST, GW, snap::ARP, &arp_request(ME), None);
    assert_eq!(l.receive(&mut f, &mut out), Err(Dropped::Unprotected));
}

#[test]
fn frames_for_others_or_from_another_access_point_are_dropped() {
    let mut out = [0u8; 256];
    let mut l = sealed_link();
    let mut pk = ccmp::Key::new(&TK, 0);
    let mut f = from_ap(
        [0x00, 0x99, 0, 0, 0, 1],
        GW,
        snap::IPV4,
        &[0x45; 20],
        Some(&mut pk),
    );
    assert_eq!(l.receive(&mut f, &mut out), Err(Dropped::NotForUs));
    let mut f = from_ap(STA, GW, snap::IPV4, &[0x45; 20], Some(&mut pk));
    f[10] ^= 0x80;
    assert_eq!(l.receive(&mut f, &mut out), Err(Dropped::NotFromOurs));
}

#[test]
fn group_frames_reach_the_stack_for_mdns_and_neighbor_discovery() {
    let mut out = [0u8; 256];
    let mut l = sealed_link();
    let mut gk = ccmp::Key::new(&GTK, 1);
    let multicast = [0x33, 0x33, 0, 0, 0, 1];
    let mut f = from_ap(multicast, GW, 0x86DD, &[0x60; 40], Some(&mut gk));
    let r = l.receive(&mut f, &mut out).unwrap();
    assert_eq!(r.reply, None);
    let (t, at) = r.deliver.unwrap();
    assert_eq!((t, f[at].len()), (0x86DD, 40));
}

#[test]
fn a_rekeyed_group_key_opens_the_next_broadcast() {
    let mut out = [0u8; 256];
    let mut l = sealed_link();
    let new = [3u8; 16];
    l.set_group_key(ccmp::Key::new(&new, 2));
    let mut gk = ccmp::Key::new(&new, 2);
    let mut f = from_ap(BROADCAST, GW, snap::ARP, &arp_request(ME), Some(&mut gk));
    assert!(l.receive(&mut f, &mut out).unwrap().reply.is_some());
}

#[test]
fn an_open_network_answers_unsealed() {
    let mut out = [0u8; 256];
    let mut l = Link::new(STA, AP, Keys::Open, 0);
    l.set_address(Some(ME));
    let mut f = from_ap(BROADCAST, GW, snap::ARP, &arp_request(ME), None);
    let n = l.receive(&mut f, &mut out).unwrap().reply.unwrap();
    assert_eq!(out[1] & 0x40, 0);
    let (t, p) = snap::parse(&out[24..n]).unwrap();
    assert_eq!(t, snap::ARP);
    assert_eq!(Arp::parse(p).unwrap().op, 2);
    // a protected frame on an open link is not ours to open
    let mut pk = ccmp::Key::new(&TK, 0);
    let mut f = from_ap(STA, GW, snap::ARP, &arp_request(ME), Some(&mut pk));
    assert!(l.receive(&mut f, &mut out).is_err());
}

#[test]
fn the_ring_is_read_within_the_firmwares_patience() {
    let mut l = sealed_link();
    assert_eq!(l.due_us(0), MAX_UNREAD_US);
    assert_eq!(l.due_us(60_000), 40_000);
    assert_eq!(l.due_us(250_000), 0);
    l.read_ring(250_000);
    assert_eq!(l.due_us(250_000), MAX_UNREAD_US);
    // with margin under the ~150 ms the firmware waits (R652)
    const { assert!(MAX_UNREAD_US * 3 <= 150_000 * 2) };
}

#[test]
fn sequence_numbers_wrap_at_twelve_bits() {
    let mut l = sealed_link();
    let mut out = [0u8; 128];
    for _ in 0..4096 {
        l.send(GW, snap::IPV4, &[0; 4], &mut out).unwrap();
    }
    l.send(GW, snap::IPV4, &[0; 4], &mut out).unwrap();
    assert_eq!(u16::from_le_bytes([out[22], out[23]]) >> 4, 0);
    assert_eq!(l.stats.sent, 4097);
}

#[test]
fn a_short_or_garbled_frame_is_dropped_not_read_past_its_end() {
    let mut out = [0u8; 256];
    let mut l = sealed_link();
    for n in 0..40 {
        let mut f = vec![0x08u8; n];
        if n > 1 {
            f[1] = 0x42;
        }
        assert!(l.receive(&mut f, &mut out).is_err());
    }
}

#[test]
fn the_sequence_carries_on_from_a_caller_and_the_keys_come_back_where_they_were() {
    let mut l = sealed_link();
    l.set_seq(4095);
    let mut out = [0u8; 128];
    l.send(GW, snap::IPV4, &[0; 4], &mut out).unwrap();
    assert_eq!(u16::from_le_bytes([out[22], out[23]]) >> 4, 0);
    assert_eq!(l.seq(), 0);
    let Keys::Ccmp { mut pairwise, .. } = l.into_keys() else {
        panic!("sealed")
    };
    // the next frame sealed outside the link has the next packet number
    let n = ccmp::to_ds(&STA, &AP, &GW, 1, snap::IPV4, &[0; 4], &mut out).unwrap();
    let n = pairwise.seal(&mut out, n).unwrap();
    assert_eq!(out[24], 2);
    assert!(n > 0);
}
