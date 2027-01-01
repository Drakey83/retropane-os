//! The X51v as an old program has it: its glass, its stylus, its buttons.
//!
//! Rule 0. On Windows Mobile a tap goes from the touch driver to the window
//! system's process, to its queue, to the program, and a 240 by 320 program
//! has every pixel it draws doubled by a driver on its way. Here the program
//! reads the chips itself as it asks for a message, through the same
//! pressure filter as RetroPane's own screens, and only the rows and
//! columns that changed are put on the glass, two pixels a word. (Doubled by
//! the CPU for now; the 2700G enlarges them once how it looks is picked:
//! R1135, docs/design/legacy-layer.md.)

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::RefCell;

use rp_ce_load::solid::{PICTURE, Solid, TEXTURES, Tools};
use rp_ce_load::sys::desk::{Input, Screen};
use rp_ce_load::windows::Rect;
use rp_drv_mbx_display::layers::Layer;
use rp_drv_mbx_display::{Display, Plane, flip_start, graphics_set, scan_line};
use rp_drv_mbx3d::ta;
use rp_drv_pxa_gpio::{Gpio, GpioPin};
use rp_drv_pxa_keypad::{Button, Keypad, Pressed};
use rp_drv_pxa_ssp::Ssp;
use rp_drv_tsc2046::{Spread, Step, Tsc2046, channel};
use rp_hal_api::DmaEngine;
use rp_hal_ce::{HZ, Program, Shared, ticks};
use rp_hal_mem::{load32_volatile, store32_volatile};
use rp_hal_pxa27x::dma::{Dma, chain_descriptor};
use rp_hal_pxa27x::{Mmio, cpu, dma_map, rt};
use rp_hal_x51v::{MBX_VRAM_SIZE, devices};
use rp_touch_cal::{Calibration, Filter, Pen, Sample};

/// The glass.
const GLASS: (u16, u16) = (480, 640);
/// The touch chip's select and pen lines (docs/hw/touch.md).
const TS_CS: u8 = 24;
const TS_PENIRQ: u8 = 94;
/// The buttons and the stylus are read no more often than this, us.
const EVERY: u64 = 4_000;
/// How long a landing is looked at without a pause until it is sure, ms:
/// most are after 11 (docs/hw/touch.md). Once a tap at most.
const LANDING: u32 = 40;

type Pin = GpioPin<'static, Mmio>;

/// The stylus and the buttons.
struct Pad {
    keypad: Keypad<Mmio>,
    held: Pressed,
    touch: Tsc2046<Ssp<Mmio>, Pin, Pin>,
    spread: Spread,
    /// A stylus reading is under way.
    reading: bool,
    filter: Filter,
    read_at: u64,
}

/// The 2700G: its registers and memory, the picture shown in it, and its 3D
/// while a game has that.
struct Glass {
    regs: Mmio,
    vram: &'static mut [u8],
    plane: Plane,
    solid: Option<Solid>,
    /// Where the picture over the program's is, while that is shown.
    front: Option<usize>,
    /// The chip ran at the OS's own speed as it was taken: it goes back so,
    /// with no step under a lit picture.
    fast: bool,
    carrier: Carrier,
    /// When a picture was put aside last, and which ([`rp_last_scene::ASIDE`]).
    aside: (u32, usize),
}

/// What puts a whole picture on the glass while the program goes on.
///
/// Rule 0. Windows Mobile gives such a program the glass itself: nothing is
/// copied, and its half-drawn pictures are seen. Copied by the CPU here one
/// took 31 ms of it (X51v, Pocket Duke3D, 2026-12-30). The PXA270's own DMA
/// moves it in 20 (30 MB/s, the bus's limit) with 84% of the CPU left to the
/// program (X51v, docs/hw/2700g.md, runs E and BX).
struct Carrier {
    dma: Option<Dma>,
    /// Its orders, kept while they run.
    chain: Vec<u32>,
    /// It is at work.
    busy: bool,
    /// What [`tag`] wrote last: the carrier goes round it.
    tag: Rect,
}

/// The 2700G's memory as the DMA has it.
const VRAM_PHYS: u32 = 0x0C00_0000;
/// Bytes one order moves at most: whole bursts, under its field's 8,191.
const ORDER: usize = 8160;
/// A picture smaller than this goes by the CPU: 3 ms.
const LEAST: usize = 64 * 1024;
/// It has never taken so long, ticks (200 ms; a whole picture: 20).
const LONGEST: u32 = rt::TICK_HZ / 5;

impl Carrier {
    /// `len` bytes from the program's `src` to `dst` in the chip's memory,
    /// added to its orders.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn add(&mut self, src: u32, dst: usize, len: usize) {
        for k in (0..len).step_by(ORDER) {
            let n = (len - k).min(ORDER) as u32;
            let (from, to) = (src + k as u32, VRAM_PHYS + (dst + k) as u32);
            // (the kernel links them)
            self.chain
                .extend_from_slice(&chain_descriptor(None, from, to, n));
        }
    }

    /// Rows `part.t` to `part.b` of the program's screen `s`, whole ones,
    /// sent to `offset` in the chip's memory. False: they are the CPU's.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn send(&mut self, s: Screen, part: Rect, offset: usize) -> bool {
        let row = 2 * s.w as usize;
        let len = (part.b - part.t).max(0) as usize * row;
        if len < LEAST || !(s.at | offset as u32).is_multiple_of(8) {
            return false;
        }
        let place = |x: i32, y: i32| (2 * (y * s.w + x)).cast_unsigned();
        self.chain.clear();
        // round the tag, which goes on after it and would flicker
        for p in part.without(self.tag) {
            let (at, wide) = (place(p.l, p.t), place(p.r - p.l, 0) as usize);
            let (mut rows, mut len) = ((p.b - p.t) as usize, wide);
            if wide == row {
                // (whole rows lie one behind the other)
                (rows, len) = (1, rows * row);
            }
            for k in 0..rows {
                let at = at as usize + k * row;
                self.add(s.at + at as u32, offset + at, len);
            }
        }
        // (it reads the memory, not the cache)
        cpu::clean_range(s.at + place(0, part.t), len as u32);
        self.busy = self
            .dma
            .as_mut()
            .is_some_and(|dma| dma.arm_chain(&self.chain));
        self.busy
    }

    /// It has put down what it carried. One that never says so is not asked
    /// again.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn wait(&mut self) {
        if !core::mem::take(&mut self.busy) {
            return;
        }
        let Some(dma) = &mut self.dma else { return };
        let t0 = rt::ticks();
        loop {
            match dma.done() {
                Some(true) => return,
                None if rt::ticks().wrapping_sub(t0) < LONGEST => rt::delay_us(20),
                _ => break,
            }
        }
        dma.abort();
        self.dma = None;
        rt::log(b"the picture's DMA never ended: the CPU copies\n");
    }
}

/// Where a picture over the program's goes: nothing of the 3D's is there
/// ([`TEXTURES`] and what is before them).
const OVER: usize = 0x0070_0000;
const _: () = assert!(OVER + PICTURE <= TEXTURES.0 as usize && OVER == rp_last_scene::ASIDE[1]);

const TOOLS: Tools = Tools {
    clock: ta::Clock {
        now: rt::ticks,
        ticks_per_ms: rt::TICK_HZ / 1000,
    },
    delay: rt::delay_us,
    drain: cpu::drain_write_buffer,
};

/// The 2700G's bus timing for a clock step (the kernel's to keep, where a
/// program isn't let).
fn bus_timing(c: rp_drv_mbx_display::clock::Cs3) {
    let _ = rp_hal_pxa27x::diag::set_cs3_vlio(c.0, c.1, c.2);
}

/// Word `k` of those that say what is put aside.
const fn says(k: usize) -> usize {
    rp_last_scene::ASIDE_SAYS + 4 * k
}

impl Glass {
    /// `part` of the program's screen, each pixel `t` each way, to the picture
    /// at `offset`.
    fn put(&mut self, s: Screen, part: Rect, offset: usize, t: usize) {
        let stride = self.plane.stride;
        if t == 1
            && (part.l, part.r) == (0, s.w)
            && stride == 2 * s.w as usize
            && self.solid.is_none()
            && self.carrier.send(s, part, offset)
        {
            return;
        }
        // (whole words on the glass: from an even pixel to an even one)
        let (l, r) = (part.l & !1, ((part.r + 1) & !1).min(s.w));
        let (from, n) = (2 * l as usize, 2 * (r - l) as usize);
        for y in part.t..part.b {
            let at = s.at + (y * s.w * 2).cast_unsigned() + from as u32;
            let to = offset + y as usize * t * stride + from * t;
            let Some(rows) = self.vram.get_mut(to..to + (t - 1) * stride + n * t) else {
                return;
            };
            Program.bytes(at, n, &mut |px| {
                if t == 1 {
                    rows.copy_from_slice(px);
                    return;
                }
                // each pixel a word: twice across; the row twice down
                let (one, two) = rows.split_at_mut(stride);
                let one = &mut one[..2 * n];
                let words = one
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(two.as_chunks_mut::<4>().0);
                for ((a, b), p) in words.zip(px.as_chunks::<2>().0) {
                    let w = [p[0], p[1], p[0], p[1]];
                    *a = w;
                    *b = w;
                }
            });
        }
    }

    /// Where a picture is to be put aside now, if one is due: said to be
    /// there already, for whoever asks once the program has ended.
    #[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
    fn aside(&mut self) -> Option<usize> {
        const EVERY: u32 = rp_last_scene::ASIDE_EVERY * (rt::TICK_HZ / 1000);
        let (last, k) = self.aside;
        let now = rt::ticks();
        if now.wrapping_sub(last) < EVERY {
            return None;
        }
        self.aside = (now, 1 - k);
        let at = rp_last_scene::ASIDE[k];
        // (not over the picture that is seen, nor over a box above it)
        let near = |from: usize| from < at + PICTURE && at < from + PICTURE;
        if near(self.plane.offset) || self.front.is_some_and(near) {
            return None;
        }
        let had = load32_volatile(self.vram, says(3))?;
        store32_volatile(self.vram, says(1 + k), now);
        store32_volatile(self.vram, says(3), had | 1 << k);
        Some(at)
    }

    /// The picture over the program's: [`OVER`], or the memory's start where
    /// the program's own is in the way.
    fn over(&self) -> usize {
        let from = self.plane.offset;
        let end = from + self.plane.stride * usize::from(GLASS.1);
        if end <= OVER || from >= OVER + PICTURE {
            OVER
        } else {
            0
        }
    }

    /// The display pointed at the picture that is to be seen, between two
    /// frames of the panel's (or at once, if it stands still).
    fn aim(&mut self) {
        let mut plane = self.plane;
        if let Some(at) = self.front {
            plane.offset = at;
            plane.stride = 2 * usize::from(GLASS.0);
        }
        for _ in 0..200_000 {
            if flip_start(scan_line(&mut self.regs)) {
                break;
            }
        }
        graphics_set(&mut self.regs, &plane, Layer::SOLO, false);
    }

    /// The 3D core taken, the picture shown first moved to where it draws
    /// (where Windows Mobile and our loader leave it; the emulator doesn't).
    fn take_solid(&mut self) -> bool {
        if self.solid.is_none() {
            self.carrier.wait();
            let from = self.plane.offset;
            if from != 0 {
                self.vram.copy_within(from..from + PICTURE, 0);
                self.plane.offset = 0;
                self.aim();
            }
            // (the OS's own speed, 149.5 / 2 (ADR-0035's ladder), and not
            // Windows Mobile's, which the shell leaves for a game's runner)
            use rp_drv_mbx_display::clock;
            let r = &mut self.regs;
            if !self.fast
                && !clock::step(r, clock::Rung::TOP, rt::delay_us, bus_timing)
                    .is_some_and(|a| a.unwritten == 0)
            {
                let _ = clock::put_back(r, rt::delay_us, bus_timing);
            }
            self.solid = Solid::open(r, self.vram, TOOLS);
        }
        self.solid.is_some()
    }
}

/// The board's lines, which the stylus and the sound share.
type Lines = RefCell<Gpio<Mmio>>;

/// It all, and what it did that hasn't been given yet.
struct Device {
    lines: Option<&'static Lines>,
    pad: Option<Pad>,
    glass: Option<Glass>,
    /// How much larger the glass is than the program's screen.
    times: i32,
    given: [Option<Input>; 16],
    /// The program was told that the OS asks it to end.
    told: bool,
    /// A test build's own presses: when it began (its ticks), and the ms
    /// since of the last one made ([`rp_ce_load::hands`]).
    hands: Option<(&'static str, u32, u32)>,
}

static DEVICE: Shared<Device> = Shared::new(Device {
    lines: None,
    pad: None,
    glass: None,
    times: 2,
    given: [None; 16],
    told: false,
    hands: None,
});

/// The program at `path` is about to run: what a test build does in it by
/// itself, from now on (`RP_CE_HANDS`).
pub fn hands(path: &[u8]) {
    if let Some(all) = option_env!("RP_CE_HANDS") {
        let script = rp_ce_load::hands::of(all, path);
        DEVICE.with(|d| d.hands = Some((script, rt::ticks(), 0)));
    }
}

/// Takes the device, before the program's first thread runs. `small`: the
/// program draws for 240 by 320.
pub fn take(small: bool) {
    let glass = glass();
    // (kept for the rest of the run)
    let lines = rt::take_gpio().map(|bus| &*Box::leak(Box::new(RefCell::new(Gpio::new(bus)))));
    let pad = lines.and_then(pad);
    DEVICE.with(|d| {
        d.lines = lines;
        d.pad = pad;
        d.glass = glass;
        d.times = if small { 2 } else { 1 };
    });
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn glass() -> Option<Glass> {
    let (regs, vram) = rp_hal_ce::screen()?;
    let mut display = Display::new(regs);
    let (plane, _) = display.adopt(MBX_VRAM_SIZE as usize);
    let mut regs = display.into_inner();
    let fast = {
        use rp_drv_mbx_display::clock::Rung;
        let now = Rung::now(&mut regs);
        (now.speed, now.div) == (Rung::TOP.speed, Rung::TOP.div)
    };
    let end = plane.offset + plane.stride * usize::from(GLASS.1);
    let fits = plane.height >= GLASS.1 && plane.stride >= 2 * usize::from(GLASS.0);
    // (another program's, before this one)
    store32_volatile(vram, says(0), rp_last_scene::ASIDE_MARK);
    store32_volatile(vram, says(3), 0);
    (fits && end <= vram.len()).then_some(Glass {
        regs,
        vram,
        plane,
        solid: None,
        front: None,
        fast,
        carrier: Carrier {
            dma: rt::take_dma(dma_map::UDC),
            chain: Vec::new(),
            busy: false,
            tag: Rect::new(0, 0, 0, 0),
        },
        aside: (rt::ticks(), 0),
    })
}

/// `f` with the board's lines, while nothing else reads or sets one.
pub fn lines<R>(f: impl FnOnce(&'static Lines) -> Option<R>) -> Option<R> {
    DEVICE.with(|d| f(d.lines?))
}

fn pad(gpio: &'static Lines) -> Option<Pad> {
    let mut keypad = Keypad::new(rt::take_keypad()?);
    keypad.enable();
    {
        // (Windows Mobile leaves the select line the port's frame signal)
        let mut g = gpio.borrow_mut();
        g.make_output(TS_CS, true);
        g.set_function(TS_CS, 0);
        g.make_input(TS_PENIRQ);
    }
    let mut ssp = Ssp::new(rt::take_ssp1()?);
    ssp.configure_spi(2_600_000);
    let pins = (GpioPin::new(gpio, TS_CS), GpioPin::new(gpio, TS_PENIRQ));
    let mut touch = Tsc2046::new(ssp, pins.0, pins.1);
    // (one reading arms its pen line)
    let _ = touch.read(channel::X);
    // (what is held as it starts is the shell's press, not the program's)
    let held = keypad.scan().held;
    Some(Pad {
        keypad,
        held,
        touch,
        spread: Spread::default(),
        reading: false,
        filter: Filter::new(),
        read_at: 0,
    })
}

/// A button by the number Windows Mobile gives it.
const fn key(b: Button) -> Option<u8> {
    Some(match b {
        Button::Left => 0x25,
        Button::Up => 0x26,
        Button::Right => 0x27,
        Button::Down => 0x28,
        Button::Enter => 0x0D,
        Button::Calendar => 0xC1,
        Button::Contacts => 0xC2,
        Button::Mail => 0xC3,
        Button::Home => 0xC4,
        Button::Record => 0xC5,
        // (the radio is off in a game: "next weapon" in the GLES ones)
        Button::Wifi => 0xC6,
    })
}

impl Device {
    fn put(&mut self, i: Input) {
        // (full: a move is given up, never a press or a lift)
        let move_only = matches!(i, Input::Pen(..));
        let free = self.given.iter().position(Option::is_none);
        // A move nobody has taken yet is where the stylus is now, as in
        // Windows Mobile's own queue; the landing before it stays.
        let last = free.unwrap_or(self.given.len());
        if move_only
            && let Some([Some(Input::Pen(..)), was @ Some(Input::Pen(..))]) =
                self.given.get_mut(last.saturating_sub(2)..last)
        {
            *was = Some(i);
            return;
        }
        match free {
            Some(at) => self.given[at] = Some(i),
            None if move_only => {}
            None => {
                let old = self
                    .given
                    .iter()
                    .position(|g| matches!(g, Some(Input::Pen(..))));
                let at = old.unwrap_or(0);
                self.given.copy_within(at + 1.., at);
                if let Some(last) = self.given.last_mut() {
                    *last = Some(i);
                }
            }
        }
    }

    /// How long until the stylus's next reading says more, us, while one is
    /// under way or it is landing or leaving; 0: nothing to wait for.
    fn stylus_due(&self) -> u32 {
        let Some(pad) = &self.pad else { return 0 };
        if pad.reading {
            return pad.spread.settles_us() as u32;
        }
        let now = ticks() * 1_000_000 / u64::from(HZ);
        if pad.filter.unsettled((now / 1_000) as u32, LANDING) {
            EVERY.saturating_sub(now.saturating_sub(pad.read_at)).max(1) as u32
        } else {
            0
        }
    }

    fn look(&mut self) {
        // (Power held: a word of the board's page read, nothing else)
        if !self.told && devices::quit_asked() {
            self.told = true;
            self.put(Input::Close);
        }
        let now = ticks() * 1_000_000 / u64::from(HZ);
        let Some(pad) = &mut self.pad else { return };
        let due = now.saturating_sub(pad.read_at) >= EVERY;
        if !due && !pad.reading {
            return;
        }
        let (was, mut pressed) = (pad.held, pad.held);
        if due {
            pad.read_at = now;
            pressed = pad.keypad.scan().held;
            pad.held = pressed;
        }
        let pen = match pad.touch.spread(&mut pad.spread, now) {
            Step::Wait => {
                pad.reading = true;
                Pen::Nothing
            }
            Step::Read(t) => {
                pad.reading = false;
                let s = t.map(|t| Sample {
                    x: t.x,
                    y: t.y,
                    z1: t.z1,
                });
                pad.filter.sample(s, (now / 1_000) as u32)
            }
        };
        for (b, down) in was.changes(pressed) {
            if let Some(k) = key(b) {
                self.put(Input::Key(k, down));
            }
        }
        match pen {
            Pen::Down(x, y) | Pen::Move(x, y) => {
                let (x, y) = Calibration::X51V_DEFAULT.to_screen(x, y, GLASS);
                let t = self.times;
                self.put(Input::Pen(i32::from(x) / t, i32::from(y) / t));
            }
            Pen::Up(..) => self.put(Input::Up),
            Pen::Hold(..) | Pen::Nothing => {}
        }
    }
}

/// What the stylus or a button did, the oldest first.
///
/// A reading of the stylus is four turns with a wait between, made for a
/// shell that comes by hundreds of times a second. A game comes once a
/// frame: its taps took 12 frames and more to be seen, and short ones were
/// lost (Warcraft II, 2026-12-29). So a reading begun is ended here, and a
/// landing or a lift is looked at until it is sure.
pub fn input() -> Option<Input> {
    loop {
        let (i, wait) = look();
        if i.is_some() || wait == 0 {
            return i;
        }
        // (the device is let go meanwhile; other threads run in the long one)
        if wait < 1_000 {
            rt::delay_us(wait);
        } else {
            rp_hal_ce::nap(wait.div_ceil(1_000));
        }
    }
}

/// What the buttons and the stylus do is seen and kept, whatever the program
/// is at: called every few ms by the thread that keeps the sound going.
///
/// Iterate: Windows Mobile's keypad and touch drivers each have a thread
/// woken by an interrupt, and queue what they see. Until 2026-12-30 ours was
/// looked at only when the program asked for a message: Duke Nukem 3D draws
/// for up to 0.4 s in between, and every press of 0.3 s made in that time was
/// lost. Ours uses the one thread that is awake anyway: no second one, no
/// interrupt, and no more than one look each 4 ms.
pub fn watch() {
    loop {
        let wait = DEVICE.with(|d| {
            d.look();
            d.stylus_due()
        });
        if wait == 0 || wait >= 1_000 {
            return;
        }
        rt::delay_us(wait);
    }
}

/// One look: what there is, and how long until there may be more, us.
fn look() -> (Option<Input>, u32) {
    DEVICE.with(|d| {
        if let Some((script, t0, last)) = d.hands {
            let ms = rt::ticks().wrapping_sub(t0) / (rt::TICK_HZ / 1000);
            if let Some((i, at)) = rp_ce_load::hands::next(script, last, ms) {
                d.hands = Some((script, t0, at));
                return (Some(i), 0);
            }
        }
        if let Some(g) = &mut d.glass
            && let Some(s) = &mut g.solid
        {
            s.poll(&mut g.regs, g.vram);
        }
        if d.given[0].is_none() {
            d.look();
        }
        let i = d.given[0].take();
        d.given.rotate_left(1);
        (i, d.stylus_due())
    })
}

/// The program's screen, in its own pixels.
pub fn size() -> (i32, i32) {
    let t = DEVICE.with(|d| d.times);
    (i32::from(GLASS.0) / t, i32::from(GLASS.1) / t)
}

/// `part` of the program's screen put on the glass.
pub fn show(s: Screen, part: Rect) {
    if SAMPLING {
        sample::frame();
    }
    DEVICE.with(|d| {
        let t = d.times as usize;
        let Some(g) = &mut d.glass else { return };
        // (the chip may be drawing in it)
        if let Some(s) = &mut g.solid {
            s.settle(&mut g.regs, g.vram);
        }
        // (the one before it is there, whole)
        g.carrier.wait();
        let (offset, stride) = (g.plane.offset, g.plane.stride);
        // (without the counter over it)
        if g.solid.is_none()
            && stride == 2 * usize::from(GLASS.0)
            && let Some(at) = g.aside()
        {
            let tag = core::mem::take(&mut g.carrier.tag);
            g.put(s, Rect::new(0, 0, s.w, s.h), at, t);
            g.carrier.wait();
            g.carrier.tag = tag;
        }
        g.put(s, part, offset, t);
    });
}

/// Waits until what [`show`] sent is on the glass: the program is about to
/// draw where it came from.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn down() {
    DEVICE.with(|d| {
        if let Some(g) = &mut d.glass {
            g.carrier.wait();
        }
    });
}

/// `row` on the glass itself from its pixel (`x`, `y`) on, `x` even.
pub fn tag(x: i32, y: i32, row: &[u16]) {
    DEVICE.with(|d| {
        let Some(g) = &mut d.glass else { return };
        // (where the carrier goes round it, it needn't be waited for)
        let own = Rect::new(x, y, x + row.len() as i32, y + 1);
        if g.carrier.tag.both(own) != own {
            g.carrier.wait();
            // (the next row of the same tag, or another place's first)
            let was = g.carrier.tag;
            let next = (was.l, was.r, was.b) == (own.l, own.r, own.t);
            g.carrier.tag = if next { was.around(own) } else { own };
        }
        let at = g.plane.offset as i32 + y * g.plane.stride as i32 + 2 * x;
        let to = usize::try_from(at)
            .ok()
            .and_then(|at| g.vram.get_mut(at..at + 2 * row.len()));
        // (whole words, as in `show`)
        for (w, p) in to
            .unwrap_or_default()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(row.as_chunks::<2>().0)
        {
            *w = (u32::from(p[0]) | u32::from(p[1]) << 16).to_le_bytes();
        }
    });
}

/// The 3D core taken for the program: where its textures go, and their
/// bytes.
pub fn solid() -> Option<(u32, u32)> {
    DEVICE.with(|d| d.glass.as_mut()?.take_solid().then_some(TEXTURES))
}

/// `f` with the 3D core, once it is taken.
fn with_solid(f: impl FnOnce(&mut Solid, &mut Mmio, &mut [u8])) {
    DEVICE.with(|d| {
        if let Some(Glass {
            regs,
            vram,
            solid: Some(s),
            ..
        }) = &mut d.glass
        {
            f(s, regs, vram);
        }
    });
}

/// Texels into its memory.
pub fn texels(at: u32, texels: &[u16]) {
    with_solid(|s, regs, vram| s.texels(regs, vram, at, texels));
}

/// Texels back from there.
pub fn texels_back(at: u32, to: &mut [u16]) {
    with_solid(|_, _, vram| Solid::texels_back(vram, at, to));
}

/// A frame's words to it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn frame(words: &[u32]) {
    if SAMPLING {
        sample::frame();
    }
    if option_env!("RP_CE_LOOK").is_some() {
        return look::frame(words);
    }
    DEVICE.with(|d| {
        let Some(g) = &mut d.glass else { return };
        let aside = if g.solid.is_some() { g.aside() } else { None };
        if let Some(s) = &mut g.solid {
            s.aside = aside.or(s.aside);
            s.frame(&mut g.regs, g.vram, words);
        }
    });
}

/// The next words of the frame being made to it: how many it took.
pub fn pour(words: &[u32]) -> usize {
    let mut n = 0;
    with_solid(|s, regs, vram| n = s.pour(regs, vram, words));
    if option_env!("RP_CE_LOOK").is_some() {
        look::poured(n);
    }
    n
}

/// A test build that says where the core is while a game runs
/// (`RP_CE_SAMPLE=<s>`, by hand, never a kit's).
const SAMPLING: bool = option_env!("RP_CE_SAMPLE").is_some();

/// From so many seconds after its first frame on, a thousand times a second
/// until its room is full, then every one told, for the PC to count: four
/// digits each, the 32 bytes of the runner it was in, `ffff` for elsewhere
/// (the kernel, the program). It has to fit where the runner does.
mod sample {
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use rp_hal_user::{PROFILE_DRAIN, PROFILE_STOP, PROFILE_TIMER, log, profile};

    const WORDS: usize = 2 * 9_000;
    static ROOM: rp_hal_ce::Shared<Vec<u32>> = rp_hal_ce::Shared::new(Vec::new());
    static FROM: AtomicU32 = AtomicU32::new(0);

    const AFTER: u32 = match option_env!("RP_CE_SAMPLE") {
        Some(s) => {
            let s = s.as_bytes();
            (s[0] - b'0') as u32 * 10 + (s[1] - b'0') as u32
        }
        None => 0,
    };

    #[optimize(size)]
    pub fn frame() {
        let c = super::TOOLS.clock;
        let now = (c.now)() / c.ticks_per_ms;
        let from = FROM.load(Relaxed);
        if from == 0 {
            return FROM.store(now | 1, Relaxed);
        }
        if from == u32::MAX || now.wrapping_sub(from) < 1000 * AFTER {
            return;
        }
        ROOM.with(|v| {
            if v.is_empty() {
                *v = alloc::vec![0; WORDS];
                let _ = profile(PROFILE_TIMER, v.as_ptr() as u32, 4 * WORDS as u32, 1_000);
            } else if profile(PROFILE_DRAIN, 0, 0, 0) as usize >= WORDS / 2 {
                let _ = profile(PROFILE_STOP, 0, 0, 0);
                FROM.store(u32::MAX, Relaxed);
                for some in v.chunks(100) {
                    let mut l = [b' '; 204];
                    (l[0], l[203]) = (b'S', b'\n');
                    for (to, s) in l[2..].chunks_mut(4).zip(some.chunks(2)) {
                        let a = core::hint::black_box(s[0]).wrapping_sub(0x7800_0000) >> 5;
                        for (k, d) in to.iter_mut().enumerate() {
                            *d = b"0123456789abcdef"[(a.min(0xFFFF) >> (12 - 4 * k) & 15) as usize];
                        }
                    }
                    log(&l);
                }
            }
        });
    }
}

/// A test build's look at the frames (`RP_CE_LOOK=1`, by hand, never a
/// kit's): how long the game and the chip each took, the display's own
/// words, a frame's words, and the picture as the 2700G's memory has it, in
/// the run's log.
mod look {
    use super::{GLASS, Solid, ta, with_solid};
    use alloc::format;
    use alloc::string::String;
    use core::fmt::Write;
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use rp_drv_blit2d::{MBX, reg};
    use rp_drv_mbx_display::layers::reg::VSCADR;
    use rp_drv_mbx_display::reg::{GSADR, GSCADR, GSCTRL};
    use rp_hal_api::RegisterBus;
    use rp_hal_user::log;

    /// Frames, when the last was given, and since the last line: the game's
    /// us between two, the frame's, the longest game's.
    static N: AtomicU32 = AtomicU32::new(0);
    static LAST: AtomicU32 = AtomicU32::new(0);
    static GAME: AtomicU32 = AtomicU32::new(0);
    static CHIP: AtomicU32 = AtomicU32::new(0);
    static WORST: AtomicU32 = AtomicU32::new(0);
    /// Pictures and lists still to be told.
    static PICTURES: AtomicU32 = AtomicU32::new(10);

    fn say(mut s: String) {
        s.push('\n');
        log(s.as_bytes());
    }

    fn us(from: u32) -> u32 {
        let c: ta::Clock = super::TOOLS.clock;
        let t = u64::from((c.now)().wrapping_sub(from));
        (t * 1000 / u64::from(c.ticks_per_ms)) as u32
    }

    /// The frame's words given before its end.
    static POURED: AtomicU32 = AtomicU32::new(0);
    pub fn poured(n: usize) {
        POURED.fetch_add(n as u32, Relaxed);
    }

    pub fn frame(words: &[u32]) {
        let n = N.fetch_add(1, Relaxed);
        let early = POURED.swap(0, Relaxed) as usize;
        let count = early + words.len();
        sampled(count);
        let game = if n == 0 { 0 } else { us(LAST.load(Relaxed)) };
        GAME.fetch_add(game, Relaxed);
        WORST.fetch_max(game, Relaxed);
        // (its first words, for the picture's line)
        let first = words[..words.len().min(240)].to_vec();
        let t = (super::TOOLS.clock.now)();
        with_solid(|s, regs, vram| {
            s.wait(regs, vram);
            let (waited, was) = (us(t), Solid::page(vram));
            s.frame(regs, vram, words);
            if n >= 200 {
                // (the wait and the loss are the frame's before)
                say(format!(
                    "look: one {n}: waited {waited} lost {}; {count} words, {early} early, fed in {} us, pages {was:x} to {:x}",
                    s.lost,
                    us(t) - waited,
                    Solid::page(vram)
                ));
            }
        });
        CHIP.fetch_add(us(t), Relaxed);
        if n % 8 == 7 {
            let (game, chip) = (GAME.swap(0, Relaxed), CHIP.swap(0, Relaxed));
            say(format!(
                "look: frame {n}: 8 frames, the game {game} us (longest {}), the chip {chip} us, {count} words",
                WORST.swap(0, Relaxed)
            ));
        }
        let due = n < 2 || n % 32 == 24;
        let more = |k: u32| k.checked_sub(1);
        if due && PICTURES.try_update(Relaxed, Relaxed, more).is_ok() {
            picture(n, &first);
        }
        LAST.store((super::TOOLS.clock.now)(), Relaxed);
    }

    /// What the core is at in the busy frames alone, until the room is full:
    /// first by time, a thousand times a second (`S`), then, from the next
    /// busy frame, by the reads its cache doesn't have, each 2,000th (`M`).
    /// 32 bytes of code a line.
    static ROOM: rp_hal_ce::Shared<Option<alloc::vec::Vec<u32>>> = rp_hal_ce::Shared::new(None);
    static STEP: AtomicU32 = AtomicU32::new(0);
    static SEEN: AtomicU32 = AtomicU32::new(0);
    fn sampled(words: usize) {
        use rp_hal_user::{PROFILE_DRAIN, PROFILE_EVENT, PROFILE_STOP, PROFILE_TIMER, profile};
        const WORDS: usize = 2 * 12_000;
        const BUSY: usize = 45_000;
        /// The PXA27x's count of data cache misses.
        const MISSES: u32 = 0x0B;
        let step = STEP.load(Relaxed);
        ROOM.with(|room| match step {
            0 | 2 if words > BUSY => {
                let v = room.insert(alloc::vec![0; WORDS]);
                let (op, each) = match step {
                    0 => (PROFILE_TIMER, 1_000),
                    _ => (PROFILE_EVENT | MISSES << 8, 2_000),
                };
                let r = profile(op, v.as_ptr() as u32, 4 * WORDS as u32, each);
                say(format!("look: sampling {step}: {r:x}"));
                SEEN.store(0, Relaxed);
                STEP.store(if r == 0 { step + 1 } else { 4 }, Relaxed);
            }
            1 | 3 => {
                let got = profile(PROFILE_DRAIN, 0, 0, 0) as usize;
                let before = SEEN.swap(got as u32, Relaxed) as usize;
                let Some(v) = room else { return };
                if words <= BUSY
                    && let Some(calm) = v.get_mut(2 * before..2 * got)
                {
                    calm.fill(0);
                }
                if got < WORDS / 2 {
                    return;
                }
                let _ = profile(PROFILE_STOP, 0, 0, 0);
                STEP.store(step + 1, Relaxed);
                let mut by = alloc::collections::BTreeMap::new();
                for s in room.take().unwrap_or_default().chunks(2) {
                    *by.entry(core::hint::black_box(s[0]) >> 5 << 5)
                        .or_insert(0u32) += 1;
                }
                by.remove(&0);
                let mut by: alloc::vec::Vec<_> = by.into_iter().collect();
                by.sort_by_key(|b| core::cmp::Reverse(b.1));
                for some in by.chunks(12).take(40) {
                    let mut l = String::from(if step == 1 { "S " } else { "M " });
                    some.iter().for_each(|(at, n)| {
                        let _ = write!(l, "{at:08x}:{n} ");
                    });
                    say(l);
                }
            }
            _ => {}
        });
    }

    fn picture(n: u32, words: &[u32]) {
        with_solid(|s, regs, vram| {
            let t = (super::TOOLS.clock.now)();
            s.wait(regs, vram);
            say(format!(
                "look: frame {n}: waited {} us, lost {}; GSCTRL {:08x} GSCADR {:08x} GSADR {:08x} VSCADR {:08x} STATUS {:08x}",
                us(t),
                s.lost,
                regs.read32(GSCTRL),
                regs.read32(GSCADR),
                regs.read32(GSADR),
                regs.read32(VSCADR),
                regs.read32(MBX + reg::STATUS)
            ));
            for (k, some) in words.chunks(24).take(10).enumerate() {
                let mut l = format!("W {n} {k} ");
                some.iter().for_each(|w| {
                    let _ = write!(l, "{w:08x} ");
                });
                say(l);
            }
            // (one pixel of ten each way, 48 by 64, from the memory's start)
            for y in (5..usize::from(GLASS.1)).step_by(10) {
                let mut l = format!("P {n} ");
                for x in (5..usize::from(GLASS.0)).step_by(10) {
                    let at = 2 * (y * usize::from(GLASS.0) + x);
                    let _ = write!(l, "{:02x}{:02x}", vram[at + 1], vram[at]);
                }
                say(l);
            }
        });
    }
}

/// Waits until it has drawn the last.
pub fn drawn() {
    with_solid(|s, regs, vram| s.wait(regs, vram));
}

/// Row `y` of the program's picture on the glass.
pub fn seen(y: usize, to: &mut [u16]) {
    DEVICE.with(|d| {
        let Some(g) = &mut d.glass else { return };
        if let Some(s) = &mut g.solid {
            s.wait(&mut g.regs, g.vram);
        }
        g.carrier.wait();
        let row = g.vram.get(g.plane.offset + y * g.plane.stride..);
        let px = row.unwrap_or_default().as_chunks::<2>().0;
        for (t, p) in to.iter_mut().zip(px) {
            *t = u16::from_le_bytes(*p);
        }
    });
}

/// Row `y` of the picture over it.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn over(y: usize, row: &[u16]) {
    DEVICE.with(|d| {
        let Some(g) = &mut d.glass else { return };
        let over = g.over();
        // (one put aside was there)
        store32_volatile(g.vram, says(3), 0);
        let at = over + 2 * y * usize::from(GLASS.0);
        let Some(to) = g.vram.get_mut(at..at + 2 * row.len()) else {
            return;
        };
        // (two pixels a word: the chip's memory takes no single bytes)
        for (t, p) in to
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(row.as_chunks::<2>().0)
        {
            *t = (u32::from(p[0]) | u32::from(p[1]) << 16).to_le_bytes();
        }
    });
}

/// That picture shown, or the program's own again.
pub fn front(on: bool) {
    DEVICE.with(|d| {
        if let Some(g) = &mut d.glass {
            g.front = on.then(|| g.over());
            (TOOLS.drain)();
            g.aim();
        }
    });
}

/// It given back, as the program ends: how many of its frames the chip
/// never said were drawn.
pub fn end() -> u32 {
    DEVICE.with(|d| {
        let mut lost = 0;
        if let Some(g) = &mut d.glass {
            g.carrier.wait();
            if g.front.take().is_some() {
                g.aim();
            }
            if let Some(s) = g.solid.take() {
                lost = s.lost;
                s.close(&mut g.regs, g.vram);
                if !g.fast {
                    let _ =
                        rp_drv_mbx_display::clock::put_back(&mut g.regs, rt::delay_us, bus_timing);
                }
            }
        }
        lost
    })
}
