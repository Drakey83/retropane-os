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

use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use rp_ce_tape::{LONG, Seen, number, sum_on};
pub use rp_ce_tape::{pack, reel};

use super::desk::{Input, Screen};
use super::wave::Heard;
use super::{Machine, Sys};
use crate::windows::Rect;

/// The first bytes, and the format's number.
pub const MAGIC: [u8; 5] = *b"RPOP\x04";
/// The square of a picture kept at once, pixels a side.
const SQUARE: i32 = 16;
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
    /// The frame counter's number; at the left or not; how the picture is
    /// held.
    Count,
}

impl Kind {
    const ALL: [Self; 11] = [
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
        Self::Count,
    ];
}

/// A recording being made.
pub struct Tape {
    /// What is recorded and not yet taken ([`Self::take`]).
    out: Vec<u8>,
    /// The clock as the last record has it, ms, and as it was when what
    /// is recorded was last taken.
    at: u32,
    since: u32,
    /// Pieces stand in line for the card; when it was asked last, ms.
    pub line: bool,
    asked: u32,
    /// The 3D calls' stretches; none while a call has them.
    seen: Option<Seen>,
    /// The sums of the screen's squares as they were last kept, and its
    /// size.
    squares: Vec<(u32, u32)>,
    size: (i32, i32),
    /// What was shown since, and not before when it is taken.
    owed: Option<(Screen, Rect)>,
    next: u32,
    /// What its pictures and the card's writes took of the program, ms.
    pub cost: u32,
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
            since: m.system(Sys::Clock, [0; 4]),
            line: false,
            asked: 0,
            seen: Some(Seen::new()),
            squares: Vec::new(),
            size: (0, 0),
            owed: None,
            next: m.system(Sys::Clock, [0; 4]),
            cost: 0,
        }
    }

    /// The program ends at `now`: when, or one that sat still since its last
    /// picture has no length, and the video leaves it out (WinRAR's window,
    /// 44 s of it, 2026-12-30). A sound that never was is over then: every
    /// LegacySync there is takes its time from that.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn ends(&mut self, now: u32) {
        self.numbers(Kind::Over, now, &[u32::MAX]);
    }

    /// The bytes recorded since the last time.
    pub fn take(&mut self, now: u32) -> Vec<u8> {
        self.since = now;
        // (room for the next piece at once, not grown to it a bit at a time)
        core::mem::replace(&mut self.out, Vec::with_capacity(reel::PIECE + LONG))
    }

    /// Whether what is recorded is to be taken: a piece of it, any left
    /// [`reel::SOON`], or a line for the card to look at, once a ms at most.
    const fn ripe(&self, now: u32) -> bool {
        self.line && now != self.asked || self.whole(now)
    }

    /// Whether there is a piece of it, or any left [`reel::SOON`].
    #[must_use]
    pub const fn whole(&self, now: u32) -> bool {
        self.out.len() >= reel::PIECE
            || !self.out.is_empty() && now.wrapping_sub(self.since) >= reel::SOON
    }

    /// The card is asked at `now`, whether or not it takes anything.
    pub const fn asks(&mut self, now: u32) {
        self.asked = now;
    }

    /// `took` ms went to the recording: no picture until the program had
    /// [`GIVES`] times that, from `at` on.
    const fn took(&mut self, at: u32, took: u32) {
        self.next = at.wrapping_add(GIVES * took);
        self.cost += took;
    }

    fn begin(&mut self, k: Kind, now: u32) {
        let on = now.wrapping_sub(self.at);
        if on.cast_signed() > 0 {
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
    call: Option<RefCell<Seen>>,
    /// The call gave a frame: what the video needs the time of.
    timed: Cell<bool>,
    /// The tape holds a piece for the card.
    ripe: Cell<bool>,
}

impl Taped<'_> {
    /// `f` with the tape and the clock.
    fn tape(&self, f: impl FnOnce(&mut Tape, u32)) {
        let now = self.m.system(Sys::Clock, [0; 4]);
        if let Some(t) = &mut self.m.desk().tape {
            f(t, now);
            self.ripe.set(t.ripe(now));
        }
    }
}

impl Machine for Taped<'_> {
    fn read(&self, at: u32, to: &mut [u8]) {
        self.m.read(at, to);
        if let Some(c) = &self.call {
            c.borrow_mut().told(at, to);
        }
    }
    fn word(&self, at: u32) -> u32 {
        let w = self.m.word(at);
        if let Some(c) = &self.call {
            c.borrow_mut().got.extend_from_slice(&w.to_le_bytes());
        }
        w
    }
    fn lend(&self, at: u32, len: usize, f: &mut dyn FnMut(&[u8])) {
        // (told where they lie, before `f` reads on: no copy of them made)
        self.m.lend(at, len, &mut |b| {
            if let Some(c) = &self.call {
                c.borrow_mut().told(at, b);
            }
            f(b);
        });
    }
    fn told(&self) -> bool {
        self.call.is_some()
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
    fn desk(&self) -> super::desk::Held<'_> {
        self.m.desk()
    }
    fn numbered(&self, n: u32) -> Option<usize> {
        self.m.numbered(n)
    }
    fn number_of(&self, place: usize) -> Option<u32> {
        self.m.number_of(place)
    }
    fn wake(&self, place: usize) {
        self.m.wake(place);
    }
    fn nap(&self, ms: u32) {
        // (at rest: what was shown last and not taken)
        self.owed();
        self.m.nap(ms);
    }
    fn input(&self) -> Option<Input> {
        self.m.input()
    }
    fn screen(&self) -> (i32, i32) {
        self.m.screen()
    }
    fn held(&self, way: u32) {
        self.timed.set(true);
        self.m.held(way);
    }
    fn way(&self) -> u32 {
        self.m.way()
    }
    fn tag(&self, x: i32, y: i32, row: &[u16]) {
        self.m.tag(x, y, row);
    }
    fn down(&self) {
        self.m.down();
    }
    fn show(&self, s: Screen, part: Rect) {
        self.m.show(s, part);
        self.tape(|t, _| {
            let had = t.owed.filter(|o| (o.0.w, o.0.h) == (s.w, s.h));
            t.owed = Some((s, had.map_or(part, |o| o.1.around(part))));
        });
    }
    fn counted(&self, fps: u32) {
        let (left, way) = (self.m.fps_left().into(), self.m.way());
        self.tape(|t, now| t.numbers(Kind::Count, now, &[fps, left, way]));
    }
    fn seen(&self) {
        // (after the counter's tag: before it, the glass stood without one
        // while the squares were taken, and the tag flashed)
        self.owed();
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
    fn pour(&self, words: &[u32]) -> usize {
        // (the tape has the calls, not the frame: the chip draws beside the
        // game as ever. Left to the trait's own answer, 0, it began each
        // frame of a recording only when the game had ended it)
        self.m.pour(words)
    }
    fn copy(&self, to: u32, from: u32, len: u32) {
        self.m.copy(to, from, len);
    }
    fn shows_fps(&self) -> bool {
        self.m.shows_fps()
    }
    fn fps_left(&self) -> bool {
        self.m.fps_left()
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

/// How many times what a picture took the program has to itself after it: a
/// tenth of its time at most goes to them (a quarter until 2026-12-30).
const GIVES: u32 = 9;

impl Taped<'_> {
    /// What was shown and isn't on the tape, once it may be.
    ///
    /// Iterate: a recorder that takes every picture of a game whose picture
    /// is 600 KB makes the game wait for it (Duke Nukem 3D went from 30
    /// pictures a second to 2 in the emulator). This one measures what a
    /// picture takes and leaves the game [`GIVES`] times as long after it: the
    /// recording has fewer pictures, the game goes on.
    fn owed(&self) {
        let mut due = None;
        self.tape(|t, now| {
            if t.owed.is_some() && now.wrapping_sub(t.next).cast_signed() >= 0 {
                due = t.owed.take().map(|o| (o, now));
            }
        });
        if let Some(((s, part), from)) = due {
            self.squares(s, part);
            self.tape(|t, now| t.took(now, now.wrapping_sub(from)));
        }
    }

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
        let (l, r) = (part.l.max(0) / SQUARE, over(part.r.min(s.w)));
        // (a row of squares read at once: the screen's memory is slow to
        // reach and quick to go on in)
        let from = l * SQUARE;
        let pitch = 2 * (r * SQUARE).min(s.w).saturating_sub(from).max(0) as usize;
        let mut band = alloc::vec![0u8; pitch * SQUARE as usize];
        for y in part.t.max(0) / SQUARE..over(part.b.min(s.h)) {
            let rows = (s.h - y * SQUARE).min(SQUARE) as usize;
            for (k, row) in band.chunks_mut(pitch.max(1)).take(rows).enumerate() {
                let at = (y * SQUARE + k as i32) * s.w + from;
                self.m.read(s.at + 2 * at.cast_unsigned(), row);
            }
            for x in l..r {
                let wide = 2 * (s.w - x * SQUARE).min(SQUARE) as usize;
                let first = 2 * ((x - l) * SQUARE) as usize;
                let its = || (0..rows).map(move |k| k * pitch + first..k * pitch + first + wide);
                let len = (rows * wide) as u32;
                let now = its().fold((len, !len), |q, r| sum_on(q, &band[r]));
                let k = (y * across + x) as usize;
                if had[k] != now {
                    had[k] = now;
                    n += 1;
                    number(&mut out, k as u32);
                    its().for_each(|r| out.extend_from_slice(&band[r]));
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

/// `f`, the sound's own thread at work, on machine `m` while a recording runs.
/// The card is left to the program's next call, so that no write holds the
/// sound up; a program that makes none for long is not waited for.
pub fn beside(m: &dyn Machine, f: &dyn Fn(&dyn Machine)) {
    const MOST: usize = 4 * reel::PIECE;
    f(&Taped {
        m,
        call: None,
        timed: Cell::new(false),
        ripe: Cell::new(false),
    });
    let full = m.desk().tape.as_ref().is_some_and(|t| t.out.len() >= MOST);
    if full {
        m.reel();
    }
}

/// `f` on machine `m` while a recording runs, `solid` its place among the 3D
/// functions if it is one.
pub fn taped(m: &dyn Machine, solid: Option<usize>, f: impl FnOnce(&dyn Machine) -> u64) -> u64 {
    let seen = if solid.is_some() {
        let mut seen = m.desk().tape.as_mut().and_then(|t| t.seen.take());
        seen.iter_mut().for_each(Seen::begin);
        seen
    } else {
        None
    };
    let on = Taped {
        m,
        call: seen.map(RefCell::new),
        timed: Cell::new(false),
        ripe: Cell::new(false),
    };
    let r = f(&on);
    let mut ripe = on.ripe.get();
    if let (Some(which), Some(c)) = (solid, on.call) {
        let mut seen = c.into_inner();
        // (the clock is read once a frame, not five thousand times)
        let now = (on.timed.get()).then(|| m.system(Sys::Clock, [0; 4]));
        if let Some(t) = &mut m.desk().tape {
            let len = seen.got.len() as u32;
            t.numbers(Kind::Call, now.unwrap_or(t.at), &[which as u32, len]);
            t.out.append(&mut seen.got);
            t.seen = Some(seen);
            ripe = match now {
                Some(now) => t.ripe(now),
                None => t.out.len() >= reel::PIECE,
            };
        }
    } else if !ripe {
        // (a program at rest: what it did last goes to the card too)
        let now = m.system(Sys::Clock, [0; 4]);
        ripe = m.desk().tape.as_ref().is_some_and(|t| t.ripe(now));
    }
    // (the call answered and nothing held: the card may take its time)
    if ripe {
        // (the card's time counts as the picture's: left out, a game whose whole
        // picture changes, Duke Nukem 3D, went from 9 pictures a second to 3)
        let clock = || m.system(Sys::Clock, [0; 4]);
        let from = clock();
        m.reel();
        let took = clock().wrapping_sub(from);
        if let Some(t) = &mut m.desk().tape {
            t.took(t.next, took);
        }
    }
    r
}

#[cfg(any(test, not(target_os = "none")))]
pub mod play;

#[cfg(test)]
mod tests;
