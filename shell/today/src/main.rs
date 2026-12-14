//! Test image (ADR-0021): the device side of `rp-today` (see the library's
//! documentation): input, the tickless loop, the latency log.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod oswifi;

#[cfg(target_os = "none")]
mod osradio;

#[cfg(target_os = "none")]
mod btshare;

#[cfg(any(target_os = "none", test))]
mod osbatt;

#[cfg(target_os = "none")]
mod storage;

#[cfg(target_os = "none")]
mod image {
    use core::cell::RefCell;
    use core::fmt::Write;

    /// Numbers as six-digit hex words in a log line (`{:06X?}` of the
    /// array brought 3 KB of the formatter's list builder for it).
    struct Hex<'a>(&'a [u32]);
    impl core::fmt::Display for Hex<'_> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            for (k, v) in self.0.iter().enumerate() {
                if k > 0 {
                    f.write_str(" ")?;
                }
                write!(f, "{v:06X}")?;
            }
            Ok(())
        }
    }

    use rp_draw::Frame;
    use rp_draw::Renderer as _;
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::layers::Snapshot;
    use rp_drv_pxa_gpio::{Gpio, OwnPin};
    use rp_drv_pxa_keypad::Keypad;
    use rp_drv_pxa_keypad::keys::{Keys, Kind, Timing};
    use rp_drv_pxa_mmc::PxaMmc;
    use rp_drv_pxa_ssp::Ssp;
    use rp_drv_pxa_uart::PxaUart;
    use rp_drv_pxa_udc::{Layout as UsbLayout, Udc};
    use rp_drv_sdcard::{BLOCK, Identity, SdCard, mbr_partitions};
    use rp_drv_tsc2046::Tsc2046;
    use rp_fat::AnyVolume;
    use rp_gfx::layer::{Layer, PlaneFormat};
    use rp_gfx::render::CpuRenderer;
    use rp_graphics::{
        ClientId, Graphics, Handle, LayerState, NoFade, Source, Step, ThreeD, Window,
    };
    use rp_hal_mem::{load32_volatile, store32_volatile};
    use rp_hal_pxa27x::soc::irq;
    use rp_hal_pxa27x::{Mmio, cpu, pmu, rt};
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices::RunLog;
    use rp_mbx_render::{Layout, LocalMem, Mbx2dRenderer};
    use rp_mbx3d_render::Clock;
    use rp_shell::{Action, Input, Key, Shell, Time};
    use rp_touch_cal::{Calibration, Filter, Pen, Sample};
    use rp_vram_map::{POOL, Pool};

    use rp_today::{Depth, H, Latency, W, WallScratch, clock};

    use rp_image::crash;
    use rp_today::PIC_CLASSES;
    use rp_today::rain::Composed;

    rp_image::entry!(main);

    /// Microseconds from OSCR0 (3.25 MHz), kept running across its wrap:
    /// the graphics service's clock.
    struct TickClock {
        last: u32,
        us: u32,
        rest: u32,
    }

    impl Clock for TickClock {
        fn now_us(&mut self) -> u32 {
            let t = rt::ticks();
            let d = u64::from(t.wrapping_sub(self.last)) * 4 + u64::from(self.rest);
            self.last = t;
            self.us = self.us.wrapping_add((d / 13) as u32);
            self.rest = (d % 13) as u32;
            self.us
        }

        fn delay_us(&mut self, us: u32) {
            rt::delay_us(us);
        }
    }

    /// 2700G local memory through the CPU's window onto it.
    struct VramCpu(&'static mut [u8]);

    /// 2700G local memory as the renderer stores into it: a picture's long
    /// stores staged in the SRAM and sent by DMA, the rest by the CPU
    /// (R465; `rp_vram_map::StagingMem` has the rule 0 and run E's times).
    type Vram = rp_vram_map::StagingMem<'static, VramCpu, Upload>;

    /// The uploads' DMA channel ([`dma_map::UPLOAD`]) and the physical
    /// address of 2700G local memory.
    struct Upload(rp_hal_pxa27x::dma::Dma, u32);

    /// The longest a 32 KiB half may take (it takes ~1 ms at the bus's
    /// 30 MB/s): past it the channel is stopped and the CPU stores it.
    const UPLOAD_TIMEOUT_TICKS: u32 = 3_250 * 50;
    /// How long after the last key or pen event a page is rebuilt ahead
    /// (run os-0012: the rebuild landing between two steps of a slider's
    /// drag). Rule 0: Android's and iOS's idle work waits for the input to
    /// settle (an idle handler, a run-loop mode a drag leaves); ours keys
    /// off the last event itself, and 600 ms is past the 0.2-0.5 s gap
    /// between a drag's taps in the log (514 682 - 519 083 ms).
    const HANDS_OFF_MS: u64 = 600;

    impl rp_vram_map::Sender for Upload {
        #[optimize(size)]
        fn send(&mut self, words: &[u32], at: usize) -> bool {
            let Ok(at) = u32::try_from(at) else {
                return false;
            };
            self.0
                .arm_copy_to_device_memory(rp_hal_mem::words_as_bytes(words), self.1 + at)
        }

        #[optimize(size)]
        fn wait(&mut self) -> bool {
            use rp_hal_api::DmaEngine as _;
            let t0 = rt::ticks();
            loop {
                match self.0.done() {
                    Some(ok) => return ok,
                    None if rt::ticks().wrapping_sub(t0) > UPLOAD_TIMEOUT_TICKS => {
                        self.0.abort();
                        return false;
                    }
                    None => {}
                }
            }
        }
    }

    /// The uploads' channel and the SRAM layout's staging, if both are
    /// free. The DMA takes physical addresses (`devmap::pa`: the 2700G's
    /// and the SRAM's windows move under the kernel's map).
    #[inline(never)]
    fn upload_stage(vram: &[u8]) -> Option<(Upload, &'static mut [u32])> {
        let dma = rt::take_dma(rp_hal_pxa27x::dma_map::UPLOAD)?;
        let staging = rp_hal_pxa27x::diag::take_sram_range(rp_hal_pxa27x::sram_map::STAGING)?;
        let at = rp_hal_pxa27x::devmap::pa(vram.as_ptr().addr()) as u32;
        Some((Upload(dma, at), staging))
    }

    impl LocalMem for VramCpu {
        fn store(&mut self, at: usize, words: &[u32]) {
            for (k, &w) in words.iter().enumerate() {
                let _ = store32_volatile(self.0, at + 4 * k, w);
            }
        }

        fn load(&self, at: usize) -> Option<u32> {
            load32_volatile(self.0, at)
        }

        fn sync(&mut self) {
            cpu::drain_write_buffer();
        }
    }

    // The image's long-lived objects, in `.bss` (counted by the build's
    // budget) instead of `main`'s frame: as locals they made it 22 KiB deep
    // and an older build overflowed its stack (2026-10-17).
    static TWO_D: rt::Slot<Mbx2dRenderer<Mmio, Vram>> = rt::Slot::new();
    static GFX: rt::Slot<Graphics<'static, Mmio, Vram>> = rt::Slot::new();
    /// The service's 3D state (~6 KiB): lent for the apps' moving lists,
    /// composed by the 3D core (R414, `docs/design/list-3d-compose.md`).
    static THREE_D: rt::Slot<ThreeD> = rt::Slot::new();
    static SHELL: rt::Slot<Shell> = rt::Slot::new();
    /// The icon maker (its contrast map, R629, kept out of `main`'s frame:
    /// the stack rule).
    static MAKER: rt::Slot<rp_today::Maker<'static>> = rt::Slot::new();
    static FRAME: rt::Slot<Frame> = rt::Slot::new();
    /// Touch to flush, then its parts: landing to verdict, frame + queueing,
    /// queue to flip; then the loop's period while the pen is down (the
    /// replay's: the first 256 of its ~530 count towards the median).
    static LATENCY: rt::Slot<[Latency; 5]> = rt::Slot::new();
    /// A window's backdrop being painted ahead of its open (R547).
    static AHEAD: rt::Slot<Option<rp_app::aurora::Painter>> = rt::Slot::new();
    /// What was pressed and whether it was answered (`main`'s trail).
    static TRAIL: rt::Slot<rp_today::trail::Trail> = rt::Slot::new();
    /// One movement's frames (an entrance, a drag, a fling: frames less
    /// than [`BURST_GAP_MS`] apart): CPU, queue to flip, and the period
    /// between frames, summed up in one run-log line when it ends (the
    /// first device run's per-frame lines filled the 64 KiB log).
    static BURST: rt::Slot<[Latency; 3]> = rt::Slot::new();
    /// The wallpaper's conversion rows (the 16-bit comparison's dither).
    static WALL: rt::Slot<WallScratch> = rt::Slot::new();
    /// R115's windowless frames kept for the summary (704 B: out of
    /// `main`'s frame, the stack rule).
    type Windowless = [(u32, [(u16, u16, u32); 3], usize, Option<(u32, u32)>); 16];
    static WINDOWLESS: rt::Slot<Windowless> = rt::Slot::new();
    static DIAL_IMGS: rt::Slot<[rp_draw::Image; rp_shell::station::DIALS.len()]> = rt::Slot::new();
    /// The SD card and the CF card: in `.bss`, not `main`'s frame.
    static CF: rt::Slot<Option<(Card, u32)>> = rt::Slot::new();
    /// The picture store (option C, docs/design/weather-rule0.md): the
    /// pictures the screens show, at their sizes; the shell holds handles
    /// to them (ADR-0021 rule 1), both renderers read them by handle
    /// (ADR-0030 G3), the pixels in SDRAM where the CPU composes (ADR-0022
    /// rule 2).
    static PICS: rt::Slot<rp_draw::pics::Pics<'static>> = rt::Slot::new();

    static CARD: rt::Slot<Option<(Card, u32)>> = rt::Slot::new();
    /// The screen recorder (R554).
    static RECORDING: rt::Slot<Recording> = rt::Slot::new();
    // The radar's rain cells' descriptions (their pixels are in the RAM pool).
    static RADAR_IMGS: rt::Slot<[rp_draw::Image; 3]> = rt::Slot::new();
    /// Every glass setting's art records (O3b, R560: `rp_shell::glass`;
    /// no pixels of their own: the approved art's, transformed as drawn).
    static GLASS_ARTS: rt::Slot<rp_shell::glass::Grid> = rt::Slot::new();
    /// The wallpaper this image was built with (`RP_TODAY_WALLPAPER`).
    const WALL_NAME: &str = env!("RP_TODAY_WALLPAPER_NAME");

    /// Touch screen chip select and pen interrupt (docs/hw/touch.md).
    const TS_CS: u8 = 24;
    const TS_PENIRQ: u8 = 94;
    /// The Power button's line (docs/hw/README.md: GPIO0, 0 at rest; read
    /// as held at 1, the emulator's model, R-row "Power's pressed level"
    /// until a run on the X51v confirms it).
    const POWER_GPIO: u8 = 0;
    /// OS timer ticks per millisecond.
    const TICKS_MS: u32 = 3250;
    /// An answer's body read on within a pass (R472): until the link is
    /// quiet this long, at most this long in all.
    const NET_QUIET: u32 = TICKS_MS / 2;
    const NET_BURST_MAX: u32 = 4 * TICKS_MS;
    /// Frames further apart than this end a movement (its summary line).
    const BURST_GAP_MS: u64 = 250;
    /// An answer to a touch slower than this gets its own log line.
    const SLOW_ANSWER_US: u32 = 40_000;
    /// A frame (after the first, which builds the background: ~54 ms)
    /// taking more CPU than this gets its own log line.
    const SLOW_FRAME_US: u32 = 10_000;
    /// Samples the recorder keeps (~47 bytes each with the early settling
    /// values: ~2 s of pen-down at ~7 ms a sample, ~14 KB). It was 1150
    /// (~54 KB): with a watched run's screen lines the 64 KiB run log
    /// filled at 130 s and lost the run's end twice (2026-10-31).
    const RECORD: u32 = 300;
    /// The sleep between samples while a touch is in progress: 5 ms, with
    /// ~2 ms samples (X settles 32 conversions, not 256) a sample every ~7
    /// ms, the rate the filter's per-sample thresholds were proven at on
    /// the device (2026-10-14: 1 ms sleeps and ~6 ms samples; no tap
    /// pressed far). Shorter samples first, a faster rate only once the
    /// filter is checked at it (docs/hw/touch.md, "Faster samples").
    const PEN_DOWN_SLEEP_MS: u32 = 5;

    /// The touch replay (`RP_TODAY_REPLAY`, `rp_today::replay`): the
    /// recording instead of the pen, its numbers on a `TR` line for the
    /// ratchet, the run ending by itself. The recorder is off in it (its
    /// lines go to the card as they are logged, a sector write each:
    /// quality audit C58, C59), unless `RP_TODAY_REPLAY_RECORD` keeps it
    /// on to measure what those lines cost.
    const REPLAY: bool = option_env!("RP_TODAY_REPLAY").is_some();
    const REPLAY_RECORD: bool = option_env!("RP_TODAY_REPLAY_RECORD").is_some();
    /// R777's motion replay (`RP_TODAY_REPLAY_REALTIME`, `cargo xtask
    /// motion-replay`'s drags): within a touch the recorded samples come at
    /// the pen's own pace through the same wait a stylus takes (the replay's
    /// one sample a pass skipped it, and os-0030's drags lost their frames
    /// in it), and the movements' lines are written as on a person's run:
    /// drags measured on the X51v with no one holding the stylus.
    const REPLAY_REALTIME: bool = option_env!("RP_TODAY_REPLAY_REALTIME").is_some();
    /// A slow movement's numbers, for its two run-log lines.
    struct MovementLine {
        first: u64,
        ms: u64,
        kind: &'static str,
        frames: u64,
        /// A frame's time between frames: asleep, music, card asks (us).
        cost: [u64; 3],
        moves: u64,
        /// The passes a wanted frame was held: engine, aside, backdrop, reveal.
        held: [u32; 4],
        per_med: u64,
        per_worst: u64,
        cpu: [u64; 2],
        engine: [u64; 2],
        bg_px: u64,
        rows: u64,
        reused: u64,
        idle: u64,
    }

    /// A slow movement's two lines (R777), out of the main loop: the loop
    /// is one function of thousands of lines, and its formatting inline
    /// pushed the replay build's literal pools out of an ARM load's 4 KB
    /// reach ("out of range pc-relative fixup value").
    #[inline(never)]
    fn movement_lines(m: &MovementLine) {
        let fps10 = if m.per_med > 0 {
            10_000_000 / m.per_med
        } else {
            0
        };
        let _ = writeln!(
            RunLog,
            "movement at {} ms: a frame's time between frames (R777): asleep {} us, music {} us, card asks {} us; {} pen moves; a wanted frame held {} passes by the engine, {} by the aside, {} by the backdrop, {} by a reveal",
            m.first,
            m.cost[0],
            m.cost[1],
            m.cost[2],
            m.moves,
            m.held[0],
            m.held[1],
            m.held[2],
            m.held[3]
        );
        let _ = writeln!(
            RunLog,
            "movement at {} ms ({}): {} frames in {} ms, period median {} us (~{}.{} fps), worst {} us; CPU median {} us, worst {} us; queue to flip median {} us, worst {} us; background rebuilt {} px, rows written {}, reused {}; {} waits for the stylus left out",
            m.first,
            m.kind,
            m.frames,
            m.ms,
            m.per_med,
            fps10 / 10,
            fps10 % 10,
            m.per_worst,
            m.cpu[0],
            m.cpu[1],
            m.engine[0],
            m.engine[1],
            m.bg_px,
            m.rows,
            m.reused,
            m.idle
        );
    }

    /// The Reveal's glide as a graded movement (R777: `cargo xtask
    /// cardlog`'s verdict reads it as an opening, target 30 fps): its
    /// commits' periods (`gaps`, us, sorted here), and its frames' CPU
    /// (sum, count, worst; us).
    #[inline(never)]
    fn reveal_line(t0: u64, gaps: &mut [u32], cpu: (u32, u32, u32), split: (u32, u32)) {
        if gaps.is_empty() {
            return;
        }
        gaps.sort_unstable();
        let med = u64::from(gaps[gaps.len() / 2]);
        let worst = gaps[gaps.len() - 1];
        let all: u64 = gaps.iter().map(|&g| u64::from(g)).sum();
        let fps10 = if med > 0 { 10_000_000 / med } else { 0 };
        let _ = writeln!(
            RunLog,
            "movement at {t0} ms (opening): {} frames in {} ms, period median {med} us (~{}.{} fps), worst {worst} us; CPU mean {} us, worst {} us; a step staged to done {} us, done to the next staged {} us (means); the Reveal's glide, its commits alone (R777)",
            gaps.len() + 1,
            all / 1000,
            fps10 / 10,
            fps10 % 10,
            cpu.0 / cpu.1.max(1),
            cpu.2,
            split.0 / gaps.len() as u32,
            split.1 / gaps.len() as u32
        );
    }

    /// A build switch's decimal digits (anything else ends the number).
    const fn parse_u64(v: &str) -> u64 {
        let b = v.as_bytes();
        let mut n = 0u64;
        let mut i = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            n = n * 10 + (b[i] - b'0') as u64;
            i += 1;
        }
        n
    }
    /// R188's measurement (the owner's list of 2026-11-09 item 4): the
    /// touch replay held until this many ms after the Today screen first
    /// shows (`RP_TODAY_REPLAY_HOLD_MS`; 0, the ratchet's, starts at once),
    /// so the icon pack's reading and the pictures' making (2.8 s and 1.8 s
    /// on the X51v, run today-0081) are done before the first touch.
    const REPLAY_HOLD_MS: u64 = match option_env!("RP_TODAY_REPLAY_HOLD_MS") {
        Some(v) => parse_u64(v),
        None => 0,
    };
    /// The unattended game test (`RP_TODAY_AUTO_GAME=<s>`, a test image
    /// only, never the OS's card kit): the first game started this many
    /// seconds after the start as if its icon were tapped, Power held for
    /// the player [`AUTO_GAME_END_S`] seconds into it, then the loader
    /// again 15 s after the desktop is back, so a run on the X51v proves
    /// Game Mode with no one at the device and the PC reads its log.
    const AUTO_GAME_S: u64 = match option_env!("RP_TODAY_AUTO_GAME") {
        Some(v) => parse_u64(v),
        None => 0,
    };
    /// The unattended app test (`RP_TODAY_AUTO_APP=<n>`, a test image only,
    /// never the OS's card kit): app program `n` (of `rp_app::system::APPS`)
    /// opened 10 s after the start as if its icon were tapped, then the
    /// loader again 20 s later, so a run on the X51v opens it with its
    /// owner's own data and the PC reads the log (R714: Calendar faulted on
    /// the X51v only, not in the emulator).
    const AUTO_APP: Option<u8> = match option_env!("RP_TODAY_AUTO_APP") {
        Some(v) => Some(parse_u64(v) as u8),
        None => None,
    };
    /// How long the unattended game test plays before its Power hold
    /// (`RP_TODAY_AUTO_GAME_END=<s>`, 90 by default; a map's load can take
    /// a minute).
    const AUTO_GAME_END_S: u32 = match option_env!("RP_TODAY_AUTO_GAME_END") {
        Some(v) => parse_u64(v) as u32,
        None => 90,
    };
    /// R185's look check (`RP_TODAY_LOOK_CHECK`, sheet
    /// `docs/research/sheets/r185-look-check-unattended.md`): while the
    /// Weather app is up and nothing is in flight, the look the panel
    /// shows (`rp_today::look`, from pixels read back off the display) is
    /// checked against the look chosen, every pass; a mismatch is logged
    /// `LOOK WRONG`.
    const LOOK_CHECK: bool = option_env!("RP_TODAY_LOOK_CHECK").is_some();

    /// The apps' moving lists composed by the 3D core (R414 steps 3-4):
    /// on, held pixel-exact by emu-apps (from rp-v0.35.0, whose 3D core
    /// writes the dithered RGB565 target as the X51v does; rp-v0.34.0 wrote
    /// it as 32-bit pixels, 2026-11-25). `RP_TODAY_LIST_2D` draws the lists
    /// by the 2D path (a comparison build). The 32-bit texel's alpha on the
    /// X51v is R419's device check, not yet run.
    const LIST_3D: bool = option_env!("RP_TODAY_LIST_2D").is_none();

    /// The profile (`RP_TODAY_PROFILE`, with the replay; R81 item 1, the
    /// owner's "measure first"): the performance monitor around each hot
    /// path ([`Zone`]), where its cycles go (work, waiting on data, full
    /// write buffers, instruction fetch) and why (misses a thousand
    /// instructions), one `PROFILE` line a zone at the replay's end. Off:
    /// no counter is touched.
    const PROFILE: bool = option_env!("RP_TODAY_PROFILE").is_some();

    /// A profiled hot path: each span counted under the next of
    /// [`pmu::SETS`] in turn (three counters, six events: multiplexed over
    /// the replay's repeated work). Spans never nest ([`pmu::start`] resets
    /// the counters).
    struct Zone {
        tally: pmu::Tally,
        next: usize,
    }

    impl Zone {
        const fn new() -> Self {
            Self {
                tally: pmu::Tally {
                    spans: [0; 2],
                    cycles: [0; 2],
                    events: [[0; 3]; 2],
                },
                next: 0,
            }
        }

        /// `f`, counted when [`PROFILE`] is on.
        fn run<R>(&mut self, f: impl FnOnce() -> R) -> R {
            if !PROFILE {
                return f();
            }
            let set = self.next % pmu::SETS.len();
            self.next += 1;
            let span = pmu::start(pmu::SETS[set]);
            let r = f();
            self.tally.add(set, pmu::read(span));
            r
        }
    }

    /// The reminder's chime ([`rp_audio::chime::REMINDER`]): its level
    /// (0-100), each note's amplitude and the bytes of its DMA ring. A test
    /// kit's build (`cargo xtask apps-kit` sets `RP_KIT_QUIET`) plays at the
    /// owner's test level, 5% of full amplitude (the codec's taper: level 22
    /// is 4.8%, xtask's `xashkit::TEST_LEVEL`; owner 2026-11-23: every test
    /// at 5%); his own builds at 70.
    /// R763: the song number a station plays as (the card's list holds
    /// 255 at most below it).
    const RADIO: u8 = 255;

    /// A station's refusal as the app reads it: its number, and the
    /// station's HTTP status where it gave one.
    fn radio_code(w: crate::osradio::Why) -> (u8, u16) {
        use crate::osradio::Why;
        match w {
            Why::NoWifi => (0, 0),
            Why::Secure => (1, 0),
            Why::BadUrl => (2, 0),
            Why::Lookup => (3, 0),
            Why::NoAnswer => (4, 0),
            Why::Refused(s) => (5, s),
            Why::Lost => (6, 0),
        }
    }

    const CHIME_LEVEL: u32 = if option_env!("RP_KIT_QUIET").is_some() {
        22
    } else {
        70
    };
    const CHIME_AMPLITUDE: u16 = 12_000;
    /// The speaker's ring: the reminder's chime and the music. R769 (the
    /// owner, kit os-0029: the speaker "skipped ... alot" where Windows
    /// Mobile plays the file clean): 128 KB, 743 ms at 44.1 kHz, in
    /// [`SPK_PARTS`] parts each refilled as the engine leaves it, so the
    /// loop may be held about 650 ms before a sound repeats (64 KB in two
    /// halves held 186 ms). Windows Mobile refills from the DMA interrupt;
    /// one loop has no interrupt, so the ring is long and the work a part
    /// at a time. The most the audio channel's 32 descriptors carry
    /// (`dma_map`: 4 KB each) with no RAM taken from any other image.
    const CHIME_RING: usize = 131_072;
    /// The song cache (R779 M1b): a song read ahead into RAM, so the
    /// player decodes from RAM and never waits on the card: 256 KB is ~16 s
    /// of a 128 kbps MP3 and ~1.5 s of the heaviest FLAC, past os-0030's
    /// longest stall (836 ms).
    const SONG_CACHE: usize = 262_144;
    /// The most the cache is filled by in one pass (a bounded card read).
    const SONG_PIECE: usize = 32_768;
    /// The sleep timer's fade (ms), R763: today's players fade, Windows
    /// Mobile had no sleep timer.
    const SLEEP_FADE_MS: u32 = 20_000;
    /// The speaker ring's parts (16 KB, 93 ms each).
    const SPK_PARTS: usize = 8;
    /// R779 M1b-2: the sound thread's stack (words): 32 KB, the decoder's
    /// path well inside it (the whole image's deepest is 37 KB of 64, the
    /// song path with the loop's frames under it).
    const SOUND_STACK_WORDS: usize = 8192;
    /// R779 M2: storage's worker's stack (words): 16 KB, its job a FAT
    /// read of one piece under the shell's loop's frames (the loop sleeps
    /// then: its frames are short).
    const STORAGE_STACK_WORDS: usize = 4096;
    /// R779 M2: under this many bytes of the song held ahead (half the
    /// cache), the loop reads for itself rather than leave it to storage's
    /// worker in its sleeps. Half, not a quarter: what's held is what rides
    /// out a stall of the loop (a quarter, 64 KB, was 1.3 s of the check's
    /// song, and its 2 s hold ran the speaker dry 720 ms); the worker keeps
    /// the rest full.
    const SONG_LOW: usize = SONG_CACHE / 2;
    /// R779 M2: storage's worker's piece of a song: 8 KB, about 10 ms on
    /// the X51v's card (os-0030: 32 KB took up to 41 ms), so a piece fits
    /// in the loop's sleep between two frames of a movement.
    const STORAGE_PIECE: usize = 8 * 1024;
    /// R779 M1b-2: the sound thread on (`RP_TODAY_SOUND_THREAD=0` builds the
    /// loop refilling alone, as before).
    /// R779 M1b-2's emulator check (`cargo xtask emu-today-sound`): song 0
    /// of the card played from 2 s, the loop held 2 s at 4 s into it (as
    /// os-0030's longest steps), stopped at 10 s and back to the loader.
    const SOUND_TEST: bool = matches!(option_env!("RP_TODAY_SOUND_TEST"), Some(v) if v.len() == 1 && matches!(v.as_bytes()[0], b'1' | b'2'));
    /// R779 M1b-3's check (`RP_TODAY_SOUND_TEST=2`): the same, to a
    /// headset the image pairs by itself first (the emulator's).
    const SOUND_TEST_HS: bool = matches!(option_env!("RP_TODAY_SOUND_TEST"), Some(v) if v.len() == 1 && v.as_bytes()[0] == b'2');
    /// [`SOUND_TEST_HS`]'s steps: the stage, the headset's number, the PIN
    /// tried (`pair::FIXED`'s order).
    static HS_TEST: rt::Global<(u8, u8, u8)> = rt::Global::new((0, 0, 0));
    const SOUND_THREAD: bool = match option_env!("RP_TODAY_SOUND_THREAD") {
        Some(v) => !(v.len() == 1 && v.as_bytes()[0] == b'0'),
        None => true,
    };

    /// The wallpaper, packed by the build (R208, `rp_inflate::plane`: 460
    /// KB of planes in ~98 KB); unpacked at start into the RAM pool.
    static WALLPAPER_PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wallpaper.rppl"));

    /// The plane path (sheet weather-gpu-movement.md, "The plane path
    /// build, as built"; ADR-0034 C4 as changed, L2): the Weather pages on
    /// the page layer, moved by repointing the video plane in the blanking.
    /// `RP_TODAY_2D` builds the 2D renderer's way instead, to compare.
    const PLANES: bool = option_env!("RP_TODAY_2D").is_none();
    /// The tallest page picture's rows (Hourly's, 1,332).
    const PIC_ROWS: usize = rp_shell::picture_rows(1) as usize;
    /// The pages' 2700G memory: three pictures and one being rebuilt (~3.9
    /// MiB of the pool's ~8.4).
    // Hourly at 32 bits (4.6 MB), Now and 10 Day at 16, the app and its
    // chrome composed ahead (0.6 MB each): within the 8.4 MB pool.
    const PAGES_QUOTA: u32 = 15 << 19;

    /// A page's picture and the key of the draw list it was drawn from.
    type Page = Option<(Handle, u32)>;

    /// A movement's frames driven by the pen.
    const BURST_FINGER: u8 = 1;
    /// A movement's frames an app's window opening or closing.
    const BURST_OPENING: u8 = 2;
    /// A movement's frames a fling, rebound or entrance.
    const BURST_ANIM: u8 = 4;
    /// Frames while something moves by itself unasked: the living sky, a
    /// notice. Without this or the bits above a burst is no movement but
    /// repaints as content arrives (start-up's icons, a desktop's files):
    /// R580, they had read as slow unattended movements.
    const BURST_LIVE: u8 = 8;

    /// A movement's kind as the log names it, and its frame period's
    /// target (us): 60 fps under the finger, 30 the floor for the rest
    /// (interaction.md, Motion). Unattended: the sky, a notice. A
    /// "repaint" (nothing moving, content arriving) has no target: it is
    /// counted, not graded (R580).
    ///
    /// The finger's only when most of its frames had the stylus down
    /// (`finger`): one tap's frame made a whole closing "finger" and
    /// held its 30 fps floor to 60 (emu-happy 2026-12-06, the closing at
    /// 135,453 ms; R571).
    const fn burst_kind_name(bits: u8, finger: bool) -> (&'static str, u32) {
        if finger {
            ("finger", 16_667)
        } else if bits & BURST_OPENING != 0 {
            ("opening", 33_333)
        } else if bits & BURST_ANIM != 0 {
            ("animation", 33_333)
        } else if bits & BURST_LIVE != 0 {
            ("unattended", 33_333)
        } else {
            ("repaint", u32::MAX)
        }
    }

    /// The Today screen's forecast cards in the run log: each day's
    /// condition and its picture (its key, and whether the store still
    /// holds it), or "none" (R181: a card drawn without its icon said
    /// nothing).
    #[optimize(size)]
    fn cards_line(shell: &rp_shell::Shell, pics: &rp_draw::pics::Pics<'_>) {
        let _ = write!(RunLog, "today cards:");
        for (id, pic) in shell.today_cards() {
            let _ = match pic {
                Some(p) => write!(
                    RunLog,
                    " {id}:{:#x}{}",
                    p.key(),
                    if pics.is_live(p) { "" } else { " stale" }
                ),
                None => write!(RunLog, " {id}:none"),
            };
        }
        let _ = writeln!(RunLog);
    }

    /// Card file `stem`'s bytes from `off` into `out` (all of it), across
    /// its parts (`<stem>A.PAK`, `B`, ..., each [`rp_today::PACK_PART`]
    /// bytes but the last): one ranged read a part, the volume mounted
    /// once. False if the card, a part or a byte is missing. Nothing is
    /// logged while it reads.
    #[optimize(size)]
    fn read_span(card: &mut Card, start: u32, stem: [u8; 5], off: u64, out: &mut [u8]) -> bool {
        rp_hal_x51v::cardsink::settle_sd();
        // FAT or exFAT alike (audit C98).
        let Ok(mut vol) = AnyVolume::mount(&mut *card, start) else {
            return false;
        };
        rp_today::cardread::with(|scratch| {
            let part_len = rp_today::PACK_PART as u64;
            let mut done = 0usize;
            while done < out.len() {
                let at = off + done as u64;
                let part = at / part_len;
                if part >= 26 {
                    return false;
                }
                let name = [
                    stem[0],
                    stem[1],
                    stem[2],
                    stem[3],
                    stem[4],
                    b'A' + part as u8,
                    b'.',
                    b'P',
                    b'A',
                    b'K',
                ];
                let Ok(file) = core::str::from_utf8(&name) else {
                    return false;
                };
                let in_part = at % part_len;
                let n = (out.len() - done).min((part_len - in_part) as usize);
                let mut got = 0usize;
                let dst = &mut out[done..done + n];
                let ok = vol.read_range(file, in_part, n as u64, scratch, &mut |c| {
                    if let Some(o) = dst.get_mut(got..got + c.len()) {
                        o.copy_from_slice(c);
                    }
                    got += c.len();
                });
                if ok.is_err() || got != n {
                    return false;
                }
                done += n;
            }
            true
        })
    }

    /// Pack `n`'s table from the card (two reads: the header, then the
    /// table its count names), into `buf`.
    #[inline(never)]
    fn read_index(
        card: &mut Card,
        start: u32,
        n: u8,
        buf: &mut [u8],
    ) -> Option<rp_today::PackIndex> {
        let stem = [b'R', b'P', b'I', b'C', b'0' + n];
        let head = buf.get_mut(..12)?;
        if !read_span(card, start, stem, 0, head) {
            return None;
        }
        let len = rp_today::PackIndex::head_len(head)?;
        let all = buf.get_mut(..len)?;
        if !read_span(card, start, stem, 0, all) {
            return None;
        }
        rp_today::PackIndex::read(all)
    }

    /// The store's pictures made since it last held what the screens show:
    /// logged as one line when it does again.
    #[derive(Default)]
    struct Batch {
        made: u32,
        /// Of them, kept made on the card (R706): copied, not made.
        kept: u32,
        /// Wanted pictures not made (the pack lacks them, or no slot):
        /// said, not silent (R467).
        missing: u32,
        passes: u32,
        us: u32,
        worst: (u32, u32),
        card_failed: bool,
    }

    /// The default pack's file being read from the card a piece a pass.
    struct FileLoad {
        /// Bytes in so far, the part being read and where in it.
        got: usize,
        part: u8,
        off: u64,
        /// The time its reads took (us).
        read_us: u32,
        /// From the CF card (else the SD card).
        from_cf: bool,
    }
    /// The card's driver with an engine that may be absent: the shell
    /// drives it without DMA, Game Mode's kernel with the card's channel
    /// (`rp_kernel_os::CardHost`: the same type, so one copy of the
    /// driver in the image).
    type SdDisk = SdCard<rp_kernel_os::CardHost>;
    type CfDisk = rp_drv_cf::CfCard<Mmio, Mmio>;

    /// Either card behind one type (R788): every file system path the
    /// image runs on a card (FAT and exFAT, reading and writing) is built
    /// once for both, not once a card; the SD card's own calls (its
    /// identity for the kernel and the card log) reach inside.
    pub(crate) enum Card {
        Sd(SdDisk),
        Cf(CfDisk),
    }

    impl rp_hal_api::BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), rp_hal_api::BlockError> {
            match self {
                Self::Sd(c) => c.read_blocks(lba, buf),
                Self::Cf(c) => c.read_blocks(lba, buf),
            }
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), rp_hal_api::BlockError> {
            match self {
                Self::Sd(c) => c.write_blocks(lba, buf),
                Self::Cf(c) => c.write_blocks(lba, buf),
            }
        }
    }

    impl Card {
        /// The SD card's identity (`None`: the CF card).
        fn sd_identity(&self) -> Option<Identity> {
            match self {
                Self::Sd(c) => Some(c.identity()),
                Self::Cf(_) => None,
            }
        }
        /// The CF card's sectors (0: the SD card).
        fn cf_sectors(&self) -> u32 {
            match self {
                Self::Sd(_) => 0,
                Self::Cf(c) => c.sectors(),
            }
        }
    }

    /// The CF card, adopted as the loader left it when its card log is on
    /// (the loader attached it; no power or reset line is touched here:
    /// a card the loader didn't attach is left alone), and its first
    /// partition's start.
    #[inline(never)]
    fn take_cf_card() -> Option<(Card, u32)> {
        let sectors = rp_hal_x51v::cardsink::current()
            .map(|s| s.cf_sectors)
            .filter(|&n| n > 0)?;
        let (attr, common) = rp_hal_x51v::devices::take_cf()?;
        let mut cf = rp_drv_cf::CfCard::adopt(attr, common, sectors);
        // R788: a block of sectors a data request, if the card offers it
        // (plain commands stay valid for the loader's card log)
        let m = cf.take_multiple();
        let _ = writeln!(
            RunLog,
            "cf: {} sectors a data request{}",
            m.max(1),
            if m > 1 {
                " (MULTIPLE mode)"
            } else {
                " (the card offers no MULTIPLE mode)"
            }
        );
        let mut block = [0u8; BLOCK];
        rp_hal_api::BlockDevice::read_blocks(&mut cf, 0, &mut block).ok()?;
        let start = mbr_partitions(&block)
            .and_then(|p| p[0])
            .map_or(0, |p| p.start);
        Some((Card::Cf(cf), start))
    }

    /// R788: Game Mode's swap file found or made, on the CF card when one
    /// is in (the owner 2026-12-14: CF first; its own controller spreads
    /// the wear, and the SD card's song reads never wait on it), else the
    /// SD card; with the CF card's sectors (0: on SD). Logged either way.
    /// R788's one exception to CF first (the owner 2026-12-14): a CF card
    /// measured too slow to help, bringing the shell back in over a
    /// second, gives way to the SD card from the next game on, said once.
    static CF_SWAP_SLOW: rt::Global<bool> = rt::Global::new(false);

    /// After a game: the swap's way back judged (see [`CF_SWAP_SLOW`]).
    #[inline(never)]
    fn swap_judged(place: &mut Option<(rp_today::swapfile::Place, u32)>, c: &rp_kernel_os::Costs) {
        let back_us = u64::from(c.tier.back_ticks) * 1_000_000 / u64::from(rt::TICK_HZ);
        if place.is_some_and(|(_, cf)| cf != 0) && c.tier.frames > 0 && back_us > 1_000_000 {
            CF_SWAP_SLOW.with(|s| *s = true);
            *place = None;
            let _ = writeln!(
                RunLog,
                "game: the CF card brought the shell back in {} ms ({} KiB), over a second: the swap goes on the SD card from the next game",
                back_us / 1000,
                c.tier.frames * 4
            );
        }
    }

    #[inline(never)]
    fn open_swap(
        card: &mut Option<(Card, u32)>,
        cf: &mut Option<(Card, u32)>,
        zeros: &mut [u8],
    ) -> Option<(rp_today::swapfile::Place, u32)> {
        let cf_ok = !CF_SWAP_SLOW.with(|s| *s);
        if cf_ok && cf.is_none() {
            *cf = take_cf_card();
        }
        let t0 = rt::ticks();
        let (found, on) = match (cf.as_mut().filter(|_| cf_ok), card.as_mut()) {
            (Some((c, start)), _) => (
                rp_today::swapfile::open(&mut *c, *start, zeros).map(|p| (p, c.cf_sectors())),
                "CF",
            ),
            (None, Some((c, start))) => {
                rp_hal_x51v::cardsink::settle_sd();
                (
                    rp_today::swapfile::open(&mut *c, *start, zeros).map(|p| (p, 0)),
                    "SD",
                )
            }
            (None, None) => return None,
        };
        match found {
            Ok((p, sectors)) => {
                let _ = writeln!(
                    RunLog,
                    "game: Game Mode's swap file {} at block {} ({} MiB) on the {on} card in {} us",
                    if p.made { "made" } else { "found" },
                    p.lba,
                    p.blocks / 2048,
                    rt::ticks().wrapping_sub(t0) / 13 * 4
                );
                Some((p, sectors))
            }
            Err(e) => {
                let _ = writeln!(
                    RunLog,
                    "game: Game Mode's swap file on the {on} card: {e} (the shell stays in RAM)"
                );
                None
            }
        }
    }

    /// The SD card, taken over as the loader left it when its card log is
    /// on (no command sent: the log keeps writing through the same
    /// controller between the image's reads, `cardsink::settle` first),
    /// else started fresh; and its first partition's start.
    #[optimize(size)]
    fn take_card() -> Option<(Card, u32)> {
        let id = rp_hal_x51v::cardsink::current().map(|s| Identity {
            rca: s.sd.rca as u16,
            high_capacity: s.sd.flags & 1 != 0,
            wide: s.sd.flags & 2 != 0,
            blocks: s.sd.blocks,
        });
        // Taking the controller settles the card log and marks the card
        // taken (the PC re-reads it after the run).
        let mmc = rt::take_mmc()?;
        let mut card = match id {
            Some(id) if id.rca != 0 => SdCard::adopt(PxaMmc::with_dma(mmc, None), id),
            _ => SdCard::try_init(PxaMmc::with_dma(mmc, None)).ok()?,
        };
        let mut block = [0u8; BLOCK];
        card.read(0, &mut block).ok()?;
        let start = mbr_partitions(&block)
            .and_then(|p| p[0])
            .map_or(0, |p| p.start);
        Some((Card::Sd(card), start))
    }

    /// The music player's state (R761: off main's frame).
    static MUSIC_STATE: rt::Slot<Option<Music>> = rt::Slot::new();

    mod recorder;
    #[allow(clippy::wildcard_imports)]
    use recorder::*;
    mod pages;
    #[allow(clippy::wildcard_imports)]
    use pages::*;
    mod weather;
    #[allow(clippy::wildcard_imports)]
    use weather::*;
    mod pen;
    mod radios;
    #[allow(clippy::wildcard_imports)]
    use radios::*;
    mod player;
    #[allow(clippy::wildcard_imports)]
    use player::*;

    /// Wi-Fi's slot.
    static WIFI: rt::Slot<crate::oswifi::Wifi> = rt::Slot::new();

    /// A fault's address said as an offset into the slot holding it (the
    /// program's own layout: its file laid out from the slot's start).
    struct InSlot<'a>(u32, &'a [(&'static str, u32, u32); 2]);

    /// An app that faulted while opening: logged with where (R694, R714),
    /// one copy of the code for the three places that open one.
    #[inline(never)]
    fn opening_fault(slots: &[(&'static str, u32, u32); 2]) {
        let (kind, pc) = rt::guarded_fault();
        let _ = writeln!(
            RunLog,
            "app fault: opening took a {} at {pc:#010x}{}; not opened",
            kind.name(),
            InSlot(pc, slots)
        );
    }

    impl core::fmt::Display for InSlot<'_> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            for &(name, base, len) in self.1 {
                let off = self.0.wrapping_sub(base);
                if off < len {
                    // the apps' slots (M5a): which one, and where in it
                    let slot = rp_today::program::SLOT as u32;
                    if len > slot {
                        return write!(f, " ({name} {} + {:#x})", off / slot, off % slot);
                    }
                    return write!(f, " ({name} + {off:#x})");
                }
            }
            write!(f, " (no slot)")
        }
    }

    /// A battery reading in the card log (R707), a line a minute: the
    /// trail to fit the gauge's curve to and to read a drain by.
    #[inline(never)]
    /// The battery's temperature on the card (R741): every reading's, the
    /// chip's beside it (the check on the thermistor's conversion), and
    /// each change of what the heat asks.
    fn heat_log(r: &crate::osbatt::Reading, was: crate::osbatt::Heat, now: crate::osbatt::Heat) {
        let tenths = |t: i32| {
            let a = t.unsigned_abs();
            (if t < 0 { "-" } else { "" }, a / 10, a % 10)
        };
        match (crate::osbatt::deci_c(r.therm), r.chip) {
            (Some(t), Some(c)) => {
                let (ts, ti, tf) = tenths(t);
                let (cs, ci, cf) = tenths(c);
                let _ = writeln!(
                    RunLog,
                    "battery: {ts}{ti}.{tf} C (raw {}), the touch chip {cs}{ci}.{cf} C{}",
                    r.therm,
                    if now.deci_c.is_none() {
                        ": they disagree, not acted on"
                    } else {
                        ""
                    }
                );
            }
            (Some(t), None) => {
                let (ts, ti, tf) = tenths(t);
                let _ = writeln!(RunLog, "battery: {ts}{ti}.{tf} C (raw {})", r.therm);
            }
            (None, _) => {
                let _ = writeln!(RunLog, "battery: no thermistor reading (raw {})", r.therm);
            }
        }
        if now.cut != was.cut {
            let _ = writeln!(
                RunLog,
                "battery: {}",
                if now.cut {
                    "over 45 C, the charge rate cut"
                } else {
                    "under 44 C, the charge rate back"
                }
            );
        }
        if now.hot != was.hot {
            let _ = writeln!(
                RunLog,
                "battery: {}",
                if now.hot {
                    "over 63 C twice, the device rested"
                } else {
                    "under 60 C again"
                }
            );
            rp_hal_x51v::cardsink::flush();
        }
    }

    /// The charge rate's pin (R741, Dell's driver: GPIO68, the higher
    /// current, cleared above 45 C): only ever lowered while hot and put
    /// back as found after; never raised by RetroPane (Dell raises it for
    /// one battery type only, and which type the owner's pack is isn't
    /// confirmed), and never touched unless it is already an output.
    #[inline(never)]
    fn battery_rate(gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>, cut: bool, was: &mut Option<bool>) {
        const RATE: u8 = 68;
        let mut g = gpio.borrow_mut();
        if !g.is_output(RATE) {
            return;
        }
        match (cut, *was) {
            (true, None) => {
                *was = Some(g.read(RATE));
                g.write(RATE, false);
            }
            (false, Some(high)) => {
                g.write(RATE, high);
                *was = None;
            }
            _ => {}
        }
    }

    #[inline(never)]
    fn batt_log(r: crate::osbatt::Reading, fuel: &rp_drv_battmeter::fuel::Fuel, now_ms: u64) {
        let lv = fuel.level().unwrap_or(0);
        if r.docked() {
            let _ = writeln!(
                RunLog,
                "battery: {} mV (about {lv}%), on the dock's power, at {} s",
                r.mv,
                now_ms / 1000
            );
        } else {
            let (mohm, taught) = fuel.resistance();
            let _ = writeln!(
                RunLog,
                "battery: {} mV (about {lv}%), {} mA from the battery, {} mV at rest, {mohm} mohm ({taught} learned), at {} s",
                r.mv,
                r.ma,
                fuel.ocv(r.mv, r.ma),
                now_ms / 1000
            );
        }
    }

    /// The system changes waiting for a still moment and a free answer
    /// buffer (O3: a wallpaper read and shown, the desktop's program
    /// loaded, the record kept on the card).
    struct SysTodo {
        /// The wallpaper read again (picked, or dimmed or not at night).
        wall: bool,
        /// The card's picture `n` to make the wallpaper.
        own: Option<u16>,
        /// Classic's program to load.
        load_desk: bool,
        /// The record to write.
        save: bool,
        /// Where the record lies (`None`: no card at start).
        kept: Option<rp_today::syscard::Kept>,
        /// The wallpaper up is dimmed (night, and asked for).
        dimmed: bool,
        /// The desktop's arrangement as kept (given to Classic when it
        /// loads, written with every save).
        desk: rp_today::syscard::Desk,
    }

    /// The system's settings in the run log, as their kept record's
    /// numbers (`rp_app::system::System::encode`: version, desktop 0
    /// Modern 1 Classic, motion 0 full 1 calm 2 none, light 0 auto 1 light
    /// 2 dark, wallpaper kind 0 built-in 1 pack 2 own and its number, glass,
    /// dim at night): a derived `Debug` of each type was 3 KB of image.
    #[optimize(size)]
    fn log_system(what: &str, s: &rp_app::system::System) {
        let b = s.encode();
        let _ = writeln!(
            RunLog,
            "system: {what}: desktop {} motion {} light {} wallpaper {} {} glass {} dim {} light level {} shade {} dark {} light streaks {} contrast {} original {}",
            b[1],
            b[2],
            b[3],
            b[4],
            b[5],
            b[6],
            b[7],
            s.light_level,
            s.tints[0],
            s.tints[1],
            s.streaks,
            s.contrast,
            u8::from(s.original)
        );
    }

    /// A game's run in the run log (os-build.md O4b): how it ended, and
    /// what Game Mode cost (OS timer ticks shown as microseconds).
    #[optimize(size)]
    #[inline(never)]
    fn log_game(name: &str, o: &rp_kernel_os::Outcome, c: &rp_kernel_os::Costs) {
        use rp_kernel_os::Outcome;
        let us = |t: u32| t / 13 * 4;
        let _ = match *o {
            Outcome::Ended(r) => writeln!(
                RunLog,
                "game: {name} ended: report {:#x} {:#x} {:#x} {:#x}",
                r[0], r[1], r[2], r[3]
            ),
            Outcome::Fault { addr, pc } => {
                writeln!(
                    RunLog,
                    "game: {name} faulted at {addr:#010x} (pc {pc:#010x})"
                )
            }
            Outcome::Power => writeln!(RunLog, "game: {name} ended by Power held 3 s"),
            Outcome::Asked(r) => writeln!(
                RunLog,
                "game: {name} ended by Power held 3 s: it closed itself when asked, report {:#x} {:#x} {:#x} {:#x}",
                r[0], r[1], r[2], r[3]
            ),
            Outcome::Refused(why) => writeln!(RunLog, "game: {name} refused: {why}"),
        };
        let f = &c.frozen;
        let _ = writeln!(
            RunLog,
            "game: Game Mode out: the shell's {} pages frozen in {} us ({} zero, {} whole, {} store frames), thawed in {} us; the game ran {} us with {} frames free at its start, {} large-region sections; kernel stack margin {} words",
            f.pages,
            us(c.freeze_ticks),
            f.zero,
            f.whole,
            f.store_frames,
            us(c.thaw_ticks),
            us(c.game_ticks),
            c.free_at_start,
            c.sections,
            c.stack_free
        );
        let t = &c.tier;
        let _ = if t.frames > 0 {
            writeln!(
                RunLog,
                "game: full tier: {} store frames out to the card in {} runs in {} us, back in {} us ({} moved, {} runs read twice)",
                t.frames,
                t.runs,
                us(t.out_ticks),
                us(t.back_ticks),
                t.moved,
                t.retried
            )
        } else {
            writeln!(
                RunLog,
                "game: full tier not used: {}",
                t.why.unwrap_or("no swap file")
            )
        };
        if let Some(id) = c.card {
            let _ = writeln!(
                RunLog,
                "game: the card started again after the game: rca {:#06x}",
                id.rca
            );
        }
    }

    /// A wallpaper in the run log: `b` built-in, `p` and its number (a
    /// pack's), `o` the user's own.
    #[inline(never)]
    fn wall_tag(w: rp_app::system::Wallpaper) -> (char, u8) {
        match w {
            rp_app::system::Wallpaper::BuiltIn => ('b', 0),
            rp_app::system::Wallpaper::Pack(n) => ('p', n),
            rp_app::system::Wallpaper::Own => ('o', 0),
        }
    }

    /// How many of the card's wallpaper pack's files are there (`WPF00`,
    /// `WPF01`, ...: the first gap ends it; at most ten).
    #[optimize(size)]
    #[inline(never)]
    fn count_walls(card: &mut Card, start: u32) -> u8 {
        rp_hal_x51v::cardsink::settle_sd();
        let Ok(mut vol) = AnyVolume::mount(&mut *card, start) else {
            return 0;
        };
        let mut n = 0u8;
        while n < 10 {
            let name = [
                b'W',
                b'P',
                b'F',
                b'0',
                b'0' + n,
                b'A',
                b'.',
                b'P',
                b'A',
                b'K',
            ];
            let Ok(file) = core::str::from_utf8(&name) else {
                break;
            };
            match vol.extent(file) {
                Ok(_) | Err(rp_fat::Error::Fragmented) => n += 1,
                Err(_) => break,
            }
        }
        n
    }

    /// Wallpaper `w` into `wall` (the screen's planes, 4:2:0): the
    /// built-in unpacked from the image, a pack's read from the card into
    /// `buf` and unpacked, the user's own read as kept (already the
    /// screen's planes). On an error `wall` may hold part of it: the caller
    /// puts the built-in back.
    #[optimize(size)]
    fn wall_into(
        card: &mut Option<(Card, u32)>,
        w: rp_app::system::Wallpaper,
        buf: &mut [u8],
        wall: &mut [u8],
    ) -> Result<(), &'static str> {
        use rp_app::system::Wallpaper;
        match (w, card.as_mut()) {
            (Wallpaper::BuiltIn, _) => {
                rp_today::unpack_wallpaper(WALLPAPER_PACKED, wall).map_err(|_| "built-in damaged")
            }
            (_, None) => Err("no card"),
            (Wallpaper::Pack(n), Some((c, start))) => {
                let stem = [b'W', b'P', b'F', b'0', b'0' + n.min(9)];
                let len = read_pack(c, *start, stem, buf).ok_or("not on the card")?;
                rp_today::unpack_wallpaper(&buf[..len], wall).map_err(|_| "damaged")
            }
            (Wallpaper::Own, Some((c, start))) => {
                match read_pack(c, *start, rp_today::OWN_WALL, wall) {
                    Some(rp_today::WALLPAPER_BYTES) => Ok(()),
                    _ => Err("not on the card"),
                }
            }
        }
    }

    #[optimize(size)]
    /// Each game's own icon, from its files on the card, into the desktop
    /// icon pack just read into `buf[..n]` (`DKI` and its side: the owner,
    /// 2026-12-04, "use the one from the game file"; `rp_today::gameicon`).
    /// The file and the work room are `room` (the radar map's write
    /// scratch, idle while a pack is read: the pack's spare bytes shrank
    /// to 4 KB once the games had slots of their own); a game without its
    /// file keeps the generic icon.
    #[inline(never)]
    fn game_icons(
        card: &mut Card,
        start: u32,
        stem: [u8; 5],
        buf: &mut [u8],
        n: usize,
        room: &mut [u8],
    ) {
        let side = match stem {
            [b'D', b'K', b'I', a @ b'0'..=b'9', b @ b'0'..=b'9'] => {
                usize::from(a - b'0') * 10 + usize::from(b - b'0')
            }
            _ => return,
        };
        let Some(pack) = buf.get_mut(..n) else {
            return;
        };
        let (file, work) = room.split_at_mut(room.len() - (room.len() / 2).min(16 * 1024));
        let games = rp_today::program::GAMES;
        for (g, &slot) in games.iter().zip(&rp_app::system::GAME_ICONS) {
            let at = usize::from(slot) * side * side * 4;
            let Some(out) = pack.get_mut(at..at + side * side * 4) else {
                continue;
            };
            let Ok(mut vol) = AnyVolume::mount(&mut *card, start) else {
                return;
            };
            let read = rp_today::cardread::with(|scratch| {
                g.icon.iter().find_map(|path| {
                    let (mut len, mut over) = (0usize, false);
                    let r = vol.read_range(path, 0, u64::MAX, scratch, &mut |chunk| {
                        match file.get_mut(len..len + chunk.len()) {
                            Some(o) => o.copy_from_slice(chunk),
                            None => over = true,
                        }
                        len += chunk.len();
                    });
                    (r.is_ok() && !over && len > 0).then_some((*path, len))
                })
            });
            let shown = read
                .is_some_and(|(_, len)| rp_today::gameicon::icon(&file[..len], work, out, side));
            let _ = writeln!(
                RunLog,
                "card: {}'s icon at {side} px: {}",
                g.name,
                match (read, shown) {
                    (Some((path, _)), true) => path,
                    (Some(_), false) => "its file isn't a picture read, the generic one",
                    (None, _) => "no file of its own, the generic one",
                }
            );
        }
    }

    /// The card file `stem` from the card's root into `out`: its parts
    /// (`<stem>A.PAK`, `B`, ...: the loader takes files up to its image
    /// area's size, a pack is 1.2-1.6 MB) joined, up to the first missing
    /// or empty one; the length, or `None` (no card, no part, too big).
    /// Icon pack `n` is `RPIC<n>`.
    /// Nothing is logged while it reads (a log line would send the card
    /// log's sector mid-read).
    #[optimize(size)]
    /// A page made ready behind Today, or why not (never silent: kit
    /// os-0030's emulator check found all seven "not loaded" with no
    /// reason): `why` 1 no file read, 2 not relocated, 3 the app's shapes
    /// aren't the shell's (it needs rebuilding), else it gave no program.
    #[inline(never)]
    fn carousel_line(k: usize, held: bool, why: u8, us: u32) {
        let what = match (held, why) {
            (true, _) => "held",
            (false, 1) => "not loaded: no file read from the card",
            (false, 2) => "not loaded: the program wouldn't relocate",
            (false, 3) => "not loaded: the app's shapes aren't the shell's (rebuild it)",
            (false, _) => "not loaded: the app gave no program",
        };
        let _ = writeln!(
            RunLog,
            "carousel: card {k}'s page {what} behind Today in {us} us"
        );
    }

    /// Program (or pack) `stem`'s file read whole into `out`: its length
    /// (one reader with the read ahead on a press, `PackRead`).
    fn read_pack(card: &mut Card, start: u32, stem: [u8; 5], out: &mut [u8]) -> Option<usize> {
        rp_hal_x51v::cardsink::settle_sd();
        pack_len(
            rp_today::program::PackRead::new(stem).finish(card, start, out),
            stem,
            out.len(),
        )
    }

    /// A read's length, or why not; a file past its buffer is never silent
    /// (R414, 2026-11-25: Calendar grew past the program buffer and the
    /// shell said "no file on the card").
    #[inline(never)]
    fn pack_len(end: rp_today::program::PackEnd, stem: [u8; 5], room: usize) -> Option<usize> {
        match end {
            rp_today::program::PackEnd::Read(n) => Some(n),
            rp_today::program::PackEnd::Missing => None,
            rp_today::program::PackEnd::TooBig(at) => {
                let _ = writeln!(
                    RunLog,
                    "card: {} is {at} bytes, past its {room}-byte buffer",
                    core::str::from_utf8(&stem).unwrap_or("?"),
                );
                None
            }
        }
    }

    /// R779 M5: program `n` opened again from warm, if it can be; logged
    /// either way it goes.
    #[inline(never)]
    fn resume_warm(shell: &mut Shell, n: u8, name: &str) -> bool {
        if !shell.is_warm(n) {
            return false;
        }
        let t0 = rt::ticks();
        let intent = shell.peek_intent();
        match shell.take_warm(n, intent) {
            Some(g) => {
                shell.take_intent();
                shell.resume_program(n, g);
                let _ = writeln!(
                    RunLog,
                    "program: {name} back warm in {} us ({} kept)",
                    rt::ticks().wrapping_sub(t0) / 13 * 4,
                    shell.warm_count()
                );
                true
            }
            None => {
                let _ = writeln!(
                    RunLog,
                    "program: {name} was kept but opens fresh (intent {intent}, a new day, a picture lost or a fault)"
                );
                false
            }
        }
    }

    /// M3b: a press on what opens a program starts its file's read into
    /// its own slot (M5a; not when it's open, held behind Today or warm).
    #[inline(never)]
    fn press_ahead(
        shell: &Shell,
        pack: &mut Option<(usize, rp_today::program::PackRead)>,
        open_slot: Option<usize>,
        now_ms: u64,
    ) {
        let Some(n) = shell.press_opens() else {
            return;
        };
        let programs = rp_today::program::PROGRAMS;
        let ni = usize::from(n).min(programs.len() - 1);
        // its own slot (M5a): free unless that program is the one open,
        // held behind Today or kept warm (M5b: nothing to read then)
        if shell.is_warm(n)
            || (shell.program_open() && open_slot == Some(ni))
            || (shell.holds_behind() && ni == usize::from(rp_app::system::PAGES))
        {
            return;
        }
        let (name, stem) = programs[ni];
        if pack.as_ref().is_none_or(|(i, _)| *i != ni) {
            *pack = Some((ni, rp_today::program::PackRead::new(stem)));
            let _ = writeln!(
                RunLog,
                "program: {name} read ahead on the press at {now_ms} ms"
            );
        }
    }

    /// M3b: the press's read and its slot lent for a sleep, if the read is
    /// still going.
    #[inline(never)]
    fn pack_lend(
        pack: &mut Option<(usize, rp_today::program::PackRead)>,
        slots: &mut [&'static mut [u8]],
    ) -> Option<crate::storage::Ahead> {
        let (i, read) = pack.take_if(|(_, r)| r.end().is_none())?;
        Some(crate::storage::Ahead {
            buf: core::mem::take(slots.get_mut(i)?),
            read,
            slot: i,
        })
    }

    /// M3b: the slot and the read back from a sleep.
    #[inline(never)]
    fn pack_return(
        back: Option<crate::storage::Ahead>,
        pack: &mut Option<(usize, rp_today::program::PackRead)>,
        slots: &mut [&'static mut [u8]],
    ) {
        if let Some(a) = back
            && let Some(s) = slots.get_mut(a.slot)
        {
            *s = a.buf;
            *pack = Some((a.slot, a.read));
        }
    }

    /// Whether program `stem`'s first part is on the card (its first
    /// byte read: nothing kept).
    #[inline(never)]
    fn has_pack(card: &mut Card, start: u32, stem: [u8; 5]) -> bool {
        rp_hal_x51v::cardsink::settle_sd();
        let Ok(mut vol) = AnyVolume::mount(&mut *card, start) else {
            return false;
        };
        let name = [
            stem[0], stem[1], stem[2], stem[3], stem[4], b'A', b'.', b'P', b'A', b'K',
        ];
        let Ok(file) = core::str::from_utf8(&name) else {
            return false;
        };
        rp_today::cardread::with(|scratch| vol.read_range(file, 0, 1, scratch, &mut |_| {}).is_ok())
    }

    /// The largest answer kept (a `better_forecast` is ~30-60 KB).
    const NET_BUF: usize = 256 * 1024;
    /// The scratch a kept radar map's write searches the FAT with (R184
    /// step 3: up to 64 sectors a command).
    const MAP_SCRATCH: usize = 32 * 1024;

    /// The longest a question waits for the relay's answer (a search or
    /// a forecast through the PC is well under a second; a slow network
    /// several).
    const NET_TIMEOUT_MS: u64 = 20_000;

    /// How long the link is down before the open program hears there is
    /// none (`Shell::net_link`): past a port's blink (the PC's `load`
    /// opening it to read the log), well before anyone gives up on a
    /// "Finding..." page (R398).
    const LINK_GRACE_MS: u64 = 3_000;

    /// The relay link: the port, the question being sent (line and Save's
    /// record) and how much of it went, whether an answer is awaited and
    /// since when, the answer's header so far, its length and bytes in.
    struct Net {
        udc: Udc<Mmio>,
        out: [u8; 96 + rp_weather::store::LEN],
        out_n: usize,
        out_at: usize,
        waiting: bool,
        asked_ms: u64,
        header: [u8; 32],
        hn: usize,
        len: Option<usize>,
        got: usize,
        /// The tile being fetched: where it goes.
        tile: Option<(Option<u8>, u8, rp_weather::tiles::View)>,
        /// The default icon pack's piece being fetched (option C).
        pack: bool,
        /// A `PUT`'s body: its length and the bytes sent so far (the
        /// program writes it a piece at a time, `Shell::program_body`).
        stream: usize,
        streamed: usize,
        /// The question in flight is the link's ping (R406), answered
        /// here and never given to the shell.
        ping: bool,
        /// When the relay last answered anything (R406, `rp_today::link`).
        heard: rp_today::link::Heard,
        /// The PC's "back to the loader" line, looked for between answers.
        cmd: rp_today::link::Command,
        /// It came: acted on once the frame's input is read.
        home: bool,
    }

    impl Net {
        /// The relay heard recently, or a question sent while it was is
        /// still being answered (a slow web fetch keeps the link up).
        fn heard(&self, now_ms: u64) -> bool {
            self.heard.up(now_ms, self.waiting && !self.ping)
        }

        /// Ready for the next question.
        fn reset(&mut self) {
            self.out_n = 0;
            self.out_at = 0;
            self.waiting = false;
            self.hn = 0;
            self.len = None;
            self.got = 0;
            self.tile = None;
            self.pack = false;
            self.stream = 0;
            self.streamed = 0;
            self.ping = false;
        }
    }

    /// Start of the clock, in local minutes since 1970 (from the build).
    #[inline(never)]
    fn start_minutes() -> i64 {
        let utc: i64 = env!("RP_TODAY_UTC_MIN").parse().unwrap_or(0);
        let off: i64 = env!("RP_TODAY_OFFSET_MIN").parse().unwrap_or(0);
        utc + off
    }

    /// The year of local minutes from 1970 (the organiser's dates).
    fn year_at(minutes: i64) -> u16 {
        clock::civil(minutes.div_euclid(24 * 60)).0 as u16
    }

    /// Windows Mobile's virtual keys for the D-pad, Home and the program and
    /// Wireless buttons (docs/hw/keypad.md).
    #[inline(never)]
    fn key_of(vk: u8) -> Option<Key> {
        Some(match vk {
            0x26 => Key::Up,
            0x28 => Key::Down,
            0x25 => Key::Left,
            0x27 => Key::Right,
            0x0D => Key::Enter,
            0xC4 => Key::Home,
            // The program buttons (docs/hw/keypad.md: VK_APP1 Calendar,
            // VK_APP2 Contacts, VK_APP5 Record; Mail has no app yet).
            0xC1 => Key::Calendar,
            0xC2 => Key::Contacts,
            0xC5 => Key::Record,
            // VK_APP6: the Wireless button on the side (R696; Windows
            // Mobile's Button 6, Dell's "Wireless Power").
            0xC6 => Key::Wireless,
            _ => return None,
        })
    }

    // Built for size (ADR-0005 rule 8): the start-up (cold, once) and the
    // loop's glue around the shell's frames and the renderers (each in
    // its own crate, at its own level): 73 KB at opt-level 3, room for the
    // 3D-composed lists (R414) inside the image area.
    #[optimize(size)]
    fn main() -> ! {
        rt::init_mmu();
        // The image's start, for the start-to-screen time (the sheet's
        // target: under 0.5 s; P4's baseline).
        let t_image = rt::ticks();
        // The kernel under the shell (os-build.md O4a): its map live before
        // any device is taken (each handle carries its window's address).
        let booted = rp_kernel_os::boot();
        let Some((regs, vram)) = rp_image::take_mbx() else {
            crash(format_args!("no display"))
        };
        let mut d = Display::new(regs);
        let _ = d.adopt(MBX_VRAM_SIZE as usize);
        let before = Snapshot::take(d.regs());
        // The backlight (R235, R542): its found light is 100% of the light
        // look's level; a channel never lit (the emulator) is left alone.
        let mut pwm0 = rt::take_pwm0();
        // R105: the state the picture is shown through, for the owner's
        // look check against the decided one (display-calibration.md,
        // 2026-10-22: the S-curve 1.75, saturation 1.2x): the build's
        // look, the display's gamma switch and table, the backlight.
        {
            use rp_drv_mbx_display::reg;
            use rp_hal_api::RegisterBus as _;
            let r = d.regs();
            let gsctrl = r.read32(reg::GSCTRL);
            let mut gam = [0u32; 17];
            for (k, g) in gam.iter_mut().enumerate() {
                *g = r.read32(reg::GFXGAM0 + 4 * k);
            }
            let pwm = pwm0
                .as_mut()
                .map(|p| (p.read32(0), p.read32(4), p.read32(8)));
            let _ = writeln!(
                RunLog,
                "look: {} (curve 1.75, saturation {}/{}); GSCTRL {gsctrl:08X}, gamma table {}; GFXGAM {}; backlight PWM0 (CR, DCR, PCR) {pwm:X?}",
                if rp_draw::look::ON {
                    "the default picture"
                } else {
                    "Original (RP_PICTURE_ORIGINAL)"
                },
                rp_draw::look::SAT_NUM,
                rp_draw::look::SAT_DEN,
                if gsctrl & 1 << 26 != 0 { "on" } else { "off" },
                Hex(&gam),
            );
        }

        // ADR-0023: the 2D engine draws; no CPU layer in SDRAM.
        let Some(two_d) = TWO_D.put_in(|m| {
            Mbx2dRenderer::new_in(
                m,
                d.into_inner(),
                {
                    let stage = upload_stage(vram);
                    Vram::new(VramCpu(vram), stage)
                },
                Layout::X51V,
                rt::ticks,
                TICKS_MS,
            )
        }) else {
            crash(format_args!("started twice"))
        };
        let Some(wall) = WALL.put_with(WallScratch::new) else {
            crash(format_args!("started twice"))
        };
        // The wallpaper's load split by part (backlog rank 1): the OS
        // timer's ticks, 3.25 MHz.
        wall.set_clock(rt::ticks);
        // The RAM pool (SDRAM outside the image area, unused by this image
        // otherwise): the weather pictures, then the wallpaper's planes.
        let booted = match booted {
            Ok(b) => b,
            Err(e) => crash(format_args!("the kernel's map: {e}")),
        };
        // The shell's RAM: lent by the kernel from the OS's RAM; the part
        // not carved below goes back as the kernel's frames (a game's).
        let Some(pool) = rp_kernel_os::lend_shell() else {
            crash(format_args!("no RAM from the kernel"))
        };
        let pool_words = pool.len();
        let (pics_px, rest) = pool.split_at_mut(rp_draw::pics::Pics::words(&PIC_CLASSES));
        let (wall_words, rest) = rest.split_at_mut(rp_today::WALLPAPER_BYTES.div_ceil(4));
        let (radar_px, rest) = rest.split_at_mut(rp_today::RADAR_WORDS);
        let (dial_px, rest) = rest.split_at_mut(rp_shell::station::DIAL_WORDS);
        // The user's own wallpaper's decode (O3b, 1.2 MB): its sums, used
        // only while a picture is made the wallpaper (zeros the rest of the
        // time, which Game Mode's compression keeps for nothing).
        let (own_acc, rest) = rest.split_at_mut(rp_today::ownwall::ACC_WORDS);
        let (map_words, rest) = rest.split_at_mut(rp_weather::maplayers::BYTES.div_ceil(4));
        // The plane path's page drawing: the CPU's layer (ARGB8888) and the
        // picture it is flushed into (ARGB4444), the tallest page's size.
        let (layer_px, rest) = rest.split_at_mut(W * PIC_ROWS);
        let (plane_words, rest) = rest.split_at_mut(W * PIC_ROWS);
        // The openings' trace, in the RAM pool (not the image's RAM budget).
        let (trace_words, rest) = rest.split_at_mut(TRACE * 10);
        // The relay's answer (the dock's dev relay).
        let (net_words, rest) = rest.split_at_mut(NET_BUF / 4);
        // The 3D compose of the apps' moving lists (R414): its strip, the
        // rows ring's keys and classes, ~50 KB.
        let (compose_words, rest) = rest.split_at_mut(rp_graphics::compose::WORDS);
        // The reminder's sound: the ring its samples go out through (DMA).
        let (ring_words, rest) = rest.split_at_mut(CHIME_RING / 4);
        // The song cache (R779 M1b), 256 KB: in the pool, not the image's.
        let (song_words, rest) = rest.split_at_mut(SONG_CACHE / 4);
        // The sound thread's stack (R779 M1b-2), 32 KB: in the pool,
        // frozen with the shell while a game runs (the thread parked).
        let (sound_stack, rest) = rest.split_at_mut(SOUND_STACK_WORDS);
        let (storage_stack, rest) = rest.split_at_mut(STORAGE_STACK_WORDS);
        let (pen_stack, rest) = rest.split_at_mut(pen::STACK_WORDS);
        // The shell's last two draw lists' keys (R191: a picture or an
        // answer draws only where the list changed), 8 KB.
        let (shown_words, rest) = rest.split_at_mut(rp_shell::SHOWN_WORDS);
        // Today's list as it is left (the owner's ruling of 2026-11-12 on
        // R191: the return starts from Today's kept picture), 4 KB.
        let (today_words, rest) = rest.split_at_mut(rp_shell::LIST_WORDS);
        // The pictures (option C): the default pack's file, a card pack's
        // picture stream read in, the radar map's file, the filter's rows.
        // Every card read's scratch, on a cache line so its reads go by
        // DMA, 64 sectors a command (R153 step 1, rp_today::cardread).
        let (read_words, rest) = rest.split_at_mut(rp_today::cardread::WORDS);
        rp_today::cardread::give(read_words);
        let (def_words, rest) = rest.split_at_mut(DEF_FILE / 4);
        let def_file: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(def_words);
        let (stream_words, rest) = rest.split_at_mut(STREAM_BUF / 4);
        let stream_buf: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(stream_words);
        let (snap_words, rest) = rest.split_at_mut(SNAP_BUF / 4);
        let snap_file: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(snap_words);
        let (big_px, rest) = rest.split_at_mut(rp_today::BIG_WORDS);
        let (shrink_words, rest) = rest.split_at_mut(rp_today::Maker::shrink_words());
        let shrink_px: &'static mut [i32] = rp_hal_mem::words_as_i32_mut(shrink_words);
        // The real radar (R184 step 2, way C): the map's view, the rain
        // frame being composed, and the relay's frames kept (RPRN, ~11 KB
        // each; eight 32-bit frames took 7.1 MB, and the PNG reader's
        // scratch 0.8 MB more, gone with the PNGs).
        let view_px = rp_weather::tiles::VIEW_W * rp_weather::tiles::VIEW_H;
        let (radar_view_map, rest) = rest.split_at_mut(view_px);
        let (rain_view, rest) = rest.split_at_mut(view_px);
        let (rain_words, rest) = rest.split_at_mut(RAIN_STORE / 4);
        let mut rain_store = rp_today::rain::Store::new(rp_hal_mem::words_as_bytes_mut(rain_words));
        // The place's radar map as a file (R184 step 3): its header and the
        // relay's bytes, read from the card or kept from the dock to write
        // there; and the write's scratch (rp-fat searches the FAT for free
        // clusters in runs: a sector at a time took 3.7 s once, docs/hw/sd.md).
        let (map_file_words, rest) =
            rest.split_at_mut((rp_weather::mapcard::HEAD + rp_weather::mapcard::MAX + 512) / 4);
        let map_file: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(map_file_words);
        let (map_scratch_words, rest) = rest.split_at_mut(MAP_SCRATCH / 4);
        let map_scratch: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(map_scratch_words);
        // The organiser (Calendar, Contacts, Tasks, Notes): its store's
        // records and the apps' tables (rp_shell::apps::MEMORY, 284 KB),
        // and the piece its load reads from the card (32 KB).
        let (apps_words, rest) = rest.split_at_mut(rp_shell::apps::MEMORY.div_ceil(4));
        let (org_words, rest) = rest.split_at_mut(rp_today::organiser::BUF / 4);
        let org_buf: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(org_words);
        // The app programs (rp_today::program): a slot each (R779 M5a),
        // the program read into it and laid out there, so one left stays
        // as it was (warm) while others open, and a press reads ahead into
        // its own slot whatever else is open. Nine of 320 KiB: 2.8 MiB of
        // the pool's ~34 MiB unused (Game Mode compresses what's in them;
        // an empty one is zeros, kept for nothing).
        let (slot_words, rest) =
            rest.split_at_mut(rp_today::program::SLOT / 4 * rp_today::program::PROGRAMS.len());
        let apps_at = (slot_words.as_ptr() as u32, (slot_words.len() * 4) as u32);
        let mut slot_parts =
            rp_hal_mem::words_as_bytes_mut(slot_words).chunks_exact_mut(rp_today::program::SLOT);
        let mut prog_slots: [&'static mut [u8]; rp_today::program::PROGRAMS.len()] =
            core::array::from_fn(|_| slot_parts.next().unwrap_or_default());
        // R779 M3b: the file of the program a press will open (its number
        // and the read), read into its slot in the storage worker's time
        // while the stylus is down (valid while nothing else has used that
        // slot since).
        let mut pack_ahead: Option<(usize, rp_today::program::PackRead)> = None;
        // Whose slot the open program runs in (M5a; it's open while the
        // shell says a program is).
        let mut open_slot: Option<usize> = None;
        // The desktop's program (O3-2: Classic), resident beside the open
        // app's: an app opened over it never unloads it.
        let (desk_words, rest) = rest.split_at_mut(rp_today::program::SLOT / 4);
        let desk_slot: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(desk_words);
        // Where each slot starts, so a fault names its offset in the
        // program's own file (R714: "a DataAbort at 0xa9b6bd5c" alone can't
        // be found in Calendar's code).
        let slots = [
            ("app slot", apps_at.0, apps_at.1),
            (
                "the desktop's slot",
                desk_slot.as_ptr() as u32,
                desk_slot.len() as u32,
            ),
        ];
        let (file_words, rest) = rest.split_at_mut(rp_today::program::GAME_FILE / 4);
        let game_file: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(file_words);
        let (scratch_words, rest) = rest.split_at_mut(rp_today::program::SCRATCH / 4);
        let prog_scratch: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(scratch_words);
        // The card's answers kept (R541): 512 KiB of the pool, a page's icon
        // pack, its folders' lists and pictures, answered again at once.
        let (cache_words, rest) = rest.split_at_mut(ASK_CACHE / 4);
        let mut ask_cache =
            rp_today::askcache::AskCache::new(rp_hal_mem::words_as_bytes_mut(cache_words));
        // The screen recorder (R554): its working room and its ring (~290
        // KB), made once; untouched while nothing is recorded.
        let (rec_words, rest) = rest.split_at_mut(rp_today::rec::WORDS);
        let Some((rec_room, rec_ring)) = rp_today::rec::carve(rec_words) else {
            crash(format_args!("the recorder's room"))
        };
        let Some(rec) = rp_capture::Recorder::idle(rec_room) else {
            crash(format_args!("the recorder's room"))
        };
        // In its slot, not main's frame (the stack rule: ~1 KB).
        let Some(recording) = RECORDING.put_with(|| Recording {
            rec,
            ring: rp_today::rec::Ring::new(rec_ring, 0),
            live: None,
            saved: None,
            ahead: rp_today::rec::Ahead::new(),
        }) else {
            crash(format_args!("the recorder's slot"))
        };
        let mut kept = KeptMap {
            key: None,
            len: 0,
            crc: 0,
            ram: None,
            step: MapStep::Idle,
            asked_ms: 0,
            read_us: 0,
            unpack_us: 0,
            write: (0, 0, 0),
        };
        // Weather's RAM (the sheet's target: under 8 MB): every part of the
        // pool this image takes, and the pictures' share (option C).
        let pictures = rp_draw::pics::Pics::words(&PIC_CLASSES) * 4
            + DEF_FILE
            + STREAM_BUF
            + rp_today::BIG_WORDS * 4
            + rp_today::Maker::shrink_words() * 4;
        let _ = writeln!(
            RunLog,
            "ram: the image's parts of the RAM pool {} bytes of {} (the pictures {pictures}: store {}, default pack {DEF_FILE}, card stream {STREAM_BUF}, decode scratch {})",
            (pool_words - rest.len()) * 4,
            pool_words * 4,
            rp_draw::pics::Pics::words(&PIC_CLASSES) * 4,
            (rp_today::BIG_WORDS + rp_today::Maker::shrink_words()) * 4,
        );
        match rp_kernel_os::give_back(rest) {
            Ok(kept) => {
                let (free, order) = rp_kernel_os::free_frames();
                let _ = writeln!(
                    RunLog,
                    "kernel: map live (first-level table at {:#010x}{}), the shell keeps {kept} pages, {free} frames free (largest block 2^{} pages)",
                    booted.l1,
                    if booted.l1_in_sram {
                        ", on-chip SRAM"
                    } else {
                        ""
                    },
                    order.unwrap_or(0),
                );
            }
            Err(e) => crash(format_args!("the shell's RAM back to the kernel: {e}")),
        }
        let net_buf = rp_hal_mem::words_as_bytes_mut(net_words);
        let plane_bytes = rp_hal_mem::words_as_bytes_mut(plane_words);
        let wall_bytes =
            &mut rp_hal_mem::words_as_bytes_mut(wall_words)[..rp_today::WALLPAPER_BYTES];
        let map_layers: &'static mut [u8] =
            &mut rp_hal_mem::words_as_bytes_mut(map_words)[..rp_weather::maplayers::BYTES];
        let t0 = rt::ticks();
        if let Err(e) = rp_today::unpack_wallpaper(WALLPAPER_PACKED, wall_bytes) {
            crash(format_args!("wallpaper unpacking: {e:?}"))
        }
        let unpacked_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        // Rewritten when the user picks another (O3b), between frames.
        let wallpaper: &'static mut [u8] = wall_bytes;
        // The radar's base map as layers (R184, rp_weather::maplayers): the
        // place's, drawn by the dock's relay; coloured into the view in the
        // look the app's appearance names, again only when the look or the
        // layers change. Never another place's map (the owner, run
        // today-0055: "it starts out over seattle"): until the place's is
        // in, the radar shows the wallpaper and "Radar loading".
        let mut layers_of: Option<MapOf> = None;
        let mut coloured: Option<(MapOf, rp_weather::maplayers::Look)> = None;
        // The rain frames composed (R184 step 2) are kept with their PNGs in
        // `rain_store` (off the stack); the frame the wallpaper's bands
        // show and its rain's columns; the band slots; the frame whose
        // tiles are coming in.
        let mut banded: Option<usize> = None;
        let mut band_pool = Bands::new();
        let mut bands_tried = false;
        // The frame being composed, a step a pass; whether the background
        // composing waits for room; the pages whose pictures Radar holds.
        let mut radar_job: Option<Job> = None;
        // The living sky's last logged state, when, and its counts then;
        // the gap to its next counts line and the pace of the last
        // (rp_today::logpace: doubling while the pace holds).
        #[allow(clippy::type_complexity)]
        let mut sky_logged: Option<(
            (bool, &'static str, u8, bool, u8, u8),
            u64,
            u32,
            u32,
        )> = None;
        let mut sky_log_gap = rp_today::logpace::FIRST_MS;
        let mut sky_log_pace = 0u32;
        let mut no_band_room = false;
        let mut pages_lent = 0u8;
        // R779 M3: a page made again ahead while still, one band a pass
        // (its index, when begun): a whole page held the loop 200-290 ms
        // on the X51v (os-0030), a band ~35 ms.
        // and the look it began in: bands drawn across a look switch make a
        // page of both looks, never labeled as either (R185's class).
        let mut page_job: Option<(PageJob, usize, u32, bool)> = None;
        // A moving app list refused for room (R559): the refusals seen and
        // the rounds of the pages' pictures lent to it while this app is
        // open (Hourly, then Now and 10 Day).
        let mut list_room_seen = 0u32;
        let mut list_rounds = 0u8;
        let mut spans_shown = [None; rp_today::rain::BANDS];
        let mut filling: Option<usize> = None;
        let mut scratch = RainScratch { view: rain_view };
        let _ = writeln!(
            RunLog,
            "wallpaper unpacked: {} -> {} bytes in {unpacked_us} us",
            WALLPAPER_PACKED.len(),
            wallpaper.len()
        );
        let t0 = rt::ticks();
        let wall_split = rp_today::show_gpu(two_d, wallpaper, rt::delay_us, wall);
        let shown_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        // The 16-bit comparison's fact: how the engine widens a 16-bit
        // source into 32 bits (in the pool, which this 2D-only image leaves
        // unused).
        match rp_today::probe_widen(two_d, POOL.at as usize) {
            Some(w) => {
                let _ = writeln!(
                    RunLog,
                    "probe: the engine widens RGB565 to 32 bpp: by repeating the top bits {}, by zeros {}, either {}, neither {} (first: {:?})",
                    w.replicated, w.zero_filled, w.either, w.other, w.first_other
                );
            }
            None => {
                let _ = writeln!(RunLog, "probe: the engine didn't finish the 16-bit copy");
            }
        }
        // The graphics service (ADR-0030) owns the engines from here; the
        // 3D state is lent for the apps' moving lists (R414: the 3D core
        // composes a list's window from its rows ring and the backdrop).
        let three_d = if LIST_3D {
            let Some(t) = THREE_D.put_in(ThreeD::new_in) else {
                crash(format_args!("started twice"))
            };
            Some(t)
        } else {
            None
        };
        let Some(gfx) = GFX.put_with(|| Graphics::new(two_d, Pool::new(POOL), three_d)) else {
            crash(format_args!("started twice"))
        };
        if LIST_3D && !gfx.lend_rows(compose_words) {
            crash(format_args!("the 3D compose's RAM"))
        }
        let mut gclock = TickClock {
            last: rt::ticks(),
            us: 0,
            rest: 0,
        };
        let _ = writeln!(
            RunLog,
            "gpu: wallpaper ({WALL_NAME}) converted to 32 bpp and shown in {shown_us} us"
        );
        wall_split_line(wall_split);
        // The comparison's frame after a depth switch: its time is logged.
        let mut compare_frame = false;
        // The 3D compose's line's pace (`logpace::Compose`).
        let mut compose_seen = rp_today::logpace::Compose::default();
        // R471's check of the 3D-composed lists on the X51v: the composed
        // frames seen, checks made, tiles read and found wrong, lines logged.
        let mut check_seen = 0u32;
        let (mut checks, mut check_tiles, mut check_wrong, mut check_lines) =
            (0u32, 0u32, 0u32, 0u32);
        // The pictures unpacked once into the RAM pool (SDRAM outside the
        // image area, unused by this image): R129, the lean rule.
        let Some(pics) = PICS.put_in(|m| rp_draw::pics::Pics::new_in(m, pics_px, &PIC_CLASSES))
        else {
            crash(format_args!("started twice"))
        };
        let pics: &'static rp_draw::pics::Pics<'static> = pics;
        // The shell's slots and the app programs' apart (neither takes the
        // other's).
        pics.wall(&PIC_CLASSES[..rp_today::SHELL_PIC_CLASSES]);
        gfx.two_d().set_pics(pics);
        let mut keeper = rp_today::Keeper::new();
        let Some(maker) = MAKER
            .put_with(|| rp_today::Maker::new(big_px, shrink_px).timed(|| rt::ticks() / 13 * 4))
        else {
            crash(format_args!("started twice"))
        };
        // The default pack's file: being read, read (its table), or none.
        let mut def_load: Option<FileLoad> = None;
        let mut def_index: Option<rp_today::PackIndex> = None;
        let mut def_failed = false;
        // The same file from the PC through the dock's relay when no card
        // has it: the bytes in so far, and whether the relay can't give it.
        let mut relay_got: Option<usize> = None;
        let mut relay_failed = false;
        // The pack chosen other than the default, and its table.
        let mut chosen: Option<(u8, rp_today::PackIndex)> = None;
        // Today's pictures kept made (R706): read once at start; the key
        // they were made under (`None`: none usable), the file's length in
        // `snap_file`, its write a piece a pass, and the look they're made
        // in (the contrast dial's step, Original).
        let mut snap_tried = false;
        let mut snap_key: Option<rp_today::snap::Key> = None;
        let mut snap_len = 0usize;
        let mut snap_step = SnapStep::Idle;
        let mut look_key = (rp_draw::look::DEFAULT_STEP, false);
        let mut icons = rp_shell::Icons::NONE;
        let t0 = rt::ticks();
        if let Some(imgs) = RADAR_IMGS.put_with(|| [rp_today::NO_IMAGE; 3]) {
            icons.radar = rp_today::radar_into(radar_px, imgs);
        }
        let _ = writeln!(
            RunLog,
            "radar cells drawn in {} us",
            rt::ticks().wrapping_sub(t0) / 13 * 4
        );
        let t0 = rt::ticks();
        let dials =
            match DIAL_IMGS.put_with(|| [rp_today::NO_IMAGE; rp_shell::station::DIALS.len()]) {
                Some(imgs) => rp_today::dials_into(dial_px, imgs),
                None => rp_shell::station::Dials::NONE,
            };
        let _ = writeln!(
            RunLog,
            "station dials painted in {} us",
            rt::ticks().wrapping_sub(t0) / 13 * 4
        );
        let mut pack_shown = 0u8;

        let Some(cf) = CF.put_with(|| None) else {
            crash(format_args!("started twice"))
        };
        let (Some(shell), Some(frame)) = (
            SHELL.put_in(|m| Shell::new_in(m, rp_today::shell_fonts(), icons, true)),
            FRAME.put_in(Frame::new_in),
        ) else {
            crash(format_args!("started twice"))
        };
        shell.set_dials(dials);
        shell.keep_lists(shown_words);
        shell.give_apps(rp_hal_mem::words_as_bytes_mut(apps_words));
        // The organiser's entries open the app programs on the card.
        shell.give_pics(pics);
        shell.use_programs(true);
        shell.use_recorder(true);
        // Every call into an app's code guarded (R694): a fault in an app
        // closes the app, not the OS.
        shell.set_guard(rt::guarded);
        let t0 = rt::ticks();
        let glass = GLASS_ARTS
            .put_in(rp_shell::glass::Grid::new_in)
            .map(rp_shell::glass::make);
        shell.give_glass(glass);
        let _ = writeln!(
            RunLog,
            "glass: {} settings' art made in {} us",
            if glass.is_some() {
                rp_shell::glass::GRID
            } else {
                1
            },
            rt::ticks().wrapping_sub(t0) / 13 * 4
        );
        // The Weather settings `cargo xtask load` put on the card (the
        // relay's record): the chosen icon pack and place known before the
        // first picture is made (the relay answers ~15 s in).
        // The PC's time at the load, from the card (R182).
        let card_min: Option<i64>;
        let Some(mut card) = CARD.put_with(|| None) else {
            crash(format_args!("started twice"))
        };
        let mut card_tried = true;
        // R779 M1b-2's emulator check: its step and when the song began
        let mut sound_step = (0u8, 0u32);
        // R738: the radio light's state last set (none yet: set at start)
        let mut radio_light = 0xFFu8;
        *card = take_card();
        let t0 = rt::ticks();
        // The PC's time at the load (R182), carried forward by the
        // real-time clock when the OS started from the card with no PC
        // (os-build.md O2, docs/hw/rtc.md), else the build's.
        let mut tf = [0u8; clock::LEN];
        let tf_n = card
            .as_mut()
            .and_then(|(c, start)| read_pack(c, *start, *b"RPTIM", stream_buf))
            .map(|n| {
                let n = n.min(clock::LEN);
                tf[..n].copy_from_slice(&stream_buf[..n]);
                n
            });
        let mut kept_anchor = [0u8; clock::ANCHOR_LEN];
        let anchor_n = card
            .as_mut()
            .and_then(|(c, start)| read_pack(c, *start, *b"RPCLK", stream_buf))
            .map(|n| {
                let n = n.min(clock::ANCHOR_LEN);
                kept_anchor[..n].copy_from_slice(&stream_buf[..n]);
                n
            });
        let rtc_now = rp_hal_pxa27x::rtc::seconds();
        let (time_file, how, fresh) = clock::resolve(
            tf_n.map(|n| &tf[..n]),
            anchor_n.map(|n| &kept_anchor[..n]),
            rtc_now,
        );
        if let (Some(a), Some((c, start))) = (fresh, card.as_mut()) {
            // A PC load's time: kept with the count, for a later start
            // from the card.
            rp_hal_x51v::cardsink::settle_sd();
            let kept = AnyVolume::mount(&mut *c, *start)
                .ok()
                .is_some_and(|mut vol| {
                    rp_today::cardread::with(|scratch| vol.put("RPCLKA.PAK", &a, scratch).is_ok())
                });
            let _ = writeln!(
                RunLog,
                "clock: the PC's time kept with the real-time clock at {rtc_now} ({})",
                if kept { "on the card" } else { "not written" }
            );
        }
        let carried = match how {
            clock::How::Carried(s) => i64::from(s / 60),
            _ => 0,
        };
        card_min = time_file
            .as_ref()
            .and_then(|f| clock::from_card(f))
            .map(|m| m + carried);
        match how {
            clock::How::Carried(s) => {
                let _ = writeln!(
                    RunLog,
                    "clock: started from the card, the PC's last time carried {s} s by the real-time clock ({rtc_now})"
                );
            }
            clock::How::Stale => {
                let _ = writeln!(
                    RunLog,
                    "clock: the real-time clock's count ({rtc_now}) can't carry the PC's last time: it is stale"
                );
            }
            clock::How::Pc | clock::How::None => {}
        }
        // The zone's offset, for times kept in UTC (an online calendar's).
        let utc_offset = time_file.as_ref().and_then(|f| clock::offset_of(f));
        if let Some(off) = utc_offset {
            shell.set_utc_offset(off);
        }
        // The PC's clock in UTC, for the kept forecast's age (R155): only
        // the PC's, never the build's.
        if let (Some(m), Some(off)) = (card_min, utc_offset) {
            shell.set_clock_utc((m - i64::from(off)) * 60);
        }
        match card_min {
            Some(m) => {
                let t = clock::time_at(m);
                shell.set_year(year_at(m));
                shell.set_time(t);
                // The date and time set, to check against the PC's (R182).
                const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
                let _ = writeln!(
                    RunLog,
                    "clock: {}, set to {} {}/{} {:02}:{:02} (local)",
                    if carried > 0 {
                        "carried by the real-time clock"
                    } else {
                        "the PC's time at the load"
                    },
                    DAYS[usize::from(t.weekday % 7)],
                    t.month,
                    t.day,
                    t.hour,
                    t.minute
                );
            }
            None => {
                shell.set_year(year_at(start_minutes()));
                let _ = writeln!(
                    RunLog,
                    "clock: the build's time (no time file on the card: R182)"
                );
            }
        }
        // The organiser's two files on the card (docs/design/pim-store.md):
        // found where they lie, or made on a card's first run (2 MiB of
        // zeros, once ever; the image checks in around it). The store's
        // load starts here and goes on a piece a pass in the loop. With no
        // card, or no room on it, the apps keep their records in RAM for
        // the run, and the log says nothing is saved.
        rt::check_in();
        let org_t0 = rt::ticks();
        keep_claims(card, "at the start");
        let org: Option<rp_today::organiser::Files> = match card.as_mut().map(|(c, start)| {
            rp_hal_x51v::cardsink::settle_sd();
            rp_today::organiser::find(&mut *c, *start, map_scratch).map(|(files, made)| {
                let picked = shell
                    .pim()
                    .and_then(|s| rp_today::organiser::begin(&mut *c, &files, s));
                (files, made, picked)
            })
        }) {
            Some(Ok((files, made, picked))) => {
                let _ = writeln!(
                    RunLog,
                    "organiser: its files on the card at sectors {} and {} ({made} made) in {} us; {}",
                    files.lba[0],
                    files.lba[1],
                    rt::ticks().wrapping_sub(org_t0) / 13 * 4,
                    match picked {
                        Some((0, _)) => "loading from slot A",
                        Some(_) => "loading from slot B",
                        None => "a new store",
                    }
                );
                Some(files)
            }
            got => {
                if let Some(s) = shell.pim() {
                    s.load_start(None);
                }
                shell.pim_loaded();
                let _ = writeln!(
                    RunLog,
                    "organiser: records kept in RAM only this run ({})",
                    match got {
                        Some(Err(e)) => e,
                        _ => "no SD card",
                    }
                );
                None
            }
        };
        rt::check_in();
        // The store's card work: sectors read by the load and its time,
        // sectors saved and the slowest save, and whether a stall was
        // logged.
        let mut org_load = (0usize, 0u32);
        let mut org_saved = (0u32, 0u32);
        let mut org_stall_logged = false;
        match card
            .as_mut()
            .and_then(|(c, start)| read_pack(c, *start, *b"RPSET", stream_buf))
        {
            Some(n) => {
                shell.settings_from_card(&stream_buf[..n]);
                let _ = writeln!(
                    RunLog,
                    "settings: read from the card ({n} bytes) in {} us: icon pack {}",
                    rt::ticks().wrapping_sub(t0) / 13 * 4,
                    shell.icon_pack()
                );
            }
            None => {
                let _ = writeln!(
                    RunLog,
                    "settings: none on the card (the relay's at its answer)"
                );
            }
        }
        // The system's settings (O3-4): the card's wallpaper pack counted,
        // the kept record read (a new card: the defaults), the wallpaper
        // picked shown before the first frame, Classic loaded in the loop.
        let walls = card.as_mut().map_or(0, |(c, start)| count_walls(c, *start));
        // The wallpaper's name for the renderer (rp_today::WALL_BASE at
        // start, one up each change).
        let mut wall_id = rp_today::WALL_BASE;
        // Game Mode's swap file (the full tier, os-build.md O4c-6c): found
        // or made at the first game, kept for the rest.
        // (and the CF card's sectors when it's on CF, R788; 0: SD)
        let mut swap_place: Option<(rp_today::swapfile::Place, u32)> = None;
        let mut sys = SysTodo {
            wall: false,
            own: None,
            load_desk: false,
            save: false,
            kept: None,
            dimmed: false,
            desk: rp_today::syscard::Desk::NONE,
        };
        let mut system = rp_app::system::System {
            wallpapers: walls,
            ..rp_app::system::System::DEFAULT
        };
        if let Some((c, start)) = card.as_mut() {
            rp_hal_x51v::cardsink::settle_sd();
            match rp_today::syscard::open(
                &mut *c,
                *start,
                &mut map_scratch[..rp_today::cardfiles::SCRATCH],
                walls,
            ) {
                Ok((k, s)) => {
                    sys.kept = Some(k);
                    if let Some((s, desk)) = s {
                        system = s;
                        sys.desk = desk;
                    }
                }
                Err(e) => {
                    let _ = writeln!(RunLog, "system: the settings' file: {e}");
                }
            }
        }
        shell.set_system(system);
        // Start's tools stay in a test image's menu only where Settings
        // isn't on the card (One Settings, R586: Screen & region has them).
        let settings_here = card
            .as_mut()
            .is_some_and(|(c, start)| has_pack(c, *start, rp_today::program::PROGRAMS[5].1));
        shell.start_tools(!settings_here);
        let _ = writeln!(
            RunLog,
            "start: Settings {} the card: Start's tools {}",
            if settings_here { "on" } else { "not on" },
            if settings_here {
                "in Settings' Screen & region"
            } else {
                "in Start"
            }
        );
        // The built-in wallpaper's hue (loaded at start: `show_gpu`).
        shell.set_wall_hue(wall.hue());
        log_system("kept", &system);
        let _ = writeln!(RunLog, "system: {walls} wallpapers on the card");
        if system.wallpaper != rp_app::system::Wallpaper::BuiltIn || system.dim_at_night {
            let t0 = rt::ticks();
            let dim = system.dim_at_night && shell.night();
            match wall_into(card, system.wallpaper, net_buf, wallpaper) {
                Ok(()) => {
                    if dim {
                        rp_today::dim_wallpaper(wallpaper);
                    }
                    sys.dimmed = dim;
                }
                Err(e) => {
                    let (k, n) = wall_tag(system.wallpaper);
                    let _ = writeln!(RunLog, "wallpaper: {k}{n}: {e}");
                    let _ = wall_into(card, rp_app::system::Wallpaper::BuiltIn, net_buf, wallpaper);
                }
            }
            while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
            wall.set_picture(system.contrast, system.original);
            maker.set_look(system.contrast, system.original);
            look_key = (system.contrast, system.original);
            shell.set_dial(system.contrast, system.original);
            rp_today::load_wallpaper(gfx.two_d(), wallpaper, Depth::Rgb565, wall);
            shell.set_wall_hue(wall.hue());
            gfx.two_d().wallpaper_changed();
            wall_id += 1;
            gfx.two_d().wallpaper_is(wall_id);
            let (k, n) = wall_tag(system.wallpaper);
            let _ = writeln!(
                RunLog,
                "wallpaper: {k}{n}{} up in {} us",
                if dim { ", dimmed for the night" } else { "" },
                rt::ticks().wrapping_sub(t0) / 13 * 4
            );
        }
        sys.load_desk = system.desktop == rp_app::system::Desktop::Classic;
        // The forecast kept on the card (R155), shown before any answer.
        kept_forecast(shell, card, stream_buf, utc_offset);

        // The plane path: the pages' client and their pictures, drawn once
        // now (rebuilt only when a page's draw list changes).
        let pc = if PLANES {
            gfx.client(PAGES_QUOTA)
        } else {
            None
        };
        // The look check reads the whole screen back: the image, the
        // service's owner here, grants it to its pages' client (audit C99:
        // no client asks for that itself).
        if LOOK_CHECK {
            gfx.grant_readback(pc);
        }
        // Today's picture kept as it is left and the return started from it
        // (the owner's ruling of 2026-11-12 on R191), with the pages'
        // client (the 2D-only build draws the return whole).
        if pc.is_some() {
            shell.keep_today_list(today_words);
        }
        // The radar's frames (R184 step 2): their own client, so their
        // pictures are counted and given back apart from the pages'.
        let Some(rc) = gfx.client(RADAR_QUOTA) else {
            crash(format_args!("no graphics client for the radar"))
        };
        // The carousel (SPB-3e): its own client, its faces and the scene.
        let mut ring3d = if pc.is_some() { Ring::new(gfx) } else { None };
        let mut warm = Warm::default();
        // A program opened this pass: its kept card answers served now.
        let mut serve_now = false;
        // The carousel's faces on the card (R504): not opened yet (`None`),
        // or opened (`Some(None)`: the card has no room for them).
        let mut face_card: Option<Option<rp_today::facecard::Kept>> = None;
        let Some(cpu_layer) = Layer::new(layer_px, W as u32, PIC_ROWS as u32, W) else {
            crash(format_args!("page layer"))
        };
        let mut cpu = CpuRenderer::new(cpu_layer, plane_bytes, W * 4, PlaneFormat::Argb8888);
        cpu.set_pics(pics);
        let _ = writeln!(
            RunLog,
            "icons: the picture store {} slots, {} bytes; the default pack's file {DEF_FILE} bytes; {} pictures wanted",
            pics.slots(),
            rp_draw::pics::Pics::words(&PIC_CLASSES) * 4,
            shell.wanted().count(),
        );
        // Hourly's graph: one store picture painted once a forecast, drawn
        // the same on the planes and the 2D path.
        let mut graph_key: Option<u32> = None;
        let mut chart_key: Option<u32> = None;
        let t0 = rt::ticks();
        rp_today::keep_graph(shell, pics, &mut graph_key);
        let _ = writeln!(
            RunLog,
            "graph: Hourly's line painted in {} us ({})",
            rt::ticks().wrapping_sub(t0) / 13 * 4,
            if shell.graph().is_some() {
                "in the store"
            } else {
                "no slot"
            },
        );
        let mut pages: [Page; 3] = [None; 3];
        // The look (light or not) each page's picture and the app's chrome
        // picture were made in: a picture of the other look is never shown
        // (the owner, 2026-11-06, run r184s3c: after switching to dark in
        // Weather settings the light Now page showed before its rebuild,
        // "this looks broken"; the page's picture was handed over as built,
        // and a look change asked no page to be rebuilt ahead).
        let mut page_light: [Option<bool>; 3] = [None; 3];
        let mut last_light = shell.light();
        // The screen's brightness (Settings > SCREEN; the owner, kit
        // os-0013: "i thought it adjusted backlight, actually convert that
        // to do that"). Iterate, don't imitate (rule 0): Windows Mobile's
        // Backlight applet steps the PWM's duty in even counts, so its low
        // steps jump and its high ones look alike; iOS and Android scale
        // the picture for their dimmest levels, which on this 6-bit panel
        // would merge neighbouring levels of every gradient. Ours sets the
        // backlight itself on the driver's perceptual curve (level squared
        // of full duty: 50% looks half as bright), every level of the
        // picture kept, less power at every step down, in both looks.
        let mut backlight = pwm0.map(rp_drv_pxa_pwm::Backlight::new).and_then(|mut b| {
            let (on, _) = b.duty();
            (on > 0).then_some((b, on))
        });
        let mut backlight_on = 0u32;
        // The standby face's slow clock on (R136), and whether turbo was
        // on before it.
        let (mut standby_slow, mut turbo_was) = (false, false);
        // The look of the last frame drawn (R442 L4's fade starts at the
        // first frame of a new look); none before the first frame, which
        // never fades (the screen held something else before it: the
        // emulator's look check, 2026-12-01, faded in at 0 ms).
        let mut drawn_light: Option<bool> = None;
        if pc.is_some() {
            shell.use_planes(true);
            // The clock first: the Now page's Sunset bar follows it.
            shell.set_year(year_at(card_min.unwrap_or_else(start_minutes)));
            shell.set_time(clock::time_at(card_min.unwrap_or_else(start_minutes)));
            // Only Today before Today (R153 step 2, sheet P4 point 2): the
            // three pages (~370 ms on the X51v, today-0150) are not drawn
            // now but marked lent, the radar's way: each is made ahead in
            // a still moment after Today shows, or when the app first hands
            // over to it if it opens sooner.
            pages_lent = 0b111;
        }
        // The 2D renderer keeps two layers: an app's window opens on them
        // (R395).
        shell.use_layers(true);
        let _ = writeln!(
            RunLog,
            "plane path: {}",
            if PLANES && pc.is_some() {
                "on (the Weather pages on the page layer, made after Today)"
            } else {
                "off (the 2D renderer draws every frame)"
            }
        );
        // The page the layer shows, a Reveal under way, a picture replaced
        // and given back once nothing shows it.
        let mut shown_tab: Option<u8> = None;
        // The plane path off because a page couldn't be held (no room):
        // the pages drawn on screen 0 until all three are held again.
        let mut planes_lost = false;
        // A Reveal under way (R470: the app's planes from its first refresh,
        // screen 0 drawn inside the window, the page gliding on its layer),
        // its start (ms, commits), and the openings so far.
        let mut revealing = false;
        let (mut reveal_t0, mut reveal_c0) = (0u64, 0u32);
        // (R777) the Reveal's glide graded on its own frames: the periods
        // between its commits (us), the last commit's ticks, and its
        // frames' CPU (sum, count, worst). Its burst ran on into the
        // page's repaints after it, whose median hid a slow glide.
        let mut reveal_gaps = [0u32; 32];
        let mut reveal_n = 0usize;
        let mut reveal_last = 0u32;
        let mut reveal_done = 0u32;
        // (R777) each step's two halves: staged to done (the engine and the
        // blanking), done to the next staged (the loop), summed in us
        let mut reveal_staged = 0u32;
        let mut reveal_split = (0u32, 0u32);
        // (R777) the 2D renderer's work over the Reveal's frames: engine
        // us, waits us, rectangles, pixels copied, blended, converted, and
        // the frames counted
        let mut reveal_eng = [0u32; 7];
        let mut reveal_cpu = (0u32, 0u32, 0u32);
        let mut opens = 0u32;
        // Movements not given a line of their own (smooth, or a tap's two
        // frames).
        let mut movements_quiet = 0u32;
        // Bursts of frames with nothing moving, content arriving (R580).
        let mut repaints = 0u32;
        // Slow moving frames left out of the log as like the last one
        // logged (the same screen, nothing uploaded, words within 64, time
        // within a tenth): the living sky's steady frames after a return to
        // Today filled the 64 KiB log and dropped the look check's verdict
        // (run today-0110, 2026-11-09). Counted, and the worst kept.
        let mut slow_alike = 0u32;
        let mut slow_alike_worst = 0u32;
        let mut slow_last: Option<(rp_shell::Screen, u32, u32)> = None;
        let mut batch = Batch::default();
        let mut screen_logged = (rp_shell::Screen::Today, u8::MAX, u8::MAX);
        // The opening's trace: refreshes recorded, the last refresh's
        // count (`DSIG` is published at line 3 of the next), and how many
        // refreshes to keep recording after the opening ends.
        let trace = trace_words;
        let (mut trace_n, mut trace_on, mut trace_tail) = (0usize, false, 0u32);
        // The first refresh sampled after the opening ended (its end's
        // summary, every opening).
        let mut trace_end: Option<usize> = None;
        let mut last_line = 0u32;
        let mut trace_due = false;
        // R697's check of the top bar: when next, what was last logged, how
        // many lines.
        let (mut bar_next, mut bar_last, mut bar_logged) =
            (0u64, None::<(&str, (u32, u32, u32, u32))>, 0u32);
        let mut meant = (0u16, 0u16, 0u16, 0u16, 0u16);
        let mut retire: Option<Handle> = None;
        // A return to Today this frame: whether it could start from the
        // kept picture, and the areas it marked (for its log line).
        let mut back_from_kept: Option<(bool, usize)> = None;
        // Since when another screen has been up and still (ms): Today is
        // composed ahead into its kept picture only after a second of it.
        let mut away_quiet_since = 0u64;
        // The minute and look Today was last composed ahead (or checked)
        // for while away: checked again only when either changes (R248: the
        // living sky changed Today's list every second, so it was composed
        // 600 times in ten minutes, 35-52 ms of CPU each, for a picture
        // the return redraws wherever it differs anyway).
        let mut ahead_for: Option<(u64, bool)> = None;
        // A page whose build found no room: its draw list's key and the
        // pool's room then (free bytes, largest block). Not tried again
        // until one of them changes (today-0036 retried every pass, 487
        // times; R582, runs os-0012 and emu-happy: a page lent to an app
        // was tried every still pass while the carousel was open, its
        // refusals logged 202 times).
        let mut no_room: [Option<(u32, (u32, u32))>; 3] = [None; 3];
        // The pages' draw lists to check against their pictures (a new
        // minute), rebuilt ahead while the screen is still.
        let mut pages_check = pages_lent != 0;
        // The last key or pen event (run os-0012, the owner: "the system
        // seemed ALOT more sluggish"): each of 20 glass-slider steps set
        // off Today's three pages' rebuild ahead (117-290 ms of CPU each,
        // 10.4 s over the run) between two steps of the same drag, so the
        // next step waited for it; touch to screen median 73.8 ms against
        // os-0011's 62.9. The pages wait for the hands to be off.
        let mut input_ms: u64 = 0;

        // Input: the keypad and the touch screen, interrupt-driven.
        let (Some(kp), Some(gpio), Some(ssp)) =
            (rt::take_keypad(), rt::take_gpio(), rt::take_ssp1())
        else {
            crash(format_args!("no keypad, GPIO or SSP"))
        };
        let mut keypad = Keypad::new(kp);
        keypad.enable();
        let gpio = RefCell::new(Gpio::new(gpio));
        // The reminder's sound (R224): the audio service the audio images
        // proved on the X51v (ADR-0032: the codec's supply and the
        // speaker's amplifier through the CPLD, the codec over I2C, the
        // samples by I2S and DMA), brought up when a reminder first
        // sounds and put to sleep by its own idle rule; the two board bits
        // go back as found when the image leaves. With any part missing
        // the banner stays silent, as it was.
        let cpld = rp_hal_x51v::devices::take_cpld().map(|(b, t)| rp_drv_cpld::Cpld::adopt(b, t).0);
        let audio_found = rp_audio_x51v::found(cpld.as_ref());
        // The CPLD when the audio service didn't take it (Bluetooth's
        // power uses it too).
        let mut spare_cpld = None;
        // (R779 M1b-2: the service is the loop's, its DMA channel shared
        // with the sound thread in `sound::Parts`)
        let (mut audio, audio_dma) = match (
            rt::take_i2c(),
            rt::take_i2s(),
            rt::take_dma(rp_hal_pxa27x::dma_map::AUDIO),
        ) {
            (Some(i2c), Some(i2s), Some(dma)) if audio_found.is_some() => (
                Some(rp_audio_x51v::service(&gpio, cpld, i2c, i2s, CHIME_LEVEL)),
                Some(dma),
            ),
            _ => {
                spare_cpld = cpld;
                (None, None)
            }
        };
        // The scratch shared: Wi-Fi's room at its end (R681), the rest
        // Bluetooth's (its script and store at the start, a controller's
        // record in its last 8 KB).
        let (bt_room, wifi_room) = match rp_hal_x51v::devices::take_scratch() {
            Some(s) => {
                let at = s.len() - crate::oswifi::ROOM;
                let (b, w) = s.split_at_mut(at);
                (Some(b), Some(w))
            }
            None => (None, None),
        };
        // The music player (R708): its 39 KB made in its slot.
        // Its state (a song's words, cover and samples, ~1.7 KB) in a slot
        // of its own, not on main's frame (R761: os-0027's two watchdog
        // resets were the song path overflowing the stack, main's frame
        // under it).
        let made = QUEUE
            .put_in(|m| m.write(rp_today::queue::Queue::new()))
            .and_then(|q| {
                MUSIC
                    .put_in(rp_today::music::Player::make)
                    .map(|p| Music::new(p, q, rp_hal_mem::words_as_bytes_mut(song_words)))
            });
        let Some(music) = MUSIC_STATE.put_with(|| made) else {
            crash(format_args!("started twice"))
        };
        let Some(song_info) = SONG_INFO.put_with(|| None) else {
            crash(format_args!("started twice"))
        };
        // Bluetooth input (R667): up only when a device is bonded.
        // (R779 M1b-3: shared with the sound thread behind its own lock)
        let bt = bt_start(
            card,
            &gpio,
            match audio.as_mut() {
                Some(a) => a.board_mut().cpld.as_mut(),
                None => spare_cpld.as_mut(),
            },
            bt_room,
        );
        if let Some(b) = bt {
            sound::put_bt(b);
        }
        // Wi-Fi (R681): the chip left as found until the Wireless app's
        // switch; its window and room kept for then.
        let mut wifi = match (wifi_room, rp_hal_x51v::devices::take_wifi()) {
            (Some(room), Some((_attr, common, _timings))) => {
                WIFI.put_with(|| crate::oswifi::Wifi::new(room, common))
            }
            _ => {
                let _ = writeln!(RunLog, "wi-fi: no window or room: no Wi-Fi");
                None
            }
        };
        let _ = writeln!(
            RunLog,
            "sound: {} (level {CHIME_LEVEL})",
            if audio.is_some() {
                "the reminder's chime is ready (nothing powered until it sounds)"
            } else {
                "no CPLD, I2C, I2S or DMA: reminders stay silent"
            }
        );
        // R779 M1b-2: the player's parts shared with the sound thread, the
        // thread started on the scheduler (or, failing, the loop refills
        // alone as before; said either way)
        sound::put(sound::Parts {
            music,
            dma: audio_dma,
            ring: rp_hal_mem::words_as_bytes_mut(ring_words),
        });
        if SOUND_THREAD {
            let _ = match sound::start(sound_stack) {
                Ok(()) => writeln!(
                    RunLog,
                    "sound: its thread runs (priority 80, a {} KB stack), the loop's late refills its",
                    SOUND_STACK_WORDS / 256
                ),
                Err(e) => writeln!(RunLog, "sound: no thread ({e}): the loop refills alone"),
            };
            // R779 M2: storage's worker, in the loop's sleeps
            let _ = match crate::storage::start(storage_stack, storage_job) {
                Ok(()) => writeln!(
                    RunLog,
                    "storage: its worker runs in the loop's sleeps (priority 95, a {} KB stack)",
                    STORAGE_STACK_WORDS / 256
                ),
                Err(e) => writeln!(
                    RunLog,
                    "storage: no worker ({e}): the loop reads for itself"
                ),
            };
        }
        // Windows Mobile leaves GPIO24 as SSP1's frame signal (function 2,
        // docs/hw/touch.md): then our chip-select writes do nothing and the
        // frame pulses per byte, so every reading is 0 (all taps at the top
        // left). Level and direction first, then a plain GPIO.
        let cs_found = gpio.borrow_mut().function(TS_CS);
        gpio.borrow_mut().make_output(TS_CS, true);
        gpio.borrow_mut().set_function(TS_CS, 0);
        gpio.borrow_mut().make_input(TS_PENIRQ);
        let mut ssp = Ssp::new(ssp);
        ssp.configure_spi(2_600_000);
        // (R779 M4a: its pins its own, so the pen's thread drives them
        // without the loop's GPIO owner; one lock for it and the battery)
        let (Some(cs_pin), Some(pen_pin)) =
            (rt::take_gpio_pin(TS_CS), rt::take_gpio_pin(TS_PENIRQ))
        else {
            crash(format_args!("no touch pins"))
        };
        // R779 M4a: the controller in, and the pen's own thread (a tap
        // never lost to a busy loop)
        let touch = Tsc2046::new(
            ssp,
            OwnPin::new(cs_pin, TS_CS),
            OwnPin::new(pen_pin, TS_PENIRQ),
        );
        let _ = match pen::start(touch, pen_stack) {
            Ok(()) => writeln!(
                RunLog,
                "pen: its thread samples every {PEN_DOWN_SLEEP_MS} ms while the pen is down (priority 85), the loop drains them"
            ),
            Err(e) => writeln!(RunLog, "pen: no thread ({e}): the loop samples for itself"),
        };
        let (Some(mut keys_irq), Some(mut pen_irq)) = (
            rt::take_irq(irq::KEYPAD),
            rt::take_gpio_irq(TS_PENIRQ, rt::Edge::Falling),
        ) else {
            crash(format_args!("no IRQs"))
        };
        let mut key_events = Keys::new(Timing::DEFAULT);
        let mut gauge = crate::osbatt::Gauge::new();
        // the battery's heat (R741): the charge rate's pin as found, put
        // back when the cut ends
        let mut heat = crate::osbatt::Heat::default();
        let mut rate_was: Option<bool> = None;
        // Whether a reading that is no battery's has been said (R750).
        let mut batt_odd = false;
        let mut fuel = rp_drv_battmeter::fuel::Fuel::new();
        let mut net: Option<Net> = None;
        // Since when the link to the PC has been down (`LINK_GRACE_MS`).
        let mut link_down_since: Option<u64> = None;
        let mut link_configured = false;
        let mut link_said_down = false;
        // The dock's dev relay: USB up as a serial port, asked once the PC
        // opens it. The PC must see a fresh device: the X51v's D+ pull-up
        // is hard-wired, so the controller off and on (and GPIO2, which
        // this once drove low for 200 ms) is invisible to it and it keeps
        // the loader's device, never configuring ours until it gives up on
        // the old one by itself (R572: the emulator, which models the
        // hard-wired pull-up, never saw a ping). The host controller drives
        // SE0 on the connector instead, the PC takes it as an unplug, and
        // the enable is a fresh plug-in: the loader's way (docs/hw/udc.md
        // T4, proven on the X51v 2026-10-16), ~155 ms.
        if NET {
            if let Some(bus) = rt::take_udc() {
                let mut udc = Udc::new(bus);
                udc.set_layout(UsbLayout::Serial);
                match rt::take_uhc() {
                    Some(mut uhc) => {
                        udc.unplug(&mut uhc, &mut rt::delay_us);
                    }
                    None => udc.disable(),
                }
                match udc.enable() {
                    Ok(()) => {
                        let _ = writeln!(
                            RunLog,
                            "net: USB serial up, waiting for the PC's relay (cargo xtask net)"
                        );
                        net = Some(Net {
                            udc,
                            out: [0; 96 + rp_weather::store::LEN],
                            out_n: 0,
                            out_at: 0,
                            waiting: false,
                            asked_ms: 0,
                            header: [0; 32],
                            hn: 0,
                            len: None,
                            got: 0,
                            tile: None,
                            pack: false,
                            stream: 0,
                            streamed: 0,
                            ping: false,
                            heard: rp_today::link::Heard::new(),
                            cmd: rp_today::link::Command::default(),
                            home: false,
                        });
                    }
                    Err(e) => {
                        let _ = writeln!(RunLog, "net: USB not enabled ({e:?})");
                    }
                }
            }
        }
        let _ = writeln!(
            RunLog,
            "touch: GPIO24 function {cs_found} as found, now a plain GPIO (chip select)"
        );
        // Samples recorded into the run log so far (see RECORD).
        let mut recorded = 0u32;
        // The pen interrupt fired since the pen was last up.
        let mut irq_seen = false;
        // Until the align screen runs: the rough default from the owner's
        // first taps (no settings store yet to keep a better one).
        let mut cal = Calibration::X51V_DEFAULT;

        // Time: the OS timer (3.25 MHz, wraps every 22 minutes) summed into
        // milliseconds since start.
        let mut last_ticks = rt::ticks();
        let mut sub_ms = 0u32;
        let mut now_ms = 0u64;
        // The unattended game test (`AUTO_GAME_S`): still to start, and
        // when to go back to the loader after it.
        let mut auto_game = AUTO_GAME_S > 0;
        let mut auto_back_ms: Option<u64> = None;
        let mut auto_app = AUTO_APP;
        // When a picture was last kept under a moving sky (below).
        let mut kept_moving_ms = 0u64;
        // The local time at `now_ms` 0, in ms: set at the start, and again
        // from the PC's whenever the dock link's ping brings it (R564).
        let mut clock_ms = card_min.unwrap_or_else(start_minutes) * 60_000;
        let mut minute_shown = -1i64;
        let mut pc_time: Option<(i64, i32)> = None;
        // The dock's time kept on the card with the real-time clock's
        // count (R587), owed until the screen is still; once a run, or
        // again whenever the clock had to be moved.
        let mut clock_owed: Option<[u8; clock::ANCHOR_LEN]> = None;
        let mut clock_anchored = false;

        // Touch to flush, and the parts of a tap's answer, for their medians.
        let Some([latency, settle, queueing, to_flip, period]) = LATENCY.put_with(|| {
            [
                Latency::new(),
                Latency::new(),
                Latency::new(),
                Latency::new(),
                Latency::new(),
            ]
        }) else {
            crash(format_args!("started twice"))
        };
        let Some([burst_cpu, burst_engine, burst_period]) =
            BURST.put_with(|| [Latency::new(), Latency::new(), Latency::new()])
        else {
            crash(format_args!("started twice"))
        };
        // The movement in progress: when its first and last frames were
        // queued (ms), and its background pixels and rows written.
        let mut burst: Option<(u64, u64)> = None;
        // When its last frame was queued, in the timer's ticks: the
        // period between frames to the microsecond (R571: counted in whole
        // milliseconds, a frame every refresh, 16,569 us, read 17,000 us
        // more often than 16,000, so its median was 17,000, "58.8 fps",
        // and the verdict failed a movement at the panel's full rate: run
        // os-0010's one composed list, 20 frames at "17000 us").
        let mut burst_ticks = 0u32;
        // When the frame to come was first wanted (ticks), and the
        // movement's intervals left out of its periods: under the finger a
        // frame comes only when the stylus moved, so an interval in which
        // none was wanted until more than a refresh after the last frame
        // began is the stylus resting or moving slowly, not a frame held
        // (emu-apps, 2026-12-06: Notes' ink, six pen positions held 150 ms
        // each by the check, read "6.8 fps" with 0.26 ms of CPU a frame).
        // Counted and said in the line, so a pen read too seldom (R562)
        // still shows.
        let mut want_ticks: Option<u32> = None;
        let mut burst_idle = 0u32;
        let mut burst_cost = [0u32; 3];
        // What drove the movement's frames (interaction.md's motion
        // targets differ by it: 60 fps under the finger, 30 the floor):
        // `BURST_FINGER`, `BURST_OPENING`, `BURST_ANIM` bits.
        let mut burst_kind = 0u8;
        // Its frames drawn with the stylus down.
        let mut burst_down = 0u32;
        // R777: what held its frames once wanted. The pen's moves in it,
        // and the passes a wanted frame waited on the engine (the frame
        // before still drawing or flipping), the aside, the backdrop being
        // painted, a reveal: os-0030's drags slept ~37 ms a frame with 2.4
        // ms of CPU, frames wanted within a refresh and drawn 40 ms apart,
        // and nothing said which hold it was.
        let mut burst_moves = 0u32;
        let mut burst_held = [0u32; 4];
        // What is under the Weather app's page: the wallpaper (None) or the
        // radar map (Some(ink)).
        let mut backdrop_shown: Option<rp_weather::maplayers::Look> = None;
        let (mut burst_bg_px, mut burst_rows, mut burst_reused) = (0u64, 0u32, 0u32);
        let mut frames = 0u32;
        // Pictures the renderers drew nothing for (R181): all so far, the
        // CPU renderer's count when last read, the last one said and how
        // many lines (a picture missed every frame says so once).
        let mut pics_missed = 0u32;
        // Commits the service refused as busy (each tried again).
        let mut commits_busy = 0u32;
        let mut cpu_missed_seen = 0u32;
        let mut missed_said: Option<(rp_draw::pics::Pic, rp_draw::pics::Miss)> = None;
        let mut missed_lines = 0u32;
        let mut overflow_logged = false;
        let mut draw_us_worst = 0u32;
        // An app's window opening on the renderer's layers (R395): when it
        // began (ms), its frames and the worst wait for the frame before
        // it (the engine's time; a slow frame's CPU has its own line).
        let mut app_open: Option<(u64, u32, u32)> = None;
        // Whether the opening under way was seen on the display's planes
        // (in depth: R521), for its log line.
        let mut open_planes = false;
        let mut closing = false;
        // When the worst frame was drawn and on what (R171: the budget's
        // failures name their frame).
        let mut draw_worst_at = (0u64, rp_shell::Screen::Today, 0u8, false);
        // The CPU time of the frame last queued (for the slow-answer line).
        let mut last_frame_us = 0u32;
        // Samples to what the person meant (rp_touch_cal::Filter).
        let mut filter = Filter::new();
        // When the pen landed (OS timer): latency counts from the touch.
        let mut landed_ticks: Option<u32> = None;
        // Times the pen-detect line said "down" with no pressure behind it
        // (diagnostics: the line recovering slowly after a sample).
        let mut phantom = 0u32;
        // Touches found by the pen interrupt, and by the idle check.
        let (mut found_by_irq, mut found_by_poll) = (0u32, 0u32);
        let mut pending: Option<u32> = None; // when the input being answered was read
        // An answered input whose frame is with the engine, not yet shown.
        let mut showing: Option<u32> = None;
        // What was pressed and whether it was answered (the owner,
        // 2026-11-14: a press with no answer left no line).
        // In its slot (1,808 bytes: out of `main`'s frame, the stack rule).
        let Some(trail) = TRAIL.put_with(rp_today::trail::Trail::new) else {
            crash(format_args!("started twice"))
        };
        // The window's backdrop (design-language.md version 3): a screen of
        // RGB565 in the 2700G's pool, painted when the screen up wants
        // another (an app opened, the look changed), and the one painted.
        // Two screens where the pool has room: the second is the first
        // lit by the glass streaks, for the glass in the window (the
        // owner, 2026-12-05: "the glass planes should be universal").
        let window_lit = pc.and_then(|pc| gfx.picture_rgb565_rows(pc, 1280).ok());
        let window_pic = window_lit.or_else(|| pc.and_then(|pc| gfx.picture_rgb565(pc).ok()));
        if window_pic.is_some() && window_lit.is_none() {
            let _ = writeln!(RunLog, "backdrop: no room for its copy lit for the glass");
        }
        // The Weather pages' window glass, drawn by the CPU onto the page
        // layer, lit by the same streaks as every app's (R509: Weather full
        // screen an app like the others). Its picture's row 0 is this
        // screen row at rest (the page below its clear margin).
        cpu.set_streaks(
            window_lit.map(|_| {
                i32::from(rp_shell::weather_app::PAGE.y) - i32::from(rp_shell::LAYER_MARGIN)
            }),
        );
        let mut window_key: Option<rp_app::aurora::Backdrop> = None;
        // The backdrop painted ahead (R547): what the stylus is down on, or
        // the D-pad's focus rests on, would open a window on it
        // (`Shell::backdrop_ahead`), so it is painted a few bands a pass
        // while no window reads the picture, and the frame that opens the
        // window finds it done or finishes what is left. Painted whole in
        // that frame it was 37,236 us of the frame's 37,432 (emu-today,
        // 2026-12-05; a frame may take 33,000). While it is half painted
        // `window_key` is `None`: the picture is nobody's.
        let Some(ahead) = AHEAD.put_with(|| None) else {
            crash(format_args!("started twice"))
        };
        // Bands a pass: 8 rows each, ~0.47 ms a band with its lit copy in
        // the emulator's count, so a pass gives it under 4 ms.
        const AHEAD_BANDS: usize = 8;
        let (mut ahead_us, mut ahead_passes, mut ahead_ok) = (0u32, 0u32, true);
        // A backdrop whose painting ahead was refused: not tried ahead
        // again (it is painted at the open), so the loop never wakes for it.
        let mut ahead_refused = None;
        shell.use_backdrops(window_pic.is_some());
        if window_pic.is_none() {
            let _ = writeln!(
                RunLog,
                "backdrop: no picture for it (the windows keep their row)"
            );
        }
        // R115's chase (the owner, 2026-10-30: "2 more test to chase the
        // 7"): each 2D frame flipped for want of a copy window, kept for
        // the summary (no card write mid-run, C59): the scan line, its
        // rectangles (top, rows, pixels), the copies' band.
        let Some(windowless) = WINDOWLESS.put_with(|| [(0, [(0, 0, 0); 3], 0, None); 16]) else {
            crash(format_args!("started twice"))
        };
        let mut windowless_n = 0usize;
        let mut no_window_seen = 0u32;
        // The radios' share of the loop since the last answer (the owner,
        // kit os-0023: the Bluetooth app slow to answer): Bluetooth's and
        // Wi-Fi's passes, each summed and its longest (us).
        let mut radio_us = (0u32, 0u32, 0u32, 0u32);
        // R185's look check: passes judged right per look (dark, light) and
        // page, wrong, unknown; the look last seen chosen.
        let mut look_seen = [[0u32; 4]; 2];
        let mut look_wrong = 0u32;
        let mut look_unknown = 0u32;
        let mut look_last: Option<bool> = None;
        // The GPU renderer's costs (rp_mbx_render::FrameStats), worst seen.
        let (mut queue_worst, mut wait_worst, mut engine_worst, mut rebuilds) =
            (0u32, 0u32, 0u32, 0u32);
        // The replay: its steps, when the pause before the next touch ends
        // (ms), whether a touch is in progress, the last sample's time.
        let mut replay = rp_today::replay::steps(rp_today::replay::DATA).peekable();
        let mut replay_until: Option<u64> = None;
        let mut replay_touching = false;
        let mut replay_last: Option<u32> = None;

        // The profile's zones (see PROFILE).
        let (mut z_touch, mut z_filter, mut z_shell, mut z_compositor) =
            (Zone::new(), Zone::new(), Zone::new(), Zone::new());
        loop {
            rt::check_in();
            // An app that faulted since the last pass: closed, and logged
            // with where (R694).
            if let Some(title) = shell.app_fault() {
                let (kind, pc) = rt::guarded_fault();
                let _ = writeln!(
                    RunLog,
                    "app fault: {title} took a {} at {pc:#010x}{}; closed, the OS goes on",
                    kind.name(),
                    InSlot(pc, &slots)
                );
                pending.get_or_insert(rt::ticks());
            }
            let t = rt::ticks();
            sub_ms += t.wrapping_sub(last_ticks);
            last_ticks = t;
            now_ms += u64::from(sub_ms / TICKS_MS);
            sub_ms %= TICKS_MS;

            // A frame the engine finished goes on the screen; the latency
            // counts to then (the flip), not to the end of queueing. First
            // thing after waking (R115): a flip waiting for the blanking is
            // due now, before this pass's pen sample (~2 ms) could carry the
            // scan past it (today-0013: touch to flush +4.3 ms median with
            // the poll after the sample).
            let step = gfx.poll(&mut gclock);
            // A frame that ended without landing whole (a drop on a full
            // FIFO, a stalled copy, a hung render: R396) left the screen
            // stale: the next frame, drawn whole, comes now.
            if step == Step::Recovered {
                shell.redraw_all();
            }
            // When the frame in flight next wants a poll (the service's
            // clock, us): its flip's deadline, or the engine's next look
            // (R115). Each pass's own: set before anything reads it.
            let flip_due = match step {
                Step::Wait(t) => Some(t),
                _ => None,
            };
            if LOOK_CHECK
                && let Some(pc) = pc
                && matches!(shell.screen(), rp_shell::Screen::Weather)
                && !shell.needs_frame()
                && !gfx.busy()
                && !gfx.commit_pending()
                // Mid-fade the glass is the two looks mixed (R442 L4).
                && !gfx.fading()
            {
                let want = shell.light();
                let tab = shell.weather_page().0;
                let look = &rp_today::look::CHROME;
                // The page is judged only at rest: while it grows in its
                // content passes under the points (X51v run today-0062: two
                // single passes on Hourly, the dark glass right, the points
                // on its graph); the chrome always.
                let page = if shell.animating() {
                    &[]
                } else {
                    rp_today::look::page_points(tab)
                };
                // The chrome and the page vote apart: a page of the wrong
                // look under the right chrome (run r184s3c) is wrong.
                let mut cpx = [None; rp_today::look::CHROME.len()];
                let mut ppx = [None; 9];
                for (o, p) in cpx.iter_mut().zip(look) {
                    *o = gfx.shown_at(pc, p.x, p.y);
                }
                // A page on the layer is judged only where the layer covers
                // it (a page growing in shows the wallpaper below its
                // window: the emulator's run, 2026-11-06).
                let on_layer = gfx.layer().is_some();
                for (o, p) in ppx.iter_mut().zip(page) {
                    *o = gfx
                        .shown_parts_at(pc, p.x, p.y)
                        .filter(|s| !on_layer || s.over.is_some())
                        .map(|s| s.out);
                }
                let chrome = rp_today::look::verdict(look, &cpx);
                let on_page = rp_today::look::verdict(page, &ppx[..page.len()]);
                // A Weather page the shell has on the layer but the display
                // shows no layer: the page is missing, whatever the pixels
                // say (the X51v's run today-0065: past Radar the bare
                // wallpaper showed, read "light", so only the dark look
                // caught it).
                let missing = !page.is_empty() && shell.page_layer().is_some() && !on_layer;
                let wrong = missing || chrome == Some(!want) || on_page == Some(!want);
                let moving = shell.animating() && !rp_today::look::page_points(tab).is_empty();
                let right = chrome == Some(want) && (page.is_empty() || on_page == Some(want));
                if wrong {
                    look_wrong += 1;
                    if look_wrong <= 8 {
                        let l = |v: &Option<u32>| v.map_or(0, rp_today::look::luma);
                        let (cl, pl) = (cpx.map(|v| l(&v)), ppx.map(|v| l(&v)));
                        // Written by hand, not `{:?}` (R427: the derived
                        // Debug cost the look image its room).
                        let mut w = RunLog;
                        let _ = write!(
                            w,
                            "LOOK WRONG at {now_ms} ms: page {tab}, the look is {}; the chrome says ",
                            if want { "light" } else { "dark" },
                        );
                        let _ = rp_today::look::write_vote(&mut w, chrome, &cl);
                        let _ = w.write_str(", the page ");
                        let _ = rp_today::look::write_vote(&mut w, on_page, &pl[..page.len()]);
                        let _ = writeln!(
                            w,
                            "{}",
                            if missing {
                                "; no page on the layer"
                            } else {
                                ""
                            },
                        );
                        // Why: each plane's part at the page's first
                        // points, and the layer's window as the service
                        // has it.
                        for p in page.iter().take(3) {
                            let _ = write!(w, "  at ({}, {}): ", p.x, p.y);
                            let parts = gfx
                                .shown_parts_at(pc, p.x, p.y)
                                .map(|s| (s.under, s.over, s.out));
                            let _ = rp_today::look::write_parts(&mut w, parts);
                            match gfx.layer() {
                                Some(l) => {
                                    let _ = writeln!(
                                        w,
                                        "; the layer's window {},{} {}x{} from row {}",
                                        l.win.x, l.win.y, l.win.w, l.win.h, l.win.row
                                    );
                                }
                                None => {
                                    let _ = w.write_str(
                                        "; no layer
",
                                    );
                                }
                            }
                        }
                    }
                } else if moving {
                    // The chrome right, the page not judged while it moves.
                } else if right {
                    look_seen[usize::from(want)][usize::from(tab.min(3))] += 1;
                } else {
                    look_unknown += 1;
                    // Why it couldn't judge (R187: 1,688 unknown and the dark
                    // Hourly page never judged at 4 PM, today-0071, with no
                    // pixel logged): the first few, each point's brightness
                    // (0 where not read), the chrome's and the page's.
                    if look_unknown <= 8 {
                        let l = |v: &Option<u32>| v.map_or(0, rp_today::look::luma);
                        let (cl, pl) = (cpx.map(|v| l(&v)), ppx.map(|v| l(&v)));
                        let mut w = RunLog;
                        let _ = write!(
                            w,
                            "LOOK UNKNOWN at {now_ms} ms: page {tab}, the look is {}; the chrome says ",
                            if want { "light" } else { "dark" },
                        );
                        let _ = rp_today::look::write_vote(&mut w, chrome, &cl);
                        let _ = w.write_str(", the page ");
                        let _ = rp_today::look::write_vote(&mut w, on_page, &pl[..page.len()]);
                        let _ = writeln!(w, "; on the layer {on_layer}");
                    }
                }
                if look_last != Some(want) {
                    look_last = Some(want);
                    let _ = writeln!(
                        RunLog,
                        "look check: the {} look chosen at {now_ms} ms",
                        if want { "light" } else { "dark" }
                    );
                }
            }
            let nw = gfx.starts().flips_no_window;
            if nw != no_window_seen {
                no_window_seen = nw;
                if windowless_n < windowless.len() {
                    let line = gfx.starts().last_no_window_line.unwrap_or(0);
                    let band = gfx.copy_times();
                    let drawn = gfx.two_d().drawn();
                    let mut rects = [(0u16, 0u16, 0u32); 3];
                    for (o, r) in rects.iter_mut().zip(drawn) {
                        *o = (r.y, r.h, u32::from(r.w) * u32::from(r.h));
                    }
                    windowless[windowless_n] = (line, rects, drawn.len(), band);
                    windowless_n += 1;
                }
            }
            if flip_due.is_none()
                && let Some(at) = showing.take()
            {
                trail.answered(now_ms as u32);
                let total = rt::ticks().wrapping_sub(at) / 13 * 4;
                latency.add(total);
                let s = gfx.two_d().last;
                // A slow answer, taken apart (2026-10-14: one of 57 took
                // 101 ms on the device, every part's worst far less).
                // Not in the replay: a line mid-run is a card write in the loop (C59).
                if total > SLOW_ANSWER_US && (!REPLAY || LOOK_CHECK) {
                    let _ = writeln!(
                        RunLog,
                        "slow answer at {} ms: {total} us; its frame's CPU {last_frame_us} us, wait {} us, engine {} us; {} glyph atlases begun, {} glyphs and {} pictures uploaded; the engine's pixels {} copied, {} blended, {} text, {} converted, in {} blits; since the last answer the loop gave Bluetooth {} us (one pass at most {}) and Wi-Fi {} us (at most {})",
                        now_ms,
                        s.wait_us,
                        s.engine_us,
                        s.atlases,
                        s.glyphs,
                        s.images,
                        s.px_copy,
                        s.px_blend,
                        s.px_text,
                        s.px_convert,
                        s.blits,
                        radio_us.0,
                        radio_us.2,
                        radio_us.1,
                        radio_us.3
                    );
                }
                radio_us = (0, 0, 0, 0);
                engine_worst = engine_worst.max(s.engine_us);
                to_flip.add(s.engine_us);
                if burst.is_some() {
                    burst_engine.add(s.engine_us);
                }
            }

            // A press nothing answered within half a second, the loop still
            // running: one line naming it and the inputs before it (the
            // owner, 2026-11-14: "nothing was responding" left no line).
            // Not in the replay: a line mid-run is a card write (C59).
            if !REPLAY
                && let Some(e) = trail.ignored(
                    now_ms as u32,
                    shell.needs_frame()
                        || showing.is_some()
                        || pending.is_some()
                        || flip_due.is_some()
                        || gfx.busy(),
                )
            {
                let mut w = RunLog;
                let _ = w.write_str("input ignored: ");
                let _ = rp_today::trail::write_entry(&mut w, &e);
                let _ = w.write_str(" (no frame followed it); the last inputs: ");
                let _ = trail.write_last(&mut w);
                let _ = w.write_str(
                    "
",
                );
            }

            // The shell's own lines (R416: the keyboard's DONE and what
            // the program did with it).
            shell.take_log(|l| {
                let _ =
                    RunLog.write_str(core::str::from_utf8(l).unwrap_or("(log line not text)\n"));
            });

            // The clock: once a minute.
            // The PC's time over the dock link (R564): taken when ours is
            // 2 s or more off (a start from the card a day short, os-0009;
            // the crystal's drift), said when a minute or more.
            if let Some((utc, off)) = pc_time.take() {
                let want = (utc + i64::from(off) * 60) * 1000 - now_ms as i64;
                let off_by = want - clock_ms;
                if !clock_anchored || off_by.abs() >= 2_000 {
                    clock_anchored = true;
                    clock_owed = Some(clock::dock_anchor(utc, off, rp_hal_pxa27x::rtc::seconds()));
                }
                if off_by.abs() >= 2_000 {
                    clock_ms = want;
                    minute_shown = -1;
                    shell.set_utc_offset(off);
                    shell.set_clock_utc(utc - (now_ms / 1000) as i64);
                    if off_by.abs() >= 60_000 {
                        let _ = writeln!(
                            RunLog,
                            "clock: the PC's time over the dock link at {now_ms} ms: ours was {} s off",
                            -off_by / 1000
                        );
                    }
                }
            }
            let minute = (clock_ms + now_ms as i64).div_euclid(60_000);
            if minute != minute_shown {
                minute_shown = minute;
                let time: Time = clock::time_at(minute);
                shell.set_year(year_at(minute));
                shell.set_time(time);
                // A card that refused the organiser's writes: tried again
                // each minute.
                if let Some(s) = shell.pim()
                    && s.stalled()
                {
                    s.retry();
                }
                pages_check = true;
            }
            // Movement by itself (an entrance, a fling, a rebound) marks
            // what changed; it is drawn below, not counted as an answer.
            // What a program or desktop asked on its clock's step (a change
            // for the card, a place to open) is acted on with the buttons'
            // below, never dropped.
            let tick_act = match shell.tick(now_ms as u32) {
                a @ (Action::OpenProgram(_)
                | Action::Changed(_)
                | Action::Game(_)
                | Action::Recorder(_)) => a,
                _ => Action::Nothing,
            };

            // Buttons, as Windows Mobile programs see them.
            // The scan acknowledges the controller and takes its activity
            // latch with the held set, so a tap between two looks is
            // counted (key_events.missed), not lost.
            let key_event = keys_irq.take();
            let scan = keypad.scan();
            let pressed = scan.held;
            let mut back = false;
            // What a button asked for (an app to open), acted on with the
            // pen's below.
            let mut key_act = Action::Nothing;
            // A button that changed the screen: its answer is timed like a
            // touch's (the trail counted every button "no answer").
            let mut key_redraw = false;
            // The loop's own milliseconds (they wrap at 2^32, as the keys'
            // arithmetic does; the tick counter's divided fall back to 0
            // every 22 minutes, and a button held across that got no
            // repeat and no press-and-hold until let go: R200).
            // R763's music buttons (Windows Media Player's Settings >
            // Buttons): while a song is loaded, a program button the Music
            // app's Settings gave a music job does it, from any screen; its
            // own app otherwise. Read from the store as it is pressed.
            let mut media: Option<&'static [u8]> = None;
            let music_on = sound::with(|p| p.music.as_ref().is_some_and(|m| m.song.is_some()));
            key_events.update(now_ms as u32, scan, &mut |e| {
                let screen = shell.screen().name();
                // looked up only for a program button pressed with a song
                // loaded (never per pass: the music's own loop)
                let place = match key_of(e.vk) {
                    Some(Key::Calendar) => 5,
                    Some(Key::Contacts) => 6,
                    Some(Key::Record) => 7,
                    _ => 0,
                };
                let mut buttons = [0u8; 8];
                if music_on
                    && place > 0
                    && let Some(s) = shell.pim()
                {
                    let _ = rp_app::menu::load_from(s, b"Music", &mut buttons);
                }
                let job = buttons[place];
                if music_on && job > 0 {
                    if e.kind == Kind::Down {
                        media = Some(match job {
                            1 => b"pause",
                            2 => b"next",
                            3 => b"back",
                            _ => b"stop",
                        });
                    }
                    return;
                }
                match key_of(e.vk) {
                    Some(k) if matches!(e.kind, Kind::Down | Kind::Repeat) => {
                        trail.push(now_ms as u32, rp_today::trail::What::Key(k.name()), screen);
                        input_ms = now_ms;
                        match shell.input(Input::Key(k)) {
                            Action::BackToLoader => back = true,
                            a @ (Action::OpenProgram(_)
                            | Action::Changed(_)
                            | Action::Game(_)
                            | Action::Recorder(_)) => key_act = a,
                            Action::Redraw => key_redraw = true,
                            _ => {}
                        }
                    }
                    None if e.kind == Kind::Down => {
                        trail.push(now_ms as u32, rp_today::trail::What::Unused(e.vk), screen);
                    }
                    _ => {}
                }
            });
            if key_event {
                keys_irq.done();
            }
            if let Some(w) = media {
                sound::with(|p| sound::bt(|bt| music_button(w, p.music, card, bt, now_ms as u32)));
            }
            // A bonded Bluetooth keyboard, mouse or controller (ADR-0033,
            // R667): at most one packet a pass, its actions as a button's;
            // the Wireless app's asks and the radio's answers. Out of
            // main's frame (`bt_pass`): in it, R667 grew main by 1.8 KB and
            // the OS's deepest path past the stack rule.
            // (R779 M1b-3: Bluetooth's lock held only around its work)
            sound::bt(|bt| {
                if let Some(b) = bt {
                    let c = match audio.as_mut() {
                        Some(a) => a.board_mut().cpld.as_mut(),
                        None => spare_cpld.as_mut(),
                    };
                    let t0 = rt::ticks();
                    let got = bt_pass(b, shell, &gpio, c, card, now_ms as u32);
                    let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
                    radio_us.0 = radio_us.0.saturating_add(us);
                    radio_us.2 = radio_us.2.max(us);
                    if got.input {
                        input_ms = now_ms;
                    }
                    back |= got.back;
                    if let Some(a) = got.act {
                        key_act = a;
                    }
                    key_redraw |= got.redraw;
                    if b.port.is_some() {
                        let at = shell.pointer();
                        let (engine, mem) = gfx.two_d().parts();
                        bt_pointer(b, at, &mut engine.regs, mem);
                    }
                }
            });
            // The battery (R707): read once a minute in steps, logged, the
            // status bar's gauge and the low notice.
            {
                let c = match audio.as_mut() {
                    Some(a) => a.board_mut().cpld.as_mut(),
                    None => spare_cpld.as_mut(),
                };
                if let Some(c) = c {
                    use rp_drv_battmeter::{MUX_BITS, MUX_REG};
                    let got = gauge.pass(
                        now_ms,
                        &mut |m| {
                            let was = c.shadow(MUX_REG) & MUX_BITS;
                            c.clear(MUX_REG, MUX_BITS);
                            c.set(MUX_REG, m & MUX_BITS);
                            was
                        },
                        &mut |cmd| pen::raw(cmd),
                    );
                    // A reading no running X51v's battery can give is no
                    // reading (R750): said once in the log and passed by,
                    // never taken as "empty" (the face with the light off).
                    let got = got.filter(|r| batt_real(*r, &mut batt_odd));
                    if let Some(r) = got {
                        let level = fuel.reading(r.mv, r.ma, r.docked(), now_ms);
                        batt_log(r, &fuel, now_ms);
                        let was = heat;
                        heat = heat.judge(&r);
                        heat_log(&r, was, heat);
                        battery_rate(&gpio, heat.cut, &mut rate_was);
                        shell.set_battery_hot(heat.hot);
                        // Empty (R707): said and on the card at once, so a
                        // battery that dies after this still leaves its log.
                        if level == 0 && !r.docked() && !shell.battery_empty() {
                            let _ = writeln!(
                                RunLog,
                                "battery: empty at {} mV at rest",
                                fuel.ocv(r.mv, r.ma)
                            );
                            rp_hal_x51v::cardsink::flush();
                        }
                        shell.set_battery(rp_shell::Battery {
                            mv: u16::try_from(r.mv).unwrap_or(u16::MAX),
                            docked: r.docked(),
                            level,
                        });
                    }
                }
            }
            // Wi-Fi (R681): its asks, the scan's channel, the session.
            if let Some(w) = wifi.as_mut() {
                let c = match audio.as_mut() {
                    Some(a) => a.board_mut().cpld.as_mut(),
                    None => spare_cpld.as_mut(),
                };
                let t0 = rt::ticks();
                if sound::bt(|bt| wifi_pass(w, bt, shell, &gpio, c, card, now_ms)) {
                    key_redraw = true;
                }
                let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
                radio_us.1 = radio_us.1.saturating_add(us);
                radio_us.3 = radio_us.3.max(us);
            }
            // the two radios on one band (R673): each told of the other,
            // once per change (Bluetooth's commands sent from its poll)
            sound::bt(|mut bt| {
                if let Some(b) = bt.as_deref_mut() {
                    let air = wifi.as_deref().and_then(crate::oswifi::Wifi::air);
                    b.svc.wifi_air(air);
                    if b.port.is_none() {
                        b.air_logged = None;
                    } else if b.svc.wifi_told() && b.air_logged != Some(air) {
                        b.air_logged = Some(air);
                        // None: Wi-Fi off; Some(0): on, no channel; Some(c)
                        let _ = writeln!(RunLog, "bluetooth: told Wi-Fi {air:?} at {now_ms} ms");
                    }
                }
                if let Some(w) = wifi.as_mut() {
                    w.bluetooth(bt.as_deref().is_some_and(|b| b.port.is_some()));
                }
                // The headset's sound (M6b): the chime's frames due, sent.
                if let Some(b) = bt.as_deref_mut() {
                    hs_pass(b, now_ms as u32);
                }
            });
            if SOUND_TEST {
                sound_test(
                    &mut sound_step,
                    now_ms as u32,
                    card,
                    &mut card_tried,
                    &mut back,
                );
            }
            // The music (R708): the song's blocks due, read, decoded, sent.
            // The headset when one is connected, else the speaker (R755).
            // (R779 M1b-2: its parts held from the sound thread meanwhile)
            sound::with(|p| {
                sound::bt(|mut bt| {
                    let sound::Parts {
                        music,
                        dma: audio_dma,
                        ring,
                    } = p;
                    if let Some(m) = music.as_mut() {
                        // R763's sleep timer: the music faded down over its last
                        // 20 s (the volume's taper is in dB, so a straight ramp of
                        // its level is an even fade to the ear), then stopped
                        if let Some(t) = m.sleep_at {
                            let left = t.wrapping_sub(now_ms as u32);
                            m.sleep_left = left;
                            if left == 0 || left > 1 << 31 {
                                m.sleep_at = None;
                                m.stop("stopped by the sleep timer");
                                m.volume = m.sleep_volume.take().unwrap_or(m.volume);
                                if let Some(b) = bt.as_deref_mut() {
                                    b.hs_idle = Some(now_ms as u32);
                                    b.svc.music_rest();
                                }
                            } else if left < SLEEP_FADE_MS {
                                let full = *m.sleep_volume.get_or_insert(m.volume);
                                m.volume = full * left / SLEEP_FADE_MS;
                            }
                        }
                        // R778: the title bar's volume sheet: what it asked, then
                        // what is so (drawn only on a change)
                        while let Some(v) = shell.take_volume() {
                            match v {
                                rp_shell::volume::VolAct::Level(l) => {
                                    let l = u32::from(l.min(100));
                                    // a sleep timer's fade keeps it for the end
                                    match m.sleep_volume.as_mut() {
                                        Some(s) => *s = l,
                                        None => m.volume = l,
                                    }
                                    let _ = writeln!(
                                        RunLog,
                                        "music: volume {l} (the title bar) at {now_ms} ms"
                                    );
                                }
                                rp_shell::volume::VolAct::Speaker(keep) => {
                                    m.keep_speaker = keep;
                                    // off the headset mid-song: its stream rested,
                                    // the speaker's road takes the song on where it is
                                    if keep && let Some(b) = bt.as_deref_mut() {
                                        if m.pace.take().is_some() {
                                            b.hs_idle = Some(now_ms as u32);
                                            b.svc.music_rest();
                                        }
                                    }
                                    let _ = writeln!(
                                        RunLog,
                                        "music: playing on the {} (the title bar) at {now_ms} ms",
                                        if keep { "speaker" } else { "headset" }
                                    );
                                }
                            }
                        }
                        let linked = bt.as_deref().is_some_and(|b| b.port.is_some() && hs_up(b));
                        let hs = linked && !m.keep_speaker;
                        let level = m.sleep_volume.unwrap_or(m.volume).min(100) as u8;
                        shell.set_volume_state(level, linked, hs);
                        match (bt.as_deref_mut(), audio.as_mut().zip(audio_dma.as_mut())) {
                            (Some(b), sp) if hs => {
                                if m.spk.take().is_some()
                                    && let Some((_, dma)) = sp
                                {
                                    rp_hal_api::DmaRing::stop(dma);
                                }
                                music_pass(m, b, card, &mut card_tried, now_ms as u32);
                            }
                            (_, Some((a, dma))) => {
                                music_speaker(m, a, dma, ring, card, &mut card_tried);
                            }
                            _ if m.song.is_some() && !m.paused => {
                                m.stop("stopped: no headset and no speaker");
                            }
                            _ => {}
                        }
                    }
                })
            });
            // Today's Wireless card (R665): the radios as they are now.
            let cpld = match audio.as_mut() {
                Some(a) => a.board_mut().cpld.as_mut(),
                None => spare_cpld.as_mut(),
            };
            if sound::bt(|bt| {
                radios_pass(
                    shell,
                    wifi.as_deref(),
                    bt.as_deref(),
                    cpld,
                    &mut radio_light,
                    now_ms,
                )
            }) {
                key_redraw = true;
            }
            if key_redraw {
                pending.get_or_insert(rt::ticks());
            }

            // The pen: down and up are what the shell acts on.
            let pen_event = pen_irq.take() && !REPLAY;
            let read_at = rt::ticks();
            // (M4a) whether a sample came this pass, and how old it is
            let (mut pen_fed, mut pen_age_ms) = (true, 0u64);
            let (traced, raw) = if REPLAY {
                // A touch's samples one a pass, as the pen gives them; a
                // pause before the next touch, the pen up.
                let step = match replay.peek() {
                    Some(_) if now_ms < REPLAY_HOLD_MS => None,
                    Some(st) if st.wait_ms > 0 && !replay_touching => {
                        let until = *replay_until.get_or_insert(now_ms + u64::from(st.wait_ms));
                        if now_ms >= until {
                            replay_until = None;
                            replay.next()
                        } else {
                            None
                        }
                    }
                    Some(_) => replay.next(),
                    None => None,
                };
                match step {
                    Some(st) => {
                        // The real sample's work, its values not used.
                        let _ = z_touch.run(|| pen::convert());
                        if replay_touching && let Some(last) = replay_last {
                            period.add(read_at.wrapping_sub(last) / 13 * 4);
                        }
                        replay_last = Some(read_at);
                        replay_touching = st.sample.is_some();
                        let raw = st.sample.map(|s| rp_drv_tsc2046::RawTouch {
                            x: s.x,
                            y: s.y,
                            z1: s.z1,
                            z2: 0,
                        });
                        (None, raw)
                    }
                    None => (None, None),
                }
            } else if pen::on() {
                // R779 M4a: the thread's samples, one a pass, each with its
                // own time; none waiting is no sample (not a lift)
                match pen::next() {
                    Some((s, at)) => {
                        pen_age_ms = u64::from(rt::ticks().wrapping_sub(at) / TICKS_MS);
                        (s, s.map(|(r, _)| r))
                    }
                    None => {
                        pen_fed = false;
                        (None, None)
                    }
                }
            } else {
                let traced = if pen_event || filter.down() || pen::line_down() {
                    z_touch.run(|| pen::sample())
                } else {
                    None
                };
                (traced, traced.map(|(s, _)| s))
            };
            let sampled_at = rt::ticks();
            if raw.is_some() && !filter.down() {
                landed_ticks = Some(read_at);
            }
            irq_seen |= pen_event;
            // Whether a touch was in progress before this sample: its end
            // is recorded even when nothing was reported.
            let was_down = filter.down();
            let ev = if pen_fed {
                z_filter.run(|| {
                    filter.sample(
                        raw.map(|s| Sample {
                            x: s.x,
                            y: s.y,
                            z1: s.z1,
                        }),
                        (now_ms.saturating_sub(pen_age_ms) & 0xFFFF_FFFF) as u32,
                    )
                })
            } else {
                Pen::Nothing
            };
            // Which found this touch: the pen interrupt, or the idle check
            // of the line (diagnostics: touch went dead after a hold on the
            // device, as if the interrupt were missed). Counted once a
            // touch, when it lands (2026-10-14: counted per sample before
            // the landing, the light-pressure samples of 39 touches read as
            // 382 touches found).
            if !was_down && filter.down() {
                if irq_seen {
                    found_by_irq += 1;
                } else {
                    found_by_poll += 1;
                }
            }
            if raw.is_none() {
                irq_seen = false;
            }
            // The pen down this pass: the filter's, or a replayed touch's
            // (R777: the motion replay's drags read as pen up, so card
            // reads, face work and slices ran under them, and their frames
            // were graded against 30 fps instead of a finger's 60). Every
            // gate on the pen below reads this one.
            let pen_down = filter.down() || REPLAY_REALTIME && replay_touching;
            let map = |x: u16, y: u16| cal.to_screen(x, y, (W as u16, H as u16));
            // The recorder (2026-10-13): every sample while the pen is down,
            // with the filter's verdict, into the run log, so the filter is
            // tuned on the PC against the owner's real taps instead of on
            // the device by guesswork. Up to RECORD samples (~25 s). The
            // sample that ends a touch is recorded whether or not the touch
            // was reported (2026-10-14: a lift before the press left no
            // line, so the replay ran two touches together).
            if (!REPLAY || REPLAY_RECORD)
                && (raw.is_some() || ev != Pen::Nothing || was_down)
                && recorded < RECORD
            {
                recorded += 1;
                let what = match ev {
                    Pen::Nothing => 'n',
                    Pen::Down(..) => 'D',
                    Pen::Move(..) => 'M',
                    Pen::Hold(..) => 'H',
                    Pen::Up(..) => 'U',
                };
                let ms = (now_ms & 0xFFFF_FFFF) as u32;
                match traced {
                    // The replay's (`RP_TODAY_REPLAY_RECORD`): as long a
                    // line as a recording's, from the replayed values.
                    _ if REPLAY => {
                        let _ = match raw {
                            Some(s) => writeln!(
                                RunLog,
                                "R {ms} {} {} {} 0 {what} 0 0 0 0 0",
                                s.x, s.y, s.z1
                            ),
                            None => writeln!(RunLog, "R {ms} - - - - {what}"),
                        };
                    }
                    // Then X and Y had they settled 16 conversions (32
                    // kept; X's 32/64/128 columns 0 now that it settles
                    // 32): how short a sample could be, from recordings.
                    Some((s, t)) => {
                        let [x16, x32, x64, x128] = t.x.early;
                        let _ = writeln!(
                            RunLog,
                            "R {ms} {} {} {} {} {what} {x16} {x32} {x64} {x128} {}",
                            s.x, s.y, s.z1, s.z2, t.y.early[0]
                        );
                    }
                    None => {
                        let _ = writeln!(RunLog, "R {ms} - - - - {what}");
                    }
                }
            }
            // The align screen takes stable raw samples; everything else,
            // points.
            let screen = shell.screen().name();
            match ev {
                Pen::Down(rx, ry) if !shell.wants_raw() => {
                    let (x, y) = map(rx, ry);
                    trail.push(now_ms as u32, rp_today::trail::What::Down(x, y), screen);
                }
                Pen::Up(rx, ry) if !shell.wants_raw() => {
                    let (x, y) = map(rx, ry);
                    trail.push(now_ms as u32, rp_today::trail::What::Up(x, y), screen);
                }
                _ => {}
            }
            if !matches!(ev, Pen::Nothing) {
                input_ms = now_ms;
            }
            let act = if shell.wants_raw() {
                match ev {
                    Pen::Down(rx, ry) | Pen::Move(rx, ry) | Pen::Hold(rx, ry) => {
                        shell.input(Input::Raw { rx, ry })
                    }
                    Pen::Up(..) => shell.input(Input::RawUp),
                    Pen::Nothing => Action::Nothing,
                }
            } else {
                match ev {
                    Pen::Down(rx, ry) => {
                        let (x, y) = map(rx, ry);
                        shell.input(Input::PenDown { x, y })
                    }
                    Pen::Up(rx, ry) => {
                        let (x, y) = map(rx, ry);
                        shell.input(Input::PenUp { x, y })
                    }
                    // Lists follow the pen; swipes are measured as it goes.
                    Pen::Move(rx, ry) => {
                        let (x, y) = map(rx, ry);
                        burst_moves += 1;
                        shell.input(Input::PenMove { x, y })
                    }
                    Pen::Hold(..) | Pen::Nothing => Action::Nothing,
                }
            };
            // Latency: the first answer to a touch counts from the touch
            // itself (the landing and the filter included); anything later
            // in the same touch (a hold, a move, the lift) from its sample.
            let since = match ev {
                Pen::Down(..) => landed_ticks.unwrap_or(read_at),
                _ => read_at,
            };
            // The touch's share: from the landing to the filter's verdict.
            if matches!(ev, Pen::Down(..)) {
                settle.add(read_at.wrapping_sub(since) / 13 * 4);
            }
            if matches!(ev, Pen::Up(..)) || raw.is_none() {
                landed_ticks = None;
            }
            // A program button's app, when the pen asked for nothing; then
            // what the clock's step asked.
            let act = if act == Action::Nothing { key_act } else { act };
            let act = if act == Action::Nothing {
                tick_act
            } else {
                act
            };
            // The unattended game test: the first game as if its icon were
            // tapped, then the loader again once the desktop is back.
            let act = if act == Action::Nothing
                && now_ms >= 10_000
                && let Some(n) = auto_app.take()
            {
                let _ = writeln!(RunLog, "auto: opens app {n} at {now_ms} ms");
                auto_back_ms = Some(now_ms + 20_000);
                Action::OpenProgram(n)
            } else if act == Action::Nothing && auto_game && now_ms >= AUTO_GAME_S * 1000 {
                auto_game = false;
                let _ = writeln!(RunLog, "auto: the game test starts game 0 at {now_ms} ms");
                Action::Game(0)
            } else if act == Action::Nothing && auto_back_ms.is_some_and(|t| now_ms >= t) {
                let _ = writeln!(RunLog, "auto: back to the loader");
                Action::BackToLoader
            } else if act == Action::Nothing
                && let Some(n) = net.as_mut()
                && core::mem::take(&mut n.home)
            {
                if shell.dev_exit() {
                    let _ = writeln!(RunLog, "pc: RPCMD HOME, back to the loader");
                    Action::BackToLoader
                } else {
                    let _ = writeln!(RunLog, "pc: RPCMD HOME refused (not a development image)");
                    act
                }
            } else {
                act
            };
            match act {
                Action::BackToLoader => back = true,
                Action::Calibrated(c) => {
                    cal = c;
                    let _ = writeln!(
                        RunLog,
                        "calibrated: a {} b {} c {} d {} e {} f {} (screen = (a rx + b ry + c) / 65536, (d rx + e ry + f) / 65536)",
                        c.a, c.b, c.c, c.d, c.e, c.f
                    );
                    pending.get_or_insert(since);
                }
                Action::Redraw => {
                    pending.get_or_insert(since);
                }
                Action::WallpaperDepth { dithered } => {
                    // The frame in flight may be reading the wallpaper.
                    while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                    let t0 = rt::ticks();
                    let depth = if dithered { Depth::Rgb565 } else { Depth::Full };
                    rp_today::load_wallpaper(gfx.two_d(), wallpaper, depth, wall);
                    shell.set_wall_hue(wall.hue());
                    gfx.two_d().wallpaper_changed();
                    let _ = writeln!(
                        RunLog,
                        "compare: {WALL_NAME} at {}, {}: converted in {} us",
                        // Since ADR-0023's L1 the wallpaper is kept as
                        // RGB565: the other side is plain 16 bits (quality
                        // audit C48), no longer 32.
                        if dithered {
                            "16-bit dithered"
                        } else {
                            "16-bit plain (truncated)"
                        },
                        if shell.wallpaper_only() {
                            "wallpaper only"
                        } else {
                            "Today screen"
                        },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                    compare_frame = true;
                    pending.get_or_insert(since);
                }
                Action::OpenProgram(n) => {
                    // The slot and the file buffer are this program's now.
                    if shell.drop_behind() {
                        let _ = writeln!(
                            RunLog,
                            "carousel: the page behind Today let go for a program"
                        );
                    }
                    // Room for the app's moving lists before its first
                    // frame (R559: lent only on a refusal, each opening's
                    // first drag frame went by the 2D path, emu-apps).
                    // Android trims what isn't on screen as an app comes to
                    // the front; ours lends Hourly's picture (not the page
                    // shown) when the pool can't hold the compose's 3 MiB.
                    let (free, largest) = gfx.pool_room();
                    if let Some(pc) = pc
                        && (free < 3 << 20 || largest < 1 << 20)
                        && shown_tab != Some(1)
                        && let Some((h, k)) = pages[1].take()
                    {
                        while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                        if gfx.free_picture(pc, h).is_ok() {
                            pages_lent |= 1 << 1;
                            pages_check = true;
                            list_rounds = 1;
                            let _ = writeln!(
                                RunLog,
                                "list: room made as an app opens at {now_ms} ms (the pool {free} bytes free, its largest block {largest}): the pages lent their pictures: {pages_lent:#05b} (Hourly 0b010)"
                            );
                        } else {
                            pages[1] = Some((h, k));
                        }
                    }
                    warm.card = None;
                    let programs = rp_today::program::PROGRAMS;
                    let ni = usize::from(n).min(programs.len() - 1);
                    let (name, stem) = programs[ni];
                    // R779 M5: kept warm, it carries on where it was (no
                    // card read, no layout) when it can.
                    if resume_warm(shell, n, name) {
                        open_slot = Some(ni);
                        serve_now = true;
                        pending.get_or_insert(since);
                        continue;
                    }
                    let prog_slot = &mut *prog_slots[ni];
                    let t0 = rt::ticks();
                    // what the press read ahead (M3b), the rest now
                    let mut pr = match pack_ahead.take() {
                        Some((i, r)) if i == ni => r,
                        other => {
                            pack_ahead = other;
                            rp_today::program::PackRead::new(stem)
                        }
                    };
                    let ahead = pr.read();
                    let read = card.as_mut().and_then(|(c, start)| {
                        rp_hal_x51v::cardsink::settle_sd();
                        pack_len(pr.finish(c, *start, prog_slot), stem, prog_slot.len())
                    });
                    let read_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
                    let at = prog_slot.as_ptr() as u32;
                    // Laid out where it was read (R548: no second buffer).
                    let loaded = read.map(|len| {
                        rp_today::program::load_in_place(prog_slot, len, at, prog_scratch)
                    });
                    let mut opening = rp_app::Opening::new(shell.today_days());
                    opening.intent = shell.take_intent();
                    opening.system = shell.system();
                    match loaded {
                        Some(Ok(entry)) => {
                            if !rt::call_program(entry as usize, prog_slot, &mut opening) {
                                opening_fault(&slots);
                                opening.program = None;
                            }
                            match opening.program.take() {
                                Some(p) => {
                                    let _ = writeln!(
                                        RunLog,
                                        "program: {name} read in {read_us} us ({} bytes, {ahead} of them read ahead on the press), loaded in {} us",
                                        read.unwrap_or(0),
                                        rt::ticks().wrapping_sub(t0) / 13 * 4 - read_us
                                    );
                                    shell.open_program_n(n, p);
                                    open_slot = Some(ni);
                                    serve_now = true;
                                }
                                None => {
                                    let _ = writeln!(
                                        RunLog,
                                        "program: {name} refused to open: the shell's shapes {:?}, the program's {:?}",
                                        opening.layout, opening.theirs
                                    );
                                    shell.tell("This app needs updating");
                                }
                            }
                        }
                        Some(Err(why)) => {
                            let _ = writeln!(RunLog, "program: {name} not loaded: {why:?}");
                            shell.tell("This app's file is damaged");
                        }
                        None => {
                            let _ = writeln!(RunLog, "program: {name}: no file on the card");
                            shell.tell("This app isn't on the card");
                        }
                    }
                    pending.get_or_insert(since);
                }
                Action::Recorder(r) => {
                    use rp_shell::recorder::RecAct;
                    // The frame in flight may be reading the card's buffers.
                    while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                    match r {
                        RecAct::Start => {
                            rec_start(&mut *recording, card, shell, now_ms, map_scratch, wallpaper);
                            // Every page drawn again into the recording
                            // (its pictures were made before it began),
                            // and no frame started from a screen kept
                            // before it.
                            if recording.live.is_some() {
                                for (_, k) in pages.iter_mut().flatten() {
                                    *k ^= 1;
                                }
                                pages_check = true;
                            }
                        }
                        RecAct::Stop => {
                            // The faces still owed read out whole first.
                            if let Some(rr) = ring3d.as_mut() {
                                rec_carousel(
                                    &mut *recording,
                                    card,
                                    rr,
                                    gfx,
                                    true,
                                    true,
                                    now_ms,
                                    map_scratch,
                                );
                            }
                            rec_stop(&mut *recording, card, shell, now_ms);
                        }
                        RecAct::Delete => rec_delete(&mut *recording, card),
                    }
                    pending.get_or_insert(since);
                }
                Action::Changed(c) => {
                    use rp_app::system::{Change, Desktop};
                    match c {
                        // The picture: the wallpaper loads again through
                        // the new curve (Settings > Display's contrast).
                        Change::Wallpaper(_)
                        | Change::DimAtNight(_)
                        | Change::Contrast(_)
                        | Change::Original(_) => sys.wall = true,
                        Change::OwnWallpaper(n) => sys.own = Some(n),
                        Change::Desktop(Desktop::Classic) => sys.load_desk = true,
                        // The apps' background: the next frame paints the
                        // one wanted (its key differs from the one up).
                        Change::Desktop(Desktop::Modern)
                        | Change::Motion(_)
                        | Change::Light(_)
                        | Change::BackdropStyle(_)
                        | Change::BackdropPerApp(_)
                        | Change::BackdropColor(_)
                        | Change::BackdropLightness(_)
                        | Change::LightLevel(_)
                        // The glass: each setting has art records of its
                        // own (the renderer keeps their corners by them),
                        // and the frost and the backdrops are lit again at
                        // a streak change (their keys hold the strength).
                        | Change::Glass(_)
                        | Change::Tint(_)
                        | Change::Streaks(_)
                        // Today's cards (R665): the slot draws them next
                        // frame; only kept.
                        | Change::Today(_)
                        // Which sounds the OS makes (R781): the shell's
                        // chimes read it; only kept.
                        | Change::Sounds(_)
                        // When the clock face takes over (R783): the
                        // shell's standby reads it; only kept.
                        | Change::Power(_)
                        // Which program each button opens (R783): the
                        // shell's buttons read it; only kept.
                        | Change::Buttons(_) => {}
                        // The sound's level and mute (R781): the shell
                        // asked them as the title bar does (taken below
                        // with its asks); the image keeps its own level.
                        Change::Volume(_) | Change::Mute(_) => {}
                    }
                    sys.save |= !matches!(c, Change::Volume(_) | Change::Mute(_));
                    log_system("changed", &shell.system());
                    pending.get_or_insert(since);
                }
                Action::Game(n) => {
                    shell.drop_behind();
                    warm.card = None;
                    // Game Mode (os-build.md O4b): the game's file read, the
                    // card log and the 2700G's queue settled (nothing may
                    // write into the shell's RAM once it is frozen: the
                    // audio ring only runs inside a chime's call, the card
                    // reads only inside this loop), then the kernel's call.
                    // It returns when the game has gone, the shell's RAM
                    // back byte for byte.
                    let games = rp_today::program::GAMES;
                    let rp_today::program::GamePort {
                        name,
                        stem,
                        large,
                        grants,
                        ..
                    } = games[usize::from(n).min(games.len() - 1)];
                    // The swap file first (the game's file buffer is
                    // its zeros' buffer the one time it is made).
                    if swap_place.is_none() {
                        swap_place = open_swap(card, cf, game_file);
                    }
                    // A recording still running goes on through the game
                    // (R570), or, if the hand-over can't be made, is saved
                    // before the game takes the machine (R561), the
                    // carousel's owed faces read out whole first either way.
                    if let Some(rr) = ring3d.as_mut() {
                        rec_carousel(
                            &mut *recording,
                            card,
                            rr,
                            gfx,
                            true,
                            true,
                            now_ms,
                            map_scratch,
                        );
                    }
                    if !rec_into_game(&mut *recording, card, now_ms) {
                        rec_stop(&mut *recording, card, shell, now_ms);
                    }
                    let t0 = rt::ticks();
                    // Into the megabytes the kernel keeps for games when
                    // it has them (the runner's PE is past the shell's own
                    // buffer, os-build.md O4c-7), else into that buffer.
                    let read = card.as_mut().and_then(|(c, start)| {
                        match rp_kernel_os::with_game_file(|buf| read_pack(c, *start, stem, buf)) {
                            Some(r) => r.map(|n| (n, true)),
                            None => read_pack(c, *start, stem, game_file).map(|n| (n, false)),
                        }
                    });
                    match read {
                        None => {
                            let _ = writeln!(RunLog, "game: {name}: no file on the card");
                            shell.tell("This game isn't on the card");
                        }
                        Some((len, lent)) => {
                            let read_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
                            let _ = writeln!(
                                RunLog,
                                "game: {name} read in {read_us} us ({len} bytes); Game Mode in"
                            );
                            // The 2700G lent (os-build.md O4c-7): the
                            // display's registers kept, the screen shown
                            // copied into the page layer's scratch (idle in
                            // a game), so the way back shows it at once.
                            while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                            let chip = gfx.lend(cpu.scratch().get_mut(..rp_graphics::SHOWN_WORDS));
                            // The shell's suspend: the 2700G's queue run
                            // dry (its uploads are DMA from the shell's
                            // RAM) and the card log on the card (a game
                            // that hangs the device leaves it).
                            let mut suspend = || {
                                while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                                rp_hal_x51v::cardsink::flush();
                                rt::check_in();
                                true
                            };
                            // Its resume: the shell's other devices were
                            // not the game's; the 2700G is taken back below,
                            // once the kernel has returned.
                            let mut resume = || rt::check_in();
                            // The "Game not responding" question: its look
                            // is still to be drawn (the shell is frozen
                            // while it is up, so the kernel's plane will
                            // show it); Power held 3 s closes the game.
                            let mut ask = |up: bool| {
                                let _ = writeln!(
                                    RunLog,
                                    "game: {name} {}",
                                    if up {
                                        "not responding (5 s with no system call)"
                                    } else {
                                        "responding again"
                                    }
                                );
                            };
                            // The unattended game test holds Power for the
                            // player after `AUTO_GAME_END_S`.
                            let auto_t0 = rt::ticks();
                            let mut power = || {
                                gpio.borrow_mut().read(POWER_GPIO)
                                    || (AUTO_GAME_S > 0
                                        && rt::ticks().wrapping_sub(auto_t0)
                                            // the OS timer wraps at 1,321 s:
                                            // capped so the product can't
                                            > AUTO_GAME_END_S.min(1_300) * 3_250_000)
                            };
                            let swap = swap_place.and_then(|(p, cf)| {
                                // (on CF the SD card's identity is unused)
                                let card = match card.as_ref().and_then(|(c, _)| c.sd_identity()) {
                                    Some(id) => id,
                                    None if cf != 0 => Identity {
                                        rca: 0,
                                        high_capacity: false,
                                        wide: false,
                                        blocks: 0,
                                    },
                                    None => return None,
                                };
                                Some(rp_kernel_os::Swap {
                                    lba: p.lba,
                                    blocks: p.blocks,
                                    card,
                                    cf,
                                })
                            });
                            // M7b: a playing headset's stream handed to
                            // the game (the runner's sound goes there).
                            let mut handed = [0u8; rp_bt::handover::LEN];
                            // the game has the headset's stream: the song ends
                            sound::with(|p| {
                                if let Some(m) = p.music.as_mut() {
                                    m.stop("stopped for the game");
                                }
                            });
                            // (R779 M1b-2) the sound thread parked: the
                            // shell's RAM, its stack too, is frozen next
                            if !sound::park() {
                                let _ = writeln!(
                                    RunLog,
                                    "sound: its thread didn't park before the game"
                                );
                            }
                            if !pen::park() {
                                let _ =
                                    writeln!(RunLog, "pen: its thread didn't park before the game");
                            }
                            if !crate::storage::park() {
                                let _ = writeln!(
                                    RunLog,
                                    "storage: its worker didn't park before the game"
                                );
                            }
                            let handed_len =
                                sound::bt(|bt| bt.map_or(0, |b| hs_to_game(b, &mut handed)));
                            let (outcome, costs) =
                                rp_kernel_os::run_game(&mut rp_kernel_os::Game {
                                    image: if lent {
                                        rp_kernel_os::GameImage::Lent(len)
                                    } else {
                                        rp_kernel_os::GameImage::Bytes(&game_file[..len])
                                    },
                                    large,
                                    grants,
                                    suspend: &mut suspend,
                                    resume: &mut resume,
                                    ask: &mut ask,
                                    power_held: &mut power,
                                    swap,
                                    handed: &mut handed[..handed_len],
                                });
                            if handed_len > 0 {
                                sound::bt(|bt| {
                                    if let Some(b) = bt {
                                        hs_from_game(b, &handed[..handed_len], now_ms as u32);
                                    }
                                });
                            }
                            sound::resume();
                            crate::storage::resume();
                            pen::resume();
                            // (M4a) samples from before the game are stale
                            while pen::next().is_some() {}
                            log_game(name, &outcome, &costs);
                            swap_judged(&mut swap_place, &costs);
                            rec_after_game(&mut *recording, now_ms);
                            if AUTO_GAME_S > 0 {
                                auto_back_ms = Some(now_ms + 15_000);
                            }
                            // The card as the kernel started it again after
                            // the game (which may have given it another
                            // address): driven as it is from now on.
                            if let Some(id) = costs.card {
                                *card = match card.take() {
                                    Some((Card::Sd(c), start)) => {
                                        Some((Card::Sd(SdCard::adopt(c.into_inner(), id)), start))
                                    }
                                    other => other,
                                };
                            }
                            keep_claims(card, "after the game");
                            // Whatever was pressed meanwhile was the game's.
                            let _ = pen_irq.take();
                            // The brightness's backlight written again.
                            backlight_on = 0;
                            // The 2700G back: the last screen shown at once,
                            // the display's registers put back, every copy
                            // in its memory made again when next needed.
                            let t0 = rt::ticks();
                            let px = cpu.scratch();
                            let regs = gfx.take_back(&chip, px.get(..rp_graphics::SHOWN_WORDS));
                            px.fill(0);
                            rp_today::load_wallpaper(gfx.two_d(), wallpaper, Depth::Rgb565, wall);
                            shell.set_wall_hue(wall.hue());
                            gfx.two_d().wallpaper_changed();
                            wall_id += 1;
                            gfx.two_d().wallpaper_is(wall_id);
                            // The pages' pictures: made again (lent, as to
                            // the radar), the one on the layer in place.
                            for i in 0..3 {
                                if shown_tab == Some(i as u8) {
                                    page_light[i] = None;
                                } else if let (Some(pc), Some((h, _))) = (pc, pages[i].take()) {
                                    let _ = gfx.free_picture(pc, h);
                                    pages_lent |= 1 << i;
                                }
                            }
                            pages_check = true;
                            window_key = None;
                            ahead_for = None;
                            if band_pool.total() > 0 || radar_job.is_some() {
                                banded = None;
                                radar_job = None;
                                for f in 0..rp_weather::radar::PAST {
                                    rain_store.set_composed(f, None);
                                }
                                shell.set_radar_ready(0);
                                for h in band_pool.take_pics().into_iter().flatten() {
                                    let _ = gfx.free_picture(rc, h);
                                }
                            }
                            shell.chip_memory_lost();
                            let _ = writeln!(
                                RunLog,
                                "game: the 2700G back: {regs} display registers put back, the last screen shown, its copies made again from RAM in {} us",
                                rt::ticks().wrapping_sub(t0) / 13 * 4
                            );
                            if let rp_kernel_os::Outcome::Refused(_) = outcome {
                                shell.tell("This game didn't start");
                            }
                        }
                    }
                    // The game's result on the card at once (refused or
                    // run: the line a person asks about first).
                    rp_hal_x51v::cardsink::flush();
                    pending.get_or_insert(since);
                }
                Action::Nothing => {}
            }

            // The replay's end: every step taken, every answer on the screen.
            if REPLAY
                && replay.peek().is_none()
                && showing.is_none()
                && pending.is_none()
                && !shell.needs_frame()
            {
                let (n, median, worst) = latency.summary();
                let (sn, smedian, sworst) = settle.summary();
                let (_, qmedian, qworst) = queueing.summary();
                let (_, fmedian, fworst) = to_flip.summary();
                let (pn, pmedian, pworst) = period.summary();
                let _ = writeln!(
                    RunLog,
                    // Every number named in full: the ratchet names each
                    // by the words before it (`cargo xtask perf`).
                    "TR touch replay{}: touch to flush median Some({median}), touch to flush worst Some({worst}); \
                     landing to verdict median Some({smedian}), landing to verdict worst Some({sworst}); \
                     frame and queueing median Some({qmedian}), frame and queueing worst Some({qworst}); \
                     queue to flip median Some({fmedian}), queue to flip worst Some({fworst}); \
                     pen-down period median Some({pmedian}), pen-down period worst Some({pworst}) \
                     (us; {n} answered, {sn} presses, {pn} periods)",
                    if REPLAY_RECORD {
                        " with the recorder"
                    } else {
                        ""
                    }
                );
                back = true;
            }

            if back && LOOK_CHECK {
                let _ = writeln!(
                    RunLog,
                    "look check: {look_wrong} wrong; right: dark on pages 0-3 {:?}, light on pages 0-3 {:?}; {look_unknown} passes unknown (too few points agreeing)",
                    look_seen[0], look_seen[1]
                );
            }
            // A reminder has come up: its chime, once (two rising notes
            // that ring like a small bell, 0.68 s; the loop waits for it,
            // the watchdog fed). Windows Mobile plays a wave file through
            // its mixer; ours makes the notes as they go out, in the
            // speaker's loudest band, no file and no mixer
            // (rp_audio::chime).
            // A headset streaming takes the chime (M6b): the speaker stays
            // quiet, as a phone's does with headphones in.
            let sound_now = shell.take_chime();
            let sound_now = sound::bt(|bt| match (sound_now, bt) {
                (Some(sound), Some(b)) if hs_up(b) => {
                    let level = (u32::from(CHIME_AMPLITUDE) * u32::from(sound.level.clamp(1, 100))
                        / 100)
                        .max(1) as u16;
                    let _ = writeln!(
                        RunLog,
                        "sound: tone {} at {}% to the headset at {now_ms} ms",
                        sound.tone, sound.level
                    );
                    hs_chime(b, usize::from(sound.tone), level, now_ms as u32);
                    None
                }
                (s, _) => s,
            });
            if let Some(sound) = sound_now
                && let Some(a) = audio.as_mut()
            {
                sound::with(|p| {
                    let Some(dma) = p.dma.as_mut() else {
                        return;
                    };
                    let ring = &mut *p.ring;
                    let rate = rp_audio::LINK_RATE.hz();
                    let t0 = rt::ticks();
                    // The alert's own tone at its level (an alarm rises from a
                    // fifth to full over 30 s, R411), under the image's level.
                    let level = (u32::from(CHIME_AMPLITUDE) * u32::from(sound.level.clamp(1, 100))
                        / 100)
                        .max(1) as u16;
                    let tone = &rp_audio::chime::TONES[usize::from(sound.tone).min(5)];
                    // R620: the recording's sound, rebuilt by LegacySync (3
                    // bytes; through the recorder's one shared path, no copy
                    // of its own)
                    let [lo, hi] = level.to_le_bytes();
                    let what = [sound.tone.min(5), lo, hi];
                    rec_event(
                        &mut *recording,
                        card,
                        now_ms,
                        rp_capture::event::SOUND,
                        &what,
                    );
                    let mut chime = rp_audio::chime::Chime::new(tone, rate, level);
                    let frames = chime.frames();
                    let played = a
                        .play(
                            dma,
                            ring,
                            &mut chime,
                            frames,
                            &mut rt::ticks,
                            3_250_000 / 5,
                            &mut rt::check_in,
                        )
                        .is_ok();
                    let _ = writeln!(
                        RunLog,
                        "sound: tone {} at {}% {} at {now_ms} ms, {} us in all",
                        sound.tone,
                        sound.level,
                        if played { "played" } else { "FAILED" },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                });
            }
            // (The codec sleeps once it has been quiet its idle time.)
            // (Not while a song plays on the speaker, R755.)
            if let Some(a) = audio.as_mut()
                && !sound::with(|p| p.music.as_ref().is_some_and(|m| m.spk.is_some()))
            {
                a.idle();
            }
            if back {
                // A recording still running saved first (R561: the owner's
                // run os-0009 left by Start > Back to loader with one
                // running, and it was lost): every way out finishes it,
                // the carousel's owed faces read out whole first.
                if let Some(rr) = ring3d.as_mut() {
                    rec_carousel(
                        &mut *recording,
                        card,
                        rr,
                        gfx,
                        true,
                        true,
                        now_ms,
                        map_scratch,
                    );
                }
                rec_stop(&mut *recording, card, shell, now_ms);
                // A song still playing: its counts in the log (R753: kit
                // os-0024's song was never stopped, so none were written).
                sound::with(|p| {
                    if let Some(m) = p.music.as_mut() {
                        m.stop("stopped: the run ended");
                    }
                });
                // Bluetooth powered down by Dell's sequence (the radio was
                // off when the OS started it), the pointer gone.
                sound::bt(|bt| {
                    if let Some(b) = bt {
                        let (engine, mem) = gfx.two_d().parts();
                        bt_pointer(b, None, &mut engine.regs, mem);
                        let c = match audio.as_mut() {
                            Some(a) => a.board_mut().cpld.as_mut(),
                            None => spare_cpld.as_mut(),
                        };
                        if let Some(c) = c {
                            bt_power(b, false, &gpio, c, card);
                        }
                        let _ = writeln!(
                            RunLog,
                            "bluetooth: {} reports read; powered down ({} of what the sound thread read didn't fit its queue)",
                            b.svc.reports, b.queue_lost
                        );
                    }
                });
                // Wi-Fi left and powered down (it is back on at the
                // switch)
                if let Some(w) = wifi.as_mut()
                    && w.on()
                {
                    let c = match audio.as_mut() {
                        Some(a) => a.board_mut().cpld.as_mut(),
                        None => spare_cpld.as_mut(),
                    };
                    if let Some(c) = c {
                        crate::oswifi::queue(rp_app::radio::Ask::WifiPower(false));
                        wifi_pass(w, None, shell, &gpio, Some(c), card, now_ms);
                    }
                }
                // Sound down, the board's two bits as they were found.
                if let Some(mut a) = audio.take() {
                    let _ = a.down();
                    let c = a.board_mut().cpld.take();
                    rp_audio_x51v::put_back(c, audio_found);
                }
                let (n, median, worst) = latency.summary();
                let (stalls, fifo_full) = (gfx.two_d().stalls, gfx.two_d().fifo_full);
                let _ = writeln!(
                    RunLog,
                    "touch to flush: {n} answered, median {median} us, worst {worst} us \
                     (promise: 50 ms); {frames} frames, worst draw {draw_us_worst} us; pen line down without pressure {phantom} times; \
                     touches found by the interrupt {found_by_irq}, by the idle check {found_by_poll}; engine stalls {} (hangs, each a reset), \
                     frames dropped on a full FIFO {}; button taps missed between scans {}; the pen's thread: {} samples, {} moves dropped, at most {} held for a busy loop",
                    stalls,
                    fifo_full,
                    key_events.missed(),
                    pen::counts()[0],
                    pen::counts()[1],
                    pen::counts()[2]
                );
                let _ = writeln!(
                    RunLog,
                    "worst draw: {draw_us_worst} us at {} ms on {:?} page {}{}",
                    draw_worst_at.0,
                    draw_worst_at.1,
                    draw_worst_at.2,
                    if draw_worst_at.3 { ", moving" } else { "" }
                );
                let up = gfx.two_d().mem().stats();
                let _ = writeln!(
                    RunLog,
                    "uploads (R465): staged in SRAM {}; {} halves by DMA ({} words), {} words by the CPU, {} sends failed",
                    gfx.two_d().mem().staged(),
                    up.sent,
                    up.sent_words,
                    up.cpu_words,
                    up.failed
                );
                let _ = writeln!(
                    RunLog,
                    "3d check: {checks} checks of the 3D-composed lists, {check_tiles} tiles read, {check_wrong} unlike the CPU's reference (R471)"
                );
                // The list frames that went by the 2D path, by reason
                // (R571).
                if let Some(st) = gfx.compose_stats() {
                    let mut w = RunLog;
                    let _ = write!(
                        w,
                        "3d list: {} frames composed, {} by the 2D path:",
                        st.frames, st.skipped
                    );
                    for (name, n) in rp_graphics::compose::Why::NAMES.iter().zip(st.by) {
                        if n > 0 {
                            let _ = write!(w, " {name} {n},");
                        }
                    }
                    let _ = w.write_str(
                        "
",
                    );
                }
                let cm = gfx.commits();
                let _ = writeln!(
                    RunLog,
                    "plane path: {} commits (window moves and hand-offs), {} ending outside the plane window (lines 640-642), the last on line {:?}; {commits_busy} tried while the service was busy and tried again",
                    cm.done, cm.late, cm.last_line
                );
                let _ = writeln!(
                    RunLog,
                    "gpu frames: worst CPU queueing {queue_worst} us, worst wait for the previous frame and scan-out {wait_worst} us, worst queue-to-flip {engine_worst} us, background rebuilt {rebuilds} times, pictures not drawn {pics_missed}; flips waited for the blanking {}, slipped a refresh {}; copied behind the scan {}, flipped as large {}, flipped with no copy window {}; copy times {:?} us",
                    gfx.starts().flips_waited,
                    gfx.starts().flips_slipped,
                    gfx.starts().two_d_behind,
                    gfx.starts().flips_large,
                    gfx.starts().flips_no_window,
                    gfx.copy_times()
                );
                for (line, rects, n, band) in &windowless[..windowless_n] {
                    let _ = writeln!(
                        RunLog,
                        "windowless copy: at line {line}, {n} rectangles (top, rows, pixels) {:?}, the copies' band {band:?} us",
                        &rects[..(*n).min(3)]
                    );
                }
                // Typical values (medians) of each part of a tap's answer.
                for (name, l) in [
                    ("touch landing to the filter's verdict", &mut *settle),
                    ("shell frame + CPU queueing", &mut *queueing),
                    ("queue to flip (engine, polled every ms)", &mut *to_flip),
                ] {
                    let (n, median, worst) = l.summary();
                    let _ = writeln!(
                        RunLog,
                        "  {name}: {n} times, median {median} us, worst {worst} us"
                    );
                }
                let _ = writeln!(
                    RunLog,
                    "movement: {movements_quiet} more at 30 fps or better, or of a frame or two (not logged one by one); {repaints} bursts of repaints as content arrived, nothing moving (not movements)"
                );
                if slow_alike > 0 {
                    let _ = writeln!(
                        RunLog,
                        "slow frames: {slow_alike} more while moving, each like the one logged before it (worst {slow_alike_worst} us)"
                    );
                }
                if PROFILE {
                    for (name, z) in [
                        ("touch sample (SPI)", &z_touch),
                        ("touch filter", &z_filter),
                        ("shell frame (layout and draw list)", &z_shell),
                        ("compositor (2D queueing)", &z_compositor),
                    ] {
                        let _ = writeln!(RunLog, "PROFILE {name}: {}", z.tally.split());
                    }
                }
                // The organiser's changes still waiting reach the card
                // before the image leaves.
                if let (Some(files), Some((c, _))) = (org.as_ref(), card.as_mut())
                    && let Some(s) = shell.pim()
                {
                    rp_hal_x51v::cardsink::settle_sd();
                    let (n, _) = rp_today::organiser::save(&mut *c, files, s, 4096);
                    org_saved.0 += n as u32;
                }
                let _ = writeln!(
                    RunLog,
                    "organiser: {} records; the load read {} sectors in {} us; {} sectors saved (slowest {} us){}",
                    shell.pim().map_or(0, |s| s.len()),
                    org_load.0,
                    org_load.1,
                    org_saved.0,
                    org_saved.1,
                    if shell.pim().is_some_and(|s| s.dirty()) {
                        "; CHANGES NOT SAVED"
                    } else {
                        ""
                    }
                );
                if let Some(n) = net.as_mut() {
                    n.udc.disable();
                }
                before.restore(&mut gfx.two_d().parts().0.regs);
                rp_image::finish()
            }

            // The pictures (option C, docs/design/weather-rule0.md): the
            // default pack's file read from the card a piece a pass while
            // nothing moves and kept packed in RAM; a pick of another pack
            // reads its table from the card; the store keeps what the
            // screens show, each picture decoded at its size from the pack
            // shown, else from the default (a pulled card: no gap, no box).
            let still = !pen_down && !shell.animating() && !shell.needs_frame() && !gfx.busy();
            // The organiser's store (docs/design/pim-store.md), while
            // nothing moves: its load a piece a pass (32 KiB), then each
            // change's sectors one a pass, written in place. A save isn't
            // logged (a line mid-run is a card write in the loop, C59): the
            // totals are in the run's last lines.
            if still
                && let (Some(files), Some((c, _))) = (org.as_ref(), card.as_mut())
                && let Some(s) = shell.pim()
            {
                if !s.loaded() {
                    rp_hal_x51v::cardsink::settle_sd();
                    let t0 = rt::ticks();
                    org_load.0 += rp_today::organiser::load(&mut *c, files, s, org_buf);
                    org_load.1 += rt::ticks().wrapping_sub(t0) / 13 * 4;
                    if s.loaded() {
                        let n = s.len();
                        shell.pim_loaded();
                        let _ = writeln!(
                            RunLog,
                            "organiser: loaded, {n} records ({} sectors read in {} us)",
                            org_load.0, org_load.1
                        );
                    }
                } else if s.dirty() && !s.stalled() {
                    rp_hal_x51v::cardsink::settle_sd();
                    let t0 = rt::ticks();
                    let (n, failed) = rp_today::organiser::save(&mut *c, files, s, 1);
                    org_saved.0 += n as u32;
                    org_saved.1 = org_saved.1.max(rt::ticks().wrapping_sub(t0) / 13 * 4);
                    if failed && s.stalled() && !org_stall_logged {
                        org_stall_logged = true;
                        let _ = writeln!(
                            RunLog,
                            "organiser: the card refused three writes; the changes stay in RAM and are tried again each minute"
                        );
                    }
                }
            }
            // The open program's card question (rp_today::cardfiles: an
            // import's list of files, a file, an export written), answered
            // here with no dock, in the RAM pool while no network answer
            // is coming into it. Logged after the card is let go.
            // The card never waits for the dock (R407: run today-0015's
            // card lists and picture pieces waited out the PC's 20 s
            // timeouts): answered while a network question is out as long
            // as none of its answer is in the buffer yet (the port's bytes
            // wait in the controller while the card is read) and it isn't
            // the program's own.
            // Never while the carousel is up (R777: the motion replay's
            // lift ran 23.9 fps with 21.9 ms of card reads a frame, the
            // Music page held behind Today reading its art packs in the
            // passes the lifted ring stood still): its faces are already
            // drawn, so nothing there needs the card until it closes.
            let card_free = still
                && shell.carousel_view().is_none()
                && net.as_ref().is_none_or(|n| {
                    !n.waiting
                        || (n.hn == 0
                            && n.len.is_none()
                            && n.got == 0
                            && !n.ping
                            && !shell.program_asking())
                        || (n.ping && n.hn == 0)
                });
            // A program just opened has its kept answers before its first
            // frame (R541: a page's icons never pop in again); one not
            // kept is read from the card then, once.
            let mut serve = 16u8;
            loop {
                let asked = if card_free || serve_now {
                    shell.card_ask()
                } else {
                    None
                };
                // A page held behind Today (R504) settles once its questions
                // stop: passes with the card free and nothing asked.
                if shell.holds_behind() {
                    match (card_free, asked.is_some()) {
                        (true, false) => warm.quiet = warm.quiet.saturating_add(1),
                        (_, true) => warm.quiet = 0,
                        _ => {}
                    }
                }
                let Some((what, arg, len)) = asked else {
                    break;
                };
                if rp_today::askcache::AskCache::keeps(what)
                    && let Some(kept) = ask_cache.get(what, arg.get())
                {
                    shell.card_answer(true, kept);
                    serve -= 1;
                    if serve == 0 {
                        break;
                    }
                    continue;
                }
                {
                    if !card_tried {
                        card_tried = true;
                        *card = take_card();
                    }
                    let words = arg.get();
                    // R761 (os-0027's two watchdog resets, each log ending
                    // at the last question answered): each question said as
                    // it starts, a whole line (the card log takes a line once
                    // it ends), so a hang inside one names it.
                    let _ = writeln!(
                        RunLog,
                        "card files: {} {} asked",
                        core::str::from_utf8(what).unwrap_or("?"),
                        core::str::from_utf8(words).unwrap_or("?")
                    );
                    // Answered outside this function (R749: the loop's own
                    // body had grown past what its code can reach).
                    let answer = card_asked(
                        card,
                        song_info,
                        (what, words, len),
                        now_ms as u32,
                        net_buf,
                        map_scratch,
                        &mut |at, out| shell.program_body(at, out),
                    );
                    let _ = writeln!(
                        RunLog,
                        "card files: {} {} -> {}",
                        core::str::from_utf8(what).unwrap_or("?"),
                        core::str::from_utf8(words).unwrap_or("?"),
                        match answer {
                            Ok(_) => "done",
                            Err(e) => e,
                        }
                    );
                    // Kept for the next time it is asked (a write forgets all).
                    match (answer, what) {
                        (Ok(n), _) if rp_today::askcache::AskCache::keeps(what) => {
                            ask_cache.put(what, words, &net_buf[..n]);
                        }
                        (Ok(_), b"CARDPUT" | b"CARDKEEP" | b"CARDPICK") => ask_cache.clear(),
                        _ => {}
                    }
                    // A refusal's reason as its body (an app may say it).
                    match answer {
                        Ok(n) => shell.card_answer(true, &net_buf[..n]),
                        Err(e) => shell.card_answer(false, e.as_bytes()),
                    }
                }
                break;
            }
            serve_now = false;
            // The system's changes (O3), while nothing moves and the answer
            // buffer holds nothing of a network answer (the card asks'
            // rule): the wallpaper read and shown, Classic loaded, the
            // record kept (one sector in place).
            {
                let night_dim = shell.system().dim_at_night && shell.night();
                if night_dim != sys.dimmed {
                    sys.wall = true;
                }
            }
            if still
                && net.as_ref().is_none_or(|n| {
                    !n.waiting || (n.hn == 0 && n.len.is_none() && n.got == 0 && !n.ping)
                })
            {
                if sys.wall && backdrop_shown.is_none() {
                    sys.wall = false;
                    if !card_tried {
                        card_tried = true;
                        *card = take_card();
                    }
                    let s = shell.system();
                    let dim = s.dim_at_night && shell.night();
                    let t0 = rt::ticks();
                    let got = wall_into(card, s.wallpaper, net_buf, wallpaper);
                    if let Err(e) = got {
                        let _ =
                            wall_into(card, rp_app::system::Wallpaper::BuiltIn, net_buf, wallpaper);
                        shell.tell(match e {
                            "no card" | "not on the card" => "That wallpaper isn't on the card",
                            _ => "That wallpaper's file is damaged",
                        });
                    }
                    if dim {
                        rp_today::dim_wallpaper(wallpaper);
                    }
                    sys.dimmed = dim;
                    while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                    wall.set_picture(s.contrast, s.original);
                    if maker.set_look(s.contrast, s.original) {
                        keeper.remake();
                        // the kept pictures are the old look's
                        snap_key = None;
                    }
                    look_key = (s.contrast, s.original);
                    shell.set_dial(s.contrast, s.original);
                    rp_today::load_wallpaper(gfx.two_d(), wallpaper, Depth::Rgb565, wall);
                    shell.set_wall_hue(wall.hue());
                    gfx.two_d().wallpaper_changed();
                    wall_id += 1;
                    gfx.two_d().wallpaper_is(wall_id);
                    shell.wallpaper_changed();
                    let (k, n) = wall_tag(s.wallpaper);
                    let _ = writeln!(
                        RunLog,
                        "wallpaper: {k}{n}{}{} in {} us",
                        if dim { ", dimmed for the night" } else { "" },
                        match got {
                            Ok(()) => "",
                            Err(_) => " (refused: the built-in put back)",
                        },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                if let Some(n) = sys.own.take() {
                    if !card_tried {
                        card_tried = true;
                        *card = take_card();
                    }
                    let t0 = rt::ticks();
                    let made = match card.as_mut() {
                        Some((c, start)) => {
                            rp_hal_x51v::cardsink::settle_sd();
                            rp_today::ownwall::make(
                                &mut *c,
                                *start,
                                n,
                                net_buf,
                                own_acc,
                                wallpaper,
                                &mut map_scratch[..rp_today::cardfiles::SCRATCH],
                            )
                        }
                        None => Err("no card"),
                    };
                    let _ = writeln!(
                        RunLog,
                        "wallpaper: the card's picture {n} made the wallpaper: {} in {} us",
                        match made {
                            Ok(()) => "done",
                            Err(e) => e,
                        },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                    if made.is_err() {
                        shell.tell("That picture can't be made a wallpaper");
                    }
                    // Shown from the copy kept (or the one before, refused).
                    sys.wall = true;
                }
                if sys.load_desk && !shell.has_desk() {
                    sys.load_desk = false;
                    if !card_tried {
                        card_tried = true;
                        *card = take_card();
                    }
                    // Classic has no ring: no page behind it; the file
                    // buffer is the desktop's now.
                    shell.drop_behind();
                    warm.card = None;
                    let (name, stem) = rp_today::program::CLASSIC;
                    let t0 = rt::ticks();
                    let read = card
                        .as_mut()
                        .and_then(|(c, start)| read_pack(c, *start, stem, desk_slot));
                    let at = desk_slot.as_ptr() as u32;
                    let loaded = read.map(|len| {
                        rp_today::program::load_in_place(desk_slot, len, at, prog_scratch)
                    });
                    match loaded {
                        Some(Ok(entry)) => {
                            let mut opening = rp_app::Opening::new(shell.today_days());
                            opening.system = shell.system();
                            if !rt::call_program(entry as usize, desk_slot, &mut opening) {
                                opening_fault(&slots);
                                opening.desktop = None;
                            }
                            match opening.desktop.take() {
                                Some(d) => {
                                    shell.set_desktop(Some(d));
                                    shell.restore_desk(sys.desk.get());
                                    let _ = writeln!(
                                        RunLog,
                                        "desktop: {name} loaded in {} us ({} bytes)",
                                        rt::ticks().wrapping_sub(t0) / 13 * 4,
                                        read.unwrap_or(0)
                                    );
                                }
                                None => {
                                    let _ = writeln!(
                                        RunLog,
                                        "desktop: {name} refused to open: the shell's shapes {:?}, the program's {:?}",
                                        opening.layout, opening.theirs
                                    );
                                    shell.desktop_failed("Classic needs updating");
                                }
                            }
                        }
                        Some(Err(why)) => {
                            let _ = writeln!(RunLog, "desktop: {name} not loaded: {why:?}");
                            shell.desktop_failed("Classic's file is damaged");
                        }
                        None => {
                            let _ = writeln!(RunLog, "desktop: {name}: no file on the card");
                            shell.desktop_failed("Classic isn't on the card");
                        }
                    }
                    // Modern again after a refusal: kept so.
                    sys.save |= !shell.has_desk();
                }
                // The desktop's arrangement changed (an icon moved, its
                // widget or size): kept with the settings.
                // written in place (it writes only when it returns a
                // length): no 256-byte copy in main's frame, which sits
                // under every deepest call path (`cargo xtask stacks`)
                if let Some(n) = shell.desk_kept(&mut sys.desk.b) {
                    sys.desk.n = n.min(rp_app::desktop::KEEP) as u16;
                    sys.save = true;
                }
                // The look set from the shade or Weather settings: kept
                // with the system's settings (read after Weather settings'
                // at start).
                sys.save |= shell.system_owed();
                if sys.save {
                    sys.save = false;
                    if let (Some(k), Some((c, _))) = (sys.kept.as_mut(), card.as_mut()) {
                        rp_hal_x51v::cardsink::settle_sd();
                        let s = shell.system();
                        if let Err(e) = rp_today::syscard::save(&mut *c, k, &s, &sys.desk) {
                            let _ = writeln!(RunLog, "system: not kept: {e}");
                        }
                    }
                }
                // The dock's time as the card's anchor (R587): the next
                // start from the card carries it, not the staged file's.
                if let Some(a) = clock_owed.take() {
                    if !card_tried {
                        card_tried = true;
                        *card = take_card();
                    }
                    let kept = card.as_mut().is_some_and(|(c, start)| {
                        rp_hal_x51v::cardsink::settle_sd();
                        AnyVolume::mount(&mut *c, *start)
                            .ok()
                            .is_some_and(|mut vol| {
                                rp_today::cardread::with(|scratch| {
                                    vol.put("RPCLKA.PAK", &a, scratch).is_ok()
                                })
                            })
                    });
                    let _ = writeln!(
                        RunLog,
                        "clock: the dock's time kept with the real-time clock ({})",
                        if kept { "on the card" } else { "not written" }
                    );
                }
            }
            // (R777) never under an opening: replay 6's Weather Reveal
            // waited 1.6 s at its end while this file's pieces were read
            // (2,182 ms in all, its glide 430 ms of that)
            if still && !revealing && !shell.opening_app() && def_index.is_none() && !def_failed {
                if !card_tried {
                    card_tried = true;
                    *card = take_card();
                }
                let l = def_load.get_or_insert(FileLoad {
                    got: 0,
                    part: 0,
                    off: 0,
                    read_us: 0,
                    from_cf: false,
                });
                let t0 = rt::ticks();
                let out = &mut def_file[l.got..];
                let got = if l.from_cf {
                    cf.as_mut()
                        .and_then(|(c, start)| read_chunk(c, *start, *b"RPIC0", l.part, l.off, out))
                } else {
                    card.as_mut()
                        .and_then(|(c, start)| read_chunk(c, *start, *b"RPIC0", l.part, l.off, out))
                };
                l.read_us += rt::ticks().wrapping_sub(t0) / 13 * 4;
                let done = match got {
                    Some(0) => {
                        l.part += 1;
                        l.off = 0;
                        l.part > 25 || l.got == def_file.len()
                    }
                    Some(k) => {
                        l.got += k;
                        l.off += k as u64;
                        false
                    }
                    None => true,
                };
                if done {
                    let (got, from_cf) = (l.got, l.from_cf);
                    def_index = rp_today::PackIndex::read(&def_file[..got])
                        .filter(|i| i.file_len() as usize <= got);
                    def_failed = def_index.is_none();
                    maker.forget();
                    let _ = writeln!(
                        RunLog,
                        "icons: the default pack {} ({got} bytes from the {} card in {} us, kept in RAM)",
                        if def_failed { "not usable" } else { "read" },
                        if from_cf { "CF" } else { "SD" },
                        l.read_us,
                    );
                    def_load = None;
                    if def_failed && !from_cf {
                        // Not on the SD card: the CF card, if the loader
                        // left one attached.
                        *cf = take_cf_card();
                        if cf.is_some() {
                            def_failed = false;
                            def_load = Some(FileLoad {
                                got: 0,
                                part: 0,
                                off: 0,
                                read_us: 0,
                                from_cf: true,
                            });
                        }
                    }
                    if def_failed && NET {
                        // On neither card: the PC through the dock.
                        relay_got = Some(0);
                    }
                }
            }
            if let Some(at) = relay_got
                && !relay_failed
                && !shell.wants(rp_shell::Ask::Pack)
            {
                shell.want_pack(at as u32);
            }
            let want = shell.icon_pack();
            if want != pack_shown {
                chosen = None;
                // kept pictures from another pack: never shown for this one
                snap_key = snap_key.filter(|k| k.pack == want);
                if want != 0 {
                    if !card_tried {
                        card_tried = true;
                        *card = take_card();
                    }
                    let t0 = rt::ticks();
                    match card
                        .as_mut()
                        .and_then(|(c, start)| read_index(c, *start, want, stream_buf))
                    {
                        Some(i) => chosen = Some((want, i)),
                        None => shell.icon_pack_failed(),
                    }
                    let _ = writeln!(
                        RunLog,
                        "icons: pack {want} {} in {} us",
                        if chosen.is_some() {
                            "chosen: its table read"
                        } else {
                            "not on the card"
                        },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                pack_shown = chosen.map_or(0, |(n, _)| n);
                pages_check = true;
            }
            // The pictures are kept while the screen is still, and also
            // while only the living sky moves (rain, snow, the sky test):
            // then nothing is ever still on Today, and a picture the
            // screen wants was never made (the owner on the X51v,
            // 2026-11-15, run today-0146: the sky test's big picture made
            // only once he left Today, 40 s later). A decode is ~80 ms, so
            // under a moving sky one at most every 400 ms.
            let sky_gap = !still
                && shell.sky_live()
                && !pen_down
                && !gfx.busy()
                && now_ms.wrapping_sub(kept_moving_ms) >= 400;
            if sky_gap {
                kept_moving_ms = now_ms;
            }
            if still || sky_gap {
                // A new forecast's hours: Hourly's graph painted again.
                let t0 = rt::ticks();
                if rp_today::keep_graph(shell, pics, &mut graph_key) {
                    pages_check = true;
                    let _ = writeln!(
                        RunLog,
                        "graph: Hourly's line painted again in {} us",
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                let tag = match chosen {
                    Some((n, _)) => n,
                    None if def_index.is_some() => 0,
                    None => NOT_YET,
                };
                if !snap_tried && still {
                    snap_tried = true;
                    if !card_tried {
                        card_tried = true;
                        *card = take_card();
                    }
                    if let Some((k, n)) = snap_read(card, pack_shown, look_key, snap_file) {
                        (snap_key, snap_len) = (Some(k), n);
                    }
                }
                let t_pass = rt::ticks();
                let mut made = 0u32;
                let (worst, card_failed) = (&mut batch.worst, &mut batch.card_failed);
                let snap: Option<rp_today::snap::Snap<'_>> =
                    snap_key.and_then(|k| rp_today::snap::Snap::read(&snap_file[..snap_len], k));
                let hit = core::cell::Cell::new(false);
                let mut last_hit = false;
                // One picture a pass: a decode at size is ~70 ms on the
                // X51v (the option C run, 2026-10-31: four a pass held the
                // screen ~0.17 s), so a touch waits at most one. A kept
                // picture is a copy (~1 ms): they go in together.
                while made < 1 || (last_hit && made < 32) {
                    let def_file: &[u8] = def_file;
                    hit.set(false);
                    let k = keeper.step(shell, pics, tag, |size, i, p| {
                        // kept made (R706): straight into the store
                        if let Some(s) = snap
                            && let Some((w, h, px)) = s.get(size, i)
                            && let Some(pic) = p.alloc(w, h)
                        {
                            if p.write(pic, |o| rp_today::snap::copy_into(px, o)) {
                                hit.set(true);
                                return Some(pic);
                            }
                            p.free(pic);
                        }
                        let mut pic = None;
                        if let Some((n, idx)) = chosen
                            && !*card_failed
                        {
                            let buf = &mut *stream_buf;
                            let card = &mut *card;
                            let read_failed = core::cell::Cell::new(false);
                            pic = maker.make(n, &idx, size, i, p, |b| {
                                let got = card.as_mut().and_then(|(c, start)| {
                                    let out = buf.get_mut(..b.len as usize)?;
                                    let stem = [b'R', b'P', b'I', b'C', b'0' + n];
                                    read_span(c, *start, stem, u64::from(b.off), out)
                                        .then_some(&*out)
                                });
                                read_failed.set(got.is_none());
                                got
                            });
                            // The card gone mid-run: the rest from the
                            // default file, quietly. Only a read that
                            // failed says so: a full store (the old picture
                            // still in its slot until the keeper frees it)
                            // was taken for a gone card, and every pick
                            // showed the default pack's pictures (the
                            // owner's run, 2026-10-31).
                            *card_failed |= read_failed.get();
                        }
                        if pic.is_none()
                            && (chosen.is_none() || *card_failed)
                            && let Some(idx) = def_index
                        {
                            pic = maker.make(0, &idx, size, i, p, |b| {
                                def_file.get(
                                    b.off as usize..(b.off as usize).checked_add(b.len as usize)?,
                                )
                            });
                        }
                        let (a, b) = maker.last;
                        if pic.is_some() && a + b > worst.0 + worst.1 {
                            *worst = (a, b);
                        }
                        pic
                    });
                    if k == rp_today::Kept::Idle {
                        break;
                    }
                    made += 1;
                    last_hit = hit.get();
                    if last_hit {
                        batch.kept += 1;
                    }
                    match k {
                        rp_today::Kept::Made(..) => batch.made += 1,
                        rp_today::Kept::Missing(..) => batch.missing += 1,
                        _ => {}
                    }
                }
                let spent = rt::ticks().wrapping_sub(t_pass) / 13 * 4;
                if made > 0 {
                    pages_check = true;
                    batch.us += spent;
                    batch.passes += 1;
                } else if batch.passes > 0 {
                    // The batch done (the store holds what the screens
                    // show): one line for it, not one a pass (a line a
                    // pass filled the 64 KiB log, emu-today 2026-10-31).
                    if batch.made > 0 || batch.missing > 0 {
                        let _ = writeln!(
                            RunLog,
                            "icons: {} pictures made, {} missing (the pack lacks them, or no slot) in {} passes, {} us in all (slowest {} us: inflate {} us, shrink {} us; {} inflates so far; {} of {} slots){}",
                            batch.made,
                            batch.missing,
                            batch.passes,
                            batch.us,
                            batch.worst.0 + batch.worst.1,
                            batch.worst.0,
                            batch.worst.1,
                            maker.inflates,
                            pics.used(),
                            pics.slots(),
                            if batch.card_failed {
                                "; the card failed, the rest from the default"
                            } else {
                                ""
                            },
                        );
                        cards_line(shell, pics);
                    }
                    // Some made the long way: what the screens show kept
                    // made for the next start (R706), written a piece a
                    // pass while still.
                    if batch.made > batch.kept && matches!(snap_step, SnapStep::Idle) {
                        snap_step = SnapStep::Build;
                    }
                    batch = Batch::default();
                }
            }
            if still {
                snap_write(
                    &mut snap_step,
                    card,
                    shell,
                    pics,
                    pack_shown,
                    look_key,
                    snap_file,
                    &mut snap_key,
                    &mut snap_len,
                );
            }

            // What the owner sees, by time: each screen and Weather page
            // (the run log read against the eye's answers).
            let seen = (shell.screen(), shell.weather_page().0, shell.icon_pack());
            if seen != screen_logged {
                screen_logged = seen;
                let _ = writeln!(
                    RunLog,
                    "screen: {:?}, page {}, icon pack {} at {now_ms} ms",
                    seen.0, seen.1, seen.2
                );
                if seen.0 == rp_shell::Screen::Today {
                    cards_line(shell, pics);
                }
            }

            // The dock's dev relay: the port polled each pass; the shell's
            // next question sent when none is waiting, its answer read into
            // the RAM pool and handed back whole (weather-settings-build.md
            // "The dock link, version 2").
            if let Some(n) = net.as_mut() {
                n.udc.poll();
                // Closed before an answer (another program had the port,
                // `load` reading the log say): asked again on the next open.
                if n.waiting && !n.udc.host_open() {
                    // Said in the log: a question lost this way went
                    // without a word (run today-0014: "RPNET PHOTOS 0" at
                    // 528 s, then no program question for the rest of the
                    // run, R398).
                    let _ = writeln!(
                        RunLog,
                        "net: the port closed under the question at {now_ms} ms: asked again when it opens"
                    );
                    shell.net_retry();
                    n.reset();
                }
                // The link's ping (R406): nothing in flight and the relay not
                // heard for a while. Unanswered, the link is down within
                // `link::PING_TIMEOUT_MS` and the open program is told at once.
                if !n.waiting && n.udc.configured() && n.udc.host_open() && n.heard.ping_due(now_ms)
                {
                    let line = rp_today::link::PING;
                    n.out[..line.len()].copy_from_slice(line);
                    n.out_n = line.len();
                    n.out_at = 0;
                    n.waiting = true;
                    n.ping = true;
                    n.asked_ms = now_ms;
                }
                if !n.waiting
                    && n.udc.configured()
                    && n.udc.host_open()
                    && n.heard(now_ms)
                    && let Some(q) = shell.next_ask()
                {
                    let line = q.line();
                    n.out[..line.len()].copy_from_slice(line);
                    n.out_n = line.len();
                    if let Some(b) = q.body {
                        n.out[n.out_n..n.out_n + b.len()].copy_from_slice(&b);
                        n.out_n += b.len();
                    }
                    n.out_at = 0;
                    n.tile = q.tile;
                    n.pack = q.ask == rp_shell::Ask::Pack;
                    n.stream = q.stream;
                    n.streamed = 0;
                    n.waiting = true;
                    n.asked_ms = now_ms;
                    let _ = writeln!(
                        RunLog,
                        // (Quoted by hand: `{:?}` of a string brings the
                        // library's Unicode escape tables, 5 KB, into the
                        // image for a line of ASCII.)
                        "net: asked \"{}\" at {now_ms} ms",
                        core::str::from_utf8(q.logged()).unwrap_or("?").trim_end()
                    );
                }
                // What is left of the question, as the port takes it; then
                // a PUT's body, a piece at a time (zeros if the program's
                // ran short: the relay reads the length it was told).
                if n.out_at >= n.out_n && n.waiting && n.streamed < n.stream {
                    let room = n.out.len().min(n.stream - n.streamed);
                    let mut k = shell.program_body(n.streamed, &mut n.out[..room]);
                    if k == 0 {
                        n.out[..room].fill(0);
                        k = room;
                    }
                    n.streamed += k;
                    n.out_n = k;
                    n.out_at = 0;
                }
                if n.out_at < n.out_n {
                    n.out_at += n.udc.write(&n.out[n.out_at..n.out_n]);
                }
                // While an answer's body is arriving the pass stays with
                // the link (R472): the endpoint holds two 64-byte packets,
                // and a pass a millisecond took them alone (the loop's 1 ms
                // wait while asking), 128 bytes a millisecond: every large
                // answer ran at 117-120 KB/s (today-0010..0016, a map drawn
                // in 0.6 s on the PC arriving in 2.2 s). Read on until the
                // body is in, the link is quiet half a millisecond, or 4 ms
                // have gone (frames still go between passes).
                let burst_from = rt::ticks();
                let mut heard_at = burst_from;
                let mut chunk = [0u8; 64];
                loop {
                    let k = n.udc.read(&mut chunk);
                    if k == 0 {
                        let now = rt::ticks();
                        let arriving = n.waiting && n.len.is_some_and(|l| n.got < l);
                        if arriving
                            && now.wrapping_sub(heard_at) < NET_QUIET
                            && now.wrapping_sub(burst_from) < NET_BURST_MAX
                        {
                            continue;
                        }
                        break;
                    }
                    heard_at = rt::ticks();
                    for &b in &chunk[..k] {
                        // Between answers only the PC's own command line
                        // counts (a loader command from the PC on the same
                        // port, say, is dropped).
                        // While a ping waits too (with no relay the device
                        // pings nearly all the time): any line answers it.
                        if !n.waiting || n.ping {
                            n.home |= n.cmd.feed(b);
                            if !n.waiting {
                                continue;
                            }
                        }
                        match n.len {
                            None => {
                                if b == b'\n' {
                                    n.heard.answered(now_ms);
                                    // The ping's answer: the relay is there,
                                    // whatever it said (an older relay
                                    // refuses the word, and is there too).
                                    if n.ping {
                                        // With the PC's time (R564).
                                        pc_time = pc_time
                                            .or(rp_today::clock::from_ping(&n.header[..n.hn]));
                                        n.reset();
                                        continue;
                                    }
                                    // "RPNET <status> <length>"
                                    let h = core::str::from_utf8(&n.header[..n.hn]).unwrap_or("");
                                    let mut f = h.split(' ');
                                    let ok = f.next() == Some("RPNET") && f.next() == Some("200");
                                    let len = f.next().and_then(|l| l.parse::<usize>().ok());
                                    match (ok, len) {
                                        (true, Some(l)) if l <= net_buf.len() => n.len = Some(l),
                                        _ => {
                                            relay_failed |= n.pack;
                                            let _ =
                                                writeln!(RunLog, "net: the relay answered \"{h}\"");
                                            shell.net_answer(false, &[]);
                                            n.reset();
                                        }
                                    }
                                } else if n.hn < n.header.len() {
                                    n.header[n.hn] = b;
                                    n.hn += 1;
                                }
                            }
                            Some(l) if n.got < l => {
                                net_buf[n.got] = b;
                                n.got += 1;
                            }
                            Some(_) => {}
                        }
                    }
                }
                if let Some(l) = n.len
                    && n.got == l
                {
                    let before = *shell.forecast();
                    // A tile: decoded here into the map or its rain frame
                    // (the shell only moves on to the next).
                    if let Some((None, _, _)) = n.tile {
                        use rp_weather::mapcard::HEAD;
                        if l == 0 {
                            // The check of the card's map (R184 step 3): the
                            // relay's is the same.
                            let _ = writeln!(
                                RunLog,
                                "radar map: the card's is the relay's ({} ms to check)",
                                now_ms.wrapping_sub(n.asked_ms)
                            );
                            shell.net_answer(true, &[]);
                        } else {
                            // The place's map: its layers in one answer (R184),
                            // the first for the place or the relay's newer one
                            // (a card read under way stops), kept to write to
                            // the card in a later pass. Or the open program's
                            // map (prog_map.rs), kept the same way.
                            let prog = shell.layers_for_program();
                            let key = shell.layers_key();
                            let t0 = rt::ticks();
                            let got = match map_file.get_mut(HEAD..HEAD + l) {
                                Some(f) => {
                                    f.copy_from_slice(&net_buf[..l]);
                                    rp_weather::maplayers::unpack(f, map_layers)
                                }
                                None => Err(rp_weather::maplayers::Error::Room),
                            };
                            let _ = writeln!(
                                RunLog,
                                "radar map: the place's layers, {l} bytes, unpacked {got:?} in {} us",
                                rt::ticks().wrapping_sub(t0) / 13 * 4
                            );
                            layers_of = (got.is_ok() && !prog).then_some(MapOf::Place);
                            coloured = None;
                            if got.is_ok() {
                                kept.key = Some(key);
                                kept.len = l;
                                kept.crc = rp_weather::store::crc32(&map_file[HEAD..HEAD + l]);
                                kept.ram = Some(key);
                                kept.step = MapStep::Write { key, wait: true };
                            } else {
                                kept.key = None;
                                kept.ram = None;
                                kept.step = MapStep::Idle;
                            }
                            if prog && got.is_ok() {
                                shell.prog_map_layers(key, map_layers);
                            }
                            shell.net_answer(got.is_ok(), &[]);
                            if got.is_ok() && !prog {
                                shell.radar_map_in();
                            }
                        }
                    } else if let Some((Some(f), k, _)) = n.tile {
                        // Kept as it came (R184 step 2): decoded when its
                        // frame is composed. A frame's first tile starts it
                        // afresh.
                        let f = usize::from(f);
                        if filling != Some(f) {
                            rain_store.clear(f);
                            filling = Some(f);
                        }
                        let ok = rain_store.put(f, usize::from(k), &net_buf[..l]);
                        if !ok {
                            let _ = writeln!(
                                RunLog,
                                "radar: frame {f}'s tile {k} ({l} bytes) not kept: the rain's store is full ({} bytes held): asked again once, never shown dry",
                                rain_store.used()
                            );
                        }
                        shell.net_answer(true, &[]);
                        if !ok {
                            // Audit C97: never composed without its rain.
                            rain_store.clear(f);
                            shell.radar_forget(f as u8);
                        }
                    } else if n.pack {
                        // The default pack's next piece, kept where the
                        // card's copy would be; a short piece is its end.
                        let at = relay_got.unwrap_or(0);
                        let fits = def_file.get_mut(at..at + l);
                        let ok = fits.is_some();
                        if let Some(d) = fits {
                            d.copy_from_slice(&net_buf[..l]);
                            relay_got = Some(at + l);
                        }
                        shell.net_answer(ok, &[]);
                        if !ok || l < rp_weather::settings::PACK_CHUNK {
                            let got = relay_got.unwrap_or(0);
                            def_index = rp_today::PackIndex::read(&def_file[..got])
                                .filter(|i| ok && i.file_len() as usize <= got);
                            relay_failed = def_index.is_none();
                            relay_got = None;
                            maker.forget();
                            let _ = writeln!(
                                RunLog,
                                "icons: the default pack {} ({got} bytes from the PC through the dock, kept in RAM)",
                                if relay_failed { "not usable" } else { "read" },
                            );
                        }
                    } else {
                        shell.net_answer(true, &net_buf[..l]);
                        // A radar refresh kept frames by their time (P7).
                        if let Some(m) = shell.take_radar_moves() {
                            // Only the frame-to-row map moves: the kept PNGs
                            // and composed bands stay in their rows; the rows
                            // whose frame went give their band slots back
                            // (the bands first stop reading them).
                            let gone = rain_store.moved(&m);
                            if let Some(j) = radar_job.take() {
                                j.give_back(&mut band_pool);
                            }
                            banded =
                                banded.and_then(|b| m.iter().position(|&j| usize::from(j) == b));
                            if banded.is_none() {
                                if let Ok((a, n)) =
                                    show_bands(gfx, rc, &band_pool, None, &mut spans_shown)
                                {
                                    a[..n].iter().for_each(|&r| shell.redraw(r));
                                }
                            }
                            for r in 0..rp_weather::radar::PAST {
                                if gone & 1 << r != 0 {
                                    give_back(&mut band_pool, &mut rain_store.take_row(r));
                                }
                            }
                            filling = None;
                            let _ = writeln!(
                                RunLog,
                                "radar: {} frames kept by their time, the rest asked",
                                m.iter().filter(|&&j| j != u8::MAX).count()
                            );
                        }
                        // The forecast kept on the card (R155): its header
                        // in front of the same bytes.
                        if let Some(h) = shell.take_forecast_to_keep() {
                            keep_forecast(card, &mut card_tried, net_buf, l, &h, map_scratch);
                        }
                    }
                    let after = shell.forecast();
                    if *after != before {
                        pages_check = true;
                    }
                    let _ = writeln!(
                        RunLog,
                        "net: {l} bytes answered at {now_ms} ms ({} ms after asking){}",
                        now_ms.wrapping_sub(n.asked_ms),
                        if *after != before {
                            ", the forecast changed"
                        } else {
                            ""
                        }
                    );
                    n.reset();
                }
                // The ping unanswered: the relay isn't there (said once an
                // outage, by the link's line below).
                if n.waiting
                    && n.ping
                    && now_ms.wrapping_sub(n.asked_ms) > rp_today::link::PING_TIMEOUT_MS
                {
                    n.heard.lost();
                    n.reset();
                }
                // No answer in time: the shell decides what still matters.
                if n.waiting && now_ms.wrapping_sub(n.asked_ms) > NET_TIMEOUT_MS {
                    let _ = writeln!(RunLog, "net: no answer in {NET_TIMEOUT_MS} ms");
                    shell.net_answer(false, &[]);
                    n.reset();
                }
            }
            // The link's state for the open program: up, or down past the
            // grace (no relay yet, the cable out, no USB at all).
            let configured = net.as_ref().is_some_and(|n| n.udc.configured());
            // When the PC first took the port as a device (enumerated it):
            // runs today-0013 and today-0014 showed only "USB serial up"
            // and a first question at 329 s or never, with nothing to say
            // whether Windows never saw the port or no program opened it
            // (R398).
            if configured && !link_configured {
                link_configured = true;
                let _ = writeln!(RunLog, "net: the PC configured the port at {now_ms} ms");
            }
            // Up only while the relay is heard (R406), not from the port's
            // DTR alone.
            let link_up = configured
                && net
                    .as_ref()
                    .is_some_and(|n| n.udc.host_open() && n.heard(now_ms));
            if link_up {
                if link_down_since.take().is_some() {
                    let _ = writeln!(RunLog, "net: the link to the PC is up at {now_ms} ms");
                }
                link_said_down = false;
                shell.net_link(true);
            } else if now_ms.wrapping_sub(*link_down_since.get_or_insert(now_ms)) > LINK_GRACE_MS {
                if !link_said_down {
                    link_said_down = true;
                    let _ = writeln!(
                        RunLog,
                        "net: no relay heard at {now_ms} ms: the link is down"
                    );
                }
                shell.net_link(false);
            }

            // A look change (Settings' Appearance, or Auto at sunrise or
            // sunset): every page and the app's pictures are made again
            // ahead, while still, as for any change of their draw lists (run
            // r184s3c: none was asked, and the light page showed after the
            // switch to dark).
            // The standby screen (R136, ADR-0031 D2 rule 4: the screen as
            // good as off, background work only): turbo off while its face
            // is up, 208 MHz in place of 624 (R659's run power-0002: 6 mA
            // less asleep), back on at its wake. The 104 MHz point and the
            // 2700G's clocks stopped wait for their drivers' work (D5).
            // A song playing keeps turbo unless its codec measured light
            // enough for 208 MHz (`Player::light`, the probe's codec bench:
            // HE-AAC needs up to 132% of the CPU there, Opus 83%).
            let heavy_song = sound::with(|p| {
                p.music
                    .as_ref()
                    .is_some_and(|m| m.song.is_some() && !m.paused && !m.player.light())
            });
            let face =
                shell.on_standby() && shell.screen() != rp_shell::Screen::Program && !heavy_song;
            if face != standby_slow {
                standby_slow = face;
                if face {
                    turbo_was = rp_hal_pxa27x::clocks::read_clkcfg()
                        & rp_hal_pxa27x::clocks::clkcfg::T
                        != 0;
                    rp_hal_pxa27x::clocks::set_turbo(false);
                } else if turbo_was {
                    rp_hal_pxa27x::clocks::set_turbo(true);
                }
                let _ = writeln!(
                    RunLog,
                    "standby: {} at {now_ms} ms",
                    if face { "up" } else { "awake" }
                );
            }
            if let Some((b, found)) = backlight.as_mut() {
                let _ = found;
                // the standby screen's level while it is up (R136)
                let level = u32::from(shell.backlight_level());
                let want = rp_drv_pxa_pwm::duty_for(level, rp_drv_pxa_pwm::COUNTS);
                if want != backlight_on {
                    b.set_on(want);
                    backlight_on = want;
                    let _ = writeln!(
                        RunLog,
                        "look: the backlight {want} of {} counts on (brightness {level}%; Windows Mobile's was {found})",
                        rp_drv_pxa_pwm::COUNTS
                    );
                }
            }
            // The wallpaper's frost lit at the look's strength (R542): at
            // start and at every change of look, the engine idle.
            if !wall.lit_for(shell.streaks()) {
                while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                rp_today::frost_look(gfx.two_d(), wall, shell.streaks());
                shell.wallpaper_changed();
            }
            if shell.light() != last_light {
                last_light = shell.light();
                pages_check = true;
                let _ = writeln!(
                    RunLog,
                    "look: {} at {now_ms} ms: the pages and the app's pictures made again ahead",
                    if last_light { "light" } else { "dark" }
                );
            }

            // The place's radar map kept on the card (R184 step 3, way A):
            // looked for in the pass Radar asks for it (before the frame
            // list can answer), read a piece a pass beside the rain's asks,
            // unpacked a layer a pass, and the dock's written there once.
            kept_map_pass(
                shell,
                &mut kept,
                card,
                &mut card_tried,
                map_file,
                map_layers,
                map_scratch,
                &mut layers_of,
                &mut coloured,
                pen_down,
                now_ms,
            );

            // The radar's map under the page while Radar is open, the
            // wallpaper again after (the frame in flight may read it).
            // The real radar once its map is in: the frame shown blended
            // over it.
            // The living sky in the log (the owner, 2026-11-06: "it doesnt
            // do the animation at all"): when it starts or stops and why,
            // and while it runs its steps and moves: 5 s apart at first and
            // after any change of pace, doubling to 5 min while it holds.
            let sky = shell.sky_report();
            let key = (sky.live, sky.why, sky.test, sky.moving, sky.wmo, sky.cover);
            if sky_logged.map(|(k, _, _, _)| k) != Some(key) {
                let _ = writeln!(
                    RunLog,
                    "sky: {} (test {} {}; the weather shown {}; the sky drawn WMO {} cover {}%, the hero's words \"{}\") at {now_ms} ms",
                    if sky.live { "running" } else { sky.why },
                    sky.test,
                    sky.test_name,
                    if sky.moving {
                        "moves"
                    } else {
                        "has nothing that moves"
                    },
                    sky.wmo,
                    sky.cover,
                    sky.words
                );
                sky_logged = Some((key, now_ms, sky.steps, sky.moved));
                sky_log_gap = rp_today::logpace::FIRST_MS;
            } else if let Some((k, at, steps, moved)) = sky_logged
                && sky.live
                && now_ms.wrapping_sub(at) >= sky_log_gap
            {
                let pace = rp_today::logpace::per_minute(
                    sky.steps.wrapping_sub(steps),
                    now_ms.wrapping_sub(at),
                );
                sky_log_gap = rp_today::logpace::next_gap(sky_log_gap, sky_log_pace, pace);
                sky_log_pace = pace;
                let _ = writeln!(
                    RunLog,
                    "sky: {} steps, {} of them moved something, in {} ms",
                    sky.steps.wrapping_sub(steps),
                    sky.moved.wrapping_sub(moved),
                    now_ms.wrapping_sub(at)
                );
                sky_logged = Some((k, now_ms, sky.steps, sky.moved));
            }
            let real = shell.backdrop().and(shell.radar_real());
            let look = shell.backdrop();
            if real.is_some() {
                // The place's map: its layers coloured in the look shown
                // when either changed (Paper, Ink or Night from the same
                // layers: R184, way C), written once into the wallpaper;
                // the rain frames composed over it once each, a step a
                // pass, into band slots (R184 step 2), a loop step only
                // switching the wallpaper's bands to the frame shown.
                let changed = recolour(
                    MapOf::Place,
                    look,
                    layers_of,
                    &mut coloured,
                    map_layers,
                    radar_view_map,
                );
                let have = shell.radar_have();
                if changed || look != backdrop_shown {
                    // A new map or look: every composed frame is the old
                    // one's, given back (bands off first) and made again.
                    if let Ok((a, n)) = show_bands(gfx, rc, &band_pool, None, &mut spans_shown) {
                        a[..n].iter().for_each(|&r| shell.redraw(r));
                    }
                    banded = None;
                    if let Some(j) = radar_job.take() {
                        j.give_back(&mut band_pool);
                    }
                    for f in 0..rp_weather::radar::PAST {
                        give_back(&mut band_pool, &mut rain_store.take_composed(f));
                    }
                    no_band_room = false;
                    let t0 = rt::ticks();
                    if layers_of != Some(MapOf::Place) {
                        // The place's map failed: the map look's own water
                        // (dark water in the light look's Paper too, until
                        // R511's audit), never another place's map.
                        radar_view_map.fill(look.map_or(0xFF06_0E18, rp_weather::maplayers::water));
                        coloured = None;
                    }
                    rp_today::show_radar(gfx.two_d(), radar_view_map, None);
                    // Its window round the map (R214: this path never
                    // painted it).
                    rp_today::show_window(gfx.two_d(), shell.radar_window());
                    backdrop_shown = look;
                    let _ = writeln!(
                        RunLog,
                        "radar: the map into the wallpaper in {} us",
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                // A frame no longer in (fetched again, or a new list) is
                // given back, and its job dropped.
                if radar_job.is_some_and(|j| have & 1 << j.f == 0)
                    && let Some(j) = radar_job.take()
                {
                    j.give_back(&mut band_pool);
                }
                for f in 0..rp_weather::radar::PAST {
                    if have & 1 << f == 0 && rain_store.composed(f).is_some() {
                        if banded == Some(f)
                            && let Ok((a, n)) =
                                show_bands(gfx, rc, &band_pool, None, &mut spans_shown)
                        {
                            a[..n].iter().for_each(|&r| shell.redraw(r));
                            banded = None;
                        }
                        give_back(&mut band_pool, &mut rain_store.take_composed(f));
                        no_band_room = false;
                    }
                }
                // Room for the frames, once per opening (the owner's way A,
                // 2026-11-06): the pages not on screen give their pictures
                // back while Radar needs the room, Hourly's first (the
                // largest), the others only if that isn't enough; each is
                // made again when Radar closes. Phones and browsers drop
                // what isn't on screen the same way; here the pages' own
                // client gives them back (ADR-0027: no service eviction).
                // Only with the page layer off: a page lent while the layer
                // still showed one stopped the plane path from turning it
                // off, and Now stayed over the radar (run today-0055).
                if !bands_tried && have != 0 && gfx.layer().is_none() && !gfx.commit_pending() {
                    bands_tried = true;
                    while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                    for round in [&[1usize][..], &[0, 2][..]] {
                        if band_pool.total() >= rp_today::rain::SLOTS {
                            break;
                        }
                        if let Some(pc) = pc {
                            for &i in round {
                                if let Some((h, k)) = pages[i].take() {
                                    if gfx.free_picture(pc, h).is_ok() {
                                        pages_lent |= 1 << i;
                                    } else {
                                        pages[i] = Some((h, k));
                                    }
                                }
                            }
                        }
                        for h in band_pool.take_pics().into_iter().flatten() {
                            let _ = gfx.free_picture(rc, h);
                        }
                        take_band_pics(gfx, rc, &mut band_pool);
                    }
                    let _ = writeln!(
                        RunLog,
                        "radar: the pages lent their pictures for it: {pages_lent:#05b} (Hourly 0b010)"
                    );
                }
                // The frame to show composed first; the others behind it,
                // the newest first, while there are slots (never by giving
                // way: run today-0054's frames 1 and 2 took each other's
                // slots 83 times).
                let want = real.flatten().map(usize::from);
                let needed = |f: usize| have & 1 << f != 0 && rain_store.composed(f).is_none();
                if let Some(w) = want.filter(|&w| needed(w))
                    && radar_job.is_some_and(|j| j.f != w)
                    && let Some(j) = radar_job.take()
                {
                    j.give_back(&mut band_pool);
                }
                if radar_job.is_none() {
                    radar_job = want.filter(|&w| needed(w)).map(Job::new).or_else(|| {
                        (0..rp_weather::radar::PAST)
                            .rev()
                            .find(|&f| needed(f) && !no_band_room && band_pool.free() > 0)
                            .map(Job::new)
                    });
                }
                if let (Some(mut job), Some(l)) = (radar_job, look) {
                    while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                    let mut got = job_step(
                        gfx,
                        rc,
                        &mut band_pool,
                        &rain_store,
                        &mut job,
                        radar_view_map,
                        l,
                        &mut scratch,
                    );
                    // No slot for the frame on screen: one composed frame
                    // not shown gives way (one, then the next pass tries
                    // again); for one behind it, it waits for room.
                    if matches!(got, Err(rp_graphics::Error::NoMemory)) {
                        let victim = (Some(job.f) == want)
                            .then(|| {
                                (0..rp_weather::radar::PAST).find(|&j| {
                                    Some(j) != banded
                                        && rain_store
                                            .composed(j)
                                            .is_some_and(|c| c.slots.iter().any(Option::is_some))
                                })
                            })
                            .flatten();
                        match victim {
                            Some(j) => {
                                give_back(&mut band_pool, &mut rain_store.take_composed(j));
                                let _ = writeln!(
                                    RunLog,
                                    "radar: frame {j}'s bands given way for {}",
                                    job.f
                                );
                                got = Ok(false);
                            }
                            None => {
                                no_band_room = true;
                                let _ = writeln!(
                                    RunLog,
                                    "radar: no band slot for frame {} ({} of {} free): it waits",
                                    job.f,
                                    band_pool.free(),
                                    band_pool.total()
                                );
                            }
                        }
                    }
                    match got {
                        Ok(true) if job.bad => {
                            // Unreadable (audit C97): never shown dry.
                            job.give_back(&mut band_pool);
                            rain_store.clear(job.f);
                            radar_job = None;
                            shell.radar_forget(job.f as u8);
                        }
                        Ok(true) => {
                            let bands = job.comp.spans.iter().filter(|b| b.is_some()).count();
                            rain_store.set_composed(job.f, Some(job.comp));
                            radar_job = None;
                            let _ = writeln!(
                                RunLog,
                                "radar: frame {} composed over the map in {} us of steps ({} decoding, {} composing; {} us since it began; {bands} of {} bands rain; {} of {} band slots free; the rain's PNGs {} bytes)",
                                job.f,
                                job.decode_us + job.write_us,
                                job.decode_us,
                                job.write_us,
                                rt::ticks().wrapping_sub(job.t0) / 13 * 4,
                                rp_today::rain::BANDS,
                                band_pool.free(),
                                band_pool.total(),
                                rain_store.used()
                            );
                        }
                        Ok(false) => radar_job = Some(job),
                        Err(e) => {
                            job.give_back(&mut band_pool);
                            radar_job = None;
                            if !matches!(e, rp_graphics::Error::NoMemory) {
                                let _ = writeln!(
                                    RunLog,
                                    "radar: frame {} not composed ({e:?}): asked again once",
                                    job.f
                                );
                                // Audit C97: asked again once, then lost.
                                rain_store.clear(job.f);
                                shell.radar_forget(job.f as u8);
                            }
                        }
                    }
                    // The frame shown with no room to compose it (audit
                    // C97): the radar says the rain is unavailable.
                    let shown_waits = no_band_room
                        && want.is_some_and(|w| {
                            have & 1 << w != 0
                                && rain_store.composed(w).is_none()
                                && radar_job.is_none_or(|j| j.f == w)
                        });
                    shell.set_radar_rain_room(!shown_waits && band_pool.total() > 0);
                }
                let ready = (0..rp_weather::radar::PAST)
                    .filter(|&f| rain_store.composed(f).is_some())
                    .fold(0u16, |m, f| m | 1 << f);
                shell.set_radar_ready(ready);
                // A loop step: the bands switched to the frame shown.
                let target = want.filter(|&f| rain_store.composed(f).is_some());
                if target != banded {
                    let t0 = rt::ticks();
                    let c = target.and_then(|f| rain_store.composed(f));
                    match show_bands(gfx, rc, &band_pool, c.as_ref(), &mut spans_shown) {
                        Ok((a, n)) => {
                            banded = target;
                            a[..n].iter().for_each(|&r| shell.redraw(r));
                            let px: u32 =
                                a[..n].iter().map(|r| u32::from(r.w) * u32::from(r.h)).sum();
                            let _ = writeln!(
                                RunLog,
                                "radar: frame {target:?} shown in {} us ({n} areas, {px} px redrawn)",
                                rt::ticks().wrapping_sub(t0) / 13 * 4,
                            );
                        }
                        Err(e) => {
                            let _ = writeln!(RunLog, "radar: frame {target:?} not shown ({e:?})");
                        }
                    }
                }
            } else {
                bands_tried = false;
                no_band_room = false;
                // The radar's frames given back while it isn't shown (the
                // pages have the pool to themselves again); their PNGs kept;
                // the pages that lent their pictures made again now.
                if band_pool.total() > 0 || radar_job.is_some() {
                    if let Ok((a, n)) = show_bands(gfx, rc, &band_pool, None, &mut spans_shown) {
                        a[..n].iter().for_each(|&r| shell.redraw(r));
                    }
                    banded = None;
                    radar_job = None;
                    for f in 0..rp_weather::radar::PAST {
                        rain_store.set_composed(f, None);
                    }
                    shell.set_radar_ready(0);
                    while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                    for h in band_pool.take_pics().into_iter().flatten() {
                        let _ = gfx.free_picture(rc, h);
                    }
                    let _ = writeln!(RunLog, "radar: its band pictures given back");
                }
                // Only the page about to be shown is made now; the others
                // the radar borrowed are made ahead while still, one a pass
                // (item 4, R172: the X51v's run r184s3d held the loop 465 ms
                // leaving Radar for Weather settings, 212 ms of it Hourly's
                // picture, which settings never shows).
                let now_tab = matches!(shell.screen(), rp_shell::Screen::Weather)
                    .then(|| shell.weather_page().0)
                    .filter(|&t| t < 3 && pages_lent & 1 << t != 0);
                if pages_lent != 0 && now_tab.is_none() {
                    pages_check = true;
                }
                if let (Some(t), Some(pc)) = (now_tab, pc) {
                    let t0 = rt::ticks();
                    let i = usize::from(t);
                    if pages[i].is_none() {
                        pages[i] = build_page(
                            gfx,
                            pc,
                            shell,
                            &mut cpu,
                            frame,
                            t,
                            &mut RecTap {
                                r: &mut *recording,
                                card: &mut *card,
                                pics,
                                now: now_ms,
                                streaks: window_lit.is_some(),
                            },
                        );
                        page_light[i] = Some(shell.light());
                    }
                    let _ = writeln!(
                        RunLog,
                        "radar: the page shown ({t}) of those it borrowed from ({pages_lent:#05b}) made again in {} us{}",
                        rt::ticks().wrapping_sub(t0) / 13 * 4,
                        if pages[i].is_some() {
                            ""
                        } else {
                            ": not made (no room), the plane path off"
                        }
                    );
                    // Lent until it is made: a page not made stays lent, so
                    // the layer's checks below see it as lent, not as lost
                    // (os-0016, the owner's photos, 2026-12-11: cleared
                    // here though not made, Hourly was neither held nor
                    // lent, no layer commit ever ran again, and Weather's
                    // Now page stayed on the layer over Today)
                    if pages[i].is_some() {
                        pages_lent &= !(1 << i);
                    }
                    pages_check |= pages_lent != 0;
                }
                // Radar closed: the wallpaper. Radar open with no map of
                // the place yet (read from the card or fetched, seconds on
                // the first open): its window round the look's water, the
                // page's loading chip over it, the map drawn in where it
                // lands; never the wallpaper under a full-screen app (the
                // owner on the X51v, 2026-11-24: "the wallpaper pops up for
                // a few second before going back to being a full screen
                // app, this looks very sloppy"; R214, R239).
                let want = look;
                if want != backdrop_shown {
                    while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                    let t0 = rt::ticks();
                    if let Some(l) = want {
                        radar_view_map.fill(rp_weather::maplayers::water(l));
                        // Whatever it held is gone: the map is coloured
                        // into it again when it lands.
                        coloured = None;
                    }
                    let split = rp_today::show_backdrop(
                        gfx.two_d(),
                        wallpaper,
                        want.map(|_| &*radar_view_map),
                        want.and(shell.radar_window()),
                        wall,
                        wall_id,
                    );
                    let _ = writeln!(
                        RunLog,
                        "backdrop: {} in {} us",
                        if want.is_some() {
                            "the radar's window, its map still coming"
                        } else {
                            "wallpaper"
                        },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                    if let Some(t) = split {
                        wall_split_line(t);
                    }
                    backdrop_shown = want;
                }
            }

            // The plane path: what the page layer shows. A hand-off (the
            // layer on, off, another page, a page redrawn) is a commit with
            // this pass's frame; a move only repoints it, no engine.
            // (the layer, the frame kept aside, this pass's 2D frame drawn
            // with it)
            let mut commit: Option<(Option<LayerState>, bool, bool)> = None;
            // Past Radar, a page it borrowed and that isn't shown is made
            // again ahead while still (below), so it may be missing here;
            // the one to show is made now. The X51v's run today-0065
            // (2026-11-08): this block waited for every page, so leaving
            // Radar for Now (Hourly still lent) put no page back on the
            // layer, the bare wallpaper showing 4 s each time, until
            // Settings; and the rebuild ahead, inside this block, never ran.
            let on_radar =
                shell.weather_page().0 >= 3 && matches!(shell.screen(), rp_shell::Screen::Weather);
            if let Some(pc) = pc
                && !on_radar
                && let Some(v) = shell.page_layer()
            {
                let i = usize::from(v.tab);
                if i < 3 && pages[i].is_none() && pages_lent & 1 << i != 0 {
                    let t0 = rt::ticks();
                    pages[i] = build_page(
                        gfx,
                        pc,
                        shell,
                        &mut cpu,
                        frame,
                        v.tab,
                        &mut RecTap {
                            r: &mut *recording,
                            card: &mut *card,
                            pics,
                            now: now_ms,
                            streaks: window_lit.is_some(),
                        },
                    );
                    page_light[i] = Some(shell.light());
                    if pages[i].is_some() {
                        pages_lent &= !(1 << i);
                    }
                    let _ = writeln!(
                        RunLog,
                        "radar: page {i}, lent to it, made again to be shown in {} us{}",
                        rt::ticks().wrapping_sub(t0) / 13 * 4,
                        if pages[i].is_some() {
                            ""
                        } else {
                            ": not made (no room), the plane path off"
                        }
                    );
                }
            }
            let shown_want = shell.page_layer().map(|v| usize::from(v.tab));
            // A page refused for room isn't waited on (os-0016 at 63 s: page
            // 1 refused, Today's commits held back 4.4 s, the sky and every
            // tap frozen, until the room came back): it is made when room
            // frees, and the one wanted for the layer but refused takes the
            // plane path off below, which needs the commit to go through.
            let refused = |i: usize| page_refused(i as u8, |n| n) > 0;
            let pages_ready = pages.iter().enumerate().all(|(i, p)| {
                p.is_some()
                    || (!on_radar && pages_lent & 1 << i != 0 && shown_want != Some(i))
                    || (refused(i) && shown_want != Some(i))
            });
            let want_refused = shown_want.is_some_and(|w| pages[w].is_none() && refused(w));
            // The layer taken down never waits on the pages (os-0016: a page
            // lost for room held every commit back, the layer's last page
            // stuck over the screens after it); a page put up does.
            if planes_lost && pages.iter().all(Option::is_some) {
                planes_lost = false;
                shell.use_planes(true);
                let _ = writeln!(RunLog, "plane path: back on, the three pages held again");
            }
            let want_held = shell
                .page_layer()
                .is_some_and(|v| pages[usize::from(v.tab)].is_some());
            let layer_down = shown_tab.is_some() && !want_held;
            if let Some(pc) = pc.filter(|_| pages_ready || layer_down || want_refused) {
                if !gfx.busy() && !gfx.commit_pending() {
                    if gfx.aside_held() {
                        // A frame composed aside (none of ours now): the
                        // screen takes it.
                        let _ = gfx.show_aside(pc, None);
                        shown_tab = None;
                    } else {
                        // Reveal (R470): its first refresh is the hand-off
                        // below (the page onto its layer with screen 0's
                        // first frame, one commit); each refresh after it
                        // one commit too (the moves, below). Counted here.
                        if shell.gliding() && !revealing {
                            opens += 1;
                            revealing = true;
                            reveal_t0 = now_ms;
                            reveal_c0 = gfx.commits().done;
                            (reveal_n, reveal_last, reveal_cpu) = (0, 0, (0, 0, 0));
                            (reveal_staged, reveal_split, reveal_eng) = (0, (0, 0), [0; 7]);
                            reveal_done = reveal_c0;
                            trace_n = 0;
                            trace_end = None;
                            trace_on = true;
                            trace_tail = 30;
                            let _ = writeln!(
                                RunLog,
                                "open {opens}: Reveal, the page gliding on its layer, screen 0 inside the window"
                            );
                        } else if revealing && !shell.gliding() && !shell.needs_frame() {
                            let n = gfx.commits().done - reveal_c0;
                            let ms = (now_ms - reveal_t0).max(1);
                            let _ = writeln!(
                                RunLog,
                                "open: {now_ms} ms, Reveal done: {n} commits in {ms} ms (~{} fps), the app on its own planes",
                                u64::from(n) * 1000 / ms
                            );
                            reveal_line(
                                reveal_t0,
                                &mut reveal_gaps[..reveal_n],
                                reveal_cpu,
                                reveal_split,
                            );
                            let n = reveal_eng[6].max(1);
                            let _ = writeln!(
                                RunLog,
                                "open: the Reveal's {} frames on the 2D renderer, each on average: engine {} us, waited {} us, {} rectangles, {} px copied, {} blended, {} converted (R777)",
                                reveal_eng[6],
                                reveal_eng[0] / n,
                                reveal_eng[1] / n,
                                reveal_eng[2] / n,
                                reveal_eng[3] / n,
                                reveal_eng[4] / n,
                                reveal_eng[5] / n
                            );
                            revealing = false;
                        }
                        // (R777) each commit the engine finished while the
                        // window glides, timed (a pass stages many; the
                        // latest wins)
                        if revealing && shell.gliding() && gfx.commits().done != reveal_done {
                            reveal_done = gfx.commits().done;
                            let t = rt::ticks();
                            if reveal_staged != 0 {
                                reveal_split.0 = reveal_split
                                    .0
                                    .saturating_add(t.wrapping_sub(reveal_staged) / 13 * 4);
                                reveal_staged = 0;
                            }
                            if reveal_last != 0 && reveal_n < reveal_gaps.len() {
                                reveal_gaps[reveal_n] = t.wrapping_sub(reveal_last) / 13 * 4;
                                reveal_n += 1;
                            }
                            reveal_last = t;
                        }
                        let want = shell.page_layer();
                        let still = !(shell.animating() || pen_down);
                        if want.map(|v| v.tab) != shown_tab {
                            // The picture as built: nothing is checked or
                            // drawn on the tap (the first device run: 40-70
                            // ms of CPU here); checks run while still.
                            if let Some(v) = want {
                                // A page made in the other look is made
                                // again first (~110 ms once, only when the
                                // ahead-of-time rebuild hasn't reached it):
                                // never shown light in the dark look or the
                                // other way (run r184s3c).
                                let i = usize::from(v.tab);
                                if pages[i].is_some() && page_light[i] != Some(shell.light()) {
                                    let t0 = rt::ticks();
                                    if let Some((h, _)) = pages[i].take() {
                                        let _ = gfx.free_picture(pc, h);
                                    }
                                    pages[i] = build_page(
                                        gfx,
                                        pc,
                                        shell,
                                        &mut cpu,
                                        frame,
                                        v.tab,
                                        &mut RecTap {
                                            r: &mut *recording,
                                            card: &mut *card,
                                            pics,
                                            now: now_ms,
                                            streaks: window_lit.is_some(),
                                        },
                                    );
                                    page_light[i] = Some(shell.light());
                                    let _ = writeln!(
                                        RunLog,
                                        "page {i}: made again in the look shown before it was handed over ({} us)",
                                        rt::ticks().wrapping_sub(t0) / 13 * 4
                                    );
                                }
                                if let Some((h, _)) = pages[i] {
                                    commit = Some((Some(page_state(h, v)), false, true));
                                    shown_tab = Some(v.tab);
                                } else {
                                    // Its page not held (lent, no room to
                                    // make it): the layer down and the
                                    // pages drawn on screen 0, never the
                                    // old page left showing over it
                                    // (os-0016's first photo: Now over
                                    // Radar's map)
                                    if shown_tab.is_some() {
                                        commit = Some((None, false, true));
                                        shown_tab = None;
                                    }
                                    planes_lost = true;
                                    shell.use_planes(false);
                                    let _ = writeln!(
                                        RunLog,
                                        "plane path: off, page {i} not held (no room): the pages on screen 0"
                                    );
                                }
                            } else {
                                commit = Some((None, false, true));
                                shown_tab = None;
                            }
                            pages_check = true;
                        } else if let Some(v) = want
                            && retire.is_none()
                            && pages[usize::from(v.tab)].is_some()
                            && page_light[usize::from(v.tab)] != Some(shell.light())
                        {
                            // The look changed under the page on the layer
                            // (Auto at sunrise or sunset, or the dock's
                            // settings arriving: the X51v's run today-0065,
                            // 2026-11-08, the relay's settings turned the
                            // look dark and the chrome went dark 84 ms
                            // before the light page was made again): the
                            // page made again now and swapped in with the
                            // chrome's frame, one commit, the old picture
                            // given back after it (R185's class).
                            let i = usize::from(v.tab);
                            let t0 = rt::ticks();
                            let old = pages[i].take();
                            let old_light = page_light[i];
                            pages[i] = build_page(
                                gfx,
                                pc,
                                shell,
                                &mut cpu,
                                frame,
                                v.tab,
                                &mut RecTap {
                                    r: &mut *recording,
                                    card: &mut *card,
                                    pics,
                                    now: now_ms,
                                    streaks: window_lit.is_some(),
                                },
                            );
                            page_light[i] = Some(shell.light());
                            if let Some((h, _)) = pages[i] {
                                commit = Some((Some(page_state(h, v)), false, true));
                                retire = old.map(|(h, _)| h);
                                let _ = writeln!(
                                    RunLog,
                                    "page {i}: made again in the look shown under the layer, one commit with the chrome ({} us)",
                                    rt::ticks().wrapping_sub(t0) / 13 * 4
                                );
                            } else {
                                pages[i] = old;
                                page_light[i] = old_light;
                            }
                            pages_check = true;
                        } else if want.is_some() && shell.needs_frame() && still {
                            // Something changed on screen: the pictures are
                            // checked once it is still.
                            pages_check = true;
                        }
                    }
                }
                // Moves: the window follows (staged; the latest wins).
                if commit.is_none() {
                    if let Some(v) = shell.page_layer()
                        && shown_tab == Some(v.tab)
                        && let Some((h, _)) = pages[usize::from(v.tab)]
                    {
                        let st = page_state(h, v);
                        if revealing {
                            // Reveal (R470): the window's new edge and the
                            // gliding band drawn on screen 0 and the page's
                            // window in one commit, so they move as one (a
                            // busy engine: both wait a pass).
                            if shell.needs_frame() && !gfx.busy() {
                                commit = Some((Some(st), false, true));
                                if shell.gliding() && reveal_staged == 0 {
                                    let t = rt::ticks();
                                    if reveal_last != 0 {
                                        reveal_split.1 = reveal_split
                                            .1
                                            .saturating_add(t.wrapping_sub(reveal_last) / 13 * 4);
                                    }
                                    reveal_staged = t;
                                }
                            }
                        } else if gfx.layer().map(|l| l.win) != Some(st.win) {
                            let _ = gfx.move_layer(pc, st.win);
                        }
                    }
                }
                // Hourly's hour picked: the shown picture patched in place
                // at once, the pen still down (R698): never the whole page.
                if shown_tab == Some(1)
                    && commit.is_none()
                    && !gfx.busy()
                    && !gfx.commit_pending()
                    && let Some((h, key)) = pages[1]
                    && let Some(k) = patch_hourly(gfx, pc, shell, &mut cpu, frame, h, key)
                {
                    pages[1] = Some((h, k));
                }
                // Ahead of need, while still: a page not shown whose draw
                // list changed (the clock's minute) is rebuilt, one a pass,
                // so opening or turning to it never waits for a build.
                // (Not while the living sky moves: a page's build holds the
                // CPU ~110 ms, the sky stopping 3-4 steps, the owner's run
                // of 2026-11-01, today-0048. A page out of date is built
                // when the app first hands over to it, above.)
                // The headset's chime playing (R712): its frames go 100 ms
                // ahead from this loop, so no optional job that holds the
                // CPU longer runs under it (kit os-0019: Today composed
                // ahead for 911 ms of CPU as TEST was pressed, the chime
                // cut up). Each waits for the chime's end, a second at most.
                let hs_due = sound::bt(|bt| bt.is_some_and(|b| b.hs.is_some()));
                if pages_check
                    && !hs_due
                    && commit.is_none()
                    && now_ms.saturating_sub(input_ms) >= HANDS_OFF_MS
                    && !shell.animating()
                    && !pen_down
                    && !shell.needs_frame()
                    && !gfx.busy()
                    && !gfx.commit_pending()
                    && !gfx.aside_held()
                {
                    // The page shown is replaced only while it is on the
                    // layer and no replaced picture still waits to go back:
                    // otherwise its new picture had nowhere to go and was
                    // lost (today-0036: with the place menu open, each pass
                    // built one and kept none, until the pool ran out).
                    // The page being made ahead: its next band (none made
                    // here if the shown path made the page meanwhile).
                    let stepped = page_job.is_some();
                    if let Some((mut job, i, t0, light)) = page_job.take() {
                        if pages[i].is_some() {
                            let _ = gfx.free_picture(pc, job.h);
                        } else {
                            match page_step(
                                &mut job,
                                gfx,
                                pc,
                                shell,
                                &mut cpu,
                                frame,
                                &mut RecTap {
                                    r: &mut *recording,
                                    card: &mut *card,
                                    pics,
                                    now: now_ms,
                                    streaks: window_lit.is_some(),
                                },
                            ) {
                                Some(true) => {
                                    pages[i] = page_end(&job, shell);
                                    page_light[i] = (light == shell.light()).then_some(light);
                                    pages_lent &= !(1 << i);
                                    let _ = writeln!(
                                        RunLog,
                                        "page {i}: made again ahead while still, a band a pass, {} us from its start",
                                        rt::ticks().wrapping_sub(t0) / 13 * 4
                                    );
                                }
                                Some(false) => page_job = Some((job, i, t0, light)),
                                None => {
                                    no_room[i] =
                                        Some((page_key(shell, frame, job.tab), gfx.pool_room()));
                                }
                            }
                        }
                    }
                    let layer_on = shell.page_layer().is_some();
                    let radar_open = shell.weather_page().0 >= 3
                        && matches!(shell.screen(), rp_shell::Screen::Weather);
                    let stale = if stepped {
                        None
                    } else {
                        (0..3u8).find(|&t| {
                            let i = usize::from(t);
                            let shown_now = Some(t) == shown_tab;
                            // Lent to the radar or to an open app's list
                            // (R559): made again only once neither needs it.
                            let lent = pages_lent & 1 << t != 0
                                && pages[i].is_none()
                                && !radar_open
                                && matches!(
                                    shell.screen(),
                                    rp_shell::Screen::Today | rp_shell::Screen::Weather
                                );
                            if (shown_now && !(layer_on && retire.is_none()))
                                || !(lent || pages[i].is_some())
                            {
                                return false;
                            }
                            let key = page_key(shell, frame, t);
                            no_room[i] != Some((key, gfx.pool_room()))
                                && (lent || pages[i].is_some_and(|(_, k)| k != key))
                        })
                    };
                    match stale {
                        // The page shown: a new picture, swapped in by a
                        // commit, the old one given back after it.
                        Some(t) if Some(t) == shown_tab => {
                            let i = usize::from(t);
                            let old = pages[i].take();
                            let old_light = page_light[i];
                            pages[i] = build_page(
                                gfx,
                                pc,
                                shell,
                                &mut cpu,
                                frame,
                                t,
                                &mut RecTap {
                                    r: &mut *recording,
                                    card: &mut *card,
                                    pics,
                                    now: now_ms,
                                    streaks: window_lit.is_some(),
                                },
                            );
                            page_light[i] = Some(shell.light());
                            match (pages[i], shell.page_layer()) {
                                (Some((h, _)), Some(v)) => {
                                    commit = Some((Some(page_state(h, v)), false, true));
                                    retire = old.map(|(h, _)| h);
                                }
                                // Not shown after all: the new one goes back.
                                (Some((h, _)), None) => {
                                    let _ = gfx.free_picture(pc, h);
                                    pages[i] = old;
                                    page_light[i] = old_light;
                                }
                                // No room for a second picture: the page
                                // drawn again into the shown one, in place.
                                (None, _) => {
                                    let again = old.and_then(|(h, _)| {
                                        build_page_into(
                                            gfx,
                                            pc,
                                            shell,
                                            &mut cpu,
                                            frame,
                                            t,
                                            &mut RecTap {
                                                r: &mut *recording,
                                                card: &mut *card,
                                                pics,
                                                now: now_ms,
                                                streaks: window_lit.is_some(),
                                            },
                                            Some(h),
                                        )
                                    });
                                    if again.is_some() {
                                        pages[i] = again;
                                    } else {
                                        no_room[i] =
                                            Some((page_key(shell, frame, t), gfx.pool_room()));
                                        pages[i] = old;
                                        page_light[i] = old_light;
                                    }
                                }
                            }
                        }
                        // Another page: begun now, made a band a pass
                        // (above), missing meanwhile (the lent mark: the
                        // shown path makes it at once if it's wanted).
                        Some(t) => {
                            let i = usize::from(t);
                            if let Some((h, _)) = pages[i].take() {
                                let _ = gfx.free_picture(pc, h);
                            }
                            pages_lent |= 1 << i;
                            page_job = page_begin(gfx, pc, t, None)
                                .map(|j| (j, i, rt::ticks(), shell.light()));
                            if page_job.is_none() {
                                no_room[i] = Some((page_key(shell, frame, t), gfx.pool_room()));
                            }
                        }
                        None => pages_check = stepped,
                    }
                }
                // Today composed ahead into its kept picture while another
                // screen is up and still for a second, when Today's list no
                // longer matches the kept one (a look switch, a new minute),
                // so a return finds it drawn (the owner's ruling of
                // 2026-11-12 on R191, the app-ahead pattern above; run
                // today-0139: kept light, back dark, half the screen drawn).
                if shell.screen() == rp_shell::Screen::Today
                    || shell.animating()
                    || pen_down
                    || shell.needs_frame()
                {
                    away_quiet_since = now_ms;
                }
                if shell.screen() == rp_shell::Screen::Today {
                    ahead_for = None;
                }
                let ahead_key = (now_ms / 60_000, shell.light());
                if ahead_for != Some(ahead_key)
                    && !sound::bt(|bt| bt.is_some_and(|b| b.hs.is_some()))
                    && now_ms.saturating_sub(away_quiet_since) >= 1000
                    && commit.is_none()
                    && !revealing
                    && !gfx.busy()
                    && !gfx.commit_pending()
                    && !gfx.aside_held()
                {
                    away_quiet_since = now_ms;
                    ahead_for = Some(ahead_key);
                    let t0 = rt::ticks();
                    if shell.today_ahead(frame) == Some(false) {
                        match gfx.compose_kept(pc, frame, &mut gclock) {
                            Ok(_) => {
                                rec_frame_to(
                                    &mut *recording,
                                    card,
                                    frame,
                                    pics,
                                    rp_capture::event::KEPT_NEXT,
                                    &[],
                                    now_ms,
                                );
                                if let Some(l) = recording.live.as_mut() {
                                    l.kept = true;
                                }
                                shell.today_composed(frame);
                                let _ = writeln!(
                                    RunLog,
                                    "today: composed ahead into its kept picture at {now_ms} ms ({} us of CPU)",
                                    rt::ticks().wrapping_sub(t0) / 13 * 4
                                );
                            }
                            Err(e) => {
                                let _ = writeln!(RunLog, "today: not composed ahead ({e:?})");
                            }
                        }
                    }
                    frame.clear();
                }
                // The ring's pages drawn behind Today for their faces
                // (R504, [`Warm`]): every face there before the ring first
                // lifts, and again after a game took the 2700G.
                if let Some(r) = ring3d.as_mut() {
                    r.check_memory(gfx);
                    if warm.epoch != r.epoch {
                        (warm.epoch, warm.failed) = (r.epoch, 0);
                    }
                    let today_still = shell.screen() == rp_shell::Screen::Today
                        && shell.carousel_view().is_none()
                        && !shell.animating()
                        && !pen_down
                        // The living sky's own steps are not activity
                        // (R504: the owner's run os-0009, overcast, drew a
                        // frame every 133 ms, Today never still for the
                        // second the faces wait for: one face in 22
                        // minutes, the rest plain colors).
                        && (!shell.needs_frame() || shell.only_sky_changed())
                        && commit.is_none()
                        && !revealing;
                    if !today_still {
                        warm.still_since = now_ms;
                    }
                    let idle = !gfx.busy() && !gfx.commit_pending() && !gfx.aside_held();
                    let quiet = now_ms.saturating_sub(warm.still_since) >= 1000;
                    // The faces kept on the card brought back first (at the
                    // start, after a game, at a look switch), those drawn
                    // since written out while Today is still (R504).
                    let mut carded = false;
                    // (never under a movement: a piece is 32 KiB read, a
                    // few ms, and a frame's whole budget is 16.7, R777)
                    if idle && warm.card.is_none() && !shell.animating() && !pen_down {
                        if !card_tried {
                            card_tried = true;
                            *card = take_card();
                        }
                        if let Some((c, start)) = card.as_mut() {
                            rp_hal_x51v::cardsink::settle_sd();
                            let fc = face_card.get_or_insert_with(|| {
                                rp_today::cardread::with(|s| rp_today::facecard::open(c, *start, s))
                                    .map_err(|e| {
                                        let _ = writeln!(
                                            RunLog,
                                            "carousel: no faces on the card ({e})"
                                        );
                                    })
                                    .ok()
                            });
                            if let Some(kept) = fc.as_mut() {
                                carded = r.card_work(gfx, c, kept, today_still && quiet);
                            }
                        }
                    }
                    let loading = r.load_from.is_some() || r.loading.is_some();
                    match warm.card {
                        None if today_still
                            && idle
                            && quiet
                            && !carded
                            && !loading
                            && shell.can_hold_behind() =>
                        {
                            if let Some(k) = (1..rp_ring::PAGES).find(|&k| {
                                (r.faces[k].is_none() || r.stale & 1 << k != 0)
                                    && warm.failed & 1 << k == 0
                            }) {
                                let t0 = rt::ticks();
                                let (_, stem) =
                                    rp_today::program::PROGRAMS[usize::from(rp_app::system::PAGES)];
                                if !card_tried {
                                    card_tried = true;
                                    *card = take_card();
                                }
                                // Read into its slot and laid out there
                                // (R523), as an app's opening (over any
                                // read ahead into it).
                                let pi = usize::from(rp_app::system::PAGES);
                                if pack_ahead.as_ref().is_some_and(|(i, _)| *i == pi) {
                                    pack_ahead = None;
                                }
                                // (a ring page kept warm is in that slot:
                                // let go first, M5b)
                                shell.drop_warm(rp_app::system::PAGES);
                                let prog_slot = &mut *prog_slots[pi];
                                let read = card
                                    .as_mut()
                                    .and_then(|(c, start)| read_pack(c, *start, stem, prog_slot));
                                let at = prog_slot.as_ptr() as u32;
                                let loaded = read.map(|len| {
                                    rp_today::program::load_in_place(
                                        prog_slot,
                                        len,
                                        at,
                                        prog_scratch,
                                    )
                                });
                                let mut opening = rp_app::Opening::new(shell.today_days());
                                opening.intent = rp_app::INTENT_PAGE + (k - 1) as u8;
                                opening.system = shell.system();
                                let mut why = match &loaded {
                                    None => 1u8,
                                    Some(Err(_)) => 2,
                                    Some(Ok(_)) => 0,
                                };
                                let held = match loaded {
                                    Some(Ok(entry)) => {
                                        if !rt::call_program(
                                            entry as usize,
                                            prog_slot,
                                            &mut opening,
                                        ) {
                                            opening_fault(&slots);
                                            opening.program = None;
                                        }
                                        if opening.layout != opening.theirs {
                                            why = 3;
                                        }
                                        opening.program.take().is_some_and(|p| shell.hold_behind(p))
                                    }
                                    _ => false,
                                };
                                if held {
                                    warm.card = Some((k, now_ms));
                                    warm.quiet = 0;
                                    // Drawn once now, so what it shows asks
                                    // for its files and pictures.
                                    let _ = shell.behind_frame(frame);
                                    frame.clear();
                                } else {
                                    warm.failed |= 1 << k;
                                }
                                carousel_line(k, held, why, rt::ticks().wrapping_sub(t0) / 13 * 4);
                            }
                        }
                        Some((k, since))
                            if idle
                                && today_still
                                && ((warm.quiet >= 2 && !shell.behind_asking())
                                    || now_ms.saturating_sub(since) >= WARM_CAP_MS) =>
                        {
                            let t0 = rt::ticks();
                            let mut ok = shell.behind_frame(frame);
                            if ok
                                && frame.floor_picture()
                                && shell.behind_backdrop_key() != window_key
                                && let (Some(h), Some(key)) =
                                    (window_pic, shell.behind_backdrop_key())
                            {
                                ok &= paint_backdrop(
                                    gfx,
                                    &mut gclock,
                                    pc,
                                    (h, window_lit.is_some()),
                                    key,
                                );
                                window_key = shell.behind_backdrop_key();
                            }
                            let composed = ok
                                && match gfx.compose_kept(pc, frame, &mut gclock) {
                                    Ok(mut st) => {
                                        while let Step::Wait(_) = st {
                                            st = gfx.poll(&mut gclock);
                                        }
                                        // The kept screen now holds a card's
                                        // page the recording doesn't have.
                                        if let Some(l) = recording.live.as_mut() {
                                            l.kept = false;
                                        }
                                        true
                                    }
                                    Err(e) => {
                                        let _ = writeln!(
                                            RunLog,
                                            "carousel: card {k}'s page not composed ({e:?})"
                                        );
                                        false
                                    }
                                };
                            // The kept picture is this page's now, not Today's.
                            shell.kept_reused();
                            frame.clear();
                            let taken = composed
                                && r.take_face(gfx, k, rp_graphics::Shot::Kept, &mut gclock);
                            shell.drop_behind();
                            if !taken {
                                warm.failed |= 1 << k;
                            }
                            warm.card = None;
                            let _ = writeln!(
                                RunLog,
                                "carousel: card {k}'s face drawn behind Today {} ms after its page was held{}, in {} us",
                                now_ms.saturating_sub(since),
                                if now_ms.saturating_sub(since) >= WARM_CAP_MS {
                                    " (its questions not all answered)"
                                } else {
                                    ""
                                },
                                rt::ticks().wrapping_sub(t0) / 13 * 4
                            );
                        }
                        _ => {}
                    }
                }
                // A replaced picture goes back once nothing shows it.
                if let Some(h) = retire
                    && !gfx.commit_pending()
                    && gfx.free_picture(pc, h).is_ok()
                {
                    retire = None;
                }
            }

            // R697 (the owner's kits os-0018 and os-0022: Weather shown
            // over the Start bar and the Start menu's top, though the shell's
            // guard test proves it never asks for that): ten times a second, the video plane as the
            // chip has it, read off its registers, against the bar and the
            // layer the service believes it shows. A plane over the bar, or
            // one left on with no layer meant (and no commit on its way), is
            // logged once each time it starts, with the registers and the
            // screen, so the run names the cause instead of a guess.
            if now_ms >= bar_next && !gfx.commit_pending() && !gfx.busy() {
                bar_next = now_ms + 100;
                let chip = rp_drv_mbx_display::layers::video_now(&mut gfx.two_d().parts().0.regs);
                let meant = gfx.layer();
                let menu = shell.menu_open();
                let bar = u32::from(rp_shell::SOFTKEYS_TOP);
                let bad = chip.filter(|c| c.over).and_then(|c| {
                    if menu {
                        Some(("OVER THE START MENU", c))
                    } else if c.win.1 + c.win.3 > bar {
                        Some(("START BAR COVERED", c))
                    } else if c.win.1 < u32::from(rp_shell::TITLE_CLOCK.bottom()) {
                        Some(("TOP BAR COVERED", c))
                    } else if meant.is_none() {
                        Some(("LAYER STUCK", c))
                    } else {
                        None
                    }
                });
                let key = bad.map(|(w, c)| (w, c.win));
                if key != bar_last {
                    bar_last = key;
                    if let Some((what, c)) = bad
                        && bar_logged < 16
                    {
                        bar_logged += 1;
                        let _ = write!(
                            RunLog,
                            "{what} at {now_ms} ms on {}{}: the chip's video plane at {},{} {}x{} (VSCADR {:#010x} VSADR {:#010x} VSCTRL {:#010x} SSSIZE {:#010x}); the layer meant ",
                            shell.screen().name(),
                            if menu { ", the Start menu open" } else { "" },
                            c.win.0,
                            c.win.1,
                            c.win.2,
                            c.win.3,
                            c.regs[0],
                            c.regs[1],
                            c.regs[2],
                            c.regs[3],
                        );
                        let _ = match meant {
                            Some(l) => writeln!(
                                RunLog,
                                "{},{} {}x{} from row {} (R697)",
                                l.win.x, l.win.y, l.win.w, l.win.h, l.win.row
                            ),
                            None => writeln!(RunLog, "none (R697)"),
                        };
                    } else if bad.is_none() && bar_logged > 0 {
                        let _ = writeln!(RunLog, "top bar clear again at {now_ms} ms (R697)");
                    }
                }
            }

            // The opening's trace: once a refresh, after its signature is
            // published (line 3 of the next), what the display showed.
            if trace_on {
                use rp_hal_api::RegisterBus as _;
                let regs = &mut gfx.two_d().parts().0.regs;
                let line = regs.read32(rp_drv_mbx_display::reg::DVLNUM) & 0xFFF;
                // A new refresh began since the last look (the line went
                // back): sampled once its signature is published (line 3).
                if line < last_line {
                    trace_due = true;
                }
                let published = line >= rp_drv_mbx_display::sig::PUBLISHED_LINE;
                if trace_due && published && trace_n < TRACE {
                    trace_due = false;
                    let rd = |r: &mut Mmio, o: usize| r.read32(o);
                    let t = Refresh {
                        ms: now_ms as u32,
                        sig: rd(regs, rp_drv_mbx_display::sig::DSIG),
                        regs: [
                            rd(regs, rp_drv_mbx_display::reg::GSCADR),
                            rd(regs, rp_drv_mbx_display::layers::reg::VSCADR),
                            rd(regs, rp_drv_mbx_display::layers::reg::VSADR),
                            rd(regs, rp_drv_mbx_display::layers::reg::VSCTRL),
                            rd(regs, rp_drv_mbx_display::layers::reg::SSSIZE),
                        ],
                        meant,
                        line: gfx.commits().last_line.unwrap_or(0xFFF),
                    };
                    trace[trace_n * 10..trace_n * 10 + 10].copy_from_slice(&t.words());
                    trace_n += 1;
                    // After the opening, its tail counts refreshes sampled
                    // (it counted loop passes, ~1 a ms, so every trace
                    // ended at "Reveal done" and the hand-off was never
                    // seen: the run of 2026-10-31).
                    if !revealing && !gfx.aside_held() {
                        if trace_end.is_none() {
                            trace_end = Some(trace_n - 1);
                        }
                        trace_tail = trace_tail.saturating_sub(1);
                    }
                }
                last_line = line;
                if trace_tail == 0 || trace_n == TRACE {
                    trace_on = false;
                    let _ = writeln!(
                        RunLog,
                        "trace of open {opens}: {trace_n} refreshes (ms, DSIG, GSCADR, VSCADR, VSADR, VSCTRL, SSSIZE; the window meant x,y,w,h,row; @ the last commit's line)"
                    );
                    // Every opening's end in one line: from the opening's
                    // last refresh, how many times the picture changed
                    // (none, if the end is seamless) and the refreshes the
                    // samples missed (the loop busy), so a clean count is
                    // known to be whole (the owner, 2026-11-01: "I asked
                    // you to make the logs be able to see it").
                    if let Some(e) = trace_end.filter(|&e| e >= 1 && e < trace_n) {
                        let at = |i: usize| Refresh::from_words(&trace[i * 10..i * 10 + 10]);
                        let last = at(e - 1);
                        let (mut changes, mut missed, mut prev) = (0u32, 0u32, last);
                        let mut first = 0;
                        for i in e..trace_n {
                            let t = at(i);
                            if t.sig != prev.sig {
                                if changes == 0 {
                                    first = t.ms - last.ms;
                                }
                                changes += 1;
                            }
                            missed += (t.ms - prev.ms).saturating_sub(8) / 17;
                            prev = t;
                        }
                        let _ = writeln!(
                            RunLog,
                            "open {opens} end: the picture changed {changes} times in the {} refreshes sampled after the opening's last ({} ms; the first change at +{first} ms), {missed} refreshes not sampled",
                            trace_n - e,
                            prev.ms - last.ms
                        );
                    }
                    // The first opening's refreshes only: every opening's
                    // filled the 64 KiB log by the seventh (the option C
                    // run, 2026-10-31, lost its end).
                    for w in trace[..if opens <= 1 { trace_n * 10 } else { 0 }].chunks(10) {
                        let t = Refresh::from_words(w);
                        let _ = writeln!(
                            RunLog,
                            "T {} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} | {},{},{},{},{} @{}",
                            t.ms,
                            t.sig,
                            t.regs[0],
                            t.regs[1],
                            t.regs[2],
                            t.regs[3],
                            t.regs[4],
                            t.meant.0,
                            t.meant.1,
                            t.meant.2,
                            t.meant.3,
                            t.meant.4,
                            t.line
                        );
                    }
                }
            }
            if let Some(l) = gfx.layer() {
                meant = (l.win.x, l.win.y, l.win.w, l.win.h, l.win.row);
            } else {
                meant = (0, 0, 0, 0, 0);
            }

            // Draw what changed, timing it. One job at a time: with a frame
            // still in flight (its flip waiting for the blanking, R115) the
            // new one waits a pass, the pen sampled meanwhile, rather than
            // the CPU spinning until the flip. Nothing while a frame is held
            // aside (Reveal): it waits for the hand-over.
            // R471: a list frame the 3D core composed, shown, read back
            // against the CPU's reference (every third: one band of tiles
            // each, ~12 ms), before the next frame takes its place.
            // Not while an app's window opens: screen 0 is then the
            // opening's capture of the screen before (emu-happy, 2026-12-04:
            // the one "wrong" check, the Start menu's own rectangle and
            // glass, while every frame shown was right; R489).
            if LIST_3D
                && shell.screen() == rp_shell::Screen::Program
                && !shell.opening_app()
                && let Some(st) = gfx.compose_stats()
                && st.frames != check_seen
                && !gfx.busy()
                && !gfx.commit_pending()
            {
                check_seen = st.frames;
                if st.frames % 3 == 0
                    && let Some(c) = gfx.check_compose(frame)
                {
                    checks += 1;
                    check_tiles += u32::from(c.tiles);
                    check_wrong += u32::from(c.wrong);
                    if c.wrong > 0 && check_lines < 40 {
                        check_lines += 1;
                        let _ = writeln!(
                            RunLog,
                            "3d check: composed frame {}, rows {}-{} of {:?}: {} of {} tiles unlike the reference; {:?}",
                            st.frames,
                            c.rows.0,
                            c.rows.1,
                            c.area,
                            c.wrong,
                            c.tiles,
                            &c.named[..usize::from(c.wrong).min(c.named.len())]
                        );
                    }
                }
            }
            // The carousel: a ring page's face taken as it is left (the
            // screen still shows it), the scene opened, set or closed.
            let mut ring_due = false;
            if let Some(r) = ring3d.as_mut() {
                // A look switch while recording (run os-0012: dark, light,
                // dark at ~500 s with the recorder on; "card 4's face from
                // the card: no room (Quota)", the carousel opened with 4 of
                // its 8 faces, the rest plain colored cards): the faces the
                // recording still read out were kept as well as the new
                // look's, twice the ring's room. Every owed face is read
                // out now, so the switch frees them before the new look's
                // come back. Rule 0: a screen recorder that copies a
                // surface before letting it go (Android's MediaProjection
                // holds a buffer until consumed) still bounds what it
                // holds; ours pays the one read-out at the switch instead.
                if r.light != shell.light() && !r.open && recording.live.is_some() {
                    rec_carousel(
                        &mut *recording,
                        card,
                        r,
                        gfx,
                        true,
                        true,
                        now_ms,
                        map_scratch,
                    );
                }
                r.set_look(gfx, shell.light());
                r.set_glass(&shell.system());
                r.set_air(shell.air_key());
                r.watch(gfx, shell.ring_page_shown(), &mut gclock);
                ring_due = r.step(gfx, shell.carousel_view(), &mut gclock);
            }
            // The backdrop a press or the focus would open a window on,
            // painted ahead a few bands a pass (R547): only while no
            // window reads the picture, nothing is being drawn and the
            // engine is idle. And the backdrop a window up now wants
            // changed (the look switched under it, or an open the guess
            // missed): the same bands a pass with its frame held until
            // they are done, so the wait is passes that still read the
            // stylus and the keys, not one long frame (the look check,
            // 2026-12-06: the switch to light on Weather's settings was one
            // frame of 76,296 us, 33 ms of it this painting; a whole-screen
            // change may take 45,000). Nothing is drawn from the picture
            // while a frame is held, so its rows changing are not seen.
            let shown = shell.backdrop_key();
            let late = shown.is_some_and(|k| Some(k) != window_key);
            let mut held = false;
            if let (Some(pc), Some(h)) = (pc, window_pic)
                && commit.is_none()
                && !revealing
                && !gfx.busy()
                && !gfx.aside_held()
                // (R777) never under a drag: its frames come first
                && (late || !shell.stroke_moved())
                && (late
                    || shown.is_none()
                        && !shell.needs_frame()
                        // (A window still closing reads the picture.)
                        && !shell.animating()
                        && !shell.opening_app()
                        && !shell.closing_app())
            {
                let want = if late {
                    shown
                } else {
                    shell
                        .backdrop_ahead()
                        .filter(|w| Some(*w) != window_key && Some(*w) != ahead_refused)
                };
                // Another guess: the one begun is dropped (the picture is
                // nobody's until one is finished).
                if let Some(w) = want
                    && ahead.as_ref().is_none_or(|p| p.backdrop() != w)
                {
                    *ahead = Some(rp_app::aurora::Painter::new(w));
                    (ahead_us, ahead_passes, ahead_ok) = (0, 0, true);
                    window_key = None;
                }
                if let Some(p) = ahead.as_mut()
                    && matches!(gfx.poll(&mut gclock), Step::Idle)
                {
                    let t0 = rt::ticks();
                    ahead_ok &= backdrop_bands(gfx, pc, h, window_lit.is_some(), p, AHEAD_BANDS);
                    ahead_us += rt::ticks().wrapping_sub(t0) / 13 * 4;
                    ahead_passes += 1;
                    held = late && !p.done();
                    if p.done() {
                        let b = p.backdrop();
                        *ahead = None;
                        if ahead_ok && gfx.floor_picture(pc, Some(h)).is_ok() {
                            window_key = Some(b);
                        } else {
                            ahead_refused = Some(b);
                        }
                        let _ = writeln!(
                            RunLog,
                            "backdrop: {}, tint {:08X}, painted {} in {ahead_us} us over {ahead_passes} passes{}",
                            rp_app::aurora::Style::NAMES[b.style as usize],
                            b.tint,
                            if late {
                                "under its window, the frame held,"
                            } else {
                                "ahead of its window"
                            },
                            if ahead_ok {
                                ""
                            } else {
                                " (a write was refused: painted again at the open)"
                            }
                        );
                    }
                }
            }
            // The screen recorder (R554): the carousel's changes and faces
            // (R576; its notes dropped while none runs), the layer and the
            // 3D area as shown, the time so far, the ring written out while
            // still.
            let still = !shell.animating() && !gfx.busy() && !pen_down;
            // The next recording's card run looked for while still and none
            // runs (R573): 64 FAT sectors a pass, one read.
            if still
                && recording.live.is_none()
                && !recording.ahead.settled()
                && let Some((c, start)) = card.as_mut()
            {
                rp_hal_x51v::cardsink::settle_sd();
                recording.ahead.step(&mut *c, *start, 64, map_scratch);
            }
            if let Some(rr) = ring3d.as_mut() {
                rec_carousel(
                    &mut *recording,
                    card,
                    rr,
                    gfx,
                    still,
                    false,
                    now_ms,
                    map_scratch,
                );
            }
            if recording.live.is_some() {
                rec_pass(
                    &mut *recording,
                    card,
                    shell,
                    gfx.layer(),
                    gfx.client_scene_area(),
                    &pages,
                    still,
                    now_ms,
                );
            }
            if commit.is_some() || (shell.needs_frame() || ring_due) && !revealing {
                want_ticks.get_or_insert_with(rt::ticks);
            } else {
                want_ticks = None;
            }
            // (R777) a wanted frame held this pass, by what
            if commit.is_some() || shell.needs_frame() || ring_due {
                let k = if revealing && commit.is_none() {
                    Some(3)
                } else if gfx.busy() {
                    Some(0)
                } else if gfx.aside_held() {
                    Some(1)
                } else if held {
                    Some(2)
                } else {
                    None
                };
                if let Some(k) = k {
                    burst_held[k] = burst_held[k].saturating_add(1);
                }
            }
            if (commit.is_some() || (shell.needs_frame() || ring_due) && !revealing)
                && !gfx.busy()
                && !gfx.aside_held()
                && !held
            {
                let t0 = rt::ticks();
                let draw = commit.is_none_or(|(_, _, d)| d);
                // A sky step alone leaves the app composed ahead as it was.
                let sky_only = shell.only_sky_changed();
                if draw {
                    // The chart's line painted before the frame that shows
                    // it (painted only when still, a chart opened over the
                    // last one's line, then swapped: the owner's video,
                    // 2026-11-01, "a fully different line graph").
                    if rp_today::keep_graph(shell, pics, &mut graph_key) {
                        pages_check = true;
                    }
                    rp_today::keep_chart(shell, pics, &mut chart_key);
                    z_shell.run(|| shell.frame(frame));
                    // The window's backdrop, painted before the frame that
                    // reads it: straight into the renderer's picture, with
                    // the engine idle. What was painted ahead of this open
                    // (R547) is kept; only what is left is painted here.
                    if frame.floor_picture()
                        && shell.backdrop_key() != window_key
                        && let (Some(pc), Some(h), Some(backdrop)) =
                            (pc, window_pic, shell.backdrop_key())
                    {
                        let t0 = rt::ticks();
                        let begun = ahead.as_ref().is_some_and(|p| p.backdrop() == backdrop);
                        if !begun {
                            *ahead = Some(rp_app::aurora::Painter::new(backdrop));
                            (ahead_us, ahead_passes, ahead_ok) = (0, 0, true);
                        }
                        let mut ok = ahead_ok;
                        if let Some(p) = ahead.as_mut() {
                            ok &= backdrop_bands(
                                gfx,
                                pc,
                                h,
                                window_lit.is_some(),
                                p,
                                rp_app::aurora::BANDS,
                            );
                        }
                        *ahead = None;
                        ok &= gfx.floor_picture(pc, Some(h)).is_ok();
                        window_key = shell.backdrop_key();
                        let _ = writeln!(
                            RunLog,
                            "backdrop: {}, tint {:08X}, lightness {}, {} look, painted in {} us in this frame ({} us ahead of it in {} passes){}{}",
                            rp_app::aurora::Style::NAMES[backdrop.style as usize],
                            backdrop.tint,
                            backdrop.lightness,
                            if backdrop.light { "light" } else { "dark" },
                            rt::ticks().wrapping_sub(t0) / 13 * 4,
                            ahead_us,
                            ahead_passes,
                            if ok { "" } else { " (a write was refused)" },
                            if window_lit.is_some() {
                                ", with its copy lit for the glass"
                            } else {
                                ", no room for its copy lit for the glass (app glass has no streaks)"
                            }
                        );
                    }
                    // Today left: its picture kept by the next draw (one
                    // engine copy). Back to it: the frame starts from that
                    // picture, drawing only where Today's list differs from
                    // the one kept, or whole if it can't (the owner's ruling
                    // of 2026-11-12 on R191).
                    if shell.take_left_today()
                        && let Some(pc) = pc
                    {
                        let _ = gfx.keep_screen(pc);
                        if let Some(l) = recording.live.as_mut() {
                            (l.keep, l.kept) = (true, true);
                        }
                        let _ = writeln!(
                            RunLog,
                            "today: left at {now_ms} ms, its picture kept by the next draw"
                        );
                    }
                    if shell.take_from_kept() {
                        // While recording, only from a screen kept within
                        // the recording (the replay has none from before).
                        let kept_ok = recording.live.as_ref().is_none_or(|l| l.kept);
                        // Not under the Classic desktop (R687): its card's glass
                        // and icons come from the 3D compose, which the kept 2D
                        // copy lacks, so a seeded return showed the wallpaper
                        // alone until something else redrew.
                        let ok = kept_ok
                            && !shell.has_desk()
                            && pc.is_some_and(|pc| gfx.seed_next_frame(pc).is_ok());
                        if let Some(l) = recording.live.as_mut() {
                            l.seed = ok;
                        }
                        if !ok {
                            frame.damage(rp_draw::Rect::new(0, 0, W as u16, H as u16));
                        }
                        back_from_kept = Some((ok, frame.dirty().len()));
                    }
                    // Commands past the frame's room are dropped: never
                    // quietly (the tests walk every screen with the device's
                    // pictures; this names one they missed).
                    if frame.overflowed() && !overflow_logged {
                        overflow_logged = true;
                        let _ = writeln!(
                            RunLog,
                            "frame {}: full ({} commands), the rest dropped on {:?}",
                            frames + 1,
                            rp_draw::MAX_CMDS,
                            shell.screen()
                        );
                    }
                } else {
                    frame.clear();
                }
                if shell.screen() == rp_shell::Screen::Today && !sky_only {}
                // R442 L4: the first frame of a new look fades in.
                if draw
                    && let Some(was) = drawn_light.replace(shell.light())
                    && was != shell.light()
                    && look_fade(
                        gfx,
                        !was,
                        commit.is_some(),
                        pen_down || pen::line_down(),
                        now_ms,
                    )
                {
                    // The replay fades the screen it shows over the next
                    // frame as the display's mixer does (R557).
                    rec_event(
                        &mut *recording,
                        card,
                        now_ms,
                        rp_capture::event::FADE,
                        &[u8::from(!was)],
                    );
                }
                // A moving list's area changed in this frame, while a
                // recording runs: the 3D compose cuts it from the frame's
                // damage as it draws, and the recording must keep it, or
                // the replay never composes the list and keeps its old
                // pixels there (audit C112, 2026-12-06).
                let list_damage = if recording.live.is_some() {
                    list_damaged(frame)
                } else {
                    None
                };
                let drew = z_compositor.run(|| match (commit, pc) {
                    (Some((layer, aside, _)), Some(pc)) => {
                        let r = gfx.frame_commit(pc, frame, layer, aside, &mut gclock);
                        let cm = gfx.commits();
                        // A commit the service has no room for yet (Busy)
                        // is tried again next pass: counted, not a line
                        // each (an opening's ~230 of them, with their
                        // hand-off lines, filled the 64 KiB run log and
                        // dropped its last lines: emu-today, 2026-12-06).
                        if matches!(r, Err(rp_graphics::Error::Busy)) {
                            commits_busy += 1;
                        } else {
                            let _ = writeln!(
                                RunLog,
                                "hand-off: {now_ms} ms, {} (the last commit on line {:?}, {} late so far)",
                                match (layer.map(|l| l.src), aside) {
                                    (_, true) => "the app being composed aside for Reveal",
                                    (Some(Source::Picture(_)), _) =>
                                        "screen 0's chrome + a page on the layer",
                                    _ => "the layer off, the page drawn on screen 0",
                                },
                                cm.last_line,
                                cm.late
                            );
                            if let Err(e) = r {
                                let _ = writeln!(RunLog, "plane path: a commit refused ({e:?})");
                            }
                        }
                        r
                    }
                    _ => gfx.frame_moving(frame, &mut gclock),
                });
                // The 3D-composed lists (R414): a line when a list stops
                // going by the 3D core or its reason changes, at its first
                // composed frame, and every 256 frames of either kind
                // (emu-apps requires one; `logpace::Compose`).
                if let Some(st) = gfx.compose_stats()
                    && compose_seen.line(st.skipped, st.frames, st.why.map(|w| w as u8))
                {
                    let t = st.tiles;
                    let _ = writeln!(
                        RunLog,
                        "3d list: {} frames, {} rows drawn, tiles (content, banded, opaque, bare) {t:?}; {} by 2D (last {:?})",
                        st.frames,
                        st.rows,
                        st.skipped,
                        st.why.map(|w| w as u8)
                    );
                }
                // A moving list refused for room (R559, the owner's run
                // os-0009: "scrolling ... very slow and choppy"; Contacts'
                // list went by the 2D path 183 times, ~15 fps, the last
                // reason room: the compose gives its 3 MiB back each time a
                // list rests, and the pages' rebuild took it meanwhile).
                // Rule 0: Windows Mobile had no compositor to feed; Android
                // and iOS trim what isn't on screen when the app in front
                // needs memory (onTrimMemory, purgeable caches). Ours, as
                // the radar's (ADR-0027: the client gives back, the
                // service never evicts): Today's pages lend their pictures
                // while an app is open, Hourly (2.3 MB, seldom the page
                // returned to) first, then Now and 10 Day, and are made
                // again once Today is back and still.
                if matches!(
                    shell.screen(),
                    rp_shell::Screen::Today | rp_shell::Screen::Weather
                ) {
                    list_rounds = 0;
                } else if shell.screen() == rp_shell::Screen::Program
                    && let Some(st) = gfx.compose_stats()
                    // Any refusal for room (R581: since 8eb8be23 named each
                    // room check, none is `Why::Memory`, and this never ran)
                    && st.why.is_some_and(rp_graphics::compose::Why::room)
                    && st.skipped != list_room_seen
                    && list_rounds < 2
                    && let Some(pc) = pc
                {
                    list_room_seen = st.skipped;
                    let (free, largest) = gfx.pool_room();
                    while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
                    let round: &[usize] = if list_rounds == 0 { &[1] } else { &[0, 2] };
                    list_rounds += 1;
                    for &i in round {
                        if let Some((h, k)) = pages[i].take() {
                            if gfx.free_picture(pc, h).is_ok() {
                                pages_lent |= 1 << i;
                            } else {
                                pages[i] = Some((h, k));
                            }
                        }
                    }
                    pages_check |= pages_lent != 0;
                    let _ = writeln!(
                        RunLog,
                        "list: refused for room at {now_ms} ms (the pool {free} bytes free, its largest block {largest}): the pages lent their pictures: {pages_lent:#05b} (Hourly 0b010)"
                    );
                }
                // A frame refused draws nothing, yet the shell keeps its list
                // as drawn (the base the next frame's changes, a return to
                // Today's among them, are found against): the next frame is
                // drawn whole instead.
                if drew.is_err() {
                    shell.redraw_all();
                }
                // The screen recorder (R554): the frame drawn, recorded;
                // the screen drawn whole again while the recording lacks it.
                rec_owed(&mut *recording, shell);
                if drew.is_ok() && draw {
                    if let Some(a) = list_damage {
                        frame.damage(a);
                    }
                    rec_frame(
                        &mut *recording,
                        card,
                        shell,
                        frame,
                        pics,
                        window_key,
                        now_ms,
                    );
                }
                let t1 = rt::ticks();
                let us = t1.wrapping_sub(t0) / 13 * 4;
                if let Some((ok, areas)) = back_from_kept.take() {
                    let s = gfx.two_d().last;
                    let _ = writeln!(
                        RunLog,
                        "today: back at {now_ms} ms, CPU {us} us, {} ({areas} areas marked; {} blits, {} px converted)",
                        if ok && s.seeded {
                            "started from the picture kept as it was left"
                        } else if ok {
                            "the kept picture turned unusable: drawn whole"
                        } else {
                            "no kept picture to start from: drawn whole"
                        },
                        s.blits,
                        s.px_convert
                    );
                }
                if core::mem::take(&mut compare_frame) {
                    let _ = writeln!(
                        RunLog,
                        "compare: the whole screen redrawn over it: CPU {us} us"
                    );
                }
                // An app's window opening (R395): one line when it lands,
                // the device's times for `cargo xtask motion-cost`'s prices.
                {
                    let wait = gfx.two_d().last.wait_us;
                    let landed = frame.cmds().any(|c| {
                        matches!(
                            c,
                            rp_draw::Cmd::Layers {
                                op: rp_draw::LayerOp::Land
                            }
                        )
                    });
                    if shell.opening_app() || landed {
                        closing |= shell.closing_app();
                        let o = app_open.get_or_insert((now_ms, 0, 0));
                        o.1 += 1;
                        o.2 = o.2.max(wait);
                    }
                    if !shell.opening_app()
                        && let Some((t0, n, wait)) = app_open.take()
                    {
                        let _ = writeln!(
                            RunLog,
                            "{}: {now_ms} ms, the app's window {}: {n} frames (the capture's among them) in {} ms, the worst wait for the engine {wait} us; in depth on the planes: {}; onto the shown screen mid-way, since start: {}",
                            if core::mem::take(&mut closing) {
                                "close"
                            } else {
                                "open"
                            },
                            if landed {
                                "landed"
                            } else {
                                "ended early, drawn whole"
                            },
                            now_ms - t0,
                            if core::mem::take(&mut open_planes) {
                                "yes"
                            } else {
                                "no"
                            },
                            gfx.starts().shown_mid_depth
                        );
                        // (R777) graded as an opening: its frames' mean
                        // period (they aren't timed one by one here)
                        if n > 1 {
                            let mean = (now_ms - t0) * 1000 / u64::from(n);
                            let fps10 = if mean > 0 { 10_000_000 / mean } else { 0 };
                            let _ = writeln!(
                                RunLog,
                                "movement at {t0} ms (opening): {n} frames in {} ms, period median {mean} us (~{}.{} fps; the frames' mean), worst wait for the engine {wait} us; the app's window in depth (R777)",
                                now_ms - t0,
                                fps10 / 10,
                                fps10 % 10
                            );
                        }
                    }
                }
                if us > draw_us_worst {
                    draw_worst_at = (
                        now_ms,
                        shell.screen(),
                        shell.weather_page().0,
                        shell.animating(),
                    );
                }
                draw_us_worst = draw_us_worst.max(us);
                if revealing {
                    reveal_cpu = (
                        reveal_cpu.0.saturating_add(us),
                        reveal_cpu.1 + 1,
                        reveal_cpu.2.max(us),
                    );
                }
                queueing.add(us);
                last_frame_us = us;
                let s = gfx.two_d().last;
                if revealing {
                    for (k, v) in [
                        s.engine_us,
                        s.wait_us,
                        s.rects,
                        s.px_copy,
                        s.px_blend,
                        s.px_convert,
                        1,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        reveal_eng[k] = reveal_eng[k].saturating_add(v);
                    }
                }
                // The movement this frame belongs to (or starts). A step of
                // the living sky alone joins none (R777: an ambient pace of
                // its own, said on its own "sky:" line; stepping under 250
                // ms apart it chained 10 s of Today into the Weather
                // opening that followed and graded both at 18.5 fps).
                burst = match burst {
                    b if sky_only => b,
                    Some((first, last)) if now_ms - last <= BURST_GAP_MS => {
                        let asked = want_ticks.unwrap_or(t0);
                        match rp_today::logpace::period_us(pen_down, burst_ticks, asked, t0) {
                            Some(us) => burst_period.add(us),
                            None => burst_idle += 1,
                        }
                        Some((first, now_ms))
                    }
                    _ => {
                        burst_kind = 0;
                        burst_down = 0;
                        // (the moves and holds since the last movement
                        // ended are this one's start)
                        burst_moves = u32::from(pen_down);
                        burst_held = [0; 4];
                        *burst_cpu = Latency::new();
                        *burst_engine = Latency::new();
                        *burst_period = Latency::new();
                        burst_idle = 0;
                        burst_cost = cost::now();
                        (burst_bg_px, burst_rows, burst_reused) = (0, 0, 0);
                        Some((now_ms, now_ms))
                    }
                };
                want_ticks = None;
                if !sky_only {
                    burst_ticks = t0;
                    burst_cpu.add(us);
                    burst_down += u32::from(pen_down);
                    burst_kind |= if pen_down { BURST_FINGER } else { 0 }
                        | if shell.opening_app() || shell.closing_app() {
                            BURST_OPENING
                        } else {
                            0
                        }
                        | if shell.animating() { BURST_ANIM } else { 0 }
                        | if shell.sky_live() || shell.notice().is_some() {
                            BURST_LIVE
                        } else {
                            0
                        };
                    burst_bg_px += u64::from(s.background_px);
                    burst_rows += s.rows_written;
                    burst_reused += s.rows_reused;
                }
                let moving = shell.animating() || burst_cpu.summary().0 > 1;
                if us > SLOW_FRAME_US
                    && frames > 0
                    && (!REPLAY || LOOK_CHECK)
                    && (!moving || LOOK_CHECK)
                    && {
                        let uploads = s.atlases + s.glyphs + s.images;
                        let alike = moving
                            && uploads == 0
                            && slow_last.is_some_and(|(scr, w, t)| {
                                scr == shell.screen()
                                    && s.words.abs_diff(w) < 64
                                    && us.abs_diff(t) * 10 < t
                            });
                        if alike {
                            slow_alike += 1;
                            slow_alike_worst = slow_alike_worst.max(us);
                        } else {
                            slow_last = Some((shell.screen(), s.words, us));
                        }
                        !alike
                    }
                {
                    let _ = writeln!(
                        RunLog,
                        "slow frame {} at {} ms{}: {us} us (queueing {} us, wait {} us, background {} ({} px), rows written {} reused {}, {} rects, {} px dithered, {} command words, {} commands drawn; {} glyph atlases begun ({} evicted), {} glyphs and {} pictures uploaded; the engine's pixels {} copied, {} blended, {} text, {} converted, in {} blits; {} waits for the engine mid-frame, {} copied forward, {} from the cache, {} commands hidden under a panel)",
                        frames + 1,
                        now_ms,
                        if moving { " (moving)" } else { "" },
                        s.queue_us,
                        s.wait_us,
                        s.background,
                        s.background_px,
                        s.rows_written,
                        s.rows_reused,
                        s.rects,
                        s.px_dither,
                        s.words,
                        frame.cmds().count(),
                        s.atlases,
                        s.atlases_evicted,
                        s.glyphs,
                        s.images,
                        s.px_copy,
                        s.px_blend,
                        s.px_text,
                        s.px_convert,
                        s.blits,
                        s.waits,
                        s.forward,
                        s.cache_hits,
                        s.hidden
                    );
                }
                // Pictures drawn as nothing, by either renderer (R181).
                let cpu_new = cpu.missed.n.wrapping_sub(cpu_missed_seen);
                cpu_missed_seen = cpu.missed.n;
                for (n, last, by) in [
                    (s.pics_missed.n, s.pics_missed.last, "the 2D engine"),
                    (cpu_new, cpu.missed.last, "the CPU"),
                ] {
                    pics_missed = pics_missed.saturating_add(n);
                    if n > 0 && last != missed_said && missed_lines < 24 {
                        missed_said = last;
                        missed_lines += 1;
                        if let Some((pic, why)) = last {
                            let _ = writeln!(
                                RunLog,
                                "pictures not drawn by {by}: {n} in frame {} at {now_ms} ms, the last picture {:#x} ({} x {}): {why:?}; {pics_missed} so far",
                                frames + 1,
                                pic.key(),
                                pic.w,
                                pic.h
                            );
                        }
                    }
                }
                queue_worst = queue_worst.max(s.queue_us);
                wait_worst = wait_worst.max(s.wait_us);
                rebuilds += u32::from(s.background);
                frames += 1;
                if frames == 1 {
                    let _ = writeln!(RunLog, "{} first frame {us} us", rp_today::MARKER);
                    let _ = writeln!(
                        RunLog,
                        "start: the Today screen shown at {} ms after the image began",
                        rt::ticks().wrapping_sub(t_image) / TICKS_MS
                    );
                    // The emulator check waits for this on the serial port.
                    let (stalls, fifo_full) = (gfx.two_d().stalls, gfx.two_d().fifo_full);
                    let _ = writeln!(
                        PxaUart::new(rt::emergency_uart()),
                        "{} (engine stalls {stalls}, FIFO full {fifo_full})",
                        rp_today::MARKER,
                    );
                }
                if let Some(at) = pending.take() {
                    // Answered by this frame: counted when it shows.
                    showing = Some(showing.unwrap_or(at).min(at));
                }
            }

            // An answer with nothing left to draw on screen 0 (the layer's
            // alone, or nothing changed) isn't timed: kept, the next frame
            // whenever it came was charged with the wait (the run of
            // 2026-11-01: a "slow answer" of 9.9 s with no touch between).
            if pending.is_some() && !shell.needs_frame() && !gfx.busy() && !gfx.commit_pending() {
                pending = None;
            }

            // A movement over (no frame for a while): its one summary line.
            if let Some((first, last)) = burst
                && now_ms - last > BURST_GAP_MS
                && showing.is_none()
                && (!REPLAY || REPLAY_REALTIME)
            {
                burst = None;
                let (n, cpu_med, cpu_worst) = burst_cpu.summary();
                let (periods, per_med, _) = burst_period.summary();
                // Only the movements worth reading: under their target
                // (interaction.md, Motion: 60 fps when the finger drives it,
                // 30 the floor for the rest; the owner 2026-12-06: "60 fps,
                // 30 at the slowest") over five frames or more. A line each
                // filled the 64 KiB run log (138 lines, 31 KB, the owner's
                // run of 2026-10-31); the rest are counted, one line at the
                // end. `cargo xtask cardlog` grades every line (R562).
                let (kind, target) = burst_kind_name(burst_kind, burst_down * 2 > n);
                let slow = periods >= 4 && per_med > target;
                if kind == "repaint" {
                    repaints += 1;
                } else if n > 1 && !slow {
                    movements_quiet += 1;
                }
                if n > 1 && slow {
                    let c = cost::now();
                    let per =
                        |k: usize| u64::from(c[k].wrapping_sub(burst_cost[k]) / 13 * 4 / n.max(1));
                    let (_, eng_med, eng_worst) = burst_engine.summary();
                    let (_, per_med, per_worst) = burst_period.summary();
                    movement_lines(&MovementLine {
                        first: first as u64,
                        ms: (last - first) as u64,
                        kind,
                        frames: u64::from(n),
                        cost: [per(0), per(1), per(2)],
                        moves: u64::from(burst_moves),
                        held: burst_held,
                        per_med: u64::from(per_med),
                        per_worst: u64::from(per_worst),
                        cpu: [u64::from(cpu_med), u64::from(cpu_worst)],
                        engine: [u64::from(eng_med), u64::from(eng_worst)],
                        bg_px: burst_bg_px as u64,
                        rows: burst_rows as u64,
                        reused: burst_reused as u64,
                        idle: burst_idle as u64,
                    });
                }
            }

            // The look's fade: its next alpha, in the blanking (woken each
            // millisecond meanwhile, its last 2.2 ms waited on the CPU).
            // An app opening in depth: its fade and dimming, each
            // refresh, between its frames (rp_draw::depth).
            let in_depth = gfx.depth_poll(&mut gclock).is_some();
            open_planes |= in_depth;
            let fading = gfx.fade_poll(&mut gclock).is_some() | in_depth;
            // Sleep until the next reason to wake.
            // Never a loop without a pause (2026-10-13: sampling back to
            // back while the pen-detect line read "down" hung touch on the
            // device; sampling holds that line low, so it never recovered).
            // While a touch is in progress, or the line says so: every
            // PEN_DOWN_SLEEP_MS (5 ms was the build the owner called "much
            // better" on 2026-10-13, 1 ms "much worse" with the filter of
            // then). Pressure decides whether a touch is in progress.
            if !filter.down() && raw.is_none() && pen::line_down() {
                phantom = phantom.saturating_add(1);
            }
            let net_busy = net.as_ref().is_some_and(|n| n.waiting);
            // R753's music mode: a song playing is fed every few ms, as a
            // game's pump feeds its sound (an idle loop slept up to 50 ms).
            let music_on = sound::with(|p| {
                p.music
                    .as_ref()
                    .is_some_and(|m| m.song.is_some() && !m.paused)
            });
            let wait_ms: u32 = if pen::pending() > 0 {
                // (M4a) samples the thread took while the loop was busy:
                // the next at once
                1
            } else if showing.is_some()
                || fading
                || gfx.busy()
                || gfx.commit_pending()
                || net_busy
                || radar_job.is_some()
            {
                // A frame is with the engine or waiting for the blanking:
                // flip it as soon as it's due.
                1
            } else if shell.animating() {
                // A fling, a rebound or an entrance: the next frame as soon
                // as the last is on the screen.
                1
            } else if music_on {
                MUSIC_WAKE_MS
            } else if REPLAY && !replay_touching {
                // The pause before the next touch.
                replay_until.map_or(1, |u| u.saturating_sub(now_ms).clamp(1, 50) as u32)
            } else if filter.down() || pen::line_down() || replay_touching {
                PEN_DOWN_SLEEP_MS
            } else if pressed != rp_drv_pxa_keypad::Pressed::NONE {
                20
            } else if shell
                .backdrop_ahead()
                .is_some_and(|w| Some(w) != window_key && Some(w) != ahead_refused)
                && window_pic.is_some()
                && shell.sky_due_in(now_ms as u32).is_none_or(|d| d > 22)
            {
                // (R777) an app's backdrop owed ahead of its opening: a
                // slice between the sky's steps (the loop slept to each
                // step, where a frame is always wanted, and the slices
                // never ran: the motion replay's Weather opening painted
                // 130 ms of it in its first frame)
                1
            } else if let Some(due) = shell.sky_due_in(now_ms as u32) {
                // The living sky's next step, when it is due.
                due
            } else if shell.notice().is_some() {
                100
            } else {
                // The next minute, but look at the pen line every 50 ms
                // too: a touch must never depend on one interrupt alone
                // (on the device touch went dead after a hold, as if one
                // were missed; the counts in the run log will say).
                (60_000 - (now_ms % 60_000) as u32).clamp(1, 50)
            };
            if !filter.down() {
                // Re-arm pen-down, then re-check the level: an edge while it
                // was disarmed isn't remembered.
                pen_irq.done();
            }
            // Never past the next check-in: sleeping through the loader's
            // run limit returns us to it (or worse, the watchdog resets).
            let wait_ms = wait_ms.min(rt::check_in_every_ms()).max(1);
            let mut wait_ticks = wait_ms * TICKS_MS;
            // The frame in flight's own time, if sooner (R115: woken at its
            // flip's deadline, not up to a millisecond after).
            if let Some(due) = flip_due.filter(|_| gfx.busy() || gfx.commit_pending()) {
                let until = due.wrapping_sub(gclock.now_us()) as i32;
                wait_ticks = wait_ticks
                    .min((until.max(1) as u32).saturating_mul(13) / 4)
                    .max(1);
            }
            // R779 M3b: a press on what opens a program starts its file's
            // read in the sleeps until the release (the slot free: no
            // program open or held behind Today)
            press_ahead(&shell, &mut pack_ahead, open_slot, now_ms);
            // While a touch is in progress the pen is sampled at its proven
            // rate (PEN_DOWN_SLEEP_MS after the last sample: the filter's
            // thresholds were proven at it, docs/hw/touch.md), however often
            // the display wakes the loop. Commits due sooner are written
            // here without a sample (the first device run of the plane
            // path: samples 2-4 ms apart, strokes broken into short
            // touches, drags up and swipes lost).
            if (!REPLAY && !pen::on() && (filter.down() || pen::line_down()))
                || (REPLAY_REALTIME && (filter.down() || replay_touching))
            {
                let pen_at = sampled_at.wrapping_add(PEN_DOWN_SLEEP_MS * TICKS_MS);
                loop {
                    let left = pen_at.wrapping_sub(rt::ticks()) as i32;
                    if left <= 0 {
                        break;
                    }
                    let mut ticks = left as u32;
                    if gfx.busy() || gfx.commit_pending() {
                        if let Step::Wait(t) = gfx.poll(&mut gclock) {
                            let until = t.wrapping_sub(gclock.now_us()) as i32;
                            ticks = ticks.min((until.max(1) as u32).saturating_mul(13) / 4);
                        }
                    }
                    // (R779 M2: the card lent to storage's worker meanwhile,
                    // M3b: with the slot while a press's program is read)
                    let ahead = pack_lend(&mut pack_ahead, &mut prog_slots);
                    let back;
                    pen::loop_asleep(true);
                    (card, back) = sleep_lent(card, ahead, rt::ticks().wrapping_add(ticks.max(1)));
                    pen::loop_asleep(false);
                    pack_return(back, &mut pack_ahead, &mut prog_slots);
                    rt::check_in();
                }
                continue;
            }
            // Armed and slept on as one step (an alarm due at once fired
            // between the two and the loop slept until a key press: the
            // owner's run, 2026-10-31, 24 s frozen).
            // (R779 M2: the card lent to storage's worker meanwhile)
            let ahead = pack_lend(&mut pack_ahead, &mut prog_slots);
            let back;
            pen::loop_asleep(true);
            (card, back) = sleep_lent(card, ahead, rt::ticks().wrapping_add(wait_ticks));
            pen::loop_asleep(false);
            pack_return(back, &mut pack_ahead, &mut prog_slots);
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
