//! MPEG audio Layer II, the sound of MPEG-2 films (ADR-0042 amendment A4),
//! from ISO/IEC 11172-3 and 13818-3.
//!
//! **What others do.** FFmpeg and libmad unpack each sample, scale it by a
//! table's factor and another's step, and keep a synthesis of their own for
//! the layer. **Here** a subband's scale and step are one number worked out
//! once for its twelve samples, so a sample costs one multiply; and the
//! filter that makes the sound, and its memory, are Layer III's, which the
//! layers share by the standard. A frame needs nothing from the last one but
//! that filter's, so there is no reservoir and a seek is right at once.

use super::{Bits, Decoder, Made, Synth};

/// Samples a channel in every frame.
pub const SAMPLES: usize = 1152;
/// The longest frame: 384 kbit/s at 32 kHz, 160 at 16 kHz.
pub const LONGEST: usize = 1729;

/// A Layer II frame's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The sample rate (Hz).
    pub rate: u32,
    /// Bits a second.
    pub bitrate: u32,
    /// Channels.
    pub channels: usize,
    crc: bool,
    padding: bool,
    /// MPEG-2's half sample rates.
    low: bool,
    /// The first subband both channels share the samples of.
    bound: usize,
}

const KBPS: [[u16; 15]; 2] = [
    [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

impl Header {
    /// The header in `b`, if it is a Layer II frame's (the free format and
    /// every reserved value refused).
    #[must_use]
    pub fn parse(b: [u8; 4]) -> Option<Self> {
        let h = u32::from_be_bytes(b);
        // MPEG-1 or 2 (not Fraunhofer's 2.5, which has no Layer II).
        if h >> 20 != 0xFFF || h >> 17 & 3 != 2 || h & 3 == 2 {
            return None;
        }
        let low = h >> 19 & 1 == 0;
        let kbps = *KBPS[usize::from(low)].get((h >> 12 & 15) as usize)?;
        if kbps == 0 {
            return None;
        }
        let rate = *super::RATES.get((h >> 10 & 3) as usize)? >> u32::from(low);
        let mode = h >> 6 & 3;
        Some(Self {
            rate,
            bitrate: u32::from(kbps) * 1000,
            channels: if mode == 3 { 1 } else { 2 },
            crc: h >> 16 & 1 == 0,
            padding: h >> 9 & 1 == 1,
            low,
            bound: match mode {
                1 => 4 * ((h >> 4 & 3) as usize + 1),
                _ => 32,
            },
        })
    }

    /// The whole frame's bytes, the header included.
    #[must_use]
    pub const fn len(&self) -> usize {
        (144 * self.bitrate / self.rate) as usize + self.padding as usize
    }

    /// Whether the frame is no bytes (never).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        false
    }

    /// The subbands that carry sound, and each one's choice of steps.
    fn table(&self) -> &'static [&'static [u16]] {
        if self.low {
            return &LOW;
        }
        // (the standard's own order of asking: bits a channel, then rate)
        match self.bitrate / 1000 / self.channels as u32 {
            ..=48 if self.rate == 32_000 => &FEW[..12],
            ..=48 => &FEW[..8],
            49..=80 => &MANY[..27],
            _ if self.rate == 48_000 => &MANY[..27],
            _ => &MANY,
        }
    }
}

/// How many steps a sample has, by the allocation's number (0: no sound);
/// the list's length says how many bits the number takes.
const ALL: &[u16] = &[
    0, 3, 7, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767, 65535,
];
const MIDDLE: &[u16] = &[
    0, 3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 65535,
];
const UPPER: &[u16] = &[0, 3, 5, 7, 9, 15, 31, 65535];
const TOP: &[u16] = &[0, 3, 5, 65535];
const FEW_LOW: &[u16] = &[
    0, 3, 5, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767,
];
const FEW_HIGH: &[u16] = &[0, 3, 5, 9, 15, 31, 63, 127];
const LOW_LOW: &[u16] = &[
    0, 3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383,
];
const LOW_TOP: &[u16] = &[0, 3, 5, 9];

/// `first` for its count of subbands, `second` for its, and so on.
const fn subbands<const N: usize>(parts: &[(usize, &'static [u16])]) -> [&'static [u16]; N] {
    let mut out: [&'static [u16]; N] = [&[]; N];
    let (mut n, mut k) = (0, 0);
    while k < parts.len() {
        let mut i = 0;
        while i < parts[k].0 {
            out[n] = parts[k].1;
            n += 1;
            i += 1;
        }
        k += 1;
    }
    assert!(n == N);
    out
}

/// Tables 3-B.2b (whole) and 3-B.2a (its first 27).
static MANY: [&[u16]; 30] = subbands(&[(3, ALL), (8, MIDDLE), (12, UPPER), (7, TOP)]);
/// Tables 3-B.2d (whole) and 3-B.2c (its first 8).
static FEW: [&[u16]; 12] = subbands(&[(2, FEW_LOW), (10, FEW_HIGH)]);
/// 13818-3's table B.1.
static LOW: [&[u16]; 30] = subbands(&[(4, LOW_LOW), (7, FEW_HIGH), (19, LOW_TOP)]);

/// A scale factor in Q28: 2 to the (1 - n / 3).
fn scale(n: u32) -> u32 {
    const THIRDS: [u32; 3] = [1 << 29, 426_114_725, 338_207_482];
    // 63 is not a factor; it comes out as next to nothing.
    THIRDS[(n % 3) as usize] >> (n / 3)
}

/// A subband's samples for a third of a frame: how they are read, and what
/// one step of them is.
#[derive(Clone, Copy, Default)]
struct Step {
    /// The steps there are (0: silent).
    steps: u16,
    /// `scale / steps`, shifted up by `up` for its precision.
    by: i32,
    up: u8,
}

impl Step {
    fn new(steps: u16, factor: u32) -> Self {
        let up = steps.ilog2() as u8;
        Self {
            steps,
            // At most 2^29 * 2^up / steps < 2^30.
            by: ((u64::from(scale(factor)) << up) / u64::from(steps)) as i32,
            up,
        }
    }

    /// A step's number as a sample, Q28.
    #[inline(always)]
    fn sample(self, v: u32) -> i32 {
        let middle = 2 * v as i32 + 1 - i32::from(self.steps);
        ((i64::from(middle) * i64::from(self.by)) >> self.up) as i32
    }
}

/// Three samples' numbers.
#[inline(always)]
fn triple(r: &mut Bits<'_>, steps: u16) -> [u32; 3] {
    // Few steps: three samples share one code.
    let bits = match steps {
        3 => 5,
        5 => 7,
        9 => 10,
        _ => {
            let bits = steps.ilog2() + 1;
            return [r.get(bits), r.get(bits), r.get(bits)];
        }
    };
    let (v, n) = (r.get(bits), u32::from(steps));
    // A code past the last is damage: kept a step all the same.
    [v % n, v / n % n, (v / n / n) % n]
}

/// The first Layer II frame in `b` from `from` on whose next header, where
/// it is in `b`, agrees with it.
#[must_use]
pub fn find_frame(b: &[u8], from: usize) -> Option<(usize, Header)> {
    let at = |k: usize| Header::parse(b.get(k..k + 4)?.try_into().ok()?);
    (from..b.len().saturating_sub(3)).find_map(|k| {
        let h = at(k)?;
        let next = k + h.len();
        let whole = next + 4 > b.len()
            || at(next).is_some_and(|n| n.rate == h.rate && n.channels == h.channels);
        whole.then_some((k, h))
    })
}

/// As [`find_frame`], only a frame whose next header is there and agrees:
/// what tells Layer II from any other bytes.
#[must_use]
pub fn next_frame(b: &[u8], from: usize) -> Option<(usize, Header)> {
    find_frame(b, from).filter(|(k, h)| k + h.len() + 4 <= b.len())
}

/// What a frame says before its samples: each subband's step a channel, by
/// thirds of the frame. Once a frame, so built small.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn steps(r: &mut Bits<'_>, table: &[&[u16]], bound: usize, chans: usize) -> [[[Step; 3]; 2]; 30] {
    let mut steps = [[0u16; 2]; 30];
    for (sb, (to, from)) in steps.iter_mut().zip(table).enumerate() {
        let bits = from.len().ilog2();
        let mut read = || from[r.get(bits) as usize % from.len()];
        to[0] = read();
        to[1] = if chans == 2 && sb < bound {
            read()
        } else {
            to[0]
        };
    }
    // Which of a subband's three factors are written.
    let mut which = [[0u8; 2]; 30];
    for (to, steps) in which.iter_mut().zip(&steps).take(table.len()) {
        for c in 0..chans {
            if steps[c] != 0 {
                to[c] = r.get(2) as u8;
            }
        }
    }
    let mut step = [[[Step::default(); 3]; 2]; 30];
    for sb in 0..table.len() {
        for c in 0..chans {
            let n = steps[sb][c];
            if n == 0 {
                continue;
            }
            let first = r.get(6);
            let f = match which[sb][c] {
                0 => [first, r.get(6), r.get(6)],
                1 => {
                    let last = r.get(6);
                    [first, first, last]
                }
                2 => [first; 3],
                _ => {
                    let last = r.get(6);
                    [first, last, last]
                }
            };
            step[sb][c] = f.map(|f| Step::new(n, f));
        }
    }
    step
}

impl Decoder {
    /// One Layer II frame decoded to PCM, a channel each; `None` if it is
    /// none or cut short.
    pub fn layer2(&mut self, frame: &[u8], pcm: &mut [[i16; SAMPLES]; 2]) -> Option<Made> {
        let h = Header::parse(frame.get(..4)?.try_into().ok()?)?;
        let data = frame.get(4 + usize::from(h.crc) * 2..h.len())?;
        let mut r = Bits::new(data);
        let table = h.table();
        let bound = h.bound.min(table.len());
        let chans = h.channels;

        let step = steps(&mut r, table, bound, chans);

        let Self {
            xr, synth, bands, ..
        } = self;
        *bands = [0; 32];
        // Twelve threes of samples, the filter run after each six.
        for half in 0..2 {
            for x in xr.iter_mut().take(chans) {
                x.fill(0);
            }
            for six in 0..6 {
                let third = (half * 6 + six) / 4;
                for (sb, step) in step.iter().enumerate().take(table.len()) {
                    let at = sb * 18 + six * 3;
                    let apart = if sb < bound { chans } else { 1 };
                    for c in 0..apart {
                        let s = step[c][third];
                        if s.steps == 0 {
                            continue;
                        }
                        let v = triple(&mut r, s.steps);
                        for (k, v) in v.into_iter().enumerate() {
                            xr[c][at + k] = s.sample(v);
                            if apart < chans {
                                xr[1][at + k] = step[1][third].sample(v);
                            }
                        }
                    }
                }
            }
            for c in 0..chans {
                for (b, sb) in bands.iter_mut().zip(xr[c].as_chunks::<18>().0) {
                    let sum = sb
                        .iter()
                        .fold(0u32, |a, &v| a.saturating_add(v.unsigned_abs() >> 12));
                    *b = b.saturating_add(sum);
                }
                Synth::granule(&mut synth[c], &xr[c], &mut pcm[c][half * 576..]);
            }
        }
        r.whole().then_some(Made {
            samples: SAMPLES,
            channels: chans,
            rate: h.rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_and_a_step_are_the_standards() {
        // Factor 0 is 2.0, each three on half of it.
        assert_eq!(scale(0), 2 << 28);
        assert_eq!(scale(3), 1 << 28);
        for n in 0..62 {
            let want = 2f64.powf(1.0 - f64::from(n) / 3.0) * f64::from(1 << 28);
            assert!((f64::from(scale(n)) - want).abs() <= 1.0, "{n}");
        }
        for steps in ALL.iter().chain(MIDDLE).copied().filter(|&n| n != 0) {
            for v in [0, u32::from(steps) / 2, u32::from(steps) - 1] {
                let got = f64::from(Step::new(steps, 3).sample(v)) / f64::from(1 << 28);
                let n = f64::from(steps);
                let want = (2.0 * f64::from(v) + 1.0 - n) / n;
                assert!((got - want).abs() < 1e-5, "{steps} {v}: {got} {want}");
            }
        }
    }

    #[test]
    fn a_header_says_its_frame() {
        // 192 kbit/s, 48 kHz, stereo; the same joint from subband 8 on.
        let h = Header::parse([0xFF, 0xFD, 0xA4, 0x00]).unwrap();
        assert_eq!(
            (h.rate, h.bitrate, h.channels, h.len()),
            (48_000, 192_000, 2, 576)
        );
        assert_eq!(h.table().len(), 27);
        assert_eq!(Header::parse([0xFF, 0xFD, 0xA4, 0x50]).unwrap().bound, 8);
        // Layer III's and Layer I's are none.
        assert_eq!(Header::parse([0xFF, 0xFB, 0x90, 0x00]), None);
        assert_eq!(Header::parse([0xFF, 0xFF, 0x90, 0x00]), None);
        for first in [0xFC, 0xFD, 0xF4, 0xF5] {
            for b in 0..=0xFFFFu32 {
                if let Some(h) = Header::parse([0xFF, first, (b >> 8) as u8, b as u8]) {
                    assert!((32..=LONGEST).contains(&h.len()));
                }
            }
        }
    }

    #[test]
    fn any_data_at_all_is_a_frame_or_none() {
        let mut seed = 0x1357_9BDFu32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut d = Box::new(Decoder::new());
        let mut pcm = Box::new([[0; SAMPLES]; 2]);
        let mut made = 0;
        for round in 0..4_000u32 {
            let mut b: Vec<u8> = (0..LONGEST).map(|_| next() as u8).collect();
            b[..2].copy_from_slice(&[0xFF, [0xFC, 0xFD, 0xF4, 0xF5][round as usize % 4]]);
            // Every other header a good one, so that bodies are read too.
            if round % 2 == 0 {
                b[2] = ((1 + next() % 14) << 4 | (next() % 3) << 2) as u8;
                b[3] &= 0xF0;
            }
            b.truncate(next() as usize % (4 * LONGEST));
            made += u32::from(d.layer2(&b, &mut pcm).is_some());
        }
        // Most ask for more samples than they hold: read, and refused.
        assert!(made > 300, "{made}");
    }
}
