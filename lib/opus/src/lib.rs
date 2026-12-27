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
//! - **SILK and hybrid** (`silk.rs`): voice and low-rate frames, the
//!   standard's symbols and its bit-exact LPC path, libopus' reconstruction
//!   and resampler; a hybrid frame's CELT from band 17 laid over SILK; the
//!   redundant 5 ms CELT frames at mode switches cross-faded in.
//!
//! Refused (`Bad::Refused`): more than two channels (a mapping family's
//! multistream). Not yet as libopus (C122): a mode switch with no
//! redundant frame plays the new mode at once where libopus bridges 2.5 ms
//! with its loss concealment.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod celt;
mod range;
mod silk;
mod silk_tables;
mod tables;

use celt::{Celt, Frame, at};
use range::Range;
use silk::{Call, Silk};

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
/// The decoded samples (one word each, interleaved), SILK's history, a
/// redundant 5 ms CELT frame or a mode switch's concealed bridge (SILK's
/// 10 ms), then the packet's bytes (four to a word),
/// last so the rest can be lent while a range decoder reads it.
const PCM: usize = at::END;
const SILK: usize = PCM + MAX_CH * MAX_PACKET;
const REDUN: usize = SILK + silk::WORDS;
const PKT: usize = REDUN + MAX_CH * 480;
/// The longest packet taken: 510 kb/s for 120 ms.
const PKT_BYTES: usize = 7680;

/// The three coding modes (RFC 6716 3.1).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    None,
    Silk,
    Hybrid,
    Celt,
}
/// Words of the player's arena the decoder needs.
pub const ARENA: usize = PKT + PKT_BYTES / 4;

/// An Ogg Opus stream's decoder.
pub struct Decoder {
    heads: u8,
    channels: usize,
    pre_skip: u32,
    /// The header's output gain as 2^(e / 2^16), and its factor in Q14.
    gain: i32,
    /// The soft clip's last bend per channel, carried into the next packet
    /// while its half-wave lasts.
    declip: [i64; 2],
    celt: Celt,
    silk: Silk,
    /// The last frame's mode, and whether it ended in a redundant CELT
    /// frame (RFC 6716 4.5).
    prev_mode: Mode,
    prev_redundancy: bool,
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
            declip: [0; 2],
            celt: Celt::new(),
            silk: Silk::new(),
            prev_mode: Mode::None,
            prev_redundancy: false,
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
        if arena.len() >= ARENA {
            self.silk.reset(arena, SILK);
        }
        self.prev_mode = Mode::None;
        self.prev_redundancy = false;
        self.declip = [0; 2];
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
        let (main, pkt) = arena.split_at_mut(PKT);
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
        let (mode, bw) = match config {
            0..=11 => (Mode::Silk, usize::from(config / 4)),
            12..=15 => (Mode::Hybrid, 3 + usize::from((config - 12) / 2)),
            _ => (Mode::Celt, [0, 2, 3, 4][usize::from((config - 16) / 4)]),
        };
        let stream_c = if toc & 4 != 0 { 2 } else { 1 };
        let mut off = at_;
        for (k, &sz) in sizes.iter().enumerate().take(count) {
            let out = PCM + k * per * self.channels;
            self.frame(main, pkt, off, sz, mode, bw, per, stream_c, out);
            off += sz;
        }
        self.made = per * count;
        let n = self.made * self.channels;
        if self.gain != 1 << 14 {
            for v in &mut main[PCM..PCM + n] {
                *v = ((i64::from(*v) * i64::from(self.gain) + (1 << 13)) >> 14) as i32;
            }
        }
        soft_clip(&mut main[PCM..PCM + n], self.channels, &mut self.declip);
        self.bytes += len as u64;
        self.samples += self.made as u64;
        Ok(self.made)
    }

    /// `n` samples per channel from sample `from` of the last packet into
    /// `out`.
    pub fn out16(&self, arena: &[i32], from: usize, out: &mut [[i16; 1152]; 2], n: usize) {
        let cc = self.channels.max(1);
        let n = n.min(self.made.saturating_sub(from)).min(1152);
        for j in 0..n {
            for c in 0..cc {
                out[c][j] = arena[PCM + (from + j) * cc + c].clamp(-32768, 32767) as i16;
            }
            if cc == 1 {
                out[1][j] = out[0][j];
            }
        }
    }
}

impl Decoder {
    /// One Opus frame of `n` samples per channel from the packet's bytes
    /// `off..off + len` into `main[out..]` (libopus' `opus_decode_frame`).
    #[allow(clippy::too_many_arguments)]
    fn frame(
        &mut self,
        main: &mut [i32],
        pkt: &[i32],
        off: usize,
        len: usize,
        mode: Mode,
        bw: usize,
        n: usize,
        sc: usize,
        out: usize,
    ) {
        const F20: usize = 960;
        const F5: usize = 240;
        const F2_5: usize = 120;
        let cc = self.channels;
        let end = [13, 17, 17, 19, 21][bw];
        // an empty SILK or hybrid frame (a gap the encoder left): quiet
        if len <= 1 && mode != Mode::Celt {
            main[out..out + n * cc].fill(0);
            return;
        }
        let mut len = len;
        let mut ec = Range::new(pkt, off as u32, len as u32);
        // a switch between CELT and SILK (or hybrid) with no redundant frame
        // to bridge it: 5 ms of the old mode's concealment, faded in
        let prev = self.prev_mode;
        let mut transition = prev != Mode::None
            && ((mode == Mode::Celt && prev != Mode::Celt && !self.prev_redundancy)
                || (mode != Mode::Celt && prev == Mode::Celt));
        if transition && mode == Mode::Celt {
            self.conceal(main, n.min(F5));
        }
        if mode != Mode::Celt {
            if self.prev_mode == Mode::Celt {
                self.silk.reset(main, SILK);
            }
            let khz = [8, 12, 16, 16, 16][bw];
            let mut done = 0;
            while done < n {
                let call = Call {
                    khz,
                    ms: n / 48,
                    stream_c: sc,
                    api_c: cc,
                    first: done == 0,
                    lost: false,
                };
                done += self
                    .silk
                    .decode(main, SILK, &mut ec, &call, out + done * cc);
            }
        }
        // a redundant CELT frame after SILK's bits (RFC 6716 4.5.1)
        let mut redundancy = false;
        let mut celt_to_silk = false;
        let mut red = 0usize;
        let hybrid = i32::from(mode == Mode::Hybrid);
        if mode != Mode::Celt && ec.tell() + 17 + 20 * hybrid <= 8 * len as i32 {
            redundancy = mode == Mode::Silk || ec.bit_logp(12);
            if redundancy {
                celt_to_silk = ec.bit_logp(1);
                red = if mode == Mode::Hybrid {
                    ec.uint(256) as usize + 2
                } else {
                    len.saturating_sub(((ec.tell() + 7) >> 3) as usize)
                };
                if red > len || (len - red) * 8 < ec.tell() as usize {
                    red = 0;
                    redundancy = false;
                } else {
                    len -= red;
                }
                ec.shrink(red as u32);
            }
        }
        if redundancy {
            transition = false;
        }
        if transition && mode != Mode::Celt {
            self.conceal(main, n.min(F5));
        }
        let start = if mode == Mode::Celt { 0 } else { 17 };
        let fr = |start: usize, n: usize| Frame {
            start,
            end,
            c: sc,
            cc,
            n,
        };
        if redundancy && celt_to_silk {
            let mut rc = Range::new(pkt, (off + len) as u32, red as u32);
            self.celt.decode(main, &mut rc, &fr(0, F5));
            self.celt.deemphasis(main, F5, cc, REDUN, false);
        }
        if mode != Mode::Silk {
            if mode != self.prev_mode && self.prev_mode != Mode::None && !self.prev_redundancy {
                self.celt.reset(main);
            }
            let cn = n.min(F20);
            self.celt.decode(main, &mut ec, &fr(start, cn));
            self.celt
                .deemphasis(main, cn, cc, out, mode == Mode::Hybrid);
        } else if self.prev_mode == Mode::Hybrid
            && !(redundancy && celt_to_silk && self.prev_redundancy)
        {
            // the CELT layer's tail let out by a silent frame
            let quiet = [0xFFFF_i32];
            let mut rs = Range::new(&quiet, 0, 2);
            self.celt.decode(main, &mut rs, &fr(0, F2_5));
            self.celt.deemphasis(main, F2_5, cc, out, true);
        }
        if redundancy && !celt_to_silk {
            self.celt.reset(main);
            let mut rc = Range::new(pkt, (off + len) as u32, red as u32);
            self.celt.decode(main, &mut rc, &fr(0, F5));
            self.celt.deemphasis(main, F5, cc, REDUN, false);
            let at = out + (n - F2_5) * cc;
            fade(main, at, REDUN + F2_5 * cc, at, cc);
        }
        if redundancy && celt_to_silk {
            main.copy_within(REDUN..REDUN + F2_5 * cc, out);
            fade(
                main,
                REDUN + F2_5 * cc,
                out + F2_5 * cc,
                out + F2_5 * cc,
                cc,
            );
        }
        if transition {
            if n >= F5 {
                main.copy_within(REDUN..REDUN + F2_5 * cc, out);
                fade(
                    main,
                    REDUN + F2_5 * cc,
                    out + F2_5 * cc,
                    out + F2_5 * cc,
                    cc,
                );
            } else {
                fade(main, REDUN, out, out, cc);
            }
        }
        self.prev_mode = mode;
        self.prev_redundancy = redundancy && !celt_to_silk;
    }

    /// `len` samples per channel of the last mode's concealment into
    /// `REDUN` (libopus' `opus_decode_frame` with no data): SILK's (10 ms
    /// made, the first `len` used), a hybrid frame's with CELT's noise over
    /// its upper bands, or CELT's pitch-based.
    fn conceal(&mut self, main: &mut [i32], len: usize) {
        let cc = self.channels;
        let mode = if self.prev_redundancy {
            Mode::Celt
        } else {
            self.prev_mode
        };
        match mode {
            Mode::Silk | Mode::Hybrid => {
                let (khz, stream_c) = self.silk.last();
                let call = Call {
                    khz,
                    ms: 10,
                    stream_c,
                    api_c: cc,
                    first: true,
                    lost: true,
                };
                let none = [0i32];
                let mut ec = Range::new(&none, 0, 0);
                self.silk.decode(main, SILK, &mut ec, &call, REDUN);
                if mode == Mode::Hybrid {
                    self.celt.conceal(main, len, cc, 17);
                    self.celt.deemphasis(main, len, cc, REDUN, true);
                }
            }
            Mode::Celt => {
                self.celt.conceal(main, len, cc, 0);
                self.celt.deemphasis(main, len, cc, REDUN, false);
            }
            Mode::None => main[REDUN..REDUN + len * cc].fill(0),
        }
    }
}

/// Samples past full scale bent back under it (libopus'
/// `opus_pcm_soft_clip`, in integers): each half-wave holding one gets
/// x + a x^2 with `a` set so its peak lands exactly at full scale, a
/// smooth curve where a hard clip would square the top off and spray
/// harmonics. `a` is Q32 of 1/32768 units (a x^2 >> 47).
fn soft_clip(x: &mut [i32], cc: usize, mem: &mut [i64; 2]) {
    const ONE: i64 = 32768;
    let n = x.len() / cc;
    for v in x.iter_mut() {
        *v = (*v).clamp(-2 * ONE as i32, 2 * ONE as i32);
    }
    let bend = |v: i32, a: i64| {
        let v = i64::from(v);
        (v + ((a * v * v + (1 << 46)) >> 47)) as i32
    };
    for (c, m) in mem.iter_mut().enumerate().take(cc) {
        let at = |i: usize| i * cc + c;
        let mut a = *m;
        // the last packet's half-wave, to its end
        for i in 0..n {
            if i64::from(x[at(i)]) * a >= 0 {
                break;
            }
            x[at(i)] = bend(x[at(i)], a);
        }
        let mut curr = 0;
        let x0 = x[at(0)];
        loop {
            let Some(i) = (curr..n).find(|&i| i64::from(x[at(i)]).abs() > ONE) else {
                a = 0;
                break;
            };
            let xi = i64::from(x[at(i)]);
            let (mut start, mut end, mut peak, mut max) = (i, i, i, xi.abs());
            while start > 0 && xi * i64::from(x[at(start - 1)]) >= 0 {
                start -= 1;
            }
            while end < n && xi * i64::from(x[at(end)]) >= 0 {
                let v = i64::from(x[at(end)]).abs();
                if v > max {
                    max = v;
                    peak = end;
                }
                end += 1;
            }
            let special = start == 0 && xi * i64::from(x[at(0)]) >= 0;
            a = (((max - ONE) * ONE) << 32) / (max * max);
            if xi > 0 {
                a = -a;
            }
            for k in start..end {
                x[at(k)] = bend(x[at(k)], a);
            }
            if special && peak >= 2 {
                // a ramp from the frame's first sample to the peak, so the
                // bend does not jump where the packet starts
                let offset0 = i64::from(x0 - x[at(0)]);
                for k in curr..peak {
                    let off = offset0 - offset0 * (k - curr + 1) as i64 / peak as i64;
                    x[at(k)] = (i64::from(x[at(k)]) + off).clamp(-ONE, ONE) as i32;
                }
            }
            curr = end;
            if curr == n {
                break;
            }
        }
        *m = a;
    }
}

/// 2.5 ms cross-faded from `a` into `b`, into `out` (libopus'
/// `smooth_fade`: the window's square as the weight).
fn fade(main: &mut [i32], a: usize, b: usize, out: usize, cc: usize) {
    for i in 0..120 {
        let w = Celt::fade_weight(main, i);
        for c in 0..cc {
            let (x, y) = (
                i64::from(main[a + i * cc + c]),
                i64::from(main[b + i * cc + c]),
            );
            main[out + i * cc + c] = (x + (((y - x) * w) >> 31)) as i32;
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
