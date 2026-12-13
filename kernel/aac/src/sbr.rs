//! HE-AAC's spectral band replication (C120, ISO 14496-3 4.6.18): the
//! core's 1,024 samples at half the rate in, 2,048 out, the top octave
//! rebuilt from the core's own spectrum and the stream's envelopes.
//!
//! Rule 0 (vendor way; ours; why it wins):
//! - **FFmpeg, FAAD2 and Apple's decoder** run SBR in floating point
//!   (FFmpeg's fixed build carries a soft-float type through every gain);
//!   Helix's fixed SBR is ARM assembly tuned to one core. Windows Mobile 5
//!   on the X51v plays no AAC at all.
//! - **Ours** is integers throughout, each stage in the form that fits it:
//!   the QMF banks are the standard's sums done as one 64- or 128-point
//!   FFT a slot (rp-mdct's, 1,000 and 2,300 multiplies against the direct
//!   sums' 4,096 and 16,384) with a block exponent per slot, so a quiet
//!   passage keeps the bits a loud one does; the QMF domain is held at 32
//!   times the standard's (a full-scale tone's largest value 2^25.5:
//!   tools/music/gen_sbr.py), leaving the high band's generator room for
//!   its 9x without a 64-bit sample; the envelope's energies and gains
//!   (ratios over a dynamic range of 2^120) are a two-word float of our
//!   own (a 32-bit mantissa and an exponent: multiplies, a divide and a
//!   square root by integer steps), and only the final gains become fixed
//!   point, so no gain is clipped and none drowns. The frequency tables'
//!   logarithms come from a table of exact base-2 logarithms of small
//!   integers made at build time, so the band edges are the standard's
//!   exact ones, not a float's.
//! - **Proven** against FFmpeg's decode of streams Windows' own HE-AAC
//!   encoder wrote (tests.rs).

use super::{Bits, More};
use crate::sbr_tables::{self as t, Book, MAXLEN};
use rp_mdct::{fft, mulq31, sin_cos};

/// QMF slots a frame (the standard's 16 time slots of two).
pub const SLOTS: usize = 32;
/// The previous frame's slots ahead of the current ones in the low band.
const HFGEN: usize = 8;
/// The envelope's time grid against the low band's (t_HFAdj).
const ADJ: usize = 2;
const LOWS: usize = SLOTS + HFGEN;
/// High bands at most (the standard's limit at 32 kHz and below).
const MAXM: usize = 48;
/// The QMF domain: 2^SX times the standard's (16-bit sample units).
const SX: i32 = 5;
/// The synthesis buffer: 2^VQ times 16-bit sample units.
const VQ: i32 = 12;
const VBUF: usize = 2 * 1152;
/// Envelopes and noise floors a frame at most.
const ENVS: usize = 5;

// Each channel's words kept between frames in the arena.
const ANA: usize = 0;
const WTAIL: usize = ANA + 288;
const YTAIL: usize = WTAIL + 8 * 32 * 2;
const VOFF: usize = YTAIL + 6 * MAXM * 2;
const GHIST: usize = VOFF + VBUF;
const QHIST: usize = GHIST + 4 * MAXM * 2;
/// One channel's words.
pub const CH_WORDS: usize = QHIST + 4 * MAXM * 2;
// The scratch shared by the channels.
const XLOW: usize = 2 * CH_WORDS;
const XHIGH: usize = XLOW + 32 * LOWS * 2;
const YBUF: usize = XHIGH + MAXM * LOWS * 2;
const GAINS: usize = YBUF + (SLOTS + 6) * MAXM * 2;
const ECURR: usize = GAINS + 3 * ENVS * MAXM * 2;
const FFTW: usize = ECURR + ENVS * MAXM * 2;
/// SBR's words in the arena (after the core's).
pub const WORDS: usize = FFTW + 256;

/// The synthesis bank's 64-point DCT-IV by a 32-point FFT: its
/// pre-twiddles e^(-i pi (4n + 1) / 256) for n below 32, then its
/// post-twiddles e^(-i pi k / 64) for k below 32 (cos, sin).
const D4_TW: [[i32; 2]; 64] = {
    let mut w = [[0i32; 2]; 64];
    let mut n = 0;
    while n < 32 {
        let (s, c) = sin_cos(((4 * n as u32 + 1) << 23).wrapping_neg());
        w[n] = [c, s];
        let (s, c) = sin_cos(((n as u32) << 25).wrapping_neg());
        w[32 + n] = [c, s];
        n += 1;
    }
    w
};

/// A 64-point DCT-IV of `x` (`x[n]` at most 2^28), each value a Q31
/// product of the sum over 32 (the FFT's five halvings): the even
/// values and the odd ones reversed packed as one 32-point complex
/// sequence, its FFT, a twiddle each side.
fn dct4(x: &[i32; 64], out: &mut [i64; 64]) {
    let mut z = [0i32; 64];
    for n in 0..32 {
        let (a, b) = (x[2 * n], x[63 - 2 * n]);
        let [c, s] = D4_TW[n];
        z[2 * n] = mulq31(a, c) - mulq31(b, s);
        z[2 * n + 1] = mulq31(a, s) + mulq31(b, c);
    }
    fft(&mut z, &ROOTS, 128);
    for k in 0..32 {
        let [c, s] = D4_TW[32 + k];
        let (zr, zi) = (i64::from(z[2 * k]), i64::from(z[2 * k + 1]));
        out[2 * k] = zr * i64::from(c) - zi * i64::from(s);
        out[63 - 2 * k] = -(zr * i64::from(s) + zi * i64::from(c));
    }
}

/// The 128-point FFT's roots (cos, then -sin).
const ROOTS: [i32; 128] = rp_mdct::roots_const::<128>();

/// log2(n) in Q40 for n below 256, exact to the last bit (made at build
/// time by squaring: the frequency tables' band counts and edges).
const LOG2: [i64; 256] = {
    let mut l = [0i64; 256];
    let mut n = 1;
    while n < 256 {
        // n = 2^e x m, m in [1, 2) in Q62
        let e = 63 - (n as u64).leading_zeros() as i64;
        let mut m: u128 = (n as u128) << (62 - e);
        let mut frac: i64 = 0;
        let mut bit = 39;
        while bit >= 0 {
            m = (m * m) >> 62;
            if m >= 2u128 << 62 {
                m >>= 1;
                frac |= 1 << bit;
            }
            bit -= 1;
        }
        l[n] = (e << 40) | frac;
        n += 1;
    }
    l
};

/// Rounds a Q40 value to the nearest integer (no ties at irrational
/// logarithms' multiples).
fn round40(v: i64) -> i64 {
    (v + (1 << 39)) >> 40
}

/// A two-word float: `m x 2^e`, `m` with its top bit set (or zero).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Fl {
    m: u32,
    e: i32,
}

impl Fl {
    const ZERO: Self = Self { m: 0, e: 0 };

    #[inline(never)]
    fn from_u64(v: u64, e: i32) -> Self {
        if v == 0 {
            return Self::ZERO;
        }
        let lz = v.leading_zeros() as i32;
        let sh = 32 - lz; // bits beyond 32
        if sh > 0 {
            Self {
                m: (v >> sh) as u32,
                e: e + sh,
            }
        } else {
            Self {
                m: (v << -sh) as u32,
                e: e + sh,
            }
        }
    }

    /// 2^p, and 2^p x sqrt 2.
    fn pow2(p: i32, half: bool) -> Self {
        Self {
            m: if half { 0xB504_F334 } else { 0x8000_0000 },
            e: p - 31,
        }
    }

    #[inline(never)]
    fn mul(self, b: Self) -> Self {
        if self.m == 0 || b.m == 0 {
            return Self::ZERO;
        }
        Self::from_u64(u64::from(self.m) * u64::from(b.m), self.e + b.e)
    }

    #[inline(never)]
    fn div(self, b: Self) -> Self {
        if self.m == 0 || b.m == 0 {
            return Self::ZERO;
        }
        Self::from_u64(
            (u64::from(self.m) << 31) / u64::from(b.m),
            self.e - b.e - 31,
        )
    }

    #[inline(never)]
    fn add(self, b: Self) -> Self {
        if self.m == 0 {
            return b;
        }
        if b.m == 0 {
            return self;
        }
        let (hi, lo) = if self.e >= b.e { (self, b) } else { (b, self) };
        let d = hi.e - lo.e;
        if d >= 40 {
            return hi;
        }
        // both in a 64-bit word with 24 bits of room below
        let sum = (u64::from(hi.m) << 24) + ((u64::from(lo.m) << 24) >> d);
        Self::from_u64(sum >> 1, hi.e - 23)
    }

    #[inline(never)]
    fn sqrt(self) -> Self {
        if self.m == 0 {
            return Self::ZERO;
        }
        // m x 2^e with e even: sqrt(m x 2^32) x 2^((e - 32) / 2)
        let (v, e) = if self.e & 1 == 0 {
            (u64::from(self.m) << 32, self.e - 32)
        } else {
            (u64::from(self.m) << 31, self.e - 31)
        };
        Self::from_u64(isqrt(v), e / 2)
    }

    fn lt(self, b: Self) -> bool {
        if self.m == 0 || b.m == 0 {
            return self.m < b.m;
        }
        self.e < b.e || (self.e == b.e && self.m < b.m)
    }

    fn min(self, b: Self) -> Self {
        if b.lt(self) { b } else { self }
    }

    /// The value x 2^q, saturated to `max`.
    #[inline(never)]
    fn fixed(self, q: i32, max: u64) -> u64 {
        if self.m == 0 {
            return 0;
        }
        let s = self.e + q;
        let v = if s >= 32 {
            u64::MAX
        } else if s >= 0 {
            u64::from(self.m) << s
        } else if s > -64 {
            u64::from(self.m) >> -s
        } else {
            0
        };
        v.min(max)
    }
}

fn isqrt(v: u64) -> u64 {
    let mut x = v;
    let mut r = 0u64;
    let mut bit = 1u64 << 62;
    while bit > x {
        bit >>= 2;
    }
    while bit != 0 {
        if x >= r + bit {
            x -= r + bit;
            r = (r >> 1) + bit;
        } else {
            r >>= 1;
        }
        bit >>= 2;
    }
    r
}

/// The header's spectrum settings (a change remakes the tables).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Spectrum {
    start: u8,
    stop: u8,
    xover: u8,
    freq_scale: u8,
    alter: u8,
    noise_bands: u8,
}

/// One channel's grid, scale factors and state.
#[derive(Clone, Copy)]
struct Chan {
    num_env: usize,
    num_noise: usize,
    frame_class: u8,
    amp_res: u8,
    /// [0]: the last frame's last.
    freq_res: [u8; ENVS + 2],
    t_env: [u8; ENVS + 2],
    t_q: [u8; 3],
    t_env_old: u8,
    e_a: [i32; 2],
    df_env: [u8; ENVS],
    df_noise: [u8; 2],
    invf: [[u8; 5]; 2],
    env_q: [[i16; MAXM]; ENVS + 1],
    noise_q: [[i16; 5]; 3],
    harm_flag: bool,
    harm: [u8; MAXM],
    /// [0]: the last frame's last envelope's.
    s_index: [[u8; MAXM]; ENVS + 1],
    /// Chirp factors, Q30.
    bw: [i32; 5],
    index_noise: usize,
    index_sine: usize,
    /// The synthesis buffer's place.
    v_off: usize,
    /// Dequantized: envelope energies and noise ratios.
    env: [[Fl; MAXM]; ENVS + 1],
    noise: [[Fl; 5]; 3],
}

const CHAN: Chan = Chan {
    num_env: 0,
    num_noise: 0,
    frame_class: 0,
    amp_res: 0,
    freq_res: [0; ENVS + 2],
    t_env: [0; ENVS + 2],
    t_q: [0; 3],
    t_env_old: 0,
    e_a: [-1, -1],
    df_env: [0; ENVS],
    df_noise: [0; 2],
    invf: [[0; 5]; 2],
    env_q: [[0; MAXM]; ENVS + 1],
    noise_q: [[0; 5]; 3],
    harm_flag: false,
    harm: [0; MAXM],
    s_index: [[0; MAXM]; ENVS + 1],
    bw: [0; 5],
    index_noise: 0,
    index_sine: 0,
    v_off: VBUF - 1152,
    env: [[Fl::ZERO; MAXM]; ENVS + 1],
    noise: [[Fl::ZERO; 5]; 3],
};

/// A stream's SBR.
pub struct Sbr {
    /// The output rate (twice the core's).
    rate: u32,
    /// A header has been read (else plain upsampling).
    start: bool,
    /// The header changed the tables this frame.
    reset: bool,
    /// Data read this frame for the element.
    ready: bool,
    /// The arena's state is stale: cleared at the next frame.
    fresh: bool,
    elem: u8,
    amp_res_header: u8,
    spec: Spectrum,
    lim_bands: u8,
    lim_gains: u8,
    interpol: u8,
    smoothing: u8,
    coupling: bool,
    // the derived tables
    k0: usize,
    k2: usize,
    /// [0]: last frame's.
    kx: [usize; 2],
    m: [usize; 2],
    n: [usize; 2],
    nq: usize,
    nlim: usize,
    n_master: usize,
    f_master: [u8; 49],
    f_high: [u8; 49],
    f_low: [u8; 25],
    f_noise: [u8; 6],
    f_lim: [u8; 32],
    patches: usize,
    patch_num: [u8; 6],
    patch_start: [u8; 6],
    ch: [Chan; 2],
}

const SPEC_NONE: Spectrum = Spectrum {
    start: 255,
    stop: 255,
    xover: 255,
    freq_scale: 255,
    alter: 255,
    noise_bands: 255,
};

impl Sbr {
    /// SBR for a stream not yet started.
    #[allow(dead_code)]
    pub const NEW: Self = Self {
        rate: 44_100,
        start: false,
        reset: false,
        ready: false,
        fresh: true,
        elem: 0,
        amp_res_header: 0,
        spec: SPEC_NONE,
        lim_bands: 2,
        lim_gains: 2,
        interpol: 1,
        smoothing: 1,
        coupling: false,
        k0: 0,
        k2: 0,
        kx: [32, 32],
        m: [0, 0],
        n: [0, 0],
        nq: 0,
        nlim: 0,
        n_master: 0,
        f_master: [0; 49],
        f_high: [0; 49],
        f_low: [0; 25],
        f_noise: [0; 6],
        f_lim: [0; 32],
        patches: 0,
        patch_num: [0; 6],
        patch_start: [0; 6],
        ch: [CHAN, CHAN],
    };

    /// [`NEW`](Self::NEW) made straight into `m` (never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Sbr {
            rate: 44_100,
            start: false,
            reset: false,
            ready: false,
            fresh: true,
            elem: 0,
            amp_res_header: 0,
            spec: SPEC_NONE,
            lim_bands: 2,
            lim_gains: 2,
            interpol: 1,
            smoothing: 1,
            coupling: false,
            k0: 0,
            k2: 0,
            kx: [32, 32],
            m: [0, 0],
            n: [0, 0],
            nq: 0,
            nlim: 0,
            n_master: 0,
            f_master: [0; 49],
            f_high: [0; 49],
            f_low: [0; 25],
            f_noise: [0; 6],
            f_lim: [0; 32],
            patches: 0,
            patch_num: [0; 6],
            patch_start: [0; 6],
            ch: @each CHAN,
        })
    }

    /// A new stream at output rate `rate`: every state cleared.
    pub fn start(&mut self, rate: u32) {
        self.rate = rate;
        self.start = false;
        self.reset = false;
        self.ready = false;
        self.fresh = true;
        self.elem = 0;
        self.coupling = false;
        (
            self.lim_bands,
            self.lim_gains,
            self.interpol,
            self.smoothing,
        ) = (2, 2, 1, 1);
        self.kx = [32, 32];
        self.m = [0, 0];
        self.spec = SPEC_NONE;
        self.ch.fill(CHAN);
    }

    /// A seek: the filter banks and the envelopes start again.
    pub fn reset(&mut self) {
        let rate = self.rate;
        self.start(rate);
    }

    fn turnoff(&mut self) {
        self.start = false;
        self.ready = false;
        self.kx[1] = 32;
        self.m[1] = 0;
        self.ch[0].e_a[1] = -1;
        self.ch[1].e_a[1] = -1;
        self.spec = SPEC_NONE;
    }

    /// An SBR extension payload of `cnt` bytes (its 4 type bits read: the
    /// reader at the rest) for element `elem` (0 single, 1 pair). The
    /// caller steps the main reader over the payload; a payload that reads
    /// past its own bytes turns SBR off (plain upsampling until the next
    /// header), as FFmpeg's decoder does.
    pub(crate) fn extension(&mut self, r: &mut Bits, crc: bool, elem: u8, cnt: u32) {
        let first = r.used() - 4;
        self.reset = false;
        self.kx[0] = self.kx[1];
        self.m[0] = self.m[1];
        let ok = (|| -> Result<(), More> {
            if crc {
                r.read(10)?;
            }
            if r.read(1)? != 0 {
                self.header(r)?;
            }
            if self.reset {
                self.remake();
            }
            if self.start {
                self.elem = elem;
                if self.data(r, elem).is_err() {
                    self.turnoff();
                } else {
                    self.ready = true;
                }
            }
            Ok(())
        })();
        if ok.is_err() || r.used() - first > cnt as usize * 8 {
            self.turnoff();
        }
    }

    fn header(&mut self, r: &mut Bits) -> Result<(), More> {
        self.start = true;
        self.ready = false;
        let old = self.spec;
        let old_lim = self.lim_bands;
        self.amp_res_header = r.read(1)? as u8;
        let mut s = Spectrum {
            start: r.read(4)? as u8,
            stop: r.read(4)? as u8,
            xover: r.read(3)? as u8,
            freq_scale: 2,
            alter: 1,
            noise_bands: 2,
        };
        r.read(2)?;
        let extra1 = r.read(1)? != 0;
        let extra2 = r.read(1)? != 0;
        if extra1 {
            s.freq_scale = r.read(2)? as u8;
            s.alter = r.read(1)? as u8;
            s.noise_bands = r.read(2)? as u8;
        }
        self.spec = s;
        if s != old {
            self.reset = true;
        }
        if extra2 {
            self.lim_bands = r.read(2)? as u8;
            self.lim_gains = r.read(2)? as u8;
            self.interpol = r.read(1)? as u8;
            self.smoothing = r.read(1)? as u8;
        } else {
            (
                self.lim_bands,
                self.lim_gains,
                self.interpol,
                self.smoothing,
            ) = (2, 2, 1, 1);
        }
        if self.lim_bands != old_lim && !self.reset && self.n_master > 0 {
            self.make_lim();
        }
        Ok(())
    }

    /// The tables again from the header (a broken one: plain upsampling).
    fn remake(&mut self) {
        if self.make_master().is_none() || self.make_derived().is_none() {
            self.turnoff();
        }
    }

    /// `num` bands from `start` to `stop` growing by a constant ratio,
    /// each the rounded edge minus the last (the standard's band widths,
    /// exactly: the edges by integer logarithms).
    fn make_bands(out: &mut [i16], start: usize, stop: usize, num: usize) {
        let (ls, le) = (LOG2[start], LOG2[stop]);
        let mut prev = start as i64;
        for (k, slot) in out[..num].iter_mut().enumerate() {
            let present = if k + 1 == num {
                stop as i64
            } else {
                // the edge: start x (stop / start)^((k + 1) / num) rounded,
                // the largest p with log2(p - 1/2) at most it
                let v = ls + (le - ls) * (k as i64 + 1) / num as i64;
                let mut p = prev.max(1);
                while p < 127 && LOG2[(2 * (p + 1) - 1) as usize] - (1 << 40) <= v {
                    p += 1;
                }
                while p > 1 && LOG2[(2 * p - 1) as usize] - (1 << 40) > v {
                    p -= 1;
                }
                p
            };
            *slot = (present - prev) as i16;
            prev = present;
        }
    }

    fn make_master(&mut self) -> Option<()> {
        const OFFSET: [[i8; 16]; 6] = [
            [-8, -7, -6, -5, -4, -3, -2, -1, 0, 1, 2, 3, 4, 5, 6, 7],
            [-5, -4, -3, -2, -1, 0, 1, 2, 3, 4, 5, 6, 7, 9, 11, 13],
            [-5, -3, -2, -1, 0, 1, 2, 3, 4, 5, 6, 7, 9, 11, 13, 16],
            [-6, -4, -2, -1, 0, 1, 2, 3, 4, 5, 6, 7, 9, 11, 13, 16],
            [-4, -2, -1, 0, 1, 2, 3, 4, 5, 6, 7, 9, 11, 13, 16, 20],
            [-2, -1, 0, 1, 2, 3, 4, 5, 6, 7, 9, 11, 13, 16, 20, 24],
        ];
        let rate = self.rate;
        let off = match rate {
            16_000 => &OFFSET[0],
            22_050 => &OFFSET[1],
            24_000 => &OFFSET[2],
            32_000 => &OFFSET[3],
            44_100 | 48_000 | 64_000 => &OFFSET[4],
            88_200 | 96_000 => &OFFSET[5],
            _ => return None,
        };
        let s = self.spec;
        let temp = if rate < 32_000 {
            3000
        } else if rate < 64_000 {
            4000
        } else {
            5000
        };
        let start_min = ((temp << 7) + (rate >> 1)) / rate;
        let stop_min = ((temp << 8) + (rate >> 1)) / rate;
        let k0 = (start_min as i32 + i32::from(off[usize::from(s.start & 15)])) as usize;
        let mut k2 = match s.stop {
            0..=13 => {
                let mut dk = [0i16; 13];
                Self::make_bands(&mut dk, stop_min as usize, 64, 13);
                dk.sort_unstable();
                stop_min as usize
                    + dk[..usize::from(s.stop)]
                        .iter()
                        .map(|&d| d as usize)
                        .sum::<usize>()
            }
            14 => 2 * k0,
            15 => 3 * k0,
            _ => return None,
        };
        k2 = k2.min(64);
        let max_sub = if rate <= 32_000 {
            48
        } else if rate == 44_100 {
            35
        } else {
            32
        };
        if k0 == 0 || k2 <= k0 || k2 - k0 > max_sub {
            return None;
        }
        self.k0 = k0;
        self.k2 = k2;
        let xover = usize::from(s.xover);
        if s.freq_scale == 0 {
            let dk = usize::from(s.alter) + 1;
            let n = ((k2 - k0 + (dk & 2)) >> dk) << 1;
            if n == 0 || xover >= n || n > 48 {
                return None;
            }
            let mut f = [dk as i32; 49];
            let diff = k2 as i32 - k0 as i32 - (n * dk) as i32;
            if diff < 0 {
                f[1] -= 1;
                f[2] -= i32::from(diff < -1);
            } else if diff > 0 {
                f[n] += 1;
            }
            self.f_master[0] = k0 as u8;
            let mut acc = k0 as i32;
            for k in 1..=n {
                acc += f[k];
                if !(0..=64).contains(&acc) {
                    return None;
                }
                self.f_master[k] = acc as u8;
            }
            self.n_master = n;
        } else {
            let half = 7 - i64::from(s.freq_scale);
            let (two, k1) = if 49 * k2 > 110 * k0 {
                (true, 2 * k0)
            } else {
                (false, k2)
            };
            let nb0 = round40(half * (LOG2[k1] - LOG2[k0])) * 2;
            if nb0 <= 0 || nb0 > 48 {
                return None;
            }
            let nb0 = nb0 as usize;
            let mut vk0 = [0i16; 49];
            Self::make_bands(&mut vk0[1..], k0, k1, nb0);
            vk0[1..=nb0].sort_unstable();
            let vdk0_max = vk0[nb0];
            vk0[0] = k0 as i16;
            for k in 1..=nb0 {
                if vk0[k] <= 0 {
                    return None;
                }
                vk0[k] += vk0[k - 1];
            }
            let n = if two {
                let l = half * (LOG2[k2] - LOG2[k1]);
                let l = if s.alter != 0 { l * 10 / 13 } else { l };
                let nb1 = round40(l) * 2;
                if nb1 <= 0 || nb0 as i64 + nb1 > 48 {
                    return None;
                }
                let nb1 = nb1 as usize;
                let mut vk1 = [0i16; 49];
                Self::make_bands(&mut vk1[1..], k1, k2, nb1);
                let min1 = *vk1[1..=nb1].iter().min().unwrap_or(&0);
                if min1 < vdk0_max {
                    vk1[1..=nb1].sort_unstable();
                    let change = (vdk0_max - vk1[1]).min((vk1[nb1] - vk1[1]) >> 1);
                    vk1[1] += change;
                    vk1[nb1] -= change;
                }
                vk1[1..=nb1].sort_unstable();
                vk1[0] = k1 as i16;
                for k in 1..=nb1 {
                    if vk1[k] <= 0 {
                        return None;
                    }
                    vk1[k] += vk1[k - 1];
                }
                for k in 0..=nb0 {
                    self.f_master[k] = vk0[k] as u8;
                }
                for k in 1..=nb1 {
                    self.f_master[nb0 + k] = vk1[k] as u8;
                }
                nb0 + nb1
            } else {
                for k in 0..=nb0 {
                    self.f_master[k] = vk0[k] as u8;
                }
                nb0
            };
            if xover >= n {
                return None;
            }
            self.n_master = n;
        }
        Some(())
    }

    fn make_derived(&mut self) -> Option<()> {
        let xover = usize::from(self.spec.xover);
        let n1 = self.n_master - xover;
        let n0 = (n1 + 1) >> 1;
        self.n = [n0, n1];
        self.f_high[..=n1].copy_from_slice(&self.f_master[xover..=xover + n1]);
        let kx = usize::from(self.f_high[0]);
        let m = usize::from(self.f_high[n1]).checked_sub(kx)?;
        if kx + m > 64 || kx > 32 || m > MAXM || m == 0 {
            return None;
        }
        self.kx[1] = kx;
        self.m[1] = m;
        self.f_low[0] = self.f_high[0];
        let odd = n1 & 1;
        for k in 1..=n0 {
            self.f_low[k] = self.f_high[2 * k - odd];
        }
        let nq = round40(i64::from(self.spec.noise_bands) * (LOG2[self.k2] - LOG2[kx])).max(1);
        if nq > 5 {
            return None;
        }
        let nq = nq as usize;
        self.nq = nq;
        self.f_noise[0] = self.f_low[0];
        let mut temp = 0;
        for k in 1..=nq {
            temp += (n0 - temp) / (nq + 1 - k);
            self.f_noise[k] = self.f_low[temp];
        }
        self.make_patches()?;
        self.make_lim();
        self.ch[0].index_noise = 0;
        self.ch[1].index_noise = 0;
        Some(())
    }

    fn make_patches(&mut self) -> Option<()> {
        let (kx, m) = (self.kx[1], self.m[1]);
        let mut msb = self.k0;
        let mut usb = kx;
        let goal = ((1000 << 11) + (self.rate >> 1)) / self.rate;
        let mut k = if (goal as usize) < kx + m {
            let mut k = 0;
            while k < self.n_master && usize::from(self.f_master[k]) < goal as usize {
                k += 1;
            }
            k
        } else {
            self.n_master
        };
        self.patches = 0;
        let (mut last_k, mut last_msb) = (usize::MAX, usize::MAX);
        let mut sb;
        loop {
            if k == last_k && msb == last_msb {
                return None;
            }
            (last_k, last_msb) = (k, msb);
            let mut i = k as isize;
            let mut odd;
            loop {
                sb = usize::from(self.f_master[i as usize]);
                odd = (sb + self.k0) & 1;
                if !(sb > self.k0 - 1 + msb - odd) || i == 0 {
                    break;
                }
                i -= 1;
            }
            if self.patches > 5 {
                return None;
            }
            let num = sb.saturating_sub(usb);
            let start = (self.k0 as isize - odd as isize - num as isize).max(0) as usize;
            self.patch_num[self.patches] = num as u8;
            self.patch_start[self.patches] = start as u8;
            if num > 0 {
                usb = sb;
                msb = sb;
                self.patches += 1;
            } else {
                msb = kx;
            }
            if usize::from(self.f_master[k]).saturating_sub(sb) < 3 {
                k = self.n_master;
            }
            if sb == kx + m {
                break;
            }
        }
        if self.patches > 1 && self.patch_num[self.patches - 1] < 3 {
            self.patches -= 1;
        }
        Some(())
    }

    fn make_lim(&mut self) {
        let n0 = self.n[0];
        if self.lim_bands > 0 {
            // 2^(0.49 / x) as a log2 step, x = 1.2, 2 or 3 bands an
            // octave: 0.49 / x in Q40
            let step = (49i64 << 40) / [120i64, 200, 300][usize::from(self.lim_bands) - 1];
            let mut borders = [0u8; 7];
            borders[0] = self.kx[1] as u8;
            for k in 1..=self.patches {
                borders[k] = borders[k - 1] + self.patch_num[k - 1];
            }
            let mut f = [0u8; 32];
            f[..=n0].copy_from_slice(&self.f_low[..=n0]);
            let mut len = n0 + 1;
            if self.patches > 1 {
                for &b in &borders[1..self.patches] {
                    f[len] = b;
                    len += 1;
                }
            }
            f[..len].sort_unstable();
            let is_border = |v: u8| borders[..=self.patches].contains(&v);
            let mut nlim = n0 + self.patches - 1;
            let (mut inp, mut out) = (1usize, 0usize);
            while out < nlim {
                let (a, b) = (f[inp], f[out]);
                if b > 0 && LOG2[usize::from(a)] - LOG2[usize::from(b)] >= step {
                    out += 1;
                    f[out] = a;
                    inp += 1;
                } else if a == b || !is_border(a) {
                    inp += 1;
                    nlim -= 1;
                } else if !is_border(b) {
                    f[out] = a;
                    inp += 1;
                    nlim -= 1;
                } else {
                    out += 1;
                    f[out] = a;
                    inp += 1;
                }
                if inp >= 32 {
                    break;
                }
            }
            self.f_lim = f;
            self.nlim = nlim;
        } else {
            self.f_lim[0] = self.f_low[0];
            self.f_lim[1] = self.f_low[n0];
            self.nlim = 1;
        }
    }

    fn data(&mut self, r: &mut Bits, elem: u8) -> Result<(), More> {
        let bad = |_| More;
        if elem == 0 {
            if r.read(1)? != 0 {
                r.read(4)?;
            }
            self.grid(r, 0).map_err(bad)?;
            self.dtdf(r, 0)?;
            self.invf(r, 0)?;
            self.envelope(r, 0)?;
            self.noise_floor(r, 0)?;
            self.harmonics(r, 0)?;
        } else {
            if r.read(1)? != 0 {
                r.read(8)?;
            }
            self.coupling = r.read(1)? != 0;
            if self.coupling {
                self.grid(r, 0).map_err(bad)?;
                self.copy_grid();
                self.dtdf(r, 0)?;
                self.dtdf(r, 1)?;
                self.invf(r, 0)?;
                self.ch[1].invf[1] = self.ch[1].invf[0];
                self.ch[1].invf[0] = self.ch[0].invf[0];
                self.envelope(r, 0)?;
                self.noise_floor(r, 0)?;
                self.envelope(r, 1)?;
                self.noise_floor(r, 1)?;
            } else {
                self.grid(r, 0).map_err(bad)?;
                self.grid(r, 1).map_err(bad)?;
                self.dtdf(r, 0)?;
                self.dtdf(r, 1)?;
                self.invf(r, 0)?;
                self.invf(r, 1)?;
                self.envelope(r, 0)?;
                self.envelope(r, 1)?;
                self.noise_floor(r, 0)?;
                self.noise_floor(r, 1)?;
            }
            self.harmonics(r, 0)?;
            self.harmonics(r, 1)?;
        }
        if elem == 0 {
            self.coupling = false;
        }
        // extended data (parametric stereo among it): stepped over
        if r.read(1)? != 0 {
            let mut n = r.read(4)?;
            if n == 15 {
                n += r.read(8)?;
            }
            r.skip(n * 8)?;
        }
        Ok(())
    }

    fn grid(&mut self, r: &mut Bits, c: usize) -> Result<(), ()> {
        let e = |_| ();
        let d = &mut self.ch[c];
        let old = d.num_env;
        d.freq_res[0] = d.freq_res[old];
        d.amp_res = self.amp_res_header;
        d.t_env_old = d.t_env[old];
        let class = r.read(2).map_err(e)? as u8;
        let mut trail = SLOTS as u32 / 2;
        let mut pointer = 0usize;
        let num;
        match class {
            0 => {
                num = 1usize << r.read(2).map_err(e)?;
                if num > ENVS {
                    return Err(());
                }
                if num == 1 {
                    d.amp_res = 0;
                }
                d.t_env[0] = 0;
                d.t_env[num] = trail as u8;
                let step = (trail + (num as u32 >> 1)) / num as u32;
                for i in 0..num - 1 {
                    d.t_env[i + 1] = d.t_env[i] + step as u8;
                }
                let fr = r.read(1).map_err(e)? as u8;
                d.freq_res[1..=num].fill(fr);
            }
            1 => {
                trail += r.read(2).map_err(e)?;
                let rel = r.read(2).map_err(e)? as usize;
                num = rel + 1;
                d.t_env[0] = 0;
                d.t_env[num] = trail as u8;
                for i in (1..=rel).rev() {
                    let v = i32::from(d.t_env[i + 1]) - 2 * r.read(2).map_err(e)? as i32 - 2;
                    d.t_env[i] = u8::try_from(v).map_err(|_| ())?;
                }
                pointer = r.read(CEIL_LOG2[num]).map_err(e)? as usize;
                for i in 0..num {
                    d.freq_res[num - i] = r.read(1).map_err(e)? as u8;
                }
            }
            2 => {
                d.t_env[0] = r.read(2).map_err(e)? as u8;
                let rel = r.read(2).map_err(e)? as usize;
                num = rel + 1;
                d.t_env[num] = trail as u8;
                for i in 0..rel {
                    d.t_env[i + 1] = d.t_env[i] + 2 * r.read(2).map_err(e)? as u8 + 2;
                }
                pointer = r.read(CEIL_LOG2[num]).map_err(e)? as usize;
                for f in &mut d.freq_res[1..=num] {
                    *f = r.read(1).map_err(e)? as u8;
                }
            }
            _ => {
                d.t_env[0] = r.read(2).map_err(e)? as u8;
                trail += r.read(2).map_err(e)?;
                let lead = r.read(2).map_err(e)? as usize;
                let rel = r.read(2).map_err(e)? as usize;
                num = lead + rel + 1;
                if num > ENVS {
                    return Err(());
                }
                d.t_env[num] = trail as u8;
                for i in 0..lead {
                    d.t_env[i + 1] = d.t_env[i] + 2 * r.read(2).map_err(e)? as u8 + 2;
                }
                for i in (num - rel..num).rev() {
                    let v = i32::from(d.t_env[i + 1]) - 2 * r.read(2).map_err(e)? as i32 - 2;
                    d.t_env[i] = u8::try_from(v).map_err(|_| ())?;
                }
                pointer = r.read(CEIL_LOG2[num]).map_err(e)? as usize;
                for f in &mut d.freq_res[1..=num] {
                    *f = r.read(1).map_err(e)? as u8;
                }
            }
        }
        d.num_env = num;
        d.frame_class = class;
        if pointer > num + 1 {
            return Err(());
        }
        for i in 1..=num {
            if d.t_env[i - 1] >= d.t_env[i] {
                return Err(());
            }
        }
        d.num_noise = usize::from(num > 1) + 1;
        d.t_q[0] = d.t_env[0];
        d.t_q[d.num_noise] = d.t_env[num];
        if d.num_noise > 1 {
            let idx = if class == 0 {
                num >> 1
            } else if class & 1 == 1 {
                num - pointer.saturating_sub(1).max(1)
            } else if pointer == 0 {
                1
            } else if pointer == 1 {
                num - 1
            } else {
                pointer - 1
            };
            d.t_q[1] = d.t_env[idx.min(num)];
        }
        d.e_a[0] = -i32::from(d.e_a[1] != old as i32);
        d.e_a[1] = -1;
        if class & 1 == 1 && pointer > 0 {
            d.e_a[1] = (num + 1 - pointer) as i32;
        } else if class == 2 && pointer > 1 {
            d.e_a[1] = pointer as i32 - 1;
        }
        Ok(())
    }

    fn copy_grid(&mut self) {
        let src = self.ch[0];
        let d = &mut self.ch[1];
        d.freq_res[0] = d.freq_res[d.num_env];
        d.t_env_old = d.t_env[d.num_env];
        d.e_a[0] = -i32::from(d.e_a[1] != d.num_env as i32);
        d.freq_res[1..].copy_from_slice(&src.freq_res[1..]);
        d.t_env = src.t_env;
        d.t_q = src.t_q;
        d.num_env = src.num_env;
        d.amp_res = src.amp_res;
        d.num_noise = src.num_noise;
        d.frame_class = src.frame_class;
        d.e_a[1] = src.e_a[1];
    }

    fn dtdf(&mut self, r: &mut Bits, c: usize) -> Result<(), More> {
        let d = &mut self.ch[c];
        for i in 0..d.num_env {
            d.df_env[i] = r.read(1)? as u8;
        }
        for i in 0..d.num_noise {
            d.df_noise[i] = r.read(1)? as u8;
        }
        Ok(())
    }

    fn invf(&mut self, r: &mut Bits, c: usize) -> Result<(), More> {
        let nq = self.nq;
        let d = &mut self.ch[c];
        d.invf[1] = d.invf[0];
        for v in &mut d.invf[0][..nq] {
            *v = r.read(2)? as u8;
        }
        Ok(())
    }

    fn envelope(&mut self, r: &mut Bits, c: usize) -> Result<(), More> {
        let coupled = self.coupling && c == 1;
        let delta = if coupled { 2 } else { 1 };
        let odd = self.n[1] & 1;
        let n = self.n;
        let d = &mut self.ch[c];
        let (bits, tb, fb) = match (coupled, d.amp_res) {
            (true, 1) => (5, &t::T_BAL_30, &t::F_BAL_30),
            (true, _) => (6, &t::T_BAL_15, &t::F_BAL_15),
            (false, 1) => (6, &t::T_ENV_30, &t::F_ENV_30),
            (false, _) => (7, &t::T_ENV_15, &t::F_ENV_15),
        };
        for i in 0..d.num_env {
            let res = usize::from(d.freq_res[i + 1]);
            let count = n[res];
            if d.df_env[i] != 0 {
                let prev_res = usize::from(d.freq_res[i]);
                for j in 0..count {
                    let k = if res == prev_res {
                        j
                    } else if res == 1 {
                        (j + odd) >> 1
                    } else if j == 0 {
                        0
                    } else {
                        2 * j - odd
                    };
                    let v = i32::from(d.env_q[i][k.min(MAXM - 1)]) + delta * huff(r, tb)?;
                    if !(0..=127).contains(&v) {
                        return Err(More);
                    }
                    d.env_q[i + 1][j] = v as i16;
                }
            } else {
                d.env_q[i + 1][0] = (delta * r.read(bits)? as i32) as i16;
                for j in 1..count {
                    let v = i32::from(d.env_q[i + 1][j - 1]) + delta * huff(r, fb)?;
                    if !(0..=127).contains(&v) {
                        return Err(More);
                    }
                    d.env_q[i + 1][j] = v as i16;
                }
            }
        }
        d.env_q[0] = d.env_q[d.num_env];
        Ok(())
    }

    fn noise_floor(&mut self, r: &mut Bits, c: usize) -> Result<(), More> {
        let coupled = self.coupling && c == 1;
        let delta = if coupled { 2 } else { 1 };
        let nq = self.nq;
        let d = &mut self.ch[c];
        let (tb, fb) = if coupled {
            (&t::T_NOISE_BAL_30, &t::F_BAL_30)
        } else {
            (&t::T_NOISE_30, &t::F_ENV_30)
        };
        for i in 0..d.num_noise {
            if d.df_noise[i] != 0 {
                for j in 0..nq {
                    let v = i32::from(d.noise_q[i][j]) + delta * huff(r, tb)?;
                    if !(0..=30).contains(&v) {
                        return Err(More);
                    }
                    d.noise_q[i + 1][j] = v as i16;
                }
            } else {
                d.noise_q[i + 1][0] = (delta * r.read(5)? as i32) as i16;
                for j in 1..nq {
                    let v = i32::from(d.noise_q[i + 1][j - 1]) + delta * huff(r, fb)?;
                    if !(0..=30).contains(&v) {
                        return Err(More);
                    }
                    d.noise_q[i + 1][j] = v as i16;
                }
            }
        }
        d.noise_q[0] = d.noise_q[d.num_noise];
        Ok(())
    }

    fn harmonics(&mut self, r: &mut Bits, c: usize) -> Result<(), More> {
        let n1 = self.n[1];
        let d = &mut self.ch[c];
        d.harm_flag = r.read(1)? != 0;
        if d.harm_flag {
            for h in &mut d.harm[..n1] {
                *h = r.read(1)? as u8;
            }
        }
        Ok(())
    }

    /// No SBR data this frame while running: the last envelope and noise
    /// floor again, without a transient (as FFmpeg's decoder does).
    pub fn repeat(&mut self, elem: u8) {
        if !self.start || self.elem != elem || self.ready {
            return;
        }
        self.reset = false;
        self.kx[0] = self.kx[1];
        self.m[0] = self.m[1];
        let chans = usize::from(elem) + 1;
        for d in &mut self.ch[..chans] {
            let old = d.num_env;
            d.invf[1] = d.invf[0];
            d.freq_res[0] = d.freq_res[old];
            d.freq_res[1] = d.freq_res[old];
            d.t_env_old = d.t_env[old];
            if old > 1 {
                d.env_q[1] = d.env_q[old];
            }
            if d.num_noise > 1 {
                d.noise_q[1] = d.noise_q[d.num_noise];
            }
            d.num_env = 1;
            d.num_noise = 1;
            d.frame_class = 0;
            let t0 = d.t_env_old.saturating_sub(SLOTS as u8 / 2);
            d.t_env[0] = t0;
            d.t_q[0] = t0;
            d.t_env[1] = SLOTS as u8 / 2;
            d.t_q[1] = SLOTS as u8 / 2;
            d.e_a[0] = -i32::from(d.e_a[1] != old as i32);
            d.e_a[1] = -1;
        }
        self.ready = true;
    }

    /// The envelopes and noise floors to energies and ratios (the QMF
    /// domain's: 2^(2 SX) times the standard's energies).
    fn dequant(&mut self, elem: u8) {
        let big = Fl::pow2(66, false); // 1e20: FFmpeg's overflow guard
        let n = self.n;
        let nq = self.nq;
        let scale = 2 * SX;
        if elem == 1 && self.coupling {
            let (a, b) = self.ch.split_at_mut(1);
            let (l, r) = (&mut a[0], &mut b[0]);
            let pan = if l.amp_res != 0 { 12 } else { 24 };
            for e in 1..=l.num_env {
                for k in 0..n[usize::from(l.freq_res[e])] {
                    let (ql, qr) = (i32::from(l.env_q[e][k]), i32::from(r.env_q[e][k]));
                    let (mut t1, t2) = if l.amp_res != 0 {
                        (Fl::pow2(ql + 7, false), Fl::pow2(pan - qr, false))
                    } else {
                        (
                            Fl::pow2((ql >> 1) + 7, ql & 1 == 1),
                            Fl::pow2((pan - qr) >> 1, (pan - qr) & 1 == 1),
                        )
                    };
                    if big.lt(t1) {
                        t1 = Fl::pow2(0, false);
                    }
                    let fac = t1.div(Fl::pow2(0, false).add(t2));
                    let fac_s = Fl {
                        m: fac.m,
                        e: fac.e + scale,
                    };
                    l.env[e][k] = fac_s;
                    r.env[e][k] = fac_s.mul(t2);
                }
            }
            for e in 1..=l.num_noise {
                for k in 0..nq {
                    let t1 = Fl::pow2(6 - i32::from(l.noise_q[e][k]) + 1, false);
                    let t2 = Fl::pow2(12 - i32::from(r.noise_q[e][k]), false);
                    let fac = t1.div(Fl::pow2(0, false).add(t2));
                    l.noise[e][k] = fac;
                    r.noise[e][k] = fac.mul(t2);
                }
            }
        } else {
            for d in &mut self.ch[..usize::from(elem) + 1] {
                for e in 1..=d.num_env {
                    for k in 0..n[usize::from(d.freq_res[e])] {
                        let q = i32::from(d.env_q[e][k]);
                        let mut v = if d.amp_res != 0 {
                            Fl::pow2(q + 6, false)
                        } else {
                            Fl::pow2((q >> 1) + 6, q & 1 == 1)
                        };
                        if big.lt(v) {
                            v = Fl::pow2(0, false);
                        }
                        d.env[e][k] = Fl {
                            m: v.m,
                            e: v.e + scale,
                        };
                    }
                }
                for e in 1..=d.num_noise {
                    for k in 0..nq {
                        d.noise[e][k] = Fl::pow2(6 - i32::from(d.noise_q[e][k]), false);
                    }
                }
            }
        }
    }

    /// Before a frame's channels: the dequantization, once.
    pub fn begin(&mut self, arena: &mut [i32], elem: u8) {
        if self.fresh {
            self.fresh = false;
            arena[..2 * CH_WORDS].fill(0);
            for c in &mut self.ch {
                c.v_off = VBUF - 1152;
            }
        }
        if elem != self.elem && self.start {
            self.turnoff();
        }
        if self.start && self.ready {
            self.dequant(elem);
        }
    }

    /// After a frame's channels.
    pub fn end(&mut self) {
        self.ready = false;
    }

    /// Channel `c`: the core's 1,024 samples (16-bit units x 256) in,
    /// 2,048 at twice the rate out.
    #[inline(never)]
    pub fn apply(&mut self, arena: &mut [i32], c: usize, core: &[i32], out: &mut [i16]) {
        let (state, scratch) = arena.split_at_mut(2 * CH_WORDS);
        let st = &mut state[c * CH_WORDS..(c + 1) * CH_WORDS];
        self.analysis(st, scratch, core);
        let running = self.start && self.ready;
        if running {
            self.hf(st, scratch, c);
        }
        self.synthesis(st, scratch, c, running, out);
    }

    /// The analysis bank: 32 slots of 32 subbands into the low band (with
    /// the last frame's 8 slots ahead), the tail kept for the next frame.
    #[inline(never)]
    fn analysis(&self, st: &mut [i32], scratch: &mut [i32], core: &[i32]) {
        let (low, rest) = scratch.split_at_mut(XHIGH - XLOW);
        let buf = &mut rest[..288 + 1024];
        buf[..288].copy_from_slice(&st[ANA..ANA + 288]);
        buf[288..].copy_from_slice(&core[..1024]);
        let (kx0, kx1) = (self.kx[0].min(32), self.kx[1].min(32));
        for k in 0..32 {
            for i in 0..HFGEN {
                let at = (k * LOWS + i) * 2;
                let from = (i * 32 + k) * 2;
                let (re, im) = if k < kx0 {
                    (st[WTAIL + from], st[WTAIL + from + 1])
                } else {
                    (0, 0)
                };
                low[at] = re;
                low[at + 1] = im;
            }
        }
        let mut u = [0i32; 64];
        for s in 0..SLOTS {
            let base = 32 * s;
            for (n, un) in u.iter_mut().enumerate() {
                let mut acc = 0i64;
                for j in 0..5 {
                    let m = n + 64 * j;
                    acc += i64::from(buf[base + 319 - m]) * i64::from(t::WINDOW[2 * m]);
                }
                *un = (acc >> 31) as i32;
            }
            let peak = u.iter().fold(0u32, |a, &v| a.max(v.unsigned_abs()));
            if peak == 0 {
                for k in 0..32 {
                    let at = (k * LOWS + HFGEN + s) * 2;
                    low[at] = 0;
                    low[at + 1] = 0;
                }
                continue;
            }
            // the block's top at 2^28; X[k] = C[k] - i C[63 - k], C the
            // DCT-IV of u folded (u[0] at 0, u[n] at 2n - 1 to 63, minus
            // u[n] at 128 - 2n past it): one 32-point FFT where the sum
            // took one of 64 points (the bank's real input used whole)
            let sh = peak.leading_zeros() as i32 - 4;
            let at = |n: usize| if sh >= 0 { u[n] << sh } else { u[n] >> -sh };
            let mut w = [0i32; 64];
            w[0] = at(0);
            for n in 1..33 {
                w[2 * n - 1] = at(n);
            }
            for n in 33..64 {
                w[128 - 2 * n] = -at(n);
            }
            let mut cs = [0i64; 64];
            dct4(&w, &mut cs);
            let shift = SX - 1 - sh - 1;
            for k in 0..32 {
                let at = (k * LOWS + HFGEN + s) * 2;
                low[at] = shift_sat(cs[k], shift - 31);
                low[at + 1] = shift_sat(-cs[63 - k], shift - 31);
            }
        }
        st[ANA..ANA + 288].copy_from_slice(&buf[1024..1024 + 288]);
        for k in 0..32 {
            for i in 0..HFGEN {
                let at = (k * LOWS + SLOTS + i) * 2;
                let to = (i * 32 + k) * 2;
                st[WTAIL + to] = low[at];
                st[WTAIL + to + 1] = low[at + 1];
            }
            if k >= kx1 {
                low[(k * LOWS + HFGEN) * 2..(k * LOWS + LOWS) * 2].fill(0);
            }
        }
    }

    /// The high band: inverse filtering, the patches, the envelope's
    /// gains, noise and sinusoids, into the frame's high-band slots.
    #[inline(never)]
    fn hf(&mut self, st: &mut [i32], scratch: &mut [i32], c: usize) {
        let kx = self.kx[1];
        let m_max = self.m[1];
        // chirp factors from the inverse filtering levels
        {
            let d = &mut self.ch[c];
            const BW: [i32; 4] = [0, 805_306_368, 966_367_642, 1_052_266_988];
            for i in 0..self.nq {
                let mut new = if d.invf[0][i] + d.invf[1][i] == 1 {
                    644_245_094
                } else {
                    BW[usize::from(d.invf[0][i] & 3)]
                };
                let old = i64::from(d.bw[i]);
                new = if new < d.bw[i] {
                    ((i64::from(new) * 3 + old) >> 2) as i32
                } else {
                    ((i64::from(new) * 29 + old * 3) >> 5) as i32
                };
                d.bw[i] = if new < (1 << 24) { 0 } else { new };
            }
        }
        let (low, rest) = scratch.split_at_mut(XHIGH - XLOW);
        let (high, rest) = rest.split_at_mut(YBUF - XHIGH);
        let (ybuf, rest) = rest.split_at_mut(GAINS - YBUF);
        let (gains, rest) = rest.split_at_mut(ECURR - GAINS);
        let ecurr = &mut rest[..FFTW - ECURR];
        // borrowed, not copied: the channel's state is kilobytes (a copy
        // made this function's frame 5 KiB, xtask/src/frames.rs)
        let d = &self.ch[c];
        let (lo, hi) = (
            2 * usize::from(d.t_env[0]),
            2 * usize::from(d.t_env[d.num_env]),
        );
        // the patches: each high band a low band filtered by its LPC
        let mut k = kx;
        let mut alpha = [[0i32; 4]; 32];
        let mut have = [false; 32];
        for j in 0..self.patches {
            for x in 0..usize::from(self.patch_num[j]) {
                let p = usize::from(self.patch_start[j]) + x;
                if k >= kx + m_max || p >= 32 {
                    break;
                }
                let mut g = 0;
                while g <= self.nq && k >= usize::from(self.f_noise[g]) {
                    g += 1;
                }
                let g = g.saturating_sub(1).min(4);
                if !have[p] {
                    alpha[p] = lpc(&low[p * LOWS * 2..(p + 1) * LOWS * 2]);
                    have[p] = true;
                }
                let bw = i64::from(d.bw[g]);
                let bw2 = (bw * bw) >> 30;
                let a = alpha[p];
                // alpha1 bw^2, alpha0 bw (Q28)
                // 32 bits wide (|alpha| below 4 in Q28, bw below 1), so the
                // filter's products are 32 x 32 to 64 (one SMLAL each)
                let a1r = i64::from(((i64::from(a[0]) * bw2) >> 30) as i32);
                let a1i = i64::from(((i64::from(a[1]) * bw2) >> 30) as i32);
                let a0r = i64::from(((i64::from(a[2]) * bw) >> 30) as i32);
                let a0i = i64::from(((i64::from(a[3]) * bw) >> 30) as i32);
                let src = &low[p * LOWS * 2..(p + 1) * LOWS * 2];
                let dst = &mut high[(k - kx) * LOWS * 2..(k - kx + 1) * LOWS * 2];
                for i in lo..hi.min(LOWS - ADJ) {
                    let n = i + ADJ;
                    let (x2r, x2i) = (i64::from(src[2 * (n - 2)]), i64::from(src[2 * (n - 2) + 1]));
                    let (x1r, x1i) = (i64::from(src[2 * (n - 1)]), i64::from(src[2 * (n - 1) + 1]));
                    let re = ((x2r * a1r - x2i * a1i + x1r * a0r - x1i * a0i) >> 28)
                        + i64::from(src[2 * n]);
                    let im = ((x2i * a1r + x2r * a1i + x1i * a0r + x1r * a0i) >> 28)
                        + i64::from(src[2 * n + 1]);
                    dst[2 * n] = sat(re);
                    dst[2 * n + 1] = sat(im);
                }
                k += 1;
            }
        }
        for kk in k..kx + m_max {
            high[(kk - kx) * LOWS * 2..(kk - kx + 1) * LOWS * 2].fill(0);
        }
        // the envelope now (its energy per band)
        for e in 0..d.num_env {
            let ilb = 2 * usize::from(d.t_env[e]) + ADJ;
            let iub = (2 * usize::from(d.t_env[e + 1]) + ADJ).min(LOWS);
            if ilb >= LOWS {
                break;
            }
            let slots = (iub - ilb) as u64;
            let energy = |m: usize| -> u64 {
                let row = &high[m * LOWS * 2..(m + 1) * LOWS * 2];
                let mut s = 0u64;
                for i in ilb..iub {
                    let (re, im) = (i64::from(row[2 * i]), i64::from(row[2 * i + 1]));
                    s += ((re * re) as u64 >> 6) + ((im * im) as u64 >> 6);
                }
                s
            };
            if self.interpol != 0 {
                for m in 0..m_max {
                    let v = Fl::from_u64(energy(m), 6).div(Fl::from_u64(slots, 0));
                    put_fl(ecurr, e * MAXM + m, v);
                }
            } else {
                let res = usize::from(d.freq_res[e + 1]);
                let table: &[u8] = if res == 1 { &self.f_high } else { &self.f_low };
                for p in 0..self.n[res] {
                    let (a, b) = (usize::from(table[p]), usize::from(table[p + 1]));
                    let mut sum = Fl::ZERO;
                    for kk in a..b {
                        sum = sum.add(Fl::from_u64(energy(kk - kx), 6));
                    }
                    let v = sum.div(Fl::from_u64(slots * (b - a) as u64, 0));
                    for kk in a..b {
                        put_fl(ecurr, e * MAXM + kk - kx, v);
                    }
                }
            }
        }
        // mapping: the envelope, noise and sinusoids to each band
        let mut s_mapped = [[false; MAXM]; ENVS];
        let mut s_index = [[0u8; MAXM]; ENVS + 1];
        s_index[0] = d.s_index[0];
        for e in 0..d.num_env {
            let res = usize::from(d.freq_res[e + 1]);
            let table: &[u8] = if res == 1 { &self.f_high } else { &self.f_low };
            if d.harm_flag {
                for i in 0..self.n[1] {
                    let mid =
                        ((usize::from(self.f_high[i]) + usize::from(self.f_high[i + 1])) >> 1) - kx;
                    if mid < MAXM {
                        s_index[e + 1][mid] =
                            d.harm[i] * u8::from(e as i32 >= d.e_a[1] || s_index[0][mid] == 1);
                    }
                }
            }
            for i in 0..self.n[res] {
                let (a, b) = (usize::from(table[i]) - kx, usize::from(table[i + 1]) - kx);
                let b = b.min(MAXM);
                let present = s_index[e + 1][a.min(b)..b].iter().any(|&v| v != 0);
                s_mapped[e][a.min(b)..b].fill(present);
            }
        }
        // the next frame's first row, kept once the borrow of the channel
        // ends (the assembly below)
        let s_next = s_index[d.num_env];
        // the gains
        // the limiter's gains: -3, 0 and 3 dB, and off (1e10)
        let lim = [
            Fl::from_u64(3_040_622_097, -32),
            Fl::pow2(0, false),
            Fl::from_u64(6_066_813_104, -32),
            Fl::from_u64(10_000_000_000, 0),
        ][usize::from(self.lim_gains & 3)];
        let one = Fl::pow2(0, false);
        // the standard's 1 and FLT_EPSILON in our domain's energies
        let one_e = Fl::pow2(2 * SX, false);
        let eps = Fl::pow2(2 * SX - 23, false);
        let gain_cap = Fl::from_u64(100_000, 0);
        let boost_cap = Fl::from_u64(6_807_064_427, -32); // 1.584893192
        for e in 0..d.num_env {
            let delta = !(e as i32 == d.e_a[1] || e as i32 == d.e_a[0]);
            let res = usize::from(d.freq_res[e + 1]);
            let table: &[u8] = if res == 1 { &self.f_high } else { &self.f_low };
            let kq = usize::from(d.num_noise > 1 && d.t_env[e] >= d.t_q[1]);
            let mut e_orig = [Fl::ZERO; MAXM];
            let mut qm = [Fl::ZERO; MAXM];
            for i in 0..self.n[res] {
                for m in usize::from(table[i])..usize::from(table[i + 1]) {
                    if m - kx < MAXM {
                        e_orig[m - kx] = d.env[e + 1][i];
                    }
                }
            }
            for i in 0..self.nq {
                for m in usize::from(self.f_noise[i])..usize::from(self.f_noise[i + 1]) {
                    if m - kx < MAXM {
                        qm[m - kx] = d.noise[kq + 1][i];
                    }
                }
            }
            let mut g = [Fl::ZERO; MAXM];
            let mut q = [Fl::ZERO; MAXM];
            let mut s = [Fl::ZERO; MAXM];
            for kl in 0..self.nlim {
                let (a, b) = (
                    usize::from(self.f_lim[kl]).saturating_sub(kx).min(m_max),
                    usize::from(self.f_lim[kl + 1])
                        .saturating_sub(kx)
                        .min(m_max),
                );
                let (mut so, mut sc) = (Fl::ZERO, Fl::ZERO);
                for m in a..b {
                    let ec = get_fl(ecurr, e * MAXM + m);
                    let temp = e_orig[m].div(one.add(qm[m]));
                    q[m] = temp.mul(qm[m]).sqrt();
                    s[m] = if s_index[e + 1][m] != 0 {
                        temp.sqrt()
                    } else {
                        Fl::ZERO
                    };
                    let den = one_e.add(ec);
                    g[m] = if s_mapped[e][m] {
                        e_orig[m].mul(qm[m]).div(den.mul(one.add(qm[m]))).sqrt()
                    } else if delta {
                        e_orig[m].div(den.mul(one.add(qm[m]))).sqrt()
                    } else {
                        e_orig[m].div(den).sqrt()
                    };
                    so = so.add(e_orig[m]);
                    sc = sc.add(ec);
                }
                let gmax = lim.mul(eps.add(so).div(eps.add(sc)).sqrt()).min(gain_cap);
                for m in a..b {
                    if g[m].m != 0 {
                        q[m] = q[m].min(q[m].mul(gmax).div(g[m]));
                    }
                    g[m] = g[m].min(gmax);
                }
                let (mut so, mut sc) = (Fl::ZERO, Fl::ZERO);
                for m in a..b {
                    let ec = get_fl(ecurr, e * MAXM + m);
                    so = so.add(e_orig[m]);
                    let mut v = ec.mul(g[m]).mul(g[m]).add(s[m].mul(s[m]));
                    if delta && s[m].m == 0 {
                        v = v.add(q[m].mul(q[m]));
                    }
                    sc = sc.add(v);
                }
                let boost = eps.add(so).div(eps.add(sc)).sqrt().min(boost_cap);
                for m in a..b {
                    g[m] = g[m].mul(boost);
                    q[m] = q[m].mul(boost);
                    s[m] = s[m].mul(boost);
                }
            }
            for m in 0..m_max {
                put64(gains, (e * MAXM + m) * 3, g[m].fixed(30, 1 << 50));
                put64(gains, (e * MAXM + m) * 3 + 1, q[m].fixed(16, 1 << 46));
                put64(gains, (e * MAXM + m) * 3 + 2, s[m].fixed(16, 1 << 46));
            }
        }
        // assembly: the smoothed gains on the generated band, then noise
        // or sinusoids, slot by slot
        // h_smooth in Q30 (the standard's five taps)
        const H: [u64; 5] = [
            357_913_941,
            323_736_201,
            234_257_716,
            123_656_225,
            34_177_740,
        ];
        let smooth = self.smoothing == 0;
        let (ghist, qhist) = st[GHIST..CH_WORDS].split_at_mut(QHIST - GHIST);
        if self.reset {
            for j in 0..4 {
                for m in 0..m_max {
                    put64(ghist, j * MAXM + m, get64(gains, m * 3));
                    put64(qhist, j * MAXM + m, get64(gains, m * 3 + 1));
                }
            }
        }
        self.ch[c].s_index[0] = s_next;
        let d = &mut self.ch[c];
        let mut index_noise = d.index_noise;
        let mut index_sine = d.index_sine;
        for e in 0..d.num_env {
            let transient = e as i32 == d.e_a[0] || e as i32 == d.e_a[1];
            for i in 2 * usize::from(d.t_env[e])..2 * usize::from(d.t_env[e + 1]) {
                if i >= SLOTS + 6 {
                    break;
                }
                let row = &mut ybuf[i * MAXM * 2..(i + 1) * MAXM * 2];
                for m in 0..m_max {
                    let gcur = get64(gains, (e * MAXM + m) * 3);
                    let qcur = get64(gains, (e * MAXM + m) * 3 + 1);
                    let (gf, qf) = if smooth && !transient {
                        let mut gs = u128::from(gcur) * u128::from(H[0]);
                        let mut qs = u128::from(qcur) * u128::from(H[0]);
                        for j in 0..4 {
                            let row = (3 - j) * MAXM + m;
                            gs += u128::from(get64(ghist, row)) * u128::from(H[j + 1]);
                            qs += u128::from(get64(qhist, row)) * u128::from(H[j + 1]);
                        }
                        ((gs >> 30) as u64, (qs >> 30) as u64)
                    } else {
                        (gcur, qcur)
                    };
                    // the history: rows shift, this slot's gains last
                    for j in 0..3 {
                        let v = get64(ghist, (j + 1) * MAXM + m);
                        put64(ghist, j * MAXM + m, v);
                        let v = get64(qhist, (j + 1) * MAXM + m);
                        put64(qhist, j * MAXM + m, v);
                    }
                    put64(ghist, 3 * MAXM + m, gcur);
                    put64(qhist, 3 * MAXM + m, qcur);
                    let x = &high[m * LOWS * 2 + (i + ADJ) * 2..];
                    row[2 * m] = mul_gain(x[0], gf);
                    row[2 * m + 1] = mul_gain(x[1], gf);
                    if !transient {
                        // noise or a sinusoid
                        let noise = (index_noise + m + 1) & 0x1FF;
                        let sm = get64(gains, (e * MAXM + m) * 3 + 2);
                        if sm != 0 {
                            let v = (sm >> 16) as i64;
                            let (s0, s1) = sine_sign(index_sine, kx, m);
                            row[2 * m] = sat(i64::from(row[2 * m]) + v * s0);
                            row[2 * m + 1] = sat(i64::from(row[2 * m + 1]) + v * s1);
                        } else {
                            let [nr, ni] = t::NOISE[noise];
                            // the Q16 amplitude by the Q31 noise, >> 47:
                            // the amplitude's halves each 32 x 32 to 64
                            // (exact: the low half's product only adds
                            // its top word before the last shift), where
                            // a 128-bit product is a library call
                            let (qh, ql) = ((qf >> 32) as u32, qf as u32);
                            let add = |n: i32| {
                                let n = i64::from(n);
                                (i64::from(qh) * n + ((i64::from(ql) * n) >> 32)) >> 15
                            };
                            row[2 * m] = sat(i64::from(row[2 * m]) + add(nr));
                            row[2 * m + 1] = sat(i64::from(row[2 * m + 1]) + add(ni));
                        }
                    } else {
                        // a transient's envelope: the sinusoid alone, on the
                        // real or imaginary part by the slot's phase, the
                        // odd bands' sign flipped on the imaginary
                        let sm = get64(gains, (e * MAXM + m) * 3 + 2);
                        if sm != 0 {
                            let idx = index_sine & 1;
                            let a = 1 - (((index_sine + (kx & 1)) & 2) as i64);
                            let sign = if m & 1 == 1 && idx == 1 { -a } else { a };
                            let v = (sm >> 16) as i64 * sign;
                            row[2 * m + idx] = sat(i64::from(row[2 * m + idx]) + v);
                        }
                    }
                }
                index_noise = (index_noise + m_max) & 0x1FF;
                index_sine = (index_sine + 1) & 3;
            }
        }
        d.index_noise = index_noise;
        d.index_sine = index_sine;
    }

    /// The synthesis bank: 32 slots of 64 subbands (the low band, the
    /// high band from this frame or the last's tail) to 2,048 samples.
    #[inline(never)]
    fn synthesis(
        &mut self,
        st: &mut [i32],
        scratch: &mut [i32],
        c: usize,
        running: bool,
        out: &mut [i16],
    ) {
        let (low, rest) = scratch.split_at_mut(XHIGH - XLOW);
        let (_, rest) = rest.split_at_mut(YBUF - XHIGH);
        let (ybuf, _) = rest.split_at_mut(GAINS - YBUF);
        let d = self.ch[c];
        let i_temp = (2 * usize::from(d.t_env_old)).saturating_sub(SLOTS);
        let (kx0, m0) = (self.kx[0].min(32), self.m[0]);
        let (kx1, m1) = (self.kx[1].min(32), if running { self.m[1] } else { 0 });
        let mut v_off = d.v_off;
        let mut x = [0i32; 128];
        for i in 0..SLOTS {
            x.fill(0);
            let (kx, mm) = if i < i_temp { (kx0, m0) } else { (kx1, m1) };
            for k in 0..kx {
                let at = (k * LOWS + i + ADJ) * 2;
                x[2 * k] = low[at];
                x[2 * k + 1] = low[at + 1];
            }
            for m in 0..mm.min(MAXM) {
                if kx + m >= 64 {
                    break;
                }
                let (re, im) = if i < i_temp {
                    let at = YTAIL + (i * MAXM + m) * 2;
                    (st[at], st[at + 1])
                } else {
                    (ybuf[(i * MAXM + m) * 2], ybuf[(i * MAXM + m) * 2 + 1])
                };
                x[2 * (kx + m)] = re;
                x[2 * (kx + m) + 1] = im;
            }
            // the slot's 128 new values of v
            if v_off < 128 {
                st.copy_within(VOFF..VOFF + 1152, VOFF + VBUF - 1152);
                v_off = VBUF - 1152 - 128;
            } else {
                v_off -= 128;
            }
            let v = &mut st[VOFF + v_off..VOFF + v_off + 128];
            let peak = x.iter().fold(0u32, |a, &w| a.max(w.unsigned_abs()));
            if peak == 0 {
                v.fill(0);
            } else {
                // v[i] = S[i] - C[i] and v[127 - i] = S[i] + C[i], with C
                // the DCT-IV of the real parts and S the DST-IV of the
                // imaginary ones (the DCT-IV of them reversed, every other
                // value negated): two 32-point FFTs in place of the sum's
                // one of 128 points, half its inputs zero (the transform
                // FFmpeg's bank makes by its IMDCT halves)
                let sh = peak.leading_zeros() as i32 - 4;
                let (mut re, mut im) = ([0i32; 64], [0i32; 64]);
                for k in 0..64 {
                    let (xr, xi) = if sh >= 0 {
                        (x[2 * k] << sh, x[2 * k + 1] << sh)
                    } else {
                        (x[2 * k] >> -sh, x[2 * k + 1] >> -sh)
                    };
                    re[k] = xr;
                    im[63 - k] = xi;
                }
                let (mut cs, mut sn) = ([0i64; 64], [0i64; 64]);
                dct4(&re, &mut cs);
                dct4(&im, &mut sn);
                let shift = VQ + 1 - SX - sh - 2;
                for i in 0..64 {
                    let s = if i % 2 == 0 { sn[i] } else { -sn[i] };
                    v[i] = shift_sat(s - cs[i], shift - 31);
                    v[127 - i] = shift_sat(s + cs[i], shift - 31);
                }
            }
            let v = &st[VOFF + v_off..VOFF + v_off + 1280];
            const OFF: [usize; 10] = [0, 192, 256, 448, 512, 704, 768, 960, 1024, 1216];
            for n in 0..64 {
                let mut acc = 0i64;
                for (j, &o) in OFF.iter().enumerate() {
                    acc += i64::from(v[o + n]) * i64::from(t::WINDOW[64 * j + n]);
                }
                let s = (acc + (1i64 << (30 + VQ))) >> (31 + VQ);
                out[64 * i + n] = s.clamp(-32_768, 32_767) as i16;
            }
        }
        self.ch[c].v_off = v_off;
        // the high band's slots past the frame, for the next
        if running {
            for i in 0..6 {
                for m in 0..MAXM {
                    let at = YTAIL + (i * MAXM + m) * 2;
                    st[at] = ybuf[((SLOTS + i) * MAXM + m) * 2];
                    st[at + 1] = ybuf[((SLOTS + i) * MAXM + m) * 2 + 1];
                }
            }
            ybuf.fill(0);
        } else {
            st[YTAIL..YTAIL + 6 * MAXM * 2].fill(0);
        }
    }
}

const CEIL_LOG2: [u32; 6] = [0, 1, 2, 2, 3, 3];

/// The sinusoid's signs for slot phase `index` at band `m` (FFmpeg's
/// hf_apply_noise variants: 1, j, -1, -j, the imaginary one alternating
/// with the band and the band's parity).
fn sine_sign(index: usize, kx: usize, m: usize) -> (i64, i64) {
    let alt = if (kx + m) & 1 == 0 { 1 } else { -1 };
    match index {
        0 => (1, 0),
        1 => (0, alt),
        2 => (-1, 0),
        _ => (0, -alt),
    }
}

fn huff(r: &mut Bits, b: &Book) -> Result<i32, More> {
    let (mut code, mut first, mut index) = (0u32, 0u32, 0usize);
    for len in 1..=MAXLEN {
        code |= r.read(1)?;
        let count = u32::from(b.counts[len]);
        if code < first + count {
            return Ok(i32::from(b.syms[index + (code - first) as usize]));
        }
        index += count as usize;
        first = (first + count) << 1;
        code <<= 1;
    }
    Err(More)
}

/// The order-2 LPC of a low band's 40 slots (the covariance method, as
/// the standard's inverse filtering): alpha1 then alpha0, Q28 each, or
/// zeros where unstable.
#[inline(never)]
fn lpc(x: &[i32]) -> [i32; 4] {
    // the band's top at 2^26 (the products' sums then fit 64 bits)
    let peak = x.iter().fold(0u32, |a, &v| a.max(v.unsigned_abs()));
    if peak == 0 {
        return [0; 4];
    }
    let sh = peak.leading_zeros() as i32 - 6;
    // each value 32 bits wide (at most 2^26), widened as it is used: the
    // products then 32 x 32 to 64 (one SMLAL on the XScale; 64 x 64 is a
    // library call of three multiplies)
    let v = |i: usize| -> (i64, i64) {
        let (re, im) = (x[2 * i], x[2 * i + 1]);
        let (re, im) = if sh >= 0 {
            (re << sh, im << sh)
        } else {
            (re >> -sh, im >> -sh)
        };
        (i64::from(re), i64::from(im))
    };
    let (mut r0, mut r1r, mut r1i) = (0i64, 0i64, 0i64);
    let (x0, x2) = (v(0), v(2));
    let mut r2r = x0.0 * x2.0 + x0.1 * x2.1;
    let mut r2i = x0.0 * x2.1 - x0.1 * x2.0;
    for i in 1..38 {
        let (a, b, c) = (v(i), v(i + 1), v(i + 2));
        r0 += a.0 * a.0 + a.1 * a.1;
        r1r += a.0 * b.0 + a.1 * b.1;
        r1i += a.0 * b.1 - a.1 * b.0;
        r2r += a.0 * c.0 + a.1 * c.1;
        r2i += a.0 * c.1 - a.1 * c.0;
    }
    let (x0, x1, x38, x39) = (v(0), v(1), v(38), v(39));
    // phi[0][0] (lag 1, last), phi[0][1] (lag 2), phi[1][0] (r0 + last),
    // phi[1][1] (lag 1, first), phi[2][1] (r0 + first)
    let p00r = r1r + x38.0 * x39.0 + x38.1 * x39.1;
    let p00i = r1i + x38.0 * x39.1 - x38.1 * x39.0;
    let (p01r, p01i) = (r2r, r2i);
    let p10 = r0 + x38.0 * x38.0 + x38.1 * x38.1;
    let p11r = r1r + x0.0 * x1.0 + x0.1 * x1.1;
    let p11i = r1i + x0.0 * x1.1 - x0.1 * x1.0;
    let p21 = r0 + x0.0 * x0.0 + x0.1 * x0.1;
    // every term at most 2^30 (a common shift), then the products
    let big = [p00r, p00i, p01r, p01i, p10, p11r, p11i, p21]
        .iter()
        .fold(0u64, |a, &w| a.max(w.unsigned_abs()));
    let s = (64 - big.leading_zeros() as i32 - 30).max(0);
    let n = |w: i64| w >> s;
    let (p00r, p00i, p01r, p01i, p10, p11r, p11i, p21) = (
        n(p00r),
        n(p00i),
        n(p01r),
        n(p01i),
        n(p10),
        n(p11r),
        n(p11i),
        n(p21),
    );
    let mag11 = p11r * p11r + p11i * p11i;
    let dk = p21 * p10 - (mag11 - mag11 / 1_000_001);
    let (mut a1r, mut a1i) = (0i64, 0i64);
    if dk != 0 {
        let tr = p00r * p11r - p00i * p11i - p01r * p10;
        let ti = p00r * p11i + p00i * p11r - p01i * p10;
        a1r = div_q28(tr, dk);
        a1i = div_q28(ti, dk);
    }
    let (mut a0r, mut a0i) = (0i64, 0i64);
    if p10 != 0 {
        // phi00 + alpha1 phi11 (conj), over phi10; alpha1 in Q28
        let tr = i128::from(p00r << 28)
            + i128::from(a1r) * i128::from(p11r)
            + i128::from(a1i) * i128::from(p11i);
        let ti = i128::from(p00i << 28) + i128::from(a1i) * i128::from(p11r)
            - i128::from(a1r) * i128::from(p11i);
        let cap = i128::from(8i64 << 28);
        a0r = (-tr / i128::from(p10)).clamp(-cap, cap) as i64;
        a0i = (-ti / i128::from(p10)).clamp(-cap, cap) as i64;
    }
    let (a0r, a0i) = (
        a0r.clamp(-(8 << 28), 8 << 28),
        a0i.clamp(-(8 << 28), 8 << 28),
    );
    let lim = 16i128 << 56; // |alpha|^2 at 16, Q56
    let sq = |a: i64, b: i64| i128::from(a) * i128::from(a) + i128::from(b) * i128::from(b);
    if sq(a1r, a1i) >= lim || sq(a0r, a0i) >= lim {
        return [0; 4];
    }
    [a1r as i32, a1i as i32, a0r as i32, a0i as i32]
}

/// `num / den` in Q28, saturated past +-8 (the caller refuses past 4).
fn div_q28(num: i64, den: i64) -> i64 {
    // both at most 2^61: scale so num x 2^28 fits
    let (mut n, mut d) = (num, den);
    while n.unsigned_abs() >= 1 << 34 || d.unsigned_abs() >= 1 << 62 {
        n >>= 1;
        d >>= 1;
    }
    if d == 0 {
        return 0;
    }
    ((n << 28) / d).clamp(-(8 << 28), 8 << 28)
}

fn sat(v: i64) -> i32 {
    v.clamp(-(1 << 31) + 1, (1 << 31) - 1) as i32
}

/// `v x 2^shift` rounded, saturated.
fn shift_sat(v: i64, shift: i32) -> i32 {
    if shift >= 0 {
        if shift >= 32 {
            return sat(v.signum() * i64::MAX);
        }
        sat(v.saturating_mul(1 << shift))
    } else if shift <= -63 {
        0
    } else {
        sat((v + (1 << (-shift - 1))) >> -shift)
    }
}

/// `x` times a Q30 gain.
fn mul_gain(x: i32, g: u64) -> i32 {
    if g == 0 || x == 0 {
        return 0;
    }
    // g at most 2^50: split so the product fits, each half 32 bits wide
    // so the products are one SMULL each on the XScale (64 x 64 is three
    // multiplies)
    let lo = i64::from((g & 0xF_FFFF) as i32);
    let w = (i64::from(x) * lo) >> 30;
    let v = match i32::try_from(g >> 20) {
        Ok(hi) => (i64::from(x) * i64::from(hi)) >> 10,
        Err(_) => (i64::from(x) * (g >> 20) as i64) >> 10,
    };
    sat(v + w)
}

fn put64(a: &mut [i32], i: usize, v: u64) {
    a[2 * i] = v as u32 as i32;
    a[2 * i + 1] = (v >> 32) as u32 as i32;
}

fn get64(a: &[i32], i: usize) -> u64 {
    u64::from(a[2 * i] as u32) | (u64::from(a[2 * i + 1] as u32) << 32)
}

fn put_fl(a: &mut [i32], i: usize, v: Fl) {
    a[2 * i] = v.m as i32;
    a[2 * i + 1] = v.e;
}

fn get_fl(a: &[i32], i: usize) -> Fl {
    Fl {
        m: a[2 * i] as u32,
        e: a[2 * i + 1],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no SBR header the banks alone: the core's tone comes back at
    /// twice the rate (the standard's analysis and synthesis reconstruct,
    /// 577 output samples late).
    #[test]
    fn the_banks_alone_give_the_core_back() {
        extern crate std;
        use std::vec;
        let mut s = Box::new(Sbr::NEW);
        s.start(44_100);
        let mut arena = vec![0i32; WORDS];
        let mut got = vec![];
        let f = 1000.0f64;
        for fr in 0..6 {
            let core: std::vec::Vec<i32> = (0..1024)
                .map(|n| {
                    let t = (fr * 1024 + n) as f64 / 22_050.0;
                    (10_000.0 * 256.0 * (2.0 * core::f64::consts::PI * f * t).sin()) as i32
                })
                .collect();
            let mut out = [0i16; 2048];
            s.begin(&mut arena, 0);
            s.apply(&mut arena, 0, &core, &mut out);
            s.end();
            got.extend_from_slice(&out);
        }
        // the best delay and the worst error against the tone
        let mut best = (f64::MAX, 0);
        for d in 0..1200 {
            let mut e = 0.0;
            for (n, &v) in got.iter().enumerate().take(8192).skip(4096) {
                let t = (n - d) as f64 / 44_100.0;
                let want = 10_000.0 * (2.0 * core::f64::consts::PI * f * t).sin();
                e += (f64::from(v) - want).abs();
            }
            if e < best.0 {
                best = (e, d);
            }
        }
        let mut worst = 0.0f64;
        for (n, &v) in got.iter().enumerate().take(8192).skip(4096) {
            let t = (n - best.1) as f64 / 44_100.0;
            let want = 10_000.0 * (2.0 * core::f64::consts::PI * f * t).sin();
            worst = worst.max((f64::from(v) - want).abs());
        }
        assert!(
            worst < 30.0,
            "the banks reconstruct within their own aliasing"
        );
    }
}
