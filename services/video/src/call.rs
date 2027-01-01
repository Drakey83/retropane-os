//! The engine as a program of its own, behind the wall (R1111, ADR-0042
//! rule 10): what the shell asks of it ([`Op`], [`Reply`]), what it asks
//! back while it answers ([`Program`]'s side), and the shell's checks on
//! that ([`Desk`]).
//!
//! A film's file is parsed here and nowhere else: whatever a damaged or
//! hostile one does to the parser, it does to this program's own memory.
//! And the program has no way to the decoder but words the shell passes on
//! once it has looked at each: the frames are the film's own (the program
//! knows them by number, never by address), a macroblock lies inside its
//! frame, and no word is one the engine has no use for. So no film can
//! point the 2700G, a bus master, at anything else.
//!
//! Everything crosses in one block of the program's memory, its [`Mail`],
//! by the kernel's copies with the program's own rights; what comes back
//! is words, checked, never a value trusted.

use core::cell::RefCell;

use rp_drv_mved::{
    Decode, Frame420, JobError, mc,
    unit::{Fault, Fed, Port, Queue, Unit},
};
use rp_mpeg4::{Error as Refusal, Macroblock, Refused};

use crate::{
    ahead::Fetch,
    clip::{self, Clip, Coding, Source},
    draw::{Frames, Painter, Ready, Turn, macroblock},
    play::{Counts, Drawn, MOST_FRAMES, Player, Stop},
};

/// The mail's parts, by their first bytes.
pub mod mail {
    /// The op's words.
    pub const OP: usize = 0;
    /// The answer's.
    pub const REPLY: usize = 64;
    /// The file's bytes as they were last read.
    pub const FILE: usize = 256;
    /// The decoder's words on their way out, or the sound.
    pub const OUT: usize = FILE + super::WINDOW;
    /// The whole of it.
    pub const LEN: usize = OUT + super::OUT;
}

/// Bytes of the film's file read at a time: a card's half cluster.
pub const WINDOW: usize = 16 * 1024;
/// Bytes of words, or of sound, handed over at a time.
pub const OUT: usize = 4 * 1024;

/// What crosses, in the program's own memory.
pub type Mail = [u8; mail::LEN];

/// The mail as the program holds it: borrowed only between requests, as
/// the shell copies in and out of it during one.
pub type Shared = RefCell<&'static mut Mail>;

/// Bytes of the film read ahead: three seconds of a film as big as the
/// decoder can keep up with (1 Mbit/s), ten of a usual one. A film whose
/// pictures the CPU makes keeps them here too, 255 KB for one of 320 x 240,
/// and a Windows Media film's sound has 48 KB of its own: 1.3 seconds of
/// such a film's pictures are left at 110 KB a second. (1 KB short of 448, so
/// that the program's memory ends within its page.)
pub const RING: usize = 447 * 1024;

/// Memory made in place in the program's `.bss`, never on its stack.
///
/// On a cache line: a film's pictures are drawn in it, and the media unit
/// takes only rows that start on a multiple of eight. On a word it did none
/// of their blocks on the X51v (at 4 past one; 2026-12-31), while every
/// check on the PC, its memory better placed, said it did them all.
#[repr(C, align(32))]
pub struct Block<const N: usize> {
    /// The bytes.
    pub bytes: [u8; N],
}

impl<const N: usize> Block<N> {
    /// Zeroed, straight into `m`.
    pub fn make(m: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(m, Block { bytes: @each 0 })
    }
}

/// The program's opening record: its shapes, and where it leaves its
/// mail's address (the third word).
pub const OPENING_WORDS: usize = 4;

/// The record as this build writes it: a program built from other sources
/// refuses to open.
#[must_use]
pub const fn opening() -> [u32; OPENING_WORDS] {
    [mail::LEN as u32, VERSION, 0, UNIT]
}

/// The opening's last word: the shell lends the media unit for each call
/// (an older shell's 0: the program does without).
pub const UNIT: u32 = 1;

/// Counted up with each change of what crosses, of which films are taken
/// and of how they are judged: the shell opens no other program, and looks
/// again at every film one of another number refused. 2 (kit 22): seeks to
/// a key picture, looks in four frames, seeks without an index. 4 (kit
/// 22.1): Windows Media, MPEG-1 and 2, pictures the CPU makes. 5: memory
/// nearer the processor.
pub const VERSION: u32 = 5;

/// What the program asks while it answers: the number of the request.
mod want {
    /// The file's bytes: place (two words), how many.
    pub const READ: u32 = 1;
    /// A picture begun: its frames' numbers, its size.
    pub const BEGIN: u32 = 2;
    /// Words for the unit: how many.
    pub const WORDS: u32 = 3;
    /// The picture's end.
    pub const END: u32 = 4;
    /// Whether it is whole.
    pub const WHOLE: u32 = 5;
    /// The unit started afresh.
    pub const RESTART: u32 = 6;
    /// Rows of pixels for a frame: its number, their width and how many;
    /// where in it; its size.
    pub const PIXELS: u32 = 7;
    /// The program's own memory it is busiest in, to lie nearer the
    /// processor if there is room: its address, how many bytes; none: all
    /// of it back where it was. The pages that do.
    pub const NEAR: u32 = 8;
    /// A whole picture the program made, read where it lies: its frame's
    /// number, its address, its size.
    pub const FRAME: u32 = 9;
    /// Memory beside the program's own, for its whole pictures: how many
    /// bytes, none to give it back. Its address, 0: none to spare.
    pub const SPACE: u32 = super::SPACE;
}

/// [`Space`]'s request.
pub const SPACE: u32 = 10;

/// Memory a program is lent beside its own.
pub trait Space {
    /// `bytes` of it, what was lent before given back; whether they are
    /// there.
    fn take(&mut self, bytes: usize) -> bool;
    /// What there is of it.
    fn bytes(&mut self) -> &mut [u8];
}

/// Set in an answer that is a fault, not a value.
const FAULT: u32 = 1 << 31;

const fn fault_word(e: Fault) -> u32 {
    FAULT
        | match e {
            Fault::Job(_) => 1,
            Fault::Stuck(q) => 2 + q as u32,
            Fault::NoEnd => 5,
            Fault::NoFrame => 6,
        }
}

const fn fault_of(w: u32) -> Fault {
    match w & !FAULT {
        1 => Fault::Job(JobError::Field),
        2 => Fault::Stuck(Queue::Commands),
        3 => Fault::Stuck(Queue::Coefficients),
        4 => Fault::Stuck(Queue::Residuals),
        5 => Fault::NoEnd,
        _ => Fault::NoFrame,
    }
}

const fn answered(w: u32) -> Result<u32, Fault> {
    if w & FAULT == 0 {
        Ok(w)
    } else {
        Err(fault_of(w))
    }
}

/// What the shell asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// A film of `len` bytes, drawn in `frames` frames of `each` bytes,
    /// `turn`ed.
    Open {
        /// The file's bytes.
        len: u64,
        /// Its frames.
        frames: u8,
        /// Bytes of a frame.
        each: u32,
        /// Which way up.
        turn: Turn,
    },
    /// Read ahead a little: one read of the card at most, more or less.
    Fetch,
    /// A turn at `now` (the film's time): a picture to the decoder and the
    /// one due if `draw`; else nobody sees the film from here on
    /// ([`Player::unseen`]).
    Turn {
        /// The film's time.
        now: i64,
        /// Whether to draw.
        draw: bool,
    },
    /// The film's next sound, [`OUT`] bytes at most, as a stream the Music
    /// player reads.
    Sound,
    /// To the picture up at `time`, drawn `turn`ed from there on.
    Seek {
        /// The time.
        time: i64,
        /// Which way up.
        turn: Turn,
        /// Only to the key picture before it: one picture to draw, for a
        /// drag along the film.
        key: bool,
    },
    /// The film closed.
    Close,
}

const fn turn_word(t: Turn) -> u32 {
    match t {
        Turn::Upright => 0,
        Turn::Right => 1,
        Turn::Left => 2,
    }
}

const fn turn_of(w: u32) -> Turn {
    match w {
        1 => Turn::Right,
        2 => Turn::Left,
        _ => Turn::Upright,
    }
}

const fn low(v: u64) -> u32 {
    v as u32
}

const fn high(v: u64) -> u32 {
    (v >> 32) as u32
}

const fn long(low: u32, high: u32) -> u64 {
    low as u64 | (high as u64) << 32
}

impl Op {
    const WORDS: usize = 6;

    const fn to_words(self) -> [u32; Self::WORDS] {
        match self {
            Self::Open {
                len,
                frames,
                each,
                turn,
            } => [1, low(len), high(len), frames as u32, each, turn_word(turn)],
            Self::Fetch => [2, 0, 0, 0, 0, 0],
            Self::Turn { now, draw } => [3, low(now as u64), high(now as u64), draw as u32, 0, 0],
            Self::Sound => [4, 0, 0, 0, 0, 0],
            Self::Seek { time, turn, key } => [
                5,
                low(time as u64),
                high(time as u64),
                turn_word(turn),
                key as u32,
                0,
            ],
            Self::Close => [6, 0, 0, 0, 0, 0],
        }
    }

    const fn from_words(w: [u32; Self::WORDS]) -> Option<Self> {
        Some(match w[0] {
            1 => Self::Open {
                len: long(w[1], w[2]),
                frames: w[3] as u8,
                each: w[4],
                turn: turn_of(w[5]),
            },
            2 => Self::Fetch,
            3 => Self::Turn {
                now: long(w[1], w[2]) as i64,
                draw: w[3] != 0,
            },
            4 => Self::Sound,
            5 => Self::Seek {
                time: long(w[1], w[2]) as i64,
                turn: turn_of(w[3]),
                key: w[4] != 0,
            },
            6 => Self::Close,
            _ => return None,
        })
    }
}

/// Why a film can't be played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Neither an AVI nor an MP4.
    Kind,
    /// The card could not be read.
    Read,
    /// The file makes no sense.
    Broken,
    /// It has no pictures.
    NoVideo,
    /// Pictures in another coding: its four letters.
    Coding([u8; 4]),
    /// Interlaced pictures.
    Interlaced,
    /// Quarter-pixel vectors or global motion.
    Advanced,
    /// Bigger than there is room for.
    Size,
    /// The decoder stopped again and again.
    Unit,
    /// No picture of it was up in the time given.
    Slow,
    /// Its pictures are scrambled.
    Locked,
}

impl Why {
    /// In two words, and how [`crate`]'s owner keeps it on the card.
    #[must_use]
    pub const fn to_words(self) -> [u32; 2] {
        let c = match self {
            Self::Kind => 1,
            Self::Read => 2,
            Self::Broken => 3,
            Self::NoVideo => 4,
            Self::Coding(name) => return [5, u32::from_le_bytes(name)],
            Self::Interlaced => 6,
            Self::Advanced => 7,
            Self::Size => 8,
            Self::Unit => 9,
            Self::Slow => 10,
            Self::Locked => 11,
        };
        [c, 0]
    }

    /// What [`Self::to_words`] wrote; anything else is a broken film.
    #[must_use]
    pub const fn from_words(w: [u32; 2]) -> Self {
        match w[0] {
            1 => Self::Kind,
            2 => Self::Read,
            4 => Self::NoVideo,
            5 => Self::Coding(w[1].to_le_bytes()),
            6 => Self::Interlaced,
            7 => Self::Advanced,
            8 => Self::Size,
            9 => Self::Unit,
            10 => Self::Slow,
            11 => Self::Locked,
            _ => Self::Broken,
        }
    }
}

impl From<clip::Error> for Why {
    fn from(e: clip::Error) -> Self {
        match e {
            clip::Error::Kind => Self::Kind,
            clip::Error::Read => Self::Read,
            clip::Error::NoVideo => Self::NoVideo,
            clip::Error::Locked => Self::Locked,
            clip::Error::Broken | clip::Error::Room => Self::Broken,
        }
    }
}

impl From<Stop> for Why {
    fn from(s: Stop) -> Self {
        match s {
            Stop::Refused(Refusal::Refused(r)) => match r {
                Refused::Size => Self::Size,
                Refused::Interlaced => Self::Interlaced,
                _ => Self::Advanced,
            },
            Stop::Refused(_) => Self::Broken,
            Stop::Size => Self::Size,
            Stop::Unit(_) => Self::Unit,
        }
    }
}

/// A film opened, as its file says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Film {
    /// Its length in microseconds.
    pub length: i64,
    /// A picture's time on screen in microseconds.
    pub each: u32,
    /// Whether it has sound this player can play.
    pub sound: bool,
    /// Its pictures' and its sound's kinds in four letters, for the run log.
    pub kinds: [[u8; 4]; 2],
}

/// What a turn came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turned {
    /// The picture to put on the plane now: its frame's number, its time.
    pub shown: Option<(u8, i64)>,
    /// When the next one is due, where it is known.
    pub next: Option<i64>,
    /// Whether another turn at once can draw more.
    pub more: bool,
    /// Whether the decoder is at a picture: soon worth another turn.
    pub busy: bool,
    /// Whether it waits for the file.
    pub starved: bool,
    /// The film is over.
    pub done: bool,
    /// Its sound runs out soon: the file is to be read before anything.
    pub short: bool,
    /// The film's picture in pixels, once one was met (0, 0 before).
    pub size: (u16, u16),
    /// A pixel's shape.
    pub pixel: (u8, u8),
    /// What became of its pictures.
    pub counts: Counts,
}

/// What the program answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The film is open.
    Opened(Film),
    /// It can't be played, or no further.
    Refused(Why),
    /// The reading ahead: whether the ring took something, is full, or the
    /// film has no more.
    Fetched(Fetched),
    /// The turn.
    Turned(Turned),
    /// The sound: its bytes in the mail, the first one's time.
    Sound {
        /// How many bytes.
        len: u32,
        /// The film's time where they start.
        time: i64,
        /// There is no more after them.
        over: bool,
    },
    /// Where the film now goes on from (None: this film can't seek).
    Sought(Option<i64>),
    /// The film is closed (or none was open).
    Closed,
}

/// [`Fetch`], as it crosses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetched {
    /// Something was read.
    Read,
    /// The ring is full.
    Full,
    /// The film is all read.
    End,
}

const NONE: u64 = i64::MIN as u64;

const fn time_words(t: Option<i64>) -> [u32; 2] {
    let v = match t {
        Some(t) => t as u64,
        None => NONE,
    };
    [low(v), high(v)]
}

const fn time_of(a: u32, b: u32) -> Option<i64> {
    let v = long(a, b);
    if v == NONE { None } else { Some(v as i64) }
}

impl Reply {
    const WORDS: usize = 20;

    fn to_words(self) -> [u32; Self::WORDS] {
        let mut w = [0; Self::WORDS];
        let mut put = |list: &[u32]| w[..list.len()].copy_from_slice(list);
        match self {
            Self::Opened(f) => put(&[
                1,
                low(f.length as u64),
                high(f.length as u64),
                f.each,
                f.sound.into(),
                u32::from_le_bytes(f.kinds[0]),
                u32::from_le_bytes(f.kinds[1]),
            ]),
            Self::Refused(why) => {
                let [a, b] = why.to_words();
                put(&[2, a, b]);
            }
            Self::Fetched(f) => put(&[3, f as u32]),
            Self::Turned(t) => {
                let [a, b] = time_words(t.shown.map(|s| s.1));
                let [c, d] = time_words(t.next);
                let flags = u32::from(t.more)
                    | u32::from(t.busy) << 1
                    | u32::from(t.starved) << 2
                    | u32::from(t.done) << 3
                    | u32::from(t.short) << 4;
                let n = t.counts;
                put(&[
                    4,
                    t.shown.map_or(0, |s| s.0.into()),
                    a,
                    b,
                    c,
                    d,
                    flags,
                    u32::from(t.size.0) | u32::from(t.size.1) << 16,
                    u32::from(t.pixel.0) | u32::from(t.pixel.1) << 8,
                    n.drawn,
                    n.shown,
                    n.passed,
                    n.unseen,
                    n.jumped,
                    n.faults,
                    n.concealed,
                    low(n.waited),
                    high(n.waited),
                ]);
            }
            Self::Sound { len, time, over } => {
                put(&[5, len, low(time as u64), high(time as u64), over.into()])
            }
            Self::Sought(t) => {
                let [a, b] = time_words(t);
                put(&[6, a, b]);
            }
            Self::Closed => put(&[7]),
        }
        w
    }

    /// The answer, if the words are one: a frame of the film's `frames`,
    /// no more sound than the mail holds.
    fn from_words(w: &[u32; Self::WORDS], frames: u8) -> Option<Self> {
        Some(match w[0] {
            1 => Self::Opened(Film {
                length: (long(w[1], w[2]) as i64).max(0),
                each: w[3].clamp(1, 10_000_000),
                sound: w[4] != 0,
                // (the wall's far side is not believed: letters or nothing)
                kinds: [w[5], w[6]].map(|w| {
                    w.to_le_bytes()
                        .map(|c| if matches!(c, b' '..=b'~') { c } else { b'?' })
                }),
            }),
            2 => Self::Refused(Why::from_words([w[1], w[2]])),
            3 => Self::Fetched(match w[1] {
                0 => Fetched::Read,
                1 => Fetched::Full,
                _ => Fetched::End,
            }),
            4 => {
                let shown = time_of(w[2], w[3]).map(|t| (w[1] as u8, t));
                if shown.is_some() && w[1] >= u32::from(frames) {
                    return None;
                }
                Self::Turned(Turned {
                    shown,
                    next: time_of(w[4], w[5]),
                    more: w[6] & 1 != 0,
                    busy: w[6] & 2 != 0,
                    starved: w[6] & 4 != 0,
                    done: w[6] & 8 != 0,
                    short: w[6] & 16 != 0,
                    size: (w[7] as u16, (w[7] >> 16) as u16),
                    pixel: (w[8] as u8, (w[8] >> 8) as u8),
                    counts: Counts {
                        drawn: w[9],
                        shown: w[10],
                        passed: w[11],
                        unseen: w[12],
                        jumped: w[13],
                        faults: w[14],
                        concealed: w[15],
                        waited: long(w[16], w[17]),
                    },
                })
            }
            5 if w[1] as usize <= OUT => Self::Sound {
                len: w[1],
                time: long(w[2], w[3]) as i64,
                over: w[4] != 0,
            },
            6 => Self::Sought(time_of(w[1], w[2])),
            7 => Self::Closed,
            _ => return None,
        })
    }
}

fn put_words(m: &mut [u8], at: usize, w: &[u32]) {
    for (q, v) in m[at..].as_chunks_mut::<4>().0.iter_mut().zip(w) {
        *q = v.to_ne_bytes();
    }
}

fn get_words<const N: usize>(m: &[u8]) -> [u32; N] {
    let mut w = [0; N];
    for (v, q) in w.iter_mut().zip(m.as_chunks::<4>().0) {
        *v = u32::from_ne_bytes(*q);
    }
    w
}

/// How the program asks the shell for something while it answers: the
/// request's number and three words, the answer.
pub type Ask<'a> = dyn FnMut(u32, [u32; 3]) -> u32 + 'a;

// ---- The program's side -------------------------------------------------

/// The film's file as the program has it: the mail's window, filled by the
/// shell.
struct Far<'a, 'b> {
    mail: &'a Shared,
    ask: &'a mut Ask<'b>,
    held: &'a mut Window,
}

/// What of the file is in the mail.
#[derive(Clone, Copy, Default)]
struct Window {
    len: u64,
    at: u64,
    held: usize,
    /// Times the shell was asked.
    reads: u32,
}

impl Source for Far<'_, '_> {
    fn read(&mut self, mut at: u64, mut out: &mut [u8]) -> bool {
        if at
            .checked_add(out.len() as u64)
            .is_none_or(|end| end > self.held.len)
        {
            return false;
        }
        while !out.is_empty() {
            let h = &mut *self.held;
            let skip = at.wrapping_sub(h.at);
            if at >= h.at && skip < h.held as u64 {
                let skip = skip as usize;
                let n = (h.held - skip).min(out.len());
                let (now, rest) = out.split_at_mut(n);
                now.copy_from_slice(&self.mail.borrow()[mail::FILE + skip..][..n]);
                out = rest;
                at += n as u64;
                continue;
            }
            // On a 512-byte sector, so the card's reads stay whole.
            let from = at & !511;
            let n = (h.len - from).min(WINDOW as u64) as usize;
            h.reads += 1;
            h.held = 0;
            if (self.ask)(want::READ, [low(from), high(from), n as u32]) != 0 {
                return false;
            }
            (h.at, h.held) = (from, n);
        }
        true
    }
    fn searches(&mut self) {
        // (a read of nothing: [`Reading`]'s word for it)
        let _ = (self.ask)(want::READ, [0; 3]);
    }
    fn len(&self) -> u64 {
        self.held.len
    }
}

/// The unit as the program has it: its words gathered in the mail, handed
/// over a block at a time.
struct Pen<'a, 'b, 'c> {
    mail: &'a Shared,
    ask: &'a mut Ask<'b>,
    /// Bytes of a frame: what tells one's number by its (made up) place.
    each: usize,
    /// Words in the block, and where its last run's head is.
    count: usize,
    head: Option<(usize, Queue)>,
    /// What whole pictures are made in, one while the other goes out.
    ready: &'a mut Pair<'c>,
}

/// The memory of two of the film's pictures, lent when its first is made
/// here, and which is next.
struct Pair<'a> {
    space: Option<&'a mut dyn Space>,
    next: usize,
    asked: bool,
}

impl Pair<'_> {
    fn one(&mut self, f: &Frame420) -> Option<&mut [u8]> {
        let len = Ready::of(f).bytes();
        let space = self.space.as_deref_mut().filter(|_| len <= Ready::MOST)?;
        // (none to spare: not asked again for this film)
        if !core::mem::replace(&mut self.asked, true) {
            space.take(2 * len);
        }
        let from = self.next * len;
        space.bytes().get_mut(from..from + len)
    }

    /// Whether nothing is lent.
    fn is_empty(&mut self) -> bool {
        self.space.as_mut().is_none_or(|s| s.bytes().is_empty())
    }

    /// Another film, or none.
    fn done(&mut self) {
        if core::mem::take(&mut self.asked)
            && let Some(s) = &mut self.space
        {
            s.take(0);
        }
    }
}

/// Bytes of the stack a picture uses the most.
const STACK: usize = 4096;

/// Words a block holds.
const BLOCK: usize = OUT / 4;

impl Pen<'_, '_, '_> {
    fn put(&mut self, queue: Queue, mut words: &[u32]) -> Result<(), Fault> {
        while !words.is_empty() {
            let new = self.head.is_none_or(|h| h.1 != queue);
            if self.count + usize::from(new) >= BLOCK {
                self.flush()?;
                continue;
            }
            let mut m = self.mail.borrow_mut();
            let block = &mut m[mail::OUT..];
            let head = match self.head {
                Some((at, q)) if q == queue => at,
                _ => {
                    let at = self.count;
                    put_words(block, 4 * at, &[(queue as u32) << 16]);
                    self.head = Some((at, queue));
                    self.count += 1;
                    at
                }
            };
            let n = words.len().min(BLOCK - self.count);
            let (now, rest) = words.split_at(n);
            put_words(block, 4 * self.count, now);
            let [was] = get_words::<1>(&block[4 * head..]);
            put_words(block, 4 * head, &[was + n as u32]);
            self.count += n;
            words = rest;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Fault> {
        let n = core::mem::take(&mut self.count);
        self.head = None;
        if n > 0 {
            answered((self.ask)(want::WORDS, [n as u32, 0, 0]))?;
        }
        Ok(())
    }
}

impl Painter for Pen<'_, '_, '_> {
    fn start(&mut self, f: &Frames, _: bool, _: usize) -> Result<(), Fault> {
        (self.count, self.head) = (0, None);
        let number = |at: usize| (at / self.each) as u32;
        let frames = number(f.out) | number(f.past) << 8 | number(f.future) << 16;
        let size = f.frame.width | f.frame.height << 16;
        answered((self.ask)(want::BEGIN, [frames, size, 0])).map(|_| ())
    }
    fn block(&mut self, f: &Frames, down: bool, mb: &Macroblock<'_>) -> Result<(), Fault> {
        macroblock(f, down, mb, |queue, words| self.put(queue, words))
    }
    fn close(&mut self) -> Result<Fed, Fault> {
        self.flush()?;
        let waited = answered((self.ask)(want::END, [0; 3]))?;
        Ok(Fed {
            waited,
            ..Fed::default()
        })
    }
    fn whole(&mut self) -> Result<bool, Fault> {
        answered((self.ask)(want::WHOLE, [0; 3])).map(|w| w != 0)
    }
    fn restart(&mut self) {
        let _ = (self.ask)(want::RESTART, [0; 3]);
    }
    fn pixels(&mut self, f: &Frames, at: usize, wide: usize, bytes: &[u8]) -> Result<(), Fault> {
        // (a row's 16 bytes beside it: the list it is sent by, `Port::room`)
        let rows = (OUT / (wide + 16)).max(1);
        for (k, some) in bytes.chunks(rows * wide).enumerate() {
            let at = at + k * rows * f.frame.stride as usize;
            self.made(f, at, (wide, some.len()), &mut |to| {
                to.copy_from_slice(some)
            })?;
        }
        Ok(())
    }
    fn ready(&mut self, f: &Frames) -> Option<&mut [u8]> {
        self.ready.one(&f.frame)
    }
    fn hand_over(&mut self, f: &Frames) -> Result<(), Fault> {
        let Some(at) = self.ready.one(&f.frame).map(|b| b.as_ptr().addr() as u32) else {
            return Ok(());
        };
        let size = f.frame.width | f.frame.height << 16;
        let which = (f.out / self.each) as u32;
        answered((self.ask)(want::FRAME, [which, at, size]))?;
        self.ready.next ^= 1;
        Ok(())
    }
    fn overlaps(&mut self) -> bool {
        self.ready.asked && !self.ready.is_empty()
    }
    // (a turned strip went by way of the stack: 115 KB a picture more to copy)
    fn made(
        &mut self,
        f: &Frames,
        at: usize,
        (wide, len): (usize, usize),
        fill: &mut dyn FnMut(&mut [u8]),
    ) -> Result<(), Fault> {
        fill(&mut self.mail.borrow_mut()[mail::OUT..][..len]);
        let size = f.frame.width | f.frame.height << 16;
        let which = ((f.out / self.each) | (wide << 8) | ((len / wide) << 20)) as u32;
        answered((self.ask)(want::PIXELS, [which, at as u32, size])).map(|_| ())
    }
}

/// Vorbis's packets as pages of an Ogg stream, the one shape the Music
/// player takes it in.
mod page {
    /// The largest packet that goes in one page.
    pub const MOST: usize = 255 * 255 - 1;

    /// `packet`'s page up to the packet itself: its bytes, and how many.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn head(packet: &[u8], first: bool, number: u32) -> ([u8; 27 + 255], usize) {
        let mut h = [0; 27 + 255];
        let runs = packet.len() / 255;
        h[..4].copy_from_slice(b"OggS");
        h[5] = if first { 2 } else { 0 };
        // Where a page's sound ends is said by no page but the headers'
        // (0): the film's clock knows it.
        if !matches!(packet, [1 | 3 | 5, b'v', b'o', b'r', b'b', b'i', b's', ..]) {
            h[6..14].fill(0xFF);
        }
        h[14] = 1;
        h[18..22].copy_from_slice(&number.to_le_bytes());
        h[26] = runs as u8 + 1;
        h[27..27 + runs].fill(255);
        h[27 + runs] = (packet.len() % 255) as u8;
        let len = 28 + runs;
        // (a film's sound is 16 KB a second: no table for its sum)
        let mut sum = 0u32;
        for &b in h[..len].iter().chain(packet) {
            sum ^= u32::from(b) << 24;
            for _ in 0..8 {
                sum = (sum << 1) ^ ((sum >> 31) * 0x04C1_1DB7);
            }
        }
        h[22..26].copy_from_slice(&sum.to_le_bytes());
        (h, len)
    }
}

/// The film's sound on its way to the Music player.
#[derive(Clone, Copy, Default)]
struct Sounding {
    coding: Coding,
    rate: u32,
    channels: u8,
    /// AAC's own description: what each frame's header says again.
    config: Option<rp_aac::Config>,
    /// Windows Media's: the note before its first block.
    note: Option<[u8; 32]>,
    /// Bytes of the packet at the front already handed over.
    sent: usize,
    /// The stream's own header is out.
    headed: bool,
    /// Ogg pages made.
    pages: u32,
    /// Sound before this is passed by: a seek's run-up.
    start: i64,
}

/// An AAC frame's ADTS header: `len` bytes of AAC after its seven.
const fn adts(c: &rp_aac::Config, len: usize) -> [u8; 7] {
    let whole = len + 7;
    [
        0xFF,
        0xF1,
        1 << 6 | c.rate_index << 2 | c.channels >> 2,
        (c.channels & 3) << 6 | (whole >> 11) as u8,
        (whole >> 3) as u8,
        (whole << 5) as u8 | 0x1F,
        0xFC,
    ]
}

/// A WAV header without an end: its coding, bits a sample, bytes a block.
fn wav(rate: u32, channels: u8, (tag, bits, block): (u8, u8, u16)) -> [u8; 44] {
    let mut h = *b"RIFF\xFF\xFF\xFF\x7FWAVEfmt \x10\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\x10\0data\xDB\xFF\xFF\x7F";
    h[20] = tag;
    h[22] = channels;
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    // (nobody reads the bytes a second: what a block's samples take)
    h[32..34].copy_from_slice(&block.to_le_bytes());
    h[34] = bits;
    h
}

impl Sounding {
    fn new(clip: &Clip<'_>) -> Self {
        let config = rp_aac::config(clip.sound_setup());
        Self {
            coding: clip.sound,
            rate: clip.rate,
            channels: clip.channels,
            config: config.filter(|_| clip.sound == Coding::Aac),
            note: clip
                .sound_setup()
                .try_into()
                .ok()
                .filter(|_| clip.sound == Coding::Wma),
            start: i64::MIN,
            ..Self::default()
        }
    }

    /// Whether the Music player can play it.
    const fn plays(&self) -> bool {
        match self.coding {
            Coding::Mp3 | Coding::Mp2 | Coding::Ac3 => true,
            Coding::Aac => self.config.is_some(),
            Coding::Wma => self.note.is_some(),
            Coding::Wave { .. } => self.rate != 0,
            Coding::Vorbis | Coding::Flac => true,
            _ => false,
        }
    }

    /// As much of the player's sound as `out` takes: how many bytes, the
    /// first packet's time.
    #[cfg_attr(target_os = "none", optimize(size))]
    fn fill(&mut self, player: &mut Player<'_>, out: &mut [u8]) -> (usize, Option<i64>) {
        let (mut n, mut first) = (0, None);
        while let Some((time, packet)) = player.sound() {
            // (a sound's own headers are wanted wherever it starts)
            let own = match self.coding {
                Coding::Vorbis => packet.get(1..7) == Some(b"vorbis"),
                Coding::Flac => packet.starts_with(b"fLaC"),
                _ => false,
            };
            let time = if own { time.max(self.start) } else { time };
            if self.sent == 0 && time < self.start {
                player.sound_used();
                continue;
            }
            // Vorbis goes as an Ogg file has it, a page a packet.
            if self.coding == Coding::Vorbis && self.sent == 0 {
                if packet.len() > page::MOST {
                    player.sound_used();
                    continue;
                }
                let first_one = packet.first() == Some(&1);
                let (head, len) = page::head(packet, first_one, self.pages);
                if out.len() - n <= len {
                    break;
                }
                self.pages = self.pages.wrapping_add(1);
                out[n..n + len].copy_from_slice(&head[..len]);
                n += len;
            }
            // A frame's header goes with it, whole.
            let head: ([u8; 44], usize) = match (&self.config, self.coding) {
                (Some(c), _) if self.sent == 0 => {
                    let mut h = [0; 44];
                    h[..7].copy_from_slice(&adts(c, packet.len()));
                    (h, 7)
                }
                (None, Coding::Wave { tag, bits, block }) if !self.headed => {
                    let tag = if tag == Coding::TURNED { 1 } else { tag };
                    (wav(self.rate, self.channels, (tag, bits, block)), 44)
                }
                (None, Coding::Wma) if !self.headed => {
                    let mut h = [0; 44];
                    let note = self.note.unwrap_or_default();
                    h[..note.len()].copy_from_slice(&note);
                    (h, note.len())
                }
                _ => ([0; 44], 0),
            };
            if out.len() - n <= head.1 {
                break;
            }
            // More than a frame can say it holds: no sound of AAC's.
            if self.config.is_some() && packet.len() + 7 >= 1 << 13 {
                player.sound_used();
                self.sent = 0;
                continue;
            }
            // (the player drops Windows Media's first frames: at the film's
            // start they are no sound, elsewhere they are)
            let lead = match self.note.and_then(|n| rp_asf::Sound::noted(&n)) {
                Some(s) if !self.headed && time > 0 => s.lead(),
                _ => 0,
            };
            first = first.or(Some(time + lead));
            out[n..n + head.1].copy_from_slice(&head.0[..head.1]);
            n += head.1;
            self.headed = true;
            let left = &packet[self.sent.min(packet.len())..];
            let mut k = left.len().min(out.len() - n);
            out[n..n + k].copy_from_slice(&left[..k]);
            if let Coding::Wave {
                tag: Coding::TURNED,
                ..
            } = self.coding
            {
                // (a sample cut in two waits for its other half)
                k -= usize::from(k < left.len()) * (k & 1);
                for s in out[n..n + k].as_chunks_mut::<2>().0 {
                    s.swap(0, 1);
                }
            }
            n += k;
            if k < left.len() {
                self.sent += k;
                // (an empty rest would look like a new packet)
                break;
            }
            self.sent = 0;
            player.sound_used();
        }
        (n, first)
    }
}

/// The program: one film at a time, in the memory it was made with.
pub struct Program<'a> {
    mail: &'a Shared,
    decoder: &'a mut crate::parse::Decoder,
    /// The clip's room and the ring, while no film has them.
    room: Option<(&'a mut [u8], &'a mut [u8])>,
    player: Option<Player<'a>>,
    file: Window,
    each: usize,
    frames: usize,
    sound: Sounding,
    ready: Pair<'a>,
}

impl<'a> Program<'a> {
    /// Over its `mail`: `tables` ([`clip::ROOM`] bytes) for a file's
    /// tables, `ring` for what is read ahead.
    #[must_use]
    pub const fn new(
        mail: &'a Shared,
        decoder: &'a mut crate::parse::Decoder,
        tables: &'a mut [u8],
        ring: &'a mut [u8],
    ) -> Self {
        Self {
            mail,
            decoder,
            room: Some((tables, ring)),
            player: None,
            file: Window {
                len: 0,
                at: 0,
                held: 0,
                reads: 0,
            },
            each: 1,
            frames: 0,
            sound: Sounding {
                coding: Coding::None,
                rate: 0,
                channels: 0,
                config: None,
                note: None,
                sent: 0,
                headed: false,
                pages: 0,
                start: i64::MIN,
            },
            ready: Pair {
                space: None,
                next: 0,
                asked: false,
            },
        }
    }

    /// The same, its whole pictures made in `space` and handed over there:
    /// for a shell that reaches it ([`Reach::lent`]).
    #[must_use]
    pub fn with_space(mut self, space: &'a mut dyn Space) -> Self {
        self.ready.space = Some(space);
        self
    }

    /// The op in the mail answered.
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn pass(&mut self, ask: &mut Ask<'_>) {
        let op = Op::from_words(get_words(&self.mail.borrow()[mail::OP..]));
        let reply = op.map_or(Reply::Closed, |op| self.answer(op, ask));
        put_words(
            &mut self.mail.borrow_mut()[..],
            mail::REPLY,
            &reply.to_words(),
        );
    }

    fn close(&mut self) {
        if let Some(p) = self.player.take() {
            self.room = Some(p.release());
        }
        self.ready.done();
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn answer(&mut self, op: Op, ask: &mut Ask<'_>) -> Reply {
        match op {
            Op::Open {
                len,
                frames,
                each,
                turn,
            } => {
                self.close();
                self.file = Window {
                    len,
                    ..Window::default()
                };
                (self.each, self.frames) = (each.max(1) as usize, frames.into());
                match self.open(turn, ask) {
                    Ok(film) => Reply::Opened(film),
                    Err(why) => Reply::Refused(why),
                }
            }
            Op::Close => {
                self.close();
                Reply::Closed
            }
            _ => {
                let Some(player) = &mut self.player else {
                    return Reply::Closed;
                };
                let mut file = Far {
                    mail: self.mail,
                    ask,
                    held: &mut self.file,
                };
                match op {
                    Op::Fetch => Reply::Fetched(fetch(player, &mut file)),
                    Op::Sound => {
                        let mut m = self.mail.borrow_mut();
                        let (len, time) = self.sound.fill(player, &mut m[mail::OUT..]);
                        Reply::Sound {
                            len: len as u32,
                            time: time.unwrap_or(0),
                            over: player.ahead.over() && player.sound().is_none(),
                        }
                    }
                    Op::Seek { time, turn, key } => {
                        let to = player.seek(&mut file, time, key);
                        if to.is_some() {
                            // (not where the film stays: its sound went on
                            // alone to `time`, and nothing was heard)
                            (self.sound.sent, self.sound.headed) = (0, false);
                            self.sound.start = time;
                            player.turned(turn);
                        }
                        Reply::Sought(to)
                    }
                    Op::Turn { now, draw } => self.turn(now, draw, ask),
                    Op::Open { .. } | Op::Close => Reply::Closed,
                }
            }
        }
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn open(&mut self, turn: Turn, ask: &mut Ask<'_>) -> Result<Film, Why> {
        let (tables, ring) = self.room.take().ok_or(Why::Broken)?;
        let mut file = Far {
            mail: self.mail,
            ask,
            held: &mut self.file,
        };
        let clip = match Clip::open_in(&mut file, tables) {
            Ok(clip) => clip,
            Err((e, tables)) => {
                self.room = Some((tables, ring));
                // (said by its name where it has one tells nobody what
                // the film is)
                return Err(match clip::other_kind(&mut file) {
                    Some(name) if e == clip::Error::Kind => Why::Coding(name),
                    _ => e.into(),
                });
            }
        };
        if let Coding::Other(name) = clip.video {
            self.room = Some((clip.release(), ring));
            return Err(Why::Coding(name));
        }
        self.sound = Sounding::new(&clip);
        let film = Film {
            length: clip.length,
            each: clip.each,
            sound: self.sound.plays(),
            kinds: [clip.video.letters(), clip.sound.letters()],
        };
        // Its frames by number: where they are is the shell's to know.
        let mut bases = [0; MOST_FRAMES];
        for (k, b) in bases.iter_mut().enumerate() {
            *b = k * self.each;
        }
        let bases = &bases[..self.frames.min(MOST_FRAMES)];
        self.decoder.clear();
        match Player::new_in(clip, self.decoder, ring, bases, self.each, turn) {
            Ok(p) => {
                // What was near for the film before goes back; then this
                // one's, and the stack it is drawn on (from here down).
                let here = 0u32;
                let stack = core::ptr::from_ref(&here).addr();
                let _ = ask(want::NEAR, [0; 3]);
                let [band, state, edges] = self.decoder.busiest(p.work());
                if band.1 > 0 {
                    for (at, len) in [band, (stack - STACK, STACK), state, edges] {
                        let _ = ask(want::NEAR, [at as u32, len as u32, 0]);
                    }
                }
                self.player = Some(p);
                Ok(film)
            }
            Err((e, clip, ring)) => {
                self.room = Some((clip.release(), ring));
                Err(e.into())
            }
        }
    }

    #[cfg_attr(target_os = "none", optimize(size))]
    fn turn(&mut self, now: i64, draw: bool, ask: &mut Ask<'_>) -> Reply {
        let Some(player) = &mut self.player else {
            return Reply::Closed;
        };
        if !self.sound.plays() {
            while player.sound().is_some() {
                player.sound_used();
            }
        }
        let mut drawn = None;
        if draw {
            let mut pen = Pen {
                mail: self.mail,
                ask,
                each: self.each,
                count: 0,
                head: None,
                ready: &mut self.ready,
            };
            match player.draw(self.decoder, &mut pen, self.frames * self.each, now) {
                Ok(d) => drawn = Some(d),
                Err(e) => return Reply::Refused(e.into()),
            }
        } else {
            player.unseen();
        }
        // Sound nobody took in its time stands in the pictures' way: the
        // ring is one, a file's. Let go once they want for it.
        if drawn == Some(Drawn::Starved) && !player.clip.is_sent() && !player.ahead.is_apart() {
            while player.sound().is_some_and(|s| s.0 < now) {
                player.sound_used();
                self.sound.sent = 0;
            }
        }
        let shown = player.show(now);
        let shape = player.picture().map(|p| p.0);
        Reply::Turned(Turned {
            shown: shown.map(|s| ((s.at / self.each) as u8, s.time)),
            next: player.next(),
            // A frame let go by the picture just shown is one to draw in.
            more: drawn == Some(Drawn::Full) && shown.is_some(),
            busy: matches!(drawn, Some(Drawn::Sent | Drawn::Busy)),
            starved: drawn == Some(Drawn::Starved),
            done: player.done(),
            short: self.sound.plays() && player.sound_short(now),
            size: shape.map_or((0, 0), |v| (v.width, v.height)),
            pixel: shape.map_or((1, 1), |v| v.pixel),
            counts: player.counts,
        })
    }
}

/// Packets read ahead until the file itself was read once (or there is
/// nothing to do): what the shell's loop has time for in one go.
#[cfg_attr(target_os = "none", optimize(size))]
fn fetch(player: &mut Player<'_>, file: &mut Far<'_, '_>) -> Fetched {
    let before = file.held.reads;
    loop {
        let did = player.fetch(file);
        if file.held.reads != before {
            return Fetched::Read;
        }
        match did {
            Fetch::Read => {}
            Fetch::Full => return Fetched::Full,
            Fetch::End => return Fetched::End,
        }
    }
}

// ---- The shell's side ---------------------------------------------------

/// How the shell reaches the program's mail: copies in and out at a place
/// in it ([`mail`]), each `false` when the program couldn't reach those
/// bytes itself (on the X51v the kernel's copies with the program's own
/// rights; on the PC the mail itself).
pub trait Reach {
    /// `b` copied to the mail at `at`.
    fn write(&mut self, at: usize, b: &[u8]) -> bool;
    /// The mail's bytes at `at` copied into `b`.
    fn read(&mut self, at: usize, b: &mut [u8]) -> bool;
    /// `len` bytes from `at` of the program's own memory put nearer the
    /// processor, none: all of it back; the pages that are.
    fn near(&mut self, _at: usize, _len: usize) -> usize {
        0
    }
    /// The program's own `len` bytes at `at`, all in memory, as pieces of
    /// the bus's addresses in `pieces`; how many. 0: not its own, or more
    /// pieces than that.
    fn lent(&mut self, _at: u32, _len: usize, _pieces: &mut [(u32, u32)]) -> usize {
        0
    }
    /// `bytes` beside the program's own, zeroed and open to it, what was
    /// lent before given back: their address, 0: none.
    fn space(&mut self, _bytes: usize) -> u32 {
        0
    }
    /// The program's own bytes at `at` copied into `b`.
    fn own(&mut self, _at: u32, _b: &mut [u8]) -> bool {
        false
    }
}

/// On the PC: the program's own mail, between its uses of it.
impl Reach for &Shared {
    fn write(&mut self, at: usize, b: &[u8]) -> bool {
        let Ok(mut m) = self.try_borrow_mut() else {
            return false;
        };
        m.get_mut(at..at.saturating_add(b.len()))
            .map(|to| to.copy_from_slice(b))
            .is_some()
    }
    fn read(&mut self, at: usize, b: &mut [u8]) -> bool {
        let Ok(m) = self.try_borrow() else {
            return false;
        };
        m.get(at..at.saturating_add(b.len()))
            .map(|from| b.copy_from_slice(from))
            .is_some()
    }
}

/// One call: `op` into the mail, `run` (which runs the program, its
/// requests answered by a [`Desk`]), its answer out, checked against a
/// film of `frames` frames. None: it faulted, or its answer isn't one.
pub fn through<R: Reach>(
    reach: &mut R,
    op: Op,
    frames: u8,
    run: impl FnOnce() -> bool,
) -> Option<Reply> {
    let mut b = [0; 4 * Op::WORDS];
    put_words(&mut b, 0, &op.to_words());
    if !reach.write(mail::OP, &b) || !run() {
        return None;
    }
    let mut b = [0; 4 * Reply::WORDS];
    reach
        .read(mail::REPLY, &mut b)
        .then(|| Reply::from_words(&get_words(&b), frames))?
}

/// How the shell reaches the program: a call of it made (its requests
/// answered by `desk`), and its mail read after.
pub trait Engine<P: Port> {
    /// `op` answered; None when the program isn't there or faulted.
    fn call(&mut self, op: Op, desk: &mut Desk<'_, P>) -> Option<Reply>;
    /// The mail's bytes from `at`.
    fn read(&mut self, at: usize, out: &mut [u8]) -> bool;
}

/// The program in place, on the PC: the same mail, the same requests.
#[cfg(not(target_os = "none"))]
pub struct InPlace {
    mail: &'static Shared,
    program: Program<'static>,
}

#[cfg(not(target_os = "none"))]
impl InPlace {
    /// With a ring of `ring` bytes.
    #[must_use]
    pub fn new(ring: usize) -> Self {
        use std::{boxed::Box, vec};
        let mail: &'static Shared =
            Box::leak(Box::new(RefCell::new(Box::leak(Box::new([0; mail::LEN])))));
        Self {
            mail,
            program: Program::new(
                mail,
                crate::parse::Decoder::new_in(Box::leak(Box::new_uninit())),
                // Nothing of another film's leaned on.
                vec![0xEE; clip::ROOM].leak(),
                vec![0; ring].leak(),
            ),
        }
    }
}

#[cfg(not(target_os = "none"))]
impl<P: Port> Engine<P> for InPlace {
    fn call(&mut self, op: Op, desk: &mut Desk<'_, P>) -> Option<Reply> {
        let mail = self.mail;
        through(&mut { mail }, op, desk.guard.frames, || {
            self.program
                .pass(&mut |op, w| desk.answer(&mut { mail }, op, w));
            true
        })
    }
    fn read(&mut self, at: usize, out: &mut [u8]) -> bool {
        Reach::read(&mut { self.mail }, at, out)
    }
}

/// Where the film's frames are, and the picture being drawn: what the
/// program's requests are held against.
#[derive(Clone, Copy, Debug, Default)]
pub struct Guard {
    /// Each frame's first byte in 2700G memory.
    pub bases: [usize; MOST_FRAMES],
    /// How many there are.
    pub frames: u8,
    /// Bytes of each.
    pub each: usize,
    /// The picture under way, in macroblocks.
    size: (u32, u32),
    /// Requests refused: none, of a program that is what it should be.
    pub refused: u32,
}

impl Guard {
    /// For frames at `bases`, `each` bytes each.
    #[must_use]
    pub fn new(bases: &[usize], each: usize) -> Self {
        let mut at = [0; MOST_FRAMES];
        let n = bases.len().min(MOST_FRAMES);
        at[..n].copy_from_slice(&bases[..n]);
        Self {
            bases: at,
            frames: n as u8,
            each,
            size: (0, 0),
            refused: 0,
        }
    }

    fn base(&self, number: u32) -> Option<usize> {
        (number < u32::from(self.frames)).then(|| self.bases[number as usize])
    }

    /// Whether `w` is a command the engine sends, its macroblock inside
    /// the picture.
    const fn command(&self, w: u32) -> bool {
        // A vector (bit 31): a place in a reference, which the unit holds
        // to the picture's edges itself.
        if w >> 31 != 0 {
            return true;
        }
        match w >> 24 {
            // A prediction's set-up, its select, a block's header.
            0 => w & !(0x7F | mc::TWO) == 0,
            0x08 => w & !0x50 == mc::SELECT,
            0x10 => w & !0x3E == 0x1000_0000,
            // A place: luma's fields from bit 4, chroma's from bit 3.
            0x1D => {
                let (col, row) = (w >> 4 & 0x7FF, w >> 15 & 0x1FF);
                w & 15 == 0 && self.inside(col, row, w == mc::position(col, row, false))
            }
            0x1A => {
                let (col, row) = (w >> 3 & 0x7FF, w >> 14 & 0x1FF);
                w & 7 == 0 && self.inside(col, row, w == mc::position(col, row, true))
            }
            _ => false,
        }
    }

    const fn inside(&self, col: u32, row: u32, itself: bool) -> bool {
        itself && col < self.size.0 && row < self.size.1
    }
}

/// How the shell reads the film's file: the bytes at a place into a
/// buffer; false when it can't. A read of no bytes says that a search of
/// unknown length begins ([`Source::searches`]).
pub type Reading<'a> = dyn FnMut(u64, &mut [u8]) -> bool + 'a;

/// The shell's answers to the program's requests, for one call: the
/// decoder and the film's file, each only if this call may use it.
pub struct Desk<'a, P> {
    /// What the requests are held against.
    pub guard: &'a mut Guard,
    /// The decoder.
    pub unit: Option<&'a mut Unit<P>>,
    /// The film's file: `(at, out)`, false when it can't be read.
    pub file: Option<&'a mut Reading<'a>>,
    /// Where bytes are on their way, at least [`WINDOW`] long.
    pub buffer: &'a mut [u8],
    /// The 2700G memory's length.
    pub vram: usize,
}

impl<P: Port> Desk<'_, P> {
    /// Request `op` with its words `w` answered.
    pub fn answer(&mut self, reach: &mut impl Reach, op: u32, w: [u32; 3]) -> u32 {
        let said = match op {
            want::READ => Some(u32::from(!self.read(reach, w))),
            want::BEGIN => self.begin(w),
            want::WORDS => self.words(reach, w[0]),
            want::END => self.unit.as_deref_mut().map(|u| match u.end() {
                Ok(fed) => fed.waited & !FAULT,
                Err(e) => fault_word(e),
            }),
            want::WHOLE => self.unit.as_deref_mut().map(|u| match u.finished() {
                Ok(yes) => (yes && u.port().sent()).into(),
                Err(e) => fault_word(e),
            }),
            want::FRAME => self.frame(reach, w),
            want::SPACE => {
                // (nothing still read from what goes)
                if let Some(u) = self.unit.as_deref_mut() {
                    u.port().settle();
                }
                Some(reach.space(w[0] as usize))
            }
            want::PIXELS => self.pixels(reach, w),
            want::NEAR => Some(reach.near(w[0] as usize, w[1] as usize) as u32),
            want::RESTART => self.unit.as_deref_mut().map(|u| {
                u.recover();
                0
            }),
            _ => None,
        };
        said.unwrap_or_else(|| {
            self.guard.refused += 1;
            fault_word(Fault::NoFrame)
        })
    }

    fn read(&mut self, reach: &mut impl Reach, w: [u32; 3]) -> bool {
        let Some(file) = &mut self.file else {
            return false;
        };
        let n = w[2] as usize;
        n <= WINDOW
            && self
                .buffer
                .get_mut(..n)
                .is_some_and(|b| file(long(w[0], w[1]), b) && reach.write(mail::FILE, b))
    }

    fn begin(&mut self, w: [u32; 3]) -> Option<u32> {
        let unit = self.unit.as_deref_mut()?;
        let g = &mut *self.guard;
        let out = g.base(w[0] & 0xFF)?;
        let past = g.base(w[0] >> 8 & 0xFF)?;
        let future = g.base(w[0] >> 16)?;
        let frame = Frame420::new(w[1] & 0xFFFF, w[1] >> 16).filter(|f| f.bytes() <= g.each)?;
        g.size = (frame.width / 16, frame.height / 16);
        let job = Decode {
            frame,
            out,
            reference: past,
        };
        let begun = unit
            .begin(&job, Some(future), true, self.vram)
            .and_then(|()| unit.send(Queue::Coefficients, &[mc::scan(3)]));
        Some(begun.map_or_else(fault_word, |()| 0))
    }

    /// Rows of pixels put into a frame of the film's, nowhere else.
    fn pixels(&mut self, reach: &mut impl Reach, w: [u32; 3]) -> Option<u32> {
        let unit = self.unit.as_deref_mut()?;
        let g = &*self.guard;
        let out = g.base(w[0] & 0xFF)?;
        let (wide, rows) = ((w[0] >> 8 & 0xFFF) as usize, (w[0] >> 20) as usize);
        let frame = Frame420::new(w[2] & 0xFFFF, w[2] >> 16).filter(|f| f.bytes() <= g.each)?;
        let (at, stride) = (w[1] as usize, frame.stride as usize);
        let end = at.checked_add(rows.checked_sub(1)? * stride + wide)?;
        if wide == 0 || (wide | at) % 4 != 0 || wide > stride || end > frame.bytes() {
            return None;
        }
        let len = wide * rows;
        if len > OUT {
            return None;
        }
        // (straight into what the machine sends from by itself, if it can)
        if let Some(bytes) = unit.port().room(len) {
            return (reach.read(mail::OUT, bytes) && unit.port().rows(out + at, stride, wide, len))
                .then_some(0);
        }
        let bytes = self.buffer.get_mut(..len)?;
        if !reach.read(mail::OUT, bytes) {
            return None;
        }
        for (k, row) in bytes.chunks(wide).enumerate() {
            if !unit.port().store(out + at + k * stride, row) {
                return None;
            }
        }
        Some(0)
    }

    /// A whole picture out of the program's memory: by the machine itself
    /// where it can, else through the buffer.
    fn frame(&mut self, reach: &mut impl Reach, w: [u32; 3]) -> Option<u32> {
        let unit = self.unit.as_deref_mut()?;
        let g = &*self.guard;
        let out = g.base(w[0])?;
        let frame = Frame420::new(w[2] & 0xFFFF, w[2] >> 16).filter(|f| f.bytes() <= g.each)?;
        let lies = Ready::of(&frame);
        if lies.bytes() > Ready::MOST || !w[1].is_multiple_of(32) {
            return None;
        }
        let mut pieces = [(0, 0); Ready::MOST / 4096 + 2];
        let n = reach.lent(w[1], lies.bytes(), &mut pieces);
        let mut runs = lies.runs(&frame);
        if n > 0 && unit.port().take(out, &pieces[..n], &mut runs, w[1]) {
            return Some(0);
        }
        for (from, to, len) in lies.runs(&frame) {
            for k in (0..len).step_by(self.buffer.len() & !31) {
                let n = (len - k).min(self.buffer.len() & !31);
                let bytes = &mut self.buffer[..n];
                if !reach.own(w[1] + (from + k) as u32, bytes)
                    || !unit.port().store(out + to + k, bytes)
                {
                    return None;
                }
            }
        }
        Some(0)
    }

    fn words(&mut self, reach: &mut impl Reach, count: u32) -> Option<u32> {
        let unit = self.unit.as_deref_mut()?;
        let bytes = self.buffer.get_mut(..4 * (count as usize).min(BLOCK))?;
        if count as usize > BLOCK || !reach.read(mail::OUT, bytes) {
            return None;
        }
        let mut left: &[[u8; 4]] = bytes.as_chunks::<4>().0;
        while let Some((head, rest)) = left.split_first() {
            let head = u32::from_ne_bytes(*head);
            let run = rest.get(..(head & 0xFFFF) as usize)?;
            left = &rest[run.len()..];
            let queue = match head >> 16 {
                0 => Queue::Commands,
                1 => Queue::Coefficients,
                _ => return None,
            };
            for part in run.chunks(64) {
                let mut words = [0; 64];
                for (w, b) in words.iter_mut().zip(part) {
                    *w = u32::from_ne_bytes(*b);
                }
                let words = &words[..part.len()];
                let fine = match queue {
                    Queue::Commands => words.iter().all(|&w| self.guard.command(w)),
                    // A coefficient's place is 0 to 63; bit 15 would be
                    // another scan order.
                    _ => words.iter().all(|&w| w & 0xFF80 == 0),
                };
                if !fine {
                    return None;
                }
                if let Err(e) = unit.send(queue, words) {
                    return Some(fault_word(e));
                }
            }
        }
        Some(0)
    }
}

#[cfg(test)]
#[path = "call_tests.rs"]
mod tests;
