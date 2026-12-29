//! 3D sound for Bluetooth headphones (ADR-0032 "bass, treble and 3D
//! sound", R740; row 7.6 of docs/design/device-rule0.md): Dell's `3D`
//! setting, 0 to 8. On a wire the codec's own does it, at no cost to the
//! processor (`rp_drv_wm8750::Sound`); here it is part of
//! [`crate::phones`].
//!
//! Rule 0. Windows Mobile sets only the codec's 3D control, which a
//! Bluetooth headset never hears. Ours widens the mix before the limiter,
//! so a raised peak is ridden down, not clipped. What the two sides share
//! (a singer, a mono song) is left exactly as it was: one number is added
//! to the left and taken from the right. Bass stays in the middle, where it
//! needs the least power. A change glides in over 46 ms at most, so it
//! makes no click; off, the mix is not touched.

use crate::chain::BLOCK;

/// The strongest setting, as Dell's.
pub const MAX: u8 = 8;

/// The gain's fraction bits: at [`MAX`] the difference between the sides
/// above the bass is doubled (+6 dB).
const Q: u32 = 12;
/// The gain's change a frame while it glides: none to most in 2,048 frames.
const GLIDE: i32 = 2;
/// `1 - e^(-2 pi 300 / 44,100)` in Q16: the difference below 300 Hz is left
/// as it is.
const LOW: i64 = 2_742;

/// The widening of a stereo output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wide {
    /// The gain asked for, Q12.
    to: i32,
    /// The gain now.
    gain: i32,
    /// The low part of half the sides' difference, Q8.
    low: i32,
}

impl Wide {
    /// `level` 0 (off) to [`MAX`]; more is [`MAX`].
    pub fn set(&mut self, level: u8) {
        self.to = i32::from(level.min(MAX)) << (Q - 3);
    }

    /// Whether the mix is left alone.
    #[must_use]
    pub const fn off(&self) -> bool {
        self.to == 0 && self.gain == 0
    }

    /// One block ([`BLOCK`] stereo frames, interleaved, Q8), in place,
    /// before the limiter.
    pub fn run(&mut self, mix: &mut [i32; 2 * BLOCK]) {
        if self.off() {
            self.low = 0;
            return;
        }
        for [l, r] in mix.as_chunks_mut::<2>().0 {
            self.gain += (self.to - self.gain).clamp(-GLIDE, GLIDE);
            let side = (*l - *r) >> 1;
            let high = side - self.low;
            self.low += ((i64::from(high) * LOW + (1 << 15)) >> 16) as i32;
            let add = ((i64::from(high) * i64::from(self.gain)) >> Q) as i32;
            *l += add;
            *r -= add;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;
    use std::vec::Vec;

    /// `n` blocks of `f` (frame number to left and right) through `w`.
    fn play(w: &mut Wide, n: usize, f: impl Fn(usize) -> [i32; 2]) -> Vec<[i32; 2]> {
        let mut out = Vec::new();
        for b in 0..n {
            let mut m = [0; 2 * BLOCK];
            for (i, x) in m.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                *x = f(b * BLOCK + i);
            }
            w.run(&mut m);
            out.extend_from_slice(m.as_chunks::<2>().0);
        }
        out
    }

    fn sine(hz: f64, n: usize) -> i32 {
        (2_000_000.0 * (2.0 * PI * hz * n as f64 / 44_100.0).sin()) as i32
    }

    /// How much louder the difference of the sides is after it (dB).
    fn lift(level: u8, hz: f64) -> f64 {
        let mut w = Wide::default();
        w.set(level);
        let out = play(&mut w, 600, |n| [sine(hz, n), -sine(hz, n)]);
        let rms = |v: &[[i32; 2]]| -> f64 {
            v.iter()
                .map(|x| f64::from(x[0] - x[1]).powi(2))
                .sum::<f64>()
        };
        let was: Vec<_> = (0..out.len())
            .map(|n| [sine(hz, n), -sine(hz, n)])
            .collect();
        let from = 200 * BLOCK;
        10.0 * (rms(&out[from..]) / rms(&was[from..])).log10()
    }

    #[test]
    fn off_leaves_every_bit() {
        let f = |n| [sine(440.0, n), sine(777.0, n)];
        let out = play(&mut Wide::default(), 50, f);
        assert!(out.iter().enumerate().all(|(n, x)| *x == f(n)));
    }

    #[test]
    fn what_both_sides_share_is_left_exactly() {
        let mut w = Wide::default();
        w.set(MAX);
        // a mono song is untouched
        let mono = play(&mut w, 100, |n| [sine(500.0, n); 2]);
        assert!(
            mono.iter()
                .enumerate()
                .all(|(n, x)| *x == [sine(500.0, n); 2])
        );
        // and the sum of the sides never changes by a bit
        let f = |n: usize| [sine(440.0, n) + 1, sine(3_100.0, n)];
        let out = play(&mut w, 100, f);
        assert!(
            out.iter()
                .enumerate()
                .all(|(n, x)| x[0] + x[1] == f(n)[0] + f(n)[1])
        );
        assert!(out.iter().enumerate().any(|(n, x)| *x != f(n)), "widened");
    }

    #[test]
    fn it_widens_above_the_bass_and_each_step_more() {
        assert!(
            (lift(MAX, 5_000.0) - 6.0).abs() < 0.3,
            "{}",
            lift(MAX, 5_000.0)
        );
        assert!(lift(MAX, 50.0) < 0.6, "{}", lift(MAX, 50.0));
        for s in 1..=MAX {
            assert!(lift(s, 3_000.0) > lift(s - 1, 3_000.0) + 0.4, "step {s}");
        }
        assert_eq!(lift(MAX + 1, 3_000.0), lift(MAX, 3_000.0));
    }

    #[test]
    fn a_change_glides_and_ends_off() {
        let mut w = Wide::default();
        let f = |_| [4_000_000, -4_000_000];
        w.set(MAX);
        // the most one frame may move by: a glide's step of the difference,
        // and the bass leaving
        let near = |v: &[[i32; 2]]| v.windows(2).all(|p| (p[1][0] - p[0][0]).abs() < 180_000);
        assert!(near(&play(&mut w, 100, f)));
        w.set(0);
        assert!(!w.off(), "still gliding");
        assert!(near(&play(&mut w, 100, f)));
        assert!(w.off());
        assert_eq!(play(&mut w, 1, f)[0], f(0), "as it was");
    }

    #[test]
    fn the_loudest_mix_never_overflows() {
        // eight streams at full scale, the sides together, then opposite
        let top = i32::from(i16::MAX) << 8;
        let f = |n: usize| {
            if n % 90 < 45 {
                [top * 8; 2]
            } else {
                [top * 8, -top * 8]
            }
        };
        let mut w = Wide::default();
        w.set(MAX);
        let out = play(&mut w, 300, f);
        // (an overflow would have stopped the test) the sum still whole
        assert!(
            out.iter()
                .enumerate()
                .all(|(n, x)| x[0] + x[1] == f(n)[0] + f(n)[1])
        );
    }
}
