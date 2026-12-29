//! The user's headphone sound on its way to a Bluetooth headset (ADR-0032
//! "bass, treble and 3D sound", R740; row 7.6 of
//! docs/design/device-rule0.md). On a wire the codec does the same setting
//! at no cost to the processor ([`crate::Audio::set_sound`]).
//!
//! Rule 0. Windows Mobile's bass, treble and 3D are registers of the codec,
//! which a Bluetooth headset never hears. Ours runs the shelves and the
//! widening in 24 bits with the volume already taken, so at every volume
//! but the top few steps a boost fits, and what still doesn't is ridden
//! down by the limiter, not clipped. Off, it is the volume's one multiply
//! and nothing else.

use crate::Sound;
use crate::chain::{BLOCK, State};
use crate::tone::{Setting, Tone};
use crate::wide::Wide;

/// [`take`]'s gains, Q15, a dB each (`32768 * 10^(-(d + 0.02) / 20)`): the
/// 0.02 is what the measured boosts are over their round figures.
const TAKEN: [i32; 11] = [
    32_768, 29_137, 25_969, 23_145, 20_628, 18_384, 16_385, 14_603, 13_015, 11_600, 10_338,
];

/// The most [`crate::Sound::past_room`] asks for.
pub const MOST: u8 = TAKEN.len() as u8 - 1;

/// A wire's samples (`frames`, as the ring has them) that had `had` dB
/// taken off made to have `to` off ([`crate::Audio::set_taken`] gives it
/// back). Nothing to do costs nothing.
pub fn take(frames: &mut [[u8; 4]], had: u8, to: u8) {
    let up = to < had;
    let g = TAKEN[usize::from(had.abs_diff(to).min(MOST))];
    if had == to {
        return;
    }
    // back up only while a setting is let go over a song in the ring
    let g = if up { (1 << 30) / g } else { g };
    for f in frames {
        let v = u32::from_le_bytes(*f);
        let one = |v: u32| {
            let v = (i32::from(v as i16) * g + (1 << 14)) >> 15;
            v.clamp(-32768, 32767) as u16
        };
        *f = (u32::from(one(v)) | u32::from(one(v >> 16)) << 16).to_le_bytes();
    }
}

/// The headset's bass, treble and 3D sound.
#[derive(Clone, Copy, Debug, Default)]
pub struct Phones {
    tone: Tone,
    wide: Wide,
    /// The limiter and the dither.
    end: State,
}

impl Phones {
    /// The user's setting, from the next block on.
    pub fn set(&mut self, s: Sound) {
        if self.off() {
            self.end = State::default();
        }
        self.tone.set(Setting {
            bass: s.bass,
            bass_high: s.bass_high,
            treble: s.treble,
            treble_low: s.treble_low,
        });
        self.wide.set(s.wide);
    }

    /// Whether the sound is left as it is.
    #[must_use]
    pub fn off(&self) -> bool {
        self.tone.flat() && self.wide.off()
    }

    /// `pcm` (stereo pairs, whole [`BLOCK`]s) at `gain` (Q15), through the
    /// setting. Samples past the last whole block get the gain alone.
    pub fn play(&mut self, pcm: &mut [i16], gain: i32) {
        let plain = |v: &mut i16| *v = ((i32::from(*v) * gain) >> 15) as i16;
        if self.off() {
            pcm.iter_mut().for_each(plain);
            return;
        }
        let (blocks, rest) = pcm.as_chunks_mut::<{ 2 * BLOCK }>();
        for b in blocks {
            let mut mix = b.map(|v| (i32::from(v) * gain) >> 7);
            self.tone.run(&mut mix);
            self.wide.run(&mut mix);
            let mut out = [0u8; 4 * BLOCK];
            self.end.run(&mut mix, false, &mut out);
            for (v, o) in b.iter_mut().zip(out.as_chunks::<2>().0) {
                *v = i16::from_le_bytes(*o);
            }
        }
        rest.iter_mut().for_each(plain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// Half a second of `hz` at `amp`, the right side's phase turned round
    /// when `apart`.
    fn tone(hz: f64, amp: f64, apart: bool) -> Vec<i16> {
        (0..22_016)
            .flat_map(|n| {
                let v = (amp * (std::f64::consts::TAU * hz * f64::from(n) / 44_100.0).sin()) as i16;
                [v, if apart { -v } else { v }]
            })
            .collect()
    }

    fn played(s: Sound, gain: i32, mut pcm: Vec<i16>) -> Vec<i16> {
        let mut p = Phones::default();
        p.set(s);
        for b in pcm.chunks_mut(256) {
            p.play(b, gain);
        }
        pcm
    }

    /// How much louder `b` is than `a`, settled (dB).
    fn louder(a: &[i16], b: &[i16]) -> f64 {
        let sum = |v: &[i16]| -> f64 { v[22_016..].iter().map(|&x| f64::from(x).powi(2)).sum() };
        10.0 * (sum(b) / sum(a)).log10()
    }

    #[test]
    fn off_is_the_volume_alone() {
        let song = tone(440.0, 30_000.0, true);
        for gain in [32_767, 9_000, 0] {
            let want: Vec<i16> = song
                .iter()
                .map(|&v| ((i32::from(v) * gain) >> 15) as i16)
                .collect();
            assert_eq!(played(Sound::default(), gain, song.clone()), want);
        }
    }

    #[test]
    fn bass_treble_and_3d_reach_the_headset() {
        let set = Sound {
            bass: 4,
            treble: -2,
            wide: 8,
            ..Sound::default()
        };
        for (hz, apart, want) in [
            (40.0, false, 6.0),
            (1_000.0, false, 0.0),
            (18_000.0, false, -3.0),
            (2_000.0, true, 6.0),
        ] {
            let song = tone(hz, 6_000.0, apart);
            let got = louder(&song, &played(set, 32_767, song.clone()));
            assert!((got - want).abs() < 0.4, "{hz} Hz: {got:.2} dB, not {want}");
        }
    }

    /// Full scale at the volume's top: ridden down, no sample clipped flat;
    /// a little under the top the boost is whole.
    #[test]
    fn a_boost_never_clips_and_a_turned_down_song_has_all_of_it() {
        let set = Sound {
            bass: 6,
            ..Sound::default()
        };
        let song = tone(50.0, 32_000.0, false);
        let top = played(set, 32_767, song.clone());
        let peak = |v: &[i16]| v.iter().map(|s| i32::from(*s).abs()).max().unwrap();
        assert!(peak(&top[22_016..]) < 32_700, "{}", peak(&top[22_016..]));
        // -12 dB: room for the whole +9
        let quiet = played(set, 8_231, song.clone());
        let got = louder(&song, &quiet);
        assert!((got + 12.0 - 8.9).abs() < 0.4, "{got:.2} dB");
    }

    /// The most a full-scale sound can come out over full scale (dB), and
    /// the most a pure note can: of the shelves and the widening alone, no
    /// limiter, as the codec has them on a wire. The first is the sum of
    /// the impulse's sizes, which no sound of any kind passes.
    fn over(s: Sound) -> (f64, f64) {
        // large and short: the filter's rounding rests off zero, and a long
        // tail of that would be counted as sound
        const ONE: i32 = 1 << 28;
        let mut p = Phones::default();
        p.set(s);
        // what glides is there first
        for _ in 0..80 {
            p.wide.run(&mut [0; 2 * BLOCK]);
        }
        let mut heard: Vec<[f64; 2]> = Vec::new();
        for n in 0..128 {
            let mut mix = [0; 2 * BLOCK];
            if n == 0 {
                mix[0] = ONE;
            }
            p.tone.run(&mut mix);
            p.wide.run(&mut mix);
            heard.extend(
                mix.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| c.map(|v| f64::from(v) / f64::from(ONE))),
            );
        }
        // the left's own part and the right's, whose signs are free
        let sum = |i: usize| heard.iter().map(|h| h[i].abs()).sum::<f64>();
        let note = |hz: f64| {
            [0, 1]
                .map(|i| {
                    let (mut a, mut b) = (0.0, 0.0);
                    for (n, h) in heard.iter().enumerate() {
                        let (sin, cos) =
                            (std::f64::consts::TAU * hz * n as f64 / 44_100.0).sin_cos();
                        (a, b) = (a + h[i] * cos, b + h[i] * sin);
                    }
                    f64::hypot(a, b)
                })
                .iter()
                .sum::<f64>()
        };
        let most = (0..90)
            .map(|k| note(20.0 * 2f64.powf(f64::from(k) / 9.0)))
            .fold(0.0, f64::max);
        (20.0 * (sum(0) + sum(1)).log10(), 20.0 * most.log10())
    }

    /// The codec takes 6 dB off before its filters. What a full-scale song
    /// can still lose on a wire is what is over that here.
    #[test]
    fn what_the_wires_six_db_leaves_over() {
        let set = |bass, treble, wide| Sound {
            bass,
            treble,
            wide,
            ..Sound::default()
        };
        for (s, any, note) in [
            // the ready-made Bass and Bright, whole
            (set(4, 0, 0), 6.60, 6.01),
            (set(0, 4, 0), 7.38, 6.00),
            // the user's own at its strongest
            (set(6, 0, 0), 9.69, 9.01),
            (set(0, 6, 0), 10.36, 9.00),
            (set(6, 6, 0), 14.37, 9.01),
            (set(0, 0, 8), 9.54, 6.11),
            (set(6, 6, 8), 18.76, 15.11),
        ] {
            let got = over(s);
            assert!(
                (got.0 - any).abs() < 0.05 && (got.1 - note).abs() < 0.05,
                "{s:?}: any sound {:.2} dB, a note {:.2} dB",
                got.0,
                got.1
            );
        }
    }

    /// Every setting there is: a full-scale note fits the chip's filters
    /// with its halving and what is taken here, and the headphones'
    /// amplifier at every volume.
    #[test]
    fn no_note_clips_at_any_setting() {
        let tone = |bass, treble, wide| Sound {
            bass,
            treble,
            wide,
            ..Sound::default()
        };
        let mut most = 0;
        for wide in 0..=8 {
            let alone = over(tone(0, 0, wide)).1;
            for step in 0..=6 {
                // (bass and treble together raise no note more than one)
                let s = tone(step, 0, wide);
                let took = f64::from(TAKEN[usize::from(s.past_room())]) / 32_768.0;
                let left = alone + 1.503 * f64::from(step) - 6.02 + 20.0 * took.log10();
                assert!(left <= 0.0, "{s:?}: {left:.3} dB over");
                assert_eq!(s.past_room(), tone(0, step, wide).past_room());
                most = most.max(s.past_room());
            }
        }
        assert_eq!(most, MOST);
        // the ready-made ones and anything within 6 dB cost nothing
        assert_eq!(tone(4, 0, 0).past_room(), 0);
        assert_eq!(tone(-4, 4, 0).past_room(), 0);
        // and the sum the figures rest on, at the corners of all four
        for (bass, treble, wide) in [(6, 6, 8), (3, 6, 4), (6, 0, 1)] {
            for corners in 0..4 {
                let s = Sound {
                    bass_high: corners & 1 != 0,
                    treble_low: corners & 2 != 0,
                    ..tone(bass, treble, wide)
                };
                let sum = over(tone(0, 0, wide)).1 + 1.503 * f64::from(bass.max(treble));
                assert!(over(s).1 <= sum + 0.01, "{s:?}: {:.2} dB", over(s).1);
            }
        }
    }

    #[test]
    fn what_is_taken_is_even_and_comes_back() {
        let all = |v: i16| [u32::from(v as u16) | u32::from(v as u16) << 16].map(u32::to_le_bytes);
        let read = |f: [[u8; 4]; 1]| i16::from_le_bytes([f[0][2], f[0][3]]);
        for v in [i16::MIN, -20_000, -1, 0, 1, 9_000, i16::MAX] {
            let mut f = all(v);
            take(&mut f, 0, 0);
            assert_eq!(f, all(v), "nothing asked, nothing changed");
            take(&mut f, 0, 3);
            let want = f64::from(v) * 10f64.powf(-3.02 / 20.0);
            assert!((f64::from(read(f)) - want).abs() <= 1.0, "{v}");
            take(&mut f, 3, 0);
            assert!(
                (i32::from(read(f)) - i32::from(v)).abs() <= 2,
                "{v}: {}",
                read(f)
            );
        }
    }

    #[test]
    fn silence_stays_silent() {
        let set = Sound {
            bass: 6,
            treble: 6,
            wide: 8,
            ..Sound::default()
        };
        assert!(
            played(set, 32_767, std::vec![0; 1_024])
                .iter()
                .all(|&v| v == 0)
        );
    }
}
