//! HKDF with SHA-256 (RFC 5869) and TLS 1.3's `HKDF-Expand-Label` and
//! `Derive-Secret` (RFC 8446 §7.1): the key schedule's whole toolkit, no
//! allocation (labels and contexts built in a fixed buffer).

use crate::{HmacSha256, Sha256};

/// SHA-256's output length.
pub const HASH: usize = 32;

/// `HKDF-Extract(salt, ikm)`: a pseudorandom key.
#[must_use]
pub fn extract(salt: &[u8], ikm: &[u8]) -> [u8; HASH] {
    // RFC 5869 §2.2: no salt is a string of zeros as long as the hash
    let zeros = [0u8; HASH];
    HmacSha256::mac(if salt.is_empty() { &zeros } else { salt }, ikm)
}

/// `HKDF-Expand(prk, info, out.len())` into `out` (at most 255 blocks;
/// `false` if longer).
pub fn expand(prk: &[u8; HASH], info: &[&[u8]], out: &mut [u8]) -> bool {
    if out.len() > 255 * HASH {
        return false;
    }
    let mut t = [0u8; HASH];
    let mut have = 0;
    for (i, chunk) in out.chunks_mut(HASH).enumerate() {
        let mut h = HmacSha256::new(prk);
        h.update(&t[..have]);
        for part in info {
            h.update(part);
        }
        h.update(&[i as u8 + 1]);
        t = h.finish();
        have = HASH;
        chunk.copy_from_slice(&t[..chunk.len()]);
    }
    t.fill(0);
    true
}

/// TLS 1.3's `HKDF-Expand-Label(secret, label, context, out.len())`:
/// `HkdfLabel` is the length (2 bytes), `"tls13 " + label` (1-byte
/// length), the context (1-byte length). `false` for a label or context
/// past their limits (RFC 8446: 255 bytes each, label at least 7 with the
/// prefix).
pub fn expand_label(secret: &[u8; HASH], label: &[u8], context: &[u8], out: &mut [u8]) -> bool {
    const PREFIX: &[u8] = b"tls13 ";
    if out.len() > usize::from(u16::MAX) || PREFIX.len() + label.len() > 255 || context.len() > 255
    {
        return false;
    }
    let len = (out.len() as u16).to_be_bytes();
    let label_len = [(PREFIX.len() + label.len()) as u8];
    let ctx_len = [context.len() as u8];
    expand(
        secret,
        &[&len, &label_len, PREFIX, label, &ctx_len, context],
        out,
    )
}

/// TLS 1.3's `Derive-Secret(secret, label, messages)`: the label expanded
/// over the transcript's hash `transcript` (SHA-256 of the messages).
#[must_use]
pub fn derive_secret(secret: &[u8; HASH], label: &[u8], transcript: &[u8; HASH]) -> [u8; HASH] {
    let mut out = [0u8; HASH];
    let ok = expand_label(secret, label, transcript, &mut out);
    debug_assert!(ok);
    out
}

/// The hash of no messages (`Transcript-Hash("")`), as the key schedule's
/// "derived" steps use it.
#[must_use]
pub fn empty_hash() -> [u8; HASH] {
    Sha256::digest(&[])
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{derive_secret, empty_hash, expand, expand_label, extract};
    use std::vec::Vec;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn hkdf_matches_rfc_5869_cases_1_and_3() {
        // A.1
        let prk = extract(&hex("000102030405060708090a0b0c"), &[0x0b; 22]);
        assert_eq!(
            prk.to_vec(),
            hex("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5")
        );
        let mut okm = [0u8; 42];
        assert!(expand(&prk, &[&hex("f0f1f2f3f4f5f6f7f8f9")], &mut okm));
        assert_eq!(
            okm.to_vec(),
            hex(
                "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
            )
        );
        // A.3: no salt, no info
        let prk = extract(&[], &[0x0b; 22]);
        let mut okm = [0u8; 42];
        assert!(expand(&prk, &[], &mut okm));
        assert_eq!(
            okm.to_vec(),
            hex(
                "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8"
            )
        );
        // too long refused
        assert!(!expand(&prk, &[], &mut [0u8; 255 * 32 + 1]));
    }

    #[test]
    fn the_tls_13_key_schedule_starts_as_rfc_8448_shows() {
        // RFC 8448 §3 (simple 1-RTT): the early secret from no PSK, its
        // "derived" secret, then the handshake secret from the shared key.
        let early = extract(&[], &[0u8; 32]);
        assert_eq!(
            early.to_vec(),
            hex("33ad0a1c607ec03b09e6cd9893680ce210adf300aa1f2660e1b22e10f170f92a")
        );
        let derived = derive_secret(&early, b"derived", &empty_hash());
        assert_eq!(
            derived.to_vec(),
            hex("6f2615a108c702c5678f54fc9dbab69716c076189c48250cebeac3576c3611ba")
        );
        let ecdhe = hex("8bd4054fb55b9d63fdfbacf9f04b9f0d35e6d63f537563efd46272900f89492d");
        let hs = extract(&derived, &ecdhe);
        assert_eq!(
            hs.to_vec(),
            hex("1dc826e93606aa6fdc0aadc12f741b01046aa6b99f691ed221a9f0ca043fbeac")
        );
        // the client's handshake traffic key from its secret
        let c_hs: [u8; 32] =
            hex("b3eddb126e067f35a780b3abf45e2d8f3b1a950738f52e9600746a0e27a55a21")
                .try_into()
                .unwrap();
        let mut key = [0u8; 16];
        assert!(expand_label(&c_hs, b"key", &[], &mut key));
        assert_eq!(key.to_vec(), hex("dbfaa693d1762c5b666af5d950258d01"));
        let mut iv = [0u8; 12];
        assert!(expand_label(&c_hs, b"iv", &[], &mut iv));
        assert_eq!(iv.to_vec(), hex("5bd3c71b836e0b76bb73265f"));
        // limits
        assert!(!expand_label(&c_hs, &[b'a'; 250], &[], &mut key));
        assert!(!expand_label(&c_hs, b"key", &[0; 256], &mut key));
    }
}
