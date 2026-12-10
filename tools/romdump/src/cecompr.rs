//! Windows CE's ROM compression (romimage's `COMPRESSION`), as WM2003 XIP
//! images store files and module sections (read first on Dell's X50v A04
//! image, 2026-12-09).
//!
//! The stored data is a table of 3-byte little-endian offsets, then LZX
//! blocks of up to 4 KiB of output each:
//!
//! * entry 0 is the total output size; with 4 KiB blocks there are
//!   `(size - 1) / 4096 + 2` entries (2 when the size is 0);
//! * entry `i` (`i >= 1`) is where block `i - 1`'s stored bytes end; block 0
//!   starts right after the table;
//! * each block is `u32 window size in bits (16), u32 output size, 8
//!   unused bytes`, then a standard LZX stream (with its own E8 translation flag) for that
//!   block alone.

use crate::Error;
use crate::bytes::{slice, u32_at};

const BLOCK_BITS: u32 = 12;
const BLOCK_HEADER: usize = 16;

fn u24(d: &[u8], off: usize) -> Result<usize, Error> {
    let b = slice(d, off, 3)?;
    Ok(usize::from(b[0]) | usize::from(b[1]) << 8 | usize::from(b[2]) << 16)
}

/// The window from its size in bits (the block header stores 16 for 64 KiB).
fn window(bits: usize) -> Result<lzxd::WindowSize, Error> {
    use lzxd::WindowSize as W;
    Ok(match bits {
        15 => W::KB32,
        16 => W::KB64,
        17 => W::KB128,
        18 => W::KB256,
        19 => W::KB512,
        20 => W::MB1,
        21 => W::MB2,
        _ => {
            return Err(Error::Format(format!(
                "LZX window of {bits} bits not supported"
            )));
        }
    })
}

/// Decompresses `data` (one ROM-compressed file or section), producing at
/// most `max` bytes.
pub fn decompress(data: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    let size = u24(data, 0)?;
    let blocks = if size == 0 {
        2
    } else {
        ((size - 1) >> BLOCK_BITS) + 2
    };
    let mut start = blocks * 3;
    if start > data.len() {
        return Err(Error::Truncated(start));
    }
    let mut out = Vec::with_capacity(size.min(max));
    for i in 1..blocks {
        if out.len() >= max {
            break;
        }
        let end = u24(data, i * 3)?;
        if end < start + BLOCK_HEADER || end > data.len() {
            return Err(Error::Format(format!("block {i}: bad end {end:#x}")));
        }
        let win = window(u32_at(data, start)? as usize)?;
        let real = u32_at(data, start + 4)? as usize;
        if real > 1 << BLOCK_BITS {
            return Err(Error::Format(format!("block {i}: {real} bytes")));
        }
        let mut lzx = lzxd::Lzxd::new(win);
        let chunk = lzx
            .decompress_next(&data[start + BLOCK_HEADER..end], real)
            .map_err(|e| Error::Format(format!("LZX error in block {i}: {e:?}")))?;
        out.extend_from_slice(chunk);
        start = end;
    }
    out.truncate(max);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One block holding an LZX uncompressed block of "abcd": no E8 bit,
    /// type 3, size 4, padding to 16 bits, R0-R2, the bytes.
    #[test]
    fn decodes_one_block() {
        let mut lzx = vec![0x00, 0x30, 0x40, 0x00];
        for _ in 0..3 {
            lzx.extend_from_slice(&1u32.to_le_bytes());
        }
        lzx.extend_from_slice(b"abcd");
        let mut d = vec![4, 0, 0];
        let end = 6 + BLOCK_HEADER + lzx.len();
        d.extend_from_slice(&[end as u8, 0, 0]);
        d.extend_from_slice(&16u32.to_le_bytes());
        d.extend_from_slice(&4u32.to_le_bytes());
        d.extend_from_slice(&[0; 8]);
        d.extend_from_slice(&lzx);
        assert_eq!(decompress(&d, 4).unwrap(), b"abcd");
        assert_eq!(decompress(&d, 2).unwrap(), b"ab");
    }

    #[test]
    fn rejects_a_table_past_the_data() {
        // size 0x10000 -> 17 entries, 51 bytes of table, but 4 bytes given
        assert!(decompress(&[0, 0, 1, 0], 16).is_err());
    }

    #[test]
    fn rejects_an_unknown_window() {
        let mut d = vec![0u8; 6 + 16 + 4];
        d[0] = 4; // 4 bytes out, 2 entries
        d[3] = 26; // block 0 ends at 26
        d[6..10].copy_from_slice(&40u32.to_le_bytes());
        d[10..14].copy_from_slice(&4u32.to_le_bytes());
        assert!(decompress(&d, 4).is_err());
    }
}
