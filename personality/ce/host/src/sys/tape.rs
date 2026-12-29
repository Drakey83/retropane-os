//! A recording of an old program: what it asks the 2700G for, what it puts
//! on the glass and what it gives the sound, taken at the one door every
//! program's calls go through, so none needs work of its own.
//!
//! Iterate: the usual recorder encodes the finished picture and the mixed
//! sound (Game Bar, ShadowPlay), which this CPU can't do beside a game; the
//! usual tracer of a 3D library (apitrace) writes one record for each kind of
//! call, by hand. Here a 3D call is kept as what it *read*: its arguments
//! and the corners and texels it took from the program's memory. The PC runs
//! the same functions ([`play`]) and answers those reads, so no call has code
//! of its own here or there, and what a frame's corners become is worked out
//! again on the PC, not stored. A stretch read before (a wall's corners, the
//! same each frame) is two or three bytes. A 2D program's picture is kept in
//! squares, only those whose pixels changed, found by a sum of each and not
//! by keeping the last picture beside the new one.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use super::desk::{Desk, Input, Screen};
use super::wave::Heard;
use super::{Machine, Sys};
use crate::windows::Rect;

/// The first bytes, and the format's number.
pub const MAGIC: [u8; 5] = *b"RPOP\x03";
/// The square of a picture kept at once, pixels a side.
const SQUARE: i32 = 16;
/// Reads from this many bytes on are looked for among those before.
const LONG: usize = 64;
/// How many of those are remembered.
const SEEN: usize = 1 << 11;
/// Rows of the picture over it kept at once.
const WIDE: usize = 480;

/// How many squares `n` pixels touch.
const fn over(n: i32) -> i32 {
    (n + SQUARE - 1) / SQUARE
}

/// What a record is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Kind {
    /// The clock went on by so many ms.
    Time = 1,
    /// A 3D call: which, its bytes' length, what it read.
    Call,
    /// Squares of the screen: how wide and high it is, how many, then each
    /// one's number and pixels.
    Show,
    /// A stream of sound: its rate and channels; its handle.
    Voice,
    /// A stream's samples.
    Say,
    /// How loud a stream is; that it stands still (or not); its end.
    Loud,
    Hold,
    Over,
    /// A row of the picture over the program's; it shown or not.
    Row,
    Front,
}

impl Kind {
    const ALL: [Self; 10] = [
        Self::Time,
        Self::Call,
        Self::Show,
        Self::Voice,
        Self::Say,
        Self::Loud,
        Self::Hold,
        Self::Over,
        Self::Row,
        Self::Front,
    ];
}

fn number(to: &mut Vec<u8>, mut n: u32) {
    while n > 127 {
        to.push(n as u8 | 128);
        n >>= 7;
    }
    to.push(n as u8);
}

/// Two sums of `b`, by words: they take both to agree.
fn sum(b: &[u8]) -> (u32, u32) {
    let (mut p, mut q) = (b.len() as u32, !(b.len() as u32));
    let (words, rest) = b.as_chunks::<4>();
    let mut on = |w: u32| {
        p = (p.rotate_left(5) ^ w).wrapping_mul(0x9E37_79B1);
        q = (q ^ w).wrapping_mul(0x85EB_CA6B).rotate_left(13);
    };
    words.iter().for_each(|&w| on(u32::from_le_bytes(w)));
    rest.iter().for_each(|&b| on(b.into()));
    (p ^ p >> 15, q ^ q >> 16)
}

/// The stretches kept already: the sums of each, and its number.
struct Seen {
    all: Box<[(u32, u32, u32)]>,
    count: u32,
}

impl Seen {
    fn new() -> Self {
        Self {
            all: alloc::vec![(0, 0, 0); SEEN].into(),
            count: 0,
        }
    }

    /// `b` as its number, or as it is where it is new: 0, then its bytes,
    /// and it has the next number.
    fn put(&mut self, b: &[u8], to: &mut Vec<u8>) {
        let (p, q) = sum(b);
        let at = &mut self.all[p as usize % SEEN];
        if at.2 != 0 && (at.0, at.1) == (p, q) {
            return number(to, at.2);
        }
        self.count += 1;
        *at = (p, q, self.count);
        to.push(0);
        to.extend_from_slice(b);
    }
}

/// A recording being made.
pub struct Tape {
    /// What is recorded and not yet taken ([`Self::take`]).
    out: Vec<u8>,
    /// The clock as the last record has it, ms.
    at: u32,
    /// The 3D calls' stretches; none while a call has them.
    seen: Option<Seen>,
    /// The sums of the screen's squares as they were last kept, and its
    /// size.
    squares: Vec<(u32, u32)>,
    size: (i32, i32),
}

impl Tape {
    /// It begins, on a machine with this screen and 3D memory.
    #[must_use]
    pub fn new(m: &dyn Machine) -> Self {
        let mut out = Vec::from(MAGIC);
        let (w, h) = m.screen();
        let (base, room) = m.solid().unwrap_or((0, 0));
        // (the emulator's build reads packed pictures its own way: the PC, told,
        // does the same)
        let model = u32::from(rp_ce_gles::FOR_THE_MODEL);
        for n in [w.cast_unsigned(), h.cast_unsigned(), base, room, model] {
            number(&mut out, n);
        }
        Self {
            out,
            at: m.system(Sys::Clock, [0; 4]),
            seen: Some(Seen::new()),
            squares: Vec::new(),
            size: (0, 0),
        }
    }

    /// The bytes recorded since the last time.
    pub fn take(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.out)
    }

    fn begin(&mut self, k: Kind, now: u32) {
        let on = now.wrapping_sub(self.at);
        if on > 0 {
            self.out.push(Kind::Time as u8);
            number(&mut self.out, on);
            self.at = now;
        }
        self.out.push(k as u8);
    }

    fn numbers(&mut self, k: Kind, now: u32, n: &[u32]) {
        self.begin(k, now);
        n.iter().for_each(|&n| number(&mut self.out, n));
    }
}

/// The machine while a recording runs: what a program shows, says and draws
/// goes on the tape as it goes to the device.
struct Taped<'a> {
    m: &'a dyn Machine,
    /// A 3D call's reads.
    call: Option<RefCell<(Seen, Vec<u8>)>>,
    /// The tape holds a piece for the card.
    ripe: Cell<bool>,
}

impl Taped<'_> {
    /// `f` with the tape and the clock.
    fn tape(&self, f: impl FnOnce(&mut Tape, u32)) {
        let now = self.m.system(Sys::Clock, [0; 4]);
        let mut f = Some(f);
        self.m.desk(&mut |d| {
            if let (Some(t), Some(f)) = (&mut d.tape, f.take()) {
                f(t, now);
                self.ripe.set(t.out.len() >= reel::PIECE);
            }
        });
    }
}

impl Machine for Taped<'_> {
    fn read(&self, at: u32, to: &mut [u8]) {
        self.m.read(at, to);
        if let Some(c) = &self.call {
            let (seen, out) = &mut *c.borrow_mut();
            if to.len() < LONG {
                out.extend_from_slice(to);
            } else {
                seen.put(to, out);
            }
        }
    }
    fn write(&self, at: u32, from: &[u8]) {
        self.m.write(at, from);
    }
    fn bytes(&self, at: u32, len: usize, f: &mut dyn FnMut(&mut [u8])) {
        self.m.bytes(at, len, f);
    }
    fn call(&self, f: u32, a: [u32; 4]) -> u32 {
        self.m.call(f, a)
    }
    fn system(&self, which: Sys, a: [u32; 4]) -> u32 {
        self.m.system(which, a)
    }
    fn error(&self, e: u32) {
        self.m.error(e);
    }
    fn exit(&self, code: u32) -> ! {
        self.m.exit(code)
    }
    fn thread(&self) -> usize {
        self.m.thread()
    }
    fn desk(&self, f: &mut dyn FnMut(&mut Desk)) {
        self.m.desk(f);
    }
    fn wake(&self, place: usize) {
        self.m.wake(place);
    }
    fn nap(&self, ms: u32) {
        self.m.nap(ms);
    }
    fn input(&self) -> Option<Input> {
        self.m.input()
    }
    fn screen(&self) -> (i32, i32) {
        self.m.screen()
    }
    fn show(&self, s: Screen, part: Rect) {
        self.m.show(s, part);
        self.squares(s, part);
    }
    fn voice(&self, rate: u32, channels: u32) -> Option<u32> {
        let v = self.m.voice(rate, channels)?;
        self.tape(|t, now| t.numbers(Kind::Voice, now, &[v, rate, channels]));
        Some(v)
    }
    fn voice_end(&self, v: u32) {
        self.m.voice_end(v);
        self.tape(|t, now| t.numbers(Kind::Over, now, &[v]));
    }
    fn voice_loud(&self, v: u32, loud: u32) {
        self.m.voice_loud(v, loud);
        self.tape(|t, now| t.numbers(Kind::Loud, now, &[v, loud]));
    }
    fn voice_hold(&self, v: u32, still: bool) {
        self.m.voice_hold(v, still);
        self.tape(|t, now| t.numbers(Kind::Hold, now, &[v, still.into()]));
    }
    fn heard(&self, v: u32) -> Heard {
        self.m.heard(v)
    }
    fn say(&self, v: u32, samples: &[i16]) {
        self.m.say(v, samples);
        self.tape(|t, now| {
            t.numbers(Kind::Say, now, &[v, samples.len() as u32]);
            t.out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        });
    }
    fn mix(&self) -> u32 {
        self.m.mix()
    }
    fn keep_going(&self) -> bool {
        self.m.keep_going()
    }
    fn solid(&self) -> Option<(u32, u32)> {
        self.m.solid()
    }
    fn texels(&self, at: u32, texels: &[u16]) {
        self.m.texels(at, texels);
    }
    fn texels_back(&self, at: u32, to: &mut [u16]) {
        self.m.texels_back(at, to);
    }
    fn frame(&self, words: &[u32]) {
        self.m.frame(words);
    }
    fn drawn(&self) {
        self.m.drawn();
    }
    fn glass(&self, y: usize, to: &mut [u16]) {
        self.m.glass(y, to);
    }
    fn over(&self, y: usize, row: &[u16]) {
        self.m.over(y, row);
        self.tape(|t, now| {
            t.numbers(Kind::Row, now, &[y as u32]);
            t.out.extend(row.iter().flat_map(|p| p.to_le_bytes()));
        });
    }
    fn front(&self, on: bool) {
        self.m.front(on);
        self.tape(|t, now| t.numbers(Kind::Front, now, &[on.into()]));
    }
    fn note(&self, what: &str, n: u32) {
        self.m.note(what, n);
    }
    fn taping(&self) -> bool {
        true
    }
    fn reel(&self) {
        self.m.reel();
    }
}

impl Taped<'_> {
    /// The squares of `part` that aren't as they were.
    fn squares(&self, s: Screen, part: Rect) {
        let (across, down) = (over(s.w), over(s.h));
        // (taken meanwhile, as the program's memory is read)
        let mut had = Vec::new();
        self.tape(|t, _| {
            if t.size == (s.w, s.h) {
                had = core::mem::take(&mut t.squares);
            }
        });
        had.resize((across * down) as usize, (0, 0));
        let (mut out, mut n) = (Vec::new(), 0);
        let mut b = Vec::with_capacity((2 * SQUARE * SQUARE) as usize);
        let ends = (part.r.min(s.w), part.b.min(s.h));
        for y in part.t.max(0) / SQUARE..over(ends.1) {
            for x in part.l.max(0) / SQUARE..over(ends.0) {
                b.clear();
                let wide = (s.w - x * SQUARE).min(SQUARE) * 2;
                for row in y * SQUARE..((y + 1) * SQUARE).min(s.h) {
                    let at = s.at + 2 * (row * s.w + x * SQUARE).cast_unsigned();
                    let from = b.len();
                    b.resize(from + wide as usize, 0);
                    self.m.read(at, &mut b[from..]);
                }
                let k = (y * across + x) as usize;
                let now = sum(&b);
                if had[k] != now {
                    had[k] = now;
                    n += 1;
                    number(&mut out, k as u32);
                    out.extend_from_slice(&b);
                }
            }
        }
        self.tape(|t, now| {
            if n > 0 {
                let (w, h) = (s.w.cast_unsigned(), s.h.cast_unsigned());
                t.numbers(Kind::Show, now, &[w, h, n]);
                t.out.append(&mut out);
            }
            (t.squares, t.size) = (had, (s.w, s.h));
        });
    }
}

/// `f` on machine `m` while a recording runs, `solid` its place among the 3D
/// functions if it is one.
pub fn taped(m: &dyn Machine, solid: Option<usize>, f: impl FnOnce(&dyn Machine) -> u64) -> u64 {
    let mut seen = None;
    if solid.is_some() {
        m.desk(&mut |d| seen = d.tape.as_mut().and_then(|t| t.seen.take()));
    }
    let on = Taped {
        m,
        call: seen.map(|s| RefCell::new((s, Vec::new()))),
        ripe: Cell::new(false),
    };
    let r = f(&on);
    let mut ripe = on.ripe.get();
    if let (Some(which), Some(c)) = (solid, on.call) {
        let (seen, mut got) = c.into_inner();
        let on = Taped {
            m,
            call: None,
            ripe: Cell::new(false),
        };
        on.tape(|t, now| {
            t.numbers(Kind::Call, now, &[which as u32, got.len() as u32]);
            t.out.append(&mut got);
            t.seen = Some(seen);
        });
        ripe = on.ripe.get();
    }
    // (the call answered and nothing held: the card may take its time)
    if ripe {
        m.reel();
    }
    r
}

pub mod reel;

#[cfg(any(test, not(target_os = "none")))]
pub mod play;

#[cfg(test)]
mod tests;
