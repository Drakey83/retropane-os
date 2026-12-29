//! Audio check (docs/hw/audio.md): what the loader's `tone` command did,
//! as a test image of its own, so the loader doesn't carry the audio drivers
//! (the loader diet, 2026-10-16).
//!
//! 1. The WM8750 is looked for on I2C (at 0x1A, with its I2C gate,
//!    GPIO82, open for each write as Windows Mobile does: docs/hw/audio.md)
//!    four ways, one change each against run 2's: standard mode ~50 ms
//!    after power (run 2), fast mode (Windows Mobile's, measured), standard
//!    300 ms after power (Windows Mobile talked to it ~260 ms after), and
//!    fast at 300 ms. Then routed by the jack (GPIO83, high = plugged in,
//!    valid only with audio powered: measured under Windows Mobile).
//! 2. 440 Hz for 500 ms at 48 kHz, streamed through I2S by DMA from a ring
//!    the CPU refills by halves; the log says how long it really took (the
//!    codec's clock paces it) and how much of that the CPU was busy.
//! 3. Up to 15 s for the jack to change (plug the headphones in or out);
//!    on a change, 1000 Hz for 50 ms to the new output.
//!
//! Built with `RP_TONE_DMA_RESTART`, it runs ADR-0032 A6's two device
//! measurements instead (no codec, no I2C, no board bit): the audio DMA
//! channel stopped at a STOP link while I2S runs, restarted as A6's option
//! B would restart it, timed to its first move.
//!
//! Built with `RP_TONE_WAKE` (R1151, docs/drivers/sound.toml), it wakes the codec eight ways instead,
//! each named on the screen, then a short note: the way the OS does it (Dell's 75 ms for VMID, then
//! Dell's 70 ms for the amplifier: 152 ms measured), then with each wait shorter and the two
//! together, then twice from the codec's own standby, its reference kept charged so there is no 75 ms
//! to wait. The user listens for a pop; the shortest way without one is ours. Rule 0: Dell waits for
//! each in turn, both fixed; nobody has measured what this board needs.
//!
//! Built with `RP_TONE_COPIED` (R1151), it asks about the two values still
//! copied from Dell with no test, unattended, about 30 s, a quiet note at 5%:
//! the codec's first word 1,000 to 0 us after its clock starts (refusals
//! counted, and the microphone's samples coming in as proof that the set-up
//! was taken), and the microphone at each of its four boosts, hearing the
//! speaker's note and then the quiet: the boost to use is the one with the
//! most note over hiss, not the largest. `RP_TONE_MIC` asks the second alone,
//! about 90 s: on the X51v (2026-12-26) one turn a boost gave notes in the
//! boosts' own steps but a hiss that jumped with the room's noise. So the four
//! take [`TURNS`] turns of 2 s, 10 s a boost, each judged by its middle turn; the hiss is taken
//! without the rumble below a voice; and the note's own pitch is listened for
//! in the quiet too, which says whether the note was heard at all.
//!
//! The speaker amplifier (CPLD `0x14` bit 1, measured under Windows
//! Mobile: on only for the speaker) is switched on for the speaker, 70 ms
//! settle, and put back as found at the end, as the codec's power is.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-TONE-OK";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_drv_cpld::Cpld;
    use rp_drv_cpld::handover;
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_drv_pxa_gpio::Gpio;
    use rp_drv_pxa_i2c::PxaI2c;
    use rp_drv_pxa_i2s::{PxaI2s, Rate, StreamError, TX_PORT, Tone, stream};
    use rp_drv_wm8750::{Gate, Gated, Mic, Output, SampleRate, Wm8750};
    use rp_hal_api::{DmaEngine, DmaRing, I2cBus};
    use rp_hal_pxa27x::dma::Dma;
    use rp_hal_pxa27x::{Mmio, dma_map, rt};
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;

    rp_image::entry!(main);

    /// Headphone jack: GPIO83, high = plugged in, read only with the codec
    /// powered (measured under Windows Mobile, `rp-wmaudio` 2026-10-18;
    /// GPIO96, taken for it before, reads 1 whenever audio is powered).
    const HP_DETECT: u8 = 83;
    /// The line taken for the jack before, logged beside it.
    const WAS_JACK: u8 = 96;
    /// `RP_TONE_CHECK_ONLY` at build time: the I2C controller checked and
    /// nothing else (no board bit: runs without watched).
    const CHECK_ONLY: bool = option_env!("RP_TONE_CHECK_ONLY").is_some();
    /// `RP_TONE_I2S_GAPS` at build time: how long I2S must be off before it
    /// sends again (quality-audit B8), and nothing else: no codec, no I2C,
    /// no board bit (runs without watched).
    const I2S_GAPS: bool = option_env!("RP_TONE_I2S_GAPS").is_some();
    /// `RP_TONE_DMA_RESTART` at build time: ADR-0032 A6's measurements 1
    /// and 2 (a DMA-only restart while I2S runs, and how long it takes),
    /// and nothing else: no codec, no I2C, no board bit (runs without
    /// watched, once the decision is go).
    const DMA_RESTART: bool = option_env!("RP_TONE_DMA_RESTART").is_some();
    /// How long the channel is left stopped before each restart (ms).
    const STOPPED_MS: [u32; 5] = [0, 1, 10, 100, 1_000];
    /// Tries for each stop length.
    const RESTART_TRIES: u32 = 3;
    /// `RP_TONE_WAKE` at build time: the codec's wake, eight ways.
    const WAKE: bool = option_env!("RP_TONE_WAKE").is_some();
    /// `RP_TONE_COPIED` at build time: `sound.i2s-on` and `sound.mic-boost`.
    const COPIED: bool = option_env!("RP_TONE_COPIED").is_some() || MIC;
    /// `RP_TONE_MIC` at build time: `sound.mic-boost` alone.
    const MIC: bool = option_env!("RP_TONE_MIC").is_some();
    /// The microphone's turns through its boosts.
    const TURNS: usize = 5;
    /// The waits after I2S starts (us), Dell's first; three tries each.
    const I2S_ON_US: [u32; 4] = [1_000, 100, 20, 0];
    /// Off before each: past the 645 ms I2S needs (docs/hw/audio.md).
    const I2S_REST_MS: u32 = 1_000;
    /// The codec's boosts, in dB.
    const BOOSTS: [u32; 4] = [0, 13, 20, 29];
    /// The note for the microphone: 32 samples a turn at 48 kHz, so the ring
    /// holds whole turns and plays by itself.
    const HEARD_HZ: u32 = 1_500;
    /// Each way: its letter, VMID's charge (ms), the amplifier on with it
    /// (else after it), and the amplifier's own wait after VMID's (ms).
    const WAKES: [(char, u32, bool, u32); 6] = [
        ('A', 75, false, 70),
        ('B', 75, false, 20),
        ('C', 75, false, 5),
        ('D', 75, true, 0),
        ('E', 40, true, 0),
        ('F', 20, true, 0),
    ];
    /// From the codec's standby (`Wm8750::standby`): the letter and the
    /// amplifier's wait (ms).
    const STANDBY_WAKES: [(char, u32); 2] = [('G', 20), ('H', 5)];
    /// Off before each wake: long enough for VMID to fall.
    const WAKE_REST_MS: u32 = 2_500;
    /// A6's pass criterion: a restart moves within this (us).
    const RESTART_PASS_US: u32 = 500;
    /// The transfer: eight descriptors longer than the channel's chain, so
    /// the chain's last descriptor carries STOP and the channel stops there
    /// while nothing polls it.
    const RESTART_LEN: usize = (dma_map::descriptors(dma_map::AUDIO) + 8) * dma_map::CHUNK;
    /// `DCSR` stop interrupt, `SACR0` enable (PXA27x manual).
    const DCSR_STOPINTR: u32 = 1 << 3;
    const SACR0_ENB: u32 = 1;
    /// The off times tried, in milliseconds.
    const GAPS_MS: [u32; 12] = [0, 1, 2, 5, 10, 20, 50, 100, 150, 200, 300, 500];
    /// How long to wait for the DMA to move after I2S comes back on.
    const MOVE_WAIT_MS: u32 = 1_000;
    /// Output volume, 0-100: 60, or `RP_TONE_LEVEL` at build time (a quiet
    /// run at night, 2026-10-18).
    const LEVEL: u32 = match option_env!("RP_TONE_LEVEL") {
        Some(v) => parse(v),
        None if COPIED => 5,
        None => 60,
    };

    /// A decimal number at compile time (100 at most).
    const fn parse(v: &str) -> u32 {
        let b = v.as_bytes();
        let mut i = 0;
        let mut n = 0u32;
        while i < b.len() {
            n = n * 10 + (b[i] - b'0') as u32;
            i += 1;
        }
        if n > 100 { 100 } else { n }
    }

    /// The codec's power: CPLD `0x1C` bit 1, set by Windows Mobile's audio
    /// power-up, off at hand-over (docs/hw/audio.md, likely).
    const CODEC_POWER: (usize, u16) = (0x1C, 1 << 1);
    /// The I2S pins as Windows Mobile sets them: (GPIO, function, output).
    const I2S_PINS: [(u8, u8, bool); 5] = [
        (28, 1, true),
        (29, 2, false),
        (30, 1, true),
        (31, 1, true),
        (113, 1, true),
    ];
    /// After switching it on, before the first I2C write.
    const POWER_SETTLE_US: u32 = 50_000;
    /// The speaker amplifier: CPLD `0x14` bit 1 (measured), 70 ms to settle
    /// (Dell's driver).
    const SPEAKER_AMP: (usize, u16) = (0x14, 1 << 1);
    const AMP_SETTLE_US: u32 = 70_000;
    /// The codec's reset (register 15 = 0), the probe write: the X51v's
    /// controller can't do address-only transfers (docs/hw/audio.md), and
    /// Windows Mobile's driver starts with this write too.
    const RESET_WORD: [u8; 2] = [0x0F << 1, 0x00];
    /// The probe tries: name, fast mode, earliest time after power (ms).
    const TRIES: [(&str, bool, u32); 4] = [
        ("standard, as run 2", false, 0),
        ("fast mode", true, 0),
        ("standard, 300 ms after power", false, 300),
        ("fast, 300 ms after power", true, 300),
    ];

    /// The board's CPLD, and whether this run switched the codec's power on
    /// (then it switches it off again before returning).
    struct Power {
        cpld: Option<Cpld<Mmio, handover::Table<'static>>>,
        ours: bool,
        /// Whether this run switched the speaker amplifier on.
        amp: bool,
    }

    impl Power {
        /// The speaker amplifier on for the speaker, off for headphones.
        fn speaker(&mut self, on: bool) {
            let Some(c) = self.cpld.as_mut() else { return };
            if on && c.shadow(SPEAKER_AMP.0) & SPEAKER_AMP.1 == 0 {
                c.set(SPEAKER_AMP.0, SPEAKER_AMP.1);
                self.amp = true;
                rt::delay_us(AMP_SETTLE_US);
                let _ = writeln!(devices::RunLog, "speaker amplifier on (CPLD 14 bit 1)");
            } else if !on && self.amp {
                c.clear(SPEAKER_AMP.0, SPEAKER_AMP.1);
                self.amp = false;
                let _ = writeln!(devices::RunLog, "speaker amplifier off (headphones)");
            }
        }

        fn off(&mut self) {
            if self.amp
                && let Some(c) = self.cpld.as_mut()
            {
                c.clear(SPEAKER_AMP.0, SPEAKER_AMP.1);
                self.amp = false;
                let _ = writeln!(devices::RunLog, "speaker amplifier put back off");
            }
            if self.ours
                && let Some(c) = self.cpld.as_mut()
            {
                c.clear(CODEC_POWER.0, CODEC_POWER.1);
                self.ours = false;
                let _ = writeln!(devices::RunLog, "codec power put back off");
            }
        }
    }

    /// The codec's I2C gate: high for each transfer, low after.
    const I2C_GATE: u8 = 82;

    /// The GPIO block, holding the codec's I2C gate.
    struct Pins(Gpio<Mmio>);

    impl Gate for Pins {
        fn set(&mut self, open: bool) {
            self.0.write(I2C_GATE, open);
        }
    }

    type Codec = Wm8750<Gated<PxaI2c<Mmio>, Pins>>;
    /// OS timer ticks per second (3.25 MHz).
    const TICK_1S: u32 = 3_250_000;
    /// How long to wait for the jack to change.
    const JACK_WAIT_S: u32 = 30;
    /// What each output plays: three rising notes, a second each (long
    /// enough to hear and to tell apart: testing by ear gave run 6's
    /// 500 ms tone as a little beep and its 50 ms speaker beep not at
    /// all).
    const NOTES: [u32; 3] = [440, 660, 880];
    const NOTE_MS: u32 = 1_000;
    /// The streaming ring (the CPU refills it by halves).
    const RING: usize = 8192;

    fn output(plugged: bool) -> Output {
        if plugged {
            Output::Headphones
        } else {
            Output::Speaker
        }
    }

    /// Plays `hz` for `ms` and logs how it went.
    fn play(
        out: &mut impl Write,
        codec: &Codec,
        i2s: &mut PxaI2s<Mmio>,
        dma: &mut Dma,
        ring: &mut [u8],
        hz: u32,
        ms: u32,
    ) {
        let rate = Rate::Khz48;
        let frames = rate.hz() / 1000 * ms;
        let mut source = Tone::new(hz, rate.hz(), 12_000);
        // I2S stays on between notes (started once in `main`): re-enabled
        // right after it was switched off it sends nothing (measured
        // 2026-10-18: the FIFO stays full, the DMA never leaves its first
        // descriptor; after 200 ms off it plays; a reset doesn't help), and
        // Windows Mobile keeps it on through a whole session (SACR0 0x8805
        // even after the device closes). It goes off once, at the end.
        let r = stream(
            dma,
            ring,
            &mut source,
            frames,
            &mut rt::ticks,
            TICK_1S / 5,
            &mut rt::check_in,
        );
        match r {
            Ok(s) => {
                let _ = writeln!(
                    out,
                    "tone {hz} Hz {ms} ms ({frames} frames in {} ms, by DMA, CPU busy {}%), codec at {:#04x}, to {}",
                    s.total / u64::from(TICK_1S / 1000),
                    s.busy * 100 / s.total.max(1),
                    codec.address(),
                    if codec.output() == Output::Headphones {
                        "headphones"
                    } else {
                        "speaker"
                    }
                );
            }
            Err(e) => {
                let why = match e {
                    StreamError::Refused => "refused",
                    StreamError::Stalled => "stalled",
                };
                let [dcsr, ddadr, dsadr, dtadr, drcmr] = dma.registers();
                let [sacr0, sacr1, sasr0] = i2s.status();
                let _ = writeln!(
                    out,
                    "tone {hz} Hz: DMA stream {why}: DCSR {dcsr:x} DDADR {ddadr:x} DSADR {dsadr:x} DTADR {dtadr:x} DRCMR {drcmr:x}; SACR0 {sacr0:x} SACR1 {sacr1:x} SASR0 {sasr0:x}"
                );
            }
        }
    }

    fn main() -> ! {
        rt::init_mmu();
        let Some((regs, vram)) = rp_image::take_mbx() else {
            rp_image::fail("no display")
        };
        let (plane, _) = Display::new(regs).adopt(MBX_VRAM_SIZE as usize);
        let end = plane.offset + plane.stride * usize::from(plane.height);
        let mut con = Console::new(
            &mut vram[plane.offset..end],
            plane.stride,
            (0, 0),
            (480, 640),
            2,
            (0xFFFF, 0x0000),
        );
        let mut out = Tee(&mut con);
        let _ = writeln!(out, "RetroPane 26 tone");
        // The codec's power, through the shared shadow (one unknown board
        // bit: an owner-watched run).
        let mut power = Power {
            cpld: devices::take_cpld().map(|(b, t)| Cpld::adopt(b, t).0),
            ours: false,
            amp: false,
        };

        if let Some(c) = power.cpld.as_ref() {
            let (r14, r1c) = (c.shadow(0x14), c.shadow(CODEC_POWER.0));
            let _ = writeln!(out, "CPLD found: 14={r14:04X} 1C={r1c:04X}");
        } else {
            let _ = writeln!(out, "tone: no CPLD");
        }
        let (Some(gpio_bus), Some(scratch)) = (rt::take_gpio(), devices::take_scratch()) else {
            let _ = writeln!(out, "tone: GPIO or scratch unavailable");
            finish(&mut power)
        };
        let mut gpio = Gpio::new(gpio_bus);
        gpio.make_input(HP_DETECT);
        // The pins as found: Windows Mobile turns the I2C pins into plain
        // outputs held low when it powers audio down (docs/hw/audio.md).
        let _ = writeln!(
            out,
            "found: GPIO117 fn {} {}, GPIO118 fn {} {}, GPIO82 fn {} {}",
            gpio.function(117),
            if gpio.is_output(117) { "out" } else { "in" },
            gpio.function(118),
            if gpio.is_output(118) { "out" } else { "in" },
            gpio.function(I2C_GATE),
            if gpio.is_output(I2C_GATE) {
                "out"
            } else {
                "in"
            },
        );
        // As Windows Mobile's audio power-up: the I2C pins to function 1
        // (SCL, SDA), outputs; the gate a plain GPIO, closed until a write
        // opens it.
        for pin in [117, 118] {
            gpio.set_function(pin, 1);
            gpio.make_output(pin, true);
        }
        gpio.set_function(I2C_GATE, 0);
        gpio.make_output(I2C_GATE, false);

        let (Some(i2c), Some(i2s)) = (rt::take_i2c(), rt::take_i2s()) else {
            let _ = writeln!(out, "tone: I2C or I2S unavailable");
            finish(&mut power)
        };
        // As Windows Mobile's power-up (docs/hw/audio.md, "Power-up order"):
        // the I2S pins (BITCLK, SDATA_IN, SDATA_OUT, SYNC, SYSCLK), then
        // the controller running, so the codec has its master clock
        // (SYSCLK, GPIO113) before the first I2C write; then 1 ms.
        for (pin, function, output) in I2S_PINS {
            gpio.set_function(pin, function);
            if output {
                gpio.make_output(pin, false);
            } else {
                gpio.make_input(pin);
            }
        }
        let mut i2s = PxaI2s::new(i2s);
        // A6's measurements at the rate the service runs (44.1 kHz).
        if !i2s.start(if DMA_RESTART {
            Rate::Khz44_1
        } else {
            Rate::Khz48
        }) {
            let _ = writeln!(out, "tone: I2S didn't come on (SACR0 without its enable)");
        }
        rt::delay_us(1_000);
        let _ = writeln!(out, "I2S running before the codec (SYSCLK on GPIO113)");
        if DMA_RESTART {
            dma_restart(&mut out, &mut i2s, &mut scratch[..RESTART_LEN]);
            i2s.stop();
            finish(&mut power)
        }
        if I2S_GAPS {
            i2s_gaps(&mut out, &mut i2s, &mut scratch[..RING]);
            i2s.stop();
            finish(&mut power)
        }
        let mut gated = Gated {
            bus: PxaI2c::new(i2c),
            gate: Pins(gpio),
        };
        // The controller alone, before the codec's power: a working one
        // reports "nobody" within a millisecond (gate closed, then open).
        log_bus(&mut out, "idle, before any transfer", &mut gated.bus);
        let _ = writeln!(
            out,
            "  CKEN {:08x} (I2C clock bit 14: {})",
            rt::clock_enables(),
            (rt::clock_enables() >> 14) & 1
        );
        let mut seen = [(0u32, 0u32); 12];
        let n = gated
            .bus
            .trace_start(rp_drv_wm8750::ADDRESSES[0], &mut seen, 20_000);
        let _ = write!(out, "  traced start (ICR/ISR):");
        for (icr, isr) in &seen[..n] {
            let _ = write!(out, " {icr:x}/{isr:x}");
        }
        let _ = writeln!(out);
        log_bus(&mut out, "after the traced start", &mut gated.bus);
        let t = rt::ticks();
        let r = gated.bus.write(rp_drv_wm8750::ADDRESSES[0], &RESET_WORD);
        log_try(
            &mut out,
            "controller check, gate closed, no power",
            r,
            t,
            &mut gated.bus,
        );
        let t = rt::ticks();
        let r = gated.write(rp_drv_wm8750::ADDRESSES[0], &RESET_WORD);
        log_try(
            &mut out,
            "controller check, gate open, no power",
            r,
            t,
            &mut gated.bus,
        );
        if CHECK_ONLY {
            let _ = writeln!(out, "check only: no codec power, no probes");
            finish(&mut power)
        }
        // Now the codec's power (CPLD 0x1C bit 1, measured under Windows
        // Mobile), as runs 1-3.
        if let Some(c) = power.cpld.as_mut()
            && c.shadow(CODEC_POWER.0) & CODEC_POWER.1 == 0
        {
            c.set(CODEC_POWER.0, CODEC_POWER.1);
            power.ours = true;
            rt::delay_us(POWER_SETTLE_US);
            let _ = writeln!(out, "codec power on (CPLD 1C bit 1)");
        }
        let powered_at = rt::ticks();
        let mut plugged = gated.gate.0.read(HP_DETECT);
        let _ = writeln!(
            out,
            "headphones {} (GPIO83 {}; GPIO96 {})",
            if plugged { "in" } else { "out" },
            u8::from(plugged),
            u8::from(gated.gate.0.read(WAS_JACK))
        );
        log_bus(&mut out, "codec powered", &mut gated.bus);
        // Each try an address-only probe at both addresses, logged with its
        // time after power; every try runs, so each change is seen alone.
        let mut first = None;
        for (k, &(name, fast, after_ms)) in TRIES.iter().enumerate() {
            rt::check_in();
            while rt::ticks().wrapping_sub(powered_at) < after_ms * (TICK_1S / 1000) {}
            gated.bus.set_fast(fast);
            let ms = rt::ticks().wrapping_sub(powered_at) / (TICK_1S / 1000);
            let _ = writeln!(out, "probe {name} ({ms} ms after power):");
            let answered = rp_drv_wm8750::ADDRESSES.map(|a| {
                let t = rt::ticks();
                let r = gated.write(a, &RESET_WORD);
                log_try(
                    &mut out,
                    if a == 0x1A { "  0x1a" } else { "  0x1b" },
                    r,
                    t,
                    &mut gated.bus,
                );
                r.is_ok()
            });
            if first.is_none() && answered.contains(&true) {
                first = Some(k);
            }
        }
        let Some(k) = first else {
            let _ = writeln!(out, "tone: no codec answered any of the four ways");
            finish(&mut power)
        };
        gated.bus.set_fast(TRIES[k].1);
        let mut codec: Codec = match Wm8750::init(gated, LEVEL, &mut |us| rt::delay_us(us)) {
            Ok(c) => c,
            Err(_) => {
                let _ = writeln!(out, "tone: the codec answered the probe but not its set-up");
                finish(&mut power)
            }
        };
        let _ = writeln!(out, "codec at {:#04x}", codec.address());
        power.speaker(!plugged);
        let _ = codec.route(output(plugged));
        let Some(mut dma) = rt::take_dma(dma_map::AUDIO) else {
            let _ = writeln!(out, "tone: no DMA channel");
            finish(&mut power)
        };
        let ring = &mut scratch[..RING];
        if WAKE {
            wakes(&mut out, codec, &mut power, &mut i2s, &mut dma, ring);
            i2s.stop();
            finish(&mut power)
        }
        if COPIED {
            copied(&mut out, codec, &mut power, &mut i2s, &mut dma, ring);
            i2s.stop();
            finish(&mut power)
        }
        for hz in NOTES {
            play(&mut out, &codec, &mut i2s, &mut dma, ring, hz, NOTE_MS);
        }

        // The jack: a change that holds over two polls 1 s apart.
        let _ = writeln!(
            out,
            "{} THE HEADPHONES NOW ({JACK_WAIT_S} s)",
            if plugged { "UNPLUG" } else { "PLUG IN" }
        );
        let mut seen = plugged;
        let mut changed = false;
        for _ in 0..JACK_WAIT_S {
            rt::check_in();
            rt::delay_us(1_000_000);
            let now = codec.bus_mut().gate.0.read(HP_DETECT);
            if now == seen && now != plugged {
                plugged = now;
                changed = true;
                break;
            }
            seen = now;
        }
        if changed {
            let _ = writeln!(
                out,
                "headphones {} (GPIO83 {})",
                if plugged { "in" } else { "out" },
                u8::from(plugged)
            );
            power.speaker(!plugged);
            let _ = codec.route(output(plugged));
            for hz in NOTES {
                play(&mut out, &codec, &mut i2s, &mut dma, ring, hz, NOTE_MS);
            }
        } else {
            let _ = writeln!(out, "jack: no change in {JACK_WAIT_S} s");
        }
        // The session's end: I2S off once, then the power. Before that, the
        // one known trap checked: switched straight back on after a stop,
        // the X51v drops the switch-on (quality-audit B8).
        i2s.stop();
        let again = i2s.start(Rate::Khz48);
        let _ = writeln!(
            out,
            "I2S switched on again at once after a stop: taken {again}"
        );
        i2s.stop();
        finish(&mut power)
    }

    /// The codec put to sleep and woken each of [`WAKES`]' ways, a 660 Hz
    /// note after each; I2S runs throughout, as in the OS.
    #[inline(never)]
    fn wakes(
        out: &mut impl Write,
        mut codec: Codec,
        power: &mut Power,
        i2s: &mut PxaI2s<Mmio>,
        dma: &mut Dma,
        ring: &mut [u8],
    ) {
        let plugged = codec.bus_mut().gate.0.read(HP_DETECT);
        let _ = writeln!(
            out,
            "\nLISTEN FOR A POP BEFORE EACH NOTE ({})",
            if plugged {
                "HEADPHONES ARE IN"
            } else {
                "speaker"
            }
        );
        for (name, vmid_ms, together, amp_ms) in WAKES {
            // Asleep, as the service leaves it: the amplifier off first, the
            // codec's insides, the I2C pins low, the supply.
            if let Some(c) = power.cpld.as_mut() {
                c.clear(SPEAKER_AMP.0, SPEAKER_AMP.1);
            }
            let (r, mut bus) = codec.power_down();
            for pin in [117, 118] {
                bus.gate.0.set_function(pin, 0);
                bus.gate.0.make_output(pin, false);
            }
            if let Some(c) = power.cpld.as_mut() {
                c.clear(CODEC_POWER.0, CODEC_POWER.1);
            }
            for _ in 0..WAKE_REST_MS / 100 {
                rt::check_in();
                rt::delay_us(100_000);
            }
            let _ = writeln!(out, "WAKE {name}");
            rt::delay_us(300_000);
            let t0 = rt::ticks();
            if let Some(c) = power.cpld.as_mut() {
                c.set(CODEC_POWER.0, CODEC_POWER.1);
            }
            for pin in [117, 118] {
                bus.gate.0.set_function(pin, 1);
                bus.gate.0.make_output(pin, true);
            }
            // Asked until it answers: what Dell's 1 ms waits stand for.
            let mut tries = 1u32;
            while rp_drv_wm8750::ADDRESSES
                .iter()
                .all(|&a| bus.write(a, &RESET_WORD).is_err())
                && tries < 50
            {
                tries += 1;
                rt::delay_us(20);
            }
            let answered = rt::ticks().wrapping_sub(t0) / 13 * 4;
            let started = Wm8750::start_at(bus, 0, SampleRate::Khz48);
            let mut amp = |on: bool| {
                if on
                    && !plugged
                    && let Some(c) = power.cpld.as_mut()
                {
                    c.set(SPEAKER_AMP.0, SPEAKER_AMP.1);
                    power.amp = true;
                }
            };
            amp(together);
            rt::delay_us(vmid_ms * 1_000);
            codec = match started.and_then(Wm8750::charged) {
                Ok(c) => c,
                Err(_) => {
                    let _ = writeln!(out, "wake {name}: the codec didn't answer");
                    return;
                }
            };
            amp(!together);
            rt::delay_us(amp_ms * 1_000);
            let up = codec
                .route(output(plugged))
                .and_then(|()| codec.set_level(LEVEL));
            let ms = rt::ticks().wrapping_sub(t0) / (TICK_1S / 1000);
            let _ = writeln!(
                devices::RunLog,
                "wake {name}: VMID {vmid_ms} ms, the amplifier {} and {amp_ms} ms more: up in {ms} ms, the codec answered {answered} us after its power (try {tries}), asleep {} up {}",
                if together { "with it" } else { "after it" },
                r.is_ok(),
                up.is_ok()
            );
            play(&mut devices::RunLog, &codec, i2s, dma, ring, 660, 300);
        }
        for (name, amp_ms) in STANDBY_WAKES {
            if let Some(c) = power.cpld.as_mut() {
                c.clear(SPEAKER_AMP.0, SPEAKER_AMP.1);
            }
            let r = codec.standby();
            for _ in 0..WAKE_REST_MS / 100 {
                rt::check_in();
                rt::delay_us(100_000);
            }
            let _ = writeln!(out, "WAKE {name}");
            rt::delay_us(300_000);
            let t0 = rt::ticks();
            let back = codec.resume();
            if !plugged && let Some(c) = power.cpld.as_mut() {
                c.set(SPEAKER_AMP.0, SPEAKER_AMP.1);
                power.amp = true;
            }
            rt::delay_us(amp_ms * 1_000);
            let up = back
                .and_then(|()| codec.route(output(plugged)))
                .and_then(|()| codec.set_level(LEVEL));
            let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
            let _ = writeln!(
                devices::RunLog,
                "wake {name}: from standby, the amplifier {amp_ms} ms: up in {us} us, asleep {} up {}",
                r.is_ok(),
                up.is_ok()
            );
            play(&mut devices::RunLog, &codec, i2s, dma, ring, 660, 300);
        }
        let _ = writeln!(out, "WAKES DONE");
    }

    /// What the microphone heard over `frames` samples.
    #[derive(Default)]
    struct Heard {
        frames: u32,
        /// Samples unlike the one before.
        moved: u32,
        /// The loudest sample, the effective value of what is above 300 Hz
        /// (a voice's, without the room's rumble) and the note's height
        /// ([`HEARD_HZ`]), all in sample steps, the last two tenfold.
        peak: u32,
        voice10: u32,
        note10: u32,
    }

    /// Listens for `frames` samples after dropping `skip`; fewer if none come
    /// for 100 ms.
    fn hear(i2s: &mut PxaI2s<Mmio>, skip: u32, frames: u32) -> Heard {
        let mut wave = [0i64; 32];
        for (w, f) in wave
            .iter_mut()
            .zip(Tone::new(HEARD_HZ, Rate::Khz48.hz(), 1_024))
        {
            *w = i64::from(f as u16 as i16);
        }
        let mut h = Heard::default();
        let (mut low, mut squares, mut a, mut b) = (0i64, 0i64, 0i64, 0i64);
        let mut was = 0i64;
        let mut seen = 0;
        let mut last = rt::ticks();
        while h.frames < frames {
            let Some(f) = i2s.try_read() else {
                if rt::ticks().wrapping_sub(last) > TICK_1S / 10 {
                    break;
                }
                continue;
            };
            last = rt::ticks();
            seen += 1;
            if seen % 4_800 == 0 {
                rt::check_in();
            }
            let x = i64::from(f as u16 as i16);
            // What is below 300 Hz (a 25-sample average, in 1/256 steps):
            // the converter's offset too. It settles while skipping.
            low += (x * 256 - low) / 25;
            if seen <= skip {
                continue;
            }
            let k = (h.frames % 32) as usize;
            let voice = x * 256 - low;
            squares += voice * voice / 256;
            a += x * wave[k];
            b += x * wave[(k + 8) % 32];
            h.moved += u32::from(x != was);
            h.peak = h.peak.max(x.unsigned_abs() as u32);
            was = x;
            h.frames += 1;
        }
        let n = i64::from(h.frames.max(1));
        h.voice10 = (squares * 100 / (n * 256)).unsigned_abs().isqrt() as u32;
        let (a, b) = (a * 20 / (n * 1_024), b * 20 / (n * 1_024));
        h.note10 = (a * a + b * b).unsigned_abs().isqrt() as u32;
        h
    }

    /// `RP_TONE_COPIED`: the two values copied from Dell, asked.
    #[inline(never)]
    fn copied(
        out: &mut impl Write,
        mut codec: Codec,
        power: &mut Power,
        i2s: &mut PxaI2s<Mmio>,
        dma: &mut Dma,
        ring: &mut [u8],
    ) {
        let plugged = codec.bus_mut().gate.0.read(HP_DETECT);
        let _ = writeln!(
            out,
            "{}. NOTHING TO DO",
            if MIC {
                "THE MICROPHONE, ABOUT 100 S"
            } else {
                "TWO SOUND CHECKS, ABOUT 2 MINUTES"
            }
        );
        power.speaker(false);
        for wait_us in I2S_ON_US.into_iter().take(if MIC { 1 } else { 4 }) {
            let (mut clean, mut taken, mut refused) = (0, 0, 0);
            for _ in 0..3 {
                let (_, mut bus) = codec.power_down();
                for pin in [117, 118] {
                    bus.gate.0.set_function(pin, 0);
                    bus.gate.0.make_output(pin, false);
                }
                if let Some(c) = power.cpld.as_mut() {
                    c.clear(CODEC_POWER.0, CODEC_POWER.1);
                }
                i2s.stop();
                for _ in 0..I2S_REST_MS / 100 {
                    rt::check_in();
                    rt::delay_us(100_000);
                }
                // The OS's order (`rp-audio`'s `power_on`).
                if let Some(c) = power.cpld.as_mut() {
                    c.set(CODEC_POWER.0, CODEC_POWER.1);
                }
                rt::delay_us(1_000);
                for pin in [117, 118] {
                    bus.gate.0.set_function(pin, 1);
                    bus.gate.0.make_output(pin, true);
                }
                let on = i2s.start(Rate::Khz48);
                rt::delay_us(wait_us);
                let mut tries = 0u32;
                while rp_drv_wm8750::ADDRESSES
                    .iter()
                    .all(|&a| bus.write(a, &RESET_WORD).is_err())
                    && tries < 50
                {
                    tries += 1;
                    rt::delay_us(20);
                }
                refused += tries;
                let started = Wm8750::start_at(bus, 0, SampleRate::Khz48);
                rt::delay_us(rp_drv_wm8750::VMID_CHARGE_US);
                codec = match started.and_then(Wm8750::charged) {
                    Ok(c) => c,
                    Err(_) => {
                        let _ = writeln!(out, "clock {wait_us} us: the codec didn't answer");
                        return;
                    }
                };
                clean += u32::from(on && tries == 0);
                // The converter's samples: they come and move only if the
                // set-up was taken as written.
                let asked = codec.listen_flat(Mic::Builtin, 3).is_ok();
                i2s.record(true);
                let h = hear(i2s, 4_800, 4_800);
                i2s.record(false);
                taken += u32::from(asked && h.frames == 4_800 && h.moved > 480);
            }
            let _ = writeln!(
                devices::RunLog,
                "clock {wait_us} us before the first word: {clean} of 3 answered at once, {refused} words refused, the set-up taken {taken} of 3"
            );
        }
        if plugged {
            let _ = writeln!(out, "boosts: headphones in, so no note to hear");
            let _ = writeln!(out, "SOUND CHECKS DONE");
            return;
        }
        power.speaker(true);
        let up = codec
            .route(Output::Speaker)
            .and_then(|()| codec.set_level(LEVEL));
        // Each boost's turns: the note, its pitch in the quiet, the hiss, the
        // note over the hiss in hundredths.
        let mut turns = [[[0u32; TURNS]; 4]; BOOSTS.len()];
        let (mut set, mut peak) = ([true; BOOSTS.len()], [0; BOOSTS.len()]);
        for turn in 0..TURNS {
            for (step, got) in turns.iter_mut().enumerate() {
                set[step] &= codec.listen_flat(Mic::Builtin, step as u8).is_ok();
                // The quiet first, then the note.
                let [quiet, note] = [0, 12_000].map(|height| {
                    let mut tone = Tone::new(HEARD_HZ, Rate::Khz48.hz(), height);
                    for f in ring.as_chunks_mut::<4>().0 {
                        *f = tone.next().unwrap_or(0).to_le_bytes();
                    }
                    dma.filled(ring);
                    let playing = dma.start(TX_PORT, ring);
                    i2s.record(true);
                    let _ = i2s.overran();
                    let h = hear(i2s, 9_600, 96_000);
                    let whole = !i2s.overran() && h.frames == 96_000;
                    i2s.record(false);
                    dma.stop();
                    set[step] &= playing && whole;
                    h
                });
                peak[step] = note.peak.max(peak[step]);
                for (t, v) in got.iter_mut().zip([
                    note.note10,
                    quiet.note10,
                    quiet.voice10,
                    note.note10 * 100 / quiet.voice10.max(1),
                ]) {
                    t[turn] = v;
                }
            }
        }
        let (mut whole, mut heard) = (0, 0);
        for (step, db) in BOOSTS.into_iter().enumerate() {
            let over = turns[step][3];
            let [note, floor, hiss, middle] = turns[step].map(|mut t| {
                t.sort_unstable();
                t[TURNS / 2]
            });
            let hears = note >= 5 * floor.max(1);
            whole += u32::from(up.is_ok() && set[step]);
            heard += u32::from(hears);
            let _ = writeln!(
                devices::RunLog,
                "boost +{db} dB: note {}.{}, that pitch in the quiet {}.{}, hiss {}.{}, note over hiss {middle} hundredths (its turns {over:?}), loudest {} of 32768, {}, set {}",
                note / 10,
                note % 10,
                floor / 10,
                floor % 10,
                hiss / 10,
                hiss % 10,
                peak[step],
                if hears { "HEARD" } else { "NOT HEARD" },
                up.is_ok() && set[step]
            );
        }
        let _ = codec.listen(None);
        if MIC {
            // A microphone that gave nothing is a failure, never a quiet end.
            let _ = writeln!(
                devices::RunLog,
                "RETROPANE-TONE-MIC: {} - {whole} of 4 boosts recorded whole, the note heard at {heard}",
                if whole == 4 && heard > 0 {
                    "DONE"
                } else {
                    "FAIL"
                }
            );
        }
        let _ = writeln!(out, "SOUND CHECKS DONE");
    }

    /// Milliseconds until the DMA ring into I2S first moves (it reads from
    /// the ring only as the transmitter takes samples), or `None` within
    /// `limit_ms`; the ring stopped after.
    fn first_move(dma: &mut Dma, ring: &mut [u8], limit_ms: u32) -> Option<u32> {
        if !dma.start(TX_PORT, ring) {
            return None;
        }
        let t0 = rt::ticks();
        let from = dma.position();
        let mut moved = None;
        loop {
            let ms = rt::ticks().wrapping_sub(t0) / (TICK_1S / 1000);
            if dma.position() != from {
                moved = Some(ms);
                break;
            }
            if ms > limit_ms {
                break;
            }
            rt::check_in();
        }
        dma.stop();
        moved
    }

    /// Quality-audit B8: I2S switched off, left off `gap` ms, on again;
    /// how long until it takes samples (the DMA moves). The order as
    /// `play` had it: the DMA stopped first, then I2S.
    fn i2s_gaps(out: &mut impl Write, i2s: &mut PxaI2s<Mmio>, ring: &mut [u8]) {
        let Some(mut dma) = rt::take_dma(dma_map::AUDIO) else {
            let _ = writeln!(out, "gaps: no DMA channel");
            return;
        };
        ring.fill(0);
        let warm = first_move(&mut dma, ring, MOVE_WAIT_MS);
        let _ = writeln!(
            out,
            "gaps: I2S on from the start, first move after {warm:?} ms"
        );
        for gap in GAPS_MS {
            rt::check_in();
            // Running before each try, as a note would be.
            let _ = first_move(&mut dma, ring, MOVE_WAIT_MS);
            rt::delay_us(20_000);
            i2s.stop();
            rt::delay_us(gap * 1_000);
            let took = i2s.start(Rate::Khz48);
            let moved = first_move(&mut dma, ring, MOVE_WAIT_MS);
            let _ = writeln!(out, "gaps: off {gap} ms: switch-on taken: {took}");
            let [sacr0, _, sasr0] = i2s.status();
            match moved {
                Some(ms) => {
                    let _ = writeln!(
                        out,
                        "gaps: off {gap} ms -> moved after {ms} ms (SACR0 {sacr0:x}, SASR0 {sasr0:x})"
                    );
                }
                None => {
                    let _ = writeln!(
                        out,
                        "gaps: off {gap} ms -> no move in {MOVE_WAIT_MS} ms (SACR0 {sacr0:x}, SASR0 {sasr0:x})"
                    );
                }
            }
        }
    }

    /// Microseconds in `t` OS timer ticks.
    fn us(t: u32) -> u32 {
        t / 13 * 4
    }

    /// ADR-0032 A6, measurements 1 and 2: the audio channel stopped at a
    /// STOP link while I2S keeps running (its FIFO empties), left stopped,
    /// restarted as option B would (`DDADR` at the next descriptor, then
    /// `RUN`, the request line still mapped), timed to its first move. A
    /// transfer longer than the channel's chain does exactly that:
    /// `dmachain` writes the chain's last descriptor with STOP, the channel
    /// stops there while nothing polls, and the next poll resumes it.
    fn dma_restart(out: &mut impl Write, i2s: &mut PxaI2s<Mmio>, buf: &mut [u8]) {
        let Some(mut dma) = rt::take_dma(dma_map::AUDIO) else {
            let _ = writeln!(out, "restart: no DMA channel");
            return;
        };
        let chain = (dma_map::descriptors(dma_map::AUDIO) * dma_map::CHUNK) as u32;
        buf.fill(0);
        let [sacr0, _, sasr0] = i2s.status();
        let _ = writeln!(
            out,
            "restart: I2S at 44.1 kHz (SACR0 {sacr0:x} SASR0 {sasr0:x}); {} bytes of silence, the chain stops at {chain}",
            buf.len()
        );
        let (mut tries, mut misses, mut worst) = (0u32, 0u32, 0u32);
        for stopped in STOPPED_MS {
            for k in 1..=RESTART_TRIES {
                tries += 1;
                rt::check_in();
                if !dma.arm_to_device(TX_PORT, buf) {
                    let _ = writeln!(
                        out,
                        "restart: stopped {stopped} ms try {k}: the channel refused the transfer"
                    );
                    misses += 1;
                    continue;
                }
                // Nothing polls: the channel runs the chain to its STOP.
                let armed = rt::ticks();
                let mut stop_at = None;
                while rt::ticks().wrapping_sub(armed) < 2 * TICK_1S {
                    if dma.registers()[0] & DCSR_STOPINTR != 0 {
                        stop_at = Some(rt::ticks());
                        break;
                    }
                    rt::check_in();
                }
                let Some(stop_at) = stop_at else {
                    let [dcsr, ddadr, dsadr, ..] = dma.registers();
                    let _ = writeln!(
                        out,
                        "restart: stopped {stopped} ms try {k}: never stopped in 2 s (DCSR {dcsr:x} DDADR {ddadr:x} DSADR {dsadr:x})"
                    );
                    dma.abort();
                    misses += 1;
                    continue;
                };
                let at = dma.moved().unwrap_or(0);
                let [_, _, sasr_stop] = i2s.status();
                while rt::ticks().wrapping_sub(stop_at) < stopped * (TICK_1S / 1000) {
                    rt::check_in();
                }
                let [_, _, sasr_before] = i2s.status();
                // The restart: the poll sees the stop short of the end, tops
                // the chain up and writes DDADR and RUN.
                let call = rt::ticks();
                let first = dma.done();
                let called = rt::ticks();
                let mut moved_at = None;
                while rt::ticks().wrapping_sub(call) < TICK_1S / 10 {
                    if dma.moved().is_some_and(|m| m > at) {
                        moved_at = Some(rt::ticks());
                        break;
                    }
                }
                // Let it finish (the rest of the transfer, polled).
                let mut end = first;
                let t = rt::ticks();
                while end.is_none() && rt::ticks().wrapping_sub(t) < TICK_1S {
                    end = dma.done();
                    rt::check_in();
                }
                if end.is_none() {
                    dma.abort();
                }
                let [sacr0, _, sasr_after] = i2s.status();
                let on = sacr0 & SACR0_ENB != 0;
                let restart = us(called.wrapping_sub(call));
                let Some(moved_at) = moved_at else {
                    let _ = writeln!(
                        out,
                        "restart: stopped {stopped} ms try {k}: stopped at byte {at}; NO MOVE in 100 ms after the restart (the poll said {first:?}); SASR0 at the stop {sasr_stop:x}, before {sasr_before:x}, after {sasr_after:x}; SACR0 {sacr0:x}"
                    );
                    misses += 1;
                    continue;
                };
                let to_move = us(moved_at.wrapping_sub(call));
                let from_stop = us(moved_at.wrapping_sub(stop_at));
                worst = worst.max(to_move);
                let met = to_move < RESTART_PASS_US && on && at == chain && end == Some(true);
                if !met {
                    misses += 1;
                }
                let _ = writeln!(
                    out,
                    "restart: stopped {stopped} ms try {k}: stopped at byte {at}, restart call {restart} us, moved {to_move} us after it ({from_stop} us after the stop was seen); SASR0 at the stop {sasr_stop:x}, before {sasr_before:x}, after {sasr_after:x}; I2S on {on}; finished {end:?}; {}",
                    if met { "within 0.5 ms" } else { "MISSED" }
                );
            }
        }
        let _ = writeln!(
            out,
            "restart: {tries} tries, {misses} missed (0.5 ms, I2S on, the stop at the chain's end, the transfer finished); worst move {worst} us after a restart"
        );
    }

    /// The bus lines and the controller's registers.
    fn log_bus(out: &mut impl Write, what: &str, bus: &mut PxaI2c<Mmio>) {
        let [ibmr, icr, isr] = bus.snapshot();
        let _ = writeln!(
            out,
            "  bus {what}: SCL {} SDA {} (IBMR {ibmr:x}), ICR {icr:x}, ISR {isr:x}",
            (ibmr >> 1) & 1,
            ibmr & 1
        );
    }

    /// One transfer's outcome: what kind, how long, the controller after.
    fn log_try(
        out: &mut impl Write,
        what: &str,
        r: Result<(), rp_hal_api::I2cError>,
        t0: u32,
        bus: &mut PxaI2c<Mmio>,
    ) {
        let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        let kind = match r {
            Ok(()) => "ACK",
            Err(rp_hal_api::I2cError::NoDevice) => "no acknowledge",
            Err(rp_hal_api::I2cError::Nak) => "data refused",
            Err(rp_hal_api::I2cError::Bus) => "bus never finished (timeout)",
            Err(rp_hal_api::I2cError::Unsupported) => "unsupported transfer",
        };
        let _ = writeln!(out, "{what}: {kind} in {us} us");
        log_bus(out, "after", bus);
    }

    fn finish(power: &mut Power) -> ! {
        power.off();
        let _ = writeln!(devices::RunLog, "{}", super::MARKER);
        if devices::loader_present() {
            rt::delay_us(1_000_000);
        }
        rp_image::finish()
    }

    /// Writes to the screen and the run log.
    struct Tee<'a, 'b>(&'a mut Console<'b>);

    impl Write for Tee<'_, '_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let _ = self.0.write_str(s);
            devices::log_write(s.as_bytes());
            Ok(())
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
