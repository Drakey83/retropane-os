//! Test image (ADR-0021): the device side of `rp-today` (see the library's
//! documentation): input, the tickless loop, the latency log.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

// The run log's lines as records, their words on the PC (os-slim F10):
// the device's code only (the PC's build of the shell logs nothing).
#[cfg_attr(target_os = "none", macro_use)]
extern crate rp_log_macro;

#[cfg(target_os = "none")]
mod oswifi;

#[cfg(target_os = "none")]
mod lent;
#[cfg(target_os = "none")]
mod oscover;
#[cfg(target_os = "none")]
mod osdays;
#[cfg(target_os = "none")]
mod osdir;
#[cfg(target_os = "none")]
mod oslogo;
#[cfg(target_os = "none")]
mod oslyrics;
#[cfg(target_os = "none")]
mod osradio;
#[cfg(target_os = "none")]
mod osrom;
#[cfg(target_os = "none")]
mod ossong;
#[cfg(target_os = "none")]
mod osspeed;
#[cfg(target_os = "none")]
mod osstreets;
#[cfg(target_os = "none")]
mod ostls;

#[cfg(any(target_os = "none", test))]
#[cfg_attr(not(target_os = "none"), allow(dead_code))]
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

    /// `{:?}` of a slice, the same text as the array's own (`[1, 2, 3]`),
    /// printed by one copy of the code an element type: `{:?}` of an array
    /// built a list printer for every length and tuple shape a log line
    /// printed (13 KB, docs/research/os-slim-2026-12-21.md F3).
    /// Three registers as `{:X?}` printed an `Option` of them
    /// (`Some((0, 0, 1AF))`), without that tuple's own printer (os-slim F3).
    struct HexThree(Option<(u32, u32, u32)>);
    impl core::fmt::Display for HexThree {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            match self.0 {
                Some((a, b, c)) => write!(f, "Some(({a:X}, {b:X}, {c:X}))"),
                None => f.write_str("None"),
            }
        }
    }

    /// A frame's moving list (`Frame::moving`) printed as `{:?}` printed
    /// it, with the rectangle's own printer and not the tuple's (os-slim
    /// F3).
    struct Moving(Option<(rp_draw::Rect, i32)>);
    impl core::fmt::Display for Moving {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            match &self.0 {
                Some((r, n)) => write!(f, "Some(({r:?}, {n}))"),
                None => f.write_str("None"),
            }
        }
    }

    /// An `Option` of a pair printed as `{:?}` printed it (`Some((1, 2))`,
    /// `None`), by the parts' own printers and not the tuple's and the
    /// option's (os-slim F3).
    pub(crate) struct OptPair<A, B>(pub(crate) Option<(A, B)>);
    impl<A: core::fmt::Display, B: core::fmt::Display> core::fmt::Display for OptPair<A, B> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            match &self.0 {
                Some((a, b)) => write!(f, "Some(({a}, {b}))"),
                None => f.write_str("None"),
            }
        }
    }

    /// Triples printed as `{:?}` printed a slice of them
    /// (`[(1, 2, 3), (4, 5, 6)]`), without the tuple's and slice's own
    /// printers (os-slim F3).
    pub(crate) struct Triples<'a>(pub(crate) &'a [(u16, u16, u32)]);
    impl core::fmt::Display for Triples<'_> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.write_str("[")?;
            for (i, (a, b, c)) in self.0.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "({a}, {b}, {c})")?;
            }
            f.write_str("]")
        }
    }

    struct Seq<'a, T>(&'a [T]);
    impl<T: core::fmt::Debug> core::fmt::Debug for Seq<'_, T> {
        #[optimize(size)]
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.write_str("[")?;
            for (k, v) in self.0.iter().enumerate() {
                if k > 0 {
                    f.write_str(", ")?;
                }
                v.fmt(f)?;
            }
            f.write_str("]")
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
    /// Its stores can be kept back while the 3D core reads it (R824).
    type Vram = rp_vram_map::Held<'static, rp_vram_map::StagingMem<'static, VramCpu, Upload>>;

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
    /// The icon maker (its contrast map, R629, kept out of `main`'s frame:
    /// the stack rule).
    /// A card's handle made empty in its place in the RAM pool, in a frame
    /// of its own: written in `main` its 320-byte temporary stayed in
    /// `main`'s frame and took rp-today past its stack's 75% line.
    #[inline(never)]
    fn no_card_in(
        slot: &'static mut core::mem::MaybeUninit<Option<(Card, u32)>>,
    ) -> &'static mut Option<(Card, u32)> {
        slot.write(None)
    }

    static MAKER: rt::Slot<rp_today::Maker<'static>> = rt::Slot::new();

    /// `make()` placed in `words` of the RAM pool, for the rest of the
    /// image's life (state kept out of `.bss`: the image must end a megabyte
    /// before the loader, Game Mode's). `None`: the words are too few.
    fn in_pool<T>(words: &'static mut [u32], make: impl FnOnce() -> T) -> Option<&'static mut T> {
        rp_hal_mem::uninit_in::<T>(rp_hal_mem::words_as_bytes_mut(words))
            .map(|(at, _)| at.write(make()))
    }

    /// The large clouds (R1274) unpacked into `masks`, their glyphs and
    /// fonts made in `made`; none (the small ones are drawn) if either
    /// fails, said in the log.
    #[inline(never)]
    fn large_clouds(
        masks: &'static mut [u32],
        made: &'static mut [u32],
    ) -> Option<&'static rp_shell::sky::Large> {
        use rp_shell::sky::{self, LARGE_BYTES, LargeGlyphs};
        let t0 = rt::ticks();
        let masks = rp_hal_mem::words_as_bytes_mut(masks).get_mut(..LARGE_BYTES)?;
        if let Err(e) = rp_today::unpack_large(rp_today::LARGE_PACKED, masks) {
            let _ = rp_logln!(RunLog, "large clouds: {e:?}, the small ones drawn");
            return None;
        }
        let masks: &'static [u8] = masks;
        let masks = <&'static [u8; LARGE_BYTES]>::try_from(masks).ok()?;
        let (glyphs, fonts) =
            made.split_at_mut(core::mem::size_of::<LargeGlyphs>().div_ceil(4) + 2);
        let glyphs: &'static LargeGlyphs = in_pool(glyphs, || sky::large_glyphs(masks))?;
        let fonts: &'static sky::Large = in_pool(fonts, || sky::large_fonts(glyphs))?;
        let _ = rp_logln!(
            RunLog,
            "large clouds unpacked: {} -> {LARGE_BYTES} bytes in {} us, {} fonts",
            rp_today::LARGE_PACKED.len(),
            rt::ticks().wrapping_sub(t0) / 13 * 4,
            fonts.len(),
        );
        Some(fonts)
    }

    /// The pages a [`rp_hal_mem::take_pages`] carve is on.
    fn pages_at(words: &[u32]) -> core::ops::Range<usize> {
        let at = words.as_ptr().addr();
        at..at + words.len() * 4
    }
    /// Touch to flush, then its parts: landing to verdict, frame + queueing,
    /// queue to flip; then the loop's period while the pen is down (the
    /// replay's: the first 256 of its ~530 count towards the median).
    /// One movement's frames (an entrance, a drag, a fling: frames less
    /// than [`BURST_GAP_MS`] apart): CPU, queue to flip, and the period
    /// between frames, summed up in one run-log line when it ends (the
    /// first device run's per-frame lines filled the 64 KiB log).
    /// R115's windowless frames kept for the summary (704 B: out of
    /// `main`'s frame, the stack rule).
    type Windowless = [(u32, [(u16, u16, u32); 3], usize, Option<(u32, u32)>); 16];
    static DIAL_IMGS: rt::Slot<[rp_draw::Image; rp_shell::station::DIALS.len()]> = rt::Slot::new();
    /// The SD card and the CF card: in `.bss`, not `main`'s frame.
    /// The wallpaper this image was built with (`RP_TODAY_WALLPAPER`).
    const WALL_NAME: &str = env!("RP_TODAY_WALLPAPER_NAME");

    /// Touch screen chip select and pen interrupt (docs/hw/touch.md).
    const TS_CS: u8 = 24;
    const TS_PENIRQ: u8 = 94;
    /// The 2700G's interrupt line (docs/hw/2700g.md).
    const GPU_LINE: u8 = 85;
    /// Passes the 2700G's line woke (V17), for the run log.
    static GPU_WAKES: rt::Global<u32> = rt::Global::new(0);
    /// The Power button's line (docs/hw/keypad.md: 1 = pressed).
    const POWER_GPIO: u8 = rp_drv_switches::POWER_GPIO;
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
    /// values: ~56 s of pen-down at ~7 ms a sample, ~380 KB of the card
    /// log's 4 MiB a run). It was 300 while every log was 64 KiB in RAM
    /// (2026-10-31), and is without a card log ([`RECORD_IN_RAM`]); R1017 (a tap read as movement) needs every press of
    /// a kit, the screen alignment's crosses among them, to tell the aim
    /// from the landing and the lift.
    const RECORD: u32 = 8000;
    /// And in a run with no card log: 14 KB of the run log's 64.
    const RECORD_IN_RAM: u32 = 300;
    /// The sleep between samples while a touch is in progress: 5 ms, with
    /// ~2 ms samples (X settles 32 conversions, not 256) a sample every ~7
    /// ms, the rate the filter's per-sample thresholds were proven at on
    /// the device (2026-10-14: 1 ms sleeps and ~6 ms samples; no tap
    /// pressed far). Shorter samples first, a faster rate only once the
    /// filter is checked at it (docs/hw/touch.md, "Faster samples").
    const PEN_DOWN_SLEEP_MS: u32 = 5;
    /// ... and in a drag, by the pen's thread (R1151): 333 a second, where
    /// Windows Mobile's 4 ms timer gives 234. The landing, a hold and the lift
    /// keep the 5 ms their rules were fitted at; the panel's settling alone
    /// takes 2.2, and 2 ms broke recorded strokes (rp-touch-cal's replay).
    const PEN_DRAG_SLEEP_MS: u32 = 3;

    /// The touch replay (`RP_TODAY_REPLAY`, `rp_today::replay`): the
    /// recording instead of the pen, its numbers on a `TR` line for the
    /// ratchet, the run ending by itself. The recorder is off in it (its
    /// lines go to the card as they are logged, a sector write each:
    /// quality audit C58, C59), unless `RP_TODAY_REPLAY_RECORD` keeps it
    /// on to measure what those lines cost.
    const REPLAY: bool = option_env!("RP_TODAY_REPLAY").is_some();
    /// K10's device proof: program picture slots held and a small frozen
    /// store, so the card tier copies, releases and reads back (a test image).
    const PAGING_TEST: bool = option_env!("RP_TODAY_PAGING_TEST").is_some();
    /// R689's parity walk (`RP_TODAY_PARITY_WALK`, `cargo xtask
    /// parity-walk`'s recording): every app worked by its taps and keys to
    /// prove its features from the log. The organiser's records stay in
    /// RAM and no settings are read or written, so the are neither seen
    /// nor touched.
    const PARITY_WALK: bool = option_env!("RP_TODAY_PARITY_WALK").is_some();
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
        /// The page that moved, a space before it (kind `page`), or "".
        page: [&'static str; 2],
        frames: u64,
        /// A frame's time between frames ([`cost`]'s counters, us).
        cost: [u64; cost::N],
        moves: u64,
        /// The passes a wanted frame was held: engine, aside, backdrop, reveal.
        held: [u32; 4],
        /// K9: the engine's passes by job (2D, flip, armed, 3D, aside,
        /// copy, commit, compose; index 0 unused)
        jobs: [u16; 9],
        per_med: u64,
        per_worst: u64,
        cpu: [u64; 2],
        engine: [u64; 2],
        bg_px: u64,
        rows: u64,
        reused: u64,
        /// A moving list's rows the CPU drew, and the frames the 3D core
        /// composed them in.
        list: [u32; 2],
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
        let _ = rp_logln!(
            RunLog,
            "movement at {} ms: between frames (R777): asleep {} us, music {} us, card asks {} us, apps drawing {} us, apps' other calls {} us, app switches {} us; {} pen moves; a frame held {} passes by the engine, {} the aside, {} the backdrop, {} a reveal (engine: 2D {}, flip {}, armed {}, 3D {}, aside {}, copy {}, commit {}, compose {})",
            m.first,
            m.cost[0],
            m.cost[1],
            m.cost[2],
            m.cost[3],
            m.cost[4],
            m.cost[5],
            m.moves,
            m.held[0],
            m.held[1],
            m.held[2],
            m.held[3],
            m.jobs[1],
            m.jobs[2],
            m.jobs[3],
            m.jobs[4],
            m.jobs[5],
            m.jobs[6],
            m.jobs[7],
            m.jobs[8]
        );
        let _ = rp_logln!(
            RunLog,
            "movement at {} ms ({}{}{}): {} frames in {} ms, period median {} us (~{}.{} fps), worst {} us; CPU median {} us, worst {} us; queue to flip median {} us, worst {} us; background rebuilt {} px, rows written {}, reused {}; list rows drawn {} in {} composed; {} waits for the stylus left out",
            m.first,
            m.kind,
            m.page[0],
            m.page[1],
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
            m.list[0],
            m.list[1],
            m.idle
        );
    }

    /// Where a slow movement's frames' CPU went, on average (R817; in the
    /// kits too since R1183: Music's page spent 10 ms a frame in no line).
    #[inline(never)]
    fn hand_in_line(first: u64, [a, b, c, d, n, queued, blits]: [u32; 7]) {
        let n1 = n.max(1);
        let _ = rp_logln!(
            RunLog,
            "movement at {first} ms: handing a frame in took, on average over {n}: its list {} us, its backdrop and fade {} us, the service {} us (the 2D engine's part {} us, {} blits), the lines after {} us (R817)",
            a / n1,
            b / n1,
            c / n1,
            queued / n1,
            blits / n1,
            d / n1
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
        let _ = rp_logln!(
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
    /// R188's measurement (the list of 2026-11-09 item 4): the touch replay
    /// held until this many ms after the Today screen first shows
    /// (`RP_TODAY_REPLAY_HOLD_MS`; 0, the ratchet's, starts at once), so
    /// the icon pack's reading and the pictures' making (2.8 s and 1.8 s on
    /// the X51v, run today-0081) are done before the first touch.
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
    /// `RP_TODAY_AUTO_GAME_LINK=<ms>`: that test starts this long after the PC
    /// has its link back with the cards offered (R1505: the start that stopped
    /// the X51v came 0.8 s after it), or at `AUTO_GAME_S` if it never does.
    const AUTO_GAME_LINK: Option<u64> = match option_env!("RP_TODAY_AUTO_GAME_LINK") {
        Some(v) => Some(parse_u64(v)),
        None => None,
    };
    /// When the PC had its link back with the cards offered (ms).
    static LINK_BACK: rt::Global<Option<u64>> = rt::Global::new(None);
    /// ... with the screen recorder on from 5 s before it
    /// (`RP_TODAY_AUTO_REC`), so that what was on the X51v's screen is seen
    /// after; the way back to the loader ends the recording.
    const AUTO_REC: bool = option_env!("RP_TODAY_AUTO_REC").is_some();
    /// The unattended app test (`RP_TODAY_AUTO_APP=<n>`, a test image only,
    /// never the OS's card kit): app program `n` (of `rp_app::system::APPS`)
    /// opened 10 s after the start as if its icon were tapped, then the
    /// loader again 20 s later, so a run on the X51v opens it with its the
    /// data and the PC reads the log (R714: Calendar faulted on the X51v
    /// only, not in the emulator).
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
    /// measure first): the performance monitor around each hot path
    /// ([`Zone`]), where its cycles go (work, waiting on data, full write
    /// buffers, instruction fetch) and why (misses a thousand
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

    /// Bands a pass: 8 rows each, ~0.47 ms a band with its lit copy in
    /// the emulator's count, so a pass gives it under 4 ms.
    const AHEAD_BANDS: usize = 8;
    /// The reminder's chime ([`rp_audio::chime::REMINDER`]): its level
    /// (0-100), each note's amplitude and the bytes of its DMA ring. A test
    /// kit's build (`cargo xtask apps-kit` sets `RP_KIT_QUIET`) plays at the
    /// test level, 5% of full amplitude (the codec's taper: level 22 is
    /// 4.8%, xtask's `xashkit::TEST_LEVEL`; 2026-11-23: every test at 5%);
    /// the builds at 70.
    const CHIME_LEVEL: u32 = if option_env!("RP_KIT_QUIET").is_some() || UNATTENDED {
        22
    } else {
        70
    };
    const CHIME_AMPLITUDE: u16 = 12_000;
    /// A build that runs unattended (a replay, the paging, look or sound
    /// test): every sound it makes is held at the test level, the music's
    /// and the headset's included, whatever the saved volume or a tap on
    /// the volume says. 2026-12-15: the motion replay tapped into Music
    /// and played the songs at the level on the dock; the rule since
    /// 2026-11-23 is every test at 5%.
    const UNATTENDED: bool = option_env!("RP_KIT_QUIET").is_some()
        || REPLAY
        || PAGING_TEST
        || LOOK_CHECK
        || SOUND_TEST
        || WALL_TEST
        || clocksoak::ON
        || option_env!("RP_TODAY_AUTO_FILM").is_some()
        || grouptest::ON
        || soundcost::ON
        || crate::osradio::CHECKING;
    /// The startup sound is dropped if the store hasn't said how loud by
    /// this long into the loop (ms): late, it would belong to nothing seen.
    const OWN_SOUND_BY_MS: u64 = 3_000;
    /// O5 P2's check (`cargo xtask emu-today-wall`, and the X51v's): the
    /// apps' wall tried as the OS starts (`image/wall.rs`), then back to the
    /// loader.
    const WALL_TEST: bool = option_env!("RP_TODAY_WALL_TEST").is_some();
    /// The level an unattended build holds every sound under (0-100, the
    /// codec's audio taper, the music's scale): 22 is 4.8% of full
    /// amplitude, the 5% (`xashkit::TEST_LEVEL`, [`CHIME_LEVEL`]; level 5
    /// is -49 dB, silent: the user's, 2026-11-23).
    const UNATTENDED_LEVEL: u32 = 22;
    /// `v` as an unattended build may play it ([`UNATTENDED`]).
    pub(crate) const fn out_level(v: u32) -> u32 {
        if UNATTENDED && v > UNATTENDED_LEVEL {
            UNATTENDED_LEVEL
        } else {
            v
        }
    }
    /// The speaker's ring: the reminder's chime and the music. R769 (kit
    /// os-0029: the speaker where Windows Mobile plays the file clean):
    /// 128 KB, 743 ms at 44.1 kHz, in [`SPK_PARTS`] parts each refilled as
    /// the engine leaves it, so the loop may be held about 650 ms before a
    /// sound repeats (64 KB in two halves held 186 ms). Windows Mobile
    /// refills from the DMA interrupt; one loop has no interrupt, so the
    /// ring is long and the work a part at a time. The most the audio
    /// channel's 32 descriptors carry (`dma_map`: 4 KB each) with no RAM
    /// taken from any other image.
    const CHIME_RING: usize = 131_072;
    /// The song cache (R779 M1b): a song read ahead into RAM, so the
    /// player decodes from RAM and never waits on the card: 256 KB is ~16 s
    /// of a 128 kbps MP3 and ~1.5 s of the heaviest FLAC, past os-0030's
    /// longest stall (836 ms).
    const SONG_CACHE: usize = 262_144;
    /// Bluetooth's four DMA buffers (R866, R748), each on its cache lines
    /// with room for its alignment.
    const BT_ROOMS_BYTES: usize = 2
        * (core::mem::size_of::<rp_bt_x51v::Room>() + core::mem::align_of::<rp_bt_x51v::Room>())
        + 2 * (core::mem::size_of::<rp_bt_x51v::RxRoom>()
            + core::mem::align_of::<rp_bt_x51v::RxRoom>());
    /// The sleep timer's fade (ms), R763: today's players fade, Windows
    /// Mobile had no sleep timer.
    const SLEEP_FADE_MS: u32 = 20_000;
    /// The speaker ring's parts (4 KB, 23 ms each: the DMA's descriptors').
    const SPK_PARTS: usize = rp_player::speaker::PARTS;
    /// R779 M1b-2: the sound thread's stack (words): 32 KB, the decoder's
    /// path well inside it (the whole image's deepest is 37 KB of 64, the
    /// song path with the loop's frames under it).
    const SOUND_STACK_WORDS: usize = 8192;
    /// R779 M2: storage's worker's stack (words): 16 KB, its job a FAT
    /// read of one piece under the shell's loop's frames (the loop sleeps
    /// then: its frames are short).
    const STORAGE_STACK_WORDS: usize = 4096;
    /// R779 M2: storage's worker's piece of a song: 8 KB, about 10 ms on
    /// the X51v's card (os-0030: 32 KB took up to 41 ms), so a piece fits
    /// in the loop's sleep between two frames of a movement.
    const STORAGE_PIECE: usize = 8 * 1024;
    /// R779 M1b-2: the sound thread on (`RP_TODAY_SOUND_THREAD=0` builds the
    /// loop refilling alone, as before; with `RP_TODAY_SOUND_TEST` the
    /// threads run and the sound's refills nothing, as the music's decoders
    /// are a program only a scheduled thread may call since os-slim F5).
    /// R779 M1b-2's emulator check (`cargo xtask emu-today-sound`): song 0
    /// of the card played from 2 s, the loop held 2 s at 4 s into it (as
    /// os-0030's longest steps), stopped at 10 s and back to the loader.
    const SOUND_TEST: bool = matches!(option_env!("RP_TODAY_SOUND_TEST"), Some(v) if v.len() == 1 && matches!(v.as_bytes()[0], b'1' | b'2'));
    /// The OS's 2700G clock (ADR-0035, the vote of 2026-12-15): the
    /// divide-2 top rung, 149.50 / 2 (the cores at 74.75 MHz, Intel's rated
    /// 75; the ladder ruled 2026-10-29, R103's soak inside the region and
    /// GC2DE's at screen 1 both clean), stepped to as the graphics service
    /// is set up and again after a game (whose runner puts Windows Mobile's
    /// back), Windows Mobile's put back on the way out and on a crash.
    /// Windows Mobile runs it at 49.83 MHz; K9 measured Calendar's list
    /// renders 17.1 ms here against 18-23.5. `RP_TODAY_CLOCK_WM=1` keeps
    /// Windows Mobile's (a comparison image).
    const CLOCK_TOP: bool = option_env!("RP_TODAY_CLOCK_WM").is_none();
    /// Windows Mobile's 2700G clock put back before a game takes the chip
    /// (os-0038, R808: testing showed the whole screen garbled leaving
    /// Half-Life, the first kit to hand the runner the chip at the OS's
    /// 149.50 / 2; the runner's ladder and soaks start from Windows
    /// Mobile's and it puts that back as it ends), the service told, the
    /// run log said. [`clock_top`] steps up again after the game.
    #[inline(never)]
    fn clock_wm(gfx: &mut Graphics<'static, rp_hal_pxa27x::Mmio, Vram>, when: &str) {
        use rp_drv_mbx_display::clock;
        let regs = &mut gfx.two_d().parts().0.regs;
        let a = clock::in_the_dark(regs, rt::delay_us, |regs| {
            clock::put_back(regs, rt::delay_us, set_cs3)
        });
        let under = rp_drv_mbx_display::ack_events(regs, GFX_UNDERRUN) & GFX_UNDERRUN != 0;
        gfx.clock_changed();
        let _ = rp_logln!(
            RunLog,
            "clock: Windows Mobile's 2700G clock put back {when}: {a:?}; underrun flag {under}"
        );
    }
    /// The 2700G tried and, where its engine doesn't answer, reset whole and
    /// rebuilt ([`rp_drv_mbx_display::rebuild`], its memory lost): a run that
    /// ends on frames the chip never finished leaves it so, and a core reset
    /// doesn't bring it back (Heretic's second run on the X51v, 2026-12-29:
    /// the next start drew nothing and hung on the wait before the game;
    /// R344, Half-Life's runner having this from its own first such run).
    #[inline(never)]
    #[optimize(size)]
    fn chip_mended(two_d: &mut Mbx2dRenderer<rp_hal_pxa27x::Mmio, Vram>, when: &str) {
        use rp_drv_mbx_display::{clock, rebuild};
        two_d.parts().0.reset(rt::delay_us);
        if two_d.finish() {
            return;
        }
        let t0 = rt::ticks();
        set_cs3(clock::CS3_LONG);
        let r = rebuild::run(&mut two_d.parts().0.regs, rt::delay_us);
        set_cs3(clock::CS3_WM);
        two_d.parts().0.reset(rt::delay_us);
        let ok = two_d.finish();
        let _ = rp_logln!(
            RunLog,
            "2700G: stuck {when}: reset and rebuilt in {} us, the display {}, {} writes read back differently, the engine {}",
            rt::ticks().wrapping_sub(t0) / 13 * 4,
            if r.sending() {
                "sending"
            } else {
                "NOT sending"
            },
            r.off_by,
            if ok { "answers" } else { "STILL STUCK" }
        );
    }
    /// Whether the 2700G runs at the OS's own speed now.
    fn clock_is_top(gfx: &mut Graphics<'static, rp_hal_pxa27x::Mmio, Vram>) -> bool {
        use rp_drv_mbx_display::clock::Rung;
        let now = Rung::now(&mut gfx.two_d().parts().0.regs);
        (now.speed, now.div) == (Rung::TOP.speed, Rung::TOP.div)
    }

    /// The 2700G to [`CLOCK_TOP`]'s rung (put back to Windows Mobile's if
    /// the step fails), the service told, the run log said.
    #[inline(never)]
    fn clock_top(gfx: &mut Graphics<'static, rp_hal_pxa27x::Mmio, Vram>, when: &str) {
        use rp_drv_mbx_display::clock;
        use rp_hal_api::RegisterBus as _;
        use rp_today::bustiming;
        let regs = &mut gfx.two_d().parts().0.regs;
        let a = clock::in_the_dark(regs, rt::delay_us, |regs| {
            bustiming::top(regs, rt::delay_us, set_cs3, bustiming::CS3_FAST)
        });
        let under = rp_drv_mbx_display::ack_events(regs, GFX_UNDERRUN) & GFX_UNDERRUN != 0;
        let (pll, clk) = (regs.read32(clock::COREPLL), regs.read32(clock::MBXCLK));
        if a.is_none() {
            let _ = clock::put_back(regs, rt::delay_us, set_cs3);
        }
        gfx.clock_changed();
        let _ = rp_logln!(
            RunLog,
            "clock: the 2700G to 149.50 / 2 {when}: {a:?}; COREPLL {pll:08x} MBXCLK {clk:08x}; MSC1 {:08x}; underrun flag {under}{}",
            rp_hal_pxa27x::diag::msc1(),
            if a.is_none() {
                "; failed, Windows Mobile's put back"
            } else {
                ""
            }
        );
    }
    /// R969: the core at its turbo point, never a clock left behind. The
    /// image inherits the loader's clock, and a trip home from the standby
    /// screen (turbo off, 208 MHz) left the loader there: every image after
    /// it ran at a third of the speed, Half-Life 15.7 fps against ~26
    /// (today-0211 to 0215; the wallpaper's convert 411 ms against 139).
    /// Turbo goes on only from the point the standby screen leaves
    /// ([`clocks::Point::turbo_left_off`]: no PLL relock, the bus
    /// unchanged); any other point is logged and left alone. Said in the run log at the start and at the
    /// way home, so a slow inherited clock shows in every log.
    #[inline(never)]
    pub(crate) fn core_full_speed(when: &str) {
        use rp_hal_pxa27x::clocks;
        let p = clocks::read().point();
        let found = p.core_khz() / 1000;
        let fixed = p.turbo_left_off();
        if fixed {
            clocks::set_turbo(true);
        }
        let _ = rp_logln!(
            RunLog,
            "clock: the core at {} MHz {when} (found at {found}{})",
            clocks::read().point().core_khz() / 1000,
            if fixed { ", turbo off: on" } else { "" }
        );
    }
    /// R858: turbo off in every sleep of the OS's, back on at its wake
    /// (`rt::idle_turbo_off`): 13 mA asleep by run power-0002's true scale,
    /// no relock, both clocks proven on the X51v. Off until the docked
    /// `rp-power` run says what each wake pays for it; the battery's
    /// comparison image sets it.
    const IDLE_SLOW: bool = option_env!("RP_TODAY_IDLE_SLOW").is_some();
    /// The share asleep in the battery log (R659, R858): off until the
    /// counted sleep has run on the X51v (`rt::count_sleeps`).
    pub(crate) const SLEEP_LOG: bool = option_env!("RP_TODAY_SLEEP_LOG").is_some();
    /// The charge rate's pin lowered while the battery is hot (R741): off,
    /// the pin never written, until it has run attended.
    const CHARGE_CUT: bool = option_env!("RP_TODAY_CHARGE_CUT").is_some();
    /// [`IDLE_SLOW`] while the OS has the X51v; never under a game, whose
    /// frame waits are short.
    pub(crate) fn idle_slow(on: bool) {
        if IDLE_SLOW {
            rt::idle_turbo_off(on);
            let _ = rp_logln!(RunLog, "clock: turbo off while asleep: {on}");
        }
    }
    // `RP_TODAY_CS3_FAST`: the 2700G's bus at its own timing, not Windows
    // Mobile's, and `RP_TODAY_CF_FAST`: the CF card at its own
    // ([`tune_cf`]). Proven on the X51v by test programs only, so each is
    // off until its own first run in the OS, one at a time, with the user
    // there (the coordinator, 2026-12-26).
    use rp_today::bustiming::CF_FAST;
    /// `RP_TODAY_CF_DMA`: the CF card read by DMA from its window, here and
    /// in a game's swap (`rp_kernel_os`), not by 16-bit loads. Reads only:
    /// writes are the CPU's either way. Run on the X51v by `rp-storfast`
    /// alone, so off as those two are.
    const CF_DMA: bool = option_env!("RP_TODAY_CF_DMA").is_some();
    /// The display's underrun flag (`DINTRS` bit 4): a clock change parks
    /// the system clock on its reference a moment (G4).
    const GFX_UNDERRUN: u32 = 1 << 4;
    fn set_cs3(c: rp_drv_mbx_display::clock::Cs3) {
        let _ = rp_hal_pxa27x::diag::set_cs3_vlio(c.0, c.1, c.2);
    }
    /// Windows Mobile's clock and bus timing back ([`CLOCK_TOP`]'s crash
    /// path: no state kept).
    fn clock_put_back() {
        // the core's voltage up before anything else (ADR-0031)
        lowvolts::rescue();
        // awake first: asleep, the display's registers freeze the X51v
        if still::ON {
            still::rescue();
        }
        // and a panel whose supplies are off shows no crash at all
        darkpanel::rescue();
        if let Some((mut regs, _)) = rp_hal_x51v::devices::emergency_mbx() {
            // and a crash at a night level still readable
            let _ = rp_drv_mbx_display::clock::put_back_lit(&mut regs, rt::delay_us, set_cs3);
        }
    }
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
        let _ = rp_log!(RunLog, "today cards:");
        for (id, pic) in shell.today_cards() {
            let _ = match pic {
                Some(p) => rp_log!(
                    RunLog,
                    " {id}:{:#x}{}",
                    p.key(),
                    if pics.is_live(p) { "" } else { " stale" }
                ),
                None => rp_log!(RunLog, " {id}:none"),
            };
        }
        let _ = writeln!(RunLog);
    }

    /// Card file `stem`'s bytes from `off` into `out` (all of it), across
    /// its parts (`<stem>A.PAK`, `B`,..., each [`rp_today::PACK_PART`]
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
        /// The longest pass (us).
        held: u32,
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
    type CfDisk = rp_drv_cf::CfCard<Mmio, Mmio, Option<rp_hal_pxa27x::dma::Dma>>;

    /// Either card behind one type (R788): every file system path the
    /// image runs on a card (FAT and exFAT, reading and writing) is built
    /// once for both, not once a card; the SD card's own calls (its
    /// identity for the kernel and the card log) reach inside.
    pub(crate) enum Card {
        Sd(SdDisk),
        Cf(CfDisk),
    }

    /// R795 (M2): a card log sector sent to the SD card and maybe still
    /// programming. While it is, nothing but a poll may reach the card, so
    /// every read and write through [`Card`] settles it first; the storage
    /// worker polls instead and gives its sleep back. One SD card, so one
    /// flag.
    static SENT: rt::Global<bool> = rt::Global::new(false);
    /// Whether [`SENT`] is a run ([`Card::send_run`]), and whether the last
    /// run failed as the card programmed it: told to its sender, whoever
    /// settled it (never for a log sector lost).
    static RUN: rt::Global<(bool, bool)> = rt::Global::new((false, false));

    /// The SD card's reads that failed whole and gave their blocks one by one
    /// ([`rp_today::cardback::failing`]).
    pub(crate) static RESCUED: core::sync::atomic::AtomicU32 =
        core::sync::atomic::AtomicU32::new(0);

    /// The card's sectors kept (R801, [`rp_today::sectors`]): taken out for
    /// each read and put back, so nothing is locked while the card answers.
    /// Only the card's one owner reaches it.
    static KEPT_SECTORS: rt::Global<Option<&'static mut rp_today::sectors::Sectors>> =
        rt::Global::new(None);

    /// Which visit the card in the SD slot is on (0: the one the system
    /// started with is in): every sector number the system gives is checked
    /// against it ([`rp_today::cardback::sector`]).
    static VISIT: rt::Global<u32> = rt::Global::new(0);

    /// Whether another card than the system's own is in the SD slot: the
    /// user's files on it are read and written, the system's own (its keys,
    /// its settings) never are.
    pub(crate) fn visiting() -> bool {
        VISIT.with(|v| *v != 0)
    }

    /// The sectors kept let go: something else drove the card (a game), or
    /// it is another one.
    pub(crate) fn forget_sectors() {
        KEPT_SECTORS.with(|k| {
            if let Some(k) = k {
                k.forget();
            }
        });
    }

    impl rp_hal_api::BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), rp_hal_api::BlockError> {
            // a card that has just left its slot is no card (R1168)
            if switches::moved(self) {
                return Err(rp_hal_api::BlockError::Device);
            }
            let lba = self.sector(lba)?;
            self.settle_sent();
            let Some(kept) = KEPT_SECTORS.with(Option::take) else {
                return match self {
                    Self::Sd(c) => c.read_blocks(lba, buf),
                    Self::Cf(c) => c.read_blocks(lba, buf),
                };
            };
            let r = match self {
                Self::Sd(c) => {
                    let r = kept.read(c, 1, lba, buf);
                    RESCUED.store(c.read_fallbacks(), core::sync::atomic::Ordering::Relaxed);
                    r
                }
                Self::Cf(c) => kept.read(c, 2, lba, buf),
            };
            KEPT_SECTORS.with(|k| *k = Some(kept));
            r
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), rp_hal_api::BlockError> {
            if switches::moved(self) {
                return Err(rp_hal_api::BlockError::Device);
            }
            let lba = self.sector(lba)?;
            self.settle_sent();
            self.wrote(lba, buf.len());
            match self {
                Self::Sd(c) => c.write_blocks(lba, buf),
                Self::Cf(c) => c.write_blocks(lba, buf),
            }
        }
    }

    impl Card {
        /// Whether the card log has to wait: the card may not be written.
        pub(crate) fn no_log(&self) -> bool {
            match self {
                Self::Sd(c) => c.is_read_only() || visiting(),
                Self::Cf(_) => false,
            }
        }
        /// The sector of this card known as `lba`; an error when that is
        /// another card's.
        fn sector(&self, lba: u32) -> Result<u32, rp_hal_api::BlockError> {
            match self {
                Self::Sd(_) => rp_today::cardback::sector(VISIT.with(|v| *v), lba)
                    .ok_or(rp_hal_api::BlockError::Device),
                Self::Cf(_) => Ok(lba),
            }
        }
        /// `len` bytes from sector `lba` about to be written: nothing old of
        /// them kept.
        fn wrote(&self, lba: u32, len: usize) {
            let of = if matches!(self, Self::Sd(_)) { 1 } else { 2 };
            KEPT_SECTORS.with(|k| {
                if let Some(k) = k {
                    k.written(of, lba, (len / BLOCK) as u32);
                }
            });
        }
        /// R795: the sector the card log sent, programmed before anything
        /// else reaches the card (a wait only when one is still pending).
        #[inline(never)]
        pub(crate) fn settle_sent(&mut self) {
            if let Self::Sd(c) = self
                && SENT.with(|s| core::mem::take(s))
                && c.settle().is_err()
            {
                RUN.with(|r| r.1 |= r.0);
            }
        }
        /// R795: whether the card is free for a card log sector now: none
        /// pending, or the pending one programmed (a poll, never a wait).
        pub(crate) fn log_ready(&mut self) -> bool {
            match self {
                Self::Sd(c) if SENT.with(|s| *s) => {
                    let done = c.programmed().unwrap_or_else(|_| {
                        RUN.with(|r| r.1 |= r.0);
                        true
                    });
                    if done {
                        SENT.with(|s| *s = false);
                    }
                    done
                }
                _ => true,
            }
        }
        /// R795: a card log sector to the SD card, its programming not
        /// waited for ([`log_ready`](Self:log_ready) before the next); the
        /// CF card's written as before.
        pub(crate) fn send_log(&mut self, lba: u32, sector: &[u8; BLOCK]) -> bool {
            if switches::moved(self) {
                return false;
            }
            let Ok(lba) = self.sector(lba) else {
                return false;
            };
            self.settle_sent();
            self.wrote(lba, BLOCK);
            match self {
                Self::Sd(c) => {
                    let ok = c.send(lba, sector).is_ok();
                    RUN.with(|r| r.0 = false);
                    SENT.with(|s| *s = ok);
                    ok
                }
                Self::Cf(c) => rp_hal_api::BlockDevice::write_blocks(c, lba, sector).is_ok(),
            }
        }
        /// Whole sectors to the SD card, its programming not waited for
        /// ([`sent`](rp_today:facecard:Sends:sent) says when it is
        /// done); the CF card's written as before.
        #[inline(never)]
        fn send_run(&mut self, lba: u32, buf: &[u8]) -> Result<(), rp_hal_api::BlockError> {
            self.settle_sent();
            RUN.with(|r| *r = (true, false));
            self.wrote(lba, buf.len());
            match self {
                Self::Sd(c) => {
                    let r = c.send_many(lba, buf);
                    SENT.with(|s| *s = r.is_ok());
                    r.map_err(|_| rp_hal_api::BlockError::Device)
                }
                Self::Cf(c) => rp_hal_api::BlockDevice::write_blocks(c, lba, buf),
            }
        }
        /// The SD card's transfers made by DMA so far (`None`: the CF card).
        pub(crate) fn dma_runs(&self) -> Option<u32> {
            match self {
                Self::Sd(c) => Some(c.host().dma_transfers()),
                Self::Cf(_) => None,
            }
        }
        /// The SD card's multi-block writes so far (`None`: the CF card).
        pub(crate) fn write_runs(&self) -> Option<rp_drv_pxa_mmc::WriteRuns> {
            match self {
                Self::Sd(c) => Some(c.host().write_runs()),
                Self::Cf(_) => None,
            }
        }
        /// The SD card's writes in the old order, or not (R1344; the run
        /// that compares the two alone).
        pub(crate) fn early(&mut self, on: bool) {
            if let Self::Sd(c) = self {
                c.host_mut().set_early(on);
            }
        }
        /// The SD card's write runs only the answer to the stop told had
        /// failed (R1344).
        pub(crate) fn told_at_stop(&self) -> u32 {
            match self {
                Self::Sd(c) => c.told_at_stop(),
                Self::Cf(_) => 0,
            }
        }
        /// The SD card's own number (R1344's test).
        pub(crate) fn cid(&mut self) -> Option<[u32; 4]> {
            match self {
                Self::Sd(c) => c.cid().ok(),
                Self::Cf(_) => None,
            }
        }
        /// The most blocks one of the SD card's write commands brings
        /// (R1344's test, which must still be able to lose the old way).
        pub(crate) fn runs_of(&mut self, blocks: u32) {
            if let Self::Sd(c) = self {
                c.runs_of(blocks);
            }
        }
        /// The SD card's blocks erased (R1344's test, its own file only).
        pub(crate) fn erase(&mut self, lba: u32, blocks: u32) -> bool {
            match self {
                Self::Sd(c) => c.erase(lba, blocks).is_ok(),
                Self::Cf(_) => false,
            }
        }
        /// The SD card let go and taken again (R1344's test).
        pub(crate) fn reselect(&mut self) -> bool {
            match self {
                Self::Sd(c) => c.reselect().is_ok(),
                Self::Cf(_) => false,
            }
        }
        /// The SD card's writes by DMA from now on, or not, if its reads
        /// are; whether they are.
        pub(crate) fn writes_by_dma(&mut self, on: bool) -> bool {
            match self {
                Self::Sd(c) => {
                    let reads = c.host().dma_allowed().0;
                    c.host_mut().set_dma(reads, on && reads);
                    on && reads
                }
                Self::Cf(_) => false,
            }
        }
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
        /// The CF card's timings, for its next driver ([`tune_cf`]).
        fn cf_timing(&self) -> Option<(u32, u32)> {
            match self {
                Self::Sd(_) => None,
                Self::Cf(c) => c.timings(),
            }
        }
    }

    impl rp_today::facecard::Sends for Card {
        fn send(&mut self, lba: u32, buf: &[u8]) -> Result<(), rp_hal_api::BlockError> {
            self.send_run(lba, buf)
        }
        fn sent(&mut self) -> Result<bool, rp_hal_api::BlockError> {
            if !self.log_ready() {
                return Ok(false);
            }
            if RUN.with(|r| core::mem::take(&mut r.1)) {
                return Err(rp_hal_api::BlockError::Device);
            }
            Ok(true)
        }
    }

    /// The CF card, adopted as the loader left it when its card log is on
    /// (the loader attached it; no power or reset line is touched here:
    /// a card the loader didn't attach is left alone), and its first
    /// partition's start.
    #[inline(never)]
    fn take_cf_card() -> Option<(Card, u32)> {
        switches::watch();
        if CF_OUT.with(|o| *o) || rt::gpio_moved(rp_hal_x51v::board::CF_DETECT) {
            return None;
        }
        let sectors = rp_hal_x51v::cardsink::current()
            .map(|s| s.cf_sectors)
            .filter(|&n| n > 0)?;
        let (attr, common) = rp_hal_x51v::devices::take_cf()?;
        let mut cf = rp_drv_cf::CfCard::adopt(attr, common, sectors);
        // R788: a block of sectors a data request, if the card offers it
        // (plain commands stay valid for the loader's card log)
        let m = cf.take_multiple();
        let _ = rp_logln!(
            RunLog,
            "cf: {} sectors a data request{}, the socket at {:#x}",
            m.max(1),
            if m > 1 {
                " (MULTIPLE mode)"
            } else {
                " (the card offers no MULTIPLE mode)"
            },
            rp_hal_x51v::devices::cf_mem_timing().unwrap_or(0)
        );
        let mut block = [0u8; BLOCK];
        rp_hal_api::BlockDevice::read_blocks(&mut cf, 0, &mut block).ok()?;
        let start = mbr_partitions(&block)
            .and_then(|p| p[0])
            .map_or(0, |p| p.start);
        forget_sectors();
        let dma = if CF_DMA || grouptest::ON {
            // (the drivers' test holds the engine and leaves the card at
            // 16-bit loads: only its own round, asked for, tries it)
            if CF_DMA {
                cf.prove_window();
            }
            rt::take_dma(rp_hal_pxa27x::dma_map::CF)
        } else {
            None
        };
        let phys = rp_hal_x51v::devices::cf_common_phys().unwrap_or(0);
        let mut card = Card::Cf(cf.with_dma(dma, phys));
        let was = rp_today::cardback::seen(&mut card, start, sectors);
        CF_WAS.with(|w| *w = was);
        if CF_FAST {
            tune_cf(&mut card, start);
        }
        Some((card, start))
    }

    /// The CF socket's timing register, for `CfCard::tune`.
    struct CfSocket;

    impl rp_drv_cf::SocketTiming for CfSocket {
        fn read(&mut self) -> u32 {
            use rp_hal_x51v::devices::{CF_MEM_TIMING_WM, cf_mem_timing};
            cf_mem_timing().unwrap_or(CF_MEM_TIMING_WM)
        }
        fn write(&mut self, value: u32) {
            set_cf_timing(value);
        }
    }

    fn set_cf_timing(value: u32) {
        let _ = rp_hal_x51v::devices::set_cf_mem_timing(value);
    }

    /// The card at its own timings (R1151, [`rp_drv_cf::kept`]): reads
    /// measured here, once a start, at the OS's own bus clock; writes at
    /// the one the loader proved for this card, else Windows Mobile's.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn tune_cf(card: &mut Card, start: u32) {
        use rp_hal_x51v::devices::CF_MEM_TIMING_WM as WHOLE;
        let t0 = rt::ticks();
        let id = match card {
            Card::Cf(c) => c.identity(),
            Card::Sd(_) => return,
        };
        let mut file = [0u8; 1024];
        let mut n = 0;
        if let Ok(mut vol) = rp_fat::AnyVolume::mount(&mut *card, start) {
            let mut scratch = [0u8; BLOCK];
            let _ = vol.read_back(rp_drv_cf::kept::PATH, &mut scratch, &mut |c| {
                let k = c.len().min(file.len() - n);
                file[n..n + k].copy_from_slice(&c[..k]);
                n += k;
            });
        }
        let Card::Cf(c) = card else { return };
        let tuned = c.tune(&mut CfSocket);
        let (mut read, mut write) = (WHOLE, WHOLE);
        if let rp_drv_cf::Tuned::Applied { now, .. } = tuned {
            read = now;
            write = rp_drv_cf::kept::write(rp_drv_cf::kept::kept(&file[..n], id), now, WHOLE);
            c.write_data_at(set_cf_timing, read, WHOLE, write);
            c.quick_commands();
        }
        let _ = rp_logln!(
            RunLog,
            "cf: reads by {:?} at {read:#x}, writes at {write:#x} (every card's {WHOLE:#x}), found in {} us",
            c.read_path(),
            rt::ticks().wrapping_sub(t0) / 13 * 4
        );
    }

    /// R788: Game Mode's swap file found or made, on the CF card when one
    /// is in (2026-12-14: CF first; its own controller spreads the wear,
    /// and the SD card's song reads never wait on it), else the SD card;
    /// with the CF card's sectors (0: on SD). Logged either way. R788's
    /// one exception to CF first (2026-12-14): a CF card measured too
    /// slow to help, bringing the shell back in over a second, gives way
    /// to the SD card from the next game on, said once.
    static CF_SWAP_SLOW: rt::Global<bool> = rt::Global::new(false);

    /// Whether a game's swap may go on the SD card (R1272). Off while it is
    /// not known where 128 KiB of a test's went on the X51v on 2026-12-28:
    /// the kernel writes the swap there by DMA too. On the CF card alone
    /// then, however slow; without one the shell stays in RAM.
    const SD_SWAP: bool = false;

    /// After a game: the swap's way back judged (see [`CF_SWAP_SLOW`]).
    #[inline(never)]
    fn swap_judged(place: &mut Option<(rp_today::swapfile::Place, u32)>, c: &rp_kernel_os::Costs) {
        let back_us = u64::from(c.tier.back_ticks) * 1_000_000 / u64::from(rt::TICK_HZ);
        let slow = c.tier.frames > 0 && back_us > 1_000_000;
        if SD_SWAP && slow && place.is_some_and(|(_, cf)| cf != 0) {
            CF_SWAP_SLOW.with(|s| *s = true);
            *place = None;
            let _ = rp_logln!(
                RunLog,
                "game: the CF card brought the shell back in {} ms ({} KiB), over a second: the swap goes on the SD card from the next game",
                back_us / 1000,
                c.tier.frames * 4
            );
        }
    }

    /// The old program `NAMED_BY` names on the SD card, and what is wanted
    /// of every run.
    #[inline(never)]
    #[optimize(size)]
    fn old_named<'t>(
        card: &mut Option<(Card, u32)>,
        text: &'t mut [u8; 264],
    ) -> Option<(&'t str, u32)> {
        let (c, start) = card.as_mut()?;
        rp_hal_x51v::cardsink::settle_sd();
        let mut vol = AnyVolume::mount(&mut *c, *start).ok()?;
        let mut len = 0;
        rp_today::cardread::with(|scratch| {
            vol.read_range(
                rp_today::oldfiles::NAMED_BY,
                0,
                text.len() as u64,
                scratch,
                &mut |b| {
                    if let Some(to) = text.get_mut(len..len + b.len()) {
                        to.copy_from_slice(b);
                        len += b.len();
                    }
                },
            )
        })
        .ok()?;
        rp_today::oldfiles::named(&mut text[..len])
    }

    /// The files of the old program at `path` on `card`, as the list Game
    /// Mode's kernel reads by (ADR-0043 rule 8): in the memory lent for the
    /// runner's file, past its `len` bytes (`room` is the saves'). The CF
    /// card is only read: a program there writes in the space on the SD card
    /// (`home`) and is recorded there. It sees what it wrote until it ends;
    /// then that is let go (R1445).
    #[inline(never)]
    #[optimize(size)]
    fn old_program<'a>(
        card: &mut Option<(Card, u32)>,
        mut home: Option<&mut Option<(Card, u32)>>,
        (path, wants): (&str, u32),
        len: usize,
        room: &'a mut [u8],
        names: &mut [u8],
        now: u32,
    ) -> Option<rp_kernel_os::ProgramFiles<'a>> {
        use rp_today::{oldfiles, oldsaves};
        let sd = matches!(card, Some((Card::Sd(_), _)));
        // (first: it changes where the files lie)
        let ready = match home.as_deref_mut() {
            _ if sd => put_saves(card, room, names),
            Some(h) => matches!(h, Some((Card::Sd(_), _))) && put_saves(h, room, names),
            None => false,
        };
        let (c, start) = card.as_mut()?;
        let t0 = rt::ticks();
        rp_hal_x51v::cardsink::settle_sd();
        let (id, cf) = (c.sd_identity(), c.cf_sectors());
        let on = if cf == 0 { "SD Card" } else { "CF Card" };
        let mut real = [0; rp_kernel_gamemode::files::NAME_MOST];
        let meant = AnyVolume::with(&mut *c, *start, |vol| {
            oldfiles::behind(vol, path, room, names, &mut real)
        })
        .ok()
        .flatten()
        .and_then(|n| core::str::from_utf8(real.get(..n)?).ok());
        if let Some(meant) = meant {
            let _ = rp_logln!(
                RunLog,
                "game: {path} only starts another program: {meant} is opened in its place"
            );
        }
        let path = meant.unwrap_or(path);
        let mut program = 0;
        let head = room.get_mut(..4096)?;
        let mut got = 0;
        let _ = AnyVolume::with(&mut *c, *start, |vol| {
            vol.read_range(path, 0, head.len() as u64, names, &mut |b| {
                if let Some(to) = head.get_mut(got..got + b.len()) {
                    to.copy_from_slice(b);
                    got += b.len();
                }
            })
        })
        .ok()?;
        if let Some(head) = head.get(..got) {
            program = oldfiles::takes(head);
        }
        let from = len.next_multiple_of(4096);
        let mut asked = [0; 3];
        let found = rp_kernel_os::with_game_file(|lent| {
            let rest = lent.get_mut(from..)?;
            let ahead = rest.len().checked_sub(oldfiles::AHEAD_ROOM)?;
            let (rest, ahead) = rest.split_at_mut(ahead);
            let (list, names) = oldfiles::parted(rest);
            let words = rp_hal_mem::bytes_as_words_mut(list)?;
            AnyVolume::with(oldfiles::Ahead::new(&mut *c, ahead), *start, |vol| {
                let w = oldfiles::walk(vol, on, (path, wants), words, names);
                asked = vol.device_mut().asked;
                w
            })
            .ok()?
        })
        .flatten();
        let _ = match &found {
            Some(w) => rp_logln!(
                RunLog,
                "game: the old program {path}: {} files and folders it may read listed in {} words, {} left out, in {} us ({asked:?}: blocks looked at, reads of the card, blocks read); it takes {program} bytes for itself, its libraries {} at most",
                w.listed,
                w.words,
                w.left_out,
                rt::ticks().wrapping_sub(t0) / 13 * 4,
                w.libraries
            ),
            None => rp_logln!(
                RunLog,
                "game: the old program {path} isn't there, or can't be run from there"
            ),
        };
        let found = found?;
        let program = program.saturating_add(found.libraries);
        let folder = path.rsplit_once('/').map(|(folder, _)| folder);
        let mut away = home.and_then(Option::as_mut).filter(|_| !sd);
        let aside = away.as_ref().and_then(|(c, _)| c.sd_identity());
        let (c, start) = match away.as_mut() {
            Some((c, start)) => (c, start),
            None => (c, start),
        };
        // (with no folder nothing waits to be put in place after it)
        let folder = folder.map(|f| if sd { f } else { "" });
        let space = folder.filter(|_| ready).and_then(|folder| {
            let made = AnyVolume::with(&mut *c, *start, |vol| {
                let s = oldsaves::open(vol, oldsaves::MIB << 20, names)?;
                oldsaves::begin(vol, &s, folder).map(|()| s.program())
            })
            .and_then(|made| made);
            if let Err(e) = &made {
                let _ = rp_logln!(
                    RunLog,
                    "game: no space for what the old program saves: {}",
                    e.name()
                );
            }
            made.ok()
        });
        // (a recording runs: this program's own beside it, R1351)
        let tape = if sd || aside.is_some() {
            rp_today::rec::tape_claimed(c, *start, names)
        } else {
            None
        };
        if let Some((_, blocks)) = tape {
            let _ = rp_logln!(
                RunLog,
                "recorder: the old program's tape has {} KiB of the card",
                blocks / 2
            );
        }
        Some(rp_kernel_os::ProgramFiles {
            list: rp_kernel_os::FileList::Lent {
                at: from / 4,
                words: found.words,
            },
            program,
            // (on CF the SD card's identity is unused)
            card: id.unwrap_or(NO_CARD),
            cf,
            aside,
            space,
            tape,
            clock: Some(now.wrapping_sub(rp_hal_pxa27x::rtc::seconds())),
        })
    }

    /// What an old program saved put in its folder, if anything waits (after
    /// it, before the next, at the start: `rp_today::oldsaves`); whether
    /// nothing does any more. Both rooms are left zeros.
    #[inline(never)]
    #[optimize(size)]
    fn put_saves(card: &mut Option<(Card, u32)>, room: &mut [u8], scratch: &mut [u8]) -> bool {
        use rp_today::oldsaves;
        let Some((c, start)) = card.as_mut() else {
            return false;
        };
        let t0 = rt::ticks();
        rp_hal_x51v::cardsink::settle_sd();
        let done = AnyVolume::mount(&mut *c, *start).and_then(|mut vol| {
            let Some(s) = oldsaves::find(&mut vol)? else {
                return Ok(None);
            };
            let n = (8 * rp_kernel_gamemode::space::TABLE_WORDS).min(room.len());
            let tables = rp_hal_mem::bytes_as_words_mut(&mut room[..n]);
            let done = oldsaves::finish(&mut vol, &s, tables.unwrap_or_default(), scratch);
            room[..n].fill(0);
            scratch.fill(0);
            done
        });
        let _ = match &done {
            Ok(None) => return true,
            Ok(Some(d)) => rp_logln!(
                RunLog,
                "game: the old program's saves put in place: {} done, {} refused, in {} us",
                d.placed,
                d.refused,
                rt::ticks().wrapping_sub(t0) / 13 * 4
            ),
            Err(e) => rp_logln!(
                RunLog,
                "game: the old program's saves still wait: {}",
                e.name()
            ),
        };
        done.is_ok()
    }

    /// An SD card's identity where there is none to have.
    const NO_CARD: Identity = Identity {
        rca: 0,
        high_capacity: false,
        wide: false,
        blocks: 0,
    };

    #[inline(never)]
    fn open_swap(
        card: &mut Option<(Card, u32)>,
        cf: &mut Option<(Card, u32)>,
        zeros: &mut [u8],
    ) -> Option<(rp_today::swapfile::Place, u32)> {
        let cf_ok = !rp_drv_cf::READ_ONLY && !CF_SWAP_SLOW.with(|s| *s);
        if cf_ok && cf.is_none() {
            *cf = take_cf_card();
        }
        let t0 = rt::ticks();
        // (never on a visitor: Game Mode writes there past this program)
        let sd = card.as_mut().filter(|_| SD_SWAP && !visiting());
        let (found, on) = match (cf.as_mut().filter(|_| cf_ok), sd) {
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
            (None, None) => {
                let _ = rp_logln!(
                    RunLog,
                    "game: no card for Game Mode's swap file (on SD: {SD_SWAP}): the shell stays in RAM"
                );
                return None;
            }
        };
        match found {
            Ok((p, sectors)) => {
                let _ = rp_logln!(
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
                let _ = rp_logln!(
                    RunLog,
                    "game: Game Mode's swap file on the {on} card: {e} (the shell stays in RAM)"
                );
                None
            }
        }
    }

    /// R788, the frozen pictures' card tier (`rp_draw::frozen`): its
    /// swap file (first block, blocks, on the CF card), whether finding it
    /// was tried, and the card's measured write rate (bytes a millisecond)
    /// that sizes each idle step.
    static FROZEN_CARD: rt::Global<(Option<(u32, u32, bool)>, bool, u32)> =
        rt::Global::new((None, false, 256));

    /// K10 (os-0037's paging run on the X51v: pictures frozen and put back,
    /// the card tier never set up, no line said why): the idle passes that
    /// reached the tier, and those with nothing frozen, for the run log.
    pub(crate) static FROZEN_IDLE: rt::Global<(u32, u32)> = rt::Global::new((0, 0));

    /// When a frame was last wanted or on its way (ticks): what tells a
    /// screen that follows a song from one that doesn't (`naps::song_rides`).
    static FRAME_AT: rt::Global<u32> = rt::Global::new(0);

    /// K10: the last card-tier step's ticks, and the least time between
    /// steps on passes that don't sleep past one (music playing).
    pub(crate) static FROZEN_LAST: rt::Global<u32> = rt::Global::new(0);
    pub(crate) const FROZEN_PACE_MS: u32 = 40;

    /// A step's target time on the card (ms): a touch landing in it waits
    /// at most this.
    const FROZEN_STEP_MS: u32 = 8;

    /// The swap file through the card it's on (settled first: a sector
    /// the card log sent is programmed before the tier drives the card).
    struct FrozenIo<'c> {
        card: &'c mut Card,
        lba: u32,
        cf: bool,
    }

    impl rp_draw::frozen::CardIo for FrozenIo<'_> {
        fn write_blocks(&mut self, at: u32, data: &[u8]) -> bool {
            if self.cf {
                rp_hal_x51v::cardsink::settle_cf();
            } else {
                rp_hal_x51v::cardsink::settle_sd();
            }
            rp_hal_api::BlockDevice::write_blocks(self.card, self.lba.wrapping_add(at), data)
                .is_ok()
        }
        fn read_blocks(&mut self, at: u32, buf: &mut [u8]) -> bool {
            if self.cf {
                rp_hal_x51v::cardsink::settle_cf();
            } else {
                rp_hal_x51v::cardsink::settle_sd();
            }
            rp_hal_api::BlockDevice::read_blocks(self.card, self.lba.wrapping_add(at), buf).is_ok()
        }
    }

    /// The tier's card and file, if it has them.
    fn frozen_io<'c>(
        card: &'c mut Option<(Card, u32)>,
        cf: &'c mut Option<(Card, u32)>,
    ) -> Option<FrozenIo<'c>> {
        let (place, _, _) = FROZEN_CARD.with(|f| *f);
        let (lba, _, on_cf) = place?;
        let (c, _) = if on_cf { cf.as_mut() } else { card.as_mut() }?;
        Some(FrozenIo {
            card: c,
            lba,
            cf: on_cf,
        })
    }

    /// R788: one idle pass of the frozen pictures' card tier (the loop
    /// about to sleep, nothing moving): the swap file found or made the
    /// first time something is frozen (CF first, 2026-12-14, as Game
    /// Mode's), then each pass one step of copying, sized from the card's
    /// measured rate to [`FROZEN_STEP_MS`].
    #[inline(never)]
    // idle: the card's copying a step a pass (built for size: the image's
    // budget, R900)
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn frozen_idle(
        card: &mut Option<(Card, u32)>,
        cf: &mut Option<(Card, u32)>,
        z: &rp_draw::frozen::Frozen<'_>,
    ) {
        let (place, tried, rate) = FROZEN_CARD.with(|f| *f);
        FROZEN_IDLE.with(|c| {
            c.0 = c.0.wrapping_add(1);
            c.1 = c.1.wrapping_add(u32::from(z.is_empty()));
        });
        if place.is_none() {
            if tried || z.is_empty() {
                return;
            }
            let cf_ok = !CF_SWAP_SLOW.with(|s| *s);
            if cf_ok && cf.is_none() {
                *cf = take_cf_card();
            }
            // (no card at all this pass, the SD one lent or not taken yet:
            // tried again next pass, never given up on silently)
            // (nor on a visitor)
            let mut sd = card.as_mut().filter(|_| !visiting());
            if sd.is_none() && cf.as_ref().filter(|_| cf_ok).is_none() {
                return;
            }
            FROZEN_CARD.with(|f| f.1 = true);
            let mut scratch = [0u8; BLOCK];
            let t0 = rt::ticks();
            let (found, on, on_cf) = match (cf.as_mut().filter(|_| cf_ok), sd.as_mut()) {
                (Some((c, start)), _) => {
                    rp_hal_x51v::cardsink::settle_cf();
                    (
                        rp_today::swapfile::open_frozen(&mut *c, *start, &mut scratch),
                        "CF",
                        true,
                    )
                }
                (None, Some((c, start))) => {
                    rp_hal_x51v::cardsink::settle_sd();
                    (
                        rp_today::swapfile::open_frozen(&mut *c, *start, &mut scratch),
                        "SD",
                        false,
                    )
                }
                (None, None) => return,
            };
            match found {
                Ok(p) => {
                    FROZEN_CARD.with(|f| f.0 = Some((p.lba, p.blocks, on_cf)));
                    z.set_card(p.blocks);
                    let _ = rp_logln!(
                        RunLog,
                        "frozen: the card tier's swap file {} at block {} ({} MiB) on the {on} card in {} us (R788)",
                        if p.made { "made" } else { "found" },
                        p.lba,
                        p.blocks / 2048,
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                Err(e) => {
                    let _ = rp_logln!(
                        RunLog,
                        "frozen: the card tier's swap file on the {on} card: {e} (pictures stay in RAM)"
                    );
                }
            }
            return;
        }
        let Some(mut io) = frozen_io(card, cf) else {
            return;
        };
        let max = (rate.saturating_mul(FROZEN_STEP_MS) as usize).max(rp_draw::frozen::CARD_BLOCK);
        let t0 = rt::ticks();
        let wrote = z.copy_step(&mut io, max);
        let took_us = (rt::ticks().wrapping_sub(t0) / 13 * 4).max(1);
        if let Some(n) = wrote {
            // the rate measured, smoothed (a quarter of each step)
            let now = (n as u64 * 1000 / u64::from(took_us)).min(u64::from(u32::MAX)) as u32;
            FROZEN_CARD.with(|f| f.2 = (f.2 / 4 * 3 + now / 4).max(64));
            // K10's device proof (os-0037-paging-9: 9 copied, the store
            // never short again, so 0 released and 0 read back): the test
            // image gives back each copied picture's RAM at once, so the
            // next warm return reads it back off the card.
            if PAGING_TEST {
                while z.release_one(0) {}
            }
        } else if !z.has_card() {
            FROZEN_CARD.with(|f| f.0 = None);
            let _ = rp_logln!(
                RunLog,
                "frozen: a write to the card tier's swap file failed: the tier off, pictures on the card alone dropped (their programs open fresh)"
            );
        }
    }

    /// R788: program `n`'s pictures kept only on the card read back
    /// before it opens warm (the thaw then works in RAM), logged when any
    /// were; false when one couldn't be (it opens fresh).
    #[inline(never)]
    pub(crate) fn frozen_bring_back(
        card: &mut Option<(Card, u32)>,
        cf: &mut Option<(Card, u32)>,
        shell: &Shell,
        n: u8,
    ) {
        let Some(z) = shell.frozen() else { return };
        let owner = Shell::warm_owner_of(n);
        let before = z.card_counts.get().2;
        let t0 = rt::ticks();
        let ok = match frozen_io(card, cf) {
            Some(mut io) => z.bring_back(owner, &mut io),
            None => z.bring_back(owner, &mut NoCard),
        };
        let read = z.card_counts.get().2.wrapping_sub(before);
        if read > 0 || !ok {
            let _ = rp_logln!(
                RunLog,
                "frozen: program {n}'s {read} pictures read back from the card in {} us{}",
                rt::ticks().wrapping_sub(t0) / 13 * 4,
                if ok {
                    ""
                } else {
                    ": one couldn't be (it opens fresh)"
                }
            );
        }
    }

    /// No card: every access fails (a picture on the card alone is then
    /// lost, its program opens fresh).
    struct NoCard;

    impl rp_draw::frozen::CardIo for NoCard {
        fn write_blocks(&mut self, _: u32, _: &[u8]) -> bool {
            false
        }
        fn read_blocks(&mut self, _: u32, _: &mut [u8]) -> bool {
            false
        }
    }

    /// Whether the OS writes the SD card by DMA (R1272, R1438): on since a
    /// new card took every way of it on the X51v with no byte wrong
    /// (2026-12-29, docs/hw/sd.md). A command that fails goes again by the
    /// FIFO.
    const SD_WRITES_BY_DMA: bool = true;

    /// The SD card, taken over as the loader left it when its card log is
    /// on (no command sent: the log keeps writing through the same
    /// controller between the image's reads, `cardsink::settle` first),
    /// else started fresh; and its first partition's start.
    #[optimize(size)]
    fn take_card() -> Option<(Card, u32)> {
        switches::watch();
        let id = rp_hal_x51v::cardsink::current().map(|s| Identity {
            rca: s.sd.rca as u16,
            high_capacity: s.sd.flags & 1 != 0,
            wide: s.sd.flags & 2 != 0,
            blocks: s.sd.blocks,
        });
        // Taking the controller settles the card log and marks the card
        // taken (the PC re-reads it after the run).
        let mmc = rt::take_mmc()?;
        // K9 (M2): multi-block reads by DMA, the card's own channel, not the
        // CPU copying the controller's byte-wide FIFO (os-0036: programs
        // and songs read at 1.75 MB/s, the CPU busy all of it). Writes
        // too with `SD_WRITES_BY_DMA`: a run the DMA fails at goes again by
        // the FIFO (`SdHost::stop_write_dma`). Game Mode borrows
        // the channel while the shell is frozen (`lend_dma`).
        let mut host = PxaMmc::with_dma(mmc, rt::take_dma(rp_hal_pxa27x::dma_map::SD));
        host.set_dma(true, false);
        let mut card = match id {
            Some(id) if id.rca != 0 => SdCard::adopt(host, id),
            _ => SdCard::try_init(host).ok()?,
        };
        let mut block = [0u8; BLOCK];
        card.read(0, &mut block).ok()?;
        // Its self-test, as the loader's: two blocks by DMA (a line-aligned
        // buffer) against the same read a block at a time; DMA off unless
        // they match.
        #[repr(align(32))]
        struct Two([u8; 2 * BLOCK]);
        let mut two = Two([0; 2 * BLOCK]);
        let mut one = [0u8; BLOCK];
        let dma_ok = card.read_many(0, &mut two.0).is_ok()
            && card.host().dma_transfers() > 0
            && (0..2u32).all(|k| {
                card.read(k, &mut one).is_ok()
                    && one[..] == two.0[k as usize * BLOCK..(k as usize + 1) * BLOCK]
            });
        card.host_mut().set_dma(dma_ok, dma_ok && SD_WRITES_BY_DMA);
        if crate::storage::RESTS {
            card.host_mut().set_rest(Some(crate::storage::rest));
        }
        let _ = rp_logln!(
            RunLog,
            "sd: reads{} by DMA {}",
            if SD_WRITES_BY_DMA { " and writes" } else { "" },
            if dma_ok {
                "on (self-test passed)"
            } else {
                "off (the self-test failed or no channel)"
            }
        );
        let start = mbr_partitions(&block)
            .and_then(|p| p[0])
            .map_or(0, |p| p.start);
        let blocks = card.blocks();
        let mut card = Card::Sd(card);
        forget_sectors();
        let was = rp_today::cardback::seen(&mut card, start, blocks);
        SD_WAS.with(|w| *w = was);
        Some((card, start))
    }

    /// The SD card the system started with, to know it again (R740).
    static SD_WAS: rt::Global<Option<rp_today::cardback::Was>> = rt::Global::new(None);

    /// The CompactFlash card as it was taken, the same way.
    static CF_WAS: rt::Global<Option<rp_today::cardback::Was>> = rt::Global::new(None);

    /// The CompactFlash card left its slot: what is in there now is left
    /// alone until a restart (`switches::cf_watch`).
    static CF_OUT: rt::Global<bool> = rt::Global::new(false);

    /// Where the first volume on `card` starts (`None`: it doesn't read).
    #[inline(never)]
    fn first_volume<D: rp_hal_api::BlockDevice>(card: &mut D) -> Option<u32> {
        let mut block = [0u8; BLOCK];
        card.read_blocks(0, &mut block).ok()?;
        Some(
            mbr_partitions(&block)
                .and_then(|p| p[0])
                .map_or(0, |p| p.start),
        )
    }

    pub(crate) mod live;
    mod recorder;
    #[allow(clippy::wildcard_imports)]
    use recorder::*;
    mod pages;
    #[allow(clippy::wildcard_imports)]
    use pages::*;
    mod cards;
    mod weather;
    #[allow(clippy::wildcard_imports)]
    use weather::*;
    mod pen;
    mod state;
    #[allow(clippy::wildcard_imports)]
    use state::*;
    mod power;
    mod runout;
    mod switches;
    #[allow(clippy::wildcard_imports)]
    use power::*;
    mod checks;
    mod clocksoak;
    mod darkpanel;
    mod grouptest;
    mod small3d;
    pub(crate) use grouptest::{ON as GROUP_TEST, PORT as GROUP_PORT, heard as group_heard};
    mod draws;
    mod eightcolors;
    mod lift;
    mod lowvolts;
    mod savings;
    pub(crate) use lowvolts::{card_let_go, hold_due, holds_card};
    pub(crate) use wakes::calm;
    mod codefetch;
    mod question;
    mod soundcost;
    mod splash;
    mod still;
    mod unused;
    mod wakes;
    #[allow(clippy::wildcard_imports)]
    use checks::*;
    use rp_today::naps::{self, Who};
    mod rooms;
    mod system;
    mod tear;
    mod turn;
    mod wall;
    mod walled;
    #[allow(clippy::wildcard_imports)]
    use system::*;
    mod pccards;
    mod relay;
    #[cfg(target_os = "none")]
    mod usblink;
    #[allow(clippy::wildcard_imports)]
    use relay::*;
    mod align;
    mod input;
    #[allow(clippy::wildcard_imports)]
    use input::*;
    mod draw;
    #[allow(clippy::wildcard_imports)]
    use draw::*;
    mod radios;
    #[allow(clippy::wildcard_imports)]
    use radios::*;
    mod usbhost;
    use usbhost::{
        USB_HOST, USB_WORDS, usb_host_again, usb_host_pass, usb_host_start, usb_host_stop,
        usb_host_wait,
    };
    mod player;
    // The music decoders as a program of their own (os-slim F5).
    mod decode;
    // Videos' player (R1111, ADR-0042).
    mod film;
    // The programs on the cards (R682).
    mod games;
    // File Explorer's door (R1352, ADR-0045).
    mod files;
    pub(crate) use film::playing as film_playing;
    // A program the shell holds while something needs it (os-slim F5, F6).
    pub(crate) mod held;
    #[allow(clippy::wildcard_imports)]
    use player::*;
    pub(crate) use player::{coex_trial, hs_music, wake_pick};
    pub(crate) use system::slow_piece;

    /// Wi-Fi's slot.

    /// A fault's address said as an offset into the program it is in (its
    /// own layout: its file laid out from its memory's start; R714 alone
    /// can't be found in Calendar's code).
    struct InProgram(u32);

    /// An app that faulted while opening: logged with where (R694, R714),
    /// one copy of the code for the three places that open one.
    #[inline(never)]
    fn opening_fault() {
        let (kind, pc) = rt::guarded_fault();
        let _ = rp_logln!(
            RunLog,
            "app fault: opening took a {} at {pc:#010x}{}; not opened",
            kind.name(),
            InProgram(pc)
        );
    }

    impl core::fmt::Display for InProgram {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            let at = self.0 as usize;
            if !rp_kernel_os::ROOMS_AT.contains(&at) {
                return write!(f, " (in no app)");
            }
            let off = at - rp_kernel_os::ROOMS_AT.start;
            let room = rp_kernel_os::ROOM;
            write!(f, " ({} + {:#x})", rooms::name(off / room), off % room)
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
                let _ = rp_logln!(
                    RunLog,
                    "battery: {ts}{ti}.{tf} C (raw {}), the touch chip {cs}{ci}.{cf} C by {} mV{}",
                    r.therm,
                    r.ref_mv,
                    if now.deci_c.is_none() {
                        ": they disagree, not acted on"
                    } else {
                        ""
                    }
                );
            }
            (Some(t), None) => {
                let (ts, ti, tf) = tenths(t);
                let _ = rp_logln!(RunLog, "battery: {ts}{ti}.{tf} C (raw {})", r.therm);
            }
            (None, _) => {
                let _ = rp_logln!(RunLog, "battery: no thermistor reading (raw {})", r.therm);
            }
        }
        if now.cut != was.cut {
            let _ = rp_logln!(
                RunLog,
                "battery: {}",
                if !CHARGE_CUT {
                    if now.cut {
                        "over 45 C, the charge rate left alone"
                    } else {
                        "under 44 C again"
                    }
                } else if now.cut {
                    "over 45 C, the charge rate cut"
                } else {
                    "under 44 C, the charge rate back"
                }
            );
        }
        if now.hot != was.hot {
            let _ = rp_logln!(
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

    /// The charge rate's pin (R741, Dell's driver: GPIO36, the higher
    /// current, cleared above 45 C): only ever lowered while hot and put
    /// back as found after; never raised by RetroPane (Dell raises it for
    /// one battery type only, and which type the pack is isn't confirmed),
    /// and never touched unless it is already an output. Only in a build
    /// that asks for it ([`CHARGE_CUT`]).
    #[inline(never)]
    fn battery_rate(gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>, cut: bool, was: &mut Option<bool>) {
        const RATE: u8 = 36;
        if !CHARGE_CUT {
            return;
        }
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
            let _ = rp_logln!(
                RunLog,
                "battery: {} mV (about {lv}%), on the dock's power, at {} s",
                r.mv,
                now_ms / 1000
            );
        } else {
            let (mohm, taught) = fuel.resistance();
            let _ = rp_logln!(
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
        /// How long the device has been on, kept with it.
        on: rp_today::ontime::Keeper,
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
        let _ = rp_logln!(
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

    /// The glass drawn over the wallpaper now, in the run log (R901).
    #[optimize(size)]
    #[inline(never)]
    fn log_glass(shell: &rp_shell::Shell) {
        let ((dark, bright), at) = shell.glass_needed();
        let _ = rp_logln!(
            RunLog,
            "glass: wallpaper {dark} to {bright}: set {} dark look {} light look {}",
            shell.system().glass,
            at[0],
            at[1]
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
            Outcome::Ended(r) => rp_logln!(
                RunLog,
                "game: {name} ended: report {:#x} {:#x} {:#x} {:#x}",
                r[0],
                r[1],
                r[2],
                r[3]
            ),
            Outcome::Fault { addr, pc } => {
                rp_logln!(
                    RunLog,
                    "game: {name} faulted at {addr:#010x} (pc {pc:#010x})"
                )
            }
            Outcome::Power => rp_logln!(RunLog, "game: {name} ended by Power held 3 s"),
            Outcome::Closed => {
                rp_logln!(RunLog, "game: {name} closed: it had stopped answering")
            }
            Outcome::Asked(r) => rp_logln!(
                RunLog,
                "game: {name} ended by Power held 3 s: it closed itself when asked, report {:#x} {:#x} {:#x} {:#x}",
                r[0],
                r[1],
                r[2],
                r[3]
            ),
            Outcome::Refused(why) => rp_logln!(RunLog, "game: {name} refused: {why}"),
        };
        let f = &c.frozen;
        let _ = rp_logln!(
            RunLog,
            "game: Game Mode out: {} pages frozen in {} us ({} zero, {} whole, {} store frames), thawed {} us; ran {} us, {} frames free at start, {} large sections; kernel stack margin {} words",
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
        // R995: where the whole pages lie, MiB by MiB of the frozen run
        {
            let _ = write!(
                RunLog,
                "game: R995 the whole pages by MiB of the shell's RAM:"
            );
            for (m, n) in f.whole_mib.iter().enumerate().filter(|(_, n)| **n > 0) {
                let _ = write!(RunLog, " {m}:{n}");
            }
            let _ = writeln!(RunLog);
        }
        let t = &c.tier;
        let _ = if t.frames > 0 {
            rp_logln!(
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
            rp_logln!(
                RunLog,
                "game: full tier not used: {}",
                t.why.unwrap_or("no swap file")
            )
        };
        if let Some(id) = c.card {
            let _ = rp_logln!(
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
    /// `WPF01`,...: the first gap ends it; at most ten).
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
    /// icon pack just read into `buf[..n]` (`DKI` and its side: 2026-12-04;
    /// `rp_today::gameicon`). The file and the work room are `room` (the
    /// radar map's write scratch, idle while a pack is read: the pack's
    /// spare bytes shrank to 4 KB once the games had slots of their own); a
    /// game without its file keeps the generic icon.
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
            rp_app::system::WIDGET_PACK => 64,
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
        for (k, (g, &slot)) in games.iter().zip(&rp_app::system::GAME_ICONS).enumerate() {
            let slot = match stem {
                rp_app::system::WIDGET_PACK => rp_app::system::WIDGET_GAMES + k,
                _ => usize::from(slot),
            };
            let at = slot * side * side * 4;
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
            let _ = rp_logln!(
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
    /// (`<stem>A.PAK`, `B`,...: the loader takes files up to its image
    /// area's size, a pack is 1.2-1.6 MB) joined, up to the first missing
    /// or empty one; the length, or `None` (no card, no part, too big).
    /// Icon pack `n` is `RPIC<n>`. Nothing is logged while it reads (a
    /// log line would send the card log's sector mid-read).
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
        let _ = rp_logln!(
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
    /// shell said).
    #[inline(never)]
    fn pack_len(end: rp_today::program::PackEnd, stem: [u8; 5], room: usize) -> Option<usize> {
        match end {
            rp_today::program::PackEnd::Read(n) => Some(n),
            rp_today::program::PackEnd::Missing | rp_today::program::PackEnd::Unread => None,
            rp_today::program::PackEnd::TooBig(at) => {
                let _ = rp_logln!(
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
                let (f, t, r, b) = shell.frozen_counts().unwrap_or_default();
                // R788: the card tier's counts (bytes written logged, the
                // amendment's wear rule)
                let (cc, cr, cb, cw) = shell.frozen().map_or((0, 0, 0, 0), |z| z.card_counts.get());
                let _ = rp_logln!(
                    RunLog,
                    "program: {name} back warm in {} us ({} kept; pictures frozen {f}, put back {t}, refused {r}, {b} bytes held; the card tier: {cc} copied, {cr} released, {cb} read back, {} KiB written; its idle passes {}, {} with nothing frozen)",
                    rt::ticks().wrapping_sub(t0) / 13 * 4,
                    shell.warm_count(),
                    cw / 1024,
                    FROZEN_IDLE.with(|c| c.0),
                    FROZEN_IDLE.with(|c| c.1)
                );
                true
            }
            None => {
                let _ = rp_logln!(
                    RunLog,
                    "program: {name} was kept but opens fresh (intent {intent}, a new day, a picture lost or a fault)"
                );
                false
            }
        }
    }

    /// No program coming in yet, in its place in the pool (made here, not in
    /// the loop's own frame).
    #[inline(never)]
    fn coming_in(words: &'static mut [u32]) -> &'static mut rp_today::program::Coming {
        match rp_hal_mem::uninit_in(rp_hal_mem::words_as_bytes_mut(words)) {
            Some((c, _)) => c.write(rp_today::program::Coming::none()),
            None => crash(format_args!("no room for a program coming in")),
        }
    }

    /// M3b: a press on what opens a program starts its file's read into the
    /// program's own memory (not when it's open, held behind Today or warm:
    /// nothing to read then). A press that ended without opening it, or
    /// moved to another, gives that memory back (R1189).
    #[inline(never)]
    fn press_ahead(shell: &Shell, coming: Option<&mut rp_today::program::Coming>, now_ms: u64) {
        let Some(coming) = coming else {
            return;
        };
        let programs = rp_today::program::PROGRAMS;
        let now = shell
            .press_opens()
            .filter(|&n| !shell.holds_program(n))
            .map(|n| usize::from(n).min(programs.len() - 1));
        // (the sound test's read has no press: it goes on)
        if SOUND_TEST && now.is_none() || coming.program() == now {
            return;
        }
        let was = coming.follow(now, |n| pack_read(n, programs[n].1));
        if let Some((n, had)) = was {
            rooms::press_gone();
            let _ = rp_logln!(
                RunLog,
                "program: {}'s read ahead given back at {now_ms} ms ({had} bytes); {} pages free",
                programs[n].0,
                rp_kernel_os::free_frames().0
            );
        }
        if let Some(n) = now {
            rooms::sweep(shell);
            AHEAD_SEEN.with(|s| *s = [0; 4]);
            let _ = rp_logln!(
                RunLog,
                "program: {} read ahead on the press at {now_ms} ms; {} pages free",
                programs[n].0,
                rp_kernel_os::free_frames().0
            );
        }
    }

    /// M3b: the press's read and the buffer its pieces come through lent
    /// for a sleep, if it is still going.
    #[inline(never)]
    fn pack_lend(ls: &mut Loop<'static>) -> Option<crate::storage::Ahead> {
        let coming = ls.coming.take_if(|c| c.wants())?;
        Some(crate::storage::Ahead {
            buf: core::mem::take(&mut ls.game_file),
            coming,
        })
    }

    /// M3b: both back from a sleep.
    #[inline(never)]
    fn pack_return(back: Option<crate::storage::Ahead>, ls: &mut Loop<'static>) {
        if let Some(a) = back {
            ls.game_file = a.buf;
            ls.coming = Some(a.coming);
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
        /// Whether the cable is in ([`Net::pc_here`]).
        cable: rp_today::link::Cable,
        /// A question given up on whose answer may still come.
        late: rp_today::link::Late,
        /// The PC's "back to the loader" line, looked for between answers.
        cmd: rp_today::link::Command,
        /// It came: acted on once the frame's input is read.
        home: bool,
        /// H1: the question in flight is LegacySync's pipe's
        /// (`osradio::pipe_ask`), its answer the pipe's.
        pipe: bool,
        /// It is whether the relay knows the OS with its cards
        /// ([`pccards::ASK`]).
        cards: bool,
        /// The USB host controller, which shows the PC an unplug.
        uhc: Option<Mmio>,
    }

    impl Net {
        /// The relay heard recently, or a question sent while it was is
        /// still being answered (a slow web fetch keeps the link up).
        fn heard(&self, now_ms: u64) -> bool {
            self.heard.up(now_ms, self.waiting && !self.ping)
        }

        /// A PC has set the port up and is still on the cable: the
        /// controller alone says so long after it is out.
        fn pc_here(&self, now_ms: u64) -> bool {
            self.udc.configured() && !self.cable.out(now_ms)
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
            self.pipe = false;
            self.cards = false;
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
        // The build this run's log lines are records of, named before any
        // of them (os-slim F10): the PC writes them back from its words.
        rp_hal_x51v::devices::log_build_line();
        if let Some(l) = rt::fiq_left() {
            let _ = rp_logln!(
                RunLog,
                "start: an FIQ was left waiting, cleared: {:x} {:x}, timer matched {:x} allowed {:x}",
                l.waiting,
                l.waiting2,
                l.matched,
                l.allowed
            );
        }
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
        // The backlight, taken here and set with the shell's first frame.
        let mut pwm0 = rt::take_pwm0();
        // R105: the state the picture is shown through, for the look
        // check against the decided one (display-calibration.md,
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
            let _ = rp_logln!(
                RunLog,
                "look: {} (curve 1.75, saturation {}/{}); GSCTRL {gsctrl:08X}, gamma table {}; GFXGAM {}; backlight PWM0 (CR, DCR, PCR) {}",
                if rp_draw::look::ON {
                    "the default picture"
                } else {
                    "Original (RP_PICTURE_ORIGINAL)"
                },
                rp_draw::look::SAT_NUM,
                rp_draw::look::SAT_DEN,
                if gsctrl & 1 << 26 != 0 { "on" } else { "off" },
                Hex(&gam),
                HexThree(pwm),
            );
        }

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
        let Some((pics_px, rest)) = rp_hal_mem::take_pages(
            pool,
            rp_draw::pics::Pics::words_paged(&PIC_CLASSES, rp_today::SHELL_PIC_CLASSES),
        ) else {
            crash(format_args!("no room for the pictures"))
        };
        // R824: the next frame's lists, kept while the 3D core draws from the
        // last one's, 48 KB.
        let (held_words, rest) = rest.split_at_mut(rp_vram_map::HELD_WORDS);
        // ADR-0023: the 2D engine draws; no CPU layer in SDRAM.
        // Its state (22 KB) in the RAM pool, as the 3D core's (12 KB): the
        // image must end a megabyte before the loader (`xtask/src/size.rs`
        // TAIL), and was 5 KB from it on 2026-12-16.
        let Some((two_d_words, rest)) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<Mbx2dRenderer<Mmio, Vram>>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("no room for the 2D engine's state"))
        };
        let two_d =
            rp_hal_mem::uninit_in(rp_hal_mem::words_as_bytes_mut(two_d_words)).map(|(m, _)| {
                Mbx2dRenderer::new_in(
                    m,
                    d.into_inner(),
                    {
                        let stage = upload_stage(vram);
                        Vram::new(
                            rp_vram_map::StagingMem::new(VramCpu(vram), stage).timed(rt::ticks),
                            held_words,
                        )
                    },
                    Layout::X51V,
                    rt::ticks,
                    TICKS_MS,
                )
            });
        let Some(two_d) = two_d else {
            crash(format_args!("no room for the 2D engine's state"))
        };
        // What an app's call is made in, on pages of its own; the shell's
        // own frame, picture store and what it answers an app from; the
        // glass's art, which an app draws with and so may read.
        let Some((calls_words, rest)) =
            rp_hal_mem::take_pages(rest, core::mem::size_of::<walled::Calls>().div_ceil(4) + 2)
        else {
            crash(format_args!("no room for the apps' calls"))
        };
        let calls_at = pages_at(calls_words);
        let Some((glass_words, rest)) = rp_hal_mem::take_pages(
            rest,
            core::mem::size_of::<rp_shell::glass::Grid>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("no room for the glass"))
        };
        let glass_at = pages_at(glass_words);
        let (desk_parts, rest) =
            rest.split_at_mut(core::mem::size_of::<walled::Desk>().div_ceil(4) + 2);
        // The wallpaper's conversion rows (the 16-bit comparison's dither).
        let (scratch_words, rest) = rest.split_at_mut(WallScratch::PLACE_WORDS);
        let Some(wall) = WallScratch::place(scratch_words) else {
            crash(format_args!("no room for the wallpaper's rows"))
        };
        // The wallpaper's load split by part (backlog rank 1): the OS
        // timer's ticks, 3.25 MHz.
        wall.set_clock(rt::ticks);
        let (wall_words, rest) = rest.split_at_mut(rp_today::WALLPAPER_BYTES.div_ceil(4));
        // The sky's cloud covers (os-slim F7: packed in the image, here
        // unpacked)
        let (cloud_words, rest) = rest.split_at_mut(rp_shell::sky::CLOUD_BYTES.div_ceil(4));
        // The large ones' masks, glyphs and fonts (R1274)
        let (large_words, rest) = rest.split_at_mut(rp_shell::sky::LARGE_BYTES.div_ceil(4));
        let (large_made, rest) = rest.split_at_mut(
            (core::mem::size_of::<rp_shell::sky::LargeGlyphs>()
                + core::mem::size_of::<rp_shell::sky::Large>())
            .div_ceil(4)
                + 4,
        );
        // The Bluetooth and Wi-Fi map's masks and picture (R843)
        let (map_masks, rest) = rest.split_at_mut(rp_shell::radio_map::MASKS.div_ceil(4));
        let (map_pda, rest) = rest.split_at_mut(rp_shell::radio_map::PDA_PX);
        let (dial_px, rest) = rest.split_at_mut(rp_shell::station::DIAL_WORDS);
        // The user's own wallpaper's decode (O3b, 1.2 MB) has no room of
        // its own: it borrows the kept pictures' (`snap_words`) for its one
        // making (os-slim R2, R954; `system::own_pass`).
        // The plane path's page drawing: the CPU's layer (ARGB8888) and the
        // picture it is flushed into (ARGB4444), the tallest page's size.
        let (layer_px, rest) = rest.split_at_mut(W * PIC_ROWS);
        let (plane_words, rest) = rest.split_at_mut(W * PIC_ROWS);
        // The openings' trace, in the RAM pool (not the image's RAM budget).
        let (trace_words, rest) = rest.split_at_mut(TRACE * 10);
        // The relay's answer (the dock's dev relay).
        // (an app reads a long one where it lies: pages of its own)
        let Some((net_words, rest)) = rp_hal_mem::take_pages(rest, NET_BUF / 4) else {
            crash(format_args!("no room for the relay's answers"))
        };
        let net_at = pages_at(net_words);
        // The 3D compose of the apps' moving lists (R414): its strip, the
        // rows ring's keys and classes, ~50 KB.
        let (compose_words, rest) = rest.split_at_mut(rp_graphics::compose::WORDS);
        // The reminder's sound and the music's: the ring its samples go out
        // through (DMA), on a cache line, which the DMA's start requires (kit
        // os-0032: the carves before it had moved since os-0030 and every
        // song stopped at once, "the speaker's ring was refused"). Never
        // left to where the carves before it end: `take_lines`, as every
        // buffer a DMA channel fills or plays (K14).
        let (ring_words, rest) =
            rp_hal_mem::take_lines(rest, CHIME_RING / 4).expect("the pool's DMA carves");
        let _ = rp_logln!(
            RunLog,
            "sound: the speaker's ring at {:#010x}, {} bytes",
            ring_words.as_ptr() as usize,
            CHIME_RING
        );
        // Bluetooth's DMA buffers, two to send and two to receive (R866,
        // R748), on cache lines: in the pool, not the image's zeroed RAM.
        let (bt_words, rest) =
            rp_hal_mem::take_lines(rest, BT_ROOMS_BYTES / 4).expect("the pool's DMA carves");
        if !bt_rooms_in(rp_hal_mem::words_as_bytes_mut(bt_words)) {
            crash(format_args!("no room for Bluetooth's buffers"));
        }
        // The USB host's room and state (ADR-0033 R4): none in a normal
        // image.
        let (usb_words, rest) =
            rp_hal_mem::take_lines(rest, USB_WORDS).expect("the pool's DMA carves");
        // The song cache (R779 M1b), 256 KB: in the pool, not the image's.
        let (song_words, rest) =
            rp_hal_mem::take_lines(rest, SONG_CACHE / 4).expect("the pool's DMA carves");
        // The sound thread's stack (R779 M1b-2), 32 KB: in the pool,
        // frozen with the shell while a game runs (the thread parked).
        let (sound_stack, rest) = rest.split_at_mut(SOUND_STACK_WORDS);
        // The OS's own sound's player (R860), 30 KB.
        let Some((tune_words, rest)) =
            rp_hal_mem::take_lines(rest, rp_player::tune::ROOM.div_ceil(4))
        else {
            crash(format_args!("the OS's own sound's room"))
        };
        let (storage_stack, rest) = rest.split_at_mut(STORAGE_STACK_WORDS);
        // K12b: TLS's worker's stack (its work and heap are its own
        // program's, os-slim F6)
        let (tls_stack, rest) = rest.split_at_mut(crate::ostls::STACK_WORDS);
        // Videos' thread's stack, its buffer and what it knows of the films
        let (film_stack, rest) = rest.split_at_mut(film::STACK_WORDS);
        let Some((film_words, rest)) = rp_hal_mem::take_lines(rest, film::WORDS) else {
            crash(format_args!("no room for the films"))
        };
        let film_ready = film::put(film_words);
        let (station_words, rest) = rest.split_at_mut(crate::osradio::WORDS);
        if !crate::osradio::give(station_words) {
            crash(format_args!("no room for the stations"))
        }
        let (pen_stack, rest) = rest.split_at_mut(pen::STACK_WORDS);
        let (wifi_stack, rest) = rest.split_at_mut(crate::oswifi::STACK_WORDS);
        // The startup screen's fade's, 2 KB (R860).
        let (splash_stack, rest) = rest.split_at_mut(splash::STACK_WORDS);
        let Some((pen_queue, rest)) =
            rp_hal_mem::take_lines(rest, core::mem::size_of::<pen::Queue>().div_ceil(4) + 2)
        else {
            crash(format_args!("the pen's queue's room"))
        };
        // What the image's own long-lived objects are made in, 30 KB.
        let (lent_words, rest) = rest.split_at_mut(crate::lent::WORDS);
        crate::lent::give(lent_words);
        // The touch screen's port's own readings (R1355), on cache lines.
        let (pen_run, rest) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<rp_hal_pxa27x::spirun::Room>().div_ceil(4),
        )
        .expect("the pool's DMA carves");
        // The shell's last two draw lists' keys (R191: a picture or an
        // answer draws only where the list changed), 8 KB.
        let (shown_words, rest) = rest.split_at_mut(rp_shell::SHOWN_WORDS);
        // The shell's state, 15 KB, here as the 2D engine's is: with the
        // replay's code the image ended 2.9 KB past Game Mode's megabyte
        // (R824, 2026-12-16).
        let (shell_words, rest) = rest.split_at_mut(core::mem::size_of::<Shell>().div_ceil(4) + 2);
        // Today's list as it is left (the ruling of 2026-11-12 on R191:
        // the return starts from Today's kept picture), 4 KB.
        let (today_words, rest) = rest.split_at_mut(rp_shell::LIST_WORDS);
        // The pictures (option C): the default pack's file, a card pack's
        // picture stream read in, the radar map's file, the filter's rows.
        // Every card read's scratch, on a cache line so its reads go by
        // DMA, 64 sectors a command (R153 step 1, rp_today::cardread).
        let (read_words, rest) =
            rp_hal_mem::take_lines(rest, rp_today::cardread::WORDS).expect("the pool's DMA carves");
        rp_today::cardread::give(read_words);
        let (def_words, rest) =
            rp_hal_mem::take_lines(rest, DEF_FILE / 4).expect("the pool's DMA carves");
        let def_file: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(def_words);
        let (stream_words, rest) =
            rp_hal_mem::take_lines(rest, STREAM_BUF / 4).expect("the pool's DMA carves");
        let stream_buf: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(stream_words);
        let (snap_words, rest) =
            rp_hal_mem::take_lines(rest, SNAP_BUF / 4).expect("the pool's DMA carves");
        let snap_file: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(snap_words);
        let (big_px, rest) = rest.split_at_mut(rp_today::BIG_WORDS);
        let (shrink_words, rest) = rest.split_at_mut(rp_today::Maker::shrink_words());
        let shrink_px: &'static mut [i32] = rp_hal_mem::words_as_i32_mut(shrink_words);
        // The radar's memory (os-slim R3, R955): the rain's store, the map's
        // layers and its two views, 5.6 MB as whole pages, lent to the kernel
        // below until the radar first needs it (`weather::RadarMem`).
        let Some((radar_rain, rest)) = rp_hal_mem::take_pages(rest, RADAR_WORDS[0]) else {
            crash(format_args!("no room for the radar's rain"))
        };
        let Some((radar_layers, rest)) = rp_hal_mem::take_pages(rest, RADAR_WORDS[1]) else {
            crash(format_args!("no room for the radar's map"))
        };
        let Some((radar_map_view, rest)) = rp_hal_mem::take_pages(rest, RADAR_WORDS[2]) else {
            crash(format_args!("no room for the radar's view"))
        };
        let Some((radar_rain_view, rest)) = rp_hal_mem::take_pages(rest, RADAR_WORDS[3]) else {
            crash(format_args!("no room for the radar's rain view"))
        };
        // The startup's globe's (R1189): beside the radar's, so what is
        // handed out last stays one run.
        let Some((globe_words, rest)) = rp_hal_mem::take_pages(rest, splash::ROOM_WORDS) else {
            crash(format_args!("no room for the globe"))
        };
        // The cards' tables for the PC (ADR-0037), lent the same way.
        let Some((pc_words, rest)) = rp_hal_mem::take_pages(rest, pccards::WORDS) else {
            crash(format_args!("no room for the PC's cards"))
        };
        // The radio lists' room for when no card is in, lent likewise.
        let Some((lists_words, rest)) = rp_hal_mem::take_pages(rest, rp_today::listram::BYTES / 4)
        else {
            crash(format_args!("no room for the radio's lists"))
        };
        // The station list's (R1121), lent until the radio is open.
        let Some((rom_words, rest)) = rp_hal_mem::take_pages(rest, crate::osrom::PAGES) else {
            crash(format_args!("no room for the station list's table"))
        };
        // The real radar (R184 step 2, way C): the map's view, the rain
        // frame being composed, and the relay's frames kept (RPRN, ~11 KB
        // each; eight 32-bit frames took 7.1 MB, and the PNG reader's
        // scratch 0.8 MB more, gone with the PNGs).
        // Touch to flush, then its parts (5 KB): in the RAM pool, not the
        // image's zeroed RAM (R840's check took the image past Game Mode's
        // megabyte, 0xA8300000).
        // (the movement's three too, and the backdrop painted ahead: kit
        // os-0042's recording files over the link took it past again)
        let (latency_words, rest) =
            rest.split_at_mut(core::mem::size_of::<[Latency; 10]>().div_ceil(4) + 2);
        // The two cards' handles and where the songs' covers lie (2 KB),
        // in the pool too (R865's title-bar keys took the image past again)
        let (cards_words, rest) = rest.split_at_mut(
            (2 * core::mem::size_of::<Option<(Card, u32)>>()
                + core::mem::size_of::<rp_today::cardfiles::Places>()
                + rp_today::coverart::ROOM)
                .div_ceil(4)
                + 6,
        );
        let (ahead_words, rest) = rest
            .split_at_mut(core::mem::size_of::<Option<rp_app::aurora::Painter>>().div_ceil(4) + 2);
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
        let Some((apps_words, rest)) =
            rp_hal_mem::take_pages(rest, rp_shell::apps::MEMORY.div_ceil(4))
        else {
            crash(format_args!("no room for the organiser"))
        };
        let organiser_at = pages_at(apps_words);
        let (org_words, rest) = rest.split_at_mut(rp_today::organiser::BUF / 4);
        let org_buf: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(org_words);
        // R779 M3b, R1189: the program a press will open, read into its own
        // memory in the storage worker's time while the stylus is down
        // (that memory comes from the kernel's free pages as each opens,
        // O5 P5).
        let (coming_words, rest) =
            rest.split_at_mut(core::mem::size_of::<rp_today::program::Coming>().div_ceil(4) + 2);
        // R779 M5c: where a warm program's pictures go, compressed, when
        // the open program needs their slots (put back under their own
        // handles when it opens again). One store of program pictures
        // (4.4 MB): the worst case, every other program's pictures frozen
        // at once, would be 8 times that, more than the pool; LZ4 keeps
        // the glass and icons at a fraction, so this holds two or three
        // programs' whole sets, and when it's full the program frozen
        // longest ago gives way (it opens fresh). What it doesn't use is
        // zeros, which Game Mode keeps for nothing. Refusals are logged
        // (R788's card tier waits on a log that shows one would help).
        let frozen_bytes = rp_draw::pics::Pics::words(&rp_app::kit::PIC_CLASSES) * 4;
        // and its entries hold that many pictures
        const _: () = {
            let mut slots = 0;
            let mut i = 0;
            while i < rp_app::kit::PIC_CLASSES.len() {
                slots += rp_app::kit::PIC_CLASSES[i].2 as usize;
                i += 1;
            }
            assert!(
                rp_draw::frozen::ENTRIES >= slots * (rp_today::program::PROGRAMS.len() - 1) + 16
            );
        };
        const FROZEN_OBJ: usize =
            core::mem::size_of::<rp_draw::frozen::Frozen<'static>>().div_ceil(4) + 1;
        let Some((frozen_all, rest)) = rp_hal_mem::take_pages(
            rest,
            frozen_bytes / 4
                + rp_draw::frozen::TABLE / 2
                + rp_draw::frozen::PIECE.div_ceil(4)
                + FROZEN_OBJ,
        ) else {
            crash(format_args!("no room for the frozen store"))
        };
        let (frozen_words, frozen_all) = frozen_all.split_at_mut(frozen_bytes / 4);
        let (frozen_table, frozen_all) = frozen_all.split_at_mut(rp_draw::frozen::TABLE / 2);
        let (frozen_piece, frozen_obj) =
            frozen_all.split_at_mut(rp_draw::frozen::PIECE.div_ceil(4));
        // the store itself (its 1,488 entries, 35 KB) in the pool too, not
        // in the image's zeroed RAM (as R677's file-sharing session)
        // (on a cache line: the card's pieces of a program come through it)
        let (file_words, rest) = rp_hal_mem::take_lines(rest, rp_today::program::GAME_FILE / 4)
            .expect("the pool's DMA carves");
        let game_file: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(file_words);
        let (scratch_words, rest) = rest.split_at_mut(rp_today::program::SCRATCH / 4);
        let prog_scratch: &'static mut [u8] = rp_hal_mem::words_as_bytes_mut(scratch_words);
        // The card's answers kept (R541): 512 KiB of the pool, a page's icon
        // pack, its folders' lists and pictures, answered again at once.
        // (an app reads one where it lies, as the relay's answers)
        let Some((cache_words, rest)) = rp_hal_mem::take_pages(rest, ASK_CACHE / 4) else {
            crash(format_args!("no room for the card's kept files"))
        };
        let cache_at = pages_at(cache_words);
        let mut ask_cache =
            rp_today::askcache::AskCache::new(rp_hal_mem::words_as_bytes_mut(cache_words));
        // (R801's kept sectors, 32 KB: in the pool for the image's megabyte,
        // as the song decoders below; on a cache line, as reads go by DMA)
        let Some((sector_words, rest)) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<rp_today::sectors::Sectors>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("no room for the card's kept sectors"))
        };
        if let Some((at, _)) = rp_hal_mem::uninit_in(rp_hal_mem::words_as_bytes_mut(sector_words)) {
            let sectors = rp_today::sectors::Sectors::make(at);
            KEPT_SECTORS.with(|k| *k = Some(sectors));
        }
        // The service's 3D state: lent for the apps' moving lists, composed
        // by the 3D core (R414, `docs/design/list-3d-compose.md`).
        let Some((three_d_words, rest)) =
            rp_hal_mem::take_lines(rest, core::mem::size_of::<ThreeD>().div_ceil(4) + 2)
        else {
            crash(format_args!("no room for the 3D core's state"))
        };
        // Bluetooth's room and Wi-Fi's (R681): the shell's own RAM, as all
        // above. They were the bare-metal images' scratch region, which
        // lies inside the OS's RAM, 2 MiB into the pictures: each wrote
        // over the other (found 2026-12-16).
        let Some((bt_words, rest)) = rp_hal_mem::take_lines(rest, BT_WORDS) else {
            crash(format_args!("no room for Bluetooth"))
        };
        let Some((wifi_words, rest)) =
            rp_hal_mem::take_lines(rest, crate::oswifi::ROOM.div_ceil(4))
        else {
            crash(format_args!("no room for Wi-Fi"))
        };
        // Wi-Fi's and the recorder's state (3.5 KB and 1.6 KB) in the pool
        // too, not the image's zeroed RAM (2026-12-17: the image 4 KB past
        // its line, Game Mode's megabyte; `xtask/src/size.rs` TAIL)
        let Some((wifi_state, rest)) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<crate::oswifi::Wifi>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("no room for Wi-Fi"))
        };
        // and the 2D/3D engines', the music app's and the press trail's
        // (1.6, 1.0 and 1.2 KB; the same line, 2026-12-17)
        let Some((gfx_state, rest)) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<Graphics<'static, Mmio, Vram>>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("the engines' room"))
        };
        let Some((music_state, rest)) =
            rp_hal_mem::take_lines(rest, core::mem::size_of::<Option<Music>>().div_ceil(4) + 2)
        else {
            crash(format_args!("the music app's room"))
        };
        let Some((trail_state, rest)) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<rp_today::trail::Trail>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("the press trail's room"))
        };
        let Some((rec_state, rest)) =
            rp_hal_mem::take_lines(rest, core::mem::size_of::<Recording>().div_ceil(4) + 2)
        else {
            crash(format_args!("the recorder's room"))
        };
        // The screen recorder (R554): its working room and its ring (~290
        // KB), made once; untouched while nothing is recorded.
        let (rec_words, rest) = rest.split_at_mut(rp_today::rec::WORDS);
        // The song decoders and their sound (249 KB, FLAC's the most) in the
        // pool, not the image's zeroed RAM: the image must end a megabyte
        // before the loader, where a game's file is read and its swap staged
        // (`xtask/src/size.rs` TAIL; 2026-12-16: 31 KB past it, and
        // Half-Life said).
        let Some((player_words, rest)) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<rp_today::music::Player>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("no room for the music player"))
        };
        // the song queue, the song's words and R115's windowless frames
        // (0.8, 0.8 and 0.7 KB; the same line, 2026-12-17: the Bluetooth
        // fixes' room)
        let Some((queue_words, rest)) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<rp_today::queue::Queue>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("the song queue's room"))
        };
        let Some((info_words, rest)) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<Option<(u8, rp_today::cardfiles::Song)>>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("the song's words' room"))
        };
        let Some((windowless_words, rest)) =
            rp_hal_mem::take_lines(rest, core::mem::size_of::<Windowless>().div_ceil(4) + 2)
        else {
            crash(format_args!("the windowless frames' room"))
        };
        // the radar map's unpacker (~3 KB, R1198), off the stack too
        let Some((game_words, rest)) = rp_hal_mem::take_lines(rest, games::WORDS) else {
            crash(format_args!("the games' room"))
        };
        games::give(game_words);
        let Some((unfold_words, rest)) = rp_hal_mem::take_lines(
            rest,
            core::mem::size_of::<rp_weather::maplayers::Unfold>().div_ceil(4) + 2,
        ) else {
            crash(format_args!("the radar map's unpacker"))
        };
        let Some((rec_room, rec_ring, rec_tap)) = rp_today::rec::carve(rec_words) else {
            crash(format_args!("the recorder's room"))
        };
        radio_room(rec_tap);
        let Some(rec) = rp_capture::Recorder::idle(rec_room) else {
            crash(format_args!("the recorder's room"))
        };
        // In its slot, not main's frame (the stack rule: ~1 KB).
        let Some(recording) = rp_hal_mem::uninit_in::<Recording>(rp_hal_mem::words_as_bytes_mut(
            rec_state,
        ))
        .map(|(at, _)| {
            at.write(Recording {
                rec,
                ring: rp_today::rec::Ring::new(rec_ring, 0),
                live: None,
                asked: None,
                saved: None,
                ahead: rp_today::rec::Ahead::new(),
            })
        }) else {
            crash(format_args!("the recorder's slot"))
        };
        let Some(unfold) = rp_hal_mem::uninit_in::<rp_weather::maplayers::Unfold>(
            rp_hal_mem::words_as_bytes_mut(unfold_words),
        )
        .map(|(at, _)| at.write(rp_weather::maplayers::Unfold::new())) else {
            crash(format_args!("the radar map's unpacker"))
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
            passes: 0,
            unfold,
            colour_look: rp_weather::maplayers::Look::Night,
            colour_us: 0,
            put_us: 0,
            early: false,
            no_ahead: None,
            write: (0, 0, 0),
        };
        // Weather's RAM (the sheet's target: under 8 MB): every part of the
        // pool this image takes, and the pictures' share (option C).
        let pictures = rp_draw::pics::Pics::words(&PIC_CLASSES) * 4
            + DEF_FILE
            + STREAM_BUF
            + rp_today::BIG_WORDS * 4
            + rp_today::Maker::shrink_words() * 4;
        let _ = rp_logln!(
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
                let _ = rp_logln!(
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
        match rp_kernel_os::fast_code() {
            Ok((pages, bytes)) => {
                let _ = rp_logln!(
                    RunLog,
                    "kernel: {pages} pages of its busiest code on the processor's own memory, of {bytes} bytes"
                );
            }
            Err(e) => {
                let _ = rp_logln!(RunLog, "kernel: its busiest code stays in RAM: {e}");
            }
        }
        core_full_speed("at start");
        chip_mended(two_d, "at start");
        // The startup screen (R860), up under all the rest.
        let mut globe = splash::Room::Held(globe_words);
        let splash = splash::begin(two_d, &mut globe, splash_stack);
        if !splash {
            globe.lend();
        }
        idle_slow(true);
        if SLEEP_LOG || wakes::ON || film::ALONE || soundcost::ON {
            rt::count_sleeps(true);
        }
        // The radar's memory lent to the kernel until the radar first needs
        // it (os-slim R3): most sessions never open it.
        let radar_lent =
            RadarMem::lend([radar_rain, radar_layers, radar_map_view, radar_rain_view]);
        pccards::give(pc_words);
        let _ = rp_logln!(
            RunLog,
            "ram: the radar's {} bytes {}, {} frames free",
            RadarMem::BYTES,
            if radar_lent.is_some() {
                "lent to the kernel until it opens"
            } else {
                "REFUSED by the kernel: lost until the next start"
            },
            rp_kernel_os::free_frames().0
        );
        crate::osdir::give(lists_words);
        crate::osrom::give(rom_words);
        let net_buf = rp_hal_mem::words_as_bytes_mut(net_words);
        let plane_bytes = rp_hal_mem::words_as_bytes_mut(plane_words);
        let wall_bytes =
            &mut rp_hal_mem::words_as_bytes_mut(wall_words)[..rp_today::WALLPAPER_BYTES];
        let t0 = rt::ticks();
        let clouds = &mut rp_hal_mem::words_as_bytes_mut(cloud_words)[..rp_shell::sky::CLOUD_BYTES];
        if let Err(e) = rp_today::unpack_clouds(rp_today::CLOUDS_PACKED, clouds) {
            crash(format_args!("cloud unpacking: {e:?}"))
        }
        let clouds_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        let clouds: &'static [u8] = clouds;
        let Ok(clouds) = <&'static [u8; rp_shell::sky::CLOUD_BYTES]>::try_from(clouds) else {
            crash(format_args!("the clouds' covers"))
        };
        static CLOUD_GLYPHS: rt::Slot<[rp_draw::Glyph; rp_shell::sky::CLOUD_GLYPH_COUNT]> =
            rt::Slot::new();
        static CLOUD_FONT: rt::Slot<rp_draw::Font> = rt::Slot::new();
        let Some(clouds) = CLOUD_GLYPHS
            .put_with(|| rp_shell::sky::cloud_glyphs(clouds))
            .and_then(|g| {
                let g: &'static [rp_draw::Glyph] = g;
                CLOUD_FONT.put_with(move || rp_shell::sky::clouds_font(g))
            })
        else {
            crash(format_args!("the clouds' font"))
        };
        let clouds: &'static rp_draw::Font = clouds;
        let sky_large = large_clouds(large_words, large_made);
        // The map's pictures (R843), unpacked in the plane path's layer,
        // which nothing has drawn in yet: the masks kept, the X51v's four
        // planes made pixels.
        let t0 = rt::ticks();
        let radio_art = {
            use rp_shell::radio_map as map;
            let scratch = &mut rp_hal_mem::words_as_bytes_mut(layer_px)[..map::BYTES];
            if let Err(e) = rp_today::unpack_radio_map(rp_today::RADIO_MAP_PACKED, scratch) {
                crash(format_args!("the radio map's pictures: {e:?}"))
            }
            let masks = &mut rp_hal_mem::words_as_bytes_mut(map_masks)[..map::MASKS];
            masks.copy_from_slice(&scratch[map::BYTES - map::MASKS..]);
            let Ok(pda) = <&'static mut [u32; map::PDA_PX]>::try_from(map_pda) else {
                crash(format_args!("the radio map's picture"))
            };
            map::picture(scratch, pda);
            scratch.fill(0);
            let masks: &'static [u8] = masks;
            let Ok(masks) = <&'static [u8; map::MASKS]>::try_from(masks) else {
                crash(format_args!("the radio map's masks"))
            };
            static GLYPHS: rt::Slot<[rp_draw::Glyph; map::GLYPHS]> = rt::Slot::new();
            static FONTS: [rt::Slot<rp_draw::Font>; 2] = [const { rt::Slot::new() }; 2];
            const _: () = assert!(
                map::WELL <= rp_mbx_render::GLYPHS
                    && map::GLYPHS - map::WELL <= rp_mbx_render::GLYPHS
            );
            static PDA: rt::Slot<rp_draw::Image> = rt::Slot::new();
            let fonts = GLYPHS.put_with(|| map::glyphs(masks)).and_then(|g| {
                let g: &'static [rp_draw::Glyph] = g;
                let (well, ring) = g.split_at(map::WELL);
                Some([
                    &*FONTS[0].put_with(move || map::font(well))?,
                    &*FONTS[1].put_with(move || map::font(ring))?,
                ])
            });
            let pda: &'static [u32; map::PDA_PX] = pda;
            let (Some(fonts), Some(pda)) = (fonts, PDA.put_with(|| map::image(pda))) else {
                crash(format_args!("the radio map's font"))
            };
            (fonts, &*pda)
        };
        let radio_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        // Rewritten when the user picks another (O3b), between frames.
        let wallpaper: &'static mut [u8] = wall_bytes;
        // The radar's base map as layers (R184, rp_weather:maplayers): the
        // place's, drawn by the dock's relay; coloured into the view in the
        // look the app's appearance names, again only when the look or the
        // layers change. Never another place's map (run today-0055): until
        // the place's is in, the radar shows the wallpaper and "Radar
        // loading".
        let layers_of: Option<MapOf> = None;
        let coloured: Option<(MapOf, rp_weather::maplayers::Look)> = None;
        // The rain frames composed (R184 step 2) are kept with their PNGs in
        // `rain_store` (off the stack); the frame the wallpaper's bands
        // show and its rain's columns; the band slots; the frame whose
        // tiles are coming in.
        let banded: Option<usize> = None;
        let band_pool = Bands::new();
        let band_rounds = 0u8;
        let gave_way = 0;
        // The frame being composed, a step a pass; whether the background
        // composing waits for room; the pages whose pictures Radar holds.
        let mut radar_job: Option<Job> = None;
        // The living sky's last logged state, when, and its counts then;
        // the gap to its next counts line and the pace of the last
        // (rp_today::logpace: doubling while the pace holds).
        #[allow(clippy::type_complexity)]
        let sky_logged: Option<((bool, &'static str, u8, bool, u8, u8), u64, u32, u32)> = None;
        let sky_log_gap = rp_today::logpace::FIRST_MS;
        let sky_log_pace = 0u32;
        let no_band_room = false;
        let mut pages_lent = 0u8;
        // R779 M3: a page made again ahead while still, one band a pass
        // (its index, when begun): a whole page held the loop 200-290 ms
        // on the X51v (os-0030), a band ~35 ms.
        // and the look it began in: bands drawn across a look switch make a
        // page of both looks, never labeled as either (R185's class).
        let page_job: Option<(PageJob, usize, u32, bool)> = None;
        // A moving app list refused for room (R559): the refusals seen and
        // the rounds of the pages' pictures lent to it while this app is
        // open (Hourly, then Now and 10 Day).
        let list_room_seen = 0u32;
        let list_rounds = 0u8;
        let mut spans_shown = [None; rp_today::rain::BANDS];
        let filling: Option<usize> = None;
        // The radar's memory, taken while it is in use (os-slim R3).
        let mut radar: Option<RadarMem> = None;
        let _ = rp_logln!(
            RunLog,
            "clouds unpacked: {} -> {} bytes in {clouds_us} us, {} glyphs",
            rp_today::CLOUDS_PACKED.len(),
            rp_shell::sky::CLOUD_BYTES,
            clouds.glyphs.len(),
        );
        let _ = rp_logln!(
            RunLog,
            "the radio map's pictures unpacked: {} -> {} bytes in {radio_us} us",
            rp_today::RADIO_MAP_PACKED.len(),
            rp_shell::radio_map::BYTES,
        );
        // (the wallpaper comes once, after the settings have said which)
        if !splash {
            two_d.show(rt::delay_us);
        }
        // The 16-bit comparison's fact: how the engine widens a 16-bit
        // source into 32 bits (in the pool, which this 2D-only image leaves
        // unused).
        match rp_today::probe_widen(two_d, POOL.at as usize) {
            Some(w) => {
                let _ = rp_logln!(
                    RunLog,
                    "probe: the engine widens RGB565 to 32 bpp: by repeating the top bits {}, by zeros {}, either {}, neither {} (first: {})",
                    w.replicated,
                    w.zero_filled,
                    w.either,
                    w.other,
                    OptPair(w.first_other)
                );
            }
            None => {
                let _ = rp_logln!(RunLog, "probe: the engine didn't finish the 16-bit copy");
            }
        }
        // The graphics service (ADR-0030) owns the engines from here; the
        // 3D state is lent for the apps' moving lists (R414: the 3D core
        // composes a list's window from its rows ring and the backdrop).
        let three_d = if LIST_3D {
            let room = rp_hal_mem::uninit_in(rp_hal_mem::words_as_bytes_mut(three_d_words));
            let Some(t) = room.map(|(m, _)| ThreeD::new_in(m)) else {
                crash(format_args!("no room for the 3D core's state"))
            };
            Some(t)
        } else {
            None
        };
        let Some(gfx) = in_pool(gfx_state, || {
            Graphics::new(two_d, Pool::two_ended(POOL).taped(&POOL_TAPE), three_d)
        }) else {
            crash(format_args!("started twice"))
        };
        if LIST_3D && !gfx.lend_rows(compose_words) {
            crash(format_args!("the 3D compose's RAM"))
        }
        if REPLAY_REALTIME {
            gfx.set_row_ticks(rt::ticks);
        }
        // a panic in a driver's guarded turn ends that turn (R847)
        rp_image::catch_panics();
        if CLOCK_TOP {
            rp_image::on_crash(clock_put_back);
            clock_top(gfx, "at start");
        }
        let mut gclock = TickClock {
            last: rt::ticks(),
            us: 0,
            rest: 0,
        };
        // The comparison's frame after a depth switch: its time is logged.
        let compare_frame = false;
        // The 3D compose's line's pace (`logpace::Compose`).
        let compose_seen = rp_today::logpace::Compose::default();
        // R471's check of the 3D-composed lists on the X51v: the composed
        // frames seen, checks made, tiles read and found wrong, lines logged.
        let check_seen = 0u32;
        let (checks, check_tiles, check_wrong, check_lines) = (0u32, 0u32, 0u32, 0u32);
        // The pictures unpacked once into the RAM pool (SDRAM outside the
        // image area, unused by this image): R129, the lean rule.
        // The picture store (option C, docs/design/weather-rule0.md): the
        // pictures the screens show, at their sizes; the shell holds handles
        // to them (ADR-0021 rule 1), both renderers read them by handle
        // (ADR-0030 G3), the pixels in SDRAM where the CPU composes
        // (ADR-0022 rule 2).
        let Some(desk) = walled::desk(desk_parts, |m| {
            let _ = rp_draw::pics::Pics::new_paged_in(
                m,
                pics_px,
                &PIC_CLASSES,
                rp_today::SHELL_PIC_CLASSES,
            );
        }) else {
            crash(format_args!("no room for the frame"))
        };
        let walled::Desk {
            frame,
            pics,
            answers,
            large,
        } = desk;
        let pics: &'static rp_draw::pics::Pics<'static> = pics;
        // The shell's slots and the app programs' apart (neither takes the
        // other's).
        pics.wall(&PIC_CLASSES[..rp_today::SHELL_PIC_CLASSES]);
        let Some((frozen_at, _)) = rp_hal_mem::uninit_in::<rp_draw::frozen::Frozen<'static>>(
            rp_hal_mem::words_as_bytes_mut(frozen_obj),
        ) else {
            crash(format_args!("no room for the frozen store"))
        };
        // K10's device proof (`RP_TODAY_PAGING_TEST`): the store 512 KiB
        // (96 before it held programs' own memory, O5 P5), so the warm
        // programs' frozen pictures and memory spill to the card
        let frozen_bytes = rp_hal_mem::words_as_bytes_mut(frozen_words);
        let frozen_bytes = if PAGING_TEST {
            let n = frozen_bytes.len().min(512 * 1024);
            &mut frozen_bytes[..n]
        } else {
            frozen_bytes
        };
        let frozen = rp_draw::frozen::Frozen::new_in(
            frozen_at,
            frozen_bytes,
            rp_hal_mem::bytes_as_pixels_mut(rp_hal_mem::words_as_bytes_mut(frozen_table))
                .unwrap_or_default(),
            rp_hal_mem::words_as_bytes_mut(frozen_piece),
        );
        let frozen: &'static rp_draw::frozen::Frozen<'static> = frozen;
        pics.set_frozen(frozen);
        if PAGING_TEST {
            let held = pics.hold_programs(3);
            let _ = rp_logln!(
                RunLog,
                "paging test: {held} of the programs' picture slots held, the frozen store 512 KiB, memory for a few programs (K10, O5 P5)"
            );
        }
        gfx.two_d().set_pics(pics);
        let keeper = rp_today::Keeper::new();
        let Some(maker) = MAKER
            .put_with(|| rp_today::Maker::new(big_px, shrink_px).timed(|| rt::ticks() / 13 * 4))
        else {
            crash(format_args!("started twice"))
        };
        // The default pack's file: being read, read (its table), or none.
        let def_load: Option<FileLoad> = None;
        let def_index: Option<rp_today::PackIndex> = None;
        let def_failed = false;
        // The same file from the PC through the dock's relay when no card
        // has it: the bytes in so far, and whether the relay can't give it.
        let relay_got: Option<usize> = None;
        let relay_failed = false;
        // The pack chosen other than the default, and its table.
        let chosen: Option<(u8, rp_today::PackIndex)> = None;
        let tail = rp_today::Tail::default();
        // Today's pictures kept made (R706): read once at start; the key
        // they were made under (`None`: none usable), the file's length in
        // `snap_file`, its write a piece a pass, and the look they're made
        // in (the contrast dial's step, Original).
        let snap_tried = false;
        let snap_key: Option<rp_today::snap::Key> = None;
        let snap_len = 0usize;
        let snap_step = SnapStep::Idle;
        let look_key;
        // (the radar's three drawn rain cells were painted here, 119 ms and
        // 128 KB on the X51v: no screen has read them since real rain came)
        let icons = rp_shell::Icons::NONE;
        // The station's dials, painted a piece a pass once Today shows (they
        // held it up 156 ms on the X51v, radioshort-3; Weather finishes them
        // if it opens first).
        let mut dials = DIAL_IMGS
            .put_with(|| [rp_today::NO_IMAGE; rp_shell::station::DIALS.len()])
            .and_then(|imgs| rp_today::DialJob::new(dial_px, imgs));
        let pack_shown = 0u8;

        let cards_bytes = rp_hal_mem::words_as_bytes_mut(cards_words);
        let Some((cf, cards_bytes)) = rp_hal_mem::uninit_in::<Option<(Card, u32)>>(cards_bytes)
        else {
            crash(format_args!("no room for the cards"))
        };
        let cf = no_card_in(cf);
        let Some((card_at, cards_bytes)) =
            rp_hal_mem::uninit_in::<Option<(Card, u32)>>(cards_bytes)
        else {
            crash(format_args!("no room for the cards"))
        };
        let card_at = no_card_in(card_at);
        if !covers_in_pool(cards_bytes) {
            crash(format_args!("no room for the covers' places"))
        }
        let shell = rp_hal_mem::uninit_in(rp_hal_mem::words_as_bytes_mut(shell_words))
            .map(|(m, _)| Shell::new_in(m, rp_today::shell_fonts(), icons, true));
        let Some(shell) = shell else {
            crash(format_args!("no room for the shell's state"))
        };
        shell.start_bare(splash);
        shell.set_clouds(clouds);
        if let Some(large) = sky_large {
            shell.set_large_clouds(large);
        }
        shell.set_radio_art(radio_art);
        shell.keep_lists(shown_words);
        shell.give_apps(rp_hal_mem::words_as_bytes_mut(apps_words));
        // The organiser's entries open the app programs on the card.
        shell.give_pics(pics);
        shell.use_programs(true);
        if UNATTENDED {
            shell.volume_is_a_test_s();
        }
        shell.use_recorder(true);
        // Every call into an app's code guarded (R694): a fault in an app
        // closes the app, not the OS. In user mode, behind the wall (O5);
        // without it (said in the log) as before it.
        let own = walled::Memory {
            calls: calls_at,
            glass: glass_at,
            records: organiser_at,
            long: [net_at, cache_at],
        };
        if let Err(e) = walled::start(calls_words, (answers, large), own) {
            crash(format_args!("the apps' wall: {e}"))
        }
        shell.set_guard(walled::call);
        let t0 = rt::ticks();
        let glass = rp_hal_mem::uninit_in(rp_hal_mem::words_as_bytes_mut(glass_words))
            .map(|(m, _)| rp_shell::glass::make(rp_shell::glass::Grid::new_in(m)));
        shell.give_glass(glass);
        let _ = rp_logln!(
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
        let mut card = card_at;
        let card_tried = true;
        // R779 M1b-2's emulator check: its step and when the song began
        let sound_step = (0u8, 0u32);
        // R738: the radio light's state last set (none yet: set at start)
        let radio_light = 0xFFu8;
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
        let mut kept_anchor = [0u8; clock::KEPT_LEN];
        let anchor_n = card
            .as_mut()
            .and_then(|(c, start)| read_pack(c, *start, *b"RPCLK", stream_buf))
            .map(|n| {
                let n = n.min(clock::KEPT_LEN);
                kept_anchor[..n].copy_from_slice(&stream_buf[..n]);
                n
            });
        // K9: every program's place on the card, one mount for all
        let places_t0 = rt::ticks();
        if let Some((c, start)) = card.as_mut() {
            let n = find_places(c, *start);
            let _ = rp_logln!(
                RunLog,
                "program: {n} of {} programs' files found in one run on the card in {} us",
                rp_today::program::PROGRAMS.len(),
                rt::ticks().wrapping_sub(places_t0) / 13 * 4
            );
        }
        let clock_rate = clock::Rate::of(&kept_anchor);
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
                    let f = clock_rate.keep(&a);
                    rp_today::cardread::with(|scratch| vol.put("RPCLKA.PAK", &f, scratch).is_ok())
                });
            let _ = rp_logln!(
                RunLog,
                "clock: the PC's time kept with the real-time clock at {rtc_now} ({})",
                if kept { "on the card" } else { "not written" }
            );
        }
        let carried = match how {
            clock::How::Carried(s) => i64::from(clock_rate.seconds(s)),
            _ => 0,
        };
        card_min = time_file
            .as_ref()
            .and_then(|f| clock::from_card(f))
            .map(|m| m + carried.div_euclid(60))
            .filter(|_| !PARITY_WALK)
            // the walk's taps are for the day its script was run on
            .or(PARITY_WALK.then_some(rp_today::replay::WALK_MINUTE));
        // (the seconds into that minute, or the clock is up to 59 s slow
        // until the next docking)
        let card_ms = carried.rem_euclid(60) * 1_000;
        // the counter's reading and the time it stood for
        let clock_mark = matches!(how, clock::How::Carried(_))
            .then(|| card_min.map(|m| (rtc_now, m * 60_000 + card_ms)))
            .flatten();
        match how {
            clock::How::Carried(s) => {
                let _ = rp_logln!(
                    RunLog,
                    "clock: started from the card, the PC's last time carried {s} s by the real-time clock ({rtc_now}), its crystal's own error {:?} parts in a million",
                    clock_rate.ppm()
                );
            }
            clock::How::Stale => {
                let _ = rp_logln!(
                    RunLog,
                    "clock: the real-time clock's count ({rtc_now}) can't carry the PC's last time: it is stale"
                );
            }
            clock::How::Pc | clock::How::None => {}
        }
        // The zone's offset, for times kept in UTC (an online calendar's).
        let utc_offset = time_file
            .as_ref()
            .filter(|_| !PARITY_WALK)
            .and_then(|f| clock::offset_of(f));
        if let Some(off) = utc_offset {
            shell.set_utc_offset(off);
        }
        // The PC's clock in UTC, for the kept forecast's age (R155): only
        // the PC's, never the build's.
        if let (Some(m), Some(off)) = (card_min, utc_offset) {
            shell.set_clock_utc((m - i64::from(off)) * 60);
            crate::ostls::utc((m - i64::from(off)) * 60);
        }
        match card_min {
            Some(m) => {
                let t = clock::time_at(m);
                shell.set_year(year_at(m));
                shell.set_time(t);
                // The date and time set, to check against the PC's (R182).
                const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
                let _ = rp_logln!(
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
                let _ = rp_logln!(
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
        let saves_wait = keep_claims(card, "at the start");
        let org: Option<rp_today::organiser::Files> = match card
            .as_mut()
            .filter(|_| !PARITY_WALK)
            .map(|(c, start)| {
                rp_hal_x51v::cardsink::settle_sd();
                rp_today::organiser::find(&mut *c, *start, map_scratch).map(|(files, made)| {
                    let picked = shell
                        .pim()
                        .and_then(|s| rp_today::organiser::begin(&mut *c, &files, s));
                    (files, made, picked)
                })
            }) {
            Some(Ok((files, made, picked))) => {
                let _ = rp_logln!(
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
                let _ = rp_logln!(
                    RunLog,
                    "organiser: records kept in RAM only this run ({})",
                    match got {
                        Some(Err(e)) => e,
                        _ if PARITY_WALK => "the parity walk leaves the card's alone",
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
        let org_load = (0usize, 0u32);
        let org_saved = (0u32, 0u32);
        let org_stall_logged = false;
        let org_card = card.as_mut().map_or(0, |(c, start)| {
            rp_hal_x51v::cardsink::settle_sd();
            rp_fat::AnyVolume::serial(&mut *c, *start).unwrap_or(0)
        });
        match card
            .as_mut()
            .filter(|_| !PARITY_WALK)
            .and_then(|(c, start)| read_pack(c, *start, *b"RPSET", stream_buf))
        {
            Some(n) => {
                shell.settings_from_card(&stream_buf[..n]);
                let _ = rp_logln!(
                    RunLog,
                    "settings: read from the card ({n} bytes) in {} us: icon pack {}",
                    rt::ticks().wrapping_sub(t0) / 13 * 4,
                    shell.icon_pack()
                );
            }
            None => {
                let _ = rp_logln!(
                    RunLog,
                    "settings: none on the card (the relay's at its answer)"
                );
            }
        }
        // The system's settings (O3-4): the card's wallpaper pack counted,
        // the kept record read (a new card: the defaults), the wallpaper
        // picked shown before the first frame, Classic loaded in the loop.
        // (the battery out while an old program ran, or before they were)
        if saves_wait {
            put_saves(&mut card, game_file, prog_scratch);
        }
        let walls = card.as_mut().map_or(0, |(c, start)| count_walls(c, *start));
        // The wallpaper's name for the renderer (rp_today::WALL_BASE at
        // start, one up each change).
        let mut wall_id = rp_today::WALL_BASE;
        // Game Mode's swap file (the full tier, os-build.md O4c-6c): found
        // or made at the first game, kept for the rest.
        // (and the CF card's sectors when it's on CF, R788; 0: SD)
        let swap_place: Option<(rp_today::swapfile::Place, u32)> = None;
        let mut sys = SysTodo {
            wall: false,
            own: None,
            load_desk: false,
            save: false,
            kept: None,
            on: rp_today::ontime::Keeper::default(),
            dimmed: false,
            desk: rp_today::syscard::Desk::NONE,
        };
        let mut system = rp_app::system::System {
            wallpapers: walls,
            ..rp_app::system::System::DEFAULT
        };
        if !PARITY_WALK && let Some((c, start)) = card.as_mut() {
            rp_hal_x51v::cardsink::settle_sd();
            match rp_today::syscard::open(
                &mut *c,
                *start,
                &mut map_scratch[..rp_today::cardfiles::SCRATCH],
                walls,
            ) {
                Ok((k, s)) => {
                    sys.on = system::on_started(&k.on, shell.now());
                    sys.kept = Some(k);
                    if let Some((s, desk)) = s {
                        system = s;
                        sys.desk = desk;
                    }
                }
                Err(e) => {
                    let _ = rp_logln!(RunLog, "system: the settings' file: {e}");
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
        let _ = rp_logln!(
            RunLog,
            "start: Settings {} the card: Start's tools {}",
            if settings_here { "on" } else { "not on" },
            if settings_here {
                "in Settings' Screen & region"
            } else {
                "in Start"
            }
        );
        log_system("kept", &system);
        let _ = rp_logln!(RunLog, "system: {walls} wallpapers on the card");
        // The one wallpaper this start shows, once. (The built-in was
        // unpacked, converted and shown first, then the picked one over it:
        // 332 ms of the X51v's 1,690 to Today, radioshort-3.)
        {
            let t0 = rt::ticks();
            let mut shown = system.wallpaper;
            if let Err(e) = wall_into(card, shown, net_buf, wallpaper) {
                let (k, n) = wall_tag(shown);
                let _ = rp_logln!(RunLog, "wallpaper: {k}{n}: {e}");
                shown = rp_app::system::Wallpaper::BuiltIn;
                if let Err(e) = wall_into(card, shown, net_buf, wallpaper) {
                    crash(format_args!("the built-in wallpaper: {e}"))
                }
            }
            let dim = shown == system.wallpaper && system.dim_at_night && shell.night();
            if dim {
                rp_today::dim_wallpaper(wallpaper);
            }
            sys.dimmed = dim;
            while matches!(gfx.poll(&mut gclock), Step::Wait(_)) {}
            let tuned = wall.set_picture(system.contrast, system.original);
            maker.set_look(system.contrast, system.original);
            look_key = (system.contrast, system.original);
            shell.set_dial(system.contrast, system.original);
            let split = rp_today::load_wallpaper(gfx.two_d(), wallpaper, Depth::Rgb565, wall);
            shell.set_wall(wall.found());
            gfx.two_d().wallpaper_changed();
            if tuned || dim || shown != rp_app::system::Wallpaper::BuiltIn {
                wall_id += 1;
            }
            gfx.two_d().wallpaper_is(wall_id);
            let (k, n) = wall_tag(shown);
            let _ = rp_logln!(
                RunLog,
                "wallpaper: {k}{n}{} up in {} us (the image's own: {WALL_NAME})",
                if dim { ", dimmed for the night" } else { "" },
                rt::ticks().wrapping_sub(t0) / 13 * 4
            );
            wall_split_line(split);
        }
        // How loud the user keeps it, before the startup sound: the store
        // read whole here (~80 ms for 418 sectors on the X51v), its rest left
        // to the loop past a sixth of a second.
        let mut org_load = org_load;
        if shell.may_sound_itself()
            && let (Some(files), Some((c, _)), Some(s)) = (org.as_ref(), card.as_mut(), shell.pim())
        {
            let t0 = rt::ticks();
            while !s.loaded() && rt::ticks().wrapping_sub(t0) < 160 * TICKS_MS {
                org_load.0 += rp_today::organiser::load(&mut *c, files, s, org_buf);
            }
            org_load.1 = rt::ticks().wrapping_sub(t0) / 13 * 4;
            if s.loaded() {
                shell.pim_loaded();
            }
        }
        // A replay starts from the default desktop, as `xtask motion-replay`'s
        // model does (R800: the card's saved Classic made Today's swipes
        // taps on its icons, every later step on another screen); one the
        // replay picks in Settings still loads.
        sys.load_desk = !REPLAY && system.desktop == rp_app::system::Desktop::Classic;
        // The forecast kept on the card (R155), shown before any answer.
        kept_forecast(shell, card, stream_buf, utc_offset);
        crate::osdays::kept(shell, card);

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
        // (and R914/R922's probe runs: run today-0185 read nothing without)
        if LOOK_CHECK || checks::PROBES {
            gfx.grant_readback(pc);
        }
        log_glass(shell);
        // Today's picture kept as it is left and the return started from it
        // (the ruling of 2026-11-12 on R191), with the pages' client (the
        // 2D-only build draws the return whole).
        if pc.is_some() {
            shell.keep_today_list(today_words);
        }
        // The radar's frames (R184 step 2): their own client, so their
        // pictures are counted and given back apart from the pages'.
        let Some(rc) = gfx.client(RADAR_QUOTA) else {
            crash(format_args!("no graphics client for the radar"))
        };
        // The carousel (SPB-3e): its own client, its faces and the scene.
        let ring3d = if pc.is_some() { Ring::new(gfx) } else { None };
        let warm = Warm::default();
        // A program opened this pass: its kept card answers served now.
        let mut serve_now = false;
        // The carousel's faces on the card (R504): not opened yet (`None`),
        // or opened (`Some(None)`: the card has no room for them).
        let face_card: Option<Option<rp_today::facecard::Kept>> = None;
        let Some(cpu_layer) = Layer::new(layer_px, W as u32, PIC_ROWS as u32, W) else {
            crash(format_args!("page layer"))
        };
        let mut cpu = CpuRenderer::new(cpu_layer, plane_bytes, W * 4, PlaneFormat::Argb8888);
        cpu.set_pics(pics);
        let _ = rp_logln!(
            RunLog,
            "icons: the picture store {} slots, {} bytes; the default pack's file {DEF_FILE} bytes; {} pictures wanted",
            pics.slots(),
            rp_draw::pics::Pics::words(&PIC_CLASSES) * 4,
            shell.wanted().count(),
        );
        // Hourly's graph: one store picture painted once a forecast, drawn
        // the same on the planes and the 2D path.
        let mut graph_key: Option<u32> = None;
        let chart_key: Option<u32> = None;
        let t0 = rt::ticks();
        rp_today::keep_graph(shell, pics, &mut graph_key);
        let _ = rp_logln!(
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
        // (2026-11-06, run r184s3c: after switching to dark in Weather
        // settings the light Now page showed before its rebuild; the page's
        // picture was handed over as built, and a look change asked no page
        // to be rebuilt ahead).
        let page_light: [Option<bool>; 3] = [None; 3];
        let last_light = shell.light();
        // The screen's brightness (Settings > SCREEN; kit os-0013).
        // Iterate, don't imitate (rule 0): Windows Mobile's Backlight
        // applet steps the PWM's duty in even counts, so its low steps
        // jump and its high ones look alike; iOS and Android scale the
        // picture for their dimmest levels, which on this 6-bit panel
        // would merge neighbouring levels of every gradient. Ours sets the
        // backlight itself on the driver's perceptual curve (level squared
        // of full duty: 50% looks half as bright), every level of the
        // picture kept, less power at every step down, in both looks.
        // Found dark it is lit too: Windows Mobile always leaves it on, but
        // nothing has when this OS is the first to run (a flash install; the
        // emulator), and the screen would stay black (R740).
        let backlight = pwm0.map(rp_drv_pxa_pwm::Backlight::new).map(|mut b| {
            let (on, _) = b.duty();
            (b, on)
        });
        let backlight_on = 0u32;
        // The standby face's slow clock on (R136), and whether turbo was
        // on before it.
        let (standby_slow, turbo_was) = (false, false);
        // The look of the last frame drawn (R442 L4's fade starts at the
        // first frame of a new look); none before the first frame, which
        // never fades (the screen held something else before it: the
        // emulator's look check, 2026-12-01, faded in at 0 ms).
        let drawn_light: Option<bool> = None;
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
        let _ = rp_logln!(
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
        let shown_tab: Option<u8> = None;
        // The plane path off because a page couldn't be held (no room):
        // the pages drawn on screen 0 until all three are held again.
        let planes_lost = false;
        // A Reveal under way (R470: the app's planes from its first refresh,
        // screen 0 drawn inside the window, the page gliding on its layer),
        // its start (ms, commits), and the openings so far.
        let revealing = false;
        let (reveal_t0, reveal_c0) = (0u64, 0u32);
        let reveal_started = false;
        // (R777) the Reveal's glide graded on its own frames: the periods
        // between its commits (us), the last commit's ticks, and its
        // frames' CPU (sum, count, worst). Its burst ran on into the
        // page's repaints after it, whose median hid a slow glide.
        let reveal_gaps = [0u32; 32];
        let reveal_n = 0usize;
        let reveal_last = 0u32;
        let reveal_done = 0u32;
        // (R777) each step's two halves: staged to done (the engine and the
        // blanking), done to the next staged (the loop), summed in us
        let reveal_staged = 0u32;
        let reveal_split = (0u32, 0u32);
        // (R777) the 2D renderer's work over the Reveal's frames: engine
        // us, waits us, rectangles, pixels copied, blended, converted, and
        // the frames counted
        let reveal_eng = [0u32; 8];
        let reveal_cpu = (0u32, 0u32, 0u32);
        let opens = 0u32;
        // Movements not given a line of their own (smooth, or a tap's two
        // frames).
        let movements_quiet = 0u32;
        // Bursts of frames with nothing moving, content arriving (R580).
        let repaints = 0u32;
        // Slow moving frames left out of the log as like the last one
        // logged (the same screen, nothing uploaded, words within 64, time
        // within a tenth): the living sky's steady frames after a return to
        // Today filled the 64 KiB log and dropped the look check's verdict
        // (run today-0110, 2026-11-09). Counted, and the worst kept.
        let slow_alike = 0u32;
        let slow_alike_worst = 0u32;
        let slow_last: Option<(rp_shell::Screen, u32, u32)> = None;
        let mut batch = Batch::default();
        let screen_logged = (rp_shell::Screen::Today, u8::MAX, u8::MAX);
        // The opening's trace: refreshes recorded, the last refresh's
        // count (`DSIG` is published at line 3 of the next), and how many
        // refreshes to keep recording after the opening ends.
        let trace = trace_words;
        let (trace_n, trace_on, trace_tail) = (0usize, false, 0u32);
        // The first refresh sampled after the opening ended (its end's
        // summary, every opening).
        let trace_end: Option<usize> = None;
        let last_line = 0u32;
        let trace_due = false;
        // R697's check of the top bar: when next, what was last logged, how
        // many lines.
        let (bar_next, bar_last, bar_logged) = (0u64, None::<(&str, (u32, u32, u32, u32))>, 0u32);
        let meant = (0u16, 0u16, 0u16, 0u16, 0u16);
        let retire: Option<Handle> = None;
        // A return to Today this frame: whether it could start from the
        // kept picture, and the areas it marked (for its log line).
        let back_from_kept: Option<(bool, usize)> = None;
        // Since when another screen has been up and still (ms): Today is
        // composed ahead into its kept picture only after a second of it.
        let away_quiet_since = 0u64;
        // The minute and look Today was last composed ahead (or checked)
        // for while away: checked again only when either changes (R248: the
        // living sky changed Today's list every second, so it was composed
        // 600 times in ten minutes, 35-52 ms of CPU each, for a picture
        // the return redraws wherever it differs anyway).
        let ahead_for: Option<(u64, bool)> = None;
        // A page whose build found no room: its draw list's key and the
        // pool's room then (free bytes, largest block). Not tried again
        // until one of them changes (today-0036 retried every pass, 487
        // times; R582, runs os-0012 and emu-happy: a page lent to an app
        // was tried every still pass while the carousel was open, its
        // refusals logged 202 times).
        let no_room: [Option<(u32, (u32, u32))>; 3] = [None; 3];
        // The pages' draw lists to check against their pictures (a new
        // minute), rebuilt ahead while the screen is still.
        let pages_check = pages_lent != 0;
        // The last key or pen event (run os-0012): each of 20
        // glass-slider steps set off Today's three pages' rebuild ahead
        // (117-290 ms of CPU each, 10.4 s over the run) between two steps
        // of the same drag, so the next step waited for it; touch to
        // screen median 73.8 ms against os-0011's 62.9. The pages wait
        // for the hands to be off.
        let input_ms: u64 = 0;

        // Input: the keypad and the touch screen, interrupt-driven.
        let (Some(kp), Some(gpio), Some(ssp)) =
            (rt::take_keypad(), rt::take_gpio(), rt::take_ssp1())
        else {
            crash(format_args!("no keypad, GPIO or SSP"))
        };
        let mut keypad = Keypad::new(kp);
        keypad.enable();
        pen::keypad_in(keypad);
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
        // The music player (R708), made in its room of the pool.
        // Its state (a song's words, cover and samples, ~1.7 KB) in a slot
        // of its own, not on main's frame (R761: os-0027's two watchdog
        // resets were the song path overflowing the stack, main's frame
        // under it).
        let made = in_pool(queue_words, rp_today::queue::Queue::new).and_then(|q| {
            let (at, _) = rp_hal_mem::uninit_in::<rp_today::music::Player>(
                rp_hal_mem::words_as_bytes_mut(player_words),
            )?;
            Some(rp_today::music::Player::make(at)).map(|p| {
                // (their program's, os-slim F5)
                p.set_link(decode::link);
                Music::new(
                    ImageOs,
                    CHIME_LEVEL,
                    p,
                    q,
                    rp_hal_mem::words_as_bytes_mut(song_words),
                )
            })
        });
        let Some(music) = in_pool(music_state, || made) else {
            crash(format_args!("started twice"))
        };
        let Some(song_info) = in_pool(info_words, || None) else {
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
            Some(rp_hal_mem::words_as_bytes_mut(bt_words)),
        );
        if let Some(b) = bt {
            sound::put_bt(b);
        }
        // (a chip without its supply isn't fed through its reset, R659)
        if rp_wifi_x51v::LINE_LOW
            && let Some(c) = cpld_of(&mut audio, &mut spare_cpld)
        {
            rp_wifi_x51v::rest(&mut gpio.borrow_mut(), c);
        }
        // Wi-Fi (R681): the chip left as found until the Wireless app's
        // switch; its window and room kept for then.
        let _ = match rp_hal_x51v::devices::take_wifi() {
            Some((_attr, common, _timings)) => {
                let room = rp_hal_mem::words_as_bytes_mut(wifi_words);
                rp_hal_mem::uninit_in::<crate::oswifi::Wifi>(rp_hal_mem::words_as_bytes_mut(
                    wifi_state,
                ))
                .map(|(at, _)| {
                    crate::oswifi::put(at.write(crate::oswifi::Wifi::new(room, common)));
                })
            }
            _ => {
                let _ = rp_logln!(RunLog, "wi-fi: no window: no Wi-Fi");
                None
            }
        };
        let _ = rp_logln!(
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
            bell: None,
            tune: rp_player::tune::Tune::give(rp_hal_mem::words_as_bytes_mut(tune_words)),
        });
        if SOUND_THREAD || SOUND_TEST {
            let _ = match sound::start(sound_stack) {
                Ok(()) => rp_logln!(
                    RunLog,
                    "sound: its thread runs (priority 80, a {} KB stack), the loop's late refills its",
                    SOUND_STACK_WORDS / 256
                ),
                Err(e) => rp_logln!(RunLog, "sound: no thread ({e}): the loop refills alone"),
            };
            // K12b: TLS's worker, less urgent still
            if let Err(e) = crate::ostls::start(tls_stack) {
                let _ = rp_logln!(RunLog, "tls: no worker ({e}): https stations refused");
            }
            // R1111: the film's thread, between the sound and the loop
            if film_ready && let Err(e) = film::start(film_stack) {
                let _ = rp_logln!(RunLog, "films: no thread ({e}): none is played");
            }
            // the radio's thread: frames off its chip while the loop draws
            if crate::oswifi::THREAD
                && let Err(e) = crate::oswifi::start(wifi_stack)
            {
                let _ = rp_logln!(RunLog, "wi-fi: no thread ({e}): the loop takes its frames");
            }
            // R779 M2: storage's worker, in the loop's sleeps
            let _ = match crate::storage::start(storage_stack, storage_job) {
                Ok(()) => rp_logln!(
                    RunLog,
                    "storage: its worker runs in the loop's sleeps (priority 95, a {} KB stack)",
                    STORAGE_STACK_WORDS / 256
                ),
                Err(e) => rp_logln!(
                    RunLog,
                    "storage: no worker ({e}): the loop reads for itself"
                ),
            };
            // O5 P6a: the driver hosts' domains closed to every thread
            // until it touches them (each first opening logged); P6b: each
            // helper thread held to its grants (given as it was spawned), a
            // touch outside them refused in the wall check, counted and
            // logged on the X51v (a missed grant never stops the device;
            // strict there after a run with films and https radio shows none)
            let strict = option_env!("RP_TODAY_WALL_TEST").is_some();
            rp_kernel_os::hosts_strict(strict);
            let _ = match rp_kernel_os::hosts_start(true) {
                Ok(()) => rp_logln!(
                    RunLog,
                    "hosts: on, each helper thread held to its grants ({}); each thread's first opening of each named",
                    if strict {
                        "strict: a touch outside them refused"
                    } else {
                        "a touch outside them counted"
                    }
                ),
                Err(e) => rp_logln!(RunLog, "hosts: not on ({e})"),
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
        let run = pen::Run::new(in_pool(pen_run, rp_hal_pxa27x::spirun::Room::new));
        let touch = Tsc2046::new(
            ssp.with_runner(run),
            OwnPin::new(cs_pin, TS_CS),
            OwnPin::new(pen_pin, TS_PENIRQ),
        );
        let Some(pen_queue) = in_pool(pen_queue, pen::Queue::new) else {
            crash(format_args!("started twice"))
        };
        let _ = match pen::start(touch, pen_stack, pen_queue) {
            Ok(()) => rp_logln!(
                RunLog,
                "pen: its thread samples every {PEN_DOWN_SLEEP_MS} ms while the pen is down, {PEN_DRAG_SLEEP_MS} in a drag (priority 85), the loop drains them"
            ),
            Err(e) => rp_logln!(RunLog, "pen: no thread ({e}): the loop samples for itself"),
        };
        if WALL_TEST {
            wall::test();
        }
        let (Some(keys_irq), Some(mut pen_irq)) = (
            rt::take_irq(irq::KEYPAD),
            rt::take_gpio_irq(TS_PENIRQ, rt::Edge::Falling),
        ) else {
            crash(format_args!("no IRQs"))
        };
        rt::time_line(pen::KEY_LINE, &keys_irq);
        rt::time_line(pen::PEN_LINE, &pen_irq);
        // V17: the 2700G's line (GPIO85, 1 when quiet: night-2700g-line),
        // so the loop sleeps until the 2D engine is done. Without it the
        // service's timed looks go on as they were.
        let mut gpu_irq = rt::take_gpio_irq(GPU_LINE, rt::Edge::Falling);
        gfx.two_d().end_on_line(gpu_irq.is_some());
        // R610: a 2D frame's flip is the chip's own (night-2700g-flip)
        gfx.two_d()
            .post_flips(Some(rp_vram_map::FLIP_LIST.at as usize));
        let key_events = Keys::new(Timing::DEFAULT);
        let gauge = crate::osbatt::Gauge::new();
        // the battery's heat (R741): the charge rate's pin as found, put
        // back when the cut ends
        let heat = crate::osbatt::Heat::default();
        let rate_was: Option<bool> = None;
        // Whether a reading that is no battery's has been said (R750).
        let batt_odd = false;
        let fuel = rp_drv_battmeter::fuel::Fuel::new();
        let mut net: Option<Net> = None;
        // Since when the link to the PC has been down (`LINK_GRACE_MS`).
        let link_down_since: Option<u64> = None;
        let link_configured = false;
        let link_said_down = false;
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
                let mut uhc = rt::take_uhc();
                match uhc.as_mut() {
                    Some(uhc) => {
                        udc.unplug(uhc, &mut rt::delay_us);
                    }
                    None => udc.disable(),
                }
                match udc.enable() {
                    Ok(()) => {
                        let _ = rp_logln!(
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
                            cable: rp_today::link::Cable::new(),
                            late: rp_today::link::Late::new(),
                            cmd: rp_today::link::Command::default(),
                            home: false,
                            pipe: false,
                            cards: false,
                            uhc,
                        });
                    }
                    Err(e) => {
                        let _ = rp_logln!(RunLog, "net: USB not enabled ({e:?})");
                    }
                }
            }
        }
        let usb = if USB_HOST {
            usb_host_start(usb_words, 0)
        } else {
            None
        };
        unused::at_start();
        let _ = rp_logln!(
            RunLog,
            "touch: GPIO24 function {cs_found} as found, now a plain GPIO (chip select)"
        );
        // Samples recorded into the run log so far (see RECORD).
        let recorded = 0u32;
        // The pen interrupt fired since the pen was last up.
        let irq_seen = false;
        // Until the align screen runs: the rough default from the first
        // taps (no settings store yet to keep a better one).
        let mut cal = Calibration::X51V_DEFAULT;

        // Time: the OS timer (3.25 MHz, wraps every 22 minutes) summed into
        // milliseconds since start.
        let last_ticks = rt::ticks();
        let sub_ms = 0u32;
        let mut now_ms = 0u64;
        // The unattended game test (`AUTO_GAME_S`): still to start, and
        // when to go back to the loader after it.
        let auto_game = AUTO_GAME_S > 0;
        let auto_back_ms: Option<u64> = None;
        let auto_app = AUTO_APP;
        // When a picture was last kept under a moving sky (below).
        let kept_moving_ms = 0u64;
        // The local time at `now_ms` 0, in ms: set at the start, and again
        // from the PC's whenever the dock link's ping brings it (R564).
        let clock_ms = card_min.unwrap_or_else(start_minutes) * 60_000 + card_ms;
        let minute_shown = -1i64;
        let pc_time: Option<(i64, i32)> = None;
        // The dock's time kept on the card with the real-time clock's
        // count (R587), owed until the screen is still; once a run, or
        // again whenever the clock had to be moved.
        let clock_owed: Option<[u8; clock::KEPT_LEN]> = None;
        let clock_anchored = false;

        // Touch to flush, and the parts of a tap's answer, for their medians.
        // (one at a time, each made where it lies: the five together were
        // 5 KB on `main`'s stack)
        let lat_bytes = rp_hal_mem::words_as_bytes_mut(latency_words);
        let Some((l0, lat_bytes)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let latency = l0.write(Latency::new());
        let Some((l1, lat_bytes)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let settle = l1.write(Latency::new());
        let Some((l2, lat_bytes)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let queueing = l2.write(Latency::new());
        let Some((l3, lat_bytes)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let to_flip = l3.write(Latency::new());
        let Some((l4, lat_bytes)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let period = l4.write(Latency::new());
        let Some((l5, lat_bytes)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let burst_cpu = l5.write(Latency::new());
        let Some((l6, lat_bytes)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let burst_engine = l6.write(Latency::new());
        let Some((l7, lat_bytes)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let burst_period = l7.write(Latency::new());
        // The hardware's edge to the press handed on, the pen's and the
        // buttons' (docs/drivers/touch.toml, buttons.toml).
        let Some((l8, lat_bytes)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let pen_edge = l8.write(Latency::new());
        let Some((l9, _)) = rp_hal_mem::uninit_in::<Latency>(lat_bytes) else {
            crash(format_args!("no room for the latencies"))
        };
        let key_edge = l9.write(Latency::new());
        // The movement in progress: when its first and last frames were
        // queued (ms), and its background pixels and rows written.
        let burst: Option<(u64, u64)> = None;
        // When its last frame was queued, in the timer's ticks: the
        // period between frames to the microsecond (R571: counted in whole
        // milliseconds, a frame every refresh, 16,569 us, read 17,000 us
        // more often than 16,000, so its median was 17,000, "58.8 fps",
        // and the verdict failed a movement at the panel's full rate: run
        // os-0010's one composed list, 20 frames at "17000 us").
        let burst_ticks = 0u32;
        // When the frame to come was first wanted (ticks), and the
        // movement's intervals left out of its periods: under the finger a
        // frame comes only when the stylus moved, so an interval in which
        // none was wanted until more than a refresh after the last frame
        // began is the stylus resting or moving slowly, not a frame held
        // (emu-apps, 2026-12-06: Notes' ink, six pen positions held 150 ms
        // each by the check, read "6.8 fps" with 0.26 ms of CPU a frame).
        // Counted and said in the line, so a pen read too seldom (R562)
        // still shows.
        let want_ticks: Option<u32> = None;
        let burst_idle = 0u32;
        let burst_cost = [0u32; cost::N];
        // What drove the movement's frames (interaction.md's motion
        // targets differ by it: 60 fps under the finger, 30 the floor):
        // `BURST_FINGER`, `BURST_OPENING`, `BURST_ANIM` bits.
        let burst_kind = 0u8;
        // Its frames drawn with the stylus down.
        let burst_down = 0u32;
        // R777: what held its frames once wanted. The pen's moves in it,
        // and the passes a wanted frame waited on the engine (the frame
        // before still drawing or flipping), the aside, the backdrop being
        // painted, a reveal: os-0030's drags slept ~37 ms a frame with 2.4
        // ms of CPU, frames wanted within a refresh and drawn 40 ms apart,
        // and nothing said which hold it was.
        let burst_moves = 0u32;
        let burst_held = [0u32; 4];
        let burst_jobs = [0u16; 9];
        // What is under the Weather app's page: the wallpaper (None) or the
        // radar map (Some(ink)).
        let backdrop_shown: Option<rp_weather::maplayers::Look> = None;
        let map_up = false;
        let (burst_bg_px, burst_rows, burst_reused) = (0u64, 0u32, 0u32);
        let burst_parts = [0u32; 7];
        let burst_list = [0u32; 2];
        let burst_spent = [0u32; rp_graphics::compose::SPENT];
        let frames = 0u32;
        // Pictures the renderers drew nothing for (R181): all so far, the
        // CPU renderer's count when last read, the last one said and how
        // many lines (a picture missed every frame says so once).
        let pics_missed = 0u32;
        // Commits the service refused as busy (each tried again).
        let commits_busy = 0u32;
        let cpu_missed_seen = 0u32;
        let missed_said: Option<(rp_draw::pics::Pic, rp_draw::pics::Miss)> = None;
        let missed_lines = 0u32;
        let overflow_logged = false;
        let draw_us_worst = 0u32;
        // An app's window opening on the renderer's layers (R395): when it
        // began (ms), its frames and the worst wait for the frame before
        // it (the engine's time; a slow frame's CPU has its own line).
        let app_open: Option<(u64, u32, u32)> = None;
        // Whether the opening under way was seen on the display's planes
        // (in depth: R521), for its log line.
        let open_planes = false;
        let closing = false;
        // When the worst frame was drawn and on what (R171: the budget's
        // failures name their frame).
        let draw_worst_at = (0u64, rp_shell::Screen::Today, 0u8, false);
        // The CPU time of the frame last queued (for the slow-answer line).
        let last_frame_us = 0u32;
        // Samples to what the person meant (rp_touch_cal::Filter).
        let mut filter = Filter::new();
        // When the pen landed (OS timer): latency counts from the touch.
        let landed_ticks: Option<u32> = None;
        // Times the pen-detect line said down with no pressure behind it
        // (diagnostics: the line recovering slowly after a sample).
        let phantom = 0u32;
        // Touches found by the pen interrupt, and by the idle check.
        let (found_by_irq, found_by_poll) = (0u32, 0u32);
        let mut pending: Option<u32> = None; // when the input being answered was read
        // An answered input whose frame is with the engine, not yet shown.
        let mut showing: Option<u32> = None;
        // What was pressed and whether it was answered (2026-11-14: a press
        // with no answer left no line). In its slot (1,808 bytes: out of
        // `main`'s frame, the stack rule).
        let Some(trail) = in_pool(trail_state, rp_today::trail::Trail::new) else {
            crash(format_args!("started twice"))
        };
        // The window's backdrop (design-language.md version 3): a screen of
        // RGB565 in the 2700G's pool, painted when the screen up wants
        // another (an app opened, the look changed), and the one painted.
        // Two screens where the pool has room: the second is the first lit
        // by the glass streaks, for the glass in the window (2026-12-05).
        let window_lit = pc.and_then(|pc| gfx.picture_rgb565_rows(pc, 1280).ok());
        let window_pic = window_lit.or_else(|| pc.and_then(|pc| gfx.picture_rgb565(pc).ok()));
        if window_pic.is_some() && window_lit.is_none() {
            let _ = rp_logln!(RunLog, "backdrop: no room for its copy lit for the glass");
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
        let window_key: Option<rp_app::aurora::Backdrop> = None;
        // The backdrop painted ahead (R547): what the stylus is down on, or
        // the D-pad's focus rests on, would open a window on it
        // (`Shell::backdrop_ahead`), so it is painted a few bands a pass
        // while no window reads the picture, and the frame that opens the
        // window finds it done or finishes what is left. Painted whole in
        // that frame it was 37,236 us of the frame's 37,432 (emu-today,
        // 2026-12-05; a frame may take 33,000). While it is half painted
        // `window_key` is `None`: the picture is nobody's.
        let Some((a0, _)) = rp_hal_mem::uninit_in::<Option<rp_app::aurora::Painter>>(
            rp_hal_mem::words_as_bytes_mut(ahead_words),
        ) else {
            crash(format_args!("no room for the backdrop painted ahead"))
        };
        let ahead = a0.write(None);
        let coming = coming_in(coming_words);
        let (ahead_us, ahead_passes, ahead_ok) = (0u32, 0u32, true);
        // A backdrop whose painting ahead was refused: not tried ahead
        // again (it is painted at the open), so the loop never wakes for it.
        let mut ahead_refused = None;
        shell.use_backdrops(window_pic.is_some());
        if window_pic.is_none() {
            let _ = rp_logln!(
                RunLog,
                "backdrop: no picture for it (the windows keep their row)"
            );
        }
        // R115's chase (2026-10-30): each 2D frame flipped for want of a
        // copy window, kept for the summary (no card write mid-run,
        // C59): the scan line, its rectangles (top, rows, pixels), the
        // copies' band.
        let Some(windowless) = in_pool(windowless_words, || -> Windowless {
            [(0, [(0, 0, 0); 3], 0, None); 16]
        }) else {
            crash(format_args!("started twice"))
        };
        let windowless_n = 0usize;
        let no_window_seen = 0u32;
        // The radios' share of the loop since the last answer (kit
        // os-0023: the Bluetooth app slow to answer): Bluetooth's and
        // Wi-Fi's passes, each summed and its longest (us).
        let radio_us = (0u32, 0u32, 0u32, 0u32);
        let page_ahead_us = (0u32, 0u32);
        // R185's look check: passes judged right per look (dark, light) and
        // page, wrong, unknown; the look last seen chosen.
        let look_seen = [[0u32; 4]; 2];
        let look_wrong = 0u32;
        let look_unknown = 0u32;
        let look_last: Option<bool> = None;
        // The GPU renderer's costs (rp_mbx_render::FrameStats), worst seen.
        let (queue_worst, wait_worst, engine_worst, rebuilds) = (0u32, 0u32, 0u32, 0u32);
        // The replay: its steps, when the pause before the next touch ends
        // (ms), whether a touch is in progress, the last sample's time.
        let mut replay = rp_today::replay::steps(rp_today::replay::DATA).peekable();
        let replay_until: Option<u64> = None;
        let mut replay_touching = false;
        // The parity walk's D-pad and buttons (`replay::Step::key`).
        let mut walk_key: Option<Key> = None;
        let replay_last: Option<u32> = None;

        // The profile's zones (see PROFILE).
        let (z_touch, z_filter, z_shell, z_compositor) =
            (Zone::new(), Zone::new(), Zone::new(), Zone::new());
        let mut ls = Loop {
            t_image,
            wall,
            stream_buf,
            snap_file,
            map_file,
            map_scratch,
            org_buf,
            coming: Some(coming),
            game_file,
            prog_scratch,
            recording,
            net_buf,
            radar_refused: None,
            radar_lent,
            wallpaper,
            layers_of,
            coloured,
            banded,
            band_pool,
            band_rounds,
            gave_way,
            loop_said: None,
            sky_logged,
            sky_log_gap,
            sky_log_pace,
            no_band_room,
            pages_lent,
            page_job,
            list_room_seen,
            list_rounds,
            filling,
            gclock,
            compare_frame,
            compose_seen,
            compose_renders: (0, 0, 0, 0, 0),
            compose_cpu: (0, 0, 0),
            frame_prepared: false,
            rows_ahead: 0,
            rows_cold: false,
            ring_fill: (0, 0, [0; 5]),
            list_at: (None, 0),
            list_moved: false,
            slides_seen: 0,
            slide_why: None,
            levels_at: 0,
            copy_seen: (0, 0, 0, 0, 0),
            replay_stroke: (0, 0, (0, 0)),
            want_seen: false,
            costs_said: 0,
            jobs_seen: [(0, 0); 96],
            jobs_seen_n: 0,
            mark_t: 0,
            mark_ticks: rt::ticks(),
            glide: rp_today::logpace::Glide::default(),
            mark_worst: (0, 0),
            late: [(0, 0, 0, 0); 5],
            late_n: 0,
            jobs_seen_last: 0,
            check_seen,
            moved_ms: 0,
            check_healed: 0,
            checks,
            check_tiles,
            check_wrong,
            check_held: 0,
            check_lines,
            keeper,
            def_load,
            def_index,
            def_failed,
            def_on_card: false,
            relay_got,
            tail,
            relay_failed,
            chosen,
            snap_tried,
            snap_key,
            snap_len,
            snap_step,
            look_key,
            pack_shown,
            cf,
            card_tried,
            ahead_at: 0,
            sound_step,
            radio_light,
            org,
            org_unkept: (!PARITY_WALK).then_some(rp_today::organiser::Unkept::NEW),
            org_load,
            org_saved,
            org_stall_logged,
            org_card,
            wall_id,
            swap_place,
            sys,
            rc,
            ring3d,
            warm,
            face_card,
            graph_key,
            chart_key,
            page_light,
            last_light,
            backlight,
            backlight_on,
            standby_slow,
            turbo_was,
            drawn_light,
            shown_tab,
            planes_lost,
            revealing,
            reveal_t0,
            reveal_c0,
            reveal_started,
            reveal_gaps,
            reveal_n,
            reveal_last,
            reveal_done,
            reveal_staged,
            reveal_split,
            reveal_eng,
            reveal_cpu,
            opens,
            movements_quiet,
            repaints,
            roll: rp_today::roll::Roll::EMPTY,
            own: rp_today::own::Own::EMPTY,
            slow_alike,
            slow_alike_worst,
            slow_last,
            screen_logged,
            trace,
            trace_n,
            trace_on,
            trace_tail,
            trace_end,
            last_line,
            trace_due,
            bar_next,
            bar_last,
            bar_logged,
            meant,
            retire,
            back_from_kept,
            flight: None,
            away_quiet_since,
            ahead_for,
            no_room,
            dials_due: dials.is_some(),
            own_due: true,
            splash,
            globe,
            stopping: None,
            pages_check,
            input_ms,
            switches: switches::Switches::default(),
            audio_found,
            spare_cpld,
            song_info,
            usb,
            keys_irq,
            key_events,
            gauge,
            heat,
            rate_was,
            batt_odd,
            fuel,
            net,
            link_down_since,
            link_configured,
            link_said_down,
            recorded,
            irq_seen,
            last_ticks,
            sub_ms,
            auto_game,
            auto_back_ms,
            auto_app,
            kept_moving_ms,
            clock_ms,
            minute_shown,
            pc_time,
            clock_owed,
            clock_rate,
            clock_mark,
            clock_anchored,
            latency,
            settle,
            pen_edge,
            key_edge,
            key_at: None,
            standby_was: false,
            gamma: None,
            picture_on: 0,
            queueing,
            to_flip,
            period,
            burst_engine,
            burst_period,
            burst,
            burst_ticks,
            want_ticks,
            burst_idle,
            depth_seen: 0,
            forecast_owed: None,
            forecast_run: (None, 0, 0),
            burst_cost,
            burst_pen: false,
            burst_kind,
            drag: rp_today::logpace::Drag::default(),
            drag_moves: 0,
            dips: (0, 0, 0),
            burst_down,
            burst_moves,
            burst_held,
            burst_jobs,
            backdrop_shown,
            map_up,
            burst_bg_px,
            burst_rows,
            burst_reused,
            burst_parts,
            burst_list,
            burst_spent,
            frames,
            pics_missed,
            commits_busy,
            cpu_missed_seen,
            missed_said,
            missed_lines,
            overflow_logged,
            draw_us_worst,
            app_open,
            open_planes,
            closing,
            draw_worst_at,
            last_frame_us,
            landed_ticks,
            phantom,
            found_by_irq,
            found_by_poll,
            trail,
            window_lit,
            window_pic,
            window_key,
            ahead_us,
            ahead_passes,
            ahead_ok,
            windowless,
            windowless_n,
            no_window_seen,
            radio_us,
            page_ahead_us,
            look_seen,
            look_wrong,
            look_unknown,
            look_last,
            queue_worst,
            wait_worst,
            engine_worst,
            rebuilds,
            replay_until,
            replay_last,
            z_touch,
            z_filter,
            z_shell,
            z_compositor,
        };
        use rp_today::units::Unit;
        loop {
            rt::check_in();
            // An app that faulted since the last pass: closed, and logged
            // with where (R694).
            if let Some(title) = shell.app_fault() {
                let (kind, pc) = rt::guarded_fault();
                let _ = rp_logln!(
                    RunLog,
                    "app fault: {title} took a {} at {pc:#010x}{}; closed, the OS goes on",
                    kind.name(),
                    InProgram(pc)
                );
                pending.get_or_insert(rt::ticks());
            }
            let t = rt::ticks();
            ls.sub_ms += t.wrapping_sub(ls.last_ticks);
            ls.last_ticks = t;
            now_ms += u64::from(ls.sub_ms / TICKS_MS);
            ls.sub_ms %= TICKS_MS;
            // K1: the headset stream's clock, the loop's, for the sound
            // thread to read forward while the loop is away
            MUSIC_CLOCK.with(|c| *c = (now_ms as u32, t.wrapping_sub(ls.sub_ms)));
            // R796: a pass at least every 60 s, or the run stops where it
            // waits and comes back with its log (a hang had kept the
            // X51v's run on the card until the reset)
            rt::loop_pass(60_000);
            trace_mark(&mut ls, 0);

            // A frame the engine finished goes on the screen; the latency
            // counts to then (the flip), not to the end of queueing. First
            // thing after waking (R115): a flip waiting for the blanking is
            // due now, before this pass's pen sample (~2 ms) could carry the
            // scan past it (today-0013: touch to flush +4.3 ms median with
            // the poll after the sample).
            // (V17: the engine's line taken and armed again before the look,
            // so an end after it wakes the next sleep)
            if let Some(l) = gpu_irq.as_mut()
                && l.take()
            {
                l.done();
                GPU_WAKES.with(|n| *n = n.wrapping_add(1));
            }
            let step = gfx.poll(&mut ls.gclock);
            if tear::TEAR {
                tear::pass(gfx, now_ms);
            }
            trace_mark(&mut ls, 1);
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
            look_check_pass(
                pc,
                &mut *shell,
                &mut *gfx,
                &mut ls.look_wrong,
                now_ms,
                &mut ls.look_seen,
                &mut ls.look_unknown,
                &mut ls.look_last,
            );
            // R914's run: the light look held in memory, never saved (the
            // Settings screen is the only saver; the relay's answer ~15 s
            // in would put the saved look back)
            if checks::HOLD_LIGHT && shell.appearance() != rp_weather::settings::Appearance::Light {
                shell.set_appearance(rp_weather::settings::Appearance::Light);
            }
            checks::word_probe(pc, &*shell, &mut *gfx, now_ms);
            checks::foot_probe(pc, &*shell, &mut *gfx, now_ms);
            let nw = gfx.starts().flips_no_window;
            if nw != ls.no_window_seen {
                ls.no_window_seen = nw;
                if ls.windowless_n < ls.windowless.len() {
                    let line = gfx.starts().last_no_window_line.unwrap_or(0);
                    let band = gfx.copy_times();
                    let drawn = gfx.two_d().drawn();
                    let mut rects = [(0u16, 0u16, 0u32); 3];
                    for (o, r) in rects.iter_mut().zip(drawn) {
                        *o = (r.y, r.h, u32::from(r.w) * u32::from(r.h));
                    }
                    ls.windowless[ls.windowless_n] = (line, rects, drawn.len(), band);
                    ls.windowless_n += 1;
                }
            }
            // A step of the lyrics' roll, landed: no input asked for it, so
            // it is timed here and not with the answers below (R1064).
            if flip_due.is_none() {
                let us = gfx.two_d().last.engine_us;
                ls.roll.landed(ls.last_frame_us.saturating_add(us));
            }
            if flip_due.is_none()
                && let Some(at) = showing.take()
            {
                ls.trail.answered(now_ms as u32);
                let total = rt::ticks().wrapping_sub(at) / 13 * 4;
                ls.latency.add(total);
                let s = gfx.two_d().last;
                // A slow answer, taken apart (2026-10-14: one of 57 took
                // 101 ms on the device, every part's worst far less).
                // Not in the replay: a line mid-run is a card write in the loop (C59).
                if total > SLOW_ANSWER_US && (!REPLAY || LOOK_CHECK) {
                    let _ = rp_logln!(
                        RunLog,
                        "slow answer at {} ms: {total} us; its frame's CPU {} us, wait {} us, engine {} us; {} glyph atlases begun, {} glyphs and {} pictures uploaded; the engine's pixels {} copied, {} blended, {} text, {} converted, in {} blits; since the last answer the loop gave Bluetooth {} us (one pass at most {}) and Wi-Fi {} us (at most {}), and the pages made ahead {} us (one pass at most {})",
                        now_ms,
                        ls.last_frame_us,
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
                        ls.radio_us.0,
                        ls.radio_us.2,
                        ls.radio_us.1,
                        ls.radio_us.3,
                        ls.page_ahead_us.0,
                        ls.page_ahead_us.1
                    );
                }
                ls.radio_us = (0, 0, 0, 0);
                ls.page_ahead_us = (0, 0);
                ls.engine_worst = ls.engine_worst.max(s.engine_us);
                ls.to_flip.add(s.engine_us);
                if ls.burst.is_some() {
                    ls.burst_engine.add(s.engine_us);
                }
            }

            // A press nothing answered within half a second, the loop still
            // running: one line naming it and the inputs before it
            // (2026-11-14 left no line). Not in the replay: a line mid-run
            // is a card write (C59).
            if !REPLAY
                && let Some(e) = ls.trail.ignored(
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
                let _ = ls.trail.write_last(&mut w);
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
            if let Some((utc, off)) = ls.pc_time.take().filter(|_| !PARITY_WALK) {
                let want = (utc + i64::from(off) * 60) * 1000 - now_ms as i64;
                let off_by = want - ls.clock_ms;
                if !ls.clock_anchored || off_by.abs() >= 2_000 || ls.clock_rate.due(utc) {
                    ls.clock_anchored = true;
                    let count = rp_hal_pxa27x::rtc::seconds();
                    ls.clock_rate.meet(count, utc);
                    ls.clock_owed = Some(ls.clock_rate.keep(&clock::dock_anchor(utc, off, count)));
                    ls.clock_mark = Some((count, (utc + i64::from(off) * 60) * 1_000));
                    // Two of these a day apart are the crystal's drift
                    // (docs/drivers/rtc.toml).
                    let _ = rp_logln!(
                        RunLog,
                        "clock: count {count} at the PC's {utc} s, trim 0x{:08x}, its crystal's own error {:?} parts in a million",
                        rp_hal_pxa27x::rtc::trim(),
                        ls.clock_rate.ppm()
                    );
                }
                if off_by.abs() >= 2_000 {
                    ls.clock_ms = want;
                    ls.minute_shown = -1;
                    shell.set_utc_offset(off);
                    shell.set_clock_utc(utc - (now_ms / 1000) as i64);
                    crate::ostls::utc(utc - (now_ms / 1000) as i64);
                    if off_by.abs() >= 60_000 {
                        let _ = rp_logln!(
                            RunLog,
                            "clock: the PC's time over the dock link at {now_ms} ms: ours was {} s off",
                            -off_by / 1000
                        );
                    }
                }
            }
            let minute = (ls.clock_ms + now_ms as i64).div_euclid(60_000);
            if minute != ls.minute_shown {
                ls.minute_shown = minute;
                // The running clock's crystal held to the counter's, whose
                // own error is known (R1310); shown from the next minute.
                if let Some(off) = ls.clock_mark.and_then(|m| {
                    ls.clock_rate.off_by(
                        m,
                        rp_hal_pxa27x::rtc::seconds(),
                        ls.clock_ms + now_ms as i64,
                    )
                }) {
                    ls.clock_ms += off;
                    let _ = rp_logln!(RunLog, "clock: put right by {off} ms, by its counter");
                }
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
                ls.pages_check = true;
            }
            // Movement by itself (an entrance, a fling, a rebound) marks
            // what changed; it is drawn below, not counted as an answer.
            // What a program or desktop asked on its clock's step (a change
            // for the card, a place to open) is acted on with the buttons'
            // below, never dropped.
            let tick_t = rt::ticks();
            let stepped = shell.tick(now_ms as u32);
            ls.roll.ticked(rt::ticks().wrapping_sub(tick_t));
            let tick_act = match stepped {
                a @ (Action::OpenProgram(_)
                | Action::Changed(_)
                | Action::Game(_)
                | Action::OldGame(_)
                | Action::Recorder(_)) => a,
                _ => Action::Nothing,
            };

            // Buttons, as Windows Mobile programs see them.
            // The pen's thread looked at them through the last pass and
            // its sleep, this looks now; each change comes with its own
            // time, so a tap inside a long pass is late, never lost
            // (rp_today::keytrack).
            let key_event = ls.keys_irq.take();
            pen::look_at_keys(false);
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
            let no_keys = switches::switches_pass(
                &mut ls.switches,
                now_ms,
                pen::keys_now().0,
                &gpio,
                &mut audio,
                &mut ls.spare_cpld,
                &mut *shell,
                &mut media,
                &mut key_redraw,
            );
            if let Some(said) = switches::cf_watch(&mut ls, now_ms, &mut audio, &*shell, false) {
                shell.cards_moved();
                shell.tell(said);
                key_redraw = true;
            }
            if ls.switches.sd_came() {
                // a kept map half written: its place was free space
                kept.step = MapStep::Idle;
                let said = switches::sd_back(&mut ls, card, &mut *shell, now_ms);
                // its lists read again: another card, or a PC's new files
                ask_cache.written(true);
                shell.tell(said);
                key_redraw = true;
            }
            if let Some((Card::Sd(c), _)) = card.as_mut() {
                c.set_read_only(if visiting() {
                    ls.switches.locked()
                } else {
                    ls.switches.no_writes()
                });
            }
            let pressed = loop {
                // a change that asked for something is acted on before the
                // next is read
                let acting = back || media.is_some() || key_act != Action::Nothing;
                let (held, waiting, _) = pen::keys_now();
                let held = if no_keys {
                    rp_drv_pxa_keypad::Pressed::NONE
                } else {
                    held
                };
                if acting && waiting > 0 {
                    break held;
                }
                let (scan, at_ms, last) = match pen::next_key() {
                    Some(c) => {
                        if wakes::ON && c.scan.held != rp_drv_pxa_keypad::Pressed::NONE {
                            wakes::button(c.at, key_event);
                        }
                        let age = rt::ticks().wrapping_sub(c.at);
                        if c.scan.held != rp_drv_pxa_keypad::Pressed::NONE {
                            ls.key_edge.add(age / 13 * 4);
                            ls.key_at = Some(c.at);
                        }
                        (
                            c.scan,
                            now_ms.saturating_sub(u64::from(age / TICKS_MS)),
                            false,
                        )
                    }
                    // none left: what is held now, for repeats and holds
                    None => (
                        rp_drv_pxa_keypad::Scan {
                            held,
                            activity: false,
                        },
                        now_ms,
                        true,
                    ),
                };
                let scan = if no_keys {
                    rp_drv_pxa_keypad::Scan::default()
                } else {
                    scan
                };
                keys_pass(
                    &mut ls,
                    at_ms,
                    &scan,
                    &mut *shell,
                    music_on,
                    &mut media,
                    &mut back,
                    &mut key_act,
                    &mut key_redraw,
                );
                if last {
                    break held;
                }
            };
            if PARITY_WALK && let Some(k) = walk_key.take() {
                key_act = shell.input(Input::Key(k));
                key_redraw = true;
            }
            trace_mark(&mut ls, 20);
            if key_event {
                ls.keys_irq.done();
            }
            if music_on {
                played_pass(&mut *shell);
            }
            // R865: Music closed by its X ends its music too
            if shell.take_stop_music() {
                media = Some(b"stop");
            }
            if let Some(w) = media {
                sound::with(|p| sound::bt(|bt| music_button(w, p.music, card, bt, now_ms as u32)));
            }
            // The headset's own buttons: the same words to the player.
            if let Some(w) =
                sound::with(|p| sound::bt(|bt| headset_word(bt, p.music, now_ms as u32)))
            {
                sound::with(|p| sound::bt(|bt| music_button(w, p.music, card, bt, now_ms as u32)));
            }
            let _ = turn::turn(Unit::Bluetooth, now_ms, || {
                bt_input_pass(
                    &mut audio,
                    &mut ls.spare_cpld,
                    &mut *shell,
                    &gpio,
                    &mut *card,
                    now_ms,
                    &mut ls.radio_us,
                    &mut ls.input_ms,
                    &mut back,
                    &mut key_act,
                    &mut key_redraw,
                    &mut *gfx,
                    &mut *ls.trail,
                )
            });
            if USB_HOST {
                let _ = turn::turn(Unit::Usb, now_ms, || {
                    usb_host_pass(
                        &mut ls.usb,
                        &mut *shell,
                        now_ms,
                        &mut ls.input_ms,
                        &mut back,
                        &mut key_act,
                        &mut key_redraw,
                        &mut *gfx,
                    )
                });
            }
            let asked = turn::turn(Unit::Battery, now_ms, || {
                battery_pass(
                    &mut audio,
                    &mut ls.spare_cpld,
                    &mut ls.gauge,
                    now_ms,
                    &mut ls.batt_odd,
                    &mut ls.fuel,
                    &mut ls.heat,
                    &gpio,
                    &mut ls.rate_was,
                    ls.backlight_on,
                    &mut *shell,
                )
            });
            if let Some(d) = asked
                && d != rp_drv_battmeter::last::Do::default()
            {
                runout::act(d, &mut *ls.recording, card, shell, now_ms);
            }
            trace_mark(&mut ls, 21);
            if power::logged() {
                draw::rest_line(&ls);
            }
            let _ = turn::turn(Unit::Wifi, now_ms, || {
                crate::oswifi::with(|wifi| {
                    wifi_loop_pass(
                        wifi,
                        &mut audio,
                        &mut ls.spare_cpld,
                        &mut *shell,
                        &gpio,
                        &mut *card,
                        now_ms,
                        &mut key_redraw,
                        &mut ls.radio_us,
                    )
                })
            });
            if usblink::ON {
                usblink::pass(&mut ls, card, now_ms);
            }
            if grouptest::ON {
                grouptest::pass(&gpio, &mut audio, &mut ls.spare_cpld, &mut *shell, now_ms);
                crate::oswifi::with(|w| grouptest::air(w.as_deref_mut(), now_ms));
                grouptest::engines(&mut *gfx, &mut ls.gclock, &mut *shell, cpu.scratch());
            }
            align::pass(&mut cal, &*shell, filter.down(), &mut *card, now_ms);
            trace_mark(&mut ls, 22);
            if WALL_TEST && now_ms > 5000 {
                back = true;
            }
            if soundcost::ON && soundcost::pass(card, &mut ls.card_tried, now_ms as u32) {
                back = true;
            }
            if SOUND_TEST {
                sound_test(
                    &mut ls.sound_step,
                    now_ms as u32,
                    card,
                    &mut ls.card_tried,
                    &mut back,
                    ls.coming.as_deref_mut(),
                );
            }
            // the decoders' program loaded before the music reads a byte,
            // let go after a minute of none (os-slim F5)
            let playing = sound::with(|p| p.music.as_ref().is_some_and(|m| m.song.is_some()));
            decode::serve(&mut *shell, &mut ls, &mut *card, playing, now_ms as u32);
            // TLS's program held while a station's connection is asked for
            // (os-slim F6)
            held::TLS.serve(
                &mut *shell,
                &mut ls,
                &mut *card,
                crate::ostls::busy(),
                now_ms as u32,
            );
            film::sound_pass(now_ms as u32);
            trace_mark(&mut ls, 23);
            let _ = turn::turn(Unit::Music, now_ms, || {
                music_loop_pass(
                    now_ms,
                    &mut *shell,
                    &mut audio,
                    &mut *card,
                    &mut ls.card_tried,
                )
            });
            trace_mark(&mut ls, 24);
            // Today's Wireless card (R665): the radios as they are now.
            let cpld = match audio.as_mut() {
                Some(a) => a.board_mut().cpld.as_mut(),
                None => ls.spare_cpld.as_mut(),
            };
            if sound::bt(|bt| {
                crate::oswifi::with(|w| {
                    radios_pass(
                        shell,
                        w.as_deref(),
                        bt.as_deref(),
                        cpld,
                        &mut ls.radio_light,
                        now_ms,
                    )
                })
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
            // when this pass's sample was taken: the pen's thread's own time
            // (R1151: the landing was stamped as the loop read it, so
            // "landing to the filter's verdict" said 0 us since R779 M4a)
            let mut taken_at = read_at;
            let (traced, raw) = if REPLAY {
                // (the real pen's samples go, as a pass outside a replay takes
                // them: left in the queue they kept every nap at 1 ms,
                // 44,659 of 44,725 in today-0141)
                while pen::next().is_some() {}
                // A touch's samples one a pass, as the pen gives them; a
                // pause before the next touch, the pen up.
                let step = match replay.peek() {
                    Some(_) if now_ms < REPLAY_HOLD_MS => None,
                    Some(st) if st.wait_ms > 0 && !replay_touching => {
                        let until = *ls
                            .replay_until
                            .get_or_insert(now_ms + u64::from(st.wait_ms));
                        if now_ms >= until {
                            ls.replay_until = None;
                            replay.next()
                        } else {
                            None
                        }
                    }
                    // K9 (os-0037): a touch's samples at the pen thread's
                    // pace (one each PEN_DOWN_SLEEP_MS, M4a), not one per
                    // pass of a loop slept 5 ms between passes: that put
                    // the finger's frames two samples apart (22 ms, 44.6
                    // fps) on a path the device doesn't take
                    Some(_)
                        if REPLAY_REALTIME
                            && replay_touching
                            && ls.replay_last.is_some_and(|l| {
                                read_at.wrapping_sub(l) < PEN_DOWN_SLEEP_MS * TICKS_MS
                            }) =>
                    {
                        None
                    }
                    Some(_) => replay.next(),
                    None => None,
                };
                // (a key: this pass has no pen, the next one presses it)
                let step = if PARITY_WALK && let Some(vk) = step.and_then(|s| s.key()) {
                    walk_key = key_of(vk);
                    None
                } else {
                    step
                };
                match step {
                    Some(st) => {
                        // The real sample's work, its values not used.
                        let _ = ls.z_touch.run(pen::work);
                        if replay_touching && let Some(last) = ls.replay_last {
                            ls.period.add(read_at.wrapping_sub(last) / 13 * 4);
                        }
                        ls.replay_last = Some(read_at);
                        // K9: a long stroke said as it ends (its samples,
                        // its time, the screen it ended on): os-0037-paging-
                        // 32 to -34's Calendar strokes left no frames counted
                        if REPLAY_REALTIME {
                            match st.sample {
                                Some(s) => {
                                    if ls.replay_stroke.0 == 0 {
                                        ls.replay_stroke = (0, now_ms, (s.x, s.y));
                                    }
                                    ls.replay_stroke.0 += 1;
                                }
                                None if ls.replay_stroke.0 >= 40 => {
                                    let _ = rp_logln!(
                                        RunLog,
                                        "replay: a stroke of {} samples from raw {:?} in {} ms, ended at {now_ms} ms on {:?} (opening {})",
                                        ls.replay_stroke.0,
                                        ls.replay_stroke.2,
                                        now_ms - ls.replay_stroke.1,
                                        shell.screen(),
                                        shell.opening_app()
                                    );
                                    if shell.screen() == rp_shell::Screen::Program {
                                        trace_print(&ls);
                                    }
                                    ls.replay_stroke.0 = 0;
                                }
                                None => ls.replay_stroke.0 = 0,
                            }
                        }
                        replay_touching = st.sample.is_some();
                        let raw = st.sample.map(|s| rp_drv_tsc2046::RawTouch {
                            x: s.x,
                            y: s.y,
                            z1: s.z1,
                            z2: 0,
                        });
                        (None, raw)
                    }
                    // A touch's next sample not due yet: no sample this
                    // pass, not a lift (as the pen thread's none waiting).
                    // Fed as a lift, os-0037-paging-5 and -6 chopped each
                    // 84 ms tap into presses the filter dropped: their
                    // first taps never opened Weather.
                    None if replay_touching => {
                        pen_fed = false;
                        (None, None)
                    }
                    None => (None, None),
                }
            } else if pen::on() {
                // R779 M4a: the thread's samples, one a pass, each with its
                // own time; none waiting is no sample (not a lift)
                match pen::next() {
                    Some((s, at)) => {
                        pen_age_ms = u64::from(rt::ticks().wrapping_sub(at) / TICKS_MS);
                        taken_at = at;
                        (s, s.map(|(r, _)| r))
                    }
                    None => {
                        pen_fed = false;
                        (None, None)
                    }
                }
            } else {
                let traced = if pen_event || filter.down() || pen::line_down() {
                    ls.z_touch.run(|| pen::sample())
                } else {
                    None
                };
                (traced, traced.map(|(s, _)| s))
            };
            // hold on, or the device off: a touch goes nowhere (one under
            // way ends here)
            let (traced, raw) = if ls.switches.no_touch(&shell) {
                (None, None)
            } else {
                (traced, raw)
            };
            let sampled_at = rt::ticks();
            if raw.is_some() && !filter.down() {
                ls.landed_ticks = Some(taken_at);
            }
            ls.irq_seen |= pen_event;
            // Whether a touch was in progress before this sample: its end
            // is recorded even when nothing was reported.
            let was_down = filter.down();
            let ev = if pen_fed {
                ls.z_filter.run(|| {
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
                if ls.irq_seen {
                    ls.found_by_irq += 1;
                } else {
                    ls.found_by_poll += 1;
                }
            }
            if raw.is_none() {
                ls.irq_seen = false;
            }
            // The pen down this pass: the filter's, or a replayed touch's
            // (R777: the motion replay's drags read as pen up, so card
            // reads, face work and slices ran under them, and their frames
            // were graded against 30 fps instead of a finger's 60). Every
            // gate on the pen below reads this one.
            let pen_down = filter.down() || REPLAY_REALTIME && replay_touching;
            let map = |x: u16, y: u16| cal.to_screen(x, y, (W as u16, H as u16));
            pen_record(&raw, ev, was_down, &mut ls.recorded, now_ms, &traced);
            pen::handed(ev, now_ms.saturating_sub(pen_age_ms) as u32, map);
            pen::dragging(filter.dragging());
            // The align screen takes stable raw samples; everything else,
            // points.
            let screen = shell.screen().name();
            match ev {
                Pen::Down(rx, ry) if !shell.wants_raw() => {
                    let (x, y) = map(rx, ry);
                    ls.trail
                        .push(now_ms as u32, rp_today::trail::What::Down(x, y), screen);
                }
                Pen::Up(rx, ry) if !shell.wants_raw() => {
                    let (x, y) = map(rx, ry);
                    ls.trail
                        .push(now_ms as u32, rp_today::trail::What::Up(x, y), screen);
                }
                _ => {}
            }
            if !matches!(ev, Pen::Nothing) {
                // (the pen's own time: a pass that drew before it took the
                // sample is part of the wait, R1049)
                ls.input_ms = now_ms.saturating_sub(pen_age_ms);
                shell.pen_at(ls.input_ms as u32);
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
                        ls.burst_moves += 1;
                        shell.input(Input::PenMove { x, y })
                    }
                    Pen::Hold(..) | Pen::Nothing => Action::Nothing,
                }
            };
            // R899: the rest of a stroke's waiting samples, this pass. One a
            // pass (R779 M4a) left Notes' ink 100-360 ms behind the pen in
            // today-0180: each pass drew a whole frame (66 ms, 15 fps), the
            // pen's thread gave about 100 samples a second, and the queue
            // grew. Each is filtered and given to the shell as the pass's
            // first was; the screen is drawn once for them all, so it is
            // never more than a frame behind the pen and the stroke keeps
            // every point.
            // (R1049: a move answered with a frame to draw ended it, so
            // under a slow frame a press's small moves went one a pass and
            // its lift waited behind them: a Pause heard 146 ms after it on
            // the X51v, today-0274. Only what the caller must do ends it.)
            let mut act = act;
            if pen::on() && !REPLAY && !shell.wants_raw() && filter.down() && act.takes_more() {
                let mut taken = 0u32;
                while taken < 128 && pen::pending() > 0 {
                    let Some((s, at)) = pen::next() else { break };
                    taken += 1;
                    let age = u64::from(rt::ticks().wrapping_sub(at) / TICKS_MS);
                    let raw2 = s.map(|(r, _)| r);
                    let was = filter.down();
                    let ev2 = filter.sample(
                        raw2.map(|s| Sample {
                            x: s.x,
                            y: s.y,
                            z1: s.z1,
                        }),
                        (now_ms.saturating_sub(age) & 0xFFFF_FFFF) as u32,
                    );
                    pen_record(&raw2, ev2, was, &mut ls.recorded, now_ms, &s);
                    pen::handed(ev2, now_ms.saturating_sub(age) as u32, map);
                    pen::dragging(filter.dragging());
                    if !matches!(ev2, Pen::Nothing) {
                        ls.input_ms = now_ms.saturating_sub(age);
                        shell.pen_at(ls.input_ms as u32);
                    }
                    let a = match ev2 {
                        Pen::Move(rx, ry) => {
                            let (x, y) = map(rx, ry);
                            ls.burst_moves += 1;
                            shell.input(Input::PenMove { x, y })
                        }
                        Pen::Up(rx, ry) => {
                            let (x, y) = map(rx, ry);
                            ls.trail
                                .push(now_ms as u32, rp_today::trail::What::Up(x, y), screen);
                            shell.input(Input::PenUp { x, y })
                        }
                        Pen::Down(rx, ry) => {
                            let (x, y) = map(rx, ry);
                            ls.trail
                                .push(now_ms as u32, rp_today::trail::What::Down(x, y), screen);
                            shell.input(Input::PenDown { x, y })
                        }
                        Pen::Hold(..) | Pen::Nothing => Action::Nothing,
                    };
                    act = act.and(a);
                    // a lift, or something to do: the rest wait
                    if !filter.down() || !act.takes_more() {
                        break;
                    }
                }
            }
            // Latency: the first answer to a touch counts from the touch
            // itself (the landing and the filter included); anything later
            // in the same touch (a hold, a move, the lift) from its sample.
            let since = match ev {
                Pen::Down(..) => ls.landed_ticks.unwrap_or(read_at),
                _ => read_at,
            };
            // The touch's share: from the landing to the filter's verdict.
            if matches!(ev, Pen::Down(..)) {
                ls.settle.add(read_at.wrapping_sub(since) / 13 * 4);
                // from the pen line's own edge (one older than half a
                // second was no landing of this touch's)
                if let Some(e) = rt::line_came(pen::PEN_LINE) {
                    let t = rt::ticks().wrapping_sub(e);
                    if t < 500 * TICKS_MS {
                        ls.pen_edge.add(t / 13 * 4);
                    }
                }
            }
            if matches!(ev, Pen::Up(..)) || raw.is_none() {
                ls.landed_ticks = None;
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
                && let Some(n) = ls.auto_app.take()
            {
                let _ = rp_logln!(RunLog, "auto: opens app {n} at {now_ms} ms");
                // (the group test's own parts end within 20 minutes)
                let stay = if grouptest::ON {
                    25 * 60_000
                } else if option_env!("RP_TODAY_AUTO_FILM").is_some() {
                    // (the cards walked, the film's 30 s and its end)
                    90_000
                } else {
                    20_000
                };
                ls.auto_back_ms = Some(now_ms + stay);
                if let Some(film) = option_env!("RP_TODAY_AUTO_FILM") {
                    files::tap_film(film);
                }
                Action::OpenProgram(n)
            } else if AUTO_REC
                && act == Action::Nothing
                && ls.auto_game
                && ls.recording.asked.is_none()
                && ls.recording.live.is_none()
                && now_ms + 5_000 >= AUTO_GAME_S * 1000
                && now_ms < AUTO_GAME_S * 1000
            {
                Action::Recorder(rp_shell::recorder::RecAct::Start)
            } else if act == Action::Nothing
                && ls.auto_game
                && (now_ms >= AUTO_GAME_S * 1000
                    || AUTO_GAME_LINK.is_some_and(|after| {
                        LINK_BACK.with(|b| b.is_some_and(|b| now_ms >= b + after))
                    }))
            {
                ls.auto_game = false;
                let _ = rp_logln!(RunLog, "auto: the game test starts at {now_ms} ms");
                Action::Game(0)
            } else if act == Action::Nothing
                && (clocksoak::over(now_ms)
                    || ls
                        .auto_back_ms
                        .is_some_and(|t| now_ms >= t || grouptest::too_hot()))
            {
                let _ = rp_logln!(RunLog, "auto: back to the loader");
                Action::BackToLoader
            } else if act == Action::Nothing
                && let Some(n) = ls.net.as_mut()
                && core::mem::take(&mut n.home)
            {
                if shell.dev_exit() {
                    let _ = rp_logln!(RunLog, "pc: RPCMD HOME, back to the loader");
                    Action::BackToLoader
                } else {
                    let _ = rp_logln!(RunLog, "pc: RPCMD HOME refused (not a development image)");
                    act
                }
            } else {
                act
            };
            // true: the pass ends here (a warm program resumed, R779 M5)
            if act_pass(
                &act,
                &mut back,
                &mut cal,
                &mut pending,
                since,
                &mut *gfx,
                &mut ls,
                &mut *shell,
                pc,
                &mut pages,
                now_ms,
                &mut serve_now,
                &mut *card,
                &mut cpu,
                &gpio,
                &mut pen_irq,
                &mut radar_job,
                &mut radar,
                &mut audio,
                &mut *def_file,
            ) {
                continue;
            }
            // R1049: a key pressed for the player acts now, and its sound
            // stops or starts in this same pass
            if player_words_pass(&mut *shell, &mut ls, &mut *card, now_ms) {
                let _ = turn::turn(Unit::Music, now_ms, || {
                    music_loop_pass(
                        now_ms,
                        &mut *shell,
                        &mut audio,
                        &mut *card,
                        &mut ls.card_tried,
                    )
                });
            }

            if crate::osradio::CHECKING && crate::osradio::check_over(now_ms) {
                back = true;
            }
            replay_end(
                &mut replay,
                &mut showing,
                &mut pending,
                &mut *shell,
                &mut *ls.latency,
                &mut *ls.settle,
                &mut *ls.queueing,
                &mut *ls.to_flip,
                &mut *ls.period,
                &mut back,
            );

            if back && LOOK_CHECK {
                let _ = rp_logln!(
                    RunLog,
                    "look check: {} wrong; right: dark on pages 0-3 {:?}, light on pages 0-3 {:?}; {} passes unknown (too few points agreeing)",
                    ls.look_wrong,
                    ls.look_seen[0],
                    ls.look_seen[1],
                    ls.look_unknown
                );
            }
            // A reminder has come up: its chime, once (two rising notes
            // that ring like a small bell, 0.68 s; the loop goes on, R819). Windows Mobile plays a wave file through
            // its mixer; ours makes the notes as they go out, in the
            // speaker's loudest band, no file and no mixer
            // (rp_audio::chime).
            // A headset streaming takes the chime (M6b): the speaker stays
            // quiet, as a phone's does with headphones in.
            let sound_now = shell.take_chime();
            // an alarm with nobody there (a tone tried in Settings comes
            // right after a touch)
            let rang = sound_now.is_some() && now_ms.saturating_sub(ls.input_ms) > 1_000;
            let sound_now = if SOUND_TEST {
                // At the test's level too, a real reminder's as well: an
                // unattended run plays nothing louder (it was the song
                // alone, the chime at 100%).
                sound_now.or_else(test_chime).map(|mut s| {
                    if let Some(v) = player::TEST_VOLUME {
                        s.level = s.level.min(v as u8);
                    }
                    s
                })
            } else {
                sound_now
            };
            let sound_now = sound::bt(|bt| match (sound_now, bt) {
                (Some(sound), Some(b)) if hs_up(b) => {
                    let level = (u32::from(CHIME_AMPLITUDE) * u32::from(sound.level.clamp(1, 100))
                        / 100)
                        .max(1) as u16;
                    let _ = rp_logln!(
                        RunLog,
                        "sound: tone {} at {}% to the headset at {now_ms} ms",
                        sound.tone,
                        sound.level
                    );
                    hs_chime(b, usize::from(sound.tone), level, now_ms as u32);
                    None
                }
                (s, _) => s,
            });
            // The OS's own sound (R860), once: with Today's first picture,
            // as soon as the store has said how loud the user keeps it.
            let own_now =
                ls.own_due && ls.frames > 0 && shell.pim().is_none_or(|s| s.loaded()) && !back;
            if ls.own_due && (own_now || now_ms > OWN_SOUND_BY_MS) {
                ls.own_due = false;
            }
            let own_now = own_now
                && sound_now.is_none()
                && !SOUND_TEST
                && !runout::saving()
                && shell.may_sound_itself();
            // the full voltage first, then the sound (ADR-0031)
            if sound_now.is_some() || own_now {
                lowvolts::up(now_ms);
            }
            if own_now && let Some(a) = audio.as_mut() {
                let _ = player::own_sound(rp_player::tune::START, a, now_ms as u32);
            }
            cursor_event(ls.recording, card, shell.pointer(), now_ms);
            let ringing = turn::turn(Unit::Chime, now_ms, || {
                chime_pass(
                    &sound_now,
                    &mut audio,
                    &mut *ls.recording,
                    &mut *card,
                    shell.on_standby(),
                    now_ms,
                )
            })
            .unwrap_or(false);
            if sound_now.is_some() {
                lowvolts::rings();
            }
            // an alarm is seen, not only heard (Dell's wakes the device)
            if rang && shell.is_off() {
                shell.power_on();
                pending.get_or_insert(rt::ticks());
            }
            switches::light_pass(
                &mut ls.switches,
                now_ms,
                rang,
                ls.input_ms,
                &mut audio,
                &mut ls.spare_cpld,
                &shell,
            );
            trace_mark(&mut ls, 25);
            // The way out (R860): everything the user has saved at once, then
            // Today brought up for the shutdown screen, 0.8 s at most.
            if back && !UNATTENDED && ls.stopping.is_none() {
                save_all(&mut ls, &mut *shell, &mut *card, &mut *gfx, now_ms);
                shell.leaving();
                ls.stopping = Some((now_ms, ls.frames));
            }
            let back = match ls.stopping {
                None => back,
                Some((at, frames0)) => {
                    let late = now_ms.saturating_sub(at) > 800;
                    let shown = ls.frames > frames0 || !shell.needs_frame();
                    let ready = shown && !shell.animating() && !gfx.busy() && !gfx.commit_pending();
                    if ready && !late {
                        sound::with(|p| {
                            if let Some(m) = p.music.as_mut() {
                                m.stop("stopped: the OS is stopping");
                            }
                        });
                        shell.start_bare(true);
                        frame.clear();
                        shell.frame(frame);
                        let sounds = shell.may_sound_itself() && !runout::saving();
                        if sounds {
                            lowvolts::up(now_ms);
                        }
                        // (a logo half made: its room is the globe's again)
                        crate::oslogo::forget();
                        ls.globe.to_logo();
                        splash::out(
                            gfx,
                            &mut ls.gclock,
                            &mut ls.globe,
                            &mut audio,
                            sounds,
                            frame,
                        );
                    }
                    ready || late
                }
            };
            if back {
                film::let_go(&mut ls, &mut *gfx, &mut *card, now_ms as u32);
                if !film::park() {
                    let _ = rp_logln!(RunLog, "films: the thread didn't park on the way back");
                }
            }
            leave_pass(
                back,
                &mut ls,
                &mut *card,
                &mut *gfx,
                now_ms,
                &mut *shell,
                &mut audio,
                &gpio,
                &before,
            );

            // The pictures (option C, docs/design/weather-rule0.md): the
            // default pack's file read from the card a piece a pass while
            // nothing moves and kept packed in RAM; a pick of another pack
            // reads its table from the card; the store keeps what the
            // screens show, each picture decoded at its size from the pack
            // shown, else from the default (a pulled card: no gap, no box).
            // (R1111: a frame wanted under an app with the whole screen isn't
            // drawn until it gives the screen back: nothing moves for it)
            let still = !pen_down
                && !shell.animating()
                && (!shell.needs_frame() || shell.whole())
                && !gfx.busy();
            // The station's dials: ~5 ms a pass while Today is still, all of
            // them at once if another screen comes first.
            if let Some(job) = dials.as_mut() {
                let away = shell.screen() != rp_shell::Screen::Today;
                if (away || (still && ls.frames > 0))
                    && let Some(set) = job.step(if away { usize::MAX } else { 1_024 })
                {
                    shell.set_dials(set);
                    dials = None;
                    ls.dials_due = false;
                }
            }
            let rest = still || (shell.sky_live() && !pen_down && !gfx.busy());
            if ls.org.is_none() && still {
                system::organiser_unkept(&mut ls, &mut *card, &mut *shell, now_ms);
            }
            let _ = turn::turn(Unit::Card, now_ms, || {
                organiser_pass(
                    now_ms,
                    still,
                    rest,
                    &ls.org,
                    &mut *card,
                    &mut *shell,
                    &mut ls.org_load,
                    &mut *ls.org_buf,
                    &mut ls.org_saved,
                    &mut ls.org_stall_logged,
                    &ls.org_card,
                    ls.recording
                        .live
                        .as_ref()
                        .filter(|l| l.staged.is_some())
                        .map(|l| {
                            let n = l.name.iter().position(|&b| b == 0).unwrap_or(l.name.len());
                            &l.name[..n]
                        }),
                )
            });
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
            let card_quiet = shell.carousel_view().is_none()
                && shell.switcher().is_none()
                && ls.net.as_ref().is_none_or(|n| {
                    !n.waiting
                        || (n.hn == 0
                            && n.len.is_none()
                            && n.got == 0
                            && !n.ping
                            && !shell.program_asking())
                        || (n.ping && n.hn == 0)
                });
            let card_free = still && card_quiet;
            // R1109: what Music opens with is read ahead while only the
            // living sky moves too, between two of its pictures (`sky_gap`,
            // below): under rain Today never stands still, and kit 18 read
            // nothing ahead in 22 s of it.
            let ahead_free = card_free
                || (card_quiet
                    && shell.sky_live()
                    && !pen_down
                    && !gfx.busy()
                    && now_ms.wrapping_sub(ls.kept_moving_ms) >= 200);
            // A program just opened has its kept answers before its first
            // frame (R541: a page's icons never pop in again); one not
            // kept is read from the card then, once.
            let mut serve = 16u8;
            // R1111: the films, before their app's questions (it takes the
            // memory those draw into) and before the frame (a page the
            // shell takes back is under it by then)
            film::pass(
                shell, &mut ls, &mut *gfx, pc, &mut pages, &mut *card, card_free, now_ms,
            );
            trace_mark(&mut ls, 9);
            let _ = turn::turn(Unit::Card, now_ms, || {
                card_asks_pass(
                    card_free,
                    ahead_free,
                    // (the full screen's bar goes to its plane as a finger
                    // moves it: no card in that)
                    // (nor in the Radar widget's: what it asks is in RAM)
                    serve_now || shell.whole() || (pen_down && card_quiet && shell.radar_asks()),
                    shell,
                    &mut ls,
                    &mut ask_cache,
                    &mut serve,
                    &mut *card,
                    (radar.as_mut(), &mut kept),
                    now_ms,
                )
            });
            if !pen_down && !shell.animating() && !gfx.busy() {
                let _ = turn::turn(Unit::Card, now_ms, || art_keep_pass(&mut *card, now_ms));
            }
            trace_mark(&mut ls, 26);
            serve_now = false;
            // (a movement over, its last frame long shown: loading takes the
            // loop 100 ms, and Radio's page was still coming in on the X51v)
            if card_free && ls.burst.is_none() {
                held::station_ahead();
            }
            system_pass(
                &mut *shell,
                &mut ls,
                still,
                &mut *card,
                &mut *gfx,
                &mut *maker,
            );
            trace_mark(&mut ls, 27);
            // R1035 (today-0246/0247): a frame redrawn (the radar's loop
            // never stops now, R1009) is not motion under the finger;
            // only a touch, a movement or an opening holds the pack back
            // (it waited 41 s)
            pack_file_pass(
                !pen_down && !shell.animating() && !gfx.busy(),
                &mut ls,
                &mut *shell,
                &mut *card,
                &mut *def_file,
                &mut *maker,
            );
            trace_mark(&mut ls, 28);
            if let Some(at) = ls.relay_got
                && !ls.relay_failed
                && !shell.wants(rp_shell::Ask::Pack)
            {
                shell.want_pack(at as u32);
            }
            let want = shell.icon_pack();
            if want != ls.pack_shown {
                ls.chosen = None;
                // (one part way made from another pack, or another card's)
                ls.tail.forget();
                maker.forget();
                // kept pictures from another pack: never shown for this one
                ls.snap_key = ls.snap_key.filter(|k| k.pack == want);
                if want != 0 {
                    if !ls.card_tried {
                        ls.card_tried = true;
                        *card = take_card();
                    }
                    let t0 = rt::ticks();
                    match card
                        .as_mut()
                        .and_then(|(c, start)| read_index(c, *start, want, ls.stream_buf))
                    {
                        Some(i) => ls.chosen = Some((want, i)),
                        None => shell.icon_pack_failed(),
                    }
                    let _ = rp_logln!(
                        RunLog,
                        "icons: pack {want} {} in {} us",
                        if ls.chosen.is_some() {
                            "chosen: its table read"
                        } else {
                            "not on the card"
                        },
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                }
                ls.pack_shown = ls.chosen.map_or(0, |(n, _)| n);
                ls.pages_check = true;
            }
            // The pictures are kept while the screen is still, and also
            // while only the living sky moves (rain, snow, the sky test):
            // then nothing is ever still on Today, and a picture the screen
            // wants was never made (the user on the X51v, 2026-11-15, run
            // today-0146: the sky test's big picture made only once the user
            // left Today, 40 s later). They are made 8 ms at a time, one
            // between two of the sky's steps; one of a card's pack that has
            // no room to wait in, whole (~80 ms), at most every 400 ms.
            let sky_gap = !still
                && shell.sky_live()
                && !pen_down
                && !gfx.busy()
                && now_ms.wrapping_sub(ls.kept_moving_ms)
                    >= if !ls.tail.whole && (maker.is_part_way() || batch.passes > 0) {
                        25
                    } else {
                        400
                    };
            if sky_gap {
                ls.kept_moving_ms = now_ms;
            }
            // Under the startup screen the kept pictures go in before Today's
            // first frame, not after it: Today is whole as the floor fades
            // (finding 1: half of it came only when the globe had landed).
            let first = ls.splash && ls.frames == 0;
            still_pass(
                still || first,
                sky_gap,
                &mut *shell,
                pics,
                &mut ls,
                &mut *card,
                &mut batch,
                def_file,
                &mut *maker,
            );
            trace_mark(&mut ls, 29);
            if still {
                snap_write(
                    &mut ls.snap_step,
                    card,
                    shell,
                    pics,
                    ls.pack_shown,
                    ls.look_key,
                    ls.snap_file,
                    &mut ls.snap_key,
                    &mut ls.snap_len,
                );
            }

            // What testing showed, by time: each screen and Weather page
            // (the run log read against the eye's answers).
            let seen = (shell.screen(), shell.weather_page().0, shell.icon_pack());
            if seen != ls.screen_logged {
                ls.screen_logged = seen;
                let _ = rp_logln!(
                    RunLog,
                    "screen: {:?}, page {}, icon pack {} at {now_ms} ms",
                    seen.0,
                    seen.1,
                    seen.2
                );
                if seen.0 == rp_shell::Screen::Today {
                    cards_line(shell, pics);
                }
            }

            let _ = turn::turn(Unit::Relay, now_ms, || {
                relay_pass(
                    &mut ls,
                    now_ms,
                    shell,
                    &mut kept,
                    &mut radar,
                    &mut *def_file,
                    &mut *maker,
                    &mut radar_job,
                    &mut *gfx,
                    &mut spans_shown,
                    &mut *card,
                )
            });
            let pc_busy = turn::turn(Unit::Relay, now_ms, || {
                pccards::pass(&mut ls, shell, &mut *card, now_ms)
            });
            trace_mark(&mut ls, 30);
            // The link's state for the open program: up, or down past the
            // grace (no relay yet, the cable out, no USB at all).
            let configured = ls.net.as_ref().is_some_and(|n| n.udc.configured());
            // When the PC first took the port as a device (enumerated it):
            // runs today-0013 and today-0014 showed only "USB serial up"
            // and a first question at 329 s or never, with nothing to say
            // whether Windows never saw the port or no program opened it
            // (R398).
            if configured && !ls.link_configured {
                ls.link_configured = true;
                let _ = rp_logln!(RunLog, "net: the PC configured the port at {now_ms} ms");
            }
            // Up only while the relay is heard (R406), not from the port's
            // DTR alone.
            let link_up = configured
                && ls
                    .net
                    .as_ref()
                    .is_some_and(|n| n.udc.host_open() && n.heard(now_ms));
            if link_up {
                if ls.link_down_since.take().is_some() {
                    let _ = rp_logln!(RunLog, "net: the link to the PC is up at {now_ms} ms");
                    if AUTO_GAME_LINK.is_some()
                        && ls
                            .net
                            .as_ref()
                            .is_some_and(|n| n.udc.layout() == rp_drv_pxa_udc::Layout::Cards)
                    {
                        LINK_BACK.with(|b| *b = b.or(Some(now_ms)));
                    }
                }
                ls.link_said_down = false;
                shell.net_link(true);
            } else if now_ms.wrapping_sub(*ls.link_down_since.get_or_insert(now_ms)) > LINK_GRACE_MS
            {
                if !ls.link_said_down {
                    ls.link_said_down = true;
                    let _ = rp_logln!(
                        RunLog,
                        "net: no relay heard at {now_ms} ms: the link is down"
                    );
                }
                shell.net_link(false);
            }
            // R1040: a cover search with no relay, found by the X51v itself
            crate::oscover::step(shell, now_ms);
            crate::ossong::step(now_ms);
            crate::oslogo::step(now_ms);
            ls.globe.to_logo();
            trace_mark(&mut ls, 31);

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
            // (over an open app the face is new: with anything playing there
            // the clock stays up until a run with the user has shown no gap
            // in the headset's sound)
            let playing = sound::with(|p| {
                p.music
                    .as_ref()
                    .is_some_and(|m| m.song.is_some() && !m.paused)
            });
            let over_song = playing
                && shell.screen() == rp_shell::Screen::Program
                && option_env!("RP_TODAY_SLOW_OVER_APP").is_none();
            let face = shell.on_standby() && !heavy_song && !over_song;
            if shell.on_standby() {
                player::clock_line(shell);
            }
            wakes::play(shell, now_ms);
            clocksoak::step(shell, now_ms);
            lowvolts::play(shell, now_ms);
            // Dell's voltage for that speed too, with nothing playing, no
            // screen recording (it writes the card as things change) and no
            // PC on the port; up again before the turbo (ADR-0031, R659).
            let pc_here = ls.net.as_ref().is_some_and(|n| n.pc_here(now_ms));
            if draws::ON {
                let frame = ls.net.as_mut().map(|n| n.udc.read_reg(draws::FRAME));
                let c = cpld_of(&mut audio, &mut ls.spare_cpld);
                draws::step(shell, &gpio, frame, c, now_ms);
            }
            lowvolts::step(
                draws::volts(
                    (face || draws::lit_low() || lowvolts::lit())
                        && !draws::pc(lowvolts::pc(pc_here), now_ms),
                ) && shell.on_battery()
                    && ls.recording.live.is_none()
                    && !sound::with(|p| {
                        p.bell.is_some()
                            || p.music
                                .as_ref()
                                .is_some_and(|m| m.song.is_some() && !m.paused)
                    }),
                face,
                now_ms,
            );
            if face != ls.standby_slow {
                ls.standby_slow = face;
                if face {
                    ls.turbo_was = rp_hal_pxa27x::clocks::read_clkcfg()
                        & rp_hal_pxa27x::clocks::clkcfg::T
                        != 0;
                    rp_hal_pxa27x::clocks::set_turbo(false);
                } else if ls.turbo_was {
                    rp_hal_pxa27x::clocks::set_turbo(true);
                }
                let _ = rp_logln!(
                    RunLog,
                    "standby: {} at {now_ms} ms",
                    if face { "up" } else { "awake" }
                );
            }
            let waking = ls.standby_was && !shell.on_standby();
            ls.standby_was = shell.on_standby();
            if let Some((b, found)) = ls.backlight.as_mut() {
                let _ = found;
                // the standby screen's level while it is up (R136)
                let level = u32::from(shell.backlight_level());
                // Below the light's own dimmest (Windows Mobile's) the
                // picture darkens instead, through the 2700G's gamma table:
                // 34 words a change (the film's plane has a table of its
                // own), nothing a frame (docs/hw/backlight.md).
                let rp_drv_pxa_pwm::Split {
                    duty: want,
                    picture,
                } = rp_drv_pxa_pwm::split(level * 10);
                let want = darkpanel::light(eightcolors::light(draws::light(want)));
                // (R1489: less light and a picture lifted by as much)
                let share = if lift::ON {
                    let away = !pen_down
                        && !shell.animating()
                        && !film::playing()
                        && !shell.on_standby()
                        && picture == rp_drv_pxa_pwm::PICTURE_FULL;
                    let front = gfx.two_d().front();
                    let mem = gfx.two_d().parts().1;
                    lift::pass(away, still, want, mem, front, now_ms as u32)
                } else {
                    rp_today::lift::FULL
                };
                let want = (want * share + rp_today::lift::FULL / 2) / rp_today::lift::FULL;
                let quiet = lift::moving();
                // (the lift's part of it above the brightness's own)
                let picture_key = picture | (rp_today::lift::FULL - share) << 16;
                if picture_key != ls.picture_on {
                    let regs = &mut gfx.two_d().parts().0.regs;
                    let full = *ls.gamma.get_or_insert_with(|| picture_tables(regs));
                    if lift::ON && share < rp_today::lift::FULL {
                        let up = full.map(|t| rp_today::lift::table(&t, share));
                        set_picture(regs, &up, picture);
                    } else {
                        set_picture(regs, &full, picture);
                    }
                    ls.picture_on = picture_key;
                    if !quiet {
                        let _ = rp_logln!(
                            RunLog,
                            "look: the picture {picture} of {} (brightness {level}%, the light {share} of 256)",
                            rp_drv_pxa_pwm::PICTURE_FULL
                        );
                    }
                }
                // (0 is also "not set yet": at the start, after a game)
                if want != ls.backlight_on || (want == 0 && b.duty().0 != 0) {
                    // The light's driver goes with the light (R659): on
                    // before it, off after it.
                    let mut c = cpld_of(&mut audio, &mut ls.spare_cpld);
                    let driver = |c: &mut Option<&mut rp_audio_x51v::BoardCpld>, lit| {
                        if c.as_mut().is_some_and(|c| c.light_driver(lit)) {
                            let _ = rp_logln!(
                                RunLog,
                                "power: the light's driver {}",
                                if lit { "on" } else { "off" }
                            );
                        }
                    };
                    if want > 0 {
                        driver(&mut c, true);
                    }
                    b.set_on(want);
                    if want == 0 {
                        driver(&mut c, false);
                    }
                    ls.backlight_on = want;
                    if !quiet {
                        let _ = rp_logln!(
                            RunLog,
                            "look: the backlight {want} of {} counts on (brightness {level}%; Windows Mobile's was {found})",
                            rp_drv_pxa_pwm::COUNTS
                        );
                    }
                }
                if grouptest::ON {
                    // (the register read back, not what was asked for)
                    grouptest::light_seen(b.duty().0, picture);
                }
            }
            savings::pass(
                still,
                &mut *shell,
                &mut *card,
                &gpio,
                &mut audio,
                &mut ls.spare_cpld,
                now_ms,
            );
            // The panel's supplies after its light (R1400).
            let panel_due = if darkpanel::ON {
                let dark = ls.backlight_on == 0;
                let c = cpld_of(&mut audio, &mut ls.spare_cpld);
                let idle = !gfx.busy() && !gfx.commit_pending();
                let front = gfx.two_d().front();
                if draws::ON && draws::white(gfx.two_d().parts().1, front, idle) {
                    shell.redraw_all();
                }
                let mut c = c;
                darkpanel::colors(
                    shell,
                    &gpio,
                    c.as_deref_mut(),
                    idle && !shell.needs_frame(),
                    ls.picture_on & 0xFFFF == rp_drv_pxa_pwm::PICTURE_FULL,
                );
                eightcolors::begin(shell.on_battery(), now_ms);
                if eightcolors::ON
                    && eightcolors::step(
                        gfx.two_d().parts().1,
                        front,
                        idle,
                        &gpio,
                        c.as_deref_mut(),
                        now_ms,
                    )
                {
                    shell.redraw_all();
                }
                darkpanel::step(&mut gfx.two_d().parts().0.regs, &gpio, c, dark, now_ms)
                    // (that run's steps are 2 s and more: none slept past)
                    .or(eightcolors::ON.then_some(100))
            } else {
                None
            };
            // From the press to the light back (docs/drivers/clocks.toml
            // `wake`); the picture's own time is the frame's after it.
            if waking
                && let Some(at) = ls.key_at.take()
                && let us = rt::ticks().wrapping_sub(at) / 13 * 4
                && us < 2_000_000
            {
                // older: the pen woke it
                let _ = rp_logln!(
                    RunLog,
                    "standby: the light back {us} us after the button's edge"
                );
            }
            // The wallpaper's frost lit at the look's strength (R542): at
            // start and at every change of look, the engine idle.
            if !ls.wall.lit_for(shell.streaks()) {
                while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
                rp_today::frost_look(gfx.two_d(), ls.wall, shell.streaks());
                shell.wallpaper_changed();
            }
            if shell.light() != ls.last_light {
                ls.last_light = shell.light();
                ls.pages_check = true;
                let _ = rp_logln!(
                    RunLog,
                    "look: {} at {now_ms} ms: the pages and the app's pictures made again ahead",
                    if ls.last_light { "light" } else { "dark" }
                );
            }

            // The map's loading waits for anything that moves, and for a
            // stylus that does (R1198); a press held still is not one.
            let quiet = !shell.animating()
                && !(pen_down
                    && (shell.stroke_moved() || shell.screen() != rp_shell::Screen::Weather));
            radar_memory(
                &mut radar,
                &mut ls,
                &mut kept,
                shell,
                &mut *gfx,
                &mut radar_job,
                false,
                quiet,
                now_ms,
            );
            radar_map_pass(
                &mut *shell,
                &mut kept,
                &mut *card,
                &mut ls.card_tried,
                &mut *ls.map_file,
                radar.as_mut().map(RadarMem::map),
                &mut *ls.map_scratch,
                &mut ls.layers_of,
                &mut ls.coloured,
                pen_down,
                quiet,
                now_ms,
            );
            map_event(&mut ls, &kept, shell, card, now_ms);
            streets_pass(
                radar.as_mut(),
                &mut ls,
                &mut kept,
                shell,
                &mut *card,
                pen_down,
                now_ms,
            );
            // The day page's hours (the map asked for goes first).
            if shell.prog_streets().is_none() {
                crate::osdays::step(
                    shell,
                    &mut *card,
                    &mut *ls.map_scratch,
                    pen_down || !quiet,
                    now_ms,
                );
            }
            crate::oslyrics::step(
                shell,
                &mut *card,
                &mut *ls.map_scratch,
                pen_down || !quiet,
                now_ms,
            );

            // The radar's map under the page while Radar is open, the
            // wallpaper again after (the frame in flight may read it). The
            // real radar once its map is in: the frame shown blended over
            // it. The living sky in the log (2026-11-06): when it starts or
            // stops and why, and while it runs its steps and moves: 5 s
            // apart at first and after any change of pace, doubling to 5
            // min while it holds.
            let sky = shell.sky_report();
            let key = (sky.live, sky.why, sky.test, sky.moving, sky.wmo, sky.cover);
            sky_log(
                &mut ls.sky_logged,
                key,
                &sky,
                now_ms,
                &mut ls.sky_log_gap,
                &mut ls.sky_log_pace,
            );
            trace_mark(&mut ls, 2);
            let real = shell.backdrop().and(shell.radar_real());
            let look = shell.backdrop();
            // a frame built ahead (K9) is the loop's frame until handed in
            if !ls.frame_prepared {
                radar_pass(
                    &real,
                    look,
                    &mut ls,
                    &mut radar,
                    shell,
                    &mut *gfx,
                    &mut spans_shown,
                    &mut radar_job,
                    pc,
                    &mut pages,
                    &mut cpu,
                    frame,
                    &mut *card,
                    pics,
                    &mut kept,
                    quiet,
                    now_ms,
                );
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
            trace_mark(&mut ls, 3);
            let on_radar =
                shell.weather_page().0 >= 3 && matches!(shell.screen(), rp_shell::Screen::Weather);
            if let Some(pc) = pc
                && !on_radar
                && !ls.frame_prepared
                && let Some(v) = shell.page_layer()
            {
                let i = usize::from(v.tab);
                if i < 3 && pages[i].is_none() && ls.pages_lent & 1 << i != 0 {
                    let t0 = rt::ticks();
                    pages[i] = build_page(
                        gfx,
                        pc,
                        shell,
                        &mut cpu,
                        frame,
                        v.tab,
                        &mut RecTap {
                            r: &mut *ls.recording,
                            card: &mut *card,
                            pics,
                            now: now_ms,
                            streaks: ls.window_lit.is_some(),
                        },
                    );
                    ls.page_light[i] = Some(shell.light());
                    if pages[i].is_some() {
                        ls.pages_lent &= !(1 << i);
                    }
                    let _ = rp_logln!(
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
                    || (!on_radar && ls.pages_lent & 1 << i != 0 && shown_want != Some(i))
                    || (refused(i) && shown_want != Some(i))
            });
            let want_refused = shown_want.is_some_and(|w| pages[w].is_none() && refused(w));
            // The layer taken down never waits on the pages (os-0016: a page
            // lost for room held every commit back, the layer's last page
            // stuck over the screens after it); a page put up does.
            if ls.planes_lost && pages.iter().all(Option::is_some) {
                ls.planes_lost = false;
                shell.use_planes(true);
                let _ = rp_logln!(RunLog, "plane path: back on, the three pages held again");
            }
            trace_mark(&mut ls, 4);
            let want_held = shell
                .page_layer()
                .is_some_and(|v| pages[usize::from(v.tab)].is_some());
            let layer_down = ls.shown_tab.is_some() && !want_held;
            // a frame built ahead (K9) is the loop's frame until handed in
            if !ls.frame_prepared && !shell.whole() {
                plane_pass(
                    pc,
                    pages_ready,
                    layer_down,
                    want_refused,
                    &mut *gfx,
                    &mut ls,
                    shell,
                    now_ms,
                    pen_down,
                    &mut pages,
                    &mut cpu,
                    &mut *frame,
                    &mut *card,
                    pics,
                    &mut commit,
                );
            }

            plane_guard(
                now_ms,
                &mut ls.bar_next,
                &mut *gfx,
                &mut *shell,
                &mut ls.bar_last,
                &mut ls.bar_logged,
            );

            trace_pass(
                &mut ls.trace_on,
                &mut *gfx,
                &mut ls.last_line,
                &mut ls.trace_due,
                &mut ls.trace_n,
                now_ms,
                &mut ls.meant,
                &mut *ls.trace,
                ls.revealing,
                &mut ls.trace_end,
                &mut ls.trace_tail,
                ls.opens,
            );
            if let Some(l) = gfx.layer() {
                ls.meant = (l.win.x, l.win.y, l.win.w, l.win.h, l.win.row);
            } else {
                ls.meant = (0, 0, 0, 0, 0);
            }

            if wakes::ON {
                let shown = !shell.needs_frame() && !gfx.busy() && !gfx.commit_pending();
                wakes::clock(shell, ls.input_ms as u32, shown);
            }

            // (8: the pages' pictures and planes; 5: the replay's own
            // check, the carousel)
            trace_mark(&mut ls, 8);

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
            // (each thing that puts it off, said once: R803)
            if LIST_3D
                && REPLAY
                && !shell.on_standby()
                && shell.screen() == rp_shell::Screen::Program
                && gfx
                    .compose_stats()
                    .is_some_and(|st| st.frames != ls.check_seen)
            {
                let now = u8::from(shell.opening_app())
                    | u8::from(gfx.busy()) << 1
                    | u8::from(gfx.commit_pending()) << 2
                    | u8::from(ls.frame_prepared) << 3;
                if now & !ls.check_held != 0 {
                    ls.check_held |= now;
                    let _ = rp_logln!(
                        RunLog,
                        "3d check: put off so far by {:04b} (1 an app opening, 2 the engine, 4 a commit, 8 the next frame built)",
                        ls.check_held
                    );
                }
            }
            // Test builds only, and in a replay in real time (the motion
            // runs) only once nothing moves: each check held the loop 84 ms
            // on the X51v (today-0095: the hitch as each list drag stopped,
            // in the kits too, every third frame), behind a count that
            // always said 0 (the line read a copy never counted up). In a
            // kit too (R840, kit os-0041: scrolling sometimes left
            // square holes in the glass, which no host
            // replay shows): only after half a second with nothing moving
            // and no touch, once a composed frame, so the stall testing
            // showed as each drag stopped (today-0095) can't come back; a
            // tile found wrong is logged and the screen drawn whole.
            let moving = ls.burst.is_some() || pen_down || shell.needs_frame();
            if moving {
                ls.moved_ms = now_ms as u32;
            }
            let quiet = !moving && (now_ms as u32).wrapping_sub(ls.moved_ms) > 500;
            if LIST_3D
                && (if REPLAY { !REPLAY_REALTIME || !moving } else { quiet })
                && !shell.on_standby()
                && shell.screen() == rp_shell::Screen::Program
                && !shell.opening_app()
                && let Some(st) = gfx.compose_stats()
                && st.frames != ls.check_seen
                && !gfx.busy()
                && !gfx.commit_pending()
                // the loop's frame built ahead (K9) is the next frame, not
                // the one on the screen: the reference waits for its turn
                && !ls.frame_prepared
            {
                ls.check_seen = st.frames;
                // every frame a replay leaves on the screen (K9: a drag's
                // last frame, its rows drawn ahead, checked each time)
                let c = gfx.check_compose(frame);
                // why one didn't run (R803), a reason's first few times
                if let Err(why) = c
                    && ls.check_lines < 12
                {
                    ls.check_lines += 1;
                    let _ = rp_logln!(RunLog, "3d check: frame {} not checked: {why}", st.frames);
                }
                if let Ok(c) = c {
                    ls.checks += 1;
                    ls.check_tiles += u32::from(c.tiles);
                    ls.check_wrong += u32::from(c.wrong);
                    // healed: the next frame drawn whole by the 2D path
                    if c.wrong > 0 && !REPLAY {
                        ls.check_healed += u32::from(c.wrong);
                        shell.redraw_all();
                    }
                    if c.wrong > 0 && ls.check_lines < 40 {
                        ls.check_lines += 1;
                        let _ = rp_logln!(
                            RunLog,
                            "3d check: composed frame {}, rows {}-{}: {} of {} tiles unlike the reference; the first at tile {},{} (kind {}, {} of 128 off, {:06x} for {:06x})",
                            st.frames,
                            c.rows.0,
                            c.rows.1,
                            c.wrong,
                            c.tiles,
                            c.named[0].tx,
                            c.named[0].ty,
                            c.named[0].kind,
                            c.named[0].off,
                            c.named[0].screen,
                            c.named[0].want,
                        );
                    }
                }
            }
            // The carousel: a ring page's face taken as it is left (the
            // screen still shows it), the scene opened, set or closed.
            let mut ring_due = false;
            if let Some(r) = ls.ring3d.as_mut() {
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
                if r.light != shell.light() && !r.open && ls.recording.live.is_some() {
                    rec_carousel(
                        &mut *ls.recording,
                        card,
                        r,
                        gfx,
                        true,
                        true,
                        now_ms,
                        ls.map_scratch,
                    );
                }
                r.set_look(gfx, shell.light());
                r.set_glass(&shell.system());
                r.set_air(shell.air_key());
                r.set_order(shell.system().ring);
                // (before the ring lifts, its picture is kept as the press
                // that may lift it begins; `watch` and `step` take it)
                if shell.carousel_view().is_none() {
                    let quiet = !shell.needs_frame() && commit.is_none();
                    r.lift_watch(gfx, shell.may_lift(), quiet, &mut ls.gclock);
                }
                r.watch(gfx, shell.ring_page_shown(), &mut ls.gclock);
                r.cards_watch(gfx, shell, &mut ls.gclock);
                ring_due = r.step(gfx, shell.carousel_view(), &mut ls.gclock);
                let cards = r.cards_step(gfx, shell.switcher(), &mut ls.gclock);
                if cards {
                    shell.switcher_drawn();
                }
                ring_due |= cards;
                let (_, y, _, h) = RING_AREA;
                shell.set_scene_rows((r.open || r.apps.open).then_some((y, y + h)));
                if let (Some(v), Some(pc)) = (shell.flicked(), pc)
                    && commit.is_none()
                    && !ls.frame_prepared
                    && shell.today_kept_shows()
                    // (a recording's replay has no picture from before it)
                    && ls.recording.live.as_ref().is_none_or(|l| l.kept)
                {
                    let t0 = rt::ticks();
                    frame.clear();
                    if let Some(flies) = r.cards_fly(gfx, pc, frame, v, &mut ls.gclock) {
                        let _ = shell.take_flicked();
                        let _ = rp_logln!(
                            RunLog,
                            "switcher: Today fading in at {now_ms} ms, {} at {v} px/s, begun in {} us",
                            if flies {
                                "the card flying off"
                            } else {
                                "the cards still"
                            },
                            rt::ticks().wrapping_sub(t0) / 13 * 4
                        );
                        rec_event(
                            &mut *ls.recording,
                            card,
                            now_ms,
                            rp_capture::event::FADE,
                            &[u8::from(shell.light())],
                        );
                        ls.flight = Some(Flight {
                            last: rt::ticks(),
                            ..Flight::default()
                        });
                    }
                }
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
            // (R823: not while a press in the Start menu over it names
            // another app's and nothing needs drawing: that one is painted,
            // or stays, until the stylus lifts)
            let late = shown.is_some_and(|k| Some(k) != ls.window_key) && !over_app(shell, shown);
            let mut held = false;
            trace_mark(&mut ls, 5);
            window_pass(
                pc,
                &mut ls,
                &mut commit,
                &mut *gfx,
                late,
                &mut *shell,
                shown,
                &mut ahead_refused,
                &mut *ahead,
                &mut held,
            );
            // (an app with the whole screen: nothing of the shell's drawn)
            // (R1197: Today's own frame, only what its kept picture lacks,
            // waits until the card has flown off, 0.3 s at most, unless the
            // stylus is down: a touch is answered at once)
            // (and Today's second while the globe is still to fly over its
            // first: any frame ends the floor's fade, and with it the flight.
            // os-0006: the kept pictures came in between, so the globe never
            // flew and no line said so, finding 1)
            let held = held
                || shell.whole()
                || ls.flight.is_some() && gfx.fading() && !pen_down
                || ls.splash && ls.frames > 0;
            // The screen recorder (R554): the carousel's changes and faces
            // (R576; its notes dropped while none runs), the layer and the
            // 3D area as shown, the time so far, the ring written out while
            // still.
            let still = !shell.animating() && !gfx.busy() && !pen_down;
            rec_due(&mut ls, card, shell, &mut pages, still, now_ms);
            // The next recording's card run looked for while still and none
            // runs (R573): 64 FAT sectors a pass, one read.
            if still
                && !ls.recording.to_card()
                && !ls.recording.ahead.settled()
                && let Some((c, start)) = card.as_mut()
            {
                rp_hal_x51v::cardsink::settle_sd();
                ls.recording.ahead.step(&mut *c, *start, 64, ls.map_scratch);
            }
            if let Some(rr) = ls.ring3d.as_mut() {
                rec_carousel(
                    &mut *ls.recording,
                    card,
                    rr,
                    gfx,
                    still,
                    false,
                    now_ms,
                    ls.map_scratch,
                );
            }
            // (R827: the same, live to LegacySync's page)
            live::live_pass(&mut ls, card, shell, &mut pages, still, now_ms);
            if ls.recording.live.is_some() {
                rec_pass(
                    &mut *ls.recording,
                    card,
                    shell,
                    gfx.layer(),
                    gfx.client_scene_area(),
                    &pages,
                    still,
                    now_ms,
                );
            }
            // (R1111: an app with the whole screen: no frame of the shell's
            // is waited for)
            let whole = shell.whole();
            if whole {
                pending = None;
            }
            if commit.is_some() || (shell.needs_frame() && !whole || ring_due) && !ls.revealing {
                ls.want_ticks.get_or_insert_with(rt::ticks);
            } else {
                ls.want_ticks = None;
            }
            if commit.is_some() || shell.needs_frame() || ring_due || showing.is_some() {
                FRAME_AT.with(|f| *f = rt::ticks());
            }
            // (R777) a wanted frame held this pass, by what
            if commit.is_some() || shell.needs_frame() && !whole || ring_due {
                let k = if ls.revealing && commit.is_none() {
                    Some(3)
                } else if gfx.busy() {
                    let j = usize::from(gfx.job_kind()).min(8);
                    ls.burst_jobs[j] = ls.burst_jobs[j].saturating_add(1);
                    Some(0)
                } else if gfx.aside_held() {
                    Some(1)
                } else if held {
                    Some(2)
                } else {
                    None
                };
                if let Some(k) = k {
                    ls.burst_held[k] = ls.burst_held[k].saturating_add(1);
                }
            }
            trace_mark(&mut ls, 6);
            frame_pass(
                &mut commit,
                shell,
                ring_due,
                &mut ls,
                gfx,
                held,
                pics,
                &mut *frame,
                pc,
                &mut *ahead,
                now_ms,
                pen_down,
                &mut *card,
                &mut pages,
                &mut *burst_cpu,
                &mut cpu,
                &mut pending,
                &mut showing,
            );

            // An answer with nothing left to draw on screen 0 (the layer's
            // alone, or nothing changed) isn't timed: kept, the next frame
            // whenever it came was charged with the wait (the run of
            // 2026-11-01: a slow answer of 9.9 s with no touch between).
            if pending.is_some() && !shell.needs_frame() && !gfx.busy() && !gfx.commit_pending() {
                pending = None;
            }

            trace_mark(&mut ls, 7);
            ls.roll.pass(now_ms as u32, || shell.app_seen());
            burst_log(&mut ls, &*gfx, now_ms, &mut showing, &mut *burst_cpu);

            // The startup screen (R860): Today's first picture is on, under
            // the floor.
            if ls.splash && ls.frames > 0 && !gfx.busy() {
                ls.splash = false;
                if gfx.fading() {
                    // (the sound begins with the globe's flight, if the
                    // store has said how loud; else the pass above has it)
                    if ls.own_due && shell.pim().is_none_or(|s| s.loaded()) {
                        ls.own_due = false;
                        if !SOUND_TEST && !runout::saving() && shell.may_sound_itself() {
                            lowvolts::up(now_ms);
                            if let Some(a) = audio.as_mut() {
                                let _ = player::own_sound(rp_player::tune::START, a, now_ms as u32);
                            }
                        }
                    }
                    splash::into_start(gfx, &mut ls.gclock, &mut ls.globe, &mut audio);
                } else {
                    let _ = rp_logln!(RunLog, "start screen: its floor was gone; no flight");
                }
                ls.globe.lend();
                shell.start_bare(false);
            }
            // The look's fade: its next alpha, in the blanking (woken each
            // millisecond meanwhile, its last 2.2 ms waited on the CPU).
            // An app opening in depth: its fade and dimming, each
            // refresh, between its frames (rp_draw::depth).
            let in_depth = gfx.depth_poll(&mut ls.gclock).is_some();
            ls.open_planes |= in_depth;
            let fading = gfx.fade_poll(&mut ls.gclock).is_some() | in_depth;
            if let Some(fl) = &mut ls.flight {
                let (now, us) = (rt::ticks(), |t: u32| t / 13 * 4);
                if gfx.fade_steps() != fl.steps {
                    let gap = now.wrapping_sub(fl.last);
                    (fl.steps, fl.last) = (gfx.fade_steps(), now);
                    fl.worst = fl.worst.max(gap);
                    // (a refresh is 16.6 ms)
                    fl.late += u32::from(us(gap) > 25_000);
                    // the bars on their way to the switcher's, behind the
                    // step's own copies: on the glass by the next one
                    if gfx.fading() && !ls.frame_prepared {
                        if !gfx.two_d().poll() {
                            fl.bars_held += 1;
                        } else if shell.bars_after(frame, now_ms as u32) {
                            gfx.fade_draw(frame);
                            frame.clear();
                            fl.bars += 1;
                            fl.bars_worst = fl.bars_worst.max(rt::ticks().wrapping_sub(now));
                        }
                    }
                }
                if !gfx.fading() {
                    let _ = rp_logln!(
                        RunLog,
                        "switcher: Today in: {} steps, the longest {} us apart, {} late; the bars {} times, {} us of CPU at most, {} held",
                        fl.steps,
                        us(fl.worst),
                        fl.late,
                        fl.bars,
                        us(fl.bars_worst),
                        fl.bars_held
                    );
                    ls.flight = None;
                }
            }
            if tear::TEAR {
                tear::pass(gfx, now_ms);
                let still = !shell.animating() && !gfx.busy() && !pen_down;
                tear::looks(shell, still, now_ms);
            }
            // Sleep until the next reason to wake. Never a loop without a
            // pause (2026-10-13: sampling back to back while the pen-detect
            // line read "down" hung touch on the device; sampling holds
            // that line low, so it never recovered). While a touch is in
            // progress, or the line says so: every PEN_DOWN_SLEEP_MS (5 ms
            // was the build the user called much better on 2026-10-13, 1 ms
            // much worse with the filter of then). Pressure decides whether
            // a touch is in progress.
            if !filter.down() && raw.is_none() && pen::line_down() {
                ls.phantom = ls.phantom.saturating_add(1);
            }
            // (R659: a ping not answered is looked at with the rest; off the
            // dock, or on one with no relay, one was out for good)
            let net_busy = ls.net.as_ref().is_some_and(|n| {
                if option_env!("RP_TODAY_LOOK_ALWAYS").is_some() {
                    return n.waiting;
                }
                let ms = now_ms.wrapping_sub(n.asked_ms);
                naps::net_quick(n.waiting, n.ping, n.hn > 0, ms)
            }) || pc_busy == Some(true);
            // R753's music mode: a song playing is fed every few ms, as a
            // game's pump feeds its sound (an idle loop slept up to 50 ms).
            let music_on = sound::with(|p| {
                p.music
                    .as_ref()
                    .is_some_and(|m| m.song.is_some() && !m.paused)
            });
            // (R659) a card's song on the speaker's ring, nearly full, and
            // nothing on the screen following it: the loop sleeps as with
            // none. A film's sound the same, its own looks far closer than a
            // song's (R1253: 2,934 of a film's minute's wakes were its
            // sound's). A headset and a station are fed as before, and a
            // program's file waiting is read as before.
            let song_rides = music_on
                && !ls.coming.as_ref().is_some_and(|c| c.wants())
                && player::unfed_ms().is_some_and(|(unfed, film)| {
                    let quiet = rt::ticks().wrapping_sub(FRAME_AT.with(|f| *f)) / TICKS_MS;
                    naps::song_rides(unfed, quiet, shell.music_in_front(), film)
                });
            // (R813) the meters' levels, for the app to draw: fresh for
            // each of its frames (R801)
            if !music_on {
                shell.set_levels(None);
            } else if (now_ms as u32).wrapping_sub(ls.levels_at) >= 16 {
                ls.levels_at = now_ms as u32;
                let m = sound::with(|p| p.music.as_ref().map(|m| m.player.meters()));
                shell.set_levels(
                    m.map(|m| m.iter().rev().fold(0, |v, &b| v << 4 | u32::from(b & 15))),
                );
            }
            // M3b: the stylus held still on what opens a program: nothing
            // on the screen waits for its next sample (the pen's thread
            // takes them meanwhile, M4a), so the loop waits long enough for
            // a piece of the program's file. With a sample always waiting it
            // woke each millisecond and the read, which needs 2 ms, never
            // ran (today-0132: 25-29 waits a press, all too short, 0 bytes
            // read ahead in every opening).
            let reading = pen::on()
                && ls.coming.as_ref().is_some_and(|c| c.wants())
                && shell.press_opens().is_some()
                && !shell.stroke_moved()
                && !shell.needs_frame()
                && !shell.animating()
                && showing.is_none()
                && !fading
                && !gfx.busy()
                && !gfx.commit_pending();
            // (a folder's look takes 25 ms, 60 at most; as long is left)
            const GAMES_STEP_MS: u32 = 40;
            const GAMES_AFTER_MS: u32 = 1_500;
            // (whether this sleep is the seldom look's: nothing plays or runs)
            let mut look = 0;
            let nap: (u32, Who) = if reading {
                (PRESS_READ_WAKE_MS, Who::Finger)
            } else if pen::pending() > 0 {
                // (M4a) samples the thread took while the loop was busy:
                // the next at once
                (1, Who::Finger)
            } else if showing.is_some() || fading || net_busy || radar_job.is_some() {
                // A frame is with the engine or waiting for the blanking:
                // flip it as soon as it's due (V17: the engine's end wakes
                // the loop, so its time told is slept to).
                if gpu_irq.is_some()
                    && flip_due.is_some()
                    && !(fading || net_busy || radar_job.is_some())
                {
                    (2, Who::Frame)
                } else {
                    let who = if showing.is_some() || fading {
                        Who::Frame
                    } else if net_busy {
                        Who::Net
                    } else {
                        Who::Radar
                    };
                    (1, who)
                }
            } else if gfx.busy() || gfx.commit_pending() {
                // The engine's job told its own time (a line to copy
                // behind, a flip's deadline): slept to it (capped below by
                // `flip_due`), not looked at each millisecond. M4
                // (os-0037-sound-7 on the X51v): the 3D area's copy
                // waiting for its line held every pass of a 9 s read at a
                // 1 ms wait (aside 1,641 passes, copy 340, 2D 106), so
                // storage's worker never had 2 ms for a program's piece.
                (if flip_due.is_some() { 16 } else { 1 }, Who::Frame)
            } else if shell.animating() {
                // A fling, a rebound or an entrance: the next frame as soon
                // as the last is on the screen.
                (1, Who::Frame)
            } else if ls.rows_cold && (ls.list_moved || now_ms.wrapping_sub(ls.list_at.1) > 120) {
                // (R813) a still list's rows on their way into the 2700G,
                // a few a pass: ready before a finger comes
                (1, Who::Ahead)
            } else if quiet && kept.step.loading() {
                // (R1198) Radar's map on its way in, a slice a pass
                (1, Who::Ahead)
            } else if music_on && !song_rides {
                // M4 (os-0037-sound-2 on the X51v: a program's file asked
                // during play read 0 bytes, all 1,393 lends that saw it
                // too short a sleep for a piece): a program's read waiting,
                // the loop sleeps long enough for one (the sound thread
                // keeps the song through far longer: M1, a 2 s hold)
                if SOUND_THREAD && ls.coming.as_ref().is_some_and(|c| c.wants()) {
                    (MUSIC_READ_WAKE_MS, Who::Sound)
                } else {
                    // (R1510: a headset's, left to the sound thread)
                    let quiet = rt::ticks().wrapping_sub(FRAME_AT.with(|f| *f)) / TICKS_MS;
                    let still = shell.untouched_ms(now_ms as u32);
                    let front = shell.music_in_front();
                    let sky = shell.sky_due_in(now_ms as u32);
                    let nap = naps::headset_nap(player::hs_carried(), quiet, still, front, sky);
                    (nap.unwrap_or(MUSIC_WAKE_MS), Who::Sound)
                }
            } else if REPLAY && !replay_touching {
                // The pause before the next touch.
                (
                    ls.replay_until
                        .map_or(1, |u| u.saturating_sub(now_ms).clamp(1, 50) as u32),
                    Who::Other,
                )
            } else if filter.down() || pen::line_down() || replay_touching {
                (PEN_DOWN_SLEEP_MS, Who::Finger)
            } else if pen::keys_now().1 > 0 {
                // a button's change still to be read
                (1, Who::Button)
            } else if ls.switches.soon() {
                (10, Who::Other)
            } else if pressed != rp_drv_pxa_keypad::Pressed::NONE {
                (20, Who::Button)
            } else if shell
                .backdrop_ahead()
                .is_some_and(|w| Some(w) != ls.window_key && Some(w) != ahead_refused)
                && ls.window_pic.is_some()
                && shell.sky_due_in(now_ms as u32).is_none_or(|d| d > 22)
            {
                // (R777) an app's backdrop owed ahead of its opening: a
                // slice between the sky's steps (the loop slept to each
                // step, where a frame is always wanted, and the slices
                // never ran: the motion replay's Weather opening painted
                // 130 ms of it in its first frame)
                (1, Who::Ahead)
            } else if (maker.is_part_way() || ls.tail.coming)
                && shell.sky_due_in(now_ms as u32).is_none()
            {
                // A weather picture part way made: its next part.
                (1, Who::Ahead)
            } else if let Some(due) = shell.sky_due_in(now_ms as u32) {
                // The living sky's next step, when it is due.
                (due, Who::Sky)
            } else if shell.notice_runs() {
                // (R1502: one waiting behind the dark clock face had the
                // loop round ten times a second until the wake, all night,
                // and kept the low voltage off: it asked, not the look)
                (100, Who::Other)
            } else {
                // The next minute, but look at the pen line every 50 ms
                // too: a touch must never depend on one interrupt alone
                // (on the device touch went dead after a hold, as if one
                // were missed; the counts in the run log will say).
                // (R659: seldom once nothing has happened for a while)
                let quiet = rt::ticks().wrapping_sub(FRAME_AT.with(|f| *f)) / TICKS_MS;
                // (a song on a nearly full ring needs no more looks than none)
                let busy = music_on && !song_rides
                    || power::radios_want()
                    || ls
                        .net
                        .as_ref()
                        .is_some_and(|n| n.waiting || !soundcost::ON && n.heard(now_ms));
                let most = naps::look_ms(shell.untouched_ms(now_ms as u32), quiet, busy);
                look = most;
                player::SLEPT_LONG.with(|s| *s = music_on && most == naps::LONG_MS);
                let left = (60_000 - (now_ms % 60_000) as u32).clamp(1, most);
                (left, Who::Look)
            };
            if !filter.down() {
                // Re-arm pen-down, then re-check the level: an edge while it
                // was disarmed isn't remembered.
                pen_irq.done();
            }
            // Never past the next check-in: sleeping through the loader's
            // run limit returns us to it (or worse, the watchdog resets).
            let nap = naps::sooner(nap, rt::check_in_every_ms(), Who::Other);
            // (R1146) the desktop's next moment: a stopwatch's second
            let desk_due = shell.desk_due_in(now_ms as u32);
            let nap = match desk_due {
                Some(d) => naps::sooner(nap, d.max(1), Who::Other),
                None => nap,
            };
            // (R1111) a film's next work
            let nap = naps::sooner((nap.0.max(1), nap.1), film::soon(), Who::Film);
            let nap = naps::sooner(nap, lift::soon(now_ms as u32), Who::Other);
            // frames coming in over Wi-Fi
            let nap = naps::sooner(nap, crate::oswifi::soon(), Who::Net);
            // (R805) the radio's set-up is between two commands: its next
            // answer is a few milliseconds away
            let nap = if BT_RISING.with(|r| *r) {
                (1, Who::Bluetooth)
            } else {
                nap
            };
            // (a USB device being set up, or a key held: ADR-0033 R4)
            let nap = if USB_HOST {
                naps::sooner(nap, usb_host_wait(ls.usb.as_deref()), Who::Usb)
            } else {
                nap
            };
            if REPLAY && nap.0 <= 1 {
                let k = [
                    pen::pending() > 0,
                    showing.is_some() || fading,
                    net_busy,
                    radar_job.is_some(),
                    gfx.busy() || gfx.commit_pending(),
                    shell.animating(),
                    ls.rows_cold,
                    !replay_touching && !music_on,
                    shell
                        .backdrop_ahead()
                        .is_some_and(|w| Some(w) != ls.window_key),
                    BT_RISING.with(|r| *r),
                ]
                .iter()
                .position(|&on| on)
                .unwrap_or(10);
                NAPS.with(|n| n[k] = n[k].wrapping_add(1));
            }
            // the Games page's list, while nothing else is wanted: no hand
            // for a while, no song, nothing due before the step is over
            let nap = if matches!(nap.1, Who::Look | Who::Sky)
                && nap.0 >= GAMES_STEP_MS
                && !music_on
                && shell.untouched_ms(now_ms as u32) >= GAMES_AFTER_MS
                && games::quiet_step(card, ls.cf, (ls.net_buf, ls.map_scratch))
            {
                look = 0;
                naps::sooner(nap, GAMES_STEP_MS, Who::Ahead)
            } else {
                nap
            };
            // (a chime's codec coming up: until its next step is due; then
            // its notes, a look every few)
            let (wait_ms, who) = if ringing {
                let step = audio.as_mut().and_then(rp_audio::Audio::step_in);
                naps::sooner(nap, step.map_or(20, |ms| ms.clamp(1, 20)), Who::Sound)
            } else {
                nap
            };
            wakes::asked(who);
            // (a chime, a film's or a check's own wake came sooner: not calm)
            // (nor with a radio on or a song playing, however seldom they let
            // the loop look: the low voltage was only ever proven with none,
            // ADR-0031)
            // (and that measuring build looks as on battery with the PC there:
            // never the low voltage in it)
            let seldom = naps::rests(look, who, desk_due.is_some())
                && !music_on
                && !soundcost::ON
                && power::RADIOS.load(core::sync::atomic::Ordering::Relaxed) == 0;
            if ls.coming.as_ref().is_some_and(|c| c.wants()) {
                // (the wait, and in its upper bits why: pen pending, a
                // frame shown, a fade, the engine, a commit, the network,
                // the radar, a movement)
                let why = u32::from(pen::pending() > 0)
                    | u32::from(showing.is_some()) << 1
                    | u32::from(fading) << 2
                    | u32::from(gfx.busy()) << 3
                    | u32::from(gfx.commit_pending()) << 4
                    | u32::from(net_busy) << 5
                    | u32::from(radar_job.is_some()) << 6
                    | u32::from(shell.animating()) << 7
                    | u32::from(gfx.job_kind()) << 8;
                WAIT_SEEN.with(|w| *w = wait_ms | why << 16);
                let j = usize::from(gfx.job_kind()).min(8);
                WAIT_JOBS.with(|w| w[j] = w[j].wrapping_add(1));
                if wait_ms > 1 {
                    WAIT_JOBS.with(|w| w[9] = w[9].wrapping_add(1));
                }
            }
            let mut wait_ticks = panel_due.map_or(wait_ms, |p| wait_ms.min(p)) * TICKS_MS;
            // On the way out (R860): Today settled is met within a refresh.
            if ls.stopping.is_some() {
                wait_ticks = wait_ticks.min(16 * TICKS_MS);
            }
            // The frame in flight's own time, if sooner (R115: woken at its
            // flip's deadline, not up to a millisecond after).
            if let Some(due) = flip_due.filter(|_| gfx.busy() || gfx.commit_pending()) {
                let until = due.wrapping_sub(ls.gclock.now_us()) as i32;
                wait_ticks = wait_ticks
                    .min((until.max(1) as u32).saturating_mul(13) / 4)
                    .max(1);
            }
            // R779 M3b: a press on what opens a program starts its file's
            // read in the sleeps until the release (the slot free: no
            // program open or held behind Today)
            press_ahead(&shell, ls.coming.as_deref_mut(), now_ms);
            // While a touch is in progress the pen is sampled at its proven
            // rate (PEN_DOWN_SLEEP_MS after the last sample: the filter's
            // thresholds were proven at it, docs/hw/touch.md), however often
            // the display wakes the loop. Commits due sooner are written
            // here without a sample (the first device run of the plane
            // path: samples 2-4 ms apart, strokes broken into short
            // touches, drags up and swipes lost).
            // (the realtime replay as the pen thread feeds the device's
            // loop: woken for its next sample, otherwise by its frames)
            if REPLAY_REALTIME
                && (filter.down() || replay_touching)
                && !reading
                && let Some(last) = ls.replay_last
            {
                let due = last
                    .wrapping_add(PEN_DOWN_SLEEP_MS * TICKS_MS)
                    .wrapping_sub(rt::ticks()) as i32;
                wait_ticks = wait_ticks.min(due.max(1) as u32);
            }
            if !REPLAY && !pen::on() && (filter.down() || pen::line_down()) {
                let pen_at = sampled_at.wrapping_add(PEN_DOWN_SLEEP_MS * TICKS_MS);
                loop {
                    let left = pen_at.wrapping_sub(rt::ticks()) as i32;
                    if left <= 0 {
                        break;
                    }
                    let mut ticks = left as u32;
                    if gfx.busy() || gfx.commit_pending() {
                        if let Step::Wait(t) = gfx.poll(&mut ls.gclock) {
                            let until = t.wrapping_sub(ls.gclock.now_us()) as i32;
                            ticks = ticks.min((until.max(1) as u32).saturating_mul(13) / 4);
                        }
                    }
                    // (R779 M2: the card lent to storage's worker meanwhile,
                    // M3b: with the slot while a press's program is read)
                    let ahead = pack_lend(&mut ls);
                    let back;
                    pen::loop_asleep(true);
                    let from = rt::ticks();
                    power::rests();
                    (card, back) = sleep_lent(card, ahead, from.wrapping_add(ticks.max(1)));
                    power::rested(rt::ticks().wrapping_sub(from));
                    pen::loop_asleep(false);
                    pack_return(back, &mut ls);
                    rt::check_in();
                }
                continue;
            }
            // R788: a sleep longer than a step: one step of the frozen
            // pictures to the card first (sized to ~8 ms; the CPU and the
            // card only, never the 2700G). K10 (os-0037-paging-7 on the
            // X51v): gated on a 30 ms sleep with the engine idle and no
            // commit pending, the step stopped being reached the moment
            // pictures were first frozen (its idle passes 1,483 by 149 s,
            // then none), the card tier never used.
            //
            // K10 (os-0037-paging-8): music playing wakes the loop every
            // MUSIC_WAKE_MS (4 ms), so no sleep was ever longer than a
            // step and the tier never ran from the first song on. Also,
            // then: a pass with nothing moving (no movement, no touch,
            // the engine idle), at most one step each FROZEN_PACE_MS (the
            // sound's own thread keeps its ring through the step, M1).
            let still = !shell.animating()
                && !filter.down()
                && !replay_touching
                && !gfx.busy()
                && !gfx.commit_pending()
                && rt::ticks().wrapping_sub(FROZEN_LAST.with(|l| *l)) >= FROZEN_PACE_MS * TICKS_MS;
            player::LOG_STILL.with(|s| {
                *s = !shell.animating()
                    && !shell.needs_frame()
                    && !filter.down()
                    && !replay_touching
                    && showing.is_none()
                    && !gfx.busy()
                    && !gfx.commit_pending();
            });
            // (never while the engine waits on a line or a flip: the
            // loop now sleeps to those, and a step past it would be late)
            if (wait_ticks > 10 * TICKS_MS && !gfx.busy() && !gfx.commit_pending() || still)
                && let Some(z) = shell.frozen()
            {
                FROZEN_LAST.with(|l| *l = rt::ticks());
                frozen_idle(card, ls.cf, z);
            }
            // Armed and slept on as one step (an alarm due at once fired
            // between the two and the loop slept until a key press: the
            // run, 2026-10-31, 24 s frozen). (R779 M2: the card lent to
            // storage's worker meanwhile)
            let ahead = pack_lend(&mut ls);
            let back;
            let from = rt::ticks();
            let until = from.wrapping_add(wait_ticks);
            pen::loop_sleeps(until);
            wakes::be_calm(seldom);
            let low = lowvolts::between(who == Who::Sky, wait_ms);
            power::rests();
            (card, back) = if still::ON {
                let still = player::LOG_STILL.with(|s| *s) && draws::memory();
                still::asleep(gfx, still, wait_ticks, || sleep_lent(card, ahead, until))
            } else {
                sleep_lent(card, ahead, until)
            };
            lowvolts::stepped(low);
            let slept = rt::ticks().wrapping_sub(from);
            power::rested(slept);
            ls.roll.slept(wait_ticks, slept);
            // (a finger or a button cut it short: full speed before its frame)
            let cut = (rt::ticks().wrapping_sub(until) as i32) < 0;
            if film::ALONE {
                film::woken(who, cut, slept);
            }
            lowvolts::woke(seldom, cut, ls.standby_slow, now_ms);
            wakes::be_calm(false);
            pen::loop_asleep(false);
            if wakes::ON {
                wakes::slept(from, until, wakes::state(&shell, now_ms));
            }
            pack_return(back, &mut ls);
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
