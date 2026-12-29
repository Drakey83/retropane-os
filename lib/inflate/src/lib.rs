//! Deflate (RFC 1951) and zlib (RFC 1950) decoding, clean-room from the
//! RFCs, for assets packed on the PC and unpacked once on the device (the
//! test image's wallpaper: sheet `docs/research/sheets/today-image-room.md`),
//! and [`unpaeth`], PNG's Paeth predictor undone; and [`plane`], lossless
//! picture planes by context modelling (the wallpaper since R208).
//!
//! - **Safe and bounded:** any input, however damaged, either decodes into
//!   `dst` or returns an [`Error`]; never a panic, never a write past
//!   `dst`, never a read past `src`. Every loop is bounded by the output
//!   or the input.
//! - **Small:** canonical Huffman codes decoded from their counts per
//!   length (RFC 1951 3.2.2), stored, fixed and dynamic blocks; no
//!   dictionary. A long one can be unpacked a part at a time
//!   ([`Unpacker`]). The packer is Python's `zlib`
//!   (`tools/shell-assets/pack.py`).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

#[cfg(any(test, feature = "pack"))]
pub mod pack;
pub mod plane;
pub use plane::unpack_planes;

/// Why data couldn't be decoded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The input ended mid-block.
    Truncated,
    /// The output doesn't fit in `dst`.
    Full,
    /// A block type, code set, length or distance the format forbids.
    Bad,
    /// A back-reference before the start of the output.
    Distance,
    /// The zlib header is wrong or asks for a preset dictionary.
    Header,
    /// The zlib checksum doesn't match what was decoded.
    Checksum,
}

/// Reads bits, least significant first, as deflate stores them.
struct Bits<'a> {
    src: &'a [u8],
    at: usize,
    buf: u32,
    n: u32,
}

impl Bits<'_> {
    fn need(&mut self, k: u32) -> Result<u32, Error> {
        while self.n < k {
            let b = *self.src.get(self.at).ok_or(Error::Truncated)?;
            self.at += 1;
            self.buf |= u32::from(b) << self.n;
            self.n += 8;
        }
        let v = self.buf & ((1u32 << k) - 1);
        self.buf >>= k;
        self.n -= k;
        Ok(v)
    }

    /// The next `FAST` bits without taking them (zeros past the input's
    /// end) and how many of them are real.
    fn peek(&mut self) -> (u32, u32) {
        while self.n < FAST {
            let Some(&b) = self.src.get(self.at) else {
                break;
            };
            self.at += 1;
            self.buf |= u32::from(b) << self.n;
            self.n += 8;
        }
        (self.buf & ((1 << FAST) - 1), self.n)
    }

    /// Takes `k` bits already in the buffer.
    fn skip(&mut self, k: u32) {
        self.buf >>= k;
        self.n -= k;
    }

    /// Drops the bits left in the current byte (a stored block's start),
    /// and gives back the whole bytes [`Self::peek`] read ahead.
    fn align(&mut self) {
        self.at -= (self.n / 8) as usize;
        self.buf = 0;
        self.n = 0;
    }
}

/// Bits a code's first look takes at most: every code this long or
/// shorter is found in one table read ([`Huffman::fast`]), the rest bit by
/// bit.
const FAST: u32 = 9;

/// The literal and length code: 288 symbols, a 9-bit first look.
type Lit = Huffman<288, 512>;
/// The distance code: 30 symbols (32 by the fixed code), an 8-bit look.
type Dist = Huffman<32, 256>;
/// The code-length code: 19 symbols, an 8-bit look. Each sized to what it
/// holds, the decoder's frame stays under the stack rule's 4 KB (one size
/// for all, 7.2 KB).
type Lens = Huffman<19, 256>;

/// A canonical Huffman code: how many codes of each length (1-15) and the
/// symbols in code order, and a table of the short codes by their first
/// [`FAST`] bits (as deflate stores them, least significant first): the
/// symbol and its length, 0 for a longer code. Bit by bit, a symbol took
/// up to 15 loop turns (R178: inflating was ~3/4 of an icon's making on
/// the X51v, ~70-100 ms each at start).
struct Huffman<const S: usize, const T: usize> {
    count: [u16; 16],
    symbol: [u16; S],
    fast: [u16; T],
}

impl<const S: usize, const T: usize> Huffman<S, T> {
    /// The code for `lengths` (one per symbol, 0: unused). An
    /// over-subscribed set is refused; an incomplete one decodes until a
    /// missing code is met, which fails.
    const EMPTY: Self = Self {
        count: [0; 16],
        symbol: [0; S],
        fast: [0; T],
    };

    /// Made again in place for `lengths` (one table a code for the whole
    /// stream: built anew in each block's branch, the decoder's frame held
    /// a set a branch, 5.2 KB).
    fn set(&mut self, lengths: &[u8]) -> Result<(), Error> {
        set_code(&mut self.count, &mut self.symbol, &mut self.fast, lengths)
    }

    fn decode(&self, b: &mut Bits<'_>) -> Result<u16, Error> {
        let (bits, have) = b.peek();
        let e = self.fast[(bits & (T as u32 - 1)) as usize];
        let len = u32::from(e >> 10);
        if e != 0 && len <= have {
            b.skip(len);
            return Ok(e & 0x3FF);
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for &count in &self.count[1..] {
            code |= b.need(1)? as i32;
            let count = i32::from(count);
            if code - count < first {
                return self
                    .symbol
                    .get((index + code - first) as usize)
                    .copied()
                    .ok_or(Error::Bad);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(Error::Bad)
    }
}

/// [`Huffman::set`] for a code of any size: one copy in the image, not one a
/// size (three, ~1 KB each).
#[inline(never)]
fn set_code(
    count: &mut [u16; 16],
    symbol: &mut [u16],
    fast: &mut [u16],
    lengths: &[u8],
) -> Result<(), Error> {
    count.fill(0);
    symbol.fill(0);
    fast.fill(0);
    let bits = fast.len().trailing_zeros();
    if lengths.len() > symbol.len() {
        return Err(Error::Bad);
    }
    for &l in lengths {
        count[usize::from(l & 15)] += 1;
    }
    count[0] = 0;
    let mut left: i32 = 1;
    for &c in &count[1..] {
        left = left * 2 - i32::from(c);
        if left < 0 {
            return Err(Error::Bad);
        }
    }
    let mut offs = [0u16; 16];
    for len in 1..15 {
        offs[len + 1] = offs[len] + count[len];
    }
    for (sym, &l) in lengths.iter().enumerate() {
        if l != 0 {
            let o = &mut offs[usize::from(l & 15)];
            symbol[usize::from(*o)] = sym as u16;
            *o += 1;
        }
    }
    // The short codes' table: canonical codes in order of length, then
    // symbol (RFC 1951 3.2.2), each written reversed (deflate sends a
    // code's top bit first) at every index its first bits fill.
    let mut next = [0u32; 16];
    let mut code = 0u32;
    for len in 1..16usize {
        next[len] = code;
        code = (code + u32::from(count[len])) << 1;
    }
    for (sym, &l) in lengths.iter().enumerate() {
        let l = u32::from(l & 15);
        if l == 0 || l > bits {
            if l != 0 {
                next[l as usize] += 1;
            }
            continue;
        }
        let c = next[l as usize];
        next[l as usize] += 1;
        let rev = c.reverse_bits() >> (32 - l);
        let entry = (l as u16) << 10 | sym as u16;
        let mut i = rev;
        while (i as usize) < fast.len() {
            fast[i as usize] = entry;
            i += 1 << l;
        }
    }
    Ok(())
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// The order code-length codes are stored in (RFC 1951 3.2.7).
const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Decodes one block's symbols into `dst` from `*out`: true at the block's
/// end, false once `stop` bytes are out.
fn codes(
    b: &mut Bits<'_>,
    dst: &mut [u8],
    out: &mut usize,
    lit: &Lit,
    dist: &Dist,
    stop: usize,
) -> Result<bool, Error> {
    loop {
        if *out >= stop {
            return Ok(false);
        }
        let sym = lit.decode(b)?;
        match sym {
            0..=255 => {
                *dst.get_mut(*out).ok_or(Error::Full)? = sym as u8;
                *out += 1;
            }
            256 => return Ok(true),
            _ => {
                let i = usize::from(sym - 257);
                let (Some(&base), Some(&extra)) = (LEN_BASE.get(i), LEN_EXTRA.get(i)) else {
                    return Err(Error::Bad);
                };
                let len = usize::from(base) + b.need(u32::from(extra))? as usize;
                let d = usize::from(dist.decode(b)?);
                let (Some(&base), Some(&extra)) = (DIST_BASE.get(d), DIST_EXTRA.get(d)) else {
                    return Err(Error::Bad);
                };
                let back = usize::from(base) + b.need(u32::from(extra))? as usize;
                if back > *out {
                    return Err(Error::Distance);
                }
                if *out + len > dst.len() {
                    return Err(Error::Full);
                }
                let from = *out - back;
                if back >= len {
                    dst.copy_within(from..from + len, *out);
                } else {
                    // Overlapping: each byte reads one just written.
                    for k in 0..len {
                        dst[*out + k] = dst[from + k];
                    }
                }
                *out += len;
            }
        }
    }
}

/// The fixed code's literal and length lengths (RFC 1951 3.2.6).
fn fixed_lengths() -> [u8; 288] {
    let mut l = [8u8; 288];
    l[144..256].fill(9);
    l[256..280].fill(7);
    l
}

/// Decodes raw deflate data `src` into `dst`; the bytes written.
///
/// # Errors
/// Any damage to `src`, or output larger than `dst` ([`Error`]).
pub fn inflate(src: &[u8], dst: &mut [u8]) -> Result<usize, Error> {
    let mut u = Unpacker::new();
    u.run(src, dst, usize::MAX)?;
    Ok(u.out)
}

/// How far back deflate's copies reach (RFC 1951).
pub const WINDOW: usize = 32 * 1024;

/// A stream unpacked a part at a time: where it is between two parts
/// (~3 KB, its codes; the output itself is the window). An icon's big
/// picture took 48 ms in one piece on the X51v, inside a moving sky.
pub struct Unpacker {
    at: usize,
    buf: u32,
    n: u32,
    out: usize,
    /// The block begun is the stream's last.
    last: bool,
    /// Part way in a block of codes.
    inside: bool,
    lit: Lit,
    dist: Dist,
    lens: Lens,
}

impl Default for Unpacker {
    fn default() -> Self {
        Self::new()
    }
}

impl Unpacker {
    /// At a stream's start.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            at: 0,
            buf: 0,
            n: 0,
            out: 0,
            last: false,
            inside: false,
            lit: Lit::EMPTY,
            dist: Dist::EMPTY,
            lens: Lens::EMPTY,
        }
    }

    /// Back at a stream's start (after an error too).
    pub const fn restart(&mut self) {
        (self.at, self.buf, self.n, self.out) = (0, 0, 0, 0);
        (self.last, self.inside) = (false, false);
    }

    /// About `bytes` more of zlib data `src` into `dst` (the same two each
    /// time, `dst` as the last part left it): the whole length once done,
    /// checked against the checksum; `None` with more to come.
    ///
    /// # Errors
    /// As [`zlib`]'s; [`Self::restart`] before another stream.
    pub fn zlib(
        &mut self,
        src: &[u8],
        dst: &mut [u8],
        bytes: usize,
    ) -> Result<Option<usize>, Error> {
        let [cmf, flg, ..] = *src else {
            return Err(Error::Truncated);
        };
        let check = (u16::from(cmf) << 8 | u16::from(flg)) % 31;
        if cmf & 0x0F != 8 || cmf >> 4 > 7 || check != 0 || flg & 0x20 != 0 {
            return Err(Error::Header);
        }
        if !self.run(&src[2..], dst, bytes)? {
            return Ok(None);
        }
        let tail = src.len().checked_sub(4).ok_or(Error::Truncated)?;
        let want = u32::from_be_bytes([src[tail], src[tail + 1], src[tail + 2], src[tail + 3]]);
        let done = dst.get(..self.out).ok_or(Error::Full)?;
        if adler32(done) != want {
            return Err(Error::Checksum);
        }
        Ok(Some(self.out))
    }

    /// About `bytes` more of zlib data `src` through `dst`, a window and not
    /// the whole output (R1050: a picture bigger than the room for it): how
    /// far `dst` is filled, and whether that is all of it. What was read from
    /// it is dropped with [`Self::slide`]. The checksum isn't looked at (its
    /// bytes are gone by then): for a picture, where damage only shows.
    ///
    /// # Errors
    /// As [`zlib`]'s; [`Error::Full`] when the window has no room for a
    /// stored block, up to `src`'s length past `bytes`.
    pub fn window(
        &mut self,
        src: &[u8],
        dst: &mut [u8],
        bytes: usize,
    ) -> Result<(usize, bool), Error> {
        let [cmf, flg, ref rest @ ..] = *src else {
            return Err(Error::Truncated);
        };
        let check = (u16::from(cmf) << 8 | u16::from(flg)) % 31;
        if cmf & 0x0F != 8 || cmf >> 4 > 7 || check != 0 || flg & 0x20 != 0 {
            return Err(Error::Header);
        }
        let all = self.run(rest, dst, bytes)?;
        Ok((self.out, all))
    }

    /// How far the output is filled.
    #[must_use]
    pub const fn filled(&self) -> usize {
        self.out
    }

    /// All but the last `keep` bytes of the window dropped, the rest moved to
    /// its front: how many went. `keep` is at least [`WINDOW`], unless less
    /// than that is there.
    pub fn slide(&mut self, dst: &mut [u8], keep: usize) -> usize {
        let gone = self.out.min(dst.len()).saturating_sub(keep.max(WINDOW));
        if gone > 0 {
            dst.copy_within(gone..self.out, 0);
            self.out -= gone;
        }
        gone
    }

    /// `bytes` more of raw deflate data at most (a match or a stored block
    /// may pass it): whether the stream has ended.
    fn run(&mut self, src: &[u8], dst: &mut [u8], bytes: usize) -> Result<bool, Error> {
        let mut b = Bits {
            src,
            at: self.at,
            buf: self.buf,
            n: self.n,
        };
        let stop = self.out.saturating_add(bytes);
        let r = self.blocks(&mut b, dst, stop);
        (self.at, self.buf, self.n) = (b.at, b.buf, b.n);
        r
    }

    fn blocks(&mut self, b: &mut Bits<'_>, dst: &mut [u8], stop: usize) -> Result<bool, Error> {
        let Self {
            out,
            last,
            inside,
            lit,
            dist,
            lens,
            ..
        } = self;
        let src = b.src;
        loop {
            if *inside {
                if !codes(b, dst, out, lit, dist, stop)? {
                    return Ok(false);
                }
                *inside = false;
                if *last {
                    return Ok(true);
                }
            }
            if *out >= stop {
                return Ok(false);
            }
            *last = b.need(1)? == 1;
            match b.need(2)? {
                0 => {
                    b.align();
                    let at = b.at;
                    let head = src.get(at..at + 4).ok_or(Error::Truncated)?;
                    let len = usize::from(u16::from_le_bytes([head[0], head[1]]));
                    let nlen = u16::from_le_bytes([head[2], head[3]]);
                    if nlen != !(len as u16) {
                        return Err(Error::Bad);
                    }
                    let data = src.get(at + 4..at + 4 + len).ok_or(Error::Truncated)?;
                    dst.get_mut(*out..*out + len)
                        .ok_or(Error::Full)?
                        .copy_from_slice(data);
                    *out += len;
                    b.at = at + 4 + len;
                    if *last {
                        return Ok(true);
                    }
                }
                1 => {
                    lit.set(&fixed_lengths())?;
                    dist.set(&[5u8; 30])?;
                    *inside = true;
                }
                2 => {
                    let nlen = b.need(5)? as usize + 257;
                    let ndist = b.need(5)? as usize + 1;
                    let ncode = b.need(4)? as usize + 4;
                    if nlen > 286 || ndist > 30 {
                        return Err(Error::Bad);
                    }
                    let mut cl = [0u8; 19];
                    for &k in &ORDER[..ncode] {
                        cl[k] = b.need(3)? as u8;
                    }
                    lens.set(&cl)?;
                    let lencode = &*lens;
                    let mut l = [0u8; 316];
                    let mut i = 0;
                    while i < nlen + ndist {
                        let sym = lencode.decode(b)?;
                        let (v, n) = match sym {
                            0..=15 => (sym as u8, 1),
                            16 => {
                                let prev = *l.get(i.wrapping_sub(1)).ok_or(Error::Bad)?;
                                (prev, 3 + b.need(2)? as usize)
                            }
                            17 => (0, 3 + b.need(3)? as usize),
                            _ => (0, 11 + b.need(7)? as usize),
                        };
                        if i + n > nlen + ndist {
                            return Err(Error::Bad);
                        }
                        l[i..i + n].fill(v);
                        i += n;
                    }
                    if l[256] == 0 {
                        return Err(Error::Bad);
                    }
                    lit.set(&l[..nlen])?;
                    dist.set(&l[nlen..nlen + ndist])?;
                    *inside = true;
                }
                _ => return Err(Error::Bad),
            }
        }
    }
}

/// Adler-32 (RFC 1950) of `data`.
#[must_use]
pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

/// Decodes zlib data `src` (header, deflate, Adler-32) into `dst`; the
/// bytes written, checked against the checksum.
///
/// # Errors
/// A wrong header or checksum, or any [`inflate`] error.
pub fn zlib(src: &[u8], dst: &mut [u8]) -> Result<usize, Error> {
    Unpacker::new()
        .zlib(src, dst, usize::MAX)?
        .ok_or(Error::Truncated)
}

/// Undoes PNG's Paeth filter (RFC 2083 filter type 4) in place on a
/// `w` x `h` plane of bytes, rows `w` apart: each byte was stored as its
/// difference from the Paeth prediction of its left, upper and upper-left
/// neighbours (0 off the edges). A plane shorter than `w * h` is left as
/// it is.
pub fn unpaeth(px: &mut [u8], w: usize, h: usize) {
    if px.len() < w * h {
        return;
    }
    for y in 0..h {
        for x in 0..w {
            let a = if x > 0 { px[y * w + x - 1] } else { 0 };
            let b = if y > 0 { px[(y - 1) * w + x] } else { 0 };
            let c = if x > 0 && y > 0 {
                px[(y - 1) * w + x - 1]
            } else {
                0
            };
            px[y * w + x] = px[y * w + x].wrapping_add(paeth(a, b, c));
        }
    }
}

/// The Paeth predictor: whichever of left `a`, up `b` and up-left `c` is
/// nearest `a + b - c`, ties to `a`, then `b`.
#[must_use]
pub fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i16::from(a), i16::from(b), i16::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

#[cfg(test)]
mod tests;
