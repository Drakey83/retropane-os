//! MP3 (MPEG-1 and MPEG-2/2.5 Layer III) for the music player (R708,
//! docs/research/music-player.md step 4): this first part finds frames in
//! a file (past ID3 tags, never fooled by a stray sync), reads each
//! frame's header and side information, and joins its main data across
//! frames (the bit reservoir). The decode proper (Huffman, requantize,
//! stereo, IMDCT, synthesis) follows on top of these, each checked against
//! Windows' own decoder (`tools/music/probe_mp3.py`, step 3).
//!
//! Rule 0, per part (vendor way; ours; why it wins):
//! - **Finding frames.** A decoder that trusts the first `FF Fx` it meets
//!   plays a burst of noise when an album picture or a tag holds those
//!   bytes (minimp3's and libmad's issue lists both carry such files).
//!   Ours skips the ID3v2 tag by its own size, then takes a sync only when
//!   the next frame's header is where this one says and agrees with it
//!   (version, layer, rate), as FFmpeg's probe does, so a picture's bytes
//!   are never played.
//! - **The layouts** are ISO/IEC 11172-3's and 13818-3's (§2.4.1.7, the
//!   side information), the field order checked by the probe's
//!   hand-written frames, which Media Foundation decodes as written.
//! - **No allocation, no floats:** everything here is integers in fixed
//!   buffers (the reservoir 2 KiB), for the XScale with no FPU.

#![cfg_attr(not(test), no_std)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

pub mod id3;
pub mod layer2;
#[rustfmt::skip]
mod dsp_tables;
#[rustfmt::skip]
mod huffman_tables;

/// MPEG audio's versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    /// MPEG-1: 32, 44.1 and 48 kHz, two granules a frame.
    Mpeg1,
    /// MPEG-2's low rates: 16, 22.05 and 24 kHz, one granule.
    Mpeg2,
    /// MPEG-2.5 (Fraunhofer's): 8, 11.025 and 12 kHz, one granule.
    Mpeg25,
}

/// How the channels are coded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Two channels apart.
    Stereo,
    /// Two channels, middle/side or intensity coded where the header's
    /// extension says.
    Joint,
    /// Two unrelated channels.
    Dual,
    /// One channel.
    Mono,
}

/// A frame's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The version.
    pub version: Version,
    /// A CRC follows the header (two bytes).
    pub crc: bool,
    /// The bit rate (bits a second).
    pub bitrate: u32,
    /// The sample rate (Hz).
    pub rate: u32,
    /// The frame holds one byte more.
    pub padding: bool,
    /// The channels' coding.
    pub mode: Mode,
    /// Joint stereo's extension: bit 1 middle/side, bit 0 intensity.
    pub mode_ext: u8,
}

/// Layer III's bit rates (kbit/s) by the header's index, MPEG-1's and
/// MPEG-2's (2.5 shares 2's); index 0 is the free format (not played) and
/// 15 is forbidden.
const KBPS: [[u16; 15]; 2] = [
    [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];
/// MPEG-1's sample rates by index (2 halves them, 2.5 quarters).
const RATES: [u32; 3] = [44_100, 48_000, 32_000];

impl Header {
    /// The header in `b`, if it is a Layer III frame's we play (the free
    /// format and every reserved value refused).
    #[must_use]
    pub fn parse(b: [u8; 4]) -> Option<Self> {
        let h = u32::from_be_bytes(b);
        if h >> 21 != 0x7FF {
            return None;
        }
        let version = match (h >> 19) & 3 {
            0 => Version::Mpeg25,
            2 => Version::Mpeg2,
            3 => Version::Mpeg1,
            _ => return None,
        };
        // Layer III is "01".
        if (h >> 17) & 3 != 1 {
            return None;
        }
        let index = ((h >> 12) & 15) as usize;
        let kbps = *KBPS[usize::from(version != Version::Mpeg1)].get(index)?;
        if kbps == 0 {
            return None;
        }
        let rate = *RATES.get(((h >> 10) & 3) as usize)?
            >> match version {
                Version::Mpeg1 => 0,
                Version::Mpeg2 => 1,
                Version::Mpeg25 => 2,
            };
        if h & 3 == 2 {
            return None;
        }
        Some(Self {
            version,
            crc: (h >> 16) & 1 == 0,
            bitrate: u32::from(kbps) * 1000,
            rate,
            padding: (h >> 9) & 1 == 1,
            mode: match (h >> 6) & 3 {
                0 => Mode::Stereo,
                1 => Mode::Joint,
                2 => Mode::Dual,
                _ => Mode::Mono,
            },
            mode_ext: ((h >> 4) & 3) as u8,
        })
    }

    /// The whole frame's bytes, the header included.
    #[must_use]
    pub const fn len(&self) -> usize {
        let per = match self.version {
            Version::Mpeg1 => 144,
            _ => 72,
        };
        (per * self.bitrate / self.rate) as usize + self.padding as usize
    }

    /// Whether the frame is no bytes (never: a header's frame holds at
    /// least itself).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        false
    }

    /// Samples a channel in this frame.
    #[must_use]
    pub const fn samples(&self) -> usize {
        self.granules() * GRANULE
    }

    /// Granules in this frame.
    #[must_use]
    pub const fn granules(&self) -> usize {
        match self.version {
            Version::Mpeg1 => 2,
            _ => 1,
        }
    }

    /// Channels.
    #[must_use]
    pub const fn channels(&self) -> usize {
        match self.mode {
            Mode::Mono => 1,
            _ => 2,
        }
    }

    /// The side information's bytes.
    #[must_use]
    pub const fn side_len(&self) -> usize {
        match (self.version, self.channels()) {
            (Version::Mpeg1, 1) => 17,
            (Version::Mpeg1, _) => 32,
            (_, 1) => 9,
            _ => 17,
        }
    }

    /// Where the side information starts in the frame.
    #[must_use]
    pub const fn side_at(&self) -> usize {
        4 + if self.crc { 2 } else { 0 }
    }

    /// The rate's row in the band tables: 44.1, 48, 32 kHz (MPEG-1), then
    /// MPEG-2's and 2.5's in the same order.
    #[must_use]
    pub fn rate_index(&self) -> usize {
        let base = match self.version {
            Version::Mpeg1 => 0,
            Version::Mpeg2 => 3,
            Version::Mpeg25 => 6,
        };
        let full = match self.version {
            Version::Mpeg1 => self.rate,
            Version::Mpeg2 => self.rate * 2,
            Version::Mpeg25 => self.rate * 4,
        };
        base + RATES.iter().position(|&r| r == full).unwrap_or(0)
    }

    /// Whether `other` can be the next frame of the same stream.
    #[must_use]
    pub fn agrees(&self, other: &Self) -> bool {
        self.version == other.version
            && self.rate == other.rate
            && (self.mode == Mode::Mono) == (other.mode == Mode::Mono)
    }
}

/// Samples a granule.
pub const GRANULE: usize = 576;

/// An ID3v2 tag's bytes at the start of `b` (0 if none): its ten-byte
/// head, its size (four 7-bit bytes) and a footer when its flag says.
#[must_use]
pub fn id3v2_len(b: &[u8]) -> usize {
    match b {
        [b'I', b'D', b'3', major, _, flags, s0, s1, s2, s3, ..]
            if *major != 0xFF && (s0 | s1 | s2 | s3) & 0x80 == 0 =>
        {
            let size = (usize::from(*s0) << 21)
                | (usize::from(*s1) << 14)
                | (usize::from(*s2) << 7)
                | usize::from(*s3);
            10 + size + if flags & 0x10 != 0 { 10 } else { 0 }
        }
        _ => 0,
    }
}

/// A gapless song's edges (R763), from its first frame's Xing or Info
/// tag and LAME's extension: how many frames the song holds (if said),
/// and the encoder's priming and padding in samples (0 when no LAME tag).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Gapless {
    /// The frames after the tag's own.
    pub frames: Option<u32>,
    /// The encoder's priming before the song (samples).
    pub delay: u16,
    /// The encoder's padding after it (samples).
    pub padding: u16,
    /// Where in the frame its table of places is, if it has one: a hundred
    /// bytes, the file's place (in 256ths) at each hundredth of the time.
    pub toc: Option<usize>,
}

/// The samples a Layer III decoder runs behind its input (its filter
/// bank's 528 plus one), which LAME's delay leaves out: skipped too.
pub const DECODER_DELAY: u32 = 529;

impl Gapless {
    /// `frame` (its header `h`) read as the Xing or Info tag a LAME file
    /// (and most encoders) begins with: `None` if it is a song's frame.
    /// The tag frame itself is silence, never played.
    #[must_use]
    pub fn of(frame: &[u8], h: &Header) -> Option<Self> {
        let mono = h.mode == Mode::Mono;
        let side = match (h.version, mono) {
            (Version::Mpeg1, false) => 32,
            (Version::Mpeg1, true) | (_, false) => 17,
            (_, true) => 9,
        };
        let at = 4 + 2 * usize::from(h.crc) + side;
        let id = frame.get(at..at + 4)?;
        if id != b"Xing" && id != b"Info" {
            return None;
        }
        let be = |k: usize| {
            frame
                .get(k..k + 4)
                .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        };
        let flags = be(at + 4)?;
        let mut k = at + 8;
        let mut frames = None;
        if flags & 1 != 0 {
            frames = be(k);
            k += 4;
        }
        // the byte count, the 100-entry table, the quality
        k += 4 * usize::from(flags & 2 != 0);
        let toc = (flags & 4 != 0 && frame.len() >= k + 100).then_some(k);
        k += 100 * usize::from(flags & 4 != 0) + 4 * usize::from(flags & 8 != 0);
        // LAME's extension: its name, then the delay and padding (12 bits
        // each) 21 bytes in
        let (delay, padding) = match frame.get(k..k + 24) {
            Some(l) if l[..4].iter().all(u8::is_ascii_alphanumeric) => (
                u16::from(l[21]) << 4 | u16::from(l[22] >> 4),
                u16::from(l[22] & 0x0F) << 8 | u16::from(l[23]),
            ),
            _ => (0, 0),
        };
        Some(Self {
            frames,
            delay,
            padding,
            toc,
        })
    }

    /// The samples to skip at the song's start, and how many it holds
    /// after them (if the frame count is known), at `per` samples a frame.
    #[must_use]
    pub fn edges(&self, per: u32) -> (u32, Option<u64>) {
        let skip = u32::from(self.delay) + DECODER_DELAY;
        let total = self.frames.map(|f| {
            (u64::from(f) * u64::from(per))
                .saturating_sub(u64::from(self.delay) + u64::from(self.padding))
        });
        (skip, total)
    }
}

/// The first frame at or after `from` in `b`: its offset and header. A
/// sync is taken only when the next frame's header is where this one says
/// and agrees with it, or this frame ends exactly at `b`'s end (a file's
/// last frame, or a file of one).
#[must_use]
pub fn find_frame(b: &[u8], from: usize) -> Option<(usize, Header)> {
    let mut at = from;
    while at + 4 <= b.len() {
        let here = b.get(at..at + 4).and_then(|s| s.try_into().ok());
        if let Some(h) = here.and_then(Header::parse) {
            let next = at + h.len();
            if next == b.len() {
                return Some((at, h));
            }
            let then = b.get(next..next + 4).and_then(|s| s.try_into().ok());
            if then.and_then(Header::parse).is_some_and(|n| h.agrees(&n)) {
                return Some((at, h));
            }
        }
        at += 1;
    }
    None
}

/// Bits read most significant first.
pub struct Bits<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    /// Reading `b` from its first bit.
    #[must_use]
    pub const fn new(b: &'a [u8]) -> Self {
        Self { b, at: 0 }
    }

    /// The next `n` bits (at most 24) without reading them; past the end,
    /// zeros.
    #[must_use]
    pub fn peek(&self, n: u32) -> u32 {
        debug_assert!(n <= 24);
        if n == 0 {
            return 0;
        }
        let i = self.at / 8;
        let byte = |k: usize| u32::from(self.b.get(i + k).copied().unwrap_or(0));
        let word = byte(0) << 24 | byte(1) << 16 | byte(2) << 8 | byte(3);
        (word << (self.at % 8)) >> (32 - n)
    }

    /// `n` bits passed over.
    pub fn skip(&mut self, n: u32) {
        self.at += n as usize;
    }

    /// The next `n` bits (at most 32) as a number; past the end, zeros.
    pub fn get(&mut self, n: u32) -> u32 {
        if n > 24 {
            let high = self.get(n - 16);
            return high << 16 | self.get(16);
        }
        let v = self.peek(n);
        self.skip(n);
        v
    }

    /// Bits read so far.
    #[must_use]
    pub const fn pos(&self) -> usize {
        self.at
    }

    /// Whether every bit was there.
    #[must_use]
    pub const fn whole(&self) -> bool {
        self.at <= self.b.len() * 8
    }
}

/// One granule's one channel, as the side information gives it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Granule {
    /// Bits of scale factors and Huffman data.
    pub part2_3: u16,
    /// Pairs of big values.
    pub big_values: u16,
    /// The quantizer's step.
    pub global_gain: u8,
    /// Scale factors' lengths (MPEG-1: 4 bits; MPEG-2: 9).
    pub scalefac_compress: u16,
    /// 0 long, 1 start, 2 short, 3 stop.
    pub block_type: u8,
    /// Long blocks below, short above.
    pub mixed: bool,
    /// The big values' Huffman tables (three regions).
    pub table: [u8; 3],
    /// Short blocks' gains.
    pub subblock_gain: [u8; 3],
    /// The first region's scale factor bands, less one.
    pub region0: u8,
    /// The second region's, less one (36: to the end).
    pub region1: u8,
    /// Pre-emphasis (MPEG-1).
    pub preflag: bool,
    /// Scale factors doubled in step.
    pub scalefac_scale: bool,
    /// The count1 region's table: false A, true B.
    pub count1_b: bool,
}

/// A frame's side information.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Side {
    /// How far before this frame's main data its own begins (bytes).
    pub main_data_begin: u16,
    /// Scale factors shared with the first granule, per channel (MPEG-1),
    /// a bit per band group.
    pub scfsi: [u8; 2],
    /// The granules' channels.
    pub gr: [[Granule; 2]; 2],
}

impl Side {
    /// The side information in `b` (at least [`Header::side_len`] bytes)
    /// for `h`; `None` if short.
    #[must_use]
    pub fn parse(h: &Header, b: &[u8]) -> Option<Self> {
        let b = b.get(..h.side_len())?;
        let mut r = Bits::new(b);
        let (one, chans) = (h.version == Version::Mpeg1, h.channels());
        let mut s = Self {
            main_data_begin: r.get(if one { 9 } else { 8 }) as u16,
            ..Self::default()
        };
        r.get(match (one, chans) {
            (true, 1) => 5,
            (true, _) => 3,
            (false, 1) => 1,
            (false, _) => 2,
        });
        if one {
            for f in &mut s.scfsi[..chans] {
                *f = r.get(4) as u8;
            }
        }
        for gran in &mut s.gr[..h.granules()] {
            for g in &mut gran[..chans] {
                g.part2_3 = r.get(12) as u16;
                g.big_values = r.get(9) as u16;
                g.global_gain = r.get(8) as u8;
                g.scalefac_compress = r.get(if one { 4 } else { 9 }) as u16;
                if r.get(1) == 1 {
                    g.block_type = r.get(2) as u8;
                    g.mixed = r.get(1) == 1;
                    for t in &mut g.table[..2] {
                        *t = r.get(5) as u8;
                    }
                    for sg in &mut g.subblock_gain {
                        *sg = r.get(3) as u8;
                    }
                    // Implicit: the first region ends at band 8 (short
                    // blocks, not mixed) or 7; the second runs to the end.
                    g.region0 = if g.block_type == 2 && !g.mixed { 8 } else { 7 };
                    g.region1 = 36;
                } else {
                    for t in &mut g.table {
                        *t = r.get(5) as u8;
                    }
                    g.region0 = r.get(4) as u8;
                    g.region1 = r.get(3) as u8;
                }
                if one {
                    g.preflag = r.get(1) == 1;
                }
                g.scalefac_scale = r.get(1) == 1;
                g.count1_b = r.get(1) == 1;
            }
        }
        r.whole().then_some(s)
    }
}

/// MPEG-1's scale factor lengths by `scalefac_compress` (ISO/IEC 11172-3
/// §2.4.2.7, "slen1, slen2"): bands below the split, and above.
const SLEN: [(u8, u8); 16] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (3, 0),
    (1, 1),
    (1, 2),
    (1, 3),
    (2, 1),
    (2, 2),
    (2, 3),
    (3, 1),
    (3, 2),
    (3, 3),
    (4, 2),
    (4, 3),
];

/// One granule's one channel's scale factors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scales {
    /// Long blocks' 21 bands (the 22nd has none: zero).
    pub long: [u8; 22],
    /// Short blocks' 12 bands by window (the 13th has none: zero).
    pub short: [[u8; 3]; 13],
    /// MPEG-2: pre-emphasis, set by the scale factors' own coding (MPEG-1
    /// keeps it in the side information).
    pub preflag: bool,
    /// MPEG-2's intensity stereo (the right channel): the scale's step bit.
    pub intensity_scale: u8,
    /// MPEG-2: each part's bits a value and its count of values, so
    /// intensity stereo can tell a part's largest value ("illegal
    /// position": the bands stay stereo).
    pub parts: [(u8, u8); 4],
}

/// MPEG-2's scale factor parts' counts of values (ISO/IEC 13818-3
/// §2.4.3.2, "nr_of_sfb_block"), by the coding's row, then long, short
/// and mixed blocks.
const NR_OF_SFB: [[[u8; 4]; 3]; 6] = [
    [[6, 5, 5, 5], [9, 9, 9, 9], [6, 9, 9, 9]],
    [[6, 5, 7, 3], [9, 9, 12, 6], [6, 9, 12, 6]],
    [[11, 10, 0, 0], [18, 18, 0, 0], [15, 18, 0, 0]],
    [[7, 7, 7, 0], [12, 12, 12, 0], [6, 15, 12, 0]],
    [[6, 6, 6, 3], [12, 9, 9, 6], [6, 12, 9, 6]],
    [[8, 8, 5, 0], [15, 12, 9, 0], [6, 18, 9, 0]],
];

impl Scales {
    /// MPEG-1's scale factors for granule `gr` from `r`, `first` being
    /// granule 0's (reused where `scfsi`'s bit says, in granule 1, for
    /// blocks not short). The bits read are part 2 of `part2_3`.
    pub fn read_mpeg1(g: &Granule, gr: usize, scfsi: u8, first: &Self, r: &mut Bits) -> Self {
        let (s1, s2) = SLEN[usize::from(g.scalefac_compress & 15)];
        let (s1, s2) = (u32::from(s1), u32::from(s2));
        let mut out = Self::default();
        if g.block_type == 2 {
            let from = if g.mixed {
                for band in &mut out.long[..8] {
                    *band = r.get(s1) as u8;
                }
                3
            } else {
                0
            };
            for (band, sf) in out.short.iter_mut().enumerate().take(12).skip(from) {
                let n = if band < 6 { s1 } else { s2 };
                for w in sf {
                    *w = r.get(n) as u8;
                }
            }
            return out;
        }
        // the four groups' bands, and their scfsi bits (group 0: bit 3)
        const GROUPS: [(usize, usize); 4] = [(0, 6), (6, 11), (11, 16), (16, 21)];
        for (k, &(lo, hi)) in GROUPS.iter().enumerate() {
            let n = if k < 2 { s1 } else { s2 };
            let reuse = gr == 1 && scfsi >> (3 - k) & 1 == 1;
            for band in lo..hi {
                out.long[band] = if reuse {
                    first.long[band]
                } else {
                    r.get(n) as u8
                };
            }
        }
        out
    }

    /// MPEG-2's (and 2.5's) scale factors from `r`; `intensity_right` for
    /// the right channel of a frame whose intensity stereo is on, which
    /// codes them its own way.
    pub fn read_mpeg2(g: &Granule, intensity_right: bool, r: &mut Bits) -> Self {
        let sfc = u32::from(g.scalefac_compress);
        let mut out = Self::default();
        let (row, slen) = if intensity_right {
            out.intensity_scale = (sfc & 1) as u8;
            let i = sfc >> 1;
            if i < 180 {
                (3, [i / 36, i % 36 / 6, i % 6, 0])
            } else if i < 244 {
                let i = i - 180;
                (4, [i >> 4 & 3, i >> 2 & 3, i & 3, 0])
            } else {
                let i = i - 244;
                (5, [i / 3, i % 3, 0, 0])
            }
        } else if sfc < 400 {
            (0, [(sfc >> 4) / 5, (sfc >> 4) % 5, sfc >> 2 & 3, sfc & 3])
        } else if sfc < 500 {
            let c = sfc - 400;
            (1, [(c >> 2) / 5, (c >> 2) % 5, c & 3, 0])
        } else {
            out.preflag = true;
            let c = sfc - 500;
            (2, [c / 3, c % 3, 0, 0])
        };
        let block = match (g.block_type, g.mixed) {
            (2, false) => 1,
            (2, true) => 2,
            _ => 0,
        };
        // the values in order: long bands, or (band, window) pairs; a
        // mixed block's first six are long bands 0..6, then short from 3
        let mut k = 0usize;
        for (part, (&n, &bits)) in NR_OF_SFB[row][block].iter().zip(&slen).enumerate() {
            out.parts[part] = (bits as u8, n);
            for _ in 0..n {
                let v = r.get(bits) as u8;
                match block {
                    0 => out.long[k] = v,
                    1 => out.short[k / 3][k % 3] = v,
                    _ if k < 6 => out.long[k] = v,
                    _ => out.short[3 + (k - 6) / 3][(k - 6) % 3] = v,
                }
                k += 1;
            }
        }
        out
    }
}

/// A big-values table's lookup and its linbits (16 to 23 share one
/// table, as 24 to 31 do; 4 and 14 are unused).
fn pair_table(t: u8) -> Option<(&'static huffman_tables::Table, u32)> {
    use huffman_tables as h;
    Some(match t {
        1 => (&h::T1, 0),
        2 => (&h::T2, 0),
        3 => (&h::T3, 0),
        5 => (&h::T5, 0),
        6 => (&h::T6, 0),
        7 => (&h::T7, 0),
        8 => (&h::T8, 0),
        9 => (&h::T9, 0),
        10 => (&h::T10, 0),
        11 => (&h::T11, 0),
        12 => (&h::T12, 0),
        13 => (&h::T13, 0),
        15 => (&h::T15, 0),
        16..=23 => (&h::T16, [1, 2, 3, 4, 6, 8, 10, 13][usize::from(t - 16)]),
        24..=31 => (&h::T24, [4, 5, 6, 7, 8, 9, 11, 13][usize::from(t - 24)]),
        _ => return None,
    })
}

/// One code word looked up: one read for most, two for the long ones.
fn lookup(table: &huffman_tables::Table, r: &mut Bits) -> u8 {
    let (mut width, entries) = *table;
    let mut base = 0usize;
    loop {
        let e = entries
            .get(base + r.peek(width) as usize)
            .copied()
            .unwrap_or(0);
        if e & 0x8000 == 0 {
            r.skip(u32::from(e >> 8 & 15));
            return e as u8;
        }
        r.skip(width);
        width = u32::from(e >> 11 & 15);
        base = usize::from(e & 0x7FF);
    }
}

/// One pair of the big values from table `t`: its linbits and signs
/// read; table 0 is zeros; `None` for the unused tables 4 and 14.
pub fn pair(t: u8, r: &mut Bits) -> Option<(i32, i32)> {
    if t == 0 {
        return Some((0, 0));
    }
    let (table, linbits) = pair_table(t)?;
    let v = lookup(table, r);
    let mut one = |mut n: i32| {
        if linbits > 0 && n == 15 {
            n += r.get(linbits) as i32;
        }
        if n != 0 && r.get(1) == 1 {
            n = -n;
        }
        n
    };
    let x = one(i32::from(v >> 4));
    let y = one(i32::from(v & 15));
    Some((x, y))
}

/// One quadruple of the count1 region (v, w, x, y), table A or B, signs
/// read.
pub fn quad(b: bool, r: &mut Bits) -> [i32; 4] {
    let v = lookup(
        if b {
            &huffman_tables::T33
        } else {
            &huffman_tables::T32
        },
        r,
    );
    let mut out = [0; 4];
    for (k, o) in out.iter_mut().enumerate() {
        if v >> (3 - k) & 1 == 1 {
            *o = if r.get(1) == 1 { -1 } else { 1 };
        }
    }
    out
}

/// One granule's one channel's spectrum read from its Huffman data: the
/// big values by their three regions' tables, then quadruples until
/// part 2/3 ends at bit `end` (a quadruple running past it is dropped,
/// as the standard says). Returns how many lines may be nonzero; the rest
/// are zero. `None` if the data names an unused table.
pub fn spectrum(
    h: &Header,
    g: &Granule,
    r: &mut Bits,
    end: usize,
    out: &mut [i32; 576],
) -> Option<usize> {
    let (long, short) = &huffman_tables::BANDS[h.rate_index()];
    let edge = |band: usize| usize::from(long[band.min(22)]);
    let (r1, r2) = if g.block_type != 0 {
        // window switching: pure short blocks' first region is three short
        // bands of three windows; the others' eight long bands; no third
        if g.block_type == 2 && !g.mixed {
            (usize::from(short[3]) * 3, 576)
        } else {
            (edge(8), 576)
        }
    } else {
        let r0 = usize::from(g.region0);
        (edge(r0 + 1), edge(r0 + usize::from(g.region1) + 2))
    };
    let big = (usize::from(g.big_values) * 2).min(576);
    let mut i = 0;
    while i < big {
        let t = g.table[if i < r1 {
            0
        } else if i < r2 {
            1
        } else {
            2
        }];
        let (x, y) = pair(t, r)?;
        out[i] = x;
        out[i + 1] = y;
        i += 2;
    }
    while i + 4 <= 576 && r.pos() < end {
        let q = quad(g.count1_b, r);
        if r.pos() > end {
            break;
        }
        out[i..i + 4].copy_from_slice(&q);
        i += 4;
    }
    out[i..].fill(0);
    // the bits left (stuffing) are passed over
    if r.pos() < end {
        r.skip((end - r.pos()) as u32);
    }
    Some(i)
}

/// The decoded spectrum's fixed point: 28 fraction bits (full scale 1.0
/// is `1 << 28`; room for the stereo and transform sums above it).
pub const FRAC: u32 = 28;

/// The largest integer whose `k`th power is at most `x` (exact, so the
/// tables below are correctly rounded down, built by the compiler).
const fn root(x: u128, k: u32) -> u128 {
    let (mut lo, mut hi) = (0u128, 1u128 << (128 / k));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        // mid^k <= x, without overflow
        let mut p = 1u128;
        let mut i = 0;
        let mut over = false;
        while i < k {
            if p > x / mid {
                over = true;
                break;
            }
            p *= mid;
            i += 1;
        }
        if over || p > x {
            hi = mid - 1;
        } else {
            lo = mid;
        }
    }
    lo
}

/// n^(4/3) with 17 fraction bits for n up to 1026: the codecs' shared
/// curve (`rp_mdct::POW43`). Larger values (linbits' up to 8206)
/// interpolate n / 8, where the curve is straight enough for 18 bits.
use rp_mdct::{POW43, POW43_FRAC};

/// 2^(k/4) for k 0 to 3, 30 fraction bits: the fourth root of 2^(k + 120).
static QUARTER: [u32; 4] = {
    let mut t = [0u32; 4];
    let mut k = 0;
    while k < 4 {
        t[k] = root(1u128 << (k + 120), 4) as u32;
        k += 1;
    }
    t
};

/// Pre-emphasis's added scale factors by long band (ISO/IEC 11172-3
/// table B.6; pdmp3's copy agrees).
const PRETAB: [u8; 22] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0,
];

/// |n|^(4/3) with [`POW43_FRAC`] fraction bits, as a value and a power
/// of two to scale it by (so it fits 31 bits).
fn pow43(n: u32) -> (u64, i32) {
    match n {
        0..=1026 => (u64::from(POW43[n as usize]), 0),
        _ => {
            // (n / 8)^(4/3) * 2^4, between the table's two neighbours
            let (i, f) = ((n >> 3) as usize, u64::from(n & 7));
            let (a, b) = (u64::from(POW43[i]), u64::from(POW43[(i + 1).min(1026)]));
            ((a * (8 - f) + b * f + 4) >> 3, 4)
        }
    }
}

/// One line requantized: sign(n) * |n|^(4/3) * 2^(q / 4), in [`FRAC`]
/// fixed point, saturating.
fn line(n: i32, q: i32) -> i32 {
    if n == 0 {
        return 0;
    }
    // |n|^(4/3) (17 bits) * 2^((q & 3) / 4) (30 bits): 47 fraction bits;
    // then 2^(q >> 2) as a shift to 28
    let (p, up) = pow43(n.unsigned_abs());
    let m = p * u64::from(QUARTER[(q & 3) as usize]);
    let shift = (q >> 2) + up - (POW43_FRAC + 30 - FRAC) as i32;
    let v = if shift >= 0 {
        if shift >= 32 || m > (i32::MAX as u64) >> shift {
            i32::MAX as u64
        } else {
            m << shift
        }
    } else if shift <= -64 {
        0
    } else {
        // rounded to nearest
        let s = (-shift) as u32;
        (m + (1 << (s - 1))) >> s
    };
    let v = v.min(i32::MAX as u64) as i32;
    if n < 0 { -v } else { v }
}

/// A granule's one channel requantized in place, the lines in the
/// bitstream's order (short blocks: by band, then window); `nonzero` from
/// [`spectrum`]. Exponents in quarter steps: the global gain less 210,
/// less 8 for each short window's subblock gain, less 2 or 4 (scale
/// factor scale) for each scale factor step, pre-emphasis added in long
/// bands.
pub fn requantize(h: &Header, g: &Granule, sf: &Scales, xr: &mut [i32; 576], nonzero: usize) {
    let (long, short) = &huffman_tables::BANDS[h.rate_index()];
    let gain = i32::from(g.global_gain) - 210;
    let step = if g.scalefac_scale { 4 } else { 2 };
    let pre = g.preflag || sf.preflag;
    let long_q = |b: usize| {
        let pt = if pre { i32::from(PRETAB[b]) } else { 0 };
        gain - step * (i32::from(sf.long[b]) + pt)
    };
    let mut i = 0;
    if g.block_type != 2 || g.mixed {
        // long bands (all of them, or a mixed block's below line 36)
        let top = if g.block_type == 2 { 36 } else { 576 };
        let mut b = 0;
        while i < nonzero.min(top) {
            let end = usize::from(long[b + 1]).min(top);
            let q = long_q(b);
            while i < end.min(nonzero) {
                xr[i] = line(xr[i], q);
                i += 1;
            }
            b += 1;
        }
        if g.block_type != 2 {
            return;
        }
        i = i.max(36);
    }
    // short bands: from band 3 in a mixed block, else from 0
    let mut b = if g.mixed { 3 } else { 0 };
    while i < nonzero && b < 13 {
        let width = usize::from(short[b + 1] - short[b]);
        for w in 0..3 {
            let q = gain - 8 * i32::from(g.subblock_gain[w]) - step * i32::from(sf.short[b][w]);
            for _ in 0..width {
                if i < nonzero {
                    xr[i] = line(xr[i], q);
                }
                i += 1;
            }
        }
        b += 1;
    }
}

/// An i64 back into i32, saturating.
fn sat(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN + 1), i64::from(i32::MAX)) as i32
}

/// 2^31 / sqrt(2), built by the compiler (an exact integer root).
const HALF_ROOT2: i64 = root(1 << 61, 2) as i64;

/// Middle/side stereo undone on lines `0..upto`: left (M + S) / sqrt(2),
/// right (M - S) / sqrt(2).
pub fn ms_stereo(l: &mut [i32; 576], r: &mut [i32; 576], upto: usize) {
    for (a, b) in l.iter_mut().zip(r.iter_mut()).take(upto) {
        let (m, s) = (i64::from(*a), i64::from(*b));
        *a = sat(((m + s) * HALF_ROOT2 + (1 << 30)) >> 31);
        *b = sat(((m - s) * HALF_ROOT2 + (1 << 30)) >> 31);
    }
}

/// Short blocks' lines from the bitstream's order (band, window,
/// frequency) to the transform's (frequency, then window), so each
/// subband's 18 lines hold its three windows' six interleaved.
pub fn reorder(h: &Header, g: &Granule, xr: &mut [i32; 576]) {
    if g.block_type != 2 {
        return;
    }
    let short = &huffman_tables::BANDS[h.rate_index()].1;
    let first = if g.mixed { 3 } else { 0 };
    // a band at a time (the widest, 48 kHz's last, is 3 x 66 lines), so
    // the stack holds 792 bytes, not a whole granule
    let mut tmp = [0i32; 3 * 66];
    for b in first..13 {
        let (lo, w) = (usize::from(short[b]), usize::from(short[b + 1] - short[b]));
        let band = &mut xr[3 * lo..3 * (lo + w)];
        for win in 0..3 {
            for j in 0..w {
                tmp[3 * j + win] = band[win * w + j];
            }
        }
        band.copy_from_slice(&tmp[..3 * w]);
    }
}

/// The alias reduction's butterflies across subband edges (long blocks:
/// all 31; a mixed block's: the first; pure short blocks: none).
pub fn alias(g: &Granule, xr: &mut [i32; 576]) {
    let edges = match (g.block_type, g.mixed) {
        (2, false) => 0,
        (2, true) => 1,
        _ => 31,
    };
    for sb in 1..=edges {
        let at = 18 * sb;
        for i in 0..8 {
            let (a, b) = (i64::from(xr[at - 1 - i]), i64::from(xr[at + i]));
            let (cs, ca) = (
                i64::from(dsp_tables::ALIAS_CS[i]),
                i64::from(dsp_tables::ALIAS_CA[i]),
            );
            xr[at - 1 - i] = sat((a * cs - b * ca) >> 31);
            xr[at + i] = sat((b * cs + a * ca) >> 31);
        }
    }
}

/// A Q28 value times a Q30 coefficient, kept with 18 extra bits (the
/// sums below take 18 terms at most without overflow).
fn mul30(x: i32, c: i32) -> i64 {
    (i64::from(x) * i64::from(c)) >> 12
}

/// The IMDCT's cosines in Q28, made by the compiler from the generated
/// Q30 ones (rounded): a whole sum of products then fits in 64 bits for
/// any i32 input (the largest row's absolute sum, 11.76, times 2^31 times
/// 2^28 is 2^62.6), so each term is one multiply-accumulate (the XScale's
/// SMLAL) with no shift of its own.
const fn q28<const N: usize, const M: usize>(t: &[[i32; N]; M]) -> [[i32; N]; M] {
    let mut out = [[0; N]; M];
    let mut i = 0;
    while i < M {
        let mut k = 0;
        while k < N {
            out[i][k] = (t[i][k] + 2) >> 2;
            k += 1;
        }
        i += 1;
    }
    out
}
static IMDCT_LONG28: [[i32; 18]; 36] = q28(&dsp_tables::IMDCT_LONG);
static IMDCT_SHORT28: [[i32; 6]; 12] = q28(&dsp_tables::IMDCT_SHORT);

/// The IMDCT, windowed by block type, overlapped with the granule before
/// (`overlap`, kept per channel), and every odd subband's odd samples
/// negated (the frequency inversion): `xr` becomes 18 time samples for
/// each of the 32 subbands, subband by subband.
pub fn hybrid(g: &Granule, xr: &mut [i32; 576], overlap: &mut [i32; 576], nonzero: usize) {
    use dsp_tables::WINDOW;
    // subbands above the last nonzero line transform to nothing: only the
    // overlap moves (most music leaves the top third silent); the alias
    // butterflies reach 8 lines into the subband above, so it stays live
    let live = (nonzero.div_ceil(18) + 1).min(32);
    for sb in 0..32 {
        let x: [i32; 18] = xr[sb * 18..sb * 18 + 18].try_into().unwrap_or([0; 18]);
        if sb >= live {
            let keep = &mut overlap[sb * 18..sb * 18 + 18];
            for (i, k) in keep.iter_mut().enumerate() {
                let v = if sb & 1 == 1 && i & 1 == 1 {
                    k.saturating_neg()
                } else {
                    *k
                };
                xr[sb * 18 + i] = v;
                *k = 0;
            }
            continue;
        }
        let bt = if g.mixed && sb < 2 {
            0
        } else {
            usize::from(g.block_type & 3)
        };
        let mut raw = [0i32; 36];
        // Half the sums: the IMDCT's outputs mirror in pairs (output
        // 17 - i is minus output i, 35 - i is output 18 + i; the short
        // one's 5 - i and 11 - i the same), so each sum serves two
        // outputs. The mirror's sum is the negated one, where the direct
        // sum's per-term rounding could differ in a Q28 value's last bit.
        // Q28 x Q28 sums back to Q28, then the window (Q30)
        let win = |s: i64, w: i32| sat(mul30(sat((s + (1 << 27)) >> 28), w) >> 18);
        if bt == 2 {
            for w in 0..3 {
                let at = 6 + 6 * w;
                for (i, j) in [(0, 5), (1, 4), (2, 3), (6, 11), (7, 10), (8, 9)] {
                    let s: i64 = IMDCT_SHORT28[i]
                        .iter()
                        .enumerate()
                        .map(|(k, &c)| i64::from(x[3 * k + w]) * i64::from(c))
                        .sum();
                    let m = if i < 6 { -s } else { s };
                    // the three windows overlap: saturated, not wrapped (a
                    // full-scale test found the wrap, a click for a clip)
                    raw[at + i] = raw[at + i].saturating_add(win(s, WINDOW[2][i]));
                    raw[at + j] = raw[at + j].saturating_add(win(m, WINDOW[2][j]));
                }
            }
        } else {
            let wb = &WINDOW[bt];
            for i in (0..9).chain(18..27) {
                let s: i64 = IMDCT_LONG28[i]
                    .iter()
                    .zip(&x)
                    .map(|(&c, &v)| i64::from(v) * i64::from(c))
                    .sum();
                let (j, m) = if i < 9 { (17 - i, -s) } else { (53 - i, s) };
                raw[i] = win(s, wb[i]);
                raw[j] = win(m, wb[j]);
            }
        }
        let keep = &mut overlap[sb * 18..sb * 18 + 18];
        for i in 0..18 {
            let mut v = raw[i].saturating_add(keep[i]);
            if sb & 1 == 1 && i & 1 == 1 {
                // saturated: i32::MIN has no positive twin
                v = v.saturating_neg();
            }
            xr[sb * 18 + i] = v;
            keep[i] = raw[18 + i];
        }
    }
}

/// A butterfly's difference times its Q27 coefficient, rounded: one
/// 32 x 32 -> 64 multiply (the XScale's SMULL) and a shift.
fn mulq27(d: i32, c: i32) -> i32 {
    ((i64::from(d) * i64::from(c) + (1 << 26)) >> 27) as i32
}

/// Lee's fast DCT-II, in place and in 32 bits, one function per size so
/// every array's length is known (no bounds checks, no slices): x[n]
/// becomes the sum over k of x[k] cos(pi n (2k + 1) / 2N). About 80
/// multiplies for 32 points, against 1,024 for the sum as written. Every
/// value inside stays within 50.7 times the largest input (the bound
/// worked from each value's exact linear form, its coefficients' absolute
/// sum, 2026-12-12), so Q23 inputs clamped to 4.0 (12 dB over full scale)
/// never overflow: 2^25 x 50.7 < 2^31. In 64 bits with recursion
/// over slices it took 23.6 us a time slot on the X51v (65 of a second's
/// 147 ms); the arithmetic is the same, its width halved.
macro_rules! lee {
    ($name:ident, $n:literal, $h:literal, $half:ident) => {
        fn $name(x: &mut [i32; $n]) {
            let c = &dsp_tables::DCT_INV[32 - $n..32 - $h];
            let (mut a, mut b) = ([0i32; $h], [0i32; $h]);
            for k in 0..$h {
                let (p, q) = (x[k], x[$n - 1 - k]);
                a[k] = p + q;
                b[k] = mulq27(p - q, c[k]);
            }
            $half(&mut a);
            $half(&mut b);
            for m in 0..$h {
                x[2 * m] = a[m];
                x[2 * m + 1] = b[m] + if m + 1 < $h { b[m + 1] } else { 0 };
            }
        }
    };
}

fn dct1(_: &mut [i32; 1]) {}
lee!(dct2, 2, 1, dct1);
lee!(dct4, 4, 2, dct2);
lee!(dct8, 8, 4, dct4);
lee!(dct16, 16, 8, dct8);
lee!(dct32, 32, 16, dct16);

/// The synthesis's V vector's 64 from a time slot's 32 subband samples
/// (Q28 in, Q23 out: the DCT's headroom): V[i] is the DCT's term 16 + i,
/// the rest by its symmetries (term 32 is zero; term 64 - n is -term n;
/// term n + 64 is -term n).
fn matrix(s: &[i32; 32], v: &mut [i32; 64]) {
    let mut c = [0i32; 32];
    for (o, &x) in c.iter_mut().zip(s) {
        // clamped to 4.0 (only audio clipped beyond hope gets there) and
        // rounded, not floored (a floor's bias adds up to 32 units over
        // the sums). Against the 64-bit transform: 0.06-0.12 of a 16-bit
        // step RMS from FFmpeg, not 0.04-0.11 (ISO 11172-4's full accuracy
        // is under 0.289), at most 1 step either way
        let x = x.clamp(-(1 << 30), 1 << 30);
        *o = (x >> 5) + ((x >> 4) & 1);
    }
    dct32(&mut c);
    let term = |n: usize| -> i32 {
        match n {
            0..=31 => c[n],
            32 => 0,
            33..=63 => -c[64 - n],
            _ => -c[n - 64],
        }
    };
    for (i, o) in v.iter_mut().enumerate() {
        *o = term(16 + i);
    }
}

/// The synthesis's matrix alone, a time slot's 32 subband samples to V's
/// 64 (the device benchmark times it apart from the window).
#[doc(hidden)]
pub fn matrix_alone(s: &[i32; 32], v: &mut [i32; 64]) {
    matrix(s, v);
}

/// One channel's polyphase synthesis state: the standard's V vector as a
/// ring (a new 64 enter at each time slot, nothing moved).
pub struct Synth {
    v: [i32; 1024],
    at: usize,
}

impl Default for Synth {
    fn default() -> Self {
        Self::new()
    }
}

impl Synth {
    /// Silent.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            v: [0; 1024],
            at: 0,
        }
    }

    /// The 576 samples of a granule's channel (subband-major, from
    /// [`hybrid`]) made into 576 PCM samples, 16 bits.
    pub fn granule(&mut self, x: &[i32; 576], pcm: &mut [i16]) {
        for ss in 0..18 {
            // the newest 64 enter in front
            self.at = (self.at + 1024 - 64) & 1023;
            let mut s = [0i32; 32];
            for (k, o) in s.iter_mut().enumerate() {
                *o = x[k * 18 + ss];
            }
            let mut v = [0i32; 64];
            matrix(&s, &mut v);
            for (i, &n) in v.iter().enumerate() {
                self.v[(self.at + i) & 1023] = n;
            }
            // U from V (the standard's 128-step walk), windowed by D,
            // summed down to 32 samples
            for j in 0..32 {
                let mut sum = 0i64;
                for i in 0..8 {
                    let u0 = self.v[(self.at + 128 * i + j) & 1023];
                    let u1 = self.v[(self.at + 128 * i + j + 96) & 1023];
                    sum += i64::from(u0) * i64::from(dsp_tables::WINDOW_D[64 * i + j]);
                    sum += i64::from(u1) * i64::from(dsp_tables::WINDOW_D[64 * i + j + 32]);
                }
                // Q23 * Q16 = Q39; full scale 1.0 is 32768
                let out = (sum + (1 << 23)) >> 24;
                if let Some(p) = pcm.get_mut(32 * ss + j) {
                    *p = out.clamp(-32768, 32767) as i16;
                }
            }
        }
    }
}

/// A whole stream's decoder: the reservoir, each channel's spectrum,
/// overlap and synthesis. About 19 KiB, kept by its owner (a static or the
/// player's state), so no stack frame holds a granule (the stack rule: no
/// frame of 4 KiB).
pub struct Decoder {
    reservoir: Reservoir,
    xr: [[i32; 576]; 2],
    overlap: [[i32; 576]; 2],
    synth: [Synth; 2],
    clock: Option<fn() -> u32>,
    spent: [u32; STAGES],
    /// The last frame's loudness in each of the 32 subbands (the sum of
    /// its samples' sizes after the IMDCT, every channel and granule): the
    /// Music page's meters, made with no FFT from numbers the decoder had
    /// anyway (R708).
    bands: [u32; 32],
}

/// The meters' bars over the 32 subbands: each bar's first subband, the
/// last bar ending at 32. Subbands are equal slices of the spectrum (689 Hz
/// each at 44.1 kHz) and music's sound is mostly low, so the bars widen
/// upward, about an octave each, as an ear hears them.
pub const BARS: [usize; 9] = [0, 1, 2, 3, 4, 6, 9, 14, 32];

/// Each bar's lift in 3 dB steps: music's spectrum falls toward the
/// treble, so the higher bars are lifted up to 21 dB to move as much.
const LIFT: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
/// The meters' foot in 3 dB steps: a full-scale tone's subband reads 42
/// (21 bits), so 15 steps span the top 45 dB and the bench's noise floor
/// (~3,000: -51 dB) reads 0.
const FLOOR: u32 = 42 - 15;

/// Eight meter bars from 32 equal subbands' loudness (each the sum of its
/// samples' sizes, a full-scale tone's reading about 2^21): MP3's own, and
/// any codec's that gives the same (R758: AAC's spectrum).
#[must_use]
pub fn meters_of(bands: &[u32; 32]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (k, o) in out.iter_mut().enumerate() {
        let (a, b) = (BARS[k], BARS[k + 1]);
        let sum: u32 = bands[a..b].iter().fold(0, |s, &v| s.saturating_add(v));
        // the bar's mean over its subbands, its bits as the level
        let mean = sum / (b - a) as u32;
        let bits = 32 - mean.leading_zeros();
        // half steps of the bit length (3 dB): the bit under the top
        let half = bits >= 2 && mean >> (bits - 2) & 1 == 1;
        let steps = 2 * bits + u32::from(half);
        *o = (steps + LIFT[k]).saturating_sub(FLOOR).min(15) as u8;
    }
    out
}

/// The stages [`Decoder::spent`] times: scale factors and the spectrum's
/// Huffman reading; requantization; stereo, reorder and alias reduction;
/// the IMDCT with its windows and overlap; the polyphase synthesis.
pub const STAGES: usize = 5;

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

/// What a frame made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    /// Samples a channel.
    pub samples: usize,
    /// Channels.
    pub channels: usize,
    /// The frame's sample rate.
    pub rate: u32,
}

impl Decoder {
    /// A stream's start.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            reservoir: Reservoir::new(),
            xr: [[0; 576]; 2],
            overlap: [[0; 576]; 2],
            synth: [Synth::new(), Synth::new()],
            clock: None,
            spent: [0; STAGES],
            bands: [0; 32],
        }
    }

    /// [`new`](Self:new) made straight into `m` (22 KB: made whole first it
    /// would be on the stack, which the X51v's is too small for).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Decoder {
            reservoir: Reservoir::new(),
            xr: @each [0; 576],
            overlap: @each [0; 576],
            synth: @each Synth::new(),
            clock: None,
            spent: [0; STAGES],
            bands: [0; 32],
        })
    }

    /// A clock (any counter that rises) to time the stages by, or `None`:
    /// the device's profile of where a second of sound goes. Each stage's
    /// count starts again from 0.
    pub fn time_with(&mut self, clock: Option<fn() -> u32>) {
        self.clock = clock;
        self.spent = [0; STAGES];
    }

    /// Each stage's clock counts since [`time_with`](Self:time_with), in
    /// [`STAGES`]' order.
    #[must_use]
    pub const fn spent(&self) -> [u32; STAGES] {
        self.spent
    }

    /// The last frame's meters: [`BARS`]' eight bars, each 0 (silent) to
    /// 15 (a full-scale tone), on a log scale (3 dB a step, as a hi-fi's
    /// level meter), the higher bars lifted for music's falling spectrum.
    /// Integers only: the level is the mean's bit length and its next bit.
    #[must_use]
    pub fn meters(&self) -> [u8; 8] {
        meters_of(&self.bands)
    }

    /// The last frame's raw subband loudnesses (for fitting the meters).
    #[must_use]
    pub const fn bands(&self) -> [u32; 32] {
        self.bands
    }

    /// Back to a stream's start (a seek, or a new song).
    pub fn reset(&mut self) {
        self.reservoir = Reservoir::new();
        self.overlap = [[0; 576]; 2];
        self.synth = [Synth::new(), Synth::new()];
    }

    /// One frame (header to its end, `frame.len()` its length) decoded to
    /// PCM, a channel each; `None` when it can't be (the stream joined
    /// mid-way: its first frames' data is behind them; or bad data).
    /// Intensity stereo is not yet undone (LAME never writes it): such a
    /// frame's right channel above its bound comes out silent.
    pub fn frame(&mut self, frame: &[u8], pcm: &mut [[i16; 1152]; 2]) -> Option<Made> {
        let h = Header::parse(frame.get(..4)?.try_into().ok()?)?;
        let side = Side::parse(&h, frame.get(h.side_at()..)?)?;
        let data = frame.get(h.side_at() + h.side_len()..h.len().min(frame.len()))?;
        let Self {
            reservoir,
            xr,
            overlap,
            synth,
            clock,
            spent,
            bands,
        } = self;
        *bands = [0; 32];
        // the clock read at each stage's end, its time added to the stage
        let clock = *clock;
        let mut was = clock.map_or(0, |c| c());
        let mut mark = |stage: usize| {
            if let Some(c) = clock {
                let now = c();
                spent[stage] = spent[stage].wrapping_add(now.wrapping_sub(was));
                was = now;
            }
        };
        let main = reservoir.frame(usize::from(side.main_data_begin), data)?;
        let mut r = Bits::new(main);
        let chans = h.channels();
        let mut first = [Scales::default(); 2];
        for gr in 0..h.granules() {
            let mut nonzero = [0usize; 2];
            for ch in 0..chans {
                let g = &side.gr[gr][ch];
                let start = r.pos();
                let sf = if h.version == Version::Mpeg1 {
                    Scales::read_mpeg1(g, gr, side.scfsi[ch], &first[ch], &mut r)
                } else {
                    Scales::read_mpeg2(
                        g,
                        ch == 1 && h.mode == Mode::Joint && h.mode_ext & 1 == 1,
                        &mut r,
                    )
                };
                let end = start + usize::from(g.part2_3);
                nonzero[ch] = spectrum(&h, g, &mut r, end, &mut xr[ch])?;
                mark(0);
                requantize(&h, g, &sf, &mut xr[ch], nonzero[ch]);
                mark(1);
                if gr == 0 {
                    first[ch] = sf;
                }
            }
            if h.mode == Mode::Joint && h.mode_ext & 2 != 0 {
                let [l, rr] = xr;
                ms_stereo(l, rr, nonzero[0].max(nonzero[1]));
            }
            for ch in 0..chans {
                let g = &side.gr[gr][ch];
                reorder(&h, g, &mut xr[ch]);
                alias(g, &mut xr[ch]);
                mark(2);
                // a short block's reorder can move lines up to its band's
                // top; middle/side can light the quieter channel's lines
                let live = if g.block_type == 2 {
                    576
                } else {
                    nonzero[0].max(nonzero[1])
                };
                hybrid(g, &mut xr[ch], &mut overlap[ch], live);
                // the meters' loudness, subband by subband (18 samples each)
                for (b, sb) in bands.iter_mut().zip(xr[ch].as_chunks::<18>().0) {
                    let sum = sb
                        .iter()
                        .fold(0u32, |a, &v| a.saturating_add(v.unsigned_abs() >> 12));
                    *b = b.saturating_add(sum);
                }
                mark(3);
                synth[ch].granule(&xr[ch], &mut pcm[ch][gr * 576..]);
                mark(4);
            }
        }
        Some(Made {
            samples: h.samples(),
            channels: chans,
            rate: h.rate,
        })
    }
}

/// A second of stereo at 128 kbit/s made by LAME from our own test
/// signal (`lib/mp3/data`), and its PCM's FNV-1a hash: the device
/// benchmark's check (an integer decoder gives the X51v the PC's bits).
pub mod vector {
    /// The file.
    pub static BENCH: &[u8] = include_bytes!("../data/bench-128k.mp3");
    /// Its PCM's hash (left and right samples in turn, little-endian).
    pub const BENCH_FNV: u32 = 0xB948_65CA;

    /// `bytes` decoded whole by `d` (from its start): the PCM's FNV-1a hash
    /// and the frames decoded.
    pub fn decode_hash(
        d: &mut super::Decoder,
        pcm: &mut [[i16; 1152]; 2],
        bytes: &[u8],
    ) -> (u32, u32) {
        d.reset();
        let (mut hash, mut frames) = (0x811C_9DC5u32, 0);
        let mut at = super::id3v2_len(bytes);
        while let Some((start, h)) = super::find_frame(bytes, at) {
            let end = (start + h.len()).min(bytes.len());
            if let Some(m) = d.frame(&bytes[start..end], pcm) {
                let right = if m.channels == 1 { 0 } else { 1 };
                for i in 0..m.samples {
                    for v in [pcm[0][i], pcm[right][i]] {
                        for b in v.to_le_bytes() {
                            hash = (hash ^ u32::from(b)).wrapping_mul(0x0100_0193);
                        }
                    }
                }
                frames += 1;
            }
            at = end;
        }
        (hash, frames)
    }
}

/// The bit reservoir: the main data of the frames before, so a frame
/// whose data begins in an earlier frame's (`main_data_begin`) is joined
/// whole. 511 bytes back at most (MPEG-1's nine bits).
pub struct Reservoir {
    buf: [u8; RESERVOIR],
    len: usize,
}

/// The reservoir's room: 511 bytes back and the largest frame's own main
/// data (1,441 bytes at 320 kbit/s, 32 kHz, padded).
const RESERVOIR: usize = 2048;
/// How far back a frame may begin.
const BACK: usize = 511;

impl Default for Reservoir {
    fn default() -> Self {
        Self::new()
    }
}

impl Reservoir {
    /// Empty (a stream's start, or after a seek).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buf: [0; RESERVOIR],
            len: 0,
        }
    }

    /// This frame's main data bytes `data` (the frame after its side
    /// information) added; the frame's own main data, `begin` bytes back,
    /// if the reservoir holds that much (a stream joined mid-way: `None`
    /// for its first frames, which are skipped).
    pub fn frame(&mut self, begin: usize, data: &[u8]) -> Option<&[u8]> {
        // keep only what a later frame may reach back to
        if self.len > BACK {
            self.buf.copy_within(self.len - BACK..self.len, 0);
            self.len = BACK;
        }
        let n = data.len().min(RESERVOIR - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&data[..n]);
        let start = self.len.checked_sub(begin);
        self.len += n;
        start.map(|s| &self.buf[s..self.len])
    }
}

#[cfg(test)]
mod tests {
    /// R763: a LAME file's first frame, its Info tag and LAME's delay and
    /// padding read; a song's frame is no tag.
    #[test]
    fn the_lame_tag_gives_the_song_s_edges() {
        let h = Header::parse([0xFF, 0xFB, 0x90, 0x00]).unwrap();
        let mut f = std::vec![0u8; h.len()];
        f[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        let at = 4 + 32;
        f[at..at + 4].copy_from_slice(b"Info");
        // frames and bytes said, no table, quality
        f[at + 4..at + 8].copy_from_slice(&0x0000_000Bu32.to_be_bytes());
        f[at + 8..at + 12].copy_from_slice(&1000u32.to_be_bytes());
        let lame = at + 8 + 4 + 4 + 4;
        f[lame..lame + 9].copy_from_slice(b"LAME3.100");
        // delay 576, padding 1300: 0x240, 0x514
        f[lame + 21..lame + 24].copy_from_slice(&[0x24, 0x05, 0x14]);
        let g = Gapless::of(&f, &h).unwrap();
        assert_eq!(
            g,
            Gapless {
                frames: Some(1000),
                delay: 576,
                padding: 1300,
                toc: None,
            }
        );
        assert_eq!(g.edges(1152), (576 + 529, Some(1000 * 1152 - 576 - 1300)));
        // no LAME extension: the frame count only
        f[lame..lame + 24].fill(0);
        assert_eq!(Gapless::of(&f, &h).unwrap().delay, 0);
        // a song's frame
        f[at..at + 4].fill(0);
        assert_eq!(Gapless::of(&f, &h), None);
    }

    use super::*;

    /// Bits written most significant first (the probe's writer).
    struct Put(Vec<u8>, u32, u32);

    impl Put {
        fn new() -> Self {
            Self(Vec::new(), 0, 0)
        }
        fn put(&mut self, v: u32, n: u32) {
            for i in (0..n).rev() {
                self.1 = self.1 << 1 | (v >> i & 1);
                self.2 += 1;
                if self.2 == 8 {
                    self.0.push(self.1 as u8);
                    (self.1, self.2) = (0, 0);
                }
            }
        }
        fn done(mut self) -> Vec<u8> {
            while self.2 != 0 {
                self.put(0, 1);
            }
            self.0
        }
    }

    #[test]
    fn headers_read_as_the_probe_writes_them_and_bad_ones_are_refused() {
        // the probe's frame: MPEG-1, 320 kbit/s, 44.1 kHz, mono, no CRC
        let h = Header::parse([0xFF, 0xFB, 0xE0, 0xC0]).unwrap();
        assert_eq!(
            (h.version, h.bitrate, h.rate, h.mode, h.crc),
            (Version::Mpeg1, 320_000, 44_100, Mode::Mono, false)
        );
        assert_eq!(h.len(), 1044, "the probe's FRAME_BYTES");
        assert_eq!((h.samples(), h.side_len(), h.side_at()), (1152, 17, 4));
        // 128 kbit/s joint stereo, padded, middle/side on
        let h = Header::parse([0xFF, 0xFB, 0x92, 0x64]).unwrap();
        assert_eq!(
            (h.bitrate, h.mode, h.mode_ext, h.padding),
            (128_000, Mode::Joint, 2, true)
        );
        assert_eq!((h.len(), h.side_len()), (418, 32));
        // MPEG-2, 64 kbit/s, 22.05 kHz, mono; with a CRC
        let h = Header::parse([0xFF, 0xF2, 0x80, 0xC0]).unwrap();
        assert_eq!(
            (h.version, h.bitrate, h.rate, h.crc),
            (Version::Mpeg2, 64_000, 22_050, true)
        );
        assert_eq!(
            (h.len(), h.samples(), h.side_len(), h.side_at()),
            (208, 576, 9, 6)
        );
        // MPEG-2.5, 8 kbit/s, 8 kHz
        let h = Header::parse([0xFF, 0xE3, 0x18, 0xC0]).unwrap();
        assert_eq!(
            (h.version, h.bitrate, h.rate),
            (Version::Mpeg25, 8_000, 8_000)
        );
        // refused: no sync, version reserved, Layer II, free format, bit
        // rate 15, sample rate 3, emphasis 2
        for bad in [
            [0xFF, 0x7B, 0xE0, 0xC0],
            [0xFF, 0xEB, 0xE0, 0xC0],
            [0xFF, 0xFD, 0xE0, 0xC0],
            [0xFF, 0xFB, 0x00, 0xC0],
            [0xFF, 0xFB, 0xF0, 0xC0],
            [0xFF, 0xFB, 0xEC, 0xC0],
            [0xFF, 0xFB, 0xE0, 0xC2],
        ] {
            assert!(Header::parse(bad).is_none(), "{bad:02X?}");
        }
    }

    fn frame(head: [u8; 4], fill: u8) -> Vec<u8> {
        let h = Header::parse(head).unwrap();
        let mut f = vec![fill; h.len()];
        f[..4].copy_from_slice(&head);
        f
    }

    #[test]
    fn frames_are_found_past_tags_and_never_at_a_stray_sync() {
        const H: [u8; 4] = [0xFF, 0xFB, 0x92, 0x64];
        // an ID3v2 tag of 300 bytes (its size in 7-bit bytes) holding a
        // picture's bytes that look like a header
        let mut b = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 2, 44];
        assert_eq!(id3v2_len(&b), 10 + 300);
        let mut tag = vec![0u8; 300];
        tag[100..104].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        b.extend_from_slice(&tag);
        let start = b.len();
        for _ in 0..3 {
            b.extend(frame(H, 0x55));
        }
        // from the tag's end: the first real frame
        assert_eq!(find_frame(&b, id3v2_len(&b)).map(|f| f.0), Some(start));
        // from the file's start too: the false sync has no next frame
        assert_eq!(find_frame(&b, 0).map(|f| f.0), Some(start));
        // the last frame, ending at the file's end, is taken alone
        let last = start + 2 * 418;
        assert_eq!(find_frame(&b, last).map(|f| f.0), Some(last));
        // a footer flag adds ten bytes; a size byte with its top bit is
        // no tag
        assert_eq!(id3v2_len(&[b'I', b'D', b'3', 4, 0, 0x10, 0, 0, 0, 1]), 21);
        assert_eq!(id3v2_len(&[b'I', b'D', b'3', 4, 0, 0, 0x80, 0, 0, 1]), 0);
        assert_eq!(id3v2_len(b"not a tag at all"), 0);
    }

    #[test]
    fn side_information_reads_as_written_long_and_short_blocks() {
        // MPEG-1 mono, as the probe writes it: long blocks
        let h = Header::parse([0xFF, 0xFB, 0xE0, 0xC0]).unwrap();
        let mut p = Put::new();
        p.put(300, 9); // main_data_begin
        p.put(0, 5);
        p.put(0b1010, 4);
        for gr in 0..2u32 {
            p.put(1000 + gr, 12);
            p.put(200 + gr, 9);
            p.put(210, 8);
            p.put(9, 4);
            p.put(0, 1);
            for t in [1, 15, 31] {
                p.put(t, 5);
            }
            p.put(5, 4);
            p.put(2, 3);
            p.put(1, 1);
            p.put(0, 1);
            p.put(1, 1);
        }
        let b = p.done();
        assert_eq!(b.len(), 17);
        let s = Side::parse(&h, &b).unwrap();
        assert_eq!((s.main_data_begin, s.scfsi[0]), (300, 0b1010));
        for (gr, gran) in s.gr.iter().enumerate() {
            let g = gran[0];
            assert_eq!(
                (g.part2_3, g.big_values, g.global_gain, g.scalefac_compress),
                (1000 + gr as u16, 200 + gr as u16, 210, 9)
            );
            assert_eq!(
                (g.block_type, g.table, g.region0, g.region1),
                (0, [1, 15, 31], 5, 2)
            );
            assert!(g.preflag && !g.scalefac_scale && g.count1_b);
        }
        // MPEG-2 stereo (one granule), short blocks: the regions implicit
        let h = Header::parse([0xFF, 0xF3, 0x80, 0x00]).unwrap();
        let mut p = Put::new();
        p.put(17, 8);
        p.put(0, 2);
        for (block, mixed) in [(2u32, 0u32), (2, 1)] {
            p.put(500, 12);
            p.put(100, 9);
            p.put(150, 8);
            p.put(300, 9);
            p.put(1, 1);
            p.put(block, 2);
            p.put(mixed, 1);
            p.put(7, 5);
            p.put(13, 5);
            for g in [1, 2, 3] {
                p.put(g, 3);
            }
            p.put(1, 1);
            p.put(0, 1);
        }
        let b = p.done();
        assert_eq!(b.len(), 17);
        let s = Side::parse(&h, &b).unwrap();
        assert_eq!(s.main_data_begin, 17);
        let (a, m) = (s.gr[0][0], s.gr[0][1]);
        assert_eq!(
            (a.block_type, a.mixed, a.region0, a.region1),
            (2, false, 8, 36)
        );
        assert_eq!((m.mixed, m.region0), (true, 7));
        assert_eq!(
            (a.table, a.subblock_gain, a.scalefac_compress),
            ([7, 13, 0], [1, 2, 3], 300)
        );
        assert!(a.scalefac_scale && !a.count1_b && !a.preflag);
        // short: refused
        assert!(Side::parse(&h, &b[..16]).is_none());
    }

    #[test]
    fn scale_factors_read_long_short_and_mixed_and_granule_1_reuses_as_told() {
        // scalefac_compress 15: slen 4 below, 3 above
        let g = Granule {
            scalefac_compress: 15,
            ..Granule::default()
        };
        let mut p = Put::new();
        for band in 0..21u32 {
            p.put(band % 8, if band < 11 { 4 } else { 3 });
        }
        let b = p.done();
        let mut r = Bits::new(&b);
        let first = Scales::read_mpeg1(&g, 0, 0, &Scales::default(), &mut r);
        assert_eq!(r.pos(), 11 * 4 + 10 * 3, "part 2's length");
        for (band, &sf) in first.long[..21].iter().enumerate() {
            assert_eq!(usize::from(sf), band % 8);
        }
        assert_eq!(first.long[21], 0);
        // granule 1 reusing groups 0 and 2 (scfsi 1010): only 6..11 and
        // 16..21 read, as 7s
        let mut p = Put::new();
        for band in (6..11).chain(16..21) {
            p.put(7, if band < 11 { 4 } else { 3 });
        }
        let b = p.done();
        let mut r = Bits::new(&b);
        let second = Scales::read_mpeg1(&g, 1, 0b1010, &first, &mut r);
        assert_eq!(r.pos(), 5 * 4 + 5 * 3);
        for (band, (&got, &was)) in second.long.iter().zip(&first.long).enumerate() {
            let read = (6..11).contains(&band) || (16..21).contains(&band);
            assert_eq!(got, if read { 7 } else { was }, "band {band}");
        }
        // short blocks: 6 bands x 3 windows at slen1, 6 x 3 at slen2;
        // scfsi never applies
        let short = Granule { block_type: 2, ..g };
        let mut p = Put::new();
        for band in 0..12u32 {
            for w in 0..3 {
                p.put((band + w) & 7, if band < 6 { 4 } else { 3 });
            }
        }
        let b = p.done();
        let mut r = Bits::new(&b);
        let s = Scales::read_mpeg1(&short, 1, 0b1111, &first, &mut r);
        assert_eq!(r.pos(), 18 * 4 + 18 * 3);
        assert_eq!(
            (s.short[0], s.short[5], s.short[11], s.short[12]),
            ([0, 1, 2], [5, 6, 7], [3, 4, 5], [0, 0, 0])
        );
        assert_eq!(s.long, [0; 22]);
        // mixed: 8 long bands, then short bands 3..12
        let mixed = Granule {
            mixed: true,
            ..short
        };
        let mut p = Put::new();
        for band in 0..8 {
            p.put(band, 4);
        }
        for band in 3..12u32 {
            for _ in 0..3 {
                p.put(band & 7, if band < 6 { 4 } else { 3 });
            }
        }
        let b = p.done();
        let mut r = Bits::new(&b);
        let m = Scales::read_mpeg1(&mixed, 0, 0, &Scales::default(), &mut r);
        assert_eq!(r.pos(), 8 * 4 + 9 * 4 + 18 * 3);
        assert_eq!(
            (m.long[7], m.long[8], m.short[2], m.short[3], m.short[11]),
            (7, 0, [0; 3], [3; 3], [3; 3])
        );
    }

    #[test]
    fn mpeg2_scale_factor_parts_cover_every_band_and_read_as_coded() {
        // every row's parts cover the bands: 21 long, 12 x 3 short,
        // 6 long and 9 x 3 short mixed (a mistyped count shows here)
        for row in NR_OF_SFB {
            let sum = |b: [u8; 4]| b.iter().map(|&n| u32::from(n)).sum::<u32>();
            assert_eq!((sum(row[0]), sum(row[1]), sum(row[2])), (21, 36, 33));
        }
        // scalefac_compress 0x123 = 291 (< 400): slen [18 / 5, 18 % 5,
        // 0, 3] = [3, 3, 0, 3], row 0
        let g = Granule {
            scalefac_compress: 291,
            ..Granule::default()
        };
        let mut p = Put::new();
        for k in 0..21u32 {
            let bits =
                [3, 3, 0, 3][usize::from(k >= 6) + usize::from(k >= 11) + usize::from(k >= 16)];
            p.put(k & 7, bits);
        }
        let b = p.done();
        let mut r = Bits::new(&b);
        let s = Scales::read_mpeg2(&g, false, &mut r);
        assert_eq!(r.pos(), 6 * 3 + 5 * 3 + 5 * 3);
        assert_eq!(
            (s.long[5], s.long[10], s.long[11], s.long[16], s.long[20]),
            (5, 2, 0, 0, 4)
        );
        assert!(!s.preflag);
        assert_eq!(s.parts, [(3, 6), (3, 5), (0, 5), (3, 5)]);
        // 500 and up: pre-emphasis on; 511 -> [3, 2, 0, 0], row 2, short
        let short = Granule {
            scalefac_compress: 511,
            block_type: 2,
            ..g
        };
        let mut p = Put::new();
        for k in 0..36u32 {
            p.put(k % 3, if k < 18 { 3 } else { 2 });
        }
        let b = p.done();
        let mut r = Bits::new(&b);
        let s = Scales::read_mpeg2(&short, false, &mut r);
        assert_eq!(r.pos(), 18 * 3 + 18 * 2);
        assert!(s.preflag);
        assert_eq!(
            (s.short[0], s.short[11], s.short[12]),
            ([0, 1, 2], [0, 1, 2], [0; 3])
        );
        // the right channel under intensity stereo: 2 * 100 + 1 -> step 1,
        // i 100 -> [2, 4, 4, 0], row 3; mixed: 6 long then short from 3
        let mixed = Granule {
            scalefac_compress: 201,
            block_type: 2,
            mixed: true,
            ..g
        };
        let mut p = Put::new();
        for k in 0..33u32 {
            p.put(1, [2, 4, 4][usize::from(k >= 6) + usize::from(k >= 21)]);
        }
        let b = p.done();
        let mut r = Bits::new(&b);
        let s = Scales::read_mpeg2(&mixed, true, &mut r);
        assert_eq!(r.pos(), 6 * 2 + 15 * 4 + 12 * 4);
        assert_eq!(s.intensity_scale, 1);
        assert_eq!(
            (s.long[5], s.long[6], s.short[2], s.short[3], s.short[11]),
            (1, 0, [0; 3], [1; 3], [1; 3])
        );
    }

    /// A code word from the generated list.
    fn code(t: u8, v: u8) -> (u32, u32) {
        let &(_, _, c, n) = huffman_tables::CODES
            .iter()
            .find(|e| e.0 == t && e.1 == v)
            .unwrap();
        (c, u32::from(n))
    }

    #[test]
    fn every_code_word_of_every_table_decodes_back_with_its_signs_and_linbits() {
        let mut p = Put::new();
        let mut want = Vec::new();
        // every value of every table, in the order listed, with signs
        // and (for the linbits tables) extra bits on the 15s
        for &(t, v, c, n) in huffman_tables::CODES {
            if t >= 32 {
                continue;
            }
            for big in [
                t,
                if t == 16 {
                    23
                } else if t == 24 {
                    31
                } else {
                    t
                },
            ] {
                let linbits = pair_table(big).unwrap().1;
                p.put(c, u32::from(n));
                let mut one = |n: i32, k: u32| {
                    let mut n = n;
                    if linbits > 0 && n == 15 {
                        let extra = (k * 7 + 3) & ((1 << linbits) - 1);
                        p.put(extra, linbits);
                        n += extra as i32;
                    }
                    if n != 0 {
                        p.put(k & 1, 1);
                        if k & 1 == 1 {
                            n = -n;
                        }
                    }
                    n
                };
                let x = one(i32::from(v >> 4), u32::from(v));
                let y = one(i32::from(v & 15), u32::from(v) + 1);
                want.push((big, x, y));
            }
        }
        let b = p.done();
        let mut r = Bits::new(&b);
        for (i, &(t, x, y)) in want.iter().enumerate() {
            assert_eq!(pair(t, &mut r), Some((x, y)), "pair {i}, table {t}");
        }
        assert!(r.whole() && r.pos() + 8 > b.len() * 8);
        // the quadruples, both tables, signs on the ones
        let mut p = Put::new();
        let mut want = Vec::new();
        for b in [false, true] {
            for v in 0..16u8 {
                let (c, n) = code(if b { 33 } else { 32 }, v);
                p.put(c, n);
                let mut q = [0; 4];
                for (k, o) in q.iter_mut().enumerate() {
                    if v >> (3 - k) & 1 == 1 {
                        let neg = (v as usize + k) & 1;
                        p.put(neg as u32, 1);
                        *o = if neg == 1 { -1 } else { 1 };
                    }
                }
                want.push((b, q));
            }
        }
        let bytes = p.done();
        let mut r = Bits::new(&bytes);
        for (b, q) in want {
            assert_eq!(quad(b, &mut r), q);
        }
        // table B is the four bits inverted; tables 4 and 14 unused
        assert_eq!(code(33, 0), (0b1111, 4));
        assert_eq!(code(33, 15), (0, 4));
        assert_eq!(pair(4, &mut r), None);
        assert_eq!(pair(14, &mut r), None);
    }

    #[test]
    fn bits_peek_and_get_agree_across_bytes_and_past_the_end() {
        let b = [0b1010_1100, 0b0101_0011, 0xFF];
        let mut r = Bits::new(&b);
        r.skip(3);
        assert_eq!(r.peek(10), 0b01_1000_1010);
        assert_eq!(r.get(10), 0b01_1000_1010);
        assert_eq!(r.get(11), 0b011_1111_1111);
        assert_eq!(r.get(8), 0, "past the end: zeros");
        assert!(!r.whole());
        let mut r = Bits::new(&[0x12, 0x34, 0x56, 0x78, 0x9A]);
        assert_eq!(r.get(32), 0x1234_5678);
    }

    #[test]
    fn a_granules_spectrum_reads_its_regions_tables_then_quadruples_to_the_end() {
        // MPEG-1 44.1 kHz, long blocks: region 0 is bands 0 and 1 (8
        // lines), region 1 bands 2 and 3 (to line 16), region 2 after;
        // 12 pairs
        let h = Header::parse([0xFF, 0xFB, 0x90, 0x64]).unwrap();
        let g = Granule {
            big_values: 12,
            table: [1, 5, 24],
            region0: 1,
            region1: 1,
            count1_b: true,
            ..Granule::default()
        };
        let mut p = Put::new();
        let mut want = [0i32; 576];
        let mut bits = 0;
        let mut put = |p: &mut Put, c: u32, n: u32| {
            p.put(c, n);
            bits += n;
        };
        for k in 0..12usize {
            let t = if k < 4 {
                1
            } else if k < 8 {
                5
            } else {
                24
            };
            let v = [0x11u8, 0x01, 0x10, 0x00][k % 4] | if t == 5 { 0x22 } else { 0 };
            let (c, n) = code(t, v);
            put(&mut p, c, n);
            for (j, part) in [v >> 4, v & 15].into_iter().enumerate() {
                if part != 0 {
                    put(&mut p, 1, 1);
                    want[2 * k + j] = -i32::from(part);
                }
            }
        }
        // two quadruples from table B, then one cut by the end
        for v in [0b1000u8, 0b0001] {
            let (c, n) = code(33, v);
            put(&mut p, c, n);
            put(&mut p, 0, 1);
        }
        want[24] = 1;
        want[31] = 1;
        let end = bits as usize;
        let (c, n) = code(33, 0b1111);
        p.put(c, n);
        let b = p.done();
        let mut r = Bits::new(&b);
        let mut out = [7i32; 576];
        assert_eq!(spectrum(&h, &g, &mut r, end, &mut out), Some(32));
        assert_eq!(out, want);
        assert_eq!(r.pos(), end);
        // the band edges by rate: 44.1 kHz's band 8 at line 36, 22.05's
        // at 54, 8 kHz's short band 3 at 24 (72 lines)
        assert_eq!(huffman_tables::BANDS[0].0[8], 36);
        assert_eq!(huffman_tables::BANDS[3].0[8], 54);
        assert_eq!(huffman_tables::BANDS[8].1[3], 24);
        let lsf = Header::parse([0xFF, 0xF3, 0x80, 0x00]).unwrap();
        assert_eq!((h.rate_index(), lsf.rate_index()), (0, 3));
        let low = Header::parse([0xFF, 0xE3, 0x18, 0xC0]).unwrap();
        assert_eq!(low.rate_index(), 8);
    }

    /// The exact value in floating point, for the tests.
    fn exact(n: i32, q: i32) -> f64 {
        f64::from(n.signum())
            * f64::from(n.unsigned_abs()).powf(4.0 / 3.0)
            * 2f64.powf(f64::from(q) / 4.0)
    }

    #[test]
    fn requantized_lines_match_the_exact_curve_to_full_precision() {
        let one = f64::from(1u32 << FRAC);
        // the compiler-built tables against floating point
        for n in [1u32, 2, 3, 15, 16, 100, 1000, 1026] {
            let want = f64::from(n).powf(4.0 / 3.0) * f64::from(1u32 << POW43_FRAC);
            assert!((f64::from(POW43[n as usize]) - want).abs() < 1.0, "n {n}");
        }
        for (k, &q) in QUARTER.iter().enumerate() {
            let want = 2f64.powf(f64::from(k as u32) / 4.0) * f64::from(1u32 << 30);
            assert!((f64::from(q) - want).abs() < 1.0);
        }
        // every line size the standard allows, at gains that keep the
        // result in range: within 2^-18 of full scale, relative 2^-16
        let mut worst = 0f64;
        for n in (1..=8206).step_by(7).chain([8206]) {
            for q in [-200, -120, -61, -60, -59, -40] {
                for sign in [1, -1] {
                    let want = exact(sign * n, q);
                    if want.abs() > 7.0 {
                        continue;
                    }
                    let got = f64::from(line(sign * n, q)) / one;
                    let err = (got - want).abs();
                    assert!(
                        err < 2f64.powi(-18) + want.abs() * 2f64.powi(-16),
                        "n {n} q {q}: {got} vs {want}"
                    );
                    worst = worst.max(err);
                }
            }
        }
        assert!(worst > 0.0);
        // saturation, and zeros stay zero
        assert_eq!(line(8206, 200), i32::MAX);
        assert_eq!(line(-8206, 200), -i32::MAX);
        assert_eq!(line(0, 50), 0);
        assert_eq!(line(1, -400), 0);
    }

    #[test]
    fn requantize_applies_gain_scale_factors_pre_emphasis_and_subblock_gain_by_band() {
        let h = Header::parse([0xFF, 0xFB, 0x90, 0x64]).unwrap();
        let one = f64::from(1u32 << FRAC);
        // long blocks: band 11 (lines 62..74) has pretab 1
        let g = Granule {
            global_gain: 210,
            scalefac_scale: true,
            preflag: true,
            ..Granule::default()
        };
        let mut sf = Scales::default();
        sf.long[0] = 1;
        sf.long[11] = 2;
        let mut xr = [0i32; 576];
        xr[0] = 1;
        xr[4] = 1;
        xr[62] = -8;
        requantize(&h, &g, &sf, &mut xr, 576);
        assert!(
            (f64::from(xr[0]) / one - 0.5).abs() < 1e-6,
            "sf 1, scale 4: 2^-1"
        );
        assert!((f64::from(xr[4]) / one - 1.0).abs() < 1e-6);
        assert!(
            (f64::from(xr[62]) / one - exact(-8, -4 * 3)).abs() < 1e-6,
            "sf 2 + pretab 1"
        );
        // short blocks: band 0's three windows (4 lines each), window 1
        // with subblock gain 1 (-8 quarters), window 2 scale factor 1
        let g = Granule {
            global_gain: 210,
            block_type: 2,
            subblock_gain: [0, 1, 0],
            ..Granule::default()
        };
        let mut sf = Scales::default();
        sf.short[0][2] = 1;
        let mut xr = [0i32; 576];
        for l in [0, 4, 8] {
            xr[l] = 1;
        }
        requantize(&h, &g, &sf, &mut xr, 576);
        let got: Vec<f64> = [0, 4, 8].iter().map(|&l| f64::from(xr[l]) / one).collect();
        assert!((got[0] - 1.0).abs() < 1e-6 && (got[1] - 0.25).abs() < 1e-6);
        assert!((got[2] - 2f64.powf(-0.5)).abs() < 1e-6);
        // past `nonzero`, untouched (zeros from spectrum)
        let mut xr = [0i32; 576];
        xr[100] = 5;
        requantize(
            &h,
            &Granule {
                global_gain: 210,
                ..Granule::default()
            },
            &Scales::default(),
            &mut xr,
            100,
        );
        assert_eq!(xr[100], 5);
    }

    #[test]
    fn the_mirrored_imdct_matches_every_direct_sum() {
        use dsp_tables::{IMDCT_LONG, IMDCT_SHORT, WINDOW};
        let one = 1i64 << FRAC;
        let win = |s: i64, w: i32| sat(mul30(sat(s >> 18), w) >> 18);
        for (bt, mixed) in [(0u8, false), (1, false), (3, false), (2, false)] {
            let g = Granule {
                block_type: bt,
                mixed,
                ..Granule::default()
            };
            let mut xr = [0i32; 576];
            for (k, o) in xr.iter_mut().enumerate() {
                *o = ((((k as i64 * 7919 + i64::from(bt) * 104_729) % 2001) - 1000) * one / 1500)
                    as i32;
            }
            let x = xr;
            let mut overlap = [0i32; 576];
            hybrid(&g, &mut xr, &mut overlap, 576);
            // the direct sums for subband 4 (even: no inversion), from a
            // silent overlap
            let sb = 4;
            let xs = &x[sb * 18..sb * 18 + 18];
            let mut raw = [0i32; 36];
            if bt == 2 {
                for w in 0..3 {
                    for (i, cos) in IMDCT_SHORT.iter().enumerate() {
                        let s: i64 = cos
                            .iter()
                            .enumerate()
                            .map(|(k, &c)| mul30(xs[3 * k + w], c))
                            .sum();
                        raw[6 + 6 * w + i] += win(s, WINDOW[2][i]);
                    }
                }
            } else {
                for (i, cos) in IMDCT_LONG.iter().enumerate() {
                    let s: i64 = cos.iter().zip(xs).map(|(&c, &v)| mul30(v, c)).sum();
                    raw[i] = win(s, WINDOW[usize::from(bt)][i]);
                }
            }
            for i in 0..18 {
                assert!((xr[sb * 18 + i] - raw[i]).abs() <= 2, "{bt} {i}");
                assert!((overlap[sb * 18 + i] - raw[18 + i]).abs() <= 2, "{bt} {i}");
            }
        }
    }

    #[test]
    fn the_imdct_never_overflows_at_full_scale() {
        // every line at i32's ends in each row's own sign pattern, long
        // and short blocks: an overflow panics in a test build
        for bt in [0u8, 2] {
            for row in 0..36 {
                let mut xr = [0i32; 576];
                for (k, o) in xr.iter_mut().enumerate() {
                    let c = if bt == 2 {
                        IMDCT_SHORT28[row % 12][(k % 18) / 3]
                    } else {
                        IMDCT_LONG28[row][k % 18]
                    };
                    *o = if c >= 0 { i32::MAX } else { i32::MIN };
                }
                let g = Granule {
                    block_type: bt,
                    ..Granule::default()
                };
                let mut overlap = [0i32; 576];
                hybrid(&g, &mut xr, &mut overlap, 576);
            }
        }
    }

    #[test]
    fn the_matrix_never_overflows_at_full_scale() {
        // every input at i32's ends, in each output's own sign pattern
        // (the worst for that output) and alternating: overflow panics
        // in a test build
        for k in 0..32 {
            let mut s = [0i32; 32];
            for (i, o) in s.iter_mut().enumerate() {
                let c = (core::f64::consts::PI * k as f64 * (2 * i + 1) as f64 / 64.0).cos();
                *o = if c >= 0.0 { i32::MAX } else { i32::MIN };
            }
            let mut v = [0i32; 64];
            matrix(&s, &mut v);
            let flip = s.map(|x| if x == i32::MAX { i32::MIN } else { i32::MAX });
            matrix(&flip, &mut v);
        }
    }

    #[test]
    fn the_fast_synthesis_matrix_matches_the_standards_sum() {
        // varied inputs near full scale, and a single subband
        let one = 1i64 << FRAC;
        for case in 0..6i64 {
            let mut s = [0i32; 32];
            for (k, o) in s.iter_mut().enumerate() {
                let v = match case {
                    0 => {
                        if k == 5 {
                            one
                        } else {
                            0
                        }
                    }
                    1 => one / 2,
                    _ => (((k as i64 * 7919 + case * 104_729) % 2001) - 1000) * one / 1100,
                };
                *o = v as i32;
            }
            let mut fast = [0i32; 64];
            matrix(&s, &mut fast);
            for (i, n) in dsp_tables::SYNTH_N.iter().enumerate() {
                let want: i64 = n
                    .iter()
                    .zip(&s)
                    .map(|(&c, &x)| i64::from(x) * i64::from(c))
                    .sum::<i64>()
                    >> 35;
                let got = i64::from(fast[i]);
                assert!(
                    // a quarter of a 16-bit step (2^-17 of full scale): the
                    // input's rounding (half a unit, 32 times over at most)
                    // and each level's
                    (got - want).abs() <= 32,
                    "case {case} V[{i}]: {got} vs {want}"
                );
            }
        }
    }

    #[test]
    fn the_benchmark_vector_decodes_to_its_pinned_hash() {
        let mut d = Decoder::new();
        let mut pcm = [[0i16; 1152]; 2];
        let (hash, frames) = vector::decode_hash(&mut d, &mut pcm, vector::BENCH);
        assert_eq!(frames, 40);
        assert_eq!(hash, vector::BENCH_FNV, "{hash:#010X}");
        // again from the start: the same bits
        assert_eq!(vector::decode_hash(&mut d, &mut pcm, vector::BENCH).0, hash);
    }

    #[test]
    fn the_reservoir_joins_a_frames_main_data_from_the_frames_before() {
        let mut r = Reservoir::new();
        // a stream joined mid-way: the first frame reaches back too far
        assert!(r.frame(10, &[1; 100]).is_none());
        // the next begins 30 bytes into the first's data's tail
        let got = r.frame(30, &[2; 50]).unwrap().to_vec();
        assert_eq!(got.len(), 80);
        assert!(got[..30].iter().all(|&b| b == 1) && got[30..].iter().all(|&b| b == 2));
        // many frames on: never more than 511 back is kept, and a frame
        // reaching exactly 511 back still joins
        for k in 0..20u8 {
            let _ = r.frame(0, &[k; 400]);
        }
        let got = r.frame(511, &[99; 10]).unwrap().to_vec();
        assert_eq!(got.len(), 521);
        // the 511 bytes before: the last frame's 400 and 111 of the one
        // before it
        assert!(got[..111].iter().all(|&b| b == 18));
        assert!(got[111..511].iter().all(|&b| b == 19) && got[511..].iter().all(|&b| b == 99));
        assert!(r.frame(522, &[0; 10]).is_none(), "past what is kept");
    }
}

#[cfg(test)]
mod meter_tests {
    extern crate std;
    use std::boxed::Box;

    /// R708: the meters read the decoder's own subbands. The bench's
    /// second (LAME, our test signal) lights its bars across the scale,
    /// never all pinned at the top or all dark; silence reads 0.
    #[test]
    fn the_meters_read_the_subbands_across_their_scale() {
        let mut d = Box::new(super::Decoder::new());
        let mut pcm = Box::new([[0i16; 1152]; 2]);
        let bytes = super::vector::BENCH;
        let mut at = super::id3v2_len(bytes);
        let (mut lo, mut hi) = ([15u8; 8], [0u8; 8]);
        while let Some((start, h)) = super::find_frame(bytes, at) {
            let end = (start + h.len()).min(bytes.len());
            if d.frame(&bytes[start..end], &mut pcm).is_some() {
                let m = d.meters();
                std::println!("{m:?} {:?}", &d.bands()[..16]);
                for k in 0..8 {
                    lo[k] = lo[k].min(m[k]);
                    hi[k] = hi[k].max(m[k]);
                }
            }
            at = end;
        }
        std::println!("lo {lo:?} hi {hi:?}");
        // the bench's tones light their bars high, its noise floor's low
        assert!(
            hi.iter().any(|&v| v >= 12),
            "a tone's bar rises high: {hi:?}"
        );
        assert!(
            lo.iter().any(|&v| v <= 2),
            "the noise floor's bars stay low: {lo:?}"
        );
        assert!(lo.iter().any(|&v| v < 15), "never all pinned");
        d.reset();
        assert_eq!(super::Decoder::new().meters(), [0; 8], "silence reads 0");
    }
}
