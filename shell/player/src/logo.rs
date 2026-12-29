//! A station's logo made into its sleeve on the X51v itself (R1050), a step
//! at a time: the file as its server sent it, averaged into the sleeve's
//! tile, painted on black glass as LegacySync paints it
//! (`pc/legacysync/src/radio/sleeve.rs`), written as the JPEG Music reads.
//!
//! Iterate, don't imitate (rule 0): a phone's radio app decodes a logo whole
//! (a 512-pixel one is 1 MB of memory) and scales that; LegacySync does the
//! same on the PC. Here a PNG goes through deflate's own 32 KB window and
//! each row is added to the tile's as it comes, so any side costs the same
//! 104 KB, borrowed for the moment it takes; a JPEG is decoded straight to
//! the tile's size (`rp_pim::jpeg`). Everything is whole numbers (the CPU
//! has no FPU), and each step is a few milliseconds, so nothing on the
//! screen waits for it.
//!
//! LegacySync reads no ICO, a site's commonest icon, and enlarges a small
//! logo into blocks: here an ICO's largest picture is read, and a small logo
//! keeps its own size in the tile.
//!
//! The file is anyone's (the directory names its address), so every length
//! is checked and a damaged one ends in [`Err`], never a panic.

use rp_inflate::{Unpacker, WINDOW, paeth};
use rp_pim::jpeg::{Decoder, Progress};
use rp_pim::jpeg_out::Writer;

/// The sleeve made, a side.
pub const SIDE: usize = 176;
/// The tile on it and the logo in the tile, their sides and places.
const TILE: usize = 113;
const TILE_X: usize = 32;
const TILE_Y: usize = 21;
const PAD: usize = TILE / 10;
const LOGO: usize = TILE - 2 * PAD;
/// The tile's rounded corner.
const CORNER: i32 = 18;

/// The largest logo file read, held beside [`ROOM`] in one lent block of 240
/// KB (24 KB, the side connection's own room, held 2 of 22 real pictures).
pub const FILE: usize = 112 * 1024;
/// The longest stored block taken (packed data that didn't get smaller).
const STORED: usize = 24 * 1024;
/// The largest side, and a row's bytes, of a PNG read.
const PNG_SIDE: usize = 2048;
const ROW: usize = 8 * 1024;
/// Unpacked a step: about 4 ms of the X51v's CPU (48 ms for an icon's 100 KB
/// measured there).
const STEP: usize = 8 * 1024;
/// An ICO's rows a step (256 pixels each at most).
const ROWS: usize = 8;
/// A logo smaller than this, a side, is a browser tab's mark: the station's
/// made sleeve says more.
const SMALL: usize = 32;
/// JPEG squares written a step (121 in all).
const SQUARES: usize = 6;
/// The window, with a step past it and a stored block's worth.
const HELD: usize = WINDOW + ROW + STEP + STORED;
/// The bytes of room lent while one is made ([`Maker::step`]).
pub const ROOM: usize = HELD + 2 * ROW + 4 * 4 * LOGO + 4 * LOGO * LOGO;
const _: () = assert!(ROOM + FILE <= 240 * 1024 && ROOM.is_multiple_of(4));

/// The bytes of a sleeve laid out ([`Maker::lay`]), as the card keeps one.
pub const LAID: usize = SIDE * SIDE * 2;
const _: () = assert!(LAID <= FILE);
/// The Radio widget's picture of it, a side ([`shrink`]).
pub const SHOWN: usize = 80;
/// Its bytes.
pub const SHOWN_BYTES: usize = SHOWN * SHOWN * 4;

/// What a sleeve is known by on the card: the name Music gives it
/// (`key_at` of `logo:<id>`, as 16 hex digits).
#[must_use]
#[optimize(size)]
pub fn kept_as(id: &[u8]) -> u64 {
    let h = b"logo:"
        .iter()
        .chain(id)
        .fold(0xCBF2_9CE4_8422_2325u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
        });
    let hex: [u8; 16] =
        core::array::from_fn(|k| b"0123456789abcdef"[(h >> (60 - 4 * k)) as usize & 15]);
    crate::coverart::key_named(&hex)
}

/// A sleeve of [`LAID`] bytes made [`SHOWN`] a side into `out`, blue first,
/// each pixel the average of the 2.2 by 2.2 it stands for: false if either
/// is too short.
#[must_use]
pub fn shrink(laid: &[u8], out: &mut [u8]) -> bool {
    // (in fifths of a sleeve's pixel: eleven a pixel)
    const _: () = assert!(SIDE * 5 == SHOWN * 11);
    let (Some(px), Some(out)) = (laid.get(..LAID), out.get_mut(..SHOWN_BYTES)) else {
        return false;
    };
    let px = px.as_chunks::<2>().0;
    let over = |v: usize| {
        let (a, b) = (11 * v, 11 * v + 11);
        (a / 5..b.div_ceil(5)).map(move |s| (s, (b.min(5 * s + 5) - a.max(5 * s)) as u32))
    };
    for (k, o) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let mut sum = [0u32; 3];
        for (y, wy) in over(k / SHOWN) {
            for (x, wx) in over(k % SHOWN) {
                let c = u32::from(u16::from_le_bytes(px[y * SIDE + x]));
                let w = wx * wy;
                sum[0] += (c & 31) * w;
                sum[1] += (c >> 5 & 63) * w;
                sum[2] += (c >> 11) * w;
            }
        }
        let up = |s: u32, top: u32| ((s * 255 + top * 121 / 2) / (top * 121)) as u8;
        *o = [up(sum[0], 31), up(sum[1], 63), up(sum[2], 31), 255];
    }
    true
}

/// Where the directory's own entry of station `id` is read (its mirror
/// `mirror`), into `out`: its length, or 0 for no id of the directory's.
#[optimize(size)]
pub fn entry(id: &[u8], mirror: usize, out: &mut [u8; 240]) -> usize {
    use crate::radiodir::MIRRORS;
    let sound = |c: &u8| c.is_ascii_hexdigit() || *c == b'-';
    if id.len() != 36 || !id.iter().all(sound) {
        return 0;
    }
    let host = MIRRORS[mirror % MIRRORS.len()].as_bytes();
    let mut n = 0;
    for part in [b"http://", host, b"/json/stations/byuuid/", id] {
        out[n..n + part.len()].copy_from_slice(part);
        n += part.len();
    }
    n
}

/// The logo's address in the directory's `answer`, into `out`: its length,
/// or 0: none, or one the X51v must not be sent to. Anyone may write an
/// entry, so an address on the home network ([`private`]) is refused, as
/// LegacySync refuses it.
#[optimize(size)]
pub fn address(answer: &[u8], out: &mut [u8; 240]) -> usize {
    const KEY: &[u8] = b"\"favicon\":\"";
    let Some(at) = answer.windows(KEY.len()).position(|w| w == KEY) else {
        return 0;
    };
    let (mut n, mut ended) = (0, false);
    let mut rest = answer[at + KEY.len()..].iter();
    while let Some(&c) = rest.next() {
        let c = match c {
            b'"' => {
                ended = true;
                break;
            }
            // (JSON's "\/" is "/"; no other escape belongs in an address)
            b'\\' if rest.next() == Some(&b'/') => b'/',
            b'\\' => return 0,
            c => c,
        };
        if n == out.len() || !c.is_ascii_graphic() {
            return 0;
        }
        out[n] = c;
        n += 1;
    }
    let url = &out[..n];
    let host = url
        .strip_prefix(b"http://")
        .or_else(|| url.strip_prefix(b"https://"))
        .and_then(|r| r.split(|c| b"/?#".contains(c)).next())
        // (a name before it, `a@b`, only hides whose it is)
        .filter(|h| !h.contains(&b'@'))
        .and_then(|h| h.split(|&c| c == b':').next());
    if ended && host.is_some_and(|h| !private(h)) {
        n
    } else {
        0
    }
}

/// A host the X51v must not be sent to by another's address: its own, the
/// home network's, a bare name, or a number written to look like none of
/// them. (An IPv6 one too: the X51v speaks IPv4.)
fn private(host: &[u8]) -> bool {
    let Ok(h) = core::str::from_utf8(host) else {
        return true;
    };
    let h = h.strip_suffix('.').unwrap_or(h);
    let Some((_, last)) = h.rsplit_once('.') else {
        return true;
    };
    if ["local", "lan", "localhost", "internal", "home", "arpa"]
        .iter()
        .any(|l| last.eq_ignore_ascii_case(l))
    {
        return true;
    }
    if !last.starts_with(|c: char| c.is_ascii_digit()) {
        return last.is_empty() || h.starts_with('[');
    }
    h.parse::<core::net::Ipv4Addr>().map_or(true, |a| {
        a.is_private()
            || a.is_loopback()
            || a.is_link_local()
            || a.is_unspecified()
            || a.is_broadcast()
            || a.is_multicast()
            // (a provider's own, RFC 6598: Tailscale's too)
            || a.octets()[0] == 100 && a.octets()[1] & 0xC0 == 64
    })
}

/// Why there is no sleeve.
pub type Why = &'static [u8];
const DAMAGED: Why = b"its logo is damaged";
const KIND: Why = b"its logo is a kind the X51v doesn't read";
const BIG: Why = b"its logo is too big";
const TINY: Why = b"its logo is too small";

/// A PNG's header, as far as a row needs it.
#[derive(Clone, Copy)]
struct Png {
    w: usize,
    h: usize,
    depth: usize,
    color: u8,
    row: usize,
    /// The bytes a pixel for the filters.
    back: usize,
    /// The packed data's length, gathered at the file's front.
    data: usize,
    /// How much of the window is read, and the row read next.
    read: usize,
    y: usize,
    all: bool,
    /// The one color meant clear, in the file's own depth (gray and RGB).
    clear: Option<[u16; 3]>,
}

enum Stage {
    Start,
    Png(Png),
    Bmp(Bmp),
    Jpeg { at: usize },
    Paint { light: bool, w: Writer },
}

/// A sleeve being made of a logo.
pub struct Maker {
    stage: Stage,
    un: Unpacker,
    dec: Decoder,
    palette: [[u8; 4]; 256],
}

impl Default for Maker {
    fn default() -> Self {
        Self::new()
    }
}

/// The room, in its parts.
struct Room<'a> {
    window: &'a mut [u8],
    rows: &'a mut [u8],
    sums: &'a mut [u8],
    logo: &'a mut [u8],
}

fn parts(room: &mut [u8]) -> Option<Room<'_>> {
    let (window, rest) = room.split_at_mut_checked(HELD)?;
    let (rows, rest) = rest.split_at_mut_checked(2 * ROW)?;
    let (sums, logo) = rest.split_at_mut_checked(16 * LOGO)?;
    let logo = logo.get_mut(..4 * LOGO * LOGO)?;
    Some(Room {
        window,
        rows,
        sums,
        logo,
    })
}

fn u32_in(b: &[u8], k: usize) -> u32 {
    b.get(4 * k..4 * k + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn put_u32(b: &mut [u8], k: usize, v: u32) {
    if let Some(b) = b.get_mut(4 * k..4 * k + 4) {
        b.copy_from_slice(&v.to_le_bytes());
    }
}

/// The parts of `LOGO` cells that pixel `x` of `n` covers, the picture's
/// longer side `big` across them all: each cell and how much of it, out of
/// `2 * big` (in halves, so an odd margin is centered exactly).
fn cells(x: usize, n: usize, big: usize) -> impl Iterator<Item = (usize, u32)> {
    let cell = 2 * big;
    let edge = (big - n) * LOGO;
    let (a, b) = (edge + 2 * x * LOGO, edge + 2 * (x + 1) * LOGO);
    (a / cell..b.div_ceil(cell).min(LOGO)).map(move |t| {
        let over = b.min((t + 1) * cell) - a.max(t * cell);
        (t, over as u32)
    })
}

impl Png {
    fn read(file: &mut [u8], palette: &mut [[u8; 4]; 256]) -> Result<Self, Why> {
        let head = file.get(..33).ok_or(DAMAGED)?;
        if &head[12..16] != b"IHDR" {
            return Err(DAMAGED);
        }
        let at = |k: usize| u32::from_be_bytes([head[k], head[k + 1], head[k + 2], head[k + 3]]);
        let (w, h) = (at(16) as usize, at(20) as usize);
        let (depth, color) = (usize::from(head[24]), head[25]);
        if w == 0 || h == 0 {
            return Err(DAMAGED);
        }
        if w > PNG_SIDE || h > PNG_SIDE {
            return Err(BIG);
        }
        let channels = match (color, depth) {
            (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
            (4, 8 | 16) => 2,
            (2, 8 | 16) => 3,
            (6, 8 | 16) => 4,
            _ => return Err(KIND),
        };
        // (interlaced: rare for a logo, and its rows don't come in order)
        if head[26..29] != [0, 0, 0] {
            return Err(KIND);
        }
        let row = (w * channels * depth).div_ceil(8);
        if row >= ROW {
            return Err(BIG);
        }
        palette.fill([0, 0, 0, 255]);
        let mut p = Self {
            w,
            h,
            depth,
            color,
            row,
            back: (channels * depth).div_ceil(8),
            data: 0,
            read: 0,
            y: 0,
            all: false,
            clear: None,
        };
        let mut at = 8;
        while let Some(head) = file.get(at..at + 8) {
            let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
            let kind = [head[4], head[5], head[6], head[7]];
            let from = at + 8;
            let to = from.checked_add(len).ok_or(DAMAGED)?;
            let body = file.get(from..to).ok_or(DAMAGED)?;
            match &kind {
                b"PLTE" => {
                    for (c, p) in body.as_chunks::<3>().0.iter().zip(&mut *palette) {
                        p[..3].copy_from_slice(c);
                    }
                }
                b"tRNS" if color == 3 => {
                    for (&a, p) in body.iter().zip(&mut *palette) {
                        p[3] = a;
                    }
                }
                b"tRNS" if color == 0 && len >= 2 => {
                    p.clear = Some([u16::from_be_bytes([body[0], body[1]]); 3]);
                }
                b"tRNS" if color == 2 && len >= 6 => {
                    p.clear = Some([0, 2, 4].map(|k| u16::from_be_bytes([body[k], body[k + 1]])));
                }
                // (its pieces moved together, never past where they were)
                b"IDAT" => {
                    file.copy_within(from..to, p.data);
                    p.data += len;
                }
                b"IEND" => break,
                _ => {}
            }
            at = to + 4;
        }
        if p.data == 0 { Err(DAMAGED) } else { Ok(p) }
    }

    /// Pixel `x` of the row `b`: red, green, blue and how solid.
    fn pixel(&self, b: &[u8], x: usize, palette: &[[u8; 4]; 256]) -> [u8; 4] {
        let wide = self.depth == 16;
        // (a channel's value as it is in the file, and as a byte)
        let raw = |k: usize| {
            if wide {
                u16::from_be_bytes([b[2 * k], b[2 * k + 1]])
            } else {
                u16::from(b[k])
            }
        };
        let byte = |v: u16| if wide { (v >> 8) as u8 } else { v as u8 };
        match self.color {
            0 | 3 => {
                let v = if self.depth < 8 {
                    let bit = x * self.depth;
                    let mask = (1u16 << self.depth) - 1;
                    u16::from(b[bit / 8]) >> (8 - self.depth - bit % 8) & mask
                } else {
                    raw(x)
                };
                if self.color == 3 {
                    return palette[usize::from(v & 255)];
                }
                let g = match self.depth {
                    1 => v as u8 * 255,
                    2 => v as u8 * 85,
                    4 => v as u8 * 17,
                    _ => byte(v),
                };
                let clear = self.clear.is_some_and(|c| c[0] == v);
                [g, g, g, if clear { 0 } else { 255 }]
            }
            4 => {
                let g = byte(raw(2 * x));
                [g, g, g, byte(raw(2 * x + 1))]
            }
            2 => {
                let c = [raw(3 * x), raw(3 * x + 1), raw(3 * x + 2)];
                let a = if self.clear == Some(c) { 0 } else { 255 };
                [byte(c[0]), byte(c[1]), byte(c[2]), a]
            }
            _ => [0, 1, 2, 3].map(|k| byte(raw(4 * x + k))),
        }
    }

    /// The window's next row, its filter undone, over the row before (the
    /// two halves of `rows` by turns).
    fn unfilter<'r>(&self, window: &[u8], rows: &'r mut [u8]) -> Result<&'r [u8], Why> {
        let src = &window[self.read..=self.read + self.row];
        let (a, b) = rows.split_at_mut(ROW);
        let (row, above) = if self.y.is_multiple_of(2) {
            (a, &*b)
        } else {
            (b, &*a)
        };
        let filter = src[0];
        for (i, &v) in src[1..].iter().enumerate() {
            let left = if i >= self.back {
                row[i - self.back]
            } else {
                0
            };
            let up = if self.y > 0 { above[i] } else { 0 };
            let corner = if self.y > 0 && i >= self.back {
                above[i - self.back]
            } else {
                0
            };
            row[i] = v.wrapping_add(match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => paeth(left, up, corner),
                _ => return Err(DAMAGED),
            });
        }
        Ok(&row[..self.row])
    }
}

/// A BMP as an ICO holds it: its colors' rows, bottom up, then its mask's.
#[derive(Clone, Copy)]
struct Bmp {
    w: usize,
    h: usize,
    bits: usize,
    palette: usize,
    rows: usize,
    mask: usize,
    /// Its own alpha says what is clear (else the mask alone does).
    alpha: bool,
    y: usize,
}

fn le16(b: &[u8], at: usize) -> usize {
    b.get(at..at + 2)
        .map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])))
}

fn le32(b: &[u8], at: usize) -> usize {
    b.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// The ICO's best picture: the largest, then the most bits a pixel; where it
/// lies and how long it is.
fn best(ico: &[u8]) -> Option<(usize, usize)> {
    let side = |b: usize| if b == 0 { 256 } else { b };
    (0..le16(ico, 4).min(64))
        .filter_map(|k| {
            let e = ico.get(6 + 16 * k..22 + 16 * k)?;
            let (len, off) = (le32(e, 8), le32(e, 12));
            ico.get(off..off.checked_add(len)?)?;
            Some((side(usize::from(e[0])), le16(e, 6), off, len))
        })
        .max_by_key(|&(side, bits, ..)| (side, bits))
        .map(|(_, _, off, len)| (off, len))
}

impl Bmp {
    fn read(b: &[u8]) -> Result<Self, Why> {
        let head = le32(b, 0);
        let (w, h2, bits) = (le32(b, 4), le32(b, 8), le16(b, 14));
        if head < 40 || le32(b, 16) != 0 || !matches!(bits, 1 | 4 | 8 | 24 | 32) {
            return Err(KIND);
        }
        if w == 0 || w > 256 || h2 == 0 || h2 > 512 {
            return Err(BIG);
        }
        let h = h2 / 2;
        let colors = match (bits, le32(b, 32)) {
            (24 | 32, _) => 0,
            (_, n) if n == 0 || n > 1 << bits => 1 << bits,
            (_, n) => n,
        };
        let rows = head.checked_add(4 * colors).ok_or(DAMAGED)?;
        let mask = rows + (w * bits).div_ceil(32) * 4 * h;
        // (32 bits: some files end without the mask, their alpha saying all)
        let end = mask + w.div_ceil(32) * 4 * h;
        let mut m = Self {
            w,
            h,
            bits,
            palette: head,
            rows,
            mask,
            alpha: false,
            y: 0,
        };
        let own = b.get(rows..mask).ok_or(DAMAGED)?;
        m.alpha = bits == 32 && own.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        if b.len() < end && !m.alpha {
            return Err(DAMAGED);
        }
        Ok(m)
    }

    /// Pixel `x` of row `y` from the top.
    fn pixel(&self, b: &[u8], x: usize, y: usize) -> [u8; 4] {
        let up = self.h - 1 - y;
        let row = self.rows + (self.w * self.bits).div_ceil(32) * 4 * up;
        let bgr = |at: usize| b.get(at..at + 3).map_or([0; 3], |p| [p[2], p[1], p[0]]);
        let at = match self.bits {
            32 => row + 4 * x,
            24 => row + 3 * x,
            _ => {
                let bit = x * self.bits;
                let v = b.get(row + bit / 8).copied().unwrap_or(0);
                let k = v >> (8 - self.bits - bit % 8) & ((1u16 << self.bits) - 1) as u8;
                self.palette + 4 * usize::from(k)
            }
        };
        let [r, g, bl] = bgr(at);
        let a = if self.alpha {
            b.get(at + 3).copied().unwrap_or(0)
        } else {
            let m = self.mask + self.w.div_ceil(32) * 4 * up + x / 8;
            let hidden = b.get(m).is_none_or(|v| v >> (7 - x % 8) & 1 == 1);
            if hidden { 0 } else { 255 }
        };
        [r, g, bl, a]
    }
}

/// Row `y` of a `w` by `h` picture added to the logo's: averaged across,
/// then into the rows of cells it covers, each finished as the picture
/// leaves it. A picture smaller than the logo's place keeps its own size in
/// its middle: enlarged, it would be blocks.
fn add(
    (w, h, y): (usize, usize, usize),
    pixel: &dyn Fn(usize) -> [u8; 4],
    sums: &mut [u8],
    logo: &mut [u8],
) {
    let big = w.max(h).max(LOGO);
    let mut line = [[0u32; 4]; LOGO];
    for x in 0..w {
        let [r, g, b, a] = pixel(x);
        let a32 = u32::from(a);
        if a == 0 {
            continue;
        }
        // (a clear pixel's color counts for none)
        let p = [r, g, b, 255].map(|c| u32::from(c) * a32);
        for (t, over) in cells(x, w, big) {
            for (l, p) in line[t].iter_mut().zip(p) {
                *l += p * over;
            }
        }
    }
    for l in line.iter_mut().flatten() {
        *l /= 2 * big as u32;
    }
    let last = y + 1 == h;
    let end = (big - h) * LOGO + 2 * (y + 1) * LOGO;
    for (t, over) in cells(y, h, big) {
        for (k, &l) in line.iter().flatten().enumerate() {
            put_u32(sums, k, u32_in(sums, k) + l * over);
        }
        if last || 2 * (t + 1) * big <= end {
            for x in 0..LOGO {
                let [r, g, b, a] = [0, 1, 2, 3].map(|k| u32_in(sums, 4 * x + k) / (2 * big as u32));
                let c = |v: u32| (v * 255).checked_div(a).unwrap_or(0).min(255) as u8;
                let at = 4 * (t * LOGO + x);
                logo[at..at + 4].copy_from_slice(&[c(r), c(g), c(b), (a / 255) as u8]);
            }
            sums.fill(0);
        }
    }
}

/// The JPEG reader for the logo's size, a few milliseconds a step.
const fn paced() -> Decoder {
    let mut d = Decoder::sized(LOGO as u16, LOGO as u16);
    d.pace();
    d
}

impl Maker {
    /// Ready for a logo.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stage: Stage::Start,
            un: Unpacker::new(),
            dec: paced(),
            palette: [[0, 0, 0, 255]; 256],
        }
    }

    /// Made in its place (7 KB: never on the stack).
    pub fn make(at: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(at, Maker {
            stage: Stage::Start,
            un: Unpacker::new(),
            dec: paced(),
            palette: @each [0, 0, 0, 255],
        })
    }

    /// Ready for another.
    pub fn restart(&mut self) {
        self.stage = Stage::Start;
        self.un.restart();
        self.dec = paced();
    }

    /// The next step of the logo `file[..n]` (the same, as the last step left
    /// it, each time) in `room` ([`ROOM`] bytes, the same too): `None` with
    /// more to do, then the sleeve's JPEG in `file` and its length, or why
    /// there is none.
    #[inline(never)]
    pub fn step(
        &mut self,
        file: &mut [u8],
        n: usize,
        room: &mut [u8],
    ) -> Option<Result<usize, Why>> {
        self.on(file, n, room).unwrap_or_else(|why| Some(Err(why)))
    }

    fn on(
        &mut self,
        file: &mut [u8],
        n: usize,
        room: &mut [u8],
    ) -> Result<Option<Result<usize, Why>>, Why> {
        let r = parts(room).ok_or(BIG)?;
        match &mut self.stage {
            Stage::Start => {
                let f = file.get_mut(..n).ok_or(BIG)?;
                r.logo.fill(0);
                r.sums.fill(0);
                // an ICO: its best picture, a PNG or a BMP, moved to the front
                let ico = f.starts_with(&[0, 0, 1, 0]);
                let f = if ico {
                    let (off, len) = best(f).ok_or(DAMAGED)?;
                    f.copy_within(off..off + len, 0);
                    &mut f[..len]
                } else {
                    f
                };
                self.stage = if f.starts_with(b"\x89PNG\r\n\x1a\n") {
                    let p = Png::read(f, &mut self.palette)?;
                    if p.w.max(p.h) < SMALL {
                        return Err(TINY);
                    }
                    Stage::Png(p)
                } else if ico {
                    let m = Bmp::read(f)?;
                    if m.w.max(m.h) < SMALL {
                        return Err(TINY);
                    }
                    Stage::Bmp(m)
                } else if f.starts_with(&[0xFF, 0xD8]) {
                    Stage::Jpeg { at: 0 }
                } else {
                    return Err(KIND);
                };
            }
            Stage::Png(p) => {
                if !p.all {
                    let src = file.get(..p.data).ok_or(DAMAGED)?;
                    p.all = self.un.window(src, r.window, STEP).map_err(|_| DAMAGED)?.1;
                }
                let filled = self.un.filled();
                while p.y < p.h && p.read + 1 + p.row <= filled {
                    let row = p.unfilter(r.window, r.rows)?;
                    let (me, palette) = (*p, &self.palette);
                    let px = |x: usize| me.pixel(row, x, palette);
                    add((p.w, p.h, p.y), &px, r.sums, r.logo);
                    p.read += 1 + p.row;
                    p.y += 1;
                }
                if p.y == p.h {
                    self.paint(file, r.logo)?;
                } else if p.all {
                    return Err(DAMAGED);
                } else {
                    p.read -= self.un.slide(r.window, filled - p.read);
                }
            }
            Stage::Bmp(m) => {
                for _ in 0..ROWS {
                    if m.y == m.h {
                        break;
                    }
                    let (me, f) = (*m, &*file);
                    add((m.w, m.h, m.y), &|x| me.pixel(f, x, me.y), r.sums, r.logo);
                    m.y += 1;
                }
                if m.y == m.h {
                    self.paint(file, r.logo)?;
                }
            }
            Stage::Jpeg { at } => {
                let f = file.get(*at..n).ok_or(DAMAGED)?;
                // (the logo's own room for its sums, a word a pixel)
                let done = {
                    let words = rp_hal_mem::bytes_as_words_mut(r.logo).ok_or(BIG)?;
                    match self.dec.feed(f, true, words).map_err(|e| match e {
                        rp_pim::jpeg::Error::Kind => KIND,
                        _ => DAMAGED,
                    })? {
                        Progress::Done => true,
                        Progress::More(0) => return Err(DAMAGED),
                        Progress::More(k) => {
                            *at += k;
                            false
                        }
                    }
                };
                if done {
                    // (its reader makes it the logo's size whatever it was)
                    let (w, h) = self.dec.detail();
                    if (w.max(h) as usize) < LOGO / 2 {
                        return Err(TINY);
                    }
                    let words = rp_hal_mem::bytes_as_words_mut(r.logo).ok_or(BIG)?;
                    for y in 0..LOGO {
                        for x in 0..LOGO {
                            let (r, g, b) = self.dec.rgb(words, x, y);
                            // (its own word, read for the last time)
                            words[y * LOGO + x] = u32::from_le_bytes([r, g, b, 255]);
                        }
                    }
                    self.paint(file, r.logo)?;
                }
            }
            Stage::Paint { light, w } => {
                let (light, logo) = (*light, &*r.logo);
                if w.go(&|x, y| pixel(logo, light, x, y), file, SQUARES) {
                    return Ok(Some(w.written().ok_or(BIG)));
                }
            }
        }
        Ok(None)
    }

    /// The sleeve just made, laid out as the card keeps one: `rows` of it
    /// from `y` into `out` ([`LAID`] bytes), dithered to 16 bits. The logo
    /// is still in `room`. False: it isn't, or there is no such row.
    #[must_use]
    pub fn lay(&self, room: &mut [u8], y: usize, rows: usize, out: &mut [u8]) -> bool {
        let (Stage::Paint { light, .. }, Some(r)) = (&self.stage, parts(room)) else {
            return false;
        };
        let Some(out) = out.get_mut(2 * SIDE * y..2 * SIDE * (y + rows).min(SIDE)) else {
            return false;
        };
        for (k, o) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let (x, y) = (k % SIDE, y + k / SIDE);
            let (r, g, b) = pixel(r.logo, *light, x, y);
            let d = [[0u16, 2], [3, 1]][y & 1][x & 1];
            let to = |v: u8, d: u16, bits: u16| (u16::from(v) + d).min(255) >> (8 - bits);
            *o = (to(r, 2 * d, 5) << 11 | to(g, d, 6) << 5 | to(b, 2 * d, 5)).to_le_bytes();
        }
        true
    }

    /// The logo in: the sleeve begun over its file.
    fn paint(&mut self, file: &mut [u8], logo: &[u8]) -> Result<(), Why> {
        // a dark logo on a clear ground gets a light tile (it'd be lost)
        let (mut lum, mut solid, mut clear) = (0u64, 0u64, 0usize);
        for p in logo.as_chunks::<4>().0 {
            let [r, g, b, a] = p.map(u64::from);
            lum += (30 * r + 59 * g + 11 * b) * a;
            solid += a;
            clear += usize::from(a < 128);
        }
        if solid == 0 {
            return Err(b"its logo is empty");
        }
        let light = lum < solid * 100 * 89 && clear * 5 > LOGO * LOGO;
        let w = Writer::start(SIDE, 90, file).ok_or(BIG)?;
        self.stage = Stage::Paint { light, w };
        Ok(())
    }
}

/// `a` toward `b` by `t` of 256.
fn mix(a: [i32; 3], b: [i32; 3], t: i32) -> [i32; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t / 256)
}

/// Whether (`x`, `y`) lies in the tile's rounded square.
fn inside(x: i32, y: i32) -> bool {
    let t = TILE as i32;
    if x < 0 || y < 0 || x >= t || y >= t {
        return false;
    }
    // (twice the distances, from pixels' middles)
    let q = |v: i32| (2 * v + 1 - t).abs() - (t - 2 * CORNER);
    let (qx, qy) = (q(x), q(y));
    !(qx > 0 && qy > 0 && qx * qx + qy * qy > 4 * CORNER * CORNER)
}

/// The sleeve's pixel (`x`, `y`): black glass, the tile with its rim lit at
/// the top, the logo in it, a sheen across the upper left.
fn pixel(logo: &[u8], light: bool, x: usize, y: usize) -> (u8, u8, u8) {
    let n = SIDE as i32;
    let (xi, yi) = (x as i32, y as i32);
    let mut c = mix([26, 28, 33], [5, 5, 8], yi * 256 / n);
    let (tx, ty) = (xi - TILE_X as i32, yi - TILE_Y as i32);
    if inside(tx, ty) {
        let down = ty * 256 / TILE as i32;
        let ground = if light {
            [237, 240, 245]
        } else {
            mix([41, 43, 51], [15, 15, 20], down)
        };
        let at = |v: i32| usize::try_from(v - PAD as i32).ok().filter(|&v| v < LOGO);
        c = match (at(tx), at(ty)) {
            (Some(a), Some(b)) => {
                let k = 4 * (b * LOGO + a);
                let p = &logo[k..k + 4];
                let solid = i32::from(p[3]);
                mix(
                    ground,
                    [p[0], p[1], p[2]].map(i32::from),
                    solid + solid / 128,
                )
            }
            _ => ground,
        };
        let rim = [(-1, 0), (1, 0), (0, -1), (0, 1)]
            .iter()
            .any(|(dx, dy)| !inside(tx + dx, ty + dy));
        if rim {
            c = mix(c, [255; 3], if 2 * ty < TILE as i32 { 77 } else { 31 });
        }
    }
    if 100 * yi < 55 * n - 30 * xi {
        c = mix(c, [255; 3], 20);
    }
    let [r, g, b] = c.map(|v| v.clamp(0, 255) as u8);
    (r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// A PNG of `w` by `h`, its raw rows from `row`, each with another
    /// filter; `more`: its other chunks; its data in pieces of `piece`.
    fn png(
        (w, h): (usize, usize),
        (color, depth): (u8, u8),
        more: &[(&[u8; 4], Vec<u8>)],
        piece: usize,
        row: &dyn Fn(usize) -> Vec<u8>,
    ) -> Vec<u8> {
        let channels = [1, 0, 3, 1, 2, 0, 4][usize::from(color)];
        let back = (channels * usize::from(depth)).div_ceil(8);
        let mut raw = Vec::new();
        let mut above: Vec<u8> = Vec::new();
        for y in 0..h {
            let r = row(y);
            above.resize(r.len(), 0);
            let filter = (y % 5) as u8;
            raw.push(filter);
            for i in 0..r.len() {
                let left = if i >= back { r[i - back] } else { 0 };
                let corner = if i >= back { above[i - back] } else { 0 };
                let guess = match filter {
                    0 => 0,
                    1 => left,
                    2 => above[i],
                    3 => ((u16::from(left) + u16::from(above[i])) / 2) as u8,
                    _ => paeth(left, above[i], corner),
                };
                raw.push(r[i].wrapping_sub(guess));
            }
            above = r;
        }
        let mut f = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8; 4], body: &[u8]| {
            f.extend((body.len() as u32).to_be_bytes());
            f.extend(kind);
            f.extend(body);
            f.extend([0; 4]); // (the reader looks at no CRC)
        };
        let mut head = Vec::new();
        head.extend((w as u32).to_be_bytes());
        head.extend((h as u32).to_be_bytes());
        head.extend([depth, color, 0, 0, 0]);
        chunk(b"IHDR", &head);
        for (k, b) in more {
            chunk(k, b);
        }
        for p in rp_inflate::pack::zlib(&raw).chunks(piece) {
            chunk(b"IDAT", p);
        }
        chunk(b"IEND", &[]);
        f
    }

    /// R1146: the sleeve laid out for the card is the one drawn, within its
    /// 16 bits; the widget's is its average; and the card knows it by the
    /// name Music gives it.
    #[test]
    fn a_sleeve_laid_out_is_the_one_drawn_and_shrinks_to_its_average() {
        let row = |y: usize| -> Vec<u8> {
            (0..200)
                .flat_map(|x| [(x + 20) as u8, (y + 30) as u8, 200])
                .collect()
        };
        let f = png((200, 200), (2, 8), &[], 4000, &row);
        let mut file = f.clone();
        file.resize(FILE, 0);
        let mut words = std::vec![0u32; ROOM.div_ceil(4)];
        let room = rp_hal_mem::words_as_bytes_mut(&mut words);
        let mut m = std::boxed::Box::new(Maker::new());
        let mut laid = std::vec![0u8; LAID];
        assert!(!m.lay(room, 0, 8, &mut laid), "nothing made yet");
        while m.step(&mut file, f.len(), room).is_none() {}
        for y in (0..SIDE).step_by(8) {
            assert!(m.lay(room, y, 8, &mut laid));
        }
        let logo = parts(room).unwrap().logo;
        for (k, p) in laid.as_chunks::<2>().0.iter().enumerate() {
            let c = i32::from(u16::from_le_bytes(*p));
            let (r, g, b) = pixel(logo, false, k % SIDE, k / SIDE);
            // (up to 6 of dither, 7 cut off, 31 steps spread over 255)
            let near = |v: i32, top: i32, is: u8| (v * 255 / top - i32::from(is)).abs() <= 13;
            assert!(
                near(c >> 11, 31, r) && near(c >> 5 & 63, 63, g) && near(c & 31, 31, b),
                "{k}: {c:04x} for {:?}",
                (r, g, b)
            );
        }
        let mut out = std::vec![0u8; SHOWN_BYTES];
        assert!(shrink(&laid, &mut out));
        for (k, p) in out.as_chunks::<4>().0.iter().enumerate() {
            // the textbook's average, in floating point
            let (x, y) = ((k % SHOWN) as f64 * 2.2, (k / SHOWN) as f64 * 2.2);
            let mut sum = 0.0;
            for sy in y as usize..((y + 2.2).ceil() as usize).min(SIDE) {
                for sx in x as usize..((x + 2.2).ceil() as usize).min(SIDE) {
                    let on = |v: f64, s: usize| (v + 2.2).min(s as f64 + 1.0) - v.max(s as f64);
                    let at = 2 * (sy * SIDE + sx);
                    let c = u16::from_le_bytes([laid[at], laid[at + 1]]);
                    sum += f64::from(c >> 5 & 63) / 63.0 * 255.0 * on(x, sx) * on(y, sy);
                }
            }
            assert!((sum / 4.84 - f64::from(p[1])).abs() < 1.0, "{k}");
            assert_eq!(p[3], 255);
        }
        assert!(!shrink(&laid[1..], &mut out));
        assert_eq!(
            kept_as(b"ab-1"),
            crate::coverart::key_named(b"00c1f79a49d31121")
        );
    }

    #[test]
    fn the_logos_address_is_the_directorys_and_never_the_home_networks() {
        let mut out = [0u8; 240];
        let id = b"9617a958-0601-11e8-ae97-52543be04c81";
        let n = entry(id, 1, &mut out);
        assert_eq!(
            &out[..n],
            b"http://de2.api.radio-browser.info/json/stations/byuuid/9617a958-0601-11e8-ae97-52543be04c81"
        );
        for id in [&b"ab"[..], b"", b"9617a958-0601-11e8-ae97-52543be04c8/"] {
            assert_eq!(entry(id, 0, &mut out), 0);
        }
        let mut of = |v: &str| {
            let a = std::format!("[{{\"name\":\"x\",\"favicon\":\"{v}\",\"tags\":\"\"}}]");
            let n = address(a.as_bytes(), &mut out);
            std::string::String::from_utf8(out[..n].to_vec()).unwrap()
        };
        assert_eq!(of(r"https:\/\/a.example\/l.png"), "https://a.example/l.png");
        for good in ["http://8.8.8.8/a.png", "https://b.example:8443/i?x=1"] {
            assert_eq!(of(good), good);
        }
        for bad in [
            "",
            "null",
            "ftp://a.example/l.png",
            "data:image/png;base64,AAAA",
            "http://localhost/a",
            "http://router/a",
            "http://nas.local/a",
            "http://nas.LAN./a",
            "http://192.168.1.1/a",
            "http://10.0.0.2:80/a",
            "http://172.20.1.1/a",
            "http://127.0.0.1/a",
            "http://169.254.1.1/a",
            "http://100.100.1.1/a",
            "http://0.0.0.0/a",
            "http://2130706433/a",
            "http://127.1/a",
            "http://0x7f.0.0.0x1/a",
            "http://[::1]/a",
            "http://a.example@192.168.1.1/a",
            "http://a.example/a b",
            r"http://a.example/\u002e",
        ] {
            assert_eq!(of(bad), "", "{bad}");
        }
        assert_eq!(
            of(&std::format!("http://a.example/{}", "a".repeat(240))),
            ""
        );
        // cut off within it
        assert_eq!(address(b"\"favicon\":\"http://a.example/l", &mut out), 0);
        std::println!("the maker: {} bytes", size_of::<Maker>());
    }

    struct Made {
        jpeg: Vec<u8>,
        logo: Vec<[u8; 4]>,
        steps: usize,
    }

    fn make(f: &[u8]) -> Result<Made, Why> {
        let mut file = f.to_vec();
        file.resize(FILE.max(f.len()), 0);
        let mut words = std::vec![0u32; ROOM.div_ceil(4)];
        let room = rp_hal_mem::words_as_bytes_mut(&mut words);
        let mut m = std::boxed::Box::new(Maker::new());
        for steps in 1..5_000 {
            match m.step(&mut file, f.len(), room) {
                None => {}
                Some(Err(why)) => return Err(why),
                Some(Ok(n)) => {
                    let logo = parts(room).unwrap().logo.as_chunks::<4>().0.to_vec();
                    file.truncate(n);
                    return Ok(Made {
                        jpeg: file,
                        logo,
                        steps,
                    });
                }
            }
        }
        panic!("never done");
    }

    /// The textbook's average, in fractions, of the pixels `px`.
    fn average((w, h): (usize, usize), px: &dyn Fn(usize, usize) -> [u8; 4]) -> Vec<[f64; 4]> {
        let (n, big) = (LOGO as f64, w.max(h).max(LOGO) as f64);
        let (ox, oy) = ((big - w as f64) / 2.0, (big - h as f64) / 2.0);
        let mut out = Vec::new();
        for ty in 0..LOGO {
            for tx in 0..LOGO {
                let s = big / n;
                let (x0, y0) = (tx as f64 * s - ox, ty as f64 * s - oy);
                let mut sum = [0.0; 4];
                for y in (y0.floor().max(0.0) as usize)..((y0 + s).ceil().max(0.0) as usize).min(h)
                {
                    let hy = ((y0 + s).min(y as f64 + 1.0) - y0.max(y as f64)).max(0.0);
                    for x in
                        (x0.floor().max(0.0) as usize)..((x0 + s).ceil().max(0.0) as usize).min(w)
                    {
                        let wx = ((x0 + s).min(x as f64 + 1.0) - x0.max(x as f64)).max(0.0);
                        let p = px(x, y).map(f64::from);
                        for k in 0..3 {
                            sum[k] += p[k] * p[3] * wx * hy;
                        }
                        sum[3] += p[3] * wx * hy;
                    }
                }
                let a = sum[3];
                let c = |v: f64| if a > 0.0 { v / a } else { 0.0 };
                out.push([c(sum[0]), c(sum[1]), c(sum[2]), a / (s * s)]);
            }
        }
        out
    }

    /// Every kind of PNG, small ones and ones many times the window: each
    /// pixel of the logo as the textbook's average has it.
    #[test]
    fn every_kind_of_png_is_averaged_as_the_textbook_has_it() {
        let v = |x: usize, y: usize, k: usize| ((x * 7 + y * 13 + k * 61) ^ (x * y / 9)) as u8;
        type Px = std::boxed::Box<dyn Fn(usize, usize) -> [u8; 4]>;
        type Row = std::boxed::Box<dyn Fn(usize) -> Vec<u8>>;
        type Kind<'a> = (
            &'a str,
            (usize, usize),
            (u8, u8),
            Vec<(&'a [u8; 4], Vec<u8>)>,
            Row,
            Px,
        );
        let mut kinds: Vec<Kind<'_>> = Vec::new();
        for (w, h) in [(40, 33), (57, 40), (91, 91), (120, 300), (512, 512)] {
            kinds.push((
                "RGBA",
                (w, h),
                (6, 8),
                Vec::new(),
                std::boxed::Box::new(move |y| {
                    (0..w)
                        .flat_map(|x| [0, 1, 2, 3].map(|k| v(x, y, k)))
                        .collect()
                }),
                std::boxed::Box::new(move |x, y| [0, 1, 2, 3].map(|k| v(x, y, k))),
            ));
            kinds.push((
                "RGB",
                (w, h),
                (2, 8),
                Vec::new(),
                std::boxed::Box::new(move |y| {
                    (0..w).flat_map(|x| [0, 1, 2].map(|k| v(x, y, k))).collect()
                }),
                std::boxed::Box::new(move |x, y| [v(x, y, 0), v(x, y, 1), v(x, y, 2), 255]),
            ));
            kinds.push((
                "gray and alpha, 16 bits",
                (w, h),
                (4, 16),
                Vec::new(),
                std::boxed::Box::new(move |y| {
                    (0..w)
                        .flat_map(|x| [v(x, y, 0), 9, v(x, y, 1), 77])
                        .collect()
                }),
                std::boxed::Box::new(move |x, y| {
                    let g = v(x, y, 0);
                    [g, g, g, v(x, y, 1)]
                }),
            ));
            for depth in [1u8, 2, 4, 8] {
                let most = (1u16 << depth) - 1;
                let at = move |x: usize, y: usize| u16::from(v(x / 3, y / 3, 0)) & most;
                let row = move |y: usize| {
                    let mut b = std::vec![0u8; (w * usize::from(depth)).div_ceil(8)];
                    for x in 0..w {
                        let bit = x * usize::from(depth);
                        b[bit / 8] |= (at(x, y) as u8) << (8 - usize::from(depth) - bit % 8);
                    }
                    b
                };
                let pal = move |k: u16| [k as u8, (k * 3) as u8, 255 - k as u8];
                kinds.push((
                    "palette",
                    (w, h),
                    (3, depth),
                    std::vec![
                        (b"PLTE", (0..=most).flat_map(pal).collect()),
                        (b"tRNS", std::vec![0, 128]),
                    ],
                    std::boxed::Box::new(row),
                    std::boxed::Box::new(move |x, y| {
                        let k = at(x, y);
                        let [r, g, b] = pal(k);
                        [r, g, b, [0, 128, 255][usize::from(k.min(2))]]
                    }),
                ));
                kinds.push((
                    "gray, one clear",
                    (w, h),
                    (0, depth),
                    std::vec![(b"tRNS", std::vec![0, 1])],
                    std::boxed::Box::new(row),
                    std::boxed::Box::new(move |x, y| {
                        let k = at(x, y);
                        let g = (k * 255 / most) as u8;
                        [g, g, g, if k == 1 { 0 } else { 255 }]
                    }),
                ));
            }
        }
        let mut looked = 0;
        for (name, size, kind, more, row, px) in &kinds {
            let f = png(*size, *kind, more, 700, row);
            if f.len() > FILE {
                continue;
            }
            looked += 1;
            let made = make(&f)
                .unwrap_or_else(|w| panic!("{name} {size:?}: {}", std::str::from_utf8(w).unwrap()));
            for (k, (is, want)) in made.logo.iter().zip(average(*size, px)).enumerate() {
                assert!(
                    (f64::from(is[3]) - want[3]).abs() < 2.0,
                    "{name} {kind:?} {size:?} at {k}: {is:?}, not {want:?}"
                );
                // (a pixel nearly clear: its color is a rounding, and unseen)
                for c in 0..3 {
                    let off = (f64::from(is[c]) - want[c]).abs() * want[3] / 255.0;
                    assert!(
                        off < 2.0,
                        "{name} {kind:?} {size:?} at {k}: {is:?}, not {want:?}"
                    );
                }
            }
        }
        assert!(looked > 30, "only {looked} looked at");
    }

    /// A 1,024-pixel logo, 4 MB unpacked: made in the same room, no step
    /// long, and the JPEG a whole one of the sleeve's size.
    #[test]
    fn a_large_logo_takes_no_more_room_and_comes_in_short_steps() {
        let f = png((1024, 1024), (6, 8), &[], 8192, &|y| {
            (0..1024)
                .flat_map(|x| {
                    if (x / 64 + y / 64) % 2 == 0 {
                        [250, 30, 20, 255]
                    } else {
                        [0; 4]
                    }
                })
                .collect()
        });
        assert!(f.len() < FILE, "{} B", f.len());
        let made = make(&f).unwrap_or_else(|_| panic!("not made"));
        assert!(made.steps > 4 * 1024 * 1024 / STEP, "{} steps", made.steps);
        assert!(made.jpeg.starts_with(&[0xFF, 0xD8]) && made.jpeg.ends_with(&[0xFF, 0xD9]));
        assert!(rp_pim::jpeg::headers_whole(&made.jpeg));
        assert!(made.jpeg.len() < 16 * 1024, "{} B", made.jpeg.len());
    }

    /// An ICO's pictures: the largest taken, a BMP of every depth and a PNG,
    /// each as the same picture in a PNG has it; a tab's mark refused.
    #[test]
    fn an_icos_best_picture_is_read() {
        let ico = |pics: &[(u8, u16, Vec<u8>)]| {
            let mut f = std::vec![0u8, 0, 1, 0, pics.len() as u8, 0];
            let mut at = 6 + 16 * pics.len();
            for (side, bits, b) in pics {
                f.extend([*side, *side, 0, 0, 1, 0]);
                f.extend(bits.to_le_bytes());
                f.extend((b.len() as u32).to_le_bytes());
                f.extend((at as u32).to_le_bytes());
                at += b.len();
            }
            pics.iter().for_each(|p| f.extend(&p.2));
            f
        };
        let color = |k: usize| [(k * 37) as u8, (k * 91) as u8, (k * 5) as u8];
        let hidden = |x: usize, y: usize| (x + y) % 9 < 3;
        let bmp = |n: usize, bits: usize| {
            let of = |x: usize, y: usize| (x / 3 + y / 5) % (1 << bits.min(8));
            let mut b = Vec::new();
            for v in [40u32, n as u32, 2 * n as u32, 1 | (bits as u32) << 16] {
                b.extend(v.to_le_bytes());
            }
            b.extend([0; 24]);
            for k in 0..if bits <= 8 { 1usize << bits } else { 0 } {
                let [r, g, bl] = color(k);
                b.extend([bl, g, r, 0]);
            }
            for y in (0..n).rev() {
                let mut row = std::vec![0u8; (n * bits).div_ceil(32) * 4];
                for x in 0..n {
                    let k = of(x, y);
                    let [r, g, bl] = color(k);
                    match bits {
                        32 => row[4 * x..4 * x + 3].copy_from_slice(&[bl, g, r]),
                        24 => row[3 * x..3 * x + 3].copy_from_slice(&[bl, g, r]),
                        _ => row[x * bits / 8] |= (k << (8 - bits - x * bits % 8)) as u8,
                    }
                }
                b.extend(row);
            }
            for y in (0..n).rev() {
                let mut row = std::vec![0u8; n.div_ceil(32) * 4];
                (0..n)
                    .filter(|&x| hidden(x, y))
                    .for_each(|x| row[x / 8] |= 0x80 >> (x % 8));
                b.extend(row);
            }
            let p = png((n, n), (6, 8), &[], 900, &move |y| {
                (0..n)
                    .flat_map(|x| {
                        let [r, g, b] = color(of(x, y));
                        [r, g, b, if hidden(x, y) { 0 } else { 255 }]
                    })
                    .collect()
            });
            (b, p)
        };
        let logo = |f: &[u8]| {
            make(f)
                .unwrap_or_else(|w| panic!("{}", std::str::from_utf8(w).unwrap()))
                .logo
        };
        for bits in [1, 4, 8, 24, 32] {
            for n in [48, 128] {
                let ((b, p), small) = (bmp(n, bits), bmp(16, bits).0);
                let f = ico(&[(16, bits as u16, small), (n as u8, bits as u16, b)]);
                let want = logo(&p);
                assert_eq!(logo(&f), want, "{bits} bits, {n}");
                assert_eq!(logo(&ico(&[(n as u8, 32, p)])), want, "a PNG in it");
            }
        }
        // 32 bits with its own alpha: that says what is clear
        let (mut b, _) = bmp(48, 32);
        for k in 0..48 * 48 {
            b[40 + 4 * k + 3] = 128;
        }
        b.truncate(40 + 48 * 48 * 4);
        let l = logo(&ico(&[(48, 32, b)]));
        assert_eq!(l[LOGO / 2 * LOGO + LOGO / 2][3], 128);
        assert_eq!(l[0][3], 0, "in the middle, at its own size");
        assert_eq!(make(&ico(&[(16, 8, bmp(16, 8).0)])).err(), Some(TINY));
        // damaged: no panic
        let whole = ico(&[(48, 8, bmp(48, 8).0)]);
        for at in 0..whole.len().min(1200) {
            let mut b = whole.clone();
            b[at] ^= 0xFF;
            let _ = make(&b);
            assert!(make(&whole[..at]).is_err());
        }
    }

    /// Cut short anywhere, with any one byte turned, or not a picture: no
    /// panic, and a cut one is never called whole.
    #[test]
    fn a_damaged_logo_is_none() {
        let f = png((90, 70), (6, 8), &[], 500, &|y| {
            (0..90 * 4).map(|x| (x * y % 251) as u8).collect()
        });
        assert!(make(&f).is_ok());
        for n in (0..f.len() - 40).step_by(37) {
            assert!(make(&f[..n]).is_err(), "cut at {n}");
        }
        for at in (0..f.len()).step_by(11) {
            let mut b = f.clone();
            b[at] ^= 0x5A;
            let _ = make(&b);
        }
        for b in [
            &b""[..],
            b"<svg>",
            b"GIF89a",
            &[0, 0, 1, 0],
            &[0xFF, 0xD8, 0xFF],
        ] {
            assert!(make(b).is_err());
        }
    }
}
