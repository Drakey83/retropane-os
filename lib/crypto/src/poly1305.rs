//! Poly1305 (RFC 8439 §2.5), the one-time authenticator under TLS 1.3's
//! `TLS_CHACHA20_POLY1305_SHA256` and WireGuard.
//!
//! Five 26-bit limbs, so every product fits a 64-bit sum on a 32-bit CPU
//! (the XScale's `UMULL`/`UMLAL`), no branch or table on a secret: the
//! constant-time shape of Andrew Moon's poly1305-donna-32, written here
//! from the RFC's arithmetic.

/// The tag's length.
pub const TAG: usize = 16;

/// A Poly1305 computation, fed in any pieces.
#[derive(Clone)]
pub struct Poly1305 {
    r: [u32; 5],
    s: [u32; 4],
    h: [u32; 5],
    buf: [u8; 16],
    n: usize,
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

impl Poly1305 {
    /// Keyed with the one-time 32-byte key (r, then s).
    #[must_use]
    pub fn new(key: &[u8; 32]) -> Self {
        // r clamped (§2.5.1), split into 26-bit limbs
        let r = [
            le32(&key[0..]) & 0x03ff_ffff,
            (le32(&key[3..]) >> 2) & 0x03ff_ff03,
            (le32(&key[6..]) >> 4) & 0x03ff_c0ff,
            (le32(&key[9..]) >> 6) & 0x03f0_3fff,
            (le32(&key[12..]) >> 8) & 0x000f_ffff,
        ];
        let s = [
            le32(&key[16..]),
            le32(&key[20..]),
            le32(&key[24..]),
            le32(&key[28..]),
        ];
        Self {
            r,
            s,
            h: [0; 5],
            buf: [0; 16],
            n: 0,
        }
    }

    /// One 16-byte block; `hibit` the 2^128 bit (1 << 24 in the top
    /// limb), 0 for the padded last block.
    fn block(&mut self, m: &[u8; 16], hibit: u32) {
        let [r0, r1, r2, r3, r4] = self.r.map(u64::from);
        let (s1, s2, s3, s4) = (r1 * 5, r2 * 5, r3 * 5, r4 * 5);
        let mut h = self.h.map(u64::from);
        h[0] += u64::from(le32(&m[0..]) & 0x03ff_ffff);
        h[1] += u64::from((le32(&m[3..]) >> 2) & 0x03ff_ffff);
        h[2] += u64::from((le32(&m[6..]) >> 4) & 0x03ff_ffff);
        h[3] += u64::from((le32(&m[9..]) >> 6) & 0x03ff_ffff);
        h[4] += u64::from((le32(&m[12..]) >> 8) | hibit);
        let d0 = h[0] * r0 + h[1] * s4 + h[2] * s3 + h[3] * s2 + h[4] * s1;
        let mut d1 = h[0] * r1 + h[1] * r0 + h[2] * s4 + h[3] * s3 + h[4] * s2;
        let mut d2 = h[0] * r2 + h[1] * r1 + h[2] * r0 + h[3] * s4 + h[4] * s3;
        let mut d3 = h[0] * r3 + h[1] * r2 + h[2] * r1 + h[3] * r0 + h[4] * s4;
        let mut d4 = h[0] * r4 + h[1] * r3 + h[2] * r2 + h[3] * r1 + h[4] * r0;
        let mut c = d0 >> 26;
        let mut h0 = d0 & 0x03ff_ffff;
        d1 += c;
        c = d1 >> 26;
        let h1 = d1 & 0x03ff_ffff;
        d2 += c;
        c = d2 >> 26;
        let h2 = d2 & 0x03ff_ffff;
        d3 += c;
        c = d3 >> 26;
        let h3 = d3 & 0x03ff_ffff;
        d4 += c;
        c = d4 >> 26;
        let h4 = d4 & 0x03ff_ffff;
        h0 += c * 5;
        let c = h0 >> 26;
        h0 &= 0x03ff_ffff;
        self.h = [h0 as u32, (h1 + c) as u32, h2 as u32, h3 as u32, h4 as u32];
    }

    /// More of the message.
    pub fn update(&mut self, mut data: &[u8]) {
        if self.n > 0 {
            let take = (16 - self.n).min(data.len());
            self.buf[self.n..self.n + take].copy_from_slice(&data[..take]);
            self.n += take;
            data = &data[take..];
            if self.n < 16 {
                return;
            }
            let b = self.buf;
            self.block(&b, 1 << 24);
            self.n = 0;
        }
        let (blocks, rest) = data.as_chunks::<16>();
        for b in blocks {
            self.block(b, 1 << 24);
        }
        self.buf[..rest.len()].copy_from_slice(rest);
        self.n = rest.len();
    }

    /// The tag; the state wiped.
    #[must_use]
    pub fn finish(mut self) -> [u8; TAG] {
        if self.n > 0 {
            let mut b = [0u8; 16];
            b[..self.n].copy_from_slice(&self.buf[..self.n]);
            b[self.n] = 1;
            self.block(&b, 0);
        }
        // full carry
        const M: u32 = 0x03ff_ffff;
        let [mut h0, mut h1, mut h2, mut h3, mut h4] = self.h;
        let mut c = h1 >> 26;
        h1 &= M;
        h2 += c;
        c = h2 >> 26;
        h2 &= M;
        h3 += c;
        c = h3 >> 26;
        h3 &= M;
        h4 += c;
        c = h4 >> 26;
        h4 &= M;
        h0 += c * 5;
        c = h0 >> 26;
        h0 &= M;
        h1 += c;
        // h + -p (the top limb left unmasked: its sign says h < p),
        // chosen without a branch
        let mut g0 = h0 + 5;
        c = g0 >> 26;
        g0 &= M;
        let mut g1 = h1 + c;
        c = g1 >> 26;
        g1 &= M;
        let mut g2 = h2 + c;
        c = g2 >> 26;
        g2 &= M;
        let mut g3 = h3 + c;
        c = g3 >> 26;
        g3 &= M;
        let g4 = (h4 + c).wrapping_sub(1 << 26);
        let keep_g = (g4 >> 31).wrapping_sub(1);
        let pick = |h: u32, g: u32| (h & !keep_g) | (g & keep_g);
        let h = [
            pick(h0, g0),
            pick(h1, g1),
            pick(h2, g2),
            pick(h3, g3),
            pick(h4, g4),
        ];
        // to 128 bits, plus s
        let words = [
            h[0] | (h[1] << 26),
            (h[1] >> 6) | (h[2] << 20),
            (h[2] >> 12) | (h[3] << 14),
            (h[3] >> 18) | (h[4] << 8),
        ];
        let mut tag = [0u8; TAG];
        let mut carry = 0u64;
        for ((t, w), s) in tag.as_chunks_mut::<4>().0.iter_mut().zip(words).zip(self.s) {
            let f = u64::from(w) + u64::from(s) + carry;
            *t = (f as u32).to_le_bytes();
            carry = f >> 32;
        }
        self.wipe();
        tag
    }

    fn wipe(&mut self) {
        self.r = [0; 5];
        self.s = [0; 4];
        self.h = [0; 5];
        self.buf = [0; 16];
    }

    /// The tag of `data` under `key`.
    #[must_use]
    pub fn mac(key: &[u8; 32], data: &[u8]) -> [u8; TAG] {
        let mut p = Self::new(key);
        p.update(data);
        p.finish()
    }
}
