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

/// Where a picture's frames are in 2700G memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frames {
    /// Their layout.
    pub frame: Frame420,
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

/// The unit taking macroblocks.
struct Draw<'a, P> {
    unit: &'a mut Unit<P>,
    /// Set-up bits every prediction of the picture takes.
    flags: u32,
}

/// A block's place in the reference, from its own and its vector.
fn place(at: (u32, u32), v: Mv) -> (i32, i32) {
    (
        at.0 as i32 * 2 + i32::from(v.x),
        at.1 as i32 * 2 + i32::from(v.y),
    )
}

/// One block's prediction from either reference or both.
fn predict(
    w: &mut Words,
    setup: u32,
    select: u32,
    at: (u32, u32),
    past: Option<Mv>,
    future: Option<Mv>,
) {
    let first = |v| {
        let (x, y) = place(at, v);
        mc::vector(x, y)
    };
    w.put(
        setup
            | if past.is_some() && future.is_some() {
                mc::TWO
            } else {
                0
            },
    );
    w.put(select);
    match (past, future) {
        (Some(p), Some(f)) => {
            w.put(first(p));
            let (x, y) = place(at, f);
            w.put(mc::vector2(x, y, true) | mc::SECOND_REFERENCE);
        }
        (None, Some(f)) => w.put(first(f) | mc::SECOND_REFERENCE),
        (p, None) => w.put(first(p.unwrap_or_default())),
    }
}

/// `mb`'s commands under `flags`.
fn commands(mb: &Macroblock<'_>, flags: u32) -> ([u32; 40], usize) {
    let mut w = Words {
        list: [0; 40],
        count: 0,
    };
    let (col, row) = (mb.col, mb.row);
    let (past, future): (Option<&Vectors>, Option<&Vectors>) = match mb.prediction {
        Prediction::Intra => {
            w.list[..12].copy_from_slice(&mc::intra(col, row));
            return (w.list, 12);
        }
        Prediction::Past(p) => (Some(p), None),
        Prediction::Future(f) => (None, Some(f)),
        Prediction::Both(p, f) => (Some(p), Some(f)),
    };
    let (x, y) = (col * 16, row * 16);
    if past.or(future).is_some_and(|v| v.four) {
        for n in 0..4 {
            let (right, lower) = (n as u32 & 1, n as u32 >> 1);
            predict(
                &mut w,
                mc::setup_quarter(flags),
                mc::select(right != 0, lower != 0),
                (x + 8 * right, y + 8 * lower),
                past.map(|v| v.luma[n]),
                future.map(|v| v.luma[n]),
            );
        }
    } else {
        predict(
            &mut w,
            mc::setup(0, flags),
            mc::SELECT,
            (x, y),
            past.map(|v| v.luma[0]),
            future.map(|v| v.luma[0]),
        );
    }
    for n in 0..4 {
        if mb.coded >> (5 - n) & 1 != 0 {
            w.put(mc::block(8 * (n & 1), 8 * (n >> 1), 0, false));
        }
    }
    w.put(mc::position(col, row, false));
    for plane in 1..=2 {
        predict(
            &mut w,
            mc::setup(plane, flags),
            mc::SELECT,
            (col * 8, row * 8),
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

impl<P: Port> Sink for Draw<'_, P> {
    type Error = Fault;
    fn macroblock(&mut self, mb: &Macroblock<'_>) -> Result<(), Fault> {
        let (list, count) = commands(mb, self.flags);
        // The headers before their data: the unit takes no coefficient
        // for a block it hasn't been told of.
        self.unit.send(Queue::Commands, &list[..count])?;
        self.unit.send(Queue::Coefficients, mb.words)
    }
}

/// Parses `vop` out of `data` into `unit`, up to the frame's end word:
/// the unit then finishes by itself ([`Unit::finished`]). After an error
/// the unit wants [`Unit::recover`], and the picture is lost.
pub fn picture<P: Port>(
    decoder: &mut Decoder,
    unit: &mut Unit<P>,
    data: &[u8],
    vop: &Vop,
    frames: &Frames,
    vram_len: usize,
) -> Result<(Report, Fed), Fault> {
    let job = Decode {
        frame: frames.frame,
        out: frames.out,
        reference: frames.past,
    };
    unit.begin(&job, Some(frames.future), true, vram_len)?;
    // The parser gives raster places.
    unit.send(Queue::Coefficients, &[mc::scan(3)])?;
    let flags = if vop.round_down { mc::FLAG6 } else { 0 };
    let report = decoder.picture(data, vop, &mut Draw { unit, flags })?;
    Ok((report, unit.end()?))
}
