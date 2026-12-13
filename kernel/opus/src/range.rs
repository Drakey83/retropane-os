//! Opus' range decoder (RFC 6716 4.1): symbols from the packet's front,
//! raw bits from its back. Every call here is integer and exactly the
//! standard's, since the bitstream's meaning depends on each one.
//!
//! The packet's bytes are read out of words (four to a word, the first in
//! the low byte), so the packet lives in the player's lent arena rather
//! than a byte buffer of its own.

/// 1/8-bit resolution of `tell_frac` and the allocation.
pub const BITRES: u32 = 3;

/// Bits needed for `v` (0 for 0).
#[inline]
pub fn ilog(v: u32) -> i32 {
    32 - v.leading_zeros() as i32
}

pub struct Range<'a> {
    buf: &'a [i32],
    base: u32,
    storage: u32,
    end_offs: u32,
    end_window: u32,
    nend_bits: i32,
    nbits_total: i32,
    offs: u32,
    pub rng: u32,
    val: u32,
    ext: u32,
    rem: i32,
    /// A value read past what was coded (`dec_uint`'s range check).
    pub error: bool,
}

impl<'a> Range<'a> {
    /// A decoder over `storage` bytes packed in `buf` from byte `base`.
    pub fn new(buf: &'a [i32], base: u32, storage: u32) -> Self {
        let mut d = Self {
            buf,
            base,
            storage,
            end_offs: 0,
            end_window: 0,
            nend_bits: 0,
            nbits_total: 32 + 1 - ((32 - 7) / 8) * 8,
            offs: 0,
            rng: 1 << 7,
            val: 0,
            ext: 0,
            rem: 0,
            error: false,
        };
        d.rem = d.read_byte();
        d.val = d.rng - 1 - (d.rem as u32 >> 1);
        d.normalize();
        d
    }

    /// The packet's length in bytes.
    pub fn storage(&self) -> u32 {
        self.storage
    }

    /// The last `n` bytes given to another coder (Opus' redundant CELT
    /// frame after a hybrid frame's SILK, RFC 6716 4.5.1): only before any
    /// bits are read from the end.
    pub fn shrink(&mut self, n: u32) {
        self.storage = self.storage.saturating_sub(n);
    }

    fn byte(&self, i: u32) -> i32 {
        let i = self.base + i;
        (self.buf[(i >> 2) as usize] >> ((i & 3) * 8)) & 0xFF
    }

    fn read_byte(&mut self) -> i32 {
        if self.offs < self.storage {
            self.offs += 1;
            self.byte(self.offs - 1)
        } else {
            0
        }
    }

    fn read_byte_from_end(&mut self) -> i32 {
        if self.end_offs < self.storage {
            self.end_offs += 1;
            self.byte(self.storage - self.end_offs)
        } else {
            0
        }
    }

    fn normalize(&mut self) {
        while self.rng <= 1 << 23 {
            self.nbits_total += 8;
            self.rng <<= 8;
            let sym = self.rem;
            self.rem = self.read_byte();
            let sym = ((sym << 8) | self.rem) >> 1;
            self.val = ((self.val << 8).wrapping_add(255 & !(sym as u32))) & ((1 << 31) - 1);
        }
    }

    /// The cumulative frequency the next symbol of total `ft` falls on.
    pub fn decode(&mut self, ft: u32) -> u32 {
        self.ext = self.rng / ft;
        let s = self.val / self.ext;
        ft - (s + 1).min(ft)
    }

    pub fn decode_bin(&mut self, bits: u32) -> u32 {
        self.ext = self.rng >> bits;
        let s = self.val / self.ext;
        (1 << bits) - (s + 1).min(1 << bits)
    }

    pub fn update(&mut self, fl: u32, fh: u32, ft: u32) {
        let s = self.ext.wrapping_mul(ft - fh);
        self.val = self.val.wrapping_sub(s);
        self.rng = if fl > 0 {
            self.ext.wrapping_mul(fh - fl)
        } else {
            self.rng.wrapping_sub(s)
        };
        self.normalize();
    }

    /// A bit whose chance of being 1 is 1 in 2^`logp`.
    pub fn bit_logp(&mut self, logp: u32) -> bool {
        let r = self.rng;
        let d = self.val;
        let s = r >> logp;
        let ret = d < s;
        if !ret {
            self.val = d - s;
        }
        self.rng = if ret { s } else { r - s };
        self.normalize();
        ret
    }

    /// A symbol by an inverse CDF table of total 2^`ftb`.
    pub fn icdf(&mut self, icdf: &[u8], ftb: u32) -> usize {
        let mut s = self.rng;
        let d = self.val;
        let r = s >> ftb;
        let mut ret = 0;
        let mut t;
        loop {
            t = s;
            s = r.wrapping_mul(u32::from(icdf[ret]));
            if d >= s {
                break;
            }
            ret += 1;
        }
        self.val = d - s;
        self.rng = t - s;
        self.normalize();
        ret
    }

    /// A value below `ft` with every value equally likely.
    pub fn uint(&mut self, ft: u32) -> u32 {
        let ft = ft - 1;
        let mut ftb = ilog(ft);
        if ftb > 8 {
            ftb -= 8;
            let top = (ft >> ftb) + 1;
            let s = self.decode(top);
            self.update(s, s + 1, top);
            let t = (s << ftb) | self.bits(ftb as u32);
            if t <= ft {
                return t;
            }
            self.error = true;
            ft
        } else {
            let s = self.decode(ft + 1);
            self.update(s, s + 1, ft + 1);
            s
        }
    }

    /// `bits` raw bits from the packet's end.
    pub fn bits(&mut self, bits: u32) -> u32 {
        let mut window = self.end_window;
        let mut available = self.nend_bits;
        if (available as u32) < bits {
            loop {
                window |= (self.read_byte_from_end() as u32) << available;
                available += 8;
                if available > 32 - 8 {
                    break;
                }
            }
        }
        let ret = if bits >= 32 {
            window
        } else {
            window & ((1 << bits) - 1)
        };
        window = if bits >= 32 { 0 } else { window >> bits };
        available -= bits as i32;
        self.end_window = window;
        self.nend_bits = available;
        self.nbits_total += bits as i32;
        ret
    }

    /// Bits used so far, rounded up.
    pub fn tell(&self) -> i32 {
        self.nbits_total - ilog(self.rng)
    }

    /// Bits used so far, in 1/8 bits.
    pub fn tell_frac(&self) -> i32 {
        let nbits = self.nbits_total << BITRES;
        let mut l = ilog(self.rng);
        let mut r = self.rng >> (l - 16);
        for _ in 0..BITRES {
            r = (r * r) >> 15;
            let b = (r >> 16) as i32;
            l = (l << 1) | b;
            r >>= b;
        }
        nbits - l
    }

    /// Counts `bits` as read (a silent frame's rest).
    pub fn skip_to(&mut self, bits: i32) {
        self.nbits_total += bits - self.tell();
    }

    /// A Laplace-distributed value (CELT's coarse energy, RFC 6716 4.3.2.1).
    pub fn laplace(&mut self, mut fs: u32, decay: u32) -> i32 {
        let mut val = 0i32;
        let fm = self.decode_bin(15);
        let mut fl = 0u32;
        if fm >= fs {
            val += 1;
            fl = fs;
            fs = (((32768 - 32 - fs) * (16384 - decay)) >> 15) + 1;
            while fs > 1 && fm >= fl + 2 * fs {
                fs *= 2;
                fl += fs;
                fs = (((fs - 2) * decay) >> 15) + 1;
                val += 1;
            }
            if fs <= 1 {
                let di = (fm - fl) >> 1;
                val += di as i32;
                fl += 2 * di;
            }
            if fm < fl + fs {
                val = -val;
            } else {
                fl += fs;
            }
        }
        self.update(fl, (fl + fs).min(32768), 32768);
        val
    }
}
