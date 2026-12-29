//! H.263, phones' films before H.264, and Flash's own kind of it (Sorenson's):
//! MPEG-4's macroblocks, whose fathers they are, under plainer headers. The
//! picture's head is here; the parser asks [`Short`] where the rest differs.
//!
//! **What others do.** FFmpeg gives each a decoder of its own on a shared one
//! and makes the pixels on the CPU. **Here** they are three questions in the
//! MPEG-4 parser, 2 KB, and the 2700G makes every pixel.

use crate::{Error, Kind, Refused, bits::Header};

/// Which of the plain formats, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Short {
    /// MPEG-4 itself.
    #[default]
    No,
    /// H.263, the profile phones had.
    Plain,
    /// Flash's.
    Flash,
}

/// A picture's head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// Its kind: I or P.
    pub kind: Kind,
    /// Nothing is built on it (Flash).
    pub spare: bool,
    /// Width and height in pixels.
    pub size: (u16, u16),
    /// Its film counts time by a clock of its own (H.263's later form),
    /// which later heads are longer by.
    pub(crate) clock: bool,
    /// The prediction's half-pixel means round down.
    pub round_down: bool,
    /// Large levels are written Flash's way.
    pub(crate) long: bool,
    pub(crate) quant: u8,
    pub(crate) at: usize,
}

impl Short {
    /// The head of the picture `data` starts with; `known`: the size and
    /// clock it has when it doesn't say.
    ///
    /// # Errors
    /// It is none, or uses what isn't drawn.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn head(self, data: &[u8], known: Option<((u16, u16), bool)>) -> Result<Head, Error> {
        const SIZES: [(u16, u16); 5] =
            [(128, 96), (176, 144), (352, 288), (704, 576), (1408, 1152)];
        let refused = Err(Error::Refused(Refused::Other));
        let mut h = Header::new(data);
        let (kind, mut spare, size, mut round_down, mut long) =
            (Kind::I, false, (0, 0), false, false);
        let (mut kind, mut size) = (kind, size);
        let mut clock = false;
        if h.get(17) != 1 {
            return Err(Error::Header);
        }
        if self == Self::Flash {
            long = match h.get(5) {
                0 => false,
                1 => true,
                _ => return Err(Error::Header),
            };
            h.skip(8);
            size = match h.get(3) {
                0 => (h.get(8) as u16, h.get(8) as u16),
                1 => (h.get(16) as u16, h.get(16) as u16),
                n @ 2..=4 => SIZES[4 - n as usize],
                5 => (320, 240),
                6 => (160, 120),
                _ => return Err(Error::Header),
            };
            match h.get(2) {
                0 => {}
                n => (kind, spare) = (Kind::P, n > 1),
            }
            // (a smoothing the maker would like: the player's own business)
            h.skip(1);
        } else {
            if h.get(5) != 0 {
                return Err(Error::Header);
            }
            h.skip(8);
            // A 1, a 0, and three wishes about the display.
            if h.get(2) != 2 {
                return Err(Error::Header);
            }
            h.skip(3);
            match h.get(3) as usize {
                n @ 1..=5 => {
                    size = SIZES[n - 1];
                    if h.flag() {
                        kind = Kind::P;
                    }
                    // Long vectors, arithmetic codes, overlapped motion, two
                    // pictures in one: none was common.
                    if h.get(4) != 0 {
                        return refused;
                    }
                }
                7 => {
                    let (mut own, mut fresh) = (false, false);
                    match h.get(3) {
                        0 => (size, clock) = known.ok_or(Error::Header)?,
                        1 => {
                            match h.get(3) as usize {
                                n @ 1..=5 => size = SIZES[n - 1],
                                6 => own = true,
                                _ => return Err(Error::Header),
                            }
                            // Its clock, then the tools, then 1000.
                            clock = h.flag();
                            if h.get(14) != 8 {
                                return refused;
                            }
                            fresh = clock;
                        }
                        _ => return Err(Error::Header),
                    }
                    match h.get(3) {
                        0 => {}
                        1 => kind = Kind::P,
                        _ => return refused,
                    }
                    if h.get(2) != 0 {
                        return refused;
                    }
                    round_down = h.flag();
                    // (0, 0, 1; then no sub-pictures)
                    if h.get(3) != 1 || h.flag() {
                        return Err(Error::Header);
                    }
                    if own {
                        let shape = h.get(4);
                        let wide = (h.get(9) as u16 + 1) * 4;
                        h.skip(1);
                        size = (wide, h.get(9) as u16 * 4);
                        if shape == 15 {
                            h.skip(16);
                        }
                    }
                    h.skip(8 * u32::from(fresh) + 2 * u32::from(clock));
                }
                _ => return Err(Error::Header),
            }
        }
        let quant = h.get(5) as u8;
        if self == Self::Plain && kind_of(data) != Some(7) && h.flag() {
            return refused;
        }
        while h.flag() {
            h.skip(8);
            if h.over() {
                return Err(Error::Header);
            }
        }
        spare &= kind == Kind::P;
        if quant == 0 || size.0 == 0 || size.1 == 0 || h.over() {
            return Err(Error::Header);
        }
        Ok(Head {
            kind,
            spare,
            size,
            clock,
            round_down,
            long,
            quant,
            at: h.at(),
        })
    }
}

/// H.263's code for the picture's size: 7, its later form.
fn kind_of(data: &[u8]) -> Option<u8> {
    data.get(4).map(|b| b >> 2 & 7)
}
