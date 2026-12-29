//! A recording's screens kept small until the video takes them (R1082:
//! every one as RGB was 1.6 to 3.5 GB for five minutes).
//!
//! Iterate: the usual cure is the replay and the encoder side by side with
//! a few screens between them, but the encoder needs every screen's time
//! first (the sound's track is laid over the whole video), so the replay
//! would run twice. Ours keeps each screen as what changed since the one
//! before: its changed rows, in LZ4 (the crate the X51v itself unpacks
//! with). The pixels come back exactly, the encoder reads them in order as
//! it always did, and one screen is held whole.

use super::{H, W};

/// A row's bytes.
const ROW: usize = W * 3;
/// Which rows changed, a bit each.
const MAP: usize = H.div_ceil(8);
/// What LZ4 takes at a time.
const BLOCK: usize = 64 * 1024;

/// The screens, each with its time (ms), in order.
pub struct Kept {
    shots: Vec<(u64, Vec<u8>)>,
    last: Vec<u8>,
    buf: Vec<u8>,
}

impl Default for Kept {
    fn default() -> Self {
        Self::new()
    }
}

impl Kept {
    /// No screens yet (the first is told apart from black).
    #[must_use]
    pub fn new() -> Self {
        Self {
            shots: Vec::new(),
            last: vec![0; W * H * 3],
            buf: vec![0; rp_lz4::max_compressed(BLOCK)],
        }
    }

    /// The screen shown at `t`: `rgb`, [`W`] x [`H`] of 3 bytes.
    pub fn push(&mut self, t: u64, rgb: &[u8]) {
        assert_eq!(rgb.len(), self.last.len(), "a whole screen");
        let mut out = vec![0u8; MAP];
        let mut rows = Vec::new();
        for (y, (new, old)) in rgb.chunks(ROW).zip(self.last.chunks_mut(ROW)).enumerate() {
            if new != &*old {
                out[y / 8] |= 1 << (y % 8);
                rows.extend_from_slice(new);
                old.copy_from_slice(new);
            }
        }
        for c in rows.chunks(BLOCK) {
            let n = rp_lz4::compress(c, &mut self.buf)
                .unwrap_or_else(|_| unreachable!("a 64 KiB block fits its bound"));
            out.extend_from_slice(&(n as u32).to_le_bytes());
            out.extend_from_slice(&self.buf[..n]);
        }
        out.shrink_to_fit();
        self.shots.push((t, out));
    }

    /// How many screens.
    #[must_use]
    pub fn len(&self) -> usize {
        self.shots.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shots.is_empty()
    }

    /// Each screen's time.
    #[must_use]
    pub fn times(&self) -> Vec<u64> {
        self.shots.iter().map(|s| s.0).collect()
    }

    /// The bytes they take.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.shots.iter().map(|s| s.1.len()).sum()
    }

    /// The screens from the first on, read forward.
    #[must_use]
    pub fn reel(&self) -> Reel<'_> {
        Reel {
            kept: self,
            next: 0,
            px: vec![0; W * H * 3],
            rows: Vec::new(),
            block: vec![0; BLOCK],
        }
    }
}

/// [`Kept`]'s screens made whole again, in order.
pub struct Reel<'a> {
    kept: &'a Kept,
    /// The screens taken in so far: `px` is the one before it.
    next: usize,
    px: Vec<u8>,
    rows: Vec<u8>,
    block: Vec<u8>,
}

impl Reel<'_> {
    /// Screen `k`, the last one asked for or any after it.
    ///
    /// # Errors
    /// One before it, or past the last.
    pub fn at(&mut self, k: usize) -> Result<&[u8], String> {
        if k + 1 < self.next || k >= self.kept.len() {
            return Err(format!("screen {k} asked for after {}", self.next));
        }
        while self.next <= k {
            self.step()?;
        }
        Ok(&self.px)
    }

    fn step(&mut self) -> Result<(), String> {
        let bad = "a kept screen doesn't unpack";
        let (map, mut b) = self.kept.shots[self.next].1.split_at(MAP);
        self.rows.clear();
        while let Some((n, rest)) = b.split_first_chunk::<4>() {
            let (src, rest) = rest
                .split_at_checked(u32::from_le_bytes(*n) as usize)
                .ok_or(bad)?;
            let got = rp_lz4::decompress(src, &mut self.block).map_err(|_| bad)?;
            self.rows.extend_from_slice(&self.block[..got]);
            b = rest;
        }
        let mut rows = self.rows.as_chunks::<ROW>().0.iter();
        for (y, row) in self.px.chunks_mut(ROW).enumerate() {
            if map[y / 8] & 1 << (y % 8) != 0 {
                row.copy_from_slice(rows.next().ok_or(bad)?);
            }
        }
        self.next += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every screen comes back exactly: one the same as the last, one row
    /// changed (the first, the last), all of them noise, back to black; a
    /// screen skipped is still taken in; none is read backwards.
    #[test]
    fn the_screens_come_back_exactly_in_order() {
        let black = vec![0u8; W * H * 3];
        let mut noise = black.clone();
        let mut x = 0x2545_F491_u32;
        for b in &mut noise {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = x as u8;
        }
        let mut first = black.clone();
        first[0] = 9;
        let mut last = first.clone();
        last[W * H * 3 - 1] = 7;
        let all = [&black, &first, &first, &last, &noise, &black, &noise];
        let mut kept = Kept::new();
        for (t, s) in all.iter().enumerate() {
            kept.push(t as u64 * 33, s);
        }
        assert_eq!((kept.len(), kept.times()[3]), (7, 99));
        let mut reel = kept.reel();
        for (k, s) in all.iter().enumerate() {
            assert!(reel.at(k).unwrap() == &s[..], "screen {k}");
            assert!(reel.at(k).unwrap() == &s[..], "screen {k} asked twice");
        }
        assert!(reel.at(2).is_err() && reel.at(7).is_err());
        let mut reel = kept.reel();
        for k in [1, 4, 6] {
            assert!(
                reel.at(k).unwrap() == &all[k][..],
                "screen {k}, some skipped"
            );
        }
        // a screen that changed one row costs that row
        assert!(kept.shots[2].1.len() == MAP && kept.shots[3].1.len() < 200);
    }
}
