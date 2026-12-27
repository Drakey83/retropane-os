//! SHA-1 (FIPS 180-4) and HMAC-SHA1 (RFC 2104), for WPA2-Personal only:
//! its key from the passphrase (PBKDF2-HMAC-SHA1), its key hierarchy (the
//! 802.11i PRF) and its EAPOL-Key MIC are all HMAC-SHA1 by the standard
//! (R569). Never for anything new: SHA-1 is broken for collisions, which
//! none of those uses rely on (HMAC's security rests on the compression
//! function as a PRF).

/// SHA-1's initial state (FIPS 180-4 §5.3.1).
const H0: [u32; 5] = [
    0x6745_2301,
    0xEFCD_AB89,
    0x98BA_DCFE,
    0x1032_5476,
    0xC3D2_E1F0,
];

/// One 64-byte block into `state` (FIPS 180-4 §6.1.2), the schedule kept in
/// 16 words rolling (no 80-word array).
fn compress(state: &mut [u32; 5], block: &[u8; 64]) {
    let mut w = [0u32; 16];
    for (i, c) in block.as_chunks::<4>().0.iter().enumerate() {
        w[i] = u32::from_be_bytes(*c);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *state;
    for t in 0..80 {
        if t >= 16 {
            let x = w[(t + 13) & 15] ^ w[(t + 8) & 15] ^ w[(t + 2) & 15] ^ w[t & 15];
            w[t & 15] = x.rotate_left(1);
        }
        let (f, k) = match t {
            0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
            20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
            40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
            _ => (b ^ c ^ d, 0xCA62_C1D6),
        };
        let tmp = a
            .rotate_left(5)
            .wrapping_add(f)
            .wrapping_add(e)
            .wrapping_add(k)
            .wrapping_add(w[t & 15]);
        e = d;
        d = c;
        c = b.rotate_left(30);
        b = a;
        a = tmp;
    }
    for (s, v) in state.iter_mut().zip([a, b, c, d, e]) {
        *s = s.wrapping_add(v);
    }
}

/// A SHA-1 computation fed in pieces.
#[derive(Clone)]
pub struct Sha1 {
    state: [u32; 5],
    buf: [u8; 64],
    used: usize,
    len: u64,
}

impl Default for Sha1 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha1 {
    /// A fresh computation.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: H0,
            buf: [0; 64],
            used: 0,
            len: 0,
        }
    }

    /// The digest of `data` in one call.
    #[must_use]
    pub fn digest(data: &[u8]) -> [u8; 20] {
        let mut h = Self::new();
        h.update(data);
        h.finish()
    }

    /// Adds `data`.
    pub fn update(&mut self, mut data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u64);
        if self.used > 0 {
            let k = (64 - self.used).min(data.len());
            self.buf[self.used..self.used + k].copy_from_slice(&data[..k]);
            self.used += k;
            data = &data[k..];
            if self.used < 64 {
                return;
            }
            let b = self.buf;
            compress(&mut self.state, &b);
            self.used = 0;
        }
        let (blocks, rest) = data.as_chunks::<64>();
        for b in blocks {
            compress(&mut self.state, b);
        }
        self.buf[..rest.len()].copy_from_slice(rest);
        self.used = rest.len();
    }

    /// The digest.
    #[must_use]
    pub fn finish(mut self) -> [u8; 20] {
        let bits = self.len.wrapping_mul(8);
        let mut pad = [0u8; 72];
        pad[0] = 0x80;
        let k = if self.used < 56 {
            56 - self.used
        } else {
            120 - self.used
        };
        self.len = 0;
        let len = self.len;
        self.update(&pad[..k]);
        self.len = len;
        self.update(&bits.to_be_bytes());
        let mut out = [0u8; 20];
        for (o, s) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            o.copy_from_slice(&s.to_be_bytes());
        }
        out
    }

    /// The state after whole blocks only (the HMAC pads' precomputed
    /// halves): `None` while a part block waits.
    fn midstate(&self) -> Option<[u32; 5]> {
        (self.used == 0).then_some(self.state)
    }
}

/// HMAC-SHA1 (RFC 2104).
#[derive(Clone)]
pub struct HmacSha1 {
    inner: Sha1,
    outer: Sha1,
}

impl HmacSha1 {
    /// A computation keyed with `key` (hashed first when longer than a
    /// block).
    #[must_use]
    pub fn new(key: &[u8]) -> Self {
        let mut k = [0u8; 64];
        if key.len() > 64 {
            k[..20].copy_from_slice(&Sha1::digest(key));
        } else {
            k[..key.len()].copy_from_slice(key);
        }
        let mut ipad = [0x36u8; 64];
        let mut opad = [0x5cu8; 64];
        for i in 0..64 {
            ipad[i] ^= k[i];
            opad[i] ^= k[i];
        }
        let mut inner = Sha1::new();
        inner.update(&ipad);
        let mut outer = Sha1::new();
        outer.update(&opad);
        Self { inner, outer }
    }

    /// The tag of `data` under `key` in one call.
    #[must_use]
    pub fn mac(key: &[u8], data: &[u8]) -> [u8; 20] {
        let mut h = Self::new(key);
        h.update(data);
        h.finish()
    }

    /// Adds `data`.
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    /// The tag.
    #[must_use]
    pub fn finish(self) -> [u8; 20] {
        let mut outer = self.outer;
        outer.update(&self.inner.finish());
        outer.finish()
    }

    /// One HMAC of a 20-byte message from the keyed pads' states, two
    /// compressions in all (PBKDF2's inner loop; [`crate::wpa::psk`]).
    pub(crate) fn of20(inner: [u32; 5], outer: [u32; 5], msg: &[u8; 20]) -> [u8; 20] {
        // One block each: the 20 bytes, the pad, the length (64 + 20
        // bytes, 672 bits).
        let block = |state: [u32; 5], m: &[u8; 20]| {
            let mut b = [0u8; 64];
            b[..20].copy_from_slice(m);
            b[20] = 0x80;
            b[62..].copy_from_slice(&672u16.to_be_bytes());
            let mut s = state;
            compress(&mut s, &b);
            let mut out = [0u8; 20];
            for (o, w) in out.as_chunks_mut::<4>().0.iter_mut().zip(s) {
                o.copy_from_slice(&w.to_be_bytes());
            }
            out
        };
        block(outer, &block(inner, msg))
    }

    /// The keyed pads' states (whole blocks: always available).
    pub(crate) fn pads(&self) -> ([u32; 5], [u32; 5]) {
        (
            self.inner.midstate().unwrap_or(H0),
            self.outer.midstate().unwrap_or(H0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn sha1_matches_fips_180_and_rfc_3174() {
        assert_eq!(
            hex(&Sha1::digest(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&Sha1::digest(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(
            hex(&Sha1::digest(b"")),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        // A million a's, fed in odd pieces (the buffer's edges).
        let mut h = Sha1::new();
        let a = [b'a'; 997];
        let mut left = 1_000_000;
        while left > 0 {
            let k = left.min(997);
            h.update(&a[..k]);
            left -= k;
        }
        assert_eq!(hex(&h.finish()), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }

    #[test]
    fn hmac_sha1_matches_rfc_2202() {
        assert_eq!(
            hex(&HmacSha1::mac(&[0x0b; 20], b"Hi There")),
            "b617318655057264e28bc0b6fb378c8ef146be00"
        );
        assert_eq!(
            hex(&HmacSha1::mac(b"Jefe", b"what do ya want for nothing?")),
            "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"
        );
        assert_eq!(
            hex(&HmacSha1::mac(
                &[0xaa; 80],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "aa4ae5e15272d00e95705637ce8a3b55ed402112"
        );
    }

    #[test]
    fn the_two_compression_hmac_is_the_whole_one() {
        let h = HmacSha1::new(b"a key of some length");
        let (i, o) = h.pads();
        let msg = *b"twenty bytes exactly";
        assert_eq!(
            HmacSha1::of20(i, o, &msg),
            HmacSha1::mac(b"a key of some length", &msg)
        );
    }
}
