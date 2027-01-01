//! Drawing's things and the pixels themselves (GDI).
//!
//! Rule 0. Windows CE's draws every pixel through one general engine with a
//! function for each way a source, a pattern and what is there may be put
//! together. Here a copy between two 16-bit pictures, which is nearly all a
//! game does, is a row's `memcpy`, a fill is a row's fill, and only the
//! rest goes a pixel at a time, through the one formula that is every
//! `ROP3` at once.

use alloc::vec::Vec;

use crate::windows::Rect;

/// Handles for things that come and go, as many as there is memory for. A
/// handle says its place and its age, so one given back is caught.
#[derive(Debug)]
pub struct Pool<T> {
    all: Vec<(u8, Option<T>)>,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// What every handle of a pool's has in it: none is an address's.
const TAG: u32 = 0xCD00_0000;

impl<T> Pool<T> {
    /// None.
    #[must_use]
    pub const fn new() -> Self {
        Self { all: Vec::new() }
    }

    /// A handle for `t`.
    pub fn open(&mut self, t: T) -> u32 {
        let at = self.all.iter().position(|p| p.1.is_none());
        let at = at.unwrap_or_else(|| {
            self.all.push((0, None));
            self.all.len() - 1
        });
        self.all[at].1 = Some(t);
        TAG | u32::from(self.all[at].0) << 16 | (at as u32 + 1) << 2
    }

    fn place(&self, h: u32) -> Option<usize> {
        let at = ((h & 0xFFFF) >> 2).checked_sub(1)? as usize;
        let age = self.all.get(at)?.0;
        (h & 0xFFFF_0003 == TAG | u32::from(age) << 16).then_some(at)
    }

    /// The thing of `h`.
    #[must_use]
    pub fn get(&self, h: u32) -> Option<&T> {
        self.all[self.place(h)?].1.as_ref()
    }

    /// The same, to change.
    pub fn get_mut(&mut self, h: u32) -> Option<&mut T> {
        let at = self.place(h)?;
        self.all[at].1.as_mut()
    }

    /// `h` given back.
    pub fn close(&mut self, h: u32) -> Option<T> {
        let at = self.place(h)?;
        let p = &mut self.all[at];
        p.0 = p.0.wrapping_add(1);
        p.1.take()
    }
}

/// A picture in the program's memory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    /// Its first row's place (the top one, or the bottom one).
    pub at: u32,
    /// How wide.
    pub w: i32,
    /// How high.
    pub h: i32,
    /// Bytes a row.
    pub pitch: u32,
    /// Bits a pixel: 1, 2, 4, 8, 16, 24 or 32.
    pub bits: u8,
    /// Its rows lie bottom first.
    pub up: bool,
    /// 16 bits are 5-5-5, not 5-6-5.
    pub five: bool,
    /// Its colors, for 8 bits and fewer, as 5-6-5.
    pub colors: Vec<u16>,
    /// The memory is ours, and goes with it.
    pub ours: bool,
}

impl Picture {
    /// Bytes a row of `w` pixels takes, in whole words.
    #[must_use]
    pub const fn pitch_of(w: i32, bits: u8) -> u32 {
        (w.unsigned_abs() * bits as u32).div_ceil(32) * 4
    }

    /// Where row `y` from the top lies.
    #[must_use]
    pub const fn row(&self, y: i32) -> u32 {
        let y = if self.up { self.h - 1 - y } else { y };
        self.at + y.unsigned_abs() * self.pitch
    }

    /// Its size.
    #[must_use]
    pub const fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }

    /// Pixels `x` on of a row's bytes, as 5-6-5, into `to`.
    pub fn unpack(&self, row: &[u8], x: usize, to: &mut [u16]) {
        let of = |i: usize| self.colors.get(i).copied().unwrap_or(0);
        match self.bits {
            16 if self.five => {
                for (t, p) in to.iter_mut().zip(row[2 * x..].as_chunks::<2>().0) {
                    let p = u16::from_le_bytes([p[0], p[1]]);
                    *t = (p & 0x7FE0) << 1 | p & 0x1F;
                }
            }
            16 => {
                for (t, p) in to.iter_mut().zip(row[2 * x..].as_chunks::<2>().0) {
                    *t = u16::from_le_bytes([p[0], p[1]]);
                }
            }
            24 | 32 => {
                let n = usize::from(self.bits / 8);
                for (t, p) in to.iter_mut().zip(row[n * x..].chunks_exact(n)) {
                    *t = pack(p[2], p[1], p[0]);
                }
            }
            bits => {
                let bits = usize::from(bits);
                for (k, t) in to.iter_mut().enumerate() {
                    let at = (x + k) * bits;
                    let shift = 8 - bits - at % 8;
                    *t = of(usize::from(row[at / 8] >> shift) & ((1 << bits) - 1));
                }
            }
        }
    }

    /// 5-6-5 pixels into a row's bytes from `x` on.
    pub fn pack(&self, row: &mut [u8], x: usize, from: &[u16]) {
        match self.bits {
            16 => {
                for (p, &c) in row[2 * x..].as_chunks_mut::<2>().0.iter_mut().zip(from) {
                    let c = if self.five {
                        (c >> 1) & 0x7FE0 | c & 0x1F
                    } else {
                        c
                    };
                    p.copy_from_slice(&c.to_le_bytes());
                }
            }
            24 | 32 => {
                let n = usize::from(self.bits / 8);
                for (p, &c) in row[n * x..].chunks_exact_mut(n).zip(from) {
                    let [r, g, b] = apart(c);
                    p.fill(0);
                    p[..3].copy_from_slice(&[b, g, r]);
                }
            }
            bits => {
                let bits = usize::from(bits);
                for (k, &c) in from.iter().enumerate() {
                    let at = (x + k) * bits;
                    let shift = 8 - bits - at % 8;
                    let mask = ((1u16 << bits) - 1) as u8;
                    let p = &mut row[at / 8];
                    *p = *p & !(mask << shift) | (self.nearest(c) & mask) << shift;
                }
            }
        }
    }

    /// The color of its own nearest to `c`.
    fn nearest(&self, c: u16) -> u8 {
        let a = apart(c);
        let far = |k: &u16| -> u32 {
            apart(*k)
                .iter()
                .zip(a)
                .map(|(x, y)| u32::from(x.abs_diff(y)).pow(2))
                .sum()
        };
        let best = self.colors.iter().enumerate().min_by_key(|(_, k)| far(k));
        best.map_or(0, |(k, _)| k as u8)
    }
}

/// Red, green and blue as 5-6-5.
#[must_use]
pub const fn pack(r: u8, g: u8, b: u8) -> u16 {
    (r as u16 & 0xF8) << 8 | (g as u16 & 0xFC) << 3 | b as u16 >> 3
}

/// 5-6-5's red, green and blue.
#[must_use]
pub const fn apart(c: u16) -> [u8; 3] {
    let (r, g, b) = (c >> 11, c >> 5 & 0x3F, c & 0x1F);
    [
        (r << 3 | r >> 2) as u8,
        (g << 2 | g >> 4) as u8,
        (b << 3 | b >> 2) as u8,
    ]
}

/// A `COLORREF` (red lowest) as 5-6-5.
#[must_use]
pub const fn color(c: u32) -> u16 {
    pack(c as u8, (c >> 8) as u8, (c >> 16) as u8)
}

/// 5-6-5 as a `COLORREF`.
#[must_use]
pub const fn color_ref(c: u16) -> u32 {
    let [r, g, b] = apart(c);
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

/// `SRCCOPY`'s, `PATCOPY`'s and the plainest ways' bytes.
pub const COPY: u8 = 0xCC;
/// The pattern alone.
pub const PATTERN: u8 = 0xF0;

/// Every way there is of putting a pattern, a source and what is there
/// together: bit `4p + 2s + d` of `way` is the answer for those three bits.
#[must_use]
pub const fn mix(way: u8, p: u16, s: u16, d: u16) -> u16 {
    let mut all = 0;
    let mut k = 0;
    while k < 8 {
        if way & 1 << k != 0 {
            let p = if k & 4 != 0 { p } else { !p };
            let s = if k & 2 != 0 { s } else { !s };
            let d = if k & 1 != 0 { d } else { !d };
            all |= p & s & d;
        }
        k += 1;
    }
    all
}

/// Whether `way` looks at the source.
#[must_use]
pub const fn needs_source(way: u8) -> bool {
    (way >> 2 ^ way) & 0x33 != 0
}

/// What a device context draws on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    /// A window's inside (0: the whole screen).
    Window(u32),
    /// All of a window, its edge too.
    Frame(u32),
    /// A bitmap, by its handle; 0: none chosen yet.
    Memory(u32),
}

/// A device context.
#[derive(Clone, Copy, Debug)]
pub struct Dc {
    /// What it draws on.
    pub on: On,
    /// Its brush, pen and font, by their handles.
    pub brush: u32,
    /// Its pen.
    pub pen: u32,
    /// Its font.
    pub font: u32,
    /// Text's color.
    pub ink: u32,
    /// What is behind text.
    pub paper: u32,
    /// Behind text is left as it is.
    pub clear: bool,
    /// `SetTextAlign`.
    pub align: u32,
    /// `SetROP2`.
    pub rop2: u32,
    /// Where the pen is.
    pub at: (i32, i32),
    /// Its zero, moved.
    pub zero: (i32, i32),
    /// Only here, if there is one, in its own numbers.
    pub clip: Option<Rect>,
    /// Nor past the part to be painted, in its window's numbers: a program
    /// that draws all of itself then draws over nothing it isn't asked for
    /// (Pocket Heretic's Launch was gone once a list over it closed).
    pub within: Option<Rect>,
    /// And not here (`ExcludeClipRect`); an empty one is none.
    pub holes: [Rect; HOLES],
}

/// As many places as may be left out at a time.
pub const HOLES: usize = 8;

/// A font as the program asked for it (`LOGFONT`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Font {
    /// Its height, as asked.
    pub height: i32,
    /// 400 is plain, 700 bold.
    pub weight: i32,
    /// Slanted, underlined.
    pub slant: bool,
    /// Underlined.
    pub under: bool,
}

/// What a handle of drawing's stands for.
#[derive(Clone, Debug)]
pub enum Object {
    /// A device context.
    Dc(Dc),
    /// A brush: a color, or none.
    Brush(Option<u32>),
    /// A pen: a color and how thick, or none.
    Pen(Option<(u32, i32)>),
    /// A font.
    Font(Font),
    /// A bitmap.
    Bitmap(Picture),
    /// A region: one rectangle.
    Region(Rect),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_putting_pixels_together_is_the_one_formula() {
        let (p, s, d) = (0b1111_0000_1010_0101, 0b1100_1100_0110_1001, 0x5A3C);
        for (way, want) in [
            (0xCC, s),
            (0xF0, p),
            (0x88, s & d),
            (0xEE, s | d),
            (0x66, s ^ d),
            (0x5A, p ^ d),
            (0x55, !d),
            (0x00, 0),
            (0xFF, 0xFFFF),
            (0x33, !s),
            (0xC0, p & s),
        ] {
            assert_eq!(mix(way, p, s, d), want, "{way:#x}");
        }
        assert!(needs_source(0x88) && !needs_source(0xF0) && !needs_source(0x55));
    }

    #[test]
    fn a_picture_s_pixels_come_out_as_they_went_in() {
        let from = [0xF800, 0x07E0, 0x001F, 0xFFFF, 0x0000];
        for (bits, five) in [
            (1, false),
            (4, false),
            (8, false),
            (16, true),
            (16, false),
            (24, false),
            (32, false),
        ] {
            let p = Picture {
                w: 7,
                h: 1,
                bits,
                five,
                colors: if bits == 1 {
                    vec![0, 0xFFFF]
                } else {
                    from.to_vec()
                },
                ..Picture::default()
            };
            let mut row = vec![0; Picture::pitch_of(7, bits) as usize];
            let put = if bits == 1 {
                [0xFFFF, 0, 0xFFFF, 0xFFFF, 0]
            } else {
                from
            };
            p.pack(&mut row, 1, &put);
            let mut got = [1; 5];
            p.unpack(&row, 1, &mut got);
            let same = |a: u16, b: u16| if five { (a ^ b) & !0x20 == 0 } else { a == b };
            assert!(
                got.iter().zip(put).all(|(&a, b)| same(a, b)),
                "{bits} {got:x?}"
            );
        }
    }

    #[test]
    fn a_handle_given_back_is_no_longer_one() {
        let mut p = Pool::new();
        let a = p.open(1);
        assert_eq!(p.close(a), Some(1));
        let b = p.open(2);
        assert_ne!(a, b);
        assert_eq!((p.get(a), p.get(b)), (None, Some(&2)));
        assert_eq!(p.get(0), None);
    }
}
