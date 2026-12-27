//! A parsed macroblock as the 2700G decoder's words.
//!
//! The parser's coefficients are the chip's words already, so a
//! macroblock costs one short run of commands built here (12 words for a
//! copied one, 33 at most) and its coefficients passed straight on.

use rp_drv_mved::{
    Decode, Frame420, mc,
    unit::{Fault, Fed, Port, Queue, Unit},
};
use rp_mpeg4::{Decoder, Macroblock, Mv, Prediction, Report, Sink, Vectors, Vop};

/// Which way up a film is drawn on the upright panel (ADR-0042 rule 4).
///
/// A turned film is drawn turned: its blocks' coefficients are transposed
/// and mirrored, its vectors and places turned. The pixels are never
/// touched again, by the CPU or the 2D engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turn {
    /// As it is.
    #[default]
    Upright,
    /// Its top at the panel's right (a quarter clockwise).
    Right,
    /// Its top at the panel's left.
    Left,
}

impl Turn {
    /// A `w` x `h` film's frame, turned.
    #[must_use]
    pub const fn size(self, w: u32, h: u32) -> (u32, u32) {
        match self {
            Self::Upright => (w, h),
            _ => (h, w),
        }
    }

    /// Where the film's place (`x`, `y`) of a square `n` wide goes in a
    /// film turned to `to` (`w` x `h`), all in one unit.
    const fn place(self, (x, y): (i32, i32), n: i32, (w, h): (i32, i32)) -> (i32, i32) {
        match self {
            Self::Upright => (x, y),
            Self::Right => (w - n - y, x),
            Self::Left => (y, h - n - x),
        }
    }

    /// A coefficient word turned: its row and column change places, and
    /// the odd waves along the mirrored side change their sign.
    const fn word(self, w: u32) -> u32 {
        let (u, v) = (w >> 1 & 7, w >> 4 & 7);
        let odd = match self {
            Self::Upright => return w,
            Self::Right => v,
            Self::Left => u,
        } & 1;
        // -level where odd: both halves are 0 or all ones and 1.
        let level = ((w >> 16) ^ odd.wrapping_neg()).wrapping_add(odd);
        level << 16 | u << 4 | v << 1 | w & 1
    }
}

/// Where a picture's frames are in 2700G memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frames {
    /// Their layout, turned with the film.
    pub frame: Frame420,
    /// Which way up they are drawn.
    pub turn: Turn,
    /// The one being drawn.
    pub out: usize,
    /// The anchor before it (any frame for a picture that has none).
    pub past: usize,
    /// The anchor after it (the same as `past` but for a B picture).
    pub future: usize,
}

/// A macroblock's commands, built up.
struct Words {
    list: [u32; 40],
    count: usize,
}

impl Words {
    fn put(&mut self, w: u32) {
        self.list[self.count] = w;
        self.count += 1;
    }
}

/// What every macroblock of a picture is drawn with.
#[derive(Clone, Copy)]
struct How {
    /// Set-up bits every prediction of the picture takes.
    flags: u32,
    turn: Turn,
    /// The turned frame's luma size.
    size: (i32, i32),
}

impl How {
    /// One block's prediction from either reference or both: the block
    /// `n` wide at `at` in the film, `halved` in a chroma plane.
    fn predict(
        &self,
        w: &mut Words,
        (setup, select): (u32, u32),
        (at, n, halved): ((i32, i32), i32, i32),
        past: Option<Mv>,
        future: Option<Mv>,
    ) {
        // Places in the reference are in half pixels.
        let (wide, high) = (self.size.0 * 2 / halved, self.size.1 * 2 / halved);
        let place = |v: Mv| {
            let at = (at.0 * 2 + i32::from(v.x), at.1 * 2 + i32::from(v.y));
            self.turn.place(at, n * 2, (wide, high))
        };
        let two = past.is_some() && future.is_some();
        w.put(setup | if two { mc::TWO } else { 0 });
        w.put(select);
        let first = |v| {
            let (x, y) = place(v);
            mc::vector(x, y)
        };
        match (past, future) {
            (Some(p), Some(f)) => {
                w.put(first(p));
                let (x, y) = place(f);
                w.put(mc::vector2(x, y, true) | mc::SECOND_REFERENCE);
            }
            (None, Some(f)) => w.put(first(f) | mc::SECOND_REFERENCE),
            (p, None) => w.put(first(p.unwrap_or_default())),
        }
    }

    /// Luma block `n`'s place in its turned macroblock, in blocks.
    fn block(&self, n: i32) -> (u32, u32) {
        let (x, y) = self.turn.place((n & 1, n >> 1), 1, (2, 2));
        (x as u32, y as u32)
    }

    /// `mb`'s commands.
    fn commands(&self, mb: &Macroblock<'_>) -> ([u32; 40], usize) {
        let mut w = Words {
            list: [0; 40],
            count: 0,
        };
        let (x, y) = (mb.col as i32 * 16, mb.row as i32 * 16);
        let (col, row) = {
            let (x, y) = self.turn.place((x, y), 16, self.size);
            (x as u32 / 16, y as u32 / 16)
        };
        let (past, future): (Option<&Vectors>, Option<&Vectors>) = match mb.prediction {
            Prediction::Intra => {
                w.list[..12].copy_from_slice(&mc::intra(col, row));
                // The data comes in the film's order: its blocks' places
                // turn, not they.
                for n in 0..4 {
                    let (right, lower) = self.block(n);
                    w.list[1 + n as usize] = mc::block(8 * right, 8 * lower, 0, true);
                }
                return (w.list, 12);
            }
            Prediction::Past(p) => (Some(p), None),
            Prediction::Future(f) => (None, Some(f)),
            Prediction::Both(p, f) => (Some(p), Some(f)),
        };
        if past.or(future).is_some_and(|v| v.four) {
            for n in 0..4 {
                let (right, lower) = self.block(n);
                self.predict(
                    &mut w,
                    (
                        mc::setup_quarter(self.flags),
                        mc::select(right != 0, lower != 0),
                    ),
                    ((x + 8 * (n & 1), y + 8 * (n >> 1)), 8, 1),
                    past.map(|v| v.luma[n as usize]),
                    future.map(|v| v.luma[n as usize]),
                );
            }
        } else {
            self.predict(
                &mut w,
                (mc::setup(0, self.flags), mc::SELECT),
                ((x, y), 16, 1),
                past.map(|v| v.luma[0]),
                future.map(|v| v.luma[0]),
            );
        }
        for n in 0..4 {
            if mb.coded >> (5 - n) & 1 != 0 {
                let (right, lower) = self.block(n);
                w.put(mc::block(8 * right, 8 * lower, 0, false));
            }
        }
        w.put(mc::position(col, row, false));
        for plane in 1..=2 {
            self.predict(
                &mut w,
                (mc::setup(plane, self.flags), mc::SELECT),
                ((x / 2, y / 2), 8, 2),
                past.map(|v| v.chroma),
                future.map(|v| v.chroma),
            );
            if mb.coded >> (2 - plane) & 1 != 0 {
                w.put(mc::block(0, 0, 0, false));
            }
            w.put(mc::position(col, row, true));
        }
        (w.list, w.count)
    }
}

/// Who has a picture drawn: the unit itself ([`Unit`]), or the way to it
/// from behind the wall ([`crate::call`]).
pub trait Painter {
    /// A picture begun: where, and how its vectors' halves round.
    ///
    /// # Errors
    /// The frames refused, or the unit stopped.
    fn start(&mut self, frames: &Frames, round_down: bool, vram_len: usize) -> Result<(), Fault>;
    /// Its next macroblock.
    ///
    /// # Errors
    /// The unit stopped.
    fn block(
        &mut self,
        frames: &Frames,
        round_down: bool,
        mb: &Macroblock<'_>,
    ) -> Result<(), Fault>;
    /// All of it given.
    ///
    /// # Errors
    /// The unit stopped.
    fn close(&mut self) -> Result<Fed, Fault>;
    /// Whether the picture closed is whole in memory (true with none).
    ///
    /// # Errors
    /// It took too long.
    fn whole(&mut self) -> Result<bool, Fault>;
    /// The unit started afresh after an error.
    fn restart(&mut self);
}

/// `mb`'s words, a queue's run at a time in the order the unit needs them,
/// to `send`: its commands before its data, as the unit takes no
/// coefficient for a block it hasn't been told of.
///
/// # Errors
/// `send`'s own.
pub fn macroblock<E>(
    frames: &Frames,
    round_down: bool,
    mb: &Macroblock<'_>,
    mut send: impl FnMut(Queue, &[u32]) -> Result<(), E>,
) -> Result<(), E> {
    let how = How {
        flags: if round_down { mc::FLAG6 } else { 0 },
        turn: frames.turn,
        size: (frames.frame.width as i32, frames.frame.height as i32),
    };
    let (list, count) = how.commands(mb);
    send(Queue::Commands, &list[..count])?;
    if how.turn == Turn::Upright {
        return send(Queue::Coefficients, mb.words);
    }
    let mut turned = [0; 64];
    for part in mb.words.chunks(64) {
        for (to, &w) in turned.iter_mut().zip(part) {
            *to = how.turn.word(w);
        }
        send(Queue::Coefficients, &turned[..part.len()])?;
    }
    Ok(())
}

impl<P: Port> Painter for Unit<P> {
    fn start(&mut self, frames: &Frames, _: bool, vram_len: usize) -> Result<(), Fault> {
        let job = Decode {
            frame: frames.frame,
            out: frames.out,
            reference: frames.past,
        };
        self.begin(&job, Some(frames.future), true, vram_len)?;
        self.send(Queue::Coefficients, &[mc::scan(3)])
    }

    fn block(
        &mut self,
        frames: &Frames,
        round_down: bool,
        mb: &Macroblock<'_>,
    ) -> Result<(), Fault> {
        macroblock(frames, round_down, mb, |queue, words| {
            self.send(queue, words)
        })
    }

    fn close(&mut self) -> Result<Fed, Fault> {
        self.end()
    }

    fn whole(&mut self) -> Result<bool, Fault> {
        self.finished()
    }

    fn restart(&mut self) {
        self.recover();
    }
}

/// One picture's macroblocks on their way to its painter.
struct Draw<'a, P> {
    painter: &'a mut P,
    frames: &'a Frames,
    round_down: bool,
}

impl<P: Painter> Sink for Draw<'_, P> {
    type Error = Fault;
    fn macroblock(&mut self, mb: &Macroblock<'_>) -> Result<(), Fault> {
        self.painter.block(self.frames, self.round_down, mb)
    }
}

/// Parses `vop` out of `data` into `unit`, up to the frame's end word:
/// the unit then finishes by itself ([`Unit::finished`]). After an error
/// the unit wants [`Unit::recover`], and the picture is lost.
pub fn picture<P: Painter>(
    decoder: &mut Decoder,
    painter: &mut P,
    data: &[u8],
    vop: &Vop,
    frames: &Frames,
    vram_len: usize,
) -> Result<(Report, Fed), Fault> {
    painter.start(frames, vop.round_down, vram_len)?;
    let report = decoder.picture(
        data,
        vop,
        &mut Draw {
            painter,
            frames,
            round_down: vop.round_down,
        },
    )?;
    Ok((report, painter.close()?))
}

/// [`add`]'s start.
pub const SUM: u32 = 0x811C_9DC5;

/// A running sum over a picture's bytes (FNV-1a), so a run on the device
/// and one on the PC can be held against each other by one number.
#[must_use]
pub fn add(sum: u32, bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(sum, |s, b| (s ^ u32::from(*b)).wrapping_mul(0x0100_0193))
}

/// A picture's own number from the words it is shown by: its pixels and
/// chroma, not the filling at the rows' ends (which the decoder leaves as
/// it was). `word` reads the four bytes at a place in the frame.
pub fn shown_sum(f: &Frame420, mut word: impl FnMut(usize) -> u32) -> u32 {
    let (s, half) = (f.stride as usize, f.stride as usize / 2);
    let w = f.width as usize;
    let mut sum = SUM;
    let mut row = |from: usize, len: usize| {
        for at in (from..from + len).step_by(4) {
            sum = (sum ^ word(at)).wrapping_mul(0x0100_0193).rotate_left(5);
        }
    };
    for y in 0..f.height as usize {
        row(y * s, w);
    }
    for y in 0..f.height as usize / 2 {
        row(f.chroma() + y * s, w / 2);
        row(f.chroma() + y * s + half, w / 2);
    }
    sum
}
