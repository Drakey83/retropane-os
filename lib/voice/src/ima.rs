//! IMA ADPCM (Microsoft's WAV format 0x0011): 4 bits a sample in blocks
//! that each restate their first sample and step, so each decodes alone
//! and a damaged one costs only itself.
//!
//! The standard's encoder picks each code by shifting the difference, one
//! sample at a time. Ours searches: a beam of [`BEAM`] paths through the
//! whole block, each extended by all sixteen codes a sample, the paths
//! with the least squared error kept (one per decoder state), the best
//! traced back at the block's end. The decoder can't tell it from the
//! standard's, and it measures 0.9 dB cleaner on voice-like sound
//! (`the_beam_beats_the_standard_encoder`); a wider beam gains little
//! more (8: +1.0 dB, 16: +1.1 dB, measured 2026-12-17) for twice the work.

/// Bytes per mono block written: a 4-byte header and 508 bytes of codes.
pub const BLOCK: usize = 512;
/// Samples per mono block: the header's, and two per code byte.
pub const SAMPLES: usize = samples_per_block(BLOCK, 1);
/// Paths the encoder keeps.
pub const BEAM: usize = 4;

/// Samples a channel in a block of `align` bytes for `channels` (1 or 2);
/// 0 for a size the format can't have.
#[must_use]
pub const fn samples_per_block(align: usize, channels: usize) -> usize {
    if channels == 0
        || channels > 2
        || align <= 4 * channels
        || !(align - 4 * channels).is_multiple_of(4 * channels)
    {
        return 0;
    }
    (align - 4 * channels) * 2 / channels + 1
}

/// The quantizer's steps.
const STEP: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// How a code moves the step.
const INDEX: [i8; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

/// One channel's decoder state: the last sample and the step's place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Channel {
    sample: i32,
    index: u8,
}

impl Channel {
    /// The state a block header states.
    #[must_use]
    pub fn from_header(h: [u8; 4]) -> Self {
        Self {
            sample: i32::from(i16::from_le_bytes([h[0], h[1]])),
            index: h[2].min(88),
        }
    }

    /// The header for a block starting from this state.
    #[must_use]
    pub fn header(&self) -> [u8; 4] {
        let s = (self.sample as i16).to_le_bytes();
        [s[0], s[1], self.index, 0]
    }

    /// The sample `code` decodes to, the state moved on.
    pub fn decode(&mut self, code: u8) -> i16 {
        (self.sample, self.index) = step(self.sample, self.index, code);
        self.sample as i16
    }
}

/// The decoder's step: from `sample` at step `index`, code `code`.
#[inline]
fn step(sample: i32, index: u8, code: u8) -> (i32, u8) {
    let st = STEP[usize::from(index)];
    let mut diff = st >> 3;
    if code & 4 != 0 {
        diff += st;
    }
    if code & 2 != 0 {
        diff += st >> 1;
    }
    if code & 1 != 0 {
        diff += st >> 2;
    }
    let s = if code & 8 != 0 {
        sample - diff
    } else {
        sample + diff
    };
    let i = (i32::from(index) + i32::from(INDEX[usize::from(code & 15)])).clamp(0, 88);
    (s.clamp(-32_768, 32_767), i as u8)
}

/// One path's end: its decoder state and squared error so far.
#[derive(Clone, Copy, Default)]
struct Path {
    ch: Channel,
    err: u64,
}

/// The beam encoder's working room (8 KB of traceback: kept in the
/// recorder, never on a small stack).
pub struct Encoder {
    /// The step's place carried from block to block.
    index: u8,
    /// For each coded sample and kept path: the path it came from and the
    /// code that extended it.
    back: [[(u8, u8); BEAM]; SAMPLES - 1],
}

impl Default for Encoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Encoder {
    /// A fresh encoder.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            index: 0,
            back: [[(0, 0); BEAM]; SAMPLES - 1],
        }
    }

    /// Encodes one mono block: `pcm` ([`SAMPLES`] samples; fewer are
    /// padded with the last) into `out`.
    pub fn block(&mut self, pcm: &[i16], out: &mut [u8; BLOCK]) {
        let last = pcm.last().copied().unwrap_or(0);
        let at = |k: usize| pcm.get(k).copied().unwrap_or(last);
        // The header states the first sample exactly.
        let start = Channel {
            sample: i32::from(at(0)),
            index: self.index,
        };
        out[..4].copy_from_slice(&start.header());
        let mut beam = [Path::default(); BEAM];
        beam[0].ch = start;
        let mut live = 1;
        for (t, back) in self.back.iter_mut().enumerate() {
            let want = i32::from(at(t + 1));
            let mut next = [Path {
                ch: Channel::default(),
                err: u64::MAX,
            }; BEAM];
            let mut from = [(0u8, 0u8); BEAM];
            let mut kept = 0;
            for (p, path) in beam.iter().enumerate().take(live) {
                for code in 0..16u8 {
                    let (s, i) = step(path.ch.sample, path.ch.index, code);
                    let e = path.err + u64::from((s - want).unsigned_abs()).pow(2);
                    let ch = Channel {
                        sample: s,
                        index: i,
                    };
                    // one path per decoder state: a worse one to the same
                    // state can never catch up
                    if let Some(k) = next[..kept].iter().position(|q| q.ch == ch) {
                        if e < next[k].err {
                            next[k].err = e;
                            from[k] = (p as u8, code);
                        }
                        continue;
                    }
                    if kept < BEAM {
                        next[kept] = Path { ch, err: e };
                        from[kept] = (p as u8, code);
                        kept += 1;
                    } else {
                        let (w, worst) = next
                            .iter()
                            .enumerate()
                            .max_by_key(|(_, q)| q.err)
                            .map(|(w, q)| (w, q.err))
                            .unwrap_or((0, 0));
                        if e < worst {
                            next[w] = Path { ch, err: e };
                            from[w] = (p as u8, code);
                        }
                    }
                }
            }
            beam = next;
            live = kept;
            *back = from;
        }
        // the best path, traced back
        let mut k = beam[..live]
            .iter()
            .enumerate()
            .min_by_key(|(_, q)| q.err)
            .map_or(0, |(k, _)| k);
        self.index = beam[k].ch.index;
        let codes = &mut out[4..];
        for t in (0..SAMPLES - 1).rev() {
            let (p, code) = self.back[t][k];
            let b = &mut codes[t / 2];
            *b = if t % 2 == 0 {
                (*b & 0xF0) | code
            } else {
                (*b & 0x0F) | code << 4
            };
            k = usize::from(p);
        }
    }
}

/// A block decoded a piece at a time (a block may hold more samples than
/// the caller has room for: a PC's 44.1 kHz recordings hold 4,089).
#[derive(Clone, Copy, Debug, Default)]
pub struct Reader {
    chs: [Channel; 2],
    /// Samples a channel already given from this block.
    done: usize,
}

impl Reader {
    /// A reader before its first block.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            chs: [Channel {
                sample: 0,
                index: 0,
            }; 2],
            done: 0,
        }
    }

    /// Readies it for a new block.
    pub fn start(&mut self) {
        self.done = 0;
    }

    /// The next piece of `block` (`channels` 1 or 2) into `out` (one
    /// slice a channel, each at least `room` long, `room` at least 9):
    /// samples a channel, 0 at the block's end or for a block the format
    /// can't have.
    pub fn piece(
        &mut self,
        block: &[u8],
        channels: usize,
        out: &mut [&mut [i16]],
        room: usize,
    ) -> usize {
        let total = samples_per_block(block.len(), channels);
        if total == 0 || out.len() < channels || room < 9 || out.iter().any(|o| o.len() < room) {
            return 0;
        }
        let mut n = 0;
        if self.done == 0 {
            for c in 0..channels {
                let h = &block[4 * c..4 * c + 4];
                self.chs[c] = Channel::from_header([h[0], h[1], h[2], h[3]]);
                out[c][0] = self.chs[c].sample as i16;
            }
            n = 1;
        }
        // whole groups of eight samples (four code bytes a channel)
        let groups = ((room - n) / 8).min((total - (self.done + n)) / 8);
        let codes = &block[4 * channels..];
        let g0 = (self.done + n - 1) / 8;
        for g in 0..groups {
            let base = (g0 + g) * 4 * channels;
            for c in 0..channels {
                for k in 0..4 {
                    let b = codes[base + 4 * c + k];
                    let at = n + g * 8 + 2 * k;
                    out[c][at] = self.chs[c].decode(b & 15);
                    out[c][at + 1] = self.chs[c].decode(b >> 4);
                }
            }
        }
        n += groups * 8;
        self.done += n;
        n
    }
}

/// The standard's encoder (the shift approximation), for the comparison.
#[cfg(test)]
pub(crate) fn encode_standard(ch: &mut Channel, want: i16) -> u8 {
    let st = STEP[usize::from(ch.index)];
    let mut diff = i32::from(want) - ch.sample;
    let mut code = 0u8;
    if diff < 0 {
        code = 8;
        diff = -diff;
    }
    let mut s = st;
    for bit in [4u8, 2, 1] {
        if diff >= s {
            code |= bit;
            diff -= s;
        }
        s >>= 1;
    }
    ch.decode(code);
    code
}
