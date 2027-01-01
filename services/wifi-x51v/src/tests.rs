//! The wiring's choices: when the chip counts as running, the network
//! file's edges, and which secret each kind of network gets.

use super::*;

fn bss(protection: Protection, psk: bool, sae_on: bool, h2e: bool) -> Bss {
    let mut ssid = [0u8; 32];
    ssid[..4].copy_from_slice(b"Home");
    Bss {
        bssid: [2, 0x52, 0x50, 0, 0, 1],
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
        rsn: [0; frame::RSN_MAX],
        rsn_len: 0,
        psk_ccmp: psk,
        sae_ccmp: sae_on,
        h2e,
    }
}

const STA: [u8; 6] = [2, 0x52, 0, 0, 0, 9];

fn draw() -> impl FnMut() -> [u8; 32] {
    let mut n = 0u8;
    move || {
        n += 1;
        let mut k = [n; 32];
        k[0] = 0x3F;
        k
    }
}

#[test]
fn running_needs_every_power_bit_and_the_reset_low() {
    let all = |reg: usize| {
        POWER_BITS
            .iter()
            .filter(|(r, _)| *r == reg)
            .fold(0, |a, (_, b)| a | b)
    };
    assert!(running(all, false));
    assert!(!running(all, true), "held in reset");
    for (gone, _) in POWER_BITS.iter().enumerate() {
        let some = |reg: usize| {
            POWER_BITS
                .iter()
                .enumerate()
                .filter(|(i, (r, _))| *r == reg && *i != gone)
                .fold(0, |a, (_, (_, b))| a | b)
        };
        assert!(!running(some, false), "bit {gone} off");
    }
}

#[test]
fn the_network_file_takes_its_two_lines_and_refuses_the_edges() {
    assert_eq!(
        network(b"Home\r\npassword1\r\n"),
        Some((&b"Home"[..], &b"password1"[..]))
    );
    assert_eq!(
        network(b"Home\npassword1"),
        Some((&b"Home"[..], &b"password1"[..]))
    );
    assert_eq!(network(b"Home\n1234567"), None, "7 characters");
    assert!(network(&[b"Home\n", &[b'a'; 63][..]].concat()).is_some());
    assert_eq!(network(&[b"Home\n", &[b'a'; 64][..]].concat()), None);
    assert_eq!(network(b"\npassword1"), None, "no name");
    assert!(network(&[&[b'n'; 32][..], b"\npassword1"].concat()).is_some());
    assert_eq!(network(&[&[b'n'; 33][..], b"\npassword1"].concat()), None);
    assert_eq!(network(b"Home"), None, "one line");
}

#[test]
fn each_network_gets_its_secret() {
    let pass = Some(&b"retropane-test"[..]);
    let (s, _) = secret(
        &bss(Protection::Open, false, false, false),
        None,
        STA,
        &mut draw(),
    )
    .unwrap();
    assert!(matches!(s, Secret::Open));
    let (s, rsn) = secret(
        &bss(Protection::Rsn, true, false, false),
        pass,
        STA,
        &mut draw(),
    )
    .unwrap();
    assert!(matches!(s, Secret::Psk(_)));
    assert_eq!(rsn, &frame::STA_RSN[..]);
    // transition mode (WPA2 and WPA3 offered): WPA3, both ways of SAE
    for h2e in [true, false] {
        let (s, rsn) = secret(
            &bss(Protection::Rsn, true, true, h2e),
            pass,
            STA,
            &mut draw(),
        )
        .unwrap();
        assert!(matches!(s, Secret::Sae(_)), "h2e {h2e}");
        assert_eq!(rsn, &frame::STA_RSN_SAE[..]);
    }
}

#[test]
fn the_psk_is_802_11s_derivation() {
    let pass = &b"retropane-test"[..];
    let (Secret::Psk(pmk), _) = secret(
        &bss(Protection::Rsn, true, false, false),
        Some(pass),
        STA,
        &mut draw(),
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!(Some(pmk), rp_crypto::wpa::psk(pass, b"Home"));
}

#[test]
fn broken_unsupported_and_unkeyed_networks_are_refused() {
    let pass = Some(&b"retropane-test"[..]);
    for p in [Protection::Wep, Protection::Wpa] {
        assert_eq!(
            secret(&bss(p, false, false, false), pass, STA, &mut draw()).err(),
            Some(Refused::Broken)
        );
    }
    assert_eq!(
        secret(
            &bss(Protection::Rsn, false, false, false),
            pass,
            STA,
            &mut draw()
        )
        .err(),
        Some(Refused::Unsupported),
        "enterprise or TKIP only"
    );
    assert_eq!(
        secret(
            &bss(Protection::Rsn, true, false, false),
            None,
            STA,
            &mut draw()
        )
        .err(),
        Some(Refused::NoPassphrase)
    );
    assert_eq!(
        secret(
            &bss(Protection::Rsn, true, false, false),
            Some(b"short\x01pass"),
            STA,
            &mut draw()
        )
        .err(),
        Some(Refused::Passphrase),
        "not printable"
    );
}

#[test]
fn wpa2_is_taken_on_a_transition_network_when_asked_for() {
    let pass = &b"retropane-test"[..];
    let (s, rsn) = secret_wpa2(&bss(Protection::Rsn, true, true, true), pass).unwrap();
    assert!(matches!(s, Secret::Psk(_)));
    assert_eq!(rsn, &frame::STA_RSN[..]);
    assert_eq!(
        secret_wpa2(&bss(Protection::Rsn, false, true, true), pass).err(),
        Some(Refused::Unsupported),
        "WPA3 only"
    );
    assert_eq!(
        secret_wpa2(&bss(Protection::Open, false, false, false), pass).err(),
        Some(Refused::Unsupported)
    );
}

/// The power sequences against docs/hw/cpld.md: every power bit set on
/// the way up, in the documented order, the reset held throughout and
/// released only after; on the way down each cleared, the reset held at
/// the end, `0x1C` last.
#[test]
fn the_power_sequences_follow_the_documented_order() {
    let sets: Vec<(usize, u16)> = POWER_UP
        .iter()
        .filter_map(|s| match *s {
            Step::Set(r, b) => Some((r, b)),
            _ => None,
        })
        .collect();
    assert_eq!(sets, POWER_BITS);
    assert_eq!(POWER_UP[0], Step::Reset(true));
    assert!(
        !POWER_UP.contains(&Step::Reset(false)),
        "released only after the settle"
    );
    let clears: Vec<(usize, u16)> = POWER_DOWN
        .iter()
        .filter_map(|s| match *s {
            Step::Clear(r, b) => Some((r, b)),
            _ => None,
        })
        .collect();
    let mut back: Vec<(usize, u16)> = POWER_BITS[1..].to_vec();
    back.reverse();
    assert_eq!(clears, back);
    assert_eq!(POWER_DOWN.last(), Some(&Step::Reset(true)));
    // simulated: every bit set after the way up, none of the four after down
    let mut shadow = [0u16; 0x20];
    for s in POWER_UP.iter().chain(POWER_DOWN.iter()) {
        match *s {
            Step::Set(r, b) => shadow[r] |= b,
            Step::Clear(r, b) => shadow[r] &= !b,
            _ => {}
        }
    }
    assert!(POWER_BITS[1..].iter().all(|&(r, b)| shadow[r] & b == 0));
    assert!(!running(|r| shadow[r], false));
    // and only with all four off may the reset be let go low
    assert!(unpowered(|r| shadow[r]));
    for (r, b) in &POWER_BITS[1..] {
        assert!(!unpowered(|k| shadow[k] | if k == *r { *b } else { 0 }));
    }
}
