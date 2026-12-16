//! How the speaker's ring is kept full (R801): a small part at a time, so no
//! pass of the shell's loop decodes more than a frame of the screen can
//! spare.
//!
//! The ring was eight parts, all eight decoded before the first note (187 ms
//! of one pass on the X51v, the record frozen half out of its sleeve) and one
//! of 93 ms every refill after (about 23 ms, a frame and a half, eleven times
//! a second through the song). Now 32 parts, about 6 ms each: the first
//! [`PRE`] decoded one a pass while the amplifier comes on, the rest caught up
//! [`share`] a pass with the song already sounding. The sound thread steps in
//! at [`LOW`] parts left, as before, and only back to [`SAFE`].

/// The ring's parts.
pub const PARTS: usize = 32;
/// The parts decoded before the first note.
pub const PRE: usize = 6;
/// Parts left at which the sound thread refills (the loop is away).
pub const LOW: usize = 4;
/// How many parts ahead the sound thread refills to.
pub const SAFE: usize = 12;

/// The parts decoded and not played, the engine in part `cur`, the next to
/// refill `next`.
#[must_use]
pub const fn ahead(next: usize, cur: usize) -> usize {
    PARTS - (cur + PARTS - next) % PARTS
}

/// The parts a full ring is topped up by, together: a part a pass put the
/// work in nearly every frame of the hero and more of them missed their
/// refresh (X51v, today-0109: 59.5 fps to 52.3); together, one frame in six
/// carries it.
pub const TOP_UP: usize = 4;

/// The parts the loop refills in a pass with `ahead` of them left: two while
/// a song just begun catches up, then [`TOP_UP`] at a time.
#[must_use]
pub const fn share(ahead: usize) -> usize {
    if ahead > PARTS - TOP_UP {
        0
    } else if ahead > PARTS - 2 * TOP_UP || ahead <= LOW {
        TOP_UP
    } else {
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part's length in microseconds (1,024 frames at 44.1 kHz).
    const PART_US: u64 = 23_220;

    /// The loop's passes `pass` us apart from the first note on: the fewest
    /// parts ever ahead, and how many passes until the ring was full.
    fn played(pass: u64) -> (usize, Option<usize>) {
        let (mut next, mut least, mut full) = (PRE % PARTS, PARTS, None);
        for k in 1..2_000u64 {
            let cur = (k * pass / PART_US) as usize % PARTS;
            let had = ahead(next, cur);
            least = least.min(had);
            let mut n = share(had);
            while next != cur && n > 0 {
                next = (next + 1) % PARTS;
                n -= 1;
            }
            if next == cur && full.is_none() {
                full = Some(k as usize);
            }
        }
        (least, full)
    }

    #[test]
    fn a_song_starts_short_and_is_never_near_dry() {
        for pass in [4_000, 16_600, 25_000, 33_000, 40_000] {
            let (least, full) = played(pass);
            assert!(least >= LOW, "{pass} us a pass: {least} left");
            assert!(full.is_some_and(|k| k < 200), "{pass} us a pass: {full:?}");
        }
    }

    #[test]
    fn ahead_counts_from_the_engine_s_part() {
        assert_eq!(ahead(PRE, 0), PRE);
        assert_eq!(ahead(0, 0), PARTS, "full");
        assert_eq!(ahead(1, 0), 1);
        assert_eq!(ahead(0, PARTS - 1), 1);
        assert_eq!(ahead(5, 6), PARTS - 1);
    }
}
