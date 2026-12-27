//! A small LZ77 that can start from a dictionary: a frame's draw list is
//! squeezed against the last frame's, so the commands that repeat (most
//! of them, most frames) cost a few bytes for the whole run of them.
//!
//! **Rule 0.** A frame-to-frame delta usually compares command `i` with
//! command `i` and breaks as soon as one is inserted (a row added to a
//! list shifts every command after it); a dictionary compressor (zstd's
//! dictionaries, VNC's ZRLE with its kept stream) finds a repeat wherever
//! it moved. This one is LZ4's shape (greedy, a hash of 4 bytes, no
//! entropy stage) so it is cheap on the PXA270: one pass, a 4096-entry
//! table, no multiply but the hash's.
//!
//! The stream: repeated `lit` (a varint), `lit` bytes, then, unless the
//! output is complete, `len - 4` and `distance - 1` (varints): a copy of
//! `len` bytes from `distance` back (which may reach into the dictionary,
//! and may overlap what it writes).

use crate::wire::{Out, Reader, Writer};

/// The hash table's entries.
pub const TABLE: usize = 1 << 12;
/// The shortest copy.
const MIN: usize = 4;

/// The 4 bytes at `i` hashed to a table index.
#[inline]
fn hash(b: &[u8], i: usize) -> usize {
    let v = u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    (v.wrapping_mul(0x9E37_79B1) >> 20) as usize
}

/// `buf[start..]` squeezed against `buf[..start]` (the dictionary) into
/// `out`. `buf` at most 65,535 bytes (`table` keeps positions as 16 bits,
/// plus one so 0 is empty).
pub fn compress(buf: &[u8], start: usize, table: &mut [u16; TABLE], out: &mut Writer<'_>) {
    debug_assert!(buf.len() < 0xFFFF);
    table.fill(0);
    let end = buf.len();
    // The dictionary's positions first.
    let mut i = 0;
    while i + MIN <= start {
        table[hash(buf, i)] = (i + 1) as u16;
        i += 1;
    }
    let mut lit = start;
    let mut i = start;
    while i + MIN <= end {
        let h = hash(buf, i);
        let cand = usize::from(table[h]);
        table[h] = (i + 1) as u16;
        if cand != 0 {
            let c = cand - 1;
            if buf[c..c + MIN] == buf[i..i + MIN] {
                let mut len = MIN;
                while i + len < end && buf[c + len] == buf[i + len] {
                    len += 1;
                }
                out.var((i - lit) as u32);
                out.put(&buf[lit..i]);
                out.var((len - MIN) as u32);
                out.var((i - c - 1) as u32);
                // The copy's positions too (each a cheap hash).
                let stop = (i + len).min(end.saturating_sub(MIN - 1));
                let mut k = i + 1;
                while k < stop {
                    table[hash(buf, k)] = (k + 1) as u16;
                    k += 1;
                }
                i += len;
                lit = i;
                continue;
            }
        }
        i += 1;
    }
    out.var((end - lit) as u32);
    out.put(&buf[lit..end]);
}

/// The output of [`compress`] made again: `out[..start]` holds the
/// dictionary, `out[start..end]` is written. `None` if the stream is
/// damaged (a copy from before the dictionary, past the end, or short).
pub fn decompress(src: &[u8], out: &mut [u8], start: usize, end: usize) -> Option<()> {
    let out = out.get_mut(..end)?;
    let mut r = Reader::new(src);
    let mut o = start;
    loop {
        let lit = r.var()? as usize;
        let b = r.bytes(lit)?;
        out.get_mut(o..o.checked_add(lit)?)?.copy_from_slice(b);
        o += lit;
        if o == end {
            return Some(());
        }
        let len = r.var()? as usize + MIN;
        let dist = r.var()? as usize + 1;
        let from = o.checked_sub(dist)?;
        if o + len > end {
            return None;
        }
        for k in 0..len {
            out[o + k] = out[from + k];
        }
        o += len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes with no pattern (xorshift).
    fn noise(n: usize, mut x: u32) -> Vec<u8> {
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    fn round(dict: &[u8], src: &[u8]) -> usize {
        let mut buf = dict.to_vec();
        buf.extend_from_slice(src);
        let mut table = [0u16; TABLE];
        let mut space = vec![0u8; src.len() * 2 + 16];
        let mut w = Writer::new(&mut space);
        compress(&buf, dict.len(), &mut table, &mut w);
        assert!(!w.full());
        let n = w.len();
        let mut out = dict.to_vec();
        out.resize(buf.len(), 0xAA);
        decompress(&space[..n], &mut out, dict.len(), buf.len()).unwrap();
        assert_eq!(out, buf);
        n
    }

    #[test]
    fn every_kind_of_input_comes_back_byte_for_byte() {
        round(b"", b"");
        round(b"", b"a");
        round(b"abc", b"abc");
        round(b"", b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        let noise = noise(5000, 7);
        round(b"", &noise);
        round(&noise[..2000], &noise[1000..]);
    }

    #[test]
    fn a_frame_like_the_last_costs_a_few_bytes() {
        // 6 KB of commands; the next frame the same with one changed and
        // one inserted near the start.
        let last = noise(6000, 99);
        let mut next = last.clone();
        next[3000] ^= 0x55;
        next.splice(100..100, [1, 2, 3, 4, 5, 6, 7, 8]);
        let n = round(&last, &next);
        assert!(n < 64, "{n} bytes");
        // Without the dictionary it is the noise it is.
        assert!(round(b"", &next) > 5000);
    }

    #[test]
    fn a_damaged_stream_is_refused_not_read_past() {
        let mut out = [0u8; 16];
        // A copy from before the start.
        assert_eq!(decompress(&[0, 0, 5], &mut out, 0, 8), None);
        // Short.
        assert_eq!(decompress(&[9, 1, 2], &mut out, 0, 9), None);
        // Past the end.
        assert_eq!(decompress(&[1, 7, 30, 0], &mut out, 0, 8), None);
        // Past the buffer.
        assert_eq!(decompress(&[0], &mut out, 0, 99), None);
    }
}
