//! A film's pictures by whichever parser its kind asks for (ADR-0042
//! amendments A, B5): MPEG-4's, MPEG-1 and MPEG-2's, or Windows Media Video 7
//! and 8 and Microsoft's MPEG-4's. Those hand on the same macroblocks, which
//! the 2700G draws. Windows Media Video 9's pictures are made here, by the CPU
//! (B6), and handed on in rows.

use rp_drv_mved::unit::{Fault, Fed};
use rp_mpeg4::{Error, Kind, Refused, Report};
use rp_wmv9::paint::{self, Canvas, room};

use crate::{
    clip::Coding,
    draw::{Frames, Painter, Rows, drawn, picture},
};

/// The parsers, one in use: MPEG-4's 60 KB, MPEG-2's 2, Microsoft's 6 and Motion
/// JPEG's 13.
pub struct Decoder {
    four: rp_mpeg4::Decoder,
    two: rp_mpeg2::Decoder,
    ms: rp_msmpeg4::Decoder,
    jpeg: rp_mjpeg::Decoder,
    nine: rp_wmv9::Decoder,
    canvas: Canvas,
    /// A picture used what can't be drawn: the next [`Self::find`] says so.
    refused: Option<Refused>,
    which: Which,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Four,
    Two,
    Microsoft,
    Jpeg,
    Nine,
}

/// A picture found in the stream.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    /// Its kind.
    pub kind: Kind,
    /// False: a placeholder, the picture before it shown again.
    pub coded: bool,
    /// Nothing is built on it, though it is no B picture (Flash's).
    pub spare: bool,
    head: Head,
}

#[derive(Clone, Copy, Debug)]
enum Head {
    Four(rp_mpeg4::Vop),
    Two(rp_mpeg2::Picture),
    Microsoft(rp_msmpeg4::Picture),
    Jpeg(rp_mjpeg::Picture),
    Nine,
}

/// What the stream says of its pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
    /// Macroblocks across and down.
    pub blocks: (usize, usize),
    /// A pixel's width and height as a ratio.
    pub pixel: (u8, u8),
}

/// MPEG-1's pixel heights for a width of 1, in ten-thousandths, by code.
const HEIGHTS: [u16; 15] = [
    0, 10_000, 6_735, 7_031, 7_615, 8_055, 8_437, 8_935, 9_157, 9_815, 10_255, 10_695, 10_950,
    11_575, 12_015,
];

/// A pixel's shape from MPEG-2's code for the picture's, or MPEG-1's own.
#[cfg_attr(target_os = "none", optimize(size))]
fn pixel(s: &rp_mpeg2::Sequence) -> (u8, u8) {
    if !s.mpeg2 {
        return match HEIGHTS.get(usize::from(s.aspect)) {
            // (at most 240)
            Some(&h) if s.aspect > 1 => (200, (u32::from(h) / 50) as u8),
            _ => (1, 1),
        };
    }
    let (across, down) = match s.aspect {
        2 => (4, 3),
        3 => (16, 9),
        4 => (221, 100),
        _ => return (1, 1),
    };
    let (w, h) = (across * u32::from(s.height), down * u32::from(s.width));
    let (mut a, mut b) = (w, h);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let (mut w, mut h) = (w / a.max(1), h / a.max(1));
    while w.max(h) > 255 {
        (w, h) = (w.div_ceil(2), h.div_ceil(2));
    }
    (w.max(1) as u8, h.max(1) as u8)
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Nothing seen yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            four: rp_mpeg4::Decoder::new(),
            two: rp_mpeg2::Decoder::new(),
            ms: rp_msmpeg4::Decoder::new(),
            jpeg: rp_mjpeg::Decoder::new(),
            nine: rp_wmv9::Decoder::new(rp_wmv9::Stream::NONE),
            canvas: Canvas::new(),
            refused: None,
            which: Which::Four,
        }
    }

    /// [`Self::new`] made straight into `slot`.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Decoder {
            four: @with rp_mpeg4::Decoder::new_in,
            two: @with rp_mpeg2::Decoder::new_in,
            ms: @with rp_msmpeg4::Decoder::new_in,
            jpeg: @with rp_mjpeg::Decoder::new_in,
            nine: @with rp_wmv9::Decoder::new_in,
            canvas: @with Canvas::new_in,
            refused: None,
            which: Which::Four,
        })
    }

    /// As [`Self::new`], in place.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn clear(&mut self) {
        self.four.clear();
        self.two.clear();
    }

    /// Ready for a film of `coding`, its description in `setup` and its
    /// `size` for a coding that has none of its own.
    ///
    /// # Errors
    /// It uses what can't be drawn.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn begin(&mut self, coding: Coding, size: (u16, u16), setup: &[u8]) -> Result<(), Error> {
        self.refused = None;
        self.which = match coding {
            Coding::Mpeg2 => Which::Two,
            Coding::Microsoft(version) => {
                self.which = Which::Microsoft;
                return self.ms.begin(version, size, setup);
            }
            Coding::Nine => {
                self.which = Which::Nine;
                let stream = rp_wmv9::Stream::open(size.0, size.1, setup)?;
                let (cols, rows) = stream.size();
                room(cols, rows).ok_or(Error::Refused(Refused::Size))?;
                self.nine.begin(stream);
                return Ok(());
            }
            Coding::Jpeg => {
                self.which = Which::Jpeg;
                return self.jpeg.begin(size);
            }
            Coding::Short(short) => {
                self.which = Which::Four;
                return self.four.short(short, size);
            }
            _ => Which::Four,
        };
        self.find(setup, &mut 0).map(|_| ())
    }

    /// The next picture in `data` from byte `*from` on; `*from` moves so
    /// that a second call finds the one after it. `None`: no more.
    ///
    /// # Errors
    /// A header that makes no sense, or a tool refused by name.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn find(&mut self, data: &[u8], from: &mut usize) -> Result<Option<Found>, Error> {
        if let Some(what) = self.refused.take() {
            return Err(Error::Refused(what));
        }
        if matches!(self.which, Which::Microsoft | Which::Jpeg | Which::Nine) {
            // (a file's frame is one picture)
            if *from > 0 || data.is_empty() {
                return Ok(None);
            }
            *from = data.len();
            if self.which == Which::Nine {
                return Ok(Some(Found {
                    kind: self.nine.stream().kind(data),
                    coded: data.len() > 1,
                    spare: false,
                    head: Head::Nine,
                }));
            }
            if self.which == Which::Jpeg {
                return self.jpeg.find(data).map(|p| {
                    Some(Found {
                        kind: Kind::I,
                        coded: true,
                        spare: false,
                        head: Head::Jpeg(p),
                    })
                });
            }
            return self.ms.find(data).map(|p| {
                Some(Found {
                    kind: p.kind,
                    coded: p.coded,
                    spare: false,
                    head: Head::Microsoft(p),
                })
            });
        }
        Ok(if self.which == Which::Two {
            self.two.find(data, from)?.map(|p| Found {
                kind: p.kind,
                coded: true,
                spare: false,
                head: Head::Two(p),
            })
        } else {
            self.four.find(data, from)?.map(|v| Found {
                kind: v.kind,
                coded: v.coded,
                spare: v.spare,
                head: Head::Four(v),
            })
        })
    }

    /// Whether `data`'s first picture is a key one: read off its header.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn is_key(&self, data: &[u8]) -> bool {
        if self.which == Which::Microsoft {
            return self.ms.find(data).is_ok_and(|p| p.kind == Kind::I);
        }
        if self.which == Which::Nine {
            return self.nine.stream().kind(data) == Kind::I;
        }
        if self.which == Which::Jpeg {
            return !data.is_empty();
        }
        if self.which == Which::Four
            && let Some(key) = self.four.plain_key(data)
        {
            return key;
        }
        let mpeg2 = self.which == Which::Two;
        let code = if mpeg2 { 0x00 } else { 0xB6 };
        data.windows(6)
            .find(|w| w[..4] == [0, 0, 1, code])
            .is_some_and(|w| {
                if mpeg2 {
                    w[5] >> 3 & 7 == 1
                } else {
                    w[4] >> 6 == 0
                }
            })
    }

    /// The stream's pictures, once its description was read.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn shape(&self) -> Option<Shape> {
        let own = match self.which {
            Which::Microsoft => self.ms.size(),
            Which::Jpeg => Some(self.jpeg.size()),
            Which::Nine => Some((self.nine.stream().width, self.nine.stream().height)),
            _ => None,
        };
        if own.is_some() {
            return own.map(|(width, height)| Shape {
                width,
                height,
                blocks: (
                    usize::from(width).div_ceil(16),
                    usize::from(height).div_ceil(16),
                ),
                pixel: (1, 1),
            });
        }
        if self.which == Which::Two {
            self.two.sequence().map(|s| Shape {
                width: s.width,
                height: s.height,
                blocks: s.size(),
                pixel: pixel(s),
            })
        } else {
            self.four.vol().map(|v| Shape {
                width: v.width,
                height: v.height,
                blocks: v.size(),
                pixel: v.pixel,
            })
        }
    }

    /// Whether every picture is made here, none by the chip.
    #[must_use]
    pub const fn makes_all(&self) -> bool {
        matches!(self.which, Which::Nine)
    }

    /// Bytes [`Self::picture`] needs of its caller for this film: none for
    /// one the chip draws.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn work(&self) -> usize {
        let (cols, rows) = self.nine.stream().size();
        match self.which {
            Which::Nine => room(cols, rows).unwrap_or(0),
            Which::Microsoft => self.ms.room(),
            Which::Jpeg => self.jpeg.room(),
            _ => 0,
        }
    }

    /// The memory a picture of this film is made with, `work` its own part of
    /// what the player was lent: each part's address and bytes, the busiest
    /// first, for a shell that has nearer memory for some of it. Nothing for
    /// a film the chip draws.
    #[must_use]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn busiest(&self, work: &[u8]) -> [(usize, usize); 3] {
        fn of<T>(part: &T) -> (usize, usize) {
            (core::ptr::from_ref(part).addr(), size_of::<T>())
        }
        if !matches!(self.which, Which::Nine) {
            return [(0, 0); 3];
        }
        let (cols, rows) = self.nine.stream().size();
        let band = work.get(rp_wmv9::paint::band(cols, rows)).unwrap_or(&[]);
        [
            (band.as_ptr().addr(), band.len()),
            of(&self.nine),
            of(&self.canvas),
        ]
    }

    /// `found` parsed out of the `data` it was found in, to `painter`;
    /// `work`: [`Self::work`]'s bytes, as the picture before left them.
    ///
    /// # Errors
    /// As [`drawn`]'s.
    pub fn picture<P: Painter>(
        &mut self,
        painter: &mut P,
        data: &[u8],
        found: &Found,
        frames: &Frames,
        vram_len: usize,
        work: &mut [u8],
    ) -> Result<(Report, Fed), Fault> {
        match &found.head {
            Head::Four(v) => picture(&mut self.four, painter, data, v, frames, vram_len),
            Head::Two(p) => drawn(painter, false, frames, vram_len, |to| {
                self.two.picture(data, p, to)
            }),
            Head::Microsoft(p) if self.ms.draws(p) => {
                let mut rows = Rows {
                    painter,
                    frames,
                    fault: None,
                };
                match self.ms.draw(data, p, work, &mut rows) {
                    // A band's picture cut short leaves the frame's rest
                    // as it was: the one before it again, by the chip.
                    Ok(report) if report.concealed > 0 && !self.ms.keeps() => {
                        drawn(painter, false, frames, vram_len, |to| {
                            self.ms.picture(&[], p, to)
                        })
                    }
                    Ok(report) => {
                        painter.hand_over(frames)?;
                        Ok((report, Fed::default()))
                    }
                    Err(_) => Err(rows.fault.unwrap_or(Fault::NoFrame)),
                }
            }
            Head::Microsoft(p) => drawn(painter, p.round_down, frames, vram_len, |to| {
                self.ms.picture(data, p, to)
            }),
            Head::Jpeg(p) => drawn(painter, false, frames, vram_len, |to| {
                self.jpeg.picture(data, p, work, to)
            }),
            Head::Nine => self.nine_picture(painter, data, frames, work),
        }
    }
}

impl Decoder {
    /// A Windows Media 9 picture made in `work` and handed to the frame.
    fn nine_picture<P: Painter>(
        &mut self,
        painter: &mut P,
        data: &[u8],
        frames: &Frames,
        work: &mut [u8],
    ) -> Result<(Report, Fed), Fault> {
        let size = self.nine.stream().size();
        let mut rows = Rows {
            painter,
            frames,
            fault: None,
        };
        let mut to = paint::Painter::new(&mut self.canvas, work, size, &mut rows);
        let made = match self.nine.draw(data, &mut to) {
            Ok(Ok((_, report))) => Ok(report),
            // Nothing of it to be had: the one before it again.
            Ok(Err(e)) => {
                if let Error::Refused(what) = e {
                    self.refused = Some(what);
                }
                to.again().map(|()| Report {
                    concealed: (size.0 * size.1) as u32,
                    ..Report::default()
                })
            }
            Err(e) => Err(e),
        };
        let report = made.map_err(|_| rows.fault.unwrap_or(Fault::NoFrame))?;
        painter.hand_over(frames)?;
        Ok((report, Fed::default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pixels_shape_is_worked_out_from_the_pictures() {
        let mut d = Decoder::new();
        // (width, height, code) to a pixel's shape, MPEG-2's then MPEG-1's.
        for (w, h, code, mpeg2, want) in [
            (720u32, 480u32, 2u32, true, (8, 9)),
            (720, 576, 2, true, (16, 15)),
            (720, 480, 3, true, (32, 27)),
            (720, 576, 3, true, (64, 45)),
            (640, 480, 1, true, (1, 1)),
            (352, 288, 1, false, (1, 1)),
            // 625 lines, 4:3 (the standard's 0.9157).
            (352, 288, 8, false, (200, 183)),
        ] {
            d.clear();
            let mut b = vec![0, 0, 1, 0xB3];
            b.extend((w << 20 | h << 8 | code << 4 | 3).to_be_bytes());
            b.extend([0xFF, 0xFF, 0xE0, 0x00]);
            if mpeg2 {
                b.extend([0, 0, 1, 0xB5, 0x14, 0x8A, 0x00, 0x01, 0x00, 0x00]);
            }
            b.extend([0, 0, 1, 0xB7]);
            d.begin(Coding::Mpeg2, (0, 0), &b).unwrap();
            let s = d.shape().unwrap();
            assert_eq!((u32::from(s.width), u32::from(s.height)), (w, h));
            assert_eq!(s.pixel, want, "{w} x {h}, {code}");
        }
    }
}
