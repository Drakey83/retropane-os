//! AES-128 (FIPS 197), CCM as WPA2's CCMP uses it (RFC 3610 with an 8-byte
//! tag and a 2-byte length; IEEE 802.11 §12.5.3), and AES key unwrap (RFC
//! 3394, the group key in the 4-way handshake's third message) (R569).
//!
//! Rule 0: the textbook fast AES is four 1 KiB T-tables (4 KiB, read at
//! key- and data-dependent places: a cache-timing leak, and 4 KiB of the
//! 64 MB device's memory for one cipher); the textbook small AES computes
//! the S-box's inverse in GF(2^8) per byte (slow, and branchy). Ours: the
//! S-box and its inverse built at compile time (`const fn`, 512 bytes, no
//! table in the source to mistype), the column mix by doubling: 512 bytes
//! that sit in the XScale's 32 KiB data cache for the whole of a frame, so
//! their reads cost the same wherever they fall. Plenty for 802.11b's
//! 11 Mbit/s (CCMP's two AES blocks per 16 bytes).

/// Multiplication by x in GF(2^8) (FIPS 197 §4.2.1).
const fn xtime(b: u8) -> u8 {
    (b << 1) ^ (((b >> 7) & 1) * 0x1B)
}

/// a x b in GF(2^8).
const fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    while b != 0 {
        if b & 1 != 0 {
            p ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    p
}

/// The S-box (FIPS 197 §5.1.1): the inverse in GF(2^8), then the affine map.
const SBOX: [u8; 256] = {
    let mut s = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        // The inverse: a^254.
        let a = i as u8;
        let mut inv = 1u8;
        let mut k = 0;
        while k < 254 {
            inv = gmul(inv, a);
            k += 1;
        }
        if a == 0 {
            inv = 0;
        }
        let x = inv;
        s[i] = x ^ x.rotate_left(1) ^ x.rotate_left(2) ^ x.rotate_left(3) ^ x.rotate_left(4) ^ 0x63;
        i += 1;
    }
    s
};

/// The inverse S-box.
const INV_SBOX: [u8; 256] = {
    let mut s = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        s[SBOX[i] as usize] = i as u8;
        i += 1;
    }
    s
};

/// AES-128 with its round keys.
#[derive(Clone)]
pub struct Aes128 {
    /// The round keys as columns (little-endian words): 176 bytes, as the
    /// byte keys were (the cipher sits in callers' stack frames).
    rkw: [[u32; 4]; 11],
}

impl Aes128 {
    /// The cipher under `key` (FIPS 197 §5.2's expansion).
    #[must_use]
    pub fn new(key: &[u8; 16]) -> Self {
        let mut rk = [[0u8; 16]; 11];
        rk[0] = *key;
        let mut rcon = 1u8;
        for r in 1..11 {
            let p = rk[r - 1];
            let mut t = [p[13], p[14], p[15], p[12]];
            for b in &mut t {
                *b = SBOX[usize::from(*b)];
            }
            t[0] ^= rcon;
            rcon = xtime(rcon);
            for c in 0..4 {
                for i in 0..4 {
                    let prev = if c == 0 { t[i] } else { rk[r][4 * (c - 1) + i] };
                    rk[r][4 * c + i] = p[4 * c + i] ^ prev;
                }
            }
        }
        let mut rkw = [[0u32; 4]; 11];
        for (w, k) in rkw.iter_mut().zip(&rk) {
            for (c, col) in w.iter_mut().zip(k.as_chunks::<4>().0) {
                *c = u32::from_le_bytes(*col);
            }
        }
        rk.iter_mut()
            .for_each(|k| *k = core::hint::black_box([0; 16]));
        Self { rkw }
    }

    /// Round key `r` as bytes.
    fn rk(&self, r: usize) -> [u8; 16] {
        let mut k = [0u8; 16];
        for (col, w) in k.as_chunks_mut::<4>().0.iter_mut().zip(self.rkw[r]) {
            *col = w.to_le_bytes();
        }
        k
    }

    /// One block encrypted in place, a column (32-bit word) at a time
    /// (R655 (6)): the S-box and ShiftRows in one gather of four bytes per
    /// column, MixColumns as four word operations (`mix`), the round key
    /// one XOR a column. The same 256-byte S-box as before, read at the
    /// same 16 places a round (so the cache argument above holds), about a
    /// fifth of the byte version's instructions: CCMP's sealing was the
    /// X51v's send ceiling (wifistart-87: 1,155 us for a 1,400-byte frame).
    pub fn encrypt(&self, b: &mut [u8; 16]) {
        let w = &self.rkw;
        let mut s = [0u32; 4];
        for ((x, col), k) in s.iter_mut().zip(b.as_chunks::<4>().0).zip(&w[0]) {
            *x = u32::from_le_bytes(*col) ^ k;
        }
        for (r, k) in w.iter().enumerate().skip(1) {
            let t = [
                sub_shift(s[0], s[1], s[2], s[3]),
                sub_shift(s[1], s[2], s[3], s[0]),
                sub_shift(s[2], s[3], s[0], s[1]),
                sub_shift(s[3], s[0], s[1], s[2]),
            ];
            for ((x, t), k) in s.iter_mut().zip(t).zip(k) {
                *x = if r < 10 { mix(t) } else { t } ^ k;
            }
        }
        for (col, x) in b.as_chunks_mut::<4>().0.iter_mut().zip(s) {
            *col = x.to_le_bytes();
        }
    }

    /// One block decrypted in place.
    pub fn decrypt(&self, b: &mut [u8; 16]) {
        xor(b, &self.rk(10));
        for r in (0..10).rev() {
            inv_shift_rows(b);
            for x in b.iter_mut() {
                *x = INV_SBOX[usize::from(*x)];
            }
            xor(b, &self.rk(r));
            if r > 0 {
                inv_mix_columns(b);
            }
        }
    }
}

impl Drop for Aes128 {
    fn drop(&mut self) {
        // The round keys don't outlive the cipher.
        for k in &mut self.rkw {
            *k = core::hint::black_box([0; 4]);
        }
    }
}

fn xor(b: &mut [u8; 16], k: &[u8; 16]) {
    for (x, y) in b.iter_mut().zip(k) {
        *x ^= y;
    }
}

/// One column after SubBytes and ShiftRows: row `i`'s byte from the
/// column `i` to the right (`a`, then `b`, `c`, `d`).
#[inline(always)]
fn sub_shift(a: u32, b: u32, c: u32, d: u32) -> u32 {
    let s = |x: u32| u32::from(SBOX[(x & 0xFF) as usize]);
    s(a) | s(b >> 8) << 8 | s(c >> 16) << 16 | s(d >> 24) << 24
}

/// MixColumns on one column (row `i` in byte `i`): `2a_i ^ 3a_{i+1} ^
/// a_{i+2} ^ a_{i+3}`, doubling all four bytes at once.
#[inline(always)]
fn mix(w: u32) -> u32 {
    let x = ((w & 0x7F7F_7F7F) << 1) ^ (((w >> 7) & 0x0101_0101) * 0x1B);
    x ^ (w ^ x).rotate_right(8) ^ w.rotate_right(16) ^ w.rotate_right(24)
}

/// The byte-at-a-time round steps: the reference the word version is
/// tested against.
#[cfg(test)]
fn shift_rows(b: &mut [u8; 16]) {
    let s = *b;
    for c in 0..4 {
        for r in 0..4 {
            b[4 * c + r] = s[4 * ((c + r) % 4) + r];
        }
    }
}

fn inv_shift_rows(b: &mut [u8; 16]) {
    let s = *b;
    for c in 0..4 {
        for r in 0..4 {
            b[4 * ((c + r) % 4) + r] = s[4 * c + r];
        }
    }
}

#[cfg(test)]
fn mix_columns(b: &mut [u8; 16]) {
    for c in b.as_chunks_mut::<4>().0 {
        let [a0, a1, a2, a3] = [c[0], c[1], c[2], c[3]];
        let all = a0 ^ a1 ^ a2 ^ a3;
        c[0] ^= all ^ xtime(a0 ^ a1);
        c[1] ^= all ^ xtime(a1 ^ a2);
        c[2] ^= all ^ xtime(a2 ^ a3);
        c[3] ^= all ^ xtime(a3 ^ a0);
    }
}

fn inv_mix_columns(b: &mut [u8; 16]) {
    for c in b.as_chunks_mut::<4>().0 {
        let [a0, a1, a2, a3] = [c[0], c[1], c[2], c[3]];
        c[0] = gmul(a0, 14) ^ gmul(a1, 11) ^ gmul(a2, 13) ^ gmul(a3, 9);
        c[1] = gmul(a0, 9) ^ gmul(a1, 14) ^ gmul(a2, 11) ^ gmul(a3, 13);
        c[2] = gmul(a0, 13) ^ gmul(a1, 9) ^ gmul(a2, 14) ^ gmul(a3, 11);
        c[3] = gmul(a0, 11) ^ gmul(a1, 13) ^ gmul(a2, 9) ^ gmul(a3, 14);
    }
}

/// CCM's tag length in CCMP (8 bytes).
pub const CCM_TAG: usize = 8;

/// CBC-MAC over CCM's first block, the associated data and the message.
fn ccm_mac(aes: &Aes128, nonce: &[u8; 13], aad: &[u8], msg: &[u8]) -> [u8; 16] {
    // B0: flags (Adata, M' = 3, L' = 1), the nonce, the length.
    let mut x = [0u8; 16];
    x[0] = 0x40 | (((CCM_TAG as u8 - 2) / 2) << 3) | 1;
    x[1..14].copy_from_slice(nonce);
    x[14..].copy_from_slice(&(msg.len() as u16).to_be_bytes());
    aes.encrypt(&mut x);
    // The associated data, its 2-byte length first, zero-padded.
    let mut first = true;
    let mut rest = aad;
    while first || !rest.is_empty() {
        let mut b = [0u8; 16];
        let off = if first {
            b[..2].copy_from_slice(&(aad.len() as u16).to_be_bytes());
            2
        } else {
            0
        };
        let k = rest.len().min(16 - off);
        b[off..off + k].copy_from_slice(&rest[..k]);
        rest = &rest[k..];
        first = false;
        xor(&mut x, &b);
        aes.encrypt(&mut x);
    }
    for c in msg.chunks(16) {
        let mut b = [0u8; 16];
        b[..c.len()].copy_from_slice(c);
        xor(&mut x, &b);
        aes.encrypt(&mut x);
    }
    x
}

/// The counter stream (block `i`) XORed into `data`.
fn ccm_ctr(aes: &Aes128, nonce: &[u8; 13], data: &mut [u8], first: u16) {
    for (i, c) in data.chunks_mut(16).enumerate() {
        let mut a = [0u8; 16];
        a[0] = 1;
        a[1..14].copy_from_slice(nonce);
        a[14..].copy_from_slice(&(first + i as u16).to_be_bytes());
        aes.encrypt(&mut a);
        for (d, s) in c.iter_mut().zip(a) {
            *d ^= s;
        }
    }
}

/// CCM-encrypts `msg` in place (at most 65,535 bytes) under `aes` and
/// `nonce`, authenticating `aad` too; the 8-byte tag returned.
#[must_use]
pub fn ccm_seal(aes: &Aes128, nonce: &[u8; 13], aad: &[u8], msg: &mut [u8]) -> [u8; CCM_TAG] {
    let mac = ccm_mac(aes, nonce, aad, msg);
    ccm_ctr(aes, nonce, msg, 1);
    let mut s0 = mac;
    let mut a0 = [0u8; 16];
    a0[0] = 1;
    a0[1..14].copy_from_slice(nonce);
    aes.encrypt(&mut a0);
    xor(&mut s0, &a0);
    let mut tag = [0u8; CCM_TAG];
    tag.copy_from_slice(&s0[..CCM_TAG]);
    tag
}

/// CCM-decrypts `msg` in place and checks `tag` (in constant time); on a
/// wrong tag the message is wiped and `false` returned (nothing of a
/// forged frame is ever handed on).
#[must_use]
pub fn ccm_open(
    aes: &Aes128,
    nonce: &[u8; 13],
    aad: &[u8],
    msg: &mut [u8],
    tag: &[u8; CCM_TAG],
) -> bool {
    ccm_ctr(aes, nonce, msg, 1);
    let mut s0 = ccm_mac(aes, nonce, aad, msg);
    let mut a0 = [0u8; 16];
    a0[0] = 1;
    a0[1..14].copy_from_slice(nonce);
    aes.encrypt(&mut a0);
    xor(&mut s0, &a0);
    if crate::ct_eq(&s0[..CCM_TAG], tag) {
        true
    } else {
        msg.fill(0);
        false
    }
}

/// AES key unwrap (RFC 3394) of `wrapped` (8n + 8 bytes, n at least 2)
/// under `kek` into `out` (8n bytes); `false` if the integrity check
/// fails or the lengths don't fit (then `out` is wiped).
#[must_use]
pub fn unwrap(kek: &[u8; 16], wrapped: &[u8], out: &mut [u8]) -> bool {
    if !wrapped.len().is_multiple_of(8) || wrapped.len() < 24 || out.len() != wrapped.len() - 8 {
        out.fill(0);
        return false;
    }
    let n = out.len() / 8;
    let aes = Aes128::new(kek);
    let mut a = [0u8; 8];
    a.copy_from_slice(&wrapped[..8]);
    out.copy_from_slice(&wrapped[8..]);
    for j in (0..6).rev() {
        for i in (1..=n).rev() {
            let t = (n * j + i) as u64;
            let mut b = [0u8; 16];
            for (x, y) in a.iter_mut().zip(t.to_be_bytes()) {
                *x ^= y;
            }
            b[..8].copy_from_slice(&a);
            b[8..].copy_from_slice(&out[8 * (i - 1)..8 * i]);
            aes.decrypt(&mut b);
            a.copy_from_slice(&b[..8]);
            out[8 * (i - 1)..8 * i].copy_from_slice(&b[8..]);
        }
    }
    if crate::ct_eq(&a, &[0xA6; 8]) {
        true
    } else {
        out.fill(0);
        false
    }
}

/// AES key wrap (RFC 3394) of `plain` (8n bytes, n at least 2) under
/// `kek` into `out` (8n + 8 bytes); `false` if the lengths don't fit.
/// An access point's side of the handshake's group key (the emulator's
/// and the tests' access points); a station only unwraps.
#[must_use]
pub fn wrap(kek: &[u8; 16], plain: &[u8], out: &mut [u8]) -> bool {
    if !plain.len().is_multiple_of(8) || plain.len() < 16 || out.len() != plain.len() + 8 {
        return false;
    }
    let n = plain.len() / 8;
    let aes = Aes128::new(kek);
    let mut a = [0xA6u8; 8];
    out[8..].copy_from_slice(plain);
    for j in 0..6 {
        for i in 1..=n {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&a);
            b[8..].copy_from_slice(&out[8 * i..8 * i + 8]);
            aes.encrypt(&mut b);
            a.copy_from_slice(&b[..8]);
            for (x, y) in a.iter_mut().zip(((n * j + i) as u64).to_be_bytes()) {
                *x ^= y;
            }
            out[8 * i..8 * i + 8].copy_from_slice(&b[8..]);
        }
    }
    out[..8].copy_from_slice(&a);
    true
}

/// A block doubled in GF(2^128) (RFC 4493 2.3's subkey step), the
/// reduction chosen by mask.
fn dbl(b: &[u8; 16]) -> [u8; 16] {
    let mut out = [0u8; 16];
    let carry = b[0] >> 7;
    for i in 0..16 {
        out[i] = (b[i] << 1) | b.get(i + 1).map_or(0, |n| n >> 7);
    }
    out[15] ^= 0x87 & carry.wrapping_neg();
    out
}

/// AES-CMAC (RFC 4493; NIST SP 800-38B) taken in pieces: WPA3's
/// EAPOL-Key MIC (AKM 8) and protected management frames' BIP, whose
/// AAD and body are fed separately with no copy. The last block is held
/// back until [`Self::finish`] (it takes the subkey); its subkey and
/// padding are chosen by the message's length (public), never its bytes.
pub struct Cmac<'k> {
    aes: &'k Aes128,
    x: [u8; 16],
    last: [u8; 16],
    n: usize,
}

impl<'k> Cmac<'k> {
    /// A MAC under `aes`'s key.
    #[must_use]
    pub fn new(aes: &'k Aes128) -> Self {
        Self {
            aes,
            x: [0; 16],
            last: [0; 16],
            n: 0,
        }
    }

    /// More of the message.
    pub fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            // a full held block with more to come: it wasn't the last
            if self.n == 16 {
                for (a, b) in self.x.iter_mut().zip(&self.last) {
                    *a ^= b;
                }
                self.aes.encrypt(&mut self.x);
                self.n = 0;
            }
            let k = (16 - self.n).min(data.len());
            self.last[self.n..self.n + k].copy_from_slice(&data[..k]);
            self.n += k;
            data = &data[k..];
        }
    }

    /// The MAC.
    #[must_use]
    pub fn finish(mut self) -> [u8; 16] {
        let mut l = [0u8; 16];
        self.aes.encrypt(&mut l);
        let k1 = dbl(&l);
        let k = if self.n == 16 {
            k1
        } else {
            self.last[self.n] = 0x80;
            self.last[self.n + 1..].fill(0);
            dbl(&k1)
        };
        for i in 0..16 {
            self.x[i] ^= self.last[i] ^ k[i];
        }
        self.aes.encrypt(&mut self.x);
        self.x
    }
}

/// AES-CMAC of one message ([`Cmac`] in one piece).
#[must_use]
pub fn cmac(aes: &Aes128, msg: &[u8]) -> [u8; 16] {
    let mut c = Cmac::new(aes);
    c.update(msg);
    c.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn a16(v: &[u8]) -> [u8; 16] {
        v.try_into().unwrap()
    }

    #[test]
    fn the_column_cipher_is_the_byte_cipher() {
        // FIPS 197's rounds byte by byte, against `encrypt`, for many keys
        let mut x = 0x2545_F491_u32;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        };
        for _ in 0..500 {
            let key: [u8; 16] = core::array::from_fn(|_| next());
            let block: [u8; 16] = core::array::from_fn(|_| next());
            let aes = Aes128::new(&key);
            let mut want = block;
            xor(&mut want, &aes.rk(0));
            for r in 1..11 {
                let k = &aes.rk(r);
                for b in &mut want {
                    *b = SBOX[usize::from(*b)];
                }
                shift_rows(&mut want);
                if r < 10 {
                    mix_columns(&mut want);
                }
                xor(&mut want, k);
            }
            let mut got = block;
            aes.encrypt(&mut got);
            assert_eq!(got, want);
            aes.decrypt(&mut got);
            assert_eq!(got, block);
        }
    }

    #[test]
    fn aes_matches_fips_197() {
        let aes = Aes128::new(&a16(&unhex("000102030405060708090a0b0c0d0e0f")));
        let mut b = a16(&unhex("00112233445566778899aabbccddeeff"));
        aes.encrypt(&mut b);
        assert_eq!(b.to_vec(), unhex("69c4e0d86a7b0430d8cdb78070b4c55a"));
        aes.decrypt(&mut b);
        assert_eq!(b.to_vec(), unhex("00112233445566778899aabbccddeeff"));
        // Appendix B's.
        let aes = Aes128::new(&a16(&unhex("2b7e151628aed2a6abf7158809cf4f3c")));
        let mut b = a16(&unhex("3243f6a8885a308d313198a2e0370734"));
        aes.encrypt(&mut b);
        assert_eq!(b.to_vec(), unhex("3925841d02dc09fbdc118597196a0b32"));
    }

    #[test]
    fn ccm_matches_rfc_3610_packet_vector_1() {
        let aes = Aes128::new(&a16(&unhex("c0c1c2c3c4c5c6c7c8c9cacbcccdcecf")));
        let nonce: [u8; 13] = unhex("00000003020100a0a1a2a3a4a5").try_into().unwrap();
        let aad = unhex("0001020304050607");
        let mut msg = unhex("08090a0b0c0d0e0f101112131415161718191a1b1c1d1e");
        let tag = ccm_seal(&aes, &nonce, &aad, &mut msg);
        assert_eq!(msg, unhex("588c979a61c663d2f066d0c2c0f989806d5f6b61dac384"));
        assert_eq!(tag.to_vec(), unhex("17e8d12cfdf926e0"));
        assert!(ccm_open(&aes, &nonce, &aad, &mut msg, &tag));
        assert_eq!(msg, unhex("08090a0b0c0d0e0f101112131415161718191a1b1c1d1e"));
        // A flipped bit anywhere: refused, and nothing handed on.
        let mut forged = unhex("588c979a61c663d2f066d0c2c0f989806d5f6b61dac385");
        assert!(!ccm_open(&aes, &nonce, &aad, &mut forged, &tag));
        assert!(forged.iter().all(|&b| b == 0));
    }

    #[test]
    fn key_unwrap_matches_rfc_3394() {
        let kek = a16(&unhex("000102030405060708090a0b0c0d0e0f"));
        let wrapped = unhex("1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5");
        let mut out = [0u8; 16];
        assert!(unwrap(&kek, &wrapped, &mut out));
        assert_eq!(out.to_vec(), unhex("00112233445566778899aabbccddeeff"));
        let mut bad = wrapped.clone();
        bad[3] ^= 1;
        assert!(!unwrap(&kek, &bad, &mut out));
        assert!(out.iter().all(|&b| b == 0));
        assert!(!unwrap(&kek, &wrapped[..16], &mut [0u8; 8]));
    }

    #[test]
    fn key_wrap_matches_rfc_3394_and_unwraps_back() {
        let kek = a16(&unhex("000102030405060708090a0b0c0d0e0f"));
        let mut w = [0u8; 24];
        assert!(wrap(
            &kek,
            &unhex("00112233445566778899aabbccddeeff"),
            &mut w
        ));
        assert_eq!(
            w.to_vec(),
            unhex("1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5")
        );
        let plain: Vec<u8> = (0..40).collect();
        let mut w = [0u8; 48];
        assert!(wrap(&kek, &plain, &mut w));
        let mut back = [0u8; 40];
        assert!(unwrap(&kek, &w, &mut back));
        assert_eq!(back.to_vec(), plain);
        assert!(!wrap(&kek, &plain[..8], &mut [0u8; 16]));
        assert!(!wrap(&kek, &plain[..20], &mut [0u8; 28]));
        assert!(!wrap(&kek, &plain[..16], &mut [0u8; 16]));
    }
}
