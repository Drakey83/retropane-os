//! The reminder's chime (calendar-rule0.md, tasks-rule0.md: reminders
//! through the banner and a sound), made as it plays.
//!
//! Found: Windows Mobile plays a wave file from the ROM through its mixer
//! (`Alarm1.wav`, tens of KB); phones play a recorded chime the same way.
//! The first chime here (R224) was two plain sine notes of 880 and 1175 Hz
//! switched on and off, each edge a click.
//!
//! Ours: two notes a fourth apart, each a sine with a 4 ms rise and a
//! bell's decay (an exponential, one multiply a sample), the second struck
//! while the first still rings, each faded over its last 6 ms: no edge to
//! click, no file, no table beyond the sine the I2S driver already has.
//! The notes are where the X51v's speaker is loudest: its response,
//! measured (docs/hw/audio.md, the sweep of 2026-10-18), is flat from 1.5
//! to 2 kHz and falls about 20 dB an octave below 1 kHz, so 1568 and 2093
//! Hz come out about 9 and 4 dB louder than 880 and 1175 did at the same
//! level (or as loud for less power).

use rp_drv_pxa_i2s::Tone;

/// One note: its pitch, when it is struck, how long it rings, how loud
/// against the chime's amplitude and how fast it decays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    /// Pitch, Hz.
    pub hz: u32,
    /// Struck this many ms after the chime starts.
    pub at_ms: u32,
    /// Rings this many ms (its fade included).
    pub ms: u32,
    /// Its level, Q15 of the chime's amplitude (32,767: all of it).
    pub level: u16,
    /// Its decay's time constant, ms.
    pub tau_ms: u16,
}

/// The most notes a chime holds: the Ding's partials (R857).
pub const MOST: usize = 12;
/// A chime of any of the OS's sounds.
pub type Sound = Chime<MOST>;

/// The reminder's notes: G6 then C7, a rising fourth.
pub const REMINDER: [Note; 2] = [
    Note {
        hz: 1568,
        at_ms: 0,
        ms: 300,
        level: FULL,
        tau_ms: DECAY_MS,
    },
    Note {
        hz: 2093,
        at_ms: 160,
        ms: 520,
        level: FULL,
        tau_ms: DECAY_MS,
    },
];

/// A note's slot left empty (a tone of fewer than four notes): never
/// sounds.
pub const REST: Note = Note {
    hz: 1000,
    at_ms: 0,
    ms: 0,
    level: 0,
    tau_ms: DECAY_MS,
};

/// A note at the chime's full amplitude, the small bell's decay.
#[must_use]
pub const fn n(hz: u32, at_ms: u32, ms: u32) -> Note {
    Note {
        hz,
        at_ms,
        ms,
        level: FULL,
        tau_ms: DECAY_MS,
    }
}

/// A partial of a bell: struck at once, ringing `ms`, at `level` (Q15)
/// with its own decay.
const fn p(hz: u32, ms: u32, level: u16, tau_ms: u16) -> Note {
    Note {
        hz,
        at_ms: 0,
        ms,
        level,
        tau_ms,
    }
}

/// All of the chime's amplitude, Q15.
const FULL: u16 = 32_767;

/// The six tones an alert may ring with (R411, docs/design/notifications.md
/// "Alarms"), in `rp_app::menu::TONE_NAMES`' order. Phones and Windows
/// Mobile ship each tone as a recorded file (tens of KB each); these are
/// made as they play from four notes at most, 0 bytes kept, every note in
/// the speaker's loud band (1.3-2.1 kHz, docs/hw/audio.md).
pub const TONES: [[Note; 4]; 6] = [
    // Glass chime: the reminder's rising fourth.
    [REMINDER[0], REMINDER[1], REST, REST],
    // Morning bells: a falling peal, C7 G6 E6 then C7 again.
    [
        n(2093, 0, 360),
        n(1568, 180, 360),
        n(1319, 360, 360),
        n(2093, 560, 520),
    ],
    // Soft marimba: E6 G6 C7, quick and round.
    [n(1319, 0, 180), n(1568, 140, 180), n(2093, 280, 320), REST],
    // Rising pulse: four steps up to C7.
    [
        n(1568, 0, 120),
        n(1760, 180, 120),
        n(1976, 360, 120),
        n(2093, 540, 300),
    ],
    // Old phone: a bell's trill.
    [
        n(1760, 0, 90),
        n(2093, 100, 90),
        n(1760, 200, 90),
        n(2093, 300, 120),
    ],
    // Classic beep: three pips.
    [n(2093, 0, 120), n(2093, 220, 120), n(2093, 440, 160), REST],
];

/// The volume's tick (R806, R857): Vista's and 7's Ding, rebuilt. The
/// owner (2026-12-18): "I am specifiaclly talking about Windows Ding.wav
/// for the sound on both vista and XP", after a C7 pip, a wooden tock and
/// a first try at the Ding (no octave below, its shimmer cut at 60 ms)
/// were all wrong. Measured from Vista's own `Windows Ding.wav` (the
/// Internet Archive's Vista set, byte for byte the one Windows 11 still
/// ships; facts only, never its samples): 880 Hz at 0 dB, 440 Hz at -9,
/// 1,775 Hz at -16, a 5,044 Hz shimmer at -5 that swells over 60 ms,
/// 9,231 Hz at -12; an instant strike; 50 dB a second down (a 174 ms
/// time constant), all partials ringing together. Ours, four notes of the
/// chime engine: 880 Hz twice (its weight, 6 dB over the others), 440 and
/// 5,040 Hz once (-6 dB, against -9 and -5), all for the whole tick, the
/// engine's 220 ms decay; 1,775 and 9,231 Hz left out (-16 and -12 dB,
/// and above what SBC at bitpool 19 and the X51v's speaker keep). The
/// speaker's tick ring holds 372 ms: the Ding is faded at 340 ms, about
/// 17 dB down, where Vista's rings on to 1.2 s. Windows plays a 190 KB
/// file; this is made as it plays.
pub const TICK: [Note; MOST] = [
    p(440, TICK_MS, 11_141, 193),
    p(881, TICK_MS, FULL, 165),
    p(899, TICK_MS, 6_881, 199),
    p(1764, TICK_MS, 1_966, 171),
    p(1779, TICK_MS, 3_604, 148),
    p(5041, 450, 14_090, 138),
    p(5058, 450, 11_141, 118),
    p(5087, 450, 2_785, 155),
    p(9223, 350, 4_587, 81),
    p(9242, 350, 4_587, 104),
    p(9269, 350, 2_621, 104),
    p(9941, 350, 2_949, 86),
];
/// How long [`TICK`] lasts, ms (within the speaker's 372 ms tick ring).
pub const TICK_MS: u32 = 600;

/// The rise, ms.
const ATTACK_MS: u32 = 4;
/// The fade at a note's end, ms.
const RELEASE_MS: u32 = 6;
/// The decay's time constant, ms (a small bell's).
const DECAY_MS: u16 = 220;
/// One in Q31.
const ONE: u64 = 1 << 31;

/// The chime's stereo frames ([`Tone`]'s format: the same sample on both
/// channels), [`Chime::frames`] of them.
pub struct Chime<const N: usize> {
    tones: [Tone; N],
    /// Each note's start and end frame.
    span: [(u32, u32); N],
    /// Each note's decay so far (Q31).
    env: [u64; N],
    /// Each note's decay a frame (Q31).
    k: [u64; N],
    attack: u32,
    release: u32,
    t: u32,
    frames: u32,
}

impl<const N: usize> Chime<N> {
    /// `notes` (at most `N`; the slots past them rest) at `rate` frames a
    /// second, each at its level of `amplitude` (0..=32767; overlapping
    /// notes add, so the sum of two stays under full scale at up to
    /// 16383).
    #[must_use]
    #[inline(never)]
    pub fn new(notes: &[Note], rate: u32, amplitude: u16) -> Self {
        let f = |ms: u32| (u64::from(ms) * u64::from(rate) / 1000) as u32;
        let mut c = Self {
            tones: [Tone::new(0, rate, 0); N],
            span: [(0, 0); N],
            env: [ONE; N],
            k: [ONE; N],
            attack: f(ATTACK_MS).max(1),
            release: f(RELEASE_MS).max(1),
            t: 0,
            frames: 0,
        };
        // (a loop, never unrolled: twelve partials' setup by `map` took
        // 3 KB of the image)
        let mut i = 0;
        while i < N && i < notes.len() {
            let n = notes[i];
            c.span[i] = (f(n.at_ms), f(n.at_ms + n.ms));
            c.frames = c.frames.max(c.span[i].1);
            // exp(-1 / (tau * rate)) to first order: its error, 1 / (2
            // (tau rate)^2) a frame, is under a millionth of the decay.
            c.k[i] = ONE - ONE / u64::from(f(u32::from(n.tau_ms)).max(1));
            let a = (u32::from(amplitude) * u32::from(n.level)) >> 15;
            c.tones[i] = Tone::new(n.hz, rate, a as u16);
            i += 1;
        }
        c
    }

    /// How many frames it lasts.
    #[must_use]
    pub fn frames(&self) -> u32 {
        self.frames
    }
}

impl<const N: usize> Iterator for Chime<N> {
    type Item = u32;

    #[inline(never)]
    fn next(&mut self) -> Option<u32> {
        if self.t >= self.frames {
            return None;
        }
        let t = self.t;
        let mut sum: i32 = 0;
        for i in 0..N {
            let (s, e) = self.span[i];
            if t < s || t >= e {
                continue;
            }
            let raw = i64::from(self.tones[i].next().unwrap_or(0) as u16 as i16);
            // Rise, decay and fade, all in Q31.
            let mut g = self.env[i];
            if t - s < self.attack {
                g = g * u64::from(t - s) / u64::from(self.attack);
            }
            if e - t < self.release {
                g = g * u64::from(e - t) / u64::from(self.release);
            }
            sum += ((raw * g as i64) >> 31) as i32;
            self.env[i] = (self.env[i] * self.k[i]) >> 31;
        }
        self.t += 1;
        let v = sum.clamp(-32767, 32767) as i16 as u16;
        Some(u32::from(v) << 16 | u32::from(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(rate: u32) -> std::vec::Vec<i32> {
        Sound::new(&REMINDER, rate, 14_000)
            .map(|f| i32::from(f as u16 as i16))
            .collect()
    }

    #[test]
    fn it_lasts_its_notes_and_both_channels_match() {
        let c = Sound::new(&REMINDER, 44_100, 14_000);
        assert_eq!(c.frames(), 44_100 * 680 / 1000);
        let n = c.frames() as usize;
        let all: std::vec::Vec<u32> = c.collect();
        assert_eq!(all.len(), n);
        assert!(all.iter().all(|f| f >> 16 == f & 0xFFFF));
    }

    #[test]
    fn no_edge_clicks_it_starts_and_ends_at_silence() {
        for rate in [44_100, 48_000, 22_050] {
            let v = samples(rate);
            assert_eq!(v[0], 0, "{rate}: from silence");
            assert!(v.last().unwrap().abs() < 300, "{rate}: to silence");
            // The steepest step a sample is the loudest sine's own (2 pi f
            // A / rate) plus a little: no jump where a note starts or ends.
            let steep = (2.0 * core::f64::consts::PI * 2093.0 * 2.0 * 14_000.0 / f64::from(rate))
                as i32
                + 64;
            let worst = v.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap();
            assert!(worst <= steep, "{rate}: a step of {worst} (sine's {steep})");
            // Where the first note stops (300 ms) nothing jumps either.
            let end = (u64::from(rate) * 300 / 1000) as usize;
            let around = v[end - 3..end + 3].windows(2).map(|w| (w[1] - w[0]).abs());
            assert!(around.max().unwrap() <= steep);
        }
    }

    #[test]
    fn it_rings_down_like_a_bell_and_never_clips() {
        let v = samples(44_100);
        let peak = |a: usize, b: usize| v[a..b].iter().map(|x| x.abs()).max().unwrap();
        let ms = |m: usize| m * 44_100 / 1000;
        // Loudest early, softer as it rings: the first note at 20 ms beats
        // itself at 140 ms (before the second is struck).
        assert!(peak(ms(15), ms(25)) > peak(ms(135), ms(145)) * 3 / 2);
        assert!(v.iter().all(|x| x.abs() <= 32767));
        assert!(peak(0, v.len()) > 10_000, "loud enough");
    }

    #[test]
    fn every_tone_starts_and_ends_at_silence_and_never_clips() {
        for (k, t) in TONES.iter().enumerate() {
            let c = Sound::new(t, 44_100, 14_000);
            assert!(c.frames() > 44_100 / 4, "tone {k} lasts");
            let v: std::vec::Vec<i32> = c.map(|f| i32::from(f as u16 as i16)).collect();
            assert_eq!(v[0], 0, "tone {k}");
            assert!(v.last().unwrap().abs() < 300, "tone {k}");
            assert!(v.iter().any(|x| x.abs() > 8_000), "tone {k} heard");
        }
    }

    #[test]
    fn the_volume_s_tick_is_short_and_clean() {
        let v: std::vec::Vec<i32> = Sound::new(&TICK, 44_100, 12_000)
            .map(|f| i32::from(f as u16 as i16))
            .collect();
        assert_eq!(v.len(), 44_100 * TICK_MS as usize / 1000);
        assert_eq!(v[0], 0);
        assert!(v.last().unwrap().abs() < 300);
        assert!(v.iter().any(|x| x.abs() > 8_000), "heard");
    }

    #[test]
    fn the_notes_are_their_pitches() {
        // Zero crossings in the first note alone (20-150 ms) and the
        // second alone (310-600 ms): twice the pitch a second.
        let v = samples(48_000);
        let rate = 48_000.0;
        let pitch = |a: usize, b: usize| {
            let z = v[a..b]
                .windows(2)
                .filter(|w| (w[0] < 0) != (w[1] < 0))
                .count();
            z as f64 / 2.0 / ((b - a) as f64 / rate)
        };
        let hz1 = pitch(960, 7_200);
        let hz2 = pitch(14_880, 28_800);
        assert!((hz1 - 1568.0).abs() < 10.0, "{hz1}");
        assert!((hz2 - 2093.0).abs() < 10.0, "{hz2}");
    }
}

#[cfg(test)]
mod dump {
    /// The tick as the OS makes it, written for measuring against Vista's
    /// Ding (R857): `RP_DUMP_TICK=<file> cargo test -p rp-audio dump`.
    #[test]
    fn dump_the_tick() {
        let Ok(path) = std::env::var("RP_DUMP_TICK") else {
            return;
        };
        let pcm: std::vec::Vec<u8> = super::Sound::new(&super::TICK, 44_100, 10_000)
            .flat_map(|f| (f as u16).to_le_bytes())
            .collect();
        let mut w = std::vec::Vec::new();
        let n = pcm.len() as u32;
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + n).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        for v in [16u32, 0x0001_0001, 44_100, 88_200, 0x0010_0002] {
            w.extend_from_slice(&v.to_le_bytes());
        }
        w.extend_from_slice(b"data");
        w.extend_from_slice(&n.to_le_bytes());
        w.extend_from_slice(&pcm);
        std::fs::write(path, w).unwrap();
    }
}
