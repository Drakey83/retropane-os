//! AC-3, the sound of most discs' films (ADR-0042 amendment A4), written
//! from ATSC A/52.
//!
//! **What others do.** FFmpeg and liba52 unpack every channel's
//! coefficients into a block each, undo the coupling, transform each of the
//! five channels and mix the sound at the end; liba52 mixes before the
//! transform when all channels have the same block size. **Here** all that
//! follows a mantissa is a sum and a product, so it goes straight into the
//! two sums the ears get, scaled once by everything that applies to it
//! (exponent, coupling, the film's own volume, the mix). A 5.1 film takes
//! two transforms a block, not five, one more for a side only while
//! channels in it have both sizes, and no channel's block is ever kept.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

use rp_mdct as mdct;

/// Samples a channel that one call gives: half a frame.
pub const SAMPLES: usize = 768;
/// The longest frame's bytes.
pub const LONGEST: usize = 3840;
/// Bytes [`Header::parse`] needs.
pub const HEAD: usize = 8;

/// A frame's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The sample rate (Hz).
    pub rate: u32,
    /// Bits a second.
    pub bitrate: u32,
    /// Channels heard: 1 or 2.
    pub channels: usize,
    /// Channels in the film, its bass channel not counted.
    pub full: usize,
    /// Whether there is a bass channel (left out of a mix for two).
    pub bass: bool,
    len: usize,
    code: usize,
    mode: usize,
    /// Old encoders' half and quarter rates.
    slow: u32,
}

const KBPS: [u16; 19] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
];
const FULL: [u8; 8] = [2, 1, 2, 3, 3, 4, 4, 5];

impl Header {
    /// The header `b` starts with, if it is AC-3's (E-AC-3 and reserved
    /// values refused).
    #[must_use]
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn parse(b: &[u8]) -> Option<Self> {
        let b = b.first_chunk::<HEAD>()?;
        if b[0] != 0x0B || b[1] != 0x77 {
            return None;
        }
        let code = usize::from(b[4] >> 6);
        let size = usize::from(b[4] & 63);
        let id = b[5] >> 3;
        let kbps = usize::from(*KBPS.get(size / 2)?);
        if code == 3 || id > 10 {
            return None;
        }
        let words = match code {
            0 => kbps * 2,
            1 => kbps * 320 / 147 + (size & 1),
            _ => kbps * 3,
        };
        let mode = usize::from(b[6] >> 5);
        // (the mix levels between the mode and the bass channel's bit)
        let skip = 2
            * (u32::from(mode & 1 != 0 && mode != 1)
                + u32::from(mode & 4 != 0)
                + u32::from(mode == 2));
        let slow = u32::from(id.max(8) - 8);
        Some(Self {
            rate: [48_000, 44_100, 32_000][code] >> slow,
            bitrate: (kbps as u32 * 1000) >> slow,
            channels: if mode == 1 { 1 } else { 2 },
            full: FULL[mode].into(),
            bass: u16::from_be_bytes([b[6], b[7]]) >> (12 - skip) & 1 != 0,
            len: words * 2,
            code,
            mode,
            slow,
        })
    }

    /// The frame's bytes.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Never.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        false
    }
}

/// The first frame from `from` on whose next one's header is in `b` too and
/// agrees with it: a stream cut anywhere.
#[must_use]
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub fn next_frame(b: &[u8], from: usize) -> Option<(usize, Header)> {
    (from..b.len().saturating_sub(HEAD)).find_map(|k| {
        let h = Header::parse(&b[k..])?;
        let n = Header::parse(b.get(k + h.len..)?)?;
        (n.rate == h.rate && n.mode == h.mode).then_some((k, h))
    })
}

/// The frame's data ran out or says what can't be.
struct Bad;

struct Bits<'a> {
    b: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `n` bits (16 at most); zeros past the end, met by
    /// [`Self::over`].
    #[inline(always)]
    fn quick(&mut self, n: u32) -> u32 {
        let k = self.at / 8;
        let v = match self.b.get(k..k + 4) {
            Some(&[a, b, c, d]) => u32::from_be_bytes([a, b, c, d]),
            _ => {
                let at = |i| u32::from(self.b.get(k + i).copied().unwrap_or(0));
                at(0) << 24 | at(1) << 16 | at(2) << 8 | at(3)
            }
        };
        let v = (v << (self.at % 8)) >> 1 >> (31 - n);
        self.at += n as usize;
        v
    }

    /// [`Self::quick`] for all but mantissas: one copy of it.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn get(&mut self, n: u32) -> u32 {
        self.quick(n)
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn flag(&mut self) -> bool {
        self.get(1) != 0
    }

    fn over(&self) -> bool {
        self.at > self.b.len() * 8
    }
}

/// Channels: up to five, the bass, the shared one.
const BASS: usize = 5;
const SHARED: usize = 6;
const CHANNELS: usize = 7;
const BINS: usize = 256;
/// A sum's fraction bits.
const Q: u32 = 27;
/// The sound's before it is rounded.
const OUT: i32 = 24;

/// The words [`Decoder::half`] is lent, the same ones each time while a
/// film plays: the decode program's block, which every other sound's
/// decoder works in too.
pub const ROOM: usize = 11 * 256;

/// The lent words' parts.
struct Room<'a> {
    /// The last block's second half of each side.
    before: &'a mut [[i32; 256]],
    /// The sums: each side's long transform's, then its short ones'.
    sum: &'a mut [[i32; BINS]],
    work: &'a mut [i32],
    made: &'a mut [i32],
    twiddles: &'a mut [i32],
    short: &'a mut [i32],
    roots: &'a mut [i32],
    held: Held,
}

impl<'a> Room<'a> {
    fn of(words: &'a mut [i32]) -> Option<Self> {
        let (rows, _) = words.get_mut(..ROOM)?.as_chunks_mut::<256>();
        let (before, rows) = rows.split_at_mut_checked(2)?;
        let (sum, rows) = rows.split_at_mut_checked(4)?;
        let (work, rest) = rows.as_flattened_mut().split_at_mut_checked(256)?;
        let (made, rest) = rest.split_at_mut_checked(512)?;
        let (twiddles, rest) = rest.split_at_mut_checked(256)?;
        let (short, roots) = rest.split_at_mut_checked(128)?;
        Some(Self {
            before,
            sum,
            work,
            made,
            twiddles,
            short,
            roots,
            held: Held::default(),
        })
    }
}

/// A change to the mask: bands on from the last, bands, by how much.
type Change = (u8, u8, i16);

/// A decoder: its state from one block to the next.
pub struct Decoder {
    exps: [[u8; BINS]; CHANNELS],
    baps: [[u8; BINS]; CHANNELS],
    /// The first bin and the one after the last.
    from: [u16; CHANNELS],
    to: [u16; CHANNELS],
    fine: [i32; CHANNELS],
    fast: [i32; CHANNELS],
    /// Each channel's changes to its mask, and how many.
    changes: [([Change; 8], u8); CHANNELS],
    /// Whose bits are to be shared out anew.
    stale: [bool; CHANNELS],
    /// The slow and fast decay, the slow gain, the knee, the floor.
    curve: [i32; 5],
    coarse: i32,
    /// The shared channel's two leaks.
    leaks: [i32; 2],
    /// Which channels take part in it; its bands' first bins, the end.
    shares: [bool; 5],
    sharing: bool,
    flips: bool,
    /// The code its first bin comes from.
    begins: u32,
    bands: [u16; 19],
    band_count: usize,
    /// Each channel's part of each band (Q24), and the bands turned over.
    parts: [[i32; 18]; 5],
    flip: u32,
    /// The bands a pair is kept as sum and difference in.
    sums: u32,
    /// The film's own volume (Q24), the second channel's of two apart.
    volume: [i32; 2],
    /// The noise's state; 0: the tables are to be made.
    noise: u32,
    /// Where the frame's second half starts (bits), and its length.
    rest: Option<(usize, usize)>,
    /// Where the last blocks' noise flags stand (bits), and how many: for
    /// holding the sound against another decoder's, whose noise is its own.
    #[cfg(feature = "flags")]
    pub flags: [(usize, usize); 3],
}

const SLOW_DECAY: [i32; 4] = [0x0F, 0x11, 0x13, 0x15];
const FAST_DECAY: [i32; 4] = [0x3F, 0x53, 0x67, 0x7B];
const SLOW_GAIN: [i32; 4] = [0x540, 0x4D8, 0x478, 0x410];
const KNEE: [i32; 4] = [0, 0x700, 0x900, 0xB00];
const FLOOR: [i32; 8] = [0x2F0, 0x2B0, 0x270, 0x230, 0x1F0, 0x170, 0xF0, -0x800];

/// The bands' first bins, and the end.
const BANDS: [u16; 51] = {
    let mut t = [0; 51];
    let mut k = 0;
    while k < 50 {
        let wide = match k {
            0..28 => 1,
            28..35 => 3,
            35..41 => 6,
            41..45 => 12,
            _ => 24,
        };
        t[k + 1] = t[k] + wide;
        k += 1;
    }
    t
};
/// The band of each bin.
static BAND_OF: [u8; 256] = {
    let mut t = [49; 256];
    let mut k = 0;
    while k < 50 {
        let mut b = BANDS[k];
        while b < BANDS[k + 1] {
            t[b as usize] = k as u8;
            b += 1;
        }
        k += 1;
    }
    t
};

/// What is never heard, by band and rate, in sixteens.
static HEARING: [[u8; 3]; 50] = [
    [0x4D, 0x4F, 0x58],
    [0x4D, 0x4F, 0x58],
    [0x44, 0x46, 0x4B],
    [0x40, 0x41, 0x45],
    [0x3E, 0x3E, 0x42],
    [0x3C, 0x3D, 0x3F],
    [0x3B, 0x3C, 0x3E],
    [0x3B, 0x3B, 0x3D],
    [0x3A, 0x3B, 0x3C],
    [0x3A, 0x3A, 0x3B],
    [0x3A, 0x3A, 0x3B],
    [0x3A, 0x3A, 0x3B],
    [0x3A, 0x3A, 0x3A],
    [0x39, 0x3A, 0x3A],
    [0x39, 0x39, 0x3A],
    [0x39, 0x39, 0x3A],
    [0x38, 0x39, 0x3A],
    [0x38, 0x38, 0x3A],
    [0x37, 0x38, 0x3A],
    [0x37, 0x38, 0x3A],
    [0x36, 0x37, 0x39],
    [0x36, 0x37, 0x39],
    [0x35, 0x36, 0x39],
    [0x35, 0x36, 0x39],
    [0x34, 0x35, 0x38],
    [0x34, 0x35, 0x38],
    [0x33, 0x34, 0x38],
    [0x32, 0x34, 0x37],
    [0x31, 0x32, 0x36],
    [0x30, 0x31, 0x35],
    [0x2F, 0x30, 0x34],
    [0x2F, 0x2F, 0x33],
    [0x2F, 0x2F, 0x32],
    [0x2F, 0x2F, 0x31],
    [0x30, 0x2F, 0x30],
    [0x31, 0x30, 0x2F],
    [0x34, 0x32, 0x2F],
    [0x39, 0x35, 0x2F],
    [0x3E, 0x39, 0x30],
    [0x42, 0x3E, 0x31],
    [0x46, 0x42, 0x33],
    [0x49, 0x45, 0x35],
    [0x4A, 0x4A, 0x3C],
    [0x46, 0x49, 0x41],
    [0x44, 0x46, 0x47],
    [0x44, 0x44, 0x4A],
    [0x52, 0x48, 0x46],
    [0x80, 0x63, 0x44],
    [0x84, 0x84, 0x45],
    [0x84, 0x84, 0x4E],
];

/// The mantissa's kind by how far a bin is above its mask.
static KINDS: [u8; 64] = [
    0, 1, 1, 1, 1, 1, 2, 2, 3, 3, 3, 4, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9,
    10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 14, 14, 14, 14,
    15, 15, 15, 15, 15, 15, 15, 15, 15,
];

// ---- What the build works out ----

const fn root(v: f64) -> f64 {
    let mut r = if v > 1.0 { v } else { 1.0 };
    let mut k = 0;
    while k < 64 {
        r = (r + v / r) / 2.0;
        k += 1;
    }
    r
}

/// What two levels `2 i` apart add to the louder, rounded down: the
/// standard's 128 steps a doubling are 6 dB, not 6.02.
static ADDS: [u8; 256] = {
    const LN_10: f64 = core::f64::consts::LN_10;
    // 10^(-0.6 / 64), by the exponential's series.
    let step = {
        let mut p = 1.0;
        let (mut term, mut k) = (1.0, 1.0);
        while k < 30.0 {
            term *= -LN_10 * 0.6 / 64.0 / k;
            p += term;
            k += 1.0;
        }
        p
    };
    let mut t = [0; 256];
    let (mut i, mut p) = (0, 1.0);
    while i < 256 {
        // ln(1 + p) = 2 atanh(p / (2 + p)).
        let x = p / (2.0 + p);
        let (mut sum, mut power, mut n) = (0.0, x, 1);
        while n < 60 {
            sum += power / n as f64;
            power *= x * x;
            n += 2;
        }
        t[i] = (1280.0 / 6.0 * 2.0 * sum / LN_10) as u8;
        p *= step;
        i += 1;
    }
    t
};

/// The window's rising half (Kaiser and Bessel's, alpha 5), Q31.
static WINDOW: [i32; 256] = {
    const PI: f64 = core::f64::consts::PI;
    let mut sums = [0.0; 257];
    let (mut n, mut all) = (0, 0.0);
    while n <= 256 {
        // I0(pi 5 sqrt(1 - (2n/256 - 1)^2)), by its series in x^2/4.
        let u = n as f64 / 128.0 - 1.0;
        let q = PI * PI * 25.0 * (1.0 - u * u) / 4.0;
        let (mut term, mut sum, mut k) = (1.0, 1.0, 1.0);
        while k < 60.0 {
            term *= q / (k * k);
            sum += term;
            k += 1.0;
        }
        all += sum;
        sums[n] = all;
        n += 1;
    }
    let mut t = [0; 256];
    n = 0;
    while n < 256 {
        t[n] = (root(sums[n] / all) * 2_147_483_647.0 + 0.5) as i32;
        n += 1;
    }
    t
};

/// The mix's factors by the header's two bits: the centre's, the sides'
/// (Q24).
const CENTRE: [i32; 4] = [11_863_283, 9_975_792, 8_388_608, 9_975_792];
const SIDES: [i32; 4] = [11_863_283, 8_388_608, 0, 8_388_608];
const ONE: i32 = 1 << 24;

/// How the channels go to the two sides (Q24), so scaled that they can't
/// pass full scale together.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn mix(mode: usize, centre: usize, sides: usize) -> [[i32; 2]; 5] {
    let (c, s) = (CENTRE[centre], SIDES[sides]);
    let one = ((i64::from(s) * i64::from(CENTRE[0])) >> 24) as i32;
    let (l, r, both) = ([ONE, 0], [0, ONE], [c, c]);
    let mut m = match mode {
        0 | 2 => return [l, r, [0; 2], [0; 2], [0; 2]],
        1 => return [l, [0; 2], [0; 2], [0; 2], [0; 2]],
        3 => [l, both, r, [0; 2], [0; 2]],
        4 => [l, r, [one; 2], [0; 2], [0; 2]],
        5 => [l, both, r, [one; 2], [0; 2]],
        6 => [l, r, [s, 0], [0, s], [0; 2]],
        _ => [l, both, r, [s, 0], [0, s]],
    };
    let all: i64 = m.iter().map(|c| i64::from(c[0])).sum();
    for v in m.iter_mut().flatten() {
        *v = ((i64::from(*v) << 24) / all) as i32;
    }
    m
}

#[inline(always)]
fn times(a: i32, b: i32) -> i32 {
    ((i64::from(a) * i64::from(b)) >> 24).clamp(-(1 << 31), (1 << 31) - 1) as i32
}

/// The film's volume code as a factor (Q24): -4 to 3 doublings, and a
/// fraction.
fn volume(code: u32) -> i32 {
    let up = (code as u8 as i8 >> 5) + 4;
    ((32 + (code as i32 & 31)) << 15) << up
}

/// Where a channel's mantissas go: which sums, and by what (Q24).
#[derive(Clone, Copy)]
struct To {
    by: [i32; 2],
    kind: [usize; 2],
}

/// Mantissas held back: the small ones come two or three in a code.
#[derive(Default)]
struct Held {
    /// 3 levels, 5 levels, 11 levels: the codes still to give.
    of: [(u32, u32); 3],
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// A decoder at its start.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            exps: [[0; BINS]; CHANNELS],
            baps: [[0; BINS]; CHANNELS],
            from: [0; CHANNELS],
            to: [0; CHANNELS],
            fine: [0; CHANNELS],
            fast: [0; CHANNELS],
            changes: [([(0, 0, 0); 8], 0); CHANNELS],
            stale: [false; CHANNELS],
            curve: [0; 5],
            coarse: 0,
            leaks: [0; 2],
            shares: [false; 5],
            sharing: false,
            flips: false,
            begins: 0,
            bands: [0; 19],
            band_count: 0,
            parts: [[0; 18]; 5],
            flip: 0,
            sums: 0,
            volume: [0; 2],
            noise: 0,
            rest: None,
            #[cfg(feature = "flags")]
            flags: [(0, 0); 3],
        }
    }

    /// Nothing of the sound before: another film, another place in it, or
    /// the lent words used for something else since.
    pub const fn reset(&mut self) {
        (self.noise, self.rest) = (0, None);
    }

    /// Half of `frame` (whole, its header first) as sound: [`SAMPLES`] a
    /// channel in `pcm`. Its first half, then its second (`second`), then
    /// the next frame. `room`: [`ROOM`] words. `None`: damaged, and `pcm`
    /// is not to be heard.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn half(
        &mut self,
        room: &mut [i32],
        frame: &[u8],
        second: bool,
        pcm: [&mut [i16]; 2],
    ) -> Option<Header> {
        let h = Header::parse(frame)?;
        let frame = frame.get(..h.len)?;
        let r = &mut Room::of(room)?;
        if self.noise == 0 {
            r.before.as_flattened_mut().fill(0);
            mdct::twiddles(512, r.twiddles);
            mdct::twiddles(256, r.short);
            mdct::roots(128, r.roots);
            self.noise = 1;
        }
        let mut b = Bits { b: frame, at: 0 };
        let rest = self.rest.take();
        // The mix levels, at their places after the mode.
        b.at = 51;
        let centre = if h.mode & 1 != 0 && h.mode != 1 {
            b.get(2)
        } else {
            0
        } as usize;
        let sides = if h.mode & 4 != 0 { b.get(2) } else { 0 } as usize;
        if second {
            b.at = rest.filter(|r| r.1 == h.len)?.0;
        } else {
            skip_header(&mut b, h.mode);
            self.begin();
        }
        let mix = mix(h.mode, centre, sides);
        let [left, right] = pcm;
        let mut sides = [left.get_mut(..SAMPLES)?, right.get_mut(..SAMPLES)?];
        for block in 0..3 {
            if self
                .block(r, &mut b, &h, &mix, block == 0 && !second)
                .is_err()
                || b.over()
            {
                r.before.as_flattened_mut().fill(0);
                return None;
            }
            for (side, to) in sides.iter_mut().enumerate().take(h.channels) {
                sound(r, side, &mut to[block * 256..][..256]);
            }
        }
        if !second {
            self.rest = Some((b.at, h.len));
        }
        Some(h)
    }

    /// What a frame starts with nothing of.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn begin(&mut self) {
        self.sharing = false;
        self.shares = [false; 5];
        self.sums = 0;
        self.volume = [ONE; 2];
        self.flip = 0;
        self.to = [0; CHANNELS];
        for c in &mut self.changes {
            c.1 = 0;
        }
    }

    /// One block's coefficients into the sums.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn block(
        &mut self,
        r: &mut Room,
        b: &mut Bits,
        h: &Header,
        mix: &[[i32; 2]; 5],
        first: bool,
    ) -> Result<(), Bad> {
        let n = h.full;
        let mut short = [false; 5];
        for s in &mut short[..n] {
            *s = b.flag();
        }
        #[cfg(feature = "flags")]
        {
            self.flags.rotate_left(1);
            self.flags[2] = (b.at, n);
        }
        let mut noisy = [false; 5];
        for s in &mut noisy[..n] {
            *s = b.flag();
        }
        for v in &mut self.volume[..1 + usize::from(h.mode == 0)] {
            if b.flag() {
                *v = volume(b.get(8));
            }
        }
        if h.mode != 0 {
            self.volume[1] = self.volume[0];
        }
        self.coupling(b, h, first)?;
        if h.mode == 2 && (b.flag() || first) {
            // (a first block with none of its own keeps none)
            let count = match (self.sharing, self.begins) {
                (false, _) | (true, 3..) => 4,
                (true, 0) => 2,
                _ => 3,
            };
            self.sums = 0;
            for k in 0..count {
                self.sums |= b.get(1) << k;
            }
        }
        self.exponents(b, h, first)?;
        self.sharing_out(b, h, first)?;
        if b.flag() {
            let skipped = b.get(9) as usize;
            b.at += skipped * 8;
        }
        if b.over() {
            return Err(Bad);
        }
        for ch in 0..CHANNELS {
            if core::mem::take(&mut self.stale[ch]) && self.to[ch] > self.from[ch] {
                self.allocate(ch, h);
            }
        }

        // Where each channel goes.
        r.sum.as_flattened_mut().fill(0);
        let mut to = [To {
            by: [0; 2],
            kind: [0; 2],
        }; 5];
        for ch in 0..n {
            let v = self.volume[usize::from(h.mode == 0 && ch == 1)];
            to[ch] = To {
                by: [times(mix[ch][0], v), times(mix[ch][1], v)],
                kind: [short[ch].into(); 2],
            };
        }
        r.held = Held::default();
        let mut shared = !self.sharing;
        for ch in 0..n {
            if h.mode == 2 && self.sums != 0 {
                self.pair(r, b, ch, &short, noisy[ch], to[ch].by[ch]);
            } else {
                let (from, end) = (0, self.to[ch].into());
                self.mantissas(r, b, ch, from..end, Some(to[ch]), noisy[ch]);
            }
            if self.shares[ch] && !shared {
                shared = true;
                self.shared(r, b, &to[..n], &noisy);
            }
        }
        if h.bass {
            // (read for its place alone)
            self.mantissas(r, b, BASS, 0..7, None, false);
        }
        Ok(())
    }

    /// A pair's channel where some bands are its sum or its difference:
    /// both sides get it there.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn pair(
        &mut self,
        r: &mut Room,
        b: &mut Bits,
        ch: usize,
        short: &[bool; 5],
        noisy: bool,
        by: i32,
    ) {
        const ENDS: [usize; 5] = [13, 25, 37, 61, 253];
        let end = usize::from(self.to[ch]);
        let both = usize::from(self.to[0].min(self.to[1]));
        let kind = [short[0].into(), short[1].into()];
        let mut own = To { by: [0; 2], kind };
        own.by[ch] = by;
        let cross = To {
            by: [by, if ch == 0 { by } else { -by }],
            kind,
        };
        self.mantissas(r, b, ch, 0..end.min(13), Some(own), noisy);
        for k in 0..4 {
            let (from, to) = (ENDS[k].min(end), ENDS[k + 1].min(end));
            let mid = to.min(both).max(from);
            let way = if self.sums >> k & 1 != 0 { cross } else { own };
            self.mantissas(r, b, ch, from..mid, Some(way), noisy);
            self.mantissas(r, b, ch, mid..to, Some(own), noisy);
        }
    }

    /// The shared channel's strategy and each channel's part of it.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn coupling(&mut self, b: &mut Bits, h: &Header, first: bool) -> Result<(), Bad> {
        let n = h.full;
        if b.flag() {
            self.sharing = b.flag();
            self.shares = [false; 5];
            if self.sharing {
                if h.mode < 2 {
                    return Err(Bad);
                }
                for s in &mut self.shares[..n] {
                    *s = b.flag();
                }
                self.flips = h.mode == 2 && b.flag();
                let (from, to) = (b.get(4), b.get(4) + 3);
                if from >= to {
                    return Err(Bad);
                }
                self.begins = from;
                (self.from[SHARED], self.to[SHARED]) = (from as u16 * 12 + 37, to as u16 * 12 + 37);
                self.bands[0] = self.from[SHARED];
                self.band_count = 1;
                for k in from + 1..to {
                    if !b.flag() {
                        self.bands[self.band_count] = k as u16 * 12 + 37;
                        self.band_count += 1;
                    }
                }
                self.bands[self.band_count] = self.to[SHARED];
            } else {
                self.to[SHARED] = 0;
            }
            self.stale[SHARED] = true;
        } else if first {
            return Err(Bad);
        }
        if !self.sharing {
            return Ok(());
        }
        let mut new = false;
        for ch in 0..n {
            if !self.shares[ch] || !b.flag() {
                continue;
            }
            new = true;
            let down = 3 * b.get(2);
            for k in 0..self.band_count {
                let (e, m) = (b.get(4), b.get(4) as i32);
                let m = if e == 15 { m << 20 } else { (m + 16) << 19 };
                // (times 8, the standard's)
                self.parts[ch][k] = ((i64::from(m) << 3) >> (e + down)) as i32;
            }
        }
        if self.flips && new {
            self.flip = 0;
            for k in 0..self.band_count {
                self.flip |= b.get(1) << k;
            }
        }
        Ok(())
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn exponents(&mut self, b: &mut Bits, h: &Header, first: bool) -> Result<(), Bad> {
        let n = h.full;
        let mut news = [0; CHANNELS];
        if self.sharing {
            news[SHARED] = b.get(2);
        }
        for w in &mut news[..n] {
            *w = b.get(2);
        }
        if h.bass {
            news[BASS] = b.get(1);
        }
        for ch in 0..n {
            if news[ch] == 0 {
                if first {
                    return Err(Bad);
                }
                continue;
            }
            let old = self.to[ch];
            self.from[ch] = 0;
            self.to[ch] = if self.shares[ch] {
                self.from[SHARED]
            } else {
                let code = b.get(6) as u16;
                if code > 60 {
                    return Err(Bad);
                }
                code * 3 + 73
            };
            self.stale[ch] |= old != self.to[ch];
        }
        if news[SHARED] != 0 {
            let start = b.get(4) as i32 * 2;
            let (from, to) = (self.from[SHARED].into(), self.to[SHARED].into());
            self.run(b, SHARED, news[SHARED], start, from, to)?;
        } else if first && self.sharing {
            return Err(Bad);
        }
        for ch in 0..n {
            if news[ch] != 0 {
                let start = b.get(4) as i32;
                self.exps[ch][0] = start as u8;
                self.run(b, ch, news[ch], start, 1, self.to[ch].into())?;
                b.get(2);
            }
        }
        if news[BASS] != 0 {
            (self.from[BASS], self.to[BASS]) = (0, 7);
            let start = b.get(4) as i32;
            self.exps[BASS][0] = start as u8;
            self.run(b, BASS, 1, start, 1, 7)?;
        } else if first && h.bass {
            return Err(Bad);
        }
        Ok(())
    }

    /// Exponents `from` to `to`, each from the last, three in a code, each
    /// for 1, 2 or 4 bins.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn run(
        &mut self,
        b: &mut Bits,
        ch: usize,
        kind: u32,
        mut e: i32,
        from: usize,
        to: usize,
    ) -> Result<(), Bad> {
        let wide = 1 << (kind - 1);
        let mut at = from;
        while at < to {
            let code = b.get(7) as i32;
            if code >= 125 {
                return Err(Bad);
            }
            for d in [code / 25, code / 5 % 5, code % 5] {
                e += d - 2;
                if !(0..=24).contains(&e) {
                    return Err(Bad);
                }
                let end = (at + wide).min(BINS);
                self.exps[ch][at.min(end)..end].fill(e as u8);
                at += wide;
            }
        }
        self.stale[ch] = true;
        Ok(())
    }

    /// What the sharing out of the bits goes by.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn sharing_out(&mut self, b: &mut Bits, h: &Header, first: bool) -> Result<(), Bad> {
        let n = h.full;
        // Whose there are, the shared one first.
        let mut there = [false; CHANNELS];
        there[..n].fill(true);
        (there[SHARED], there[BASS]) = (self.sharing, h.bass);
        const ORDER: [usize; CHANNELS] = [SHARED, 0, 1, 2, 3, 4, BASS];
        let mut all = false;
        if b.flag() {
            self.curve = [
                SLOW_DECAY[b.get(2) as usize] >> h.slow,
                FAST_DECAY[b.get(2) as usize] >> h.slow,
                SLOW_GAIN[b.get(2) as usize],
                KNEE[b.get(2) as usize],
                FLOOR[b.get(3) as usize],
            ];
            all = true;
        } else if first {
            return Err(Bad);
        }
        if b.flag() {
            self.coarse = b.get(6) as i32;
            for ch in ORDER.into_iter().filter(|&c| there[c]) {
                self.fine[ch] = b.get(4) as i32;
                self.fast[ch] = (b.get(3) as i32 + 1) << 7;
            }
            all = true;
        } else if first {
            return Err(Bad);
        }
        if self.sharing && b.flag() {
            self.leaks = [(b.get(3) as i32) << 8, (b.get(3) as i32) << 8].map(|v| v + 768);
            self.stale[SHARED] = true;
        }
        if b.flag() {
            let mut how = [2; CHANNELS];
            for &ch in ORDER[..6].iter().filter(|&&c| there[c]) {
                how[ch] = b.get(2);
            }
            for &ch in ORDER[..6].iter().filter(|&&c| there[c]) {
                match how[ch] {
                    1 => {
                        let count = b.get(3) as usize + 1;
                        for c in &mut self.changes[ch].0[..count] {
                            let (on, bands, by) = (b.get(5), b.get(4), b.get(3) as i16);
                            *c = (
                                on as u8,
                                bands as u8,
                                (by - if by >= 4 { 3 } else { 4 }) << 7,
                            );
                        }
                        self.changes[ch].1 = count as u8;
                        self.stale[ch] = true;
                    }
                    2 => {
                        self.changes[ch].1 = 0;
                        self.stale[ch] = true;
                    }
                    3 => return Err(Bad),
                    _ => {}
                }
            }
        }
        if all {
            self.stale = [true; CHANNELS];
        }
        Ok(())
    }

    /// Every bin's mantissa kind, from its exponent and what covers it.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn allocate(&mut self, ch: usize, h: &Header) {
        let (from, to) = (
            usize::from(self.from[ch]),
            usize::from(self.to[ch]).min(253),
        );
        let above = (((self.coarse - 15) << 4) + self.fine[ch]) << 2;
        let baps = &mut self.baps[ch];
        if above == -960 {
            baps.fill(0);
            return;
        }
        let exps = &self.exps[ch];
        let level = |k: usize| 3072 - (i32::from(exps[k]) << 7);
        // The bands' levels.
        let (low, high) = (usize::from(BAND_OF[from]), usize::from(BAND_OF[to - 1]) + 1);
        let mut bands = [0i32; 51];
        for k in low..high {
            let (a, e) = (
                usize::from(BANDS[k]).max(from),
                usize::from(BANDS[k + 1]).min(to),
            );
            let mut v = level(a);
            for i in a + 1..e {
                let p = level(i);
                v = v.max(p) + i32::from(ADDS[((v - p).unsigned_abs() as usize / 2).min(255)]);
            }
            bands[k] = v;
        }
        // What each covers of the ones above it.
        let [slow_by, fast_by, slow_gain, knee, floor] = self.curve;
        let fast_gain = self.fast[ch];
        let mut covers = [0i32; 50];
        let (mut fast, mut slow);
        let mut at = low;
        if low == 0 {
            let is_bass = high == 7;
            let mut bump = 0;
            let next = |bump: i32, k: usize| {
                let (a, b) = (bands[k], bands[k + 1]);
                if k < 20 {
                    if a + 256 == b {
                        if k < 7 { 384 } else { 320 }
                    } else if a > b {
                        (bump - 64).max(0)
                    } else {
                        bump
                    }
                } else {
                    (bump - 128).max(0)
                }
            };
            (fast, slow) = (0, 0);
            at = 7;
            for k in 0..7 {
                let last = is_bass && k == 6;
                if !last {
                    bump = next(bump, k);
                }
                (fast, slow) = (bands[k] - fast_gain, bands[k] - slow_gain);
                covers[k] = fast - bump;
                if k >= 2 && !last && bands[k] <= bands[k + 1] {
                    at = k + 1;
                    break;
                }
            }
            for k in at..high.min(22) {
                if !(is_bass && k == 6) {
                    bump = next(bump, k);
                }
                fast = (fast - fast_by).max(bands[k] - fast_gain);
                slow = (slow - slow_by).max(bands[k] - slow_gain);
                covers[k] = (fast - bump).max(slow);
            }
            at = 22;
        } else {
            [fast, slow] = self.leaks;
        }
        for k in at..high {
            fast = (fast - fast_by).max(bands[k] - fast_gain);
            slow = (slow - slow_by).max(bands[k] - slow_gain);
            covers[k] = fast.max(slow);
        }
        for k in low..high {
            let hearing = i32::from(HEARING[(k >> h.slow).min(49)][h.code]) << 4;
            covers[k] = (covers[k] + ((knee - bands[k]).max(0) >> 2)).max(hearing);
        }
        let (changes, count) = &self.changes[ch];
        let mut k = low;
        for &(on, bands, by) in &changes[..usize::from(*count)] {
            k += usize::from(on);
            for _ in 0..bands {
                if let Some(c) = covers.get_mut(k) {
                    *c += i32::from(by);
                }
                k += 1;
            }
        }
        for k in low..high {
            let mask = ((covers[k] - above - floor).max(0) & 0x1FE0) + floor;
            for i in usize::from(BANDS[k]).max(from)..usize::from(BANDS[k + 1]).min(to) {
                baps[i] = KINDS[((level(i) - mask) >> 5).clamp(0, 63) as usize];
            }
        }
    }

    /// The mantissas of `ch`'s bins `at`, each into the sums (None: only
    /// passed over).
    #[inline(never)]
    fn mantissas(
        &mut self,
        r: &mut Room,
        b: &mut Bits,
        ch: usize,
        at: core::ops::Range<usize>,
        to: Option<To>,
        noisy: bool,
    ) {
        let row = &mut r.work[at.clone()];
        read(b, &self.baps[ch][at.clone()], &mut r.held, row);
        let Some(to) = to else { return };
        if noisy {
            for (m, &kind) in row.iter_mut().zip(&self.baps[ch][at.clone()]) {
                if kind == 0 {
                    *m = noise(&mut self.noise);
                }
            }
        }
        for side in 0..2 {
            if to.by[side] != 0 {
                let sum = &mut r.sum[2 * side + to.kind[side]][at.clone()];
                add(sum, row, &self.exps[ch][at.clone()], to.by[side]);
            }
        }
    }

    /// The shared channel's mantissas, once, to all that take part.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn shared(&mut self, r: &mut Room, b: &mut Bits, to: &[To], noisy: &[bool; 5]) {
        for band in 0..self.band_count {
            // The band's factor for each sum, all channels together.
            let mut by = [[0i32; 2]; 2];
            let mut each = [[0i32; 2]; 5];
            for (ch, t) in to.iter().enumerate().filter(|(ch, _)| self.shares[*ch]) {
                let mut part = self.parts[ch][band];
                if ch == 1 && self.flips && self.flip >> band & 1 != 0 {
                    part = -part;
                }
                for side in 0..2 {
                    each[ch][side] = times(t.by[side], part);
                    let v = &mut by[side][t.kind[side]];
                    *v = v.saturating_add(each[ch][side]);
                }
            }
            let at = usize::from(self.bands[band])..usize::from(self.bands[band + 1]);
            let kinds = &self.baps[SHARED][at.clone()];
            let exps = &self.exps[SHARED][at.clone()];
            let row = &mut r.work[at.clone()];
            read(b, kinds, &mut r.held, row);
            for (n, &by) in by.as_flattened().iter().enumerate() {
                if by != 0 {
                    add(&mut r.sum[n][at.clone()], row, exps, by);
                }
            }
            // Noise is each channel's own.
            for (ch, t) in to.iter().enumerate() {
                if !self.shares[ch] || !noisy[ch] {
                    continue;
                }
                for (m, &kind) in row.iter_mut().zip(kinds) {
                    *m = if kind == 0 { noise(&mut self.noise) } else { 0 };
                }
                for side in 0..2 {
                    let sum = &mut r.sum[2 * side + t.kind[side]][at.clone()];
                    add(sum, row, exps, each[ch][side]);
                }
            }
        }
    }
}

/// A side's sums as 256 samples.
#[inline(never)]
fn sound(r: &mut Room, side: usize, pcm: &mut [i16]) {
    let mut now = [0i32; 256];
    core::mem::swap(&mut now, &mut r.before[side]);
    // What was before, falling.
    for (k, v) in now.iter_mut().enumerate() {
        *v = mdct::mulq31(*v, WINDOW[255 - k]);
    }
    for size in 0..2 {
        let sums = &mut r.sum[2 * side + size];
        let top = sums.iter().fold(0, |t, v| t | v.unsigned_abs());
        if top == 0 {
            continue;
        }
        // 27 bits of it, whatever its level.
        let up = top.leading_zeros() as i32 - 5;
        for v in sums.iter_mut() {
            *v = mdct::shl(i64::from(*v), up);
        }
        // (twice: the standard's)
        let shift = OUT - Q as i32 - up + 1;
        if size == 0 {
            mdct::imdct(sums, r.work, r.made, r.twiddles, r.roots, 128, shift);
            for (k, v) in now.iter_mut().enumerate() {
                *v -= mdct::mulq31(r.made[k], WINDOW[k]);
            }
            for (b, v) in r.before[side].iter_mut().zip(&r.made[256..]) {
                *b -= v;
            }
        } else {
            let mut part = [0i32; 128];
            for half in 0..2 {
                for (k, v) in part.iter_mut().enumerate() {
                    *v = sums[2 * k + half];
                }
                let made = &mut r.made[..256];
                mdct::imdct(
                    &part,
                    &mut r.work[..128],
                    made,
                    r.short,
                    r.roots,
                    128,
                    shift,
                );
                // Its cosines start 64 samples from the usual place, one
                // way or the other.
                if half == 0 {
                    for (k, v) in now.iter_mut().enumerate() {
                        let m = if k < 64 { -made[k + 192] } else { made[k - 64] };
                        *v -= mdct::mulq31(m, WINDOW[k]);
                    }
                } else {
                    for (k, b) in r.before[side].iter_mut().enumerate() {
                        *b -= if k < 192 {
                            made[k + 64]
                        } else {
                            -made[k - 192]
                        };
                    }
                }
            }
        }
    }
    for (to, v) in pcm.iter_mut().zip(now) {
        const DOWN: i32 = OUT - 15;
        *to = ((v.saturating_add(1 << (DOWN - 1))) >> DOWN).clamp(-32768, 32767) as i16;
    }
}

/// A row of mantissas into a sum, each by its exponent and all by `by`.
#[inline(never)]
fn add(sum: &mut [i32], row: &[i32], exps: &[u8], by: i32) {
    for ((to, &m), &e) in sum.iter_mut().zip(row).zip(exps) {
        // Q31 by Q24 is Q55; the sums are Q27.
        let v = (i64::from(m) * i64::from(by)) >> (55 - Q + u32::from(e));
        *to = (i64::from(*to) + v).clamp(-(1 << 30), 1 << 30) as i32;
    }
}

/// Noise at 0.707 of a mantissa's range (Q31).
#[inline(always)]
fn noise(state: &mut u32) -> i32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    ((i64::from(*state as i32) * 0x5A82_799A) >> 31) as i32
}

/// The next mantissas (Q31), one of each of `kinds`; 0 where there is none.
#[inline(never)]
fn read(b: &mut Bits, kinds: &[u8], held: &mut Held, row: &mut [i32]) {
    /// Small ones come two or three in a code: its bits, how many, their
    /// levels, and 1 of them in Q31. (No division: this CPU has none.)
    const PACKED: [(u32, u32, u32, i32); 3] = [
        (5, 3, 3, 0x2AAA_AAAA),
        (7, 3, 5, 0x1999_9999),
        (7, 2, 11, 0x0BA2_E8BA),
    ];
    /// The digit's place in the code by how many follow it, and what a code
    /// times it, over 2048, divides by it.
    const PLACES: [[(u32, u32); 3]; 3] = [
        [(1, 2048), (3, 683), (9, 228)],
        [(1, 2048), (5, 410), (25, 82)],
        [(1, 2048), (11, 187), (0, 0)],
    ];
    /// The rest's bits, by kind.
    const LONG: [u8; 16] = [0, 0, 0, 3, 0, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16];
    let level = |code: u32, levels: u32, one: i32| {
        // (a code past them is damage)
        (2 * code.min(levels - 1) as i32 - (levels as i32 - 1)) * one
    };
    for (to, &kind) in row.iter_mut().zip(kinds) {
        *to = match kind {
            0 => 0,
            1 | 2 | 4 => {
                let n = usize::from(kind / 2);
                let (bits, count, levels, one) = PACKED[n];
                let (code, left) = &mut held.of[n];
                if *left == 0 {
                    (*code, *left) = (b.quick(bits), count);
                }
                *left -= 1;
                // The first is the code's highest digit.
                let (place, over) = PLACES[n][*left as usize % 3];
                let digit = (*code * over) >> 11;
                *code -= digit * place;
                level(digit, levels, one)
            }
            3 => level(b.quick(3), 7, 0x1249_2492),
            5 => level(b.quick(4), 15, 0x0888_8888),
            _ => {
                let bits = u32::from(LONG[usize::from(kind & 15)]);
                (b.quick(bits) << (32 - bits)) as i32
            }
        };
    }
}

/// The header passed over, from its mode on.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn skip_header(b: &mut Bits, mode: usize) {
    b.at = 51;
    if mode & 1 != 0 && mode != 1 {
        b.get(2);
    }
    if mode & 4 != 0 {
        b.get(2);
    }
    if mode == 2 {
        b.get(2);
    }
    b.get(1);
    for _ in 0..1 + usize::from(mode == 0) {
        b.get(5);
        for bits in [8, 8, 7] {
            if b.flag() {
                b.get(bits);
            }
        }
    }
    b.get(2);
    for _ in 0..2 {
        if b.flag() {
            b.get(14);
        }
    }
    if b.flag() {
        let more = b.get(6) as usize + 1;
        b.at += more * 8;
    }
}

#[cfg(test)]
mod tests;
