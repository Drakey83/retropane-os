//! Voice recording (ADR-0032 S5): the microphone's frames to a WAV file a
//! block at a time, and back.
//!
//! **Rule 0.** Windows Mobile's Notes kept voice at 8 kHz in GSM 6.10
//! (13 kbit/s, telephone sound); a phone today keeps AAC or Opus, which
//! the X51v could only encode with a large codec and much of its CPU. Ours
//! keeps 22.05 kHz voice (an 8 kHz band, twice Windows Mobile's) in IMA
//! ADPCM at 89 kbit/s, 4:1, for a few percent of the CPU, and Windows
//! Mobile, every PC and every phone play the files. The halving filter is
//! a minimax halfband fitted offline (`tools/numerics/voice_halfband.py`:
//! 39 taps, 10 multiplies an output, -90 dB outside the band where the
//! textbook's windowed sincs of that size reach -54 dB (Hamming) and
//! -67 dB (Kaiser, beta 6), measured there), and the encoder searches
//! a beam of paths through each block where the standard's picks code by
//! code ([`ima`]).
//!
//! A file is playable while it is written: its data length stays 0 (read
//! as "to the file's end") until [`header`] is written again at the end,
//! so a recording cut off by a flat battery keeps all its whole blocks.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod ima;
pub mod old;

pub use ima::{BLOCK, SAMPLES};

/// The recording's rate.
pub const RATE: u32 = 22_050;
/// The WAV format tag.
pub const FORMAT: u16 = 0x0011;
/// Bytes before the first block.
pub const HEADER: usize = 60;

/// The halfband's taps beside the centre (Q20; odd offsets 1, 3,..., 19
/// from it; the centre is one half, the even offsets nothing), from
/// `tools/numerics/voice_halfband.py`.
const TAPS: [i32; 10] = [
    330_551, -101_920, 52_213, -29_260, 16_281, -8_584, 4_133, -1_739, 594, -139,
];
/// Input samples the filter spans.
const SPAN: usize = 4 * TAPS.len() - 1;

/// The 2:1 decimator: 44.1 kHz in, 22.05 kHz out.
#[derive(Clone, Copy)]
pub struct Halfband {
    hist: [i16; SPAN],
    /// Where the next sample goes (a ring).
    at: usize,
    /// Odd or even input: an output every second.
    odd: bool,
}

impl Default for Halfband {
    fn default() -> Self {
        Self::new()
    }
}

impl Halfband {
    /// A silent start.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            hist: [0; SPAN],
            at: 0,
            odd: false,
        }
    }

    /// One 44.1 kHz sample in; every second one gives a 22.05 kHz sample.
    pub fn push(&mut self, s: i16) -> Option<i16> {
        self.hist[self.at] = s;
        self.at = (self.at + 1) % SPAN;
        self.odd = !self.odd;
        if self.odd {
            return None;
        }
        // the ring's oldest is at `at`; the centre is SPAN / 2 later
        let get = |k: usize| i64::from(self.hist[(self.at + k) % SPAN]);
        let c = SPAN / 2;
        let mut acc = get(c) << 19;
        for (j, &t) in TAPS.iter().enumerate() {
            let d = 2 * j + 1;
            acc += i64::from(t) * (get(c - d) + get(c + d));
        }
        Some(((acc + (1 << 19)) >> 20).clamp(-32_768, 32_767) as i16)
    }
}

/// The WAV header for `samples` recorded in `blocks` blocks (both 0 while
/// recording: the data then runs to the file's end).
#[must_use]
pub fn header(samples: u32, blocks: u32) -> [u8; HEADER] {
    let data = blocks * BLOCK as u32;
    let mut h = [0u8; HEADER];
    let mut put = |at: usize, b: &[u8]| h[at..at + b.len()].copy_from_slice(b);
    put(0, b"RIFF");
    put(
        4,
        &(if blocks == 0 {
            0
        } else {
            HEADER as u32 - 8 + data
        })
        .to_le_bytes(),
    );
    put(8, b"WAVEfmt ");
    put(16, &20u32.to_le_bytes());
    put(20, &FORMAT.to_le_bytes());
    put(22, &1u16.to_le_bytes());
    put(24, &RATE.to_le_bytes());
    // bytes a second: blocks a second times the block
    put(
        28,
        &((u64::from(RATE) * BLOCK as u64 / SAMPLES as u64) as u32).to_le_bytes(),
    );
    put(32, &(BLOCK as u16).to_le_bytes());
    put(34, &4u16.to_le_bytes());
    put(36, &2u16.to_le_bytes());
    put(38, &(SAMPLES as u16).to_le_bytes());
    put(40, b"fact");
    put(44, &4u32.to_le_bytes());
    put(48, &samples.to_le_bytes());
    put(52, b"data");
    put(56, &data.to_le_bytes());
    h
}

/// The peak level of the sound since the last look, for the meter.
#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    peak: u16,
}

impl Meter {
    fn see(&mut self, s: i16) {
        self.peak = self.peak.max(s.unsigned_abs());
    }

    /// The peak since the last call in dBFS steps from -60 (0) to 0 (60),
    /// and starts again.
    pub fn take(&mut self) -> u8 {
        let p = core::mem::take(&mut self.peak);
        // 20 log10(p / 32768): whole dB from the bit length and a table
        // of the top bits' fractions
        if p == 0 {
            return 0;
        }
        let bits = 16 - p.leading_zeros() as i32; // p in [2^(bits-1), 2^bits)
        let frac = (u32::from(p) << (16 - bits)) >> 12; // 8..=15: the top four bits
        // 20 log10((frac + 0.5) / 16) for frac 8..15 (each bin's centre), rounded
        const DB: [i32; 8] = [-5, -5, -4, -3, -2, -1, -1, 0];
        let db = (bits - 15) * 6 + DB[(frac - 8) as usize] + 60;
        db.clamp(0, 60) as u8
    }
}

/// The recorder: the microphone's frames in, blocks out.
pub struct Recorder {
    half: Halfband,
    enc: ima::Encoder,
    pcm: [i16; SAMPLES],
    n: usize,
    meter: Meter,
    samples: u32,
    blocks: u32,
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Recorder {
    /// A fresh recording.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            half: Halfband::new(),
            enc: ima::Encoder::new(),
            pcm: [0; SAMPLES],
            n: 0,
            meter: Meter { peak: 0 },
            samples: 0,
            blocks: 0,
        }
    }

    /// The I2S frames received (the left channel, the microphone's, in
    /// each frame's low half); each block filled goes to `out`.
    pub fn push(&mut self, frames: &[u32], out: &mut impl FnMut(&[u8; BLOCK])) {
        for &f in frames {
            let s = f as u16 as i16;
            self.meter.see(s);
            if let Some(v) = self.half.push(s) {
                self.pcm[self.n] = v;
                self.n += 1;
                if self.n == SAMPLES {
                    self.flush(out);
                }
            }
        }
    }

    fn flush(&mut self, out: &mut impl FnMut(&[u8; BLOCK])) {
        let mut b = [0u8; BLOCK];
        self.enc.block(&self.pcm[..self.n], &mut b);
        self.samples += self.n as u32;
        self.blocks += 1;
        self.n = 0;
        out(&b);
    }

    /// Ends it: the last part block to `out`, and the header to write
    /// over the first [`HEADER`] bytes.
    pub fn finish(&mut self, out: &mut impl FnMut(&[u8; BLOCK])) -> [u8; HEADER] {
        if self.n > 0 {
            self.flush(out);
        }
        header(self.samples, self.blocks)
    }

    /// The level meter's reading ([`Meter::take`]).
    pub fn level(&mut self) -> u8 {
        self.meter.take()
    }

    /// Seconds recorded so far, in tenths.
    #[must_use]
    pub fn tenths(&self) -> u32 {
        (self.samples + self.n as u32) / (RATE / 10)
    }
}

#[cfg(test)]
mod tests;
