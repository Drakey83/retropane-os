//! The radio lists with no card in: kept in RAM for the session.
//!
//! Rule 0. The lists were the card's alone, so with none in the radio said
//! no although the directory was a Wi-Fi away; a phone app keeps every
//! answer as text and asks again after a start. Here the lists' own files
//! ([`rp_player::radiodir::Writer`]'s, read by the same code) lie in one
//! room of the RAM pool, lent to the kernel until a list is asked for with
//! no card, so with a card in it costs nothing. Nothing is asked twice.

use rp_player::radiodir::{HEAD, LINE_MAX};

/// Each list's room: Popular's 500 stations, Genres' 16 groups of 120,
/// Places' 20 of 40, a search's 50. A line is 145 bytes on average (the
/// directory of 2026-12-25), so all fit; where names run long a group gets
/// its share of the room ([`fits`]) and no less than its best stations.
/// Then the first three's short first reads (R1052: 60, 12 a group, 8 a
/// place), each shown while the whole list is written.
pub const ROOMS: [usize; 7] = [
    96 * 1024,
    304 * 1024,
    128 * 1024,
    32 * 1024,
    16 * 1024,
    40 * 1024,
    12 * 1024,
];
/// All of it, whole pages.
pub const BYTES: usize = ROOMS[0] + ROOMS[1] + ROOMS[2] + ROOMS[3] + ROOMS[4] + ROOMS[5] + ROOMS[6];
const _: () = assert!(BYTES.is_multiple_of(4096));

/// Where list `slot`'s room lies.
fn at(slot: usize) -> Option<(usize, usize)> {
    let n = *ROOMS.get(slot)?;
    Some((ROOMS[..slot].iter().sum(), n))
}

/// List `slot`'s bytes from `off` into `out`: how many came.
pub fn read(room: &[u8], slot: usize, off: u32, out: &mut [u8]) -> usize {
    let Some(s) = at(slot).and_then(|(a, n)| room.get(a..a + n)) else {
        return 0;
    };
    let s = s.get(off as usize..).unwrap_or(&[]);
    let n = s.len().min(out.len());
    out[..n].copy_from_slice(&s[..n]);
    n
}

/// List `slot`'s sectors from `sector` on: `false` past its room.
pub fn write(room: &mut [u8], slot: usize, sector: u32, b: &[u8]) -> bool {
    let Some(s) = at(slot).and_then(|(a, n)| room.get_mut(a..a + n)) else {
        return false;
    };
    let from = sector as usize * 512;
    match s.get_mut(from..from + b.len()) {
        Some(o) => {
            o.copy_from_slice(b);
            true
        }
        None => false,
    }
}

/// Whether list `slot`, `lines` bytes of lines in, takes another in its
/// part `part` of `parts`: each part ends at its share of the room.
#[must_use]
pub fn fits(slot: usize, part: usize, parts: usize, lines: usize) -> bool {
    let Some((_, n)) = at(slot) else { return false };
    let parts = parts.max(1);
    let share = (n - HEAD - 512) / parts * (part.min(parts - 1) + 1);
    lines + LINE_MAX <= share
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_player::radiodir::{Head, Writer};
    use std::vec;
    use std::vec::Vec;

    /// A list of `parts` parts, `per` stations of `len` bytes each.
    fn list(room: &mut [u8], slot: usize, parts: usize, per: usize, len: usize) -> Vec<usize> {
        let mut w = Writer::new(true);
        let mut kept = vec![0; parts];
        for (p, k) in kept.iter_mut().enumerate() {
            let group = [b'A' + p as u8];
            while *k < per && fits(slot, p, parts, w.bytes()) {
                let mut l = vec![b'x'; len];
                l[len - 1] = b'\n';
                assert!(w.add(&l, &group, &mut |s, b| write(room, slot, s, b)));
                *k += 1;
            }
        }
        assert!(w.finish(9, &mut |s, b| write(room, slot, s, b)).is_some());
        kept
    }

    #[test]
    fn every_list_fits_whole_and_none_touches_another() {
        let mut room = vec![0u8; BYTES];
        let made = [
            (0, 1, 500),
            (1, 16, 120),
            (2, 20, 40),
            (3, 1, 50),
            (4, 1, 60),
            (5, 16, 12),
            (6, 6, 8),
        ];
        for (slot, parts, per) in made {
            assert_eq!(list(&mut room, slot, parts, per, 145), vec![per; parts]);
        }
        for (slot, parts, per) in made {
            let mut b = [0; HEAD];
            assert_eq!(read(&room, slot, 0, &mut b), HEAD);
            let h = Head::read(&b).unwrap();
            assert_eq!((h.total as usize, h.day), (parts * per, 9));
        }
    }

    #[test]
    fn long_names_give_every_group_its_share() {
        let mut room = vec![0u8; BYTES];
        for (slot, parts, per) in [(1, 16, 120), (2, 20, 40)] {
            let kept = list(&mut room, slot, parts, per, LINE_MAX);
            assert!(kept.iter().all(|&k| k >= 11), "{kept:?}");
        }
    }

    #[test]
    fn past_a_room_is_refused_and_no_room_is_empty() {
        let mut room = vec![0u8; BYTES];
        let last = (ROOMS[1] / 512) as u32;
        assert!(write(&mut room, 1, last - 1, &[1; 512]));
        assert!(!write(&mut room, 1, last, &[1; 512]));
        assert!(!write(&mut room, 7, 0, &[1; 512]));
        assert_eq!(read(&room, 1, last * 512, &mut [0; 8]), 0);
        assert_eq!(read(&[], 1, 0, &mut [0; 8]), 0);
        assert!(!write(&mut [], 1, 0, &[1; 512]));
    }
}
