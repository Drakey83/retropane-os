//! AES-128-GCM (NIST SP 800-38D), TLS 1.2's
//! `TLS_ECDHE_{ECDSA,RSA}_WITH_AES_128_GCM_SHA256` record protection
//! (R1056: radio stations whose servers speak TLS 1.2 with AES-GCM only).
//! In place, no allocation, the tag checked in constant time before a
//! byte is decrypted (a forged record is never turned into plaintext).
//!
//! Rule 0. PCs multiply in GF(2^128) with a carry-less multiply
//! instruction, and software without one usually reaches for Shoup's
//! 4-bit tables (256 bytes per key, read at data-dependent places: a cache
//! timing leak). The XScale has no such instruction, and a station's 128
//! kbit/s is about 1,000 blocks a second, so ours multiplies bit by bit
//! with masks (no table, no branch on a secret): some 2,500 cycles a
//! block, well under 1% of the CPU, and nothing to leak timing through.
//! ChaCha20-Poly1305 stays first in every hello; this is for the servers
//! that offer nothing else.

use crate::aes::Aes128;

/// The tag's length.
pub const TAG: usize = 16;
/// The nonce's length (the 96-bit IV TLS uses: 4 bytes of salt, 8 sent).
pub const NONCE: usize = 12;

/// GHASH's state under one hash key.
struct Ghash {
    h: u128,
    y: u128,
}

impl Ghash {
    fn new(aes: &Aes128) -> Self {
        let mut h = [0u8; 16];
        aes.encrypt(&mut h);
        Self {
            h: u128::from_be_bytes(h),
            y: 0,
        }
    }

    /// X times the key in GF(2^128) (SP 800-38D algorithm 1), every step
    /// by mask.
    fn mul(&self, x: u128) -> u128 {
        const R: u128 = 0xe1 << 120;
        let (mut z, mut v) = (0u128, self.h);
        for i in (0..128).rev() {
            z ^= v & 0u128.wrapping_sub((x >> i) & 1);
            v = (v >> 1) ^ (R & 0u128.wrapping_sub(v & 1));
        }
        z
    }

    /// `data` fed a block at a time, the last zero-padded.
    fn update(&mut self, data: &[u8]) {
        for c in data.chunks(16) {
            let mut b = [0u8; 16];
            b[..c.len()].copy_from_slice(c);
            self.y = self.mul(self.y ^ u128::from_be_bytes(b));
        }
    }

    /// The lengths' block fed and the hash returned.
    fn finish(mut self, aad: usize, text: usize) -> u128 {
        let lens = ((aad as u128 * 8) << 64) | (text as u128 * 8);
        self.y = self.mul(self.y ^ lens);
        self.y
    }
}

/// The counter block `n` for `nonce`.
fn counter(nonce: &[u8; NONCE], n: u32) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..NONCE].copy_from_slice(nonce);
    b[NONCE..].copy_from_slice(&n.to_be_bytes());
    b
}

/// `data` XORed with the keystream from counter 2 on.
fn ctr(aes: &Aes128, nonce: &[u8; NONCE], data: &mut [u8]) {
    for (i, c) in data.chunks_mut(16).enumerate() {
        let mut k = counter(nonce, 2 + i as u32);
        aes.encrypt(&mut k);
        for (d, k) in c.iter_mut().zip(k) {
            *d ^= k;
        }
    }
}

/// The tag over `aad` and the ciphertext `text`.
fn tag(aes: &Aes128, nonce: &[u8; NONCE], aad: &[u8], text: &[u8]) -> [u8; TAG] {
    let mut g = Ghash::new(aes);
    g.update(aad);
    g.update(text);
    let s = g.finish(aad.len(), text.len());
    let mut j0 = counter(nonce, 1);
    aes.encrypt(&mut j0);
    (s ^ u128::from_be_bytes(j0)).to_be_bytes()
}

/// Encrypts `data` in place under `aes` and `nonce`, authenticating `aad`
/// too; the tag returned.
#[must_use]
pub fn seal(aes: &Aes128, nonce: &[u8; NONCE], aad: &[u8], data: &mut [u8]) -> [u8; TAG] {
    ctr(aes, nonce, data);
    tag(aes, nonce, aad, data)
}

/// Checks `tag` (in constant time) and only then decrypts `data` in
/// place; `false` on a wrong tag, `data` left as it came.
#[must_use]
pub fn open(aes: &Aes128, nonce: &[u8; NONCE], aad: &[u8], data: &mut [u8], t: &[u8; TAG]) -> bool {
    if !crate::ct_eq(&tag(aes, nonce, aad, data), t) {
        return false;
    }
    ctr(aes, nonce, data);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// McGrew and Viega's GCM test cases 2 and 4 (the GCM specification,
    /// also SP 800-38D's validation set), and a forged byte refused.
    #[test]
    fn the_gcm_specifications_test_cases() {
        let aes = Aes128::new(&[0; 16]);
        let mut p = [0u8; 16];
        let t = seal(&aes, &[0; 12], &[], &mut p);
        assert_eq!(p.to_vec(), unhex("0388dace60b6a392f328c2b971b2fe78"));
        assert_eq!(t.to_vec(), unhex("ab6e47d42cec13bdf53a67b21257bddf"));

        let key: [u8; 16] = unhex("feffe9928665731c6d6a8f9467308308")
            .try_into()
            .unwrap();
        let aes = Aes128::new(&key);
        let nonce: [u8; 12] = unhex("cafebabefacedbaddecaf888").try_into().unwrap();
        let aad = unhex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let plain = unhex(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
             1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39",
        );
        let mut d = plain.clone();
        let t = seal(&aes, &nonce, &aad, &mut d);
        assert_eq!(
            d,
            unhex(
                "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e\
                 21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091"
            )
        );
        assert_eq!(t.to_vec(), unhex("5bc94fbc3221a5db94fae95ae7121a47"));
        let mut back = d.clone();
        assert!(open(&aes, &nonce, &aad, &mut back, &t));
        assert_eq!(back, plain);
        let mut forged = d.clone();
        forged[7] ^= 1;
        assert!(!open(&aes, &nonce, &aad, &mut forged, &t));
        assert_eq!(forged[..7], d[..7], "nothing decrypted");
    }
}
