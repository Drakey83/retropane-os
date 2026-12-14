//! FLAC for the music player (R758, docs/design/music-rule0.md): a stream's
//! info read, its metadata blocks stepped over by their lengths (a cover of
//! half a megabyte is never read to play the song), then frame by frame
//! into a block of samples the player gives out a piece at a time.
//!
//! Rule 0 (vendor way; ours; why it wins):
//! - **libFLAC** (the reference) and Rockbox's codec read through a
//!   callback and allocate their buffers; Windows Mobile has no FLAC at all.
//! - **Ours** decodes from the player's window as rp-mp3 does: a frame is
//!   found by its sync, its header proved by CRC-8, its whole by CRC-16 (a
//!   damaged frame costs its own length in silence, never the song),
//!   integer only (the PXA270 has no FPU), no allocation, the block made in
//!   its slot ([`Decoder::make`]).
//! - **24 bits to 16 with TPDF dither** (triangular, one 16-bit step each
//!   way): a plain truncation leaves distortion on quiet passages that
//!   dither turns into a steady hiss 96 dB down.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// The longest block decoded: FLAC's streamable subset's (16,384 above
/// 48 kHz; ffmpeg's encoder takes 8,192 at 96 kHz, libFLAC 4,096 at every
/// rate). 128 KB for two channels, held in the player's slot.
pub const MAX_BLOCK: usize = 16_384;
/// Channels decoded: mono and stereo (more is refused).
pub const MAX_CH: usize = 2;
/// The bytes `fLaC` and STREAMINFO's header and body.
pub const HEAD: usize = 4 + 4 + 34;

/// The stream's STREAMINFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Info {
    /// Samples a second.
    pub rate: u32,
    /// Channels.
    pub channels: u8,
    /// Bits a sample.
    pub bits: u8,
    /// Samples (a channel) in the stream, 0: unknown.
    pub total: u64,
    /// The longest block (0: unknown).
    pub max_block: u16,
    /// The longest frame in bytes (0: unknown).
    pub max_frame: u32,
    /// The MD5 of the unencoded samples.
    pub md5: [u8; 16],
}

/// Whether `b` starts a FLAC stream.
#[must_use]
pub fn is_flac(b: &[u8]) -> bool {
    b.starts_with(b"fLaC")
}

/// The stream's info from its first [`HEAD`] bytes, and whether
/// STREAMINFO was the last metadata block.
#[must_use]
pub fn info(b: &[u8]) -> Option<(Info, bool)> {
    if !is_flac(b) || b.len() < HEAD {
        return None;
    }
    let (last, kind, len) = block_header([b[4], b[5], b[6], b[7]]);
    if kind != 0 || len < 34 {
        return None;
    }
    let s = &b[8..HEAD];
    let be = |r: &[u8]| r.iter().fold(0u64, |a, &x| a << 8 | u64::from(x));
    let packed = be(&s[10..18]);
    let mut md5 = [0; 16];
    md5.copy_from_slice(&s[18..34]);
    let i = Info {
        max_block: be(&s[2..4]) as u16,
        max_frame: be(&s[7..10]) as u32,
        rate: (packed >> 44) as u32,
        channels: ((packed >> 41) & 7) as u8 + 1,
        bits: ((packed >> 36) & 31) as u8 + 1,
        total: packed & 0xF_FFFF_FFFF,
        md5,
    };
    if i.rate == 0 || i.bits < 4 {
        return None;
    }
    Some((i, last))
}

/// A metadata block's header: whether it is the last, its type and its
/// body's length.
#[must_use]
pub fn block_header(h: [u8; 4]) -> (bool, u8, u32) {
    (
        h[0] & 0x80 != 0,
        h[0] & 0x7F,
        u32::from_be_bytes([0, h[1], h[2], h[3]]),
    )
}

/// The next place a frame may start, from `at`: FLAC's sync (14 ones then
/// a zero, then the reserved zero).
#[must_use]
pub fn find_sync(b: &[u8], at: usize) -> Option<usize> {
    let mut i = at;
    while i + 1 < b.len() {
        if b[i] == 0xFF && b[i + 1] & 0xFE == 0xF8 {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// What a frame's decode came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// Decoded.
    Ok {
        /// The frame's bytes.
        len: usize,
        /// The block's samples (a channel).
        samples: usize,
    },
    /// The bytes given end before the frame does.
    Need,
    /// Not a frame here (a false sync, damage): look again a byte on.
    Bad,
}

/// One block of samples, each channel's: the decoder's work, lent to it
/// for each call (R758: the player keeps one, shared with the AAC
/// decoder's spectra, so its memory is the larger codec's, not the sum).
pub type Block = [[i32; MAX_BLOCK]; MAX_CH];

/// The decoder: the stream's info and the block's shape (its samples in
/// the caller's [`Block`]).
pub struct Decoder {
    info: Info,
    /// The block's channels and samples.
    ch: usize,
    n: usize,
    /// The block's bits a sample.
    bits: u8,
    /// The dither's generator (xorshift32).
    seed: u32,
    /// The last frame's first sample in the stream (a seek's true place).
    first: u64,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// A decoder for a stream not yet read.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            info: Info {
                rate: 0,
                channels: 0,
                bits: 0,
                total: 0,
                max_block: 0,
                max_frame: 0,
                md5: [0; 16],
            },
            ch: 0,
            n: 0,
            bits: 16,
            seed: 0x2545_F491,
            first: 0,
        }
    }

    /// [`new`](Self::new) made straight into `m`.
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(
            m,
            Decoder {
                info: Info {
                    rate: 0,
                    channels: 0,
                    bits: 0,
                    total: 0,
                    max_block: 0,
                    max_frame: 0,
                    md5: [0; 16],
                },
                ch: 0,
                n: 0,
                bits: 16,
                seed: 0x2545_F491,
                first: 0,
            }
        )
    }

    /// The stream's info, for the frames that take theirs from it.
    pub fn start(&mut self, info: Info) {
        self.info = info;
        (self.ch, self.n) = (0, 0);
    }

    /// The stream's info.
    #[must_use]
    pub const fn info(&self) -> &Info {
        &self.info
    }

    /// The block's channels, samples, rate and bits a sample.
    #[must_use]
    pub const fn shape(&self) -> (usize, usize, u8) {
        (self.ch, self.n, self.bits)
    }

    /// The last decoded frame's first sample in the stream, from its
    /// header (a variable-block stream's sample number, a fixed one's frame
    /// number times its block): where a seek truly landed.
    #[must_use]
    pub const fn first(&self) -> u64 {
        self.first
    }

    /// Channel `c`'s samples in `block`, as the last frame decoded them.
    #[must_use]
    pub fn samples<'a>(&self, block: &'a Block, c: usize) -> &'a [i32] {
        &block[c.min(MAX_CH - 1)][..self.n]
    }

    /// Decodes the frame at `b`'s start into `block`.
    pub fn frame(&mut self, block: &mut Block, b: &[u8]) -> Frame {
        let Some(h) = header(b, &self.info) else {
            return if b.len() < 16 {
                Frame::Need
            } else {
                Frame::Bad
            };
        };
        if h.block > MAX_BLOCK || h.channels > MAX_CH {
            return Frame::Bad;
        }
        let mut r = Bits::new(&b[h.len..]);
        for (c, chan) in block.iter_mut().enumerate().take(h.channels) {
            // the side channel one bit wider
            let side = matches!((h.stereo, c), (1, 1) | (2, 0) | (3, 1));
            let bits = u32::from(h.bits) + u32::from(side);
            match subframe(&mut r, &mut chan[..h.block], bits) {
                Ok(()) => {}
                Err(Stop::More) => return Frame::Need,
                Err(Stop::Bad) => return Frame::Bad,
            }
        }
        r.align();
        let end = h.len + r.byte_pos();
        if end + 2 > b.len() {
            return Frame::Need;
        }
        if crc16(&b[..end]) != u16::from_be_bytes([b[end], b[end + 1]]) {
            return Frame::Bad;
        }
        let [a, s] = block;
        let (a, s) = (&mut a[..h.block], &mut s[..h.block]);
        match h.stereo {
            1 => a.iter().zip(s.iter_mut()).for_each(|(l, s)| *s = *l - *s),
            2 => a.iter_mut().zip(s.iter()).for_each(|(s, r)| *s += *r),
            3 => a.iter_mut().zip(s.iter_mut()).for_each(|(m, s)| {
                let mid = (*m << 1) | (*s & 1);
                (*m, *s) = ((mid + *s) >> 1, (mid - *s) >> 1);
            }),
            _ => {}
        }
        (self.ch, self.n, self.bits) = (h.channels, h.block, h.bits);
        self.first = h.first;
        Frame::Ok {
            len: end + 2,
            samples: h.block,
        }
    }

    /// The block's samples `from..from + out[0].len()` as 16-bit (wider
    /// ones dithered, narrower ones scaled up), a mono block on channel 0.
    pub fn out16(&mut self, block: &Block, from: usize, out: &mut [[i16; 1152]; 2], n: usize) {
        let n = n.min(1152).min(self.n.saturating_sub(from));
        let bits = u32::from(self.bits);
        for c in 0..self.ch {
            for i in 0..n {
                let s = block[c][from + i];
                out[c][i] = if bits <= 16 {
                    (s << (16 - bits)) as i16
                } else {
                    let shift = bits - 16;
                    let one = 1i32 << shift;
                    // triangular: two uniform draws over one step, apart
                    let tri = (self.rand() & (one as u32 - 1)) as i32
                        - (self.rand() & (one as u32 - 1)) as i32;
                    ((s + tri + (one >> 1)) >> shift).clamp(-32_768, 32_767) as i16
                };
            }
        }
    }

    fn rand(&mut self) -> u32 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        x
    }
}

/// A frame's header, as read.
struct Header {
    /// Its bytes (through its CRC-8).
    len: usize,
    block: usize,
    channels: usize,
    /// 0: independent, 1: left/side, 2: side/right, 3: mid/side.
    stereo: u8,
    bits: u8,
    /// Its first sample in the stream.
    first: u64,
}

/// The frame header at `b`'s start, proved by its CRC-8.
fn header(b: &[u8], info: &Info) -> Option<Header> {
    if b.len() < 6 || b[0] != 0xFF || b[1] & 0xFE != 0xF8 || b[3] & 1 != 0 {
        return None;
    }
    let (bs, sr) = (b[2] >> 4, b[2] & 15);
    let (chs, ss) = (b[3] >> 4, (b[3] >> 1) & 7);
    // the frame or sample number, UTF-8 coded: its length from its first
    // byte's leading ones
    let lead = b[4].leading_ones() as usize;
    let num = match lead {
        0 => 1,
        2..=7 => lead,
        _ => return None,
    };
    let mut at = 4 + num;
    if b.len() < at || b[5..at].iter().any(|&x| x & 0xC0 != 0x80) {
        return None;
    }
    let coded = b[5..at]
        .iter()
        .fold(u64::from(b[4] & (0x7F >> lead.min(7))), |v, &x| {
            v << 6 | u64::from(x & 0x3F)
        });
    let mut extra = |n: usize| -> Option<u32> {
        let v = b
            .get(at..at + n)?
            .iter()
            .fold(0u32, |a, &x| a << 8 | u32::from(x));
        at += n;
        Some(v)
    };
    let block = match bs {
        1 => 192,
        2..=5 => 576 << (bs - 2),
        6 => extra(1)? as usize + 1,
        7 => extra(2)? as usize + 1,
        8..=15 => 256 << (bs - 8),
        _ => return None,
    };
    let _rate = match sr {
        12 => extra(1)? * 1000,
        13 => extra(2)?,
        14 => extra(2)? * 10,
        15 => return None,
        _ => 0,
    };
    let bits = match ss {
        0 => info.bits,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        7 => 32,
        _ => return None,
    };
    let (channels, stereo) = match chs {
        0..=7 => (usize::from(chs) + 1, 0),
        8..=10 => (2, chs - 7),
        _ => return None,
    };
    if bits == 0 || bits > 24 || *b.get(at)? != crc8(&b[..at]) {
        return None;
    }
    // a fixed-block stream numbers its frames (every frame but the last
    // its nominal block, which the stream's info names)
    let first = if b[1] & 1 == 1 {
        coded
    } else {
        coded
            * u64::from(if info.max_block > 0 {
                info.max_block
            } else {
                block as u16
            })
    };
    Some(Header {
        len: at + 1,
        block,
        channels,
        stereo,
        bits,
        first,
    })
}

/// The bytes ran out.
struct More;

/// Why a subframe stopped: the bytes ran out, or they aren't a subframe.
enum Stop {
    More,
    Bad,
}

impl From<More> for Stop {
    fn from(_: More) -> Self {
        Self::More
    }
}

/// One channel's subframe into `out` (the block's length), `bits` wide.
fn subframe(r: &mut Bits, out: &mut [i32], bits: u32) -> Result<(), Stop> {
    let head = r.read(8)?;
    if head & 0x80 != 0 {
        return Err(Stop::Bad);
    }
    let kind = (head >> 1) & 0x3F;
    let wasted = if head & 1 != 0 { r.unary()? + 1 } else { 0 };
    if wasted >= bits {
        return Err(Stop::Bad);
    }
    let bits = bits - wasted;
    match kind {
        0 => {
            let v = r.signed(bits)?;
            out.fill(v);
        }
        1 => {
            for s in out.iter_mut() {
                *s = r.signed(bits)?;
            }
        }
        8..=12 => {
            let order = (kind - 8) as usize;
            if order > out.len() {
                return Err(Stop::Bad);
            }
            for s in &mut out[..order] {
                *s = r.signed(bits)?;
            }
            residual(r, out, order)?;
            fixed(out, order);
        }
        32..=63 => {
            let order = (kind - 31) as usize;
            if order > out.len() {
                return Err(Stop::Bad);
            }
            for s in &mut out[..order] {
                *s = r.signed(bits)?;
            }
            let precision = r.read(4)? + 1;
            if precision == 16 {
                return Err(Stop::Bad);
            }
            let shift = r.signed(5)?;
            if shift < 0 {
                return Err(Stop::Bad);
            }
            let mut coefs = [0i32; 32];
            for c in &mut coefs[..order] {
                *c = r.signed(precision)?;
            }
            residual(r, out, order)?;
            lpc(out, &coefs[..order], shift as u32);
        }
        _ => return Err(Stop::Bad),
    }
    if wasted > 0 {
        out.iter_mut().for_each(|s| *s <<= wasted);
    }
    Ok(())
}

/// The residual after `order` warm-up samples, Rice coded in partitions.
fn residual(r: &mut Bits, out: &mut [i32], order: usize) -> Result<(), Stop> {
    let (pbits, escape) = match r.read(2)? {
        0 => (4, 15),
        1 => (5, 31),
        _ => return Err(Stop::Bad),
    };
    let porder = r.read(4)?;
    let n = out.len();
    let parts = 1usize << porder;
    if !n.is_multiple_of(parts) || n / parts < order {
        return Err(Stop::Bad);
    }
    let mut at = order;
    for p in 0..parts {
        let end = (p + 1) * (n / parts);
        let k = r.read(pbits)?;
        if k == escape {
            let raw = r.read(5)?;
            for s in &mut out[at..end] {
                *s = if raw == 0 { 0 } else { r.signed(raw)? };
            }
        } else {
            for s in &mut out[at..end] {
                let q = r.unary()?;
                let u = (q << k) | r.read(k)?;
                *s = (u >> 1) as i32 ^ -((u & 1) as i32);
            }
        }
        at = end;
    }
    Ok(())
}

/// FLAC's fixed predictors: each sample the residual plus its prediction
/// from the ones before (orders 0 to 4).
fn fixed(s: &mut [i32], order: usize) {
    for i in order..s.len() {
        let p = match order {
            0 => 0,
            1 => s[i - 1],
            2 => 2 * s[i - 1] - s[i - 2],
            3 => 3 * s[i - 1] - 3 * s[i - 2] + s[i - 3],
            _ => 4 * s[i - 1] - 6 * s[i - 2] + 4 * s[i - 3] - s[i - 4],
        };
        s[i] = s[i].wrapping_add(p);
    }
}

/// The linear predictor: each sample the residual plus its coefficients
/// times the ones before, shifted (64-bit sums: 24-bit samples and 15-bit
/// coefficients at order 32 overflow 32).
fn lpc(s: &mut [i32], coefs: &[i32], shift: u32) {
    let order = coefs.len();
    for i in order..s.len() {
        let mut acc: i64 = 0;
        for (j, &c) in coefs.iter().enumerate() {
            acc += i64::from(c) * i64::from(s[i - 1 - j]);
        }
        s[i] = s[i].wrapping_add((acc >> shift) as i32);
    }
}

/// A big-endian bit reader over a frame's bytes, a 64-bit cache refilled
/// a byte at a time.
struct Bits<'a> {
    b: &'a [u8],
    at: usize,
    cache: u64,
    n: u32,
}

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

    /// `k` bits (up to 32) as unsigned.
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

    /// `k` bits (1 to 32) as two's complement.
    fn signed(&mut self, k: u32) -> Result<i32, More> {
        let v = self.read(k)?;
        Ok(if k == 32 {
            v as i32
        } else {
            ((v << (32 - k)) as i32) >> (32 - k)
        })
    }

    /// Zeros before the next one, the one taken.
    fn unary(&mut self) -> Result<u32, More> {
        let mut count = 0;
        loop {
            if self.n == 0 {
                self.refill();
                if self.n == 0 {
                    return Err(More);
                }
            }
            let lz = self.cache.leading_zeros();
            if lz < self.n {
                let k = lz + 1;
                self.cache = if k >= 64 { 0 } else { self.cache << k };
                self.n -= k;
                return Ok(count + lz);
            }
            count += self.n;
            (self.cache, self.n) = (0, 0);
            if count > 1 << 24 {
                return Err(More);
            }
        }
    }

    /// To the next byte's start.
    fn align(&mut self) {
        let drop = self.n % 8;
        self.cache = if drop == 0 {
            self.cache
        } else {
            self.cache << drop
        };
        self.n -= drop;
    }

    /// The bytes read (at a byte's start, after [`Self::align`]).
    fn byte_pos(&self) -> usize {
        self.at - (self.n / 8) as usize
    }
}

/// CRC-8, polynomial 0x07 (the frame header's).
fn crc8(b: &[u8]) -> u8 {
    let mut c = 0u8;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
        }
    }
    c
}

/// CRC-16, polynomial 0x8005 (the frame's), a table built at compile time.
fn crc16(b: &[u8]) -> u16 {
    b.iter().fold(0u16, |c, &x| {
        (c << 8) ^ CRC16[usize::from((c >> 8) as u8 ^ x)]
    })
}

static CRC16: [u16; 256] = {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x8005
            } else {
                c << 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

#[cfg(test)]
mod tests;
