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
use rp_wmv9::paint::{Out, Stopped};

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
        fine: bool,
    ) {
        // Places in the reference are in half pixels, or in quarters.
        let unit = if fine { 4 } else { 2 };
        let (wide, high) = (self.size.0 * unit / halved, self.size.1 * unit / halved);
        let place = |v: Mv| {
            let at = (at.0 * unit + i32::from(v.x), at.1 * unit + i32::from(v.y));
            self.turn.place(at, n * unit, (wide, high))
        };
        let setup = if fine {
            // Windows Media 8's filter always rounds its halves up; the
            // chip's does going across with bit 6 clear, going down (as the
            // panel has it) with it set.
            let (x, y) = place(past.unwrap_or_default());
            let down = x & 3 == 0 && y & 3 != 0;
            setup & !mc::FLAG6 | mc::QUARTER | if down { mc::FLAG6 } else { 0 }
        } else {
            setup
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
                    false,
                );
            }
        } else {
            self.predict(
                &mut w,
                (mc::setup(0, self.flags), mc::SELECT),
                ((x, y), 16, 1),
                past.map(|v| v.luma[0]),
                future.map(|v| v.luma[0]),
                past.is_some_and(|v| v.fine),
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
                false,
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
    /// Rows the CPU made, `wide` bytes each, into the frame being drawn from
    /// its byte `at` on, a row of the frame apart. No [`Self::start`] before.
    ///
    /// # Errors
    /// No way to the frame.
    fn pixels(
        &mut self,
        frames: &Frames,
        at: usize,
        wide: usize,
        bytes: &[u8],
    ) -> Result<(), Fault>;
}

/// Finished rows of a picture the CPU makes, turned as the film is and on
/// their way to its frame.
pub struct Rows<'a, P> {
    /// Who has the way to the frame.
    pub painter: &'a mut P,
    /// The frames.
    pub frames: &'a Frames,
    /// Why the last rows weren't taken.
    pub fault: Option<Fault>,
}

/// The columns of `some` (`n` rows of `wide`) from `from` on, as rows of `n`
/// in `to`, a quarter turn to `turn`'s side: 16 pixels at a time in eight
/// registers, a load or a store for four, where a pixel at a time takes one
/// of each for every one.
#[inline(never)]
fn turned(some: &[u8], (wide, n): (usize, usize), from: usize, turn: Turn, to: &mut [u8]) {
    let right = turn == Turn::Right;
    if (wide | n | from | (to.len() / n)).is_multiple_of(4)
        && let Some(some) = rp_hal_mem::bytes_as_words(some)
        && let Some(to) = rp_hal_mem::bytes_as_words_mut(to)
    {
        const LANES: u32 = 0x00FF_00FF;
        let (wide, n) = (wide / 4, n / 4);
        // The first row's place, and the steps to the next row and column.
        let (first, down, along) = if right {
            (from / 4 + (4 * n - 1) * wide, wide.wrapping_neg(), 1)
        } else {
            (wide - 1 - from / 4, wide, usize::MAX)
        };
        for (k, to) in to.chunks_exact_mut(4 * n).enumerate() {
            let mut at = first.wrapping_add(k.wrapping_mul(along));
            let (p, q) = to.split_at_mut(2 * n);
            let ((p, q), (r, s)) = (p.split_at_mut(n), q.split_at_mut(n));
            let (p, q, r, s) = if right { (p, q, r, s) } else { (s, r, q, p) };
            for (((p, q), r), s) in p.iter_mut().zip(q).zip(r).zip(s) {
                // Four rows' words, the first's pixels to go lowest.
                let mut next = || {
                    let word = some[at];
                    at = at.wrapping_add(down);
                    word
                };
                let (a, b, c, d) = (next(), next(), next(), next());
                let (e, f) = (a & LANES | (b & LANES) << 8, a >> 8 & LANES | b & !LANES);
                let (g, h) = (c & LANES | (d & LANES) << 8, c >> 8 & LANES | d & !LANES);
                (*p, *q) = (e & 0xFFFF | g << 16, f & 0xFFFF | h << 16);
                (*r, *s) = (e >> 16 | g & 0xFFFF_0000, f >> 16 | h & 0xFFFF_0000);
            }
        }
        return;
    }
    for (row, to) in to.chunks_exact_mut(n).enumerate() {
        let x = if right {
            from + row
        } else {
            wide - 1 - from - row
        };
        for (k, to) in to.iter_mut().enumerate() {
            *to = some[if right { n - 1 - k } else { k } * wide + x];
        }
    }
}

/// Rows of a turned strip sent at a time, 16 pixels wide.
const STRIP: usize = 128;

impl<P: Painter> Out for Rows<'_, P> {
    fn rows(&mut self, plane: usize, y: usize, wide: usize, pixels: &[u8]) -> Result<(), Stopped> {
        self.put(plane, y, wide, pixels).map_err(|e| {
            self.fault = Some(e);
            Stopped
        })
    }
}

impl<P: Painter> Rows<'_, P> {
    #[cfg_attr(target_os = "none", optimize(size))]
    fn put(&mut self, plane: usize, y: usize, wide: usize, pixels: &[u8]) -> Result<(), Fault> {
        let f = &self.frames.frame;
        let stride = f.stride as usize;
        let base = match plane {
            0 => 0,
            1 => f.chroma(),
            _ => f.chroma() + stride / 2,
        };
        if self.frames.turn == Turn::Upright {
            let at = base + y * stride;
            return self.painter.pixels(self.frames, at, wide, pixels);
        }
        let across = f.width as usize / if plane == 0 { 1 } else { 2 };
        // Its rows are the turned frame's columns, 16 at a time.
        for (k, some) in pixels.chunks(16 * wide).enumerate() {
            let (n, y) = (some.len() / wide, y + 16 * k);
            let left = match self.frames.turn {
                Turn::Right => across - y - n,
                _ => y,
            };
            let mut strip = [0u32; 4 * STRIP];
            let strip = rp_hal_mem::words_as_bytes_mut(&mut strip);
            for from in (0..wide).step_by(STRIP) {
                let rows = STRIP.min(wide - from);
                let to = &mut strip[..rows * n];
                turned(some, (wide, n), from, self.frames.turn, to);
                let at = base + from * stride + left;
                self.painter
                    .pixels(self.frames, at, n, &strip[..rows * n])?;
            }
        }
        Ok(())
    }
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

    fn pixels(
        &mut self,
        frames: &Frames,
        at: usize,
        wide: usize,
        bytes: &[u8],
    ) -> Result<(), Fault> {
        let stride = frames.frame.stride as usize;
        for (k, row) in bytes.chunks(wide).enumerate() {
            if !self.port().store(frames.out + at + k * stride, row) {
                return Err(Fault::NoFrame);
            }
        }
        Ok(())
    }
}

/// One picture's macroblocks on their way to its painter.
pub struct Draw<'a, P> {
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

/// An MPEG-4 picture out of `data`, by [`drawn`].
///
/// # Errors
/// As [`drawn`]'s.
pub fn picture<P: Painter>(
    decoder: &mut Decoder,
    painter: &mut P,
    data: &[u8],
    vop: &Vop,
    frames: &Frames,
    vram_len: usize,
) -> Result<(Report, Fed), Fault> {
    drawn(painter, vop.round_down, frames, vram_len, |to| {
        decoder.picture(data, vop, to)
    })
}

/// A picture's macroblocks from `parse`, whichever parser it is, into
/// `painter`, up to the frame's end word: the unit then finishes by itself
/// ([`Unit::finished`]). After an error the unit wants [`Unit::recover`],
/// and the picture is lost.
///
/// # Errors
/// The painter's.
pub fn drawn<P: Painter>(
    painter: &mut P,
    round_down: bool,
    frames: &Frames,
    vram_len: usize,
    parse: impl FnOnce(&mut Draw<'_, P>) -> Result<Report, Fault>,
) -> Result<(Report, Fed), Fault> {
    painter.start(frames, round_down, vram_len)?;
    let report = parse(&mut Draw {
        painter,
        frames,
        round_down,
    })?;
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

#[cfg(test)]
mod tests {
    use super::{Turn, turned};

    #[test]
    fn a_strip_turned_by_words_is_the_one_turned_by_pixels() {
        let mut words = [0u32; 40 * 16 / 4 + 1];
        let bytes = rp_hal_mem::words_as_bytes_mut(&mut words);
        (bytes.iter_mut().enumerate()).for_each(|(k, b)| *b = (k * 37 + k / 251) as u8);
        for turn in [Turn::Left, Turn::Right] {
            for (n, from, rows) in [(16, 0, 40), (8, 8, 32), (4, 36, 4), (6, 4, 7), (2, 0, 40)] {
                let mut to = [0u32; 160];
                let to = &mut rp_hal_mem::words_as_bytes_mut(&mut to)[..rows * n];
                turned(&bytes[..40 * n], (40, n), from, turn, to);
                // (one byte on, no words: the plain way)
                let mut odd = [0u32; 161];
                let odd = &mut rp_hal_mem::words_as_bytes_mut(&mut odd)[1..][..rows * n];
                turned(&bytes[..40 * n], (40, n), from, turn, odd);
                assert_eq!(to, odd, "{turn:?}, {n} rows");
                for (k, &v) in to.iter().enumerate() {
                    let (y, x) = (k % n, from + k / n);
                    let want = match turn {
                        Turn::Right => (n - 1 - y) * 40 + x,
                        _ => y * 40 + 39 - x,
                    };
                    assert_eq!(v, bytes[want]);
                }
            }
        }
    }
}
