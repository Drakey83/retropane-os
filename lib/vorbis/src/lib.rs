//! Ogg Vorbis for the music player (R758, docs/design/music-rule0.md):
//! the open codec of a great many ripped and downloaded albums, games'
//! music and Android's recorder. A packet (one or more pieces, as Ogg's
//! pages cut it) in, up to half a block of samples per channel out.
//!
//! Rule 0 (vendor way; ours; why it wins):
//! - **libvorbis and FFmpeg** decode in floating point, each codebook
//!   expanded into float vectors and lookup tables; **Tremor** (Xiph's
//!   integer decoder for ARM) keeps a fixed scale through the floor and the
//!   MDCT and its own tables for every block size, about 40 KB of code and
//!   allocation per stream. WM5 on the X51v plays no Vorbis at all.
//! - **Ours** is integer only with no allocation: the setup (codebooks as
//!   bit trees built while their lengths are read, VQ values in Q16, floors,
//!   residues, mappings) is written into the arena the player lends (FLAC's
//!   block, shared by every codec), then the stream's tables (twiddles, FFT
//!   roots, both window slopes) are made into it by an integer sin; each
//!   channel's spectrum is scaled by its own loudest line to 2^26 before the
//!   shared IMDCT (`rp-mdct`), so a quiet passage keeps its 16 bits instead
//!   of a fixed scale's few. Floor 1's curve is drawn into the IMDCT's
//!   scratch and multiplied in one pass.
//! - **Proven** against FFmpeg's decode of libvorbis' streams within one
//!   16-bit step (tests), quality 0 to 9, mono and stereo, both block sizes.
//!
//! Refused (`Bad::Refused`): floor 0 (no encoder in use since 2002 writes
//! it), more than two channels, setups or blocks that don't fit the arena
//! (a stereo stream's long blocks above 4,096 samples), C121.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]

mod tables;

pub use rp_mdct;
use rp_mdct::{imdct, mulq31, roots, shl, sin_cos, twiddles};
use tables::INVERSE_DB;

/// Why a packet or header was not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// Not a valid Vorbis header or packet.
    Broken,
    /// Valid, but a feature or size this decoder does not take (C121).
    Refused,
}

/// Most channels decoded.
pub const MAX_CH: usize = 2;
/// The output's scale: samples are kept in Q23 until [`Decoder::out16`].
const OUT_Q: i32 = 23;

/// A Vorbis packet's bits, read least significant first, across the
/// pieces Ogg's pages cut it into: up to 64 held in a register, a byte
/// added at a time as they run low (a code's bits then come from the
/// register, not a byte fetch and its piece check each).
struct Bits<'a> {
    parts: &'a [&'a [u8]],
    p: usize,
    i: usize,
    /// The next bits, the lowest first, and how many.
    acc: u64,
    have: u32,
    /// Read past the packet's end (Vorbis' end-of-packet condition).
    end: bool,
}

impl<'a> Bits<'a> {
    fn new(parts: &'a [&'a [u8]]) -> Self {
        Bits {
            parts,
            p: 0,
            i: 0,
            acc: 0,
            have: 0,
            end: false,
        }
    }

    /// Bytes into the register while it has room for one (out of line:
    /// the reads that call it are many, its loop once).
    #[inline(never)]
    fn fill(&mut self) {
        while self.have <= 56 {
            while self.p < self.parts.len() && self.i >= self.parts[self.p].len() {
                self.p += 1;
                self.i = 0;
            }
            let Some(part) = self.parts.get(self.p) else {
                return;
            };
            self.acc |= u64::from(part[self.i]) << self.have;
            self.i += 1;
            self.have += 8;
        }
    }

    /// The next `n` bits (at most 32); 0 and `end` past the packet.
    #[inline]
    fn read(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        if self.have < n {
            self.fill();
            if self.have < n {
                self.end = true;
                self.have = 0;
                self.acc = 0;
                return 0;
            }
        }
        let v = (self.acc & ((1u64 << n) - 1)) as u32;
        self.acc >>= n;
        self.have -= n;
        v
    }

    /// One bit (the codebook walk's), as [`Self::read`]`(1)`.
    #[inline]
    fn bit(&mut self) -> u32 {
        if self.have == 0 {
            self.fill();
            if self.have == 0 {
                self.end = true;
                return 0;
            }
        }
        let v = (self.acc & 1) as u32;
        self.acc >>= 1;
        self.have -= 1;
        v
    }
}

/// Vorbis' `ilog`: the bits needed for `x`.
fn ilog(x: u32) -> u32 {
    32 - x.leading_zeros()
}

/// A setup's packed float (21-bit mantissa, 10-bit exponent biased by
/// 788) times `mult`, plus `add` (Q16), in Q16 saturated.
#[cfg_attr(target_os = "none", optimize(size))]
fn unpack_q16(x: u32, mult: u32) -> i64 {
    let m = i128::from(x & 0x1F_FFFF) * i128::from(mult);
    let m = if x & 0x8000_0000 != 0 { -m } else { m };
    let e = ((x >> 21) & 0x3FF) as i32 - 788 + 16;
    let v = if e >= 0 {
        if e > 60 {
            m.signum() * (1 << 60)
        } else {
            (m << e).clamp(-(1 << 60), 1 << 60)
        }
    } else if e < -100 {
        0
    } else {
        let s = -e;
        (m + (1 << (s - 1))) >> s
    };
    v as i64
}

// --- the setup in the arena ------------------------------------------------

// A codebook's words: entries, dims, lookup type | sequence << 8, lookup
// values, its tree's place, its values' place.
const B_ENTRIES: usize = 0;
const B_DIMS: usize = 1;
const B_LOOKUP: usize = 2;
const B_LV: usize = 3;
const B_TREE: usize = 4;
const B_VALUES: usize = 5;
const BOOK_WORDS: usize = 6;

// A floor 1's words.
const F_PARTS: usize = 0;
const F_MULT: usize = 1;
const F_VALUES: usize = 2;
const F_PCLASS: usize = 3;
const F_CLASS: usize = F_PCLASS + 31;
const CLASS_WORDS: usize = 11;
const F_X: usize = F_CLASS + 16 * CLASS_WORDS;
const F_SORT: usize = F_X + 65;
const F_LOW: usize = F_SORT + 65;
const F_HIGH: usize = F_LOW + 65;
const FLOOR_WORDS: usize = F_HIGH + 65;

// A residue's words.
const R_TYPE: usize = 0;
const R_BEGIN: usize = 1;
const R_END: usize = 2;
const R_PSIZE: usize = 3;
const R_CLASSES: usize = 4;
const R_CBOOK: usize = 5;
const R_BOOKS: usize = 6;
const RES_WORDS: usize = R_BOOKS + 64 * 8;

// A mapping's words.
const M_SUBMAPS: usize = 0;
const M_STEPS: usize = 1;
const M_COUPLE: usize = 2;
const M_MUX: usize = M_COUPLE + 256;
const M_SUB: usize = M_MUX + MAX_CH;
const MAP_WORDS: usize = M_SUB + 32;

/// The setup's writer: words appended to the arena up to a limit.
struct Slab<'a> {
    a: &'a mut [i32],
    at: usize,
    cap: usize,
}

impl Slab<'_> {
    fn take(&mut self, n: usize) -> Result<usize, Bad> {
        let at = self.at;
        if at + n > self.cap {
            return Err(Bad::Refused);
        }
        self.a[at..at + n].fill(0);
        self.at += n;
        Ok(at)
    }
}

/// A codebook's entry read by its tree: `None` past the packet or on a
/// code the tree doesn't hold.
#[inline]
fn decode(a: &[i32], book: usize, r: &mut Bits) -> Option<u32> {
    let tree = a[book + B_TREE] as usize;
    let mut node = 0usize;
    for _ in 0..32 {
        let b = r.bit();
        if r.end {
            return None;
        }
        let c = ((a[tree + node] as u32) >> (16 * b)) & 0xFFFF;
        if c & 0x8000 != 0 {
            return Some(c & 0x7FFF);
        }
        if c == 0 {
            return None;
        }
        node = c as usize;
    }
    None
}

/// Entry `e`'s vector of a VQ book, each value (Q16) given to `put` with
/// its place in the vector.
#[inline]
fn vq(a: &[i32], book: usize, e: u32, mut put: impl FnMut(usize, i32)) {
    let dims = a[book + B_DIMS] as usize;
    let look = a[book + B_LOOKUP] as u32;
    let seq = look >> 8 != 0;
    let values = a[book + B_VALUES] as usize;
    let mut last = 0i32;
    if look & 0xFF == 1 {
        let lv = a[book + B_LV] as u32;
        let mut div = 1u32;
        for j in 0..dims {
            let v = a[values + ((e / div) % lv) as usize].wrapping_add(last);
            put(j, v);
            if seq {
                last = v;
            }
            div = div.saturating_mul(lv);
        }
    } else {
        let at = values + e as usize * dims;
        for j in 0..dims {
            let v = a[at + j].wrapping_add(last);
            put(j, v);
            if seq {
                last = v;
            }
        }
    }
}

/// The largest `r` with `r^dims <= entries` (lookup type 1's values).
fn lookup1_values(entries: u32, dims: u32) -> u32 {
    let fits = |r: u32| {
        let mut p = 1u64;
        for _ in 0..dims {
            p *= u64::from(r);
            if p > u64::from(entries) {
                return false;
            }
        }
        true
    };
    let (mut lo, mut hi) = (0u32, entries.max(1));
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if fits(mid) { lo = mid } else { hi = mid - 1 }
    }
    lo
}

/// One codebook read into the slab: lengths into a bit tree as they come
/// (libvorbis' codeword rule: each the lowest free word of its length),
/// then its VQ values in Q16.
#[cfg_attr(target_os = "none", optimize(size))]
fn read_book(s: &mut Slab, r: &mut Bits) -> Result<usize, Bad> {
    if r.read(24) != 0x56_4342 {
        return Err(Bad::Broken);
    }
    let dims = r.read(16);
    let entries = r.read(24);
    if dims == 0 || entries == 0 || entries >= 0x7FFF {
        return Err(if entries >= 0x7FFF {
            Bad::Refused
        } else {
            Bad::Broken
        });
    }
    let at = s.take(BOOK_WORDS)?;
    let tree = s.take(1)?;
    s.a[at + B_ENTRIES] = entries as i32;
    s.a[at + B_DIMS] = dims as i32;
    s.a[at + B_TREE] = tree as i32;
    let mut nodes = 1usize;
    let mut marker = [0u32; 33];
    let mut used = 0u32;
    let mut put = |s: &mut Slab, e: u32, len: u32| -> Result<(), Bad> {
        // libvorbis' _make_words: the lowest free codeword of `len`
        let mut code = marker[len as usize];
        if len < 32 && code >> len != 0 {
            return Err(Bad::Broken);
        }
        let word = code;
        for j in (1..=len as usize).rev() {
            if marker[j] & 1 != 0 {
                if j == 1 {
                    marker[1] += 1;
                } else {
                    marker[j] = marker[j - 1] << 1;
                }
                break;
            }
            marker[j] += 1;
        }
        for j in len as usize + 1..33 {
            if marker[j] >> 1 == code {
                code = marker[j];
                marker[j] = marker[j - 1] << 1;
            } else {
                break;
            }
        }
        // into the tree, its first bit read first
        let mut node = 0usize;
        for d in (0..len).rev() {
            let b = (word >> d) & 1;
            let w = s.a[tree + node] as u32;
            let child = (w >> (16 * b)) & 0xFFFF;
            let set = |s: &mut Slab, v: u32| {
                let w = s.a[tree + node] as u32;
                let w = if b == 0 {
                    (w & 0xFFFF_0000) | v
                } else {
                    (w & 0xFFFF) | (v << 16)
                };
                s.a[tree + node] = w as i32;
            };
            if d == 0 {
                if child != 0 {
                    return Err(Bad::Broken);
                }
                set(s, 0x8000 | e);
            } else if child & 0x8000 != 0 {
                return Err(Bad::Broken);
            } else if child == 0 {
                if nodes >= 0x7FFF {
                    return Err(Bad::Refused);
                }
                s.take(1)?;
                set(s, nodes as u32);
                node = nodes;
                nodes += 1;
            } else {
                node = child as usize;
            }
        }
        used += 1;
        Ok(())
    };
    if r.read(1) == 0 {
        let sparse = r.read(1) == 1;
        for e in 0..entries {
            if sparse && r.read(1) == 0 {
                continue;
            }
            let len = r.read(5) + 1;
            put(s, e, len)?;
        }
    } else {
        let mut len = r.read(5) + 1;
        let mut e = 0;
        while e < entries {
            let n = r.read(ilog(entries - e));
            if e + n > entries || len > 32 {
                return Err(Bad::Broken);
            }
            for k in e..e + n {
                put(s, k, len)?;
            }
            e += n;
            len += 1;
        }
    }
    if r.end {
        return Err(Bad::Broken);
    }
    // a lone entry has the one-bit word '0': '1' read as it too
    if used == 1 {
        let w = s.a[tree] as u32;
        s.a[tree] = ((w & 0xFFFF) | ((w & 0xFFFF) << 16)) as i32;
    } else if marker[1..33]
        .iter()
        .enumerate()
        .any(|(i, &m)| m & (u32::MAX >> (31 - i)) != 0)
    {
        // an under-full tree
        return Err(Bad::Broken);
    }
    let look = r.read(4);
    match look {
        0 => {}
        1 | 2 => {
            let min = r.read(32);
            let delta = r.read(32);
            let bits = r.read(4) + 1;
            let seq = r.read(1);
            let lv = if look == 1 {
                lookup1_values(entries, dims)
            } else {
                entries.checked_mul(dims).ok_or(Bad::Refused)?
            };
            if lv == 0 {
                return Err(Bad::Broken);
            }
            let values = s.take(lv as usize)?;
            let base = unpack_q16(min, 1);
            for k in 0..lv as usize {
                let m = r.read(bits);
                let v = (unpack_q16(delta, m) + base).clamp(-(1 << 30), 1 << 30);
                s.a[values + k] = v as i32;
            }
            s.a[at + B_LOOKUP] = (look | (seq << 8)) as i32;
            s.a[at + B_LV] = lv as i32;
            s.a[at + B_VALUES] = values as i32;
        }
        _ => return Err(Bad::Broken),
    }
    if r.end {
        return Err(Bad::Broken);
    }
    Ok(at)
}

/// The decoder: a stream's headers, then its audio packets.
pub struct Decoder {
    ch: usize,
    rate: u32,
    bitrate: u32,
    bs: [usize; 2],
    /// Headers read: 0 none, 1 identification, 2 comment, 3 setup.
    stage: u8,
    books: usize,
    book_at: [u16; 256],
    floors: usize,
    floor_at: [u16; 64],
    residues: usize,
    res_at: [u16; 64],
    maps: usize,
    map_at: [u16; 64],
    modes: usize,
    mode: [(u8, u8); 64],
    setup_end: usize,
    /// The previous block's size (0: none, the next only primes).
    prev_n: usize,
    /// Samples a channel ready from the last packet.
    have: usize,
    ys: [[u16; 65]; MAX_CH],
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// A decoder waiting for a stream's first header.
    #[must_use]
    pub const fn new() -> Self {
        Decoder {
            ch: 0,
            rate: 0,
            bitrate: 0,
            bs: [0; 2],
            stage: 0,
            books: 0,
            book_at: [0; 256],
            floors: 0,
            floor_at: [0; 64],
            residues: 0,
            res_at: [0; 64],
            maps: 0,
            map_at: [0; 64],
            modes: 0,
            mode: [(0, 0); 64],
            setup_end: 0,
            prev_n: 0,
            have: 0,
            ys: [[0; 65]; MAX_CH],
        }
    }

    /// Back to waiting for a stream's first header.
    pub fn restart(&mut self) {
        *self = Self::new();
    }

    /// All three headers read: audio packets decode.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.stage == 3
    }

    /// Channels (after the identification header).
    #[must_use]
    pub fn channels(&self) -> usize {
        self.ch
    }

    /// Sample rate.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The nominal bit rate (0 when the stream names none).
    #[must_use]
    pub fn bitrate(&self) -> u32 {
        self.bitrate
    }

    /// The next decoded packet only primes the overlap (after a seek).
    pub fn reset(&mut self) {
        self.prev_n = 0;
        self.have = 0;
    }

    /// An audio packet's block size from its first byte (its mode), for
    /// counting samples without decoding; `None` for a header packet.
    #[must_use]
    pub fn block_of(&self, first: u8) -> Option<usize> {
        if !self.ready() || first & 1 != 0 {
            return None;
        }
        let bits = ilog(self.modes as u32 - 1);
        let m = usize::from(first >> 1) & ((1 << bits) - 1);
        (m < self.modes).then(|| self.bs[usize::from(self.mode[m].0)])
    }

    /// Samples a packet of block size `n` gives after one of `prev` (0:
    /// none).
    #[must_use]
    pub fn samples_between(prev: usize, n: usize) -> usize {
        if prev == 0 { 0 } else { prev / 4 + n / 4 }
    }

    /// One of the stream's three headers, in order; `Ok(true)` once the
    /// setup is read and audio may follow. The arena keeps the setup.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn header(&mut self, arena: &mut [i32], parts: &[&[u8]]) -> Result<bool, Bad> {
        let mut r = Bits::new(parts);
        let kind = r.read(8);
        for &c in b"vorbis" {
            if r.read(8) != u32::from(c) {
                return Err(Bad::Broken);
            }
        }
        match (self.stage, kind) {
            (0, 1) => {
                if r.read(32) != 0 {
                    return Err(Bad::Broken);
                }
                let ch = r.read(8) as usize;
                let rate = r.read(32);
                let _max = r.read(32);
                let nominal = r.read(32) as i32;
                let _min = r.read(32);
                let b0 = r.read(4);
                let b1 = r.read(4);
                if r.read(1) != 1 || r.end || ch == 0 || rate == 0 || b0 < 6 || b1 > 13 || b0 > b1 {
                    return Err(Bad::Broken);
                }
                if ch > MAX_CH {
                    return Err(Bad::Refused);
                }
                (self.ch, self.rate) = (ch, rate);
                self.bitrate = nominal.max(0) as u32;
                self.bs = [1 << b0, 1 << b1];
                if self.runtime_words() > arena.len() {
                    return Err(Bad::Refused);
                }
                self.stage = 1;
                Ok(false)
            }
            (1, 3) => {
                self.stage = 2;
                Ok(false)
            }
            (2, 5) => {
                self.setup(arena, &mut r)?;
                self.tables(arena);
                self.stage = 3;
                self.reset();
                Ok(true)
            }
            _ => Err(Bad::Broken),
        }
    }

    fn big(&self) -> usize {
        (self.bs[1] / 4).max(2)
    }

    /// The words the stream's tables and buffers take after the setup.
    fn runtime_words(&self) -> usize {
        let (nl, ns) = (self.bs[1], self.bs[0]);
        nl / 2 + ns / 2 + self.big() + nl / 2 + ns / 2 + 2 * self.ch * (nl / 2) + nl + nl / 2
    }

    fn tables_len(&self) -> usize {
        let (nl, ns) = (self.bs[1], self.bs[0]);
        nl / 2 + ns / 2 + self.big() + nl / 2 + ns / 2
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn setup(&mut self, arena: &mut [i32], r: &mut Bits) -> Result<(), Bad> {
        let cap = arena.len() - self.runtime_words();
        let cap = cap.min(0xFFFF);
        let mut s = Slab {
            a: arena,
            at: 0,
            cap,
        };
        // codebooks
        self.books = r.read(8) as usize + 1;
        for b in 0..self.books {
            self.book_at[b] = read_book(&mut s, r)? as u16;
        }
        let a_books = self.books;
        let book = |n: u32| -> Result<u32, Bad> {
            if (n as usize) < a_books {
                Ok(n)
            } else {
                Err(Bad::Broken)
            }
        };
        // time-domain transforms: placeholders, each 0
        for _ in 0..r.read(6) + 1 {
            if r.read(16) != 0 {
                return Err(Bad::Broken);
            }
        }
        // floors
        self.floors = r.read(6) as usize + 1;
        for f in 0..self.floors {
            match r.read(16) {
                0 => return Err(Bad::Refused),
                1 => {}
                _ => return Err(Bad::Broken),
            }
            let at = s.take(FLOOR_WORDS)?;
            self.floor_at[f] = at as u16;
            let a = &mut *s.a;
            let parts = r.read(5) as usize;
            a[at + F_PARTS] = parts as i32;
            let mut max_class = -1i32;
            for i in 0..parts {
                let c = r.read(4) as i32;
                a[at + F_PCLASS + i] = c;
                max_class = max_class.max(c);
            }
            for c in 0..=max_class as isize {
                let k = at + F_CLASS + c as usize * CLASS_WORDS;
                a[k] = r.read(3) as i32 + 1;
                let subs = r.read(2);
                a[k + 1] = subs as i32;
                if subs > 0 {
                    a[k + 2] = book(r.read(8))? as i32;
                }
                for j in 0..1usize << subs {
                    let b = r.read(8) as i32 - 1;
                    if b >= 0 {
                        book(b as u32)?;
                    }
                    a[k + 3 + j] = b;
                }
            }
            a[at + F_MULT] = r.read(2) as i32 + 1;
            let range_bits = r.read(4);
            a[at + F_X] = 0;
            a[at + F_X + 1] = 1 << range_bits;
            let mut values = 2usize;
            for i in 0..parts {
                let c = a[at + F_PCLASS + i] as usize;
                for _ in 0..a[at + F_CLASS + c * CLASS_WORDS] {
                    if values >= 65 {
                        return Err(Bad::Broken);
                    }
                    a[at + F_X + values] = r.read(range_bits) as i32;
                    values += 1;
                }
            }
            a[at + F_VALUES] = values as i32;
            let x = |i: usize| a[at + F_X + i];
            // neighbors and the order by X; the X list must not repeat
            let mut order = [0u8; 65];
            for (i, o) in order.iter_mut().enumerate().take(values) {
                *o = i as u8;
            }
            for i in 1..values {
                let mut j = i;
                while j > 0 && x(order[j - 1] as usize) > x(order[j] as usize) {
                    order.swap(j - 1, j);
                    j -= 1;
                }
            }
            for i in 1..values {
                if x(order[i - 1] as usize) == x(order[i] as usize) {
                    return Err(Bad::Broken);
                }
            }
            let mut low = [0u8; 65];
            let mut high = [0u8; 65];
            for i in 2..values {
                let (mut lo, mut hi) = (0usize, 1usize);
                for j in 0..i {
                    if x(j) < x(i) && x(j) > x(lo) {
                        lo = j;
                    }
                    if x(j) > x(i) && x(j) < x(hi) {
                        hi = j;
                    }
                }
                (low[i], high[i]) = (lo as u8, hi as u8);
            }
            for i in 0..values {
                a[at + F_SORT + i] = i32::from(order[i]);
                a[at + F_LOW + i] = i32::from(low[i]);
                a[at + F_HIGH + i] = i32::from(high[i]);
            }
        }
        // residues
        self.residues = r.read(6) as usize + 1;
        for k in 0..self.residues {
            let kind = r.read(16);
            if kind > 2 {
                return Err(Bad::Broken);
            }
            let at = s.take(RES_WORDS)?;
            self.res_at[k] = at as u16;
            let a = &mut *s.a;
            a[at + R_TYPE] = kind as i32;
            a[at + R_BEGIN] = r.read(24) as i32;
            a[at + R_END] = r.read(24) as i32;
            a[at + R_PSIZE] = r.read(24) as i32 + 1;
            let classes = r.read(6) as usize + 1;
            a[at + R_CLASSES] = classes as i32;
            let cb = book(r.read(8))?;
            a[at + R_CBOOK] = cb as i32;
            let mut cascade = [0u32; 64];
            for c in cascade.iter_mut().take(classes) {
                let low = r.read(3);
                let high = if r.read(1) == 1 { r.read(5) } else { 0 };
                *c = (high << 3) | low;
            }
            for (c, &cas) in cascade.iter().enumerate().take(classes) {
                for j in 0..8 {
                    let v = if cas >> j & 1 == 1 {
                        let b = book(r.read(8))?;
                        if a[self.book_at[b as usize] as usize + B_LOOKUP] & 0xFF == 0 {
                            return Err(Bad::Broken);
                        }
                        b as i32
                    } else {
                        -1
                    };
                    a[at + R_BOOKS + c * 8 + j] = v;
                }
            }
        }
        // mappings
        self.maps = r.read(6) as usize + 1;
        let ch_bits = ilog(self.ch as u32 - 1);
        for m in 0..self.maps {
            if r.read(16) != 0 {
                return Err(Bad::Broken);
            }
            let at = s.take(MAP_WORDS)?;
            self.map_at[m] = at as u16;
            let a = &mut *s.a;
            let submaps = if r.read(1) == 1 {
                r.read(4) as usize + 1
            } else {
                1
            };
            a[at + M_SUBMAPS] = submaps as i32;
            let steps = if r.read(1) == 1 {
                r.read(8) as usize + 1
            } else {
                0
            };
            a[at + M_STEPS] = steps as i32;
            for i in 0..steps {
                let mag = r.read(ch_bits) as usize;
                let ang = r.read(ch_bits) as usize;
                if mag == ang || mag >= self.ch || ang >= self.ch {
                    return Err(Bad::Broken);
                }
                a[at + M_COUPLE + i] = (mag | (ang << 8)) as i32;
            }
            if r.read(2) != 0 {
                return Err(Bad::Broken);
            }
            for c in 0..self.ch {
                let mux = if submaps > 1 { r.read(4) as usize } else { 0 };
                if mux >= submaps {
                    return Err(Bad::Broken);
                }
                a[at + M_MUX + c] = mux as i32;
            }
            for sm in 0..submaps {
                r.read(8);
                let f = r.read(8) as usize;
                let res = r.read(8) as usize;
                if f >= self.floors || res >= self.residues {
                    return Err(Bad::Broken);
                }
                a[at + M_SUB + 2 * sm] = f as i32;
                a[at + M_SUB + 2 * sm + 1] = res as i32;
            }
        }
        // modes
        self.modes = r.read(6) as usize + 1;
        for m in 0..self.modes {
            let flag = r.read(1) as u8;
            let window = r.read(16);
            let transform = r.read(16);
            let map = r.read(8) as usize;
            if window != 0 || transform != 0 || map >= self.maps {
                return Err(Bad::Broken);
            }
            self.mode[m] = (flag, map as u8);
        }
        if r.read(1) != 1 || r.end {
            return Err(Bad::Broken);
        }
        self.setup_end = s.at;
        Ok(())
    }

    /// The stream's tables after the setup: both sizes' twiddles, the
    /// long FFT's roots, both window slopes (Vorbis' power-sine,
    /// sin(pi/2 sin^2 x)).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn tables(&self, arena: &mut [i32]) {
        let (nl, ns) = (self.bs[1], self.bs[0]);
        let t = &mut arena[self.setup_end..self.setup_end + self.tables_len()];
        let (tw_l, t) = t.split_at_mut(nl / 2);
        let (tw_s, t) = t.split_at_mut(ns / 2);
        let (rt, t) = t.split_at_mut(self.big());
        let (win_l, win_s) = t.split_at_mut(nl / 2);
        twiddles(nl, tw_l);
        twiddles(ns, tw_s);
        roots(self.big(), rt);
        for w in [win_l, win_s] {
            let len = w.len() as u64;
            for (i, v) in w.iter_mut().enumerate() {
                let turn = (((2 * i as u64 + 1) << 32) / (8 * len)) as u32;
                let s = i64::from(sin_cos(turn).0);
                let s2 = (s * s) >> 31;
                *v = sin_cos(((s2 + 1) >> 1) as u32).0;
            }
        }
    }

    /// One audio packet decoded: the samples a channel it completes (none
    /// for the first after the setup or [`Decoder::reset`]), kept in the
    /// arena for [`Decoder::out16`].
    #[inline(never)]
    pub fn frame(&mut self, arena: &mut [i32], parts: &[&[u8]]) -> Result<usize, Bad> {
        if !self.ready() {
            return Err(Bad::Broken);
        }
        self.have = 0;
        let mut r = Bits::new(parts);
        if r.read(1) != 0 {
            return Err(Bad::Broken);
        }
        let m = r.read(ilog(self.modes as u32 - 1)) as usize;
        if m >= self.modes || r.end {
            return Err(Bad::Broken);
        }
        let (flag, map) = self.mode[m];
        let long = flag == 1;
        let n = self.bs[usize::from(flag)];
        let (prev_w, next_w) = if long { (r.read(1), r.read(1)) } else { (0, 0) };
        if r.end {
            return Err(Bad::Broken);
        }
        let (nl, ns) = (self.bs[1], self.bs[0]);
        let h = nl / 2;
        let n2 = n / 2;
        let ch = self.ch;
        let (setup, rest) = arena.split_at_mut(self.setup_end);
        let setup: &[i32] = setup;
        let (tabs, rest) = rest.split_at_mut(self.tables_len());
        let tabs: &[i32] = tabs;
        let (spec, rest) = rest.split_at_mut(ch * h);
        let (ov, rest) = rest.split_at_mut(ch * h);
        let (out, rest) = rest.split_at_mut(nl);
        let work = &mut rest[..h];
        let map_at = self.map_at[usize::from(map)] as usize;
        let mux = |c: usize| setup[map_at + M_MUX + c] as usize;
        let sub = |s: usize, k: usize| setup[map_at + M_SUB + 2 * s + k] as usize;
        // floors
        let mut used = [false; MAX_CH];
        for (c, u) in used.iter_mut().enumerate().take(ch) {
            let f = self.floor_at[sub(mux(c), 0)] as usize;
            *u = self.floor_packet(setup, f, c, &mut r);
        }
        let steps = setup[map_at + M_STEPS] as usize;
        let pair = |i: usize| {
            let w = setup[map_at + M_COUPLE + i] as usize;
            (w & 0xFF, w >> 8)
        };
        for i in 0..steps {
            let (mg, an) = pair(i);
            if used[mg] || used[an] {
                (used[mg], used[an]) = (true, true);
            }
        }
        // residues, by submap
        for c in 0..ch {
            spec[c * h..c * h + n2].fill(0);
        }
        for sm in 0..setup[map_at + M_SUBMAPS] as usize {
            let mut chans = [0usize; MAX_CH];
            let mut dnd = [false; MAX_CH];
            let mut k = 0;
            for (c, &u) in used.iter().enumerate().take(ch) {
                if mux(c) == sm {
                    chans[k] = c;
                    dnd[k] = !u;
                    k += 1;
                }
            }
            let res = self.res_at[sub(sm, 1)] as usize;
            residue(
                setup,
                &self.book_at,
                res,
                spec,
                h,
                &chans[..k],
                &dnd[..k],
                n2,
                out,
                &mut r,
            );
        }
        // coupling, last step first
        for i in (0..steps).rev() {
            let (mg, an) = pair(i);
            for j in 0..n2 {
                let (mm, aa) = (spec[mg * h + j], spec[an * h + j]);
                let (nm, na) = if mm > 0 {
                    if aa > 0 {
                        (mm, mm.wrapping_sub(aa))
                    } else {
                        (mm.wrapping_add(aa), mm)
                    }
                } else if aa > 0 {
                    (mm, mm.wrapping_add(aa))
                } else {
                    (mm.wrapping_sub(aa), mm)
                };
                spec[mg * h + j] = nm;
                spec[an * h + j] = na;
            }
        }
        // windows
        let left_short = long && prev_w == 0;
        let right_short = long && next_w == 0;
        let (left_start, left_n) = if left_short {
            (n / 4 - ns / 4, ns / 2)
        } else {
            (0, n2)
        };
        let (right_start, right_n) = if right_short {
            (3 * n / 4 - ns / 4, ns / 2)
        } else {
            (n2, n2)
        };
        let (tw_l, t) = tabs.split_at(nl / 2);
        let (tw_s, t) = t.split_at(ns / 2);
        let (rt, t) = t.split_at(self.big());
        let (win_l, win_s) = t.split_at(nl / 2);
        let slope = |len: usize| if len == ns / 2 { win_s } else { win_l };
        let (wl, wr) = (slope(left_n), slope(right_n));
        let tw = if long { tw_l } else { tw_s };
        let prev = self.prev_n;
        let made = Self::samples_between(prev, n);
        for c in 0..ch {
            let sp = &mut spec[c * h..c * h + h];
            let o = &mut out[..n];
            if used[c] {
                let f = self.floor_at[sub(mux(c), 0)] as usize;
                let shift = self.floor_curve(setup, f, c, n2, sp, work);
                imdct(&sp[..n2], work, o, tw, rt, self.big(), shift);
                o[..left_start].fill(0);
                for (i, v) in o[left_start..left_start + left_n].iter_mut().enumerate() {
                    *v = mulq31(*v, wl[i]);
                }
                for (i, v) in o[right_start..right_start + right_n].iter_mut().enumerate() {
                    *v = mulq31(*v, wr[right_n - 1 - i]);
                }
                o[right_start + right_n..].fill(0);
            } else {
                o.fill(0);
            }
            // the previous block's right half and this one's left, from
            // centre to centre
            let ovc = &mut ov[c * h..c * h + h];
            for t in 0..made {
                let p = if t < prev / 2 { ovc[t] } else { 0 };
                let ci = (t + n / 4) as isize - (prev / 4) as isize;
                let q = if ci >= 0 { o[ci as usize] } else { 0 };
                sp[t] = p.saturating_add(q);
            }
            ovc[..n2].copy_from_slice(&o[n2..n]);
        }
        self.prev_n = n;
        self.have = made;
        Ok(made)
    }

    /// A channel's floor 1 values read from the packet; `false` for a
    /// channel unused this packet (or one cut by the packet's end).
    fn floor_packet(&mut self, a: &[i32], f: usize, c: usize, r: &mut Bits) -> bool {
        if r.read(1) == 0 {
            return false;
        }
        let range = [256u32, 128, 86, 64][a[f + F_MULT] as usize - 1];
        let bits = ilog(range - 1);
        let ys = &mut self.ys[c];
        ys[0] = r.read(bits) as u16;
        ys[1] = r.read(bits) as u16;
        let mut off = 2usize;
        for i in 0..a[f + F_PARTS] as usize {
            let k = f + F_CLASS + a[f + F_PCLASS + i] as usize * CLASS_WORDS;
            let (dims, subs) = (a[k] as usize, a[k + 1] as u32);
            let csub = (1u32 << subs) - 1;
            let mut cval = 0u32;
            if subs > 0 {
                let Some(v) = decode(a, self.book_at[a[k + 2] as usize] as usize, r) else {
                    return false;
                };
                cval = v;
            }
            for j in 0..dims {
                let b = a[k + 3 + (cval & csub) as usize];
                cval >>= subs;
                ys[off + j] = if b >= 0 {
                    match decode(a, self.book_at[b as usize] as usize, r) {
                        Some(v) => v as u16,
                        None => return false,
                    }
                } else {
                    0
                };
            }
            off += dims;
        }
        !r.end
    }

    /// A channel's floor curve (Vorbis I 7.2.4) drawn into `work` as
    /// levels, then the residue multiplied by it into the spectrum, scaled
    /// so its loudest line's top is at 2^26; the IMDCT's shift to Q23.
    fn floor_curve(
        &self,
        a: &[i32],
        f: usize,
        c: usize,
        n2: usize,
        sp: &mut [i32],
        work: &mut [i32],
    ) -> i32 {
        let mult = a[f + F_MULT];
        let range = [256i32, 128, 86, 64][mult as usize - 1];
        let values = a[f + F_VALUES] as usize;
        let x = |i: usize| a[f + F_X + i];
        let ys = &self.ys[c];
        let mut fy = [0i32; 65];
        let mut step2 = [false; 65];
        (fy[0], fy[1]) = (i32::from(ys[0]), i32::from(ys[1]));
        (step2[0], step2[1]) = (true, true);
        for i in 2..values {
            let (lo, hi) = (a[f + F_LOW + i] as usize, a[f + F_HIGH + i] as usize);
            let pred = point(x(lo), fy[lo], x(hi), fy[hi], x(i));
            let val = i32::from(ys[i]);
            let (high_room, low_room) = (range - pred, pred);
            let room = 2 * high_room.min(low_room);
            if val != 0 {
                (step2[lo], step2[hi], step2[i]) = (true, true, true);
                fy[i] = if val >= room {
                    if high_room > low_room {
                        val - low_room + pred
                    } else {
                        pred - val + high_room - 1
                    }
                } else if val & 1 == 1 {
                    pred - (val + 1) / 2
                } else {
                    pred + val / 2
                };
            } else {
                fy[i] = pred;
            }
        }
        let n2i = n2 as i32;
        let (mut lx, mut ly) = (0i32, fy[0] * mult);
        for k in 1..values {
            let i = a[f + F_SORT + k] as usize;
            if step2[i] {
                let (hx, hy) = (x(i), fy[i] * mult);
                line(lx, ly, hx, hy, n2i, work);
                (lx, ly) = (hx, hy);
            }
        }
        if lx < n2i {
            for v in &mut work[lx as usize..n2] {
                *v = ly;
            }
        }
        let gain = |x: usize| i64::from(INVERSE_DB[work[x].clamp(0, 255) as usize]);
        let mut top = 0u64;
        for (i, &s) in sp[..n2].iter().enumerate() {
            top |= (i64::from(s) * gain(i)).unsigned_abs();
        }
        if top == 0 {
            return 0;
        }
        let up = 26 - (63 - top.leading_zeros() as i32);
        for (i, s) in sp[..n2].iter_mut().enumerate() {
            *s = shl(i64::from(*s) * gain(i), up);
        }
        // the spectrum was the residue (Q16) times the floor (Q31), times
        // 2^up; out in Q23
        OUT_Q - 47 - up
    }

    /// `n` of channel `c`'s samples from `from` of the last packet's, into
    /// `out` as 16-bit (rounded, clipped), per channel.
    pub fn out16(&self, arena: &[i32], from: usize, out: &mut [[i16; 1152]; 2], n: usize) {
        let n = n.min(1152).min(self.have.saturating_sub(from));
        let h = self.bs[1] / 2;
        let base = self.setup_end + self.tables_len();
        for c in 0..self.ch {
            let sp = &arena[base + c * h + from..base + c * h + from + n];
            for (o, &s) in out[c][..n].iter_mut().zip(sp) {
                let shift = OUT_Q - 15;
                *o = ((s + (1 << (shift - 1))) >> shift).clamp(-32_768, 32_767) as i16;
            }
        }
    }
}

/// Floor 1's predicted level at `x` on the line between two posts.
fn point(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let dy = y1 - y0;
    let adx = (x1 - x0).max(1);
    let off = dy.abs() * (x - x0) / adx;
    if dy < 0 { y0 - off } else { y0 + off }
}

/// Floor 1's integer line from `(x0, y0)` up to `x1` (not included),
/// clipped at `n`.
fn line(x0: i32, y0: i32, x1: i32, y1: i32, n: i32, v: &mut [i32]) {
    let dy = y1 - y0;
    let adx = x1 - x0;
    if adx <= 0 {
        return;
    }
    let base = dy / adx;
    let ady = dy.abs() - base.abs() * adx;
    let sy = if dy < 0 { base - 1 } else { base + 1 };
    let mut y = y0;
    let mut err = 0;
    if x0 < n {
        v[x0 as usize] = y;
    }
    for x in x0 + 1..x1.min(n) {
        err += ady;
        if err >= adx {
            err -= adx;
            y += sy;
        } else {
            y += base;
        }
        v[x as usize] = y;
    }
}

/// One submap's residue (Vorbis I 8.6) added into its channels' spectra
/// (Q16): formats 0 and 1 a vector a channel, format 2 the channels
/// interleaved into one. Stops quietly at the packet's end.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn residue(
    a: &[i32],
    book_at: &[u16; 256],
    res: usize,
    spec: &mut [i32],
    h: usize,
    chans: &[usize],
    dnd: &[bool],
    n2: usize,
    class: &mut [i32],
    r: &mut Bits,
) {
    let kind = a[res + R_TYPE];
    let nch = chans.len();
    if nch == 0 || (kind == 2 && dnd.iter().all(|&d| d)) {
        return;
    }
    let (nvec, size) = if kind == 2 { (1, n2 * nch) } else { (nch, n2) };
    let begin = (a[res + R_BEGIN] as usize).min(size);
    let end = (a[res + R_END] as usize).min(size);
    let psize = a[res + R_PSIZE] as usize;
    let classes = a[res + R_CLASSES] as u32;
    let cbook = book_at[a[res + R_CBOOK] as usize] as usize;
    let cw = a[cbook + B_DIMS] as usize;
    let parts = end.saturating_sub(begin) / psize;
    if parts == 0 || nvec * parts > class.len() {
        return;
    }
    let skip = |v: usize| kind != 2 && dnd[v];
    let mut put = |v: usize, i: usize, val: i32| {
        if i >= size {
            return;
        }
        let (c, at) = if kind == 2 {
            (chans[i % nch], i / nch)
        } else {
            (chans[v], i)
        };
        let s = &mut spec[c * h + at];
        *s = s.wrapping_add(val);
    };
    for pass in 0..8 {
        let mut p = 0;
        while p < parts {
            if pass == 0 {
                for v in 0..nvec {
                    if skip(v) {
                        continue;
                    }
                    let Some(mut temp) = decode(a, cbook, r) else {
                        return;
                    };
                    for i in (0..cw).rev() {
                        if p + i < parts {
                            class[v * parts + p + i] = (temp % classes) as i32;
                        }
                        temp /= classes;
                    }
                }
            }
            for _ in 0..cw {
                if p >= parts {
                    break;
                }
                for v in 0..nvec {
                    if skip(v) {
                        continue;
                    }
                    let cl = class[v * parts + p] as usize;
                    let b = a[res + R_BOOKS + cl * 8 + pass];
                    if b < 0 {
                        continue;
                    }
                    let book = book_at[b as usize] as usize;
                    let dims = a[book + B_DIMS] as usize;
                    let off = begin + p * psize;
                    if kind == 0 {
                        let step = psize / dims;
                        for i in 0..step {
                            let Some(e) = decode(a, book, r) else {
                                return;
                            };
                            vq(a, book, e, |j, val| put(v, off + i + j * step, val));
                        }
                    } else {
                        let mut i = 0;
                        while i < psize {
                            let Some(e) = decode(a, book, r) else {
                                return;
                            };
                            vq(a, book, e, |j, val| {
                                if i + j < psize {
                                    put(v, off + i + j, val);
                                }
                            });
                            i += dims;
                        }
                    }
                }
                p += 1;
            }
        }
    }
}

pub mod ogg;

#[cfg(test)]
mod tests;
