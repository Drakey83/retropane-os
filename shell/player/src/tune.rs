//! The OS's own sound as it starts and as it stops (R860: the pick Q,
//! 2026-12-25): an MP3 in the image, decoded a frame at a time as the
//! speaker's ring or the headset takes it.
//!
//! **Rule 0.** Windows Mobile and desktop Windows keep these sounds as wave
//! files and hand them to a mixer: Q's two would be 1.27 MB so. The OS's MP3
//! decoder reads them from 58,514 bytes; the other decoders are a program on
//! the card, and this sound must play with no card in, so this one decoder
//! is in the image too. Kept at 22,050 Hz (Q has nothing above 10 kHz) and
//! doubled by the mixer's own filter, its two rows of weights worked out
//! once, so a second of it costs 20 multiplies a sample and no new table.

use rp_audio::resample::{MAX_TAPS, OUT, Ratio};
use rp_mp3::{Decoder, Header};

/// The startup sound, 4.8 s.
pub static START: &[u8] = include_bytes!("../data/start.mp3");
/// The shutdown sound, 2.4 s.
pub static STOP: &[u8] = include_bytes!("../data/stop.mp3");

/// The rate both are kept at.
const RATE: u32 = 22_050;
/// Samples of one frame, a channel (MPEG-2).
const FRAME: usize = 576;
/// What the filter reads either side of a sample.
const WING: usize = 10;
/// Samples kept from the frame before.
const KEPT: usize = 2 * WING - 1;
/// The silence both begin with, skipped: the encoder's and the decoder's
/// delay (1,105 samples) and the 0.1 s before Q's first note (at 3,311 in
/// both), so the note is heard as the picture it belongs to is seen.
const DELAY: usize = 3_290;
/// Samples a channel at hand: the last ones of the frame before, a frame.
const WIN: usize = KEPT + FRAME;

/// Bytes [`Tune::give`] wants, its parts' alignments with them (the
/// decoder's 22 KB the most of it).
pub const ROOM: usize = core::mem::size_of::<Decoder>() + core::mem::size_of::<Tune>() + 16;

/// A sound on its way: its owner's memory, never a stack's.
pub struct Tune {
    dec: &'static mut Decoder,
    pcm: [[i16; 1152]; 2],
    /// The last samples of the frame before, then this one's.
    win: [[i16; WIN]; 2],
    /// The weights halfway between two samples, both wings.
    half: ([i32; MAX_TAPS], [i32; MAX_TAPS]),
    mp3: &'static [u8],
    /// Its next frame's first byte.
    at: usize,
    /// The next sample in `win`, and whether it is the one halfway past it.
    i: usize,
    odd: bool,
    /// Frames (at 44.1 kHz) still to come.
    left: u32,
    /// Its loudness, 32,768 as made.
    gain: i32,
    /// The loudest sample sent, and frames that failed to decode (silence
    /// in their place): the log's proof that it sounded.
    pub peak: u16,
    /// (the frames of those that failed)
    pub bad: u16,
}

impl Tune {
    /// Silent, made in `room` ([`ROOM`] bytes); `None`: too little.
    pub fn give(room: &'static mut [u8]) -> Option<&'static mut Self> {
        let (dec, rest) = rp_hal_mem::uninit_in::<Decoder>(room)?;
        let (m, _) = rp_hal_mem::uninit_in::<Self>(rest)?;
        let dec = Decoder::make(dec);
        let t = rp_hal_mem::in_place!(m, Tune {
            dec: dec,
            pcm: @each [0; 1152],
            win: @each [0; WIN],
            half: ([0; MAX_TAPS], [0; MAX_TAPS]),
            mp3: &[],
            at: 0,
            i: 0,
            odd: false,
            left: 0,
            gain: 0,
            peak: 0,
            bad: 0,
        });
        let (l, r) = &mut t.half;
        Ratio::new(RATE).ok()?.coefs(OUT / 2, l, r);
        Some(t)
    }

    /// `mp3` from its first note, at `gain` (32,768: as made).
    pub fn play(&mut self, mp3: &'static [u8], gain: u16) {
        self.dec.reset();
        for w in &mut self.win {
            w.fill(0);
        }
        let (mut frames, mut at) = (0, 0);
        while let Some(n) = frame_at(mp3, at) {
            frames += 1;
            at += n;
        }
        self.mp3 = mp3;
        // (past the opening silence: the frames before are decoded on the
        // way, unheard)
        (self.at, self.i, self.odd) = (0, FRAME + KEPT + DELAY, false);
        self.left = ((frames * FRAME).saturating_sub(DELAY) * 2) as u32;
        self.gain = i32::from(gain);
        (self.peak, self.bad) = (0, 0);
    }

    /// Frames (at 44.1 kHz) still to come.
    #[must_use]
    pub const fn left(&self) -> u32 {
        self.left
    }

    /// The next MP3 frame's samples into the window.
    fn more(&mut self) {
        for w in &mut self.win {
            w.copy_within(FRAME.., 0);
        }
        self.i -= FRAME;
        let made = frame_at(self.mp3, self.at).and_then(|n| {
            let f = &self.mp3[self.at..self.at + n];
            self.at += n;
            self.dec.frame(f, &mut self.pcm)
        });
        self.bad += u16::from(made.is_none() && self.at < self.mp3.len());
        for (w, p) in self.win.iter_mut().zip(&self.pcm) {
            match made {
                Some(_) => w[KEPT..].copy_from_slice(&p[..FRAME]),
                None => w[KEPT..].fill(0),
            }
        }
    }
}

/// The length of the frame at `at`, if a whole one is there.
fn frame_at(mp3: &[u8], at: usize) -> Option<usize> {
    let h = Header::parse(mp3.get(at..at + 4)?.try_into().ok()?)?;
    (h.samples() == FRAME && at + h.len() <= mp3.len()).then(|| h.len())
}

impl Iterator for Tune {
    type Item = [i16; 2];

    /// The next frame at 44.1 kHz; `None` once it has sounded.
    fn next(&mut self) -> Option<[i16; 2]> {
        self.left = self.left.checked_sub(1)?;
        // (every tap of the sample halfway past it in the window)
        while self.i + WING >= WIN {
            self.more();
        }
        let (i, odd) = (self.i, self.odd);
        self.odd = !odd;
        self.i += usize::from(odd);
        let (l, r) = &self.half;
        let v: [i16; 2] = core::array::from_fn(|c| {
            let w = &self.win[c];
            let v = if odd {
                let sum: i32 = (0..WING)
                    .map(|k| i32::from(w[i - k]) * l[k] + i32::from(w[i + 1 + k]) * r[k])
                    .sum();
                sum >> 15
            } else {
                i32::from(w[i])
            };
            ((v * self.gain) >> 15).clamp(-32_768, 32_767) as i16
        });
        self.peak = self.peak.max(v[0].unsigned_abs()).max(v[1].unsigned_abs());
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{boxed::Box, vec, vec::Vec};

    fn played(mp3: &'static [u8], gain: u16) -> Vec<[i16; 2]> {
        let t = Tune::give(Box::leak(vec![0u8; ROOM].into_boxed_slice())).unwrap();
        t.play(mp3, gain);
        assert!(t.left() > 0);
        t.collect()
    }

    fn loud(p: &[[i16; 2]]) -> f64 {
        let sum: f64 = p.iter().flatten().map(|&v| f64::from(v).powi(2)).sum();
        (sum / (2 * p.len()) as f64).sqrt()
    }

    /// Q's two sounds: their lengths, heard from the first instant and gone
    /// by the last, never over full scale's edge, in stereo.
    #[test]
    fn both_sounds_are_whole() {
        for (mp3, secs) in [(START, 4.71), (STOP, 2.31)] {
            let p = played(mp3, 32_768);
            let len = p.len() as f64 / 44_100.0;
            assert!((len - secs).abs() < 0.01, "{len} s, not {secs}");
            assert!(loud(&p[..441]) > 100.0, "it begins late");
            assert!(loud(&p[p.len() - 2_205..]) < 60.0, "it is cut off");
            let full = p.iter().flatten().filter(|&&v| v.unsigned_abs() > 32_700);
            assert_eq!(full.count(), 0);
            assert!(p.iter().any(|f| f[0].abs_diff(f[1]) > 500), "not stereo");
        }
    }

    /// Between two frames, and between a sample and the one halfway past it,
    /// nothing clicks: no step larger than a tone at 10 kHz could make.
    #[test]
    fn nothing_clicks_between_frames() {
        let p = played(START, 32_768);
        for c in 0..2 {
            for (k, w) in p.windows(3).enumerate() {
                let [a, b, d] = [0, 1, 2].map(|i| i32::from(w[i][c]));
                assert!((a - 2 * b + d).abs() < 9_000, "at {k}");
            }
        }
    }

    #[test]
    fn it_plays_again_the_same_and_softer_by_its_gain() {
        let t = Tune::give(Box::leak(vec![0u8; ROOM].into_boxed_slice())).unwrap();
        t.play(STOP, 32_768);
        let first: Vec<_> = t.by_ref().collect();
        assert!(t.next().is_none());
        t.play(STOP, 32_768);
        assert!(t.by_ref().eq(first.iter().copied()));
        t.play(STOP, 16_384);
        let soft: Vec<_> = t.by_ref().collect();
        assert!((loud(&soft) / loud(&first) - 0.5).abs() < 0.01);
    }

    #[test]
    fn too_little_room_is_refused() {
        assert!(Tune::give(Box::leak(vec![0u8; ROOM / 2].into_boxed_slice())).is_none());
    }
}
