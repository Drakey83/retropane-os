//! A recording read back (the PC's side, LegacySync's capture job): each
//! frame's draw list made again as an [`rp_draw::Frame`] for the same
//! renderers, the fonts, images and arts it names made from their
//! definitions, its pictures handed over to be put in the renderer's
//! store.
//!
//! Definitions are leaked into `'static` (a [`Frame`] holds `&'static`
//! fonts and art): a recording defines each once, so a player leaks what
//! one recording holds, once.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

use rp_draw::pics::Pic;
use rp_draw::{Cmd, Font, Frame, Glyph, Image, LayerOp, PanelArt, Rect, frost::Streaks};

use crate::body::op;
use crate::wire::Reader;
use crate::{BODY, MAGIC, lz, tag};

/// What is wrong with a recording.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bad {
    /// Not a recording, or another version.
    Magic,
    /// A record cut short or not what its tag says, at this byte.
    At(usize),
    /// A name (font, image, art, picture) used before it was defined.
    Undefined(usize),
}

/// One thing a recording says, in order.
#[derive(Debug)]
pub enum Item<'a> {
    /// The header: the OS build that made it, the screen's size.
    Header {
        /// The build's name.
        build: &'a [u8],
        /// Width.
        w: u16,
        /// Height.
        h: u16,
    },
    /// A picture's words are all here ([`Player::pic`]): put it in the
    /// renderer's store and tell [`Player::frame`] its handle there.
    Pic {
        /// Its key in the recording.
        key: u32,
    },
    /// A frame at `t` ms: [`Player::frame`] makes it.
    Frame {
        /// Since the start.
        t: u64,
    },
    /// Something not in a frame ([`crate::event`]).
    Event {
        /// Since the start.
        t: u64,
        /// Its kind.
        kind: u8,
        /// Its bytes.
        data: &'a [u8],
    },
    /// The end.
    End {
        /// Since the start.
        t: u64,
    },
}

/// `src` (a [`crate::lz`] stream, no dictionary) made again into `n`
/// bytes; `None` if damaged.
#[must_use]
pub fn unsqueeze(src: &[u8], n: usize) -> Option<Vec<u8>> {
    let mut out = vec![0u8; n];
    lz::decompress(src, &mut out, 0, n)?;
    Some(out)
}

/// A picture of the recording.
pub struct PicData {
    /// Its width in words and its rows (as its handle had them).
    pub w: u16,
    /// See [`Self::w`].
    pub h: u16,
    /// Its words.
    pub words: Vec<u32>,
    /// How many it has whole (fewer in [`Self::words`]: still coming).
    pub want: usize,
}

/// Reads one recording.
pub struct Player<'a> {
    src: &'a [u8],
    at: usize,
    t: u64,
    fonts: Vec<Option<&'static Font>>,
    images: Vec<Option<&'static Image>>,
    arts: Vec<Option<&'static PanelArt>>,
    pics: BTreeMap<u32, PicData>,
    /// R898: a recipe's picture the player doesn't make itself (a map):
    /// its words from the recipe's three, width and height; `None`: left
    /// out.
    pub maker: Option<Maker>,
    /// A film's window ([`crate::event::FILM`]) drawn white where the page
    /// fills it black: what differs shows how much of the film is seen
    /// through what the page draws over it.
    pub white: Option<Rect>,
    /// The contrast dial its frames are drawn through ([`crate::event::DIAL`]).
    dial: Option<rp_draw::DialKey>,
    /// The last frame's body, then the one just read.
    buf: Vec<u8>,
    last: usize,
    body: usize,
}

/// [`Player::take`]'s: the record's length, and what it says.
pub type Took<'b> = (usize, Option<Item<'b>>);
/// No record is longer (the packed wallpaper's and the raw one's largest).
const RECORD: usize = 1 << 20;

/// [`Player::maker`].
pub type Maker = alloc::boxed::Box<dyn Fn(u32, u32, u32, u16, u16) -> Option<Vec<u32>>>;

fn set<T>(v: &mut Vec<Option<T>>, id: usize, t: T) {
    if v.len() <= id {
        v.resize_with(id + 1, || None);
    }
    v[id] = Some(t);
}

impl<'a> Player<'a> {
    /// The recording `src`.
    pub fn new(src: &'a [u8]) -> Result<Self, Bad> {
        if src.get(..8) != Some(&MAGIC[..]) {
            return Err(Bad::Magic);
        }
        Ok(Player::with(src, 8))
    }

    fn with(src: &'a [u8], at: usize) -> Self {
        Self {
            src,
            at,
            t: 0,
            fonts: Vec::new(),
            images: Vec::new(),
            arts: Vec::new(),
            pics: BTreeMap::new(),
            maker: None,
            white: None,
            dial: None,
            buf: vec![0; 2 * BODY],
            last: 0,
            body: 0,
        }
    }

    /// A stream read as it comes ([`Self::take`]), its [`MAGIC`] left out.
    #[must_use]
    pub fn live() -> Player<'static> {
        Player::with(&[], 0)
    }

    /// The record at the front of `b`, once all of it is there: its length,
    /// and what it says (R827: a stream still being made).
    pub fn take<'b>(&mut self, b: &'b [u8]) -> Result<Option<Took<'b>>, Bad> {
        let bad = Bad::At(self.at);
        let mut r = Reader::new(b);
        let (Some(t), Some(len)) = (r.u8(), r.var()) else {
            // (a tag and a length are 6 bytes at most)
            return if b.len() < 6 { Ok(None) } else { Err(bad) };
        };
        if len as usize > RECORD {
            return Err(bad);
        }
        let Some(p) = r.bytes(len as usize) else {
            return Ok(None);
        };
        let n = r.at();
        self.turn();
        let item = self.one(t, &mut Reader::new(p)).ok_or(bad)?;
        self.at += n;
        Ok(Some((n, item)))
    }

    /// The frame read last becomes the next one's dictionary.
    fn turn(&mut self) {
        if self.body > 0 {
            self.buf.copy_within(self.last..self.last + self.body, 0);
            self.last = self.body;
            self.body = 0;
        }
    }

    /// The frame read last, as [`Self::again`] takes it.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.buf[self.last..self.last + self.body]
    }

    /// An earlier frame ([`Self::body`]) made again into `f`, a picture
    /// `pic` doesn't have left out.
    pub fn again(
        &self,
        body: &[u8],
        f: &mut Frame,
        pic: &dyn Fn(u32) -> Option<Pic>,
    ) -> Result<(), Bad> {
        self.build(body, f, pic, true)
            .ok_or(Bad::Undefined(self.at))
    }

    /// How far into the recording the next read starts (bytes).
    #[must_use]
    pub fn at(&self) -> usize {
        self.at
    }

    /// The picture `key`'s size and words.
    #[must_use]
    pub fn pic(&self, key: u32) -> Option<&PicData> {
        self.pics.get(&key)
    }

    /// The next thing the recording says; `None` at its end.
    pub fn read(&mut self) -> Result<Option<Item<'a>>, Bad> {
        self.turn();
        loop {
            if self.at >= self.src.len() {
                return Ok(None);
            }
            let start = self.at;
            let bad = Bad::At(start);
            let mut r = Reader::new(&self.src[self.at..]);
            let t = r.u8().ok_or(bad)?;
            let len = r.var().ok_or(bad)? as usize;
            let p = r.bytes(len).ok_or(bad)?;
            self.at += r.at();
            let mut r = Reader::new(p);
            if let Some(item) = self.one(t, &mut r).ok_or(bad)? {
                return Ok(Some(item));
            }
        }
    }

    /// One record; `Some(None)` for a definition (nothing to hand out).
    fn one<'b>(&mut self, t: u8, r: &mut Reader<'b>) -> Option<Option<Item<'b>>> {
        Some(match t {
            tag::HEADER => {
                let n = r.var()? as usize;
                let build = r.bytes(n)?;
                let w = r.var16()?;
                let h = r.var16()?;
                Some(Item::Header { build, w, h })
            }
            tag::FONT => {
                let id = r.var()? as usize;
                let f = font(r)?;
                set(&mut self.fonts, id, f);
                None
            }
            tag::IMAGE => {
                let id = r.var()? as usize;
                let img = image(r)?;
                set(&mut self.images, id, img);
                None
            }
            tag::ART => {
                let id = r.var()? as usize;
                let radius = r.var16()?;
                let mut rows = [0u32; 64];
                for c in &mut rows {
                    *c = r.u32()?;
                }
                let top = [r.u32()?, r.u32()?];
                let bottom = [r.u32()?, r.u32()?];
                let side = r.u32()?;
                let mut corners = [self.images.first().copied().flatten()?; 4];
                for c in &mut corners {
                    *c = self.images.get(r.var()? as usize).copied().flatten()?;
                }
                let flags = r.u8()?;
                let frost = flags & 1 != 0;
                let xf = if flags & 2 != 0 {
                    rp_draw::Xf {
                        level: r.u8()?,
                        share: r.u8()?,
                        toward: r.u32()?,
                    }
                } else {
                    rp_draw::Xf::NONE
                };
                set(
                    &mut self.arts,
                    id,
                    &*Box::leak(Box::new(PanelArt {
                        radius,
                        rows: Box::leak(Box::new(rows)),
                        top,
                        bottom,
                        side,
                        corners,
                        frost,
                        xf,
                    })),
                );
                None
            }
            tag::PIC => {
                let key = r.u32()?;
                let (w, h) = (r.var16()?, r.var16()?);
                let want = r.var()? as usize;
                self.pics.insert(
                    key,
                    PicData {
                        w,
                        h,
                        words: Vec::with_capacity(want),
                        want,
                    },
                );
                (want == 0).then_some(Item::Pic { key })
            }
            tag::PIC_DATA => {
                let key = r.u32()?;
                let n = r.var()? as usize;
                let p = self.pics.get_mut(&key)?;
                if p.words.len() + n > p.want {
                    return None;
                }
                let mut raw = vec![0u8; n * 4];
                let rest = r.bytes(p_len(r))?;
                lz::decompress(rest, &mut raw, 0, n * 4)?;
                p.words.extend(
                    raw.as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| u32::from_le_bytes(*b)),
                );
                (p.words.len() == p.want).then_some(Item::Pic { key })
            }
            tag::PIC_ROWS => {
                let (key, base) = (r.u32()?, r.u32()?);
                let (at, n) = (r.var()? as usize, r.var()? as usize);
                let last = r.u8()? != 0;
                if !self.pics.contains_key(&key) {
                    let b = self.pics.get(&base)?;
                    if b.words.len() != b.want {
                        return None;
                    }
                    let copy = PicData {
                        w: b.w,
                        h: b.h,
                        words: b.words.clone(),
                        want: b.want,
                    };
                    self.pics.insert(key, copy);
                }
                let p = self.pics.get_mut(&key)?;
                let w = usize::from(p.w);
                if n > 0 {
                    let mut raw = vec![0u8; n * w * 4];
                    let rest = r.bytes(p_len(r))?;
                    lz::decompress(rest, &mut raw, 0, n * w * 4)?;
                    let to = p.words.get_mut(at * w..(at + n) * w)?;
                    for (x, b) in to.iter_mut().zip(raw.as_chunks::<4>().0) {
                        *x = u32::from_le_bytes(*b);
                    }
                }
                last.then_some(Item::Pic { key })
            }
            tag::PIC_RECIPE => {
                let key = r.u32()?;
                let (w, h) = (r.var16()?, r.var16()?);
                let (a, b, c) = (r.u32()?, r.u32()?, r.u32()?);
                let words = match rp_draw::sleeve::of_recipe(a) {
                    Some((.., n)) => {
                        let cover = (n != 0)
                            .then(|| self.pics.get(&b).map(|p| p.words.as_slice()))
                            .flatten();
                        let mut out = vec![0u32; usize::from(w) * usize::from(h)];
                        rp_draw::sleeve::from_recipe(a, b, cover, &mut out).map(|()| out)
                    }
                    // R926: the record's label turned, from its cover
                    None if rp_draw::turn::of_recipe(a).is_some() => {
                        let n = rp_draw::turn::of_recipe(a).map_or(0, |(_, n)| n);
                        let cover = (n != 0)
                            .then(|| self.pics.get(&b).map(|p| p.words.as_slice()))
                            .flatten();
                        let mut out = vec![0u32; usize::from(w) * usize::from(h)];
                        // (its second color from its first, where the app's
                        // call had no word for it: R1101)
                        let c = if n == 0 && c == 0 {
                            rp_draw::turn::partner(b)
                        } else {
                            c
                        };
                        rp_draw::turn::from_recipe(a, (b, c), cover, &mut out).map(|()| out)
                    }
                    None => self.maker.as_ref().and_then(|m| m(a, b, c, w, h)),
                };
                let words = words.filter(|v| v.len() == usize::from(w) * usize::from(h));
                // one the PC can't make: a frame naming it goes without
                let Some(words) = words else {
                    return Some(None);
                };
                let want = words.len();
                self.pics.insert(key, PicData { w, h, words, want });
                Some(Item::Pic { key })
            }
            tag::FRAME => {
                self.t += u64::from(r.var()?);
                let n = r.var()? as usize;
                if n > BODY {
                    return None;
                }
                let rest = r.bytes(p_len(r))?;
                lz::decompress(rest, &mut self.buf, self.last, self.last + n)?;
                self.body = n;
                Some(Item::Frame { t: self.t })
            }
            tag::EVENT => {
                self.t += u64::from(r.var()?);
                let kind = r.u8()?;
                let data = r.bytes(p_len(r))?;
                if kind == crate::event::DIAL {
                    self.dial = match *data {
                        [step, original] => Some((step, original == 1)),
                        _ => None,
                    };
                }
                Some(Item::Event {
                    t: self.t,
                    kind,
                    data,
                })
            }
            tag::END => {
                self.t += u64::from(r.var()?);
                Some(Item::End { t: self.t })
            }
            // A record of a later version: skipped.
            _ => None,
        })
    }

    /// The frame just read ([`Item::Frame`]) made into `f`, each picture
    /// key given its handle in the renderer's store by `pic`.
    pub fn frame(&self, f: &mut Frame, pic: &dyn Fn(u32) -> Option<Pic>) -> Result<(), Bad> {
        let body = &self.buf[self.last..self.last + self.body];
        self.build(body, f, pic, false)
            .ok_or(Bad::Undefined(self.at))
    }

    /// The frame as [`Self::frame`] makes it, a picture `pic` doesn't have
    /// left out of it (R898: the frame drawn without it, not lost whole).
    pub fn frame_without(
        &self,
        f: &mut Frame,
        pic: &dyn Fn(u32) -> Option<Pic>,
    ) -> Result<(), Bad> {
        let body = &self.buf[self.last..self.last + self.body];
        self.build(body, f, pic, true)
            .ok_or(Bad::Undefined(self.at))
    }

    fn build(
        &self,
        body: &[u8],
        f: &mut Frame,
        pic: &dyn Fn(u32) -> Option<Pic>,
        without: bool,
    ) -> Option<()> {
        // a picture: `Some(None)` when it is missing and may be left out
        let have = |k: u32| match pic(k) {
            Some(p) => Some(Some(p)),
            None if without => Some(None),
            None => None,
        };
        let mut r = Reader::new(body);
        f.clear();
        f.set_dial(self.dial);
        // In the order `body::put` writes them: the flags, the streaks'
        // strength, the floor (os-0011's recording stopped replaying at
        // its first frame with both: the floor was read first).
        let flags = r.u8()?;
        let strength = if flags & 8 != 0 { r.u8()? } else { 50 };
        f.set_streak_look(Streaks::of(flags & 4 != 0).at_strength(strength));
        f.set_floor_picture(flags & 1 != 0);
        f.set_floor(if flags & 2 != 0 {
            Some((rect(&mut r)?, r.u32()?, r.u32()?))
        } else {
            None
        });
        let nd = r.var()?;
        let mut dirty = Vec::new();
        for _ in 0..nd {
            dirty.push(rect(&mut r)?);
        }
        let n = r.var()?;
        for _ in 0..n {
            let c = match r.u8()? {
                op::FILL => {
                    let (r, color) = (rect(&mut r)?, r.u32()?);
                    // (nothing of the black shows through: kept colours'
                    // alpha is a step or two under whole)
                    let hole = self.white == Some(r) && color << 8 == 0 && color >> 24 >= 0xF0;
                    Cmd::Fill {
                        r,
                        color: if hole { color | 0x00FF_FFFF } else { color },
                    }
                }
                op::HGRADIENT => Cmd::HGradient {
                    r: rect(&mut r)?,
                    left: r.u32()?,
                    right: r.u32()?,
                },
                op::FADE => Cmd::Fade {
                    r: rect(&mut r)?,
                    dim: r.u32()?,
                    up: r.u8()? != 0,
                },
                op::TINT => Cmd::Tint {
                    r: rect(&mut r)?,
                    color: r.u32()?,
                },
                op::OUTLINE => Cmd::Outline {
                    r: rect(&mut r)?,
                    color: r.u32()?,
                },
                op::IMAGE => Cmd::Image {
                    x: r.var16()?,
                    y: r.var16()?,
                    img: self.images.get(r.var()? as usize).copied().flatten()?,
                },
                op::PIC => {
                    let (x, y) = (r.var16()?, i16::try_from(r.svar()?).ok()?);
                    let Some(pic) = have(r.u32()?)? else { continue };
                    Cmd::Pic { x, y, pic }
                }
                op::COVER => {
                    let (x, y) = (r.var16()?, i16::try_from(r.svar()?).ok()?);
                    let (k, color) = (r.u32()?, r.u32()?);
                    let Some(pic) = have(k)? else { continue };
                    Cmd::Cover { x, y, pic, color }
                }
                op::PIC16 => {
                    let (x, y) = (r.var16()?, i16::try_from(r.svar()?).ok()?);
                    let Some(pic) = have(r.u32()?)? else { continue };
                    Cmd::Pic16 { x, y, pic }
                }
                op::LAYERS => Cmd::Layers {
                    op: match r.u8()? {
                        0 => LayerOp::Capture {
                            part: r.u8()?,
                            of: r.u8()?,
                        },
                        1 => LayerOp::Show {
                            card: rect(&mut r)?,
                            from: rect(&mut r)?,
                            arriving_in_card: r.u8()? != 0,
                            band: r.u8()?,
                        },
                        2 => LayerOp::Land,
                        3 => LayerOp::Depth {
                            p: r.u8()?,
                            back: r.u8()? != 0,
                        },
                        _ => return None,
                    },
                },
                op::TEXT => {
                    let (x, baseline) = (r.var16()?, r.var16()?);
                    let font = self.fonts.get(r.var()? as usize).copied().flatten()?;
                    let color = r.u32()?;
                    let len = r.var()? as usize;
                    f.text(x, baseline, font, color, r.bytes(len)?);
                    continue;
                }
                op::CLIP => Cmd::Clip { r: rect(&mut r)? },
                op::MOVING => Cmd::Moving {
                    r: rect(&mut r)?,
                    offset: r.svar()?,
                },
                tag @ (op::PANEL | op::PANEL_LEFT) => Cmd::Panel {
                    r: rect(&mut r)?,
                    art: self.arts.get(r.var()? as usize).copied().flatten()?,
                    cut: r.var16()?,
                    left: if tag == op::PANEL_LEFT { r.var16()? } else { 0 },
                },
                _ => return None,
            };
            f.push(c);
        }
        for d in dirty {
            f.damage(d);
        }
        Some(())
    }
}

/// What is left of the record `r` reads.
fn p_len(r: &Reader<'_>) -> usize {
    r.left()
}

fn rect(r: &mut Reader<'_>) -> Option<Rect> {
    Some(Rect::new(r.var16()?, r.var16()?, r.var16()?, r.var16()?))
}

fn image(r: &mut Reader<'_>) -> Option<&'static Image> {
    let (w, h) = (r.var16()?, r.var16()?);
    let n = r.var()? as usize;
    let mut px = Vec::with_capacity(n.min(1 << 20));
    for _ in 0..n {
        px.push(r.u32()?);
    }
    Some(Box::leak(Box::new(Image {
        w,
        h,
        px: Box::leak(px.into_boxed_slice()),
    })))
}

/// A font whole, as [`crate::body::put_font`] has it.
pub(crate) fn font(r: &mut Reader<'_>) -> Option<&'static Font> {
    let (line, ascent, first) = (r.u8()?, r.u8()?, r.u8()?);
    let n = r.var()? as usize;
    let mut glyphs = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        let (w, h, left, top, advance) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?, r.u8()?);
        let len = r.var()? as usize;
        let cover: &'static [u8] = Box::leak(r.bytes(len)?.into());
        glyphs.push(Glyph {
            w,
            h,
            left: left as i8,
            top: top as i8,
            advance,
            cover,
            sub: 0,
        });
    }
    let glyphs: &'static [Glyph] = Box::leak(glyphs.into_boxed_slice());
    // the letters past ASCII, if it was made with them (R1128)
    let more = match r.var() {
        None => None,
        Some(n) => {
            let (mut codes, mut extras) = (Vec::new(), Vec::new());
            for _ in 0..n {
                codes.push(r.var16()?);
                extras.push(rp_draw::Extra {
                    at: r.var16()?,
                    w: r.u8()?,
                    h: r.u8()?,
                    left: r.u8()? as i8,
                    top: r.u8()? as i8,
                    advance: r.u8()?,
                    base: r.u8()?,
                });
            }
            let len = r.var()? as usize;
            (n > 0).then_some(&*Box::leak(Box::new(rp_draw::More {
                codes: Box::leak(codes.into_boxed_slice()),
                extras: Box::leak(extras.into_boxed_slice()),
                cover: Box::leak(r.bytes(len)?.into()),
            })))
        }
    };
    let glows = r.u8() == Some(1);
    Some(Box::leak(Box::new(Font {
        line,
        ascent,
        first,
        glyphs,
        glow: None,
        glows,
        more,
    })))
}
