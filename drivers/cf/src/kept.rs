//! The CF card's own write timing, as the loader measured and kept it
//! (R28, docs/research/storage-speed.md: `rplog/cfwrite.txt`, a line a
//! card), for the OS's own use of the card.
//!
//! Until 2026-12-25 the OS ran every CF card at the one timing Windows
//! Mobile gives all of them (54 bus cycles) with the CPU moving each word;
//! only the loader used what it had measured. Rule 0: Windows Mobile's
//! table suits the slowest card ever sold, Linux asks the card what it is
//! rated at. Ours uses what this card did, proven at this bus clock with a
//! margin: reads measured in the OS (`CfCard::tune`), writes from the file.

/// The loader's file.
pub const PATH: &str = "rplog/cfwrite.txt";

/// The socket timing kept for the card of identity `id` in `file`: its
/// line's second number. `None` with no line for it, or a damaged one.
#[must_use]
pub fn kept(file: &[u8], id: u32) -> Option<u32> {
    file.split(|&b| b == b'\n').find_map(|line| {
        let mut words = line.split(|&b| b == b' ');
        (hex(words.next()?)? == id).then_some(())?;
        hex(words.next()?)
    })
}

/// The timing writes may use: `kept`, each phase raised to what reads were
/// just proven at (`read`; the data phase polls the card with reads). A
/// phase over a step shorter than `read`, or longer than `whole` (the one
/// every card takes), isn't what the loader keeps: `whole` then.
#[must_use]
pub fn write(kept: Option<u32>, read: u32, whole: u32) -> u32 {
    let mut out = 0;
    for (shift, mask) in [(0, 0x7F), (7, 0x1F), (14, 0x3F)] {
        let of = |v: u32| v >> shift & mask;
        let Some(k) = kept.map(of) else { return whole };
        let t = k.max(of(read));
        if k + 1 < of(read) || t > of(whole) {
            return whole;
        }
        out |= t << shift;
    }
    out
}

fn hex(t: &[u8]) -> Option<u32> {
    let t = t.strip_prefix(b"0x").unwrap_or(t);
    if t.is_empty() || t.len() > 8 {
        return None;
    }
    t.iter()
        .try_fold(0u32, |v, &c| Some(v << 4 | char::from(c).to_digit(16)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: u32 = 0x0002_0508;

    #[test]
    fn a_cards_own_line_is_found() {
        let f = b"1234abcd 0x00014303 0x00004081 A_CARD\n00000007 0x00020508 0x00000000 B\n";
        assert_eq!(kept(f, 0x1234_ABCD), Some(0x0001_4303));
        assert_eq!(kept(f, 7), Some(WHOLE));
        assert_eq!(kept(f, 8), None);
        assert_eq!(kept(b"", 8), None);
        assert_eq!(kept(b"00000008\n", 8), None);
        assert_eq!(kept(b"00000008 zz\n", 8), None);
        assert_eq!(kept(b"00000008 0x123456789\n", 8), None);
    }

    #[test]
    fn writes_are_never_shorter_than_proven_reads_nor_longer_than_the_whole() {
        let t = |hold: u32, asst: u32, set: u32| hold << 14 | asst << 7 | set;
        let read = t(3, 3, 3);
        assert_eq!(write(Some(t(4, 5, 4)), read, WHOLE), t(4, 5, 4));
        assert_eq!(write(Some(read), read, WHOLE), read);
        assert_eq!(write(Some(t(4, 2, 4)), read, WHOLE), t(4, 3, 4), "a step");
        assert_eq!(write(Some(t(1, 5, 4)), read, WHOLE), WHOLE, "the hold");
        assert_eq!(write(Some(t(4, 1, 4)), read, WHOLE), WHOLE, "the strobe");
        assert_eq!(write(Some(t(4, 5, 0)), read, WHOLE), WHOLE, "the set-up");
        assert_eq!(write(Some(u32::MAX), read, WHOLE), WHOLE, "a damaged file");
        assert_eq!(write(None, read, WHOLE), WHOLE);
    }
}
