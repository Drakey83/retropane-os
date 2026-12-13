//! AAC-LC for the music player (R758, docs/design/music-rule0.md): the
//! codec of iTunes' and most phones' M4A files. A frame (one MP4 sample, or
//! one ADTS frame's payload) in, 1,024 stereo samples out.
//!
//! Rule 0 (vendor way; ours; why it wins):
//! - **FAAD2, FFmpeg and Apple's decoder** decode in floating point (FAAD2's
//!   fixed-point build keeps 32-bit coefficients at a fixed scale and loses
//!   quiet detail; Helix's keeps per-band guard bits and is ARMv4 assembly
//!   we would have to trust); Windows Mobile 5 on the X51v plays no AAC at
//!   all.
//! - **Ours** is integer only (the PXA270 has no FPU): the spectrum is
//!   dequantized into 32-bit values under one block exponent per channel
//!   chosen for the frame's loudest band (28 bits of every band's detail,
//!   not a fixed scale that clips the loud or drowns the quiet), the IMDCT
//!   is a fixed-point FFT that halves each stage and counts the halvings
//!   into the exponent, and the result lands in a 24-bit PCM domain before
//!   the overlap, so nothing is rounded twice. Every table is computed or
//!   proven offline (tools/music/gen_aac.py): Huffman by 8-bit lookups,
//!   codebook values unpacked (the XScale has no divide), the windows and
//!   twiddles in Q31.
//! - **Proven against FFmpeg's own decoder** on our encoded tones, sample
//!   for sample (tests.rs, tools/music/check_aac.py).
//!
//! What it decodes: object type 2 (LC) at every rate the standard numbers,
//! mono and stereo (single and paired channel elements), M/S and intensity
//! stereo, noise substitution (with paired noise), TNS, pulses, both window
//! shapes and all four sequences. An HE-AAC stream (SBR) is played by its
//! LC core at half its rate (the SBR fill elements stepped over); more than
//! two channels, 960-sample frames and the Main, SSR and LTP profiles are
//! refused.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

#[allow(clippy::all, clippy::pedantic)]
mod tables;

pub mod mp4;

use tables::{
    BOOK_AT, BOOK_VALUES, BOOK_VALUES_AT, BOOKS, FFT_ROOTS, KBD_LONG, KBD_SHORT, LONG_AT,
    LONG_EDGES, POW2_QUARTER, POW43, SF_BOOK, SHORT_AT, SHORT_EDGES, SINE_LONG, SINE_SHORT,
    TNS_COEF_3, TNS_COEF_4, TNS_TOP_LONG, TNS_TOP_SHORT, TWIDDLE_LONG, TWIDDLE_SHORT,
};

/// Samples a channel a frame.
pub const FRAME: usize = 1024;
/// Channels decoded: mono and stereo.
pub const MAX_CH: usize = 2;
/// The sample rates by index.
pub const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

/// A stream's configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Config {
    /// The core's sample rate index (an HE-AAC stream's core: half its
    /// output rate).
    pub rate_index: u8,
    /// The core's rate in hertz.
    pub rate: u32,
    /// Channels: 1 or 2.
    pub channels: u8,
    /// The stream carries SBR (HE-AAC): played by its core.
    pub sbr: bool,
}

/// MP4's AudioSpecificConfig (`esds`' DecoderSpecificInfo), or `None` for a
/// stream this decoder refuses.
#[must_use]
#[inline(never)]
pub fn config(asc: &[u8]) -> Option<Config> {
    let mut r = Bits::new(asc);
    let object = |r: &mut Bits| -> Option<u32> {
        let o = r.read(5).ok()?;
        Some(if o == 31 { 32 + r.read(6).ok()? } else { o })
    };
    let rate = |r: &mut Bits| -> Option<(u8, u32)> {
        let i = r.read(4).ok()?;
        if i == 15 {
            let f = r.read(24).ok()?;
            // an explicit rate: the nearest numbered one's tables
            let k = RATES.iter().position(|&x| f >= x).unwrap_or(12);
            Some((k as u8, f))
        } else {
            let i = i as usize;
            Some((i as u8, *RATES.get(i)?))
        }
    };
    let mut ot = object(&mut r)?;
    let (rate_index, f) = rate(&mut r)?;
    let channels = r.read(4).ok()? as u8;
    let mut sbr = false;
    if ot == 5 || ot == 29 {
        // explicit SBR (and PS): the extension's rate, then the core's type
        sbr = true;
        rate(&mut r)?;
        ot = object(&mut r)?;
    }
    if ot != 2 || !(1..=2).contains(&channels) {
        return None;
    }
    // GASpecificConfig: 1,024-sample frames, no core coder
    let short_frames = r.read(1).ok()?;
    let core = r.read(1).ok()?;
    if short_frames != 0 || core != 0 {
        return None;
    }
    Some(Config {
        rate_index,
        rate: f,
        channels,
        sbr,
    })
}

/// An ADTS frame's header at `b`'s start: the config, the header's bytes
/// and the frame's whole length.
#[must_use]
pub fn adts(b: &[u8]) -> Option<(Config, usize, usize)> {
    let h = b.get(..7)?;
    if h[0] != 0xFF || h[1] & 0xF6 != 0xF0 {
        return None;
    }
    let protected = h[1] & 1 == 0;
    let profile = h[2] >> 6;
    let rate_index = (h[2] >> 2) & 15;
    let channels = ((h[2] & 1) << 2) | (h[3] >> 6);
    let len = (usize::from(h[3] & 3) << 11) | (usize::from(h[4]) << 3) | usize::from(h[5] >> 5);
    let blocks = h[6] & 3;
    let head = if protected { 9 } else { 7 };
    if profile != 1 || !(1..=2).contains(&channels) || blocks != 0 || len < head {
        return None;
    }
    let rate = *RATES.get(usize::from(rate_index))?;
    Some((
        Config {
            rate_index,
            rate,
            channels,
            sbr: false,
        },
        head,
        len,
    ))
}

/// Why a frame was not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// The frame's bits break the standard (its samples are silence).
    Broken,
    /// An element this decoder refuses (more channels, a profile's tool).
    Refused,
}

// Window sequences and band types.
const ONLY_LONG: u8 = 0;
const LONG_START: u8 = 1;
const EIGHT_SHORT: u8 = 2;
const LONG_STOP: u8 = 3;
const ZERO_HCB: u8 = 0;
const ESC_HCB: u8 = 11;
const NOISE_HCB: u8 = 13;
const INTENSITY_HCB2: u8 = 14;
const INTENSITY_HCB: u8 = 15;
/// Bands a window group holds at most (32 kHz's long windows: 51).
const BANDS: usize = 52;

/// One channel's stream info and side data for the frame.
#[derive(Clone, Copy)]
struct Ics {
    seq: u8,
    shape: u8,
    max_sfb: u8,
    groups: u8,
    group_len: [u8; 8],
    /// Each group's bands' codebooks and scale factors (a regular band's
    /// gain, a noise band's energy, an intensity band's position).
    cb: [[u8; BANDS]; 8],
    sf: [[i16; BANDS]; 8],
    tns: [[Filter; 3]; 8],
    n_filt: [u8; 8],
}

#[derive(Clone, Copy, Default)]
struct Filter {
    /// Bands it covers, its order, downward, the coefficients' bits and
    /// the coefficients (indices).
    len: u8,
    order: u8,
    down: bool,
    res: u8,
    coef: [i8; 12],
}

impl Ics {
    const NEW: Self = Self {
        seq: ONLY_LONG,
        shape: 0,
        max_sfb: 0,
        groups: 1,
        group_len: [1; 8],
        cb: [[0; BANDS]; 8],
        sf: [[0; BANDS]; 8],
        tns: [[Filter {
            len: 0,
            order: 0,
            down: false,
            res: 0,
            coef: [0; 12],
        }; 3]; 8],
        n_filt: [0; 8],
    };

    const fn short(&self) -> bool {
        self.seq == EIGHT_SHORT
    }
}

/// A channel's state across frames and its frame's side data (its
/// spectrum and overlap in the lent arena).
struct Chan {
    /// The last frame's window shape (its right half's).
    prev_shape: u8,
    /// The spectrum's exponent: a value is `spec x 2^exp`.
    exp: i32,
    ics: Ics,
}

/// The words of the arena the decoder is lent for each frame
/// ([`Decoder::frame`]): two spectra, two overlaps, the IMDCT's complex
/// work and its windowed output. The player lends FLAC's block (R758: the
/// codecs' memory is the larger's, not the sum).
pub const ARENA: usize = 9 * FRAME;

/// The arena cut into its parts.
struct Work<'a> {
    /// The spectra: quantized values, then dequantized under `exp`.
    spec: [&'a mut [i32]; MAX_CH],
    /// The last frame's second halves, windowed, in PCM x 256.
    overlap: [&'a mut [i32]; MAX_CH],
    imdct: &'a mut [i32],
    out: &'a mut [i32],
}

impl<'a> Work<'a> {
    fn of(a: &'a mut [i32]) -> Self {
        let (s0, a) = a.split_at_mut(FRAME);
        let (s1, a) = a.split_at_mut(FRAME);
        let (o0, a) = a.split_at_mut(FRAME);
        let (o1, a) = a.split_at_mut(FRAME);
        let (imdct, a) = a.split_at_mut(3 * FRAME);
        Self {
            spec: [s0, s1],
            overlap: [o0, o1],
            imdct,
            out: &mut a[..2 * FRAME],
        }
    }
}

/// The decoder: its config, two channels, the IMDCT's work and the frame's
/// samples.
pub struct Decoder {
    cfg: Config,
    ch: [Chan; MAX_CH],
    /// M/S per group and band (a paired element's).
    ms: [[bool; BANDS]; 8],
    /// The overlaps in the arena are stale (a new stream, a seek, or the
    /// arena lent to another codec): cleared at the next frame.
    fresh: bool,
    /// Noise substitution's generator, and each left noise band's start
    /// state (a paired noise band repeats it on the right).
    seed: u32,
    noise_seed: [[u32; BANDS]; 8],
    /// The frame's samples.
    pcm: [[i16; FRAME]; MAX_CH],
    channels: usize,
    /// The frame's loudness in 32 equal slices of its spectrum (every
    /// channel and window): the player's meters, from numbers the decoder
    /// had anyway, no FFT.
    bands: [u32; 32],
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

const CHAN: Chan = Chan {
    prev_shape: 0,
    exp: 0,
    ics: Ics::NEW,
};

impl Decoder {
    /// A decoder for a stream not yet configured.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cfg: Config {
                rate_index: 4,
                rate: 44_100,
                channels: 2,
                sbr: false,
            },
            ch: [CHAN, CHAN],
            ms: [[false; BANDS]; 8],
            fresh: true,
            seed: 0x1F2E_3D4C,
            noise_seed: [[0; BANDS]; 8],
            pcm: [[0; FRAME]; MAX_CH],
            channels: 0,
            bands: [0; 32],
        }
    }

    /// [`new`](Self::new) made straight into `m` (never on the stack).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Decoder {
            cfg: Config {
                rate_index: 4,
                rate: 44_100,
                channels: 2,
                sbr: false,
            },
            ch: @each CHAN,
            ms: [[false; BANDS]; 8],
            fresh: true,
            seed: 0x1F2E_3D4C,
            noise_seed: [[0; BANDS]; 8],
            pcm: @each [0; FRAME],
            channels: 0,
            bands: [0; 32],
        })
    }

    /// The stream's config; the overlap and window state start again.
    pub fn start(&mut self, cfg: Config) {
        self.cfg = cfg;
        self.reset();
    }

    /// The overlap forgotten (a seek: the next frame starts clean).
    pub fn reset(&mut self) {
        for c in &mut self.ch {
            c.prev_shape = 0;
        }
        self.fresh = true;
        self.channels = 0;
    }

    /// The stream's config.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.cfg
    }

    /// The last frame's channels (0: none decoded).
    #[must_use]
    pub const fn channels(&self) -> usize {
        self.channels
    }

    /// The last frame's loudness in 32 equal slices of its spectrum (each
    /// the sum of its values' sizes in 16-bit sample units over 16; a
    /// full-scale tone's slice reads about 2^21, as MP3's subbands do).
    #[must_use]
    pub const fn bands(&self) -> [u32; 32] {
        self.bands
    }

    /// The last frame's samples, channel `c` (mono's on channel 0).
    #[must_use]
    pub fn samples(&self, c: usize) -> &[i16; FRAME] {
        &self.pcm[c.min(MAX_CH - 1)]
    }

    /// Decodes one raw data block (an MP4 sample or an ADTS frame's
    /// payload) into the frame's samples, in `arena`'s first [`ARENA`]
    /// words (lent for the stream: the overlap lives there between
    /// frames). A broken frame leaves silence and the overlap faded, so the
    /// song goes on.
    ///
    /// # Panics
    /// If `arena` is shorter than [`ARENA`].
    pub fn frame(&mut self, arena: &mut [i32], b: &[u8]) -> Result<(), Bad> {
        let mut w = Work::of(arena);
        if self.fresh {
            self.fresh = false;
            for o in &mut w.overlap {
                o.fill(0);
            }
        }
        let got = self.block(&mut w, b);
        if got.is_err() {
            for c in &mut self.pcm {
                c.fill(0);
            }
            for o in &mut w.overlap {
                o.fill(0);
            }
            self.channels = usize::from(self.cfg.channels);
        }
        got
    }

    #[inline(never)]
    fn block(&mut self, w: &mut Work, b: &[u8]) -> Result<(), Bad> {
        let mut r = Bits::new(b);
        let mut done = 0usize;
        loop {
            let id = r.read(3)?;
            match id {
                // a single channel element (or a low-frequency one, refused)
                0 => {
                    r.read(4)?;
                    if self.cfg.channels != 1 || done != 0 {
                        return Err(Bad::Refused);
                    }
                    self.ics(w, &mut r, 0, false)?;
                    self.dequant(w, &[0]);
                    self.noise(w, 0, None);
                    done = 1;
                }
                // a channel pair
                1 => {
                    r.read(4)?;
                    if self.cfg.channels != 2 || done != 0 {
                        return Err(Bad::Refused);
                    }
                    self.pair(w, &mut r)?;
                    done = 2;
                }
                // data stream: stepped over
                4 => {
                    r.read(4)?;
                    let align = r.read(1)? != 0;
                    let mut n = r.read(8)?;
                    if n == 255 {
                        n += r.read(8)?;
                    }
                    if align {
                        r.align();
                    }
                    r.skip(n * 8)?;
                }
                // fill (SBR's payload among them): stepped over
                6 => {
                    let mut n = r.read(4)?;
                    if n == 15 {
                        n += r.read(8)?.wrapping_sub(1);
                    }
                    r.skip(n * 8)?;
                }
                7 => break,
                // a coupling channel, a program config, a low-frequency
                // channel
                _ => return Err(Bad::Refused),
            }
        }
        if done == 0 {
            return Err(Bad::Broken);
        }
        self.bands = [0; 32];
        for c in 0..done {
            self.tns(w, c);
            self.synth(w, c);
        }
        self.channels = done;
        Ok(())
    }

    /// A channel pair: the shared info and M/S, both streams, then M/S and
    /// intensity applied.
    #[inline(never)]
    fn pair(&mut self, w: &mut Work, r: &mut Bits) -> Result<(), Bad> {
        let common = r.read(1)? != 0;
        let mut ms_mode = 0;
        if common {
            ics_info(r, &mut self.ch[0].ics)?;
            self.ch[1].ics.seq = self.ch[0].ics.seq;
            self.ch[1].ics.shape = self.ch[0].ics.shape;
            self.ch[1].ics.max_sfb = self.ch[0].ics.max_sfb;
            self.ch[1].ics.groups = self.ch[0].ics.groups;
            self.ch[1].ics.group_len = self.ch[0].ics.group_len;
            ms_mode = r.read(2)?;
            if ms_mode == 3 {
                return Err(Bad::Broken);
            }
            let ics = &self.ch[0].ics;
            for group in &mut self.ms[..usize::from(ics.groups)] {
                for m in &mut group[..usize::from(ics.max_sfb)] {
                    *m = match ms_mode {
                        1 => r.read(1)? != 0,
                        2 => true,
                        _ => false,
                    };
                }
            }
        }
        if ms_mode == 0 {
            for g in &mut self.ms {
                g.fill(false);
            }
        }
        self.ics(w, r, 0, common)?;
        self.ics(w, r, 1, common)?;
        self.dequant(w, &[0, 1]);
        self.noise(w, 0, None);
        self.noise(w, 1, Some(ms_mode != 0));
        if common {
            self.stereo(w);
        }
        Ok(())
    }

    /// One channel's individual stream: its gain, info, sections, scale
    /// factors, pulses, TNS, and its quantized values into `spec`.
    #[inline(never)]
    fn ics(&mut self, wk: &mut Work, r: &mut Bits, c: usize, common: bool) -> Result<(), Bad> {
        let gain = r.read(8)? as i32;
        let ch = &mut self.ch[c];
        if !common {
            ics_info(r, &mut ch.ics)?;
        }
        let edges = Edges::of(self.cfg.rate_index, ch.ics.short());
        if usize::from(ch.ics.max_sfb) > edges.n {
            return Err(Bad::Broken);
        }
        sections(r, &mut ch.ics)?;
        scale_factors(r, &mut ch.ics, gain)?;
        // pulses (long windows only)
        let mut pulses = [(0u16, 0i32); 4];
        let mut np = 0;
        if r.read(1)? != 0 {
            if ch.ics.short() {
                return Err(Bad::Broken);
            }
            np = r.read(2)? as usize + 1;
            let start = r.read(6)? as usize;
            if start >= edges.n {
                return Err(Bad::Broken);
            }
            let mut at = edges.edge(start);
            for p in &mut pulses[..np] {
                at += r.read(5)? as usize;
                *p = (at as u16, r.read(4)? as i32);
            }
        }
        // TNS
        ch.ics.n_filt = [0; 8];
        if r.read(1)? != 0 {
            let short = ch.ics.short();
            let windows = if short { 8 } else { 1 };
            for w in 0..windows {
                let n = r.read(if short { 1 } else { 2 })? as usize;
                ch.ics.n_filt[w] = n as u8;
                if n == 0 {
                    continue;
                }
                let res = r.read(1)? as u8 + 3;
                for f in &mut ch.ics.tns[w][..n] {
                    f.len = r.read(if short { 4 } else { 6 })? as u8;
                    f.order = r.read(if short { 3 } else { 5 })? as u8;
                    if f.order > 12 {
                        return Err(Bad::Broken);
                    }
                    if f.order > 0 {
                        f.down = r.read(1)? != 0;
                        let compress = r.read(1)? as u8;
                        let bits = u32::from(res - compress);
                        f.res = res;
                        for k in &mut f.coef[..usize::from(f.order)] {
                            // sign-extended from the coded bits, kept in the
                            // table's two's complement order of `res` bits
                            let v = r.read(bits)? as i32;
                            let s = (v << (32 - bits)) >> (32 - bits);
                            *k = s as i8;
                        }
                    }
                }
            }
        }
        // gain control: not in LC
        if r.read(1)? != 0 {
            return Err(Bad::Refused);
        }
        let spec = &mut *wk.spec[c];
        spectrum(r, &ch.ics, spec, &edges)?;
        for &(at, amp) in &pulses[..np] {
            let k = usize::from(at);
            if k >= FRAME {
                return Err(Bad::Broken);
            }
            let v = spec[k];
            // the standard: a zero value goes negative
            spec[k] = if v > 0 { v + amp } else { v - amp };
        }
        Ok(())
    }

    /// The channels' quantized values to their spectra under one exponent
    /// (shared by a pair, so M/S and intensity add like with like): chosen
    /// so the loudest band's top sits at 2^26.
    #[inline(never)]
    fn dequant(&mut self, wk: &mut Work, chans: &[usize]) {
        let short = self.ch[chans[0]].ics.short();
        let edges = Edges::of(self.cfg.rate_index, short);
        // the largest magnitude's power of two over every band
        let mut top = i32::MIN;
        for &c in chans {
            let (ics, spec) = (&self.ch[c].ics, &*wk.spec[c]);
            each_band(ics, &edges, |g, b, w0, lo, hi| {
                if let Some(t) = band_top(ics, spec, g, b, w0, lo, hi) {
                    top = top.max(t);
                }
            });
        }
        // an intensity band is its left band at 2^(-pos/4): its own top
        if chans.len() == 2 {
            let (l, rt) = (&self.ch[chans[0]].ics, &self.ch[chans[1]].ics);
            let spec = &*wk.spec[chans[0]];
            each_band(rt, &edges, |g, b, w0, lo, hi| {
                if matches!(rt.cb[g][b], INTENSITY_HCB | INTENSITY_HCB2)
                    && let Some(t) = band_top(l, spec, g, b, w0, lo, hi)
                {
                    let up = (-i32::from(rt.sf[g][b])).div_euclid(4) + 1;
                    top = top.max(t + up);
                }
            });
        }
        let exp = if top == i32::MIN { 0 } else { top - 26 };
        for &c in chans {
            self.ch[c].exp = exp;
            let ics = self.ch[c].ics;
            let spec = &mut *wk.spec[c];
            each_band(&ics, &edges, |g, b, w0, lo, hi| {
                let cb = ics.cb[g][b];
                if cb == ZERO_HCB || cb >= NOISE_HCB {
                    return;
                }
                let sf = i32::from(ics.sf[g][b]) - 100;
                let frac = u64::from(POW2_QUARTER[sf.rem_euclid(4) as usize]);
                // value = q43 x frac / 2^43 x 2^(sf/4) / 2^exp
                let shift = sf.div_euclid(4) - 43 - exp;
                for w in w0..w0 + usize::from(ics.group_len[g]) {
                    for v in &mut spec[w * 128 + lo..w * 128 + hi] {
                        let q = *v;
                        if q == 0 {
                            continue;
                        }
                        let p = (u64::from(pow43(q.unsigned_abs())) * frac) as i64;
                        let m = shl(p, shift) as i32;
                        *v = if q < 0 { -m } else { m };
                    }
                }
            });
            // the bands with no values of their own start silent
            each_band(&ics, &edges, |g, b, w0, lo, hi| {
                if matches!(
                    ics.cb[g][b],
                    ZERO_HCB | NOISE_HCB | INTENSITY_HCB | INTENSITY_HCB2
                ) {
                    for w in w0..w0 + usize::from(ics.group_len[g]) {
                        spec[w * 128 + lo..w * 128 + hi].fill(0);
                    }
                }
            });
            // past the last band, silence
            let last = edges.edge(usize::from(ics.max_sfb));
            for w in 0..if ics.short() { 8 } else { 1 } {
                let width = if ics.short() { 128 } else { FRAME };
                spec[w * width + last..(w + 1) * width].fill(0);
            }
        }
    }

    /// Noise substitution: each noise band filled with noise of its energy.
    /// A right noise band under M/S with a left noise band repeats the
    /// left's noise (`paired`: the element is a pair with M/S data).
    #[inline(never)]
    fn noise(&mut self, wk: &mut Work, c: usize, paired: Option<bool>) {
        let edges = Edges::of(self.cfg.rate_index, self.ch[c].ics.short());
        let ics = self.ch[c].ics;
        let exp = self.ch[c].exp;
        let mut seed = self.seed;
        let left_cb = self.ch[0].ics.cb;
        let ms = self.ms;
        let noise_seed = &mut self.noise_seed;
        let spec = &mut *wk.spec[c];
        each_band(&ics, &edges, |g, b, w0, lo, hi| {
            if ics.cb[g][b] != NOISE_HCB {
                return;
            }
            let repeat = paired == Some(true) && ms[g][b] && left_cb[g][b] == NOISE_HCB;
            for w in w0..w0 + usize::from(ics.group_len[g]) {
                let band = &mut spec[w * 128 + lo..w * 128 + hi];
                let mut s = if repeat { noise_seed[g][b] } else { seed };
                if c == 0 && w == w0 {
                    noise_seed[g][b] = s;
                }
                let mut energy: u64 = 0;
                for v in band.iter_mut() {
                    s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    // 24 bits of each value (FFmpeg's whole 32 overflow the
                    // energy; 16 were 2 steps from its decode)
                    *v = (s as i32) >> 8;
                    energy += (i64::from(*v) * i64::from(*v)) as u64;
                }
                if !repeat {
                    seed = s;
                }
                // scaled to a norm of 2^(nrg/4): each value x 2^(nrg/4) /
                // sqrt(energy), under the channel's exponent
                let nrg = i32::from(ics.sf[g][b]);
                let root = isqrt(energy).max(1);
                let frac = u64::from(POW2_QUARTER[nrg.rem_euclid(4) as usize]);
                // gain = frac (Q30) x 2^(nrg div 4) / root, as Q30 then shifted
                let gain = (frac << 32) / root; // Q62 / root
                let shift = nrg.div_euclid(4) - 62 - exp;
                for v in band.iter_mut() {
                    let p = i128::from(*v) * i128::from(gain);
                    *v = shl128(p, shift);
                }
            }
        });
        self.seed = seed;
    }

    /// M/S and intensity stereo on a pair sharing its window.
    #[inline(never)]
    fn stereo(&mut self, wk: &mut Work) {
        let edges = Edges::of(self.cfg.rate_index, self.ch[0].ics.short());
        let ics_l = self.ch[0].ics;
        let ics_r = self.ch[1].ics;
        let ms = self.ms;
        let [l, rt] = &mut wk.spec;
        each_band(&ics_r, &edges, |g, b, w0, lo, hi| {
            let (cl, cr) = (ics_l.cb[g][b], ics_r.cb[g][b]);
            for w in w0..w0 + usize::from(ics_r.group_len[g]) {
                let range = w * 128 + lo..w * 128 + hi;
                if matches!(cr, INTENSITY_HCB | INTENSITY_HCB2) {
                    // the right is the left at 2^(-pos/4), its sign by the
                    // book and inverted by M/S
                    let pos = i32::from(ics_r.sf[g][b]);
                    let mut sign = if cr == INTENSITY_HCB { 1 } else { -1 };
                    if ms[g][b] {
                        sign = -sign;
                    }
                    let frac = i64::from(POW2_QUARTER[(-pos).rem_euclid(4) as usize]);
                    let shift = (-pos).div_euclid(4) - 30;
                    for k in range {
                        let v = shl(i64::from(l[k]) * frac, shift) as i32;
                        rt[k] = if sign < 0 { -v } else { v };
                    }
                } else if ms[g][b] && cl < NOISE_HCB && cr < NOISE_HCB {
                    for k in range {
                        let (m, s) = (l[k], rt[k]);
                        l[k] = m.saturating_add(s);
                        rt[k] = m.saturating_sub(s);
                    }
                }
            }
        });
    }

    /// TNS on channel `c`'s spectrum, window by window, as the standard's
    /// all-pole filter over its bands (upward or downward).
    #[inline(never)]
    fn tns(&mut self, wk: &mut Work, c: usize) {
        let ch = &self.ch[c];
        let short = ch.ics.short();
        let edges = Edges::of(self.cfg.rate_index, short);
        let top_band = usize::from(if short {
            TNS_TOP_SHORT[usize::from(self.cfg.rate_index)]
        } else {
            TNS_TOP_LONG[usize::from(self.cfg.rate_index)]
        });
        let mmm = top_band.min(usize::from(ch.ics.max_sfb));
        let windows = if short { 8 } else { 1 };
        for w in 0..windows {
            let mut bottom = edges.n;
            for f in &ch.ics.tns[w][..usize::from(ch.ics.n_filt[w])] {
                let top = bottom;
                bottom = top.saturating_sub(usize::from(f.len));
                let order = usize::from(f.order);
                if order == 0 {
                    continue;
                }
                // the reflection coefficients to the predictor (Q24)
                let mut lpc = [0i64; 12];
                for i in 0..order {
                    let raw = f.coef[i] as i32 & ((1 << f.res) - 1);
                    let k = if f.res == 3 {
                        TNS_COEF_3[raw as usize]
                    } else {
                        TNS_COEF_4[raw as usize]
                    };
                    let r = -(i64::from(k) >> 7); // Q31 to Q24
                    lpc[i] = r;
                    for j in 0..(i + 1) >> 1 {
                        let (fw, bw) = (lpc[j], lpc[i - 1 - j]);
                        lpc[j] = fw + ((r * bw) >> 24);
                        lpc[i - 1 - j] = bw + ((r * fw) >> 24);
                    }
                }
                let start = edges.edge(bottom.min(mmm));
                let end = edges.edge(top.min(mmm));
                if end <= start {
                    continue;
                }
                let base = w * 128;
                let size = end - start;
                let s = &mut wk.spec[c][base..base + if short { 128 } else { FRAME }];
                for m in 0..size {
                    let at = if f.down { end - 1 - m } else { start + m };
                    let mut acc = i64::from(s[at]) << 24;
                    for i in 1..=m.min(order) {
                        let from = if f.down { at + i } else { at - i };
                        acc -= i64::from(s[from]) * lpc[i - 1];
                    }
                    s[at] = (acc >> 24).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                }
            }
        }
    }

    /// Channel `c`'s spectrum to its samples: the IMDCT (one long or eight
    /// short), the windows, and the overlap with the last frame.
    #[inline(never)]
    fn synth(&mut self, wk: &mut Work, c: usize) {
        let ch = &mut self.ch[c];
        let spec = &*wk.spec[c];
        // the meters: each slice's sizes, a long window's 32 values or a
        // short window's 4 (the windows summed), to sample units over 16
        let per = if ch.ics.short() { 4 } else { 32 };
        for (k, sl) in spec.chunks_exact(per).enumerate() {
            let sum: u64 = sl.iter().map(|v| u64::from(v.unsigned_abs())).sum();
            let scaled = if ch.exp >= 4 {
                sum << (ch.exp - 4).min(31)
            } else {
                sum >> (4 - ch.exp).min(63)
            };
            let b = &mut self.bands[k % 32];
            *b = b.saturating_add(scaled.min(u64::from(u32::MAX)) as u32);
        }
        let (seq, shape, prev) = (ch.ics.seq, ch.ics.shape, ch.prev_shape);
        let long = |s: u8| if s == 1 { &KBD_LONG } else { &SINE_LONG };
        let short = |s: u8| if s == 1 { &KBD_SHORT } else { &SINE_SHORT };
        let out = &mut *wk.out;
        // The frame's 2,048 windowed samples in `out` as PCM x 256.
        if seq == EIGHT_SHORT {
            out.fill(0);
            for w in 0..8 {
                let x = imdct(&spec[w * 128..w * 128 + 128], wk.imdct, false, ch.exp);
                let left = if w == 0 { short(prev) } else { short(shape) };
                let right = short(shape);
                let at = 448 + w * 128;
                for n in 0..128 {
                    out[at + n] += mulq31(x[n], left[n]);
                    out[at + 128 + n] += mulq31(x[128 + n], right[127 - n]);
                }
            }
        } else {
            let x = imdct(spec, wk.imdct, true, ch.exp);
            let (lw, rw) = (long(prev), long(shape));
            for n in 0..FRAME {
                out[n] = match seq {
                    LONG_STOP if n < 448 => 0,
                    LONG_STOP if n < 576 => mulq31(x[n], short(prev)[n - 448]),
                    LONG_STOP => x[n],
                    _ => mulq31(x[n], lw[n]),
                };
                let m = FRAME + n;
                out[m] = match seq {
                    LONG_START if n < 448 => x[m],
                    LONG_START if n < 576 => mulq31(x[m], short(shape)[127 - (n - 448)]),
                    LONG_START => 0,
                    _ => mulq31(x[m], rw[FRAME - 1 - n]),
                };
            }
        }
        for n in 0..FRAME {
            let v = out[n].saturating_add(wk.overlap[c][n]);
            self.pcm[c][n] = ((v + 128) >> 8).clamp(-32_768, 32_767) as i16;
        }
        wk.overlap[c].copy_from_slice(&out[FRAME..]);
        ch.prev_shape = shape;
        if self.cfg.channels == 1 {
            self.pcm[1] = self.pcm[0];
        }
    }
}

/// Meter slices for plain samples (R758: FLAC's and WAV's frames, which
/// carry no spectrum): four 64-sample blocks spread over the frame, each
/// channel, through a sine window and a 64-point FFT, its 32 bins the
/// same 689 Hz slices MP3's subbands are at 44.1 kHz, on the same scale (a
/// full-scale tone's slice about 2^21). About 0.1 ms of the processor.
#[must_use]
#[inline(never)]
pub fn meter_bands(chans: &[&[i16]]) -> [u32; 32] {
    let mut bands = [0u32; 32];
    let mut z = [0i32; 128];
    for ch in chans {
        let n = ch.len();
        if n < 64 {
            continue;
        }
        for b in 0..4 {
            let start = (n - 64) * b / 3;
            for (i, s) in ch[start..start + 64].iter().enumerate() {
                // sin(pi (i + 1/2) / 64) = sin(2 pi (4i + 2) / 512), from
                // the FFT's roots (which hold -sin)
                let w = -FFT_ROOTS[256 + 4 * i + 2];
                z[2 * i] = mulq31(i32::from(*s) << 12, w);
                z[2 * i + 1] = 0;
            }
            fft(&mut z);
            for (k, band) in bands.iter_mut().enumerate() {
                // |z| near enough: the larger part and three eighths of
                // the smaller (within 7%)
                let (re, im) = (z[2 * k].unsigned_abs(), z[2 * k + 1].unsigned_abs());
                let mag = re.max(im) + (re.min(im) >> 2) + (re.min(im) >> 3);
                *band = band.saturating_add(mag >> 7);
            }
        }
    }
    bands
}

/// The power of two over band `b`'s largest dequantized magnitude in
/// group `g` (a noise band's: over its norm), or `None` for a silent band.
fn band_top(
    ics: &Ics,
    spec: &[i32],
    g: usize,
    b: usize,
    w0: usize,
    lo: usize,
    hi: usize,
) -> Option<i32> {
    let cb = ics.cb[g][b];
    let sf = i32::from(ics.sf[g][b]);
    match cb {
        ZERO_HCB | INTENSITY_HCB | INTENSITY_HCB2 => None,
        NOISE_HCB => Some(sf.div_euclid(4) + 2),
        _ => {
            let mut m = 0;
            for w in w0..w0 + usize::from(ics.group_len[g]) {
                for k in lo..hi {
                    m = m.max(spec[w * 128 + k].unsigned_abs());
                }
            }
            if m == 0 {
                return None;
            }
            let p =
                u64::from(pow43(m)) * u64::from(POW2_QUARTER[(sf - 100).rem_euclid(4) as usize]);
            Some((64 - p.leading_zeros()) as i32 + (sf - 100).div_euclid(4) - 43)
        }
    }
}

/// `p x 2^shift`, rounded, saturated to 31 bits.
fn shl(p: i64, shift: i32) -> i64 {
    let v = if shift >= 0 {
        if shift >= 32 {
            i64::MAX
        } else {
            p.saturating_mul(1 << shift)
        }
    } else if shift <= -63 {
        0
    } else {
        let s = -shift;
        (p + (1 << (s - 1))) >> s
    };
    v.clamp(-(1 << 31) + 1, (1 << 31) - 1)
}

/// `p x 2^shift`, rounded, saturated to 31 bits (noise's wide product).
fn shl128(p: i128, shift: i32) -> i32 {
    let v = if shift >= 0 {
        p.saturating_mul(1 << shift.min(64))
    } else if shift <= -127 {
        0
    } else {
        let s = -shift;
        (p + (1 << (s - 1))) >> s
    };
    v.clamp(-(1 << 31) + 1, (1 << 31) - 1) as i32
}

/// `a x b` with `b` in Q31.
fn mulq31(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b) + (1 << 30)) >> 31) as i32
}

/// x^(4/3) in Q13 (x up to 8,191; past 1,024 by 16 x (x/8)^(4/3),
/// interpolated: the error a millionth of the value).
fn pow43(x: u32) -> u32 {
    let x = x.min(8191);
    if x <= 1024 {
        POW43[x as usize]
    } else {
        let (a, r) = ((x >> 3) as usize, x & 7);
        let lo = u64::from(POW43[a]);
        let hi = u64::from(POW43[a + 1]);
        (16 * (lo * u64::from(8 - r) + hi * u64::from(r)) / 8) as u32
    }
}

/// The integer square root.
fn isqrt(v: u64) -> u64 {
    if v == 0 {
        return 0;
    }
    let mut x = 1u64 << (64 - v.leading_zeros()).div_ceil(2);
    loop {
        let y = (x + v / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// A window type's band edges at the stream's rate.
struct Edges {
    long: bool,
    at: usize,
    n: usize,
}

impl Edges {
    fn of(rate_index: u8, short: bool) -> Self {
        let r = usize::from(rate_index).min(12);
        if short {
            let (at, n) = SHORT_AT[r];
            Self {
                long: false,
                at: usize::from(at),
                n: usize::from(n),
            }
        } else {
            let (at, n) = LONG_AT[r];
            Self {
                long: true,
                at: usize::from(at),
                n: usize::from(n),
            }
        }
    }

    fn edge(&self, b: usize) -> usize {
        let b = b.min(self.n);
        if self.long {
            usize::from(LONG_EDGES[self.at + b])
        } else {
            usize::from(SHORT_EDGES[self.at + b])
        }
    }
}

/// Each group's bands up to `max_sfb`: (group, band, first window, low,
/// high) with low and high within a window.
fn each_band(ics: &Ics, edges: &Edges, mut f: impl FnMut(usize, usize, usize, usize, usize)) {
    let mut w0 = 0;
    for g in 0..usize::from(ics.groups) {
        for b in 0..usize::from(ics.max_sfb) {
            f(g, b, w0, edges.edge(b), edges.edge(b + 1));
        }
        w0 += usize::from(ics.group_len[g]);
    }
}

/// The stream info: window sequence and shape, bands, grouping.
#[inline(never)]
fn ics_info(r: &mut Bits, ics: &mut Ics) -> Result<(), Bad> {
    if r.read(1)? != 0 {
        return Err(Bad::Broken);
    }
    ics.seq = r.read(2)? as u8;
    ics.shape = r.read(1)? as u8;
    if ics.short() {
        ics.max_sfb = r.read(4)? as u8;
        let grouping = r.read(7)?;
        ics.groups = 1;
        ics.group_len = [0; 8];
        ics.group_len[0] = 1;
        for k in 0..7 {
            if grouping & (1 << (6 - k)) != 0 {
                ics.group_len[usize::from(ics.groups) - 1] += 1;
            } else {
                ics.groups += 1;
                ics.group_len[usize::from(ics.groups) - 1] = 1;
            }
        }
    } else {
        ics.max_sfb = r.read(6)? as u8;
        // prediction: Main's and LTP's, not LC's
        if r.read(1)? != 0 {
            return Err(Bad::Refused);
        }
        ics.groups = 1;
        ics.group_len = [1, 0, 0, 0, 0, 0, 0, 0];
    }
    Ok(())
}

/// Each group's sections: a codebook over a run of bands.
#[inline(never)]
fn sections(r: &mut Bits, ics: &mut Ics) -> Result<(), Bad> {
    let (bits, esc) = if ics.short() { (3, 7) } else { (5, 31) };
    let max = usize::from(ics.max_sfb);
    for g in 0..usize::from(ics.groups) {
        let mut k = 0;
        while k < max {
            let cb = r.read(4)? as u8;
            if cb == 12 {
                return Err(Bad::Broken);
            }
            let mut len = 0usize;
            loop {
                let inc = r.read(bits)? as usize;
                len += inc;
                if inc != esc {
                    break;
                }
            }
            if k + len > max {
                return Err(Bad::Broken);
            }
            ics.cb[g][k..k + len].fill(cb);
            k += len;
        }
    }
    Ok(())
}

/// The scale factors: each band's gain, a noise band's energy and an
/// intensity band's position, each as steps from the last of its kind.
#[inline(never)]
fn scale_factors(r: &mut Bits, ics: &mut Ics, gain: i32) -> Result<(), Bad> {
    let (mut sf, mut pos, mut nrg) = (gain, 0i32, gain - 90);
    let mut first_noise = true;
    for g in 0..usize::from(ics.groups) {
        for b in 0..usize::from(ics.max_sfb) {
            let v = match ics.cb[g][b] {
                ZERO_HCB => 0,
                INTENSITY_HCB | INTENSITY_HCB2 => {
                    pos += huff_sf(r)?;
                    pos
                }
                NOISE_HCB => {
                    if first_noise {
                        first_noise = false;
                        nrg += r.read(9)? as i32 - 256;
                    } else {
                        nrg += huff_sf(r)?;
                    }
                    nrg
                }
                _ => {
                    sf += huff_sf(r)?;
                    if !(0..=255).contains(&sf) {
                        return Err(Bad::Broken);
                    }
                    sf
                }
            };
            ics.sf[g][b] = v as i16;
        }
    }
    Ok(())
}

fn huff_sf(r: &mut Bits) -> Result<i32, Bad> {
    Ok(i32::from(huff(r, &SF_BOOK)?) - 60)
}

/// The spectral values: each band of a spectral codebook, window by window
/// within its group, a codeword at a time.
#[inline(never)]
fn spectrum(r: &mut Bits, ics: &Ics, spec: &mut [i32], edges: &Edges) -> Result<(), Bad> {
    spec.fill(0);
    let mut w0 = 0;
    for g in 0..usize::from(ics.groups) {
        for b in 0..usize::from(ics.max_sfb) {
            let cb = ics.cb[g][b];
            if cb == ZERO_HCB || cb >= NOISE_HCB {
                continue;
            }
            let k = usize::from(cb - 1);
            let table = &BOOKS[usize::from(BOOK_AT[k])..usize::from(BOOK_AT[k + 1])];
            let vals = &BOOK_VALUES[usize::from(BOOK_VALUES_AT[k])..];
            let quad = cb <= 4;
            let unsigned = matches!(cb, 3 | 4 | 7..=11);
            let (lo, hi) = (edges.edge(b), edges.edge(b + 1));
            for w in w0..w0 + usize::from(ics.group_len[g]) {
                let mut at = w * 128 + lo;
                let end = w * 128 + hi;
                while at < end {
                    let sym = usize::from(huff(r, table)?);
                    let packed = *vals.get(sym).ok_or(Bad::Broken)?;
                    let mut v = [0i32; 4];
                    let n = if quad {
                        for (i, x) in v.iter_mut().enumerate() {
                            let nib = (packed >> (12 - 4 * i)) & 15;
                            *x = i32::from(((nib << 4) as u8 as i8) >> 4);
                        }
                        4
                    } else {
                        v[0] = i32::from((packed >> 8) as u8 as i8);
                        v[1] = i32::from(packed as u8 as i8);
                        2
                    };
                    if unsigned {
                        for x in &mut v[..n] {
                            if *x != 0 && r.read(1)? != 0 {
                                *x = -*x;
                            }
                        }
                    }
                    if cb == ESC_HCB {
                        for x in &mut v[..n] {
                            if x.unsigned_abs() == 16 {
                                let mut ones = 0;
                                while r.read(1)? != 0 {
                                    ones += 1;
                                    if ones > 8 {
                                        return Err(Bad::Broken);
                                    }
                                }
                                let e = (1i32 << (ones + 4)) + r.read(ones + 4)? as i32;
                                *x = if *x < 0 { -e } else { e };
                            }
                        }
                    }
                    if at + n > end {
                        return Err(Bad::Broken);
                    }
                    spec[at..at + n].copy_from_slice(&v[..n]);
                    at += n;
                }
            }
        }
        w0 += usize::from(ics.group_len[g]);
    }
    Ok(())
}

/// A codeword by the lookup tables (gen_aac.py's entry format).
fn huff(r: &mut Bits, table: &[u16]) -> Result<u16, Bad> {
    let (mut at, mut width) = (0usize, 8u32);
    for _ in 0..4 {
        let e = *table.get(at + r.peek(width) as usize).ok_or(Bad::Broken)?;
        if e & 0x8000 == 0 {
            r.skip(u32::from((e >> 10) & 31))?;
            return Ok(e & 0x3FF);
        }
        r.skip(width)?;
        width = u32::from((e >> 11) & 15);
        at += usize::from(e & 0x7FF);
    }
    Err(Bad::Broken)
}

/// The IMDCT of `spec` (1,024 values long, 128 short) by an N/4-point
/// complex FFT, into the work's output as PCM x 256: `2N` samples (2,048
/// or 256), the spectrum's exponent `exp` and the FFT's halvings applied.
#[inline(never)]
fn imdct<'a>(spec: &[i32], work: &'a mut [i32], long: bool, exp: i32) -> &'a [i32] {
    let n = if long { 2048 } else { 256 };
    let (n2, n4, n8) = (n / 2, n / 4, n / 8);
    let tw = if long {
        &TWIDDLE_LONG[..]
    } else {
        &TWIDDLE_SHORT[..]
    };
    let (z, out) = work.split_at_mut(n2);
    // pre-twiddle: z[k] = (X[2k] + i X[N/2-1-2k]) x e^(-i theta_k)
    for k in 0..n4 {
        let (re, im) = (spec[2 * k], spec[n2 - 1 - 2 * k]);
        let (c, s) = (tw[k], tw[n4 + k]);
        // (re + i im)(c + i s): s holds -sin
        z[2 * k] = mulq31(re, c) - mulq31(im, s);
        z[2 * k + 1] = mulq31(re, s) + mulq31(im, c);
    }
    let halvings = fft(&mut z[..2 * n4]);
    // post-twiddle
    for k in 0..n4 {
        let (re, im) = (z[2 * k], z[2 * k + 1]);
        let (c, s) = (tw[k], tw[n4 + k]);
        z[2 * k] = mulq31(re, c) - mulq31(im, s);
        z[2 * k + 1] = mulq31(re, s) + mulq31(im, c);
    }
    // the reordering into 2N samples (the IMDCT's symmetries, found
    // against the standard's sum: tests.rs)
    let re = |k: usize| z[2 * k];
    let im = |k: usize| z[2 * k + 1];
    for k in 0..n8 {
        out[2 * k] = re(n8 + k);
        out[2 * k + 1] = -im(n8 - 1 - k);
        out[n4 + 2 * k] = im(k);
        out[n4 + 2 * k + 1] = -re(n4 - 1 - k);
        out[n2 + 2 * k] = im(n8 + k);
        out[n2 + 2 * k + 1] = -re(n8 - 1 - k);
        out[n2 + n4 + 2 * k] = -re(k);
        out[n2 + n4 + 2 * k + 1] = im(n4 - 1 - k);
    }
    // the scale: the spectrum's exponent, the FFT's halvings, the
    // standard's 2/N, and PCM x 256
    let shift = exp + halvings as i32 + 1 - (n.trailing_zeros() as i32) + 8 + GAIN_SHIFT;
    for v in out[..n].iter_mut() {
        *v = shl(i64::from(*v), shift) as i32;
    }
    &out[..n]
}

/// The output's level against the standard's IMDCT (proven against FFmpeg).
const GAIN_SHIFT: i32 = 0;

/// An in-place radix-2 FFT of `z` (interleaved complex, 512 or 64 points),
/// forward, each stage halved: the halvings made.
#[inline(never)]
fn fft(z: &mut [i32]) -> u32 {
    let n = z.len() / 2;
    let bits = n.trailing_zeros();
    // bit reversal
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if j > i {
            z.swap(2 * i, 2 * j);
            z.swap(2 * i + 1, 2 * j + 1);
        }
    }
    let step_all = 512 / n;
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        let step = step_all * (n / len);
        for start in (0..n).step_by(len) {
            for k in 0..half {
                let (c, s) = (FFT_ROOTS[k * step], FFT_ROOTS[256 + k * step]);
                let (a, b) = (start + k, start + k + half);
                let (br, bi) = (z[2 * b], z[2 * b + 1]);
                // b x w (w = c + i s, s holding -sin)
                let tr = mulq31(br, c) - mulq31(bi, s);
                let ti = mulq31(br, s) + mulq31(bi, c);
                let (ar, ai) = (z[2 * a] >> 1, z[2 * a + 1] >> 1);
                let (tr, ti) = (tr >> 1, ti >> 1);
                z[2 * a] = ar + tr;
                z[2 * a + 1] = ai + ti;
                z[2 * b] = ar - tr;
                z[2 * b + 1] = ai - ti;
            }
        }
        len *= 2;
    }
    bits
}

/// A big-endian bit reader over a frame's bytes, a 64-bit cache.
struct Bits<'a> {
    b: &'a [u8],
    at: usize,
    cache: u64,
    n: u32,
}

impl From<More> for Bad {
    fn from(_: More) -> Self {
        Self::Broken
    }
}

/// The frame ended inside a read.
struct More;

impl<'a> Bits<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self {
            b,
            at: 0,
            cache: 0,
            n: 0,
        }
    }

    fn refill(&mut self) {
        while self.n <= 56 && self.at < self.b.len() {
            self.cache |= u64::from(self.b[self.at]) << (56 - self.n);
            self.at += 1;
            self.n += 8;
        }
    }

    /// The next `k` bits (up to 32) without taking them; zeros past the end.
    fn peek(&mut self, k: u32) -> u32 {
        if self.n < k {
            self.refill();
        }
        if k == 0 {
            0
        } else {
            (self.cache >> (64 - k)) as u32
        }
    }

    fn skip(&mut self, mut k: u32) -> Result<(), More> {
        while k > 0 {
            let s = k.min(32);
            self.read(s)?;
            k -= s;
        }
        Ok(())
    }

    /// `k` bits (up to 32).
    fn read(&mut self, k: u32) -> Result<u32, More> {
        if k == 0 {
            return Ok(0);
        }
        if self.n < k {
            self.refill();
            if self.n < k {
                return Err(More);
            }
        }
        let v = (self.cache >> (64 - k)) as u32;
        self.cache = if k == 64 { 0 } else { self.cache << k };
        self.n -= k;
        Ok(v)
    }

    fn align(&mut self) {
        let drop = self.n % 8;
        self.cache <<= drop;
        self.n -= drop;
    }
}

#[cfg(test)]
mod tests;
