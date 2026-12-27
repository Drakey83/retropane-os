//! Apple Lossless (ALAC) for the music player (R759, R758): the codec
//! Apple published in 2011, as M4A songs carry it.
//!
//! A packet is a run of elements (a mono one, a stereo pair, fill and data
//! to step over) ended by an end tag. Each channel's residuals are coded
//! with an adaptive Golomb code whose parameter follows a running mean
//! (zero runs coded apart when the mean sinks), then undone by a
//! sign-adaptive LPC (its coefficients nudged after every sample by the
//! residual's sign); a pair may be mixed (mid and a weighted side), and
//! 20 and 24-bit audio keeps its low bytes uncoded beside the rest.
//!
//! Ours decodes each channel in place in the player's shared block (the
//! residuals become the samples, the mix is undone in place, the uncoded
//! low bytes read again from where they sit rather than buffered), so
//! ALAC needs no memory of its own; 24-bit is taken to 16 with TPDF dither
//! as FLAC is. Every read is bounds-checked: a damaged packet is refused,
//! never read past.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// The longest frame taken (samples a channel): the shared block's.
pub const MAX_FRAME: usize = 16_384;

/// The codec's settings (the M4A sample entry's `alac` box,
/// `ALACSpecificConfig`).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Config {
    /// Samples a channel in a whole frame.
    pub frame: u32,
    /// 16, 20 or 24.
    pub bits: u8,
    pb: u8,
    mb: u8,
    kb: u8,
    /// 1 or 2.
    pub channels: u8,
    max_run: u16,
    /// Hz.
    pub rate: u32,
}

impl Config {
    /// No stream yet.
    pub const EMPTY: Self = Self {
        frame: 0,
        bits: 16,
        pb: 0,
        mb: 0,
        kb: 0,
        channels: 0,
        max_run: 0,
        rate: 0,
    };

    /// The 24-byte config, or `None` for one we don't play (more than two
    /// channels, 32-bit, a frame longer than the block).
    #[must_use]
    pub fn parse(b: &[u8]) -> Option<Self> {
        let b = b.get(..24)?;
        let be32 = |k: usize| u32::from_be_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
        let c = Self {
            frame: be32(0),
            bits: b[5],
            pb: b[6],
            mb: b[7],
            kb: b[8],
            channels: b[9],
            max_run: u16::from_be_bytes([b[10], b[11]]),
            rate: be32(20),
        };
        let ok = b[4] == 0
            && (1..=MAX_FRAME as u32).contains(&c.frame)
            && matches!(c.bits, 16 | 20 | 24)
            && (1..=2).contains(&c.channels)
            && (1..=31).contains(&c.kb)
            && c.rate > 0;
        ok.then_some(c)
    }

    /// The 24 bytes [`Self::parse`] reads back as this config (how it
    /// crosses to the decoders' program, os-slim F5; the two fields the
    /// decoder doesn't keep, the largest frame and the mean bit rate, 0).
    #[must_use]
    pub fn bytes(&self) -> [u8; 24] {
        let mut b = [0u8; 24];
        b[..4].copy_from_slice(&self.frame.to_be_bytes());
        b[5..10].copy_from_slice(&[self.bits, self.pb, self.mb, self.kb, self.channels]);
        b[10..12].copy_from_slice(&self.max_run.to_be_bytes());
        b[20..].copy_from_slice(&self.rate.to_be_bytes());
        b
    }
}

/// Why a packet was not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// Damaged: read past its end, a value out of its range.
    Broken,
    /// A part we don't play (a coupling or program element, more
    /// channels than the config's).
    Refused,
}

/// The shared block ALAC decodes into: a channel a row.
pub type Block = [[i32; MAX_FRAME]; 2];

/// An ALAC stream's decoder.
pub struct Decoder {
    cfg: Config,
    /// The last packet's samples a channel.
    n: usize,
    seed: u32,
}

impl Decoder {
    /// A decoder for `cfg`.
    #[must_use]
    pub const fn new(cfg: Config) -> Self {
        Self {
            cfg,
            n: 0,
            seed: 0x2545_F491,
        }
    }

    /// The stream's settings.
    #[must_use]
    pub const fn config(&self) -> Config {
        self.cfg
    }

    /// Decodes one packet into `block`: samples a channel.
    ///
    /// # Errors
    /// A damaged packet, or one with parts we don't play.
    pub fn frame(&mut self, block: &mut Block, pkt: &[u8]) -> Result<usize, Bad> {
        let mut r = Bits { b: pkt, pos: 0 };
        let mut ch = 0usize;
        let mut n = None;
        loop {
            match r.read(3)? {
                // a mono element (or the low-frequency one, as mono)
                0 | 3 => {
                    if ch >= usize::from(self.cfg.channels) {
                        return Err(Bad::Refused);
                    }
                    let k = self.element(block, &mut r, ch, 1)?;
                    ch += 1;
                    n = Some(n.map_or(k, |m: usize| m.min(k)));
                }
                // a pair
                1 => {
                    if ch + 2 > usize::from(self.cfg.channels) {
                        return Err(Bad::Refused);
                    }
                    let k = self.element(block, &mut r, ch, 2)?;
                    ch += 2;
                    n = Some(n.map_or(k, |m: usize| m.min(k)));
                }
                // data: its bytes stepped over
                4 => {
                    r.read(4)?;
                    let align = r.read(1)? == 1;
                    let mut count = r.read(8)?;
                    if count == 255 {
                        count += r.read(8)?;
                    }
                    if align {
                        r.align();
                    }
                    r.skip(8 * count as usize)?;
                }
                // fill
                6 => {
                    let mut count = r.read(4)?;
                    if count == 15 {
                        count += r.read(8)? - 1;
                    }
                    r.skip(8 * count as usize)?;
                }
                7 => break,
                _ => return Err(Bad::Refused),
            }
            // every channel in: done, as Apple's decoder is
            if ch == usize::from(self.cfg.channels) {
                break;
            }
        }
        let n = n.ok_or(Bad::Broken)?;
        if ch != usize::from(self.cfg.channels) {
            return Err(Bad::Broken);
        }
        self.n = n;
        Ok(n)
    }

    /// One element of `chans` channels from channel `first`: samples.
    fn element(
        &mut self,
        block: &mut Block,
        r: &mut Bits,
        first: usize,
        chans: usize,
    ) -> Result<usize, Bad> {
        let cfg = self.cfg;
        // the element's tag, and 12 bits Apple leaves unused
        r.read(16)?;
        let partial = r.read(1)? == 1;
        let shifted = r.read(2)?;
        let escape = r.read(1)? == 1;
        let n = if partial {
            r.read(32)? as usize
        } else {
            cfg.frame as usize
        };
        if n == 0 || n > cfg.frame as usize || shifted > 2 {
            return Err(Bad::Broken);
        }
        let bits = u32::from(cfg.bits);
        let (rows, rest) = block.split_at_mut(1);
        let mut out: [&mut [i32]; 2] = [&mut rows[0][..n], &mut rest[0][..n]];
        if first == 1 {
            out.swap(0, 1);
        }
        if escape {
            // uncoded: every sample at full width, a sample of each
            // channel in turn
            for i in 0..n {
                for row in out.iter_mut().take(chans) {
                    row[i] = r.signed(bits)?;
                }
            }
            return Ok(n);
        }
        let ch_bits = bits - 8 * shifted + chans as u32 - 1;
        let mix_bits = r.read(8)?;
        let mix_res = r.read(8)? as u8 as i8 as i32;
        if mix_bits > 31 {
            return Err(Bad::Broken);
        }
        let mut pred = [Pred::default(); 2];
        for p in pred.iter_mut().take(chans) {
            let h = r.read(8)?;
            p.mode = h >> 4;
            p.den = h & 15;
            let h = r.read(8)?;
            p.pb = h >> 5;
            p.num = (h & 31) as usize;
            for c in p.coefs.iter_mut().take(p.num) {
                *c = r.read(16)? as u16 as i16 as i32;
            }
            if p.num > 0 && p.den == 0 {
                return Err(Bad::Broken);
            }
        }
        // the uncoded low bytes come first: their place kept, read last
        let low_at = r.pos;
        r.skip(8 * shifted as usize * chans * n)?;
        for (row, p) in out.iter_mut().zip(pred.iter_mut()).take(chans) {
            let pb = u32::from(cfg.pb) * p.pb / 4;
            residuals(r, row, &cfg, pb, ch_bits)?;
            if p.mode != 0 {
                unpredict(row, &mut [], 31, ch_bits, 0);
            }
            unpredict(row, &mut p.coefs[..p.num], p.num, ch_bits, p.den);
        }
        if chans == 2 && mix_res != 0 {
            let (u, v) = out.split_at_mut(1);
            for (a, b) in u[0].iter_mut().zip(v[0].iter_mut()) {
                let l = a
                    .wrapping_add(*b)
                    .wrapping_sub(mix_res.wrapping_mul(*b) >> mix_bits);
                *a = l;
                *b = l.wrapping_sub(*b);
            }
        }
        if shifted > 0 {
            let sh = 8 * shifted;
            let mut low = Bits {
                b: r.b,
                pos: low_at,
            };
            for i in 0..n {
                for row in out.iter_mut().take(chans) {
                    row[i] = (row[i] << sh) | low.read(sh)? as i32;
                }
            }
        }
        Ok(n)
    }

    /// `n` samples a channel from sample `from` of the last packet, as
    /// 16-bit (20 and 24-bit with TPDF dither); mono doubled.
    pub fn out16(&mut self, block: &Block, from: usize, out: &mut [[i16; 1152]; 2], n: usize) {
        let n = n.min(1152).min(self.n.saturating_sub(from));
        let bits = u32::from(self.cfg.bits);
        let ch = usize::from(self.cfg.channels);
        for c in 0..ch {
            for i in 0..n {
                let s = block[c][from + i];
                out[c][i] = if bits <= 16 {
                    s as i16
                } else {
                    let shift = bits - 16;
                    let one = 1i32 << shift;
                    let mask = one as u32 - 1;
                    let tri = (self.rand() & mask) as i32 - (self.rand() & mask) as i32;
                    ((s + tri + (one >> 1)) >> shift).clamp(-32_768, 32_767) as i16
                };
            }
        }
        if ch == 1 {
            let (a, b) = out.split_at_mut(1);
            b[0][..n].copy_from_slice(&a[0][..n]);
        }
    }

    /// The last packet's samples a channel.
    #[must_use]
    pub const fn samples(&self) -> usize {
        self.n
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

/// A channel's predictor, as its element gives it.
#[derive(Clone, Copy, Default)]
struct Pred {
    mode: u32,
    den: u32,
    pb: u32,
    num: usize,
    coefs: [i32; 32],
}

/// The packet's bits, most significant first, every read checked.
struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    /// 32 bits from `pos`, zeros past the end.
    fn peek32(&self, pos: usize) -> u32 {
        let k = pos >> 3;
        let mut w = 0u64;
        for i in 0..5 {
            w = (w << 8) | u64::from(self.b.get(k + i).copied().unwrap_or(0));
        }
        ((w << (pos & 7)) >> 8) as u32
    }

    fn read(&mut self, n: u32) -> Result<u32, Bad> {
        if n == 0 {
            return Ok(0);
        }
        let end = self.pos + n as usize;
        if end > self.b.len() * 8 {
            return Err(Bad::Broken);
        }
        let v = self.peek32(self.pos) >> (32 - n);
        self.pos = end;
        Ok(v)
    }

    fn signed(&mut self, n: u32) -> Result<i32, Bad> {
        let v = self.read(n)? as i32;
        Ok((v << (32 - n)) >> (32 - n))
    }

    fn skip(&mut self, n: usize) -> Result<(), Bad> {
        if self.pos + n > self.b.len() * 8 {
            return Err(Bad::Broken);
        }
        self.pos += n;
        Ok(())
    }

    fn align(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }
}

const QBSHIFT: u32 = 9;
const QB: u32 = 1 << QBSHIFT;
const MAX_PREFIX: u32 = 9;

/// A channel's residuals by the adaptive Golomb code (Apple's
/// `dyn_decomp`): the parameter from the running mean `mb`, zero runs
/// coded apart while the mean is low.
fn residuals(
    r: &mut Bits,
    out: &mut [i32],
    cfg: &Config,
    pb: u32,
    ch_bits: u32,
) -> Result<(), Bad> {
    let n = out.len();
    let kb = u32::from(cfg.kb);
    let wb = (1u32 << kb) - 1;
    let mut mb = u32::from(cfg.mb);
    let mut zmode = 0u32;
    let mut c = 0;
    let limit = r.b.len() * 8;
    while c < n {
        let m = mb >> QBSHIFT;
        let k = (31 - (m + 3).leading_zeros()).min(kb);
        let mm = (1u32 << k) - 1;
        // the value: a unary prefix, then k bits (one fewer when they
        // would read 0 or 1), or an escape of the full width
        let s = r.peek32(r.pos);
        let pre = (!s).leading_zeros();
        let v = if pre >= MAX_PREFIX {
            r.pos += MAX_PREFIX as usize;
            if ch_bits > 32 {
                return Err(Bad::Broken);
            }
            let w = r.peek32(r.pos);
            let v = if ch_bits == 32 {
                w
            } else {
                w >> (32 - ch_bits)
            };
            r.pos += ch_bits as usize;
            v
        } else {
            r.pos += pre as usize + 1;
            let mut v = pre;
            if k != 1 {
                let x = (s << (pre + 1)) >> (32 - k);
                r.pos += k as usize - 1;
                v = pre.wrapping_mul(mm);
                if x >= 2 {
                    v = v.wrapping_add(x - 1);
                    r.pos += 1;
                }
            }
            v
        };
        if r.pos > limit {
            return Err(Bad::Broken);
        }
        let nd = v.wrapping_add(zmode);
        let mag = (nd.wrapping_add(1) >> 1) as i32;
        out[c] = if nd & 1 != 0 { -mag } else { mag };
        c += 1;
        mb = pb
            .wrapping_mul(v.wrapping_add(zmode))
            .wrapping_add(mb)
            .wrapping_sub(pb.wrapping_mul(mb) >> QBSHIFT);
        if v > 0xFFFF {
            mb = 0xFFFF;
        }
        zmode = 0;
        if (mb << 2) < QB && c < n {
            // a run of zeros
            zmode = 1;
            let k = mb.leading_zeros() - 24 + ((mb + 16) >> 6);
            let mz = ((1u32 << k) - 1) & wb;
            let s = r.peek32(r.pos);
            let pre = (!s).leading_zeros();
            let run = if pre >= MAX_PREFIX {
                r.pos += MAX_PREFIX as usize + 16;
                (s << MAX_PREFIX) >> 16
            } else {
                r.pos += pre as usize + 1;
                let x = (s << (pre + 1)) >> (32 - k);
                r.pos += k as usize;
                let mut v = pre.wrapping_mul(mz).wrapping_add(x).wrapping_sub(1);
                if x < 2 {
                    v = v.wrapping_sub(x.wrapping_sub(1));
                    r.pos -= 1;
                }
                v
            } as usize;
            if r.pos > limit || c + run > n {
                return Err(Bad::Broken);
            }
            out[c..c + run].fill(0);
            c += run;
            if run >= 65_535 {
                zmode = 0;
            }
            mb = 0;
        }
    }
    Ok(())
}

fn sign(v: i32) -> i32 {
    v.signum()
}

/// The sign-adaptive LPC undone in place (Apple's `unpc_block`): `num`
/// coefficients (31: a plain running sum), each nudged after a sample by
/// the residual's sign until the residual is spent.
fn unpredict(x: &mut [i32], coefs: &mut [i32], num: usize, ch_bits: u32, den: u32) {
    let n = x.len();
    let sh = 32 - ch_bits;
    let wrap = |v: i32| v.wrapping_shl(sh) >> sh;
    if num == 0 || n < 2 {
        return;
    }
    if num == 31 {
        for j in 1..n {
            x[j] = wrap(x[j].wrapping_add(x[j - 1]));
        }
        return;
    }
    let lim = num + 1;
    for j in 1..lim.min(n) {
        x[j] = wrap(x[j].wrapping_add(x[j - 1]));
    }
    let half = 1i32 << (den - 1);
    for j in lim..n {
        let top = x[j - lim];
        let mut sum = 0i32;
        for (k, &c) in coefs.iter().enumerate() {
            sum = sum.wrapping_add(c.wrapping_mul(x[j - 1 - k].wrapping_sub(top)));
        }
        let mut del0 = x[j];
        let sg = sign(del0);
        let del = del0
            .wrapping_add(top)
            .wrapping_add(sum.wrapping_add(half) >> den);
        x[j] = wrap(del);
        if sg > 0 {
            for k in (0..num).rev() {
                let dd = top.wrapping_sub(x[j - 1 - k]);
                let sgn = sign(dd);
                coefs[k] -= sgn;
                del0 = del0.wrapping_sub((num - k) as i32 * (sgn.wrapping_mul(dd) >> den));
                if del0 <= 0 {
                    break;
                }
            }
        } else if sg < 0 {
            for k in (0..num).rev() {
                let dd = top.wrapping_sub(x[j - 1 - k]);
                let sgn = sign(dd);
                coefs[k] += sgn;
                del0 = del0.wrapping_sub((num - k) as i32 * ((-sgn).wrapping_mul(dd) >> den));
                if del0 >= 0 {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
