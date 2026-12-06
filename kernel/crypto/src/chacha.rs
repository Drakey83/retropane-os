//! ChaCha (RFC 8439 §2.1-2.4), the stream cipher of ADR-0029's generator
//! and of Game Mode's swap file (os-build.md O4c-6c), with the number of
//! double rounds a parameter: [`ChaCha20`] is RFC 8439's, checked against
//! its vectors; [`ChaCha12`] the same code with 12 rounds (Android's
//! Adiantum, for storage on CPUs without AES instructions, chose 12: the
//! best attacks reach 7 rounds).
//!
//! Word-wise on purpose: the keystream is XORed a word at a time between
//! two word slices, so a 4 KiB page costs 64 blocks and 1,024 word XORs
//! with no byte loads (the XScale has no unaligned word loads).

/// "expand 32-byte k" (RFC 8439 §2.3).
const SIGMA: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];

/// Words a block (64 bytes).
pub const BLOCK_WORDS: usize = 16;

/// ChaCha with `ROUNDS` rounds (even), keyed by a 256-bit key and a
/// 96-bit nonce; the 32-bit block counter is each call's.
#[derive(Clone)]
pub struct ChaCha<const ROUNDS: usize> {
    key: [u32; 8],
    nonce: [u32; 3],
}

/// RFC 8439's ChaCha20.
pub type ChaCha20 = ChaCha<20>;
/// ChaCha with 12 rounds.
pub type ChaCha12 = ChaCha<12>;

#[inline(always)]
fn quarter(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

fn le_words<const N: usize>(b: &[u8]) -> [u32; N] {
    let mut w = [0u32; N];
    for (w, c) in w.iter_mut().zip(b.as_chunks::<4>().0) {
        *w = u32::from_le_bytes(*c);
    }
    w
}

impl<const ROUNDS: usize> ChaCha<ROUNDS> {
    const EVEN: () = assert!(ROUNDS > 0 && ROUNDS.is_multiple_of(2));

    /// Keyed by `key` and `nonce` (RFC 8439's byte order).
    #[must_use]
    pub fn new(key: &[u8; 32], nonce: &[u8; 12]) -> Self {
        let () = Self::EVEN;
        Self {
            key: le_words(key),
            nonce: le_words(nonce),
        }
    }

    /// Keystream block `counter` (RFC 8439 §2.3), as words.
    #[must_use]
    pub fn block(&self, counter: u32) -> [u32; 16] {
        let k = &self.key;
        let n = &self.nonce;
        let input = [
            SIGMA[0], SIGMA[1], SIGMA[2], SIGMA[3], k[0], k[1], k[2], k[3], k[4], k[5], k[6], k[7],
            counter, n[0], n[1], n[2],
        ];
        let mut s = input;
        for _ in 0..ROUNDS / 2 {
            quarter(&mut s, 0, 4, 8, 12);
            quarter(&mut s, 1, 5, 9, 13);
            quarter(&mut s, 2, 6, 10, 14);
            quarter(&mut s, 3, 7, 11, 15);
            quarter(&mut s, 0, 5, 10, 15);
            quarter(&mut s, 1, 6, 11, 12);
            quarter(&mut s, 2, 7, 8, 13);
            quarter(&mut s, 3, 4, 9, 14);
        }
        for (s, i) in s.iter_mut().zip(input) {
            *s = s.wrapping_add(i);
        }
        s
    }

    /// `dst = src ^ keystream`, the keystream from block `counter` on
    /// (word `i` of `src` meets block `counter + i / 16`'s word `i % 16`,
    /// each word little-endian as RFC 8439's bytes are). Encrypts and
    /// decrypts alike.
    ///
    /// # Panics
    /// If the lengths differ.
    pub fn xor_words(&self, counter: u32, src: &[u32], dst: &mut [u32]) {
        assert_eq!(src.len(), dst.len(), "ChaCha: src and dst differ in length");
        for (i, (s, d)) in src
            .chunks(BLOCK_WORDS)
            .zip(dst.chunks_mut(BLOCK_WORDS))
            .enumerate()
        {
            let ks = self.block(counter.wrapping_add(i as u32));
            for ((d, s), k) in d.iter_mut().zip(s).zip(ks) {
                *d = s ^ k;
            }
        }
    }

    /// The key and nonce overwritten with zeros (a key kept no longer
    /// than its use: Game Mode's swap forgets its key once the store is
    /// back).
    pub fn wipe(&mut self) {
        self.key = [0; 8];
        self.nonce = [0; 3];
        core::hint::black_box(&self.key);
    }

    /// [`Self::xor_words`] in place.
    pub fn xor_in_place(&self, counter: u32, words: &mut [u32]) {
        for (i, w) in words.chunks_mut(BLOCK_WORDS).enumerate() {
            let ks = self.block(counter.wrapping_add(i as u32));
            for (w, k) in w.iter_mut().zip(ks) {
                *w ^= k;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn words(b: &[u8]) -> Vec<u32> {
        let mut v = b.to_vec();
        v.resize(b.len().div_ceil(4) * 4, 0);
        v.as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect()
    }

    fn unhex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn key_0_31() -> [u8; 32] {
        core::array::from_fn(|i| i as u8)
    }

    /// RFC 8439 §2.3.2: the block function's test vector.
    #[test]
    fn rfc8439_block() {
        let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
        let c = ChaCha20::new(&key_0_31(), &nonce);
        let out = bytes(&c.block(1));
        assert_eq!(
            out,
            unhex(
                "10f1e7e4d13b5915500fdd1fa32071c4c7d1f4c733c068030422aa9ac3d46c4e
                 d2826446079faa0914c2d705d98b02a2b5129cd1de164eb9cbd083e8a2503c4e"
            )
        );
    }

    /// RFC 8439 §2.4.2: the cipher's test vector (the "sunscreen" text,
    /// 114 bytes, counter 1), and back.
    #[test]
    fn rfc8439_encryption() {
        let nonce = [0, 0, 0, 0, 0, 0, 0, 0x4a, 0, 0, 0, 0];
        let c = ChaCha20::new(&key_0_31(), &nonce);
        let plain = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let want = unhex(
            "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b
             f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8
             07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736
             5af90bbf74a35be6b40b8eedf2785e42874d",
        );
        let src = words(plain);
        let mut dst = vec![0; src.len()];
        c.xor_words(1, &src, &mut dst);
        assert_eq!(&bytes(&dst)[..plain.len()], &want[..]);
        let mut back = dst.clone();
        c.xor_in_place(1, &mut back);
        assert_eq!(back, src);
    }

    /// 12 rounds differ from 20 and from each other key to key; the counter
    /// moves a block a step.
    #[test]
    fn rounds_counter_and_key_each_change_the_stream() {
        let n = [7u8; 12];
        let a = ChaCha12::new(&key_0_31(), &n);
        assert_ne!(a.block(0), ChaCha20::new(&key_0_31(), &n).block(0));
        assert_ne!(a.block(0), a.block(1));
        let mut k = key_0_31();
        k[31] ^= 1;
        assert_ne!(a.block(0), ChaCha12::new(&k, &n).block(0));
        let src = [0u32; 32];
        let mut dst = [0u32; 32];
        a.xor_words(5, &src, &mut dst);
        assert_eq!(dst[..16], a.block(5));
        assert_eq!(dst[16..], a.block(6));
    }
}
