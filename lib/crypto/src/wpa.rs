//! WPA2-Personal's keys (IEEE 802.11-2020 §12.7.1): the network key from
//! the passphrase and the network's name, the pairwise keys from it and
//! the two sides' addresses and nonces, and the EAPOL-Key MIC (R569).
//!
//! Rule 0: the textbook PBKDF2 runs HMAC whole every round, four SHA-1
//! compressions a round; wpa_supplicant's generic path the same. Ours keys
//! the HMAC pads once and runs each round as two compressions from their
//! states ([`HmacSha1::of20`]): 16,384 compressions for the 4,096 rounds
//! of both blocks instead of 32,768, half the X51v's wait at a join, the
//! same answer (the IEEE's own test vectors below).

use crate::sha1::HmacSha1;

/// The network key (PSK, 32 bytes) from a passphrase of 8 to 63
/// printable characters and the network's name (SSID, 1 to 32 bytes):
/// PBKDF2-HMAC-SHA1, 4,096 rounds. `None` for a passphrase or name out of
/// the standard's range.
#[must_use]
pub fn psk(passphrase: &[u8], ssid: &[u8]) -> Option<[u8; 32]> {
    if !(8..=63).contains(&passphrase.len())
        || !passphrase.iter().all(|&c| (0x20..=0x7E).contains(&c))
        || !(1..=32).contains(&ssid.len())
    {
        return None;
    }
    let key = HmacSha1::new(passphrase);
    let (ipad, opad) = key.pads();
    let mut out = [0u8; 32];
    for (block, piece) in [1u32, 2].into_iter().zip([0usize, 20]) {
        let mut first = key.clone();
        first.update(ssid);
        first.update(&block.to_be_bytes());
        let mut u = first.finish();
        let mut t = u;
        for _ in 1..4096 {
            u = HmacSha1::of20(ipad, opad, &u);
            for (a, b) in t.iter_mut().zip(u) {
                *a ^= b;
            }
        }
        let n = (32 - piece).min(20);
        out[piece..piece + n].copy_from_slice(&t[..n]);
    }
    Some(out)
}

/// The 802.11i PRF (§12.7.1.2): `out` filled from HMAC-SHA1 of the label,
/// a zero, the data and a counter byte, 20 bytes a round.
pub fn prf(key: &[u8], label: &[u8], data: &[u8], out: &mut [u8]) {
    for (i, chunk) in out.chunks_mut(20).enumerate() {
        let mut h = HmacSha1::new(key);
        h.update(label);
        h.update(&[0]);
        h.update(data);
        h.update(&[i as u8]);
        let t = h.finish();
        chunk.copy_from_slice(&t[..chunk.len()]);
    }
}

/// The pairwise keys for CCMP (48 bytes: the EAPOL-Key confirmation key,
/// the key encryption key, the temporal key), from the network key, the
/// two addresses and the two nonces, each pair taken smaller first as the
/// standard orders them.
#[must_use]
pub fn ptk(
    pmk: &[u8; 32],
    aa: &[u8; 6],
    spa: &[u8; 6],
    anonce: &[u8; 32],
    snonce: &[u8; 32],
) -> [u8; 48] {
    let mut data = [0u8; 76];
    let (lo, hi) = if aa <= spa { (aa, spa) } else { (spa, aa) };
    data[..6].copy_from_slice(lo);
    data[6..12].copy_from_slice(hi);
    let (lo, hi) = if anonce <= snonce {
        (anonce, snonce)
    } else {
        (snonce, anonce)
    };
    data[12..44].copy_from_slice(lo);
    data[44..].copy_from_slice(hi);
    let mut out = [0u8; 48];
    prf(pmk, b"Pairwise key expansion", &data, &mut out);
    out
}

/// The EAPOL-Key frame's MIC (key descriptor version 2: HMAC-SHA1, the
/// first 16 bytes) under the confirmation key, over the frame with its MIC
/// field zeroed.
#[must_use]
pub fn mic(kck: &[u8; 16], frame: &[u8]) -> [u8; 16] {
    let t = HmacSha1::mac(kck, frame);
    let mut out = [0u8; 16];
    out.copy_from_slice(&t[..16]);
    out
}

/// IEEE 802.11's KDF-Hash-Length with SHA-256 (12.7.1.6.2): blocks of
/// HMAC(key, i || label || context || length in bits), i and the length
/// 16-bit little-endian (SAE's keys, WPA3's PTK).
pub fn kdf_sha256(key: &[u8], label: &[u8], context: &[u8], out: &mut [u8]) {
    let bits = (out.len() * 8) as u16;
    for (i, chunk) in out.chunks_mut(32).enumerate() {
        let mut h = crate::HmacSha256::new(key);
        h.update(&(i as u16 + 1).to_le_bytes());
        h.update(label);
        h.update(context);
        h.update(&bits.to_le_bytes());
        let block = h.finish();
        chunk.copy_from_slice(&block[..chunk.len()]);
    }
}

/// The pairwise keys under AKM 8 (SAE): the same 76 bytes of addresses
/// and nonces as [`ptk`], through [`kdf_sha256`] (12.7.1.3) instead of
/// the SHA-1 PRF; 48 bytes (KCK, KEK, TK for CCMP).
#[must_use]
pub fn ptk_sha256(
    pmk: &[u8; 32],
    aa: &[u8; 6],
    spa: &[u8; 6],
    anonce: &[u8; 32],
    snonce: &[u8; 32],
) -> [u8; 48] {
    let mut data = [0u8; 76];
    let (lo, hi) = if aa <= spa { (aa, spa) } else { (spa, aa) };
    data[..6].copy_from_slice(lo);
    data[6..12].copy_from_slice(hi);
    let (lo, hi) = if anonce <= snonce {
        (anonce, snonce)
    } else {
        (snonce, anonce)
    };
    data[12..44].copy_from_slice(lo);
    data[44..].copy_from_slice(hi);
    let mut out = [0u8; 48];
    kdf_sha256(pmk, b"Pairwise key expansion", &data, &mut out);
    out
}

/// The EAPOL-Key MIC under AKM 8 (key descriptor version 0): AES-128-CMAC
/// under the confirmation key over the frame with its MIC field zeroed.
#[must_use]
pub fn mic_cmac(kck: &[u8; 16], frame: &[u8]) -> [u8; 16] {
    crate::aes::cmac(&crate::aes::Aes128::new(kck), frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod vectors;

    fn unhex(s: &str) -> std::vec::Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn cmac_matches_openssl_at_every_length() {
        let k: [u8; 16] = unhex("2b7e151628aed2a6abf7158809cf4f3c")
            .try_into()
            .unwrap();
        let msg = unhex(concat!(
            "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51",
            "30c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710"
        ));
        for (n, want) in vectors::CMAC {
            assert_eq!(mic_cmac(&k, &msg[..*n]).to_vec(), unhex(want), "length {n}");
        }
        // in pieces at every split of every length: the same MAC
        let aes = crate::aes::Aes128::new(&k);
        for (n, want) in vectors::CMAC {
            for cut in 0..=*n {
                for cut2 in [cut, (cut + 17).min(*n)] {
                    let mut c = crate::aes::Cmac::new(&aes);
                    c.update(&msg[..cut]);
                    c.update(&msg[cut..cut2]);
                    c.update(&msg[cut2..*n]);
                    assert_eq!(c.finish().to_vec(), unhex(want), "{n} cut {cut} {cut2}");
                }
            }
        }
    }

    #[test]
    fn wpa3s_ptk_matches_the_kdf_written_separately() {
        for (pmk, aa, spa, an, sn, want) in vectors::PTK {
            let got = ptk_sha256(
                &unhex(pmk).try_into().unwrap(),
                &unhex(aa).try_into().unwrap(),
                &unhex(spa).try_into().unwrap(),
                &unhex(an).try_into().unwrap(),
                &unhex(sn).try_into().unwrap(),
            );
            assert_eq!(got.to_vec(), unhex(want));
        }
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn the_network_key_matches_the_ieees_test_vectors() {
        // IEEE 802.11-2020 Annex J.4.2.
        assert_eq!(
            hex(&psk(b"password", b"IEEE").unwrap()),
            "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e"
        );
        assert_eq!(
            hex(&psk(b"ThisIsAPassword", b"ThisIsASSID").unwrap()),
            "0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af"
        );
        assert_eq!(
            hex(&psk(
                b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                b"ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ"
            )
            .unwrap()),
            "becb93866bb8c3832cb777c2f559807c8c59afcb6eae734885001300a981cc62"
        );
    }

    #[test]
    fn a_passphrase_or_name_out_of_range_is_refused() {
        assert_eq!(psk(b"short", b"IEEE"), None);
        assert_eq!(psk(&[b'a'; 64], b"IEEE"), None);
        assert_eq!(psk(b"pass\nword", b"IEEE"), None);
        assert_eq!(psk(b"password", b""), None);
        assert_eq!(psk(b"password", &[b'x'; 33]), None);
    }

    #[test]
    fn the_prf_matches_the_ieees_test_vectors() {
        // IEEE 802.11-2020 Annex J.3.2, PRF-SHA1 test cases 1-3 (the
        // label, then the data "Hi There" etc.; the PRF's own vectors).
        let mut out = [0u8; 64];
        prf(&[0x0b; 20], b"prefix", b"Hi There", &mut out);
        assert_eq!(
            hex(&out),
            "bcd4c650b30b9684951829e0d75f9d54b862175ed9f00606e17d8da35402ffee\
             75df78c3d31e0f889f012120c0862beb67753e7439ae242edb8373698356cf5a"
        );
        let mut out = [0u8; 64];
        prf(
            b"Jefe",
            b"prefix",
            b"what do ya want for nothing?",
            &mut out,
        );
        assert_eq!(
            hex(&out),
            "51f4de5b33f249adf81aeb713a3c20f4fe631446fabdfa58244759ae58ef9009\
             a99abf4eac2ca5fa87e692c440eb40023e7babb206d61de7b92f41529092b8fc"
        );
    }
}
