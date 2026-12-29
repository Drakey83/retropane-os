//! The run itself.

use core::{cell::RefCell, fmt::Write};

use rp_audio::{
    mixer::{MIXER_BYTES, Mixer, StreamConfig, StreamId, min_ring_bytes},
    resample::OUT,
    role::Role,
};
use rp_audio_x51v::{BoardCpld, Service, found, name, put_back};
use rp_drv_cpld::Cpld;
use rp_drv_mbx_display::{
    self as disp, Display,
    console::Console,
    event,
    layers::{Blend, Layer, Scale, Slot, Snapshot, VideoFormat, VideoPlane, reg as vreg},
    reglist,
};
use rp_drv_mved::{
    self as mv, Frame420, M24CLK, MVED, RESET_SEQUENCE,
    twin::Twin,
    unit::{Port, Unit},
};
use rp_drv_pxa_gpio::Gpio;
use rp_drv_wm8750::Output;
use rp_hal_api::RegisterBus;
use rp_hal_mem::{load32_volatile, store32_volatile};
use rp_hal_pxa27x::{Mmio, clocks, cpu, dma::Dma, dma_map, rt};
use rp_hal_x51v::{
    MBX_VRAM_SIZE,
    devices::{self, RunLog},
};
use rp_video::parse::Decoder;
use rp_video::{
    clip::{Clip, ROOM},
    draw::{Turn, shown_sum},
    play::{Clock, Counts, Drawn, Player, Stop, through},
    sound::{MOST, Room, Voice, Work},
};

rp_image::entry!(main);

macro_rules! log {
    ($($t:tt)*) => {{ let _ = writeln!(RunLog, $($t)*); }};
}

#[path = "widths.rs"]
mod widths;

/// One film and what the PC says each of its pictures comes to.
struct Film {
    name: &'static str,
    bytes: &'static [u8],
    sums: &'static [u32],
}

include!(concat!(env!("OUT_DIR"), "/films.rs"));

/// The sound's level: every device test's 5 %.
const LEVEL: u32 = 5;
/// The six frames (a 640 x 480 one is 552,960 bytes) and, after them, the
/// two register lists. Clear of the screens and the 2D engine's fence.
const FRAMES: usize = 0x0060_0000;
const EACH: usize = 0x0009_0000;
const BASES: [usize; 6] = [
    FRAMES,
    FRAMES + EACH,
    FRAMES + 2 * EACH,
    FRAMES + 3 * EACH,
    FRAMES + 4 * EACH,
    FRAMES + 5 * EACH,
];
const LISTS: usize = FRAMES + 6 * EACH;
/// The packets' ring, and the sound stream's.
const RING: usize = 512 * 1024;
const STREAM: usize = 128 * 1024;
const PANEL: (u16, u16) = (480, 640);
/// OS timer ticks in a refresh of the panel, and in a millisecond.
const REFRESH: u32 = 54_000;
const TICK_MS: u32 = 3_250;

/// (`WIDTHS`: under the bar's plane, as the player's full screen has it.)
const LAYER: Layer = Layer {
    slot: if WIDTHS { Slot::Bottom } else { Slot::Middle },
    blend: Blend::Opaque,
};

const fn us(ticks: u64) -> u64 {
    ticks * 4 / 13
}

fn ms() -> u32 {
    rt::uptime_ms()
}

/// The 2700G as the engine's decoder sees it, and the display beside it.
struct Gpu<'a> {
    regs: &'a mut Mmio,
    memory: Memory<'a>,
}

enum Memory<'a> {
    Chip(&'a mut [u8]),
    Twin(Twin<&'a mut [u8]>),
}

impl Gpu<'_> {
    fn vram(&mut self) -> &mut [u8] {
        match &mut self.memory {
            Memory::Chip(m) => m,
            Memory::Twin(t) => t.memory,
        }
    }
}

impl Port for Gpu<'_> {
    const TICKS_PER_MS: u32 = TICK_MS;
    fn read(&mut self, off: usize) -> u32 {
        if let Memory::Twin(t) = &mut self.memory {
            return t.read(off);
        }
        // Any other read hangs the bus (2700g.md).
        assert!(mv::may_read(off), "refused to read MVED 0x{off:02x}");
        self.regs.read32(MVED + off)
    }
    fn write(&mut self, off: usize, v: u32) {
        match &mut self.memory {
            Memory::Twin(t) => t.write(off, v),
            Memory::Chip(_) => self.regs.write32(MVED + off, v),
        }
    }
    fn window(&mut self, at: usize, v: u32) {
        match &mut self.memory {
            Memory::Twin(t) => t.window(at, v),
            Memory::Chip(_) => self.regs.write32(at, v),
        }
    }
    fn ticks(&mut self) -> u32 {
        rt::ticks()
    }
    fn store(&mut self, at: usize, bytes: &[u8]) -> bool {
        let to = self.vram().get_mut(at..at + bytes.len());
        to.map(|m| m.copy_from_slice(bytes)).is_some()
    }
}

/// Where the time goes: every tick between two laps belongs to what was
/// done between them.
#[derive(Clone, Copy)]
enum Task {
    Mixer,
    Sound,
    Picture,
    Show,
    Read,
    Idle,
}

struct Meter {
    spent: [u64; 6],
    worst: [u32; 6],
    last: u32,
}

impl Meter {
    fn new() -> Self {
        Self {
            spent: [0; 6],
            worst: [0; 6],
            last: rt::ticks(),
        }
    }
    fn lap(&mut self, task: Task) {
        let now = rt::ticks();
        let took = now.wrapping_sub(self.last);
        self.last = now;
        self.spent[task as usize] += u64::from(took);
        self.worst[task as usize] = self.worst[task as usize].max(took);
    }
}

/// The wall in microseconds, from a tick counter that wraps.
struct Wall {
    last: u32,
    ticks: u64,
}

impl Wall {
    fn new() -> Self {
        Self {
            last: rt::ticks(),
            ticks: 0,
        }
    }
    fn now(&mut self) -> i64 {
        let t = rt::ticks();
        self.ticks += u64::from(t.wrapping_sub(self.last));
        self.last = t;
        us(self.ticks) as i64
    }
}

/// Waits for the lines between two refreshes on which the plane may change
/// and no refresh show it by halves: 644, 0 and 1 (runs blend-0016, -0018
/// and -0021). Line 643 is clean too, but a write late in it is not
/// (night-2700g-split's S3). A refresh at most; false if it never came.
fn between(regs: &mut Mmio) -> bool {
    let t = rt::ticks();
    loop {
        if matches!(regs.read32(disp::reg::DVLNUM) & 0xFFF, 644 | 0) {
            return true;
        }
        if rt::ticks().wrapping_sub(t) > 2 * REFRESH {
            return false;
        }
    }
}

/// The whole plane, its stream bit last (`on`) or left clear. A plane with
/// its stream off still takes its place in the slots' order, so these
/// writes belong [`between`] refreshes as much as the stream bit does.
fn set_up(regs: &mut Mmio, plane: &VideoPlane, scale: Scale, on: bool, layer: Layer) {
    const ON: u32 = 1 << 31;
    let gamma = regs.read32(disp::reg::GSCTRL) & 1 << 26 != 0;
    let was = regs.read32(vreg::VSCADR);
    regs.write32(vreg::VSCADR, was & !ON);
    let clock = regs.read32(vreg::VOVRCLK);
    regs.write32(vreg::VOVRCLK, clock | 1);
    if plane.scales(scale) {
        for (off, v) in plane.filter_words(scale) {
            regs.write32(off, v);
        }
    }
    for (off, v) in plane.registers_scaled(layer, gamma, scale) {
        let v = match off {
            // The chroma halves side by side: see `Screen::words`.
            vreg::VUBASE => v & !ON,
            vreg::VSCADR if !on => v & !ON,
            _ => v,
        };
        regs.write32(off, v);
    }
}

/// The plane on with no refresh mixed, in two steps: the chip takes the
/// window's place and size only at line 643 (night-2700g-split's S2), the
/// stream bit at once. So all of it with the stream off, then, a refresh
/// later, the bit alone. Two refreshes at most.
fn switch_on(regs: &mut Mmio, plane: &VideoPlane, scale: Scale) {
    between(regs);
    set_up(regs, plane, scale, false, LAYER);
    // Off these lines before they are waited for again.
    rt::delay_us(1_000);
    between(regs);
    let on = regs.read32(vreg::VSCADR) | 1 << 31;
    regs.write32(vreg::VSCADR, on);
}

/// The plane hidden, its window left small and elsewhere, as another
/// program's would be: a switch-on that shows the window before last is
/// then seen to.
fn hide_elsewhere(regs: &mut Mmio) {
    disp::video_hide(regs);
    let stride = regs.read32(vreg::VSADR) & !0x3F_FFFF;
    regs.write32(vreg::VSADR, stride | 64 << 11 | 64);
    regs.write32(vreg::SSSIZE, 99 << 16 | 99);
}

/// How the control test switches the plane on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    /// Set up between two refreshes, on between the next two: what the
    /// films do.
    Twice,
    /// All of it between the same two refreshes.
    Between,
    /// Set up in the picture, on by the chip's list at line 643 (what run
    /// night-film4-0001 did).
    List,
    /// Set up in the picture and never switched on: what the set-up alone
    /// does.
    Never,
    /// Set up and switched on in the middle of the picture.
    Middle,
}

/// The signature of the refresh the scan is in, read past line 3 of the
/// next, where the display has published it (GC2DB). On lines 643 and 644
/// it is the refresh just shown.
fn signature(regs: &mut Mmio) -> u32 {
    let t = rt::ticks();
    let mut line = |want: core::ops::Range<u32>| {
        while !want.contains(&(regs.read32(disp::reg::DVLNUM) & 0xFFF))
            && rt::ticks().wrapping_sub(t) < 3 * REFRESH
        {}
    };
    line(300..645);
    line(3..300);
    regs.read32(disp::sig::DSIG)
}

/// A still picture's signature, twice. The flags are cleared first: with
/// the graphics plane's underrun latched the display may send nothing, and
/// nothing reads 0 (docs/hw/2700g.md, runs S and N).
fn settled(regs: &mut Mmio) -> [u32; 2] {
    let _ = disp::ack_events(regs, event::UNDER_OVERRUN);
    let _ = signature(regs);
    let _ = signature(regs);
    [signature(regs), signature(regs)]
}

/// The plane switched on and off over a still picture, five ways: what each
/// of the four refreshes from the set-up on showed, the flags raised by the
/// set-up apart from the rest, and the refreshes at the switch-off. For the
/// log; the films' result doesn't lean on it.
#[inline(never)]
fn switches(gpu: &mut Gpu<'_>) {
    const EACH_WAY: u32 = 20;
    for (w, h) in [(480, 640), (240, 320)] {
        let Some(f) = Frame420::new(w, h) else {
            continue;
        };
        let found = Snapshot::take(gpu.regs);
        // The still pictures: as found, with the plane, with it hidden.
        let off = settled(gpu.regs);
        let (plane, scale) = Screen::new(true).plane(&f, BASES[0]);
        between(gpu.regs);
        set_up(gpu.regs, &plane, scale, true, LAYER);
        let on = settled(gpu.regs);
        between(gpu.regs);
        hide_elsewhere(gpu.regs);
        let hid = settled(gpu.regs);
        log!(
            "SWITCH TEST {w} x {h}: signatures, two refreshes each: as found {off:08x?}, on {on:08x?}, hidden {hid:08x?}"
        );
        // 0 on, 1 hidden, 2 as found, 3 nothing sent or black, 4 none.
        let class = |s: u32| match s {
            0 => 3,
            s if s == on[0] => 0,
            s if s == hid[0] => 1,
            s if s == off[0] => 2,
            _ => 4,
        };
        for way in [On::Twice, On::Between, On::List, On::Never, On::Middle] {
            let mut seen = [[0u32; 5]; 4];
            let mut gone = [[0u32; 5]; 2];
            let mut raw = [0u32; 4];
            let (mut early, mut flags, mut flagged) = (0, 0, [0u32; 2]);
            let mut lines = (0, 0);
            for trial in 0..EACH_WAY {
                rt::check_in();
                let _ = settled(gpu.regs);
                let _ = disp::ack_events(gpu.regs, event::UNDER_OVERRUN);
                if matches!(way, On::Twice | On::Between) {
                    between(gpu.regs);
                }
                set_up(gpu.regs, &plane, scale, way == On::Between, LAYER);
                let line = gpu.regs.read32(disp::reg::DVLNUM) & 0xFFF;
                lines = if trial == 0 {
                    (line, line)
                } else {
                    (line.min(lines.0), line.max(lines.1))
                };
                rt::delay_us(60);
                let e = disp::ack_events(gpu.regs, event::UNDER_OVERRUN) & event::UNDER_OVERRUN;
                early |= e;
                flagged[0] += u32::from(e != 0);
                match way {
                    On::Between | On::Never => {}
                    On::Twice => {
                        rt::delay_us(1_000);
                        between(gpu.regs);
                        let on = gpu.regs.read32(vreg::VSCADR) | 1 << 31;
                        gpu.regs.write32(vreg::VSCADR, on);
                    }
                    On::List => {
                        let mut screen = Screen::new(true);
                        screen.post(gpu, Screen::words(&plane, scale));
                        while !screen.ready(gpu) {}
                    }
                    On::Middle => {
                        let t = rt::ticks();
                        while gpu.regs.read32(disp::reg::DVLNUM) & 0xFFF != 320
                            && rt::ticks().wrapping_sub(t) < 2 * REFRESH
                        {}
                        for (off, v) in Screen::words(&plane, scale) {
                            gpu.regs.write32(off, v);
                        }
                    }
                }
                for (k, by) in seen.iter_mut().enumerate() {
                    let s = signature(gpu.regs);
                    by[class(s)] += 1;
                    if trial == 0 {
                        raw[k] = s;
                    }
                }
                let e = disp::ack_events(gpu.regs, event::UNDER_OVERRUN) & event::UNDER_OVERRUN;
                flags |= e;
                flagged[1] += u32::from(e != 0);
                // Off again: between refreshes, or here in the picture.
                if matches!(way, On::Twice | On::Between) {
                    between(gpu.regs);
                }
                hide_elsewhere(gpu.regs);
                for by in &mut gone {
                    by[class(signature(gpu.regs))] += 1;
                }
            }
            log!(
                "SWITCHED {way:?}, {w} x {h}, {EACH_WAY} times, [on, hidden, as found, zero, none of them] by refresh: {seen:?}; the first time's {raw:08x?}; flagged by the set-up {} (0x{early:x}), after it {} (0x{flags:x}); set up by lines {} to {}; switched off: {gone:?}",
                flagged[0],
                flagged[1],
                lines.0,
                lines.1
            );
        }
        reglist::cancel(gpu.regs);
        between(gpu.regs);
        found.restore(gpu.regs);
    }
}

/// The video plane on one frame after another. A change is three
/// registers that must land together; the chip writes them itself at the
/// first line of the blank, from a list posted at any time (run
/// blend-0011), so no picture tears however busy the CPU is.
struct Screen {
    /// How the film lies on the panel, once it is known.
    plane: Option<(VideoPlane, Scale)>,
    big: bool,
    list: usize,
    posted: Option<(u32, [(usize, u32); 3])>,
    /// The chip never took a list (the emulator): written straight.
    direct: bool,
    taken: u32,
    wrong: u32,
    slowest: u32,
    /// When the plane was switched on, in ticks.
    up: u32,
}

impl Screen {
    const fn new(big: bool) -> Self {
        Self {
            plane: None,
            big,
            list: 0,
            posted: None,
            direct: false,
            taken: 0,
            wrong: 0,
            slowest: 0,
            up: 0,
        }
    }

    fn plane(&self, f: &Frame420, at: usize) -> (VideoPlane, Scale) {
        let stride = f.stride as usize;
        let u = at + f.chroma();
        let plane = VideoPlane {
            format: VideoFormat::Yuv420,
            width: f.width as u16,
            height: f.height as u16,
            offset: at,
            stride,
            u_offset: u,
            v_offset: u + stride / 2,
        };
        let (w, h) = (plane.width, plane.height);
        let (ow, oh) = if self.big {
            // As large as the panel holds, its shape kept.
            let (a, b) = (u32::from(PANEL.0), u32::from(PANEL.1));
            let (w, h) = (u32::from(w), u32::from(h));
            if a * h <= b * w {
                (a as u16, (a * h / w) as u16 & !1)
            } else {
                ((b * w / h) as u16 & !1, b as u16)
            }
        } else {
            (w, h)
        };
        let at = ((PANEL.0 - ow) / 2 & !1, (PANEL.1 - oh) / 2 & !1);
        (plane, plane.scale_to(ow, oh, at.0, at.1))
    }

    /// The three registers a new frame changes (none holds the gamma bit).
    fn words(plane: &VideoPlane, scale: Scale) -> [(usize, u32); 3] {
        let mut out = [(0, 0); 3];
        let mut n = 0;
        for (off, v) in plane.registers_scaled(LAYER, false, scale) {
            if [vreg::VSCADR, vreg::VUBASE, vreg::VVBASE].contains(&off) {
                // Bit 31 clear: the chroma halves lie side by side, as the
                // decoder leaves them (run night-video-mved-s9-0001).
                let v = if off == vreg::VUBASE {
                    v & !(1 << 31)
                } else {
                    v
                };
                out[n] = (off, v);
                n += 1;
            }
        }
        out
    }

    fn show(&mut self, gpu: &mut Gpu<'_>, f: &Frame420, at: usize) {
        let (plane, scale) = self.plane(f, at);
        let first = self.plane.replace((plane, scale)).is_none();
        if first {
            switch_on(gpu.regs, &plane, scale);
            self.up = rt::ticks();
            return;
        }
        let words = Self::words(&plane, scale);
        if self.direct {
            for (off, v) in words {
                gpu.regs.write32(off, v);
            }
            return;
        }
        self.post(gpu, words);
    }

    fn post(&mut self, gpu: &mut Gpu<'_>, words: [(usize, u32); 3]) {
        // Two lists by turns: the chip may still be at the last one.
        self.list ^= 1;
        let list = LISTS + self.list * 0x40;
        for (k, (off, v)) in words.into_iter().enumerate() {
            let p = list + k * reglist::PAIR_BYTES;
            let _ = store32_volatile(gpu.vram(), p, off as u32);
            let _ = store32_volatile(gpu.vram(), p + 4, v);
        }
        cpu::drain_write_buffer();
        reglist::post(gpu.regs, list, words.len());
        self.posted = Some((rt::ticks(), words));
    }

    /// Whether the last picture is on the panel: only then may another be
    /// asked for, or the frame before it might be drawn in while shown.
    fn ready(&mut self, gpu: &mut Gpu<'_>) -> bool {
        let Some((since, words)) = self.posted else {
            return true;
        };
        let waited = rt::ticks().wrapping_sub(since);
        if reglist::pending(gpu.regs) || reglist::busy(gpu.regs) {
            if waited < 4 * REFRESH {
                return false;
            }
            reglist::cancel(gpu.regs);
            for (off, v) in words {
                gpu.regs.write32(off, v);
            }
            self.direct = true;
        } else {
            self.taken += 1;
            self.slowest = self.slowest.max(waited);
            let same = words.iter().all(|&(off, v)| gpu.regs.read32(off) == v);
            self.wrong += u32::from(!same);
        }
        self.posted = None;
        true
    }
}

/// The film's sound in the mixer.
struct Song {
    id: Option<StreamId>,
    /// The film's time at the stream's first sample.
    from: i64,
    /// How far into the packet at the front the decoder is.
    at: usize,
    /// Packets older than this are passed by (a seek).
    start: i64,
    over: bool,
}

/// The sound's side of the machine.
struct Rig<'g> {
    /// In its slot: its streams are 4 KB, a quarter of the stack.
    mixer: &'static mut Mixer<'static>,
    dma: Dma,
    service: Service<'g>,
    /// The stream's memory, while no stream has it.
    memory: Option<&'static mut [u8]>,
    next: u32,
}

impl Rig<'_> {
    fn tick(&mut self) {
        let t = self.mixer.tick(&mut self.dma, ms());
        self.next = ms() + t.next_ms;
    }

    fn open(&mut self, voice: &Voice<'_>) -> Option<StreamId> {
        let c = StreamConfig::new(
            Role::Media,
            voice.rate(),
            voice.channels() as u8,
            2 * MOST as u32,
        );
        let memory = self.memory.take()?;
        if min_ring_bytes(&c).ok()? > memory.len() {
            self.memory = Some(memory);
            return None;
        }
        self.mixer.open(c, memory, ms()).ok()
    }

    fn close(&mut self, song: &mut Song) {
        if let Some(m) = song.id.take().and_then(|id| self.mixer.close(id)) {
            self.memory = Some(m);
        }
        song.at = 0;
    }

    /// One sound frame decoded and given to the mixer, if it has room.
    fn feed(&mut self, song: &mut Song, player: &mut Player<'_>, voice: &mut Voice<'_>) -> bool {
        let Some(id) = song.id else { return false };
        if song.over {
            return false;
        }
        let Some((time, packet)) = player.sound() else {
            if player.ahead.over() {
                self.mixer.end(id);
                song.over = true;
            }
            return false;
        };
        if time < song.start {
            player.sound_used();
            song.from = song.start;
            return true;
        }
        let Some(s) = self.mixer.status(id, ms()) else {
            return false;
        };
        if s.written == 0 && song.at == 0 {
            song.from = time;
        }
        if s.room < MOST as u64 {
            return false;
        }
        let Some(n) = voice.next(packet, &mut song.at) else {
            song.at = 0;
            player.sound_used();
            return true;
        };
        let channels = voice.channels();
        if let Some((a, b)) = self.mixer.writable(id) {
            let mut out = a
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .chain(b.as_chunks_mut::<2>().0);
            'all: for k in 0..n {
                for c in 0..channels {
                    let Some(o) = out.next() else { break 'all };
                    *o = voice.samples(c)[k].to_le_bytes();
                }
            }
        }
        let _ = self.mixer.commit(id, n as u64, ms());
        true
    }

    /// The film's time now heard, while its sound plays.
    fn heard(&mut self, song: &Song, rate: u32) -> Option<i64> {
        let s = self.mixer.status(song.id?, ms())?;
        if s.played == 0 || s.drained || s.starved {
            return None;
        }
        // Since the mixer's last wake, by the link's own frames.
        let since = self.mixer.clock_now(&mut self.dma) - self.mixer.clock();
        Some(
            song.from
                + (s.played * 1_000_000 / u64::from(rate)) as i64
                + (since * 1_000_000 / u64::from(OUT)) as i64,
        )
    }
}

/// What is done to a film while it plays.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// Nothing.
    Straight,
    /// Held up twice.
    HeldUp,
    /// Sought in, a second played at each place.
    Seeks,
}

/// How late the pictures were.
#[derive(Default)]
struct Late {
    count: u32,
    sum: i64,
    worst: i64,
    /// By more than a refresh.
    refresh: u32,
    /// The sound's distance from the clock when it was read, and how often
    /// it was.
    apart: i64,
    heard: u32,
    /// Seeks that put up the picture asked for; hold-ups caught up with.
    landed: u32,
    caught: u32,
}

/// The parts every film is played with.
struct Parts<'g> {
    decoder: &'static mut Decoder,
    tables: &'static mut [u8],
    ring: &'static mut [u8],
    sound: Room<'static>,
    rig: Option<Rig<'g>>,
}

/// Every picture against the PC's. Whether all were the same.
#[inline(never)]
fn every(film: &Film, parts: &mut Parts<'_>, unit: &mut Unit<Gpu<'_>>) -> bool {
    let mut file = film.bytes;
    parts.decoder.clear();
    let Ok(clip) = Clip::open(&mut file, parts.tables) else {
        log!("FILM {}: not a film", film.name);
        return false;
    };
    let player = Player::new(clip, parts.decoder, parts.ring, &BASES, EACH, SUMMED);
    let Ok(mut player) = player else {
        log!("FILM {}: refused", film.name);
        return false;
    };
    let (mut same, mut n, mut last) = (0u32, 0usize, i64::MIN);
    let mut order = true;
    let (t0, mut summing) = (rt::ticks(), 0u32);
    let done = through(
        &mut player,
        parts.decoder,
        unit,
        MBX_VRAM_SIZE as usize,
        &mut file,
        |unit, f, s| {
            rt::check_in();
            let t = rt::ticks();
            cpu::drain_write_buffer();
            let vram = unit.port().vram();
            let sum = shown_sum(f, |at| load32_volatile(vram, s.at + at).unwrap_or(0));
            let want = film.sums.get(n).copied();
            if want == Some(sum) {
                same += 1;
            } else if n as u32 - same < 6 {
                log!(
                    "    picture {n} at {} us: 0x{sum:08x}, not {want:08x?}",
                    s.time
                );
            }
            order &= s.time > last;
            last = s.time;
            n += 1;
            summing += rt::ticks().wrapping_sub(t);
        },
    );
    let took = us(u64::from(
        rt::ticks().wrapping_sub(t0).wrapping_sub(summing),
    ));
    let ok = done.is_ok() && same as usize == film.sums.len() && n == film.sums.len() && order;
    log!(
        "EVERY {}: {same} of {} pictures the PC's, {n} drawn, in order {order}, {took} us in all without the sums ({} us each); {:?}{}",
        film.name,
        film.sums.len(),
        took / (n as u64).max(1),
        player.counts,
        match done {
            Ok(_) => "",
            Err(Stop::Unit(_)) => "; STOPPED: the decoder",
            Err(Stop::Size) => "; STOPPED: the size",
            Err(Stop::Refused(_)) => "; STOPPED: refused",
        }
    );
    ok
}

fn since(a: Counts, b: Counts) -> [u32; 5] {
    [
        a.drawn - b.drawn,
        a.shown - b.shown,
        a.passed - b.passed,
        a.unseen - b.unseen,
        a.jumped - b.jumped,
    ]
}

/// The film played, `plan` done to it. Whether it went as a player must.
#[inline(never)]
fn play(
    film: &Film,
    parts: &mut Parts<'_>,
    unit: &mut Unit<Gpu<'_>>,
    (turn, big, plan): (Turn, bool, Plan),
) -> bool {
    let mut file = film.bytes;
    parts.decoder.clear();
    let Ok(clip) = Clip::open(&mut file, parts.tables) else {
        return false;
    };
    let length = clip.length;
    let each = i64::from(clip.each);
    let Room {
        mp3,
        aac,
        arena,
        work,
    } = &mut parts.sound;
    let mut voice = Voice::new(
        &clip,
        Room {
            mp3,
            aac,
            arena,
            work,
        },
    );
    let player = Player::new(clip, parts.decoder, parts.ring, &BASES, EACH, turn);
    let Ok(mut player) = player else {
        return false;
    };
    let mut screen = Screen::new(big);
    let found = Snapshot::take(unit.port().regs);
    let _ = disp::ack_events(unit.port().regs, u32::MAX);
    let rate = voice.as_ref().map_or(0, Voice::rate);
    let mut song = Song {
        id: None,
        from: 0,
        at: 0,
        start: i64::MIN,
        over: false,
    };
    let mut clock = Clock::at(0);
    let mut running = false;
    let mut wall = Wall::new();
    let began = rt::ticks();
    let mut meter = Meter::new();
    let mut late = Late::default();
    let mut heard_at = 0;
    let mut result = Ok(());
    // The places sought: on, back, to a picture between key ones, the end.
    let places = [
        length * 5 / 8,
        length / 8,
        length * 7 / 16,
        length * 15 / 16,
    ];
    let mut place = 0;
    let mut sought: Option<(i64, i64)> = None;
    let mut leave = i64::MAX;
    // The two hold-ups: when, how long, whether the sound goes on.
    let mut held = [(length / 4, 150_000, false), (length / 2, 900_000, true)].into_iter();
    let mut hold = if plan == Plan::HeldUp {
        held.next()
    } else {
        None
    };
    let mut mark: Option<(i64, Counts)> = None;
    let mut blocked = i64::MIN;
    if plan == Plan::Seeks {
        leave = i64::MIN;
    }
    // The planes' under- and overruns: which, how many passes of the loop
    // saw one, and the wall's time of the first and the last.
    let mut starved = (0, 0u32, 0, 0);
    let deadline = 4 * length + 20_000_000;
    loop {
        rt::check_in();
        let at = wall.now();
        let regs = &mut *unit.port().regs;
        let e = regs.read32(disp::reg::DINTRS) & event::UNDER_OVERRUN;
        if e != 0 {
            let _ = disp::ack_events(regs, event::UNDER_OVERRUN);
            let first = if starved.1 == 0 { at } else { starved.2 };
            starved = (starved.0 | e, starved.1 + 1, first, at);
        }
        if at > deadline {
            log!("  gave up: {:?}", player.counts);
            result = Err(None);
            break;
        }
        let mut did = false;
        if let Some(rig) = &mut parts.rig {
            let fed = voice
                .as_mut()
                .is_some_and(|v| rig.feed(&mut song, &mut player, v));
            if fed {
                meter.lap(Task::Sound);
            }
            if fed || ms() >= rig.next {
                rig.tick();
                meter.lap(Task::Mixer);
            }
            did |= fed;
            if running && at - heard_at > 50_000 {
                heard_at = at;
                if let Some(h) = rig.heard(&song, rate) {
                    late.heard += 1;
                    late.apart = late.apart.max((h - clock.now(at)).abs());
                    clock.heard(at, h);
                }
            }
        }
        let now = clock.now(at);

        // What the plan does next.
        if running && let Some((_, long, sound)) = hold.filter(|h| now >= h.0) {
            mark = Some((now, player.counts));
            if sound {
                blocked = at + long;
            } else {
                rt::delay_us(long as u32);
            }
            hold = held.next();
            meter.last = rt::ticks();
            continue;
        }
        if now >= leave || leave == i64::MIN {
            if place == places.len() {
                break;
            }
            let to = places[place];
            place += 1;
            leave = i64::MAX;
            if let Some(rig) = &mut parts.rig {
                rig.close(&mut song);
                rig.tick();
            }
            if let Some(v) = &mut voice {
                v.reset();
            }
            let Some(key) = player.seek(&mut file, to, false) else {
                log!("  no seek to {to}");
                result = Err(None);
                break;
            };
            (song.start, song.over) = (to, false);
            clock = Clock::at(to);
            running = false;
            sought = Some((at, key));
            meter.lap(Task::Read);
            continue;
        }

        // The picture due, once the last is on the panel.
        if screen.ready(unit.port())
            && (running || sought.is_some())
            && let Some(s) = player.show(now)
        {
            if let Some((_, f)) = player.picture() {
                screen.show(unit.port(), &f, s.at);
            }
            if let Some((from, key)) = sought.take() {
                let to = places[place - 1];
                late.landed += u32::from((s.time..s.time + each).contains(&to));
                log!(
                    "  SOUGHT {} us from the key picture at {key}: picture {} up after {} us",
                    to,
                    s.time,
                    wall.now() - from
                );
            } else {
                let by = now - s.time;
                late.count += 1;
                late.sum += by;
                late.worst = late.worst.max(by);
                late.refresh += u32::from(by > 16_667);
                if let Some((from, was)) = mark
                    && blocked < at
                    && by < each
                {
                    let [drawn, shown, passed, unseen, jumped] = since(player.counts, was);
                    log!(
                        "  HELD UP at {from}: in time again at {now}: {drawn} drawn, {shown} shown, {passed} passed over, {unseen} not shown, {jumped} jumped"
                    );
                    mark = None;
                    late.caught += 1;
                }
            }
            meter.lap(Task::Show);
            did = true;
        }

        if blocked < at {
            match player.draw(parts.decoder, unit, MBX_VRAM_SIZE as usize, now) {
                Ok(Drawn::Sent) => {
                    meter.lap(Task::Picture);
                    did = true;
                }
                Ok(Drawn::Full | Drawn::End) if !running => {
                    // Enough drawn: the sound starts, and the film with it.
                    running = true;
                    if let (Some(rig), Some(v)) = (&mut parts.rig, &voice) {
                        song.id = rig.open(v);
                    }
                    clock.run(wall.now());
                    if plan == Plan::Seeks {
                        leave = clock.now(wall.now()) + length / 8;
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    result = Err(Some(e));
                    break;
                }
            }
        }
        if !did && player.fetch(&mut file) == rp_video::ahead::Fetch::Read {
            meter.lap(Task::Read);
            did = true;
        }
        if player.done() && (plan != Plan::Seeks || place == places.len()) {
            break;
        }
        if player.done() {
            leave = i64::MIN;
        }
        if !did {
            rt::delay_us(200);
            meter.lap(Task::Idle);
        }
    }
    let (at, end) = (wall.now(), clock.now(wall.now()));
    // The last picture stays a moment, then all goes back.
    let _ = unit.wait();
    let regs = &mut *unit.port().regs;
    reglist::cancel(regs);
    between(regs);
    disp::video_hide(regs);
    found.restore(regs);
    let mut dry = 0;
    if let Some(rig) = &mut parts.rig {
        rig.close(&mut song);
        rig.tick();
        dry = rig.mixer.stats().starved;
    }
    let c = player.counts;
    let total: u64 = meter.spent.iter().sum::<u64>().max(1);
    let share = |t: Task| meter.spent[t as usize] * 1_000 / total;
    let busy = 1_000 - share(Task::Idle);
    let waited = c.waited * 1_000 / total;
    let what = match plan {
        Plan::Straight => "PLAYED",
        Plan::HeldUp => "HELD-UP",
        Plan::Seeks => "SEEKS",
    };
    log!(
        "{what} {} {turn:?}{}: {:?}; {at} us of wall, the film at {end} of {length}",
        film.name,
        if big { " scaled" } else { "" },
        c
    );
    log!(
        "  late: {} us on average, {} at worst, {} of {} by more than a refresh; the sound read {} times, at most {} us from the clock, dry {dry} so far",
        late.sum / i64::from(late.count.max(1)),
        late.worst,
        late.refresh,
        late.count,
        late.heard,
        late.apart
    );
    log!(
        "  CPU {}.{} %, {}.{} % of it only waiting for the decoder: pictures {}.{}, sound {}.{}, mixer {}.{}, reading {}.{}, showing {}.{}; the longest picture {} us, sound frame {} us",
        busy / 10,
        busy % 10,
        waited / 10,
        waited % 10,
        share(Task::Picture) / 10,
        share(Task::Picture) % 10,
        share(Task::Sound) / 10,
        share(Task::Sound) % 10,
        share(Task::Mixer) / 10,
        share(Task::Mixer) % 10,
        share(Task::Read) / 10,
        share(Task::Read) % 10,
        share(Task::Show) / 10,
        share(Task::Show) % 10,
        us(u64::from(meter.worst[Task::Picture as usize])),
        us(u64::from(meter.worst[Task::Sound as usize]))
    );
    log!(
        "  the plane: {} lists taken, the slowest after {} us, {} not as sent{}; under- and overruns 0x{:x} seen {} times, {} to {} us; the plane on at {} us",
        screen.taken,
        us(u64::from(screen.slowest)),
        screen.wrong,
        if screen.direct {
            "; THE CHIP TOOK NO LIST: written straight"
        } else {
            ""
        },
        starved.0,
        starved.1,
        starved.2,
        starved.3,
        us(u64::from(screen.up.wrapping_sub(began)))
    );
    if let Err(e) = result {
        log!("  STOPPED: {e:?}");
        return false;
    }
    let shown_all = c.shown as usize == film.sums.len();
    let went = match plan {
        // Nothing held it up: every picture must have been seen.
        Plan::Straight => shown_all,
        Plan::HeldUp => late.caught == 2,
        Plan::Seeks => late.landed == places.len() as u32,
    };
    // Timed by its sound, unless there is none to be had; and, but for the
    // emulator, by the chip's own lists.
    let sound = parts.rig.is_none() || late.heard > 0;
    let lists = TWIN || !screen.direct;
    went && sound && lists && screen.wrong == 0 && c.faults == 0
}

/// The sound brought up; `None` (and the films play by the wall) if it
/// can't be.
#[inline(never)]
fn sound_up<'g>(
    mut service: Service<'g>,
    scratch: &'static mut [u8],
    mut dma: Dma,
) -> Result<Rig<'g>, Service<'g>> {
    let output = match service.up() {
        Ok(p) => p.output,
        Err(e) => {
            log!("SOUND: up failed: {e:?}");
            return Err(service);
        }
    };
    let (ring, rest) = scratch.split_at_mut(MIXER_BYTES);
    static MIXER: rt::Slot<Mixer<'static>> = rt::Slot::new();
    let Some(mixer) = MIXER.put_with(|| Mixer::new(ring, output == Output::Speaker)) else {
        return Err(service);
    };
    if mixer.start(&mut dma, ms()).is_err() {
        log!("SOUND: the DMA engine refused the ring");
        let _ = service.down();
        return Err(service);
    }
    log!("SOUND: up, to the {}, level {LEVEL}", name(output));
    Ok(Rig {
        mixer,
        dma,
        service,
        memory: rest.get_mut(..STREAM),
        next: 0,
    })
}

fn main() -> ! {
    rt::init_mmu();
    let Some((regs, vram)) = rp_image::take_mbx() else {
        rp_image::fail("no display")
    };
    let mut display = Display::new(regs);
    let (plane, _) = display.adopt(MBX_VRAM_SIZE as usize);
    let end = plane.offset + plane.stride * usize::from(plane.height);
    {
        let mut con = Console::new(
            &mut vram[plane.offset..end],
            plane.stride,
            (0, 0),
            (480, 640),
            2,
            (0xFFFF, 0x0000),
        );
        let _ = writeln!(con, "RP-FILM: FILMS, UNATTENDED");
        let _ = writeln!(con, "NOBODY NEEDS TO WATCH OR LISTEN");
    }
    let mut regs = display.into_inner();
    log!(
        "RP-FILM: {} films; {}",
        FILMS.len(),
        if TWIN {
            "the twin draws"
        } else {
            "the 2700G draws"
        }
    );
    // The clock's trim, beside Windows Mobile's own reading of it
    // (rp-wmrest; docs/drivers/rtc.toml).
    log!("CLOCK: trim RTTR 0x{:08x}", rp_hal_pxa27x::rtc::trim());
    let cpld = devices::take_cpld().map(|(b, t)| Cpld::adopt(b, t).0);
    let was = found(cpld.as_ref());
    if end > FRAMES || LISTS + 0x80 > vram.len() {
        log!("no room for the frames: the screen ends at 0x{end:x}");
        finish(cpld, was, false)
    }

    static DECODER: rt::Slot<Decoder> = rt::Slot::new();
    static MP3: rt::Slot<rp_mp3::Decoder> = rt::Slot::new();
    static AAC: rt::Slot<rp_aac::Decoder> = rt::Slot::new();
    static WORK: rt::Slot<Work> = rt::Slot::new();
    static ARENA: rt::Slot<[i32; rp_aac::ARENA]> = rt::Slot::new();
    let (
        Some(decoder),
        Some(mp3),
        Some(aac),
        Some(work),
        Some(arena),
        Some(pool),
        Some(scratch),
        Some(gpio),
        Some(i2c),
        Some(i2s),
        Some(dma),
    ) = (
        DECODER.put_in(Decoder::new_in),
        MP3.put_in(rp_mp3::Decoder::make),
        AAC.put_in(rp_aac::Decoder::make),
        WORK.put_in(|m| m.write(Work::new())),
        ARENA.put_in(|m| m.write([0; rp_aac::ARENA])),
        devices::take_ram_pool_bytes(),
        devices::take_scratch(),
        rt::take_gpio(),
        rt::take_i2c(),
        rt::take_i2s(),
        rt::take_dma(dma_map::AUDIO),
    )
    else {
        log!("a device or a buffer is taken");
        finish(cpld, was, false)
    };
    let gpio = RefCell::new(Gpio::new(gpio));
    let (tables, rest) = pool.split_at_mut(ROOM);
    log!("CPU: {} kHz", clocks::measure_core_khz(20));
    // The sound decoders' and the mixer's sums in iWMMXt.
    let single = rp_hal_pxa27x::iwmmxt::single_access(true);
    rp_hal_simd::set_unit(true);

    let (mut rig, mut spare) = (None, None);
    if was.is_some() {
        let service = rp_audio_x51v::service(&gpio, cpld, i2c, i2s, LEVEL);
        match sound_up(service, scratch, dma) {
            Ok(r) => rig = Some(r),
            Err(s) => spare = Some(s),
        }
    } else {
        log!("SOUND: no board chip, so none");
    }

    // The decoder's clock on, the unit reset (S0 and S1 of ADR-0025).
    let clock = regs.read32(M24CLK);
    regs.write32(M24CLK, mv::m24clk_on(clock));
    rt::delay_us(1_000);
    reset(&mut regs);
    let memory = if TWIN {
        Memory::Twin(Twin::new(vram))
    } else {
        Memory::Chip(vram)
    };
    let mut unit = Unit::new(Gpu {
        regs: &mut regs,
        memory,
    });
    let mut parts = Parts {
        decoder,
        tables,
        ring: &mut rest[..RING],
        sound: Room {
            mp3,
            aac,
            arena,
            work,
        },
        rig,
    };
    let (mut right, mut went) = (0, 0);
    let mut plays = 0;
    for (k, film) in FILMS.iter().enumerate() {
        log!("FILM {}: {} bytes", film.name, film.bytes.len());
        right += u32::from(every(film, &mut parts, &mut unit));
        let staged = WIDTHS.then(|| widths::stage(unit.port()));
        if WIDTHS && k == 0 {
            widths::case(unit.port());
        }
        // Full screen, lying down; the small film doubled by the display.
        let mut runs = [Some((SUMMED, true, Plan::Straight)), None, None, None, None];
        if k == 0 && !WIDTHS {
            runs[1] = Some((Turn::Upright, false, Plan::Straight));
            runs[2] = Some((Turn::Left, true, Plan::HeldUp));
        }
        if k < 2 {
            runs[3] = Some((Turn::Right, true, Plan::Seeks));
        }
        for how in runs.into_iter().flatten() {
            plays += 1;
            went += u32::from(play(film, &mut parts, &mut unit, how));
        }
        if let Some(found) = staged {
            let regs = &mut *unit.port().regs;
            between(regs);
            disp::video_hide(regs);
            found.restore(regs);
        }
    }
    // Over what the last film left in the first frame: any still picture.
    if WIDTHS {
        let (right, of) = widths::widths(unit.port());
        log!("WIDTHS: {right} of {of} controls as they must be");
        // Last, and all before it on the card: never run on the X51v.
        rp_hal_x51v::cardsink::flush();
        widths::cut(unit.port());
    } else if !FILMS.is_empty() {
        switches(unit.port());
    }
    drop(unit);
    reset(&mut regs);
    regs.write32(M24CLK, clock);
    log!("put back: the decoder reset, M24CLK 0x{clock:x}");
    if let Some(mut r) = parts.rig {
        r.mixer.stop(&mut r.dma);
        let s = r.mixer.stats();
        log!(
            "SOUND: {} wakes, {} late, {} dry, {} failed",
            s.wakes,
            s.late,
            s.starved,
            s.ring_failed
        );
        let _ = r.service.down();
        spare = Some(r.service);
    }
    let cpld = spare.and_then(|mut s| s.board_mut().cpld.take());
    rp_hal_simd::set_unit(false);
    rp_hal_pxa27x::iwmmxt::single_access(single);
    log!(
        "RESULT: {right} of {} films right in every picture; {went} of {plays} plays as they must be",
        FILMS.len()
    );
    finish(cpld, was, true)
}

fn reset(regs: &mut Mmio) {
    for (off, v) in RESET_SEQUENCE {
        regs.write32(MVED + off, v);
        rt::delay_us(10);
    }
}

fn finish(cpld: Option<BoardCpld>, was: Option<(u16, u16)>, ran: bool) -> ! {
    put_back(cpld, was);
    if ran {
        log!("{}", crate::MARKER);
    }
    if devices::loader_present() {
        rt::delay_us(500_000);
    }
    rp_image::finish()
}
