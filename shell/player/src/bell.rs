//! A reminder's chime on the speaker (R819): mixed into the speaker's ring a
//! few parts ahead of the engine, over silence or over the song playing.
//!
//! Windows Mobile plays a wave file through a mixer that wakes for every
//! buffer. Ours was one call that held the shell's loop for the whole chime,
//! and it gave up when the engine had not left half the ring in 200 ms: since
//! the ring grew to 743 ms for the music, half of it is 372, so every chime
//! stopped a fifth of a second in (X51v, today-0122), and none could start
//! while a song had the ring. Now the notes are added where they will be
//! heard, [`SHARE`] parts a look, by the loop or the sound thread, whichever
//! looks first: nothing waits, a song plays on under it, and the loop may be
//! away half a second.

use crate::speaker::{PARTS, ahead};
use crate::tune::Tune;
use rp_audio::chime::{Chime, Note};

/// Parts between the engine and the first note over a song (93 ms: past any
/// part being read while it is mixed).
const LEAD: usize = 4;
/// How far ahead of the engine it is mixed (parts): half a second and more
/// of either looker being late.
const FAR: usize = 28;
/// Parts mixed a look (93 ms of sound).
const SHARE: usize = 4;
/// Parts mixed before the engine starts on a ring of its own.
const PRE: usize = 12;

/// What sounds: a reminder's notes, or the OS's own sound as it starts and
/// as it stops (R860).
// (one sounds at a time, kept in place: there is no heap to box it on)
#[allow(clippy::large_enum_variant)]
pub enum Voice {
    /// Notes, and their frames still to come.
    Chime(rp_audio::chime::Sound, u32),
    /// The OS's own, on its way ([`Tune::play`]).
    Tune(&'static mut Tune),
}

impl Voice {
    /// `notes` at `rate` frames a second and amplitude `level`.
    #[must_use]
    pub fn notes(notes: &[Note], rate: u32, level: u16) -> Self {
        let chime = Chime::new(notes, rate, level);
        let n = chime.frames();
        Self::Chime(chime, n)
    }

    /// Its frames still to come.
    #[must_use]
    pub const fn left(&self) -> u32 {
        match self {
            Self::Chime(_, n) => *n,
            Self::Tune(t) => t.left(),
        }
    }

    /// Whether it is the OS's own sound.
    #[must_use]
    pub const fn is_tune(&self) -> bool {
        matches!(self, Self::Tune(_))
    }

    /// The OS's own sound's player back, to sound again.
    #[must_use]
    pub fn into_tune(self) -> Option<&'static mut Tune> {
        match self {
            Self::Tune(t) => Some(t),
            Self::Chime(..) => None,
        }
    }
}

impl Iterator for Voice {
    type Item = [i16; 2];

    fn next(&mut self) -> Option<[i16; 2]> {
        match self {
            Self::Chime(c, n) => {
                let v = c.next()? as i16;
                *n = n.saturating_sub(1);
                Some([v; 2])
            }
            Self::Tune(t) => t.next(),
        }
    }
}

/// A chime on its way through the speaker's ring.
pub struct Bell {
    voice: Voice,
    /// The part it is mixed into next.
    at: usize,
    /// On a ring of its own: the next part to silence behind the engine.
    /// `None`: not sounding, or over a song.
    own: Option<usize>,
    /// What the song under it has had taken off (dB): off its notes too,
    /// so it is as loud over any setting.
    pub taken: u8,
    /// Over a song: its place in the song's ring is known.
    over: bool,
    /// It has sounded, every note.
    sounded: bool,
}

impl Bell {
    /// `voice`, not sounding yet.
    #[must_use]
    pub const fn new(voice: Voice) -> Self {
        Self {
            voice,
            at: 0,
            own: None,
            taken: 0,
            over: false,
            sounded: false,
        }
    }

    /// What sounds.
    #[must_use]
    pub const fn voice(&self) -> &Voice {
        &self.voice
    }

    /// What sounded, back.
    #[must_use]
    pub fn into_voice(self) -> Voice {
        self.voice
    }

    /// Whether it has the ring for itself, the engine running.
    #[must_use]
    pub const fn alone(&self) -> bool {
        self.own.is_some()
    }

    /// Whether it is mixed into a song's ring.
    #[must_use]
    pub const fn over(&self) -> bool {
        self.over
    }

    /// Readied for a ring of its own: silence, then its first notes (the
    /// OS's own sound's a share a call). `true` once the engine may start ([`Self::started`]).
    pub fn ready(&mut self, ring: &mut [u8]) -> bool {
        self.over = false;
        if self.at == 0 {
            ring.fill(0);
        }
        // (a chime's notes cost next to nothing: all at once, or three passes
        // of the loop were 50 ms of silence before it, 2026-12-28)
        let share = if self.voice.is_tune() { SHARE } else { PRE };
        for _ in 0..share {
            if self.at < PRE {
                self.mix(ring);
            }
        }
        self.at >= PRE
    }

    /// The engine runs on the ring [`Self::ready`] made.
    pub const fn started(&mut self) {
        self.own = Some(0);
    }

    /// The ring taken by a song or let go: what is left of it goes on there.
    pub const fn let_go(&mut self) {
        (self.own, self.over, self.at) = (None, false, 0);
    }

    /// A look, the engine in part `cur`: the notes due mixed, each part
    /// touched given to `done`. `song` is the part the song fills next
    /// (`None`: the ring is the bell's own). `false`: it has sounded.
    pub fn look(
        &mut self,
        ring: &mut [u8],
        cur: usize,
        song: Option<usize>,
        mut done: impl FnMut(&[u8]),
    ) -> bool {
        if self.sounded {
            return false;
        }
        let len = ring.len() / PARTS;
        let full = match (song, self.own.as_mut()) {
            (Some(next), _) => next,
            (None, Some(next)) => {
                while *next != cur {
                    let part = &mut ring[*next * len..(*next + 1) * len];
                    part.fill(0);
                    done(part);
                    *next = (*next + 1) % PARTS;
                }
                cur
            }
            (None, None) => return false,
        };
        let filled = ahead(full, cur);
        let passed = ahead(self.at, cur) > FAR;
        if self.voice.left() == 0 && (self.over || self.own.is_some()) && passed {
            self.sounded = true;
            return false;
        }
        if passed || (song.is_some() && !self.over) {
            // (not begun here, or the engine went by while nobody looked)
            if filled <= LEAD {
                return true;
            }
            (self.at, self.over) = ((cur + LEAD) % PARTS, song.is_some());
        }
        // (an MP3's part is ~2 ms of decoding, a chime's a few us: once well
        // ahead, one a look, so nothing that moves waits for four)
        let share = if self.voice.is_tune() && ahead(self.at, cur) >= PRE {
            1
        } else {
            SHARE
        };
        for _ in 0..share {
            let to = ahead(self.at, cur);
            if self.voice.left() == 0 || to >= FAR || to >= filled {
                break;
            }
            let k = self.at;
            self.mix(ring);
            done(&ring[k * len..(k + 1) * len]);
        }
        true
    }

    /// The next frames added to part `at`.
    fn mix(&mut self, ring: &mut [u8]) {
        let len = ring.len() / PARTS;
        let part = &mut ring[self.at * len..(self.at + 1) * len];
        for f in part.as_chunks_mut::<4>().0 {
            let Some([l, r]) = self.voice.next() else {
                break;
            };
            // (what the headphones' boost has off the song, off this too)
            let mut v = [(u32::from(l as u16) | u32::from(r as u16) << 16).to_le_bytes()];
            rp_audio::phones::take(&mut v, 0, self.taken);
            let [l0, l1, r0, r1] = v[0];
            let (l, r) = (i16::from_le_bytes([l0, l1]), i16::from_le_bytes([r0, r1]));
            let [a, b, c, d] = *f;
            let [a, b] = i16::from_le_bytes([a, b]).saturating_add(l).to_le_bytes();
            let [c, d] = i16::from_le_bytes([c, d]).saturating_add(r).to_le_bytes();
            *f = [a, b, c, d];
        }
        self.at = (self.at + 1) % PARTS;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_audio::chime::TONES;
    use std::vec::Vec;

    /// The X51v's ring and one part of it.
    const RING: usize = 131_072;
    const PART: usize = RING / PARTS;

    fn left_of(b: &[u8]) -> Vec<i16> {
        b.as_chunks::<4>()
            .0
            .iter()
            .map(|f| i16::from_le_bytes([f[0], f[1]]))
            .collect()
    }

    fn wanted(tone: usize) -> Vec<i16> {
        rp_audio::chime::Sound::new(&TONES[tone], 44_100, 9_000)
            .map(|v| v as i16)
            .collect()
    }

    /// The engine playing part after part, a look every `every` parts.
    /// `song`: the level a song plays at, kept full ahead.
    fn played(tone: usize, every: usize, song: Option<i16>) -> Vec<i16> {
        let mut ring = std::vec![0u8; RING];
        let mut b = Bell::new(Voice::notes(&TONES[tone], 44_100, 9_000));
        let song_part = |p: &mut [u8], v: i16| {
            for f in p.as_chunks_mut::<2>().0 {
                f.copy_from_slice(&v.to_le_bytes());
            }
        };
        let mut next = 0;
        match song {
            Some(v) => song_part(&mut ring, v),
            None => {
                while !b.ready(&mut ring) {}
                b.started();
            }
        }
        let mut heard = Vec::new();
        for k in 0..400usize {
            let cur = k % PARTS;
            if k % every == 0 {
                if let Some(v) = song {
                    while next != cur {
                        song_part(&mut ring[next * PART..(next + 1) * PART], v);
                        next = (next + 1) % PARTS;
                    }
                }
                if !b.look(&mut ring, cur, song.map(|_| next), |_| {}) {
                    return heard;
                }
            }
            heard.extend(left_of(&ring[cur * PART..(cur + 1) * PART]));
        }
        panic!("it never ended");
    }

    #[test]
    fn every_tone_is_heard_whole_and_once_on_a_ring_of_its_own() {
        for tone in 0..TONES.len() {
            // a look every part, and the looker away a third of a second
            for every in [1, 3] {
                let (heard, want) = (played(tone, every, None), wanted(tone));
                assert!(heard.len() >= want.len(), "tone {tone}, every {every}");
                assert!(
                    heard[..want.len()] == want[..],
                    "tone {tone}, every {every}"
                );
                assert!(heard[want.len()..].iter().all(|&v| v == 0), "tone {tone}");
            }
        }
    }

    #[test]
    fn over_a_song_it_is_added_and_the_song_plays_on() {
        for tone in 0..TONES.len() {
            let want = wanted(tone);
            let heard = played(tone, 1, Some(1_000));
            let from = LEAD * PART / 4;
            assert!(heard[..from].iter().all(|&v| v == 1_000));
            for (h, w) in heard[from..].iter().zip(&want) {
                assert_eq!(*h, w + 1_000);
            }
            assert!(heard[from + want.len()..].iter().all(|&v| v == 1_000));
        }
    }

    #[test]
    fn a_loud_song_never_wraps_it() {
        let heard = played(0, 1, Some(i16::MAX - 10));
        assert!(heard.iter().all(|&v| v > 0));
    }

    /// The looker away longer than the ring holds: what is left goes on from
    /// where the engine is, nothing is heard twice on a ring of its own.
    #[test]
    fn a_long_absence_only_delays_the_rest() {
        let heard = played(1, 20, None);
        let sounded = heard.iter().filter(|&&v| v != 0).count();
        let want = wanted(1).iter().filter(|&&v| v != 0).count();
        assert!(sounded <= want + PART, "{sounded} of {want}");
    }

    /// A chime's first notes are made in one call: no pass of the loop is
    /// silence before it.
    #[test]
    fn a_chime_is_ready_at_once() {
        let mut ring = std::vec![0u8; RING];
        for t in &TONES {
            let mut b = Bell::new(Voice::notes(t, 44_100, 9_000));
            assert!(b.ready(&mut ring));
        }
    }

    /// The OS's own sound (R860), a look a part: whole, in stereo, once; its
    /// player comes back.
    #[test]
    fn the_os_s_own_sound_is_heard_whole() {
        use crate::tune::{ROOM, STOP, Tune};
        let make = || {
            let t = Tune::give(std::vec![0u8; ROOM].leak()).unwrap();
            t.play(STOP, 32_768);
            t
        };
        let want: Vec<[i16; 2]> = make().collect();
        let mut ring = std::vec![0u8; RING];
        let mut b = Bell::new(Voice::Tune(make()));
        while !b.ready(&mut ring) {}
        b.started();
        let mut heard: Vec<[i16; 2]> = Vec::new();
        for k in 0.. {
            let cur = k % PARTS;
            if !b.look(&mut ring, cur, None, |_| {}) {
                break;
            }
            heard.extend(
                ring[cur * PART..(cur + 1) * PART]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|f| {
                        [
                            i16::from_le_bytes([f[0], f[1]]),
                            i16::from_le_bytes([f[2], f[3]]),
                        ]
                    }),
            );
        }
        assert!(heard[..want.len()] == want[..]);
        assert!(heard[want.len()..].iter().all(|f| *f == [0; 2]));
        assert!(b.into_voice().into_tune().is_some());
    }
}
