//! S9: what a whole decoder needs that S3 to S6 did not ask, unattended.
//!
//! - **S9a, the transform's arithmetic.** Runs mved-0003 and -0004 had two
//!   blocks with several coefficients. Here 96 a frame: every first
//!   coefficient whose ideal value is a whole or a half level (how the
//!   chip rounds a tie), then random blocks from sparse to full, intra
//!   and over a flat 128, each sample against the ideal transform
//!   ([`rp_drv_mved::idct::ideal`]). Every sample that differs is logged
//!   with the ideal value, and the blocks come from a fixed seed, so the
//!   chip's whole output can be rebuilt on the PC and its arithmetic
//!   fitted there.
//! - **S9b, vectors past the picture's edge.** MPEG-4 lets a vector point
//!   outside the reference and reads the edge pixel there. Each
//!   macroblock's luma and chroma are counted against that rule and
//!   against "whatever memory holds there"; the memory around the
//!   reference is filled with three constants of its own.
//! - **S9c, the speed** at 640 x 480 and 320 x 240: a whole frame of each
//!   kind of macroblock, the time to its end, the part of it spent
//!   waiting for a queue, and the words; and what one register read and
//!   one window write cost the CPU.
//! - **S9d, the picture on the display's plane.** The decoder writes its
//!   two chroma planes side by side on one stride; the video plane was
//!   only ever given them one after the other. The same picture both
//!   ways, each judged by the display's own signature: equal signatures
//!   are the same pixels on the panel, with nobody watching.
//!
//! Frames follow each other here with no reset between them, as a player
//! needs (every earlier run reset the unit before each frame).

use rp_drv_mbx_display::{
    self as disp,
    layers::{Blend, Scale, Slot, Snapshot, VideoFormat, VideoPlane},
    sig,
};
use rp_drv_mved::{
    Decode, idct, mc, model,
    unit::{Fault, Fed, Port, Queue, Unit},
};

use super::{
    Frame420, Layer, Mmio, OUT, Outcome, REF, RegisterBus, RunLog, Write, arm_guards, byte, cpu,
    guards, mv, rt, store32_volatile, us_since,
};

/// The decoder's registers through the 2700G's.
pub(super) struct Regs<'a>(pub(super) &'a mut Mmio);

impl Port for Regs<'_> {
    const TICKS_PER_MS: u32 = 3_250;
    fn read(&mut self, off: usize) -> u32 {
        super::read(self.0, off)
    }
    fn write(&mut self, off: usize, v: u32) {
        super::write(self.0, off, v);
    }
    fn window(&mut self, at: usize, v: u32) {
        self.0.write32(at, v);
    }
    fn ticks(&mut self) -> u32 {
        rt::ticks()
    }
}

/// S9c's frames: two references and the output, 640 x 480 at most
/// (552,960 bytes each), clear of the screens.
const BIG: [usize; 3] = [0x0060_0000, 0x0069_0000, 0x0072_0000];

/// A small generator (xorshift32), the same on the PC.
struct Seed(u32);

impl Seed {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    /// -`most`..=`most`.
    fn level(&mut self, most: u32) -> i16 {
        ((self.next() >> 8) % (2 * most + 1)) as i16 - most as i16
    }
}

/// S9a's frames: the name, intra, coefficients a block, their largest
/// size, the seed. No coefficients: the sweep of first coefficients.
const TRANSFORMS: [(&str, bool, u32, u32, u32); 14] = [
    ("first coefficients by fours, intra", true, 0, 0, 0),
    ("first coefficients by fours, over 128", false, 0, 0, 0),
    ("3 coefficients to 300, intra", true, 3, 300, 0x1111_1111),
    (
        "3 coefficients to 300, over 128",
        false,
        3,
        300,
        0x2222_2222,
    ),
    (
        "6 coefficients to 200, over 128",
        false,
        6,
        200,
        0x3333_3333,
    ),
    ("6 coefficients to 200, intra", true, 6, 200, 0x4444_4444),
    (
        "12 coefficients to 120, over 128",
        false,
        12,
        120,
        0x5555_5555,
    ),
    ("12 coefficients to 120, intra", true, 12, 120, 0x6666_6666),
    (
        "30 coefficients to 70, over 128",
        false,
        30,
        70,
        0x7777_7777,
    ),
    ("30 coefficients to 70, intra", true, 30, 70, 0x1234_5678),
    (
        "64 coefficients to 50, over 128",
        false,
        64,
        50,
        0x8765_4321,
    ),
    ("64 coefficients to 5, over 128", false, 64, 5, 0x0BAD_CAFE),
    (
        "2 coefficients to 1000, over 128",
        false,
        2,
        1000,
        0x0F0F_0F0F,
    ),
    (
        "1 coefficient to 2047, over 128",
        false,
        1,
        2047,
        0x7E57_AB1E,
    ),
];

/// Block `b` of 96 (macroblock `b / 6`, then its four luma blocks and two
/// chroma ones): the offset of its first pixel in the frame.
fn place(f: &Frame420, b: usize) -> usize {
    let (mb, k) = (b / 6, b % 6);
    let (col, row) = (mb % 4, mb / 4);
    let s = f.stride as usize;
    match k {
        0..=3 => (row * 16 + 8 * (k / 2)) * s + col * 16 + 8 * (k % 2),
        _ => f.chroma() + row * 8 * s + col * 8 + (k - 4) * s / 2,
    }
}

/// Block `b`'s coefficients in raster order, and the order they are sent
/// in (as drawn: not ascending, as a zigzag parser would send them).
fn coefficients(
    (intra, n, most): (bool, u32, u32),
    b: usize,
    seed: &mut Seed,
) -> ([i16; 64], [u8; 64], usize) {
    let (mut block, mut order) = ([0i16; 64], [0u8; 64]);
    if n == 0 {
        block[0] = 4 * b as i16 - if intra { 0 } else { 4 * 48 };
        return (block, order, 1);
    }
    let (mut used, mut count) = (0u64, 0);
    if intra {
        // Around the middle, so few samples clamp.
        block[0] = 1024 + seed.level(200);
        used = 1;
        count = 1;
    }
    while count < n as usize {
        let mut at = seed.next() as usize >> 9 & 63;
        while used >> at & 1 != 0 {
            at = (at + 1) & 63;
        }
        used |= 1 << at;
        order[count] = at as u8;
        block[at] = seed.level(most);
        count += 1;
    }
    (block, order, count)
}

pub(super) fn fault(what: &str, e: Fault) {
    log!(
        "    {what}: {}",
        match e {
            Fault::Job(e) => e.name(),
            Fault::Stuck(Queue::Commands) => "the command queue took no word in 50 ms",
            Fault::Stuck(_) => "a data queue took no word in 50 ms",
            Fault::NoEnd => "the frame's end never came in 50 ms",
            Fault::NoFrame => "no frame was begun",
        }
    );
}

/// A macroblock's four luma headers and one a chroma plane, after its
/// prediction (`vectors`) or alone (intra).
fn whole_macroblock(col: u32, row: u32, intra: bool) -> ([u32; 18], usize) {
    if intra {
        let mut w = [0; 18];
        w[..12].copy_from_slice(&mc::intra(col, row));
        return (w, 12);
    }
    let l = mc::vector(col as i32 * 32, row as i32 * 32);
    let c = mc::vector(col as i32 * 16, row as i32 * 16);
    let h = |x, y| mc::block(x, y, 0, false);
    (
        [
            mc::setup(0, 0),
            mc::SELECT,
            l,
            h(0, 0),
            h(8, 0),
            h(0, 8),
            h(8, 8),
            mc::position(col, row, false),
            mc::setup(1, 0),
            mc::SELECT,
            c,
            h(0, 0),
            mc::position(col, row, true),
            mc::setup(2, 0),
            mc::SELECT,
            c,
            h(0, 0),
            mc::position(col, row, true),
        ],
        18,
    )
}

pub(super) fn fill(vram: &mut [u8], at: usize, bytes: usize, v: u8) {
    let w = u32::from_le_bytes([v; 4]);
    for at in (at..at + bytes).step_by(4) {
        let _ = store32_volatile(vram, at, w);
    }
    cpu::drain_write_buffer();
}

/// S9a. Whether every frame finished, and every sample was
/// [`idct::chip`]'s; how far each lies from the ideal goes in the log.
///
/// Over any [`Port`], so the twin goes through it too: run mved-s9-0001
/// read the screen instead of the frame, which no check without a decoder
/// could see. `see` reads a byte of the memory the unit draws in; the
/// reference there is all 128.
pub(super) fn transform<P: Port>(
    unit: &mut Unit<P>,
    vram: &mut [u8],
    f: &Frame420,
    see: impl Fn(&mut Unit<P>, &[u8], usize) -> u8,
) -> (bool, bool) {
    let job = Decode {
        frame: *f,
        out: OUT,
        reference: REF,
    };
    let mut exact = true;
    for (name, intra, n, most, seed) in TRANSFORMS {
        rt::check_in();
        arm_guards(vram, OUT, f.bytes());
        let mut s = Seed(seed);
        let mut feed = || -> Result<u32, Fault> {
            unit.begin(&job, None, true, vram.len())?;
            unit.send(Queue::Coefficients, &[mc::scan(3)])?;
            for mb in 0..16 {
                let (w, len) = whole_macroblock(mb % 4, mb / 4, intra);
                unit.send(Queue::Commands, &w[..len])?;
                for k in 0..6 {
                    let (block, order, count) =
                        coefficients((intra, n, most), mb as usize * 6 + k, &mut s);
                    for (i, &at) in order[..count].iter().enumerate() {
                        unit.send(
                            Queue::Coefficients,
                            &[mc::coefficient(
                                at.into(),
                                block[at as usize],
                                i + 1 == count,
                            )],
                        )?;
                    }
                }
            }
            unit.end()?;
            unit.wait()
        };
        if let Err(e) = feed() {
            fault(name, e);
            unit.recover();
            return (false, false);
        }
        let (intact, _) = guards(vram, OUT, f.bytes());
        let base = if intra { 0 } else { 128 };
        let mut s = Seed(seed);
        let (mut off, mut far, mut ties_up, mut ties, mut clamped, mut other) = (0, 0, 0, 0, 0, 0);
        let _ = write!(RunLog, "S9a {name}; guards intact {intact}; ");
        for b in 0..96 {
            let (block, ..) = coefficients((intra, n, most), b, &mut s);
            let want = idct::ideal(&block);
            let ours = idct::chip(&block);
            let at = OUT + place(f, b);
            for (k, &w) in want.iter().enumerate() {
                let got = i32::from(see(unit, vram, at + (k / 8) * f.stride as usize + k % 8));
                let (near, tie) = idct::nearest(w);
                let near = near + base;
                if !(0..=255).contains(&near) {
                    clamped += 1;
                }
                let near = near.clamp(0, 255);
                other += u32::from(got != (ours[k] + base).clamp(0, 255));
                if tie {
                    ties += 1;
                    ties_up += u32::from(got == near);
                }
                if got != near && !(tie && got == near - 1) {
                    if off < 80 {
                        let _ = write!(RunLog, "{b}.{k}:{got}/{} ", w + base * 1024);
                    }
                    off += 1;
                    far += u32::from(got.abs_diff(near) > 1);
                }
            }
        }
        exact &= other == 0;
        log!(
            "\r\n    {off} of 6144 samples not the ideal's nearest ({far} by more than 1); ties {ties}, up {ties_up}; past 0..=255: {clamped}; {other} not the model's"
        );
        if n == 0 {
            let _ = write!(RunLog, "    each block's first pixel:");
            for b in 0..96 {
                let _ = write!(RunLog, " {}", see(unit, vram, OUT + place(f, b)));
            }
            log!();
        }
    }
    (true, exact)
}

/// S9b's luma places, in whole pixels of the reference: one a macroblock.
const PLACES: [(i32, i32); 16] = [
    (-8, 16),
    (-16, 16),
    (-40, 16),
    (56, 16),
    (64, 16),
    (100, 16),
    (16, -8),
    (16, -16),
    (16, -40),
    (16, 56),
    (16, 64),
    (16, 100),
    (-8, -8),
    (56, 56),
    (-24, 72),
    (72, -24),
];

/// S9b. Whether every frame finished, and every block read the edge.
fn edges(unit: &mut Unit<Regs>, vram: &mut [u8], f: &Frame420) -> (bool, bool) {
    let job = Decode {
        frame: *f,
        out: OUT,
        reference: REF,
    };
    let s = f.stride as i32;
    let (w, h) = (f.width as i32, f.height as i32);
    // Around the picture: 0x33 before it, 0x77 beside it, 0x99 after.
    fill(vram, REF - 0x4000, 0x4000, 0x33);
    fill(vram, REF, f.bytes(), 0x77);
    fill(vram, REF + f.bytes(), 0x4000, 0x99);
    let mut put = |x: i32, y: i32, v: [u8; 4]| {
        let _ = store32_volatile(vram, REF + (y * s + x) as usize, u32::from_le_bytes(v));
    };
    for y in 0..h {
        for x in (0..w).step_by(4) {
            put(
                x,
                y,
                core::array::from_fn(|k| mv::noise(x as u32 + k as u32, y as u32)),
            );
            if y < h / 2 && x < w / 2 {
                for p in 0..2 {
                    let v = |k| mv::noise(x as u32 + k as u32 + 100 * (p + 1), y as u32);
                    put(x + p as i32 * s / 2, h + y, core::array::from_fn(v));
                }
            }
        }
    }
    cpu::drain_write_buffer();
    let mut all = true;
    for (name, flags, part) in [
        ("whole pixels", 0, 0),
        ("half a pixel both ways", 0, 1),
        ("a quarter both ways", mc::QUARTER, 1),
    ] {
        rt::check_in();
        arm_guards(vram, OUT, f.bytes());
        let per = if flags & mc::QUARTER != 0 { 4 } else { 2 };
        let mut feed = || -> Result<u32, Fault> {
            unit.begin(&job, None, false, vram.len())?;
            for mb in 0..16u32 {
                let (x, y) = PLACES[mb as usize];
                let (col, row) = (mb % 4, mb / 4);
                let c = mc::vector(x + part, y + part);
                unit.send(
                    Queue::Commands,
                    &[
                        mc::setup(0, flags),
                        mc::SELECT,
                        mc::vector(x * per + part, y * per + part),
                        mc::position(col, row, false),
                        mc::setup(1, 0),
                        mc::SELECT,
                        c,
                        mc::position(col, row, true),
                        mc::setup(2, 0),
                        mc::SELECT,
                        c,
                        mc::position(col, row, true),
                    ],
                )?;
            }
            unit.end()?;
            unit.wait()
        };
        if let Err(e) = feed() {
            fault(name, e);
            unit.recover();
            return (false, false);
        }
        let (intact, _) = guards(vram, OUT, f.bytes());
        log!("S9b {name}; guards intact {intact}: pixels as the edge repeated / as memory holds");
        for (mb, &(x, y)) in PLACES.iter().enumerate() {
            let (col, row) = (mb as i32 % 4, mb as i32 / 4);
            // Luma, then the two chroma planes: where the plane starts,
            // its size, the block's.
            let planes = [
                (0, w, h, 16, (x * per + part, y * per + part), flags),
                (h * s, w / 2, h / 2, 8, (x + part, y + part), 0),
                (h * s + s / 2, w / 2, h / 2, 8, (x + part, y + part), 0),
            ];
            let _ = write!(RunLog, "    ({x}, {y}):");
            let mut first = None;
            for (p, (start, pw, ph, n, v, flags)) in planes.into_iter().enumerate() {
                let at = |x: i32, y: i32| byte(vram, (REF as i32 + start + y * s + x) as usize);
                let edge = |x: i32, y: i32| at(x.clamp(0, pw - 1), y.clamp(0, ph - 1));
                let (mut as_edge, mut as_memory) = (0, 0);
                for by in 0..n {
                    for bx in 0..n {
                        let o = OUT as i32 + start + (row * n + by) * s + col * n + bx;
                        let got = byte(vram, o as usize);
                        as_edge += i32::from(got == model::predict(edge, bx, by, v, flags));
                        as_memory += i32::from(got == model::predict(at, bx, by, v, flags));
                    }
                }
                let _ = write!(RunLog, " {as_edge}/{as_memory}");
                if as_edge != n * n && p == 0 {
                    first = Some(OUT + ((row * n + 4) * s + col * n) as usize);
                }
                all &= as_edge == n * n;
            }
            if let Some(at) = first {
                let _ = write!(RunLog, "; row 4");
                for k in 0..16 {
                    let _ = write!(RunLog, " {:02x}", byte(vram, at + k));
                }
            }
            log!();
        }
    }
    (true, all)
}

/// S9c's kinds of frame.
const KINDS: [&str; 9] = [
    "copied",
    "half a pixel both ways",
    "a quarter both ways",
    "two references, both half a pixel",
    "four vectors",
    "predicted, 2 blocks of 4 coefficients",
    "predicted, 6 blocks of 10 coefficients",
    "intra, 6 blocks of 20 coefficients",
    "predicted, 6 blocks of the CPU's residuals",
];

/// One whole frame of `kind`.
fn frame(
    unit: &mut Unit<Regs>,
    f: &Frame420,
    kind: usize,
    vram_len: usize,
) -> Result<(Fed, u32, u32), Fault> {
    let job = Decode {
        frame: *f,
        out: BIG[2],
        reference: BIG[0],
    };
    let t0 = rt::ticks();
    unit.begin(&job, Some(BIG[1]), kind != 8, vram_len)?;
    if matches!(kind, 5..=7) {
        unit.send(Queue::Coefficients, &[mc::scan(3)])?;
    }
    let mut data = [0u32; 120];
    let per = [0, 0, 0, 0, 0, 4, 10, 20, 0][kind];
    for (k, d) in data.iter_mut().enumerate() {
        *d = if kind == 8 {
            mc::residuals(3, -3)
        } else if per != 0 {
            let i = k % per;
            mc::coefficient(i as u32, 40 - 2 * i as i16, i + 1 == per)
        } else {
            0
        };
    }
    let (cols, rows) = (f.width / 16, f.height / 16);
    for row in 0..rows {
        rt::check_in();
        for col in 0..cols {
            // Nothing here points past the picture, whatever S9b found.
            let (dx, dy) = (
                i32::from(col + 1 < cols && row + 1 < rows),
                i32::from(col + 1 < cols && row + 1 < rows),
            );
            let (x, y) = (col as i32 * 32, row as i32 * 32);
            let still = (0, 0);
            match kind {
                0 => unit.send(Queue::Commands, &mc::predicted(col, row, 0, still, still))?,
                1 => unit.send(
                    Queue::Commands,
                    &mc::predicted(col, row, 0, (dx, dy), (dx, dy)),
                )?,
                2 => unit.send(
                    Queue::Commands,
                    &mc::predicted(col, row, mc::QUARTER, (dx, dy), (dx, dy)),
                )?,
                3 => {
                    let plane = |p: u32, x: i32, y: i32| {
                        [
                            mc::setup(p, mc::TWO),
                            mc::SELECT,
                            mc::vector(x + dx, y + dy),
                            mc::vector2(x + dx, y + dy, true) | mc::SECOND_REFERENCE,
                            mc::position(col, row, p != 0),
                        ]
                    };
                    unit.send(Queue::Commands, &plane(0, x, y))?;
                    unit.send(Queue::Commands, &plane(1, x / 2, y / 2))?;
                    unit.send(Queue::Commands, &plane(2, x / 2, y / 2))?;
                }
                4 => {
                    for q in 0..4 {
                        let (right, lower) = (q & 1, q >> 1);
                        unit.send(
                            Queue::Commands,
                            &[
                                mc::setup_quarter(0),
                                mc::select(right != 0, lower != 0),
                                mc::vector(x + 16 * right + dx, y + 16 * lower + dy),
                            ],
                        )?;
                    }
                    unit.send(Queue::Commands, &[mc::position(col, row, false)])?;
                    let p = mc::predicted(col, row, 0, still, still);
                    unit.send(Queue::Commands, &p[4..])?;
                }
                5 => {
                    let (w, _) = whole_macroblock(col, row, false);
                    // Blocks 0 and 3 of the luma alone.
                    unit.send(
                        Queue::Commands,
                        &[
                            w[0], w[1], w[2], w[3], w[6], w[7], w[8], w[9], w[10], w[12], w[13],
                            w[14], w[15], w[17],
                        ],
                    )?;
                    unit.send(Queue::Coefficients, &data[..8])?;
                }
                6 | 7 => {
                    let (w, n) = whole_macroblock(col, row, kind == 7);
                    unit.send(Queue::Commands, &w[..n])?;
                    unit.send(Queue::Coefficients, &data[..6 * per])?;
                }
                _ => {
                    let (w, n) = whole_macroblock(col, row, false);
                    unit.send(Queue::Commands, &w[..n])?;
                    for _ in 0..6 {
                        unit.send(Queue::Residuals, &data[..32])?;
                    }
                }
            }
        }
    }
    let fed = unit.end()?;
    let sent = us_since(t0);
    unit.wait()?;
    Ok((fed, sent, us_since(t0)))
}

/// S9c. Whether every frame finished.
fn speed(unit: &mut Unit<Regs>, vram: &mut [u8]) -> bool {
    let t0 = rt::ticks();
    for _ in 0..1_000 {
        let _ = unit.port().read(mv::reg::FIFO);
    }
    let read = us_since(t0);
    let t0 = rt::ticks();
    for _ in 0..1_000 {
        // The first reference's address: written before every frame, no
        // queue behind it.
        unit.port().write(mv::dreg::REFERENCE, 0);
    }
    let _ = unit.port().read(mv::reg::FIFO);
    log!(
        "S9c 1,000 reads of the level register {read} us; 1,000 register writes and a read {} us",
        us_since(t0)
    );
    for (w, h) in [(320, 240), (640, 480)] {
        let Some(f) = Frame420::new(w, h) else {
            return false;
        };
        fill(vram, BIG[0], f.bytes(), 100);
        fill(vram, BIG[1], f.bytes(), 60);
        for (kind, name) in KINDS.into_iter().enumerate() {
            match frame(unit, &f, kind, vram.len()) {
                Ok((fed, sent, whole)) => log!(
                    "S9c {w} x {h} {name}: whole in {whole} us (fed in {sent}); {} words, {} looks, {} us waiting for a queue; its middle pixel {}",
                    fed.words,
                    fed.looks,
                    fed.waited / 13 * 4,
                    byte(vram, BIG[2] + (h / 2 * f.stride + w / 2) as usize)
                ),
                Err(e) => {
                    fault(name, e);
                    unit.recover();
                    // The residual queue's room is the one guess here: a
                    // stop there says nothing against the rest.
                    if kind != 8 {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// S9d: the noise picture as the decoder lays it out, and packed as the
/// video plane has always been given it.
fn on_the_plane(regs: &mut Mmio, vram: &mut [u8]) -> Outcome {
    let (w, h) = (320u32, 240u32);
    let Some(f) = Frame420::new(w, h) else {
        return Outcome::Failed;
    };
    let packed = VideoPlane::new(VideoFormat::Yuv420, w as u16, h as u16, BIG[1]);
    let noise =
        |x: u32, y: u32| u32::from_le_bytes(core::array::from_fn(|k| mv::noise(x + k as u32, y)));
    for y in 0..h {
        for x in (0..w).step_by(4) {
            let v = noise(x, y);
            let _ = store32_volatile(vram, BIG[0] + (y * f.stride + x) as usize, v);
            let _ = store32_volatile(vram, BIG[1] + y as usize * packed.stride + x as usize, v);
        }
    }
    for y in 0..h / 2 {
        for x in (0..w / 2).step_by(4) {
            for (p, to) in [packed.u_offset, packed.v_offset].into_iter().enumerate() {
                // Smooth chroma: the plane may filter it, the same both ways.
                let v = noise(x / 16 * 16 + 500 * (p as u32 + 1), y / 8);
                let from = BIG[0] + f.chroma() + (y * f.stride + x) as usize;
                let _ = store32_volatile(vram, from + p * f.stride as usize / 2, v);
                let _ = store32_volatile(vram, to + y as usize * packed.stride / 2 + x as usize, v);
            }
        }
    }
    cpu::drain_write_buffer();
    let beside = VideoPlane {
        offset: BIG[0],
        stride: f.stride as usize,
        u_offset: BIG[0] + f.chroma(),
        v_offset: BIG[0] + f.chroma() + f.stride as usize / 2,
        ..packed
    };
    const REFRESH: u32 = 54_000;
    let found = Snapshot::take(regs);
    let layer = Layer {
        slot: Slot::Middle,
        blend: Blend::Opaque,
    };
    let mut signature = [0u32; 4];
    for (k, (name, plane, half)) in [
        ("one after the other", packed, true),
        ("side by side, VUBASE bit 31 clear", beside, false),
        ("side by side, bit 31 set", beside, true),
        ("one after the other again", packed, true),
    ]
    .into_iter()
    .enumerate()
    {
        rt::check_in();
        disp::video_show(regs, &plane, layer, Scale::NONE);
        if !half {
            let u = regs.read32(disp::layers::reg::VUBASE);
            regs.write32(disp::layers::reg::VUBASE, u & !(1 << 31));
        }
        for _ in 0..3 {
            let _ = sig::next(regs, rt::ticks, REFRESH);
        }
        let _ = disp::ack_events(regs, u32::MAX);
        let a = sig::next(regs, rt::ticks, REFRESH).unwrap_or(0);
        let b = sig::next(regs, rt::ticks, REFRESH).unwrap_or(0);
        signature[k] = a;
        log!(
            "S9d {name}: signature 0x{a:08x}, the next refresh's 0x{b:08x}; events 0x{:x}",
            disp::ack_events(regs, 0)
        );
    }
    disp::video_hide(regs);
    found.restore(regs);
    let same = |k: usize| signature[0] != 0 && signature[k] == signature[0];
    log!(
        "S9d the same on the panel as one after the other: bit 31 clear {}, set {}; the control again {}",
        same(1),
        same(2),
        same(3)
    );
    if same(3) && (same(1) || same(2)) {
        Outcome::Passed
    } else {
        Outcome::Surprise
    }
}

/// All of S9, in order; the verdicts of a, b, c and d.
pub(super) fn run(
    regs: &mut Mmio,
    vram: &mut [u8],
    f: &Frame420,
    mut step: impl FnMut(&mut [u8], &str),
) -> [Outcome; 4] {
    let judged = |ran: bool, right: bool| match (ran, right) {
        (false, _) => Outcome::Failed,
        (true, true) => Outcome::Passed,
        (true, false) => Outcome::Surprise,
    };
    let mut unit = Unit::new(Regs(&mut *regs));
    step(vram, "STEP 1 OF 4: TRANSFORM");
    fill(vram, REF, f.bytes(), 128);
    let (ran, right) = transform(&mut unit, vram, f, |_, vram, at| byte(vram, at));
    let a = judged(ran, right);
    step(vram, "STEP 2 OF 4: PICTURE EDGES");
    let (ran, right) = edges(&mut unit, vram, f);
    let b = judged(ran, right);
    step(vram, "STEP 3 OF 4: SPEED");
    let c = judged(speed(&mut unit, vram), true);
    unit.recover();
    step(vram, "STEP 4 OF 4: VIDEO PLANE");
    let d = on_the_plane(regs, vram);
    [a, b, c, d]
}
