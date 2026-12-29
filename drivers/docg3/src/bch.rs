//! The chip's error correction: a BCH code over GF(2^14) that finds up to
//! four wrong bits in a page's 520 bytes and its own 7. The chip itself
//! works out the remainder while a page is read; this finds the bits.
//!
//! The code (docs/hw/flash.md): x^14 + x^10 + x^6 + x + 1, first bit of a
//! byte its lowest, first bit read the highest power. Rule 0: Dell's driver
//! carries tables of some kilobytes for the search; a page with an error is
//! rare, so ours works each step out and carries none.

/// The field's polynomial.
const POLY: u32 = 0x4443;
/// Bits in the field's elements.
const M: u32 = 14;
/// Wrong bits that can be found.
pub const T: usize = 4;
/// Bytes covered: a page's 512 and the first 8 spare.
pub const COVERED: usize = 520;
/// The code word's bits: the bytes covered and the 7 of the code.
const BITS: usize = (COVERED + 7) * 8;

const fn mul(a: u16, b: u16) -> u16 {
    let (mut a, mut b, mut r) = (a as u32, b, 0);
    while b != 0 {
        if b & 1 != 0 {
            r ^= a;
        }
        a <<= 1;
        if a >> M != 0 {
            a ^= POLY;
        }
        b >>= 1;
    }
    r as u16
}

const fn pow(a: u16, mut n: u32) -> u16 {
    let (mut a, mut r) = (a, 1);
    while n != 0 {
        if n & 1 != 0 {
            r = mul(r, a);
        }
        a = mul(a, a);
        n >>= 1;
    }
    r
}

const fn inverse(a: u16) -> u16 {
    pow(a, (1 << M) - 2)
}

/// The wrong bits' places from the chip's remainder: bit `p % 8` of byte
/// `p / 8`, the code's own 7 bytes after the 520. How many, and where;
/// `None` when there are more than the code can find.
#[must_use]
pub fn wrong_bits(remainder: &[u8; 7]) -> Option<(usize, [u16; T])> {
    let mut found = [0u16; T];
    if *remainder == [0; 7] {
        return Some((0, found));
    }
    // the remainder at alpha^1..alpha^8
    let mut s = [0u16; 2 * T];
    for (k, v) in s.iter_mut().enumerate() {
        let x = pow(2, k as u32 + 1);
        for byte in remainder {
            for bit in 0..8 {
                *v = mul(*v, x) ^ u16::from(byte >> bit & 1);
            }
        }
    }
    let (locator, n) = locate(&s)?;
    // each place tried: a root at alpha^-power is a wrong bit
    let step = [1, 2, 3, 4].map(|k| inverse(pow(2, k)));
    let mut term = [locator[1], locator[2], locator[3], locator[4]];
    let mut have = 0;
    for power in 0..BITS {
        if term.iter().fold(1, |a, t| a ^ t) == 0 {
            *found.get_mut(have)? = (BITS - 1 - power) as u16;
            have += 1;
        }
        for (t, k) in term.iter_mut().zip(step) {
            *t = mul(*t, k);
        }
    }
    (have == n).then_some((n, found))
}

/// The error locator from the syndromes (Berlekamp and Massey's way), and
/// its degree: how many bits are wrong.
fn locate(s: &[u16; 2 * T]) -> Option<([u16; T + 1], usize)> {
    let mut c = [0u16; 2 * T + 1];
    let mut b = [0u16; 2 * T + 1];
    (c[0], b[0]) = (1, 1);
    let (mut l, mut m, mut d0) = (0, 1, 1u16);
    for n in 0..2 * T {
        let d = (1..=l).fold(s[n], |d, i| d ^ mul(c[i], s[n - i]));
        if d == 0 {
            m += 1;
            continue;
        }
        let was = c;
        let f = mul(d, inverse(d0));
        for i in m..c.len() {
            c[i] ^= mul(f, b[i - m]);
        }
        if 2 * l <= n {
            (l, b, d0, m) = (n + 1 - l, was, d, 1);
        } else {
            m += 1;
        }
    }
    (l <= T).then_some(([c[0], c[1], c[2], c[3], c[4]], l))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The code's generator, 56 bits below its top one.
    fn generator() -> u64 {
        let mut g: u128 = 1;
        for first in [1u32, 3, 5, 7] {
            // the least polynomial with alpha^first as a root
            let mut p = vec![1u16];
            for j in 0..M {
                let root = pow(2, first << j);
                let mut q = vec![0u16; p.len() + 1];
                for (i, c) in p.iter().enumerate() {
                    q[i + 1] ^= c;
                    q[i] ^= mul(*c, root);
                }
                p = q;
            }
            let p: u128 = p.iter().enumerate().map(|(i, c)| u128::from(*c) << i).sum();
            g = (0..=M)
                .filter(|i| p >> i & 1 != 0)
                .fold(0, |a, i| a ^ g << i);
        }
        assert_eq!(g >> 56, 1);
        (g & ((1 << 56) - 1)) as u64
    }

    /// What the chip works out over `bytes`.
    pub fn code(bytes: &[u8]) -> [u8; 7] {
        let g = generator();
        let mut r = 0u64;
        for byte in bytes {
            for bit in 0..8 {
                let top = r >> 55 & 1 ^ u64::from(byte >> bit & 1);
                r = r << 1 & ((1 << 56) - 1);
                if top != 0 {
                    r ^= g;
                }
            }
        }
        let mut out = [0; 7];
        for i in 0..56 {
            out[i / 8] |= ((r >> (55 - i) & 1) as u8) << (i % 8);
        }
        out
    }

    fn remainder(right: &[u8], read: &[u8]) -> [u8; 7] {
        let (a, b) = (code(&right[..COVERED]), code(&read[..COVERED]));
        core::array::from_fn(|i| a[i] ^ right[COVERED + i] ^ b[i] ^ read[COVERED + i])
    }

    #[test]
    fn up_to_four_wrong_bits_are_found_where_they_are() {
        let right: Vec<u8> = (0..527u32)
            .map(|i| (i.wrapping_mul(0x9E37) >> 7) as u8)
            .collect();
        let mut seed = 1u32;
        for n in 0..=4usize {
            for _ in 0..12 {
                let mut at = std::collections::BTreeSet::new();
                while at.len() < n {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    at.insert((seed >> 8) as usize % BITS);
                }
                let mut read = right.clone();
                for b in &at {
                    read[b / 8] ^= 1 << (b % 8);
                }
                let (k, p) = wrong_bits(&remainder(&right, &read)).expect("within its reach");
                let mut p: Vec<usize> = p[..k].iter().map(|b| usize::from(*b)).collect();
                p.sort_unstable();
                assert_eq!(p, at.into_iter().collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn many_wrong_bits_are_never_called_right() {
        let right = [0u8; 527];
        let mut missed = 0;
        for k in 0..60usize {
            let mut read = right;
            for j in 0..6 {
                let b = (k * 71 + j * 613) % BITS;
                read[b / 8] ^= 1 << (b % 8);
            }
            match wrong_bits(&remainder(&right, &read)) {
                Some((0, _)) => panic!("six wrong bits read as none"),
                Some(_) => missed += 1,
                None => {}
            }
        }
        // a code of this size mistakes about 1 in 4! x 4 of them at worst
        assert!(missed <= 6, "{missed} of 60 mistaken for fewer");
    }
}
