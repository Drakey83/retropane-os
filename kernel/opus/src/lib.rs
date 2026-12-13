//! Opus for the music player (R758, docs/design/music-rule0.md): the open
//! codec of WhatsApp and Telegram voice notes, YouTube's audio, Discord,
//! and a growing share of downloaded music, in Ogg (`.opus`). A packet in
//! (one or more pieces, as Ogg's pages cut it), up to 120 ms of 48 kHz
//! samples per channel out.
//!
//! Rule 0 (vendor way; ours; why it wins):
//! - **libopus** (Xiph's, in FFmpeg, Android and every browser) decodes in
//!   floating point, or in its fixed build with Q14 vectors, Q10 log
//!   energies and 16-bit windows, a table per FFT size and a 5 KB table of
//!   CWRS row sums; WM5 on the X51v plays no Opus at all.
//! - **Ours** keeps the standard's integers exactly where they decide what
//!   the bitstream means (the range decoder, the allocation, the band
//!   splits, CWRS) and its own precision where they only shape the sound:
//!   Q24 vectors, Q16 energies, 31-bit windows and twiddles made at a
//!   stream's start by an integer sin, CWRS rows built as each vector is
//!   read, every frame's spectrum scaled by its loudest band before the
//!   IMDCT (the shared mixed-radix FFT in `rp-mdct`). No allocation: the
//!   history, tables and the packet itself live in the arena the player
//!   lends (FLAC's block).
//! - **Proven** against libopus' own decode of libopus' streams (tests):
//!   every CELT frame size, mono and stereo, narrow to full band.
//!
//! Refused (`Bad::Refused`): more than two channels (a mapping family's
//! multistream), and for now SILK and hybrid frames (C122).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod celt;
mod range;
mod tables;

use celt::{Celt, Frame, at};
use range::Range;

/// Why a packet or header was not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// Not a valid Opus header or packet.
    Broken,
    /// Valid, but a feature this decoder does not take (C122).
    Refused,
}

/// Most channels decoded.
pub const MAX_CH: usize = 2;
/// Samples per channel a packet can hold at most (120 ms at 48 kHz).
pub const MAX_PACKET: usize = 5760;
/// The decoded samples (one word each, interleaved), then the packet's
/// bytes (four to a word).
const PCM: usize = at::END;
const PKT: usize = PCM + MAX_CH * MAX_PACKET;
/// The longest packet taken: 510 kb/s for 120 ms.
const PKT_BYTES: usize = 7680;
/// Words of the player's arena the decoder needs.
pub const ARENA: usize = PKT + PKT_BYTES / 4;

/// An Ogg Opus stream's decoder.
pub struct Decoder {
    heads: u8,
    channels: usize,
    pre_skip: u32,
    /// The header's output gain as 2^(e / 2^16), and its factor in Q14.
    gain: i32,
    celt: Celt,
    /// Samples per channel the last packet made, and its bytes and length
    /// (for the bit rate).
    made: usize,
    bytes: u64,
    samples: u64,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// A decoder awaiting a stream's headers.
    pub const fn new() -> Self {
        Self {
            heads: 0,
            channels: 0,
            pre_skip: 0,
            gain: 1 << 14,
            celt: Celt::new(),
            made: 0,
            bytes: 0,
            samples: 0,
        }
    }

    /// For a new stream: its headers to be read again.
    pub fn restart(&mut self) {
        *self = Self::new();
    }

    /// Both headers read: audio packets may follow.
    pub fn ready(&self) -> bool {
        self.heads >= 2
    }

    /// The stream's channels (1 or 2).
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Opus always decodes at 48 kHz.
    pub fn rate(&self) -> u32 {
        48_000
    }

    /// Samples the encoder put before the music (the stream's first
    /// granule counts them).
    pub fn pre_skip(&self) -> u32 {
        self.pre_skip
    }

    /// The average bit rate of what has played, in bits a second.
    pub fn bitrate(&self) -> u32 {
        (self.bytes * 8 * 48_000)
            .checked_div(self.samples)
            .unwrap_or(0) as u32
    }

    /// After a seek: the decoder's memory of the frames before cleared.
    pub fn reset(&mut self, arena: &mut [i32]) {
        self.celt.reset(arena);
    }

    /// Samples per channel of a packet, from its first two bytes.
    pub fn samples_of(first: &[u8]) -> Option<usize> {
        let toc = *first.first()?;
        let per = frame_size(toc);
        let count = match toc & 3 {
            0 => 1,
            1 | 2 => 2,
            _ => usize::from(*first.get(1)? & 0x3F),
        };
        let n = per * count;
        (n <= MAX_PACKET && count > 0).then_some(n)
    }

    /// An `OpusHead` or `OpusTags` packet; `true` once both are read.
    pub fn header(&mut self, parts: &[&[u8]]) -> Result<bool, Bad> {
        let mut h = [0u8; 21];
        let got = gather(parts, &mut h);
        match self.heads {
            0 => {
                if got < 19 || &h[..8] != b"OpusHead" || h[8] >> 4 != 0 {
                    return Err(Bad::Broken);
                }
                let ch = usize::from(h[9]);
                let family = h[18];
                if ch == 0 {
                    return Err(Bad::Broken);
                }
                // a mapping family other than 0 is a multistream; one
                // stream of one or two channels in order is still ours
                let simple = family == 0 || (got >= 21 && h[19] == 1 && h[20] == u8::from(ch == 2));
                if ch > MAX_CH || !simple {
                    return Err(Bad::Refused);
                }
                self.channels = ch;
                self.pre_skip = u32::from(u16::from_le_bytes([h[10], h[11]]));
                // the output gain, Q8 dB: 10^(g/20) = 2^(g x log2(10)/20)
                let g = i32::from(i16::from_le_bytes([h[16], h[17]]));
                let (m, e) = celt::exp2_pub(g * 42_521 / 1000);
                self.gain = if e >= 0 {
                    (m >> (16 - e).max(0)).min(1 << 20)
                } else {
                    m >> (16 - e).min(31)
                };
                self.heads = 1;
                Ok(false)
            }
            1 => {
                if got < 8 || &h[..8] != b"OpusTags" {
                    return Err(Bad::Broken);
                }
                self.heads = 2;
                Ok(true)
            }
            _ => Err(Bad::Broken),
        }
    }

    /// An audio packet decoded into the arena; samples per channel made.
    pub fn packet(&mut self, arena: &mut [i32], parts: &[&[u8]]) -> Result<usize, Bad> {
        if !self.ready() || arena.len() < ARENA {
            return Err(Bad::Broken);
        }
        self.celt.make_tables(arena);
        let (work, rest) = arena.split_at_mut(PCM);
        let (pcm, pkt) = rest.split_at_mut(PKT - PCM);
        // the pieces into the arena, four bytes to a word
        let mut len = 0usize;
        for p in parts {
            for &b in p.iter() {
                if len >= PKT_BYTES {
                    return Err(Bad::Refused);
                }
                let w = &mut pkt[len >> 2];
                let sh = (len & 3) * 8;
                *w = (*w & !(0xFF << sh)) | (i32::from(b) << sh);
                len += 1;
            }
        }
        let byte = |pkt: &[i32], i: usize| ((pkt[i >> 2] >> ((i & 3) * 8)) & 0xFF) as usize;
        if len == 0 {
            return Err(Bad::Broken);
        }
        // RFC 6716 3.2: the frames' lengths
        let toc = byte(pkt, 0) as u8;
        let per = frame_size(toc);
        let mut sizes = [0usize; 48];
        let mut at_ = 1usize;
        let mut count = 1usize;
        let size_of = |pkt: &[i32], at_: &mut usize| -> Option<usize> {
            if *at_ >= len {
                return None;
            }
            let b0 = byte(pkt, *at_);
            *at_ += 1;
            if b0 < 252 {
                Some(b0)
            } else {
                if *at_ >= len {
                    return None;
                }
                let b1 = byte(pkt, *at_);
                *at_ += 1;
                Some(b0 + 4 * b1)
            }
        };
        let mut end = len;
        match toc & 3 {
            0 => sizes[0] = len - 1,
            1 => {
                if !(len - 1).is_multiple_of(2) {
                    return Err(Bad::Broken);
                }
                count = 2;
                sizes[0] = (len - 1) / 2;
                sizes[1] = sizes[0];
            }
            2 => {
                count = 2;
                sizes[0] = size_of(pkt, &mut at_).ok_or(Bad::Broken)?;
                sizes[1] = len.checked_sub(at_ + sizes[0]).ok_or(Bad::Broken)?;
            }
            _ => {
                if len < 2 {
                    return Err(Bad::Broken);
                }
                let ch = byte(pkt, 1);
                at_ = 2;
                count = ch & 0x3F;
                if count == 0 || per * count > MAX_PACKET {
                    return Err(Bad::Broken);
                }
                if ch & 0x40 != 0 {
                    // padding at the end
                    let mut pad = 0usize;
                    loop {
                        if at_ >= len {
                            return Err(Bad::Broken);
                        }
                        let b = byte(pkt, at_);
                        at_ += 1;
                        pad += if b == 255 { 254 } else { b };
                        if b != 255 {
                            break;
                        }
                    }
                    end = len.checked_sub(pad).ok_or(Bad::Broken)?;
                }
                if ch & 0x80 != 0 {
                    let mut sum = 0;
                    for s in sizes.iter_mut().take(count - 1) {
                        *s = size_of(pkt, &mut at_).ok_or(Bad::Broken)?;
                        sum += *s;
                    }
                    sizes[count - 1] = end.checked_sub(at_ + sum).ok_or(Bad::Broken)?;
                } else {
                    let all = end.checked_sub(at_).ok_or(Bad::Broken)?;
                    if all % count != 0 {
                        return Err(Bad::Broken);
                    }
                    for s in sizes.iter_mut().take(count) {
                        *s = all / count;
                    }
                }
            }
        }
        if at_ + sizes[..count].iter().sum::<usize>() > end
            || sizes[..count].iter().any(|&s| s > 1275)
        {
            return Err(Bad::Broken);
        }
        let config = toc >> 3;
        if config < 16 {
            return Err(Bad::Refused);
        }
        let stream_c = if toc & 4 != 0 { 2 } else { 1 };
        let bw_end = [13, 17, 19, 21][usize::from((config - 16) / 4)];
        let cc = self.channels;
        let mut off = at_;
        for (k, &sz) in sizes.iter().enumerate().take(count) {
            let f = Frame {
                start: 0,
                end: bw_end,
                c: stream_c,
                cc,
                n: per,
            };
            let mut ec = Range::new(pkt, off as u32, sz as u32);
            self.celt.decode(work, &mut ec, &f);
            self.celt
                .deemphasis(work, per, cc, &mut pcm[k * per * cc..(k + 1) * per * cc]);
            off += sz;
        }
        self.made = per * count;
        self.bytes += len as u64;
        self.samples += self.made as u64;
        Ok(self.made)
    }

    /// `n` samples per channel from sample `from` of the last packet into
    /// `out`, the header's output gain applied.
    pub fn out16(&self, arena: &[i32], from: usize, out: &mut [[i16; 1152]; 2], n: usize) {
        let cc = self.channels.max(1);
        let n = n.min(self.made.saturating_sub(from)).min(1152);
        for j in 0..n {
            for c in 0..cc {
                let v = arena[PCM + (from + j) * cc + c];
                let v = if self.gain == 1 << 14 {
                    v
                } else {
                    (v * self.gain + (1 << 13)) >> 14
                };
                out[c][j] = v.clamp(-32768, 32767) as i16;
            }
            if cc == 1 {
                out[1][j] = out[0][j];
            }
        }
    }
}

/// Samples per channel of each frame a TOC byte announces (RFC 6716 3.1).
fn frame_size(toc: u8) -> usize {
    let config = usize::from(toc >> 3);
    if config >= 16 {
        120 << (config & 3)
    } else if config >= 12 {
        480 << (config & 1)
    } else {
        [480, 960, 1920, 2880][config & 3]
    }
}

/// The pieces' first bytes into `buf`; how many.
fn gather(parts: &[&[u8]], buf: &mut [u8]) -> usize {
    let mut n = 0;
    for p in parts {
        for &b in p.iter() {
            if n == buf.len() {
                return n;
            }
            buf[n] = b;
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests;
