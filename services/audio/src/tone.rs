//! The user's bass and treble in software, for an output the codec doesn't
//! reach (a Bluetooth headset: ADR-0032 condition 12, R4 step 5). The
//! codec does them in hardware for the wired outputs; Settings holds one
//! value, so the steps and corners here are the codec's: -6 to +9 dB in
//! 1.5 dB steps, bass at 130 or 200 Hz, treble at 4 or 8 kHz (the
//! WM8750's datasheet; a claim until the A/B on the X51v, R637).
//!
//! Rule 0. A codec's tone control boosts after the mix with no headroom,
//! so +9 dB of bass on loud music clips in the DAC. Here the shelves run
//! before the limiter (R4 step 6), which rides a boosted peak down instead
//! of clipping it; every coefficient is computed at build time (the
//! PXA270 has no FPU, and the device computes nothing when the setting
//! changes); and a flat setting is skipped, so the mix stays bit-exact
//! (A1) and costs nothing.

use crate::chain::BLOCK;
use crate::resample::sin;

/// The steps: -4 (-6 dB) to 6 (+9 dB), 1.5 dB each.
pub const MIN_STEP: i8 = -4;
/// The top step (+9 dB).
pub const MAX_STEP: i8 = 6;
const STEPS: usize = (MAX_STEP - MIN_STEP) as usize + 1;

/// The bass corners (Hz): the codec's low and high.
pub const BASS_HZ: [u32; 2] = [130, 200];
/// The treble corners (Hz): the codec's low and high.
pub const TREBLE_HZ: [u32; 2] = [4_000, 8_000];

/// Coefficients' fraction bits: a +9 dB shelf's numerator reaches about
/// 5.6, past Q30's range.
const Q: u32 = 28;

/// A shelf's coefficients, Q28, `a0` divided out: `[b0, b1, b2, a1, a2]`.
type Shelf = [i32; 5];

/// `10^(1.5/40)`: one step's amplitude factor A (the cookbook's
/// `sqrt(gain)`).
const A_STEP: f64 = 1.090_184_492_385_127_6;

const fn sqrt(v: f64) -> f64 {
    let mut x = if v > 1.0 { v } else { 1.0 };
    let mut i = 0;
    while i < 40 {
        x = 0.5 * (x + v / x);
        i += 1;
    }
    x
}

const fn round(v: f64) -> i32 {
    if v >= 0.0 {
        (v + 0.5) as i64 as i32
    } else {
        (v - 0.5) as i64 as i32
    }
}

/// The RBJ cookbook's shelf (slope 1) at `hz`, `step` steps, for
/// 44.1 kHz: the low shelf when `low`.
const fn shelf(hz: u32, step: i8, low: bool) -> Shelf {
    let mut a = 1.0;
    let mut i = 0;
    while i < step.unsigned_abs() {
        a = if step > 0 { a * A_STEP } else { a / A_STEP };
        i += 1;
    }
    let w0 = 2.0 * core::f64::consts::PI * hz as f64 / crate::resample::OUT as f64;
    let (s, c) = (sin(w0), sin(w0 + core::f64::consts::FRAC_PI_2));
    // slope 1: alpha = sin(w0) / 2 * sqrt(2)
    let k = 2.0 * sqrt(a) * s / 2.0 * core::f64::consts::SQRT_2;
    let (ap, am) = (a + 1.0, a - 1.0);
    let (b0, b1, b2, a0, a1, a2) = if low {
        (
            a * (ap - am * c + k),
            2.0 * a * (am - ap * c),
            a * (ap - am * c - k),
            ap + am * c + k,
            -2.0 * (am + ap * c),
            ap + am * c - k,
        )
    } else {
        (
            a * (ap + am * c + k),
            -2.0 * a * (am + ap * c),
            a * (ap + am * c - k),
            ap - am * c + k,
            2.0 * (am - ap * c),
            ap - am * c - k,
        )
    };
    let q = (1u64 << Q) as f64;
    [
        round(b0 / a0 * q),
        round(b1 / a0 * q),
        round(b2 / a0 * q),
        round(a1 / a0 * q),
        round(a2 / a0 * q),
    ]
}

const fn table(hz: [u32; 2], low: bool) -> [[Shelf; STEPS]; 2] {
    let mut t = [[[0; 5]; STEPS]; 2];
    let mut c = 0;
    while c < 2 {
        let mut i = 0;
        while i < STEPS {
            t[c][i] = shelf(hz[c], MIN_STEP + i as i8, low);
            i += 1;
        }
        c += 1;
    }
    t
}

/// Every bass shelf: `[corner][step - MIN_STEP]`.
static BASS: [[Shelf; STEPS]; 2] = table(BASS_HZ, true);
/// Every treble shelf.
static TREBLE: [[Shelf; STEPS]; 2] = table(TREBLE_HZ, false);

/// The user's setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setting {
    /// Bass, steps of 1.5 dB ([`MIN_STEP`] to [`MAX_STEP`]; 0 flat).
    pub bass: i8,
    /// The bass corner: the high one (200 Hz) when set.
    pub bass_high: bool,
    /// Treble, steps of 1.5 dB.
    pub treble: i8,
    /// The treble corner: the low one (4 kHz) when set.
    pub treble_low: bool,
}

/// [`Tone`]'s state as bytes ([`Tone::save`]).
pub const STATE_BYTES: usize = 64;

/// The two shelves on a stereo output.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tone {
    bass: Option<&'static Shelf>,
    treble: Option<&'static Shelf>,
    /// Per shelf, per channel: `x[n-1], x[n-2], y[n-1], y[n-2]`, Q8.
    z: [[[i32; 4]; 2]; 2],
}

impl Tone {
    /// Flat.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bass: None,
            treble: None,
            z: [[[0; 4]; 2]; 2],
        }
    }

    /// The user's setting (out-of-range steps clamped). A shelf switched
    /// on starts from silence; one changed keeps its history (the change
    /// is heard at once, without a click from a reset).
    pub fn set(&mut self, s: Setting) {
        let pick = |t: &'static [[Shelf; STEPS]; 2], corner: bool, step: i8| {
            let step = step.clamp(MIN_STEP, MAX_STEP);
            (step != 0).then(|| &t[usize::from(corner)][(step - MIN_STEP) as usize])
        };
        let (b, t) = (
            pick(&BASS, s.bass_high, s.bass),
            pick(&TREBLE, !s.treble_low, s.treble),
        );
        if self.bass.is_none() {
            self.z[0] = [[0; 4]; 2];
        }
        if self.treble.is_none() {
            self.z[1] = [[0; 4]; 2];
        }
        self.bass = b;
        self.treble = t;
    }

    /// Whether the setting is flat (the block is left alone).
    #[must_use]
    pub fn flat(&self) -> bool {
        self.bass.is_none() && self.treble.is_none()
    }

    /// One block ([`BLOCK`] stereo frames, interleaved, Q8), in place,
    /// before the limiter.
    pub fn run(&mut self, mix: &mut [i32; 2 * BLOCK]) {
        for (k, c) in [self.bass, self.treble].into_iter().enumerate() {
            let Some(c) = c else { continue };
            for (ch, z) in self.z[k].iter_mut().enumerate() {
                let mut st = *z;
                for f in mix.as_chunks_mut::<2>().0 {
                    f[ch] = step(c, &mut st, f[ch]);
                }
                *z = st;
            }
        }
    }

    /// The filters' history as bytes (kept by the mixer at its rewrite
    /// points, beside the chain's).
    #[must_use]
    pub fn save(&self) -> [u8; STATE_BYTES] {
        let mut b = [0u8; STATE_BYTES];
        self.save_into(&mut b);
        b
    }

    /// [`Tone::save`] into `out` (its first [`STATE_BYTES`]), in place.
    pub fn save_into(&self, out: &mut [u8]) {
        let words = out.as_chunks_mut::<4>().0.iter_mut();
        for (o, v) in words.zip(self.z.iter().flatten().flatten()) {
            o.copy_from_slice(&v.to_le_bytes());
        }
    }

    /// The history back from [`Tone::save`] (the setting is the caller's).
    pub fn load(&mut self, b: &[u8; STATE_BYTES]) {
        for (i, v) in self.z.iter_mut().flatten().flatten().enumerate() {
            *v = i32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
        }
    }
}

/// Direct form I, Q28 coefficients, 64-bit sums.
fn step(c: &Shelf, z: &mut [i32; 4], x: i32) -> i32 {
    let acc = i64::from(c[0]) * i64::from(x)
        + i64::from(c[1]) * i64::from(z[0])
        + i64::from(c[2]) * i64::from(z[1])
        - i64::from(c[3]) * i64::from(z[2])
        - i64::from(c[4]) * i64::from(z[3]);
    let y = ((acc + (1 << (Q - 1))) >> Q) as i32;
    *z = [x, z[0], y, z[2]];
    y
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;
    use std::vec::Vec;

    /// The gain (dB) of `t` at `hz`: a sine run through, the second half
    /// measured.
    fn gain_db(s: Setting, hz: f64) -> f64 {
        let mut t = Tone::new();
        t.set(s);
        let amp = 1000.0 * 256.0;
        let mut out = Vec::new();
        let mut n = 0usize;
        for _ in 0..400 {
            let mut b = [0i32; 2 * BLOCK];
            for f in b.as_chunks_mut::<2>().0 {
                let v = (amp * (2.0 * PI * hz * n as f64 / 44_100.0).sin()).round() as i32;
                *f = [v, v];
                n += 1;
            }
            t.run(&mut b);
            out.extend(b.as_chunks::<2>().0.iter().map(|f| f64::from(f[0])));
        }
        let tail = &out[out.len() / 2..];
        let rms = (tail.iter().map(|v| v * v).sum::<f64>() / tail.len() as f64).sqrt();
        20.0 * (rms * 2f64.sqrt() / amp).log10()
    }

    #[test]
    fn flat_is_left_bit_exact() {
        let mut t = Tone::new();
        t.set(Setting::default());
        assert!(t.flat());
        let mut b = [0i32; 2 * BLOCK];
        for (i, v) in b.iter_mut().enumerate() {
            *v = ((i as i32 * 7919) % 30_000) << 8;
        }
        let was = b;
        t.run(&mut b);
        assert_eq!(b, was);
    }

    #[test]
    fn the_shelves_lift_and_cut_where_the_codec_does() {
        let bass9 = Setting {
            bass: MAX_STEP,
            ..Setting::default()
        };
        assert!(
            (gain_db(bass9, 30.0) - 9.0).abs() < 0.6,
            "{}",
            gain_db(bass9, 30.0)
        );
        assert!(gain_db(bass9, 2_000.0).abs() < 0.3);
        let bass_cut = Setting {
            bass: MIN_STEP,
            ..Setting::default()
        };
        assert!((gain_db(bass_cut, 30.0) + 6.0).abs() < 0.5);
        // half the shelf's lift at the corner
        let mid = gain_db(bass9, 130.0);
        assert!((3.5..5.5).contains(&mid), "{mid}");
        let high = Setting {
            bass: MAX_STEP,
            bass_high: true,
            ..Setting::default()
        };
        assert!(
            gain_db(high, 130.0) > mid + 1.0,
            "the 200 Hz corner lifts more at 130"
        );
        let treble9 = Setting {
            treble: MAX_STEP,
            ..Setting::default()
        };
        assert!((gain_db(treble9, 18_000.0) - 9.0).abs() < 0.8);
        assert!(gain_db(treble9, 200.0).abs() < 0.3);
        let low = Setting {
            treble: MAX_STEP,
            treble_low: true,
            ..Setting::default()
        };
        assert!(gain_db(low, 5_000.0) > gain_db(treble9, 5_000.0) + 1.0);
        // each step 1.5 dB at the shelf's flat end
        for s in MIN_STEP..=MAX_STEP {
            let g = gain_db(
                Setting {
                    bass: s,
                    ..Setting::default()
                },
                25.0,
            );
            assert!((g - 1.5 * f64::from(s)).abs() < 0.6, "step {s}: {g}");
        }
    }

    #[test]
    fn every_shelf_is_stable() {
        for t in [&BASS, &TREBLE] {
            for c in t.iter().flatten() {
                let (a1, a2) = (f64::from(c[3]), f64::from(c[4]));
                let one = f64::from(1 << Q);
                assert!(a2.abs() < one && a1.abs() < one + a2, "{c:?}");
            }
        }
    }

    #[test]
    fn full_scale_never_overflows_and_the_history_saves() {
        let mut t = Tone::new();
        t.set(Setting {
            bass: MAX_STEP,
            treble: MAX_STEP,
            ..Setting::default()
        });
        let top = i32::from(i16::MAX) << 8;
        for k in 0..200 {
            let mut b = [0i32; 2 * BLOCK];
            for (i, v) in b.iter_mut().enumerate() {
                *v = if (i / 2 + k) % 3 == 0 { top } else { -top };
            }
            t.run(&mut b);
            // within the +9 dB lift's reach plus the shelves' overshoot:
            // the limiter after takes it
            assert!(b.iter().all(|v| v.abs() < top * 4));
        }
        let saved = t.save();
        let mut u = Tone::new();
        u.set(Setting {
            bass: MAX_STEP,
            treble: MAX_STEP,
            ..Setting::default()
        });
        u.load(&saved);
        let (mut x, mut y) = ([top / 3; 2 * BLOCK], [top / 3; 2 * BLOCK]);
        t.run(&mut x);
        u.run(&mut y);
        assert_eq!(x, y, "the same history, the same output");
    }

    #[test]
    fn steps_out_of_range_are_clamped() {
        let mut a = Tone::new();
        a.set(Setting {
            bass: 100,
            ..Setting::default()
        });
        let mut b = Tone::new();
        b.set(Setting {
            bass: MAX_STEP,
            ..Setting::default()
        });
        let (mut x, mut y) = ([5 << 8; 2 * BLOCK], [5 << 8; 2 * BLOCK]);
        a.run(&mut x);
        b.run(&mut y);
        assert_eq!(x, y);
    }
}
