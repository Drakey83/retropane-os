//! Test L (`RP_GLESFEAT_LINE`): unattended, read back, about 20 seconds, at
//! the clock the loader set, every register put back.
//!
//! - **L1 (R960):** does the TA's end (status bit 4) reach GPIO85? Dell's
//!   handler takes it there (`0x130` `0x87F5`: a claim); render done, proven
//!   there by `rp-mbx3d` version 24, is the control in the same scene.
//! - **L2 (backlog 17):** does the 2D engine's job end (status bit 10)? And
//!   does an enabled bit left set hide the next edge?
//! - **L3:** a 2D job waited for by the fence, by the status word and asleep
//!   on the line: the time to notice, the CPU awake, and whether polling
//!   over the chip's own bus slows the engine.
//! - **L4 (R135):** the engine's "over" against every rule in `over.rs`.
//! - **L5 (R25):** local memory read back by words, by DMA and by cache lines.
//!
//! *Stop rules, one run:* no edge in every master-enabled L1 case while its
//! render-done control edged: bit 4 doesn't reach the line, R960 closed. No
//! L4 rule at 0 wrong: fitted on the PC from the logged samples.

use super::*;
use crate::over;
use rp_hal_api::DmaEngine;

/// GPIO85's edges since [`Line::arm`], and the tick of the first.
static EDGES: rt::Global<(u32, u32)> = rt::Global::new((0, 0));

const GPDR2: usize = 0x014;
const PIN85: u32 = 1 << 21;
const MINTENABLE: usize = 0x018;
const DINTRE: usize = 0x217C;
/// `0x130` bit 15: the MBX core's master enable.
const MASTER: u32 = 1 << 15;

/// In the interrupt handler: the edge's time.
fn on_edge(id: u32) {
    if id == rp_hal_pxa27x::soc::gpio_line(85) {
        let now = rt::ticks();
        EDGES.with(|e| *e = (e.0 + 1, if e.0 == 0 { now } else { e.1 }));
    }
}

struct Line(rt::IrqLine);

impl Line {
    /// The core's bits and enables set to `enables`, everything pending
    /// cleared, the line armed and the count at 0.
    fn arm(&mut self, e: &mut Engine<Mmio>, enables: u32) {
        e.regs.write32(ENABLE, 0);
        e.regs.write32(CLEAR, 0xFFFF);
        let _ = e.regs.read32(STATUS);
        e.regs.write32(ENABLE, enables);
        self.again();
    }

    /// The count at 0 and the line armed again, the chip untouched.
    fn again(&mut self) {
        rt::delay_us(20);
        let _ = self.0.take();
        self.0.done();
        rt::delay_us(20);
        if self.0.take() {
            self.0.done();
        }
        EDGES.with(|e| *e = (0, 0));
    }

    /// Edges since the arming and the first one's microseconds from `t0`.
    fn seen(&mut self, t0: u32) -> (u32, Option<u32>) {
        let (n, at) = EDGES.with(|e| *e);
        (n, (n > 0).then(|| at.wrapping_sub(t0) / 13 * 4))
    }
}

pub(super) fn run(e: &mut Engine<Mmio>, vram: &mut [u8]) {
    log!("L: the 2700G's interrupt line, 2D waits, \"over\", read-back (R960, R135, R25)");
    let found = [
        (MINTENABLE, e.regs.read32(MINTENABLE)),
        (DINTRE, e.regs.read32(DINTRE)),
        (ENABLE, e.regs.read32(ENABLE)),
    ];
    let mut gpio = rt::take_gpio();
    let dir = gpio.as_mut().map(|g| {
        let d = g.read32(GPDR2);
        g.write32(GPDR2, d & !PIN85);
        d
    });
    rt::set_signal_hook(on_edge);
    let line = rt::take_gpio_irq(85, rt::Edge::Both);
    e.regs.write32(DINTRE, 0);
    rp_drv_mbx_display::ack_events(&mut e.regs, 0xF);
    e.regs.write32(MINTENABLE, 0x800F);
    if let Some(l) = line {
        let mut line = Line(l);
        ta_line(e, vram, &mut line);
        rt::check_in();
        job_line(e, &mut line);
        rt::check_in();
        waits(e, vram, &mut line);
        rt::check_in();
        order(e, vram, &mut line);
    } else {
        log!("L: GPIO85's interrupt unavailable: L1-L3 not run");
    }
    e.regs.write32(ENABLE, 0);
    e.regs.write32(CLEAR, 0xFFFF);
    rt::check_in();
    over_rules(e, vram);
    rt::check_in();
    read_back(e, vram);
    rp_drv_mbx_display::ack_events(&mut e.regs, 0xF);
    for (off, v) in found.into_iter().rev() {
        e.regs.write32(off, v);
    }
    if let (Some(g), Some(d)) = (gpio.as_mut(), dir) {
        g.write32(GPDR2, d);
    }
    log!("L: done, the enables and GPIO85 put back");
}

/// L1: one full-screen quad through the TA, then its render, under each
/// enable word; the edge's time against the poll's.
#[inline(never)]
fn ta_line(e: &mut Engine<Mmio>, vram: &mut [u8], line: &mut Line) {
    let l = lay();
    let mut st = [0u32; 64];
    let n = u_quad(
        &mut st,
        0,
        m3::depth_test(TSP_SMOOTH, m3::depth::LESS, true),
        ISP_ALWAYS,
        (0.0, 0.0, 480.0, 640.0),
        0.5,
        0xFF00_00FF,
    );
    let ta = m3::ta::Layout {
        tail: l.tail as u32,
        tail_bytes: TAIL_SIZE as u32,
        regions: l.ta_regions as u32,
        width: W,
        height: H,
    };
    let clock = m3::ta::Clock {
        now: rt::ticks,
        ticks_per_ms: rt::TICK_HZ / 1000,
    };
    // (`0x130` before the feed, which adds bit 4 and `run` bit 2;
    // MINTENABLE)
    for (base, mint) in [
        (0, 0x800F),
        (MASTER, 0x800F),
        (MASTER, 0x8004),
        (0x87F5, 0x800F),
        (MASTER, 0x800B),
    ] {
        for round in 0..3 {
            let _ = m3::ta::clear(vram, &ta);
            cpu::drain_write_buffer();
            e.regs.write32(MINTENABLE, mint);
            line.arm(e, base);
            let ready = m3::ta::Ready::set_up_by_caller(m3::ta::ParamMemory {
                at: l.pm as u32,
                size: l.pm_size,
                table: l.pm_table as u32,
            });
            let t0 = rt::ticks();
            let fed = {
                let mut f = m3::ta::Feed::start(&mut e.regs, &ready, &ta, clock, 200_000);
                let _ = m3::ta::draws(&[&st[..n]]).all(|item| f.put(item));
                f.finish()
            };
            let left = e.regs.read32(STATUS) & 0xFFFF;
            rt::delay_us(100);
            let (edges, at) = line.seen(t0);
            // The render: bit 2, the control.
            e.regs.write32(CLEAR, 0xFFFF);
            line.again();
            let (mut t3, len) = table();
            for p in &mut t3[..len] {
                if p.0 == 0x608 {
                    p.1 = l.ta_regions as u32;
                }
                if let Some(o) = FULL_TABLE.iter().find(|o| o.0 == p.0) {
                    p.1 = o.1;
                }
            }
            let t1 = rt::ticks();
            let done = fed.done && super::run(e, &t3[..len], RENDER_DONE, 200_000);
            let us = RENDER_US.with(|u| *u);
            rt::delay_us(100);
            let (redges, rat) = line.seen(t1);
            log!(
                "  L1 0x130 0x{base:04x}+, MINTENABLE 0x{mint:04x}, {round}: TA done {} at {} us, {edges} edges, the first at {at:?} us (status left 0x{left:04x}); render done {done} at {us} us, {redges} edges, the first at {rat:?} us",
                fed.done,
                fed.ta_us
            );
            if !done {
                let ok = u_recover(e, vram);
                log!("    (recovered with the 3D clock cycled: {ok})");
            }
        }
    }
    e.regs.write32(MINTENABLE, 0x800F);
}

/// A full-screen 32-bit fill (about 6 ms at the loader's clock).
fn full_fill(colour: u32) -> [u32; 7] {
    rp_image::need(
        cmd::fill(
            Format::BPP32,
            TARGET,
            STRIDE,
            (0, 0, W as u16, H as u16),
            colour,
        ),
        "a 2D rectangle",
    )
}

/// An end-of-batch word alone, before a job and outside its time. The chip
/// takes the job-end word and goes on (run mbx-blend-0050); the emulator
/// doesn't know it and skips all that follows up to the next end of batch,
/// which swallowed the next job's drawing.
fn resync(e: &mut Engine<Mmio>) {
    let _ = e.submit(&[cmd::FLUSH]);
}

/// Polls until `bit` sets; its microseconds from `t0`, or `None` at 60 ms.
fn poll_bit(e: &mut Engine<Mmio>, bit: u32, t0: u32) -> Option<u32> {
    while us_since(t0) < 60_000 {
        if e.regs.read32(STATUS) & bit != 0 {
            return Some(us_since(t0));
        }
    }
    None
}

/// L2: a fill and the job-end word under each enable word, then the bit
/// left set while the next one comes.
#[inline(never)]
fn job_line(e: &mut Engine<Mmio>, line: &mut Line) {
    for en in [0, cmd::STATUS_JOB_END, MASTER | cmd::STATUS_JOB_END, 0x87F5] {
        for round in 0..2 {
            resync(e);
            line.arm(e, en);
            let t0 = rt::ticks();
            let sent = e.submit(&full_fill(GREY)).is_ok() && e.submit(&[cmd::JOB_END]).is_ok();
            let bit = poll_bit(e, cmd::STATUS_JOB_END, t0);
            rt::delay_us(100);
            let (edges, at) = line.seen(t0);
            log!(
                "  L2 0x130 0x{en:04x}, {round}: sent {sent}, bit 10 polled at {bit:?} us, {edges} edges, the first at {at:?} us"
            );
        }
    }
    line.arm(e, MASTER | cmd::STATUS_JOB_END);
    let mut edges = [0u32; 3];
    for (k, n) in edges.iter_mut().enumerate() {
        if k == 2 {
            e.regs.write32(CLEAR, cmd::STATUS_JOB_END);
        }
        line.again();
        resync(e);
        let t0 = rt::ticks();
        let _ = e.submit(&full_fill(GREY));
        let _ = e.submit(&[cmd::JOB_END]);
        rt::delay_us(15_000);
        *n = line.seen(t0).0;
    }
    log!(
        "  L2 edges with bit 10 clear before the job {}, left set {}, cleared again {} (0 in the middle: a wake must clear every enabled bit)",
        edges[0],
        edges[1],
        edges[2]
    );
}

/// How a 2D job's end is waited for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Fence,
    Status,
    Tick,
    Line,
}

/// Submits `words`, a fence and the job-end word, and waits `how`: total
/// and CPU-awake microseconds, and whether the fence had landed when the
/// wait ended (`None`: 100 ms passed).
fn wait_job(
    e: &mut Engine<Mmio>,
    vram: &[u8],
    line: &mut Line,
    words: &[u32],
    how: How,
) -> Option<(u32, u32, bool)> {
    resync(e);
    line.arm(e, MASTER | cmd::STATUS_JOB_END);
    let n = e.next_fence();
    let t0 = rt::ticks();
    e.submit(words).ok()?;
    e.submit(&cmd::fence(FENCE, n)).ok()?;
    e.submit(&[cmd::JOB_END]).ok()?;
    let mut asleep = 0u32;
    loop {
        let over = match how {
            How::Fence | How::Tick => load32_volatile(vram, FENCE) == Some(n),
            How::Status => e.regs.read32(STATUS) & cmd::STATUS_JOB_END != 0,
            How::Line => line.0.take(),
        };
        if over {
            break;
        }
        if us_since(t0) > 100_000 {
            return None;
        }
        let nap = match how {
            How::Tick => rt::TICK_HZ / 1000,
            How::Line => rt::TICK_HZ / 20,
            _ => continue,
        };
        let from = rt::ticks();
        rt::sleep_until(from.wrapping_add(nap), || false);
        asleep += rt::ticks().wrapping_sub(from);
    }
    let all = rt::ticks().wrapping_sub(t0);
    let landed = load32_volatile(vram, FENCE) == Some(n);
    if how == How::Line {
        line.0.done();
    }
    Some((all / 13 * 4, (all - asleep) / 13 * 4, landed))
}

/// L3: three jobs, four ways, eight times each, the ways interleaved so a
/// drift falls on all of them alike.
#[inline(never)]
fn waits(e: &mut Engine<Mmio>, vram: &mut [u8], line: &mut Line) {
    // A nap must really nap (a signal left pending would end each at once,
    // and "asleep" would read as awake below).
    line.again();
    let t0 = rt::ticks();
    rt::sleep_until(t0.wrapping_add(rt::TICK_HZ / 200), || false);
    let nap = us_since(t0);
    log!(
        "  L3 a 5,000 us nap took {nap} us: {}",
        if nap >= 4_990 {
            "naps hold"
        } else {
            "ENDED EARLY, the awake times below are too high"
        }
    );
    let whole = (0, 0, W as u16, H as u16);
    let (copy, nc) = rp_image::need(
        cmd::copy(
            Format::BPP32,
            (0x0040_0000, STRIDE),
            (TARGET, STRIDE),
            (0, 0),
            whole,
            0,
        ),
        "a 2D rectangle",
    );
    let (blend, nb) = rp_image::need(
        cmd::blit(
            (Format::BPP32, 0x0040_0000, STRIDE as i32),
            (Format::BPP32, TARGET, STRIDE as i32),
            (0, 0),
            whole,
            cmd::ROP_SRCCOPY,
            cmd::OP_BLEND,
            0,
        ),
        "a 2D rectangle",
    );
    let mut frame = [0u32; 2 + 10 + 10];
    frame[..2].copy_from_slice(&cmd::blend(cmd::BLEND_DELL_TEXT));
    frame[2..2 + nc].copy_from_slice(&copy[..nc]);
    frame[2 + nc..2 + nc + nb].copy_from_slice(&blend[..nb]);
    let fill = full_fill(GREY);
    let small = rp_image::need(
        cmd::fill(Format::BPP32, TARGET, STRIDE, (0, 0, 32, 32), GREY),
        "a 2D rectangle",
    );
    let jobs: [(&str, &[u32]); 3] = [
        ("a 32 x 32 fill", &small),
        ("a full-screen fill", &fill),
        ("a full-screen copy and blend", &frame[..2 + nc + nb]),
    ];
    let ways = [
        ("the fence polled", How::Fence),
        ("the status word polled", How::Status),
        ("asleep a millisecond at a time", How::Tick),
        ("asleep on the line", How::Line),
    ];
    for (job, words) in jobs {
        let mut total = [[0u32; 8]; 4];
        let mut awake = [[0u32; 8]; 4];
        let mut bad = [0u32; 4];
        for k in 0..8 {
            rt::check_in();
            for (w, (_, how)) in ways.into_iter().enumerate() {
                match wait_job(e, vram, line, words, how) {
                    Some((t, a, landed)) => {
                        total[w][k] = t;
                        awake[w][k] = a;
                        bad[w] += u32::from(!landed);
                    }
                    None => bad[w] += 100,
                }
            }
        }
        for (w, (way, _)) in ways.into_iter().enumerate() {
            total[w].sort_unstable();
            awake[w].sort_unstable();
            log!(
                "  L3 {job}, {way}: noticed after median {} us (best {}, worst {}), the CPU awake median {} us; ended before the fence landed {} (100s: never ended)",
                total[w][4],
                total[w][0],
                total[w][7],
                awake[w][4],
                bad[w]
            );
        }
    }
}

/// L3's proof that the line can stand for the fence: 400 jobs of many
/// sizes slept for, the fence and the job's last pixel read at each wake.
#[inline(never)]
fn order(e: &mut Engine<Mmio>, vram: &mut [u8], line: &mut Line) {
    let (mut early, mut never, mut pixel, mut worst) = (0u32, 0u32, 0u32, 0u32);
    for k in 0..400u32 {
        if k % 50 == 0 {
            rt::check_in();
        }
        let (w, h) = (1 + k * 37 % 480, 1 + k * 53 % 640);
        let colour = 0xFF00_0000 | k.wrapping_mul(0x0001_3579) & 0x00FF_FFFF;
        let fill = rp_image::need(
            cmd::fill(
                Format::BPP32,
                TARGET,
                STRIDE,
                (0, 0, w as u16, h as u16),
                colour,
            ),
            "a 2D rectangle",
        );
        match wait_job(e, vram, line, &fill, How::Line) {
            Some((_, _, landed)) => {
                early += u32::from(!landed);
                pixel += u32::from(px(vram, w - 1, h - 1) != colour);
                let at = EDGES.with(|e| e.1);
                worst = worst.max(us_since(at));
            }
            None => never += 1,
        }
        if never == 10 {
            log!(
                "  L3 order given up after {} jobs: the line isn't waking",
                k + 1
            );
            break;
        }
    }
    log!(
        "  L3 order, 400 jobs asleep on the line: woke before the fence landed {early}, before the last pixel {pixel}, never woke {never}; the longest from the edge to this check {worst} us"
    );
}

/// L4: 512 x 512 pixels of `over::sample` blended by the engine onto 32
/// bits, every rule judged on every channel; raw samples logged.
#[inline(never)]
fn over_rules(e: &mut Engine<Mmio>, vram: &mut [u8]) {
    const SRC: usize = 0x0040_0000;
    const DST: usize = 0x0050_0000;
    const SIDE: u32 = 512;
    const ROW: i32 = SIDE as i32 * 4;
    for n in 0..SIDE * SIDE {
        let (s, d) = over::sample(n);
        let _ = store32_volatile(vram, SRC + 4 * n as usize, s);
        let _ = store32_volatile(vram, DST + 4 * n as usize, d);
        if n % 0x1_0000 == 0 {
            rt::check_in();
        }
    }
    cpu::drain_write_buffer();
    resync(e);
    let (b, nb) = rp_image::need(
        cmd::blit(
            (Format::BPP32, DST, ROW),
            (Format::BPP32, SRC, ROW),
            (0, 0),
            (0, 0, SIDE as u16, SIDE as u16),
            cmd::ROP_SRCCOPY,
            cmd::OP_BLEND,
            0,
        ),
        "a 2D rectangle",
    );
    let done = e
        .submit(&cmd::blend(cmd::BLEND_DELL_TEXT))
        .and_then(|()| e.submit(&b[..nb]))
        .and_then(|()| e.finish(vram, 400_000))
        .is_ok();
    let mut wrong = [0u32; over::RULES.len()];
    let mut alpha = [0u32; 4];
    for n in 0..SIDE * SIDE {
        let got = load32_volatile(vram, DST + 4 * n as usize).unwrap_or(0);
        let (s, d) = over::sample(n);
        over::judge(&mut wrong, (s, d), got);
        let a = s >> 24;
        for (k, want) in [
            0xFF,
            over::RULES[0].1(a, a, 0xFF),
            over::RULES[1].1(a, a, 0xFF),
            a,
        ]
        .into_iter()
        .enumerate()
        {
            alpha[k] += u32::from(got >> 24 != want.min(255));
        }
        if n % 0x4000 == 0 {
            rt::check_in();
        }
    }
    log!(
        "  L4 \"over\" (0x09100000), 32 bits onto 32, done {done}: channels wrong of {} by each rule:",
        3 * SIDE * SIDE
    );
    for ((name, _), n) in over::RULES.iter().zip(wrong) {
        log!("    {n:7} {name}");
    }
    log!(
        "    the alpha byte of {} pixels: not 255 {}, not the model's rule {}, not the second rule {}, not the source's {}",
        SIDE * SIDE,
        alpha[0],
        alpha[1],
        alpha[2],
        alpha[3]
    );
    // Raw, for a fit on the PC: 24 pixels a line from `over::sample(n)`.
    for k in 0..43u32 {
        let _ = write!(RunLog, "  L4 raw {:05x}:", k * 24);
        for n in k * 24..(k + 1) * 24 {
            let _ = write!(
                RunLog,
                " {:08x}",
                load32_volatile(vram, DST + 4 * n as usize).unwrap_or(0)
            );
        }
        log!("");
    }
    let off = cmd::blend(0);
    let _ = e.submit(&off).and_then(|()| e.finish(vram, 100_000));
}

fn sum(words: impl Iterator<Item = u32>) -> u32 {
    words.fold(0x811C_9DC5, |h, w| (h ^ w).wrapping_mul(0x0100_0193))
}

/// L5: 256 KiB read back three ways, each checked against the pattern, and
/// again after the engine has redrawn it (a stale cache line would show).
#[inline(never)]
fn read_back(e: &mut Engine<Mmio>, vram: &mut [u8]) {
    const AT: usize = 0x0040_0000;
    const WORDS: usize = 0x1_0000;
    const CS3: u32 = 0x0C00_0000;
    let Some(scratch) = rp_hal_x51v::devices::take_scratch() else {
        log!("  L5 no scratch SDRAM: not run");
        return;
    };
    let mut dma = rt::take_dma(rp_hal_pxa27x::dma_map::SD);
    let pattern = |k: usize| (k as u32).wrapping_mul(0x9E37_79B9) ^ 0x5A5A_0000;
    for redrawn in [false, true] {
        for k in 0..WORDS {
            let _ = store32_volatile(vram, AT + 4 * k, pattern(k));
        }
        cpu::drain_write_buffer();
        let want = if redrawn {
            // Read once by lines, then drawn over by the engine.
            let bytes = &mut scratch[..4 * WORDS];
            let _ = rt::read_local_by_lines(AT as u32, as_words(bytes));
            let fill = rp_image::need(
                cmd::fill(Format::BPP32, AT, 1024, (0, 0, 256, 256), 0xFF13_5791),
                "a 2D rectangle",
            );
            let _ = e.submit(&fill).and_then(|()| e.finish(vram, 100_000));
            sum((0..WORDS).map(|_| 0xFF13_5791))
        } else {
            sum((0..WORDS).map(pattern))
        };
        for way in ["words", "DMA", "cache lines"] {
            rt::check_in();
            let bytes = &mut scratch[..4 * WORDS];
            bytes.fill(0);
            log!("  L5 {way} about to read (a hang from here is this way's)");
            let t0 = rt::ticks();
            let ran = match way {
                "words" => {
                    for (k, w) in as_words(bytes).iter_mut().enumerate() {
                        *w = load32_volatile(vram, AT + 4 * k).unwrap_or(0);
                    }
                    true
                }
                "DMA" => dma.as_mut().is_some_and(|d| {
                    let armed = d.arm_copy_from_device_memory(CS3 + AT as u32, bytes);
                    let mut done = None;
                    while armed && done.is_none() && us_since(t0) < 200_000 {
                        done = d.done();
                    }
                    if armed && done.is_none() {
                        d.abort();
                    }
                    done == Some(true)
                }),
                _ => rt::read_local_by_lines(AT as u32, as_words(bytes)),
            };
            let us = us_since(t0);
            let right = sum(as_words(bytes).iter().copied()) == want;
            log!(
                "  L5 256 KiB by {way}{}: {us} us ({} KB/s), ran {ran}, right {right}",
                if redrawn {
                    ", redrawn by the engine"
                } else {
                    ""
                },
                4 * WORDS as u64 * 1000 / u64::from(us.max(1))
            );
        }
    }
}

/// The scratch bytes as words (word-aligned by its place; empty if not,
/// which every check of the run would show as a wrong sum).
fn as_words(bytes: &mut [u8]) -> &mut [u32] {
    rp_hal_mem::bytes_as_words_mut(bytes).unwrap_or(&mut [])
}
