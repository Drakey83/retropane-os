//! A radar's (or a program's) map in a recording ([`event::MAP`]): the
//! packed file the X51v colored it from, a piece at a time, so the video
//! needs nothing off the card.

use crate::event;

/// Whose map, by [`event::MAP`]: latitude and longitude (thousandths of a
/// degree), zoom.
pub type Of = (i32, i32, u8);

/// The most of a map a pass of the OS's loop puts in: 22 passes for the
/// largest there is by the card's measure (~180 KB), none of them long.
pub const PIECE: usize = 8 * 1024;

/// The bytes before a piece: whose, the whole map's length, the piece's
/// place in it.
#[must_use]
pub fn head(of: Of, len: usize, at: usize) -> [u8; event::MAP_HEAD] {
    let mut h = [0; event::MAP_HEAD];
    h[..4].copy_from_slice(&of.0.to_le_bytes());
    h[4..8].copy_from_slice(&of.1.to_le_bytes());
    h[8] = of.2;
    h[9..13].copy_from_slice(&(len as u32).to_le_bytes());
    h[13..].copy_from_slice(&(at as u32).to_le_bytes());
    h
}

/// The maps a recording holds whole, joined from its events' bytes.
#[cfg(feature = "alloc")]
#[derive(Debug, Default)]
pub struct Maps(alloc::vec::Vec<(Of, usize, alloc::vec::Vec<u8>)>);

#[cfg(feature = "alloc")]
impl Maps {
    /// The largest map taken (the card's own bound).
    const MOST: usize = 256 * 1024;

    /// An event's bytes: a piece that doesn't follow its map's others drops
    /// that map (its first piece starts it again).
    pub fn add(&mut self, data: &[u8]) {
        let Some((h, piece)) = data.split_at_checked(event::MAP_HEAD) else {
            return;
        };
        let word = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        let of = (word(0).cast_signed(), word(4).cast_signed(), h[8]);
        let (len, at) = (word(9) as usize, word(13) as usize);
        let k = self.0.iter().position(|m| m.0 == of);
        if let Some(k) = k
            && self.0[k].1 == len
            && self.0[k].2.len() == len
        {
            // (whole already: said again after another's)
            return;
        }
        if at == 0 {
            self.0.retain(|m| m.0 != of);
            if len <= Self::MOST && piece.len() <= len {
                self.0.push((of, len, piece.to_vec()));
            }
        } else if let Some(k) = k {
            let m = &mut self.0[k];
            if m.1 == len && m.2.len() == at && at + piece.len() <= len {
                m.2.extend_from_slice(piece);
            } else {
                self.0.remove(k);
            }
        }
    }

    /// `of`'s map, if it is here whole.
    #[must_use]
    pub fn get(&self, of: Of) -> Option<&[u8]> {
        let m = self.0.iter().find(|m| m.0 == of && m.1 == m.2.len())?;
        Some(&m.2)
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn piece(of: Of, whole: &[u8], at: usize, n: usize) -> Vec<u8> {
        let mut d = head(of, whole.len(), at).to_vec();
        d.extend(&whole[at..at + n]);
        d
    }

    #[test]
    fn a_map_in_pieces_comes_back_whole_and_a_gap_drops_it() {
        let whole: Vec<u8> = (0..250u8).collect();
        let (a, b) = ((34_684, 33_037, 7), (-1, 2, 7));
        let mut m = Maps::default();
        m.add(&piece(a, &whole, 0, 100));
        m.add(&piece(b, &whole, 0, 100));
        m.add(&piece(a, &whole, 100, 150));
        m.add(&piece(b, &whole, 200, 50));
        assert_eq!(m.get(a), Some(&whole[..]));
        assert_eq!(m.get(b), None, "a piece missing");
        m.add(&piece(b, &whole, 0, 250));
        assert_eq!(m.get(b), Some(&whole[..]));
        // again, cut short: the whole one stays
        m.add(&piece(a, &whole, 0, 10));
        assert_eq!(m.get(a), Some(&whole[..]));
        m.add(&[1, 2, 3]);
        m.add(&head((9, 9, 9), usize::MAX, 0));
        assert_eq!(m.get((9, 9, 9)), None);
    }
}
