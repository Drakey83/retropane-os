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
use rp_hal_ce::{HZ, Program, Shared, ticks};
use rp_hal_pxa27x::{Mmio, cpu, rt};
use rp_hal_x51v::{MBX_VRAM_SIZE, devices};
use rp_touch_cal::{Calibration, Filter, Pen, Sample};

/// The glass.
const GLASS: (u16, u16) = (480, 640);
/// The touch chip's select and pen lines (docs/hw/touch.md).
const TS_CS: u8 = 24;
const TS_PENIRQ: u8 = 94;
/// The buttons and the stylus are read no more often than this, us.
const EVERY: u64 = 4_000;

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
}

/// Where a picture over the program's goes: nothing of the 3D's is there
/// ([`TEXTURES`] and what is before them).
const OVER: usize = 0x0070_0000;
const _: () = assert!(OVER + PICTURE <= TEXTURES.0 as usize);

const TOOLS: Tools = Tools {
    clock: ta::Clock {
        now: rt::ticks,
        ticks_per_ms: rt::TICK_HZ / 1000,
    },
    delay: rt::delay_us,
    drain: cpu::drain_write_buffer,
};

impl Glass {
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
            let from = self.plane.offset;
            if from != 0 {
                self.vram.copy_within(from..from + PICTURE, 0);
                self.plane.offset = 0;
                self.aim();
            }
            self.solid = Solid::open(&mut self.regs, self.vram, TOOLS);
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
}

static DEVICE: Shared<Device> = Shared::new(Device {
    lines: None,
    pad: None,
    glass: None,
    times: 2,
    given: [None; 16],
    told: false,
});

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

fn glass() -> Option<Glass> {
    let (regs, vram) = rp_hal_ce::screen()?;
    let mut display = Display::new(regs);
    let (plane, _) = display.adopt(MBX_VRAM_SIZE as usize);
    let end = plane.offset + plane.stride * usize::from(GLASS.1);
    let fits = plane.height >= GLASS.1 && plane.stride >= 2 * usize::from(GLASS.0);
    (fits && end <= vram.len()).then_some(Glass {
        regs: display.into_inner(),
        vram,
        plane,
        solid: None,
        front: None,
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
        // (the radio's own)
        Button::Wifi => return None,
    })
}

impl Device {
    fn put(&mut self, i: Input) {
        // (full: a move is given up, never a press or a lift)
        let move_only = matches!(i, Input::Pen(..));
        let free = self.given.iter().position(Option::is_none);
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
pub fn input() -> Option<Input> {
    DEVICE.with(|d| {
        if d.given[0].is_none() {
            d.look();
        }
        let i = d.given[0].take();
        d.given.rotate_left(1);
        i
    })
}

/// The program's screen, in its own pixels.
pub fn size() -> (i32, i32) {
    let t = DEVICE.with(|d| d.times);
    (i32::from(GLASS.0) / t, i32::from(GLASS.1) / t)
}

/// `part` of the program's screen put on the glass.
pub fn show(s: Screen, part: Rect) {
    DEVICE.with(|d| {
        let t = d.times as usize;
        let Some(g) = &mut d.glass else { return };
        // (the chip may be drawing in it)
        if let Some(s) = &mut g.solid {
            s.wait(&mut g.regs, g.vram);
        }
        let (offset, stride) = (g.plane.offset, g.plane.stride);
        // (whole words on the glass: from an even pixel to an even one)
        let (l, r) = (part.l & !1, ((part.r + 1) & !1).min(s.w));
        let (from, n) = (2 * l as usize, 2 * (r - l) as usize);
        for y in part.t..part.b {
            let at = s.at + (y * s.w * 2).cast_unsigned() + from as u32;
            let to = offset + y as usize * t * stride + from * t;
            let Some(rows) = g.vram.get_mut(to..to + (t - 1) * stride + n * t) else {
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
pub fn frame(words: &[u32]) {
    with_solid(|s, regs, vram| s.frame(regs, vram, words));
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
        let row = g.vram.get(g.plane.offset + y * g.plane.stride..);
        let px = row.unwrap_or_default().as_chunks::<2>().0;
        for (t, p) in to.iter_mut().zip(px) {
            *t = u16::from_le_bytes(*p);
        }
    });
}

/// Row `y` of the picture over it.
pub fn over(y: usize, row: &[u16]) {
    DEVICE.with(|d| {
        let Some(g) = &mut d.glass else { return };
        let at = g.over() + 2 * y * usize::from(GLASS.0);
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
            if g.front.take().is_some() {
                g.aim();
            }
            if let Some(s) = g.solid.take() {
                lost = s.lost;
                s.close(&mut g.regs, g.vram);
            }
        }
        lost
    })
}
