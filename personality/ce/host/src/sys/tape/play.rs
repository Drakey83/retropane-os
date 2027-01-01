//! A recording played on the PC: the 3D calls answered by the same functions
//! as on the X51v, their reads from the tape.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

use super::super::desk::{Desk, Input, Screen};
use super::super::wave::Heard;
use super::super::{Cx, Machine, Sys, gles};
use super::{Kind, LONG, MAGIC, SQUARE, WIDE};
use crate::windows::Rect;
use rp_ce_tape::Near;

/// What a recording gives, in its order, each at the ms it says.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(missing_docs, reason = "each is a Machine method's own words")]
pub enum Event {
    /// Texels into the 3D memory; a frame's words, drawn and shown.
    Texels(u32, Vec<u16>),
    Frame(Vec<u32>),
    /// The program's screen, whole: how wide, its pixels.
    Picture(u32, Vec<u16>),
    Voice {
        v: u32,
        rate: u32,
        channels: u32,
    },
    Say(u32, Vec<i16>),
    Loud(u32, u32),
    Hold(u32, bool),
    Over(u32),
    /// A row of the picture over the program's; that one shown, or not.
    Row(usize, Vec<u16>),
    Front(bool),
    /// The frame counter's number from now on; at the left; how it is held.
    Count(u32, bool, u32),
}

/// The counter's tag, to be put over a video's picture.
pub use super::super::fps::Art;

/// The tag's art, drawn as on the X51v.
#[must_use]
pub fn counter() -> Art {
    let m = Played::new((480, 640), None, false, true);
    Art::new(&Cx::new(&m, 0))
}

/// A tape that isn't one, or is damaged: where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bad(pub usize);

/// The format before [`MAGIC`]'s.
const BEFORE: [u8; 5] = *b"RPOP\x03";

struct Bytes<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    fn some(&mut self, n: usize) -> Result<&'a [u8], Bad> {
        let to = self.at.checked_add(n).ok_or(Bad(self.at))?;
        let s = self.b.get(self.at..to).ok_or(Bad(self.at))?;
        self.at = to;
        Ok(s)
    }
    fn number(&mut self) -> Result<u32, Bad> {
        let (from, mut n) = (self.at, 0);
        for k in 0..5 {
            let b = self.some(1)?[0];
            n |= u32::from(b & 127) << (7 * k);
            if b < 128 {
                return Ok(n);
            }
        }
        Err(Bad(from))
    }
    fn halves(&mut self, n: usize) -> Result<Vec<u16>, Bad> {
        let b = self.some(n.checked_mul(2).ok_or(Bad(self.at))?)?;
        let two = b.as_chunks().0.iter();
        Ok(two.map(|&w| u16::from_le_bytes(w)).collect())
    }
}

/// Where a call read, and the stretches that lay there.
type Lay = (Near, [(u32, Vec<u8>); 4]);

/// The program as the tape has it: it only answers what a 3D call reads.
struct Played<'a> {
    screen: (i32, i32),
    solid: Option<(u32, u32)>,
    desk: RefCell<Box<Desk>>,
    /// The call's bytes, whether they answered all it read, and every
    /// stretch so far.
    call: RefCell<(Bytes<'a>, bool)>,
    seen: RefCell<Vec<&'a [u8]>>,
    /// Where the call read, and what lay there. None: a recording from
    /// before 2026-12-30, each stretch whole every time it was read.
    near: RefCell<Option<Lay>>,
    got: RefCell<Vec<Event>>,
    /// The 3D memory's texels as far as any were given, for a call that
    /// reads them back.
    texels: RefCell<Vec<u16>>,
}

impl Played<'_> {
    fn new(screen: (i32, i32), solid: Option<(u32, u32)>, model: bool, four: bool) -> Self {
        Self {
            screen,
            solid,
            desk: RefCell::new(Box::new(Desk {
                for_the_model: Some(model),
                ..Desk::default()
            })),
            call: RefCell::new((Bytes { b: &[], at: 0 }, true)),
            seen: RefCell::default(),
            near: RefCell::new(four.then(Default::default)),
            got: RefCell::default(),
            texels: RefCell::default(),
        }
    }

    /// `to.len()` bytes read at `at`, as [`rp_ce_tape::Seen::told`] has them.
    fn answer(&self, at: u32, to: &mut [u8]) -> Result<(), Bad> {
        let mut near = self.near.borrow_mut();
        let Some((near, had)) = near.as_mut().filter(|_| to.len() >= LONG) else {
            return self.next(to);
        };
        let (k, from, end) = near.read(at, to.len());
        let had = &mut had[k];
        self.next(&mut to[..from])?;
        self.next(&mut to[end..])?;
        if from == to.len() {
            *had = (at, to.to_vec());
            return Ok(());
        }
        let first = (at + from as u32 - had.0) as usize;
        let known = had.1.get(first..first + end - from).ok_or(Bad(0))?;
        to[from..end].copy_from_slice(known);
        had.1.splice(..0, to[..from].iter().copied());
        had.1.extend_from_slice(&to[end..]);
        had.0 = had.0.min(at);
        Ok(())
    }

    fn next(&self, to: &mut [u8]) -> Result<(), Bad> {
        let (b, _) = &mut *self.call.borrow_mut();
        let from = if to.len() < LONG {
            b.some(to.len())?
        } else {
            let mut seen = self.seen.borrow_mut();
            match b.number()? {
                0 => {
                    let new = b.some(to.len())?;
                    seen.push(new);
                    new
                }
                n => seen.get(n as usize - 1).ok_or(Bad(b.at))?,
            }
        };
        if from.len() != to.len() {
            return Err(Bad(b.at));
        }
        to.copy_from_slice(from);
        Ok(())
    }
}

impl Machine for Played<'_> {
    fn read(&self, at: u32, to: &mut [u8]) {
        if self.answer(at, to).is_err() {
            to.fill(0);
            self.call.borrow_mut().1 = false;
        }
        #[cfg(test)]
        super::tests::AGAIN.with(|a| {
            if let Some(s) = &mut *a.borrow_mut() {
                s.told(at, to);
            }
        });
        #[cfg(test)]
        super::tests::SPENT.with(|s| s.borrow_mut().read(to));
    }
    fn told(&self) -> bool {
        true
    }
    fn write(&self, _: u32, _: &[u8]) {}
    fn bytes(&self, _: u32, _: usize, _: &mut dyn FnMut(&mut [u8])) {}
    fn call(&self, _: u32, _: [u32; 4]) -> u32 {
        0
    }
    fn system(&self, _: Sys, _: [u32; 4]) -> u32 {
        // (no clock on a tape: for that look, one of 27 frames a second)
        static NOW: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
        if self.shows_fps() {
            NOW.fetch_add(37, core::sync::atomic::Ordering::Relaxed)
        } else {
            0
        }
    }
    fn error(&self, _: u32) {}
    fn exit(&self, code: u32) -> ! {
        // (only a machine that breaks its word gets here: this one doesn't)
        panic!("a recording's call ended the program: {code:#x}")
    }
    fn thread(&self) -> usize {
        0
    }
    fn desk(&self) -> super::super::desk::Held<'_> {
        core::cell::RefMut::map(self.desk.borrow_mut(), |d| &mut **d)
    }
    fn wake(&self, _: usize) {}
    fn nap(&self, _: u32) {}
    fn input(&self) -> Option<Input> {
        None
    }
    fn screen(&self) -> (i32, i32) {
        self.screen
    }
    fn show(&self, _: Screen, _: Rect) {}
    fn voice(&self, _: u32, _: u32) -> Option<u32> {
        None
    }
    fn voice_end(&self, _: u32) {}
    fn voice_loud(&self, _: u32, _: u32) {}
    fn voice_hold(&self, _: u32, _: bool) {}
    fn heard(&self, _: u32) -> Heard {
        Heard { room: 0, played: 0 }
    }
    fn say(&self, _: u32, _: &[i16]) {}
    fn mix(&self) -> u32 {
        0
    }
    fn keep_going(&self) -> bool {
        false
    }
    fn solid(&self) -> Option<(u32, u32)> {
        self.solid
    }
    fn texels_back(&self, at: u32, to: &mut [u16]) {
        let all = self.texels.borrow();
        let from = all.get(at as usize / 2..).unwrap_or_default();
        to.iter_mut().zip(from).for_each(|(t, v)| *t = *v);
    }
    fn texels(&self, at: u32, texels: &[u16]) {
        // (no chip has more: a damaged tape asks for no more either)
        let (from, end) = (at as usize / 2, at as usize / 2 + texels.len());
        if end <= 8 << 20 {
            let mut all = self.texels.borrow_mut();
            if all.len() < end {
                all.resize(end, 0);
            }
            all[from..end].copy_from_slice(texels);
        }
        let e = Event::Texels(at, texels.to_vec());
        self.got.borrow_mut().push(e);
    }
    fn frame(&self, words: &[u32]) {
        self.got.borrow_mut().push(Event::Frame(words.to_vec()));
    }
    // (a look at the counter on the PC: `RP_SHOW_FPS=1` as this is built)
    fn shows_fps(&self) -> bool {
        option_env!("RP_SHOW_FPS").is_some()
    }
    fn drawn(&self) {}
    fn glass(&self, _: usize, _: &mut [u16]) {}
    fn over(&self, _: usize, _: &[u16]) {}
    fn front(&self, _: bool) {}
    fn note(&self, _: &str, _: u32) {}
    fn taping(&self) -> bool {
        false
    }
    fn reel(&self) {}
}

/// Plays `tape`, each thing it gives told to `told` with its time from the
/// start, ms. A tape cut short (the card full, the battery out) plays to
/// where it was cut, and says where.
///
/// # Errors
/// Not a tape, or damaged from there on.
pub fn play(tape: &[u8], told: &mut dyn FnMut(u32, Event)) -> Result<(), Bad> {
    let mut b = Bytes { b: tape, at: 0 };
    let four = b.some(MAGIC.len())? == MAGIC;
    if !four && !tape.starts_with(&BEFORE) {
        return Err(Bad(0));
    }
    let (w, h) = (b.number()?, b.number()?);
    let (base, room) = (b.number()?, b.number()?);
    let for_the_model = b.number()? != 0;
    if w.max(h) > 2048 {
        return Err(Bad(MAGIC.len()));
    }
    let m = Played::new(
        (w.cast_signed(), h.cast_signed()),
        (room > 0).then_some((base, room)),
        for_the_model,
        four,
    );
    let mut now = 0u32;
    let mut picture = (0, Vec::new());
    while b.at < tape.len() {
        let from = b.at;
        let k = b.some(1)?[0];
        let kind = Kind::ALL.iter().find(|&&a| a as u8 == k);
        let event = match kind.ok_or(Bad(from))? {
            Kind::Time => {
                now = now.wrapping_add(b.number()?);
                continue;
            }
            Kind::Call => {
                let (which, n) = (b.number()? as usize, b.number()? as usize);
                let f = gles::FUNS.get(which).ok_or(Bad(from))?;
                *m.call.borrow_mut() = (
                    Bytes {
                        b: b.some(n)?,
                        at: 0,
                    },
                    true,
                );
                #[cfg(test)]
                super::tests::AGAIN.with(|a| {
                    a.borrow_mut().iter_mut().for_each(|s| s.begin());
                });
                if let Some((near, _)) = &mut *m.near.borrow_mut() {
                    *near = Near::default();
                }
                #[cfg(test)]
                super::tests::SPENT.with(|s| s.borrow_mut().call(which, n));
                f(&Cx::new(&m, 0));
                for e in m.got.take() {
                    told(now, e);
                }
                // (it read what it read on the X51v, or it isn't the same
                // call any more)
                let c = m.call.borrow();
                if !c.1 || c.0.at != n {
                    return Err(Bad(from));
                }
                continue;
            }
            Kind::Show => {
                let (w, h, n) = (b.number()?, b.number()?, b.number()?);
                if w == 0 || w > 2048 || h > 2048 {
                    return Err(Bad(from));
                }
                if picture.0 != w || picture.1.len() != (w * h) as usize {
                    picture = (w, vec![0; (w * h) as usize]);
                }
                squares(&mut b, &mut picture.1, (w as usize, h as usize), n)?;
                Event::Picture(w, picture.1.clone())
            }
            Kind::Voice => Event::Voice {
                v: b.number()?,
                rate: b.number()?,
                channels: b.number()?,
            },
            Kind::Say => {
                let (v, n) = (b.number()?, b.number()? as usize);
                let s = b.halves(n)?;
                Event::Say(v, s.into_iter().map(u16::cast_signed).collect())
            }
            Kind::Loud => Event::Loud(b.number()?, b.number()?),
            Kind::Hold => Event::Hold(b.number()?, b.number()? != 0),
            Kind::Over => Event::Over(b.number()?),
            Kind::Row => Event::Row(b.number()? as usize, b.halves(WIDE)?),
            Kind::Front => Event::Front(b.number()? != 0),
            Kind::Count => Event::Count(b.number()?, b.number()? != 0, b.number()?),
        };
        told(now, event);
    }
    Ok(())
}

fn squares(b: &mut Bytes<'_>, to: &mut [u16], (w, h): (usize, usize), n: u32) -> Result<(), Bad> {
    let side = SQUARE as usize;
    let across = w.div_ceil(side);
    for _ in 0..n {
        let k = b.number()? as usize;
        let (x, y) = (k % across * side, k / across * side);
        if y >= h {
            return Err(Bad(b.at));
        }
        let wide = (w - x).min(side);
        for row in y..(y + side).min(h) {
            to[row * w + x..][..wide].copy_from_slice(&b.halves(wide)?);
        }
    }
    Ok(())
}
