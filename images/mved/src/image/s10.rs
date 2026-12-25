//! S10: whole films on the chip, unattended.
//!
//! The clips are generated patterns (`tools/video/clips.py`), packed into
//! the image. Each is decoded three times:
//!
//! - **exact:** every word goes to the chip and to its software twin at
//!   once ([`Both`]), and every picture of the two is compared byte by
//!   byte. The twin agrees with FFmpeg on the PC, so no difference in
//!   any picture means the X51v draws the film right. Where one differs
//!   the twin takes the chip's picture over, so the next is judged on its
//!   own and one wrong rule doesn't hide a second.
//! - **speed:** as a player feeds it, the next picture parsed as soon as
//!   the last is drawn, times by kind of picture.
//! - **the parser alone:** what the CPU pays with no chip at all.

use rp_drv_mved::{
    Frame420,
    twin::Twin,
    unit::{Fault, Port, Unit},
};
use rp_mpeg4::{Decoder, Kind, Macroblock, Sink, Vol, Vop};
use rp_video::{
    clip::{Clip, ROOM, Stream},
    draw::{Frames, Turn, picture},
    draw::{SUM, add},
};

use super::{
    Mmio, Outcome, REF, RunLog, Write, byte, cpu, load32_volatile, rt,
    s9::{Regs, transform},
    us_since,
};

include!(concat!(env!("OUT_DIR"), "/clips.rs"));

/// The first of the three frames, and what each has: a 640 x 480 one is
/// 552,960 bytes. Clear of the screens and the 2D engine's fence.
const FRAMES: usize = 0x0060_0000;
const EACH: usize = 0x0009_0000;
const END: usize = FRAMES + 3 * EACH;

/// The chip and its twin, fed the same words; the chip's own answers.
struct Both<'a, 'b> {
    chip: Regs<'a>,
    twin: Twin<&'b mut [u8]>,
}

impl Port for Both<'_, '_> {
    const TICKS_PER_MS: u32 = <Regs<'_> as Port>::TICKS_PER_MS;
    fn read(&mut self, off: usize) -> u32 {
        self.chip.read(off)
    }
    fn write(&mut self, off: usize, v: u32) {
        self.chip.write(off, v);
        self.twin.write(off, v);
    }
    fn window(&mut self, at: usize, v: u32) {
        self.chip.window(at, v);
        self.twin.window(at, v);
    }
    fn ticks(&mut self) -> u32 {
        self.chip.ticks()
    }
}

/// Which frame is which anchor.
struct Anchors {
    turn: Turn,
    past: usize,
    future: usize,
}

impl Anchors {
    const fn new(turn: Turn) -> Self {
        Self {
            turn,
            past: 0,
            future: 1,
        }
    }

    /// The frames `vop` is drawn from and into.
    fn next(&mut self, vop: &Vop, frame: Frame420) -> Frames {
        let anchor = vop.kind != Kind::B;
        if anchor {
            core::mem::swap(&mut self.past, &mut self.future);
        }
        let at = |k: usize| FRAMES + k * EACH;
        Frames {
            frame,
            turn: self.turn,
            out: at(if anchor { self.future } else { 2 }),
            past: at(self.past),
            future: at(if anchor { self.past } else { self.future }),
        }
    }
}

/// The parser, and the room a clip's tables are read in.
struct Reader {
    decoder: &'static mut Decoder,
    room: &'static mut [u8],
}

/// Every coded picture of `film`, in the file's order, until `each` says
/// stop; false if it is no film the parser takes.
fn pictures(
    film: &'static [u8],
    reader: &mut Reader,
    mut each: impl FnMut(&mut Decoder, &Vol, &Vop, &[u8]) -> bool,
) -> bool {
    let Reader { decoder, room } = reader;
    let mut file = film;
    let Ok(mut clip) = Clip::open(&mut file, room) else {
        return false;
    };
    decoder.clear();
    if decoder.find(clip.video_setup(), &mut 0).is_err() {
        return false;
    }
    while let Some(p) = clip.next(&mut file) {
        if p.stream != Stream::Video {
            continue;
        }
        let at = p.at as usize;
        let Some(data) = film.get(at..at + p.len as usize) else {
            return false;
        };
        let mut from = 0;
        loop {
            match decoder.find(data, &mut from) {
                Ok(Some(vop)) => {
                    let Some(vol) = decoder.vol().copied() else {
                        return false;
                    };
                    if vop.coded && !each(decoder, &vol, &vop, data) {
                        return true;
                    }
                }
                Ok(None) => break,
                Err(_) => return false,
            }
        }
    }
    true
}

fn layout(vol: &Vol, turn: Turn) -> Option<Frame420> {
    let (cols, rows) = vol.size();
    let (w, h) = turn.size(cols as u32 * 16, rows as u32 * 16);
    Frame420::new(w, h).filter(|f| f.bytes() <= EACH)
}

/// What one picture's comparison found.
#[derive(Default)]
struct Differ {
    /// Bytes off by one, by two, by more.
    by: [u32; 3],
    /// The first: its place in the frame, the twin's byte, the chip's.
    first: Option<(usize, u8, u8)>,
}

/// The chip's frame at `at` against the twin's, which takes it over.
fn compare(vram: &[u8], twin: &mut [u8], f: &Frame420, at: usize) -> Differ {
    let mut d = Differ::default();
    let s = f.stride as usize;
    let rows = f.height as usize * 3 / 2;
    for y in 0..rows {
        let luma = y < f.height as usize;
        for x in (0..s).step_by(4) {
            let shown = if luma {
                x < f.width as usize
            } else {
                x % (s / 2) < f.width as usize / 2
            };
            if !shown {
                continue;
            }
            let place = at + y * s + x;
            let chip = load32_volatile(vram, place).unwrap_or(0).to_le_bytes();
            let ours = &mut twin[place..place + 4];
            if ours == chip {
                continue;
            }
            for k in 0..4 {
                let by = ours[k].abs_diff(chip[k]);
                if by != 0 {
                    d.by[usize::from(by.min(3)) - 1] += 1;
                    d.first.get_or_insert((y * s + x + k, ours[k], chip[k]));
                }
            }
            ours.copy_from_slice(&chip);
        }
    }
    d
}

/// Whether every picture was drawn, and every one the twin's.
fn exact(
    regs: &mut Mmio,
    vram: &mut [u8],
    twin: &mut [u8],
    reader: &mut Reader,
    film: &'static [u8],
    turn: Turn,
) -> (bool, bool) {
    super::s9::fill(vram, FRAMES, END - FRAMES, 0);
    twin[FRAMES..END].fill(0);
    let mut unit = Unit::new(Both {
        chip: Regs(regs),
        twin: Twin::new(twin),
    });
    let mut anchors = Anchors::new(turn);
    let (mut count, mut same, mut concealed, mut failed) = (0u32, 0u32, 0u32, false);
    let mut by = [0u32; 3];
    let read = pictures(film, reader, |decoder, vol, vop, data| {
        rt::check_in();
        let Some(f) = layout(vol, turn) else {
            log!("    a size the frames have no room for");
            failed = true;
            return false;
        };
        let frames = anchors.next(vop, f);
        let done = picture(decoder, &mut unit, data, vop, &frames, vram.len())
            .and_then(|(report, _)| unit.wait().map(|_| report));
        match done {
            Ok(report) => concealed += report.concealed,
            Err(e) => {
                super::s9::fault("a picture", e);
                failed = true;
                return false;
            }
        }
        cpu::drain_write_buffer();
        let d = compare(vram, unit.port().twin.memory, &f, frames.out);
        if let Some((at, ours, chip)) = d.first {
            // The first few in full; the counts cover the rest.
            if count - same < 6 {
                let s = f.stride as usize;
                log!(
                    "    picture {count} ({:?}): {} bytes off by 1, {} by 2, {} by more; the first at row {} (of {}), column {}: twin {ours}, chip {chip}",
                    vop.kind,
                    d.by[0],
                    d.by[1],
                    d.by[2],
                    at / s,
                    f.height * 3 / 2,
                    at % s
                );
            }
            for (all, n) in by.iter_mut().zip(d.by) {
                *all += n;
            }
        } else {
            same += 1;
        }
        count += 1;
        true
    });
    let odd = unit.port().twin.oddity;
    log!(
        "  exact, {turn:?}: {same} of {count} pictures byte for byte the twin's; bytes off by 1 {}, 2 {}, more {}; {concealed} macroblocks concealed; oddity {odd:?}{}",
        by[0],
        by[1],
        by[2],
        if read {
            ""
        } else {
            "; the file did not read to its end"
        }
    );
    (read && !failed && count != 0, same == count)
}

/// The film by the twin alone: the film path proven with no chip (the
/// emulator has none), and what drawing in software would cost. The sum
/// is `decode`'s on the PC (`services/video/examples/decode.rs`).
fn alone(twin: &mut [u8], reader: &mut Reader, film: &'static [u8]) {
    let turn = Turn::Upright;
    twin[FRAMES..END].fill(0);
    let mut unit = Unit::new(Twin::new(twin));
    let mut anchors = Anchors::new(turn);
    let (mut count, mut sum, mut took) = (0u32, SUM, 0u32);
    pictures(film, reader, |decoder, vol, vop, data| {
        rt::check_in();
        let Some(f) = layout(vol, turn) else {
            return false;
        };
        let frames = anchors.next(vop, f);
        let t0 = rt::ticks();
        let done = picture(decoder, &mut unit, data, vop, &frames, END).is_ok();
        let done = done && unit.wait().is_ok();
        took += rt::ticks().wrapping_sub(t0);
        sum = add(sum, &unit.port().memory[frames.out..][..f.bytes()]);
        count += u32::from(done);
        done
    });
    log!(
        "  the twin alone: {count} pictures, sum 0x{sum:08x}, {} us each",
        us(took / count.max(1))
    );
}

/// Times of one kind of picture, in ticks.
#[derive(Clone, Copy, Default)]
struct Cost {
    count: u32,
    /// Parsing and feeding, the waits for room taken out.
    cpu: u32,
    /// Waiting for room in a queue.
    room: u32,
    /// From the last word to the frame's end.
    tail: u32,
    /// The slowest whole picture.
    worst: u32,
    words: u32,
}

const fn us(ticks: u32) -> u32 {
    ticks / 13 * 4
}

/// The film as a player feeds it; whether every picture was drawn.
fn speed(
    regs: &mut Mmio,
    vram_len: usize,
    reader: &mut Reader,
    film: &'static [u8],
    turn: Turn,
) -> bool {
    let mut unit = Unit::new(Regs(regs));
    let mut anchors = Anchors::new(turn);
    let mut costs = [Cost::default(); 3];
    let mut failed: Option<Fault> = None;
    let t0 = rt::ticks();
    pictures(film, reader, |decoder, vol, vop, data| {
        rt::check_in();
        let Some(f) = layout(vol, turn) else {
            return false;
        };
        let frames = anchors.next(vop, f);
        let from = rt::ticks();
        let done = picture(decoder, &mut unit, data, vop, &frames, vram_len);
        let sent = rt::ticks();
        match done.and_then(|(_, fed)| unit.wait().map(|_| fed)) {
            Ok(fed) => {
                let end = rt::ticks();
                let c = &mut costs[vop.kind as usize];
                c.count += 1;
                c.cpu += sent.wrapping_sub(from).saturating_sub(fed.waited);
                c.room += fed.waited;
                c.tail += end.wrapping_sub(sent);
                c.worst = c.worst.max(end.wrapping_sub(from));
                c.words += fed.words;
                true
            }
            Err(e) => {
                failed = Some(e);
                false
            }
        }
    });
    let whole = us_since(t0);
    let count: u32 = costs.iter().map(|c| c.count).sum();
    for (c, name) in costs.iter().zip(["I", "P", "B"]) {
        if c.count != 0 {
            log!(
                "  speed {turn:?} {name}: {} pictures; each {} us of CPU, {} us waiting for room, {} us to its end after the last word; {} words; the slowest whole {} us",
                c.count,
                us(c.cpu / c.count),
                us(c.room / c.count),
                us(c.tail / c.count),
                c.words / c.count,
                us(c.worst)
            );
        }
    }
    log!(
        "  speed, {turn:?}: {count} pictures in {whole} us, {} a second",
        u64::from(count) * 1_000_000 / u64::from(whole.max(1))
    );
    if let Some(e) = failed {
        super::s9::fault("a picture", e);
    }
    failed.is_none() && count != 0
}

/// A sink that keeps nothing.
struct Nothing;

impl Sink for Nothing {
    type Error = ();
    fn macroblock(&mut self, _: &Macroblock<'_>) -> Result<(), ()> {
        Ok(())
    }
}

fn parser(reader: &mut Reader, film: &'static [u8]) {
    let (mut count, mut worst, mut all) = (0u32, 0u32, 0u32);
    pictures(film, reader, |decoder, _, vop, data| {
        rt::check_in();
        let t0 = rt::ticks();
        let _ = decoder.picture(data, vop, &mut Nothing);
        let took = rt::ticks().wrapping_sub(t0);
        count += 1;
        all += took;
        worst = worst.max(took);
        true
    });
    log!(
        "  the parser alone: {} us a picture, the slowest {} us",
        us(all / count.max(1)),
        us(worst)
    );
}

/// All of S10; whether the films were drawn, whether they are the twin's,
/// and whether they were fed at speed.
pub(super) fn run(
    regs: &mut Mmio,
    vram: &mut [u8],
    mut step: impl FnMut(&mut [u8], &str),
) -> [Outcome; 3] {
    static DECODER: rt::Slot<Decoder> = rt::Slot::new();
    let (Some(decoder), Some(pool)) = (
        DECODER.put_in(Decoder::new_in),
        rp_hal_x51v::devices::take_ram_pool_bytes(),
    ) else {
        return [Outcome::Failed; 3];
    };
    // The twin's memory is the 2700G's, place for place.
    let (twin, rest) = pool.split_at_mut(END);
    let reader = &mut Reader {
        decoder,
        room: &mut rest[..ROOM],
    };
    rt::cycle_counter_start();
    let (c0, t0) = (rt::cycles(), rt::ticks());
    rt::delay_us(10_000);
    log!(
        "S10: {} clips; the CPU at {} MHz",
        CLIPS.len(),
        rt::cycles().wrapping_sub(c0) / us_since(t0).max(1)
    );
    // The transform's arithmetic (S9a, whose run read the wrong place): by
    // the twin, which must come out right, then by the chip.
    if let Some(f) = Frame420::new(64, 64) {
        twin[REF..REF + f.bytes()].fill(128);
        let mut unit = Unit::new(Twin::new(&mut *twin));
        log!("S10 the transform, by the twin:");
        let (ran, same) = transform(&mut unit, vram, &f, |u, _, at| u.port().memory[at]);
        log!("S10 the transform by the twin: ran {ran}, exact {same}");
        step(vram, "TRANSFORM");
        super::s9::fill(vram, REF, f.bytes(), 128);
        let mut unit = Unit::new(Regs(regs));
        log!("S10 the transform, by the chip:");
        let (ran, same) = transform(&mut unit, vram, &f, |_, vram, at| byte(vram, at));
        log!("S10 the transform by the chip: ran {ran}, exact {same}");
    }
    let (mut drawn, mut right, mut fed) = (!CLIPS.is_empty(), true, true);
    let mut first = true;
    for &(name, film) in CLIPS {
        log!("S10 {name}: {} bytes", film.len());
        step(vram, name);
        if first {
            alone(twin, reader, film);
            first = false;
        }
        // Turned by the decoder (ADR-0042 rule 4) as well as upright.
        for turn in [Turn::Upright, Turn::Right] {
            let (ran, same) = exact(regs, vram, twin, reader, film, turn);
            drawn &= ran;
            right &= same;
            fed &= ran && speed(regs, vram.len(), reader, film, turn);
        }
        parser(reader, film);
    }
    let judged = |ran: bool, right: bool| match (ran, right) {
        (false, _) => Outcome::Failed,
        (true, true) => Outcome::Passed,
        (true, false) => Outcome::Surprise,
    };
    [
        judged(drawn, true),
        judged(drawn, right),
        judged(drawn && fed, true),
    ]
}
