//! The screen recorder's recording (R554, docs/design/screen-capture.md):
//! what the X51v was asked to draw, kept small enough to record at the
//! screen's full rate, and made into video on the PC by LegacySync with
//! the same renderers.
//!
//! **The file.** [`MAGIC`], then records: a tag byte, the payload's length
//! (a varint), the payload. The first is [`tag::HEADER`] (the OS build
//! that made it: a player renders only with that build's renderers). A
//! font, an image or a panel's art is defined once, the first time a frame
//! uses it ([`tag::FONT`], [`tag::IMAGE`], [`tag::ART`]: their whole
//! content, so the file needs nothing of the build's but its renderers); a
//! picture of the RAM store likewise, by its handle's key, in parts
//! ([`tag::PIC`], [`tag::PIC_DATA`]). Each frame ([`tag::FRAME`]) is its
//! time since the last and its draw list ([`body`]) squeezed against the
//! last frame's ([`lz`]). A frame drawn the same as the last is not
//! recorded: the screen didn't change. [`tag::EVENT`] carries what is not
//! in a frame (the wallpaper, the look), [`tag::END`] the time it stopped.
//!
//! **Rule 0.** Every phone's recorder is a pixel pipeline into a hardware
//! encoder; the X51v has none and reads its own screen at ~12 MB/s. A
//! draw list is 1-6 KB and the next one mostly the same, so a recorded
//! frame is tens of bytes: the recorder costs the X51v a few kilobytes a
//! second and almost no CPU, and the video made from it on the PC is
//! exact, not a real-time encode's approximation.

#![cfg_attr(not(test), no_std)]

#[cfg(any(feature = "alloc", test))]
extern crate alloc;

pub mod body;
pub mod lz;
#[cfg(any(feature = "alloc", test))]
pub mod player;
pub mod wire;

use rp_draw::{Cmd, Font, Frame, Image, PanelArt, pics::Pic};
use wire::{Count, Out, Writer};

/// The file's first 8 bytes: the name and the format's version.
pub const MAGIC: &[u8; 8] = b"RPCAP\x00\x00\x01";

/// The records' tags.
pub mod tag {
    /// The OS build, the screen's size, the start's wall time.
    pub const HEADER: u8 = 1;
    /// A font: its id, then [`crate::body::put_font`].
    pub const FONT: u8 = 2;
    /// An image: its id, then [`crate::body::put_image`].
    pub const IMAGE: u8 = 3;
    /// A panel's art: its id, then [`crate::body::put_art`].
    pub const ART: u8 = 4;
    /// A picture: its key, its width and height in words and rows, its
    /// words' count; its words follow in [`PIC_DATA`] records.
    pub const PIC: u8 = 5;
    /// A part of a picture's words: its key, the part's word count, the
    /// part squeezed ([`crate::lz`], no dictionary).
    pub const PIC_DATA: u8 = 6;
    /// A frame: ms since the last frame or event, the body's length, the
    /// body squeezed against the last frame's.
    pub const FRAME: u8 = 7;
    /// Something not in a frame: ms since the last, a kind, its bytes.
    pub const EVENT: u8 = 8;
    /// The end: ms since the last.
    pub const END: u8 = 9;
}

/// The events' kinds ([`tag::EVENT`]).
pub mod event {
    /// The wallpaper's file as the X51v loaded it.
    pub const WALLPAPER: u8 = 1;
    /// The look: 1 light, 0 dark.
    pub const LOOK: u8 = 2;
    /// The app windows' backdrop as painted: its tint (4 bytes), light
    /// (1), style (its place in `rp_app::aurora::Style::ALL`), contrast;
    /// none (empty) when no backdrop is painted.
    pub const BACKDROP: u8 = 3;
}

/// A draw list's largest body ([`body`]): 256 commands of at most ~20
/// bytes and 1 KB of text.
pub const BODY: usize = 8192;
/// A picture's words squeezed a part at a time.
pub const PIC_PART: usize = 4096;
/// Fonts, images and panel arts a recording tells apart (each a slot of
/// [`Recorder`]'s tables).
pub const FONTS: usize = 8;
/// See [`FONTS`].
pub const IMAGES: usize = 64;
/// See [`FONTS`].
pub const ARTS: usize = 64;
/// The picture store's slots ([`rp_draw::pics::SLOTS`] at most).
pub const PIC_SLOTS: usize = 256;

/// Why a recording stopped taking frames.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    /// More fonts, images or arts than its tables hold.
    TooManyStatics,
    /// A frame's body past [`BODY`].
    FrameTooBig,
}

/// Where a recording goes: told each record whole, in order.
pub trait Sink {
    /// Bytes of the recording.
    fn put(&mut self, b: &[u8]);
}

/// A [`Sink`] as an [`Out`] (records written straight into it).
struct To<'a, S: Sink + ?Sized>(&'a mut S);

impl<S: Sink + ?Sized> Out for To<'_, S> {
    fn put(&mut self, b: &[u8]) {
        self.0.put(b);
    }
}

/// The ids of what was defined, by address (statics) or key (pictures).
struct Seen<const N: usize> {
    at: [usize; N],
    n: usize,
}

impl<const N: usize> Seen<N> {
    const fn new() -> Self {
        Self { at: [0; N], n: 0 }
    }

    /// Its id, and whether it is new; `None` when full.
    fn id(&mut self, addr: usize) -> Option<(u16, bool)> {
        if let Some(i) = self.at[..self.n].iter().position(|&a| a == addr) {
            return Some((i as u16, false));
        }
        let slot = self.at.get_mut(self.n)?;
        *slot = addr;
        self.n += 1;
        Some(((self.n - 1) as u16, true))
    }

    fn find(&self, addr: usize) -> Option<u16> {
        self.at[..self.n]
            .iter()
            .position(|&a| a == addr)
            .map(|i| i as u16)
    }
}

/// A recording being made: give it each frame as it is drawn
/// ([`Self::frame`]). Its buffers are its own (~33 KB): the image keeps
/// one in a slot and lends it only while recording.
pub struct Recorder {
    fonts: Seen<FONTS>,
    images: Seen<IMAGES>,
    arts: Seen<ARTS>,
    /// Per picture slot, the generation defined, plus one (0: none).
    pics: [u32; PIC_SLOTS],
    /// The last frame's body, then this one's.
    buf: [u8; 2 * BODY],
    last: usize,
    table: [u16; lz::TABLE],
    out: [u8; BODY + BODY / 8 + 64],
    /// The time of the last record, ms.
    t: u64,
    stopped: Option<Stop>,
    /// Frames recorded and skipped as the same as the last.
    pub frames: u32,
    /// See [`Self::frames`].
    pub same: u32,
    /// Bytes of frame records (the rest is definitions and events).
    pub frame_bytes: u64,
    /// Bytes of definitions (fonts, images, arts, pictures).
    pub def_bytes: u64,
}

/// A picture's words, for the recorder: `f` is given them (the store's
/// [`rp_draw::pics::Pics::read`]); false if the handle is stale.
pub type PicWords<'a> = &'a dyn Fn(Pic, &mut dyn FnMut(&[u32])) -> bool;

impl Recorder {
    /// A recording starting at `t` ms, made by `build` (the OS build's
    /// name), its header sent to `sink`.
    pub fn new(build: &[u8], t: u64, sink: &mut dyn Sink) -> Self {
        let r = Self {
            fonts: Seen::new(),
            images: Seen::new(),
            arts: Seen::new(),
            pics: [0; PIC_SLOTS],
            buf: [0; 2 * BODY],
            last: 0,
            table: [0; lz::TABLE],
            out: [0; BODY + BODY / 8 + 64],
            t,
            stopped: None,
            frames: 0,
            same: 0,
            frame_bytes: 0,
            def_bytes: 0,
        };
        sink.put(MAGIC);
        record(sink, tag::HEADER, &|o| {
            o.var(build.len() as u32);
            o.put(build);
            o.var(u32::from(body::W));
            o.var(u32::from(body::H));
        });
        r
    }

    /// Why it stopped taking frames, if it did.
    #[must_use]
    pub const fn stopped(&self) -> Option<Stop> {
        self.stopped
    }

    /// The frame `f` drawn at `t` ms: what it uses defined first, then it
    /// (or nothing, if it is the last one again).
    pub fn frame(&mut self, t: u64, f: &Frame, pics: PicWords<'_>, sink: &mut dyn Sink) {
        if self.stopped.is_some() {
            return;
        }
        if let Err(s) = self.define(f, pics, sink) {
            self.stopped = Some(s);
            return;
        }
        let ids = Ids {
            fonts: &self.fonts,
            images: &self.images,
            arts: &self.arts,
        };
        let (last, rest) = self.buf.split_at_mut(BODY);
        let mut w = Writer::new(&mut rest[..]);
        body::put(f, &ids, &mut w);
        if w.full() {
            self.stopped = Some(Stop::FrameTooBig);
            return;
        }
        let n = w.len();
        if n == self.last && last[..n] == rest[..n] && self.frames > 0 {
            self.same += 1;
            return;
        }
        // The body after the last's, squeezed against it.
        self.buf.copy_within(BODY..BODY + n, self.last);
        let all = &self.buf[..self.last + n];
        let mut o = Writer::new(&mut self.out);
        lz::compress(all, self.last, &mut self.table, &mut o);
        let squeezed = o.len();
        let dt = t.saturating_sub(self.t);
        self.t = t;
        let out = &self.out[..squeezed];
        let wrote = record(sink, tag::FRAME, &|o| {
            o.var(dt.min(u64::from(u32::MAX)) as u32);
            o.var(n as u32);
            o.put(out);
        });
        self.frame_bytes += wrote as u64;
        self.frames += 1;
        // This body is the next one's dictionary.
        self.buf.copy_within(self.last..self.last + n, 0);
        self.last = n;
    }

    /// Something not in a frame ([`event`]) at `t` ms.
    pub fn event(&mut self, t: u64, kind: u8, data: &[u8], sink: &mut dyn Sink) {
        let dt = t.saturating_sub(self.t);
        self.t = t;
        record(sink, tag::EVENT, &|o| {
            o.var(dt.min(u64::from(u32::MAX)) as u32);
            o.u8(kind);
            o.put(data);
        });
    }

    /// The end, at `t` ms.
    pub fn end(self, t: u64, sink: &mut dyn Sink) {
        let dt = t.saturating_sub(self.t);
        record(sink, tag::END, &|o| {
            o.var(dt.min(u64::from(u32::MAX)) as u32)
        });
    }

    /// Every font, image, art and picture `f` uses that the recording
    /// hasn't defined yet, defined.
    fn define(&mut self, f: &Frame, pics: PicWords<'_>, sink: &mut dyn Sink) -> Result<(), Stop> {
        for c in f.cmds() {
            match *c {
                Cmd::Text { font, .. } => self.font(font, sink)?,
                Cmd::Image { img, .. } => {
                    self.image(img, sink)?;
                }
                Cmd::Panel { art, .. } => self.art(art, sink)?,
                Cmd::Pic { pic, .. } | Cmd::Cover { pic, .. } | Cmd::Pic16 { pic, .. } => {
                    self.pic(pic, pics, sink);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn font(&mut self, font: &'static Font, sink: &mut dyn Sink) -> Result<(), Stop> {
        let (id, new) = self
            .fonts
            .id(core::ptr::from_ref(font) as usize)
            .ok_or(Stop::TooManyStatics)?;
        if new {
            self.def_bytes += record(sink, tag::FONT, &|o| {
                o.var(u32::from(id));
                body::put_font(font, o);
            }) as u64;
        }
        Ok(())
    }

    fn image(&mut self, img: &'static Image, sink: &mut dyn Sink) -> Result<u16, Stop> {
        let (id, new) = self
            .images
            .id(core::ptr::from_ref(img) as usize)
            .ok_or(Stop::TooManyStatics)?;
        if new {
            self.def_bytes += record(sink, tag::IMAGE, &|o| {
                o.var(u32::from(id));
                body::put_image(img, o);
            }) as u64;
        }
        Ok(id)
    }

    fn art(&mut self, art: &'static PanelArt, sink: &mut dyn Sink) -> Result<(), Stop> {
        if self.arts.find(core::ptr::from_ref(art) as usize).is_some() {
            return Ok(());
        }
        // Its corners first.
        let mut corners = [0u16; 4];
        for (c, img) in corners.iter_mut().zip(art.corners) {
            *c = self.image(img, sink)?;
        }
        let (id, _) = self
            .arts
            .id(core::ptr::from_ref(art) as usize)
            .ok_or(Stop::TooManyStatics)?;
        self.def_bytes += record(sink, tag::ART, &|o| {
            o.var(u32::from(id));
            body::put_art(art, &corners, o);
        }) as u64;
        Ok(())
    }

    /// A picture by its key, its words in parts squeezed.
    fn pic(&mut self, pic: Pic, pics: PicWords<'_>, sink: &mut dyn Sink) {
        let key = pic.key();
        let slot = (key >> 16) as usize % PIC_SLOTS;
        let era = (key & 0xFFFF) + 1;
        if self.pics[slot] == era {
            return;
        }
        let (table, out) = (&mut self.table, &mut self.out);
        let mut bytes = 0usize;
        let mut sent_head = false;
        let ok = pics(pic, &mut |words: &[u32]| {
            bytes += record(sink, tag::PIC, &|o| {
                o.u32(key);
                o.var(u32::from(pic.w));
                o.var(u32::from(pic.h));
                o.var(words.len() as u32);
            });
            sent_head = true;
            let mut raw = [0u8; PIC_PART];
            for part in words.chunks(PIC_PART / 4) {
                for (b, w) in raw.as_chunks_mut::<4>().0.iter_mut().zip(part) {
                    *b = w.to_le_bytes();
                }
                let raw = &raw[..part.len() * 4];
                let mut o = Writer::new(&mut out[..]);
                lz::compress(raw, 0, table, &mut o);
                let n = o.len();
                let squeezed = &out[..n];
                bytes += record(sink, tag::PIC_DATA, &|o| {
                    o.u32(key);
                    o.var(part.len() as u32);
                    o.put(squeezed);
                });
            }
        });
        self.def_bytes += bytes as u64;
        if ok && sent_head {
            self.pics[slot] = era;
        }
    }
}

/// The ids [`body::put`] names fonts, images and arts by.
pub struct Ids<'a> {
    fonts: &'a Seen<FONTS>,
    images: &'a Seen<IMAGES>,
    arts: &'a Seen<ARTS>,
}

impl Ids<'_> {
    fn font(&self, f: &'static Font) -> u16 {
        self.fonts
            .find(core::ptr::from_ref(f) as usize)
            .unwrap_or(u16::MAX)
    }
    fn image(&self, i: &'static Image) -> u16 {
        self.images
            .find(core::ptr::from_ref(i) as usize)
            .unwrap_or(u16::MAX)
    }
    fn art(&self, a: &'static PanelArt) -> u16 {
        self.arts
            .find(core::ptr::from_ref(a) as usize)
            .unwrap_or(u16::MAX)
    }
}

/// One record into `sink`: its tag, its payload's length, the payload
/// `put` writes (written twice: counted, then sent). Its whole size.
fn record(sink: &mut (impl Sink + ?Sized), tag: u8, put: &dyn Fn(&mut dyn Out)) -> usize {
    let mut c = Count::default();
    put(&mut c);
    let mut head = [0u8; 6];
    let mut w = Writer::new(&mut head);
    w.u8(tag);
    w.var(c.0 as u32);
    let h = w.len();
    sink.put(&head[..h]);
    put(&mut To(sink));
    h + c.0
}

#[cfg(test)]
mod tests;
