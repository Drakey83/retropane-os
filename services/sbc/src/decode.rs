//! SBC's decoder: A2DP's mandatory codec as a sink plays it (R786, the
//! X51v as a phone's Bluetooth speaker). A frame in, PCM out; no
//! allocation, no floating point.
//!
//! Rule 0, per part (vendor way; ours; why it wins):
//! - **Trusting the frame.** Decoders commonly check the sync byte and
//!   decode whatever follows; a bad length or a flipped bit in the scale
//!   factors plays as a burst of noise. Ours checks every field's range and
//!   the frame's CRC before any sample is made, and a frame that fails is
//!   refused whole ([`DecodeError`]): the caller plays silence for it, never
//!   noise, and counts it.
//! - **Dequantizing.** The specification's `((2q + 1) / levels - 1) ×
//!   2^(sf+1)` is a division a sample; the PXA270 has no divide
//!   instruction. Ours multiplies by a reciprocal from a 16-entry table
//!   (one per bit count) and shifts, exact to the same rounding as the
//!   encoder's model of the decoder (`quant_error`), checked for every
//!   level count by a test.
//! - **The synthesis filter.** The specification's: a 16-row matrix into a
//!   160-word history, then the 80-tap window. Ours keeps the history as a
//!   ring (an index moved instead of 144 words copied every block) and the
//!   window is the encoder's own measured prototype (`tools/sbc/probe.py`),
//!   so the encoder and decoder are one filter checked twice; products in
//!   32 x 32 -> 64-bit multiply-accumulates, which the XScale does in one
//!   instruction (SMLAL). The iWMMXt version is R636's measurement, shared
//!   with the encoder.
//! - **Proven** against FFmpeg's decoder on streams FFmpeg's own encoder
//!   wrote (an independent encoder, as a phone's is):
//!   `tools/sbc/decode_check.py`, 44.1 and 48 kHz at 128 to 328 kbit/s.
//!   Measured 2026-12-14: ours is FFmpeg's times 1.0012 (0.01 dB: our
//!   window is the encoder's measured prototype, FFmpeg's the
//!   specification's table) with under 1 LSB left on average after that
//!   gain, the largest difference 19 of 32,767 on a full-scale tone.
//!   The round trip through our encoder is in `tests.rs`.

use super::{Alloc, Mode, SUBBANDS, allocate, needs};

/// Sampling rates a frame names, by its two-bit code.
const RATES: [u32; 4] = [16_000, 32_000, 44_100, 48_000];

/// Loudness allocation's offsets, 4 subbands, per rate code.
const OFFSET4: [[i32; 4]; 4] = [[-1, 0, 0, 0], [-2, 0, 0, 1], [-2, 0, 0, 1], [-2, 0, 0, 1]];

/// Loudness allocation's offsets, 8 subbands, per rate code.
const OFFSET8: [[i32; 8]; 4] = [
    [-2, 0, 0, 0, 0, 0, 0, 1],
    [-3, 0, 0, 0, 0, 0, 1, 2],
    [-4, 0, 0, 0, 0, 0, 1, 2],
    [-4, 0, 0, 0, 0, 0, 1, 2],
];

/// The subband samples' fraction bits (the encoder's).
const FRAC: u32 = super::FRAC;

/// `round(2^32 / (2^nb - 1))` for `nb` bits, 1 to 16 (index 0 unused):
/// the dequantizer's reciprocals.
const RECIP: [u64; 17] = {
    let mut t = [0u64; 17];
    let mut nb = 1;
    while nb <= 16 {
        let levels = (1u64 << nb) - 1;
        t[nb] = ((1u64 << 32) + levels / 2) / levels;
        nb += 1;
    }
    t
};

/// The synthesis matrix for 8 subbands, `cos((i + 1/2)(k + 4)π/8)` in
/// Q14, 16 rows of 8.
const N8: [[i32; 8]; 16] = {
    let mut n = [[0i32; 8]; 16];
    let mut k = 0;
    while k < 16 {
        let mut i = 0;
        while i < 8 {
            // (2i + 1)(k + 4) sixteenths of π: the angle in 32nds of a turn
            let a = ((2 * i + 1) * (k + 4)) % 32;
            n[k][i] = COS32[a];
            i += 1;
        }
        k += 1;
    }
    n
};

/// `cos(2πa/32)` in Q14, a = 0..32 (the 8-subband matrix's angles).
const COS32: [i32; 32] = [
    16384, 16069, 15137, 13623, 11585, 9102, 6270, 3196, 0, -3196, -6270, -9102, -11585, -13623,
    -15137, -16069, -16384, -16069, -15137, -13623, -11585, -9102, -6270, -3196, 0, 3196, 6270,
    9102, 11585, 13623, 15137, 16069,
];

/// One frame's header, read and checked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Header {
    /// Samples a second.
    pub rate: u32,
    /// The rate's two-bit code.
    pub rate_code: u8,
    /// Blocks: 4, 8, 12 or 16.
    pub blocks: u8,
    /// The channel mode.
    pub mode: Mode,
    /// The allocation.
    pub alloc: Alloc,
    /// Subbands: 4 or 8.
    pub subbands: u8,
    /// The bitpool.
    pub bitpool: u8,
}

impl Header {
    /// Reads a frame's first three bytes: `None` unless the sync byte is
    /// SBC's and every field is one a frame can carry.
    #[must_use]
    pub fn read(b: &[u8]) -> Option<Self> {
        if b.len() < 4 || b[0] != 0x9C {
            return None;
        }
        let rate_code = b[1] >> 6;
        let blocks = 4 * ((b[1] >> 4 & 3) + 1);
        let mode = match b[1] >> 2 & 3 {
            0 => Mode::Mono,
            1 => Mode::Dual,
            2 => Mode::Stereo,
            _ => Mode::Joint,
        };
        let alloc = if b[1] & 2 != 0 {
            Alloc::Snr
        } else {
            Alloc::Loudness
        };
        let subbands = if b[1] & 1 != 0 { 8 } else { 4 };
        let h = Self {
            rate: RATES[usize::from(rate_code)],
            rate_code,
            blocks,
            mode,
            alloc,
            subbands,
            bitpool: b[2],
        };
        let max = match mode {
            Mode::Mono | Mode::Dual => 16 * u32::from(subbands),
            Mode::Stereo | Mode::Joint => 32 * u32::from(subbands),
        };
        (h.bitpool >= 2 && u32::from(h.bitpool) <= max).then_some(h)
    }

    /// The frame's length in bytes.
    #[must_use]
    pub const fn frame_len(&self) -> usize {
        let b = self.blocks as usize;
        let pool = self.bitpool as usize;
        let nsb = self.subbands as usize;
        let ch = self.mode.channels();
        let data_bits = match self.mode {
            Mode::Mono | Mode::Dual => b * ch * pool,
            Mode::Stereo => b * pool,
            Mode::Joint => nsb + b * pool,
        };
        4 + 4 * nsb * ch / 8 + data_bits.div_ceil(8)
    }

    /// PCM samples the frame makes, per channel.
    #[must_use]
    pub const fn samples(&self) -> usize {
        self.blocks as usize * self.subbands as usize
    }
}

/// Why a frame wasn't decoded (the caller plays silence for it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DecodeError {
    /// No SBC sync byte, or a field out of its range.
    Header,
    /// Fewer bytes than the header says the frame holds.
    Short,
    /// The header's CRC doesn't match: a damaged frame.
    Crc,
    /// A setting this decoder doesn't play (4 subbands: their prototype is
    /// still to be measured, R786).
    Unsupported,
    /// `out` is shorter than the frame's samples times its channels.
    Size,
}

/// Bits in, most significant first, with the CRC over the bits marked.
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    crc: u8,
}

impl Reader<'_> {
    fn get(&mut self, width: u32, crc: bool) -> u32 {
        let mut v = 0u32;
        for _ in 0..width {
            let bit = u32::from(self.b[self.at / 8] >> (7 - self.at % 8) & 1);
            if crc {
                let top = u32::from(self.crc >> 7);
                self.crc <<= 1;
                if top ^ bit == 1 {
                    self.crc ^= 0x1D;
                }
            }
            v = v << 1 | bit;
            self.at += 1;
        }
        v
    }
}

/// The value a decoder rebuilds for `q` of `nb` bits at scale factor `sf`
/// (Q4 sample units): `((2q + 1) / (2^nb - 1) - 1) × 2^(sf+1)`, by the
/// reciprocal table, rounded as the encoder's model of it.
fn dequant(q: u32, nb: u32, sf: u32) -> i32 {
    let shift = sf + 1 + FRAC;
    // (2q + 1) × 2^shift / levels, in 32.32 fixed point, rounded
    let num = u64::from(2 * q + 1) << shift;
    let v = (num * RECIP[nb as usize] + (1 << 31)) >> 32;
    v as i32 - (1 << shift)
}

#[cfg(test)]
pub(crate) fn dequant_for_test(q: u32, nb: u32, sf: u32) -> i32 {
    dequant(q, nb, sf)
}

/// One decoder: the synthesis filter's history per channel.
#[derive(Clone, Debug)]
pub struct Decoder {
    /// The specification's V, 160 words a channel, as a ring.
    v: [[i32; 160]; 2],
    /// Where V's newest 16 words start (moves down 16 each block).
    top: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Silence before.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            v: [[0; 160]; 2],
            top: 0,
        }
    }

    /// Decodes one frame from the start of `frame` into `out`
    /// (interleaved when two channels): the header and the frame's length
    /// in bytes (the next frame starts there).
    ///
    /// # Errors
    /// [`DecodeError`]: nothing is written to `out` and the filter is
    /// unchanged, so the caller plays silence and goes on.
    pub fn decode(
        &mut self,
        frame: &[u8],
        out: &mut [i16],
    ) -> Result<(Header, usize), DecodeError> {
        let h = Header::read(frame).ok_or(DecodeError::Header)?;
        if h.subbands != 8 {
            return Err(DecodeError::Unsupported);
        }
        let len = h.frame_len();
        if frame.len() < len {
            return Err(DecodeError::Short);
        }
        let ch = h.mode.channels();
        let nsb = usize::from(h.subbands);
        let blocks = usize::from(h.blocks);
        if out.len() < h.samples() * ch {
            return Err(DecodeError::Size);
        }
        let mut r = Reader {
            b: &frame[..len],
            at: 8,
            crc: 0x0F,
        };
        r.get(16, true); // the rate, blocks, mode, allocation, subbands and bitpool
        let crc = r.get(8, false) as u8;
        let mut join = 0u8;
        if h.mode == Mode::Joint {
            join = (r.get(nsb as u32, true) << (8 - nsb)) as u8;
        }
        let mut scale = [[0u8; SUBBANDS]; 2];
        for row in scale.iter_mut().take(ch) {
            for s in row.iter_mut().take(nsb) {
                *s = r.get(4, true) as u8;
            }
        }
        if r.crc != crc {
            return Err(DecodeError::Crc);
        }
        let offsets: &[i32] = if nsb == 8 {
            &OFFSET8[usize::from(h.rate_code)]
        } else {
            &OFFSET4[usize::from(h.rate_code)]
        };
        let need = needs(&scale, ch, h.alloc, offsets);
        let mut bits = [[0i32; SUBBANDS]; 2];
        let pool = i32::from(h.bitpool);
        if h.mode == Mode::Dual {
            let mut one = [[0i32; SUBBANDS]; 2];
            for c in 0..2 {
                allocate(&[need[c], [0; SUBBANDS]], 1, nsb, pool, &mut one);
                bits[c] = one[0];
            }
        } else {
            allocate(&need, ch, nsb, pool, &mut bits);
        }
        for blk in 0..blocks {
            let mut sb = [[0i32; SUBBANDS]; 2];
            for c in 0..ch {
                for k in 0..nsb {
                    let nb = bits[c][k] as u32;
                    if nb > 0 {
                        let q = r.get(nb, false);
                        sb[c][k] = dequant(q, nb, u32::from(scale[c][k]));
                    }
                }
            }
            if h.mode == Mode::Joint {
                for k in 0..nsb {
                    if join & (0x80 >> k) != 0 {
                        let (m, s) = (sb[0][k], sb[1][k]);
                        sb[0][k] = m + s;
                        sb[1][k] = m - s;
                    }
                }
            }
            self.top = (self.top + 160 - 16) % 160;
            for (c, s) in sb.iter().enumerate().take(ch) {
                let mut pcm = [0i16; SUBBANDS];
                self.synthesize(c, s, &mut pcm);
                for (j, &p) in pcm.iter().enumerate() {
                    out[(blk * nsb + j) * ch + c] = p;
                }
            }
        }
        Ok((h, len))
    }

    /// One block of one channel: 8 subband samples (Q4) in, 8 PCM samples
    /// out, the history's newest 16 words already made room for.
    fn synthesize(&mut self, c: usize, s: &[i32; SUBBANDS], out: &mut [i16; SUBBANDS]) {
        let v = &mut self.v[c];
        let top = self.top;
        for (k, row) in N8.iter().enumerate() {
            let acc: i64 = row
                .iter()
                .zip(s)
                .map(|(&n, &x)| i64::from(n) * i64::from(x))
                .sum();
            // Q14 × Q4 = Q18, kept at Q4
            v[(top + k) % 160] = ((acc + (1 << 13)) >> 14) as i32;
        }
        // U from V: words i·32 + j and i·32 + 24 + j of V, for i 0..5
        for (j, o) in out.iter_mut().enumerate() {
            let mut acc = 0i64;
            for i in 0..10 {
                // W[j + 8i] = U[j + 8i] × D[j + 8i]; U's word j + 8i is V's
                // (j + 8i) / 16 · 32 + (j + 8i) % 16, the second half of each
                // 16 shifted by 16 more
                let u = j + 8 * i;
                let vi = u / 16 * 32 + if u % 16 < 8 { u % 16 } else { u % 16 + 16 };
                acc += i64::from(v[(top + vi) % 160]) * i64::from(super::PROTO[u]);
            }
            // D = -8 × C (C the prototype in Q17; the sign measured: +8
            // played the signal inverted, 73 samples late, the codec's
            // delay): Q4 × Q17 × 8 → Q0 is a right shift of 4 + 17 - 3
            let x = (-acc + (1 << 17)) >> 18;
            *o = x.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
        }
    }
}
