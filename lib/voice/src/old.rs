//! The WAV format's older codings, which old films' sound and voice files
//! are in: G.711's two laws, Microsoft's ADPCM and GSM 6.10. Each block
//! decodes alone but for GSM, whose filters run on; a damaged block costs
//! itself and, there, a few hundredths of a second.
//!
//! **What others do.** FFmpeg keeps 64 K entries of table for the laws; the
//! X51v's own player has a codec DLL for each. **Here** a law is five lines
//! of arithmetic and all four are 2 KB, for Music and Videos both.

/// A block's coding, by WAV's numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Coding {
    /// Microsoft's ADPCM (2).
    #[default]
    Microsoft,
    /// GSM 6.10 as Microsoft packs it (0x31): two frames in 65 bytes.
    Gsm,
}

impl Coding {
    /// The coding WAV's number `tag` means.
    #[must_use]
    pub const fn of(tag: u16) -> Option<Self> {
        Some(match tag {
            2 => Self::Microsoft,
            0x31 => Self::Gsm,
            _ => return None,
        })
    }

    /// Samples a channel in a block of `align` bytes for `channels` (1 or
    /// 2); 0 for a size the coding can't have.
    #[must_use]
    pub const fn samples(self, align: usize, channels: usize) -> usize {
        if channels == 0 || channels > 2 {
            return 0;
        }
        match self {
            Self::Microsoft if align > 7 * channels => 2 + (align - 7 * channels) * 2 / channels,
            Self::Gsm if align == 65 && channels == 1 => 320,
            _ => 0,
        }
    }
}

/// A sample by one of G.711's laws, 16 bits: America's and Japan's (`mu`,
/// WAV's 7), or Europe's (its 6).
#[must_use]
pub const fn law(mu: bool, byte: u8) -> i16 {
    let b = if mu { !byte } else { byte ^ 0x55 };
    let (part, step) = ((b >> 4 & 7) as i32, (b & 15) as i32);
    let size = if mu {
        (((step << 3) + 0x84) << part) - 0x84
    } else if part == 0 {
        (step << 4) + 8
    } else {
        ((step << 4) + 0x108) << (part - 1)
    };
    // (the sign's bit means below zero in one law, above in the other)
    (if (b & 0x80 != 0) == mu { -size } else { size }) as i16
}

/// One channel of Microsoft's ADPCM.
#[derive(Clone, Copy, Default)]
struct Channel {
    by: (i32, i32),
    step: i32,
    last: [i32; 2],
}

impl Channel {
    fn next(&mut self, code: u8) -> i16 {
        const GROW: [i32; 8] = [230, 230, 230, 230, 307, 409, 512, 614];
        // (768 at -8, else the same both ways)
        let signed = i32::from(((code << 4) as i8) >> 4);
        let grow = GROW.get(signed.unsigned_abs() as usize).copied();
        let guess = (self.last[0] * self.by.0 + self.last[1] * self.by.1) / 256;
        let made = guess
            .saturating_add(signed.saturating_mul(self.step))
            .clamp(-32_768, 32_767);
        self.last = [made, self.last[0]];
        self.step = (grow.unwrap_or(768).saturating_mul(self.step) >> 8).max(16);
        made as i16
    }
}

/// Reads blocks, a piece a call.
#[derive(Clone, Copy)]
pub struct Reader {
    channels: [Channel; 2],
    /// Samples a channel already given of this block.
    done: usize,
    gsm: Gsm,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

impl Reader {
    /// Before the first block.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            channels: [Channel {
                by: (0, 0),
                step: 0,
                last: [0; 2],
            }; 2],
            done: 0,
            gsm: Gsm::new(),
        }
    }

    /// Readies it for a new block.
    pub const fn start(&mut self) {
        self.done = 0;
    }

    /// The next piece of `block` into `out`, a slice a channel: samples a
    /// channel, 0 at the block's end or for one the coding can't have.
    pub fn piece(&mut self, coding: Coding, block: &[u8], out: &mut [&mut [i16]]) -> usize {
        let channels = out.len();
        let total = coding.samples(block.len(), channels);
        let room = out.iter().map(|o| o.len()).min().unwrap_or(0);
        let left = total.saturating_sub(self.done);
        if left == 0 || room < 320 {
            return 0;
        }
        match coding {
            Coding::Gsm => {
                let mut bits = Lsb(block, 0);
                for part in out[0].as_chunks_mut::<160>().0.iter_mut().take(2) {
                    self.gsm.frame(&mut bits, part);
                }
                self.done = 320;
                320
            }
            Coding::Microsoft => {
                let n = left.min(room);
                let mut at = 0;
                if self.done == 0 {
                    self.head(block, channels);
                    for (out, c) in out.iter_mut().zip(&self.channels) {
                        (out[0], out[1]) = (c.last[1] as i16, c.last[0] as i16);
                    }
                    at = 2;
                }
                for k in at..n {
                    for (c, out) in out.iter_mut().enumerate() {
                        let code = (self.done + k - 2) * channels + c;
                        let byte = block[7 * channels + code / 2];
                        out[k] = self.channels[c].next(if code & 1 == 0 {
                            byte >> 4
                        } else {
                            byte & 15
                        });
                    }
                }
                self.done += n;
                n
            }
        }
    }

    /// A Microsoft block's start: each channel's way, step and two samples.
    fn head(&mut self, block: &[u8], channels: usize) {
        const WAYS: [(i32, i32); 7] = [
            (256, 0),
            (512, -256),
            (0, 0),
            (192, 64),
            (240, 0),
            (460, -208),
            (392, -232),
        ];
        let word = |n: usize| {
            let at = channels + 2 * n;
            i32::from(i16::from_le_bytes([block[at], block[at + 1]]))
        };
        for (c, to) in self.channels.iter_mut().enumerate().take(channels) {
            *to = Channel {
                by: WAYS[usize::from(block[c]).min(6)],
                step: word(c),
                last: [word(channels + c), word(2 * channels + c)],
            };
        }
    }
}

/// Bits from a byte's low end up.
struct Lsb<'a>(&'a [u8], usize);

impl Lsb<'_> {
    fn get(&mut self, n: usize) -> i32 {
        let mut v = 0;
        for k in 0..n {
            let at = self.1 + k;
            v |= i32::from(self.0[at / 8] >> (at % 8) & 1) << k;
        }
        self.1 += n;
        v
    }
}

/// GSM 6.10's full-rate voice, 160 samples in 260 bits, by the standard's
/// 16-bit arithmetic, which its test sequences ask to the bit.
#[derive(Clone, Copy)]
struct Gsm {
    /// The excitation of the last 120 samples.
    past: [i16; 120],
    ratios: [i16; 8],
    filter: [i16; 9],
    lag: u8,
    out: i16,
}

const fn add(a: i16, b: i16) -> i16 {
    a.saturating_add(b)
}

/// The product of two fractions, rounded.
const fn by(a: i16, b: i16) -> i16 {
    let v = (a as i32 * b as i32 + 0x4000) >> 15;
    if v > 32_767 { 32_767 } else { v as i16 }
}

impl Gsm {
    const fn new() -> Self {
        Self {
            past: [0; 120],
            ratios: [0; 8],
            filter: [0; 9],
            lag: 40,
            out: 0,
        }
    }

    fn frame(&mut self, b: &mut Lsb<'_>, out: &mut [i16; 160]) {
        // Bits, lowest, offset and scale of each log area ratio.
        const RATIOS: [(usize, i16, i16, i16); 8] = [
            (6, -32, 0, 13107),
            (6, -32, 0, 13107),
            (5, -16, 2048, 13107),
            (5, -16, -2560, 13107),
            (4, -8, 94, 19223),
            (4, -8, -1792, 17476),
            (3, -4, -341, 31454),
            (3, -4, -1144, 29708),
        ];
        let now = RATIOS.map(|(bits, low, off, scale)| {
            let v = ((b.get(bits) as i16 + low) << 10).saturating_sub(off << 1);
            let v = by(scale, v);
            add(v, v)
        });
        for part in out.as_chunks_mut::<40>().0 {
            self.excite(b, part);
        }
        // The filter changes over the first quarter, in three steps.
        let was = core::mem::replace(&mut self.ratios, now);
        for (from, to, way) in [(0, 13, 0), (13, 27, 1), (27, 40, 2), (40, 160, 3)] {
            let r: [i16; 8] = core::array::from_fn(|k| {
                let (w, n) = (was[k], now[k]);
                let v = match way {
                    0 => add(add(w >> 2, n >> 2), w >> 1),
                    1 => add(w >> 1, n >> 1),
                    2 => add(add(w >> 2, n >> 2), n >> 1),
                    _ => n,
                };
                let size = v.saturating_abs();
                let size = match size {
                    ..11059 => size << 1,
                    11059..20070 => size + 11059,
                    _ => add(size >> 2, 26112),
                };
                if v < 0 { -size } else { size }
            });
            for s in &mut out[from..to] {
                let mut v = *s;
                for k in (0..8).rev() {
                    v = v.saturating_sub(by(r[k], self.filter[k]));
                    self.filter[k + 1] = add(self.filter[k], by(r[k], v));
                }
                self.filter[0] = v;
                self.out = add(v, by(self.out, 28180));
                *s = add(self.out, self.out) & !7;
            }
        }
    }

    /// A quarter's excitation: 13 pulses three samples apart on what came
    /// `lag` samples before.
    fn excite(&mut self, b: &mut Lsb<'_>, out: &mut [i16; 40]) {
        let lag = b.get(7) as u8;
        if (40..=120).contains(&lag) {
            self.lag = lag;
        }
        let gain = [3277, 11469, 21299, 32767][b.get(2) as usize];
        let grid = b.get(2) as usize;
        let most = b.get(6);
        let mut exp = if most > 15 { (most >> 3) - 1 } else { 0 };
        let mut part = most - (exp << 3);
        if part == 0 {
            (exp, part) = (-4, 7);
        } else {
            while part <= 7 {
                part = part << 1 | 1;
                exp -= 1;
            }
            part -= 8;
        }
        const SIZES: [i16; 8] = [18431, 20479, 22527, 24575, 26623, 28671, 30719, 32767];
        let (size, down) = (SIZES[part as usize], 6 - exp);
        let half = if down > 0 { 1i16 << (down - 1) } else { 0 };
        let mut pulses = [0i16; 40];
        for k in 0..13 {
            let v = (b.get(3) as i16 * 2 - 7) << 12;
            pulses[grid + 3 * k] = add(by(size, v), half) >> down;
        }
        let from = 120 - usize::from(self.lag);
        for (k, to) in out.iter_mut().enumerate() {
            *to = add(pulses[k], by(gain, self.past[from + k]));
        }
        self.past.copy_within(40.., 0);
        self.past[80..].copy_from_slice(out);
    }
}
