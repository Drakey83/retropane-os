//! The first C program on RetroPane: a C self-check (`c/hello.c`) built by
//! the pinned Clang against picolibc, started from Rust. `cargo xtask
//! emu-chello` builds both, boots this in the emulator with a card and
//! looks for [`MARKER`], which only the C program prints, after every check
//! passed: the C library itself, and the port layer (the clock, the card's
//! files through `fopen`, a tone through the audio service's mixer, the
//! buttons and the stylus as events).
//!
//! Iterate, don't imitate (rule 0). A C program on Windows Mobile or Linux
//! starts from the C library's own start-up file over a kernel; an embedded
//! one from the vendor's `crt0`. Ours starts in Rust: the image's entry,
//! crash path and return to the loader are the ones every RetroPane image
//! has (`rp-image`), the C program's calls land in safe Rust (the port
//! layer's [`rp_port::sys::System`] over the card, or a console alone
//! without one), and its heap is a run of RAM this file names, so a C fault
//! is reported like any other and nothing of the image is C's to set up.
//!
//! On the host, and in builds without the C toolchain, there is no program
//! here (the `c` feature).

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed by the C program once every check passed.
pub const MARKER: &str = "RETROPANE-C-HELLO-OK";

#[cfg(target_os = "none")]
mod image {
    use core::cell::RefCell;
    use core::fmt::Write;

    use rp_audio_x51v::{BoardCpld, SharedGpio, found, name, put_back, service};
    use rp_drv_pxa_gpio::{Gpio, GpioPin};
    use rp_drv_pxa_keypad::{Keypad, Pressed};
    use rp_drv_pxa_ssp::Ssp;
    use rp_drv_tsc2046::Tsc2046;
    use rp_drv_wm8750::Output;

    use rp_drv_cpld::Cpld;
    use rp_drv_pxa_mmc::PxaMmc;
    use rp_drv_pxa_uart::PxaUart;
    use rp_drv_sdcard::{SdCard, mbr_partitions};
    use rp_fat::AnyVolume;
    use rp_hal_api::{BlockDevice, BlockError};
    use rp_hal_cabi::{Break, Errno, Sys};
    use rp_hal_pxa27x::dma::Dma;
    use rp_hal_pxa27x::{Mmio, rt};
    use rp_hal_x51v::devices;
    use rp_port::clock::Micros;
    use rp_port::files::Files;
    use rp_port::input::{Input, Pad};
    use rp_port::sound::{Sound, memory_for};
    use rp_port::sys::{Console, System};
    use rp_touch_cal::{Calibration, Sample};

    rp_image::entry!(main);

    /// The C heap: the free RAM between the image area and the loader
    /// (boot/link.x: 0xA8100000-0xA8400000, 3 MiB, mapped 1:1).
    const HEAP: (usize, usize) = (0xA810_0000, 0xA840_0000);
    /// The touch chip's select and pen lines (docs/hw/touch.md).
    const TS_CS: u8 = 24;
    const TS_PENIRQ: u8 = 94;
    /// The codec's output level, 0-100.
    const LEVEL: u32 = 60;
    /// The sound's memory is sized for the largest stream a game opens
    /// here: 44.1 kHz stereo.
    const SOUND_FOR: (u32, u8) = (44_100, 2);
    /// Of the scratch RAM: the file system's sector work.
    const FAT_WORK: usize = 64 * 1024;
    /// The program's own folder on the card (the card is shared: its test
    /// file goes nowhere else).
    const FOLDER: &[u8] = b"rp-chello";

    type Sd = SdCard<PxaMmc<Mmio, Dma>>;

    /// The card, checking in with the run limit at every transfer.
    struct Card(Sd);

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            rt::check_in();
            self.0.read_blocks(lba, buf)
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            rt::check_in();
            self.0.write_blocks(lba, buf)
        }
    }

    /// The serial line as a C program's console.
    struct Serial(PxaUart<Mmio>);

    impl Console for Serial {
        fn put(&mut self, bytes: &[u8]) {
            for &b in bytes {
                if b == b'\n' {
                    self.0.write_byte(b'\r');
                }
                self.0.write_byte(b);
            }
        }
    }

    /// What answers the C library without a card: the console and the heap.
    struct Bare {
        console: Serial,
        heap: Break,
        clock: Micros,
    }

    impl Sys for Bare {
        fn write(&mut self, fd: i32, bytes: &[u8]) -> Result<usize, Errno> {
            if fd != 1 && fd != 2 {
                return Err(Errno::BadHandle);
            }
            self.console.put(bytes);
            Ok(bytes.len())
        }
        fn read(&mut self, _fd: i32, _into: &mut [u8]) -> Result<usize, Errno> {
            Err(Errno::BadHandle)
        }
        fn open(&mut self, _path: &[u8], _flags: i32) -> Result<i32, Errno> {
            Err(Errno::NoEntry)
        }
        fn close(&mut self, _fd: i32) -> Result<(), Errno> {
            Err(Errno::BadHandle)
        }
        fn seek(&mut self, _fd: i32, _by: i64, _whence: i32) -> Result<i64, Errno> {
            Err(Errno::BadHandle)
        }
        fn remove(&mut self, _path: &[u8]) -> Result<(), Errno> {
            Err(Errno::NoEntry)
        }
        fn grow(&mut self, by: isize) -> Option<usize> {
            self.heap.grow(by)
        }
        fn now_us(&mut self) -> u64 {
            self.clock.at(rt::ticks())
        }
    }

    static BARE: rt::Slot<Bare> = rt::Slot::new();
    static WITH_CARD: rt::Slot<System<'static, Card, 8, Serial>> = rt::Slot::new();
    static SOUND: rt::Slot<Sound<'static, Dma>> = rt::Slot::new();
    /// The GPIO block: the audio service, the codec's gate and the touch
    /// chip's two lines share it for the whole run.
    static GPIO: rt::Slot<SharedGpio> = rt::Slot::new();
    static INPUT: rt::Slot<Input<X51vPad>> = rt::Slot::new();

    type Touch = Tsc2046<Ssp<Mmio>, GpioPin<'static, Mmio>, GpioPin<'static, Mmio>>;

    /// The X51v's buttons and touch chip, read when the C program asks.
    struct X51vPad {
        keypad: Keypad<Mmio>,
        touch: Touch,
    }

    impl Pad for X51vPad {
        fn pressed(&mut self) -> Pressed {
            self.keypad.scan().held
        }
        fn pen(&mut self) -> Option<Sample> {
            self.touch.sample().map(|t| Sample {
                x: t.x,
                y: t.y,
                z1: t.z1,
            })
        }
    }

    /// The keypad scanning and the touch chip on SSP1, as `rp-hello` sets
    /// them up; `None` if a part is missing.
    fn pad(gpio: &'static SharedGpio) -> Option<X51vPad> {
        let (kp, ssp) = (rt::take_keypad()?, rt::take_ssp1()?);
        let mut keypad = Keypad::new(kp);
        keypad.enable();
        {
            // Windows Mobile leaves GPIO24 as SSP1's frame signal
            // (docs/hw/touch.md): a plain GPIO, or the chip is never
            // selected and every reading is 0.
            let mut g = gpio.borrow_mut();
            g.make_output(TS_CS, true);
            g.set_function(TS_CS, 0);
            g.make_input(TS_PENIRQ);
        }
        let mut ssp = Ssp::new(ssp);
        ssp.configure_spi(2_600_000);
        let mut touch = Tsc2046::new(
            ssp,
            GpioPin::new(gpio, TS_CS),
            GpioPin::new(gpio, TS_PENIRQ),
        );
        // One reading arms its pen line.
        let _ = touch.read(rp_drv_tsc2046::channel::X);
        Some(X51vPad { keypad, touch })
    }

    /// A C `exit()`: a failure of the image unless it is `exit(0)`.
    fn exit(code: i32) -> ! {
        if code == 0 {
            rp_image::finish()
        }
        rp_image::fail("the C program called exit with an error")
    }

    /// The SD card, as the loader starts it (power through the CPLD, then
    /// the card); `None` if there is none. Never written with its lock tab on.
    fn open_card(cpld: &mut BoardCpld, gpio: &SharedGpio) -> Option<Sd> {
        let (mmc, dma) = (rt::take_mmc()?, rt::take_dma(rp_hal_pxa27x::dma_map::SD)?);
        cpld.set_sd_power(true);
        rt::delay_us(10_000);
        let mut card = SdCard::try_init(PxaMmc::with_dma(mmc, dma)).ok()?;
        card.set_read_only(gpio.borrow_mut().read(rp_hal_x51v::board::SD_LOCK));
        Some(card)
    }

    /// The card's first partition (or the whole card), mounted.
    fn mount(mut sd: Sd) -> Option<AnyVolume<Card>> {
        let mut block = [0u8; rp_drv_sdcard::BLOCK];
        sd.read(0, &mut block).ok()?;
        let start = mbr_partitions(&block)
            .and_then(|p| p[0])
            .map_or(0, |p| p.start);
        AnyVolume::mount(Card(sd), start).ok()
    }

    fn main() -> ! {
        let Some(bus) = rt::take_ffuart() else {
            rp_image::fail("no serial port")
        };
        let mut uart = PxaUart::new(bus);
        uart.init(115_200);
        rt::init_mmu();
        let _ = writeln!(uart, "\nRetroPane: starting a C program");
        let heap = Break::new(HEAP.0, HEAP.1);
        let mut cpld = devices::take_cpld().map(|(b, t)| Cpld::adopt(b, t).0);
        let Some(gpio) =
            rt::take_gpio().and_then(|bus| GPIO.put_with(|| RefCell::new(Gpio::new(bus))))
        else {
            rp_image::fail("no GPIO block")
        };
        let gpio: &'static SharedGpio = gpio;
        let volume = cpld
            .as_mut()
            .and_then(|c| open_card(c, gpio))
            .and_then(mount);
        // Sound (the audio service, ADR-0032): the codec brought up as the
        // service does it; its two board bits are put back at the end.
        let board_found = found(cpld.as_ref());
        let mut audio = match (rt::take_i2c(), rt::take_i2s()) {
            (Some(i2c), Some(i2s)) if board_found.is_some() => {
                Some(service(gpio, cpld, i2c, i2s, LEVEL))
            }
            _ => None,
        };
        let speaker = audio.as_mut().and_then(|a| match a.up() {
            Ok(p) => {
                let _ = writeln!(uart, "sound: the codec is up, to the {}", name(p.output));
                Some(p.output == Output::Speaker)
            }
            Err(e) => {
                let _ = writeln!(uart, "sound: none ({e:?})");
                None
            }
        });
        let mut scratch = devices::take_scratch();
        // The sound's memory first: the scratch RAM starts on a cache line,
        // as the DMA ring must.
        let voice = match (
            speaker,
            scratch.take(),
            memory_for(SOUND_FOR.0, SOUND_FOR.1),
        ) {
            (Some(speaker), Some(ram), Some(bytes)) => {
                let (mem, rest) = ram.split_at_mut(bytes.next_multiple_of(32));
                scratch = Some(rest);
                rt::take_dma(rp_hal_pxa27x::dma_map::AUDIO)
                    .and_then(|dma| Sound::new(mem, dma, speaker))
                    .and_then(|s| SOUND.put_with(move || s))
            }
            (_, ram, _) => {
                scratch = ram;
                None
            }
        };
        let sys: &'static mut dyn Sys = match (volume, scratch) {
            (Some(vol), Some(ram)) => {
                let _ = writeln!(uart, "card: mounted");
                let (work, room) = ram.split_at_mut(FAT_WORK);
                // Made straight into its slot: the file table is 5 KiB, and
                // a copy or two of it on the way would be most of a stack.
                let Some(s) = WITH_CARD.put_with(|| {
                    System::new(Files::new(vol, work, room), Serial(uart), heap, rt::ticks)
                }) else {
                    rp_image::fail("the C system was set up twice")
                };
                if s.files().mkdir(FOLDER).is_err() {
                    rp_image::fail("the program's folder could not be made on the card");
                }
                if let Some(v) = voice {
                    s.set_sound(v);
                }
                match pad(gpio)
                    .and_then(|p| INPUT.put_with(|| Input::new(p, Calibration::X51V_DEFAULT)))
                {
                    Some(i) => s.set_input(i),
                    None => {
                        let _ = writeln!(
                            PxaUart::new(rt::emergency_uart()),
                            "input: none (no keypad or SSP1)"
                        );
                    }
                }
                s
            }
            _ => {
                let _ = writeln!(uart, "card: none");
                match BARE.put_with(|| Bare {
                    console: Serial(uart),
                    heap,
                    clock: Micros::starting_at(rt::ticks()),
                }) {
                    Some(s) => s,
                    None => rp_image::fail("the C system was set up twice"),
                }
            }
        };
        rp_hal_cabi::start(sys, exit);
        let code = rp_hal_cabi::run();
        // The program's end stopped the DMA engine (`Sys::end`): the codec
        // down, the board as it was found.
        let mut uart = PxaUart::new(rt::emergency_uart());
        if let Some(mut a) = audio {
            let down = a.down().is_ok();
            put_back(a.board_mut().cpld.take(), board_found);
            let _ = writeln!(
                uart,
                "sound: the codec is down ({down}), the board as found"
            );
        }
        let _ = writeln!(uart, "the C program returned {code}");
        if code != 0 {
            rp_image::fail("the C program's checks failed");
        }
        rp_image::finish()
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}
