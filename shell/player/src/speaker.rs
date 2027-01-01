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

/// The ring's frames a second, whatever the song's.
pub const RATE: u64 = 44_100;
/// The ring's parts.
pub const PARTS: usize = 32;
/// The parts decoded before the first note.
pub const PRE: usize = 6;
/// Parts left at which the sound thread refills (the loop is away).
pub const LOW: usize = 4;
/// How many parts ahead the sound thread refills to.
pub const SAFE: usize = 12;

/// How far a headset is behind what is decoded for it (ms), about. The
/// speaker's is what its ring holds ([`crate::engine::Music::speaker_at`]):
/// this stood for it too, reckoned from parts of 5.8 ms where they are
/// 23.2, so the place told ran half a second ahead of the sound and a
/// song's words with it (R1086, found 2026-12-26).
pub const BEHIND_MS: u64 = 174;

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
///
/// `opening`, an app's window on its way: none while [`SAFE`] are left, then
/// one. A full ring lasts 743 ms and an opening some 350, so the sound needs
/// nothing in it; its four parts together were a frame and a half of every
/// sixth one, and a film's sound begun again as Videos closed took two a
/// pass (R1155: 5.7 fps on the X51v, kit 20).
#[must_use]
pub const fn share(ahead: usize, opening: bool) -> usize {
    if opening && ahead > LOW {
        (ahead <= SAFE) as usize
    } else if ahead > PARTS - TOP_UP {
        0
    } else if ahead > PARTS - 2 * TOP_UP || ahead <= LOW {
        TOP_UP
    } else {
        2
    }
}

/// When the sound thread looks again, in parts, with `ahead` left: as the
/// ring comes down to [`LOW`], and not before two.
///
/// It looked every two parts, 21 times a second through every song, at a
/// ring the loop had just filled. What makes the ring shorter than it was
/// left (a song begun, a jump) wakes the thread itself.
#[must_use]
pub const fn look(ahead: usize) -> usize {
    if ahead > LOW + 2 { ahead - LOW } else { 2 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever is left, the thread is back with [`LOW`] parts to go or
    /// within its two, and a loop that has gone away for good is never heard.
    #[test]
    fn the_thread_is_back_before_the_ring_is_empty() {
        for left in 0..=PARTS {
            assert!(left < LOW + 2 || left - look(left) >= LOW, "{left}");
        }
        assert_eq!(look(PARTS), PARTS - LOW);
        assert_eq!((look(LOW), look(0)), (2, 2));
    }

    /// A part's length in microseconds (1,024 frames at 44.1 kHz).
    const PART_US: u64 = 23_220;

    /// An opening of 400 ms leaves a full ring alone from its first frame to
    /// its last, and takes two parts of one about to be topped up; a song
    /// just begun still never falls to where the sound thread has to step in.
    #[test]
    fn an_opening_decodes_nothing_a_full_ring_can_do_without() {
        for (from, most) in [(PARTS, 0), (PARTS - TOP_UP, 2), (PRE, 24)] {
            let (mut next, mut made) = (from % PARTS, 0);
            for k in 1..=50u64 {
                // passes 8 ms apart, 400 ms of them
                let cur = (k * 8_000 / PART_US) as usize % PARTS;
                let had = ahead(next, cur);
                assert!(had > LOW, "{from}: {had} left");
                let n = share(had, true);
                assert!(n <= 1);
                (next, made) = ((next + n) % PARTS, made + n);
            }
            assert!(made <= most, "{from}: {made} made");
            // the first pass after it goes on as before
            let had = ahead(next, (400_000 / PART_US) as usize);
            assert!(share(had, false) > 0);
        }
        assert_eq!(share(LOW, true), TOP_UP);
    }

    /// The loop's passes `pass` us apart from the first note on: the fewest
    /// parts ever ahead, and how many passes until the ring was full.
    fn played(pass: u64) -> (usize, Option<usize>) {
        let (mut next, mut least, mut full) = (PRE % PARTS, PARTS, None);
        for k in 1..2_000u64 {
            let cur = (k * pass / PART_US) as usize % PARTS;
            let had = ahead(next, cur);
            least = least.min(had);
            let mut n = share(had, false);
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

/// A volume's tick mixed over the song (R850): its next frames added to
/// `frames` (the I2S ring's, left then right, little-endian), clipped at
/// full scale; let go once it has ended. The speaker's codec level makes
/// the song and the tick the same loudness, so the tick is the level set.
pub fn mix_tick(tick: &mut Option<rp_audio::chime::Sound>, frames: &mut [[u8; 4]]) {
    let Some(c) = tick.as_mut() else { return };
    for f in frames {
        let Some(v) = c.next() else {
            *tick = None;
            return;
        };
        let l = i16::from_le_bytes([f[0], f[1]]).saturating_add(v as i16);
        let r = i16::from_le_bytes([f[2], f[3]]).saturating_add((v >> 16) as i16);
        f[..2].copy_from_slice(&l.to_le_bytes());
        f[2..].copy_from_slice(&r.to_le_bytes());
    }
}

/// [`mix_tick`] into interleaved stereo samples (a headset's block).
pub fn mix_tick_pcm(tick: &mut Option<rp_audio::chime::Sound>, pcm: &mut [i16]) {
    let Some(c) = tick.as_mut() else { return };
    for lr in pcm.as_chunks_mut::<2>().0 {
        let Some(v) = c.next() else {
            *tick = None;
            return;
        };
        lr[0] = lr[0].saturating_add(v as i16);
        lr[1] = lr[1].saturating_add((v >> 16) as i16);
    }
}

#[cfg(test)]
mod tick_tests {
    use super::*;
    use rp_audio::chime::{Chime, TICK};

    /// R850: over silence the tick is the tick; over a loud song it clips,
    /// never wraps; it ends and is let go, the song left as it was.
    #[test]
    fn a_tick_mixes_over_the_song_and_is_let_go_at_its_end() {
        let alone: std::vec::Vec<u32> =
            rp_audio::chime::Sound::new(&TICK, 44_100, 12_000).collect();
        let n = alone.len();
        // the tick's loudest sample, its notes added
        let peak = alone
            .iter()
            .map(|v| i32::from((*v as u16 as i16).unsigned_abs()))
            .max()
            .unwrap_or(0);
        assert_eq!(n, 44_100 * rp_audio::chime::TICK_MS as usize / 1000);
        assert!(n > 1_024, "the tick outlasts the first ring");
        let mut t = Some(Chime::new(&TICK, 44_100, 12_000));
        let mut ring = std::vec![[0u8; 4]; 1_024];
        mix_tick(&mut t, &mut ring);
        for (f, v) in ring.iter().zip(&alone) {
            assert_eq!(u32::from_le_bytes(*f), *v);
        }
        let mut loud = std::vec![[0xFF, 0x7F, 0x00, 0x80]; n];
        mix_tick(&mut t, &mut loud);
        assert!(t.is_none(), "the rest of it: ended and let go");
        for f in &loud[..n - 1_024] {
            let l = i16::from_le_bytes([f[0], f[1]]);
            let r = i16::from_le_bytes([f[2], f[3]]);
            assert!(
                i32::from(l) >= 32_767 - peak && i32::from(r) <= -32_768 + peak,
                "clipped, never wrapped"
            );
        }
        assert!(
            loud[n - 1_024..]
                .iter()
                .all(|f| *f == [0xFF, 0x7F, 0x00, 0x80])
        );
        let mut pcm = [100i16; 8];
        let mut u = Some(Chime::new(&TICK, 44_100, 12_000));
        mix_tick_pcm(&mut u, &mut pcm);
        assert_eq!(pcm[0], 100 + alone[0] as i16);
        mix_tick_pcm(&mut None, &mut pcm);
    }
}
