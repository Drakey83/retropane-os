//! Dell's Axim update images (`ROM/<language>/Axim*_A0x*.IMG`, inside the
//! WM2003SE system updates such as R101809, read 2026-12-09) and the flat
//! ROMs they hold.
//!
//! The whole `.IMG` is XORed with a repeating 64-byte key. ROM images are
//! mostly erased or zero-padded, so at each of the 64 positions the
//! commonest byte is that position's key byte; the result starts with
//! Dell's plain header (`"Dell Axim X50v "`, the version, the language).
//! No key is kept here: it is read from the image each time.
//!
//! Inside, the ROM is flat: several XIP regions one after another, each
//! with `"ECEC"` at its offset 0x40.

const KEY_LEN: usize = 64;

/// Undoes Dell's XOR, finding the key from the image itself.
#[must_use]
pub fn unscramble(img: &[u8]) -> Vec<u8> {
    let mut counts = vec![[0u32; 256]; KEY_LEN];
    for (i, &b) in img.iter().enumerate() {
        counts[i % KEY_LEN][usize::from(b)] += 1;
    }
    let key: Vec<u8> = counts
        .iter()
        .map(|c| (0u8..=255).max_by_key(|&b| c[usize::from(b)]).unwrap_or(0))
        .collect();
    img.iter()
        .enumerate()
        .map(|(i, &b)| b ^ key[i % KEY_LEN])
        .collect()
}

/// Whether `rom` (unscrambled) starts with Dell's header.
#[must_use]
pub fn is_dell(rom: &[u8]) -> bool {
    rom.starts_with(b"Dell Axim")
}

/// The start of every XIP region in a flat ROM: offsets `o` (64-byte
/// aligned) with `"ECEC"` at `o + 0x40`.
#[must_use]
pub fn regions(rom: &[u8]) -> Vec<usize> {
    (0..rom.len().saturating_sub(0x44))
        .step_by(0x40)
        .filter(|&o| &rom[o + 0x40..o + 0x44] == b"ECEC")
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_key_from_padding_and_undoes_it() {
        let mut plain = vec![0u8; 64 * 100];
        plain[..15].copy_from_slice(b"Dell Axim X50v ");
        plain[0x1040..0x1044].copy_from_slice(b"ECEC");
        let key: Vec<u8> = (0..64u8).map(|i| i.wrapping_mul(37) ^ 0x5A).collect();
        let img: Vec<u8> = plain
            .iter()
            .enumerate()
            .map(|(i, &b)| b ^ key[i % 64])
            .collect();
        let rom = unscramble(&img);
        assert_eq!(rom, plain);
        assert!(is_dell(&rom));
        assert_eq!(regions(&rom), [0x1000]);
    }
}
