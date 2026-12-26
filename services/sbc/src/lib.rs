//! SBC, A2DP's mandatory codec: a fixed-point encoder for the X51v's
//! audio service at 44.1 kHz (ADR-0032; ADR-0033 R5), 8 subbands, every
//! block count, channel mode and allocation. No allocation and no floating
//! point: PCM in, one frame out.
//!
//! Rule 0, per part (vendor way; ours; why it wins):
//! - **The prototype filter.** Encoders copy the specification's 80-tap
//!   table (Windows Mobile's `sbc.dll` keeps it in Q19 and Q15). Ours was
//!   measured: `tools/sbc/probe.py` writes frames each carrying one
//!   subband impulse, decodes them with an independent decoder (ffmpeg's)
//!   and fits the 80 taps by least squares against the specification's
//!   synthesis (0.55 rms against a peak of 18,618: rounding); every tap's
//!   magnitude matches Windows Mobile's table within 6.3 of its units. Two
//!   independent sources agree, and nothing was typed from memory.
//! - **The bitpool per frame.** A fixed-bitpool encoder can't react to a
//!   busy air. Every SBC frame carries its own bitpool and the sink plays
//!   any inside the range A2DP agreed (`rp_bt::avdtp`), so
//!   [`Config::bitpool`] may change frame to frame: high quality (53)
//!   while the air is clear, lower while Wi-Fi shares it.
//! - **Joint stereo per subband** by the scale factors' sum, the
//!   specification's own test, so a near-mono subband costs half.
//! - **Fixed point** sized for the XScale: the window's products in 32
//!   bits summed in 64, a Q4 subband sample, the quantiser exact in
//!   integers. The iWMMXt version and its cost on the device are ADR-0033
//!   R5's measurement (R636).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// Subbands (A2DP's sinks all take 8).
pub const SUBBANDS: usize = 8;
/// The prototype's length.
const TAPS: usize = 10 * SUBBANDS;
/// The longest frame: 16 blocks, two channels, bitpool 250 a channel.
pub const MAX_FRAME: usize = 4 + 8 + 16 * 2 * 250 / 8 + 1;

/// The prototype filter in Q17, natural order (`tools/sbc/probe.py`).
const PROTO: [i32; TAPS] = [
    0, 21, 45, 73, 108, 150, 194, 234, 264, 276, //
    262, 212, 119, -23, -216, -459, 743, 1054, 1372, 1673, //
    1923, 2088, 2129, 2010, 1698, 1163, 384, -645, -1922, -3426, //
    -5128, -6980, 8924, 10890, 12805, 14593, 16176, 17489, 18472, 19081, //
    19285, 19081, 18472, 17489, 16176, 14593, 12805, 10890, -8924, -6980, //
    -5128, -3426, -1922, -645, 384, 1163, 1698, 2010, 2129, 2088, //
    1923, 1673, 1372, 1054, -743, -459, -216, -23, 119, 212, //
    262, 276, 264, 234, 194, 150, 108, 73, 45, 21,
];

/// The analysis matrix, cos((k + 1/2)(i - 4)π/8), Q14.
const COS: [[i32; 16]; SUBBANDS] = [
    [
        11585, 13623, 15137, 16069, 16384, 16069, 15137, 13623, 11585, 9102, 6270, 3196, 0, -3196,
        -6270, -9102,
    ],
    [
        -11585, -3196, 6270, 13623, 16384, 13623, 6270, -3196, -11585, -16069, -15137, -9102, 0,
        9102, 15137, 16069,
    ],
    [
        -11585, -16069, -6270, 9102, 16384, 9102, -6270, -16069, -11585, 3196, 15137, 13623, 0,
        -13623, -15137, -3196,
    ],
    [
        11585, -9102, -15137, 3196, 16384, 3196, -15137, -9102, 11585, 13623, -6270, -16069, 0,
        16069, 6270, -13623,
    ],
    [
        11585, 9102, -15137, -3196, 16384, -3196, -15137, 9102, 11585, -13623, -6270, 16069, 0,
        -16069, 6270, 13623,
    ],
    [
        -11585, 16069, -6270, -9102, 16384, -9102, -6270, 16069, -11585, -3196, 15137, -13623, 0,
        13623, -15137, 3196,
    ],
    [
        -11585, 3196, 6270, -13623, 16384, -13623, 6270, 3196, -11585, 16069, -15137, 9102, 0,
        -9102, 15137, -16069,
    ],
    [
        11585, -13623, 15137, -16069, 16384, -16069, 15137, -13623, 11585, -9102, 6270, -3196, 0,
        3196, -6270, 9102,
    ],
];

/// Loudness allocation's offsets at 44.1 kHz, 8 subbands.
const OFFSET8: [i32; SUBBANDS] = [-4, 0, 0, 0, 0, 0, 1, 2];

/// The subband samples' fraction bits.
const FRAC: u32 = 4;

/// Channel modes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// One channel.
    Mono,
    /// Two channels coded apart, a bitpool each.
    Dual,
    /// Two channels sharing the bitpool.
    Stereo,
    /// Stereo with mid and side per subband where it saves bits.
    Joint,
}

impl Mode {
    /// Channels.
    #[must_use]
    pub const fn channels(self) -> usize {
        match self {
            Self::Mono => 1,
            _ => 2,
        }
    }
}

/// Bit allocation methods.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Alloc {
    /// Weighted by hearing (the default).
    Loudness,
    /// By the scale factors alone.
    Snr,
}

/// One frame's settings (44.1 kHz, 8 subbands).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Config {
    /// Blocks: 4, 8, 12 or 16.
    pub blocks: u8,
    /// The channel mode.
    pub mode: Mode,
    /// The allocation.
    pub alloc: Alloc,
    /// The bitpool (2 to 16 × subbands in mono and dual, to A2DP's 250 in
    /// stereo): may change every frame.
    pub bitpool: u8,
}

impl Config {
    /// From A2DP's agreed codec bytes (`rp_bt::avdtp::Sbc`): the channel
    /// mode and block bits, the allocation bit, and the bitpool to start
    /// at (the range's top). `None` unless 44.1 kHz, 8 subbands and one
    /// bit in each field.
    #[must_use]
    pub fn from_a2dp(freq_mode: u8, blocks_bands: u8, bitpool: u8) -> Option<Self> {
        if freq_mode & 0xF0 != 0x20 || blocks_bands & 0x0C != 0x04 {
            return None;
        }
        let mode = match freq_mode & 0x0F {
            8 => Mode::Mono,
            4 => Mode::Dual,
            2 => Mode::Stereo,
            1 => Mode::Joint,
            _ => return None,
        };
        let blocks = match blocks_bands & 0xF0 {
            0x80 => 4,
            0x40 => 8,
            0x20 => 12,
            0x10 => 16,
            _ => return None,
        };
        let alloc = match blocks_bands & 0x03 {
            1 => Alloc::Loudness,
            2 => Alloc::Snr,
            _ => return None,
        };
        Some(Self {
            blocks,
            mode,
            alloc,
            bitpool,
        })
    }

    /// PCM samples a frame takes, per channel.
    #[must_use]
    pub const fn samples(&self) -> usize {
        self.blocks as usize * SUBBANDS
    }

    /// The frame's length in bytes.
    #[must_use]
    pub const fn frame_len(&self) -> usize {
        let b = self.blocks as usize;
        let pool = self.bitpool as usize;
        let ch = self.mode.channels();
        let data_bits = match self.mode {
            Mode::Mono | Mode::Dual => b * ch * pool,
            Mode::Stereo => b * pool,
            Mode::Joint => SUBBANDS + b * pool,
        };
        4 + 4 * SUBBANDS * ch / 8 + data_bits.div_ceil(8)
    }

    /// Whether the settings are ones a frame can carry.
    #[must_use]
    pub const fn valid(&self) -> bool {
        let max = match self.mode {
            Mode::Mono | Mode::Dual => 16 * SUBBANDS,
            // SBC's 32 × subbands, A2DP's 250
            Mode::Stereo | Mode::Joint => 250,
        };
        matches!(self.blocks, 4 | 8 | 12 | 16) && self.bitpool >= 2 && self.bitpool as usize <= max
    }
}

/// Bits out, most significant first, with the CRC over the bits marked.
struct Writer<'a> {
    out: &'a mut [u8],
    at: usize,
    crc: u8,
}

impl Writer<'_> {
    fn put(&mut self, v: u32, width: u32, crc: bool) {
        for i in (0..width).rev() {
            let b = (v >> i) & 1;
            if crc {
                let top = u32::from(self.crc >> 7);
                self.crc <<= 1;
                if top ^ b == 1 {
                    self.crc ^= 0x1D;
                }
            }
            if b == 1 {
                self.out[self.at / 8] |= 0x80 >> (self.at % 8);
            }
            self.at += 1;
        }
    }
}

/// The specification's bit allocation over `need` (`ch` channels sharing
/// the pool: 1 for mono and each channel of dual, 2 for stereo), `nsb`
/// subbands (4 or 8: the decoder's; the encoder's are 8).
fn allocate(
    need: &[[i32; SUBBANDS]; 2],
    ch: usize,
    nsb: usize,
    bitpool: i32,
    bits: &mut [[i32; SUBBANDS]; 2],
) {
    let max = need[..ch]
        .iter()
        .flat_map(|r| &r[..nsb])
        .copied()
        .max()
        .unwrap_or(0);
    let mut bitslice = max + 1;
    let (mut bitcount, mut slicecount) = (0, 0);
    loop {
        bitslice -= 1;
        bitcount += slicecount;
        slicecount = 0;
        for &n in need[..ch].iter().flat_map(|r| &r[..nsb]) {
            if n > bitslice + 1 && n < bitslice + 16 {
                slicecount += 1;
            } else if n == bitslice + 1 {
                slicecount += 2;
            }
        }
        if bitcount + slicecount >= bitpool {
            break;
        }
    }
    if bitcount + slicecount == bitpool {
        bitcount += slicecount;
        bitslice -= 1;
    }
    for c in 0..ch {
        for sb in 0..nsb {
            let n = need[c][sb];
            bits[c][sb] = if n < bitslice + 2 {
                0
            } else {
                (n - bitslice).min(16)
            };
        }
    }
    // Leftover bits, subband by subband, the channels alternating.
    let mut i = 0;
    while bitcount < bitpool && i < nsb * ch {
        let (c, sb) = (i % ch, i / ch);
        let b = &mut bits[c][sb];
        if (2..16).contains(b) {
            *b += 1;
            bitcount += 1;
        } else if need[c][sb] == bitslice + 1 && bitpool > bitcount + 1 {
            *b = 2;
            bitcount += 2;
        }
        i += 1;
    }
    let mut i = 0;
    while bitcount < bitpool && i < nsb * ch {
        let (c, sb) = (i % ch, i / ch);
        if bits[c][sb] < 16 {
            bits[c][sb] += 1;
            bitcount += 1;
        }
        i += 1;
    }
}

/// The smallest scale factor whose range holds `peak` (a Q4 magnitude).
fn scale_of(peak: i32) -> u8 {
    let mut sf = 0u8;
    while sf < 15 && peak >= 1 << (u32::from(sf) + 1 + FRAC) {
        sf += 1;
    }
    sf
}

/// Each subband's bit need under `alloc` (the specification's), the
/// first `offsets.len()` subbands (the encoder's 8 at 44.1 kHz:
/// [`OFFSET8`]; the decoder's per rate and subband count).
fn needs(
    scale: &[[u8; SUBBANDS]; 2],
    ch: usize,
    alloc: Alloc,
    offsets: &[i32],
) -> [[i32; SUBBANDS]; 2] {
    let mut need = [[0i32; SUBBANDS]; 2];
    for c in 0..ch {
        for (k, &off) in offsets.iter().enumerate() {
            let sf = i32::from(scale[c][k]);
            need[c][k] = match alloc {
                Alloc::Snr => sf,
                Alloc::Loudness if sf == 0 => -5,
                Alloc::Loudness => {
                    let l = sf - off;
                    if l > 0 { l / 2 } else { l }
                }
            };
        }
    }
    need
}

/// `floor(2^(31 + nb) / (2^nb - 1))` for `nb` bits, 1 to 16 (index 0
/// unused; 1 bit's is 2^32, held one short): [`noise`]'s reciprocals.
const RECIP: [u32; 17] = {
    let mut t = [u32::MAX; 17];
    let mut nb = 2;
    while nb <= 16 {
        t[nb] = ((1u64 << (31 + nb)) / ((1 << nb) - 1)) as u32;
        nb += 1;
    }
    t
};

/// The squared error of a subband's samples `v` (Q4) through the quantiser
/// at scale factor `sf` and `nb` bits, and back as the decoder rebuilds
/// them: `q = floor((v + 2^s) x levels / 2^(s+1))`, then
/// `round((2q + 1) x 2^s / levels) - 2^s`. The rounded division is a
/// multiply by [`RECIP`], at most one short, and its remainder's check.
fn noise(v: impl Iterator<Item = i32>, sf: u8, nb: u32) -> i64 {
    if nb == 0 {
        return v.map(|v| i64::from(v) * i64::from(v)).sum();
    }
    let levels = (1u32 << nb) - 1;
    let shift = u32::from(sf) + 1 + FRAC;
    let (recip, down) = (u64::from(RECIP[nb as usize]), 31 + nb - shift);
    v.map(|v| {
        let up = i64::from(v) + (1 << shift);
        let q = ((up * i64::from(levels)) >> (shift + 1)).clamp(0, i64::from(levels) - 1);
        let odd = 2 * q as u32 + 1;
        let mut rec = ((u64::from(odd) * recip) >> down) as u32;
        // (the low 32 bits hold the remainder, under 2 x levels)
        let left = (odd << shift)
            .wrapping_add(levels / 2)
            .wrapping_sub(rec.wrapping_mul(levels));
        rec += u32::from(left >= levels);
        let e = i64::from(v) + (1 << shift) - i64::from(rec);
        e * e
    })
    .sum()
}

/// The joint-stereo mask with the least error the decoder will rebuild,
/// from the specification's mask, each subband tried the other way in
/// turn and kept if the frame's whole error falls (the allocation ties
/// every subband to every other, so each try is judged on the frame).
///
/// Rule 0. The specification and every encoder we know (BlueZ's libsbc,
/// Android's, ffmpeg's, Windows Mobile's `sbc.dll`) choose joint stereo
/// by the scale factors alone: a guess at the bits, blind to the
/// allocation that follows, and measured to gain little over plain stereo
/// (Hoene et al., Tübingen WSI-2009-3). Ours encodes each choice and
/// measures it: the same frame, the same decoder, less noise.
///
/// A try moves few subbands' bits, so a subband's noise is worked out once
/// for the bits it has and kept (its last two): the same choice as working
/// all of it out for all eight tries with a 64-bit division a sample, up to
/// 2,048 of them a frame on a CPU with no divide.
fn best_join(
    sb: &[[[i32; SUBBANDS]; 2]],
    lr: &[[u8; SUBBANDS]; 2],
    ms: &[[u8; SUBBANDS]; 2],
    start: u8,
    cfg: &Config,
) -> u8 {
    // by subband, joint or not, and channel: (the bits, the noise)
    let mut kept = [[[[(u8::MAX, 0i64); 2]; 2]; 2]; SUBBANDS];
    let mut err = |mask: u8| -> i64 {
        let mut scale = *lr;
        for k in 0..SUBBANDS - 1 {
            if mask & (0x80 >> k) != 0 {
                scale[0][k] = ms[0][k];
                scale[1][k] = ms[1][k];
            }
        }
        let mut bits = [[0i32; SUBBANDS]; 2];
        allocate(
            &needs(&scale, 2, cfg.alloc, &OFFSET8),
            2,
            SUBBANDS,
            i32::from(cfg.bitpool),
            &mut bits,
        );
        let mut e = 0i64;
        for (k, kept) in kept.iter_mut().enumerate() {
            let joint = mask & (0x80 >> k) != 0;
            for (c, two) in kept[usize::from(joint)].iter_mut().enumerate() {
                let nb = bits[c][k] as u8;
                if two[0].0 != nb {
                    two.swap(0, 1);
                }
                if two[0].0 != nb {
                    let (sf, nb32) = (scale[c][k], u32::from(nb));
                    let of = match (joint, c) {
                        (false, _) => noise(sb.iter().map(|b| b[c][k]), sf, nb32),
                        (true, 0) => noise(sb.iter().map(|b| (b[0][k] + b[1][k]) >> 1), sf, nb32),
                        (true, _) => noise(sb.iter().map(|b| (b[0][k] - b[1][k]) >> 1), sf, nb32),
                    };
                    two[0] = (nb, of);
                }
                // left = mid + side, right = mid - side: twice the squared
                // errors of mid and side
                e += two[0].1 << u32::from(joint);
            }
        }
        e
    };
    let (mut mask, mut best) = (start, err(start));
    for k in 0..SUBBANDS - 1 {
        let t = mask ^ (0x80 >> k);
        let e = err(t);
        if e < best {
            (mask, best) = (t, e);
        }
    }
    mask
}

/// How an encoder chooses joint stereo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Join {
    /// The specification's scale-factor test.
    Spec,
    /// The least squared error the decoder rebuilds ([`best_join`]).
    /// (Weighting each subband's error by its own level, a cheap stand-in
    /// for masking, measured worse than either: `tools/sbc/quality.py`'s
    /// noise-to-mask ratio at bitpool 28, 2.20 dB against 1.50 plain and
    /// 2.15 for the specification's test.)
    Error,
}

/// One encoder: the analysis filter's history per channel.
#[derive(Clone, Debug)]
pub struct Encoder {
    x: [[i32; TAPS]; 2],
    /// How joint stereo is chosen each frame.
    pub join: Join,
}

impl Default for Encoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a frame wasn't made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Settings no frame can carry.
    Settings,
    /// PCM not [`Config::samples`] × channels long, or `out` shorter than
    /// [`Config::frame_len`].
    Size,
}

impl Encoder {
    /// Silence before.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            x: [[0; TAPS]; 2],
            join: Join::Error,
        }
    }

    /// One block of one channel through the analysis filter: 8 new
    /// samples in (oldest first), 8 subband samples out (Q4).
    fn analyse(&mut self, ch: usize, input: [i32; SUBBANDS]) -> [i32; SUBBANDS] {
        let x = &mut self.x[ch];
        x.copy_within(0..TAPS - SUBBANDS, SUBBANDS);
        for (i, &v) in input.iter().enumerate() {
            x[SUBBANDS - 1 - i] = v;
        }
        let mut y = [0i32; 16];
        for (i, y) in y.iter_mut().enumerate() {
            let acc: i64 = (0..5)
                .map(|j| i64::from(PROTO[i + 16 * j]) * i64::from(x[i + 16 * j]))
                .sum();
            // Q17 to Q6
            *y = ((acc + (1 << 10)) >> 11) as i32;
        }
        let mut s = [0i32; SUBBANDS];
        for (k, s) in s.iter_mut().enumerate() {
            let acc: i64 = COS[k]
                .iter()
                .zip(&y)
                .map(|(&c, &v)| i64::from(c) * i64::from(v))
                .sum();
            // Q14 × Q6 = Q20, to Q4
            *s = ((acc + (1 << 15)) >> 16) as i32;
        }
        s
    }

    /// Encodes `pcm` (interleaved when two channels; [`Config::samples`]
    /// a channel) as one frame into `out`: its length.
    ///
    /// # Errors
    /// [`Error::Settings`] or [`Error::Size`].
    pub fn encode(&mut self, cfg: &Config, pcm: &[i16], out: &mut [u8]) -> Result<usize, Error> {
        if !cfg.valid() {
            return Err(Error::Settings);
        }
        let ch = cfg.mode.channels();
        let blocks = usize::from(cfg.blocks);
        let len = cfg.frame_len();
        if pcm.len() != cfg.samples() * ch || out.len() < len {
            return Err(Error::Size);
        }
        let mut sb = [[[0i32; SUBBANDS]; 2]; 16];
        for (b, blk) in sb.iter_mut().take(blocks).enumerate() {
            for (c, s) in blk.iter_mut().take(ch).enumerate() {
                let mut input = [0i32; SUBBANDS];
                for (i, v) in input.iter_mut().enumerate() {
                    *v = i32::from(pcm[(b * SUBBANDS + i) * ch + c]);
                }
                *s = self.analyse(c, input);
            }
        }
        let peak = |sb: &[[[i32; SUBBANDS]; 2]; 16], c: usize, k: usize| {
            sb[..blocks]
                .iter()
                .map(|b| b[c][k].unsigned_abs())
                .max()
                .unwrap_or(0) as i32
        };
        let mut scale = [[0u8; SUBBANDS]; 2];
        for (c, row) in scale.iter_mut().enumerate().take(ch) {
            for (k, s) in row.iter_mut().enumerate() {
                *s = scale_of(peak(&sb, c, k));
            }
        }
        let mut join = 0u8;
        if cfg.mode == Mode::Joint {
            // the specification's test: a subband joint when its mid and
            // side scale factors sum smaller than its left and right
            let mut ms = [[0u8; SUBBANDS]; 2];
            for k in 0..SUBBANDS - 1 {
                let (mut pm, mut ps) = (0i32, 0i32);
                for b in &sb[..blocks] {
                    pm = pm.max(((b[0][k] + b[1][k]) >> 1).abs());
                    ps = ps.max(((b[0][k] - b[1][k]) >> 1).abs());
                }
                ms[0][k] = scale_of(pm);
                ms[1][k] = scale_of(ps);
                if u32::from(ms[0][k]) + u32::from(ms[1][k])
                    < u32::from(scale[0][k]) + u32::from(scale[1][k])
                {
                    join |= 0x80 >> k;
                }
            }
            if self.join != Join::Spec {
                join = best_join(&sb[..blocks], &scale, &ms, join, cfg);
            }
            for k in 0..SUBBANDS - 1 {
                if join & (0x80 >> k) != 0 {
                    for b in &mut sb[..blocks] {
                        let (l, r) = (b[0][k], b[1][k]);
                        b[0][k] = (l + r) >> 1;
                        b[1][k] = (l - r) >> 1;
                    }
                    scale[0][k] = ms[0][k];
                    scale[1][k] = ms[1][k];
                }
            }
        }
        let need = needs(&scale, ch, cfg.alloc, &OFFSET8);
        let mut bits = [[0i32; SUBBANDS]; 2];
        let pool = i32::from(cfg.bitpool);
        if cfg.mode == Mode::Dual {
            let mut one = [[0i32; SUBBANDS]; 2];
            for c in 0..2 {
                allocate(&[need[c], [0; SUBBANDS]], 1, SUBBANDS, pool, &mut one);
                bits[c] = one[0];
            }
        } else {
            allocate(&need, ch, SUBBANDS, pool, &mut bits);
        }
        out[..len].fill(0);
        let freq = 2u32; // 44.1 kHz
        let blk_code = u32::from(cfg.blocks / 4 - 1);
        let mode_code = match cfg.mode {
            Mode::Mono => 0,
            Mode::Dual => 1,
            Mode::Stereo => 2,
            Mode::Joint => 3,
        };
        let alloc_code = u32::from(cfg.alloc == Alloc::Snr);
        let mut w = Writer {
            out,
            at: 0,
            crc: 0x0F,
        };
        w.put(0x9C, 8, false);
        w.put(
            freq << 6 | blk_code << 4 | mode_code << 2 | alloc_code << 1 | 1,
            8,
            true,
        );
        w.put(u32::from(cfg.bitpool), 8, true);
        w.put(0, 8, false); // the CRC, filled in below
        if cfg.mode == Mode::Joint {
            w.put(u32::from(join), 8, true);
        }
        for row in &scale[..ch] {
            for &s in row {
                w.put(u32::from(s), 4, true);
            }
        }
        let crc = w.crc;
        for b in &sb[..blocks] {
            for c in 0..ch {
                for k in 0..SUBBANDS {
                    let nb = bits[c][k];
                    if nb == 0 {
                        continue;
                    }
                    let levels = (1i64 << nb) - 1;
                    let shift = u32::from(scale[c][k]) + 1 + FRAC;
                    // floor((s / 2^(sf+1) + 1) × levels / 2), exactly
                    let q = ((i64::from(b[c][k]) + (1 << shift)) * levels) >> (shift + 1);
                    w.put(q.clamp(0, levels - 1) as u32, nb as u32, false);
                }
            }
        }
        let used = w.at.div_ceil(8);
        out[3] = crc;
        debug_assert!(used <= len);
        Ok(len)
    }
}

mod decode;
pub use decode::{DecodeError, Decoder, Header};

#[cfg(test)]
mod tests;
